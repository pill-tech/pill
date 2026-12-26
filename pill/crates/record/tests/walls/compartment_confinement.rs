//! Work a thread puts on a machine that is not its own (a command, a thread
//! started there, a thread moved onto it) meets one gate, whichever way it
//! goes (`remote::check_exec_target`): open by default, refused where the
//! member turned the machine off, not there where the thread's work does
//! not reach it (a limited place, a sealed compartment), refused from an
//! Isolated VM, and asked of the member first, before anything is done,
//! where the thread's approvals ask everything.
//!
//! Run with `cargo test -p pill-record --test walls compartment_confinement::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::SqliteStore;

fn pair(w: &mut World, name: &str, n: u8) -> NodeId {
    made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: name.into(), public_key: format!("sha256:{}", format!("{n:02x}").repeat(32)) })))
}

fn place_of(w: &World, node: &NodeId) -> PlaceId {
    w.store.all::<Place>().unwrap().into_iter().find(|p| p.node.as_ref() == Some(node)).expect("the machine's place").id
}

fn row(w: &World, thread: &ThreadId) -> Thread {
    w.store.find::<Thread>(thread.as_str()).unwrap().expect("the thread")
}

fn threads(w: &World) -> usize {
    w.store.all::<Thread>().unwrap().len()
}

/// Every thread but the hub's hidden ones: a task it could not start is told
/// to the project's Hive, in a hidden thread opened for it.
fn shown(w: &World) -> usize {
    w.store.all::<Thread>().unwrap().iter().filter(|t| !t.origin.is_hidden_hub()).count()
}

fn asks(w: &World) -> usize {
    w.store.all::<Ask>().unwrap().len()
}

fn jobs(w: &World) -> usize {
    w.store.all::<Job>().unwrap().len()
}

fn on(node: &NodeId) -> ExecTarget {
    format!("node:{node}").parse().unwrap()
}

fn turned(w: &mut World, node: &NodeId, enabled: bool) {
    w.ok(w.member(), Command::NodeRemoteCommandsConfigure(NodeRemoteCommandsConfigure { node: node.clone(), enabled }));
}

fn asks_first(w: &mut World, asks_first: AsksFirst) {
    w.ok(w.member(), Command::WorkspaceSetAsksFirst(SetAsksFirst { asks_first }));
}

/// A cloud sandbox provider, and `thread` running in a sandbox of its own.
fn in_the_cloud(w: &mut World, thread: &ThreadId) {
    if w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers.is_empty() {
        w.ok(
            w.member(),
            Command::SandboxProviderAdd(SandboxProviderAdd {
                kind: SandboxKind::Custom,
                plugin: "/opt/pill-sandbox-cloud".into(),
                name: Some("Cloud".into()),
                credential: None,
                fields: Some(SandboxFields::default()),
                capabilities: Some(SandboxCapabilities { endpoint: true, resume: true, isolated: true, closed_inbound: None, endpoint_revoke: false }),
                key: None,
                setup_url: None,
                tier: None,
                use_for_heavy_jobs: false,
            }),
        );
    }
    w.ok(w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: thread.clone(), target: Some(ExecTarget::SandboxAuto), continue_with: None }));
}

fn create(title: &str, target: Option<ExecTarget>) -> Command {
    let mut thread = new_thread(None, title);
    thread.target = target;
    Command::ThreadCreate(thread)
}

fn set_target(thread: &ThreadId, target: Option<ExecTarget>) -> Command {
    Command::ThreadSetTarget(ThreadSetTarget { thread: thread.clone(), target, continue_with: None })
}

fn pin(thread: &ThreadId, place: &PlaceId) -> Command {
    Command::ThreadPinPlace(ThreadPinPlace { thread: thread.clone(), place: Some(place.clone()) })
}

fn hand_off(thread: &ThreadId, place: &PlaceId) -> Command {
    Command::ThreadHandoff(ThreadHandoff { thread: thread.clone(), model: None, harness: None, effort: None, place: Some(place.clone()), source: None, speed: None })
}

fn run_on(thread: &ThreadId, node: &NodeId) -> Command {
    Command::JobStart(JobStart { secrets: Default::default(), id: None, thread: thread.clone(), command: "ls".into(), place: None, sandbox: None, notify_on_end: None, node: Some(node.clone()), folder: None })
}

fn answer(ask: &Ask, value: AnswerValue) -> Command {
    Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.id.clone(), part: ask.parts[0].id.clone(), value, through: "the app".into(), note: String::new(), expect_rev: None })
}

fn raised(applied: &Applied) -> Ask {
    match &applied.output {
        Output::Raised { ask } => (**ask).clone(),
        other => panic!("no ask was raised: {other:?}"),
    }
}

/// A thread in the cloud, a helper under it in the cloud too, and a machine:
/// each way the first puts work on the machine.
struct Cloud {
    w: World,
    mac: NodeId,
    place: PlaceId,
    cloud: ThreadId,
    child: ThreadId,
}

fn cloud(project: Option<&str>) -> Cloud {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    let place = place_of(&w, &mac);
    let project = project.map(|name| w.project(name));
    let cloud = match &project {
        Some(project) => w.hive(project),
        None => w.thread(None, "In the cloud"),
    };
    in_the_cloud(&mut w, &cloud);
    let mut helper = new_thread(project.as_ref(), "Its helper");
    helper.target = Some(ExecTarget::SandboxAuto);
    helper.parent = Some(ThreadParent { thread: cloud.clone(), parent_as: ParentAs::Helper });
    let child = made(&w.ok(World::agent(&cloud), Command::ThreadCreate(helper)));
    Cloud { w, mac, place, cloud, child }
}

impl Cloud {
    /// Every way onto the machine, by the thread in the cloud.
    fn ways(&self) -> Vec<(&'static str, Command)> {
        let project = row(&self.w, &self.cloud).project;
        vec![
            ("thread.create, named", {
                let mut thread = new_thread(project.as_ref(), "On the Mac");
                thread.target = Some(on(&self.mac));
                Command::ThreadCreate(thread)
            }),
            ("thread.create, at its place", {
                let mut thread = new_thread(project.as_ref(), "At the Mac");
                thread.place = Some(self.place.clone());
                Command::ThreadCreate(thread)
            }),
            ("thread.set_target", set_target(&self.child, Some(on(&self.mac)))),
            ("thread.set_target, itself", set_target(&self.cloud, Some(on(&self.mac)))),
            ("thread.pin_place", pin(&self.child, &self.place)),
            ("thread.handoff", hand_off(&self.child, &self.place)),
        ]
    }

    /// Each way refused as `is` says, with nothing asked, made, run or moved.
    fn each_refused(&mut self, is: impl Fn(&Rejected) -> bool) {
        let before = (threads(&self.w), asks(&self.w), jobs(&self.w));
        let targets = (row(&self.w, &self.cloud).target, row(&self.w, &self.child).target);
        let mut ways = self.ways();
        ways.push(("job.start", run_on(&self.cloud, &self.mac)));
        for (what, command) in ways {
            let refused = self.w.refused(World::agent(&self.cloud), command);
            assert!(is(&refused), "{what}: {refused:?}");
        }
        assert_eq!((threads(&self.w), asks(&self.w), jobs(&self.w)), before, "nothing made nor asked");
        assert_eq!((row(&self.w, &self.cloud).target, row(&self.w, &self.child).target), targets, "nothing moved");
    }
}

