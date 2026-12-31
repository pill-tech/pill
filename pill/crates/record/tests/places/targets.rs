//! A node's Isolated VM and where runs start (spec 18 rev 6,
//! `docs/microvm.md`): the VM's settings and what a node says of it,
//! stopping one VM, targets on the workspace, a project and a thread, the
//! reach a node's target needs, and the default kept when its target goes.
//!
//! Run with `cargo test -p pill-record --test places targets::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::vm::*;
use pill_proto::*;

fn workspace(w: &World) -> Workspace {
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap()
}

fn node(w: &World, id: &NodeId) -> Node {
    w.store.find::<Node>(id.as_str()).unwrap().unwrap()
}

fn digest(n: u8) -> String {
    format!("sha256:{}", format!("{n:02x}").repeat(32))
}

fn pair(w: &mut World, name: &str, n: u8) -> NodeId {
    made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: name.into(), public_key: digest(n) })))
}

fn vm(id: &str, thread: Option<&ThreadId>, state: VmState) -> ActiveVm {
    ActiveVm { id: id.into(), compartment: None, thread: thread.cloned(), label: format!("VM {id}"), started_at: 1, idle_since: None, state, network: None }
}

fn report(w: &mut World, node: &NodeId, available: bool, active: Vec<ActiveVm>) -> Result<Applied, Rejected> {
    let report = if available {
        VmReport { available: true, reason: None, driver: VmDriverKind::VirtualizationFramework, settings: VmSettings::default(), active }
    } else {
        VmReport::unavailable(VmDriverKind::None, "no KVM")
    };
    w.hub(Command::HubNodeVmReported(NodeVmReported { node: node.clone(), report }))
}

fn configure(node: &NodeId, enabled: Option<bool>, idle_sleep_ms: Option<u64>, memory_mb: Option<u32>) -> Command {
    Command::NodeVmConfigure(NodeVmConfigure { node: node.clone(), enabled, idle_sleep_ms, memory_mb, max_vms: None, cpus: None, network: None })
}

fn target(text: String) -> ExecTarget {
    text.parse().unwrap()
}

fn set_default(t: Option<ExecTarget>) -> Command {
    Command::WorkspaceSetTarget(SetTarget { target: t })
}

/// A node starts with its VM on, five minutes to sleep and 2 GB; the member
/// changes each, inside the ranges, and only the member.
#[test]
fn a_nodes_vm_is_set_by_the_member_within_its_ranges() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    assert_eq!(node(&w, &mac).vm, VmSettings { enabled: true, idle_sleep_ms: 300_000, memory_mb: 2048, max_vms: 2, cpus: 2, network: VmNetwork::default() });
    let applied = w.ok(w.member(), configure(&mac, None, Some(15 * 60_000), Some(4096)));
    let set = events_of(&applied.events, EventKind::NodeVmSet);
    assert_eq!((set[0].detail["idle_sleep_ms"].as_u64(), set[0].detail["memory_mb"].as_u64()), (Some(900_000), Some(4096)));
    assert_eq!(node(&w, &mac).vm, VmSettings { enabled: true, idle_sleep_ms: 900_000, memory_mb: 4096, max_vms: 2, cpus: 2, network: VmNetwork::default() });
    // Asked again, nothing changes.
    assert!(matches!(w.ok(w.member(), configure(&mac, None, Some(900_000), None)).output, Output::Skipped { .. }));
    for (idle, mem, why) in [(Some(10_000), None, "1 to 60 minutes"), (None, Some(100), "512 MB"), (None, Some(1000), "256 MB")] {
        let refused = w.refused(w.member(), configure(&mac, None, idle, mem));
        assert!(refused.to_string().contains(why), "{refused}");
    }
    // An agent's call is a tool like any setting, and it is always asked of
    // the member: a thread never turns isolation off by itself.
    let t = w.thread(None, "An agent");
    let by_agent = w.ok(World::agent(&t), configure(&mac, Some(false), None, None));
    assert!(matches!(by_agent.output, Output::Raised { .. }), "{:?}", by_agent.output);
    assert!(node(&w, &mac).vm.enabled, "asked, not applied");
    // A machine that cannot run one is not turned on.
    w.ok(w.member(), configure(&mac, Some(false), None, None));
    report(&mut w, &mac, false, vec![]).unwrap();
    let refused = w.refused(w.member(), configure(&mac, Some(true), None, None));
    assert!(refused.to_string().contains("no KVM"), "{refused}");
}

/// What a node says is kept as it said it, once: the VMs it has, running
/// or asleep, and a reason when its machine cannot run one.
#[test]
fn what_a_node_says_of_its_vm_is_kept_and_only_the_hub_says_it() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    let t = w.thread(None, "Usage rollups");
    report(&mut w, &mac, true, vec![vm("vm-a", Some(&t), VmState::Running), vm("vm-b", None, VmState::Sleeping)]).unwrap();
    let kept = node(&w, &mac).microvm.unwrap();
    assert!(kept.available);
    assert_eq!(kept.active.iter().map(|v| (v.id.as_str(), v.state)).collect::<Vec<_>>(), vec![("vm-a", VmState::Running), ("vm-b", VmState::Sleeping)]);
    // The same again changes nothing.
    let again = report(&mut w, &mac, true, vec![vm("vm-a", Some(&t), VmState::Running), vm("vm-b", None, VmState::Sleeping)]).unwrap();
    assert!(matches!(again.output, Output::Skipped { .. }));
    let by_member = w.send(w.member(), Command::HubNodeVmReported(NodeVmReported { node: mac.clone(), report: VmReport::default() })).unwrap_err();
    assert!(matches!(by_member, Rejected::HubOnly { .. }), "{by_member:?}");
    // Unavailable with no reason: the record names one.
    w.hub(Command::HubNodeVmReported(NodeVmReported { node: mac.clone(), report: VmReport { available: false, ..VmReport::default() } })).unwrap();
    assert_eq!(node(&w, &mac).microvm.unwrap().reason.as_deref(), Some("its machine cannot run one"));
}

/// A member stops one VM a node has, by its id; one it does not have is
/// refused.
#[test]
fn one_vm_is_stopped_by_its_id() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    report(&mut w, &mac, true, vec![vm("vm-a", None, VmState::Running)]).unwrap();
    let stopped = w.ok(w.member(), Command::NodeVmStop(NodeVmStop { node: mac.clone(), vm: "vm-a".into() }));
    assert_eq!(events_of(&stopped.events, EventKind::NodeVmStopAsked)[0].detail["vm"], "vm-a");
    let refused = w.refused(w.member(), Command::NodeVmStop(NodeVmStop { node: mac.clone(), vm: "vm-gone".into() }));
    assert!(refused.to_string().contains("stopped already"), "{refused}");
}

/// Where new runs start is a target from Places: one that exists, and a
/// VM the node has on and can run.
#[test]
fn where_new_runs_start_is_checked_against_places() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    // Nothing said yet: its VM is not offered.
    let refused = w.refused(w.member(), set_default(Some(target(format!("vm:{mac}")))));
    assert!(refused.to_string().contains("has not said"), "{refused}");
    report(&mut w, &mac, true, vec![]).unwrap();
    let set = w.ok(w.member(), set_default(Some(target(format!("vm:{mac}")))));
    assert_eq!(events_of(&set.events, EventKind::WorkspaceTargetSet).len(), 1);
    assert_eq!(workspace(&w).default_target, Some(target(format!("vm:{mac}"))));
    // A node that is not there, and a provider that is not there.
    let stranger = NodeId::parse("nod_01JD00000000000000000000ZZ").unwrap();
    assert!(w.refused(w.member(), set_default(Some(target(format!("node:{stranger}"))))).to_string().contains("no such node"));
    assert!(w.refused(w.member(), set_default(Some(target("sandbox:sbx_01JD00000000000000000000ZZ".into())))).to_string().contains("no such sandbox provider"));
    // A thread's call is asked of the member; cleared, runs go wherever the
    // places send them.
    let t = w.thread(None, "An agent");
    let asked = w.ok(World::agent(&t), set_default(None));
    assert!(matches!(asked.output, Output::Raised { .. }), "{:?}", asked.output);
    assert!(workspace(&w).default_target.is_some(), "asked, not applied");
    w.ok(w.member(), set_default(None));
    assert_eq!(workspace(&w).default_target, None);
}

