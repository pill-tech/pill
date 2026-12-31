//! Files a job brings back (`pull`) into the workspace of the cloud sandbox
//! a thread's turn runs in (`itm_01MA53FY56QECJ2N21F0CFV210`): a thread at
//! no folder works in the workspace the hub recorded for its sandbox, said
//! as the turn starts (`hub.turn_started`'s `sandbox_workspace`) and kept as
//! `Thread::turn_sandbox_workspace` for that turn alone. A pull into it runs
//! unasked on every provider, wherever that provider made it; a pull
//! anywhere else is still asked, and where nothing is ever written still
//! refused. A folder the thread was given is never widened by it, and it is
//! never trusted once the turn ends or on a real node.
//!
//! Run with `cargo test -p pill-record --test sandboxes sandbox_pull_workspace::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::sandbox_jobs::JobPull;
use pill_proto::*;
use pill_record::RecordStore;

const CAREFUL: &str = "careful";

/// Workspaces three providers make: Home Sandbox's, boat.dev's fallback and
/// a custom provider's own.
const WORKSPACES: [&str; 3] = ["/workspace", "/home/user/workspace", "/srv/custom-sbx/workspace"];

struct Bench {
    w: World,
    /// Runs threads.
    runs: SandboxProviderId,
}

fn bench() -> Bench {
    let mut w = World::new();
    // Heavy jobs run on boat.dev.
    w.ok(w.member(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true, capabilities: None }));
    w.ok(
        w.member(),
        Command::SandboxProviderAdd(SandboxProviderAdd {
            kind: SandboxKind::Custom,
            plugin: "/opt/pill-sandbox-lab".into(),
            name: Some("Lab".into()),
            credential: None,
            fields: Some(SandboxFields::default()),
            capabilities: Some(SandboxCapabilities { endpoint: true, resume: true, isolated: true, closed_inbound: None, endpoint_revoke: false, ..Default::default() }),
            key: None,
            setup_url: None,
            tier: None,
            use_for_heavy_jobs: false,
        }),
    );
    let runs = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers.into_iter().find(|p| p.name == "Lab").unwrap().id;
    w.harness("a harness");
    let names = ModelNames { harnesses: vec![HarnessName { harness: "a harness".into(), name: CAREFUL.into() }], providers: Vec::new() };
    w.ok(w.member(), Command::ModelAdd(ModelAdd { name: CAREFUL.into(), names, efforts: Vec::new(), accounts: Vec::new() }));
    w.hub(Command::HubModelState(ModelStateSet { model: CAREFUL.into(), state: ModelState::Up })).unwrap();
    Bench { w, runs }
}

/// A real node, by id alone: the record checks no more of it here.
fn mac() -> NodeId {
    NodeId::parse("nod_01JD0000000000000000000M01").unwrap()
}

fn pull(paths: &[&str], to: Option<&str>) -> JobSandbox {
    JobSandbox { pull: Some(JobPull { paths: paths.iter().map(|p| (*p).to_owned()).collect(), to: to.map(str::to_owned) }), ..JobSandbox::default() }
}

/// A pull with no `to`, sending `folder`: it lands in the folder sent.
fn pull_sending(folder: &str) -> JobSandbox {
    JobSandbox { folder: Some(folder.into()), pull: Some(JobPull { paths: vec!["out".into()], to: None }), ..JobSandbox::default() }
}

fn in_sandbox(thread: &ThreadId, sandbox: JobSandbox) -> Command {
    Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: thread.clone(), command: "cargo test --locked".into(), place: None, sandbox: Some(sandbox), notify_on_end: None, node: None, folder: None, if_allowed: false })
}

impl Bench {
    /// A thread the member started, in `folder` when one is given, that runs
    /// in a sandbox of the provider that runs threads.
    fn thread(&mut self, folder: Option<&str>) -> ThreadId {
        self.thread_as(None, folder)
    }

    /// [`Bench::thread`], in `role`: one in a role the hub starts, as a member
    /// names none.
    fn thread_as(&mut self, role: Option<RoleId>, folder: Option<&str>) -> ThreadId {
        let mut create = new_thread(None, "Build");
        create.role = role;
        create.model = Some(CAREFUL.into());
        create.folder = folder.map(str::to_owned);
        let by = if create.role.is_some() {
            create.origin = Some(ThreadOrigin::Hub { why: "Dispatched".into(), hidden: false, scope: None });
            Actor::Hub
        } else {
            self.w.member()
        };
        let thread: ThreadId = made(&self.w.ok(by, Command::ThreadCreate(create)));
        self.target(&thread);
        thread
    }

