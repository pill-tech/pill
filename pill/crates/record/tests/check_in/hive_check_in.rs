//! Hive check-in: the hub wakes a project's Hive on a schedule while the
//! project has open work (every ten minutes unless set; `0`, never), and
//! at once when work becomes placeable: an item filed or let go of with
//! nobody on it, an unclaimed item made ready, room opening in a role that
//! has ready items. Each wake is a fresh, hidden check-in thread, archived
//! once its turn ends cleanly; only a check-in under way holds another
//! back, never a discussion with Hive. A project with no open work costs
//! nothing.
//!
//! Run with `cargo test -p pill-record --test check_in hive_check_in::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::{CHECK_IN, CHECK_IN_IDLE_GRACE, CHECK_IN_LINE, DIGEST_HEAD, EVENT_COALESCE_MS, DISPATCH_LINE, JOB_ENDED_MSG, REACT_LINE, TOLD};

fn project_row(w: &World, id: &ProjectId) -> Project {
    w.store.find::<Project>(id.as_str()).unwrap().unwrap()
}

fn thread_row(w: &World, id: &ThreadId) -> Thread {
    w.store.find::<Thread>(id.as_str()).unwrap().unwrap()
}

fn checked_in(events: &[Event]) -> Vec<&Event> {
    events_of(events, EventKind::ProjectHiveCheckedIn)
}

fn is_check_in(t: &Thread) -> bool {
    matches!(&t.origin, ThreadOrigin::Hub { why, .. } if why == CHECK_IN)
}

/// Every check-in the hub opened in a project, oldest first.
fn check_ins(w: &World, project: &ProjectId) -> Vec<Thread> {
    let mut all: Vec<Thread> = w
        .store
        .all::<Thread>()
        .unwrap()
        .into_iter()
        .filter(|t| t.project.as_ref() == Some(project) && is_check_in(t))
        .collect();
    all.sort_by_key(|t| t.created_rev);
    all
}

/// The newest check-in of a project that is not archived.
fn check_in_thread(w: &World, project: &ProjectId) -> Option<Thread> {
    check_ins(w, project).into_iter().rev().find(|t| t.state != ThreadState::Archived)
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

/// The lines told, without the summary of what is ready or a scheduled
/// check-in's digest (or, for a task's or an outcome's worker, where its
/// scope stands) and the standing line a woken check-in ends with.
fn whys(thread: &Thread) -> Vec<String> {
    told_lines(thread)
        .into_iter()
        .filter(|l| !l.starts_with("Ready, unclaimed, with room:") && !l.starts_with(DIGEST_HEAD) && !l.starts_with("Task: ") && !l.starts_with("Outcome: ") && l != DISPATCH_LINE)
        .collect()
}

/// A scheduled check-in's told lines: its digest first, then (returned)
/// the rest.
fn after_digest(thread: &Thread) -> Vec<String> {
    let lines = told_lines(thread);
    assert!(lines.first().is_some_and(|l| l.starts_with(DIGEST_HEAD)), "the digest first: {lines:?}");
    lines[1..].to_vec()
}

/// What every live check-in of a project waits to be told (HM-2: one per
/// task, outcome or the project), in the order they were opened.
fn every_why(w: &World, project: &ProjectId) -> Vec<String> {
    check_ins(w, project).iter().filter(|t| t.state != ThreadState::Archived).flat_map(whys).collect()
}

/// Every message waiting in the project's threads taken, as a turn would.
fn drain(w: &mut World, project: &ProjectId) {
    let threads: Vec<Thread> = w
        .store
        .all::<Thread>()
        .unwrap()
        .into_iter()
        .filter(|t| t.project.as_ref() == Some(project))
        .collect();
    for thread in threads {
        for message in &thread.queued {
            w.ok(
                w.member(),
                Command::ThreadQueuedCancel(QueuedOne {
                    thread: thread.id.clone(),
                    message: message.id.clone(),
                }),
            );
        }
    }
}

fn held_for(outcome: &OutcomeId, title: &str, role: &RoleId) -> ItemFile {
    let mut file = item_under(outcome, title);
    file.holder = Some(Holder::Agent {
        role: Some(role.clone()),
    });
    // Hive places it: these tests are of Hive's dispatch, which hub-direct
    // dispatch (HM-3, `tests/hive/auto_dispatch.rs`) leaves to opted-out items.
    file.auto_dispatch = Some(false);
    file
}

fn set_check_in(project: &ProjectId, minutes: Option<u32>) -> Command {
    Command::ProjectSetHiveHeartbeat(ProjectSetHiveHeartbeat {
        project: project.clone(),
        minutes,
        skip_when_inactive: None,
    })
}

fn set_at_once(role: &RoleId, at_once: Option<u32>) -> Command {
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
        at_once,
        compact: None,
        text: None,
        stuck_if_silent: None,
        clear: if at_once.is_none() {
            vec![RoleField::AtOnce]
        } else {
            Vec::new()
        },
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

fn wants(thread: &ThreadId) -> Command {
    Command::HubTurnWanted(TurnWanted {
        thread: thread.clone(),
        person_waiting: false,
        move_up_only_if_queued: false,
    })
}

/// A thread's turn runs: what waits in it is handed over, as the hub hands
/// it to the node.
fn run(w: &mut World, thread: &ThreadId) {
    let started = w.hub(wants(thread)).unwrap();
    assert_eq!(started.output, Output::Started, "{:?}", started.output);
    for message in thread_row(w, thread).queued {
        w.hub(Command::HubQueuedSent(QueuedOne {
            thread: thread.clone(),
            message: message.id,
        }))
        .unwrap();
    }
}

/// Ends the turn a thread runs.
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

/// What Hive was told in check-ins opened by this change.
fn opened(events: &[Event]) -> Vec<&Event> {
    events_of(events, EventKind::HiveTold)
        .into_iter()
        .filter(|e| e.detail["check_in"] == true)
        .collect()
}

/// Files an item, with the events filing it brought.
fn filed(w: &mut World, actor: Actor, file: ItemFile) -> (ItemId, Vec<Event>) {
    let applied = w.ok(actor, Command::ItemFile(file));
    match applied.output {
        Output::Filed { item, .. } => (item, applied.events),
        other => panic!("filing gave {other:?}"),
    }
}

/// The member files an item, with the events filing it brought.
fn member_files(w: &mut World, file: ItemFile) -> (ItemId, Vec<Event>) {
    let member = w.member();
    filed(w, member, file)
}

/// A project with an outcome and one item held for its workhorse, filed by
/// its Hive (so nothing is woken for it), nothing waiting to be told.
fn busy(w: &mut World, name: &str) -> (ProjectId, OutcomeId, RoleId) {
    let project = w.project(name);
    let outcome = w.outcome(&project, "The press kit");
    let workhorse = w.project_role(&project, ProjectRole::Workhorse);
    let hive = w.hive(&project);
    w.file(World::agent(&hive), held_for(&outcome, "Draft the release notes", &workhorse));
    drain(w, &project);
    (project, outcome, workhorse)
}

/// Every ten minutes by default: not at nine, at ten, once, in a fresh
/// hidden check-in that says Hive's part. Told and not yet woken, or
/// running, the next one is coalesced: counted, nothing opened. Its turn
/// ends cleanly with nothing left: it is archived, and the next check-in is
/// a new thread, never the old one again.
#[test]
fn a_project_with_open_work_is_checked_in_with_every_ten_minutes() {
    let mut w = World::new();
    let (launch, _, _) = busy(&mut w, "Spring launch");
    assert_eq!(project_row(&w, &launch).settings.hive_heartbeat_mins, None);
    assert_eq!(hive_heartbeat_ms(&project_row(&w, &launch)), Some(10 * MINUTE));
    let made_at = project_row(&w, &launch).hive_beat_at;
    assert_eq!(made_at, Some(START), "counted from when it was made");

    w.pass(9 * MINUTE);
    assert!(checked_in(&w.tick()).is_empty(), "not before ten minutes");
    assert!(check_in_thread(&w, &launch).is_none());

    w.pass(MINUTE);
    let events = w.tick();
    let beat = checked_in(&events);
    assert_eq!(beat.len(), 1, "{events:?}");
    let thread = check_in_thread(&w, &launch).expect("a check-in is opened");
    assert_eq!(thread.title, CHECK_IN);
    assert!(thread.origin.is_hidden_hub(), "{:?}", thread.origin);
    assert_eq!(beat[0].detail["thread"], thread.id.to_string());
    assert_eq!(beat[0].detail["opened"], true);
    assert!(beat[0].detail["coalesced"].is_null());
    assert_eq!(thread.role, Some(w.project_role(&launch, ProjectRole::Hive)), "it is Hive");
    assert_eq!(thread.queued.len(), 1);
    let first = thread.queued[0].clone();
    assert!(first.id.starts_with(TOLD) && matches!(first.by, Actor::Hub), "{first:?}");
    assert_eq!(whys(&thread), [CHECK_IN_LINE]);
    assert_eq!(project_row(&w, &launch).hive_beat_at, Some(w.now));
    assert!(checked_in(&w.tick()).is_empty(), "once a check-in's time");

    // Ten minutes on, still not woken: coalesced, nothing more opened.
    w.pass(10 * MINUTE);
    let events = w.tick();
    let beat = checked_in(&events);
    assert_eq!(beat.len(), 1);
    assert_eq!(beat[0].detail["coalesced"], "told");
    assert!(events_of(&events, EventKind::ThreadCreated).is_empty());
    assert_eq!(whys(&thread_row(&w, &thread.id)), [CHECK_IN_LINE], "never said twice");
    assert!(events_of(&events, EventKind::ThreadMessageQueued).is_empty());

    // Its turn runs: the next check-in finds it under way.
    run(&mut w, &thread.id);
    w.pass(10 * MINUTE);
    let events = w.tick();
    assert_eq!(checked_in(&events)[0].detail["coalesced"], "running");
    assert!(events_of(&events, EventKind::ThreadCreated).is_empty());

    // The turn ends cleanly with nothing left: the check-in is archived by
    // the hub, and its end wakes no other check-in.
    let ended = end(&mut w, &thread.id, HowEnded::Completed);
    let archived = events_of(&ended.events, EventKind::ThreadArchived);
    assert_eq!(archived.len(), 1, "{:?}", ended.events);
    assert_eq!(archived[0].detail["reason"], "hidden check-in completed");
    assert_eq!(archived[0].detail["by"], serde_json::json!({ "kind": "hub" }));
    assert_eq!(thread_row(&w, &thread.id).state, ThreadState::Archived);
    assert!(events_of(&ended.events, EventKind::ThreadCreated).is_empty(), "no self-wake");

    // The next one is a fresh thread.
    w.pass(10 * MINUTE);
    let events = w.tick();
    let beat = checked_in(&events);
    assert_eq!(beat[0].detail["opened"], true);
    let again = check_in_thread(&w, &launch).unwrap();
    assert_ne!(again.id, thread.id, "a new check-in every time");
    assert_eq!(beat[0].detail["thread"], again.id.to_string());
    assert_eq!(whys(&again), [CHECK_IN_LINE]);
    assert_ne!(again.queued[0].id, first.id);
    assert_eq!(check_ins(&w, &launch).len(), 2);
}

/// A check-in that failed, or that still has something in it, is left as it
/// is: only a clean, idle end archives it.
#[test]
fn only_a_clean_idle_check_in_is_archived() {
    let mut w = World::new();
    let (launch, outcome, _) = busy(&mut w, "Spring launch");
    w.pass(10 * MINUTE);
    w.tick();
    let failed = check_in_thread(&w, &launch).unwrap().id;
    run(&mut w, &failed);
    let ended = end(&mut w, &failed, HowEnded::Failed);
    assert!(events_of(&ended.events, EventKind::ThreadArchived).is_empty());
    assert_eq!(thread_row(&w, &failed).state, ThreadState::Warm);

    // One that claimed an item and ends holding it stays.
    w.pass(10 * MINUTE);
    w.tick();
    let holding = check_in_thread(&w, &launch).unwrap().id;
    assert_ne!(holding, failed);
    run(&mut w, &holding);
    let (item, _) = w.file(World::agent(&holding), item_under(&outcome, "Shoot the photos"));
    w.claim(&holding, &item, HOUR).unwrap();
    let ended = end(&mut w, &holding, HowEnded::Completed);
    assert!(events_of(&ended.events, EventKind::ThreadArchived).is_empty());
    assert_eq!(thread_row(&w, &holding).state, ThreadState::Warm);

    // One sent a message while it ran runs again before it goes.
    w.pass(10 * MINUTE);
    w.tick();
    let told = check_in_thread(&w, &launch).unwrap().id;
    assert_ne!(told, holding);
    run(&mut w, &told);
    w.ok(
        w.member(),
        Command::ThreadSend(ThreadText { thread: told.clone(), text: "And the flyers?".into(), mentions: Vec::new(), execution_target: None, draft: None }),
    );
    let ended = end(&mut w, &told, HowEnded::Completed);
    assert!(events_of(&ended.events, EventKind::ThreadArchived).is_empty());
    run(&mut w, &told);
    let ended = end(&mut w, &told, HowEnded::Completed);
    assert_eq!(events_of(&ended.events, EventKind::ThreadArchived).len(), 1, "idle at last");
}

/// The workspace's sandbox for heavy jobs.
fn heavy_provider(w: &mut World) {
    w.ok(w.member(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true, capabilities: None }));
}

/// A check-in starts a job of its own in a sandbox, as an agent does.
fn starts_job(w: &mut World, thread: &ThreadId, notify_on_end: Option<bool>) -> JobId {
    starts_job_on(w, thread, thread, notify_on_end)
}

/// A check-in starts a job on another thread of its project (or its own).
fn starts_job_on(w: &mut World, by: &ThreadId, on: &ThreadId, notify_on_end: Option<bool>) -> JobId {
    let start = Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: on.clone(), command: "cargo test --locked".into(), place: None, sandbox: Some(JobSandbox::default()), notify_on_end, node: None, folder: None, if_allowed: false });
    made(&w.ok(World::agent(by), start))
}

fn job_is(w: &mut World, job: &JobId, state: JobState) {
    let exit_code = (state == JobState::Done).then_some(0);
    w.hub(Command::HubJobState(JobStateSet { job: job.clone(), state, exit_code, reason: None, placement: None, output_bytes: 0, output_tail: None, sandbox_id: None, sandbox_destroyed: false })).unwrap();
}

/// A check-in that started a job just before its turn ended cleanly is
/// not archived while the job is queued or running: archived, the hub
/// would stop the job before its sandbox is made (nobody waits for it),
/// or its end would wake nobody. Its end comes back to it as a turn of its
/// own, and that turn's clean end archives it. One whose end wakes nothing
/// is held as long, and left to the sweep once it ended.
#[test]
fn a_check_in_with_a_job_of_its_own_open_is_archived_only_once_the_job_ends() {
    let mut w = World::new();
    heavy_provider(&mut w);
    let (launch, _, _) = busy(&mut w, "Spring launch");
    w.pass(10 * MINUTE);
    w.tick();
    let check_in = check_in_thread(&w, &launch).unwrap().id;
    run(&mut w, &check_in);
    let job = starts_job(&mut w, &check_in, None);
    let row = w.store.find::<Job>(job.as_str()).unwrap().unwrap();
    assert_eq!((row.state, row.notify_thread.as_ref()), (JobState::Queued, Some(&check_in)), "its end wakes it");
    let ended = end(&mut w, &check_in, HowEnded::Completed);
    assert!(events_of(&ended.events, EventKind::ThreadArchived).is_empty(), "held while its job is queued");
    assert_eq!(thread_row(&w, &check_in).state, ThreadState::Warm);
    job_is(&mut w, &job, JobState::Running);

    // Its end comes back to it: a turn of its own, whose clean end
    // archives it, nothing left open.
    job_is(&mut w, &job, JobState::Done);
    let told = thread_row(&w, &check_in);
    assert_eq!(told.state, ThreadState::Warm);
    assert!(told.queued.iter().any(|m| m.id.starts_with(JOB_ENDED_MSG)), "{:?}", told.queued);
    run(&mut w, &check_in);
    let ended = end(&mut w, &check_in, HowEnded::Completed);
    let archived = events_of(&ended.events, EventKind::ThreadArchived);
    assert_eq!(archived.len(), 1, "{:?}", ended.events);
    assert_eq!(archived[0].detail["reason"], "hidden check-in completed");

    // A job whose end wakes nothing holds it as long, here running as its
    // turn ends; ended, nothing comes back to it, and the sweep archives it
    // once idle past its grace.
    w.pass(10 * MINUTE);
    w.tick();
    let quiet = check_in_thread(&w, &launch).unwrap().id;
    assert_ne!(quiet, check_in);
    run(&mut w, &quiet);
    let job = starts_job(&mut w, &quiet, Some(false));
    job_is(&mut w, &job, JobState::Running);
    let ended = end(&mut w, &quiet, HowEnded::Completed);
    assert!(events_of(&ended.events, EventKind::ThreadArchived).is_empty(), "held while its job runs");
    assert_eq!(thread_row(&w, &quiet).state, ThreadState::Warm);
    job_is(&mut w, &job, JobState::Stopped);
    let left = thread_row(&w, &quiet);
    assert_eq!(left.state, ThreadState::Warm);
    assert!(left.queued.is_empty(), "told nothing: {:?}", left.queued);
    // No more scheduled check-ins: only the sweep acts from here.
    w.ok(w.member(), set_check_in(&launch, Some(0)));
    w.pass(CHECK_IN_IDLE_GRACE);
    let events = w.tick();
    let archived = events_of(&events, EventKind::ThreadArchived);
    let swept = archived.iter().find(|e| e.row.id == quiet.as_str()).unwrap_or_else(|| panic!("swept once idle past its grace: {events:?}"));
    let why = swept.detail["reason"].as_str().unwrap_or_default();
    assert!(why.starts_with("idle hidden check-in archived: its last turn completed"), "{why}");
    assert_eq!(thread_row(&w, &quiet).state, ThreadState::Archived);
}

/// A check-in that started a job on another thread of its project (one it
/// did not start, so that thread's own work never holds it) is held just as
/// long when the job's end wakes it, queued or running as its turn ends:
/// archived, that end would wake nobody. The end comes back to it as a turn
/// of its own, whose clean end archives it. One whose end wakes nobody is
/// the other thread's alone: the check-in is archived at once.
#[test]
fn a_check_in_with_a_job_on_another_thread_is_held_only_while_its_end_wakes_it() {
    let mut w = World::new();
    heavy_provider(&mut w);
    let (launch, _, _) = busy(&mut w, "Spring launch");
    let other = w.discussion(&launch, "The press kit's build");
    for at_turn_end in [JobState::Queued, JobState::Running] {
        w.pass(10 * MINUTE);
        w.tick();
        let check_in = check_in_thread(&w, &launch).unwrap().id;
        run(&mut w, &check_in);
        let job = starts_job_on(&mut w, &check_in, &other, None);
        if at_turn_end == JobState::Running {
            job_is(&mut w, &job, JobState::Running);
        }
        let row = w.store.find::<Job>(job.as_str()).unwrap().unwrap();
        assert_eq!((row.state, &row.thread, row.notify_thread.as_ref()), (at_turn_end, &other, Some(&check_in)), "the other thread's, its end wakes the check-in");
        let ended = end(&mut w, &check_in, HowEnded::Completed);
        assert!(events_of(&ended.events, EventKind::ThreadArchived).is_empty(), "held while the job is {at_turn_end:?}: {:?}", ended.events);
        assert_eq!(thread_row(&w, &check_in).state, ThreadState::Warm);

        job_is(&mut w, &job, JobState::Done);
        let told = thread_row(&w, &check_in);
        assert_eq!(told.state, ThreadState::Warm);
        assert!(told.queued.iter().any(|m| m.id.starts_with(JOB_ENDED_MSG)), "{at_turn_end:?}: {:?}", told.queued);
        assert!(!thread_row(&w, &other).queued.iter().any(|m| m.id.starts_with(JOB_ENDED_MSG)), "the other thread is told nothing");
        run(&mut w, &check_in);
        let ended = end(&mut w, &check_in, HowEnded::Completed);
        let archived = events_of(&ended.events, EventKind::ThreadArchived);
        assert_eq!(archived.len(), 1, "{at_turn_end:?}: {:?}", ended.events);
        assert_eq!(archived[0].row.id, check_in.as_str());
        assert_eq!(archived[0].detail["reason"], "hidden check-in completed");
    }

    w.pass(10 * MINUTE);
    w.tick();
    let quiet = check_in_thread(&w, &launch).unwrap().id;
    run(&mut w, &quiet);
    let job = starts_job_on(&mut w, &quiet, &other, Some(false));
    let row = w.store.find::<Job>(job.as_str()).unwrap().unwrap();
    assert_eq!((row.state, &row.thread, row.notify_thread.as_ref()), (JobState::Queued, &other, None), "its end wakes nobody");
    let ended = end(&mut w, &quiet, HowEnded::Completed);
    let archived = events_of(&ended.events, EventKind::ThreadArchived);
    assert_eq!(archived.len(), 1, "not held: {:?}", ended.events);
    assert_eq!(archived[0].row.id, quiet.as_str());
    assert_eq!(archived[0].detail["reason"], "hidden check-in completed");
    assert_eq!(w.store.find::<Job>(job.as_str()).unwrap().unwrap().state, JobState::Queued, "the job goes on, the other thread's");
}

