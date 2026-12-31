//! Invariant 9 across a yes: a job asked for on a routine's run's doing
//! stays that run's once it is started on the yes, whoever starts it and
//! whenever.
//!
//! A thread on a routine's turn (or a routine's thread, or a helper begun
//! on a routine's turn) that asks for a job is asking on that run's
//! behalf. The ask keeps the routine (`Ask::from_routine`), and the job its
//! yes starts keeps it too (`Job::from_routine`, and `routine` on its
//! `job.asked`): started as the member (his yes, sent again by the hub as
//! him), as Hive (Hive's yes, sent again by the hub as that Hive thread),
//! or after Hive passed the ask on to the member. So none of its events
//! sets a routine off, also once the routine's turn has ended and a
//! person's turn has run since, and once its `job.asked` is pruned. An ask
//! an older hub kept without the mark is read from its history. Hive's yes
//! given on a routine's turn is that run's doing too, and so is the owner's
//! assistant thread's yes for him; one given on a person's turn stays a
//! person's, whatever turn Hive (or the assistant thread) is on when the
//! hub starts the job. Hive passing an ask on on a routine's turn marks
//! it. A thread on a person's turn steered by a routine, or a helper begun
//! on a routine's turn, asking for a job or a setting is that run's doing
//! too: neither turn is the member's own any more, so the setting is asked
//! of him and never applied as him at once, and his yes applies it as that
//! run's.
//!
//! A person's work still sets routines off: a yes to an ask raised on a
//! person's turn, and the member's own job.
//!
//! Run with `cargo test -p pill-record --test causes invariant9_approved_job_cause::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::{RecordStore, SqliteStore};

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
/// can write the record as an older hub, or pruning, left it.
fn world(name: &str) -> (World, Ops) {
    let dir = std::env::temp_dir().join(format!(
        "pill-inv9-approved-job-{name}-{}-{}",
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

/// A routine of the project that posts into `shared`, a discussion with
/// Hive people work in.
fn poster_into(w: &mut World, project: &ProjectId, shared: &ThreadId) -> RoutineId {
    let n = w.store.all::<Routine>().unwrap().len();
    let create = RoutineCreate {
        id: None,
        scope: in_project(project),
        name: format!("Morning post {n}"),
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
    assert!(row.turn_routine.is_none(), "his turn: {row:?}");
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

/// `shared`, a discussion with Hive, on the turn `poster`'s run started.
fn on_the_posters_turn(w: &mut World, poster: &RoutineId, shared: &ThreadId) {
    w.ok(w.member(), Command::RoutineRunNow(OnRoutine { routine: poster.clone() }));
    assert_eq!(its_turn(w, shared).turn_routine.as_ref(), Some(poster), "the routine's turn");
}

/// `worker` on the turn a routine's thread's question to it started.
fn on_a_routines_question(w: &mut World, routine_thread: &ThreadId, maker: &RoutineId, worker: &ThreadId) {
    let ask = ThreadAskPeer { thread: worker.clone(), text: "Can you run the suite?".into(), blocking: false, wait: None };
    w.ok(World::agent(routine_thread), Command::ThreadAskPeer(ask));
    assert_eq!(its_turn(w, worker).turn_routine.as_ref(), Some(maker), "the turn the routine's question started");
}

// ----------------------------------------------------------------- asks

fn local_job(thread: &ThreadId) -> Command {
    Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: thread.clone(), command: "make deploy".into(), place: None, sandbox: None, notify_on_end: None, node: None, folder: None, if_allowed: false })
}

fn sandbox_job(thread: &ThreadId) -> Command {
    Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: thread.clone(), command: "cargo test --locked".into(), place: None, sandbox: Some(JobSandbox::default()), notify_on_end: None, node: None, folder: None, if_allowed: false })
}

fn raised(applied: &Applied) -> Ask {
    match &applied.output {
        Output::Raised { ask } => (**ask).clone(),
        other => panic!("no ask was raised: {other:?}"),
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

/// The hub's start of the member's yes: the job sent again as him.
fn member_starts(w: &mut World, ask: &Ask) -> Applied {
    let job = kept_job(w, &ask.id);
    let envelope = Envelope::new(format!("setting-approved:{}:{}", ask.id, ask.parts[0].id), w.member(), Command::JobStart(job));
    w.store.apply(&envelope, w.now).unwrap()
}

/// The hub's start of Hive's yes: the job sent again as the hub's own.
fn hub_starts(w: &mut World, ask: &Ask) -> Applied {
    let job = kept_job(w, &ask.id);
    let envelope = Envelope::new(format!("setting-approved:{}:{}", ask.id, ask.parts[0].id), Actor::Hub, Command::JobStart(job));
    w.store.apply(&envelope, w.now).unwrap()
}

fn created(applied: &Applied) -> JobId {
    match &applied.output {
        Output::Created { row } if row.kind == RowKind::Job => JobId::parse(&row.id).unwrap(),
        other => panic!("no job was made: {other:?}"),
    }
}

/// The `job.asked` a start wrote: its seq, and whether it says `routine`.
fn job_asked(applied: &Applied, job: &JobId) -> (u64, Option<String>) {
    let row = RowRef::new(RowKind::Job, job.as_str());
    let found: Vec<&Event> = applied.events.iter().filter(|e| e.kind == EventKind::JobAsked && e.row == row).collect();
    assert_eq!(found.len(), 1, "one job.asked: {:?}", applied.events);
    let routine = found[0].detail.get("routine").and_then(|r| r.as_str()).map(str::to_owned);
    (found[0].seq, routine)
}

/// The ask as an older hub kept it: no routine on the row.
fn as_an_older_hub_kept(o: &Ops, ask: &AskId) {
    let raw = rusqlite::Connection::open(&o.path).unwrap();
    let changed = raw.execute("UPDATE r_ask SET body = json_remove(body, '$.from_routine') WHERE id = ?1", [ask.as_str()]).unwrap();
    assert_eq!(changed, 1, "{ask} is there to rewrite");
}

// ------------------------------------------------------------ the check

/// The hub says a job started and then ended: the seqs of `job.started`
/// and `job.ended`.
fn runs_and_ends(w: &mut World, job: &JobId) -> (u64, u64) {
    let row = RowRef::new(RowKind::Job, job.as_str());
    let set = |state, exit_code| Command::HubJobState(JobStateSet { job: job.clone(), state, exit_code, reason: None, placement: None, output_bytes: 0, output_tail: None, sandbox_id: None, sandbox_destroyed: false });
    let one = |applied: &Applied, kind: EventKind| {
        let found: Vec<&Event> = applied.events.iter().filter(|e| e.kind == kind && e.row == row).collect();
        assert_eq!(found.len(), 1, "one {}: {:?}", kind.as_str(), applied.events);
        found[0].seq
    };
    let started = w.hub(set(JobState::Running, None)).unwrap();
    let ended = w.hub(set(JobState::Done, Some(0))).unwrap();
    (one(&started, EventKind::JobStarted), one(&ended, EventKind::JobEnded))
}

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
/// as such, nor starts a run as its cause.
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

/// A job started on a yes to `routine`'s run: kept as that run's, its
/// `job.asked` saying so, and none of its events sets a routine off.
fn stays_the_runs(w: &mut World, started: &Applied, routine: &RoutineId, what: &str) -> JobId {
    let job = created(started);
    assert_eq!(job_row(w, &job).from_routine.as_ref(), Some(routine), "{what}: the job keeps the routine");
    let (asked, said) = job_asked(started, &job);
    assert_eq!(said.as_deref(), Some(routine.as_str()), "{what}: its job.asked says the routine");
    never_sets_off(w, EventKind::JobAsked, asked, what);
    let (began, ended) = runs_and_ends(w, &job);
    never_sets_off(w, EventKind::JobStarted, began, what);
    never_sets_off(w, EventKind::JobEnded, ended, what);
    job
}

/// A job started on a person's yes: no routine's, and it sets routines off.
fn stays_a_persons(w: &mut World, started: &Applied, what: &str) -> JobId {
    let job = created(started);
    assert_eq!(job_row(w, &job).from_routine, None, "{what}: no routine's job");
    let (asked, said) = job_asked(started, &job);
    assert_eq!(said, None, "{what}: its job.asked says no routine");
    sets_off(w, EventKind::JobAsked, asked, what);
    let (began, ended) = runs_and_ends(w, &job);
    sets_off(w, EventKind::JobStarted, began, what);
    sets_off(w, EventKind::JobEnded, ended, what);
    job
}

// ------------------------------------------- 1. the member's yes, later

#[test]
fn a_job_asked_on_a_routines_turn_stays_its_own_on_the_members_later_yes() {
    let (mut w, o) = world("member-yes");
    let shared = w.discussion(&o.ops, "Shared");
    let poster = poster_into(&mut w, &o.ops, &shared);
    on_the_posters_turn(&mut w, &poster, &shared);
    let ask = raised(&w.ok(World::agent(&shared), local_job(&shared)));
    assert_eq!((&ask.for_hive, &ask.to), (&None, &None), "the member's own ask: {ask:?}");
    assert_eq!(w.ask(&ask.id).from_routine.as_ref(), Some(&poster), "the ask keeps the routine");
    // The routine's turn ends, and a person's turn runs after it.
    turn_over(&mut w, &shared);
    his_turn_runs(&mut w, &shared);

    w.ok(w.member(), answer(&ask, AnswerValue::Yes));
    let started = member_starts(&mut w, &ask);
    stays_the_runs(&mut w, &started, &poster, "a job the member's yes started");
}

// ------------------------------------------------ 2. Hive's yes, later

#[test]
fn a_sandbox_job_asked_of_hive_on_a_routines_turn_stays_its_own_on_hives_later_yes() {
    let (mut w, o) = world("hive-yes");
    let (maker, its_thread) = routine_thread(&mut w, &o.ops);
    let worker = w.thread_in(&o.ops, &o.careful, "Careful");
    on_a_routines_question(&mut w, &its_thread, &maker, &worker);
    let ask = raised(&w.ok(World::agent(&worker), sandbox_job(&worker)));
    assert!(ask.for_hive.is_some(), "asked of Hive: {ask:?}");
    assert_eq!(w.ask(&ask.id).from_routine.as_ref(), Some(&maker), "the ask keeps the routine");
    turn_over(&mut w, &worker);
    his_turn_runs(&mut w, &worker);

    // A Hive that is on no routine's turn says yes; the hub starts it.
    w.ok(World::agent(&o.hive), answer(&ask, AnswerValue::Yes));
    let started = hub_starts(&mut w, &ask);
    let job = stays_the_runs(&mut w, &started, &maker, "a job Hive's yes started");
    assert_eq!(job_row(&w, &job).by, Some(World::agent(&o.hive)), "kept as Hive's");
}

// ------------------------------------ 3. passed on to the member by Hive

#[test]
fn a_sandbox_job_hive_passed_on_stays_the_routines_on_the_members_yes() {
    let (mut w, o) = world("escalated");
    let (maker, its_thread) = routine_thread(&mut w, &o.ops);
    let worker = w.thread_in(&o.ops, &o.careful, "Careful");
    on_a_routines_question(&mut w, &its_thread, &maker, &worker);
    let ask = raised(&w.ok(World::agent(&worker), sandbox_job(&worker)));
    assert!(ask.for_hive.is_some(), "asked of Hive: {ask:?}");
    turn_over(&mut w, &worker);
    his_turn_runs(&mut w, &worker);

    w.ok(World::agent(&o.hive), Command::AskEscalate(AskEscalate { retention_sources: Default::default(), ask: ask.id.clone(), to: None, note: "Yours to say".into() }));
    let passed = w.ask(&ask.id);
    assert!(passed.for_hive.is_none(), "the member's now: {passed:?}");
    assert_eq!(passed.from_routine.as_ref(), Some(&maker), "passed on, the ask keeps the routine");
    w.ok(w.member(), answer(&ask, AnswerValue::Yes));
    let started = member_starts(&mut w, &ask);
    stays_the_runs(&mut w, &started, &maker, "a job the member's yes started, passed on by Hive");
}

// -------------------- 4. a person's turn a routine steered, as the member

/// A setting of its project the thread sends on a turn that is not the
/// member's own (`direct::members_own_turn_on`): asked of him, kept as
/// `routine`'s run's, and nothing applied before he says yes.
fn asks_for_gates(w: &mut World, thread: &ThreadId, project: &ProjectId, routine: &RoutineId, what: &str) -> Ask {
    let sent = w.ok(World::agent(thread), Command::ProjectSetGates(ProjectSetGates { project: project.clone(), gates: default_gates() }));
    let ask = raised(&sent);
    assert!(ask.for_hive.is_none(), "{what}: asked of the member: {ask:?}");
    assert!(sent.events.iter().all(|e| !matches!(e.kind, EventKind::ProjectGatesSet | EventKind::SettingChanged)), "{what}: nothing is applied yet: {:?}", sent.events);
    assert_eq!(w.ask(&ask.id).from_routine.as_ref(), Some(routine), "{what}: the ask keeps the routine");
    ask
}

/// The member's yes to a setting asked of him, applied as him in the same
/// step: its `project.gates_set` and its `setting.changed` line, each with
/// the routine it says.
fn sets_gates_on_his_yes(w: &mut World, ask: &Ask) -> [(EventKind, u64, Option<String>); 2] {
    let set = w.ok(w.member(), answer(ask, AnswerValue::Yes));
    let one = |kind: EventKind| {
        let found: Vec<&Event> = set.events.iter().filter(|e| e.kind == kind).collect();
        assert_eq!(found.len(), 1, "one {}: {:?}", kind.as_str(), set.events);
        (kind, found[0].seq, found[0].detail.get("routine").and_then(|r| r.as_str()).map(str::to_owned))
    };
    let gates = one(EventKind::ProjectGatesSet);
    let line = one(EventKind::SettingChanged);
    let actor = &set.events.iter().find(|e| e.seq == gates.1).unwrap().actor;
    assert!(matches!(actor, Actor::Member { .. }), "applied as the member: {actor:?}");
    [gates, line]
}

/// What a setting applied as the member on a routine's run's doing wrote:
/// each event says the routine, and none sets a routine off.
fn set_for_the_run(w: &mut World, set: [(EventKind, u64, Option<String>); 2], routine: &RoutineId, what: &str) {
    for (kind, seq, said) in set {
        assert_eq!(said.as_deref(), Some(routine.as_str()), "{what}: its {} says the routine", kind.as_str());
        never_sets_off(w, kind, seq, what);
    }
}

#[test]
fn what_a_routine_steered_turn_asks_or_sets_as_the_member_stays_the_routines() {
    let (mut w, o) = world("steered");
    let (maker, its_thread) = routine_thread(&mut w, &o.ops);
    let shared = w.thread(Some(&o.ops), "Shared work");
    on_his_turn(&mut w, &shared);
    w.ok(World::agent(&its_thread), Command::ThreadSteer(ThreadText { thread: shared.clone(), text: "Deploy it too.".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    let row = thread_row(&w, &shared);
    assert!(matches!(row.turn_by, Some(Actor::Member { .. })) && row.turn_routine.as_ref() == Some(&maker), "his turn, steered by the routine: {row:?}");

    // A setting it sends on that turn is asked, on the run's doing.
    let gates = asks_for_gates(&mut w, &shared, &o.ops, &maker, "a setting a routine-steered turn asked for");

    // A job it asks for, started on the member's later yes.
    let ask = raised(&w.ok(World::agent(&shared), local_job(&shared)));
    assert_eq!(w.ask(&ask.id).from_routine.as_ref(), Some(&maker), "the ask keeps the routine");
    turn_over(&mut w, &shared);
    his_turn_runs(&mut w, &shared);
    w.ok(w.member(), answer(&ask, AnswerValue::Yes));
    let started = member_starts(&mut w, &ask);
    stays_the_runs(&mut w, &started, &maker, "a job a routine-steered turn asked for");
    // And so is the setting, on his later yes.
    let set = sets_gates_on_his_yes(&mut w, &gates);
    set_for_the_run(&mut w, set, &maker, "a setting a routine-steered turn asked for");
}

// ------------------ 5. a helper begun on a routine's turn, on a person's

#[test]
fn what_a_helper_begun_on_a_routines_turn_asks_or_sets_on_a_persons_turn_stays_the_routines() {
    let (mut w, o) = world("helper");
    let shared = w.discussion(&o.ops, "Shared");
    let poster = poster_into(&mut w, &o.ops, &shared);
    on_the_posters_turn(&mut w, &poster, &shared);
    let helper: ThreadId = made(&w.ok(World::agent(&shared), Command::ThreadCreate(new_thread(Some(&o.ops), "Its helper"))));
    assert_eq!(thread_row(&w, &helper).from_routine_turn.as_ref(), Some(&poster));
    turn_over(&mut w, &shared);
    on_his_turn(&mut w, &helper);

    let gates = asks_for_gates(&mut w, &helper, &o.ops, &poster, "a setting a helper begun on a routine's turn asked for");

    let ask = raised(&w.ok(World::agent(&helper), local_job(&helper)));
    assert_eq!(w.ask(&ask.id).from_routine.as_ref(), Some(&poster), "the ask keeps the routine");
    turn_over(&mut w, &helper);
    w.ok(w.member(), answer(&ask, AnswerValue::Yes));
    let started = member_starts(&mut w, &ask);
    stays_the_runs(&mut w, &started, &poster, "a job a helper begun on a routine's turn asked for");
    let set = sets_gates_on_his_yes(&mut w, &gates);
    set_for_the_run(&mut w, set, &poster, "a setting a helper begun on a routine's turn asked for");
}

// ----------------------------------------------- 6. its job.asked pruned

#[test]
fn a_job_started_on_a_yes_stays_the_routines_once_its_job_asked_is_pruned() {
    let (mut w, o) = world("pruned");
    let shared = w.discussion(&o.ops, "Shared");
    let poster = poster_into(&mut w, &o.ops, &shared);
    on_the_posters_turn(&mut w, &poster, &shared);
    let ask = raised(&w.ok(World::agent(&shared), local_job(&shared)));
    turn_over(&mut w, &shared);
    his_turn_runs(&mut w, &shared);
    w.ok(w.member(), answer(&ask, AnswerValue::Yes));
    let job = created(&member_starts(&mut w, &ask));

    let raw = rusqlite::Connection::open(&o.path).unwrap();
    let pruned = raw.execute("DELETE FROM events WHERE row_kind = ?1 AND row_id = ?2 AND kind = ?3", [RowKind::Job.as_str(), job.as_str(), EventKind::JobAsked.as_str()]).unwrap();
    assert_eq!(pruned, 1, "its job.asked was there to prune");
    drop(raw);

    assert_eq!(job_row(&w, &job).from_routine.as_ref(), Some(&poster), "the job keeps the routine");
    let (began, ended) = runs_and_ends(&mut w, &job);
    never_sets_off(&mut w, EventKind::JobStarted, began, "a job whose job.asked was pruned");
    never_sets_off(&mut w, EventKind::JobEnded, ended, "a job whose job.asked was pruned");
}

// ----------------------------------------- 7. an ask an older hub kept

#[test]
fn an_ask_an_older_hub_kept_without_the_mark_is_read_from_its_history() {
    let (mut w, o) = world("legacy");
    // The member's yes.
    let shared = w.discussion(&o.ops, "Shared");
    let poster = poster_into(&mut w, &o.ops, &shared);
    on_the_posters_turn(&mut w, &poster, &shared);
    let mine = raised(&w.ok(World::agent(&shared), local_job(&shared)));
    turn_over(&mut w, &shared);
    his_turn_runs(&mut w, &shared);
    as_an_older_hub_kept(&o, &mine.id);
    assert_eq!(w.ask(&mine.id).from_routine, None, "kept as an older hub kept it");
    w.ok(w.member(), answer(&mine, AnswerValue::Yes));
    let started = member_starts(&mut w, &mine);
    stays_the_runs(&mut w, &started, &poster, "the member's yes to an older ask");

    // Hive's yes.
    let (maker, its_thread) = routine_thread(&mut w, &o.ops);
    let worker = w.thread_in(&o.ops, &o.careful, "Careful");
    on_a_routines_question(&mut w, &its_thread, &maker, &worker);
    let hives = raised(&w.ok(World::agent(&worker), sandbox_job(&worker)));
    assert!(hives.for_hive.is_some(), "asked of Hive: {hives:?}");
    turn_over(&mut w, &worker);
    his_turn_runs(&mut w, &worker);
    as_an_older_hub_kept(&o, &hives.id);
    assert_eq!(w.ask(&hives.id).from_routine, None, "kept as an older hub kept it");
    w.ok(World::agent(&o.hive), answer(&hives, AnswerValue::Yes));
    let started = hub_starts(&mut w, &hives);
    stays_the_runs(&mut w, &started, &maker, "Hive's yes to an older ask");
}

/// The ask as an older hub kept it, its `ask.raised` pruned too: only the
/// turn it names is left to read.
fn its_raise_pruned(o: &Ops, ask: &AskId) {
    as_an_older_hub_kept(o, ask);
    let raw = rusqlite::Connection::open(&o.path).unwrap();
    let pruned = raw.execute("DELETE FROM events WHERE row_kind = ?1 AND row_id = ?2 AND kind = ?3", [RowKind::Ask.as_str(), ask.as_str(), EventKind::AskRaised.as_str()]).unwrap();
    assert_eq!(pruned, 1, "its ask.raised was there to prune");
}

#[test]
fn an_older_ask_whose_raise_was_pruned_is_read_from_the_turn_it_names() {
    let (mut w, o) = world("legacy-pruned");
    // Raised on a turn a routine's message started: its turn start says so.
    let shared = w.discussion(&o.ops, "Shared");
    let poster = poster_into(&mut w, &o.ops, &shared);
    on_the_posters_turn(&mut w, &poster, &shared);
    let started_by = raised(&w.ok(World::agent(&shared), local_job(&shared)));
    assert!(w.ask(&started_by.id).turn.is_some(), "the premise: raised in a turn");
    turn_over(&mut w, &shared);
    his_turn_runs(&mut w, &shared);
    its_raise_pruned(&o, &started_by.id);
    assert_eq!(w.ask(&started_by.id).from_routine, None, "kept as an older hub kept it");
    w.ok(w.member(), answer(&started_by, AnswerValue::Yes));
    let started = member_starts(&mut w, &started_by);
    stays_the_runs(&mut w, &started, &poster, "an older ask raised on a routine's turn, its raise pruned");

    // Raised on a person's turn a routine's steer came into first: the
    // marked steer in that turn says so.
    let (maker, its_thread) = routine_thread(&mut w, &o.ops);
    let worker = w.thread(Some(&o.ops), "Shared work");
    on_his_turn(&mut w, &worker);
    w.ok(World::agent(&its_thread), Command::ThreadSteer(ThreadText { thread: worker.clone(), text: "Deploy it too.".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    assert_eq!(thread_row(&w, &worker).turn_routine.as_ref(), Some(&maker), "the premise: steered by the routine");
    let steered = raised(&w.ok(World::agent(&worker), local_job(&worker)));
    assert!(w.ask(&steered.id).turn.is_some(), "the premise: raised in a turn");
    turn_over(&mut w, &worker);
    his_turn_runs(&mut w, &worker);
    its_raise_pruned(&o, &steered.id);
    w.ok(w.member(), answer(&steered, AnswerValue::Yes));
    let started = member_starts(&mut w, &steered);
    stays_the_runs(&mut w, &started, &maker, "an older ask raised on a turn a routine steered, its raise pruned");
}

// ------------------------------------------- 8. the turn Hive is on

#[test]
fn hives_yes_on_a_routines_turn_is_that_runs_once_the_turn_ended() {
    let (mut w, o) = world("hive-routine-yes");
    let worker = w.thread_in(&o.ops, &o.careful, "Careful");
    let ask = raised(&w.ok(World::agent(&worker), sandbox_job(&worker)));
    assert!(ask.for_hive.is_some(), "asked of Hive: {ask:?}");
    assert_eq!(w.ask(&ask.id).from_routine, None, "a person's ask");

    let poster = poster_into(&mut w, &o.ops, &o.hive);
    on_the_posters_turn(&mut w, &poster, &o.hive);
    w.ok(World::agent(&o.hive), answer(&ask, AnswerValue::Yes));
    turn_over(&mut w, &o.hive);
    his_turn_runs(&mut w, &o.hive);

    let started = hub_starts(&mut w, &ask);
    stays_the_runs(&mut w, &started, &poster, "a job Hive's yes on a routine's turn started");
}

#[test]
fn hives_yes_on_a_persons_turn_stays_a_persons_on_a_later_routines_turn() {
    let (mut w, o) = world("hive-person-yes");
    let worker = w.thread_in(&o.ops, &o.careful, "Careful");
    let ask = raised(&w.ok(World::agent(&worker), sandbox_job(&worker)));
    assert!(ask.for_hive.is_some(), "asked of Hive: {ask:?}");
    // Hive says yes on a person's turn, which then ends.
    on_his_turn(&mut w, &o.hive);
    w.ok(World::agent(&o.hive), answer(&ask, AnswerValue::Yes));
    turn_over(&mut w, &o.hive);

    // Hive is on a routine's turn when the hub starts the job.
    let poster = poster_into(&mut w, &o.ops, &o.hive);
    on_the_posters_turn(&mut w, &poster, &o.hive);
    let started = hub_starts(&mut w, &ask);
    stays_a_persons(&mut w, &started, "a job Hive's yes on a person's turn started");
}

/// Hive passing a person's ask on to the member on a routine's turn does so
/// on that run's behalf: the job the member's yes starts is that run's.
#[test]
fn an_ask_hive_passes_on_on_a_routines_turn_starts_that_runs_job() {
    let (mut w, o) = world("hive-routine-escalate");
    let worker = w.thread_in(&o.ops, &o.careful, "Careful");
    let ask = raised(&w.ok(World::agent(&worker), sandbox_job(&worker)));
    assert!(ask.for_hive.is_some(), "asked of Hive: {ask:?}");
    assert_eq!(w.ask(&ask.id).from_routine, None, "a person's ask");

    let poster = poster_into(&mut w, &o.ops, &o.hive);
    on_the_posters_turn(&mut w, &poster, &o.hive);
    w.ok(World::agent(&o.hive), Command::AskEscalate(AskEscalate { retention_sources: Default::default(), ask: ask.id.clone(), to: None, note: "Yours to say".into() }));
    assert_eq!(w.ask(&ask.id).from_routine.as_ref(), Some(&poster), "passed on on the routine's turn, the ask takes it");
    turn_over(&mut w, &o.hive);
    his_turn_runs(&mut w, &o.hive);

    w.ok(w.member(), answer(&ask, AnswerValue::Yes));
    let started = member_starts(&mut w, &ask);
    stays_the_runs(&mut w, &started, &poster, "a job the member's yes started, passed on on a routine's turn");
}

// ------------------------- 10. the owner's assistant thread's yes for him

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

/// The member writes on his line: to his assistant thread, opened for it
/// when he has none.
fn he_writes(w: &mut World, text: &str) -> ThreadId {
    let at = ChannelAddress { kind: "phone".into(), address: OWNER_PHONE.into() };
    w.hub(Command::HubChannelReceived(ChannelReceived::text("iMessage", at, text, 1))).unwrap();
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("his assistant")
}

/// A turn of `thread` that takes everything waiting for it.
fn takes_all(w: &mut World, thread: &ThreadId) -> Thread {
    w.hub(wants(thread, false)).unwrap();
    let row = thread_row(w, thread);
    assert_eq!(row.state, ThreadState::Running, "{thread} runs: {row:?}");
    for message in &row.queued {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: message.id.clone() })).unwrap();
    }
    row
}

fn ends(w: &mut World, thread: &ThreadId) {
    w.hub(Command::HubTurnEnded(OnThread { thread: thread.clone() })).unwrap();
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
    w.ok(w.member(), Command::RoutineRunNow(OnRoutine { routine: brief.clone() }));
    assert_eq!(takes_all(w, assistant).turn_routine.as_ref(), Some(brief), "the routine's turn of his assistant thread");
}

/// A person's job ask, its asker on no routine's run's doing.
fn persons_job_ask(w: &mut World, o: &Ops) -> Ask {
    let errands = w.thread(Some(&o.ops), "Errands");
    his_turn_runs(w, &errands);
    let ask = raised(&w.ok(World::agent(&errands), local_job(&errands)));
    assert_eq!(w.ask(&ask.id).from_routine, None, "a person's ask");
    ask
}

#[test]
fn the_owners_assistants_yes_on_a_routines_turn_starts_that_runs_job() {
    let (mut w, o) = world("assistant-routine-yes");
    imessage(&mut w);
    let mine = he_writes(&mut w, "hi");
    takes_all(&mut w, &mine);
    ends(&mut w, &mine);
    let ask = persons_job_ask(&mut w, &o);

    let brief = brief_into(&mut w, &mine);
    on_the_briefs_turn(&mut w, &brief, &mine);
    w.ok(World::agent(&mine), answer(&ask, AnswerValue::Yes));
    let given = w.ask(&ask.id).parts[0].answer.clone().expect("answered");
    assert!(given.by.is_some() && given.hive.is_none(), "answered for the member: {given:?}");
    // The routine's turn ends, and his own turn runs after it.
    ends(&mut w, &mine);
    he_writes(&mut w, "thanks");
    assert!(takes_all(&mut w, &mine).turn_routine.is_none(), "his own turn");
    ends(&mut w, &mine);

    let started = member_starts(&mut w, &ask);
    let job = created(&started);
    let asked = started.events.iter().find(|e| e.kind == EventKind::JobAsked).expect("its job.asked");
    assert_eq!(asked.detail.get("ask").and_then(|a| a.as_str()), Some(ask.id.as_str()), "its job.asked names the ask");
    stays_the_runs(&mut w, &started, &brief, "a job the owner's assistant's yes on a routine's turn started");
    assert_eq!(job_row(&w, &job).by, Some(w.member()), "kept as the member's");
}

#[test]
fn the_owners_assistants_yes_on_his_turn_stays_his_on_a_later_routines_turn() {
    let (mut w, o) = world("assistant-person-yes");
    imessage(&mut w);
    let mine = he_writes(&mut w, "hi");
    takes_all(&mut w, &mine);
    ends(&mut w, &mine);
    let ask = persons_job_ask(&mut w, &o);

    // His own turn: the assistant thread says yes for him, and it ends.
    he_writes(&mut w, "go ahead with the deploy");
    assert!(takes_all(&mut w, &mine).turn_routine.is_none(), "his own turn");
    w.ok(World::agent(&mine), answer(&ask, AnswerValue::Yes));
    ends(&mut w, &mine);

    // The assistant thread is on a routine's turn when the hub starts it.
    let brief = brief_into(&mut w, &mine);
    on_the_briefs_turn(&mut w, &brief, &mine);
    let started = member_starts(&mut w, &ask);
    stays_a_persons(&mut w, &started, "a job the owner's assistant's yes on his turn started");
}

// ------------------------------------------------- 9. a person's work

#[test]
fn a_yes_to_a_persons_ask_and_the_members_own_job_still_set_routines_off() {
    let (mut w, o) = world("persons");
    // A thread whose routine's turn ended, and a person's turn after it.
    let (maker, its_thread) = routine_thread(&mut w, &o.ops);
    let errands = w.thread(Some(&o.ops), "Errands");
    on_a_routines_question(&mut w, &its_thread, &maker, &errands);
    turn_over(&mut w, &errands);
    his_turn_runs(&mut w, &errands);

    // The member's yes.
    let ask = raised(&w.ok(World::agent(&errands), local_job(&errands)));
    assert_eq!(w.ask(&ask.id).from_routine, None, "a person's ask");
    w.ok(w.member(), answer(&ask, AnswerValue::Yes));
    let started = member_starts(&mut w, &ask);
    stays_a_persons(&mut w, &started, "the member's yes to a person's ask");

    // The member's yes to such an ask an older hub kept.
    let older = raised(&w.ok(World::agent(&errands), local_job(&errands)));
    as_an_older_hub_kept(&o, &older.id);
    w.ok(w.member(), answer(&older, AnswerValue::Yes));
    let started = member_starts(&mut w, &older);
    stays_a_persons(&mut w, &started, "the member's yes to a person's older ask");

    // Hive's yes.
    let worker = w.thread_in(&o.ops, &o.careful, "Careful");
    his_turn_runs(&mut w, &worker);
    let hives = raised(&w.ok(World::agent(&worker), sandbox_job(&worker)));
    assert!(hives.for_hive.is_some(), "asked of Hive: {hives:?}");
    w.ok(World::agent(&o.hive), answer(&hives, AnswerValue::Yes));
    let started = hub_starts(&mut w, &hives);
    stays_a_persons(&mut w, &started, "Hive's yes to a person's ask");

    // The member's own job, on the thread a routine's turn once ran in.
    let started = w.ok(w.member(), local_job(&errands));
    stays_a_persons(&mut w, &started, "the member's own job");
}
