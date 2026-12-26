//! Routines run: the hub's tick runs every routine that starts turns when
//! its schedule says, `routine.run_now` runs one at once, and each run goes
//! where the routine sends it (a new thread, the same thread, a named one,
//! a new task, the same task, a named task). A project's routine runs as its
//! Hive. Also: discussions put in order, and outcomes and tasks as
//! references in a message.
//!
//! Run with `cargo test -p pill-record --test routines routine_runs::`.

use crate::common;

use common::*;
use pill_proto::attach::{RefKind, Reference, SendAttached};
use pill_proto::command::*;
use pill_proto::*;
use pill_record::{RecordStore, RUNS_HELD};

fn turn(text: &str, to: RoutineTarget) -> RoutineDoes {
    RoutineDoes::Turn { text: text.into(), thread: None, role: None, to, model: None, harness: None, effort: None, speed: None }
}

fn create(scope: Scope, name: &str, when: RoutineWhen, does: RoutineDoes) -> Command {
    Command::RoutineCreate(RoutineCreate { id: None, scope, name: name.into(), note: String::new(), reads: None, when, does, settings: RoutineSettings::default(), gate: None })
}

fn hourly() -> RoutineWhen {
    RoutineWhen::Every { interval: HOUR }
}

fn in_project(project: &ProjectId) -> Scope {
    Scope::Project { project: project.clone() }
}

fn routine(w: &World, id: &RoutineId) -> Routine {
    w.store.find::<Routine>(id.as_str()).unwrap().unwrap()
}

fn thread(w: &World, id: &ThreadId) -> Thread {
    w.store.find::<Thread>(id.as_str()).unwrap().unwrap()
}

fn runs(w: &World, id: &RoutineId) -> Vec<Run> {
    let mut all: Vec<Run> = w.store.all::<Run>().unwrap().into_iter().filter(|r| &r.routine == id).collect();
    all.sort_by_key(|r| r.started);
    all
}

/// The threads a routine's runs started.
fn run_threads(w: &World, id: &RoutineId) -> Vec<Thread> {
    w.store
        .all::<Thread>()
        .unwrap()
        .into_iter()
        .filter(|t| matches!(&t.origin, ThreadOrigin::Routine { routine, .. } if routine == id))
        .collect()
}

fn texts(t: &Thread) -> Vec<String> {
    t.queued.iter().map(|m| m.text.clone()).collect()
}

fn run_now(w: &mut World, id: &RoutineId) -> Applied {
    w.ok(w.member(), Command::RoutineRunNow(OnRoutine { routine: id.clone() }))
}

fn utc(w: &mut World) {
    w.ok(w.member(), Command::WorkspaceSetTimezone(SetTimezone { timezone: "UTC".into() }));
}

// ------------------------------------------------------------- the schedule

#[test]
fn the_tick_runs_a_due_routine_in_a_new_thread_and_keeps_its_next_run() {
    let mut w = World::new();
    let id: RoutineId = made(&w.ok(w.member(), create(Scope::Workspace, "Morning brief", hourly(), turn("Sum up the night.", RoutineTarget::NewThread))));
    assert_eq!(routine(&w, &id).next_at, Some(START + HOUR), "an hourly routine runs an hour on");
    // Not due yet: nothing runs.
    w.pass(30 * MINUTE);
    w.tick();
    assert!(runs(&w, &id).is_empty(), "not before its time");
    w.pass(30 * MINUTE);
    let events = w.tick();
    assert_eq!(events_of(&events, EventKind::RunStarted).len(), 1, "it starts once");
    assert_eq!(events_of(&events, EventKind::RunEnded).len(), 1, "and ends once its turn is sent");
    let made_threads = run_threads(&w, &id);
    assert_eq!(made_threads.len(), 1);
    let t = &made_threads[0];
    assert_eq!(t.project, None, "outside any project");
    assert_eq!(t.title, "Morning brief");
    assert_eq!(texts(t), vec!["Sum up the night.".to_owned()]);
    assert!(matches!(t.queued[0].by, Actor::Routine { .. }), "sent as the routine");
    assert!(matches!(t.origin, ThreadOrigin::Routine { listed: false, .. }), "a fresh Home thread each run is read only, from the routine");
    let row = routine(&w, &id);
    assert_eq!(row.runs, 1);
    assert_eq!(row.running, None, "the run ended");
    assert_eq!(row.last_thread.as_ref(), Some(&t.id));
    assert_eq!(row.next_at, Some(START + 2 * HOUR), "the next slot");
    let ran = runs(&w, &id);
    assert_eq!(ran[0].result, Some(RunResult::Ok));
    assert!(!ran[0].asked);
    // The next slot: another new thread.
    w.pass(HOUR);
    w.tick();
    assert_eq!(run_threads(&w, &id).len(), 2, "a new thread each run");
    assert_eq!(routine(&w, &id).runs, 2);
}

#[test]
fn missed_slots_are_not_caught_up() {
    let mut w = World::new();
    let id: RoutineId = made(&w.ok(w.member(), create(Scope::Workspace, "Sweep", hourly(), turn("Sweep.", RoutineTarget::NewThread))));
    w.pass(5 * HOUR + 10 * MINUTE);
    w.tick();
    w.tick();
    assert_eq!(runs(&w, &id).len(), 1, "one run for the slots it slept through");
    assert_eq!(routine(&w, &id).next_at, Some(START + 6 * HOUR));
}

#[test]
fn a_routine_at_a_time_of_day_runs_then_and_on_its_days() {
    let mut w = World::new();
    utc(&mut w);
    // START is Tuesday 09:00 UTC. At 10:30 on weekdays.
    let at = RoutineWhen::At { at: AtTimes { times: vec![10 * 60 + 30], days: vec![Weekday::Mon, Weekday::Tue, Weekday::Wed, Weekday::Thu, Weekday::Fri] } };
    let id: RoutineId = made(&w.ok(w.member(), create(Scope::Workspace, "Standup notes", at, turn("Write the standup notes.", RoutineTarget::SameThread))));
    assert_eq!(routine(&w, &id).next_at, Some(START + 90 * MINUTE));
    w.pass(90 * MINUTE);
    w.tick();
    assert_eq!(runs(&w, &id).len(), 1);
    assert_eq!(routine(&w, &id).next_at, Some(START + DAY + 90 * MINUTE), "Wednesday's");
    // Friday's run, then Monday's: the weekend is skipped.
    w.pass(3 * DAY);
    w.tick();
    assert_eq!(routine(&w, &id).next_at, Some(START + 6 * DAY + 90 * MINUTE), "Monday's, after Friday's");
}

fn zone(w: &mut World, timezone: &str) -> Applied {
    w.ok(w.member(), Command::WorkspaceSetTimezone(SetTimezone { timezone: timezone.into() }))
}

fn daily(hour: u32) -> RoutineWhen {
    RoutineWhen::At { at: AtTimes { times: vec![hour * 60], days: Vec::new() } }
}

fn moved(applied: &Applied) -> Vec<String> {
    let mut ids: Vec<String> = events_of(&applied.events, EventKind::RoutineRescheduled).iter().map(|e| e.row.id.clone()).collect();
    ids.sort();
    ids
}

