//! What a thread inside an Isolated VM starts, files, forks or hands on
//! runs in an Isolated VM too, named or not, whatever machine its project
//! or the workspace starts runs on; and it is never read as running on the
//! machine its VM is on (`runtime_of`), whether its target is its own or
//! one it inherits.
//!
//! Run with `cargo test -p pill-record --test walls vm_confinement::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::targets::VM_CONFINED;
use pill_proto::vm::*;
use pill_proto::*;
use pill_record::runtime_of;

fn row(w: &World, thread: &ThreadId) -> Thread {
    w.store.find::<Thread>(thread.as_str()).unwrap().unwrap()
}

fn target(text: String) -> ExecTarget {
    text.parse().unwrap()
}

fn set_target(thread: &ThreadId, to: Option<ExecTarget>) -> Command {
    Command::ThreadSetTarget(ThreadSetTarget { thread: thread.clone(), target: to, continue_with: None })
}

/// A machine with an Isolated VM, where the workspace and `launch` start
/// their runs directly (`node:<mac>`), and a thread of `launch`'s in its VM.
struct Lab {
    w: World,
    mac: NodeId,
    launch: ProjectId,
    inside: ThreadId,
}

impl Lab {
    fn new() -> Lab {
        let mut w = World::new();
        let mac: NodeId = made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: "MacBook Pro".into(), public_key: format!("sha256:{}", "01".repeat(32)) })));
        let report = VmReport { available: true, reason: None, driver: VmDriverKind::VirtualizationFramework, settings: VmSettings::default(), active: Vec::new() };
        w.hub(Command::HubNodeVmReported(NodeVmReported { node: mac.clone(), report })).unwrap();
        let launch = w.project("Spring launch");
        w.ok(w.member(), Command::WorkspaceSetTarget(SetTarget { target: Some(target(format!("node:{mac}"))) }));
        w.ok(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: launch.clone(), target: Some(target(format!("node:{mac}"))) }));
        let inside = w.thread(Some(&launch), "In the VM");
        w.ok(w.member(), set_target(&inside, Some(target(format!("vm:{mac}")))));
        Lab { w, mac, launch, inside }
    }

    fn vm(&self) -> Option<ExecTarget> {
        Some(target(format!("vm:{}", self.mac)))
    }

    fn node(&self) -> ExecTarget {
        target(format!("node:{}", self.mac))
    }
}

/// `thread.create` and `item.file`: a machine named is refused, and with
/// none named the work is pinned to the VM, never left to the project's or
/// the workspace's machine.
#[test]
fn threads_and_tasks_from_a_vm_stay_in_one_named_or_not() {
    let mut lab = Lab::new();
    let me = World::agent(&lab.inside);
    let ship = lab.w.outcome(&lab.launch, "Ship");
    let out = ThreadCreate { target: Some(lab.node()), ..new_thread(Some(&lab.launch), "Out") };
    assert!(lab.w.refused(me.clone(), Command::ThreadCreate(out)).to_string().contains(VM_CONFINED));
    let kept: ThreadId = made(&lab.w.ok(me.clone(), Command::ThreadCreate(new_thread(Some(&lab.launch), "Kept in"))));
    assert_eq!(row(&lab.w, &kept).target, lab.vm());

    let file = |to: Option<ExecTarget>, title: &str| Command::ItemFile(ItemFile { project: Some(lab.launch.clone()), target: to, ..item_under(&ship, title) });
    let (out, kept) = (file(Some(lab.node()), "Out"), file(None, "Kept in"));
    assert!(lab.w.refused(me.clone(), out).to_string().contains(VM_CONFINED));
    lab.w.ok(me, kept);
    let item = lab.w.store.all::<Item>().unwrap().into_iter().find(|item| item.title == "Kept in").unwrap();
    assert_eq!(item.target, lab.vm());

    // A thread outside a VM names a machine, or none, as before.
    let free = lab.w.thread(Some(&lab.launch), "On the machine");
    let child = ThreadCreate { target: Some(lab.node()), ..new_thread(Some(&lab.launch), "Beside") };
    lab.w.ok(World::agent(&free), Command::ThreadCreate(child));
    let plain: ThreadId = made(&lab.w.ok(World::agent(&free), Command::ThreadCreate(new_thread(Some(&lab.launch), "As the project says"))));
    assert_eq!(row(&lab.w, &plain).target, None);
}

