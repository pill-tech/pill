//! Invariant 9 across the hub's relays that carry a routine's mark later
//! than the change that made it (HM-9 follow-up):
//!
//! - A worker the hub starts by itself on an item a routine's run filed,
//!   handed on or woke is begun as that run's (`from_routine_turn`), its
//!   first message says so, and nothing it does sets a routine off. One a
//!   person's item starts is nobody's run's, and sets routines off as
//!   before.
//! - `item.batch` places it as `item.hold` does: whoever starts, holds or
//!   takes it back for the hub last says whose doing its worker is. A
//!   routine's Hive turn starts the run's worker on a person's item; a
//!   person's start of an item a run filed starts theirs.
//! - A routine's wake on a person's item fires on the run's behalf: the
//!   worker the hub starts on it then is the run's.
//! - Steers that miss their turn and are folded back keep the mark the hub
//!   kept for them (`hub.steer_folded`'s `from_routine`), even when a
//!   member's words among them make the member their sender, so the turn
//!   that takes them is that run's.
//! - HM-9 follow-up R2: what the hub tells Hive in a routine's run's place
//!   is that run's too: a routine's wake on an item held for nobody, the
//!   hub's refusal to start a routine's item in a sweep of its own, and a
//!   routine's wakes on items across outcomes (told together, never handed
//!   to the project's unmarked pending check-in). `item.batch`'s reclaim
//!   for the hub marks the item as whoever reclaims it; kept from the hub,
//!   its mark stays.
//! - HM-9 follow-up R3: the hub's remaining relays tell Hive as the run
//!   whose work they are about: a wait resolved on a routine's item (by the
//!   member or the hub), a lease lapsing on a routine's item or held by a
//!   routine's worker, a routine's Hive turn ending with what it filed
//!   unplaced (never handed to an unmarked check-in waiting), and a
//!   routine's worker failing holding claims (a person's worker's claims
//!   told apart by mark). Nobody's are told as nobody's.
//!
//! Run with `cargo test -p pill-record --test causes invariant9_relays::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;

const DISPATCHED: &str = "dispatch:";

fn create(project: &ProjectId, name: &str, when: RoutineWhen, does: RoutineDoes) -> RoutineCreate {
    RoutineCreate { id: None, scope: Scope::Project { project: project.clone() }, name: name.into(), note: String::new(), reads: None, when, does, settings: RoutineSettings::default(), gate: None }
}

fn same_thread(text: &str) -> RoutineDoes {
    RoutineDoes::Turn { text: text.into(), thread: None, role: None, to: RoutineTarget::SameThread, model: None, harness: None, effort: None, speed: None }
}

/// A routine of the project set off by every `item.filed`.
fn watcher(w: &mut World, project: &ProjectId) -> RoutineId {
    let when = RoutineWhen::On { event: "item.filed".into(), filter: None, debounce_ms: Some(1_000), coalesce: true };
    made(&w.ok(w.member(), Command::RoutineCreate(create(project, "New items", when, same_thread("Triage.")))))
}

/// A routine of the project that turns in a thread of its own, run once:
/// the routine and its thread.
fn routine_thread(w: &mut World, project: &ProjectId) -> (RoutineId, ThreadId) {
    let maker: RoutineId = made(&w.ok(w.member(), Command::RoutineCreate(create(project, "Maker", RoutineWhen::Manual, same_thread("Hand the work on.")))));
    w.ok(w.member(), Command::RoutineRunNow(OnRoutine { routine: maker.clone() }));
    let thread = w
        .store
        .all::<Thread>()
        .unwrap()
        .into_iter()
        .find(|t| matches!(&t.origin, ThreadOrigin::Routine { routine, .. } if *routine == maker))
        .expect("its thread")
        .id;
    (maker, thread)
}

/// The thread's turn, started if it is not running yet.
fn its_turn(w: &mut World, thread: &ThreadId) {
    if thread_row(w, thread).state != ThreadState::Running {
        w.ok(Actor::Hub, Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false }));
    }
}

/// Ends the turn a thread runs, its message taken: what Hive placed
/// mid-turn the hub starts now, as itself.
fn turn_over(w: &mut World, thread: &ThreadId) -> Vec<Event> {
    let row = thread_row(w, thread);
    let mut events = Vec::new();
    if let Some(took) = row.may_take().map(str::to_owned) {
        events.extend(w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: took })).unwrap().events);
    }
    events.extend(w.hub(Command::HubTurnEnded(OnThread { thread: thread.clone() })).unwrap().events);
    events
}

/// The worker the hub started on `item`, by whatever change.
fn worker_of(w: &World, item: &ItemId) -> ThreadId {
    w.item(item).claim.unwrap_or_else(|| panic!("no worker started on {item}: {:?}", w.item(item))).thread
}

/// Whether the event `seq` sets `routine` off: refused when it is a
/// routine's run's doing.
fn sets_off(w: &mut World, routine: &RoutineId, seq: u64) -> bool {
    let event = RoutineTriggerEvent {
        routine: routine.clone(),
        event: "item.filed".into(),
        payload: None,
        cause: Some(seq),
        origin_is_routine: false,
        channel: None,
        labels: Vec::new(),
        state: None,
        actor_kind: None,
    };
    match w.hub(Command::HubRoutineTriggerEvent(event)) {
        Ok(applied) => matches!(applied.output, Output::Created { .. }),
        Err(Rejected::NotAllowed { .. }) => false,
        Err(other) => panic!("neither set off nor refused: {other:?}"),
    }
}

fn filed_event(applied: &Applied) -> u64 {
    applied.events.iter().find(|e| e.kind == EventKind::ItemFiled).expect("item.filed").seq
}

fn held_for(outcome: &OutcomeId, title: &str, role: &RoleId) -> ItemFile {
    let mut file = item_under(outcome, title);
    file.holder = Some(Holder::Agent { role: Some(role.clone()) });
    file
}

fn filed_item(applied: &Applied) -> ItemId {
    match &applied.output {
        Output::Filed { item, .. } => item.clone(),
        other => panic!("filing gave {other:?}"),
    }
}

/// The worker the hub started on `item` in this change.
fn dispatched(applied: &Applied, item: &ItemId) -> ThreadId {
    let found: Vec<&Event> = events_of(&applied.events, EventKind::ItemDispatched).into_iter().filter(|e| e.row.id == item.as_str()).collect();
    assert_eq!(found.len(), 1, "started once: {:?}", applied.events.iter().map(|e| e.kind).collect::<Vec<_>>());
    found[0].detail["thread"].as_str().unwrap().parse().unwrap()
}

/// Room in `role` for as many workers as a test starts.
fn room(w: &mut World, role: &RoleId) {
    at_once(w, role, 8);
}

/// Room in `role` for `at_once` threads side by side.
fn at_once(w: &mut World, role: &RoleId, at_once: u32) {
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
}

fn thread_row(w: &World, id: &ThreadId) -> Thread {
    w.store.find::<Thread>(id.as_str()).unwrap().unwrap()
}

/// The first message the hub queued for a worker it started.
fn handoff(w: &World, thread: &ThreadId) -> QueuedMessage {
    let row = thread_row(w, thread);
    row.queued.iter().find(|m| m.id.starts_with(DISPATCHED)).cloned().unwrap_or_else(|| panic!("no hand-off queued for {thread}: {:?}", row.queued))
}

#[test]
fn a_worker_the_hub_starts_on_a_routines_item_is_that_runs_and_sets_nothing_off() {
    let mut w = World::new();
    let ops = w.project("Ops");
    let outcome = w.outcome(&ops, "Triage");
    let workhorse = w.project_role(&ops, ProjectRole::Workhorse);
    room(&mut w, &workhorse);
    w.hive(&ops);
    let watcher = watcher(&mut w, &ops);
    let (maker, its_thread) = routine_thread(&mut w, &ops);

    // The routine's agent (Hive, on the run's turn) files an item for the
    // workhorse role: Hive's to place mid-turn, the hub starts it as
    // itself once that turn ends, on the run's behalf.
    its_turn(&mut w, &its_thread);
    let filed = w.ok(World::agent(&its_thread), Command::ItemFile(held_for(&outcome, "Follow the alert up", &workhorse)));
    let item = filed_item(&filed);
    assert_eq!(w.item(&item).from_routine.as_ref(), Some(&maker));
    let mut events = filed.events.clone();
    if w.item(&item).claim.is_none() {
        events.extend(turn_over(&mut w, &its_thread));
    }
    let worker = worker_of(&w, &item);
    assert_eq!(thread_row(&w, &worker).from_routine_turn.as_ref(), Some(&maker), "begun on the run's behalf");
    assert_eq!(handoff(&w, &worker).from_routine.as_ref(), Some(&maker), "its first message is the run's");
    let started: Vec<&Event> = events_of(&events, EventKind::ItemDispatched).into_iter().filter(|e| e.row.id == item.as_str()).collect();
    assert_eq!(started.len(), 1, "started once");
    assert_eq!(started[0].detail["routine"], serde_json::json!(maker), "its start says so: {:?}", started[0]);

    // What the worker files never sets a routine off.
    let by_worker = w.ok(World::agent(&worker), Command::ItemFile(item_under(&outcome, "A sub-task")));
    assert!(!sets_off(&mut w, &watcher, filed_event(&by_worker)), "a routine's worker set a routine off");

    // A person's item starts a worker that is nobody's run's: what it files
    // sets the routine off.
    let person = w.thread(Some(&ops), "By hand");
    let by_person = w.ok(World::agent(&person), Command::ItemFile(held_for(&outcome, "Real work", &workhorse)));
    let theirs = filed_item(&by_person);
    assert_eq!(w.item(&theirs).from_routine, None);
    let their_worker = dispatched(&by_person, &theirs);
    assert_eq!(thread_row(&w, &their_worker).from_routine_turn, None);
    assert_eq!(handoff(&w, &their_worker).from_routine, None);
    let by_theirs = w.ok(World::agent(&their_worker), Command::ItemFile(item_under(&outcome, "Their sub-task")));
    assert!(sets_off(&mut w, &watcher, filed_event(&by_theirs)), "a person's worker sets routines off");
}

#[test]
fn an_item_a_routines_run_hands_on_starts_its_worker_as_that_runs() {
    let mut w = World::new();
    let ops = w.project("Ops");
    let outcome = w.outcome(&ops, "Triage");
    let workhorse = w.project_role(&ops, ProjectRole::Workhorse);
    room(&mut w, &workhorse);
    w.hive(&ops);
    let watcher = watcher(&mut w, &ops);
    // A person's item, nobody's to start yet.
    let filed = w.ok(w.member(), Command::ItemFile(item_under(&outcome, "Look into it")));
    let item = filed_item(&filed);
    assert_eq!(w.item(&item).from_routine, None);
    // The routine's agent hands it on to the workhorse role.
    let (maker, its_thread) = routine_thread(&mut w, &ops);
    its_turn(&mut w, &its_thread);
    w.ok(World::agent(&its_thread), Command::ItemHold(ItemHold { retention_sources: Default::default(), item: item.clone(), holder: Holder::Agent { role: Some(workhorse.clone()) }, note: None, epoch: None, auto_dispatch: None, target: None, clear_target: false, handoff: None, handoff_post: None }));
    assert_eq!(w.item(&item).from_routine.as_ref(), Some(&maker));
    if w.item(&item).claim.is_none() {
        turn_over(&mut w, &its_thread);
    }
    let worker = worker_of(&w, &item);
    assert_eq!(handoff(&w, &worker).from_routine.as_ref(), Some(&maker));
    assert_eq!(thread_row(&w, &worker).from_routine_turn.as_ref(), Some(&maker));
    let by_worker = w.ok(World::agent(&worker), Command::ItemFile(item_under(&outcome, "A sub-task")));
    assert!(!sets_off(&mut w, &watcher, filed_event(&by_worker)));
}

