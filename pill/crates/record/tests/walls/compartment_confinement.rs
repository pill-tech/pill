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
                capabilities: Some(SandboxCapabilities { endpoint: true, resume: true, isolated: true, closed_inbound: None, endpoint_revoke: false, ..Default::default() }),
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
    Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: thread.clone(), command: "ls".into(), place: None, sandbox: None, notify_on_end: None, node: Some(node.clone()), folder: None, if_allowed: false })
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
        w.hub(Command::HubTurnStarted(TurnStart { thread: thread.clone(), turn, node: Some(node.clone()), harness: None, model: None, after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false, node_begun: false })).unwrap();
    }
    turned(&mut w, &mac, false);
    w.ok(World::agent(&here), create("Beside it", Some(on(&mac))));
    w.ok(World::agent(&here), create("Anywhere", None));
    let refused = w.refused(World::agent(&there), create("From the studio", Some(on(&mac))));
    assert!(off(&refused), "{refused:?}");
}

/// What holds work brought onto a machine from elsewhere: its remote commands
/// off, or approvals that ask everything.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wall {
    Off,
    Everything,
}

impl Wall {
    const BOTH: [Wall; 2] = [Wall::Off, Wall::Everything];

    fn stands(self, w: &mut World, node: &NodeId) {
        match self {
            Wall::Off => turned(w, node, false),
            Wall::Everything => asks_first(w, AsksFirst::Everything),
        }
    }
}

/// Two machines, and a thread that runs on the first with a helper under it
/// that runs there too.
struct Beside {
    w: World,
    mac: NodeId,
    studio: NodeId,
    here: ThreadId,
    helper: ThreadId,
}

impl Beside {
    fn new() -> Beside {
        let mut w = World::new();
        let (mac, studio) = (pair(&mut w, "MacBook Pro", 1), pair(&mut w, "Studio", 2));
        has_vm(&mut w, &mac);
        let here = w.thread(None, "On the Mac");
        ran_on(&mut w, &here, &mac, false, true);
        let mut under = new_thread(None, "Under it");
        under.parent = Some(ThreadParent { thread: here.clone(), parent_as: ParentAs::Helper });
        let helper = made(&w.ok(World::agent(&here), Command::ThreadCreate(under)));
        ran_on(&mut w, &helper, &mac, false, true);
        Beside { w, mac, studio, here, helper }
    }

    /// A thread under the first that runs a turn on the second machine, and a
    /// helper of its own, [`Beside::helper`] from here, that last ran on the
    /// first.
    fn under_one_on_the_studio(&mut self) -> (ThreadId, ThreadId) {
        let (here, mac, studio) = (self.here.clone(), self.mac.clone(), self.studio.clone());
        let mut under = |by: &ThreadId, title: &str, parent_as: ParentAs| -> ThreadId {
            let mut thread = new_thread(None, title);
            thread.parent = Some(ThreadParent { thread: by.clone(), parent_as });
            made(&self.w.ok(World::agent(by), Command::ThreadCreate(thread)))
        };
        let over = under(&here, "On the Studio", ParentAs::Handoff);
        let helper = under(&over, "Under that one", ParentAs::Helper);
        ran_on(&mut self.w, &over, &studio, false, false);
        ran_on(&mut self.w, &helper, &mac, false, true);
        self.helper = helper.clone();
        (over, helper)
    }

