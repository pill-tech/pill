//! What one change readies for Hive to place wakes it once a project
//! (`itm_01MAA5GEV5J8R5B1NF21Z4ZE37`, `itm_01MAA9VD86ME0YGQW0NCYR3EAC`).
//!
//! One close (a hold released, an ask answered) that resolves the last wait
//! of two or more items Hive places, or ends their check-in holds, used to
//! open one hidden Hive worker per item in the same instant: two Hive
//! threads racing to claim and place what one close readied. Now the
//! wakes wait for the settle's events to rest and go out once a project:
//! one item to its own worker (HM-2, as before), more to the worker of the
//! outcome they share, else the project's check-in. A micro check-in the
//! same change opened (a burst of closes) takes them all in: no second Hive
//! thread beside it.
//!
//! Run with `cargo nextest run -p pill-record --test items unblock_wake_coalescing::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::{EVENT_COALESCE_MS, DISPATCH_LINE, MICRO_CHECK_IN_LINE, REACT_LINE, TOLD};

/// The hub's cap on lines folded into a worker not yet taken up
/// (`hub::MAX_FOLDED_LINES`).
const MAX_FOLDED_LINES: usize = 24;

// ----------------------------------------------------------------- setup

fn thread_row(w: &World, id: &ThreadId) -> Thread {
    w.store.find::<Thread>(id.as_str()).unwrap().unwrap()
}

struct Launch {
    project: ProjectId,
    outcome: OutcomeId,
    hive: ThreadId,
    workhorse: RoleId,
}

fn launch(w: &mut World, name: &str) -> Launch {
    let project = w.project(name);
    let outcome = w.outcome(&project, "The press kit");
    let workhorse = w.project_role(&project, ProjectRole::Workhorse);
    let hive = w.hive(&project);
    Launch { project, outcome, hive, workhorse }
}

/// An item held for `role` that Hive places itself (never started by the
/// hub: `auto_dispatch` off), as the Orbix parents were.
fn held_for(outcome: &OutcomeId, title: &str, role: &RoleId) -> ItemFile {
    let mut file = item_under(outcome, title);
    file.holder = Some(Holder::Agent { role: Some(role.clone()) });
    file.auto_dispatch = Some(false);
    file
}

/// A dependency the member holds: never Hive's to place, so filing it
/// wakes nobody.
fn dependency(w: &mut World, outcome: &OutcomeId, title: &str) -> ItemId {
    let mut file = item_under(outcome, title);
    file.holder = Some(Holder::Member { member: w.owner.clone() });
    w.file(w.member(), file).0
}

/// An item Hive places, waiting on `on`.
fn waiter(w: &mut World, outcome: &OutcomeId, title: &str, role: &RoleId, on: Vec<NewWait>) -> ItemId {
    let mut file = held_for(outcome, title, role);
    file.waits_on = on;
    w.file(w.member(), file).0
}

/// A check-in hold on `item` that `release`'s close ends.
fn hold_until(w: &mut World, hive: &ThreadId, item: &ItemId, release: &ItemId) {
    w.ok(
        World::agent(hive),
        Command::ProjectSetCheckInLedger(ProjectSetCheckInLedger {
            upsert_holds: Some(vec![CheckInHoldInput {
                item: item.clone(),
                reason: "Waits for the venue".into(),
                recheck_condition: "The venue item closes".into(),
                release_item: Some(release.clone()),
                remaining_check_ins: (),
                updated_at: (),
            }]),
            ..Default::default()
        }),
    );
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

/// The hidden Hive threads a change made.
fn hidden_made(applied: &Applied) -> Vec<&Event> {
    events_of(&applied.events, EventKind::ThreadCreated).into_iter().filter(|e| e.detail["hidden"] == true).collect()
}

/// The hidden threads a change made, by id.
fn hidden_ids(applied: &Applied) -> Vec<ThreadId> {
    hidden_made(applied).iter().map(|e| e.row.id.parse().unwrap()).collect()
}

/// The `hive.told` a change brought for what it readied (as opposed to the
/// close itself, an ask's answer, a micro check-in).
fn told_ready(applied: &Applied) -> Vec<&Event> {
    events_of(&applied.events, EventKind::HiveTold)
        .into_iter()
        .filter(|e| e.detail["why"].as_str().is_some_and(|why| why.starts_with("Ready, and nobody has it") || why.starts_with("Hold ended as")))
        .collect()
}

/// The lines the hub told a thread that no turn has taken yet.
fn told_lines(thread: &Thread) -> Vec<String> {
    thread
        .queued
        .iter()
        .filter(|m| m.id.starts_with(TOLD) && matches!(m.by, Actor::Hub))
        .flat_map(|m| m.text.lines().filter_map(|l| l.strip_prefix("- ")).map(str::to_owned).collect::<Vec<_>>())
        .collect()
}

/// All the hub told a thread, whole.
fn told_text(thread: &Thread) -> String {
    thread.queued.iter().filter(|m| m.id.starts_with(TOLD) && matches!(m.by, Actor::Hub)).map(|m| m.text.clone()).collect::<Vec<_>>().join("\n")
}

fn ready_line(title: &str, item: &ItemId) -> String {
    format!("Ready, and nobody has it: {title} (`{item}`)")
}

fn hold_line(closed: &ItemId, title: &str, item: &ItemId) -> String {
    format!("Hold ended as `{closed}` closed: {title} (`{item}`)")
}

fn outcome_scope(outcome: &OutcomeId) -> ReactionScope {
    ReactionScope::Outcome { outcome: outcome.clone() }
}

fn item_scope(item: &ItemId) -> ReactionScope {
    ReactionScope::Item { item: item.clone() }
}

fn project_scope(project: &ProjectId) -> ReactionScope {
    ReactionScope::Project { project: project.clone() }
}

fn scope_of(w: &World, thread: &ThreadId) -> Option<ReactionScope> {
    thread_row(w, thread).origin.hub_scope().cloned()
}

/// The thread a `hive.told` names, and the scope it was told in.
fn told_where(event: &Event) -> (ThreadId, ReactionScope) {
    (event.detail["thread"].as_str().unwrap().parse().unwrap(), serde_json::from_value(event.detail["scope"].clone()).unwrap())
}

fn wants(thread: &ThreadId) -> Command {
    Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })
}