/// Fail loudly (ask_01MADF84P7EJ1W4EV8CRV08C9A): turning a node's VM off,
/// or revoking the node, never moves where new runs start, whatever else
/// is left to take runs. It is kept as the member chose it, no
/// `workspace.target_set` is said, and what would start there is refused
/// with the reason until the member chooses again.
#[test]
fn a_default_whose_target_goes_is_kept_and_never_moved() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    let vps = pair(&mut w, "Hetzner CPX41", 2);
    report(&mut w, &mac, true, vec![vm("vm-a", None, VmState::Running)]).unwrap();
    // An Isolated VM turned off.
    w.ok(w.member(), set_default(Some(target(format!("vm:{mac}")))));
    let off = w.ok(w.member(), configure(&mac, Some(false), None, None));
    assert_eq!(events_of(&off.events, EventKind::NodeVmSet)[0].detail["stopping"], serde_json::json!(["vm-a"]));
    assert!(events_of(&off.events, EventKind::WorkspaceTargetSet).is_empty(), "never moved by itself");
    assert_eq!(workspace(&w).default_target, Some(target(format!("vm:{mac}"))), "kept, though {vps} is left");
    // Named again while off, it is refused with the reason.
    let refused = w.refused(w.member(), set_default(Some(target(format!("vm:{mac}")))));
    assert!(refused.to_string().contains("Isolated VM is off"), "{refused}");
    // A node revoked.
    w.ok(w.member(), set_default(Some(target(format!("node:{vps}")))));
    let revoked = w.ok(w.member(), Command::NodeRevoke(OnNode { node: vps.clone() }));
    assert!(events_of(&revoked.events, EventKind::WorkspaceTargetSet).is_empty(), "never moved by itself");
    assert_eq!(workspace(&w).default_target, Some(target(format!("node:{vps}"))), "kept, though the Mac is left");
    // Its VM's target too, on a node revoked.
    w.ok(w.member(), configure(&mac, Some(true), None, None));
    w.ok(w.member(), set_default(Some(target(format!("vm:{mac}")))));
    w.ok(w.member(), Command::NodeRevoke(OnNode { node: mac.clone() }));
    assert_eq!(workspace(&w).default_target, Some(target(format!("vm:{mac}"))));
    // The member chooses again: cleared, or set elsewhere, as asked.
    w.ok(w.member(), set_default(None));
    assert_eq!(workspace(&w).default_target, None);
}

/// A provider removed that where new runs start names alone is kept there,
/// never cleared to wherever runs would go with none: fail loudly.
#[test]
fn a_removed_sandbox_provider_named_alone_is_kept_where_runs_start() {
    let mut w = World::new();
    w.ok(w.member(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: false }));
    let boat = workspace(&w).sandbox_providers[0].id.clone();
    w.ok(w.member(), set_default(Some(ExecTarget::Sandbox { provider: boat.clone() })));
    // A node the provider started says so, and is no machine of its own.
    let sandbox = pair(&mut w, "bt-1f2e", 9);
    w.hub(Command::HubNodeReported(NodeReported { node: sandbox.clone(), os: "Ubuntu 24.04".into(), sandbox: Some(boat.clone()), capacity: None, threads_dir: None, home: None })).unwrap();
    assert_eq!(node(&w, &sandbox).sandbox, Some(boat.clone()));
    assert!(w.refused(w.member(), set_default(Some(target(format!("node:{sandbox}"))))).to_string().contains("name its provider"));
    let removed = w.ok(w.member(), Command::SandboxProviderRemove(OnSandboxProvider { provider: boat.clone() }));
    assert!(events_of(&removed.events, EventKind::WorkspaceTargetSet).is_empty(), "never moved by itself");
    assert_eq!(workspace(&w).default_target, Some(ExecTarget::Sandbox { provider: boat }));
}

/// Sandboxes tried in order are set where any target is; a provider
/// removed leaves a list that named it shorter, or one provider alone,
/// wherever it was set (the fallbacks the member set). Once none is left
/// to fall back on, it is kept as it is.
#[test]
fn a_removed_provider_leaves_a_list_of_sandboxes_shorter() {
    let mut w = World::new();
    let add = |plugin: &str, name: &str| {
        Command::SandboxProviderAdd(SandboxProviderAdd {
            kind: SandboxKind::Custom,
            plugin: plugin.into(),
            name: Some(name.into()),
            credential: None,
            // As the hub fills them in from `describe`.
            fields: Some(SandboxFields::default()),
            capabilities: Some(SandboxCapabilities { endpoint: true, resume: true, isolated: true, closed_inbound: None, endpoint_revoke: false, ..Default::default() }),
            key: None,
            setup_url: None,
            tier: None,
            use_for_heavy_jobs: false,
        })
    };
    w.ok(w.member(), add("/opt/pill-sandbox-lab", "Lab Sandbox"));
    w.ok(w.member(), add("/opt/pill-sandbox-cloud", "Cloud"));
    w.ok(w.member(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Custom, plugin: "/opt/jobs".into(), name: Some("Jobs".into()), credential: None, fields: Some(SandboxFields::default()), capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: false }));
    let ids: Vec<SandboxProviderId> = workspace(&w).sandbox_providers.iter().map(|p| p.id.clone()).collect();
    let (lab, cloud, jobs) = (ids[0].clone(), ids[1].clone(), ids[2].clone());
    let both = target(format!("sandbox:{lab},{cloud}"));
    w.ok(w.member(), set_default(Some(both.clone())));
    w.ok(w.member(), set_default(Some(ExecTarget::SandboxAuto)));
    // One that runs no thread is never in a list.
    let refused = w.refused(w.member(), set_default(Some(target(format!("sandbox:{lab},{jobs}")))));
    assert!(refused.to_string().contains("Jobs runs no thread"), "{refused}");
    w.ok(w.member(), set_default(Some(both.clone())));
    let project = w.project("Launch");
    w.ok(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: project.clone(), target: Some(target(format!("sandbox:{cloud},{lab}"))) }));
    let t = w.thread(Some(&project), "Its own list");
    w.ok(w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: t.clone(), target: Some(both.clone()), continue_with: None }));
    let auto = w.thread(None, "Any of them");
    w.ok(w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: auto.clone(), target: Some(ExecTarget::SandboxAuto), continue_with: None }));

    // Lab Sandbox removed: each list keeps the one left, alone.
    w.ok(w.member(), Command::SandboxProviderRemove(OnSandboxProvider { provider: lab.clone() }));
    let alone = Some(ExecTarget::Sandbox { provider: cloud.clone() });
    assert_eq!(workspace(&w).default_target, alone);
    assert_eq!(w.store.find::<Project>(project.as_str()).unwrap().unwrap().target, alone);
    assert_eq!(w.store.find::<Thread>(t.as_str()).unwrap().unwrap().target, alone);
    // `sandbox:auto` names none, and stays.
    assert_eq!(w.store.find::<Thread>(auto.as_str()).unwrap().unwrap().target, Some(ExecTarget::SandboxAuto));
    // The last one removed: no fallback is left, so each is kept as it is
    // (fail loudly), never cleared to run wherever else.
    let last = w.ok(w.member(), Command::SandboxProviderRemove(OnSandboxProvider { provider: cloud }));
    assert!(events_of(&last.events, EventKind::WorkspaceTargetSet).is_empty() && events_of(&last.events, EventKind::ProjectTargetSet).is_empty() && events_of(&last.events, EventKind::ThreadTargetSet).is_empty(), "{:?}", last.events.iter().map(|e| e.kind).collect::<Vec<_>>());
    assert_eq!(workspace(&w).default_target, alone);
    assert_eq!(w.store.find::<Project>(project.as_str()).unwrap().unwrap().target, alone);
    assert_eq!(w.store.find::<Thread>(t.as_str()).unwrap().unwrap().target, alone);
}

