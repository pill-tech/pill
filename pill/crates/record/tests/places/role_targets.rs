//! Where a role's threads run (`Role::target`): between a thread's own
//! target and its project's, set by the member alone (a thread asks), checked
//! against Places as a project's own target is, cleared or trimmed when what
//! it names goes, and never a way out of isolation for a thread that runs
//! isolated, but for the member's own pin honoured by its project's Hive.
//!
//! Run with `cargo test -p pill-record --test places role_targets::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::vm::*;
use pill_proto::*;

fn digest(n: u8) -> String {
    format!("sha256:{}", format!("{n:02x}").repeat(32))
}

fn pair(w: &mut World, name: &str, n: u8) -> NodeId {
    made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: name.into(), public_key: digest(n) })))
}

/// The node's machine runs an Isolated VM, and says so.
fn vm_ready(w: &mut World, node: &NodeId) {
    let report = VmReport { available: true, reason: None, driver: VmDriverKind::VirtualizationFramework, settings: VmSettings::default(), active: Vec::new() };
    w.hub(Command::HubNodeVmReported(NodeVmReported { node: node.clone(), report })).unwrap();
}

fn target(text: String) -> ExecTarget {
    text.parse().unwrap()
}

fn role_row(w: &World, role: &RoleId) -> Role {
    w.store.find::<Role>(role.as_str()).unwrap().unwrap()
}

fn thread_row(w: &World, thread: &ThreadId) -> Thread {
    w.store.find::<Thread>(thread.as_str()).unwrap().unwrap()
}

fn update(role: &RoleId) -> RoleUpdate {
    RoleUpdate {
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
        reads_only: None,
        auto_dispatch: None,
        asks_first: None,
        at_once: None,
        compact: None,
        text: None,
        stuck_if_silent: None,
        target: None,
        clear: Vec::new(),
        context_window: None,
        auto_compact_cold_over: None,
        auto_rotate_over: None,
        prompt_cache_ttl: None,
        speed: None,
        source: None,
    }
}

fn set_role_target(role: &RoleId, to: Option<ExecTarget>) -> Command {
    match to {
        Some(t) => Command::RoleUpdate(RoleUpdate { target: Some(t), ..update(role) }),
        None => Command::RoleUpdate(RoleUpdate { clear: vec![RoleField::Target], ..update(role) }),
    }
}

/// A project's role, made by the member with `target`.
fn project_role(w: &mut World, project: &ProjectId, name: &str, to: Option<ExecTarget>) -> RoleId {
    w.role(name, |r| {
        r.scope = Scope::Project { project: project.clone() };
        r.target = to;
    })
}

/// The target a helper of `parent` is made with: its parent's, where its
/// parent runs isolated; none where it does not.
fn helpers_target(w: &mut World, parent: &ThreadId, title: &str) -> Option<ExecTarget> {
    w.hub(Command::HubTurnWanted(TurnWanted { thread: parent.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    let helper: ThreadId = made(
        &w.hub(Command::HubHelperWanted(HelperWanted { id: None, parent: parent.clone(), title: title.into(), role: None, role_name: None, harness: None, model: None, item: None, no_queue: false, wait_mode: None, caller_in_vm: None, caller_node: None }))
            .unwrap(),
    );
    thread_row(w, &helper).target
}

/// A role's target is where its threads run: before its project's, after a
/// thread's own.
#[test]
fn a_roles_target_sits_between_a_threads_own_and_its_projects() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    vm_ready(&mut w, &mac);
    let lab = w.project("Lab");
    w.ok(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: lab.clone(), target: Some(target(format!("node:{mac}"))) }));
    let tester = project_role(&mut w, &lab, "Tester", Some(target(format!("vm:{mac}"))));
    assert_eq!(role_row(&w, &tester).target, Some(target(format!("vm:{mac}"))));

    // Its thread names no target of its own; it runs isolated by its role,
    // so its helper is held there too.
    let run = w.thread_in(&lab, &tester, "Run the suite");
    assert_eq!(thread_row(&w, &run).target, None);
    assert_eq!(helpers_target(&mut w, &run, "A narrow test"), Some(target(format!("vm:{mac}"))));

    // The workhorse names none: it runs where the project does, on the
    // machine itself, and its helper is not pinned.
    let workhorse = w.project_role(&lab, ProjectRole::Workhorse);
    let build = w.thread_in(&lab, &workhorse, "Build it");
    assert_eq!(helpers_target(&mut w, &build, "A step"), None);

    // A thread's own target wins over its role's.
    w.ok(w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: run.clone(), target: Some(target(format!("node:{mac}"))), continue_with: None }));
    assert_eq!(helpers_target(&mut w, &run, "Another test"), None);

    // The role's target cleared: the project's again.
    w.ok(w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: run.clone(), target: None, continue_with: None }));
    w.ok(w.member(), set_role_target(&tester, None));
    assert_eq!(role_row(&w, &tester).target, None);
    assert_eq!(helpers_target(&mut w, &run, "One more"), None);
}

