//! `hub.turn_started` judges the machine a turn is placed on by its reach,
//! at a place too, not only the place's: the place's reach was weighed when
//! the turn was let in, but the machine the hub names may be another.
//!
//! A thread that ran on a machine whose project is then sealed is unbound
//! from that machine's place (`unbind`) but still names the machine
//! (`Thread::node`). Let in again at a place that reaches the sealed
//! compartment, the hub sent it to the machine it named, and the record let
//! it run there because it was at a place. A place that names no node and
//! no machine named like it let the hub send sealed work to any connected
//! machine. Both are refused now, nothing written; the place's own machine
//! takes the turn. `itm_01M9ZPQCJRCARG4253NS8FXWR8` (Review 1 `#18963`
//! Note 1).
//!
//! Run with `cargo test -p pill-record --test sandboxes machine_reach_turn_started::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::targets::ExecTarget;
use pill_proto::vm::*;
use pill_proto::*;

/// What a refusal of a machine out of reach says would let it run: a
/// machine whose place does not reach a sealed compartment.
const MACHINE_REMEDY: &str = "{} does not reach its work: let its place reach this compartment, move the work out, or start a new thread";
/// A machine with no place of its own, which runs no sealed work.
const NO_PLACE_REMEDY: &str = "{} does not reach its work: it has no place of its own, so it runs no sealed work; move the work out, or start a new thread where a place reaches it";
/// An Isolated VM that does not reach an open project's work: no wall to
/// move it out of.
const VM_REMEDY: &str = "{}'s Isolated VM does not reach its work: let its Isolated VM reach this project, or start a new thread";

/// The node's machine runs an Isolated VM, and says so.
fn vm_ready(w: &mut World, node: &NodeId) {
    let report = VmReport { available: true, reason: None, driver: VmDriverKind::VirtualizationFramework, settings: VmSettings::default(), active: Vec::new() };
    w.hub(Command::HubNodeVmReported(NodeVmReported { node: node.clone(), report })).unwrap();
}

fn reach_set(on: ReachTarget, reach: Reach, force: bool) -> Command {
    Command::ReachSet(ReachSet { target: on, reach: Some(reach), force, inherit: false })
}

/// No project, every thread outside projects: Personal & Home alone.
fn home_only() -> Reach {
    Reach { projects: ProjectReach::None, threads: ThreadReach::AllOutside, lines: Vec::new(), except: Vec::new() }
}

fn pair(w: &mut World, name: &str, key: &str) -> NodeId {
    made(&w.ok(
        w.member(),
        Command::NodePair(NodePair { id: None, name: name.into(), public_key: format!("sha256:{}", key.repeat(32)) }),
    ))
}

fn row(w: &World, id: &ThreadId) -> Thread {
    w.store.find::<Thread>(id.as_str()).unwrap().unwrap()
}

fn place_of(w: &World, node: &NodeId) -> PlaceId {
    w.store.all::<Place>().unwrap().into_iter().find(|p| p.node.as_ref() == Some(node)).map(|p| p.id).expect("a paired machine has a place")
}

fn offer(w: &mut World, project: &ProjectId, places: &[&PlaceId]) {
    let threads = places.iter().map(|p| PlaceSwitch { place: (*p).clone(), on: true }).collect();
    w.ok(w.member(), Command::ProjectSetPlaces(ProjectSetPlaces { project: project.clone(), threads: Some(threads), jobs: None, job_box: None }));
}

/// This compartment's projects, and every thread outside projects.
fn names(compartment: &CompartmentId) -> Reach {
    Reach {
        projects: ProjectReach::Compartments { compartments: vec![compartment.clone()] },
        threads: ThreadReach::AllOutside,
        lines: Vec::new(),
        except: Vec::new(),
    }
}

fn want(w: &mut World, thread: &ThreadId) {
    w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: true, move_up_only_if_queued: false })).unwrap();
}

fn start(thread: &ThreadId, turn: TurnId, node: Option<NodeId>) -> Command {
    Command::HubTurnStarted(TurnStart { thread: thread.clone(), turn, node, harness: None, model: None, after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false, node_begun: false })
}

/// The hub says `thread`'s running turn is on `node`, and is refused: why,
/// the row left as it was.
fn refused_on(w: &mut World, thread: &ThreadId, node: &NodeId, what: &str) -> String {
    let before = row(w, thread);
    let turn = before.turn.clone().expect("a turn, running");
    let refused = w.hub(start(thread, turn, Some(node.clone())));
    let Err(Rejected::Invalid { reason }) = refused else { panic!("{what}: refused as invalid, but gave {refused:?}") };
    assert!(reason.starts_with(pill_record::TURN_PLACEMENT_REFUSED), "{what}: says it may not run there: {reason}");
    let after = row(w, thread);
    assert_eq!((after.state, after.node, after.place, after.rev), (before.state, before.node, before.place, before.rev), "{what}: nothing written");
    reason
}