/// A sealed compartment's work names only nodes whose place names it; a
/// node with no place reaches only work that is not sealed (R4).
#[test]
fn a_nodes_target_reaches_only_the_work_its_place_reaches() {
    let mut w = World::new();
    // The hub's own machine, with its place.
    let mac = pair(&mut w, "MacBook Pro", 1);
    w.hub(Command::HubLocalNode(HubLocalNode { node: mac.clone() })).unwrap();
    w.ok(w.member(), Command::WorkspaceSetHubNode(HubSetNode { on: true, name: Some("MacBook Pro".into()) }));
    let place = w.store.all::<Place>().unwrap().into_iter().find(|p| p.node.as_ref() == Some(&mac)).unwrap();
    let vps = pair(&mut w, "Hetzner CPX41", 2);
    report(&mut w, &mac, true, vec![]).unwrap();
    report(&mut w, &vps, true, vec![]).unwrap();

    let client: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Client".into(), sealed: false })));
    let launch = w.project("Spring launch");
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: launch.clone(), compartment: Some(client.clone()) }));
    let names = Reach { projects: ProjectReach::Compartments { compartments: vec![client.clone()] }, threads: ThreadReach::None, lines: Vec::new(), except: Vec::new() };
    w.ok(w.member(), Command::ReachSet(ReachSet { inherit: false, target: ReachTarget::Place { place: place.id.clone() }, reach: Some(names), force: true }));
    w.ok(w.member(), Command::CompartmentUpdate(CompartmentUpdate { compartment: client.clone(), name: None, sealed: Some(true) }));

    let set = |p: &ProjectId, t: ExecTarget| Command::ProjectSetTarget(ProjectSetTarget { project: p.clone(), target: Some(t) });
    // The place names the compartment: both its VM and the node reach it.
    w.ok(w.member(), set(&launch, target(format!("vm:{mac}"))));
    assert_eq!(w.store.find::<Project>(launch.as_str()).unwrap().unwrap().target, Some(target(format!("vm:{mac}"))));
    w.ok(w.member(), set(&launch, target(format!("node:{mac}"))));
    // A node with no place never reaches into a sealed compartment.
    let refused = w.refused(w.member(), set(&launch, target(format!("vm:{vps}"))));
    assert!(refused.to_string().contains("does not reach"), "{refused}");
    // A thread in it: the same for the thread's own target, and for one
    // given when it is made.
    let t = w.thread(Some(&launch), "Sealed work");
    let refused = w.refused(w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: t.clone(), target: Some(target(format!("node:{vps}"))), continue_with: None }));
    assert!(refused.to_string().contains("does not reach"), "{refused}");
    w.ok(w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: t.clone(), target: Some(target(format!("vm:{mac}"))), continue_with: None }));
    let mut create = new_thread(Some(&launch), "Made with a target");
    create.target = Some(target(format!("vm:{vps}")));
    assert!(w.refused(w.member(), Command::ThreadCreate(create)).to_string().contains("does not reach"));
    // Outside the compartment the node with no place reaches, and the hub's
    // place (naming only the compartment) does not.
    let open = w.project("Open work");
    w.ok(w.member(), set(&open, target(format!("vm:{vps}"))));
    assert!(w.refused(w.member(), set(&open, target(format!("node:{mac}")))).to_string().contains("does not reach"));
}

/// A thread sets where it runs for itself and the threads under it, never
/// for another thread.
#[test]
fn a_thread_sets_its_own_target_and_its_helpers_only() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    let parent = w.thread(None, "Parent");
    let other = w.thread(None, "Someone else");
    let mut helper = new_thread(None, "Helper");
    helper.parent = Some(ThreadParent { thread: parent.clone(), parent_as: ParentAs::Helper });
    let helper: ThreadId = made(&w.ok(World::agent(&parent), Command::ThreadCreate(helper)));
    let to = |t: &ThreadId| Command::ThreadSetTarget(ThreadSetTarget { thread: t.clone(), target: Some(target(format!("node:{mac}"))), continue_with: None });
    w.ok(World::agent(&parent), to(&parent));
    w.ok(World::agent(&parent), to(&helper));
    let refused = w.refused(World::agent(&parent), to(&other));
    assert!(refused.to_string().contains("for itself and the threads under it"), "{refused}");
    assert_eq!(w.store.find::<Thread>(helper.as_str()).unwrap().unwrap().target, Some(target(format!("node:{mac}"))));
}

/// #48008: the project's Hive, whichever of its Hive threads it is (one
/// rotated since, that started none of them), sets where any of its
/// project's threads runs: off a paused provider, say. Never a thread of
/// another project nor one in none, never as a sibling that is not the
/// Hive, never what the thread goes on with, never out of an Isolated VM.
#[test]
fn a_projects_hive_sets_where_its_projects_threads_run() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    report(&mut w, &mac, true, vec![]).unwrap();
    let launch = w.project("Launch");
    let first = w.hive(&launch);
    let worker = w.thread(Some(&launch), "Worker");
    // A member's discussion in the project is with its Hive: the Hive,
    // rotated, that started none of its threads.
    let rotated = w.discussion(&launch, "Hive, rotated");
    assert_ne!(rotated, first);
    assert_eq!(w.store.find::<Thread>(rotated.as_str()).unwrap().unwrap().role, Some(w.project_role(&launch, ProjectRole::Hive)));
    let row = |w: &World, t: &ThreadId| w.store.find::<Thread>(t.as_str()).unwrap().unwrap();
    assert!(row(&w, &worker).parent.is_none(), "the premise: under no thread");
    let to = |t: &ThreadId, at: &str| Command::ThreadSetTarget(ThreadSetTarget { thread: t.clone(), target: Some(target(at.to_owned())), continue_with: None });

    // The Hive, rotated: moves a thread the Hive before it started.
    w.ok(World::agent(&rotated), to(&worker, &format!("node:{mac}")));
    assert_eq!(row(&w, &worker).target, Some(target(format!("node:{mac}"))));
    w.ok(World::agent(&first), to(&worker, &format!("vm:{mac}")));
    w.ok(World::agent(&rotated), to(&worker, &format!("vm:{mac}")));

    // A Hive whose role only reads: held as a worker, never moves another
    // thread; once it writes again, it does.
    let hive_role = w.project_role(&launch, ProjectRole::Hive);
    let reads_only = |on: bool| Command::RoleUpdate(serde_json::from_value(serde_json::json!({ "role": hive_role, "reads_only": on })).unwrap());
    w.ok(w.member(), to(&worker, &format!("node:{mac}")));
    w.ok(w.member(), reads_only(true));
    let refused = w.refused(World::agent(&rotated), to(&worker, &format!("vm:{mac}")));
    assert!(matches!(refused, Rejected::NotAllowed { .. }) && refused.to_string().contains("for itself and the threads under it"), "{refused:?}");
    assert_eq!(row(&w, &worker).target, Some(target(format!("node:{mac}"))), "unmoved");
    w.ok(w.member(), reads_only(false));
    assert!(matches!(w.ok(World::agent(&rotated), to(&worker, &format!("vm:{mac}"))).output, Output::Done));
    assert_eq!(row(&w, &worker).target, Some(target(format!("vm:{mac}"))));

    // A sibling that is not the Hive: never.
    let sibling = w.thread(Some(&launch), "Sibling");
    w.ok(w.member(), to(&worker, &format!("node:{mac}")));
    let refused = w.refused(World::agent(&sibling), to(&worker, &format!("vm:{mac}")));
    assert!(refused.to_string().contains("for itself and the threads under it"), "{refused}");

    // Another project's Hive, or a thread in no project: never.
    let other = w.project("Other");
    let other_hive = w.hive(&other);
    let _ = w.refused(World::agent(&other_hive), to(&worker, &format!("vm:{mac}")));
    let outside = w.thread(None, "Outside");
    let refused = w.refused(World::agent(&rotated), to(&outside, &format!("node:{mac}")));
    assert!(refused.to_string().contains("for itself and the threads under it"), "{refused}");
    assert_eq!(row(&w, &outside).target, None);
    assert_eq!(row(&w, &worker).target, Some(target(format!("node:{mac}"))), "none of them moved it");

    // What it goes on with is the thread's own to say.
    let refused = w.refused(World::agent(&rotated), Command::ThreadSetTarget(ThreadSetTarget { thread: worker.clone(), target: Some(target(format!("vm:{mac}"))), continue_with: Some("Go on".into()) }));
    assert!(refused.to_string().contains("only a thread moving itself"), "{refused}");

    // Out of an Isolated VM: the member's alone, the Hive's neither.
    w.ok(w.member(), to(&worker, &format!("vm:{mac}")));
    let refused = w.refused(World::agent(&rotated), to(&worker, &format!("node:{mac}")));
    assert!(refused.to_string().contains("cannot move out or start tasks outside an Isolated VM"), "{refused}");
    assert_eq!(row(&w, &worker).target, Some(target(format!("vm:{mac}"))));
}

