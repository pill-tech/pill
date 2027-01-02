//! One-off role placement and reach on Isolated VMs and sandbox providers
//! (Slice 1, itm_01MA0011CZR4S3S08PJ2DX1E5X): a task's one-off target and a
//! dispatch's, ahead of the role's (never changed); the owner's threads
//! moving and starting work between machines and cloud sandboxes; a thread
//! inside an Isolated VM held to one; a contact's conversation still
//! pinned; and who may use a machine's Isolated VM (`Node::vm_reach`) and a
//! sandbox provider (`SandboxProvider::reach`).
//!
//! Run with `cargo test -p pill-record --test places one_off_placement::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::targets::{thread_candidates_for, Places, VM_CONFINED};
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

fn target(text: impl AsRef<str>) -> ExecTarget {
    text.as_ref().parse().unwrap()
}

fn thread_row(w: &World, thread: &ThreadId) -> Thread {
    w.store.find::<Thread>(thread.as_str()).unwrap().unwrap()
}

fn node_row(w: &World, node: &NodeId) -> Node {
    w.store.find::<Node>(node.as_str()).unwrap().unwrap()
}

fn workspace(w: &World) -> Workspace {
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap()
}

/// A custom sandbox provider whose sandboxes run threads, by its name.
fn provider(w: &mut World, name: &str) -> SandboxProviderId {
    w.ok(
        w.member(),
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
        }),
    );
    workspace(w).sandbox_providers.into_iter().find(|p| p.name == name).expect("the provider added").id
}

/// Its first turn on `node`: the thread then lives there.
fn bind(w: &mut World, thread: &ThreadId, node: &NodeId) {
    w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    let turn = thread_row(w, thread).turn.unwrap();
    w.hub(Command::HubTurnStarted(TurnStart { thread: thread.clone(), turn, node: Some(node.clone()), harness: None, model: None, after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false, node_begun: false })).unwrap();
    assert_eq!(thread_row(w, thread).node, Some(node.clone()));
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

fn set_role_target(role: &RoleId, to: ExecTarget) -> Command {
    Command::RoleUpdate(RoleUpdate { target: Some(to), ..update(role) })
}

fn role_target(w: &World, role: &RoleId) -> Option<ExecTarget> {
    w.store.find::<Role>(role.as_str()).unwrap().unwrap().target
}

/// A task held for `role`, started by the hub unless `auto` is false.
fn held_for(outcome: &OutcomeId, title: &str, role: &RoleId, auto: bool, to: Option<ExecTarget>) -> ItemFile {
    let mut file = item_under(outcome, title);
    file.holder = Some(Holder::Agent { role: Some(role.clone()) });
    file.auto_dispatch = Some(auto);
    file.target = to;
    file
}

fn claimer(w: &World, item: &ItemId) -> ThreadId {
    w.item(item).claim.map(|c| c.thread).unwrap_or_else(|| panic!("{item} is not claimed"))
}

fn batch(project: &ProjectId, action: BatchAction, items: Vec<ItemId>, to: Option<ExecTarget>) -> Command {
    Command::ItemBatch(ItemBatch {
        retention_sources: Default::default(),
        project: Some(project.clone()),
        action,
        items,
        role: None,
        lease_ms: None,
        reason: None,
        recheck_condition: None,
        auto_dispatch: None,
        note: None,
        prompt: None,
        target: to,
    })
}

fn hold(item: &ItemId, role: &RoleId, to: Option<ExecTarget>, clear_target: bool) -> Command {
    Command::ItemHold(ItemHold { retention_sources: Default::default(), item: item.clone(), holder: Holder::Agent { role: Some(role.clone()) }, note: None, epoch: None, auto_dispatch: Some(false), target: to, clear_target, handoff: None, handoff_post: None })
}

fn set_thread(thread: &ThreadId, to: Option<ExecTarget>) -> Command {
    Command::ThreadSetTarget(ThreadSetTarget { thread: thread.clone(), target: to, continue_with: None })
}

fn create_at(project: Option<&ProjectId>, title: &str, to: Option<ExecTarget>) -> Command {
    let mut create = new_thread(project, title);
    create.target = to;
    Command::ThreadCreate(create)
}

fn reach_set(on: ReachTarget, reach: Reach, force: bool) -> Command {
    Command::ReachSet(ReachSet { target: on, reach: Some(reach), force, inherit: false })
}

/// Who a reach serves: these projects alone, and no thread outside them.
fn only(projects: &[&ProjectId]) -> Reach {
    Reach { projects: ProjectReach::Only { projects: projects.iter().map(|p| (*p).clone()).collect() }, threads: ThreadReach::None, lines: Vec::new(), except: Vec::new() }
}

/// What reaches a project's work, as the record and the hub read it.
fn work_of(w: &World, project: Option<&ProjectId>) -> Reaching {
    let row = project.map(|p| w.store.find::<Project>(p.as_str()).unwrap().unwrap());
    let compartment = row.as_ref().and_then(|p| p.compartment.clone()).map(|c| w.store.find::<Compartment>(c.as_str()).unwrap().unwrap());
    Reaching::work(ReachCtx::project(row.as_ref(), compartment.as_ref()))
}

/// Places as the record holds them (every node connected).
struct Held {
    ws: Workspace,
    nodes: Vec<Node>,
    places: Vec<Place>,
}

fn held(w: &World) -> Held {
    Held { ws: workspace(w), nodes: w.store.all::<Node>().unwrap(), places: w.store.all::<Place>().unwrap() }
}

fn always(_: &NodeId) -> bool {
    true
}

impl Held {
    fn places(&self) -> Places<'_> {
        Places { providers: &self.ws.sandbox_providers, nodes: &self.nodes, places: &self.places, local: None, hub_running: true, online: &always }
    }
}

fn offered(h: &Held, reaching: Option<&Reaching>) -> Vec<ExecTarget> {
    h.places().targets(reaching, None).all().map(|t| t.target.clone()).collect()
}

/// A turn wanted, started (on `node`, else in a cloud sandbox of its own
/// at `sandbox`) and ended: the thread then lives there.
fn ran(w: &mut World, thread: &ThreadId, node: Option<&NodeId>, sandbox: Option<&SandboxProviderId>) {
    w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    let turn = thread_row(w, thread).turn.unwrap();
    w.hub(Command::HubTurnStarted(TurnStart { thread: thread.clone(), turn: turn.clone(), node: node.cloned(), harness: None, model: None, after: None, place: None, message: None, sandbox_provider: sandbox.cloned(), sandbox_workspace: None, in_vm: false, node_begun: false })).unwrap();
    w.hub(Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn: Some(turn), how: HowEnded::Completed, reason: None })).unwrap();
}

/// Threads' ids, in order, as a reach's event and a test compare them.
fn ids(threads: &[&ThreadId]) -> Vec<String> {
    let mut ids: Vec<String> = threads.iter().map(|t| t.to_string()).collect();
    ids.sort();
    ids
}

/// The threads a forced reach kept their own target for, failing closed
/// (its `reach.set` entry's `kept`).
fn kept_of(applied: &Applied) -> Vec<String> {
    let set = events_of(&applied.events, EventKind::ReachSet);
    assert_eq!(set.len(), 1, "one reach.set entry");
    let mut kept: Vec<String> = serde_json::from_value(set[0].detail["kept"].clone()).expect("`kept` lists threads");
    kept.sort();
    kept
}

/// The threads whose own target a reach cleared, and said so.
fn cleared_of(applied: &Applied) -> Vec<String> {
    let mut cleared: Vec<String> = events_of(&applied.events, EventKind::ThreadTargetSet).iter().map(|e| e.row.id.clone()).collect();
    cleared.sort();
    cleared
}

fn vm_refused(refused: &Rejected) {
    assert!(matches!(refused, Rejected::NotAllowed { .. }), "{refused:?}");
    assert!(refused.to_string().contains(VM_CONFINED), "{refused}");
}

// ------------------------------------------------------- one-off targets

