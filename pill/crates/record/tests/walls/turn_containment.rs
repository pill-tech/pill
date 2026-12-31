//! How strictly a thread is kept follows the turn that runs, whatever its
//! target became since: a turn in an Isolated VM is held there to its end
//! (and past it, while its harness still works there), a first turn placed
//! in a cloud sandbox as its target was changed is held as in one, and so is
//! a row that says only half of it. A helper is held beside whom it helps.
//!
//! Run with `cargo test -p pill-record --test walls turn_containment::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::targets::VM_CONFINED;
use pill_proto::*;
use pill_record::{Kept, RecordStore};

struct Lab {
    w: World,
    mac: NodeId,
    provider: SandboxProviderId,
}

fn lab() -> Lab {
    lab_in(World::new())
}

/// [`lab`], its record in a file of its own, for a row written there as an
/// older hub left it ([`unsay`]).
fn lab_on_disk(name: &str) -> (Lab, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("pill-turn-containment-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    (lab_in(World::with(pill_record::SqliteStore::open(&path).unwrap())), path)
}

/// `fields` taken off `thread`'s row, as a hub from before they were kept
/// left it.
fn unsay(path: &std::path::Path, thread: &ThreadId, fields: &[&str]) {
    let raw = rusqlite::Connection::open(path).unwrap();
    for field in fields {
        let written = raw.execute(&format!("UPDATE r_thread SET body = json_remove(body, '$.{field}') WHERE id = ?1"), [thread.as_str()]).unwrap();
        assert_eq!(written, 1);
    }
}

fn lab_in(mut w: World) -> Lab {
    let mac: NodeId = made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: "MacBook Pro".into(), public_key: format!("sha256:{}", "01".repeat(32)) })));
    let report = pill_proto::vm::VmReport { available: true, reason: None, driver: pill_proto::vm::VmDriverKind::VirtualizationFramework, settings: pill_proto::vm::VmSettings::default(), active: Vec::new() };
    w.hub(Command::HubNodeVmReported(NodeVmReported { node: mac.clone(), report })).unwrap();
    w.ok(
        w.member(),
        Command::SandboxProviderAdd(SandboxProviderAdd {
            kind: SandboxKind::Custom,
            plugin: "/opt/pill-sandbox-lab".into(),
            name: Some("Lab".into()),
            credential: None,
            fields: Some(SandboxFields::default()),
            capabilities: Some(SandboxCapabilities { endpoint: true, resume: true, isolated: true, closed_inbound: None, endpoint_revoke: false, ..Default::default() }),
            key: None,
            setup_url: None,
            tier: None,
            use_for_heavy_jobs: false,
        }),
    );
    let provider = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers[0].id.clone();
    Lab { w, mac, provider }
}

impl Lab {
    fn on(&self) -> ExecTarget {
        ExecTarget::Node { node: self.mac.clone() }
    }

    fn vm(&self) -> ExecTarget {
        ExecTarget::Vm { node: self.mac.clone() }
    }

    fn thread(&mut self, target: Option<ExecTarget>) -> ThreadId {
        let thread = self.w.thread(None, "Print quotes");
        if target.is_some() {
            self.set(&thread, target);
        }
        thread
    }

    fn set(&mut self, thread: &ThreadId, target: Option<ExecTarget>) {
        self.w.ok(self.w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: thread.clone(), target, continue_with: None }));
    }

    fn row(&self, thread: &ThreadId) -> Thread {
        self.w.store.find::<Thread>(thread.as_str()).unwrap().unwrap()
    }

    fn kept(&self, thread: &ThreadId) -> Option<Kept> {
        self.w.store.thread_kept(&self.row(thread)).unwrap()
    }

    fn with_helped(&self, thread: &ThreadId) -> Option<Kept> {
        self.w.store.thread_kept_with_helped(&self.row(thread)).unwrap()
    }

    fn wanted(&mut self, thread: &ThreadId) {
        self.w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: true, move_up_only_if_queued: false })).unwrap();
        assert_eq!(self.row(thread).state, ThreadState::Running, "the premise: its turn is let in");
    }

    fn start(&self, thread: &ThreadId) -> TurnStart {
        let turn = self.row(thread).turn.expect("a turn, running");
        TurnStart { thread: thread.clone(), turn, node: None, harness: None, model: None, after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false, node_begun: false }
    }

    /// The hub says the running turn is on the machine, in its VM or not.
    fn on_mac(&mut self, thread: &ThreadId, in_vm: bool) {
        self.on_node(thread, &self.mac.clone(), in_vm);
    }

    fn on_node(&mut self, thread: &ThreadId, node: &NodeId, in_vm: bool) {
        let start = TurnStart { node: Some(node.clone()), in_vm, ..self.start(thread) };
        self.w.hub(Command::HubTurnStarted(start)).unwrap();
    }

    /// A second machine, which takes remote commands.
    fn studio(&mut self) -> NodeId {
        let studio: NodeId = made(&self.w.ok(self.w.member(), Command::NodePair(NodePair { id: None, name: "Studio".into(), public_key: format!("sha256:{}", "02".repeat(32)) })));
        for node in [&studio, &self.mac.clone()] {
            self.w.ok(self.w.member(), Command::NodeRemoteCommandsConfigure(NodeRemoteCommandsConfigure { node: node.clone(), enabled: true }));
        }
        studio
    }

    /// `thread`'s turn run in the machine's VM and over, the thread set to run
    /// on `then` since: left in the VM.
    fn leaves_in_vm(&mut self, thread: &ThreadId, then: &NodeId) {
        self.set(thread, Some(self.vm()));
        self.wanted(thread);
        self.on_mac(thread, true);
        self.ends(thread);
        self.set(thread, Some(ExecTarget::Node { node: then.clone() }));
        let row = self.row(thread);
        assert!(!row.turn_in_vm && !row.holds_work && row.turn_placed_in_vm.is_some(), "the premise: only where it was last placed says the VM: {row:?}");
    }

    /// `job` started by `by`: taken, or asked of someone.
    fn goes_ahead(&mut self, by: Actor, job: Command, what: &str) {
        let said = self.w.send(by, job);
        assert!(matches!(said.as_ref().map(|a| &a.output), Ok(Output::Created { .. } | Output::Raised { .. })), "{what}: {said:?}");
    }

    fn not_allowed(&mut self, by: Actor, command: Command, what: &str) -> String {
        match self.w.refused(by, command) {
            Rejected::NotAllowed { reason } => reason,
            other => panic!("{what}: {other:?}"),
        }
    }

    /// The hub says the running turn is in the lab's cloud sandbox.
    fn in_sandbox(&mut self, thread: &ThreadId) {
        let start = TurnStart { sandbox_provider: Some(self.provider.clone()), ..self.start(thread) };
        self.w.hub(Command::HubTurnStarted(start)).unwrap();
    }

    fn begun(&mut self, thread: &ThreadId, in_vm: bool) {
        let begun = TurnBegun { thread: thread.clone(), person_waiting: false, node: Some(self.mac.clone()), sandbox_provider: None, sandbox_workspace: None, in_vm };
        self.w.hub(Command::HubTurnBegun(begun)).unwrap();
        assert_eq!(self.row(thread).state, ThreadState::Running, "the premise: let in");
    }

    fn ends(&mut self, thread: &ThreadId) {
        self.w.hub(Command::HubTurnEnded(OnThread { thread: thread.clone() })).unwrap();
    }

    fn works(&mut self, thread: &ThreadId, holds_work: bool, sandbox_provider: Option<SandboxProviderId>) {
        self.w.hub(Command::HubThreadHoldsWork(ThreadHoldsWork { thread: thread.clone(), holds_work, drains: false, sandbox_provider, sandbox_workspace: None })).unwrap();
    }

    /// `helper`, idle, given a later task by `parent`'s harness.
    fn asks_again(&mut self, parent: &ThreadId, helper: &ThreadId) {
        let wanted = HelperWanted { id: Some(helper.clone()), parent: parent.clone(), title: "Helps".into(), role: None, role_name: None, harness: None, model: None, item: None, no_queue: false, wait_mode: None, caller_in_vm: None, caller_node: None };
        self.w.ok(Actor::Hub, Command::HubHelperWanted(wanted));
    }

    /// `thread`'s turn on the machine itself, and over.
    fn runs_on_mac(&mut self, thread: &ThreadId) {
        self.set(thread, Some(self.on()));
        self.wanted(thread);
        self.on_mac(thread, false);
        self.ends(thread);
    }

    /// A helper of `parent`'s, started while that one ran on the machine, whose
    /// own turns the hub placed there too: at rest, as is `parent`.
    fn bare_helper_of(&mut self, parent: &ThreadId) -> ThreadId {
        self.set(parent, Some(self.on()));
        self.wanted(parent);
        self.on_mac(parent, false);
        let helps = self.helper_of(parent);
        self.ends(&helps);
        self.ends(parent);
        self.runs_on_mac(&helps);
        let row = self.row(&helps);
        assert!(row.node.as_ref() == Some(&self.mac) && row.turn_node == row.node && row.target == Some(self.on()), "the premise: a helper of the machine's own: {row:?}");
        helps
    }

    /// `parent`'s turn, in the machine's VM.
    fn in_the_vm(&mut self, parent: &ThreadId) {
        self.set(parent, Some(self.vm()));
        self.wanted(parent);
        self.on_mac(parent, true);
    }

    /// `helps`' own row names the machine, and the hub placed it nowhere; that
    /// the parent that gave it its task was in a VM is `marked` on it, or was
    /// not yet, and only whom it helps says so.
    fn names_the_machine(&self, helps: &ThreadId, marked: bool) {
        let row = self.row(helps);
        let own = !row.turn_in_vm && row.target == Some(self.on()) && row.node.as_ref() == Some(&self.mac) && row.turn_node.is_none();
        assert!(own && row.turn_placed_in_vm.is_some() == marked, "the premise, marked {marked}: {row:?}");
    }

    /// Each command of `by`'s in [`reaching`] is refused as from a VM, and the
    /// member asked nothing.
    fn reaches_nothing(&mut self, by: &ThreadId, nodes: &[&NodeId], what: &str) {
        let asks = self.w.store.all::<Ask>().unwrap().len();
        for node in nodes {
            for (command, why) in reaching(self, by, node) {
                let name = command.name();
                let said = self.not_allowed(World::agent(by), command, name);
                assert!(said.contains(why), "{what}: `{name}` on {node}: {said}");
            }
        }
        assert_eq!(self.w.store.all::<Ask>().unwrap().len(), asks, "{what}: the member is not asked");
    }

    /// None of [`reaching`] is refused so any more.
    fn reaches_as_any(&mut self, by: &ThreadId, node: &NodeId, what: &str) {
        for (command, why) in reaching(self, by, node) {
            let name = command.name();
            if let Err(refused) = self.w.send(World::agent(by), command) {
                assert!(!refused.to_string().contains(why), "{what}: `{name}`: {refused}");
            }
        }
    }

    /// `helper`, given a task in `parent`'s running turn, which the hub then
    /// says it placed on the machine itself.
    fn asks_on_mac(&mut self, parent: &ThreadId, helper: &ThreadId) {
        self.asks_again(parent, helper);
        self.placed_beside(parent, helper);
    }

    /// The hub says it placed `helper`'s turn, asked for in `parent`'s, on the
    /// machine: nothing of its own row says a VM.
    fn placed_beside(&mut self, parent: &ThreadId, helper: &ThreadId) {
        self.on_mac(helper, false);
        let (row, up) = (self.row(helper), self.row(parent));
        let own = row.turn_node.as_ref() == Some(&self.mac) && row.target == Some(self.on()) && !row.turn_in_vm && row.turn_placed_in_vm.is_none();
        assert!(own && row.helper_of_turn.is_some() && row.helper_of_turn == up.turn, "the premise: placed on the machine, asked for in its parent's turn: {row:?}");
    }

    /// `thread` idle, its next turn on `node` itself.
    fn moves_to(&mut self, thread: &ThreadId, node: &NodeId) {
        self.set(thread, Some(ExecTarget::Node { node: node.clone() }));
        self.wanted(thread);
        self.on_node(thread, node, false);
        let row = self.row(thread);
        assert!(!row.turn_in_vm && row.turn_placed_in_vm.is_none(), "the premise: nothing of it says the VM: {row:?}");
    }

    fn helps_in(&self, helps: &ThreadId) -> pill_record::HelpsInVm {
        pill_record::helps_in_vm(&self.w.store, &self.row(helps)).unwrap()
    }

    /// `helps` is held in a VM by whom it helps: `on` the machine known, or not.
    fn held_by_its_line(&mut self, helps: &ThreadId, on: pill_record::HelpsInVm, what: &str) {
        assert_eq!((self.helps_in(helps), self.with_helped(helps)), (on, Some(Kept::Vm)), "{what}");
        for by in [self.w.member(), World::agent(helps)] {
            assert_eq!(self.not_allowed(by, job_on(helps, None), what), HELPS_IN_VM, "{what}");
        }
    }

    /// [`Lab::held_by_its_line`], in the machine's.
    fn held_on_mac(&mut self, helps: &ThreadId, what: &str) {
        self.held_by_its_line(helps, pill_record::HelpsInVm::On(self.mac.clone()), what);
    }

    /// `helps`, running, is marked as in the VM on its own row, by its own turn,
    /// and by no word of the hub's of where it placed it: held whatever becomes
    /// of whom it helps, and told of that one while that one is in the VM.
    fn marked_itself(&mut self, helps: &ThreadId, what: &str) {
        let row = self.row(helps);
        assert!(row.state == ThreadState::Running && row.turn.is_some() && row.turn_placed_in_vm == row.turn && row.turn_node.is_none(), "{what}: {row:?}");
        assert_eq!((self.kept(helps), self.with_helped(helps)), (Some(Kept::Vm), Some(Kept::Vm)), "{what}");
        let inherits = || self.w.store.find::<Project>(row.project.as_ref()?.as_str()).unwrap()?.target;
        let why = match &row.target.clone().or_else(inherits) {
            _ if row.turn_in_vm => ISOLATED,
            Some(ExecTarget::Vm { .. }) => ISOLATED,
            _ if self.helps_in(helps) == pill_record::HelpsInVm::No => LEFT_IN_VM,
            _ => HELPS_IN_VM,
        };
        for by in [self.w.member(), World::agent(helps)] {
            assert_eq!(self.not_allowed(by, job_on(helps, None), what), why, "{what}");
        }
    }

    /// `helps` is on the machine itself, held by nothing.
    fn on_the_machine(&mut self, helps: &ThreadId, what: &str) {
        assert_eq!((self.helps_in(helps), self.with_helped(helps)), (pill_record::HelpsInVm::No, None), "{what}");
        self.goes_ahead(World::agent(helps), job_on(helps, None), what);
    }

    /// A line of helpers of the machine's own, nearest the top first, each at
    /// rest, under a top at rest too.
    fn bare_line(&mut self, deep: usize) -> (ThreadId, Vec<ThreadId>) {
        let top = self.thread(None);
        let line = self.bare_line_under(&top, deep);
        (top, line)
    }

    fn bare_line_under(&mut self, top: &ThreadId, deep: usize) -> Vec<ThreadId> {
        let mut line = Vec::new();
        for _ in 0..deep {
            let parent = line.last().unwrap_or(top).clone();
            line.push(self.bare_helper_of(&parent));
        }
        line
    }

    /// `parent`'s agent, in its turn, waits on `helper` by name.
    fn waits_on(&mut self, parent: &ThreadId, helper: &ThreadId) {
        self.w.ok(World::agent(parent), Command::ThreadWaitHelpers(ThreadWaitHelpers { thread: None, mode: None, indefinite: None, helpers: vec![helper.clone()], clear: false, wake_on_blocked: false, timeout_ms: None }));
        assert_eq!(self.row(helper).helper_of_turn, None, "the premise: its turn its own to tell of");
    }

    /// `thread`'s turn on the machine, over with an ask of its own open: kept out
    /// of any turn until that is answered or withdrawn.
    fn blocks_itself(&mut self, thread: &ThreadId) -> AskId {
        self.wanted(thread);
        self.on_mac(thread, false);
        let mut part = PartKind::Text.example();
        part["id"] = "p1".into();
        let raise = serde_json::from_value(serde_json::json!({ "thread": thread, "title": "Which quotes?", "blocking": true, "parts": [part], "context": "A thread asks so its work can go on: this ask is a test fixture." })).expect("an ask");
        let said = self.w.ok(World::agent(thread), Command::AskRaise(raise));
        self.ends(thread);
        match said.output {
            Output::Raised { ask } => ask.id,
            other => panic!("{other:?}"),
        }
    }

    /// The member withdraws `ask`.
    fn withdraws(&mut self, ask: &AskId) {
        let withdraw = serde_json::from_value(serde_json::json!({ "ask": ask, "note": "" })).expect("a withdrawal");
        self.w.ok(self.w.member(), Command::AskWithdraw(withdraw));
    }

    /// `node`'s Isolated VM, there to run a turn in.
    fn vm_on(&mut self, node: &NodeId) -> ExecTarget {
        let report = pill_proto::vm::VmReport { available: true, reason: None, driver: pill_proto::vm::VmDriverKind::VirtualizationFramework, settings: pill_proto::vm::VmSettings::default(), active: Vec::new() };
        self.w.hub(Command::HubNodeVmReported(NodeVmReported { node: node.clone(), report })).unwrap();
        ExecTarget::Vm { node: node.clone() }
    }

    /// `thread`, idle, its next turn in `node`'s Isolated VM.
    fn in_vm_of(&mut self, thread: &ThreadId, node: &NodeId) {
        let vm = self.vm_on(node);
        self.set(thread, Some(vm));
        self.wanted(thread);
        self.on_node(thread, node, true);
    }

    /// `thread`'s last turn on `node` itself: its row names it from there.
    fn lives_on(&mut self, thread: &ThreadId, node: &NodeId) {
        self.moves_to(thread, node);
        self.ends(thread);
        assert_eq!(self.row(thread).node.as_ref(), Some(node), "the premise");
    }

    /// The member settles `thread`.
    fn archives(&mut self, thread: &ThreadId) {
        self.w.ok(self.w.member(), Command::ThreadArchive(OnThread { thread: thread.clone() }));
    }

    fn runtime(&self, thread: &ThreadId) -> Option<EffectiveRuntime> {
        pill_record::runtime_of(&self.w.store, &self.row(thread)).unwrap()
    }

    /// `helps` runs in the VM on `host`, whichever machine its own row names.
    fn runs_in_vm_on(&self, helps: &ThreadId, host: &NodeId, what: &str) {
        assert_eq!(self.runtime(helps), Some(EffectiveRuntime::Vm { host_node: host.clone() }), "{what}: {:?}", self.row(helps));
    }

    /// `thread` is in a VM, on no machine known: it has no runtime, and runs no
    /// command on any.
    fn in_a_vm_not_known(&mut self, thread: &ThreadId, what: &str) {
        assert_eq!((self.kept(thread), self.with_helped(thread), self.runtime(thread)), (Some(Kept::Vm), Some(Kept::Vm), None), "{what}: {:?}", self.row(thread));
        for by in [self.w.member(), World::agent(thread)] {
            self.not_allowed(by, job_on(thread, None), what);
        }
    }

    /// `helps`, marked, is let go of by its next turn, placed on the machine.
    fn let_go_by_its_next(&mut self, helps: &ThreadId, what: &str) {
        self.ends(helps);
        assert_eq!(self.kept(helps), Some(Kept::Vm), "{what}: between turns");
        self.runs_on_mac(helps);
        let row = self.row(helps);
        assert!(row.turn_placed_in_vm.is_none() && row.turn_vm_host.is_none() && !row.turn_vm_marked, "{what}: {row:?}");
        self.on_the_machine(helps, what);
    }

    /// `parent`'s turn on the machine itself, set to run in its VM next.
    fn only_set_to_the_vm(&mut self, parent: &ThreadId) {
        self.set(parent, Some(self.on()));
        self.wanted(parent);
        self.on_mac(parent, false);
        self.set(parent, Some(self.vm()));
        let row = self.row(parent);
        assert!(!row.turn_in_vm && row.turn_placed_in_vm.is_none(), "the premise: only set to it: {row:?}");
    }

    /// A helper `parent`'s harness starts in its turn.
    fn helper_of(&mut self, parent: &ThreadId) -> ThreadId {
        let before: Vec<ThreadId> = self.w.store.all::<Thread>().unwrap().into_iter().map(|t| t.id).collect();
        let wanted = HelperWanted { id: None, parent: parent.clone(), title: "Helps".into(), role: None, role_name: None, harness: None, model: None, item: None, no_queue: false, wait_mode: None, caller_in_vm: None, caller_node: None };
        self.w.ok(Actor::Hub, Command::HubHelperWanted(wanted));
        self.w.store.all::<Thread>().unwrap().into_iter().find(|t| !before.contains(&t.id)).expect("a helper").id
    }

    /// `parent`'s harness asks for a run, in `helper` or in a new one, the hub
    /// saying where it is (`in_vm`) and which machine asks (`on`).
    fn asks_from(&mut self, parent: &ThreadId, helper: Option<&ThreadId>, in_vm: Option<bool>, on: Option<&NodeId>) -> Result<ThreadId, Rejected> {
        let before = threads(self);
        let wanted = HelperWanted { id: helper.cloned(), parent: parent.clone(), title: "Helps".into(), role: None, role_name: None, harness: None, model: None, item: None, no_queue: false, wait_mode: None, caller_in_vm: in_vm, caller_node: on.cloned() };
        self.w.send(Actor::Hub, Command::HubHelperWanted(wanted))?;
        Ok(helper.cloned().unwrap_or_else(|| threads(self).into_iter().find(|id| !before.contains(id)).expect("a helper")))
    }

    /// What the row of `helps` says of a VM: where its next turn goes, whether it
    /// is marked as in one and for certain, and on which machine's.
    fn says(&self, helps: &ThreadId) -> (Option<ExecTarget>, bool, bool, Option<PlacedVmHost>) {
        let row = self.row(helps);
        (row.target, row.turn_placed_in_vm.is_some(), row.turn_vm_marked, row.turn_vm_host)
    }
}

/// A job for `thread`, on its own machine or on `node`.
fn job_on(thread: &ThreadId, node: Option<&NodeId>) -> Command {
    Command::JobStart(JobStart { secrets: Default::default(), id: None, thread: thread.clone(), command: "ls".into(), place: None, sandbox: None, secret_ask: None, notify_on_end: None, node: node.cloned(), folder: None, if_allowed: false })
}

/// What `by` does of a machine by no job, with what each is refused with from
/// an Isolated VM: a file registered there, a connection checked on it, its
/// folders asked for or changed, its remote commands turned off.
fn reaching(lab: &mut Lab, by: &ThreadId, node: &NodeId) -> Vec<(Command, &'static str)> {
    let command = |name: &str, args: serde_json::Value| -> Command { serde_json::from_value(serde_json::json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}")) };
    let make = |name: String| command("connection.make", serde_json::json!({ "name": name, "runs_on": { "on": "kind", "kind": "any" }, "backend": { "type": "mcp", "server": "tracker" }, "summary": "" }));
    let n = lab.w.store.all::<Connection>().unwrap().len();
    let kept: ConnectionId = made(&lab.w.ok(lab.w.member(), make(format!("kept-{n}"))));
    let (maker, asker) = ("inside an Isolated VM never sends", "runs in an Isolated VM: it asks for nothing");
    vec![
        (command("deliverable.register", serde_json::json!({ "name": "Notes", "media_type": "text/markdown", "source": { "kind": "node", "node": node, "path": "/srv/site/notes.md" } })), "registers no file on a machine"),
        (make(format!("tracker-{n}")), maker),
        (command("connection.update", serde_json::json!({ "connection": kept, "summary": "Changed" })), maker),
        (command("connection.test", serde_json::json!({ "connection": kept })), maker),
        (command("node.set_folder_access", serde_json::json!({ "node": node, "mode": "all_folders" })), asker),
        (command("workspace.set_folder_access", serde_json::json!({ "mode": "fine_grained" })), asker),
        (command("thread.allow_paths", serde_json::json!({ "thread": by, "paths": ["/srv/site"], "node": node, "why": "The site" })), asker),
        (command("node.remote_commands_configure", serde_json::json!({ "node": node, "enabled": false })), asker),
    ]
}

/// What a command for one set to run in a VM, or with a turn or work in one, is told.
const ISOLATED: &str = "Commands for this thread run only in its Isolated VM";
const LEFT_IN_VM: &str = "This thread's last turn ran in its Isolated VM: until its next turn starts outside that VM, commands for it, or that it starts, run on no machine outside it";
const ITS_THREAD_LEFT_IN_VM: &str = "The last turn of the thread this command is for ran in its Isolated VM: until that thread's next turn starts outside that VM, commands for it run on no machine outside it";
const HELPS_IN_VM: &str = "A helper runs where the thread it helps does, and that one is in an Isolated VM: commands for the helper, or that it starts, run on no machine outside that VM";
const LEFT_MOVES_NOTHING: &str = "This thread's last turn ran in its Isolated VM: until its next turn starts outside that VM, it starts and moves no threads on any machine outside it";

/// A second sandbox provider of the workspace's.
fn other_cloud(lab: &mut Lab) -> SandboxProviderId {
    let add = SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: false };
    lab.w.ok(lab.w.member(), Command::SandboxProviderAdd(add));
    let providers = lab.w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers;
    providers.into_iter().map(|p| p.id).find(|id| *id != lab.provider).expect("the other provider")
}

/// A turn in an Isolated VM whose thread the member sets to run on the bare
/// machine is held in the VM to its end, and past it for what may be left of
/// it there; its next turn, on the machine, is held by nothing.
#[test]
fn a_turn_in_a_vm_is_held_there_to_its_end_whatever_its_target_becomes() {
    let mut lab = lab();
    let t = lab.thread(Some(lab.vm()));
    lab.wanted(&t);
    lab.on_mac(&t, true);
    assert!(lab.row(&t).turn_in_vm, "{:?}", lab.row(&t));
    for target in [Some(lab.on()), None, Some(ExecTarget::SandboxAuto)] {
        lab.set(&t, target.clone());
        assert_eq!(lab.kept(&t), Some(Kept::Vm), "set to {target:?} while its turn runs");
    }
    lab.set(&t, Some(lab.on()));

    lab.ends(&t);
    assert!(!lab.row(&t).turn_in_vm, "gone with the turn");
    assert_eq!(lab.kept(&t), Some(Kept::Vm), "between turns, set to run on the machine");
    lab.wanted(&t);
    lab.on_mac(&t, false);
    assert_eq!(lab.kept(&t), None, "its next turn runs on the machine itself");
}

/// Work its harness still holds in the VM keeps the thread held there past
/// the turn, through a turn that harness begins by itself, and past the work's
/// end until a turn is placed outside.
#[test]
fn work_held_in_a_vm_keeps_its_thread_held_there() {
    let mut lab = lab();
    let t = lab.thread(Some(lab.vm()));
    lab.wanted(&t);
    lab.on_mac(&t, true);
    lab.works(&t, true, None);
    lab.set(&t, Some(lab.on()));
    lab.ends(&t);
    assert_eq!(lab.kept(&t), Some(Kept::Vm), "its work runs on in the VM");
    // Woken by it: the hub that restarted since does not say where.
    lab.begun(&t, false);
    assert_eq!(lab.kept(&t), Some(Kept::Vm), "the same harness began it");
    lab.ends(&t);
    assert_eq!(lab.kept(&t), Some(Kept::Vm));
    lab.works(&t, false, None);
    assert!(!lab.row(&t).turn_in_vm, "its work over, no turn of it is in the VM");
    assert_eq!(lab.kept(&t), Some(Kept::Vm), "what may be left of it is");
    lab.wanted(&t);
    lab.on_mac(&t, false);
    assert_eq!(lab.kept(&t), None, "a turn of it on the machine");
}

/// With no work held between, the hub says a turn its node began by itself
/// is in the VM the turn before ran in; one it does not say so of is not.
#[test]
fn a_turn_its_node_begins_in_a_vm_is_held_there() {
    for in_vm in [true, false] {
        let mut lab = lab();
        let t = lab.thread(Some(lab.vm()));
        lab.wanted(&t);
        lab.on_mac(&t, true);
        lab.set(&t, Some(lab.on()));
        lab.ends(&t);
        lab.begun(&t, in_vm);
        assert_eq!((lab.row(&t).turn_in_vm, lab.kept(&t)), (in_vm, in_vm.then_some(Kept::Vm)));
    }
}

/// The same turn placed again on the machine itself is held there no more.
#[test]
fn a_vm_turn_placed_again_on_the_machine_is_on_the_machine() {
    let mut lab = lab();
    let t = lab.thread(Some(lab.vm()));
    lab.wanted(&t);
    lab.on_mac(&t, true);
    lab.set(&t, Some(lab.on()));
    lab.on_mac(&t, false);
    assert_eq!((lab.row(&t).turn_in_vm, lab.kept(&t)), (false, None));
}

/// A first turn let in for a cloud sandbox and set to run elsewhere before
/// the hub said it placed it there: still to be sent, it is refused, nothing
/// written; already running there, it is held as in a sandbox, though the
/// record takes no sandbox for its own.
#[test]
fn a_first_turn_in_a_sandbox_its_thread_was_moved_off_is_never_taken_for_the_machine() {
    for to_the_machine in [true, false] {
        let mut lab = lab();
        let t = lab.thread(Some(ExecTarget::SandboxAuto));
        lab.wanted(&t);
        lab.set(&t, to_the_machine.then(|| lab.on()));
        let before = lab.row(&t);
        assert!(before.node.is_none() && before.place.is_none() && before.turn_unsaid, "the premise: placed nowhere yet: {before:?}");

        let unsent = TurnStart { message: Some("msg_unsent".into()), sandbox_provider: Some(lab.provider.clone()), ..lab.start(&t) };
        let refused = lab.w.hub(Command::HubTurnStarted(unsent));
        assert!(matches!(&refused, Err(Rejected::Invalid { reason }) if reason.starts_with(pill_record::TURN_PLACEMENT_REFUSED)), "{refused:?}");
        assert_eq!(lab.row(&t).rev, before.rev, "nothing written");

        lab.in_sandbox(&t);
        let row = lab.row(&t);
        assert_eq!((row.turn_in_sandbox, row.sandbox_provider.clone(), row.node.clone(), row.turn_unsaid), (false, None, None, false), "the premise: nothing on the row says a sandbox");
        assert_eq!(lab.kept(&t), Some(Kept::Sandbox), "to the machine {to_the_machine}");
        // Its harness works on there past the turn's end: held still.
        lab.works(&t, true, Some(lab.provider.clone()));
        lab.ends(&t);
        assert_eq!(lab.kept(&t), Some(Kept::Sandbox), "its work runs on in the sandbox");
        lab.works(&t, false, None);
        assert_eq!(lab.kept(&t), None, "gone with the turn and its work");
    }
}