    fn target(&mut self, thread: &ThreadId) {
        let target = Some(ExecTarget::Sandbox { provider: self.runs.clone() });
        self.w.ok(self.w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: thread.clone(), target, continue_with: None }));
    }

    fn row(&self, thread: &ThreadId) -> Thread {
        self.w.store.find::<Thread>(thread.as_str()).unwrap().unwrap()
    }

    /// Its turn is let in and the hub says it runs in its sandbox, working
    /// in `workspace`.
    fn runs_in(&mut self, thread: &ThreadId, workspace: Option<&str>) {
        let applied = self.w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: true, move_up_only_if_queued: false })).unwrap();
        assert_eq!(applied.output, Output::Started, "starts");
        self.started(thread, None, Some(self.runs.clone()), workspace);
    }

    fn started(&mut self, thread: &ThreadId, node: Option<NodeId>, provider: Option<SandboxProviderId>, workspace: Option<&str>) {
        let turn = self.row(thread).turn.expect("a turn, running");
        let start = TurnStart { thread: thread.clone(), turn, node, harness: None, model: None, after: None, place: None, message: None, sandbox_provider: provider, sandbox_workspace: workspace.map(str::to_owned), in_vm: false, node_begun: false };
        self.w.hub(Command::HubTurnStarted(start)).unwrap();
    }

    fn ends(&mut self, thread: &ThreadId) {
        self.w.hub(Command::HubTurnEnded(OnThread { thread: thread.clone() })).unwrap();
    }

    /// How `by`'s job start came out: `ran`, `asked` or `refused`.
    fn tried(&mut self, by: &ThreadId, sandbox: JobSandbox) -> &'static str {
        let w = &mut self.w;
        let n = w.store.all::<Job>().unwrap().len() + w.store.all::<Ask>().unwrap().len();
        match w.store.apply(&Envelope::new(format!("try-{n}-{sandbox:?}"), World::agent(by), in_sandbox(by, sandbox)), w.now) {
            Ok(applied) => match &applied.output {
                Output::Created { row } if row.kind == RowKind::Job => "ran",
                Output::Raised { .. } => "asked",
                other => panic!("neither ran nor asked: {other:?}"),
            },
            Err(Rejected::Invalid { .. }) => "refused",
            Err(other) => panic!("{other:?}"),
        }
    }
}

/// Spec 1: a pull into the workspace the hub recorded runs unasked on every
/// provider; anywhere else is still asked; where nothing is written, refused.
#[test]
fn a_pull_into_the_sandbox_workspace_of_its_turn_runs_unasked_on_every_provider() {
    for workspace in WORKSPACES {
        let mut b = bench();
        let t = b.thread(None);
        b.runs_in(&t, Some(workspace));
        let row = b.row(&t);
        assert_eq!(row.turn_sandbox_workspace.as_deref(), Some(workspace), "{row:?}");
        assert_eq!(row.folder, None);

        assert_eq!(b.tried(&t, pull(&["dist"], Some(workspace))), "ran", "{workspace}");
        assert_eq!(b.tried(&t, pull(&["dist"], Some(&format!("{workspace}/app/out")))), "ran", "{workspace}");
        assert_eq!(b.tried(&t, pull_sending(&format!("{workspace}/app"))), "ran", "{workspace}: lands in the folder sent");
        assert_eq!(b.tried(&t, pull(&["out"], None)), "ran", "{workspace}: lands where it works");
        for to in ["/tmp/out", "/srv/other", &format!("{workspace}-other")] {
            assert_eq!(b.tried(&t, pull(&["config"], Some(to))), "asked", "{workspace}: {to}");
        }
        // Where a pull could run code on the machine: never unasked.
        assert_ne!(b.tried(&t, pull(&["config"], Some("~/.config/git"))), "ran", "{workspace}: ~/.config/git");
        for (to, path) in [(workspace, ".git/hooks/pre-commit"), (workspace, ".zshrc")] {
            assert_eq!(b.tried(&t, pull(&[path], Some(to))), "refused", "{to}/{path}");
        }
        // With no `to`: held where it works, the workspace, to the same.
        assert_eq!(b.tried(&t, pull(&[".git/hooks/pre-commit"], None)), "refused", "{workspace}");
        assert_eq!(b.tried(&t, pull(&[".zshrc"], None)), "refused", "{workspace}");
    }
}

