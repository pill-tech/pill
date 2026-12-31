//! Fail-loudly target parity, residuals M4 and M5
//! (`itm_01MAEM8C15JJV5KNRAPCW15RJD`).
//!
//! M4: a task moved into another project keeps a one-off target that is
//! gone or cannot run now (a node missing or revoked, a provider removed,
//! an Isolated VM off), so its start fails loudly where it is set; only a
//! live target whose reach leaves the new project's work out is dropped
//! (or the move refused when dropping it would run the task less
//! isolated).
//!
//! M5: a worker the hub starts by itself, or an `item.batch` dispatch
//! starts, with no target named for it inherits its role's, its project's
//! or the workspace's target. One it cannot run at refuses the start before
//! any worker thread or claim is made, saying why and where it is set; a
//! target named by the task, the dispatch or a place it must run at still
//! starts it.
//!
//! Run with `cargo test -p pill-record --test places target_parity_m4_m5::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::vm::*;
use pill_proto::*;

fn pair(w: &mut World, name: &str, n: u8) -> NodeId {
    made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: name.into(), public_key: format!("sha256:{}", format!("{n:02x}").repeat(32)) })))
}

/// The node's machine runs an Isolated VM, and says so.
fn vm_ready(w: &mut World, node: &NodeId) {
    let report = VmReport { available: true, reason: None, driver: VmDriverKind::VirtualizationFramework, settings: VmSettings::default(), active: Vec::new() };
    w.hub(Command::HubNodeVmReported(NodeVmReported { node: node.clone(), report })).unwrap();
}

fn vm_off(w: &mut World, node: &NodeId) {
    w.ok(w.member(), Command::NodeVmConfigure(NodeVmConfigure { node: node.clone(), enabled: Some(false), idle_sleep_ms: None, memory_mb: None, max_vms: None, cpus: None, network: None }));
}

fn revoke(w: &mut World, node: &NodeId) {
    w.ok(w.member(), Command::NodeRevoke(OnNode { node: node.clone() }));
}

fn target(text: impl AsRef<str>) -> ExecTarget {
    text.as_ref().parse().unwrap()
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
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers.into_iter().find(|p| p.name == name).expect("the provider added").id
}

fn remove(w: &mut World, provider: &SandboxProviderId) {
    w.ok(w.member(), Command::SandboxProviderRemove(OnSandboxProvider { provider: provider.clone() }));
}

/// The place made with a paired machine.
fn place_of(w: &World, node: &NodeId) -> PlaceId {
    w.store.all::<Place>().unwrap().into_iter().find(|p| p.node.as_ref() == Some(node)).expect("a paired machine has its place").id
}

fn thread_row(w: &World, thread: &ThreadId) -> Thread {
    w.store.find::<Thread>(thread.as_str()).unwrap().unwrap()
}

/// Who a reach serves: these projects alone, and no thread outside them.
fn only(projects: &[&ProjectId]) -> Reach {
    Reach { projects: ProjectReach::Only { projects: projects.iter().map(|p| (*p).clone()).collect() }, threads: ThreadReach::None, lines: Vec::new(), except: Vec::new() }
}

fn reach_set(w: &mut World, on: ReachTarget, reach: Reach) {
    w.ok(w.member(), Command::ReachSet(ReachSet { target: on, reach: Some(reach), force: false, inherit: false }));
}

fn set_role_target(role: &RoleId, to: ExecTarget) -> Command {
    Command::RoleUpdate(RoleUpdate {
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
        target: Some(to),
        clear: Vec::new(),
        context_window: None,
        auto_compact_cold_over: None,
        auto_rotate_over: None,
        prompt_cache_ttl: None,
        speed: None,
        source: None,
    })
}

/// A task held for `holder`, started by the hub unless `auto` is false.
fn task(outcome: &OutcomeId, title: &str, holder: Holder, auto: bool, to: Option<ExecTarget>, place: Option<&PlaceId>) -> ItemFile {
    let mut file = item_under(outcome, title);
    file.holder = Some(holder);
    file.auto_dispatch = Some(auto);
    file.target = to;
    file.place = place.cloned();
    file
}