/// A turn whose message its node has already, before the hub said where it
/// runs, is taken for no sandbox's: nothing said it is in one.
#[test]
fn a_turn_the_hub_has_not_said_where_it_runs_is_taken_for_no_sandboxs() {
    let mut lab = lab();
    let t = lab.thread(None);
    lab.w.ok(lab.w.member(), Command::ThreadSend(ThreadText { thread: t.clone(), text: "Print them".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    lab.wanted(&t);
    let head = lab.row(&t).queued[0].id.clone();
    lab.w.hub(Command::HubQueuedSent(QueuedOne { thread: t.clone(), message: head })).unwrap();
    let row = lab.row(&t);
    assert!(!row.turn_unsaid && row.node.is_none(), "the premise: {row:?}");
    assert_eq!(lab.kept(&t), None);
}

/// A thread that lived on the machine, set to run in a sandbox and then back
/// as its turn was being placed there: that turn is never started.
#[test]
fn a_turn_moved_back_to_its_machine_is_never_started_in_the_sandbox() {
    let mut lab = lab();
    let t = lab.thread(Some(lab.on()));
    lab.wanted(&t);
    lab.on_mac(&t, false);
    lab.ends(&t);
    lab.set(&t, Some(ExecTarget::SandboxAuto));
    lab.wanted(&t);
    lab.set(&t, Some(lab.on()));
    let start = TurnStart { message: Some("msg_unsent".into()), sandbox_provider: Some(lab.provider.clone()), ..lab.start(&t) };
    let refused = lab.w.hub(Command::HubTurnStarted(start));
    assert!(matches!(&refused, Err(Rejected::Invalid { reason }) if reason.starts_with(pill_record::TURN_PLACEMENT_REFUSED)), "{refused:?}");
}

/// A row from before `sandbox_provider` was kept says only that its turn is
/// in a sandbox, or only whose: either is enough.
#[test]
fn a_row_that_says_half_of_its_sandbox_is_kept_in_one() {
    let mut lab = lab();
    let t = lab.thread(None);
    let row = lab.row(&t);
    assert_eq!(lab.kept(&t), None, "the premise");
    let kept = |row: Thread| lab.w.store.thread_kept(&row).unwrap();
    assert_eq!(kept(Thread { turn_in_sandbox: true, ..row.clone() }), Some(Kept::Sandbox));
    assert_eq!(kept(Thread { turn_sandbox_provider: Some(lab.provider.clone()), ..row.clone() }), Some(Kept::Sandbox));
    assert_eq!(kept(Thread { sandbox_provider: Some(lab.provider.clone()), ..row.clone() }), Some(Kept::Sandbox));
    assert_eq!(kept(Thread { turn_in_sandbox: true, turn_in_vm: true, ..row }), Some(Kept::Vm), "the strictest");
}

/// Work told of once its turn's end took the sandbox with it puts back where
/// the thread lives, not only where that work runs.
#[test]
fn work_told_of_in_a_sandbox_says_where_its_thread_lives() {
    let mut lab = lab();
    let t = lab.thread(Some(ExecTarget::SandboxAuto));
    lab.wanted(&t);
    // Placed while it was set elsewhere, so nothing said the sandbox.
    lab.set(&t, None);
    lab.in_sandbox(&t);
    lab.ends(&t);
    lab.set(&t, Some(ExecTarget::SandboxAuto));
    assert_eq!(lab.row(&t).sandbox_provider, None, "the premise");
    lab.works(&t, true, Some(lab.provider.clone()));
    let row = lab.row(&t);
    assert_eq!((row.turn_in_sandbox, row.turn_sandbox_provider.as_ref(), row.sandbox_provider.as_ref()), (true, Some(&lab.provider), Some(&lab.provider)));
    lab.works(&t, false, None);
    assert_eq!(lab.row(&t).sandbox_provider.as_ref(), Some(&lab.provider), "it lives there still");
}

/// A helper its harness runs on the bare machine names no node on its row
/// and is taken for no sandbox's, before or after its node has its message.
#[test]
fn a_helper_on_the_machine_is_kept_nowhere() {
    let mut lab = lab();
    lab.w.hub(Command::HubLocalNode(HubLocalNode { node: lab.mac.clone() })).unwrap();
    let parent = lab.thread(None);
    lab.wanted(&parent);
    lab.on_mac(&parent, false);
    let helps = lab.helper_of(&parent);
    let row = lab.row(&helps);
    assert!(row.state == ThreadState::Running && row.helper_of_turn.is_some(), "the premise: {row:?}");
    let on_none = |unsaid: bool| Thread { node: None, place: None, turn_unsaid: unsaid, ..row.clone() };
    for unsaid in [true, false] {
        assert_eq!(lab.w.store.thread_kept(&on_none(unsaid)).unwrap(), None, "unsaid {unsaid}");
        assert_eq!(lab.w.store.thread_kept_with_helped(&on_none(unsaid)).unwrap(), None, "unsaid {unsaid}");
    }
}

/// A helper is held as strictly as whom it helps where it runs beside them,
/// whatever its own row says: one that names no node, and one started from a
/// VM turn whose thread was set to run on the machine since, so its row
/// names the machine. A thread it helps that is not there holds it fully. By
/// whom it helps alone here: its row has no mark of that VM of its own, as one
/// started before it was given one (`Thread::turn_placed_in_vm`).
#[test]
fn a_helper_is_held_beside_whom_it_helps() {
    // In a VM turn set to the machine meanwhile.
    let mut lab = lab();
    let parent = lab.thread(Some(lab.vm()));
    lab.wanted(&parent);
    lab.on_mac(&parent, true);
    lab.set(&parent, Some(lab.on()));
    let helps = lab.helper_of(&parent);
    let deeper = lab.helper_of(&helps);
    for thread in [&helps, &deeper] {
        assert_eq!(lab.with_helped(thread), Some(Kept::Vm), "{:?}", lab.row(thread));
        let named = Thread { node: Some(lab.mac.clone()), target: None, turn_placed_in_vm: None, ..lab.row(thread) };
        assert_eq!(lab.w.store.thread_kept_with_helped(&named).unwrap(), Some(Kept::Vm), "its row naming the VM's machine");
    }
    // A turn of its own since, on the machine, is its own: placing it there
    // took the mark too (`hub.turn_started`).
    let moved = Thread { node: Some(lab.mac.clone()), turn_node: Some(lab.mac.clone()), target: None, helper_of_turn: None, turn_placed_in_vm: None, ..lab.row(&helps) };
    assert_eq!(lab.w.store.thread_kept_with_helped(&moved).unwrap(), None);

    // In a cloud sandbox, whatever the helper is set to.
    let parent = lab.thread(Some(ExecTarget::SandboxAuto));
    lab.wanted(&parent);
    lab.in_sandbox(&parent);
    let helps = lab.helper_of(&parent);
    let set_to_the_machine = Thread { node: None, place: None, target: Some(lab.on()), sandbox_provider: None, turn_in_sandbox: false, turn_sandbox_provider: None, ..lab.row(&helps) };
    assert_eq!(lab.w.store.thread_kept(&set_to_the_machine).unwrap(), None, "the premise: its row alone says the machine");
    assert_eq!(lab.w.store.thread_kept_with_helped(&set_to_the_machine).unwrap(), Some(Kept::Sandbox));

    // Whom it helps is not there.
    let nobody = ThreadParent { thread: ThreadId::from_ulid(ulid::Ulid::new()), parent_as: ParentAs::Helper };
    let orphan = Thread { parent: Some(nobody), ..set_to_the_machine };
    assert_eq!(lab.w.store.thread_kept_with_helped(&orphan).unwrap(), Some(Kept::Vm), "fails closed");
}

/// A sandbox's harness begins a turn by itself after its thread was set to
/// run on a machine with a place: let in at that place, and told of by the
/// hub or not, it runs in the sandbox, work held there or not. So does a turn
/// let in on the machine that the hub says runs in a sandbox.
#[test]
fn a_turn_a_sandbox_begins_is_held_there_whatever_machine_its_row_names() {
    // Held in a sandbox, and what it may use is never the machine's: which
    // sandbox, nothing on its row says, so it is told none.
    let in_a_sandbox = |lab: &Lab, t: &ThreadId, what: &str| {
        assert_eq!(lab.kept(t), Some(Kept::Sandbox), "{what}");
        assert_eq!(pill_record::runtime_of(&lab.w.store, &lab.row(t)).unwrap(), None, "{what}: its runtime");
    };
    let on_the_machine = |lab: &Lab, t: &ThreadId| {
        assert_eq!(lab.kept(t), None, "its next turn runs on the machine");
        assert_eq!(pill_record::runtime_of(&lab.w.store, &lab.row(t)).unwrap(), Some(EffectiveRuntime::Node { node: lab.mac.clone() }));
    };
    for works_on in [false, true] {
        let mut lab = lab();
        let t = lab.thread(Some(ExecTarget::SandboxAuto));
        lab.wanted(&t);
        lab.in_sandbox(&t);
        if works_on {
            lab.works(&t, true, Some(lab.provider.clone()));
        }
        lab.ends(&t);
        lab.set(&t, Some(lab.on()));
        assert_eq!(lab.kept(&t), Some(Kept::Sandbox), "it lives there still");

        let begun = TurnBegun { thread: t.clone(), person_waiting: false, node: None, sandbox_provider: Some(lab.provider.clone()), sandbox_workspace: None, in_vm: false };
        lab.w.hub(Command::HubTurnBegun(begun)).unwrap();
        let row = lab.row(&t);
        assert!(row.state == ThreadState::Running && row.place.is_some() && !row.turn_in_sandbox && row.sandbox_provider.is_none(), "the premise: let in at the machine's place, and nothing else says a sandbox: {row:?}");
        in_a_sandbox(&lab, &t, &format!("works on {works_on}: as it is let in"));
        lab.in_sandbox(&t);
        assert!(lab.row(&t).place.is_some(), "the premise: its place kept");
        in_a_sandbox(&lab, &t, &format!("works on {works_on}: as the hub says so"));
        // Set to that machine's VM, or a provider's sandbox, while it runs.
        lab.set(&t, Some(lab.vm()));
        assert_eq!(pill_record::runtime_of(&lab.w.store, &lab.row(&t)).unwrap(), None, "never the VM it is only set to");
        for provider in [lab.provider.clone(), other_cloud(&mut lab)] {
            lab.set(&t, Some(ExecTarget::Sandbox { provider: provider.clone() }));
            in_a_sandbox(&lab, &t, "never the sandbox it is only set to, which may be another provider's");
        }
        lab.set(&t, Some(lab.on()));

        lab.ends(&t);
        assert_eq!(lab.kept(&t), works_on.then_some(Kept::Sandbox), "works on {works_on}: its turn over");
        if works_on {
            in_a_sandbox(&lab, &t, "its turn over, its work not");
            lab.works(&t, false, None);
            assert_eq!(lab.kept(&t), None, "and its work");
        }
        lab.wanted(&t);
        lab.on_mac(&t, false);
        on_the_machine(&lab, &t);
    }

    // On the machine, by its row too.
    let mut lab = lab();
    let t = lab.thread(Some(lab.on()));
    lab.wanted(&t);
    lab.on_mac(&t, false);
    lab.ends(&t);
    lab.wanted(&t);
    lab.in_sandbox(&t);
    let row = lab.row(&t);
    assert!(row.node.is_some() && !row.turn_in_sandbox, "the premise: {row:?}");
    in_a_sandbox(&lab, &t, "its row naming the machine");
    lab.ends(&t);
    lab.wanted(&t);
    lab.on_mac(&t, false);
    on_the_machine(&lab, &t);
}

/// What a turn in a VM may use is the VM's to its end, on the machine it runs
/// on, whatever its thread is set to since; its next turn's is the machine's.
#[test]
fn a_turn_in_a_vm_keeps_the_vms_runtime_to_its_end() {
    let mut lab = lab();
    let studio: NodeId = made(&lab.w.ok(lab.w.member(), Command::NodePair(NodePair { id: None, name: "Studio".into(), public_key: format!("sha256:{}", "02".repeat(32)) })));
    let report = pill_proto::vm::VmReport { available: true, reason: None, driver: pill_proto::vm::VmDriverKind::VirtualizationFramework, settings: pill_proto::vm::VmSettings::default(), active: Vec::new() };
    lab.w.hub(Command::HubNodeVmReported(NodeVmReported { node: studio.clone(), report })).unwrap();
    let t = lab.thread(Some(lab.vm()));
    lab.wanted(&t);
    lab.on_mac(&t, true);
    let runtime = |lab: &Lab| pill_record::runtime_of(&lab.w.store, &lab.row(&t)).unwrap();
    let in_vm = Some(EffectiveRuntime::Vm { host_node: lab.mac.clone() });
    for target in [Some(lab.vm()), Some(ExecTarget::Vm { node: studio }), Some(ExecTarget::SandboxAuto), None, Some(lab.on())] {
        lab.set(&t, target.clone());
        assert_eq!(runtime(&lab), in_vm, "set to {target:?}");
    }
    lab.ends(&t);
    lab.wanted(&t);
    lab.on_mac(&t, false);
    assert_eq!(runtime(&lab), Some(EffectiveRuntime::Node { node: lab.mac.clone() }));
}

/// A helper still at work in its parent's VM is held there past the parent's
/// turn, while the parent's harness works on, though its own row names only
/// the machine; and in its parent's sandbox the same.
#[test]
fn a_helper_is_held_beside_its_parents_work_past_its_parents_turn() {
    let mut lab = lab();
    let parent = lab.thread(Some(lab.vm()));
    lab.wanted(&parent);
    lab.on_mac(&parent, true);
    lab.set(&parent, Some(lab.on()));
    let helps = lab.helper_of(&parent);
    assert_eq!(lab.row(&helps).target, Some(lab.vm()), "its later turns run in its parent's VM too");
    // Its row as one started before it was given that target, or marked as in
    // that VM (`Thread::turn_placed_in_vm`).
    let named = |lab: &Lab| Thread { node: Some(lab.mac.clone()), target: None, turn_placed_in_vm: None, ..lab.row(&helps) };
    let held = |lab: &Lab| lab.w.store.thread_kept_with_helped(&named(lab)).unwrap();
    assert_eq!(lab.w.store.thread_kept(&named(&lab)).unwrap(), None, "the premise: its row alone says the machine");
    assert_eq!(held(&lab), Some(Kept::Vm), "while its parent's turn runs");
    lab.works(&parent, true, None);
    lab.ends(&parent);
    assert!(lab.row(&parent).turn.is_none() && lab.row(&parent).turn_in_vm, "the premise: the turn over, its work not");
    assert_eq!(held(&lab), Some(Kept::Vm), "past its parent's turn");
    lab.works(&parent, false, None);
    assert_eq!(held(&lab), Some(Kept::Vm), "its parent's work over, its next turn placed nowhere yet");
    lab.wanted(&parent);
    lab.on_mac(&parent, false);
    assert_eq!(held(&lab), None, "its parent on the machine");

    let parent = lab.thread(Some(ExecTarget::SandboxAuto));
    lab.wanted(&parent);
    lab.in_sandbox(&parent);
    let helps = lab.helper_of(&parent);
    let named = Thread { node: Some(lab.mac.clone()), place: None, target: Some(lab.on()), sandbox_provider: None, turn_in_sandbox: false, turn_sandbox_provider: None, ..lab.row(&helps) };
    assert_eq!(lab.w.store.thread_kept(&named).unwrap(), None, "the premise");
    assert_eq!(lab.w.store.thread_kept_with_helped(&named).unwrap(), Some(Kept::Sandbox));
}

/// A turn in a VM whose thread the member set to run on the machine puts no
/// work outside the VM to its end: it starts no thread there, nor moves
/// itself; one it starts with no target named runs in its VM. Its next turn,
/// on the machine, starts one there.
#[test]
fn a_turn_in_a_vm_puts_no_work_outside_it_whatever_its_target_becomes() {
    let mut lab = lab();
    lab.w.ok(lab.w.member(), Command::NodeRemoteCommandsConfigure(NodeRemoteCommandsConfigure { node: lab.mac.clone(), enabled: true }));
    let web = lab.w.project("Web");
    let talk = lab.w.discussion(&web, "Set up");
    let workhorse = lab.w.project_role(&web, ProjectRole::Workhorse);
    lab.set(&talk, Some(lab.vm()));
    lab.wanted(&talk);
    lab.on_mac(&talk, true);
    let create = |target: Option<ExecTarget>| Command::ThreadCreate(ThreadCreate { role: Some(workhorse.clone()), target, ..new_thread(Some(&web), "Print quotes") });
    let refused = |lab: &mut Lab, what: &str, command: Command| {
        let why = lab.w.refused(World::agent(&talk), command);
        assert!(matches!(&why, Rejected::NotAllowed { reason } if reason == VM_CONFINED), "{what}: {why:?}");
    };
    let on = lab.on();
    refused(&mut lab, "the premise: before it is moved", create(Some(on.clone())));
    lab.set(&talk, Some(on.clone()));
    refused(&mut lab, "a thread on the machine", create(Some(on.clone())));
    refused(&mut lab, "a thread in a sandbox", create(Some(ExecTarget::SandboxAuto)));
    refused(&mut lab, "itself moved", Command::ThreadSetTarget(ThreadSetTarget { thread: talk.clone(), target: Some(ExecTarget::SandboxAuto), continue_with: None }));
    let unnamed: ThreadId = made(&lab.w.ok(World::agent(&talk), create(None)));
    assert_eq!(lab.row(&unnamed).target, Some(lab.vm()), "in its own VM");

    lab.ends(&talk);
    lab.wanted(&talk);
    lab.on_mac(&talk, false);
    let there: ThreadId = made(&lab.w.ok(World::agent(&talk), create(Some(on.clone()))));
    assert_eq!(lab.row(&there).target, Some(on));
}

/// A helper's row naming a machine from an earlier turn says nothing of where
/// its parent's harness runs it now: held as its parent is. One the hub placed
/// on that machine itself is there, though it helps a thread in a sandbox and
/// was asked for in the turn that runs; but not while that turn is in a VM of
/// that machine's.
#[test]
fn a_helper_is_on_its_own_node_only_where_the_hub_placed_it() {
    for (in_vm, kept) in [(false, Kept::Sandbox), (true, Kept::Vm)] {
        let mut lab = lab();
        let target = if in_vm { lab.vm() } else { ExecTarget::SandboxAuto };
        let parent = lab.thread(Some(target));
        lab.wanted(&parent);
        if in_vm {
            lab.on_mac(&parent, true);
        } else {
            lab.in_sandbox(&parent);
        }
        let helps = lab.helper_of(&parent);
        // Not marked as in its parent's VM: from before one was, and as
        // placing it on the machine leaves it (`Thread::turn_placed_in_vm`).
        let on_mac = Thread { node: Some(lab.mac.clone()), place: None, target: Some(lab.on()), sandbox_provider: None, turn_in_sandbox: false, turn_sandbox_provider: None, turn_placed_in_vm: None, ..lab.row(&helps) };
        assert!(on_mac.turn_node.is_none() && on_mac.helper_of_turn.is_some(), "the premise: {on_mac:?}");
        let held = |row: &Thread| lab.w.store.thread_kept_with_helped(row).unwrap();
        // In the turn it was asked for in, or a later task: `helper_again`
        // lets go of the hub's word.
        assert_eq!(held(&on_mac), Some(kept), "its row names a machine from before");
        assert_eq!(held(&Thread { helper_of_turn: None, ..on_mac.clone() }), Some(kept), "with no turn it was asked for in");
        let placed = Thread { turn_node: Some(lab.mac.clone()), ..on_mac };
        assert_eq!(held(&placed), in_vm.then_some(Kept::Vm), "placed by the hub");
        assert_eq!(held(&Thread { helper_of_turn: None, ..placed }), None, "placed by the hub, in no turn of its parent's");
    }
}

/// A turn its node began by itself, which the hub says it found on the
/// machine, is one the hub placed nowhere: work the turn before left in a
/// sandbox, or its parent's harness in a VM there, may run it. So a helper's
/// is held beside whom it helps, where one the hub sends there is not.
#[test]
fn a_turn_its_node_began_is_placed_nowhere_though_the_hub_names_the_machine() {
    for node_begun in [true, false] {
        let mut lab = lab();
        let parent = lab.thread(Some(ExecTarget::SandboxAuto));
        lab.wanted(&parent);
        lab.in_sandbox(&parent);
        let helps = lab.helper_of(&parent);
        lab.in_sandbox(&helps);
        lab.works(&helps, true, Some(lab.provider.clone()));
        lab.ends(&helps);
        lab.set(&helps, Some(lab.on()));
        lab.wanted(&helps);
        let row = lab.row(&helps);
        assert!(row.holds_work && row.turn_in_sandbox && row.turn_unsaid, "the premise: {row:?}");
        for in_vm in [false, true] {
            let said = TurnStart { node: Some(lab.mac.clone()), in_vm, node_begun, ..lab.start(&helps) };
            lab.w.hub(Command::HubTurnStarted(said)).unwrap();
            let row = lab.row(&helps);
            assert_eq!((row.node.as_ref(), row.turn_node.is_some(), row.turn_in_vm), (Some(&lab.mac), !node_begun, in_vm), "{row:?}");
            let kept = match (in_vm, node_begun) {
                (true, _) => Some(Kept::Vm),
                (false, true) => Some(Kept::Sandbox),
                (false, false) => None,
            };
            assert_eq!(lab.with_helped(&helps), kept, "begun by its node: {node_begun}, in a VM: {in_vm}");
        }
    }
}

/// Set to run on the machine while its turn is in the VM there, a thread still
/// does nothing on that machine: it registers no file of it, makes no
/// connection checked on it, and no job runs on it for the thread, whoever
/// starts it. Once a turn of it runs on the machine, none is held from it.
#[test]
fn a_vm_turn_set_to_the_machine_since_reaches_nothing_on_it() {
    let mut lab = lab();
    let t = lab.thread(Some(lab.vm()));
    lab.wanted(&t);
    lab.on_mac(&t, true);
    lab.set(&t, Some(lab.on()));
    let me = World::agent(&t);
    let register = Command::DeliverableRegister(DeliverableRegister {
        name: Some("Notes".into()),
        media_type: Some("text/markdown".into()),
        source: Some(DeliverableSource::Node { node: lab.mac.clone(), place: None, path: "/srv/site/notes.md".into() }),
        ..Default::default()
    });
    let connect: Command = serde_json::from_value(serde_json::json!({ "name": "connection.make", "args": { "name": "tracker", "runs_on": { "on": "kind", "kind": "any" }, "backend": { "type": "mcp", "server": "tracker" }, "summary": "" } })).unwrap();
    let job = Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: t.clone(), command: "ls".into(), place: None, sandbox: None, notify_on_end: None, node: None, folder: None, if_allowed: false });
    let held = [
        (me.clone(), register, "registers no file on a machine"),
        (me.clone(), connect, "inside an Isolated VM never sends"),
        (me, job.clone(), "run only in its Isolated VM"),
        (lab.w.member(), job, "run only in its Isolated VM"),
    ];
    for (by, command, why) in &held {
        let refused = lab.w.refused(by.clone(), command.clone());
        assert!(matches!(&refused, Rejected::NotAllowed { reason } if reason.contains(why)), "`{}`: {refused:?}", command.name());
    }

    lab.ends(&t);
    lab.wanted(&t);
    lab.on_mac(&t, false);
    for (by, command, why) in held {
        let name = command.name();
        if let Err(refused) = lab.w.send(by, command) {
            assert!(!refused.to_string().contains(why), "`{name}`, on the machine: {refused}");
        }
    }
}

/// A turn a paired node begins is on that node, whatever sandbox is named
/// with it: beside work held in its VM there, it is in the VM too. One begun
/// over a sandbox's link, no node named, is not.
#[test]
fn a_turn_begun_beside_a_vms_work_is_in_the_vm_whatever_sandbox_is_named_with_it() {
    for on_its_node in [true, false] {
        let mut lab = lab();
        let t = lab.thread(Some(lab.vm()));
        lab.wanted(&t);
        lab.on_mac(&t, true);
        lab.works(&t, true, None);
        lab.set(&t, Some(lab.on()));
        lab.ends(&t);
        assert!(lab.row(&t).holds_work && lab.row(&t).turn_in_vm, "the premise: its work goes on in the VM");
        let begun = TurnBegun { thread: t.clone(), person_waiting: false, node: on_its_node.then(|| lab.mac.clone()), sandbox_provider: Some(lab.provider.clone()), sandbox_workspace: None, in_vm: false };
        lab.w.hub(Command::HubTurnBegun(begun)).unwrap();
        let row = lab.row(&t);
        assert_eq!((row.state, row.turn_in_vm, row.turn_off_machines.is_some()), (ThreadState::Running, on_its_node, !on_its_node), "{row:?}");
        assert_eq!(lab.kept(&t), Some(if on_its_node { Kept::Vm } else { Kept::Sandbox }));
    }
}

/// A thread whose last turn ran in an Isolated VM, idle and set to run on the
/// machine since, is held in the VM for what may be left of it there, as one
/// left in a cloud sandbox is, until the hub places a turn of it outside; one
/// a turn is wanted for, or ends placed nowhere, is held still.
#[test]
fn a_thread_left_in_a_vm_is_held_there_until_its_next_turn_is_placed_outside() {
    let mut lab = lab();
    let t = lab.thread(Some(lab.vm()));
    lab.wanted(&t);
    lab.on_mac(&t, true);
    let ran = lab.row(&t).turn;
    lab.set(&t, Some(lab.on()));
    lab.ends(&t);
    let row = lab.row(&t);
    assert!(!row.turn_in_vm && !row.holds_work && row.turn_placed_in_vm.is_some() && row.turn_placed_in_vm == ran, "the premise: only where it was last placed says the VM: {row:?}");
    assert_eq!((lab.kept(&t), lab.with_helped(&t)), (Some(Kept::Vm), Some(Kept::Vm)), "idle");
    lab.wanted(&t);
    assert_eq!(lab.with_helped(&t), Some(Kept::Vm), "its next not placed yet");
    lab.ends(&t);
    assert_eq!(lab.with_helped(&t), Some(Kept::Vm), "its next over, placed nowhere");

    // Begun by its node, which says the VM or not.
    for (in_vm, kept) in [(true, Some(Kept::Vm)), (false, None)] {
        lab.begun(&t, in_vm);
        assert_eq!((lab.row(&t).turn_placed_in_vm.is_some(), lab.with_helped(&t)), (in_vm, kept), "begun in the VM: {in_vm}");
        lab.ends(&t);
        assert_eq!(lab.with_helped(&t), kept, "and that one over");
    }

    lab.set(&t, Some(lab.vm()));
    lab.wanted(&t);
    lab.on_mac(&t, true);
    lab.set(&t, Some(lab.on()));
    lab.ends(&t);
    assert_eq!(lab.with_helped(&t), Some(Kept::Vm), "the premise: left there again");
    lab.wanted(&t);
    lab.on_mac(&t, false);
    assert_eq!(lab.with_helped(&t), None, "placed on the machine");
    lab.ends(&t);
    assert_eq!(lab.with_helped(&t), None, "and between turns");
}

/// A row kept before where its last VM turn was placed was: it reads, says
/// none, and is written without it, so an older hub reads what this one does.
#[test]
fn a_row_from_before_the_last_vm_turn_was_kept_says_none() {
    let mut lab = lab();
    let t = lab.thread(None);
    let row = serde_json::to_value(lab.row(&t)).unwrap();
    assert!(row.get("turn_placed_in_vm").is_none(), "left out where none: {row}");
    let read: Thread = serde_json::from_value(row).unwrap();
    assert_eq!(read.turn_placed_in_vm, None);
}

/// No job runs on the machine for an idle thread its last turn's background
/// work alone holds in a VM: it is told so, and what lets go of it. That work
/// over, what is left of that turn holds it there still. One whose turn is in the VM, one set to run there, and one a thread in a VM
/// asks for, are told what they always were.
#[test]
fn a_job_refused_for_work_left_in_a_vm_says_it_is_that_work() {
    let mut lab = lab();
    let t = lab.thread(Some(lab.vm()));
    let job = Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: t.clone(), command: "ls".into(), place: None, sandbox: None, notify_on_end: None, node: None, folder: None, if_allowed: false });
    let why = |lab: &mut Lab, by: Actor| match lab.w.refused(by, job.clone()) {
        Rejected::NotAllowed { reason } => reason,
        other => panic!("{other:?}"),
    };
    let (member, me) = (lab.w.member(), World::agent(&t));
    let always = ISOLATED;
    lab.wanted(&t);
    lab.on_mac(&t, true);
    lab.works(&t, true, None);
    lab.set(&t, Some(lab.on()));
    assert_eq!(why(&mut lab, member.clone()), always, "its turn is in the VM");
    lab.ends(&t);
    assert!(lab.row(&t).turn_in_vm && lab.row(&t).holds_work, "the premise: only its work is");
    for by in [member.clone(), me] {
        let said = why(&mut lab, by);
        assert!(said.contains("Background work") && said.contains("until it finishes") && said.contains("next turn starts outside"), "{said}");
    }
    lab.set(&t, Some(lab.vm()));
    assert_eq!(why(&mut lab, member.clone()), always, "set to run in the VM");
    lab.set(&t, Some(lab.on()));
    lab.works(&t, false, None);
    assert_eq!(why(&mut lab, member.clone()), LEFT_IN_VM, "its work over");
    lab.wanted(&t);
    lab.on_mac(&t, false);
    lab.goes_ahead(member, job.clone(), "a turn of it on the machine");
}

/// An idle thread whose last turn ran in a VM, set to run on a machine since,
/// has no command run for it on any: neither its own, nor another that takes
/// remote commands, whoever starts it, until a turn of it is placed outside
/// the VM. A cloud sandbox job touching no machine is no such command.
#[test]
fn a_thread_left_in_a_vm_runs_no_command_on_any_machine_until_a_turn_is_placed_outside() {
    for to_studio in [false, true] {
        let mut lab = lab();
        let (mac, studio) = (lab.mac.clone(), lab.studio());
        let then = if to_studio { &studio } else { &mac };
        let t = lab.thread(None);
        lab.leaves_in_vm(&t, then);
        let jobs = [("local", job_on(&t, None)), ("on the VM's host", job_on(&t, Some(&mac))), ("on another machine", job_on(&t, Some(&studio)))];
        let held = |lab: &mut Lab, when: &str| {
            for by in [lab.w.member(), World::agent(&t)] {
                for (what, job) in &jobs {
                    assert_eq!(lab.not_allowed(by.clone(), job.clone(), what), LEFT_IN_VM, "{when}, {what}, by {by:?}");
                }
            }
        };
        held(&mut lab, "idle");
        let Command::JobStart(cloud) = job_on(&t, None) else { unreachable!() };
        let cloud = Command::JobStart(JobStart { sandbox: Some(JobSandbox { upload: false, ..JobSandbox::default() }), ..cloud });
        if let Err(refused) = lab.w.send(lab.w.member(), cloud) {
            assert!(!refused.to_string().contains("Isolated VM"), "touching no machine: {refused}");
        }
        lab.wanted(&t);
        held(&mut lab, "its next turn not placed yet");
        lab.ends(&t);
        held(&mut lab, "that turn over, placed nowhere");

        lab.wanted(&t);
        lab.on_node(&t, then, false);
        for by in [lab.w.member(), World::agent(&t)] {
            for (what, job) in &jobs {
                lab.goes_ahead(by.clone(), job.clone(), what);
            }
        }
        lab.ends(&t);
        lab.goes_ahead(lab.w.member(), job_on(&t, Some(if to_studio { &mac } else { &studio })), "and between turns");
    }
}

/// A Hive left in a VM runs no command on a machine for a worker outside it,
/// and starts and moves no thread on another machine, itself included. One on
/// the bare machine, as the member, runs none for a worker left in a VM, but
/// either moves it onto a machine: the turn placed there is what lets go of it.
#[test]
fn a_caller_left_in_a_vm_puts_nothing_on_another_machine_and_one_outside_moves_whom_it_left() {
    let mut lab = lab();
    let (mac, studio) = (lab.mac.clone(), lab.studio());
    let web = lab.w.project("Web");
    let hive = lab.w.hive(&web);
    let workhorse = lab.w.project_role(&web, ProjectRole::Workhorse);
    let worker = lab.w.thread(Some(&web), "Builds it");
    lab.set(&worker, Some(ExecTarget::Node { node: studio.clone() }));
    lab.wanted(&worker);
    lab.on_node(&worker, &studio, false);
    lab.ends(&worker);
    let to = |thread: &ThreadId, node: &NodeId| Command::ThreadSetTarget(ThreadSetTarget { thread: thread.clone(), target: Some(ExecTarget::Node { node: node.clone() }), continue_with: None });
    let there = Command::ThreadCreate(ThreadCreate { role: Some(workhorse), target: Some(ExecTarget::Node { node: studio.clone() }), ..new_thread(Some(&web), "Print quotes") });

    lab.leaves_in_vm(&hive, &mac);
    let me = World::agent(&hive);
    for (what, node) in [("on the worker's machine", None), ("on another", Some(&mac))] {
        assert_eq!(lab.not_allowed(me.clone(), job_on(&worker, node), what), LEFT_IN_VM, "{what}");
    }
    for (what, command) in [("a thread there", there.clone()), ("its worker moved", to(&worker, &mac)), ("itself moved", to(&hive, &studio))] {
        assert_eq!(lab.not_allowed(me.clone(), command, what), VM_CONFINED, "{what}");
    }

    // Its next turn on the machine: it does each.
    lab.wanted(&hive);
    lab.on_mac(&hive, false);
    lab.goes_ahead(me.clone(), job_on(&worker, None), "for its worker");
    lab.goes_ahead(me.clone(), there, "a thread there");

    // Its worker left in the VM: no command for it, but moved out by it, or
    // by the member.
    for by in [me.clone(), lab.w.member()] {
        lab.leaves_in_vm(&worker, &mac);
        for (what, node) in [("on its machine", None), ("on another", Some(&studio))] {
            assert_eq!(lab.not_allowed(me.clone(), job_on(&worker, node), what), ITS_THREAD_LEFT_IN_VM, "{what}");
        }
        lab.w.ok(by.clone(), to(&worker, &studio));
        assert_eq!(lab.not_allowed(me.clone(), job_on(&worker, None), "moved"), ITS_THREAD_LEFT_IN_VM, "moved, no turn of it there yet");
        lab.wanted(&worker);
        lab.on_node(&worker, &studio, false);
        assert!(lab.row(&worker).turn_placed_in_vm.is_none(), "moved by {by:?}");
        lab.goes_ahead(me.clone(), job_on(&worker, None), "a turn of it there");
        lab.ends(&worker);
    }
}

