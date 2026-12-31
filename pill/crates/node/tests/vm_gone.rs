//! Review 2 P1 (#56660): an isolated thread's agent runs in the thread's VM and
//! stays up between turns, so one whose VM was stopped would be given the next
//! turn. No process of a VM that is gone takes one, nor does one of the machine's
//! take an isolated turn. And the thread's shell outlives its VM, and fails
//! without one: a harness whose shell is missing takes the machine's own.
//!
//! In-process: a node of its own over a stand-in VM, whose guest is this machine,
//! and a stand-in Claude Code that writes down which process of it took each
//! message. A process of its own: it sets `HOME`, `PATH` and the engine's Claude.
#![cfg(unix)]

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::{alive, free_port, write_executable};
use pill_node::engine::{Engine, Options};
use pill_node::node::{Config, Node, Shared};
use pill_node::sessions::Sessions;
use pill_node::store::Store;
use pill_node::vm::mock::MockDriver;
use pill_node::vm::{VmManager, config::SystemClock, exec, image};
use pill_proto::transcript::MessageFrom;
use pill_proto::vm::{Isolation, VmSettings};
use pill_proto::wire::{AskBefore, CreateThread, HubFrame, IdlePriority, KeepWarm, Settings, StartTurn, ThreadOrder, TurnMessage};
use pill_proto::{IdGen, MemberId, ThreadId};

const SOON: Duration = Duration::from_secs(30);

/// Answers as Claude Code does and stays up; each message it takes is a line
/// `<its process> <its VM>` of `log`. One on the machine leaves a `sleep` running
/// behind it, a line `<its process> <the sleep's>` of `log` with `.left` after it.
fn stand_in_claude(dir: &Path, log: &Path) -> PathBuf {
    let exe = dir.join("claude");
    let script = format!(
        r#"#!/bin/sh
case "$1" in --version) echo '2.1.355 (Claude Code)'; exit 0 ;; esac
if [ -z "$PILL_VM" ]; then
  sleep 600 </dev/null >/dev/null 2>&1 &
  echo "$$ $!" >> '{0}.left'
fi
while read -r line; do
  case "$line" in
    *'"request_id":"zeron_initialize"'*)
      printf '%s\n' '{{"type":"control_response","response":{{"subtype":"success","request_id":"zeron_initialize","response":{{}}}}}}' ;;
    *'"type":"user"'*)
      echo "$$ ${{PILL_VM:-none}}" >> '{0}'
      printf '%s\n' '{{"type":"system","subtype":"init","model":"a-model","tools":[],"cwd":"/","session_id":"sess-one"}}'
      printf '%s\n' '{{"type":"result","subtype":"success","result":"Done.","usage":{{"input_tokens":1,"output_tokens":1}},"session_id":"sess-one"}}' ;;
  esac
done
"#,
        log.display()
    );
    write_executable(&exe, script);
    exe
}

fn install_image(data: &Path) {
    let built = data.join("built");
    std::fs::create_dir_all(&built).unwrap();
    std::fs::write(built.join("vmlinux"), b"kernel").unwrap();
    std::fs::write(built.join("rootfs.img"), b"rootfs").unwrap();
    // What an Intel Mac boots: a bzImage by its header.
    let mut bzimage = vec![0u8; 0x400];
    bzimage[0x202..0x206].copy_from_slice(b"HdrS");
    std::fs::write(built.join("bzImage"), &bzimage).unwrap();
    let sum = |name: &str| image::sha256_of(&built.join(name)).unwrap();
    let mut manifest = serde_json::json!({ "version": "t1", "kernel_sha256": sum("vmlinux"), "rootfs_sha256": sum("rootfs.img"), "arch": image::this_arch(), "cmdline": "console=hvc0", "harnesses": ["claude", "codex"] });
    if image::this_arch() == "x86_64" {
        manifest["bzimage_sha256"] = sum("bzImage").into();
    }
    std::fs::write(built.join("manifest.json"), manifest.to_string()).unwrap();
    image::install(data, &built).unwrap();
}

struct World {
    node: Arc<Node>,
    thread: ThreadId,
    member: MemberId,
    chat: String,
    log: PathBuf,
    turns: std::cell::Cell<usize>,
}