/// The next runs move with the command itself: no tick between.
#[test]
fn a_new_time_zone_moves_the_next_run_of_every_routine_at_set_times_at_once() {
    let mut w = World::new();
    // START is Tuesday 09:00 UTC, 13:00 in Dubai.
    let project = w.project("Ops");
    let make = |w: &mut World, name: &str, when: RoutineWhen, does: RoutineDoes| -> RoutineId { made(&w.ok(w.member(), create(in_project(&project), name, when, does))) };
    let morning = make(&mut w, "Morning", daily(9), turn("Sum up.", RoutineTarget::NewThread));
    let afternoon = make(&mut w, "Afternoon", daily(15), turn("Sum up.", RoutineTarget::NewThread));
    let noon = make(&mut w, "Noon", daily(12), turn("Sum up.", RoutineTarget::NewThread));
    let script = RoutineDoes::Script {
        script: RoutineScript::Argv { program: "backup".into(), args: Vec::new(), cwd: None },
        runs_on: RoutineRunsOn::ProjectDefault,
        timeout_ms: None,
        env_keys: Vec::new(),
        env_secrets: Default::default(),
        on_error: None,
    };
    let backup = make(&mut w, "Backup", daily(9), script);
    let tested = make(&mut w, "Tested", daily(9), turn("Sum up.", RoutineTarget::NewThread));
    w.ok(w.member(), Command::RoutineTest(OnRoutine { routine: tested.clone() }));
    // None of these reads the zone, or runs.
    let off = make(&mut w, "Off", daily(9), turn("Sum up.", RoutineTarget::NewThread));
    w.ok(w.member(), Command::RoutineTurnOff(OnRoutine { routine: off.clone() }));
    let every = make(&mut w, "Every", hourly(), turn("Sum up.", RoutineTarget::NewThread));
    let event = make(&mut w, "Event", RoutineWhen::on("item.closed"), turn("Sum up.", RoutineTarget::NewThread));
    let manual = make(&mut w, "Manual", RoutineWhen::Manual, turn("Sum up.", RoutineTarget::NewThread));
    let still = [&off, &every, &event, &manual].map(|id| routine(&w, id));
    assert_eq!(routine(&w, &tested).state, RoutineState::Test);
    assert_eq!(routine(&w, &morning).next_at, Some(START + DAY), "tomorrow's 09:00 UTC");

    let applied = zone(&mut w, "Asia/Dubai");
    for id in [&morning, &backup, &tested] {
        assert_eq!(routine(&w, id).next_at, Some(START + DAY - 4 * HOUR), "tomorrow's 09:00 in Dubai");
    }
    assert_eq!(routine(&w, &afternoon).next_at, Some(START + 2 * HOUR), "today's 15:00 in Dubai is still to come");
    assert_eq!(routine(&w, &noon).next_at, Some(START + DAY - HOUR), "today's 12:00 in Dubai has gone: tomorrow's");
    let mut want: Vec<String> = [&morning, &afternoon, &noon, &backup, &tested].iter().map(|id| id.to_string()).collect();
    want.sort();
    assert_eq!(moved(&applied), want, "each says so once");
    assert_eq!([&off, &every, &event, &manual].map(|id| routine(&w, id)), still, "the rest are not written");

    // The same time by another name: nothing moves and nothing is said.
    let applied = zone(&mut w, "Asia/Muscat");
    assert_eq!(events_of(&applied.events, EventKind::WorkspaceTimezoneSet).len(), 1);
    assert!(moved(&applied).is_empty(), "{:?}", applied.events);

    // The run then comes at the new time, once.
    w.pass(DAY - 4 * HOUR);
    w.tick();
    assert_eq!(runs(&w, &morning).len(), 1);
    assert_eq!(routine(&w, &morning).next_at, Some(START + 2 * DAY - 4 * HOUR));
}

#[test]
fn a_new_time_zone_leaves_a_slot_that_is_due_to_the_tick() {
    let mut w = World::new();
    let id: RoutineId = made(&w.ok(w.member(), create(Scope::Workspace, "Ten", daily(10), turn("Go.", RoutineTarget::NewThread))));
    // 10:00 UTC has come and the hub has not ticked yet.
    w.pass(HOUR);
    let applied = zone(&mut w, "Asia/Dubai");
    assert!(moved(&applied).is_empty(), "{:?}", applied.events);
    assert_eq!(routine(&w, &id).next_at, Some(START + HOUR));
    w.tick();
    assert_eq!(runs(&w, &id).len(), 1, "the run that was due is not lost");
    assert_eq!(routine(&w, &id).next_at, Some(START + DAY - 3 * HOUR), "its next is 10:00 in Dubai");
}

#[test]
fn a_new_time_zone_that_leaves_no_slot_before_the_day_it_ends_turns_it_off() {
    let mut w = World::new();
    let mut c = RoutineCreate {
        id: None,
        scope: Scope::Workspace,
        name: "Last one".into(),
        note: String::new(),
        reads: None,
        when: daily(12),
        does: turn("Go.", RoutineTarget::NewThread),
        settings: RoutineSettings::default(),
        gate: None,
    };
    // Its last slot is today's 12:00 UTC. In Dubai today's 12:00 has gone.
    c.settings.ends = RoutineEnds::On { date: START + 4 * HOUR };
    let id: RoutineId = made(&w.ok(w.member(), Command::RoutineCreate(c)));
    assert_eq!(routine(&w, &id).next_at, Some(START + 3 * HOUR));
    let applied = zone(&mut w, "Asia/Dubai");
    let row = routine(&w, &id);
    assert_eq!((row.state, row.next_at), (RoutineState::Off, None));
    let off = events_of(&applied.events, EventKind::RoutineTurnedOff);
    assert_eq!(off.len(), 1);
    assert_eq!(off[0].detail["why"], "it reached the day it ends");
    assert!(moved(&applied).is_empty(), "turned off, not moved");
    // Changed back, it stays off: the member turns it on again.
    zone(&mut w, "UTC");
    assert_eq!(routine(&w, &id), row);
}

#[test]
fn quiet_hours_skip_a_slot_and_an_end_date_turns_it_off() {
    let mut w = World::new();
    utc(&mut w);
    let mut quiet = RoutineCreate {
        id: None,
        scope: Scope::Workspace,
        name: "Night watch".into(),
        note: String::new(),
        reads: None,
        when: hourly(),
        does: turn("Look around.", RoutineTarget::NewThread),
        settings: RoutineSettings::default(),
        gate: None,
    };
    // Quiet from 09:30 to 11:00: the 10:00 slot is skipped.
    quiet.settings.quiet = Some(QuietHours { from: 9 * 60 + 30, to: 11 * 60 });
    quiet.settings.ends = RoutineEnds::On { date: START + 3 * HOUR - 1 };
    let id: RoutineId = made(&w.ok(w.member(), Command::RoutineCreate(quiet)));
    w.pass(HOUR);
    w.tick();
    assert!(runs(&w, &id).is_empty(), "quiet at 10:00");
    assert_eq!(routine(&w, &id).next_at, Some(START + 2 * HOUR), "its next slot stands");
    w.pass(HOUR);
    let events = w.tick();
    let ran = runs(&w, &id);
    assert_eq!(ran.len(), 1, "11:00 runs");
    assert_eq!(ran[0].result, Some(RunResult::Ok), "its last slot before the end date ran");
    let row = routine(&w, &id);
    assert_eq!(row.next_at, None, "12:00 is past the day it ends");
    assert_eq!(row.state, RoutineState::Off, "and with no slot left, it is off");
    let off = events_of(&events, EventKind::RoutineTurnedOff);
    assert_eq!(off.len(), 1);
    assert_eq!(off[0].detail["why"], "it reached the day it ends");
    // The next tick finds nothing to do: no run, no reschedule.
    w.pass(HOUR);
    let events = w.tick();
    assert_eq!(runs(&w, &id).len(), 1);
    assert!(events_of(&events, EventKind::RoutineRescheduled).is_empty(), "nothing moved");
    assert!(events_of(&events, EventKind::RoutineTurnedOff).is_empty(), "turned off once");
}