/// Thread Mobility Slice 2: a thread that has run on a node moves to
/// another machine, its VM, or a cloud sandbox of its own, with what it
/// carries. Its own node (directly or in its VM) keeps it there. Where it
/// lives, and the place it counts against, change only as the hub places
/// its next turn: a running turn ends where it began, and a target cleared
/// or set back before the next turn leaves it where it was.
#[test]
fn a_thread_that_runs_on_a_node_moves_to_another_as_its_next_turn_is_placed() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    let vps = pair(&mut w, "Hetzner CPX41", 2);
    report(&mut w, &mac, true, vec![]).unwrap();
    let place_of = |w: &World, node: &NodeId| w.store.all::<Place>().unwrap().into_iter().find(|p| p.node.as_ref() == Some(node)).map(|p| p.id);
    let (mac_place, vps_place) = (place_of(&w, &mac), place_of(&w, &vps));
    assert!(mac_place.is_some() && vps_place.is_some() && mac_place != vps_place);
    let t = w.thread(None, "Usage rollups");
    let row = |w: &World| w.store.find::<Thread>(t.as_str()).unwrap().unwrap();
    let wanted = |w: &mut World| {
        w.hub(Command::HubTurnWanted(TurnWanted { thread: t.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
        assert_eq!(w.store.find::<Thread>(t.as_str()).unwrap().unwrap().state, ThreadState::Running);
    };
    let started = |w: &mut World, on: NodeId| {
        let turn = w.store.find::<Thread>(t.as_str()).unwrap().unwrap().turn.unwrap();
        w.hub(Command::HubTurnStarted(TurnStart { thread: t.clone(), turn, node: Some(on), harness: None, model: None, after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false, node_begun: false })).unwrap();
    };
    let end = |w: &mut World| {
        w.hub(Command::HubTurnEnded(OnThread { thread: t.clone() })).unwrap();
    };
    wanted(&mut w);
    started(&mut w, mac.clone());
    assert_eq!((row(&w).node, row(&w).place), (Some(mac.clone()), mac_place.clone()));
    let to = |target: Option<String>| Command::ThreadSetTarget(ThreadSetTarget { thread: t.clone(), target: target.map(|t| t.parse().unwrap()), continue_with: None });
    // Its own machine, directly or in its VM: it stays.
    w.ok(w.member(), to(Some(format!("vm:{mac}"))));
    w.ok(w.member(), to(Some(format!("node:{mac}"))));
    // Another machine, while its turn runs: the turn ends on the Mac.
    w.ok(w.member(), to(Some(format!("node:{vps}"))));
    assert_eq!(row(&w).node, Some(mac.clone()), "a running turn ends where it began");
    end(&mut w);
    assert_eq!((row(&w).node, row(&w).place), (Some(mac.clone()), mac_place.clone()), "nothing moves until the next turn is placed");
    // Its next turn is let in at the VPS's place, and runs there.
    wanted(&mut w);
    assert_eq!(row(&w).place, vps_place.clone(), "admitted at the machine it moves to, never the one it leaves");
    started(&mut w, vps.clone());
    assert_eq!((row(&w).node, row(&w).place), (Some(vps.clone()), vps_place.clone()));
    end(&mut w);
    // Back to the Mac: A to B to A.
    w.ok(w.member(), to(Some(format!("node:{mac}"))));
    wanted(&mut w);
    started(&mut w, mac.clone());
    assert_eq!((row(&w).node, row(&w).place), (Some(mac.clone()), mac_place.clone()), "A to B to A");
    end(&mut w);
    w.ok(w.member(), to(None));
    assert_eq!(row(&w).node, Some(mac), "clearing its own target keeps it where it lives");
}

/// Review 1 P2-1: a target set while the thread is idle and then cleared or
/// set back before its next turn moves nothing. The record keeps it on its
/// machine and at that machine's place, as the hub does, so its next turn
/// is let in, placed and counted there. Its project's sandbox target, which
/// it inherits, never strands it.
#[test]
fn a_target_set_and_cleared_or_set_back_before_the_next_turn_moves_nothing() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    let vps = pair(&mut w, "Hetzner CPX41", 2);
    report(&mut w, &mac, true, vec![]).unwrap();
    let place_of = |w: &World, node: &NodeId| w.store.all::<Place>().unwrap().into_iter().find(|p| p.node.as_ref() == Some(node)).map(|p| p.id);
    let mac_place = place_of(&w, &mac);
    let t = w.thread(None, "Idle on the Mac");
    let row = |w: &World| w.store.find::<Thread>(t.as_str()).unwrap().unwrap();
    let to = |target: Option<String>| Command::ThreadSetTarget(ThreadSetTarget { thread: t.clone(), target: target.map(|t| t.parse().unwrap()), continue_with: None });
    let wanted = |w: &mut World| {
        w.hub(Command::HubTurnWanted(TurnWanted { thread: t.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    };
    wanted(&mut w);
    let turn = row(&w).turn.unwrap();
    w.hub(Command::HubTurnStarted(TurnStart { thread: t.clone(), turn, node: Some(mac.clone()), harness: None, model: None, after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false, node_begun: false })).unwrap();
    w.hub(Command::HubTurnEnded(OnThread { thread: t.clone() })).unwrap();
    for back in [None, Some(format!("node:{mac}"))] {
        // Idle: set to the VPS, then cleared, or set back to the Mac.
        w.ok(w.member(), to(Some(format!("node:{vps}"))));
        assert_eq!((row(&w).node, row(&w).place), (Some(mac.clone()), mac_place.clone()), "nothing moves while it is idle");
        w.ok(w.member(), to(back.clone()));
        wanted(&mut w);
        let now = row(&w);
        assert_eq!((now.state, now.node.clone(), now.place.clone(), now.turn_in_sandbox), (ThreadState::Running, Some(mac.clone()), mac_place.clone(), false), "{back:?}: let in on the Mac, at its place");
        let turn = now.turn.unwrap();
        w.hub(Command::HubTurnStarted(TurnStart { thread: t.clone(), turn, node: Some(mac.clone()), harness: None, model: None, after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false, node_begun: false })).unwrap();
        assert_eq!(row(&w).place, mac_place.clone());
        w.hub(Command::HubTurnEnded(OnThread { thread: t.clone() })).unwrap();
    }
}

/// Thread Mobility Slice 2: a thread moving itself says what it goes on
/// with there (`continue_with`), queued from itself once the move is set,
/// so its next turn runs where it moved with those words. Never queued for
/// a move that is refused, never dropped when it is there already, never
/// said by anyone but the thread itself, and never over its cap.
#[test]
fn a_thread_moving_itself_goes_on_with_what_it_said_and_only_then() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    let vps = pair(&mut w, "Hetzner CPX41", 2);
    report(&mut w, &mac, true, vec![]).unwrap();
    let t = w.thread(None, "Jumper");
    let queued = |w: &World| w.store.find::<Thread>(t.as_str()).unwrap().unwrap().queued.iter().map(|m| (m.text.clone(), m.by.clone())).collect::<Vec<_>>();
    let jump = |target: Option<String>, said: &str| Command::ThreadSetTarget(ThreadSetTarget { thread: t.clone(), target: target.map(|t| t.parse().unwrap()), continue_with: Some(said.into()) });
    // The member says nothing for it: refused, nothing set.
    let refused = w.refused(w.member(), jump(Some(format!("node:{vps}")), "go on"));
    assert!(refused.to_string().contains("only a thread moving itself"), "{refused}");
    assert_eq!(w.store.find::<Thread>(t.as_str()).unwrap().unwrap().target, None);
    // A target that does not exist: refused, nothing queued.
    let gone: NodeId = "nod_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap();
    w.refused(World::agent(&t), jump(Some(format!("node:{gone}")), "go on"));
    assert!(queued(&w).is_empty(), "never queued for a refused move");
    // Over its cap: refused, nothing set or queued.
    let long = "x".repeat(pill_proto::targets::CONTINUE_WITH_MOST + 1);
    w.refused(World::agent(&t), jump(Some(format!("node:{vps}")), &long));
    assert!(queued(&w).is_empty());
    // Moved, and what it goes on with queued from itself; blank says nothing.
    w.ok(World::agent(&t), jump(Some(format!("node:{vps}")), "  carry on with the migration  "));
    assert_eq!(queued(&w), vec![("carry on with the migration".to_owned(), Actor::Thread { thread: t.clone() })]);
    w.ok(World::agent(&t), jump(Some(format!("node:{mac}")), "   "));
    assert_eq!(queued(&w).len(), 1, "blank: nothing more queued");
    // There already: still queued, never dropped unsaid.
    w.ok(World::agent(&t), jump(Some(format!("node:{mac}")), "and the tests"));
    assert_eq!(queued(&w).len(), 2);
    assert_eq!(w.store.find::<Thread>(t.as_str()).unwrap().unwrap().target, Some(target(format!("node:{mac}"))));
}

/// An isolated thread never takes itself out of isolation: not to its
/// machine, and not by clearing its own target to a wider one.
#[test]
fn a_thread_never_takes_itself_out_of_its_vm() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    report(&mut w, &mac, true, vec![]).unwrap();
    let t = w.thread(None, "Sealed work");
    let to = |target: Option<String>| Command::ThreadSetTarget(ThreadSetTarget { thread: t.clone(), target: target.map(|t| t.parse().unwrap()), continue_with: None });
    w.ok(w.member(), to(Some(format!("vm:{mac}"))));
    for out in [to(Some(format!("node:{mac}"))), to(None)] {
        let refused = w.refused(World::agent(&t), out);
        assert!(refused.to_string().contains("cannot move out or start tasks outside an Isolated VM"), "{refused}");
        assert!(refused.to_string().contains("ask your project's Hive"), "{refused}");
    }
    // Into isolation, and the member out of it, are fine.
    w.ok(w.member(), to(Some(format!("node:{mac}"))));
    w.ok(World::agent(&t), to(Some(format!("vm:{mac}"))));
}

/// Where a project's threads run and a VM's stop are always asked of the
/// member, even from a turn on the member's own message: a project's
/// thread would otherwise take its whole project out of isolation, and a
/// thread outside any project could stop another thread's VM.
#[test]
fn a_thread_asks_the_member_to_set_a_projects_target_or_stop_a_vm() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    report(&mut w, &mac, true, vec![]).unwrap();
    let launch = w.project("Spring launch");
    w.ok(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: launch.clone(), target: Some(target(format!("vm:{mac}"))) }));
    // A thread of the project, on a turn on the member's own message.
    let talk = w.discussion(&launch, "Release notes");
    w.hub(Command::HubSteerFolded(SteerFolded::plain(talk.clone(), "Run it faster".into(), Actor::Hub, Vec::new(), None))).unwrap();
    w.ok(Actor::Hub, Command::HubTurnWanted(TurnWanted { thread: talk.clone(), person_waiting: true, move_up_only_if_queued: false }));
    let asked = w.ok(World::agent(&talk), Command::ProjectSetTarget(ProjectSetTarget { project: launch.clone(), target: Some(target(format!("node:{mac}"))) }));
    assert!(matches!(asked.output, Output::Raised { .. }), "{:?}", asked.output);
    assert_eq!(w.store.find::<Project>(launch.as_str()).unwrap().unwrap().target, Some(target(format!("vm:{mac}"))), "asked, not applied");
    let Output::Raised { ask } = &asked.output else { unreachable!() };
    assert_eq!(ask.title, "Change where Spring launch runs");

    // A thread outside any project, on a turn on the member's own message,
    // asks to stop another thread's VM.
    let other = w.thread(None, "Someone else's work");
    let other_id: ThreadId = other.clone();
    report(&mut w, &mac, true, vec![vm("vm-1", Some(&other_id), VmState::Running)]).unwrap();
    let assistant = w.thread(None, "Assistant");
    w.hub(Command::HubSteerFolded(SteerFolded::plain(assistant.clone(), "Tidy up the machine".into(), Actor::Hub, Vec::new(), None))).unwrap();
    w.ok(Actor::Hub, Command::HubTurnWanted(TurnWanted { thread: assistant.clone(), person_waiting: true, move_up_only_if_queued: false }));
    let asked = w.ok(World::agent(&assistant), Command::NodeVmStop(NodeVmStop { node: mac.clone(), vm: "vm-1".into() }));
    assert!(matches!(asked.output, Output::Raised { .. }), "{:?}", asked.output);
    assert!(events_of(&asked.events, EventKind::NodeVmStopAsked).is_empty(), "asked, not stopped");
    let Output::Raised { ask } = &asked.output else { unreachable!() };
    assert_eq!(ask.title, "Stop the VM for VM vm-1 on MacBook Pro");
}