/// Starts a thread's turn and hands it what waits in its queue.
fn run(w: &mut World, thread: &ThreadId) {
    assert_eq!(w.hub(wants(thread)).unwrap().output, Output::Started);
    for message in thread_row(w, thread).queued {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: message.id })).unwrap();
    }
}

/// Ends the turn a thread runs.
fn end(w: &mut World, thread: &ThreadId) {
    let turn = thread_row(w, thread).turn;
    w.hub(Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn, how: HowEnded::Completed, reason: None })).unwrap();
}

/// An ask Hive raises, not blocking.
fn hive_asks(w: &mut World, hive: &ThreadId, title: &str) -> AskId {
    let mut part = PartKind::Text.example();
    part["id"] = "p1".into();
    let raised = w.ok(
        World::agent(hive),
        Command::AskRaise(AskRaise {
            deliverables: Vec::new(),
            retention_sources: Default::default(),
            id: None,
            item: None,
            thread: Some(hive.clone()),
            to: None,
            title: title.into(),
            attachments: Vec::new(),
            blocking: false,
            gate: None,
            gates: Vec::new(),
            parts: vec![serde_json::from_value(part).unwrap()],
            together: false,
            brief: pill_proto::Brief { context: "Hive asks so its work can go on: this ask is a test fixture.".into(), ..Default::default() },
            blocks: Vec::new(),
            kept_media: Vec::new(),
            project: None,
        }),
    );
    match raised.output {
        Output::Raised { ask } => ask.id,
        other => panic!("raising gave {other:?}"),
    }
}

/// The member answers an ask.
fn member_answers(w: &mut World, ask: &AskId) -> Applied {
    w.ok(
        w.member(),
        Command::AskAnswer(AskAnswer {
            retention_sources: Default::default(),
            note_files: Vec::new(),
            note_stored: Vec::new(),
            note_refs: Vec::new(),
            kept_files: Vec::new(),
            ask: ask.clone(),
            part: "p1".into(),
            value: AnswerValue::Text { text: "Yes".into() },
            through: "the thread".into(),
            note: String::new(),
            expect_rev: None,
        }),
    )
}

/// A wait on an ask's answer.
fn on_answer(ask: &AskId) -> NewWait {
    NewWait { on: WaitOn::Event { pattern: format!("ask.answered:{ask}") }, stuck_after: None, when: None, on_skip: Default::default() }
}

/// Waited long past every cooldown and burst window: the next close is a
/// lone one.
const QUIET: Millis = HOUR;

// ------------------------------------------------------------------ tests

/// 1. The Orbix repro: one closed dependency readies two items Hive places,
///    under one outcome. Exactly one hidden Hive worker opens, the
///    outcome's, told both, with the outcome's focus and what to do.
#[test]
fn two_items_one_close_readies_under_one_outcome_wake_one_outcome_worker() {
    let mut w = World::new();
    let l = launch(&mut w, "Orbix");
    let dep = dependency(&mut w, &l.outcome, "Review the bundle");
    let a = waiter(&mut w, &l.outcome, "Merge the first bundle", &l.workhorse, vec![waits_on_item(&dep)]);
    let b = waiter(&mut w, &l.outcome, "Merge the second bundle", &l.workhorse, vec![waits_on_item(&dep)]);
    drain(&mut w, &l.project);
    w.pass(QUIET);

    let closed = w.close(&dep, "reviewed");
    let made = hidden_ids(&closed);
    assert_eq!(made.len(), 1, "one Hive thread, not one per item: {:?}", closed.events);
    let told = events_of(&closed.events, EventKind::HiveTold);
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0].row, RowRef { kind: RowKind::Outcome, id: l.outcome.to_string() });
    assert_eq!(told[0].detail["opened"], true);
    let (thread, scope) = told_where(told[0]);
    assert_eq!(thread, made[0]);
    assert_eq!(scope, outcome_scope(&l.outcome));
    assert_eq!(scope_of(&w, &thread), Some(outcome_scope(&l.outcome)));
    let lines = told_lines(&thread_row(&w, &thread));
    assert!(lines.contains(&ready_line("Merge the first bundle", &a)), "{lines:?}");
    assert!(lines.contains(&ready_line("Merge the second bundle", &b)), "{lines:?}");
    assert!(lines.iter().any(|l| l.starts_with("Outcome: ")), "the outcome's focus: {lines:?}");
    assert_eq!(lines.iter().filter(|l| *l == DISPATCH_LINE).count(), 1, "{lines:?}");
}

