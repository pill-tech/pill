//! A sandbox job of a thread in a cloud sandbox never uploads a folder that
//! sandbox loses as it sleeps (`itm_01MAJACJJWZQTPZP2RM2NJ78E8`): `/tmp`,
//! `/run` and the like are gone by the time a job that waited for its upload
//! slot has them read, so the job is refused as it is started, before anyone
//! is asked, saying where to put them. A thread on a machine, a job that
//! uploads nothing, and where a pull lands are as they were.
//!
//! Run with `cargo test -p pill-record --test sandboxes sandbox_ephemeral_upload_folder::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::sandbox_jobs::JobPull;
use pill_proto::*;

const MODEL: &str = "careful";
const WS: &str = "/home/user/workspace";
const FALLBACK: &str = "move it under the sandbox's persistent workspace (for example `/workspace` or `~/workspace`) and retry";

struct Bench {
    w: World,
    /// Runs threads.
    runs: SandboxProviderId,
    mac: NodeId,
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
    let mac = made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: "MacBook Pro".into(), public_key: format!("sha256:{}", "01".repeat(32)) })));
    w.harness("a harness");
    let names = ModelNames { harnesses: vec![HarnessName { harness: "a harness".into(), name: MODEL.into() }], providers: Vec::new() };
    w.ok(w.member(), Command::ModelAdd(ModelAdd { name: MODEL.into(), names, efforts: Vec::new(), accounts: Vec::new() }));
    w.hub(Command::HubModelState(ModelStateSet { model: MODEL.into(), state: ModelState::Up })).unwrap();
    Bench { w, runs, mac }
}

/// A job that uploads `folder`.
fn sending(folder: &str) -> JobSandbox {
    JobSandbox { folder: Some(folder.into()), ..JobSandbox::default() }
}

/// How a job start came out.
#[derive(Debug, PartialEq)]
enum Came {
    Ran,
    Asked,
    Refused(String),
}

impl Bench {
    fn thread(&mut self, folder: Option<&str>, target: Option<ExecTarget>) -> ThreadId {
        let mut create = new_thread(None, "Build");
        create.model = Some(MODEL.into());
        create.folder = folder.map(str::to_owned);
        let thread: ThreadId = made(&self.w.ok(self.w.member(), Command::ThreadCreate(create)));
        if target.is_some() {
            self.target(&thread, target);
        }
        thread
    }