    /// Each way `thread` is set to run on the first machine.
    fn onto_the_mac(&self, thread: &ThreadId) -> [(&'static str, Command); 3] {
        let place = place_of(&self.w, &self.mac);
        [("set to it", set_target(thread, Some(on(&self.mac)))), ("its target cleared", set_target(thread, None)), ("pinned to its place", pin(thread, &place))]
    }
}

/// A thread set to run elsewhere next is on its machine until a turn of it is
/// placed there: itself, or one under it, is set back unasked, that
/// machine's remote commands off or not. Once a turn ran on the other machine,
/// it comes from there.
#[test]
fn a_move_not_made_yet_is_taken_back_without_a_wall() {
    for wall in Wall::BOTH {
        for (own, cloud) in [(true, false), (true, true), (false, false), (false, true)] {
            for n in 0..3 {
                let mut b = Beside::new();
                let moved = if own { b.here.clone() } else { b.helper.clone() };
                if cloud {
                    in_the_cloud(&mut b.w, &moved);
                } else {
                    let studio = b.studio.clone();
                    b.w.ok(b.w.member(), set_target(&moved, Some(on(&studio))));
                }
                wall.stands(&mut b.w, &b.mac);
                let before = asks(&b.w);
                let (way, command) = b.onto_the_mac(&moved)[n].clone();
                let what = format!("{wall:?}, itself: {own}, set to the cloud: {cloud}, {way}");
                let done = b.w.ok(World::agent(&b.here), command);
                assert!(matches!(done.output, Output::Done), "{what}: {:?}", done.output);
                assert_eq!(asks(&b.w), before, "{what}: nothing asked");
                let after = row(&b.w, &moved);
                assert_eq!((after.node.as_ref(), after.target), (Some(&b.mac), (n != 1).then(|| on(&b.mac))), "{what}");
            }
        }
        for n in 0..3 {
            let mut b = Beside::new();
            let (helper, studio) = (b.helper.clone(), b.studio.clone());
            ran_on(&mut b.w, &helper, &studio, false, true);
            let (way, command) = b.onto_the_mac(&helper)[n].clone();
            // Its target cleared, it goes on where it lives: on the other one.
            if n != 1 {
                walled(&mut b, wall, command, &format!("{wall:?}, from the Studio, {way}"));
            }
        }
    }
}

/// A turn the hub was let in to send to the machine its thread is set to, not
/// placed yet, is that machine's, though the row still names the one it last ran
/// on: set back before the hub says where the turn is, the thread comes from
/// elsewhere. Once the hub said the turn is on the machine, only its next one was
/// moved, and it is set back unasked.
#[test]
fn a_turn_let_in_for_another_machine_is_not_on_the_one_its_row_names() {
    for wall in Wall::BOTH {
        for placed in [false, true] {
            for n in 0..3 {
                let mut b = Beside::new();
                let (helper, mac, studio) = (b.helper.clone(), b.mac.clone(), b.studio.clone());
                if placed {
                    ran_on(&mut b.w, &helper, &mac, false, false);
                }
                b.w.ok(b.w.member(), set_target(&helper, Some(on(&studio))));
                if !placed {
                    wanted(&mut b.w, &helper);
                }
                let stood = row(&b.w, &helper);
                assert_eq!((stood.state, stood.turn_unsaid, stood.node.as_ref()), (ThreadState::Running, !placed, Some(&mac)), "the premise");
                let (way, command) = b.onto_the_mac(&helper)[n].clone();
                if placed {
                    unwalled(&mut b, wall, command, &format!("{wall:?}, {way}"));
                } else {
                    walled(&mut b, wall, command, &format!("{wall:?}, {way}"));
                }
            }
        }
    }
}

/// A helper's turn that its parent's harness runs is where that parent is, and
/// the hub may say nothing of it as long as it runs: set to run elsewhere next
/// and back, both on the machine, it never left it. Where a message waits that
/// the hub may be sending it, or its parent waits on it by name (its row says no
/// more which turn it was asked for in), it may be the hub's turn, bound for
/// where it was set to run.
#[test]
fn a_helper_its_parents_harness_runs_is_where_that_parent_is() {
    for wall in Wall::BOTH {
        for unsure in [None, Some("a message waits"), Some("waited on by name")] {
            for n in 0..3 {
                let mut b = Beside::new();
                let (here, helper, mac, studio) = (b.here.clone(), b.helper.clone(), b.mac.clone(), b.studio.clone());
                ran_on(&mut b.w, &here, &mac, false, false);
                b.w.ok(b.w.member(), set_target(&helper, Some(on(&studio))));
                asked_for(&mut b.w, &here, &helper);
                match unsure {
                    Some("a message waits") => {
                        b.w.ok(b.w.member(), Command::ThreadSend(ThreadText { thread: helper.clone(), text: "Then the notes".into(), mentions: Vec::new(), execution_target: None, draft: None }));
                    }
                    Some(_) => {
                        b.w.ok(World::agent(&here), Command::ThreadWaitHelpers(ThreadWaitHelpers { thread: None, mode: None, indefinite: None, helpers: vec![helper.clone()], clear: false, wake_on_blocked: false, timeout_ms: None }));
                    }
                    None => {}
                }
                let stood = row(&b.w, &helper);
                assert_eq!((stood.state, stood.turn_unsaid, stood.node.as_ref()), (ThreadState::Running, true, Some(&mac)), "{unsure:?}: the premise");
                assert_eq!((stood.queued.len(), stood.helper_of_turn.is_some()), (usize::from(unsure == Some("a message waits")), unsure != Some("waited on by name")), "{unsure:?}: the premise");
                let (way, command) = b.onto_the_mac(&helper)[n].clone();
                let what = format!("{wall:?}, {unsure:?}, {way}");
                if unsure.is_some() {
                    walled(&mut b, wall, command, &what);
                } else {
                    unwalled(&mut b, wall, command, &what);
                }
            }
        }
    }
}

/// Such a run beside a parent on another machine is on that one, though the
/// helper's row names this one from a turn before and it is set to run here: a
/// thread here brings it from elsewhere. So it is once that parent's next turn is
/// on this machine, while the run asked for in the one before goes on.
#[test]
fn a_helper_its_parents_harness_runs_elsewhere_is_not_on_the_machine_its_row_names() {
    for wall in Wall::BOTH {
        for moved_on in [false, true] {
            // Set to it already, it is not set to it again.
            for n in 1..3 {
                let mut b = Beside::new();
                let mac = b.mac.clone();
                let (over, helper) = b.under_one_on_the_studio();
                asked_for(&mut b.w, &over, &helper);
                if moved_on {
                    b.w.hub(Command::HubTurnEnded(OnThread { thread: over.clone() })).unwrap();
                    ran_on(&mut b.w, &over, &mac, false, false);
                }
                let stood = row(&b.w, &helper);
                assert_eq!((stood.state, stood.turn_unsaid, stood.node.as_ref(), stood.target), (ThreadState::Running, true, Some(&mac), Some(on(&mac))), "moved on {moved_on}: the premise");
                assert!(stood.helper_of_turn.is_some(), "moved on {moved_on}: the premise");
                let (way, command) = b.onto_the_mac(&helper)[n].clone();
                walled(&mut b, wall, command, &format!("{wall:?}, its parent moved on {moved_on}, {way}"));
            }
        }
    }
}

/// Waited on by name, a helper names no turn of its parent's. With a message
/// waiting too, a turn let in for none is its parent's as much as the hub's, and
/// is beside that parent, on another machine. One let in for that message is the
/// hub's, wherever that parent is.
#[test]
fn a_helper_waited_on_by_name_with_a_message_waiting_may_be_beside_its_parent() {
    for wall in Wall::BOTH {
        for hubs in [false, true] {
            // Set to it already, it is not set to it again.
            for n in 1..3 {
                let mut b = Beside::new();
                let mac = b.mac.clone();
                let (over, helper) = b.under_one_on_the_studio();
                let text = Command::ThreadSend(ThreadText { thread: helper.clone(), text: "Then the notes".into(), mentions: Vec::new(), execution_target: None, draft: None });
                if hubs {
                    b.w.ok(b.w.member(), text);
                    wanted(&mut b.w, &helper);
                } else {
                    asked_for(&mut b.w, &over, &helper);
                    b.w.ok(b.w.member(), text);
                    b.w.ok(World::agent(&over), Command::ThreadWaitHelpers(ThreadWaitHelpers { thread: None, mode: None, indefinite: None, helpers: vec![helper.clone()], clear: false, wake_on_blocked: false, timeout_ms: None }));
                }
                let stood = row(&b.w, &helper);
                assert_eq!((stood.state, stood.turn_unsaid, stood.node.as_ref(), stood.target), (ThreadState::Running, true, Some(&mac), Some(on(&mac))), "the hub's {hubs}: the premise");
                assert_eq!((stood.queued.len(), stood.helper_of_turn, stood.turn_by.is_some()), (1, None, hubs), "the hub's {hubs}: the premise");
                let (way, command) = b.onto_the_mac(&helper)[n].clone();
                let what = format!("{wall:?}, the hub's {hubs}, {way}");
                if hubs {
                    unwalled(&mut b, wall, command, &what);
                } else {
                    walled(&mut b, wall, command, &what);
                }
            }
        }
    }
}

/// A helper still at a task from its parent's turn before is held, though both
/// were on the machine throughout: the record does not say where that turn was.
#[test]
fn a_helper_at_a_task_from_its_parents_turn_before_is_held_on_the_same_machine() {
    for wall in Wall::BOTH {
        for moved_on in [false, true] {
            for n in 1..3 {
                let mut b = Beside::new();
                let (here, helper, mac) = (b.here.clone(), b.helper.clone(), b.mac.clone());
                ran_on(&mut b.w, &here, &mac, false, false);
                asked_for(&mut b.w, &here, &helper);
                if moved_on {
                    b.w.hub(Command::HubTurnEnded(OnThread { thread: here.clone() })).unwrap();
                    ran_on(&mut b.w, &here, &mac, false, false);
                }
                let stood = row(&b.w, &helper);
                assert_eq!((stood.state, stood.turn_unsaid, stood.node.as_ref(), stood.helper_of_turn.is_some()), (ThreadState::Running, true, Some(&mac), true), "moved on {moved_on}: the premise");
                let (way, command) = b.onto_the_mac(&helper)[n].clone();
                let what = format!("{wall:?}, its parent moved on {moved_on}, {way}");
                if moved_on {
                    walled(&mut b, wall, command, &what);
                } else {
                    unwalled(&mut b, wall, command, &what);
                }
            }
        }
    }
}

/// `parent`'s harness, in the turn it runs, gives `helper` a task.
fn asked_for(w: &mut World, parent: &ThreadId, helper: &ThreadId) {
    w.hub(Command::HubHelperWanted(HelperWanted { id: Some(helper.clone()), parent: parent.clone(), title: String::new(), role: None, role_name: None, harness: None, model: None, item: None, no_queue: false, wait_mode: None, caller_in_vm: None, caller_node: None })).unwrap();
}

/// `command`, which leaves the helper on the machine, done with nothing asked,
/// however `wall` holds that machine.
fn unwalled(b: &mut Beside, wall: Wall, command: Command, what: &str) {
    wall.stands(&mut b.w, &b.mac);
    let before = asks(&b.w);
    let done = b.w.ok(World::agent(&b.here), command);
    assert!(matches!(done.output, Output::Done), "{what}: {:?}", done.output);
    assert_eq!(asks(&b.w), before, "{what}: nothing asked");
}

/// What the ask says a change does: before, and after.
fn change_of(ask: &Ask) -> (String, String) {
    let PartSpec::Change { before, after, .. } = &ask.parts[0].spec else { panic!("{ask:?}") };
    (before.clone(), after.clone())
}

/// A thread in the cloud is on no machine, so one it lets go of another's to
/// wait for any comes from elsewhere as much as one it puts on a machine: by
/// moving the thread over a helper pinned there, or by clearing the machine a
/// thread is set to run on. One that only reads does neither; approvals that ask
/// everything ask first, and say that it waits.
#[test]
fn a_thread_in_the_cloud_lets_none_go_of_a_machine_to_wait_unweighed() {
    for moves in [true, false] {
        let mut u = Under::new(Brings::Unpinned);
        let nowhere = u.c.w.project("Nowhere");
        let place = u.c.place.clone();
        reaches(&mut u.c.w, &place, ProjectReach::None, false);
        let (cloud, reading) = (u.c.cloud.clone(), u.reading.clone());
        let (mut reads, mut bound, mut command, mut title) = (reading.clone(), u.helper.clone(), moved_into(&u.parent, &nowhere), "Move The parent, which leaves Its own helper waiting for a machine");
        if !moves {
            // Set to run on the Studio, which reaches nothing of it since.
            let studio = u.c.w.store.all::<Node>().unwrap().into_iter().find(|n| n.name == "Studio").expect("the Studio").id;
            let theirs = place_of(&u.c.w, &studio);
            reaches(&mut u.c.w, &theirs, ProjectReach::None, true);
            // Under one that only reads, itself under the one in the cloud.
            let reader = row(&u.c.w, &reading).role;
            let mut under = |by: &ThreadId, title: &str| -> ThreadId {
                let mut thread = new_thread(None, title);
                (thread.role, thread.target) = (reader.clone(), Some(ExecTarget::SandboxAuto));
                thread.parent = Some(ThreadParent { thread: by.clone(), parent_as: ParentAs::Handoff });
                made(&u.c.w.ok(World::agent(by), Command::ThreadCreate(thread)))
            };
            reads = under(&cloud, "Reading too");
            bound = under(&reads, "Notes");
            u.c.w.ok(u.c.w.member(), set_target(&bound, Some(on(&studio))));
            reaches(&mut u.c.w, &theirs, ProjectReach::None, false);
            command = set_target(&bound, None);
            title = "Move Notes to wait for a machine";
        }
        let stood = row(&u.c.w, &bound);
        assert_eq!((stood.node.as_ref(), stood.pinned_place.is_some(), stood.target.is_some()), (None, moves, !moves), "moves {moves}: the premise");
        let refused = u.c.w.refused(World::agent(&reads), command.clone());
        assert!(refused.to_string().contains("only reads"), "moves {moves}: {refused}");
        assert_eq!(row(&u.c.w, &bound), stood, "moves {moves}: nothing changed");

        asks_first(&mut u.c.w, AsksFirst::Everything);
        let ask = raised(&u.c.w.ok(World::agent(&cloud), command));
        assert_eq!((ask.title.as_str(), change_of(&ask).1.as_str()), (title, "Waiting for a machine that can take it"), "moves {moves}");
        assert!(!serde_json::to_string(&ask).unwrap().contains("one of your machines"), "moves {moves}: {ask:?}");
        assert_eq!(row(&u.c.w, &bound), stood, "moves {moves}: nothing before his yes");
        u.c.w.ok(u.c.w.member(), answer(&ask, AnswerValue::Yes));
        let waits = row(&u.c.w, &bound);
        assert_eq!((waits.node, waits.target, waits.pinned_place, waits.placed_by), (None, None, None, Some(World::agent(&cloud))), "moves {moves}: it waits on its mover's word");
    }
}

/// So a helper pinned to one machine reaches another in two moves, by way of a
/// project no machine reaches, only past a wall: the first, by a thread in the
/// cloud, meets it, as nothing is left to say at the second, by one on the other
/// machine, that it came from elsewhere.
#[test]
fn a_helper_goes_between_machines_by_way_of_none_only_past_a_wall() {
    let mut u = Under::new(Brings::Unpinned);
    let nowhere = u.c.w.project("Nowhere");
    let shop = row(&u.c.w, &u.helper).project.expect("its project");
    let (mac, place, office) = (u.c.mac.clone(), u.c.place.clone(), u.to.clone());
    reaches(&mut u.c.w, &place, ProjectReach::Only { projects: vec![shop, office.clone()] }, true);
    let here = u.c.w.thread(None, "On the Mac");
    ran_on(&mut u.c.w, &here, &mac, false, true);
    asks_first(&mut u.c.w, AsksFirst::Everything);
    let (before, asked) = (u.both(), asks(&u.c.w));

    // At once, by the one on the Mac.
    raised(&u.c.w.ok(World::agent(&here), moved_into(&u.parent, &office)));
    // Or by way of none.
    let refused = u.c.w.refused(World::agent(&u.reading), moved_into(&u.parent, &nowhere));
    assert!(refused.to_string().contains("only reads"), "{refused}");
    let ask = raised(&u.c.w.ok(World::agent(&u.c.cloud), moved_into(&u.parent, &nowhere)));
    assert_eq!((u.both(), asks(&u.c.w)), (before, asked + 2), "it is on the Studio yet");
    u.c.w.ok(u.c.w.member(), answer(&ask, AnswerValue::Yes));
    let done = u.c.w.ok(World::agent(&here), moved_into(&u.parent, &office));
    assert!(matches!(done.output, Output::Done), "{:?}", done.output);
    let [parent, helper] = u.both();
    assert_eq!((parent.project, helper.pinned_place, helper.placed_by), (Some(office), None, Some(World::agent(&here))), "past his yes to the first");
}

/// Unpinned, a thread nothing else names a machine for goes wherever the hub
/// sends it: where approvals ask everything, the member is asked first, whether
/// a machine may take it then or none does. Done on his yes.
#[test]
fn everything_a_thread_unpinned_from_a_machine_is_asked_first() {
    for reached in [true, false] {
        let mut c = cloud(None);
        let studio = pair(&mut c.w, "Studio", 2);
        let (place, theirs) = (c.place.clone(), place_of(&c.w, &studio));
        let notes: ThreadId = made(&c.w.ok(World::agent(&c.cloud), create("Notes", None)));
        c.w.ok(c.w.member(), pin(&notes, &theirs));
        // Settled while the Studio stopped reaching it (and the Mac), it keeps
        // its pin, and comes back with it.
        c.w.ok(c.w.member(), Command::ThreadArchive(OnThread { thread: notes.clone() }));
        reaches(&mut c.w, &theirs, ProjectReach::None, false);
        if !reached {
            reaches(&mut c.w, &place, ProjectReach::None, false);
        }
        c.w.ok(c.w.member(), Command::ThreadUnarchive(OnThread { thread: notes.clone() }));
        let stood = row(&c.w, &notes);
        assert_eq!((stood.node.as_ref(), stood.place.as_ref(), stood.target.as_ref(), stood.pinned_place.as_ref()), (None, None, None, Some(&theirs)), "reached {reached}: the premise");
        asks_first(&mut c.w, AsksFirst::Everything);
        let unpin = Command::ThreadPinPlace(ThreadPinPlace { thread: notes.clone(), place: None });
        let ask = raised(&c.w.ok(World::agent(&c.cloud), unpin));
        assert_eq!(row(&c.w, &notes), stood, "reached {reached}: nothing before his yes");
        let expected = if reached { ("Move Notes to one of your machines", "On one of your machines, directly") } else { ("Move Notes to wait for a machine", "Waiting for a machine that can take it") };
        assert_eq!((ask.title.as_str(), change_of(&ask).1.as_str()), expected, "reached {reached}");
        c.w.ok(c.w.member(), answer(&ask, AnswerValue::Yes));
        let unpinned = row(&c.w, &notes);
        assert_eq!((unpinned.pinned_place, unpinned.placed_by), (None, Some(World::agent(&c.cloud))), "reached {reached}");
    }
}

/// Where the machine a thread lives on, or its target, says where it runs, its
/// pin says nothing more: unpinned it stays, on the word it was there by, and
/// nothing is asked. Nothing is done to one with no pin. Let in at a place
/// alone, or pinned to one on no machine, a thread is kept there by its pin:
/// without it the hub may run it at another, so the member is asked.
#[test]
fn everything_a_thread_unpinned_where_it_stays_is_not_asked_about() {
    for held in ["lives there", "set to it", "let in at its place", "at a place on no machine", "nothing"] {
        for pinned in [true, false] {
            let what = format!("{held}, pinned {pinned}");
            let mut b = Beside::new();
            let (here, studio) = (b.here.clone(), b.studio.clone());
            let theirs = if held == "at a place on no machine" { no_machines(&mut b.w) } else { place_of(&b.w, &studio) };
            let notes: ThreadId = made(&b.w.ok(World::agent(&here), create("Notes", None)));
            match held {
                "lives there" => {
                    ran_on(&mut b.w, &notes, &studio, false, true);
                    b.w.ok(b.w.member(), set_target(&notes, None));
                }
                "set to it" => {
                    b.w.ok(b.w.member(), set_target(&notes, Some(on(&studio))));
                }
                _ => {}
            }
            b.w.ok(b.w.member(), pin(&notes, &theirs));
            if held == "let in at its place" {
                wanted(&mut b.w, &notes);
            }
            let unpin = Command::ThreadPinPlace(ThreadPinPlace { thread: notes.clone(), place: None });
            if !pinned {
                b.w.ok(b.w.member(), unpin.clone());
            }
            let stood = row(&b.w, &notes);
            assert_eq!((stood.node.is_some(), stood.target.is_some(), stood.pinned_place.is_some()), (held == "lives there", held == "set to it", pinned), "{what}: the premise");
            if held == "let in at its place" {
                assert_eq!(stood.place.as_ref(), Some(&theirs), "{what}: the premise");
            }
            asks_first(&mut b.w, AsksFirst::Everything);
            let before = asks(&b.w);
            let done = b.w.ok(World::agent(&here), unpin);
            if pinned && !matches!(held, "lives there" | "set to it") {
                let ask = raised(&done);
                assert_eq!((ask.title.as_str(), change_of(&ask).1.as_str()), ("Move Notes to one of your machines", "On one of your machines, directly"), "{what}");
                assert_eq!(row(&b.w, &notes), stood, "{what}: nothing before his yes");
                continue;
            }
            assert_eq!(asks(&b.w), before, "{what}: nothing asked");
            let after = row(&b.w, &notes);
            if !pinned {
                assert!(matches!(done.output, Output::Skipped { .. }), "{what}: {:?}", done.output);
                assert_eq!(after, stood, "{what}: nothing done");
                continue;
            }
            assert!(matches!(done.output, Output::Done), "{what}: {:?}", done.output);
            assert_eq!(after.placed_by, stood.placed_by, "{what}: on the word it was there by");
            assert_eq!((after.node, after.target, after.place, after.pinned_place), (stood.node, stood.target, stood.place, None), "{what}");
        }
    }
}

/// A place away on no machine of the record's.
fn no_machines(w: &mut World) -> PlaceId {
    made(&w.ok(
        w.member(),
        Command::PlaceAdd(PlaceAdd { region: None, reach: None, kind: PlaceKind::Node, id: None, keeps_idle: None, updates: None, provider: "elsewhere".into(), name: "Elsewhere".into(), location: Where::Away, at_once: 1, when_full: WhenFull::Queue }),
    ))
}

/// A thread kept on its caller's own machine by its pin alone is asked about as
/// one on another is: without it the hub may run it on any machine. The ask says
/// so, and names no move to the machine it is on. Where that machine alone may
/// take it, it goes nowhere else, and nothing is asked.
#[test]
fn everything_a_thread_unpinned_from_its_callers_own_machine_is_asked_first() {
    for alone in [false, true] {
        let mut b = Beside::new();
        let (here, mac, studio) = (b.here.clone(), b.mac.clone(), b.studio.clone());
        let (ours, theirs) = (place_of(&b.w, &mac), place_of(&b.w, &studio));
        if alone {
            reaches(&mut b.w, &theirs, ProjectReach::None, false);
        }
        let notes: ThreadId = made(&b.w.ok(World::agent(&here), create("Notes", None)));
        b.w.ok(b.w.member(), pin(&notes, &ours));
        wanted(&mut b.w, &notes);
        let stood = row(&b.w, &notes);
        assert_eq!((stood.node.as_ref(), stood.target.as_ref(), stood.place.as_ref(), stood.pinned_place.as_ref()), (None, None, Some(&ours), Some(&ours)), "alone {alone}: the premise");
        asks_first(&mut b.w, AsksFirst::Everything);
        let before = asks(&b.w);
        let done = b.w.ok(World::agent(&here), Command::ThreadPinPlace(ThreadPinPlace { thread: notes.clone(), place: None }));
        if alone {
            assert!(matches!(done.output, Output::Done), "{:?}", done.output);
            assert_eq!(asks(&b.w), before, "nothing asked");
        } else {
            let ask = raised(&done);
            assert_eq!((ask.title.as_str(), change_of(&ask).1.as_str()), ("Move Notes to one of your machines", "On one of your machines, directly"));
            assert_eq!(row(&b.w, &notes), stood, "nothing before his yes");
            b.w.ok(b.w.member(), answer(&ask, AnswerValue::Yes));
        }
        let unpinned = row(&b.w, &notes);
        assert_eq!((unpinned.pinned_place, unpinned.placed_by), (None, Some(World::agent(&here))), "alone {alone}");
    }
}

/// An unpin that moves no thread leaves it on the word it was there by: else a
/// thread on a machine turned off would make one that another put where it is
/// its own, and the hub, which keeps a thread off such a machine unless one that
/// runs there placed it (`pill_hub::targets::exec_withheld`), would send it
/// there. Neither where it has no pin, nor where its machine says where it runs
/// without it.
#[test]
fn an_unpin_that_moves_no_thread_leaves_whose_word_it_is_there_by() {
    for pinned in [false, true] {
        let mut b = Beside::new();
        let (here, mac, studio) = (b.here.clone(), b.mac.clone(), b.studio.clone());
        let ours = place_of(&b.w, &mac);
        let (over, _) = b.under_one_on_the_studio();
        let notes: ThreadId = made(&b.w.ok(World::agent(&over), create("Notes", None)));
        let unpin = Command::ThreadPinPlace(ThreadPinPlace { thread: notes.clone(), place: None });
        if pinned {
            ran_on(&mut b.w, &notes, &mac, false, true);
            b.w.ok(World::agent(&here), pin(&notes, &ours));
        } else {
            b.w.ok(World::agent(&here), pin(&notes, &ours));
            wanted(&mut b.w, &notes);
            b.w.ok(World::agent(&here), unpin.clone());
        }
        turned(&mut b.w, &studio, false);
        asks_first(&mut b.w, AsksFirst::Everything);
        let (stood, before) = (row(&b.w, &notes), asks(&b.w));
        assert_eq!((stood.place.as_ref(), stood.pinned_place.is_some(), stood.placed_by.as_ref()), (Some(&ours), pinned, Some(&World::agent(&here))), "pinned {pinned}: the premise");
        let done = b.w.ok(World::agent(&over), unpin);
        assert_eq!(asks(&b.w), before, "pinned {pinned}: nothing asked");
        let after = row(&b.w, &notes);
        assert_eq!(after.placed_by, stood.placed_by, "pinned {pinned}: on the word it was there by");
        if pinned {
            assert!(matches!(done.output, Output::Done), "{:?}", done.output);
            assert_eq!((after.node, after.pinned_place), (Some(mac), None));
        } else {
            assert!(matches!(done.output, Output::Skipped { .. }), "{:?}", done.output);
            assert_eq!(after, stood, "nothing done");
        }
    }
}

/// A thread kept on its caller's own machine by its pin alone may run on any
/// other once unpinned, though the place it was let in at is still on its row:
/// one that only reads unpins none so, itself or one it started, whether its
/// approvals ask nothing or everything. Where that machine alone may take the
/// thread, it goes nowhere else, and is unpinned.
#[test]
fn a_thread_that_only_reads_unpins_none_another_machine_may_take() {
    for first in [AsksFirst::Nothing, AsksFirst::Everything] {
        for (itself, alone) in [(true, false), (false, false), (true, true), (false, true)] {
            let what = format!("{first:?}, itself {itself}, alone {alone}");
            let mut w = World::new();
            let (mac, studio) = (pair(&mut w, "MacBook Pro", 1), pair(&mut w, "Studio", 2));
            let (ours, theirs) = (place_of(&w, &mac), place_of(&w, &studio));
            // Started there while no other machine may take them.
            reaches(&mut w, &theirs, ProjectReach::None, false);
            let reader = w.role("Reader", |r| r.reads_only = true);
            let mut reads = new_thread(None, "Reading");
            reads.role = Some(reader);
            reads.place = Some(ours.clone());
            let starter = w.thread(None, "Starter");
            let reading: ThreadId = made(&w.ok(World::agent(&starter), Command::ThreadCreate(reads)));
            let notes = if itself {
                reading.clone()
            } else {
                let mut notes = new_thread(None, "Notes");
                notes.place = Some(ours.clone());
                made(&w.ok(World::agent(&reading), Command::ThreadCreate(notes)))
            };
            w.ok(w.member(), pin(&notes, &ours));
            wanted(&mut w, &notes);
            if !alone {
                reaches(&mut w, &theirs, ProjectReach::None, true);
            }
            let stood = row(&w, &notes);
            assert_eq!((&stood.node, &stood.target), (&None, &None), "{what}: no machine yet");
            assert_eq!((stood.place.as_ref(), stood.pinned_place.as_ref()), (Some(&ours), Some(&ours)), "{what}: let in by its pin");
            asks_first(&mut w, first);
            let before = asks(&w);
            let unpin = Command::ThreadPinPlace(ThreadPinPlace { thread: notes.clone(), place: None });
            if alone {
                let done = w.ok(World::agent(&reading), unpin);
                assert!(matches!(done.output, Output::Done), "{what}: {:?}", done.output);
                assert_eq!(row(&w, &notes).pinned_place, None, "{what}");
            } else {
                let refused = w.refused(World::agent(&reading), unpin);
                assert!(refused.to_string().contains("only reads"), "{what}: {refused}");
                assert_eq!(row(&w, &notes), stood, "{what}: nothing moved");
            }
            assert_eq!(asks(&w), before, "{what}: nothing asked");
        }
    }
}

/// The place of `node` as the hub's own machine (`This machine`), another being
/// paired: in the stead of the one made as it was paired, and, as one a member
/// made, never left for another machine's.
fn kept_place(w: &mut World, node: &NodeId) -> PlaceId {
    w.hub(Command::HubLocalNode(HubLocalNode { node: node.clone() })).unwrap();
    let places: Vec<Place> = w.store.all::<Place>().unwrap().into_iter().filter(|p| p.node.as_ref() == Some(node)).collect();
    assert_eq!(places.iter().map(|p| p.auto_node).collect::<Vec<_>>(), [false], "the premise: {places:?}");
    places[0].id.clone()
}

/// `title` handed off by `by`, set to run on `target`.
fn handed_off(w: &mut World, by: &ThreadId, title: &str, target: ExecTarget) -> ThreadId {
    let mut thread = new_thread(None, title);
    thread.target = Some(target);
    thread.parent = Some(ThreadParent { thread: by.clone(), parent_as: ParentAs::Handoff });
    made(&w.ok(World::agent(by), Command::ThreadCreate(thread)))
}

/// Where the hub would run a thread let in at a machine's place once that
/// machine is away.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Leaves {
    /// At another machine's: the place is the hub's own, and another reaches it.
    ForAnother,
    /// Nowhere: no other machine reaches it.
    Alone,
    /// Nowhere: the place is not one made for a paired machine, and the thread
    /// is kept there.
    Kept,
}

