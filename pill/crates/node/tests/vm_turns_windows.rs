//! An isolated thread's turns on Windows, whole: a real node on a real
//! hypervisor takes them from a stand-in hub, while everything that could
//! take the thread's VM away does so at the worst moment. What it shows is
//! that the machine's own `claude` never runs for such a thread.
//!
//! That `claude` is this program by another name ([`the_machines_claude`]): it
//! answers as Claude Code does, stays up between turns, and writes down each
//! start and each message with the thread it was for. The guest's is a script
//! that does the same in the thread's folder.
//!
//! Needs `PILL_TEST_VM_IMAGE` (a folder with a guest image: one whose manifest
//! names `claude` among its `harnesses`, or one that names none, where the
//! test is that nothing is any different for other threads, and then that the
//! node fetches the real harnesses and runs them in the VM, on a machine that has
//! none, against a stand-in model: Claude Code and Codex in `fetched`, every other
//! one Pill ships in `fetched-others`) and a machine that can run a VM, with
//! the VM's helpers beside the node; without the first it does nothing.
//! `PILL_NODE_BIN` names the node to run.
//!
//! No test harness of its own (`harness = false`): it has to be a program.

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
mod common;
#[cfg(windows)]
#[path = "common/stand_in_model.rs"]
mod stand_in_model;

#[cfg(windows)]
fn main() {
    if std::env::current_exe().ok().is_some_and(|me| me.file_stem().is_some_and(|name| name == "claude")) {
        return windows::the_machines_claude();
    }
    // Asked for its tests by a runner: it is one, and lists none.
    if std::env::args().any(|arg| arg == "--list") {
        return;
    }
    let Some(image) = std::env::var_os("PILL_TEST_VM_IMAGE").map(std::path::PathBuf::from) else {
        println!("skipped: PILL_TEST_VM_IMAGE names no guest image");
        return;
    };
    // Each part is a run of this program with a node of its own, so that one
    // that fails hides nothing of the others.
    if let Some(part) = std::env::args().nth(1) {
        return tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap().block_on(windows::part(&part, image));
    }
    let mut failed = Vec::new();
    for part in windows::parts(&image) {
        println!("== {part}");
        let ran = std::process::Command::new(std::env::current_exe().unwrap()).arg(part).status().unwrap();
        println!("== {part}: {}", if ran.success() { "ok" } else { "FAILED" });
        if !ran.success() {
            failed.push(*part);
        }
    }
    assert!(failed.is_empty(), "failed: {failed:?}");
}

#[cfg(windows)]
mod windows {
    use std::io::{BufRead, Write};
    use std::panic::AssertUnwindSafe;
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};

    use futures::FutureExt;
    use pill_node::vm::sockets::Sockets;
    use pill_node::vm::{exec, image, paths};
    use pill_proto::sandbox_jobs::sh_quote;
    use pill_proto::vm::{Isolation, VmSettings, exec::Request};
    use pill_proto::wire::{HarnessSettings, HubFrame, Settings, StagedAttachment, TurnOutcome, VmStopOrder};
    use pill_proto::{IdGen, ThreadId};

    use super::common::{Hub, NodeProcess, Scratch, free_port};
    use super::stand_in_model::Model;

    const SOON: Duration = Duration::from_secs(90);

    /// The heartbeat a node has outside a test. The tests' own gives the hub up
    /// after 2.9 s of silence, which this machine keeps while real harnesses are
    /// unpacked and read through.
    const AS_SHIPPED: (&str, &str) = ("PILL_HEARTBEAT_MS", "15000");

    /// Claude Code as far as the engine needs it, on the machine: writes down
    /// that it ran and for which thread, beside itself.
    pub fn the_machines_claude() {
        let log = std::env::current_exe().unwrap().with_file_name("ran.log");
        let thread = std::env::var("PILL_THREAD").unwrap_or_default();
        let note = |what: &str| {
            let mut log = std::fs::OpenOptions::new().create(true).append(true).open(&log).unwrap();
            log.write_all(format!("{what} {thread}\n").as_bytes()).unwrap();
        };
        if std::env::args().nth(1).as_deref() == Some("--version") {
            println!("2.1.355 (Claude Code)");
            return;
        }
        note("start");
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            if line.contains(r#""request_id":"zeron_initialize""#) {
                println!(r#"{{"type":"control_response","response":{{"subtype":"success","request_id":"zeron_initialize","response":{{}}}}}}"#);
            } else if line.contains(r#""type":"user""#) {
                note("message");
                println!(r#"{{"type":"system","subtype":"init","model":"a-model","tools":[],"cwd":"C:\\","session_id":"sess-machine"}}"#);
                println!(r#"{{"type":"result","subtype":"success","result":"From the machine.","usage":{{"input_tokens":1,"output_tokens":1}},"session_id":"sess-machine"}}"#);
            }
            std::io::stdout().flush().unwrap();
        }
    }

    /// The same in the guest: each start is a line of `ran-in-guest`; with a
    /// file `hold` in the folder it says it began (`began`) and answers
    /// nothing.
    const THE_GUESTS: &str = r#"mkdir -p ~/.local/bin && cat > ~/.local/bin/claude <<'EOF' && chmod +x ~/.local/bin/claude
#!/bin/bash
if [ "$1" = --version ]; then echo '2.1.355 (Claude Code)'; exit 0; fi
echo start >> ran-in-guest
if [ -e hold ]; then echo began > began; exec sleep 600; fi
while read -r line; do
  case "$line" in
    *'"request_id":"zeron_initialize"'*) echo '{"type":"control_response","response":{"subtype":"success","request_id":"zeron_initialize","response":{}}}' ;;
    *'"type":"user"'*)
      echo '{"type":"system","subtype":"init","model":"a-model","tools":[],"cwd":"/","session_id":"sess-guest"}'
      echo '{"type":"result","subtype":"success","result":"From the guest.","usage":{"input_tokens":1,"output_tokens":1},"session_id":"sess-guest"}' ;;
  esac