/// 2. Two items readied under different outcomes: one wake of the
///    project's check-in, never two item workers side by side.
#[test]
fn two_items_under_different_outcomes_wake_one_project_check_in() {
    let mut w = World::new();
    let l = launch(&mut w, "Orbix");
    let other = w.outcome(&l.project, "The launch party");
    let dep = dependency(&mut w, &l.outcome, "Review the bundle");
    let a = waiter(&mut w, &l.outcome, "Merge the bundle", &l.workhorse, vec![waits_on_item(&dep)]);
    let b = waiter(&mut w, &other, "Book the room", &l.workhorse, vec![waits_on_item(&dep)]);
    drain(&mut w, &l.project);
    w.pass(QUIET);

    let closed = w.close(&dep, "reviewed");
    let made = hidden_ids(&closed);
    assert_eq!(made.len(), 1, "{:?}", closed.events);
    let told = events_of(&closed.events, EventKind::HiveTold);
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0].row, RowRef { kind: RowKind::Project, id: l.project.to_string() });
    let (thread, scope) = told_where(told[0]);
    assert_eq!(thread, made[0]);
    assert_eq!(scope, project_scope(&l.project));
    let lines = told_lines(&thread_row(&w, &thread));
    assert!(lines.contains(&ready_line("Merge the bundle", &a)) && lines.contains(&ready_line("Book the room", &b)), "{lines:?}");
    assert_eq!(lines.last().map(String::as_str), Some(DISPATCH_LINE), "{lines:?}");

    // Again, with the project's check-in opened and not yet taken up: the
    // next pair folds into it, and no thread opens.
    w.pass(QUIET);
    let dep2 = dependency(&mut w, &l.outcome, "Review the second bundle");
    let c = waiter(&mut w, &l.outcome, "Merge the second bundle", &l.workhorse, vec![waits_on_item(&dep2)]);
    let d = waiter(&mut w, &other, "Book the band", &l.workhorse, vec![waits_on_item(&dep2)]);
    let closed = w.close(&dep2, "reviewed");
    assert!(hidden_made(&closed).is_empty(), "folded into the waiting check-in: {:?}", closed.events);
    let lines = told_lines(&thread_row(&w, &thread));
    assert!(lines.contains(&ready_line("Merge the second bundle", &c)) && lines.contains(&ready_line("Book the band", &d)), "{lines:?}");
}

/// 3. One item readied keeps its own worker (HM-2), as before; so does the
///    one left when the other of two is started by the hub itself.
#[test]
fn a_single_readied_item_keeps_its_own_worker() {
    let mut w = World::new();
    let l = launch(&mut w, "Orbix");
    let dep = dependency(&mut w, &l.outcome, "Review the bundle");
    let a = waiter(&mut w, &l.outcome, "Merge the bundle", &l.workhorse, vec![waits_on_item(&dep)]);
    drain(&mut w, &l.project);
    w.pass(QUIET);
    let closed = w.close(&dep, "reviewed");
    assert_eq!(hidden_made(&closed).len(), 1, "{:?}", closed.events);
    let told = events_of(&closed.events, EventKind::HiveTold);
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0].row, RowRef { kind: RowKind::Item, id: a.to_string() });
    assert_eq!(told[0].detail["why"], ready_line("Merge the bundle", &a).as_str());
    let (thread, scope) = told_where(told[0]);
    assert_eq!(scope, item_scope(&a));
    assert_eq!(scope_of(&w, &thread), Some(item_scope(&a)));
    assert!(told_lines(&thread_row(&w, &thread)).iter().any(|l| l.starts_with("Task: ")));

    // Two readied, one of which the hub starts by itself: the other alone
    // wakes Hive, in its own worker.
    w.pass(QUIET);
    let dep = dependency(&mut w, &l.outcome, "Review the next bundle");
    let mut auto = held_for(&l.outcome, "Rebase the bundle", &l.workhorse);
    auto.auto_dispatch = Some(true);
    auto.waits_on = vec![waits_on_item(&dep)];
    let (auto, _) = w.file(w.member(), auto);
    let b = waiter(&mut w, &l.outcome, "Merge the next bundle", &l.workhorse, vec![waits_on_item(&dep)]);
    drain(&mut w, &l.project);
    w.pass(QUIET);
    let closed = w.close(&dep, "reviewed");
    assert!(w.item(&auto).claim.is_some(), "the hub started it: {:?}", closed.events);
    let told = told_ready(&closed);
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0].row, RowRef { kind: RowKind::Item, id: b.to_string() });
    assert_eq!(told_where(told[0]).1, item_scope(&b));
    assert_eq!(hidden_made(&closed).len(), 1, "{:?}", closed.events);
}