impl Leaves {
    const ALL: [Leaves; 3] = [Leaves::ForAnother, Leaves::Alone, Leaves::Kept];

    /// The first machine's place, so that a thread let in there `self`.
    fn place(self, w: &mut World, mac: &NodeId, studio: &NodeId) -> PlaceId {
        match self {
            Leaves::ForAnother => {}
            Leaves::Alone => {
                let theirs = place_of(w, studio);
                reaches(w, &theirs, ProjectReach::None, false);
            }
            Leaves::Kept => return kept_place(w, mac),
        }
        place_of(w, mac)
    }

    /// Lets `thread` in at that place: a target alone names none, so it is at
    /// the first that reaches it, and the other machine's reaches it only after.
    fn let_in(self, w: &mut World, thread: &ThreadId, studio: &NodeId) {
        let theirs = place_of(w, studio);
        reaches(w, &theirs, ProjectReach::None, false);
        wanted(w, thread);
        if self != Leaves::Alone {
            reaches(w, &theirs, ProjectReach::None, true);
        }
    }
}

/// A thread that names no more than a place the hub made for a machine may run
/// at another's (`pill_record::Fallbacks`): one that only reads, on that very
/// machine, starts none so and clears no target that kept one there, whether its
/// approvals ask nothing or everything. It does both where no other machine may
/// take the thread, or the place is one the hub never leaves.
#[test]
fn a_thread_that_only_reads_leaves_none_to_a_place_the_hub_may_leave() {
    for first in [AsksFirst::Nothing, AsksFirst::Everything] {
        for leaves in Leaves::ALL {
            let what = format!("{first:?}, {leaves:?}");
            let mut w = World::new();
            let (mac, studio) = (pair(&mut w, "MacBook Pro", 1), pair(&mut w, "Studio", 2));
            let ours = leaves.place(&mut w, &mac, &studio);
            let reader = w.role("Reader", |r| r.reads_only = true);
            let mut reads = new_thread(None, "Reading");
            reads.role = Some(reader);
            reads.target = Some(on(&mac));
            let starter = w.thread(None, "Starter");
            let reading: ThreadId = made(&w.ok(World::agent(&starter), Command::ThreadCreate(reads)));
            ran_on(&mut w, &reading, &mac, false, true);
            let notes = handed_off(&mut w, &reading, "Notes", on(&mac));
            leaves.let_in(&mut w, &notes, &studio);
            let stood = row(&w, &notes);
            assert_eq!((&stood.node, stood.place.as_ref(), &stood.pinned_place), (&None, Some(&ours), &None), "{what}: let in there, on no machine yet");
            asks_first(&mut w, first);
            let before = (threads(&w), asks(&w));
            let mut there = new_thread(None, "At the Mac");
            there.place = Some(ours.clone());
            let ways = [("started at it", Command::ThreadCreate(there)), ("its target cleared", set_target(&notes, None))];
            for (way, command) in ways {
                if leaves == Leaves::ForAnother {
                    let refused = w.refused(World::agent(&reading), command);
                    assert!(refused.to_string().contains("only reads"), "{what}, {way}: {refused}");
                } else {
                    let done = w.ok(World::agent(&reading), command);
                    assert!(matches!(done.output, Output::Done | Output::Created { .. }), "{what}, {way}: {:?}", done.output);
                }
            }
            if leaves == Leaves::ForAnother {
                assert_eq!((threads(&w), row(&w, &notes)), (before.0, stood), "{what}: nothing started nor moved");
            } else {
                assert_eq!((threads(&w), row(&w, &notes).target), (before.0 + 1, None), "{what}");
            }
            assert_eq!(asks(&w), before.1, "{what}: nothing asked");
        }
    }
}

/// A thread from elsewhere starts one at a place the hub made for a machine
/// turned off, or clears the target that kept one there, where another machine
/// takes it: on its word, which keeps it off the one turned off
/// (`pill_hub::targets::exec_withheld`). Not where no other does, nor at a place
/// the hub never leaves, where it would wait for that machine.
#[test]
fn a_thread_is_left_to_another_machine_than_one_turned_off() {
    for first in [AsksFirst::Nothing, AsksFirst::Everything] {
        for leaves in Leaves::ALL {
            let what = format!("{first:?}, {leaves:?}");
            let mut c = cloud(None);
            let (mac, by) = (c.mac.clone(), World::agent(&c.cloud));
            let studio = pair(&mut c.w, "Studio", 2);
            let ours = leaves.place(&mut c.w, &mac, &studio);
            let notes = handed_off(&mut c.w, &c.cloud, "Notes", on(&mac));
            leaves.let_in(&mut c.w, &notes, &studio);
            let let_in = row(&c.w, &notes);
            assert_eq!((&let_in.node, let_in.place.as_ref(), &let_in.pinned_place), (&None, Some(&ours), &None), "{what}: let in there, on no machine yet");
            turned(&mut c.w, &mac, false);
            asks_first(&mut c.w, first);
            let (stood, before) = (row(&c.w, &notes), (threads(&c.w), asks(&c.w)));
            let mut there = new_thread(None, "At the Mac");
            there.place = Some(ours.clone());
            let ways = [(Command::ThreadCreate(there), "Start a thread on one of your machines"), (set_target(&notes, None), "Move Notes to one of your machines")];
            for (command, title) in ways {
                if leaves != Leaves::ForAnother {
                    let refused = c.w.refused(by.clone(), command);
                    assert!(off(&refused), "{what}, {title}: {refused:?}");
                    continue;
                }
                let done = c.w.ok(by.clone(), command);
                if first == AsksFirst::Everything {
                    let ask = raised(&done);
                    assert_eq!(ask.title, title, "{what}");
                    c.w.ok(c.w.member(), answer(&ask, AnswerValue::Yes));
                }
            }
            if leaves != Leaves::ForAnother {
                assert_eq!((threads(&c.w), asks(&c.w), row(&c.w, &notes)), (before.0, before.1, stood), "{what}: nothing started, asked nor moved");
                continue;
            }
            let moved = row(&c.w, &notes);
            assert_eq!((moved.target, moved.placed_by), (None, Some(by)), "{what}");
            let started = c.w.store.all::<Thread>().unwrap().into_iter().find(|t| t.title == "At the Mac").expect("the thread");
            assert_eq!((started.place, started.origin), (Some(ours), ThreadOrigin::Thread { thread: c.cloud.clone() }), "{what}: on the word of the one that started it");
        }
    }
}

