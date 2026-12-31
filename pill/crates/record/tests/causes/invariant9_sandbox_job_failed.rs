//! Invariant 9 for a failed sandbox job: the hub's
//! `project.sandbox_job_failed` is judged by the job it names.
//!
//! The event is about the project (not the job) and says no `routine`, so
//! without looking at the job a routine's failed sandbox job would set off
//! an `on: project.sandbox_job_failed` routine. A job that is a routine's
//! run's (its thread a routine's, started on a routine's turn, or started
//! on a yes to an ask a routine's run raised, `Job::from_routine`) sets
//! none off, also once the routine's turn has ended and a person's turn has
//! run since, and once its `job.asked` is pruned. A job that is gone, or a
//! `job` that names none, fails closed for the hub.
//!
//! A person's failed job, and a failure that names no job, still set
//! routines off; and every failure still counts toward the project's Hive
//! micro check-in.
//!
//! Run with `cargo test -p pill-record --test causes invariant9_sandbox_job_failed::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::{RecordStore, SqliteStore, SANDBOX_FAILURES_MOST};

// ------------------------------------------------------------- the world

struct TempDir(std::path::PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Ops {
    /// Kept for as long as the test runs: the record lives in it.
    _dir: TempDir,
    path: std::path::PathBuf,
    ops: ProjectId,
    hive: ThreadId,
    /// A role whose approvals ask before commands: its threads' sandbox
    /// jobs are asked of Hive.
    careful: RoleId,
}

/// A project with its Hive, room for every thread's turn, a sandbox
/// provider for heavy jobs, and a careful role, kept on disk so the test
/// can write the record as pruning left it.
fn world(name: &str) -> (World, Ops) {
    let dir = std::env::temp_dir().join(format!(
        "pill-inv9-sandbox-failed-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut w = World::with(SqliteStore::open(&path).unwrap());
    let ops = w.project("Ops");
    let hive = w.hive(&ops);
    let office = w.place("The office machine", 16);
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
    let careful = w.role("Careful", |r| {
        r.scope = Scope::Project { project: ops.clone() };
        r.asks_first = Some(AsksFirst::Commands);
    });
    (w, Ops { _dir: TempDir(dir), path, ops, hive, careful })
}

fn in_project(project: &ProjectId) -> Scope {
    Scope::Project { project: project.clone() }
}

fn thread_row(w: &World, thread: &ThreadId) -> Thread {
    w.store.find::<Thread>(thread.as_str()).unwrap().unwrap()
}

fn job_row(w: &World, job: &JobId) -> Job {
    w.store.find::<Job>(job.as_str()).unwrap().unwrap()
}

fn project_row(w: &World, project: &ProjectId) -> Project {
    w.store.find::<Project>(project.as_str()).unwrap().unwrap()
}

/// A routine of the project that turns in a thread of its own, run once:
/// its thread.
fn routine_thread(w: &mut World, project: &ProjectId) -> (RoutineId, ThreadId) {
    let create = RoutineCreate {
        id: None,
        scope: in_project(project),
        name: "Maker".into(),
        note: String::new(),
        reads: None,
        when: RoutineWhen::Manual,
        does: RoutineDoes::Turn { text: "Run the suite.".into(), thread: None, role: None, to: RoutineTarget::SameThread, model: None, harness: None, effort: None, speed: None },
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

fn wants(thread: &ThreadId, person_waiting: bool) -> Command {
    Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting, move_up_only_if_queued: false })
}

/// A thread on a turn that took the member's own message.
fn on_his_turn(w: &mut World, thread: &ThreadId) {
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: thread.clone(), text: "Keep going".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    assert_eq!(w.hub(wants(thread, true)).unwrap().output, Output::Started, "{thread} starts at once");
    let row = thread_row(w, thread);
    assert!(matches!((&row.state, &row.turn_by), (ThreadState::Running, Some(Actor::Member { .. }))), "{row:?}");
    assert!(row.turn_routine.is_none(), "his turn: {row:?}");
}

/// A turn the hub starts on its own message (no word of the member's, no
/// routine's): what it asks for is asked.
fn on_the_hubs_turn(w: &mut World, thread: &ThreadId) {
    w.hub(Command::HubSteerFolded(SteerFolded::plain(thread.clone(), "Keep going".into(), Actor::Hub, Vec::new(), None))).unwrap();
    assert_eq!(w.hub(wants(thread, true)).unwrap().output, Output::Started, "{thread} starts at once");
    let row = thread_row(w, thread);
    assert!(matches!((&row.state, &row.turn_by), (ThreadState::Running, Some(Actor::Hub))), "{row:?}");
    assert!(row.turn_routine.is_none(), "no routine's turn: {row:?}");
}

/// A thread's turn takes what waits for it: started at once.
fn its_turn(w: &mut World, thread: &ThreadId) -> Thread {
    assert_eq!(w.hub(wants(thread, false)).unwrap().output, Output::Started, "{thread} starts at once");
    thread_row(w, thread)
}

/// Ends the turn a thread runs, its message taken.
fn turn_over(w: &mut World, thread: &ThreadId) {
    if let Some(took) = thread_row(w, thread).may_take().map(str::to_owned) {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: took })).unwrap();
    }
    w.hub(Command::HubTurnEnded(OnThread { thread: thread.clone() })).unwrap();
}