/// 4. A close that both readies a waiter and ends check-in holds (one, and
///    two) wakes Hive once, told every line, and Hive is not told of the
///    close beside it.
#[test]
fn ended_check_in_holds_and_resolved_waits_wake_hive_once() {
    let mut w = World::new();
    let l = launch(&mut w, "Orbix");
    let dep = dependency(&mut w, &l.outcome, "Book the venue");
    let a = waiter(&mut w, &l.outcome, "Print the invites", &l.workhorse, vec![waits_on_item(&dep)]);
    let (held, _) = w.file(w.member(), held_for(&l.outcome, "Order the flowers", &l.workhorse));
    hold_until(&mut w, &l.hive, &held, &dep);
    drain(&mut w, &l.project);
    w.pass(QUIET);

    let closed = w.close(&dep, "booked");
    assert_eq!(hidden_made(&closed).len(), 1, "{:?}", closed.events);
    let told = events_of(&closed.events, EventKind::HiveTold);
    assert_eq!(told.len(), 1, "not told of the close as well: {told:?}");
    let (thread, scope) = told_where(told[0]);
    assert_eq!(scope, outcome_scope(&l.outcome));
    let lines = told_lines(&thread_row(&w, &thread));
    assert!(lines.contains(&ready_line("Print the invites", &a)), "{lines:?}");
    assert!(lines.contains(&hold_line(&dep, "Order the flowers", &held)), "{lines:?}");
    assert!(!lines.iter().any(|l| l.starts_with("Closed: ")), "{lines:?}");

    // Two holds ended by one close, and nothing waiting on it.
    let mut w = World::new();
    let l = launch(&mut w, "Orbix");
    let dep = dependency(&mut w, &l.outcome, "Book the venue");
    let (x, _) = w.file(w.member(), held_for(&l.outcome, "Order the flowers", &l.workhorse));
    let (y, _) = w.file(w.member(), held_for(&l.outcome, "Hire the band", &l.workhorse));
    hold_until(&mut w, &l.hive, &x, &dep);
    hold_until(&mut w, &l.hive, &y, &dep);
    drain(&mut w, &l.project);
    w.pass(QUIET);
    let closed = w.close(&dep, "booked");
    assert_eq!(hidden_made(&closed).len(), 1, "{:?}", closed.events);
    let told = events_of(&closed.events, EventKind::HiveTold);
    assert_eq!(told.len(), 1, "{told:?}");
    let (thread, scope) = told_where(told[0]);
    assert_eq!(scope, outcome_scope(&l.outcome));
    let lines = told_lines(&thread_row(&w, &thread));
    assert!(lines.contains(&hold_line(&dep, "Order the flowers", &x)) && lines.contains(&hold_line(&dep, "Hire the band", &y)), "{lines:?}");
}

