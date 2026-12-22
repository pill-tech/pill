//! What the hub keeps of its hidden Hive workers as they age: one idle past
//! its grace, its last turn over, is archived and what it was told goes on
//! to the project's Hive; an archived one past its retention is removed, the
//! newest of each project kept. Neither touches a worker anything could still
//! come back to (a helper at work, a live routine, a peer question and the
//! rest), nor any thread that is not a hidden hub worker.
//!
//! Run with `cargo test -p pill-record --test check_in check_in_retention::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::reads::ThreadsIndexArgs;
use pill_proto::*;
use pill_record::{CheckInRetention, CuratedReach, RecordStore, SqliteStore, CHECK_INS_KEPT_FOR, CHECK_IN_IDLE_GRACE, CHECK_IN_LINE, JOB_ENDED_MSG, TOLD};

/// A world whose tick sweeps the hub's hidden workers every time, kept as
/// `keep` says.
fn world(keep: CheckInRetention) -> World {
    World::with(SqliteStore::in_memory().expect("an in-memory store opens").with_check_in_sweep_ms(0).with_check_in_retention(keep))
}

/// From now on, the tick sweeps every `every`.
fn sweep_every(w: &mut World, every: Millis) {
    let store = std::mem::replace(&mut w.store, SqliteStore::in_memory().expect("an in-memory store opens"));
    w.store = store.with_check_in_sweep_ms(every);
}

/// Never in a test's time: the tick does not sweep.
const NEVER: Millis = 100 * 365 * DAY;

fn thread_row(w: &World, id: &ThreadId) -> Option<Thread> {
    w.store.find::<Thread>(id.as_str()).unwrap()
}

fn state(w: &World, id: &ThreadId) -> ThreadState {
    thread_row(w, id).expect("the thread is there").state
}

/// The project's hidden workers still in the record, oldest first.
fn workers(w: &World, project: &ProjectId) -> Vec<Thread> {
    let mut all: Vec<Thread> = w
        .store
        .all::<Thread>()
        .unwrap()
        .into_iter()
        .filter(|t| t.project.as_ref() == Some(project) && t.origin.is_hidden_hub())
        .collect();
    all.sort_by_key(|t| t.created_rev);
    all
}

/// The newest hidden worker of a project that is not archived.
fn live_worker(w: &World, project: &ProjectId) -> Option<Thread> {
    workers(w, project).into_iter().rev().find(|t| t.state != ThreadState::Archived)
}

fn told_lines(thread: &Thread) -> Vec<String> {
    thread
        .queued
        .iter()
        .filter(|m| m.id.starts_with(TOLD) && matches!(m.by, Actor::Hub))
        .flat_map(|m| m.text.lines().filter_map(|l| l.strip_prefix("- ")).map(str::to_owned).collect::<Vec<_>>())
        .collect()
}

fn set_check_in(project: &ProjectId, minutes: Option<u32>) -> Command {
    Command::ProjectSetHiveHeartbeat(ProjectSetHiveHeartbeat { project: project.clone(), minutes, skip_when_inactive: None })
}

fn run(w: &mut World, thread: &ThreadId) {
    let started = w
        .hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false }))
        .unwrap();
    assert_eq!(started.output, Output::Started, "{:?}", started.output);
    for message in thread_row(w, thread).unwrap().queued {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: message.id })).unwrap();
    }
}

fn end(w: &mut World, thread: &ThreadId, how: HowEnded) -> Applied {
    let turn = thread_row(w, thread).unwrap().turn;
    w.hub(Command::HubTurnEnd(TurnEnd {
        thread: thread.clone(),
        turn,
        how,
        reason: (how != HowEnded::Completed).then(|| "it went wrong".to_owned()),
    }))
    .unwrap()
}