    fn target(&mut self, thread: &ThreadId, target: Option<ExecTarget>) {
        self.w.ok(self.w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: thread.clone(), target, continue_with: None }));
    }

    fn lab(&self) -> Option<ExecTarget> {
        Some(ExecTarget::Sandbox { provider: self.runs.clone() })
    }

    fn on_mac(&self) -> Option<ExecTarget> {
        Some(ExecTarget::Node { node: self.mac.clone() })
    }

    fn row(&self, thread: &ThreadId) -> Thread {
        self.w.store.find::<Thread>(thread.as_str()).unwrap().unwrap()
    }

    /// Its turn is let in, and the hub says where it runs: on `node`, else
    /// in its sandbox, working in `workspace`.
    fn runs(&mut self, thread: &ThreadId, node: Option<NodeId>, workspace: Option<&str>) {
        let applied = self.w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: true, move_up_only_if_queued: false })).unwrap();
        assert_eq!(applied.output, Output::Started, "starts");
        self.started(thread, node, workspace);
    }

    fn started(&mut self, thread: &ThreadId, node: Option<NodeId>, workspace: Option<&str>) {
        let turn = self.row(thread).turn.expect("a turn, running");
        let sandbox_provider = node.is_none().then(|| self.runs.clone());
        let start = TurnStart { thread: thread.clone(), turn, node, harness: None, model: None, after: None, place: None, message: None, sandbox_provider, sandbox_workspace: workspace.map(str::to_owned), in_vm: false, node_begun: false };
        self.w.hub(Command::HubTurnStarted(start)).unwrap();
    }

    fn ends(&mut self, thread: &ThreadId) {
        self.w.hub(Command::HubTurnEnded(OnThread { thread: thread.clone() })).unwrap();
    }

    /// A helper the parent's harness starts in its running turn.
    fn starts_helper(&mut self, parent: &ThreadId) -> ThreadId {
        let wanted = Command::HubHelperWanted(HelperWanted { id: None, parent: parent.clone(), title: "Scout".into(), role: None, role_name: None, harness: None, model: Some(MODEL.into()), item: None, no_queue: false, wait_mode: None, caller_in_vm: None, caller_node: None });
        let helper: ThreadId = made(&self.w.hub(wanted).unwrap());
        let row = self.row(&helper);
        assert!(row.helper_of_turn.is_some() && row.helper_of_turn == self.row(parent).turn, "asked for in its parent's turn: {row:?}");
        helper
    }

    /// A helper of a parent in the sandbox: it runs where its parent does,
    /// by a target of its own.
    fn helper_of(&mut self, parent: &ThreadId) -> ThreadId {
        let helper = self.starts_helper(parent);
        assert_eq!(self.row(&helper).target, self.lab(), "where its parent runs");
        helper
    }

    /// The helper's own target is cleared: only its parent says where it
    /// runs now.
    fn only_its_parent_says(&mut self, helper: &ThreadId) {
        self.target(helper, None);
        let row = self.row(helper);
        assert_eq!((row.target, row.node, row.sandbox_provider, row.turn_in_sandbox), (None, None, None, false));
    }

    fn tried_as(&mut self, actor: Actor, thread: &ThreadId, sandbox: JobSandbox) -> Came {
        let before = (self.w.store.all::<Job>().unwrap().len(), self.w.store.all::<Ask>().unwrap().len());
        let start = JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: thread.clone(), command: "cargo test --locked".into(), place: None, sandbox: Some(sandbox), notify_on_end: None, node: None, folder: None, if_allowed: false };
        match self.w.send(actor, Command::JobStart(start)) {
            Ok(applied) => match &applied.output {
                Output::Created { row } if row.kind == RowKind::Job => Came::Ran,
                Output::Raised { .. } => Came::Asked,
                other => panic!("neither ran nor asked: {other:?}"),
            },
            Err(Rejected::Invalid { reason }) => {
                let after = (self.w.store.all::<Job>().unwrap().len(), self.w.store.all::<Ask>().unwrap().len());
                assert_eq!(after, before, "a refused job leaves no job and no ask");
                Came::Refused(reason)
            }
            Err(other) => panic!("{other:?}"),
        }
    }

    /// How `by`'s own job start came out.
    fn tried(&mut self, by: &ThreadId, sandbox: JobSandbox) -> Came {
        self.tried_as(World::agent(by), by, sandbox)
    }

    /// `by`'s job is refused as temporary, naming `folder` and `hint`.
    fn refused(&mut self, by: &ThreadId, sandbox: JobSandbox, folder: &str, hint: &str) {
        match self.tried(by, sandbox) {
            Came::Refused(why) => assert!(why.contains(&format!("(`{folder}`) is in temporary storage")) && why.contains(hint), "{folder}: {why}"),
            other => panic!("{folder}: {other:?}"),
        }
    }
}

/// Every folder a cloud sandbox loses is refused, named in one form, with
/// the workspace the hub recorded for the turn to move it under.
#[test]
fn a_cloud_sandbox_thread_never_uploads_a_folder_its_sandbox_loses() {
    let mut b = bench();
    let lab = b.lab();
    let t = b.thread(None, lab);
    b.runs(&t, None, Some(WS));
    assert_eq!(b.row(&t).turn_sandbox_workspace.as_deref(), Some(WS));
    let hint = format!("move it under `{WS}` and retry");
    for (folder, named) in [("/tmp/rvp", "/tmp/rvp"), ("/tmp//rvp/", "/tmp/rvp"), ("/var/tmp/x", "/var/tmp/x"), ("/dev/shm/x", "/dev/shm/x"), ("/run/x", "/run/x"), ("/var/run/x", "/var/run/x"), ("/var/cache/x", "/var/cache/x")] {
        b.refused(&t, sending(folder), named, &hint);
    }
    // The member's own word for it is no better: the files are gone alike.
    let member = b.w.member();
    assert!(matches!(b.tried_as(member, &t, sending("/tmp/rvp")), Came::Refused(_)));
    // Folders it keeps, its workspace itself and one only named like it.
    for folder in [&format!("{WS}/rvp"), "/workspace/tmp", "/tmp2/rvp"] {
        assert_eq!(b.tried(&t, sending(folder)), Came::Ran, "{folder}");
    }
    assert_eq!(b.tried(&t, JobSandbox::default()), Came::Ran, "its workspace");
}