impl World {
    /// Runs a turn to its end: the process that took it, and that process's VM.
    async fn turn(&self, isolated: bool) -> (u32, String) {
        let n = self.turns.get() + 1;
        self.turns.set(n);
        let id = format!("turn-{n}");
        let frame = HubFrame::StartTurn(StartTurn {
            id: id.clone(),
            thread: self.thread.clone(),
            message: TurnMessage { id: format!("message-{n}"), from: MessageFrom::Member { member: self.member.clone() }, text: format!("turn {n}"), attachments: Vec::new(), mentions: Vec::new(), context: None, attachment_notes: None, files: Vec::new(), staged: Vec::new(), via: None, in_app: false, via_from: None, sender_name: None, attached: None, silent: false },
            opening: None,
            turn_rules: Vec::new(),
            harness: None,
            model: None,
            token: "a-token-for-the-test".into(),
            quiet_after_ms: None,
            isolated: isolated.then(|| Isolation { key: self.thread.to_string(), compartment: None, label: "a test".into(), network: None }),
            fork: None,
            auth: None,
            api_models: Vec::new(),
            effort: None,
            model_options: serde_json::Map::new(),
            ask_before: None,
            reads_only: None,
            project: None,
            keep_warm: KeepWarm::Primary,
            idle_priority: IdlePriority::Normal,
            skills: Vec::new(),
            mcp_servers: Vec::new(),
            host_access: false,
            slot_id: None,
            generation: None,
            handoff: None,
            fresh_session: false,
            rotation_brief: None,
            rotation_kind: None,
            folder_threads: None,
            compact: None,
        });
        apply(&self.node, frame, &id).await;
        let took = |n: usize| std::fs::read_to_string(&self.log).unwrap_or_default().lines().nth(n - 1).map(str::to_owned);
        let by = Instant::now() + SOON;
        while took(n).is_none() || self.node.engine.turn_running(&self.chat) {
            assert!(Instant::now() < by, "{id} never ended; taken so far:\n{}", std::fs::read_to_string(&self.log).unwrap_or_default());
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let line = took(n).unwrap();
        let (pid, vm) = line.split_once(' ').unwrap();
        (pid.parse().unwrap(), vm.to_owned())
    }

    /// What process `pid`, on the machine, left running behind it.
    fn left_by(&self, pid: u32) -> u32 {
        let left = std::fs::read_to_string(format!("{}.left", self.log.display())).unwrap();
        left.lines().find_map(|line| line.strip_prefix(&format!("{pid} "))).expect("it left one").parse().unwrap()
    }

    /// The hub ends what the thread left on the machine alone.
    async fn end_on_the_machine(&self, n: u32) {
        let id = pill_proto::wire::host_end_id(&self.thread, n);
        apply(&self.node, HubFrame::EndThread(ThreadOrder { id: id.clone(), thread: self.thread.clone() }), &id).await;
    }

    fn shell(&self) -> PathBuf {
        self.node.shared.vm.data().join("vm").join("shims").join(self.thread.as_str()).join("bash")
    }

    /// What the thread's shell says of a command, and whether it did it.
    async fn ask_shell(&self) -> (bool, String) {
        let out = tokio::process::Command::new(self.shell()).args(["-c", "echo it ran"]).stdin(std::process::Stdio::null()).output().await.expect("the shell is there to start");
        (out.status.success(), String::from_utf8_lossy(&out.stdout).into_owned())
    }
}

/// Whether process `pid` goes, soon: the guest ends its own a moment after the
/// run it was for.
async fn gone(pid: u32) -> bool {
    let by = Instant::now() + SOON;
    while alive(pid) && Instant::now() < by {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    !alive(pid)
}

/// Apply an order as the hub's, and say whether the node did it.
async fn apply(node: &Arc<Node>, frame: HubFrame, id: &str) {
    let raw = serde_json::to_string(&frame).unwrap();
    pill_node::drive::apply(node, frame, raw).await;
    let done = node.store().done(id).unwrap();
    assert!(matches!(done, Some((true, _))), "the order {id} was not done: {done:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn no_process_of_a_vm_that_is_gone_takes_a_turn_and_its_shell_never_goes_missing() {
    let root = std::fs::canonicalize(std::env::temp_dir()).unwrap().join(format!("pvg-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]));
    let (data, home) = (root.join("data"), root.join("home"));
    for dir in [&data, &home] {
        std::fs::create_dir_all(dir).unwrap();
    }
    let log = root.join("took.log");
    // The machine's own, and the guest's: a stand-in guest is this machine.
    let machines = root.join("machines");
    std::fs::create_dir_all(&machines).unwrap();
    stand_in_claude(&root, &log);
    // Its account, for the VM's proxy: it is never called.
    std::fs::create_dir_all(home.join(".claude")).unwrap();
    std::fs::write(home.join(".claude/.credentials.json"), r#"{"claudeAiOauth":{"accessToken":"a-stand-in","refreshToken":""}}"#).unwrap();
    // SAFETY: this test binary runs this one test, before anything reads them.
    unsafe {
        std::env::set_var("HOME", &home);
        std::env::set_var(pill_node::harness_tools::REAL_HOME, &home);
        std::env::set_var("CLAUDE_CODE_EXECUTABLE", stand_in_claude(&machines, &log));
        // The guest finds its own there.
        std::env::set_var("PATH", std::env::join_paths(std::iter::once(root.clone()).chain(std::env::split_paths(&std::env::var_os("PATH").unwrap()))).unwrap());
    }
    install_image(&data);
    exec::write_launchers(&data.join("engine").join("vm-launch"), Path::new(env!("CARGO_BIN_EXE_pill-node"))).unwrap();

    let store = Store::open(&data.join("node.sqlite3")).unwrap();
    let port = free_port();
    let config = Config {
        data: data.clone(),
        hub: "ws://127.0.0.1:9".into(),
        key: "a-key".into(),
        node: None,
        engine_port: Some(port),
        engine_feed: "http://127.0.0.1:9".into(),
        heartbeat_ms: 15_000,
        key_file: None,
        stop_grace: Duration::from_secs(1),
        run_taken: Duration::from_secs(5),
        join: None,
    };
    let mut shared = Shared::open(config, store, Settings::default()).unwrap();
    let vm = VmManager::new(&data, Arc::new(MockDriver::new()), Arc::new(SystemClock), PathBuf::from(env!("CARGO_BIN_EXE_pill-node")));
    vm.set_overlay_formatter(None);
    vm.probe().await;
    vm.run().unwrap();
    shared.vm = vm.clone();
    let shared = Arc::new(shared);
    let options = Options { data_dir: data.join("engine"), port: Some(port), feed: "http://127.0.0.1:9".into(), forget: Vec::new() };
    let engine = Engine::start(options, shared.clone(), shared.clone()).await.unwrap();
    let node = Arc::new(Node::new(shared, engine, Sessions::open(&data).unwrap()));

    let mut ids = IdGen::new();
    let (thread, member): (ThreadId, MemberId) = (ids.id(1), ids.id(2));
    let create = CreateThread { id: "create".into(), thread: thread.clone(), title: "A thread".into(), harness: "claude-code".into(), model: None, folder: None, ask_before: AskBefore::Nothing, worktree: false, reads_only: false, moved: false, base: 0, folder_threads: Vec::new() };
    apply(&node, HubFrame::CreateThread(create), "create").await;
    let chat = node.store().thread(&thread).unwrap().expect("the thread's row").chat;
    let w = World { node, thread, member, chat, log, turns: 0.into() };
    let key = w.thread.as_str();

    // On the machine, then in a VM: the process from before ends.
    let (on_the_machine, none) = w.turn(false).await;
    assert_eq!(none, "none");
    let left = w.left_by(on_the_machine);
    assert!(alive(left), "the premise: something of it goes on in the background");
    let (first, its_vm) = w.turn(true).await;
    assert_eq!(Some(&its_vm), vm.id_for(key).as_ref());
    assert!(first != on_the_machine && gone(on_the_machine).await, "a process of the machine's took an isolated turn");
    assert!(gone(left).await, "what it left running goes on, on the machine, in the folder the guest writes");
    // Nothing of it is on the machine: an end of what is there leaves its VM, and
    // what runs in it.
    w.end_on_the_machine(1).await;
    assert_eq!(Some(&its_vm), vm.id_for(key).as_ref(), "its VM went with an end of what is on the machine");
    // One stays up from turn to turn, or nothing here shows anything.
    assert_eq!(w.turn(true).await, (first, its_vm.clone()));
    assert_eq!(w.ask_shell().await, (true, "it ran\n".into()));

    let mut last = first;
    for off in [false, true] {
        // Between two turns: stopped, or Isolated VMs off and on again.
        if off {
            vm.configure(VmSettings { enabled: false, ..vm.settings() }).await.unwrap();
        } else {
            assert!(vm.stop(&vm.id_for(key).unwrap()).await.unwrap());
        }
        assert_eq!(vm.id_for(key), None);
        assert!(alive(last), "the agent is still up, as the VM's stop leaves it");
        // What it would run a command by: there, and no command runs.
        assert_eq!(w.ask_shell().await, (false, String::new()), "off: {off}");
        if off {
            vm.configure(VmSettings { enabled: true, ..vm.settings() }).await.unwrap();
        }
        let (now, its_vm) = w.turn(true).await;
        assert!(now != last && gone(last).await, "the process of a VM that is gone took a turn (off: {off})");
        assert_eq!(Some(&its_vm), vm.id_for(key).as_ref());
        assert_eq!(w.ask_shell().await, (true, "it ran\n".into()), "in the VM it has now");
        last = now;
    }

    // Out of its VM: on the machine again, and no shell of a VM is left.
    let (out, none) = w.turn(false).await;
    assert_eq!(none, "none");
    assert!(out != last && gone(last).await);
    assert!(!w.shell().exists());

    // Its move into a VM failed part-way: it has one, and its harness is up on the
    // machine yet. The hub's end of what is there ends that, and not the VM.
    let left = w.left_by(out);
    vm.keep_in(key).unwrap();
    let folder = w.node.store().thread(&w.thread).unwrap().unwrap().folder;
    let given = vm.assign(&Isolation { key: key.to_owned(), compartment: None, label: "a test".into(), network: None }, Path::new(&folder)).unwrap();
    assert!(alive(out) && alive(left), "the premise: up on the machine");
    w.end_on_the_machine(2).await;
    assert!(gone(out).await && gone(left).await, "still up on the machine");
    assert_eq!(vm.id_for(key), Some(given), "its VM is kept");

    // A machine with no harness of its own runs an isolated turn all the same,
    // and gets none for it, though it knows how to install one.
    std::fs::remove_file(machines.join("claude")).unwrap();
    let installs = root.join("installs.log");
    let installed = || std::fs::read_to_string(&installs).unwrap_or_default().lines().count();
    let run = format!("echo once >> '{}' && cp '{}' '{}'", installs.display(), root.join("claude").display(), machines.join("claude").display());
    let table = serde_json::from_value(serde_json::json!({
        "harness": "claude-code",
        "setup": { "command": "claude", "places": [machines], "version": ["--version"], "install": { "run": run, "timeout_s": 60 } },
    }))
    .unwrap();
    pill_node::drive::keep_settings_in(&w.node.shared, Settings { id: "settings".into(), harnesses: vec![table], ..Settings::default() }).unwrap();
    let (_, its_vm) = w.turn(true).await;
    assert_eq!(Some(&its_vm), vm.id_for(key).as_ref());
    assert!(installed() == 0 && !machines.join("claude").exists(), "a harness was installed for an isolated turn");
    // One that is not isolated needs it here, and installs it.
    assert_eq!(w.turn(false).await.1, "none");
    assert_eq!(installed(), 1);

    w.node.engine.shutdown().await;
    for line in std::fs::read_to_string(format!("{}.left", w.log.display())).unwrap().lines() {
        let _ = std::process::Command::new("kill").arg(line.split_once(' ').unwrap().1).stderr(std::process::Stdio::null()).status();
    }
    let _ = std::fs::remove_dir_all(&root);
}