/// What the hub puts back in a thread whose turn failed before its harness
/// could answer it, as the runner does.
fn put_back(w: &mut World, thread: &ThreadId, text: &str) {
    w.hub(Command::HubSteerFolded(SteerFolded { front: true, failed: true, ..SteerFolded::plain(thread.clone(), text.into(), Actor::Hub, Vec::new(), None) }))
        .unwrap();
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

/// A project with an outcome and one item held for its workhorse, filed by
/// its Hive (so nothing is woken for it), nothing waiting to be told.
fn busy(w: &mut World, name: &str) -> (ProjectId, OutcomeId) {
    let project = w.project(name);
    let outcome = w.outcome(&project, "The press kit");
    let workhorse = w.project_role(&project, ProjectRole::Workhorse);
    let hive = w.hive(&project);
    let mut file = item_under(&outcome, "Draft the release notes");
    file.holder = Some(Holder::Agent { role: Some(workhorse) });
    // Hive places it: these tests are of the check-ins' sweep, which
    // hub-direct dispatch (HM-3, `tests/hive/auto_dispatch.rs`) would cross.
    file.auto_dispatch = Some(false);
    w.file(World::agent(&hive), file);
    drain(w, &project);
    (project, outcome)
}

/// The next scheduled check-in: ten minutes on, opened by the tick.
fn next_check_in(w: &mut World, project: &ProjectId) -> ThreadId {
    w.pass(10 * MINUTE);
    w.tick();
    live_worker(w, project).expect("a check-in is opened").id
}

/// A check-in whose turn runs and ends cleanly with nothing in it: archived.
fn done_check_in(w: &mut World, project: &ProjectId) -> ThreadId {
    let id = next_check_in(w, project);
    run(w, &id);
    end(w, &id, HowEnded::Completed);
    assert_eq!(state(w, &id), ThreadState::Archived);
    id
}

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

fn archived_why(events: &[Event], thread: &ThreadId) -> Option<String> {
    events_of(events, EventKind::ThreadArchived)
        .into_iter()
        .find(|e| e.row.id == thread.as_str())
        .map(|e| e.detail["reason"].as_str().unwrap_or_default().to_owned())
}

fn removed(events: &[Event]) -> Vec<String> {
    events_of(events, EventKind::ThreadRemoved).into_iter().map(|e| e.row.id.clone()).collect()
}

fn archived(events: &[Event]) -> Vec<String> {
    events_of(events, EventKind::ThreadArchived).into_iter().map(|e| e.row.id.clone()).collect()
}

/// A check-in whose turn was cut short, with nothing put back in it: idle
/// as a failed one is, but never superseded (retired) as the next check-in
/// opens, so several stand side by side for a sweep.
fn interrupted_check_in(w: &mut World, project: &ProjectId) -> ThreadId {
    let id = next_check_in(w, project);
    run(w, &id);
    end(w, &id, HowEnded::Interrupted);
    id
}

/// A check-in whose turn failed, with nothing put back in it.
fn failed_check_in(w: &mut World, project: &ProjectId) -> ThreadId {
    let id = next_check_in(w, project);
    run(w, &id);
    end(w, &id, HowEnded::Failed);
    id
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

/// What the hub puts back in a failed check-in, as lines it was told.
fn put_back_lines(w: &mut World, thread: &ThreadId, lines: &[&str]) {
    let text: String = lines.iter().map(|l| format!("\n- {l}")).collect();
    put_back(w, thread, &format!("What happened:{text}"));
}

/// (a) A check-in whose turn failed and that did nothing since is archived
/// once its grace is past, not before; what the hub told it and no turn
/// took is told on to a fresh check-in, without the standing lines a fresh
/// one is told anyway. Interrupted, and ended holding a claim that has since
/// lapsed, it goes the same way.
#[test]
fn an_idle_check_in_is_archived_past_its_grace_and_what_it_was_told_goes_on() {
    let mut w = world(CheckInRetention::default());
    let (launch, outcome) = busy(&mut w, "Spring launch");
    let failed = next_check_in(&mut w, &launch);
    // No more scheduled check-ins: only the sweep acts from here.
    w.ok(w.member(), set_check_in(&launch, Some(0)));
    run(&mut w, &failed);
    end(&mut w, &failed, HowEnded::Failed);
    put_back(&mut w, &failed, &format!("What happened:\n- The venue cancelled the launch night\n- {CHECK_IN_LINE}"));
    assert_eq!(state(&w, &failed), ThreadState::Warm);

    w.pass(CHECK_IN_IDLE_GRACE - MINUTE);
    let events = w.tick();
    assert!(archived_why(&events, &failed).is_none(), "not before its grace");
    assert_eq!(state(&w, &failed), ThreadState::Warm);

    w.pass(MINUTE);
    let events = w.tick();
    let why = archived_why(&events, &failed).expect("archived once its grace is past");
    assert!(why.contains("idle") && why.contains("failed"), "{why}");
    let row = thread_row(&w, &failed).unwrap();
    assert_eq!(row.state, ThreadState::Archived);
    assert!(row.queued.is_empty(), "what waited went on: {:?}", row.queued);
    let fresh = live_worker(&w, &launch).expect("a fresh check-in is told what waited");
    assert_ne!(fresh.id, failed);
    let lines = told_lines(&fresh);
    let carried: Vec<&String> = lines.iter().filter(|l| l.contains(failed.as_str())).collect();
    assert_eq!(carried.len(), 1, "{lines:?}");
    assert!(carried[0].contains("The venue cancelled the launch night"), "{lines:?}");
    assert!(!carried[0].contains(CHECK_IN_LINE), "a standing line is not carried: {lines:?}");
    assert!(!events_of(&events, EventKind::HiveTold).is_empty());

    // Swept again, nothing more happens to either.
    w.pass(CHECK_IN_IDLE_GRACE);
    let events = w.tick();
    assert!(archived_why(&events, &failed).is_none());
    assert!(removed(&events).is_empty());

    // Interrupted with nothing waiting: archived past its grace too, and
    // nothing is told on.
    let fresh = fresh.id;
    run(&mut w, &fresh);
    end(&mut w, &fresh, HowEnded::Interrupted);
    assert_eq!(state(&w, &fresh), ThreadState::Warm);
    w.pass(CHECK_IN_IDLE_GRACE);
    let events = w.tick();
    assert!(archived_why(&events, &fresh).is_some_and(|why| why.contains("interrupted")), "{events:?}");
    assert!(events_of(&events, EventKind::ThreadCreated).is_empty(), "nothing waited, nothing is told");

    // Ended cleanly holding a claim: kept while it holds it, archived past
    // its grace once the claim lapsed.
    w.ok(w.member(), set_check_in(&launch, None));
    let holding = next_check_in(&mut w, &launch);
    w.ok(w.member(), set_check_in(&launch, Some(0)));
    run(&mut w, &holding);
    let (item, _) = w.file(World::agent(&holding), item_under(&outcome, "Shoot the photos"));
    w.claim(&holding, &item, HOUR).unwrap();
    end(&mut w, &holding, HowEnded::Completed);
    assert_eq!(state(&w, &holding), ThreadState::Warm, "it holds a claim");
    w.pass(2 * HOUR);
    w.tick();
    assert_eq!(state(&w, &holding), ThreadState::Warm, "let go of, but not yet idle past its grace");
    assert!(w.item(&item).claim.is_none(), "the claim lapsed");
    w.pass(CHECK_IN_IDLE_GRACE);
    let events = w.tick();
    assert!(archived_why(&events, &holding).is_some_and(|why| why.contains("completed")), "{events:?}");
}

/// (b) A check-in anything could still come back to is never archived nor
/// removed, however long it waits: an open ask of its own, an item it
/// claimed, a board watch, a pending wake, a job of its own still queued, a
/// member's message. Neither is any thread that is not hidden. Once what
/// held it is settled, it goes.
#[test]
fn a_check_in_that_holds_anything_is_never_archived_or_removed() {
    let mut w = world(CheckInRetention::default());
    heavy_provider(&mut w);
    let (launch, outcome) = busy(&mut w, "Spring launch");

    let asked = next_check_in(&mut w, &launch);
    run(&mut w, &asked);
    let ask = raise(&mut w, &asked, "Book the bigger venue?");
    end(&mut w, &asked, HowEnded::Interrupted);

    let holding = next_check_in(&mut w, &launch);
    run(&mut w, &holding);
    let (item, _) = w.file(World::agent(&holding), item_under(&outcome, "Shoot the photos"));
    w.claim(&holding, &item, 7 * DAY).unwrap();
    end(&mut w, &holding, HowEnded::Failed);

    let watching = next_check_in(&mut w, &launch);
    run(&mut w, &watching);
    w.ok(World::agent(&watching), Command::BoardWatch(BoardWatchArgs { scope: Some("*".into()), on: vec![WatchOn::Post], ..BoardWatchArgs::default() }));
    end(&mut w, &watching, HowEnded::Interrupted);

    let waking = next_check_in(&mut w, &launch);
    run(&mut w, &waking);
    w.ok(
        World::agent(&waking),
        Command::WakeSet(WakeSet { id: None, target: WakeTarget::Thread { thread: waking.clone() }, due_at: Some(w.now + 30 * DAY), event: None }),
    );
    end(&mut w, &waking, HowEnded::Failed);

    // Its turn failed just after it started a job, still queued, whose end
    // wakes nothing. Once the job ends, a failed one goes as a fresh
    // check-in opens (`retire_failed`) or by the sweep: here the sweep
    // alone, the scheduled check-ins turned off below.
    let jobbing = next_check_in(&mut w, &launch);
    run(&mut w, &jobbing);
    let job = starts_job(&mut w, &jobbing, Some(false));
    end(&mut w, &jobbing, HowEnded::Failed);

    let written = next_check_in(&mut w, &launch);
    run(&mut w, &written);
    end(&mut w, &written, HowEnded::Failed);
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: written.clone(), text: "Why did this stop?".into(), mentions: Vec::new(), execution_target: None, draft: None }));

    // A member's thread in the project, failed and idle, is no hidden worker.
    let discussion = w.discussion(&launch, "Launch plans");
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: discussion.clone(), text: "Plan the launch.".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    w.hub(Command::HubTurnWanted(TurnWanted { thread: discussion.clone(), person_waiting: true, move_up_only_if_queued: false })).unwrap();
    if state(&w, &discussion) == ThreadState::Running {
        end(&mut w, &discussion, HowEnded::Failed);
    }

    // The member archives the one that asked: archived, its ask still open.
    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: asked.clone() }));

    w.ok(w.member(), set_check_in(&launch, Some(0)));
    // A lease lasts at most `MAX_ITEM_LEASE_MS` (72 hours): the claim
    // lives on renewals, here the hub's (no activity on it).
    w.pass(2 * DAY);
    w.ok(Actor::Hub, Command::ItemRenew(ItemClaim { item: item.clone(), thread: Some(holding.clone()), lease: MAX_ITEM_LEASE_MS }));
    w.pass(DAY);
    let events = w.tick();
    assert!(removed(&events).is_empty(), "{events:?}");
    for kept in [&holding, &watching, &waking, &jobbing, &written, &discussion] {
        assert!(archived_why(&events, kept).is_none(), "{kept} is kept");
        assert_ne!(state(&w, kept), ThreadState::Archived, "{kept} is kept");
    }
    assert!(w.item(&item).claim.is_some());
    assert_eq!(state(&w, &asked), ThreadState::Archived, "still there: its ask is open");
    assert_eq!(w.ask(&ask).state, AskState::Open);

    // The ask answered (a fresh check-in takes the answer), the one that
    // asked has nothing left: it is removed, archived past its retention.
    w.ok(w.member(), yes(&ask));
    let events = w.tick();
    assert_eq!(removed(&events), vec![asked.to_string()]);
    assert!(thread_row(&w, &asked).is_none());
    assert!(w.store.all::<Thread>().unwrap().iter().all(|t| t.id != asked));

    // The job ends: nothing comes back to the one that started it. It has
    // been idle since its turn failed, days past its grace (a job's end is
    // no activity of its own), so the next sweep archives it; the others
    // still hold.
    let row = w.store.find::<Job>(job.as_str()).unwrap().unwrap();
    assert_eq!(row.state, JobState::Queued, "still queued three days on");
    job_is(&mut w, &job, JobState::Done);
    assert!(thread_row(&w, &jobbing).unwrap().queued.is_empty(), "told nothing");
    let events = w.tick();
    assert!(archived_why(&events, &jobbing).is_some_and(|why| why.contains("idle") && why.contains("failed")), "{events:?}");
    assert_eq!(state(&w, &jobbing), ThreadState::Archived);
    for kept in [&holding, &watching, &waking, &written] {
        assert_ne!(state(&w, kept), ThreadState::Archived, "{kept} is kept");
    }
}

/// (b) A failed check-in whose job runs on another thread of its project
/// (one it did not start) is kept while the job is open, its end still to
/// wake it: neither superseded as a fresh check-in opens nor archived by the
/// sweep, however long it is idle. The end then reaches it, and the turn it
/// takes, ended cleanly, archives it.
#[test]
fn a_failed_check_in_is_kept_until_a_job_on_another_thread_that_wakes_it_ends() {
    let mut w = world(CheckInRetention::default());
    heavy_provider(&mut w);
    let (launch, _) = busy(&mut w, "Spring launch");
    let other = w.discussion(&launch, "The press kit's build");

    let failed = next_check_in(&mut w, &launch);
    run(&mut w, &failed);
    let job = starts_job_on(&mut w, &failed, &other, None);
    let row = w.store.find::<Job>(job.as_str()).unwrap().unwrap();
    assert_eq!((&row.thread, row.notify_thread.as_ref()), (&other, Some(&failed)), "the other thread's, its end wakes the check-in");
    end(&mut w, &failed, HowEnded::Failed);

    // A fresh one opens, and the failed one is not superseded.
    w.pass(10 * MINUTE);
    let events = w.tick();
    let fresh = live_worker(&w, &launch).expect("a check-in is opened").id;
    assert_ne!(fresh, failed);
    assert!(archived_why(&events, &failed).is_none(), "{events:?}");
    assert_eq!(state(&w, &failed), ThreadState::Warm, "not superseded while the job is open");
    run(&mut w, &fresh);
    end(&mut w, &fresh, HowEnded::Completed);

    // Only the sweep acts from here: three days idle, it is kept.
    w.ok(w.member(), set_check_in(&launch, Some(0)));
    w.pass(3 * DAY);
    let events = w.tick();
    assert!(archived_why(&events, &failed).is_none(), "{events:?}");
    assert_eq!(state(&w, &failed), ThreadState::Warm, "not swept while the job is open");

    job_is(&mut w, &job, JobState::Done);
    let told = thread_row(&w, &failed).unwrap();
    assert!(told.queued.iter().any(|m| m.id.starts_with(JOB_ENDED_MSG)), "{:?}", told.queued);
    run(&mut w, &failed);
    let ended = end(&mut w, &failed, HowEnded::Completed);
    assert_eq!(archived_why(&ended.events, &failed).as_deref(), Some("hidden check-in completed"), "{:?}", ended.events);
}