fn for_role(role: &RoleId) -> Holder {
    Holder::Agent { role: Some(role.clone()) }
}

fn filed(applied: &Applied) -> ItemId {
    match &applied.output {
        Output::Filed { item, .. } => item.clone(),
        other => panic!("filing gave {other:?}"),
    }
}

fn dispatch(project: &ProjectId, items: Vec<ItemId>, role: Option<&RoleId>, to: Option<ExecTarget>) -> Command {
    Command::ItemBatch(ItemBatch {
        retention_sources: Default::default(),
        project: Some(project.clone()),
        action: BatchAction::Dispatch,
        items,
        role: role.cloned(),
        lease_ms: None,
        reason: None,
        recheck_condition: None,
        auto_dispatch: None,
        note: None,
        prompt: None,
        target: to,
    })
}

fn results(applied: &Applied) -> &[BatchResult] {
    match &applied.output {
        Output::Batched { results, .. } => results,
        other => panic!("{other:?}"),
    }
}

fn claimer(w: &World, item: &ItemId) -> ThreadId {
    w.item(item).claim.map(|c| c.thread).unwrap_or_else(|| panic!("{item} is not claimed"))
}

fn threads_in(w: &World, role: &RoleId) -> usize {
    w.store.all::<Thread>().unwrap().into_iter().filter(|t| t.role.as_ref() == Some(role)).count()
}

fn move_to(item: &ItemId, project: &ProjectId) -> Command {
    Command::ItemMove(ItemMove { item: item.clone(), outcome: None, project: Some(project.clone()), rank: None })
}

// ------------------------------------------------------------------- M4