/// 5. A hold released, or an ask answered, that readies two items: one
///    wake.
#[test]
fn a_released_hold_or_an_answered_ask_readying_two_items_wakes_hive_once() {
    // A hold the member releases.
    let mut w = World::new();
    let l = launch(&mut w, "Orbix");
    let a = waiter(&mut w, &l.outcome, "Print the menus", &l.workhorse, Vec::new());
    let b = waiter(&mut w, &l.outcome, "Print the place cards", &l.workhorse, Vec::new());
    let hold: HoldId = made(&w.ok(
        w.member(),
        Command::HoldSet(HoldSet { retention_sources: Default::default(), id: None, reason: "Until the menu is agreed".into(), releases: Releases::Go { member: None }, items: vec![a.clone(), b.clone()] }),
    ));
    drain(&mut w, &l.project);
    w.pass(QUIET);
    let released = w.ok(w.member(), Command::HoldRelease(OnHold { hold }));
    assert_eq!(hidden_made(&released).len(), 1, "{:?}", released.events);
    let told = told_ready(&released);
    assert_eq!(told.len(), 1, "{told:?}");
    let (thread, scope) = told_where(told[0]);
    assert_eq!(scope, outcome_scope(&l.outcome));
    let lines = told_lines(&thread_row(&w, &thread));
    assert!(lines.contains(&ready_line("Print the menus", &a)) && lines.contains(&ready_line("Print the place cards", &b)), "{lines:?}");

    // An ask answered that two items wait on.
    let mut w = World::new();
    let l = launch(&mut w, "Orbix");
    let mut part = PartKind::Text.example();
    part["id"] = "p1".into();
    let ask = match w
        .ok(
            World::agent(&l.hive),
            Command::AskRaise(AskRaise {
                deliverables: Vec::new(),
                retention_sources: Default::default(),
                id: None,
                item: None,
                thread: Some(l.hive.clone()),
                to: None,
                title: "Which caterer?".into(),
                attachments: Vec::new(),
                blocking: false,
                gate: None,
                gates: Vec::new(),
                parts: vec![serde_json::from_value(part).unwrap()],
                together: false,
                brief: pill_proto::Brief { context: "Hive asks which caterer to book: this ask is a test fixture.".into(), ..Default::default() },
                blocks: Vec::new(),
                kept_media: Vec::new(),
                project: None,
            }),
        )
        .output
    {
        Output::Raised { ask } => ask.id,
        other => panic!("raising gave {other:?}"),
    };
    let on = || vec![NewWait { on: WaitOn::Event { pattern: format!("ask.answered:{ask}") }, stuck_after: None, when: None, on_skip: Default::default() }];
    let a = waiter(&mut w, &l.outcome, "Book the caterer", &l.workhorse, on());
    let b = waiter(&mut w, &l.outcome, "Order the cake", &l.workhorse, on());
    drain(&mut w, &l.project);
    w.pass(QUIET);
    let answered = w.ok(
        w.member(),
        Command::AskAnswer(AskAnswer {
            retention_sources: Default::default(),
            note_files: Vec::new(),
            note_stored: Vec::new(),
            note_refs: Vec::new(),
            kept_files: Vec::new(),
            ask: ask.clone(),
            part: "p1".into(),
            value: AnswerValue::Text { text: "The local one".into() },
            through: "the thread".into(),
            note: String::new(),
            expect_rev: None,
        }),
    );
    assert!(w.item(&a).open_waits().next().is_none() && w.item(&b).open_waits().next().is_none(), "both ready");
    // An event wait resolves as its wake fires: each item is woken. Told
    // once, in one hidden Hive thread (the outcome's worker), never a
    // worker per item.
    assert_eq!(hidden_made(&answered).len(), 1, "{:?}", answered.events);
    let told: Vec<&Event> = events_of(&answered.events, EventKind::HiveTold).into_iter().filter(|e| e.detail["why"].as_str().is_some_and(|why| why.starts_with("Woken: "))).collect();
    assert_eq!(told.len(), 1, "{told:?}");
    let (thread, scope) = told_where(told[0]);
    assert_eq!(scope, outcome_scope(&l.outcome));
    let lines = told_lines(&thread_row(&w, &thread));
    assert!(lines.contains(&"Woken: Book the caterer".to_owned()) && lines.contains(&"Woken: Order the cake".to_owned()), "{lines:?}");
}

/// 6. The same item readied by its wait and by its check-in hold in one
///    close is one item: its own worker, told both lines.
#[test]
fn one_item_readied_twice_in_one_close_is_one_item() {
    let mut w = World::new();
    let l = launch(&mut w, "Orbix");
    let dep = dependency(&mut w, &l.outcome, "Book the venue");
    let a = waiter(&mut w, &l.outcome, "Print the invites", &l.workhorse, vec![waits_on_item(&dep)]);
    hold_until(&mut w, &l.hive, &a, &dep);
    drain(&mut w, &l.project);
    w.pass(QUIET);
    let closed = w.close(&dep, "booked");
    assert_eq!(hidden_made(&closed).len(), 1, "{:?}", closed.events);
    let told = events_of(&closed.events, EventKind::HiveTold);
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0].row, RowRef { kind: RowKind::Item, id: a.to_string() });
    let (thread, scope) = told_where(told[0]);
    assert_eq!(scope, item_scope(&a));
    let lines = told_lines(&thread_row(&w, &thread));
    assert!(lines.contains(&hold_line(&dep, "Print the invites", &a)), "{lines:?}");
    assert!(lines.contains(&ready_line("Print the invites", &a)), "{lines:?}");
}