/// Where a role's threads run is the member's alone: a thread proposes it
/// and the member is asked, in words; a thread's new role with one is
/// refused; set and emptied at once is refused; and it is checked against
/// Places.
#[test]
fn a_roles_target_is_the_members_alone_and_checked() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    vm_ready(&mut w, &mac);
    let lab = w.project("Lab");
    let tester = project_role(&mut w, &lab, "Tester", None);
    let hive = w.hive(&lab);

    // A thread asks; the ask says where it runs now and where it would.
    let ask = w.role_change_asked(&hive, RoleUpdate { target: Some(target(format!("vm:{mac}"))), ..update(&tester) });
    assert!(ask.title.contains("where it runs"), "{}", ask.title);
    let PartSpec::Change { before, after, .. } = &ask.parts[0].spec else { panic!("a change: {:?}", ask.parts[0].spec) };
    assert_eq!((before.as_str(), after.as_str()), ("Where it runs: Workspace default", "Where it runs: The Isolated VM on MacBook Pro"));
    // Emptying it is asked too.
    w.ok(w.member(), set_role_target(&tester, Some(target(format!("vm:{mac}")))));
    w.role_change_asked(&hive, RoleUpdate { clear: vec![RoleField::Target], ..update(&tester) });
    assert_eq!(role_row(&w, &tester).target, Some(target(format!("vm:{mac}"))));

    // A thread's new role that names where it runs is refused.
    let refused = w.refused(
        World::agent(&hive),
        Command::RoleCreate(RoleCreate {
            id: None,
            scope: Scope::Project { project: lab.clone() },
            name: "Pinned".into(),
            model: None,
            harness: None,
            effort: None,
            fallbacks: Vec::new(),
            picks_up: PicksUp::default(),
            may_decide: Vec::new(),
            may_use: MayUse::default(),
            drafts_outward: false,
            reads_only: false,
            auto_dispatch: None,
            asks_first: None,
            at_once: None,
            compact: Compact::default(),
            text: String::new(),
            stuck_if_silent: None,
            target: Some(target(format!("node:{mac}"))),
            context_window: None,
            auto_compact_cold_over: None,
            auto_rotate_over: None,
            prompt_cache_ttl: None,
            speed: None,
            source: None,
        }),
    );
    assert!(matches!(refused, Rejected::MembersOnly { .. }), "{refused:?}");

    // Set and emptied at once.
    let both = Command::RoleUpdate(RoleUpdate { target: Some(target(format!("node:{mac}"))), clear: vec![RoleField::Target], ..update(&tester) });
    assert!(w.refused(w.member(), both).to_string().contains("`target` is both set and emptied"));

    // One Places does not have.
    let gone = target("node:nod_01JD0000000000000000000099".into());
    assert!(matches!(w.refused(w.member(), set_role_target(&tester, Some(gone))), Rejected::Invalid { .. }));
    assert!(w.refused(w.member(), set_role_target(&tester, Some(ExecTarget::SandboxAuto))).to_string().contains("runs threads"));

    // Set again as it is: nothing to change.
    let again = w.ok(w.member(), set_role_target(&tester, Some(target(format!("vm:{mac}")))));
    assert!(events_of(&again.events, EventKind::RoleUpdated).len() <= 1);
    assert_eq!(role_row(&w, &tester).target, Some(target(format!("vm:{mac}"))));
}

/// A role's target that names a sealed compartment's work only where the
/// node's place reaches it, as a project's own target.
#[test]
fn a_roles_node_target_reaches_only_the_work_its_place_reaches() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    w.hub(Command::HubLocalNode(HubLocalNode { node: mac.clone() })).unwrap();
    w.ok(w.member(), Command::WorkspaceSetHubNode(HubSetNode { on: true, name: Some("MacBook Pro".into()) }));
    let vps = pair(&mut w, "Hetzner CPX41", 2);
    let place = w.store.all::<Place>().unwrap().into_iter().find(|p| p.node.as_ref() == Some(&mac)).unwrap();
    let client: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Client".into(), sealed: false })));
    let launch = w.project("Spring launch");
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: launch.clone(), compartment: Some(client.clone()) }));
    let names = Reach { projects: ProjectReach::Compartments { compartments: vec![client.clone()] }, threads: ThreadReach::None, lines: Vec::new(), except: Vec::new() };
    w.ok(w.member(), Command::ReachSet(ReachSet { inherit: false, target: ReachTarget::Place { place: place.id.clone() }, reach: Some(names), force: true }));
    w.ok(w.member(), Command::CompartmentUpdate(CompartmentUpdate { compartment: client.clone(), name: None, sealed: Some(true) }));

    let writer = project_role(&mut w, &launch, "Writer", None);
    w.ok(w.member(), set_role_target(&writer, Some(target(format!("node:{mac}")))));
    let refused = w.refused(w.member(), set_role_target(&writer, Some(target(format!("node:{vps}")))));
    assert!(refused.to_string().contains("does not reach"), "{refused}");
}