/// A thread its pin does not keep alone (it lives on the machine, is set to it,
/// or was let in at a place the hub never leaves) stays there unpinned: that is
/// no move, so the member is not asked, and it is there on the word it was
/// before. It is held to that machine's walls all the same: from elsewhere, one
/// that only reads unpins none, nor does any while the machine is turned off:
/// not because the thread would wait (one that lives there, or that the member
/// placed, runs on there, `pill_hub::targets::exec_withheld`), but because
/// nothing from elsewhere changes where work runs there. A thread on that
/// machine does.
#[test]
fn an_unpin_that_moves_no_thread_is_held_to_the_walls_where_it_stays() {
    for held in ["lives there", "set to it", "let in where it is kept"] {
        for first in [AsksFirst::Nothing, AsksFirst::Everything] {
            let what = format!("{held}, {first:?}");
            let mut c = cloud(None);
            let (mac, by) = (c.mac.clone(), World::agent(&c.cloud));
            pair(&mut c.w, "Studio", 2);
            let ours = if held == "let in where it is kept" { kept_place(&mut c.w, &mac) } else { c.place.clone() };
            // One that only reads, over the thread, and one on the machine over both.
            let reader = c.w.role("Reader", |r| r.reads_only = true);
            let here = c.w.thread(None, "On the Mac");
            ran_on(&mut c.w, &here, &mac, false, true);
            let mut reads = new_thread(None, "Reading");
            reads.role = Some(reader);
            reads.target = Some(ExecTarget::SandboxAuto);
            let reading: ThreadId = made(&c.w.ok(World::agent(&here), Command::ThreadCreate(reads)));
            let theirs = handed_off(&mut c.w, &reading, "Theirs", ExecTarget::SandboxAuto);
            let notes: ThreadId = made(&c.w.ok(by.clone(), create("Notes", None)));
            for thread in [&theirs, &notes] {
                match held {
                    "lives there" => {
                        ran_on(&mut c.w, thread, &mac, false, true);
                        c.w.ok(c.w.member(), set_target(thread, None));
                    }
                    "set to it" => {
                        c.w.ok(c.w.member(), set_target(thread, Some(on(&mac))));
                    }
                    _ => {
                        c.w.ok(c.w.member(), set_target(thread, None));
                    }
                }
                c.w.ok(c.w.member(), pin(thread, &ours));
                if held == "let in where it is kept" {
                    wanted(&mut c.w, thread);
                }
                let stood = row(&c.w, thread);
                assert_eq!((stood.node.is_some(), stood.target.is_some(), stood.pinned_place.as_ref()), (held == "lives there", held == "set to it", Some(&ours)), "{what}: the premise");
                if held == "let in where it is kept" {
                    assert_eq!(stood.place.as_ref(), Some(&ours), "{what}: the premise");
                }
            }
            asks_first(&mut c.w, first);
            let unpin = |thread: &ThreadId| Command::ThreadPinPlace(ThreadPinPlace { thread: thread.clone(), place: None });
            let (stood, before) = ((row(&c.w, &theirs), row(&c.w, &notes)), asks(&c.w));
            let refused = c.w.refused(World::agent(&reading), unpin(&theirs));
            assert!(refused.to_string().contains("only reads"), "{what}: {refused}");
            turned(&mut c.w, &mac, false);
            let refused = c.w.refused(by.clone(), unpin(&notes));
            assert!(off(&refused), "{what}: {refused:?}");
            assert_eq!((row(&c.w, &theirs), row(&c.w, &notes)), stood, "{what}: nothing done");
            // On the machine itself, off to others or not.
            let done = c.w.ok(World::agent(&here), unpin(&theirs));
            assert!(matches!(done.output, Output::Done), "{what}: {:?}", done.output);
            turned(&mut c.w, &mac, true);
            let done = c.w.ok(by, unpin(&notes));
            assert!(matches!(done.output, Output::Done), "{what}: {:?}", done.output);
            assert_eq!(asks(&c.w), before, "{what}: nothing asked");
            for (thread, stood) in [(&theirs, stood.0), (&notes, stood.1)] {
                let after = row(&c.w, thread);
                assert_eq!((after.node, after.target, after.place, after.placed_by, after.pinned_place), (stood.node, stood.target, stood.place, stood.placed_by, None), "{what}: where it was, on the word it was there by");
            }
        }
    }
}

/// Unpinned from a machine turned off, a thread goes onto none there: it is let
/// go to run on another, on the word of the one that unpinned it, which keeps it
/// off that machine (`pill_hub::targets::exec_withheld`). Where every machine
/// that may take it is off, it stays pinned.
#[test]
fn a_thread_is_unpinned_from_a_machine_turned_off() {
    for (first, other_on) in [(AsksFirst::Nothing, true), (AsksFirst::Everything, true), (AsksFirst::Nothing, false), (AsksFirst::Everything, false)] {
        let what = format!("{first:?}, another on {other_on}");
        let mut c = cloud(None);
        let (mac, place, by) = (c.mac.clone(), c.place.clone(), World::agent(&c.cloud));
        let studio = pair(&mut c.w, "Studio", 2);
        let notes: ThreadId = made(&c.w.ok(by.clone(), create("Notes", None)));
        c.w.ok(c.w.member(), pin(&notes, &place));
        wanted(&mut c.w, &notes);
        turned(&mut c.w, &mac, false);
        if !other_on {
            turned(&mut c.w, &studio, false);
        }
        let stood = row(&c.w, &notes);
        assert_eq!((&stood.node, &stood.target), (&None, &None), "{what}: no machine yet");
        assert_eq!((stood.place.as_ref(), stood.pinned_place.as_ref()), (Some(&place), Some(&place)), "{what}: let in by its pin");
        asks_first(&mut c.w, first);
        let unpin = Command::ThreadPinPlace(ThreadPinPlace { thread: notes.clone(), place: None });
        if !other_on {
            let refused = c.w.refused(by, unpin);
            assert!(off(&refused), "{what}: {refused:?}");
            assert_eq!(row(&c.w, &notes), stood, "{what}: nothing moved");
            continue;
        }
        let done = c.w.ok(by.clone(), unpin);
        if first == AsksFirst::Everything {
            let ask = raised(&done);
            assert_eq!(row(&c.w, &notes), stood, "{what}: nothing before his yes");
            c.w.ok(c.w.member(), answer(&ask, AnswerValue::Yes));
        } else {
            assert!(matches!(done.output, Output::Done), "{what}: {:?}", done.output);
        }
        let unpinned = row(&c.w, &notes);
        assert_eq!((unpinned.pinned_place, unpinned.placed_by), (None, Some(by)), "{what}");
    }
}

/// A thread pinned to a place the hub never leaves, and never let in there, was
/// kept there by its pin alone: unpinned, it goes wherever the hub sends it. So
/// one that only reads does not unpin itself, approvals that ask everything ask
/// first, and it is there on the word of the one that unpinned it.
#[test]
fn a_thread_never_let_in_where_it_was_pinned_goes_from_there_unpinned() {
    let set_up = || {
        let mut c = cloud(None);
        let (mac, by) = (c.mac.clone(), World::agent(&c.cloud));
        pair(&mut c.w, "Studio", 2);
        let kept = kept_place(&mut c.w, &mac);
        let reader = c.w.role("Reader", |r| r.reads_only = true);
        let notes: ThreadId = made(&c.w.ok(by.clone(), create("Notes", None)));
        let mut reads = new_thread(None, "Reading");
        reads.role = Some(reader);
        let reading: ThreadId = made(&c.w.ok(by.clone(), Command::ThreadCreate(reads)));
        for thread in [&notes, &reading] {
            c.w.ok(c.w.member(), pin(thread, &kept));
            let stood = row(&c.w, thread);
            assert_eq!((&stood.node, &stood.target, &stood.place, stood.pinned_place.as_ref()), (&None, &None, &None, Some(&kept)), "the premise");
            assert_ne!(stood.placed_by, Some(by.clone()), "the premise");
        }
        (c, by, notes, reading)
    };
    let unpin = |thread: &ThreadId| Command::ThreadPinPlace(ThreadPinPlace { thread: thread.clone(), place: None });

    let (mut c, by, notes, reading) = set_up();
    let stood = row(&c.w, &reading);
    let refused = c.w.refused(World::agent(&reading), unpin(&reading));
    assert!(refused.to_string().contains("only reads"), "{refused}");
    assert_eq!(row(&c.w, &reading), stood, "nothing moved");
    // Off, its machine keeps nothing back of one that goes from it.
    let mac = c.mac.clone();
    turned(&mut c.w, &mac, false);
    c.w.ok(by.clone(), unpin(&notes));
    let after = row(&c.w, &notes);
    assert_eq!((after.pinned_place, after.placed_by), (None, Some(by)));

    let (mut c, by, notes, _) = set_up();
    asks_first(&mut c.w, AsksFirst::Everything);
    let stood = row(&c.w, &notes);
    let ask = raised(&c.w.ok(by.clone(), unpin(&notes)));
    assert_eq!(row(&c.w, &notes), stood, "nothing before his yes");
    c.w.ok(c.w.member(), answer(&ask, AnswerValue::Yes));
    let after = row(&c.w, &notes);
    assert_eq!((after.pinned_place, after.placed_by), (None, Some(by)));
}

/// A thread started while no machine reaches it comes from nowhere: one that
/// only reads starts it, and approvals that ask everything ask nothing. It
/// waits on its starter's word.
#[test]
fn a_thread_started_where_no_machine_reaches_it_waits_unweighed() {
    for wall in [None, Some(AsksFirst::Everything)] {
        let mut u = Under::new(Brings::Reached);
        let place = u.c.place.clone();
        reaches(&mut u.c.w, &place, ProjectReach::None, false);
        if let Some(everything) = wall {
            asks_first(&mut u.c.w, everything);
        }
        let by = if wall.is_some() { u.c.cloud.clone() } else { u.reading.clone() };
        let before = asks(&u.c.w);
        let waits: ThreadId = made(&u.c.w.ok(World::agent(&by), create("Waits", None)));
        assert_eq!(asks(&u.c.w), before, "{wall:?}: nothing asked");
        assert!(matches!(row(&u.c.w, &waits).origin, ThreadOrigin::Thread { thread } if thread == by), "{wall:?}: on its starter's word");
    }
}

/// A thread taken out of its cloud sandbox while no machine reaches it is let
/// go to wait for one: one that only reads lets go of none so, and approvals
/// that ask everything ask first. No machine being off to it, any other does,
/// with every machine's remote commands off too.
#[test]
fn a_thread_let_go_to_wait_for_a_machine_is_weighed_and_waits() {
    let mut c = cloud(None);
    let place = c.place.clone();
    reaches(&mut c.w, &place, ProjectReach::None, false);
    let reader = c.w.role("Reader", |r| r.reads_only = true);
    let mut reads = new_thread(None, "Reading");
    reads.role = Some(reader);
    reads.target = Some(ExecTarget::SandboxAuto);
    let reading: ThreadId = made(&c.w.ok(World::agent(&c.cloud), Command::ThreadCreate(reads)));
    let (by, stood) = (World::agent(&c.cloud), row(&c.w, &c.child));
    let clears = set_target(&c.child, None);

    let refused = c.w.refused(World::agent(&reading), set_target(&reading, None));
    assert!(refused.to_string().contains("only reads"), "{refused}");
    asks_first(&mut c.w, AsksFirst::Everything);
    let ask = raised(&c.w.ok(by.clone(), clears.clone()));
    assert_eq!((ask.title.as_str(), change_of(&ask).1.as_str()), ("Move Its helper to wait for a machine", "Waiting for a machine that can take it"));
    assert_eq!(row(&c.w, &c.child), stood, "nothing changed");

    asks_first(&mut c.w, AsksFirst::Nothing);
    let mac = c.mac.clone();
    turned(&mut c.w, &mac, false);
    let done = c.w.ok(by.clone(), clears);
    assert!(matches!(done.output, Output::Done), "{:?}", done.output);
    let waits = row(&c.w, &c.child);
    assert_eq!((waits.target, waits.node, waits.placed_by), (None, None, Some(by)), "it waits on its mover's word");
}

/// `command`, which brings the helper onto the machine, held as `wall` says.
fn walled(b: &mut Beside, wall: Wall, command: Command, what: &str) {
    wall.stands(&mut b.w, &b.mac);
    let before = row(&b.w, &b.helper);
    match wall {
        Wall::Off => {
            let refused = b.w.refused(World::agent(&b.here), command);
            assert!(off(&refused), "{what}: {refused:?}");
        }
        Wall::Everything => {
            raised(&b.w.ok(World::agent(&b.here), command));
        }
    }
    assert_eq!(row(&b.w, &b.helper), before, "{what}: nothing moved");
}

/// A thread whose row names the machine, but whose turn runs off it, or was
/// left off it, comes from elsewhere when it is set back: its last turn in the
/// machine's Isolated VM, or one in a cloud sandbox its thread was set out of
/// before the hub said so, at work or over.
#[test]
fn a_thread_left_off_the_machine_its_row_names_is_walled_back_onto_it() {
    for wall in Wall::BOTH {
        for left in ["in the VM", "at work in a sandbox", "in a sandbox"] {
            for n in 0..3 {
                let mut b = Beside::new();
                let (helper, mac, studio) = (b.helper.clone(), b.mac.clone(), b.studio.clone());
                if left == "in the VM" {
                    ran_on(&mut b.w, &helper, &mac, true, true);
                    b.w.ok(b.w.member(), set_target(&helper, Some(on(&studio))));
                } else {
                    in_the_cloud(&mut b.w, &helper);
                    let provider = b.w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers[0].id.clone();
                    wanted(&mut b.w, &helper);
                    b.w.ok(b.w.member(), set_target(&helper, Some(on(&studio))));
                    said(&mut b.w, &helper, |start| TurnStart { sandbox_provider: Some(provider), ..start });
                    if left == "in a sandbox" {
                        b.w.hub(Command::HubTurnEnded(OnThread { thread: helper.clone() })).unwrap();
                    }
                }
                let stood = row(&b.w, &helper);
                assert_eq!((stood.node.as_ref(), stood.turn_placed_in_vm.is_some(), stood.turn_off_machines.is_some()), (Some(&mac), left == "in the VM", left != "in the VM"), "{left}: the premise");
                let (way, command) = b.onto_the_mac(&helper)[n].clone();
                walled(&mut b, wall, command, &format!("{wall:?}, left {left}, {way}"));
            }
        }
    }
}