/// However a thread is known to be in a cloud sandbox, before its first
/// turn and between turns too; with no workspace recorded, where to put the
/// folder is said in general.
#[test]
fn a_thread_bound_for_a_cloud_sandbox_is_held_the_same_between_turns() {
    let mut b = bench();
    let (lab, on_mac, mac) = (b.lab(), b.on_mac(), b.mac.clone());
    for target in [Some(ExecTarget::SandboxAuto), lab.clone()] {
        let t = b.thread(None, target);
        b.refused(&t, sending("/tmp/rvp"), "/tmp/rvp", FALLBACK);
    }
    // One that lives in its sandbox (`sandbox_provider`), its target moved
    // to a machine: its folders are the sandbox's until a turn runs there.
    let t = b.thread(None, lab);
    b.runs(&t, None, Some(WS));
    b.ends(&t);
    b.target(&t, on_mac);
    let row = b.row(&t);
    assert_eq!((row.sandbox_provider.as_ref(), row.turn_in_sandbox), (Some(&b.runs), false), "{row:?}");
    b.refused(&t, sending("/tmp/rvp"), "/tmp/rvp", FALLBACK);
    b.runs(&t, Some(mac), None);
    assert_eq!(b.row(&t).sandbox_provider, None);
    assert_eq!(b.tried(&t, sending("/tmp/rvp")), Came::Ran, "on the machine now");
}