/// No open work Hive can act on, no check-in: nothing is opened, queued or
/// written, however long it waits. Work the member holds, work someone
/// outside or a system holds, and work that waits (here on a hold) are not
/// Hive's to act on. Work that comes is checked in on at once, the count
/// having gone on.
#[test]
fn a_project_with_no_open_work_costs_nothing() {
    let mut w = World::new();
    let quiet = w.project("Quiet");
    let outcome = w.outcome(&quiet, "Someday");
    let workhorse = w.project_role(&quiet, ProjectRole::Workhorse);
    // The member's own to do.
    let mut theirs = item_under(&outcome, "Call the venue");
    theirs.holder = Some(Holder::Member {
        member: w.owner.clone(),
    });
    w.file(w.member(), theirs);
    // Someone outside's, and a system's.
    let mut outside = item_under(&outcome, "The caterer's quote");
    outside.holder = Some(Holder::Outside { who: "The caterer".into() });
    w.file(w.member(), outside);
    let mut system = item_under(&outcome, "The nightly backup");
    system.holder = Some(Holder::System { name: "backup".into() });
    w.file(w.member(), system);
    // Held for an agent, but waiting on a hold (filed by Hive, which
    // places what it files itself).
    let hive = w.hive(&quiet);
    let (waiting, _) = w.file(World::agent(&hive), held_for(&outcome, "Print the menus", &workhorse));
    w.ok(
        w.member(),
        Command::HoldSet(HoldSet {
            retention_sources: Default::default(),
            id: None,
            reason: "Until the menu is agreed".into(),
            releases: Releases::Go { member: None },
            items: vec![waiting],
        }),
    );
    drain(&mut w, &quiet);
    let before = project_row(&w, &quiet);
    for _ in 0..6 {
        w.pass(10 * MINUTE);
        let events = w.tick();
        assert!(checked_in(&events).is_empty(), "{events:?}");
        assert!(events_of(&events, EventKind::ThreadCreated).is_empty());
    }
    assert!(check_in_thread(&w, &quiet).is_none());
    assert_eq!(project_row(&w, &quiet).rev, before.rev, "nothing written for it");

    // Work comes: Hive is woken at once to place it, in the task's worker;
    // the project's check-in, due, is its own (HM-2).
    let (venue, _) = w.file(w.member(), held_for(&outcome, "Book the venue", &workhorse));
    let thread = check_in_thread(&w, &quiet).expect("woken at once");
    assert_eq!(whys(&thread), [format!("Filed, and nobody has it: Book the venue (`{venue}`)")]);
    let events = w.tick();
    assert_eq!(checked_in(&events).len(), 1);
    assert_eq!(checked_in(&events)[0].detail["opened"], true);
}

/// Paused, stopped or archived, a project is not checked in with, nor with
/// its check-in off, nor while the hub is paused. Resumed, it is, at once.
#[test]
fn held_archived_and_switched_off_projects_are_not_checked_in_with() {
    let mut w = World::new();
    let (paused, _, _) = busy(&mut w, "Paused");
    let (stopped, _, _) = busy(&mut w, "Stopped");
    let (archived, _, _) = busy(&mut w, "Archived");
    let (off, _, _) = busy(&mut w, "Off");
    w.ok(
        w.member(),
        Command::ProjectPause(ProjectPause {
            project: paused.clone(),
            reason: "Waiting on the launch date".into(),
            keep: Keep::default(),
        }),
    );
    w.ok(
        w.member(),
        Command::ProjectStop(ProjectPause {
            project: stopped.clone(),
            reason: "Not now".into(),
            keep: Keep::default(),
        }),
    );
    w.ok(
        w.member(),
        Command::ProjectArchive(OnProject {
            project: archived.clone(),
        }),
    );
    w.ok(w.member(), set_check_in(&off, Some(0)));
    assert_eq!(hive_heartbeat_ms(&project_row(&w, &off)), None);
    for project in [&paused, &stopped, &archived, &off] {
        drain(&mut w, project);
    }
    w.pass(DAY);
    let events = w.tick();
    assert!(checked_in(&events).is_empty(), "{events:?}");
    for project in [&paused, &stopped, &archived, &off] {
        assert!(check_in_thread(&w, project).is_none());
    }

    // The hub paused: nobody is checked in with.
    let (running, _, _) = busy(&mut w, "Running");
    w.ok(w.member(), Command::WorkspacePauseHub(NoArgs {}));
    w.pass(DAY);
    assert!(checked_in(&w.tick()).is_empty());
    w.ok(w.member(), Command::WorkspaceResumeHub(NoArgs {}));
    drain(&mut w, &running);
    let events = w.tick();
    assert_eq!(checked_in(&events).len(), 1);
    assert!(check_in_thread(&w, &running).is_some());

    // Resumed: its check-in, long due, comes now.
    w.ok(w.member(), Command::ProjectResume(OnProject { project: paused.clone() }));
    drain(&mut w, &paused);
    let events = w.tick();
    assert_eq!(checked_in(&events).len(), 1);
    assert!(check_in_thread(&w, &paused).is_some());
}

/// The setting: a custom interval, counted again from when it is set; the
/// same again is skipped; more than a week is refused; left out, the
/// default again.
#[test]
fn the_check_in_interval_is_the_projects_to_set() {
    let mut w = World::new();
    let (launch, _, _) = busy(&mut w, "Spring launch");
    w.pass(5 * MINUTE);
    let set = w.ok(w.member(), set_check_in(&launch, Some(30)));
    assert_eq!(events_of(&set.events, EventKind::ProjectHiveHeartbeatSet)[0].detail["minutes"], 30);
    let row = project_row(&w, &launch);
    assert_eq!(row.settings.hive_heartbeat_mins, Some(30));
    assert_eq!(row.hive_beat_at, Some(w.now), "counted from now");
    assert_eq!(hive_heartbeat_ms(&row), Some(30 * MINUTE));
    assert!(matches!(w.ok(w.member(), set_check_in(&launch, Some(30))).output, Output::Skipped { .. }));
    for bad in [1, MIN_HIVE_HEARTBEAT_MINS - 1, MAX_HIVE_HEARTBEAT_MINS + 1] {
        assert!(
            matches!(w.refused(w.member(), set_check_in(&launch, Some(bad))), Rejected::Invalid { .. }),
            "{bad} minutes"
        );
    }
    w.ok(w.member(), set_check_in(&launch, Some(MIN_HIVE_HEARTBEAT_MINS)));
    // Its Hive may set it too.
    let hive = w.hive(&launch);
    drain(&mut w, &launch);
    w.ok(World::agent(&hive), set_check_in(&launch, Some(MAX_HIVE_HEARTBEAT_MINS)));
    w.ok(World::agent(&hive), set_check_in(&launch, Some(30)));

    w.pass(29 * MINUTE);
    assert!(checked_in(&w.tick()).is_empty(), "the default no longer applies");
    w.pass(MINUTE);
    assert_eq!(checked_in(&w.tick()).len(), 1);

    // Left out: back to every ten minutes.
    drain(&mut w, &launch);
    w.ok(w.member(), set_check_in(&launch, None));
    assert_eq!(project_row(&w, &launch).settings.hive_heartbeat_mins, None);
    w.pass(10 * MINUTE);
    assert_eq!(checked_in(&w.tick()).len(), 1);

    // The setting is a project setting, and its command is a tool.
    let named: Vec<_> = settings().into_iter().filter(|s| s.name == "Hive check-in").collect();
    assert_eq!(named.len(), 1);
    assert_eq!(named[0].commands, ["project.set_hive_heartbeat"]);
    assert!(registry().iter().any(|spec| spec.name == "project.set_hive_heartbeat"));
}

/// A project row from before check-ins has no count: its first tick starts
/// one at a point in the last interval its id picks, and wakes nobody, so
/// projects brought up together are not checked in with in step.
#[test]
fn a_project_from_before_check_ins_starts_counting_on_its_first_tick() {
    let dir = std::env::temp_dir().join(format!("pill-hive-check-in-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut w = World::with(pill_record::SqliteStore::open(&path).unwrap());
    let (launch, _, _) = busy(&mut w, "Spring launch");
    let raw = rusqlite::Connection::open(&path).unwrap();
    let text: String = raw
        .query_row("SELECT body FROM r_project WHERE id = ?", [launch.as_str()], |row| row.get(0))
        .unwrap();
    let mut value: serde_json::Value = serde_json::from_str(&text).unwrap();
    value.as_object_mut().unwrap().remove("hive_beat_at");
    raw.execute("UPDATE r_project SET body = ? WHERE id = ?", [value.to_string(), launch.to_string()])
        .unwrap();
    drop(raw);
    assert_eq!(project_row(&w, &launch).hive_beat_at, None);

    w.pass(DAY);
    let events = w.tick();
    let beat = checked_in(&events);
    assert_eq!(beat.len(), 1);
    let from = beat[0].detail["counting_from"].as_i64().unwrap();
    assert!(from <= w.now && from > w.now - 10 * MINUTE, "{from} within the last interval");
    assert!(check_in_thread(&w, &launch).is_none(), "nobody woken");
    assert_eq!(project_row(&w, &launch).hive_beat_at, Some(from));
    w.pass(10 * MINUTE);
    assert!(checked_in(&w.tick())[0].detail["thread"].is_string());
    let _ = std::fs::remove_dir_all(&dir);
}

/// A ready item handed on with a note that Hive must place says that
/// note, on one line and cut, in the ready line a check-in is told and in
/// the focus an outcome's worker is told, so Hive sees why it came back
/// before it places it again: one left to Hive (`auto_dispatch: false`),
/// and one with `auto_dispatch: true` the hub cannot start all the same,
/// here gated or handed on for any role (`role: null`, which leaves
/// `auto_dispatch` on). One with no note says none.
#[test]
fn the_ready_line_says_a_held_items_note() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "The press kit");
    let workhorse = w.project_role(&launch, ProjectRole::Workhorse);
    let hive = w.hive(&launch);
    w.ok(w.member(), set_at_once(&workhorse, Some(1)));
    let (noted, _) = w.file(World::agent(&hive), held_for(&outcome, "Draft the release notes", &workhorse));
    let (plain, _) = w.file(World::agent(&hive), held_for(&outcome, "Shoot the photos", &workhorse));
    // Gated, so the hub does not start it though `auto_dispatch` is on:
    // Hive's to place, and told why it came back.
    let mut gated = held_for(&outcome, "Book the venue", &workhorse);
    gated.gate = vec!["outside".into()];
    let (venue, _) = w.file(World::agent(&hive), gated);
    w.ok(
        w.member(),
        Command::ItemHold(ItemHold {
            retention_sources: Default::default(),
            item: venue.clone(),
            holder: Holder::Agent { role: Some(workhorse.clone()) },
            note: Some("Venue wants a deposit first".into()),
            epoch: None,
            auto_dispatch: Some(true),
            target: None,
            clear_target: false,
            handoff: None,
            handoff_post: None,
        }),
    );
    let venue_row = w.store.find::<Item>(venue.as_str()).unwrap().unwrap();
    assert!(venue_row.auto_dispatch && venue_row.held_note.is_some() && venue_row.claim.is_none(), "{venue_row:?}");
    // Handed on for any role, `auto_dispatch` left out: it stays on, yet
    // only Hive places it.
    let mut anyone = item_under(&outcome, "Hire the caterer");
    anyone.holder = Some(Holder::Agent { role: None });
    anyone.auto_dispatch = Some(true);
    let (caterer, _) = w.file(World::agent(&hive), anyone);
    w.ok(
        w.member(),
        Command::ItemHold(ItemHold {
            retention_sources: Default::default(),
            item: caterer.clone(),
            holder: Holder::Agent { role: None },
            note: Some("reviewer already on Step 5".into()),
            epoch: None,
            auto_dispatch: None,
            target: None,
            clear_target: false,
            handoff: None,
            handoff_post: None,
        }),
    );
    let caterer_row = w.store.find::<Item>(caterer.as_str()).unwrap().unwrap();
    assert!(caterer_row.auto_dispatch && caterer_row.held_note.is_some() && caterer_row.claim.is_none(), "{caterer_row:?}");
    let long = format!("Reviewer is already running Step 5\n  on this one; {}", "wait ".repeat(40));
    w.ok(
        w.member(),
        Command::ItemHold(ItemHold {
            retention_sources: Default::default(),
            item: noted.clone(),
            holder: Holder::Agent { role: Some(workhorse.clone()) },
            note: Some(long),
            epoch: None,
            auto_dispatch: Some(false),
            target: None,
            clear_target: false,
            handoff: None,
            handoff_post: None,
        }),
    );
    assert!(w.store.find::<Item>(noted.as_str()).unwrap().unwrap().held_note.is_some());
    drain(&mut w, &launch);

    let raised = w.ok(w.member(), set_at_once(&workhorse, Some(3)));
    assert_eq!(opened(&raised.events).len(), 1, "{:?}", raised.events);
    let thread = check_in_thread(&w, &launch).expect("woken in a check-in");
    let lines = told_lines(&thread);
    let summary = lines.iter().find(|l| l.starts_with("Ready, unclaimed, with room:")).expect("what is ready, said");
    let said = format!("Draft the release notes (`{noted}`, workhorse, held note: \"Reviewer is already running Step 5 on this one; wait ");
    let venue_said = format!("Book the venue (`{venue}`, workhorse, held note: \"Venue wants a deposit first\")");
    let caterer_said = format!("Hire the caterer (`{caterer}`, any role, held note: \"reviewer already on Step 5\")");
    assert!(summary.contains(&said), "{summary}");
    assert!(summary.contains("…\")"), "a long note is cut: {summary}");
    assert!(summary.contains(&format!("Shoot the photos (`{plain}`, workhorse)")), "{summary}");
    let note = summary.split("held note: \"").nth(1).and_then(|rest| rest.split('"').next()).unwrap();
    assert!(note.chars().count() <= 121, "{note}");
    assert!(summary.contains(&venue_said), "a gated item is Hive's to place: {summary}");
    assert!(summary.contains(&caterer_said), "an item for any role is Hive's to place: {summary}");
    assert_eq!(summary.matches("held note: ").count(), 3, "{summary}");

    // An outcome's worker is told the same of its outcome's ready items.
    w.ok(w.member(), Command::OutcomePark(OutcomePark { outcome: outcome.clone(), wake: None }));
    let resumed = w.ok(w.member(), Command::OutcomeResume(OnOutcome { outcome: outcome.clone() }));
    let told = events_of(&resumed.events, EventKind::HiveTold);
    assert_eq!(told.len(), 1, "{:?}", resumed.events);
    let worker: ThreadId = told[0].detail["thread"].as_str().unwrap().parse().unwrap();
    assert_eq!(thread_row(&w, &worker).origin.hub_scope(), Some(&ReactionScope::Outcome { outcome: outcome.clone() }));
    let lines = told_lines(&thread_row(&w, &worker));
    let focus = lines.iter().find(|l| l.starts_with("Outcome: ")).expect("where the outcome stands");
    assert!(focus.contains("Ready, unclaimed, with room: "), "{focus}");
    assert!(focus.contains(&said), "{focus}");
    assert!(focus.contains("…\")"), "a long note is cut: {focus}");
    assert!(focus.contains(&format!("Shoot the photos (`{plain}`, workhorse)")), "{focus}");
    assert!(focus.contains(&venue_said), "{focus}");
    assert!(focus.contains(&caterer_said), "{focus}");
    assert_eq!(focus.matches("held note: ").count(), 3, "{focus}");
}

/// An item the hub starts itself says no held note: here one it holds
/// back beside claimed work its paths touch, which an outcome's focus
/// still lists as ready (its role has room) while the check-in's ready
/// line leaves it out. A gated one beside it, `auto_dispatch` on too, is
/// Hive's and says its note; an ungated one left to Hive wakes the
/// outcome's worker on resume.
#[test]
fn the_ready_line_says_no_note_for_what_the_hub_starts_itself() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "The press kit");
    let workhorse = w.project_role(&launch, ProjectRole::Workhorse);
    w.hive(&launch);
    w.ok(w.member(), set_at_once(&workhorse, Some(3)));
    let mut first = item_under(&outcome, "Rework the gateway");
    first.holder = Some(Holder::Agent { role: Some(workhorse.clone()) });
    first.paths = vec!["/srv/repo/crates/hub".into()];
    let (first, _) = member_files(&mut w, first);
    assert!(w.store.find::<Item>(first.as_str()).unwrap().unwrap().claim.is_some(), "the hub starts the first");
    let mut beside = item_under(&outcome, "Tidy the gateway");
    beside.holder = Some(Holder::Agent { role: Some(workhorse.clone()) });
    beside.paths = vec!["/srv/repo/crates/hub/src".into()];
    let (beside, _) = member_files(&mut w, beside);
    w.ok(
        w.member(),
        Command::ItemHold(ItemHold {
            retention_sources: Default::default(),
            item: beside.clone(),
            holder: Holder::Agent { role: Some(workhorse.clone()) },
            note: Some("Never said: the hub starts it".into()),
            epoch: None,
            auto_dispatch: None,
            target: None,
            clear_target: false,
            handoff: None,
            handoff_post: None,
        }),
    );
    let beside_row = w.store.find::<Item>(beside.as_str()).unwrap().unwrap();
    assert!(beside_row.auto_dispatch && beside_row.held_note.is_some() && beside_row.claim.is_none(), "held back beside the first: {beside_row:?}");
    let mut gated = item_under(&outcome, "Book the venue");
    gated.holder = Some(Holder::Agent { role: Some(workhorse.clone()) });
    gated.gate = vec!["outside".into()];
    gated.auto_dispatch = Some(true);
    let (venue, _) = member_files(&mut w, gated);
    w.ok(
        w.member(),
        Command::ItemHold(ItemHold {
            retention_sources: Default::default(),
            item: venue.clone(),
            holder: Holder::Agent { role: Some(workhorse.clone()) },
            note: Some("Venue wants a deposit first".into()),
            epoch: None,
            auto_dispatch: None,
            target: None,
            clear_target: false,
            handoff: None,
            handoff_post: None,
        }),
    );
    assert!(w.store.find::<Item>(venue.as_str()).unwrap().unwrap().auto_dispatch);
    // Ungated and Hive's to place: what wakes the outcome's worker on resume.
    let (plain, _) = member_files(&mut w, held_for(&outcome, "Shoot the photos", &workhorse));
    drain(&mut w, &launch);

    w.ok(w.member(), Command::OutcomePark(OutcomePark { outcome: outcome.clone(), wake: None }));
    let resumed = w.ok(w.member(), Command::OutcomeResume(OnOutcome { outcome: outcome.clone() }));
    let told = events_of(&resumed.events, EventKind::HiveTold);
    assert_eq!(told.len(), 1, "{:?}", resumed.events);
    let worker: ThreadId = told[0].detail["thread"].as_str().unwrap().parse().unwrap();
    let lines = told_lines(&thread_row(&w, &worker));
    let focus = lines.iter().find(|l| l.starts_with("Outcome: ")).expect("where the outcome stands");
    assert!(focus.contains(&format!("Tidy the gateway (`{beside}`, workhorse)")), "{focus}");
    assert!(!focus.contains("Never said"), "the hub's own item says no note: {focus}");
    assert!(focus.contains(&format!("Shoot the photos (`{plain}`, workhorse)")), "{focus}");
    assert!(focus.contains(&format!("Book the venue (`{venue}`, workhorse, held note: \"Venue wants a deposit first\")")), "{focus}");
    assert_eq!(focus.matches("held note: ").count(), 1, "{focus}");
}