/// A sealed project's thread that lived on a machine before the seal,
/// unbound from that machine's place and let in at one that reaches the
/// sealed compartment, is refused the machine it named; the place's own
/// machine takes it.
#[test]
fn a_sealed_thread_let_in_at_a_place_is_refused_the_machine_it_lived_on() {
    let mut w = World::new();
    let laptop = pair(&mut w, "Laptop", "7a");
    let vault_box = pair(&mut w, "Vault box", "7b");
    let (at_laptop, at_vault) = (place_of(&w, &laptop), place_of(&w, &vault_box));
    let vault: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Client A vault".into(), sealed: false })));
    let client = w.project("Client A");
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: client.clone(), compartment: Some(vault.clone()) }));

    // Open still, it runs on the laptop.
    offer(&mut w, &client, &[&at_laptop]);
    let thread = w.thread(Some(&client), "Contract review");
    want(&mut w, &thread);
    assert_eq!(row(&w, &thread).place.as_ref(), Some(&at_laptop), "the premise: let in at the laptop");
    let turn = row(&w, &thread).turn.expect("running");
    w.hub(start(&thread, turn, Some(laptop.clone()))).unwrap();
    w.hub(Command::HubTurnEnded(OnThread { thread: thread.clone() })).unwrap();

    // Only the vault box reaches the compartment, and it is sealed: the
    // thread is unbound from the laptop's place, still naming the laptop.
    w.ok(w.member(), Command::ReachSet(ReachSet { target: ReachTarget::Place { place: at_vault.clone() }, reach: Some(names(&vault)), force: false, inherit: false }));
    offer(&mut w, &client, &[&at_vault]);
    w.ok(w.member(), Command::CompartmentUpdate(CompartmentUpdate { compartment: vault.clone(), name: None, sealed: Some(true) }));
    let unbound = row(&w, &thread);
    assert_eq!((unbound.place.as_ref(), unbound.node.as_ref()), (None, Some(&laptop)), "the premise: unbound, still naming the laptop: {unbound:?}");

    // Let in at the vault box's place.
    want(&mut w, &thread);
    let admitted = row(&w, &thread);
    assert_eq!((admitted.state, admitted.place.as_ref(), admitted.node.as_ref()), (ThreadState::Running, Some(&at_vault), Some(&laptop)), "the premise: let in at the vault box, the row naming the laptop");

    // The laptop it lived on: refused, named or left out (the one it lives on).
    let why = refused_on(&mut w, &thread, &laptop, "the laptop, named");
    assert!(why.contains(MACHINE_REMEDY.replace("{}", "Laptop").as_str()), "it says what would let it run: {why}");
    let turn = admitted.turn.clone().expect("running");
    let refused = w.hub(start(&thread, turn.clone(), None));
    let Err(Rejected::Invalid { reason }) = refused else { panic!("the laptop it lives on is refused: {refused:?}") };
    assert!(reason.starts_with(pill_record::TURN_PLACEMENT_REFUSED) && reason.contains("Laptop does not reach its work"), "{reason}");

    // The vault box: taken.
    w.hub(start(&thread, turn, Some(vault_box.clone()))).expect("the place's own machine takes it");
    let taken = row(&w, &thread);
    assert_eq!((taken.place.as_ref(), taken.node.as_ref()), (Some(&at_vault), Some(&vault_box)), "runs on the vault box");
}