#[test]
fn an_end_date_between_two_slots_turns_it_off_after_its_last_run() {
    let mut w = World::new();
    let mut c = RoutineCreate {
        id: None,
        scope: Scope::Workspace,
        name: "Between".into(),
        note: String::new(),
        reads: None,
        when: hourly(),
        does: turn("Go.", RoutineTarget::NewThread),
        settings: RoutineSettings::default(),
        gate: None,
    };
    // Ends half way between the first and the second slot.
    c.settings.ends = RoutineEnds::On { date: START + HOUR + 30 * MINUTE };
    let id: RoutineId = made(&w.ok(w.member(), Command::RoutineCreate(c)));
    w.pass(HOUR);
    w.tick();
    assert_eq!(runs(&w, &id).len(), 1, "the slot before the end date runs");
    let row = routine(&w, &id);
    assert_eq!(row.state, RoutineState::Off);
    assert_eq!(row.next_at, None);
    w.pass(3 * HOUR);
    let events = w.tick();
    assert!(events_of(&events, EventKind::RoutineRescheduled).is_empty(), "the tick leaves it be");
    assert_eq!(runs(&w, &id).len(), 1);
}

#[test]
fn a_routine_without_a_next_run_past_its_end_is_turned_off_once() {
    let mut w = World::new();
    let mut c = RoutineCreate {
        id: None,
        scope: Scope::Workspace,
        name: "Old".into(),
        note: String::new(),
        reads: None,
        when: hourly(),
        does: turn("Go.", RoutineTarget::NewThread),
        settings: RoutineSettings::default(),
        gate: None,
    };
    c.settings.ends = RoutineEnds::On { date: START + 2 * HOUR };
    let id: RoutineId = made(&w.ok(w.member(), Command::RoutineCreate(c)));
    // Changed after its last slot: with none left, it keeps no next run
    // and is still on until the tick finds it.
    w.pass(3 * HOUR);
    w.ok(w.member(), Command::RoutineUpdate(RoutineUpdate { routine: id.clone(), name: Some("Older".into()), note: None, reads: None, when: None, does: None, settings: None, gate: None }));
    assert_eq!(routine(&w, &id).next_at, None);
    assert_eq!(routine(&w, &id).state, RoutineState::On);
    let events = w.tick();
    let row = routine(&w, &id);
    assert_eq!(row.state, RoutineState::Off, "no slot is left before the day it ends");
    assert_eq!(events_of(&events, EventKind::RoutineTurnedOff).len(), 1);
    let events = w.tick();
    assert!(events_of(&events, EventKind::RoutineTurnedOff).is_empty(), "not picked again");
}

#[test]
fn an_end_date_reached_turns_the_routine_off() {
    let mut w = World::new();
    let mut c = RoutineCreate {
        id: None,
        scope: Scope::Workspace,
        name: "Short".into(),
        note: String::new(),
        reads: None,
        when: hourly(),
        does: turn("Once.", RoutineTarget::NewThread),
        settings: RoutineSettings::default(),
        gate: None,
    };
    c.settings.ends = RoutineEnds::On { date: START + HOUR };
    let id: RoutineId = made(&w.ok(w.member(), Command::RoutineCreate(c)));
    w.pass(HOUR);
    let events = w.tick();
    assert_eq!(routine(&w, &id).state, RoutineState::Off);
    assert!(runs(&w, &id).is_empty());
    assert!(!events_of(&events, EventKind::RoutineTurnedOff).is_empty());
}

#[test]
fn an_off_or_manual_routine_never_runs_on_the_tick() {
    let mut w = World::new();
    let manual: RoutineId = made(&w.ok(w.member(), create(Scope::Workspace, "By hand", RoutineWhen::Manual, turn("Go.", RoutineTarget::NewThread))));
    let off: RoutineId = made(&w.ok(w.member(), create(Scope::Workspace, "Off", hourly(), turn("Go.", RoutineTarget::NewThread))));
    w.ok(w.member(), Command::RoutineTurnOff(OnRoutine { routine: off.clone() }));
    assert_eq!(routine(&w, &manual).next_at, None);
    assert_eq!(routine(&w, &off).next_at, None);
    w.pass(3 * HOUR);
    w.tick();
    assert!(runs(&w, &manual).is_empty());
    assert!(runs(&w, &off).is_empty());
    // On again: from now.
    w.ok(w.member(), Command::RoutineTurnOn(OnRoutine { routine: off.clone() }));
    assert_eq!(routine(&w, &off).next_at, Some(w.now + HOUR));
}

#[test]
fn a_test_run_on_the_tick_changes_nothing() {
    let mut w = World::new();
    let id: RoutineId = made(&w.ok(w.member(), create(Scope::Workspace, "Trial", hourly(), turn("Try it.", RoutineTarget::NewThread))));
    w.ok(w.member(), Command::RoutineTest(OnRoutine { routine: id.clone() }));
    w.pass(HOUR);
    w.tick();
    assert!(run_threads(&w, &id).is_empty(), "a test run starts no thread");
    let ran = runs(&w, &id);
    assert_eq!(ran.len(), 1);
    assert_eq!(ran[0].result, Some(RunResult::Test));
    assert!(ran[0].summary.starts_with("A test run"), "{}", ran[0].summary);
}

#[test]
fn a_slot_the_record_will_not_start_is_missed_and_says_why() {
    let mut w = World::new();
    let p = w.project("Launch");
    let id: RoutineId = made(&w.ok(w.member(), create(in_project(&p), "Weekly review", hourly(), turn("Review the week.", RoutineTarget::NewThread))));
    w.ok(w.member(), Command::ProjectPause(ProjectPause { project: p.clone(), reason: "A break".into(), keep: Default::default() }));
    w.pass(HOUR);
    let events = w.tick();
    assert!(run_threads(&w, &id).is_empty(), "a paused project runs nothing");
    let ran = runs(&w, &id);
    assert_eq!(ran.len(), 1, "the slot is in its run log");
    assert_eq!(ran[0].result, Some(RunResult::Missed));
    assert!(ran[0].error.as_deref().unwrap_or("").contains("paused"), "{:?}", ran[0].error);
    assert_eq!(events_of(&events, EventKind::RunMissed).len(), 1);
    assert_eq!(routine(&w, &id).next_at, Some(START + 2 * HOUR), "its next slot stands");
}

#[test]
fn a_run_that_turns_it_off_leaves_no_next_run() {
    let mut w = World::new();
    let mut c = RoutineCreate {
        id: None,
        scope: Scope::Workspace,
        name: "Twice".into(),
        note: String::new(),
        reads: None,
        when: hourly(),
        does: turn("Go.", RoutineTarget::NewThread),
        settings: RoutineSettings::default(),
        gate: None,
    };
    c.settings.ends = RoutineEnds::After { runs: 1 };
    let id: RoutineId = made(&w.ok(w.member(), Command::RoutineCreate(c)));
    w.pass(HOUR);
    w.tick();
    let row = routine(&w, &id);
    assert_eq!(row.state, RoutineState::Off, "it made the runs it was set to");
    assert_eq!(row.next_at, None, "and keeps no next run");
    w.pass(HOUR);
    let events = w.tick();
    assert!(events_of(&events, EventKind::RoutineRescheduled).is_empty(), "no reschedule of an off routine");
    assert_eq!(runs(&w, &id).len(), 1);
}

// ---------------------------------------------------------------- run now