/// A project whose work runs on `on`, its Hive left in the machine's VM and set
/// to run on the machine itself since, and its workers' role.
fn left_hive(lab: &mut Lab, on: &NodeId) -> (ProjectId, ThreadId, RoleId) {
    let mac = lab.mac.clone();
    let web = lab.w.project("Web");
    lab.w.ok(lab.w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: web.clone(), target: Some(ExecTarget::Node { node: on.clone() }) }));
    let hive = lab.w.hive(&web);
    lab.leaves_in_vm(&hive, &mac);
    let workhorse = lab.w.project_role(&web, ProjectRole::Workhorse);
    (web, hive, workhorse)
}

fn place_of(lab: &Lab, node: &NodeId) -> PlaceId {
    lab.w.store.all::<Place>().unwrap().into_iter().find(|p| p.node.as_ref() == Some(node)).expect("the machine's place").id
}

fn threads(lab: &Lab) -> Vec<ThreadId> {
    lab.w.store.all::<Thread>().unwrap().into_iter().map(|t| t.id).collect()
}

/// Every thread made since `before` runs in the machine's VM.
fn all_in_the_vm(lab: &Lab, before: &[ThreadId], what: &str) {
    for made in threads(lab).into_iter().filter(|t| !before.contains(t)) {
        assert_eq!((lab.row(&made).target, lab.kept(&made)), (Some(lab.vm()), Some(Kept::Vm)), "{what}: {:?}", lab.row(&made));
    }
}

/// A thread left in a VM starts none outside it, on that VM's own machine no
/// more than on another: one it names is refused, and one it would inherit,
/// from its project or a discussion's target, runs in the VM. It names no
/// folder of that machine for one there, which would be shared into the VM, nor
/// pins itself to the machine. A helper its harness starts is in the VM too.
#[test]
fn a_thread_left_in_a_vm_starts_no_thread_on_any_machine_its_own_included() {
    for to_studio in [false, true] {
        let mut lab = lab();
        let (mac, studio) = (lab.mac.clone(), lab.studio());
        let on = if to_studio { studio.clone() } else { mac.clone() };
        let (web, hive, workhorse) = left_hive(&mut lab, &on);
        let me = World::agent(&hive);
        let create = |target: Option<ExecTarget>| ThreadCreate { role: Some(workhorse.clone()), target, ..new_thread(Some(&web), "Print quotes") };
        let before = threads(&lab);
        for named in [ExecTarget::Node { node: mac.clone() }, ExecTarget::Node { node: studio.clone() }, ExecTarget::SandboxAuto] {
            assert_eq!(lab.not_allowed(me.clone(), Command::ThreadCreate(create(Some(named.clone()))), "named"), VM_CONFINED, "{named:?}");
        }
        for place in [&mac, &studio] {
            let there = ThreadCreate { place: Some(place_of(&lab, place)), ..create(None) };
            let _ = lab.w.send(me.clone(), Command::ThreadCreate(there));
            all_in_the_vm(&lab, &before, "at a machine's place");
        }
        let inherited: ThreadId = made(&lab.w.ok(me.clone(), Command::ThreadCreate(create(None))));
        assert_eq!(lab.row(&inherited).target, Some(lab.vm()), "inherited, its project on {on}");
        let folder = ThreadCreate { folder: Some("/srv/private".into()), ..create(None) };
        assert!(lab.not_allowed(me.clone(), Command::ThreadCreate(folder), "a folder").contains("runs isolated"));

        let other = lab.w.project("Books");
        lab.w.ok(lab.w.member(), Command::ProjectSetDiscussionTarget(ProjectSetDiscussionTarget { project: other.clone(), target: Some(ExecTarget::Node { node: on.clone() }) }));
        let open = DiscussionCreate { project: other, title: "Run this".into(), first_message: "ls".into(), mentions: Vec::new(), from_thread: None };
        lab.w.ok(me.clone(), Command::DiscussionCreate(open));
        all_in_the_vm(&lab, &before, "threads and a discussion");

        let pin = Command::ThreadPinPlace(ThreadPinPlace { thread: hive.clone(), place: Some(place_of(&lab, &mac)) });
        assert_eq!(lab.not_allowed(me.clone(), pin, "pinned to the machine it is set to"), LEFT_MOVES_NOTHING);

        // Its next turn wanted, and not placed yet: held still, and so is a
        // helper its harness starts.
        lab.wanted(&hive);
        assert_eq!(lab.not_allowed(me.clone(), Command::ThreadCreate(create(Some(lab.on()))), "wanted"), VM_CONFINED);
        let helps = lab.helper_of(&hive);
        assert_eq!((lab.row(&helps).target, lab.kept(&helps)), (Some(lab.vm()), Some(Kept::Vm)), "its helper");

        // Placed on the machine: each as from any thread there.
        lab.on_mac(&hive, false);
        let there: ThreadId = made(&lab.w.ok(me.clone(), Command::ThreadCreate(create(Some(lab.on())))));
        assert_eq!((lab.row(&there).target, lab.kept(&there)), (Some(lab.on()), None));
        let inherited: ThreadId = made(&lab.w.ok(me, Command::ThreadCreate(create(None))));
        assert_eq!((lab.row(&inherited).target, lab.kept(&inherited)), (None, None));
    }
}

/// Nor does it by a task: one it files for a machine, or a machine's place, is
/// refused, and one naming neither is pinned to its VM, whatever its worker's
/// project runs on. It dispatches, hands on, moves and adds a machine's place
/// to none that would run outside a VM.
#[test]
fn a_thread_left_in_a_vm_puts_no_task_on_any_machine() {
    for to_studio in [false, true] {
        let mut lab = lab();
        let (mac, studio) = (lab.mac.clone(), lab.studio());
        let on = if to_studio { studio.clone() } else { mac.clone() };
        let (web, hive, workhorse) = left_hive(&mut lab, &on);
        let me = World::agent(&hive);
        let ship = lab.w.outcome(&web, "Ship");
        let role = Holder::Agent { role: Some(workhorse.clone()) };
        let file = |title: &str| ItemFile { project: Some(web.clone()), holder: Some(role.clone()), auto_dispatch: Some(true), ..item_under(&ship, title) };
        let wait = |on: WaitOn| NewWait { on, stuck_after: None, when: None, on_skip: Default::default() };
        let needs = |place: PlaceId| WaitOn::Needs { of: Needs::Place { place } };

        // The member's own, not started: for it to put somewhere.
        let (plain, _) = lab.w.file(lab.w.member(), ItemFile { auto_dispatch: Some(false), ..file("Plain") });
        let before = threads(&lab);
        for node in [&mac, &studio] {
            let place = place_of(&lab, node);
            let named = ItemFile { target: Some(ExecTarget::Node { node: node.clone() }), ..file("Named") };
            let at = ItemFile { place: Some(place.clone()), ..file("At its place") };
            let needing = ItemFile { waits_on: vec![wait(needs(place.clone()))], ..file("Needs its place") };
            for command in [named, at, needing] {
                let what = command.title.clone();
                assert_eq!(lab.not_allowed(me.clone(), Command::ItemFile(command), &what), VM_CONFINED, "{what}, {node}");
            }
            let add = Command::ItemWait(ItemWait { item: plain.clone(), on: vec![wait(needs(place))], replace: false });
            assert_eq!(lab.not_allowed(me.clone(), add, "a place added"), VM_CONFINED, "{node}");
        }
        let (unnamed, _) = lab.w.file(me.clone(), file("Names none"));
        assert_eq!(lab.w.item(&unnamed).target, Some(lab.vm()), "pinned to its VM, its project on {on}");
        all_in_the_vm(&lab, &before, "filed");

        // Dispatched, at a target named or none; handed on; moved.
        let batch = |action: BatchAction, target: Option<ExecTarget>, auto: Option<bool>| {
            Command::ItemBatch(ItemBatch { retention_sources: Default::default(), project: Some(web.clone()), action, items: vec![plain.clone()], role: Some(workhorse.clone()), lease_ms: None, reason: None, recheck_condition: None, auto_dispatch: auto, note: None, prompt: None, target })
        };
        let hold = |auto: Option<bool>| Command::ItemHold(ItemHold { retention_sources: Default::default(), item: plain.clone(), holder: role.clone(), note: None, epoch: None, auto_dispatch: auto, target: None, clear_target: false, handoff: None, handoff_post: None });
        let books = lab.w.project("Books");
        lab.w.ok(lab.w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: books.clone(), target: Some(ExecTarget::Node { node: on.clone() }) }));
        let moves = [
            ("dispatched", batch(BatchAction::Dispatch, None, None)),
            ("dispatched there", batch(BatchAction::Dispatch, Some(ExecTarget::Node { node: on.clone() }), None)),
            ("held in a batch", batch(BatchAction::Hold, None, Some(true))),
            ("handed on", hold(Some(true))),
            ("handed back", hold(None)),
            ("moved", Command::ItemMove(ItemMove { item: plain.clone(), outcome: None, project: Some(books), rank: None })),
        ];
        for (what, command) in moves {
            match lab.w.send(me.clone(), command) {
                Err(refused) => assert!(refused.to_string().contains(VM_CONFINED), "{what}: {refused}"),
                Ok(Applied { output: Output::Batched { results, .. }, .. }) => {
                    assert!(!results[0].ok && results[0].error.as_deref().is_some_and(|why| why.contains(VM_CONFINED)), "{what}: {results:?}");
                }
                Ok(applied) => panic!("{what}: taken: {:?}", applied.output),
            }
        }
        all_in_the_vm(&lab, &before, "dispatched, handed on or moved");
        assert_eq!((lab.w.item(&plain).claim, lab.w.item(&plain).project), (None, Some(web.clone())));

        // A turn of it on the machine: its worker starts where the project says.
        lab.wanted(&hive);
        lab.on_mac(&hive, false);
        let before = threads(&lab);
        lab.w.ok(me, batch(BatchAction::Dispatch, None, None));
        let started: Vec<ThreadId> = threads(&lab).into_iter().filter(|t| !before.contains(t)).collect();
        assert_eq!(started.len(), 1);
        assert_eq!((lab.row(&started[0]).target, lab.kept(&started[0])), (None, None));
    }
}

/// A thread in a VM, only set to run in one while its turn is on the machine,
/// or left in one, adds a machine's place to no task filed already: nothing
/// pins that task to a VM, so its worker would start there. Refused at once,
/// the task as it was. One it files at such a place is pinned to its VM.
#[test]
fn a_thread_held_to_a_vm_adds_no_machines_place_to_a_task_filed_already() {
    for how in ["in a VM", "set to run in one", "left in one"] {
        let mut lab = lab();
        let (mac, studio) = (lab.mac.clone(), lab.studio());
        let web = lab.w.project("Web");
        let hive = lab.w.hive(&web);
        match how {
            "in a VM" => lab.in_the_vm(&hive),
            "left in one" => lab.leaves_in_vm(&hive, &mac),
            _ => {
                lab.set(&hive, Some(lab.on()));
                lab.wanted(&hive);
                lab.on_mac(&hive, false);
                lab.set(&hive, Some(lab.vm()));
                assert!(!lab.row(&hive).turn_in_vm && lab.row(&hive).turn_placed_in_vm.is_none(), "the premise: its target alone says the VM");
            }
        }
        let me = World::agent(&hive);
        let ship = lab.w.outcome(&web, "Ship");
        let role = Holder::Agent { role: Some(lab.w.project_role(&web, ProjectRole::Workhorse)) };
        let file = |title: &str| ItemFile { project: Some(web.clone()), holder: Some(role.clone()), auto_dispatch: Some(false), ..item_under(&ship, title) };
        let (plain, _) = lab.w.file(lab.w.member(), file("Plain"));
        let before = lab.w.item(&plain);
        for node in [&mac, &studio] {
            let place = place_of(&lab, node);
            let needs = WaitOn::Needs { of: Needs::Place { place: place.clone() } };
            let wait = NewWait { on: needs.clone(), stuck_after: None, when: None, on_skip: Default::default() };
            let waits = [
                Command::ItemWait(ItemWait { item: plain.clone(), on: vec![wait], replace: false }),
                Command::WaitAdd(WaitAdd { waiter: Waiter::Item { item: plain.clone() }, on: needs, why: "It builds there".into(), stuck_after: None, retention_sources: Vec::new() }),
            ];
            for command in waits {
                let name = command.name();
                assert_eq!(lab.not_allowed(me.clone(), command, name), VM_CONFINED, "{how}, `{name}`, {node}");
            }
            if how != "left in one" {
                let (filed, _) = lab.w.file(me.clone(), ItemFile { place: Some(place), ..file(&format!("At {node}")) });
                assert_eq!(lab.w.item(&filed).target, Some(lab.vm()), "{how}: filed at {node}");
            }
        }
        let now = lab.w.item(&plain);
        assert_eq!((now.waits_on.len(), now.placed_by, now.target), (0, before.placed_by, None), "{how}: as it was");
    }
}

/// Each way a Hive hands on, or changes, a task the member filed at a machine's
/// place, or needing it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Hands {
    Hold,
    BatchHold,
    /// Held for nobody yet, so nothing says who would start on it.
    BatchHoldNobodys,
    BatchReclaim,
    ItemWait,
    WaitAdd,
}

const HANDS: [Hands; 6] = [Hands::Hold, Hands::BatchHold, Hands::BatchHoldNobodys, Hands::BatchReclaim, Hands::ItemWait, Hands::WaitAdd];

/// Where a task's project, its worker's role and the task itself are set to run.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Set {
    Nowhere,
    Vm,
    Machine,
    Sandbox,
}

impl Set {
    fn target(self, lab: &Lab) -> Option<ExecTarget> {
        match self {
            Set::Nowhere => None,
            Set::Vm => Some(lab.vm()),
            Set::Machine => Some(lab.on()),
            Set::Sandbox => Some(ExecTarget::SandboxAuto),
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Runs {
    project: Set,
    role: Set,
    task: Set,
}

/// How the Hive that hands it on is held to the VM.
#[derive(Clone, Copy, Debug, PartialEq)]
enum HeldBy {
    Inside,
    Left,
    /// A helper of the Hive's, in its role: its own row says nothing of the VM
    /// its Hive is in.
    Helping,
}

/// A task that names a machine's place is a thread's in a VM to hand on, or to
/// give that place, only where its worker runs in an Isolated VM: in a project
/// set to run there it does, though the place is the machine's. In one set to
/// run nowhere, or on the machine, it would not, and each is refused, the task
/// as it was. So is each from a thread only left in the VM, whatever its
/// project.
#[test]
fn a_task_at_a_machines_place_is_handed_on_from_a_vm_only_to_a_worker_in_one() {
    let mut started = 0;
    for hands in HANDS {
        for needs in [false, true] {
            for project in [Set::Vm, Set::Nowhere, Set::Machine] {
                for by in [HeldBy::Inside, HeldBy::Left] {
                    let runs = Runs { project, role: Set::Nowhere, task: Set::Nowhere };
                    let took = hands_on(hands, needs, runs, by);
                    assert_eq!(took.is_some(), project == Set::Vm && by == HeldBy::Inside, "{hands:?}, needs the place {needs}, {runs:?}, {by:?}");
                    started += usize::from(took == Some(true));
                }
            }
        }
    }
    assert!(started > 0, "the premise: some worker was started by it");
}

/// Where that worker runs is the task's own target's to say, else its role's,
/// else its project's: each is weighed, in that order. One held for nobody has
/// no role to say.
#[test]
fn where_a_task_at_a_machines_place_would_run_is_weighed_by_its_own_target_then_its_roles() {
    for hands in HANDS {
        for (project, role, task) in [
            (Set::Nowhere, Set::Vm, Set::Nowhere),
            (Set::Machine, Set::Vm, Set::Nowhere),
            (Set::Vm, Set::Machine, Set::Nowhere),
            (Set::Nowhere, Set::Nowhere, Set::Vm),
            (Set::Machine, Set::Machine, Set::Vm),
            (Set::Vm, Set::Nowhere, Set::Machine),
            (Set::Vm, Set::Vm, Set::Machine),
            (Set::Vm, Set::Vm, Set::Sandbox),
        ] {
            let runs = Runs { project, role, task };
            let of_role = if hands == Hands::BatchHoldNobodys { Set::Nowhere } else { role };
            let says = [task, of_role, project].into_iter().find(|set| *set != Set::Nowhere);
            let took = hands_on(hands, false, runs, HeldBy::Inside);
            assert_eq!(took.is_some(), says == Some(Set::Vm), "{hands:?}, {runs:?}");
        }
    }
}

/// A thread only left in a VM, or that helps one there, gives no machine's
/// place to a task, and hands on none at one, though the task names a target of
/// its own, which wins over the place's: the machine, a cloud sandbox or the VM.
#[test]
fn a_thread_left_or_helping_in_a_vm_names_no_machines_place_whatever_the_tasks_target() {
    for by in [HeldBy::Left, HeldBy::Helping] {
        for hands in HANDS {
            for needs in [false, true] {
                for task in [Set::Nowhere, Set::Machine, Set::Sandbox, Set::Vm] {
                    let runs = Runs { project: Set::Vm, role: Set::Nowhere, task };
                    assert_eq!(hands_on(hands, needs, runs, by), None, "{hands:?}, needs the place {needs}, {runs:?}, {by:?}");
                }
            }
        }
    }
}

/// Whether `hands` is taken, and then whether it started a worker, which is in
/// the VM.
fn hands_on(hands: Hands, needs: bool, runs: Runs, by: HeldBy) -> Option<bool> {
    let what = format!("{hands:?}, needs the place {needs}, {runs:?}, its Hive {by:?}");
    let (mut lab, path) = match by {
        HeldBy::Helping => {
            let (lab, path) = lab_on_disk(&format!("hands-{hands:?}-{needs}-{:?}", runs.task));
            (lab, Some(path))
        }
        _ => (lab(), None),
    };
    let mac = lab.mac.clone();
    let place = place_of(&lab, &mac);
    let web = lab.w.project("Web");
    let target = runs.project.target(&lab);
    lab.w.ok(lab.w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: web.clone(), target }));
    let hive = lab.w.hive(&web);
    let workhorse = lab.w.project_role(&web, ProjectRole::Workhorse);
    if let Some(target) = runs.role.target(&lab) {
        let update: Command = serde_json::from_value(serde_json::json!({ "name": "role.update", "args": { "role": workhorse, "target": target } })).expect("a role's target");
        lab.w.ok(lab.w.member(), update);
    }
    let ship = lab.w.outcome(&web, "Ship");
    let role = Holder::Agent { role: Some(workhorse.clone()) };
    let needed = WaitOn::Needs { of: Needs::Place { place: place.clone() } };
    let wait = NewWait { on: needed.clone(), stuck_after: None, when: None, on_skip: Default::default() };
    let gives = matches!(hands, Hands::ItemWait | Hands::WaitAdd);
    let (task, _) = lab.w.file(
        lab.w.member(),
        ItemFile {
            project: Some(web.clone()),
            holder: (hands != Hands::BatchHoldNobodys).then(|| role.clone()),
            auto_dispatch: Some(false),
            target: runs.task.target(&lab),
            place: (!needs).then(|| place.clone()),
            waits_on: if needs && !gives { vec![wait.clone()] } else { Vec::new() },
            ..item_under(&ship, "At its place")
        },
    );
    if hands == Hands::BatchReclaim {
        if !needs && runs.task == Set::Sandbox {
            // None claims one set to a sandbox for itself, its place being on
            // no sandbox: only a worker started on it has it, by its Hive
            // before the project was set to run in the VM, as one set to run
            // there starts none outside it.
            let to = |target: Option<ExecTarget>| Command::ProjectSetTarget(ProjectSetTarget { project: web.clone(), target });
            lab.w.ok(lab.w.member(), to(None));
            let start = ThreadCreate { role: Some(workhorse.clone()), target: runs.task.target(&lab), claim_item: Some(task.clone()), ..new_thread(Some(&web), "Has it") };
            lab.w.ok(World::agent(&hive), Command::ThreadCreate(start));
            lab.w.ok(lab.w.member(), to(runs.project.target(&lab)));
        } else {
            // One that needs the place is claimed only from there.
            let worker = lab.w.thread_in(&web, &workhorse, "Has it");
            lab.runs_on_mac(&worker);
            assert_eq!(lab.row(&worker).place.as_ref(), Some(&place), "{what}, the premise: it runs there");
            lab.w.claim(&worker, &task, HOUR).unwrap_or_else(|err| panic!("{what}: claimed: {err}"));
        }
        assert!(lab.w.item(&task).claim.is_some(), "{what}, the premise: claimed");
    }
    let caller = match by {
        HeldBy::Inside => {
            lab.in_the_vm(&hive);
            hive.clone()
        }
        HeldBy::Left => {
            lab.leaves_in_vm(&hive, &mac);
            hive.clone()
        }
        HeldBy::Helping => {
            let helps = lab.bare_helper_of(&hive);
            lab.in_the_vm(&hive);
            lab.asks_again(&hive, &helps);
            unsay(path.as_ref().expect("on disk"), &helps, &["turn_placed_in_vm"]);
            lab.names_the_machine(&helps, false);
            helps
        }
    };
    let batch = |action: BatchAction| Command::ItemBatch(ItemBatch { retention_sources: Default::default(), project: Some(web.clone()), action, items: vec![task.clone()], role: None, lease_ms: None, reason: None, recheck_condition: None, auto_dispatch: Some(true), note: None, prompt: None, target: None });
    let command = match hands {
        Hands::Hold => Command::ItemHold(ItemHold { retention_sources: Default::default(), item: task.clone(), holder: role, note: None, epoch: None, auto_dispatch: Some(true), target: None, clear_target: false, handoff: None, handoff_post: None }),
        Hands::BatchHold | Hands::BatchHoldNobodys => batch(BatchAction::Hold),
        Hands::BatchReclaim => batch(BatchAction::Reclaim),
        Hands::ItemWait => Command::ItemWait(ItemWait { item: task.clone(), on: vec![wait], replace: false }),
        Hands::WaitAdd => Command::WaitAdd(WaitAdd { waiter: Waiter::Item { item: task.clone() }, on: needed, why: "It builds there".into(), stuck_after: None, retention_sources: Vec::new() }),
    };
    let before = lab.w.item(&task);
    let made_before = threads(&lab);
    let refused = match lab.w.send(World::agent(&caller), command) {
        Ok(Applied { output: Output::Batched { results, .. }, .. }) => (!results[0].ok).then(|| format!("{results:?}")),
        Ok(_) => None,
        Err(why) => Some(why.to_string()),
    };
    if let Some(why) = refused {
        assert!(why.contains(VM_CONFINED), "{what}: {why}");
        let now = lab.w.item(&task);
        assert_eq!((now.auto_dispatch, now.claim, now.waits_on.len(), now.placed_by), (false, before.claim, before.waits_on.len(), before.placed_by), "{what}: as it was");
        assert_eq!(threads(&lab), made_before, "{what}: none started");
        return None;
    }
    if gives {
        assert_eq!(lab.w.item(&task).waits_on.len(), 1, "{what}: it needs that place now");
        return Some(false);
    }
    // Its turn over, the hub starts what it handed on: in the VM.
    lab.ends(&hive);
    let hives = lab.w.project_role(&web, ProjectRole::Hive);
    let workers: Vec<Thread> = threads(&lab).into_iter().filter(|t| !made_before.contains(t)).map(|t| lab.row(&t)).filter(|t| t.role.as_ref() != Some(&hives)).collect();
    for worker in &workers {
        assert_eq!(lab.kept(&worker.id), Some(Kept::Vm), "{what}: {worker:?}");
    }
    Some(!workers.is_empty())
}

/// A task a thread placed while on the machine, ready only once that thread is
/// in a VM, set to run in one, or was left in one, starts no worker on a
/// machine on that thread's word: it is turned off, for the member or a Hive
/// outside the VM to hand on.
#[test]
fn a_task_of_a_thread_held_to_a_vm_since_waits_for_another_word() {
    for how in ["left in one", "in a VM", "set to run in one"] {
        a_task_waits_for_another_word(how);
    }
}

fn a_task_waits_for_another_word(how: &str) {
    let mut lab = lab();
    let (mac, studio) = (lab.mac.clone(), lab.studio());
    let web = lab.w.project("Web");
    lab.w.ok(lab.w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: web.clone(), target: Some(ExecTarget::Node { node: studio }) }));
    let hive = lab.w.hive(&web);
    lab.set(&hive, Some(lab.on()));
    lab.wanted(&hive);
    lab.on_mac(&hive, false);
    let ship = lab.w.outcome(&web, "Ship");
    let role = Holder::Agent { role: Some(lab.w.project_role(&web, ProjectRole::Workhorse)) };
    let file = |title: &str| ItemFile { project: Some(web.clone()), ..item_under(&ship, title) };
    let (first, _) = lab.w.file(lab.w.member(), file("Draft it"));
    let after = WaitOn::Item { item: first.clone() };
    let waits = NewWait { on: after, stuck_after: None, when: None, on_skip: Default::default() };
    let (then, _) = lab.w.file(World::agent(&hive), ItemFile { holder: Some(role.clone()), auto_dispatch: Some(true), waits_on: vec![waits], ..file("Lay it out") });
    assert!(lab.w.item(&then).auto_dispatch && lab.w.item(&then).target.is_none(), "the premise");
    // Its turn over first: a task is left to the Hive that filed it while that
    // turn runs (`Item::placing`), and nothing starts it.
    lab.ends(&hive);
    match how {
        "in a VM" => lab.in_the_vm(&hive),
        "left in one" => lab.leaves_in_vm(&hive, &mac),
        _ => {
            lab.set(&hive, Some(lab.vm()));
            assert!(!lab.row(&hive).turn_in_vm && lab.row(&hive).turn_placed_in_vm.is_none(), "the premise: its target alone says the VM");
        }
    }

    let before = threads(&lab);
    lab.w.close(&first, "Drafted.");
    // Its Hive is told why, in a check-in of its own; no worker is made.
    let made: Vec<Thread> = threads(&lab).into_iter().filter(|t| !before.contains(t)).map(|t| lab.row(&t)).collect();
    let hives = lab.w.project_role(&web, ProjectRole::Hive);
    assert!(made.iter().all(|t| t.role.as_ref() == Some(&hives)), "{how}: none started: {made:?}");
    let told: Vec<String> = lab.w.store.all::<Thread>().unwrap().iter().flat_map(|t| &t.queued).map(|m| m.text.clone()).collect();
    assert!(told.iter().any(|text| text.contains("the thread that placed this task is held to an Isolated VM: until a turn of it starts outside one")), "{how}: its Hive told why: {told:?}");
    assert!(!lab.w.item(&then).auto_dispatch && lab.w.item(&then).claim.is_none(), "{how}: turned off: {:?}", lab.w.item(&then));

    lab.w.ok(lab.w.member(), Command::ItemHold(ItemHold { retention_sources: Default::default(), item: then.clone(), holder: role, note: None, epoch: None, auto_dispatch: Some(true), target: None, clear_target: false, handoff: None, handoff_post: None }));
    let worker = lab.w.item(&then).claim.expect("started on the member's word").thread;
    assert_eq!((lab.row(&worker).target, lab.kept(&worker)), (None, None));
}

/// A turn an older hub placed in a VM, running still as this one takes the
/// record over: its row says the turn is there, and not which it was. That is
/// kept as the turn ends, or as its work there does, so it is held as any
/// thread left in a VM until its next turn is placed outside.
#[test]
fn a_vm_turn_from_before_it_was_kept_which_it_was_is_held_past_its_end() {
    let (mut lab, path) = lab_on_disk("upgraded");
    let mac = lab.mac.clone();
    // How its turn goes: over; over, its work there after it; the same, with
    // nothing on its row naming a turn.
    for (what, works, named) in [("over", false, true), ("its work over after it", true, true), ("no turn named", true, false)] {
        let t = lab.thread(Some(lab.vm()));
        lab.wanted(&t);
        lab.on_mac(&t, true);
        let ran = lab.row(&t).turn;
        unsay(&path, &t, &["turn_placed_in_vm"]);
        let row = lab.row(&t);
        assert!(row.turn_in_vm && row.turn_placed_in_vm.is_none(), "{what}, the premise: {row:?}");
        lab.set(&t, Some(lab.on()));
        if works {
            lab.works(&t, true, None);
        }
        lab.ends(&t);
        if works {
            assert!(lab.row(&t).turn_in_vm && lab.row(&t).turn_placed_in_vm.is_none(), "{what}, the premise: at work there still");
            if !named {
                unsay(&path, &t, &["turn", "last_turn"]);
            }
            lab.works(&t, false, None);
        }
        let row = lab.row(&t);
        assert!(!row.turn_in_vm && row.turn_placed_in_vm.is_some(), "{what}: {row:?}");
        assert!(!named || row.turn_placed_in_vm == ran, "{what}: the turn that ran there: {row:?}");
        assert_eq!(lab.with_helped(&t), Some(Kept::Vm), "{what}");
        assert_eq!(lab.not_allowed(lab.w.member(), job_on(&t, Some(&mac)), what), LEFT_IN_VM, "{what}");
        lab.wanted(&t);
        assert_eq!(lab.with_helped(&t), Some(Kept::Vm), "{what}: its next not placed yet");
        lab.on_mac(&t, false);
        assert_eq!((lab.row(&t).turn_placed_in_vm, lab.with_helped(&t)), (None, None), "{what}: placed on the machine");
        lab.ends(&t);
        assert_eq!((lab.row(&t).turn_placed_in_vm, lab.with_helped(&t)), (None, None), "{what}: and between turns");
    }
}

/// Only a turn that was in a VM is ever said to have been: a turn placed, or
/// begun by its node, outside one, over a row an older hub wrote included,
/// leaves nothing of the kind as it ends.
#[test]
fn a_turn_outside_a_vm_is_never_said_to_have_been_in_one() {
    let (mut lab, path) = lab_on_disk("outside");
    let t = lab.thread(None);
    for begun in [false, true] {
        if begun {
            lab.begun(&t, false);
        } else {
            lab.wanted(&t);
            lab.on_mac(&t, false);
        }
        assert_eq!(lab.row(&t).turn_placed_in_vm, None, "begun by its node: {begun}");
        lab.ends(&t);
        assert_eq!(lab.row(&t).turn_placed_in_vm, None, "over, begun by its node: {begun}");
    }

    // An older hub's turn in the VM, its work there still as the next turn is
    // placed on the machine: neither that turn nor the work's end says it.
    let t = lab.thread(Some(lab.vm()));
    lab.wanted(&t);
    lab.on_mac(&t, true);
    lab.works(&t, true, None);
    unsay(&path, &t, &["turn_placed_in_vm"]);
    lab.set(&t, Some(lab.on()));
    lab.ends(&t);
    lab.wanted(&t);
    assert!(lab.row(&t).turn_in_vm, "the premise: held there until it is placed");
    lab.on_mac(&t, false);
    lab.works(&t, false, None);
    lab.ends(&t);
    let row = lab.row(&t);
    assert_eq!((row.turn_in_vm, row.turn_placed_in_vm), (false, None));
}

/// A turn let in for one provider's sandbox and set to run in another's before
/// the hub said it placed it: still to be sent, it is refused, nothing
/// written, so it is placed again where the thread runs now. One whose target
/// allows that provider still (`sandbox:auto`, itself named) goes on there.
#[test]
fn a_turn_set_to_another_providers_sandbox_is_not_started_in_the_first() {
    let mut lab = lab();
    let other = other_cloud(&mut lab);
    let of = |provider: &SandboxProviderId| ExecTarget::Sandbox { provider: provider.clone() };
    for (to, starts) in [(of(&other), false), (ExecTarget::SandboxAuto, true), (of(&lab.provider), true), (ExecTarget::SandboxChain { providers: vec![other.clone(), lab.provider.clone()] }, true)] {
        let t = lab.thread(Some(of(&lab.provider)));
        lab.wanted(&t);
        lab.set(&t, Some(to.clone()));
        let before = lab.row(&t);
        let start = TurnStart { message: Some("msg_unsent".into()), sandbox_provider: Some(lab.provider.clone()), ..lab.start(&t) };
        let said = lab.w.hub(Command::HubTurnStarted(start));
        if starts {
            assert!(said.is_ok(), "{to:?}: {said:?}");
            assert_eq!(lab.row(&t).turn_sandbox_provider.as_ref(), Some(&lab.provider), "{to:?}");
        } else {
            assert!(matches!(&said, Err(Rejected::Invalid { reason }) if *reason == format!("{}: {}", pill_record::TURN_PLACEMENT_REFUSED, pill_record::MOVED_OFF_SANDBOX)), "{to:?}: {said:?}");
            assert_eq!(lab.row(&t).rev, before.rev, "nothing written");
            // Its node running it already, it is taken, held in a sandbox.
            lab.in_sandbox(&t);
            assert_eq!(lab.kept(&t), Some(Kept::Sandbox));
        }
        lab.ends(&t);
    }
}

