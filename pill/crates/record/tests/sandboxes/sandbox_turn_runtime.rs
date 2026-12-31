//! Where a thread in a cloud sandbox of its own runs, for what may reach it
//! (`itm_01M9ZV1EBDWD7MAG3KZ6GH5F7A`): a `sandbox:auto` or chained target,
//! or one inherited from its project or the workspace, names no one
//! provider, so the record keeps the provider the hub placed the running
//! turn at (`hub.turn_started`'s `sandbox_provider`) as
//! `Thread::turn_sandbox_provider`, and `runtime_of` reads it. Kept only
//! for a turn in a sandbox, only for a provider the thread's target (or a
//! contact's pin) allows, and gone with the turn: everything else fails
//! closed to no runtime.
//!
//! Run with `cargo test -p pill-record --test sandboxes sandbox_turn_runtime::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::{resolve_integration_access_for_thread, runtime_of, CONTACT_NOT_ISOLATED};

const CAREFUL: &str = "careful";
const SENDBLUE: &str = "dev.pill.sendblue";

struct Lab {
    w: World,
    /// Runs threads, isolated too.
    lab: SandboxProviderId,
    /// Runs threads, isolated too.
    cloud: SandboxProviderId,
    /// For heavy jobs alone: runs no thread.
    jobs: SandboxProviderId,
}

fn add_provider(w: &mut World, plugin: &str, name: &str, capabilities: Option<SandboxCapabilities>) -> SandboxProviderId {
    w.ok(
        w.member(),
        Command::SandboxProviderAdd(SandboxProviderAdd {
            kind: SandboxKind::Custom,
            plugin: plugin.into(),
            name: Some(name.into()),
            credential: None,
            fields: Some(SandboxFields::default()),
            capabilities,
            key: None,
            setup_url: None,
            tier: None,
            use_for_heavy_jobs: false,
        }),
    );
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers.into_iter().find(|p| p.name == name).unwrap().id
}

/// A workspace with three providers (two that run threads, one for jobs
/// alone), its own target `workspace`, and a model that is up.
fn lab(workspace: impl FnOnce(&SandboxProviderId, &SandboxProviderId) -> Option<ExecTarget>) -> Lab {
    let mut w = World::new();
    let isolated = Some(SandboxCapabilities { endpoint: true, resume: true, isolated: true, closed_inbound: None, endpoint_revoke: false, ..Default::default() });
    let lab = add_provider(&mut w, "/opt/pill-sandbox-lab", "Lab", isolated.clone());
    let cloud = add_provider(&mut w, "/opt/pill-sandbox-cloud", "Cloud", isolated);
    let jobs = add_provider(&mut w, "/opt/pill-sandbox-jobs", "Jobs only", None);
    if let Some(target) = workspace(&lab, &cloud) {
        w.ok(w.member(), Command::WorkspaceSetTarget(SetTarget { target: Some(target) }));
    }
    w.harness("a harness");
    let names = ModelNames { harnesses: vec![HarnessName { harness: "a harness".into(), name: CAREFUL.into() }], providers: Vec::new() };
    w.ok(w.member(), Command::ModelAdd(ModelAdd { name: CAREFUL.into(), names, efforts: Vec::new(), accounts: Vec::new() }));
    w.hub(Command::HubModelState(ModelStateSet { model: CAREFUL.into(), state: ModelState::Up })).unwrap();
    Lab { w, lab, cloud, jobs }
}

impl Lab {
    fn thread(&mut self, project: Option<&ProjectId>, title: &str, target: Option<ExecTarget>) -> ThreadId {
        let mut create = new_thread(project, title);
        create.model = Some(CAREFUL.into());
        let thread: ThreadId = made(&self.w.ok(self.w.member(), Command::ThreadCreate(create)));
        if target.is_some() {
            self.w.ok(self.w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: thread.clone(), target, continue_with: None }));
        }
        thread
    }

    fn row(&self, thread: &ThreadId) -> Thread {
        self.w.store.find::<Thread>(thread.as_str()).unwrap().unwrap()
    }

    fn runtime(&self, thread: &ThreadId) -> Option<EffectiveRuntime> {
        runtime_of(&self.w.store, &self.row(thread)).unwrap()
    }

    /// The thread's turn is let in, running at no place (no node, no place).
    fn starts(&mut self, thread: &ThreadId) {
        let applied = self.w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: true, move_up_only_if_queued: false })).unwrap();
        assert_eq!(applied.output, Output::Started, "starts");
        let row = self.row(thread);
        assert_eq!((row.state, row.place, row.node), (ThreadState::Running, None, None), "runs at no place");
    }

    /// The hub says where the running turn is: on `node`, at `place`, or
    /// (neither) in a sandbox of `provider`.
    fn started(&mut self, thread: &ThreadId, node: Option<NodeId>, place: Option<PlaceId>, provider: Option<&SandboxProviderId>) {
        self.try_started(thread, node, place, provider).unwrap();
    }

    fn try_started(&mut self, thread: &ThreadId, node: Option<NodeId>, place: Option<PlaceId>, provider: Option<&SandboxProviderId>) -> Result<Applied, Rejected> {
        let turn = self.row(thread).turn.expect("a turn, running");
        let start = TurnStart { thread: thread.clone(), turn, node, harness: None, model: None, after: None, place, message: None, sandbox_provider: provider.cloned(), sandbox_workspace: None, in_vm: false, node_begun: false };
        self.w.hub(Command::HubTurnStarted(start))
    }

    fn ends(&mut self, thread: &ThreadId) {
        self.w.hub(Command::HubTurnEnded(OnThread { thread: thread.clone() })).unwrap();
    }
}

fn sandbox(provider: &SandboxProviderId) -> Option<EffectiveRuntime> {
    Some(EffectiveRuntime::Sandbox { provider: provider.clone() })
}