/// A thread on the machine, set to run on another next, claims a task that
/// must run at the machine: it is there still. One whose last turn ran on the
/// other claims none there, its remote commands off or approvals asking
/// everything.
#[test]
fn a_thread_set_to_leave_the_machine_claims_a_task_there() {
    for wall in Wall::BOTH {
        for left in [false, true] {
            let mut w = World::new();
            let (mac, studio) = (pair(&mut w, "MacBook Pro", 1), pair(&mut w, "Studio", 2));
            let place = place_of(&w, &mac);
            let launch = w.project("Launch");
            let outcome = w.outcome(&launch, "Ship");
            let builder = w.project_role(&launch, ProjectRole::Workhorse);
            let worker = w.thread_in(&launch, &builder, "On the Mac");
            ran_on(&mut w, &worker, &mac, false, true);
            if left {
                ran_on(&mut w, &worker, &studio, false, true);
            } else {
                w.ok(w.member(), set_target(&worker, Some(on(&studio))));
            }
            let mut file = item_under(&outcome, "At the Mac");
            file.place = Some(place.clone());
            let (item, _) = w.file(w.member(), file);
            wall.stands(&mut w, &mac);
            let before = asks(&w);
            let claimed = w.claim(&worker, &item, 60_000);
            let after = row(&w, &worker);
            if left {
                let refused = claimed.expect_err("from the Studio");
                let why = if wall == Wall::Off { "Remote commands are off" } else { "the task runs on another machine" };
                assert!(refused.to_string().contains(why), "{wall:?}: {refused}");
                assert_eq!((after.target, after.pinned_place), (Some(on(&studio)), None), "{wall:?}: nothing moved");
            } else {
                claimed.unwrap_or_else(|why| panic!("{wall:?}: {why}"));
                assert_eq!((after.target, after.pinned_place), (Some(on(&mac)), Some(place)), "{wall:?}");
                assert!(w.item(&item).claim.is_some(), "{wall:?}");
            }
            assert_eq!(asks(&w), before, "{wall:?}: nothing asked");
        }
    }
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
        // At its place alone, the hub may run it at another's.
        let onto = if what == "thread.create, at its place" { "one of your machines" } else { "MacBook Pro" };
        assert!(ask.title.contains(onto) && ask.gate.is_none() && ask.for_hive.is_none(), "{what}: {ask:?}");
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

/// A task that only needs a place on its dispatcher's own machine keeps its
/// worker on none: where another machine may take it, approvals that ask
/// everything start none, and say what would. One whose `place` that is starts.
#[test]
fn everything_a_task_that_needs_a_place_here_is_told_to_name_it() {
    for (n, starts) in [(2, false), (1, true)] {
        let mut c = cloud(Some("Launch"));
        let (launch, outcome, builder) = task_world(&mut c);
        pair(&mut c.w, "Studio", 2);
        let (mac, hive) = (c.mac.clone(), c.cloud.clone());
        ran_on(&mut c.w, &hive, &mac, false, true);
        asks_first(&mut c.w, AsksFirst::Everything);
        let (what, file) = task_ways(&outcome, &mac, &c.place).remove(n);
        let (item, _) = c.w.file(c.w.member(), for_the_hub(file, &builder, false));
        let before = shown(&c.w);
        let (went, why) = batched(&c.w.ok(World::agent(&hive), dispatch(&launch, &item)));
        assert_eq!((went, shown(&c.w)), (starts, before + usize::from(starts)), "{what}: {why}");
        assert!(starts || (why.contains("`thread_create`") && why.contains("as its `place`")), "{what}: {why}");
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

/// A thread let in at the MacBook's place and never run, or a helper let in
/// there under it, and the project it is moved into: the Studio reaches both
/// projects, the MacBook only the first.
struct LeftAt {
    c: Cloud,
    studio: NodeId,
    /// Two that only read, one in the cloud and one on the Studio.
    reading: [ThreadId; 2],
    moved: ThreadId,
    /// The one let in at the MacBook's place.
    there: ThreadId,
    to: ProjectId,
}

impl LeftAt {
    fn new(under: bool) -> LeftAt {
        let mut c = cloud(None);
        let studio = pair(&mut c.w, "Studio", 2);
        let (shop, office) = (c.w.project("Shop"), c.w.project("Office"));
        let (ours, theirs) = (c.place.clone(), place_of(&c.w, &studio));
        let reader = c.w.role("Reader", |r| r.reads_only = true);
        let working = c.w.role("Working", |_| ());
        let hive = c.w.hive(&shop);
        let mut made_by = |by: &ThreadId, project: Option<&ProjectId>, title: &str, role: &RoleId, set: &dyn Fn(&mut ThreadCreate)| -> ThreadId {
            let mut thread = new_thread(project, title);
            thread.role = Some(role.clone());
            set(&mut thread);
            made(&c.w.ok(World::agent(by), Command::ThreadCreate(thread)))
        };
        let in_cloud = |thread: &mut ThreadCreate| thread.target = Some(ExecTarget::SandboxAuto);
        let at_the_mac = |thread: &mut ThreadCreate| thread.place = Some(ours.clone());
        let reading = ["Reading", "Reading on the Studio"].map(|title| made_by(&c.cloud, None, title, &reader, &in_cloud));
        let (moved, there) = if under {
            let parent = made_by(&hive, Some(&shop), "The parent", &working, &in_cloud);
            let helper = made_by(&parent, Some(&shop), "Its own helper", &working, &|thread: &mut ThreadCreate| {
                at_the_mac(thread);
                thread.parent = Some(ThreadParent { thread: parent.clone(), parent_as: ParentAs::Helper });
            });
            (parent, helper)
        } else {
            let moved = made_by(&hive, Some(&shop), "Moved", &working, &at_the_mac);
            (moved.clone(), moved)
        };
        ran_on(&mut c.w, &reading[1], &studio, false, true);
        reaches(&mut c.w, &ours, ProjectReach::Only { projects: vec![shop.clone()] }, false);
        reaches(&mut c.w, &theirs, ProjectReach::Only { projects: vec![shop, office.clone()] }, false);
        let stood = row(&c.w, &there);
        assert_eq!((&stood.node, &stood.target, &stood.pinned_place, stood.place.as_ref()), (&None, &None, &None, Some(&ours)), "the premise: let in there, on no machine yet");
        LeftAt { c, studio, reading, moved, there, to: office }
    }

    fn both(&self) -> [Thread; 2] {
        [row(&self.c.w, &self.moved), row(&self.c.w, &self.there)]
    }

    fn moves(&self) -> Command {
        moved_into(&self.moved, &self.to)
    }

    /// Moved on the word of the thread in the cloud, the one let in at the
    /// MacBook's place gone from there.
    fn went(&self, what: &str) {
        let [moved, there] = self.both();
        assert_eq!((moved.project, there.placed_by), (Some(self.to.clone()), Some(World::agent(&self.c.cloud))), "{what}");
        assert_ne!(there.place.as_ref(), Some(&self.c.place), "{what}: gone from there");
    }
}

/// A thread let in at the place made for a machine as it was paired is there,
/// though the hub may run it at another: moved where that machine reaches it no
/// longer, it goes to the other, though that one might have taken it before. So
/// does a helper under it. One that only reads moves neither so, from the cloud
/// or from that other machine, and none does where that one takes no work from
/// other places.
#[test]
fn a_move_that_takes_a_thread_off_the_place_it_was_let_in_at_is_walled() {
    for under in [false, true] {
        let what = if under { "a helper under it" } else { "itself" };
        let mut l = LeftAt::new(under);
        let before = l.both();
        for reading in l.reading.clone() {
            let refused = l.c.w.refused(World::agent(&reading), l.moves());
            assert!(refused.to_string().contains("only reads"), "{what}: {refused}");
            assert_eq!(l.both(), before, "{what}: nothing changed");
        }
        let (studio, by) = (l.studio.clone(), World::agent(&l.c.cloud));
        turned(&mut l.c.w, &studio, false);
        let refused = l.c.w.refused(by.clone(), l.moves());
        assert!(off(&refused), "{what}: {refused}");
        assert_eq!(l.both(), before, "{what}: nothing changed");

        turned(&mut l.c.w, &studio, true);
        l.c.w.ok(by, l.moves());
        l.went(what);
    }
}

/// The same move where approvals ask everything is asked of the member first,
/// and done on his yes.
#[test]
fn everything_a_move_that_takes_a_thread_off_the_place_it_was_let_in_at_is_asked_first() {
    for under in [false, true] {
        let what = if under { "a helper under it" } else { "itself" };
        let mut l = LeftAt::new(under);
        asks_first(&mut l.c.w, AsksFirst::Everything);
        let before = l.both();
        let ask = raised(&l.c.w.ok(World::agent(&l.c.cloud), l.moves()));
        assert_eq!(l.both(), before, "{what}: nothing before his yes");
        l.c.w.ok(l.c.w.member(), answer(&ask, AnswerValue::Yes));
        l.went(what);
    }
}

/// `project` offers its threads `places` alone.
fn offers(w: &mut World, project: &ProjectId, places: &[PlaceId]) {
    let threads = places.iter().map(|place| PlaceSwitch { place: place.clone(), on: true }).collect();
    w.ok(w.member(), Command::ProjectSetPlaces(ProjectSetPlaces { project: project.clone(), threads: Some(threads), jobs: None, job_box: None }));
}

/// What keeps a project's threads at the MacBook's place, the Studio reaching
/// them as well.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum KeptTo {
    /// Their role may use that place alone.
    Role,
    /// Their project offers that place alone.
    Project,
    /// Nothing does.
    Nothing,
}

impl KeptTo {
    const ALL: [KeptTo; 3] = [KeptTo::Role, KeptTo::Project, KeptTo::Nothing];

    /// The project, its Hive in the cloud, and the role its threads are in.
    fn world(self, reads_only: bool) -> (Cloud, ProjectId, RoleId) {
        let mut c = cloud(Some("Launch"));
        let launch = row(&c.w, &c.cloud).project.expect("its project");
        pair(&mut c.w, "Studio", 2);
        let place = c.place.clone();
        let role = c.w.role("Working", |r| {
            r.scope = Scope::Project { project: launch.clone() };
            r.reads_only = reads_only;
            if self == KeptTo::Role {
                r.may_use.places = vec![place.clone()];
            }
        });
        if self == KeptTo::Project {
            offers(&mut c.w, &launch, &[place]);
        }
        (c, launch, role)
    }
}

/// `by` hands off a thread of `project` in `role`, at `place` where it names one
/// and set to run on `target`.
fn hands_off(by: &ThreadId, project: &ProjectId, role: &RoleId, title: &str, place: Option<&PlaceId>, target: Option<ExecTarget>) -> Command {
    let mut thread = new_thread(Some(project), title);
    thread.role = Some(role.clone());
    thread.place = place.cloned();
    thread.target = target;
    thread.parent = Some(ThreadParent { thread: by.clone(), parent_as: ParentAs::Handoff });
    Command::ThreadCreate(thread)
}

/// Each way `by` leaves a thread to the hub: two started, one at the MacBook's
/// place, and `notes`, set to run there, set to run nowhere by name.
fn left_to_the_hub(c: &Cloud, by: &ThreadId, project: &ProjectId, role: &RoleId, notes: &ThreadId) -> [(&'static str, Command); 3] {
    [
        ("started at its place", hands_off(by, project, role, "At the Mac", Some(&c.place), None)),
        ("started", hands_off(by, project, role, "Anywhere", None, None)),
        ("its target cleared", set_target(notes, None)),
    ]
}

/// A thread its role or its project keeps to one machine's place goes to no
/// other that reaches it: with that machine turned off, one from elsewhere starts
/// none left to the hub and clears no target that kept one there, whatever else
/// is on. Where nothing keeps it there, another takes it.
#[test]
fn a_thread_kept_to_a_machine_turned_off_is_left_to_no_other() {
    for first in [AsksFirst::Nothing, AsksFirst::Everything] {
        for kept in KeptTo::ALL {
            let (mut c, launch, role) = kept.world(false);
            let (mac, place, by) = (c.mac.clone(), c.place.clone(), c.cloud.clone());
            let notes: ThreadId = made(&c.w.ok(World::agent(&by), hands_off(&by, &launch, &role, "Notes", Some(&place), Some(on(&mac)))));
            turned(&mut c.w, &mac, false);
            asks_first(&mut c.w, first);
            let (stood, before) = (row(&c.w, &notes), (threads(&c.w), asks(&c.w)));
            for (way, command) in left_to_the_hub(&c, &by, &launch, &role, &notes) {
                let what = format!("{first:?}, {kept:?}, {way}");
                if kept != KeptTo::Nothing {
                    let refused = c.w.refused(World::agent(&by), command);
                    assert!(off(&refused), "{what}: {refused:?}");
                    continue;
                }
                let done = c.w.ok(World::agent(&by), command);
                assert_eq!(matches!(done.output, Output::Raised { .. }), first == AsksFirst::Everything, "{what}: {:?}", done.output);
            }
            if kept != KeptTo::Nothing {
                assert_eq!((threads(&c.w), asks(&c.w), row(&c.w, &notes)), (before.0, before.1, stood), "{first:?}, {kept:?}: nothing started, asked nor moved");
            }
        }
    }
}

/// On that machine, a thread leaves others so kept to the hub unweighed: none
/// goes anywhere else. One that only reads does, and one whose approvals ask
/// everything is asked nothing. Where nothing keeps them there, each is held.
#[test]
fn a_thread_kept_to_its_starters_machine_goes_nowhere_else() {
    for reads_only in [true, false] {
        for kept in KeptTo::ALL {
            let (mut c, launch, role) = kept.world(reads_only);
            let (mac, place) = (c.mac.clone(), c.place.clone());
            let by = c.w.thread_in(&launch, &role, "On the Mac");
            ran_on(&mut c.w, &by, &mac, false, true);
            let notes: ThreadId = made(&c.w.ok(World::agent(&by), hands_off(&by, &launch, &role, "Notes", Some(&place), Some(on(&mac)))));
            if !reads_only {
                asks_first(&mut c.w, AsksFirst::Everything);
            }
            let (stood, before) = (row(&c.w, &notes), (threads(&c.w), asks(&c.w)));
            for (way, command) in left_to_the_hub(&c, &by, &launch, &role, &notes) {
                let what = format!("only reads {reads_only}, {kept:?}, {way}");
                if kept == KeptTo::Nothing && reads_only {
                    let refused = c.w.refused(World::agent(&by), command);
                    assert!(refused.to_string().contains("only reads"), "{what}: {refused}");
                    continue;
                }
                let done = c.w.ok(World::agent(&by), command);
                assert_eq!(matches!(done.output, Output::Raised { .. }), kept == KeptTo::Nothing, "{what}: {:?}", done.output);
            }
            let what = format!("only reads {reads_only}, {kept:?}");
            if kept == KeptTo::Nothing {
                assert_eq!((threads(&c.w), row(&c.w, &notes)), (before.0, stood), "{what}: nothing started nor moved");
            } else {
                assert_eq!((threads(&c.w), row(&c.w, &notes).target, asks(&c.w)), (before.0 + 2, None, before.1), "{what}: unasked");
            }
        }
    }
}

/// `role` may use `places` alone from now.
fn may_use(w: &mut World, role: &RoleId, places: &[PlaceId]) {
    let may_use = MayUse { places: places.to_vec(), ..MayUse::default() };
    let update = serde_json::from_value(serde_json::json!({ "role": role, "may_use": may_use })).expect("a role's change");
    w.ok(w.member(), Command::RoleUpdate(update));
}

/// What leaves a thread to a place on no machine of the record's, the MacBook
/// and the Studio both reaching it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NoMachine {
    /// Its project offers that place alone.
    Project,
    /// Its role may use that place alone.
    Role,
    /// Its project offers that place and the MacBook's.
    Both,
    /// It is started there, its project offering the MacBook's alone.
    LetIn,
    /// It is pinned there, its project offering the MacBook's alone.
    Pinned,
}

/// A thread let in at a place on no machine runs on any that reaches its work:
/// one on the MacBook that leaves another to such a place, offered by its
/// project, its role's alone or its own, may have put it on the Studio. Refused
/// to one that only reads, and asked first where its approvals ask everything.
#[test]
fn a_thread_left_to_a_place_on_no_machine_may_go_to_any() {
    for reads_only in [true, false] {
        for by_way in [NoMachine::Project, NoMachine::Role, NoMachine::Both, NoMachine::LetIn, NoMachine::Pinned] {
            let (mut c, launch, role) = KeptTo::Nothing.world(reads_only);
            let (mac, ours) = (c.mac.clone(), c.place.clone());
            let nowhere = no_machines(&mut c.w);
            let own = (by_way == NoMachine::LetIn).then_some(&nowhere);
            let by = c.w.thread_in(&launch, &role, "On the Mac");
            ran_on(&mut c.w, &by, &mac, false, true);
            let notes: ThreadId = made(&c.w.ok(World::agent(&by), hands_off(&by, &launch, &role, "Notes", own, Some(on(&mac)))));
            match by_way {
                NoMachine::Project => offers(&mut c.w, &launch, std::slice::from_ref(&nowhere)),
                NoMachine::Role => may_use(&mut c.w, &role, std::slice::from_ref(&nowhere)),
                NoMachine::Both => offers(&mut c.w, &launch, &[ours, nowhere.clone()]),
                NoMachine::LetIn => offers(&mut c.w, &launch, &[ours]),
                NoMachine::Pinned => {
                    offers(&mut c.w, &launch, &[ours]);
                    c.w.ok(c.w.member(), pin(&notes, &nowhere));
                }
            }
            if !reads_only {
                asks_first(&mut c.w, AsksFirst::Everything);
            }
            let (stood, before) = (row(&c.w, &notes), threads(&c.w));
            assert_eq!(stood.target, Some(on(&mac)), "{by_way:?}: the premise");
            let mut ways = vec![("its target cleared", set_target(&notes, None))];
            if by_way != NoMachine::Pinned {
                ways.push(("started", hands_off(&by, &launch, &role, "Left to the hub", own, None)));
            }
            for (way, command) in ways {
                let what = format!("only reads {reads_only}, {by_way:?}, {way}");
                if reads_only {
                    let refused = c.w.refused(World::agent(&by), command);
                    assert!(refused.to_string().contains("only reads"), "{what}: {refused}");
                } else {
                    let done = c.w.ok(World::agent(&by), command);
                    assert!(matches!(done.output, Output::Raised { .. }), "{what}: {:?}", done.output);
                }
                assert_eq!((threads(&c.w), row(&c.w, &notes)), (before, stood.clone()), "{what}: nothing started nor moved");
            }
        }
    }
}

/// One let in at a place on no machine that its role may use no more runs there
/// no more: the hub has it wait, and no machine but those its project and its
/// role leave it may take it, here its starter's own alone. Nothing is refused
/// or asked.
#[test]
fn a_thread_at_a_place_on_no_machine_its_role_lost_is_not_left_there() {
    for reads_only in [true, false] {
        let (mut c, launch, role) = KeptTo::Nothing.world(reads_only);
        let (mac, ours) = (c.mac.clone(), c.place.clone());
        let nowhere = no_machines(&mut c.w);
        let by = c.w.thread_in(&launch, &role, "On the Mac");
        ran_on(&mut c.w, &by, &mac, false, true);
        let notes: ThreadId = made(&c.w.ok(World::agent(&by), hands_off(&by, &launch, &role, "Notes", Some(&nowhere), Some(on(&mac)))));
        may_use(&mut c.w, &role, &[ours]);
        if !reads_only {
            asks_first(&mut c.w, AsksFirst::Everything);
        }
        assert_eq!(row(&c.w, &notes).place, Some(nowhere), "only reads {reads_only}: the premise");
        let before = asks(&c.w);
        let done = c.w.ok(World::agent(&by), set_target(&notes, None));
        assert!(matches!(done.output, Output::Done), "only reads {reads_only}: {:?}", done.output);
        assert_eq!((row(&c.w, &notes).target, asks(&c.w)), (None, before), "only reads {reads_only}: unasked");
    }
}

/// A thread let in at a machine's place is kept there, though its project offers
/// one on no machine too: it goes to no other machine that reaches it. With that
/// machine turned off, one from elsewhere starts none there and leaves none there
/// to the hub, whatever else is on. One started at neither may go to the other.
#[test]
fn a_thread_at_a_machine_turned_off_is_not_freed_by_a_place_on_no_machine() {
    let (mut c, launch, role) = KeptTo::Nothing.world(false);
    let (mac, ours, by) = (c.mac.clone(), c.place.clone(), c.cloud.clone());
    let nowhere = no_machines(&mut c.w);
    offers(&mut c.w, &launch, &[ours.clone(), nowhere]);
    let notes: ThreadId = made(&c.w.ok(World::agent(&by), hands_off(&by, &launch, &role, "Notes", Some(&ours), Some(on(&mac)))));
    turned(&mut c.w, &mac, false);
    let (stood, before) = (row(&c.w, &notes), (threads(&c.w), asks(&c.w)));
    for (way, command) in [("started at its place", hands_off(&by, &launch, &role, "At the Mac", Some(&ours), None)), ("its target cleared", set_target(&notes, None))] {
        let refused = c.w.refused(World::agent(&by), command);
        assert!(off(&refused), "{way}: {refused:?}");
        assert_eq!((threads(&c.w), asks(&c.w)), before, "{way}: nothing started nor asked");
        assert_eq!(row(&c.w, &notes), stood, "{way}: nothing moved");
    }
    c.w.ok(World::agent(&by), hands_off(&by, &launch, &role, "Anywhere", None, None));
}

/// On that machine, a thread leaves others at its place unweighed, though its
/// project offers one on no machine too: none goes anywhere else. One that only
/// reads does, and one whose approvals ask everything is asked nothing.
#[test]
fn a_thread_at_its_starters_machine_is_not_freed_by_a_place_on_no_machine() {
    for reads_only in [true, false] {
        let (mut c, launch, role) = KeptTo::Nothing.world(reads_only);
        let (mac, ours) = (c.mac.clone(), c.place.clone());
        let nowhere = no_machines(&mut c.w);
        offers(&mut c.w, &launch, &[ours.clone(), nowhere]);
        let by = c.w.thread_in(&launch, &role, "On the Mac");
        ran_on(&mut c.w, &by, &mac, false, true);
        let notes: ThreadId = made(&c.w.ok(World::agent(&by), hands_off(&by, &launch, &role, "Notes", Some(&ours), Some(on(&mac)))));
        if !reads_only {
            asks_first(&mut c.w, AsksFirst::Everything);
        }
        let before = (threads(&c.w), asks(&c.w));
        for (way, command) in [("started at its place", hands_off(&by, &launch, &role, "At the Mac", Some(&ours), None)), ("its target cleared", set_target(&notes, None))] {
            let done = c.w.ok(World::agent(&by), command);
            assert!(!matches!(done.output, Output::Raised { .. }), "only reads {reads_only}, {way}: {:?}", done.output);
        }
        assert_eq!((threads(&c.w), row(&c.w, &notes).target, asks(&c.w)), (before.0 + 1, None, before.1), "only reads {reads_only}: unasked");
    }
}

/// One let in at the place of a machine revoked since is kept there no longer:
/// its project offering one on no machine too, any machine that reaches it may
/// take it, not its starter's own alone. So it is not left to wait for one where
/// each of those is turned off.
#[test]
fn a_thread_at_a_revoked_machines_place_is_freed_by_a_place_on_no_machine() {
    for reads_only in [true, false] {
        let (mut c, launch, role) = KeptTo::Nothing.world(reads_only);
        let (mac, ours) = (c.mac.clone(), c.place.clone());
        let studio = c.w.store.all::<Node>().unwrap().into_iter().find(|n| n.name == "Studio").expect("the Studio").id;
        let mini = pair(&mut c.w, "Mini", 3);
        let nowhere = no_machines(&mut c.w);
        offers(&mut c.w, &launch, &[ours.clone(), nowhere]);
        let by = c.w.thread_in(&launch, &role, "On the Studio");
        ran_on(&mut c.w, &by, &studio, false, true);
        let notes: ThreadId = made(&c.w.ok(World::agent(&by), hands_off(&by, &launch, &role, "Notes", Some(&ours), Some(on(&studio)))));
        c.w.ok(c.w.member(), Command::NodeRevoke(OnNode { node: mac.clone() }));
        let stood = row(&c.w, &notes);
        let place = c.w.store.find::<Place>(ours.as_str()).unwrap().expect("its place, still there");
        assert_eq!((stood.place.as_ref(), place.node, place.auto_node), (Some(&ours), Some(mac), true), "only reads {reads_only}: the premise");
        [&studio, &mini].into_iter().for_each(|machine| turned(&mut c.w, machine, false));
        let refused = c.w.refused(World::agent(&c.cloud), set_target(&notes, None));
        assert!(off(&refused), "only reads {reads_only}: {refused}");
        assert_eq!(row(&c.w, &notes), stood, "only reads {reads_only}: not left to wait");
        [&studio, &mini].into_iter().for_each(|machine| turned(&mut c.w, machine, true));
        if !reads_only {
            asks_first(&mut c.w, AsksFirst::Everything);
        }
        if reads_only {
            let refused = c.w.refused(World::agent(&by), set_target(&notes, None));
            assert!(refused.to_string().contains("only reads"), "{refused}");
        } else {
            let done = c.w.ok(World::agent(&by), set_target(&notes, None));
            assert!(matches!(done.output, Output::Raised { .. }), "{:?}", done.output);
        }
        assert_eq!(row(&c.w, &notes), stood, "only reads {reads_only}: nothing moved");
    }
}

/// A thread left to a place on no machine is refused where every machine that
/// reaches it is turned off, and not while one is on.
#[test]
fn a_thread_left_to_a_place_on_no_machine_needs_one_turned_on() {
    let (mut c, launch, role) = KeptTo::Nothing.world(false);
    let by = c.cloud.clone();
    let nowhere = no_machines(&mut c.w);
    offers(&mut c.w, &launch, &[nowhere]);
    let machines: Vec<NodeId> = c.w.store.all::<Node>().unwrap().into_iter().filter(|n| n.is_machine()).map(|n| n.id).collect();
    assert_eq!(machines.len(), 2, "the MacBook and the Studio");
    turned(&mut c.w, &machines[0], false);
    c.w.ok(World::agent(&by), hands_off(&by, &launch, &role, "While one is on", None, None));
    turned(&mut c.w, &machines[1], false);
    let before = threads(&c.w);
    let refused = c.w.refused(World::agent(&by), hands_off(&by, &launch, &role, "With none on", None, None));
    assert!(off(&refused), "{refused:?}");
    assert_eq!(threads(&c.w), before, "nothing started");
}

/// A thread moved out of a project that offers the MacBook's place alone, into
/// one that offers the Studio's or none of its own, may run on the Studio, which
/// it could not before though that one reached it all along: it is weighed as
/// one brought another machine, let in at the MacBook's place or nowhere yet. So
/// is one let in there whose project offers a place on no machine too (`beside`):
/// it was kept to the MacBook all the same. Moved the other way, it is brought
/// none.
#[test]
fn a_move_to_a_project_that_offers_another_machine_is_walled() {
    for (to_the_studio, let_in, beside) in [(false, false, false), (false, true, false), (true, false, false), (true, true, false), (false, true, true), (true, true, true)] {
        let what = format!("offers the Studio's {to_the_studio}, let in {let_in}, beside one on no machine {beside}");
        let mut c = cloud(None);
        let studio = pair(&mut c.w, "Studio", 2);
        let (ours, theirs) = (c.place.clone(), place_of(&c.w, &studio));
        let (shop, office) = (c.w.project("Shop"), c.w.project("Office"));
        let reader = c.w.role("Reader", |r| r.reads_only = true);
        let working = c.w.role("Working", |_| ());
        let mut reads = new_thread(None, "Reading");
        reads.role = Some(reader);
        reads.target = Some(ExecTarget::SandboxAuto);
        let reading: ThreadId = made(&c.w.ok(World::agent(&c.cloud), Command::ThreadCreate(reads)));
        let mut of = |project: &ProjectId, title: &str, place: Option<&PlaceId>| -> ThreadId {
            let hive = c.w.hive(project);
            let mut thread = new_thread(Some(project), title);
            thread.role = Some(working.clone());
            thread.place = place.cloned();
            made(&c.w.ok(World::agent(&hive), Command::ThreadCreate(thread)))
        };
        let moved = of(&shop, "Moved", let_in.then_some(&ours));
        let back = of(&office, "Back", None);
        let mut shops = vec![ours.clone()];
        if beside {
            shops.push(no_machines(&mut c.w));
        }
        offers(&mut c.w, &shop, &shops);
        if to_the_studio {
            offers(&mut c.w, &office, &[theirs]);
        }
        let stood = row(&c.w, &moved);
        assert_eq!((&stood.place, &stood.target), (&let_in.then_some(ours), &None), "{what}: the premise");
        let refused = c.w.refused(World::agent(&reading), moved_into(&moved, &office));
        assert!(refused.to_string().contains("only reads"), "{what}: {refused}");
        assert_eq!(row(&c.w, &moved), stood, "{what}: nothing changed");
        if to_the_studio {
            // Let in at the MacBook's place, it may still run there too.
            let may_take = if let_in { vec![c.mac.clone(), studio.clone()] } else { vec![studio.clone()] };
            may_take.iter().for_each(|machine| turned(&mut c.w, machine, false));
            let refused = c.w.refused(World::agent(&c.cloud), moved_into(&moved, &office));
            assert!(off(&refused), "{what}: {refused}");
            assert_eq!(row(&c.w, &moved), stood, "{what}: nothing changed");
            may_take.iter().for_each(|machine| turned(&mut c.w, machine, true));
        }
        asks_first(&mut c.w, AsksFirst::Everything);
        let ask = raised(&c.w.ok(World::agent(&c.cloud), moved_into(&moved, &office)));
        assert_eq!(row(&c.w, &moved), stood, "{what}: nothing before his yes");
        c.w.ok(c.w.member(), answer(&ask, AnswerValue::Yes));
        let after = row(&c.w, &moved);
        assert_eq!((after.project, after.placed_by), (Some(office), Some(World::agent(&c.cloud))), "{what}");
        if !to_the_studio {
            let before = asks(&c.w);
            c.w.ok(World::agent(&reading), moved_into(&back, &shop));
            assert_eq!((row(&c.w, &back).project, asks(&c.w)), (Some(shop), before), "{what}: back, unasked");
        }
    }
}

/// What brings a helper a machine it could not run on when the thread it is
/// under moves, though that one stays in the cloud itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Brings {
    /// It is pinned to a place that reaches the first project alone: let go
    /// of, it runs wherever the hub sends it.
    Unpinned,
    /// Nothing names its machine, and one that kept to the projects it is in
    /// reaches the thread over it too now.
    Reached,
    /// The same, that machine named by its project.
    Named,
}

const BRINGS: [Brings; 3] = [Brings::Unpinned, Brings::Reached, Brings::Named];

/// A thread in the cloud with a helper it started, and the project it is
/// moved into.
struct Under {
    c: Cloud,
    /// A thread in the cloud that only reads.
    reading: ThreadId,
    parent: ThreadId,
    helper: ThreadId,
    to: ProjectId,
}

impl Under {
    fn new(brings: Brings) -> Under {
        Under::with(brings, false)
    }

    /// [`Under::new`], the parent set to run in the machine's Isolated VM
    /// where `in_vm`, not in the cloud.
    fn with(brings: Brings, in_vm: bool) -> Under {
        let mut c = cloud(None);
        has_vm(&mut c.w, &c.mac);
        let (shop, office, away) = (c.w.project("Shop"), c.w.project("Office"), c.w.project("Away"));
        let place = c.place.clone();
        let reader = c.w.role("Reader", |r| r.reads_only = true);
        let working = c.w.role("Working", |_| ());
        let hive = c.w.hive(&shop);
        let mut made_by = |by: &ThreadId, project: Option<&ProjectId>, title: &str, role: &RoleId, target: Option<ExecTarget>, helps: bool| -> ThreadId {
            let mut thread = new_thread(project, title);
            thread.role = Some(role.clone());
            thread.target = target;
            thread.parent = helps.then(|| ThreadParent { thread: by.clone(), parent_as: ParentAs::Helper });
            made(&c.w.ok(World::agent(by), Command::ThreadCreate(thread)))
        };
        let reading = made_by(&c.cloud, None, "Reading", &reader, Some(ExecTarget::SandboxAuto), false);
        let parent = made_by(&hive, Some(&shop), "The parent", &working, Some(ExecTarget::SandboxAuto), false);
        let helper = made_by(&parent, Some(&shop), "Its own helper", &working, None, true);
        if in_vm {
            let vm = Some(vm_of(&c.mac));
            c.w.ok(c.w.member(), set_target(&parent, vm));
        }
        if brings == Brings::Unpinned {
            let studio = pair(&mut c.w, "Studio", 2);
            let theirs = place_of(&c.w, &studio);
            reaches(&mut c.w, &theirs, ProjectReach::Only { projects: vec![shop] }, false);
            c.w.ok(c.w.member(), pin(&helper, &theirs));
        } else {
            c.w.ok(c.w.member(), moved_into(&parent, &away));
            reaches(&mut c.w, &place, ProjectReach::Only { projects: vec![shop.clone(), office.clone()] }, false);
            if brings == Brings::Named {
                let mac = c.mac.clone();
                c.w.ok(c.w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: shop, target: Some(on(&mac)) }));
            }
        }
        Under { c, reading, parent, helper, to: office }
    }

    fn both(&self) -> [Thread; 2] {
        [row(&self.c.w, &self.parent), row(&self.c.w, &self.helper)]
    }

    fn moves(&self) -> Command {
        moved_into(&self.parent, &self.to)
    }

    /// `thread` runs a turn on the machine, in its Isolated VM or not, and it
    /// is over where `ends`; the machine reaches the threads outside projects
    /// from now.
    fn ran(&mut self, thread: &ThreadId, in_vm: bool, ends: bool) {
        self.widened();
        ran_on(&mut self.c.w, thread, &self.c.mac, in_vm, ends);
    }

    /// The machine reaches the threads outside projects too.
    fn widened(&mut self) {
        let place = self.c.place.clone();
        let projects = self.c.w.store.find::<Place>(place.as_str()).unwrap().unwrap().reach.projects;
        reaches(&mut self.c.w, &place, projects, true);
    }
}

