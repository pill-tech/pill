//! Jobs decided by a project's Hive: Hive runs a job in a new sandbox,
//! destroyed once it ends, of its own or of a thread under it unasked,
//! while its approvals ask nothing first; a thread under it asks Hive, not
//! the member, for such a job it may not run itself; Hive's yes starts it
//! (the hub sends it again as its own, under the ask's id, and the record
//! checks the yes and Hive once more). What is the member's stays his: a
//! command on a machine, a sandbox already running or kept, a folder not
//! the thread's own, supervised approvals, a reader's job beyond a
//! throwaway of its own (kept, reused, pulling files back or given a
//! secret), any job a Hive that only reads would run for another thread,
//! a contact's conversation, a place kept from the work, another
//! project's Hive, and every setting but a job.
//!
//! Run with `cargo test -p pill-record --test hive hive_sandbox_jobs::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::sandbox_jobs::JobPull;
use pill_proto::*;
use pill_record::RecordStore;

fn heavy_provider(w: &mut World) {
    w.ok(w.member(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true, capabilities: None }));
}

fn in_sandbox(thread: &ThreadId, sandbox: JobSandbox) -> Command {
    Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: thread.clone(), command: "cargo test --locked".into(), place: None, sandbox: Some(sandbox), notify_on_end: None, node: None, folder: None, if_allowed: false })
}

fn on_machine(thread: &ThreadId) -> Command {
    Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: thread.clone(), command: "ls".into(), place: None, sandbox: None, notify_on_end: None, node: None, folder: None, if_allowed: false })
}

fn kept() -> JobSandbox {
    JobSandbox { keep: true, ..JobSandbox::default() }
}

fn running() -> JobSandbox {
    JobSandbox { sandbox: Some("sb-1".into()), ..JobSandbox::default() }
}

fn folder(f: &str) -> JobSandbox {
    JobSandbox { folder: Some(f.into()), ..JobSandbox::default() }
}

fn pulls() -> JobSandbox {
    JobSandbox { pull: Some(JobPull { paths: vec!["out".into()], to: None }), ..JobSandbox::default() }
}

/// A job in a new sandbox, destroyed once it ends, given a kept secret.
fn with_secret(thread: &ThreadId) -> Command {
    match in_sandbox(thread, JobSandbox::default()) {
        Command::JobStart(mut job) => {
            job.secrets.insert("API_TOKEN".into(), "api-token".into());
            Command::JobStart(job)
        }
        _ => unreachable!(),
    }
}

/// A project with its Hive, a worker Hive started, and a careful worker
/// whose own approvals ask before commands: its sandbox jobs are asked,
/// of Hive while Hive may decide them.
fn project(w: &mut World) -> (ProjectId, ThreadId, ThreadId, ThreadId) {
    heavy_provider(w);
    let p = w.project("Web");
    let hive = w.hive(&p);
    let worker = w.thread(Some(&p), "Worker");
    let careful = w.role("Careful", |r| {
        r.scope = Scope::Project { project: p.clone() };
        r.asks_first = Some(AsksFirst::Commands);
    });
    let careful = w.thread_in(&p, &careful, "Careful");
    (p, hive, worker, careful)
}

/// A scratch folder for a record kept on disk, gone when the test ends,
/// passed or not.
struct Scratch(std::path::PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("pill-{name}-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// An item filed under the project's outcome with `paths`, claimed by
/// `thread`: its paths are the thread's own.
fn claims(w: &mut World, p: &ProjectId, thread: &ThreadId, path: &str) {
    let o = w.outcome(p, &format!("Ship {path}"));
    let item = match w.ok(w.member(), Command::ItemFile(ItemFile { paths: vec![path.into()], ..item_under(&o, path) })).output {
        Output::Filed { item, .. } => item,
        other => panic!("{other:?}"),
    };
    w.claim(thread, &item, 600_000).unwrap();
}

/// Whom an ask a thread raised went to: `HIVE`, raised to a Hive thread
/// of the asker's project (since HM-1, the hidden check-in the hub opens,
/// not the thread that started the asker); `MEMBER`, the member's, passing
/// through the Hive above the asker; `OWN`, the member's, asked by Hive
/// itself.
fn asked(w: &World, applied: &Applied) -> &'static str {
    let ask = raised(applied);
    let hive_of_project = |id: &ThreadId| {
        let row = w.store.find::<Thread>(id.as_str()).unwrap().unwrap();
        row.project.as_ref().is_some_and(|p| row.role == Some(w.project_role(p, ProjectRole::Hive)))
    };
    match (&ask.for_hive, &ask.via) {
        (Some(hive), None) if hive_of_project(hive) => HIVE,
        (None, Some(via)) if hive_of_project(via) => MEMBER,
        (None, None) => OWN,
        other => panic!("an ask to neither Hive nor the member: {other:?}"),
    }
}

/// Whom the ask `by`'s `command` raises went to ([`asked`]).
fn ask_of(w: &mut World, by: &ThreadId, command: Command) -> &'static str {
    let applied = w.ok(World::agent(by), command);
    asked(w, &applied)
}