/// Each way a task names the machine its worker runs on.
fn task_ways(outcome: &OutcomeId, mac: &NodeId, place: &PlaceId) -> Vec<(&'static str, ItemFile)> {
    let mut target = item_under(outcome, "Named");
    target.target = Some(on(mac));
    let mut at = item_under(outcome, "At its place");
    at.place = Some(place.clone());
    let mut needs = item_under(outcome, "Needs its place");
    needs.waits_on = vec![NewWait { on: WaitOn::Needs { of: Needs::Place { place: place.clone() } }, stuck_after: None, when: None, on_skip: Default::default() }];
    vec![("item.file, target", target), ("item.file, place", at), ("item.file, needs", needs)]
}

/// Held for `role`, for the hub to start a worker on.
fn for_the_hub(mut file: ItemFile, role: &RoleId, auto: bool) -> ItemFile {
    file.holder = Some(Holder::Agent { role: Some(role.clone()) });
    file.auto_dispatch = Some(auto);
    file
}

fn dispatch(project: &ProjectId, item: &ItemId) -> Command {
    Command::ItemBatch(ItemBatch { retention_sources: Default::default(), project: Some(project.clone()), action: BatchAction::Dispatch, items: vec![item.clone()], role: None, lease_ms: None, reason: None, recheck_condition: None, auto_dispatch: None, note: None, prompt: None, target: None })
}

/// The one result of a batch: whether it went, and why not.
fn batched(applied: &Applied) -> (bool, String) {
    match &applied.output {
        Output::Batched { results, .. } => (results[0].ok, results[0].error.clone().unwrap_or_default()),
        other => panic!("not a batch's answer: {other:?}"),
    }
}

fn off(refused: &Rejected) -> bool {
    matches!(refused, Rejected::NotAllowed { reason } if reason.contains("Remote commands are off"))
}

fn not_there(refused: &Rejected) -> bool {
    matches!(refused, Rejected::NotFound { .. })
}

/// Mode 1: open. A thread in the cloud starts threads on the machine, named,
/// at its place or left to the hub, and moves threads onto it, unasked; a
/// command there is still asked.
#[test]
fn open_a_cloud_thread_works_on_a_reached_machine_unasked() {
    for n in 0..6 {
        let mut c = cloud(None);
        let before = asks(&c.w);
        let (what, command) = c.ways().remove(n);
        let done = c.w.ok(World::agent(&c.cloud), command);
        assert!(!matches!(done.output, Output::Raised { .. } | Output::Skipped { .. }), "{what}: {:?}", done.output);
        assert_eq!(asks(&c.w), before, "{what}: nothing asked");
    }
    let mut c = cloud(None);
    let before = asks(&c.w);
    c.w.ok(World::agent(&c.cloud), create("Anywhere", None));
    assert_eq!(asks(&c.w), before);
    raised(&c.w.ok(World::agent(&c.cloud), run_on(&c.cloud, &c.mac)));
}

/// Mode 2: the machine turned off. Every way refused, with how to ask for
/// it, one naming no machine too; back on, each goes again. A machine left
/// on takes the thread that names none.
#[test]
fn off_no_way_puts_a_thread_on_the_machine() {
    let mut c = cloud(None);
    let mac = c.mac.clone();
    turned(&mut c.w, &mac, false);
    c.each_refused(off);
    let refused = c.w.refused(World::agent(&c.cloud), create("Anywhere", None));
    assert!(off(&refused), "{refused:?}");
    // Its own sandbox kept off the machine by its target alone: cleared, it
    // would go wherever the places send it.
    let refused = c.w.refused(World::agent(&c.cloud), set_target(&c.child, None));
    assert!(off(&refused), "{refused:?}");
    // Inherited: where new runs start.
    c.w.ok(c.w.member(), Command::WorkspaceSetTarget(SetTarget { target: Some(on(&mac)) }));
    let refused = c.w.refused(World::agent(&c.cloud), create("Inherits the Mac", None));
    assert!(off(&refused), "{refused:?}");
    c.w.ok(c.w.member(), Command::WorkspaceSetTarget(SetTarget { target: None }));
    // Another machine takes it; the member's own moves are never held.
    pair(&mut c.w, "Studio", 2);
    c.w.ok(World::agent(&c.cloud), create("Anywhere", None));
    let (child, cloud) = (c.child.clone(), c.cloud.clone());
    c.w.ok(c.w.member(), set_target(&child, Some(on(&mac))));
    c.w.ok(c.w.member(), set_target(&child, Some(ExecTarget::SandboxAuto)));
    turned(&mut c.w, &mac, true);
    c.w.ok(World::agent(&cloud), set_target(&child, Some(on(&mac))));
}

/// A thread on the machine itself is not from elsewhere: it starts and
/// keeps threads there with the machine turned off; one on another machine
/// is.
#[test]
fn off_a_thread_on_the_machine_goes_on_there() {
    let mut w = World::new();
    let (mac, studio) = (pair(&mut w, "MacBook Pro", 1), pair(&mut w, "Studio", 2));
    let (here, there) = (w.thread(None, "On the Mac"), w.thread(None, "On the studio"));
    for (thread, node) in [(&here, &mac), (&there, &studio)] {
        let place = place_of(&w, node);
        w.ok(w.member(), pin(thread, &place));
        w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
        let turn = row(&w, thread).turn.expect("a turn");
        w.hub(Command::HubTurnStarted(TurnStart { thread: thread.clone(), turn, node: Some(node.clone()), harness: None, model: None, after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false })).unwrap();
    }
    turned(&mut w, &mac, false);
    w.ok(World::agent(&here), create("Beside it", Some(on(&mac))));
    w.ok(World::agent(&here), create("Anywhere", None));
    let refused = w.refused(World::agent(&there), create("From the studio", Some(on(&mac))));
    assert!(off(&refused), "{refused:?}");
}

/// Mode 3: a place kept for another project. Mode 4: work in a sealed
/// compartment. The machine is not there, whichever way is tried, and
/// turned off it reads the same.
#[test]
fn limited_or_sealed_the_machine_is_not_there() {
    for sealed in [false, true] {
        let mut c = cloud(Some("Launch"));
        let launch = row(&c.w, &c.cloud).project.expect("its project");
        let outcome = c.w.outcome(&launch, "Ship");
        if sealed {
            let vault: CompartmentId = made(&c.w.ok(c.w.member(), serde_json::from_value(serde_json::json!({ "name": "compartment.create", "args": { "name": "Clients", "sealed": true } })).unwrap()));
            c.w.ok(c.w.member(), serde_json::from_value(serde_json::json!({ "name": "project.set_compartment", "args": { "project": launch, "compartment": vault } })).unwrap());
        } else {
            let other = c.w.project("Office");
            let reach = Reach { projects: ProjectReach::Only { projects: vec![other] }, ..Reach::nowhere() };
            c.w.ok(c.w.member(), Command::ReachSet(ReachSet { inherit: false, target: ReachTarget::Place { place: c.place.clone() }, reach: Some(reach), force: true }));
        }
        let mac = c.mac.clone();
        for enabled in [true, false] {
            turned(&mut c.w, &mac, enabled);
            let before = (threads(&c.w), asks(&c.w), jobs(&c.w));
            let mut ways = c.ways();
            ways.push(("job.start", run_on(&c.cloud, &mac)));
            for (what, file) in task_ways(&outcome, &mac, &c.place) {
                ways.push((what, Command::ItemFile(file)));
            }
            for (what, command) in ways {
                let refused = c.w.refused(World::agent(&c.cloud), command);
                assert!(not_there(&refused), "sealed {sealed}, on {enabled}, {what}: {refused:?}");
                // Said of the id it named itself, and nothing more of it.
                assert!(!format!("{refused:?} {refused}").contains("MacBook"), "sealed {sealed}, {what}: {refused:?}");
            }
            // One nothing is paired as reads the same.
            let ghost: NodeId = IdGen::new().id(77);
            let refused = c.w.refused(World::agent(&c.cloud), set_target(&c.child, Some(on(&ghost))));
            assert!(not_there(&refused), "{refused:?}");
            assert_eq!((threads(&c.w), asks(&c.w), jobs(&c.w)), before);
        }
    }
}