/// A person's whole turn on `thread`, after whatever ran before it.
fn his_turn_runs(w: &mut World, thread: &ThreadId) {
    on_his_turn(w, thread);
    turn_over(w, thread);
}

/// `worker` on the turn a routine's thread's question to it started.
fn on_a_routines_question(w: &mut World, routine_thread: &ThreadId, maker: &RoutineId, worker: &ThreadId) {
    let ask = ThreadAskPeer { thread: worker.clone(), text: "Can you run the suite?".into(), blocking: false, wait: None };
    w.ok(World::agent(routine_thread), Command::ThreadAskPeer(ask));
    assert_eq!(its_turn(w, worker).turn_routine.as_ref(), Some(maker), "the turn the routine's question started");
}

// ----------------------------------------------------------------- jobs

fn sandbox_job(thread: &ThreadId) -> Command {
    Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: thread.clone(), command: "cargo test --locked".into(), place: None, sandbox: Some(JobSandbox::default()), notify_on_end: None, node: None, folder: None, if_allowed: false })
}

fn raised(applied: &Applied) -> Ask {
    match &applied.output {
        Output::Raised { ask } => (**ask).clone(),
        other => panic!("no ask was raised: {other:?}"),
    }
}

fn created(applied: &Applied) -> JobId {
    match &applied.output {
        Output::Created { row } if row.kind == RowKind::Job => JobId::parse(&row.id).unwrap(),
        other => panic!("no job was made: {other:?}"),
    }
}

fn answer(ask: &Ask, value: AnswerValue) -> Command {
    Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.id.clone(), part: ask.parts[0].id.clone(), value, through: "the app".into(), note: String::new(), expect_rev: None })
}

/// The job kept in an ask's change, as the record holds the ask now.
fn kept_job(w: &World, ask: &AskId) -> JobStart {
    match &w.ask(ask).parts[0].spec {
        PartSpec::Change { of: Some(ChangeOf::Setting { command }), .. } => match &**command {
            Command::JobStart(job) => job.clone(),
            other => panic!("{other:?}"),
        },
        other => panic!("{other:?}"),
    }
}

/// The hub's start of Hive's yes: the job sent again as the hub's own.
fn hub_starts(w: &mut World, ask: &Ask) -> Applied {
    let job = kept_job(w, &ask.id);
    let envelope = Envelope::new(format!("setting-approved:{}:{}", ask.id, ask.parts[0].id), Actor::Hub, Command::JobStart(job));
    w.store.apply(&envelope, w.now).unwrap()
}

/// The hub says the job is running.
fn runs(w: &mut World, job: &JobId) {
    w.hub(Command::HubJobState(JobStateSet { job: job.clone(), state: JobState::Running, exit_code: None, reason: None, placement: None, output_bytes: 0, output_tail: None, sandbox_id: None, sandbox_destroyed: false })).unwrap();
}

/// The hub says one of the project's sandbox jobs failed (naming `job`,
/// or none): the seq of its `project.sandbox_job_failed`, and what it did.
fn fails(w: &mut World, project: &ProjectId, job: Option<&str>) -> (u64, Applied) {
    let job = job.map(|j| JobId::parse(j).unwrap());
    let applied = w.hub(Command::HubSandboxJobFailed(SandboxJobFailed { project: project.clone(), job, queue: None })).unwrap();
    let row = RowRef::new(RowKind::Project, project.as_str());
    let found: Vec<&Event> = applied.events.iter().filter(|e| e.kind == EventKind::ProjectSandboxJobFailed && e.row == row).collect();
    assert_eq!(found.len(), 1, "one project.sandbox_job_failed: {:?}", applied.events);
    (found[0].seq, applied)
}