/// (c) Archived hidden workers past the newest `kept_most` of their project,
/// or older than `kept_for`, are removed, the oldest first and at most
/// `at_most` a sweep; the newest stay to be looked into. A member's archived
/// thread, and every other project's newest, are never touched. A removed
/// one's registration goes with it.
#[test]
fn archived_check_ins_past_their_retention_are_removed_and_the_newest_kept() {
    let keep = CheckInRetention { kept_most: Some(3), at_most: 2, ..CheckInRetention::default() };
    let mut w = world(keep);
    // Not swept while they are made.
    sweep_every(&mut w, NEVER);
    let (launch, _) = busy(&mut w, "Spring launch");
    let (fair, _) = busy(&mut w, "Book fair");
    // Old enough to go, were it a check-in: a member's thread archived.
    let notes = w.discussion(&launch, "Old notes");
    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: notes.clone() }));
    let first_fair = done_check_in(&mut w, &fair);

    // The first one registers itself as it runs, as a thread does.
    let registered = next_check_in(&mut w, &launch);
    run(&mut w, &registered);
    w.ok(
        World::agent(&registered),
        Command::ThreadRegister(ThreadRegister { thread: None, title: "Placing ready work".into(), short_desc: "A check-in placing the ready work.".into(), focus_paths: Some(Vec::new()), lineage_note: None, reason: None, expect_revision: None }),
    );
    end(&mut w, &registered, HowEnded::Completed);
    assert_eq!(state(&w, &registered), ThreadState::Archived);
    let mut done = vec![registered];
    for _ in 0..5 {
        done.push(done_check_in(&mut w, &launch));
    }
    sweep_every(&mut w, 0);
    let member = w.member();
    let index = |w: &World| -> Vec<ThreadId> {
        w.store.threads_index(&member, &ThreadsIndexArgs { all_projects: true, limit: 200, ..ThreadsIndexArgs::default() }, w.now).unwrap().threads.into_iter().map(|e| e.thread).collect()
    };
    assert!(index(&w).contains(&done[0]));

    // Each sweep takes at most two, the oldest first, until three are left.
    let events = w.tick();
    assert_eq!(removed(&events), vec![done[0].to_string(), done[1].to_string()]);
    for event in events_of(&events, EventKind::ThreadRemoved) {
        assert_eq!(event.detail["why"], "an archived hidden check-in aged out");
        // So the hub drops its transcript and what Memory indexed of it.
        assert_eq!(event.detail["hidden"], true);
    }
    let events = w.tick();
    assert_eq!(removed(&events), vec![done[2].to_string()]);
    assert!(removed(&w.tick()).is_empty());
    let kept: Vec<ThreadId> = workers(&w, &launch).into_iter().map(|t| t.id).collect();
    assert_eq!(kept, done[3..].to_vec(), "the newest three stay");
    assert!(!index(&w).contains(&done[0]), "its registration went with it");
    assert!(thread_row(&w, &first_fair).is_some(), "another project's newest stay");

    // Two days on, every archived check-in is older than its retention.
    w.ok(w.member(), set_check_in(&launch, Some(0)));
    w.ok(w.member(), set_check_in(&fair, Some(0)));
    w.pass(CHECK_INS_KEPT_FOR);
    let mut gone = removed(&w.tick());
    gone.extend(removed(&w.tick()));
    gone.sort();
    let mut aged: Vec<String> = done[3..].iter().chain([&first_fair]).map(ToString::to_string).collect();
    aged.sort();
    assert_eq!(gone, aged);
    for project in [&launch, &fair] {
        assert!(workers(&w, project).iter().all(|t| t.state != ThreadState::Archived), "no archived check-in is left");
    }
    assert_eq!(state(&w, &notes), ThreadState::Archived, "a member's thread is never touched");

    // A hub that was not there to hear it finds every one it removed; a
    // member's thread removed is none of them, and keeps its transcript.
    let removed_by_member = w.ok(w.member(), Command::ThreadRemove(OnThread { thread: notes.clone() }.into()));
    let event = events_of(&removed_by_member.events, EventKind::ThreadRemoved)[0];
    assert!(event.detail.get("hidden").is_none(), "{}", event.detail);
    let mut hidden: Vec<String> = w.store.removed_hidden_workers().unwrap().iter().map(ToString::to_string).collect();
    hidden.sort();
    let mut all: Vec<String> = done.iter().chain([&first_fair]).map(ToString::to_string).collect();
    all.sort();
    assert_eq!(hidden, all);
}

/// (d) However many check-ins a busy project goes through, what every read
/// of all threads holds of them stays bounded: the newest `kept_most`
/// archived, and the one under way.
#[test]
fn the_check_ins_every_read_holds_stay_bounded() {
    let keep = CheckInRetention { kept_most: Some(5), ..CheckInRetention::default() };
    let mut w = world(keep);
    let (launch, _) = busy(&mut w, "Spring launch");
    for _ in 0..40 {
        done_check_in(&mut w, &launch);
        let held = workers(&w, &launch);
        assert!(held.len() <= 6, "{} kept", held.len());
    }
    // Swept once more, the last one archived counts too.
    w.tick();
    assert_eq!(workers(&w, &launch).iter().filter(|t| t.state == ThreadState::Archived).count(), 5);
    let all = w.store.all::<Thread>().unwrap();
    assert!(all.iter().filter(|t| t.origin.is_hidden_hub()).count() <= 6, "{} threads", all.len());
}

/// A sweep switched off does nothing, however old what it would take.
#[test]
fn a_switched_off_sweep_keeps_everything() {
    let keep = CheckInRetention { idle_grace: None, kept_for: None, kept_most: None, ..CheckInRetention::default() };
    let mut w = world(keep);
    let (launch, _) = busy(&mut w, "Spring launch");
    let archived = done_check_in(&mut w, &launch);
    let failed = next_check_in(&mut w, &launch);
    run(&mut w, &failed);
    end(&mut w, &failed, HowEnded::Failed);
    w.ok(w.member(), set_check_in(&launch, Some(0)));
    w.pass(30 * DAY);
    let events = w.tick();
    assert!(removed(&events).is_empty() && archived_why(&events, &failed).is_none());
    assert_eq!(state(&w, &archived), ThreadState::Archived);
    assert_eq!(state(&w, &failed), ThreadState::Warm);
}

/// P1-1: two idle check-ins archived in one sweep, the older one's lines
/// told on to the project's check-in (the newer one, until it is archived
/// too): neither's lines are lost, both reach one fresh check-in. Told on
/// again, a line is never wrapped twice.
#[test]
fn two_idle_check_ins_in_one_sweep_lose_nothing_they_were_told() {
    let mut w = world(CheckInRetention::default());
    let (launch, _) = busy(&mut w, "Spring launch");
    // A failed one is retired as the next opens: the older is cut short.
    let older = interrupted_check_in(&mut w, &launch);
    let newer = failed_check_in(&mut w, &launch);
    w.ok(w.member(), set_check_in(&launch, Some(0)));
    put_back_lines(&mut w, &older, &["The venue cancelled the launch night"]);
    put_back_lines(&mut w, &newer, &["The caterer wants a deposit"]);

    w.pass(CHECK_IN_IDLE_GRACE);
    let events = w.tick();
    let mut both = archived(&events);
    both.sort();
    let mut want = vec![older.to_string(), newer.to_string()];
    want.sort();
    assert_eq!(both, want, "{events:?}");
    let fresh = live_worker(&w, &launch).expect("a fresh check-in is told what both waited with");
    assert!(fresh.id != older && fresh.id != newer);
    let lines = told_lines(&fresh);
    let from_older: Vec<&String> = lines.iter().filter(|l| l.contains(older.as_str())).collect();
    let from_newer: Vec<&String> = lines.iter().filter(|l| l.contains(newer.as_str())).collect();
    assert_eq!(from_older.len(), 1, "{lines:?}");
    assert_eq!(from_newer.len(), 1, "{lines:?}");
    assert!(from_older[0].contains("The venue cancelled the launch night"), "{lines:?}");
    assert!(from_newer[0].contains("The caterer wants a deposit"), "{lines:?}");
    for told in events_of(&events, EventKind::HiveTold) {
        assert_eq!(told.detail["thread"], fresh.id.to_string(), "every line went to the one that is live");
    }

    // The fresh one fails in turn: what it was told goes on once more,
    // unwrapped, never nested in the earlier line.
    let carried: Vec<String> = lines.iter().filter(|l| l.starts_with("Told to an earlier check-in")).cloned().collect();
    run(&mut w, &fresh.id);
    end(&mut w, &fresh.id, HowEnded::Failed);
    put_back_lines(&mut w, &fresh.id, &carried.iter().map(String::as_str).collect::<Vec<_>>());
    w.pass(CHECK_IN_IDLE_GRACE);
    w.tick();
    assert_eq!(state(&w, &fresh.id), ThreadState::Archived);
    let next = live_worker(&w, &launch).expect("told on once more");
    let lines = told_lines(&next);
    let again: Vec<&String> = lines.iter().filter(|l| l.contains(fresh.id.as_str())).collect();
    assert_eq!(again.len(), 1, "{lines:?}");
    assert_eq!(again[0].matches("Told to an earlier check-in").count(), 1, "never nested: {}", again[0]);
    assert!(again[0].contains("The venue cancelled the launch night") && again[0].contains("The caterer wants a deposit"), "{}", again[0]);
    assert!(!again[0].contains(older.as_str()), "{}", again[0]);
}