/// One whose overlap nobody decided is Hive's to decide, though the hub
/// could start it otherwise: the ready line says its note, so Hive sees
/// why it was handed on before it places it again. The item it overlaps
/// was handed on with none, and says none.
#[test]
fn the_ready_line_says_the_note_of_an_undecided_overlap() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "The press kit");
    let workhorse = w.project_role(&launch, ProjectRole::Workhorse);
    w.hive(&launch);
    w.ok(w.member(), set_at_once(&workhorse, Some(1)));
    let mut first = held_for(&outcome, "Fix the sign-in check", &workhorse);
    first.things = vec![about("tracker.example/issue/42")];
    let (first, _) = member_files(&mut w, first);
    let mut second = held_for(&outcome, "Look at the sign-in failure", &workhorse);
    second.things = vec![about("tracker.example/issue/42")];
    second.auto_dispatch = Some(true);
    let (second, _) = member_files(&mut w, second);
    w.ok(
        w.member(),
        Command::ItemHold(ItemHold {
            retention_sources: Default::default(),
            item: second.clone(),
            holder: Holder::Agent { role: Some(workhorse.clone()) },
            note: Some("Ready for Review 1".into()),
            epoch: None,
            auto_dispatch: None,
            target: None,
            clear_target: false,
            handoff: None,
            handoff_post: None,
        }),
    );
    let row = w.store.find::<Item>(second.as_str()).unwrap().unwrap();
    assert!(row.auto_dispatch && row.held_note.is_some() && row.claim.is_none(), "{row:?}");
    assert!(row.overlaps.iter().any(|o| o.other == first && o.decision == Decision::Undecided), "the premise: {row:?}");
    drain(&mut w, &launch);

    let raised = w.ok(w.member(), set_at_once(&workhorse, Some(3)));
    assert_eq!(opened(&raised.events).len(), 1, "{:?}", raised.events);
    let lines = told_lines(&check_in_thread(&w, &launch).expect("woken in a check-in"));
    let summary = lines.iter().find(|l| l.starts_with("Ready, unclaimed, with room:")).expect("what is ready, said");
    assert!(summary.contains(&format!("Look at the sign-in failure (`{second}`, workhorse, held note: \"Ready for Review 1\")")), "{summary}");
    assert!(summary.contains(&format!("Fix the sign-in check (`{first}`, workhorse)")), "{summary}");
    assert_eq!(summary.matches("held note: ").count(), 1, "{summary}");

    // The overlap alone kept it from the hub: decided, the hub starts it.
    w.ok(
        w.member(),
        Command::ItemDecideOverlap(ItemDecideOverlap { item: second.clone(), other: first.clone(), thing: None, decision: OverlapResolution::Parallel, note: None }),
    );
    assert!(w.store.find::<Item>(second.as_str()).unwrap().unwrap().claim.is_some(), "the hub starts it once decided");
}

/// Room opens in a role with ready, unclaimed items held for it: Hive is
/// woken at once, in a fresh check-in. Less room, room with nothing ready
/// for it, or an item a thread has claimed, wakes nobody; the same line
/// waiting is not said twice, and another joins the same message.
#[test]
fn more_room_in_a_role_wakes_hive_at_once() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "The press kit");
    let workhorse = w.project_role(&launch, ProjectRole::Workhorse);
    let hive = w.hive(&launch);

    // Room with nothing held for it: nobody.
    w.ok(w.member(), set_at_once(&workhorse, Some(1)));
    let raised = w.ok(w.member(), set_at_once(&workhorse, Some(2)));
    assert!(events_of(&raised.events, EventKind::HiveTold).is_empty());

    for title in ["Draft the release notes", "Shoot the photos"] {
        w.file(World::agent(&hive), held_for(&outcome, title, &workhorse));
    }
    drain(&mut w, &launch);
    assert!(check_in_thread(&w, &launch).is_none(), "what Hive files it places itself");

    // Less room: nobody.
    let lowered = w.ok(w.member(), set_at_once(&workhorse, Some(1)));
    assert!(events_of(&lowered.events, EventKind::HiveTold).is_empty());
    assert_eq!(events_of(&lowered.events, EventKind::RoleUpdated)[0].detail["was_at_once"], 2);

    // More: woken at once, in a fresh hidden check-in.
    let raised = w.ok(w.member(), set_at_once(&workhorse, Some(3)));
    let told = opened(&raised.events);
    assert_eq!(told.len(), 1, "{:?}", raised.events);
    let line = "More room in `workhorse` (3 at once): 2 ready, unclaimed items held for it";
    assert_eq!(told[0].detail["why"], line);
    let thread = check_in_thread(&w, &launch).expect("woken in a check-in");
    assert!(thread.origin.is_hidden_hub());
    assert_eq!(whys(&thread), [line]);
    let lines = told_lines(&thread);
    assert_eq!(lines.last().map(String::as_str), Some(DISPATCH_LINE));
    let summary = lines.iter().find(|l| l.starts_with("Ready, unclaimed, with room:")).expect("what is ready, said");
    assert!(summary.contains("Draft the release notes") && summary.contains("Shoot the photos") && summary.contains("workhorse"), "{summary}");

    // Down and up again before Hive's turn: the same line is not said twice.
    w.ok(w.member(), set_at_once(&workhorse, Some(1)));
    let again = w.ok(w.member(), set_at_once(&workhorse, Some(3)));
    assert!(opened(&again.events).is_empty());
    assert!(events_of(&again.events, EventKind::ThreadCreated).is_empty());
    assert_eq!(whys(&thread_row(&w, &thread.id)), [line]);

    // A different line joins the same message: one turn.
    w.ok(w.member(), set_at_once(&workhorse, Some(1)));
    w.ok(w.member(), set_at_once(&workhorse, None));
    let thread = thread_row(&w, &thread.id);
    assert_eq!(thread.queued.len(), 1);
    assert_eq!(
        whys(&thread),
        [line, "More room in `workhorse` (no limit): 2 ready, unclaimed items held for it"]
    );
    assert_eq!(check_ins(&w, &launch).len(), 1);

    // Claimed items are a thread's, not Hive's to place.
    drain(&mut w, &launch);
    w.ok(w.member(), set_at_once(&workhorse, Some(1)));
    let worker = w.thread(Some(&launch), "Worker");
    for item in w.store.all::<Item>().unwrap().into_iter().filter(|i| i.project.as_ref() == Some(&launch)) {
        w.claim(&worker, &item.id, HOUR).unwrap();
    }
    drain(&mut w, &launch);
    let raised = w.ok(w.member(), set_at_once(&workhorse, Some(4)));
    assert!(events_of(&raised.events, EventKind::HiveTold).is_empty());
}

/// An item that waited on another becomes ready when it closes. Nobody has
/// claimed it: Hive is woken at once to place it, in a check-in. One a
/// thread has claimed is that thread's to start.
#[test]
fn an_unclaimed_item_made_ready_wakes_hive_to_place_it() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "The press kit");
    let workhorse = w.project_role(&launch, ProjectRole::Workhorse);
    let hive = w.hive(&launch);
    let (first, _) = w.file(World::agent(&hive), held_for(&outcome, "Draft the release notes", &workhorse));
    let worker = w.thread(Some(&launch), "Worker");
    w.claim(&worker, &first, HOUR).unwrap();
    let mut next = held_for(&outcome, "Send the release notes", &workhorse);
    next.waits_on = vec![waits_on_item(&first)];
    let (second, _) = w.file(World::agent(&hive), next);
    drain(&mut w, &launch);

    let closed = w.close(&first, "drafted");
    let resolved = events_of(&closed.events, EventKind::ItemWaitResolved);
    assert_eq!(resolved[0].detail["ready"], true);
    let told = opened(&closed.events);
    assert_eq!(told.len(), 1, "{:?}", closed.events);
    let ready = format!("Ready, and nobody has it: Send the release notes (`{second}`)");
    assert_eq!(told[0].detail["why"], ready.as_str());
    assert_eq!(told[0].row.id, second.to_string());
    let thread = check_in_thread(&w, &launch).expect("woken in a check-in");
    assert_eq!(whys(&thread), std::slice::from_ref(&ready));

    // The task's worker is the task's (HM-2): the project's check-in, due,
    // opens beside it, and the task's worker keeps what it was told.
    assert_eq!(thread.origin.hub_scope(), Some(&ReactionScope::Item { item: second.clone() }));
    w.pass(10 * MINUTE);
    let events = w.tick();
    assert_eq!(checked_in(&events)[0].detail["opened"], true, "{events:?}");
    let thread = thread_row(&w, &thread.id);
    assert_eq!(thread.queued.len(), 1);
    assert_eq!(whys(&thread), [ready]);

    // Two ready items of the same title are each said.
    drain(&mut w, &launch);
    let mut twins = Vec::new();
    for side in ["front", "back"] {
        let proof = ItemFile { body: format!("The {side}."), ..held_for(&outcome, "Proof", &workhorse) };
        let (before, _) = w.file(World::agent(&hive), proof);
        w.claim(&worker, &before, HOUR).unwrap();
        let mut after = held_for(&outcome, "Print", &workhorse);
        after.waits_on = vec![waits_on_item(&before)];
        let (after, _) = w.file(World::agent(&hive), after);
        twins.push((before, after));
    }
    drain(&mut w, &launch);
    for (before, _) in &twins {
        w.close(before, "proofed");
    }
    let lines = every_why(&w, &launch);
    for (_, after) in &twins {
        assert!(lines.contains(&format!("Ready, and nobody has it: Print (`{after}`)")), "{lines:?}");
    }

    // Claimed before its wait resolved: the thread starts it, nobody is told.
    drain(&mut w, &launch);
    let (third, _) = w.file(World::agent(&hive), held_for(&outcome, "Print the flyers", &workhorse));
    w.claim(&worker, &third, HOUR).unwrap();
    let mut after = held_for(&outcome, "Hand out the flyers", &workhorse);
    after.waits_on = vec![waits_on_item(&third)];
    let (fourth, _) = w.file(World::agent(&hive), after);
    w.claim(&worker, &fourth, HOUR).unwrap();
    drain(&mut w, &launch);
    let closed = w.close(&third, "printed");
    assert_eq!(events_of(&closed.events, EventKind::ItemWaitResolved)[0].detail["ready"], true);
    assert!(
        events_of(&closed.events, EventKind::HiveTold).iter().all(|e| e.row.id != fourth.to_string()),
        "{:?}",
        closed.events
    );
}

/// An outcome proposed in a discussion and accepted there: that discussion
/// keeps it.
fn accepted(w: &mut World, discussion: &ThreadId, title: &str) -> OutcomeId {
    let ask: AskId = made(&w.ok(
        World::agent(discussion),
        Command::OutcomePropose(OutcomePropose {
            id: None,
            title: title.into(),
            statement: String::new(),
        }),
    ));
    let yes = w.ok(
        w.member(),
        Command::AskAnswer(AskAnswer {
            retention_sources: Default::default(),
            note_files: Vec::new(),
            note_stored: Vec::new(),
            note_refs: Vec::new(),
            kept_files: Vec::new(),
            ask,
            part: "p1".into(),
            value: AnswerValue::Yes,
            through: "the app".into(),
            note: String::new(),
            expect_rev: None,
        }),
    );
    events_of(&yes.events, EventKind::OutcomeAccepted)[0].detail["outcome"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap()
}

/// A discussion blocked on its own ask holds no check-in back, and is told
/// nothing of the project's work (HM-1): a close under the outcome it
/// proposed goes to a hidden check-in, at once.
#[test]
fn a_blocked_hive_thread_does_not_hold_the_check_in_back_and_is_told_nothing() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let keeper = w.discussion(&launch, "The press kit");
    let press = accepted(&mut w, &keeper, "Press kit ready");
    let workhorse = w.project_role(&launch, ProjectRole::Workhorse);
    w.file(World::agent(&keeper), held_for(&press, "Draft the release notes", &workhorse));
    let (photos, _) = w.file(World::agent(&keeper), held_for(&press, "The photos", &workhorse));
    drain(&mut w, &launch);

    // The keeper asks the owner, blocking, and is then told of a close.
    let mut part = PartKind::Approve.example();
    part["id"] = "p1".into();
    w.ok(
        World::agent(&keeper),
        Command::AskRaise(AskRaise {
            deliverables: Vec::new(),
            retention_sources: Default::default(),
            kept_media: Vec::new(),
            project: None,
            id: None,
            item: None,
            thread: Some(keeper.clone()),
            to: None,
            title: "Send it to the printer?".into(),
            attachments: Vec::new(),
            blocking: true,
            gate: None,
            gates: Vec::new(),
            parts: vec![serde_json::from_value(part).unwrap()],
            together: false,
            brief: pill_proto::Brief { context: "A thread asks so its work can go on: this ask is a test fixture.".into(), ..Default::default() },
            blocks: Vec::new(),
        }),
    );
    let closed = w.close(&photos, "Shot");
    let kept = thread_row(&w, &keeper);
    assert!(
        !kept.queued.iter().any(|m| m.id.starts_with(TOLD) && m.text.contains("Closed: The photos")),
        "{:?}",
        kept.queued
    );
    let thread = check_in_thread(&w, &launch).expect("a check-in is told of it");
    assert_ne!(thread.id, keeper);
    assert!(thread.origin.is_hidden_hub());
    assert_eq!(whys(&thread), ["Closed: The photos", REACT_LINE]);
    let told = opened(&closed.events);
    assert_eq!(told.len(), 1, "{:?}", closed.events);
    assert_eq!(told[0].detail["thread"], thread.id.to_string());
}

/// The member talking with Hive takes none of Hive's room, and holds no
/// check-in back; a turn of Hive's own does.
#[test]
fn a_members_turn_with_hive_does_not_hold_the_check_in_back() {
    let mut w = World::new();
    let (launch, _, _) = busy(&mut w, "Spring launch");
    let talk = w.discussion(&launch, "A word with Hive");
    drain(&mut w, &launch);
    w.ok(
        w.member(),
        Command::ThreadSend(ThreadText {
            thread: talk.clone(),
            text: "How is the launch going?".into(),
            mentions: Vec::new(),
            execution_target: None,
            draft: None,
        }),
    );
    let started = w.hub(Command::HubTurnWanted(TurnWanted {
        thread: talk.clone(),
        person_waiting: true,
        move_up_only_if_queued: false,
    }));
    assert_eq!(started.unwrap().output, Output::Started);
    assert_eq!(thread_row(&w, &talk).state, ThreadState::Running);

    w.pass(10 * MINUTE);
    let events = w.tick();
    let beat = checked_in(&events);
    assert!(beat[0].detail["coalesced"].is_null(), "{:?}", beat[0].detail);
    assert!(check_in_thread(&w, &launch).is_some());
}

/// A project with nothing open but the member talking with Hive: its
/// discussion runs the member's turn.
fn members_turn_in_a_quiet_project(w: &mut World) -> (ProjectId, ThreadId) {
    let quiet = w.project("Quiet");
    w.outcome(&quiet, "Someday");
    let talk = w.discussion(&quiet, "A word with Hive");
    drain(w, &quiet);
    w.ok(
        w.member(),
        Command::ThreadSend(ThreadText {
            thread: talk.clone(),
            text: "Anything I should know?".into(),
            mentions: Vec::new(),
            execution_target: None,
            draft: None,
        }),
    );
    let started = w.hub(Command::HubTurnWanted(TurnWanted {
        thread: talk.clone(),
        person_waiting: true,
        move_up_only_if_queued: false,
    }));
    assert_eq!(started.unwrap().output, Output::Started);
    let row = thread_row(w, &talk);
    assert_eq!(row.state, ThreadState::Running);
    assert!(matches!(row.turn_by, Some(Actor::Member { .. })), "the member's turn: {:?}", row.turn_by);
    (quiet, talk)
}

/// The member talking with Hive is no open work of Hive's: in a project
/// with nothing else open, a check-in that comes due during that turn
/// passes the project over and writes nothing for it.
#[test]
fn a_members_turn_with_hive_is_no_open_work() {
    let mut w = World::new();
    let (quiet, talk) = members_turn_in_a_quiet_project(&mut w);
    let before = project_row(&w, &quiet);
    for _ in 0..3 {
        w.pass(10 * MINUTE);
        let events = w.tick();
        assert!(checked_in(&events).is_empty(), "{events:?}");
        assert!(events_of(&events, EventKind::ThreadCreated).is_empty());
    }
    assert!(check_in_thread(&w, &quiet).is_none());
    assert_eq!(project_row(&w, &quiet).rev, before.rev, "nothing written for it");
    assert_eq!(thread_row(&w, &talk).state, ThreadState::Running);
}

/// Beside the member's turn with Hive, a worker running is open work: the
/// check-in comes due and opens.
#[test]
fn a_worker_running_beside_a_members_turn_with_hive_is_open_work() {
    let mut w = World::new();
    let (quiet, talk) = members_turn_in_a_quiet_project(&mut w);
    let worker = w.thread(Some(&quiet), "Tidy the notes");
    assert_eq!(w.hub(wants(&worker)).unwrap().output, Output::Started);
    assert_eq!(thread_row(&w, &worker).state, ThreadState::Running);

    w.pass(10 * MINUTE);
    let events = w.tick();
    let beat = checked_in(&events);
    assert_eq!(beat.len(), 1, "{events:?}");
    assert_eq!(beat[0].detail["opened"], true, "{:?}", beat[0].detail);
    let check_in = check_in_thread(&w, &quiet).expect("a check-in opens");
    assert_ne!(check_in.id, talk);
    assert_eq!(after_digest(&check_in), [CHECK_IN_LINE]);
}

/// Hive in a turn of its own is open work, the member's turn beside it
/// aside: the check-in comes due and opens.
#[test]
fn hive_in_a_turn_of_its_own_beside_a_members_turn_is_open_work() {
    let mut w = World::new();
    let (quiet, talk) = members_turn_in_a_quiet_project(&mut w);
    let coordinating = w.discussion(&quiet, "Coordinating");
    for message in thread_row(&w, &coordinating).queued {
        w.ok(
            w.member(),
            Command::ThreadQueuedCancel(QueuedOne { thread: coordinating.clone(), message: message.id }),
        );
    }
    assert_eq!(w.hub(wants(&coordinating)).unwrap().output, Output::Started);
    let row = thread_row(&w, &coordinating);
    assert_eq!(row.state, ThreadState::Running);
    assert!(!matches!(row.turn_by, Some(Actor::Member { .. })), "Hive's own turn: {:?}", row.turn_by);

    w.pass(10 * MINUTE);
    let events = w.tick();
    let beat = checked_in(&events);
    assert_eq!(beat.len(), 1, "{events:?}");
    assert_eq!(beat[0].detail["opened"], true, "{:?}", beat[0].detail);
    let check_in = check_in_thread(&w, &quiet).expect("a check-in opens");
    assert!(check_in.id != talk && check_in.id != coordinating);
}