/// A task moved into another project keeps a one-off target that is gone
/// or cannot run now, even where clearing it would leave the task to run
/// less isolated: nothing said, nothing refused, so its start fails loudly
/// there. A live target whose reach leaves the new project's work out is
/// dropped ("moved to another project"): a machine's by its place's reach,
/// an Isolated VM's by its reach even while it is off, a provider's, a list
/// of providers' when any one leaves it out, `sandbox:auto` when no
/// provider that runs threads reaches it. Where dropping it would run the
/// task less isolated, the move is refused.
#[test]
fn a_moved_task_keeps_a_gone_target_and_drops_only_a_live_one_that_no_longer_reaches() {
    let mut w = World::new();
    let cloud = provider(&mut w, "Cloud");
    let gone = provider(&mut w, "Gone");
    let mac = pair(&mut w, "MacBook Pro", 1);
    let studio = pair(&mut w, "Studio", 2);
    let old = pair(&mut w, "Old laptop", 3);
    let vps = pair(&mut w, "Hetzner CPX41", 4);
    for node in [&mac, &studio, &old, &vps] {
        vm_ready(&mut w, node);
    }
    let lab = w.project("Lab");
    let elsewhere = w.project("Elsewhere");
    let plain = w.project("Plain");
    // Elsewhere's own threads run in an Isolated VM: a target dropped there
    // never leaves a task to run less isolated. Plain names none.
    w.ok(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: elsewhere.clone(), target: Some(target(format!("vm:{vps}"))) }));
    // The Studio (its machine and so its VM) and Cloud serve Lab alone.
    let studio_place = place_of(&w, &studio);
    reach_set(&mut w, ReachTarget::Place { place: studio_place }, only(&[&lab]));
    reach_set(&mut w, ReachTarget::SandboxProvider { provider: cloud.clone() }, only(&[&lab]));
    let outcome = w.outcome(&lab, "Release");
    let file = |w: &mut World, title: &str, to: ExecTarget| -> ItemId {
        let (item, _) = w.file(w.member(), task(&outcome, title, Holder::None, false, Some(to), None));
        item
    };
    let revoked_node = file(&mut w, "On the old laptop", target(format!("node:{old}")));
    let revoked_vm = file(&mut w, "In the old laptop's VM", target(format!("vm:{old}")));
    let off_vm = file(&mut w, "In the Mac's VM", target(format!("vm:{mac}")));
    let removed = file(&mut w, "In Gone's sandbox", ExecTarget::Sandbox { provider: gone.clone() });
    let on_studio = file(&mut w, "On the Studio", target(format!("node:{studio}")));
    let studio_vm = file(&mut w, "In the Studio's VM", target(format!("vm:{studio}")));
    let in_cloud = file(&mut w, "In Cloud", ExecTarget::Sandbox { provider: cloud.clone() });
    let in_cloud_too = file(&mut w, "In Cloud too", ExecTarget::Sandbox { provider: cloud.clone() });
    let in_auto = file(&mut w, "In any sandbox", ExecTarget::SandboxAuto);

    revoke(&mut w, &old);
    vm_off(&mut w, &mac);
    remove(&mut w, &gone);
    // The Studio's VM off too: reach alone still drops it below.
    vm_off(&mut w, &studio);

    // Gone or off: kept as set, moved even where dropping it would run the
    // task less isolated (Plain names no target).
    for (item, was) in [
        (&revoked_node, target(format!("node:{old}"))),
        (&revoked_vm, target(format!("vm:{old}"))),
        (&off_vm, target(format!("vm:{mac}"))),
        (&removed, ExecTarget::Sandbox { provider: gone.clone() }),
    ] {
        assert_eq!(w.item(item).target.as_ref(), Some(&was), "kept before the move");
        let moved = w.ok(w.member(), move_to(item, &plain));
        assert_eq!(w.item(item).project.as_ref(), Some(&plain));
        assert_eq!(w.item(item).target, Some(was), "kept: its start fails loudly");
        assert!(events_of(&moved.events, EventKind::ItemTargetSet).is_empty(), "nothing said: {:?}", moved.events);
    }

    // Live, and its reach leaves the new project out: dropped, and said.
    // The Studio's VM is off and out of reach; Cloud is the one provider
    // left that runs threads, so `sandbox:auto` reaches Lab alone.
    for item in [&on_studio, &studio_vm, &in_cloud, &in_auto] {
        let was = w.item(item).target.clone().expect("set");
        let moved = w.ok(w.member(), move_to(item, &elsewhere));
        assert_eq!(w.item(item).target, None, "{was} no longer reaches Elsewhere");
        let said = events_of(&moved.events, EventKind::ItemTargetSet);
        assert_eq!(said.len(), 1, "{said:?}");
        assert_eq!(said[0].detail["why"], "moved to another project");
        assert_eq!(said[0].detail["was"], serde_json::to_value(&was).unwrap());
    }

    // A machine's by its place's reach, into a project with no target: it
    // runs no less isolated without it, so it is dropped.
    let on_studio_again = file(&mut w, "On the Studio again", target(format!("node:{studio}")));
    w.ok(w.member(), move_to(&on_studio_again, &plain));
    assert_eq!(w.item(&on_studio_again).target, None);

    // Live, out of reach, and dropping it would run it less isolated:
    // refused, the target kept.
    let refused = w.refused(w.member(), move_to(&in_cloud_too, &plain));
    assert!(refused.to_string().contains("would run less isolated"), "{refused}");
    assert_eq!(w.item(&in_cloud_too).target, Some(ExecTarget::Sandbox { provider: cloud.clone() }));
    assert_eq!(w.item(&in_cloud_too).project.as_ref(), Some(&lab));

    // Providers tried in order: dropped when any one leaves the project
    // out, kept when each reaches it.
    let spare = provider(&mut w, "Spare");
    let backup = provider(&mut w, "Backup");
    let chain_out = file(&mut w, "Cloud, then Spare", target(format!("sandbox:{cloud},{spare}")));
    let chain_in = file(&mut w, "Spare, then Backup", target(format!("sandbox:{spare},{backup}")));
    let moved = w.ok(w.member(), move_to(&chain_out, &elsewhere));
    assert_eq!(w.item(&chain_out).target, None);
    assert_eq!(events_of(&moved.events, EventKind::ItemTargetSet).len(), 1);
    let moved = w.ok(w.member(), move_to(&chain_in, &elsewhere));
    assert_eq!(w.item(&chain_in).target, Some(target(format!("sandbox:{spare},{backup}"))));
    assert!(events_of(&moved.events, EventKind::ItemTargetSet).is_empty());
}

const CLOUD: &str = "hetzner-cloud";