/// A sealed thread let in at a place that names no node, with no machine
/// named like it, is refused any machine that does not reach its work: a
/// paired one whose place does not, or one the record does not know (judged
/// as one with no place). A machine whose place reaches it takes it.
#[test]
fn a_sealed_thread_at_a_name_only_place_is_refused_a_machine_out_of_reach() {
    let mut w = World::new();
    let laptop = pair(&mut w, "Laptop", "8a");
    let vault_box = pair(&mut w, "Vault box", "8b");
    let at_vault = place_of(&w, &vault_box);
    let vault: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Client B vault".into(), sealed: true })));
    let client = w.project("Client B");
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: client.clone(), compartment: Some(vault.clone()) }));
    let studio = w.place("Studio", 4);
    assert!(w.store.find::<Place>(studio.as_str()).unwrap().unwrap().node.is_none(), "the premise: Studio names no node");
    w.ok(w.member(), Command::ReachSet(ReachSet { target: ReachTarget::Place { place: studio.clone() }, reach: Some(names(&vault)), force: false, inherit: false }));
    w.ok(w.member(), Command::ReachSet(ReachSet { target: ReachTarget::Place { place: at_vault.clone() }, reach: Some(names(&vault)), force: false, inherit: false }));
    offer(&mut w, &client, &[&studio]);

    let thread = w.thread(Some(&client), "Ledger");
    want(&mut w, &thread);
    let admitted = row(&w, &thread);
    assert_eq!((admitted.state, admitted.place.as_ref(), admitted.node.as_ref()), (ThreadState::Running, Some(&studio), None), "the premise: let in at Studio");

    let why = refused_on(&mut w, &thread, &laptop, "the laptop, connected but out of reach");
    assert!(why.contains("Laptop does not reach its work"), "{why}");
    let stranger = NodeId::from_ulid(ulid::Ulid::new());
    let why = refused_on(&mut w, &thread, &stranger, "a machine the record does not know");
    assert!(why.contains("does not reach its work"), "{why}");

    let turn = admitted.turn.expect("running");
    w.hub(start(&thread, turn, Some(vault_box.clone()))).expect("a machine whose place reaches it takes it");
    assert_eq!(row(&w, &thread).node.as_ref(), Some(&vault_box));
}

/// Open work is judged the same way, and taken by any machine that reaches
/// it: one with a place for everyone, or one the record does not know.
#[test]
fn open_work_at_a_place_runs_on_any_machine_that_reaches_it() {
    let mut w = World::new();
    let laptop = pair(&mut w, "Laptop", "9a");
    let launch = w.project("Spring launch");
    let studio = w.place("Studio", 4);
    offer(&mut w, &launch, &[&studio]);
    let thread = w.thread(Some(&launch), "Tidy");
    want(&mut w, &thread);
    let turn = row(&w, &thread).turn.expect("running");
    w.hub(start(&thread, turn, Some(laptop.clone()))).expect("the laptop reaches open work");
    w.hub(Command::HubTurnEnded(OnThread { thread: thread.clone() })).unwrap();

    // Its laptop's place narrowed to another project: refused there.
    let other = w.project("Autumn launch");
    let only_other = Reach { projects: ProjectReach::Only { projects: vec![other] }, threads: ThreadReach::AllOutside, lines: Vec::new(), except: Vec::new() };
    w.ok(w.member(), Command::ReachSet(ReachSet { target: ReachTarget::Place { place: place_of(&w, &laptop) }, reach: Some(only_other), force: true, inherit: false }));
    want(&mut w, &thread);
    let why = refused_on(&mut w, &thread, &laptop, "open work, on a machine whose place no longer reaches it");
    assert!(why.contains("Laptop does not reach its work"), "{why}");
    let stranger = NodeId::from_ulid(ulid::Ulid::new());
    let turn = row(&w, &thread).turn.expect("running");
    w.hub(start(&thread, turn, Some(stranger.clone()))).expect("a machine with no place reaches open work");
    assert_eq!(row(&w, &thread).node.as_ref(), Some(&stranger));
}

/// A turn in a machine's Isolated VM (`vm:<node>`) is judged by the VM's
/// own reach (`Node::vm_reach`), not the machine's place's, as the hub's
/// placing of a target judges it (`hub::targets::place`): a VM that reaches
/// the project runs its turn though the machine's place does not. It is let
/// in by that reach too, at no place, though no place of the workspace
/// reaches the project (`#28587` follow-up a): before, it waited on a
/// place's reach for ever.
#[test]
fn a_turn_in_an_isolated_vm_wider_than_its_machine_is_taken() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", "4a");
    vm_ready(&mut w, &mac);
    let lab = w.project("Lab");
    // No place of the workspace reaches the project: the Mac's is kept to
    // Personal & Home.
    w.ok(w.member(), reach_set(ReachTarget::Place { place: place_of(&w, &mac) }, home_only(), true));
    w.ok(w.member(), reach_set(ReachTarget::NodeVm { node: mac.clone() }, Reach::everywhere(), false));
    assert!(w.store.find::<Node>(mac.as_str()).unwrap().unwrap().vm_reach.is_some(), "the premise: the VM has a reach of its own");
    let in_vm: ExecTarget = format!("vm:{mac}").parse().unwrap();
    w.ok(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: lab.clone(), target: Some(in_vm) }));

    let thread = w.thread(Some(&lab), "Build");
    want(&mut w, &thread);
    let admitted = row(&w, &thread);
    assert_eq!((admitted.state, admitted.place.as_ref()), (ThreadState::Running, None), "let in by its VM's reach, at no place: {admitted:?}");
    let turn = admitted.turn.expect("running");
    w.hub(start(&thread, turn, Some(mac.clone()))).expect("the VM reaches the project, though its machine's place does not");
    assert_eq!(row(&w, &thread).node.as_ref(), Some(&mac));
}