#[test]
fn a_folded_steer_keeps_the_mark_the_hub_kept_whoever_is_said_to_send_it() {
    let mut w = World::new();
    let ops = w.project("Ops");
    let outcome = w.outcome(&ops, "Triage");
    w.hive(&ops);
    let watcher = watcher(&mut w, &ops);
    let (maker, _) = routine_thread(&mut w, &ops);
    let shared = w.thread(Some(&ops), "Shared");
    let member = w.member();

    // A routine's steer and the member's, missed their turn and folded as
    // one with the member as sender: the hub kept the routine's mark.
    let folded = SteerFolded { from_routine: Some(maker.clone()), ..SteerFolded::plain(shared.clone(), "Post it.\n\nAnd mine.".into(), member.clone(), Vec::new(), None) };
    w.hub(Command::HubSteerFolded(folded)).unwrap();
    let row = thread_row(&w, &shared);
    let message = row.queued.last().expect("folded into its queue");
    assert_eq!(message.from_routine.as_ref(), Some(&maker), "{message:?}");

    // The turn that takes it is the run's, and what it files sets nothing
    // off.
    w.ok(Actor::Hub, Command::HubTurnWanted(TurnWanted { thread: shared.clone(), person_waiting: false, move_up_only_if_queued: false }));
    assert_eq!(thread_row(&w, &shared).turn_routine.as_ref(), Some(&maker));
    let filed = w.ok(World::agent(&shared), Command::ItemFile(item_under(&outcome, "From the folded steer")));
    assert!(!sets_off(&mut w, &watcher, filed_event(&filed)));

    // With no mark kept, a member's folded words are his, as before.
    let other = w.thread(Some(&ops), "Other");
    w.hub(Command::HubSteerFolded(SteerFolded::plain(other.clone(), "Only mine.".into(), member, Vec::new(), None))).unwrap();
    assert_eq!(thread_row(&w, &other).queued.last().expect("folded").from_routine, None);
}

/// A routine of the project that turns in its Hive thread, run once, that
/// turn started: the routine. What Hive does on it is the run's doing.
fn hive_on_a_routines_turn(w: &mut World, project: &ProjectId, hive: &ThreadId) -> RoutineId {
    let to_hive = RoutineDoes::Turn { text: "Place the ready work.".into(), thread: None, role: None, to: RoutineTarget::Thread { thread: hive.clone() }, model: None, harness: None, effort: None, speed: None };
    let check_in: RoutineId = made(&w.ok(w.member(), Command::RoutineCreate(create(project, "Check-in", RoutineWhen::Manual, to_hive))));
    w.ok(w.member(), Command::RoutineRunNow(OnRoutine { routine: check_in.clone() }));
    its_turn(w, hive);
    assert_eq!(thread_row(w, hive).turn_routine.as_ref(), Some(&check_in), "Hive's turn took the routine's message");
    check_in
}

fn batch(project: &ProjectId, action: BatchAction, item: &ItemId, role: Option<&RoleId>, auto_dispatch: Option<bool>) -> Command {
    Command::ItemBatch(ItemBatch {
        retention_sources: Default::default(),
        project: Some(project.clone()),
        action,
        items: vec![item.clone()],
        role: role.cloned(),
        lease_ms: None,
        reason: None,
        recheck_condition: None,
        auto_dispatch,
        note: None,
        prompt: None,
        target: None,
    })
}

fn batched(applied: &Applied) {
    assert!(matches!(&applied.output, Output::Batched { succeeded: 1, .. }), "{:?}", applied.output);
}

/// Review 1 P2-1 (a): a routine's Hive turn starts a person's item with
/// `item.batch`: the worker is the run's, and what it files sets nothing
/// off.
#[test]
fn a_routines_hive_turn_that_batch_starts_a_persons_item_starts_the_runs_worker() {
    let mut w = World::new();
    let ops = w.project("Ops");
    let outcome = w.outcome(&ops, "Triage");
    let workhorse = w.project_role(&ops, ProjectRole::Workhorse);
    room(&mut w, &workhorse);
    let hive = w.hive(&ops);
    let watcher = watcher(&mut w, &ops);
    // A person's item, nobody's to start yet.
    let item = filed_item(&w.ok(w.member(), Command::ItemFile(item_under(&outcome, "Look into it"))));
    assert_eq!(w.item(&item).from_routine, None);

    let check_in = hive_on_a_routines_turn(&mut w, &ops, &hive);
    let started = w.ok(World::agent(&hive), batch(&ops, BatchAction::Dispatch, &item, Some(&workhorse), None));
    batched(&started);
    assert_eq!(w.item(&item).from_routine.as_ref(), Some(&check_in));
    let worker = dispatched(&started, &item);
    assert_eq!(thread_row(&w, &worker).from_routine_turn.as_ref(), Some(&check_in), "begun on the run's behalf");
    assert_eq!(handoff(&w, &worker).from_routine.as_ref(), Some(&check_in), "its first message is the run's");
    let by_worker = w.ok(World::agent(&worker), Command::ItemFile(item_under(&outcome, "A sub-task")));
    assert!(!sets_off(&mut w, &watcher, filed_event(&by_worker)), "a routine's worker set a routine off");
}

/// Review 1 P2-1 (b): the member starts an item a routine's run filed with
/// `item.batch`: the worker is the member's, never the run's for good, and
/// what it files sets routines off.
#[test]
fn a_members_batch_start_of_an_item_a_run_filed_starts_their_own_worker() {
    let mut w = World::new();
    let ops = w.project("Ops");
    let outcome = w.outcome(&ops, "Triage");
    let workhorse = w.project_role(&ops, ProjectRole::Workhorse);
    room(&mut w, &workhorse);
    w.hive(&ops);
    let watcher = watcher(&mut w, &ops);
    let (maker, its_thread) = routine_thread(&mut w, &ops);
    its_turn(&mut w, &its_thread);
    // Filed by the run for nobody: nobody's to start yet.
    let item = filed_item(&w.ok(World::agent(&its_thread), Command::ItemFile(item_under(&outcome, "Follow the alert up"))));
    assert_eq!(w.item(&item).from_routine.as_ref(), Some(&maker));
    turn_over(&mut w, &its_thread);
    assert!(w.item(&item).claim.is_none(), "held for nobody: not started");

    let started = w.ok(w.member(), batch(&ops, BatchAction::Dispatch, &item, Some(&workhorse), None));
    batched(&started);
    assert_eq!(w.item(&item).from_routine, None, "started by the member: theirs");
    let worker = dispatched(&started, &item);
    assert_eq!(thread_row(&w, &worker).from_routine_turn, None);
    assert_eq!(handoff(&w, &worker).from_routine, None);
    let by_worker = w.ok(World::agent(&worker), Command::ItemFile(item_under(&outcome, "Their sub-task")));
    assert!(sets_off(&mut w, &watcher, filed_event(&by_worker)), "a person's worker sets routines off");
}

/// Review 1 P2-1 and M1: `item.batch`'s hold marks an item as `item.hold`
/// does (whoever hands it on last), and a person's hand-on, either way,
/// clears a run's mark.
#[test]
fn a_batch_hold_marks_an_item_as_item_hold_does_and_a_persons_hold_clears_a_runs_mark() {
    let mut w = World::new();
    let ops = w.project("Ops");
    let outcome = w.outcome(&ops, "Triage");
    let workhorse = w.project_role(&ops, ProjectRole::Workhorse);
    let hive = w.hive(&ops);
    let person = filed_item(&w.ok(w.member(), Command::ItemFile(item_under(&outcome, "A person's"))));
    let by_run = filed_item(&w.ok(w.member(), Command::ItemFile(item_under(&outcome, "Handed on by the run"))));

    // A routine's Hive turn holds the person's item back for the role.
    let check_in = hive_on_a_routines_turn(&mut w, &ops, &hive);
    batched(&w.ok(World::agent(&hive), batch(&ops, BatchAction::Hold, &person, Some(&workhorse), Some(false))));
    assert_eq!(w.item(&person).from_routine.as_ref(), Some(&check_in), "a run's batch hold: the run's");
    w.ok(World::agent(&hive), Command::ItemHold(ItemHold { retention_sources: Default::default(), item: by_run.clone(), holder: Holder::Agent { role: Some(workhorse.clone()) }, note: None, epoch: None, auto_dispatch: Some(false), target: None, clear_target: false, handoff: None, handoff_post: None }));
    assert_eq!(w.item(&by_run).from_routine.as_ref(), Some(&check_in), "a run's item.hold: the run's");
    turn_over(&mut w, &hive);

    // The member hands each on again, one by `item.batch`, one by
    // `item.hold`: the run's mark goes with either.
    batched(&w.ok(w.member(), batch(&ops, BatchAction::Hold, &person, Some(&workhorse), Some(false))));
    assert_eq!(w.item(&person).from_routine, None, "the member's batch hold: theirs");
    w.ok(w.member(), Command::ItemHold(ItemHold { retention_sources: Default::default(), item: by_run.clone(), holder: Holder::Agent { role: Some(workhorse.clone()) }, note: None, epoch: None, auto_dispatch: Some(false), target: None, clear_target: false, handoff: None, handoff_post: None }));
    assert_eq!(w.item(&by_run).from_routine, None, "the member's item.hold: theirs");
}