/// Precedence, dispatch -> task -> role -> project -> workspace: a task
/// filed with a one-off target runs its worker there; one with none leaves
/// its worker to its role's. A dispatch's own target beats the task's. The
/// role's target is never changed by either.
#[test]
fn a_tasks_one_off_target_runs_its_worker_there_and_never_changes_its_role() {
    let mut w = World::new();
    let cloud = provider(&mut w, "Cloud");
    let mac = pair(&mut w, "MacBook Pro", 1);
    vm_ready(&mut w, &mac);
    let lab = w.project("Lab");
    let outcome = w.outcome(&lab, "Release");
    let workhorse = w.project_role(&lab, ProjectRole::Workhorse);
    let in_cloud = ExecTarget::Sandbox { provider: cloud.clone() };
    let on_mac = target(format!("node:{mac}"));
    let mac_vm = target(format!("vm:{mac}"));
    // Every level names its own target.
    w.ok(w.member(), Command::WorkspaceSetTarget(SetTarget { target: Some(in_cloud.clone()) }));
    w.ok(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: lab.clone(), target: Some(mac_vm.clone()) }));
    w.ok(w.member(), set_role_target(&workhorse, in_cloud.clone()));

    // Filed with a one-off target: the hub starts its worker there.
    let (signed, _) = w.file(w.member(), held_for(&outcome, "Sign the build", &workhorse, true, Some(on_mac.clone())));
    assert_eq!(w.item(&signed).target, Some(on_mac.clone()));
    assert_eq!(thread_row(&w, &claimer(&w, &signed)).target, Some(on_mac.clone()));
    // Filed with none: its worker names none, and runs at its role's.
    let (plain, _) = w.file(w.member(), held_for(&outcome, "Write the notes", &workhorse, true, None));
    assert_eq!(thread_row(&w, &claimer(&w, &plain)).target, None);
    assert_eq!(role_target(&w, &workhorse), Some(in_cloud.clone()), "the role keeps its own");

    // A dispatch's target beats each task's; with none, each task's holds.
    let (a, _) = w.file(w.member(), held_for(&outcome, "A", &workhorse, false, Some(on_mac.clone())));
    let (b, _) = w.file(w.member(), held_for(&outcome, "B", &workhorse, false, None));
    let (c, _) = w.file(w.member(), held_for(&outcome, "C", &workhorse, false, Some(on_mac.clone())));
    assert!(w.item(&a).claim.is_none() && w.item(&b).claim.is_none(), "held from the hub");
    let done = w.ok(w.member(), batch(&lab, BatchAction::Dispatch, vec![a.clone(), b.clone()], Some(mac_vm.clone())));
    assert!(matches!(&done.output, Output::Batched { succeeded: 2, .. }), "{:?}", done.output);
    assert_eq!(thread_row(&w, &claimer(&w, &a)).target, Some(mac_vm.clone()));
    assert_eq!(thread_row(&w, &claimer(&w, &b)).target, Some(mac_vm.clone()));
    w.ok(w.member(), batch(&lab, BatchAction::Dispatch, vec![c.clone()], None));
    assert_eq!(thread_row(&w, &claimer(&w, &c)).target, Some(on_mac.clone()));
    assert_eq!(role_target(&w, &workhorse), Some(in_cloud.clone()), "the role keeps its own");

    // `target` is for `dispatch` alone.
    let refused = w.refused(w.member(), batch(&lab, BatchAction::Reclaim, vec![a.clone()], Some(on_mac.clone())));
    assert!(refused.to_string().contains("are for `dispatch`"), "{refused}");

    // Set, cleared and refused both at once by `item.hold`, and said.
    let (d, _) = w.file(w.member(), held_for(&outcome, "D", &workhorse, false, None));
    let set = w.ok(w.member(), hold(&d, &workhorse, Some(in_cloud.clone()), false));
    assert_eq!(w.item(&d).target, Some(in_cloud.clone()));
    assert_eq!(events_of(&set.events, EventKind::ItemTargetSet).len(), 1);
    // Neither named: kept as it is.
    w.ok(w.member(), hold(&d, &workhorse, None, false));
    assert_eq!(w.item(&d).target, Some(in_cloud.clone()));
    w.ok(w.member(), hold(&d, &workhorse, None, true));
    assert_eq!(w.item(&d).target, None);
    let refused = w.refused(w.member(), hold(&d, &workhorse, Some(on_mac.clone()), true));
    assert!(refused.to_string().contains("not both"), "{refused}");
    assert_eq!(role_target(&w, &workhorse), Some(in_cloud), "the role keeps its own");
}

/// A task's one-off target that can no longer take a run is kept as it was
/// set (fail loudly, ask_01MADF84P7EJ1W4EV8CRV08C9A): a provider removed
/// shortens a list that named it (the fallbacks set on it) but never clears
/// one that named it alone, though its project's sandbox would still run it
/// isolated; an Isolated VM turned off is kept too. Dispatched, each kept
/// one refuses its start, saying so and where it is set, and no worker is
/// started anywhere else.
#[test]
fn a_tasks_target_is_kept_when_what_it_names_goes() {
    let mut w = World::new();
    let cloud = provider(&mut w, "Cloud");
    let other = provider(&mut w, "Other");
    let mac = pair(&mut w, "MacBook Pro", 1);
    vm_ready(&mut w, &mac);
    let lab = w.project("Lab");
    let outcome = w.outcome(&lab, "Release");
    let workhorse = w.project_role(&lab, ProjectRole::Workhorse);
    // The project's own threads run in Other's sandboxes: what a task would
    // run at with no target of its own is still isolated.
    w.ok(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: lab.clone(), target: Some(ExecTarget::Sandbox { provider: other.clone() }) }));
    let (alone, _) = w.file(w.member(), held_for(&outcome, "Alone", &workhorse, false, Some(ExecTarget::Sandbox { provider: cloud.clone() })));
    let (listed, _) = w.file(w.member(), held_for(&outcome, "Listed", &workhorse, false, Some(target(format!("sandbox:{cloud},{other}")))));
    let (in_vm, _) = w.file(w.member(), held_for(&outcome, "In the VM", &workhorse, false, Some(target(format!("vm:{mac}")))));

    let removed = w.ok(w.member(), Command::SandboxProviderRemove(OnSandboxProvider { provider: cloud.clone() }));
    assert_eq!(w.item(&listed).target, Some(ExecTarget::Sandbox { provider: other.clone() }));
    assert_eq!(w.item(&alone).target, Some(ExecTarget::Sandbox { provider: cloud.clone() }), "kept, never cleared to its project's");
    let said = events_of(&removed.events, EventKind::ItemTargetSet);
    assert!(said.len() == 1 && said[0].row.id == listed.as_str(), "only the list falls back: {said:?}");

    w.ok(w.member(), Command::NodeVmConfigure(NodeVmConfigure { node: mac.clone(), enabled: Some(false), idle_sleep_ms: None, memory_mb: None, max_vms: None, cpus: None, network: None }));
    assert_eq!(w.item(&in_vm).target, Some(target(format!("vm:{mac}"))));

    // Dispatched: refused loudly, with what is gone and where it is set.
    let done = w.ok(w.member(), batch(&lab, BatchAction::Dispatch, vec![alone.clone(), in_vm.clone()], None));
    let Output::Batched { succeeded, results, .. } = &done.output else { panic!("{:?}", done.output) };
    assert_eq!(*succeeded, 0, "{results:?}");
    for (item, gone) in [(&alone, "no such sandbox provider"), (&in_vm, "Isolated VM is off")] {
        let result = results.iter().find(|r| &r.item == item).unwrap_or_else(|| panic!("{item}: {results:?}"));
        let error = result.error.as_deref().unwrap_or_default();
        assert!(!result.ok && error.contains("is set to run where it cannot now") && error.contains(gone), "{result:?}");
        assert!(w.item(item).claim.is_none(), "no worker started elsewhere");
    }
    // The one that fell back onto its own list starts there.
    let done = w.ok(w.member(), batch(&lab, BatchAction::Dispatch, vec![listed.clone()], None));
    assert!(matches!(&done.output, Output::Batched { succeeded: 1, .. }), "{:?}", done.output);
    assert_eq!(thread_row(&w, &claimer(&w, &listed)).target, Some(ExecTarget::Sandbox { provider: other }));
}

// ------------------------------------------------------- machines and sandboxes

/// The owner's thread in a cloud sandbox deploys a one-off thread and a
/// one-off task onto a machine that reaches its project, and (living on no
/// machine yet) is set there and back; one that lives on a machine stays
/// there but starts one-off work in a sandbox. With
/// no target named, a thread it starts runs where its role says, never
/// forced into the starter's sandbox.
#[test]
fn the_owners_threads_move_and_deploy_between_machines_and_sandboxes() {
    let mut w = World::new();
    let cloud = provider(&mut w, "Cloud");
    let mac = pair(&mut w, "MacBook Pro", 1);
    let lab = w.project("Lab");
    let outcome = w.outcome(&lab, "Release");
    let in_cloud = ExecTarget::Sandbox { provider: cloud.clone() };
    let on_mac = target(format!("node:{mac}"));
    w.ok(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: lab.clone(), target: Some(in_cloud.clone()) }));
    // A worker in the project's cloud sandbox.
    let worker = w.thread(Some(&lab), "Build it");
    assert_eq!(thread_row(&w, &worker).target, None, "it runs at its project's sandbox");

    // A one-off thread on the Mac.
    let signer: ThreadId = made(&w.ok(World::agent(&worker), create_at(Some(&lab), "Sign on the Mac", Some(on_mac.clone()))));
    assert_eq!(thread_row(&w, &signer).target, Some(on_mac.clone()));
    // A one-off task on the Mac.
    let mut notarize = item_under(&outcome, "Notarize");
    notarize.target = Some(on_mac.clone());
    let (task, _) = w.file(World::agent(&worker), notarize);
    assert_eq!(w.item(&task).target, Some(on_mac.clone()));
    // Onto the Mac and back, by itself.
    w.ok(World::agent(&worker), set_thread(&worker, Some(on_mac.clone())));
    assert_eq!(thread_row(&w, &worker).target, Some(on_mac.clone()));
    w.ok(World::agent(&worker), set_thread(&worker, Some(in_cloud.clone())));
    assert_eq!(thread_row(&w, &worker).target, Some(in_cloud.clone()));

    // A thread that lives on the Mac moves into the cloud sandbox with
    // what it carries (Thread Mobility), and starts one-off work there too.
    w.ok(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: lab.clone(), target: None }));
    let local = w.thread(Some(&lab), "Local work");
    bind(&mut w, &local, &mac);
    for by in [World::agent(&local), w.member()] {
        w.ok(by, set_thread(&local, Some(in_cloud.clone())));
        assert_eq!(thread_row(&w, &local).target, Some(in_cloud.clone()));
        w.ok(w.member(), set_thread(&local, None));
    }
    let built: ThreadId = made(&w.ok(World::agent(&local), create_at(Some(&lab), "Build in the cloud", Some(in_cloud.clone()))));
    assert_eq!(thread_row(&w, &built).target, Some(in_cloud.clone()));

    // A role pinned to the Mac, started by the project's Hive in the
    // sandbox: no target of its own, so its role's applies.
    w.ok(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: lab.clone(), target: Some(in_cloud.clone()) }));
    let operator = w.role("Operator", |r| {
        r.scope = Scope::Project { project: lab.clone() };
        r.target = Some(on_mac.clone());
    });
    let ops = w.thread_in(&lab, &operator, "Drive the browser");
    assert_eq!(thread_row(&w, &ops).target, None);
    assert_eq!(role_target(&w, &operator), Some(on_mac));
}

