//! A pin always takes effect (follow-up to bugs/triage #38564, Review 1 of
//! #37444): `thread.pin_place`, `thread.handoff` with a place, and a thread
//! claiming a task that must run at a place used to set `pinned_place` on a
//! thread that runs in a cloud sandbox of its own, where the hub never
//! weighs a pin, so it ran on in its sandbox while its pin named a
//! machine's place. Now, as `thread.create` with a place does
//! (`targets::place_target`), such a thread is set to run on the place's
//! machine (`node:<node>`) from its next turn; one already there, in an
//! Isolated VM, or pinned to a place on no machine is left as it is. A
//! thread inside an Isolated VM never moves another out of one so. Also
//! Review 2 #38907 m1: a thread naming its own pin in a job, while still in
//! its sandbox and once handed off.
//!
//! Run with `cargo test -p pill-record --test places pin_place_sandbox_target::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::targets::VM_CONFINED;
use pill_proto::vm::*;
use pill_proto::*;

const IN_SANDBOX: &str = "A non-sandbox job runs only on its thread's own machine; this thread runs in a cloud sandbox, not at that place. Start a thread at that place (`thread_create` with `place`/`target`), leave out `place` (it runs in this sandbox), or run with `sandbox: {}` and no `place`.";

fn pair(w: &mut World, name: &str, n: u8) -> NodeId {
    made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: name.into(), public_key: format!("sha256:{}", format!("{n:02x}").repeat(32)) })))
}

/// The place made with a paired machine.
fn place_of(w: &World, node: &NodeId) -> PlaceId {
    w.store.all::<Place>().unwrap().into_iter().find(|p| p.node.as_ref() == Some(node)).expect("a paired machine has its place").id
}

fn row(w: &World, thread: &ThreadId) -> Thread {
    w.store.find::<Thread>(thread.as_str()).unwrap().unwrap()
}

fn node(node: &NodeId) -> ExecTarget {
    ExecTarget::Node { node: node.clone() }
}

/// A custom sandbox provider whose sandboxes run threads.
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

/// A turn: on `node`, at `place`, or (neither) in a cloud sandbox of
/// `cloud`'s.
fn turn(w: &mut World, thread: &ThreadId, node: Option<&NodeId>, place: Option<&PlaceId>, cloud: Option<&SandboxProviderId>) {
    w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    let turn = row(w, thread).turn.unwrap();
    w.hub(Command::HubTurnStarted(TurnStart { thread: thread.clone(), turn: turn.clone(), node: node.cloned(), harness: None, model: None, after: None, place: place.cloned(), message: None, sandbox_provider: cloud.cloned(), sandbox_workspace: None, in_vm: false, node_begun: false })).unwrap();
    w.hub(Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn: Some(turn), how: HowEnded::Completed, reason: None })).unwrap();
}

fn pin(thread: &ThreadId, place: Option<&PlaceId>) -> Command {
    Command::ThreadPinPlace(ThreadPinPlace { thread: thread.clone(), place: place.cloned() })
}

fn hand_off(thread: &ThreadId, place: &PlaceId) -> Command {
    Command::ThreadHandoff(ThreadHandoff { thread: thread.clone(), model: None, harness: None, effort: None, place: Some(place.clone()), speed: None, source: None })
}

fn set_target(thread: &ThreadId, to: Option<ExecTarget>) -> Command {
    Command::ThreadSetTarget(ThreadSetTarget { thread: thread.clone(), target: to, continue_with: None })
}

fn job(thread: &ThreadId, place: &PlaceId) -> Command {
    Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: thread.clone(), command: "make release".into(), place: Some(place.clone()), sandbox: None, notify_on_end: None, node: None, folder: None, if_allowed: false })
}

/// The `thread.target_set` events an applied command made for `thread`.
fn retargeted<'a>(applied: &'a Applied, thread: &ThreadId) -> Vec<&'a Event> {
    events_of(&applied.events, EventKind::ThreadTargetSet).into_iter().filter(|e| e.row.id == thread.as_str()).collect()
}

/// A workspace whose new runs start in a cloud sandbox (`sandbox:auto`),
/// with a paired MacBook and its place.
struct Cloudy {
    w: World,
    cloud: SandboxProviderId,
    mac: NodeId,
    mac_place: PlaceId,
}

fn cloudy() -> Cloudy {
    let mut w = World::new();
    let cloud = provider(&mut w, "Cloud");
    let mac = pair(&mut w, "MacBook Pro", 1);
    let mac_place = place_of(&w, &mac);
    w.ok(w.member(), Command::WorkspaceSetTarget(SetTarget { target: Some("sandbox:auto".parse().unwrap()) }));
    Cloudy { w, cloud, mac, mac_place }
}