/// `thread`, set to run on `node`, runs a turn there, in its Isolated VM or
/// not, and it is over where `ends`.
fn ran_on(w: &mut World, thread: &ThreadId, node: &NodeId, in_vm: bool, ends: bool) {
    w.ok(w.member(), set_target(thread, Some(if in_vm { vm_of(node) } else { on(node) })));
    wanted(w, thread);
    said(w, thread, |start| TurnStart { node: Some(node.clone()), in_vm, ..start });
    if ends {
        w.hub(Command::HubTurnEnded(OnThread { thread: thread.clone() })).unwrap();
    }
}

/// A turn of `thread`'s let in, not placed yet.
fn wanted(w: &mut World, thread: &ThreadId) {
    w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
}

/// Where the hub says it placed the turn `thread` has.
fn said(w: &mut World, thread: &ThreadId, placed: impl FnOnce(TurnStart) -> TurnStart) {
    let turn = row(w, thread).turn.expect("a turn");
    let start = TurnStart { thread: thread.clone(), turn, node: None, harness: None, model: None, after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false, node_begun: false };
    w.hub(Command::HubTurnStarted(placed(start))).unwrap();
}

fn vm_of(node: &NodeId) -> ExecTarget {
    format!("vm:{node}").parse().unwrap()
}

/// `node` says it can run Isolated VMs.
fn has_vm(w: &mut World, node: &NodeId) {
    let report = pill_proto::vm::VmReport { available: true, reason: None, driver: VmDriverKind::VirtualizationFramework, settings: pill_proto::vm::VmSettings::default(), active: Vec::new() };
    w.hub(Command::HubNodeVmReported(NodeVmReported { node: node.clone(), report })).unwrap();
}