/// 7. Waiters in two projects on one dependency: each project's Hive is
///    woken for its own, never the other's; two in one project coalesce
///    there and leave the other project's alone.
#[test]
fn wakes_are_grouped_by_project() {
    let mut w = World::new();
    let a = launch(&mut w, "Marketing");
    let b = launch(&mut w, "Engineering");
    let dep = dependency(&mut w, &a.outcome, "Launch post approved");
    let a1 = waiter(&mut w, &a.outcome, "Post the launch", &a.workhorse, vec![waits_on_item(&dep)]);
    let b1 = waiter(&mut w, &b.outcome, "Ship the page", &b.workhorse, vec![waits_on_item(&dep)]);
    drain(&mut w, &a.project);
    drain(&mut w, &b.project);
    w.pass(QUIET);
    let closed = w.close(&dep, "approved");
    let told = told_ready(&closed);
    assert_eq!(told.len(), 2, "{told:?}");
    for (project, item) in [(&a.project, &a1), (&b.project, &b1)] {
        let mine: Vec<&&Event> = told.iter().filter(|e| e.row.id == item.as_str()).collect();
        assert_eq!(mine.len(), 1, "{told:?}");
        let (thread, scope) = told_where(mine[0]);
        assert_eq!(scope, item_scope(item));
        assert_eq!(thread_row(&w, &thread).project.as_ref(), Some(project));
    }
    assert_eq!(hidden_made(&closed).len(), 2);

    // Two in Marketing, one in Engineering.
    w.pass(QUIET);
    let dep = dependency(&mut w, &a.outcome, "Press release approved");
    let a1 = waiter(&mut w, &a.outcome, "Send the release", &a.workhorse, vec![waits_on_item(&dep)]);
    let a2 = waiter(&mut w, &a.outcome, "Tweet the release", &a.workhorse, vec![waits_on_item(&dep)]);
    let b1 = waiter(&mut w, &b.outcome, "Link the release", &b.workhorse, vec![waits_on_item(&dep)]);
    drain(&mut w, &a.project);
    drain(&mut w, &b.project);
    w.pass(QUIET);
    let closed = w.close(&dep, "approved");
    let told = told_ready(&closed);
    assert_eq!(told.len(), 2, "{told:?}");
    let in_a = told.iter().find(|e| e.row.kind == RowKind::Outcome).expect("Marketing's outcome worker");
    assert_eq!(in_a.row.id, a.outcome.to_string());
    let (thread, scope) = told_where(in_a);
    assert_eq!(scope, outcome_scope(&a.outcome));
    let lines = told_lines(&thread_row(&w, &thread));
    assert!(lines.contains(&ready_line("Send the release", &a1)) && lines.contains(&ready_line("Tweet the release", &a2)), "{lines:?}");
    assert!(!lines.iter().any(|l| l.contains(b1.as_str())), "nothing of Engineering's: {lines:?}");
    let in_b = told.iter().find(|e| e.row.kind == RowKind::Item).expect("Engineering's item worker");
    assert_eq!(in_b.row.id, b1.to_string());
    let (thread, scope) = told_where(in_b);
    assert_eq!(scope, item_scope(&b1));
    assert_eq!(thread_row(&w, &thread).project.as_ref(), Some(&b.project));
}

/// 8. A burst past the cap opens one worker told at most
///    [`MAX_FOLDED_LINES`] of it, the rest summed up; folded into a live
///    one, it never opens a second nor tells past the cap. An item a later
///    reaction claimed is not named.
#[test]
fn a_big_burst_is_capped_and_never_opens_a_second_worker() {
    let mut w = World::new();
    let l = launch(&mut w, "Orbix");
    let dep = dependency(&mut w, &l.outcome, "Freeze the release");
    let many: Vec<ItemId> = (0..28).map(|n| waiter(&mut w, &l.outcome, &format!("Port crate {n:02}"), &l.workhorse, vec![waits_on_item(&dep)])).collect();
    drain(&mut w, &l.project);
    w.pass(QUIET);
    let closed = w.close(&dep, "frozen");
    let made = hidden_ids(&closed);
    assert_eq!(made.len(), 1, "{:?}", hidden_made(&closed));
    let thread = made[0].clone();
    assert_eq!(scope_of(&w, &thread), Some(outcome_scope(&l.outcome)));
    let lines = told_lines(&thread_row(&w, &thread));
    let named: Vec<&String> = lines.iter().filter(|l| l.starts_with("Ready, and nobody has it")).collect();
    assert_eq!(named.len(), MAX_FOLDED_LINES - 1, "{lines:?}");
    assert!(lines.contains(&format!("And {} more unblocked items ready", many.len() - (MAX_FOLDED_LINES - 1))), "{lines:?}");

    // A live outcome worker, told a few lines and not yet taken up: a
    // second burst folds into it, never past the cap.
    let mut w = World::new();
    let l = launch(&mut w, "Orbix");
    let first = dependency(&mut w, &l.outcome, "Freeze the release");
    for n in 0..2 {
        waiter(&mut w, &l.outcome, &format!("Tag crate {n}"), &l.workhorse, vec![waits_on_item(&first)]);
    }
    let second = dependency(&mut w, &l.outcome, "Cut the branch");
    for n in 0..28 {
        waiter(&mut w, &l.outcome, &format!("Port crate {n:02}"), &l.workhorse, vec![waits_on_item(&second)]);
    }
    drain(&mut w, &l.project);
    w.pass(QUIET);
    let opened = w.close(&first, "frozen");
    let made = hidden_ids(&opened);
    assert_eq!(made.len(), 1);
    let worker = made[0].clone();
    w.pass(QUIET);
    let folded = w.close(&second, "cut");
    assert!(hidden_made(&folded).is_empty(), "folded, no second worker: {:?}", hidden_made(&folded));
    let lines = told_lines(&thread_row(&w, &worker));
    assert!(lines.len() <= MAX_FOLDED_LINES, "{} lines: {lines:?}", lines.len());
    assert!(lines.iter().any(|l| l.contains("Port crate 00")), "{lines:?}");

    // One a thread claimed is not Hive's: the other is alone, its own.
    let mut w = World::new();
    let l = launch(&mut w, "Orbix");
    let dep = dependency(&mut w, &l.outcome, "Freeze the release");
    let a = waiter(&mut w, &l.outcome, "Port crate a", &l.workhorse, vec![waits_on_item(&dep)]);
    let b = waiter(&mut w, &l.outcome, "Port crate b", &l.workhorse, vec![waits_on_item(&dep)]);
    let worker = w.thread_in(&l.project, &l.workhorse, "Worker");
    w.ok(World::agent(&worker), Command::ItemClaim(ItemClaim { item: b.clone(), thread: None, lease: 50 * HOUR }));
    drain(&mut w, &l.project);
    w.pass(QUIET);
    let closed = w.close(&dep, "frozen");
    let told = told_ready(&closed);
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0].row, RowRef { kind: RowKind::Item, id: a.to_string() });
}