#[test]
fn run_now_runs_at_once_and_says_why_it_cannot() {
    let mut w = World::new();
    let id: RoutineId = made(&w.ok(w.member(), create(Scope::Workspace, "By hand", RoutineWhen::Manual, turn("Now.", RoutineTarget::NewThread))));
    let applied = run_now(&mut w, &id);
    let run: RunId = made(&applied);
    let ran = runs(&w, &id);
    assert_eq!(ran.len(), 1);
    assert_eq!(ran[0].id, run);
    assert!(ran[0].asked, "asked for");
    assert_eq!(ran[0].result, Some(RunResult::Ok));
    assert_eq!(ran[0].summary, "Started By hand", "it says what it did");
    assert_eq!(run_threads(&w, &id).len(), 1, "its thread is made at once");
    // Again within the minute: refused, nothing made.
    let refused = w.refused(w.member(), Command::RoutineRunNow(OnRoutine { routine: id.clone() }));
    assert!(refused.to_string().contains("once a minute"), "{refused}");
    assert_eq!(run_threads(&w, &id).len(), 1);
    // An off routine still runs when asked.
    w.ok(w.member(), Command::RoutineTurnOff(OnRoutine { routine: id.clone() }));
    w.pass(MINUTE);
    run_now(&mut w, &id);
    assert_eq!(run_threads(&w, &id).len(), 2);
    // A routine never runs another.
    let refused = w.refused(Actor::Routine { routine: id.clone() }, Command::RoutineRunNow(OnRoutine { routine: id.clone() }));
    assert!(matches!(refused, Rejected::NotAllowed { .. } | Rejected::MembersOnly { .. } | Rejected::Conflict { .. }), "{refused:?}");
}

#[test]
fn a_run_whose_thread_is_gone_fails_and_leaves_nothing_half_done() {
    let mut w = World::new();
    let named = w.thread(None, "Notes");
    let id: RoutineId = made(&w.ok(w.member(), create(Scope::Workspace, "Notes", RoutineWhen::Manual, turn("Add today's.", RoutineTarget::Thread { thread: named.clone() }))));
    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: named.clone() }));
    run_now(&mut w, &id);
    let ran = runs(&w, &id);
    assert_eq!(ran[0].result, Some(RunResult::Failed));
    assert!(ran[0].error.as_deref().unwrap_or("").contains("archived"), "{:?}", ran[0].error);
    assert!(thread(&w, &named).queued.is_empty(), "nothing was sent");
    assert_eq!(routine(&w, &id).failures, 1);
}

// ------------------------------------------------------------------ targets

#[test]
fn the_same_thread_is_used_run_after_run_on_its_model() {
    let mut w = World::new();
    w.harness("claude-code");
    let does = RoutineDoes::Turn {
        text: "What moved?".into(),
        thread: None,
        role: None,
        to: RoutineTarget::SameThread,
        model: Some("Opus 5.5".into()),
        harness: Some("claude-code".into()),
        effort: Some("high".into()),
        speed: None,
    };
    let id: RoutineId = made(&w.ok(w.member(), create(Scope::Workspace, "Daily", hourly(), does)));
    w.pass(HOUR);
    w.tick();
    w.pass(HOUR);
    w.tick();
    let made_threads = run_threads(&w, &id);
    assert_eq!(made_threads.len(), 1, "one thread, used again");
    let t = &made_threads[0];
    assert_eq!(t.model.as_deref(), Some("Opus 5.5"), "on the model chosen for it");
    assert!(t.chosen);
    assert!(matches!(t.origin, ThreadOrigin::Routine { listed: true, .. }), "the thread a routine keeps takes messages");
    let said = texts(t);
    assert_eq!(said.len(), 2, "both runs' messages");
    assert!(said[0].starts_with("What moved?"));
    assert!(said[0].ends_with("Work at high effort."), "{}", said[0]);
    assert_eq!(routine(&w, &id).last_thread.as_ref(), Some(&t.id));
    // Archived, the next run opens a new one.
    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: t.id.clone() }));
    w.pass(HOUR);
    w.tick();
    assert_eq!(run_threads(&w, &id).len(), 2);
}

/// The thread a workspace routine keeps, moved into a project archived
/// since, takes no run: the next opens a new one, as when it is archived
/// itself, and that one is kept after.
#[test]
fn a_kept_thread_in_an_archived_project_is_replaced_by_a_new_one() {
    let mut w = World::new();
    let id: RoutineId = made(&w.ok(w.member(), create(Scope::Workspace, "Daily", hourly(), turn("What moved?", RoutineTarget::SameThread))));
    w.pass(HOUR);
    w.tick();
    let kept = routine(&w, &id).last_thread.expect("it keeps the thread it made");
    let vault = w.project("Vault");
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: kept.clone(), project: Some(vault.clone()) }));
    w.ok(w.member(), Command::ProjectArchive(OnProject { project: vault }));
    assert_eq!(routine(&w, &id).state, RoutineState::On, "the premise: archiving that project turns no workspace routine off");
    for _ in 0..2 {
        w.pass(HOUR);
        w.tick();
    }
    assert!(runs(&w, &id).iter().all(|run| run.result == Some(RunResult::Ok)), "{:?}", runs(&w, &id));
    let fresh = routine(&w, &id).last_thread.unwrap();
    assert_ne!(fresh, kept);
    let row = thread(&w, &fresh);
    assert_eq!((row.project.as_ref(), texts(&row).len()), (None, 2), "both later runs, in the one new thread");
}

#[test]
fn a_named_thread_gets_each_run_and_no_thread_is_made() {
    let mut w = World::new();
    let named = w.thread(None, "Journal");
    let origin = thread(&w, &named).origin.clone();
    let id: RoutineId = made(&w.ok(w.member(), create(Scope::Workspace, "Journal", hourly(), turn("Write today's entry.", RoutineTarget::Thread { thread: named.clone() }))));
    w.pass(HOUR);
    w.tick();
    assert!(run_threads(&w, &id).is_empty());
    assert_eq!(texts(&thread(&w, &named)), vec!["Write today's entry.".to_owned()]);
    assert_eq!(thread(&w, &named).origin, origin, "the named thread keeps its own origin, so it stays listed");
    // The older way of naming it still works.
    let old: RoutineId = made(&w.ok(
        w.member(),
        create(Scope::Workspace, "Old", RoutineWhen::Manual, RoutineDoes::Turn { text: "Old way.".into(), thread: Some(named.clone()), role: None, to: RoutineTarget::NewThread, model: None, harness: None, effort: None, speed: None }),
    ));
    run_now(&mut w, &old);
    assert_eq!(texts(&thread(&w, &named)).last().map(String::as_str), Some("Old way."));
    assert!(run_threads(&w, &old).is_empty());
}

#[test]
fn a_projects_routine_runs_as_its_hive_in_a_discussion_it_talks_in() {
    let mut w = World::new();
    let p = w.project("Launch");
    let hive = w.project_role(&p, ProjectRole::Hive);
    let id: RoutineId = made(&w.ok(w.member(), create(in_project(&p), "Weekly review", hourly(), turn("Review the week.", RoutineTarget::NewThread))));
    w.pass(HOUR);
    w.tick();
    let made_threads = run_threads(&w, &id);
    assert_eq!(made_threads.len(), 1);
    let t = &made_threads[0];
    assert_eq!(t.project.as_ref(), Some(&p));
    assert_eq!(t.role.as_ref(), Some(&hive), "a discussion with Hive");
    assert!(matches!(t.origin, ThreadOrigin::Routine { listed: true, .. }), "a discussion with Hive the member talks in");
    assert_eq!(texts(t), vec!["Review the week.".to_owned()]);
}