const HIVE: &str = "Hive's";
const MEMBER: &str = "the member's, through Hive";
const OWN: &str = "the member's, asked by Hive";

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

fn answer(ask: &Ask, value: AnswerValue, note: &str) -> Command {
    Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.id.clone(), part: ask.parts[0].id.clone(), value, through: "the app".into(), note: note.into(), expect_rev: None })
}

fn kept_job(w: &World, ask: &AskId) -> JobStart {
    match &w.ask(ask).parts[0].spec {
        PartSpec::Change { of: Some(ChangeOf::Setting { command }), .. } => match &**command {
            Command::JobStart(job) => job.clone(),
            other => panic!("{other:?}"),
        },
        other => panic!("{other:?}"),
    }
}

fn told(w: &World, thread: &ThreadId) -> String {
    let row = w.store.find::<Thread>(thread.as_str()).unwrap().unwrap();
    row.queued.iter().map(|m| m.text.as_str()).collect::<Vec<_>>().join("\n")
}

/// The hub's start of Hive's yes: the job sent again as the hub's own,
/// under the id made from the ask.
fn hub_starts(w: &mut World, ask: &Ask, job: JobStart) -> Result<Applied, Rejected> {
    let envelope = Envelope::new(format!("setting-approved:{}:{}", ask.id, ask.parts[0].id), Actor::Hub, Command::JobStart(job));
    w.store.apply(&envelope, w.now)
}

fn hub_used(w: &mut World, ask: &Ask, unapplied: Option<&str>) {
    w.ok(Actor::Hub, Command::HubAnswerUsed(AnswerUse { ask: ask.id.clone(), part: ask.parts[0].id.clone(), draft: None, spend: None, last_message: None, unapplied: unapplied.map(str::to_owned) }));
}

fn asks(w: &World) -> usize {
    w.store.all::<Ask>().unwrap().len()
}

fn set_role(w: &mut World, role: &RoleId, reads_only: Option<bool>, asks_first: Option<AsksFirst>) {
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
            asks_first,
            at_once: None,
            compact: None,
            text: None,
            clear: Vec::new(),
            auto_dispatch: None,
            reads_only,
            target: None,
            context_window: None,
            auto_compact_cold_over: None,
            auto_rotate_over: None,
            prompt_cache_ttl: None,
            speed: None,
            source: None,
        }),
    );
}

/// Hive runs a job in a new sandbox, destroyed once it ends, for itself
/// or a thread under it unasked, kept as Hive's. A sandbox kept or already
/// running (maybe another project's), and a command on a machine, it asks
/// the member.
#[test]
fn hive_runs_a_new_sandbox_job_of_its_own_or_a_thread_under_it_unasked() {
    let mut w = World::new();
    let (_, hive, worker, careful) = project(&mut w);
    let before = asks(&w);
    for thread in [&hive, &worker, &careful] {
        let job = created(&w.ok(World::agent(&hive), in_sandbox(thread, JobSandbox::default())));
        let row = w.store.find::<Job>(job.as_str()).unwrap().unwrap();
        assert_eq!((row.by, &row.thread), (Some(World::agent(&hive)), thread));
    }
    assert_eq!(asks(&w), before, "nothing was asked");
    for (thread, sandbox) in [(&hive, kept()), (&hive, running()), (&worker, kept()), (&worker, running())] {
        assert_eq!(ask_of(&mut w, &hive, in_sandbox(thread, sandbox.clone())), OWN, "{sandbox:?}");
    }
    assert_eq!(ask_of(&mut w, &hive, on_machine(&hive)), OWN);
}