/// Mode 5: approvals that ask everything. Each way is asked of the member
/// before anything is there, on his own word too; a no leaves nothing, a yes
/// does it once, as the thread that asked.
#[test]
fn everything_is_asked_before_a_thread_is_put_on_the_machine() {
    for n in 0..6 {
        let mut c = cloud(None);
        asks_first(&mut c.w, AsksFirst::Everything);
        // His own message is what its turn acts on: asked all the same.
        c.w.ok(c.w.member(), Command::ThreadSend(ThreadText { thread: c.cloud.clone(), text: "Work on my Mac".into(), mentions: Vec::new(), execution_target: None, draft: None }));
        let before = (threads(&c.w), jobs(&c.w));
        let (what, command) = c.ways().remove(n);
        let ask = raised(&c.w.ok(World::agent(&c.cloud), command.clone()));
        assert!(ask.title.contains("MacBook Pro") && ask.gate.is_none() && ask.for_hive.is_none(), "{what}: {ask:?}");
        assert_eq!((threads(&c.w), jobs(&c.w)), before, "{what}: nothing before his yes");
        assert_eq!((row(&c.w, &c.child).pinned_place, row(&c.w, &c.child).target), (None, Some(ExecTarget::SandboxAuto)), "{what}");
        c.w.ok(c.w.member(), answer(&ask, AnswerValue::No));
        assert_eq!(threads(&c.w), before.0, "{what}: a no leaves nothing");
        let ask = raised(&c.w.ok(World::agent(&c.cloud), command));
        c.w.ok(c.w.member(), answer(&ask, AnswerValue::Yes));
        assert!(c.w.ask(&ask.id).parts[0].answer.as_ref().is_some_and(|given| given.used.is_some()), "{what}: used once");
        if what.starts_with("thread.create") {
            assert_eq!(threads(&c.w), before.0 + 1, "{what}");
            let made = c.w.store.all::<Thread>().unwrap().into_iter().find(|t| t.title.ends_with("the Mac")).expect("the thread");
            assert_eq!(made.origin, ThreadOrigin::Thread { thread: c.cloud.clone() }, "started by the thread, not the member");
            let told: String = row(&c.w, &c.cloud).queued.iter().map(|m| m.text.clone()).collect();
            assert!(told.contains(made.id.as_str()), "told its id: {told}");
        } else {
            let moved = if what.ends_with("itself") { &c.cloud } else { &c.child };
            assert_eq!(row(&c.w, moved).target, Some(on(&c.mac)), "{what}");
        }
    }
    // One left to the hub, which would run on a machine; and one that stays
    // in the cloud, asked of nobody.
    let mut c = cloud(None);
    asks_first(&mut c.w, AsksFirst::Everything);
    raised(&c.w.ok(World::agent(&c.cloud), create("Anywhere", None)));
    let before = asks(&c.w);
    c.w.ok(World::agent(&c.cloud), create("In the cloud too", Some(ExecTarget::SandboxAuto)));
    assert_eq!(asks(&c.w), before);
}

/// Mode 5: a command there is asked each time: neither his word nor a
/// standing approval carries it, and its ask makes none.
#[test]
fn everything_is_asked_before_each_command_whatever_covers_it() {
    let mut c = cloud(None);
    let gate = format!("job.remote:{}:-", c.mac);
    c.w.ok(
        c.w.member(),
        Command::RuleAdd(RuleAdd {
            id: None,
            scope: Scope::Workspace,
            role: None,
            text: "Commands on the Mac".into(),
            origin: None,
            kind: RuleKind::Standing { standing: Standing { gate, limits: Limits::default(), per_thing: false, never: Vec::new(), notice_after_use: false } },
            private: false,
            answers: Vec::new(),
            replaces: Vec::new(),
        }),
    );
    assert!(matches!(c.w.ok(World::agent(&c.cloud), run_on(&c.cloud, &c.mac)).output, Output::Created { .. }), "covered by the standing approval");
    asks_first(&mut c.w, AsksFirst::Everything);
    let before = jobs(&c.w);
    let ask = raised(&c.w.ok(World::agent(&c.cloud), run_on(&c.cloud, &c.mac)));
    assert!(ask.gate.is_none(), "no `always` that would not hold");
    assert_eq!(jobs(&c.w), before);
}

/// Mode 5: what the walls refuse is refused at once, never asked about; and
/// walls moved while the ask was open refuse its yes, with nothing done.
#[test]
fn everything_never_asks_past_a_wall_and_weighs_it_again_on_the_yes() {
    let mut c = cloud(None);
    let mac = c.mac.clone();
    asks_first(&mut c.w, AsksFirst::Everything);
    let start = raised(&c.w.ok(World::agent(&c.cloud), create("On the Mac", Some(on(&mac)))));
    let child = c.child.clone();
    let moving = raised(&c.w.ok(World::agent(&c.cloud), set_target(&child, Some(on(&mac)))));
    turned(&mut c.w, &mac, false);
    c.each_refused(off);
    let before = threads(&c.w);
    for ask in [&start, &moving] {
        c.w.ok(c.w.member(), answer(ask, AnswerValue::Yes));
        assert_eq!(c.w.ask(&ask.id).state, AskState::Withdrawn);
    }
    assert_eq!(threads(&c.w), before, "nothing started");
    assert_eq!(row(&c.w, &child).target, Some(ExecTarget::SandboxAuto), "nothing moved");
    let told: String = row(&c.w, &c.cloud).queued.iter().map(|m| m.text.clone()).collect();
    assert!(told.contains("Remote commands are off"), "{told}");
}

/// A role's own approvals stand over the workspace's, either way.
#[test]
fn a_roles_approvals_decide_over_the_workspaces() {
    let mut w = World::new();
    let mac = pair(&mut w, "MacBook Pro", 1);
    let launch = w.project("Launch");
    let careful = w.role("Careful", |r| {
        r.scope = Scope::Project { project: launch.clone() };
        r.asks_first = Some(AsksFirst::Everything);
    });
    let thread = w.thread_in(&launch, &careful, "Careful work");
    let mut child = new_thread(Some(&launch), "On the Mac");
    child.target = Some(on(&mac));
    raised(&w.ok(World::agent(&thread), Command::ThreadCreate(child)));
}

/// Mode 6: a thread in an Isolated VM puts nothing on a machine: each way
/// that names one is refused, and a thread it starts at a machine's place,
/// naming no target, is made in its own VM, never there.
#[test]
fn an_isolated_thread_puts_nothing_on_a_machine() {
    let mut c = cloud(None);
    let mac = c.mac.clone();
    let studio = pair(&mut c.w, "Studio", 2);
    let report = pill_proto::vm::VmReport { available: true, reason: None, driver: VmDriverKind::VirtualizationFramework, settings: pill_proto::vm::VmSettings::default(), active: Vec::new() };
    c.w.hub(Command::HubNodeVmReported(NodeVmReported { node: studio.clone(), report })).unwrap();
    let cloud = c.cloud.clone();
    c.w.ok(c.w.member(), set_target(&cloud, Some(format!("vm:{studio}").parse().unwrap())));
    for everything in [AsksFirst::Nothing, AsksFirst::Everything] {
        asks_first(&mut c.w, everything);
        let asked = asks(&c.w);
        let mut ways = c.ways();
        ways.push(("job.start", run_on(&c.cloud, &mac)));
        for (what, command) in ways {
            if what == "thread.create, at its place" {
                let made: ThreadId = made(&c.w.ok(World::agent(&cloud), command));
                assert_eq!(row(&c.w, &made).target, Some(format!("vm:{studio}").parse().unwrap()), "kept in its starter's VM");
                continue;
            }
            let refused = c.w.refused(World::agent(&cloud), command);
            assert!(matches!(&refused, Rejected::NotAllowed { reason } if reason.contains("Isolated VM")), "{what}: {refused:?}");
        }
        assert_eq!((asks(&c.w), jobs(&c.w)), (asked, 0), "nothing asked nor run");
        assert_eq!(row(&c.w, &c.child).target, Some(ExecTarget::SandboxAuto), "nothing moved");
    }
}

