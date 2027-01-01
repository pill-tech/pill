//! A thread that only reads (its role's `reads_only`, or a helper of such a
//! thread) runs a throwaway sandbox job of its own unasked: a new sandbox
//! destroyed once it ends, that pulls no files back and is given no secret,
//! sending only a folder it may send, while its approvals ask nothing
//! first. Everything more stays asked of the member, never of Hive: a
//! sandbox kept (bounded or not) or one already running (its own kept one
//! too), files pulled back anywhere, a kept secret, a folder of logins,
//! supervised approvals, a command on a machine, and a job for another
//! thread (a read-only Hive's too). What is never sent at all (the
//! machine's root, the home folder, keys, another thread's own folder, a
//! whole volume), a sandbox job naming a place, and any job of a contact's
//! conversation are refused before anything is asked.
//!
//! Run with `cargo test -p pill-record --test sandboxes readonly_sandbox_jobs::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::sandbox_jobs::{JobPlacement, JobPull, PlacementReason};
use pill_proto::*;

fn boat(w: &mut World) -> SandboxProviderId {
    w.ok(w.member(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true, capabilities: None }));
    let ws = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap();
    ws.sandbox_providers.into_iter().find(|p| p.name == "boat.dev").expect("boat.dev").id
}

fn job(thread: &ThreadId, sandbox: Option<JobSandbox>) -> Command {
    Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: thread.clone(), command: "cargo test --locked".into(), place: None, sandbox, notify_on_end: None, node: None, folder: None, if_allowed: false })
}

fn in_sandbox(thread: &ThreadId, sandbox: JobSandbox) -> Command {
    job(thread, Some(sandbox))
}

fn on_machine(thread: &ThreadId) -> Command {
    job(thread, None)
}

/// A throwaway job given a kept secret.
fn with_secret(thread: &ThreadId, sandbox: JobSandbox) -> Command {
    match in_sandbox(thread, sandbox) {
        Command::JobStart(mut start) => {
            start.secrets.insert("TOKEN".into(), "api-token".into());
            Command::JobStart(start)
        }
        _ => unreachable!(),
    }
}

fn throwaway() -> JobSandbox {
    JobSandbox::default()
}

fn folder(f: &str) -> JobSandbox {
    JobSandbox { folder: Some(f.into()), ..JobSandbox::default() }
}

fn kept(ttl: Option<u32>) -> JobSandbox {
    JobSandbox { keep: true, ttl_s: ttl, ..JobSandbox::default() }
}

fn running(id: &str) -> JobSandbox {
    JobSandbox { sandbox: Some(id.into()), ..JobSandbox::default() }
}

fn pull(to: Option<&str>) -> JobSandbox {
    JobSandbox { pull: Some(JobPull { paths: vec!["out".into()], to: to.map(str::to_owned) }), ..JobSandbox::default() }
}

fn jobs(w: &World) -> usize {
    w.store.all::<Job>().unwrap().len()
}

fn asks(w: &World) -> usize {
    w.store.all::<Ask>().unwrap().len()
}

/// A folder of its own for a test's record, removed when the test ends,
/// even on a panic.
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

/// Why `by`'s `command` was refused as invalid, nothing made or asked.
fn refused_why(w: &mut World, by: &ThreadId, command: Command) -> String {
    let (jobs_before, asks_before) = (jobs(w), asks(w));
    let why = match w.refused(World::agent(by), command.clone()) {
        Rejected::Invalid { reason } => reason,
        other => panic!("not refused as invalid: {other:?} ({command:?})"),
    };
    assert_eq!((jobs(w), asks(w)), (jobs_before, asks_before), "nothing made or asked: {command:?}");
    why
}

const RAN: &str = "ran unasked";
const MEMBER: &str = "asked of the member";
const HIVE: &str = "asked of Hive";
const REFUSED: &str = "refused";
const NOT_FOUND: &str = "not found";