#[test]
fn a_projects_routine_keeps_one_discussion() {
    let mut w = World::new();
    let p = w.project("Launch");
    let hive = w.project_role(&p, ProjectRole::Hive);
    let id: RoutineId = made(&w.ok(w.member(), create(in_project(&p), "Standup", hourly(), turn("What moved?", RoutineTarget::SameThread))));
    w.pass(HOUR);
    w.tick();
    w.pass(HOUR);
    w.tick();
    let made_threads = run_threads(&w, &id);
    assert_eq!(made_threads.len(), 1, "one discussion, used again");
    let t = &made_threads[0];
    assert_eq!(t.project.as_ref(), Some(&p));
    assert_eq!(t.role.as_ref(), Some(&hive));
    assert!(matches!(t.origin, ThreadOrigin::Routine { listed: true, .. }), "a discussion with Hive the member talks in");
    assert_eq!(texts(t).len(), 2);
}

#[test]
fn a_projects_routine_names_only_a_discussion_with_its_hive() {
    let mut w = World::new();
    let p = w.project("Launch");
    let other = w.project("Other");
    let discussion = w.discussion(&p, "Planning");
    let task_thread = w.thread(Some(&p), "Build it");
    let elsewhere = w.discussion(&other, "Theirs");
    for (to, why) in [(task_thread.clone(), "not a discussion with the project's Hive"), (elsewhere.clone(), "another project")] {
        let refused = w.refused(w.member(), create(in_project(&p), "Bad", hourly(), turn("x", RoutineTarget::Thread { thread: to })));
        assert!(refused.to_string().contains(why), "{refused}");
    }
    let origin = thread(&w, &discussion).origin.clone();
    let id: RoutineId = made(&w.ok(w.member(), create(in_project(&p), "Good", RoutineWhen::Manual, turn("Plan.", RoutineTarget::Thread { thread: discussion.clone() }))));
    run_now(&mut w, &id);
    assert_eq!(texts(&thread(&w, &discussion)), vec!["Plan.".to_owned()]);
    assert_eq!(thread(&w, &discussion).origin, origin, "the discussion keeps its own origin, so it stays among Discussions");
    assert!(run_threads(&w, &id).is_empty());
}

#[test]
fn a_routine_is_checked_for_what_its_scope_allows() {
    let mut w = World::new();
    let p = w.project("Launch");
    let outcome = w.outcome(&p, "Ship it");
    let workhorse = w.project_role(&p, ProjectRole::Workhorse);
    // Outside a project there are no tasks to file.
    let refused = w.refused(w.member(), create(Scope::Workspace, "x", hourly(), turn("x", RoutineTarget::NewTask { outcome: None })));
    assert!(refused.to_string().contains("only in a project"), "{refused}");
    // A project's routine runs as Hive: no other role, no model of its own.
    let as_workhorse = RoutineDoes::Turn { text: "x".into(), thread: None, role: Some(workhorse), to: RoutineTarget::NewThread, model: None, harness: None, effort: None, speed: None };
    let refused = w.refused(w.member(), create(in_project(&p), "x", hourly(), as_workhorse));
    assert!(refused.to_string().contains("runs as its Hive"), "{refused}");
    let with_model = RoutineDoes::Turn { text: "x".into(), thread: None, role: None, to: RoutineTarget::NewThread, model: Some("Opus 5.5".into()), harness: None, effort: None, speed: None };
    let refused = w.refused(w.member(), create(in_project(&p), "x", hourly(), with_model));
    assert!(refused.to_string().contains("Hive's model"), "{refused}");
    // A harness alone names nothing to run.
    let harness_only = RoutineDoes::Turn { text: "x".into(), thread: None, role: None, to: RoutineTarget::NewThread, model: None, harness: Some("claude-code".into()), effort: None, speed: None };
    w.harness("claude-code");
    let refused = w.refused(w.member(), create(Scope::Workspace, "x", hourly(), harness_only));
    assert!(refused.to_string().contains("model"), "{refused}");
    // An outcome of another project is refused.
    let other = w.project("Other");
    let theirs = w.outcome(&other, "Theirs");
    let refused = w.refused(w.member(), create(in_project(&p), "x", hourly(), turn("x", RoutineTarget::NewTask { outcome: Some(theirs) })));
    assert!(refused.to_string().contains("another project"), "{refused}");
    w.ok(w.member(), create(in_project(&p), "ok", hourly(), turn("x", RoutineTarget::NewTask { outcome: Some(outcome) })));
}

#[test]
fn a_new_task_is_filed_each_run() {
    let mut w = World::new();
    let p = w.project("Launch");
    let outcome = w.outcome(&p, "Ship it");
    let id: RoutineId = made(&w.ok(w.member(), create(in_project(&p), "Check the build", hourly(), turn("Check last night's build.", RoutineTarget::NewTask { outcome: Some(outcome.clone()) }))));
    w.pass(HOUR);
    w.tick();
    w.pass(HOUR);
    w.tick();
    let filed: Vec<Item> = w.store.all::<Item>().unwrap().into_iter().filter(|i| i.title == "Check the build").collect();
    assert_eq!(filed.len(), 2, "one task a run");
    assert!(filed.iter().all(|i| i.outcome.as_ref() == Some(&outcome) && i.body == "Check last night's build."));
    let ran = runs(&w, &id);
    assert_eq!(ran.len(), 2);
    assert_eq!(ran[0].items.len(), 1, "the run says what it filed");
    assert_eq!(ran[0].counts.filed, 1, "and counts it");
    assert_eq!(ran[0].summary, "Filed Check the build");
    assert!(run_threads(&w, &id).is_empty(), "a task target starts no thread itself");
}

#[test]
fn the_same_task_is_reopened_once_it_is_done() {
    let mut w = World::new();
    let p = w.project("Launch");
    let id: RoutineId = made(&w.ok(w.member(), create(in_project(&p), "Tidy the backlog", RoutineWhen::Manual, turn("Tidy the backlog.", RoutineTarget::SameTask { outcome: None }))));
    run_now(&mut w, &id);
    let first = routine(&w, &id).last_item.clone().expect("the first run files it");
    assert_eq!(w.item(&first).project.as_ref(), Some(&p));
    // Still open: left as it is.
    w.pass(MINUTE);
    run_now(&mut w, &id);
    let ran = runs(&w, &id);
    assert!(ran[1].summary.contains("still open"), "{}", ran[1].summary);
    assert_eq!(w.store.all::<Item>().unwrap().iter().filter(|i| i.title == "Tidy the backlog").count(), 1);
    // Done: the next run reopens it.
    w.close(&first, "Tidied");
    w.pass(MINUTE);
    run_now(&mut w, &id);
    assert!(w.item(&first).state.owed(), "open again");
    assert_eq!(routine(&w, &id).last_item.as_ref(), Some(&first));
    assert_eq!(w.store.all::<Item>().unwrap().iter().filter(|i| i.title == "Tidy the backlog").count(), 1, "the same task, not a new one");
}

#[test]
fn a_named_task_is_reopened_and_must_be_the_projects() {
    let mut w = World::new();
    let p = w.project("Launch");
    let other = w.project("Other");
    let outcome = w.outcome(&p, "Ship it");
    let (task, _) = w.file(w.member(), item_under(&outcome, "Rotate the keys"));
    let theirs_outcome = w.outcome(&other, "Theirs");
    let (theirs, _) = w.file(w.member(), item_under(&theirs_outcome, "Not ours"));
    let refused = w.refused(w.member(), create(in_project(&p), "x", hourly(), turn("x", RoutineTarget::Task { item: theirs })));
    assert!(refused.to_string().contains("another project"), "{refused}");
    let id: RoutineId = made(&w.ok(w.member(), create(in_project(&p), "Rotate", RoutineWhen::Manual, turn("Rotate them again.", RoutineTarget::Task { item: task.clone() }))));
    w.close(&task, "Rotated");
    run_now(&mut w, &id);
    assert!(w.item(&task).state.owed(), "reopened");
    assert_eq!(runs(&w, &id)[0].result, Some(RunResult::Ok));
}