/// A task that names the machine for its worker is held to the same gate.
#[test]
fn a_task_names_no_machine_that_takes_no_work_from_elsewhere() {
    let mut c = cloud(Some("Launch"));
    let launch = row(&c.w, &c.cloud).project.expect("its project");
    let outcome = c.w.outcome(&launch, "Ship");
    let mac = c.mac.clone();
    let named = |title: &str| {
        let mut file = item_under(&outcome, title);
        file.target = Some(on(&mac));
        Command::ItemFile(file)
    };
    c.w.ok(World::agent(&c.cloud), named("Build it"));
    turned(&mut c.w, &mac, false);
    let refused = c.w.refused(World::agent(&c.cloud), named("Sign it"));
    assert!(off(&refused), "{refused:?}");
}

/// A worker the hub starts on a task runs only where whoever filed it may put
/// work: named, by a place, by one it needs, or left to the hub; started by
/// itself or by a batch. A machine turned off gets none, and one of a caller
/// whose approvals ask everything none unasked. The member's own tasks are
/// never held. Filed by a worker in the cloud, as the hub leaves what a Hive
/// files to that Hive until its turn ends.
#[test]
fn a_task_starts_no_worker_where_its_filer_may_put_no_work() {
    // Open: each starts one there, the hub's, on the filer's word.
    for n in 0..4 {
        let mut c = cloud(Some("Launch"));
        let (launch, outcome, builder) = task_world(&mut c);
        let (what, file) = started_ways(&c, &outcome).remove(n);
        let (item, _) = c.w.file(World::agent(&c.child), for_the_hub(file, &builder, true));
        let worker = row(&c.w, &c.w.item(&item).claim.unwrap_or_else(|| panic!("{what}: started")).thread);
        assert_eq!(worker.placed_by, Some(World::agent(&c.child)), "{what}");
        assert_eq!(worker.project, Some(launch), "{what}");
    }
    for everything in [false, true] {
        for n in 0..4 {
            let mut c = cloud(Some("Launch"));
            let (launch, outcome, builder) = task_world(&mut c);
            let (what, file) = started_ways(&c, &outcome).remove(n);
            let mac = c.mac.clone();
            match everything {
                true => asks_first(&mut c.w, AsksFirst::Everything),
                false => turned(&mut c.w, &mac, false),
            }
            let says = if everything { "`thread_create`" } else { "Remote commands are off" };
            let before = (shown(&c.w), asks(&c.w));
            // Naming the machine: refused as it is filed.
            if n < 3 {
                for auto in [true, false] {
                    let refused = c.w.refused(World::agent(&c.child), Command::ItemFile(for_the_hub(file.clone(), &builder, auto)));
                    assert!(refused.to_string().contains(says), "{what}: {refused}");
                }
                // The member's, handed on by the cloud's Hive to be started.
                let mut theirs = file.clone();
                theirs.title = "The member's".into();
                let (item, _) = c.w.file(c.w.member(), for_the_hub(theirs, &builder, false));
                let refused = c.w.refused(World::agent(&c.cloud), Command::ItemHold(serde_json::from_value(serde_json::json!({ "item": item, "holder": { "kind": "agent", "role": builder }, "auto_dispatch": true })).unwrap()));
                assert!(refused.to_string().contains(says), "{what}: {refused}");
                let (went, why) = batched(&c.w.ok(World::agent(&c.cloud), dispatch(&launch, &item)));
                assert!(!went && why.contains(says), "{what}: {why}");
                assert_eq!((shown(&c.w), asks(&c.w)), before, "{what}");
            } else {
                // Left to the hub: filed, its worker not started,
                // and the hub told not to try again.
                let (item, _) = c.w.file(World::agent(&c.child), for_the_hub(file.clone(), &builder, true));
                assert!(c.w.item(&item).claim.is_none() && !c.w.item(&item).auto_dispatch, "{what}: {:?}", c.w.item(&item));
                let mut later = file.clone();
                later.title = "Later".into();
                let (item, _) = c.w.file(World::agent(&c.child), for_the_hub(later, &builder, false));
                let (went, why) = batched(&c.w.ok(World::agent(&c.cloud), dispatch(&launch, &item)));
                assert!(!went && why.contains(says), "{what}: {why}");
                assert_eq!((shown(&c.w), asks(&c.w)), before, "{what}");
            }
            // The member's word is his own.
            let mut own = file;
            own.title = "His own".into();
            let (item, _) = c.w.file(c.w.member(), for_the_hub(own, &builder, true));
            assert!(c.w.item(&item).claim.is_some(), "{what}: the member's");
        }
    }
}

/// A role whose workers the hub starts, and a part to file under.
fn task_world(c: &mut Cloud) -> (ProjectId, OutcomeId, RoleId) {
    let launch = row(&c.w, &c.cloud).project.expect("its project");
    let outcome = c.w.outcome(&launch, "Ship");
    let builder = c.w.project_role(&launch, ProjectRole::Workhorse);
    (launch, outcome, builder)
}

/// [`task_ways`], and one whose worker nothing names a machine for.
fn started_ways(c: &Cloud, outcome: &OutcomeId) -> Vec<(&'static str, ItemFile)> {
    let mut ways = task_ways(outcome, &c.mac, &c.place);
    ways.push(("left to the hub", item_under(outcome, "Anywhere")));
    ways
}

/// The same where the machine is what the project's work inherits.
#[test]
fn a_task_that_inherits_a_machine_turned_off_starts_no_worker_there() {
    let mut c = cloud(Some("Launch"));
    let (_, outcome, builder) = task_world(&mut c);
    let mac = c.mac.clone();
    pair(&mut c.w, "Studio", 2);
    c.w.ok(c.w.member(), Command::WorkspaceSetTarget(SetTarget { target: Some(on(&mac)) }));
    // Open, it starts there: what the refusals below hold back.
    let (item, _) = c.w.file(World::agent(&c.child), for_the_hub(item_under(&outcome, "Open"), &builder, true));
    assert!(c.w.item(&item).claim.is_some(), "started while the machine is on");
    asks_first(&mut c.w, AsksFirst::Everything);
    let before = shown(&c.w);
    let (item, _) = c.w.file(World::agent(&c.child), for_the_hub(item_under(&outcome, "Unasked"), &builder, true));
    assert!(c.w.item(&item).claim.is_none() && shown(&c.w) == before, "never unasked");
    asks_first(&mut c.w, AsksFirst::Nothing);
    turned(&mut c.w, &mac, false);
    let (item, _) = c.w.file(World::agent(&c.child), for_the_hub(item_under(&outcome, "Inherits"), &builder, true));
    assert!(c.w.item(&item).claim.is_none() && shown(&c.w) == before, "another machine being on changes nothing");
    let (item, _) = c.w.file(c.w.member(), for_the_hub(item_under(&outcome, "The member's"), &builder, true));
    assert!(c.w.item(&item).claim.is_some());
}