/// The member writes in a thread: the message their turn takes.
fn member_says(w: &mut World, thread: &ThreadId, text: &str) {
    w.ok(
        w.member(),
        Command::ThreadSend(ThreadText { thread: thread.clone(), text: text.into(), mentions: Vec::new(), execution_target: None, draft: None }),
    );
}

/// A project's threads run only at this place.
fn only_at(w: &mut World, project: &ProjectId, place: &PlaceId) {
    w.ok(
        w.member(),
        Command::ProjectSetPlaces(ProjectSetPlaces {
            project: project.clone(),
            threads: Some(vec![PlaceSwitch { place: place.clone(), on: true }]),
            jobs: None,
            job_box: None,
        }),
    );
}

/// The member's turn with Hive waiting for room at a full place is no open
/// work either: a queued Hive thread whose turn is the member's is passed
/// over as a running one is, while the project whose thread fills the place
/// is checked in with.
#[test]
fn a_members_turn_with_hive_waiting_for_room_is_no_open_work() {
    let mut w = World::new();
    let office = w.place("The office machine", 1);
    let busy = w.project("Busy");
    only_at(&mut w, &busy, &office);
    let filling = w.thread(Some(&busy), "Fill the place");
    assert_eq!(w.hub(wants(&filling)).unwrap().output, Output::Started);

    let quiet = w.project("Quiet");
    w.outcome(&quiet, "Someday");
    only_at(&mut w, &quiet, &office);
    let talk = w.discussion(&quiet, "A word with Hive");
    drain(&mut w, &quiet);
    member_says(&mut w, &talk, "Anything I should know?");
    let asked = w.hub(Command::HubTurnWanted(TurnWanted {
        thread: talk.clone(),
        person_waiting: true,
        move_up_only_if_queued: false,
    }));
    assert!(matches!(asked.unwrap().output, Output::Queued { waits_for: Capacity::Place { .. }, .. }));
    let row = thread_row(&w, &talk);
    assert_eq!(row.state, ThreadState::Queued);
    assert!(matches!(row.turn_by, Some(Actor::Member { .. })), "the member's turn: {:?}", row.turn_by);

    let before = project_row(&w, &quiet);
    w.pass(10 * MINUTE);
    let events = w.tick();
    assert!(checked_in(&events).iter().all(|e| e.row.id != quiet.as_str()), "{events:?}");
    assert!(checked_in(&events).iter().any(|e| e.row.id == busy.as_str()), "the busy project is: {events:?}");
    assert!(check_in_thread(&w, &quiet).is_none());
    assert_eq!(project_row(&w, &quiet).rev, before.rev, "nothing written for it");
    assert_eq!(thread_row(&w, &talk).state, ThreadState::Queued);
}

/// Only a member's turn with Hive is left out: the member's turn in a
/// worker's thread is open work, and the check-in comes due and opens.
#[test]
fn a_members_turn_in_a_workers_thread_is_open_work() {
    let mut w = World::new();
    let quiet = w.project("Quiet");
    w.outcome(&quiet, "Someday");
    let worker = w.thread(Some(&quiet), "Tidy the notes");
    drain(&mut w, &quiet);
    member_says(&mut w, &worker, "Use the shorter title");
    let started = w.hub(Command::HubTurnWanted(TurnWanted {
        thread: worker.clone(),
        person_waiting: true,
        move_up_only_if_queued: false,
    }));
    assert_eq!(started.unwrap().output, Output::Started);
    let row = thread_row(&w, &worker);
    assert_eq!(row.state, ThreadState::Running);
    assert!(matches!(row.turn_by, Some(Actor::Member { .. })), "the member's turn: {:?}", row.turn_by);
    assert_eq!(row.role, Some(w.project_role(&quiet, ProjectRole::Workhorse)));

    w.pass(10 * MINUTE);
    let events = w.tick();
    let beat = checked_in(&events);
    assert_eq!(beat.len(), 1, "{events:?}");
    assert_eq!(beat[0].detail["opened"], true, "{:?}", beat[0].detail);
    let check_in = check_in_thread(&w, &quiet).expect("a check-in opens");
    assert_eq!(after_digest(&check_in), [CHECK_IN_LINE]);
}

/// A Hive discussion running a turn of its own (or stuck running, a
/// zombie) holds back neither the schedule nor a wake: only a check-in
/// under way does.
#[test]
fn a_busy_hive_discussion_never_holds_dispatch_back() {
    let mut w = World::new();
    let (launch, outcome, workhorse) = busy(&mut w, "Spring launch");
    let coordinating = w.discussion(&launch, "Coordinating the launch");
    drain(&mut w, &launch);
    // Hive's own turn, not the member's.
    assert_eq!(w.hub(wants(&coordinating)).unwrap().output, Output::Started);
    assert_eq!(thread_row(&w, &coordinating).state, ThreadState::Running);

    w.pass(10 * MINUTE);
    let events = w.tick();
    let beat = checked_in(&events);
    assert!(beat[0].detail["coalesced"].is_null(), "{:?}", beat[0].detail);
    let first = check_in_thread(&w, &launch).expect("a check-in opens beside it");
    assert_ne!(first.id, coordinating);

    // An item filed while both run: its own worker opens (HM-2), held back
    // by neither.
    let venue = w.file(w.member(), held_for(&outcome, "Book the venue", &workhorse)).0;
    assert_eq!(check_ins(&w, &launch).len(), 2);
    let worker = check_in_thread(&w, &launch).unwrap();
    assert_eq!(worker.origin.hub_scope(), Some(&ReactionScope::Item { item: venue.clone() }));
    assert!(whys(&worker).contains(&format!("Filed, and nobody has it: Book the venue (`{venue}`)")));

    // The next filing opens another, though the discussion still runs.
    drain(&mut w, &launch);
    let (_, events) = member_files(&mut w, held_for(&outcome, "Print the menus", &workhorse));
    assert_eq!(opened(&events).len(), 1);
    assert_eq!(check_ins(&w, &launch).len(), 3);
    assert_eq!(thread_row(&w, &coordinating).state, ThreadState::Running);
}

/// Filed with nobody on it, by the member or a worker: Hive is woken at
/// once. Filed by Hive mid-turn: not, so no check-in races the Hive about
/// to place it; but a Hive turn that ends leaving what it filed unplaced
/// wakes one.
#[test]
fn filing_wakes_hive_unless_hive_filed_it_mid_turn() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "The press kit");
    let workhorse = w.project_role(&launch, ProjectRole::Workhorse);
    let hive = w.hive(&launch);
    let worker = w.thread(Some(&launch), "Worker");
    drain(&mut w, &launch);

    // Hive files mid-turn: nobody else is woken.
    assert_eq!(w.hub(wants(&hive)).unwrap().output, Output::Started);
    let (mine, events) = filed(&mut w, World::agent(&hive), held_for(&outcome, "Draft the release notes", &workhorse));
    assert!(opened(&events).is_empty(), "{events:?}");
    assert!(check_in_thread(&w, &launch).is_none());
    // It ends its turn with the item still unplaced: a check-in places it.
    let ended = end(&mut w, &hive, HowEnded::Completed);
    let told = opened(&ended.events);
    assert_eq!(told.len(), 1, "{:?}", ended.events);
    assert_eq!(told[0].detail["why"], "A Hive turn ended leaving 1 item it filed unplaced");
    let thread = check_in_thread(&w, &launch).unwrap();
    assert!(told_lines(&thread).iter().any(|l| l.contains(&mine.to_string())), "{:?}", told_lines(&thread));
    // Placed, nothing is left: its next turn's end wakes nobody.
    drain(&mut w, &launch);
    w.claim(&worker, &mine, HOUR).unwrap();
    w.pass(EVENT_COALESCE_MS);
    assert_eq!(w.hub(wants(&hive)).unwrap().output, Output::Started);
    assert!(opened(&end(&mut w, &hive, HowEnded::Completed).events).is_empty());

    // The member files: woken at once.
    let (theirs, events) = member_files(&mut w, held_for(&outcome, "Shoot the photos", &workhorse));
    let told = opened(&events);
    assert_eq!(told.len(), 1, "{events:?}");
    assert_eq!(told[0].detail["why"], format!("Filed, and nobody has it: Shoot the photos (`{theirs}`)"));
    assert_eq!(told[0].row.id, theirs.to_string());

    // A worker files: woken too (here into the check-in under way).
    let (found, _) = filed(&mut w, World::agent(&worker), held_for(&outcome, "Fix the typo it found", &workhorse));
    let lines = whys(&check_in_thread(&w, &launch).unwrap());
    assert!(lines.contains(&format!("Filed, and nobody has it: Fix the typo it found (`{found}`)")), "{lines:?}");

    // Filed claimed, held for the member, or waiting: nobody.
    drain(&mut w, &launch);
    let mut members = item_under(&outcome, "Call the venue");
    members.holder = Some(Holder::Member { member: w.owner.clone() });
    let (_, events) = member_files(&mut w, members);
    assert!(opened(&events).is_empty());
    let mut waiting = held_for(&outcome, "Send the notes", &workhorse);
    waiting.waits_on = vec![waits_on_item(&theirs)];
    let (_, events) = member_files(&mut w, waiting);
    assert!(opened(&events).is_empty());
}

/// What a Hive turn filed and left is told once, as that turn ends: a later
/// turn of the same thread that never touched it says nothing of it, though
/// it is still open and the check-in told of it is at work.
#[test]
fn a_later_turn_of_a_hive_thread_never_tells_again_of_what_an_earlier_one_left() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "The press kit");
    let workhorse = w.project_role(&launch, ProjectRole::Workhorse);
    let hive = w.hive(&launch);

    run(&mut w, &hive);
    let (left, _) = filed(&mut w, World::agent(&hive), held_for(&outcome, "Draft the release notes", &workhorse));
    assert_eq!(w.item(&left).placing.as_ref(), Some(&hive), "reserved for the turn that filed it");
    let ended = end(&mut w, &hive, HowEnded::Completed);
    let told = opened(&ended.events);
    assert_eq!(told.len(), 1, "{:?}", ended.events);
    assert_eq!(told[0].detail["why"], "A Hive turn ended leaving 1 item it filed unplaced");
    let check_in = check_in_thread(&w, &launch).unwrap().id;
    run(&mut w, &check_in);
    let pending = project_row(&w, &launch).dispatch_pending;

    for turn in 2..5 {
        w.pass(EVENT_COALESCE_MS);
        run(&mut w, &hive);
        let ended = end(&mut w, &hive, HowEnded::Completed);
        assert!(events_of(&ended.events, EventKind::HiveTold).is_empty(), "turn {turn}: {:?}", ended.events);
        assert_eq!(project_row(&w, &launch).dispatch_pending, pending, "turn {turn}: no check-in is asked for");
        assert!(thread_row(&w, &check_in).queued.is_empty(), "turn {turn}: nothing waits behind the check-in");
        assert!(w.item(&left).claim.is_none(), "turn {turn}: the premise: still unplaced");
    }

    // Touched again, it is that turn's to answer for once more.
    end(&mut w, &check_in, HowEnded::Interrupted);
    drain(&mut w, &launch);
    w.pass(EVENT_COALESCE_MS);
    run(&mut w, &hive);
    w.ok(World::agent(&hive), Command::ItemHold(ItemHold { retention_sources: Default::default(), item: left.clone(), holder: Holder::Agent { role: Some(workhorse.clone()) }, note: None, epoch: None, auto_dispatch: Some(false), target: None, clear_target: false, handoff: None, handoff_post: None }));
    let ended = end(&mut w, &hive, HowEnded::Completed);
    let told = events_of(&ended.events, EventKind::HiveTold);
    assert_eq!(told.len(), 1, "{:?}", ended.events);
    assert_eq!(told[0].detail["why"], "A Hive turn ended leaving 1 item it filed unplaced");
}

/// A Hive turn whose filing joins an open item (the same ask about the same
/// thing) answers for that item as for one it filed: left unplaced, Hive is
/// woken as the turn ends, and not again at the next.
#[test]
fn a_hive_turn_that_joins_an_open_item_and_leaves_it_wakes_hive_once() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "The press kit");
    let workhorse = w.project_role(&launch, ProjectRole::Workhorse);
    let hive = w.hive(&launch);
    let mut file = held_for(&outcome, "Draft the release notes", &workhorse);
    file.things = vec![about("press-kit")];
    let (item, _) = member_files(&mut w, file.clone());
    drain(&mut w, &launch);
    w.pass(EVENT_COALESCE_MS);

    run(&mut w, &hive);
    let joined = w.ok(World::agent(&hive), Command::ItemFile(file));
    assert!(matches!(&joined.output, Output::Filed { item: into, how: FiledAs::Merged, .. } if *into == item), "the premise: {:?}", joined.output);
    assert_eq!(w.item(&item).placing.as_ref(), Some(&hive), "reserved for the turn that joined it");
    let ended = end(&mut w, &hive, HowEnded::Completed);
    let told = events_of(&ended.events, EventKind::HiveTold);
    assert_eq!(told.len(), 1, "{:?}", ended.events);
    assert_eq!(told[0].detail["why"], "A Hive turn ended leaving 1 item it filed unplaced");

    drain(&mut w, &launch);
    w.pass(EVENT_COALESCE_MS);
    run(&mut w, &hive);
    let ended = end(&mut w, &hive, HowEnded::Completed);
    assert!(events_of(&ended.events, EventKind::HiveTold).is_empty(), "{:?}", ended.events);
}

/// A gate of the project that the member decides.
const PRINT: &str = "print_run";

/// `by`'s ask about `item`, for the owner to answer.
fn ask_on(w: &mut World, by: &ThreadId, item: &ItemId, blocking: bool, gate: Option<&str>) -> AskId {
    let mut part = PartKind::Approve.example();
    part["id"] = "p1".into();
    let raise = AskRaise {
        deliverables: Vec::new(),
        retention_sources: Default::default(),
        kept_media: Vec::new(),
        project: None,
        id: None,
        item: Some(item.clone()),
        thread: Some(by.clone()),
        to: Some(w.owner.clone()),
        title: "Draft them now?".into(),
        attachments: Vec::new(),
        blocking,
        gate: gate.map(str::to_owned),
        gates: Vec::new(),
        parts: vec![serde_json::from_value(part).unwrap()],
        together: false,
        brief: pill_proto::Brief { context: "A thread asks so its work can go on: this ask is a test fixture.".into(), ..Default::default() },
        blocks: Vec::new(),
    };
    made(&w.ok(World::agent(by), Command::AskRaise(raise)))
}

fn withdraw(ask: &AskId, note: &str) -> Command {
    Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask: ask.clone(), note: note.into() })
}

/// A project with an outcome, its workhorse and a Hive discussion.
struct Kit {
    w: World,
    launch: ProjectId,
    outcome: OutcomeId,
    workhorse: RoleId,
    hive: ThreadId,
}

impl Kit {
    fn new() -> Kit {
        let mut w = World::new();
        let launch = w.project("Spring launch");
        let mut gates = default_gates();
        gates.push(Gate { name: PRINT.into(), decides: Decides::Ask { member: None } });
        w.ok(w.member(), Command::ProjectSetGates(ProjectSetGates { project: launch.clone(), gates }));
        let outcome = w.outcome(&launch, "The press kit");
        let workhorse = w.project_role(&launch, ProjectRole::Workhorse);
        let hive = w.hive(&launch);
        Kit { w, launch, outcome, workhorse, hive }
    }

    /// An item for the workhorse that Hive places, not yet filed.
    fn work(&self, title: &str) -> ItemFile {
        held_for(&self.outcome, title, &self.workhorse)
    }

    /// Hive's own turn, started.
    fn turn(&mut self) {
        run(&mut self.w, &self.hive.clone());
    }

    fn files(&mut self, file: ItemFile) -> ItemId {
        filed(&mut self.w, World::agent(&self.hive), file).0
    }

    /// Filed by Hive in a turn of its own, with a blocking ask about it.
    fn asked_about(&mut self, title: &str) -> (ItemId, AskId) {
        self.turn();
        let item = self.files(self.work(title));
        let ask = ask_on(&mut self.w, &self.hive.clone(), &item, true, None);
        assert!(self.turn_ends().is_empty(), "the premise: it waits on the ask");
        assert_eq!(self.placing(&item), None, "the premise: nobody's");
        self.w.pass(EVENT_COALESCE_MS);
        (item, ask)
    }

    /// Hive's own turn, completed: what Hive was told as it ended.
    fn turn_ends(&mut self) -> Vec<String> {
        let ended = end(&mut self.w, &self.hive.clone(), HowEnded::Completed);
        events_of(&ended.events, EventKind::HiveTold).into_iter().map(|e| e.detail["why"].as_str().unwrap().to_owned()).collect()
    }

    fn placing(&self, item: &ItemId) -> Option<ThreadId> {
        self.w.item(item).placing
    }

    /// Whether the item is Hive's own thread's to place.
    fn hives(&self, item: &ItemId) -> bool {
        self.placing(item).as_ref() == Some(&self.hive)
    }

    /// A workhorse at work, whose turn's end frees a slot.
    fn worker(&mut self) -> ThreadId {
        let worker = self.w.thread_in(&self.launch, &self.workhorse, "Worker");
        run(&mut self.w, &worker);
        worker
    }

    /// Holds the item for the workhorse again, as `by`.
    fn hold(&mut self, by: &ThreadId, item: &ItemId, auto_dispatch: bool) -> Result<Applied, Rejected> {
        let holder = Holder::Agent { role: Some(self.workhorse.clone()) };
        self.w.send(World::agent(by), Command::ItemHold(ItemHold { retention_sources: Default::default(), item: item.clone(), holder, note: None, epoch: None, auto_dispatch: Some(auto_dispatch), target: None, clear_target: false, handoff: None, handoff_post: None }))
    }
}

const LEFT_ONE: &str = "A Hive turn ended leaving 1 item it filed unplaced";
const LEFT_TWO: &str = "A Hive turn ended leaving 2 items it filed unplaced";

/// An item a Hive turn filed and asked about is not ready as that turn ends,
/// so nobody is told. Once the ask is settled (answered, or withdrawn with a
/// note its asker is told) it is that thread's to place: left by its next
/// turn, Hive is woken as that turn ends, once.
#[test]
fn an_item_a_hive_thread_asked_about_and_left_once_it_was_settled_wakes_hive_once() {
    for withdrawn in [false, true] {
        let mut k = Kit::new();
        let (item, ask) = k.asked_about("Draft the release notes");
        let settle = if withdrawn { withdraw(&ask, "Not needed: go on.") } else { yes(&ask) };
        let settled = k.w.ok(k.w.member(), settle);
        assert!(events_of(&settled.events, EventKind::HiveTold).is_empty(), "its asker hears it: {:?}", settled.events);
        k.turn();
        assert!(k.hives(&item), "withdrawn {withdrawn}: its asker's to place");
        assert_eq!(k.turn_ends(), [LEFT_ONE], "withdrawn {withdrawn}");

        drain(&mut k.w, &k.launch);
        k.w.pass(EVENT_COALESCE_MS);
        k.turn();
        assert!(k.turn_ends().is_empty(), "withdrawn {withdrawn}: told once");
    }
}

/// Between the ask settled and the turn that hears it, the item is its
/// asker's: a slot freed meanwhile wakes no check-in to race it.
#[test]
fn a_settled_asks_item_stays_its_askers_until_its_turn_starts() {
    for withdrawn in [false, true] {
        let mut k = Kit::new();
        let worker = k.worker();
        let (item, ask) = k.asked_about("Draft the release notes");
        k.w.ok(k.w.member(), if withdrawn { withdraw(&ask, "Not needed: go on.") } else { yes(&ask) });
        assert!(k.hives(&item) && thread_row(&k.w, &k.hive).state != ThreadState::Running, "the premise: between turns");
        let ended = end(&mut k.w, &worker, HowEnded::Completed);
        assert!(events_of(&ended.events, EventKind::HiveTold).is_empty(), "withdrawn {withdrawn}: {:?}", ended.events);
        assert!(k.hives(&item), "withdrawn {withdrawn}: still its asker's");
        k.turn();
        assert_eq!(k.turn_ends(), [LEFT_ONE], "withdrawn {withdrawn}");
    }
}