/// How `by`'s `command` came out: run unasked (a job made as `by`'s, no
/// ask), asked of the member (`for_hive: None`, no job), asked of Hive, or
/// refused outright (nothing made or asked).
fn tried(w: &mut World, by: &ThreadId, command: Command) -> &'static str {
    let (jobs_before, asks_before) = (jobs(w), asks(w));
    let said = match w.send(World::agent(by), command.clone()) {
        Ok(applied) => match &applied.output {
            Output::Created { row } if row.kind == RowKind::Job => {
                let made = w.store.find::<Job>(row.id.as_str()).unwrap().unwrap();
                assert_eq!(made.by, Some(World::agent(by)), "kept as the caller's: {command:?}");
                RAN
            }
            Output::Raised { ask } if ask.for_hive.is_none() => MEMBER,
            Output::Raised { .. } => HIVE,
            other => panic!("neither ran nor asked: {other:?} ({command:?})"),
        },
        Err(Rejected::Invalid { .. }) => REFUSED,
        Err(Rejected::NotFound { .. }) => NOT_FOUND,
        Err(other) => panic!("{other:?} ({command:?})"),
    };
    let (made, raised) = (jobs(w) - jobs_before, asks(w) - asks_before);
    match said {
        RAN => assert_eq!((made, raised), (1, 0), "{command:?}"),
        MEMBER | HIVE => assert_eq!((made, raised), (0, 1), "{command:?}"),
        _ => assert_eq!((made, raised), (0, 0), "{command:?}"),
    }
    said
}

fn reader_role(w: &mut World, p: &ProjectId, name: &str, asks_first: Option<AsksFirst>) -> RoleId {
    w.role(name, |r| {
        r.scope = Scope::Project { project: p.clone() };
        r.reads_only = true;
        r.asks_first = asks_first;
    })
}

/// A project on boat.dev with its Hive and a reader whose approvals are
/// the workspace's (asking nothing first).
fn setup(w: &mut World) -> (SandboxProviderId, ProjectId, ThreadId, ThreadId) {
    let on = boat(w);
    let p = w.project("Web");
    let hive = w.hive(&p);
    let role = reader_role(w, &p, "Reader", None);
    let reads = w.thread_in(&p, &role, "Reads");
    (on, p, hive, reads)
}

/// A helper `parent` starts in its own role (one that only reads starts
/// only threads that only read), under it as a helper.
fn helper_of(w: &mut World, parent: &ThreadId) -> ThreadId {
    let row = w.store.find::<Thread>(parent.as_str()).unwrap().unwrap();
    let mut create = new_thread(row.project.as_ref(), "A helper");
    create.role = row.role.clone();
    create.parent = Some(ThreadParent { thread: parent.clone(), parent_as: ParentAs::Helper });
    let id: ThreadId = made(&w.ok(World::agent(parent), Command::ThreadCreate(create)));
    let row = w.store.find::<Thread>(id.as_str()).unwrap().unwrap();
    assert_eq!(row.parent.map(|p| (p.thread, p.parent_as)), Some((parent.clone(), ParentAs::Helper)), "the premise: a helper");
    id
}

fn set_hive_reads_only(w: &mut World, p: &ProjectId) {
    let role = w.project_role(p, ProjectRole::Hive);
    w.ok(w.member(), Command::RoleUpdate(serde_json::from_value(serde_json::json!({ "role": role, "reads_only": true })).unwrap()));
}

/// The hub says a job kept a sandbox named `sandbox` on `provider`, and
/// the job ended.
fn hub_kept(w: &mut World, id: &JobId, provider: &SandboxProviderId, sandbox: &str) {
    let said = |state: JobState, placement: Option<JobPlacement>, sandbox_id: Option<&str>| {
        Command::HubJobState(JobStateSet { job: id.clone(), state, exit_code: state.ended().then_some(0), reason: None, placement, output_bytes: 0, output_tail: None, sandbox_id: sandbox_id.map(str::to_owned), sandbox_destroyed: false })
    };
    w.hub(said(JobState::Running, Some(JobPlacement { provider: provider.clone(), reason: PlacementReason::Primary }), None)).unwrap();
    w.hub(said(JobState::Running, None, Some(sandbox))).unwrap();
    w.hub(said(JobState::Done, None, None)).unwrap();
}

// ------------------------------------------------------------- runs unasked

/// A reader's own throwaway job runs unasked: the folder it would send by
/// default, a folder a task may name, or none sent at all.
#[test]
fn a_readers_own_throwaway_job_runs_unasked() {
    let mut w = World::new();
    let (_, _, _, reads) = setup(&mut w);
    for sandbox in [throwaway(), folder("/srv/work/wt-a"), JobSandbox { upload: false, ..JobSandbox::default() }] {
        assert_eq!(tried(&mut w, &reads, in_sandbox(&reads, sandbox.clone())), RAN, "{sandbox:?}");
    }
}