/// A thread whose target is a node's Isolated VM is let in by that VM's own
/// reach when no place reaches its work: a project the VM reaches is, at no
/// place; one it does not waits on its reach, as any thread no place
/// reaches does. Sealed work never is: it runs at no place nowhere.
#[test]
fn a_vm_targeted_thread_is_let_in_by_its_vms_reach_alone() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", "4c");
    vm_ready(&mut w, &mac);
    let lab = w.project("Lab");
    let other = w.project("Other");
    let vault: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Client F vault".into(), sealed: true })));
    let sealed = w.project("Client F");
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: sealed.clone(), compartment: Some(vault.clone()) }));
    // Every run starts in the Mac's VM. No place reaches any project; the
    // VM reaches Lab and the vault, never Other.
    let in_vm: ExecTarget = format!("vm:{mac}").parse().unwrap();
    w.ok(w.member(), Command::WorkspaceSetTarget(SetTarget { target: Some(in_vm) }));
    w.ok(w.member(), reach_set(ReachTarget::Place { place: place_of(&w, &mac) }, home_only(), true));
    let vm_reach = Reach { projects: ProjectReach::Only { projects: vec![lab.clone(), sealed.clone()] }, threads: ThreadReach::None, lines: Vec::new(), except: Vec::new() };
    w.ok(w.member(), reach_set(ReachTarget::NodeVm { node: mac.clone() }, vm_reach, false));

    let build = w.thread(Some(&lab), "Build");
    want(&mut w, &build);
    let admitted = row(&w, &build);
    assert_eq!((admitted.state, admitted.place.as_ref()), (ThreadState::Running, None), "its VM reaches it: let in at no place: {admitted:?}");
    let turn = admitted.turn.expect("running");
    w.hub(start(&build, turn, Some(mac.clone()))).expect("taken in the VM");

    let tidy = w.thread(Some(&other), "Tidy");
    want(&mut w, &tidy);
    let waits = row(&w, &tidy);
    assert_ne!(waits.state, ThreadState::Running, "neither the VM nor any place reaches it: it waits: {waits:?}");

    let ledger = w.thread(Some(&sealed), "Ledger");
    want(&mut w, &ledger);
    let waits = row(&w, &ledger);
    assert_ne!(waits.state, ThreadState::Running, "sealed work is never let in at no place: {waits:?}");
}

/// And the other way: a machine whose place reaches the project, its
/// Isolated VM kept to Personal & Home, never runs the project's turn in
/// that VM: refused, saying what would let it run, nothing written.
#[test]
fn a_turn_in_an_isolated_vm_narrower_than_its_machine_is_refused() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", "5a");
    vm_ready(&mut w, &mac);
    let lab = w.project("Lab");
    let in_vm: ExecTarget = format!("vm:{mac}").parse().unwrap();
    // The workspace's runs start in the VM (no project's target names it,
    // so its reach may be narrowed past the project's work later).
    w.ok(w.member(), Command::WorkspaceSetTarget(SetTarget { target: Some(in_vm) }));

    let thread = w.thread(Some(&lab), "Build");
    want(&mut w, &thread);
    let admitted = row(&w, &thread);
    assert_eq!(admitted.state, ThreadState::Running, "the premise: let in to run in the VM: {admitted:?}");

    // The VM kept to Personal & Home after it was let in; the machine's
    // place still reaches everywhere.
    w.ok(w.member(), reach_set(ReachTarget::NodeVm { node: mac.clone() }, home_only(), false));
    let why = refused_on(&mut w, &thread, &mac, "the Isolated VM, out of reach");
    assert!(why.contains(VM_REMEDY.replace("{}", "MacBook Pro").as_str()), "it says what would let it run, with no wall to move it out of: {why}");

    // The VM's reach widened again: taken.
    w.ok(w.member(), reach_set(ReachTarget::NodeVm { node: mac.clone() }, Reach::everywhere(), false));
    let turn = row(&w, &thread).turn.expect("running");
    w.hub(start(&thread, turn, Some(mac.clone()))).expect("the VM reaches the project again");
}