/// An Agent-Managed server attached for `owner`'s thread, joined: its node.
fn agent_managed(w: &mut World, owner: &ProjectId) -> NodeId {
    let ops = w.thread(Some(owner), "Ops");
    w.ok(
        w.member(),
        Command::IntegrationConnect(IntegrationConnect { integration_id: CLOUD.into(), tier: IntegrationTier::OpenSourceCli, default_node: None, way: None, vault: None, enabled: None, capability_tiers: Vec::new() }),
    );
    w.ok(
        w.member(),
        Command::IntegrationProfileAdd(IntegrationProfileAdd {
            start_unchecked: false,
            integration_id: CLOUD.into(),
            name: "Work".into(),
            slug: None,
            account_label: "ops".into(),
            host: None,
            node: None,
            capability_tier: CapabilityTier::Admin,
            git: None,
            provider: None,
            fields: Default::default(),
        }),
    );
    let digest = format!("sha256:{}", "a1".repeat(32));
    w.ok(
        w.member(),
        Command::AgentNodeAttach(AgentNodeAttach {
            integration_id: CLOUD.into(),
            profile: "work".into(),
            label: "Staging web".into(),
            purpose: "Serve the staging site".into(),
            external_id: Some("4711".into()),
            transport: AgentManagedTransport::OutboundJoin,
            persistent: false,
            ssh: None,
            host_display: None,
            thread: Some(ops),
            integration_name: "Hetzner Cloud".into(),
            digest: digest.clone(),
        }),
    );
    made(&w.hub(Command::HubNodeJoined(NodeJoined { digest, id: None, name: "ubuntu-4gb-fsn1-1".into(), os: "Ubuntu 24.04".into(), public_key: format!("sha256:{}", "b2".repeat(32)) })).unwrap())
}

/// An Agent-Managed server is one project's own, never a machine of the
/// workspace's: no device runs on it, said as one is paired or since, and
/// when it was seen is not kept, for no device is told by it.
#[test]
fn an_agent_managed_server_is_no_devices_machine() {
    let mut w = World::new();
    let shop = w.project("Shop");
    let server = agent_managed(&mut w, &shop);
    let paired = |node: Option<&NodeId>| Command::DevicePair(DevicePair { id: None, name: "Screen".into(), public_key: format!("sha256:{}", "c3".repeat(32)), node: node.cloned() });
    let why = w.refused(w.member(), paired(Some(&server)));
    assert!(why.to_string().contains("a server an agent manages"), "{why}");
    assert!(w.store.all::<Device>().unwrap().is_empty(), "none is paired without the machine it named");
    let screen: DeviceId = made(&w.ok(w.member(), paired(None)));
    let why = w.refused(w.member(), Command::DeviceSetNode(DeviceSetNode { device: screen.clone(), node: Some(server.clone()) }));
    assert!(why.to_string().contains("a server an agent manages"), "{why}");
    assert_eq!(w.store.find::<Device>(screen.as_str()).unwrap().unwrap().node, None);
    assert!(matches!(w.hub(Command::HubNodeSeen(NodeSeen { node: server.clone(), at: 1_000, force: true })).unwrap().output, Output::Skipped { .. }));
    assert_eq!(w.store.find::<Node>(server.as_str()).unwrap().unwrap().last_seen, None);
}

/// An Agent-Managed server is never a task's target, so no move carries
/// one: only a thread of its project naming it as its own runs there
/// (`AgentManagedNode::admits`), and a task is checked as its project's
/// work. (A row that held one anyway would be dropped by a move: its reach,
/// `machine_reaches`, admits no project's work.) `sandbox:auto`, moved once
/// no provider runs threads, is kept (gone: its start fails loudly).
#[test]
fn an_agent_managed_server_is_no_tasks_target_and_an_auto_sandbox_with_no_provider_is_kept() {
    let mut w = World::new();
    let shop = w.project("Shop");
    let other = w.project("Other");
    let server = agent_managed(&mut w, &shop);
    let only_one = provider(&mut w, "Only one");
    let outcome = w.outcome(&shop, "Launch");
    let on_server = target(format!("node:{server}"));
    let refused = w.refused(w.member(), Command::ItemFile(task(&outcome, "Patch the server", Holder::None, false, Some(on_server.clone()), None)));
    assert!(refused.to_string().contains("Agent-Managed server"), "{refused}");
    let (anywhere, _) = w.file(w.member(), task(&outcome, "In any sandbox", Holder::None, false, Some(ExecTarget::SandboxAuto), None));
    remove(&mut w, &only_one);

    let moved = w.ok(w.member(), move_to(&anywhere, &other));
    assert_eq!(w.item(&anywhere).target, Some(ExecTarget::SandboxAuto));
    assert!(events_of(&moved.events, EventKind::ItemTargetSet).is_empty());
}