/// An ask for the item's gate, answered while its asker is on another turn:
/// steered in, that turn answers for the item. Where the steer missed it, the
/// turn that never heard ends silently, and the next, which reads the answer,
/// answers for the item.
#[test]
fn a_gate_lifted_while_its_asker_is_on_another_turn_is_for_the_turn_that_hears_it() {
    for missed in [false, true] {
        let mut k = Kit::new();
        let worker = k.worker();
        k.turn();
        let mut file = k.work("Print the kit");
        file.gate = vec![PRINT.into()];
        let item = k.files(file);
        let ask = ask_on(&mut k.w, &k.hive.clone(), &item, false, Some(PRINT));
        assert!(k.turn_ends().is_empty(), "gated: nobody is told");
        k.w.pass(EVENT_COALESCE_MS);

        k.turn();
        let answered = k.w.ok(k.w.member(), yes(&ask));
        assert!(k.w.item(&item).gate.is_empty() && k.hives(&item), "the premise: lifted, and its asker's");
        let steered = events_of(&answered.events, EventKind::ThreadSteered);
        assert_eq!(steered.len(), 1, "the premise: steered into the turn it runs: {:?}", answered.events);
        if !missed {
            assert_eq!(k.turn_ends(), [LEFT_ONE], "that turn heard the answer");
            continue;
        }
        let text = steered[0].detail["text"].as_str().unwrap().to_owned();
        k.w.hub(Command::HubSteerFolded(SteerFolded::plain(k.hive.clone(), text, Actor::Hub, Vec::new(), None))).unwrap();
        assert!(k.turn_ends().is_empty(), "that turn never heard the answer");
        assert!(k.hives(&item), "kept for the turn that reads it");
        let ended = end(&mut k.w, &worker, HowEnded::Completed);
        assert!(events_of(&ended.events, EventKind::HiveTold).is_empty(), "{:?}", ended.events);

        k.turn();
        assert_eq!(k.turn_ends(), [LEFT_ONE]);
    }
}

/// A standing approval that lifts the item's gate withdraws the ask for it:
/// blocking or not, its asker is told, and the item is its to place.
#[test]
fn an_item_whose_gate_a_standing_approval_lifts_is_its_askers_to_place() {
    let mut k = Kit::new();
    k.turn();
    let mut file = k.work("Print the kit");
    file.gate = vec![PRINT.into()];
    let item = k.files(file);
    let ask = ask_on(&mut k.w, &k.hive.clone(), &item, false, Some(PRINT));
    assert!(k.turn_ends().is_empty(), "gated: nobody is told");
    k.w.pass(EVENT_COALESCE_MS);
    let rule = RuleAdd {
        id: None,
        scope: Scope::Project { project: k.launch.clone() },
        role: None,
        text: "Print runs need no ask".into(),
        origin: Some(Origin { member: k.w.owner.clone(), words: "Print runs need no ask.".into(), at: k.w.now, said_in: None, thread: None }),
        kind: RuleKind::Standing { standing: Standing { gate: PRINT.into(), limits: Limits::default(), per_thing: false, never: Vec::new(), notice_after_use: false } },
        private: false,
        answers: Vec::new(),
        replaces: Vec::new(),
    };
    k.w.ok(k.w.member(), Command::RuleAdd(rule));
    assert_eq!(k.w.ask(&ask).state, AskState::Withdrawn, "the premise: the rule answers it");
    assert!(k.w.item(&item).gate.is_empty(), "the premise: lifted");
    assert!(k.hives(&item), "its asker's to place");
    k.turn();
    assert_eq!(k.turn_ends(), [LEFT_ONE]);
}

/// Two items filed in one Hive turn, a blocking ask on each: whichever is
/// answered first, both are the next turn's to answer for, though the other
/// ask kept that turn from coming.
#[test]
fn both_items_of_a_hive_thread_with_two_blocking_asks_are_its_next_turns() {
    for order in [[0, 1], [1, 0]] {
        for places_last in [false, true] {
            let case = format!("answered {order:?}, the last one placed: {places_last}");
            let mut k = Kit::new();
            k.turn();
            let items = [k.files(k.work("Draft the release notes")), k.files(k.work("Shoot the photos"))];
            let asks = items.each_ref().map(|item| ask_on(&mut k.w, &k.hive.clone(), item, true, None));
            assert!(k.turn_ends().is_empty(), "{case}: both wait");
            k.w.pass(EVENT_COALESCE_MS);
            for n in order {
                k.w.ok(k.w.member(), yes(&asks[n]));
            }
            k.turn();
            assert!(items.iter().all(|item| k.hives(item)), "{case}: both are its to place");
            if places_last {
                k.hold(&k.hive.clone(), &items[order[1]], true).unwrap();
            }
            assert_eq!(k.turn_ends(), [if places_last { LEFT_ONE } else { LEFT_TWO }], "{case}");
            assert_eq!(k.w.item(&items[order[1]]).claim.is_some(), places_last, "{case}");
        }
    }
}

/// An item that waited once on any answer (the bare `ask.answered`) heard
/// the one that came then: a later ask about it, answered, leaves it to its
/// asker as any other does.
#[test]
fn an_item_that_waited_on_any_answer_is_its_askers_for_a_later_ask() {
    let mut k = Kit::new();
    k.turn();
    let mut file = k.work("Draft the release notes");
    file.waits_on = vec![NewWait { on: WaitOn::Event { pattern: "ask.answered".into() }, stuck_after: None, when: None, on_skip: Default::default() }];
    let item = k.files(file);
    let first = ask_on(&mut k.w, &k.hive.clone(), &item, true, None);
    k.turn_ends();
    k.w.pass(EVENT_COALESCE_MS);
    k.w.ok(k.w.member(), yes(&first));
    assert_eq!(k.w.item(&item).open_waits().count(), 0, "the premise: the first answer came");

    k.turn();
    let later = ask_on(&mut k.w, &k.hive.clone(), &item, true, None);
    assert!(k.turn_ends().is_empty(), "it waits on the later ask");
    drain(&mut k.w, &k.launch);
    k.w.pass(EVENT_COALESCE_MS);
    k.w.ok(k.w.member(), yes(&later));
    assert!(k.hives(&item), "the later ask's asker's to place");
    k.turn();
    assert_eq!(k.turn_ends(), [LEFT_ONE]);
}

/// Withdrawn with no word to its asker, an ask leaves its item to nobody: no
/// turn of that thread is on it, neither the one it runs nor one to come,
/// and none is blamed for leaving it.
#[test]
fn an_ask_withdrawn_quietly_by_another_leaves_its_item_to_no_unrelated_turn() {
    // A turn of its to come, on what the member said meanwhile.
    let mut k = Kit::new();
    let (item, ask) = k.asked_about("Draft the release notes");
    member_says(&mut k.w, &k.hive.clone(), "And the photos?");
    k.w.ok(k.w.member(), withdraw(&ask, ""));
    assert_eq!(k.placing(&item), None, "nobody's");
    k.turn();
    assert!(k.turn_ends().is_empty(), "its turn was on something else");

    // One running, that raised the ask on what an earlier one left.
    let mut k = Kit::new();
    k.turn();
    let item = k.files(k.work("Draft the release notes"));
    assert_eq!(k.turn_ends(), [LEFT_ONE], "the premise: told of already");
    drain(&mut k.w, &k.launch);
    k.w.pass(EVENT_COALESCE_MS);
    k.turn();
    let ask = ask_on(&mut k.w, &k.hive.clone(), &item, true, None);
    k.w.ok(k.w.member(), withdraw(&ask, ""));
    assert!(!k.hives(&item), "not the running turn's");
    assert!(k.turn_ends().is_empty(), "it never heard");
}

/// The message that told an asker of its answer, taken off its queue: no
/// turn of its reads it, so the item is let go of at once and Hive is woken
/// for it, never kept for a later turn on something else.
#[test]
fn an_answer_taken_off_its_askers_queue_lets_go_of_the_item() {
    let mut k = Kit::new();
    let (item, ask) = k.asked_about("Draft the release notes");
    k.w.ok(k.w.member(), yes(&ask));
    assert!(k.hives(&item), "the premise");
    let [answer] = &thread_row(&k.w, &k.hive).queued[..] else { panic!("the premise: the answer alone waits") };
    let gone = k.w.ok(k.w.member(), Command::ThreadQueuedCancel(QueuedOne { thread: k.hive.clone(), message: answer.id.clone() }));
    assert!(!k.hives(&item), "let go of");
    let told = events_of(&gone.events, EventKind::HiveTold);
    assert_eq!(told.len(), 1, "{:?}", gone.events);
    assert_eq!(told[0].row.id, item.to_string());

    k.w.pass(EVENT_COALESCE_MS);
    member_says(&mut k.w, &k.hive.clone(), "And the photos?");
    k.turn();
    assert!(k.turn_ends().is_empty(), "a turn on something else is not blamed for it");
}

/// Something else still waiting on the queue, its asker's turn comes all the
/// same: the item stays its own till then.
#[test]
fn an_answer_taken_off_a_queue_that_still_wakes_its_asker_keeps_the_item() {
    let mut k = Kit::new();
    let (item, ask) = k.asked_about("Draft the release notes");
    k.w.ok(k.w.member(), yes(&ask));
    let answer = thread_row(&k.w, &k.hive).queued[0].id.clone();
    member_says(&mut k.w, &k.hive.clone(), "And the photos?");
    k.w.ok(k.w.member(), Command::ThreadQueuedCancel(QueuedOne { thread: k.hive.clone(), message: answer }));
    assert!(k.hives(&item));
    k.turn();
    assert_eq!(k.turn_ends(), [LEFT_ONE]);
}

/// Where an item an ask's answer readied is left to no asker, neither is one
/// the ask alone held back: its asker's last turn failed, the project tells
/// a check-in rather than the owner, or another open ask still holds it.
#[test]
fn a_settled_asks_item_is_left_to_no_asker_that_an_answers_would_not_be() {
    // Its asker's last turn failed.
    let mut k = Kit::new();
    k.turn();
    let item = k.files(k.work("Draft the release notes"));
    let ask = ask_on(&mut k.w, &k.hive.clone(), &item, true, None);
    end(&mut k.w, &k.hive.clone(), HowEnded::Failed);
    k.w.ok(k.w.member(), yes(&ask));
    assert_eq!(k.placing(&item), None, "its last turn failed");

    // The project's events go to a check-in, not to the owner.
    let mut k = Kit::new();
    let (item, ask) = k.asked_about("Draft the release notes");
    let policy = serde_json::from_value(serde_json::json!({ "name": "project.set_check_in_policy", "args": { "project": k.launch, "route_item_events_to_owner": false } })).unwrap();
    k.w.ok(k.w.member(), policy);
    k.w.ok(k.w.member(), yes(&ask));
    assert_eq!(k.placing(&item), None, "not routed to its owner");

    // Another open ask holds it.
    let mut k = Kit::new();
    let (item, ask) = k.asked_about("Draft the release notes");
    let worker = k.worker();
    ask_on(&mut k.w, &worker, &item, true, None);
    k.w.ok(k.w.member(), yes(&ask));
    assert_eq!(k.placing(&item), None, "the worker's ask holds it still");
}

/// An item Hive holds back in its ledger is news again once the ask about it
/// is answered: left by the turn that hears it, Hive is woken for it.
#[test]
fn an_item_the_ledger_holds_is_news_again_once_its_ask_is_answered() {
    let mut k = Kit::new();
    let (item, ask) = k.asked_about("Draft the release notes");
    let hold = CheckInHoldInput { item: item.clone(), reason: "waits on the owner".into(), recheck_condition: "once the owner answers".into(), release_item: None, remaining_check_ins: (), updated_at: () };
    k.w.ok(k.w.member(), Command::ProjectSetCheckInLedger(ProjectSetCheckInLedger { project: Some(k.launch.clone()), upsert_holds: Some(vec![hold]), ..Default::default() }));
    k.w.ok(k.w.member(), yes(&ask));
    assert!(k.hives(&item), "the premise");
    k.turn();
    assert_eq!(k.turn_ends(), [LEFT_ONE]);
}

/// A Hive turn that takes an item's last wait off, or adds one that is over
/// already to an item said to be stuck, has readied it: left, Hive is woken
/// as that turn ends.
#[test]
fn a_hive_turn_that_readies_an_item_by_its_waits_and_leaves_it_wakes_hive() {
    for removed in [true, false] {
        let mut k = Kit::new();
        let place = k.w.place("Studio Mac", 4);
        let mut venue = item_under(&k.outcome, "Call the venue");
        venue.holder = Some(Holder::Member { member: k.w.owner.clone() });
        let (venue, _) = member_files(&mut k.w, venue);
        k.turn();
        let mut file = k.work("Draft the release notes");
        if removed {
            file.waits_on = vec![waits_on_item(&venue)];
        }
        let item = k.files(file);
        if !removed {
            k.w.ok(World::agent(&k.hive), Command::ItemStuck(ItemStuck { retention_sources: Default::default(), item: item.clone(), reason: "No machine for it".into(), epoch: None }));
        }
        assert!(k.turn_ends().is_empty(), "removed {removed}: not ready");
        k.w.pass(EVENT_COALESCE_MS);

        k.turn();
        let waiter = Waiter::Item { item: item.clone() };
        let command = match removed {
            true => Command::WaitRemove(WaitRemove { waiter, on: WaitOn::Item { item: venue.clone() } }),
            false => Command::WaitAdd(WaitAdd { retention_sources: Default::default(), waiter, on: WaitOn::Needs { of: Needs::Place { place: place.clone() } }, why: "it runs there".into(), stuck_after: None }),
        };
        k.w.ok(World::agent(&k.hive), command);
        let row = k.w.item(&item);
        assert!(row.stuck.is_none() && row.open_waits().next().is_none(), "removed {removed}: the premise: ready");
        assert!(k.hives(&item), "removed {removed}: that turn's to place");
        assert_eq!(k.turn_ends(), [LEFT_ONE], "removed {removed}");
    }
}

/// A filing of Hive's that joins an item takes it from no worker told of it
/// and about to start: that worker hands it on while the filer's turn runs.
#[test]
fn a_filing_that_joins_an_item_leaves_it_to_the_worker_told_of_it() {
    let mut k = Kit::new();
    let mut file = k.work("Draft the release notes");
    file.things = vec![about("press-kit")];
    let (item, _) = member_files(&mut k.w, file.clone());
    let worker = check_in_thread(&k.w, &k.launch).unwrap();
    assert_eq!(worker.origin.hub_scope(), Some(&ReactionScope::Item { item: item.clone() }), "the premise: its own worker, told");
    assert_eq!(k.placing(&item), Some(worker.id.clone()), "the premise");

    k.turn();
    assert_eq!(k.files(file), item, "the premise: joined");
    assert_eq!(k.placing(&item), Some(worker.id.clone()), "its worker's still");
    run(&mut k.w, &worker.id);
    k.hold(&worker.id, &item, false).unwrap();
    assert!(k.turn_ends().is_empty(), "never the filer's to answer for");
}

/// Nor from a check-in, or its outcome's worker, that is mid-turn or about to
/// start: it reserves nothing on the row, and may hold the item, or have it
/// wait on a hold, while the filer's turn runs.
#[test]
fn a_filing_that_joins_an_item_leaves_it_to_a_hidden_worker_at_work_over_it() {
    for (outcomes, started) in [(false, true), (true, true), (true, false)] {
        for waits in [false, true] {
            let case = format!("the outcome's worker: {outcomes}, mid-turn: {started}, set on a hold: {waits}");
            let mut k = Kit::new();
            let mut file = k.work("Draft the release notes");
            file.things = vec![about("press-kit")];
            let (item, _) = member_files(&mut k.w, file.clone());
            drain(&mut k.w, &k.launch);
            if outcomes {
                k.w.ok(k.w.member(), Command::OutcomePark(OutcomePark { outcome: k.outcome.clone(), wake: None }));
                k.w.pass(EVENT_COALESCE_MS);
                k.w.ok(k.w.member(), Command::OutcomeResume(OnOutcome { outcome: k.outcome.clone() }));
            } else {
                k.w.pass(10 * MINUTE);
                k.w.tick();
            }
            let scope = if outcomes { ReactionScope::Outcome { outcome: k.outcome.clone() } } else { ReactionScope::Project { project: k.launch.clone() } };
            let worker = check_ins(&k.w, &k.launch).into_iter().find(|t| t.state != ThreadState::Archived && t.origin.hub_scope() == Some(&scope)).unwrap_or_else(|| panic!("{case}: no worker")).id;
            if started {
                run(&mut k.w, &worker);
            }

            k.turn();
            assert_eq!(k.files(file), item, "{case}: the premise: joined");
            assert!(!k.hives(&item), "{case}: not the filer's");
            if !started {
                run(&mut k.w, &worker);
            }
            if waits {
                let hold = HoldSet { retention_sources: Default::default(), id: None, reason: "Until the vendor replies".into(), releases: Releases::Go { member: None }, items: vec![item.clone()] };
                k.w.ok(World::agent(&worker), Command::HoldSet(hold));
            } else {
                k.hold(&worker, &item, false).unwrap();
            }
            assert!(k.turn_ends().is_empty(), "{case}: never the filer's to answer for");
        }
    }
}

/// Nor from the hub: an item it starts itself once a slot frees starts then,
/// though a Hive turn that filed the same runs still.
#[test]
fn a_filing_that_joins_an_item_never_keeps_the_hub_from_starting_it() {
    let mut k = Kit::new();
    k.w.ok(k.w.member(), set_at_once(&k.workhorse, Some(1)));
    let worker = k.worker();
    let mut file = k.work("Draft the release notes");
    file.things = vec![about("press-kit")];
    file.auto_dispatch = Some(true);
    let (item, _) = member_files(&mut k.w, file.clone());
    assert!(k.w.item(&item).claim.is_none(), "the premise: no slot for it");

    k.turn();
    assert_eq!(k.files(file), item, "the premise: joined");
    end(&mut k.w, &worker, HowEnded::Completed);
    assert!(k.w.item(&item).claim.is_some(), "started as the slot freed");
    assert_eq!(thread_row(&k.w, &k.hive).state, ThreadState::Running, "the filer's turn runs still");
}

/// What a Hive turn files for a role with no room is no news as that turn
/// ends, as it is none when anyone else files it: nobody could start it. The
/// slot that frees in the role wakes Hive for it.
#[test]
fn a_hive_turn_leaving_an_item_for_a_full_role_wakes_hive_as_room_opens() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "The press kit");
    let workhorse = w.project_role(&launch, ProjectRole::Workhorse);
    let hive = w.hive(&launch);
    w.ok(w.member(), set_at_once(&workhorse, Some(1)));
    let worker = w.thread_in(&launch, &workhorse, "Worker");
    run(&mut w, &worker);

    run(&mut w, &hive);
    let (item, _) = filed(&mut w, World::agent(&hive), held_for(&outcome, "Draft the release notes", &workhorse));
    let ended = end(&mut w, &hive, HowEnded::Completed);
    assert!(events_of(&ended.events, EventKind::HiveTold).is_empty(), "{:?}", ended.events);
    assert_eq!(w.item(&item).placing, None, "the filer's no more");

    let ended = end(&mut w, &worker, HowEnded::Completed);
    let told = opened(&ended.events);
    assert_eq!(told.len(), 1, "{:?}", ended.events);
    assert!(told[0].detail["why"].as_str().unwrap().contains("1 ready, unclaimed item for it"), "{:?}", told[0]);
}

