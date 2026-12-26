//! Proactive Hive check-in: the schedule is never starved by a busy
//! project, a quiet one with open outcomes or commitments is woken once a
//! day for a Horizon check, an active one carries one every four hours
//! (kept when its turn fails), and the digest names the discussions a
//! member wrote in since the last check-in, and the asks to the member 12
//! hours unrefreshed (which wake a quiet project too). Each costs nothing (no line, no
//! write) when it has nothing to say.
//!
//! Run with `cargo test -p pill-record --test check_in check_in_proactive::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::{ASKS_TO_REFRESH_LABEL, ASK_REFRESH_AGE_MS, CHECK_IN, CHECK_IN_LINE, DIGEST_HEAD, EVENT_COALESCE_MS, DISPATCH_LINE, MICRO_CHECK_IN_LINE, TOLD};

/// What a trailing edge's check-in is told (`hub::PENDING_LINE`).
const PENDING: &str = "Work came while a check-in ran or just after one";
/// How the digest's Horizon check line starts.
const HORIZON: &str = "  Horizon check: due (";
/// How the digest's member discussions line starts.
const MEMBERS: &str = "  Member discussions since last check-in: ";
const SECOND: Millis = 1_000;

fn project_row(w: &World, id: &ProjectId) -> Project {
    w.store.find::<Project>(id.as_str()).unwrap().unwrap()
}

fn thread_row(w: &World, id: &ThreadId) -> Thread {
    w.store.find::<Thread>(id.as_str()).unwrap().unwrap()
}

fn checked_in(events: &[Event]) -> Vec<&Event> {
    events_of(events, EventKind::ProjectHiveCheckedIn)
}

/// Every check-in the hub opened in a project, oldest first.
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

/// Everything the hub told a thread that no turn has taken yet.
fn told_text(thread: &Thread) -> String {
    thread.queued.iter().filter(|m| m.id.starts_with(TOLD) && matches!(m.by, Actor::Hub)).map(|m| m.text.clone()).collect::<Vec<_>>().join("\n")
}

/// The `- ` lines the hub told a thread.
fn told_lines(thread: &Thread) -> Vec<String> {
    told_text(thread).lines().filter_map(|l| l.strip_prefix("- ")).map(str::to_owned).collect()
}

fn wants(thread: &ThreadId) -> Command {
    Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })
}

/// A thread's turn runs: what waits in it is handed over.
fn run(w: &mut World, thread: &ThreadId) {
    let started = w.hub(wants(thread)).unwrap();
    assert_eq!(started.output, Output::Started, "{:?}", started.output);
    for message in thread_row(w, thread).queued {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: message.id })).unwrap();
    }
}

fn end(w: &mut World, thread: &ThreadId, how: HowEnded) {
    let turn = thread_row(w, thread).turn;
    w.hub(Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn, how, reason: (how != HowEnded::Completed).then(|| "it went wrong".to_owned()) })).unwrap();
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

fn held_for(outcome: &OutcomeId, title: &str, role: &RoleId) -> ItemFile {
    let mut file = item_under(outcome, title);
    file.holder = Some(Holder::Agent { role: Some(role.clone()) });
    file.auto_dispatch = Some(false);
    file
}

fn set_heartbeat(project: &ProjectId, minutes: Option<u32>) -> Command {
    Command::ProjectSetHiveHeartbeat(ProjectSetHiveHeartbeat { project: project.clone(), minutes, skip_when_inactive: None })
}

fn set_at_once(role: &RoleId, at_once: u32) -> Command {
    Command::RoleUpdate(RoleUpdate {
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
        stuck_if_silent: None,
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
    })
}

/// A project with an outcome and one item held for its workhorse, filed by
/// its Hive, nothing waiting to be told: active at every beat.
fn busy(w: &mut World, name: &str) -> (ProjectId, RoleId) {
    let project = w.project(name);
    let outcome = w.outcome(&project, "The press kit");
    let workhorse = w.project_role(&project, ProjectRole::Workhorse);
    let hive = w.hive(&project);
    w.file(World::agent(&hive), held_for(&outcome, "Draft the release notes", &workhorse));
    w.ok(w.member(), set_at_once(&workhorse, 1));
    drain(w, &project);
    (project, workhorse)
}

/// The check-in this tick's beat opened (one, and opened), with its text.
fn beat_opens(w: &mut World, project: &ProjectId) -> (ThreadId, String) {
    let events = w.tick();
    let beat = checked_in(&events);
    assert_eq!(beat.len(), 1, "{events:?}");
    assert_eq!(beat[0].detail["opened"], true, "{:?}", beat[0].detail);
    let id: ThreadId = serde_json::from_value(beat[0].detail["thread"].clone()).unwrap();
    let thread = thread_row(w, &id);
    assert_eq!(thread.project.as_ref(), Some(project));
    let text = told_text(&thread);
    assert!(text.contains(DIGEST_HEAD) && told_lines(&thread).last().map(String::as_str) == Some(CHECK_IN_LINE), "a periodic check-in: {text}");
    (id, text)
}

/// [`beat_opens`], then its turn runs and completes.
fn beat_settles(w: &mut World, project: &ProjectId) -> String {
    let (id, text) = beat_opens(w, project);
    run(w, &id);
    end(w, &id, HowEnded::Completed);
    drain(w, project);
    text
}

/// Nothing opened or written for the project at each of these offsets
/// from now, in turn.
fn quiet_at(w: &mut World, project: &ProjectId, offsets: &[Millis]) {
    let before = project_row(w, project);
    let opened = check_ins(w, project).len();
    let from = w.now;
    for at in offsets {
        w.now = from + at;
        let events = w.tick();
        assert!(checked_in(&events).is_empty(), "at +{at}: {events:?}");
    }
    assert_eq!(check_ins(w, project).len(), opened, "no check-in opened");
    assert_eq!(project_row(w, project).rev, before.rev, "nothing written for it");
}

// ------------------------------------------------------- reliable scheduling

/// Work marked for a trailing edge and the schedule due on the same tick:
/// the periodic check-in opens first and takes it in (the mark cleared),
/// and no trailing edge follows it.
#[test]
fn a_due_beat_opens_before_a_trailing_edge_on_the_same_tick() {
    let mut w = World::new();
    let (launch, workhorse) = busy(&mut w, "Spring launch");
    w.pass(10 * MINUTE);
    let first = beat_opens(&mut w, &launch).0;
    run(&mut w, &first);
    // More room while it runs: the project is marked.
    w.ok(w.member(), set_at_once(&workhorse, 4));
    assert!(project_row(&w, &launch).dispatch_pending);
    end(&mut w, &first, HowEnded::Completed);

    // Ten minutes on: cooldown past and the beat due together.
    w.pass(10 * MINUTE);
    let (periodic, text) = beat_opens(&mut w, &launch);
    assert!(!text.contains(PENDING), "no trailing edge's line: {text}");
    let row = project_row(&w, &launch);
    assert!(!row.dispatch_pending, "the periodic check-in took the work in");
    assert_eq!(row.check_in.as_ref(), Some(&periodic));
    assert_eq!(row.hive_beat_at, Some(w.now));
    // Nothing more past the cooldown: one check-in, not two.
    w.pass(EVENT_COALESCE_MS);
    assert!(events_of(&w.tick(), EventKind::ThreadCreated).is_empty());
}

/// A check-in an event opened (a dispatch, then a trailing edge) when the
/// beat comes due defers it: nothing counted, the beat's time unmoved, and
/// the periodic check-in opens on the first tick after that one ends.
#[test]
fn an_event_check_in_under_way_defers_the_beat_never_drops_it() {
    let mut w = World::new();
    let (launch, workhorse) = busy(&mut w, "Spring launch");
    w.pass(10 * MINUTE);
    beat_settles(&mut w, &launch);
    let beat = project_row(&w, &launch).hive_beat_at;

    // More room with nothing under way: an event's check-in, at once.
    w.pass(EVENT_COALESCE_MS);
    w.ok(w.member(), set_at_once(&workhorse, 4));
    let event = project_row(&w, &launch).check_in.expect("an event's check-in");
    assert!(told_lines(&thread_row(&w, &event)).contains(&DISPATCH_LINE.to_owned()), "{:?}", told_lines(&thread_row(&w, &event)));

    // The beat comes due while it waits: deferred, nothing written.
    w.pass(10 * MINUTE - EVENT_COALESCE_MS);
    let events = w.tick();
    assert!(checked_in(&events).is_empty(), "{events:?}");
    assert!(events_of(&events, EventKind::ThreadCreated).is_empty());
    assert_eq!(project_row(&w, &launch).hive_beat_at, beat, "the beat's time unmoved");
    // Still deferred while it runs.
    run(&mut w, &event);
    w.pass(5 * MINUTE);
    assert!(checked_in(&w.tick()).is_empty());
    end(&mut w, &event, HowEnded::Completed);
    // The first tick after: the periodic check-in, at once.
    let (periodic, _) = beat_opens(&mut w, &launch);
    assert_ne!(periodic, event);
    assert_eq!(project_row(&w, &launch).hive_beat_at, Some(w.now));

    // A trailing edge under way defers it alike.
    run(&mut w, &periodic);
    w.ok(w.member(), set_at_once(&workhorse, 6));
    assert!(project_row(&w, &launch).dispatch_pending);
    end(&mut w, &periodic, HowEnded::Completed);
    w.pass(EVENT_COALESCE_MS);
    let tick = w.tick();
    assert!(checked_in(&tick).is_empty(), "the beat is not due yet");
    let trailing = project_row(&w, &launch).check_in.unwrap();
    assert_ne!(trailing, periodic);
    assert!(told_lines(&thread_row(&w, &trailing)).contains(&PENDING.to_owned()));
    let beat = project_row(&w, &launch).hive_beat_at;
    w.pass(10 * MINUTE);
    assert!(checked_in(&w.tick()).is_empty(), "deferred behind the trailing edge");
    assert_eq!(project_row(&w, &launch).hive_beat_at, beat);
    run(&mut w, &trailing);
    end(&mut w, &trailing, HowEnded::Completed);
    beat_opens(&mut w, &launch);
}