/// A time to live on a sandbox it does not keep leaves it destroyed once
/// the job ends, so still a throwaway; nor does the base it starts from,
/// its size or a warm base it boots from change what is asked.
#[test]
fn a_time_to_live_base_or_size_leaves_a_throwaway_unasked() {
    let mut w = World::new();
    let (_, _, _, reads) = setup(&mut w);
    let ttl = JobSandbox { ttl_s: Some(3_600), ..JobSandbox::default() };
    assert!(ttl.destroys(), "the premise: not kept, it is destroyed");
    assert_eq!(tried(&mut w, &reads, in_sandbox(&reads, ttl)), RAN, "ttl_s without keep");
    for sandbox in [
        JobSandbox { image: Some("ubuntu-24.04".into()), ..JobSandbox::default() },
        JobSandbox { size: Some("small".into()), ..JobSandbox::default() },
        JobSandbox { from: Some("rust-warm".into()), ..JobSandbox::default() },
    ] {
        assert_eq!(tried(&mut w, &reads, in_sandbox(&reads, sandbox.clone())), RAN, "{sandbox:?}");
        assert_eq!(tried(&mut w, &reads, in_sandbox(&reads, JobSandbox { keep: true, ..sandbox.clone() })), MEMBER, "kept: {sandbox:?}");
    }
}

/// A reader whose own approvals ask nothing first runs it unasked though
/// the workspace's ask before commands.
#[test]
fn a_reader_whose_own_approvals_ask_nothing_runs_it_over_the_workspaces() {
    let mut w = World::new();
    boat(&mut w);
    let p = w.project("Web");
    w.ok(w.member(), Command::WorkspaceSetAsksFirst(SetAsksFirst { asks_first: AsksFirst::Commands }));
    let role = reader_role(&mut w, &p, "Bold reader", Some(AsksFirst::Nothing));
    let reads = w.thread_in(&p, &role, "Reads");
    assert_eq!(tried(&mut w, &reads, in_sandbox(&reads, throwaway())), RAN);
    assert_eq!(tried(&mut w, &reads, in_sandbox(&reads, folder("/srv/work/wt-a"))), RAN);
}

/// A reader's helper only reads too, and is held to the same rule: its own
/// throwaway job runs unasked; anything more is the member's.
#[test]
fn a_readers_helper_runs_its_own_throwaway_job_alone_unasked() {
    let mut w = World::new();
    let (_, _, _, reads) = setup(&mut w);
    let helper = helper_of(&mut w, &reads);
    assert_eq!(tried(&mut w, &helper, in_sandbox(&helper, throwaway())), RAN);
    for command in [
        in_sandbox(&helper, kept(None)),
        in_sandbox(&helper, kept(Some(3_600))),
        in_sandbox(&helper, pull(None)),
        in_sandbox(&helper, running("sb-1")),
        with_secret(&helper, throwaway()),
    ] {
        assert_eq!(tried(&mut w, &helper, command.clone()), MEMBER, "{command:?}");
    }
}

/// A Hive made to only read runs its own throwaway job unasked, as any
/// reader does.
#[test]
fn a_read_only_hive_runs_its_own_throwaway_job_unasked() {
    let mut w = World::new();
    let (_, p, hive, _) = setup(&mut w);
    set_hive_reads_only(&mut w, &p);
    assert_eq!(tried(&mut w, &hive, in_sandbox(&hive, throwaway())), RAN);
}

// ---------------------------------------------------- the member's, still

/// A sandbox kept is the member's for a reader, bounded or not: a bounded
/// time to live on a provider that ends it then (which runs unasked for a
/// thread that writes) is no way past the ask.
#[test]
fn a_kept_sandbox_is_asked_even_bounded() {
    let mut w = World::new();
    let (_, p, _, reads) = setup(&mut w);
    let worker = w.thread(Some(&p), "Worker");
    assert_eq!(tried(&mut w, &worker, in_sandbox(&worker, kept(Some(3_600)))), RAN, "the premise: bounded, a writer's runs");
    for sandbox in [kept(None), kept(Some(3_600))] {
        assert_eq!(tried(&mut w, &reads, in_sandbox(&reads, sandbox.clone())), MEMBER, "{sandbox:?}");
    }
}