/// A thread another moves is there on that one's word, whoever started it:
/// what the hub keeps off a machine turned off by (`Thread::placed_by`).
#[test]
fn a_thread_moved_is_where_it_is_on_its_movers_word() {
    let mut c = cloud(Some("Launch"));
    let launch = row(&c.w, &c.cloud).project.expect("its project");
    pair(&mut c.w, "Studio", 2);
    let mac = c.mac.clone();
    turned(&mut c.w, &mac, false);
    let mut theirs = new_thread(Some(&launch), "The member's");
    theirs.target = Some(ExecTarget::SandboxAuto);
    let theirs: ThreadId = made(&c.w.ok(c.w.member(), Command::ThreadCreate(theirs)));
    assert_eq!(row(&c.w, &theirs).placed_by, None);
    c.w.ok(World::agent(&c.cloud), set_target(&theirs, None));
    let moved = row(&c.w, &theirs);
    assert!(matches!(moved.origin, ThreadOrigin::Member { .. }), "{:?}", moved.origin);
    assert_eq!(moved.placed_by, Some(World::agent(&c.cloud)));
    c.w.ok(c.w.member(), set_target(&theirs, Some(ExecTarget::SandboxAuto)));
    assert_eq!(row(&c.w, &theirs).placed_by, Some(c.w.member()));
}

/// A thread that only reads puts no work on another machine, one it names
/// or whichever the hub picks; another still moves it there.
#[test]
fn a_thread_that_only_reads_is_moved_by_others_and_moves_nothing() {
    let mut c = cloud(Some("Launch"));
    let launch = row(&c.w, &c.cloud).project.expect("its project");
    let reader = c.w.role("Reader", |r| {
        r.scope = Scope::Project { project: launch.clone() };
        r.reads_only = true;
    });
    let reading = c.w.thread_in(&launch, &reader, "Reading");
    c.w.ok(c.w.member(), set_target(&reading, Some(ExecTarget::SandboxAuto)));
    let mac = c.mac.clone();
    for target in [Some(on(&mac)), None] {
        let refused = c.w.refused(World::agent(&reading), set_target(&reading, target.clone()));
        assert!(refused.to_string().contains("only reads"), "{target:?}: {refused}");
    }
    c.w.ok(World::agent(&c.cloud), set_target(&reading, Some(on(&mac))));
    assert_eq!(row(&c.w, &reading).target, Some(on(&mac)));
}

/// A thread set to run in a cloud sandbox is not at home on its place's
/// machine before its first turn either.
#[test]
fn a_thread_bound_for_a_sandbox_is_not_at_home_on_its_places_machine() {
    let mut c = cloud(None);
    let mut early = new_thread(None, "Not started");
    early.place = Some(c.place.clone());
    early.target = Some(ExecTarget::SandboxAuto);
    let early: ThreadId = made(&c.w.ok(c.w.member(), Command::ThreadCreate(early)));
    let mac = c.mac.clone();
    raised(&c.w.ok(World::agent(&early), run_on(&early, &mac)));
    turned(&mut c.w, &mac, false);
    let refused = c.w.refused(World::agent(&early), run_on(&early, &mac));
    assert!(off(&refused), "{refused:?}");
}

/// Approvals that ask everything: a discussion whose Hive would run on
/// another machine is asked of the member before it is there.
#[test]
fn everything_a_discussion_on_the_machine_is_asked_first() {
    let mut c = cloud(Some("Launch"));
    let office = c.w.project("Office");
    let mac = c.mac.clone();
    c.w.ok(c.w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: office.clone(), target: Some(on(&mac)) }));
    let open = |title: &str| Command::DiscussionCreate(DiscussionCreate { project: office.clone(), title: title.into(), first_message: "What about the desks?".into(), mentions: Vec::new(), from_thread: None });
    let before = threads(&c.w);
    c.w.ok(World::agent(&c.cloud), open("Unasked"));
    assert_eq!(threads(&c.w), before + 1, "open: at once");
    asks_first(&mut c.w, AsksFirst::Everything);
    let ask = raised(&c.w.ok(World::agent(&c.cloud), open("Desks")));
    assert!(ask.title.contains("MacBook Pro"), "{ask:?}");
    assert_eq!(threads(&c.w), before + 1, "nothing before his yes");
    c.w.ok(c.w.member(), answer(&ask, AnswerValue::Yes));
    let opened = c.w.store.all::<Thread>().unwrap().into_iter().find(|t| t.title == "Desks").expect("the discussion");
    assert_eq!((opened.project, opened.origin), (Some(office), ThreadOrigin::Thread { thread: c.cloud.clone() }));
}

/// A thread moved into a project whose work runs on the machine goes there
/// on its mover's word: unasked while open, refused while the machine is
/// off, asked first where approvals ask everything. Moved where it goes on
/// as it was, it is asked of nobody.
#[test]
fn a_thread_moved_into_a_project_on_the_machine_is_held_to_it() {
    let moved_into = |thread: &ThreadId, project: &ProjectId| Command::ThreadMove(ThreadMove { thread: thread.clone(), project: Some(project.clone()) });
    let set_up = || {
        let mut c = cloud(None);
        let (office, studio) = (c.w.project("Office"), c.w.project("Studio"));
        let mac = c.mac.clone();
        c.w.ok(c.w.member(), Command::WorkspaceSetTarget(SetTarget { target: Some(ExecTarget::SandboxAuto) }));
        c.w.ok(c.w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: office.clone(), target: Some(on(&mac)) }));
        // One that names no target of its own.
        let child: ThreadId = made(&c.w.ok(World::agent(&c.cloud), create("Inherits", None)));
        (c, office, studio, child)
    };
    let (mut c, office, _, child) = set_up();
    let before = asks(&c.w);
    c.w.ok(World::agent(&c.cloud), moved_into(&child, &office));
    assert_eq!((row(&c.w, &child).project, row(&c.w, &child).placed_by), (Some(office), Some(World::agent(&c.cloud))));
    assert_eq!(asks(&c.w), before, "open: unasked");

    let (mut c, office, studio, child) = set_up();
    let mac = c.mac.clone();
    turned(&mut c.w, &mac, false);
    let refused = c.w.refused(World::agent(&c.cloud), moved_into(&child, &office));
    assert!(off(&refused), "{refused:?}");
    assert_eq!(row(&c.w, &child).project, None);
    c.w.ok(World::agent(&c.cloud), moved_into(&child, &studio));

    let (mut c, office, studio, child) = set_up();
    asks_first(&mut c.w, AsksFirst::Everything);
    let ask = raised(&c.w.ok(World::agent(&c.cloud), moved_into(&child, &office)));
    assert!(ask.title.contains("MacBook Pro"), "{ask:?}");
    assert_eq!(row(&c.w, &child).project, None, "nothing before his yes");
    c.w.ok(c.w.member(), answer(&ask, AnswerValue::Yes));
    assert_eq!(row(&c.w, &child).project, Some(office));
    let another: ThreadId = made(&c.w.ok(World::agent(&c.cloud), create("Stays in the cloud", None)));
    let before = asks(&c.w);
    c.w.ok(World::agent(&c.cloud), moved_into(&another, &studio));
    assert_eq!((row(&c.w, &another).project, asks(&c.w)), (Some(studio), before));
}