// ------------------------------------------------------------------- M5

/// Where the inherited target that can never run is set.
#[derive(Clone, Copy, Debug)]
enum SetAt {
    Role,
    Project,
    Workspace,
}

struct Lab {
    w: World,
    lab: ProjectId,
    outcome: OutcomeId,
    workhorse: RoleId,
    cloud: SandboxProviderId,
    mac: NodeId,
}

fn lab() -> Lab {
    let mut w = World::new();
    let cloud = provider(&mut w, "Cloud");
    let mac = pair(&mut w, "MacBook Pro", 1);
    vm_ready(&mut w, &mac);
    let lab = w.project("Lab");
    let outcome = w.outcome(&lab, "Release");
    let workhorse = w.project_role(&lab, ProjectRole::Workhorse);
    Lab { w, lab, outcome, workhorse, cloud, mac }
}

/// Sets a target where `at` says that the start can never run at (a lasting
/// refusal): the words the refusal names it by, and where it is set.
fn gone_at(l: &mut Lab, at: SetAt) -> (&'static str, &'static str) {
    match at {
        SetAt::Role => {
            let old = pair(&mut l.w, "Old laptop", 2);
            l.w.ok(l.w.member(), set_role_target(&l.workhorse, target(format!("node:{old}"))));
            revoke(&mut l.w, &old);
            // Which machine it was is told to no work: whom its place was
            // kept for may have gone with it.
            ("the machine set there is revoked", "its role ")
        }
        SetAt::Project => {
            let gone = provider(&mut l.w, "Gone");
            l.w.ok(l.w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: l.lab.clone(), target: Some(ExecTarget::Sandbox { provider: gone.clone() }) }));
            remove(&mut l.w, &gone);
            ("no such sandbox provider", "its project's target")
        }
        SetAt::Workspace => {
            // The Mac's VM serves another project alone; where new runs
            // start is checked for the whole workspace, so it may name it.
            let other = l.w.project("Other");
            let mac = l.mac.clone();
            reach_set(&mut l.w, ReachTarget::NodeVm { node: mac.clone() }, only(&[&other]));
            l.w.ok(l.w.member(), Command::WorkspaceSetTarget(SetTarget { target: Some(target(format!("vm:{mac}"))) }));
            ("Isolated VM does not reach this work", "where new runs start")
        }
    }
}

fn says(words: &str, why: &str, at: &str) {
    assert!(words.contains(why) && words.contains(at) && words.contains("cannot run now"), "{words:?} should say {why:?} and {at:?}");
}