/// P2-1, P2-2: a helper a check-in started keeps it only while the helper
/// is at work (here, a message waiting for it). Once the helper is at
/// rest, the check-in is archived and, aged out, removed; the helper, not
/// hidden, is never touched: not removed, its parent still naming the
/// check-in.
#[test]
fn a_helper_keeps_its_check_in_only_while_at_work_and_never_goes_with_it() {
    let mut w = world(CheckInRetention::default());
    let (launch, _) = busy(&mut w, "Spring launch");
    let check_in = next_check_in(&mut w, &launch);
    w.ok(w.member(), set_check_in(&launch, Some(0)));
    run(&mut w, &check_in);
    let workhorse = w.project_role(&launch, ProjectRole::Workhorse);
    let mut start = new_thread(Some(&launch), "The photographs");
    start.role = Some(workhorse);
    start.parent = Some(ThreadParent { thread: check_in.clone(), parent_as: ParentAs::Helper });
    let helper: ThreadId = made(&w.ok(World::agent(&check_in), Command::ThreadCreate(start)));
    end(&mut w, &check_in, HowEnded::Failed);
    assert!(!thread_row(&w, &helper).unwrap().origin.is_hidden_hub());

    // At work: a member's message waits for it.
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: helper.clone(), text: "Shoot the venue too.".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    w.pass(CHECK_IN_IDLE_GRACE);
    let events = w.tick();
    assert!(archived_why(&events, &check_in).is_none(), "its helper is at work");
    assert_eq!(state(&w, &check_in), ThreadState::Warm);

    // At rest: the check-in is archived; the helper stays as it was.
    let before = thread_row(&w, &helper).unwrap();
    drain(&mut w, &launch);
    assert!(thread_row(&w, &helper).unwrap().queued.is_empty());
    let events = w.tick();
    assert!(archived_why(&events, &check_in).is_some(), "{events:?}");
    assert!(archived_why(&events, &helper).is_none());

    // Aged out, the check-in is removed and the helper is not.
    w.pass(CHECK_INS_KEPT_FOR);
    let events = w.tick();
    assert_eq!(removed(&events), vec![check_in.to_string()]);
    let after = thread_row(&w, &helper).expect("a helper that is not hidden is never removed with it");
    assert_eq!(after.state, before.state);
    assert_eq!(after.parent, Some(ThreadParent { thread: check_in.clone(), parent_as: ParentAs::Helper }));
}

/// A check-in a live routine turns in, an agent's ask raised to it
/// (`for_hive`), a live board schedule of its own or a question it put to
/// a peer keeps it, however long it is idle. Each in its own project, so
/// what one is told never reaches another.
#[test]
fn a_routine_an_ask_for_it_a_schedule_or_a_peer_question_keeps_a_check_in() {
    let mut w = world(CheckInRetention::default());

    let (nightly, _) = busy(&mut w, "Nightly look");
    let routined = failed_check_in(&mut w, &nightly);
    w.ok(w.member(), set_check_in(&nightly, Some(0)));
    w.ok(
        w.member(),
        Command::RoutineCreate(RoutineCreate {
            id: None,
            scope: Scope::Project { project: nightly.clone() },
            name: "Look over the night".into(),
            note: String::new(),
            reads: None,
            when: RoutineWhen::Manual,
            does: RoutineDoes::Turn { text: "Look over the night.".into(), thread: None, role: None, to: RoutineTarget::Thread { thread: routined.clone() }, model: None, harness: None, effort: None, speed: None },
            settings: RoutineSettings::default(),
            gate: None,
        }),
    );

    let (photos, _) = busy(&mut w, "Photo shoot");
    w.ok(w.member(), set_check_in(&photos, Some(0)));
    let worker = w.thread(Some(&photos), "The photographs");
    let ask = raise(&mut w, &worker, "Use the studio?");
    let asked = w.ask(&ask).for_hive.expect("the ask goes to Hive");
    assert!(thread_row(&w, &asked).unwrap().origin.is_hidden_hub(), "to a check-in");
    run(&mut w, &asked);
    end(&mut w, &asked, HowEnded::Failed);

    let (posts, _) = busy(&mut w, "Weekly posts");
    let scheduling = next_check_in(&mut w, &posts);
    w.ok(w.member(), set_check_in(&posts, Some(0)));
    run(&mut w, &scheduling);
    w.ok(World::agent(&scheduling), Command::BoardSchedule(BoardScheduleArgs { channel: Some("dev/hub".into()), body: "Post the weekly note".into(), in_secs: Some(30 * 24 * 3600), ..BoardScheduleArgs::default() }));
    end(&mut w, &scheduling, HowEnded::Failed);

    let (fair, _) = busy(&mut w, "Book fair");
    let asking = next_check_in(&mut w, &fair);
    w.ok(w.member(), set_check_in(&fair, Some(0)));
    let peer = w.thread(Some(&fair), "The stand");
    run(&mut w, &asking);
    w.ok(World::agent(&asking), Command::ThreadAskPeer(ThreadAskPeer { thread: peer.clone(), text: "Which stand did you book?".into(), blocking: false, wait: None }));
    end(&mut w, &asking, HowEnded::Failed);

    w.pass(3 * DAY);
    let events = w.tick();
    for kept in [&routined, &asked, &scheduling, &asking] {
        assert!(archived_why(&events, kept).is_none(), "{kept} is kept: {events:?}");
        assert_ne!(state(&w, kept), ThreadState::Archived, "{kept} is kept");
    }
    assert!(removed(&events).is_empty());
}

/// P2-4, M2: lines a check-in was told long ago are news no more: archived
/// idle past `kept_for`, it is not told on, and no fresh check-in opens for
/// it. Archived in that sweep it is not removed in it; its retention counts
/// from when it was archived. Brought back by the member, it has a fresh
/// grace.
#[test]
fn stale_lines_are_not_told_on_and_retention_counts_from_the_archiving() {
    let mut w = world(CheckInRetention::default());
    sweep_every(&mut w, NEVER);
    let (launch, _) = busy(&mut w, "Spring launch");
    let failed = failed_check_in(&mut w, &launch);
    w.ok(w.member(), set_check_in(&launch, Some(0)));
    put_back_lines(&mut w, &failed, &["The venue cancelled the launch night"]);

    // First swept three days on, as after an outage or on first deploy.
    w.pass(3 * DAY);
    sweep_every(&mut w, 0);
    let events = w.tick();
    let why = archived_why(&events, &failed).expect("archived");
    assert!(why.contains("not told on"), "{why}");
    assert!(events_of(&events, EventKind::HiveTold).is_empty(), "nothing told on: {events:?}");
    assert!(live_worker(&w, &launch).is_none(), "no fresh check-in for stale news");
    assert!(removed(&events).is_empty(), "never archived and removed in one sweep");
    assert_eq!(state(&w, &failed), ThreadState::Archived);

    // Kept for two days from its archiving, not from its last turn.
    w.pass(CHECK_INS_KEPT_FOR - MINUTE);
    assert!(removed(&w.tick()).is_empty());

    // Brought back, it has a fresh grace before it is archived again.
    w.ok(w.member(), Command::ThreadUnarchive(OnThread { thread: failed.clone() }));
    assert!(archived_why(&w.tick(), &failed).is_none(), "brought back, not archived at once");
    w.pass(CHECK_IN_IDLE_GRACE - MINUTE);
    assert!(archived_why(&w.tick(), &failed).is_none());
    w.pass(MINUTE);
    assert!(archived_why(&w.tick(), &failed).is_some());
    w.pass(CHECK_INS_KEPT_FOR);
    assert_eq!(removed(&w.tick()), vec![failed.to_string()]);
}

/// `kept_for` alone (no `kept_most`): archived check-ins go as they age
/// past it, the oldest first, the younger kept.
#[test]
fn kept_for_alone_removes_archived_check_ins_as_they_age() {
    let keep = CheckInRetention { idle_grace: None, kept_most: None, ..CheckInRetention::default() };
    let mut w = world(keep);
    let (launch, _) = busy(&mut w, "Spring launch");
    let done: Vec<ThreadId> = (0..3).map(|_| done_check_in(&mut w, &launch)).collect();
    w.ok(w.member(), set_check_in(&launch, Some(0)));
    // The last one archived a minute short of its retention.
    w.pass(CHECK_INS_KEPT_FOR - MINUTE);
    let events = w.tick();
    assert_eq!(removed(&events), vec![done[0].to_string(), done[1].to_string()]);
    assert_eq!(state(&w, &done[2]), ThreadState::Archived);
    w.pass(MINUTE);
    assert_eq!(removed(&w.tick()), vec![done[2].to_string()]);
}

/// The archive side's `at_most`: a sweep archives at most that many idle
/// check-ins, the longest idle first; the next sweep goes on.
#[test]
fn a_sweep_archives_at_most_its_share_the_longest_idle_first() {
    let keep = CheckInRetention { at_most: 2, kept_for: None, kept_most: None, ..CheckInRetention::default() };
    let mut w = world(keep);
    let (launch, _) = busy(&mut w, "Spring launch");
    // Cut short, all but the last: a failed one is retired as the next opens.
    let mut failed: Vec<ThreadId> = (0..2).map(|_| interrupted_check_in(&mut w, &launch)).collect();
    failed.push(failed_check_in(&mut w, &launch));
    w.ok(w.member(), set_check_in(&launch, Some(0)));
    w.pass(CHECK_IN_IDLE_GRACE);
    assert_eq!(archived(&w.tick()), vec![failed[0].to_string(), failed[1].to_string()]);
    assert_eq!(state(&w, &failed[2]), ThreadState::Warm);
    assert_eq!(archived(&w.tick()), vec![failed[2].to_string()]);
}