/// A sandbox already running is the member's for a reader: one no job of
/// its kept, and even one a job of its own kept before its role came to
/// only read.
#[test]
fn a_sandbox_already_running_is_asked_even_its_own() {
    let mut w = World::new();
    let on = boat(&mut w);
    let p = w.project("Web");
    let role = reader_role(&mut w, &p, "Reader", None);
    w.ok(w.member(), Command::RoleUpdate(serde_json::from_value(serde_json::json!({ "role": role, "reads_only": false })).unwrap()));
    let reads = w.thread_in(&p, &role, "Reads");
    let id = match &w.ok(World::agent(&reads), in_sandbox(&reads, kept(Some(7_200)))).output {
        Output::Created { row } if row.kind == RowKind::Job => JobId::parse(&row.id).unwrap(),
        other => panic!("the premise: a writer keeps one unasked: {other:?}"),
    };
    hub_kept(&mut w, &id, &on, "sb-own");
    assert_eq!(tried(&mut w, &reads, in_sandbox(&reads, running("sb-own"))), RAN, "the premise: its owner runs in it unasked");
    w.ok(w.member(), Command::RoleUpdate(serde_json::from_value(serde_json::json!({ "role": role, "reads_only": true })).unwrap()));
    assert_eq!(tried(&mut w, &reads, in_sandbox(&reads, running("sb-own"))), MEMBER, "its own kept sandbox");
    assert_eq!(tried(&mut w, &reads, in_sandbox(&reads, running("sb-1"))), MEMBER, "one no job of its kept");
    assert_eq!(tried(&mut w, &reads, in_sandbox(&reads, throwaway())), RAN, "a throwaway still runs");
}

/// Files pulled back are the member's for a reader, wherever they land:
/// the folder it works in, its own folder in Pill's state, anywhere else.
#[test]
fn a_pull_is_asked_wherever_it_lands() {
    let mut w = World::new();
    let (_, _, hive, reads) = setup(&mut w);
    // The premise: a thread that writes pulls into its own unasked.
    assert_eq!(tried(&mut w, &hive, in_sandbox(&hive, pull(Some(&format!("~/.pill/node/threads/{hive}/out"))))), RAN);
    let own = format!("~/.pill/node/threads/{reads}/out");
    for to in [None, Some(own.as_str()), Some("/workspace/out")] {
        assert_eq!(tried(&mut w, &reads, in_sandbox(&reads, pull(to))), MEMBER, "{to:?}");
    }
}

/// A kept secret given to a reader's job is the member's.
#[test]
fn a_secret_is_asked() {
    let mut w = World::new();
    let (_, _, _, reads) = setup(&mut w);
    assert_eq!(tried(&mut w, &reads, with_secret(&reads, throwaway())), MEMBER);
    assert_eq!(tried(&mut w, &reads, with_secret(&reads, JobSandbox { upload: false, ..JobSandbox::default() })), MEMBER);
}

/// A folder that holds logins is asked of the member, never of Hive. A
/// whole volume, or what is never sent at all (the machine's root, the
/// home folder, keys, another thread's own folder), is refused before
/// anything is asked (`JobSandbox::check_for`).
#[test]
fn a_folder_of_logins_is_asked_and_a_volume_or_secret_folder_is_refused() {
    let mut w = World::new();
    let (_, _, _, reads) = setup(&mut w);
    for logins in ["~/.codex", "~/.config", "~/Library/Application Support"] {
        assert_eq!(tried(&mut w, &reads, in_sandbox(&reads, folder(logins))), MEMBER, "{logins}");
    }
    let other = w.thread(None, "Another");
    let theirs = format!("~/.pill/node/threads/{other}");
    for never in ["/Volumes/ExternalDisk", "/", "~", "~/.ssh", theirs.as_str()] {
        assert_eq!(tried(&mut w, &reads, in_sandbox(&reads, folder(never))), REFUSED, "{never}");
        let why = refused_why(&mut w, &reads, in_sandbox(&reads, folder(never)));
        assert!(why.starts_with("the folder sent to a sandbox: "), "{never}: {why}");
    }
}

/// A reader whose approvals ask first, its role's or the workspace's, asks
/// the member for even a throwaway job, never Hive.
#[test]
fn supervised_approvals_ask_the_member() {
    let mut w = World::new();
    let (_, p, _, reads) = setup(&mut w);
    for (name, asks_first) in [("Careful reader", AsksFirst::Commands), ("Wary reader", AsksFirst::Everything)] {
        let role = reader_role(&mut w, &p, name, Some(asks_first));
        let t = w.thread_in(&p, &role, name);
        assert_eq!(tried(&mut w, &t, in_sandbox(&t, throwaway())), MEMBER, "{name}");
    }
    w.ok(w.member(), Command::WorkspaceSetAsksFirst(SetAsksFirst { asks_first: AsksFirst::Commands }));
    assert_eq!(tried(&mut w, &reads, in_sandbox(&reads, throwaway())), MEMBER, "the workspace's");
}