/// How a thread is held to the machine's Isolated VM.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Held {
    /// Set to run in it.
    Set,
    /// Its turn runs in it, though it was set to run on the machine since: the
    /// machine is its own by its row.
    Runs,
    /// Its last turn ran in it, and it was set to run on the machine since.
    Left,
    /// It helps a thread set to run in it, whose harness runs it: its own row
    /// names the machine, and says nothing of the VM.
    Helps,
}

/// A thread that runs beside one it helps, on the machine by its own row, and
/// that one set to run in the machine's Isolated VM since.
fn helps_one_in_a_vm(u: &mut Under) -> ThreadId {
    let mac = u.c.mac.clone();
    let top = u.c.w.thread(None, "Whom it helps");
    u.ran(&top, false, false);
    let task = |id: Option<ThreadId>| Command::HubHelperWanted(HelperWanted { id, parent: top.clone(), title: "Helps".into(), role: None, role_name: None, harness: None, model: None, item: None, no_queue: false, wait_mode: None, caller_in_vm: None, caller_node: None });
    u.c.w.hub(task(None)).unwrap();
    let helps = u.c.w.store.all::<Thread>().unwrap().into_iter().find(|t| t.title == "Helps").expect("the helper").id;
    u.c.w.hub(Command::HubTurnEnded(OnThread { thread: helps.clone() })).unwrap();
    u.ran(&helps, false, true);
    u.c.w.hub(task(Some(helps.clone()))).unwrap();
    u.c.w.ok(u.c.w.member(), set_target(&top, Some(vm_of(&mac))));
    let own = row(&u.c.w, &helps);
    assert_eq!((own.node.as_ref(), own.target), (Some(&mac), Some(on(&mac))), "the premise: its own row names the machine");
    helps
}

/// A thread held to an Isolated VM frees no helper onto a machine by moving
/// the thread over it, which stays in the VM itself: the VM's own machine
/// neither, which its own row names once it is set to run there. The member
/// is asked nothing where approvals ask everything. So too one held there by
/// the thread it helps alone. One whose last turn ran on the machine itself
/// moves it.
#[test]
fn a_thread_held_to_a_vm_frees_no_helper_onto_its_machine() {
    for brings in BRINGS {
        for held in [Held::Set, Held::Runs, Held::Left, Held::Helps] {
            let mut u = Under::with(brings, true);
            let (mut by, mac) = (u.c.cloud.clone(), u.c.mac.clone());
            match held {
                Held::Set => {
                    u.widened();
                    u.c.w.ok(u.c.w.member(), set_target(&by, Some(vm_of(&mac))));
                }
                Held::Runs | Held::Left => {
                    u.ran(&by, true, held == Held::Left);
                    u.c.w.ok(u.c.w.member(), set_target(&by, Some(on(&mac))));
                }
                Held::Helps => by = helps_one_in_a_vm(&mut u),
            }
            let caller = row(&u.c.w, &by);
            assert_eq!((caller.turn_in_vm, caller.turn_placed_in_vm.is_some()), (held == Held::Runs, matches!(held, Held::Runs | Held::Left)), "{brings:?}, {held:?}: the premise");
            let helps = pill_record::helps_in_vm(&u.c.w.store, &caller).unwrap();
            assert_eq!(helps != pill_record::HelpsInVm::No, held == Held::Helps, "{brings:?}, {held:?}: the premise: {helps:?}");
            for everything in [AsksFirst::Nothing, AsksFirst::Everything] {
                asks_first(&mut u.c.w, everything);
                let before = (u.both(), asks(&u.c.w));
                for enabled in [true, false] {
                    turned(&mut u.c.w, &mac, enabled);
                    let refused = u.c.w.refused(World::agent(&by), u.moves());
                    let why = if held == Held::Left { "last turn ran in its Isolated VM" } else { pill_proto::targets::VM_CONFINED };
                    assert!(matches!(&refused, Rejected::NotAllowed { reason } if reason.contains(why)), "{brings:?}, {held:?}, {everything:?}: {refused:?}");
                    assert_eq!((u.both(), asks(&u.c.w)), before, "{brings:?}, {held:?}, {everything:?}: nothing changed nor asked");
                }
            }
        }
        let mut u = Under::with(brings, true);
        let cloud = u.c.cloud.clone();
        u.ran(&cloud, false, true);
        u.c.w.ok(World::agent(&cloud), u.moves());
        assert_eq!(row(&u.c.w, &u.helper).placed_by, Some(World::agent(&cloud)), "{brings:?}: from the machine itself");
    }
}

/// A caller on the machine a helper comes to is held to the walls too, where
/// the move takes that helper off another one it was pinned to: one that only
/// reads brings none home so, and approvals that ask everything ask first. Any
/// other brings it, its own machine's remote commands off or not. A helper no
/// machine was named for, or whose own was this one, comes from nowhere else:
/// nothing is asked.
#[test]
fn a_helper_brought_off_another_machine_onto_the_callers_own_is_walled() {
    for brings in BRINGS {
        let off_another = brings == Brings::Unpinned;
        let mut u = Under::new(brings);
        let reading = u.reading.clone();
        u.ran(&reading, false, true);
        let before = u.both();
        if off_another {
            let refused = u.c.w.refused(World::agent(&reading), u.moves());
            assert!(refused.to_string().contains("only reads"), "{brings:?}: {refused}");
            assert_eq!(u.both(), before, "{brings:?}: nothing changed");
        } else {
            u.c.w.ok(World::agent(&reading), u.moves());
        }

        let mut u = Under::new(brings);
        let (cloud, mac) = (u.c.cloud.clone(), u.c.mac.clone());
        u.ran(&cloud, false, true);
        turned(&mut u.c.w, &mac, false);
        u.c.w.ok(World::agent(&cloud), u.moves());
        assert_eq!(row(&u.c.w, &u.helper).placed_by, Some(World::agent(&cloud)), "{brings:?}: on its mover's word");

        let mut u = Under::new(brings);
        let cloud = u.c.cloud.clone();
        u.ran(&cloud, false, true);
        asks_first(&mut u.c.w, AsksFirst::Everything);
        let (before, asked) = (u.both(), asks(&u.c.w));
        let applied = u.c.w.ok(World::agent(&cloud), u.moves());
        if off_another {
            let ask = raised(&applied);
            assert!(ask.title.contains("Its own helper"), "{ask:?}");
            assert_eq!(u.both(), before, "nothing before his yes");
            u.c.w.ok(u.c.w.member(), answer(&ask, AnswerValue::Yes));
        } else {
            assert_eq!(asks(&u.c.w), asked, "{brings:?}: nothing asked");
        }
        assert_eq!(row(&u.c.w, &u.parent).project, Some(u.to.clone()), "{brings:?}");
    }
}