/// A check-in waiting in the queue for its Hive role's room is never
/// archived, however long it waits.
#[test]
fn a_check_in_waiting_in_the_queue_is_kept() {
    let mut w = world(CheckInRetention::default());
    let (launch, _) = busy(&mut w, "Spring launch");
    // Cut short: a failed one is retired as the next opens.
    let waiting = interrupted_check_in(&mut w, &launch);
    let running = next_check_in(&mut w, &launch);
    w.ok(w.member(), set_check_in(&launch, Some(0)));
    run(&mut w, &running);
    let hive_role = w.project_role(&launch, ProjectRole::Hive);
    w.ok(
        w.member(),
        Command::RoleUpdate(RoleUpdate {
            stuck_if_silent: None,
            role: hive_role,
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
            text: None,
            clear: Vec::new(),
            reads_only: None,
            auto_dispatch: None,
            target: None,
            context_window: None,
            auto_compact_cold_over: None,
            auto_rotate_over: None,
            prompt_cache_ttl: None,
            speed: None,
            source: None,
        }),
    );
    let wanted = w.hub(Command::HubTurnWanted(TurnWanted { thread: waiting.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    assert!(matches!(wanted.output, Output::Queued { .. }), "{:?}", wanted.output);
    assert!(w.store.find::<QueueEntry>(&Runner::Thread { thread: waiting.clone() }.key()).unwrap().is_some());
    w.pass(CHECK_IN_IDLE_GRACE);
    let events = w.tick();
    assert!(archived_why(&events, &waiting).is_none(), "{events:?}");
    assert_ne!(state(&w, &waiting), ThreadState::Archived);
}

/// A check-in with lines to tell on is kept while its project is paused,
/// so the worker its lines open can run; resumed, it goes and they are
/// told on.
#[test]
fn a_check_in_with_lines_waits_for_its_project_to_be_active() {
    let mut w = world(CheckInRetention::default());
    let (launch, _) = busy(&mut w, "Spring launch");
    let failed = failed_check_in(&mut w, &launch);
    w.ok(w.member(), set_check_in(&launch, Some(0)));
    put_back_lines(&mut w, &failed, &["The venue cancelled the launch night"]);
    w.ok(w.member(), Command::ProjectPause(ProjectPause { project: launch.clone(), reason: "Waiting on the launch date".into(), keep: Keep::default() }));
    w.pass(CHECK_IN_IDLE_GRACE);
    let events = w.tick();
    assert!(archived_why(&events, &failed).is_none(), "{events:?}");
    assert_ne!(state(&w, &failed), ThreadState::Archived);

    w.ok(w.member(), Command::ProjectResume(OnProject { project: launch.clone() }));
    let events = w.tick();
    assert!(archived_why(&events, &failed).is_some(), "{events:?}");
    let fresh = live_worker(&w, &launch).expect("told on once the project is active");
    assert!(told_lines(&fresh).iter().any(|l| l.contains("The venue cancelled the launch night")));
}

fn stop(project: &ProjectId) -> Command {
    Command::ProjectStop(ProjectPause { project: project.clone(), reason: "Waiting on the launch date".into(), keep: Keep::default() })
}

fn start(project: &ProjectId) -> Command {
    Command::ProjectStart(OnProject { project: project.clone() })
}

/// A check-in its project's stop cut short and parked, nothing waiting in
/// it, is kept while the project is stopped or paused, however long, and
/// goes at the first sweep once it is active again: nothing else would ever
/// end it.
#[test]
fn a_parked_check_in_goes_once_its_project_is_active_again() {
    let mut w = world(CheckInRetention::default());
    let (launch, _) = busy(&mut w, "Spring launch");
    let parked = next_check_in(&mut w, &launch);
    w.ok(w.member(), set_check_in(&launch, Some(0)));
    run(&mut w, &parked);
    w.ok(w.member(), stop(&launch));
    let row = thread_row(&w, &parked).unwrap();
    assert_eq!((row.state, row.queued.len()), (ThreadState::Parked, 0), "the premise");

    w.pass(2 * CHECK_IN_IDLE_GRACE);
    let events = w.tick();
    assert!(archived(&events).is_empty(), "its project is stopped: {events:?}");
    assert_eq!(state(&w, &parked), ThreadState::Parked);

    w.ok(w.member(), start(&launch));
    w.ok(w.member(), Command::ProjectPause(ProjectPause { project: launch.clone(), reason: "Not yet".into(), keep: Keep::default() }));
    let events = w.tick();
    assert!(archived(&events).is_empty(), "its project is paused: {events:?}");

    w.ok(w.member(), Command::ProjectResume(OnProject { project: launch.clone() }));
    let events = w.tick();
    assert!(archived_why(&events, &parked).is_some_and(|why| why.contains("interrupted")), "{events:?}");
    assert!(events_of(&events, EventKind::ThreadCreated).is_empty(), "nothing waited, nothing is told");
}

/// Its grace counts from when it was parked, though its last turn ended
/// well before: a project stopped and started again at once takes nothing.
#[test]
fn a_parked_check_ins_grace_counts_from_its_parking() {
    let mut w = world(CheckInRetention::default());
    let (launch, _) = busy(&mut w, "Spring launch");
    let parked = interrupted_check_in(&mut w, &launch);
    w.ok(w.member(), set_check_in(&launch, Some(0)));
    w.pass(CHECK_IN_IDLE_GRACE - MINUTE);
    w.ok(w.member(), stop(&launch));
    w.ok(w.member(), start(&launch));
    assert_eq!(state(&w, &parked), ThreadState::Parked, "the premise: starting wakes nothing");

    w.pass(CHECK_IN_IDLE_GRACE - MINUTE);
    let events = w.tick();
    assert!(archived(&events).is_empty(), "not before its grace: {events:?}");
    w.pass(MINUTE);
    let events = w.tick();
    assert!(archived_why(&events, &parked).is_some(), "{events:?}");
}

/// A parked check-in is kept, its project active again, while anything
/// waits in it (what the hub told it too: that wakes it) or could still come
/// back to it: an open ask of its own, a board watch, a pending wake, a job
/// still queued. Once that is over, it goes.
#[test]
fn a_parked_check_in_that_anything_waits_in_or_holds_is_kept() {
    let mut w = world(CheckInRetention::default());
    heavy_provider(&mut w);
    let (launch, _) = busy(&mut w, "Spring launch");

    let asked = next_check_in(&mut w, &launch);
    run(&mut w, &asked);
    raise(&mut w, &asked, "Book the bigger venue?");
    end(&mut w, &asked, HowEnded::Interrupted);

    let watching = next_check_in(&mut w, &launch);
    run(&mut w, &watching);
    w.ok(World::agent(&watching), Command::BoardWatch(BoardWatchArgs { scope: Some("*".into()), on: vec![WatchOn::Post], ..BoardWatchArgs::default() }));
    end(&mut w, &watching, HowEnded::Interrupted);

    let waking = next_check_in(&mut w, &launch);
    run(&mut w, &waking);
    w.ok(
        World::agent(&waking),
        Command::WakeSet(WakeSet { id: None, target: WakeTarget::Thread { thread: waking.clone() }, due_at: Some(w.now + 30 * DAY), event: None }),
    );
    end(&mut w, &waking, HowEnded::Interrupted);

    let jobbing = next_check_in(&mut w, &launch);
    run(&mut w, &jobbing);
    let job = starts_job(&mut w, &jobbing, Some(false));
    end(&mut w, &jobbing, HowEnded::Interrupted);

    let bare = interrupted_check_in(&mut w, &launch);
    w.ok(w.member(), set_check_in(&launch, Some(0)));

    // Each in a project of its own: an idle check-in is its project's next
    // one too, whose turn would take what waits in it.
    let (autumn, _) = busy(&mut w, "Autumn launch");
    let told = interrupted_check_in(&mut w, &autumn);
    w.ok(w.member(), set_check_in(&autumn, Some(0)));
    put_back_lines(&mut w, &told, &["The venue cancelled the launch night"]);

    let (winter, _) = busy(&mut w, "Winter launch");
    let written = interrupted_check_in(&mut w, &winter);
    w.ok(w.member(), set_check_in(&winter, Some(0)));
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: written.clone(), text: "Why did this stop?".into(), mentions: Vec::new(), execution_target: None, draft: None }));

    for project in [&launch, &autumn, &winter] {
        w.ok(w.member(), stop(project));
        w.ok(w.member(), start(project));
    }
    let kept = [&asked, &watching, &waking, &jobbing, &told, &written];
    let all: std::collections::HashSet<&ThreadId> = kept.into_iter().chain([&bare]).collect();
    assert_eq!(all.len(), 7, "the premise: each is a thread of its own");
    for thread in all {
        let row = thread_row(&w, thread).unwrap();
        let waits = thread == &told || thread == &written;
        assert_eq!((row.state, !row.queued.is_empty()), (ThreadState::Parked, waits), "the premise: {thread}");
    }

    w.pass(CHECK_IN_IDLE_GRACE);
    let events = w.tick();
    assert_eq!(archived(&events), vec![bare.to_string()], "only the one with nothing left");
    for thread in kept {
        assert_eq!(state(&w, thread), ThreadState::Parked, "{thread} is kept");
    }

    job_is(&mut w, &job, JobState::Done);
    w.pass(CHECK_IN_IDLE_GRACE);
    let events = w.tick();
    assert_eq!(archived(&events), vec![jobbing.to_string()], "its job is over");
}

/// A check-in with files waiting in its queue (an ask answered with files,
/// put back when its turn failed) is never archived idle: only the words
/// would be told on, and the files would go with the archived queue.
#[test]
fn a_check_in_with_files_waiting_is_kept() {
    let mut w = world(CheckInRetention::default());
    let (launch, _) = busy(&mut w, "Spring launch");
    let failed = failed_check_in(&mut w, &launch);
    w.ok(w.member(), set_check_in(&launch, Some(0)));
    let file = AttachmentMeta { pages: None, encrypted: false,
        id: "att_01ARZ3NDEKTSV4RRFFQ69G5FAW".parse().unwrap(),
        sha256: "00".into(),
        size: 10,
        mime: "image/jpeg".into(),
        declared_mime: None,
        name: "floor-plan.jpg".into(),
        class: AttachmentClass::Image,
        dims: None,
        runs_at: None,
        path: "uploads/floor-plan.jpg".into(),
        derivatives: Vec::new(),
    };
    w.hub(Command::HubSteerFolded(SteerFolded {
        front: true,
        failed: true,
        attachments: vec![file.clone()],
        ..SteerFolded::plain(failed.clone(), "What happened:\n- The owner answered with the floor plan".into(), Actor::Hub, Vec::new(), None)
    }))
    .unwrap();
    assert_eq!(thread_row(&w, &failed).unwrap().queued[0].attachments, vec![file.clone()]);

    w.pass(3 * DAY);
    let events = w.tick();
    assert!(archived_why(&events, &failed).is_none(), "{events:?}");
    assert!(events_of(&events, EventKind::HiveTold).is_empty());
    let row = thread_row(&w, &failed).unwrap();
    assert_ne!(row.state, ThreadState::Archived);
    assert_eq!(row.queued[0].attachments, vec![file], "the files wait where they were");
}