/// A worker's job in a new sandbox that it may not run itself (its own
/// approvals ask first) is asked of its Hive. Kept, in a sandbox already
/// running, on its machine: the member's, through Hive. A reader runs its
/// own throwaway job (a new sandbox destroyed once it ends, nothing pulled
/// back, no secret) unasked; anything more of a reader's, or any of a
/// supervised reader's, is the member's, through Hive, never Hive's.
#[test]
fn only_a_workers_new_sandbox_job_is_asked_of_its_hive() {
    let mut w = World::new();
    let (p, hive, worker, careful) = project(&mut w);
    assert_eq!(ask_of(&mut w, &careful, in_sandbox(&careful, JobSandbox::default())), HIVE);
    for command in [in_sandbox(&careful, kept()), in_sandbox(&careful, running()), on_machine(&careful), in_sandbox(&worker, kept()), in_sandbox(&worker, running()), on_machine(&worker)] {
        let by = match &command {
            Command::JobStart(job) => job.thread.clone(),
            _ => unreachable!(),
        };
        assert_eq!(ask_of(&mut w, &by, command.clone()), MEMBER, "{command:?}");
    }
    let reader = w.role("Reader", |r| {
        r.scope = Scope::Project { project: p.clone() };
        r.reads_only = true;
    });
    let reads = w.thread_in(&p, &reader, "Reads");
    let before = asks(&w);
    let job = created(&w.ok(World::agent(&reads), in_sandbox(&reads, JobSandbox::default())));
    let row = w.store.find::<Job>(job.as_str()).unwrap().unwrap();
    assert_eq!((row.by, &row.thread), (Some(World::agent(&reads)), &reads), "a reader's own throwaway job runs as its own");
    assert_eq!(asks(&w), before, "nothing was asked");
    for command in [in_sandbox(&reads, kept()), in_sandbox(&reads, running()), in_sandbox(&reads, pulls()), with_secret(&reads), on_machine(&reads)] {
        assert_eq!(ask_of(&mut w, &reads, command.clone()), MEMBER, "a reader's is the member's: {command:?}");
    }
    // A reader whose approvals ask first: the member's, through Hive.
    let watched = w.role("Watched reader", |r| {
        r.scope = Scope::Project { project: p.clone() };
        r.reads_only = true;
        r.asks_first = Some(AsksFirst::Commands);
    });
    let watched = w.thread_in(&p, &watched, "Watched");
    assert_eq!(ask_of(&mut w, &watched, in_sandbox(&watched, JobSandbox::default())), MEMBER);
    // Nor does Hive run a reader's unasked.
    assert_eq!(ask_of(&mut w, &hive, in_sandbox(&reads, JobSandbox::default())), OWN);
}

/// Hive's yes keeps the job's id with the ask, unused; the hub's start
/// makes the job under it, as Hive's; used, the worker is told Hive
/// answered and the job's id, once.
#[test]
fn hives_yes_starts_the_job_and_tells_the_worker() {
    let mut w = World::new();
    let (_, hive, _, careful) = project(&mut w);
    let ask = raised(&w.ok(World::agent(&careful), in_sandbox(&careful, JobSandbox::default())));
    let job = kept_job(&w, &ask.id);
    let id = job.id.clone().expect("the job's id is kept as it is asked");
    w.ok(World::agent(&hive), answer(&ask, AnswerValue::Yes, ""));
    let given = w.ask(&ask.id).parts[0].answer.clone().unwrap();
    assert_eq!((given.by, given.hive, given.used), (None, Some(hive.clone()), None));
    let words = told(&w, &careful);
    assert!(words.contains("Hive answered your ask") && words.contains(id.as_str()), "{words}");
    assert!(w.store.all::<Job>().unwrap().is_empty(), "the record alone starts nothing");
    let made = created(&hub_starts(&mut w, &ask, job.clone()).unwrap());
    assert_eq!(made, id);
    let row = w.store.find::<Job>(id.as_str()).unwrap().unwrap();
    assert_eq!((row.thread, row.by), (careful.clone(), Some(World::agent(&hive))));
    hub_used(&mut w, &ask, None);
    assert!(w.ask(&ask.id).parts[0].answer.as_ref().unwrap().used.is_some());
    // Started once: the same yes starts nothing more.
    assert!(hub_starts(&mut w, &ask, job).unwrap().replayed);
    let mut other = kept_job(&w, &ask.id);
    other.id = None;
    let again = Envelope::new(format!("setting-approved:{}:{}-again", ask.id, ask.parts[0].id), Actor::Hub, Command::JobStart(other));
    assert!(matches!(w.store.apply(&again, w.now), Err(Rejected::NotAllowed { .. })));
}