// ------------------------------------------------------- the Isolated VM's hold

/// A thread inside an Isolated VM never moves out of one, nor to another
/// machine's; never starts a thread, a task or a dispatch outside one, and
/// is told to ask its project's Hive; it may start one in another Isolated
/// VM that reaches its project. One it starts naming none stays in its VM.
#[test]
fn a_thread_inside_an_isolated_vm_stays_in_one() {
    let mut w = World::new();
    let cloud = provider(&mut w, "Cloud");
    let mac = pair(&mut w, "MacBook Pro", 1);
    let vps = pair(&mut w, "Hetzner CPX41", 2);
    vm_ready(&mut w, &mac);
    vm_ready(&mut w, &vps);
    let lab = w.project("Lab");
    let outcome = w.outcome(&lab, "Release");
    let workhorse = w.project_role(&lab, ProjectRole::Workhorse);
    let mac_vm = target(format!("vm:{mac}"));
    let vps_vm = target(format!("vm:{vps}"));
    let outside = [target(format!("node:{mac}")), ExecTarget::Sandbox { provider: cloud.clone() }, target(format!("node:{vps}"))];
    w.ok(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: lab.clone(), target: Some(mac_vm.clone()) }));
    let hive = w.hive(&lab);
    let worker = w.thread(Some(&lab), "Build it");

    // Never out of the VM.
    for out in &outside {
        vm_refused(&w.refused(World::agent(&worker), set_thread(&worker, Some(out.clone()))));
        vm_refused(&w.refused(World::agent(&worker), create_at(Some(&lab), "Outside", Some(out.clone()))));
        let mut task = item_under(&outcome, "Outside");
        task.target = Some(out.clone());
        vm_refused(&w.refused(World::agent(&worker), Command::ItemFile(task)));
    }
    // It may be set to another machine's VM, and back.
    w.ok(World::agent(&worker), set_thread(&worker, Some(vps_vm.clone())));
    w.ok(World::agent(&worker), set_thread(&worker, None));
    // Another Isolated VM that reaches the project it may start work in.
    let there: ThreadId = made(&w.ok(World::agent(&worker), create_at(Some(&lab), "In the other VM", Some(vps_vm.clone()))));
    assert_eq!(thread_row(&w, &there).target, Some(vps_vm.clone()));
    let mut task = item_under(&outcome, "In the other VM");
    task.target = Some(vps_vm.clone());
    let (in_vm, _) = w.file(World::agent(&worker), task);
    assert_eq!(w.item(&in_vm).target, Some(vps_vm.clone()));

    // A dispatch by a Hive in the VM out of it is refused whole.
    let (held, _) = w.file(w.member(), held_for(&outcome, "Held", &workhorse, false, Some(mac_vm.clone())));
    vm_refused(&w.refused(World::agent(&hive), batch(&lab, BatchAction::Dispatch, vec![held.clone()], Some(outside[0].clone()))));
    assert!(w.item(&held).claim.is_none());
    // Cleared while its role's worker runs in the project's VM anyway: kept
    // in a VM, so taken (handing it out of one is refused: see
    // `work_from_inside_an_isolated_vm_never_runs_outside_one`).
    w.ok(World::agent(&worker), hold(&held, &workhorse, None, true));
    assert_eq!(w.item(&held).target, None);

    // A thread in a VM by its own target (its project names none): what it
    // starts naming none stays in its VM.
    let open = w.project("Open");
    let boxed = w.thread(Some(&open), "Boxed");
    w.ok(w.member(), set_thread(&boxed, Some(mac_vm.clone())));
    let child: ThreadId = made(&w.ok(World::agent(&boxed), create_at(Some(&open), "Under it", None)));
    assert_eq!(thread_row(&w, &child).target, Some(mac_vm.clone()));
    // The member takes it out, onto its own machine.
    w.ok(w.member(), set_thread(&boxed, Some(target(format!("node:{mac}")))));
    // Once it has run on the Mac, the worker moves to another VM that
    // reaches its work, with what it carries (Thread Mobility), but never
    // out of one: an Isolated VM is all it moves to.
    bind(&mut w, &worker, &mac);
    w.ok(World::agent(&worker), set_thread(&worker, Some(vps_vm)));
    vm_refused(&w.refused(World::agent(&worker), set_thread(&worker, Some(target(format!("node:{mac}"))))));
}

// ------------------------------------------------------- a contact's pin

fn plugin(id: &str, name: &str, addresses: &[&str]) -> PluginInstall {
    PluginInstall {
        id: id.into(),
        name: name.into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: format!("sha256:{}", id.len()),
        source: PluginSource::BuiltIn,
        package: format!("/hub/plugins/{id}"),
        permissions: PluginPermissions::default(),
        offers: PluginOffers { audience: Audience::Groups, addresses: addresses.iter().map(|k| (*k).to_owned()).collect(), voices: false, ..PluginOffers::default() },
    }
}

fn at(kind: &str, address: &str) -> ChannelAddress {
    ChannelAddress { kind: kind.into(), address: address.into() }
}