/// A micro check-in (repeated sandbox failures) under way defers the beat
/// alike: nothing counted, its time unmoved, and the periodic check-in
/// opens on the first tick after it ends.
#[test]
fn a_micro_check_in_under_way_defers_the_beat() {
    let mut w = World::new();
    let (launch, _) = busy(&mut w, "Spring launch");
    w.pass(10 * MINUTE);
    beat_settles(&mut w, &launch);
    let beat = project_row(&w, &launch).hive_beat_at;
    w.pass(EVENT_COALESCE_MS);
    for n in 0..3 {
        let failed = serde_json::json!({ "name": "hub.sandbox_job_failed", "args": { "project": launch, "job": format!("job_01JD000000000000000000000{n}"), "queue": "Sandbox queue: total 4/4 (6 queued)" } });
        w.hub(serde_json::from_value(failed).unwrap()).unwrap();
    }
    let micro = project_row(&w, &launch).check_in.expect("a micro check-in");
    assert!(told_lines(&thread_row(&w, &micro)).contains(&MICRO_CHECK_IN_LINE.to_owned()), "{:?}", told_lines(&thread_row(&w, &micro)));

    w.pass(10 * MINUTE - EVENT_COALESCE_MS);
    let events = w.tick();
    assert!(checked_in(&events).is_empty(), "{events:?}");
    assert!(events_of(&events, EventKind::ThreadCreated).is_empty());
    assert_eq!(project_row(&w, &launch).hive_beat_at, beat, "the beat's time unmoved");
    run(&mut w, &micro);
    w.pass(5 * MINUTE);
    assert!(checked_in(&w.tick()).is_empty(), "still deferred while it runs");
    end(&mut w, &micro, HowEnded::Completed);
    let (periodic, _) = beat_opens(&mut w, &launch);
    assert_ne!(periodic, micro);
    assert_eq!(project_row(&w, &launch).hive_beat_at, Some(w.now));
}

/// A periodic check-in still under way takes the next beat in, as before:
/// counted (`told`), nothing opened, the beat's time moved on.
#[test]
fn a_periodic_check_in_under_way_still_coalesces_the_next_beat() {
    let mut w = World::new();
    let (launch, _) = busy(&mut w, "Spring launch");
    w.pass(10 * MINUTE);
    let (first, _) = beat_opens(&mut w, &launch);
    w.pass(10 * MINUTE);
    let events = w.tick();
    let beat = checked_in(&events);
    assert_eq!(beat.len(), 1, "{events:?}");
    assert_eq!(beat[0].detail["coalesced"], "told");
    assert_eq!(beat[0].detail["thread"], serde_json::Value::Null);
    assert!(events_of(&events, EventKind::ThreadCreated).is_empty());
    assert_eq!(project_row(&w, &launch).hive_beat_at, Some(w.now));
    assert_eq!(project_row(&w, &launch).check_in, Some(first));
}

/// With the schedule off, work that came while a check-in ran still gets
/// its trailing edge.
#[test]
fn with_the_schedule_off_a_trailing_edge_still_opens() {
    let mut w = World::new();
    let (launch, workhorse) = busy(&mut w, "Spring launch");
    w.ok(w.member(), set_heartbeat(&launch, Some(0)));
    w.pass(MINUTE);
    w.ok(w.member(), set_at_once(&workhorse, 2));
    let event = project_row(&w, &launch).check_in.expect("an event's check-in");
    run(&mut w, &event);
    w.ok(w.member(), set_at_once(&workhorse, 4));
    assert!(project_row(&w, &launch).dispatch_pending);
    end(&mut w, &event, HowEnded::Completed);
    w.pass(EVENT_COALESCE_MS);
    let tick = w.tick();
    assert!(checked_in(&tick).is_empty(), "no schedule");
    let trailing = project_row(&w, &launch).check_in.unwrap();
    assert_ne!(trailing, event);
    assert!(told_lines(&thread_row(&w, &trailing)).contains(&PENDING.to_owned()));
    assert!(!project_row(&w, &launch).dispatch_pending);
}

// ------------------------------------------------------------ horizon checks

/// How far past a day a quiet project's Horizon wake may be put off
/// (`check_in::HORIZON_SPREAD_MS`), by an offset its id picks.
const SPREAD: Millis = 2 * HOUR;
/// The tick step [`wakes`] looks for a wake with.
const STEP: Millis = 10 * SECOND;
/// Stepping by [`STEP`] lands on `+ SPREAD` itself, past the largest offset.
const _: () = assert!(SPREAD % STEP == 0);

/// The project's next quiet wake: ticks every [`STEP`] from `from` until a
/// beat opens a check-in for it (through `from + SPREAD`), nothing opened
/// for it before; leaves the clock there. Its id and when it opened.
fn wakes(w: &mut World, project: &ProjectId, from: Millis) -> (ThreadId, Millis) {
    w.now = from;
    while w.now <= from + SPREAD {
        let events = w.tick();
        let beat: Vec<&Event> = checked_in(&events).into_iter().filter(|e| e.row.id == project.as_str()).collect();
        if let Some(beat) = beat.first() {
            assert_eq!(beat.detail["opened"], true, "{:?}", beat.detail);
            return (serde_json::from_value(beat.detail["thread"].clone()).unwrap(), w.now);
        }
        w.now += STEP;
    }
    panic!("no wake within {SPREAD} ms of {from}");
}

/// The check-in a quiet wake opened, its turn run and completed: its text.
fn settles(w: &mut World, project: &ProjectId, thread: &ThreadId) -> String {
    let text = told_text(&thread_row(w, thread));
    assert!(text.contains(DIGEST_HEAD), "{text}");
    run(w, thread);
    end(w, thread, HowEnded::Completed);
    drain(w, project);
    text
}

/// A quiet project with an open outcome sleeps through the day at no cost,
/// is woken once a day on (put off by its own offset of up to two hours)
/// for a Horizon check, stamped, then sleeps another day.
#[test]
fn a_quiet_project_with_an_open_outcome_is_woken_once_a_day_for_a_horizon_check() {
    let mut w = World::new();
    let quiet = w.project("Quiet");
    w.outcome(&quiet, "Someday");
    assert_eq!(project_row(&w, &quiet).hive_beat_at, Some(START));
    quiet_at(&mut w, &quiet, &[10 * MINUTE, 30 * MINUTE, 12 * HOUR, 23 * HOUR, DAY - SECOND]);

    let (first, woke) = wakes(&mut w, &quiet, START + DAY);
    let text = settles(&mut w, &quiet, &first);
    assert!(text.contains(&format!("{HORIZON}1d")) && text.contains("since last) — sweep open outcomes, rules, wiki, recent member discussions and Memory"), "{text}");
    let row = project_row(&w, &quiet);
    assert_eq!(row.last_horizon_check_at, Some(woke));
    assert_eq!(row.periodic_pending, None, "completed");

    quiet_at(&mut w, &quiet, &[10 * MINUTE, 12 * HOUR, 23 * HOUR, DAY - SECOND]);
    let (second, again) = wakes(&mut w, &quiet, woke + DAY);
    // The same offset every day: as far past the day as the first.
    assert_eq!(again - woke, woke - START, "its own offset each day");
    assert!(settles(&mut w, &quiet, &second).contains(&format!("{HORIZON}1d")));
    assert_eq!(project_row(&w, &quiet).last_horizon_check_at, Some(again));
}

/// A commitment in the ledger alone (no outcome) wakes it alike.
#[test]
fn a_quiet_project_with_only_a_commitment_is_woken_for_a_horizon_check() {
    let mut w = World::new();
    let books = w.project("Books");
    w.ok(
        w.member(),
        Command::ProjectSetCheckInLedger(ProjectSetCheckInLedger {
            project: Some(books.clone()),
            upsert_holds: None,
            remove_holds: None,
            commitments: Some(vec!["Close the month's books by the 5th".into()]),
            pending_asks: None,
            efficiency_marks: None,
        }),
    );
    quiet_at(&mut w, &books, &[10 * MINUTE, 12 * HOUR, 23 * HOUR]);
    let (thread, _) = wakes(&mut w, &books, START + DAY);
    let text = settles(&mut w, &books, &thread);
    assert!(text.contains(HORIZON), "{text}");
    assert!(text.contains("Close the month's books by the 5th"), "{text}");
}

/// A project with nothing open and nothing committed sleeps on.
#[test]
fn an_empty_quiet_project_stays_asleep() {
    let mut w = World::new();
    let done = w.project("Done");
    quiet_at(&mut w, &done, &[10 * MINUTE, DAY, DAY + SPREAD, 2 * DAY, 2 * DAY + SPREAD]);
}

/// Every quiet wake of these projects, in order, ticking each [`STEP`] from
/// a day on. One tick weighs four projects at most (`hub::SWEEP_MOST`), the
/// rest first on the next, so with five one is left out of each tick: a
/// wake due on the last step may open one step past [`SPREAD`].
fn quiet_wakes(w: &mut World, quiet: &[ProjectId]) -> Vec<(ProjectId, Millis)> {
    for project in quiet {
        w.outcome(project, "Someday");
    }
    let mut woke = Vec::new();
    w.now = START + DAY;
    while w.now <= START + DAY + SPREAD + STEP {
        let events = w.tick();
        for beat in checked_in(&events) {
            assert_eq!(beat.detail["opened"], true, "{:?}", beat.detail);
            woke.push((ProjectId::parse(&beat.row.id).unwrap(), w.now));
        }
        w.now += STEP;
    }
    let mut once: Vec<&ProjectId> = woke.iter().map(|(project, _)| project).collect();
    once.sort_unstable();
    let mut all: Vec<&ProjectId> = quiet.iter().collect();
    all.sort_unstable();
    assert_eq!(once, all, "each once: {woke:?}");
    woke
}