/// Review 1 M1: a routine's wake on a person's parked item fires on the
/// run's behalf: the worker the hub starts on it then is the run's, and
/// what it files sets nothing off.
#[test]
fn a_routines_wake_on_a_persons_item_starts_the_runs_worker_when_it_fires() {
    let mut w = World::new();
    let ops = w.project("Ops");
    let outcome = w.outcome(&ops, "Triage");
    let workhorse = w.project_role(&ops, ProjectRole::Workhorse);
    room(&mut w, &workhorse);
    let hive = w.hive(&ops);
    let watcher = watcher(&mut w, &ops);
    // The member's item, parked for ten days, then held for the role:
    // parked, the hub starts nothing.
    let item = filed_item(&w.ok(w.member(), Command::ItemFile(item_under(&outcome, "Look again later"))));
    w.ok(w.member(), Command::ItemPark(ItemPark { item: item.clone(), until: Some(w.now + 10 * DAY), event: None, epoch: None }));
    w.ok(w.member(), Command::ItemHold(ItemHold { retention_sources: Default::default(), item: item.clone(), holder: Holder::Agent { role: Some(workhorse.clone()) }, note: None, epoch: None, auto_dispatch: Some(true), target: None, clear_target: false, handoff: None, handoff_post: None }));
    assert_eq!(w.item(&item).state, ItemState::Later);
    assert_eq!(w.item(&item).from_routine, None);

    // A routine's Hive turn (a parked item is Hive's to wake) wakes it in
    // an hour.
    let maker = hive_on_a_routines_turn(&mut w, &ops, &hive);
    let due = w.now + HOUR;
    w.ok(World::agent(&hive), Command::WakeSet(WakeSet { id: None, target: WakeTarget::Item { item: item.clone() }, due_at: Some(due), event: None }));
    turn_over(&mut w, &hive);
    assert!(w.item(&item).claim.is_none(), "still parked");

    w.pass(HOUR + MINUTE);
    let ticked = w.tick();
    assert!(!events_of(&ticked, EventKind::WakeFired).is_empty(), "{:?}", ticked.iter().map(|e| e.kind).collect::<Vec<_>>());
    assert_eq!(w.item(&item).from_routine.as_ref(), Some(&maker), "woken on the run's behalf");
    let worker = worker_of(&w, &item);
    assert_eq!(thread_row(&w, &worker).from_routine_turn.as_ref(), Some(&maker), "begun on the run's behalf");
    assert_eq!(handoff(&w, &worker).from_routine.as_ref(), Some(&maker));
    let by_worker = w.ok(World::agent(&worker), Command::ItemFile(item_under(&outcome, "A sub-task")));
    assert!(!sets_off(&mut w, &watcher, filed_event(&by_worker)), "a routine's worker set a routine off");
}

// ------------------------------------------------- HM-9 follow-up R2

/// Runs every turn the project's hidden Hive workers wait to take, to its
/// end: what is told after waits on nothing told before.
fn drain(w: &mut World, project: &ProjectId) {
    for _ in 0..16 {
        let waiting: Vec<ThreadId> = w
            .store
            .all::<Thread>()
            .unwrap()
            .into_iter()
            .filter(|t| t.project.as_ref() == Some(project) && t.origin.is_hidden_hub() && t.state != ThreadState::Archived && !t.queued.is_empty())
            .map(|t| t.id)
            .collect();
        if waiting.is_empty() {
            return;
        }
        for thread in waiting {
            let started = w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false }));
            if !matches!(&started, Ok(applied) if applied.output == Output::Started) {
                continue;
            }
            if let Some(took) = thread_row(w, &thread).may_take().map(str::to_owned) {
                let _ = w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: took }));
            }
            let _ = w.hub(Command::HubTurnEnded(OnThread { thread: thread.clone() }));
        }
    }
    panic!("the project's hidden workers never came to rest");
}

/// The message a thread Hive was told in waits with, that says `words`,
/// and that thread: one only.
fn told_with(w: &World, events: &[Event], words: &str) -> (ThreadId, QueuedMessage) {
    let threads: Vec<ThreadId> = events_of(events, EventKind::HiveTold).into_iter().filter_map(|e| e.detail["thread"].as_str()).map(|t| t.parse().unwrap()).collect();
    let mut found: Vec<(ThreadId, QueuedMessage)> = Vec::new();
    for thread in threads {
        for message in thread_row(w, &thread).queued {
            if message.text.contains(words) && !found.iter().any(|(_, m)| m.id == message.id) {
                found.push((thread.clone(), message));
            }
        }
    }
    assert_eq!(found.len(), 1, "told once, saying {words:?}: {found:?}");
    found.remove(0)
}

/// How Hive is told of what a Hive turn ended with, unplaced.
const LEFT: &str = "A Hive turn ended leaving";

/// Parks an item of the member's, held for nobody, for ten days.
fn parked_for_nobody(w: &mut World, outcome: &OutcomeId, title: &str) -> ItemId {
    let item = filed_item(&w.ok(w.member(), Command::ItemFile(item_under(outcome, title))));
    w.ok(w.member(), Command::ItemPark(ItemPark { item: item.clone(), until: Some(w.now + 10 * DAY), event: None, epoch: None }));
    assert_eq!((w.item(&item).state, &w.item(&item).holder), (ItemState::Later, &Holder::None), "the premise: parked, held for nobody");
    item
}

fn wake_in_an_hour(w: &mut World, by: Actor, item: &ItemId) {
    let due = w.now + HOUR;
    w.ok(by, Command::WakeSet(WakeSet { id: None, target: WakeTarget::Item { item: item.clone() }, due_at: Some(due), event: None }));
}

/// R2-P2-1 (a): a routine's wake on a parked item held for nobody fires
/// on the run's behalf: Hive is told of it as that run's, its turn on it is
/// that run's, what it files there sets nothing off, and the item it hands
/// on stays the run's.
#[test]
fn hm9_r2_a_routines_wake_on_an_item_held_for_nobody_tells_hive_as_that_run() {
    let mut w = World::new();
    let ops = w.project("Ops");
    let outcome = w.outcome(&ops, "Triage");
    let workhorse = w.project_role(&ops, ProjectRole::Workhorse);
    let hive = w.hive(&ops);
    let watcher = watcher(&mut w, &ops);
    let item = parked_for_nobody(&mut w, &outcome, "Look again later");
    let maker = hive_on_a_routines_turn(&mut w, &ops, &hive);
    wake_in_an_hour(&mut w, World::agent(&hive), &item);
    turn_over(&mut w, &hive);
    drain(&mut w, &ops);

    w.pass(HOUR + MINUTE);
    let ticked = w.tick();
    assert!(!events_of(&ticked, EventKind::WakeFired).is_empty(), "{:?}", ticked.iter().map(|e| e.kind).collect::<Vec<_>>());
    assert_eq!(w.item(&item).from_routine.as_ref(), Some(&maker), "woken on the run's behalf");
    assert!(w.item(&item).claim.is_none(), "held for nobody: Hive places it");
    let (told, message) = told_with(&w, &ticked, "Woken: Look again later");
    assert_eq!(message.from_routine.as_ref(), Some(&maker), "told as the run's: {message:?}");
    its_turn(&mut w, &told);
    assert_eq!(thread_row(&w, &told).turn_routine.as_ref(), Some(&maker), "Hive's turn on it is the run's");
    let filed = w.ok(World::agent(&told), Command::ItemFile(item_under(&outcome, "Found while looking")));
    assert!(!sets_off(&mut w, &watcher, filed_event(&filed)), "the run's Hive turn set a routine off");
    w.ok(World::agent(&told), Command::ItemHold(ItemHold { retention_sources: Default::default(), item: item.clone(), holder: Holder::Agent { role: Some(workhorse.clone()) }, note: None, epoch: None, auto_dispatch: Some(false), target: None, clear_target: false, handoff: None, handoff_post: None }));
    assert_eq!(w.item(&item).from_routine.as_ref(), Some(&maker), "handed on by the run's turn: still the run's");
}

/// R2-P2-1 (b), the control: the member's wake on a parked item held for
/// nobody tells Hive as nobody's run: its turn is nobody's, and what it
/// files sets routines off.
#[test]
fn hm9_r2_a_members_wake_on_an_item_held_for_nobody_tells_hive_as_nobodys_run() {
    let mut w = World::new();
    let ops = w.project("Ops");
    let outcome = w.outcome(&ops, "Triage");
    w.hive(&ops);
    let watcher = watcher(&mut w, &ops);
    let item = parked_for_nobody(&mut w, &outcome, "Look again later");
    let member = w.member();
    wake_in_an_hour(&mut w, member, &item);
    drain(&mut w, &ops);

    w.pass(HOUR + MINUTE);
    let ticked = w.tick();
    assert!(!events_of(&ticked, EventKind::WakeFired).is_empty());
    assert_eq!(w.item(&item).from_routine, None);
    let (told, message) = told_with(&w, &ticked, "Woken: Look again later");
    assert_eq!(message.from_routine, None, "{message:?}");
    its_turn(&mut w, &told);
    assert_eq!(thread_row(&w, &told).turn_routine, None);
    let filed = w.ok(World::agent(&told), Command::ItemFile(item_under(&outcome, "Found while looking")));
    assert!(sets_off(&mut w, &watcher, filed_event(&filed)), "nobody's turn sets routines off");
}

/// An item held by someone outside is told to Hive as whose doing its wake
/// is, as one held for nobody: a routine's wake as the run's, though the
/// item is the member's; the member's wake as nobody's; and the member's
/// `item.resume` of an item the run's wake once marked as the run's still.
#[test]
fn a_wake_on_an_item_held_outside_tells_hive_as_whose_doing_it_is() {
    for (routines, resumed) in [(true, false), (false, false), (true, true)] {
        let case = format!("the routine's: {routines}, then resumed by hand: {resumed}");
        let mut w = World::new();
        let ops = w.project("Ops");
        let outcome = w.outcome(&ops, "Triage");
        let hive = w.hive(&ops);
        let mut file = item_under(&outcome, "Look again later");
        file.holder = Some(Holder::Outside { who: "The printer".into() });
        let item = filed_item(&w.ok(w.member(), Command::ItemFile(file)));
        let maker = if routines {
            let maker = hive_on_a_routines_turn(&mut w, &ops, &hive);
            wake_in_an_hour(&mut w, World::agent(&hive), &item);
            turn_over(&mut w, &hive);
            Some(maker)
        } else {
            let member = w.member();
            wake_in_an_hour(&mut w, member, &item);
            None
        };
        drain(&mut w, &ops);

        w.pass(HOUR + MINUTE);
        let mut events = w.tick();
        assert_eq!(w.item(&item).from_routine, maker, "{case}: woken on whose behalf");
        if resumed {
            drain(&mut w, &ops);
            let until = Some(w.now + DAY);
            w.ok(w.member(), Command::ItemPark(ItemPark { item: item.clone(), until, event: None, epoch: None }));
            events = w.ok(w.member(), Command::ItemResume(OnItem { item: item.clone() })).events;
        }
        let (told, message) = told_with(&w, &events, "Woken: Look again later");
        assert_eq!(message.from_routine, maker, "{case}: {message:?}");
        assert!(matches!(w.item(&item).holder, Holder::Outside { .. }), "{case}");
        its_turn(&mut w, &told);
        assert_eq!(thread_row(&w, &told).turn_routine, maker, "{case}: Hive's turn on it");
    }
}

/// A role of the project that refuses every claim on an item closed by
/// hand: the hub can never start one there.
fn picky(w: &mut World, project: &ProjectId) -> RoleId {
    let scope = Scope::Project { project: project.clone() };
    let role = w.role("Checker", |r| {
        r.scope = scope;
        r.picks_up = PicksUp { outcomes: Vec::new(), closes_on: vec![ClosesOnKind::Check] };
    });
    room(w, &role);
    role
}

