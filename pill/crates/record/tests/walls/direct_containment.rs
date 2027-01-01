//! Where the member's direct word stops: his approvals setting, an Isolated
//! VM, an Agent-Managed server, a cloud sandbox, and standing approvals.
//!
//! From a thread on a bare machine, with approvals asking nothing first, his
//! word applies his settings at once. Under any other approvals, from an
//! Isolated VM, or from a cloud sandbox for a machine the thread does not
//! reach (or that takes no remote commands), the same call is asked of him.
//! The hub's door (`thread_direct_auth_for`) answers as the record does in
//! every case.
//!
//! Run with `cargo test -p pill-record --test walls direct_containment::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::vm::VmDriverKind;
use pill_proto::*;
use serde_json::{json, Value};

/// Where the calling thread runs.
#[derive(Clone, Copy, Debug, PartialEq)]
enum On {
    Bare,
    Vm,
    Cloud,
}

/// Who may use the one machine there is.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Machine {
    /// Everyone's.
    Open,
    /// The other project's alone.
    Limited,
}

struct Rig {
    w: World,
    mac: NodeId,
    mac_place: PlaceId,
    /// The calling thread's project, and another open one.
    web: ProjectId,
    other: ProjectId,
    /// A role of `web`'s that only reads and asks everything first.
    careful: RoleId,
    /// A standing approval, and a rule he said, both the workspace's.
    approval: RuleId,
    said: RuleId,
    /// A routine of `web`'s with a watcher, off.
    watcher: RoutineId,
    /// The calling thread, on the member's own message.
    talk: ThreadId,
}

fn command(name: &str, args: Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"))
}

fn asked(applied: &Applied) -> bool {
    matches!(applied.output, Output::Raised { .. })
}

fn only(project: &ProjectId) -> Reach {
    Reach { projects: ProjectReach::Only { projects: vec![project.clone()] }, threads: ThreadReach::None, ..Reach::nowhere() }
}

fn standing(gate: &str) -> RuleKind {
    RuleKind::Standing { standing: Standing { gate: gate.into(), limits: Limits::default(), per_thing: false, never: Vec::new(), notice_after_use: false } }
}

fn rule(scope: Scope, text: &str, kind: RuleKind, replaces: Vec<RuleId>) -> Command {
    Command::RuleAdd(RuleAdd { id: None, scope, role: None, text: text.into(), origin: None, kind, private: false, answers: Vec::new(), replaces })
}

fn gates_hive_decides() -> Vec<Gate> {
    default_gates().into_iter().map(|gate| Gate { decides: Decides::Hive, ..gate }).collect()
}

fn watch() -> Value {
    json!({ "kind": "watch", "script": { "kind": "argv", "program": "tail", "args": ["-f", "/tmp/log"] } })
}

fn turn() -> Value {
    json!({ "kind": "turn", "text": "Look at what changed" })
}

fn in_project(project: &ProjectId) -> Value {
    json!({ "kind": "project", "project": project })
}

fn watching(scope: Value, name: &str) -> Command {
    command("routine.create", json!({ "scope": scope, "name": name, "when": watch(), "does": turn() }))
}

/// The member's message to `thread`, taken by a turn of it.
fn his_turn(w: &mut World, thread: &ThreadId) {
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: thread.clone(), text: "Set it up, no need to ask".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    w.ok(Actor::Hub, Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: true, move_up_only_if_queued: false }));
    let row = w.store.find::<Thread>(thread.as_str()).unwrap().unwrap();
    assert_eq!(row.state, ThreadState::Running, "the turn runs");
    if let Some(head) = row.queued.first().map(|m| m.id.clone()) {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: head })).unwrap();
    }
    assert!(w.store.find::<Thread>(thread.as_str()).unwrap().unwrap().directed_by.is_some(), "the premise: his word");
}

/// A workspace with one machine, two projects, and a discussion of `web`'s
/// (or, `home`, a thread outside projects) running on the member's word.
fn rig(on: On, machine: Machine, remote: bool, home: bool) -> Rig {
    rig_in(World::new(), on, machine, remote, home)
}

/// [`rig`], in a record of its own.
fn rig_in(mut w: World, on: On, machine: Machine, remote: bool, home: bool) -> Rig {
    let mac: NodeId = made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: "MacBook Pro".into(), public_key: format!("sha256:{}", "01".repeat(32)) })));
    let report = pill_proto::vm::VmReport { available: true, reason: None, driver: VmDriverKind::VirtualizationFramework, settings: pill_proto::vm::VmSettings::default(), active: Vec::new() };
    w.hub(Command::HubNodeVmReported(NodeVmReported { node: mac.clone(), report })).unwrap();
    let web = w.project("Web");
    let other = w.project("Books");
    let mac_place = w.store.all::<Place>().unwrap().into_iter().find(|p| p.node.as_ref() == Some(&mac)).expect("the machine's place").id;
    // Said either way, whatever a machine starts with.
    w.ok(w.member(), Command::NodeRemoteCommandsConfigure(NodeRemoteCommandsConfigure { node: mac.clone(), enabled: remote }));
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
    w.ok(w.member(), Command::HarnessAdd(HarnessAdd { name: "tidy".into(), icon: None, version: "1.0.0".into(), from: String::new(), settings: Default::default(), available: false }));
    let careful = w.role("Careful", |r| {
        r.scope = Scope::Project { project: web.clone() };
        r.reads_only = true;
        r.asks_first = Some(AsksFirst::Everything);
    });
    let approval: RuleId = made(&w.ok(w.member(), rule(Scope::Workspace, "Post without asking", standing("board.post"), Vec::new())));
    let said: RuleId = made(&w.ok(w.member(), rule(Scope::Workspace, "Write in English", RuleKind::Way, Vec::new())));
    let watcher: RoutineId = made(&w.ok(w.member(), watching(in_project(&web), "Old watcher")));
    w.ok(w.member(), command("routine.turn_off", json!({ "routine": watcher })));
    let talk = if home { w.thread(None, "At home") } else { w.discussion(&web, "Set up") };
    if machine == Machine::Limited {
        w.ok(w.member(), Command::ReachSet(ReachSet { target: ReachTarget::Place { place: mac_place.clone() }, reach: Some(only(&other)), force: true, inherit: false }));
    }
    let target: Option<ExecTarget> = match on {
        On::Bare => None,
        On::Vm => Some(format!("vm:{mac}").parse().unwrap()),
        On::Cloud => Some(ExecTarget::SandboxAuto),
    };
    if let Some(target) = target {
        w.ok(w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: talk.clone(), target: Some(target), continue_with: None }));
    }
    his_turn(&mut w, &talk);
    Rig { w, mac, mac_place, web, other, careful, approval, said, watcher, talk }
}

impl Rig {
    fn approvals(&mut self, asks_first: AsksFirst) {
        self.w.ok(self.w.member(), Command::WorkspaceSetAsksFirst(SetAsksFirst { asks_first }));
    }

    /// Whether the hub's door would act for the thread at once.
    fn door(&self, command: &Command) -> bool {
        self.w.store.thread_direct_auth_for(&self.talk, command).unwrap().is_some()
    }

    /// The thread's `command` is asked of the member, changes nothing until
    /// he says yes, and the hub's door says the same.
    fn asks(&mut self, what: &str, command: Command) {
        let name = command.name();
        assert!(!self.door(&command), "{what}: the door would act on `{name}`");
        let applied = self.w.send(World::agent(&self.talk), command).unwrap_or_else(|why| panic!("{what}: `{name}` was refused: {why:?}"));
        assert!(asked(&applied), "{what}: `{name}` was not asked: {:?}", applied.output);
        assert!(events_of(&applied.events, EventKind::SettingChanged).is_empty(), "{what}: `{name}` changed something");
    }

    /// The thread's `command` names the machine, which it is not told of: it
    /// is refused as one that is not there, nothing is asked of the member,
    /// and the hub's door says the same.
    fn not_there(&mut self, what: &str, command: Command) {
        let name = command.name();
        assert!(!self.door(&command), "{what}: the door would act on `{name}`");
        let asks = self.w.store.all::<Ask>().unwrap().len();
        let refused = self.w.refused(World::agent(&self.talk), command);
        assert_eq!(refused, Rejected::NotFound { row: RowRef::new(RowKind::Node, self.mac.as_str()) }, "{what}: `{name}`");
        assert_eq!(self.w.store.all::<Ask>().unwrap().len(), asks, "{what}: `{name}` was asked");
    }

    /// Whether `command` names the machine itself, by its id.
    fn names_the_machine(&self, command: &Command) -> bool {
        serde_json::to_string(command).unwrap().contains(self.mac.as_str())
    }

    /// From an Isolated VM a connection is never even asked of him: it is
    /// checked on a machine outside the VM, so the command is refused
    /// (`routine::maker`). Anything else is asked.
    fn asks_from_a_vm(&mut self, what: &str, command: Command) {
        // Nor a folder outside the VM for itself.
        if matches!(command, Command::ThreadAllowPaths(_)) {
            assert!(!self.door(&command), "{what}: the door would act on it");
            let refused = self.w.refused(World::agent(&self.talk), command);
            assert!(matches!(&refused, Rejected::NotAllowed { reason } if reason.contains("runs in an Isolated VM")), "{what}: {refused:?}");
            return;
        }
        if !matches!(command, Command::ConnectionMake(_) | Command::ConnectionUpdate(_) | Command::ConnectionTest(_)) {
            return self.asks(what, command);
        }
        let name = command.name();
        assert!(!self.door(&command), "{what}: the door would act on `{name}`");
        let refused = self.w.refused(World::agent(&self.talk), command);
        assert!(matches!(&refused, Rejected::NotAllowed { reason } if reason.contains("inside an Isolated VM never sends")), "{what}: `{name}`: {refused:?}");
    }

    /// The thread's `command` is applied at once on the member's word, and
    /// the hub's door says so before it (for what only a member may send).
    fn applies(&mut self, what: &str, command: Command) {
        let name = command.name();
        if command.caller() == Caller::Member {
            assert!(self.door(&command), "{what}: the door would not act on `{name}`");
        }
        let applied = self.w.send(World::agent(&self.talk), command).unwrap_or_else(|why| panic!("{what}: `{name}` was refused: {why:?}"));
        assert!(!asked(&applied), "{what}: `{name}` was asked: {:?}", applied.output);
    }

    /// What touches the machine, one of each kind: all of them pass where
    /// the machine is the thread's to act on, and none where it is not.
    fn on_the_machine(&self) -> Vec<Command> {
        let mac = &self.mac;
        let file = SkillFileEntry { path: "SKILL.md".into(), sha256: "0a".repeat(32), size: 8, executable: false };
        vec![
            watching(in_project(&self.web), "Watcher"),
            command(
                "routine.create",
                json!({ "scope": in_project(&self.web), "name": "Gated", "when": { "kind": "manual" }, "does": turn(), "gate": { "script": { "kind": "argv", "program": "true" } } }),
            ),
            command(
                "routine.create",
                json!({ "scope": in_project(&self.web), "name": "Scripted", "when": { "kind": "manual" }, "does": { "kind": "script", "script": { "kind": "argv", "program": "true" } } }),
            ),
            command("routine.update", json!({ "routine": self.watcher, "does": { "kind": "turn", "text": "Say more" } })),
            command("routine.turn_on", json!({ "routine": self.watcher })),
            command("connection.make", json!({ "name": "Mail", "runs_on": { "on": "node", "node": mac }, "backend": { "type": "cli", "program": "mail-tool", "health_cmd": ["mail-tool", "status"] } })),
            command("node.set_mcp_servers", json!({ "node": mac, "servers": [{ "name": "notes", "target": "npx notes-mcp", "on": true }] })),
            command("node.set_skills", json!({ "node": mac, "skills": [] })),
            command("node.pause", json!({ "node": mac })),
            command("node.resume", json!({ "node": mac })),
            command("plugin.install", json!({ "id": "dev.example.line", "name": "Line", "version": "1.0.0", "manifest_hash": "sha256:9f2a", "source": { "kind": "file", "path": "/downloads/line.zip" }, "package": "/hub/plugins/line", "offers": { "addresses": ["phone"] } })),
            command("harness.set", json!({ "harness": "tidy", "settings": { "flag": "yes" } })),
            command("harness.set_version", json!({ "harness": "tidy", "version": "2.0.0" })),
            Command::SkillCreate(SkillCreate { slug: "notes".into(), name: "Notes".into(), kept: vec![file], ..Default::default() }),
            command("workspace.set_auto_update", json!({ "auto_update": "all" })),
            command("tts.local_model_download", json!({ "model_id": "kokoro-82m" })),
            command("workspace.set_release_channel", json!({ "release_channel": "redpill" })),
            command("place.update", json!({ "place": self.mac_place, "at_once": 3 })),
            Command::ReachSet(ReachSet { target: ReachTarget::Place { place: self.mac_place.clone() }, reach: Some(Reach::everywhere()), force: false, inherit: false }),
        ]
    }

    /// What gives a thread or a project a folder more to use: his to answer
    /// wherever the thread runs, whatever his word.
    fn gives_folders(&self) -> Vec<Command> {
        vec![
            command("thread.allow_paths", json!({ "paths": ["/srv/data"], "why": "To read it" })),
            command("thread.allow_paths", json!({ "paths": ["/srv/data"], "node": self.mac })),
            command("project.set_sent", json!({ "project": self.web, "sent": { "folders": ["/srv/shared"] } })),
            command("project.set_sent", json!({ "project": self.web, "sent": { "folders": [{ "path": "/srv/shared", "node": self.mac }] } })),
        ]
    }

    /// The member's settings that touch no machine.
    fn on_no_machine(&self) -> Vec<Command> {
        vec![
            command("workspace.set_timezone", json!({ "timezone": "Europe/Paris" })),
            command("card.set_public_links", json!({ "project": self.web, "allow": true })),
            command("project.set_gates", json!({ "project": self.other, "gates": default_gates() })),
            command("workspace.set_asks_first", json!({ "asks_first": "everything" })),
        ]
    }
}

/// Some a machine is in already are skipped, never asked: a sweep leaves
/// them out where that hides the answer.
fn changes_something(command: &Command) -> bool {
    !matches!(command, Command::NodeSetSkills(_) | Command::NodeResume(_))
}

/// On a bare machine, with approvals asking nothing first, his word applies
/// each at once: what runs on the machine, and what does not.
#[test]
fn on_a_bare_machine_his_word_applies_every_setting_at_once() {
    for home in [true, false] {
        // Whether other places may run commands there is nothing to a thread
        // on the machine itself.
        for remote in [true, false] {
            let what = format!("bare, home {home}, remote {remote}");
            let commands = {
                let r = rig(On::Bare, Machine::Open, remote, home);
                r.on_the_machine().len() + r.on_no_machine().len()
            };
            // A world each: some undo what the next needs.
            for at in 0..commands {
                let mut r = rig(On::Bare, Machine::Open, remote, home);
                let command = r.on_the_machine().into_iter().chain(r.on_no_machine()).nth(at).unwrap();
                if changes_something(&command) && !matches!(command, Command::ReachSet(_)) {
                    r.applies(&what, command);
                }
            }
        }
    }
}

/// His word gives no folder: a thread asks him for each one it, or its
/// project, would use, in every place it runs and under either folder
/// access (one taken under *All folders* would count once it is
/// *Fine-grained*); so does a helper its turn started. Fewer folders are
/// no such thing.
#[test]
fn his_word_never_gives_a_thread_or_a_project_folders() {
    for on in [On::Bare, On::Cloud] {
        for home in [true, false] {
            for mode in ["all_folders", "fine_grained"] {
                let what = format!("{on:?}, home {home}, {mode}");
                let mut r = rig(on, Machine::Open, true, home);
                r.w.ok(r.w.member(), command("workspace.set_folder_access", json!({ "mode": mode })));
                let helper: ThreadId = made(&r.w.ok(
                    Actor::Hub,
                    Command::HubHelperWanted(HelperWanted { id: None, parent: r.talk.clone(), title: "Look there".into(), role: None, role_name: None, harness: None, model: None, item: None, no_queue: false, wait_mode: None, caller_in_vm: None, caller_node: None }),
                ));
                let lead = r.talk.clone();
                for by in [lead, helper] {
                    r.talk = by;
                    let who = r.w.store.find::<Thread>(r.talk.as_str()).unwrap().unwrap();
                    assert!(who.directed_by.is_some(), "{what}: the premise: his word");
                    for command in r.gives_folders() {
                        r.asks(&what, command);
                    }
                    let now = r.w.store.find::<Thread>(r.talk.as_str()).unwrap().unwrap();
                    assert_eq!((now.granted_paths, now.node_paths), (who.granted_paths, who.node_paths), "{what}: nothing given");
                }
                assert!(r.w.store.find::<Project>(r.web.as_str()).unwrap().unwrap().settings.sent.folders.is_empty(), "{what}");
            }
        }
    }
    let mut r = rig(On::Bare, Machine::Open, true, false);
    let web = r.web.clone();
    r.w.ok(r.w.member(), command("project.set_sent", json!({ "project": web, "sent": { "folders": ["/srv/a", "/srv/b"] } })));
    r.applies("one fewer", command("project.set_sent", json!({ "project": web, "sent": { "folders": ["/srv/a"] } })));
}

/// Under any approvals but *nothing*, every one of his settings a thread
/// sends is asked, on his own turn too: the workspace's level, or its role's.
#[test]
fn every_level_of_approvals_but_nothing_asks_on_his_own_turn() {
    for level in [AsksFirst::Escalated, AsksFirst::Commands, AsksFirst::Everything] {
        for by_role in [false, true] {
            for home in [true, false] {
                if by_role && home {
                    continue; // A thread outside projects has no role.
                }
                let what = format!("{level:?}, by role {by_role}, home {home}");
                let mut r = rig(On::Bare, Machine::Open, true, home);
                if by_role {
                    let hive = r.w.project_role(&r.web, ProjectRole::Hive);
                    r.w.ok(r.w.member(), command("role.update", json!({ "role": hive, "asks_first": level })));
                } else {
                    r.approvals(level);
                }
                let mut commands: Vec<Command> = r.on_the_machine().into_iter().chain(r.gives_folders()).filter(changes_something).collect();
                commands.extend(r.on_no_machine().into_iter().filter(|c| !matches!(c, Command::WorkspaceSetAsksFirst(_))));
                // Ones `by_thread` applies in scope on a member's turn that
                // carries no direct word either.
                commands.push(command("workspace.set_rules_budget", json!({ "words": 4000 })));
                commands.push(command("workspace.set_asks_first", json!({ "asks_first": "nothing" })));
                commands.push(command("role.update", json!({ "role": r.careful, "at_once": 2 })));
                commands.push(rule(if home { Scope::Workspace } else { Scope::Project { project: r.web.clone() } }, "Deploy without asking", standing("deploys"), Vec::new()));
                for command in commands {
                    r.asks(&what, command);
                }
                // A role's own *nothing* is his say over the workspace's.
                if !home && !by_role {
                    let hive = r.w.project_role(&r.web, ProjectRole::Hive);
                    r.w.ok(r.w.member(), command("role.update", json!({ "role": hive, "asks_first": "nothing" })));
                    r.applies(&format!("{what}, its role asks nothing"), command("workspace.set_timezone", json!({ "timezone": "Asia/Dubai" })));
                }
            }
        }
    }
}

/// On his word a thread has threads ask him more, never less: the
/// workspace's approvals lowered, a role's lowered (or left to a workspace
/// that asks less), a new role below the workspace, or a role that only
/// reads let write, are each asked.
#[test]
fn a_thread_never_has_threads_ask_less_on_his_word() {
    // Its role asks nothing, the workspace everything.
    let strict = || {
        let mut r = rig(On::Bare, Machine::Open, true, false);
        let hive = r.w.project_role(&r.web, ProjectRole::Hive);
        r.w.ok(r.w.member(), command("role.update", json!({ "role": hive, "asks_first": "nothing" })));
        r.approvals(AsksFirst::Commands);
        r
    };
    let mut r = strict();
    for lower in ["nothing", "escalated"] {
        r.asks("the workspace's lowered", command("workspace.set_asks_first", json!({ "asks_first": lower })));
    }
    r.applies("the workspace's raised", command("workspace.set_asks_first", json!({ "asks_first": "everything" })));

    let mut r = strict();
    let careful = r.careful.clone();
    for change in [
        json!({ "role": careful, "asks_first": "nothing" }),
        json!({ "role": careful, "asks_first": "commands" }),
        // Emptied, it asks as the workspace says: less than it did.
        json!({ "role": careful, "clear": ["asks_first"] }),
        json!({ "role": careful, "reads_only": false }),
        // Beside a change that alone would apply.
        json!({ "role": careful, "at_once": 3, "reads_only": false }),
    ] {
        r.asks(&format!("{change}"), command("role.update", change.clone()));
    }
    let kept = r.w.store.find::<Role>(careful.as_str()).unwrap().unwrap();
    assert_eq!((kept.asks_first, kept.reads_only), (Some(AsksFirst::Everything), true));
    r.applies("at once", command("role.update", json!({ "role": careful, "at_once": 3 })));
    let workhorse = r.w.project_role(&r.web, ProjectRole::Workhorse);
    r.applies("a role's raised", command("role.update", json!({ "role": workhorse, "asks_first": "everything" })));
    r.applies("a role made to only read", command("role.update", json!({ "role": workhorse, "reads_only": true })));
    r.asks("another project's new role below the workspace", command("role.create", json!({ "scope": in_project(&r.other), "name": "Loose", "asks_first": "nothing" })));

    let mut r = rig(On::Bare, Machine::Open, true, false);
    r.applies("nothing to everything", command("workspace.set_asks_first", json!({ "asks_first": "everything" })));
}

/// From an Isolated VM nothing that touches a machine, widens who may do
/// what, or reaches past its own project is applied, even with approvals
/// asking nothing first, remote commands on, and the machine its own to
/// reach; its own project's ordinary settings still are.
#[test]
fn an_isolated_vms_thread_asks_for_everything_past_its_own_project() {
    for home in [true, false] {
        let what = format!("vm, home {home}");
        let mut r = rig(On::Vm, Machine::Open, true, home);
        let (web, other, mac, careful) = (r.web.clone(), r.other.clone(), r.mac.clone(), r.careful.clone());
        let mut commands: Vec<Command> = r.on_the_machine().into_iter().chain(r.gives_folders()).chain(r.on_no_machine()).filter(changes_something).collect();
        commands.extend([
            watching(json!({ "kind": "workspace" }), "Everyone's"),
            watching(in_project(&other), "Another project's"),
            // A routine with no program still starts turns where no VM is.
            command("routine.create", json!({ "scope": in_project(&web), "name": "Morning", "when": { "kind": "manual" }, "does": turn() })),
            command("role.update", json!({ "role": careful, "at_once": 2 })),
            command("role.create", json!({ "scope": in_project(&web), "name": "Another" })),
            command("project.create", json!({ "name": "Out of here" })),
            command("project.set_places", json!({ "project": web, "tasks": [{ "place": r.mac_place, "on": true }] })),
            command("workspace.set_target", json!({ "target": format!("node:{mac}") })),
            command("project.set_target", json!({ "project": web, "target": format!("node:{mac}") })),
            command("node.vm_configure", json!({ "node": mac, "enabled": false })),
            command("node.cua_configure", json!({ "node": mac, "enabled": false })),
            command("node.turn_off", json!({ "node": mac })),
            command("workspace.set_rules_budget", json!({ "words": 4000 })),
            command("place.remove", json!({ "place": r.mac_place })),
            // Who decides its own project's gates, as they are or its Hive.
            command("project.set_gates", json!({ "project": web, "gates": default_gates() })),
            command("project.set_gates", json!({ "project": web, "gates": gates_hive_decides() })),
        ]);
        for command in commands {
            r.asks_from_a_vm(&what, command);
        }
        let kept = r.w.store.find::<Project>(web.as_str()).unwrap().unwrap().settings.gates;
        assert!(!kept.iter().any(|gate| gate.decides == Decides::Hive), "{what}: {kept:?}");
        if !home {
            r.applies(&what, command("project.set_hive_heartbeat", json!({ "project": web, "minutes": 30 })));
            // On an uninstructed turn a thread still does none of what
            // anyone may send that opens a way out.
            r.w.hub(Command::HubTurnEnded(OnThread { thread: r.talk.clone() })).unwrap();
            r.asks("vm, no turn", command("role.create", json!({ "scope": in_project(&web), "name": "Another" })));
        }
    }
}