/// Quiet projects made on one tick wake once each, never all together:
/// each its own offset within two hours past the day. Not spread, all five
/// would wake on two ticks (four, then the one left out of the first); two
/// may share a 10 s step by chance, but never so many.
#[test]
fn quiet_projects_made_together_wake_apart() {
    let mut w = World::new();
    let quiet: Vec<ProjectId> = ["North", "South", "East", "West", "Center"].iter().map(|name| w.project(name)).collect();
    let mut ticks: Vec<Millis> = quiet_wakes(&mut w, &quiet).into_iter().map(|(_, at)| at).collect();
    ticks.dedup();
    assert!(ticks.len() >= 3, "never all together: {ticks:?}");
}

/// A quiet wake that comes due on a tick with no room left for its project
/// is not lost: it opens on the next. The ids are picked so that the last
/// project's offset (7,195,416 ms) is first due on the very tick that
/// leaves it out.
#[test]
fn a_quiet_wake_due_on_a_tick_that_leaves_it_out_opens_on_the_next() {
    let mut w = World::new();
    let quiet: Vec<ProjectId> = ["8B", "9P", "TK", "XJ", "ZE"]
        .iter()
        .map(|end| {
            let id = ProjectId::parse(&format!("prj_01JD00000000000000000000{end}")).unwrap();
            let create = ProjectCreate {
                id: Some(id.clone()),
                name: format!("Quiet {end}"),
                icon: None,
                description: None,
                metadata: None,
                setup_thread: None,
                rank: None,
                hive: None,
                workhorse: None,
            };
            w.ok(w.member(), Command::ProjectCreate(create));
            w.without_setup(&id);
            id
        })
        .collect();
    let woke = quiet_wakes(&mut w, &quiet);
    assert_eq!(woke.last(), Some(&(quiet[4].clone(), START + DAY + SPREAD + STEP)), "{woke:?}");
}

/// A quiet project's Horizon check whose turn failed is retried on the
/// next beat, its cue kept and never stamped twice, not a day later.
#[test]
fn a_failed_quiet_horizon_check_is_retried_on_the_next_beat() {
    let mut w = World::new();
    let quiet = w.project("Quiet");
    w.outcome(&quiet, "Someday");
    let (failing, woke) = wakes(&mut w, &quiet, START + DAY);
    run(&mut w, &failing);
    end(&mut w, &failing, HowEnded::Failed);
    let pending = project_row(&w, &quiet).periodic_pending.unwrap();
    assert!(pending.failed && pending.horizon_due && pending.horizon_since == Some(START), "{pending:?}");

    w.now = woke + 10 * MINUTE;
    let (retry, text) = beat_opens(&mut w, &quiet);
    assert_ne!(retry, failing);
    assert!(text.contains(&format!("{HORIZON}1d")), "said again: {text}");
    assert_eq!(project_row(&w, &quiet).last_horizon_check_at, Some(woke), "never stamped twice");
    run(&mut w, &retry);
    end(&mut w, &retry, HowEnded::Completed);
    drain(&mut w, &quiet);
    // Done: quiet again for the day.
    quiet_at(&mut w, &quiet, &[10 * MINUTE, 12 * HOUR, 23 * HOUR]);
}

/// A quiet project whose periodic check-in is still waiting to be taken up
/// is not woken again, nor written, however long it waits: that one
/// carries the Horizon check.
#[test]
fn a_waiting_quiet_check_in_keeps_the_project_silent() {
    let mut w = World::new();
    let quiet = w.project("Quiet");
    w.outcome(&quiet, "Someday");
    let (waiting, _) = wakes(&mut w, &quiet, START + DAY);
    quiet_at(&mut w, &quiet, &[10 * MINUTE, 12 * HOUR, DAY + SPREAD, 2 * DAY + SPREAD]);
    assert_eq!(project_row(&w, &quiet).check_in, Some(waiting));
}

/// `project.check_in_state` says a Horizon check is due only when a
/// periodic check-in would open to carry it: never with the schedule off,
/// nor for a quiet project between checks; an active one, or a quiet one
/// whose daily wake has come, it does.
#[test]
fn the_state_says_a_horizon_check_is_due_only_when_one_would_open() {
    let mut w = World::new();
    let (off, _) = busy(&mut w, "No schedule");
    w.ok(w.member(), set_heartbeat(&off, Some(0)));
    let state = |w: &World, project: &ProjectId| w.store.check_in_digest(project, w.now, None, Some(&pill_record::ReadGate::open())).unwrap().0.horizon_check;
    let quiet = w.project("Quiet");
    w.outcome(&quiet, "Someday");
    let (thread, woke) = wakes(&mut w, &quiet, START + DAY);
    settles(&mut w, &quiet, &thread);
    assert_eq!(state(&w, &off), None, "the schedule is off, though a day has passed");

    // A quiet project five hours on: due by the four hours, but no
    // check-in would open for it.
    w.now = woke + 5 * HOUR;
    assert_eq!(state(&w, &quiet), None, "quiet between checks");
    assert_eq!(state(&w, &off), None);
    // Its daily wake come: due.
    w.now = woke + DAY + SPREAD;
    assert_eq!(state(&w, &quiet), Some(DAY + SPREAD));
    // Paused: no check-in opens, so none is said due.
    w.ok(w.member(), Command::ProjectPause(ProjectPause { project: quiet.clone(), reason: "On hold".into(), keep: Keep::default() }));
    assert_eq!(state(&w, &quiet), None, "paused");
}

/// An active project's first check-in seeds the Horizon check (no line);
/// four hours on, the check-in carries one. Its turn failing, the retry
/// says it again from where it counted, unstamped; once completed, the
/// next check-in carries none.
#[test]
fn an_active_project_carries_a_horizon_check_every_four_hours_kept_on_retry() {
    let mut w = World::new();
    let (launch, _) = busy(&mut w, "Spring launch");
    w.pass(10 * MINUTE);
    let seeded = w.now;
    let text = beat_settles(&mut w, &launch);
    assert!(!text.contains(HORIZON), "none on the first: {text}");
    assert_eq!(project_row(&w, &launch).last_horizon_check_at, Some(seeded));
    let state = w.store.check_in_digest(&launch, w.now, None, Some(&pill_record::ReadGate::open())).unwrap().0;
    assert_eq!(state.horizon_check, None);

    w.now = seeded + 4 * HOUR;
    let state = w.store.check_in_digest(&launch, w.now, None, Some(&pill_record::ReadGate::open())).unwrap().0;
    assert_eq!(state.horizon_check, Some(4 * HOUR), "the state says it is due");
    let (failing, text) = beat_opens(&mut w, &launch);
    assert!(text.contains(&format!("{HORIZON}4h00m since last)")), "{text}");
    let stamped = w.now;
    let row = project_row(&w, &launch);
    assert_eq!(row.last_horizon_check_at, Some(stamped));
    let pending = row.periodic_pending.unwrap();
    assert!(pending.horizon_due && pending.horizon_since == Some(seeded), "{pending:?}");
    run(&mut w, &failing);
    end(&mut w, &failing, HowEnded::Failed);
    assert!(project_row(&w, &launch).periodic_pending.unwrap().failed);

    w.pass(10 * MINUTE);
    let (retry, text) = beat_opens(&mut w, &launch);
    assert_ne!(retry, failing);
    assert!(text.contains(&format!("{HORIZON}4h10m since last)")), "said again: {text}");
    assert_eq!(project_row(&w, &launch).last_horizon_check_at, Some(stamped), "never stamped twice");
    run(&mut w, &retry);
    end(&mut w, &retry, HowEnded::Completed);
    drain(&mut w, &launch);

    w.pass(10 * MINUTE);
    let text = beat_settles(&mut w, &launch);
    assert!(!text.contains(HORIZON), "{text}");
}

// ------------------------------------------------------- member discussions

fn send(w: &mut World, thread: &ThreadId, text: &str) {
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: thread.clone(), text: text.into(), mentions: Vec::new(), execution_target: None, draft: None }));
}