/// A turn in a cloud sandbox whose thread was set to run on the machine since
/// is no turn on that machine: it names no folder there for a thread it
/// starts, its own included. What its harness starts beside it is held in that
/// sandbox with it, but not set to run there: its later turns go to the machine
/// too. Its next turn, on the machine, names its own folder.
#[test]
fn a_sandbox_turn_set_to_the_machine_since_starts_nothing_in_its_folders() {
    // Said while its target allowed the sandbox, or after it did not.
    for said_first in [true, false] {
        let mut lab = lab();
        lab.w.ok(lab.w.member(), Command::NodeRemoteCommandsConfigure(NodeRemoteCommandsConfigure { node: lab.mac.clone(), enabled: true }));
        let web = lab.w.project("Web");
        let folder = "/srv/site";
        let talk: ThreadId = made(&lab.w.ok(lab.w.member(), Command::ThreadCreate(ThreadCreate { folder: Some(folder.into()), target: Some(ExecTarget::SandboxAuto), ..new_thread(Some(&web), "Set up") })));
        lab.wanted(&talk);
        if said_first {
            lab.in_sandbox(&talk);
        }
        lab.set(&talk, Some(lab.on()));
        if !said_first {
            lab.in_sandbox(&talk);
        }
        assert_eq!((lab.row(&talk).turn_in_sandbox, lab.row(&talk).folder.as_deref()), (said_first, Some(folder)), "the premise");
        let on = lab.on();
        let create = |folder: Option<&str>| Command::ThreadCreate(ThreadCreate { folder: folder.map(Into::into), target: Some(on.clone()), ..new_thread(Some(&web), "Print quotes") });
        for named in [folder, "/srv/site/quotes"] {
            let refused = lab.w.refused(World::agent(&talk), create(Some(named)));
            assert!(matches!(&refused, Rejected::NotAllowed { reason } if reason.contains("runs isolated")), "{named}, said first {said_first}: {refused:?}");
        }
        let helps = lab.helper_of(&talk);
        assert_eq!((lab.row(&helps).target, lab.with_helped(&helps)), (None, Some(Kept::Sandbox)), "said first {said_first}");

        lab.ends(&talk);
        lab.wanted(&talk);
        lab.on_mac(&talk, false);
        let made_there: ThreadId = made(&lab.w.ok(World::agent(&talk), create(Some(folder))));
        assert_eq!(lab.row(&made_there).folder.as_deref(), Some(folder), "on the machine, its own");
    }
}

/// A thread left in a VM, set to run on a machine since, reaches nothing on
/// that machine or another past a job either: it registers no file there, has
/// no connection checked, and asks for no folder of it nor for its remote
/// commands. So until a turn of it is placed outside, one only wanted no less.
#[test]
fn a_thread_left_in_a_vm_reaches_nothing_on_any_machine() {
    for to_studio in [false, true] {
        let mut lab = lab();
        let (mac, studio) = (lab.mac.clone(), lab.studio());
        let then = if to_studio { &studio } else { &mac };
        let t = lab.thread(None);
        lab.leaves_in_vm(&t, then);
        lab.reaches_nothing(&t, &[&mac, &studio], "idle");
        lab.wanted(&t);
        lab.reaches_nothing(&t, &[&mac, &studio], "its next turn not placed yet");
        lab.on_node(&t, then, false);
        lab.reaches_as_any(&t, then, "a turn of it there");
    }
}

/// What a thread left in a VM may use is the VM's, on the machine that turn
/// ran on, whatever it is set to run on since, until its next is placed. By a
/// row that names no machine to be left on, it has no runtime at all.
#[test]
fn a_thread_left_in_a_vm_has_the_vms_runtime_until_its_next_turn_is_placed() {
    let mut lab = lab();
    let (mac, studio) = (lab.mac.clone(), lab.studio());
    let t = lab.thread(None);
    lab.leaves_in_vm(&t, &studio);
    let runtime = |lab: &Lab, row: &Thread| pill_record::runtime_of(&lab.w.store, row).unwrap();
    let in_vm = Some(EffectiveRuntime::Vm { host_node: mac.clone() });
    for target in [Some(ExecTarget::Node { node: studio.clone() }), Some(lab.on()), Some(ExecTarget::SandboxAuto), Some(ExecTarget::Sandbox { provider: lab.provider.clone() }), None] {
        lab.set(&t, target.clone());
        let row = lab.row(&t);
        assert_eq!(runtime(&lab, &row), in_vm, "set to {target:?}");
        assert_eq!(runtime(&lab, &Thread { node: None, ..row }), None, "on no machine known, set to {target:?}");
    }
    lab.set(&t, Some(ExecTarget::Node { node: studio.clone() }));
    lab.wanted(&t);
    let row = lab.row(&t);
    assert_eq!(runtime(&lab, &row), in_vm, "its next not placed yet");
    lab.on_node(&t, &studio, false);
    let row = lab.row(&t);
    assert_eq!(runtime(&lab, &row), Some(EffectiveRuntime::Node { node: studio }));
}

/// A helper of a bare machine's, whose own row says that machine alone, given
/// a task by a parent in an Isolated VM: that parent's harness runs it in the
/// VM, so no job for it, or that it starts, runs on its machine or another.
/// Refused, never asked of the member. So through a helper of a helper, and
/// while the parent is only left in the VM. A turn of the parent's placed
/// outside does not let go of the run that goes on in the VM: a task given it
/// from there, at rest, does. So too one given its task before that was marked on
/// its row, held by whom it helps alone until that one is placed outside.
#[test]
fn a_bare_helper_given_a_task_from_a_vm_runs_no_job_on_any_machine() {
    for (deeper, left, marked) in [(false, false, true), (false, true, true), (true, false, true), (true, true, true), (false, false, false), (true, true, false)] {
        let what = format!("deeper {deeper}, its parent only left there {left}, marked {marked}");
        let (mut lab, path) = lab_on_disk(&format!("bare-helper-{deeper}-{left}-{marked}"));
        let (mac, studio) = (lab.mac.clone(), lab.studio());
        let parent = lab.thread(None);
        let helps = lab.bare_helper_of(&parent);
        let last = if deeper { lab.bare_helper_of(&helps) } else { helps.clone() };
        let jobs = [("its own", None), ("its machine, named", Some(&mac)), ("another", Some(&studio))];
        for (which, node) in jobs {
            lab.goes_ahead(lab.w.member(), job_on(&last, node), &format!("{what}, the premise, {which}"));
        }

        lab.in_the_vm(&parent);
        lab.asks_again(&parent, &helps);
        if deeper {
            lab.asks_again(&helps, &last);
        }
        if !marked {
            unsay(&path, &helps, &["turn_placed_in_vm"]);
            unsay(&path, &last, &["turn_placed_in_vm"]);
        }
        lab.names_the_machine(&last, marked);
        if left {
            lab.ends(&parent);
            lab.set(&parent, Some(lab.on()));
            let row = lab.row(&parent);
            assert!(row.turn_placed_in_vm.is_some() && !row.turn_in_vm, "{what}, the premise: {row:?}");
        }
        let asks = lab.w.store.all::<Ask>().unwrap().len();
        for (which, node) in jobs {
            for by in [lab.w.member(), World::agent(&last)] {
                assert_eq!(lab.not_allowed(by, job_on(&last, node), which), HELPS_IN_VM, "{what}, {which}");
            }
        }
        assert_eq!(lab.w.store.all::<Ask>().unwrap().len(), asks, "{what}: the member is not asked");
        assert_eq!(lab.with_helped(&last), Some(Kept::Vm), "{what}: as a View's action has it");

        if !left {
            lab.ends(&parent);
            lab.set(&parent, Some(lab.on()));
        }
        lab.wanted(&parent);
        lab.on_mac(&parent, false);
        for (which, node) in jobs {
            let why = if deeper { HELPS_IN_VM } else { LEFT_IN_VM };
            assert_eq!(lab.not_allowed(World::agent(&last), job_on(&last, node), which), why, "{what}, its run goes on, {which}");
        }
        lab.ends(&last);
        if deeper {
            lab.ends(&helps);
        }
        lab.asks_again(&parent, &helps);
        if deeper {
            lab.asks_again(&helps, &last);
        }
        lab.names_the_machine(&last, false);
        for (which, node) in jobs {
            lab.goes_ahead(World::agent(&last), job_on(&last, node), &format!("{what}, its parent on the machine, {which}"));
        }
    }
}

/// Such a helper gets out of the VM by nothing else it calls: it reaches
/// nothing of a machine, starts and moves no thread and files no task onto
/// one, and what it starts naming none runs in the VM. What it may use is the
/// VM's. The member moves it all the same, and a turn the hub places on its
/// machine is that machine's, though its parent is in the VM still.
#[test]
fn a_bare_helper_given_a_task_from_a_vm_puts_no_work_outside_it() {
    let mut lab = lab();
    let (mac, studio) = (lab.mac.clone(), lab.studio());
    let web = lab.w.project("Web");
    let parent = lab.w.hive(&web);
    let helps = lab.bare_helper_of(&parent);
    let runtime = |lab: &Lab| pill_record::runtime_of(&lab.w.store, &lab.row(&helps)).unwrap();
    assert_eq!(runtime(&lab), Some(EffectiveRuntime::Node { node: mac.clone() }), "the premise");
    lab.in_the_vm(&parent);
    lab.asks_again(&parent, &helps);
    lab.names_the_machine(&helps, true);
    let me = World::agent(&helps);

    lab.reaches_nothing(&helps, &[&mac, &studio], "given a task from the VM");
    assert_eq!(runtime(&lab), Some(EffectiveRuntime::Vm { host_node: mac.clone() }));
    let ship = lab.w.outcome(&web, "Ship");
    for node in [&mac, &studio] {
        let there = Some(ExecTarget::Node { node: node.clone() });
        let commands = [
            ("a thread there", Command::ThreadCreate(ThreadCreate { target: there.clone(), ..new_thread(Some(&web), "Print quotes") })),
            ("a task there", Command::ItemFile(ItemFile { project: Some(web.clone()), target: there.clone(), ..item_under(&ship, "Print quotes") })),
            ("a task at its place", Command::ItemFile(ItemFile { project: Some(web.clone()), place: Some(place_of(&lab, node)), ..item_under(&ship, "Print quotes") })),
            ("itself moved", Command::ThreadSetTarget(ThreadSetTarget { thread: helps.clone(), target: there, continue_with: Some("Go on".into()) })),
            ("itself pinned", Command::ThreadPinPlace(ThreadPinPlace { thread: helps.clone(), place: Some(place_of(&lab, node)) })),
        ];
        for (what, command) in commands {
            assert_eq!(lab.not_allowed(me.clone(), command, what), VM_CONFINED, "{what}, {node}");
        }
    }
    let before = threads(&lab);
    if let Err(refused) = lab.w.send(me.clone(), Command::ThreadCreate(new_thread(Some(&web), "Naming none"))) {
        panic!("one naming none: {refused}");
    }
    all_in_the_vm(&lab, &before, "naming none");
    let (task, _) = lab.w.file(me.clone(), ItemFile { project: Some(web.clone()), ..item_under(&ship, "Naming none") });
    assert_eq!(lab.w.item(&task).target, Some(lab.vm()), "pinned to its parent's VM");

    // Moved by the member, and back; a turn of its own, the hub's.
    lab.set(&helps, Some(ExecTarget::Node { node: studio.clone() }));
    lab.ends(&helps);
    lab.runs_on_mac(&helps);
    assert!(lab.row(&parent).turn_in_vm, "the premise: its parent in the VM still");
    for (what, node) in [("its own", None), ("another", Some(&studio))] {
        lab.goes_ahead(me.clone(), job_on(&helps, node), what);
    }
    assert_eq!(runtime(&lab), Some(EffectiveRuntime::Node { node: mac.clone() }));
    lab.reaches_as_any(&helps, &mac, "on the machine by the hub's word");
}

/// A helper given a task by a parent in an Isolated VM is held there for as
/// long as it runs, though its parent is moved to another machine, or a cloud
/// sandbox, and placed there meanwhile: nothing ends its run for that. So is
/// what its harness begins by itself after, which the hub never sent anywhere,
/// but for a turn another machine begins. Placed by the hub, it is let go of.
#[test]
fn a_helper_given_a_task_from_a_vm_is_held_as_its_parent_goes_elsewhere() {
    for to_sandbox in [false, true] {
        for elsewhere in [false, true] {
            let what = format!("its parent to a sandbox {to_sandbox}, its next begun elsewhere {elsewhere}");
            let mut lab = lab();
            let (mac, studio) = (lab.mac.clone(), lab.studio());
            let parent = lab.thread(None);
            let helps = lab.bare_helper_of(&parent);
            lab.in_the_vm(&parent);
            lab.asks_again(&parent, &helps);
            let turn = lab.row(&helps).turn;

            lab.ends(&parent);
            lab.set(&parent, Some(if to_sandbox { ExecTarget::SandboxAuto } else { ExecTarget::Node { node: studio.clone() } }));
            lab.wanted(&parent);
            if to_sandbox {
                lab.in_sandbox(&parent);
            } else {
                lab.on_node(&parent, &studio, false);
            }
            let now = lab.row(&parent);
            assert!(!now.turn_in_vm && now.turn_placed_in_vm.is_none(), "{what}, the premise: nothing of the parent says the VM: {now:?}");
            assert!(lab.row(&helps).state == ThreadState::Running && lab.row(&helps).turn == turn, "{what}, the premise: the same run");
            let held = |lab: &mut Lab, when: &str| {
                lab.reaches_nothing(&helps, &[&mac, &studio], &format!("{what}, {when}"));
                for node in [None, Some(&mac), Some(&studio)] {
                    for by in [lab.w.member(), World::agent(&helps)] {
                        assert_eq!(lab.not_allowed(by, job_on(&helps, node), when), LEFT_IN_VM, "{what}, {when}");
                    }
                }
                assert_eq!(lab.kept(&helps), Some(Kept::Vm), "{what}, {when}");
                assert_eq!(pill_record::runtime_of(&lab.w.store, &lab.row(&helps)).unwrap(), Some(EffectiveRuntime::Vm { host_node: mac.clone() }), "{what}, {when}");
            };
            held(&mut lab, "its run going on");

            lab.ends(&helps);
            if elsewhere {
                lab.set(&helps, Some(ExecTarget::Node { node: studio.clone() }));
                let begun = TurnBegun { thread: helps.clone(), person_waiting: false, node: Some(studio.clone()), sandbox_provider: None, sandbox_workspace: None, in_vm: false };
                lab.w.hub(Command::HubTurnBegun(begun)).unwrap();
                assert_eq!((lab.row(&helps).state, lab.row(&helps).turn_placed_in_vm), (ThreadState::Running, None), "{what}: begun on another machine");
                continue;
            }
            lab.begun(&helps, false);
            held(&mut lab, "a turn its harness began");
            lab.ends(&helps);
            lab.runs_on_mac(&helps);
            lab.goes_ahead(World::agent(&helps), job_on(&helps, None), &format!("{what}, placed by the hub"));
        }
    }
}

/// So is a helper a thread in a VM starts, from its first run: set to run on the
/// machine while it runs, and its parent placed elsewhere since, its harness is
/// in that VM still. As it is where its row named no machine as it was made and
/// that harness, on the VM's, begins another turn by itself. Let go of once the
/// hub places it outside.
#[test]
fn a_helper_a_vm_started_is_held_as_it_and_its_parent_go_elsewhere() {
    for nowhere in [false, true] {
        let what = format!("made at no machine {nowhere}");
        let (mut lab, path) = lab_on_disk(&format!("started-{nowhere}"));
        let (mac, studio) = (lab.mac.clone(), lab.studio());
        let parent = lab.thread(None);
        lab.in_the_vm(&parent);
        let helps = lab.helper_of(&parent);
        let made = lab.row(&helps);
        assert!(made.state == ThreadState::Running && made.target == Some(lab.vm()) && !made.turn_in_vm && made.turn_node.is_none(), "{what}, the premise: only its target says the VM: {made:?}");
        assert!(made.turn_placed_in_vm.is_some() && made.turn_placed_in_vm == lab.row(&parent).turn, "{what}: marked with its parent's turn: {made:?}");
        if nowhere {
            unsay(&path, &helps, &["node", "place"]);
            assert_eq!(lab.row(&helps).node, None, "the premise");
        }

        lab.set(&helps, Some(lab.on()));
        lab.ends(&parent);
        lab.set(&parent, Some(ExecTarget::Node { node: studio.clone() }));
        lab.wanted(&parent);
        lab.on_node(&parent, &studio, false);
        let now = lab.row(&parent);
        assert!(!now.turn_in_vm && now.turn_placed_in_vm.is_none(), "{what}, the premise: nothing of the parent says the VM: {now:?}");
        assert!(lab.row(&helps).state == ThreadState::Running && lab.row(&helps).turn == made.turn, "{what}, the premise: the same run");
        let held = |lab: &mut Lab, when: &str| {
            for node in [&mac, &studio] {
                for by in [lab.w.member(), World::agent(&helps)] {
                    assert_eq!(lab.not_allowed(by, job_on(&helps, Some(node)), when), LEFT_IN_VM, "{what}, {when}");
                }
            }
            assert_eq!(lab.kept(&helps), Some(Kept::Vm), "{what}, {when}");
            // In the VM of the machine its parent was in, though its row names none.
            lab.runs_in_vm_on(&helps, &mac, &format!("{what}, {when}"));
        };
        held(&mut lab, "its first run going on");

        lab.ends(&helps);
        lab.begun(&helps, false);
        assert_eq!(lab.row(&helps).node.as_ref(), Some(&mac), "{what}, the premise: begun on the VM's machine");
        held(&mut lab, "a turn its harness began");
        lab.reaches_nothing(&helps, &[&mac, &studio], &what);
        lab.ends(&helps);
        lab.runs_on_mac(&helps);
        assert_eq!((lab.row(&helps).turn_placed_in_vm, lab.kept(&helps)), (None, None), "{what}: placed by the hub");
        lab.goes_ahead(World::agent(&helps), job_on(&helps, None), &format!("{what}, placed by the hub"));
    }
}

/// Whom a helper is run by is not known where a thread it helps is not there,
/// or its line is a ring: it is held as in a VM. One the hub placed on its
/// machine is there, whoever it helped.
#[test]
fn a_helper_whose_line_is_not_known_is_held_as_in_a_vm() {
    for ring in [false, true] {
        let (mut lab, path) = lab_on_disk(&format!("line-{ring}"));
        let parent = lab.thread(None);
        let helps = lab.bare_helper_of(&parent);
        let raw = rusqlite::Connection::open(&path).unwrap();
        let up = if ring { helps.clone() } else { ThreadId::from_ulid(ulid::Ulid::new()) };
        let patch = |with: serde_json::Value| {
            assert_eq!(raw.execute("UPDATE r_thread SET body = json_patch(body, ?1) WHERE id = ?2", [with.to_string().as_str(), helps.as_str()]).unwrap(), 1);
        };
        patch(serde_json::json!({ "parent": { "thread": up, "as": "helper" } }));
        lab.goes_ahead(lab.w.member(), job_on(&helps, None), "placed on its machine");
        patch(serde_json::json!({ "turn_node": null }));
        assert_eq!(lab.not_allowed(lab.w.member(), job_on(&helps, None), "run by whom is not known"), HELPS_IN_VM, "a ring: {ring}");
        assert_eq!(pill_record::helps_in_vm(&lab.w.store, &lab.row(&helps)).unwrap(), pill_record::HelpsInVm::Unknown);
        assert_eq!(pill_record::runtime_of(&lab.w.store, &lab.row(&helps)).unwrap(), None, "nor what it may use");
        // Placed on its machine while it names a turn of one that is not there:
        // whether that turn was in a VM of that machine is not known.
        if !ring {
            let asked_in = pill_proto::IdGen::new().id::<TurnId>(7);
            patch(serde_json::json!({ "turn_node": lab.mac, "helper_of_turn": asked_in }));
            assert_eq!(pill_record::helps_in_vm(&lab.w.store, &lab.row(&helps)).unwrap(), pill_record::HelpsInVm::Unknown);
            assert_eq!(lab.with_helped(&helps), Some(Kept::Vm));
            patch(serde_json::json!({ "helper_of_turn": null }));
            assert_eq!(pill_record::helps_in_vm(&lab.w.store, &lab.row(&helps)).unwrap(), pill_record::HelpsInVm::No);
        }
    }
}

/// A line of helpers is looked through as far up as threads may nest, further
/// than a walk that only asks who reads (`HELPER_WALK_LIMIT`): one that is only
/// long is on the machine, and a VM at the top of it is still found.
#[test]
fn a_long_line_of_helpers_is_looked_through_to_its_top() {
    let mut lab = lab();
    let top = lab.thread(None);
    let mut line = vec![top.clone()];
    for depth in 1..=ROOT_DEPTH {
        let parent = Some(ThreadParent { thread: line[depth - 1].clone(), parent_as: ParentAs::Helper });
        line.push(made(&lab.w.ok(lab.w.member(), Command::ThreadCreate(ThreadCreate { parent, ..new_thread(None, "Helps") }))));
    }
    let deep = [1, HELPER_WALK_LIMIT, HELPER_WALK_LIMIT + 1, ROOT_DEPTH];
    let held = |lab: &Lab, depth: usize| pill_record::helps_in_vm(&lab.w.store, &lab.row(&line[depth])).unwrap();
    for depth in deep {
        assert_eq!(held(&lab, depth), pill_record::HelpsInVm::No, "{depth} deep, all of it on the machine");
    }
    lab.in_the_vm(&top);
    for depth in deep {
        assert_eq!(held(&lab, depth), pill_record::HelpsInVm::On(lab.mac.clone()), "{depth} deep, its top in the VM");
    }
}

/// A helper the hub said it placed on a VM's host, while it was asked for in
/// the turn that ran in that VM, is in the VM past that turn's end too, for as
/// long as its own goes on.
#[test]
fn a_helper_asked_for_in_a_vm_turn_is_held_past_that_turns_end() {
    let mut lab = lab();
    let parent = lab.thread(None);
    let helps = lab.bare_helper_of(&parent);
    lab.in_the_vm(&parent);
    lab.asks_again(&parent, &helps);
    lab.on_mac(&helps, false);
    let row = lab.row(&helps);
    assert!(row.turn_node.as_ref() == Some(&lab.mac) && row.helper_of_turn == lab.row(&parent).turn, "the premise: {row:?}");
    assert_eq!(lab.not_allowed(lab.w.member(), job_on(&helps, None), "in its parent's turn"), HELPS_IN_VM);
    lab.ends(&parent);
    assert!(!lab.row(&parent).turn_in_vm, "the premise: that turn over");
    assert_eq!(lab.with_helped(&helps), Some(Kept::Vm));
    assert_eq!(lab.not_allowed(lab.w.member(), job_on(&helps, None), "past it"), HELPS_IN_VM);
    lab.ends(&helps);
    lab.goes_ahead(lab.w.member(), job_on(&helps, None), "its own over, last placed on the machine");
}

/// `with` merged into `thread`'s row, as nothing the hub says would write it.
fn patch(path: &std::path::Path, thread: &ThreadId, with: serde_json::Value) {
    let raw = rusqlite::Connection::open(path).unwrap();
    assert_eq!(raw.execute("UPDATE r_thread SET body = json_patch(body, ?1) WHERE id = ?2", [with.to_string().as_str(), thread.as_str()]).unwrap(), 1);
}

/// A helper given a task from a VM is marked with its own turn, not its
/// parent's. So one it asks for in that turn, which the hub says it placed on
/// the VM's host, is held for as long as it runs: past that turn, past the one
/// of the parent in the VM, and as that one is placed on another machine. Let
/// go of as its own turn ends; or, marked itself as whom it helps is placed
/// outside, by its next.
#[test]
fn a_helpers_helper_is_held_by_the_vm_turn_its_parent_was_given() {
    for moves in [false, true] {
        let mut lab = lab();
        let studio = lab.studio();
        let (top, line) = lab.bare_line(2);
        let (middle, last) = (&line[0], &line[1]);
        lab.in_the_vm(&top);
        lab.asks_again(&top, middle);
        let row = lab.row(middle);
        assert!(row.turn.is_some() && row.turn_placed_in_vm == row.turn && row.turn != lab.row(&top).turn, "marked with its own turn: {row:?}");
        lab.asks_on_mac(middle, last);
        lab.held_on_mac(last, "whom it helps running, in the VM");
        lab.ends(middle);
        lab.held_on_mac(last, "past the turn it was asked for in");
        if moves {
            lab.moves_to(middle, &lab.mac.clone());
            lab.on_the_machine(middle, "whom it helps, placed outside the VM");
            lab.marked_itself(last, "whom it helps placed outside the VM");
            lab.runs_in_vm_on(last, &lab.mac, "whom it helps placed outside the VM");
            lab.let_go_by_its_next(last, "its next turn");
            continue;
        }
        lab.ends(&top);
        lab.held_on_mac(last, "past the VM's turn");
        lab.moves_to(&top, &studio);
        lab.held_on_mac(last, "the VM's thread on another machine");
        lab.ends(last);
        lab.on_the_machine(last, "its own turn over");
    }
}

/// So is one asked for by a helper a VM started: marked with its parent's turn
/// as it is made, and with its own from the first its harness begins by itself.
/// And by one still in its first run, which nothing marks anew before it ends.
#[test]
fn a_helpers_helper_is_held_by_the_vm_a_helper_was_started_in() {
    for begins in [true, false] {
        let what = |when: &str| format!("its parent's harness began the turn {begins}: {when}");
        let mut lab = lab();
        let studio = lab.studio();
        let top = lab.thread(None);
        lab.in_the_vm(&top);
        let middle = lab.helper_of(&top);
        lab.set(&middle, Some(lab.on()));
        let row = lab.row(&middle);
        assert!(row.turn_placed_in_vm.is_some() && row.turn_placed_in_vm == lab.row(&top).turn, "the premise: made with its parent's: {row:?}");
        if begins {
            lab.ends(&middle);
            lab.begun(&middle, false);
            let row = lab.row(&middle);
            assert!(row.turn_placed_in_vm == row.turn && !row.turn_in_vm && row.turn_node.is_none(), "marked with its own: {row:?}");
        }
        let last = lab.helper_of(&middle);
        lab.set(&last, Some(lab.on()));
        lab.placed_beside(&middle, &last);
        lab.held_on_mac(&last, &what("whom it helps running"));
        lab.ends(&middle);
        lab.held_on_mac(&last, &what("past the turn it was asked for in"));
        lab.ends(&top);
        lab.moves_to(&top, &studio);
        lab.held_on_mac(&last, &what("the VM's thread on another machine"));
        lab.ends(&last);
        lab.on_the_machine(&last, &what("its own turn over"));
    }
}

/// And as whom it helps is given another task there, or its harness begins
/// another turn by itself, and so is marked with that turn instead: one still
/// running from the turn before is marked itself, and let go of as any is.
#[test]
fn a_helpers_helper_is_held_as_whom_it_helps_goes_on_to_another_turn_in_the_vm() {
    for (placed, begins) in [(true, false), (false, false), (false, true)] {
        let what = |when: &str| format!("whom it helps placed in the VM {placed}, its next begun by its harness {begins}: {when}");
        let mut lab = lab();
        let top = lab.thread(None);
        lab.in_the_vm(&top);
        let middle = lab.helper_of(&top);
        lab.ends(&middle);
        if placed {
            lab.wanted(&middle);
            lab.on_mac(&middle, true);
        } else {
            lab.asks_again(&top, &middle);
        }
        lab.set(&middle, Some(lab.on()));
        let [last, over] = [(); 2].map(|()| lab.helper_of(&middle));
        for helps in [&last, &over] {
            lab.set(helps, Some(lab.on()));
            lab.placed_beside(&middle, helps);
        }
        lab.ends(&over);
        lab.ends(&middle);
        let before = lab.row(&middle).turn_placed_in_vm;
        lab.held_on_mac(&last, &what("past the turn it was asked for in"));
        if begins {
            // Woken as the other ended, or not, its harness begins the next.
            if lab.row(&middle).state == ThreadState::Running {
                lab.ends(&middle);
            }
            lab.begun(&middle, false);
        } else {
            lab.asks_again(&top, &middle);
        }
        let row = lab.row(&middle);
        assert!(row.turn.is_some() && row.turn_placed_in_vm == row.turn && row.turn_placed_in_vm != before, "{}: {row:?}", what("the premise"));
        lab.marked_itself(&last, &what("running on"));
        assert_eq!(lab.row(&over).turn_placed_in_vm, None, "{}", what("one over by then is not marked"));
        lab.on_the_machine(&over, &what("one over by then"));
        // Its harness, in the VM still, begins its next, though the hub had
        // placed the one before on the machine.
        lab.ends(&last);
        lab.begun(&last, false);
        lab.marked_itself(&last, &what("a turn its harness began"));
        lab.ends(&last);
        lab.runs_on_mac(&last);
        lab.on_the_machine(&last, &what("placed on the machine by the hub"));
    }
}

/// Nor is one let go of as the hub places whom it helps in the VM again, its
/// next turn there: one deep, or two. Nor as it places that one on the machine
/// itself.
#[test]
fn a_helper_is_held_as_the_hub_places_whom_it_helps_in_the_vm_again() {
    for deep in [false, true] {
        for in_vm in [true, false] {
            let what = |when: &str| format!("deep {deep}, placed in the VM again {in_vm}: {when}");
            let mut lab = lab();
            let (top, line) = lab.bare_line(2);
            let (up, last) = if deep { (&line[0], &line[1]) } else { (&top, &line[0]) };
            lab.in_the_vm(&top);
            if deep {
                lab.asks_again(&top, up);
                lab.on_mac(up, true);
            }
            lab.asks_on_mac(up, last);
            lab.ends(up);
            lab.held_on_mac(last, &what("past the turn it was asked for in"));
            lab.wanted(up);
            lab.held_on_mac(last, &what("the next not placed yet"));
            lab.on_mac(up, in_vm);
            lab.marked_itself(last, &what("placed"));
            if in_vm {
                lab.ends(up);
                lab.moves_to(up, &lab.mac.clone());
                lab.marked_itself(last, &what("and on the machine since"));
            }
            lab.runs_in_vm_on(last, &lab.mac, &what("whom it helps on the machine"));
            lab.let_go_by_its_next(last, &what("its next turn"));
        }
    }
}

/// Nor as whom it helps waits on it by name, which is all a thread in the VM
/// need call: that takes the turn it was asked for in off its row. Under one on
/// the machine, it is as it was.
#[test]
fn a_helper_waited_on_by_name_from_a_vm_is_held_there() {
    for deep in [false, true] {
        for in_vm in [true, false] {
            let what = |when: &str| format!("deep {deep}, the top in the VM {in_vm}: {when}");
            let mut lab = lab();
            let (top, line) = lab.bare_line(2);
            let (up, last) = if deep { (&line[0], &line[1]) } else { (&top, &line[0]) };
            if in_vm {
                lab.in_the_vm(&top);
            } else {
                lab.wanted(&top);
                lab.on_mac(&top, false);
            }
            if deep {
                // On the VM's host, by the hub: only the top says the VM.
                lab.asks_on_mac(&top, up);
            }
            lab.asks_on_mac(up, last);
            lab.waits_on(up, last);
            if in_vm {
                lab.marked_itself(last, &what("waited on"));
                lab.ends(up);
                lab.marked_itself(last, &what("past the turn it was asked for in"));
            } else {
                let row = lab.row(last);
                assert!(row.turn_placed_in_vm.is_none() && row.turn_node.as_ref() == Some(&lab.mac), "{}: {row:?}", what("as the hub placed it"));
                lab.on_the_machine(last, &what("waited on"));
            }
        }
    }
}

/// `project` stopped by the member, but for what `keeps` go on with.
fn stops(lab: &mut Lab, project: &ProjectId, outcome: &OutcomeId, keeps: &[&ThreadId]) {
    let mut items = Vec::new();
    for helps in keeps {
        let (item, _) = lab.w.file(lab.w.member(), ItemFile { project: Some(project.clone()), ..item_under(outcome, "Print quotes") });
        lab.w.claim(helps, &item, HOUR).expect("claimed");
        items.push(item);
    }
    lab.w.ok(lab.w.member(), Command::ProjectStop(ProjectPause { project: project.clone(), reason: "Stop".into(), keep: Keep { items, ..Keep::default() } }));
}