/// `#12307` N3: a hidden check-in of a sealed project, swept once it ages
/// out, keeps its helper outside projects alive, `parent` still naming the
/// removed row. That helper is read through the removed row (lineage kept
/// whole), so it stays its sealed project's work: `always` on its ask is
/// the sealed project's, that project's standing approval covers it, and it
/// is never Home's work (a Home thread's approval of the workspace does not
/// reach it as Home's would, nor does an open project's). An open project's
/// swept check-in's helper stays that project's the same way.
#[test]
fn a_helper_of_a_swept_check_in_is_still_its_projects_work() {
    use pill_record::RecordStore;
    const GATE: &str = "outside";
    let mut w = world(CheckInRetention::default());
    let (client_a, _) = busy(&mut w, "Client A");
    let (launch, _) = busy(&mut w, "Spring launch");

    // Each project's check-in starts a helper outside projects, and fails.
    let mut swept = Vec::new();
    for project in [&client_a, &launch] {
        let check_in = next_check_in(&mut w, project);
        w.ok(w.member(), set_check_in(project, Some(0)));
        run(&mut w, &check_in);
        let mut start = new_thread(None, "Errands for the check-in");
        start.parent = Some(ThreadParent { thread: check_in.clone(), parent_as: ParentAs::Helper });
        let helper: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(start)));
        end(&mut w, &check_in, HowEnded::Failed);
        swept.push((project.clone(), check_in, helper));
    }
    // Client A goes behind a sealed wall (after its check-in ran: no place
    // here reaches a sealed compartment).
    let vault: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Clients".into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: client_a.clone(), compartment: Some(vault) }));
    for (project, ..) in &swept {
        drain(&mut w, project);
    }
    for (_, _, helper) in &swept {
        for message in thread_row(&w, helper).unwrap().queued {
            w.ok(w.member(), Command::ThreadQueuedCancel(QueuedOne { thread: helper.clone(), message: message.id }));
        }
    }

    // Archived past their grace, then removed past their retention.
    w.pass(CHECK_IN_IDLE_GRACE);
    let mut archived_now = Vec::new();
    for _ in 0..3 {
        archived_now.extend(archived(&w.tick()));
    }
    w.pass(CHECK_INS_KEPT_FOR);
    let mut gone = Vec::new();
    for _ in 0..3 {
        gone.extend(removed(&w.tick()));
    }
    for (_, check_in, helper) in &swept {
        assert!(archived_now.contains(&check_in.to_string()), "{check_in} archived: {archived_now:?}");
        assert!(gone.contains(&check_in.to_string()), "{check_in} removed: {gone:?}");
        assert!(thread_row(&w, check_in).is_none());
        assert!(w.store.find_any_thread(check_in.as_str()).unwrap().is_some(), "its row is kept, gone");
        let row = thread_row(&w, helper).expect("a helper that is not hidden outlives its check-in");
        assert_eq!(row.project, None);
        assert_eq!(row.parent, Some(ThreadParent { thread: check_in.clone(), parent_as: ParentAs::Helper }));
    }

    // Asked on a gate, `always` would be its check-in's project's.
    let gated = |w: &mut World, thread: &ThreadId| -> AskId {
        let mut part = PartKind::Approve.example();
        part["id"] = "p1".into();
        made(&w.ok(
            World::agent(thread),
            Command::AskRaise(AskRaise {
                deliverables: Vec::new(),
                retention_sources: Default::default(),
                kept_media: Vec::new(),
                project: None,
                id: None,
                item: None,
                thread: Some(thread.clone()),
                to: None,
                title: "Post the roster?".into(),
                attachments: Vec::new(),
                blocking: false,
                gate: Some(GATE.into()),
                gates: Vec::new(),
                parts: vec![serde_json::from_value(part).unwrap()],
                together: false,
                brief: pill_proto::Brief { context: "A thread asks so its work can go on: this ask is a test fixture.".into(), ..Default::default() },
                blocks: Vec::new(),
            }),
        ))
    };
    let always = |ask: &AskId| Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.clone(), part: "p1".into(), value: AnswerValue::Always { limits: Limits::default() }, through: "the app".into(), note: String::new(), expect_rev: None });
    let covering = |w: &World, thread: &ThreadId| -> Vec<Scope> { w.store.standing_for(thread, GATE, None, w.now).unwrap().into_iter().map(|c| c.rule.scope).collect() };
    let (sealed_helper, open_helper) = (&swept[0].2, &swept[1].2);
    let sealed_ask = gated(&mut w, sealed_helper);
    assert_eq!(w.ask(&sealed_ask).always_scope, Some(AlwaysScope::Project { project: client_a.clone() }), "never the workspace's");
    let open_ask = gated(&mut w, open_helper);
    assert_eq!(w.ask(&open_ask).always_scope, Some(AlwaysScope::Project { project: launch.clone() }));

    // A standing approval of the launch covers its helper, not the sealed one.
    w.ok(w.member(), always(&open_ask));
    assert_eq!(covering(&w, open_helper), vec![Scope::Project { project: launch.clone() }]);
    assert!(covering(&w, sealed_helper).is_empty(), "the launch's approval never reaches behind the wall");
    assert_eq!(w.ask(&sealed_ask).state, AskState::Open);
    // Its own `always` is the sealed project's, and covers it and the
    // project's own thread, never the launch's helper.
    w.ok(w.member(), always(&sealed_ask));
    let sealed_scope = Scope::Project { project: client_a.clone() };
    assert_eq!(covering(&w, sealed_helper), vec![sealed_scope.clone()]);
    let peer = w.thread(Some(&client_a), "Clause redlines");
    assert_eq!(covering(&w, &peer), vec![sealed_scope.clone()]);
    assert_eq!(covering(&w, open_helper), vec![Scope::Project { project: launch.clone() }]);
}

/// What a hidden worker was told that goes back to the hub's local key still
/// does where it is told on, once that worker is archived idle or retired by
/// a fresh one; and what was not marks nothing, told on in the same sweep.
#[test]
fn what_the_local_keys_doing_told_a_worker_keeps_its_mark_as_it_is_told_on() {
    let put_back_as = |w: &mut World, thread: &ThreadId, line: &str, local_key: bool| {
        let folded = SteerFolded { front: true, failed: true, local_key, ..SteerFolded::plain(thread.clone(), format!("What happened:\n- {line}"), Actor::Hub, Vec::new(), None) };
        w.hub(Command::HubSteerFolded(folded)).unwrap();
        assert_eq!(thread_row(w, thread).unwrap().queued[0].local_key, local_key, "the premise");
    };
    let marks = |w: &World, project: &ProjectId, line: &str| -> Vec<bool> {
        let fresh = live_worker(w, project).expect("a fresh check-in");
        fresh.queued.iter().filter(|m| m.text.contains(line)).map(|m| m.local_key).collect()
    };
    // Archived idle, two projects' in one sweep, the marked one either first
    // or last.
    for marked_first in [true, false] {
        let mut w = world(CheckInRetention::default());
        let mut told = Vec::new();
        for (name, marked) in [("Spring launch", marked_first), ("Autumn launch", !marked_first)] {
            let (project, _) = busy(&mut w, name);
            let failed = failed_check_in(&mut w, &project);
            w.ok(w.member(), set_check_in(&project, Some(0)));
            put_back_as(&mut w, &failed, "The venue cancelled", marked);
            told.push((project, failed, marked));
        }
        w.pass(CHECK_IN_IDLE_GRACE + HOUR);
        w.tick();
        for (project, failed, marked) in &told {
            assert_eq!(state(&w, failed), ThreadState::Archived, "the premise");
            assert_eq!(marks(&w, project, "The venue cancelled"), [*marked], "marked first {marked_first}");
        }
    }
    // Retired by the next check-in; with a line of each, both are told on and
    // the key's is marked.
    for lines in [vec![true], vec![false], vec![true, false], vec![false, true]] {
        let mut w = world(CheckInRetention::default());
        let (project, _) = busy(&mut w, "Spring launch");
        let failed = failed_check_in(&mut w, &project);
        for marked in &lines {
            put_back_as(&mut w, &failed, if *marked { "Let the new screen in" } else { "The venue cancelled" }, *marked);
        }
        let fresh = next_check_in(&mut w, &project);
        assert_ne!(fresh, failed);
        assert_eq!(live_worker(&w, &project).map(|t| t.id), Some(fresh), "the premise: retired");
        for marked in &lines {
            let line = if *marked { "Let the new screen in" } else { "The venue cancelled" };
            let kept = marks(&w, &project, line);
            assert_eq!(kept.len(), 1, "{lines:?}: {line}");
            assert!(kept[0] || !marked, "{lines:?}: the key's line is marked");
        }
        if lines == [false] {
            assert_eq!(marks(&w, &project, "The venue cancelled"), [false]);
        }
    }
}

// ------------------------------------------------ what a swept one left