/// A contact's conversation stays hard-pinned where its contact is set to
/// run: neither the member nor the conversation moves it.
#[test]
fn a_contacts_conversation_stays_pinned() {
    const SENDBLUE: &str = "dev.pill.sendblue";
    let mut w = World::new();
    w.hub(Command::HubPluginBuiltIn(plugin(SENDBLUE, "iMessage", &["phone", "email", "group_id"]))).unwrap();
    w.ok(
        w.member(),
        Command::ChannelAdd(ChannelAdd { name: "imessage".into(), plugin: Some(SENDBLUE.into()), assistant: true, member_address: Some(at("phone", "+15550100")), ..ChannelAdd::default() }),
    );
    let place = w.place("The Mac", 2);
    let mac = pair(&mut w, "MacBook Pro", 1);
    w.ok(Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", at("phone", "+15550111"), "hi it's Maya", 1)));
    let request = w.store.all::<AssistantRequest>().unwrap().into_iter().find(|r| r.from.address == "+15550111").unwrap().id;
    let contact: ContactId = made(&w.ok(
        w.member(),
        Command::AssistantContactApprove(ContactApprove {
            request,
            access: AccessChoice::preset(Tier::Trusted),
            runs_at: Some(RunsAt::Place(place)),
            name: Some("Maya".into()),
            contact: None,
            confirm_preapproval: false,
            preapproval: None,
            messages: Vec::new(),
            change_access: false,
        }),
    ));
    let hers = w.store.all::<Thread>().unwrap().into_iter().find(|t| t.assistant.as_ref().is_some_and(|tag| tag.contact_id == contact)).expect("her conversation").id;
    let refused = w.refused(w.member(), set_thread(&hers, Some(target(format!("node:{mac}")))));
    assert!(refused.to_string().contains("is set to run"), "{refused}");
    // Her conversation itself never moves anywhere.
    let refused = w.refused(World::agent(&hers), set_thread(&hers, Some(target(format!("node:{mac}")))));
    assert!(matches!(refused, Rejected::NotAllowed { .. }), "{refused:?}");
    assert_eq!(thread_row(&w, &hers).target, None);
}

// ------------------------------------------------------- an Isolated VM's reach

/// A machine shared with every project whose Isolated VM is kept to
/// Personal & Home (no project, every thread outside them): its VM is
/// hidden from and refused to every project while the machine is offered,
/// and offered outside projects. Narrowing past a project's target or a
/// thread's is refused (a thread's unless forced, which clears it).
/// `inherit` follows the machine's reach again.
#[test]
fn an_isolated_vms_own_reach_hides_it_apart_from_its_machine() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    vm_ready(&mut w, &mac);
    let lab = w.project("Lab");
    let outcome = w.outcome(&lab, "Release");
    let mac_vm = target(format!("vm:{mac}"));
    let on_mac = target(format!("node:{mac}"));
    let home_only = Reach { projects: ProjectReach::None, threads: ThreadReach::AllOutside, lines: Vec::new(), except: Vec::new() };
    let vm_of = || ReachTarget::NodeVm { node: mac.clone() };

    // Narrowing past a project's target is refused, naming it.
    w.ok(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: lab.clone(), target: Some(mac_vm.clone()) }));
    let refused = w.refused(w.member(), reach_set(vm_of(), home_only.clone(), true));
    assert!(refused.to_string().contains("where the project Lab's threads run"), "{refused}");
    w.ok(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: lab.clone(), target: None }));
    // Past a thread's own target: refused unless forced. Forced, failing
    // closed: one with no Isolated VM to fall back on keeps its own (and
    // is refused there, below); one whose project runs in another
    // machine's Isolated VM is cleared to it, and said so.
    let mini = pair(&mut w, "Mac mini", 2);
    vm_ready(&mut w, &mini);
    let ops = w.project("Ops");
    let t = w.thread(Some(&lab), "In the VM");
    let moves = w.thread(Some(&ops), "Moves on");
    w.ok(w.member(), set_thread(&t, Some(mac_vm.clone())));
    w.ok(w.member(), set_thread(&moves, Some(mac_vm.clone())));
    w.ok(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: ops.clone(), target: Some(target(format!("vm:{mini}"))) }));
    let refused = w.refused(w.member(), reach_set(vm_of(), home_only.clone(), false));
    assert!(refused.to_string().contains("leaves out threads set to run there"), "{refused}");
    assert!(refused.to_string().ends_with("; force it to clear what can move and keep the rest blocked there"), "{refused}");
    let forced = w.ok(w.member(), reach_set(vm_of(), home_only.clone(), true));
    assert_eq!(thread_row(&w, &t).target, Some(mac_vm.clone()), "kept: clearing it would run it on no VM");
    assert_eq!(thread_row(&w, &moves).target, None);
    assert_eq!(kept_of(&forced), ids(&[&t]));
    assert_eq!(cleared_of(&forced), ids(&[&moves]));
    assert_eq!(node_row(&w, &mac).vm_reach, Some(home_only.clone()));

    // Hidden from the project; the machine itself still offered.
    let h = held(&w);
    let lab_work = work_of(&w, Some(&lab));
    let for_lab = offered(&h, Some(&lab_work));
    assert!(!for_lab.contains(&mac_vm) && for_lab.contains(&on_mac), "{for_lab:?}");
    let why = h.places().check(&mac_vm, Some(&lab_work)).unwrap_err();
    assert!(why.contains("Isolated VM does not reach"), "{why}");
    assert!(h.places().check(&on_mac, Some(&lab_work)).is_ok());
    // Offered to Personal & Home.
    let home = work_of(&w, None);
    assert!(offered(&h, Some(&home)).contains(&mac_vm));
    // The record refuses it to the project's work and tasks.
    let refused = w.refused(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: lab.clone(), target: Some(mac_vm.clone()) }));
    assert!(refused.to_string().contains("does not reach"), "{refused}");
    let mut task = item_under(&outcome, "In the VM");
    task.target = Some(mac_vm.clone());
    assert!(w.refused(w.member(), Command::ItemFile(task)).to_string().contains("does not reach"));
    w.ok(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: lab.clone(), target: Some(on_mac.clone()) }));
    // A thread outside projects may run there.
    let errands = w.thread(None, "Errands");
    w.ok(w.member(), set_thread(&errands, Some(mac_vm.clone())));

    // And the other way round: a machine kept from projects with its VM
    // shared with them.
    let place = w.store.all::<Place>().unwrap().into_iter().find(|p| p.node.as_ref() == Some(&mac)).unwrap().id;
    w.ok(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: lab.clone(), target: None }));
    w.ok(w.member(), reach_set(ReachTarget::Place { place: place.clone() }, home_only.clone(), true));
    w.ok(w.member(), reach_set(vm_of(), Reach::everywhere(), false));
    let h = held(&w);
    let for_lab = offered(&h, Some(&lab_work));
    assert!(for_lab.contains(&mac_vm) && !for_lab.contains(&on_mac), "{for_lab:?}");

    // `inherit`: back to the machine's reach, which leaves out the thread
    // kept in the VM: refused until the member moves it out.
    let inherit = Command::ReachSet(ReachSet { target: vm_of(), reach: Some(Reach::everywhere()), force: false, inherit: true });
    let refused = w.refused(w.member(), inherit.clone());
    assert!(refused.to_string().ends_with("; force it to keep them blocked there"), "{refused}");
    w.ok(w.member(), set_thread(&t, None));
    w.ok(w.member(), inherit.clone());
    assert_eq!(node_row(&w, &mac).vm_reach, None);
    assert!(!offered(&held(&w), Some(&lab_work)).contains(&mac_vm), "follows the machine's reach again");
    assert!(matches!(w.ok(w.member(), inherit).output, Output::Skipped { .. }));
    let refused = w.refused(w.member(), Command::ReachSet(ReachSet { target: ReachTarget::Place { place }, reach: Some(Reach::everywhere()), force: false, inherit: true }));
    assert!(refused.to_string().contains("`inherit` is for"), "{refused}");
}

// ------------------------------------------------------- a sandbox provider's reach

/// A sandbox provider kept to some projects (`Only`), from some (`except`)
/// or from all (`nowhere`) is not offered, nor tried by `sandbox:auto`, nor
/// let named, where its reach leaves the work out.
#[test]
fn a_sandbox_providers_reach_hides_it_from_work_it_leaves_out() {
    let mut w = World::new();
    let cloud = provider(&mut w, "Cloud");
    let other = provider(&mut w, "Other");
    let lab = w.project("Lab");
    let open = w.project("Open");
    let outcome = w.outcome(&lab, "Release");
    let in_cloud = ExecTarget::Sandbox { provider: cloud.clone() };
    let in_other = ExecTarget::Sandbox { provider: other.clone() };
    let listed = target(format!("sandbox:{cloud},{other}"));
    let of_cloud = || ReachTarget::SandboxProvider { provider: cloud.clone() };

    // Narrowing past a project's target is refused, naming it.
    w.ok(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: lab.clone(), target: Some(listed.clone()) }));
    let refused = w.refused(w.member(), reach_set(of_cloud(), only(&[&open]), true));
    assert!(refused.to_string().contains("where the project Lab's threads run"), "{refused}");
    w.ok(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: lab.clone(), target: None }));

    // `Only`: Cloud serves Open alone.
    w.ok(w.member(), reach_set(of_cloud(), only(&[&open]), false));
    assert_eq!(workspace(&w).sandbox_providers.iter().find(|p| p.id == cloud).unwrap().reach, Some(only(&[&open])));
    let h = held(&w);
    let (lab_work, open_work) = (work_of(&w, Some(&lab)), work_of(&w, Some(&open)));
    let for_lab = offered(&h, Some(&lab_work));
    assert!(!for_lab.contains(&in_cloud) && for_lab.contains(&in_other), "{for_lab:?}");
    assert!(!for_lab.contains(&ExecTarget::SandboxAuto), "one provider left: nothing to try in order");
    assert!(offered(&h, Some(&open_work)).contains(&ExecTarget::SandboxAuto));
    assert!(h.places().check(&in_cloud, Some(&lab_work)).unwrap_err().contains("in reach of this work"));
    assert!(h.places().check_for_member(&in_cloud, Some(&lab_work)).unwrap_err().contains("Cloud does not reach"), "the member is told which");
    assert!(h.places().check(&listed, Some(&lab_work)).unwrap_err().contains("in reach of this work"));
    assert!(h.places().check(&ExecTarget::SandboxAuto, Some(&lab_work)).is_ok());
    let tried: Vec<SandboxProviderId> = thread_candidates_for(&ExecTarget::SandboxAuto, &h.ws.sandbox_providers, false, Some(&lab_work)).into_iter().map(|p| p.id.clone()).collect();
    assert_eq!(tried, vec![other.clone()]);
    let refused = w.refused(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: lab.clone(), target: Some(in_cloud.clone()) }));
    assert!(refused.to_string().contains("does not reach"), "{refused}");
    let mut task = item_under(&outcome, "In the cloud");
    task.target = Some(in_cloud.clone());
    assert!(w.refused(w.member(), Command::ItemFile(task)).to_string().contains("does not reach"));

    // `except`: Other serves every project but Lab, so no provider that
    // runs threads reaches Lab now.
    let but_lab = Reach { except: vec![lab.clone()], ..Reach::everywhere() };
    w.ok(w.member(), reach_set(ReachTarget::SandboxProvider { provider: other.clone() }, but_lab, false));
    let h = held(&w);
    let why = h.places().check(&ExecTarget::SandboxAuto, Some(&lab_work)).unwrap_err();
    assert!(why.contains("no sandbox provider that runs threads reaches this work"), "{why}");
    assert!(thread_candidates_for(&ExecTarget::SandboxAuto, &h.ws.sandbox_providers, false, Some(&lab_work)).is_empty());
    assert!(offered(&h, Some(&open_work)).contains(&in_other));

    // `nowhere`: Cloud serves no work at all, but the workspace's own
    // checks (no work named) still see it.
    w.ok(w.member(), reach_set(of_cloud(), Reach::nowhere(), false));
    let h = held(&w);
    assert!(!offered(&h, Some(&open_work)).contains(&in_cloud));
    assert!(offered(&h, None).contains(&in_cloud));
    // A reach left out, with no `inherit`, is refused: never widened.
    let bare: Command = serde_json::from_value(serde_json::json!({ "name": "reach.set", "args": { "target": { "kind": "sandbox_provider", "provider": cloud } } })).unwrap();
    let refused = w.refused(w.member(), bare);
    assert!(refused.to_string().contains("name `reach`"), "{refused}");
    // `inherit`: it serves every work again (no `reach` named).
    let inherit: Command = serde_json::from_value(serde_json::json!({ "name": "reach.set", "args": { "target": { "kind": "sandbox_provider", "provider": cloud }, "inherit": true } })).unwrap();
    w.ok(w.member(), inherit.clone());
    assert_eq!(workspace(&w).sandbox_providers.iter().find(|p| p.id == cloud).unwrap().reach, None);
    assert!(offered(&held(&w), Some(&lab_work)).contains(&in_cloud));
    assert!(matches!(w.ok(w.member(), inherit).output, Output::Skipped { .. }));
}