/// A claim let go of leaves the item ready: Hive is woken to place it
/// again, in that task's worker. Distinct tasks are never held behind it nor
/// behind a cooldown (HM-2): each filed just after opens its own, told where
/// its task stands. The project's schedule keeps its own check-in.
#[test]
fn a_released_claim_wakes_hive_and_distinct_tasks_never_wait() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "The press kit");
    let workhorse = w.project_role(&launch, ProjectRole::Workhorse);
    let hive = w.hive(&launch);
    let worker = w.thread(Some(&launch), "Worker");
    let (notes, _) = w.file(World::agent(&hive), held_for(&outcome, "Draft the release notes", &workhorse));
    w.claim(&worker, &notes, HOUR).unwrap();
    drain(&mut w, &launch);

    let released = w.ok(World::agent(&worker), Command::ItemRelease(ItemRelease { item: notes.clone(), note: Some("not mine".into()) }));
    let told = opened(&released.events);
    assert_eq!(told.len(), 1, "{:?}", released.events);
    assert_eq!(told[0].detail["why"], format!("Let go of, and nobody has it: Draft the release notes (`{notes}`)"));

    // The check-in runs and ends, placing nothing.
    let check_in = check_in_thread(&w, &launch).unwrap().id;
    run(&mut w, &check_in);
    let ended = end(&mut w, &check_in, HowEnded::Completed);
    assert_eq!(events_of(&ended.events, EventKind::ThreadArchived).len(), 1);
    assert!(opened(&ended.events).is_empty(), "a check-in's end never wakes another");

    // Distinct tasks just after: each opens its own worker at once, told
    // where its own task stands.
    w.pass(EVENT_COALESCE_MS / 2);
    for title in ["Shoot the photos", "Book the venue", "Print the menus"] {
        let (item, events) = member_files(&mut w, held_for(&outcome, title, &workhorse));
        assert_eq!(opened(&events).len(), 1, "{events:?}");
        let worker = check_in_thread(&w, &launch).unwrap();
        assert_eq!(worker.origin.hub_scope(), Some(&ReactionScope::Item { item: item.clone() }));
        let lines = told_lines(&worker);
        assert!(lines.iter().any(|l| l.starts_with(&format!("Task: {title} (`{item}`)"))), "{lines:?}");
        assert!(!lines.iter().any(|l| l.starts_with("Ready, unclaimed, with room:")), "{lines:?}");
    }
    assert!(!project_row(&w, &launch).dispatch_pending, "nothing waits for a check-in");
    // The schedule is the project's own: it opens beside the tasks' workers,
    // and names all that is ready.
    w.pass(10 * MINUTE);
    let events = w.tick();
    assert_eq!(checked_in(&events)[0].detail["opened"], true, "{events:?}");
    let check_in = project_row(&w, &launch).check_in.unwrap();
    let summary: String = thread_row(&w, &check_in).queued.iter().map(|m| m.text.clone()).collect::<Vec<_>>().join("\n");
    let summary = summary.lines().find(|l| l.starts_with("  Ready, unclaimed, placeable first, roles with room in turn: ")).unwrap().to_owned();
    for title in ["Draft the release notes", "Shoot the photos", "Book the venue", "Print the menus"] {
        assert!(summary.contains(title), "{summary}");
    }
}

/// A worker's turn ends and its role has room, with ready items for it (or
/// for any agent): Hive is woken to fill the slot. No room, nothing ready,
/// or only gated items: nobody.
#[test]
fn a_freed_slot_with_ready_work_wakes_hive() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "The press kit");
    let workhorse = w.project_role(&launch, ProjectRole::Workhorse);
    let hive = w.hive(&launch);
    w.ok(w.member(), set_at_once(&workhorse, Some(1)));
    let worker = w.thread(Some(&launch), "Worker");
    drain(&mut w, &launch);

    // Its turn ends with nothing ready: nobody.
    assert_eq!(w.hub(wants(&worker)).unwrap().output, Output::Started);
    assert!(opened(&end(&mut w, &worker, HowEnded::Completed).events).is_empty());

    // Only a gated item ready: nobody, again and again. Turns that end
    // cleanly, so it is the gate in the count that keeps Hive asleep (a
    // turn that failed holding nothing wakes nobody anyway).
    let mut gated = held_for(&outcome, "Publish the notes", &workhorse);
    gated.gate = vec!["outside".into()];
    w.file(World::agent(&hive), gated);
    for _ in 0..2 {
        assert_eq!(w.hub(wants(&worker)).unwrap().output, Output::Started);
        let ended = end(&mut w, &worker, HowEnded::Completed);
        assert!(opened(&ended.events).is_empty(), "{:?}", ended.events);
    }

    // An ungated one: a turn that failed holding nothing wakes nobody (a
    // harness failing at once would go round and round); a turn that ends
    // frees a slot that wakes Hive.
    let (photos, _) = w.file(World::agent(&hive), held_for(&outcome, "Shoot the photos", &workhorse));
    assert_eq!(w.hub(wants(&worker)).unwrap().output, Output::Started);
    assert!(opened(&end(&mut w, &worker, HowEnded::Failed).events).is_empty(), "failed, holding nothing");
    assert_eq!(w.hub(wants(&worker)).unwrap().output, Output::Started);
    let ended = end(&mut w, &worker, HowEnded::Completed);
    let told = opened(&ended.events);
    assert_eq!(told.len(), 1, "{:?}", ended.events);
    assert_eq!(told[0].detail["why"], "Room in `workhorse`: 1 ready, unclaimed item for it");
    let summary = told_lines(&check_in_thread(&w, &launch).unwrap()).join("\n");
    assert!(summary.contains(&photos.to_string()), "{summary}");

    // Another worker still runs: the role has no room, nobody is woken.
    drain(&mut w, &launch);
    w.pass(EVENT_COALESCE_MS);
    let second = w.thread(Some(&launch), "Second worker");
    assert_eq!(w.hub(wants(&second)).unwrap().output, Output::Started);
    let queued = w.hub(wants(&worker)).unwrap();
    assert!(matches!(queued.output, Output::Queued { .. }), "{:?}", queued.output);
    let ended = end(&mut w, &second, HowEnded::Completed);
    assert!(opened(&ended.events).is_empty(), "the queued worker takes the slot: {:?}", ended.events);

    // Archived, a worker frees its slot too.
    let archived = w.ok(w.member(), Command::ThreadArchive(OnThread { thread: worker.clone() }));
    assert_eq!(opened(&archived.events).len(), 1, "{:?}", archived.events);
}

/// A hidden check-in never keeps an outcome, and no discussion is opened to
/// keep one it proposes (HM-1): accepted there, it is kept by nobody. None
/// is handed to it, and a keeper archived is forgotten, never handed to a
/// check-in linked to it nor to a discussion opened for it.
#[test]
fn a_hidden_check_in_never_keeps_an_outcome() {
    let mut w = World::new();
    let (launch, _, _) = busy(&mut w, "Spring launch");
    w.pass(10 * MINUTE);
    w.tick();
    let check_in = check_in_thread(&w, &launch).unwrap().id;
    let threads = w.store.all::<Thread>().unwrap().len();
    let proposed = accepted(&mut w, &check_in, "The venue booked");
    let outcome = w.store.find::<Outcome>(proposed.as_str()).unwrap().unwrap();
    assert_eq!(outcome.keeper, None, "kept by nobody");
    assert_eq!(w.store.all::<Thread>().unwrap().len(), threads, "no discussion opened to keep it");
    assert!(thread_row(&w, &check_in).outcomes.contains(&proposed), "linked all the same");

    // Handed to it: refused.
    let refused = w.refused(
        w.member(),
        Command::OutcomeHandOver(OutcomeHandOver { outcome: proposed.clone(), to: check_in.clone(), why: "it knows".into() }),
    );
    assert!(matches!(refused, Rejected::Invalid { .. }), "{refused:?}");

    // Kept by a discussion that is then archived: forgotten, handed to no
    // thread, the check-in linked to it least of all.
    let keeper = w.discussion(&launch, "The venue");
    w.ok(
        w.member(),
        Command::OutcomeHandOver(OutcomeHandOver { outcome: proposed.clone(), to: keeper.clone(), why: "it books it".into() }),
    );
    let archived = w.ok(w.member(), Command::ThreadArchive(OnThread { thread: keeper.clone() }));
    let handed = events_of(&archived.events, EventKind::OutcomeHandedOver);
    assert_eq!(handed.len(), 1, "{:?}", archived.events);
    assert!(handed[0].detail["to"].is_null(), "{:?}", handed[0].detail);
    assert_eq!(w.store.find::<Outcome>(proposed.as_str()).unwrap().unwrap().keeper, None);
    assert!(events_of(&archived.events, EventKind::ThreadCreated).is_empty());
}

/// An unclaimed item made ready under an outcome with a keeper: Hive places
/// it in a check-in, not behind the keeper, which may be busy for hours.
#[test]
fn a_ready_item_under_a_kept_outcome_is_placed_in_a_check_in() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let keeper = w.discussion(&launch, "The press kit");
    let press = accepted(&mut w, &keeper, "Press kit ready");
    let workhorse = w.project_role(&launch, ProjectRole::Workhorse);
    let worker = w.thread(Some(&launch), "Worker");
    let (first, _) = w.file(World::agent(&keeper), held_for(&press, "Draft the release notes", &workhorse));
    w.claim(&worker, &first, HOUR).unwrap();
    let mut next = held_for(&press, "Send the release notes", &workhorse);
    next.waits_on = vec![waits_on_item(&first)];
    let (second, _) = w.file(World::agent(&keeper), next);
    drain(&mut w, &launch);
    // The keeper is busy with a turn of its own.
    assert_eq!(w.hub(wants(&keeper)).unwrap().output, Output::Started);

    let closed = w.close(&first, "drafted");
    let told = opened(&closed.events);
    assert_eq!(told.len(), 1, "{:?}", closed.events);
    let thread: ThreadId = told[0].detail["thread"].as_str().unwrap().parse().unwrap();
    assert_ne!(thread, keeper);
    assert!(thread_row(&w, &thread).origin.is_hidden_hub());
    assert!(whys(&thread_row(&w, &thread)).contains(&format!("Ready, and nobody has it: Send the release notes (`{second}`)")));
}

/// B67: a check-in is for a turn of Hive's own. A check-in thread the
/// member talks in holds no check-in back, and the next one is a fresh
/// thread: never steered into the member's turn (it would end it), nor
/// queued behind it.
#[test]
fn a_check_in_is_queued_and_never_steered_into_a_members_turn() {
    let mut w = World::new();
    let (launch, _, _) = busy(&mut w, "Spring launch");
    w.pass(10 * MINUTE);
    w.tick();
    let talk = check_in_thread(&w, &launch).expect("a check-in").id;
    drain(&mut w, &launch);
    w.ok(
        w.member(),
        Command::ThreadSend(ThreadText { thread: talk.clone(), text: "How is the launch going?".into(), mentions: Vec::new(), execution_target: None, draft: None }),
    );
    let started = w.hub(Command::HubTurnWanted(TurnWanted { thread: talk.clone(), person_waiting: true, move_up_only_if_queued: false }));
    assert_eq!(started.unwrap().output, Output::Started);
    assert_eq!(thread_row(&w, &talk).state, ThreadState::Running);

    w.pass(10 * MINUTE);
    let events = w.tick();
    let beat = checked_in(&events);
    assert!(beat[0].detail["coalesced"].is_null(), "{:?}", beat[0].detail);
    assert!(events_of(&events, EventKind::ThreadSteered).iter().all(|e| e.row.id != talk.as_str()), "not steered into the member's turn");
    let row = thread_row(&w, &talk);
    assert_eq!(row.state, ThreadState::Running);
    assert!(row.queued.iter().all(|m| !m.text.contains(CHECK_IN_LINE)), "nor queued behind it: {:?}", row.queued);
    let fresh = check_in_thread(&w, &launch).unwrap();
    assert_ne!(fresh.id, talk);
    assert_eq!(whys(&fresh), [CHECK_IN_LINE]);
}


/// A non-blocking ask the check-in raised.
fn raise(w: &mut World, by: &ThreadId, title: &str) -> AskId {
    let mut part = PartKind::Approve.example();
    part["id"] = "p1".into();
    made(&w.ok(
        World::agent(by),
        Command::AskRaise(AskRaise {
            deliverables: Vec::new(),
            retention_sources: Default::default(),
            kept_media: Vec::new(),
            project: None,
            id: None,
            item: None,
            thread: Some(by.clone()),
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
        }),
    ))
}

fn yes(ask: &AskId) -> Command {
    Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.clone(), part: "p1".into(), value: AnswerValue::Yes, through: "the app".into(), note: String::new(), expect_rev: None })
}

/// A check-in that raised an ask, even one that blocks nothing, stays until
/// it is answered: the answer reaches it, and it goes once the turn that
/// takes the answer ends with nothing else open.
#[test]
fn a_check_in_that_asked_stays_until_its_answer_is_taken() {
    let mut w = World::new();
    let (launch, _, _) = busy(&mut w, "Spring launch");
    w.pass(10 * MINUTE);
    w.tick();
    let check_in = check_in_thread(&w, &launch).unwrap().id;
    run(&mut w, &check_in);
    let ask = raise(&mut w, &check_in, "Publish the release notes?");
    let ended = end(&mut w, &check_in, HowEnded::Completed);
    assert!(events_of(&ended.events, EventKind::ThreadArchived).is_empty(), "its ask is open");
    assert_eq!(thread_row(&w, &check_in).state, ThreadState::Warm);

    w.ok(w.member(), yes(&ask));
    let told = thread_row(&w, &check_in);
    assert!(told.queued.iter().any(|m| m.text.contains("Publish the release notes?")), "the answer reaches it: {:?}", told.queued);
    run(&mut w, &check_in);
    let ended = end(&mut w, &check_in, HowEnded::Completed);
    assert_eq!(events_of(&ended.events, EventKind::ThreadArchived).len(), 1, "answered and taken: it goes");
}

/// A board watch or a wake a check-in left keeps it: what they bring must
/// have somewhere to go.
#[test]
fn a_watch_or_a_wake_keeps_a_check_in() {
    let mut w = World::new();
    let (launch, _, _) = busy(&mut w, "Spring launch");
    w.pass(10 * MINUTE);
    w.tick();
    let watching = check_in_thread(&w, &launch).unwrap().id;
    run(&mut w, &watching);
    w.ok(
        World::agent(&watching),
        Command::BoardWatch(BoardWatchArgs { scope: Some("*".into()), on: vec![WatchOn::Post], ..BoardWatchArgs::default() }),
    );
    let ended = end(&mut w, &watching, HowEnded::Completed);
    assert!(events_of(&ended.events, EventKind::ThreadArchived).is_empty(), "it watches the board");

    w.pass(10 * MINUTE);
    w.tick();
    let waking = check_in_thread(&w, &launch).unwrap().id;
    assert_ne!(waking, watching);
    run(&mut w, &waking);
    w.ok(
        World::agent(&waking),
        Command::WakeSet(WakeSet { id: None, target: WakeTarget::Thread { thread: waking.clone() }, due_at: Some(w.now + HOUR), event: None }),
    );
    let ended = end(&mut w, &waking, HowEnded::Completed);
    assert!(events_of(&ended.events, EventKind::ThreadArchived).is_empty(), "a wake is due for it");
}

/// An answer for a check-in archived meanwhile is never dropped: a fresh
/// check-in takes it.
#[test]
fn an_answer_for_an_archived_check_in_opens_a_fresh_one() {
    let mut w = World::new();
    let (launch, _, _) = busy(&mut w, "Spring launch");
    w.pass(10 * MINUTE);
    w.tick();
    let check_in = check_in_thread(&w, &launch).unwrap().id;
    run(&mut w, &check_in);
    let ask = raise(&mut w, &check_in, "Book the bigger venue?");
    end(&mut w, &check_in, HowEnded::Completed);
    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: check_in.clone() }));
    assert_eq!(thread_row(&w, &check_in).state, ThreadState::Archived);

    let answered = w.ok(w.member(), yes(&ask));
    assert_eq!(events_of(&answered.events, EventKind::ThreadCreated).len(), 1, "{:?}", answered.events);
    let fresh = check_in_thread(&w, &launch).expect("a fresh check-in");
    assert_ne!(fresh.id, check_in);
    let lines = told_lines(&fresh);
    assert!(
        lines.iter().any(|l| l.starts_with("An answer came for an earlier check-in") && l.contains("Book the bigger venue?")),
        "{lines:?}"
    );
}

/// Work for the project as a whole (more room in a role) that came while
/// its check-in ran, or within the cooldown after one, gets one check-in of
/// its own as soon as the cooldown is past, not at the next scheduled one;
/// and that one going wakes nobody again. A task filed meanwhile is never
/// held back by it (HM-2): its own worker opens at once.
#[test]
fn work_that_came_while_hive_was_busy_gets_one_check_in_after() {
    let mut w = World::new();
    let (launch, outcome, workhorse) = busy(&mut w, "Spring launch");
    w.ok(w.member(), set_at_once(&workhorse, Some(1)));
    w.pass(10 * MINUTE);
    w.tick();
    let first = project_row(&w, &launch).check_in.unwrap();
    run(&mut w, &first);

    // A task filed while it runs: its own worker, at once, nothing marked.
    let (photos, events) = member_files(&mut w, held_for(&outcome, "Shoot the photos", &workhorse));
    assert_eq!(opened(&events).len(), 1, "{events:?}");
    assert_eq!(opened(&events)[0].detail["scope"], serde_json::json!({ "kind": "item", "item": photos.to_string() }));
    assert!(!project_row(&w, &launch).dispatch_pending);
    // More room in a role while it runs is the project's: nothing opened
    // now, the project marked.
    let raised = w.ok(w.member(), set_at_once(&workhorse, Some(4)));
    assert!(opened(&raised.events).is_empty(), "{:?}", raised.events);
    assert!(project_row(&w, &launch).dispatch_pending);
    let ended = end(&mut w, &first, HowEnded::Completed);
    assert_eq!(events_of(&ended.events, EventKind::ThreadArchived).len(), 1);
    assert!(events_of(&ended.events, EventKind::ThreadCreated).is_empty(), "its end opens nothing");
    assert!(events_of(&w.tick(), EventKind::ThreadCreated).is_empty(), "not within the cooldown");

    // Past the cooldown: one, at once.
    w.pass(EVENT_COALESCE_MS);
    let tick = w.tick();
    assert_eq!(opened(&tick).len(), 1, "{tick:?}");
    let trailing = thread_row(&w, &project_row(&w, &launch).check_in.unwrap());
    assert_ne!(trailing.id, first);
    assert!(whys(&trailing).contains(&"Work came while a check-in ran or just after one".to_owned()), "{:?}", told_lines(&trailing));
    assert!(!project_row(&w, &launch).dispatch_pending);
    run(&mut w, &trailing.id);
    end(&mut w, &trailing.id, HowEnded::Completed);

    // More room within the cooldown after it: the same, once.
    w.pass(EVENT_COALESCE_MS / 3);
    let raised = w.ok(w.member(), set_at_once(&workhorse, Some(6)));
    assert!(opened(&raised.events).is_empty());
    assert!(project_row(&w, &launch).dispatch_pending);
    w.pass(EVENT_COALESCE_MS);
    assert_eq!(opened(&w.tick()).len(), 1);
    let again = project_row(&w, &launch).check_in.unwrap();
    run(&mut w, &again);
    end(&mut w, &again, HowEnded::Completed);

    // Nothing came meanwhile: no more, however many ticks (the schedule,
    // due by then, turned off).
    w.ok(w.member(), set_check_in(&launch, Some(0)));
    for _ in 0..4 {
        w.pass(EVENT_COALESCE_MS);
        assert!(events_of(&w.tick(), EventKind::ThreadCreated).is_empty());
    }
}