fn command(name: &str, args: serde_json::Value) -> Command {
    serde_json::from_value(serde_json::json!({ "name": name, "args": args })).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// What a thread left behind: an answered ask, a page with a note, and
/// three notices.
struct Left {
    ask: AskId,
    page: PageId,
    note: NoteId,
    notices: [NoticeId; 3],
}

/// `thread` asks, writes a page and notes it, and posts three notices; the
/// member answers.
fn leaves(w: &mut World, thread: &ThreadId) -> Left {
    let ask = raise(w, thread, "Book the bigger venue?");
    let blob = format!("sha256:{}", "a".repeat(64));
    let page: PageId = made(&w.ok(World::agent(thread), command("page.create", serde_json::json!({ "title": "What it found", "kind": "markdown", "blob": blob }))));
    let note = made(&w.ok(World::agent(thread), noted(&page, "Check the count.")));
    let notices = ["The venue is booked", "The chairs are counted", "The band is late"].map(|text| made(&w.ok(World::agent(thread), posted(text, &[]))));
    w.ok(w.member(), yes(&ask));
    Left { ask, page, note, notices }
}

fn noted(page: &PageId, body: &str) -> Command {
    command("note.add", serde_json::json!({ "page": page, "kind": "text", "body": body }))
}

fn posted(text: &str, supersedes: &[&NoticeId]) -> Command {
    command("notice.post", serde_json::json!({ "text": text, "supersedes": supersedes }))
}

fn withdrawn(notice: &NoticeId) -> Command {
    command("notice.withdraw", serde_json::json!({ "notice": notice, "note": "Stale" }))
}

fn past(w: &World, notice: &NoticeId) -> bool {
    w.store.find::<Notice>(notice.as_str()).unwrap().unwrap().past
}

/// A message to `to` that refers to one row.
fn attached(to: &ThreadId, kind: &str, id: &str) -> Command {
    command("thread.send_attached", serde_json::json!({ "thread": to, "text": "Look at this", "refs": [{ "kind": kind, "id": id }] }))
}

/// What a thread left that a message may refer to: its kind, as a reference
/// and as a row, and its id.
fn references(left: &Left) -> [(&'static str, RowKind, String); 3] {
    [("ask", RowKind::Ask, left.ask.to_string()), ("page", RowKind::Page, left.page.to_string()), ("notice", RowKind::Notice, left.notices[2].to_string())]
}

/// The next version of a page, each of its own words.
fn version(page: &PageId, fill: &str) -> Command {
    command("page.add_version", serde_json::json!({ "page": page, "blob": format!("sha256:{}", fill.repeat(64)) }))
}

/// A check-in of `project` that left what [`leaves`] says, archived by the
/// member (no turn is run: a sealed project has no place for one here).
fn left_by_check_in(w: &mut World, project: &ProjectId) -> (ThreadId, Left) {
    let worker = next_check_in(w, project);
    w.ok(w.member(), set_check_in(project, Some(0)));
    let left = leaves(w, &worker);
    drain(w, project);
    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: worker.clone() }));
    (worker, left)
}

/// Every archived check-in ages out, as the hub's sweep has it.
fn swept(w: &mut World, workers: &[&ThreadId]) {
    w.pass(CHECK_INS_KEPT_FOR);
    let mut gone = removed(&w.tick());
    gone.extend(removed(&w.tick()));
    for worker in workers {
        assert!(gone.contains(&worker.to_string()), "{worker} aged out: {gone:?}");
        assert!(thread_row(w, worker).is_none());
        assert!(w.store.find_any_thread(worker.as_str()).unwrap().is_some(), "its row is kept");
    }
}

/// The pages Memory finds of `project` for `viewer` (`curated::pages`).
fn recalled_pages(w: &World, viewer: &ThreadId, project: &ProjectId) -> Vec<PageId> {
    let reach = CuratedReach { viewer_thread: Some(viewer.clone()), projects: vec![(project.clone(), 0)], ..CuratedReach::default() };
    w.store.recall_pages_meta(&reach, None, None, 50).unwrap().into_iter().map(|page| page.id).collect()
}

/// What Memory says of a thread asked for by its id, the id itself put as
/// `<id>`: so two refusals alike but for the id read the same.
fn gate(w: &World, who: &Actor, thread: &ThreadId) -> String {
    w.store.recall_gate(who, thread).expect_err("no transcript is read").to_string().replace(thread.as_str(), "<id>")
}

const GHOST: &str = "thr_01M9A5T4XQ0S44Q5BAK8ENDVZC";
const NO_THREAD: &str = "thread <id> does not exist";
const AGED_OUT: &str = "was an archived hidden check-in worker whose transcript was removed after aging out; its asks, pages, notices, and decisions can still be read directly";

/// What an aged-out check-in left outlives it: its project's threads note
/// its page, address the notes on it and give it a version, Memory finds it,
/// the project's digest names its ask and its Hive may track it. Work across
/// a sealed wall is told no such page, either way, and a thread of another
/// open project reads it but writes nothing on it, as while the check-in was
/// there.
#[test]
fn what_an_aged_out_check_in_left_is_its_projects_still() {
    let mut w = world(CheckInRetention::default());
    let (launch, _) = busy(&mut w, "Spring launch");
    let (vault, _) = busy(&mut w, "Vault");
    let (fair, _) = busy(&mut w, "Book fair");
    let wall: CompartmentId = made(&w.ok(w.member(), command("compartment.create", serde_json::json!({ "name": "Vault", "sealed": true }))));
    w.ok(w.member(), command("project.set_compartment", serde_json::json!({ "project": vault, "compartment": wall })));
    let (hive, inside, elsewhere) = (w.hive(&launch), w.hive(&vault), w.hive(&fair));
    let (worker, left) = left_by_check_in(&mut w, &launch);
    let (walled, behind) = left_by_check_in(&mut w, &vault);
    w.ok(w.member(), set_check_in(&fair, Some(0)));
    let since = w.store.revision();
    // Read as of when it was left: a delta reads back a day at most, and a
    // check-in ages out only after two.
    let left_at = w.now;
    let digest = |w: &World, since: u64, at: Millis| w.store.check_in_digest_since(&launch, Some(Revision(since)), at).unwrap().delta.expect("a delta");
    let answered = digest(&w, 1, left_at).asks_answered_count;
    assert!(answered > 0, "the premise: its ask was answered");
    swept(&mut w, &[&worker, &walled]);

    // Noted, given a version and its notes addressed, by its project.
    let more: NoteId = made(&w.ok(World::agent(&hive), noted(&left.page, "And the tables.")));
    w.ok(World::agent(&hive), version(&left.page, "b"));
    for note in [&left.note, &more] {
        w.ok(World::agent(&hive), command("note.address", serde_json::json!({ "note": note, "how": "Counted." })));
        assert_eq!(w.store.find::<Note>(note.as_str()).unwrap().unwrap().state, NoteState::Addressed);
    }
    // Read, but never written on, from another open project.
    for on in [noted(&left.page, "From elsewhere"), version(&left.page, "c")] {
        assert!(matches!(w.refused(World::agent(&elsewhere), on), Rejected::NotAllowed { .. }));
    }
    // No page at all across the wall, either way.
    for (who, page) in [(&inside, &left.page), (&hive, &behind.page), (&elsewhere, &behind.page)] {
        for on in [noted(page, "Across the wall"), version(page, "c")] {
            let refused = w.refused(World::agent(who), on);
            assert_eq!(refused, Rejected::not_found(RowRef::new(RowKind::Page, page.to_string())), "{who}");
        }
    }
    w.ok(World::agent(&inside), noted(&behind.page, "From inside"));
    // Nor is one ever made in a thread that is gone.
    let made_there = serde_json::json!({ "thread": worker, "title": "Later", "kind": "markdown", "blob": format!("sha256:{}", "d".repeat(64)) });
    assert_eq!(w.refused(World::agent(&hive), command("page.create", made_there)), Rejected::not_found(RowRef::new(RowKind::Thread, worker.to_string())));

    // Memory finds it, on its side of the wall.
    assert_eq!(recalled_pages(&w, &hive, &launch), std::slice::from_ref(&left.page));
    assert_eq!(recalled_pages(&w, &elsewhere, &launch), std::slice::from_ref(&left.page));
    assert_eq!(recalled_pages(&w, &inside, &vault), std::slice::from_ref(&behind.page));
    assert!(recalled_pages(&w, &inside, &launch).is_empty() && recalled_pages(&w, &hive, &vault).is_empty());

    // The digest names its ask as before, and its Hive may track it.
    assert_eq!(digest(&w, 1, left_at).asks_answered_count, answered);
    assert!(digest(&w, since.0, left_at).asks_answered.is_empty(), "nothing was answered since");
    let now = digest(&w, 1, w.now);
    assert_eq!((now.asks_answered_count, now.capped_from_rev), (0, Some(1)), "answered over a day ago: {now:?}");
    let track = |project: &ProjectId, ask: &AskId| command("project.set_check_in_ledger", serde_json::json!({ "project": project, "pending_asks": [{ "ask": ask, "note": "the venue" }] }));
    w.ok(World::agent(&hive), track(&launch, &left.ask));
    let refused = w.refused(World::agent(&hive), track(&launch, &behind.ask));
    assert_eq!(refused, Rejected::not_found(RowRef::new(RowKind::Ask, behind.ask.to_string())));
    // Read for a caller, only where the caller sees what it left.
    let tracked = |w: &World, sees: &dyn Fn(&ThreadId) -> bool| {
        let (digest, _) = w.store.check_in_digest(&launch, w.now, Some(sees), Some(&pill_record::ReadGate::open())).unwrap();
        digest.ledger.pending_asks.len()
    };
    assert_eq!((tracked(&w, &|_| true), tracked(&w, &|thread| thread != &worker)), (1, 0));
}