/// A `sandbox:auto` thread runs where the hub placed its turn, for that
/// turn alone: nowhere before the hub says so, nowhere once it ends; the
/// next turn is where that one is placed.
#[test]
fn a_sandbox_auto_thread_runs_in_the_provider_its_turn_was_placed_at_for_that_turn_alone() {
    let mut lab = lab(|_, _| None);
    let (provider_lab, cloud) = (lab.lab.clone(), lab.cloud.clone());
    let t = lab.thread(None, "Auto", Some(ExecTarget::SandboxAuto));
    assert_eq!(lab.runtime(&t), None, "idle: no sandbox chosen yet");

    lab.starts(&t);
    assert_eq!(lab.runtime(&t), None, "let in, but the hub has not said where yet");
    lab.started(&t, None, None, Some(&cloud));
    let row = lab.row(&t);
    assert!(row.turn_in_sandbox, "{row:?}");
    assert_eq!(row.turn_sandbox_provider, Some(cloud.clone()));
    assert_eq!(lab.runtime(&t), sandbox(&cloud));

    // A target changed mid-turn changes nothing: the turn stays where it was placed.
    lab.w.ok(lab.w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: t.clone(), target: Some(ExecTarget::Sandbox { provider: provider_lab.clone() }), continue_with: None }));
    assert_eq!(lab.runtime(&t), sandbox(&cloud), "fixed for the turn");
    lab.w.ok(lab.w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: t.clone(), target: Some(ExecTarget::SandboxAuto), continue_with: None }));

    lab.ends(&t);
    let row = lab.row(&t);
    assert_eq!((row.turn_in_sandbox, row.turn_sandbox_provider.clone()), (false, None), "gone with the turn: {row:?}");
    assert_eq!(lab.runtime(&t), None);

    // The next turn, placed at the lab: there, and only once the hub says so.
    lab.starts(&t);
    assert_eq!(lab.row(&t).turn_sandbox_provider, None, "a new turn starts with none");
    lab.started(&t, None, None, Some(&provider_lab));
    assert_eq!(lab.runtime(&t), sandbox(&provider_lab));
}

/// A chained target: only a provider in its chain is kept. One outside it
/// (another that runs threads, one for jobs alone, one no one knows) fails
/// closed: the turn is in a sandbox, but where is not known.
#[test]
fn a_chained_thread_keeps_only_a_provider_its_chain_names() {
    let mut lab = lab(|_, _| None);
    let (provider_lab, cloud, jobs) = (lab.lab.clone(), lab.cloud.clone(), lab.jobs.clone());
    let spare = add_provider(&mut lab.w, "/opt/pill-sandbox-spare", "Spare", Some(SandboxCapabilities { endpoint: true, resume: true, isolated: true, closed_inbound: None, endpoint_revoke: false, ..Default::default() }));
    let unknown: SandboxProviderId = "sbx_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap();
    let chain = ExecTarget::SandboxChain { providers: vec![cloud.clone(), provider_lab.clone()] };
    for (spoofed, what) in [(&spare, "one that runs threads, outside the chain"), (&jobs, "one for jobs alone"), (&unknown, "one no one knows")] {
        let t = lab.thread(None, what, Some(chain.clone()));
        lab.starts(&t);
        lab.started(&t, None, None, Some(spoofed));
        let row = lab.row(&t);
        assert!(row.turn_in_sandbox, "{what}: still in a sandbox of its own");
        assert_eq!(row.turn_sandbox_provider, None, "{what}: never kept");
        assert_eq!(lab.runtime(&t), None, "{what}: fails closed");
    }
    let t = lab.thread(None, "In the chain", Some(chain));
    lab.starts(&t);
    lab.started(&t, None, None, Some(&cloud));
    assert_eq!(lab.runtime(&t), sandbox(&cloud));
}

/// A thread with no target of its own takes its project's, else the
/// workspace's: `sandbox:auto` inherited either way runs where its turn
/// was placed.
#[test]
fn an_inherited_sandbox_auto_target_runs_where_the_turn_was_placed() {
    // The workspace's.
    let mut lab = lab(|_, _| Some(ExecTarget::SandboxAuto));
    let cloud = lab.cloud.clone();
    let t = lab.thread(None, "Workspace's", None);
    assert_eq!(lab.row(&t).target, None, "the premise: no target of its own");
    lab.starts(&t);
    lab.started(&t, None, None, Some(&cloud));
    assert_eq!(lab.runtime(&t), sandbox(&cloud));

    // The project's, over a workspace with none.
    let mut lab = self::lab(|_, _| None);
    let provider_lab = lab.lab.clone();
    let atlas = lab.w.project("Atlas");
    lab.w.ok(lab.w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: atlas.clone(), target: Some(ExecTarget::SandboxAuto) }));
    let t = lab.thread(Some(&atlas), "Project's", None);
    lab.starts(&t);
    lab.started(&t, None, None, Some(&provider_lab));
    assert_eq!(lab.runtime(&t), sandbox(&provider_lab));
}

/// A turn the hub names a node or a place for is never in a sandbox, so
/// no provider is kept for it, whatever the hub said of one.
#[test]
fn a_turn_on_a_node_or_at_a_place_keeps_no_provider() {
    let mut lab = lab(|_, _| Some(ExecTarget::SandboxAuto));
    let cloud = lab.cloud.clone();
    let node: NodeId = made(&lab.w.ok(lab.w.member(), Command::NodePair(NodePair { id: None, name: "Studio".into(), public_key: format!("sha256:{}", "07".repeat(32)) })));
    let t = lab.thread(None, "On a node", None);
    lab.starts(&t);
    lab.started(&t, Some(node.clone()), None, Some(&cloud));
    let row = lab.row(&t);
    assert_eq!((row.turn_in_sandbox, row.turn_sandbox_provider.clone()), (false, None), "{row:?}");
    assert_eq!(lab.runtime(&t), Some(EffectiveRuntime::Node { node }), "where it is: the node");

    let place = lab.w.place("Rack", 4);
    let t = lab.thread(None, "At a place", None);
    lab.starts(&t);
    lab.started(&t, None, Some(place), Some(&cloud));
    let row = lab.row(&t);
    assert_eq!((row.turn_in_sandbox, row.turn_sandbox_provider.clone()), (false, None), "{row:?}");
    assert_eq!(lab.runtime(&t), None, "at a place, no sandbox's scope");
}