/// Spec 2: a folder the thread was given is never widened to the sandbox's
/// workspace.
#[test]
fn a_folder_the_thread_was_given_is_never_widened_to_the_sandbox_workspace() {
    let mut b = bench();
    let t = b.thread(Some("/workspace/sub"));
    b.runs_in(&t, Some("/workspace"));
    assert_eq!(b.tried(&t, pull(&["dist"], Some("/workspace/sub/out"))), "ran");
    assert_eq!(b.tried(&t, pull(&["dist"], Some("/workspace/other"))), "asked");
    assert_eq!(b.tried(&t, pull(&["dist"], Some("/workspace"))), "asked");
}

/// A thread moved to a cloud sandbox works in its workspace there, never in
/// the folder a machine gave it: another thread's own folder left on its row
/// refuses no pull that names none, and no job that sends the workspace. Nor
/// for a thread that only reads, which on a machine would share that folder
/// and be refused the pull.
#[test]
fn anothers_folder_left_on_a_thread_in_a_cloud_sandbox_refuses_no_pull_nor_upload() {
    let mut b = bench();
    let other = b.thread(None);
    let reads = b.w.role("Reader", |role| role.reads_only = true);
    for role in [None, Some(reads)] {
        let only_reads = role.is_some();
        let t = b.thread_as(role, Some(&format!("~/.pill/node/threads/{other}/tree")));
        b.runs_in(&t, Some("/workspace"));
        assert_ne!(b.tried(&t, pull(&["dist"], None)), "refused", "only reads: {only_reads}");
        assert_ne!(b.tried(&t, JobSandbox::default()), "refused", "only reads: {only_reads}");
    }
}

/// A pull asked for in such a turn is told the sandbox's workspace among
/// the folders it could land in.
#[test]
fn a_pull_asked_in_a_sandbox_turn_is_told_its_workspace() {
    let mut b = bench();
    let t = b.thread(None);
    b.runs_in(&t, Some("/workspace"));
    let applied = b.w.ok(World::agent(&t), in_sandbox(&t, pull(&["dist"], Some("/srv/other"))));
    let said = events_of(&applied.events, EventKind::SettingAsked);
    let own = format!("~/.pill/node/threads/{t}");
    assert_eq!(
        said[0].detail["why"],
        format!("pull destination `/srv/other` is outside this thread's unasked write roots (`{own}`, sandbox workspace `/workspace`; this thread has no registered working folder \u{2014} pass `pull.to: \"{own}\"` to land in this thread's own folder unasked)")
    );
}

/// Spec 3: once the turn ends, or for a turn on a real node, the workspace
/// is gone and trusted no more.
#[test]
fn the_sandbox_workspace_is_gone_once_the_turn_ends_and_never_on_a_node() {
    let mut b = bench();
    let t = b.thread(None);
    b.runs_in(&t, Some("/workspace"));
    assert_eq!(b.tried(&t, pull(&["dist"], Some("/workspace/out"))), "ran");
    b.ends(&t);
    let row = b.row(&t);
    assert_eq!((row.turn_in_sandbox, row.turn_sandbox_provider.clone(), row.turn_sandbox_workspace.clone()), (false, None, None), "{row:?}");
    assert_eq!(b.tried(&t, pull(&["dist"], Some("/workspace/out"))), "asked", "after the turn");

    // A turn the hub places on a node: nothing of a sandbox is kept.
    let mac = mac();
    let applied = b.w.hub(Command::HubTurnWanted(TurnWanted { thread: t.clone(), person_waiting: true, move_up_only_if_queued: false })).unwrap();
    assert_eq!(applied.output, Output::Started);
    let provider = b.runs.clone();
    b.started(&t, Some(mac), Some(provider), Some("/workspace"));
    let row = b.row(&t);
    assert_eq!((row.turn_in_sandbox, row.turn_sandbox_workspace.clone()), (false, None), "{row:?}");
    assert_eq!(b.tried(&t, pull(&["dist"], Some("/workspace/out"))), "asked", "on a node");
}