/// One the hub placed on the VM's host is in that VM by whom it helps alone, and
/// on the machine once its turn is over: ended, or gone as it is archived or its
/// project stopped. What it asked for in that turn, running yet, is in the VM
/// still, and is marked itself: held whatever becomes of the thread at the top.
#[test]
fn a_helpers_helper_is_held_as_one_the_hub_placed_beside_the_vm_is_over() {
    for over in ["ended", "archived", "its project stopped"] {
        let what = |when: &str| format!("{over}: {when}");
        let mut lab = lab();
        let studio = lab.studio();
        let web = lab.w.project("Web");
        let ship = lab.w.outcome(&web, "Ship");
        let top = lab.w.thread(Some(&web), "Print quotes");
        let line = lab.bare_line_under(&top, 2);
        let (middle, last) = (&line[0], &line[1]);
        lab.in_the_vm(&top);
        lab.asks_on_mac(&top, middle);
        lab.asks_on_mac(middle, last);
        lab.held_on_mac(last, &what("whom it helps running"));
        match over {
            "ended" => lab.ends(middle),
            "archived" => lab.archives(middle),
            _ => stops(&mut lab, &web, &ship, &[last]),
        }
        let row = lab.row(middle);
        assert!(row.turn.is_none() && row.turn_placed_in_vm.is_none() && row.helper_of_turn.is_none(), "{}: {row:?}", what("the one between is marked with nothing"));
        lab.marked_itself(last, &what("past the turn it was asked for in"));
        lab.runs_in_vm_on(last, &lab.mac, &what("past the turn it was asked for in"));
        if over == "its project stopped" {
            continue;
        }
        if over == "ended" {
            lab.on_the_machine(middle, &what("the one between, its own turn over"));
        }
        lab.ends(&top);
        lab.moves_to(&top, &studio);
        lab.marked_itself(last, &what("the VM's thread on another machine"));
        lab.runs_in_vm_on(last, &lab.mac, &what("the VM's thread on another machine"));
        lab.let_go_by_its_next(last, &what("placed on the machine by the hub"));
    }
}

/// So as a project's stop parks a whole line of them at once, whichever is
/// written first.
#[test]
fn a_deep_helper_is_held_as_the_whole_line_above_it_is_stopped() {
    let mut lab = lab();
    let web = lab.w.project("Web");
    let ship = lab.w.outcome(&web, "Ship");
    let top = lab.w.thread(Some(&web), "Print quotes");
    let line = lab.bare_line_under(&top, 4);
    lab.in_the_vm(&top);
    let mut up = &top;
    for helps in &line {
        lab.asks_on_mac(up, helps);
        up = helps;
    }
    lab.held_on_mac(&line[3], "the line running");
    // The second goes on too, under one parked and over one parked.
    stops(&mut lab, &web, &ship, &[&line[1], &line[3]]);
    for parked in [&top, &line[0], &line[2]] {
        assert_eq!(lab.row(parked).state, ThreadState::Parked, "the premise");
    }
    for helps in [&line[1], &line[3]] {
        lab.marked_itself(helps, "the line above it parked");
        lab.runs_in_vm_on(helps, &lab.mac, "the line above it parked");
    }
    for parked in [&line[0], &line[2]] {
        assert_eq!(lab.row(parked).turn_placed_in_vm, None, "marked with nothing itself");
    }
}

/// The thread at the top placed outside the VM lets go of none of its line that
/// runs yet: the one it asked for is marked itself, and holds the one that asked
/// for, past its own turn too. Its own next turn placed outside, that one is
/// marked itself.
#[test]
fn a_helpers_helper_is_held_by_the_vm_its_line_left() {
    for over in ["ended", "archived"] {
        let what = |when: &str| format!("{over}: {when}");
        let mut lab = lab();
        let mac = lab.mac.clone();
        let (top, line) = lab.bare_line(2);
        let (middle, last) = (&line[0], &line[1]);
        lab.in_the_vm(&top);
        lab.asks_on_mac(&top, middle);
        lab.asks_on_mac(middle, last);
        lab.ends(&top);
        lab.moves_to(&top, &mac);
        lab.marked_itself(middle, &what("the top placed outside"));
        lab.held_on_mac(last, &what("the top placed outside"));
        if over == "archived" {
            lab.archives(middle);
        } else {
            lab.ends(middle);
        }
        lab.held_on_mac(last, &what("whom it helps over"));
        if over == "ended" {
            lab.moves_to(middle, &mac);
            lab.on_the_machine(middle, &what("whom it helps, placed outside"));
            lab.marked_itself(last, &what("whom it helps placed outside"));
            lab.let_go_by_its_next(last, &what("its next turn"));
        } else {
            lab.ends(last);
            lab.on_the_machine(last, &what("its own turn over"));
        }
    }
}

/// The hub's word that it placed a helper on the VM's host may come only after
/// the thread it helps stopped saying the VM for it: that waited on it by name,
/// went on to its next turn there, or, on that host itself by the hub's word, is
/// over. It takes the helper out of no VM, new or given a later task.
#[test]
fn a_helper_placed_beside_a_vm_is_held_however_late_the_hub_says_so() {
    for made in [false, true] {
        for (deep, then) in [(false, "waits"), (false, "waits, and leaves the VM"), (false, "goes on"), (false, "goes on, and leaves the VM"), (true, "waits"), (true, "waits, and is over"), (true, "is over"), (true, "is archived")] {
            let what = |when: &str| format!("made {made}, deep {deep}, whom it helps {then}: {when}");
            let mut lab = lab();
            let mac = lab.mac.clone();
            let (top, line) = lab.bare_line(2);
            let up = if deep { line[0].clone() } else { top.clone() };
            lab.in_the_vm(&top);
            if deep {
                lab.asks_on_mac(&top, &up);
            }
            let last = if made {
                let last = lab.helper_of(&up);
                lab.set(&last, Some(lab.on()));
                last
            } else {
                let last = line[usize::from(deep)].clone();
                lab.asks_again(&up, &last);
                last
            };
            let row = lab.row(&last);
            assert!(row.turn.is_some() && row.turn_placed_in_vm.is_some() && !row.turn_vm_marked, "{}: {row:?}", what("the premise: marked by its task alone"));
            if then.starts_with("waits") {
                lab.waits_on(&up, &last);
            }
            if then.starts_with("goes on") {
                lab.ends(&up);
                lab.in_the_vm(&up);
            }
            match then {
                "waits, and is over" | "is over" => lab.ends(&up),
                "is archived" => lab.archives(&up),
                _ if then.ends_with("leaves the VM") => {
                    lab.ends(&up);
                    lab.moves_to(&up, &mac);
                }
                _ => {}
            }
            lab.marked_itself(&last, &what("before the hub's word"));
            assert!(lab.row(&last).turn_vm_marked, "{}", what("for certain"));
            lab.on_mac(&last, false);
            lab.marked_itself(&last, &what("after it"));
            lab.runs_in_vm_on(&last, &mac, &what("after it"));
            // Said again, it is as it was.
            lab.on_mac(&last, false);
            lab.marked_itself(&last, &what("said again"));
            lab.let_go_by_its_next(&last, &what("placed on the machine by the hub"));
        }
    }
}

/// But one of a parent only set to run in a VM, on the machine or in a cloud
/// sandbox yet, is where the hub says, waited on by name or not.
#[test]
fn a_helper_is_where_the_hub_says_when_no_vm_holds_its_parent() {
    for parent_is in ["on the machine", "in a cloud sandbox"] {
        for waits in [false, true] {
            let what = |when: &str| format!("its parent {parent_is}, waits {waits}: {when}");
            let mut lab = lab();
            let (top, line) = lab.bare_line(1);
            let helps = &line[0];
            match parent_is {
                "on the machine" => {
                    lab.wanted(&top);
                    lab.on_mac(&top, false);
                }
                _ => {
                    lab.set(&top, Some(ExecTarget::SandboxAuto));
                    lab.wanted(&top);
                    lab.in_sandbox(&top);
                }
            }
            lab.set(&top, Some(lab.vm()));
            lab.asks_again(&top, helps);
            let row = lab.row(helps);
            assert!(row.turn.is_some() && row.turn_placed_in_vm == row.turn && !row.turn_vm_marked, "{}: {row:?}", what("the premise: marked by its task alone"));
            if waits {
                lab.waits_on(&top, helps);
            }
            assert!(!lab.row(helps).turn_vm_marked, "{}", what("not for certain"));
            lab.on_mac(helps, false);
            let row = lab.row(helps);
            assert!(row.turn_placed_in_vm.is_none() && row.turn_vm_host.is_none() && row.turn_node.as_ref() == Some(&lab.mac), "{}: {row:?}", what("as the hub placed it"));
            lab.on_the_machine(helps, &what("as the hub placed it"));
        }
    }
}

/// A helper whose row names another machine than the one whose VM it runs in is
/// in that VM, however it came to be marked: what it may use, what it starts and
/// whom that helps say so. A turn its harness begins there is in it still; one
/// begun on the machine its row names is not, unless its parent is in the VM of
/// that one by then.
#[test]
fn a_helper_is_in_the_vm_of_its_parents_machine_whatever_machine_its_row_names() {
    for how in ["given its task", "waited on by name", "its parent's next turn", "its parent's next turn, in another machine's VM", "whom it helps over", "the hub's word come late"] {
        for begun_there in [true, false] {
            let what = |when: &str| format!("{how}, begun there {begun_there}: {when}");
            let mut lab = lab();
            let (mac, studio) = (lab.mac.clone(), lab.studio());
            let (top, line) = lab.bare_line(2);
            let deep = how == "whom it helps over";
            let (up, helps) = if deep { (line[0].clone(), line[1].clone()) } else { (top.clone(), line[0].clone()) };
            lab.lives_on(&helps, &studio);
            lab.in_the_vm(&top);
            if deep {
                lab.asks_on_mac(&top, &up);
            }
            lab.asks_again(&up, &helps);
            lab.runs_in_vm_on(&helps, &mac, &what("given its task"));
            if !matches!(how, "given its task" | "the hub's word come late") {
                lab.on_node(&helps, &studio, false);
                lab.held_on_mac(&helps, &what("the premise: held by whom it helps alone"));
            }
            match how {
                "waited on by name" => lab.waits_on(&up, &helps),
                "its parent's next turn" => {
                    lab.ends(&up);
                    lab.in_the_vm(&up);
                }
                "its parent's next turn, in another machine's VM" => {
                    lab.ends(&up);
                    lab.in_vm_of(&up, &studio);
                }
                "whom it helps over" => lab.ends(&up),
                "the hub's word come late" => {
                    lab.waits_on(&up, &helps);
                    lab.ends(&up);
                    lab.moves_to(&up, &studio);
                    lab.on_node(&helps, &studio, false);
                }
                _ => {}
            }
            let row = lab.row(&helps);
            assert_eq!((row.node.as_ref(), &row.turn_vm_host), (Some(&studio), &Some(PlacedVmHost::On(mac.clone()))), "{}: {row:?}", what("marked"));
            lab.marked_itself(&helps, &what("marked"));
            lab.runs_in_vm_on(&helps, &mac, &what("marked"));
            // What it starts is pinned to that VM, and is in it by whom it helps.
            let under = lab.helper_of(&helps);
            assert_eq!(lab.row(&under).target, Some(lab.vm()), "{}", what("one it starts"));
            assert_eq!(lab.helps_in(&under), pill_record::HelpsInVm::On(mac.clone()), "{}", what("one it starts"));
            lab.runs_in_vm_on(&under, &mac, &what("one it starts"));
            lab.ends(&under);

            // Woken by that one's end or not, its harness begins the next.
            lab.ends(&helps);
            if lab.row(&helps).state == ThreadState::Running {
                lab.ends(&helps);
            }
            lab.runs_in_vm_on(&helps, &mac, &what("between turns"));
            let node = if begun_there { &mac } else { &studio };
            lab.set(&helps, Some(ExecTarget::Node { node: node.clone() }));
            let begun = TurnBegun { thread: helps.clone(), person_waiting: false, node: Some(node.clone()), sandbox_provider: None, sandbox_workspace: None, in_vm: false };
            lab.w.hub(Command::HubTurnBegun(begun)).unwrap();
            let row = lab.row(&helps);
            assert_eq!((row.state, row.node.as_ref(), &row.turn_vm_host), (ThreadState::Running, Some(node), &None), "{}: {row:?}", what("begun"));
            if begun_there {
                assert_eq!(row.turn_placed_in_vm, row.turn, "{}", what("begun in the VM"));
                lab.runs_in_vm_on(&helps, &mac, &what("begun in the VM"));
            } else if how == "its parent's next turn, in another machine's VM" {
                // Its parent is in the VM of that very machine: so is it.
                assert!(row.turn_placed_in_vm == row.turn && !row.turn_vm_marked, "{}: {row:?}", what("begun on the machine whose VM its parent is in"));
                lab.runs_in_vm_on(&helps, &studio, &what("begun on the machine whose VM its parent is in"));
            } else {
                assert_eq!(row.turn_placed_in_vm, None, "{}", what("begun on its own machine"));
            }
        }
    }
}

/// One asked for by a parent set to run in one machine's VM is there as that one
/// comes to run in another's: waited on by name from there, or the hub's
/// word of it come only then. And one a helper asked for, as that helper is given
/// a task from there: which may be in either machine's itself from then.
#[test]
fn a_helper_of_an_earlier_vm_turn_stays_on_that_vms_machine() {
    for waits in [true, false] {
        let what = |when: &str| format!("waited on {waits}: {when}");
        let mut lab = lab();
        let (mac, studio) = (lab.mac.clone(), lab.studio());
        let (top, line) = lab.bare_line(1);
        let helps = &line[0];
        lab.only_set_to_the_vm(&top);
        lab.asks_again(&top, helps);
        lab.ends(&top);
        lab.in_vm_of(&top, &studio);
        assert!(!lab.row(helps).turn_vm_marked, "{}", what("the premise: marked by its task alone"));
        if waits {
            lab.waits_on(&top, helps);
        } else {
            lab.on_node(helps, &studio, false);
        }
        lab.marked_itself(helps, &what("from another machine's VM"));
        lab.runs_in_vm_on(helps, &mac, &what("from another machine's VM"));
    }

    let mut lab = lab();
    let (mac, studio) = (lab.mac.clone(), lab.studio());
    let (top, line) = lab.bare_line(2);
    let (middle, last) = (&line[0], &line[1]);
    lab.in_the_vm(&top);
    lab.asks_again(&top, middle);
    lab.asks_on_mac(middle, last);
    lab.ends(middle);
    lab.ends(&top);
    lab.in_vm_of(&top, &studio);
    lab.asks_again(&top, middle);
    lab.in_a_vm_not_known(middle, "given a task from the other machine's VM");
    lab.marked_itself(last, "asked for in the first");
    lab.runs_in_vm_on(last, &mac, "asked for in the first");
}

/// Held by a line not known whole, whose VM it is in is not known either: never
/// taken for the one on the machine its row, or its target, names.
#[test]
fn a_helper_held_by_a_line_not_known_is_in_no_vm_known() {
    for waits in [true, false] {
        let what = format!("waited on {waits}");
        let (mut lab, path) = lab_on_disk(&format!("unknown-host-{waits}"));
        let studio = lab.studio();
        let (top, line) = lab.bare_line(3);
        let (middle, helps, under) = (&line[0], &line[1], &line[2]);
        lab.lives_on(helps, &studio);
        lab.in_the_vm(&top);
        lab.asks_on_mac(&top, middle);
        lab.asks_again(middle, helps);
        lab.on_node(helps, &studio, false);
        // The one in the VM is on no machine known, or is not there.
        let (up, known) = (lab.row(&top), lab.row(middle).parent);
        if waits {
            patch(&path, &top, serde_json::json!({ "node": null, "place": null, "target": null }));
        } else {
            patch(&path, middle, serde_json::json!({ "parent": { "thread": ThreadId::from_ulid(ulid::Ulid::new()), "as": "helper" } }));
        }
        assert_eq!(lab.helps_in(middle), pill_record::HelpsInVm::Unknown, "{what}, the premise");
        if waits {
            lab.waits_on(middle, helps);
        } else {
            lab.ends(middle);
        }
        assert_eq!((lab.kept(helps), lab.runtime(helps)), (Some(Kept::Vm), None), "{what}");
        // Known again, its line says a machine: its own row says none still.
        if waits {
            patch(&path, &top, serde_json::json!({ "node": up.node, "place": up.place, "target": up.target }));
        } else {
            patch(&path, middle, serde_json::json!({ "parent": known }));
        }
        for target in [ExecTarget::Node { node: studio.clone() }, lab.vm()] {
            lab.set(helps, Some(target.clone()));
            let row = lab.row(helps);
            assert_eq!((&row.turn_vm_host, row.turn_vm_marked), (&Some(PlacedVmHost::Unknown), true), "{what}: {row:?}");
            assert_eq!((lab.kept(helps), lab.runtime(helps)), (Some(Kept::Vm), None), "{what}, set to {target:?}");
            let starts = HelperWanted { id: None, parent: helps.clone(), title: "Helps".into(), role: None, role_name: None, harness: None, model: None, item: None, no_queue: false, wait_mode: None, caller_in_vm: None, caller_node: None };
            assert_eq!(lab.not_allowed(Actor::Hub, Command::HubHelperWanted(starts), &what), VM_CONFINED, "{what}, set to {target:?}: nothing says where one it starts would be");
        }
        lab.asks_again(helps, under);
        assert_eq!((lab.helps_in(under), lab.runtime(under)), (pill_record::HelpsInVm::Unknown, None), "{what}: one it asks for");
    }
}

/// `helps`, asked for by `top` in a turn in the machine's VM, runs there yet, and
/// is marked so for certain, as `top` is on to its next turn, in `studio`'s.
fn runs_on_as_its_parent_is_in_another_vm(lab: &mut Lab, top: &ThreadId, helps: &ThreadId, studio: &NodeId, what: &str) {
    lab.in_the_vm(top);
    lab.asks_again(top, helps);
    lab.ends(top);
    lab.in_vm_of(top, studio);
    assert!(lab.row(helps).turn_vm_marked, "{what}, the premise: marked for certain");
    lab.runs_in_vm_on(helps, &lab.mac, &format!("{what}, the premise"));
}

/// `top` out of any VM since: `helps` is held by its own row alone, on `host`.
fn held_as_its_parent_leaves(lab: &mut Lab, top: &ThreadId, helps: &ThreadId, host: &NodeId, what: &str) {
    lab.runs_in_vm_on(helps, host, &format!("{what}, its parent in a VM"));
    lab.ends(top);
    lab.moves_to(top, &lab.mac.clone());
    assert_eq!(lab.helps_in(helps), pill_record::HelpsInVm::No, "{what}, the premise: its line says no VM");
    lab.marked_itself(helps, &format!("{what}, its parent out of it"));
    lab.runs_in_vm_on(helps, host, &format!("{what}, its parent out of it"));
}

/// `top` out of any VM since: `helps` is held by its own row alone, in a VM on no
/// machine known.
fn held_on_none_known_as_its_parent_leaves(lab: &mut Lab, top: &ThreadId, helps: &ThreadId, what: &str) {
    lab.in_a_vm_not_known(helps, &format!("{what}, its parent in a VM"));
    lab.ends(top);
    lab.moves_to(top, &lab.mac.clone());
    assert_eq!(lab.helps_in(helps), pill_record::HelpsInVm::No, "{what}, the premise: its line says no VM");
    lab.marked_itself(helps, &format!("{what}, its parent out of it"));
    lab.in_a_vm_not_known(helps, &format!("{what}, its parent out of it"));
}

/// `node`'s harness begins `thread`'s next turn by itself, in its VM or not.
fn begins_on(lab: &mut Lab, thread: &ThreadId, node: &NodeId, in_vm: bool) {
    let there = Some(ExecTarget::Node { node: node.clone() });
    if lab.row(thread).target != there {
        lab.set(thread, there);
    }
    let begun = TurnBegun { thread: thread.clone(), person_waiting: false, node: Some(node.clone()), sandbox_provider: None, sandbox_workspace: None, in_vm };
    lab.w.hub(Command::HubTurnBegun(begun)).unwrap();
    assert_eq!(lab.row(thread).state, ThreadState::Running, "the premise: let in");
}

/// A helper that runs yet in one machine's VM, given another task by its parent
/// from another's, may be in either from there: that task may run beside what it
/// is at. Waited on by name from there, or once its harness has begun a turn of
/// its own, neither is known; and its parent out of any VM since, neither
/// machine's harness begins its next on the machine itself.
#[test]
fn a_running_helper_given_a_task_from_another_vm_may_be_in_either() {
    for how in ["waited on by name", "given it in its harness's next turn"] {
        let mut lab = lab();
        let (mac, studio) = (lab.mac.clone(), lab.studio());
        let (top, line) = lab.bare_line(1);
        let helps = &line[0];
        runs_on_as_its_parent_is_in_another_vm(&mut lab, &top, helps, &studio, how);
        if how != "waited on by name" {
            lab.ends(helps);
            begins_on(&mut lab, helps, &mac, false);
            assert!(lab.row(helps).turn_vm_marked, "{how}: for certain still, by the turn its harness began");
        }
        lab.asks_again(&top, helps);
        lab.in_a_vm_not_known(helps, &format!("{how}, given the task"));
        if how == "waited on by name" {
            lab.waits_on(&top, helps);
            lab.in_a_vm_not_known(helps, how);
        }
        lab.ends(&top);
        lab.moves_to(&top, &mac);
        lab.in_a_vm_not_known(helps, &format!("{how}, its parent out of it"));
        begun_on_either_it_is_in_a_vm_until_placed_outside(&mut lab, helps, [&mac, &studio], how);
    }
}

/// So is one marked by its task alone, its parent only set to run there: asked
/// again from the other VM, then waited on by name, or its parent on to its next
/// turn there.
#[test]
fn a_running_helper_marked_by_its_task_alone_may_be_in_either_given_another() {
    for then in ["nothing", "waited on by name", "its parent's next turn"] {
        let mut lab = lab();
        let (mac, studio) = (lab.mac.clone(), lab.studio());
        let (top, line) = lab.bare_line(1);
        let helps = &line[0];
        lab.only_set_to_the_vm(&top);
        lab.asks_again(&top, helps);
        lab.ends(&top);
        lab.in_vm_of(&top, &studio);
        assert!(!lab.row(helps).turn_vm_marked, "{then}, the premise: marked by its task alone");
        lab.asks_again(&top, helps);
        lab.in_a_vm_not_known(helps, &format!("{then}, given the task"));
        match then {
            "waited on by name" => lab.waits_on(&top, helps),
            "its parent's next turn" => {
                lab.ends(&top);
                lab.in_vm_of(&top, &studio);
            }
            _ => {}
        }
        lab.in_a_vm_not_known(helps, then);
        lab.ends(&top);
        lab.moves_to(&top, &mac);
        lab.in_a_vm_not_known(helps, &format!("{then}, its parent out of it"));
        begun_on_either_it_is_in_a_vm_until_placed_outside(&mut lab, helps, [&mac, &studio], then);
    }
}

/// One whose next turn the harness on another machine begins, whose VM its parent
/// is in by then, is in that VM; what it asked for in the turn before is in the
/// first. So is that as the hub says the next began in the other's VM itself.
/// With its parent in one on no machine known, neither is its own known. With its
/// parent not there, no machine is known to reach its work: it is begun on none,
/// and held where it was.
#[test]
fn a_helper_begun_on_the_machine_whose_vm_its_parent_is_in_is_held_there() {
    for case in ["beside it", "in its own", "its parent's not known", "its parent gone"] {
        let (mut lab, path) = lab_on_disk(&format!("begun-beside-{}", case.replace([' ', '\''], "-")));
        let (mac, studio) = (lab.mac.clone(), lab.studio());
        let (top, line) = lab.bare_line(2);
        let (helps, under) = (&line[0], &line[1]);
        lab.lives_on(helps, &studio);
        lab.in_the_vm(&top);
        lab.asks_again(&top, helps);
        lab.asks_on_mac(helps, under);
        lab.ends(&top);
        lab.in_vm_of(&top, &studio);
        lab.runs_in_vm_on(helps, &mac, case);
        lab.ends(helps);
        // Set to run there first: one whose line is not known is moved nowhere.
        lab.set(helps, Some(ExecTarget::Node { node: studio.clone() }));
        if case == "its parent gone" {
            patch(&path, helps, serde_json::json!({ "parent": { "thread": ThreadId::from_ulid(ulid::Ulid::new()), "as": "helper" } }));
            let begun = TurnBegun { thread: helps.clone(), person_waiting: false, node: Some(studio.clone()), sandbox_provider: None, sandbox_workspace: None, in_vm: false };
            lab.w.hub(Command::HubTurnBegun(begun)).unwrap();
            assert_eq!((lab.row(helps).state, lab.kept(helps)), (ThreadState::Queued, Some(Kept::Vm)), "{case}");
            lab.runs_in_vm_on(helps, &mac, case);
            continue;
        }
        if case == "its parent's not known" {
            patch(&path, &top, serde_json::json!({ "node": null, "place": null, "target": null }));
        }
        begins_on(&mut lab, helps, &studio, case == "in its own");
        lab.marked_itself(under, &format!("{case}: asked for in the turn before"));
        lab.runs_in_vm_on(under, &mac, &format!("{case}: asked for in the turn before"));
        match case {
            "its parent's not known" => {
                let row = lab.row(helps);
                assert_eq!((&row.turn_placed_in_vm, &row.turn_vm_host), (&row.turn, &Some(PlacedVmHost::Unknown)), "{case}: {row:?}");
                assert_eq!((lab.kept(helps), lab.runtime(helps)), (Some(Kept::Vm), None), "{case}");
            }
            "in its own" => lab.runs_in_vm_on(helps, &studio, case),
            _ => held_as_its_parent_leaves(&mut lab, &top, helps, &studio, case),
        }
    }
}

/// The hub's late word takes a helper marked for certain out of no VM while its
/// line says one yet either: that may say so no more a turn later.
#[test]
fn a_late_word_takes_no_certain_mark_while_the_line_says_a_vm() {
    for made in [false, true] {
        let what = format!("made {made}");
        let mut lab = lab();
        let mac = lab.mac.clone();
        let (top, line) = lab.bare_line(1);
        lab.in_the_vm(&top);
        let helps = if made { lab.helper_of(&top) } else { line[0].clone() };
        if made {
            lab.set(&helps, Some(lab.on()));
        } else {
            lab.asks_again(&top, &helps);
        }
        // Work it left there keeps the turn it asked in at work into the next.
        lab.works(&top, true, None);
        lab.ends(&top);
        lab.in_the_vm(&top);
        assert!(lab.row(&helps).turn_vm_marked, "{what}, the premise: marked for certain");
        assert_eq!(lab.helps_in(&helps), pill_record::HelpsInVm::On(mac.clone()), "{what}, the premise: its line says the VM");
        lab.on_mac(&helps, false);
        lab.marked_itself(&helps, &format!("{what}: the word come late"));
        lab.ends(&top);
        lab.in_the_vm(&top);
        lab.marked_itself(&helps, &format!("{what}: a turn later"));
        lab.runs_in_vm_on(&helps, &mac, &format!("{what}: a turn later"));
    }

    // On another machine than its parent is in the VM of, given a task from there:
    // it may be in either, and in neither machine's for certain.
    for on_mac in [true, false] {
        let what = format!("said to be on the first {on_mac}");
        let mut lab = lab();
        let (mac, studio) = (lab.mac.clone(), lab.studio());
        let (top, line) = lab.bare_line(1);
        let helps = &line[0];
        runs_on_as_its_parent_is_in_another_vm(&mut lab, &top, helps, &studio, &what);
        lab.asks_again(&top, helps);
        lab.on_node(helps, if on_mac { &mac } else { &studio }, false);
        held_on_none_known_as_its_parent_leaves(&mut lab, &top, helps, &what);
    }
}

/// So is one marked by its task alone, given another from another machine's VM
/// before that word comes: in a VM yet, in either machine's, so on none known,
/// whichever machine the word names. So where its own was on none known before.
#[test]
fn a_late_word_leaves_a_helper_given_a_task_from_another_vm_in_one() {
    for (on_mac, known) in [(true, true), (false, true), (true, false), (false, false)] {
        let what = format!("said to be on the first {on_mac}, its VM's machine known {known}");
        let (mut lab, path) = lab_on_disk(&format!("late-from-another-vm-{on_mac}-{known}"));
        let (mac, studio) = (lab.mac.clone(), lab.studio());
        let (top, line) = lab.bare_line(1);
        let helps = &line[0];
        lab.only_set_to_the_vm(&top);
        lab.asks_again(&top, helps);
        lab.ends(&top);
        lab.in_vm_of(&top, &studio);
        if !known {
            patch(&path, helps, serde_json::json!({ "turn_vm_host": PlacedVmHost::Unknown }));
        }
        let its_own = known.then(|| EffectiveRuntime::Vm { host_node: mac.clone() });
        assert_eq!(lab.runtime(helps), its_own, "{what}, the premise");
        lab.asks_again(&top, helps);
        let row = lab.row(helps);
        assert!(row.state == ThreadState::Running && row.turn_placed_in_vm == row.turn && !row.turn_vm_marked, "{what}, the premise: marked by its task alone: {row:?}");
        assert_eq!(lab.helps_in(helps), pill_record::HelpsInVm::On(studio.clone()), "{what}, the premise: its line says the other VM");
        lab.in_a_vm_not_known(helps, &format!("{what}: given the task"));

        lab.on_node(helps, if on_mac { &mac } else { &studio }, false);
        lab.marked_itself(helps, &format!("{what}: the word come late"));
        lab.in_a_vm_not_known(helps, &format!("{what}: the word come late"));
        lab.ends(&top);
        lab.moves_to(&top, &studio);
        assert_eq!(lab.helps_in(helps), pill_record::HelpsInVm::No, "{what}, the premise: its line says no VM");
        lab.marked_itself(helps, &format!("{what}: its parent on the machine"));
        lab.in_a_vm_not_known(helps, &format!("{what}: its parent on the machine"));
    }
}

/// One only just made is marked by its parent's turn, not its own: that word come
/// late takes it out of no VM either.
#[test]
fn a_helper_just_made_is_held_as_one_given_a_task_when_the_word_comes_late() {
    let mut lab = lab();
    let (mac, studio) = (lab.mac.clone(), lab.studio());
    let top = lab.thread(None);
    lab.only_set_to_the_vm(&top);
    let helps = lab.helper_of(&top);
    lab.set(&helps, Some(ExecTarget::Node { node: studio.clone() }));
    lab.ends(&top);
    lab.in_vm_of(&top, &studio);
    let row = lab.row(&helps);
    assert!(row.turn_placed_in_vm.is_some() && row.turn_placed_in_vm == row.helper_of_turn && !row.turn_vm_marked, "the premise: marked by its parent's turn alone: {row:?}");
    lab.on_node(&helps, &studio, false);
    lab.marked_itself(&helps, "the word come late");
    held_as_its_parent_leaves(&mut lab, &top, &helps, &mac, "the word come late");
}

/// What one just made asked for in its first turn is where that turn runs, as it
/// is given another task from another machine's VM meanwhile, and may be in either
/// itself from there.
#[test]
fn a_helper_of_one_just_made_stays_on_its_vms_machine() {
    let mut lab = lab();
    let (mac, studio) = (lab.mac.clone(), lab.studio());
    let top = lab.thread(None);
    lab.in_the_vm(&top);
    let middle = lab.helper_of(&top);
    let last = lab.helper_of(&middle);
    lab.set(&last, Some(lab.on()));
    lab.placed_beside(&middle, &last);
    lab.ends(&top);
    lab.moves_to(&top, &mac);
    lab.ends(&top);
    lab.in_vm_of(&top, &studio);
    lab.asks_again(&top, &middle);
    lab.in_a_vm_not_known(&middle, "it runs yet");
    lab.runs_in_vm_on(&last, &mac, "what it asked for");
}