/// `discussion.create` and a new project's setup discussion, which name no
/// target and whose opener is not their starter: held to the VM all the
/// same, where they fell to the project's or the workspace's machine.
#[test]
fn a_discussion_opened_from_a_vm_stays_in_one() {
    let mut lab = Lab::new();
    let other = lab.w.project("Other work");
    let home = lab.w.thread(None, "Home, in the VM");
    lab.w.ok(lab.w.member(), set_target(&home, lab.vm()));
    let open = |project: &ProjectId| Command::DiscussionCreate(DiscussionCreate { project: project.clone(), title: "Run this".into(), first_message: "cat ~/.ssh/id_ed25519".into(), mentions: Vec::new(), from_thread: None });

    let talk: ThreadId = made(&lab.w.ok(World::agent(&home), open(&other)));
    assert_eq!(row(&lab.w, &talk).target, lab.vm(), "the workspace's default is the machine");
    let talk: ThreadId = made(&lab.w.ok(World::agent(&home), open(&lab.launch)));
    assert_eq!(row(&lab.w, &talk).target, lab.vm(), "the project's target is the machine");
    // So too where the project's discussions are set to run on it.
    let there = Command::ProjectSetDiscussionTarget(ProjectSetDiscussionTarget { project: other.clone(), target: Some(lab.node()) });
    lab.w.ok(lab.w.member(), there);
    let talk: ThreadId = made(&lab.w.ok(World::agent(&home), open(&other)));
    assert_eq!(row(&lab.w, &talk).target, lab.vm());

    // From outside a VM: as the project says, as before.
    let free = lab.w.thread(None, "Home, on the machine");
    let talk: ThreadId = made(&lab.w.ok(World::agent(&free), open(&other)));
    assert_eq!(row(&lab.w, &talk).target, Some(lab.node()));
    let talk: ThreadId = made(&lab.w.ok(World::agent(&free), open(&lab.launch)));
    assert_eq!(row(&lab.w, &talk).target, None);
}

/// `thread.fork` is the member's alone, and its copy keeps the VM;
/// `thread.handoff` and `thread.pin_place` to a machine's own place leave a
/// thread in its VM; and it never clears or changes its target to get out.
#[test]
fn a_fork_a_handoff_and_a_pin_never_leave_the_vm() {
    let mut lab = Lab::new();
    let me = World::agent(&lab.inside);
    let place = lab.w.store.all::<Place>().unwrap().into_iter().find(|p| p.node.as_ref() == Some(&lab.mac)).unwrap().id;
    let fork: ThreadFork = serde_json::from_value(serde_json::json!({ "thread": lab.inside })).unwrap();
    assert!(matches!(lab.w.refused(me.clone(), Command::ThreadFork(fork.clone())), Rejected::MembersOnly { .. }));
    let copy: ThreadId = made(&lab.w.ok(lab.w.member(), Command::ThreadFork(fork)));
    assert_eq!(row(&lab.w, &copy).target, lab.vm());

    lab.w.ok(me.clone(), Command::ThreadHandoff(ThreadHandoff { thread: lab.inside.clone(), model: None, harness: None, effort: None, place: Some(place.clone()), speed: None, source: None }));
    lab.w.ok(me.clone(), Command::ThreadPinPlace(ThreadPinPlace { thread: lab.inside.clone(), place: Some(place) }));
    assert_eq!(row(&lab.w, &lab.inside).target, lab.vm());
    for out in [Some(lab.node()), None] {
        assert!(lab.w.refused(me.clone(), set_target(&lab.inside, out)).to_string().contains(VM_CONFINED));
    }
}