/// A provider removed from the workspace while a turn was placed there:
/// `runtime_of` fails closed (`known_runtime`), whatever the row still says.
#[test]
fn a_provider_the_workspace_no_longer_has_is_no_runtime() {
    let mut lab = lab(|_, _| Some(ExecTarget::SandboxAuto));
    let cloud = lab.cloud.clone();
    let t = lab.thread(None, "Auto", None);
    lab.starts(&t);
    lab.started(&t, None, None, Some(&cloud));
    let mut row = lab.row(&t);
    assert_eq!(runtime_of(&lab.w.store, &row).unwrap(), sandbox(&cloud));
    row.turn_sandbox_provider = Some("sbx_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap());
    assert_eq!(runtime_of(&lab.w.store, &row).unwrap(), None, "a provider the workspace does not have");
    // And one kept on a row whose turn is no longer in a sandbox is never read.
    let mut row = lab.row(&t);
    row.turn_in_sandbox = false;
    assert_eq!(runtime_of(&lab.w.store, &row).unwrap(), None);

    // The member removes the provider while the turn still runs there:
    // from then on it is no runtime, whatever the row still names.
    lab.w.ok(lab.w.member(), Command::SandboxProviderRemove(OnSandboxProvider { provider: cloud.clone() }));
    assert!(!lab.w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers.iter().any(|p| p.id == cloud), "the premise: removed");
    assert_eq!(lab.runtime(&t), None, "a removed provider is no runtime: {:?}", lab.row(&t));
}

/// P2-2: a running sandbox turn's scope is the sandbox it was placed in
/// for the rest of that turn, as the hub holds its skills and MCP servers
/// to the sandbox too (`hub_skills::turn_runtime`). Thread Mobility Slice 2:
/// a thread that has run in a cloud sandbox of its own may move itself to
/// an Isolated VM (or a machine), mid-turn or after; the turn running keeps
/// its sandbox's scope, and the move takes from its next turn.
#[test]
fn a_sandbox_turn_that_retargets_itself_to_a_vm_keeps_its_sandbox_for_the_turn() {
    let mut lab = lab(|_, _| None);
    let cloud = lab.cloud.clone();
    let studio: NodeId = made(&lab.w.ok(lab.w.member(), Command::NodePair(NodePair { id: None, name: "Studio".into(), public_key: format!("sha256:{}", "09".repeat(32)) })));
    let report = pill_proto::vm::VmReport {
        available: true,
        reason: None,
        driver: pill_proto::vm::VmDriverKind::VirtualizationFramework,
        settings: pill_proto::vm::VmSettings::default(),
        active: Vec::new(),
    };
    lab.w.hub(Command::HubNodeVmReported(NodeVmReported { node: studio.clone(), report })).unwrap();
    let t = lab.thread(None, "Auto", Some(ExecTarget::SandboxAuto));
    lab.starts(&t);
    lab.started(&t, None, None, Some(&cloud));
    assert_eq!(lab.runtime(&t), sandbox(&cloud));

    let vm = ExecTarget::Vm { node: studio.clone() };
    lab.w.ok(World::agent(&t), Command::ThreadSetTarget(ThreadSetTarget { thread: t.clone(), target: Some(vm.clone()), continue_with: Some("go on in the VM".into()) }));
    assert_eq!(lab.row(&t).target, Some(vm.clone()), "its target moves");
    assert_eq!(lab.runtime(&t), sandbox(&cloud), "still its sandbox's scope for this turn, never the VM's");
    assert_eq!(lab.row(&t).queued.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["go on in the VM"], "what it goes on with waits for the next turn");

    lab.ends(&t);
    let row = lab.row(&t);
    assert_eq!((row.turn_in_sandbox, row.node.clone(), row.place.clone()), (false, None, None), "{row:?}");
    assert_ne!(lab.runtime(&t), sandbox(&cloud), "its sandbox's scope ends with the turn");
}

/// Thread Mobility Slice 2: a thread bounces between a machine and a cloud
/// sandbox of its own. Placed in its sandbox, it lives on no machine and at
/// no place, so the record judges the turn in its sandbox; placed back on
/// the machine, it lives there again. A provider its target does not allow
/// moves nothing: the turn is never judged in a sandbox it may not run in.
#[test]
fn a_thread_bounces_from_a_machine_to_its_sandbox_and_back() {
    let mut lab = lab(|_, _| None);
    let cloud = lab.cloud.clone();
    let spare = add_provider(&mut lab.w, "/opt/pill-sandbox-spare", "Spare", Some(SandboxCapabilities { endpoint: true, resume: true, isolated: true, closed_inbound: None, endpoint_revoke: false, ..Default::default() }));
    let studio: NodeId = made(&lab.w.ok(lab.w.member(), Command::NodePair(NodePair { id: None, name: "Studio".into(), public_key: format!("sha256:{}", "09".repeat(32)) })));
    let report = pill_proto::vm::VmReport { available: true, reason: None, driver: pill_proto::vm::VmDriverKind::VirtualizationFramework, settings: pill_proto::vm::VmSettings::default(), active: Vec::new() };
    lab.w.hub(Command::HubNodeVmReported(NodeVmReported { node: studio.clone(), report })).unwrap();
    let t = lab.thread(None, "Bouncer", Some(ExecTarget::Node { node: studio.clone() }));
    let wanted = |lab: &mut Lab| {
        lab.w.hub(Command::HubTurnWanted(TurnWanted { thread: t.clone(), person_waiting: true, move_up_only_if_queued: false })).unwrap();
        assert_eq!(lab.row(&t).state, ThreadState::Running);
    };
    wanted(&mut lab);
    lab.started(&t, Some(studio.clone()), None, None);
    assert_eq!(lab.row(&t).node, Some(studio.clone()));
    lab.ends(&t);

    // To its sandbox: it lives on the machine until the hub places its next
    // turn; that turn is let in at no place, as a sandbox's is.
    lab.w.ok(lab.w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: t.clone(), target: Some(ExecTarget::Sandbox { provider: cloud.clone() }), continue_with: None }));
    assert_eq!(lab.row(&t).node, Some(studio.clone()), "nothing moves until its next turn is placed");
    wanted(&mut lab);
    assert_eq!(lab.row(&t).place, None, "never held to the place it leaves");
    lab.started(&t, None, None, Some(&cloud));
    let row = lab.row(&t);
    assert!(row.turn_in_sandbox && row.node.is_none() && row.place.is_none(), "{row:?}");
    assert_eq!(lab.runtime(&t), sandbox(&cloud));
    lab.ends(&t);

    // And back to the machine.
    lab.w.ok(lab.w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: t.clone(), target: Some(ExecTarget::Node { node: studio.clone() }), continue_with: None }));
    wanted(&mut lab);
    lab.started(&t, Some(studio.clone()), None, None);
    let row = lab.row(&t);
    assert_eq!((row.node.clone(), row.turn_in_sandbox), (Some(studio.clone()), false), "{row:?}");
    lab.ends(&t);

    // A stale machine row and a provider its target does not allow: the
    // hub's word moves nothing, never judged in that sandbox.
    lab.w.ok(lab.w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: t.clone(), target: Some(ExecTarget::Vm { node: studio.clone() }), continue_with: None }));
    wanted(&mut lab);
    lab.started(&t, None, None, Some(&spare));
    let row = lab.row(&t);
    assert_eq!((row.node.clone(), row.turn_in_sandbox, row.turn_sandbox_provider.clone()), (Some(studio), false, None), "{row:?}");
}