/// What is packed when no folder is named is the sandbox's workspace, never
/// the folder the thread was given: that one neither has a job refused nor
/// is said to be where to put a folder, as it may be a machine's.
#[test]
fn the_folder_a_thread_was_given_is_neither_what_is_packed_nor_where_to_move_to() {
    let mut b = bench();
    let lab = b.lab();
    for given in ["/tmp/rvp", "/workspace/../tmp/rvp"] {
        let t = b.thread(Some(given), lab.clone());
        b.runs(&t, None, Some(WS));
        assert_eq!(b.row(&t).folder.as_deref(), Some(given));
        assert_eq!(b.tried(&t, JobSandbox::default()), Came::Ran, "{given}: its workspace is packed");
        b.refused(&t, sending("/tmp/rvp"), "/tmp/rvp", FALLBACK);
    }

    const MAC_REPO: &str = "/Volumes/ExternalSSD/pill";
    let t = b.thread(Some(MAC_REPO), lab.clone());
    b.runs(&t, None, Some(WS));
    match b.tried(&t, sending("/tmp/rvp")) {
        Came::Refused(why) => assert!(why.contains(FALLBACK) && !why.contains(MAC_REPO), "{why}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(b.tried(&t, JobSandbox::default()), Came::Ran);

    // A workspace the sandbox loses too is what is packed, and is never
    // where to move to.
    let t = b.thread(None, lab);
    b.runs(&t, None, Some("/tmp/sbx/workspace"));
    assert_eq!(b.row(&t).turn_sandbox_workspace.as_deref(), Some("/tmp/sbx/workspace"));
    b.refused(&t, JobSandbox::default(), "/tmp/sbx/workspace", FALLBACK);
    b.refused(&t, sending("/tmp/rvp"), "/tmp/rvp", FALLBACK);
}

/// A job that uploads nothing loses nothing; where a pull lands is asked as
/// it was.
#[test]
fn a_job_that_uploads_nothing_and_a_pull_into_temp_are_as_they_were() {
    let mut b = bench();
    let lab = b.lab();
    let t = b.thread(Some("/tmp"), lab.clone());
    b.runs(&t, None, None);
    assert_eq!(b.tried(&t, JobSandbox { upload: false, ..JobSandbox::default() }), Came::Ran);
    let t = b.thread(None, lab);
    b.runs(&t, None, Some(WS));
    let pull = JobSandbox { pull: Some(JobPull { paths: vec!["dist".into()], to: Some("/tmp/out".into()) }), ..JobSandbox::default() };
    assert_eq!(b.tried(&t, pull), Came::Asked);
}

/// A job that would be asked of the member is refused before he is asked.
#[test]
fn a_kept_sandbox_job_is_refused_before_the_member_is_asked() {
    let mut b = bench();
    let lab = b.lab();
    let t = b.thread(None, lab);
    b.runs(&t, None, Some(WS));
    let kept = |folder: &str| JobSandbox { keep: true, ..sending(folder) };
    assert_eq!(b.tried(&t, kept(&format!("{WS}/rvp"))), Came::Asked, "the premise: a kept one is asked");
    b.refused(&t, kept("/tmp/rvp"), "/tmp/rvp", WS);
}

/// A helper a harness started runs in its parent's sandbox while that turn
/// runs, however deep, and is told its parent's workspace; past that turn,
/// or on a machine of its own, nothing says it is in one.
#[test]
fn a_harness_helper_is_held_as_the_parent_whose_turn_it_helps() {
    let mut b = bench();
    let (lab, on_mac, mac) = (b.lab(), b.on_mac(), b.mac.clone());
    let parent = b.thread(None, lab);
    b.runs(&parent, None, Some(WS));
    // Both started first: a thread with no target starts at a place alone.
    let helper = b.helper_of(&parent);
    let deeper = b.helper_of(&helper);
    b.only_its_parent_says(&helper);
    b.only_its_parent_says(&deeper);
    let hint = format!("move it under `{WS}` and retry");
    for by in [&helper, &deeper] {
        b.refused(by, sending("/tmp/rvp"), "/tmp/rvp", &hint);
        assert_eq!(b.tried(by, sending(&format!("{WS}/rvp"))), Came::Ran);
    }
    let elsewhere = b.helper_of(&parent);
    b.target(&elsewhere, on_mac);
    b.started(&elsewhere, Some(mac.clone()), None);
    assert_eq!(b.row(&elsewhere).node, Some(mac));
    assert_eq!(b.tried(&elsewhere, sending("/tmp/rvp")), Came::Ran, "on a machine of its own");
    b.ends(&parent);
    assert_eq!(b.tried(&helper, sending("/tmp/rvp")), Came::Ran, "the parent's turn is over");
}

/// A thread on a machine sends its temporary folders as it did: they are
/// there however long the job waits.
#[test]
fn a_thread_on_a_machine_still_uploads_its_temporary_folders() {
    let mut b = bench();
    let (on_mac, mac) = (b.on_mac(), b.mac.clone());
    let t = b.thread(Some("/tmp/rvp"), on_mac);
    assert_eq!(b.tried(&t, sending("/tmp/rvp")), Came::Ran, "before its first turn");
    b.runs(&t, Some(mac), None);
    for sandbox in [sending("/tmp/rvp"), sending("/var/tmp/x"), JobSandbox::default()] {
        assert_eq!(b.tried(&t, sandbox.clone()), Came::Ran, "{sandbox:?}");
    }
    let nowhere = b.thread(None, None);
    assert_eq!(b.tried(&nowhere, sending("/tmp/rvp")), Came::Ran, "no sandbox in sight");
}

/// A thread on a machine whose target is moved to a sandbox is on that
/// machine until a turn runs in the sandbox: its folders, and those of its
/// helpers there, started before the move or after, are packed there.
#[test]
fn a_thread_moved_to_a_sandbox_uploads_from_its_machine_until_a_turn_runs_there() {
    let mut b = bench();
    let (lab, on_mac, mac) = (b.lab(), b.on_mac(), b.mac.clone());
    let t = b.thread(None, on_mac);
    b.runs(&t, Some(mac.clone()), None);
    let before = b.starts_helper(&t);
    b.target(&t, lab.clone());
    let after = b.starts_helper(&t);
    assert_eq!((b.row(&t).node, b.row(&t).target), (Some(mac), lab), "moved, and still on its machine");
    for (by, who) in [(&t, "the thread"), (&before, "its helper"), (&after, "a helper started since")] {
        assert_eq!(b.tried(by, sending("/tmp/rvp")), Came::Ran, "{who}: {:?}", b.row(by));
    }
    b.ends(&t);
    assert_eq!(b.tried(&t, sending("/tmp/rvp")), Came::Ran, "between turns");
    b.runs(&t, None, Some(WS));
    assert_eq!(b.row(&t).node, None);
    b.refused(&t, sending("/tmp/rvp"), "/tmp/rvp", WS);
}