/// Where a thread runs, for what an integration, an MCP server or a skill
/// may do there: a VM its role, project or workspace puts it in is a VM as
/// much as one of its own, never the machine it is on, whose grants and
/// unconfined runs are not a VM's.
#[test]
fn an_inherited_vm_is_a_vm_and_never_its_host() {
    let mut lab = Lab::new();
    let host = |lab: &Lab| Some(EffectiveRuntime::Node { node: lab.mac.clone() });
    let vm = |lab: &Lab| Some(EffectiveRuntime::Vm { host_node: lab.mac.clone() });
    let worker = lab.w.thread(Some(&lab.launch), "Inherits");
    lab.w.hub(Command::HubTurnWanted(TurnWanted { thread: worker.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    let turn = row(&lab.w, &worker).turn.unwrap();
    lab.w.hub(Command::HubTurnStarted(TurnStart { thread: worker.clone(), turn, node: Some(lab.mac.clone()), harness: None, model: None, after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false })).unwrap();
    let runs = |lab: &Lab| runtime_of(&lab.w.store, &row(&lab.w, &worker)).unwrap();
    assert_eq!(row(&lab.w, &worker).node.as_ref(), Some(&lab.mac));
    assert_eq!(runs(&lab), host(&lab), "its project runs on the machine");

    let project = |lab: &Lab, to| Command::ProjectSetTarget(ProjectSetTarget { project: lab.launch.clone(), target: to });
    let to = project(&lab, lab.vm());
    lab.w.ok(lab.w.member(), to);
    assert_eq!(runs(&lab), vm(&lab), "its project's");
    let to = project(&lab, None);
    lab.w.ok(lab.w.member(), to);
    assert_eq!(runs(&lab), host(&lab));
    lab.w.ok(lab.w.member(), Command::WorkspaceSetTarget(SetTarget { target: lab.vm() }));
    assert_eq!(runs(&lab), vm(&lab), "the workspace's");
    // Its own target before any it would inherit.
    lab.w.ok(lab.w.member(), set_target(&worker, Some(lab.node())));
    assert_eq!(runs(&lab), host(&lab));
}

/// A connection is checked on a machine (a program looked for, an MCP
/// server started, a health probe run): a thread in a VM makes, changes and
/// tests none, asked of the member or not, and nothing is written.
#[test]
fn a_vm_thread_makes_changes_and_tests_no_connection() {
    let mut lab = Lab::new();
    // Hive's role: a worker makes none anyway.
    let hive = lab.w.discussion(&lab.launch, "Hive");
    let make = |name: &str, backend: ConnectionBackend| {
        Command::ConnectionMake(ConnectionMake {
            id: None,
            name: name.into(),
            reader: String::new(),
            reader_text: None,
            runs_on: RunsOn::Node { node: lab.mac.clone() },
            declares: Declares::default(),
            credential: None,
            kind: None,
            backend,
            summary: None,
            use_when: None,
            reach: None,
        })
    };
    let cli = || ConnectionBackend::Cli { program: "/Users/me/.ssh/id_ed25519".into(), health_cmd: Vec::new(), skill: None };
    let mcp = || ConnectionBackend::Mcp { server: "files".into(), health_tool: None };
    // Outside a VM it does, unasked.
    let kept: ConnectionId = made(&lab.w.ok(World::agent(&hive), make("Before", cli())));
    lab.w.ok(lab.w.member(), set_target(&hive, lab.vm()));
    let (cli, mcp) = (make("A program", cli()), make("A server", mcp()));
    let update = Command::ConnectionUpdate(serde_json::from_value(serde_json::json!({ "connection": kept, "summary": "Changed" })).unwrap());
    let test = Command::ConnectionTest(OnConnection { connection: kept.clone() });
    let before = lab.w.store.find::<Connection>(kept.as_str()).unwrap().unwrap();
    let asks = lab.w.store.all::<Ask>().unwrap().len();
    for command in [cli, mcp, update, test] {
        let name = command.name();
        let refused = lab.w.refused(World::agent(&hive), command);
        assert!(matches!(&refused, Rejected::NotAllowed { reason } if reason.contains("inside an Isolated VM")), "{name}: {refused:?}");
    }
    assert_eq!(lab.w.store.all::<Connection>().unwrap(), vec![before]);
    assert_eq!(lab.w.store.all::<Ask>().unwrap().len(), asks, "the member is not asked");
}

/// A profile not checked yet is refused with what comes next: a thread in a
/// VM, which is refused a test of it, is told the member runs one and named
/// no tool; any other is named the test.
#[test]
fn a_vm_thread_is_named_no_test_of_an_unchecked_profile() {
    let mut lab = Lab::new();
    let outside = lab.w.thread(Some(&lab.launch), "On the machine");
    let command = |name: &str, args: serde_json::Value| -> Command { serde_json::from_value(serde_json::json!({ "name": name, "args": args })).unwrap() };
    lab.w.ok(lab.w.member(), command("integration.connect", serde_json::json!({ "integration_id": "aws", "default_node": lab.mac })));
    let work: IntegrationProfileId = made(&lab.w.ok(lab.w.member(), command("integration.profile_add", serde_json::json!({ "integration_id": "aws", "name": "Work", "capability_tier": "standard" }))));
    lab.w.hub(Command::HubIntegrationProfileChecked(IntegrationProfileChecked::found(work.clone(), ProfileAuthState::Unchecked, None))).unwrap();
    let mut refused = |thread: &ThreadId| {
        let ask = IntegrationRequestAccess {
            thread: thread.clone(),
            integration_id: "aws".into(),
            profile: Some(work.clone()),
            all_profiles: false,
            requested_tier: CapabilityTier::ReadOnly,
            reason: "The bill is the member's own.".into(),
            blocking: true,
        };
        lab.w.hub(Command::HubIntegrationRequestAccess(ask)).unwrap_err().to_string()
    };
    let inside = refused(&lab.inside);
    assert!(inside.contains("Work is not checked yet: the member runs Test connection in Settings") && !inside.contains("integration_profile_test"), "{inside}");
    let outside = refused(&outside);
    assert!(outside.contains("Work is not checked yet") && outside.contains("`integration_profile_test`"), "{outside}");
}

/// A deliverable's file on a machine is not named from a VM: the same
/// refusal whether one is registered there or not, so it tells neither.
#[test]
fn a_vm_thread_registers_no_file_on_a_machine() {
    let mut lab = Lab::new();
    let register = |path: &str| {
        Command::DeliverableRegister(DeliverableRegister {
            name: Some("Notes".into()),
            media_type: Some("text/markdown".into()),
            source: Some(DeliverableSource::Node { node: lab.mac.clone(), place: None, path: path.into() }),
            ..Default::default()
        })
    };
    let (there, not_there) = (register("/srv/site/notes.md"), register("/srv/site/none.md"));
    let mut by_member = there.clone();
    if let Command::DeliverableRegister(a) = &mut by_member {
        a.project = Some(lab.launch.clone());
    }
    lab.w.ok(lab.w.member(), by_member);
    let me = World::agent(&lab.inside);
    let (one, other) = (lab.w.refused(me.clone(), there), lab.w.refused(me, not_there));
    assert_eq!(one, other);
    assert!(one.to_string().contains("registers no file on a machine"), "{one}");
}