/// Hive's no starts nothing; its note reaches the worker.
#[test]
fn hives_no_starts_nothing_and_its_note_reaches_the_worker() {
    let mut w = World::new();
    let (_, hive, _, careful) = project(&mut w);
    let ask = raised(&w.ok(World::agent(&careful), in_sandbox(&careful, JobSandbox::default())));
    w.ok(World::agent(&hive), answer(&ask, AnswerValue::No, "Run the narrower test first"));
    let words = told(&w, &careful);
    assert!(words.contains("Hive answered your ask") && words.contains(": no") && words.contains("Run the narrower test first"), "{words}");
    let job = kept_job(&w, &ask.id);
    assert!(matches!(hub_starts(&mut w, &ask, job), Err(Rejected::NotAllowed { .. })));
    assert!(w.store.all::<Job>().unwrap().is_empty());
}

/// The hub never starts a job on nothing: an id not made from an ask, an
/// ask not answered, a job other than the one asked, or the member's own
/// yes; nor on a copy of the hub that moved away.
#[test]
fn the_hub_starts_a_job_only_on_hives_yes_to_that_job() {
    let mut w = World::new();
    let (_, hive, worker, careful) = project(&mut w);
    let plain = Envelope::new("job-of-its-own", Actor::Hub, on_machine(&worker));
    assert!(matches!(w.store.apply(&plain, w.now), Err(Rejected::NotAllowed { .. })));
    let ask = raised(&w.ok(World::agent(&careful), in_sandbox(&careful, JobSandbox::default())));
    let job = kept_job(&w, &ask.id);
    assert!(matches!(hub_starts(&mut w, &ask, job.clone()), Err(Rejected::NotAllowed { .. })), "not answered yet");
    w.ok(World::agent(&hive), answer(&ask, AnswerValue::Yes, ""));
    let mut changed = job.clone();
    changed.command = "rm -rf /".into();
    assert!(matches!(hub_starts(&mut w, &ask, changed), Err(Rejected::NotAllowed { .. })), "another command");
    // A member's yes to his own ask is never started as the hub's.
    let mine = raised(&w.ok(World::agent(&hive), on_machine(&hive)));
    w.ok(w.member(), answer(&mine, AnswerValue::Yes, ""));
    let theirs = kept_job(&w, &mine.id);
    assert!(matches!(hub_starts(&mut w, &mine, theirs), Err(Rejected::NotAllowed { .. })));
    assert!(hub_starts(&mut w, &ask, job).is_ok());
}

/// A copy of the hub that moved away starts no job on Hive's yes.
#[test]
fn a_hub_that_moved_away_starts_no_hive_job() {
    let scratch = Scratch::new("hive-jobs-moved");
    let path = scratch.0.join("record.db");
    let mut w = World::with(pill_record::SqliteStore::open(&path).unwrap());
    let (_, hive, _, careful) = project(&mut w);
    let ask = raised(&w.ok(World::agent(&careful), in_sandbox(&careful, JobSandbox::default())));
    w.ok(World::agent(&hive), answer(&ask, AnswerValue::Yes, ""));
    let raw = rusqlite::Connection::open(&path).unwrap();
    raw.execute("UPDATE r_workspace SET body = json_set(body, '$.moved_to', 'https://hub.example')", []).unwrap();
    drop(raw);
    let job = kept_job(&w, &ask.id);
    match hub_starts(&mut w, &ask, job) {
        Err(Rejected::NotAllowed { reason }) => assert!(reason.contains("the hub moved to"), "{reason}"),
        other => panic!("{other:?}"),
    }
    assert!(w.store.all::<Job>().unwrap().is_empty());
}