/// `itm_01MA5HFVG9PPPAM863DTWAGBP4`: a thread that has run in a cloud
/// sandbox of its own lives there between turns (`Thread::sandbox_provider`,
/// kept as its turn ends, as `node` is for a machine). Its project, or
/// where new runs start, moved to a machine or cleared never pulls it out:
/// its next turn is let in at no place and runs in its provider's sandbox.
/// A target of its own set and cleared while it is idle moves nothing;
/// one kept moves it onto the machine (no longer in any sandbox) and back.
#[test]
fn a_thread_in_a_cloud_sandbox_of_its_own_lives_there_when_what_it_inherits_moves_to_a_machine() {
    let mut lab = lab(|_, _| None);
    let cloud = lab.cloud.clone();
    let studio: NodeId = made(&lab.w.ok(lab.w.member(), Command::NodePair(NodePair { id: None, name: "Studio".into(), public_key: format!("sha256:{}", "0b".repeat(32)) })));
    let on_studio = ExecTarget::Node { node: studio.clone() };
    let atlas = lab.w.project("Atlas");
    let project_to = |lab: &mut Lab, target: Option<ExecTarget>| {
        lab.w.ok(lab.w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: atlas.clone(), target }));
    };
    project_to(&mut lab, Some(ExecTarget::SandboxAuto));
    let t = lab.thread(Some(&atlas), "Lives in the cloud", None);
    lab.starts(&t);
    lab.started(&t, None, None, Some(&cloud));
    assert_eq!(lab.row(&t).sandbox_provider, Some(cloud.clone()));
    lab.ends(&t);
    let row = lab.row(&t);
    assert_eq!((row.turn_in_sandbox, row.node.clone(), row.sandbox_provider.clone()), (false, None, Some(cloud.clone())), "kept as the turn ends: {row:?}");

    // Its project on a machine, cleared, or where new runs start on one:
    // each next turn runs in its provider's sandbox, never on the Studio.
    let ws_to = |lab: &mut Lab, target: Option<ExecTarget>| {
        lab.w.ok(lab.w.member(), Command::WorkspaceSetTarget(SetTarget { target }));
    };
    for (what, project, workspace) in [
        ("its project on a machine", Some(on_studio.clone()), None),
        ("its project's VM", Some(ExecTarget::Vm { node: studio.clone() }), None),
        ("its project cleared", None, None),
        ("where new runs start on a machine", None, Some(on_studio.clone())),
    ] {
        if matches!(project, Some(ExecTarget::Vm { .. })) {
            let report = pill_proto::vm::VmReport { available: true, reason: None, driver: pill_proto::vm::VmDriverKind::VirtualizationFramework, settings: pill_proto::vm::VmSettings::default(), active: Vec::new() };
            lab.w.hub(Command::HubNodeVmReported(NodeVmReported { node: studio.clone(), report })).unwrap();
        }
        project_to(&mut lab, project);
        ws_to(&mut lab, workspace);
        lab.starts(&t);
        // The hub names no provider this time: the one it lives in.
        lab.started(&t, None, None, None);
        let row = lab.row(&t);
        assert!(row.turn_in_sandbox && row.node.is_none() && row.place.is_none(), "{what}: {row:?}");
        assert_eq!(row.sandbox_provider, Some(cloud.clone()), "{what}");
        lab.ends(&t);
    }

    // Its own target set to the Studio while idle, then cleared: nothing
    // moves (the mirror of Review 1 P2-1 for a machine).
    project_to(&mut lab, Some(on_studio.clone()));
    ws_to(&mut lab, None);
    lab.w.ok(lab.w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: t.clone(), target: Some(on_studio.clone()), continue_with: None }));
    lab.w.ok(lab.w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: t.clone(), target: None, continue_with: None }));
    assert_eq!(lab.row(&t).sandbox_provider, Some(cloud.clone()));
    lab.starts(&t);
    lab.started(&t, None, None, Some(&cloud));
    assert!(lab.row(&t).turn_in_sandbox);
    lab.ends(&t);

    // Kept: its next turn runs on the Studio, where it lives then, in no
    // sandbox.
    let wanted = |lab: &mut Lab| {
        lab.w.hub(Command::HubTurnWanted(TurnWanted { thread: t.clone(), person_waiting: true, move_up_only_if_queued: false })).unwrap();
        assert_eq!(lab.row(&t).state, ThreadState::Running);
    };
    lab.w.ok(lab.w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: t.clone(), target: Some(on_studio.clone()), continue_with: None }));
    wanted(&mut lab);
    lab.started(&t, Some(studio.clone()), None, None);
    let row = lab.row(&t);
    assert_eq!((row.node.clone(), row.sandbox_provider.clone(), row.turn_in_sandbox), (Some(studio.clone()), None, false), "{row:?}");
    lab.ends(&t);

    // And back to its sandbox by its own target: on no machine again.
    lab.w.ok(lab.w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: t.clone(), target: Some(ExecTarget::Sandbox { provider: cloud.clone() }), continue_with: None }));
    wanted(&mut lab);
    lab.started(&t, None, None, Some(&cloud));
    let row = lab.row(&t);
    assert_eq!((row.node.clone(), row.place.clone(), row.sandbox_provider.clone()), (None, None, Some(cloud.clone())), "{row:?}");
    lab.ends(&t);
}