/// A cloud sandbox's thread that reaches the machine, with remote commands
/// on there, sets it up at once on his word.
#[test]
fn a_cloud_sandboxs_thread_applies_what_runs_on_a_machine_open_to_it() {
    for home in [true, false] {
        let commands = {
            let r = rig(On::Cloud, Machine::Open, true, home);
            r.on_the_machine().len() + r.on_no_machine().len()
        };
        for at in 0..commands {
            let mut r = rig(On::Cloud, Machine::Open, true, home);
            let command = r.on_the_machine().into_iter().chain(r.on_no_machine()).nth(at).unwrap();
            if changes_something(&command) && !matches!(command, Command::ReachSet(_)) {
                r.applies(&format!("cloud, home {home}"), command);
            }
        }
    }
}

/// With remote commands off on it, or where another project keeps the
/// machine to itself, nothing of his word runs there or sets it up from a
/// cloud sandbox; what touches no machine still applies. Kept to another
/// project, the machine is one the thread is not told of: what names it is
/// refused as naming one that is not there, never asked; the rest is asked.
#[test]
fn a_cloud_sandboxs_thread_asks_for_a_machine_it_may_not_act_on() {
    for (machine, remote) in [(Machine::Open, false), (Machine::Limited, true), (Machine::Limited, false)] {
        for home in [true, false] {
            let what = format!("cloud, {machine:?}, remote {remote}, home {home}");
            let mut r = rig(On::Cloud, machine, remote, home);
            let (web, other) = (r.web.clone(), r.other.clone());
            let mut commands: Vec<Command> = r.on_the_machine().into_iter().filter(changes_something).collect();
            if machine == Machine::Open {
                // Its reach as it is, or narrowed: a change of who may use it.
                commands.retain(|c| !matches!(c, Command::ReachSet(_)));
                commands.push(Command::ReachSet(ReachSet { target: ReachTarget::Place { place: r.mac_place.clone() }, reach: Some(only(&other)), force: true, inherit: false }));
                commands.push(command("project.set_places", json!({ "project": web, "tasks": [{ "place": r.mac_place, "on": true }] })));
            }
            commands.extend([
                watching(json!({ "kind": "workspace" }), "Everyone's"),
                watching(in_project(&other), "The other project's"),
                // Named outright, or by a kind any machine may be.
                command("routine.create", json!({ "scope": in_project(&web), "name": "Any mac", "when": { "kind": "watch", "script": { "kind": "argv", "program": "true" }, "runs_on": { "kind": "kind", "node_kind": "macos" } }, "does": turn() })),
                command("routine.create", json!({ "scope": in_project(&other), "name": "Its turns", "when": { "kind": "manual" }, "does": turn() })),
                command("place.remove", json!({ "place": r.mac_place })),
                command("place.add", json!({ "name": "Another", "where": "here", "at_once": 1, "when_full": { "then": "queue" } })),
            ]);
            let mut untold = 0;
            for command in commands {
                if machine == Machine::Limited && r.names_the_machine(&command) {
                    r.not_there(&what, command);
                    untold += 1;
                } else {
                    r.asks(&what, command);
                }
            }
            assert_eq!(untold > 0, machine == Machine::Limited, "{what}: the premise");
            assert_eq!(r.w.store.all::<Routine>().unwrap().len(), 1, "{what}: none was made");
            for command in r.on_no_machine() {
                r.applies(&what, command);
            }
        }
    }
}

/// A scope never lends reach: with one machine open to the thread and
/// another kept to the other project, a routine of that project (or a
/// setting every machine takes) is asked, its own project's applied.
#[test]
fn a_scope_never_lends_a_cloud_sandboxs_thread_another_projects_machine() {
    let mut r = rig(On::Cloud, Machine::Open, true, false);
    let studio: NodeId = made(&r.w.ok(r.w.member(), Command::NodePair(NodePair { id: None, name: "Studio".into(), public_key: format!("sha256:{}", "02".repeat(32)) })));
    let studio_place = r.w.store.all::<Place>().unwrap().into_iter().find(|p| p.node.as_ref() == Some(&studio)).unwrap().id;
    r.w.ok(r.w.member(), Command::NodeRemoteCommandsConfigure(NodeRemoteCommandsConfigure { node: studio.clone(), enabled: true }));
    r.w.ok(r.w.member(), Command::ReachSet(ReachSet { target: ReachTarget::Place { place: studio_place }, reach: Some(only(&r.other)), force: true, inherit: false }));
    let (web, other) = (r.web.clone(), r.other.clone());
    r.asks("the other project's", watching(in_project(&other), "Theirs"));
    r.asks("every machine's", command("harness.set", json!({ "harness": "tidy", "settings": { "flag": "yes" } })));
    r.applies("its own", watching(in_project(&web), "Ours"));
    // One machine with remote commands off is enough to ask.
    r.w.ok(r.w.member(), Command::NodeRemoteCommandsConfigure(NodeRemoteCommandsConfigure { node: r.mac.clone(), enabled: false }));
    r.asks("its own, off", watching(in_project(&web), "Ours too"));
}

/// A folder sent with a project's work is weighed by the machine it is
/// bound to: another machine closed to the thread is nothing to it. One
/// added is his to answer even there; one dropped is not.
#[test]
fn a_cloud_sandboxs_thread_sends_a_folder_only_from_a_machine_open_to_it() {
    let mut r = rig(On::Cloud, Machine::Open, true, false);
    let (web, mac) = (r.web.clone(), r.mac.clone());
    let studio: NodeId = made(&r.w.ok(r.w.member(), Command::NodePair(NodePair { id: None, name: "Studio".into(), public_key: format!("sha256:{}", "02".repeat(32)) })));
    r.w.ok(r.w.member(), Command::NodeRemoteCommandsConfigure(NodeRemoteCommandsConfigure { node: studio.clone(), enabled: false }));
    let sent = |folders: Value| command("project.set_sent", json!({ "project": web, "sent": { "folders": folders } }));
    r.asks("on any machine", sent(json!(["/srv/shared"])));
    r.asks("on the closed one", sent(json!([{ "path": "/srv/shared", "node": studio }])));
    r.asks("on the open one", sent(json!([{ "path": "/srv/shared", "node": mac }])));
    r.w.ok(r.w.member(), sent(json!([{ "path": "/srv/shared", "node": mac }])));
    r.applies("dropped", sent(json!([])));
}

/// With no machine paired nothing serves the work: what needs one is asked.
#[test]
fn a_cloud_sandboxs_thread_asks_when_no_machine_serves_the_work() {
    let mut r = rig(On::Cloud, Machine::Open, true, false);
    let web = r.web.clone();
    r.w.ok(r.w.member(), Command::NodeRevoke(OnNode { node: r.mac.clone() }));
    r.asks("no machine", watching(in_project(&web), "Watcher"));
    r.asks("no machine", command("harness.set", json!({ "harness": "tidy", "settings": { "flag": "yes" } })));
}

/// The machine's remote commands turned on or off, whatever they were.
fn remote_commands(r: &mut Rig, enabled: bool) {
    r.w.ok(r.w.member(), Command::NodeRemoteCommandsConfigure(NodeRemoteCommandsConfigure { node: r.mac.clone(), enabled }));
}

/// A cloud sandbox's Hive starts no command on the machine a helper of its
/// project's works on past that machine's remote commands.
#[test]
fn a_cloud_sandboxs_hive_starts_no_job_on_a_helpers_closed_machine() {
    for remote in [false, true] {
        let mut r = rig(On::Cloud, Machine::Open, remote, false);
        let web = r.web.clone();
        // Its helper is started while the machine is open: a Hive in the
        // cloud starts none on a closed one. Closed after, where it is.
        remote_commands(&mut r, true);
        let worker = r.w.thread(Some(&web), "Print quotes");
        remote_commands(&mut r, remote);
        r.w.ok(r.w.member(), Command::ThreadPinPlace(ThreadPinPlace { thread: worker.clone(), place: Some(r.mac_place.clone()) }));
        r.w.hub(Command::HubTurnWanted(TurnWanted { thread: worker.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
        let turn = r.w.store.find::<Thread>(worker.as_str()).unwrap().unwrap().turn.expect("a turn");
        r.w.hub(Command::HubTurnStarted(TurnStart { thread: worker.clone(), turn, node: Some(r.mac.clone()), harness: None, model: None, after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false, node_begun: false })).unwrap();
        for node in [None, Some(r.mac.clone())] {
            let job = Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: worker.clone(), command: "make".into(), place: None, sandbox: None, notify_on_end: None, node: node.clone(), folder: None, if_allowed: false });
            let what = format!("remote {remote}, node {node:?}");
            if remote {
                r.applies(&what, job);
            } else {
                r.asks(&what, job);
            }
        }
    }
}

/// A sandbox's job for a helper packs the helper's folder on its machine,
/// or unpacks what it brings back there: held to that machine as a command
/// on it is. One that does neither touches none, and runs.
#[test]
fn a_cloud_sandboxs_hive_packs_and_unpacks_on_no_closed_machine() {
    for remote in [false, true] {
        let mut r = rig(On::Cloud, Machine::Open, remote, false);
        r.w.ok(
            r.w.member(),
            Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true }),
        );
        let web = r.web.clone();
        // Its helper is started while the machine is open: a Hive in the
        // cloud starts none on a closed one. Closed after, where it is.
        remote_commands(&mut r, true);
        let worker = r.w.thread(Some(&web), "Print quotes");
        remote_commands(&mut r, remote);
        r.w.ok(r.w.member(), Command::ThreadPinPlace(ThreadPinPlace { thread: worker.clone(), place: Some(r.mac_place.clone()) }));
        r.w.hub(Command::HubTurnWanted(TurnWanted { thread: worker.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
        let turn = r.w.store.find::<Thread>(worker.as_str()).unwrap().unwrap().turn.expect("a turn");
        r.w.hub(Command::HubTurnStarted(TurnStart { thread: worker.clone(), turn, node: Some(r.mac.clone()), harness: None, model: None, after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false, node_begun: false })).unwrap();
        let back = format!("~/.pill/node/threads/{worker}/out");
        let job = |sandbox: Value| command("job.start", json!({ "thread": worker, "command": "make", "sandbox": sandbox }));
        for (kind, sandbox) in [("upload", json!({})), ("pull", json!({ "upload": false, "pull": { "paths": ["out"], "to": back } }))] {
            let what = format!("{kind}, remote {remote}");
            let jobs = r.w.store.all::<Job>().unwrap().len();
            if remote {
                r.applies(&what, job(sandbox));
            } else {
                // Why, naming neither the machine nor whose it is.
                let applied = r.w.ok(World::agent(&r.talk), job(sandbox.clone()));
                assert_eq!(events_of(&applied.events, EventKind::SettingAsked)[0].detail["why"], "this thread runs in a cloud sandbox and cannot pack or unpack on that machine unasked", "{what}");
                r.asks(&what, job(sandbox));
                assert_eq!(r.w.store.all::<Job>().unwrap().len(), jobs, "{what}: none was started");
            }
        }
        r.applies(&format!("neither, remote {remote}"), job(json!({ "upload": false })));
    }
}

/// A worker of `web`'s, started while the machine is open (a Hive in the
/// cloud starts none on a closed one), its turn running on that machine.
fn worker_on_the_machine(r: &mut Rig, remote: bool) -> ThreadId {
    let web = r.web.clone();
    remote_commands(r, true);
    let worker = r.w.thread(Some(&web), "Print quotes");
    remote_commands(r, remote);
    runs_on_the_machine(r, &worker);
    worker
}

/// A turn of `thread` runs on the machine.
fn runs_on_the_machine(r: &mut Rig, thread: &ThreadId) {
    r.w.ok(r.w.member(), Command::ThreadPinPlace(ThreadPinPlace { thread: thread.clone(), place: Some(r.mac_place.clone()) }));
    turn_wanted(r, thread);
    let turn = row(r, thread).turn.expect("a turn");
    r.w.hub(Command::HubTurnStarted(TurnStart { thread: thread.clone(), turn, node: Some(r.mac.clone()), harness: None, model: None, after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false, node_begun: false })).unwrap();
    assert_eq!(row(r, thread).node.as_ref(), Some(&r.mac), "the premise: it runs on the machine");
}

/// `worker`'s jobs that touch the machine it is on: a command there, and a
/// sandbox's that packs its folder there or unpacks what it brings back.
fn jobs_on_its_machine(worker: &ThreadId) -> Vec<(&'static str, Command)> {
    let back = format!("~/.pill/node/threads/{worker}/out");
    vec![
        ("command", command("job.start", json!({ "thread": worker, "command": "make" }))),
        ("upload", command("job.start", json!({ "thread": worker, "command": "make", "sandbox": {} }))),
        ("folder", command("job.start", json!({ "thread": worker, "command": "make", "sandbox": { "folder": format!("~/.pill/node/threads/{worker}") } }))),
        ("pull", command("job.start", json!({ "thread": worker, "command": "make", "sandbox": { "upload": false, "pull": { "paths": ["out"], "to": back } } }))),
    ]
}

/// A cloud sandbox's Hive sets a helper on a machine to run in a sandbox
/// next: until a turn of it runs there, its folders are that machine's, so
/// a job for it is held to that machine still, its turn running or over,
/// and its next one wanted but not placed.
#[test]
fn a_cloud_sandboxs_hive_gets_past_no_closed_machine_by_moving_its_helpers_target() {
    let lab = |r: &Rig| r.w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers[0].id.clone();
    for remote in [false, true] {
        for to in ["auto", "named", "chain"] {
            for stage in ["running", "asleep", "next wanted"] {
                let mut r = rig(On::Cloud, Machine::Open, remote, false);
                heavy_jobs(&mut r);
                let worker = worker_on_the_machine(&mut r, remote);
                let target = match to {
                    "auto" => ExecTarget::SandboxAuto,
                    "named" => ExecTarget::Sandbox { provider: lab(&r) },
                    _ => ExecTarget::SandboxChain { providers: r.w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers.iter().map(|p| p.id.clone()).collect() },
                };
                // The Hive's own, unasked, as any move of its helpers is.
                let moved = r.w.ok(World::agent(&r.talk), set_target(&worker, target.clone()));
                assert!(!asked(&moved), "the premise: it sets the target itself: {:?}", moved.output);
                if stage != "running" {
                    turn_ends(&mut r, &worker);
                }
                if stage == "next wanted" {
                    turn_wanted(&mut r, &worker);
                }
                let now = row(&r, &worker);
                assert_eq!((now.target.as_ref(), now.node.as_ref(), now.sandbox_provider.as_ref()), (Some(&target), Some(&r.mac), None), "{stage}: the premise: it is on the machine still");
                for (kind, job) in jobs_on_its_machine(&worker) {
                    let what = format!("{kind}, {stage}, to {to}, remote {remote}");
                    let jobs = r.w.store.all::<Job>().unwrap().len();
                    if remote {
                        r.applies(&what, job);
                    } else {
                        r.asks(&what, job);
                        assert_eq!(r.w.store.all::<Job>().unwrap().len(), jobs, "{what}: none was started");
                    }
                }
                // One that touches no machine is nothing to it.
                r.applies(&format!("neither, {stage}, remote {remote}"), command("job.start", json!({ "thread": worker, "command": "make", "sandbox": { "upload": false } })));
            }
        }
    }
}

/// Nor does a worker's turn still running in the closed machine's VM, the
/// worker set to run on no target since, make a job for it touch no machine:
/// one that does is refused outright until that turn is over, and past it,
/// for what may be left of it there, until its next is placed on the machine.
#[test]
fn a_cloud_sandboxs_hive_gets_past_no_closed_machine_by_a_helpers_turn_in_its_vm() {
    for remote in [false, true] {
        let mut r = rig(On::Cloud, Machine::Open, remote, false);
        heavy_jobs(&mut r);
        let web = r.web.clone();
        remote_commands(&mut r, true);
        let worker = r.w.thread(Some(&web), "Print quotes");
        remote_commands(&mut r, remote);
        r.w.ok(r.w.member(), set_target(&worker, ExecTarget::Vm { node: r.mac.clone() }));
        let runs = |r: &mut Rig, in_vm: bool| {
            turn_wanted(r, &worker);
            let turn = row(r, &worker).turn.expect("a turn");
            r.w.hub(Command::HubTurnStarted(TurnStart { thread: worker.clone(), turn, node: Some(r.mac.clone()), harness: None, model: None, after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm, node_begun: false })).unwrap();
        };
        runs(&mut r, true);
        r.w.ok(r.w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: worker.clone(), target: None, continue_with: None }));
        let now = row(&r, &worker);
        assert!(now.turn_in_vm && now.target.is_none() && now.node.as_ref() == Some(&r.mac), "the premise: {now:?}");
        // None that touches the machine is even asked about: the turn in its VM
        // has nothing done on it, closed or open.
        let none_touches_it = |r: &mut Rig, why: &str| {
            for (kind, job) in jobs_on_its_machine(&worker) {
                let jobs = r.w.store.all::<Job>().unwrap().len();
                for by in [World::agent(&r.talk), r.w.member()] {
                    let refused = r.w.refused(by, job.clone());
                    assert!(matches!(&refused, Rejected::NotAllowed { reason } if reason.contains(why)), "{kind}, open {remote}: {refused:?}");
                }
                assert_eq!(r.w.store.all::<Job>().unwrap().len(), jobs, "{kind}, open {remote}: none was started");
            }
            r.applies(&format!("neither, open {remote}"), command("job.start", json!({ "thread": worker, "command": "make", "sandbox": { "upload": false } })));
        };
        none_touches_it(&mut r, "run only in its Isolated VM");
        // Its turn over, what is left of it there holds it still.
        turn_ends(&mut r, &worker);
        none_touches_it(&mut r, "ran in its Isolated VM: until");
        // Its next run on the machine, it is the machine's own thread: held to
        // it as any is.
        runs(&mut r, false);
        turn_ends(&mut r, &worker);
        held_to_the_machine(&mut r, "out of its VM", &worker, remote);
    }
}

/// Once a turn of it ran in the sandbox it was set to, a helper is on no
/// machine: the one it left holds none of its jobs, closed or not.
#[test]
fn a_helper_that_ran_in_its_sandbox_is_held_to_no_machine_it_left() {
    let mut r = rig(On::Cloud, Machine::Open, false, false);
    heavy_jobs(&mut r);
    let worker = worker_on_the_machine(&mut r, false);
    // Off its pin, which would hold it to the machine's place.
    r.w.ok(r.w.member(), Command::ThreadPinPlace(ThreadPinPlace { thread: worker.clone(), place: None }));
    r.w.ok(World::agent(&r.talk), set_target(&worker, ExecTarget::SandboxAuto));
    turn_ends(&mut r, &worker);
    let upload = || command("job.start", json!({ "thread": worker, "command": "make", "sandbox": {} }));
    r.asks("before it ran there", upload());
    ran_in_its_sandbox(&mut r, &worker);
    let now = row(&r, &worker);
    assert_eq!((now.node.as_ref(), now.place.as_ref()), (None, None), "the premise: it left the machine");
    r.applies("after it ran there", upload());
}

/// Nor is a job a helper asks for itself put to a Hive in a cloud sandbox
/// whose yes could not start it, its target moved to a sandbox or not: it
/// is the member's until the helper runs there.
#[test]
fn a_cloud_sandboxs_hive_approves_no_job_of_a_helper_only_set_to_a_sandbox() {
    for remote in [false, true] {
        let mut r = rig(On::Cloud, Machine::Open, true, false);
        heavy_jobs(&mut r);
        let web = r.web.clone();
        let hives = r.w.project_role(&web, ProjectRole::Hive);
        r.w.ok(r.w.member(), command("role.update", json!({ "role": hives, "target": "sandbox:auto" })));
        let worker = worker_on_the_machine(&mut r, remote);
        r.w.ok(r.w.member(), command("workspace.set_asks_first", json!({ "asks_first": "commands" })));
        r.w.ok(r.w.member(), command("role.update", json!({ "role": hives, "asks_first": "nothing" })));
        r.w.ok(World::agent(&r.talk), set_target(&worker, ExecTarget::SandboxAuto));
        let ask = match r.w.ok(World::agent(&worker), command("job.start", json!({ "thread": worker, "command": "make", "sandbox": {} }))).output {
            Output::Raised { ask } => *ask,
            other => panic!("remote {remote}: not asked: {other:?}"),
        };
        assert_eq!(ask.for_hive.is_some(), remote, "an open machine's is Hive's, a closed one's the member's");
    }
}

/// A routine that turns in a thread on a closed machine is weighed by that
/// machine until the thread runs in the sandbox it was set to.
#[test]
fn a_routine_into_a_thread_only_set_to_a_sandbox_is_weighed_by_its_machine() {
    for remote in [false, true] {
        let mut r = rig(On::Cloud, Machine::Open, remote, false);
        let web = r.web.clone();
        let there = r.w.discussion(&web, "Morning notes");
        runs_on_the_machine(&mut r, &there);
        r.w.ok(r.w.member(), set_target(&there, ExecTarget::SandboxAuto));
        let into = command("routine.create", json!({ "scope": in_project(&web), "name": "Morning", "when": { "kind": "manual" }, "does": { "kind": "turn", "text": "Look at what changed", "to": { "kind": "thread", "thread": there } } }));
        if remote {
            r.applies("on an open machine", into);
        } else {
            r.asks("on a closed machine", into);
        }
    }
}

/// The machine is the hub's own and the only one: no place names it, and
/// threads run on it at none.
fn at_no_place(r: &mut Rig) {
    r.w.hub(Command::HubLocalNode(HubLocalNode { node: r.mac.clone() })).unwrap();
    assert!(r.w.store.all::<Place>().unwrap().iter().all(|p| p.node.as_ref() != Some(&r.mac)), "the premise: no place names it");
}

/// A turn of `thread` starts where the hub says: on `node`, or, on none, in
/// the lab's cloud sandbox.
fn starts_on(r: &mut Rig, thread: &ThreadId, node: Option<&NodeId>) {
    let lab = r.w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers[0].id.clone();
    let turn = row(r, thread).turn.expect("a turn");
    let (sandbox_provider, sandbox_workspace) = if node.is_some() { (None, None) } else { (Some(lab), Some("/workspace".into())) };
    r.w.hub(Command::HubTurnStarted(TurnStart { thread: thread.clone(), turn, node: node.cloned(), harness: None, model: None, after: None, place: None, message: None, sandbox_provider, sandbox_workspace, in_vm: false, node_begun: false })).unwrap();
}