done
EOF
"#;

    struct World {
        hub: Hub,
        node: NodeProcess,
        /// The node's `%LOCALAPPDATA%`.
        local: PathBuf,
        ran: PathBuf,
        /// The machine's `claude`.
        claude: String,
        tables: Vec<HarnessSettings>,
        /// Where models are asked: nowhere, or the stand-in ([`Model`]).
        address: String,
        asked: std::cell::Cell<i64>,
    }

    impl World {
        /// What the machine's `claude` did for `thread`, as it wrote it down.
        fn on_the_machine(&self, thread: &ThreadId) -> Vec<String> {
            let ran = std::fs::read_to_string(&self.ran).unwrap_or_default();
            ran.lines().filter_map(|line| line.strip_suffix(thread.as_str())).map(|what| what.trim().to_owned()).collect()
        }

        fn folder(&self, thread: &ThreadId) -> PathBuf {
            self.node.data.join("threads").join(thread.as_str())
        }

        /// Where the node has its VMs' sockets.
        fn sockets(&self) -> Sockets {
            Sockets::beside(&self.node.data, Some(&self.local))
        }

        /// The one VM there is, by its folder and what the node keeps of it.
        fn vm(&self) -> Option<String> {
            let mut all: Vec<String> = std::fs::read_dir(image::instances_dir(&self.node.data)).ok()?.flatten().map(|dir| dir.file_name().to_string_lossy().into_owned()).filter(|id| image::meta_path(&self.node.data, id).exists()).collect();
            assert!(all.len() < 2, "{all:?}");
            all.pop()
        }

        fn next(&self) -> i64 {
            self.asked.set(self.asked.get() + 1);
            self.asked.get()
        }

        /// A turn's frame; `isolated` or not, waiting on a file of the hub's or
        /// not.
        fn turn(&self, thread: &ThreadId, isolated: bool, file: Option<StagedAttachment>) -> (String, HubFrame) {
            let (id, frame) = self.hub.turn_frame(thread, "Say where you run.", None);
            let HubFrame::StartTurn(mut turn) = frame else { panic!("a turn") };
            turn.isolated = isolated.then(|| Isolation { key: thread.to_string(), compartment: None, label: "a test".into(), network: None });
            turn.auth = Some(pill_proto::wire::TurnAuth::Api);
            turn.message.staged = file.into_iter().collect();
            (id, HubFrame::StartTurn(turn))
        }

        /// Whether the turn `id`, one of `thread`'s, came to its end: what of
        /// (or why it never began).
        async fn end_of(&self, id: &str, thread: &ThreadId, ended: usize) -> Result<TurnOutcome, String> {
            self.hub
                .wait(&format!("the end of {id}"), SOON * 2, |seen| match seen.applied.get(id) {
                    Some(applied) if !applied.ok => Some(Err(applied.error.clone().unwrap_or_default())),
                    _ => seen.ended(thread).get(ended).map(|outcome| Ok(*outcome)),
                })
                .await
        }

        fn ended(&self, thread: &ThreadId) -> usize {
            self.hub.seen(|seen| seen.ended(thread).len())
        }

        async fn run(&self, thread: &ThreadId, isolated: bool) -> Result<TurnOutcome, String> {
            let ended = self.ended(thread);
            let (id, frame) = self.turn(thread, isolated, None);
            assert!(self.hub.send(&frame));
            self.end_of(&id, thread, ended).await
        }

        async fn set_vms(&self, enabled: bool) {
            let id = format!("settings-{}", self.next());
            let vm = VmSettings { enabled, ..VmSettings::default() };
            let settings = Settings { id: id.clone(), address: Some(self.address.clone()), harnesses: self.tables.clone(), vm: Some(vm), ..Settings::default() };
            let (since, frame) = (Instant::now(), HubFrame::Settings(settings));
            let mut hellos = self.hub.seen(|seen| seen.hellos.len());
            assert!(self.hub.send(&frame), "no node is connected to take {id}");
            // As the hub does: sent again to a node that says hello again.
            let applied = self
                .hub
                .wait(&format!("the answer to {id}"), Duration::from_secs(60), |seen| {
                    if seen.hellos.len() > hellos {
                        hellos = seen.hellos.len();
                        println!("{id} is sent again {:.1} s after it was: the node says hello again", since.elapsed().as_secs_f64());
                        self.hub.send(&frame);
                    }
                    seen.applied.get(&id).cloned()
                })
                .await;
            assert!(applied.ok, "{:?}", applied.error);
        }

        /// Takes the VM there is away: stopped by itself, or with every other
        /// as Isolated VMs are turned off.
        async fn take_away(&self, by_settings: bool) {
            let stopped = self.vm();
            if by_settings {
                self.set_vms(false).await;
            } else {
                let id = format!("stop-{}", self.next());
                let vm = stopped.clone().expect("a VM to stop");
                let applied = self.hub.order(&id, &HubFrame::VmStop(VmStopOrder { id: id.clone(), vm })).await;
                assert!(applied.ok, "{:?}", applied.error);
            }
            // (A turn under way may have been given another since.)
            assert!(self.vm().is_none() || self.vm() != stopped, "the VM is still there");
        }

        fn in_vm(&self, vm: &str, script: &str) -> String {
            let request = Request { vm: vm.into(), argv: vec!["/bin/bash".into(), "-c".into(), script.into()], cwd: String::new(), env: Default::default() };
            let (mut out, mut err) = (Vec::new(), Vec::new());
            let exit = exec::run(&self.sockets().exec(), &request, std::io::empty(), &mut out, &mut err).unwrap();
            assert_eq!(exit.shell_code(), 0, "{}", String::from_utf8_lossy(&err));
            String::from_utf8_lossy(&out).into_owned()
        }

        /// A VM for `thread` with the guest's `claude` in it. The turn that
        /// makes the VM finds none there, and ends so.
        async fn ready(&self, thread: &ThreadId) -> String {
            let without = self.run(thread, true).await;
            assert_ne!(without, Ok(TurnOutcome::Completed), "a guest with no claude in it");
            let vm = self.vm().expect("the turn's VM");
            self.in_vm(&vm, THE_GUESTS);
            vm
        }
    }

    fn file(at: i64) -> StagedAttachment {
        StagedAttachment {
            id: IdGen::new().id(1_900_000_000_000 + at),
            name: "a.txt".into(),
            mime: "text/plain".into(),
            sha256: "0".repeat(64),
            size: 3,
            hub_path: "/var/lib/pill-hub/uploads/00/a.txt".into(),
            preview_mime: None,
            preview_sha256: None,
            preview_size: None,
            preview_hub_path: None,
            native: false,
            native_is_preview: false,
            native_preview_max_bytes: None,
            original_by_path: false,
        }
    }

    /// The processor time `pill-vm-krun` has used, in seconds.
    fn helper_cpu() -> f64 {
        let asked = std::process::Command::new("powershell").args(["-NoProfile", "-Command", "[string]::Format([Globalization.CultureInfo]::InvariantCulture, '{0}', (Get-Process pill-vm-krun | Measure-Object CPU -Sum).Sum)"]).output().unwrap();
        String::from_utf8_lossy(&asked.stdout).trim().parse().unwrap_or(f64::NAN)
    }

    /// Every harness is on the machine, as far as the node can tell: a turn of
    /// one is refused for where it would run, never for want of it.
    const ON_THE_MACHINE: [&str; 5] = ["CLAUDE_CODE_EXECUTABLE", "OPENCODE_EXECUTABLE", "PI_EXECUTABLE", "ANTIGRAVITY_ACP_EXECUTABLE", "MUSE_EXECUTABLE"];

    /// What there is to test with `image`, by what it carries.
    pub fn parts(image: &Path) -> &'static [&'static str] {
        let manifest: serde_json::Value = serde_json::from_slice(&std::fs::read(image.join("manifest.json")).unwrap()).unwrap();
        match manifest.get("harnesses") {
            None => &["carries-nothing", "fetched", "fetched-others"],
            Some(carried) => {
                assert_eq!(*carried, serde_json::json!(["claude"]), "the image to test with");
                &["installed-later", "moved", "stopped", "turned-off", "started-again", "others"]
            }
        }
    }

    pub async fn part(part: &str, image: PathBuf) {
        // Short: a socket's path is held to 107 bytes.
        let root = paths::resolved(&std::env::temp_dir()).join(format!("pvt-{}", &uuid::Uuid::new_v4().simple().to_string()[..6]));
        std::fs::create_dir_all(&root).unwrap();
        let scratch = Scratch { dir: root };
        if part == "fetched" {
            return fetched(&scratch.dir, &image).await;
        }
        if part == "fetched-others" {
            return fetched_others(&scratch.dir, &image).await;
        }
        let mut w = World::new(&scratch.dir, (part != "installed-later").then_some(&*image)).await;
        match part {
            "installed-later" => w.installed_later(&image).await,
            "carries-nothing" => w.carries_nothing().await,
            "moved" => w.moved().await,
            "stopped" => w.taken_away(false).await,
            "turned-off" => w.taken_away(true).await,
            "started-again" => w.started_again().await,
            "others" => w.others().await,
            other => panic!("no part {other}"),
        }
        w.node.stop();
    }

    fn table(text: &str) -> HarnessSettings {
        let mut table: HarnessSettings = serde_json::from_str(text).unwrap();
        table.models.insert("default".into(), "a-model".into());
        table
    }

    /// What confines this user's VMs, by name: each one's AppContainer profile
    /// (its folder) and the ledger of what it was let at.
    fn confined() -> std::collections::BTreeSet<String> {
        let local = PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap());
        let names = |dir: PathBuf| std::fs::read_dir(dir).into_iter().flatten().flatten().map(|entry| entry.file_name().to_string_lossy().into_owned());
        names(local.join("Packages")).chain(names(local.join("pill-vm-krun").join("confine"))).filter(|name| name.starts_with("pill.vm.")).collect()
    }

    /// The image carries no harness and this machine has none (its `PATH` and
    /// home are the test's): the node fetches the makers' own, says so
    /// meanwhile, and runs them in the VM, without being started again.
    async fn fetched(root: &Path, built: &Path) {
        let data = root.join("node");
        std::fs::create_dir_all(&data).unwrap();
        image::install(&data, built).unwrap();
        let before = confined();
        let model = Model::start().await;
        let hub = Hub::start().await;
        let home = root.join("home");
        std::fs::create_dir_all(&home).unwrap();
        let (home, system) = (home.to_str().unwrap().to_owned(), format!("{}\\System32", std::env::var("SystemRoot").unwrap()));
        let node = NodeProcess::start(root, &hub.address(), free_port(), &[AS_SHIPPED, ("PILL_VM_AUTO_FETCH", "1"), ("USERPROFILE", &home), ("APPDATA", &home), ("LOCALAPPDATA", &home), ("PATH", &system)]);
        hub.hellos(1, SOON).await;
        let tables = vec![table(include_str!("../../../harnesses/claude-code.json")), table(include_str!("../../../harnesses/codex.json"))];
        let mut w = World { hub, node, local: PathBuf::from(&home), ran: root.join("ran.log"), claude: String::new(), tables, address: model.address.clone(), asked: 0.into() };
        assert!(!w.launchers().exists());
        let asked = Instant::now();
        w.set_vms(true).await;
        let thread = w.hub.create("Isolated", "claude-code").await;
        println!("while they are fetched: {:?}", w.run(&thread, true).await);
        let there = |name: &str| w.launchers().join(format!("{name}.exe")).is_file();
        while !(there("claude") && there("codex")) {
            assert!(asked.elapsed() < Duration::from_secs(1200), "not fetched:\n{}", std::fs::read_to_string(root.join("node.log")).unwrap_or_default().lines().rev().take(30).collect::<Vec<_>>().join("\n"));
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        println!("both fetched, checked and set up {:.0} s after Isolated VMs were turned on, with the node running", asked.elapsed().as_secs_f64());
        tokio::time::sleep(Duration::from_secs(2)).await;
        for name in ["claude", "codex"] {
            let known: exec::Launcher = serde_json::from_slice(&std::fs::read(w.launchers().join(format!("{name}.json"))).unwrap()).unwrap();
            assert_eq!(known, exec::Launcher::default(), "{name} is not on this machine");
        }
        // Nor is the hub told that it is, now that both are launched: it would
        // run its own jobs there and never have either installed.
        let here = w.hub.seen(|seen| seen.carries.last().map(|carries| carries.harnesses.iter().filter(|h| ["claude-code", "codex"].contains(&h.name.as_str())).map(|h| (h.name.clone(), h.installed)).collect::<Vec<_>>()));
        println!("the hub is told: {here:?}");
        assert!(here.is_some_and(|here| here.len() == 2 && here.iter().all(|(_, installed)| !installed)));
        let ordinary = w.hub.create("Ordinary", "claude-code").await;
        let came_to = w.run(&ordinary, false).await;
        assert_eq!(came_to, Ok(TurnOutcome::Completed), "there was none on the machine to run it: the node installs its own first");
        let thread = w.hub.create("Isolated", "claude-code").await;
        for turn in ["first (the VM boots)", "second"] {
            let from = model.asked();
            let file = model.arm();
            let since = Instant::now();
            let came_to = w.run(&thread, true).await;
            let took = since.elapsed();
            let asked = model.since(from);
            assert_eq!(came_to, Ok(TurnOutcome::Completed), "{asked:#?}");
            w.ran_in_the_guest(&thread, &file, &format!("claude-code, {turn} turn"), &asked);
            println!("claude-code: {turn} turn took {:.2} s", took.as_secs_f64());
        }
        let vm = w.vm().expect("its VM");
        w.deleted_on_the_machine(&vm, &thread);
        assert_eq!(w.in_vm(&vm, "touch /opt/pill/harness/x 2>/dev/null; echo x 2>/dev/null >> /opt/pill/harness/*/bin/claude; ls -d /opt/pill/harness/*/ | wc -l").trim(), "2", "no guest writes there");
        w.take_away(false).await;
        w.goes_on_in_a_new_vm(&thread, &model, "pill-claude-projects").await;
        let vm = w.vm().expect("its VM");
        // Codex has not been read in this VM: its first start is cold in the
        // guest (the machine may still hold the file in memory).
        for (program, how) in [("claude", "after its turn"), ("codex", "first in this VM")] {
            let timed = w.in_vm(&vm, &format!("for n in 1 2 3; do s=$(date +%s%N); /opt/pill/harness/{program}-*/bin/{program} --version; e=$(date +%s%N); echo \"$(( (e - s) / 1000000 )) ms\"; done"));
            println!("{program} --version three times, {how}: {}", timed.trim().replace('\n', " | "));
        }
        w.codex_by_its_launcher(&thread, &model, root).await;
        w.take_away(false).await;
        // A turn of Codex's through the node (its `app-server`).
        let codex = w.hub.create("Isolated", "codex").await;
        let (from, file) = (model.asked(), model.arm());
        let came_to = w.run(&codex, true).await;
        println!("a turn of codex's through the node: {came_to:?}");
        let asked = model.since(from);
        assert_eq!(came_to, Ok(TurnOutcome::Completed), "{asked:#?}");
        w.ran_in_the_guest(&codex, &file, "codex, a turn through the node", &asked);
        w.take_away(false).await;
        w.goes_on_in_a_new_vm(&codex, &model, "pill-codex-sessions").await;
        w.take_away(false).await;
        w.nothing_here(&thread, "fetched");
        // Started again, it finds them as they are: read through, not fetched.
        // With Isolated VMs off it reads nothing, and says all the same that this
        // machine can run one: else nobody could turn them on again.
        for off in [false, true] {
            if off {
                assert!(w.vm().is_some() && confined() != before, "a VM is up as they are turned off");
                let since = Instant::now();
                w.set_vms(false).await;
                println!("turned off in {:.1} s", since.elapsed().as_secs_f64());
                assert_eq!(w.vm(), None, "a VM is there with Isolated VMs off");
                assert_eq!(confined(), before, "what confined a VM is there with Isolated VMs off");
            }
            w.node.kill();
            let (hellos, since) = (w.hub.seen(|seen| seen.hellos.len()), Instant::now());
            w.node.start_again(&[AS_SHIPPED, ("PILL_VM_AUTO_FETCH", "0"), ("USERPROFILE", &home), ("APPDATA", &home), ("LOCALAPPDATA", &home), ("PATH", &system)]);
            w.hub.hellos(hellos + 1, SOON).await;
            let said = w.hub.seen(|seen| seen.hellos.last().unwrap().microvm.clone()).expect("what it says of its VM");
            println!("started again with Isolated VMs {}: at the hub after {:.1} s, available: {}, {:?}", if off { "off" } else { "on" }, since.elapsed().as_secs_f64(), said.available, said.reason);
            assert!(said.available, "{said:?}");
            assert_eq!(said.settings.enabled, !off);
            if off {
                let refused = w.run(&thread, true).await;
                assert!(refused.is_err(), "{refused:?}");
                // (The socket of the node that was ended may still lie there.)
                assert!(pill_node::vm::af_unix::connect(&w.sockets().exec()).await.is_err(), "it listens while they are off");
                let since = Instant::now();
                w.set_vms(true).await;
                println!("turned on again in {:.1} s", since.elapsed().as_secs_f64());
            }
            // Its first turn, never one after others refused: it kept its settings.
            // There is a `claude` on the machine by now: in the guest all the same.
            let (from, file) = (model.asked(), model.arm());
            assert_eq!(w.run(&thread, true).await, Ok(TurnOutcome::Completed), "after the node started again, off: {off}");
            w.ran_in_the_guest(&thread, &file, &format!("after the node started again, off: {off}"), &model.since(from));
        }
        for line in std::fs::read_to_string(root.join("node.log")).unwrap_or_default().lines().filter(|line| line.contains("is as pinned")) {
            println!("node.log: {line}");
        }
        w.node.stop();
    }

    /// Every harness Pill ships beside Claude Code and Codex, each its maker's own
    /// build that the node fetches: a turn runs whole in the VM, its command in the
    /// guest, asked for with the machine's key alone; the next goes on with its
    /// session in a VM just made. None of it is on the machine, before or after,
    /// and no other thread's run is started by a launcher. All are tried, whatever
    /// becomes of one. `PILL_TEST_HARNESSES` names those to try alone.
    async fn fetched_others(root: &Path, built: &Path) {
        let data = root.join("node");
        std::fs::create_dir_all(&data).unwrap();
        image::install(&data, built).unwrap();
        let (model, hub, home) = (Model::start().await, Hub::start().await, root.join("home"));
        std::fs::create_dir_all(&home).unwrap();
        let (home, system) = (home.to_str().unwrap().to_owned(), format!("{}\\System32", std::env::var("SystemRoot").unwrap()));
        let node = NodeProcess::start(root, &hub.address(), free_port(), &[AS_SHIPPED, ("PILL_VM_AUTO_FETCH", "1"), ("USERPROFILE", &home), ("APPDATA", &home), ("LOCALAPPDATA", &home), ("PATH", &system)]);
        hub.hellos(1, SOON).await;
        // As the hub sends it (`with_bodies`): marked to be written as it is.
        let body = serde_json::json!(format!("{}{}", pill_proto::wire::VERBATIM, include_str!("../../../harnesses/pi/pill.ts")));
        let pi = include_str!("../../../harnesses/pi.json").replace(r#""body_from": "pi/pill.ts""#, &format!(r#""body": {body}"#));
        // Each with its launchers, and where its sessions are kept as its VM stops.
        let all: [(&str, HarnessSettings, &[&str], &str); 5] = [
            ("opencode", table(include_str!("../../../harnesses/opencode.json")), &["opencode"], "pill-opencode-sessions"),
            ("pi", table(&pi), &["pi"], "pill-pi-sessions"),
            ("muse", table(include_str!("../../../harnesses/muse.json")), &["muse"], "pill-muse-sessions"),
            ("antigravity", table(include_str!("../../../harnesses/antigravity.json")), &["antigravity", "agy_acp_server"], "pill-antigravity-sessions"),
            ("codex-security", table(include_str!("../../../harnesses/codex-security.json")), &["codex-security"], "pill-codex-sessions"),
        ];
        let only = std::env::var("PILL_TEST_HARNESSES").unwrap_or_default();
        let tried: Vec<_> = all.into_iter().filter(|(name, ..)| only.is_empty() || only.split(',').any(|one| one == *name)).collect();
        let mut w = World { hub, node, local: PathBuf::from(&home), ran: root.join("ran.log"), claude: String::new(), tables: tried.iter().map(|(_, table, ..)| table.clone()).collect(), address: model.address.clone(), asked: 0.into() };
        let since = Instant::now();
        w.set_vms(true).await;
        let there = |name: &str| w.launchers().join(format!("{name}.exe")).is_file();
        let log = || std::fs::read_to_string(root.join("node.log")).unwrap_or_default();
        while !tried.iter().all(|(_, _, launchers, _)| launchers.iter().all(|name| there(name))) {
            assert!(since.elapsed() < Duration::from_secs(1800), "not fetched:\n{}", log().lines().rev().take(30).collect::<Vec<_>>().join("\n"));
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        println!("all fetched, checked and set up {:.0} s after Isolated VMs were turned on", since.elapsed().as_secs_f64());
        tokio::time::sleep(Duration::from_secs(2)).await;
        let mut failed = Vec::new();
        for (name, _, launchers, sessions) in &tried {
            assert!(launchers.iter().all(|launcher| !w.launchers().join(format!("{launcher}.json")).exists()), "{name}: its launcher names a program of the machine's");
            let thread = w.hub.create("Isolated", name).await;
            let from = model.asked();
            // One that panics (its turn never ends) hides nothing of the next.
            let went = AssertUnwindSafe(async {
                let (file, since) = (model.arm(), Instant::now());
                let came_to = w.run(&thread, true).await;
                println!("{name}: its first turn took {:.1} s: {came_to:?}, its command ran in the guest: {}", since.elapsed().as_secs_f64(), w.wrote(&thread, &file));
                if came_to != Ok(TurnOutcome::Completed) || !w.wrote(&thread, &file) {
                    return false;
                }
                World::asked_with_the_machines_key(name, &model.since(from));
                w.take_away(false).await;
                let kept = w.node.data.join("vm").join("sessions").join(thread.as_str()).join(sessions).is_dir();
                let from = model.asked();
                let came_to = w.run(&thread, true).await;
                let went_on = model.went_on(from);
                println!("{name}: its sessions were kept: {kept}; its next turn, in a VM just made: {came_to:?}, with the session it had: {went_on}");
                kept && came_to == Ok(TurnOutcome::Completed) && went_on
            })
            .catch_unwind()
            .await
            .unwrap_or(false);
            let asked = model.since(from);
            w.nothing_here(&thread, name);
            if !went {
                println!("{name}: what the model was asked: {asked:#?}\n{name}: node.log:\n{}", log().lines().rev().take(40).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("\n"));
                failed.push(*name);
            }
            if w.vm().is_some() {
                w.take_away(false).await;
            }
        }
        w.node.stop();
        assert!(failed.is_empty(), "failed: {failed:?}");
    }

    /// A Codex in the guest that makes so many pictures (`pictures=<n>`), and keeps and
    /// says each as Codex 0.180.0 does. That one draws on a ChatGPT sign-in alone, and
    /// so for no stand-in model of a test's.
    const DRAWS: &str = r#"#!/bin/sh
for said in "$@"; do case "$said" in pictures=*) pictures="${said#pictures=}";; esac; done
folder="$CODEX_HOME/generated_images/019a9f3c-1d2e-7f40-8a5b-6c7d8e9f0a1b"
mkdir -p "$folder" || exit 1
n=0
while [ "$n" -lt "$pictures" ]; do
  at="$folder/call_1_$n.png"
  echo iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg== | base64 -d > "$at" || exit 1
  printf '{"method":"item/completed","params":{"item":{"type":"imageGeneration","id":"call_1_%s","status":"completed","result":"","failure":null,"savedPath":"%s"}}}\n' "$n" "$at"
  n=$((n + 1))
done
cat > /dev/null
"#;

    /// The pictures `command`, a Codex in the guest ([`DRAWS`]), makes come out of it:
    /// each is said to be in the run's own home (`own`), and the engine takes it from
    /// there as soon as it is told.
    async fn codex_draws(mut command: tokio::process::Command, own: &Path, uploads: &Path, pictures: usize) {
        use tokio::io::AsyncBufReadExt;
        let uploads = zeron_engine::uploads::Uploads::from_root(uploads);
        let mut child = command.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().unwrap();
        let input = child.stdin.take();
        let mut lines = tokio::io::BufReader::new(child.stdout.take().unwrap()).lines();
        let mut taken = Vec::new();
        let said = tokio::time::timeout(SOON, async {
            while taken.len() < pictures {
                let line = lines.next_line().await.unwrap()?;
                let said: serde_json::Value = serde_json::from_str(&line).unwrap();
                let at = said["params"]["item"]["savedPath"].as_str().map(PathBuf::from);
                let (uploads, own, key) = (uploads.clone(), own.to_path_buf(), format!("{pictures} {}", taken.len()));
                taken.push(tokio::task::spawn_blocking(move || (uploads.import_own_generated_image("a-chat", at.as_deref().unwrap_or(Path::new("")), &own, &key).map(|image| image.mime_type).map_err(|err| err.to_string()), at)));
            }
            Some(())
        })
        .await;
        drop((input, lines));
        let out = tokio::time::timeout(SOON, child.wait_with_output()).await.expect("it ends with its input").unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert_eq!(said, Ok(Some(())), "every picture was said: {err}");
        let mut came = 0;
        for taken in taken {
            let (image, at) = taken.await.unwrap();
            println!("a picture of codex's: {image:?}, from {at:?}");
            came += usize::from(image.as_deref() == Ok("image/png"));
        }
        println!("codex's pictures: {came} of {pictures} came out of the guest");
        assert_eq!(came, pictures, "{err}");
    }

    impl World {
        /// What the stand-in model had the agent of `thread` run was run in the
        /// guest (it wrote `file`), and the model was asked with the machine's key alone.
        fn ran_in_the_guest(&self, thread: &ThreadId, file: &str, what: &str, asked: &[String]) {
            assert!(self.wrote(thread, file), "{what}: its command in the guest: {asked:#?}");
            Self::asked_with_the_machines_key(what, asked);
        }

        /// The VM of `thread` was taken away: its agent's next turn, in another,
        /// goes on with the session it had. (The model says one word a turn, so
        /// that it was sent any before is that.)
        async fn goes_on_in_a_new_vm(&self, thread: &ThreadId, model: &Model, sessions: &str) {
            assert_eq!(self.vm(), None);
            let kept = self.node.data.join("vm").join("sessions").join(thread.as_str());
            assert!(kept.join(sessions).is_dir(), "its sessions were not kept: {}", kept.display());
            // Whom they let in: said here, and judged by who runs this, so that
            // the rest is seen too. The VM that ended is nobody any more, and
            // named by its SID alone.
            let icacls = std::process::Command::new("icacls").arg(&kept).args(["/T", "/C"]).output().unwrap();
            let listed = String::from_utf8_lossy(&icacls.stdout).into_owned();
            let entries: Vec<&str> = listed.lines().filter(|line| line.contains(":(")).collect();
            println!("{sessions}: kept with {} access entries, {} of a VM's", entries.len(), entries.iter().filter(|line| line.contains("S-1-15-2-")).count());
            let from = model.asked();
            assert_eq!(self.run(thread, true).await, Ok(TurnOutcome::Completed), "in a VM just made");
            assert!(model.went_on(from), "it started afresh in its new VM: {:#?}", model.since(from));
            assert!(!kept.exists(), "its VM has them");
            println!("{sessions}: the session went on in a VM just made");
        }

        fn wrote(&self, thread: &ThreadId, file: &str) -> bool {
            std::fs::read_to_string(self.folder(thread).join(file)).unwrap_or_default() == "1000\nLinux\n"
        }

        fn asked_with_the_machines_key(what: &str, asked: &[String]) {
            assert!(asked.iter().any(|line| line.contains("a-token-for-the-test")), "{what}: the machine's own key, put in by the proxy: {asked:#?}");
            assert!(!asked.iter().any(|line| line.contains("pill-vm-")), "{what}: the guest's placeholder went out: {asked:#?}");
        }

        /// How often the guest cannot write a file again that the machine has just
        /// deleted, or read one it has just replaced, and what its shell says: at
        /// once, and once the guest keeps the name no more. Said, and not judged:
        /// it is the share's to put right, not the fetched harnesses'.
        fn deleted_on_the_machine(&self, vm: &str, thread: &ThreadId) {
            let folder = self.folder(thread);
            let seen = paths::guest_cwd(&folder).unwrap();
            for (how, wait) in [("deleted", 0), ("deleted", 1500), ("replaced", 0), ("replaced", 1500)] {
                let (mut failed, mut said, mut slowest) = (0, String::new(), Duration::ZERO);
                for n in 0..5 {
                    let name = format!("{how}-{wait}-{n}");
                    let (here, there) = (folder.join(&name), sh_quote(&format!("{seen}/{name}")));
                    self.in_vm(vm, &format!("echo old > {there}"));
                    let since = Instant::now();
                    if how == "deleted" {
                        std::fs::remove_file(&here).unwrap();
                    } else {
                        std::fs::write(folder.join("beside"), "new and longer\n").unwrap();
                        std::fs::rename(folder.join("beside"), &here).unwrap();
                    }
                    std::thread::sleep(Duration::from_millis(wait));
                    let (shell, right) = if how == "deleted" {
                        let shell = self.in_vm(vm, &format!("(echo new > {there}) 2>&1; true"));
                        (shell, std::fs::read_to_string(&here).unwrap_or_default() == "new\n")
                    } else {
                        let shell = self.in_vm(vm, &format!("cat {there} 2>&1; true"));
                        let right = shell == "new and longer\n";
                        (shell, right)
                    };
                    slowest = slowest.max(since.elapsed());
                    if !right {
                        failed += 1;
                        said = shell;
                    }
                    let _ = std::fs::remove_file(&here);
                }
                println!("a file {how} on the machine, used by the guest {wait} ms later: {failed} of 5 went wrong, each within {} ms: {:?}", slowest.as_millis(), said.trim());
            }
        }

        /// The fetched Codex in `thread`'s VM, started by its launcher as the
        /// engine starts it, with a home of its own that holds its settings and
        /// no link: a turn with no sandbox of its own, and one in it. That
        /// sandbox (`bwrap`) runs its command, which needs a user namespace of
        /// the guest, and holds: it writes in its folder and not in its home.
        async fn codex_by_its_launcher(&self, thread: &ThreadId, model: &Model, root: &Path) {
            let vm = self.vm().expect("the thread's VM");
            let at = image::instances_dir(&self.node.data).join(&vm);
            let proxy = self.sockets().egress(&vm);
            // One run at a time has the VM's proxy: Claude Code, still up between
            // its turns, is ended first.
            self.in_vm(&vm, "pkill claude; true");
            let since = Instant::now();
            while std::fs::symlink_metadata(&proxy).is_ok() {
                assert!(since.elapsed() < SOON, "Claude Code's run did not end");
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            let home = root.join("codex-home");
            std::fs::create_dir_all(&home).unwrap();
            let settings = format!("model = \"a-model\"\nmodel_provider = \"pill\"\ncheck_for_update_on_startup = false\n\n[model_providers.pill]\nname = \"OpenAI\"\nbase_url = \"{}/v1\"\nenv_key = \"PILL_MODEL_KEY\"\nwire_api = \"responses\"\nsupports_websockets = false\n", self.address);
            std::fs::write(home.join("config.toml"), settings).unwrap();
            let layers: Vec<String> = std::fs::read_dir(self.node.data.join("vm").join("harness")).unwrap().map(|dir| dir.unwrap()).filter(|dir| dir.path().is_dir()).map(|dir| format!("/opt/pill/harness/{}/bin", dir.file_name().into_string().unwrap())).collect();
            let mode = at.join("codex-mode.json");
            let started = |args: &[&str]| {
                let mut command = tokio::process::Command::new(self.launchers().join("codex.exe"));
                for var in pill_node::vm::egress::credential_vars() {
                    command.env_remove(var);
                }
                command
                    .args(args)
                    .current_dir(self.folder(thread))
                    .env("PILL_VM", &vm)
                    .env("PILL_VM_SOCKET", self.sockets().exec())
                    .env("PILL_VM_EGRESS", &proxy)
                    .env("PILL_VM_MODE_FILE", &mode)
                    .env("PILL_VM_HARNESS_PATH", layers.join(":"))
                    .env("TMPDIR", at.join("tmp"))
                    .env("CODEX_HOME", &home)
                    .env("PILL_MODEL_KEY", "a-token-for-the-test")
                    .kill_on_drop(true);
                command
            };
            for (what, sandbox) in [("no sandbox of its own", &["--dangerously-bypass-approvals-and-sandbox"][..]), ("its own sandbox", &["--sandbox", "workspace-write"][..])] {
                let from = model.asked();
                let file = model.arm();
                let mut command = started(&["exec", "--json", "--skip-git-repo-check"]);
                command.args(sandbox).arg("Say where you run.").stdin(std::process::Stdio::null());
                let since = Instant::now();
                let out = tokio::time::timeout(SOON, command.output()).await.expect("codex, in time").unwrap();
                let took = since.elapsed();
                let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
                let asked = model.since(from);
                println!("codex with {what}: exit {:?} in {:.2} s, asked {} times", out.status.code(), took.as_secs_f64(), asked.len());
                assert!(out.status.success(), "codex with {what}: {said}");
                assert!(exec::read_mode(&mode).is_some_and(|ran| ran.mode == exec::IsolationMode::Harness && ran.harness == "codex"), "it ran whole in the VM: {said}");
                self.ran_in_the_guest(thread, &file, &format!("codex with {what}: {said}"), &asked);
            }
            self.codex_app_server(&vm, started(&["app-server"]), &at.join("tmp")).await;
            self.in_vm(&vm, &format!("mkdir -p /home/pill/draws; printf %s {} > /home/pill/draws/codex; chmod +x /home/pill/draws/codex", sh_quote(DRAWS)));
            // The second run's right after one another: the engine reads the first as
            // the next is taken.
            for pictures in [1, 2] {
                let mut command = started(&["app-server", &format!("pictures={pictures}")]);
                command.env("PILL_VM_HARNESS_PATH", "/home/pill/draws");
                codex_draws(command, &home.join("generated_images"), &root.join("uploads"), pictures).await;
            }
            // What it may not do, of which a turn that goes well says nothing.
            // Its folder is not under /tmp, where `workspace-write` lets a
            // command write whatever its folder.
            let sandboxed = self.in_vm(&vm, "rm -f /home/pill/out; mkdir -p /home/pill/s; cd /home/pill/s; cat /proc/sys/user/max_user_namespaces; /opt/pill/harness/codex-*/bin/codex sandbox -c sandbox_mode=workspace-write -- /bin/sh -c 'id -u; echo x > in; (echo x > /home/pill/out) 2>/dev/null && echo written || echo refused; ls' 2>&1; echo \"exit $?\"");
            println!("codex's own sandbox in the guest: {}", sandboxed.trim().replace('\n', " | "));
            // Names the file first if the sandbox let it be made; one it let
            // be made in a home of the sandbox's own is only told of inside.
            let outside = self.in_vm(&vm, "ls /home/pill/out 2>/dev/null; echo x > /home/pill/out && echo writable; rm -f /home/pill/out");
            let printed = |what: &str| sandboxed.lines().any(|line| line == what);
            assert!(printed("1000") && printed("in") && printed("exit 0"), "its command runs, and writes in its folder: {sandboxed}");
            assert!(printed("refused") && !printed("written"), "it is refused its home, and told so: {sandboxed}");
            assert_eq!(outside.trim(), "writable", "its home is the sandbox's to keep it from, and it did: {sandboxed}");
            println!("codex's own sandbox runs a command in the guest, lets it write in its folder and not beside it in its home");
        }

        /// Codex's `app-server`, which the engine drives, answers its first
        /// request, and ends well with its input: it ends before it answers
        /// where it cannot open its databases (`codex exec` goes on without
        /// them). They are on the VM's own disk. And what kept it from them on a
        /// share holds no more: the guest is told the space of one (statfs(2),
        /// which Codex asks first). What it does with them on a share, where Pill
        /// never has it keep them, is said, and not judged.
        async fn codex_app_server(&self, vm: &str, mut command: tokio::process::Command, scratch: &Path) {
            use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
            // What `codex exec` made of them before this.
            self.in_vm(vm, "rm -f /home/pill/.codex-databases/state_5.sqlite*");
            let since = Instant::now();
            let mut child = command.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().unwrap();
            let mut input = child.stdin.take().unwrap();
            let mut lines = tokio::io::BufReader::new(child.stdout.take().unwrap()).lines();
            let first = serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "clientInfo": { "name": "a-test", "title": "A test", "version": "1" } } });
            // Whether it is still there to read this is told by its answer.
            let _ = input.write_all(format!("{first}\n").as_bytes()).await;
            let answered = tokio::time::timeout(SOON, async {
                while let Ok(Some(line)) = lines.next_line().await {
                    if serde_json::from_str::<serde_json::Value>(&line).is_ok_and(|line| line["id"] == 1 && line["result"].is_object()) {
                        return true;
                    }
                }
                false
            })
            .await;
            drop((input, lines));
            let out = tokio::time::timeout(SOON, child.wait_with_output()).await.expect("codex app-server, in time").unwrap();
            let err = String::from_utf8_lossy(&out.stderr);
            println!("codex app-server: answered: {answered:?}, exit {:?}, in {:.2} s", out.status.code(), since.elapsed().as_secs_f64());
            assert_eq!(answered, Ok(true), "codex app-server's first answer: {err}");
            assert!(out.status.success(), "codex app-server's end: {err}");
            assert_eq!(self.in_vm(vm, "ls /home/pill/.codex-databases/state_5.sqlite 2>&1; true").trim(), "/home/pill/.codex-databases/state_5.sqlite", "its databases, on the VM's own disk: {err}");
            let share = paths::guest_cwd(scratch).unwrap();
            let (on_a_share, quoted) = (sh_quote(&format!("{share}/codex-on-a-share")), sh_quote(&share));
            // (Its folder goes with the VM's: a clone of Codex's may still write in it.)
            let there = self.in_vm(vm, &format!("d={on_a_share}; mkdir -p \"$d\"; (echo '{first}'; sleep 5) | CODEX_HOME=\"$d\" CODEX_SQLITE_HOME=\"$d\" timeout 40 /opt/pill/harness/codex-*/bin/codex app-server 2>&1 | grep -aE '\"id\":1,|state DB' | cut -c1-600; true"));
            println!("codex app-server with its databases on a share: {}", there.trim().replace('\n', " | "));
            let blocks = self.in_vm(vm, &format!("stat -f -c %b {quoted} 2>&1; true"));
            assert!(blocks.trim().parse::<u64>().is_ok_and(|blocks| blocks > 0), "the space of the share {share}: {blocks}");
            println!("the guest is told a share's space: {} blocks", blocks.trim());
        }

        async fn new(root: &Path, built: Option<&Path>) -> Self {
            let real = root.join("machine");
            std::fs::create_dir_all(&real).unwrap();
            let claude = real.join("claude.exe");
            std::fs::copy(std::env::current_exe().unwrap(), &claude).unwrap();
            let data = root.join("node");
            std::fs::create_dir_all(&data).unwrap();
            if let Some(built) = built {
                image::install(&data, built).unwrap();
            }
            let hub = Hub::start().await;
            let claude = claude.to_str().unwrap().to_owned();
            let node = NodeProcess::start(root, &hub.address(), free_port(), &ON_THE_MACHINE.map(|var| (var, claude.as_str())));
            hub.hellos(1, SOON).await;
            let tables = vec![table(include_str!("../../../harnesses/claude-code.json"))];
            let local = PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap());
            let w = World { hub, node, local, ran: real.join("ran.log"), claude, tables, address: "http://127.0.0.1:9".into(), asked: 0.into() };
            w.set_vms(true).await;
            w
        }

        fn launchers(&self) -> PathBuf {
            self.node.data.join("engine").join("vm-launch")
        }

        fn nothing_here(&self, thread: &ThreadId, when: &str) {
            assert!(self.on_the_machine(thread).is_empty(), "{when}: {:?}", self.on_the_machine(thread));
        }

        async fn carries_nothing(&self) {
            assert!(!self.launchers().exists(), "launchers for an image that carries nothing to launch");
            let thread = self.hub.create("Ordinary", "claude-code").await;
            assert_eq!(self.run(&thread, false).await, Ok(TurnOutcome::Completed));
            assert_eq!(self.on_the_machine(&thread), ["start", "message"]);
            let refused = self.run(&thread, true).await;
            assert!(refused.as_ref().is_err_and(|why| why.contains("Isolated VM")), "{refused:?}");
            assert_eq!(self.on_the_machine(&thread), ["start", "message"], "refused, and it ran all the same");
            assert!(self.vm().is_none() && !self.launchers().exists());
            println!("no launchers; an ordinary thread runs as before; an isolated one is refused: {}", refused.unwrap_err());
        }

        /// An image installed beside a node that runs, as `pill-node vm image
        /// install` does it: its isolated threads run, and the node was never
        /// started again.
        async fn installed_later(&self, built: &Path) {
            let thread = self.hub.create("Isolated", "claude-code").await;
            println!("with no image: {:?}", self.run(&thread, true).await);
            assert!(!self.launchers().exists());
            let node = std::env::var_os("PILL_NODE_BIN").expect("the node's program");
            let done = std::process::Command::new(node).args(["vm", "image", "install"]).arg(built).env("PILL_NODE_DATA", &self.node.data).output().unwrap();
            assert!(done.status.success(), "{done:?}");
            let since = Instant::now();
            while !self.launchers().join("claude.exe").is_file() {
                assert!(since.elapsed() < SOON, "the node did not see it");
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
            println!("seen {:.0} s after its install, with the node running", since.elapsed().as_secs_f64());
            tokio::time::sleep(Duration::from_secs(1)).await;
            self.ready(&thread).await;
            assert_eq!(self.run(&thread, true).await, Ok(TurnOutcome::Completed));
            self.nothing_here(&thread, "installed later");
            println!("and an isolated turn runs in the guest");
        }

        /// Into a VM and out again, and what the VM costs idle.
        async fn moved(&self) {
            assert!(self.launchers().join("claude.exe").is_file(), "its launcher");
            // Not isolated: on the machine, through the launcher too. What this
            // test looks for is seen when it is there.
            let moved = self.hub.create("Moved", "claude-code").await;
            assert_eq!(self.run(&moved, false).await, Ok(TurnOutcome::Completed));
            assert_eq!(self.on_the_machine(&moved), ["start", "message"]);
            println!("not isolated: runs on the machine");
            // Isolated from its next turn on, with that process still up: it
            // takes no message more. Nor does anything there while its guest
            // has none.
            let vm = self.ready(&moved).await;
            assert_eq!(self.on_the_machine(&moved), ["start", "message"], "the process from before took an isolated turn");
            assert_eq!(self.run(&moved, true).await, Ok(TurnOutcome::Completed));
            assert_eq!(std::fs::read_to_string(self.folder(&moved).join("ran-in-guest")).unwrap(), "start\n");
            println!("isolated: runs in the guest; the machine's process from before took nothing");
            tokio::time::sleep(Duration::from_secs(2)).await;
            let (before, since) = (helper_cpu(), Instant::now());
            tokio::time::sleep(Duration::from_secs(20)).await;
            println!("idle: the helper used {:.3} s of processor in {:.1} s", helper_cpu() - before, since.elapsed().as_secs_f64());
            let helper = std::fs::read_to_string(image::instances_dir(&self.node.data).join(&vm).join("helper.log")).unwrap_or_default();
            for line in helper.lines().filter(|line| line.contains("halt")) {
                println!("helper.log: {line}");
            }
            assert_eq!(self.run(&moved, false).await, Ok(TurnOutcome::Completed));
            assert_eq!(self.on_the_machine(&moved), ["start", "message", "start", "message"]);
            assert_eq!(self.vm(), None);
            println!("not isolated again: runs on the machine, its VM gone");
        }

        /// The VM taken away as a turn is set up, as its agent starts, and
        /// while it runs.
        async fn taken_away(&self, by_settings: bool) {
            let how = if by_settings { "Isolated VMs turned off" } else { "its VM stopped" };
            let thread = self.hub.create("Isolated", "claude-code").await;
            // As it is set up: it waits for a file the hub holds back.
            self.hub.silent_reads(true);
            let (reads, ended) = (self.hub.seen(|seen| seen.attachment_reads.len()), self.ended(&thread));
            let (id, frame) = self.turn(&thread, true, Some(file(self.next())));
            assert!(self.hub.send(&frame));
            self.hub.wait("the file, asked for", SOON, |seen| (seen.attachment_reads.len() > reads).then_some(())).await;
            self.take_away(by_settings).await;
            self.hub.silent_reads(false);
            let came_to = self.end_of(&id, &thread, ended).await;
            assert_ne!(came_to, Ok(TurnOutcome::Completed));
            tokio::time::sleep(Duration::from_secs(2)).await;
            self.nothing_here(&thread, how);
            println!("{how} while the turn is set up: {came_to:?}, nothing on the machine");
            self.set_vms(true).await;
            // As its agent starts and just after: the engine may try a run that
            // ended so early once more.
            for after in [Some(0), Some(150), Some(600), None] {
                self.ready(&thread).await;
                std::fs::write(self.folder(&thread).join("hold"), "").unwrap();
                let began = self.folder(&thread).join("began");
                let _ = std::fs::remove_file(&began);
                let ended = self.ended(&thread);
                let (id, frame) = self.turn(&thread, true, None);
                assert!(self.hub.send(&frame));
                match after {
                    Some(ms) => tokio::time::sleep(Duration::from_millis(ms)).await,
                    None => {
                        let by = Instant::now() + SOON;
                        while !began.exists() {
                            assert!(Instant::now() < by, "the guest's claude never began");
                            tokio::time::sleep(Duration::from_millis(20)).await;
                        }
                    }
                }
                self.take_away(by_settings).await;
                let when = after.map_or("once its agent began".to_owned(), |ms| format!("{ms} ms after its turn was sent"));
                let came_to = self.end_of(&id, &thread, ended).await;
                // (Stopped before the turn was given it, the turn has another.)
                let another = self.vm().is_some();
                assert_ne!(came_to, Ok(TurnOutcome::Completed));
                tokio::time::sleep(Duration::from_secs(2)).await;
                self.nothing_here(&thread, &format!("{how} {when}"));
                println!("{how} {when}: {came_to:?}, nothing on the machine{}", if another { " (it had a new VM)" } else { "" });
                let _ = std::fs::remove_file(self.folder(&thread).join("hold"));
                self.set_vms(true).await;
            }
            self.ready(&thread).await;
            assert_eq!(self.run(&thread, true).await, Ok(TurnOutcome::Completed));
            self.nothing_here(&thread, "a turn that went well");
            println!("and then a turn runs in the guest again");
        }

        /// The node ended outright: nothing of its VM is left. Started again
        /// with its thread's VM gone, the thread is isolated still.
        async fn started_again(&mut self) {
            let thread = self.hub.create("Isolated", "claude-code").await;
            self.ready(&thread).await;
            assert_eq!(self.run(&thread, true).await, Ok(TurnOutcome::Completed));
            self.node.kill();
            let by = Instant::now() + Duration::from_secs(15);
            let left = || {
                let mut system = sysinfo::System::new();
                system.refresh_processes(sysinfo::ProcessesToUpdate::All);
                system.processes().values().map(|process| process.name().to_string_lossy().into_owned()).filter(|name| name.starts_with("pill-vm-")).collect::<Vec<_>>()
            };
            while !left().is_empty() {
                assert!(Instant::now() < by, "left running: {:?}", left());
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
            println!("the node ended outright: nothing of its VM left running");
            for again in [false, true] {
                if again {
                    self.take_away(false).await;
                    self.node.kill();
                }
                let hellos = self.hub.seen(|seen| seen.hellos.len());
                let claude = self.claude.clone();
                self.node.start_again(&ON_THE_MACHINE.map(|var| (var, claude.as_str())));
                self.hub.hellos(hellos + 1, SOON).await;
                self.set_vms(true).await;
            }
            assert_eq!(self.vm(), None);
            assert!(self.node.data.join("vm").join("isolated").join(thread.as_str()).is_file(), "that it is isolated was forgotten");
            self.ready(&thread).await;
            assert_eq!(self.run(&thread, true).await, Ok(TurnOutcome::Completed));
            self.nothing_here(&thread, "the node started again with its VM gone");
            println!("the node started again with its VM gone: isolated still, nothing on the machine");
        }

        /// The harnesses the image does not carry.
        async fn others(&self) {
            for harness in ["opencode", "pi", "antigravity", "muse"] {
                let other = self.hub.create("Another", harness).await;
                let refused = self.run(&other, true).await;
                assert!(refused.as_ref().is_err_and(|why| why.contains("Isolated VM")), "{harness}: {refused:?}");
                self.nothing_here(&other, harness);
                println!("{harness}: refused: {}", refused.unwrap_err());
            }
            assert_eq!(self.vm(), None);
        }
    }
}