/// Discussions a member wrote in (a message, a steer) since the last
/// check-in are named newest first, at most six; the next check-in, with
/// nothing new, says no word of them.
#[test]
fn the_digest_names_discussions_a_member_wrote_in_since_the_last_check_in() {
    let mut w = World::new();
    let (launch, _) = busy(&mut w, "Spring launch");
    let topics: Vec<ThreadId> = (1..=7).map(|n| w.discussion(&launch, &format!("Topic {n}"))).collect();
    w.pass(10 * MINUTE);
    let text = beat_settles(&mut w, &launch);
    assert!(!text.contains(MEMBERS), "none before any member wrote: {text}");

    for topic in &topics[..6] {
        w.pass(SECOND);
        send(&mut w, topic, "What's the plan?");
    }
    // A steer counts as the member's latest word.
    w.pass(SECOND);
    send(&mut w, &topics[6], "Book the venue");
    if thread_row(&w, &topics[6]).state != ThreadState::Running {
        w.hub(wants(&topics[6])).unwrap();
    }
    assert_eq!(thread_row(&w, &topics[6]).state, ThreadState::Running, "the premise: it runs, so a steer reaches it");
    w.pass(SECOND);
    w.ok(w.member(), Command::ThreadSteer(ThreadText { thread: topics[6].clone(), text: "the bigger one".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    assert_eq!(thread_row(&w, &topics[6]).last_member_at, Some(w.now));
    end(&mut w, &topics[6], HowEnded::Completed);
    // Topic 1 again: newest now.
    w.pass(SECOND);
    send(&mut w, &topics[0], "One more thing");
    let one = thread_row(&w, &topics[0]);
    assert_eq!(one.last_member_at, Some(w.now));
    assert!(one.joined_at.is_some_and(|at| at < w.now), "joined once");
    // Each member turn taken up (none left waiting to run).
    drain(&mut w, &launch);

    w.now = START + 20 * MINUTE;
    let text = beat_settles(&mut w, &launch);
    let named = |n: usize| format!("Topic {} `{}`", n, topics[n - 1]);
    let expected = format!("{MEMBERS}{}; {}; {}; {}; {}; {}; +1 more", named(1), named(7), named(6), named(5), named(4), named(3));
    assert!(text.lines().any(|l| l == expected), "{expected}\n{text}");

    w.pass(10 * MINUTE);
    let text = beat_settles(&mut w, &launch);
    assert!(!text.contains(MEMBERS), "nothing new: {text}");
}

/// A member writing in a hidden check-in or in a Wiki review is no member
/// discussion of the digest's: only the discussion is named.
#[test]
fn hidden_check_ins_and_wiki_reviews_are_no_member_discussions() {
    let mut w = World::new();
    let (launch, workhorse) = busy(&mut w, "Spring launch");
    w.pass(10 * MINUTE);
    beat_settles(&mut w, &launch);

    w.pass(MINUTE);
    let review = match w.ok(w.member(), Command::WikiReviewStart(WikiReviewStart { project: Some(launch.clone()), note: None })).output {
        Output::WikiReview { thread, .. } => thread,
        other => panic!("{other:?}"),
    };
    run(&mut w, &review);
    end(&mut w, &review, HowEnded::Completed);
    w.pass(SECOND);
    send(&mut w, &review, "Also check the ports page");
    assert!(thread_row(&w, &review).last_member_at.is_some(), "the premise: a member wrote in it");
    // An event's hidden check-in, the member writing in it.
    w.ok(w.member(), set_at_once(&workhorse, 4));
    let hidden = project_row(&w, &launch).check_in.unwrap();
    assert!(thread_row(&w, &hidden).origin.is_hidden_hub(), "the premise: a hidden check-in");
    w.pass(SECOND);
    send(&mut w, &hidden, "Place the release notes first");
    assert!(thread_row(&w, &hidden).last_member_at.is_some(), "the premise: a member wrote in it");
    let venue = w.discussion(&launch, "Venue");
    w.pass(SECOND);
    send(&mut w, &venue, "Which venue?");
    drain(&mut w, &launch);

    let (state, _) = w.store.check_in_digest(&launch, w.now, None, Some(&pill_record::ReadGate::open())).unwrap();
    assert_eq!(state.member_discussions, [format!("Venue `{venue}`")]);
    assert_eq!(state.member_discussions_count, 1);
    w.now = START + 20 * MINUTE;
    let text = beat_settles(&mut w, &launch);
    assert!(text.lines().any(|l| l == format!("{MEMBERS}Venue `{venue}`")), "{text}");
}

/// A helper of `root`, started by the member, in `project`.
fn helper_of(w: &mut World, root: &ThreadId, project: &ProjectId, title: &str) -> ThreadId {
    let mut create = new_thread(Some(project), title);
    create.parent = Some(ThreadParent { thread: root.clone(), parent_as: ParentAs::Helper });
    made(&w.ok(w.member(), Command::ThreadCreate(create)))
}

fn seal(w: &mut World, project: &ProjectId, name: &str) {
    let vault: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: name.into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: project.clone(), compartment: Some(vault) }));
}

/// Member discussions never cross a sealed wall: one moved behind it, or a
/// sealed project's own, is named only in that project's digest; read for
/// a caller, only the discussions the caller sees are named.
#[test]
fn member_discussions_never_cross_a_sealed_wall() {
    let mut w = World::new();
    let (launch, _) = busy(&mut w, "Spring launch");
    let vault = w.project("Client A");
    seal(&mut w, &vault, "Client A's");
    w.outcome(&vault, "The backlog");
    w.pass(10 * MINUTE);
    beat_settles(&mut w, &launch);

    let brief = w.discussion(&launch, "Client brief");
    let notes = w.discussion(&vault, "Vault notes");
    let venue = w.discussion(&launch, "Venue");
    // The launch's own thread under a sealed root straddles the wall: the
    // launch's work does not see it, though it is the launch's.
    let straddler = helper_of(&mut w, &notes, &launch, "Launch, from Client A");
    assert_eq!(thread_row(&w, &straddler).project.as_ref(), Some(&launch), "the premise: in the launch");
    for thread in [&brief, &notes, &venue, &straddler] {
        w.pass(SECOND);
        send(&mut w, thread, "What's next?");
    }
    drain(&mut w, &launch);
    drain(&mut w, &vault);
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: brief.clone(), project: Some(vault.clone()) }));
    assert_eq!(thread_row(&w, &brief).project.as_ref(), Some(&vault), "the premise: moved behind the wall");

    let (state, text) = w.store.check_in_digest(&launch, w.now, None, Some(&pill_record::ReadGate::open())).unwrap();
    assert_eq!(state.member_discussions, [format!("Venue `{venue}`")], "{text}");
    assert!(thread_row(&w, &straddler).last_member_at.is_some(), "the premise: a member wrote in it");
    for id in [&brief, &notes, &straddler] {
        assert!(!text.contains(id.as_str()) && !serde_json::to_string(&state).unwrap().contains(id.as_str()), "{id}: {text}");
    }
    // Read for a caller that does not see it: not named either.
    let blind = |t: &ThreadId| t != &venue;
    let (state, text) = w.store.check_in_digest(&launch, w.now, Some(&blind), Some(&pill_record::ReadGate::open())).unwrap();
    assert!(state.member_discussions.is_empty() && state.member_discussions_count == 0 && !text.contains(MEMBERS), "{text}");
}