// ------------------------------------------------------- Step 4 fix round

/// P1-1: work a thread inside an Isolated VM files (with no target), hands
/// on, dispatches, starts from a playbook or moves never runs outside one,
/// even for a role the member pinned to the machine.
#[test]
fn work_from_inside_an_isolated_vm_never_runs_outside_one() {
    let mut w = World::new();
    let cloud = provider(&mut w, "Cloud");
    let mac = pair(&mut w, "MacBook Pro", 1);
    vm_ready(&mut w, &mac);
    let lab = w.project("Lab");
    let outcome = w.outcome(&lab, "Release");
    let mac_vm = target(format!("vm:{mac}"));
    let on_mac = target(format!("node:{mac}"));
    w.ok(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: lab.clone(), target: Some(mac_vm.clone()) }));
    let workhorse = w.project_role(&lab, ProjectRole::Workhorse);
    let operator = w.role("Operator", |r| {
        r.scope = Scope::Project { project: lab.clone() };
        r.target = Some(on_mac.clone());
    });
    let hive = w.hive(&lab);
    let worker = w.thread(Some(&lab), "Build it");

    // (a) Filed naming no target, for the role pinned to the Mac: pinned to
    // the filer's VM, and its worker runs there. For a role whose worker
    // runs in the VM anyway, none is pinned.
    let (filed, _) = w.file(World::agent(&worker), held_for(&outcome, "Drive the browser", &operator, true, None));
    assert_eq!(w.item(&filed).target, Some(mac_vm.clone()));
    if w.item(&filed).claim.is_none() {
        w.ok(w.member(), batch(&lab, BatchAction::Dispatch, vec![filed.clone()], None));
    }
    assert_eq!(thread_row(&w, &claimer(&w, &filed)).target, Some(mac_vm.clone()));
    // For a role whose worker runs in the VM anyway, that VM is written on
    // it too: re-targeting the role, or its VM going, never releases it.
    let (plain, _) = w.file(World::agent(&worker), held_for(&outcome, "Write it", &workhorse, false, None));
    assert_eq!(w.item(&plain).target, Some(mac_vm.clone()));

    // (b) Handed on to the role pinned to the Mac with its target cleared:
    // refused; keeping its VM, taken.
    vm_refused(&w.refused(World::agent(&worker), hold(&plain, &operator, None, true)));
    w.ok(World::agent(&worker), hold(&plain, &operator, None, false));
    assert_eq!(w.item(&plain).target, Some(mac_vm.clone()));

    // (c) A Hive in the VM dispatches (or holds for) the pinned role only
    // where the worker would run in a VM.
    let (held, _) = w.file(w.member(), held_for(&outcome, "Held", &operator, false, None));
    let done = w.ok(World::agent(&hive), batch(&lab, BatchAction::Dispatch, vec![held.clone()], None));
    assert!(matches!(&done.output, Output::Batched { succeeded: 0, .. }), "{:?}", done.output);
    assert!(w.item(&held).claim.is_none());
    let (other, _) = w.file(w.member(), held_for(&outcome, "Other", &workhorse, false, None));
    let held_for_operator = Command::ItemBatch(ItemBatch {
        retention_sources: Default::default(),
        project: Some(lab.clone()),
        action: BatchAction::Hold,
        items: vec![other.clone()],
        role: Some(operator.clone()),
        lease_ms: None,
        reason: None,
        recheck_condition: None,
        auto_dispatch: None,
        note: None,
        prompt: None,
        target: None,
    });
    let done = w.ok(World::agent(&hive), held_for_operator);
    assert!(matches!(&done.output, Output::Batched { succeeded: 0, .. }), "{:?}", done.output);
    assert_eq!(w.item(&other).holder, Holder::Agent { role: Some(workhorse.clone()) });
    let done = w.ok(World::agent(&hive), batch(&lab, BatchAction::Dispatch, vec![held.clone()], Some(mac_vm.clone())));
    assert!(matches!(&done.output, Output::Batched { succeeded: 1, .. }), "{:?}", done.output);

    // (d) A playbook it files: each step is pinned to its VM.
    let step = PlaybookStep {
        title: "Click through".into(),
        role: Some(operator.clone()),
        closes_on: ClosesOn::Manual,
        gate: Vec::new(),
        loops: false,
        waits_on: None,
        max_runs: None,
        side_by_side: Vec::new(),
        auto_dispatch: false,
        wait_rules: Vec::new(),
    };
    let book: PlaybookId = made(&w.ok(
        w.member(),
        Command::PlaybookCreate(PlaybookCreate { id: None, scope: Scope::Project { project: lab.clone() }, name: "QA".into(), guidance: String::new(), steps: vec![step] }),
    ));
    let filed = w.ok(World::agent(&hive), Command::PlaybookFile(PlaybookFile { playbook: book, outcome: outcome.clone(), title: "Login".into(), repeat: false }));
    let steps: Vec<ItemId> = serde_json::from_value(events_of(&filed.events, EventKind::PlaybookFiled)[0].detail["items"].clone()).unwrap();
    assert!(!steps.is_empty());
    for step in &steps {
        assert_eq!(w.item(step).target, Some(mac_vm.clone()), "{step}");
    }

    // (e) A thread in the VM by inheritance is not moved where it would run
    // outside one: by a thread in the VM, nor of its own.
    w.ok(w.member(), Command::WorkspaceSetTarget(SetTarget { target: Some(mac_vm.clone()) }));
    let cloudy = w.project("Cloudy");
    w.ok(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: cloudy.clone(), target: Some(ExecTarget::Sandbox { provider: cloud }) }));
    let home = w.thread(None, "Errands");
    let errand: ThreadId = made(&w.ok(World::agent(&home), Command::ThreadCreate(new_thread(None, "An errand"))));
    assert_eq!(thread_row(&w, &errand).target, None, "in the VM by where new runs start");
    let moved = |thread: &ThreadId| Command::ThreadMove(ThreadMove { thread: thread.clone(), project: Some(cloudy.clone()) });
    vm_refused(&w.refused(World::agent(&home), moved(&errand)));
    assert_eq!(thread_row(&w, &errand).project, None);
}

/// P1-2: a sandbox provider with no reach of its own serves every work, a
/// sealed compartment's included, as before reach was; an explicit reach
/// that does not name the compartment hides it there, and narrowing to it
/// past the sealed project's target is refused. S3-3: sealing a compartment
/// whose project runs in a provider that would no longer reach it is
/// refused.
#[test]
fn a_sealed_compartment_keeps_a_default_provider_and_an_explicit_reach_holds() {
    let mut w = World::new();
    let cloud = provider(&mut w, "Cloud");
    let in_cloud = ExecTarget::Sandbox { provider: cloud.clone() };
    let vault = w.project("Vault");
    let sealed: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Client".into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: vault.clone(), compartment: Some(sealed.clone()) }));
    let vault_work = work_of(&w, Some(&vault));
    assert!(vault_work.sealed());
    // No reach of its own: offered and named in the sealed project.
    let h = held(&w);
    assert!(offered(&h, Some(&vault_work)).contains(&in_cloud));
    assert!(h.places().check(&ExecTarget::SandboxAuto, Some(&vault_work)).is_ok());
    w.ok(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: vault.clone(), target: Some(in_cloud.clone()) }));
    // An explicit reach that leaves it out: refused past its target.
    let refused = w.refused(w.member(), reach_set(ReachTarget::SandboxProvider { provider: cloud.clone() }, Reach::everywhere(), true));
    assert!(refused.to_string().contains("where the project Vault's threads run"), "{refused}");
    w.ok(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: vault.clone(), target: None }));
    w.ok(w.member(), reach_set(ReachTarget::SandboxProvider { provider: cloud.clone() }, Reach::everywhere(), false));
    assert!(!offered(&held(&w), Some(&vault_work)).contains(&in_cloud));
    // One that names the compartment shows it again.
    let names = Reach { projects: ProjectReach::Compartments { compartments: vec![sealed.clone()] }, ..Reach::everywhere() };
    w.ok(w.member(), reach_set(ReachTarget::SandboxProvider { provider: cloud.clone() }, names, false));
    assert!(offered(&held(&w), Some(&vault_work)).contains(&in_cloud));

    // S3-3: an open project running in Cloud (reach: every open project) is
    // not sealed away from it.
    let open = w.project("Open");
    w.ok(w.member(), reach_set(ReachTarget::SandboxProvider { provider: cloud.clone() }, Reach::everywhere(), false));
    w.ok(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: open.clone(), target: Some(in_cloud.clone()) }));
    let later: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Later".into(), sealed: false })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: open.clone(), compartment: Some(later.clone()) }));
    let refused = w.refused(w.member(), Command::CompartmentUpdate(CompartmentUpdate { compartment: later, name: None, sealed: Some(true) }));
    assert!(refused.to_string().contains("target for its threads"), "{refused}");
}