/// A helper of a thread that runs isolated runs where it does, never on
/// the machine directly.
#[test]
fn a_helper_of_an_isolated_thread_runs_isolated() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    report(&mut w, &mac, true, vec![]).unwrap();
    let parent = w.thread(None, "Sealed work");
    w.ok(w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: parent.clone(), target: Some(target(format!("vm:{mac}"))), continue_with: None }));
    w.hub(Command::HubTurnWanted(TurnWanted { thread: parent.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    let helper: ThreadId = made(
        &w.hub(Command::HubHelperWanted(HelperWanted { id: None, parent: parent.clone(), title: "The review".into(), role: None, role_name: None, harness: None, model: None, item: None, no_queue: false, wait_mode: None, caller_in_vm: None, caller_node: None }))
            .unwrap(),
    );
    assert_eq!(w.store.find::<Thread>(helper.as_str()).unwrap().unwrap().target, Some(target(format!("vm:{mac}"))));
    // Isolated by where new runs start, its helper is pinned there too.
    let ws_parent = w.thread(None, "Default work");
    w.ok(w.member(), set_default(Some(target(format!("vm:{mac}")))));
    w.hub(Command::HubTurnWanted(TurnWanted { thread: ws_parent.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    let want = |title: &str| Command::HubHelperWanted(HelperWanted { id: None, parent: ws_parent.clone(), title: title.into(), role: None, role_name: None, harness: None, model: None, item: None, no_queue: false, wait_mode: None, caller_in_vm: None, caller_node: None });
    let pinned: ThreadId = made(&w.hub(want("Pinned")).unwrap());
    assert_eq!(w.store.find::<Thread>(pinned.as_str()).unwrap().unwrap().target, Some(target(format!("vm:{mac}"))));
    // Directly on the machine: a helper of a thread that is not isolated
    // takes no target of its own.
    w.ok(w.member(), set_default(Some(target(format!("node:{mac}")))));
    let plain: ThreadId = made(&w.hub(want("Plain")).unwrap());
    assert_eq!(w.store.find::<Thread>(plain.as_str()).unwrap().unwrap().target, None);
}

/// A thread that runs isolated never starts a thread that runs directly on
/// a machine: one named so is refused, and one that names none runs where
/// its starter does.
#[test]
fn an_isolated_thread_never_starts_one_on_the_machine() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    report(&mut w, &mac, true, vec![]).unwrap();
    let starter = w.thread(None, "Sealed work");
    w.ok(w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: starter.clone(), target: Some(target(format!("vm:{mac}"))), continue_with: None }));
    let mut direct = new_thread(None, "On the machine");
    direct.target = Some(target(format!("node:{mac}")));
    let refused = w.refused(World::agent(&starter), Command::ThreadCreate(direct));
    assert!(refused.to_string().contains("cannot move out or start tasks outside an Isolated VM"), "{refused}");
    // Naming none, it runs where its starter does.
    let child: ThreadId = made(&w.ok(World::agent(&starter), Command::ThreadCreate(new_thread(None, "Under it"))));
    assert_eq!(w.store.find::<Thread>(child.as_str()).unwrap().unwrap().target, Some(target(format!("vm:{mac}"))));
    // Naming another isolated target is fine.
    let mut vm_named = new_thread(None, "In the VM");
    vm_named.target = Some(target(format!("vm:{mac}")));
    w.ok(World::agent(&starter), Command::ThreadCreate(vm_named));
    // A thread that is not isolated starts what it likes, and the member too.
    let open = w.thread(None, "Open work");
    let mut direct = new_thread(None, "On the machine");
    direct.target = Some(target(format!("node:{mac}")));
    w.ok(World::agent(&open), Command::ThreadCreate(direct.clone()));
    w.ok(w.member(), Command::ThreadCreate(direct));
}

fn caps(node: &NodeId, memory_mb: Option<u32>, max_vms: Option<u32>, cpus: Option<u32>) -> Command {
    Command::NodeVmConfigure(NodeVmConfigure { node: node.clone(), enabled: None, idle_sleep_ms: None, memory_mb, max_vms, cpus, network: None })
}

/// A node says its machine has 64 GB and 12 CPUs. Ten VMs of 8 GB (80 GB)
/// are refused with the machine's memory and what was asked; six of 8 GB
/// (48 GB, all but the quarter it keeps) are taken. A CPU cap past the
/// machine is refused the same way.
#[test]
fn a_nodes_vm_caps_are_held_to_its_machine() {
    let mut w = World::new();
    let mac = pair(&mut w, "Mac Studio", 7);
    // Before it says what it has, only the ranges hold.
    w.ok(w.member(), caps(&mac, Some(8192), Some(10), Some(1)));
    w.ok(w.member(), caps(&mac, Some(2048), Some(2), Some(2)));
    w.hub(Command::HubNodeReported(NodeReported { node: mac.clone(), os: "macOS 27".into(), sandbox: None, capacity: Some(HostCapacity { total_ram_mb: 64 * 1024, total_cpus: 12 }), threads_dir: None, home: None })).unwrap();
    assert_eq!(node(&w, &mac).capacity, Some(HostCapacity { total_ram_mb: 65_536, total_cpus: 12 }));

    let refused = w.refused(w.member(), caps(&mac, Some(8192), Some(10), Some(1))).to_string();
    assert!(refused.contains("Mac Studio") && refused.contains("64 GB") && refused.contains("10 VMs of 8 GB") && refused.contains("80 GB"), "{refused}");
    assert_eq!(node(&w, &mac).vm.max_vms, 2, "nothing changed");
    let big = w.refused(w.member(), caps(&mac, Some(65_536), Some(1), None)).to_string();
    assert!(big.contains("at most 48 GB"), "{big}");
    let cpus = w.refused(w.member(), caps(&mac, None, Some(1), Some(12))).to_string();
    assert!(cpus.contains("12 CPUs") && cpus.contains("at most 11"), "{cpus}");

    let applied = w.ok(w.member(), caps(&mac, Some(8192), Some(6), Some(1)));
    let set = events_of(&applied.events, EventKind::NodeVmSet);
    assert_eq!((set[0].detail["max_vms"].as_u64(), set[0].detail["cpus"].as_u64(), set[0].detail["memory_mb"].as_u64()), (Some(6), Some(1), Some(8192)));
    assert_eq!((node(&w, &mac).vm.max_vms, node(&w, &mac).vm.memory_mb), (6, 8192));
    // Its idle time alone is never refused for its caps.
    w.ok(w.member(), configure(&mac, None, Some(15 * 60_000), None));
    // A node that says again keeps what it said; one that says nothing of
    // its machine keeps what it said before.
    w.hub(Command::HubNodeReported(NodeReported { node: mac.clone(), os: "macOS 27".into(), sandbox: None, capacity: None, threads_dir: None, home: None })).ok();
    assert_eq!(node(&w, &mac).capacity.map(|c| c.total_cpus), Some(12));
}

/// A 4-CPU machine gives VMs 3 CPUs: the default 2 VMs of 2 CPUs would need
/// 4. Caps left at their defaults are fitted to it when it says what it is,
/// so changing only the memory, or turning the VM on, is not refused; caps
/// the member sets are held as set.
#[test]
fn default_caps_fit_a_small_machine_and_set_ones_are_held() {
    let mut w = World::new();
    let mini = pair(&mut w, "Mac mini", 8);
    let said = NodeReported { node: mini.clone(), os: "macOS 27".into(), sandbox: None, capacity: Some(HostCapacity { total_ram_mb: 16_384, total_cpus: 4 }), threads_dir: None, home: None };
    let fitted = w.hub(Command::HubNodeReported(said.clone())).unwrap();
    assert_eq!((node(&w, &mini).vm.max_vms, node(&w, &mini).vm.cpus), (1, 2), "fitted when it said what it is");
    // The fitted caps are told, so the hub sends the node its settings.
    let set = events_of(&fitted.events, EventKind::NodeVmSet);
    assert_eq!(set.len(), 1, "{:?}", fitted.events);
    assert_eq!((set[0].detail["max_vms"].as_u64(), set[0].detail["cpus"].as_u64(), set[0].detail["fitted"].as_bool()), (Some(1), Some(2), Some(true)));
    // Said again, nothing changes and nothing is told.
    assert!(w.hub(Command::HubNodeReported(said)).map_or(true, |again| events_of(&again.events, EventKind::NodeVmSet).is_empty()));
    w.ok(w.member(), caps(&mini, Some(4096), None, None));
    w.ok(w.member(), configure(&mini, Some(false), None, None));
    w.ok(w.member(), configure(&mini, Some(true), None, None));
    let refused = w.refused(w.member(), caps(&mini, None, Some(2), Some(2))).to_string();
    assert!(refused.contains("Mac mini's Isolated VM cannot be set so") && refused.contains("2 VMs of 2 CPUs"), "{refused}");
    // One with 1.8 GB to give VMs starts them on 1 GB, never on a default it cannot give; a cap set alone, or turned on
    // again, is not refused for the memory no one chose, and 2 GB asked for is.
    let laptop = pair(&mut w, "Old laptop", 10);
    let fitted = w.hub(Command::HubNodeReported(NodeReported { node: laptop.clone(), os: "Linux".into(), sandbox: None, capacity: Some(HostCapacity { total_ram_mb: 5940, total_cpus: 4 }), threads_dir: None, home: None })).unwrap();
    let vm = node(&w, &laptop).vm;
    assert_eq!((vm.max_vms, vm.memory_mb, vm.cpus), (1, 1024, 2));
    assert!(vm.fits(node(&w, &laptop).capacity.as_ref()).is_ok());
    let set = events_of(&fitted.events, EventKind::NodeVmSet);
    assert_eq!((set[0].detail["memory_mb"].as_u64(), set[0].detail["fitted"].as_bool()), (Some(1024), Some(true)));
    w.ok(w.member(), caps(&laptop, None, None, Some(1)));
    w.ok(w.member(), configure(&laptop, Some(false), None, None));
    w.ok(w.member(), configure(&laptop, Some(true), None, None));
    let refused = w.refused(w.member(), caps(&laptop, Some(2048), None, None)).to_string();
    assert!(refused.contains("Old laptop's Isolated VM cannot be set so"), "{refused}");
    assert_eq!(node(&w, &laptop).vm.memory_mb, 1024);
    // A machine with no memory to give says so plainly.
    let tiny = pair(&mut w, "Pi", 9);
    w.hub(Command::HubNodeReported(NodeReported { node: tiny.clone(), os: "Linux".into(), sandbox: None, capacity: Some(HostCapacity { total_ram_mb: 4096, total_cpus: 4 }), threads_dir: None, home: None })).unwrap();
    let refused = w.refused(w.member(), caps(&tiny, Some(1024), None, None)).to_string();
    assert!(refused.contains("has none to give an Isolated VM") && !refused.contains("at most 0 MB"), "{refused}");
}

// ------------------------------------------------------- a VM's network

const OFF: VmNetwork = VmNetwork { on: false, lan: true, tailnet: false };
const NO_LAN: VmNetwork = VmNetwork { on: true, lan: false, tailnet: false };
const TAILNET: VmNetwork = VmNetwork { on: true, lan: true, tailnet: true };

fn set_network(t: &ThreadId, network: Option<VmNetwork>) -> Command {
    Command::ThreadSetVmNetwork(ThreadSetVmNetwork { thread: t.clone(), network })
}

fn project_network(p: &ProjectId, network: Option<VmNetwork>) -> Command {
    Command::ProjectSetVmNetwork(ProjectSetVmNetwork { project: p.clone(), network })
}

fn network_of(w: &World, t: &ThreadId) -> Option<VmNetwork> {
    w.store.find::<Thread>(t.as_str()).unwrap().unwrap().vm_network
}

/// A node's VMs are on the network by default, with the LAN and without
/// the tailnet; the member changes it with the rest of its VM, and a row
/// from before networking reads as the default.
#[test]
fn a_nodes_vms_reach_the_network_by_default_and_the_member_sets_it() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    assert_eq!(node(&w, &mac).vm.network, VmNetwork { on: true, lan: true, tailnet: false });
    let set = |network| Command::NodeVmConfigure(NodeVmConfigure { node: mac.clone(), enabled: None, idle_sleep_ms: None, memory_mb: None, max_vms: None, cpus: None, network: Some(network) });
    let applied = w.ok(w.member(), set(TAILNET));
    assert_eq!(events_of(&applied.events, EventKind::NodeVmSet)[0].detail["network"]["tailnet"], true);
    assert_eq!(node(&w, &mac).vm.network, TAILNET);
    assert!(matches!(w.ok(w.member(), set(TAILNET)).output, Output::Skipped { .. }));
    // Left out, it stays.
    w.ok(w.member(), configure(&mac, None, Some(15 * 60_000), None));
    assert_eq!(node(&w, &mac).vm.network, TAILNET);
    // A thread's call is asked of the member, with the network in words.
    let t = w.thread(None, "An agent");
    let asked = w.ok(World::agent(&t), set(VmNetwork::default()));
    let Output::Raised { ask } = &asked.output else { panic!("{:?}", asked.output) };
    let words = serde_json::to_string(ask).unwrap();
    assert!(words.contains("Network: Internet, LAN and tailnet") && words.contains("Network: Internet and LAN"), "{words}");
    assert_eq!(node(&w, &mac).vm.network, TAILNET, "asked, not applied");
}

/// A thread narrows its own VM's network, and the threads' under it:
/// off, or the LAN kept out. Never another thread's.
#[test]
fn a_thread_narrows_its_own_network_and_the_threads_under_it() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    w.ok(w.member(), set_default(Some(target(format!("node:{mac}")))));
    let parent = w.thread(None, "Parent");
    let other = w.thread(None, "Someone else");
    let mut helper = new_thread(None, "Helper");
    helper.parent = Some(ThreadParent { thread: parent.clone(), parent_as: ParentAs::Helper });
    let helper: ThreadId = made(&w.ok(World::agent(&parent), Command::ThreadCreate(helper)));
    assert_eq!(network_of(&w, &helper), None, "nothing to inherit yet");
    // The LAN out, then off altogether.
    let set = w.ok(World::agent(&parent), set_network(&parent, Some(NO_LAN)));
    assert_eq!(events_of(&set.events, EventKind::ThreadVmNetworkSet)[0].detail["network"]["lan"], false);
    assert_eq!(network_of(&w, &parent), Some(NO_LAN));
    w.ok(World::agent(&parent), set_network(&parent, Some(OFF)));
    assert_eq!(network_of(&w, &parent), Some(OFF));
    // The thread under it, too.
    w.ok(World::agent(&parent), set_network(&helper, Some(NO_LAN)));
    w.ok(World::agent(&parent), set_network(&helper, Some(OFF)));
    assert_eq!(network_of(&w, &helper), Some(OFF));
    // Another thread's, never.
    let refused = w.refused(World::agent(&parent), set_network(&other, Some(OFF)));
    assert!(refused.to_string().contains("for itself and the threads under it"), "{refused}");
    assert_eq!(network_of(&w, &other), None);
    // A thread kept off the network starts none that is on it: its new
    // threads and its helpers take its setting.
    let child: ThreadId = made(&w.ok(World::agent(&parent), Command::ThreadCreate(new_thread(None, "Under it"))));
    assert_eq!(network_of(&w, &child), Some(OFF));
    w.hub(Command::HubTurnWanted(TurnWanted { thread: parent.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    let wanted: ThreadId = made(
        &w.hub(Command::HubHelperWanted(HelperWanted { id: None, parent: parent.clone(), title: "The review".into(), role: None, role_name: None, harness: None, model: None, item: None, no_queue: false, wait_mode: None, caller_in_vm: None, caller_node: None }))
            .unwrap(),
    );
    assert_eq!(network_of(&w, &wanted), Some(OFF));
}

/// A thread never widens its VM's network: not back on, not the LAN or
/// the tailnet in, not by clearing its own setting to a wider project's.
/// The member does all of it.
#[test]
fn a_thread_never_widens_its_network_and_the_member_does() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let t = w.thread(Some(&launch), "Sealed work");
    let widen = |w: &mut World, to: Option<VmNetwork>| {
        let refused = w.refused(World::agent(&t), set_network(&t, to));
        assert!(matches!(&refused, Rejected::NotAllowed { reason } if reason.contains("never widens its VM's network")), "{to:?}: {refused:?}");
    };
    // Off: on again, in any form, is the member's.
    w.ok(w.member(), set_network(&t, Some(OFF)));
    widen(&mut w, Some(VmNetwork::default()));
    widen(&mut w, Some(NO_LAN));
    widen(&mut w, None);
    // Without the LAN: the LAN or the tailnet in is the member's.
    w.ok(w.member(), set_network(&t, Some(NO_LAN)));
    widen(&mut w, Some(VmNetwork::default()));
    widen(&mut w, Some(VmNetwork { on: true, lan: false, tailnet: true }));
    // The default: the tailnet in is wider.
    w.ok(w.member(), set_network(&t, Some(VmNetwork::default())));
    widen(&mut w, Some(TAILNET));
    // Clearing its own to inherit its project's wider one.
    w.ok(w.member(), project_network(&launch, Some(TAILNET)));
    widen(&mut w, None);
    // Clearing to a project setting no wider than its own is fine.
    w.ok(w.member(), project_network(&launch, Some(NO_LAN)));
    w.ok(World::agent(&t), set_network(&t, None));
    assert_eq!(network_of(&w, &t), None);
    // Equal to what it has: fine, and skipped.
    let same = w.ok(World::agent(&t), set_network(&t, Some(NO_LAN)));
    assert!(matches!(same.output, Output::Done));
    assert!(matches!(w.ok(World::agent(&t), set_network(&t, Some(NO_LAN))).output, Output::Skipped { .. }));
    // The member widens it, and clears it.
    w.ok(w.member(), set_network(&t, Some(TAILNET)));
    w.ok(w.member(), set_network(&t, None));
    assert_eq!(network_of(&w, &t), None);
    // With nothing set anywhere, any setting is a narrowing: the hub
    // narrows it by the node's default.
    let free = w.thread(None, "Free work");
    w.ok(World::agent(&free), set_network(&free, Some(TAILNET)));
    w.ok(World::agent(&free), set_network(&free, Some(OFF)));
    let refused = w.refused(World::agent(&free), set_network(&free, Some(TAILNET)));
    assert!(refused.to_string().contains("never widens"), "{refused}");
}

/// A project's setting is its threads' unless a thread names its own;
/// set by the member, asked of him when a thread calls it.
#[test]
fn a_projects_network_is_inherited_and_a_threads_own_overrides_it() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let t = w.thread(Some(&launch), "Release notes");
    let set = w.ok(w.member(), project_network(&launch, Some(NO_LAN)));
    assert_eq!(events_of(&set.events, EventKind::ProjectVmNetworkSet)[0].detail["network"]["lan"], false);
    assert_eq!(w.store.find::<Project>(launch.as_str()).unwrap().unwrap().vm_network, Some(NO_LAN));
    // Inherited: the thread may only narrow from there.
    let refused = w.refused(World::agent(&t), set_network(&t, Some(VmNetwork::default())));
    assert!(refused.to_string().contains("never widens"), "{refused}");
    w.ok(World::agent(&t), set_network(&t, Some(OFF)));
    // The thread's own wins over its project's: the project may widen, the
    // thread stays off.
    w.ok(w.member(), project_network(&launch, Some(TAILNET)));
    assert_eq!(network_of(&w, &t), Some(OFF));
    let refused = w.refused(World::agent(&t), set_network(&t, Some(NO_LAN)));
    assert!(refused.to_string().contains("never widens"), "{refused}");
    // A new thread of the project, from the member, takes nothing of its
    // own: the project's applies.
    let fresh: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(new_thread(Some(&launch), "Fresh"))));
    assert_eq!(network_of(&w, &fresh), None);
    // A thread asks the member to change its project's.
    let talk = w.discussion(&launch, "Release talk");
    let asked = w.ok(World::agent(&talk), project_network(&launch, Some(OFF)));
    let Output::Raised { ask } = &asked.output else { panic!("{:?}", asked.output) };
    assert_eq!(ask.title, "Change the network of Spring launch's VMs");
    assert_eq!(w.store.find::<Project>(launch.as_str()).unwrap().unwrap().vm_network, Some(TAILNET), "asked, not applied");
    // Unchanged: skipped.
    assert!(matches!(w.ok(w.member(), project_network(&launch, Some(TAILNET))).output, Output::Skipped { .. }));
    w.ok(w.member(), project_network(&launch, None));
    assert_eq!(w.store.find::<Project>(launch.as_str()).unwrap().unwrap().vm_network, None);
}