/// A thread that only reads moves no other into a project whose work runs on
/// another machine, on or off; where the moved one goes on as it was, it
/// does.
#[test]
fn a_thread_that_only_reads_moves_none_into_a_project_on_the_machine() {
    let moved_into = |thread: &ThreadId, project: &ProjectId| Command::ThreadMove(ThreadMove { thread: thread.clone(), project: Some(project.clone()) });
    let mut c = cloud(None);
    let (office, studio) = (c.w.project("Office"), c.w.project("Studio"));
    let mac = c.mac.clone();
    c.w.ok(c.w.member(), Command::WorkspaceSetTarget(SetTarget { target: Some(ExecTarget::SandboxAuto) }));
    c.w.ok(c.w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: office.clone(), target: Some(on(&mac)) }));
    let reader = c.w.role("Reader", |r| r.reads_only = true);
    let helper = c.w.role("Helper", |_| ());
    let mut in_role = |title: &str, role: &RoleId| -> ThreadId {
        let mut thread = new_thread(None, title);
        thread.role = Some(role.clone());
        made(&c.w.ok(World::agent(&c.cloud), Command::ThreadCreate(thread)))
    };
    let (reading, other) = (in_role("Reading", &reader), in_role("Working", &helper));
    for enabled in [true, false] {
        turned(&mut c.w, &mac, enabled);
        let refused = c.w.refused(World::agent(&reading), moved_into(&other, &office));
        assert!(refused.to_string().contains("only reads"), "on {enabled}: {refused}");
        assert_eq!(row(&c.w, &other).project, None);
    }
    c.w.ok(World::agent(&reading), moved_into(&other, &studio));
    assert_eq!(row(&c.w, &other).project, Some(studio));
}

/// A thread nothing names a machine for, moved into a project a machine
/// serves that did not serve it before, is put on that one as much as one
/// moved onto a machine by name: asked first where approvals ask everything.
/// Into one the same machines serve, it goes on where it was. (One paused or
/// off as it is moved is asked about too:
/// [`everything_a_machine_paused_or_off_is_asked_about_as_one_running`].)
#[test]
fn everything_a_move_that_brings_another_machine_is_asked_first() {
    let mut c = cloud(None);
    let (office, open) = (c.w.project("Office"), c.w.project("Open"));
    let studio = pair(&mut c.w, "Studio", 2);
    let kept = Reach { projects: ProjectReach::Only { projects: vec![office.clone()] }, ..Reach::nowhere() };
    c.w.ok(c.w.member(), Command::ReachSet(ReachSet { inherit: false, target: ReachTarget::Place { place: place_of(&c.w, &studio) }, reach: Some(kept), force: true }));
    let mut anywhere = |title: &str| -> ThreadId { made(&c.w.ok(c.w.member(), Command::ThreadCreate(new_thread(None, title)))) };
    let (one, two) = (anywhere("One"), anywhere("Two"));
    asks_first(&mut c.w, AsksFirst::Everything);
    let moved_into = |thread: &ThreadId, project: &ProjectId| Command::ThreadMove(ThreadMove { thread: thread.clone(), project: Some(project.clone()) });
    let before = asks(&c.w);
    c.w.ok(World::agent(&c.cloud), moved_into(&one, &open));
    assert_eq!((row(&c.w, &one).project, asks(&c.w)), (Some(open), before), "the same machines: unasked");
    let ask = raised(&c.w.ok(World::agent(&c.cloud), moved_into(&two, &office)));
    assert!(!ask.title.contains("Studio"), "one it is not told of: {ask:?}");
    assert_eq!(row(&c.w, &two).project, None, "nothing before his yes");
    c.w.ok(c.w.member(), answer(&ask, AnswerValue::Yes));
    assert_eq!(row(&c.w, &two).project, Some(office));
}