#[test]
fn an_assistant_routine_takes_its_model_and_where_it_goes() {
    let mut w = World::new();
    w.harness("claude-code");
    // An assistant routine needs a line: without one the upsert is refused before any of this matters, so the
    // routine's own fields are checked through `routine.create` instead, which shares their checks.
    let does = RoutineDoes::Turn { text: "Plan the day.".into(), thread: None, role: None, to: RoutineTarget::SameThread, model: Some("Sol".into()), harness: Some("claude-code".into()), effort: None, speed: None };
    let id: RoutineId = made(&w.ok(w.member(), create(Scope::Workspace, "Plan", RoutineWhen::Manual, does)));
    run_now(&mut w, &id);
    let t = &run_threads(&w, &id)[0];
    assert_eq!(t.model.as_deref(), Some("Sol"));
    assert_eq!(t.harness.as_deref(), Some("claude-code"));
}

#[test]
fn a_routine_keeps_what_it_does() {
    let mut w = World::new();
    let p = w.project("Launch");
    let chat: ConnectionId = made(&w.ok(
        w.member(),
        Command::ConnectionMake(ConnectionMake {
            id: None,
            name: "The team chat".into(),
            reader: "blob:reader-1".into(),
            runs_on: RunsOn::Kind { kind: "any".into() },
            declares: Declares { reads: vec![Readable { what: "#launch".into(), options: Vec::new() }], ..Declares::default() },
            credential: None,
            kind: None,
            backend: ConnectionBackend::Reader,
            summary: None,
            use_when: None,
            reach: None,
            reader_text: None,
        }),
    ));
    let reads = Reads { connection: chat.clone(), what: "#launch".into() };
    let files: RoutineId = made(&w.ok(
        w.member(),
        Command::RoutineCreate(RoutineCreate {
            id: None,
            scope: in_project(&p),
            name: "Sweep".into(),
            note: String::new(),
            reads: Some(reads.clone()),
            when: hourly(),
            does: RoutineDoes::File { outcome: None },
            settings: RoutineSettings::default(),
            gate: None,
        }),
    ));
    let checks: RoutineId = made(&w.ok(w.member(), create(in_project(&p), "Health", hourly(), RoutineDoes::Check { name: "health".into() })));
    for id in [&files, &checks] {
        let before = routine(&w, id);
        let refused = w.refused(
            w.member(),
            Command::RoutineUpdate(RoutineUpdate {
                routine: id.clone(),
                name: None,
                note: None,
                reads: None,
                when: None,
                does: Some(turn("Now say something.", RoutineTarget::NewThread)),
                settings: None,
                gate: None,
            }),
        );
        assert!(refused.to_string().contains("keeps what it does"), "{refused}");
        let after = routine(&w, id);
        assert_eq!(after.does, before.does, "what it does is as it was");
        assert_eq!(after.reads, before.reads, "and what it reads");
    }
    assert_eq!(routine(&w, &files).reads, Some(reads.clone()));
    // A routine that starts turns reads no connection.
    let mut both = RoutineCreate {
        id: None,
        scope: in_project(&p),
        name: "Both".into(),
        note: String::new(),
        reads: Some(reads),
        when: hourly(),
        does: turn("x", RoutineTarget::NewThread),
        settings: RoutineSettings::default(),
        gate: None,
    };
    let refused = w.refused(w.member(), Command::RoutineCreate(both.clone()));
    assert!(refused.to_string().contains("reads no connection"), "{refused}");
    // Changing a turn routine's text and target is fine.
    both.reads = None;
    let turns: RoutineId = made(&w.ok(w.member(), Command::RoutineCreate(both)));
    w.ok(
        w.member(),
        Command::RoutineUpdate(RoutineUpdate {
            routine: turns.clone(),
            name: None,
            note: None,
            reads: None,
            when: None,
            does: Some(turn("y", RoutineTarget::NewTask { outcome: None })),
            settings: None,
            gate: None,
        }),
    );
}

// --------------------------------------------------------------- discussions

fn reorder(project: &ProjectId, order: &[&ThreadId]) -> Command {
    Command::ThreadReorder(ThreadReorder { project: Some(project.clone()), order: order.iter().map(|t| (*t).clone()).collect() })
}

fn ranks(w: &World, ids: &[&ThreadId]) -> Vec<Option<Rank>> {
    ids.iter().map(|id| thread(w, id).rank).collect()
}

#[test]
fn discussions_are_put_in_the_members_order() {
    let mut w = World::new();
    let p = w.project("Launch");
    let a = w.discussion(&p, "A");
    let b = w.discussion(&p, "B");
    let c = w.discussion(&p, "C");
    assert_eq!(ranks(&w, &[&a, &b, &c]), vec![None, None, None], "never placed");
    w.ok(w.member(), reorder(&p, &[&c, &a, &b]));
    let r = ranks(&w, &[&c, &a, &b]);
    assert!(r.iter().all(Option::is_some));
    assert!(r[0] < r[1] && r[1] < r[2], "{r:?}");
    // Again, another way round: B first.
    w.ok(w.member(), reorder(&p, &[&b, &c, &a]));
    let r = ranks(&w, &[&b, &c, &a]);
    assert!(r[0] < r[1] && r[1] < r[2], "{r:?}");
    // Two named of three: the one left out keeps its place among them.
    let left = thread(&w, &a).rank;
    w.ok(w.member(), reorder(&p, &[&c, &b]));
    let (rc, rb) = (thread(&w, &c).rank, thread(&w, &b).rank);
    assert!(rc < rb, "{rc:?} {rb:?}");
    assert_eq!(thread(&w, &a).rank, left, "untouched");
    // A new discussion is unplaced, shown first until the member places it.
    let d = w.discussion(&p, "D");
    assert_eq!(thread(&w, &d).rank, None);
}

#[test]
fn discussions_are_ordered_by_the_member_in_their_own_project() {
    let mut w = World::new();
    let p = w.project("Launch");
    let other = w.project("Other");
    let a = w.discussion(&p, "A");
    let theirs = w.discussion(&other, "Theirs");
    let refused = w.refused(w.member(), reorder(&p, &[&a, &theirs]));
    assert!(refused.to_string().contains("another project"), "{refused}");
    let refused = w.refused(w.member(), reorder(&p, &[&a, &a]));
    assert!(refused.to_string().contains("twice"), "{refused}");
    // An idle thread (no turn of the member's) asks the member for its
    // project's order (TP-3). `thread.reorder` is not always asked: on the
    // member's own turn a thread in this project would apply it in its own
    // project's scope.
    let applied = w.ok(World::agent(&a), reorder(&p, &[&a]));
    assert!(matches!(applied.output, Output::Raised { .. }), "{:?}", applied.output);
    assert_eq!(ranks(&w, &[&a]), vec![None], "an asked order places nothing until the member's yes");
}

fn reorder_home(order: &[&ThreadId]) -> Command {
    Command::ThreadReorder(ThreadReorder { project: None, order: order.iter().map(|t| (*t).clone()).collect() })
}