/// Review 1 P2-1: a turn a paired machine began by itself (`hub.turn_begun`)
/// for a thread that lives in a cloud sandbox of its own runs on that
/// machine, so it lives there and in no sandbox: never both, as a turn the
/// hub places on a machine (`hub.turn_started`) keeps it.
#[test]
fn a_turn_a_machine_began_ends_a_threads_sandbox_binding() {
    let mut lab = lab(|_, _| Some(ExecTarget::SandboxAuto));
    let cloud = lab.cloud.clone();
    let studio: NodeId = made(&lab.w.ok(lab.w.member(), Command::NodePair(NodePair { id: None, name: "Studio".into(), public_key: format!("sha256:{}", "0d".repeat(32)) })));
    let t = lab.thread(None, "Lives in the cloud", None);
    lab.starts(&t);
    lab.started(&t, None, None, Some(&cloud));
    lab.ends(&t);
    let row = lab.row(&t);
    assert_eq!((row.node.clone(), row.sandbox_provider.clone()), (None, Some(cloud.clone())), "the premise: it lives in its sandbox: {row:?}");

    let began = lab.w.hub(Command::HubTurnBegun(TurnBegun { thread: t.clone(), person_waiting: false, node: Some(studio.clone()), sandbox_provider: None, sandbox_workspace: None, in_vm: false })).expect("asked");
    assert_eq!(began.output, Output::Started, "the Studio's own turn is let in");
    let row = lab.row(&t);
    assert_eq!((row.state, row.node.clone(), row.sandbox_provider.clone()), (ThreadState::Running, Some(studio), None), "on the Studio, in no sandbox: {row:?}");
    assert!(row.place.is_some(), "at the Studio's place: {row:?}");
}

// ------------------------------------------- turns a sandbox began itself

const WORKSPACE_THERE: &str = "/srv/sandbox/workspace";

/// `hub.turn_begun` for a turn begun on `provider`'s sandbox link (a node
/// the record does not know), as the hub sends it.
fn begun_in(thread: &ThreadId, provider: Option<&SandboxProviderId>, workspace: Option<&str>) -> Command {
    let link = NodeId::from_ulid(ulid::Ulid::new());
    Command::HubTurnBegun(TurnBegun { thread: thread.clone(), person_waiting: false, node: Some(link), sandbox_provider: provider.cloned(), sandbox_workspace: workspace.map(str::to_owned), in_vm: false })
}

/// Its harness holds background work, or none, as the hub tells it over the
/// sandbox link.
fn holds(thread: &ThreadId, holds_work: bool, provider: Option<&SandboxProviderId>, workspace: Option<&str>) -> Command {
    Command::HubThreadHoldsWork(ThreadHoldsWork { thread: thread.clone(), holds_work, drains: false, sandbox_provider: provider.cloned(), sandbox_workspace: workspace.map(str::to_owned) })
}

/// A provider that runs threads, in no chain a test here names.
fn spare(lab: &mut Lab) -> SandboxProviderId {
    add_provider(&mut lab.w, "/opt/pill-sandbox-spare", "Spare", Some(SandboxCapabilities { endpoint: true, resume: true, isolated: true, closed_inbound: None, endpoint_revoke: false, ..Default::default() }))
}

type Placed = (bool, Option<SandboxProviderId>, Option<String>);

fn placed(row: &Thread) -> Placed {
    (row.turn_in_sandbox, row.turn_sandbox_provider.clone(), row.turn_sandbox_workspace.clone())
}

fn there(provider: &SandboxProviderId) -> Placed {
    (true, Some(provider.clone()), Some(WORKSPACE_THERE.to_owned()))
}

const NOWHERE: Placed = (false, None, None);

/// A turn a sandbox's link began by itself is let in and placed in one
/// write: no row of it running ever says it runs nowhere, and no
/// `hub.turn_started` is needed for what it calls.
#[test]
fn a_turn_a_sandbox_began_is_placed_as_it_is_let_in() {
    let mut lab = lab(|_, _| None);
    let (provider_lab, cloud) = (lab.lab.clone(), lab.cloud.clone());
    for target in [ExecTarget::SandboxAuto, ExecTarget::SandboxChain { providers: vec![provider_lab, cloud.clone()] }] {
        let t = lab.thread(None, "Woke itself", Some(target.clone()));
        let began = lab.w.hub(begun_in(&t, Some(&cloud), Some(WORKSPACE_THERE))).unwrap();
        assert_eq!(began.output, Output::Started, "{target:?}");
        let row = lab.row(&t);
        assert_eq!(placed(&row), there(&cloud), "{target:?}: {row:?}");
        assert_eq!((row.sandbox_provider.clone(), row.turn_unsaid), (Some(cloud.clone()), false), "{target:?}: it lives there");
        assert_eq!(lab.runtime(&t), sandbox(&cloud), "{target:?}");
        lab.ends(&t);
        assert_eq!((placed(&lab.row(&t)), lab.runtime(&t)), (NOWHERE, None), "{target:?}: gone with the turn");
    }
}

/// What the hub names of a begun turn's sandbox is judged as
/// `hub.turn_started` judges it: a provider the thread may not run in is
/// never kept, nor its workspace; a workspace that is no folder a task may
/// name is dropped alone; and a thread given a folder is told none.
#[test]
fn a_begun_turn_keeps_only_a_sandbox_its_thread_may_run_in() {
    let mut lab = lab(|_, _| None);
    let (provider_lab, cloud, jobs) = (lab.lab.clone(), lab.cloud.clone(), lab.jobs.clone());
    let spare = spare(&mut lab);
    let unknown: SandboxProviderId = "sbx_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap();
    for (spoofed, what) in [(&spare, "outside its chain"), (&jobs, "for jobs alone"), (&unknown, "one no one knows")] {
        let t = lab.thread(None, what, Some(ExecTarget::SandboxChain { providers: vec![cloud.clone(), provider_lab.clone()] }));
        assert_eq!(lab.w.hub(begun_in(&t, Some(spoofed), Some(WORKSPACE_THERE))).unwrap().output, Output::Started, "{what}");
        assert_eq!((placed(&lab.row(&t)), lab.runtime(&t)), ((true, None, None), None), "{what}: fails closed");
    }

    let t = lab.thread(None, "A bad workspace", Some(ExecTarget::SandboxAuto));
    lab.w.hub(begun_in(&t, Some(&cloud), Some("/"))).unwrap();
    assert_eq!(placed(&lab.row(&t)), (true, Some(cloud.clone()), None));

    // Named by a hub from before: as it was, until the hub says where.
    let t = lab.thread(None, "Not said", Some(ExecTarget::SandboxAuto));
    lab.w.hub(begun_in(&t, None, None)).unwrap();
    assert_eq!((placed(&lab.row(&t)), lab.runtime(&t)), (NOWHERE, None));
    lab.started(&t, None, None, Some(&cloud));
    assert_eq!(lab.runtime(&t), sandbox(&cloud), "told after");

    // A thread whose target names no sandbox runs in none.
    let t = lab.thread(None, "No sandbox of its own", None);
    lab.w.hub(begun_in(&t, Some(&cloud), Some(WORKSPACE_THERE))).unwrap();
    assert_eq!((placed(&lab.row(&t)), lab.row(&t).sandbox_provider, lab.runtime(&t)), (NOWHERE, None, None));
}