/// A turn a machine began by itself (`hub.turn_begun`) is let in only on a
/// machine that reaches the work, as `hub.turn_started` judges it. A
/// machine with no place of its own, out of reach, is refused outright: a
/// node does not let itself in where the hub would never send it. One with
/// a place of its own is bound to that place, whose reach is the
/// machine's: out of reach, the turn waits on its reach, never started.
#[test]
fn a_turn_a_machine_out_of_reach_began_is_not_let_in() {
    let mut w = World::new();
    let vault: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Client E vault".into(), sealed: true })));
    let client = w.project("Client E");
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: client.clone(), compartment: Some(vault.clone()) }));
    let thread = w.thread(Some(&client), "Ledger");
    let begin = |node: &NodeId| Command::HubTurnBegun(TurnBegun { thread: thread.clone(), person_waiting: false, node: Some(node.clone()), sandbox_provider: None, sandbox_workspace: None, in_vm: false });

    // A machine with a place of its own that does not reach the sealed
    // compartment: the turn waits on its reach.
    let laptop = pair(&mut w, "Laptop", "6a");
    let began = w.hub(begin(&laptop)).expect("asked");
    assert!(!matches!(began.output, Output::Started), "never started on a machine out of reach: {:?}", began.output);
    assert_ne!(row(&w, &thread).state, ThreadState::Running, "never let in");

    // A machine whose place was removed, out of reach: refused, saying why.
    let desk = pair(&mut w, "Desk", "6b");
    w.ok(w.member(), Command::PlaceRemove(OnPlace { place: place_of(&w, &desk) }));
    let refused = w.hub(begin(&desk));
    let Err(Rejected::Conflict { reason }) = refused else { panic!("refused as a conflict, but gave {refused:?}") };
    assert!(reason.contains(NO_PLACE_REMEDY.replace("{}", "Desk").as_str()), "it says why, never asking a place it has not to reach it: {reason}");
    assert_ne!(row(&w, &thread).state, ThreadState::Running, "never let in");

    // A place that reaches it comes (the vault box's): the turn waiting
    // on its reach is let in there, never on the laptop or the desk.
    let vault_box = pair(&mut w, "Vault box", "6c");
    let at_vault = place_of(&w, &vault_box);
    w.ok(w.member(), reach_set(ReachTarget::Place { place: at_vault.clone() }, names(&vault), false));
    let let_in = row(&w, &thread);
    assert_eq!((let_in.state, let_in.place.as_ref()), (ThreadState::Running, Some(&at_vault)), "let in where it is reached: {let_in:?}");
    assert!(let_in.node.as_ref().is_none_or(|n| n == &vault_box), "on no machine out of reach: {let_in:?}");
}