/// A member's removed thread is no swept check-in: its page and its ask are
/// the member's alone, as they always were, and its id names no thread.
#[test]
fn what_a_removed_thread_left_is_still_the_members_alone() {
    let mut w = world(CheckInRetention::default());
    let (launch, _) = busy(&mut w, "Spring launch");
    let hive = w.hive(&launch);
    // A discussion's ask is the member's to answer, as a check-in's is.
    let plain = w.discussion(&launch, "Old notes");
    let left = leaves(&mut w, &plain);
    drain(&mut w, &launch);
    assert_eq!(recalled_pages(&w, &hive, &launch), std::slice::from_ref(&left.page), "the premise: found while it is there");
    w.ok(w.member(), Command::ThreadRemove(OnThread { thread: plain.clone() }.into()));
    assert!(!w.store.find_any_thread(plain.as_str()).unwrap().expect("its row is kept").origin.is_hidden_hub());

    for on in [noted(&left.page, "Again"), version(&left.page, "b")] {
        assert_eq!(w.refused(World::agent(&hive), on), Rejected::not_found(RowRef::new(RowKind::Page, left.page.to_string())));
    }
    let address = command("note.address", serde_json::json!({ "note": left.note, "how": "Counted." }));
    assert_eq!(w.refused(World::agent(&hive), address), Rejected::not_found(RowRef::new(RowKind::Note, left.note.to_string())));
    assert!(recalled_pages(&w, &hive, &launch).is_empty());
    let track = command("project.set_check_in_ledger", serde_json::json!({ "project": launch, "pending_asks": [{ "ask": left.ask, "note": "the venue" }] }));
    assert_eq!(w.refused(World::agent(&hive), track), Rejected::not_found(RowRef::new(RowKind::Ask, left.ask.to_string())));
    for who in [World::agent(&hive), w.member()] {
        assert_eq!(gate(&w, &who, &plain), NO_THREAD, "{who:?}");
    }
    let [notice, ..] = &left.notices;
    for on in [withdrawn(notice), posted("The venue is off", &[notice])] {
        assert_eq!(w.refused(World::agent(&hive), on), Rejected::not_found(RowRef::new(RowKind::Notice, notice.to_string())));
    }
    assert!(!past(&w, notice));
    for (kind, row, id) in references(&left) {
        for by in [w.member(), World::agent(&hive)] {
            let peer = w.discussion(&launch, "Planning");
            assert_eq!(w.refused(by, attached(&peer, kind, &id)), Rejected::not_found(RowRef::new(row, id.clone())), "{kind}");
        }
    }
}

/// A notice an aged-out check-in posted is put away as while it was there:
/// withdrawn, or superseded by a new one, by its project's Hive that writes,
/// never by a worker of the project nor a Hive that only reads; and across a
/// sealed wall, either way, it is no notice at all.
#[test]
fn an_aged_out_check_ins_notice_is_its_projects_hives_to_put_away() {
    let mut w = world(CheckInRetention::default());
    let (launch, _) = busy(&mut w, "Spring launch");
    let (vault, _) = busy(&mut w, "Vault");
    let wall: CompartmentId = made(&w.ok(w.member(), command("compartment.create", serde_json::json!({ "name": "Vault", "sealed": true }))));
    w.ok(w.member(), command("project.set_compartment", serde_json::json!({ "project": vault, "compartment": wall })));
    let (hive, inside) = (w.hive(&launch), w.hive(&vault));
    let workhorse = w.project_role(&launch, ProjectRole::Workhorse);
    let worker = w.thread_in(&launch, &workhorse, "Book the hall");
    let (open, left) = left_by_check_in(&mut w, &launch);
    let (walled, behind) = left_by_check_in(&mut w, &vault);
    swept(&mut w, &[&open, &walled]);

    let [first, second, third] = &left.notices;
    let hive_role = w.project_role(&launch, ProjectRole::Hive);
    let only_reads = |w: &mut World, on: bool| w.ok(w.member(), command("role.update", serde_json::json!({ "role": hive_role, "reads_only": on })));
    only_reads(&mut w, true);
    for who in [&worker, &hive] {
        for on in [withdrawn(first), posted("The venue is off", &[first])] {
            let refused = w.refused(World::agent(who), on);
            assert!(matches!(refused, Rejected::NotAllowed { .. }), "{who}: {refused}");
        }
    }
    only_reads(&mut w, false);
    for (who, notice) in [(&inside, first), (&hive, &behind.notices[0]), (&worker, &behind.notices[0])] {
        for on in [withdrawn(notice), posted("Across the wall", &[notice])] {
            assert_eq!(w.refused(World::agent(who), on), Rejected::not_found(RowRef::new(RowKind::Notice, notice.to_string())), "{who}");
        }
    }
    assert!(left.notices.iter().chain(&behind.notices).all(|notice| !past(&w, notice)), "none is put away by a refusal");

    w.ok(World::agent(&hive), withdrawn(first));
    w.ok(World::agent(&hive), posted("The chairs are short", &[second]));
    w.ok(World::agent(&inside), withdrawn(&behind.notices[0]));
    assert_eq!([first, second, third].map(|notice| past(&w, notice)), [true, true, false]);
    assert!(past(&w, &behind.notices[0]));
}

/// A message may refer to an ask, a page or a notice an aged-out check-in
/// left, sent by the member or by a thread of its project to another, and
/// is refused whole as no such row where the receiver is across a sealed
/// wall from it. The check-in itself is no thread to refer to.
#[test]
fn a_message_may_refer_to_what_an_aged_out_check_in_left() {
    let mut w = world(CheckInRetention::default());
    let (launch, _) = busy(&mut w, "Spring launch");
    let (vault, _) = busy(&mut w, "Vault");
    let wall: CompartmentId = made(&w.ok(w.member(), command("compartment.create", serde_json::json!({ "name": "Vault", "sealed": true }))));
    w.ok(w.member(), command("project.set_compartment", serde_json::json!({ "project": vault, "compartment": wall })));
    let (hive, inside) = (w.hive(&launch), w.hive(&vault));
    let peer = w.discussion(&launch, "Planning");
    let (open, left) = left_by_check_in(&mut w, &launch);
    let (walled, behind) = left_by_check_in(&mut w, &vault);
    swept(&mut w, &[&open, &walled]);

    let queued = |w: &World, id: &str| thread_row(w, &peer).unwrap().queued.iter().filter(|message| message.text.contains(id)).count();
    for (kind, _, id) in references(&left) {
        w.ok(w.member(), attached(&peer, kind, &id));
        w.ok(World::agent(&hive), attached(&peer, kind, &id));
        assert!(queued(&w, &id) > 0, "{kind}: the message says which it is");
    }
    for (kind, _, id) in references(&behind) {
        w.ok(w.member(), attached(&inside, kind, &id));
    }
    for (to, from) in [(&inside, &left), (&peer, &behind)] {
        for (kind, row, id) in references(from) {
            assert_eq!(w.refused(w.member(), attached(to, kind, &id)), Rejected::not_found(RowRef::new(row, id.clone())), "{kind}, across the wall");
        }
    }
    for (kind, row, id) in references(&behind) {
        assert_eq!(w.refused(World::agent(&hive), attached(&peer, kind, &id)), Rejected::not_found(RowRef::new(row, id.clone())), "{kind}, from a thread that does not see it");
    }
    assert_eq!(w.refused(w.member(), attached(&peer, "thread", open.as_str())), Rejected::not_found(RowRef::new(RowKind::Thread, open.to_string())));
}

/// Memory asked for an aged-out check-in by its id says what became of it to
/// whoever may read what it left, that its project keeps no memory where it
/// keeps none, and to everyone else, word for word, that there is no such
/// thread.
#[test]
fn memory_says_what_became_of_an_aged_out_check_in_only_to_who_sees_it() {
    let mut w = world(CheckInRetention::default());
    let (launch, _) = busy(&mut w, "Spring launch");
    let (vault, _) = busy(&mut w, "Vault");
    let (quiet, _) = busy(&mut w, "Quiet");
    let wall: CompartmentId = made(&w.ok(w.member(), command("compartment.create", serde_json::json!({ "name": "Vault", "sealed": true }))));
    w.ok(w.member(), command("project.set_compartment", serde_json::json!({ "project": vault, "compartment": wall })));
    let (hive, inside, hushed) = (w.hive(&launch), w.hive(&vault), w.hive(&quiet));
    let home = w.thread(None, "Errands");
    let (open, _) = left_by_check_in(&mut w, &launch);
    let (walled, _) = left_by_check_in(&mut w, &vault);
    let (forgotten, _) = left_by_check_in(&mut w, &quiet);
    assert!(w.store.recall_gate(&World::agent(&hive), &open).is_ok(), "the premise: read while it is there");
    let asked = w.ok(w.member(), command("project.set_memory", serde_json::json!({ "project": quiet, "on": false })));
    if let Output::Raised { ask } = &asked.output {
        w.ok(w.member(), yes(&ask.id));
    }
    swept(&mut w, &[&open, &walled, &forgotten]);

    let ghost: ThreadId = GHOST.parse().unwrap();
    let (aged_out, no_memory) = (format!("thread <id> {AGED_OUT}"), "memory is off for the project of <id>: its sessions are not found");
    let (hive, inside, home, member) = (World::agent(&hive), World::agent(&inside), World::agent(&home), w.member());
    for (who, thread, said) in [
        (&hive, &open, aged_out.as_str()),
        (&home, &open, aged_out.as_str()),
        (&member, &open, aged_out.as_str()),
        (&inside, &walled, aged_out.as_str()),
        (&member, &walled, aged_out.as_str()),
        (&Actor::Hub, &walled, aged_out.as_str()),
        (&hive, &forgotten, no_memory),
        (&member, &forgotten, no_memory),
        (&hive, &walled, NO_THREAD),
        (&home, &walled, NO_THREAD),
        (&inside, &open, NO_THREAD),
        (&inside, &forgotten, NO_THREAD),
        (&hive, &ghost, NO_THREAD),
        (&member, &ghost, NO_THREAD),
    ] {
        assert!(gate(&w, who, thread).contains(said), "{who:?} asking of {thread}: {}", gate(&w, who, thread));
    }
    assert_eq!(gate(&w, &hive, &walled), gate(&w, &hive, &ghost), "never told from an id that names nothing");
    // Its own project keeping no memory, a thread is told only that.
    let refused = gate(&w, &World::agent(&hushed), &open);
    assert!(refused.contains("memory is off for the thread's project"), "{refused}");
    // It is no hit of Memory's either way, nor listed.
    let index = w.store.threads_index(&member, &ThreadsIndexArgs { all_projects: true, limit: 200, ..ThreadsIndexArgs::default() }, w.now).unwrap();
    assert!(index.threads.iter().all(|entry| entry.thread != open && entry.thread != walled));
}