/// A role's target that can no longer take a run is kept as the member
/// chose it (fail loudly, ask_01MADF84P7EJ1W4EV8CRV08C9A), as a project's
/// discussion target is: only a list of sandboxes falls back, onto the
/// rest of its own list. A node revoked, a VM turned off or the last
/// provider removed never clears it, whatever its project would fall back
/// to: its threads wait with the reason until the member chooses again.
#[test]
fn a_roles_target_is_kept_when_what_it_names_goes() {
    let mut w = World::new();
    let add = |name: &str| {
        Command::SandboxProviderAdd(SandboxProviderAdd {
            kind: SandboxKind::Custom,
            plugin: format!("/opt/{name}"),
            name: Some(name.into()),
            credential: None,
            fields: Some(SandboxFields::default()),
            capabilities: Some(SandboxCapabilities { endpoint: true, resume: true, isolated: true, closed_inbound: None, endpoint_revoke: false, ..Default::default() }),
            key: None,
            setup_url: None,
            tier: None,
            use_for_heavy_jobs: false,
        })
    };
    w.ok(w.member(), add("Lab Sandbox"));
    w.ok(w.member(), add("Cloud"));
    let ids: Vec<SandboxProviderId> = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers.iter().map(|p| p.id.clone()).collect();
    let (lab, cloud) = (ids[0].clone(), ids[1].clone());
    let mac = pair(&mut w, "MacBook Pro", 1);
    let mini = pair(&mut w, "Mac mini", 3);
    let vps = pair(&mut w, "Hetzner CPX41", 2);
    vm_ready(&mut w, &mac);
    vm_ready(&mut w, &mini);
    let project = w.project("Launch");
    let chained = project_role(&mut w, &project, "Builder", Some(target(format!("sandbox:{lab},{cloud}"))));
    let on_vm = project_role(&mut w, &project, "Tester", Some(target(format!("vm:{mac}"))));
    let on_vps = project_role(&mut w, &project, "Deployer", Some(target(format!("node:{vps}"))));
    // A project that isolates its threads anyway.
    let isolated = w.project("Isolated");
    w.ok(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: isolated.clone(), target: Some(target(format!("vm:{mini}"))) }));
    let runner = project_role(&mut w, &isolated, "Runner", Some(target(format!("vm:{mac}"))));

    // Lab Sandbox removed: the list keeps the one left, alone.
    let removed = w.ok(w.member(), Command::SandboxProviderRemove(OnSandboxProvider { provider: lab.clone() }));
    assert_eq!(role_row(&w, &chained).target, Some(ExecTarget::Sandbox { provider: cloud.clone() }));
    assert!(events_of(&removed.events, EventKind::RoleUpdated).iter().any(|e| e.row.id == chained.as_str()));
    // The last one: its project and the workspace name none, so it would
    // run on a machine directly: kept, never taken out of isolation.
    w.ok(w.member(), Command::SandboxProviderRemove(OnSandboxProvider { provider: cloud.clone() }));
    assert_eq!(role_row(&w, &chained).target, Some(ExecTarget::Sandbox { provider: cloud }));

    // The Mac's VM turned off: both kept, even the role whose project
    // isolates its threads in the Mac mini's VM (never switched silently).
    let off = w.ok(w.member(), Command::NodeVmConfigure(NodeVmConfigure { node: mac.clone(), enabled: Some(false), idle_sleep_ms: None, memory_mb: None, max_vms: None, cpus: None, network: None }));
    assert_eq!(role_row(&w, &runner).target, Some(target(format!("vm:{mac}"))));
    assert_eq!(role_row(&w, &on_vm).target, Some(target(format!("vm:{mac}"))));
    let said = events_of(&off.events, EventKind::RoleUpdated);
    assert!(said.is_empty(), "{said:?}");

    // The node revoked: kept too, a machine of its own as any other.
    let revoked = w.ok(w.member(), Command::NodeRevoke(OnNode { node: vps.clone() }));
    assert_eq!(role_row(&w, &on_vps).target, Some(target(format!("node:{vps}"))));
    let said = events_of(&revoked.events, EventKind::RoleUpdated);
    assert!(said.is_empty(), "{said:?}");
}

/// A role kept on a VM that is gone takes no thread out of isolation: its
/// thread still runs isolated (its helper is pinned there), never on the
/// machine.
#[test]
fn a_role_kept_on_a_gone_vm_never_runs_its_threads_on_the_machine() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    vm_ready(&mut w, &mac);
    let lab = w.project("Lab");
    let tester = project_role(&mut w, &lab, "Tester", Some(target(format!("vm:{mac}"))));
    let run = w.thread_in(&lab, &tester, "Run the suite");
    w.ok(w.member(), Command::NodeVmConfigure(NodeVmConfigure { node: mac.clone(), enabled: Some(false), idle_sleep_ms: None, memory_mb: None, max_vms: None, cpus: None, network: None }));
    assert_eq!(role_row(&w, &tester).target, Some(target(format!("vm:{mac}"))));
    assert_eq!(helpers_target(&mut w, &run, "A narrow test"), Some(target(format!("vm:{mac}"))));
    // Nor does the thread take itself out.
    let refused = w.refused(World::agent(&run), Command::ThreadSetTarget(ThreadSetTarget { thread: run.clone(), target: Some(target(format!("node:{mac}"))), continue_with: None }));
    assert!(refused.to_string().contains("cannot move out or start tasks outside an Isolated VM"), "{refused}");
}