/// Files three items that close in a burst, the third of which `extra`
/// items Hive places wait on; the first two closed.
fn burst_ready(w: &mut World, l: &Launch, extra: &[&str]) -> (ItemId, Vec<ItemId>) {
    let steps: Vec<ItemId> = (0..3).map(|n| dependency(w, &l.outcome, &format!("Step {n}"))).collect();
    let waiting: Vec<ItemId> = extra.iter().map(|t| waiter(w, &l.outcome, t, &l.workhorse, vec![waits_on_item(&steps[2])])).collect();
    drain(w, &l.project);
    w.pass(QUIET);
    for step in &steps[..2] {
        w.close(step, "done");
        w.pass(MINUTE);
    }
    (steps[2].clone(), waiting)
}

/// 9. The Orbix P1 (`itm_01MAA9VD86ME0YGQW0NCYR3EAC`): the third close of a
///    burst opens a micro check-in naming what it unblocked, and readies
///    one item (then two) Hive places: one Hive thread only, the micro
///    check-in, told the digest and what is ready.
#[test]
fn a_close_burst_takes_in_what_its_third_close_readied() {
    for titles in [&["Launch the site"][..], &["Launch the site", "Send the newsletter"][..]] {
        let mut w = World::new();
        let l = launch(&mut w, "Orbix");
        let (third, waiting) = burst_ready(&mut w, &l, titles);
        drain(&mut w, &l.project);
        let closed = w.close(&third, "done");
        let micro = events_of(&closed.events, EventKind::ProjectMicroCheckIn);
        assert_eq!(micro.len(), 1, "{titles:?}: {:?}", closed.events);
        assert_eq!(micro[0].detail["trigger"], "close_burst");
        let thread: ThreadId = micro[0].detail["thread"].as_str().unwrap().parse().unwrap();
        let made = events_of(&closed.events, EventKind::ThreadCreated);
        assert_eq!(made.len(), 1, "{titles:?}: the micro check-in alone: {made:?}");
        assert_eq!(made[0].row.id, thread.to_string());
        assert_eq!(scope_of(&w, &thread), Some(project_scope(&l.project)));
        let text = told_text(&thread_row(&w, &thread));
        assert!(text.contains("Newly unblocked"), "{text}");
        assert!(text.contains(&format!("- {MICRO_CHECK_IN_LINE}")), "{text}");
        for (title, item) in titles.iter().zip(&waiting) {
            assert!(text.contains(&ready_line(title, item)), "{titles:?}: {text}");
        }
        // Folded in, it says so (D3): which thread heard of it, opened by
        // nothing, in the project's scope; about the item when it is one,
        // else the project.
        let told = events_of(&closed.events, EventKind::HiveTold);
        assert_eq!(told.len(), 1, "{titles:?}: {told:?}");
        assert_eq!(told[0].detail["opened"], false);
        assert_eq!(told[0].detail["check_in"], true);
        assert_eq!(told[0].detail["thread"], thread.as_str());
        assert_eq!(told[0].detail["why"], ready_line(titles[0], &waiting[0]).as_str());
        assert_eq!(told_where(told[0]).1, project_scope(&l.project));
        let about = match &waiting[..] {
            [item] => RowRef { kind: RowKind::Item, id: item.to_string() },
            _ => RowRef { kind: RowKind::Project, id: l.project.to_string() },
        };
        assert_eq!(told[0].row, about, "{titles:?}");
    }
}