/// `#28587` P2-A: a contact's conversation is placed by its contact's pin
/// alone (`hub::targets::placing`), never the workspace's target, and the
/// record judges the machine it is placed on the same way. Pinned to run on
/// a machine itself (`RunsAt::Node`) while the workspace's runs start in
/// that machine's Isolated VM, its turn runs on the machine's host: the
/// VM's reach, which leaves out every thread outside projects, is not its
/// to judge. Before, it was refused as if it ran in the VM.
#[test]
fn a_contact_pinned_to_a_machine_is_judged_on_its_host_not_the_workspaces_vm() {
    const SENDBLUE: &str = "dev.pill.sendblue";
    let mut w = World::new();
    let plugin = PluginInstall {
        id: SENDBLUE.into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: "sha256:17".into(),
        source: PluginSource::BuiltIn,
        package: format!("/hub/plugins/{SENDBLUE}"),
        permissions: PluginPermissions::default(),
        offers: PluginOffers { audience: Audience::Groups, addresses: vec!["phone".into()], voices: false, ..PluginOffers::default() },
    };
    w.hub(Command::HubPluginBuiltIn(plugin)).unwrap();
    let phone = |address: &str| ChannelAddress { kind: "phone".into(), address: address.into() };
    w.ok(w.member(), Command::ChannelAdd(ChannelAdd { name: "imessage".into(), plugin: Some(SENDBLUE.into()), assistant: true, member_address: Some(phone("+15550100")), ..ChannelAdd::default() }));
    let mac = pair(&mut w, "MacBook Pro", "3c");
    vm_ready(&mut w, &mac);
    // The workspace's runs start in the Mac's VM, which reaches every open
    // project and no thread outside them.
    let in_vm: ExecTarget = format!("vm:{mac}").parse().unwrap();
    w.ok(w.member(), Command::WorkspaceSetTarget(SetTarget { target: Some(in_vm) }));
    let projects_only = Reach { projects: ProjectReach::All, threads: ThreadReach::None, lines: Vec::new(), except: Vec::new() };
    w.ok(w.member(), reach_set(ReachTarget::NodeVm { node: mac.clone() }, projects_only, true));

    // Maya runs on the Mac itself.
    w.ok(Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", phone("+15550111"), "hi it's Maya", 1)));
    let request = w.store.all::<AssistantRequest>().unwrap().into_iter().find(|r| r.from.address == "+15550111").unwrap().id;
    w.ok(
        w.member(),
        Command::AssistantContactApprove(ContactApprove {
            request,
            access: AccessChoice::preset(Tier::Trusted),
            runs_at: Some(RunsAt::Node(mac.clone())),
            name: Some("Maya".into()),
            contact: None,
            confirm_preapproval: false,
            preapproval: None,
            messages: Vec::new(),
            change_access: false,
        }),
    );
    let conversation = |w: &World| w.store.all::<Thread>().unwrap().into_iter().find(|t| t.contact_conversation());
    if conversation(&w).is_none() {
        w.ok(Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", phone("+15550111"), "are you there?", 2)));
    }
    let hers = conversation(&w).expect("Maya's conversation").id;

    want(&mut w, &hers);
    let admitted = row(&w, &hers);
    assert_eq!((admitted.state, admitted.place.as_ref()), (ThreadState::Running, Some(&place_of(&w, &mac))), "the premise: let in at the Mac's place, as she is pinned: {admitted:?}");
    let turn = admitted.turn.expect("running");
    w.hub(start(&hers, turn, Some(mac.clone()))).expect("pinned to the Mac itself, she runs on its host, whatever the workspace's VM reaches");
    assert_eq!(row(&w, &hers).node.as_ref(), Some(&mac));
}

/// `#18963` Note 2 (`#27321` R2): open work let in at no place, which no
/// target places, is placed by the places on any connected machine. Only
/// where `start_among` would let it in at no place may it run so: no place
/// of the workspace takes threads, and its role is kept to none. A place
/// for threads come since, or its role kept to the places it may use since,
/// `hub.turn_started` refuses the machine, nothing written, saying why. A
/// turn a target places (`node:<id>`) is that target's to judge: taken.
#[test]
fn untargeted_open_work_at_no_place_runs_on_a_machine_only_where_no_place_could_take_it() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", "3d");
    // No place takes threads: the Mac's own is removed.
    w.ok(w.member(), Command::PlaceRemove(OnPlace { place: place_of(&w, &mac) }));
    let launch = w.project("Launch");
    let workhorse = w.project_role(&launch, ProjectRole::Workhorse);
    let early = w.thread(Some(&launch), "Early");
    // Outside projects: no role keeps it to any place.
    let open = w.thread(None, "Tidy");
    let roled = w.thread_in(&launch, &workhorse, "Build");
    let pinned = w.thread(Some(&launch), "On the Mac");
    let on_mac: ExecTarget = format!("node:{mac}").parse().unwrap();
    w.ok(w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: pinned.clone(), target: Some(on_mac), continue_with: None }));
    let confined = |w: &World, thread: &ThreadId| {
        row(w, thread).role.and_then(|role| w.store.find::<Role>(role.as_str()).unwrap()).is_some_and(|role| !role.may_use.places.is_empty())
    };
    for thread in [&early, &open, &roled, &pinned] {
        want(&mut w, thread);
        let admitted = row(&w, thread);
        assert_eq!((admitted.state, admitted.place.as_ref()), (ThreadState::Running, None), "the premise: no place takes threads, so it is let in at none: {admitted:?}");
    }

    // While no place takes threads, a machine that reaches open work runs it.
    let turn = row(&w, &early).turn.expect("running");
    w.hub(start(&early, turn, Some(mac.clone()))).expect("no place takes threads: the Mac runs it");

    // A place for threads comes, and the workhorse is kept to it.
    let studio = w.place("Studio", 4);
    let confine = serde_json::json!({ "role": workhorse, "may_use": { "places": [studio] } });
    w.ok(w.member(), Command::RoleUpdate(serde_json::from_value(confine).unwrap()));

    assert!(confined(&w, &roled) && !confined(&w, &open), "the premise: only the workhorse's turn is kept to its places");
    let why = refused_on(&mut w, &roled, &mac, "a confined role's turn at no place");
    assert!(why.contains(pill_record::NO_PLACE_CONFINED), "it says its role keeps it to its places: {why}");
    let why_open = refused_on(&mut w, &open, &mac, "an untargeted turn at no place, places taking threads");
    assert!(why_open.contains(pill_record::NO_PLACE_UNPLACED), "it says a place would take it: {why_open}");
    // Each says what to do now, plainly: never that it will run again by
    // itself, nor the record's own words.
    for why in [&why, &why_open] {
        assert!(why.contains("send the message again") && why.contains("give this thread a target"), "it names the remedy: {why}");
        for jargon in ["let in", "no target places", "again at"] {
            assert!(!why.contains(jargon), "no promise or jargon ({jargon:?}): {why}");
        }
    }
    let stranger = NodeId::from_ulid(ulid::Ulid::new());
    let why = refused_on(&mut w, &open, &stranger, "a machine the record does not know, the same");
    assert!(why.contains(pill_record::NO_PLACE_UNPLACED), "{why}");

    // A thread that lives on a machine is never sent to any other: that
    // machine's reach alone judges it, never whether places take threads.
    let bound = row(&w, &early);
    assert_eq!((bound.node.as_ref(), bound.place.as_ref(), bound.target.as_ref()), (Some(&mac), None, None), "the premise: it lives on the Mac, at no place, untargeted");
    let gate = w.store.placement_gate(&bound, w.now).unwrap();
    assert_eq!(gate.on_node, None, "bound to its machine: not refused as unplaced: {gate:?}");
    let loose = Thread { node: None, ..bound };
    let gate = w.store.placement_gate(&loose, w.now).unwrap();
    let unbound = match confined(&w, &early) {
        true => pill_record::NO_PLACE_CONFINED,
        false => pill_record::NO_PLACE_UNPLACED,
    };
    assert_eq!(gate.on_node.as_deref(), Some(unbound), "the same thread on no machine is: {gate:?}");

    // Its target places it on the Mac: taken.
    let turn = row(&w, &pinned).turn.expect("running");
    w.hub(start(&pinned, turn, Some(mac.clone()))).expect("its own target places it on the Mac");
    assert_eq!(row(&w, &pinned).node.as_ref(), Some(&mac));
}