/// P2-1: narrowing a machine's place narrows its Isolated VM while the VM
/// follows it: past a project's VM target it is refused; past a thread's,
/// refused unless forced, which clears it.
#[test]
fn narrowing_a_machines_place_holds_its_inheriting_vm() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    vm_ready(&mut w, &mac);
    let lab = w.project("Lab");
    let other = w.project("Other");
    let mac_vm = target(format!("vm:{mac}"));
    let place = w.store.all::<Place>().unwrap().into_iter().find(|p| p.node.as_ref() == Some(&mac)).unwrap().id;
    let narrow = |force: bool| reach_set(ReachTarget::Place { place: place.clone() }, only(&[&other]), force);
    w.ok(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: lab.clone(), target: Some(mac_vm.clone()) }));
    let refused = w.refused(w.member(), narrow(true));
    assert!(refused.to_string().contains("MacBook Pro's Isolated VM is used by"), "{refused}");
    w.ok(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: lab.clone(), target: None }));
    // Forced, failing closed: one with no Isolated VM to fall back on keeps
    // the machine's (refused there now); one whose project runs in another
    // machine's Isolated VM is cleared to it.
    let mini = pair(&mut w, "Mac mini", 2);
    vm_ready(&mut w, &mini);
    let ops = w.project("Ops");
    let t = w.thread(Some(&lab), "In the VM");
    let moves = w.thread(Some(&ops), "Moves on");
    w.ok(w.member(), set_thread(&t, Some(mac_vm.clone())));
    w.ok(w.member(), set_thread(&moves, Some(mac_vm.clone())));
    w.ok(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: ops.clone(), target: Some(target(format!("vm:{mini}"))) }));
    let refused = w.refused(w.member(), narrow(false));
    assert!(refused.to_string().contains("leaves out threads set to run there"), "{refused}");
    assert!(refused.to_string().contains("MacBook Pro's Isolated VM"), "{refused}");
    let forced = w.ok(w.member(), narrow(true));
    assert_eq!(thread_row(&w, &t).target, Some(mac_vm.clone()), "kept: clearing it would run it on no VM");
    assert_eq!(thread_row(&w, &moves).target, None);
    assert_eq!(kept_of(&forced), ids(&[&t]));
    assert_eq!(cleared_of(&forced), ids(&[&moves]));
    assert!(held(&w).places().check(&mac_vm, Some(&work_of(&w, Some(&lab)))).is_err(), "the kept target still refuses its work");
    // The place edited again, unforced: the kept thread, left out already,
    // holds up nothing (Review 1 P2-1).
    let again = w.ok(w.member(), reach_set(ReachTarget::Place { place: place.clone() }, only(&[&other, &ops]), false));
    assert!(kept_of(&again).is_empty());
    assert!(cleared_of(&again).is_empty());
    assert_eq!(thread_row(&w, &t).target, Some(mac_vm.clone()));
}

/// S3-1: a compartment named by an Isolated VM's or a sandbox provider's
/// own reach is not removed. S3-2: a task moved into a project its one-off
/// target does not reach loses that target, and says so.
#[test]
fn a_compartment_named_by_a_vm_or_provider_stays_and_a_moved_task_drops_an_unreached_target() {
    let mut w = World::new();
    let cloud = provider(&mut w, "Cloud");
    let mac = pair(&mut w, "MacBook Pro", 1);
    vm_ready(&mut w, &mac);
    let client: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Client".into(), sealed: false })));
    let names = Reach { projects: ProjectReach::Compartments { compartments: vec![client.clone()] }, threads: ThreadReach::None, lines: Vec::new(), except: Vec::new() };
    w.ok(w.member(), reach_set(ReachTarget::NodeVm { node: mac.clone() }, names.clone(), false));
    let refused = w.refused(w.member(), Command::CompartmentRemove(OnCompartment { compartment: client.clone() }));
    assert!(refused.to_string().contains("MacBook Pro's Isolated VM"), "{refused}");
    w.ok(w.member(), Command::ReachSet(ReachSet { target: ReachTarget::NodeVm { node: mac.clone() }, reach: Some(Reach::default()), force: false, inherit: true }));
    w.ok(w.member(), reach_set(ReachTarget::SandboxProvider { provider: cloud.clone() }, names, false));
    let refused = w.refused(w.member(), Command::CompartmentRemove(OnCompartment { compartment: client.clone() }));
    assert!(refused.to_string().contains("Cloud"), "{refused}");

    // S3-2: moved into a project its VM does not reach, whose own threads
    // run in another VM, it drops its target. N1: into one where it would
    // run less isolated, the move is refused.
    let vps = pair(&mut w, "Hetzner CPX41", 2);
    vm_ready(&mut w, &vps);
    let lab = w.project("Lab");
    let elsewhere = w.project("Elsewhere");
    let plain = w.project("Plain");
    w.ok(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: elsewhere.clone(), target: Some(target(format!("vm:{vps}"))) }));
    let outcome = w.outcome(&lab, "Release");
    w.ok(w.member(), reach_set(ReachTarget::NodeVm { node: mac.clone() }, only(&[&lab]), false));
    let mut task = item_under(&outcome, "In the VM");
    task.target = Some(target(format!("vm:{mac}")));
    let (item, _) = w.file(w.member(), task);
    let refused = w.refused(w.member(), Command::ItemMove(ItemMove { item: item.clone(), outcome: None, project: Some(plain), rank: None }));
    assert!(refused.to_string().contains("would run less isolated"), "{refused}");
    assert_eq!(w.item(&item).target, Some(target(format!("vm:{mac}"))));
    let moved = w.ok(w.member(), Command::ItemMove(ItemMove { item: item.clone(), outcome: None, project: Some(elsewhere.clone()), rank: None }));
    assert_eq!(w.item(&item).target, None);
    let said = events_of(&moved.events, EventKind::ItemTargetSet);
    assert_eq!(said.len(), 1);
    assert_eq!(said[0].detail["why"], "moved to another project");
}

/// R2-P1-2: a task filed from inside an Isolated VM for a role pinned to
/// the machine keeps its VM target when the VM is turned off, and no
/// worker starts on the machine.
#[test]
fn a_vm_pinned_task_keeps_its_vm_when_it_goes_and_never_starts_on_the_machine() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    vm_ready(&mut w, &mac);
    let lab = w.project("Lab");
    let outcome = w.outcome(&lab, "Release");
    let mac_vm = target(format!("vm:{mac}"));
    w.ok(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: lab.clone(), target: Some(mac_vm.clone()) }));
    let operator = w.role("Operator", |r| {
        r.scope = Scope::Project { project: lab.clone() };
        r.target = Some(target(format!("node:{mac}")));
    });
    let worker = w.thread(Some(&lab), "Build it");
    let (task, _) = w.file(World::agent(&worker), held_for(&outcome, "Drive the browser", &operator, false, None));
    assert_eq!(w.item(&task).target, Some(mac_vm.clone()));
    w.ok(w.member(), Command::NodeVmConfigure(NodeVmConfigure { node: mac.clone(), enabled: Some(false), idle_sleep_ms: None, memory_mb: None, max_vms: None, cpus: None, network: None }));
    assert_eq!(w.item(&task).target, Some(mac_vm), "kept: clearing it would run it on the Mac");
    let done = w.ok(w.member(), batch(&lab, BatchAction::Dispatch, vec![task.clone()], None));
    assert!(matches!(&done.output, Output::Batched { succeeded: 0, .. }), "{:?}", done.output);
    assert!(w.item(&task).claim.is_none(), "no worker started on the Mac");
}