/// 10. A burst whose micro check-in does not open (one running already, or
///     its cooldown) never swallows what the close readied: Hive is still
///     woken for it at once, as it would be with no burst: one item in its
///     own worker, two of one outcome in the outcome's.
#[test]
fn a_suppressed_close_burst_never_swallows_what_was_readied() {
    #[derive(Debug, Clone, Copy)]
    enum Why {
        /// The first burst's micro check-in still runs its turn.
        Running,
        /// Its turn ended, within the cooldown of the last check-in.
        Cooldown,
    }
    for why in [Why::Running, Why::Cooldown] {
        for titles in [&["Launch the site"][..], &["Launch the site", "Send the newsletter"][..]] {
            let mut w = World::new();
            let l = launch(&mut w, "Orbix");
            // A first burst opens the project's micro check-in, which runs.
            let (third, _) = burst_ready(&mut w, &l, &[]);
            let fired = w.close(&third, "done");
            let micro = events_of(&fired.events, EventKind::ProjectMicroCheckIn);
            assert_eq!(micro.len(), 1, "{:?}", fired.events);
            let first: ThreadId = micro[0].detail["thread"].as_str().unwrap().parse().unwrap();
            run(&mut w, &first);
            if let Why::Cooldown = why {
                end(&mut w, &first);
                assert_ne!(thread_row(&w, &first).state, ThreadState::Running, "{why:?}");
            }
            let at = w.now;

            // A second burst at once: no micro check-in, and what its third
            // close readied wakes Hive all the same.
            let steps: Vec<ItemId> = (0..3).map(|n| dependency(&mut w, &l.outcome, &format!("Again {n}"))).collect();
            let waiting: Vec<ItemId> = titles.iter().map(|t| waiter(&mut w, &l.outcome, t, &l.workhorse, vec![waits_on_item(&steps[2])])).collect();
            for step in &steps[..2] {
                w.close(step, "done");
            }
            let closed = w.close(&steps[2], "done");
            assert!(w.now.saturating_sub(at) < EVENT_COALESCE_MS, "within the cooldown");
            assert!(events_of(&closed.events, EventKind::ProjectMicroCheckIn).is_empty(), "{why:?} {titles:?}: {:?}", closed.events);
            let told = told_ready(&closed);
            assert_eq!(told.len(), 1, "{why:?} {titles:?}: {told:?}");
            let (thread, scope) = told_where(told[0]);
            assert_ne!(thread, first);
            if let [item] = &waiting[..] {
                assert_eq!(scope, item_scope(item), "{why:?}");
            } else {
                assert_eq!(scope, outcome_scope(&l.outcome), "{why:?}");
            }
            let lines = told_lines(&thread_row(&w, &thread));
            for (title, item) in titles.iter().zip(&waiting) {
                assert!(lines.contains(&ready_line(title, item)), "{why:?} {titles:?}: {lines:?}");
            }
        }
    }
}

/// 11. D2: one event wakes two items, one ready to place and one still
///     waiting on something else. The one still waiting is told at once,
///     as before; the ready one waits for the change's events to rest and
///     is told alone, in its own worker (HM-2), never folded with the
///     other nor opening a worker per line.
#[test]
fn a_woken_item_still_waiting_is_told_at_once_and_a_ready_one_as_the_change_rests() {
    let mut w = World::new();
    let l = launch(&mut w, "Orbix");
    let ask = hive_asks(&mut w, &l.hive, "Which caterer?");
    let dep = dependency(&mut w, &l.outcome, "Sign the contract");
    let ready = waiter(&mut w, &l.outcome, "Book the caterer", &l.workhorse, vec![on_answer(&ask)]);
    let waiting = waiter(&mut w, &l.outcome, "Order the cake", &l.workhorse, vec![on_answer(&ask), waits_on_item(&dep)]);
    drain(&mut w, &l.project);
    w.pass(QUIET);

    let answered = member_answers(&mut w, &ask);
    assert!(w.item(&ready).open_waits().next().is_none(), "ready");
    assert!(w.item(&waiting).open_waits().next().is_some(), "still waiting on its dependency");
    let woken: Vec<(usize, &Event)> = answered
        .events
        .iter()
        .enumerate()
        .filter(|(_, e)| e.kind == EventKind::HiveTold && e.detail["why"].as_str().is_some_and(|why| why.starts_with("Woken: ")))
        .collect();
    assert_eq!(woken.len(), 2, "{woken:?}");
    let at = |item: &ItemId| woken.iter().find(|(_, e)| e.row.id == item.as_str()).copied().unwrap_or_else(|| panic!("{item} not told: {woken:?}"));
    let (told_waiting, waiting_event) = at(&waiting);
    let (told_ready_at, ready_event) = at(&ready);
    assert!(told_waiting < told_ready_at, "the one still waiting is told at once, the ready one as the change rests");
    assert_eq!(waiting_event.detail["why"], "Woken: Order the cake");
    assert_eq!(ready_event.detail["why"], "Woken: Book the caterer");
    let (waiting_thread, waiting_scope) = told_where(waiting_event);
    let (ready_thread, ready_scope) = told_where(ready_event);
    assert_eq!(waiting_scope, item_scope(&waiting));
    assert_eq!(ready_scope, item_scope(&ready));
    assert_ne!(waiting_thread, ready_thread, "each its own worker");
    for (thread, line, other) in [(&ready_thread, "Woken: Book the caterer", "Order the cake"), (&waiting_thread, "Woken: Order the cake", "Book the caterer")] {
        let lines = told_lines(&thread_row(&w, thread));
        assert!(lines.iter().any(|l| l == line), "{lines:?}");
        assert!(lines.iter().any(|l| l == REACT_LINE), "told as Hive is told of an item: {lines:?}");
        assert!(!lines.iter().any(|l| l.contains(other)), "never the other's: {lines:?}");
    }
    assert_eq!(hidden_made(&answered).len(), 2, "one worker each: {:?}", hidden_made(&answered));
}