/// Started by the hub with nothing named, a worker that would inherit a
/// target it cannot run at is never made: no thread, no claim, no start
/// counted; the item's `auto_dispatch` is turned off, saying why and where
/// the target is set. Dispatched by `item.batch`, it is refused the same
/// way and the item is left as it was (its holder too).
#[test]
fn a_worker_never_starts_on_an_inherited_target_it_cannot_run_at() {
    for at in [SetAt::Role, SetAt::Project, SetAt::Workspace] {
        let mut l = lab();
        let (why, set) = gone_at(&mut l, at);
        let member = l.w.member();

        // The hub, as it is filed.
        let applied = l.w.ok(member.clone(), Command::ItemFile(task(&l.outcome, "Auto", for_role(&l.workhorse), true, None, None)));
        let auto = filed(&applied);
        let row = l.w.item(&auto);
        assert!(row.claim.is_none(), "{at:?}: no claim");
        assert!(!row.auto_dispatch, "{at:?}: turned off");
        assert_eq!(row.auto_dispatches, 0, "{at:?}: no start counted");
        assert!(events_of(&applied.events, EventKind::ItemClaimed).is_empty() && events_of(&applied.events, EventKind::ItemDispatched).is_empty(), "{at:?}");
        let off = events_of(&applied.events, EventKind::ItemAutoDispatchOff);
        assert_eq!(off.len(), 1, "{at:?}: {off:?}");
        says(off[0].detail["why"].as_str().unwrap_or_default(), why, set);
        assert_eq!(threads_in(&l.w, &l.workhorse), 0, "{at:?}: no worker thread");

        // A batch, naming the role for an item held for any agent.
        let (batched, _) = l.w.file(member.clone(), task(&l.outcome, "Batched", Holder::Agent { role: None }, false, None, None));
        let done = l.w.ok(member.clone(), dispatch(&l.lab, vec![batched.clone()], Some(&l.workhorse), None));
        let result = &results(&done)[0];
        assert!(!result.ok && result.code.as_deref() == Some("claim_refused"), "{at:?}: {result:?}");
        says(result.error.as_deref().unwrap_or_default(), why, set);
        let row = l.w.item(&batched);
        assert!(row.claim.is_none(), "{at:?}: no claim");
        assert_eq!(row.holder, Holder::Agent { role: None }, "{at:?}: its hand-on undone");
        assert_eq!(threads_in(&l.w, &l.workhorse), 0, "{at:?}: no worker thread");
    }
}