/// A node's Isolated VM runs at most `max_vms` VMs at once: turns let in at
/// no place by its reach past that wait for room rather than start and
/// fail when the node refuses to wake one more, and one is let in when a
/// turn there ends.
#[test]
fn turns_let_into_an_isolated_vm_at_no_place_wait_past_its_max_vms() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", "5e");
    vm_ready(&mut w, &mac);
    let lab = w.project("Lab");
    // Every run starts in the Mac's VM, which runs one VM at once. No place
    // reaches the project; the VM does.
    let in_vm: ExecTarget = format!("vm:{mac}").parse().unwrap();
    w.ok(w.member(), Command::WorkspaceSetTarget(SetTarget { target: Some(in_vm) }));
    w.ok(w.member(), Command::NodeVmConfigure(NodeVmConfigure { node: mac.clone(), enabled: None, idle_sleep_ms: None, memory_mb: None, max_vms: Some(1), cpus: None, network: None }));
    w.ok(w.member(), reach_set(ReachTarget::Place { place: place_of(&w, &mac) }, home_only(), true));
    let vm_reach = Reach { projects: ProjectReach::Only { projects: vec![lab.clone()] }, threads: ThreadReach::None, lines: Vec::new(), except: Vec::new() };
    w.ok(w.member(), reach_set(ReachTarget::NodeVm { node: mac.clone() }, vm_reach, false));

    let first = w.thread(Some(&lab), "First");
    want(&mut w, &first);
    let admitted = row(&w, &first);
    assert_eq!((admitted.state, admitted.place.as_ref()), (ThreadState::Running, None), "room in the VM: let in at no place: {admitted:?}");
    let turn = admitted.turn.expect("running");
    w.hub(start(&first, turn, Some(mac.clone()))).expect("taken in the VM");

    let second = w.thread(Some(&lab), "Second");
    want(&mut w, &second);
    let waits = row(&w, &second);
    assert_eq!(waits.state, ThreadState::Queued, "the VM runs its one already: it waits, never started to fail: {waits:?}");
    let queued = w.store.all::<QueueEntry>().unwrap();
    assert!(queued.iter().any(|e| e.who == Runner::Thread { thread: second.clone() }), "it is in the queue: {queued:?}");

    w.hub(Command::HubTurnEnded(OnThread { thread: first.clone() })).unwrap();
    assert_ne!(row(&w, &first).state, ThreadState::Running, "the first turn ended");
    let admitted = row(&w, &second);
    assert_eq!((admitted.state, admitted.place.as_ref()), (ThreadState::Running, None), "room again: let in at no place: {admitted:?}");
    let turn = admitted.turn.expect("running");
    w.hub(start(&second, turn, Some(mac.clone()))).expect("taken in the VM");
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
    let ws = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap();
    ws.sandbox_providers.into_iter().find(|p| p.name == name).expect("the provider added").id
}