/// A thread that runs isolated by its role never takes itself out: not by
/// its own target, nor by moving.
#[test]
fn a_thread_isolated_by_its_role_never_takes_itself_out() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    vm_ready(&mut w, &mac);
    let lab = w.project("Lab");
    let tester = project_role(&mut w, &lab, "Tester", Some(target(format!("vm:{mac}"))));
    let run = w.thread_in(&lab, &tester, "Run the suite");
    let refused = w.refused(World::agent(&run), Command::ThreadSetTarget(ThreadSetTarget { thread: run.clone(), target: Some(target(format!("node:{mac}"))), continue_with: None }));
    assert!(refused.to_string().contains("cannot move out or start tasks outside an Isolated VM"), "{refused}");
    // Into isolation of its own is fine.
    w.ok(World::agent(&run), Command::ThreadSetTarget(ThreadSetTarget { thread: run.clone(), target: Some(target(format!("vm:{mac}"))), continue_with: None }));

    // A discussion isolated by its project's Hive role is not moved by an
    // agent into a project that runs on the machine: there it would be that
    // project's Hive, which names no place. Into one that isolates it, it
    // moves.
    let hive_role = w.project_role(&lab, ProjectRole::Hive);
    w.ok(w.member(), set_role_target(&hive_role, Some(target(format!("vm:{mac}")))));
    let talk = w.discussion(&lab, "A side talk");
    let home = w.thread(None, "Errands");
    let open = w.project("Open");
    w.ok(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: open.clone(), target: Some(target(format!("node:{mac}"))) }));
    let refused = w.refused(World::agent(&home), Command::ThreadMove(ThreadMove { thread: talk.clone(), project: Some(open.clone()) }));
    assert!(matches!(refused, Rejected::NotAllowed { .. }) && refused.to_string().to_lowercase().contains("isolated"), "{refused:?}");
    assert_eq!(thread_row(&w, &talk).project, Some(lab.clone()));
    let also = w.project("Also isolated");
    w.ok(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: also.clone(), target: Some(target(format!("vm:{mac}"))) }));
    w.ok(World::agent(&home), Command::ThreadMove(ThreadMove { thread: talk.clone(), project: Some(also.clone()) }));
    assert_eq!(thread_row(&w, &talk).project, Some(also));
}

/// A project's Hive inside an Isolated VM keeps a thread it starts in an
/// Isolated VM, even in a role the member pinned to a machine, and names no
/// machine: it asks for that task outside the VM. A role pinned to an
/// Isolated VM needs nothing from its starter.
#[test]
fn an_isolated_vm_hive_keeps_a_role_pinned_to_a_machine_in_its_vm() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    vm_ready(&mut w, &mac);
    let lab = w.project("Lab");
    w.ok(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: lab.clone(), target: Some(target(format!("vm:{mac}"))) }));
    let operator = project_role(&mut w, &lab, "Operator", Some(target(format!("node:{mac}"))));
    let hive = w.hive(&lab);

    // The Hive (in the project's VM) starts the pinned role's thread: it
    // stays in the VM, and so does its helper.
    let ops = w.thread_in(&lab, &operator, "Drive the browser");
    assert_eq!(thread_row(&w, &ops).target, Some(target(format!("vm:{mac}"))));
    assert_eq!(helpers_target(&mut w, &ops, "A click"), Some(target(format!("vm:{mac}"))));

    // Naming the machine itself is refused, with what to do instead.
    let mut named = new_thread(Some(&lab), "Named directly");
    named.role = Some(operator.clone());
    named.target = Some(target(format!("node:{mac}")));
    let refused = w.refused(World::agent(&hive), Command::ThreadCreate(named));
    assert!(refused.to_string().contains("cannot move out or start tasks outside an Isolated VM") && refused.to_string().contains("ask your project's Hive"), "{refused}");

    // A worker in the VM starts nothing on the machine either.
    let workhorse = w.project_role(&lab, ProjectRole::Workhorse);
    let worker = w.thread_in(&lab, &workhorse, "Build it");
    let mut under = new_thread(Some(&lab), "Under the worker");
    under.role = Some(operator.clone());
    let under: ThreadId = made(&w.ok(World::agent(&worker), Command::ThreadCreate(under)));
    assert_eq!(thread_row(&w, &under).target, Some(target(format!("vm:{mac}"))));

    // A role pinned to an Isolated VM needs nothing from its starter.
    let tester = project_role(&mut w, &lab, "Tester", Some(ExecTarget::Vm { node: mac.clone() }));
    let mut isolated = new_thread(Some(&lab), "Isolated anyway");
    isolated.role = Some(tester);
    let isolated: ThreadId = made(&w.ok(World::agent(&worker), Command::ThreadCreate(isolated)));
    assert_eq!(thread_row(&w, &isolated).target, None);
}