fn for_the_hub(outcome: &OutcomeId, title: &str, role: &RoleId) -> ItemFile {
    let mut file = held_for(outcome, title, role);
    file.auto_dispatch = Some(true);
    file
}

/// R2-P2-1 (c): an item a routine's run left for the hub to start, that
/// the hub could not start in a sweep of its own (its Hive turn's end),
/// is turned off and Hive told why as that run's: its turn on it is the
/// run's, and what it files sets nothing off. A person's turn's item is
/// told as nobody's.
#[test]
fn hm9_r2_the_hubs_refusal_of_a_routines_item_is_told_to_hive_as_that_run() {
    let mut w = World::new();
    let ops = w.project("Ops");
    let outcome = w.outcome(&ops, "Triage");
    let checker = picky(&mut w, &ops);
    let hive = w.hive(&ops);
    let watcher = watcher(&mut w, &ops);

    let maker = hive_on_a_routines_turn(&mut w, &ops, &hive);
    let item = filed_item(&w.ok(World::agent(&hive), Command::ItemFile(for_the_hub(&outcome, "Closes by hand", &checker))));
    assert_eq!(w.item(&item).from_routine.as_ref(), Some(&maker));
    assert!(w.item(&item).claim.is_none(), "the premise: Hive's to place mid-turn, left to the hub at its end");
    drain(&mut w, &ops);
    let ended = turn_over(&mut w, &hive);
    let off: Vec<&Event> = events_of(&ended, EventKind::ItemAutoDispatchOff).into_iter().filter(|e| e.row.id == item.as_str()).collect();
    assert_eq!(off.len(), 1, "{:?}", ended.iter().map(|e| e.kind).collect::<Vec<_>>());
    assert_eq!(off[0].detail["routine"], serde_json::json!(maker), "turned off on the run's behalf: {:?}", off[0]);
    assert!(!w.item(&item).auto_dispatch, "never tried again");
    let (told, message) = told_with(&w, &ended, "The hub could not start Closes by hand");
    assert_eq!(message.from_routine.as_ref(), Some(&maker), "told as the run's: {message:?}");
    its_turn(&mut w, &told);
    assert_eq!(thread_row(&w, &told).turn_routine.as_ref(), Some(&maker), "Hive's turn on it is the run's");
    let filed = w.ok(World::agent(&told), Command::ItemFile(item_under(&outcome, "Placed by hand instead")));
    assert!(!sets_off(&mut w, &watcher, filed_event(&filed)), "the run's Hive turn set a routine off");
}

/// R2-P2-1 (c), the control: the member's Hive turn's item, refused the
/// same way, is told as nobody's.
#[test]
fn hm9_r2_the_hubs_refusal_of_a_persons_item_is_told_to_hive_as_nobodys_run() {
    let mut w = World::new();
    let ops = w.project("Ops");
    let outcome = w.outcome(&ops, "Triage");
    let checker = picky(&mut w, &ops);
    let hive = w.hive(&ops);
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: hive.clone(), text: "Place the work.".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    its_turn(&mut w, &hive);
    assert_eq!(thread_row(&w, &hive).turn_routine, None, "the premise: the member's turn");
    let theirs = filed_item(&w.ok(World::agent(&hive), Command::ItemFile(for_the_hub(&outcome, "Also by hand", &checker))));
    assert_eq!(w.item(&theirs).from_routine, None);
    let ended = turn_over(&mut w, &hive);
    assert!(!w.item(&theirs).auto_dispatch);
    let off: Vec<&Event> = events_of(&ended, EventKind::ItemAutoDispatchOff).into_iter().filter(|e| e.row.id == theirs.as_str()).collect();
    assert_eq!(off.len(), 1);
    assert!(off[0].detail.get("routine").is_none(), "nobody's: {:?}", off[0]);
    let (_, message) = told_with(&w, &ended, "The hub could not start Also by hand");
    assert_eq!(message.from_routine, None, "{message:?}");
}

/// R2-P2-1 (d): a routine's wakes on two items in two outcomes, firing in
/// one tick, are told to Hive together as that run's: one message of the
/// run's, both lines and the routine's reaction line in it, never handed
/// to the project's unmarked pending check-in (where its mark was lost).
#[test]
fn hm9_r2_a_routines_wakes_across_outcomes_are_told_together_as_that_run() {
    let mut w = World::new();
    let ops = w.project("Ops");
    let triage = w.outcome(&ops, "Triage");
    let release = w.outcome(&ops, "Release");
    let hive = w.hive(&ops);
    let first = parked_for_nobody(&mut w, &triage, "Look again later");
    let second = parked_for_nobody(&mut w, &release, "Check the release again");
    let maker = hive_on_a_routines_turn(&mut w, &ops, &hive);
    wake_in_an_hour(&mut w, World::agent(&hive), &first);
    wake_in_an_hour(&mut w, World::agent(&hive), &second);
    turn_over(&mut w, &hive);
    drain(&mut w, &ops);

    w.pass(HOUR + MINUTE);
    let ticked = w.tick();
    assert_eq!(events_of(&ticked, EventKind::WakeFired).len(), 2, "both in one tick");
    for item in [&first, &second] {
        assert_eq!(w.item(item).from_routine.as_ref(), Some(&maker));
    }
    let (told, message) = told_with(&w, &ticked, "Woken: Look again later");
    assert_eq!(message.from_routine.as_ref(), Some(&maker), "told as the run's: {message:?}");
    assert!(message.text.contains("Woken: Check the release again"), "both in one message: {}", message.text);
    assert!(message.text.contains(pill_record::ROUTINE_REACT_LINE), "a routine's turn's reaction: {}", message.text);
    let taking = turn_taking(&mut w, &told, &message.id);
    assert_eq!(taking.turn_routine.as_ref(), Some(&maker), "the turn that takes it is the run's");
}

/// The thread's turn that takes `message`: those before it run first, to
/// their end (a project's check-in keeps a routine's message apart from
/// the unmarked ones before it, each its own turn).
fn turn_taking(w: &mut World, thread: &ThreadId, message: &str) -> Thread {
    for _ in 0..8 {
        its_turn(w, thread);
        let row = thread_row(w, thread);
        let took = row.may_take().map(str::to_owned);
        if took.as_deref() == Some(message) {
            return row;
        }
        if let Some(took) = took {
            w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: took })).unwrap();
        }
        w.hub(Command::HubTurnEnded(OnThread { thread: thread.clone() })).unwrap();
    }
    panic!("no turn of {thread} took {message}: {:?}", thread_row(w, thread).queued);
}

/// M-b: `item.batch`'s reclaim for the hub to start again (`auto_dispatch:
/// true`) hands the item on as whoever reclaims it: a routine's Hive turn
/// makes it the run's (the worker the hub starts again is the run's, and
/// sets nothing off); kept from the hub (`false`), its mark stays as it
/// was, the run's or none.
#[test]
fn hm9_r2_a_routines_batch_reclaim_marks_only_what_it_hands_back_to_the_hub() {
    let mut w = World::new();
    let ops = w.project("Ops");
    let outcome = w.outcome(&ops, "Triage");
    let workhorse = w.project_role(&ops, ProjectRole::Workhorse);
    room(&mut w, &workhorse);
    let hive = w.hive(&ops);
    let watcher = watcher(&mut w, &ops);
    // Two of the member's items, each started by the hub, each worker's
    // turn over: both reclaimable.
    let mut started = Vec::new();
    for title in ["Start again", "Keep from the hub"] {
        let filed = w.ok(w.member(), Command::ItemFile(held_for(&outcome, title, &workhorse)));
        let item = filed_item(&filed);
        let worker = dispatched(&filed, &item);
        its_turn(&mut w, &worker);
        turn_over(&mut w, &worker);
        assert_eq!(w.item(&item).from_routine, None);
        started.push((item, worker));
    }
    let [(again, before), (kept, _)] = <[(ItemId, ThreadId); 2]>::try_from(started).unwrap();

    let check_in = hive_on_a_routines_turn(&mut w, &ops, &hive);
    batched(&w.ok(World::agent(&hive), batch(&ops, BatchAction::Reclaim, &again, None, Some(true))));
    assert_eq!(w.item(&again).from_routine.as_ref(), Some(&check_in), "handed back to the hub by the run: the run's");
    batched(&w.ok(World::agent(&hive), batch(&ops, BatchAction::Reclaim, &kept, None, Some(false))));
    assert_eq!(w.item(&kept).from_routine, None, "kept from the hub: its mark as it was");
    assert!(w.item(&kept).claim.is_none());
    if w.item(&again).claim.is_none() {
        turn_over(&mut w, &hive);
    }
    let worker = worker_of(&w, &again);
    assert_ne!(worker, before, "started again");
    assert_eq!(thread_row(&w, &worker).from_routine_turn.as_ref(), Some(&check_in), "begun on the run's behalf");
    assert_eq!(handoff(&w, &worker).from_routine.as_ref(), Some(&check_in), "its first message is the run's");
    let by_worker = w.ok(World::agent(&worker), Command::ItemFile(item_under(&outcome, "A sub-task")));
    assert!(!sets_off(&mut w, &watcher, filed_event(&by_worker)), "a routine's worker set a routine off");
}

/// M-b: the member's reclaim for the hub to start again (`auto_dispatch:
/// true`) of an item a routine's run had makes it the member's: the
/// worker the hub starts again is nobody's run's and sets routines off.
/// Kept from the hub (`false`), the run's item stays the run's.
#[test]
fn hm9_r2_a_members_batch_reclaim_clears_a_runs_mark_only_when_it_hands_back_to_the_hub() {
    let mut w = World::new();
    let ops = w.project("Ops");
    let outcome = w.outcome(&ops, "Triage");
    let workhorse = w.project_role(&ops, ProjectRole::Workhorse);
    room(&mut w, &workhorse);
    w.hive(&ops);
    let watcher = watcher(&mut w, &ops);
    // Two items the routine's run filed for the workhorse, each started by
    // the hub as the run's, each worker's turn over.
    let (maker, its_thread) = routine_thread(&mut w, &ops);
    its_turn(&mut w, &its_thread);
    let again = filed_item(&w.ok(World::agent(&its_thread), Command::ItemFile(held_for(&outcome, "Start again", &workhorse))));
    let kept = filed_item(&w.ok(World::agent(&its_thread), Command::ItemFile(held_for(&outcome, "Keep from the hub", &workhorse))));
    if w.item(&again).claim.is_none() || w.item(&kept).claim.is_none() {
        turn_over(&mut w, &its_thread);
    }
    let mut workers = Vec::new();
    for item in [&again, &kept] {
        assert_eq!(w.item(item).from_routine.as_ref(), Some(&maker));
        let worker = worker_of(&w, item);
        its_turn(&mut w, &worker);
        turn_over(&mut w, &worker);
        workers.push(worker);
    }

    batched(&w.ok(w.member(), batch(&ops, BatchAction::Reclaim, &kept, None, Some(false))));
    assert_eq!(w.item(&kept).from_routine.as_ref(), Some(&maker), "kept from the hub: still the run's");
    assert!(w.item(&kept).claim.is_none());

    batched(&w.ok(w.member(), batch(&ops, BatchAction::Reclaim, &again, None, Some(true))));
    assert_eq!(w.item(&again).from_routine, None, "handed back to the hub by the member: theirs");
    let worker = worker_of(&w, &again);
    assert_ne!(worker, workers[0], "started again");
    assert_eq!(thread_row(&w, &worker).from_routine_turn, None);
    assert_eq!(handoff(&w, &worker).from_routine, None);
    let by_worker = w.ok(World::agent(&worker), Command::ItemFile(item_under(&outcome, "Their sub-task")));
    assert!(sets_off(&mut w, &watcher, filed_event(&by_worker)), "a person's worker sets routines off");
}