/// A reader's command on its machine is the member's.
#[test]
fn a_command_on_a_machine_is_asked() {
    let mut w = World::new();
    let (_, _, _, reads) = setup(&mut w);
    assert_eq!(tried(&mut w, &reads, on_machine(&reads)), MEMBER);
}

/// A Hive that only reads runs no job for another thread unasked, a
/// throwaway one included, and decides none.
#[test]
fn a_read_only_hive_runs_no_job_for_another_thread_unasked() {
    let mut w = World::new();
    let (_, p, hive, _) = setup(&mut w);
    let worker = w.thread(Some(&p), "Worker");
    set_hive_reads_only(&mut w, &p);
    assert_eq!(tried(&mut w, &hive, in_sandbox(&worker, throwaway())), MEMBER);
    for command in [in_sandbox(&hive, kept(Some(3_600))), in_sandbox(&hive, pull(None)), with_secret(&hive, throwaway())] {
        assert_eq!(tried(&mut w, &hive, command.clone()), MEMBER, "{command:?}");
    }
}

/// A sandbox job runs on a sandbox provider, never at a place: a reader's
/// naming a place it is not covered by is refused as invalid before
/// anything is asked; one kept for a sealed compartment it is outside is
/// not there at all.
#[test]
fn a_sandbox_job_naming_a_place_is_refused_and_a_sealed_one_is_not_there() {
    let mut w = World::new();
    let (_, _, _, reads) = setup(&mut w);
    let at = |thread: &ThreadId, place: &PlaceId| Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: thread.clone(), command: "make".into(), place: Some(place.clone()), sandbox: Some(throwaway()), notify_on_end: None, node: None, folder: None, if_allowed: false });
    let elsewhere = w.project("Elsewhere");
    let office = w.place("Office", 2);
    let reach = |project: &ProjectId| Reach { projects: ProjectReach::Only { projects: vec![project.clone()] }, threads: ThreadReach::None, lines: Vec::new(), except: Vec::new() };
    w.ok(w.member(), Command::ReachSet(ReachSet { inherit: false, target: ReachTarget::Place { place: office.clone() }, reach: Some(reach(&elsewhere)), force: true }));
    assert_eq!(tried(&mut w, &reads, at(&reads, &office)), REFUSED);
    let why = refused_why(&mut w, &reads, at(&reads, &office));
    assert!(why.contains("`place` can't be set on a sandbox job"), "{why}");
    // Kept for a sealed compartment.
    let sealed = w.project("Vault");
    let compartment: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Vault's".into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: sealed.clone(), compartment: Some(compartment) }));
    let vault = w.place("Vault room", 2);
    w.ok(w.member(), Command::ReachSet(ReachSet { inherit: false, target: ReachTarget::Place { place: vault.clone() }, reach: Some(reach(&sealed)), force: true }));
    assert_eq!(tried(&mut w, &reads, at(&reads, &vault)), NOT_FOUND);
}

/// A reader's thread that is a contact's conversation never runs a job:
/// its throwaway one is refused outright, nothing made or asked.
#[test]
fn a_contacts_conversation_never_runs_one_unasked() {
    let scratch = Scratch::new("readonly-contact");
    let path = scratch.0.join("record.db");
    let mut w = World::with(pill_record::SqliteStore::open(&path).unwrap());
    let (_, _, _, reads) = setup(&mut w);
    let raw = rusqlite::Connection::open(&path).unwrap();
    let tag = r#"{"session_context":"message_assistant","contact_id":"ctc_01ARZ3NDEKTSV4RRFFQ69G5FA1","contact_name":"Maya","contact_tier":"trusted","line":"imessage"}"#;
    raw.execute("UPDATE r_thread SET body = json_set(body, '$.assistant', json(?)) WHERE id = ?", [tag, reads.as_str()]).unwrap();
    drop(raw);
    assert!(w.store.find::<Thread>(reads.as_str()).unwrap().unwrap().contact_conversation());
    let (jobs_before, asks_before) = (jobs(&w), asks(&w));
    let refused = w.refused(World::agent(&reads), in_sandbox(&reads, throwaway()));
    assert!(matches!(&refused, Rejected::NotAllowed { reason } if reason.contains("assistant can't do that")), "{refused:?}");
    assert_eq!((jobs(&w), asks(&w)), (jobs_before, asks_before), "nothing made or asked");
}