/// A title is one line of the ask, whatever it holds: a line break in it, or
/// a character that hides or reorders words, adds no line and hides none.
#[test]
fn everything_a_helpers_title_adds_no_line_to_the_ask() {
    for breaks in ["\n", "\r\n", "\u{2028}", "\u{85}", "\u{202E}\n\u{200B}"] {
        let forged = format!("Notes: stays in its sandbox{breaks}Its own helper: on the Studio, directly");
        let mut u = Under::new(Brings::Reached);
        let over = row(&u.c.w, &u.helper);
        let mut second = new_thread(over.project.as_ref(), &forged);
        second.role = over.role;
        second.parent = Some(ThreadParent { thread: u.helper.clone(), parent_as: ParentAs::Helper });
        u.c.w.ok(World::agent(&u.helper), Command::ThreadCreate(second));
        asks_first(&mut u.c.w, AsksFirst::Everything);
        let ask = raised(&u.c.w.ok(World::agent(&u.c.cloud), u.moves()));
        let PartSpec::Change { after, .. } = &ask.parts[0].spec else { panic!("{ask:?}") };
        let lines: Vec<&str> = after.split(['\n', '\r', '\u{85}', '\u{2028}']).collect();
        assert_eq!(lines.len(), 2, "{breaks:?}: one line a helper: {after:?}");
        assert!(lines.iter().any(|line| line.starts_with("Notes: stays in its sandbox Its own helper: on the Studio, directly: on ")), "{breaks:?}: {after:?}");
    }
}

/// The one helper a move brings a machine, across a sealed wall from the
/// thread that asks: neither its title nor where it runs now is told.
#[test]
fn everything_a_helper_the_asker_does_not_see_is_not_told_of() {
    let mut u = Under::new(Brings::Reached);
    let shop = row(&u.c.w, &u.helper).project.expect("its project");
    let vault: CompartmentId = made(&u.c.w.ok(u.c.w.member(), serde_json::from_value(serde_json::json!({ "name": "compartment.create", "args": { "name": "Clients", "sealed": true } })).unwrap()));
    u.c.w.ok(u.c.w.member(), serde_json::from_value(serde_json::json!({ "name": "project.set_compartment", "args": { "project": shop, "compartment": vault } })).unwrap());
    asks_first(&mut u.c.w, AsksFirst::Everything);
    let ask = raised(&u.c.w.ok(World::agent(&u.c.cloud), u.moves()));
    assert!(ask.title.contains("a thread under it") && !serde_json::to_string(&ask).unwrap().contains("Its own helper"), "{ask:?}");
    let PartSpec::Change { before, .. } = &ask.parts[0].spec else { panic!("{ask:?}") };
    assert_eq!(before, "Where it runs now", "{ask:?}");
}

/// The machine a thread runs on, kept for other work since: an ask to move a
/// thread off it, or onto it, names it to the one that asks only while no
/// sealed wall is between them.
#[test]
fn everything_the_askers_own_machine_is_not_named_across_a_sealed_wall() {
    for sealed in [false, true] {
        let mut b = Beside::new();
        let (mac, studio) = (b.mac.clone(), b.studio.clone());
        let (place, theirs) = (place_of(&b.w, &mac), place_of(&b.w, &studio));
        let (office, books) = (b.w.project("Office"), b.w.project("Books"));
        if sealed {
            let vault: CompartmentId = made(&b.w.ok(b.w.member(), serde_json::from_value(serde_json::json!({ "name": "compartment.create", "args": { "name": "Clients", "sealed": true } })).unwrap()));
            b.w.ok(b.w.member(), serde_json::from_value(serde_json::json!({ "name": "project.set_compartment", "args": { "project": books, "compartment": vault } })).unwrap());
        }
        b.w.ok(b.w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: office.clone(), target: Some(on(&mac)) }));
        let pinned: ThreadId = made(&b.w.ok(World::agent(&b.here), create("Notes", None)));
        b.w.ok(b.w.member(), pin(&pinned, &theirs));
        reaches(&mut b.w, &place, ProjectReach::Only { projects: vec![office.clone(), books] }, false);
        asks_first(&mut b.w, AsksFirst::Everything);

        for (what, command) in [("off it", set_target(&b.helper, Some(on(&studio)))), ("onto it", moved_into(&pinned, &office))] {
            let ask = raised(&b.w.ok(World::agent(&b.here), command));
            let PartSpec::Change { before, after, .. } = &ask.parts[0].spec else { panic!("{ask:?}") };
            let expected = match (what, sealed) {
                ("off it", false) => ("Move Under it to Studio", "MacBook Pro, directly", "On Studio, directly"),
                ("off it", true) => ("Move Under it to Studio", "Where it runs now", "On Studio, directly"),
                (_, false) => ("Move Notes to MacBook Pro", before.as_str(), "On MacBook Pro, directly"),
                (_, true) => ("Move Notes to one of your machines", before.as_str(), "On one of your machines, directly"),
            };
            assert_eq!((ask.title.as_str(), before.as_str(), after.as_str()), expected, "{what}, sealed {sealed}");
            assert_eq!(serde_json::to_string(&ask).unwrap().contains("MacBook"), !sealed, "{what}, sealed {sealed}: {ask:?}");
        }
    }
}

/// A thread moved into another project takes the walls of its helpers with
/// it: one that only reads moves none whose helper would come to a machine it
/// could not run on, and none goes where that machine takes no work from
/// other places. Any other moves it, and the helper is there on its word.
#[test]
fn a_thread_moved_is_held_to_where_its_helpers_run_then() {
    for brings in BRINGS {
        let mut u = Under::new(brings);
        let before = u.both();
        assert_ne!(before[1].placed_by, Some(World::agent(&u.c.cloud)), "{brings:?}: the premise");
        let refused = u.c.w.refused(World::agent(&u.reading), u.moves());
        assert!(refused.to_string().contains("only reads"), "{brings:?}: {refused}");
        assert_eq!(u.both(), before, "{brings:?}: nothing changed");

        let mac = u.c.mac.clone();
        turned(&mut u.c.w, &mac, false);
        let refused = u.c.w.refused(World::agent(&u.c.cloud), u.moves());
        assert!(off(&refused), "{brings:?}: {refused}");
        // One it does not reach itself is not named to it.
        assert_eq!(refused.to_string().contains("MacBook"), brings == Brings::Unpinned, "{brings:?}: {refused}");
        assert_eq!(u.both(), before, "{brings:?}: nothing changed");

        turned(&mut u.c.w, &mac, true);
        u.c.w.ok(World::agent(&u.c.cloud), u.moves());
        let [parent, helper] = u.both();
        assert_eq!((parent.project, &helper.project), (Some(u.to.clone()), &before[1].project), "{brings:?}");
        assert_eq!((helper.pinned_place, helper.placed_by), (None, Some(World::agent(&u.c.cloud))), "{brings:?}: on its mover's word");
    }
}

/// The same move where approvals ask everything is asked of the member first,
/// the helper named, and done on his yes.
#[test]
fn everything_a_move_that_brings_a_helper_a_machine_is_asked_first() {
    for brings in BRINGS {
        let mut u = Under::new(brings);
        asks_first(&mut u.c.w, AsksFirst::Everything);
        let before = u.both();
        let ask = raised(&u.c.w.ok(World::agent(&u.c.cloud), u.moves()));
        assert!(ask.title.contains("The parent") && ask.title.contains("Its own helper"), "{brings:?}: {ask:?}");
        assert!(!serde_json::to_string(&ask).unwrap().contains("Studio"), "{brings:?}: {ask:?}");
        assert_eq!(u.both(), before, "{brings:?}: nothing before his yes");
        u.c.w.ok(u.c.w.member(), answer(&ask, AnswerValue::Yes));
        let [parent, helper] = u.both();
        assert_eq!((parent.project, helper.placed_by), (Some(u.to.clone()), Some(World::agent(&u.c.cloud))), "{brings:?}");
    }
}

/// With more than one under it, a helper's helper too, the ask says each and
/// where; a machine paused counts as one running.
#[test]
fn everything_a_move_says_each_helper_it_brings_a_machine() {
    let mut u = Under::new(Brings::Reached);
    let over = row(&u.c.w, &u.helper);
    let mut deeper = new_thread(over.project.as_ref(), "Under the helper");
    deeper.role = over.role;
    deeper.parent = Some(ThreadParent { thread: u.helper.clone(), parent_as: ParentAs::Helper });
    let deeper: ThreadId = made(&u.c.w.ok(World::agent(&u.helper), Command::ThreadCreate(deeper)));
    let mac = u.c.mac.clone();
    u.c.w.ok(u.c.w.member(), Command::NodePause(OnNode { node: mac }));
    asks_first(&mut u.c.w, AsksFirst::Everything);
    let ask = raised(&u.c.w.ok(World::agent(&u.c.cloud), u.moves()));
    assert!(ask.title.contains("2 threads under it"), "{ask:?}");
    let PartSpec::Change { after, .. } = &ask.parts[0].spec else { panic!("{ask:?}") };
    for named in ["Its own helper: on ", "Under the helper: on "] {
        assert!(after.contains(named), "{after}");
    }
    u.c.w.ok(u.c.w.member(), answer(&ask, AnswerValue::Yes));
    assert_eq!(row(&u.c.w, &deeper).placed_by, Some(World::agent(&u.c.cloud)));
}

/// What a move brings no helper is held to nothing: the member's own move,
/// one whose helpers go on where they were, and one whose only helper is
/// archived by hand. None of those helpers is on another's word for it.
#[test]
fn a_move_that_brings_its_helpers_no_machine_is_as_before() {
    for brings in BRINGS {
        let mut u = Under::new(brings);
        let word = row(&u.c.w, &u.helper).placed_by;
        u.c.w.ok(u.c.w.member(), u.moves());
        assert_eq!(row(&u.c.w, &u.helper).placed_by, word, "{brings:?}: the member's move");

        let mut u = Under::new(brings);
        u.c.w.ok(u.c.w.member(), Command::ThreadArchive(OnThread { thread: u.helper.clone() }));
        let word = row(&u.c.w, &u.helper).placed_by;
        u.c.w.ok(World::agent(&u.reading), u.moves());
        assert_eq!((row(&u.c.w, &u.parent).project, row(&u.c.w, &u.helper).placed_by), (Some(u.to.clone()), word), "{brings:?}: archived");
    }
    let mut u = Under::new(Brings::Reached);
    let elsewhere = u.c.w.project("Elsewhere");
    asks_first(&mut u.c.w, AsksFirst::Everything);
    let (before, asked) = (row(&u.c.w, &u.helper), asks(&u.c.w));
    u.c.w.ok(World::agent(&u.reading), moved_into(&u.parent, &elsewhere));
    assert_eq!((row(&u.c.w, &u.parent).project, row(&u.c.w, &u.helper), asks(&u.c.w)), (Some(elsewhere), before, asked), "no machine reaches it there either");
}

/// A discussion whose Hive only a machine paused or off could run is asked
/// about, and refused with its remote commands off, as while it runs; any
/// other is opened, and waits.
#[test]
fn everything_a_discussion_bound_for_a_machine_paused_or_off_is_asked_first() {
    for n in 0..2 {
        for named in [false, true] {
            let mut c = cloud(Some("Launch"));
            let office = c.w.project("Office");
            let mac = c.mac.clone();
            let (what, rest) = resting(&mac)[n].clone();
            if named {
                c.w.ok(c.w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: office.clone(), target: Some(on(&mac)) }));
            }
            c.w.ok(c.w.member(), rest);
            let open = |title: &str| Command::DiscussionCreate(DiscussionCreate { project: office.clone(), title: title.into(), first_message: "What about the desks?".into(), mentions: Vec::new(), from_thread: None });
            let before = threads(&c.w);
            c.w.ok(World::agent(&c.cloud), open("Waits for it"));
            assert_eq!(threads(&c.w), before + 1, "{what}, named {named}: opened");
            asks_first(&mut c.w, AsksFirst::Everything);
            let ask = raised(&c.w.ok(World::agent(&c.cloud), open("Desks")));
            assert_eq!(threads(&c.w), before + 1, "{what}, named {named}: nothing before his yes");
            c.w.ok(c.w.member(), answer(&ask, AnswerValue::Yes));
            assert_eq!(threads(&c.w), before + 2, "{what}, named {named}");
            turned(&mut c.w, &mac, false);
            let refused = c.w.refused(World::agent(&c.cloud), open("Refused"));
            assert!(off(&refused), "{what}, named {named}: {refused}");
            assert_eq!(threads(&c.w), before + 2, "{what}, named {named}");
        }
    }
}

/// A place that does not reach a thread is refused as that, whatever its role
/// may use: the role's refusal would name the place.
#[test]
fn a_place_out_of_reach_is_refused_before_the_role_is_asked() {
    let mut c = cloud(None);
    let place = c.place.clone();
    let studio = pair(&mut c.w, "Studio", 2);
    let theirs = place_of(&c.w, &studio);
    let kept = c.w.role("Kept to the Studio", |r| r.may_use.places = vec![theirs]);
    let mut thread = new_thread(None, "Kept");
    thread.role = Some(kept);
    let thread: ThreadId = made(&c.w.ok(World::agent(&c.cloud), Command::ThreadCreate(thread)));
    let refused = c.w.refused(c.w.member(), pin(&thread, &place));
    assert!(refused.to_string().contains("may not use"), "the premise: {refused}");
    reaches(&mut c.w, &place, ProjectReach::None, false);
    for way in [pin(&thread, &place), hand_off(&thread, &place)] {
        let refused = c.w.refused(c.w.member(), way);
        assert!(refused.to_string().contains("does not reach this thread"), "{refused}");
    }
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
    c.w.hub(Command::HubNodeReported(NodeReported { node: mac.clone(), os: "Ubuntu 24.04".into(), sandbox: Some(provider), capacity: None, threads_dir: None, home: None })).unwrap();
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