/// Step 3 P2-2: a wake on a parked item that is not ready when it fires
/// (it still waits on another open item) tells Hive at once, not with what
/// a settle readied (`item_woken`'s own tell): a routine's wake as that
/// run's (its turn is the run's, and what it files sets nothing off), the
/// member's as nobody's (what it files sets routines off).
#[test]
fn hm9_r2_a_wake_on_an_item_not_ready_tells_hive_as_whoever_set_it() {
    for by_routine in [true, false] {
        let mut w = World::new();
        let ops = w.project("Ops");
        let outcome = w.outcome(&ops, "Triage");
        let hive = w.hive(&ops);
        let watcher = watcher(&mut w, &ops);
        let blocker = filed_item(&w.ok(w.member(), Command::ItemFile(item_under(&outcome, "Ship the fix first"))));
        let mut file = item_under(&outcome, "Look again later");
        file.waits_on = vec![waits_on_item(&blocker)];
        let item = filed_item(&w.ok(w.member(), Command::ItemFile(file)));
        w.ok(w.member(), Command::ItemPark(ItemPark { item: item.clone(), until: Some(w.now + 10 * DAY), event: None, epoch: None }));
        let mark = if by_routine {
            let maker = hive_on_a_routines_turn(&mut w, &ops, &hive);
            wake_in_an_hour(&mut w, World::agent(&hive), &item);
            turn_over(&mut w, &hive);
            Some(maker)
        } else {
            let member = w.member();
            wake_in_an_hour(&mut w, member, &item);
            None
        };
        drain(&mut w, &ops);

        w.pass(HOUR + MINUTE);
        let ticked = w.tick();
        assert!(!events_of(&ticked, EventKind::WakeFired).is_empty(), "routine {by_routine}");
        let row = w.item(&item);
        assert_eq!((row.state, row.open_waits().count()), (ItemState::Open, 1), "the premise: woken, not ready (it still waits)");
        assert_eq!(row.from_routine, mark, "routine {by_routine}");
        let (told, message) = told_with(&w, &ticked, "Woken: Look again later");
        assert_eq!(message.from_routine, mark, "routine {by_routine}: told as whoever woke it: {message:?}");
        let taking = turn_taking(&mut w, &told, &message.id);
        assert_eq!(taking.turn_routine, mark, "routine {by_routine}: Hive's turn on it");
        let filed = w.ok(World::agent(&told), Command::ItemFile(item_under(&outcome, "Found while looking")));
        assert_eq!(sets_off(&mut w, &watcher, filed_event(&filed)), !by_routine, "routine {by_routine}: a routine's turn sets nothing off; nobody's does");
    }
}

// ------------------------------------------------- HM-9 follow-up R3

const FAILED_FOR: &str = "the provider answered 529: overloaded";

/// A worker's turn that fails, as an outage fails it, what it waited with
/// taken: the events it brought.
fn fails(w: &mut World, worker: &ThreadId) -> Vec<Event> {
    its_turn(w, worker);
    assert_eq!(thread_row(w, worker).state, ThreadState::Running, "the premise: its turn runs");
    if let Some(took) = thread_row(w, worker).may_take().map(str::to_owned) {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: worker.clone(), message: took })).unwrap();
    }
    let turn = thread_row(w, worker).turn;
    w.hub(Command::HubTurnEnd(TurnEnd { thread: worker.clone(), turn, how: HowEnded::Failed, reason: Some(FAILED_FOR.into()) })).unwrap().events
}

/// The `hive.told` events whose why begins with `words`.
fn told_why<'a>(events: &'a [Event], words: &str) -> Vec<&'a Event> {
    events_of(events, EventKind::HiveTold).into_iter().filter(|e| e.detail["why"].as_str().is_some_and(|why| why.starts_with(words))).collect()
}

/// The events of `kind` about `item`.
fn about_item<'a>(events: &'a [Event], kind: EventKind, item: &ItemId) -> Vec<&'a Event> {
    events_of(events, kind).into_iter().filter(|e| e.row.id == item.as_str()).collect()
}

/// R3 §1.1: a wait resolved on an item a routine's run filed, by the
/// member, that leaves it not ready (it is still held until a person lets
/// it go: never a wait the record ends by rule), tells
/// Hive on that run's behalf: its turn on it is the run's, and what it
/// files there sets nothing off. The control: a person's item, its wait
/// resolved the same way, is told as nobody's, and what Hive files sets
/// routines off.
#[test]
fn hm9_r3_a_wait_resolved_on_a_routines_item_tells_hive_as_that_run() {
    for by_routine in [true, false] {
        let mut w = World::new();
        let ops = w.project("Ops");
        let outcome = w.outcome(&ops, "Triage");
        w.hive(&ops);
        let watcher = watcher(&mut w, &ops);
        let first = filed_item(&w.ok(w.member(), Command::ItemFile(item_under(&outcome, "Ship the fix"))));
        let mut file = item_under(&outcome, "Announce both");
        file.waits_on = vec![waits_on_item(&first)];
        let (item, mark) = if by_routine {
            let (maker, its_thread) = routine_thread(&mut w, &ops);
            its_turn(&mut w, &its_thread);
            let item = filed_item(&w.ok(World::agent(&its_thread), Command::ItemFile(file)));
            turn_over(&mut w, &its_thread);
            (item, Some(maker))
        } else {
            (filed_item(&w.ok(w.member(), Command::ItemFile(file))), None)
        };
        let hold = HoldSet { retention_sources: Default::default(), id: None, reason: "Until the venue is booked".into(), releases: Releases::Go { member: None }, items: vec![item.clone()] };
        w.ok(w.member(), Command::HoldSet(hold));
        assert_eq!(w.item(&item).from_routine, mark, "routine {by_routine}: the premise");
        drain(&mut w, &ops);

        let closed = w.close(&first, "Shipped");
        let row = w.item(&item);
        assert_eq!((row.state, row.open_waits().count()), (ItemState::Open, 1), "routine {by_routine}: the premise: one wait resolved, not ready");
        let said = told_why(&closed.events, "A wait resolved: Announce both");
        assert_eq!(said.len(), 1, "routine {by_routine}: {:?}", closed.events);
        assert_eq!(said[0].detail.get("routine").cloned(), mark.as_ref().map(|m| serde_json::json!(m)), "routine {by_routine}: {:?}", said[0]);
        let (told, message) = told_with(&w, &closed.events, "A wait resolved: Announce both");
        assert_eq!(message.from_routine, mark, "routine {by_routine}: told as the item's run: {message:?}");
        let taking = turn_taking(&mut w, &told, &message.id);
        assert_eq!(taking.turn_routine, mark, "routine {by_routine}: Hive's turn on it");
        let filed = w.ok(World::agent(&told), Command::ItemFile(item_under(&outcome, "Found while announcing")));
        assert_eq!(sets_off(&mut w, &watcher, filed_event(&filed)), !by_routine, "routine {by_routine}: a routine's turn sets nothing off; nobody's does");
    }
}

/// R3 §1.2 (a) and (b): a lease lapsing on an item a routine's run filed,
/// held by the worker the hub started for that run, and on a person's item
/// that same worker claimed, is the run's: `item.lease_lapsed` and
/// `item.auto_dispatch_off` say so, Hive is told of each as the run's, its
/// turn on it is the run's, and what it files sets nothing off.
#[test]
fn hm9_r3_a_lease_lapsing_on_a_routines_item_or_worker_tells_hive_as_that_run() {
    let mut w = World::new();
    let ops = w.project("Ops");
    let outcome = w.outcome(&ops, "Triage");
    let workhorse = w.project_role(&ops, ProjectRole::Workhorse);
    room(&mut w, &workhorse);
    w.hive(&ops);
    let watcher = watcher(&mut w, &ops);
    let (maker, its_thread) = routine_thread(&mut w, &ops);
    its_turn(&mut w, &its_thread);
    let theirs = filed_item(&w.ok(World::agent(&its_thread), Command::ItemFile(held_for(&outcome, "Follow the alert up", &workhorse))));
    if w.item(&theirs).claim.is_none() {
        turn_over(&mut w, &its_thread);
    }
    let worker = worker_of(&w, &theirs);
    assert_eq!(w.item(&theirs).from_routine.as_ref(), Some(&maker));
    assert!(w.item(&theirs).auto_dispatch, "the premise: the hub started it");
    assert_eq!(thread_row(&w, &worker).from_routine_turn.as_ref(), Some(&maker), "the premise: the run's worker");
    // A person's item, held for nobody, that the run's worker claims too.
    let plain = filed_item(&w.ok(w.member(), Command::ItemFile(item_under(&outcome, "Check the logs"))));
    w.claim(&worker, &plain, 10 * MINUTE).unwrap();
    assert_eq!(w.item(&plain).claim.map(|c| c.thread), Some(worker.clone()), "the premise: the run's worker holds it");
    drain(&mut w, &ops);

    w.pass(DEFAULT_ITEM_LEASE_MS + MINUTE);
    let ticked = w.tick();
    let lapsed = about_item(&ticked, EventKind::ItemLeaseLapsed, &theirs);
    assert_eq!(lapsed.len(), 1, "{:?}", ticked.iter().map(|e| e.kind).collect::<Vec<_>>());
    assert_eq!(lapsed[0].detail["routine"], serde_json::json!(maker), "lapsed on the run's behalf: {:?}", lapsed[0]);
    let off = about_item(&ticked, EventKind::ItemAutoDispatchOff, &theirs);
    assert_eq!(off.len(), 1, "{:?}", ticked.iter().map(|e| e.kind).collect::<Vec<_>>());
    assert_eq!(off[0].detail["routine"], serde_json::json!(maker), "turned off on the run's behalf: {:?}", off[0]);
    let lapsed = about_item(&ticked, EventKind::ItemLeaseLapsed, &plain);
    assert_eq!(lapsed.len(), 1);
    assert_eq!(lapsed[0].detail["routine"], serde_json::json!(maker), "the run's worker's lease: the run's: {:?}", lapsed[0]);
    for words in ["A lease lapsed: Follow the alert up", "A lease lapsed: Check the logs"] {
        let said = told_why(&ticked, words);
        assert_eq!(said.len(), 1, "{words}: {ticked:?}");
        assert_eq!(said[0].detail["routine"], serde_json::json!(maker), "{words}: {:?}", said[0]);
    }
    let (_, of_plain) = told_with(&w, &ticked, "A lease lapsed: Check the logs");
    assert_eq!(of_plain.from_routine.as_ref(), Some(&maker), "the run's worker's lapse: told as the run's: {of_plain:?}");
    let (told, message) = told_with(&w, &ticked, "A lease lapsed: Follow the alert up");
    assert_eq!(message.from_routine.as_ref(), Some(&maker), "told as the run's: {message:?}");
    let taking = turn_taking(&mut w, &told, &message.id);
    assert_eq!(taking.turn_routine.as_ref(), Some(&maker), "Hive's turn on it is the run's");
    let filed = w.ok(World::agent(&told), Command::ItemFile(item_under(&outcome, "Placed by hand instead")));
    assert!(!sets_off(&mut w, &watcher, filed_event(&filed)), "the run's Hive turn set a routine off");
}