/// R2-P1-1: a thread that has run in a cloud sandbox of its own stays in a
/// sandbox (until threads move with what they carry): never set onto a
/// machine or into an Isolated VM, by itself or the member, nor cleared to
/// one; another sandbox takes it. Before it has run, it goes where it is
/// set.
/// Review 1 M4: a thread that has run in a cloud sandbox of its own is
/// moved, by the member, into a project whose threads run on the Mac (the
/// Slice 1 `SANDBOX_STAYS` gate on `thread.move` is gone): its next turn
/// runs there, its conversation carried.
#[test]
fn a_sandbox_thread_is_moved_into_a_project_on_a_machine() {
    let mut w = World::new();
    let cloud = provider(&mut w, "Cloud");
    let mac = pair(&mut w, "MacBook Pro", 1);
    w.ok(w.member(), Command::WorkspaceSetTarget(SetTarget { target: Some(ExecTarget::Sandbox { provider: cloud.clone() }) }));
    // The member's own thread, outside any project and with no role.
    let t = w.thread(None, "In the cloud");
    assert_eq!(thread_row(&w, &t).role, None);
    w.hub(Command::HubTurnWanted(TurnWanted { thread: t.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    let turn = thread_row(&w, &t).turn.unwrap();
    w.hub(Command::HubTurnStarted(TurnStart { thread: t.clone(), turn: turn.clone(), node: None, harness: None, model: None, after: None, place: None, message: None, sandbox_provider: Some(cloud.clone()), sandbox_workspace: None, in_vm: false, node_begun: false })).unwrap();
    w.hub(Command::HubTurnEnd(TurnEnd { thread: t.clone(), turn: Some(turn), how: HowEnded::Completed, reason: None })).unwrap();
    assert!(thread_row(&w, &t).last_turn.is_some() && thread_row(&w, &t).node.is_none());
    let machines = w.project("On the Mac");
    w.ok(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: machines.clone(), target: Some(target(format!("node:{mac}"))) }));
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: t.clone(), project: Some(machines.clone()) }));
    assert_eq!(thread_row(&w, &t).project, Some(machines));
}

/// Review 1 M4: a thread inside an Isolated VM that tries to move itself out
/// with something to go on with is refused (`VM_CONFINED`), and nothing is
/// queued for it.
#[test]
fn a_vm_thread_moving_itself_out_with_continue_with_is_refused_and_queues_nothing() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    vm_ready(&mut w, &mac);
    let t = w.thread(None, "Boxed");
    w.ok(w.member(), set_thread(&t, Some(target(format!("vm:{mac}")))));
    for out in [Some(target(format!("node:{mac}"))), None] {
        let jump = Command::ThreadSetTarget(ThreadSetTarget { thread: t.clone(), target: out, continue_with: Some("go on outside".into()) });
        let refused = w.refused(World::agent(&t), jump);
        assert!(refused.to_string().contains(pill_proto::targets::VM_CONFINED), "{refused}");
        assert!(thread_row(&w, &t).queued.is_empty(), "nothing queued for a refused move");
        assert_eq!(thread_row(&w, &t).target, Some(target(format!("vm:{mac}"))));
    }
}

/// Thread Mobility Slice 2 (was Slice 1's `SANDBOX_STAYS`): a thread that
/// has run in a cloud sandbox of its own moves onto a machine, into an
/// Isolated VM or into another sandbox, by itself or by the member, and
/// clears its own target to a project's on the Mac: its conversation goes
/// with it.
#[test]
fn a_thread_that_has_run_in_its_own_sandbox_moves_anywhere_that_reaches_it() {
    let mut w = World::new();
    let cloud = provider(&mut w, "Cloud");
    let other = provider(&mut w, "Other");
    let mac = pair(&mut w, "MacBook Pro", 1);
    vm_ready(&mut w, &mac);
    let lab = w.project("Lab");
    let in_cloud = ExecTarget::Sandbox { provider: cloud.clone() };
    w.ok(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: lab.clone(), target: Some(in_cloud.clone()) }));
    let t = w.thread(Some(&lab), "In the cloud");
    // A turn in its own sandbox, ended.
    w.hub(Command::HubTurnWanted(TurnWanted { thread: t.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    let turn = thread_row(&w, &t).turn.unwrap();
    w.hub(Command::HubTurnStarted(TurnStart { thread: t.clone(), turn: turn.clone(), node: None, harness: None, model: None, after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false, node_begun: false })).unwrap();
    w.hub(Command::HubTurnEnd(TurnEnd { thread: t.clone(), turn: Some(turn), how: HowEnded::Completed, reason: None })).unwrap();
    assert!(thread_row(&w, &t).last_turn.is_some() && thread_row(&w, &t).node.is_none());
    for to in [target(format!("node:{mac}")), target(format!("vm:{mac}"))] {
        for by in [World::agent(&t), w.member()] {
            w.ok(by, set_thread(&t, Some(to.clone())));
            assert_eq!(thread_row(&w, &t).target, Some(to.clone()));
            // Out of an Isolated VM again is the member's (`VM_CONFINED`).
            w.ok(w.member(), set_thread(&t, None));
        }
    }
    // Into another sandbox, and cleared to where its project runs.
    w.ok(World::agent(&t), set_thread(&t, Some(ExecTarget::Sandbox { provider: other.clone() })));
    w.ok(World::agent(&t), set_thread(&t, None));
    // Cleared to its project's, now the Mac.
    w.ok(World::agent(&t), set_thread(&t, Some(in_cloud.clone())));
    w.ok(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: lab.clone(), target: Some(target(format!("node:{mac}"))) }));
    w.ok(World::agent(&t), set_thread(&t, None));
    // It still starts one-off work on the Mac.
    let on_mac: ThreadId = made(&w.ok(World::agent(&t), create_at(Some(&lab), "On the Mac", Some(target(format!("node:{mac}"))))));
    assert_eq!(thread_row(&w, &on_mac).target, Some(target(format!("node:{mac}"))));
}

// ------------------------------------------------------- forced reach, failing closed (N1-b)

/// A forced reach that narrows a machine's Isolated VM past threads set to
/// run there never takes one out of a VM: one that would fall back onto
/// the bare machine it lives on, or into a cloud sandbox, keeps its own
/// target (and is refused there), and only one that would still run in
/// another Isolated VM is cleared. Unforced, the refusal says which.
#[test]
fn a_forced_vm_reach_never_takes_a_thread_out_of_its_vm() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    let mini = pair(&mut w, "Mac mini", 2);
    vm_ready(&mut w, &mac);
    vm_ready(&mut w, &mini);
    let cloud = provider(&mut w, "Cloud");
    let lab = w.project("Lab");
    let open = w.project("Open");
    let mac_vm = target(format!("vm:{mac}"));
    let mini_vm = target(format!("vm:{mini}"));
    let of_vm = || ReachTarget::NodeVm { node: mac.clone() };
    let boxed = w.role("Boxed", |r| {
        r.scope = Scope::Project { project: lab.clone() };
        r.target = Some(mini_vm.clone());
    });

    // VM -> another machine's VM (its role's): cleared, so forcing clears all.
    let to_mini = w.thread_in(&lab, &boxed, "To the mini");
    w.ok(w.member(), set_thread(&to_mini, Some(mac_vm.clone())));
    let refused = w.refused(w.member(), reach_set(of_vm(), only(&[&open]), false));
    assert!(refused.to_string().contains("leaves out threads set to run there"), "{refused}");
    assert!(refused.to_string().contains("force it to clear where they run"), "{refused}");

    // VM -> a cloud sandbox (its project's): kept. VM -> the Mac it lives
    // on (the sandbox it inherits is one it cannot run in): kept.
    w.ok(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: lab.clone(), target: Some(ExecTarget::Sandbox { provider: cloud.clone() }) }));
    let to_cloud = w.thread(Some(&lab), "To the cloud");
    let on_mac = w.thread(Some(&lab), "On the Mac");
    for t in [&to_cloud, &on_mac] {
        w.ok(w.member(), set_thread(t, Some(mac_vm.clone())));
    }
    ran(&mut w, &on_mac, Some(&mac), None);
    assert_eq!(thread_row(&w, &on_mac).node, Some(mac.clone()));
    let refused = w.refused(w.member(), reach_set(of_vm(), only(&[&open]), false));
    assert!(refused.to_string().contains("leaves out threads set to run there"), "{refused}");
    assert!(refused.to_string().ends_with("; force it to clear what can move and keep the rest blocked there"), "{refused}");

    let forced = w.ok(w.member(), reach_set(of_vm(), only(&[&open]), true));
    assert_eq!(kept_of(&forced), ids(&[&to_cloud, &on_mac]));
    assert_eq!(cleared_of(&forced), ids(&[&to_mini]), "no entry for a kept thread");
    assert_eq!(thread_row(&w, &to_mini).target, None);
    for t in [&to_cloud, &on_mac] {
        assert_eq!(thread_row(&w, t).target, Some(mac_vm.clone()));
    }
    // A kept target still refuses the work it no longer reaches.
    let why = held(&w).places().check(&mac_vm, Some(&work_of(&w, Some(&lab)))).unwrap_err();
    assert!(why.contains("Isolated VM does not reach"), "{why}");

    // Widened, unforced: the kept threads, left out already, hold up
    // nothing (Review 1 P2-1).
    let ops = w.project("Ops");
    let widened = w.ok(w.member(), reach_set(of_vm(), only(&[&open, &ops]), false));
    assert!(kept_of(&widened).is_empty());
    assert!(cleared_of(&widened).is_empty());
    // Narrowed again past a thread it reached: only that one is named, and
    // with every one named kept, the refusal says so; forced, nothing is
    // cleared and only it is kept.
    let in_open = w.thread(Some(&open), "In Open");
    w.ok(w.member(), set_thread(&in_open, Some(mac_vm.clone())));
    let refused = w.refused(w.member(), reach_set(of_vm(), Reach::nowhere(), false));
    let said = refused.to_string();
    assert!(said.ends_with("; force it to keep them blocked there"), "{said}");
    assert!(said.contains("In Open") && !said.contains("To the cloud") && !said.contains("On the Mac"), "{said}");
    let forced = w.ok(w.member(), reach_set(of_vm(), Reach::nowhere(), true));
    assert_eq!(kept_of(&forced), ids(&[&in_open]));
    assert!(cleared_of(&forced).is_empty());
    for t in [&to_cloud, &on_mac, &in_open] {
        assert_eq!(thread_row(&w, t).target, Some(mac_vm.clone()));
    }
}