/// Only the project's writing Hive itself honours a role pinned to a
/// machine: a helper of the Hive, or a Hive whose role only reads, starts it
/// where it runs itself, isolated.
#[test]
fn a_hive_helper_or_a_reading_hive_keeps_a_pinned_role_isolated() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    vm_ready(&mut w, &mac);
    let lab = w.project("Lab");
    w.ok(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: lab.clone(), target: Some(target(format!("vm:{mac}"))) }));
    let operator = project_role(&mut w, &lab, "Operator", Some(target(format!("node:{mac}"))));
    let hive = w.hive(&lab);
    let hive_role = w.project_role(&lab, ProjectRole::Hive);
    let in_operator = |title: &str| {
        let mut t = new_thread(Some(&lab), title);
        t.role = Some(operator.clone());
        Command::ThreadCreate(t)
    };

    // A helper of the Hive, in the Hive's role.
    w.hub(Command::HubTurnWanted(TurnWanted { thread: hive.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    let helper: ThreadId = made(
        &w.hub(Command::HubHelperWanted(HelperWanted { id: None, parent: hive.clone(), title: "Look around".into(), role: Some(hive_role.clone()), role_name: None, harness: None, model: None, item: None, no_queue: false, wait_mode: None, caller_in_vm: None, caller_node: None }))
            .unwrap(),
    );
    let by_helper: ThreadId = made(&w.ok(World::agent(&helper), in_operator("From the helper")));
    assert_eq!(thread_row(&w, &by_helper).target, Some(target(format!("vm:{mac}"))), "a helper keeps it isolated");

    // A Hive whose role only reads starts only roles that only read: one
    // of those pinned to the machine still runs where the Hive does.
    let looker = w.role("Looker", |r| {
        r.scope = Scope::Project { project: lab.clone() };
        r.reads_only = true;
        r.target = Some(target(format!("node:{mac}")));
    });
    w.ok(w.member(), Command::RoleUpdate(RoleUpdate { reads_only: Some(true), ..update(&hive_role) }));
    let mut look = new_thread(Some(&lab), "From a reading Hive");
    look.role = Some(looker);
    let by_reader: ThreadId = made(&w.ok(World::agent(&hive), Command::ThreadCreate(look)));
    assert_eq!(thread_row(&w, &by_reader).target, Some(target(format!("vm:{mac}"))), "a reading Hive keeps it isolated");
    // A writing role it may not start at all.
    assert!(matches!(w.refused(World::agent(&hive), in_operator("Not from a reading Hive")), Rejected::RoleMayNot { .. }));
}

/// A project's discussion target comes before its Hive role's own target
/// for a new discussion; with none, the Hive role's applies.
#[test]
fn a_projects_discussion_target_beats_the_hive_roles_own() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    vm_ready(&mut w, &mac);
    let lab = w.project("Lab");
    let hive_role = w.project_role(&lab, ProjectRole::Hive);
    w.ok(w.member(), set_role_target(&hive_role, Some(target(format!("vm:{mac}")))));
    w.ok(w.member(), Command::ProjectSetDiscussionTarget(ProjectSetDiscussionTarget { project: lab.clone(), target: Some(target(format!("node:{mac}"))) }));
    let talk = w.discussion(&lab, "Plan");
    assert_eq!(thread_row(&w, &talk).target, Some(target(format!("node:{mac}"))), "the discussion target, written on the thread");
    assert_eq!(helpers_target(&mut w, &talk, "A look"), None, "on the machine: not isolated");
    // Without one, the Hive role's target holds: isolated.
    w.ok(w.member(), Command::ProjectSetDiscussionTarget(ProjectSetDiscussionTarget { project: lab.clone(), target: None }));
    let other = w.discussion(&lab, "Another plan");
    assert_eq!(thread_row(&w, &other).target, None);
    assert_eq!(helpers_target(&mut w, &other, "Another look"), Some(target(format!("vm:{mac}"))));
}

/// A thread that lives on a machine, naming no target of its own, stays
/// there when its project, where new runs start or its role moves to a
/// cloud sandbox it cannot run in: it is not taken for isolated (its helper
/// is not pinned to a sandbox) and runs on its machine. A new thread there
/// inherits the sandbox and is isolated.
#[test]
fn a_thread_on_a_machine_is_never_isolated_by_a_sandbox_it_inherits() {
    let mut w = World::new();
    let add = |name: &str| {
        Command::SandboxProviderAdd(SandboxProviderAdd {
            kind: SandboxKind::Custom,
            plugin: format!("/opt/{name}"),
            name: Some(name.into()),
            credential: None,
            fields: Some(SandboxFields::default()),
            capabilities: Some(SandboxCapabilities { endpoint: true, resume: true, isolated: true, closed_inbound: None, endpoint_revoke: false, ..Default::default() }),
            key: None,
            setup_url: None,
            tier: None,
            use_for_heavy_jobs: false,
        })
    };
    w.ok(w.member(), add("Lab Sandbox"));
    w.ok(w.member(), add("Cloud"));
    let ids: Vec<SandboxProviderId> = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers.iter().map(|p| p.id.clone()).collect();
    let (lab, cloud) = (ids[0].clone(), ids[1].clone());
    let mac = pair(&mut w, "MacBook Pro", 1);
    let launch = w.project("Launch");
    let talk = w.discussion(&launch, "Plan the launch");
    // Its first turn on the Mac: it lives there.
    w.hub(Command::HubTurnWanted(TurnWanted { thread: talk.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    let turn = thread_row(&w, &talk).turn.unwrap();
    w.hub(Command::HubTurnStarted(TurnStart { thread: talk.clone(), turn, node: Some(mac.clone()), harness: None, model: None, after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false, node_begun: false })).unwrap();
    assert_eq!(thread_row(&w, &talk).node, Some(mac.clone()));

    let set_project = |t: Option<ExecTarget>| Command::ProjectSetTarget(ProjectSetTarget { project: launch.clone(), target: t });
    let set_default = |t: Option<ExecTarget>| Command::WorkspaceSetTarget(SetTarget { target: t });
    let chain = target(format!("sandbox:{lab},{cloud}"));
    for inherited in [ExecTarget::SandboxAuto, chain.clone(), ExecTarget::Sandbox { provider: lab.clone() }] {
        w.ok(w.member(), set_project(Some(inherited.clone())));
        assert_eq!(helpers_target(&mut w, &talk, &format!("Under {inherited}")), None, "its project's {inherited}");
    }
    w.ok(w.member(), set_project(None));
    w.ok(w.member(), set_default(Some(ExecTarget::Sandbox { provider: cloud.clone() })));
    assert_eq!(helpers_target(&mut w, &talk, "Under the default"), None, "where new runs start");
    w.ok(w.member(), set_default(None));
    let hive = w.project_role(&launch, ProjectRole::Hive);
    w.ok(w.member(), set_role_target(&hive, Some(ExecTarget::SandboxAuto)));
    assert_eq!(helpers_target(&mut w, &talk, "Under its role's"), None, "its role's");
    // Not isolated, it may name its own machine itself.
    w.ok(World::agent(&talk), Command::ThreadSetTarget(ThreadSetTarget { thread: talk.clone(), target: Some(target(format!("node:{mac}"))), continue_with: None }));
    w.ok(w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: talk.clone(), target: None, continue_with: None }));

    // A new thread (on no machine yet) inherits the sandbox, isolated.
    w.ok(w.member(), set_role_target(&hive, None));
    w.ok(w.member(), set_project(Some(ExecTarget::SandboxAuto)));
    let fresh = w.discussion(&launch, "Build the site");
    assert_eq!(thread_row(&w, &fresh).node, None);
    assert_eq!(helpers_target(&mut w, &fresh, "A fresh helper"), Some(ExecTarget::SandboxAuto));
}

fn thread_provider(name: &str) -> Command {
    Command::SandboxProviderAdd(SandboxProviderAdd {
        kind: SandboxKind::Custom,
        plugin: format!("/opt/{name}"),
        name: Some(name.into()),
        credential: None,
        fields: Some(SandboxFields::default()),
        capabilities: Some(SandboxCapabilities { endpoint: true, resume: true, isolated: true, closed_inbound: None, endpoint_revoke: false, ..Default::default() }),
        key: None,
        setup_url: None,
        tier: None,
        use_for_heavy_jobs: false,
    })
}

/// Its first turn on `node`: the thread then lives there.
fn bind(w: &mut World, thread: &ThreadId, node: &NodeId) {
    w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    let turn = thread_row(w, thread).turn.unwrap();
    w.hub(Command::HubTurnStarted(TurnStart { thread: thread.clone(), turn, node: Some(node.clone()), harness: None, model: None, after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false, node_begun: false })).unwrap();
    assert_eq!(thread_row(w, thread).node, Some(node.clone()));
}

/// A role's VM that goes is kept while a thread of the role that lives on a
/// machine would otherwise run there directly: its project's sandbox is no
/// isolation for a thread that stays on its machine.
#[test]
fn a_roles_gone_vm_is_kept_while_a_thread_of_it_on_a_machine_would_run_there() {
    let mut w = World::new();
    w.ok(w.member(), thread_provider("Cloud"));
    let mac = pair(&mut w, "MacBook Pro", 1);
    vm_ready(&mut w, &mac);
    let lab = w.project("Lab");
    w.ok(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: lab.clone(), target: Some(ExecTarget::SandboxAuto) }));
    let tester = project_role(&mut w, &lab, "Tester", Some(target(format!("vm:{mac}"))));
    let run = w.thread_in(&lab, &tester, "Run the suite");
    bind(&mut w, &run, &mac);
    assert_eq!(helpers_target(&mut w, &run, "Before"), Some(target(format!("vm:{mac}"))));
    w.ok(w.member(), Command::NodeVmConfigure(NodeVmConfigure { node: mac.clone(), enabled: Some(false), idle_sleep_ms: None, memory_mb: None, max_vms: None, cpus: None, network: None }));
    assert_eq!(role_row(&w, &tester).target, Some(target(format!("vm:{mac}"))), "kept: its thread would run on the Mac directly");
    assert_eq!(helpers_target(&mut w, &run, "After"), Some(target(format!("vm:{mac}"))), "still pinned to the VM");
}