/// A discussion whose member turn is still running is left out (its own
/// Hive turn is on it), named at the first check-in after that turn ends,
/// then not again.
#[test]
fn a_member_turn_under_way_is_named_once_it_ends() {
    let mut w = World::new();
    let (launch, _) = busy(&mut w, "Spring launch");
    w.pass(10 * MINUTE);
    beat_settles(&mut w, &launch);
    let topic = w.discussion(&launch, "Topic");
    w.pass(MINUTE);
    send(&mut w, &topic, "Draft the plan");
    if thread_row(&w, &topic).state != ThreadState::Running {
        w.hub(wants(&topic)).unwrap();
    }
    for message in thread_row(&w, &topic).queued {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: topic.clone(), message: message.id })).unwrap();
    }
    let row = thread_row(&w, &topic);
    assert!(row.state == ThreadState::Running && matches!(row.turn_by, Some(Actor::Member { .. })), "the premise: the member's turn runs: {row:?}");

    w.now = START + 20 * MINUTE;
    let text = beat_settles(&mut w, &launch);
    assert!(!text.contains(MEMBERS), "under way: {text}");
    assert_eq!(thread_row(&w, &topic).state, ThreadState::Running);
    w.now = START + 25 * MINUTE;
    end(&mut w, &topic, HowEnded::Completed);
    assert_eq!(thread_row(&w, &topic).last_member_at, Some(w.now), "the member's turn ending is their latest word");
    // An agent's turn after it takes the thread's turn: the member's still counts.
    let hive = w.hive(&launch);
    w.now = START + 27 * MINUTE;
    w.ok(World::agent(&hive), Command::ThreadSend(ThreadText { thread: topic.clone(), text: "Here is the plan".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    run(&mut w, &topic);
    end(&mut w, &topic, HowEnded::Completed);
    assert!(!matches!(thread_row(&w, &topic).turn_by, Some(Actor::Member { .. })), "the premise: an agent's turn last");

    w.now = START + 30 * MINUTE;
    let text = beat_settles(&mut w, &launch);
    assert!(text.lines().any(|l| l == format!("{MEMBERS}Topic `{topic}`")), "named once it ended: {text}");
    w.now = START + 40 * MINUTE;
    let text = beat_settles(&mut w, &launch);
    assert!(!text.contains(MEMBERS), "not again: {text}");
}

/// A worker's run a member wrote in that settled cleanly with nothing left
/// open opens no check-in in a project with nothing else going on, but one
/// that opens for anything else names it: what the member asked there may
/// be in no item. One that failed, or still holds an item, wakes one too;
/// and so does a discussion with Hive that settled just as cleanly.
#[test]
fn a_worker_settled_cleanly_wakes_no_check_in_but_is_named_in_one() {
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Left {
        Nothing,
        Failed,
        AnItem,
        Discussion,
    }
    for left in [Left::Nothing, Left::Failed, Left::AnItem, Left::Discussion] {
        // Named: a project active at every beat.
        let mut w = World::new();
        let (launch, workhorse) = busy(&mut w, "Spring launch");
        w.pass(10 * MINUTE);
        beat_settles(&mut w, &launch);
        // Woken: one with nothing going on.
        let quiet = w.project("Quiet");
        let quiet_role = w.project_role(&quiet, ProjectRole::Workhorse);
        w.hive(&quiet);
        drain(&mut w, &quiet);
        w.pass(MINUTE);
        let mut threads = Vec::new();
        for (project, role) in [(&launch, &workhorse), (&quiet, &quiet_role)] {
            let thread = if left == Left::Discussion { w.discussion(project, "Port the crate") } else { w.thread_in(project, role, "Port the crate") };
            if left == Left::AnItem {
                let mut file = ItemFile { outcome: None, project: Some(project.clone()), ..held_for(&w.outcome(project, "Ports"), "The port", role) };
                file.claim = Some(NewClaim { thread: Some(thread.clone()), lease: 50 * HOUR });
                w.file(w.member(), file);
            }
            drain(&mut w, project);
            send(&mut w, &thread, "Port it");
            run(&mut w, &thread);
            end(&mut w, &thread, if left == Left::Failed { HowEnded::Failed } else { HowEnded::Completed });
            assert!(thread_row(&w, &thread).last_member_at.is_some(), "the premise: a member wrote in it");
            drain(&mut w, project);
            threads.push(thread);
        }
        w.now = START + 20 * MINUTE;
        let events = w.tick();
        let opened = |project: &ProjectId| checked_in(&events).into_iter().find(|e| e.row.id == project.as_str()).map(|e| serde_json::from_value::<ThreadId>(e.detail["thread"].clone()).unwrap());
        let text = told_text(&thread_row(&w, &opened(&launch).expect("the busy one's beat")));
        assert!(members_said(&text).is_some_and(|said| said.contains(threads[0].as_str())), "{left:?}: {text}");
        assert_eq!(opened(&quiet).is_some(), left != Left::Nothing, "{left:?}: {events:?}");
    }
}

/// The turn a new project opens with, the hub's on its Project setup
/// discussion, is no member's activity: no check-in follows it. One a
/// person has written in is their discussion, and wakes one; so does one
/// whose opening turn failed or was cut short, for Hive to look into.
#[test]
fn a_setup_discussion_no_one_wrote_in_wakes_no_check_in() {
    use HowEnded::{Completed, Failed, Interrupted};
    for (wrote, how, wakes) in [(false, Completed, false), (true, Completed, true), (false, Failed, true), (false, Interrupted, true)] {
        let mut w = World::new();
        let made_project = w.ok(w.member(), Command::ProjectCreate(serde_json::from_value(serde_json::json!({ "name": "Orchard" })).unwrap()));
        let project: ProjectId = made(&made_project);
        let setup = project_row(&w, &project).setup_thread.expect("its setup discussion");
        // After the beat it is counted from.
        w.pass(MINUTE);
        run(&mut w, &setup);
        end(&mut w, &setup, how);
        if wrote {
            send(&mut w, &setup, "Track the harvest");
            run(&mut w, &setup);
            end(&mut w, &setup, HowEnded::Completed);
        }
        drain(&mut w, &project);
        let opened = (1..=3).any(|n| {
            w.now = START + n * 10 * MINUTE;
            !checked_in(&w.tick()).is_empty()
        });
        assert_eq!(opened, wakes, "a member wrote: {wrote}, its opening turn {how:?}");
    }
}

/// The digest's line of member discussions, if it says one.
fn members_said(text: &str) -> Option<&str> {
    text.lines().find(|l| l.starts_with(MEMBERS))
}

/// A discussion a member wrote in whose own turn is over, with a helper of
/// it at work: a lead waiting on the work it handed out.
fn lead_waiting(w: &mut World, project: &ProjectId, title: &str) -> (ThreadId, ThreadId) {
    let lead = w.discussion(project, title);
    let helper = helper_of(w, &lead, project, &format!("{title}'s helper"));
    send(w, &lead, "Ship the four items");
    drain(w, project);
    w.ok(World::agent(&lead), Command::ThreadSend(ThreadText { thread: helper.clone(), text: "Take the first".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    run(w, &helper);
    assert_eq!(thread_row(w, &helper).state, ThreadState::Running, "the premise: its helper runs");
    assert_ne!(thread_row(w, &lead).state, ThreadState::Running, "the premise: its own turn is over");
    (lead, helper)
}

/// The helper finishes and the lead takes its answer in, a turn that is no
/// member's: all the lead waited on is done.
fn lead_settles(w: &mut World, lead: &ThreadId, helper: &ThreadId) {
    end(w, helper, HowEnded::Completed);
    let wrote = thread_row(w, lead).last_member_at;
    // The answer starts it by itself, unless it waits for room.
    if thread_row(w, lead).state != ThreadState::Running {
        w.hub(wants(lead)).unwrap();
    }
    for message in thread_row(w, lead).queued {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: lead.clone(), message: message.id })).unwrap();
    }
    assert_eq!(thread_row(w, lead).state, ThreadState::Running, "the premise: it takes the answer in");
    assert!(!matches!(thread_row(w, lead).turn_by, Some(Actor::Member { .. })), "the premise: no member's turn");
    end(w, lead, HowEnded::Completed);
    assert_eq!(thread_row(w, lead).last_member_at, wrote, "the premise: no word of the member's since");
}

/// A lead whose helpers still run is named, never left out, and marked at
/// work so the check-in leaves it alone; the member's word does not move as
/// they finish, so it is named again at every check-in until one has said
/// it settled, and then no more.
#[test]
fn a_lead_waiting_on_its_helpers_is_marked_at_work_and_named_until_said_settled() {
    let mut w = World::new();
    let (launch, _) = busy(&mut w, "Spring launch");
    w.pass(10 * MINUTE);
    beat_settles(&mut w, &launch);
    w.pass(MINUTE);
    let (lead, helper) = lead_waiting(&mut w, &launch, "Ledger");
    let marked = format!("{MEMBERS}Ledger `{lead}` (at work: helpers running)");
    let settled = format!("{MEMBERS}Ledger `{lead}`");

    // Read between check-ins (`project.check_in_state`): marked there too.
    let (state, _) = w.store.check_in_digest(&launch, w.now, None, Some(&pill_record::ReadGate::open())).unwrap();
    assert_eq!((state.member_discussions, state.member_discussions_count), (vec![format!("Ledger `{lead}` (at work: helpers running)")], 1));
    for n in 2..=3 {
        w.now = START + n * 10 * MINUTE;
        let (id, text) = beat_opens(&mut w, &launch);
        assert_eq!(members_said(&text), Some(marked.as_str()), "check-in {n}: {text}");
        run(&mut w, &id);
        end(&mut w, &id, HowEnded::Completed);
        assert_eq!(project_row(&w, &launch).check_in_at_work, std::slice::from_ref(&lead));
    }

    w.pass(MINUTE);
    lead_settles(&mut w, &lead, &helper);
    drain(&mut w, &launch);
    w.now = START + 40 * MINUTE;
    let text = beat_settles(&mut w, &launch);
    assert_eq!(members_said(&text), Some(settled.as_str()), "still found, no longer marked: {text}");
    assert!(project_row(&w, &launch).check_in_at_work.is_empty());
    w.now = START + 50 * MINUTE;
    let text = beat_settles(&mut w, &launch);
    assert_eq!(members_said(&text), None, "said once: {text}");
}

/// The check-in that named a lead settled failed before Hive took it in:
/// its retry names it again.
#[test]
fn a_retried_check_in_names_again_the_lead_the_failed_one_named_settled() {
    let mut w = World::new();
    let (launch, _) = busy(&mut w, "Spring launch");
    w.pass(10 * MINUTE);
    beat_settles(&mut w, &launch);
    w.pass(MINUTE);
    let (lead, helper) = lead_waiting(&mut w, &launch, "Ledger");
    w.now = START + 20 * MINUTE;
    let (id, _) = beat_opens(&mut w, &launch);
    run(&mut w, &id);
    end(&mut w, &id, HowEnded::Completed);
    lead_settles(&mut w, &lead, &helper);
    drain(&mut w, &launch);

    let settled = format!("{MEMBERS}Ledger `{lead}`");
    w.now = START + 30 * MINUTE;
    let (failing, text) = beat_opens(&mut w, &launch);
    assert_eq!(members_said(&text), Some(settled.as_str()), "{text}");
    run(&mut w, &failing);
    end(&mut w, &failing, HowEnded::Failed);
    w.now = START + 40 * MINUTE;
    let (retry, text) = beat_opens(&mut w, &launch);
    assert_ne!(retry, failing);
    assert_eq!(members_said(&text), Some(settled.as_str()), "said again: {text}");
    run(&mut w, &retry);
    end(&mut w, &retry, HowEnded::Completed);
    drain(&mut w, &launch);
    w.now = START + 50 * MINUTE;
    let text = beat_settles(&mut w, &launch);
    assert_eq!(members_said(&text), None, "taken in: {text}");
}

/// A lead settled in a stretch so busy it falls past the six named is kept
/// until a check-in has room to name it.
#[test]
fn a_settled_lead_past_the_six_named_is_named_at_the_next_check_in() {
    let mut w = World::new();
    let (launch, _) = busy(&mut w, "Spring launch");
    let topics: Vec<ThreadId> = (1..=6).map(|n| w.discussion(&launch, &format!("Topic {n}"))).collect();
    w.pass(10 * MINUTE);
    beat_settles(&mut w, &launch);
    w.pass(MINUTE);
    let (lead, helper) = lead_waiting(&mut w, &launch, "Ledger");
    w.now = START + 20 * MINUTE;
    beat_settles(&mut w, &launch);
    lead_settles(&mut w, &lead, &helper);
    for topic in &topics {
        w.pass(SECOND);
        send(&mut w, topic, "What's the plan?");
    }
    drain(&mut w, &launch);
    w.now = START + 30 * MINUTE;
    let text = beat_settles(&mut w, &launch);
    assert!(members_said(&text).is_some_and(|said| said.ends_with("; +1 more") && !said.contains(lead.as_str())), "{text}");
    assert_eq!(project_row(&w, &launch).check_in_at_work, std::slice::from_ref(&lead), "kept");
    w.now = START + 40 * MINUTE;
    let text = beat_settles(&mut w, &launch);
    assert_eq!(members_said(&text), Some(format!("{MEMBERS}Ledger `{lead}`").as_str()), "{text}");
}

/// Leads still at work never keep a settled one out of the six named: it
/// comes first, however much newer they are, and those not named are kept.
#[test]
fn a_settled_lead_is_named_ahead_of_newer_ones_still_at_work() {
    let mut w = World::new();
    let (launch, _) = busy(&mut w, "Spring launch");
    w.pass(10 * MINUTE);
    beat_settles(&mut w, &launch);
    w.pass(MINUTE);
    let (lead, helper) = lead_waiting(&mut w, &launch, "Ledger");
    w.now = START + 20 * MINUTE;
    beat_settles(&mut w, &launch);
    lead_settles(&mut w, &lead, &helper);
    let mut newer: Vec<(usize, ThreadId)> = Vec::new();
    for n in 1..=6 {
        w.pass(SECOND);
        newer.push((n, lead_waiting(&mut w, &launch, &format!("Lead {n}")).0));
    }
    newer.reverse();
    let marked: Vec<String> = newer.iter().map(|(n, id)| format!("Lead {n} `{id}` (at work: helpers running)")).collect();
    let at_work: Vec<ThreadId> = newer.into_iter().map(|(_, id)| id).collect();
    w.now = START + 30 * MINUTE;
    let text = beat_settles(&mut w, &launch);
    assert_eq!(members_said(&text), Some(format!("{MEMBERS}Ledger `{lead}`; {}; +1 more", marked[..5].join("; ")).as_str()), "{text}");
    assert_eq!(project_row(&w, &launch).check_in_at_work, at_work, "every one at work, the settled one said");
    w.now = START + 40 * MINUTE;
    let text = beat_settles(&mut w, &launch);
    assert_eq!(members_said(&text), Some(format!("{MEMBERS}{}", marked.join("; ")).as_str()), "{text}");
}

/// A digest past its most gives up its longest lines' last entries: a
/// settled lead cut so was never said settled, so the next check-in with
/// room for it names it.
#[test]
fn a_settled_lead_the_full_digest_cuts_is_named_at_the_next_check_in() {
    let mut w = World::new();
    let (launch, workhorse) = busy(&mut w, "Spring launch");
    // Four bytes a character: six such names, ten such items and sixteen
    // such commitments are well past the digest's most.
    let long = |n: usize, chars: usize| format!("{n} {}", "\u{1F4E6}".repeat(chars));
    let outcome = w.outcome(&launch, "The big list");
    let hive = w.hive(&launch);
    for n in 0..10 {
        w.file(World::agent(&hive), held_for(&outcome, &long(n, 66), &workhorse));
    }
    let topics: Vec<ThreadId> = (0..5).map(|n| w.discussion(&launch, &long(n, 66))).collect();
    drain(&mut w, &launch);
    w.pass(10 * MINUTE);
    beat_settles(&mut w, &launch);
    w.pass(MINUTE);
    let (lead, helper) = lead_waiting(&mut w, &launch, &long(9, 60));
    w.now = START + 20 * MINUTE;
    beat_settles(&mut w, &launch);
    assert!(project_row(&w, &launch).check_in_at_work.contains(&lead), "the premise: carried");
    lead_settles(&mut w, &lead, &helper);
    for topic in &topics {
        w.pass(SECOND);
        send(&mut w, topic, "What's the plan?");
    }
    let commit = |w: &mut World, commitments: Vec<String>| {
        w.ok(w.member(), Command::ProjectSetCheckInLedger(ProjectSetCheckInLedger { project: Some(launch.clone()), commitments: Some(commitments), ..Default::default() }));
    };
    commit(&mut w, (10..26).map(|n| long(n, 110)).collect());
    drain(&mut w, &launch);

    w.now = START + 30 * MINUTE;
    let text = beat_settles(&mut w, &launch);
    let said = members_said(&text).expect("their line");
    assert!(!said.contains(lead.as_str()) && said.contains(" more"), "the premise: cut for room: {text}");
    let kept = project_row(&w, &launch).check_in_at_work;
    assert!(kept.contains(&lead), "never said settled: kept: {kept:?}");
    for topic in &topics {
        assert_eq!(kept.contains(topic), !said.contains(topic.as_str()), "{topic}: named or kept: {text}");
    }

    commit(&mut w, Vec::new());
    w.now = START + 40 * MINUTE;
    let text = beat_settles(&mut w, &launch);
    assert!(members_said(&text).is_some_and(|said| said.contains(&format!("`{lead}`")) && !said.contains("at work")), "room for it now: {text}");
    assert!(project_row(&w, &launch).check_in_at_work.is_empty());
}

/// A carried lead a member writes in again is left out while that turn
/// runs, as any is, and kept: cut short, that turn moves no word of the
/// member's, so nothing else would name it.
#[test]
fn a_carried_lead_in_a_members_turn_is_kept_until_it_can_be_named() {
    let mut w = World::new();
    let (launch, _) = busy(&mut w, "Spring launch");
    w.pass(10 * MINUTE);
    beat_settles(&mut w, &launch);
    w.pass(MINUTE);
    let (lead, helper) = lead_waiting(&mut w, &launch, "Ledger");
    w.now = START + 20 * MINUTE;
    beat_settles(&mut w, &launch);
    lead_settles(&mut w, &lead, &helper);
    w.pass(MINUTE);
    send(&mut w, &lead, "And the fifth?");
    if thread_row(&w, &lead).state != ThreadState::Running {
        w.hub(wants(&lead)).unwrap();
    }
    for message in thread_row(&w, &lead).queued {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: lead.clone(), message: message.id })).unwrap();
    }
    let row = thread_row(&w, &lead);
    assert!(row.state == ThreadState::Running && matches!(row.turn_by, Some(Actor::Member { .. })), "the premise: the member's turn runs: {row:?}");

    w.now = START + 30 * MINUTE;
    let text = beat_settles(&mut w, &launch);
    assert_eq!(members_said(&text), None, "under way: {text}");
    assert_eq!(project_row(&w, &launch).check_in_at_work, std::slice::from_ref(&lead), "kept");
    w.pass(MINUTE);
    end(&mut w, &lead, HowEnded::Interrupted);
    drain(&mut w, &launch);
    assert_eq!(thread_row(&w, &lead).last_member_at, row.last_member_at, "the premise: a turn cut short is no later word");
    w.now = START + 40 * MINUTE;
    let text = beat_settles(&mut w, &launch);
    assert_eq!(members_said(&text), Some(format!("{MEMBERS}Ledger `{lead}`").as_str()), "{text}");
    assert!(project_row(&w, &launch).check_in_at_work.is_empty());
}