/// A turn a paired machine began is on that machine, whatever sandbox the
/// command names.
#[test]
fn a_turn_a_machine_began_is_in_no_sandbox_the_command_names() {
    let mut lab = lab(|_, _| Some(ExecTarget::SandboxAuto));
    let cloud = lab.cloud.clone();
    let studio: NodeId = made(&lab.w.ok(lab.w.member(), Command::NodePair(NodePair { id: None, name: "Studio".into(), public_key: format!("sha256:{}", "0e".repeat(32)) })));
    let t = lab.thread(None, "On the Studio", None);
    lab.w.hub(Command::HubTurnBegun(TurnBegun { thread: t.clone(), person_waiting: false, node: Some(studio.clone()), sandbox_provider: Some(cloud), sandbox_workspace: Some(WORKSPACE_THERE.into()), in_vm: false })).unwrap();
    let row = lab.row(&t);
    assert_eq!((placed(&row), row.node.clone(), row.sandbox_provider.clone()), (NOWHERE, Some(studio.clone()), None), "{row:?}");
    assert_eq!(row.turn_off_machines, None, "never said to run on no machine");
    assert_eq!(lab.runtime(&t), Some(EffectiveRuntime::Node { node: studio }));
}

// ---------------------------------- background work a turn left in its sandbox

impl Lab {
    /// A `sandbox:auto` thread, warm, whose ended turn left its harness
    /// working in `cloud`'s sandbox.
    fn left_working(&mut self, title: &str) -> ThreadId {
        let cloud = self.cloud.clone();
        let t = self.thread(None, title, Some(ExecTarget::SandboxAuto));
        self.w.hub(begun_in(&t, Some(&cloud), Some(WORKSPACE_THERE))).unwrap();
        self.w.hub(holds(&t, true, None, None)).unwrap();
        self.ends(&t);
        let row = self.row(&t);
        assert_eq!((row.state, row.holds_work), (ThreadState::Warm, true), "the premise: {row:?}");
        t
    }
}

/// What a turn left working in its sandbox runs there still: known until
/// the work ends, and nowhere the moment it does.
#[test]
fn work_left_in_a_sandbox_runs_there_until_it_ends() {
    let mut lab = lab(|_, _| None);
    let cloud = lab.cloud.clone();
    let t = lab.left_working("Subagents at work");
    assert_eq!((placed(&lab.row(&t)), lab.runtime(&t)), (there(&cloud), sandbox(&cloud)));
    // The member moving the thread elsewhere moves its next turn, not this.
    lab.w.ok(lab.w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: t.clone(), target: None, continue_with: None }));
    assert_eq!(lab.runtime(&t), sandbox(&cloud));

    lab.w.hub(holds(&t, false, None, None)).unwrap();
    let row = lab.row(&t);
    assert_eq!((row.state, placed(&row), lab.runtime(&t)), (ThreadState::Warm, NOWHERE, None), "idle: {row:?}");
}

/// Asleep or archived, nothing runs in its sandbox, whatever the row says
/// of its work.
#[test]
fn a_thread_asleep_or_archived_runs_in_no_sandbox_though_it_held_work() {
    let mut lab = lab(|_, _| None);
    let cloud = lab.cloud.clone();
    let asleep = lab.left_working("Put to sleep");
    // Its next turn waits for its model; still its work's sandbox. Its wait
    // cancelled, it sleeps.
    lab.w.hub(Command::HubModelState(ModelStateSet { model: CAREFUL.into(), state: ModelState::Down { since: 1 } })).unwrap();
    lab.w.hub(Command::HubTurnWanted(TurnWanted { thread: asleep.clone(), person_waiting: true, move_up_only_if_queued: false })).unwrap();
    assert_eq!((lab.row(&asleep).state, lab.runtime(&asleep)), (ThreadState::Queued, sandbox(&cloud)), "the premise: it waits");
    lab.w.ok(lab.w.member(), Command::QueueCancel(OnQueued { who: Runner::Thread { thread: asleep.clone() } }));
    lab.w.hub(Command::HubModelState(ModelStateSet { model: CAREFUL.into(), state: ModelState::Up })).unwrap();
    let row = lab.row(&asleep);
    assert_eq!((row.state, placed(&row), lab.runtime(&asleep)), (ThreadState::Asleep, NOWHERE, None), "{row:?}");
    // Nor does word of its work place it there again.
    lab.w.hub(holds(&asleep, true, Some(&cloud), Some(WORKSPACE_THERE))).unwrap();
    assert_eq!((placed(&lab.row(&asleep)), lab.runtime(&asleep)), (NOWHERE, None));

    let archived = lab.left_working("Settled");
    lab.w.ok(lab.w.member(), Command::ThreadArchive(OnThread { thread: archived.clone() }));
    let row = lab.row(&archived);
    assert_eq!((row.state, placed(&row), lab.runtime(&archived)), (ThreadState::Archived, NOWHERE, None), "{row:?}");
    assert!(matches!(lab.w.hub(holds(&archived, true, Some(&cloud), Some(WORKSPACE_THERE))).unwrap().output, Output::Skipped { .. }));
    assert_eq!(placed(&lab.row(&archived)), NOWHERE);
}