/// The report: a thread that runs in its cloud sandbox pinned to the
/// MacBook's place by the member, by itself, or before it has ever run, is
/// set to run on the MacBook, said so; its next turn starts at that place,
/// never in a sandbox. Until then it is still in its sandbox, so a job
/// naming its own pin is refused as one in a sandbox (#38907 m1); once its
/// turn has run there, the same job is asked and started.
#[test]
fn a_pin_on_a_sandbox_thread_takes_it_to_the_places_machine() {
    let Cloudy { mut w, cloud, mac, mac_place } = cloudy();
    let ran = w.thread(None, "Router work");
    turn(&mut w, &ran, None, None, Some(&cloud));
    assert_eq!(row(&w, &ran).sandbox_provider, Some(cloud.clone()), "the premise: it lives in its sandbox");
    assert_eq!(row(&w, &ran).target, None, "the premise: it inherits `sandbox:auto`");

    let applied = w.ok(w.member(), pin(&ran, Some(&mac_place)));
    let r = row(&w, &ran);
    assert_eq!((r.pinned_place.as_ref(), r.target.as_ref()), (Some(&mac_place), Some(&node(&mac))));
    let said = retargeted(&applied, &ran);
    assert_eq!(said.len(), 1, "its move is said once: {:?}", applied.events);
    assert_eq!(said[0].detail["target"], serde_json::json!(node(&mac)));
    assert_eq!(said[0].detail["was"], serde_json::Value::Null);
    assert_eq!(events_of(&applied.events, EventKind::ThreadPlacePinned).len(), 1);

    // Still in its sandbox until its next turn: its own pin is no place it
    // runs at yet (#38907 m1, the sandbox case).
    for by in [World::agent(&ran), w.member()] {
        let refused = w.refused(by, job(&ran, &mac_place));
        assert!(matches!(&refused, Rejected::Conflict { reason } if reason == IN_SANDBOX), "{refused:?}");
    }

    // Its next turn is placed at the pinned place, never in a sandbox.
    let wanted = w.hub(Command::HubTurnWanted(TurnWanted { thread: ran.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    assert_eq!(wanted.output, Output::Started, "its next turn starts");
    let r = row(&w, &ran);
    assert_eq!((r.state, r.place.as_ref(), r.turn_in_sandbox), (ThreadState::Running, Some(&mac_place), false), "started at its pin, never in a sandbox: {r:?}");
    let turn_id = r.turn.clone().expect("its turn");
    w.hub(Command::HubTurnStarted(TurnStart { thread: ran.clone(), turn: turn_id.clone(), node: Some(mac.clone()), harness: None, model: None, after: None, place: Some(mac_place.clone()), message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false, node_begun: false })).unwrap();
    w.hub(Command::HubTurnEnd(TurnEnd { thread: ran.clone(), turn: Some(turn_id), how: HowEnded::Completed, reason: None })).unwrap();
    let r = row(&w, &ran);
    assert_eq!((r.node.as_ref(), r.place.as_ref(), r.sandbox_provider.as_ref()), (Some(&mac), Some(&mac_place), None));
    // Handed to its pin and run there: its own pin is asked, then started
    // on the member's word (#38907 m1, the handed-off case).
    assert!(matches!(w.ok(World::agent(&ran), job(&ran, &mac_place)).output, Output::Raised { .. }));
    assert!(matches!(w.ok(w.member(), job(&ran, &mac_place)).output, Output::Created { .. }));

    // A thread pinning itself before it has ever run.
    let fresh = w.thread(None, "Not run yet");
    w.ok(World::agent(&fresh), pin(&fresh, Some(&mac_place)));
    assert_eq!(row(&w, &fresh).target, Some(node(&mac)));
}

/// A thread whose own target is one provider's sandbox, handed off to the
/// MacBook's place, goes on on the MacBook; handed there again, it already
/// runs there. A thread pinned to the place while it was still left in its
/// sandbox (before this fix) is moved by a handoff naming that same place,
/// never told it runs there already.
#[test]
fn a_handoff_to_a_place_takes_a_sandbox_thread_to_that_machine() {
    let Cloudy { mut w, cloud, mac, mac_place } = cloudy();
    let on_cloud = w.thread(None, "On one provider");
    w.ok(w.member(), set_target(&on_cloud, Some(ExecTarget::Sandbox { provider: cloud.clone() })));

    let applied = w.ok(w.member(), hand_off(&on_cloud, &mac_place));
    assert_eq!(applied.output, Output::Done);
    let r = row(&w, &on_cloud);
    assert_eq!((r.pinned_place.as_ref(), r.target.as_ref()), (Some(&mac_place), Some(&node(&mac))));
    let said = retargeted(&applied, &on_cloud);
    assert_eq!(said.len(), 1);
    assert_eq!(said[0].detail["was"], serde_json::json!(ExecTarget::Sandbox { provider: cloud.clone() }));
    let handed = events_of(&applied.events, EventKind::ThreadHandedOff);
    assert_eq!(handed.len(), 1);
    assert_eq!(handed[0].detail["to"]["place"], serde_json::json!(mac_place));

    // There already.
    let again = w.ok(w.member(), hand_off(&on_cloud, &mac_place));
    assert!(matches!(again.output, Output::Skipped { .. }), "{:?}", again.output);
    assert!(retargeted(&again, &on_cloud).is_empty());

    // Pinned, then set back to its sandbox by hand: the pin is left inert
    // by its own target, and a handoff to that same place moves it again.
    w.ok(w.member(), set_target(&on_cloud, Some(ExecTarget::Sandbox { provider: cloud.clone() })));
    assert_eq!(row(&w, &on_cloud).pinned_place, Some(mac_place.clone()), "the premise: pinned, in a sandbox");
    let moved = w.ok(w.member(), hand_off(&on_cloud, &mac_place));
    assert_eq!(moved.output, Output::Done, "moved, never told it runs there already");
    assert_eq!(row(&w, &on_cloud).target, Some(node(&mac)));
}

/// A thread in a cloud sandbox claiming a task that must run on the
/// MacBook is set to run there, as a thread started on it is. One started
/// on it naming a sandbox of its own keeps the target it named, as a task's
/// own target wins over its place (`targets::place_target`).
#[test]
fn claiming_a_place_task_takes_a_sandbox_thread_to_that_machine() {
    let Cloudy { mut w, cloud, mac, mac_place } = cloudy();
    let lab = w.project("Lab");
    let outcome = w.outcome(&lab, "Release");
    let file = |title: &str| {
        let mut task = item_under(&outcome, title);
        task.holder = Some(Holder::Agent { role: None });
        task.place = Some(mac_place.clone());
        task
    };
    let member = w.member();
    let task = w.file(member.clone(), file("Sign the build")).0;
    let worker = w.thread(Some(&lab), "Builder");
    turn(&mut w, &worker, None, None, Some(&cloud));

    let applied = w.claim(&worker, &task, HOUR).expect("claimed");
    let r = row(&w, &worker);
    assert_eq!((r.pinned_place.as_ref(), r.target.as_ref()), (Some(&mac_place), Some(&node(&mac))));
    assert_eq!(retargeted(&applied, &worker).len(), 1);
    assert_eq!(w.item(&task).claim.map(|c| c.thread), Some(worker.clone()));

    // Started on it naming a sandbox: what it named stands.
    let named = w.file(member, file("Package it")).0;
    let mut create = new_thread(Some(&lab), "Packager");
    create.target = Some(ExecTarget::Sandbox { provider: cloud.clone() });
    create.claim_item = Some(named);
    let started: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
    let r = row(&w, &started);
    assert_eq!((r.pinned_place.as_ref(), r.target.as_ref()), (Some(&mac_place), Some(&ExecTarget::Sandbox { provider: cloud })));
}

/// A pin that takes effect as it is leaves where the thread runs alone,
/// said nothing of: a thread on that same machine (inherited or its own
/// target), or one pinned to a place on no paired machine. One set to run
/// on another machine is set to the place's. Unpinned, it stays where the
/// pin set it.
#[test]
fn a_pin_that_takes_effect_already_leaves_where_it_runs() {
    let mut w = World::new();
    let a = pair(&mut w, "Studio Mac", 1);
    let b = pair(&mut w, "Build box", 2);
    let (place_a, place_b) = (place_of(&w, &a), place_of(&w, &b));

    let plain = w.thread(None, "Inherits nothing");
    let applied = w.ok(w.member(), pin(&plain, Some(&place_a)));
    assert_eq!(row(&w, &plain).target, None);
    assert!(retargeted(&applied, &plain).is_empty());

    let on_a = w.thread(None, "Set to A");
    w.ok(w.member(), set_target(&on_a, Some(node(&a))));
    let applied = w.ok(w.member(), pin(&on_a, Some(&place_a)));
    assert_eq!(row(&w, &on_a).target, Some(node(&a)));
    assert!(retargeted(&applied, &on_a).is_empty());

    // Another machine's place: set to run on that machine.
    let applied = w.ok(w.member(), pin(&on_a, Some(&place_b)));
    assert_eq!(row(&w, &on_a).target, Some(node(&b)));
    assert_eq!(retargeted(&applied, &on_a).len(), 1);
    // Unpinned: still set to run there.
    w.ok(w.member(), pin(&on_a, None));
    let r = row(&w, &on_a);
    assert_eq!((r.pinned_place, r.target), (None, Some(node(&b))));

    // A place on no machine moves nothing, even off a sandbox.
    let cloud = provider(&mut w, "Cloud");
    let studio = w.place("The studio", 2);
    let boxed = w.thread(None, "In a sandbox");
    w.ok(w.member(), set_target(&boxed, Some(ExecTarget::Sandbox { provider: cloud.clone() })));
    w.ok(w.member(), pin(&boxed, Some(&studio)));
    assert_eq!(row(&w, &boxed).target, Some(ExecTarget::Sandbox { provider: cloud }));
}

/// A project's Hive inside an Isolated VM pins a worker of its project that
/// runs in a cloud sandbox to the MacBook's place: refused, as moving it
/// out of isolation onto a machine, and nothing written. The member pins
/// it, and it moves.
#[test]
fn a_thread_inside_an_isolated_vm_never_pins_another_out_of_isolation() {
    let mut w = World::new();
    let cloud = provider(&mut w, "Cloud");
    let mac = pair(&mut w, "MacBook Pro", 1);
    let report = VmReport { available: true, reason: None, driver: VmDriverKind::VirtualizationFramework, settings: VmSettings::default(), active: Vec::new() };
    w.hub(Command::HubNodeVmReported(NodeVmReported { node: mac.clone(), report })).unwrap();
    let mac_place = place_of(&w, &mac);
    let lab = w.project("Lab");
    w.ok(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: lab.clone(), target: Some(format!("vm:{mac}").parse().unwrap()) }));
    let hive = w.hive(&lab);
    let worker = w.thread(Some(&lab), "Builder");
    w.ok(w.member(), set_target(&worker, Some(ExecTarget::Sandbox { provider: cloud.clone() })));

    let refused = w.refused(World::agent(&hive), pin(&worker, Some(&mac_place)));
    assert!(matches!(refused, Rejected::NotAllowed { .. }), "{refused:?}");
    assert!(refused.to_string().contains(VM_CONFINED), "{refused}");
    let r = row(&w, &worker);
    assert_eq!((r.pinned_place, r.target), (None, Some(ExecTarget::Sandbox { provider: cloud.clone() })), "nothing written");
    let refused = w.refused(World::agent(&hive), hand_off(&worker, &mac_place));
    assert!(refused.to_string().contains(VM_CONFINED), "{refused}");

    // A thread in the VM pinning itself there stays in its VM.
    w.ok(World::agent(&hive), pin(&hive, Some(&mac_place)));
    assert_eq!(row(&w, &hive).target, None, "still in the project's VM");

    w.ok(w.member(), pin(&worker, Some(&mac_place)));
    assert_eq!(row(&w, &worker).target, Some(node(&mac)));
}

/// The node's machine runs an Isolated VM, and says so.
fn vm_ready(w: &mut World, node: &NodeId) {
    let report = VmReport { available: true, reason: None, driver: VmDriverKind::VirtualizationFramework, settings: VmSettings::default(), active: Vec::new() };
    w.hub(Command::HubNodeVmReported(NodeVmReported { node: node.clone(), report })).unwrap();
}

fn vm(node: &NodeId) -> ExecTarget {
    ExecTarget::Vm { node: node.clone() }
}

/// Review 1 P2-1: a thread claiming for itself a task that must run on the
/// MacBook and names a target of its own. A machine target is followed to
/// the place's machine; the MacBook's Isolated VM is taken (never the bare
/// machine), and a thread there already is left as it is; another
/// machine's VM, or a cloud sandbox, is refused with nothing written,
/// never claimed under a pin it would run past.
#[test]
fn a_self_claim_follows_its_tasks_place_and_never_leaves_isolation() {
    let Cloudy { mut w, cloud, mac, mac_place } = cloudy();
    let vps = pair(&mut w, "Hetzner CPX41", 2);
    vm_ready(&mut w, &mac);
    vm_ready(&mut w, &vps);
    let lab = w.project("Lab");
    let outcome = w.outcome(&lab, "Release");
    let file = |w: &mut World, title: &str, target: ExecTarget| {
        let mut task = item_under(&outcome, title);
        task.holder = Some(Holder::Agent { role: None });
        task.place = Some(mac_place.clone());
        task.target = Some(target);
        let member = w.member();
        w.file(member, task).0
    };
    let worker = |w: &mut World, title: &str| {
        let t = w.thread(Some(&lab), title);
        turn(w, &t, None, None, Some(&cloud));
        t
    };

    // `node:<mac>`: followed to the MacBook.
    let on_mac = file(&mut w, "Sign the build", node(&mac));
    let signer = worker(&mut w, "Signer");
    let applied = w.claim(&signer, &on_mac, HOUR).expect("claimed");
    let r = row(&w, &signer);
    assert_eq!((r.pinned_place.as_ref(), r.target.as_ref()), (Some(&mac_place), Some(&node(&mac))));
    assert_eq!(retargeted(&applied, &signer).len(), 1);

    // `vm:<mac>`: the MacBook's VM taken, never the bare machine.
    let in_vm = file(&mut w, "Build in the VM", vm(&mac));
    let builder = worker(&mut w, "Builder");
    let applied = w.claim(&builder, &in_vm, HOUR).expect("claimed");
    let r = row(&w, &builder);
    assert_eq!((r.pinned_place.as_ref(), r.target.as_ref()), (Some(&mac_place), Some(&vm(&mac))));
    let said = retargeted(&applied, &builder);
    assert_eq!(said.len(), 1);
    assert_eq!(said[0].detail["target"], serde_json::json!(vm(&mac)));
    // One in the MacBook's VM already: claimed as it is, nothing said.
    let again = file(&mut w, "Test in the VM", vm(&mac));
    let tester = w.thread(Some(&lab), "Tester");
    w.ok(w.member(), set_target(&tester, Some(vm(&mac))));
    let applied = w.claim(&tester, &again, HOUR).expect("claimed");
    assert_eq!(row(&w, &tester).target, Some(vm(&mac)));
    assert!(retargeted(&applied, &tester).is_empty());

    // Another machine's VM, or a sandbox: refused, nothing written.
    for (title, target) in [("Package elsewhere", vm(&vps)), ("Package in a sandbox", ExecTarget::Sandbox { provider: cloud.clone() })] {
        let task = file(&mut w, title, target);
        let claimer = worker(&mut w, title);
        let refused = w.claim(&claimer, &task, HOUR).expect_err("refused");
        assert!(matches!(&refused, Rejected::Conflict { reason } if reason.contains("its place and its target disagree")), "{title}: {refused:?}");
        let r = row(&w, &claimer);
        assert_eq!((r.pinned_place, r.target), (None, None), "{title}: nothing written");
        assert!(w.item(&task).claim.is_none(), "{title}: not claimed");
    }
}

/// Review 1 m3: a thread set to run in machine A's Isolated VM, pinned to
/// a place on machine B, moves into B's VM (never onto B itself); with B
/// running no Isolated VM, the pin is refused and nothing written.
#[test]
fn a_pin_moves_a_vm_thread_into_the_places_machines_vm() {
    let mut w = World::new();
    let a = pair(&mut w, "Studio Mac", 1);
    let b = pair(&mut w, "Build box", 2);
    let c = pair(&mut w, "Old laptop", 3);
    vm_ready(&mut w, &a);
    vm_ready(&mut w, &b);
    let (place_b, place_c) = (place_of(&w, &b), place_of(&w, &c));

    let isolated = w.thread(None, "In A's VM");
    w.ok(w.member(), set_target(&isolated, Some(vm(&a))));
    let applied = w.ok(w.member(), pin(&isolated, Some(&place_b)));
    let r = row(&w, &isolated);
    assert_eq!((r.pinned_place.as_ref(), r.target.as_ref()), (Some(&place_b), Some(&vm(&b))));
    assert_eq!(retargeted(&applied, &isolated).len(), 1);
    // Itself, from inside its VM: into another VM is no way out of one.
    w.ok(w.member(), set_target(&isolated, Some(vm(&a))));
    w.ok(w.member(), pin(&isolated, None));
    w.ok(World::agent(&isolated), pin(&isolated, Some(&place_b)));
    assert_eq!(row(&w, &isolated).target, Some(vm(&b)));

    // C runs no Isolated VM: refused, nothing written.
    let stuck = w.thread(None, "Also in A's VM");
    w.ok(w.member(), set_target(&stuck, Some(vm(&a))));
    let refused = w.refused(w.member(), pin(&stuck, Some(&place_c)));
    assert!(matches!(refused, Rejected::Invalid { .. }), "{refused:?}");
    let r = row(&w, &stuck);
    assert_eq!((r.pinned_place, r.target), (None, Some(vm(&a))), "nothing written");
}