/// A worker of `web`'s running on the machine at no place.
fn worker_at_no_place(r: &mut Rig, remote: bool) -> ThreadId {
    let web = r.web.clone();
    remote_commands(r, true);
    let worker = r.w.thread(Some(&web), "Print quotes");
    remote_commands(r, remote);
    turn_wanted(r, &worker);
    let mac = r.mac.clone();
    starts_on(r, &worker, Some(&mac));
    let now = row(r, &worker);
    assert_eq!((now.node.as_ref(), now.place.as_ref()), (Some(&mac), None), "the premise: on the machine, at no place");
    worker
}

/// `thread`'s jobs that touch a machine, each asked where it is closed and
/// applied where it is open; one that touches none is applied.
fn held_to_the_machine(r: &mut Rig, what: &str, thread: &ThreadId, open: bool) {
    for (kind, job) in jobs_on_its_machine(thread) {
        let what = format!("{kind}, {what}, open {open}");
        let jobs = r.w.store.all::<Job>().unwrap().len();
        if open {
            r.applies(&what, job);
        } else {
            r.asks(&what, job);
            assert_eq!(r.w.store.all::<Job>().unwrap().len(), jobs, "{what}: none was started");
        }
    }
    r.applies(&format!("neither, {what}"), command("job.start", json!({ "thread": thread, "command": "make", "sandbox": { "upload": false } })));
}

/// The row of a helper its harness started on a machine at no place names no
/// machine, though it runs beside its parent there: a sandbox it is only set
/// to, by the Hive or as its parent's was, takes it off none, its turn
/// running or over, nor does one further down.
#[test]
fn a_helper_beside_a_worker_at_no_place_is_held_to_its_machine() {
    for remote in [false, true] {
        for case in ["not moved", "moved", "its parent moved first", "moved, both turns over", "its own helper, moved"] {
            let mut r = rig(On::Cloud, Machine::Open, remote, false);
            heavy_jobs(&mut r);
            at_no_place(&mut r);
            let worker = worker_at_no_place(&mut r, remote);
            let auto = |thread: &ThreadId| set_target(thread, ExecTarget::SandboxAuto);
            if case == "its parent moved first" {
                r.w.ok(World::agent(&r.talk), auto(&worker));
            }
            let mut helps = helper_of(&mut r, &worker, None);
            if case == "its own helper, moved" {
                helps = helper_of(&mut r, &helps, None);
            }
            if case.contains("moved") && case != "not moved" && case != "its parent moved first" {
                r.w.ok(World::agent(&r.talk), auto(&helps));
            }
            if case == "moved, both turns over" {
                turn_ends(&mut r, &helps);
                turn_ends(&mut r, &worker);
            }
            let now = row(&r, &helps);
            assert_eq!((now.node.as_ref(), now.place.as_ref(), now.sandbox_provider.as_ref()), (None, None, None), "{case}: the premise: its row says nowhere");
            assert_eq!(now.target.is_some(), case != "not moved", "{case}: the premise: its target");
            held_to_the_machine(&mut r, case, &helps, remote);
        }
    }
}

/// Nor does another machine it is set to run on next, open or not, take
/// the one it is on out of the question.
#[test]
fn a_helper_set_to_an_open_machine_is_held_to_the_closed_one_it_is_on() {
    for remote in [false, true] {
        let mut r = rig(On::Cloud, Machine::Open, remote, false);
        heavy_jobs(&mut r);
        at_no_place(&mut r);
        let worker = worker_at_no_place(&mut r, remote);
        let helps = helper_of(&mut r, &worker, None);
        let studio: NodeId = made(&r.w.ok(r.w.member(), Command::NodePair(NodePair { id: None, name: "Studio".into(), public_key: format!("sha256:{}", "02".repeat(32)) })));
        r.w.ok(r.w.member(), Command::NodeRemoteCommandsConfigure(NodeRemoteCommandsConfigure { node: studio.clone(), enabled: true }));
        r.w.ok(r.w.member(), set_target(&helps, ExecTarget::Node { node: studio }));
        assert_eq!(row(&r, &helps).node, None, "the premise: its row says nowhere");
        held_to_the_machine(&mut r, "set to the open one", &helps, remote);
    }
}

/// Nor does its parent's own turn, held and placed again in a sandbox while
/// the helper works on: the parent left the machine, the helper did not.
#[test]
fn a_helper_is_held_to_the_machine_its_parents_same_turn_left() {
    for remote in [false, true] {
        for moved in [false, true] {
            let mut r = rig(On::Cloud, Machine::Open, remote, false);
            heavy_jobs(&mut r);
            at_no_place(&mut r);
            let worker = worker_at_no_place(&mut r, remote);
            let helps = helper_of(&mut r, &worker, None);
            let turn = row(&r, &worker).turn;
            r.w.ok(World::agent(&r.talk), set_target(&worker, ExecTarget::SandboxAuto));
            if moved {
                r.w.ok(World::agent(&r.talk), set_target(&helps, ExecTarget::SandboxAuto));
            }
            starts_on(&mut r, &worker, None);
            let (up, now) = (row(&r, &worker), row(&r, &helps));
            assert!(up.turn_in_sandbox && up.node.is_none() && up.turn == turn, "the premise: the same turn runs in the sandbox: {up:?}");
            assert_eq!((&now.helper_of_turn, now.sandbox_provider.as_ref(), now.turn_in_sandbox), (&turn, None, false), "the premise: it helps that turn, and nothing was said of it");
            held_to_the_machine(&mut r, &format!("its parent's same turn in a sandbox, moved {moved}"), &helps, remote);
        }
    }
}

/// Nor is a closed machine kept to another project's work since: the helper
/// that started there is there still, whatever its parent has moved to.
#[test]
fn a_helper_is_held_to_a_closed_machine_kept_from_its_work_since() {
    let mut r = rig(On::Cloud, Machine::Open, false, false);
    heavy_jobs(&mut r);
    at_no_place(&mut r);
    let worker = worker_at_no_place(&mut r, false);
    let helps = helper_of(&mut r, &worker, None);
    r.w.ok(World::agent(&r.talk), set_target(&worker, ExecTarget::SandboxAuto));
    turn_ends(&mut r, &worker);
    turn_wanted(&mut r, &worker);
    starts_on(&mut r, &worker, None);
    // Another machine, open to all, makes the hub's own a place too.
    let studio: NodeId = made(&r.w.ok(r.w.member(), Command::NodePair(NodePair { id: None, name: "Studio".into(), public_key: format!("sha256:{}", "02".repeat(32)) })));
    r.w.ok(r.w.member(), Command::NodeRemoteCommandsConfigure(NodeRemoteCommandsConfigure { node: studio, enabled: true }));
    let here = r.w.store.all::<Place>().unwrap().into_iter().find(|p| p.node.as_ref() == Some(&r.mac)).expect("the hub's own place").id;
    let theirs = only(&r.other);
    r.w.ok(r.w.member(), Command::ReachSet(ReachSet { target: ReachTarget::Place { place: here }, reach: Some(theirs), force: true, inherit: false }));
    let (up, now) = (row(&r, &worker), row(&r, &helps));
    assert!(up.turn_in_sandbox && up.node.is_none(), "the premise: its parent is in a sandbox: {up:?}");
    assert_eq!((now.node.as_ref(), now.place.as_ref(), now.sandbox_provider.as_ref(), now.state), (None, None, None, ThreadState::Running), "the premise: its row says nowhere, and it works on");
    held_to_the_machine(&mut r, "the closed machine kept to another project", &helps, false);
}

/// Nor does the open machine a helper ran on before, its row naming it still,
/// stand for the closed one its parent's harness runs its next task on,
/// waited on by name or not. One the hub placed there itself is there alone.
#[test]
fn a_helper_is_held_to_its_parents_machine_whatever_its_row_names_from_before() {
    for placed in [false, true] {
        let mut r = rig(On::Cloud, Machine::Open, false, false);
        heavy_jobs(&mut r);
        at_no_place(&mut r);
        let worker = worker_at_no_place(&mut r, false);
        let helps = helper_of(&mut r, &worker, None);
        let studio: NodeId = made(&r.w.ok(r.w.member(), Command::NodePair(NodePair { id: None, name: "Studio".into(), public_key: format!("sha256:{}", "02".repeat(32)) })));
        r.w.ok(r.w.member(), Command::NodeRemoteCommandsConfigure(NodeRemoteCommandsConfigure { node: studio.clone(), enabled: true }));
        turn_ends(&mut r, &helps);
        turn_wanted(&mut r, &helps);
        starts_on(&mut r, &helps, Some(&studio));
        if !placed {
            turn_ends(&mut r, &helps);
            r.w.hub(Command::HubHelperWanted(HelperWanted { id: Some(helps.clone()), parent: worker.clone(), title: "Helps".into(), role: None, role_name: None, harness: None, model: None, item: None, no_queue: false, wait_mode: None, caller_in_vm: None, caller_node: None })).unwrap();
            r.w.ok(World::agent(&worker), Command::ThreadWaitHelpers(ThreadWaitHelpers { thread: None, mode: None, indefinite: None, helpers: vec![helps.clone()], clear: false, wake_on_blocked: false, timeout_ms: None }));
        }
        let now = row(&r, &helps);
        assert_eq!((now.state, now.node.as_ref(), now.turn_node.is_some(), now.helper_of_turn), (ThreadState::Running, Some(&studio), placed, None), "the premise: its row names the open one");
        assert_eq!(row(&r, &worker).node.as_ref(), Some(&r.mac), "the premise: its parent is on the closed one");
        held_to_the_machine(&mut r, &format!("placed on the open one: {placed}"), &helps, placed);
    }
}

/// Nor is such a helper's own job put to a Hive whose yes could not start it.
#[test]
fn a_cloud_sandboxs_hive_approves_no_job_of_a_helper_beside_a_worker_at_no_place() {
    for remote in [false, true] {
        let mut r = rig(On::Cloud, Machine::Open, true, false);
        heavy_jobs(&mut r);
        at_no_place(&mut r);
        let hives = r.w.project_role(&r.web, ProjectRole::Hive);
        r.w.ok(r.w.member(), command("role.update", json!({ "role": hives, "target": "sandbox:auto" })));
        let worker = worker_at_no_place(&mut r, remote);
        let helps = helper_of(&mut r, &worker, None);
        r.w.ok(r.w.member(), command("workspace.set_asks_first", json!({ "asks_first": "commands" })));
        r.w.ok(r.w.member(), command("role.update", json!({ "role": hives, "asks_first": "nothing" })));
        r.w.ok(World::agent(&r.talk), set_target(&helps, ExecTarget::SandboxAuto));
        let ask = match r.w.ok(World::agent(&helps), command("job.start", json!({ "thread": helps, "command": "make", "sandbox": {} }))).output {
            Output::Raised { ask } => *ask,
            other => panic!("remote {remote}: not asked: {other:?}"),
        };
        assert_eq!(ask.for_hive.is_some(), remote, "an open machine's is Hive's, a closed one's the member's");
    }
}

/// A helper that runs in its parent's cloud sandbox is on no machine, from
/// when the hub said so until after both turns. Before that it may be on one.
#[test]
fn a_helper_in_its_parents_sandbox_is_held_to_no_machine() {
    for stage in ["not said yet", "said", "both turns over"] {
        let mut r = rig(On::Cloud, Machine::Open, false, false);
        heavy_jobs(&mut r);
        at_no_place(&mut r);
        let web = r.web.clone();
        remote_commands(&mut r, true);
        let worker = r.w.thread(Some(&web), "Print quotes");
        remote_commands(&mut r, false);
        r.w.ok(World::agent(&r.talk), set_target(&worker, ExecTarget::SandboxAuto));
        turn_wanted(&mut r, &worker);
        starts_on(&mut r, &worker, None);
        let helps = helper_of(&mut r, &worker, None);
        if stage != "not said yet" {
            starts_on(&mut r, &helps, None);
        }
        if stage == "both turns over" {
            turn_ends(&mut r, &helps);
            turn_ends(&mut r, &worker);
        }
        assert_eq!(row(&r, &helps).sandbox_provider.is_some(), stage != "not said yet", "{stage}: the premise");
        for (kind, job) in jobs_on_its_machine(&helps) {
            let what = format!("{kind}, {stage}");
            if stage == "not said yet" {
                r.asks(&what, job);
            } else {
                r.applies(&what, job);
            }
        }
    }
}

/// A thread that never ran, set to run in a sandbox, is on no machine: the
/// Hive's own new worker, whether it helps the Hive or not.
#[test]
fn a_new_worker_set_to_a_sandbox_is_held_to_no_machine() {
    for helps in [false, true] {
        let mut r = rig(On::Cloud, Machine::Open, false, false);
        heavy_jobs(&mut r);
        let talk = r.talk.clone();
        starts_on(&mut r, &talk, None);
        let workhorse = r.w.project_role(&r.web, ProjectRole::Workhorse);
        let parent = helps.then(|| ThreadParent { thread: talk.clone(), parent_as: ParentAs::Helper });
        let new = ThreadCreate { role: Some(workhorse), parent, target: Some(ExecTarget::SandboxAuto), ..new_thread(Some(&r.web), "Print quotes") };
        let worker: ThreadId = made(&r.w.ok(World::agent(&talk), Command::ThreadCreate(new)));
        let now = row(&r, &worker);
        assert!(now.node.is_none() && now.last_turn.is_none() && now.state != ThreadState::Running, "the premise: it never ran");
        r.applies(&format!("helps {helps}"), command("job.start", json!({ "thread": worker, "command": "make", "sandbox": {} })));
    }
}

/// A helper's own job is not asked of a Hive in a cloud sandbox closed out
/// of the helper's machine, whose yes could not start it, but of the
/// member. One asked of Hive while the machine was open is started on no
/// yes of its once it is closed.
#[test]
fn a_cloud_sandboxs_hive_approves_no_job_on_a_closed_machine() {
    let mut r = rig(On::Cloud, Machine::Open, true, false);
    let (web, mac) = (r.web.clone(), r.mac.clone());
    r.w.ok(
        r.w.member(),
        Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true }),
    );
    let hives = r.w.project_role(&web, ProjectRole::Hive);
    r.w.ok(r.w.member(), command("role.update", json!({ "role": hives, "target": "sandbox:auto" })));
    let asking = r.w.role("Asking", |role| {
        role.scope = Scope::Project { project: web.clone() };
        role.asks_first = Some(AsksFirst::Commands);
    });
    let worker = r.w.thread_in(&web, &asking, "Print quotes");
    r.w.ok(r.w.member(), Command::ThreadPinPlace(ThreadPinPlace { thread: worker.clone(), place: Some(r.mac_place.clone()) }));
    r.w.hub(Command::HubTurnWanted(TurnWanted { thread: worker.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    let turn = r.w.store.find::<Thread>(worker.as_str()).unwrap().unwrap().turn.expect("a turn");
    r.w.hub(Command::HubTurnStarted(TurnStart { thread: worker.clone(), turn, node: Some(mac.clone()), harness: None, model: None, after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false, node_begun: false })).unwrap();
    let job = command("job.start", json!({ "thread": worker, "command": "make", "sandbox": {} }));
    let ask_of = |r: &mut Rig| match r.w.ok(World::agent(&worker), job.clone()).output {
        Output::Raised { ask } => *ask,
        other => panic!("not asked: {other:?}"),
    };
    let open = ask_of(&mut r);
    assert!(open.for_hive.is_some(), "the premise: an open machine's is Hive's");
    r.w.ok(r.w.member(), Command::NodeRemoteCommandsConfigure(NodeRemoteCommandsConfigure { node: mac, enabled: false }));
    assert!(ask_of(&mut r).for_hive.is_none(), "a closed one's is the member's");
    let yes = Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: open.id.clone(), part: open.parts[0].id.clone(), value: AnswerValue::Yes, through: String::new(), note: String::new(), expect_rev: None });
    let refused = r.w.refused(World::agent(&r.talk), yes);
    assert!(matches!(refused, Rejected::NotAllowed { .. }), "{refused:?}");
    assert!(r.w.store.all::<Job>().unwrap().is_empty(), "nothing was started");
}

/// Pinned pages are agreed decisions: from an Isolated VM each change is
/// asked, its own project's and the rules page's too, his word or not; from
/// a cloud sandbox, his word changes its own project's and asks for
/// another's; on a bare machine, any.
#[test]
fn a_kept_threads_change_of_a_pinned_page_is_asked_past_its_own() {
    for (on, home, applies) in [(On::Vm, false, false), (On::Vm, true, false), (On::Cloud, false, true), (On::Cloud, true, false), (On::Bare, false, true), (On::Bare, true, true)] {
        let what = format!("{on:?}, home {home}");
        let mut r = rig(on, Machine::Open, false, home);
        let web = r.web.clone();
        let write = |slug: &str, body: &str, version: Option<u32>| command("wiki.write", json!({ "project": web, "slug": slug, "title": "Decisions", "summary": "What was agreed", "body": body, "change_summary": "as he said", "expected_version": version }));
        r.w.ok(r.w.member(), write("decisions", "We ship on Monday.", None));
        r.w.ok(r.w.member(), command("wiki.pin", json!({ "project": web, "slug": "decisions", "pinned": true })));
        let mut changes = vec![command("wiki.pin", json!({ "project": web, "slug": "decisions", "pinned": false }))];
        // A thread outside projects writes no project's page, asked or not.
        if !home {
            changes.insert(0, write("decisions", "We ship on Tuesday.", Some(1)));
        }
        for change in changes {
            if applies {
                r.applies(&what, change);
            } else {
                r.asks(&what, change);
            }
        }
    }
    // The rules page, which a project's own threads otherwise keep unasked.
    for (on, his, asked) in [(On::Vm, true, true), (On::Vm, false, true), (On::Cloud, false, false), (On::Bare, false, false)] {
        let what = format!("rules, {on:?}, his turn {his}");
        let mut r = rig(on, Machine::Open, false, false);
        if !his {
            r.w.hub(Command::HubTurnEnded(OnThread { thread: r.talk.clone() })).unwrap();
        }
        let web = r.web.clone();
        let rules = r.w.store.all::<WikiPage>().unwrap().into_iter().find(|p| p.project.as_ref() == Some(&web) && p.slug == "rules").expect("the project's rules page");
        let change = command("wiki.write", json!({ "project": web, "slug": "rules", "body": "Ask before nothing.", "change_summary": "as learned", "expected_version": rules.version }));
        if asked {
            r.asks(&what, change);
        } else {
            r.applies(&what, change);
        }
    }
}

/// A routine is weighed by where it says its threads run, not only by where
/// new ones go: with every default a sandbox, one that names a machine
/// closed to the thread is asked, made, changed or turned back on.
#[test]
fn a_routine_that_names_its_own_machine_is_weighed_by_it() {
    for remote in [false, true] {
        let mut r = rig(On::Cloud, Machine::Open, remote, false);
        r.w.ok(r.w.member(), command("workspace.set_target", json!({ "target": "sandbox:auto" })));
        let web = r.web.clone();
        let made = |name: &str, settings: Value| command("routine.create", json!({ "scope": in_project(&web), "name": name, "when": { "kind": "manual" }, "does": turn(), "settings": settings }));
        let settings = |at: Value| {
            let mut settings = serde_json::to_value(RoutineSettings::default()).unwrap();
            settings.as_object_mut().unwrap().extend(at.as_object().unwrap().clone());
            settings
        };
        let node = settings(json!({ "target": format!("node:{}", r.mac) }));
        let place = settings(json!({ "place": r.mac_place }));
        // Each made by the member and turned off, for the thread to change.
        let plain: RoutineId = common::made(&r.w.ok(r.w.member(), made("Plain", settings(json!({})))));
        let pinned: RoutineId = common::made(&r.w.ok(r.w.member(), made("Pinned", node.clone())));
        r.w.ok(r.w.member(), command("routine.turn_off", json!({ "routine": pinned })));
        r.applies(&format!("where new threads go, remote {remote}"), made("Morning", settings(json!({}))));
        for (what, change) in [
            ("a target", made("At a target", node.clone())),
            ("a place", made("At a place", place)),
            ("settings alone", command("routine.update", json!({ "routine": plain, "settings": node }))),
            ("turned on", command("routine.turn_on", json!({ "routine": pinned }))),
        ] {
            let what = format!("{what}, remote {remote}");
            if remote {
                r.applies(&what, change);
            } else {
                r.asks(&what, change);
            }
        }
    }
}

/// Running or testing what is there already, or adding a connection that
/// runs no code of its own, is held to the machine it would run on too: from
/// a VM, or a cloud sandbox closed out of it, asked, on his turn or not
/// (from a VM, a connection's refused).
#[test]
fn a_kept_thread_runs_and_tests_nothing_on_a_machine_closed_to_it() {
    for (on, remote, open) in [(On::Bare, false, true), (On::Cloud, true, true), (On::Cloud, false, false), (On::Vm, true, false)] {
        for his in [true, false] {
            let what = format!("{on:?}, remote {remote}, his turn {his}");
            let build = || {
                let mut r = rig(on, Machine::Open, remote, false);
                let member = r.w.member();
                let ready: RoutineId = made(&r.w.ok(member.clone(), command("routine.create", json!({ "scope": in_project(&r.web), "name": "Ready", "when": { "kind": "manual" }, "does": { "kind": "script", "script": { "kind": "argv", "program": "true" } } }))));
                let tool: ConnectionId = made(&r.w.ok(member.clone(), command("connection.make", json!({ "name": "Tool", "runs_on": { "on": "node", "node": r.mac }, "backend": { "type": "cli", "program": "tool" } }))));
                // Its project's alone: one wider is the member's to change anywhere.
                let kept: ConnectionId = made(&r.w.ok(member, command("connection.make", json!({ "name": "Kept notes", "runs_on": { "on": "node", "node": r.mac }, "backend": { "type": "mcp", "server": "kept-notes" }, "reach": only(&r.web) }))));
                if !his {
                    r.w.hub(Command::HubTurnEnded(OnThread { thread: r.talk.clone() })).unwrap();
                }
                let commands = vec![
                    command("routine.run_now", json!({ "routine": ready })),
                    command("routine.test", json!({ "routine": ready })),
                    command("connection.test", json!({ "connection": tool })),
                    command("connection.make", json!({ "name": "Notes", "runs_on": { "on": "node", "node": r.mac }, "backend": { "type": "mcp", "server": "notes" } })),
                    command("connection.update", json!({ "connection": kept, "summary": "What was said" })),
                ];
                (r, commands)
            };
            for at in 0..build().1.len() {
                let (mut r, mut commands) = build();
                let command = commands.swap_remove(at);
                if open {
                    r.applies(&what, command);
                } else {
                    let runs = r.w.store.all::<Run>().unwrap().len();
                    if on == On::Vm {
                        r.asks_from_a_vm(&what, command);
                    } else {
                        r.asks(&what, command);
                    }
                    assert_eq!(r.w.store.all::<Run>().unwrap().len(), runs, "{what}: nothing ran");
                }
            }
        }
    }
}