/// The turn's end came before word that its harness holds work: that word
/// names the sandbox, and it is known again, told already or not. Judged as
/// a turn placed there: a provider it may not run in places nothing, a bad
/// workspace is dropped, and the work itself is noted all the same.
#[test]
fn word_of_work_held_after_its_turn_ended_says_where_it_runs() {
    let mut lab = lab(|_, _| None);
    let (provider_lab, cloud, jobs) = (lab.lab.clone(), lab.cloud.clone(), lab.jobs.clone());
    let unknown: SandboxProviderId = "sbx_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap();
    let spare = spare(&mut lab);
    let ended = |lab: &mut Lab, title: &str| {
        let cloud = lab.cloud.clone();
        let t = lab.thread(None, title, Some(ExecTarget::SandboxChain { providers: vec![cloud.clone(), provider_lab.clone()] }));
        lab.w.hub(begun_in(&t, Some(&cloud), None)).unwrap();
        lab.ends(&t);
        assert_eq!(placed(&lab.row(&t)), NOWHERE, "the premise: its end took it");
        t
    };
    let t = ended(&mut lab, "Its word came late");
    assert_eq!(lab.w.hub(holds(&t, true, Some(&cloud), Some(WORKSPACE_THERE))).unwrap().output, Output::Done);
    assert_eq!((placed(&lab.row(&t)), lab.runtime(&t)), (there(&cloud), sandbox(&cloud)));
    // Known, the same word changes nothing.
    assert!(matches!(lab.w.hub(holds(&t, true, Some(&cloud), Some(WORKSPACE_THERE))).unwrap().output, Output::Skipped { .. }));

    // Held already, where it runs not known (a record of a hub from before).
    let t = ended(&mut lab, "Held, its place unknown");
    lab.w.hub(holds(&t, true, None, None)).unwrap();
    assert_eq!((lab.row(&t).holds_work, lab.runtime(&t)), (true, None), "the premise");
    assert_eq!(lab.w.hub(holds(&t, true, Some(&cloud), Some("/"))).unwrap().output, Output::Done);
    assert_eq!((placed(&lab.row(&t)), lab.runtime(&t)), ((true, Some(cloud.clone()), None), sandbox(&cloud)), "a bad workspace is dropped alone");

    for (spoofed, what) in [(&spare, "outside its chain"), (&jobs, "for jobs alone"), (&unknown, "one no one knows")] {
        let t = ended(&mut lab, what);
        lab.w.hub(holds(&t, true, Some(spoofed), Some(WORKSPACE_THERE))).unwrap();
        let row = lab.row(&t);
        assert_eq!((row.holds_work, placed(&row), lab.runtime(&t)), (true, NOWHERE, None), "{what}: noted, placed nowhere");
    }
}

/// A thread on a machine, or at a place, is in no sandbox its work's word
/// names.
#[test]
fn work_held_on_a_machine_is_in_no_sandbox() {
    let mut lab = lab(|_, _| Some(ExecTarget::SandboxAuto));
    let cloud = lab.cloud.clone();
    let studio: NodeId = made(&lab.w.ok(lab.w.member(), Command::NodePair(NodePair { id: None, name: "Studio".into(), public_key: format!("sha256:{}", "0f".repeat(32)) })));
    let on_node = lab.thread(None, "On the Studio", None);
    lab.starts(&on_node);
    lab.started(&on_node, Some(studio), None, None);
    let place = lab.w.place("Rack", 4);
    let at_place = lab.thread(None, "At the rack", None);
    lab.starts(&at_place);
    lab.started(&at_place, None, Some(place), None);
    for t in [on_node, at_place] {
        lab.ends(&t);
        let row = lab.row(&t);
        assert!(row.node.is_some() || row.place.is_some(), "the premise: {row:?}");
        lab.w.hub(holds(&t, true, Some(&cloud), Some(WORKSPACE_THERE))).unwrap();
        let row = lab.row(&t);
        assert_eq!((row.holds_work, placed(&row)), (true, NOWHERE), "{row:?}");
        assert_ne!(lab.runtime(&t), sandbox(&cloud));
    }
}

/// The next turn waits to be placed while the last one's work goes on in its
/// sandbox: that stays known until the hub says where the turn runs, which
/// then says where the thread is: a machine, or that sandbox again.
#[test]
fn work_left_in_a_sandbox_keeps_its_place_until_the_next_turn_is_placed() {
    let mut lab = lab(|_, _| None);
    let cloud = lab.cloud.clone();
    let studio: NodeId = made(&lab.w.ok(lab.w.member(), Command::NodePair(NodePair { id: None, name: "Studio".into(), public_key: format!("sha256:{}", "1f".repeat(32)) })));
    for on_machine in [false, true] {
        let t = lab.left_working("Goes on");
        if on_machine {
            lab.w.ok(lab.w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: t.clone(), target: Some(ExecTarget::Node { node: studio.clone() }), continue_with: None }));
        }
        lab.w.hub(Command::HubTurnWanted(TurnWanted { thread: t.clone(), person_waiting: true, move_up_only_if_queued: false })).unwrap();
        let row = lab.row(&t);
        assert_eq!((row.state, row.turn_unsaid, placed(&row)), (ThreadState::Running, true, there(&cloud)), "{on_machine}: wanted, not placed: {row:?}");
        if on_machine {
            lab.started(&t, Some(studio.clone()), None, None);
            assert_eq!((placed(&lab.row(&t)), lab.runtime(&t)), (NOWHERE, Some(EffectiveRuntime::Node { node: studio.clone() })));
            // Its work still held, the turn's end places it nowhere else.
            lab.ends(&t);
            assert_eq!(placed(&lab.row(&t)), NOWHERE);
        } else {
            assert_eq!(lab.runtime(&t), sandbox(&cloud));
            lab.started(&t, None, None, Some(&cloud));
            assert_eq!(lab.runtime(&t), sandbox(&cloud));
        }
    }
}

// ---------------------------------------------------------- contacts

fn at(kind: &str, address: &str) -> ChannelAddress {
    ChannelAddress { kind: kind.into(), address: address.into() }
}