#[test]
fn home_threads_are_put_in_the_members_order_and_stay() {
    let mut w = World::new();
    let a = w.thread(None, "A");
    let b = w.thread(None, "B");
    let c = w.thread(None, "C");
    assert_eq!(ranks(&w, &[&a, &b, &c]), vec![None, None, None], "never placed");
    w.ok(w.member(), reorder_home(&[&c, &a, &b]));
    let r = ranks(&w, &[&c, &a, &b]);
    assert!(r.iter().all(Option::is_some));
    assert!(r[0] < r[1] && r[1] < r[2], "{r:?}");
    // Another way round, and the ranks stay put between calls.
    w.ok(w.member(), reorder_home(&[&b, &c, &a]));
    let r = ranks(&w, &[&b, &c, &a]);
    assert!(r[0] < r[1] && r[1] < r[2], "{r:?}");
    // Two named of three: the one left out keeps its rank and its place.
    let left = thread(&w, &a).rank;
    w.ok(w.member(), reorder_home(&[&c, &b]));
    let (rc, rb) = (thread(&w, &c).rank, thread(&w, &b).rank);
    assert!(rc < rb, "{rc:?} {rb:?}");
    assert_eq!(thread(&w, &a).rank, left, "untouched");
    assert!(rb < left, "the left-out one stays last: {rb:?} {left:?}");
    // A new Home thread is unplaced until the member places it.
    let d = w.thread(None, "D");
    assert_eq!(thread(&w, &d).rank, None);
    // A discussion's rank is not touched by the Home order.
    let p = w.project("Launch");
    let x = w.discussion(&p, "X");
    w.ok(w.member(), reorder_home(&[&d, &c]));
    assert_eq!(thread(&w, &x).rank, None, "a project's discussion is not a Home thread");
}

#[test]
fn home_and_project_orders_do_not_mix() {
    let mut w = World::new();
    let p = w.project("Launch");
    let home = w.thread(None, "Home");
    let disc = w.discussion(&p, "Disc");
    let refused = w.refused(w.member(), reorder_home(&[&home, &disc]));
    assert!(refused.to_string().contains("in a project"), "{refused}");
    let refused = w.refused(w.member(), reorder(&p, &[&disc, &home]));
    assert!(refused.to_string().contains("another project"), "{refused}");
    let refused = w.refused(w.member(), reorder_home(&[]));
    assert!(refused.to_string().contains("name the threads"), "{refused}");
    // An idle Home thread (no turn of the member's) asks him for the Home
    // order (TP-3); on his own turn it would apply it
    // (`TURN_APPLIES_AT_WORKSPACE`).
    let applied = w.ok(World::agent(&home), reorder_home(&[&home]));
    assert!(matches!(applied.output, Output::Raised { .. }), "{:?}", applied.output);
    assert_eq!(ranks(&w, &[&home, &disc]), vec![None, None], "neither a refused nor an asked order places anything");
}

#[test]
fn a_thread_is_pinned_and_unpinned() {
    let mut w = World::new();
    let p = w.project("Launch");
    for id in [w.thread(None, "Home"), w.discussion(&p, "Disc")] {
        assert!(!thread(&w, &id).pinned);
        w.ok(w.member(), Command::ThreadPin(ThreadPin { thread: id.clone(), on: true }));
        assert!(thread(&w, &id).pinned);
        w.ok(w.member(), Command::ThreadPin(ThreadPin { thread: id.clone(), on: false }));
        assert!(!thread(&w, &id).pinned);
    }
}

#[test]
fn a_thread_moved_to_another_list_comes_unplaced() {
    let mut w = World::new();
    let p = w.project("Launch");
    let q = w.project("Other");
    let a = w.discussion(&p, "A");
    let b = w.discussion(&p, "B");
    let home = w.thread(None, "Home");
    let other = w.thread(None, "Other home");
    w.ok(w.member(), reorder(&p, &[&b, &a]));
    w.ok(w.member(), reorder_home(&[&other, &home]));
    assert!(thread(&w, &a).rank.is_some() && thread(&w, &home).rank.is_some());
    // A placed discussion moved Home, a placed Home thread moved into a project, and one moved between projects:
    // each comes unplaced, on top of its new list, never on a rank from the list it left.
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: a.clone(), project: None }));
    assert_eq!(thread(&w, &a).rank, None);
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: home.clone(), project: Some(p.clone()) }));
    assert_eq!(thread(&w, &home).rank, None);
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: b.clone(), project: Some(q.clone()) }));
    assert_eq!(thread(&w, &b).rank, None);
    // The ones left behind keep their places.
    assert!(thread(&w, &other).rank.is_some());
}

#[test]
fn a_reorder_without_a_project_reads_as_home() {
    let order: ThreadReorder = serde_json::from_value(serde_json::json!({ "order": [] })).unwrap();
    assert_eq!(order.project, None);
    let p = ProjectId::parse("prj_01JD0000000000000000000001").unwrap();
    let named: ThreadReorder =
        serde_json::from_value(serde_json::json!({ "project": p.to_string(), "order": [] })).unwrap();
    assert_eq!(named.project, Some(p));
}

// --------------------------------------------------------------- references

#[test]
fn an_outcome_and_a_task_are_references_a_message_carries() {
    let mut w = World::new();
    let p = w.project("Spring launch");
    let outcome = w.outcome(&p, "Ship the beta");
    let (task, _) = w.file(w.member(), item_under(&outcome, "Write the release notes"));
    let to = w.discussion(&p, "Planning");
    let attached = SendAttached {
        thread: to.clone(),
        text: "Look at these".into(),
        notes: Vec::new(),
        refs: vec![Reference { kind: RefKind::Outcome, id: outcome.to_string() }, Reference { kind: RefKind::Item, id: task.to_string() }],
        events: Vec::new(),
        steer: false,
        mentions: Vec::new(),
        attachments: Vec::new(),
        files: Vec::new(),
        stored: Vec::new(),
        promoted_files: Vec::new(),
        execution_target: None,
        draft: None,
    };
    w.ok(w.member(), Command::ThreadSendAttached(attached));
    let text = thread(&w, &to).queued.last().unwrap().text.clone();
    assert!(text.contains("Reference to the outcome \u{201C}Ship the beta\u{201D}"), "{text}");
    assert!(text.contains("Reference to the task \u{201C}Write the release notes\u{201D}"), "{text}");
    assert!(text.contains("Spring launch"), "{text}");
    assert!(text.contains("`record_rows`"), "{text}");
    // One that is not there is refused as nothing.
    let gone = SendAttached {
        thread: to.clone(),
        text: "x".into(),
        notes: Vec::new(),
        refs: vec![Reference { kind: RefKind::Outcome, id: "out_01JZZZZZZZZZZZZZZZZZZZZZZZ".into() }],
        events: Vec::new(),
        steer: false,
        mentions: Vec::new(),
        attachments: Vec::new(),
        files: Vec::new(),
        stored: Vec::new(),
        promoted_files: Vec::new(),
        execution_target: None,
        draft: None,
    };
    let refused = w.refused(w.member(), Command::ThreadSendAttached(gone));
    assert!(matches!(refused, Rejected::NotFound { .. }), "{refused:?}");
}

// ------------------------------------------------------- missed runs, test runs