/// Hive answers no setting but a job: a setting a worker asks for is
/// still the member's, and Hive's answer is refused.
#[test]
fn hive_answers_no_other_setting() {
    let mut w = World::new();
    let (p, hive, worker, _) = project(&mut w);
    let gates = w.store.find::<Project>(p.as_str()).unwrap().unwrap().settings.gates;
    for command in [Command::WorkspaceSetAsksFirst(SetAsksFirst { asks_first: AsksFirst::Everything }), Command::ProjectSetGates(ProjectSetGates { project: p.clone(), gates })] {
        let ask = raised(&w.ok(World::agent(&worker), command.clone()));
        assert_eq!(ask.for_hive, None, "{command:?}");
        assert!(matches!(w.refused(World::agent(&hive), answer(&ask, AnswerValue::Yes, "")), Rejected::NotAllowed { .. }), "{command:?}");
    }
}

/// Approvals that ask first, the workspace's or Hive's role's own: Hive
/// runs nothing unasked beyond any thread's own, and a worker's job is
/// asked of the member.
#[test]
fn supervised_approvals_leave_jobs_to_the_member() {
    let mut w = World::new();
    let (p, hive, worker, careful) = project(&mut w);
    w.ok(w.member(), Command::WorkspaceSetAsksFirst(SetAsksFirst { asks_first: AsksFirst::Commands }));
    assert_eq!(ask_of(&mut w, &hive, in_sandbox(&worker, JobSandbox::default())), OWN);
    assert_eq!(ask_of(&mut w, &careful, in_sandbox(&careful, JobSandbox::default())), MEMBER);
    // Hive's role asks first, the workspace nothing.
    w.ok(w.member(), Command::WorkspaceSetAsksFirst(SetAsksFirst { asks_first: AsksFirst::Nothing }));
    let role = w.project_role(&p, ProjectRole::Hive);
    set_role(&mut w, &role, None, Some(AsksFirst::Commands));
    assert_eq!(ask_of(&mut w, &hive, in_sandbox(&hive, JobSandbox::default())), OWN);
    assert_eq!(ask_of(&mut w, &careful, in_sandbox(&careful, JobSandbox::default())), MEMBER);
    // The worker's own new sandbox runs, as its own approvals say.
    created(&w.ok(World::agent(&worker), in_sandbox(&worker, JobSandbox::default())));
}

/// A Hive that may no longer decide jobs (made to only read) runs none
/// unasked for another thread, nor one of its own beyond a throwaway (a
/// new sandbox destroyed once it ends, nothing pulled back, no secret),
/// and is asked of none. A yes it gave before is not started: the
/// worker is told in its own words to ask again. An ask still open is not
/// stranded: Hive's yes is refused telling it to answer no with a note,
/// its no closes the ask, and the worker's new ask reaches the member.
#[test]
fn a_hive_that_may_no_longer_decide_leaves_no_ask_stranded() {
    let mut w = World::new();
    let (p, hive, _, careful) = project(&mut w);
    let before = raised(&w.ok(World::agent(&careful), in_sandbox(&careful, JobSandbox::default())));
    let pending = raised(&w.ok(World::agent(&careful), in_sandbox(&careful, JobSandbox::default())));
    assert!(pending.for_hive.is_some());
    w.ok(World::agent(&hive), answer(&before, AnswerValue::Yes, ""));
    let role = w.project_role(&p, ProjectRole::Hive);
    set_role(&mut w, &role, Some(true), None);
    // Its own throwaway job, as any reader's, runs unasked; nothing more.
    created(&w.ok(World::agent(&hive), in_sandbox(&hive, JobSandbox::default())));
    for command in [in_sandbox(&careful, JobSandbox::default()), in_sandbox(&hive, kept()), in_sandbox(&hive, pulls()), with_secret(&hive)] {
        assert_eq!(ask_of(&mut w, &hive, command.clone()), OWN, "{command:?}");
    }
    let made = w.store.all::<Job>().unwrap().len();
    // Said yes before: the hub's start is refused, and the worker told.
    let job = kept_job(&w, &before.id);
    let why = match hub_starts(&mut w, &before, job) {
        Err(Rejected::NotAllowed { reason }) => reason,
        other => panic!("{other:?}"),
    };
    hub_used(&mut w, &before, Some(&format!("could not be done: {why}")));
    let words = told(&w, &careful);
    let line = words.lines().rfind(|l| l.contains("did not start")).unwrap_or_else(|| panic!("{words}"));
    assert!(line.contains("you asked Hive for") && line.contains("Hive can no longer decide this job; call `job_start` again and the member will be asked"), "{line}");
    assert!(!line.contains("this thread"), "Hive's words reached the worker: {line}");
    assert_eq!(w.store.all::<Job>().unwrap().len(), made, "the yes given before started nothing");
    // Still open: Hive's yes is refused with what to do instead.
    match w.refused(World::agent(&hive), answer(&pending, AnswerValue::Yes, "")) {
        Rejected::NotAllowed { reason } => assert!(reason.contains("answer it `no` with a note"), "{reason}"),
        other => panic!("{other:?}"),
    }
    w.ok(World::agent(&hive), answer(&pending, AnswerValue::No, "Call job_start again: the member decides it now"));
    assert_eq!(w.ask(&pending.id).state, AskState::Answered);
    assert!(told(&w, &careful).contains("the member decides it now"));
    assert_eq!(ask_of(&mut w, &careful, in_sandbox(&careful, JobSandbox::default())), MEMBER);
}