/// A node in one of a provider's pool sandboxes runs a turn only while
/// that provider is still there and its reach covers the work, as the
/// hub's placing judges it (`pill_proto::targets::pool_refused`, folded
/// into `machine_reaches`): `hub.turn_started` naming it, and
/// `hub.turn_begun` by it (no place of its own), are refused once the
/// provider is narrowed past the work or removed, each saying why; the
/// removed one points to the thread's own target, never Places.
/// While the provider covers the work, its sandbox takes the turn.
/// `itm_01MAD5GE9VH6BZ1K7EQ2DMTSGH` (Review 1 `#46031` P2-1, Review 2
/// `#46400` m-a).
#[test]
fn a_pool_sandbox_runs_no_turn_once_its_provider_is_narrowed_or_removed() {
    let mut w = World::new();
    let ours = w.project("Ours");
    let theirs = w.project("Theirs");
    let laptop = pair(&mut w, "Laptop", "5a");
    let at_laptop = place_of(&w, &laptop);
    let pool = provider(&mut w, "Pool");
    let sandbox = pair(&mut w, "pool-1", "5b");
    w.hub(Command::HubNodeReported(NodeReported { node: sandbox.clone(), os: "Ubuntu 24.04".into(), sandbox: Some(pool.clone()), capacity: None, threads_dir: None, home: None })).unwrap();
    let node_row = w.store.find::<Node>(sandbox.as_str()).unwrap().unwrap();
    assert_eq!(node_row.sandbox.as_ref(), Some(&pool), "the premise: pool-1 is Pool's sandbox: {node_row:?}");
    assert!(w.store.all::<Place>().unwrap().iter().all(|p| p.node.as_ref() != Some(&sandbox)), "the premise: no place of its own");

    offer(&mut w, &ours, &[&at_laptop]);
    let thread = w.thread(Some(&ours), "Build");
    want(&mut w, &thread);
    assert_eq!(row(&w, &thread).state, ThreadState::Running, "the premise: let in");
    let begun = w.thread(Some(&ours), "Began by itself");
    let begin = |node: &NodeId| Command::HubTurnBegun(TurnBegun { thread: begun.clone(), person_waiting: false, node: Some(node.clone()), sandbox_provider: None, sandbox_workspace: None, in_vm: false });

    // While Pool covers the work, its sandbox takes the turn: the thread
    // lives there now.
    let turn = row(&w, &thread).turn.expect("running");
    w.hub(start(&thread, turn, Some(sandbox.clone()))).expect("a pool sandbox whose provider covers the work takes the turn");
    assert_eq!(row(&w, &thread).node.as_ref(), Some(&sandbox), "it lives on pool-1");

    // Narrowed to another project only: refused, naming the provider.
    let only_theirs = Reach { projects: ProjectReach::Only { projects: vec![theirs.clone()] }, ..Reach::nowhere() };
    w.ok(w.member(), reach_set(ReachTarget::SandboxProvider { provider: pool.clone() }, only_theirs, true));
    let why = refused_on(&mut w, &thread, &sandbox, "Pool narrowed");
    assert!(why.contains("Pool does not reach this work"), "it says the provider no longer reaches it: {why}");
    let refused = w.hub(begin(&sandbox));
    let Err(Rejected::Conflict { reason }) = refused else { panic!("begun on a narrowed pool sandbox: refused as a conflict, but gave {refused:?}") };
    assert!(reason.contains("Pool does not reach this work"), "{reason}");
    assert_ne!(row(&w, &begun).state, ThreadState::Running, "never let in");

    // Removed: refused, pointing to the thread's own target.
    w.ok(w.member(), Command::SandboxProviderRemove(OnSandboxProvider { provider: pool.clone() }));
    assert!(w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers.iter().all(|p| p.id != pool), "the premise: removed");
    let why = refused_on(&mut w, &thread, &sandbox, "Pool removed");
    assert!(why.contains("pool-1 runs in a sandbox whose provider was removed") && why.contains("`thread_set_target`"), "it says why and what moves it: {why}");
    assert!(!why.contains("Places first"), "never 'add it in Places': {why}");
    let refused = w.hub(begin(&sandbox));
    let Err(Rejected::Conflict { reason }) = refused else { panic!("begun on a removed provider's sandbox: refused as a conflict, but gave {refused:?}") };
    assert!(reason.contains("whose provider was removed"), "{reason}");

    // The laptop, which reaches the work, still takes the turn.
    let turn = row(&w, &thread).turn.expect("running");
    w.hub(start(&thread, turn, Some(laptop.clone()))).expect("a machine that reaches it takes the turn");
}