/// A coordinator that began as the old, visible check-in is a discussion
/// like any other: never archived or skipped as a check-in, and a turn of
/// it that leaves what it filed unplaced wakes a check-in.
#[test]
fn a_coordinator_named_like_the_old_check_in_is_no_check_in() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "The press kit");
    let workhorse = w.project_role(&launch, ProjectRole::Workhorse);
    let mut create = new_thread(Some(&launch), CHECK_IN);
    create.origin = Some(ThreadOrigin::Hub { why: CHECK_IN.into(), hidden: false, scope: None });
    let coordinator: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
    drain(&mut w, &launch);
    assert!(!thread_row(&w, &coordinator).origin.is_hidden_hub());

    run(&mut w, &coordinator);
    w.file(World::agent(&coordinator), held_for(&outcome, "Draft the release notes", &workhorse));
    let ended = end(&mut w, &coordinator, HowEnded::Completed);
    assert!(events_of(&ended.events, EventKind::ThreadArchived).is_empty(), "never archived as a check-in");
    let told = opened(&ended.events);
    assert_eq!(told.len(), 1, "{:?}", ended.events);
    assert_eq!(told[0].detail["why"], "A Hive turn ended leaving 1 item it filed unplaced");
    assert_eq!(thread_row(&w, &coordinator).state, ThreadState::Warm);
}

/// A worker a check-in started asks a question: it goes to a hidden
/// check-in, never to the discussion that keeps the outcome its item is
/// under nor to a new discussion (HM-1).
#[test]
fn a_question_from_a_worker_a_check_in_started_goes_to_a_check_in() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let keeper = w.discussion(&launch, "The press kit");
    let press = accepted(&mut w, &keeper, "Press kit ready");
    let workhorse = w.project_role(&launch, ProjectRole::Workhorse);
    let (notes, _) = w.file(World::agent(&keeper), held_for(&press, "Draft the release notes", &workhorse));
    drain(&mut w, &launch);
    w.pass(10 * MINUTE);
    w.tick();
    let check_in = check_in_thread(&w, &launch).unwrap().id;
    let mut worker = new_thread(Some(&launch), "Notes");
    worker.role = Some(workhorse.clone());
    let worker: ThreadId = made(&w.ok(World::agent(&check_in), Command::ThreadCreate(worker)));
    w.claim(&worker, &notes, HOUR).unwrap();

    let mut part = PartKind::Text.example();
    part["id"] = "p1".into();
    let asked: AskId = made(&w.ok(
        World::agent(&worker),
        Command::AskRaise(AskRaise {
            deliverables: Vec::new(),
            retention_sources: Default::default(),
            kept_media: Vec::new(),
            project: None,
            id: None,
            item: None,
            thread: Some(worker.clone()),
            to: None,
            title: "Which tone for the notes?".into(),
            attachments: Vec::new(),
            blocking: false,
            gate: None,
            gates: Vec::new(),
            parts: vec![serde_json::from_value(part).unwrap()],
            together: false,
            brief: pill_proto::Brief { context: "A thread asks so its work can go on: this ask is a test fixture.".into(), ..Default::default() },
            blocks: Vec::new(),
        }),
    ));
    let hive = w.ask(&asked).for_hive.expect("Hive takes it");
    assert_ne!(hive, keeper, "never the discussion");
    assert!(thread_row(&w, &hive).origin.is_hidden_hub());
    assert!(
        !thread_row(&w, &keeper).queued.iter().any(|m| m.text.contains("A question from")),
        "the discussion is told nothing"
    );
    let discussions = w
        .store
        .all::<Thread>()
        .unwrap()
        .into_iter()
        .filter(|t| matches!(&t.origin, ThreadOrigin::Hub { why, hidden: false, .. } if why.starts_with("A question from ")))
        .count();
    assert_eq!(discussions, 0, "no new discussion opened for it");
}

/// A board task seeded in a project, as a member seeds it.
fn seed_task(w: &mut World, project: &ProjectId, text: &str) -> u64 {
    seed_after(w, project, text, &[])
}

/// A board task seeded in a project that needs others completed first.
fn seed_after(w: &mut World, project: &ProjectId, text: &str, needs: &[u64]) -> u64 {
    let applied = w.ok(
        w.member(),
        Command::BoardTaskCreate(BoardTaskCreate {
            id: None,
            project: Some(project.clone()),
            channel: "dev/hub".into(),
            task: BoardTaskSpec { text: text.into(), needs: needs.iter().map(|n| (*n).into()).collect(), ..BoardTaskSpec::default() },
            retention_sources: Vec::new(),
        }),
    );
    match applied.output {
        Output::Board { board } => board.seq.expect("a seq"),
        other => panic!("not a board result: {other:?}"),
    }
}

/// Ten minutes pass, `times` over: no check-in is opened or counted, and
/// nothing is written for the project.
fn stays_quiet(w: &mut World, project: &ProjectId, times: usize) {
    let before = project_row(w, project);
    let opened = check_ins(w, project).len();
    for _ in 0..times {
        w.pass(10 * MINUTE);
        let events = w.tick();
        assert!(checked_in(&events).is_empty(), "{events:?}");
        assert!(events_of(&events, EventKind::ThreadCreated).is_empty(), "{events:?}");
    }
    assert_eq!(check_ins(w, project).len(), opened, "no check-in opened");
    assert_eq!(project_row(w, project).rev, before.rev, "nothing written for it");
}

/// The board task a thread claims next, its claim's grant.
fn claim_next(w: &mut World, worker: &ThreadId) -> ClaimGrant {
    match w.ok(World::agent(worker), Command::BoardTaskClaim(BoardTaskClaim { ready: Some("*".into()), ..BoardTaskClaim::default() })).output {
        Output::Board { board } => board.claim.expect("a claim"),
        other => panic!("not a board result: {other:?}"),
    }
}

/// The fence a claim's grant holds its task with.
fn fenced(grant: &ClaimGrant) -> BoardFence {
    BoardFence { seq: grant.seq, epoch: Some(grant.epoch), token: Some(grant.token.clone()), ..BoardFence::default() }
}

/// A board task the member cancels.
fn cancel_task(w: &mut World, project: &ProjectId, seq: u64) {
    w.ok(w.member(), Command::BoardTaskCancel(BoardTaskSettle { project: Some(project.clone()), seq, reason: None, retention_sources: Vec::new() }));
}

/// The check-in opened on this tick, its turn run and ended cleanly so it
/// is archived and holds nothing back.
fn checked_in_once(w: &mut World, project: &ProjectId) {
    w.pass(10 * MINUTE);
    let events = w.tick();
    let beat = checked_in(&events);
    assert_eq!(beat.len(), 1, "{events:?}");
    assert_eq!(beat[0].detail["opened"], true, "{:?}", beat[0].detail);
    let thread = check_in_thread(w, project).expect("a check-in is opened");
    assert_eq!(whys(&thread), [CHECK_IN_LINE]);
    run(w, &thread.id);
    let ended = end(w, &thread.id, HowEnded::Completed);
    assert_eq!(events_of(&ended.events, EventKind::ThreadArchived).len(), 1, "{:?}", ended.events);
}

/// A board task Hive could move is open work for its manager: with no item
/// claimed or ready, an open task still wakes the scheduled check-in. One
/// blocked for a member is the member's, as an item the member holds is;
/// once settled (canceled, completed) the project is quiet again and costs
/// nothing.
#[test]
fn an_open_board_task_wakes_the_check_in_until_it_is_settled() {
    let mut w = World::new();
    let board = w.project("Board work");
    let worker = w.thread(Some(&board), "Release");
    drain(&mut w, &board);
    stays_quiet(&mut w, &board, 2);

    // Ready: Hive's to place.
    let ready = seed_task(&mut w, &board, "Write the changelog");
    drain(&mut w, &board);
    checked_in_once(&mut w, &board);
    // Canceled: settled, nothing left.
    w.ok(w.member(), Command::BoardTaskCancel(BoardTaskSettle { project: Some(board.clone()), seq: ready, reason: None, retention_sources: Vec::new() }));
    drain(&mut w, &board);
    stays_quiet(&mut w, &board, 3);

    // Claimed: Hive's to chase if it stalls.
    let shipped = seed_task(&mut w, &board, "Promote the build");
    drain(&mut w, &board);
    let grant = match w.ok(World::agent(&worker), Command::BoardTaskClaim(BoardTaskClaim { ready: Some("*".into()), ..BoardTaskClaim::default() })).output {
        Output::Board { board } => board.claim.expect("a claim"),
        other => panic!("not a board result: {other:?}"),
    };
    assert_eq!(grant.seq, shipped);
    drain(&mut w, &board);
    checked_in_once(&mut w, &board);
    // Blocked for a member: the member's, not Hive's.
    let fence = BoardFence { seq: shipped, epoch: Some(grant.epoch), token: Some(grant.token.clone()), ..BoardFence::default() };
    w.ok(World::agent(&worker), Command::BoardTaskBlock(BoardFence { text: Some("needs a yes".into()), kind: Some(HoldKind::AwaitingApproval), ..fence }));
    drain(&mut w, &board);
    stays_quiet(&mut w, &board, 3);
    // Unblocked, ready again: open work; completed, quiet.
    w.ok(w.member(), Command::BoardTaskUnblock(BoardTaskSettle { project: Some(board.clone()), seq: shipped, reason: None, retention_sources: Vec::new() }));
    drain(&mut w, &board);
    checked_in_once(&mut w, &board);
    let grant = match w.ok(World::agent(&worker), Command::BoardTaskClaim(BoardTaskClaim { ready: Some("*".into()), ..BoardTaskClaim::default() })).output {
        Output::Board { board } => board.claim.expect("a claim"),
        other => panic!("not a board result: {other:?}"),
    };
    w.ok(
        World::agent(&worker),
        Command::BoardTaskComplete(BoardFence { seq: shipped, epoch: Some(grant.epoch), token: Some(grant.token.clone()), ..BoardFence::default() }),
    );
    drain(&mut w, &board);
    stays_quiet(&mut w, &board, 3);
}

/// An ask a thread raised to Hive is Hive's to answer: with nothing else
/// open, it wakes the scheduled check-in, and once answered the project is
/// quiet again and costs nothing.
#[test]
fn an_open_ask_for_hive_wakes_the_check_in_until_it_is_answered() {
    let mut w = World::new();
    let asks = w.project("Asks");
    let keeper = w.discussion(&asks, "The press kit");
    let workhorse = w.project_role(&asks, ProjectRole::Workhorse);
    let mut worker = new_thread(Some(&asks), "Notes");
    worker.role = Some(workhorse);
    let worker: ThreadId = made(&w.ok(World::agent(&keeper), Command::ThreadCreate(worker)));
    drain(&mut w, &asks);
    stays_quiet(&mut w, &asks, 2);

    let asked = raise(&mut w, &worker, "Which tone for the notes?");
    assert!(w.ask(&asked).for_hive.is_some(), "raised to Hive");
    drain(&mut w, &asks);
    checked_in_once(&mut w, &asks);
    checked_in_once(&mut w, &asks);

    w.ok(World::agent(&keeper), yes(&asked));
    assert_eq!(w.ask(&asked).state, AskState::Answered);
    drain(&mut w, &asks);
    stays_quiet(&mut w, &asks, 3);

    // Withdrawn, it no longer counts either.
    let again = raise(&mut w, &worker, "And the length?");
    assert!(w.ask(&again).for_hive.is_some(), "raised to Hive");
    drain(&mut w, &asks);
    checked_in_once(&mut w, &asks);
    w.ok(World::agent(&worker), Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask: again.clone(), note: String::new() }));
    assert_eq!(w.ask(&again).state, AskState::Withdrawn);
    drain(&mut w, &asks);
    stays_quiet(&mut w, &asks, 3);

    // An ask to the member is the member's: the project stays quiet.
    let mut part = PartKind::Approve.example();
    part["id"] = "p1".into();
    let theirs: AskId = made(&w.ok(
        World::agent(&worker),
        Command::AskRaise(AskRaise {
            deliverables: Vec::new(),
            retention_sources: Default::default(),
            kept_media: Vec::new(),
            project: None,
            id: None,
            item: None,
            thread: Some(worker.clone()),
            to: Some(w.owner.clone()),
            title: "May the notes name the venue?".into(),
            attachments: Vec::new(),
            blocking: false,
            gate: None,
            gates: Vec::new(),
            parts: vec![serde_json::from_value(part).unwrap()],
            together: false,
            brief: pill_proto::Brief { context: "A thread asks so its work can go on: this ask is a test fixture.".into(), ..Default::default() },
            blocks: Vec::new(),
        }),
    ));
    assert!(w.ask(&theirs).for_hive.is_none(), "the member's, not Hive's");
    assert_eq!(w.ask(&theirs).state, AskState::Open);
    drain(&mut w, &asks);
    stays_quiet(&mut w, &asks, 3);
}

/// A board task waiting on another counts only when stranded: waiting on
/// one blocked for a member is the member's wait, and the project stays
/// quiet; waiting on one that failed or was canceled, it will never be
/// ready by itself, so Hive is checked in with until it is re-planned
/// (here canceled). A failed task alone is settled and counts for nothing.
#[test]
fn a_waiting_board_task_counts_only_when_stranded() {
    let mut w = World::new();
    let board = w.project("Board work");
    let worker = w.thread(Some(&board), "Release");
    drain(&mut w, &board);
    stays_quiet(&mut w, &board, 1);

    // A blocked for a member, B waiting on it: quiet.
    let a = seed_task(&mut w, &board, "Promote the build");
    let grant = claim_next(&mut w, &worker);
    assert_eq!(grant.seq, a);
    w.ok(World::agent(&worker), Command::BoardTaskBlock(BoardFence { text: Some("needs a yes".into()), kind: Some(HoldKind::AwaitingApproval), ..fenced(&grant) }));
    let b = seed_after(&mut w, &board, "Announce the build", &[a]);
    assert_eq!(w.store.board_post(&board, b).unwrap().unwrap().task.unwrap().state, TaskState::Waiting);
    drain(&mut w, &board);
    stays_quiet(&mut w, &board, 3);

    // A canceled: B is stranded, and Hive is checked in with until B goes.
    cancel_task(&mut w, &board, a);
    assert_eq!(w.store.board_post(&board, b).unwrap().unwrap().task.unwrap().state, TaskState::Waiting, "a canceled need readies nothing");
    drain(&mut w, &board);
    checked_in_once(&mut w, &board);
    checked_in_once(&mut w, &board);
    cancel_task(&mut w, &board, b);
    drain(&mut w, &board);
    stays_quiet(&mut w, &board, 3);

    // C failed: settled, quiet. D waiting on it: stranded, until canceled.
    let c = seed_task(&mut w, &board, "Run the soak test");
    let grant = claim_next(&mut w, &worker);
    assert_eq!(grant.seq, c);
    w.ok(World::agent(&worker), Command::BoardTaskFail(BoardFence { text: Some("flaky".into()), ..fenced(&grant) }));
    assert_eq!(w.store.board_post(&board, c).unwrap().unwrap().task.unwrap().state, TaskState::Failed);
    drain(&mut w, &board);
    stays_quiet(&mut w, &board, 3);
    let d = seed_after(&mut w, &board, "Publish the soak numbers", &[c]);
    drain(&mut w, &board);
    checked_in_once(&mut w, &board);
    cancel_task(&mut w, &board, d);
    drain(&mut w, &board);
    stays_quiet(&mut w, &board, 3);
}

/// An upload for a check-in archived meanwhile: the fresh check-in that
/// takes the answer is handed the files too.
#[test]
fn an_upload_for_an_archived_check_in_hands_the_fresh_one_the_files() {
    upload_for_an_archived_check_in(false);
}

/// The same, answered in a batch (`ask.answer_many`).
#[test]
fn a_batch_upload_for_an_archived_check_in_hands_the_fresh_one_the_files() {
    upload_for_an_archived_check_in(true);
}

fn upload_for_an_archived_check_in(batch: bool) {
    let mut w = World::new();
    let (launch, _, _) = busy(&mut w, "Spring launch");
    w.pass(10 * MINUTE);
    w.tick();
    let check_in = check_in_thread(&w, &launch).unwrap().id;
    run(&mut w, &check_in);
    let part: NewPart = serde_json::from_value(serde_json::json!({"id": "p1", "kind": "file", "question": "Upload the venue contract"})).unwrap();
    let ask: AskId = made(&w.ok(
        World::agent(&check_in),
        Command::AskRaise(AskRaise {
            deliverables: Vec::new(),
            retention_sources: Default::default(),
            kept_media: Vec::new(),
            project: None,
            id: None,
            item: None,
            thread: Some(check_in.clone()),
            to: None,
            title: "The venue contract".into(),
            attachments: Vec::new(),
            blocking: false,
            gate: None,
            gates: Vec::new(),
            parts: vec![part],
            together: false,
            brief: pill_proto::Brief { context: "A thread asks so its work can go on: this ask is a test fixture.".into(), ..Default::default() },
            blocks: Vec::new(),
        }),
    ));
    end(&mut w, &check_in, HowEnded::Completed);
    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: check_in.clone() }));
    let contract = AttachmentMeta { pages: None, encrypted: false,
        id: "att_01ARZ3NDEKTSV4RRFFQ69G5FC3".parse().unwrap(),
        sha256: "cd".repeat(32),
        size: 4_096,
        mime: "application/pdf".into(),
        declared_mime: None,
        name: "contract.pdf".into(),
        class: AttachmentClass::Pdf,
        dims: None,
        runs_at: None,
        path: "attachments/contract.pdf".into(),
        derivatives: Vec::new(),
    };
    let value = AnswerValue::Files { files: vec![contract.id.clone()], stored: vec![StoredFile::from(&contract)] };
    let answer = if batch {
        Command::AskAnswerMany(AskAnswerMany { retention_sources: Default::default(), kept_files: vec![contract.clone()], answers: vec![OneAnswer { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), ask, part: "p1".into(), value, note: String::new(), expect_rev: None }], through: "the app".into() })
    } else {
        Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: vec![contract.clone()], ask, part: "p1".into(), value, through: "the app".into(), note: String::new(), expect_rev: None })
    };
    w.ok(w.member(), answer);
    let fresh = check_in_thread(&w, &launch).expect("a fresh check-in");
    assert_ne!(fresh.id, check_in);
    let first = fresh.queued.iter().find(|m| m.text.contains("An answer came for an earlier check-in")).expect("told of the answer");
    assert!(first.text.contains("contract.pdf (application/pdf, 4 KB)"), "{}", first.text);
    assert_eq!(first.attachments, vec![contract]);
}

// ------------------------------------------- inactivity, failed routines, ready outcomes

/// The inactivity switch alone, as the Settings screen sends it.
fn set_skip(project: &ProjectId, skip: bool) -> Command {
    Command::ProjectSetHiveHeartbeat(ProjectSetHiveHeartbeat { project: project.clone(), minutes: None, skip_when_inactive: Some(skip) })
}

/// A project routine on a weekly schedule: it runs only when the hub says.
fn weekly_routine(w: &mut World, project: &ProjectId, name: &str) -> RoutineId {
    let id: RoutineId = made(&w.ok(
        w.member(),
        Command::RoutineCreate(RoutineCreate {
            id: None,
            scope: Scope::Project { project: project.clone() },
            name: name.into(),
            note: String::new(),
            reads: None,
            when: RoutineWhen::Every { interval: 7 * 24 * HOUR },
            does: RoutineDoes::Turn { text: "Sync.".into(), thread: None, role: None, to: RoutineTarget::NewThread, model: None, harness: None, effort: None, speed: None },
            settings: RoutineSettings::default(),
            gate: None,
        }),
    ));
    let row = w.store.find::<Routine>(id.as_str()).unwrap().unwrap();
    assert_eq!(row.state, RoutineState::On, "the member's own routine is on");
    id
}