/// The owner's iMessage line, and a contact of `tier` who wrote in on it,
/// approved to run in `provider`'s isolated sandboxes: their conversation.
fn contact_in(lab: &mut Lab, provider: &SandboxProviderId, tier: Tier) -> ThreadId {
    lab.w
        .hub(Command::HubPluginBuiltIn(PluginInstall {
            id: SENDBLUE.into(),
            name: "iMessage".into(),
            version: "1.0.0".into(),
            kind: "channel".into(),
            manifest_hash: format!("sha256:{}", SENDBLUE.len()),
            source: PluginSource::BuiltIn,
            package: format!("/hub/plugins/{SENDBLUE}"),
            permissions: PluginPermissions::default(),
            offers: PluginOffers { audience: Audience::Groups, addresses: vec!["phone".into(), "email".into()], voices: false, ..PluginOffers::default() },
        }))
        .unwrap();
    lab.w.ok(
        lab.w.member(),
        Command::ChannelAdd(ChannelAdd { name: "imessage".into(), plugin: Some(SENDBLUE.into()), assistant: true, member_address: Some(at("phone", "+15550100")), ..ChannelAdd::default() }),
    );
    let phone = "+15550111";
    lab.w.ok(Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", at("phone", phone), "hi it's Maya", 1)));
    let request = lab.w.store.all::<AssistantRequest>().unwrap().into_iter().find(|r| r.from.address == phone).expect("their request").id;
    let contact: ContactId = made(&lab.w.ok(
        lab.w.member(),
        Command::AssistantContactApprove(ContactApprove {
            request,
            access: AccessChoice::preset(tier),
            runs_at: Some(RunsAt::Sandbox(provider.clone())),
            name: Some("Maya".into()),
            contact: None,
            confirm_preapproval: false,
            preapproval: None,
            messages: Vec::new(),
            change_access: false,
        }),
    ));
    lab.w.store.all::<Thread>().unwrap().into_iter().find(|t| t.assistant.as_ref().is_some_and(|tag| tag.contact_id == contact)).expect("their conversation").id
}

/// A contact's conversation runs only in the provider it is pinned to,
/// whatever the owner's targets name: any other provider the hub names
/// fails closed. A trusted one's turn there is known to run in none; one
/// whose contact runs only isolated is refused, nothing written.
#[test]
fn a_contacts_conversation_keeps_only_the_provider_it_is_pinned_to() {
    for tier in [Tier::Trusted, Tier::ReadOnly] {
        let mut lab = lab(|_, _| Some(ExecTarget::SandboxAuto));
        let (provider_lab, cloud) = (lab.lab.clone(), lab.cloud.clone());
        let maya = contact_in(&mut lab, &provider_lab, tier);
        lab.starts(&maya);
        if tier == Tier::Trusted {
            lab.started(&maya, None, None, Some(&cloud));
            let row = lab.row(&maya);
            assert!(row.turn_in_sandbox, "{row:?}");
            assert_eq!(row.turn_sandbox_provider, None, "the workspace's `sandbox:auto` names cloud, but Maya is pinned to the lab");
            assert!(!row.turn_isolated, "nor is it known to be isolated there");
            lab.ends(&maya);
            lab.starts(&maya);
        } else {
            let before = lab.row(&maya);
            let refused = lab.try_started(&maya, None, None, Some(&cloud)).unwrap_err();
            assert!(refused.to_string().contains(CONTACT_NOT_ISOLATED), "{refused:?}");
            assert_eq!(lab.row(&maya), before, "nothing written");
        }
        lab.started(&maya, None, None, Some(&provider_lab));
        let row = lab.row(&maya);
        assert_eq!(row.turn_sandbox_provider, Some(provider_lab.clone()), "{tier:?}");
        assert!(row.turn_isolated, "{tier:?}");
    }
}

// ---------------------------------------------------------- integrations

fn connect(w: &mut World, integration: &str) {
    w.ok(
        w.member(),
        Command::IntegrationConnect(IntegrationConnect {
            integration_id: integration.into(),
            tier: IntegrationTier::OpenSourceCli,
            default_node: None,
            way: None,
            vault: None,
            enabled: None,
            capability_tiers: Vec::new(),
        }),
    );
}

fn scoped(place: &IntegrationPlace, integration: &str, runtime: RuntimeScope) -> Command {
    Command::IntegrationSetAccess(IntegrationSetAccess {
        place: place.clone(),
        integration_id: integration.into(),
        all_profiles: true,
        max_capability_tier: CapabilityTier::Standard,
        profiles: Vec::new(),
        runtime: Some(runtime),
    })
}

fn ask_for(thread: &ThreadId, integration: &str) -> Command {
    Command::HubIntegrationRequestAccess(IntegrationRequestAccess {
        thread: thread.clone(),
        integration_id: integration.into(),
        profile: None,
        all_profiles: true,
        requested_tier: CapabilityTier::ReadOnly,
        reason: "List the buckets for the report".into(),
        blocking: true,
    })
}

/// A running `sandbox:auto` thread is held as a sandbox: a place scoped to
/// sandboxes gives it what it holds and lets it ask for more; one scoped to
/// nodes alone tells it so, accurately (not "where this thread runs is not
/// known").
#[test]
fn a_running_sandbox_auto_thread_is_held_to_the_places_sandbox_scope() {
    let mut lab = lab(|_, _| None);
    let cloud = lab.cloud.clone();
    connect(&mut lab.w, "aws");
    connect(&mut lab.w, "github");
    let atlas = lab.w.project("Atlas");
    let place = IntegrationPlace::Project { project: atlas.clone() };
    let sandboxes = RuntimeScope::Scoped { nodes: NodeScope::None, sandboxes: true, vms: false };
    let nodes_only = RuntimeScope::Scoped { nodes: NodeScope::All, sandboxes: false, vms: false };
    lab.w.ok(lab.w.member(), scoped(&place, "aws", sandboxes.clone()));
    lab.w.ok(lab.w.member(), scoped(&place, "github", nodes_only));
    lab.w.ok(lab.w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: atlas.clone(), target: Some(ExecTarget::SandboxAuto) }));
    let t = lab.thread(Some(&atlas), "Build", None);

    // Idle: not known, and told so.
    let refused = lab.w.hub(ask_for(&t, "github")).unwrap_err().to_string();
    assert!(refused.contains("where this thread runs is not known"), "{refused}");

    lab.starts(&t);
    lab.started(&t, None, None, Some(&cloud));
    let on = sandbox(&cloud);
    assert!(resolve_integration_access_for_thread(&lab.w.store, &t, "aws", None, on.as_ref(), lab.w.now).unwrap().is_some(), "a sandbox-scoped place gives it");
    assert!(resolve_integration_access_for_thread(&lab.w.store, &t, "github", None, on.as_ref(), lab.w.now).unwrap().is_none(), "a node-only place does not");
    // A tier past the place's: it asks, and a card is made.
    let mut more = ask_for(&t, "aws");
    if let Command::HubIntegrationRequestAccess(a) = &mut more {
        a.requested_tier = CapabilityTier::Admin;
    }
    lab.w.hub(more).unwrap();
    assert_eq!(lab.w.store.all::<IntegrationAccessRequestRow>().unwrap().len(), 1, "asked from its sandbox");
    // Node-only: told where it may run, and that it is not here.
    let refused = lab.w.hub(ask_for(&t, "github")).unwrap_err().to_string();
    assert!(refused.contains("not where this thread runs") && !refused.contains("not known"), "{refused}");
}