/// What a helper asked for in a turn given it from another machine's VM is in that
/// one yet, as the hub says its next began in the VM on its own machine.
#[test]
fn what_one_asked_for_in_anothers_vm_is_there_as_its_next_begins_in_its_own_machines() {
    let mut lab = lab();
    let (mac, studio) = (lab.mac.clone(), lab.studio());
    let (top, line) = lab.bare_line(2);
    let (helps, under) = (&line[0], &line[1]);
    lab.lives_on(helps, &studio);
    lab.in_the_vm(&top);
    lab.asks_again(&top, helps);
    lab.asks_on_mac(helps, under);
    lab.ends(helps);
    let row = lab.row(helps);
    assert_eq!((row.node.as_ref(), &row.turn_vm_host), (Some(&studio), &Some(PlacedVmHost::On(mac.clone()))), "the premise: {row:?}");
    assert!(row.turn_placed_in_vm.is_some() && row.turn_placed_in_vm == lab.row(under).helper_of_turn && lab.row(under).turn_placed_in_vm.is_none(), "the premise: held by that turn alone");
    begins_on(&mut lab, helps, &studio, true);
    lab.marked_itself(under, "asked for in the turn before");
    lab.runs_in_vm_on(helps, &studio, "itself");
    lab.runs_in_vm_on(under, &mac, "asked for in the turn before");
}

/// The hub's word come late leaves a helper marked by its task alone on its own
/// VM's machine too as its parent, there, is in a VM on no machine known: that
/// one's is never taken for its own, nor is it let go of by it.
#[test]
fn a_late_word_leaves_a_helper_in_its_own_vm_as_its_parents_is_not_known() {
    for on_mac in [true, false] {
        let what = |when: &str| format!("said to be on its VM's machine {on_mac}: {when}");
        let (mut lab, path) = lab_on_disk(&format!("late-line-not-known-{on_mac}"));
        let (mac, studio) = (lab.mac.clone(), lab.studio());
        let (top, line) = lab.bare_line(1);
        let helps = &line[0];
        lab.in_the_vm(&top);
        lab.asks_again(&top, helps);
        patch(&path, &top, serde_json::json!({ "node": null, "place": null, "target": null }));
        let (row, up) = (lab.row(helps), lab.row(&top));
        assert!(up.state == ThreadState::Running && up.turn_in_vm && lab.runtime(&top).is_none(), "{}: {up:?}", what("the premise, its parent in a VM not known"));
        assert!(row.turn_placed_in_vm == row.turn && !row.turn_vm_marked, "{}: {row:?}", what("the premise, marked by its task alone"));
        assert_eq!(lab.helps_in(helps), pill_record::HelpsInVm::Unknown, "{}", what("the premise"));
        lab.runs_in_vm_on(helps, &mac, &what("the premise"));

        lab.on_node(helps, if on_mac { &mac } else { &studio }, false);
        assert_eq!(lab.helps_in(helps), pill_record::HelpsInVm::Unknown, "{}", what("its line as before"));
        lab.marked_itself(helps, &what("the word come late"));
        held_as_its_parent_leaves(&mut lab, &top, helps, &mac, &what("the word come late"));
        lab.let_go_by_its_next(helps, &what("its next turn"));
    }
}

/// Two that may be on the machine after all are held for the one turn the hub
/// says so of, and let go of by their next: nothing says for certain that they are
/// not in the VM. One kept out as it was given its task, its parent on to its
/// next turn in the VM meanwhile; and one of a parent on the machine, only set to
/// run in a VM as it gave the task, that gave another from another machine's, and
/// so on no machine known.
#[test]
fn a_helper_that_may_be_in_a_vm_is_held_for_the_one_turn_said_to_be_outside() {
    for case in ["an ask of its own open", "no room for it", "its parent only set to run in one"] {
        let mut lab = lab();
        let (mac, studio) = (lab.mac.clone(), lab.studio());
        let (top, line) = lab.bare_line(1);
        let helps = &line[0];
        let place = place_of(&lab, &mac);
        let room = |lab: &mut Lab, at_once: u32| {
            let update = serde_json::from_value(serde_json::json!({ "place": place, "at_once": at_once })).expect("a place's room");
            lab.w.ok(lab.w.member(), Command::PlaceUpdate(update));
        };
        match case {
            "an ask of its own open" => {
                let ask = lab.blocks_itself(helps);
                lab.in_the_vm(&top);
                lab.asks_again(&top, helps);
                let row = lab.row(helps);
                assert!(row.turn.is_none() && row.turn_placed_in_vm.is_some() && !row.turn_vm_marked, "{case}, the premise: kept out: {row:?}");
                lab.ends(&top);
                lab.in_the_vm(&top);
                lab.withdraws(&ask);
                lab.wanted(helps);
                let row = lab.row(helps);
                assert!(row.turn_vm_marked && row.turn_placed_in_vm == row.helper_of_turn && row.turn_placed_in_vm != row.turn, "{case}, the premise: marked by its parent's turn: {row:?}");
            }
            "no room for it" => {
                let other = lab.thread(Some(lab.on()));
                lab.wanted(&other);
                lab.on_mac(&other, false);
                lab.in_the_vm(&top);
                room(&mut lab, 1);
                lab.asks_again(&top, helps);
                lab.ends(&top);
                assert_eq!(lab.row(helps).state, ThreadState::Queued, "{case}, the premise");
                lab.w.hub(Command::HubTurnWanted(TurnWanted { thread: top.clone(), person_waiting: true, move_up_only_if_queued: false })).unwrap();
                room(&mut lab, 2);
                assert_eq!((lab.row(&top).state, lab.row(helps).state), (ThreadState::Running, ThreadState::Queued), "{case}, the premise: its parent goes first");
                lab.on_mac(&top, true);
                room(&mut lab, 9);
                let row = lab.row(helps);
                assert!(row.state == ThreadState::Running && row.turn_vm_marked && row.turn_placed_in_vm == row.turn, "{case}, the premise: marked as it waited: {row:?}");
            }
            _ => {
                lab.wanted(&top);
                lab.on_mac(&top, false);
                lab.set(&top, Some(lab.vm()));
                lab.asks_again(&top, helps);
                lab.ends(&top);
                lab.in_vm_of(&top, &studio);
                lab.asks_again(&top, helps);
                let row = lab.row(helps);
                assert!(row.turn_placed_in_vm == row.turn && !row.turn_vm_marked, "{case}, the premise: marked by its task alone: {row:?}");
            }
        }
        lab.on_mac(helps, false);
        lab.marked_itself(helps, case);
        if case == "its parent only set to run in one" {
            held_on_none_known_as_its_parent_leaves(&mut lab, &top, helps, case);
        } else {
            held_as_its_parent_leaves(&mut lab, &top, helps, &mac, case);
        }
        lab.let_go_by_its_next(helps, case);
    }
}

/// How a thread in the machine's VM comes to have its next turn outside it.
const LEAVES: [&str; 4] = ["placed on the machine", "begun on the machine by its harness", "placed on another machine", "placed in a cloud sandbox"];

/// `thread`, in the machine's VM, is out of it from its next turn.
fn leaves_the_vm(lab: &mut Lab, thread: &ThreadId, studio: &NodeId, how: &str) {
    if lab.row(thread).state == ThreadState::Running {
        lab.ends(thread);
    }
    let mac = lab.mac.clone();
    match how {
        "placed on the machine" => lab.moves_to(thread, &mac),
        "begun on the machine by its harness" => begins_on(lab, thread, &mac, false),
        "placed on another machine" => lab.moves_to(thread, studio),
        _ => {
            lab.set(thread, Some(ExecTarget::SandboxAuto));
            lab.wanted(thread);
            lab.in_sandbox(thread);
        }
    }
    let row = lab.row(thread);
    assert!(!row.turn_in_vm && row.turn_placed_in_vm.is_none(), "{how}, the premise: out of the VM: {row:?}");
}

/// `helps`' next turn, begun by the machine's harness with nobody it helps in a
/// VM, is in that machine's still; the next the hub places there is on it.
fn begun_again_it_is_there_until_placed_outside(lab: &mut Lab, helps: &ThreadId, what: &str) {
    let mac = lab.mac.clone();
    assert_eq!(lab.helps_in(helps), pill_record::HelpsInVm::No, "{what}, the premise: its line says no VM");
    lab.ends(helps);
    if lab.row(helps).state == ThreadState::Running {
        lab.ends(helps);
    }
    begins_on(lab, helps, &mac, false);
    lab.marked_itself(helps, &format!("{what}: begun again"));
    lab.runs_in_vm_on(helps, &mac, &format!("{what}: begun again"));
    lab.let_go_by_its_next(helps, what);
}

/// A helper started from a VM is in it to the end of its own turn, though whom
/// it helps goes on outside, onto that very machine too: however it was asked
/// for, whether the hub said by then that it placed it on the machine or says so
/// only after. Its next turn placed there lets go of it, as does a task from its
/// parent there, once idle.
#[test]
fn a_running_helper_stays_in_the_vm_its_parent_leaves() {
    for how in LEAVES {
        for asked in ["given a task", "just made", "given a task between turns", "just made between turns"] {
            for (said, then) in [("before", "placed"), ("after", "placed"), ("never", "given a task")] {
                let what = |when: &str| format!("its parent {how}, it {asked}, the hub's word {said}: {when}");
                let mut lab = lab();
                let (mac, studio) = (lab.mac.clone(), lab.studio());
                let (top, line) = lab.bare_line(1);
                lab.in_the_vm(&top);
                if asked.ends_with("between turns") {
                    lab.ends(&top);
                }
                let helps = if asked.starts_with("just made") {
                    let helps = lab.helper_of(&top);
                    lab.set(&helps, Some(lab.on()));
                    helps
                } else {
                    lab.asks_again(&top, &line[0]);
                    line[0].clone()
                };
                assert!(!lab.row(&helps).turn_vm_marked, "{}", what("the premise: marked by its task alone"));
                if said == "before" {
                    lab.on_mac(&helps, false);
                }
                lab.runs_in_vm_on(&helps, &mac, &what("its parent in the VM"));

                leaves_the_vm(&mut lab, &top, &studio, how);
                lab.marked_itself(&helps, &what("its parent out of it"));
                assert!(lab.row(&helps).turn_vm_marked, "{}", what("for certain"));
                if said == "after" {
                    lab.on_mac(&helps, false);
                }
                lab.marked_itself(&helps, &what("running on"));
                lab.runs_in_vm_on(&helps, &mac, &what("running on"));
                if then == "placed" {
                    lab.let_go_by_its_next(&helps, &what("placed on the machine by the hub"));
                    continue;
                }
                lab.ends(&helps);
                assert_eq!(lab.kept(&helps), Some(Kept::Vm), "{}", what("between turns"));
                if how == "placed on the machine" {
                    // Woken by that one's end or not, it is there still.
                    lab.asks_again(&top, &helps);
                    lab.on_the_machine(&helps, &what("given a task from the machine"));
                }
            }
        }
    }
}

/// So where the hub's word of it comes late, its parent back in that VM and
/// having given it another task by then: left to its line as that says the same
/// VM, it is marked as that one leaves again.
#[test]
fn a_late_word_on_one_machine_takes_no_running_helper_out_as_its_parent_leaves() {
    for first in ["in the VM", "only set to it"] {
        for how in LEAVES {
            let what = |when: &str| format!("first asked with its parent {first}, that one {how}: {when}");
            let mut lab = lab();
            let (mac, studio) = (lab.mac.clone(), lab.studio());
            let (top, line) = lab.bare_line(1);
            let helps = &line[0];
            if first == "in the VM" {
                lab.in_the_vm(&top);
                lab.asks_again(&top, helps);
                lab.ends(&top);
                lab.moves_to(&top, &mac);
            } else {
                lab.only_set_to_the_vm(&top);
                lab.asks_again(&top, helps);
            }
            lab.ends(&top);
            lab.in_the_vm(&top);
            lab.asks_again(&top, helps);
            assert_eq!(lab.row(helps).turn_vm_marked, first == "in the VM", "{}", what("the premise"));
            lab.on_mac(helps, false);
            assert_eq!(lab.row(helps).turn_placed_in_vm.is_none(), first != "in the VM", "{}", what("the premise: left to its line, or not"));
            lab.runs_in_vm_on(helps, &mac, &what("the word come late"));
            leaves_the_vm(&mut lab, &top, &studio, how);
            lab.marked_itself(helps, &what("its parent out of it"));
            lab.runs_in_vm_on(helps, &mac, &what("its parent out of it"));
            lab.let_go_by_its_next(helps, &what("its next turn"));
        }
    }
}

/// Nor is one taken out as its parent, on to a turn the hub has not placed yet,
/// gives it another task in that one, which is placed on the machine then.
#[test]
fn a_running_helper_given_a_task_in_a_turn_not_placed_yet_stays_in_the_vm() {
    for beside in [true, false] {
        for between in [true, false] {
            let what = |when: &str| format!("placed beside the VM {beside}, given one between turns too {between}: {when}");
            let mut lab = lab();
            let mac = lab.mac.clone();
            let (top, line) = lab.bare_line(1);
            let helps = &line[0];
            lab.in_the_vm(&top);
            lab.asks_again(&top, helps);
            if beside {
                lab.placed_beside(&top, helps);
            }
            lab.ends(&top);
            if between {
                lab.asks_again(&top, helps);
            }
            lab.set(&top, Some(lab.on()));
            lab.wanted(&top);
            lab.asks_again(&top, helps);
            assert_eq!(lab.row(helps).helper_of_turn, lab.row(&top).turn, "{}", what("the premise: the later turn's"));
            assert!(lab.row(helps).turn_vm_marked, "{}", what("for certain as it is given it, before any word"));
            lab.on_mac(&top, false);
            assert_eq!(lab.helps_in(helps), pill_record::HelpsInVm::No, "{}", what("the premise: its line says no VM"));
            for when in ["its parent on the machine", "the word come late"] {
                lab.marked_itself(helps, &what(when));
                lab.runs_in_vm_on(helps, &mac, &what(when));
                lab.on_mac(helps, false);
            }
            lab.let_go_by_its_next(helps, &what("its next turn"));
        }
    }
}

/// Nor as whom it helps, idle and left in the VM, is let go of by a task from its
/// own parent on the machine.
#[test]
fn a_running_helper_stays_in_the_vm_as_whom_it_helps_is_given_a_task_outside() {
    let mut lab = lab();
    let mac = lab.mac.clone();
    let (top, line) = lab.bare_line(2);
    let (middle, last) = (&line[0], &line[1]);
    lab.in_the_vm(&top);
    lab.asks_again(&top, middle);
    lab.asks_on_mac(middle, last);
    lab.ends(middle);
    lab.ends(&top);
    lab.moves_to(&top, &mac);
    lab.held_on_mac(last, "the premise: held by whom it helps alone");
    lab.asks_again(&top, middle);
    assert_eq!(lab.row(middle).turn_placed_in_vm, None, "the premise: that one let go of");
    lab.on_the_machine(middle, "that one, given a task on the machine");
    lab.marked_itself(last, "running on");
    lab.runs_in_vm_on(last, &mac, "running on");
    lab.let_go_by_its_next(last, "its next turn");
}

/// One with work of its own in a VM yet, given a task from its parent's, is held
/// by that task as any is: the hub's word that it placed it on the machine, come
/// after its parent left, takes that work's word away and not its own. So too
/// waited on by name first. Its work in another machine's than the task came from,
/// it may be in either.
#[test]
fn a_helper_with_work_in_a_vm_of_its_own_stays_as_its_parent_leaves() {
    for on_mac in [true, false] {
        for waits in [true, false] {
            let what = |when: &str| format!("its work in the same machine's {on_mac}, waited on {waits}: {when}");
            let mut lab = lab();
            let (mac, studio) = (lab.mac.clone(), lab.studio());
            let (top, line) = lab.bare_line(1);
            let helps = &line[0];
            works_in_the_vm_of(&mut lab, helps, if on_mac { &mac } else { &studio });
            lab.in_the_vm(&top);
            lab.asks_again(&top, helps);
            if waits {
                lab.waits_on(&top, helps);
            }
            lab.ends(&top);
            lab.moves_to(&top, &mac);
            let row = lab.row(helps);
            assert!(row.turn_in_vm && row.turn_node.is_none(), "{}: {row:?}", what("the premise: in one by its work still"));
            let is_held = |lab: &mut Lab, when: &str| {
                if on_mac {
                    lab.runs_in_vm_on(helps, &mac, &what(when));
                } else {
                    lab.in_a_vm_not_known(helps, &what(when));
                }
            };
            is_held(&mut lab, "before the hub's word");
            lab.on_mac(helps, false);
            assert!(!lab.row(helps).turn_in_vm, "{}", what("the premise: that word gone"));
            lab.marked_itself(helps, &what("after it"));
            is_held(&mut lab, "after it");
        }
    }
}

/// `helps`, idle, holds work of its own in `node`'s VM.
fn works_in_the_vm_of(lab: &mut Lab, helps: &ThreadId, node: &NodeId) {
    lab.in_vm_of(helps, node);
    lab.works(helps, true, None);
    lab.ends(helps);
    let row = lab.row(helps);
    assert!(row.holds_work && row.turn_in_vm && row.node.as_ref() == Some(node), "the premise: at work there yet: {row:?}");
}

/// An idle helper at work yet in a VM of its own on one machine, given a task from
/// another's, may be in either, in none known; and so may all it asks for since,
/// however deep, and whoever goes where after. So neither machine's harness begins
/// the next of any on the machine itself, whichever does first, once or again,
/// until the hub places it. What it asked for before is where its work is.
#[test]
fn one_at_work_in_its_own_vm_given_a_task_from_anothers_may_be_in_either() {
    for path in ["one its helper asks for", "one it asks for, itself said to be on the machine", "one it asks for, itself placed on the machine since", "one it starts from there before", "itself, not placed", "itself, said to be on the machine", "itself, given a second task"] {
        for begins_first in ["the task's", "its work's"] {
            for top_leaves in [false, true] {
                let what = |when: &str| format!("{path}, first begun by {begins_first} machine's harness, its parent leaves first {top_leaves}: {when}");
                let mut lab = lab();
                let (mac, studio) = (lab.mac.clone(), lab.studio());
                let (top, line) = lab.bare_line(3);
                let (helps, under, grand) = (&line[0], &line[1], &line[2]);
                lab.in_vm_of(helps, &studio);
                let older = lab.helper_of(helps);
                lab.works(helps, true, None);
                lab.ends(helps);
                assert!(lab.row(helps).turn_in_vm && lab.row(helps).holds_work, "{}", what("the premise: at work there yet"));
                lab.in_the_vm(&top);
                lab.asks_again(&top, helps);
                assert!(lab.row(helps).turn_in_vm && lab.row(helps).turn_vm_marked, "{}", what("the premise: its row says its work, and for certain"));
                lab.in_a_vm_not_known(helps, &what("given its task"));
                lab.runs_in_vm_on(&older, &studio, &what("what it asked for before"));
                let of = match path {
                    "one its helper asks for" => {
                        lab.asks_again(helps, under);
                        lab.asks_again(under, grand);
                        grand
                    }
                    "one it asks for, itself said to be on the machine" => {
                        lab.asks_again(helps, under);
                        lab.on_mac(helps, false);
                        lab.in_a_vm_not_known(helps, &what("itself, said to be on the machine"));
                        under
                    }
                    "one it asks for, itself placed on the machine since" => {
                        lab.asks_again(helps, under);
                        lab.ends(helps);
                        lab.runs_on_mac(helps);
                        under
                    }
                    "one it starts from there before" => &older,
                    "itself, not placed" => helps,
                    "itself, said to be on the machine" => {
                        lab.on_mac(helps, false);
                        helps
                    }
                    _ => {
                        lab.ends(helps);
                        lab.asks_again(&top, helps);
                        helps
                    }
                };
                if top_leaves {
                    lab.ends(&top);
                    lab.moves_to(&top, &mac);
                }
                if path == "one it starts from there before" {
                    lab.marked_itself(of, &what("it runs on"));
                    lab.runs_in_vm_on(of, &studio, &what("it runs on"));
                    continue;
                }
                lab.in_a_vm_not_known(of, &what("before its next"));
                let (first, then) = if begins_first == "the task's" { (&mac, &studio) } else { (&studio, &mac) };
                begun_on_either_it_is_in_a_vm_until_placed_outside(&mut lab, of, [first, then], &what("its next"));
            }
        }
    }
}

/// Nor is one at work in its own machine's VM known to be in another's by a parent
/// that is for certain, waited on there by name, though asked from the machine: all
/// of them on one machine throughout, what it asks for is never begun on it.
#[test]
fn one_at_work_in_its_own_vm_is_not_in_the_one_its_parent_was_only_taken_to_be_in() {
    for first in ["begun", "placed"] {
        let what = |when: &str| format!("{first} first: {when}");
        let mut lab = lab();
        let (mac, studio) = (lab.mac.clone(), lab.studio());
        let (top, line) = lab.bare_line(3);
        let (middle, helps, under) = (&line[0], &line[1], &line[2]);
        works_in_the_vm_of(&mut lab, helps, &mac);
        lab.only_set_to_the_vm(&top);
        let other = lab.vm_on(&studio);
        lab.set(&top, Some(other));
        lab.asks_again(&top, middle);
        lab.ends(&top);
        lab.in_vm_of(&top, &studio);
        lab.waits_on(&top, middle);
        assert!(lab.row(middle).turn_vm_marked, "{}", what("the premise: for certain"));
        lab.runs_in_vm_on(middle, &studio, &what("the premise: taken to be in the other's"));
        lab.asks_again(middle, helps);
        lab.in_a_vm_not_known(helps, &what("given its task"));
        lab.asks_again(helps, under);
        lab.in_a_vm_not_known(under, &what("what it asked for"));
        if first == "placed" {
            lab.ends(helps);
            lab.runs_on_mac(helps);
        }
        lab.ends(under);
        if lab.row(under).state == ThreadState::Running {
            lab.ends(under);
        }
        begins_on(&mut lab, under, &mac, false);
        lab.in_a_vm_not_known(under, &what("begun by its machine's harness"));
        if first == "begun" {
            lab.ends(helps);
            lab.runs_on_mac(helps);
            lab.in_a_vm_not_known(under, &what("whom it helps on the machine"));
        }
        begun_on_either_it_is_in_a_vm_until_placed_outside(&mut lab, under, [&mac, &studio], &what("its next"));
    }
}

/// One whose task came from that VM on no machine known, at work in its own,
/// is in none known.
#[test]
fn a_helper_at_work_in_its_own_vm_given_a_task_from_one_not_known_is_in_none_known() {
    let (mut lab, path) = lab_on_disk("work-of-its-own-task-not-known");
    let studio = lab.studio();
    let (top, line) = lab.bare_line(1);
    let helps = &line[0];
    works_in_the_vm_of(&mut lab, helps, &studio);
    lab.in_the_vm(&top);
    patch(&path, &top, serde_json::json!({ "node": null, "place": null, "target": null }));
    lab.asks_again(&top, helps);
    let row = lab.row(helps);
    assert!(row.turn_in_vm && row.turn_vm_host == Some(PlacedVmHost::Unknown), "the premise: {row:?}");
    assert_eq!((lab.kept(helps), lab.runtime(helps)), (Some(Kept::Vm), None));
    let starts = HelperWanted { id: None, parent: helps.clone(), title: "Helps".into(), role: None, role_name: None, harness: None, model: None, item: None, no_queue: false, wait_mode: None, caller_in_vm: None, caller_node: None };
    assert_eq!(lab.not_allowed(Actor::Hub, Command::HubHelperWanted(starts), "starts one"), VM_CONFINED);
}

/// Set to run in another machine's VM as it runs, by its own target or by one it
/// inherits, before the hub's word of it or after, one whose line says the VM it
/// is in is in that one: so is what it starts, and one it asked for before. It
/// goes to the other with its next turn.
#[test]
fn a_running_helper_set_to_anothers_vm_is_in_the_one_it_is_in() {
    for by in ["its own", "its project's"] {
        for when in ["before its task", "before the word", "after it"] {
            let what = |then: &str| format!("{by} target, set {when}: {then}");
            let mut lab = lab();
            let (mac, studio) = (lab.mac.clone(), lab.studio());
            let web = lab.w.project("Web");
            let top = lab.w.thread(Some(&web), "Print quotes");
            let line = lab.bare_line_under(&top, 2);
            let (helps, under) = (&line[0], &line[1]);
            let other = lab.vm_on(&studio);
            let sets = |lab: &mut Lab| {
                if by == "its own" {
                    lab.set(helps, Some(other.clone()));
                } else {
                    lab.set(helps, None);
                    lab.w.ok(lab.w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: web.clone(), target: Some(other.clone()) }));
                }
            };
            if when == "before its task" {
                sets(&mut lab);
            }
            lab.in_the_vm(&top);
            lab.asks_again(&top, helps);
            if when == "before the word" {
                sets(&mut lab);
            }
            lab.on_mac(helps, false);
            lab.asks_on_mac(helps, under);
            if when == "after it" {
                sets(&mut lab);
            }
            let row = lab.row(helps);
            assert!(row.turn_placed_in_vm.is_none() && !row.turn_in_vm && row.turn_node.as_ref() == Some(&mac), "{}: {row:?}", what("the premise: its line alone says the VM"));
            assert_eq!(lab.helps_in(helps), pill_record::HelpsInVm::On(mac.clone()), "{}", what("the premise"));
            lab.runs_in_vm_on(helps, &mac, &what("itself"));
            assert_eq!(lab.row(under).turn_placed_in_vm, None, "{}", what("the premise: held by its line too"));
            lab.runs_in_vm_on(under, &mac, &what("one it asked for before"));
            let starts = lab.helper_of(helps);
            assert_eq!(lab.row(&starts).target, Some(lab.vm()), "{}", what("one it starts"));
            lab.runs_in_vm_on(&starts, &mac, &what("one it starts"));

            lab.ends(&top);
            lab.moves_to(&top, &mac);
            lab.marked_itself(helps, &what("its parent out of it"));
            lab.runs_in_vm_on(helps, &mac, &what("its parent out of it"));
            lab.runs_in_vm_on(under, &mac, &what("one it asked for, its parent out of it"));
            lab.ends(helps);
            if lab.row(helps).state != ThreadState::Running {
                lab.wanted(helps);
            }
            lab.on_node(helps, &studio, true);
            lab.runs_in_vm_on(helps, &studio, &what("its next turn, placed there"));
            lab.runs_in_vm_on(under, &mac, &what("one it asked for, running on"));
        }
    }
}

/// An idle helper given its first task in a turn of its parent's that the hub has
/// not placed yet is asked for by what the turn before left in the VM, so it is in
/// that VM: whichever is said first, where it is or where its parent is, and
/// wherever that one is said to be. So is one it asks for in turn; and one asked
/// for by a helper left there itself. And though the node had its parent's message
/// before the hub's word came.
#[test]
fn a_helper_first_given_a_task_in_a_turn_not_placed_yet_is_in_the_vm_of_the_turn_before() {
    for then in ["on the machine", "on another machine", "in a cloud sandbox", "in another machine's VM", "in the VM again"] {
        for first in ["it", "its parent"] {
            for (asker_helps, told) in [(false, false), (true, false), (false, true)] {
                let what = |when: &str| format!("its parent placed {then}, {first} said first, asked by a helper {asker_helps}, its message sent {told}: {when}");
                let (mut lab, path) = lab_on_disk(&format!("unplaced-{}-{first}-{asker_helps}-{told}", then.replace([' ', '\''], "-")).replace(' ', "-"));
                let (mac, studio) = (lab.mac.clone(), lab.studio());
                let (top, line) = lab.bare_line(3);
                let (up, helps, under) = if asker_helps { (&line[0], &line[1], &line[2]) } else { (&top, &line[0], &line[1]) };
                lab.in_the_vm(up);
                lab.ends(up);
                let next = match then {
                    "on the machine" => lab.on(),
                    "on another machine" => ExecTarget::Node { node: studio.clone() },
                    "in a cloud sandbox" => ExecTarget::SandboxAuto,
                    "in another machine's VM" => lab.vm_on(&studio),
                    _ => lab.vm(),
                };
                lab.set(up, Some(next));
                lab.wanted(up);
                if told {
                    patch(&path, up, serde_json::json!({ "turn_unsaid": false }));
                }
                lab.asks_again(up, helps);
                let (row, parents) = (lab.row(helps), lab.row(up));
                assert!(row.helper_of_turn.is_some() && row.helper_of_turn == parents.turn && parents.turn_placed_in_vm != parents.turn, "{}: {row:?}", what("the premise: asked for in the turn not placed"));
                if first == "it" {
                    lab.on_mac(helps, false);
                    assert_eq!(lab.row(helps).turn_placed_in_vm, None, "{}", what("the premise: held by its line alone"));
                }
                lab.asks_on_mac(helps, under);
                lab.runs_in_vm_on(under, &mac, &what("one it asked for, before"));
                match then {
                    "on the machine" => lab.on_mac(up, false),
                    "on another machine" => lab.on_node(up, &studio, false),
                    "in a cloud sandbox" => lab.in_sandbox(up),
                    "in another machine's VM" => lab.on_node(up, &studio, true),
                    _ => lab.on_mac(up, true),
                }
                lab.marked_itself(helps, &what("its parent placed"));
                assert!(lab.row(helps).turn_vm_marked, "{}", what("for certain"));
                lab.on_mac(helps, false);
                lab.marked_itself(helps, &what("the word of it, late or again"));
                lab.runs_in_vm_on(helps, &mac, &what("the word of it, late or again"));
                if then.contains("VM") {
                    held_as_its_parent_leaves(&mut lab, up, helps, &mac, &what("later"));
                }
                lab.runs_in_vm_on(under, &mac, &what("one it asked for"));
                begun_again_it_is_there_until_placed_outside(&mut lab, helps, &what("itself"));
                lab.marked_itself(under, &what("one it asked for, running on"));
                lab.runs_in_vm_on(under, &mac, &what("one it asked for, running on"));
            }
        }
    }
}

/// Its parent leaving the VM marks only what runs a task from there: not one
/// idle by then, nor one on to a turn of its own, wanted by another, which the
/// hub places on the machine after.
#[test]
fn a_parent_leaving_the_vm_marks_no_helper_done_with_its_task() {
    for next in ["idle", "wanted since"] {
        let mut lab = lab();
        let mac = lab.mac.clone();
        let (top, line) = lab.bare_line(1);
        let helps = &line[0];
        lab.in_the_vm(&top);
        lab.asks_again(&top, helps);
        lab.ends(helps);
        lab.ends(&top);
        lab.set(helps, Some(lab.on()));
        if next == "wanted since" {
            lab.wanted(helps);
        }
        lab.moves_to(&top, &mac);
        let row = lab.row(helps);
        assert!(row.turn_placed_in_vm.is_some() && !row.turn_vm_marked, "{next}: as its last turn left it: {row:?}");
        if next == "idle" {
            lab.wanted(helps);
        }
        lab.on_mac(helps, false);
        let row = lab.row(helps);
        assert!(row.turn_placed_in_vm.is_none() && row.turn_node.as_ref() == Some(&mac), "{next}: {row:?}");
        lab.on_the_machine(helps, next);
    }
}

/// `helps`, asked for from the machine's VM, is in it by every reading, and what
/// it starts is put there.
fn is_in_the_vm(lab: &mut Lab, helps: &ThreadId, what: &str) {
    let mac = lab.mac.clone();
    lab.marked_itself(helps, what);
    lab.runs_in_vm_on(helps, &mac, what);
    let starts = lab.helper_of(helps);
    assert_eq!(lab.row(&starts).target, Some(lab.vm()), "{what}: one it starts");
    lab.archives(&starts);
}

/// One left in the VM by a turn before, given a task by a parent only set to run
/// in one, that machine's or another's, is where it was left: that parent says
/// nothing of it. So what it asks for before the hub says where its turn is, idle
/// as it was given that task or wanted already, is in the VM it was left in,
/// whichever is said first; its own turn is on the machine.
#[test]
fn what_one_left_in_the_vm_asks_for_is_there_though_its_parent_is_only_set_to_one() {
    for set_to_mac in [true, false] {
        for wanted in [false, true] {
            for first in ["what it asked for", "itself"] {
                for unset in [true, false] {
                    let what = |when: &str| format!("its parent set to its machine's {set_to_mac}, wanted already {wanted}, {first} said first, its parent set back {unset}: {when}");
                    let mut lab = lab();
                    let (mac, studio) = (lab.mac.clone(), lab.studio());
                    let (top, line) = lab.bare_line(2);
                    let (helps, under) = (&line[0], &line[1]);
                    lab.in_the_vm(helps);
                    lab.ends(helps);
                    lab.set(helps, Some(lab.on()));
                    lab.only_set_to_the_vm(&top);
                    if !set_to_mac {
                        let other = lab.vm_on(&studio);
                        lab.set(&top, Some(other));
                    }
                    let left = lab.row(helps).turn_placed_in_vm;
                    if wanted {
                        lab.wanted(helps);
                    }
                    lab.asks_again(&top, helps);
                    let row = lab.row(helps);
                    assert!(row.state == ThreadState::Running && row.helper_of_turn == lab.row(&top).turn, "{}: {row:?}", what("the premise: at that task"));
                    assert_eq!(row.turn_placed_in_vm, left, "{}", what("its mark is of the turn that left it there"));
                    lab.runs_in_vm_on(helps, &mac, &what("itself, not placed yet"));
                    lab.asks_again(helps, under);
                    lab.runs_in_vm_on(under, &mac, &what("what it asked for, before any word"));
                    if first == "what it asked for" {
                        lab.on_mac(under, false);
                        assert_eq!(lab.row(under).turn_placed_in_vm, None, "{}", what("the premise: held by its line alone"));
                    }
                    if unset {
                        lab.set(&top, Some(lab.on()));
                    }
                    lab.on_mac(helps, false);
                    lab.on_the_machine(helps, &what("itself, placed there"));
                    is_in_the_vm(&mut lab, under, &what("what it asked for"));
                    lab.on_mac(under, false);
                    is_in_the_vm(&mut lab, under, &what("what it asked for, the word late or again"));
                    begun_again_it_is_there_until_placed_outside(&mut lab, under, &what("what it asked for"));
                }
            }
        }
    }
}