/// Refused on a later pass of the hub's own (Hive's turn's end), Hive is
/// told why, and where the target is set.
#[test]
fn hive_is_told_why_a_worker_on_an_inherited_target_could_not_start() {
    let mut l = lab();
    let (why, set) = gone_at(&mut l, SetAt::Role);
    let hive = l.w.hive(&l.lab);
    l.w.ok(l.w.member(), Command::ThreadSend(ThreadText { thread: hive.clone(), text: "Place the work".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    let started = l.w.hub(Command::HubTurnWanted(TurnWanted { thread: hive.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    assert_eq!(started.output, Output::Started, "{:?}", started.output);
    for message in thread_row(&l.w, &hive).queued {
        l.w.hub(Command::HubQueuedSent(QueuedOne { thread: hive.clone(), message: message.id })).unwrap();
    }
    let (item, _) = l.w.file(World::agent(&hive), task(&l.outcome, "Left by Hive", for_role(&l.workhorse), true, None, None));
    let turn = thread_row(&l.w, &hive).turn;
    let ended = l.w.hub(Command::HubTurnEnd(TurnEnd { thread: hive.clone(), turn, how: HowEnded::Completed, reason: None })).unwrap();
    assert!(events_of(&ended.events, EventKind::ItemAutoDispatchOff).iter().any(|e| e.row.id == item.as_str()), "{:?}", ended.events);
    let told: Vec<String> = events_of(&ended.events, EventKind::HiveTold).iter().filter_map(|e| e.detail["why"].as_str().map(str::to_owned)).collect();
    let line = told.iter().find(|line| line.contains("could not start")).unwrap_or_else(|| panic!("{told:?}"));
    says(line, why, set);
    assert!(l.w.item(&item).claim.is_none() && !l.w.item(&item).auto_dispatch);
    assert_eq!(threads_in(&l.w, &l.workhorse), 0, "no worker thread");
}

/// A target named for the worker wins over the one it would inherit, so a
/// gone inherited target holds nothing back: the task's own, a dispatch's,
/// or a place's machine it must run at. A place on a machine leaves an
/// inherited Isolated VM as it is, so one whose reach leaves the work out
/// still refuses the start, with no worker made.
#[test]
fn a_named_target_starts_a_worker_whatever_it_would_inherit() {
    let mut l = lab();
    gone_at(&mut l, SetAt::Role);
    let member = l.w.member();
    let in_cloud = ExecTarget::Sandbox { provider: l.cloud.clone() };
    let mac_place = place_of(&l.w, &l.mac);

    // The task's own, started by the hub.
    let (own, _) = l.w.file(member.clone(), task(&l.outcome, "Its own", for_role(&l.workhorse), true, Some(in_cloud.clone()), None));
    assert_eq!(thread_row(&l.w, &claimer(&l.w, &own)).target, Some(in_cloud.clone()));
    // A dispatch's.
    let (batched, _) = l.w.file(member.clone(), task(&l.outcome, "The dispatch's", for_role(&l.workhorse), false, None, None));
    let done = l.w.ok(member.clone(), dispatch(&l.lab, vec![batched.clone()], None, Some(in_cloud.clone())));
    assert!(results(&done)[0].ok, "{:?}", results(&done));
    assert_eq!(thread_row(&l.w, &claimer(&l.w, &batched)).target, Some(in_cloud));
    // A place's machine, over another machine it would inherit.
    let (placed, _) = l.w.file(member.clone(), task(&l.outcome, "At the Mac", for_role(&l.workhorse), false, None, Some(&mac_place)));
    let done = l.w.ok(member.clone(), dispatch(&l.lab, vec![placed.clone()], None, None));
    assert!(results(&done)[0].ok, "{:?}", results(&done));
    assert_eq!(thread_row(&l.w, &claimer(&l.w, &placed)).target, Some(target(format!("node:{}", l.mac))));

    // An Isolated VM inherited is left to a place: out of reach, it refuses.
    let mut l = lab();
    let (why, set) = gone_at(&mut l, SetAt::Workspace);
    let member = l.w.member();
    let mac_place = place_of(&l.w, &l.mac);
    let (placed, _) = l.w.file(member.clone(), task(&l.outcome, "At the Mac", for_role(&l.workhorse), false, None, Some(&mac_place)));
    let done = l.w.ok(member, dispatch(&l.lab, vec![placed.clone()], None, None));
    let result = &results(&done)[0];
    assert!(!result.ok, "{result:?}");
    says(result.error.as_deref().unwrap_or_default(), why, set);
    assert!(l.w.item(&placed).claim.is_none());
    assert_eq!(threads_in(&l.w, &l.workhorse), 0, "no worker thread");
}

/// An inherited Isolated VM that cannot run for now (turned off, or its
/// machine says it is unavailable) is a passing refusal: the worker starts
/// and waits at placement until it can run, by the hub (its
/// `auto_dispatch` left on) and by `item.batch` alike.
#[test]
fn a_worker_starts_and_waits_on_an_inherited_vm_that_cannot_run_for_now() {
    for off in [true, false] {
        let mut l = lab();
        let mac = l.mac.clone();
        l.w.ok(l.w.member(), Command::WorkspaceSetTarget(SetTarget { target: Some(target(format!("vm:{mac}"))) }));
        if off {
            vm_off(&mut l.w, &mac);
        } else {
            let report = VmReport { available: false, reason: Some("no virtualization".into()), driver: VmDriverKind::VirtualizationFramework, settings: VmSettings::default(), active: Vec::new() };
            l.w.hub(Command::HubNodeVmReported(NodeVmReported { node: mac.clone(), report })).unwrap();
        }
        let member = l.w.member();

        let applied = l.w.ok(member.clone(), Command::ItemFile(task(&l.outcome, "Auto", for_role(&l.workhorse), true, None, None)));
        let auto = filed(&applied);
        let row = l.w.item(&auto);
        assert!(row.auto_dispatch, "off={off}: left on");
        assert_eq!(row.auto_dispatches, 1, "off={off}");
        assert!(events_of(&applied.events, EventKind::ItemAutoDispatchOff).is_empty(), "off={off}");
        assert_eq!(thread_row(&l.w, &claimer(&l.w, &auto)).target, None, "off={off}: it inherits the VM and waits");

        let (batched, _) = l.w.file(member.clone(), task(&l.outcome, "Batched", Holder::Agent { role: None }, false, None, None));
        let done = l.w.ok(member, dispatch(&l.lab, vec![batched.clone()], Some(&l.workhorse), None));
        assert!(results(&done)[0].ok, "off={off}: {:?}", results(&done));
        claimer(&l.w, &batched);
        assert_eq!(threads_in(&l.w, &l.workhorse), 2, "off={off}");
    }
}