/// Spec 4: a workspace that is no folder a task may name, or one said for a
/// turn in no sandbox, is never kept.
#[test]
fn an_unsafe_or_unplaced_sandbox_workspace_is_never_kept() {
    for unsafe_workspace in ["/home/user", "/etc", "/", "/Volumes/External", "~/.config", "~", "/srv", "relative/workspace", "/workspace/../etc", "/tmp", "/usr/local/bin", "/etc/cron.d"] {
        let mut b = bench();
        let t = b.thread(None);
        b.runs_in(&t, Some(unsafe_workspace));
        let row = b.row(&t);
        assert!(row.turn_in_sandbox, "{row:?}");
        assert_eq!(row.turn_sandbox_workspace, None, "{unsafe_workspace}");
    }
    // Said with no provider (one the thread may not run in, or none): not
    // kept either.
    let mut b = bench();
    let t = b.thread(None);
    let applied = b.w.hub(Command::HubTurnWanted(TurnWanted { thread: t.clone(), person_waiting: true, move_up_only_if_queued: false })).unwrap();
    assert_eq!(applied.output, Output::Started);
    b.started(&t, None, None, Some("/workspace"));
    assert_eq!(b.row(&t).turn_sandbox_workspace, None);
    // A thread whose target runs in no sandbox: no turn in one, nothing kept.
    let mut b = bench();
    let mut create = new_thread(None, "Here");
    create.model = Some(CAREFUL.into());
    let here: ThreadId = made(&b.w.ok(b.w.member(), Command::ThreadCreate(create)));
    let mac = mac();
    let applied = b.w.hub(Command::HubTurnWanted(TurnWanted { thread: here.clone(), person_waiting: true, move_up_only_if_queued: false })).unwrap();
    assert_eq!(applied.output, Output::Started);
    let provider = b.runs.clone();
    b.started(&here, Some(mac), Some(provider), Some("/workspace"));
    let row = b.row(&here);
    assert!(!row.turn_in_sandbox);
    assert_eq!(row.turn_sandbox_workspace, None);
}

/// Spec 6: a project's Hive decides a pull into the sandbox workspace of a
/// careful worker's turn; one anywhere else is the member's.
#[test]
fn hive_decides_a_pull_into_a_workers_sandbox_workspace_and_no_other() {
    let mut b = bench();
    let p = b.w.project("Web");
    let _hive = b.w.hive(&p);
    let careful = b.w.role("Careful", |r| {
        r.scope = Scope::Project { project: p.clone() };
        r.asks_first = Some(AsksFirst::Commands);
        r.model = Some(CAREFUL.into());
    });
    let worker = b.w.thread_in(&p, &careful, "Careful");
    b.target(&worker);
    b.runs_in(&worker, Some("/home/user/workspace"));
    assert_eq!(b.row(&worker).turn_sandbox_workspace.as_deref(), Some("/home/user/workspace"));
    let whose = |b: &mut Bench, to: &str| {
        let applied = b.w.ok(World::agent(&worker), in_sandbox(&worker, pull(&["dist"], Some(to))));
        match &applied.output {
            Output::Raised { ask } => ask.for_hive.is_some(),
            other => panic!("no ask was raised: {other:?}"),
        }
    };
    assert!(whose(&mut b, "/home/user/workspace/out"), "inside: Hive's to decide");
    assert!(!whose(&mut b, "/srv/other"), "outside: the member's");
}

// ------------------------------------------------- Hive's yes after the turn

/// A project with its Hive and a careful worker (its approvals ask before
/// commands, so its sandbox jobs are asked of Hive) that runs in a sandbox.
fn hive_and_worker(b: &mut Bench) -> ThreadId {
    let p = b.w.project("Web");
    let _hive = b.w.hive(&p);
    let careful = b.w.role("Careful", |r| {
        r.scope = Scope::Project { project: p.clone() };
        r.asks_first = Some(AsksFirst::Commands);
        r.model = Some(CAREFUL.into());
    });
    let worker = b.w.thread_in(&p, &careful, "Careful");
    b.target(&worker);
    worker
}

fn raised(applied: &Applied) -> Ask {
    match &applied.output {
        Output::Raised { ask } => (**ask).clone(),
        other => panic!("no ask was raised: {other:?}"),
    }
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

fn yes(ask: &Ask) -> Command {
    Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.id.clone(), part: ask.parts[0].id.clone(), value: AnswerValue::Yes, through: "the app".into(), note: String::new(), expect_rev: None })
}