/// Both ways the member has a machine take no work for now.
fn resting(node: &NodeId) -> [(&'static str, Command); 2] {
    [("paused", Command::NodePause(OnNode { node: node.clone() })), ("off", Command::NodeTurnOff(OnNode { node: node.clone() }))]
}

/// The machine at `place` reaches what `projects` says, and no thread
/// outside projects unless `home`.
fn reaches(w: &mut World, place: &PlaceId, projects: ProjectReach, home: bool) {
    let threads = if home { ThreadReach::AllOutside } else { ThreadReach::None };
    w.ok(w.member(), Command::ReachSet(ReachSet { inherit: false, target: ReachTarget::Place { place: place.clone() }, reach: Some(Reach { projects, threads, ..Reach::nowhere() }), force: true }));
}

fn moved_into(thread: &ThreadId, project: &ProjectId) -> Command {
    Command::ThreadMove(ThreadMove { thread: thread.clone(), project: Some(project.clone()) })
}

/// A machine that takes no work for now takes the thread once the member
/// resumes it, with no wall weighed again: where it is the only one the hub
/// could send a thread to, one that only reads starts and moves none there,
/// as while it runs. Any other does, and the thread waits for it; not where
/// its remote commands are off too.
#[test]
fn a_machine_paused_or_off_is_walled_as_one_running() {
    for n in 0..2 {
        let mut c = cloud(None);
        let office = c.w.project("Office");
        let (mac, place) = (c.mac.clone(), c.place.clone());
        let (what, rest) = resting(&mac)[n].clone();
        let reader = c.w.role("Reader", |r| r.reads_only = true);
        let helper = c.w.role("Helper", |_| ());
        let mut in_role = |title: &str, role: &RoleId, target: Option<ExecTarget>| -> ThreadId {
            let mut thread = new_thread(None, title);
            thread.role = Some(role.clone());
            thread.target = target;
            made(&c.w.ok(World::agent(&c.cloud), Command::ThreadCreate(thread)))
        };
        let reading = in_role("Reading", &reader, Some(ExecTarget::SandboxAuto));
        let (one, two) = (in_role("One", &helper, None), in_role("Two", &helper, None));
        c.w.ok(c.w.member(), rest);

        let before = threads(&c.w);
        let refused = c.w.refused(World::agent(&reading), create("Left to the hub", None));
        assert!(refused.to_string().contains("only reads"), "{what}: {refused}");
        assert_eq!(threads(&c.w), before, "{what}: none made");
        c.w.ok(World::agent(&c.cloud), create("Waits for it", None));

        // Moved where that machine comes to reach it.
        reaches(&mut c.w, &place, ProjectReach::Only { projects: vec![office.clone()] }, false);
        let refused = c.w.refused(World::agent(&reading), moved_into(&one, &office));
        assert!(refused.to_string().contains("only reads"), "{what}: {refused}");
        assert_eq!(row(&c.w, &one).project, None, "{what}");
        c.w.ok(World::agent(&c.cloud), moved_into(&one, &office));
        assert_eq!(row(&c.w, &one).project, Some(office.clone()), "{what}");

        // Its remote commands off, it takes none, resumed or not.
        turned(&mut c.w, &mac, false);
        let refused = c.w.refused(World::agent(&c.cloud), moved_into(&two, &office));
        assert!(off(&refused) && !refused.to_string().contains("MacBook"), "{what}: {refused}");
        assert_eq!(row(&c.w, &two).project, None, "{what}");
        // One other that will take it is enough, paused as it is.
        let studio = pair(&mut c.w, "Studio", 2);
        c.w.ok(c.w.member(), Command::NodePause(OnNode { node: studio }));
        c.w.ok(World::agent(&c.cloud), moved_into(&two, &office));
        assert_eq!(row(&c.w, &two).project, Some(office), "{what}");
    }
}

/// The same machine, where approvals ask everything: a thread started or
/// moved where the hub could send it only there is asked of the member
/// first, and done on his yes.
#[test]
fn everything_a_machine_paused_or_off_is_asked_about_as_one_running() {
    for n in 0..2 {
        let mut c = cloud(None);
        let office = c.w.project("Office");
        let (mac, place) = (c.mac.clone(), c.place.clone());
        let (what, rest) = resting(&mac)[n].clone();
        let one: ThreadId = made(&c.w.ok(c.w.member(), create("One", None)));
        c.w.ok(c.w.member(), rest);
        asks_first(&mut c.w, AsksFirst::Everything);

        let before = threads(&c.w);
        let ask = raised(&c.w.ok(World::agent(&c.cloud), create("Left to the hub", None)));
        assert_eq!(threads(&c.w), before, "{what}: nothing before his yes");
        c.w.ok(c.w.member(), answer(&ask, AnswerValue::Yes));
        assert_eq!(threads(&c.w), before + 1, "{what}");

        reaches(&mut c.w, &place, ProjectReach::Only { projects: vec![office.clone()] }, false);
        let ask = raised(&c.w.ok(World::agent(&c.cloud), moved_into(&one, &office)));
        assert_eq!(row(&c.w, &one).project, None, "{what}: nothing before his yes");
        c.w.ok(c.w.member(), answer(&ask, AnswerValue::Yes));
        assert_eq!(row(&c.w, &one).project, Some(office), "{what}");
    }
}

/// The hub starts no worker where only a machine paused or off could take
/// it, for a filer whose approvals ask everything: a start asks nothing of
/// the member. For any other it is started, and waits.
#[test]
fn everything_a_task_starts_no_worker_bound_for_a_machine_paused_or_off() {
    for n in 0..2 {
        let mut c = cloud(Some("Launch"));
        let (launch, outcome, builder) = task_world(&mut c);
        let (what, rest) = resting(&c.mac)[n].clone();
        c.w.ok(c.w.member(), rest);
        let (item, _) = c.w.file(World::agent(&c.child), for_the_hub(item_under(&outcome, "Waits"), &builder, true));
        assert!(c.w.item(&item).claim.is_some(), "{what}: started, to wait for it");

        asks_first(&mut c.w, AsksFirst::Everything);
        let before = shown(&c.w);
        let (item, _) = c.w.file(World::agent(&c.child), for_the_hub(item_under(&outcome, "Unasked"), &builder, true));
        assert!(c.w.item(&item).claim.is_none() && shown(&c.w) == before, "{what}: never unasked");
        let (item, _) = c.w.file(World::agent(&c.child), for_the_hub(item_under(&outcome, "Later"), &builder, false));
        let (went, why) = batched(&c.w.ok(World::agent(&c.cloud), dispatch(&launch, &item)));
        assert!(!went && why.contains("`thread_create`"), "{what}: {why}");
        assert_eq!(shown(&c.w), before, "{what}: none started");
    }
}

/// A thread pinned to a machine that does not reach the project it is moved
/// into is unpinned by the move, and runs where that project puts it: one
/// that only reads moves none there so either.
#[test]
fn a_move_that_unpins_a_thread_is_held_to_where_it_runs_then() {
    let mut c = cloud(None);
    let office = c.w.project("Office");
    let place = c.place.clone();
    let studio = pair(&mut c.w, "Studio", 2);
    let theirs = place_of(&c.w, &studio);
    reaches(&mut c.w, &place, ProjectReach::None, true);
    reaches(&mut c.w, &theirs, ProjectReach::Only { projects: vec![office.clone()] }, false);
    let reader = c.w.role("Reader", |r| r.reads_only = true);
    let helper = c.w.role("Helper", |_| ());
    let mut in_role = |title: &str, role: &RoleId, target: Option<ExecTarget>| -> ThreadId {
        let mut thread = new_thread(None, title);
        thread.role = Some(role.clone());
        thread.target = target;
        made(&c.w.ok(World::agent(&c.cloud), Command::ThreadCreate(thread)))
    };
    let (reading, other) = (in_role("Reading", &reader, Some(ExecTarget::SandboxAuto)), in_role("Working", &helper, None));
    c.w.ok(c.w.member(), pin(&other, &place));
    let before = row(&c.w, &other);
    let refused = c.w.refused(World::agent(&reading), moved_into(&other, &office));
    assert!(refused.to_string().contains("only reads"), "{refused}");
    assert_eq!(row(&c.w, &other), before, "nothing changed");
    c.w.ok(World::agent(&c.cloud), moved_into(&other, &office));
    let after = row(&c.w, &other);
    assert_eq!((after.project, after.pinned_place), (Some(office), None));
}

/// A machine that turns out to be a provider's sandbox is no machine a
/// target names: a start inheriting one is refused without naming it, though
/// its provider reaches the work.
#[test]
fn a_start_refused_names_no_providers_sandbox() {
    let mut c = cloud(Some("Launch"));
    let (launch, outcome, builder) = task_world(&mut c);
    let mac = c.mac.clone();
    c.w.ok(c.w.member(), Command::WorkspaceSetTarget(SetTarget { target: Some(on(&mac)) }));
    let provider = c.w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers[0].id.clone();
    c.w.hub(Command::HubNodeReported(NodeReported { node: mac.clone(), os: "Ubuntu 24.04".into(), sandbox: Some(provider), capacity: None, threads_dir: None })).unwrap();
    assert!(c.w.store.find::<Node>(mac.as_str()).unwrap().unwrap().sandbox.is_some(), "the premise");
    let (item, _) = c.w.file(c.w.member(), for_the_hub(item_under(&outcome, "Inherits"), &builder, false));
    for by in [World::agent(&c.cloud), c.w.member()] {
        let (went, why) = batched(&c.w.ok(by.clone(), dispatch(&launch, &item)));
        assert!(!went && why.contains("no machine this work reaches is set there"), "{by:?}: {why}");
        assert!(!why.contains("MacBook") && !why.contains(mac.as_str()), "{by:?}: {why}");
    }
}

/// A task whose worker would run on a machine its project's work does not
/// reach any more (inherited, its own target's, or its place's) starts none, and
/// nothing said of that names the machine: not to whoever dispatched it, nor
/// to the project's Hive, nor on the task. One the work reaches is named.
#[test]
fn a_start_refused_names_no_machine_its_work_does_not_reach() {
    // What the hub said of it to the project's threads, and in its events.
    let said = |c: &Cloud, project: &ProjectId, applied: &Applied| -> String {
        let told: String = c.w.store.all::<Thread>().unwrap().iter().filter(|t| t.project.as_ref() == Some(project)).flat_map(|t| t.queued.iter().map(|m| m.text.clone())).collect();
        let events: String = applied.events.iter().filter(|e| matches!(e.kind, EventKind::ItemAutoDispatchOff)).map(|e| e.detail.to_string()).collect();
        assert!(!events.is_empty(), "turned off, and why");
        format!("{told} {events}")
    };
    for n in 0..4 {
        for revoked in [false, true] {
            let mut c = cloud(Some("Launch"));
            let (launch, outcome, builder) = task_world(&mut c);
            let mac = c.mac.clone();
            // Named while it was reached: what each task still says.
            let (what, file) = started_ways(&c, &outcome).remove(n);
            let mut items = Vec::new();
            for title in ["Dispatched", "By the hub"] {
                let mut file = file.clone();
                file.title = title.into();
                items.push(c.w.file(c.w.member(), for_the_hub(file, &builder, false)).0);
            }
            c.w.ok(c.w.member(), Command::WorkspaceSetTarget(SetTarget { target: Some(on(&mac)) }));
            let office = c.w.project("Office");
            let kept = Reach { projects: ProjectReach::Only { projects: vec![office] }, ..Reach::nowhere() };
            let narrowed = Command::ReachSet(ReachSet { inherit: false, target: ReachTarget::Place { place: c.place.clone() }, reach: Some(kept), force: true });
            // A place a task waits on is never taken out of its reach, forced
            // or not: no start of it meets one.
            if what == "item.file, needs" {
                let refused = c.w.refused(c.w.member(), narrowed);
                assert!(matches!(refused, Rejected::Conflict { .. }), "{refused:?}");
                continue;
            }
            c.w.ok(c.w.member(), narrowed);
            if revoked {
                c.w.ok(c.w.member(), Command::NodeRevoke(OnNode { node: mac.clone() }));
            }
            let before = shown(&c.w);
            let (went, why) = batched(&c.w.ok(World::agent(&c.cloud), dispatch(&launch, &items[0])));
            assert!(!went && !why.is_empty(), "{what}, revoked {revoked}");
            assert!(!why.contains("MacBook") && !why.contains(mac.as_str()), "{what}, revoked {revoked}: {why}");
            // Handed on by the member, for the hub to start.
            let applied = c.w.ok(c.w.member(), Command::ItemHold(serde_json::from_value(serde_json::json!({ "item": items[1], "holder": { "kind": "agent", "role": builder }, "auto_dispatch": true })).unwrap()));
            let told = said(&c, &launch, &applied);
            assert!(!told.contains("MacBook") && !told.contains(mac.as_str()), "{what}, revoked {revoked}: {told}");
            assert!(c.w.item(&items[1]).claim.is_none() && shown(&c.w) == before, "{what}: none started");
        }
    }
}

/// The owner's Assistant answers neither a thread's move to another machine
/// nor its use of files on one: each is the member's own. And `always` to
/// one use of files is a yes to that one, and makes no standing approval.
#[test]
fn the_owners_assistant_approves_no_work_or_files_on_a_machine() {
    let mut c = cloud(None);
    let assistant = owners_assistant(&mut c.w);
    asks_first(&mut c.w, AsksFirst::Everything);
    let mac = c.mac.clone();
    let child = c.child.clone();
    let moving = raised(&c.w.ok(World::agent(&c.cloud), set_target(&child, Some(on(&mac)))));
    let owner = match c.w.member() {
        Actor::Member { member } => member,
        other => panic!("{other:?}"),
    };
    let raise = AskRaise {
        deliverables: Vec::new(),
        retention_sources: Default::default(),
        kept_media: Vec::new(),
        project: None,
        id: None,
        item: None,
        thread: Some(c.cloud.clone()),
        to: Some(owner),
        title: "Read /repo/.env on MacBook Pro".into(),
        attachments: Vec::new(),
        blocking: false,
        gate: None,
        gates: Vec::new(),
        parts: vec![NewPart { id: Some(pill_proto::ask::HOST_FILE_PART.into()), spec: PartSpec::Approve { action: "Read /repo/.env on MacBook Pro".into(), does: "It reads all of it.".into(), place: "MacBook Pro".into(), undo: "This once".into() }, required: true, recommended: None, on: None, blocks: Vec::new(), when: None }],
        together: false,
        brief: Default::default(),
        blocks: Vec::new(),
    };
    let reading = raised(&c.w.hub(Command::AskRaise(raise)).unwrap());
    for ask in [&moving, &reading] {
        for value in [AnswerValue::Yes, AnswerValue::No] {
            let refused = c.w.refused(World::agent(&assistant), answer(ask, value.clone()));
            assert!(matches!(refused, Rejected::NotAllowed { .. }) && refused.to_string().contains("the owner answers this himself"), "{value:?}: {refused:?}");
            assert_eq!(c.w.ask(&ask.id).state, AskState::Open);
        }
    }
    let rules = c.w.store.all::<Rule>().unwrap().len();
    c.w.ok(c.w.member(), answer(&reading, AnswerValue::Always { limits: Limits::default() }));
    let given = c.w.ask(&reading.id).parts[0].answer.clone().expect("answered");
    assert_eq!(given.value, AnswerValue::Yes);
    assert_eq!(c.w.store.all::<Rule>().unwrap().len(), rules, "no standing approval");
}

/// The owner's Assistant, begun by his first message on his line.
fn owners_assistant(w: &mut World) -> ThreadId {
    const LINE: &str = "dev.pill.sendblue";
    let phone = || ChannelAddress { kind: "phone".into(), address: "+1 555 0100".into() };
    w.hub(Command::HubPluginBuiltIn(PluginInstall {
        id: LINE.into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: format!("sha256:{}", LINE.len()),
        source: PluginSource::BuiltIn,
        package: format!("/hub/plugins/{LINE}"),
        permissions: PluginPermissions { network: vec!["api.imessage.example".into()], public_webhook: true, files: Vec::new() },
        offers: PluginOffers { audience: Audience::Contacts, addresses: vec!["phone".into(), "email".into()], voices: false, ..PluginOffers::default() },
    }))
    .unwrap();
    w.ok(
        w.member(),
        Command::ChannelAdd(ChannelAdd {
            name: "iMessage".into(),
            plugin: Some(LINE.into()),
            assistant: true,
            member_address: Some(phone()),
            secrets: vec![SecretName { name: "api_key_id".into(), secret_ref: "sendblue/key-id".into(), value: None }, SecretName { name: "api_secret".into(), secret_ref: "sendblue/secret".into(), value: None }],
            ..ChannelAdd::default()
        }),
    );
    w.hub(Command::HubChannelReceived(ChannelReceived::text("iMessage", phone(), "hi", 1))).unwrap();
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("his assistant")
}

/// A machine turned off on a record from before an off was always written
/// stays off when that record is opened; one never turned either way opens
/// as on, its row left as it was written. One whose history was let go of
/// since it was made may have been turned off, and stays off.
#[test]
fn an_off_from_before_it_was_always_written_is_kept() {
    let dir = std::env::temp_dir().join(format!("pill-record-said-off-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let (mac, studio, laptop, tower) = {
        let mut w = World::with(SqliteStore::open(&path).unwrap());
        let nodes = (pair(&mut w, "MacBook Pro", 1), pair(&mut w, "Studio", 2), pair(&mut w, "Laptop", 3), pair(&mut w, "Tower", 4));
        turned(&mut w, &nodes.0, false);
        turned(&mut w, &nodes.2, false);
        turned(&mut w, &nodes.2, true);
        nodes
    };
    // As a build from before wrote them: nothing said.
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute("UPDATE r_node SET body = json_remove(body, '$.remote_commands')", []).unwrap();
    // The tower's history let go of.
    conn.execute("DELETE FROM events WHERE row_kind = 'node' AND row_id = ?1", [tower.as_str()]).unwrap();
    drop(conn);
    let written = |id: &NodeId| -> String { rusqlite::Connection::open(&path).unwrap().query_row("SELECT body FROM r_node WHERE id = ?1", [id.as_str()], |row| row.get(0)).unwrap() };
    let before = written(&studio);
    for _ in 0..2 {
        let store = SqliteStore::open(&path).unwrap();
        let says = |id: &NodeId| store.find::<Node>(id.as_str()).unwrap().unwrap().remote_commands;
        assert_eq!((says(&mac), says(&studio), says(&laptop), says(&tower)), (false, true, true, false));
        assert_eq!(written(&studio), before, "one never turned off is left as it was written");
    }
    // What it is read from is never let go of again.
    for kept in [EventKind::NodePaired, EventKind::NodeJoined, EventKind::NodeRemoteCommandsSet] {
        assert!(pill_record::HISTORY_KEPT.contains(&kept), "{kept:?}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