/// A sandbox a thread on a machine cannot run in never hides a level below
/// it that it can: its role's sandbox over its project's VM, its project's
/// sandbox over where new runs start's VM.
#[test]
fn a_sandbox_above_never_hides_a_vm_below_for_a_thread_on_a_machine() {
    let mut w = World::new();
    w.ok(w.member(), thread_provider("Cloud"));
    let mac = pair(&mut w, "MacBook Pro", 1);
    vm_ready(&mut w, &mac);
    let lab = w.project("Lab");
    let talk = w.discussion(&lab, "Plan");
    bind(&mut w, &talk, &mac);
    let hive = w.project_role(&lab, ProjectRole::Hive);
    let vm = target(format!("vm:{mac}"));
    // Role's sandbox, project's VM.
    w.ok(w.member(), set_role_target(&hive, Some(ExecTarget::SandboxAuto)));
    w.ok(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: lab.clone(), target: Some(vm.clone()) }));
    assert_eq!(helpers_target(&mut w, &talk, "Role over project"), Some(vm.clone()));
    // Project's sandbox, the workspace's VM.
    w.ok(w.member(), set_role_target(&hive, None));
    w.ok(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: lab.clone(), target: Some(ExecTarget::SandboxAuto) }));
    w.ok(w.member(), Command::WorkspaceSetTarget(SetTarget { target: Some(vm.clone()) }));
    assert_eq!(helpers_target(&mut w, &talk, "Project over workspace"), Some(vm));
}