/// The hub's start of Hive's yes, as `hub_finishes` sends it.
fn hub_starts(w: &mut World, ask: &Ask, job: JobStart) -> Result<Applied, Rejected> {
    let envelope = Envelope::new(format!("setting-approved:{}:{}", ask.id, ask.parts[0].id), Actor::Hub, Command::JobStart(job));
    w.store.apply(&envelope, w.now)
}

/// The worker asks Hive for a pull into its sandbox's workspace while its
/// turn runs; the ask keeps that sandbox. Its turn ends before Hive
/// answers.
fn asked_then_ended(b: &mut Bench, worker: &ThreadId) -> Ask {
    b.runs_in(worker, Some("/home/user/workspace"));
    let ask = raised(&b.w.ok(World::agent(worker), in_sandbox(worker, pull(&["dist"], Some("/home/user/workspace/out")))));
    assert!(ask.for_hive.is_some(), "Hive's to decide: {ask:?}");
    assert_eq!(ask.for_hive_sandbox, Some(HiveSandbox { provider: b.runs.clone(), workspace: "/home/user/workspace".into() }));
    b.ends(worker);
    assert_eq!(b.row(worker).turn_sandbox_workspace, None, "gone with the turn");
    ask
}

/// P2-1: Hive's yes to a pull into a worker's sandbox workspace holds once
/// the worker's turn has ended, and the hub starts the job on it.
#[test]
fn hives_yes_to_a_pull_into_a_workers_sandbox_workspace_holds_after_its_turn_ends() {
    let mut b = bench();
    let worker = hive_and_worker(&mut b);
    let ask = asked_then_ended(&mut b, &worker);
    let hive = ask.for_hive.clone().unwrap();
    b.w.ok(World::agent(&hive), yes(&ask));
    let job = kept_job(&b.w, &ask.id);
    let started = hub_starts(&mut b.w, &ask, job).expect("started on Hive's yes");
    assert!(matches!(&started.output, Output::Created { row } if row.kind == RowKind::Job), "{:?}", started.output);
}

/// P2-1: the sandbox an ask kept holds only while the worker still runs in
/// a sandbox of that provider at no node, place or folder: retargeted to
/// another sandbox provider, or its provider removed, Hive's yes is refused.
#[test]
fn hives_yes_on_a_kept_sandbox_fails_closed_once_the_worker_leaves_it() {
    // Retargeted to another sandbox provider (a thread that ran in a cloud
    // sandbox stays in a sandbox, so moving off its provider means pointing
    // it at a different provider).
    let mut b = bench();
    let worker = hive_and_worker(&mut b);
    let ask = asked_then_ended(&mut b, &worker);
    let hive = ask.for_hive.clone().unwrap();
    b.w.ok(
        b.w.member(),
        Command::SandboxProviderAdd(SandboxProviderAdd {
            kind: SandboxKind::Custom,
            plugin: "/opt/pill-sandbox-other".into(),
            name: Some("Other".into()),
            credential: None,
            fields: Some(SandboxFields::default()),
            capabilities: Some(SandboxCapabilities { endpoint: true, resume: true, isolated: true, closed_inbound: None, endpoint_revoke: false, ..Default::default() }),
            key: None,
            setup_url: None,
            tier: None,
            use_for_heavy_jobs: false,
        }),
    );
    let other = b.w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers.into_iter().find(|p| p.name == "Other").unwrap().id;
    b.w.ok(b.w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: worker.clone(), target: Some(ExecTarget::Sandbox { provider: other }), continue_with: None }));
    let refused = b.w.store.apply(&Envelope::new("yes-retargeted".to_owned(), World::agent(&hive), yes(&ask)), b.w.now);
    assert!(matches!(refused, Err(Rejected::NotAllowed { .. })), "{refused:?}");
    let job = kept_job(&b.w, &ask.id);
    assert!(matches!(hub_starts(&mut b.w, &ask, job), Err(Rejected::NotAllowed { .. })));

    // Its provider removed.
    let mut b = bench();
    let worker = hive_and_worker(&mut b);
    let ask = asked_then_ended(&mut b, &worker);
    let hive = ask.for_hive.clone().unwrap();
    b.w.ok(b.w.member(), Command::SandboxProviderRemove(OnSandboxProvider { provider: b.runs.clone() }));
    let refused = b.w.store.apply(&Envelope::new("yes-removed".to_owned(), World::agent(&hive), yes(&ask)), b.w.now);
    assert!(matches!(refused, Err(Rejected::NotAllowed { .. })), "{refused:?}");
}