/// Set to what it is already, nothing changes and no event is written.
#[test]
fn an_unchanged_network_is_skipped() {
    let mut w = World::new();
    let t = w.thread(None, "Usage rollups");
    assert!(matches!(w.ok(w.member(), set_network(&t, None)).output, Output::Skipped { .. }));
    w.ok(w.member(), set_network(&t, Some(NO_LAN)));
    let again = w.ok(World::agent(&t), set_network(&t, Some(NO_LAN)));
    assert!(matches!(again.output, Output::Skipped { .. }));
    assert!(events_of(&again.events, EventKind::ThreadVmNetworkSet).is_empty());
    let p = w.project("Spring launch");
    assert!(matches!(w.ok(w.member(), project_network(&p, None)).output, Output::Skipped { .. }));
}

/// Review 2 P2-C (`#6891`): no agent takes a thread out of isolation by
/// moving it, as `thread.set_target` holds it: not into a project pinned
/// to the machine itself, nor out to Home where runs start on it. Into
/// one that still isolates it, it moves; the member moves it anywhere.
#[test]
fn a_thread_that_runs_isolated_is_not_moved_out_of_isolation() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    report(&mut w, &mac, true, Vec::new()).unwrap();
    w.ok(w.member(), set_default(Some(target(format!("vm:{mac}")))));
    let lab = w.project("Lab");
    w.ok(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: lab.clone(), target: Some(target(format!("node:{mac}"))) }));
    let iso = w.project("Isolated work");
    w.ok(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: iso.clone(), target: Some(target(format!("vm:{mac}"))) }));
    let moved = |thread: &ThreadId, to: Option<&ProjectId>| Command::ThreadMove(ThreadMove { thread: thread.clone(), project: to.cloned() });
    let project_of = |w: &World, thread: &ThreadId| w.store.find::<Thread>(thread.as_str()).unwrap().unwrap().project;

    // A Home thread runs in the Mac's VM, where runs start: it takes
    // neither itself nor its helper into Lab, which runs on the Mac.
    let home = w.thread(None, "Errands");
    let errand: ThreadId = made(&w.ok(World::agent(&home), Command::ThreadCreate(new_thread(None, "An errand"))));
    for thread in [&home, &errand] {
        let refused = w.refused(World::agent(&home), moved(thread, Some(&lab)));
        assert!(matches!(refused, Rejected::NotAllowed { .. }) && refused.to_string().to_lowercase().contains("isolated"), "{refused:?}");
        assert_eq!(project_of(&w, thread), None);
    }
    // Into a project that isolates it too, it moves.
    w.ok(World::agent(&home), moved(&errand, Some(&iso)));
    assert_eq!(project_of(&w, &errand), Some(iso.clone()));

    // Runs start on the Mac itself now: a discussion isolated by its
    // project is not moved out to Home, nor into Lab, by a thread outside
    // projects; it still moves into another that isolates it.
    w.ok(w.member(), set_default(Some(target(format!("node:{mac}")))));
    let talk = w.discussion(&iso, "A side talk");
    for to in [None, Some(&lab)] {
        let refused = w.refused(World::agent(&home), moved(&talk, to));
        assert!(matches!(refused, Rejected::NotAllowed { .. }) && refused.to_string().to_lowercase().contains("isolated"), "{to:?}: {refused:?}");
        assert_eq!(project_of(&w, &talk), Some(iso.clone()), "{to:?}");
    }
    let also = w.project("Also isolated");
    w.ok(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: also.clone(), target: Some(ExecTarget::Vm { node: mac.clone() }) }));
    w.ok(World::agent(&home), moved(&talk, Some(&also)));
    assert_eq!(project_of(&w, &talk), Some(also.clone()));
    // The member moves it anywhere.
    w.ok(w.member(), moved(&talk, None));
    assert_eq!(project_of(&w, &talk), None);
}