/// A thread living in a provider's sandbox stays in that provider's
/// sandbox when it inherits another: still isolated, and it starts nothing
/// on a machine directly.
#[test]
fn a_thread_in_a_providers_sandbox_stays_isolated_against_a_sandbox_it_inherits() {
    let mut w = World::new();
    w.ok(w.member(), thread_provider("Pool"));
    let pool = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers[0].id.clone();
    let mac = pair(&mut w, "MacBook Pro", 1);
    let box_node = pair(&mut w, "bt-1f2e", 9);
    w.hub(Command::HubNodeReported(NodeReported { node: box_node.clone(), os: "Ubuntu 24.04".into(), sandbox: Some(pool.clone()), capacity: None, threads_dir: None, home: None })).unwrap();
    let lab = w.project("Lab");
    let talk = w.discussion(&lab, "In the pool");
    bind(&mut w, &talk, &box_node);
    w.ok(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: lab.clone(), target: Some(ExecTarget::SandboxAuto) }));
    let in_pool = ExecTarget::Sandbox { provider: pool };
    assert_eq!(helpers_target(&mut w, &talk, "A helper"), Some(in_pool), "kept in its provider's sandbox, isolated");
    // A thread in a cloud sandbox (no Isolated VM) deploys a one-off
    // thread onto a machine that reaches its project.
    let mut direct = new_thread(Some(&lab), "On the Mac");
    direct.target = Some(target(format!("node:{mac}")));
    let on_mac: ThreadId = made(&w.ok(World::agent(&talk), Command::ThreadCreate(direct)));
    assert_eq!(thread_row(&w, &on_mac).target, Some(target(format!("node:{mac}"))));
}

/// A role's provider removed, named alone: kept as it is (fail loudly),
/// even when no thread of the role needed it and its project names a
/// sandbox of its own: a new thread of the role is never silently given its
/// project's sandbox instead.
#[test]
fn a_roles_gone_provider_is_kept_even_when_no_thread_of_it_needed_it() {
    let mut w = World::new();
    w.ok(w.member(), thread_provider("Lab"));
    w.ok(w.member(), thread_provider("Cloud"));
    let lab_provider = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers[0].id.clone();
    let mac = pair(&mut w, "MacBook Pro", 1);
    let lab = w.project("Lab");
    w.ok(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: lab.clone(), target: Some(ExecTarget::SandboxAuto) }));
    let builder = project_role(&mut w, &lab, "Builder", Some(ExecTarget::Sandbox { provider: lab_provider.clone() }));
    let old = w.thread_in(&lab, &builder, "On the Mac");
    bind(&mut w, &old, &mac);
    let removed = w.ok(w.member(), Command::SandboxProviderRemove(OnSandboxProvider { provider: lab_provider.clone() }));
    assert_eq!(role_row(&w, &builder).target, Some(ExecTarget::Sandbox { provider: lab_provider }));
    assert!(!events_of(&removed.events, EventKind::RoleUpdated).iter().any(|e| e.row.id == builder.as_str()));
}

fn vm_enabled(node: &NodeId, enabled: bool) -> Command {
    Command::NodeVmConfigure(NodeVmConfigure { node: node.clone(), enabled: Some(enabled), idle_sleep_ms: None, memory_mb: None, max_vms: None, cpus: None, network: None })
}

/// A role's VM on a machine that is revoked, over a project's sandbox: VM
/// fail-closed (itm_01MACJR8EMC7388WNGZNVS5GV7 n2), it is kept as it is,
/// never cleared onto a sandbox, as an item's one-off target or a thread's
/// own is; its threads wait with the reason until the member chooses again.
#[test]
fn a_roles_gone_vm_over_a_projects_sandbox_is_kept_when_its_threads_machine_is_revoked() {
    let mut w = World::new();
    w.ok(w.member(), thread_provider("Cloud"));
    let mac = pair(&mut w, "MacBook Pro", 1);
    vm_ready(&mut w, &mac);
    let lab = w.project("Lab");
    w.ok(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: lab.clone(), target: Some(ExecTarget::SandboxAuto) }));
    let tester = project_role(&mut w, &lab, "Tester", Some(target(format!("vm:{mac}"))));
    let old = w.thread_in(&lab, &tester, "On the Mac");
    bind(&mut w, &old, &mac);
    let revoked = w.ok(w.member(), Command::NodeRevoke(OnNode { node: mac.clone() }));
    assert_eq!(role_row(&w, &tester).target, Some(target(format!("vm:{mac}"))), "kept: a sandbox is no Isolated VM");
    assert!(!events_of(&revoked.events, EventKind::RoleUpdated).iter().any(|e| e.row.id == tester.as_str()));
}

/// A role's VM whose fallback is another VM: kept while its machine is up
/// (its VM only turned off) and kept when the machine is revoked too: never
/// cleared onto the other VM by itself (fail loudly).
#[test]
fn a_roles_gone_vm_is_kept_even_with_another_vm_to_fall_back_on() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    let mini = pair(&mut w, "Mac mini", 3);
    vm_ready(&mut w, &mac);
    vm_ready(&mut w, &mini);
    w.ok(w.member(), Command::WorkspaceSetTarget(SetTarget { target: Some(target(format!("vm:{mini}"))) }));
    let lab = w.project("Lab");
    // The project runs on the Mac directly: a thread living there would
    // run outside any VM without its role's.
    w.ok(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: lab.clone(), target: Some(target(format!("node:{mac}"))) }));
    let tester = w.role("Tester", |r| r.target = Some(target(format!("vm:{mac}"))));
    let old = w.thread_in(&lab, &tester, "On the Mac");
    bind(&mut w, &old, &mac);
    let off = w.ok(w.member(), vm_enabled(&mac, false));
    assert_eq!(role_row(&w, &tester).target, Some(target(format!("vm:{mac}"))), "kept: its thread on the Mac would run there directly");
    assert!(!events_of(&off.events, EventKind::RoleUpdated).iter().any(|e| e.row.id == tester.as_str()));
    let revoked = w.ok(w.member(), Command::NodeRevoke(OnNode { node: mac.clone() }));
    assert_eq!(role_row(&w, &tester).target, Some(target(format!("vm:{mac}"))), "kept: the Mac mini's VM is no fallback the member set");
    assert!(!events_of(&revoked.events, EventKind::RoleUpdated).iter().any(|e| e.row.id == tester.as_str()));
}