/// Another project's Hive answers none of this project's jobs, and runs
/// none for its threads: there is no such thread to it.
#[test]
fn another_projects_hive_decides_nothing_here() {
    let mut w = World::new();
    let (_, _, worker, careful) = project(&mut w);
    let other = w.project("Elsewhere");
    let theirs = w.hive(&other);
    let ask = raised(&w.ok(World::agent(&careful), in_sandbox(&careful, JobSandbox::default())));
    assert!(matches!(w.refused(World::agent(&theirs), answer(&ask, AnswerValue::Yes, "")), Rejected::NotAllowed { .. }));
    let jobs = asks(&w);
    assert!(matches!(w.refused(World::agent(&theirs), in_sandbox(&worker, JobSandbox::default())), Rejected::NotFound { .. }));
    assert_eq!(asks(&w), jobs);
}

/// A sandbox job runs on a sandbox provider, never at a place (bugs/triage
/// #37444): one naming a place, kept from the work or not, is refused as
/// invalid before anyone is asked, on every way in: a worker's that would
/// run unasked, Hive's own, a careful worker's asked of the member, and
/// the member's own word.
#[test]
fn a_sandbox_job_naming_a_place_is_refused_before_anyone_is_asked() {
    let mut w = World::new();
    let (_, hive, worker, careful) = project(&mut w);
    let other = w.project("Elsewhere");
    let kept_from_work = w.place("Office", 2);
    let reach = Reach { projects: ProjectReach::Only { projects: vec![other] }, threads: ThreadReach::None, lines: Vec::new(), except: Vec::new() };
    w.ok(w.member(), Command::ReachSet(ReachSet { inherit: false, target: ReachTarget::Place { place: kept_from_work.clone() }, reach: Some(reach), force: true }));
    let open = w.place("Studio", 2);
    let at = |thread: &ThreadId, place: &PlaceId| Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: thread.clone(), command: "make".into(), place: Some(place.clone()), sandbox: Some(JobSandbox::default()), notify_on_end: None, node: None, folder: None, if_allowed: false });
    let (before, jobs) = (asks(&w), w.store.all::<Job>().unwrap().len());
    for place in [&kept_from_work, &open] {
        for (by, thread) in [(World::agent(&worker), &worker), (World::agent(&hive), &hive), (World::agent(&careful), &careful), (w.member(), &worker)] {
            let refused = w.refused(by, at(thread, place));
            assert!(matches!(&refused, Rejected::Invalid { reason } if reason.contains("`place` can't be set on a sandbox job")), "{refused:?}");
        }
    }
    assert_eq!(asks(&w), before, "nobody was asked");
    assert_eq!(w.store.all::<Job>().unwrap().len(), jobs, "no job was made");
    // Without the place, the worker's runs unasked as ever.
    created(&w.ok(World::agent(&worker), in_sandbox(&worker, JobSandbox::default())));
}