/// So where that parent is itself a helper that is in a VM by its task alone, and
/// is said to be on the machine after: the one left there stays, and holds what it
/// asked for.
#[test]
fn one_left_in_the_vm_stays_as_its_parent_proves_never_to_have_been_in_one() {
    for wanted in [false, true] {
        for first in ["what it asked for", "itself"] {
            let what = |when: &str| format!("wanted already {wanted}, {first} said first: {when}");
            let mut lab = lab();
            let (top, line) = lab.bare_line(3);
            let (middle, helps, under) = (&line[0], &line[1], &line[2]);
            lab.in_the_vm(helps);
            lab.ends(helps);
            lab.set(helps, Some(lab.on()));
            if wanted {
                lab.wanted(helps);
            }
            lab.only_set_to_the_vm(&top);
            lab.asks_again(&top, middle);
            lab.asks_again(middle, helps);
            lab.asks_again(helps, under);
            lab.on_mac(middle, false);
            lab.on_the_machine(middle, &what("the premise: its parent was never in one"));
            if first == "what it asked for" {
                lab.on_mac(under, false);
            }
            lab.on_mac(helps, false);
            lab.on_mac(under, false);
            for (of, which) in [(helps, "itself"), (under, "what it asked for")] {
                assert_eq!(lab.with_helped(of), Some(Kept::Vm), "{}", what(which));
                lab.runs_in_vm_on(of, &lab.mac, &what(which));
            }
            lab.ends(helps);
            lab.runs_on_mac(helps);
            is_in_the_vm(&mut lab, under, &what("what it asked for, itself placed on the machine"));
            begun_again_it_is_there_until_placed_outside(&mut lab, under, &what("what it asked for"));
        }
    }
}

/// And that is kept, whatever else of its row the task leaves as it was: given a
/// second in the same turn of its parent's, that one marked as in a VM only by
/// then; or one just as its parent's turn ended.
#[test]
fn one_left_in_the_vm_is_so_for_certain_though_its_task_changes_nothing_else() {
    for handed_over in [false, true] {
        let what = |when: &str| format!("given it as its parent's turn ended {handed_over}: {when}");
        let mut lab = lab();
        let mac = lab.mac.clone();
        let (top, line) = lab.bare_line(3);
        let (middle, helps, under) = (&line[0], &line[1], &line[2]);
        lab.in_the_vm(helps);
        lab.ends(helps);
        lab.set(helps, Some(lab.on()));
        lab.wanted(helps);
        lab.only_set_to_the_vm(&top);
        if handed_over {
            lab.asks_again(&top, middle);
            lab.ends(middle);
        } else {
            lab.wanted(middle);
            lab.asks_again(middle, helps);
            assert!(!lab.row(helps).turn_vm_marked, "{}", what("the premise: its parent on the machine"));
            lab.asks_again(&top, middle);
        }
        assert!(lab.row(middle).turn_placed_in_vm.is_some() && !lab.row(middle).turn_vm_marked, "{}", what("the premise: marked by its task alone"));
        let before = lab.row(helps);
        lab.asks_again(middle, helps);
        let row = lab.row(helps);
        assert_eq!((&row.helper_of_turn, &row.turn_node, &row.turn_reply_on), (&before.helper_of_turn, &before.turn_node, &before.turn_reply_on), "{}", what("the premise: nothing else changed"));
        assert!(row.turn_vm_marked && row.turn_placed_in_vm == row.turn, "{}: {row:?}", what("for certain, by this turn"));
        lab.asks_again(helps, under);
        if handed_over {
            lab.runs_on_mac(middle);
        } else {
            lab.on_mac(middle, false);
        }
        lab.on_mac(helps, false);
        lab.on_mac(under, false);
        for (of, which) in [(helps, "itself"), (under, "what it asked for")] {
            assert_eq!(lab.with_helped(of), Some(Kept::Vm), "{}", what(which));
            lab.runs_in_vm_on(of, &mac, &what(which));
        }
        lab.ends(helps);
        lab.runs_on_mac(helps);
        is_in_the_vm(&mut lab, under, &what("what it asked for, itself placed on the machine"));
        begun_again_it_is_there_until_placed_outside(&mut lab, under, &what("what it asked for"));
    }
}

/// `of`, in a VM on no machine known, is in it yet as the harness on `either`
/// machine begins its next, the first's, the other's and the first's again, in
/// its VM or not, whoever it helps on the machine by then; and is let go of by
/// the next the hub places.
fn begun_on_either_it_is_in_a_vm_until_placed_outside(lab: &mut Lab, of: &ThreadId, either: [&NodeId; 2], what: &str) {
    let [first, other] = either;
    for (node, in_vm) in [(first, false), (other, false), (first, true), (other, false), (first, false)] {
        lab.ends(of);
        if lab.row(of).state == ThreadState::Running {
            lab.ends(of);
        }
        begins_on(lab, of, node, in_vm);
        lab.in_a_vm_not_known(of, &format!("{what}: begun on {node}, in its VM {in_vm}"));
    }
    lab.let_go_by_its_next(of, what);
}

/// One left in one machine's VM, given a task by a parent in another's, may be in
/// either, so in none known: neither machine's harness begins its next on the
/// machine itself, nor that of what it asks for. So by a parent there by its task
/// alone, said to be on the machine after; by one in it; and though wanted already.
/// What it asked for before is where it was left.
#[test]
fn one_left_in_a_vm_given_a_task_from_anothers_may_be_in_either() {
    for parent_is in ["marked by its task alone", "in it"] {
        for wanted in [false, true] {
            for first in ["what it asked for", "itself"] {
                let what = |when: &str| format!("its parent {parent_is}, wanted already {wanted}, {first} said first: {when}");
                let mut lab = lab();
                let studio = lab.studio();
                let mac = lab.mac.clone();
                let (top, line) = lab.bare_line(3);
                let (middle, helps, under) = (&line[0], &line[1], &line[2]);
                // Its own helper from its turn in the VM, which runs on.
                lab.in_the_vm(helps);
                let older = lab.helper_of(helps);
                lab.set(&older, Some(lab.on()));
                lab.on_mac(&older, false);
                lab.ends(helps);
                lab.set(helps, Some(lab.on()));
                if wanted {
                    lab.wanted(helps);
                }
                let other = lab.vm_on(&studio);
                if parent_is == "in it" {
                    lab.in_vm_of(middle, &studio);
                } else {
                    lab.only_set_to_the_vm(&top);
                    lab.set(&top, Some(other));
                    lab.asks_again(&top, middle);
                    let row = lab.row(middle);
                    assert!(row.turn_vm_host == Some(PlacedVmHost::On(studio.clone())) && !row.turn_vm_marked, "{}: {row:?}", what("the premise"));
                }
                lab.asks_again(middle, helps);
                lab.in_a_vm_not_known(helps, &what("given the task"));
                lab.runs_in_vm_on(&older, &mac, &what("what it asked for before"));
                lab.asks_again(helps, under);
                lab.in_a_vm_not_known(under, &what("what it asked for"));
                if parent_is == "in it" {
                    lab.ends(middle);
                    lab.moves_to(middle, &mac);
                } else {
                    lab.on_mac(middle, false);
                }
                let words = if first == "itself" { [helps, under] } else { [under, helps] };
                for of in words {
                    lab.on_mac(of, false);
                }
                for (of, which) in [(helps, "itself"), (under, "what it asked for")] {
                    lab.in_a_vm_not_known(of, &what(which));
                }
                lab.marked_itself(&older, &what("what it asked for before, running on"));
                lab.runs_in_vm_on(&older, &mac, &what("what it asked for before, running on"));
                begun_on_either_it_is_in_a_vm_until_placed_outside(&mut lab, helps, [&mac, &studio], &what("itself"));
                begun_on_either_it_is_in_a_vm_until_placed_outside(&mut lab, under, [&mac, &studio], &what("what it asked for"));
            }
        }
    }
}

/// But whom its parent helps being only set to run in another machine's VM says
/// nothing of where it was left: it is there still, and what it asks for.
#[test]
fn one_left_in_a_vm_stays_there_as_the_top_of_its_line_is_set_to_anothers() {
    for said in [true, false] {
        let what = |when: &str| format!("the hub's word of it {said}: {when}");
        let mut lab = lab();
        let (mac, studio) = (lab.mac.clone(), lab.studio());
        let (top, line) = lab.bare_line(3);
        let (middle, helps, under) = (&line[0], &line[1], &line[2]);
        lab.in_the_vm(helps);
        lab.ends(helps);
        lab.set(helps, Some(lab.on()));
        lab.set(&top, Some(lab.on()));
        lab.wanted(&top);
        lab.on_mac(&top, false);
        lab.asks_again(&top, middle);
        let other = lab.vm_on(&studio);
        lab.set(&top, Some(other));
        let row = lab.row(middle);
        assert!(row.turn_placed_in_vm.is_none() && row.turn_node.is_none(), "{}: {row:?}", what("the premise: its parent said to be nowhere"));
        assert_eq!(lab.helps_in(middle), pill_record::HelpsInVm::On(studio.clone()), "{}", what("the premise: only set to it"));
        let left = lab.row(helps).turn_placed_in_vm;
        lab.asks_again(middle, helps);
        assert_eq!(lab.row(helps).turn_placed_in_vm, left, "{}", what("marked as it was"));
        lab.runs_in_vm_on(helps, &mac, &what("itself"));
        // One it only starts now is held to that VM, which its line is set to.
        let starts = lab.helper_of(middle);
        lab.runs_in_vm_on(&starts, &studio, &what("one its parent starts"));
        lab.archives(&starts);
        lab.asks_again(helps, under);
        lab.runs_in_vm_on(under, &mac, &what("what it asked for"));
        lab.on_mac(middle, false);
        if said {
            lab.on_mac(helps, false);
            lab.on_the_machine(helps, &what("itself, placed there"));
        } else {
            lab.ends(helps);
            begins_on(&mut lab, helps, &mac, false);
            lab.marked_itself(helps, &what("begun by its harness, in the VM"));
            lab.runs_in_vm_on(helps, &mac, &what("begun by its harness, in the VM"));
        }
        lab.on_mac(under, false);
        is_in_the_vm(&mut lab, under, &what("what it asked for"));
        lab.ends(helps);
        lab.runs_on_mac(helps);
        begun_again_it_is_there_until_placed_outside(&mut lab, under, &what("what it asked for"));
    }
}

/// A helper of one in the VM that the hub says it placed in a cloud sandbox, or
/// in another machine's VM, asked for what it did before from its parent's: that
/// one is there yet, made or given its task, whichever is said first; and though
/// its parent waited on it by name, or left that VM, before.
#[test]
fn what_a_helper_placed_away_from_its_parents_vm_asked_for_before_is_in_that_vm() {
    for away in ["in a cloud sandbox", "in another machine's VM"] {
        for made in [true, false] {
            for parent in ["in the VM", "waiting on it by name", "out of the VM"] {
                for first in ["what it asked for", "itself"] {
                    let what = |when: &str| format!("placed {away}, made {made}, its parent {parent}, {first} said first: {when}");
                    let mut lab = lab();
                    let (mac, studio) = (lab.mac.clone(), lab.studio());
                    let (top, line) = lab.bare_line(2);
                    lab.in_the_vm(&top);
                    let (helps, under) = if made {
                        let helps = lab.helper_of(&top);
                        let under = lab.helper_of(&helps);
                        lab.set(&under, Some(lab.on()));
                        (helps, under)
                    } else {
                        lab.asks_again(&top, &line[0]);
                        lab.asks_again(&line[0], &line[1]);
                        (line[0].clone(), line[1].clone())
                    };
                    match parent {
                        "waiting on it by name" => lab.waits_on(&top, &helps),
                        "out of the VM" => {
                            lab.ends(&top);
                            lab.moves_to(&top, &mac);
                        }
                        _ => {}
                    }
                    assert_eq!(lab.row(&helps).turn_vm_marked, parent != "in the VM", "{}", what("the premise: for certain or not"));
                    if first == "what it asked for" {
                        lab.on_mac(&under, false);
                        assert_eq!(lab.row(&under).turn_placed_in_vm, None, "{}", what("the premise: held by its line alone"));
                    }
                    if away == "in a cloud sandbox" {
                        lab.set(&helps, Some(ExecTarget::SandboxAuto));
                        lab.in_sandbox(&helps);
                    } else {
                        let other = lab.vm_on(&studio);
                        lab.set(&helps, Some(other));
                        lab.on_node(&helps, &studio, true);
                        lab.runs_in_vm_on(&helps, &studio, &what("itself"));
                    }
                    is_in_the_vm(&mut lab, &under, &what("what it asked for"));
                    lab.on_mac(&under, false);
                    is_in_the_vm(&mut lab, &under, &what("what it asked for, the word late or again"));

                    // Everyone above out of any VM.
                    if parent != "out of the VM" {
                        lab.ends(&top);
                        lab.moves_to(&top, &mac);
                    }
                    lab.ends(&helps);
                    lab.runs_on_mac(&helps);
                    is_in_the_vm(&mut lab, &under, &what("what it asked for, everyone above out of it"));
                    begun_again_it_is_there_until_placed_outside(&mut lab, &under, &what("what it asked for"));
                }
            }
        }
    }
}

/// Where the hub's word leaves one in the VM it was in, what it asked for there is
/// held by it as before, not marked: over, that one is on the machine the hub
/// placed it on. So as the word of a helper comes late, its parent in that VM yet,
/// and as that of the one in the VM is said again.
#[test]
fn what_one_that_stays_in_the_vm_asked_for_is_held_by_it_alone() {
    for again in [false, true] {
        let what = |when: &str| format!("said again of the one in the VM {again}: {when}");
        let mut lab = lab();
        let (top, line) = lab.bare_line(2);
        let (up, last) = if again { (&top, &line[0]) } else { (&line[0], &line[1]) };
        lab.in_the_vm(&top);
        if !again {
            lab.asks_again(&top, up);
        }
        lab.asks_on_mac(up, last);
        lab.on_mac(up, again);
        assert_eq!(lab.row(last).turn_placed_in_vm, None, "{}", what("not marked"));
        lab.held_on_mac(last, &what("held by its line"));
        lab.ends(last);
        lab.on_the_machine(last, &what("its own turn over"));
    }
}

/// One whose own harness began its turn in its machine's VM, given a task from
/// that VM as it runs, is marked as its parent leaves: only a turn the hub placed
/// in one itself needs none.
#[test]
fn a_helper_whose_harness_began_it_in_a_vm_is_marked_as_its_parent_leaves() {
    let mut lab = lab();
    let mac = lab.mac.clone();
    let (top, line) = lab.bare_line(1);
    let helps = &line[0];
    begins_on(&mut lab, helps, &mac, true);
    lab.in_the_vm(&top);
    lab.asks_again(&top, helps);
    let row = lab.row(helps);
    assert!(row.turn_in_vm && row.turn_node.is_none() && !row.turn_vm_marked, "the premise: in one by its harness's word: {row:?}");
    lab.ends(&top);
    lab.moves_to(&top, &mac);
    assert!(lab.row(helps).turn_vm_marked, "for certain");
    lab.on_mac(helps, false);
    lab.marked_itself(helps, "the word come late");
    lab.runs_in_vm_on(helps, &mac, "the word come late");
    lab.let_go_by_its_next(helps, "its next turn");
}

/// The hub's word said again of one in a cloud sandbox marks nothing it asked for
/// from there, though its parent gave it another task from the VM since.
#[test]
fn what_a_helper_asked_for_from_its_sandbox_is_not_in_its_parents_vm() {
    let mut lab = lab();
    let (top, line) = lab.bare_line(2);
    let (boxed, last) = (&line[0], &line[1]);
    lab.wanted(boxed);
    lab.in_sandbox(boxed);
    lab.in_the_vm(&top);
    lab.asks_again(&top, boxed);
    lab.asks_on_mac(boxed, last);
    lab.in_sandbox(boxed);
    assert_eq!(lab.row(last).turn_placed_in_vm, None, "said again");
    lab.on_the_machine(last, "said again");
}

/// One of a parent only set to run in the VM was never in it, once the hub says
/// it is on the machine, or in a cloud sandbox: nor is what it asked for in that
/// turn.
#[test]
fn what_a_helper_never_in_the_vm_asked_for_is_not_in_it() {
    for (made, boxed) in [(false, false), (true, false), (false, true), (true, true)] {
        let mut lab = lab();
        let (top, line) = lab.bare_line(2);
        lab.only_set_to_the_vm(&top);
        let (helps, under) = if made {
            let helps = lab.helper_of(&top);
            lab.set(&helps, Some(lab.on()));
            let under = lab.helper_of(&helps);
            lab.set(&under, Some(lab.on()));
            lab.placed_beside(&helps, &under);
            (helps, under)
        } else {
            lab.asks_again(&top, &line[0]);
            lab.asks_on_mac(&line[0], &line[1]);
            (line[0].clone(), line[1].clone())
        };
        lab.held_on_mac(&under, "the premise: held as whom it helps may be in it");
        if boxed {
            lab.set(&helps, Some(ExecTarget::SandboxAuto));
            lab.in_sandbox(&helps);
        } else {
            lab.on_mac(&helps, false);
            lab.on_the_machine(&helps, &format!("made {made}: itself"));
        }
        for of in [&helps, &under] {
            assert_eq!(lab.row(of).turn_placed_in_vm, None, "made {made}, in a sandbox {boxed}");
        }
        lab.on_the_machine(&under, &format!("made {made}, in a sandbox {boxed}: what it asked for"));
    }
}

/// One left in its own machine's VM is in that one, whatever VM it is set to run
/// in since: what it starts is put there.
#[test]
fn a_thread_left_in_a_vm_starts_helpers_there_though_set_to_anothers() {
    let mut lab = lab();
    let (mac, studio) = (lab.mac.clone(), lab.studio());
    let thread = lab.thread(None);
    lab.leaves_in_vm(&thread, &mac);
    let other = lab.vm_on(&studio);
    lab.set(&thread, Some(other));
    let row = lab.row(&thread);
    assert!(row.node.as_ref() == Some(&mac) && row.turn_vm_host.is_none(), "the premise: its own row says the machine: {row:?}");
    lab.runs_in_vm_on(&thread, &mac, "left there");
    let helps = lab.helper_of(&thread);
    assert_eq!(lab.row(&helps).target, Some(lab.vm()), "pinned to the VM it is in");
}

/// A row that names no machine, held by a line not known, says so itself: it is
/// not in the VM it is set to run in, nor in that of the machine whose harness
/// begins its next turn.
#[test]
fn a_helper_on_no_machine_held_by_a_line_not_known_is_in_no_vm_known() {
    let (mut lab, path) = lab_on_disk("unknown-host-nowhere");
    let studio = lab.studio();
    let (top, line) = lab.bare_line(3);
    let (middle, helps, under) = (&line[0], &line[1], &line[2]);
    lab.in_the_vm(&top);
    lab.asks_on_mac(&top, middle);
    lab.asks_on_mac(middle, helps);
    patch(&path, helps, serde_json::json!({ "node": null, "place": null, "turn_node": null }));
    let known = lab.row(middle).parent;
    patch(&path, middle, serde_json::json!({ "parent": { "thread": ThreadId::from_ulid(ulid::Ulid::new()), "as": "helper" } }));
    lab.ends(middle);
    let row = lab.row(helps);
    assert_eq!((&row.node, &row.turn_vm_host, row.turn_vm_marked), (&None, &Some(PlacedVmHost::Unknown), true), "{row:?}");
    // Known again, its line says a machine: its own row says none still.
    patch(&path, middle, serde_json::json!({ "parent": known }));
    let vm = lab.vm_on(&studio);
    lab.set(helps, Some(vm));
    assert_eq!((lab.kept(helps), lab.runtime(helps)), (Some(Kept::Vm), None), "set to run in a VM");
    let starts = HelperWanted { id: None, parent: helps.clone(), title: "Helps".into(), role: None, role_name: None, harness: None, model: None, item: None, no_queue: false, wait_mode: None, caller_in_vm: None, caller_node: None };
    assert_eq!(lab.not_allowed(Actor::Hub, Command::HubHelperWanted(starts), "starts one"), VM_CONFINED);
    lab.asks_again(helps, under);
    assert_eq!((lab.helps_in(under), lab.runtime(under)), (pill_record::HelpsInVm::Unknown, None), "one it asks for");

    lab.ends(under);
    lab.ends(helps);
    if lab.row(helps).state == ThreadState::Running {
        lab.ends(helps);
    }
    begins_on(&mut lab, helps, &studio, false);
    let row = lab.row(helps);
    assert_eq!((row.node.as_ref(), &row.turn_vm_host), (Some(&studio), &Some(PlacedVmHost::Unknown)), "begun: {row:?}");
    assert_eq!((lab.kept(helps), lab.runtime(helps)), (Some(Kept::Vm), None), "begun");
}

/// A later turn of a helper marked as in the VM that nothing marks it anew
/// with, one it was kept out of as it was given the task or the hub wanted of
/// it since, is what it is marked with once over: ended, or gone as the helper
/// is archived or its project stopped. So one it asked for then is held past
/// it, and one of the turn before, running yet, is marked itself.
#[test]
fn a_helpers_helper_is_held_past_a_later_turn_the_hub_never_placed() {
    for blocked in [true, false] {
        for over in ["ended", "archived", "its project stopped"] {
            let what = |when: &str| format!("kept out at first {blocked}, {over}: {when}");
            let mut lab = lab();
            let web = lab.w.project("Web");
            let ship = lab.w.outcome(&web, "Ship");
            let top = lab.w.thread(Some(&web), "Print quotes");
            let line = lab.bare_line_under(&top, 2);
            let (middle, last) = (&line[0], &line[1]);
            let ask = blocked.then(|| lab.blocks_itself(middle));
            lab.in_the_vm(&top);
            lab.asks_again(&top, middle);
            let mut older = None;
            if let Some(ask) = ask {
                let row = lab.row(middle);
                assert!(row.turn.is_none() && row.last_turn.is_some() && row.turn_placed_in_vm == lab.row(&top).turn, "{}: {row:?}", what("the premise, kept out"));
                lab.withdraws(&ask);
            } else {
                let helps = lab.helper_of(middle);
                lab.set(&helps, Some(lab.on()));
                lab.placed_beside(middle, &helps);
                lab.ends(middle);
                older = Some(helps);
            }
            lab.wanted(middle);
            let ran = lab.row(middle).turn;
            let row = lab.row(middle);
            assert!(row.turn_placed_in_vm.is_some() && row.turn_placed_in_vm != ran && row.turn_node.is_none(), "{}: {row:?}", what("the premise, marked with another"));
            lab.asks_on_mac(middle, last);
            lab.held_on_mac(last, &what("whom it helps running"));
            match over {
                "ended" => lab.ends(middle),
                "archived" => {
                    lab.w.ok(lab.w.member(), Command::ThreadArchive(OnThread { thread: middle.clone() }));
                }
                _ => {
                    // Those under it go on, by what each has claimed.
                    let mut items = Vec::new();
                    for helps in older.iter().chain([last]) {
                        let (item, _) = lab.w.file(lab.w.member(), ItemFile { project: Some(web.clone()), ..item_under(&ship, "Print quotes") });
                        lab.w.claim(helps, &item, HOUR).expect("claimed");
                        items.push(item);
                    }
                    lab.w.ok(lab.w.member(), Command::ProjectStop(ProjectPause { project: web.clone(), reason: "Stop".into(), keep: Keep { items, ..Keep::default() } }));
                    assert_eq!((lab.row(middle).state, lab.row(last).state), (ThreadState::Parked, ThreadState::Running), "{}", what("the premise"));
                }
            }
            let row = lab.row(middle);
            assert!(row.turn.is_none() && row.turn_placed_in_vm == ran, "{}: {row:?}", what("marked with it"));
            lab.held_on_mac(last, &what("past it"));
            if let Some(older) = older {
                lab.marked_itself(&older, &what("one of the turn before"));
            }
        }
    }
}

/// A helper the hub put in a cloud sandbox of its own is in no VM, whoever asked
/// for it, nor is what it asks for: beside it there, or placed on the machine.
/// Nor under one whose target names a VM only since, or whose parent is not
/// there. One in a sandbox is not marked as in the VM as whom it helps goes on.
#[test]
fn a_helper_in_a_cloud_sandbox_of_its_own_and_what_it_asks_for_are_in_no_vm() {
    use pill_record::HelpsInVm;
    let in_a_vm = |lab: &Lab, thread: &ThreadId| matches!(pill_record::runtime_of(&lab.w.store, &lab.row(thread)).unwrap(), Some(EffectiveRuntime::Vm { .. }));

    // Right under the VM, or under a helper in it.
    for deep in [1, 2] {
        let (mut lab, path) = lab_on_disk(&format!("in-cloud-{deep}"));
        let (top, line) = lab.bare_line(deep + 1);
        let (boxed, last) = (&line[deep - 1], &line[deep]);
        lab.in_the_vm(&top);
        let mut up = &top;
        for helper in &line[..deep] {
            lab.asks_again(up, helper);
            up = helper;
        }
        lab.in_sandbox(boxed);
        lab.asks_again(boxed, last);
        let row = lab.row(last);
        assert!(row.turn_node.is_none() && row.turn_placed_in_vm.is_none() && !pill_record::runs_off_machines(&row), "{deep} deep, the premise: {row:?}");
        for helps in [boxed, last] {
            assert_eq!(lab.helps_in(helps), HelpsInVm::No, "{deep} deep");
            assert!(!in_a_vm(&lab, helps), "{deep} deep");
        }
        patch(&path, boxed, serde_json::json!({ "parent": { "thread": ThreadId::from_ulid(ulid::Ulid::new()), "as": "helper" } }));
        for helps in [boxed, last] {
            assert_eq!(lab.helps_in(helps), HelpsInVm::No, "{deep} deep, its parent not there");
        }
    }

    // Given a task from the VM while its own turn runs in the sandbox.
    let mut one = lab();
    let (top, line) = one.bare_line(2);
    let (boxed, last) = (&line[0], &line[1]);
    one.wanted(boxed);
    one.in_sandbox(boxed);
    one.in_the_vm(&top);
    one.asks_again(&top, boxed);
    let row = one.row(boxed);
    assert!(pill_record::runs_off_machines(&row) && row.turn_placed_in_vm == row.turn, "the premise: marked, and in its sandbox: {row:?}");
    one.asks_on_mac(boxed, last);
    one.on_the_machine(last, "asked for from the sandbox");

    // Set to run in a VM next, in its sandbox still.
    let mut one = lab();
    let (top, line) = one.bare_line(1);
    one.set(&top, Some(ExecTarget::SandboxAuto));
    one.wanted(&top);
    one.in_sandbox(&top);
    one.asks_again(&top, &line[0]);
    one.set(&top, Some(one.vm()));
    assert_eq!(one.helps_in(&line[0]), HelpsInVm::No, "whom it helps set to a VM since");

    // In a sandbox itself as whom it helps goes on in the VM.
    let mut one = lab();
    let (top, line) = one.bare_line(1);
    let last = &line[0];
    one.in_the_vm(&top);
    one.asks_again(&top, last);
    one.in_sandbox(last);
    one.ends(&top);
    one.wanted(&top);
    one.on_mac(&top, true);
    let row = one.row(last);
    assert!(row.state == ThreadState::Running && row.helper_of_turn.is_some() && row.turn_placed_in_vm.is_none(), "not marked: {row:?}");
    assert_eq!(one.kept(last), Some(Kept::Sandbox));
}

/// A helper whose row says nothing of the VM it runs in, as the hub said it
/// placed it on that VM's host too, or as a hub from before it was marked left
/// it: one it asks for is held by whom that one helps, while it is at work.
/// Marked with its parent's turn alone, it says the VM itself, though its
/// parent is placed elsewhere since.
#[test]
fn a_helpers_helper_is_held_past_a_helper_that_names_no_vm() {
    for between in ["placed on the host", "not marked", "marked with its parent's turn"] {
        let (mut lab, path) = lab_on_disk(&format!("between-{}", between.replace([' ', '\''], "-")));
        let studio = lab.studio();
        let (top, line) = lab.bare_line(2);
        let (middle, last) = (&line[0], &line[1]);
        lab.in_the_vm(&top);
        let vms = lab.row(&top).turn.expect("its turn");
        if between == "placed on the host" {
            lab.asks_on_mac(&top, middle);
        } else {
            lab.asks_again(&top, middle);
        }
        lab.asks_on_mac(middle, last);
        match between {
            "not marked" => unsay(&path, middle, &["turn_placed_in_vm"]),
            "marked with its parent's turn" => patch(&path, middle, serde_json::json!({ "turn_placed_in_vm": vms })),
            _ => {}
        }
        let row = lab.row(middle);
        let marked = (between == "marked with its parent's turn").then_some(vms);
        assert!(row.turn.is_some() && !row.turn_in_vm && row.turn_placed_in_vm == marked, "{between}, the premise: {row:?}");
        lab.held_on_mac(last, &format!("{between}: the VM's turn running"));
        lab.ends(&top);
        lab.held_on_mac(last, &format!("{between}: past it"));
        if marked.is_some() {
            lab.moves_to(&top, &studio);
            lab.held_on_mac(last, &format!("{between}: the VM's thread on another machine"));
        }
        lab.ends(last);
        lab.on_the_machine(last, &format!("{between}: its own turn over"));
    }
}

/// However many are between, and however each is said to run there. Where the
/// line above them is not known, it is held as in a VM.
#[test]
fn a_deep_helper_is_held_by_the_vm_at_its_top_or_by_a_top_not_known() {
    for between in ["marked", "placed on the host", "not marked"] {
        for top_is in ["in the VM", "gone", "a ring"] {
            let what = format!("each between {between}, the top {top_is}");
            let (mut lab, path) = lab_on_disk(&format!("deep-{}-{}", between.replace(' ', "-"), top_is.replace(' ', "-")));
            let (top, line) = lab.bare_line(3);
            let (first, second, last) = (&line[0], &line[1], &line[2]);
            lab.in_the_vm(&top);
            for (up, helper) in [(&top, first), (first, second)] {
                if between == "placed on the host" {
                    lab.asks_on_mac(up, helper);
                } else {
                    lab.asks_again(up, helper);
                }
            }
            lab.asks_on_mac(second, last);
            if between == "not marked" {
                for helper in [first, second] {
                    unsay(&path, helper, &["turn_placed_in_vm"]);
                }
            }
            let gone = ThreadId::from_ulid(ulid::Ulid::new());
            match top_is {
                "gone" => patch(&path, first, serde_json::json!({ "parent": { "thread": gone, "as": "helper" } })),
                "a ring" => patch(&path, first, serde_json::json!({ "parent": { "thread": second, "as": "helper" }, "helper_of_turn": lab.row(second).turn })),
                _ => {}
            }
            // One marked says the VM by itself, whatever is above it.
            if top_is == "in the VM" || between == "marked" {
                lab.held_on_mac(last, &what);
            } else {
                lab.held_by_its_line(last, pill_record::HelpsInVm::Unknown, &what);
            }
        }
    }
}