/// A carried lead moved behind a sealed wall is never named outside it, nor
/// kept by the project it left.
#[test]
fn a_carried_lead_moved_behind_a_sealed_wall_is_named_and_kept_no_more() {
    let mut w = World::new();
    let (launch, _) = busy(&mut w, "Spring launch");
    w.pass(10 * MINUTE);
    beat_settles(&mut w, &launch);
    w.pass(MINUTE);
    let (lead, helper) = lead_waiting(&mut w, &launch, "Ledger");
    w.now = START + 20 * MINUTE;
    beat_settles(&mut w, &launch);
    assert_eq!(project_row(&w, &launch).check_in_at_work, std::slice::from_ref(&lead), "the premise: carried");
    lead_settles(&mut w, &lead, &helper);
    drain(&mut w, &launch);
    let vault = w.project("Client A");
    seal(&mut w, &vault, "Client A's");
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: lead.clone(), project: Some(vault.clone()) }));
    let before = check_ins(&w, &launch).len();
    w.now = START + 30 * MINUTE;
    w.tick();
    let opened = check_ins(&w, &launch);
    assert_eq!(opened.len(), before + 1, "the premise: a check-in opened");
    let text = told_text(opened.last().unwrap());
    assert!(text.contains(DIGEST_HEAD) && !text.contains(lead.as_str()), "{text}");
    assert!(project_row(&w, &launch).check_in_at_work.is_empty(), "nor kept");
}

/// A lead still at work moved out of the project is named there no more.
#[test]
fn a_lead_at_work_moved_to_another_project_is_named_there_no_more() {
    let mut w = World::new();
    let (launch, _) = busy(&mut w, "Spring launch");
    w.pass(10 * MINUTE);
    beat_settles(&mut w, &launch);
    w.pass(MINUTE);
    let (lead, helper) = lead_waiting(&mut w, &launch, "Ledger");
    w.now = START + 20 * MINUTE;
    beat_settles(&mut w, &launch);
    assert_eq!(project_row(&w, &launch).check_in_at_work, std::slice::from_ref(&lead), "the premise: carried");
    lead_settles(&mut w, &lead, &helper);
    drain(&mut w, &launch);
    let other = w.project("Autumn launch");
    let named = |w: &World| w.store.check_in_digest(&launch, w.now, None, Some(&pill_record::ReadGate::open())).unwrap().0.member_discussions;
    assert_eq!(named(&w), [format!("Ledger `{lead}`")]);
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: lead.clone(), project: Some(other.clone()) }));
    assert!(named(&w).is_empty(), "{:?}", named(&w));
}

// ------------------------------------------------------------- byte budgets

/// The standing line stays one bounded line (as long as `pill-hub`'s
/// `prompt.rs` allows it); a digest with no Horizon check, no member
/// discussions and no ask to refresh is not a byte longer for them, as
/// text or as the state's JSON.
#[test]
fn a_check_in_with_nothing_new_to_say_costs_no_more() {
    assert!(!CHECK_IN_LINE.contains('\n') && CHECK_IN_LINE.chars().count() <= 2865, "{}", CHECK_IN_LINE.chars().count());
    assert!(CHECK_IN_LINE.contains("(9) on a Horizon check"), "{CHECK_IN_LINE}");
    let mut w = World::new();
    let (launch, _) = busy(&mut w, "Spring launch");
    w.pass(10 * MINUTE);
    let text = beat_settles(&mut w, &launch);
    assert!(!text.contains(HORIZON) && !text.contains(MEMBERS) && !text.contains(ASKS_TO_REFRESH_LABEL), "{text}");
    w.pass(10 * MINUTE);
    let (digest, text) = w.store.check_in_digest(&launch, w.now, None, Some(&pill_record::ReadGate::open())).unwrap();
    assert!(!text.contains(HORIZON) && !text.contains(MEMBERS) && !text.contains(ASKS_TO_REFRESH_LABEL), "{text}");
    let json = serde_json::to_value(&digest).unwrap();
    for key in ["horizon_check", "member_discussions", "member_discussions_count", "discussions_at_work", "asks_to_refresh", "asks_to_refresh_count"] {
        assert!(json.get(key).is_none(), "{key}: {json}");
    }
}