/// The hub runs a routine once, and it ends as said.
fn routine_ran(w: &mut World, routine: &RoutineId, result: RunResult, error: Option<&str>) {
    let run: RunId = made(&w.hub(Command::HubRunStarted(RunStart { id: None, routine: routine.clone(), asked: false, cause: None })).unwrap());
    w.hub(Command::HubRunEnded(RunEnd {
        run,
        result,
        counts: RunCounts::default(),
        summary: String::new(),
        error: error.map(str::to_owned),
        items: Vec::new(),
        position: None,
    }))
    .unwrap();
}

/// The project's check-in this tick opened: its whole text (the digest
/// and its line), then its turn run and ended cleanly, so it is archived.
fn opens_and_settles(w: &mut World, project: &ProjectId) -> String {
    let events = w.tick();
    let beat = checked_in(&events);
    assert_eq!(beat.len(), 1, "{events:?}");
    assert_eq!(beat[0].detail["opened"], true, "{:?}", beat[0].detail);
    let id: ThreadId = serde_json::from_value(beat[0].detail["thread"].clone()).unwrap();
    let thread = thread_row(w, &id);
    assert_eq!(thread.project.as_ref(), Some(project));
    assert_eq!(after_digest(&thread), [CHECK_IN_LINE]);
    let text = thread.queued.iter().map(|m| m.text.clone()).collect::<Vec<_>>().join("\n");
    run(w, &id);
    let ended = end(w, &id, HowEnded::Completed);
    assert_eq!(events_of(&ended.events, EventKind::ThreadArchived).len(), 1, "{:?}", ended.events);
    drain(w, project);
    text
}

/// "Disable when inactive" is on by default: a project with nothing going
/// on is passed over at no cost. Turned off alone (as the Settings toggle
/// sends it) the interval and its count stay, and a check-in already due
/// comes at once and every interval after, inactive or not. Minutes alone
/// leave the switch as it is; the same again changes nothing.
#[test]
fn disable_when_inactive_is_on_by_default_and_off_checks_in_every_interval() {
    let mut w = World::new();
    let quiet = w.project("Quiet");
    w.outcome(&quiet, "Someday");
    let made_row = project_row(&w, &quiet);
    assert!(made_row.settings.hive_check_in_skip_when_inactive, "on by default");
    assert!(serde_json::to_value(&made_row.settings).unwrap().get("hive_check_in_skip_when_inactive").is_none(), "the default is not written");
    stays_quiet(&mut w, &quiet, 3);

    let set = w.ok(w.member(), set_skip(&quiet, false));
    assert_eq!(set.output, Output::Done);
    let set_events = events_of(&set.events, EventKind::ProjectHiveHeartbeatSet);
    let detail = &set_events[0].detail;
    assert_eq!((detail["minutes"].clone(), detail["skip_when_inactive"].clone()), (serde_json::Value::Null, serde_json::json!(false)));
    let row = project_row(&w, &quiet);
    assert!(!row.settings.hive_check_in_skip_when_inactive);
    assert_eq!(row.settings.hive_heartbeat_mins, None, "the interval stays");
    assert_eq!(row.hive_beat_at, made_row.hive_beat_at, "the count is not started again");
    assert!(matches!(w.ok(w.member(), set_skip(&quiet, false)).output, Output::Skipped { .. }));

    // Due already: at once, then every ten minutes, with nothing open.
    opens_and_settles(&mut w, &quiet);
    for _ in 0..2 {
        w.pass(10 * MINUTE);
        opens_and_settles(&mut w, &quiet);
    }

    // Minutes alone keep the switch off; the switch alone keeps the minutes.
    w.ok(w.member(), set_check_in(&quiet, Some(30)));
    let row = project_row(&w, &quiet);
    assert_eq!((row.settings.hive_heartbeat_mins, row.settings.hive_check_in_skip_when_inactive), (Some(30), false));
    let at = row.hive_beat_at;
    w.ok(w.member(), set_skip(&quiet, true));
    let row = project_row(&w, &quiet);
    assert_eq!((row.settings.hive_heartbeat_mins, row.settings.hive_check_in_skip_when_inactive), (Some(30), true));
    assert_eq!(row.hive_beat_at, at);
    // Both at once, atomically; neither given still means the default
    // interval, the switch as it is.
    w.ok(w.member(), Command::ProjectSetHiveHeartbeat(ProjectSetHiveHeartbeat { project: quiet.clone(), minutes: Some(60), skip_when_inactive: Some(false) }));
    let row = project_row(&w, &quiet);
    assert_eq!((row.settings.hive_heartbeat_mins, row.settings.hive_check_in_skip_when_inactive), (Some(60), false));
    w.ok(w.member(), set_check_in(&quiet, None));
    let row = project_row(&w, &quiet);
    assert_eq!((row.settings.hive_heartbeat_mins, row.settings.hive_check_in_skip_when_inactive), (None, false));
    // The command and its tool take the switch.
    let specs = registry();
    for name in ["project.set_hive_heartbeat", "wiki.review_schedule_set"] {
        let spec = specs.iter().find(|s| s.name == name).unwrap();
        assert!(spec.args.to_string().contains("skip_when_inactive"), "{name}");
    }
}

/// A routine that ran or failed is activity: the next check-in comes and
/// its digest names the failing routine with its error. With nothing more,
/// the project is passed over again. A routine running now, or its run
/// ending, counts too.
#[test]
fn a_routine_that_ran_wakes_the_check_in_and_a_failing_one_is_in_its_digest() {
    let mut w = World::new();
    let quiet = w.project("Quiet");
    w.outcome(&quiet, "Someday");
    let nightly = weekly_routine(&mut w, &quiet, "Nightly sync");
    stays_quiet(&mut w, &quiet, 1);

    w.pass(MINUTE);
    routine_ran(&mut w, &nightly, RunResult::Failed, Some("the API said 502"));
    w.pass(9 * MINUTE);
    let text = opens_and_settles(&mut w, &quiet);
    assert!(
        text.contains(&format!("  Failed routines: Nightly sync `{nightly}` (on, 1 failed in a row, last ran 9m00s ago): the API said 502")),
        "{text}"
    );
    assert!(!text.contains("Outcomes ready to close"), "an empty outcome is not ready: {text}");
    stays_quiet(&mut w, &quiet, 2);

    // A run going now, then its end after the check-in: each wakes it once.
    w.pass(5 * MINUTE);
    let run: RunId = made(&w.hub(Command::HubRunStarted(RunStart { id: None, routine: nightly.clone(), asked: false, cause: None })).unwrap());
    w.pass(5 * MINUTE);
    opens_and_settles(&mut w, &quiet);
    w.pass(MINUTE);
    w.hub(Command::HubRunEnded(RunEnd { run, result: RunResult::Ok, counts: RunCounts::default(), summary: String::new(), error: None, items: Vec::new(), position: None }))
        .unwrap();
    w.pass(9 * MINUTE);
    let text = opens_and_settles(&mut w, &quiet);
    assert!(!text.contains("Failed routines"), "it ran cleanly: {text}");
    stays_quiet(&mut w, &quiet, 1);
}

/// An outcome comes ready to close (its last item settled): Hive is woken
/// once to close it, and the digest names it; a new, empty outcome is not
/// ready. Left open (the owner deciding), it wakes nothing more.
#[test]
fn an_outcome_ready_to_close_wakes_the_check_in_once() {
    let mut w = World::new();
    let quiet = w.project("Quiet");
    let kit = w.outcome(&quiet, "The press kit");
    w.outcome(&quiet, "Someday");
    let mut theirs = item_under(&kit, "Proof the kit");
    theirs.holder = Some(Holder::Member { member: w.owner.clone() });
    let (proof, _) = w.file(w.member(), theirs);
    drain(&mut w, &quiet);
    stays_quiet(&mut w, &quiet, 1);

    w.pass(MINUTE);
    w.close(&proof, "Proofed.");
    drain(&mut w, &quiet);
    w.pass(9 * MINUTE);
    let text = opens_and_settles(&mut w, &quiet);
    let line = text.lines().find(|l| l.starts_with("  Outcomes ready to close: ")).unwrap_or_else(|| panic!("{text}"));
    assert!(line.contains(&format!("The press kit `{kit}` (")) && line.contains("1 closed"), "{line}");
    assert!(!line.contains("Someday"), "{line}");
    stays_quiet(&mut w, &quiet, 3);
}

/// The member talking with Hive is activity once its turn ends: one
/// check-in after it. The hub's own check-ins and a Wiki review's
/// discussion (running, waiting or done) never wake a check-in, so the two
/// never keep each other going.
#[test]
fn a_discussion_wakes_the_check_in_and_a_wiki_review_never_does() {
    let mut w = World::new();
    let quiet = w.project("Quiet");
    w.outcome(&quiet, "Someday");
    let talk = w.discussion(&quiet, "A word with Hive");
    drain(&mut w, &quiet);
    stays_quiet(&mut w, &quiet, 1);

    w.pass(MINUTE);
    member_says(&mut w, &talk, "Anything new?");
    run(&mut w, &talk);
    end(&mut w, &talk, HowEnded::Completed);
    w.pass(9 * MINUTE);
    opens_and_settles(&mut w, &quiet);
    stays_quiet(&mut w, &quiet, 1);

    // A Wiki review runs to its end, then another waits: no check-in.
    w.pass(MINUTE);
    let review = match w.ok(w.member(), Command::WikiReviewStart(WikiReviewStart { project: Some(quiet.clone()), note: None })).output {
        Output::WikiReview { thread, .. } => thread,
        other => panic!("{other:?}"),
    };
    run(&mut w, &review);
    end(&mut w, &review, HowEnded::Completed);
    w.pass(MINUTE);
    w.ok(w.member(), Command::WikiReviewStart(WikiReviewStart { project: Some(quiet.clone()), note: None }));
    assert!(!thread_row(&w, &review).queued.is_empty(), "the next review waits");
    stays_quiet(&mut w, &quiet, 3);
}

/// A Wiki review started by hand, its id.
fn review_started(w: &mut World, project: &ProjectId) -> ThreadId {
    match w.ok(w.member(), Command::WikiReviewStart(WikiReviewStart { project: Some(project.clone()), note: None })).output {
        Output::WikiReview { thread, .. } => thread,
        other => panic!("{other:?}"),
    }
}

/// A Wiki review running when the check-in comes due is no open work of
/// the check-in's, and an older review discussion (its project's last
/// review now in a newer one) that ends a turn is no activity either: the
/// two never keep each other going.
#[test]
fn a_wiki_review_under_way_or_an_older_one_wakes_no_check_in() {
    let mut w = World::new();
    let quiet = w.project("Quiet");
    w.outcome(&quiet, "Someday");
    stays_quiet(&mut w, &quiet, 1);

    w.pass(MINUTE);
    let review = review_started(&mut w, &quiet);
    run(&mut w, &review);
    assert_eq!(thread_row(&w, &review).state, ThreadState::Running, "the review runs");
    stays_quiet(&mut w, &quiet, 2);

    // Done and archived, a new review opens a new discussion; the old one,
    // brought back, has a turn of the member's.
    end(&mut w, &review, HowEnded::Completed);
    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: review.clone() }));
    let newer = review_started(&mut w, &quiet);
    assert_ne!(newer, review, "a new review discussion");
    w.ok(w.member(), Command::ThreadUnarchive(OnThread { thread: review.clone() }));
    member_says(&mut w, &review, "And the ports page?");
    run(&mut w, &review);
    end(&mut w, &review, HowEnded::Completed);
    assert!(thread_row(&w, &review).last_turn.is_some_and(|over| over.at == w.now));
    stays_quiet(&mut w, &quiet, 2);
}

/// The member talking with Hive is no activity while the turn runs, though
/// the hub writes its progress (`last_at`) all through it: no check-in
/// opens beside it.
#[test]
fn a_members_turn_with_hive_making_progress_wakes_no_check_in() {
    let mut w = World::new();
    let (quiet, talk) = members_turn_in_a_quiet_project(&mut w);
    let turn = thread_row(&w, &talk).turn.expect("a turn runs");
    for seq in 1..=3 {
        w.pass(10 * MINUTE);
        w.hub(Command::HubProgress(TurnProgress {
            thread: talk.clone(),
            turn: turn.clone(),
            last_seq: seq,
            last_line: Some("Looking at the launch".into()),
            last_at: Some(w.now),
            context: None,
        }))
        .unwrap();
        assert_eq!(thread_row(&w, &talk).last_at, Some(w.now), "its progress is kept");
        let events = w.tick();
        assert!(checked_in(&events).is_empty(), "{events:?}");
    }
    assert!(check_in_thread(&w, &quiet).is_none());
    assert_eq!(thread_row(&w, &talk).state, ThreadState::Running);
}

/// An outcome that comes ready after the project has had check-ins wakes
/// the next one once, whether its last item was closed or dropped (a drop
/// writes no outcome row).
#[test]
fn an_outcome_made_ready_after_a_check_in_by_a_close_or_a_drop_wakes_one() {
    let mut w = World::new();
    let quiet = w.project("Quiet");
    let kit = w.outcome(&quiet, "The press kit");
    let menus = w.outcome(&quiet, "The menus");
    let mine = |outcome: &OutcomeId, title: &str, w: &World| {
        let mut file = item_under(outcome, title);
        file.holder = Some(Holder::Member { member: w.owner.clone() });
        file
    };
    let file = mine(&kit, "Proof the kit", &w);
    let (proof, _) = w.file(w.member(), file);
    let file = mine(&menus, "Print the menus", &w);
    let (print, _) = w.file(w.member(), file);
    let talk = w.discussion(&quiet, "A word with Hive");
    drain(&mut w, &quiet);
    stays_quiet(&mut w, &quiet, 1);
    // A first check-in, woken by the member's talk.
    w.pass(MINUTE);
    member_says(&mut w, &talk, "Anything new?");
    run(&mut w, &talk);
    end(&mut w, &talk, HowEnded::Completed);
    w.pass(9 * MINUTE);
    let text = opens_and_settles(&mut w, &quiet);
    assert!(!text.contains("Outcomes ready to close"), "{text}");
    stays_quiet(&mut w, &quiet, 1);

    w.pass(MINUTE);
    w.close(&proof, "Proofed.");
    drain(&mut w, &quiet);
    w.pass(9 * MINUTE);
    let text = opens_and_settles(&mut w, &quiet);
    assert!(text.contains(&format!("The press kit `{kit}` (")), "{text}");
    stays_quiet(&mut w, &quiet, 1);

    w.pass(MINUTE);
    w.ok(w.member(), Command::ItemDrop(ItemNote { retention_sources: Default::default(), item: print, note: "Printed elsewhere".into() }));
    drain(&mut w, &quiet);
    w.pass(9 * MINUTE);
    let text = opens_and_settles(&mut w, &quiet);
    assert!(text.contains(&format!("The menus `{menus}` (1 dropped)")), "{text}");
    stays_quiet(&mut w, &quiet, 2);
}

/// A beat that only coalesces into a check-in still under way never
/// swallows what came after that check-in opened: a routine that ran while
/// it worked wakes the next one.
#[test]
fn activity_after_a_check_in_a_beat_coalesced_into_still_wakes_the_next() {
    let mut w = World::new();
    let quiet = w.project("Quiet");
    w.outcome(&quiet, "Someday");
    let nightly = weekly_routine(&mut w, &quiet, "Nightly sync");
    let talk = w.discussion(&quiet, "A word with Hive");
    drain(&mut w, &quiet);
    stays_quiet(&mut w, &quiet, 1);
    w.pass(MINUTE);
    member_says(&mut w, &talk, "Anything new?");
    run(&mut w, &talk);
    end(&mut w, &talk, HowEnded::Completed);
    w.pass(9 * MINUTE);
    let events = w.tick();
    let beat = checked_in(&events);
    assert_eq!((beat.len(), beat[0].detail["opened"].clone()), (1, serde_json::json!(true)), "{events:?}");
    let check_in: ThreadId = serde_json::from_value(beat[0].detail["thread"].clone()).unwrap();
    run(&mut w, &check_in);

    // While it works, the routine runs; the next beat only coalesces.
    w.pass(MINUTE);
    routine_ran(&mut w, &nightly, RunResult::Ok, None);
    w.pass(9 * MINUTE);
    let events = w.tick();
    let beat = checked_in(&events);
    assert_eq!((beat.len(), beat[0].detail["opened"].clone()), (1, serde_json::json!(false)), "coalesced: {events:?}");
    end(&mut w, &check_in, HowEnded::Completed);

    // The run came after that check-in opened: the next beat opens one.
    w.pass(10 * MINUTE);
    opens_and_settles(&mut w, &quiet);
    stays_quiet(&mut w, &quiet, 1);
}

/// A check-in the hub opened to tell Hive something (not a periodic one),
/// if one waits: run to its end, so it is archived. Whether one waited.
fn settle_told(w: &mut World, project: &ProjectId) -> bool {
    let Some(id) = project_row(w, project).check_in else { return false };
    let thread = thread_row(w, &id);
    if thread.state == ThreadState::Archived || thread.queued.is_empty() {
        return false;
    }
    run(w, &id);
    end(w, &id, HowEnded::Completed);
    true
}

/// A failing routine that is off (the hub turned it off after failing too
/// often, or the member did) is said at the next check-in, once, not at
/// every check-in after.
#[test]
fn a_failing_routine_turned_off_is_said_once() {
    let mut w = World::new();
    let quiet = w.project("Quiet");
    w.outcome(&quiet, "Someday");
    w.ok(w.member(), set_skip(&quiet, false));
    let nightly = weekly_routine(&mut w, &quiet, "Nightly sync");
    for _ in 0..ROUTINE_FAILURES_ASK {
        routine_ran(&mut w, &nightly, RunResult::Failed, Some("the API said 502"));
        w.pass(MINUTE);
    }
    assert_eq!(w.store.find::<Routine>(nightly.as_str()).unwrap().unwrap().state, RoutineState::Off, "turned off by the hub");
    // Turning it off, the hub told Hive at once (`raise_failing`), in a
    // check-in of its own: that one runs and ends. It is no periodic
    // check-in, so the next periodic one still says the routine.
    assert!(settle_told(&mut w, &quiet), "Hive is told it was turned off");
    assert!(project_row(&w, &quiet).last_check_in_at.is_none(), "no periodic check-in yet");
    // Only the digest's own line is looked at: the ask the hub raised the
    // member when it turned the routine off ("Nightly sync failed 3 runs in a
    // row") stays open, and is listed under the owner's asks.
    let failed = |text: &str| text.lines().find(|l| l.starts_with("  Failed routines: ")).unwrap_or_default().to_owned();
    w.pass(7 * MINUTE);
    let text = opens_and_settles(&mut w, &quiet);
    assert!(failed(&text).contains(&format!("Nightly sync `{nightly}` (off, {ROUTINE_FAILURES_ASK} failed in a row")), "{text}");
    w.pass(10 * MINUTE);
    let text = opens_and_settles(&mut w, &quiet);
    assert!(failed(&text).is_empty() && !text.contains(nightly.as_str()), "said once: {text}");

    // Another fails, and the member turns it off: said once too.
    let brief = weekly_routine(&mut w, &quiet, "Morning brief");
    w.pass(MINUTE);
    routine_ran(&mut w, &brief, RunResult::Failed, Some("timed out"));
    w.ok(w.member(), Command::RoutineTurnOff(OnRoutine { routine: brief.clone() }));
    settle_told(&mut w, &quiet);
    w.pass(9 * MINUTE);
    let text = opens_and_settles(&mut w, &quiet);
    let line = failed(&text);
    assert!(line.contains(&format!("Morning brief `{brief}` (off, 1 failed in a row")) && !line.contains(nightly.as_str()), "{text}");
    w.pass(10 * MINUTE);
    let text = opens_and_settles(&mut w, &quiet);
    assert!(failed(&text).is_empty() && !text.contains(brief.as_str()), "{text}");
}