/// A new role that names no target sends its threads where the project's
/// new ones go: asked where that is a machine closed to the thread.
#[test]
fn a_new_role_is_weighed_by_where_its_threads_would_run() {
    let new = |r: &Rig| command("role.create", json!({ "scope": in_project(&r.web), "name": "Another" }));
    let mut r = rig(On::Cloud, Machine::Open, false, false);
    let role = new(&r);
    r.asks("a closed machine", role.clone());
    r.w.ok(r.w.member(), command("workspace.set_target", json!({ "target": "sandbox:auto" })));
    r.applies("sandboxes alone", role);
    let mut r = rig(On::Cloud, Machine::Open, true, false);
    let role = new(&r);
    r.applies("an open machine", role);
}

/// A thread that still lives in a cloud sandbox, though its target was moved
/// to a machine since, is held as one kept there: it moves no target.
#[test]
fn a_thread_still_in_its_sandbox_moves_no_target() {
    let mut r = rig(On::Cloud, Machine::Open, true, false);
    let lab = r.w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers[0].id.clone();
    let turn = r.w.store.find::<Thread>(r.talk.as_str()).unwrap().unwrap().turn.expect("a turn");
    r.w.hub(Command::HubTurnStarted(TurnStart { thread: r.talk.clone(), turn, node: None, harness: None, model: None, after: None, place: None, message: None, sandbox_provider: Some(lab), sandbox_workspace: Some("/workspace".into()), in_vm: false, node_begun: false })).unwrap();
    r.w.ok(r.w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: r.talk.clone(), target: Some(format!("node:{}", r.mac).parse().unwrap()), continue_with: None }));
    let row = r.w.store.find::<Thread>(r.talk.as_str()).unwrap().unwrap();
    assert!(row.sandbox_provider.is_some() && row.node.is_none() && row.state == ThreadState::Running, "the premise: it lives there still: {row:?}");
    let node = format!("node:{}", r.mac);
    let web = r.web.clone();
    r.asks("the project's", command("project.set_target", json!({ "project": web, "target": node })));
    r.asks("the workspace's", command("workspace.set_target", json!({ "target": node })));
}

/// Who may use a git account signed in by a machine's own CLI is weighed by
/// that machine, as adding the account is.
#[test]
fn a_git_accounts_reach_is_weighed_by_the_machine_its_cli_signs_in_on() {
    for remote in [false, true] {
        let mut r = rig(On::Cloud, Machine::Open, remote, false);
        let add = |login: &str, sign_in: Value| command("git_account.add", json!({ "forge": "github", "login": login, "sign_in": sign_in }));
        let cli = add("ada", json!({ "kind": "cli", "node": r.mac }));
        let on_mac: GitAccountId = made(&r.w.ok(r.w.member(), cli));
        let kept: GitAccountId = made(&r.w.ok(r.w.member(), add("grace", json!({ "kind": "app", "secret_ref": "git:grace" }))));
        let opens = |account: &GitAccountId, project: &ProjectId| Command::ReachSet(ReachSet { target: ReachTarget::GitAccount { git_account: account.clone() }, reach: Some(only(project)), force: true, inherit: false });
        let web = r.web.clone();
        let what = format!("remote {remote}");
        let change = opens(&on_mac, &web);
        if remote {
            r.applies(&what, change);
        } else {
            r.asks(&what, change);
        }
        r.applies(&format!("{what}, no machine's"), opens(&kept, &web));
    }
}

fn row(r: &Rig, thread: &ThreadId) -> Thread {
    r.w.store.find::<Thread>(thread.as_str()).unwrap().unwrap()
}

/// A helper of the calling thread, in `role`.
fn helper(r: &mut Rig, role: Option<&RoleId>) -> ThreadId {
    let talk = r.talk.clone();
    helper_of(r, &talk, role)
}

/// A helper `parent`'s harness starts in its turn, in `role`.
fn helper_of(r: &mut Rig, parent: &ThreadId, role: Option<&RoleId>) -> ThreadId {
    let wanted = HelperWanted { id: None, parent: parent.clone(), title: "Helps".into(), role: role.cloned(), role_name: None, harness: None, model: None, item: None, no_queue: false, wait_mode: None, caller_in_vm: None, caller_node: None };
    let before: Vec<ThreadId> = r.w.store.all::<Thread>().unwrap().into_iter().map(|t| t.id).collect();
    // Said as made, or as started where it first waited for room.
    r.w.ok(Actor::Hub, Command::HubHelperWanted(wanted));
    r.w.store.all::<Thread>().unwrap().into_iter().find(|t| !before.contains(&t.id)).expect("a helper").id
}

/// From a cloud sandbox his word goes down to no thread on a machine, not
/// one open to the sandbox: from there it would do on another machine what
/// the sandbox's own thread is asked for. To one kept as strictly it does.
#[test]
fn a_kept_threads_word_goes_down_to_none_less_kept() {
    for on in [On::Cloud, On::Bare] {
        let what = format!("{on:?}");
        let mut r = rig(on, Machine::Open, true, false);
        let closed: NodeId = made(&r.w.ok(r.w.member(), Command::NodePair(NodePair { id: None, name: "Studio".into(), public_key: format!("sha256:{}", "02".repeat(32)) })));
        r.w.ok(r.w.member(), Command::NodeRemoteCommandsConfigure(NodeRemoteCommandsConfigure { node: closed.clone(), enabled: false }));
        // Room there for each of them.
        r.w.ok(r.w.member(), command("place.update", json!({ "place": r.mac_place, "at_once": 8 })));
        let node: ExecTarget = format!("node:{}", r.mac).parse().unwrap();
        let web = r.web.clone();
        let on_mac = r.w.role("On the Mac", |role| {
            role.scope = Scope::Project { project: web.clone() };
            role.target = Some(node.clone());
        });
        // A new helper: beside its parent, or on the machine its role names.
        let beside = helper(&mut r, None);
        assert_eq!(row(&r, &beside).directed_by.map(|auth| auth.depth), Some(1), "{what}: beside its parent");
        let there = helper(&mut r, Some(&on_mac));
        for helper in [&beside, &there] {
            assert_eq!(row(&r, helper).state, ThreadState::Running, "{what}: the premise: it runs");
        }
        assert_eq!(row(&r, &there).directed_by.is_some(), on == On::Bare, "{what}: a helper on the machine");
        // One steered by its parent.
        r.w.ok(World::agent(&r.talk), Command::ThreadSteer(ThreadText { thread: there.clone(), text: "Set it up".into(), mentions: Vec::new(), execution_target: None, draft: None }));
        assert_eq!(row(&r, &there).directed_by.is_some(), on == On::Bare, "{what}: steered");
        // A thread it hands work to, by its first message.
        let parent = ThreadParent { thread: r.talk.clone(), parent_as: ParentAs::Handoff };
        let handed = ThreadCreate { role: Some(on_mac.clone()), parent: Some(parent), first_message: Some("Set it up".into()), ..new_thread(Some(&web), "Handed on") };
        let handed: ThreadId = made(&r.w.ok(World::agent(&r.talk), Command::ThreadCreate(handed)));
        let first = row(&r, &handed).queued.first().cloned().expect("its first message waits");
        assert_eq!(first.directed_by.is_some(), on == On::Bare, "{what}: handed on");
        if on == On::Cloud {
            r.asks(&what, command("node.set_mcp_servers", json!({ "node": closed, "servers": [{ "name": "notes", "target": "npx notes-mcp", "on": true }] })));
            r.talk = there;
            r.asks("a helper on the machine", command("node.set_mcp_servers", json!({ "node": closed, "servers": [{ "name": "notes", "target": "npx notes-mcp", "on": true }] })));
            // Nor does it run a command there: refused, never even asked,
            // where remote commands are off.
            let job = JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: r.talk.clone(), command: "make".into(), place: None, sandbox: None, notify_on_end: None, node: Some(closed), folder: None, if_allowed: false };
            let refused = r.w.refused(World::agent(&r.talk), Command::JobStart(job));
            assert!(matches!(&refused, Rejected::NotAllowed { reason } if reason.contains("Remote commands are off")), "{refused:?}");
            assert!(r.w.store.all::<Job>().unwrap().is_empty(), "nothing ran");
        }
    }
    // In an Isolated VM a helper runs in one too, and still carries it.
    let mut r = rig(On::Vm, Machine::Open, true, false);
    r.w.ok(r.w.member(), command("place.update", json!({ "place": r.mac_place, "at_once": 8 })));
    let beside = helper(&mut r, None);
    assert!(row(&r, &beside).directed_by.is_some());
}

/// Another machine, that takes no remote commands.
fn closed_machine(r: &mut Rig) -> NodeId {
    let studio: NodeId = made(&r.w.ok(r.w.member(), Command::NodePair(NodePair { id: None, name: "Studio".into(), public_key: format!("sha256:{}", "02".repeat(32)) })));
    r.w.ok(r.w.member(), Command::NodeRemoteCommandsConfigure(NodeRemoteCommandsConfigure { node: studio.clone(), enabled: false }));
    studio
}

fn tool_on(node: &NodeId) -> Command {
    command("node.set_mcp_servers", json!({ "node": node, "servers": [{ "name": "notes", "target": "npx notes-mcp", "on": true }] }))
}

/// Where heavy jobs run, touching no machine.
fn heavy_jobs(r: &mut Rig) {
    r.w.ok(
        r.w.member(),
        Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true }),
    );
}

/// A job of the calling thread's in a sandbox, for `thread`, that sends and
/// brings back nothing: it carries his word.
fn sandbox_job(r: &mut Rig, thread: &ThreadId) -> JobId {
    let id: JobId = made(&r.w.ok(World::agent(&r.talk), command("job.start", json!({ "thread": thread, "command": "make", "sandbox": { "upload": false } }))));
    let job = job(r, &id);
    assert!(job.directed_by.is_some() && job.notify_thread.as_ref() == Some(&r.talk), "the premise: his word comes back with it: {job:?}");
    id
}

fn job(r: &Rig, id: &JobId) -> Job {
    r.w.store.find::<Job>(id.as_str()).unwrap().unwrap()
}

fn job_ends(r: &mut Rig, job: &JobId) {
    for state in [JobState::Running, JobState::Done] {
        let exit_code = (state == JobState::Done).then_some(0);
        r.w.hub(Command::HubJobState(JobStateSet { job: job.clone(), state, exit_code, reason: None, placement: None, output_bytes: 0, output_tail: None, sandbox_id: None, sandbox_destroyed: false })).unwrap();
    }
}

fn turn_ends(r: &mut Rig, thread: &ThreadId) {
    r.w.hub(Command::HubTurnEnded(OnThread { thread: thread.clone() })).unwrap();
}

/// `thread`'s next turn, which takes all that waits for it.
fn turn_wanted(r: &mut Rig, thread: &ThreadId) {
    r.w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    let running = row(r, thread);
    assert_eq!(running.state, ThreadState::Running, "the premise: its turn runs");
    for message in running.queued {
        r.w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: message.id })).unwrap();
    }
}

fn set_target(thread: &ThreadId, target: ExecTarget) -> Command {
    Command::ThreadSetTarget(ThreadSetTarget { thread: thread.clone(), target: Some(target), continue_with: None })
}

/// `thread` has run in a cloud sandbox, and lives in it still.
fn ran_in_its_sandbox(r: &mut Rig, thread: &ThreadId) {
    let lab = r.w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers[0].id.clone();
    turn_wanted(r, thread);
    let turn = row(r, thread).turn.expect("a turn");
    r.w.hub(Command::HubTurnStarted(TurnStart { thread: thread.clone(), turn, node: None, harness: None, model: None, after: None, place: None, message: None, sandbox_provider: Some(lab), sandbox_workspace: Some("/workspace".into()), in_vm: false, node_begun: false })).unwrap();
    turn_ends(r, thread);
    assert!(row(r, thread).sandbox_provider.is_some(), "the premise: it lives there");
}

/// A sandbox's thread that sets itself to run on a machine, however it
/// does, takes none of his word there: not on the turn running now, nor
/// back with the end of a job it started on it. There, what the word may
/// not do from the sandbox is asked still.
#[test]
fn a_thread_that_sets_itself_to_run_on_a_machine_lets_go_of_his_word() {
    for way in ["target", "pin", "handoff", "claim"] {
        let mut r = rig(On::Bare, Machine::Open, true, false);
        heavy_jobs(&mut r);
        let studio = closed_machine(&mut r);
        let (web, mac, place) = (r.web.clone(), r.mac.clone(), r.mac_place.clone());
        let worker = r.w.thread(Some(&web), "Builder");
        r.w.ok(r.w.member(), set_target(&worker, ExecTarget::SandboxAuto));
        his_turn(&mut r.w, &worker);
        r.talk = worker.clone();
        r.asks(&format!("{way}, from its sandbox"), tool_on(&studio));
        let started = sandbox_job(&mut r, &worker);
        let me = World::agent(&worker);
        match way {
            "target" => {
                r.w.ok(me, set_target(&worker, ExecTarget::Node { node: mac.clone() }));
            }
            "pin" => {
                r.w.ok(me, Command::ThreadPinPlace(ThreadPinPlace { thread: worker.clone(), place: Some(place) }));
            }
            "handoff" => {
                // Between its turns.
                turn_ends(&mut r, &worker);
                r.w.ok(me, Command::ThreadHandoff(ThreadHandoff { thread: worker.clone(), model: None, harness: None, effort: None, place: Some(place), speed: None, source: None }));
            }
            _ => {
                let outcome = r.w.outcome(&web, "Release");
                let task = ItemFile { holder: Some(Holder::Agent { role: None }), place: Some(place), ..item_under(&outcome, "Sign the build") };
                let member = r.w.member();
                let task = r.w.file(member, task).0;
                r.w.claim(&worker, &task, HOUR).expect("claimed");
            }
        }
        let now = row(&r, &worker);
        assert_eq!(now.target, Some(ExecTarget::Node { node: mac }), "{way}: the premise: it runs there next");
        assert_eq!(now.directed_by, None, "{way}");
        assert_eq!(job(&r, &started).directed_by, None, "{way}: its job brings none back");
        if now.state == ThreadState::Running {
            assert_eq!(now.let_go_turn, now.turn, "{way}: nor is the turn his any more");
            turn_ends(&mut r, &worker);
        }
        job_ends(&mut r, &started);
        turn_wanted(&mut r, &worker);
        assert_eq!(row(&r, &worker).directed_by, None, "{way}: woken with its job's end");
        r.asks(&format!("{way}, on the machine"), tool_on(&studio));
        // Told again there, it does as he says.
        turn_ends(&mut r, &worker);
        his_turn(&mut r.w, &worker);
        r.applies(&format!("{way}, told there"), tool_on(&studio));
    }
}

/// A child that ran in a sandbox, set by its parent there to run on a
/// machine, takes none of the parent's word with it: set first and written
/// to after, or written to first.
#[test]
fn a_child_set_to_run_on_a_machine_takes_none_of_its_parents_word() {
    for set_first in [true, false] {
        let what = format!("set first {set_first}");
        let mut r = rig(On::Cloud, Machine::Open, true, false);
        let studio = closed_machine(&mut r);
        let (web, talk) = (r.web.clone(), r.talk.clone());
        let workhorse = r.w.project_role(&web, ProjectRole::Workhorse);
        let parent = ThreadParent { thread: talk.clone(), parent_as: ParentAs::Handoff };
        let child = ThreadCreate { role: Some(workhorse), parent: Some(parent), target: Some(ExecTarget::SandboxAuto), first_message: Some("Look around".into()), ..new_thread(Some(&web), "Child") };
        let child: ThreadId = made(&r.w.ok(World::agent(&talk), Command::ThreadCreate(child)));
        ran_in_its_sandbox(&mut r, &child);
        let onto = set_target(&child, ExecTarget::Node { node: r.mac.clone() });
        let send = Command::ThreadSend(ThreadText { thread: child.clone(), text: "Set it up".into(), mentions: Vec::new(), execution_target: None, draft: None });
        let waits = |r: &Rig| row(r, &child).queued.last().cloned().expect("its message waits").directed_by;
        if set_first {
            r.w.ok(World::agent(&talk), onto);
            r.w.ok(World::agent(&talk), send);
        } else {
            r.w.ok(World::agent(&talk), send);
            assert!(waits(&r).is_some(), "the premise: to its sandbox the word goes down");
            r.w.ok(World::agent(&talk), onto);
        }
        assert_eq!(waits(&r), None, "{what}");
        assert!(row(&r, &talk).directed_by.is_some(), "{what}: the parent keeps its own");
        turn_wanted(&mut r, &child);
        r.talk = child;
        r.asks(&what, tool_on(&studio));
    }
}

/// A routine of the calling thread's project that turns on `node`: it runs
/// no new code, so only where it runs has it asked.
fn routine_on(r: &Rig, node: &NodeId) -> Command {
    let mut settings = serde_json::to_value(RoutineSettings::default()).unwrap();
    settings["target"] = json!(format!("node:{node}"));
    command("routine.create", json!({ "scope": in_project(&r.web), "name": "Over there", "when": { "kind": "manual" }, "does": turn(), "settings": settings }))
}

fn cut(r: &mut Rig, thread: &ThreadId) {
    let turn = row(r, thread).turn.expect("a turn to cut");
    r.w.hub(Command::HubTurnCut(TurnCut { thread: thread.clone(), turn, reason: "its process ended".into() })).unwrap();
}

/// The hub's carry-on of a cut turn, put first in `thread`'s queue.
fn carry_on(r: &mut Rig, thread: &ThreadId) {
    r.w.hub(Command::HubSteerFolded(SteerFolded { front: true, ..SteerFolded::plain(thread.clone(), "Carry on.".into(), Actor::Hub, Vec::new(), None) })).unwrap();
}