/// A project role pinned to an Isolated VM over a project's sandbox, a
/// list of them or one provider's, is kept when the VM is turned off, with
/// no thread of it at all: a sandbox is isolation, but no Isolated VM.
#[test]
fn a_roles_vm_over_a_projects_sandbox_is_kept_when_the_vm_is_turned_off() {
    let mut w = World::new();
    w.ok(w.member(), thread_provider("Cloud"));
    let cloud = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers[0].id.clone();
    let mac = pair(&mut w, "MacBook Pro", 1);
    vm_ready(&mut w, &mac);
    let auto = w.project("Auto");
    w.ok(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: auto.clone(), target: Some(ExecTarget::SandboxAuto) }));
    let pinned = w.project("Pinned");
    w.ok(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: pinned.clone(), target: Some(ExecTarget::Sandbox { provider: cloud }) }));
    let on_auto = project_role(&mut w, &auto, "Tester", Some(target(format!("vm:{mac}"))));
    let on_pinned = project_role(&mut w, &pinned, "Tester", Some(target(format!("vm:{mac}"))));
    let off = w.ok(w.member(), vm_enabled(&mac, false));
    assert_eq!(role_row(&w, &on_auto).target, Some(target(format!("vm:{mac}"))));
    assert_eq!(role_row(&w, &on_pinned).target, Some(target(format!("vm:{mac}"))));
    let said = events_of(&off.events, EventKind::RoleUpdated);
    assert!(said.is_empty(), "{said:?}");
    // New threads of either role stay pinned to the VM, never a sandbox.
    for (project, role) in [(&auto, &on_auto), (&pinned, &on_pinned)] {
        let fresh = w.thread_in(project, role, "A new one");
        assert_eq!(helpers_target(&mut w, &fresh, "Its helper"), Some(target(format!("vm:{mac}"))));
    }
}

/// A project role pinned to an Isolated VM over a project's other VM is
/// kept when its VM is turned off (fail loudly): its threads are never
/// moved into the project's other VM by themselves.
#[test]
fn a_roles_vm_over_a_projects_other_vm_is_kept_when_the_vm_is_turned_off() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    let mini = pair(&mut w, "Mac mini", 3);
    vm_ready(&mut w, &mac);
    vm_ready(&mut w, &mini);
    let lab = w.project("Lab");
    w.ok(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: lab.clone(), target: Some(target(format!("vm:{mini}"))) }));
    let tester = project_role(&mut w, &lab, "Tester", Some(target(format!("vm:{mac}"))));
    let off = w.ok(w.member(), vm_enabled(&mac, false));
    assert_eq!(role_row(&w, &tester).target, Some(target(format!("vm:{mac}"))));
    assert!(!events_of(&off.events, EventKind::RoleUpdated).iter().any(|e| e.row.id == tester.as_str()));
    let fresh = w.thread_in(&lab, &tester, "A new one");
    assert_eq!(helpers_target(&mut w, &fresh, "Its helper"), Some(target(format!("vm:{mac}"))), "never the Mac mini's VM");
}

/// A workspace role pinned to an Isolated VM, where new runs start in
/// another VM: kept while a live thread of it (no target of its own) sits
/// in a project whose sandbox would take it out of any VM, and kept once no
/// such thread is left too (fail loudly: never moved by itself).
#[test]
fn a_workspace_roles_vm_is_kept_whether_or_not_a_thread_of_it_needs_it() {
    let mut w = World::new();
    w.ok(w.member(), thread_provider("Cloud"));
    let mac = pair(&mut w, "MacBook Pro", 1);
    let mini = pair(&mut w, "Mac mini", 3);
    vm_ready(&mut w, &mac);
    vm_ready(&mut w, &mini);
    w.ok(w.member(), Command::WorkspaceSetTarget(SetTarget { target: Some(target(format!("vm:{mini}"))) }));
    let lab = w.project("Lab");
    w.ok(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: lab.clone(), target: Some(ExecTarget::SandboxAuto) }));
    let tester = w.role("Tester", |r| r.target = Some(target(format!("vm:{mac}"))));
    let run = w.thread_in(&lab, &tester, "Run the suite");
    assert_eq!(thread_row(&w, &run).target, None);
    let off = w.ok(w.member(), vm_enabled(&mac, false));
    assert_eq!(role_row(&w, &tester).target, Some(target(format!("vm:{mac}"))), "kept: its thread would run in a sandbox, out of any VM");
    assert!(!events_of(&off.events, EventKind::RoleUpdated).iter().any(|e| e.row.id == tester.as_str()));
    // That thread archived, the VM turned on and off again: nothing needs it.
    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: run.clone() }));
    w.ok(w.member(), vm_enabled(&mac, true));
    let off = w.ok(w.member(), vm_enabled(&mac, false));
    assert_eq!(role_row(&w, &tester).target, Some(target(format!("vm:{mac}"))));
    assert!(!events_of(&off.events, EventKind::RoleUpdated).iter().any(|e| e.row.id == tester.as_str()));
}