// ------------------------------------------------------- harness helpers

/// A helper the parent's harness starts in its running turn.
fn helper_of(b: &mut Bench, parent: &ThreadId) -> ThreadId {
    let wanted = Command::HubHelperWanted(HelperWanted { id: None, parent: parent.clone(), title: "Scout".into(), role: None, role_name: None, harness: None, model: Some(CAREFUL.into()), item: None, no_queue: false, wait_mode: None, caller_in_vm: None, caller_node: None });
    let helper: ThreadId = made(&b.w.hub(wanted).unwrap());
    let row = b.row(&helper);
    assert_eq!(row.helper_of_turn, b.row(parent).turn, "asked for in its parent's turn: {row:?}");
    helper
}

/// P2-2: a helper its parent's harness started runs in the parent's
/// sandbox: while the parent's turn runs, its pull into the parent's
/// workspace runs unasked, one elsewhere is asked; once that turn ends, it
/// is asked too.
#[test]
fn a_harness_helper_pulls_into_its_parents_sandbox_workspace_while_that_turn_runs() {
    let mut b = bench();
    let parent = b.thread(None);
    b.runs_in(&parent, Some("/srv/custom-sbx/workspace"));
    let helper = helper_of(&mut b, &parent);
    assert_eq!(b.tried(&helper, pull(&["dist"], Some("/srv/custom-sbx/workspace/out"))), "ran", "inside the parent's workspace");
    assert_eq!(b.tried(&helper, pull(&["dist"], Some("/srv/other"))), "asked", "outside it");
    assert_eq!(b.tried(&helper, pull(&[".git/hooks/pre-commit"], Some("/srv/custom-sbx/workspace"))), "refused");
    b.ends(&parent);
    assert_eq!(b.tried(&helper, pull(&["dist"], Some("/srv/custom-sbx/workspace/out"))), "asked", "the parent's turn is over");
}

/// P2-2: a helper of a parent given a folder is never widened to the
/// sandbox's workspace.
#[test]
fn a_harness_helper_of_a_parent_given_a_folder_is_never_widened() {
    let mut b = bench();
    let parent = b.thread(Some("/workspace/sub"));
    b.runs_in(&parent, Some("/workspace"));
    let helper = helper_of(&mut b, &parent);
    assert_eq!(b.tried(&helper, pull(&["dist"], Some("/workspace/other"))), "asked");
}

// ------------------------------------- N1: a helper's trust ends with its parent's turn

const WS: &str = "/srv/custom-sbx/workspace";

/// The hub stamps a helper it lets in with its parent's sandbox workspace,
/// as it begins.
fn stamped(b: &mut Bench, helper: &ThreadId, workspace: Option<&str>) {
    let provider = b.runs.clone();
    b.started(helper, None, Some(provider), workspace);
    let row = b.row(helper);
    assert!(row.turn_in_sandbox, "{row:?}");
}

/// N1: a helper the hub stamped with its parent's workspace pulls into it
/// unasked only while the parent's very turn runs: asked once that turn
/// ends, and still asked when the parent starts a new one.
#[test]
fn a_stamped_harness_helper_is_trusted_only_while_its_parents_turn_runs() {
    let mut b = bench();
    let parent = b.thread(None);
    b.runs_in(&parent, Some(WS));
    let helper = helper_of(&mut b, &parent);
    stamped(&mut b, &helper, Some(WS));
    assert_eq!(b.row(&helper).turn_sandbox_workspace.as_deref(), Some(WS));
    assert_eq!(b.tried(&helper, pull(&["dist"], Some(&format!("{WS}/out")))), "ran", "while the parent's turn runs");
    b.ends(&parent);
    assert_eq!(b.tried(&helper, pull(&["dist"], Some(&format!("{WS}/out")))), "asked", "the parent's turn is over");
    b.runs_in(&parent, Some(WS));
    assert_eq!(b.tried(&helper, pull(&["dist"], Some(&format!("{WS}/out")))), "asked", "a new turn of the parent's is not the one it helps");
}