// ------------------------------------------------------- the board's gate

/// What the periodic check-in tells its Hive of the board is what the Hive
/// seat may read: a channel its role, or every thread, is granted no read
/// of is never named, nor counted among threads marked ready; a grant to
/// one other thread changes nothing for it.
#[test]
fn a_periodic_check_in_says_only_the_board_its_hive_may_read() {
    let mut w = World::new();
    let (launch, workhorse) = busy(&mut w, "Spring launch");
    let hive_role = w.project_role(&launch, ProjectRole::Hive);
    let writer = w.thread_in(&launch, &workhorse, "Writer");
    let post = |w: &mut World, channel: &str, body: &str| {
        let labels = [("status".to_owned(), "ready".to_owned())].into_iter().collect();
        w.ok(World::agent(&writer), Command::BoardPost(BoardPostArgs { channel: Some(channel.into()), body: body.into(), labels, ..BoardPostArgs::default() }));
    };
    post(&mut w, "private/notes", "Kept from the Hive");
    post(&mut w, "ops/rota", "Kept from every thread");
    post(&mut w, "dev/plan", "Next steps");
    let grant = |w: &mut World, principal: GrantPrincipal, pattern: &str| {
        w.ok(w.member(), Command::BoardGrantSet(BoardGrantSet { project: launch.clone(), principal, pattern: pattern.into(), perms: Vec::new(), remove: false }));
    };
    grant(&mut w, GrantPrincipal::Role { role: hive_role }, "private/");
    grant(&mut w, GrantPrincipal::Threads, "ops/");
    // One thread's own grant narrows that thread alone.
    grant(&mut w, GrantPrincipal::Thread { thread: writer.clone() }, "dev/");
    drain(&mut w, &launch);

    w.pass(10 * MINUTE);
    let (_, text) = beat_opens(&mut w, &launch);
    let posts = text.lines().find_map(|l| l.strip_prefix("  Recent board posts: ")).expect("named");
    assert!(posts.starts_with("`dev/plan` 1 post"), "{text}");
    for kept in ["private/", "Kept from", "ops/"] {
        assert!(!text.contains(kept), "{kept}: {text}");
    }
}

/// A project's first check-in names the member discussions of the last
/// day, as its recent board posts do: never none for want of a last one.
#[test]
fn a_first_check_in_names_the_last_days_member_discussions() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let topic = w.discussion(&launch, "Topic");
    w.pass(MINUTE);
    send(&mut w, &topic, "What's the plan?");
    drain(&mut w, &launch);
    assert!(project_row(&w, &launch).last_check_in_at.is_none(), "the premise: never checked in");
    let (state, text) = w.store.check_in_digest(&launch, w.now, None, Some(&pill_record::ReadGate::open())).unwrap();
    assert_eq!(state.member_discussions, [format!("Topic `{topic}`")], "{text}");
    // A day on, nothing new: none.
    w.pass(DAY + MINUTE);
    let (state, _) = w.store.check_in_digest(&launch, w.now, None, Some(&pill_record::ReadGate::open())).unwrap();
    assert!(state.member_discussions.is_empty(), "{:?}", state.member_discussions);
}

// ------------------------------------------------------- asks to refresh

fn raising(thread: &ThreadId, title: &str) -> Command {
    let mut part = PartKind::Approve.example();
    part["id"] = "p1".into();
    Command::AskRaise(AskRaise {
        deliverables: Vec::new(),
        retention_sources: Default::default(),
        kept_media: Vec::new(),
        project: None,
        id: None,
        item: None,
        thread: Some(thread.clone()),
        to: None,
        title: title.into(),
        attachments: Vec::new(),
        blocking: false,
        gate: None,
        gates: Vec::new(),
        parts: vec![serde_json::from_value(part).unwrap()],
        together: false,
        brief: pill_proto::Brief { context: "A thread asks so its work can go on: this ask is a test fixture.".into(), ..Default::default() },
        blocks: Vec::new(),
    })
}

/// An ask to the owner the project's Hive raises now.
fn asks_owner(w: &mut World, project: &ProjectId, title: &str) -> AskId {
    let hive = w.hive(project);
    let ask = made(&w.ok(World::agent(&hive), raising(&hive, title)));
    drain(w, project);
    ask
}

fn answered(w: &mut World, ask: &AskId) {
    let yes = AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.clone(), part: "p1".into(), value: AnswerValue::Yes, through: "the app".into(), note: String::new(), expect_rev: None };
    w.ok(w.member(), Command::AskAnswer(yes));
}

fn withdrawn(w: &mut World, by: &ThreadId, ask: &AskId) {
    w.ok(World::agent(by), Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask: ask.clone(), note: "No longer needed.".into() }));
}

fn retitled(w: &mut World, by: &ThreadId, ask: &AskId, title: &str) {
    let update = AskUpdate { retention_sources: Default::default(), kept_media: Vec::new(), ask: ask.clone(), reason: "The facts changed.".into(), title: Some(title.into()), brief: None, blocks: None, add_parts: Vec::new(), replace_parts: Vec::new(), remove_parts: Vec::new() };
    w.ok(World::agent(by), Command::AskUpdate(update));
}

/// The digest's line of asks to refresh, its label taken off.
fn refresh_said(text: &str) -> Option<&str> {
    text.lines().find_map(|l| l.strip_prefix(&format!("  {ASKS_TO_REFRESH_LABEL}: ")))
}

/// Whether the text names exactly these of `asks` to refresh.
fn names_to_refresh(text: &str, asks: &[&AskId], named: &[&AskId]) {
    let said = refresh_said(text).unwrap_or_default();
    for ask in asks {
        assert_eq!(said.contains(ask.as_str()), named.contains(ask), "{ask}: {text}");
    }
}

/// When the project last named each of its asks to refresh.
fn stamps(w: &World, project: &ProjectId) -> Vec<(AskId, Millis)> {
    project_row(w, project).check_in_ask_refreshed_at.into_iter().collect()
}

/// A quiet project whose one open thing is an ask to the owner sleeps for
/// 12 hours at no cost, is woken once to refresh it, then sleeps 12 more:
/// named again a day on, the ask still open.
#[test]
fn a_quiet_project_is_woken_once_in_twelve_hours_to_refresh_an_open_ask() {
    let mut w = World::new();
    let quiet = w.project("Quiet");
    let ask = asks_owner(&mut w, &quiet, "May we print?");
    quiet_at(&mut w, &quiet, &[10 * MINUTE, 6 * HOUR, ASK_REFRESH_AGE_MS - 11 * SECOND]);
    let (state, text) = w.store.check_in_digest(&quiet, w.now, None, Some(&pill_record::ReadGate::open())).unwrap();
    let json = serde_json::to_value(&state).unwrap();
    assert!(refresh_said(&text).is_none() && json.get("asks_to_refresh").is_none() && json.get("asks_to_refresh_count").is_none(), "0 B: {text}");

    w.now = START + ASK_REFRESH_AGE_MS;
    let (first, text) = beat_opens(&mut w, &quiet);
    assert_eq!(refresh_said(&text), Some(format!("`{ask}` 12h00m old: May we print?").as_str()), "{text}");
    assert_eq!(stamps(&w, &quiet), [(ask.clone(), w.now)]);
    assert_eq!(project_row(&w, &quiet).periodic_pending.unwrap().asks_to_refresh, std::slice::from_ref(&ask));
    // Not again while it waits to be taken up, nor once it completed.
    quiet_at(&mut w, &quiet, &[10 * MINUTE]);
    settles(&mut w, &quiet, &first);
    assert_eq!(project_row(&w, &quiet).periodic_pending, None, "completed");
    w.now = START + ASK_REFRESH_AGE_MS;
    quiet_at(&mut w, &quiet, &[20 * MINUTE, 6 * HOUR, ASK_REFRESH_AGE_MS - 11 * SECOND]);

    w.now = START + 2 * ASK_REFRESH_AGE_MS;
    let (second, text) = beat_opens(&mut w, &quiet);
    names_to_refresh(&text, &[&ask], &[&ask]);
    settles(&mut w, &quiet, &second);
    // Answered: nothing is left to wake it, and its time goes at the next
    // check-in that opens.
    answered(&mut w, &ask);
    drain(&mut w, &quiet);
    w.now = START + 2 * ASK_REFRESH_AGE_MS;
    quiet_at(&mut w, &quiet, &[20 * MINUTE, 12 * HOUR, 23 * HOUR]);
}

/// A periodic check-in still waiting to be taken up holds every wake back,
/// however long the ask waits.
#[test]
fn a_waiting_check_in_is_never_joined_by_another_to_refresh_an_ask() {
    let mut w = World::new();
    let quiet = w.project("Quiet");
    asks_owner(&mut w, &quiet, "May we print?");
    w.now = START + ASK_REFRESH_AGE_MS;
    let (waiting, _) = beat_opens(&mut w, &quiet);
    quiet_at(&mut w, &quiet, &[10 * MINUTE, 12 * HOUR, DAY]);
    assert_eq!(project_row(&w, &quiet).check_in, Some(waiting));
}