/// One the hub placed on the machine is on it where no thread above is in a
/// VM: under one in a cloud sandbox, or that is only set to run in a VM next,
/// its turn on the machine still; under one in a cloud sandbox of its own,
/// whoever that one helps; and under one placed on the machine itself since.
#[test]
fn a_helpers_helper_on_the_machine_is_held_by_no_vm_it_is_not_in() {
    let cases = ["the top in a cloud sandbox", "the top in one, set to a VM since", "the top set to a VM, on the machine", "between in a cloud sandbox", "between on the machine since"];
    for case in cases {
        let mut lab = lab();
        let (top, line) = lab.bare_line(2);
        let (middle, last) = (&line[0], &line[1]);
        match case {
            "the top in a cloud sandbox" | "the top in one, set to a VM since" => {
                lab.set(&top, Some(ExecTarget::SandboxAuto));
                lab.wanted(&top);
                lab.in_sandbox(&top);
                lab.asks_again(&top, middle);
                if case == "the top in one, set to a VM since" {
                    lab.set(&top, Some(lab.vm()));
                }
                assert!(lab.row(middle).turn_node.is_none() && lab.row(middle).turn_placed_in_vm.is_none(), "{case}, the premise: run where its parent is");
            }
            "the top set to a VM, on the machine" => {
                lab.wanted(&top);
                lab.on_mac(&top, false);
                lab.set(&top, Some(lab.vm()));
                lab.asks_on_mac(&top, middle);
            }
            "between in a cloud sandbox" => {
                lab.in_the_vm(&top);
                lab.asks_again(&top, middle);
                lab.in_sandbox(middle);
                let row = lab.row(middle);
                assert!(pill_record::runs_off_machines(&row) && row.helper_of_turn == lab.row(&top).turn, "{case}, the premise: {row:?}");
            }
            _ => {
                lab.in_the_vm(&top);
                lab.asks_again(&top, middle);
                lab.ends(middle);
                lab.moves_to(middle, &lab.mac.clone());
                assert_eq!(lab.row(middle).helper_of_turn, None, "{case}, the premise");
            }
        }
        lab.asks_on_mac(middle, last);
        lab.on_the_machine(last, case);
    }
}

/// A thread whose turn is in its VM now, set to run on the machine meanwhile,
/// pins none there, itself or another, and is told it is in a VM; one only
/// left there is told its last turn was.
#[test]
fn a_thread_in_its_vm_that_moves_one_is_told_so_and_one_left_there_that_it_was() {
    let mut lab = lab();
    let mac = lab.mac.clone();
    let web = lab.w.project("Web");
    let hive = lab.w.hive(&web);
    let worker = lab.w.thread(Some(&web), "Builds it");
    lab.runs_on_mac(&worker);
    let place = place_of(&lab, &mac);
    let pin = |thread: &ThreadId| Command::ThreadPinPlace(ThreadPinPlace { thread: thread.clone(), place: Some(place.clone()) });
    let me = World::agent(&hive);
    lab.in_the_vm(&hive);
    lab.set(&hive, Some(lab.on()));
    assert!(lab.row(&hive).turn_in_vm && lab.row(&hive).turn_placed_in_vm.is_some(), "the premise");
    for thread in [&hive, &worker] {
        assert_eq!(lab.not_allowed(me.clone(), pin(thread), "in its VM"), VM_CONFINED);
    }
    lab.ends(&hive);
    for thread in [&hive, &worker] {
        assert_eq!(lab.not_allowed(me.clone(), pin(thread), "left there"), LEFT_MOVES_NOTHING);
    }
    lab.wanted(&hive);
    lab.on_mac(&hive, false);
    lab.w.ok(me, pin(&worker));
}

/// A task held in a batch with no role named, or taken back, to be started by
/// the hub: refused at once to a thread in a VM, or left in one, where its
/// worker would run on a machine, never taken and then turned off as it
/// starts. Only held back, it is; and from the machine, each is taken.
#[test]
fn a_batch_hands_on_no_task_out_of_a_vm_to_be_started() {
    for left in [true, false] {
        for reclaim in [false, true] {
            let what = format!("left {left}, reclaimed {reclaim}");
            let mut lab = lab();
            let (mac, studio) = (lab.mac.clone(), lab.studio());
            let web = lab.w.project("Web");
            lab.w.ok(lab.w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: web.clone(), target: Some(ExecTarget::Node { node: studio.clone() }) }));
            let hive = lab.w.hive(&web);
            let workhorse = lab.w.project_role(&web, ProjectRole::Workhorse);
            let ship = lab.w.outcome(&web, "Ship");
            let file = |title: &str| ItemFile { project: Some(web.clone()), holder: Some(Holder::Agent { role: Some(workhorse.clone()) }), auto_dispatch: Some(false), ..item_under(&ship, title) };
            let (plain, _) = lab.w.file(lab.w.member(), file("Plain"));
            let (placed, _) = lab.w.file(lab.w.member(), ItemFile { place: Some(place_of(&lab, &mac)), ..file("At a place") });
            if reclaim {
                for item in [&plain, &placed] {
                    let worker = lab.w.thread_in(&web, &workhorse, "Has it");
                    lab.w.claim(&worker, item, HOUR).expect("claimed");
                }
            }
            if left {
                lab.leaves_in_vm(&hive, &mac);
            } else {
                lab.in_the_vm(&hive);
            }
            let me = World::agent(&hive);
            let action = if reclaim { BatchAction::Reclaim } else { BatchAction::Hold };
            let batch = |auto: Option<bool>| Command::ItemBatch(ItemBatch { retention_sources: Default::default(), project: Some(web.clone()), action, items: vec![plain.clone(), placed.clone()], role: None, lease_ms: None, reason: None, recheck_condition: None, auto_dispatch: auto, note: None, prompt: None, target: None });
            let results = |lab: &mut Lab, auto: Option<bool>| match lab.w.ok(me.clone(), batch(auto)).output {
                Output::Batched { results, .. } => results,
                other => panic!("{other:?}"),
            };
            let before = threads(&lab);
            for result in results(&mut lab, Some(true)) {
                assert!(!result.ok && result.error.as_deref().is_some_and(|why| why.contains(VM_CONFINED)), "{what}: {result:?}");
            }
            assert_eq!(threads(&lab), before, "{what}: nobody is started or told");
            for item in [&plain, &placed] {
                let item = lab.w.item(item);
                assert_eq!((item.auto_dispatch, item.claim.is_some()), (false, reclaim), "{what}: as it was: {item:?}");
            }
            // From the machine, each is taken; and held back alone, from the VM.
            if left {
                lab.wanted(&hive);
                lab.on_mac(&hive, false);
                assert!(results(&mut lab, Some(true)).iter().all(|result| result.ok), "{what}: from the machine");
            } else {
                assert!(results(&mut lab, None).iter().all(|result| result.ok), "{what}: only held back");
            }
        }
    }
}

/// A thread left in a VM names back its own folder, a path of that VM's
/// machine, only for a thread that runs there: none it starts in another
/// machine's VM, nor any once it is set to run in a cloud sandbox, takes it.
#[test]
fn a_thread_left_in_a_vm_hands_its_folder_to_no_thread_elsewhere() {
    let mut lab = lab();
    let (mac, studio) = (lab.mac.clone(), lab.studio());
    let report = pill_proto::vm::VmReport { available: true, reason: None, driver: pill_proto::vm::VmDriverKind::VirtualizationFramework, settings: pill_proto::vm::VmSettings::default(), active: Vec::new() };
    lab.w.hub(Command::HubNodeVmReported(NodeVmReported { node: studio.clone(), report })).unwrap();
    let web = lab.w.project("Web");
    let works: ThreadId = made(&lab.w.ok(lab.w.member(), Command::ThreadCreate(ThreadCreate { folder: Some("/srv/web".into()), ..new_thread(Some(&web), "Works there") })));
    lab.leaves_in_vm(&works, &mac);
    let me = World::agent(&works);
    let create = |target: Option<ExecTarget>, folder: Option<&str>| Command::ThreadCreate(ThreadCreate { target, folder: folder.map(str::to_owned), ..new_thread(Some(&web), "Beside") });
    let folder = |lab: &mut Lab, command: Command| {
        let there: ThreadId = made(&lab.w.ok(me.clone(), command));
        lab.row(&there).folder
    };
    for named in [None, Some("/srv/web")] {
        assert_eq!(folder(&mut lab, create(None, named)).as_deref(), Some("/srv/web"), "in its own VM, named {named:?}");
    }
    let elsewhere = ExecTarget::Vm { node: studio };
    assert_eq!(folder(&mut lab, create(Some(elsewhere.clone()), None)), None, "in another machine's VM");
    assert!(lab.not_allowed(me.clone(), create(Some(elsewhere), Some("/srv/web")), "named back").contains("names its own folder only for a thread that runs where it does"));
    lab.set(&works, Some(ExecTarget::SandboxAuto));
    assert!(lab.row(&works).turn_placed_in_vm.is_some(), "the premise: left there still");
    assert!(lab.not_allowed(me, create(None, Some("/srv/web")), "set to a sandbox").contains("names its own folder only for a thread that runs where it does"));
}

/// Where the harness that asks for a helper is, as the hub says it
/// (`HelperWanted::caller_in_vm`): in the machine's VM, a new helper is in it for
/// certain, whatever the record has of its parent. The hub's word come late that
/// its run is on the machine leaves it there, its parent gone from it or not.
#[test]
fn a_helper_started_from_a_vm_the_hub_says_is_there_for_certain() {
    for parent_is in ["in the VM", "only set to run in it", "on the machine as the record has it"] {
        let mut lab = lab();
        let mac = lab.mac.clone();
        let top = lab.thread(None);
        match parent_is {
            "in the VM" => lab.in_the_vm(&top),
            "only set to run in it" => lab.only_set_to_the_vm(&top),
            _ => lab.moves_to(&top, &mac),
        }
        let helps = lab.asks_from(&top, None, Some(true), Some(&mac)).unwrap();
        assert_eq!(lab.says(&helps), (Some(lab.vm()), true, true, None), "{parent_is}");
        lab.runs_in_vm_on(&helps, &mac, parent_is);
        lab.on_mac(&helps, false);
        lab.marked_itself(&helps, &format!("{parent_is}: the word come late"));
        lab.ends(&top);
        lab.moves_to(&top, &mac);
        lab.on_mac(&helps, false);
        lab.marked_itself(&helps, &format!("{parent_is}: its parent gone, the word again"));
        lab.runs_in_vm_on(&helps, &mac, parent_is);
        lab.let_go_by_its_next(&helps, parent_is);
    }
}

/// So is a helper of the machine's own given a task from there, idle or at work
/// on the machine as it is given it; and one left in that VM is not let go of by
/// it, though the record has its parent on the machine.
#[test]
fn a_helper_given_a_task_from_a_vm_the_hub_says_is_there_for_certain() {
    for helper_is in ["idle", "running", "left in the VM"] {
        for parent_is in ["in the VM", "only set to run in it", "on the machine as the record has it"] {
            let what = |when: &str| format!("{helper_is}, its parent {parent_is}: {when}");
            let mut lab = lab();
            let mac = lab.mac.clone();
            let (top, line) = lab.bare_line(1);
            let helps = &line[0];
            match helper_is {
                "running" => {
                    lab.wanted(helps);
                    lab.on_mac(helps, false);
                }
                "left in the VM" => {
                    lab.in_the_vm(helps);
                    lab.ends(helps);
                    lab.set(helps, Some(lab.on()));
                }
                _ => {}
            }
            match parent_is {
                "in the VM" => lab.in_the_vm(&top),
                "only set to run in it" => lab.only_set_to_the_vm(&top),
                _ => lab.moves_to(&top, &mac),
            }
            lab.asks_from(&top, Some(helps), Some(true), Some(&mac)).unwrap();
            assert_eq!(lab.says(helps), (Some(lab.on()), true, true, None), "{}", what("given the task"));
            lab.marked_itself(helps, &what("given the task"));
            lab.on_mac(helps, false);
            lab.marked_itself(helps, &what("the word come late"));
            lab.ends(&top);
            lab.moves_to(&top, &mac);
            lab.on_mac(helps, false);
            lab.marked_itself(helps, &what("its parent gone, the word again"));
            lab.runs_in_vm_on(helps, &mac, &what("the machine's"));
            lab.let_go_by_its_next(helps, &what("its next turn"));
        }
    }
}

/// Said to be in a VM by no machine named, or by another than the one the record
/// has the parent in the VM of: which it is is not known. No new helper starts,
/// and one there already is in none known.
#[test]
fn a_vm_said_on_another_machine_than_the_records_is_on_none_known() {
    for named in [true, false] {
        for has in [true, false] {
            // The record has it nowhere, and the machine is named: no conflict.
            if named && !has {
                continue;
            }
            let what = |when: &str| format!("a machine named {named}, the record has it in a VM {has}: {when}");
            let mut lab = lab();
            let (mac, studio) = (lab.mac.clone(), lab.studio());
            let (top, line) = lab.bare_line(1);
            let helps = &line[0];
            if has {
                lab.in_the_vm(&top);
            } else {
                lab.moves_to(&top, &mac);
            }
            let on = named.then_some(&studio);
            let before = threads(&lab);
            let refused = lab.asks_from(&top, None, Some(true), on);
            assert!(matches!(&refused, Err(Rejected::NotAllowed { reason }) if reason == VM_CONFINED), "{}: {refused:?}", what("a new one"));
            assert_eq!(threads(&lab), before, "{}", what("no row is made"));

            lab.asks_from(&top, Some(helps), Some(true), on).unwrap();
            assert_eq!(lab.says(helps), (Some(lab.on()), true, true, Some(PlacedVmHost::Unknown)), "{}", what("one there already"));
            lab.in_a_vm_not_known(helps, &what("one there already"));
            lab.on_mac(helps, false);
            lab.in_a_vm_not_known(helps, &what("the word come late"));
            lab.let_go_by_its_next(helps, &what("its next turn"));
        }
    }
}

/// One left in another machine's VM than the hub says its parent asks from may be
/// in either, and what it asked for before is where it was left.
#[test]
fn one_left_in_another_machines_vm_than_the_hub_says_may_be_in_either() {
    let mut lab = lab();
    let (mac, studio) = (lab.mac.clone(), lab.studio());
    let (top, line) = lab.bare_line(1);
    let helps = &line[0];
    lab.in_vm_of(helps, &studio);
    let older = lab.helper_of(helps);
    lab.set(&older, Some(lab.on()));
    lab.ends(helps);
    lab.set(helps, Some(lab.on()));
    lab.moves_to(&top, &mac);
    lab.asks_from(&top, Some(helps), Some(true), Some(&mac)).unwrap();
    lab.in_a_vm_not_known(helps, "given the task");
    lab.marked_itself(&older, "what it asked for before");
    lab.runs_in_vm_on(&older, &studio, "what it asked for before");
    begun_on_either_it_is_in_a_vm_until_placed_outside(&mut lab, helps, [&mac, &studio], "its next");
}

/// A machine's word that the thread that asks is in no VM takes it out of none
/// the record has it in: by its turn, by its last, by whom it helps, by a line
/// not known, or in a cloud sandbox. All is as where nothing is said.
#[test]
fn a_word_that_the_asker_is_in_no_vm_takes_nothing_out_of_one() {
    for parent_is in ["in the VM", "left in the VM", "helping one in the VM", "under one not there", "in a cloud sandbox, set to the VM"] {
        let said = [None, Some(false)].map(|in_vm| {
            let (mut lab, path) = lab_on_disk(&format!("asker-says-none-{}-{}", parent_is.replace([' ', ','], "-"), in_vm.is_some()));
            let mac = lab.mac.clone();
            let (top, line) = lab.bare_line(2);
            let (middle, helps) = (&line[0], &line[1]);
            match parent_is {
                "in the VM" => lab.in_the_vm(middle),
                "left in the VM" => {
                    lab.in_the_vm(middle);
                    lab.ends(middle);
                    lab.set(middle, Some(lab.on()));
                    lab.wanted(middle);
                }
                "helping one in the VM" => {
                    lab.in_the_vm(&top);
                    lab.asks_on_mac(&top, middle);
                    patch(&path, middle, serde_json::json!({ "turn_node": null }));
                }
                "under one not there" => {
                    lab.wanted(middle);
                    patch(&path, middle, serde_json::json!({ "turn_node": null, "parent": { "thread": ThreadId::from_ulid(ulid::Ulid::new()), "as": "helper" } }));
                }
                _ => {
                    let cloud = ExecTarget::Sandbox { provider: lab.provider.clone() };
                    lab.set(middle, Some(cloud));
                    lab.wanted(middle);
                    lab.in_sandbox(middle);
                    lab.set(middle, Some(lab.vm()));
                }
            }
            let new = lab.asks_from(middle, None, in_vm, Some(&mac)).map(|new| lab.says(&new)).map_err(|refused| refused.to_string());
            lab.asks_from(middle, Some(helps), in_vm, Some(&mac)).unwrap();
            assert_eq!(lab.with_helped(helps), Some(Kept::Vm), "{parent_is}, said {in_vm:?}: {:?}", lab.row(helps));
            assert!(lab.row(helps).turn_placed_in_vm.is_some(), "{parent_is}, said {in_vm:?}: marked itself");
            // Each lab has a machine of its own: named alike, to be compared.
            let all = format!("{:?}", (&new, lab.says(helps), lab.runtime(helps))).replace(mac.as_str(), "the Mac");
            (new, all)
        });
        assert_eq!(said[0].1, said[1].1, "{parent_is}");
        match &said[1].0 {
            Ok(new) => assert!(new.1 && matches!(new.0, Some(ExecTarget::Vm { .. })), "{parent_is}: a new one: {new:?}"),
            Err(why) => assert_eq!((parent_is, why.contains(VM_CONFINED)), ("under one not there", true), "{why}"),
        }
    }
}

/// One whose parent is on the machine yet, only set to run in the VM next, is on
/// the machine with it where the machine says so: a new one is marked as in no VM,
/// though its later turns go there, and one given a task is not marked either.
/// With nothing said, both are held as in the VM, as ever.
#[test]
fn a_helper_of_one_only_set_to_a_vm_is_in_none_where_its_machine_says_so() {
    for in_vm in [None, Some(false)] {
        let held = in_vm.is_none();
        let what = |when: &str| format!("said {in_vm:?}: {when}");
        let mut lab = lab();
        let mac = lab.mac.clone();
        let (top, line) = lab.bare_line(2);
        let (helps, under) = (&line[0], &line[1]);
        lab.only_set_to_the_vm(&top);

        let new = lab.asks_from(&top, None, in_vm, Some(&mac)).unwrap();
        assert_eq!(lab.says(&new), (Some(lab.vm()), held, false, None), "{}", what("a new one"));
        assert_eq!(lab.kept(&new), Some(Kept::Vm), "{}", what("a new one, held by where its next turn goes"));

        lab.asks_from(&top, Some(helps), in_vm, Some(&mac)).unwrap();
        assert_eq!(lab.says(helps), (Some(lab.on()), held, false, None), "{}", what("given a task"));
        // And one that one gives a task, by where whom it helps is set to run.
        lab.asks_from(helps, Some(under), in_vm, Some(&mac)).unwrap();
        assert_eq!(lab.says(under), (Some(lab.on()), held, false, None), "{}", what("given one by that one"));
        // Its parent set back, nothing of it is in a VM.
        if !held {
            lab.set(&top, Some(lab.on()));
            for of in [helps, under] {
                lab.on_the_machine(of, &what("its parent set back"));
            }
        }
    }
}

/// But one left in the VM by a turn of its own stays there, given a task by such
/// a parent: only one on the machine, and set to run there, lets go of it.
#[test]
fn one_left_in_a_vm_is_let_go_of_by_no_parent_only_set_to_one() {
    let mut lab = lab();
    let mac = lab.mac.clone();
    let (top, line) = lab.bare_line(1);
    let helps = &line[0];
    lab.in_the_vm(helps);
    lab.ends(helps);
    lab.set(helps, Some(lab.on()));
    let left = lab.row(helps).turn_placed_in_vm;
    lab.only_set_to_the_vm(&top);
    lab.asks_from(&top, Some(helps), Some(false), Some(&mac)).unwrap();
    assert_eq!(lab.row(helps).turn_placed_in_vm, left, "marked as it was");
    lab.runs_in_vm_on(helps, &mac, "left there");

    lab.ends(helps);
    lab.set(&top, Some(lab.on()));
    lab.asks_from(&top, Some(helps), Some(false), Some(&mac)).unwrap();
    assert_eq!(lab.says(helps), (Some(lab.on()), false, false, None), "let go of");
    lab.on_the_machine(helps, "let go of");
}

/// One that runs yet in one machine's VM, as the hub placed its turn there, or
/// only marked so by a task before, and given another by a parent the hub says is
/// in another machine's, or in one on none known, may be in either: never said for
/// certain to be in the first, which would let the other machine's harness begin
/// its next out of any VM once its parent has left. What it asked for before is
/// where it was. Asked from the same machine's VM, it is in that one for certain.
#[test]
fn a_running_helper_the_hub_says_is_given_a_task_from_another_vm_is_on_none_known() {
    for placed in ["marked by its task alone", "placed in the VM", "placed in the VM, by a hub from before it was marked"] {
        for from in ["another machine's", "none known", "the same machine's"] {
            let what = |when: &str| format!("{placed}, from {from}: {when}");
            let (mut lab, path) = lab_on_disk(&format!("running-conflict-{}-{}", placed.replace([' ', ','], "-"), from.replace([' ', '\''], "-")));
            let (mac, studio) = (lab.mac.clone(), lab.studio());
            let (top, line) = lab.bare_line(1);
            let helps = &line[0];
            if placed == "marked by its task alone" {
                // Both run on the studio itself, the one that asks set to the
                // Mac's VM next: marked as in that one, and not for certain.
                lab.lives_on(helps, &studio);
                lab.moves_to(&top, &studio);
                lab.set(&top, Some(lab.vm()));
                lab.asks_from(&top, Some(helps), None, None).unwrap();
                let row = lab.row(helps);
                assert_eq!((row.turn_placed_in_vm == row.turn, row.turn_vm_marked, &row.turn_vm_host), (true, false, &Some(PlacedVmHost::On(mac.clone()))), "{}: {row:?}", what("the premise"));
            } else {
                lab.moves_to(&top, &studio);
                lab.in_the_vm(helps);
                assert!(lab.row(helps).turn_in_vm, "{}", what("the premise"));
            }
            lab.runs_in_vm_on(helps, &mac, &what("the premise"));
            let older = lab.helper_of(helps);
            lab.set(&older, Some(lab.on()));
            if placed.ends_with("marked") {
                unsay(&path, helps, &["turn_placed_in_vm"]);
            }
            let turn = lab.row(helps).turn;

            let on = match from {
                "another machine's" => Some(&studio),
                "none known" => None,
                _ => Some(&mac),
            };
            lab.asks_from(&top, Some(helps), Some(true), on).unwrap();
            let row = lab.row(helps);
            assert_eq!((row.state, &row.turn, &row.turn_placed_in_vm, row.turn_vm_marked), (ThreadState::Running, &turn, &turn, true), "{}: {row:?}", what("it runs on, marked"));
            if from == "the same machine's" {
                lab.runs_in_vm_on(helps, &mac, &what("given the task"));
                continue;
            }
            assert_eq!(row.turn_vm_host, Some(PlacedVmHost::Unknown), "{}", what("given the task"));
            lab.in_a_vm_not_known(helps, &what("given the task"));
            lab.runs_in_vm_on(&older, &mac, &what("what it asked for before"));

            // Its parent is on the machine from here: only its own row holds it.
            lab.ends(&top);
            lab.moves_to(&top, &studio);
            lab.ends(helps);
            begins_on(&mut lab, helps, &studio, false);
            lab.in_a_vm_not_known(helps, &what("begun on the studio itself"));
            begun_on_either_it_is_in_a_vm_until_placed_outside(&mut lab, helps, [&studio, &mac], &what("its next"));
        }
    }
}

/// So is one given its second task in one turn of its parent's, the first asked
/// for from another machine's VM than the hub then says that turn is in. Which it
/// is in is all that changes of it: it answers where it did, for the same turn.
#[test]
fn a_running_helper_asked_again_in_one_turn_its_parent_said_elsewhere_since_is_on_none_known() {
    let mut lab = lab();
    let (mac, studio) = (lab.mac.clone(), lab.studio());
    let (top, line) = lab.bare_line(1);
    let helps = &line[0];
    lab.set(&top, Some(lab.vm()));
    lab.wanted(&top);
    lab.asks_from(&top, Some(helps), Some(true), Some(&studio)).unwrap();
    lab.on_mac(&top, true);
    lab.runs_in_vm_on(&top, &mac, "the premise, its parent");
    lab.runs_in_vm_on(helps, &studio, "the premise");
    let before = lab.row(helps);
    assert_eq!((before.state, &before.helper_of_turn, &before.turn_placed_in_vm, &before.turn_node), (ThreadState::Running, &lab.row(&top).turn, &before.turn, &None), "the premise: at its task of this turn: {before:?}");

    lab.asks_again(&top, helps);
    lab.in_a_vm_not_known(helps, "given its second task");
    let row = lab.row(helps);
    assert_eq!((&row.turn, &row.helper_of_turn, &row.turn_reply_on, &row.directed_by), (&before.turn, &before.helper_of_turn, &before.turn_reply_on, &before.directed_by), "nothing else of it changed: {row:?}");
    held_on_none_known_as_its_parent_leaves(&mut lab, &top, helps, "given its second task");
}

/// A thread last placed in a cloud sandbox, that turn over and its next placed
/// nowhere yet, is on no machine: a machine's word come late that it is in no VM
/// takes nothing it asks for out of where it is held, in the sandbox or in a VM.
/// All is as where nothing is said.
#[test]
fn a_word_come_late_of_one_left_in_a_cloud_sandbox_takes_nothing_out() {
    for next in ["the cloud sandbox", "the VM"] {
        for helper_is in ["left in the cloud sandbox", "left in the VM", "on the machine"] {
            let said = [None, Some(false)].map(|in_vm| {
                let what = |when: &str| format!("set to {next}, its helper {helper_is}, said {in_vm:?}: {when}");
                let mut lab = lab();
                let mac = lab.mac.clone();
                let (top, line) = lab.bare_line(1);
                let helps = &line[0];
                let cloud = ExecTarget::Sandbox { provider: lab.provider.clone() };
                match helper_is {
                    "left in the cloud sandbox" => {
                        lab.set(helps, Some(cloud.clone()));
                        lab.wanted(helps);
                        lab.in_sandbox(helps);
                        lab.ends(helps);
                        lab.set(helps, Some(lab.on()));
                    }
                    "left in the VM" => {
                        lab.in_the_vm(helps);
                        lab.ends(helps);
                        lab.set(helps, Some(lab.on()));
                    }
                    _ => {}
                }
                lab.set(&top, Some(cloud));
                lab.wanted(&top);
                lab.in_sandbox(&top);
                lab.ends(&top);
                if next == "the VM" {
                    lab.set(&top, Some(lab.vm()));
                }
                lab.wanted(&top);
                let row = lab.row(&top);
                assert!(row.turn_off_machines.is_some() && row.turn_off_machines != row.turn && !pill_record::runs_off_machines(&row), "{}: {row:?}", what("the premise: left there, its next placed nowhere"));

                let before = lab.with_helped(helps);
                lab.asks_from(&top, Some(helps), in_vm, Some(&mac)).unwrap();
                assert!(lab.with_helped(helps).is_some() && lab.with_helped(helps) >= before, "{}: {:?}", what("held as before, or more strictly"), lab.row(helps));
                let new = lab.asks_from(&top, None, in_vm, Some(&mac)).unwrap();
                assert!(lab.with_helped(&new).is_some(), "{}: {:?}", what("a new one"), lab.row(&new));
                let named = |of: &ThreadId| format!("{:?}", (lab.says(of), lab.kept(of), lab.with_helped(of), lab.runtime(of), lab.row(of).turn_off_machines.is_some()));
                let all = format!("{} {}", named(helps), named(&new));
                all.replace(mac.as_str(), "the Mac").replace(lab.provider.as_str(), "the cloud")
            });
            assert_eq!(said[0], said[1], "set to {next}, its helper {helper_is}");
        }
    }
}

/// Whether one asks from an Isolated VM, for a run in a thread that is no helper
/// of its: by the hub's word that it does; by its own row, or whom it helps, or a
/// line not known, whatever a machine says or leaves unsaid; and only set to run in
/// one, but where its machine says it is in none.
#[test]
fn one_the_record_has_in_a_vm_asks_from_it_whatever_its_machine_says() {
    for (is, unsaid, says_none) in [
        ("on the machine", false, false),
        ("only set to the VM", true, false),
        ("in the VM", true, true),
        ("left in the VM", true, true),
        ("helping one in the VM", true, true),
        ("helping one only set to the VM", true, false),
        ("under one not there", true, true),
        ("under itself", true, true),
        ("not there", true, true),
        ("left in a cloud sandbox, set to the VM", true, true),
    ] {
        let (mut lab, path) = lab_on_disk(&format!("asks-from-{}", is.replace([' ', ','], "-")));
        let mac = lab.mac.clone();
        let (top, line) = lab.bare_line(1);
        let helps = &line[0];
        let mut asks = helps.clone();
        match is {
            "on the machine" => lab.moves_to(helps, &mac),
            "only set to the VM" => lab.only_set_to_the_vm(helps),
            "in the VM" => lab.in_the_vm(helps),
            "left in the VM" => {
                lab.in_the_vm(helps);
                lab.ends(helps);
                lab.set(helps, Some(lab.on()));
                lab.wanted(helps);
            }
            "helping one in the VM" => {
                lab.in_the_vm(&top);
                lab.asks_on_mac(&top, helps);
                patch(&path, helps, serde_json::json!({ "turn_node": null }));
            }
            "helping one only set to the VM" => {
                lab.only_set_to_the_vm(&top);
                lab.asks_from(&top, Some(helps), Some(false), Some(&mac)).unwrap();
            }
            "under one not there" => {
                lab.wanted(helps);
                patch(&path, helps, serde_json::json!({ "turn_node": null, "parent": { "thread": ThreadId::from_ulid(ulid::Ulid::new()), "as": "helper" } }));
            }
            "under itself" => {
                lab.wanted(helps);
                patch(&path, helps, serde_json::json!({ "turn_node": null, "parent": { "thread": helps, "as": "helper" } }));
            }
            "not there" => asks = ThreadId::from_ulid(ulid::Ulid::new()),
            _ => {
                let cloud = ExecTarget::Sandbox { provider: lab.provider.clone() };
                lab.set(helps, Some(cloud));
                lab.wanted(helps);
                lab.in_sandbox(helps);
                lab.ends(helps);
                lab.set(helps, Some(lab.vm()));
                lab.wanted(helps);
            }
        }
        let from_vm = |in_vm: Option<bool>| lab.w.store.asks_from_vm(&asks, in_vm, Some(&mac)).unwrap();
        assert_eq!([from_vm(Some(true)), from_vm(None), from_vm(Some(false))], [true, unsaid, says_none], "{is}: {:?}", lab.w.store.find::<Thread>(asks.as_str()).unwrap());
    }
}

/// A question asked again under its id, where it was asked from weighed otherwise
/// since (a reconnect, a hub upgraded or put back), is the same question while no
/// weighing of it says a VM: answered as at first, nothing started twice. Never
/// one said to be asked from a VM where it was not at first, nor the other way,
/// nor from another machine's.
#[test]
fn a_question_weighed_otherwise_when_asked_again_is_the_same_but_from_a_vm() {
    let mut lab = lab();
    let (mac, studio) = (lab.mac.clone(), lab.studio());
    let (top, line) = lab.bare_line(1);
    let helps = &line[0];
    lab.moves_to(&top, &mac);
    let none = [(None, None), (None, Some(&mac)), (Some(false), Some(&mac))];
    let vms = [(Some(true), Some(&mac)), (Some(true), Some(&studio)), (Some(true), None)];
    let all: Vec<_> = none.into_iter().chain(vms).collect();
    for (n, first) in all.iter().enumerate() {
        let id = format!("helper:{helps}:{n}");
        let mut asks = |(in_vm, node): (Option<bool>, Option<&NodeId>)| {
            let wanted = HelperWanted { id: Some(helps.clone()), parent: top.clone(), title: "Helps".into(), role: None, role_name: None, harness: None, model: None, item: None, no_queue: false, wait_mode: None, caller_in_vm: in_vm, caller_node: node.cloned() };
            let now = lab.w.now;
            lab.w.store.apply(&Envelope::new(id.clone(), Actor::Hub, Command::HubHelperWanted(wanted)), now)
        };
        let started = asks(*first).unwrap();
        assert!(!started.replayed && started.output == Output::Started, "{first:?}: {started:?}");
        for again in &all {
            let same = first == again || (first.0 != Some(true) && again.0 != Some(true));
            match asks(*again) {
                Ok(said) => assert!(same && said.replayed && said.output == Output::Started, "{first:?}, then {again:?}: {said:?}"),
                Err(refused) => assert!(!same && matches!(refused, Rejected::IdReused { .. }), "{first:?}, then {again:?}: {refused:?}"),
            }
        }
        lab.ends(helps);
    }
}