/// A forced reach that narrows a sandbox provider past threads set to run
/// there never takes one out of isolation, nor clears one that would run
/// right back there: one falling back onto a machine or nowhere keeps its
/// own target, as does one living on the Mac (an inherited sandbox it
/// cannot run in leaves it there) and one living in the provider's own
/// sandbox (`Bound::Sandbox` with no sandbox inherited). One that would
/// still run in another sandbox or an Isolated VM is cleared.
#[test]
fn a_forced_provider_reach_never_takes_a_sandbox_thread_out_of_isolation() {
    let mut w = World::new();
    let cloud = provider(&mut w, "Cloud");
    let other = provider(&mut w, "Other");
    let vps = pair(&mut w, "VPS", 1);
    let mac = pair(&mut w, "MacBook Pro", 2);
    vm_ready(&mut w, &vps);
    let open = w.project("Open");
    let lab = w.project("Lab");
    let on_the_mac = w.project("On the Mac");
    let to_other = w.project("To Other");
    let to_vps = w.project("To the VPS");
    let in_cloud = ExecTarget::Sandbox { provider: cloud.clone() };
    let of_cloud = || ReachTarget::SandboxProvider { provider: cloud.clone() };

    let bare = w.thread(Some(&lab), "Nowhere else");
    let to_mac = w.thread(Some(&on_the_mac), "To the Mac");
    let mac_bound = w.thread(Some(&to_other), "Lives on the Mac");
    let cloud_vps = w.thread(Some(&to_vps), "Lives in Cloud, project on the VPS");
    let cloud_other = w.thread(Some(&to_other), "Lives in Cloud, project in Other");
    let unrun_vps = w.thread(Some(&to_vps), "Never ran, project on the VPS");
    for t in [&bare, &to_mac, &mac_bound, &cloud_vps, &cloud_other, &unrun_vps] {
        w.ok(w.member(), set_thread(t, Some(in_cloud.clone())));
    }
    ran(&mut w, &mac_bound, Some(&mac), None);
    for t in [&cloud_vps, &cloud_other] {
        ran(&mut w, t, None, Some(&cloud));
        assert_eq!(thread_row(&w, t).sandbox_provider, Some(cloud.clone()), "lives in Cloud's sandbox");
    }
    assert_eq!(thread_row(&w, &mac_bound).node, Some(mac.clone()));
    for (project, to) in [(&on_the_mac, format!("node:{mac}")), (&to_other, format!("sandbox:{other}")), (&to_vps, format!("vm:{vps}"))] {
        w.ok(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: project.clone(), target: Some(target(to)) }));
    }

    let refused = w.refused(w.member(), reach_set(of_cloud(), only(&[&open]), false));
    assert!(refused.to_string().contains("leaves out threads set to run there"), "{refused}");
    assert!(refused.to_string().ends_with("; force it to clear what can move and keep the rest blocked there"), "{refused}");

    let forced = w.ok(w.member(), reach_set(of_cloud(), only(&[&open]), true));
    assert_eq!(kept_of(&forced), ids(&[&bare, &to_mac, &mac_bound, &cloud_vps]));
    assert_eq!(cleared_of(&forced), ids(&[&cloud_other, &unrun_vps]), "no entry for a kept thread");
    for t in [&bare, &to_mac, &mac_bound, &cloud_vps] {
        assert_eq!(thread_row(&w, t).target, Some(in_cloud.clone()));
    }
    for t in [&cloud_other, &unrun_vps] {
        assert_eq!(thread_row(&w, t).target, None);
    }
    // A kept target still refuses the work it no longer reaches.
    let why = held(&w).places().check(&in_cloud, Some(&work_of(&w, Some(&lab)))).unwrap_err();
    assert!(why.contains("in reach of this work"), "{why}");
    // Narrowed again, unforced: those kept, left out already, hold up
    // nothing (Review 1 P2-1).
    let again = w.ok(w.member(), reach_set(of_cloud(), Reach::nowhere(), false));
    assert!(kept_of(&again).is_empty());
    assert!(cleared_of(&again).is_empty());
}

/// Review 1 m2: a list of sandboxes naming the provider counts as set to
/// run there; a thread living on a provider's pool sandbox falls back onto
/// that provider (`Bound::Node` with its sandbox) and is kept; one set to
/// run in an Isolated VM that is also where new runs start is kept (it
/// would run right back there); and a reach that clears every one it names
/// says it kept none (`kept: []`).
#[test]
fn a_forced_reach_reads_lists_pool_sandboxes_and_where_new_runs_start() {
    let mut w = World::new();
    let cloud = provider(&mut w, "Cloud");
    let other = provider(&mut w, "Other");
    let mac = pair(&mut w, "MacBook Pro", 1);
    let mini = pair(&mut w, "Mac mini", 2);
    vm_ready(&mut w, &mac);
    vm_ready(&mut w, &mini);
    let pool = pair(&mut w, "bt-1f2e", 3);
    w.hub(Command::HubNodeReported(NodeReported { node: pool.clone(), os: "Ubuntu 24.04".into(), sandbox: Some(cloud.clone()), capacity: None, threads_dir: None, home: None })).unwrap();
    assert_eq!(node_row(&w, &pool).sandbox, Some(cloud.clone()));
    let lab = w.project("Lab");
    let open = w.project("Open");
    let mac_vm = target(format!("vm:{mac}"));
    let listed = target(format!("sandbox:{cloud},{other}"));
    let in_cloud = ExecTarget::Sandbox { provider: cloud.clone() };
    let elsewhere = w.role("Elsewhere", |r| {
        r.scope = Scope::Project { project: lab.clone() };
        r.target = Some(ExecTarget::Sandbox { provider: other.clone() });
    });
    let boxed = w.role("Boxed", |r| {
        r.scope = Scope::Project { project: lab.clone() };
        r.target = Some(target(format!("vm:{mini}")));
    });

    // (a) A list naming Cloud: cleared onto Other (its role's), kept with
    // nowhere isolated to go. (b) On Cloud's pool sandbox, with Other
    // inherited: it cannot run there, so it falls back onto Cloud: kept.
    let list_moves = w.thread_in(&lab, &elsewhere, "List, moves to Other");
    let list_kept = w.thread(Some(&lab), "List, nowhere else");
    let on_pool = w.thread_in(&lab, &elsewhere, "On Cloud's pool");
    for t in [&list_moves, &list_kept] {
        w.ok(w.member(), set_thread(t, Some(listed.clone())));
    }
    w.ok(w.member(), set_thread(&on_pool, Some(in_cloud.clone())));
    bind(&mut w, &on_pool, &pool);
    let of_cloud = ReachTarget::SandboxProvider { provider: cloud.clone() };
    let forced = w.ok(w.member(), reach_set(of_cloud, only(&[&open]), true));
    assert_eq!(kept_of(&forced), ids(&[&list_kept, &on_pool]));
    assert_eq!(cleared_of(&forced), ids(&[&list_moves]));
    assert_eq!(thread_row(&w, &list_kept).target, Some(listed.clone()));
    assert_eq!(thread_row(&w, &on_pool).target, Some(in_cloud.clone()));
    assert_eq!(thread_row(&w, &list_moves).target, None);

    // (d) Every one named cleared: `kept` is there, and empty.
    let vm_moves = w.thread_in(&lab, &boxed, "VM, moves to the mini");
    w.ok(w.member(), set_thread(&vm_moves, Some(mac_vm.clone())));
    let of_vm = || ReachTarget::NodeVm { node: mac.clone() };
    let forced = w.ok(w.member(), reach_set(of_vm(), only(&[&open]), true));
    assert_eq!(events_of(&forced.events, EventKind::ReachSet)[0].detail["kept"], serde_json::json!([]));
    assert_eq!(cleared_of(&forced), ids(&[&vm_moves]));

    // (c) Where new runs start is the Mac's Isolated VM: one set to run
    // there with nothing else to inherit would run right back there: kept.
    w.ok(w.member(), Command::WorkspaceSetTarget(SetTarget { target: Some(mac_vm.clone()) }));
    let vm_default = w.thread(Some(&open), "VM, as new runs start");
    w.ok(w.member(), set_thread(&vm_default, Some(mac_vm.clone())));
    let forced = w.ok(w.member(), reach_set(of_vm(), Reach::nowhere(), true));
    assert_eq!(kept_of(&forced), ids(&[&vm_default]));
    assert!(cleared_of(&forced).is_empty(), "no entry for a kept thread");
    assert_eq!(thread_row(&w, &vm_default).target, Some(mac_vm.clone()));
}