// ------------------------------------------------------------ the check

/// A new routine of the workspace on `project.sandbox_job_failed`, set off
/// by event `seq`.
fn trigger(w: &mut World, seq: u64) -> Result<Applied, Rejected> {
    let name = EventKind::ProjectSandboxJobFailed.as_str();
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

/// A run of a new routine by hand, started with event `seq` as its cause.
fn run_started(w: &mut World, seq: u64) -> Result<Applied, Rejected> {
    let n = w.store.all::<Routine>().unwrap().len();
    let create = RoutineCreate { id: None, scope: Scope::Workspace, name: format!("By hand {n}"), note: String::new(), reads: None, when: RoutineWhen::Manual, does: RoutineDoes::turn("Look."), settings: RoutineSettings::default(), gate: None };
    let routine: RoutineId = made(&w.ok(w.member(), Command::RoutineCreate(create)));
    w.hub(Command::HubRunStarted(RunStart { id: None, routine, asked: false, cause: Some(seq) }))
}

/// Invariant 9's refusal.
const NEVER: &str = "a routine's run never sets off a routine";

/// Whether `result` is invariant 9's refusal.
fn refused_as_a_routines(result: &Result<Applied, Rejected>) -> bool {
    matches!(result, Err(Rejected::NotAllowed { reason }) if reason.contains(NEVER))
}

/// Event `seq` is a routine's run's doing: it sets off no routine, refused
/// as such, nor starts a run as its cause.
fn never_sets_off(w: &mut World, seq: u64, what: &str) {
    let refused = trigger(w, seq);
    assert!(refused_as_a_routines(&refused), "{what}: project.sandbox_job_failed {seq} sets a routine off: {refused:?}");
    let refused = run_started(w, seq);
    assert!(refused_as_a_routines(&refused), "{what}: project.sandbox_job_failed {seq} starts a run as its cause: {refused:?}");
}

/// Event `seq` is a person's doing: it sets a routine off, and starts a
/// run as its cause.
fn sets_off(w: &mut World, seq: u64, what: &str) {
    match trigger(w, seq) {
        Ok(ran) => assert!(matches!(ran.output, Output::Created { .. }), "{what}: project.sandbox_job_failed {seq}: {:?}", ran.output),
        Err(refused) => panic!("{what}: project.sandbox_job_failed {seq} sets off no routine: {refused:?}"),
    }
    if let Err(refused) = run_started(w, seq) {
        panic!("{what}: project.sandbox_job_failed {seq} starts no run as its cause: {refused:?}");
    }
}

// --------------------------------------- 1. a routine's own thread's job

#[test]
fn a_routines_threads_failed_sandbox_job_sets_off_no_routine() {
    let (mut w, o) = world("routine-thread");
    let (_maker, its_thread) = routine_thread(&mut w, &o.ops);
    let job = created(&w.ok(World::agent(&its_thread), sandbox_job(&its_thread)));
    runs(&mut w, &job);
    let (seq, _) = fails(&mut w, &o.ops, Some(job.as_str()));
    never_sets_off(&mut w, seq, "a routine's thread's sandbox job");
}

// ------------------- 2. started on a yes to a routine's ask, much later

#[test]
fn a_failed_sandbox_job_started_on_a_yes_to_a_routines_ask_sets_off_no_routine() {
    let (mut w, o) = world("approved");
    let (maker, its_thread) = routine_thread(&mut w, &o.ops);
    let worker = w.thread_in(&o.ops, &o.careful, "Careful");
    on_a_routines_question(&mut w, &its_thread, &maker, &worker);
    let ask = raised(&w.ok(World::agent(&worker), sandbox_job(&worker)));
    assert!(ask.for_hive.is_some(), "asked of Hive: {ask:?}");
    assert_eq!(w.ask(&ask.id).from_routine.as_ref(), Some(&maker), "the ask keeps the routine");
    // The routine's turn ends, and a person's turn runs after it.
    turn_over(&mut w, &worker);
    his_turn_runs(&mut w, &worker);

    // A Hive on no routine's turn says yes; the hub starts it.
    w.ok(World::agent(&o.hive), answer(&ask, AnswerValue::Yes));
    let job = created(&hub_starts(&mut w, &ask));
    assert_eq!(job_row(&w, &job).from_routine.as_ref(), Some(&maker), "the job keeps the routine");
    runs(&mut w, &job);
    let (seq, _) = fails(&mut w, &o.ops, Some(job.as_str()));
    never_sets_off(&mut w, seq, "a sandbox job started on a yes to a routine's ask");

    // Its `job.asked` pruned: the job's own mark holds.
    let raw = rusqlite::Connection::open(&o.path).unwrap();
    let pruned = raw.execute("DELETE FROM events WHERE row_kind = ?1 AND row_id = ?2 AND kind = ?3", [RowKind::Job.as_str(), job.as_str(), EventKind::JobAsked.as_str()]).unwrap();
    assert_eq!(pruned, 1, "its job.asked was there to prune");
    drop(raw);
    let (seq, _) = fails(&mut w, &o.ops, Some(job.as_str()));
    never_sets_off(&mut w, seq, "a sandbox job started on a yes to a routine's ask, its job.asked pruned");
}

// --------------- 3. started on a routine's turn in a thread people share

#[test]
fn a_failed_sandbox_job_a_routines_turn_started_sets_off_no_routine_after_a_persons_turn() {
    let (mut w, o) = world("shared");
    let (maker, its_thread) = routine_thread(&mut w, &o.ops);
    let shared = w.thread(Some(&o.ops), "Shared work");
    on_a_routines_question(&mut w, &its_thread, &maker, &shared);
    // Started at once, on no yes: the job keeps the routine all the same.
    let job = created(&w.ok(World::agent(&shared), sandbox_job(&shared)));
    assert_eq!(job_row(&w, &job).from_routine.as_ref(), Some(&maker), "the job keeps the routine");
    runs(&mut w, &job);
    // The routine's turn ends, and a person's turn runs after it.
    turn_over(&mut w, &shared);
    his_turn_runs(&mut w, &shared);

    let (seq, _) = fails(&mut w, &o.ops, Some(job.as_str()));
    never_sets_off(&mut w, seq, "a sandbox job a routine's turn started, after a person's turn");

    // As an older hub kept the job, with no routine on its row nor on its
    // `job.asked`: that `job.asked`, made by the thread on the routine's
    // turn, still says whose it is.
    let raw = rusqlite::Connection::open(&o.path).unwrap();
    let changed = raw.execute("UPDATE r_job SET body = json_remove(body, '$.from_routine') WHERE id = ?1", [job.as_str()]).unwrap();
    assert_eq!(changed, 1, "{job} is there to rewrite");
    let changed = raw
        .execute(
            "UPDATE events SET detail = json_remove(detail, '$.routine') WHERE row_kind = ?1 AND row_id = ?2 AND kind = ?3",
            [RowKind::Job.as_str(), job.as_str(), EventKind::JobAsked.as_str()],
        )
        .unwrap();
    assert_eq!(changed, 1, "its job.asked is there to rewrite");
    drop(raw);
    assert_eq!(job_row(&w, &job).from_routine, None, "no routine on the row");
    let (seq, _) = fails(&mut w, &o.ops, Some(job.as_str()));
    never_sets_off(&mut w, seq, "a sandbox job a routine's turn started, kept by an older hub");
}

// ----------------------------------------- 4. a job that is gone, or none

#[test]
fn a_failure_naming_a_job_that_is_gone_fails_closed() {
    let (mut w, o) = world("gone");
    let (seq, _) = fails(&mut w, &o.ops, Some("job_01JD0000000000000000000099"));
    never_sets_off(&mut w, seq, "a failed job the record does not keep");
}

#[test]
fn a_failure_whose_job_is_no_job_id_fails_closed() {
    let (mut w, o) = world("malformed");
    for (n, bad) in [r#"{"job": 42, "recent": 1}"#, r#"{"job": "", "recent": 1}"#, r#"{"job": {"id": "job_01JD0000000000000000000001"}, "recent": 1}"#, "not-json"].into_iter().enumerate() {
        let (seq, _) = fails(&mut w, &o.ops, None);
        let raw = rusqlite::Connection::open(&o.path).unwrap();
        let changed = raw.execute("UPDATE events SET detail = ?1 WHERE seq = ?2", rusqlite::params![bad, seq as i64]).unwrap();
        assert_eq!(changed, 1, "event {seq} is there to rewrite");
        drop(raw);
        never_sets_off(&mut w, seq, &format!("a failure whose job is {bad} ({n})"));
    }
}

// ---------------------------------------------------- 5. a person's job

#[test]
fn a_persons_failed_sandbox_job_still_sets_routines_off() {
    let (mut w, o) = world("persons");
    // The member's own job.
    let errands = w.thread(Some(&o.ops), "Errands");
    let job = created(&w.ok(w.member(), sandbox_job(&errands)));
    runs(&mut w, &job);
    let (seq, _) = fails(&mut w, &o.ops, Some(job.as_str()));
    sets_off(&mut w, seq, "the member's own sandbox job");

    // A job a thread started on his turn, on a thread a routine's turn once
    // ran in.
    let (maker, its_thread) = routine_thread(&mut w, &o.ops);
    on_a_routines_question(&mut w, &its_thread, &maker, &errands);
    turn_over(&mut w, &errands);
    on_his_turn(&mut w, &errands);
    let job = created(&w.ok(World::agent(&errands), sandbox_job(&errands)));
    runs(&mut w, &job);
    turn_over(&mut w, &errands);
    let (seq, _) = fails(&mut w, &o.ops, Some(job.as_str()));
    sets_off(&mut w, seq, "a sandbox job started on a person's turn");

    // Hive's yes to an ask raised on a turn no routine touched (the hub's:
    // on the member's own word it would start at once, as him).
    let worker = w.thread_in(&o.ops, &o.careful, "Careful");
    on_the_hubs_turn(&mut w, &worker);
    let ask = raised(&w.ok(World::agent(&worker), sandbox_job(&worker)));
    assert_eq!(w.ask(&ask.id).from_routine, None, "a person's ask");
    w.ok(World::agent(&o.hive), answer(&ask, AnswerValue::Yes));
    let job = created(&hub_starts(&mut w, &ask));
    assert_eq!(job_row(&w, &job).from_routine, None, "a person's job");
    let (seq, _) = fails(&mut w, &o.ops, Some(job.as_str()));
    sets_off(&mut w, seq, "a sandbox job started on Hive's yes to a person's ask");
}

// ---------------------------------------------------- 6. naming no job

#[test]
fn a_failure_naming_no_job_still_sets_routines_off() {
    let (mut w, o) = world("jobless");
    // As the hub writes it: `"job": null`.
    let (seq, _) = fails(&mut w, &o.ops, None);
    let raw = rusqlite::Connection::open(&o.path).unwrap();
    let detail: String = raw.query_row("SELECT detail FROM events WHERE seq = ?1", [seq as i64], |r| r.get(0)).unwrap();
    drop(raw);
    let detail: serde_json::Value = serde_json::from_str(&detail).unwrap();
    assert_eq!(detail.get("job"), Some(&serde_json::Value::Null), "the hub writes `job` as null: {detail}");
    sets_off(&mut w, seq, "a sandbox failure whose job is null");

    // `job` left out altogether.
    let (seq, _) = fails(&mut w, &o.ops, None);
    let raw = rusqlite::Connection::open(&o.path).unwrap();
    let changed = raw.execute("UPDATE events SET detail = ?1 WHERE seq = ?2", rusqlite::params![r#"{"recent": 2}"#, seq as i64]).unwrap();
    assert_eq!(changed, 1, "event {seq} is there to rewrite");
    drop(raw);
    sets_off(&mut w, seq, "a sandbox failure whose detail names no job");
}

// ---------------------------- 7. Hive still hears of a routine's failures

#[test]
fn a_routines_failed_sandbox_jobs_still_count_toward_hives_micro_check_in() {
    let (mut w, o) = world("check-in");
    let (_maker, its_thread) = routine_thread(&mut w, &o.ops);
    let before = project_row(&w, &o.ops).recent_sandbox_failures.len();
    let mut opened = 0;
    for n in 0..SANDBOX_FAILURES_MOST {
        let job = created(&w.ok(World::agent(&its_thread), sandbox_job(&its_thread)));
        runs(&mut w, &job);
        let (seq, applied) = fails(&mut w, &o.ops, Some(job.as_str()));
        let micro = applied.events.iter().filter(|e| e.kind == EventKind::ProjectMicroCheckIn).count();
        opened += micro;
        assert_eq!(micro, usize::from(n + 1 == SANDBOX_FAILURES_MOST), "failure {n}: a micro check-in only at the threshold: {:?}", applied.events);
        never_sets_off(&mut w, seq, &format!("a routine's thread's failed sandbox job {n}"));
    }
    assert_eq!(opened, 1, "one micro check-in for Hive");
    assert_eq!(project_row(&w, &o.ops).recent_sandbox_failures.len(), before + SANDBOX_FAILURES_MOST, "each failure counted");
}