/// Fix C (P1-1) under invariant 9: a lapse Hive was told as a routine's
/// run's, its worker waiting in the queue for Hive's room, is taken back
/// once the item is claimed again: the worker, which never ran, is
/// archived, and its wait is cancelled as that run's, once.
#[test]
fn hm9_a_runs_lapse_taken_back_while_its_worker_waits_cancels_that_wait_as_the_runs() {
    let mut w = World::new();
    let ops = w.project("Ops");
    let outcome = w.outcome(&ops, "Triage");
    let workhorse = w.project_role(&ops, ProjectRole::Workhorse);
    room(&mut w, &workhorse);
    w.hive(&ops);
    let (maker, its_thread) = routine_thread(&mut w, &ops);
    its_turn(&mut w, &its_thread);
    let theirs = filed_item(&w.ok(World::agent(&its_thread), Command::ItemFile(held_for(&outcome, "Follow the alert up", &workhorse))));
    if w.item(&theirs).claim.is_none() {
        turn_over(&mut w, &its_thread);
    }
    let worker = worker_of(&w, &theirs);
    let plain = filed_item(&w.ok(w.member(), Command::ItemFile(item_under(&outcome, "Check the logs"))));
    w.claim(&worker, &plain, 10 * MINUTE).unwrap();
    drain(&mut w, &ops);

    w.pass(DEFAULT_ITEM_LEASE_MS + MINUTE);
    let ticked = w.tick();
    let (told, message) = told_with(&w, &ticked, "A lease lapsed: Follow the alert up");
    assert_eq!(message.from_routine.as_ref(), Some(&maker), "the premise: told as the run's: {message:?}");
    // Another Hive worker runs (the person's item's), with room for one.
    let (busy, _) = told_with(&w, &ticked, "A lease lapsed: Check the logs");
    assert_ne!(busy, told, "the premise: a worker each");
    its_turn(&mut w, &busy);
    assert_eq!(thread_row(&w, &busy).state, ThreadState::Running, "the premise: it runs");
    let hive = w.project_role(&ops, ProjectRole::Hive);
    at_once(&mut w, &hive, 1);
    let wanted = w.hub(Command::HubTurnWanted(TurnWanted { thread: told.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    assert!(matches!(wanted.output, Output::Queued { .. }), "the premise: it waits for room: {:?}", wanted.output);
    assert_eq!(thread_row(&w, &told).turn_routine.as_ref(), Some(&maker), "the premise: its wait is the run's");

    let again = w.thread_in(&ops, &workhorse, "Again");
    let claimed = w.ok(World::agent(&again), Command::ItemClaim(ItemClaim { item: theirs.clone(), thread: None, lease: HOUR }));
    assert_eq!(thread_row(&w, &told).state, ThreadState::Archived);
    let key = Runner::Thread { thread: told.clone() }.key();
    assert!(w.store.find::<QueueEntry>(&key).unwrap().is_none(), "no wait left dangling");
    let cancelled: Vec<&Event> = events_of(&claimed.events, EventKind::QueueCancelled).into_iter().filter(|e| e.row.id == key).collect();
    assert_eq!(cancelled.len(), 1, "{:?}", claimed.events.iter().map(|e| e.kind).collect::<Vec<_>>());
    assert_eq!(cancelled[0].detail["routine"], serde_json::json!(maker), "cancelled as the run's: {:?}", cancelled[0]);
}

/// R3 §1.2 (c), the control: a person's item, held by the worker the hub
/// started for it, lapses as nobody's: no routine on its events or on what
/// Hive is told, and what Hive files on it sets routines off.
#[test]
fn hm9_r3_a_lease_lapsing_on_a_persons_item_tells_hive_as_nobodys_run() {
    let mut w = World::new();
    let ops = w.project("Ops");
    let outcome = w.outcome(&ops, "Triage");
    let workhorse = w.project_role(&ops, ProjectRole::Workhorse);
    room(&mut w, &workhorse);
    w.hive(&ops);
    let watcher = watcher(&mut w, &ops);
    let item = filed_item(&w.ok(w.member(), Command::ItemFile(held_for(&outcome, "Follow the alert up", &workhorse))));
    let worker = worker_of(&w, &item);
    assert_eq!(thread_row(&w, &worker).from_routine_turn, None, "the premise: nobody's worker");
    drain(&mut w, &ops);

    w.pass(DEFAULT_ITEM_LEASE_MS + MINUTE);
    let ticked = w.tick();
    let lapsed = about_item(&ticked, EventKind::ItemLeaseLapsed, &item);
    assert_eq!(lapsed.len(), 1, "{:?}", ticked.iter().map(|e| e.kind).collect::<Vec<_>>());
    assert!(lapsed[0].detail.get("routine").is_none(), "nobody's: {:?}", lapsed[0]);
    let off = about_item(&ticked, EventKind::ItemAutoDispatchOff, &item);
    assert_eq!(off.len(), 1);
    assert!(off[0].detail.get("routine").is_none(), "nobody's: {:?}", off[0]);
    let (told, message) = told_with(&w, &ticked, "A lease lapsed: Follow the alert up");
    assert_eq!(message.from_routine, None, "{message:?}");
    let taking = turn_taking(&mut w, &told, &message.id);
    assert_eq!(taking.turn_routine, None);
    let filed = w.ok(World::agent(&told), Command::ItemFile(item_under(&outcome, "Placed by hand instead")));
    assert!(sets_off(&mut w, &watcher, filed_event(&filed)), "nobody's Hive turn sets routines off");
}

/// R3 §1.3: a routine's Hive turn that ends leaving one item it filed
/// unplaced tells Hive as that run's: `hive.told` says so, the message is
/// the run's and names the item, Hive's turn on it is the run's, and what
/// it files there sets nothing off.
#[test]
fn hm9_r3_a_routines_hive_turn_leaving_an_item_unplaced_tells_hive_as_that_run() {
    let mut w = World::new();
    let ops = w.project("Ops");
    let outcome = w.outcome(&ops, "Triage");
    let hive = w.hive(&ops);
    let watcher = watcher(&mut w, &ops);
    let maker = hive_on_a_routines_turn(&mut w, &ops, &hive);
    let item = filed_item(&w.ok(World::agent(&hive), Command::ItemFile(item_under(&outcome, "Look into the alert"))));
    assert_eq!(w.item(&item).from_routine.as_ref(), Some(&maker));
    drain(&mut w, &ops);

    let ended = turn_over(&mut w, &hive);
    assert!(w.item(&item).claim.is_none(), "the premise: left unplaced");
    let why = "A Hive turn ended leaving 1 item it filed unplaced";
    let said = told_why(&ended, why);
    assert_eq!(said.len(), 1, "{ended:?}");
    assert_eq!(said[0].detail["why"], why);
    assert_eq!(said[0].detail["routine"], serde_json::json!(maker), "{:?}", said[0]);
    let (told, message) = told_with(&w, &ended, why);
    assert_eq!(message.from_routine.as_ref(), Some(&maker), "told as the run's: {message:?}");
    assert!(message.text.contains(item.as_str()), "names it: {}", message.text);
    let taking = turn_taking(&mut w, &told, &message.id);
    assert_eq!(taking.turn_routine.as_ref(), Some(&maker), "Hive's turn on it is the run's");
    let filed = w.ok(World::agent(&told), Command::ItemFile(item_under(&outcome, "Placed by hand instead")));
    assert!(!sets_off(&mut w, &watcher, filed_event(&filed)), "the run's Hive turn set a routine off");
}

/// R3 §1.3: a routine's Hive turn that ends leaving items across outcomes
/// unplaced, while nobody's project check-in waits to be taken up, tells
/// them to Hive together as that run's, never in that check-in's unmarked
/// message: one message of the run's naming both, with the routine's
/// reaction line, and the turn that takes it is the run's.
#[test]
fn hm9_r3_a_routines_hive_turn_leaving_items_unplaced_is_never_in_a_waiting_check_ins_unmarked_message() {
    let mut w = World::new();
    let ops = w.project("Ops");
    let triage = w.outcome(&ops, "Triage");
    let release = w.outcome(&ops, "Release");
    let hive = w.hive(&ops);
    let watcher = watcher(&mut w, &ops);
    // Nobody's check-in of the project, waiting to be taken up.
    w.ok(w.member(), Command::ItemFile(item_under(&triage, "Earlier work")));
    drain(&mut w, &ops);
    w.pass(10 * MINUTE);
    w.tick();
    let check_in = w.store.find::<Project>(ops.as_str()).unwrap().unwrap().check_in.expect("the premise: a check-in opened");
    let waiting = thread_row(&w, &check_in);
    assert!(waiting.state != ThreadState::Running && !waiting.queued.is_empty(), "the premise: waiting to be taken up: {waiting:?}");

    let maker = hive_on_a_routines_turn(&mut w, &ops, &hive);
    let first = filed_item(&w.ok(World::agent(&hive), Command::ItemFile(item_under(&triage, "Look into the alert"))));
    let second = filed_item(&w.ok(World::agent(&hive), Command::ItemFile(item_under(&release, "Check the release"))));
    let ended = turn_over(&mut w, &hive);
    let why = "A Hive turn ended leaving 2 items it filed unplaced";
    let said = told_why(&ended, why);
    assert_eq!(said.len(), 1, "{ended:?}");
    assert_eq!(said[0].detail["routine"], serde_json::json!(maker), "{:?}", said[0]);
    let (told, message) = told_with(&w, &ended, why);
    assert_eq!(message.from_routine.as_ref(), Some(&maker), "told as the run's: {message:?}");
    for item in [&first, &second] {
        assert!(message.text.contains(item.as_str()), "{item} named: {}", message.text);
    }
    assert!(message.text.contains(pill_record::ROUTINE_REACT_LINE), "a routine's turn's reaction: {}", message.text);
    for queued in thread_row(&w, &check_in).queued.iter().filter(|m| m.from_routine.is_none()) {
        assert!(!queued.text.contains(why), "never in nobody's check-in: {}", queued.text);
    }
    let taking = turn_taking(&mut w, &told, &message.id);
    assert_eq!(taking.turn_routine.as_ref(), Some(&maker), "the turn that takes it is the run's");
    let filed = w.ok(World::agent(&told), Command::ItemFile(item_under(&triage, "Placed by hand instead")));
    assert!(!sets_off(&mut w, &watcher, filed_event(&filed)), "the run's Hive turn set a routine off");
}

/// R3 §1.3, the control: the member's Hive turn that ends leaving an item
/// it filed unplaced wakes a check-in as nobody's, and what that turn
/// files sets routines off.
#[test]
fn hm9_r3_a_members_hive_turn_leaving_an_item_unplaced_tells_hive_as_nobodys_run() {
    let mut w = World::new();
    let ops = w.project("Ops");
    let outcome = w.outcome(&ops, "Triage");
    let hive = w.hive(&ops);
    let watcher = watcher(&mut w, &ops);
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: hive.clone(), text: "Place the work.".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    its_turn(&mut w, &hive);
    assert_eq!(thread_row(&w, &hive).turn_routine, None, "the premise: the member's turn");
    let item = filed_item(&w.ok(World::agent(&hive), Command::ItemFile(item_under(&outcome, "Look into the alert"))));
    assert_eq!(w.item(&item).from_routine, None);
    drain(&mut w, &ops);

    let ended = turn_over(&mut w, &hive);
    let why = "A Hive turn ended leaving 1 item it filed unplaced";
    let said = told_why(&ended, why);
    assert_eq!(said.len(), 1, "{ended:?}");
    assert!(said[0].detail.get("routine").is_none(), "nobody's: {:?}", said[0]);
    let (told, message) = told_with(&w, &ended, why);
    assert_eq!(message.from_routine, None, "{message:?}");
    let taking = turn_taking(&mut w, &told, &message.id);
    assert_eq!(taking.turn_routine, None);
    let filed = w.ok(World::agent(&told), Command::ItemFile(item_under(&outcome, "Placed by hand instead")));
    assert!(sets_off(&mut w, &watcher, filed_event(&filed)), "nobody's Hive turn sets routines off");
}

/// R3 §1.4 (a): the worker the hub started for a routine's run fails
/// holding its claim: Hive is told as that run's, with the routine's
/// reaction line, its turn on it is the run's, and what it files sets
/// nothing off.
#[test]
fn hm9_r3_a_routines_worker_failing_holding_claims_tells_hive_as_that_run() {
    let mut w = World::new();
    let ops = w.project("Ops");
    let outcome = w.outcome(&ops, "Triage");
    let workhorse = w.project_role(&ops, ProjectRole::Workhorse);
    room(&mut w, &workhorse);
    w.hive(&ops);
    let watcher = watcher(&mut w, &ops);
    let (maker, its_thread) = routine_thread(&mut w, &ops);
    its_turn(&mut w, &its_thread);
    let item = filed_item(&w.ok(World::agent(&its_thread), Command::ItemFile(held_for(&outcome, "Follow the alert up", &workhorse))));
    if w.item(&item).claim.is_none() {
        turn_over(&mut w, &its_thread);
    }
    let worker = worker_of(&w, &item);
    assert_eq!(thread_row(&w, &worker).from_routine_turn.as_ref(), Some(&maker), "the premise: the run's worker");
    drain(&mut w, &ops);

    let failed = fails(&mut w, &worker);
    let said = told_why(&failed, "A worker failed holding its claim");
    assert_eq!(said.len(), 1, "{failed:?}");
    assert_eq!(said[0].detail["routine"], serde_json::json!(maker), "{:?}", said[0]);
    let (told, message) = told_with(&w, &failed, "A worker failed holding its claim");
    assert_eq!(message.from_routine.as_ref(), Some(&maker), "told as the run's: {message:?}");
    assert!(message.text.contains(item.as_str()), "{}", message.text);
    assert!(message.text.contains(pill_record::ROUTINE_REACT_LINE), "a routine's turn's reaction: {}", message.text);
    let taking = turn_taking(&mut w, &told, &message.id);
    assert_eq!(taking.turn_routine.as_ref(), Some(&maker), "Hive's turn on it is the run's");
    let filed = w.ok(World::agent(&told), Command::ItemFile(item_under(&outcome, "Re-placed by hand")));
    assert!(!sets_off(&mut w, &watcher, filed_event(&filed)), "the run's Hive turn set a routine off");
}

/// R3 §1.4 (b): nobody's worker fails holding a person's item and one a
/// routine's run filed: told apart by mark, nobody's message naming only
/// the person's item, the run's only the run's (with the routine's
/// reaction line).
#[test]
fn hm9_r3_a_persons_worker_failing_holding_mixed_claims_tells_each_mark_apart() {
    let mut w = World::new();
    let ops = w.project("Ops");
    let outcome = w.outcome(&ops, "Triage");
    let workhorse = w.project_role(&ops, ProjectRole::Workhorse);
    w.hive(&ops);
    let (maker, its_thread) = routine_thread(&mut w, &ops);
    its_turn(&mut w, &its_thread);
    let theirs = filed_item(&w.ok(World::agent(&its_thread), Command::ItemFile(item_under(&outcome, "Follow the alert up"))));
    turn_over(&mut w, &its_thread);
    let plain = filed_item(&w.ok(w.member(), Command::ItemFile(item_under(&outcome, "Print the menus"))));
    let worker = w.thread_in(&ops, &workhorse, "Worker");
    for item in [&theirs, &plain] {
        w.claim(&worker, item, 50 * HOUR).unwrap();
    }
    assert_eq!(w.item(&theirs).from_routine.as_ref(), Some(&maker), "the premise");
    assert_eq!(w.item(&plain).from_routine, None, "the premise");
    drain(&mut w, &ops);

    let failed = fails(&mut w, &worker);
    let said = told_why(&failed, "A worker failed holding its claim");
    assert_eq!(said.len(), 2, "told apart: {failed:?}");
    assert_eq!(said.iter().filter(|e| e.detail["routine"] == serde_json::json!(maker)).count(), 1, "{said:?}");
    assert_eq!(said.iter().filter(|e| e.detail.get("routine").is_none()).count(), 1, "{said:?}");
    let (_, of_plain) = told_with(&w, &failed, "Print the menus");
    assert_eq!(of_plain.from_routine, None, "{of_plain:?}");
    assert!(!of_plain.text.contains("Follow the alert up"), "the run's item never in nobody's: {}", of_plain.text);
    let (_, of_theirs) = told_with(&w, &failed, "Follow the alert up");
    assert_eq!(of_theirs.from_routine.as_ref(), Some(&maker), "{of_theirs:?}");
    assert!(!of_theirs.text.contains("Print the menus"), "nobody's item never in the run's: {}", of_theirs.text);
    assert!(of_theirs.text.contains(pill_record::ROUTINE_REACT_LINE), "{}", of_theirs.text);
}

/// R3 §1.4 (c), the control: nobody's worker fails holding a person's
/// item: told as nobody's, and what Hive files on it sets routines off.
#[test]
fn hm9_r3_a_persons_worker_failing_holding_claims_tells_hive_as_nobodys_run() {
    let mut w = World::new();
    let ops = w.project("Ops");
    let outcome = w.outcome(&ops, "Triage");
    let workhorse = w.project_role(&ops, ProjectRole::Workhorse);
    w.hive(&ops);
    let watcher = watcher(&mut w, &ops);
    let item = filed_item(&w.ok(w.member(), Command::ItemFile(item_under(&outcome, "Print the menus"))));
    let worker = w.thread_in(&ops, &workhorse, "Worker");
    w.claim(&worker, &item, 50 * HOUR).unwrap();
    drain(&mut w, &ops);

    let failed = fails(&mut w, &worker);
    let said = told_why(&failed, "A worker failed holding its claim");
    assert_eq!(said.len(), 1, "{failed:?}");
    assert!(said[0].detail.get("routine").is_none(), "nobody's: {:?}", said[0]);
    let (told, message) = told_with(&w, &failed, "A worker failed holding its claim");
    assert_eq!(message.from_routine, None, "{message:?}");
    let taking = turn_taking(&mut w, &told, &message.id);
    assert_eq!(taking.turn_routine, None);
    let filed = w.ok(World::agent(&told), Command::ItemFile(item_under(&outcome, "Re-placed by hand")));
    assert!(sets_off(&mut w, &watcher, filed_event(&filed)), "nobody's Hive turn sets routines off");
}

/// Step 3 P2-1: a person's item the member's Hive turn left unplaced, in
/// the same Hive discussion where a routine's turn runs and ends later, is
/// never told as that run's: it stays nobody's (held back here by the
/// check-in already waiting for it), and no message of the run's names it.
#[test]
fn hm9_r3_a_routines_hive_turn_never_marks_a_persons_item_an_earlier_turn_left_unplaced() {
    let mut w = World::new();
    let ops = w.project("Ops");
    let outcome = w.outcome(&ops, "Triage");
    let hive = w.hive(&ops);
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: hive.clone(), text: "Place the work.".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    its_turn(&mut w, &hive);
    assert_eq!(thread_row(&w, &hive).turn_routine, None, "the premise: the member's turn");
    let theirs = filed_item(&w.ok(World::agent(&hive), Command::ItemFile(item_under(&outcome, "Look into the alert"))));
    assert_eq!(w.item(&theirs).from_routine, None);
    let first = turn_over(&mut w, &hive);
    assert_eq!(told_why(&first, "A Hive turn ended leaving 1 item").len(), 1, "the premise: told as nobody's: {first:?}");
    assert!(w.item(&theirs).claim.is_none(), "the premise: still unplaced");

    // A routine's run turns in the same Hive discussion: the turn that takes
    // its message (any before it run first, to their end) is the run's.
    let to_hive = RoutineDoes::Turn { text: "Place the ready work.".into(), thread: None, role: None, to: RoutineTarget::Thread { thread: hive.clone() }, model: None, harness: None, effort: None, speed: None };
    let maker: RoutineId = made(&w.ok(w.member(), Command::RoutineCreate(create(&ops, "Check-in", RoutineWhen::Manual, to_hive))));
    w.ok(w.member(), Command::RoutineRunNow(OnRoutine { routine: maker.clone() }));
    let message = thread_row(&w, &hive).queued.iter().find(|m| m.from_routine.as_ref() == Some(&maker)).expect("the run's message waits for Hive").id.clone();
    let taking = turn_taking(&mut w, &hive, &message);
    assert_eq!(taking.turn_routine.as_ref(), Some(&maker), "the premise: Hive's turn is the run's");
    let ended = turn_over(&mut w, &hive);
    for said in told_why(&ended, "A Hive turn ended leaving") {
        assert!(said.detail.get("routine").is_none(), "a person's item never told as the run's: {said:?}");
    }
    let threads = w.store.all::<Thread>().unwrap();
    for message in threads.iter().filter(|t| t.project.as_ref() == Some(&ops)).flat_map(|t| t.queued.iter()) {
        if message.from_routine.as_ref() == Some(&maker) {
            assert!(!message.text.contains(theirs.as_str()), "no message of the run's names it: {}", message.text);
        }
    }
    assert_eq!(w.item(&theirs).from_routine, None, "still nobody's");
}

/// `hive`'s ask about `item`, for the member: a blocking one, or one for the
/// item's gate.
fn asks_about(w: &mut World, hive: &ThreadId, item: &ItemId, gate: Option<&str>) -> AskId {
    let mut part = PartKind::Approve.example();
    part["id"] = "p1".into();
    let args = serde_json::json!({ "title": "Go ahead?", "item": item, "to": w.owner, "blocking": gate.is_none(), "gate": gate, "parts": [part], "context": "Hive asks so its work can go on: this ask is a test fixture." });
    let raise = serde_json::from_value(serde_json::json!({ "name": "ask.raise", "args": args })).unwrap();
    made(&w.ok(World::agent(hive), raise))
}

fn says_yes(w: &mut World, ask: &AskId) {
    let yes = serde_json::json!({ "name": "ask.answer", "args": { "ask": ask, "part": "p1", "value": { "kind": "yes" }, "through": "the app" } });
    w.ok(w.member(), serde_json::from_value(yes).unwrap());
    assert_eq!(w.ask(ask).state, AskState::Answered, "the premise");
}

/// An item an ask held back, the ask answered, is left to its asker only
/// within one provenance: never a routine's run's item to a Hive thread
/// people share, whose next turn is nobody's run's, nor to that thread while
/// it runs another routine's turn; and never a person's item to a turn of a
/// routine's run. None of those turns answers for it as it ends.
#[test]
fn hm9_an_item_an_ask_held_back_is_never_left_to_its_asker_across_a_runs_bounds() {
    // A run's item, its ask answered between turns.
    let mut w = World::new();
    let ops = w.project("Ops");
    let outcome = w.outcome(&ops, "Triage");
    let hive = w.hive(&ops);
    let workhorse = w.project_role(&ops, ProjectRole::Workhorse);
    let opted_out = |title: &str, gate: &[&str]| {
        let mut file = held_for(&outcome, title, &workhorse);
        file.auto_dispatch = Some(false);
        file.gate = gate.iter().map(|g| (*g).to_owned()).collect();
        file
    };
    let maker = hive_on_a_routines_turn(&mut w, &ops, &hive);
    let item = filed_item(&w.ok(World::agent(&hive), Command::ItemFile(opted_out("Raise the quota", &[]))));
    assert_eq!(w.item(&item).from_routine.as_ref(), Some(&maker), "the premise: the run's");
    let ask = asks_about(&mut w, &hive, &item, None);
    let ended = turn_over(&mut w, &hive);
    assert!(told_why(&ended, LEFT).is_empty(), "the premise: it waits on the ask");
    says_yes(&mut w, &ask);
    assert_eq!(w.item(&item).placing, None, "not left to a thread people share");
    its_turn(&mut w, &hive);
    assert_eq!(thread_row(&w, &hive).turn_routine, None, "the premise: nobody's run's turn");
    let ended = turn_over(&mut w, &hive);
    assert!(told_why(&ended, LEFT).is_empty(), "{ended:?}");

    // A person's item and a run's, each held by an ask for its gate that is
    // answered while the thread runs another routine's turn.
    for persons in [true, false] {
        let gate = BUILT_IN_GATES[2];
        let title = if persons { "Book the venue" } else { "Rotate the keys" };
        if persons {
            w.ok(w.member(), Command::ThreadSend(ThreadText { thread: hive.clone(), text: "File it.".into(), mentions: Vec::new(), execution_target: None, draft: None }));
            its_turn(&mut w, &hive);
        } else {
            hive_on_a_routines_turn(&mut w, &ops, &hive);
        }
        let item = filed_item(&w.ok(World::agent(&hive), Command::ItemFile(opted_out(title, &[gate]))));
        assert_eq!(w.item(&item).from_routine.is_none(), persons, "the premise");
        let ask = asks_about(&mut w, &hive, &item, Some(gate));
        let ended = turn_over(&mut w, &hive);
        assert!(told_why(&ended, LEFT).is_empty(), "the premise: gated");

        hive_on_a_routines_turn(&mut w, &ops, &hive);
        says_yes(&mut w, &ask);
        assert!(w.item(&item).gate.is_empty(), "the premise: lifted");
        assert_eq!(w.item(&item).placing, None, "{title}: not that turn's");
        let ended = turn_over(&mut w, &hive);
        assert!(told_why(&ended, LEFT).is_empty(), "{title}: {ended:?}");
        its_turn(&mut w, &hive);
        turn_over(&mut w, &hive);
    }
}

/// A long-lived Hive thread's later turn never brings up what it filed in an
/// earlier one: two items a routine's Hive turn filed and parked wake with a
/// third (not its own) and go to the outcome's worker. While that worker is
/// mid-turn, the filer ends another turn, of nothing to do with them: nobody
/// is told, and nothing waits behind the worker's turn. The worker has the
/// three wait on a hold and ends its turn: no other turn comes for them.
#[test]
fn hm9_a_hive_threads_later_turn_never_tells_the_outcomes_worker_of_what_it_filed_before() {
    let mut w = World::new();
    let ops = w.project("Ops");
    let outcome = w.outcome(&ops, "Triage");
    let hive = w.hive(&ops);
    let third = parked_for_nobody(&mut w, &outcome, "Rotate the token");
    let maker = hive_on_a_routines_turn(&mut w, &ops, &hive);
    let own: Vec<ItemId> = ["Raise the quota", "Fix the alert"]
        .into_iter()
        .map(|title| {
            let item = filed_item(&w.ok(World::agent(&hive), Command::ItemFile(item_under(&outcome, title))));
            let until = w.now + HOUR;
            w.ok(World::agent(&hive), Command::ItemPark(ItemPark { item: item.clone(), until: Some(until), event: None, epoch: None }));
            item
        })
        .collect();
    wake_in_an_hour(&mut w, World::agent(&hive), &third);
    let first = turn_over(&mut w, &hive);
    assert!(told_why(&first, LEFT).is_empty(), "parked, not left: {first:?}");
    drain(&mut w, &ops);

    // They wake together: the outcome's worker is told, as the run's.
    w.pass(HOUR + MINUTE);
    let ticked = w.tick();
    let (worker, message) = told_with(&w, &ticked, "Woken: Raise the quota");
    assert_eq!(thread_row(&w, &worker).origin.hub_scope(), Some(&ReactionScope::Outcome { outcome: outcome.clone() }), "the premise: the outcome's worker");
    let all = [&own[0], &own[1], &third];
    for item in all {
        let row = w.item(item);
        assert!(message.text.contains(&row.title), "told of all three: {}", message.text);
        assert_eq!((row.state, row.from_routine.as_ref(), row.placing.as_ref()), (ItemState::Open, Some(&maker), None), "the premise: ready, the run's, reserved for nobody");
    }
    turn_taking(&mut w, &worker, &message.id);
    w.hub(Command::HubQueuedSent(QueuedOne { thread: worker.clone(), message: message.id.clone() })).unwrap();
    assert!(thread_row(&w, &worker).queued.is_empty(), "the premise: its turn took all it was told");

    // The filer's next run, meanwhile, touches none of them.
    w.ok(w.member(), Command::RoutineRunNow(OnRoutine { routine: maker.clone() }));
    its_turn(&mut w, &hive);
    assert_eq!(thread_row(&w, &hive).state, ThreadState::Running, "the premise");
    let later = turn_over(&mut w, &hive);
    assert!(events_of(&later, EventKind::HiveTold).is_empty(), "nobody is told: {later:?}");
    assert!(thread_row(&w, &worker).queued.is_empty(), "nothing waits behind the worker's turn: {:?}", thread_row(&w, &worker).queued);

    // The worker has them wait, and its turn's end is the last of it.
    let hold = HoldSet { retention_sources: Default::default(), id: None, reason: "Until the vendor replies".into(), releases: Releases::Go { member: None }, items: all.into_iter().cloned().collect() };
    w.ok(World::agent(&worker), Command::HoldSet(hold));
    for item in all {
        let row = w.item(item);
        assert_eq!((row.state, row.open_waits().count()), (ItemState::Open, 1), "open still, and waiting");
    }
    let ended = turn_over(&mut w, &worker);
    assert!(events_of(&ended, EventKind::HiveTold).is_empty(), "{ended:?}");
    assert!(events_of(&ended, EventKind::ThreadCreated).is_empty(), "{ended:?}");
    let row = thread_row(&w, &worker);
    assert!(row.queued.is_empty() && !matches!(row.state, ThreadState::Running | ThreadState::Queued), "no second turn: {row:?}");
}

/// Step 3 m4: the worker the hub started for a routine's run fails holding
/// only a person's item it claimed: Hive is told as that run's (the
/// worker's own mark), and what its turn files sets nothing off.
#[test]
fn hm9_r3_a_routines_worker_failing_holding_a_persons_item_tells_hive_as_that_run() {
    let mut w = World::new();
    let ops = w.project("Ops");
    let outcome = w.outcome(&ops, "Triage");
    let workhorse = w.project_role(&ops, ProjectRole::Workhorse);
    room(&mut w, &workhorse);
    w.hive(&ops);
    let watcher = watcher(&mut w, &ops);
    let (maker, its_thread) = routine_thread(&mut w, &ops);
    its_turn(&mut w, &its_thread);
    let started = filed_item(&w.ok(World::agent(&its_thread), Command::ItemFile(held_for(&outcome, "Follow the alert up", &workhorse))));
    if w.item(&started).claim.is_none() {
        turn_over(&mut w, &its_thread);
    }
    let worker = worker_of(&w, &started);
    assert_eq!(thread_row(&w, &worker).from_routine_turn.as_ref(), Some(&maker), "the premise: the run's worker");
    let plain = filed_item(&w.ok(w.member(), Command::ItemFile(item_under(&outcome, "Check the logs"))));
    w.claim(&worker, &plain, 50 * HOUR).unwrap();
    w.close(&started, "Followed up");
    assert_eq!(w.item(&plain).from_routine, None, "the premise: a person's item");
    assert_eq!(w.item(&plain).claim.map(|c| c.thread), Some(worker.clone()), "the premise: the run's worker holds only it");
    drain(&mut w, &ops);

    let failed = fails(&mut w, &worker);
    let said = told_why(&failed, "A worker failed holding its claim");
    assert_eq!(said.len(), 1, "{failed:?}");
    assert_eq!(said[0].detail["routine"], serde_json::json!(maker), "{:?}", said[0]);
    let (told, message) = told_with(&w, &failed, "A worker failed holding its claim");
    assert_eq!(message.from_routine.as_ref(), Some(&maker), "told as the worker's run: {message:?}");
    assert!(message.text.contains(plain.as_str()), "{}", message.text);
    let taking = turn_taking(&mut w, &told, &message.id);
    assert_eq!(taking.turn_routine.as_ref(), Some(&maker), "Hive's turn on it is the run's");
    let filed = w.ok(World::agent(&told), Command::ItemFile(item_under(&outcome, "Re-placed by hand")));
    assert!(!sets_off(&mut w, &watcher, filed_event(&filed)), "the run's Hive turn set a routine off");
}