/// A contact's conversation never runs a job unasked or has one decided
/// by Hive: one for it is asked of the member, and an ask raised before
/// the thread became one is no ask to Hive at all.
#[test]
fn a_contacts_conversation_never_has_a_job_decided_by_hive() {
    let scratch = Scratch::new("hive-jobs-contact");
    let path = scratch.0.join("record.db");
    let mut w = World::with(pill_record::SqliteStore::open(&path).unwrap());
    let (_, hive, _, careful) = project(&mut w);
    let ask = raised(&w.ok(World::agent(&careful), in_sandbox(&careful, JobSandbox::default())));
    let raw = rusqlite::Connection::open(&path).unwrap();
    let tag = r#"{"session_context":"message_assistant","contact_id":"ctc_01ARZ3NDEKTSV4RRFFQ69G5FA1","contact_name":"Maya","contact_tier":"trusted","line":"imessage"}"#;
    raw.execute("UPDATE r_thread SET body = json_set(body, '$.assistant', json(?)) WHERE id = ?", [tag, careful.as_str()]).unwrap();
    drop(raw);
    assert!(w.store.find::<Thread>(careful.as_str()).unwrap().unwrap().contact_conversation());
    // Raised in what is now a contact's conversation, held from Hive: no
    // ask to it at all (`Viewer::ask_seen`), so it decides nothing.
    let refused = w.refused(World::agent(&hive), answer(&ask, AnswerValue::Yes, ""));
    assert!(matches!(&refused, Rejected::NotFound { row } if row.kind == RowKind::Ask && row.id == ask.id.as_str()), "{refused:?}");
    // Hive's job for it is never run unasked: refused, or asked of the member.
    let jobs = w.store.all::<Job>().unwrap().len();
    match w.send(World::agent(&hive), in_sandbox(&careful, JobSandbox::default())) {
        Err(_) => {}
        Ok(applied) => assert_eq!(raised(&applied).for_hive, None),
    }
    assert_eq!(w.store.all::<Job>().unwrap().len(), jobs);
}

/// A folder is sent unasked only when it is the thread's own (its own
/// folder in Pill's state, or its own paths); Hive sends a thread's own
/// for it. Any other folder, a whole volume or a folder of logins
/// included, is never sent unasked nor decided by Hive.
#[test]
fn only_a_threads_own_folders_are_sent_unasked_or_decided_by_hive() {
    let mut w = World::new();
    let (p, hive, worker, careful) = project(&mut w);
    claims(&mut w, &p, &worker, "/srv/work/wt-a");
    claims(&mut w, &p, &careful, "/srv/work/wt-b");
    created(&w.ok(World::agent(&worker), in_sandbox(&worker, folder("/srv/work/wt-a/crates"))));
    let own = format!("~/.pill/node/threads/{worker}/scratch");
    created(&w.ok(World::agent(&worker), in_sandbox(&worker, folder(&own))));
    // Hive sends a worker's own folders for it.
    created(&w.ok(World::agent(&hive), in_sandbox(&worker, folder("/srv/work/wt-a"))));
    created(&w.ok(World::agent(&hive), in_sandbox(&worker, folder(&own))));
    // Under B98 unrestricted task-path parity, sibling worktrees are sent
    // unasked by owner threads / Hive and decided by Hive for careful roles.
    created(&w.ok(World::agent(&worker), in_sandbox(&worker, folder("/srv/work/wt-c"))));
    created(&w.ok(World::agent(&hive), in_sandbox(&hive, folder("/srv/work/wt-c"))));
    created(&w.ok(World::agent(&hive), in_sandbox(&worker, folder("/srv/work/wt-c"))));
    assert_eq!(ask_of(&mut w, &careful, in_sandbox(&careful, folder("/srv/work/wt-b"))), HIVE);
    assert_eq!(ask_of(&mut w, &careful, in_sandbox(&careful, folder("/srv/work/wt-c"))), HIVE);
    let jobs = w.store.all::<Job>().unwrap().len();
    for never in ["/Volumes/ExternalDisk", "~/.codex"] {
        // Whole volumes and login folders stay member-only for everyone.
        for thread in [&hive, &worker] {
            match w.send(World::agent(&hive), in_sandbox(thread, folder(never))) {
                Err(_) => {}
                Ok(applied) => assert_eq!(asked(&w, &applied), OWN, "{never}"),
            }
        }
        for by in [&worker, &careful] {
            match w.send(World::agent(by), in_sandbox(by, folder(never))) {
                Err(_) => {}
                Ok(applied) => assert_eq!(asked(&w, &applied), MEMBER, "{never}"),
            }
        }
    }
    for never in ["/", "~", "~/.ssh", "~/.pill/node/threads/thr_01JD0000000000000000000002"] {
        match w.send(World::agent(&careful), in_sandbox(&careful, folder(never))) {
            Err(_) => {}
            Ok(applied) => assert_eq!(asked(&w, &applied), MEMBER, "{never}"),
        }
    }
    assert_eq!(w.store.all::<Job>().unwrap().len(), jobs, "nothing ran");
}