/// N1: a helper stamped with a workspace is never trusted past its parent:
/// a parent given a folder widens nothing, and a stamp that is not the
/// parent's workspace, or is none, fails closed.
#[test]
fn a_stamped_harness_helper_fails_closed_against_its_parent() {
    // The parent was given a folder: it is told no workspace, and the
    // helper's stamp never widens it.
    let mut b = bench();
    let parent = b.thread(Some("/workspace/sub"));
    b.runs_in(&parent, Some("/workspace"));
    let helper = helper_of(&mut b, &parent);
    stamped(&mut b, &helper, Some("/workspace"));
    assert_eq!(b.tried(&helper, pull(&["dist"], Some("/workspace/other"))), "asked", "the parent's folder is not widened");

    // Stamped with another workspace than its parent's.
    let mut b = bench();
    let parent = b.thread(None);
    b.runs_in(&parent, Some(WS));
    let helper = helper_of(&mut b, &parent);
    stamped(&mut b, &helper, Some("/home/user/workspace"));
    assert_eq!(b.row(&helper).turn_sandbox_workspace.as_deref(), Some("/home/user/workspace"));
    assert_eq!(b.tried(&helper, pull(&["dist"], Some(&format!("{WS}/out")))), "asked", "the parent's, not its own");
    assert_eq!(b.tried(&helper, pull(&["dist"], Some("/home/user/workspace/out"))), "asked", "its own, not the parent's");

    // Stamped with none: never given its parent's instead.
    let mut b = bench();
    let parent = b.thread(None);
    b.runs_in(&parent, Some(WS));
    let helper = helper_of(&mut b, &parent);
    stamped(&mut b, &helper, None);
    assert_eq!(b.row(&helper).turn_sandbox_workspace, None);
    assert_eq!(b.tried(&helper, pull(&["dist"], Some(&format!("{WS}/out")))), "asked", "no workspace of its own");
}

/// N1: a helper started with `thread_create` (helping no turn of its
/// parent's) in a sandbox of its own keeps its own turn's workspace,
/// whether its parent still runs or was given a folder.
#[test]
fn an_async_helper_in_its_own_sandbox_keeps_its_own_workspace() {
    for parent_folder in [None, Some("/workspace/sub")] {
        let mut b = bench();
        let parent = b.thread(parent_folder);
        b.runs_in(&parent, Some("/workspace"));
        let mut create = new_thread(None, "A side errand");
        create.parent = Some(ThreadParent { thread: parent.clone(), parent_as: ParentAs::Helper });
        create.model = Some(CAREFUL.into());
        let errand: ThreadId = made(&b.w.ok(World::agent(&parent), Command::ThreadCreate(create)));
        b.target(&errand);
        let row = b.row(&errand);
        assert_eq!((row.helper_of_turn.clone(), row.folder.clone()), (None, None), "{row:?}");
        b.runs_in(&errand, Some(WS));
        assert_eq!(b.row(&errand).turn_sandbox_workspace.as_deref(), Some(WS));
        assert_eq!(b.tried(&errand, pull(&["dist"], Some(&format!("{WS}/out")))), "ran", "{parent_folder:?}: while the parent runs");
        b.ends(&parent);
        assert_eq!(b.tried(&errand, pull(&["dist"], Some(&format!("{WS}/out")))), "ran", "{parent_folder:?}: after the parent's turn");
        assert_eq!(b.tried(&errand, pull(&["dist"], Some("/srv/other"))), "asked", "{parent_folder:?}: elsewhere");
    }
}

/// N1: stamped helpers of helpers (`P -> H1 -> H2`) pull unasked only while
/// every turn up the chain runs: asked once `P`'s, or `H1`'s, ends.
#[test]
fn nested_stamped_helpers_are_trusted_only_while_every_turn_up_the_chain_runs() {
    for ending in ["P", "H1"] {
        let mut b = bench();
        let p = b.thread(None);
        b.runs_in(&p, Some(WS));
        let h1 = helper_of(&mut b, &p);
        stamped(&mut b, &h1, Some(WS));
        let h2 = helper_of(&mut b, &h1);
        stamped(&mut b, &h2, Some(WS));
        assert_eq!(b.tried(&h2, pull(&["dist"], Some(&format!("{WS}/out")))), "ran", "{ending}: while P and H1 run");
        assert_eq!(b.tried(&h1, pull(&["dist"], Some(&format!("{WS}/out")))), "ran", "{ending}: H1 too");
        b.ends(if ending == "P" { &p } else { &h1 });
        assert_eq!(b.tried(&h2, pull(&["dist"], Some(&format!("{WS}/out")))), "asked", "{ending} ended");
    }
}