#[test]
fn a_streak_of_slots_missed_for_the_same_reason_is_one_missed_run() {
    let mut w = World::new();
    let p = w.project("Launch");
    let id: RoutineId = made(&w.ok(w.member(), create(in_project(&p), "Weekly review", hourly(), turn("Review the week.", RoutineTarget::NewThread))));
    w.ok(w.member(), Command::ProjectPause(ProjectPause { project: p.clone(), reason: "A break".into(), keep: Default::default() }));
    for _ in 0..5 {
        w.pass(HOUR);
        w.tick();
    }
    let ran = runs(&w, &id);
    assert_eq!(ran.len(), 1, "one missed run for the streak: {ran:?}");
    assert_eq!(ran[0].result, Some(RunResult::Missed));
    assert_eq!(routine(&w, &id).next_at, Some(START + 6 * HOUR), "its slots still move on");
}

#[test]
fn missed_runs_push_older_runs_out_of_what_devices_hold() {
    let mut w = World::new();
    let id: RoutineId = made(&w.ok(w.member(), create(Scope::Workspace, "Sweep", RoutineWhen::Manual, turn("Sweep.", RoutineTarget::NewThread))));
    let mut missed: Vec<String> = Vec::new();
    for n in 0..12 {
        let why = if n % 2 == 0 { "a run was still going" } else { "the project is paused" };
        let applied = w.hub(Command::HubRunMissed(RunMissed { routine: id.clone(), why: why.into() })).unwrap();
        let run: RunId = made(&applied);
        missed.push(run.to_string());
        w.pass(MINUTE);
    }
    let changes = w.store.changes_since(SyncCollection::Open, Revision::ZERO).unwrap();
    let held: Vec<String> = changes
        .iter()
        .filter_map(|change| match change {
            Change::Put { row: AnyRow::Run(run) } if run.routine == id => Some(run.id.to_string()),
            _ => None,
        })
        .collect();
    assert!(held.len() <= RUNS_HELD as usize, "{held:?}");
    assert!(held.iter().all(|run| missed[2..].contains(run)), "{held:?}");
    let gone: Vec<String> = changes
        .iter()
        .filter_map(|change| match change {
            Change::Gone { row, .. } if row.kind == RowKind::Run => Some(row.id.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(gone, [missed[0].clone(), missed[1].clone()]);
}

fn plain(summary: &str) {
    assert!(!summary.contains('`'), "{summary}");
    assert!(!summary.contains("item.file") && !summary.contains("item.reopen"), "{summary}");
}

#[test]
fn a_test_run_says_in_plain_words_the_task_it_would_have_filed() {
    let mut w = World::new();
    let p = w.project("Launch");
    let id: RoutineId = made(&w.ok(w.member(), create(in_project(&p), "Check the build", RoutineWhen::Manual, turn("Check last night's build.", RoutineTarget::NewTask { outcome: None }))));
    w.ok(w.member(), Command::RoutineTest(OnRoutine { routine: id.clone() }));
    run_now(&mut w, &id);
    let ran = runs(&w, &id);
    assert_eq!(ran[0].result, Some(RunResult::Test));
    assert_eq!(ran[0].summary, "A test run: it would have filed Check the build");
    plain(&ran[0].summary);
    assert_eq!(w.store.all::<Item>().unwrap().iter().filter(|i| i.title == "Check the build").count(), 0, "nothing is filed");
}

#[test]
fn a_test_run_says_in_plain_words_the_task_it_would_have_reopened() {
    let mut w = World::new();
    let p = w.project("Launch");
    let outcome = w.outcome(&p, "Ship it");
    let (task, _) = w.file(w.member(), item_under(&outcome, "Rotate the keys"));
    let id: RoutineId = made(&w.ok(w.member(), create(in_project(&p), "Rotate", RoutineWhen::Manual, turn("Rotate them again.", RoutineTarget::Task { item: task.clone() }))));
    w.close(&task, "Rotated");
    w.ok(w.member(), Command::RoutineTest(OnRoutine { routine: id.clone() }));
    run_now(&mut w, &id);
    let ran = runs(&w, &id);
    assert_eq!(ran[0].result, Some(RunResult::Test));
    assert_eq!(ran[0].summary, "A test run: it would have reopened Rotate the keys");
    plain(&ran[0].summary);
    assert!(!w.item(&task).state.owed(), "not reopened");
}

#[test]
fn a_weekly_slot_a_clock_change_skips_runs_the_week_after() {
    let mut w = World::new();
    w.ok(w.member(), Command::WorkspaceSetTimezone(SetTimezone { timezone: "Europe/Berlin".into() }));
    // Sunday 21 Mar 2027, 01:00 UTC (02:00 in Berlin). Sundays at 02:30;
    // the next Sunday's 02:30 does not happen, as the clocks go forward.
    w.pass(123 * DAY + 16 * HOUR);
    let mut c = RoutineCreate {
        id: None,
        scope: Scope::Workspace,
        name: "Sunday sweep".into(),
        note: String::new(),
        reads: None,
        when: RoutineWhen::At { at: AtTimes { times: vec![2 * 60 + 30], days: vec![Weekday::Sun] } },
        does: turn("Sweep.", RoutineTarget::NewThread),
        settings: RoutineSettings::default(),
        gate: None,
    };
    c.settings.ends = RoutineEnds::On { date: w.now + 120 * DAY };
    let id: RoutineId = made(&w.ok(w.member(), Command::RoutineCreate(c)));
    let slot = w.now + 30 * MINUTE;
    assert_eq!(routine(&w, &id).next_at, Some(slot));
    w.pass(30 * MINUTE);
    w.tick();
    assert_eq!(runs(&w, &id).len(), 1);
    let row = routine(&w, &id);
    assert_eq!(row.state, RoutineState::On, "months from its end, it stays on");
    assert_eq!(row.next_at, Some(slot + 14 * DAY - HOUR), "Sunday 4 Apr, 02:30 summer time");
}

// ------------------------------------------------------------- its harness

/// A routine on a model two harnesses run names its harness, as a thread
/// is made or handed off with one: with none it is refused, listing both;
/// with one, each run's thread runs there.
#[test]
fn a_routine_on_a_model_two_harnesses_run_names_its_harness() {
    let mut w = World::new();
    w.account("the main account");
    w.harness("a-harness");
    w.harness("b-harness");
    w.ok(
        w.member(),
        Command::ModelAdd(ModelAdd {
            name: "two-model".into(),
            names: ModelNames {
                harnesses: vec![
                    HarnessName { harness: "a-harness".into(), name: "two".into() },
                    HarnessName { harness: "b-harness".into(), name: "two".into() },
                ],
                ..ModelNames::default()
            },
            efforts: Vec::new(),
            accounts: vec!["the main account".into()],
        }),
    );
    let on = |harness: Option<&str>| RoutineDoes::Turn {
        text: "Sum up the night.".into(),
        thread: None,
        role: None,
        to: RoutineTarget::NewThread,
        model: Some("two-model".into()),
        harness: harness.map(str::to_owned),
        effort: None,
        speed: None,
    };
    match w.refused(w.member(), create(Scope::Workspace, "Morning brief", hourly(), on(None))) {
        Rejected::HarnessNeeded { model, mut harnesses } => {
            harnesses.sort();
            assert_eq!((model.as_str(), harnesses), ("two-model", vec!["a-harness".to_owned(), "b-harness".to_owned()]));
        }
        other => panic!("refused otherwise: {other:?}"),
    }
    let id: RoutineId = made(&w.ok(w.member(), create(Scope::Workspace, "Morning brief", hourly(), on(Some("b-harness")))));
    run_now(&mut w, &id);
    let made_threads = run_threads(&w, &id);
    assert_eq!(made_threads.len(), 1);
    let t = &made_threads[0];
    assert_eq!((t.model.as_deref(), t.harness.as_deref()), (Some("two-model"), Some("b-harness")));
    assert_eq!(texts(t), vec!["Sum up the night.".to_owned()]);
}