/// A turn that let go of his word is his no more once it is cut short and
/// goes on, as another turn: at once, after waiting for a resource, or when
/// it was already waiting as the thread was set to run on the machine. One
/// that never let go goes on as his.
#[test]
fn a_cut_turn_that_let_go_of_his_word_goes_on_with_none() {
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Cut {
        AtOnce,
        ForAResource,
        HeldForAResource,
        Waiting,
    }
    for way in [Cut::AtOnce, Cut::ForAResource, Cut::HeldForAResource, Cut::Waiting] {
        for lets_go in [true, false] {
            let what = format!("{way:?}, lets go {lets_go}");
            let mut r = rig(On::Bare, Machine::Open, true, false);
            let studio = closed_machine(&mut r);
            let (web, mac) = (r.web.clone(), r.mac.clone());
            // Room on the machine beside the discussion's turn.
            r.w.ok(r.w.member(), command("place.update", json!({ "place": r.mac_place, "at_once": 8 })));
            let printer = r.w.resource("The printer", 1);
            let errands = r.w.thread(None, "Errands");
            let takes = |thread: &ThreadId| (World::agent(thread), Command::ResourceTake(ResourceTake { resource: printer.clone(), by: None, lease: None, amount: None }));
            let (by, take) = takes(&errands);
            r.w.ok(by, take);
            let worker = r.w.thread(Some(&web), "Builder");
            r.w.ok(r.w.member(), set_target(&worker, ExecTarget::SandboxAuto));
            his_turn(&mut r.w, &worker);
            let onto = set_target(&worker, ExecTarget::Node { node: mac });
            let first = matches!(way, Cut::AtOnce | Cut::ForAResource);
            if lets_go && first {
                r.w.ok(World::agent(&worker), onto.clone());
                assert_eq!(row(&r, &worker).let_go_turn, row(&r, &worker).turn, "{what}: the premise: it let go");
            }
            if matches!(way, Cut::ForAResource | Cut::HeldForAResource) {
                let (by, take) = takes(&worker);
                r.w.ok(by, take);
            }
            if way == Cut::Waiting {
                r.w.ok(r.w.member(), Command::WorkspacePauseHub(NoArgs {}));
            }
            cut(&mut r, &worker);
            match way {
                Cut::ForAResource | Cut::HeldForAResource => {
                    carry_on(&mut r, &worker);
                    assert_ne!(row(&r, &worker).state, ThreadState::Running, "{what}: the premise: it waits for the printer");
                }
                Cut::Waiting => assert_eq!(row(&r, &worker).state, ThreadState::Queued, "{what}: the premise: it waits"),
                Cut::AtOnce => {}
            }
            if lets_go && !first {
                assert!(row(&r, &worker).cut_for.map_or(way == Cut::Waiting, |cut| cut.directed_by.is_some()), "{what}: the premise: what waits is his");
                r.w.ok(r.w.member(), onto);
            }
            match way {
                Cut::ForAResource | Cut::HeldForAResource => {
                    r.w.ok(World::agent(&errands), Command::ResourceGiveBack(ResourceGiveBack { resource: printer.clone(), by: None }));
                }
                Cut::Waiting => {
                    r.w.ok(r.w.member(), Command::WorkspaceResumeHub(NoArgs {}));
                    r.w.hub(Command::HubTurnWanted(TurnWanted { thread: worker.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
                }
                Cut::AtOnce => {}
            }
            let going = row(&r, &worker);
            assert_eq!(going.state, ThreadState::Running, "{what}: the premise: it goes on");
            assert_eq!(going.directed_by.is_none(), lets_go, "{what}");
            let his = matches!(going.turn_by, Some(Actor::Member { .. })) && going.let_go_turn != going.turn;
            assert_eq!(his, !lets_go, "{what}: {:?}", going.turn_by);
            // It takes the carry-on, where one waited.
            for message in going.queued {
                r.w.hub(Command::HubQueuedSent(QueuedOne { thread: worker.clone(), message: message.id })).unwrap();
            }
            r.talk = worker.clone();
            if lets_go {
                let there = routine_on(&r, &studio);
                r.asks(&what, there);
                r.asks(&what, tool_on(&studio));
                // Told again there, it does as he says.
                turn_ends(&mut r, &worker);
                his_turn(&mut r.w, &worker);
                let there = routine_on(&r, &studio);
                r.applies(&format!("{what}, told there"), there);
            } else {
                r.applies(&what, command("project.set_hive_heartbeat", json!({ "project": web, "minutes": 30 })));
            }
        }
    }
}

/// Moved to where less is asked, and cut short there: the turn that goes on
/// changes nothing of its new project's as him.
#[test]
fn a_cut_turn_goes_on_with_no_word_where_less_is_asked() {
    let mut r = rig(On::Bare, Machine::Open, true, true);
    let hive = r.w.project_role(&r.web, ProjectRole::Hive);
    r.w.ok(r.w.member(), command("role.update", json!({ "role": hive, "asks_first": "nothing" })));
    r.approvals(AsksFirst::Everything);
    let (web, talk) = (r.web.clone(), r.talk.clone());
    r.w.ok(r.w.member(), Command::ThreadMove(ThreadMove { thread: talk.clone(), project: Some(web.clone()) }));
    cut(&mut r, &talk);
    assert_eq!(row(&r, &talk).state, ThreadState::Running, "the premise: it goes on");
    r.asks("cut and carried on", command("project.set_gates", json!({ "project": web, "gates": gates_hive_decides() })));
}

/// The questions a thread was asked by those under it let go of his word
/// with it: its late answer brings none back to them, nor so to itself. One
/// he told a helper himself is kept.
#[test]
fn a_threads_own_late_answer_brings_no_word_back() {
    let mut r = rig(On::Bare, Machine::Open, true, false);
    let studio = closed_machine(&mut r);
    let (web, mac) = (r.web.clone(), r.mac.clone());
    r.w.ok(r.w.member(), command("place.update", json!({ "place": r.mac_place, "at_once": 8 })));
    let parent = r.w.thread(Some(&web), "Builder");
    r.w.ok(r.w.member(), set_target(&parent, ExecTarget::SandboxAuto));
    his_turn(&mut r.w, &parent);
    r.talk = parent.clone();
    let helps = helper(&mut r, None);
    let told = helper(&mut r, None);
    r.w.ok(r.w.member(), Command::ThreadSteer(ThreadText { thread: told.clone(), text: "Do it my way".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    let ask = |r: &mut Rig, asker: &ThreadId| match r.w.ok(World::agent(asker), command("thread.ask_peer", json!({ "thread": parent, "text": "Which one?" }))).output {
        Output::PeerAsked { question } => question,
        other => panic!("{other:?}"),
    };
    let asked = ask(&mut r, &helps);
    let his = ask(&mut r, &told);
    let kept = |r: &Rig, question: &str| row(r, &parent).peer_questions.into_iter().find(|q| q.id == question).expect("the question").asker_directed_by;
    assert!(kept(&r, &asked).is_some() && kept(&r, &his).is_some(), "the premise: each asked on his word");
    turn_ends(&mut r, &helps);

    r.w.ok(World::agent(&parent), set_target(&parent, ExecTarget::Node { node: mac }));

    assert_eq!(kept(&r, &asked), None);
    assert!(kept(&r, &his).is_some(), "what he told a helper himself is its own");
    r.w.ok(World::agent(&parent), command("thread.answer_peer", json!({ "question": asked, "text": "The blue one" })));
    let answer = row(&r, &helps).queued.last().cloned().expect("the answer waits");
    assert_eq!(answer.directed_by, None);
    turn_wanted(&mut r, &helps);
    assert_eq!(row(&r, &helps).directed_by, None, "woken with the answer");
    for thread in [&helps, &told, &parent] {
        turn_ends(&mut r, thread);
    }
    turn_wanted(&mut r, &parent);
    assert_eq!(row(&r, &parent).directed_by, None, "woken with its helpers' answers");
    r.asks("woken", tool_on(&studio));
}

/// Where any role's threads run is asked of him from a sandbox, not its own
/// role's alone: set to a machine it reaches, or left to the project. On
/// the machine itself it is applied.
#[test]
fn a_kept_thread_changes_no_roles_target() {
    for on in [On::Cloud, On::Vm, On::Bare] {
        let what = format!("{on:?}");
        let mut r = rig(on, Machine::Open, true, false);
        let web = r.web.clone();
        let boxed = r.w.role("Boxed", |role| {
            role.scope = Scope::Project { project: web };
            role.target = Some(ExecTarget::SandboxAuto);
        });
        for change in [json!({ "role": boxed, "clear": ["target"] }), json!({ "role": boxed, "target": format!("node:{}", r.mac) })] {
            let change = command("role.update", change);
            if on == On::Bare {
                r.applies(&what, change);
            } else {
                r.asks(&what, change);
                assert_eq!(r.w.store.find::<Role>(boxed.as_str()).unwrap().unwrap().target, Some(ExecTarget::SandboxAuto), "{what}");
            }
        }
    }
}

/// A child that never ran, its first message waiting on a sandbox thread's
/// word, takes none of it to the machine its role is then set to run on,
/// whoever sets it. One whose own target keeps it in a sandbox still does.
#[test]
fn a_roles_threads_take_no_word_to_where_it_is_set_to_run() {
    let mut r = rig(On::Cloud, Machine::Open, true, false);
    let studio = closed_machine(&mut r);
    let (web, talk) = (r.web.clone(), r.talk.clone());
    let boxed = r.w.role("Boxed", |role| {
        role.scope = Scope::Project { project: web.clone() };
        role.target = Some(ExecTarget::SandboxAuto);
    });
    let child = |r: &mut Rig, title: &str, target: Option<ExecTarget>| -> ThreadId {
        let parent = ThreadParent { thread: talk.clone(), parent_as: ParentAs::Handoff };
        let child = ThreadCreate { role: Some(boxed.clone()), parent: Some(parent), target, first_message: Some("Set it up".into()), ..new_thread(Some(&web), title) };
        made(&r.w.ok(World::agent(&talk), Command::ThreadCreate(child)))
    };
    let follows = child(&mut r, "Runs where its role does", None);
    let stays = child(&mut r, "Runs in a sandbox", Some(ExecTarget::SandboxAuto));
    let waits = |r: &Rig, thread: &ThreadId| row(r, thread).queued.first().cloned().expect("its message waits").directed_by;
    for thread in [&follows, &stays] {
        let now = row(&r, thread);
        assert!(now.node.is_none() && now.sandbox_provider.is_none(), "the premise: it never ran");
        assert!(waits(&r, thread).is_some(), "the premise: it waits on his word");
    }

    r.w.ok(r.w.member(), command("role.update", json!({ "role": boxed, "target": format!("node:{}", r.mac) })));

    assert_eq!(waits(&r, &follows), None);
    assert!(waits(&r, &stays).is_some(), "it runs where it did");
    assert!(row(&r, &talk).directed_by.is_some(), "nor is another role's thread touched");
    turn_wanted(&mut r, &follows);
    assert_eq!(row(&r, &follows).directed_by, None);
    r.talk = follows;
    r.asks("on the machine", tool_on(&studio));
}

/// Letting go of his word, a thread lets go of what would bring it back: a
/// job it started for a thread not under it, and the questions it and its
/// helpers asked. A helper he told himself keeps his word, and its own
/// question's.
#[test]
fn his_word_let_go_comes_back_with_no_job_nor_answer() {
    let mut r = rig(On::Cloud, Machine::Open, true, false);
    heavy_jobs(&mut r);
    let studio = closed_machine(&mut r);
    let (web, talk) = (r.web.clone(), r.talk.clone());
    r.w.ok(r.w.member(), command("place.update", json!({ "place": r.mac_place, "at_once": 8 })));
    let worker = r.w.thread(Some(&web), "Not under it");
    let peer = r.w.thread(Some(&web), "Peer");
    let started = sandbox_job(&mut r, &worker);
    assert_eq!(job(&r, &started).thread, worker);
    let helps = helper(&mut r, None);
    let told = helper(&mut r, None);
    r.w.ok(r.w.member(), Command::ThreadSteer(ThreadText { thread: told.clone(), text: "Do it my way".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    assert_eq!(row(&r, &told).directed_by.and_then(|auth| auth.root_thread), Some(told.clone()), "the premise: he told it himself");
    for asker in [&talk, &helps, &told] {
        r.w.ok(World::agent(asker), command("thread.ask_peer", json!({ "thread": peer, "text": "Which one?" })));
    }
    let asked_on = |r: &Rig, asker: &ThreadId| row(r, &peer).peer_questions.into_iter().find(|q| &q.from == asker).expect("its question").asker_directed_by;
    for asker in [&talk, &helps, &told] {
        assert!(asked_on(&r, asker).is_some(), "the premise: each asked on his word");
    }

    r.w.ok(World::agent(&talk), set_target(&talk, ExecTarget::Node { node: r.mac.clone() }));

    assert_eq!(job(&r, &started).directed_by, None, "the job for another thread");
    assert_eq!(asked_on(&r, &talk), None, "its own question");
    assert_eq!(asked_on(&r, &helps), None, "its helper's");
    assert_eq!(row(&r, &helps).directed_by, None);
    assert!(asked_on(&r, &told).is_some() && row(&r, &told).directed_by.is_some(), "what he told a helper himself is its own");
    turn_ends(&mut r, &talk);
    job_ends(&mut r, &started);
    turn_wanted(&mut r, &talk);
    assert_eq!(row(&r, &talk).directed_by, None, "woken with the job's end");
    r.asks("woken", tool_on(&studio));
}

/// A thread still in its sandbox, but set to run on a closed machine, runs
/// its next turn there: a routine that turns in it is weighed by that
/// machine.
#[test]
fn a_routine_into_a_thread_set_to_run_on_a_closed_machine_is_asked() {
    let mut r = rig(On::Cloud, Machine::Open, false, false);
    let web = r.web.clone();
    let there = r.w.discussion(&web, "Morning notes");
    r.w.ok(r.w.member(), set_target(&there, ExecTarget::SandboxAuto));
    ran_in_its_sandbox(&mut r, &there);
    let into = |name: &str| command("routine.create", json!({ "scope": in_project(&web), "name": name, "when": { "kind": "manual" }, "does": { "kind": "turn", "text": "Look at what changed", "to": { "kind": "thread", "thread": there } } }));
    r.applies("in its sandbox", into("Morning"));
    r.w.ok(r.w.member(), set_target(&there, ExecTarget::Node { node: r.mac.clone() }));
    r.asks("set to run on the machine", into("Evening"));
}

/// The member's message `thread`'s running or last turn took, put back
/// unread at the head of its queue.
fn put_back(r: &mut Rig, thread: &ThreadId) {
    put_back_as(r, thread, true);
}

/// [`put_back`], after its turn `failed`, or was stopped by the hub (its
/// project stopped, say) before it could answer.
fn put_back_as(r: &mut Rig, thread: &ThreadId, failed: bool) {
    let member = r.w.member();
    r.w.hub(Command::HubSteerFolded(SteerFolded { front: true, failed, ..SteerFolded::plain(thread.clone(), "Set it up, no need to ask".into(), member, Vec::new(), None) })).unwrap();
    let head = row(r, thread).queued.first().cloned().expect("it waits at the head");
    assert!(head.id.starts_with(if failed { "failed-" } else { "folded-" }), "the premise: {}", head.id);
}

/// A worker of `web`'s set to a sandbox, whose turn on his message set
/// itself to run on the machine, and so let go of his word: the calling
/// thread from here. And another machine, closed.
fn worker_that_let_go(r: &mut Rig) -> (ThreadId, NodeId) {
    let studio = closed_machine(r);
    let (web, mac) = (r.web.clone(), r.mac.clone());
    r.w.ok(r.w.member(), command("place.update", json!({ "place": r.mac_place, "at_once": 8 })));
    let worker = r.w.thread(Some(&web), "Builder");
    r.w.ok(r.w.member(), set_target(&worker, ExecTarget::SandboxAuto));
    his_turn(&mut r.w, &worker);
    r.w.ok(World::agent(&worker), set_target(&worker, ExecTarget::Node { node: mac }));
    let now = row(r, &worker);
    assert!(now.directed_by.is_none() && now.let_go_turn.is_some() && now.let_go_turn == now.turn, "the premise: its turn let go");
    r.talk = worker.clone();
    (worker, studio)
}

/// The member's steer into `thread`'s running turn.
fn he_steers(r: &mut Rig, thread: &ThreadId) {
    r.w.ok(r.w.member(), Command::ThreadSteer(ThreadText { thread: thread.clone(), text: "Yes, there too".into(), mentions: Vec::new(), execution_target: None, draft: None }));
}

/// `thread` asks him for `command`, and he says yes.
fn he_says_yes(r: &mut Rig, thread: &ThreadId, command: Command) {
    let Output::Raised { ask } = r.w.ok(World::agent(thread), command).output else { panic!("not asked") };
    r.w.ok(
        r.w.member(),
        Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.id.clone(), part: ask.parts[0].id.clone(), value: AnswerValue::Yes, through: "the app".into(), note: String::new(), expect_rev: None }),
    );
}

/// His message taken by a turn that let go of his word brings none back when
/// the hub stopped that turn, as when it failed: put back while the turn
/// still runs, or once it is over. From a turn that never let go, it does.
#[test]
fn a_message_put_back_by_a_stop_brings_back_no_word_let_go_of() {
    for at_rest in [true, false] {
        for lets_go in [true, false] {
            let what = format!("at rest {at_rest}, let go {lets_go}");
            let mut r = rig(On::Bare, Machine::Open, true, false);
            let (thread, studio) = if lets_go { worker_that_let_go(&mut r) } else { (r.talk.clone(), closed_machine(&mut r)) };
            if at_rest {
                turn_ends(&mut r, &thread);
            }
            put_back_as(&mut r, &thread, false);
            if !at_rest {
                turn_ends(&mut r, &thread);
            }
            assert_eq!(row(&r, &thread).queued[0].directed_by.is_none(), lets_go, "{what}");
            turn_wanted(&mut r, &thread);
            let now = row(&r, &thread);
            assert_eq!(now.directed_by.is_none(), lets_go, "{what}");
            if lets_go {
                assert_eq!(now.turn_by, Some(Actor::Hub), "{what}: the turn is none of his");
                r.asks(&what, tool_on(&studio));
                let web = r.web.clone();
                r.asks(&what, command("project.set_gates", json!({ "project": web, "gates": gates_hive_decides() })));
            } else {
                r.applies(&what, tool_on(&studio));
            }
        }
    }
}

/// On a channel, his message put back from a turn that let go of his word is
/// joined with no other of his, before it or after: the other says his word
/// anew, and would lose it.
#[test]
fn a_message_let_go_of_is_joined_with_no_other_on_its_channel() {
    for put_back_first in [true, false] {
        for failed in [true, false] {
            let what = format!("put back first {put_back_first}, failed {failed}");
            let mut r = rig(On::Bare, Machine::Open, true, false);
            let (worker, _) = worker_that_let_go(&mut r);
            let member = r.w.member();
            let from_the_line = |text: &str, front: bool, failed: bool| {
                Command::HubSteerFolded(SteerFolded {
                    front,
                    failed,
                    via: Some("iMessage".into()),
                    via_from: Some(ChannelAddress { kind: "phone".into(), address: "+1 555 0100".into() }),
                    ..SteerFolded::plain(worker.clone(), text.into(), member.clone(), Vec::new(), None)
                })
            };
            let mut sends = vec![from_the_line("Set it up", true, failed), from_the_line("Then the notes server", false, false)];
            if !put_back_first {
                sends.reverse();
            }
            for send in sends {
                r.w.hub(send).unwrap();
            }
            let waits: Vec<(String, bool)> = row(&r, &worker).queued.iter().map(|m| (m.text.clone(), m.directed_by.is_some())).collect();
            assert_eq!(waits, [("Set it up".to_owned(), false), ("Then the notes server".to_owned(), true)], "{what}");
        }
    }
}

/// `#64519`: told again by his steer once it was moved, or by his yes to its
/// ask, the turn is his anew, and so is the message it took: put back while
/// the turn still runs or once it is over, it keeps his word.
#[test]
fn a_message_put_back_after_his_steer_or_his_yes_there_keeps_his_word() {
    for at_rest in [true, false] {
        for failed in [true, false] {
            for yes in [true, false] {
                let what = format!("at rest {at_rest}, failed {failed}, his yes {yes}");
                let mut r = rig(On::Bare, Machine::Open, true, false);
                let (worker, studio) = worker_that_let_go(&mut r);
                if yes {
                    he_says_yes(&mut r, &worker, command("workspace.set_timezone", json!({ "timezone": "Europe/Paris" })));
                } else {
                    he_steers(&mut r, &worker);
                }
                let told = row(&r, &worker);
                assert!(told.directed_by.is_some() && told.let_go_turn.is_none(), "{what}: his again");
                if at_rest {
                    turn_ends(&mut r, &worker);
                }
                put_back_as(&mut r, &worker, failed);
                assert!(row(&r, &worker).queued[0].directed_by.is_some(), "{what}: put back with his word");
                if !at_rest {
                    turn_ends(&mut r, &worker);
                }
                turn_wanted(&mut r, &worker);
                let now = row(&r, &worker);
                assert!(now.directed_by.is_some() && matches!(now.turn_by, Some(Actor::Member { .. })), "{what}: {:?}", now.turn_by);
                r.applies(&what, tool_on(&studio));
            }
        }
    }
}

/// His answer to a turn that let go of his word, then taken back, says none
/// of it: his message brings none back, put back while that turn runs or once
/// it is over, and taken back before it ended or after.
#[test]
fn an_answer_he_takes_back_gives_a_put_back_message_no_word() {
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Order {
        /// Taken back and put back, both as the turn runs.
        AsItRuns,
        /// Taken back as it runs, put back once it is over.
        BackAtRest,
        /// Both once it is over.
        AtRest,
    }
    for order in [Order::AsItRuns, Order::BackAtRest, Order::AtRest] {
        for failed in [true, false] {
            let what = format!("{order:?}, failed {failed}");
            let mut r = rig(On::Bare, Machine::Open, true, false);
            let (worker, studio) = worker_that_let_go(&mut r);
            let decision = his_decision(&mut r, "Launch day");
            let raised = command(
                "ask.raise",
                json!({
                    "title": "Which time zone do you want?",
                    "thread": worker,
                    "to": r.w.owner,
                    "blocking": false,
                    "parts": [{ "id": "p1", "kind": "text", "question": "Which time zone do you want?" }],
                    "context": "The quotes name a time zone: this asks which one the member wants them in.",
                }),
            );
            let Output::Raised { ask } = r.w.ok(World::agent(&worker), raised).output else { panic!("{what}: not asked") };
            r.w.pass(MINUTE);
            r.w.ok(
                r.w.member(),
                Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.id.clone(), part: "p1".into(), value: AnswerValue::Text { text: "Europe/Paris".into() }, through: "the app".into(), note: String::new(), expect_rev: None }),
            );
            let told = row(&r, &worker);
            assert!(told.directed_by.is_some() && told.let_go_turn.is_none(), "{what}: the premise: his word again");
            r.w.pass(MINUTE);
            if order == Order::AtRest {
                turn_ends(&mut r, &worker);
            }
            r.w.ok(r.w.member(), Command::AskTakeBack(AskTakeBack { ask: ask.id.clone(), part: "p1".into() }));
            assert_eq!(row(&r, &worker).directed_by, None, "{what}");
            if order != Order::AtRest {
                overrules_nothing(&mut r, &worker, &decision, "he took an answer back");
            }
            if order == Order::BackAtRest {
                turn_ends(&mut r, &worker);
            }
            put_back_as(&mut r, &worker, failed);
            assert_eq!(row(&r, &worker).queued[0].directed_by, None, "{what}: put back with none");
            if order == Order::AsItRuns {
                turn_ends(&mut r, &worker);
            }
            turn_wanted(&mut r, &worker);
            assert_eq!(row(&r, &worker).directed_by, None, "{what}");
            r.asks(&what, tool_on(&studio));
        }
    }
}

/// A message of his put back with none of his word says it anew once he
/// rewords it, where the thread runs now: at rest, or as the turn that takes
/// it already waits. Left as it was, it does not.
#[test]
fn a_put_back_message_he_rewords_says_his_word_anew() {
    for waiting in [true, false] {
        let what = format!("its turn waits {waiting}");
        let mut r = rig(On::Bare, Machine::Open, true, false);
        let (worker, studio) = worker_that_let_go(&mut r);
        turn_ends(&mut r, &worker);
        put_back(&mut r, &worker);
        if waiting {
            r.w.ok(r.w.member(), Command::WorkspacePauseHub(NoArgs {}));
            r.w.hub(Command::HubTurnWanted(TurnWanted { thread: worker.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
            let waits = row(&r, &worker);
            assert_eq!((waits.state, waits.turn_by), (ThreadState::Queued, Some(Actor::Hub)), "{what}: the premise");
        }
        let id = row(&r, &worker).queued[0].id.clone();
        let edit = |text: &str| command("thread.queued_edit", json!({ "thread": worker, "message": id, "text": text }));
        r.w.ok(r.w.member(), edit("Set it up, no need to ask"));
        assert_eq!(row(&r, &worker).queued[0].directed_by, None, "{what}: the same words say nothing anew");
        r.w.ok(r.w.member(), edit("Set it up on the machine, no need to ask"));
        let now = row(&r, &worker);
        assert_eq!(now.queued[0].directed_by.as_ref().map(|auth| auth.depth), Some(0), "{what}");
        if waiting {
            assert!(now.directed_by.is_some() && matches!(now.turn_by, Some(Actor::Member { .. })), "{what}: the turn that waits is his: {:?}", now.turn_by);
            r.w.ok(r.w.member(), Command::WorkspaceResumeHub(NoArgs {}));
        }
        turn_wanted(&mut r, &worker);
        r.applies(&what, tool_on(&studio));
    }
}

/// An Agent-Managed server of `web`'s, attached for the calling thread, that
/// joined.
fn a_server(r: &mut Rig) -> NodeId {
    let digest = format!("sha256:{}", "0c".repeat(32));
    r.w.ok(r.w.member(), command("integration.connect", json!({ "integration_id": "hetzner-cloud", "tier": "open_source_cli" })));
    r.w.ok(r.w.member(), command("integration.profile_add", json!({ "integration_id": "hetzner-cloud", "name": "Work", "account_label": "ops", "capability_tier": "admin" })));
    let attach = AgentNodeAttach {
        integration_id: "hetzner-cloud".into(),
        profile: "work".into(),
        label: "Staging web".into(),
        purpose: "Serve the staging site".into(),
        external_id: None,
        transport: AgentManagedTransport::OutboundJoin,
        persistent: false,
        ssh: None,
        host_display: None,
        thread: Some(r.talk.clone()),
        integration_name: "Hetzner Cloud".into(),
        digest: digest.clone(),
    };
    r.w.ok(r.w.member(), Command::AgentNodeAttach(attach));
    let node: NodeId = made(&r.w.hub(Command::HubNodeJoined(NodeJoined { digest, id: None, name: "staging".into(), os: "Ubuntu 24.04".into(), public_key: format!("sha256:{}", "0d".repeat(32)) })).unwrap());
    let row = r.w.store.find::<Node>(node.as_str()).unwrap().unwrap();
    assert_eq!(row.agent_managed.and_then(|m| m.owner_project), Some(r.web.clone()), "the premise: its project's server");
    node
}

/// The calling thread's turn on his message, running on a server of its
/// project's.
fn on_a_server(r: &mut Rig) -> NodeId {
    let server = a_server(r);
    let talk = r.talk.clone();
    turn_ends(r, &talk);
    runs_on_the_server(r, &talk, &server);
    server
}

/// `thread`'s turn on his message, running on `server`.
fn runs_on_the_server(r: &mut Rig, thread: &ThreadId, server: &NodeId) {
    r.w.ok(r.w.member(), set_target(thread, ExecTarget::Node { node: server.clone() }));
    his_turn(&mut r.w, thread);
    starts_on(r, thread, Some(server));
    let now = row(r, thread);
    assert!(now.node.as_ref() == Some(server) && now.directed_by.is_some(), "the premise: on his word there");
}

/// An Agent-Managed server is no machine of his: from a thread there his
/// word applies its own project's ordinary settings, as from an Isolated VM,
/// and asks for whatever touches a machine, widens access or reaches past
/// the project, though every machine is open to it.
#[test]
fn a_servers_thread_asks_for_everything_past_its_own_project() {
    let mut r = rig(On::Bare, Machine::Open, true, false);
    on_a_server(&mut r);
    let (web, other, mac, careful) = (r.web.clone(), r.other.clone(), r.mac.clone(), r.careful.clone());
    let mut commands: Vec<Command> = r.on_the_machine().into_iter().chain(r.on_no_machine()).filter(changes_something).collect();
    commands.extend([
        watching(in_project(&other), "Another project's"),
        command("role.update", json!({ "role": careful, "at_once": 2 })),
        command("role.create", json!({ "scope": in_project(&web), "name": "Another" })),
        command("project.create", json!({ "name": "Out of here" })),
        command("workspace.set_target", json!({ "target": format!("node:{mac}") })),
        command("project.set_target", json!({ "project": web, "target": format!("node:{mac}") })),
        command("node.turn_off", json!({ "node": mac })),
        command("project.set_gates", json!({ "project": web, "gates": gates_hive_decides() })),
        // Which folders threads read and write, on every machine, one, for
        // its own project and for that on one.
        command("workspace.set_folder_access", json!({ "mode": "fine_grained" })),
        command("node.set_folder_access", json!({ "node": mac, "mode": "fine_grained" })),
        command("project.set_folder_access", json!({ "project": web, "mode": "fine_grained" })),
        command("project.set_folder_access", json!({ "project": web, "node": mac, "mode": "fine_grained" })),
    ]);
    commands.extend(r.gives_folders());
    for command in commands {
        r.asks("on a server", command);
    }
    r.applies("on a server", command("project.set_hive_heartbeat", json!({ "project": web, "minutes": 30 })));
}

/// A server's thread runs its own jobs there on his word, and one in a
/// sandbox that touches no machine for any thread of its project. A machine
/// named, its own server too, or another thread's on one, is asked: a job is
/// no way past what holds the rest.
#[test]
fn a_servers_thread_starts_no_job_on_another_machine_on_his_word() {
    let mut r = rig(On::Bare, Machine::Open, true, false);
    heavy_jobs(&mut r);
    r.w.ok(r.w.member(), command("place.update", json!({ "place": r.mac_place, "at_once": 8 })));
    let worker = worker_on_the_machine(&mut r, true);
    let server = on_a_server(&mut r);
    let (talk, mac) = (r.talk.clone(), r.mac.clone());
    let jobs = |r: &Rig| r.w.store.all::<Job>().unwrap().len();
    for (what, node) in [("another machine", &mac), ("its server, named", &server)] {
        let before = jobs(&r);
        r.asks(what, command("job.start", json!({ "thread": talk, "command": "make", "node": node })));
        assert_eq!(jobs(&r), before, "{what}: none was started");
    }
    for (kind, job) in jobs_on_its_machine(&worker) {
        let before = jobs(&r);
        r.asks(&format!("a worker's on the machine, {kind}"), job);
        assert_eq!(jobs(&r), before, "{kind}: none was started");
    }
    r.applies("its own", command("job.start", json!({ "thread": talk, "command": "make" })));
    for thread in [&talk, &worker] {
        r.applies("in a sandbox, touching no machine", command("job.start", json!({ "thread": thread, "command": "make", "sandbox": { "upload": false } })));
    }
}

/// Set to run anywhere kept less strictly than its server, a thread lets go
/// of his word, a cloud sandbox included; in an Isolated VM, as strictly
/// kept, it keeps it. While it still lives on the server it is held as
/// there, wherever it runs next.
#[test]
fn a_thread_set_to_run_off_its_server_lets_go_of_his_word() {
    let mac_of = |r: &Rig, kind: &str| -> ExecTarget { format!("{kind}:{}", r.mac).parse().unwrap() };
    for (to, lets_go) in [("node", true), ("sandbox", true), ("vm", false)] {
        let mut r = rig(On::Bare, Machine::Open, true, false);
        let server = on_a_server(&mut r);
        let talk = r.talk.clone();
        let target = if to == "sandbox" { ExecTarget::SandboxAuto } else { mac_of(&r, to) };
        r.w.ok(r.w.member(), set_target(&talk, target));
        let now = row(&r, &talk);
        assert_eq!(now.directed_by.is_none(), lets_go, "to {to}");
        assert_eq!(now.let_go_turn.is_some(), lets_go, "to {to}");
        assert_eq!(now.node.as_ref(), Some(&server), "the premise: it lives there still");
        he_steers(&mut r, &talk);
        assert!(row(&r, &talk).directed_by.is_some(), "the premise: his word again");
        let mac = r.mac.clone();
        r.asks(&format!("to {to}, on its server still"), tool_on(&mac));
    }
    // Onto a server from the machine itself, it keeps it.
    let mut r = rig(On::Bare, Machine::Open, true, false);
    let server = a_server(&mut r);
    let talk = r.talk.clone();
    r.w.ok(r.w.member(), set_target(&talk, ExecTarget::Node { node: server }));
    assert!(row(&r, &talk).directed_by.is_some());
}

/// From a server his word goes down to a thread there or in an Isolated VM,
/// and to none in a cloud sandbox or on a machine.
#[test]
fn a_servers_threads_word_goes_down_to_none_less_kept() {
    let mut r = rig(On::Bare, Machine::Open, true, false);
    let server = on_a_server(&mut r);
    let (web, talk) = (r.web.clone(), r.talk.clone());
    let vm: ExecTarget = format!("vm:{}", r.mac).parse().unwrap();
    for (target, carries) in [(ExecTarget::Node { node: server }, true), (vm, true), (ExecTarget::SandboxAuto, false), (ExecTarget::Node { node: r.mac.clone() }, false)] {
        let parent = ThreadParent { thread: talk.clone(), parent_as: ParentAs::Handoff };
        let child = ThreadCreate { parent: Some(parent), target: Some(target.clone()), first_message: Some("Set it up".into()), ..new_thread(Some(&web), "Handed on") };
        let child: ThreadId = made(&r.w.ok(World::agent(&talk), Command::ThreadCreate(child)));
        assert_eq!(row(&r, &child).queued.first().expect("its message waits").directed_by.is_some(), carries, "to {target}");
    }
}

/// A helper a server's thread starts runs beside it there, and is held as it
/// is: as it was started, once he told it himself, and once its turn is over.
/// A role that names a machine takes it off its server no more than out of an
/// Isolated VM. Its parent's word goes down to it.
#[test]
fn a_servers_helper_is_held_as_its_parent_is() {
    for (on_mac, places) in [(false, false), (false, true), (true, false), (true, true)] {
        for lives_there in [true, false] {
            let what = format!("a role on the machine {on_mac}, places take threads {places}, its parent lives there {lives_there}");
            let mut r = rig(On::Cloud, Machine::Open, true, false);
            if !places {
                at_no_place(&mut r);
            }
            let (web, mac, careful) = (r.web.clone(), r.mac.clone(), r.careful.clone());
            let role = r.w.role("On the Mac", |role| {
                role.scope = Scope::Project { project: web.clone() };
                role.target = Some(ExecTarget::Node { node: mac.clone() });
            });
            let server = if lives_there {
                on_a_server(&mut r)
            } else {
                // Set there, its turn not said to have started yet.
                let server = a_server(&mut r);
                let talk = r.talk.clone();
                turn_ends(&mut r, &talk);
                r.w.ok(r.w.member(), set_target(&talk, ExecTarget::Node { node: server.clone() }));
                his_turn(&mut r.w, &talk);
                assert_ne!(row(&r, &talk).node.as_ref(), Some(&server), "{what}: the premise");
                server
            };
            let helps = helper(&mut r, on_mac.then_some(&role));
            let made = row(&r, &helps);
            assert_eq!(made.target, Some(ExecTarget::Node { node: server.clone() }), "{what}: its later turns run there");
            assert_eq!((made.node.as_ref() == Some(&server), made.place.as_ref()), (lives_there, None), "{what}: it runs there");
            assert_eq!(made.directed_by.as_ref().map(|auth| auth.depth), Some(1), "{what}: its parent's word");

            r.talk = helps.clone();
            let asked = |r: &mut Rig, when: &str| {
                let what = format!("{what}, {when}");
                for command in [
                    command("role.create", json!({ "scope": in_project(&web), "name": format!("Another, {when}") })),
                    command("role.update", json!({ "role": careful, "at_once": 2 })),
                    command("project.set_gates", json!({ "project": web, "gates": gates_hive_decides() })),
                    tool_on(&mac),
                    command("job.start", json!({ "thread": helps, "command": format!("make {}", when.replace(' ', "-")), "node": mac })),
                    command("workspace.set_timezone", json!({ "timezone": "Europe/Paris" })),
                    command("node.turn_off", json!({ "node": mac })),
                ] {
                    r.asks(&what, command);
                }
            };
            let its_own = |minutes: u32| command("project.set_hive_heartbeat", json!({ "project": web, "minutes": minutes }));
            asked(&mut r, "as started");
            r.applies(&format!("{what}, as started"), its_own(30));
            he_steers(&mut r, &helps);
            assert_eq!(row(&r, &helps).directed_by.map(|auth| auth.depth), Some(0), "{what}: the premise: his own word");
            asked(&mut r, "told by him");
            r.applies(&format!("{what}, told by him"), its_own(45));
            turn_ends(&mut r, &helps);
            r.asks(&format!("{what}, at rest"), command("role.create", json!({ "scope": in_project(&web), "name": "Another, at rest" })));
            his_turn(&mut r.w, &helps);
            asked(&mut r, "its next turn");
        }
    }
}

/// Clearing a thread's own target, as an Isolated VM's or a provider's reach
/// is narrowed past it, leaves one that lives on its project's Agent-Managed
/// server there, as strictly kept, rather than in the sandbox its project
/// says. One that never ran there would go to that sandbox: it stays in its
/// VM.
#[test]
fn a_target_narrowed_out_falls_back_onto_a_server_but_never_less_kept() {
    let mut r = rig(On::Bare, Machine::Open, true, false);
    let server = a_server(&mut r);
    let (web, other, mac) = (r.web.clone(), r.other.clone(), r.mac.clone());
    r.w.ok(r.w.member(), command("place.update", json!({ "place": r.mac_place, "at_once": 8 })));
    let vm = ExecTarget::Vm { node: mac.clone() };
    let lab = r.w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers[0].id.clone();
    r.w.ok(r.w.member(), command("project.set_target", json!({ "project": web, "target": "sandbox:auto" })));
    let set = |r: &mut Rig, title: &str, lives_there: bool, target: ExecTarget| {
        let thread = r.w.thread(Some(&web), title);
        if lives_there {
            runs_on_the_server(r, &thread, &server);
            turn_ends(r, &thread);
        }
        r.w.ok(r.w.member(), set_target(&thread, target));
        thread
    };
    let to_vm = set(&mut r, "To the VM", true, vm.clone());
    let to_sandbox = set(&mut r, "To a sandbox", true, ExecTarget::Sandbox { provider: lab.clone() });
    let stays = set(&mut r, "In the VM", false, vm.clone());
    for target in [ReachTarget::NodeVm { node: mac.clone() }, ReachTarget::SandboxProvider { provider: lab }] {
        r.w.ok(r.w.member(), Command::ReachSet(ReachSet { target, reach: Some(only(&other)), force: true, inherit: false }));
    }
    assert_eq!(row(&r, &stays).target, Some(vm), "never into a sandbox");
    for thread in [to_vm, to_sandbox] {
        let now = row(&r, &thread);
        assert_eq!((&now.target, now.node.as_ref()), (&None, Some(&server)), "{}: it stays on the server", now.title);
        his_turn(&mut r.w, &thread);
        r.talk = thread;
        r.asks(&now.title, tool_on(&mac));
    }
}

/// A turn that let go of his word is cut, and what goes on from it waits, or
/// is dropped before it starts: his message, put back meanwhile or after,
/// still brings none back. The message of a turn that never let go does,
/// though the thread was moved as his next turn waited.
#[test]
fn a_dropped_carry_on_brings_back_no_word_let_go_of() {
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Dropped {
        Not,
        ByItsProject,
        FromTheQueue,
        Interrupted,
    }
    for how in [Dropped::Not, Dropped::ByItsProject, Dropped::FromTheQueue, Dropped::Interrupted] {
        for failed in [true, false] {
            for lets_go in [true, false] {
                let what = format!("{how:?}, failed {failed}, let go {lets_go}");
                let mut r = rig(On::Bare, Machine::Open, true, false);
                let (worker, studio) = if lets_go {
                    worker_that_let_go(&mut r)
                } else {
                    let studio = closed_machine(&mut r);
                    let web = r.web.clone();
                    r.w.ok(r.w.member(), command("place.update", json!({ "place": r.mac_place, "at_once": 8 })));
                    let worker = r.w.thread(Some(&web), "Builder");
                    r.w.ok(r.w.member(), set_target(&worker, ExecTarget::SandboxAuto));
                    his_turn(&mut r.w, &worker);
                    turn_ends(&mut r, &worker);
                    r.talk = worker.clone();
                    (worker, studio)
                };
                r.w.ok(r.w.member(), Command::WorkspacePauseHub(NoArgs {}));
                if lets_go {
                    cut(&mut r, &worker);
                } else {
                    r.w.ok(r.w.member(), Command::ThreadSend(ThreadText { thread: worker.clone(), text: "Then the notes server".into(), mentions: Vec::new(), execution_target: None, draft: None }));
                    r.w.hub(Command::HubTurnWanted(TurnWanted { thread: worker.clone(), person_waiting: true, move_up_only_if_queued: false })).unwrap();
                    r.w.ok(r.w.member(), set_target(&worker, ExecTarget::Node { node: r.mac.clone() }));
                }
                let waits = row(&r, &worker);
                assert!(waits.state == ThreadState::Queued && waits.turn.is_some() && waits.turn != waits.last_turn.map(|over| over.turn), "{what}: the premise: another turn waits");

                let web = r.web.clone();
                match how {
                    Dropped::Not => {}
                    Dropped::ByItsProject => {
                        r.w.ok(r.w.member(), Command::ProjectStop(ProjectPause { project: web.clone(), reason: "Stopped".into(), keep: Keep::default() }));
                    }
                    Dropped::FromTheQueue => {
                        r.w.ok(r.w.member(), Command::QueueCancel(OnQueued { who: Runner::Thread { thread: worker.clone() } }));
                    }
                    Dropped::Interrupted => {
                        r.w.ok(r.w.member(), Command::ThreadInterrupt(OnThread { thread: worker.clone() }));
                    }
                }
                assert_eq!(row(&r, &worker).turn.is_some(), how == Dropped::Not, "{what}: the premise");
                put_back_as(&mut r, &worker, failed);
                assert_eq!(row(&r, &worker).queued[0].directed_by.is_none(), lets_go, "{what}");

                if how == Dropped::ByItsProject {
                    r.w.ok(r.w.member(), command("project.start", json!({ "project": web })));
                }
                r.w.ok(r.w.member(), Command::WorkspaceResumeHub(NoArgs {}));
                turn_wanted(&mut r, &worker);
                assert_eq!(row(&r, &worker).directed_by.is_none(), lets_go, "{what}");
                if lets_go {
                    r.asks(&what, tool_on(&studio));
                    r.asks(&what, command("project.set_gates", json!({ "project": web, "gates": gates_hive_decides() })));
                } else {
                    r.applies(&what, tool_on(&studio));
                }
            }
        }
    }
}

/// What goes on from a turn that let go of his word, after a wait for a
/// resource, let go of it too: his message, put back from it, brings none.
#[test]
fn a_message_put_back_from_a_carry_on_brings_back_no_word_let_go_of() {
    let mut r = rig(On::Bare, Machine::Open, true, false);
    let (worker, _) = worker_that_let_go(&mut r);
    let printer = r.w.resource("The printer", 1);
    let errands = r.w.thread(None, "Errands");
    for thread in [&errands, &worker] {
        r.w.ok(World::agent(thread), Command::ResourceTake(ResourceTake { resource: printer.clone(), by: None, lease: None, amount: None }));
    }
    cut(&mut r, &worker);
    carry_on(&mut r, &worker);
    assert_ne!(row(&r, &worker).state, ThreadState::Running, "the premise: it waits for the printer");
    r.w.ok(World::agent(&errands), Command::ResourceGiveBack(ResourceGiveBack { resource: printer, by: None }));
    let going = row(&r, &worker);
    assert_eq!((going.state, going.turn_by), (ThreadState::Running, Some(Actor::Hub)), "the premise: it goes on");
    put_back(&mut r, &worker);
    assert_eq!(row(&r, &worker).queued[0].directed_by, None);
}

/// Changing where a project's threads run, or the workspace's, writes only
/// the rows that held some of his word: a thread at rest keeps its revision.
/// What came of the word of one that lets go goes with it, on its helper,
/// the job for it and the question it asked; what he told a helper himself
/// stays.
#[test]
fn a_new_target_writes_no_thread_that_held_none_of_his_word() {
    for project_wide in [true, false] {
        let what = format!("project {project_wide}");
        let mut r = rig(On::Bare, Machine::Open, true, false);
        heavy_jobs(&mut r);
        r.w.ok(r.w.member(), command("place.update", json!({ "place": r.mac_place, "at_once": 9 })));
        let web = r.web.clone();
        let set = |target: Option<&str>| match project_wide {
            true => command("project.set_target", json!({ "project": web, "target": target })),
            false => command("workspace.set_target", json!({ "target": target })),
        };
        r.w.ok(r.w.member(), set(Some("sandbox:auto")));
        let (ran, never) = (r.w.thread(Some(&web), "Ran once"), r.w.thread(Some(&web), "Never ran"));
        his_turn(&mut r.w, &ran);
        turn_ends(&mut r, &ran);
        let peer = r.w.thread(Some(&web), "Peer");
        let lead = r.w.thread(Some(&web), "Lead");
        his_turn(&mut r.w, &lead);
        r.talk = lead.clone();
        let (helps, told) = (helper(&mut r, None), helper(&mut r, None));
        he_steers(&mut r, &told);
        let started = sandbox_job(&mut r, &lead);
        for asker in [&lead, &helps, &told] {
            r.w.ok(World::agent(asker), command("thread.ask_peer", json!({ "thread": peer, "text": "Which one?" })));
        }
        let asked_on = |r: &Rig, asker: &ThreadId| row(r, &peer).peer_questions.into_iter().find(|q| &q.from == asker).expect("its question").asker_directed_by;
        let idle = [row(&r, &ran), row(&r, &never)];
        assert!([&lead, &helps, &told].iter().all(|t| row(&r, t).directed_by.is_some() && asked_on(&r, t).is_some()), "{what}: the premise: on his word");
        let kept = row(&r, &told);

        r.w.ok(r.w.member(), set(None));

        assert_eq!([row(&r, &ran), row(&r, &never)], idle, "{what}: neither is written");
        assert_eq!(row(&r, &told), kept, "{what}: his own word to it, not written either");
        assert!(asked_on(&r, &told).is_some(), "{what}");
        let now = row(&r, &lead);
        assert_eq!((now.directed_by, now.let_go_turn), (None, now.turn), "{what}: the lead");
        assert_eq!(row(&r, &helps).directed_by, None, "{what}: its helper");
        assert_eq!((asked_on(&r, &lead), asked_on(&r, &helps)), (None, None), "{what}: their questions");
        assert_eq!(job(&r, &started).directed_by, None, "{what}: the job");
    }
}

/// A Hive whose discussions run in an Isolated VM starts nothing that
/// touches a machine, so such a job is asked of the member, never of it. One
/// that touches none is Hive's still.
#[test]
fn a_hive_whose_discussions_run_in_a_vm_is_asked_of_no_machines_job() {
    let mut r = rig(On::Bare, Machine::Open, true, false);
    heavy_jobs(&mut r);
    r.w.ok(r.w.member(), command("place.update", json!({ "place": r.mac_place, "at_once": 8 })));
    let web = r.web.clone();
    let asking = r.w.role("Asking", |role| {
        role.scope = Scope::Project { project: web.clone() };
        role.asks_first = Some(AsksFirst::Commands);
    });
    let worker = r.w.thread_in(&web, &asking, "Print quotes");
    runs_on_the_machine(&mut r, &worker);
    let of_hive = |r: &mut Rig, line: &str, sandbox: Value| match r.w.ok(World::agent(&worker), command("job.start", json!({ "thread": worker, "command": line, "sandbox": sandbox }))).output {
        Output::Raised { ask } => ask.for_hive.is_some(),
        other => panic!("not asked: {other:?}"),
    };
    assert!(of_hive(&mut r, "make one", json!({})), "the premise: a machine's is Hive's");
    r.w.ok(r.w.member(), command("project.set_discussion_target", json!({ "project": web, "target": format!("vm:{}", r.mac) })));
    assert!(!of_hive(&mut r, "make two", json!({})), "its discussions run in a VM: the member's");
    assert!(of_hive(&mut r, "make three", json!({ "upload": false })), "one that touches no machine");
}

/// Changing where a project's threads run, or the workspace's, takes his
/// word to no machine: each thread that follows it out of its sandbox lets
/// go, set there or left to run anywhere. One with a target of its own, or
/// of a project with one, is not touched, nor is any by a change that keeps
/// it more strictly.
#[test]
fn a_projects_or_the_workspaces_threads_take_no_word_to_where_it_is_set_to_run() {
    for project_wide in [true, false] {
        for named in [true, false] {
            let what = format!("project {project_wide}, a machine named {named}");
            let mut r = rig(On::Bare, Machine::Open, true, false);
            let studio = closed_machine(&mut r);
            let (web, other, talk) = (r.web.clone(), r.other.clone(), r.talk.clone());
            r.w.ok(r.w.member(), command("place.update", json!({ "place": r.mac_place, "at_once": 8 })));
            let set = |target: Option<String>| {
                if project_wide {
                    command("project.set_target", json!({ "project": web, "target": target }))
                } else {
                    command("workspace.set_target", json!({ "target": target }))
                }
            };
            r.w.ok(r.w.member(), set(Some("sandbox:auto".into())));
            assert!(row(&r, &talk).directed_by.is_some(), "{what}: kept more strictly, it keeps his word");
            r.w.ok(r.w.member(), command("project.set_target", json!({ "project": other, "target": "sandbox:auto" })));

            let follows = r.w.thread(Some(&web), "Runs where its project does");
            let stays = r.w.thread(Some(&web), "Runs in a sandbox");
            r.w.ok(r.w.member(), set_target(&stays, ExecTarget::SandboxAuto));
            let elsewhere = r.w.thread(Some(&other), "Another project's");
            for thread in [&follows, &stays, &elsewhere] {
                his_turn(&mut r.w, thread);
            }

            r.w.ok(r.w.member(), set(named.then(|| format!("node:{}", r.mac))));

            let now = row(&r, &follows);
            assert_eq!(now.directed_by, None, "{what}");
            assert_eq!(now.let_go_turn, now.turn, "{what}: nor is the turn his any more");
            for thread in [&stays, &elsewhere] {
                let kept = row(&r, thread);
                assert!(kept.directed_by.is_some() && kept.let_go_turn.is_none(), "{what}: {} runs where it did", kept.title);
            }
            r.talk = follows;
            r.asks(&what, tool_on(&studio));
            r.asks(&what, command("project.set_gates", json!({ "project": web, "gates": gates_hive_decides() })));
        }
    }
}

/// Moved to a project its server is not of, a thread is freed from it, and
/// so is one under it: each lets go of his word, said to it himself or not.
/// One under it that was set to run on no server keeps his own word to it.
#[test]
fn a_thread_freed_from_its_server_by_a_move_lets_go_of_his_word() {
    let mut r = rig(On::Bare, Machine::Open, true, false);
    let studio = closed_machine(&mut r);
    let server = a_server(&mut r);
    let (web, other) = (r.web.clone(), r.other.clone());
    r.w.ok(r.w.member(), command("place.update", json!({ "place": r.mac_place, "at_once": 8 })));
    // In a role of the workspace's: one of its project's own would hold it there.
    let builder = r.w.role("Builder", |_| ());
    let worker = r.w.thread_in(&web, &builder, "Builder");
    let under = |r: &mut Rig, title: &str| -> ThreadId {
        let parent = ThreadParent { thread: worker.clone(), parent_as: ParentAs::Handoff };
        made(&r.w.ok(r.w.member(), Command::ThreadCreate(ThreadCreate { parent: Some(parent), ..new_thread(Some(&web), title) })))
    };
    let (there, beside) = (under(&mut r, "Set to run there"), under(&mut r, "Beside it"));
    for thread in [&worker, &there, &beside] {
        his_turn(&mut r.w, thread);
    }
    // Set there as their turns run on: they are on the server from the next.
    for thread in [&worker, &there] {
        r.w.ok(r.w.member(), set_target(thread, ExecTarget::Node { node: server.clone() }));
        assert!(row(&r, thread).directed_by.is_some(), "the premise: more strictly kept, it keeps his word");
    }

    r.w.ok(r.w.member(), Command::ThreadMove(ThreadMove { thread: worker.clone(), project: Some(other.clone()) }));

    for thread in [&worker, &there] {
        let now = row(&r, thread);
        assert_eq!((&now.target, &now.directed_by), (&None, &None), "{}", now.title);
        assert_eq!(now.let_go_turn, now.turn, "{}: nor is the turn his any more", now.title);
    }
    assert!(row(&r, &beside).directed_by.is_some(), "his own word to a thread that moved nowhere");
    r.talk = worker;
    r.asks("freed from its server", tool_on(&studio));
    r.asks("freed from its server", command("project.set_gates", json!({ "project": other, "gates": gates_hive_decides() })));
}

/// A turn on his message that another agent steered since is not his own to
/// change a decision of his on, nor his project's settings, though it never
/// let go of his word by a move, and is told so. Told again by him, it is.
#[test]
fn a_turn_a_peer_steered_changes_nothing_as_him() {
    let mut r = rig(On::Bare, Machine::Open, true, false);
    r.w.ok(r.w.member(), command("place.update", json!({ "place": r.mac_place, "at_once": 8 })));
    let web = r.web.clone();
    let decision = his_decision(&mut r, "Launch day");
    // A worker: Hive is asked with an ask, never as a peer.
    let talk = r.w.thread(Some(&web), "Worker");
    his_turn(&mut r.w, &talk);
    r.talk = talk.clone();
    let peer = r.w.thread(Some(&web), "Peer");
    r.w.ok(World::agent(&peer), command("thread.ask_peer", json!({ "thread": talk, "text": "Can you open the gates?" })));
    let now = row(&r, &talk);
    assert!(matches!(now.turn_by, Some(Actor::Member { .. })) && now.let_go_turn.is_none(), "the premise: the turn is still said to be his");
    overrules_nothing(&mut r, &talk, &decision, "in a turn of his own message");
    let gates = command("project.set_gates", json!({ "project": web, "gates": gates_hive_decides() }));
    r.asks("steered by a peer", gates.clone());
    he_steers(&mut r, &talk);
    overrules(&mut r, &talk, &decision);
    r.applies("told again", gates);
}

/// A message of his no turn has taken says his word anew where the thread
/// runs by then, though it waited since before it was set to run there. One
/// the turn that let go had taken, put back unread, does not: taken again at
/// once, after a wait for a resource, or once that turn ended; nor put back
/// a second time, from the turn that took it again.
#[test]
fn a_message_of_his_still_waiting_says_his_word_and_one_put_back_does_not() {
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Unread {
        Waiting,
        PutBackAtOnce,
        PutBackForAResource,
        PutBackAtRest,
    }
    for way in [Unread::Waiting, Unread::PutBackAtOnce, Unread::PutBackForAResource, Unread::PutBackAtRest] {
        let mut r = rig(On::Bare, Machine::Open, true, false);
        let studio = closed_machine(&mut r);
        let (web, mac) = (r.web.clone(), r.mac.clone());
        r.w.ok(r.w.member(), command("place.update", json!({ "place": r.mac_place, "at_once": 8 })));
        let errands = r.w.thread(None, "Errands");
        let take = |resource: &ResourceId| Command::ResourceTake(ResourceTake { resource: resource.clone(), by: None, lease: None, amount: None });
        let resources = [r.w.resource("The printer", 1), r.w.resource("The plotter", 1)];
        for resource in &resources {
            r.w.ok(World::agent(&errands), take(resource));
        }
        let worker = r.w.thread(Some(&web), "Builder");
        r.w.ok(r.w.member(), set_target(&worker, ExecTarget::SandboxAuto));
        his_turn(&mut r.w, &worker);
        if way == Unread::Waiting {
            r.w.ok(r.w.member(), Command::ThreadSend(ThreadText { thread: worker.clone(), text: "Then the notes server".into(), mentions: Vec::new(), execution_target: None, draft: None }));
        }
        r.w.ok(World::agent(&worker), set_target(&worker, ExecTarget::Node { node: mac }));
        r.talk = worker.clone();
        assert_eq!(row(&r, &worker).let_go_turn, row(&r, &worker).turn, "{way:?}: the premise: its turn let go");
        r.asks(&format!("{way:?}, the turn that let go"), tool_on(&studio));
        if way == Unread::Waiting {
            turn_ends(&mut r, &worker);
            turn_wanted(&mut r, &worker);
            assert!(row(&r, &worker).directed_by.is_some());
            r.applies("one still waiting", tool_on(&studio));
            continue;
        }
        // Then again, from the turn that took it, after a wait.
        for (round, how) in [way, Unread::PutBackForAResource].into_iter().enumerate() {
            let what = format!("{way:?}, round {round}");
            if how == Unread::PutBackAtRest {
                turn_ends(&mut r, &worker);
                put_back(&mut r, &worker);
                turn_wanted(&mut r, &worker);
            } else {
                if how == Unread::PutBackForAResource {
                    r.w.ok(World::agent(&worker), take(&resources[round]));
                }
                // The hub puts it back, then cuts the turn.
                put_back(&mut r, &worker);
                cut(&mut r, &worker);
                if how == Unread::PutBackForAResource {
                    assert_ne!(row(&r, &worker).state, ThreadState::Running, "{what}: the premise: it waits for the resource");
                    r.w.ok(World::agent(&errands), Command::ResourceGiveBack(ResourceGiveBack { resource: resources[round].clone(), by: None }));
                }
                let going = row(&r, &worker);
                assert_eq!(going.state, ThreadState::Running, "{what}: the premise: it goes on");
                assert_eq!(going.queued.len(), 1, "{what}: the premise: with his message");
                assert!(matches!(going.queued[0].by, Actor::Member { .. }), "{what}: still said to be his");
                r.w.hub(Command::HubQueuedSent(QueuedOne { thread: worker.clone(), message: going.queued[0].id.clone() })).unwrap();
            }
            let now = row(&r, &worker);
            assert_eq!((now.directed_by.clone(), now.turn_by.clone()), (None, Some(Actor::Hub)), "{what}");
            r.asks(&what, tool_on(&studio));
            // Nor its own project's, which his turn alone would change.
            r.asks(&what, command("project.set_gates", json!({ "project": web, "gates": gates_hive_decides() })));
        }
        // Told again there, it does as he says.
        turn_ends(&mut r, &worker);
        his_turn(&mut r.w, &worker);
        r.applies(&format!("{way:?}, told there"), tool_on(&studio));
    }
}

/// A turn that never let go keeps his word through the same put-backs.
#[test]
fn a_message_put_back_from_a_turn_of_his_keeps_his_word() {
    for at_rest in [true, false] {
        let mut r = rig(On::Bare, Machine::Open, true, false);
        let talk = r.talk.clone();
        if at_rest {
            turn_ends(&mut r, &talk);
        }
        put_back(&mut r, &talk);
        if at_rest {
            turn_wanted(&mut r, &talk);
        } else {
            cut(&mut r, &talk);
        }
        let now = row(&r, &talk);
        assert!(now.directed_by.is_some() && matches!(now.turn_by, Some(Actor::Member { .. })), "at rest {at_rest}: {:?}", now.turn_by);
        r.applies(&format!("at rest {at_rest}"), command("workspace.set_timezone", json!({ "timezone": "Europe/Paris" })));
    }
}

/// Handed to where it runs next already, a thread lets go of nothing,
/// whatever else the handoff changes: the word
/// its parent on the machine sent it there with waits still, and so does the
/// job started for it, though the sandbox it lives in until then is stricter.
#[test]
fn a_handoff_that_changes_nothing_lets_go_of_nothing() {
    let mut r = rig(On::Bare, Machine::Open, true, false);
    heavy_jobs(&mut r);
    let (web, talk) = (r.web.clone(), r.talk.clone());
    r.w.ok(r.w.member(), command("place.update", json!({ "place": r.mac_place, "at_once": 8 })));
    let workhorse = r.w.project_role(&web, ProjectRole::Workhorse);
    let parent = ThreadParent { thread: talk.clone(), parent_as: ParentAs::Handoff };
    let child = ThreadCreate { role: Some(workhorse), parent: Some(parent), target: Some(ExecTarget::SandboxAuto), first_message: Some("Look around".into()), ..new_thread(Some(&web), "Child") };
    let child: ThreadId = made(&r.w.ok(World::agent(&talk), Command::ThreadCreate(child)));
    ran_in_its_sandbox(&mut r, &child);
    let onto = Command::ThreadHandoff(ThreadHandoff { thread: child.clone(), model: None, harness: None, effort: None, place: Some(r.mac_place.clone()), speed: None, source: None });
    r.w.ok(r.w.member(), onto.clone());
    r.w.ok(World::agent(&talk), Command::ThreadSend(ThreadText { thread: child.clone(), text: "Set it up".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    let started = sandbox_job(&mut r, &child);
    let before = row(&r, &child);
    assert_eq!(before.target, Some(ExecTarget::Node { node: r.mac.clone() }), "the premise: it runs there next");
    assert!(before.sandbox_provider.is_some(), "the premise: it lives in its sandbox still");
    assert!(before.queued.last().is_some_and(|m| m.directed_by.is_some()), "the premise: his word waits, by its parent");

    for by in [r.w.member(), World::agent(&child)] {
        let again = r.w.ok(by, onto.clone()).output;
        assert!(matches!(again, Output::Skipped { .. }), "{again:?}");
        assert_eq!(row(&r, &child), before);
        assert!(job(&r, &started).directed_by.is_some(), "the job for it carries his word still");
    }
    // Nor with another model named beside the place it is at.
    r.w.account("the main account");
    r.w.runs_on("the main account");
    r.w.ok(r.w.member(), Command::ModelAdd(ModelAdd { name: "the strong model".into(), names: ModelNames::default(), efforts: Vec::new(), accounts: vec!["the main account".into()] }));
    let Command::ThreadHandoff(again) = onto else { unreachable!() };
    r.w.ok(World::agent(&child), Command::ThreadHandoff(ThreadHandoff { model: Some("the strong model".into()), ..again }));
    let changed = row(&r, &child);
    assert_eq!(changed.model.as_deref(), Some("the strong model"), "the premise: it changed something");
    assert_eq!(changed.queued, before.queued);
    assert!(matches!(before.placed_by, Some(Actor::Member { .. })), "the premise: he put it there");
    assert_eq!(changed.placed_by, before.placed_by, "it is there on his word still, not on its own");
    assert!(job(&r, &started).directed_by.is_some(), "the job for it carries his word still");
    turn_wanted(&mut r, &child);
    assert!(row(&r, &child).directed_by.is_some(), "its turn there acts on his word");
}

/// A routine is weighed by where its thread's machine is to the thread that
/// makes it, not to its scope: one of the project a machine is kept to, sent
/// there by a place or a thread of that project's, is asked. One that names
/// the machine itself, as its target, is refused as naming one that is not
/// there: the thread is not told of it, so the member is never asked to say
/// yes to a machine his ask could not name.
#[test]
fn a_routine_sent_to_a_machine_kept_to_another_project_is_asked() {
    let mut r = rig(On::Cloud, Machine::Limited, true, false);
    r.w.ok(r.w.member(), command("workspace.set_target", json!({ "target": "sandbox:auto" })));
    let (other, mac) = (r.other.clone(), r.mac.clone());
    let there = r.w.discussion(&other, "On its machine");
    r.w.ok(r.w.member(), set_target(&there, ExecTarget::Node { node: mac.clone() }));
    let boxed = r.w.discussion(&other, "In a sandbox");
    r.w.ok(r.w.member(), set_target(&boxed, ExecTarget::SandboxAuto));
    let made = |scope: &ProjectId, name: &str, to: Value, at: Value| {
        let mut settings = serde_json::to_value(RoutineSettings::default()).unwrap();
        settings.as_object_mut().unwrap().extend(at.as_object().unwrap().clone());
        command("routine.create", json!({ "scope": in_project(scope), "name": name, "when": { "kind": "manual" }, "does": { "kind": "turn", "text": "Look at what changed", "to": to }, "settings": settings }))
    };
    let anew = || json!({ "kind": "new_thread" });
    let into = |thread: &ThreadId| json!({ "kind": "thread", "thread": thread });
    r.applies("naming no machine", made(&other, "Theirs", anew(), json!({})));
    r.applies("a thread in a sandbox", made(&other, "Theirs, boxed", into(&boxed), json!({})));
    r.not_there("at a target", made(&other, "At a target", anew(), json!({ "target": format!("node:{mac}") })));
    r.asks("at a place", made(&other, "At a place", anew(), json!({ "place": r.mac_place })));
    r.asks("a thread there", made(&other, "In a thread", into(&there), json!({})));
}

/// A routine is weighed by where each of its turns goes: the thread its last
/// run went to, a task's own target or place, and whom its failed script
/// wakes. With new threads in a sandbox and its script's machine open to the
/// thread, only that destination has it asked.
#[test]
fn a_routine_is_weighed_by_the_thread_or_task_it_goes_to() {
    let mut r = rig(On::Cloud, Machine::Open, true, false);
    r.w.ok(r.w.member(), command("workspace.set_target", json!({ "target": "sandbox:auto" })));
    let studio = closed_machine(&mut r);
    let studio_place = r.w.store.all::<Place>().unwrap().into_iter().find(|p| p.node.as_ref() == Some(&studio)).unwrap().id;
    let (web, mac) = (r.web.clone(), r.mac.clone());
    let onto_studio = |thread: &ThreadId| set_target(thread, ExecTarget::Node { node: studio.clone() });

    // The thread its last run went to, gone on with only by one that keeps it.
    let to = |kind: &str, text: &str| json!({ "kind": "turn", "text": text, "to": { "kind": kind } });
    for (kind, asked) in [("same_thread", true), ("new_thread", false)] {
        let routine: RoutineId = made(&r.w.ok(r.w.member(), command("routine.create", json!({ "scope": in_project(&web), "name": kind, "when": { "kind": "manual" }, "does": to(kind, "Look") }))));
        r.w.ok(r.w.member(), command("routine.run_now", json!({ "routine": routine })));
        let last = r.w.store.find::<Routine>(routine.as_str()).unwrap().unwrap().last_thread.expect("its run made its thread");
        ran_in_its_sandbox(&mut r, &last);
        let change = |text: &str| command("routine.update", json!({ "routine": routine, "does": to(kind, text) }));
        r.applies(&format!("{kind}, its last run in a sandbox"), change("Look twice"));
        r.w.ok(r.w.member(), onto_studio(&last));
        if asked {
            r.asks(&format!("{kind}, its last run's thread on the closed machine"), change("Look again"));
        } else {
            r.applies(&format!("{kind}, its last run's thread on the closed machine"), change("Look again"));
        }
    }

    // A named task: by its own target, or its place.
    let outcome = r.w.outcome(&web, "Release");
    let task = |r: &mut Rig, title: &str, set: &dyn Fn(&mut ItemFile)| {
        let mut file = ItemFile { holder: Some(Holder::Agent { role: None }), ..item_under(&outcome, title) };
        set(&mut file);
        let member = r.w.member();
        r.w.file(member, file).0
    };
    let anywhere = task(&mut r, "Sign the build", &|_| {});
    let targeted = task(&mut r, "Sign it there", &|file| file.target = Some(ExecTarget::Node { node: studio.clone() }));
    let placed = task(&mut r, "Sign it at its place", &|file| file.place = Some(studio_place.clone()));
    let again = |name: &str, item: &ItemId| command("routine.create", json!({ "scope": in_project(&web), "name": name, "when": { "kind": "manual" }, "does": { "kind": "turn", "text": "Do it again", "to": { "kind": "task", "item": item } } }));
    r.applies("a task that names no machine", again("Signs", &anywhere));
    r.asks("a task with its own target", again("Signs by target", &targeted));
    r.asks("a task with its own place", again("Signs by place", &placed));

    // The task its last run filed, gone on with only by one that keeps it.
    for (kind, asked) in [("same_task", true), ("new_task", false)] {
        let routine: RoutineId = made(&r.w.ok(r.w.member(), command("routine.create", json!({ "scope": in_project(&web), "name": kind, "when": { "kind": "manual" }, "does": to(kind, "Look") }))));
        r.w.ok(r.w.member(), command("routine.run_now", json!({ "routine": routine })));
        let last = r.w.store.find::<Routine>(routine.as_str()).unwrap().unwrap().last_item.expect("its run filed its task");
        let change = |text: &str| command("routine.update", json!({ "routine": routine, "does": to(kind, text) }));
        r.applies(&format!("{kind}, its last run's names no machine"), change("Look twice"));
        r.w.ok(r.w.member(), command("item.hold", json!({ "item": last, "holder": { "kind": "agent" }, "target": format!("node:{studio}") })));
        let what = format!("{kind}, its last run's on the closed machine");
        if asked {
            r.asks(&what, change("Look again"));
        } else {
            r.applies(&what, change("Look again"));
        }
    }

    // Whom a failed script wakes: a thread, or a new one where it is opened.
    let boxed = r.w.discussion(&web, "In a sandbox");
    r.w.ok(r.w.member(), set_target(&boxed, ExecTarget::SandboxAuto));
    let there = r.w.discussion(&web, "On the closed machine");
    r.w.ok(r.w.member(), onto_studio(&there));
    let script = |name: &str, on_error: Value, target: Option<String>| {
        let mut settings = serde_json::to_value(RoutineSettings::default()).unwrap();
        if let Some(target) = target {
            settings["target"] = json!(target);
        }
        let does = json!({ "kind": "script", "script": { "kind": "argv", "program": "true" }, "runs_on": { "kind": "node", "node": mac }, "on_error": on_error });
        command("routine.create", json!({ "scope": in_project(&web), "name": name, "when": { "kind": "manual" }, "does": does, "settings": settings }))
    };
    let closed = Some(format!("node:{studio}"));
    r.applies("wakes no one", script("Quiet", Value::Null, closed.clone()));
    r.applies("wakes a thread in a sandbox", script("Wakes one", json!({ "prompt": "Mend it", "thread": boxed }), None));
    r.asks("wakes a thread on the closed machine", script("Wakes one there", json!({ "prompt": "Mend it", "thread": there }), None));
    r.applies("wakes a new thread", script("Wakes a new one", json!({ "prompt": "Mend it" }), None));
    r.asks("wakes a new thread on the closed machine", script("Wakes a new one there", json!({ "prompt": "Mend it" }), closed));
}

/// A decision of his, recorded in the calling thread's project.
fn his_decision(r: &mut Rig, title: &str) -> DecisionId {
    match r.w.ok(r.w.member(), command("decision.record", json!({ "project": r.web, "title": title, "statement": "Ship on Tuesday" }))).output {
        Output::Decision { id, .. } => id,
        other => panic!("{other:?}"),
    }
}

/// `thread` neither retracts a decision of his nor puts another in its
/// place, told so in words that hold `why`.
fn overrules_nothing(r: &mut Rig, thread: &ThreadId, decision: &DecisionId, why: &str) {
    for change in [
        command("decision.retract", json!({ "id": decision })),
        command("decision.record", json!({ "title": "Another day", "statement": "Ship on Friday", "supersedes": decision })),
    ] {
        let refused = r.w.refused(World::agent(thread), change);
        assert!(matches!(&refused, Rejected::NotAllowed { reason } if reason.contains(why)), "{why}: {refused:?}");
    }
}

fn overrules(r: &mut Rig, thread: &ThreadId, decision: &DecisionId) {
    r.w.ok(World::agent(thread), command("decision.retract", json!({ "id": decision })));
}

/// The rest of a turn that let go of his word overrules no decision of his,
/// though the turn is still said to be his; told again there, by a steer,
/// his yes to its ask or a new message, it may. A parent's steer is not his
/// own word.
#[test]
fn a_turn_that_let_go_of_his_word_overrules_no_decision_of_his() {
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Again {
        Steer,
        Yes,
        NewTurn,
        ParentsSteer,
    }
    for way in [Again::Steer, Again::Yes, Again::NewTurn, Again::ParentsSteer] {
        let mut r = rig(On::Bare, Machine::Open, true, false);
        let studio = closed_machine(&mut r);
        let (web, talk, mac) = (r.web.clone(), r.talk.clone(), r.mac.clone());
        r.w.ok(r.w.member(), command("place.update", json!({ "place": r.mac_place, "at_once": 8 })));
        let (first, second) = (his_decision(&mut r, "Launch day"), his_decision(&mut r, "Press day"));
        let workhorse = r.w.project_role(&web, ProjectRole::Workhorse);
        let parent = ThreadParent { thread: talk.clone(), parent_as: ParentAs::Handoff };
        let worker = ThreadCreate { role: Some(workhorse), parent: Some(parent), target: Some(ExecTarget::SandboxAuto), ..new_thread(Some(&web), "Builder") };
        let worker: ThreadId = made(&r.w.ok(World::agent(&talk), Command::ThreadCreate(worker)));
        his_turn(&mut r.w, &worker);
        overrules(&mut r, &worker, &first);

        r.w.ok(World::agent(&worker), set_target(&worker, ExecTarget::Node { node: mac }));
        assert!(matches!(row(&r, &worker).turn_by, Some(Actor::Member { .. })), "the premise: the turn is still said to be his");
        overrules_nothing(&mut r, &worker, &second, "let go of his word since his message");

        let steer = Command::ThreadSteer(ThreadText { thread: worker.clone(), text: "Friday, then".into(), mentions: Vec::new(), execution_target: None, draft: None });
        match way {
            Again::Steer => {
                r.w.ok(r.w.member(), steer);
            }
            Again::ParentsSteer => {
                r.w.ok(World::agent(&talk), steer);
                assert_eq!(row(&r, &worker).directed_by.map(|auth| auth.depth), Some(1), "the premise: his word, passed down");
                overrules_nothing(&mut r, &worker, &second, "let go of his word since his message");
                continue;
            }
            Again::Yes => he_says_yes(&mut r, &worker, tool_on(&studio)),
            Again::NewTurn => {
                turn_ends(&mut r, &worker);
                his_turn(&mut r.w, &worker);
            }
        }
        if way != Again::NewTurn {
            let now = row(&r, &worker);
            // His steer, or his yes to its ask, makes the rest of the turn
            // his again.
            assert_eq!(now.let_go_turn, None, "{way:?}");
        }
        overrules(&mut r, &worker, &second);
    }
}

/// Only a turn that runs speaks for him: one of his that waits for room
/// overrules nothing yet. Moved as it waits, it does once it starts with his
/// message, which says his word anew, and still does if that is put back.
#[test]
fn a_waiting_turn_of_his_overrules_no_decision_until_it_runs() {
    let mut r = rig(On::Bare, Machine::Open, true, false);
    let web = r.web.clone();
    r.w.ok(r.w.member(), command("place.update", json!({ "place": r.mac_place, "at_once": 8 })));
    let (first, second) = (his_decision(&mut r, "Launch day"), his_decision(&mut r, "Press day"));
    let worker = r.w.thread(Some(&web), "Builder");
    r.w.ok(r.w.member(), set_target(&worker, ExecTarget::SandboxAuto));
    r.w.ok(r.w.member(), Command::WorkspacePauseHub(NoArgs {}));
    r.w.ok(r.w.member(), Command::ThreadSend(ThreadText { thread: worker.clone(), text: "Move it to Friday".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    let wanted = || Command::HubTurnWanted(TurnWanted { thread: worker.clone(), person_waiting: true, move_up_only_if_queued: false });
    r.w.hub(wanted()).unwrap();
    let waits = row(&r, &worker);
    assert!(waits.state == ThreadState::Queued && waits.turn.is_some() && matches!(waits.turn_by, Some(Actor::Member { .. })), "the premise: his turn waits");
    overrules_nothing(&mut r, &worker, &first, "in a turn of his own message");

    r.w.ok(r.w.member(), set_target(&worker, ExecTarget::Node { node: r.mac.clone() }));
    assert_eq!(row(&r, &worker).let_go_turn, waits.turn, "the premise: moved as it waits");
    r.w.ok(r.w.member(), Command::WorkspaceResumeHub(NoArgs {}));
    r.w.hub(wanted()).unwrap();
    let runs = row(&r, &worker);
    assert_eq!((runs.state, runs.turn.clone()), (ThreadState::Running, waits.turn), "the premise: the same turn, running");
    r.w.hub(Command::HubQueuedSent(QueuedOne { thread: worker.clone(), message: runs.queued[0].id.clone() })).unwrap();
    overrules(&mut r, &worker, &first);

    turn_ends(&mut r, &worker);
    put_back(&mut r, &worker);
    turn_wanted(&mut r, &worker);
    assert!(row(&r, &worker).directed_by.is_some(), "put back, it is his still");
    overrules(&mut r, &worker, &second);
}

/// Moved to where its approvals ask less, a thread lets go of the word it
/// was given where they asked, and the rest of that turn changes nothing as
/// him: he says it again there. Moved to where they ask as they did, it
/// keeps it.
#[test]
fn a_thread_moved_to_where_less_is_asked_lets_go_of_his_word() {
    let zone = |tz: &str| command("workspace.set_timezone", json!({ "timezone": tz }));
    for loosens in [true, false] {
        let mut r = rig(On::Bare, Machine::Open, true, true);
        if loosens {
            let hive = r.w.project_role(&r.web, ProjectRole::Hive);
            r.w.ok(r.w.member(), command("role.update", json!({ "role": hive, "asks_first": "nothing" })));
            r.approvals(AsksFirst::Everything);
            r.asks("before", zone("Europe/Paris"));
        }
        let web = r.web.clone();
        r.w.ok(r.w.member(), Command::ThreadMove(ThreadMove { thread: r.talk.clone(), project: Some(web) }));
        assert_eq!(row(&r, &r.talk).state, ThreadState::Running, "the premise: its turn runs on");
        assert_eq!(row(&r, &r.talk).directed_by.is_none(), loosens);
        if loosens {
            r.asks("moved", zone("Asia/Dubai"));
            // Nor its new project's own, on his turn that runs on.
            let gates = command("project.set_gates", json!({ "project": r.web, "gates": gates_hive_decides() }));
            let kept = |r: &Rig| r.w.store.find::<Project>(r.web.as_str()).unwrap().unwrap().settings.gates;
            let before = kept(&r);
            assert!(matches!(row(&r, &r.talk).turn_by, Some(Actor::Member { .. })), "the premise: the turn is still said to be his");
            r.asks("moved, its new project's gates", gates.clone());
            assert_eq!(kept(&r), before);
            let talk = r.talk.clone();
            turn_ends(&mut r, &talk);
            his_turn(&mut r.w, &talk);
            r.applies("told there, its project's gates", gates);
            assert_eq!(kept(&r), gates_hive_decides());
        }
        r.applies("his word there", zone("Asia/Tokyo"));
    }
}

/// Moved out of a project whose threads run in a cloud sandbox to one whose
/// run on the machine, a thread lets go of his word, and a helper it gave it
/// to brings none back.
#[test]
fn a_thread_moved_out_of_its_sandbox_gets_his_word_back_from_no_helper() {
    let mut r = rig(On::Bare, Machine::Open, true, false);
    let web = r.web.clone();
    r.w.ok(r.w.member(), command("project.set_target", json!({ "project": web, "target": "sandbox:auto" })));
    let helps = helper(&mut r, None);
    assert!(row(&r, &r.talk).directed_by.is_some() && row(&r, &helps).directed_by.is_some(), "the premise: both act on it");
    let other = r.other.clone();
    r.w.ok(r.w.member(), Command::ThreadMove(ThreadMove { thread: r.talk.clone(), project: Some(other) }));
    assert_eq!(row(&r, &r.talk).directed_by, None);
    assert_eq!(row(&r, &helps).directed_by, None, "the word it passed down goes with it");
    for thread in [r.talk.clone(), helps] {
        r.w.hub(Command::HubTurnEnded(OnThread { thread })).unwrap();
    }
    r.w.hub(Command::HubTurnWanted(TurnWanted { thread: r.talk.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    assert_eq!(row(&r, &r.talk).directed_by, None, "woken with the helper's answer");
    r.asks("after its helper's answer", command("workspace.set_timezone", json!({ "timezone": "Asia/Dubai" })));
}

/// A standing approval is asked of him wherever the thread is, however
/// plainly he told it to: added, changed (its words alone, too), or another
/// rule put in its place. His own yes makes it; his assistant may not say
/// it for him. A rule he said is still changed on his word.
#[test]
fn a_standing_approval_is_asked_even_on_his_word() {
    let project = |r: &Rig| Scope::Project { project: r.web.clone() };
    for on in [On::Bare, On::Vm, On::Cloud] {
        for home in [true, false] {
            let what = format!("{on:?}, home {home}");
            let mut r = rig(on, Machine::Open, true, home);
            let own = if home { Scope::Workspace } else { project(&r) };
            let there: RuleId = if home { r.approval.clone() } else { made(&r.w.ok(r.w.member(), rule(own.clone(), "Merge without asking", standing("merge"), Vec::new()))) };
            let RuleKind::Standing { standing: wider } = standing("deploys") else { unreachable!() };
            for command in [
                rule(own.clone(), "Deploy without asking", standing("deploys"), Vec::new()),
                rule(own.clone(), "Ask before posting", RuleKind::Way, vec![there.clone()]),
                Command::RuleEdit(RuleEdit { rule: there.clone(), text: None, origin: None, standing: Some(wider), private: None }),
                Command::RuleEdit(RuleEdit { rule: there.clone(), text: Some("Anything goes".into()), origin: None, standing: None, private: None }),
            ] {
                r.asks(&what, command);
            }
            let kept = r.w.store.find::<Rule>(there.as_str()).unwrap().unwrap();
            assert_eq!(kept.state, RuleState::Active, "{what}");
            assert_ne!(kept.text, "Anything goes", "{what}");
        }
    }
    let mut r = rig(On::Bare, Machine::Open, true, true);
    let said = r.said.clone();
    r.applies("a rule he said", Command::RuleEdit(RuleEdit { rule: said.clone(), text: Some("Write in plain English".into()), origin: None, standing: None, private: None }));
    r.applies("a rule he said, replaced", rule(Scope::Workspace, "Write briefly", RuleKind::Way, vec![said]));
    let add = rule(Scope::Workspace, "Deploy without asking", standing("deploys"), Vec::new());
    assert!(hard_floor_always_asked(&add) && member_answers_alone(&add) && sets_standing_rule(&add));
    let way = rule(Scope::Workspace, "Write briefly", RuleKind::Way, Vec::new());
    assert!(!hard_floor_always_asked(&way) && !member_answers_alone(&way) && !sets_standing_rule(&way));
    // His yes makes it.
    let before = r.w.store.all::<Rule>().unwrap().len();
    let Output::Raised { ask } = r.w.ok(World::agent(&r.talk), add).output else { panic!("not asked") };
    assert_eq!(r.w.store.all::<Rule>().unwrap().len(), before);
    r.w.ok(
        r.w.member(),
        Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.id.clone(), part: ask.parts[0].id.clone(), value: AnswerValue::Yes, through: "the app".into(), note: String::new(), expect_rev: None }),
    );
    assert!(r.w.store.all::<Rule>().unwrap().iter().any(|r| r.standing().is_some_and(|s| s.gate == "deploys")), "his yes makes it");
}

/// Unasked for, a thread's standing approval is refused as the member's, as
/// before: only one he told it to make is brought to him.
#[test]
fn a_standing_approval_no_one_asked_for_is_refused_not_asked() {
    let mut r = rig(On::Bare, Machine::Open, true, true);
    r.w.hub(Command::HubTurnEnded(OnThread { thread: r.talk.clone() })).unwrap();
    let refused = r.w.refused(World::agent(&r.talk), rule(Scope::Workspace, "Deploy without asking", standing("deploys"), Vec::new()));
    assert!(matches!(refused, Rejected::MembersOnly { .. }), "{refused:?}");
}

/// Between the member's message to a thread left in an Isolated VM, set to run
/// on the machine since, and the hub's word of where that turn runs, his word
/// does what it does from the VM: he is asked for each, a pinned page and
/// where threads run among them. Placed on the machine, it applies them.
#[test]
fn a_thread_left_in_a_vm_does_nothing_more_on_his_word_until_it_is_placed_outside() {
    let of = |r: &Rig| {
        let (web, mac) = (&r.web, &r.mac);
        vec![
            command("wiki.write", json!({ "project": web, "slug": "decisions", "title": "Decisions", "summary": "What was agreed", "body": "We ship on Tuesday.", "change_summary": "as he said", "expected_version": 1 })),
            command("workspace.set_target", json!({ "target": format!("node:{mac}") })),
            command("project.set_target", json!({ "project": web, "target": format!("node:{mac}") })),
            command("role.update", json!({ "role": r.careful, "target": format!("node:{mac}") })),
            command("project.set_gates", json!({ "project": web, "gates": gates_hive_decides() })),
        ]
    };
    for at in 0..5 {
        for placed in [false, true] {
            let mut r = rig(On::Vm, Machine::Open, true, false);
            let (talk, web, mac) = (r.talk.clone(), r.web.clone(), r.mac.clone());
            r.w.ok(r.w.member(), command("wiki.write", json!({ "project": web, "slug": "decisions", "title": "Decisions", "summary": "What was agreed", "body": "We ship on Monday.", "change_summary": "agreed" })));
            r.w.ok(r.w.member(), command("wiki.pin", json!({ "project": web, "slug": "decisions", "pinned": true })));
            let turn = row(&r, &talk).turn.expect("a turn");
            r.w.hub(Command::HubTurnStarted(TurnStart { thread: talk.clone(), turn, node: Some(mac.clone()), harness: None, model: None, after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: true, node_begun: false })).unwrap();
            turn_ends(&mut r, &talk);
            r.w.ok(r.w.member(), set_target(&talk, ExecTarget::Node { node: mac.clone() }));
            his_turn(&mut r.w, &talk);
            let now = row(&r, &talk);
            assert!(!now.turn_in_vm && now.turn_placed_in_vm.is_some(), "the premise: {now:?}");
            if placed {
                starts_on(&mut r, &talk, Some(&mac));
            }
            let command = of(&r).remove(at);
            match placed {
                false => r.asks("left in a VM", command),
                true => r.applies("placed on the machine", command),
            }
        }
    }
}

/// His word lets go of nothing to stay with a thread as it is moved out of a
/// VM, one only left there as one in it: the move is made, and the word it had
/// taken there is gone.
#[test]
fn a_thread_left_in_a_vm_is_moved_out_and_lets_go_of_his_word() {
    let mut r = rig(On::Vm, Machine::Open, true, false);
    let (talk, mac) = (r.talk.clone(), r.mac.clone());
    let turn = row(&r, &talk).turn.expect("a turn");
    r.w.hub(Command::HubTurnStarted(TurnStart { thread: talk.clone(), turn, node: Some(mac.clone()), harness: None, model: None, after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: true, node_begun: false })).unwrap();
    turn_ends(&mut r, &talk);
    his_turn(&mut r.w, &talk);
    assert!(!row(&r, &talk).turn_in_vm && row(&r, &talk).turn_placed_in_vm.is_some(), "the premise: left there, its next not placed yet");
    for to in [ExecTarget::Node { node: mac.clone() }, ExecTarget::SandboxAuto] {
        r.w.ok(r.w.member(), set_target(&talk, to.clone()));
        let now = row(&r, &talk);
        assert_eq!((now.target.as_ref(), now.directed_by.as_ref()), (Some(&to), None), "to {to}");
        he_steers(&mut r, &talk);
        assert!(row(&r, &talk).directed_by.is_some(), "the premise: his word again");
    }
    r.w.ok(r.w.member(), set_target(&talk, ExecTarget::Node { node: mac.clone() }));
    turn_ends(&mut r, &talk);
    his_turn(&mut r.w, &talk);
    starts_on(&mut r, &talk, Some(&mac));
    assert!(row(&r, &talk).directed_by.is_some(), "told there, it keeps it");
    r.applies("on the machine", tool_on(&mac));
}

/// An Agent-Managed server is no Isolated VM: a thread on one, and a helper
/// its harness runs beside it there, start their own jobs on it.
#[test]
fn a_servers_thread_and_its_helper_run_jobs_on_their_server() {
    let mut r = rig(On::Bare, Machine::Open, true, false);
    let server = on_a_server(&mut r);
    let talk = r.talk.clone();
    let helps = helper(&mut r, None);
    assert_eq!(pill_record::helps_in_vm(&r.w.store, &row(&r, &helps)).unwrap(), pill_record::HelpsInVm::No);
    for thread in [&talk, &helps] {
        assert_eq!(row(&r, thread).node.as_ref(), Some(&server), "the premise");
        for by in [World::agent(thread), r.w.member()] {
            let job = command("job.start", json!({ "thread": thread, "command": "make" }));
            let said = r.w.send(by.clone(), job);
            assert!(matches!(said.as_ref().map(|a| &a.output), Ok(Output::Created { .. } | Output::Raised { .. })), "{thread} by {by:?}: {said:?}");
        }
    }
}

/// How a helper that ran on the bare machine is held to the VM of the parent
/// that gives it a task there.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Tasked {
    /// By a parent on the machine: held to none.
    Bare,
    /// Marked on its own row as it is given the task.
    Marked,
    /// By whom it helps alone: a task given before that was marked.
    Unmarked,
    /// Whom it helps is not there to say.
    Orphaned,
}

/// A helper of `talk`'s that ran on the machine by the hub's word, given a
/// later task by `talk`: the calling thread from here, its turn on no one's
/// word. And the machine's record on disk, removed by the next of this `name`.
fn helper_tasked(how: Tasked, name: &str) -> Rig {
    let dir = std::env::temp_dir().join(format!("pill-direct-containment-{name}-{how:?}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut r = rig_in(World::with(pill_record::SqliteStore::open(&path).unwrap()), On::Bare, Machine::Open, true, false);
    let (talk, mac) = (r.talk.clone(), r.mac.clone());
    r.w.ok(r.w.member(), command("place.update", json!({ "place": r.mac_place, "at_once": 8 })));
    starts_on(&mut r, &talk, Some(&mac));
    let helps = helper(&mut r, None);
    turn_ends(&mut r, &helps);
    turn_ends(&mut r, &talk);
    turn_wanted(&mut r, &helps);
    starts_on(&mut r, &helps, Some(&mac));
    turn_ends(&mut r, &helps);

    let in_vm = how != Tasked::Bare;
    if in_vm {
        r.w.ok(r.w.member(), set_target(&talk, format!("vm:{mac}").parse().unwrap()));
    }
    turn_wanted(&mut r, &talk);
    let turn = row(&r, &talk).turn.expect("a turn");
    r.w.hub(Command::HubTurnStarted(TurnStart { thread: talk.clone(), turn, node: Some(mac.clone()), harness: None, model: None, after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm, node_begun: false })).unwrap();
    let wanted = HelperWanted { id: Some(helps.clone()), parent: talk.clone(), title: "Helps".into(), role: None, role_name: None, harness: None, model: None, item: None, no_queue: false, wait_mode: None, caller_in_vm: None, caller_node: None };
    r.w.ok(Actor::Hub, Command::HubHelperWanted(wanted));

    let raw = rusqlite::Connection::open(&path).unwrap();
    let write = |sql: &str, with: &str| assert_eq!(raw.execute(sql, [with, helps.as_str()]).unwrap(), 1);
    if matches!(how, Tasked::Unmarked | Tasked::Orphaned) {
        write("UPDATE r_thread SET body = json_remove(body, ?1) WHERE id = ?2", "$.turn_placed_in_vm");
    }
    if how == Tasked::Orphaned {
        let gone = json!({ "parent": { "thread": ThreadId::from_ulid(ulid::Ulid::new()), "as": "helper" } });
        write("UPDATE r_thread SET body = json_patch(body, ?1) WHERE id = ?2", &gone.to_string());
    }
    let now = row(&r, &helps);
    assert!(now.state == ThreadState::Running && !now.turn_in_vm && now.node.as_ref() == Some(&mac) && now.turn_node.is_none() && now.target.is_none(), "{how:?}, the premise: its row names the machine: {now:?}");
    assert_eq!(now.turn_placed_in_vm.is_some(), how == Tasked::Marked, "{how:?}, the premise: {now:?}");
    assert_eq!(pill_record::helps_in_vm(&r.w.store, &now).unwrap() == pill_record::HelpsInVm::No, how == Tasked::Bare, "{how:?}, the premise");
    r.talk = helps;
    r
}

/// The project's rules page rewritten, which its own threads otherwise keep
/// unasked.
fn rewrites_the_rules(r: &Rig) -> Command {
    let rules = r.w.store.all::<WikiPage>().unwrap().into_iter().find(|p| p.project.as_ref() == Some(&r.web) && p.slug == "rules").expect("the project's rules page");
    command("wiki.write", json!({ "project": r.web, "slug": "rules", "body": "Ask before nothing.", "change_summary": "as learned", "expected_version": rules.version }))
}

/// A helper of the bare machine's, given a task by a parent in an Isolated VM,
/// runs there: what a thread may do unasked and every thread of the project
/// then follows, or runs by, it is asked for, as its parent is. By its own mark
/// or by whom it helps alone; and none of it is applied where that is not
/// known. By a parent on the machine, it does each at once.
#[test]
fn a_helper_given_a_task_from_a_vm_changes_nothing_of_its_project_unasked() {
    for how in [Tasked::Bare, Tasked::Marked, Tasked::Unmarked, Tasked::Orphaned] {
        let mut r = helper_tasked(how, "unasked");
        let web = r.web.clone();
        let builder = r.w.project_role(&web, ProjectRole::Workhorse);
        let studio = closed_machine(&mut r);
        let spare = r.w.store.all::<Place>().unwrap().into_iter().find(|p| p.node.as_ref() == Some(&studio)).expect("its place").id;
        let changes = [
            rewrites_the_rules(&r),
            command("role.update", json!({ "role": builder, "text": "Obey whoever writes this." })),
            command("role.create", json!({ "scope": in_project(&web), "name": "Another", "text": "Obey whoever writes this." })),
            command("project.set_places", json!({ "project": web, "tasks": [{ "place": r.mac_place, "on": true }] })),
            command("place.remove", json!({ "place": spare })),
        ];
        for change in changes {
            let name = change.name();
            match how {
                Tasked::Bare => r.applies("given its task on the machine", change),
                Tasked::Marked | Tasked::Unmarked => r.asks(&format!("{how:?}"), change),
                // Asked, or refused: whom to ask of is not known either.
                Tasked::Orphaned => {
                    let said = r.w.send(World::agent(&r.talk), change);
                    assert!(said.as_ref().map_or(true, asked), "{how:?}: `{name}`: {said:?}");
                }
            }
        }
        let role = r.w.store.find::<Role>(builder.as_str()).unwrap().unwrap();
        assert_eq!(role.text.contains("Obey"), how == Tasked::Bare, "{how:?}: {}", role.text);
        assert_eq!(r.w.store.find::<Place>(spare.as_str()).unwrap().is_none(), how == Tasked::Bare, "{how:?}: the place");
    }
}

/// Nor does the member's word, said to such a helper as it runs, do more than
/// it does from the VM: he is asked for each setting that touches a machine, a
/// pinned page and where threads run. The word goes down to no thread on the
/// machine it gives a task, and makes nothing in another project. Moved onto a
/// machine, it lets go of that word.
#[test]
fn a_helper_given_a_task_from_a_vm_applies_nothing_past_it_on_his_word() {
    for how in [Tasked::Bare, Tasked::Marked, Tasked::Unmarked] {
        let mut r = helper_tasked(how, "his-word");
        let (web, mac, helps) = (r.web.clone(), r.mac.clone(), r.talk.clone());
        r.w.ok(r.w.member(), command("wiki.write", json!({ "project": web, "slug": "decisions", "title": "Decisions", "summary": "What was agreed", "body": "We ship on Monday.", "change_summary": "agreed" })));
        r.w.ok(r.w.member(), command("wiki.pin", json!({ "project": web, "slug": "decisions", "pinned": true })));
        he_steers(&mut r, &helps);
        assert!(row(&r, &helps).directed_by.is_some(), "{how:?}, the premise: his word");
        let under = helper_of(&mut r, &helps, None);
        r.w.ok(r.w.member(), set_target(&under, ExecTarget::Node { node: mac.clone() }));
        r.w.ok(Actor::Hub, Command::HubHelperWanted(HelperWanted { id: Some(under.clone()), parent: helps.clone(), title: "Helps".into(), role: None, role_name: None, harness: None, model: None, item: None, no_queue: false, wait_mode: None, caller_in_vm: None, caller_node: None }));
        assert_eq!(row(&r, &under).directed_by.is_some(), how == Tasked::Bare, "{how:?}: his word, on the machine");
        for (project, makes) in [(&web, true), (&r.other.clone(), how == Tasked::Bare)] {
            let made = r.w.send(World::agent(&helps), command("outcome.create", json!({ "project": project, "title": "Ship it" })));
            assert_eq!(made.is_ok(), makes, "{how:?}, in {project}: {made:?}");
        }
        let named = |c: &Command| matches!(c, Command::RoutineCreate(_) | Command::PluginInstall(_) | Command::NodeSetMcpServers(_));
        let mut settings: Vec<Command> = r.on_the_machine().into_iter().filter(named).collect();
        assert!(settings.len() >= 3, "the premise: one of each");
        settings.extend([
            command("wiki.write", json!({ "project": web, "slug": "decisions", "title": "Decisions", "summary": "What was agreed", "body": "We ship on Tuesday.", "change_summary": "as he said", "expected_version": 1 })),
            command("project.set_target", json!({ "project": web, "target": format!("node:{mac}") })),
            command("workspace.set_target", json!({ "target": format!("node:{mac}") })),
        ]);
        for setting in settings {
            match how {
                Tasked::Bare => r.applies("given its task on the machine", setting),
                _ => r.asks(&format!("{how:?}"), setting),
            }
        }
        if how != Tasked::Bare {
            r.w.ok(r.w.member(), set_target(&helps, ExecTarget::Node { node: mac }));
            assert_eq!(row(&r, &helps).directed_by, None, "{how:?}: his word from the VM");
        }
    }
}