/// In an active project, checked in with every ten minutes, an ask is named
/// to refresh once in 12 hours; what is kept of one goes once it no longer
/// waits on the owner.
#[test]
fn an_active_project_is_told_to_refresh_an_ask_once_in_twelve_hours() {
    let mut w = World::new();
    let (launch, _) = busy(&mut w, "Spring launch");
    let print = asks_owner(&mut w, &launch, "May we print?");
    let ship = asks_owner(&mut w, &launch, "May we ship?");
    let both = [&print, &ship];
    w.now = START + ASK_REFRESH_AGE_MS - MINUTE;
    names_to_refresh(&beat_settles(&mut w, &launch), &both, &[]);
    w.pass(10 * MINUTE);
    let named = w.now;
    names_to_refresh(&beat_settles(&mut w, &launch), &both, &both);
    w.pass(10 * MINUTE);
    let text = beat_settles(&mut w, &launch);
    assert!(refresh_said(&text).is_none() && text.contains(print.as_str()), "still open, not named to refresh: {text}");
    assert_eq!(stamps(&w, &launch).iter().map(|(_, at)| *at).collect::<Vec<_>>(), [named, named]);

    let hive = w.hive(&launch);
    withdrawn(&mut w, &hive, &print);
    drain(&mut w, &launch);
    w.pass(10 * MINUTE);
    beat_settles(&mut w, &launch);
    assert_eq!(stamps(&w, &launch), [(ship.clone(), named)], "the withdrawn one's is pruned");

    w.now = named + ASK_REFRESH_AGE_MS;
    names_to_refresh(&beat_settles(&mut w, &launch), &both, &[&ship]);
}

/// A check-in whose turn failed took nothing in: a quiet project is woken
/// on the next beat for the asks it named, less those answered, withdrawn
/// or changed since; with none left it sleeps on.
#[test]
fn a_failed_check_in_names_its_asks_to_refresh_again_on_the_next_beat() {
    let mut w = World::new();
    let quiet = w.project("Quiet");
    let hive = w.hive(&quiet);
    let asks: Vec<AskId> = ["May we print?", "May we ship?", "May we post?", "May we call?"].iter().map(|title| asks_owner(&mut w, &quiet, title)).collect();
    let all: Vec<&AskId> = asks.iter().collect();
    w.now = START + ASK_REFRESH_AGE_MS;
    let woke = w.now;
    let (failing, text) = beat_opens(&mut w, &quiet);
    names_to_refresh(&text, &all, &all);
    run(&mut w, &failing);
    end(&mut w, &failing, HowEnded::Failed);
    let pending = project_row(&w, &quiet).periodic_pending.unwrap();
    assert!(pending.failed && pending.asks_to_refresh.len() == 4, "{pending:?}");
    assert_eq!(project_row(&w, &quiet).check_in_ask_refresh_at, Some(woke), "the premise: only its failure lets it wake again");
    // The state read says so too, and writes nothing.
    let before = project_row(&w, &quiet);
    let (state, _) = w.store.check_in_digest(&quiet, w.now, None, Some(&pill_record::ReadGate::open())).unwrap();
    assert_eq!(state.asks_to_refresh_count, 4);
    assert_eq!(project_row(&w, &quiet), before);

    w.pass(MINUTE);
    answered(&mut w, &asks[0]);
    withdrawn(&mut w, &hive, &asks[1]);
    retitled(&mut w, &hive, &asks[2], "May we post it on Monday?");
    drain(&mut w, &quiet);
    w.now = woke + 10 * MINUTE;
    let (retry, text) = beat_opens(&mut w, &quiet);
    assert_ne!(retry, failing);
    names_to_refresh(&text, &all, &[&asks[3]]);
    assert_eq!(stamps(&w, &quiet), [(asks[3].clone(), w.now)], "only what was named again");

    // It fails too, and what it named is dealt with meanwhile.
    run(&mut w, &retry);
    end(&mut w, &retry, HowEnded::Failed);
    withdrawn(&mut w, &hive, &asks[3]);
    drain(&mut w, &quiet);
    // The one changed is due 12 hours after that change, not before.
    w.now = woke;
    quiet_at(&mut w, &quiet, &[20 * MINUTE, 6 * HOUR, ASK_REFRESH_AGE_MS]);
    w.now = woke + MINUTE + ASK_REFRESH_AGE_MS;
    let (_, text) = beat_opens(&mut w, &quiet);
    names_to_refresh(&text, &all, &[&asks[2]]);
}

/// Asks raised hours apart wake a quiet project once in 12 hours, not once
/// each: one due since the last wake waits for the next, which names all.
#[test]
fn asks_raised_apart_wake_a_quiet_project_once_in_twelve_hours() {
    let mut w = World::new();
    let quiet = w.project("Quiet");
    let mut asks = Vec::new();
    for title in ["May we print?", "May we ship?", "May we post?"] {
        asks.push(asks_owner(&mut w, &quiet, title));
        w.pass(HOUR);
    }
    let all: Vec<&AskId> = asks.iter().collect();
    let woke = START + ASK_REFRESH_AGE_MS;
    w.now = woke;
    let (first, text) = beat_opens(&mut w, &quiet);
    names_to_refresh(&text, &all, &[&asks[0]]);
    assert_eq!(project_row(&w, &quiet).check_in_ask_refresh_at, Some(woke));
    settles(&mut w, &quiet, &first);
    // The others come due at 13 and 14 hours: said as due, and no wake.
    quiet_at(&mut w, &quiet, &[HOUR, 2 * HOUR]);
    let (state, _) = w.store.check_in_digest(&quiet, w.now, None, Some(&pill_record::ReadGate::open())).unwrap();
    assert_eq!(state.asks_to_refresh.iter().map(|a| &a.ask).collect::<Vec<_>>(), [&asks[1], &asks[2]]);
    w.now = woke;
    quiet_at(&mut w, &quiet, &[6 * HOUR, ASK_REFRESH_AGE_MS - 11 * SECOND]);
    w.now = woke + ASK_REFRESH_AGE_MS;
    let (second, text) = beat_opens(&mut w, &quiet);
    names_to_refresh(&text, &all, &all);
    settles(&mut w, &quiet, &second);
    w.now = woke + ASK_REFRESH_AGE_MS;
    quiet_at(&mut w, &quiet, &[HOUR, 2 * HOUR, ASK_REFRESH_AGE_MS - 11 * SECOND]);
}

/// More due than a check-in names: a quiet project is woken on the next
/// beat for the rest, then sleeps its 12 hours.
#[test]
fn a_quiet_project_is_woken_again_at_once_only_for_asks_left_unnamed() {
    let mut w = World::new();
    let quiet = w.project("Quiet");
    let asks: Vec<AskId> = (0..12).map(|n| asks_owner(&mut w, &quiet, &format!("May we print {n}?"))).collect();
    let all: Vec<&AskId> = asks.iter().collect();
    w.now = START + ASK_REFRESH_AGE_MS;
    let (first, text) = beat_opens(&mut w, &quiet);
    assert!(refresh_said(&text).is_some_and(|said| said.ends_with("; +2 more")), "{text}");
    let row = project_row(&w, &quiet);
    assert_eq!((row.check_in_ask_refreshed_at.len(), row.check_in_ask_refresh_at), (10, None));
    let left: Vec<&AskId> = all.iter().copied().filter(|ask| !row.check_in_ask_refreshed_at.contains_key(*ask)).collect();
    settles(&mut w, &quiet, &first);
    w.pass(10 * MINUTE);
    let (second, text) = beat_opens(&mut w, &quiet);
    names_to_refresh(&text, &all, &left);
    let woke = w.now;
    assert_eq!(project_row(&w, &quiet).check_in_ask_refresh_at, Some(woke));
    settles(&mut w, &quiet, &second);
    w.now = woke;
    quiet_at(&mut w, &quiet, &[10 * MINUTE, 6 * HOUR, ASK_REFRESH_AGE_MS - 11 * SECOND]);
    w.now = woke + ASK_REFRESH_AGE_MS;
    beat_opens(&mut w, &quiet);
}

/// Ten are named at most, and fewer where the digest has no room: only what
/// it says counts as named, so the next check-in names the rest, each once.
#[test]
fn an_ask_the_digest_had_no_room_for_stays_due_until_it_is_named() {
    let mut w = World::new();
    let (launch, _) = busy(&mut w, "Spring launch");
    // Four bytes a character: ten such asks said twice are past the
    // digest's most.
    let asks: Vec<AskId> = (0..12).map(|n| asks_owner(&mut w, &launch, &format!("{n} {}", "\u{1F4E6}".repeat(66)))).collect();
    w.now = START + ASK_REFRESH_AGE_MS;
    let mut named: Vec<AskId> = Vec::new();
    let mut first = 0;
    for beat in 0..12 {
        let at = w.now;
        let text = beat_settles(&mut w, &launch);
        let Some(said) = refresh_said(&text) else { break };
        let now: Vec<AskId> = asks.iter().filter(|ask| said.contains(ask.as_str())).cloned().collect();
        assert!(!now.is_empty(), "one is always named: {text}");
        assert!(now.iter().all(|ask| !named.contains(ask)), "each once: {text}");
        let left = asks.len() - named.len() - now.len();
        assert_eq!(said.ends_with(&format!("; +{left} more")), left > 0, "{text}");
        for ask in &asks {
            assert_eq!(project_row(&w, &launch).check_in_ask_refreshed_at.get(ask) == Some(&at), now.contains(ask), "stamped only as named: {ask}");
        }
        if beat == 0 {
            first = now.len();
        }
        named.extend(now);
        w.pass(10 * MINUTE);
    }
    assert!((1..10).contains(&first), "the premise: cut for room, below the ten: {first}");
    assert_eq!(named.len(), asks.len(), "all named in the end");
}
