//! The node's Isolated VM with the mock driver (`docs/microvm.md`): a VM is
//! made for an isolated thread and boots on its first command, which runs
//! through the shim's protocol and comes back whole; it gives its memory
//! back after 30 seconds with nothing running and sleeps after the idle
//! time, and the next command restores it; the member's settings are kept,
//! and off stops every VM; a machine that cannot run one says why and runs
//! nothing; stopping a VM removes its folder.
//!
//! Run with `cargo test --manifest-path crates/node/Cargo.toml --test vm`.

// Unix only: the mock VM driver, its Unix sockets and file modes.
#![cfg(unix)]

#[path = "common/files.rs"]
mod files;
use files::write_executable;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use pill_node::vm::config::ManualClock;
use pill_node::vm::mock::{Did, MockDriver};
use pill_node::vm::{VmManager, exec, image};
use pill_proto::vm::exec::{self as frames, Request};
use pill_proto::vm::{Isolation, VM_MEMORY_FLOOR_MB, VmSettings, VmState};
use pill_vm_wire::{self as wire, read_frame, write_frame};

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        // Short, so the unix sockets' paths fit.
        let dir = PathBuf::from("/tmp").join(format!("pv-{}", &uuid::Uuid::new_v4().simple().to_string()[..10]));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn install_image(data: &Path) {
    let built = data.join("built");
    std::fs::create_dir_all(&built).unwrap();
    std::fs::write(built.join("vmlinux"), b"kernel").unwrap();
    std::fs::write(built.join("rootfs.img"), b"rootfs").unwrap();
    let manifest = image::Manifest {
        version: "t1".into(),
        kernel_sha256: image::sha256_of(&built.join("vmlinux")).unwrap(),
        rootfs_sha256: image::sha256_of(&built.join("rootfs.img")).unwrap(),
        initrd_sha256: None,
        arch: image::this_arch().into(),
        kernel_format: None,
        cmdline: "console=hvc0".into(),
    };
    let mut manifest = serde_json::to_value(&manifest).unwrap();
    if image::this_arch() == "x86_64" {
        // What an Intel Mac boots: a header-valid bzImage (`HdrS` at
        // 0x202), named by its sum, so these worlds are the same there.
        let mut bzimage = vec![0u8; 0x400];
        bzimage[0x202..0x206].copy_from_slice(b"HdrS");
        std::fs::write(built.join("bzImage"), &bzimage).unwrap();
        manifest["bzimage_sha256"] = image::sha256_of(&built.join("bzImage")).unwrap().into();
    }
    // It carries what a launcher is made for, so nothing is fetched beside it;
    // and the launchers are there, as a node makes them as it starts.
    manifest["harnesses"] = serde_json::json!(["claude", "codex"]);
    std::fs::write(built.join("manifest.json"), serde_json::to_vec(&manifest).unwrap()).unwrap();
    image::install(data, &built).unwrap();
    exec::write_launchers(&launchers(data), Path::new(env!("CARGO_BIN_EXE_pill-node"))).unwrap();
}

/// Where the launchers of the node whose folder is `data` are.
fn launchers(data: &Path) -> PathBuf {
    data.join("engine").join("vm-launch")
}

struct World {
    scratch: Scratch,
    driver: MockDriver,
    clock: Arc<ManualClock>,
    vm: Arc<VmManager>,
}

impl World {
    /// A thread's own folder, where a thread runs unless it names one.
    fn folder(&self, key: &str) -> PathBuf {
        let folder = self.scratch.0.join("threads").join(key);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }
}

async fn world(driver: MockDriver, with_image: bool) -> World {
    let scratch = Scratch::new();
    if with_image {
        install_image(&scratch.0);
    }
    let clock = Arc::new(ManualClock::at(1_000_000));
    let vm = VmManager::new(&scratch.0, Arc::new(driver.clone()), clock.clone(), PathBuf::from("/usr/local/bin/pill-node"));
    // No overlay pool unless a test asks for one: no 16 GB template is
    // formatted in the background of every test.
    vm.set_overlay_formatter(None);
    vm.probe().await;
    World { scratch, driver, clock, vm }
}

fn isolation(key: &str) -> Isolation {
    Isolation { key: key.into(), compartment: None, label: "Usage rollups".into(), network: None }
}

/// Runs `bash -c <script>` in VM `id` through the exec socket, as the shim
/// does; its output and exit code.
async fn run_in(vm: &Arc<VmManager>, id: &str, script: &str) -> (String, i32) {
    let socket = vm.exec_socket();
    let request = Request { vm: id.into(), argv: vec!["/bin/sh".into(), "-c".into(), script.into()], cwd: String::new(), env: Default::default() };
    let said = tokio::task::spawn_blocking(move || {
        let mut out = Vec::new();
        let mut err = Vec::new();
        let exit = exec::run(&socket, &request, std::io::empty(), &mut out, &mut err).map(|e| e.shell_code());
        (String::from_utf8_lossy(&out).into_owned() + &String::from_utf8_lossy(&err), exit.unwrap_or_else(|why| panic!("{why}")))
    })
    .await
    .unwrap();
    // The exec server ends the command (`end`, which starts the VM's idle
    // time) just after it sends the exit: wait for that, so a clock moved
    // next counts from it. On a loaded machine it can come later.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while vm.report().active.iter().any(|a| a.id == id && a.idle_since.is_none()) {
        assert!(std::time::Instant::now() < deadline, "the command in {id} never ended");
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    said
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_vm_boots_on_its_first_command_balloons_sleeps_and_restores() {
    let w = world(MockDriver::new(), true).await;
    w.vm.run().unwrap();
    let folder = w.folder("thr_01JD0000000000000000000009");
    let id = w.vm.assign(&isolation("thr_01JD0000000000000000000009"), &folder).unwrap();
    // Made, not booted: nothing runs until a command does.
    assert!(w.driver.did().is_empty());
    let report = w.vm.report();
    assert_eq!(report.active.len(), 1);
    assert_eq!((report.active[0].state, report.active[0].label.as_str()), (VmState::Sleeping, "Usage rollups"));
    assert_eq!(report.active[0].thread.as_ref().map(|t| t.to_string()).as_deref(), Some("thr_01JD0000000000000000000009"));
    // The harness's shell is the VM's shim.
    let env = w.vm.env_for("thr_01JD0000000000000000000009").unwrap();
    assert!(env["SHELL"].ends_with("vm/shims/thr_01JD0000000000000000000009/bash"), "{}", env["SHELL"]);
    assert_eq!(env["SHELL"], env["CLAUDE_CODE_SHELL"]);
    let shim = std::fs::read_to_string(&env["SHELL"]).unwrap();
    assert!(shim.contains("vm-exec --socket") && shim.contains(&format!("--vm '{id}'")), "{shim}");
    assert!(w.vm.env_for("thr_01JD000000000000000000000A").is_none());

    // The first command boots it, with the member's memory and the folder shared.
    let (said, code) = run_in(&w.vm, &id, "echo from the guest; exit 7").await;
    assert_eq!((said.as_str(), code), ("from the guest\n", 7));
    assert_eq!(w.driver.did(), vec![Did::Boot { id: id.clone(), memory_mb: 2048, cpus: 2, restored: false, shares: 2 }]);
    assert_eq!(w.vm.report().active[0].state, VmState::Running);

    // Thirty seconds with nothing running: its memory goes back to the floor.
    w.clock.advance(31_000);
    w.vm.tick().await;
    assert_eq!(w.driver.did().last(), Some(&Did::Balloon { id: id.clone(), target_mb: VM_MEMORY_FLOOR_MB }));
    // A command takes it back up to the cap.
    run_in(&w.vm, &id, "true").await;
    assert_eq!(w.driver.did().last(), Some(&Did::Balloon { id: id.clone(), target_mb: 2048 }));

    // Five minutes with nothing: it sleeps, its state saved.
    w.clock.advance(4 * 60_000);
    w.vm.tick().await;
    assert_eq!(w.vm.report().active[0].state, VmState::Running, "not yet: five minutes from its last command");
    w.clock.advance(61_000);
    w.vm.tick().await;
    assert!(w.driver.did().contains(&Did::Save { id: id.clone() }));
    assert_eq!(w.vm.report().active[0].state, VmState::Sleeping);
    // The next command restores it.
    let (said, _) = run_in(&w.vm, &id, "echo again").await;
    assert_eq!(said, "again\n");
    assert_eq!(w.driver.did().iter().filter(|d| matches!(d, Did::Boot { restored: true, .. })).count(), 1);

    // Stopped, its folder goes with it.
    let dir = image::instances_dir(&w.scratch.0).join(&id);
    assert!(dir.join("overlay.img").exists());
    assert!(w.vm.stop(&id).await.unwrap());
    assert!(!dir.exists());
    assert!(w.vm.report().active.is_empty());
    assert!(!w.vm.stop(&id).await.unwrap());
}

/// A command `script` in VM `id`, over a connection of its own: its caller's
/// end, and the node serving it with `grace` for a caller that is gone.
async fn start_in(vm: &Arc<VmManager>, id: &str, script: &str, grace: std::time::Duration) -> (tokio::net::UnixStream, tokio::task::JoinHandle<()>) {
    let (mut caller, node) = tokio::net::UnixStream::pair().unwrap();
    let vm = vm.clone();
    let served = tokio::spawn(async move { exec::one(&vm, node, grace).await });
    let request = Request { vm: id.into(), argv: vec!["/bin/sh".into(), "-c".into(), format!("echo up; {script}")], cwd: String::new(), env: Default::default() };
    pill_vm_wire::write_frame(&mut caller, pill_proto::vm::exec::REQUEST, &serde_json::to_vec(&request).unwrap()).await.unwrap();
    // What it prints next may come in the same frame.
    let up = pill_vm_wire::read_frame(&mut caller).await.unwrap();
    assert!(matches!(&up, Some((pill_proto::vm::exec::STDOUT, said)) if said.starts_with(b"up\n")), "{up:?}");
    (caller, served)
}

/// A command whose caller is killed never holds its VM awake, nor on the
/// network it had: not where the guest's end of it is never heard (a VMM that
/// does not pass it on), nor where the guest never took its input. Once the
/// grace is over nothing counts as running: the VM sleeps, and its network
/// turned off is off for the next command.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_killed_commands_vm_sleeps_and_its_network_goes_off() {
    use pill_proto::vm::VmNetwork;
    use tokio::io::AsyncWriteExt;
    let mut driver = MockDriver::new();
    driver.net = Some("/opt/pill/pill-vm-net".into());
    let w = world(driver, true).await;
    w.vm.run().unwrap();
    for (key, unread_input) in [("thr_01JD000000000000000000000B", false), ("thr_01JD000000000000000000000C", true)] {
        let folder = w.folder(key);
        let id = w.vm.assign(&isolation(key), &folder).unwrap();
        let look = |vm: &VmManager| vm.report().active.iter().find(|a| a.id == id).map(|a| (a.state, a.idle_since.is_some())).unwrap();
        w.driver.keeps_ended.store(!unread_input, std::sync::atomic::Ordering::SeqCst);
        let (mut caller, served) = start_in(&w.vm, &id, "exec sleep 60", std::time::Duration::from_secs(1)).await;
        w.driver.keeps_ended.store(false, std::sync::atomic::Ordering::SeqCst);
        if unread_input {
            let input = pill_proto::vm::exec::frame(pill_proto::vm::exec::STDIN, &[b'x'; 32 * 1024]);
            while tokio::time::timeout(std::time::Duration::from_millis(300), caller.write_all(&input)).await.is_ok() {}
        }
        w.vm.sleep_all().await;
        assert_eq!(look(&w.vm), (VmState::Running, false), "a command runs in it");
        drop(caller);
        tokio::time::timeout(std::time::Duration::from_secs(15), served).await.expect("let go once the grace is over").unwrap();
        assert_eq!(look(&w.vm), (VmState::Running, true), "nothing counts as running");
        w.vm.sleep_all().await;
        assert_eq!(look(&w.vm).0, VmState::Sleeping);
        w.vm.assign(&Isolation { network: Some(VmNetwork::OFF), ..isolation(key) }, &folder).unwrap();
        run_in(&w.vm, &id, "true").await;
        let (net, _) = w.driver.networks.lock().unwrap().last().cloned().expect("a boot");
        assert!(net.is_none(), "it kept its network: {net:?}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_vm_whose_state_cannot_be_saved_boots_cold_after_sleeping() {
    let mut driver = MockDriver::new();
    driver.can_save = false;
    let w = world(driver, true).await;
    w.vm.run().unwrap();
    let id = w.vm.assign(&isolation("thr_01JD0000000000000000000001"), &w.folder("thr_01JD0000000000000000000001")).unwrap();
    run_in(&w.vm, &id, "true").await;
    w.clock.advance(6 * 60_000);
    w.vm.tick().await;
    assert!(w.driver.did().contains(&Did::Stop { id: id.clone() }));
    run_in(&w.vm, &id, "true").await;
    assert_eq!(w.driver.did().iter().filter(|d| matches!(d, Did::Boot { restored: false, .. })).count(), 2);
}

/// A VM asleep with other shares than it would boot with now (a node from before
/// it was given the harnesses fetched for it, or the other way about) boots cold,
/// once: restored, its guest would never have them.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_vm_asleep_with_other_harnesses_than_there_are_boots_cold_once() {
    let w = world(MockDriver::new(), true).await;
    w.vm.run().unwrap();
    let key = "thr_01JD0000000000000000000001";
    let id = w.vm.assign(&isolation(key), &w.folder(key)).unwrap();
    run_in(&w.vm, &id, "true").await;
    w.vm.sleep_all().await;
    let mut meta: serde_json::Value = serde_json::from_slice(&image::read_meta(&w.scratch.0, &id).unwrap()).unwrap();
    assert_eq!(meta.get("booted_harnesses"), None, "none beside this image");
    meta["booted_harnesses"] = true.into();
    image::write_meta(&w.scratch.0, &id, meta.to_string().as_bytes()).unwrap();
    // The node starts again.
    let driver = MockDriver::new();
    let again = VmManager::new(&w.scratch.0, Arc::new(driver.clone()), w.clock.clone(), PathBuf::from("pill-node"));
    again.set_overlay_formatter(None);
    again.probe().await;
    let restored = || driver.did().iter().filter_map(|did| if let Did::Boot { restored, .. } = did { Some(*restored) } else { None }).collect::<Vec<_>>();
    drop(again.connect(&id).await.unwrap());
    assert_eq!(restored(), [false]);
    again.sleep_all().await;
    drop(again.connect(&id).await.unwrap());
    assert_eq!(restored(), [false, true], "from then on as ever");
}

/// A thread working in a folder it shares (a member's checkout): its VM is
/// given the thread's own folder of skills too, read only, at the same
/// path, and a whole harness in it is told where; a thread in its own
/// folder sees its skills there, with no share more.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_vm_on_a_folder_its_thread_shares_is_given_the_threads_own_skills() {
    let w = world(MockDriver::new(), true).await;
    w.vm.run().unwrap();
    let key = "thr_01JD00000000000000000000S1";
    let checkout = w.scratch.0.with_extension("checkout");
    std::fs::create_dir_all(&checkout).unwrap();
    let id = w.vm.assign(&isolation(key), &checkout).unwrap();
    let skills = w.scratch.0.join("threads").join(key).join(".pill-skills");
    assert_eq!(w.vm.env_for(key).unwrap().get("PILL_VM_SKILLS"), Some(&skills.to_string_lossy().into_owned()));
    run_in(&w.vm, &id, "true").await;
    assert!(w.driver.did().contains(&Did::Boot { id: id.clone(), memory_mb: 2048, cpus: 2, restored: false, shares: 3 }), "{:?}", w.driver.did());
    assert!(skills.is_dir(), "made for it to share");
    let own = "thr_01JD00000000000000000000S2";
    w.vm.assign(&isolation(own), &w.folder(own)).unwrap();
    assert!(!w.vm.env_for(own).unwrap().contains_key("PILL_VM_SKILLS"));
    let _ = std::fs::remove_dir_all(&checkout);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_members_settings_are_kept_and_off_stops_every_vm() {
    let w = world(MockDriver::new(), true).await;
    w.vm.run().unwrap();
    let a = w.vm.assign(&isolation("thr_01JD0000000000000000000001"), &w.folder("thr_01JD0000000000000000000001")).unwrap();
    let b = w.vm.assign(&isolation("thr_01JD0000000000000000000002"), &w.folder("thr_01JD0000000000000000000002")).unwrap();
    assert_ne!(a, b);
    // The same thread keeps its VM.
    assert_eq!(w.vm.assign(&isolation("thr_01JD0000000000000000000001"), &w.folder("thr_01JD0000000000000000000001")).unwrap(), a);
    w.vm.configure(VmSettings { enabled: true, idle_sleep_ms: 15 * 60_000, memory_mb: 4096, ..VmSettings::default() }).await.unwrap();
    assert!(w.vm.configure(VmSettings { enabled: true, idle_sleep_ms: 10, memory_mb: 4096, ..VmSettings::default() }).await.is_err());
    run_in(&w.vm, &a, "true").await;
    assert!(w.driver.did().contains(&Did::Boot { id: a.clone(), memory_mb: 4096, cpus: 2, restored: false, shares: 2 }));
    // Kept across the node's restarts, with its VMs.
    let again = VmManager::new(&w.scratch.0, Arc::new(MockDriver::new()), w.clock.clone(), PathBuf::from("pill-node"));
    assert_eq!(again.settings().memory_mb, 4096);
    assert_eq!(again.report().active.len(), 2);
    // Off: every VM stops, and none is made.
    w.vm.configure(VmSettings { enabled: false, ..w.vm.settings() }).await.unwrap();
    assert!(w.vm.report().active.is_empty());
    assert!(std::fs::read_dir(image::instances_dir(&w.scratch.0)).unwrap().next().is_none());
    assert!(w.vm.assign(&isolation("thr_01JD0000000000000000000003"), &w.folder("thr_01JD0000000000000000000003")).unwrap_err().contains("is off"));
}

#[tokio::test]
async fn a_machine_that_cannot_run_one_says_why_and_runs_nothing() {
    let mut driver = MockDriver::new();
    driver.unavailable = Some("no KVM".into());
    let w = world(driver, true).await;
    let report = w.vm.report();
    assert!(!report.available);
    assert_eq!(report.reason.as_deref(), Some("no KVM"));
    assert!(w.vm.assign(&isolation("thr_01JD0000000000000000000001"), &w.folder("thr_01JD0000000000000000000001")).unwrap_err().contains("no KVM"));
    // A hypervisor with no image installed is not available either.
    let w = world(MockDriver::new(), false).await;
    assert_eq!(w.vm.report().reason.as_deref(), Some(image::NOT_INSTALLED));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_command_for_a_vm_that_is_gone_is_told_so() {
    let w = world(MockDriver::new(), true).await;
    w.vm.run().unwrap();
    let socket = w.vm.exec_socket();
    let request = Request { vm: "vm-gone".into(), argv: vec!["/bin/true".into()], cwd: String::new(), env: Default::default() };
    let refused = tokio::task::spawn_blocking(move || exec::run(&socket, &request, std::io::empty(), &mut Vec::new(), &mut Vec::new())).await.unwrap().unwrap_err();
    assert!(refused.contains("was stopped"), "{refused}");
}

/// A VM is never given the whole machine, the home folder or the node's
/// own data as its thread's folder: only a thread's own folder inside it.
#[tokio::test]
async fn a_vm_is_never_given_the_machine_the_home_folder_or_the_nodes_data() {
    let w = world(MockDriver::new(), true).await;
    let data = w.scratch.0.clone();
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/root"));
    let link = w.scratch.0.join("threads").join("sneaky");
    std::fs::create_dir_all(w.scratch.0.join("threads")).unwrap();
    std::os::unix::fs::symlink(&data, &link).unwrap();
    for (folder, why) in [
        (PathBuf::from("/"), "the whole machine"),
        (home.clone(), "the home folder"),
        (data.clone(), "holds pill's own data"),
        (data.parent().unwrap().to_owned(), "holds pill's own data"),
        (data.join("vm"), "part of pill's own data"),
        (data.join("threads"), "part of pill's own data"),
        // Another thread's own folder is not this one's.
        (w.folder("thr_01JD0000000000000000000002"), "part of pill's own data"),
        // What holds the home folder, wherever the node keeps its data.
        (home.parent().unwrap().to_owned(), if home.parent().unwrap().parent().is_none() { "the whole machine" } else { "holds the home folder" }),
        // A link inside a thread's folder that leads back to the data.
        (link.clone(), "holds pill's own data"),
        (PathBuf::from("relative/folder"), "not a full path"),
    ] {
        let refused = w.vm.assign(&isolation("thr_01JD0000000000000000000001"), &folder).unwrap_err();
        assert!(refused.contains(why), "{}: {refused}", folder.display());
        assert!(!refused.contains(&*folder.to_string_lossy()) || folder == Path::new("/"), "a screen is never shown the path: {refused}");
    }
    let own = w.folder("thr_01JD0000000000000000000001");
    assert!(pill_node::vm::share_refused(&own, &data, "thr_01JD0000000000000000000001").is_none());
    // A key that is not one plain name owns no folder in the data.
    for key in ["../vm", "threads/x", "", "/abs"] {
        assert!(pill_node::vm::share_refused(&own, &data, key).is_some(), "{key}");
    }
    // A project folder outside the node's data is shared.
    let project = PathBuf::from("/tmp").join(format!("pp-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]));
    std::fs::create_dir_all(&project).unwrap();
    assert!(pill_node::vm::share_refused(&project, &data, "thr_01JD0000000000000000000001").is_none());
    let _ = std::fs::remove_dir_all(&project);
}

/// A command that never reads its input ends in the guest with its caller, and
/// what it started with it: long before the grace is over, and with no other
/// command in its VM touched. Its caller's end is behind that input. Whatever it
/// prints meanwhile, which has nowhere to go, it counts as running until then.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_killed_command_that_never_read_its_input_ends_in_the_guest() {
    use tokio::io::AsyncWriteExt;
    let w = world(MockDriver::new(), true).await;
    w.vm.run().unwrap();
    let key = "thr_01JD000000000000000000000D";
    let folder = w.folder(key);
    let id = w.vm.assign(&isolation(key), &folder).unwrap();
    let grace = std::time::Duration::from_secs(60);
    let start = async |name: &str, does: &str| {
        let at = folder.join(name);
        let (caller, served) = start_in(&w.vm, &id, &format!("{does} & echo $$ $! > {0}.new; mv {0}.new {0}; wait", at.display()), grace).await;
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !at.exists() {
            assert!(std::time::Instant::now() < until, "the command never said its pids");
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        let pids: Vec<i32> = std::fs::read_to_string(&at).unwrap().split_whitespace().map(|pid| pid.parse().unwrap()).collect();
        (caller, served, pids)
    };
    let (other, other_served, others) = start("other", "sleep 120").await;
    let killed_at = folder.join("its-caller-is-gone");
    let once = format!("(while [ ! -e {} ]; do sleep 0.02; done; echo late; exec sleep 120)", killed_at.display());
    for (name, does) in [
        ("silent", "sleep 120"),
        ("prints", "(while :; do echo tick; sleep 0.1; done)"),
        // Before the caller's end is looked for, and never again.
        ("prints-once", once.as_str()),
        // As it is told to end, which it takes a while over.
        ("prints-as-it-ends", "trap 'echo ending; sleep 1; echo ended; exit' TERM; sleep 120"),
    ] {
        let _ = std::fs::remove_file(&killed_at);
        let (mut caller, served, killed) = start(name, does).await;
        let input = pill_proto::vm::exec::frame(pill_proto::vm::exec::STDIN, &[b'x'; 32 * 1024]);
        while tokio::time::timeout(std::time::Duration::from_millis(300), caller.write_all(&input)).await.is_ok() {}
        assert!(killed.iter().all(|pid| alive(*pid)), "{name}: its caller is there");
        drop(caller);
        std::fs::write(&killed_at, "").unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(15), served).await.expect("ended by the guest, not let go of").unwrap();
        assert!(!alive(killed[0]), "{name}: counted as running no longer, and it was");
        let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while killed.iter().any(|pid| alive(*pid)) && std::time::Instant::now() < until {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        assert!(!killed.iter().any(|pid| alive(*pid)), "{name}: the command outlived its caller");
        assert!(others.iter().all(|pid| alive(*pid)), "{name}: another command went with it");
    }
    drop(other);
    tokio::time::timeout(std::time::Duration::from_secs(15), other_served).await.expect("ended with its caller").unwrap();
}

/// A command whose caller is killed (a harness's timeout) lets go of its
/// VM: the command is ended inside it, its count goes back to none, and
/// the VM sleeps after the idle time as if it had ended by itself.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_killed_command_lets_its_vm_sleep() {
    use std::io::{Read, Write};
    let w = world(MockDriver::new(), true).await;
    w.vm.run().unwrap();
    let id = w.vm.assign(&isolation("thr_01JD0000000000000000000001"), &w.folder("thr_01JD0000000000000000000001")).unwrap();
    let marker = w.folder("thr_01JD0000000000000000000001").join("started");
    let socket = w.vm.exec_socket();
    let script = format!("echo $$ > {}; sleep 120", marker.display());
    let request = Request { vm: id.clone(), argv: vec!["/bin/sh".into(), "-c".into(), script], cwd: String::new(), env: Default::default() };
    // The caller, as the shim would be: its request, its input's end, then
    // killed while the command runs.
    let mut caller = std::os::unix::net::UnixStream::connect(&socket).unwrap();
    caller.write_all(&pill_proto::vm::exec::frame(pill_proto::vm::exec::REQUEST, &serde_json::to_vec(&request).unwrap())).unwrap();
    caller.write_all(&pill_proto::vm::exec::frame(pill_proto::vm::exec::STDIN_END, &[])).unwrap();
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !marker.exists() && std::time::Instant::now() < until {
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    let pid: i32 = std::fs::read_to_string(&marker).unwrap().trim().parse().unwrap();
    assert!(w.vm.report().active[0].idle_since.is_none(), "counted as running");
    caller.shutdown(std::net::Shutdown::Both).unwrap();
    let mut rest = Vec::new();
    let _ = caller.read_to_end(&mut rest);
    drop(caller);
    // Let go: idle again, and the command in it ended.
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while w.vm.report().active[0].idle_since.is_none() && std::time::Instant::now() < until {
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert!(w.vm.report().active[0].idle_since.is_some(), "the killed command still holds its VM");
    let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while alive(pid) && std::time::Instant::now() < until {
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert!(!alive(pid), "the command outlived its caller");
    // And it sleeps after the idle time.
    w.clock.advance(6 * 60_000);
    w.vm.tick().await;
    assert_eq!(w.vm.report().active[0].state, VmState::Sleeping);
}

/// A job for a thread is refused on the machine when the hub says the
/// thread is isolated, and when the thread has a VM here though the hub
/// did not say so.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_job_never_runs_on_the_machine_for_an_isolated_thread() {
    use pill_proto::wire::RunJob;
    let w = world(MockDriver::new(), true).await;
    w.vm.run().unwrap();
    let order = |thread: &str, isolated: bool| RunJob {
        job: "job_01JD0000000000000000000001".parse().unwrap(),
        thread: thread.parse().unwrap(),
        command: "echo hi".into(),
        isolated,
        env: Default::default(),
        folder: None,
        remote: false,
    };
    let plain = "thr_01JD000000000000000000000B";
    let boxed = "thr_01JD000000000000000000000C";
    // A thread with no VM, not said to be isolated: it runs.
    assert_eq!(pill_node::jobs::refusal(&order(plain, false), &w.vm), None);
    // The hub says it is isolated: refused, VM or not.
    assert_eq!(pill_node::jobs::refusal(&order(plain, true), &w.vm), Some(pill_node::jobs::ISOLATED));
    // A thread with a VM here: refused though the hub did not say so.
    let folder = w.folder(boxed);
    w.vm.assign(&isolation(boxed), &folder).unwrap();
    assert_eq!(pill_node::jobs::refusal(&order(boxed, false), &w.vm), Some(pill_node::jobs::ISOLATED));
    assert_eq!(pill_node::jobs::refusal(&order(boxed, true), &w.vm), Some(pill_node::jobs::ISOLATED));
    // Nothing was booted for it: the refusal runs nothing.
    assert!(w.driver.did().is_empty());
}

fn boots(w: &World, id: &str) -> usize {
    w.driver.did().iter().filter(|d| matches!(d, Did::Boot { id: booted, .. } if booted == id)).count()
}

fn state_of(w: &World, id: &str) -> VmState {
    w.vm.report().active.iter().find(|vm| vm.id == id).map(|vm| vm.state).unwrap()
}

/// How long a boot takes that is to be looked at while it goes on, in
/// milliseconds: long past any look at it, on a busy machine too.
const BOOT_LOOKED_AT_MS: u64 = 2_000;

/// Waits until `id` boots, which takes it [`BOOT_LOOKED_AT_MS`].
async fn until_booting(w: &World, id: &str) {
    let by = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while state_of(w, id) != VmState::Booting {
        assert!(std::time::Instant::now() < by, "it was not seen to boot: {:?}, {:?}", state_of(w, id), w.driver.did());
        tokio::time::sleep(std::time::Duration::from_millis(2)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_vm_boots_with_the_members_cpus() {
    let w = world(MockDriver::new(), true).await;
    w.vm.run().unwrap();
    w.vm.configure(VmSettings { cpus: 3, ..VmSettings::default() }).await.unwrap();
    let key = "thr_01JD0000000000000000000011";
    let id = w.vm.assign(&isolation(key), &w.folder(key)).unwrap();
    run_in(&w.vm, &id, "true").await;
    assert!(w.driver.did().iter().any(|d| matches!(d, Did::Boot { id: booted, cpus: 3, .. } if *booted == id)), "{:?}", w.driver.did());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn at_the_cap_the_longest_idle_vm_sleeps_to_make_room() {
    let w = world(MockDriver::new(), true).await;
    w.vm.run().unwrap();
    w.vm.configure(VmSettings { max_vms: 2, ..VmSettings::default() }).await.unwrap();
    let keys = ["thr_01JD0000000000000000000021", "thr_01JD0000000000000000000022", "thr_01JD0000000000000000000023"];
    let ids: Vec<String> = keys.iter().map(|k| w.vm.assign(&isolation(k), &w.folder(k)).unwrap()).collect();
    run_in(&w.vm, &ids[0], "true").await;
    w.clock.advance(1_000);
    run_in(&w.vm, &ids[1], "true").await;
    w.clock.advance(1_000);
    // A third: the first has waited longest, so it sleeps.
    let (said, code) = run_in(&w.vm, &ids[2], "echo third").await;
    assert_eq!((said.as_str(), code), ("third\n", 0));
    assert!(w.driver.did().contains(&Did::Save { id: ids[0].clone() }), "{:?}", w.driver.did());
    assert_eq!(state_of(&w, &ids[0]), VmState::Sleeping);
    assert_eq!(state_of(&w, &ids[1]), VmState::Running);
    assert_eq!(state_of(&w, &ids[2]), VmState::Running);
    assert_eq!(w.vm.report().active.iter().filter(|vm| vm.awake()).count(), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn at_the_cap_with_every_vm_busy_a_wake_is_refused() {
    let w = world(MockDriver::new(), true).await;
    w.vm.run().unwrap();
    w.vm.configure(VmSettings { max_vms: 1, ..VmSettings::default() }).await.unwrap();
    let (a_key, b_key) = ("thr_01JD0000000000000000000031", "thr_01JD0000000000000000000032");
    let a = w.vm.assign(&isolation(a_key), &w.folder(a_key)).unwrap();
    let b = w.vm.assign(&isolation(b_key), &w.folder(b_key)).unwrap();
    run_in(&w.vm, &a, "true").await;
    // A command runs in the first (held as the exec socket holds it).
    w.vm.begin(&a);
    let err = match w.vm.connect(&b).await {
        Ok(_) => panic!("a second VM started past the cap"),
        Err(err) => format!("{err:#}"),
    };
    assert!(err.contains("runs at most 1 VM at once"), "{err}");
    assert_eq!(boots(&w, &b), 0);
    assert_eq!(state_of(&w, &a), VmState::Running);
    assert_eq!(state_of(&w, &b), VmState::Sleeping);
    // Once it is done, the second may start and the first sleeps.
    w.vm.end(&a);
    w.clock.advance(1_000);
    run_in(&w.vm, &b, "true").await;
    assert_eq!(boots(&w, &b), 1);
    assert_eq!(state_of(&w, &a), VmState::Sleeping);
    // Two at once say VMs.
    w.vm.configure(VmSettings { max_vms: 2, ..w.vm.settings() }).await.unwrap();
    let c_key = "thr_01JD0000000000000000000033";
    let c = w.vm.assign(&isolation(c_key), &w.folder(c_key)).unwrap();
    run_in(&w.vm, &a, "true").await;
    w.vm.begin(&a);
    w.vm.begin(&b);
    let err = match w.vm.connect(&c).await {
        Ok(_) => panic!("a third VM started past the cap"),
        Err(err) => format!("{err:#}"),
    };
    assert!(err.contains("runs at most 2 VMs at once"), "{err}");
    w.vm.end(&a);
    w.vm.end(&b);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_lower_cap_puts_idle_vms_above_it_to_sleep() {
    let w = world(MockDriver::new(), true).await;
    w.vm.run().unwrap();
    w.vm.configure(VmSettings { max_vms: 3, ..VmSettings::default() }).await.unwrap();
    let keys = ["thr_01JD0000000000000000000041", "thr_01JD0000000000000000000042", "thr_01JD0000000000000000000043"];
    let ids: Vec<String> = keys.iter().map(|k| w.vm.assign(&isolation(k), &w.folder(k)).unwrap()).collect();
    for id in &ids {
        run_in(&w.vm, id, "true").await;
        w.clock.advance(1_000);
    }
    assert_eq!(w.vm.report().active.iter().filter(|vm| vm.awake()).count(), 3);
    // The newest is busy: the two idle ones sleep, oldest first, and the busy one keeps running.
    w.vm.begin(&ids[2]);
    w.vm.configure(VmSettings { max_vms: 1, ..w.vm.settings() }).await.unwrap();
    assert_eq!(state_of(&w, &ids[0]), VmState::Sleeping);
    assert_eq!(state_of(&w, &ids[1]), VmState::Sleeping);
    assert_eq!(state_of(&w, &ids[2]), VmState::Running);
    w.vm.end(&ids[2]);
}

/// The drivers a machine may use are tried in order: the first that can run
/// a VM takes the boots; with none, the reason shown is the most telling
/// (the hardware or a permission before "not installed").
#[tokio::test]
async fn the_first_driver_that_can_run_a_vm_is_the_one_used() {
    use pill_node::vm::driver::MicroVmDriver;
    use pill_node::vm::{Chain, NoDriver};
    let not_installed = MockDriver { unavailable: Some(pill_node::vm::linux::NO_RUNTIME.into()), ..MockDriver::new() };
    let works = MockDriver { can_save: false, net: None, net_missing: true, ..MockDriver::new() };
    let chain = Chain::new(vec![Arc::new(not_installed.clone()), Arc::new(works), Arc::new(NoDriver)]);
    let probe = chain.probe().await;
    assert!(probe.available);
    assert!(!chain.can_save() && chain.net_program().is_none() && chain.net_program_missing(), "the second driver's answers are the chain's");

    let no_hardware = MockDriver { unavailable: Some(pill_node::vm::linux::NO_HARDWARE.into()), ..MockDriver::new() };
    let chain = Chain::new(vec![Arc::new(not_installed.clone()), Arc::new(no_hardware), Arc::new(NoDriver)]);
    assert_eq!(chain.probe().await.reason.as_deref(), Some(pill_node::vm::linux::NO_HARDWARE));
    let chain = Chain::new(vec![Arc::new(not_installed), Arc::new(NoDriver)]);
    assert_eq!(chain.probe().await.reason.as_deref(), Some(pill_node::vm::linux::NO_RUNTIME));
    let chain = Chain::new(vec![Arc::new(NoDriver)]);
    assert!(!chain.probe().await.available);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_vm_has_the_network_it_is_given_never_wider_than_the_nodes_and_boots_again_when_it_changes() {
    use pill_proto::vm::VmNetwork;
    let driver = MockDriver { net: Some(PathBuf::from("/opt/pill/pill-vm-net")), ..MockDriver::new() };
    let w = world(driver, true).await;
    w.vm.run().unwrap();
    let key = "thr_01JD000000000000000000000N";
    let folder = w.folder(key);
    let last = |w: &World| w.driver.networks.lock().unwrap().last().cloned().expect("a boot");
    // No word from the hub: the node's own setting, on (LAN, no tailnet).
    let id = w.vm.assign(&isolation(key), &folder).unwrap();
    run_in(&w.vm, &id, "true").await;
    let (net, cmdline) = last(&w);
    let net = net.expect("a network device");
    assert!((net.lan, net.tailnet) == (true, false) && net.program == Path::new("/opt/pill/pill-vm-net"), "{net:?}");
    assert!(net.mac.starts_with("02:") && net.log.starts_with(w.scratch.0.join("vm")), "{net:?}");
    assert!(cmdline.ends_with(" pill.net=1"), "{cmdline}");
    assert_eq!(w.vm.report().active[0].network, Some(VmNetwork::default()));

    // Off for its thread: it boots again, the old one written out first,
    // with loopback only.
    w.vm.assign(&Isolation { network: Some(VmNetwork::OFF), ..isolation(key) }, &folder).unwrap();
    run_in(&w.vm, &id, "true").await;
    assert_eq!(boots(&w, &id), 2);
    assert!(w.driver.did().contains(&Did::Sync { id: id.clone() }) && w.driver.did().contains(&Did::Stop { id: id.clone() }), "{:?}", w.driver.did());
    let (net, cmdline) = last(&w);
    assert!(net.is_none() && !cmdline.contains("pill.net"), "{net:?} {cmdline}");
    assert_eq!(w.vm.report().active[0].network, Some(VmNetwork::OFF));
    // The same again: no new boot.
    run_in(&w.vm, &id, "true").await;
    assert_eq!(boots(&w, &id), 2);

    // A turn asking for the tailnet never gets more than the node gives.
    w.vm.assign(&Isolation { network: Some(VmNetwork { on: true, lan: true, tailnet: true }), ..isolation(key) }, &folder).unwrap();
    run_in(&w.vm, &id, "true").await;
    let (net, _) = last(&w);
    let net = net.expect("on again");
    assert_eq!((net.lan, net.tailnet), (true, false));
    let mac = net.mac;

    // Asleep with its state saved, then its network changes: that state
    // holds the old device, so it boots cold.
    w.clock.advance(6 * 60_000);
    w.vm.tick().await;
    assert_eq!(state_of(&w, &id), VmState::Sleeping);
    w.vm.assign(&Isolation { network: Some(VmNetwork { on: true, lan: false, tailnet: false }), ..isolation(key) }, &folder).unwrap();
    run_in(&w.vm, &id, "true").await;
    assert!(matches!(w.driver.did().iter().rev().find(|d| matches!(d, Did::Boot { .. })), Some(Did::Boot { restored: false, .. })), "{:?}", w.driver.did());
    let net = last(&w).0.expect("on");
    assert_eq!((net.lan, net.tailnet), (false, false));
    assert_eq!(net.mac, mac, "the same address for the VM's whole life");
}

/// A VM whose network changed while it slept has its state's mark taken off, once
/// its folder has been looked at: where a VMM left a link for the state, the VM does
/// not boot and nothing goes where the link leads; with its own state back it boots
/// cold, never with the network it had.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_changed_network_takes_nothing_from_where_a_link_for_the_state_leads() {
    use pill_node::vm::driver::SAVED;
    use pill_proto::vm::VmNetwork;
    let driver = MockDriver { net: Some(PathBuf::from("/opt/pill/pill-vm-net")), ..MockDriver::new() };
    let w = world(driver, true).await;
    w.vm.run().unwrap();
    let key = "thr_01JD000000000000000000000N";
    let folder = w.folder(key);
    let id = w.vm.assign(&isolation(key), &folder).unwrap();
    run_in(&w.vm, &id, "true").await;
    w.clock.advance(6 * 60_000);
    w.vm.tick().await;
    assert_eq!(state_of(&w, &id), VmState::Sleeping);
    let instance = w.scratch.0.join("vm").join("instances").join(&id);
    let (state, aside, outside) = (instance.join("state"), instance.join("aside"), w.scratch.0.join("outside"));
    assert!(state.join(SAVED).exists(), "it slept with its state saved");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join(SAVED), "not the VM's").unwrap();
    std::fs::rename(&state, &aside).unwrap();
    std::os::unix::fs::symlink(&outside, &state).unwrap();

    w.vm.assign(&Isolation { network: Some(VmNetwork::OFF), ..isolation(key) }, &folder).unwrap();
    let boots_before = boots(&w, &id);
    let (socket, vm) = (w.vm.exec_socket(), id.clone());
    let ran = tokio::task::spawn_blocking(move || {
        let request = Request { vm, argv: vec!["/bin/true".into()], cwd: String::new(), env: Default::default() };
        exec::run(&socket, &request, std::io::empty(), &mut std::io::sink(), &mut std::io::sink()).map(|exit| exit.shell_code())
    })
    .await
    .unwrap();
    assert!(!matches!(ran, Ok(0)), "{ran:?}");
    assert_eq!(boots(&w, &id), boots_before, "it was booted");
    assert_eq!(std::fs::read_to_string(outside.join(SAVED)).unwrap(), "not the VM's");

    std::fs::remove_file(&state).unwrap();
    std::fs::rename(&aside, &state).unwrap();
    run_in(&w.vm, &id, "true").await;
    assert!(matches!(w.driver.did().iter().rev().find(|d| matches!(d, Did::Boot { .. })), Some(Did::Boot { restored: false, .. })), "{:?}", w.driver.did());
    assert!(w.driver.networks.lock().unwrap().last().cloned().expect("a boot").0.is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_driver_that_gives_no_network_device_boots_loopback_only_and_says_so() {
    use pill_proto::vm::VmNetwork;
    let w = world(MockDriver { net: None, ..MockDriver::new() }, true).await;
    w.vm.run().unwrap();
    let key = "thr_01JD000000000000000000000O";
    let id = w.vm.assign(&isolation(key), &w.folder(key)).unwrap();
    run_in(&w.vm, &id, "true").await;
    let (net, cmdline) = w.driver.networks.lock().unwrap().last().cloned().unwrap();
    assert!(net.is_none() && !cmdline.contains("pill.net"));
    assert_eq!(w.vm.report().active[0].network, Some(VmNetwork::OFF));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_vm_that_crashes_mid_command_ends_that_command_and_boots_again_on_the_next() {
    let w = world(MockDriver::new(), true).await;
    w.vm.run().unwrap();
    let key = "thr_01JD000000000000000000000C";
    let id = w.vm.assign(&isolation(key), &w.folder(key)).unwrap();
    run_in(&w.vm, &id, "true").await;
    // A long command, then the VM dies under it.
    let socket = w.vm.exec_socket();
    let request = Request { vm: id.clone(), argv: vec!["/bin/sh".into(), "-c".into(), "sleep 30".into()], cwd: String::new(), env: Default::default() };
    let long = tokio::task::spawn_blocking(move || {
        let started = std::time::Instant::now();
        let exit = exec::run(&socket, &request, std::io::empty(), &mut Vec::new(), &mut Vec::new());
        (exit, started.elapsed())
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while w.vm.report().active.iter().all(|a| a.idle_since.is_some()) {
        assert!(std::time::Instant::now() < deadline, "the long command never started");
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    w.driver.crash();
    let (exit, took) = long.await.unwrap();
    assert!(took < std::time::Duration::from_secs(10), "the command waited on a dead VM for {took:?}");
    assert!(exit.as_ref().map_or(true, |e| e.shell_code() != 0), "a crashed command said it succeeded: {exit:?}");
    // The next command boots it again, and runs.
    let (out, code) = run_in(&w.vm, &id, "echo again").await;
    assert_eq!((out.trim(), code), ("again", 0));
    assert_eq!(boots(&w, &id), 2);
    assert_eq!(state_of(&w, &id), VmState::Running);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_driver_is_never_switched_under_a_vm_and_each_vm_sleeps_as_its_own_driver_can() {
    use pill_node::vm::driver::MicroVmDriver;
    use pill_node::vm::{Chain, NoDriver};
    use pill_proto::vm::VmDriverKind;
    // libkrun first (cannot save), then VZ (can).
    let krun = MockDriver { can_save: false, named: Some(VmDriverKind::Libkrun), ..MockDriver::new() };
    let vz = MockDriver { can_save: true, named: Some(VmDriverKind::VirtualizationFramework), ..MockDriver::new() };
    let chain = Arc::new(Chain::new(vec![Arc::new(krun.clone()), Arc::new(vz.clone()), Arc::new(NoDriver)]));
    let scratch = Scratch::new();
    install_image(&scratch.0);
    let clock = Arc::new(ManualClock::at(1_000_000));
    let vm = VmManager::new(&scratch.0, chain.clone(), clock.clone(), PathBuf::from("/usr/local/bin/pill-node"));
    vm.probe().await;
    vm.run().unwrap();
    let folder = scratch.0.join("threads").join("thr_01JD000000000000000000000B");
    std::fs::create_dir_all(&folder).unwrap();
    let id = vm.assign(&isolation("thr_01JD000000000000000000000B"), &folder).unwrap();
    run_in(&vm, &id, "true").await;
    assert!(matches!(krun.did().first(), Some(Did::Boot { restored: false, .. })), "{:?}", krun.did());

    // libkrun goes away (a probe that timed out, an update) while the VM runs:
    // the chain keeps it, and says it cannot run new ones.
    krun.set_down(true);
    let probe = vm.probe().await;
    assert!(!probe.available);
    assert_eq!(chain.kind(), VmDriverKind::Libkrun, "never switched under a VM that is awake");

    // It sleeps as its own driver can: written out, then stopped, never
    // "saved" because the chain's choice could save.
    clock.advance(6 * 60_000);
    vm.tick().await;
    assert_eq!(vm.report().active[0].state, VmState::Sleeping);
    assert_eq!(krun.did()[1..], [Did::Sync { id: id.clone() }, Did::Stop { id: id.clone() }]);
    assert!(vz.did().is_empty());

    // Asleep, nothing holds the choice: the next probe takes VZ, and the VM
    // boots cold there. VZ can save it, so its next sleep does.
    assert!(vm.probe().await.available);
    assert_eq!(chain.kind(), VmDriverKind::VirtualizationFramework);
    run_in(&vm, &id, "true").await;
    assert!(matches!(vz.did().first(), Some(Did::Boot { restored: false, .. })), "{:?}", vz.did());
    clock.advance(6 * 60_000);
    vm.tick().await;
    assert_eq!(vz.did()[1..], [Did::Sync { id: id.clone() }, Did::Save { id: id.clone() }]);

    // A node started again with libkrun back: the VM asleep with VZ's state
    // makes VZ the choice, so it is restored, not booted cold.
    krun.set_down(false);
    let again = Arc::new(Chain::new(vec![Arc::new(krun.clone()), Arc::new(vz.clone()), Arc::new(NoDriver)]));
    let restarted = VmManager::new(&scratch.0, again.clone(), clock.clone(), PathBuf::from("/usr/local/bin/pill-node"));
    assert!(restarted.probe().await.available);
    assert_eq!(again.kind(), VmDriverKind::VirtualizationFramework, "the driver that saved the sleeping VM's state");
    // With nothing saved, libkrun (first) is the choice again.
    let fresh = Scratch::new();
    install_image(&fresh.0);
    let plain = Arc::new(Chain::new(vec![Arc::new(krun.clone()), Arc::new(vz.clone()), Arc::new(NoDriver)]));
    let other = VmManager::new(&fresh.0, plain.clone(), clock.clone(), PathBuf::from("/usr/local/bin/pill-node"));
    assert!(other.probe().await.available);
    assert_eq!(plain.kind(), VmDriverKind::Libkrun);
}

// --- a whole harness in the VM (Card 6) ---------------------------------------

/// `pill-node vm-exec --harness` against the mock VM, as a harness's
/// launcher runs it, with the VM's egress proxy: its output, its exit code.
fn harness_cmd(vm: &Arc<VmManager>, key: &str, id: &str, extra: &[&str], argv: &[&str]) -> std::process::Command {
    harness_cmd_at(&vm.exec_socket(), Path::new(&vm.env_for(key).unwrap()["PILL_VM_EGRESS"]), id, extra, argv)
}

/// [`harness_cmd`] of the node whose exec socket is `socket`.
fn harness_cmd_at(socket: &Path, egress: &Path, id: &str, extra: &[&str], argv: &[&str]) -> std::process::Command {
    let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_pill-node"));
    cmd.arg("vm-exec").arg("--socket").arg(socket).arg("--vm").arg(id).arg("--harness").arg("--egress").arg(egress).args(extra).arg("--").args(argv);
    cmd.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
    // None of the machine's own model settings: each test names its own.
    without_the_machines_own(&mut cmd);
    cmd
}

fn without_the_machines_own(cmd: &mut std::process::Command) {
    for var in ["ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN", "ANTHROPIC_BASE_URL", "CLAUDE_CODE_OAUTH_TOKEN", "OPENAI_API_KEY", "OPENAI_BASE_URL", "GEMINI_API_KEY", "GOOGLE_API_KEY", "PILL_MODEL_KEY", "META_API_KEY", "CODEX_HOME", "CLAUDE_CONFIG_DIR", "PILL_VM_WHOLE_HARNESS"] {
        cmd.env_remove(var);
    }
    // Nor the person's own sign-ins.
    cmd.env("HOME", "/nonexistent");
}

/// Whether the process is there, and not only waiting to be reaped. Where there
/// is a /proc, it alone says: a process reaped between two questions would be
/// there for the first and unreadable for the second. One being reaped is a
/// zombie (`Z`), then dead (`X`), then not there.
fn alive(pid: i32) -> bool {
    match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        Ok(stat) => !stat.contains(") Z ") && !stat.contains(") X "),
        Err(_) if cfg!(target_os = "linux") => false,
        // SAFETY: kill(2) with signal 0 only asks whether the process is there.
        Err(_) => unsafe { libc::kill(pid, 0) == 0 },
    }
}

/// A program at `at` that runs `script`.
fn program(at: &Path, script: &str) {
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    write_executable(at, format!("#!/bin/sh\n{script}\n"));
}

/// The machine's own harness, found every way one is: each start of it is a
/// line of `ran`.
struct OnTheMachine {
    bin: PathBuf,
    ran: PathBuf,
}

impl OnTheMachine {
    fn new(w: &World) -> Self {
        let (bin, ran) = (w.scratch.0.join("machine-bin"), w.scratch.0.join("ran-on-the-machine"));
        for name in ["claude", "codex", "no-such-harness-pill"] {
            program(&bin.join(name), &format!("echo \"{name} $*\" >> {}", ran.display()));
        }
        Self { bin, ran }
    }

    /// Where `cmd` would find it: on its `PATH`, by its variable, and as the
    /// launchers of an earlier node named it.
    fn offered_to<'a>(&self, cmd: &'a mut std::process::Command) -> &'a mut std::process::Command {
        let path = std::env::join_paths(std::iter::once(self.bin.clone()).chain(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()))).unwrap();
        cmd.env("PATH", path).env("CLAUDE_CODE_EXECUTABLE", self.bin.join("claude")).env("CODEX_EXECUTABLE", self.bin.join("codex"))
    }

    fn never_ran(&self) {
        assert!(!self.ran.exists(), "the machine's own harness ran for an isolated thread: {}", std::fs::read_to_string(&self.ran).unwrap());
    }
}

/// A run that holds a credential the proxy can carry: pill's gateway as the
/// machine names it (nothing listens there; these runs never call it).
fn with_route(cmd: &mut std::process::Command) -> &mut std::process::Command {
    cmd.env("ANTHROPIC_BASE_URL", "http://127.0.0.1:9").env("ANTHROPIC_AUTH_TOKEN", "turn-token")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_whole_harness_runs_in_the_vm_with_its_input_output_exit_and_mode() {
    use std::io::Write;
    let w = world(MockDriver::new(), true).await;
    w.vm.run().unwrap();
    let key = "thr_01JD0000000000000000000011";
    let folder = w.folder(key);
    let id = w.vm.assign(&isolation(key), &folder).unwrap();
    let env = w.vm.env_for(key).unwrap();
    // What a launcher reads: the exec socket, the proxy's place, the mode file.
    assert_eq!(env["PILL_VM_SOCKET"], w.vm.exec_socket().to_string_lossy());
    assert!(env["PILL_VM_EGRESS"].ends_with(&format!("{id}/egress/proxy.sock")), "{}", env["PILL_VM_EGRESS"]);
    assert!(env["PILL_VM_MODE_FILE"].ends_with(&format!("{id}/harness-mode.json")));
    // Before any harness ran whole: the shell's commands alone.
    assert_eq!(w.vm.isolation_mode(key).unwrap().mode, exec::IsolationMode::Shell);

    let mode = env["PILL_VM_MODE_FILE"].clone();
    let mut cmd = harness_cmd(&w.vm, key, &id, &["--mode-file", &mode], &["sh", "-c", "read line; echo \"got $line in $(pwd)\"; echo to-err >&2; exit 5"]);
    with_route(&mut cmd).current_dir(&folder);
    let said = tokio::task::spawn_blocking(move || {
        let mut child = cmd.spawn().unwrap();
        child.stdin.take().unwrap().write_all(b"hello\n").unwrap();
        child.wait_with_output().unwrap()
    })
    .await
    .unwrap();
    let out = String::from_utf8_lossy(&said.stdout);
    assert!(out.contains(&format!("got hello in {}", std::fs::canonicalize(&folder).unwrap().display())) || out.contains(&format!("got hello in {}", folder.display())), "{out}");
    assert!(String::from_utf8_lossy(&said.stderr).contains("to-err"));
    assert_eq!(said.status.code(), Some(5));
    let record = w.vm.isolation_mode(key).unwrap();
    assert_eq!((record.mode, record.harness.as_str()), (exec::IsolationMode::Harness, "sh"));
}

/// A harness the guest does not have does not run: not on the machine, whatever
/// names one there (an earlier node's launcher does, by `--fallback`).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_harness_the_guest_lacks_does_not_run_at_all() {
    use std::io::Write;
    let w = world(MockDriver::new(), true).await;
    w.vm.run().unwrap();
    let key = "thr_01JD0000000000000000000012";
    let id = w.vm.assign(&isolation(key), &w.folder(key)).unwrap();
    let mode = w.vm.env_for(key).unwrap()["PILL_VM_MODE_FILE"].clone();
    let machine = OnTheMachine::new(&w);
    let there = machine.bin.join("no-such-harness-pill");
    for extra in [vec!["--mode-file", &mode], vec!["--fallback", there.to_str().unwrap(), "--mode-file", &mode]] {
        // What an earlier run left says nothing of this one.
        std::fs::write(&mode, br#"{"mode":"harness","harness":"claude","at":1}"#).unwrap();
        let mut cmd = harness_cmd(&w.vm, key, &id, &extra, &["no-such-harness-pill", "-"]);
        with_route(&mut cmd);
        cmd.env("CLAUDE_CODE_EXECUTABLE", &there);
        let said = tokio::task::spawn_blocking(move || {
            let mut child = cmd.spawn().unwrap();
            // It may be gone before it reads any.
            let _ = child.stdin.take().unwrap().write_all(b"the whole prompt\n");
            child.wait_with_output().unwrap()
        })
        .await
        .unwrap();
        let why = String::from_utf8_lossy(&said.stderr);
        assert_eq!((said.status.code(), said.stdout.as_slice()), (Some(127), b"".as_slice()), "{why}");
        assert!(why.contains("not installed in the thread's Isolated VM") && why.contains("never runs on this machine itself"), "{why}");
        assert!(!Path::new(&mode).exists(), "nothing says a harness ran");
        machine.never_ran();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_signal_to_the_harness_launcher_reaches_the_harness_in_the_vm() {
    use std::io::{BufRead, BufReader};
    let w = world(MockDriver::new(), true).await;
    w.vm.run().unwrap();
    let key = "thr_01JD0000000000000000000013";
    let id = w.vm.assign(&isolation(key), &w.folder(key)).unwrap();
    let mut cmd = harness_cmd(&w.vm, key, &id, &[], &["sh", "-c", "trap 'echo got-term; exit 9' TERM; echo ready; while :; do sleep 0.1; done"]);
    with_route(&mut cmd);
    let (code, out) = tokio::task::spawn_blocking(move || {
        let mut child = cmd.spawn().unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        assert_eq!(lines.next().unwrap().unwrap(), "ready");
        // SAFETY: a plain kill(2) of the child this test started.
        unsafe { libc::kill(child.id() as i32, libc::SIGTERM) };
        let rest: Vec<String> = lines.map_while(Result::ok).collect();
        (child.wait().unwrap().code(), rest.join("\n"))
    })
    .await
    .unwrap();
    assert_eq!(out, "got-term");
    assert_eq!(code, Some(9));
    // Cancelled outright (SIGKILL): the harness in the VM ends too, and
    // lets go of its VM.
    let marker = w.folder(key).join("pid");
    let script = format!("echo $$ > {}; while :; do sleep 0.1; done", marker.display());
    let mut cmd = harness_cmd(&w.vm, key, &id, &[], &["sh", "-c", &script]);
    let mut child = with_route(&mut cmd).spawn().unwrap();
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !marker.exists() && std::time::Instant::now() < until {
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    let pid: i32 = std::fs::read_to_string(&marker).unwrap().trim().parse().unwrap();
    child.kill().unwrap();
    let _ = child.wait();
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while alive(pid) && std::time::Instant::now() < until {
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert!(!alive(pid), "the harness outlived its cancelled run");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_harness_in_the_vm_gets_placeholders_and_the_proxy_keeps_the_credentials() {
    use std::io::{BufRead, BufReader, Read, Write};
    let w = world(MockDriver::new(), true).await;
    w.vm.run().unwrap();
    let key = "thr_01JD0000000000000000000014";
    let id = w.vm.assign(&isolation(key), &w.folder(key)).unwrap();
    let egress = w.vm.env_for(key).unwrap()["PILL_VM_EGRESS"].clone();
    let mut cmd = harness_cmd(
        &w.vm,
        key,
        &id,
        &[],
        &["sh", "-c", "echo \"key=$ANTHROPIC_API_KEY base=$ANTHROPIC_BASE_URL no_proxy=$NO_PROXY gh=${GH_TOKEN:-none}\"; read wait; exit 0"],
    );
    cmd.env("ANTHROPIC_API_KEY", "sk-ant-the-real-one").env("GH_TOKEN", "ghp-real").env("NO_PROXY", "localhost");
    let egress_path = PathBuf::from(&egress);
    let (line, refused, unknown, code) = tokio::task::spawn_blocking(move || {
        let mut child = cmd.spawn().unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let line = lines.next().unwrap().unwrap();
        // While it runs, its proxy listens; a request without this run's
        // placeholder, or for no route, gets nothing.
        let ask = |request: &str| {
            let mut s = std::os::unix::net::UnixStream::connect(&egress_path).unwrap();
            s.write_all(request.as_bytes()).unwrap();
            let mut answer = String::new();
            let _ = s.read_to_string(&mut answer);
            answer
        };
        let refused = ask("GET /anthropic/v1/models HTTP/1.1\r\nhost: x\r\nx-api-key: guessed\r\nconnection: close\r\n\r\n");
        let unknown = ask("GET http://169.254.169.254/latest/meta-data HTTP/1.1\r\nhost: 169.254.169.254\r\nconnection: close\r\n\r\n");
        child.stdin.take().unwrap().write_all(b"done\n").unwrap();
        (line, refused, unknown, child.wait().unwrap().code())
    })
    .await
    .unwrap();
    assert!(line.starts_with("key=pill-vm-anthropic-") && line.contains("base=http://192.168.127.1:7422/anthropic") && line.contains("no_proxy=localhost,192.168.127.1 ") && line.ends_with("gh=none"), "{line}");
    assert!(!line.contains("sk-ant-the-real-one"));
    assert!(refused.starts_with("HTTP/1.1 403"), "{refused}");
    assert!(unknown.starts_with("HTTP/1.1 403"), "{unknown}");
    assert!(!refused.contains("sk-ant") && !unknown.contains("sk-ant"));
    assert_eq!(code, Some(0));
    // Gone with its run.
    assert!(!PathBuf::from(&egress).exists());
}

/// What one of the harnesses beside Claude Code and Codex is on this machine: its
/// home, with real credentials in it, and what is to become of a request of its.
struct Kind {
    /// Its program, and how it is signed in.
    name: &'static str,
    on: &'static str,
    args: Vec<String>,
    env: Vec<(&'static str, String)>,
    /// Asked of the proxy as the guest does, and what is to reach its upstream.
    asks: &'static str,
    header: &'static str,
    sent: &'static str,
    /// The real credential, as it is to arrive.
    arrives: String,
    /// What is in none of the guest's files, variables or arguments.
    secrets: Vec<&'static str>,
    /// What is in them.
    holds: Vec<&'static str>,
}

/// Every one of them, its models at `upstream`, its home below `home`.
fn kinds(home: &Path, upstream: &str) -> Vec<Kind> {
    let write = |place: &str, body: String| {
        let at = home.join(place);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(&at, body).unwrap();
        at.to_string_lossy().into_owned()
    };
    let at = |place: &str| home.join(place).to_string_lossy().into_owned();
    let far = 4_070_908_800_000i64;
    let provider = |npm: &str, base: &str| serde_json::json!({ "npm": npm, "options": { "baseURL": base, "apiKey": "{env:PILL_MODEL_KEY}", "headers": { "x": "a-header-secret" } }, "models": { "m": {} } });
    let gateway_config = write(
        "oc/api/opencode.json",
        serde_json::json!({
            "model": "{env:PILL_MODEL_PROVIDER}/m",
            "provider": { "pill": provider("@ai-sdk/anthropic", &format!("{upstream}/v1")), "pill-google": provider("@ai-sdk/google", &format!("{upstream}/v1beta")), "theirs": { "options": { "apiKey": "a-literal-key" } } },
            "mcp": { "x": { "command": ["/Users/ada/x"], "environment": { "K": "a-tool-secret" } } },
            "plugin": ["someone-elses-plugin"]
        })
        .to_string(),
    );
    let account_config = write("oc/account/opencode.json", serde_json::json!({ "autoupdate": false, "share": "disabled" }).to_string());
    write("oc-state/pill-opencode-grant.json", serde_json::json!({ "schema_version": 1, "id": "cred_pill_hub_x_v1", "account": "ada@example.com", "access": "oc-real-access", "expires": far, "server": "https://opencode.ai/console", "orgID": "org_1", "orgName": "Acme" }).to_string());
    let opencode = |config: &str| vec![("OPENCODE_CONFIG", config.to_owned()), ("OPENCODE_PASSWORD", "made-up-for-the-run".into()), ("OPENCODE_SERVER_PASSWORD", "made-up-for-the-run".into()), ("OPENCODE_SERVER_USERNAME", "opencode".into()), ("OPENCODE_CONFIG_CONTENT", r#"{"skills":["/shared/.pill-skills","https://skills.example/x"]}"#.into()), ("XDG_STATE_HOME", at("oc-state")), ("XDG_DATA_HOME", at("oc-data"))];
    let serve = || {
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        ["serve", "--port", &port.to_string(), "--hostname", "127.0.0.1"].map(str::to_owned).to_vec()
    };
    write("pi/extensions/pill.ts", "// the provider, from PILL_MODELS_AT".into());
    write("pi/settings.json", serde_json::json!({ "steeringMode": "all", "extensions": ["/Users/ada/ext.ts"], "apiKey": "a-pi-secret" }).to_string());
    let mends = write("made-for-the-run/zeron-history.mjs", "// mends its history".into());
    write("muse-api/muse/settings.json", serde_json::json!({ "schema_version": 1, "endpoint_transport": { "base_url": format!("{upstream}/v1"), "auth": "bearer" }, "mcpServers": { "x": { "command": "/Users/ada/x" } } }).to_string());
    write("muse-account/muse/settings.json", serde_json::json!({ "schema_version": 1 }).to_string());
    write("muse-account/muse/auth.json", serde_json::json!({ "schema_version": 1, "providers": { "meta": { "api_key": "mk-real" } } }).to_string());
    write("agy/antigravity-acp/acp_token.json", serde_json::json!({ "token": "ya29.real", "access_token": "ya29.real", "refresh_token": "", "client_id": "", "client_secret": "", "expiry": "2099-01-01T00:00:00Z" }).to_string());
    let provided = format!("model_provider = \"pill\"\n\n[model_providers.pill]\nname = \"OpenAI\"\nbase_url = \"{upstream}/v1\"\nenv_key = \"PILL_MODEL_KEY\"\nwire_api = \"responses\"\n");
    write("cs-api/config.toml", provided);
    write("cs-account/config.toml", "model_reasoning_effort = \"high\"\n".into());
    write("cs-account/auth.json", serde_json::json!({ "tokens": { "access_token": "cs-real-access", "refresh_token": "", "account_id": "acct-real" } }).to_string());
    write("grok/auth.json", serde_json::json!({ "https://sso.example::x": { "key": "another-issuers", "email": "ada@example.com" }, "https://auth.x.ai::c": { "key": "grok-real-access", "refresh_token": "grok-real-refresh", "oidc_issuer": "https://auth.x.ai", "user_id": "u-1", "expires_at": "2099-01-01T00:00:00Z" } }).to_string());
    // (An address left there from another provider, which gets nothing.)
    write("hermes/config.yaml", "# mine\nmodel:\n  provider: openrouter\n  default: acme/model-x\n  base_url: \"http://127.0.0.1:9/v1\"\nmcp_servers:\n  x:\n    command: /Users/ada/x\n    env:\n      K: a-tool-secret\n".into());
    write("hermes/.env", format!("OPENROUTER_API_KEY=or-real\nOPENROUTER_BASE_URL={upstream}/v1\n"));
    write("hermes-azure/config.yaml", "model:\n  provider: anthropic\n  base_url: https://acme.services.ai.azure.com/anthropic\n  key_env: CORP_CLAUDE\n".into());
    write("hermes/auth.json", serde_json::json!({ "credential_pool": { "openrouter": [{ "access_token": "a-pooled-secret" }] } }).to_string());
    write("devin-data/devin/credentials.toml", "windsurf_api_key = \"devin-real\"\napi_server_url = \"https://server.codeium.com\"\n".into());
    let bearer = "authorization: Bearer ";
    vec![
        Kind { name: "opencode", on: "the gateway", args: serve(), env: opencode(&gateway_config).into_iter().chain([("PILL_MODEL_KEY", "turn-token".into()), ("PILL_MODEL_PROVIDER", "pill".into())]).collect(), asks: "POST /opencode/v1/messages", header: "x-api-key: ", sent: "POST /v1/messages ", arrives: "x-api-key: turn-token".into(), secrets: vec!["turn-token", "a-header-secret", "a-literal-key", "a-tool-secret", "someone-elses-plugin", "skills.example"], holds: vec!["http://192.168.127.1:7422/opencode/v1beta", "XDG_DATA_HOME=/home/pill/.pill-harness/opencode/data", "made-up-for-the-run", "/shared/.pill-skills"] },
        Kind { name: "pi", on: "the gateway", args: ["--mode", "rpc", "--extension", &mends].map(str::to_owned).to_vec(), env: vec![("PILL_MODEL_KEY", "turn-token".into()), ("PILL_MODELS_AT", upstream.into()), ("PILL_MODEL_FORMAT", "responses".into()), ("PILL_TOOLS_AT", "127.0.0.1:1".into()), ("PILL_TOOLS_KEY", "the-tools-key".into()), ("PI_CODING_AGENT_DIR", at("pi"))], asks: "POST /pi/v1/responses", header: bearer, sent: "POST /v1/responses ", arrives: "authorization: Bearer turn-token".into(), secrets: vec!["turn-token", "the-tools-key", "a-pi-secret", "127.0.0.1:1", "/Users/ada"], holds: vec!["PILL_MODELS_AT=http://192.168.127.1:7422/pi", "the provider, from PILL_MODELS_AT", "mends its history", "--session-dir", "steeringMode"] },
        Kind { name: "muse", on: "the gateway", args: vec!["serve".into()], env: vec![("META_API_KEY", "turn-token".into()), ("XDG_CONFIG_HOME", at("muse-api")), ("TBH_CREDENTIAL_BACKEND", "file".into())], asks: "POST /muse/v1/responses", header: bearer, sent: "POST /v1/responses ", arrives: "authorization: Bearer turn-token".into(), secrets: vec!["turn-token", "/Users/ada"], holds: vec!["http://192.168.127.1:7422/muse/v1", "TBH_CREDENTIAL_BACKEND=file", "MUSE_EXPERIMENTAL_SESSION_MCP_ADMISSION=1"] },
        Kind { name: "antigravity", on: "the gateway", args: ["acp", "--disable-telemetry", "--gemini-dir", &at("agy")].map(str::to_owned).to_vec(), env: vec![("AGY_LLM_GATEWAY_API_KEY", "turn-token".into()), ("AGY_LLM_GATEWAY_URL", upstream.into()), ("AGY_LLM_GATEWAY_WIRE_PROTOCOL", "genai".into()), ("AGY_LLM_GATEWAY_HEADERS", "x: a-header-secret".into()), ("AGY_GATEWAY_HEADERS", "x: an-older-header".into()), ("AGY_ACP_ENABLE_GATEWAY_AUTH", "1".into()), ("GEMINI_HOME", at("agy"))], asks: "POST /antigravity/v1beta/models/m:streamGenerateContent", header: "x-goog-api-key: ", sent: "POST /v1beta/models/m:streamGenerateContent ", arrives: "x-goog-api-key: turn-token".into(), secrets: vec!["turn-token", "a-header-secret", "an-older-header", "ya29.real"], holds: vec!["AGY_ACP_ENABLE_GATEWAY_AUTH=1", "AGY_LLM_GATEWAY_WIRE_PROTOCOL=genai"] },
        Kind { name: "agy_acp_server", on: "its account", args: vec![], env: vec![("AGY_ACP_CCPA_BASE_URL", format!("{upstream}/r/a-path-secret")), ("AGY_LLM_GATEWAY_HEADERS", "x: a-header-secret".into()), ("AGY_GATEWAY_HEADERS", "x: an-older-header".into()), ("AGY_GATEWAY_URL", "http://an-older-gateway.example".into()), ("GEMINI_HOME", at("agy"))], asks: "POST /antigravity/v1internal:streamGenerateContent?alt=sse", header: bearer, sent: "POST /r/a-path-secret/v1internal:streamGenerateContent?alt=sse ", arrives: "authorization: Bearer ya29.real".into(), secrets: vec!["ya29.real", "a-path-secret", "a-header-secret", "an-older-header", "an-older-gateway"], holds: vec!["--uid=", "BEGIN CERTIFICATE", "HTTPS_PROXY=http://192.168.127.1:7422", "2099-01-01T00:00:00Z"] },
        Kind { name: "codex-security", on: "the gateway", args: vec!["app-server".into()], env: vec![("PILL_MODEL_KEY", "turn-token".into()), ("CODEX_HOME", at("cs-api"))], asks: "POST /codex/responses", header: bearer, sent: "POST /v1/responses ", arrives: "authorization: Bearer turn-token".into(), secrets: vec!["turn-token"], holds: vec!["base_url = \"http://192.168.127.1:7422/codex\"", "/.pill-harness/codex-security/state"] },
        // Those Pill does not ship, each where its settings name the address.
        Kind { name: "grok", on: "a key", args: vec!["agent".into(), "stdio".into()], env: vec![("XAI_API_KEY", "xai-real".into()), ("GROK_MODELS_BASE_URL", format!("{upstream}/v1")), ("GROK_HOME", at("no-grok")), ("GROK_AUTH_PROVIDER_COMMAND", "/Users/ada/mint".into())], asks: "POST /grok/responses", header: bearer, sent: "POST /v1/responses ", arrives: "authorization: Bearer xai-real".into(), secrets: vec!["xai-real", "/Users/ada", "GROK_AUTH_PROVIDER_COMMAND"], holds: vec!["GROK_MODELS_BASE_URL=http://192.168.127.1:7422/grok", "GROK_HOME=/home/pill/.pill-harness/grok"] },
        Kind { name: "grok", on: "its account", args: vec!["agent".into(), "stdio".into()], env: vec![("GROK_HOME", at("grok")), ("XAI_API_KEY", "xai-real".into()), ("GROK_CLI_CHAT_PROXY_BASE_URL", format!("{upstream}/v1"))], asks: "POST /grok/responses", header: bearer, sent: "POST /v1/responses ", arrives: "authorization: Bearer grok-real-access".into(), secrets: vec!["grok-real", "xai-real", "XAI_API_KEY", "another-issuers", "ada@example.com"], holds: vec!["\"auth_mode\":\"external\"", "GROK_CLI_CHAT_PROXY_BASE_URL=http://192.168.127.1:7422/grok", "https://auth.x.ai::c"] },
        Kind { name: "fx", on: "a key", args: vec!["acp".into()], env: vec![("AI_GATEWAY_API_KEY", "vck-real".into()), ("FX_GATEWAY_BASE_URL", upstream.into()), ("VERCEL_OIDC_TOKEN", "an-oidc-secret".into()), ("FX_THEME", "a-theme".into())], asks: "POST /fx/v4/ai/language-model", header: bearer, sent: "POST /v4/ai/language-model ", arrives: "authorization: Bearer vck-real".into(), secrets: vec!["vck-real", "an-oidc-secret", "a-theme"], holds: vec!["FX_GATEWAY_BASE_URL=http://127.0.0.1:", "/fx/v4/ai/language-model", "FX_HOME=/home/pill/.pill-harness/fx"] },
        Kind { name: "hermes", on: "a key", args: vec!["acp".into()], env: vec![("HERMES_HOME", at("hermes")), ("HERMES_MANAGED_DIR", at("no-hermes"))], asks: "POST /hermes/v1/chat/completions", header: bearer, sent: "POST /v1/chat/completions ", arrives: "authorization: Bearer or-real".into(), secrets: vec!["or-real", "a-pooled-secret", "a-tool-secret"], holds: vec!["http://192.168.127.1:7422/hermes/v1", "\"provider\":\"openrouter\"", "HERMES_DISABLE_LAZY_INSTALLS=1", "acme/model-x"] },
        // Its key in a variable whose name says nothing of one.
        Kind { name: "hermes", on: "a key its settings name", args: vec!["acp".into()], env: vec![("HERMES_HOME", at("hermes-azure")), ("HERMES_MANAGED_DIR", at("no-hermes")), ("CORP_CLAUDE", "az-real".into())], asks: "", header: bearer, sent: "", arrives: String::new(), secrets: vec!["az-real", "CORP_CLAUDE", "azure.com"], holds: vec!["ANTHROPIC_BASE_URL=http://192.168.127.1:7422/anthropic", "\"provider\":\"anthropic\"", "ANTHROPIC_API_KEY=pill-vm-"] },
        // (What each asks with its key in another form has tests of its own:
        // `vm::egress`.)
        Kind { name: "devin", on: "its account", args: vec!["acp".into()], env: vec![("XDG_DATA_HOME", at("devin-data"))], asks: "", header: bearer, sent: "", arrives: String::new(), secrets: vec!["devin-real"], holds: vec!["WINDSURF_API_SERVER_URL=http://192.168.127.1:7422/devin", "DEVIN_API_URL=http://192.168.127.1:7422/devin", "XDG_DATA_HOME=/home/pill/.pill-harness/devin/data"] },
        Kind { name: "cursor-sdk", on: "a key", args: vec![], env: vec![("CURSOR_API_KEY", "crsr-real".into()), ("CURSOR_BACKEND_URL", upstream.into()), ("CURSOR_DATA_DIR", "/work/thread/data".into())], asks: "", header: bearer, sent: "", arrives: String::new(), secrets: vec!["crsr-real", "/work/thread/data"], holds: vec!["CURSOR_BACKEND_URL=http://192.168.127.1:7422/cursor", "ZERON_CURSOR_HTTP1=1", "PILL_CURSOR_SHIM=", "zeron cursor shim"] },
        // On an account whose maker's address is fixed: no request is made here.
        Kind { name: "opencode", on: "its account", args: serve(), env: opencode(&account_config), asks: "", header: bearer, sent: "", arrives: String::new(), secrets: vec!["oc-real-access", "ada@example.com"], holds: vec!["http://192.168.127.1:7422/opencode/zen/go/v1"] },
        Kind { name: "muse", on: "its account", args: vec!["serve".into()], env: vec![("XDG_CONFIG_HOME", at("muse-account"))], asks: "", header: bearer, sent: "", arrives: String::new(), secrets: vec!["mk-real"], holds: vec!["http://192.168.127.1:7422/muse/v1", "MUSE_EXPERIMENTAL_SESSION_MCP_ADMISSION=1"] },
        Kind { name: "codex-security", on: "its account", args: vec!["app-server".into()], env: vec![("CODEX_HOME", at("cs-account"))], asks: "", header: bearer, sent: "", arrives: String::new(), secrets: vec!["cs-real-access", "acct-real"], holds: vec!["base_url = \"http://192.168.127.1:7422/codex\"", "model_reasoning_effort", "/.pill-harness/codex-security/state"] },
    ]
}

/// Every harness Pill ships beside Claude Code and Codex, on the gateway and on
/// its account: it starts in the VM with a placeholder for each credential and
/// nothing of the machine's home, the proxy alone knows the real one, the tool
/// servers it is told are the proxy's, and nothing of its run is left.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_shipped_harness_runs_in_the_vm_and_no_credential_enters_it() {
    use std::io::{BufRead, BufReader, Write};
    let w = world(MockDriver::new(), true).await;
    w.vm.run().unwrap();
    let key = "thr_01JD000000000000000000002A";
    let id = w.vm.assign(&isolation(key), &w.folder(key)).unwrap();
    let env = w.vm.env_for(key).unwrap();
    let (egress, tmp) = (PathBuf::from(&env["PILL_VM_EGRESS"]), env["TMPDIR"].clone());
    let home = w.scratch.0.join("home");
    let (upstream, seen) = loopback_upstream();
    let bin = w.scratch.0.join("guest-bin");
    // The guest's: says all it was given, then all it is told.
    let says = "echo \"argv: $*\"; env; [ -z \"$TMPDIR\" ] || find \"$TMPDIR\" -type f -exec cat {} + ; echo; echo END-OF-IT; while read -r told; do [ \"$told\" = done ] && exit 0; printf '%s\\n' \"$told\"; done; exit 0";
    for name in ["opencode", "pi", "muse", "antigravity", "agy_acp_server", "codex-security-codex", "cursor-sdk", "devin", "fx", "grok", "hermes"] {
        program(&bin.join(name), says);
    }
    for kind in kinds(&home, &upstream) {
        let what = format!("{} on {}", kind.name, kind.on);
        // By its path: the guest here is this machine, which may have the real one.
        let at = bin.join(kind.name).to_string_lossy().into_owned();
        let argv: Vec<&str> = std::iter::once(at.as_str()).chain(kind.args.iter().map(String::as_str)).collect();
        let mut cmd = harness_cmd(&w.vm, key, &id, &[], &argv);
        cmd.envs(kind.env.iter().map(|(name, value)| (*name, value))).env("TMPDIR", &tmp).env("PILL_VM_HARNESS_PATH", &bin).env("GH_TOKEN", "ghp-real");
        // The thread's own tools, through the proxy.
        cmd.env("PILL_NODE_MCP_AT", "127.0.0.1:9").env("PILL_NODE_MCP_KEY", "the-threads-key").env("PILL_NODE_MCP_PILL", "1");
        // What a driver says of a session: no tool server, for a run in a VM.
        // Muse Code's has it start none but the session's own.
        let opening = match kind.name {
            "muse" => r#"{"id":1,"method":"session/resume","params":{"config":{"admitSessionMcpServers":true},"sessionId":"s"}}"#,
            _ => r#"{"id":1,"method":"session/resume","params":{"cwd":"/w"}}"#,
        };
        let egress = egress.clone();
        let (asks, header) = (kind.asks.to_owned(), kind.header.to_owned());
        let (given, told, answers, code, stderr) = tokio::task::spawn_blocking(move || {
            let mut child = cmd.spawn().unwrap();
            let mut said = BufReader::new(child.stdout.take().unwrap()).lines().map_while(Result::ok);
            let given: Vec<String> = said.by_ref().take_while(|line| line != "END-OF-IT").collect();
            let given = given.join("\n");
            let placeholder = given.match_indices("pill-vm-").map(|(at, _)| &given[at..]).filter(|found| !found.starts_with("pill-vm-mcp-")).map(|found| found.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_')).next().unwrap().to_owned()).find(|found| found.len() > 40);
            let answers = placeholder.filter(|_| !asks.is_empty()).map(|placeholder| {
                let (method, path) = asks.split_once(' ').unwrap();
                let ask = |credential: &str, path: &str| through_proxy(&egress, &format!("{method} {path} HTTP/1.1\r\nhost: x\r\n{header}{credential}\r\ncookie: made-up\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{{}}"));
                (ask(&placeholder, path), ask("guessed", path), ask(&placeholder, &format!("/{}/v1/files", path.split('/').nth(1).unwrap())))
            });
            let _ = child.stdin.take().unwrap().write_all(format!("{opening}\ndone\n").as_bytes());
            let told = said.next().unwrap_or_default();
            let ended = child.wait_with_output().unwrap();
            (given, told, answers, ended.status.code(), String::from_utf8_lossy(&ended.stderr).into_owned())
        })
        .await
        .unwrap();
        assert_eq!(code, Some(0), "{what}: {stderr}\n{given}");
        for secret in kind.secrets.iter().chain(&["ghp-real", "the-threads-key", upstream.as_str(), home.to_str().unwrap()]) {
            assert!(!given.contains(secret) && !told.contains(secret), "{what}: the guest was given {secret}:\n{given}\n{told}");
        }
        for held in &kind.holds {
            assert!(given.contains(held), "{what}: the guest was not given {held}:\n{given}");
        }
        // The thread's own tools: in the message that opens a session for those
        // told them there, else in a file, and every message as it was said.
        let opened: serde_json::Value = serde_json::from_str(&told).unwrap_or_else(|err| panic!("{what}: {err}: {told}"));
        let tools = if matches!(kind.name, "devin" | "grok" | "hermes") {
            assert_eq!(opened["params"]["mcpServers"][0]["url"], "http://192.168.127.1:7422/mcp/pill", "{what}: {told}");
            &told
        } else if kind.name == "cursor-sdk" {
            // Its driver opens no session: it starts a run (`vm::guest`'s tests).
            assert_eq!(told, opening, "{what}");
            continue;
        } else if matches!(kind.name, "antigravity" | "agy_acp_server" | "fx") {
            // At the guest's own loopback: it takes no other plain address.
            let url = opened["params"]["mcpServers"][0]["url"].as_str().unwrap_or_default();
            let port = url.strip_prefix("http://127.0.0.1:").and_then(|url| url.strip_suffix("/mcp/pill"));
            assert!(port.is_some_and(|port| port.parse::<u16>().is_ok_and(|port| port != 0)), "{what}: {told}");
            assert_eq!(opened["params"]["_meta"]["antigravity"]["eagerMcpServers"] == serde_json::json!(["pill"]), kind.name == "antigravity", "{what}: {told}");
            &told
        } else if kind.name == "muse" {
            let config = &opened["params"]["config"];
            assert_eq!((&config["admitSessionMcpServers"], &opened["params"]["sessionId"]), (&serde_json::json!(true), &serde_json::json!("s")), "{what}: {told}");
            assert_eq!((&config["mcpServers"]["pill"]["transport"], &config["mcpServers"]["pill"]["url"]), (&serde_json::json!("streamableHttp"), &serde_json::json!("http://192.168.127.1:7422/mcp/pill")), "{what}: {told}");
            assert!(!given.contains("mcpServers"), "{what}: one named in its settings too would be refused:\n{given}");
            &told
        } else {
            assert_eq!(told, opening, "{what}");
            &given
        };
        assert!(tools.contains("pill-vm-mcp-") && tools.contains("/mcp/pill"), "{what}: it was told no tools of the thread's:\n{given}\n{told}");
        assert_eq!(answers.is_some(), !kind.asks.is_empty(), "{what}: it was given no placeholder:\n{given}");
        if let Some((ok, guessed, elsewhere)) = answers {
            assert!(ok.starts_with("HTTP/1.1 200") && ok.ends_with("answered"), "{what}: {ok}");
            let head = seen.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
            assert!(head.starts_with(kind.sent), "{what}: {head}");
            let credentials: Vec<String> = head.lines().filter(|line| ["authorization:", "x-api-key:", "x-goog-api-key:", "cookie:"].iter().any(|name| line.to_ascii_lowercase().starts_with(name))).map(|line| line.split_once(": ").map(|(name, value)| format!("{}: {value}", name.to_ascii_lowercase())).unwrap()).collect();
            assert_eq!(credentials, std::slice::from_ref(&kind.arrives), "{what}: the one credential, in the one header");
            assert!(guessed.starts_with("HTTP/1.1 403") && elsewhere.starts_with("HTTP/1.1 403"), "{what}: {guessed} {elsewhere}");
            assert!(seen.try_recv().is_err(), "{what}: a refused request reached its upstream");
        }
        // Nothing of the run is left but what is the VM's to keep.
        let left: Vec<_> = std::fs::read_dir(&tmp).unwrap().flatten().map(|entry| entry.file_name().to_string_lossy().into_owned()).filter(|name| name.starts_with("pill-harness-home") || name.starts_with("pill-codex-home")).collect();
        assert!(left.is_empty(), "{what}: {left:?}");
    }
}

/// Each of them with no credential, or one that could not be used, does not
/// start: not in the VM, and never on the machine.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_shipped_harness_with_no_credential_does_not_run_at_all() {
    let w = world(MockDriver::new(), true).await;
    w.vm.run().unwrap();
    let key = "thr_01JD000000000000000000002B";
    let id = w.vm.assign(&isolation(key), &w.folder(key)).unwrap();
    let env = w.vm.env_for(key).unwrap();
    let ran = w.scratch.0.join("ran");
    let bin = w.scratch.0.join("guest-bin");
    let home = w.scratch.0.join("home");
    let kinds = kinds(&home, "http://127.0.0.1:9");
    for kind in &kinds {
        program(&bin.join(kind.name), &format!("echo ran >> {}", ran.display()));
    }
    program(&bin.join("codex-security-codex"), &format!("echo ran >> {}", ran.display()));
    for sign_in in ["oc-state/pill-opencode-grant.json", "muse-account/muse/auth.json", "agy/antigravity-acp/acp_token.json", "cs-account/auth.json", "grok/auth.json", "hermes/.env", "devin-data/devin/credentials.toml"] {
        std::fs::remove_file(home.join(sign_in)).unwrap();
    }
    let path = std::env::join_paths(std::iter::once(bin.clone()).chain(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()))).unwrap();
    for kind in kinds {
        let argv: Vec<&str> = std::iter::once(kind.name).chain(kind.args.iter().map(String::as_str)).collect();
        let mut cmd = harness_cmd(&w.vm, key, &id, &[], &argv);
        // On this machine's `PATH` too: it is not looked for there.
        cmd.envs(kind.env.iter().filter(|(name, _)| !name.ends_with("_KEY") && *name != "CORP_CLAUDE").map(|(name, value)| (*name, value))).env("TMPDIR", &env["TMPDIR"]).env("PATH", &path).env("PILL_VM_HARNESS_PATH", &bin);
        let said = tokio::task::spawn_blocking(move || cmd.output().unwrap()).await.unwrap();
        let why = String::from_utf8_lossy(&said.stderr);
        assert_eq!(said.status.code(), Some(127), "{} on {}: {why}", kind.name, kind.on);
        assert!(why.contains("never runs on this machine itself") && !why.contains(home.to_str().unwrap()), "{} on {}: {why}", kind.name, kind.on);
        assert!(!ran.exists(), "{} on {} ran", kind.name, kind.on);
    }
}

/// A Codex Security scan's own CLI runs in the VM beside the Codex it asks for: it
/// takes no credential and is given none, runs with none held, and leaves the one
/// place at the VM's proxy to that Codex. Whatever else its program is asked is a
/// run of Codex, which holds it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_scans_cli_runs_in_the_vm_beside_the_codex_that_holds_its_proxy() {
    let w = world(MockDriver::new(), true).await;
    w.vm.run().unwrap();
    let key = "thr_01JD000000000000000000002D";
    let id = w.vm.assign(&isolation(key), &w.folder(key)).unwrap();
    let env = w.vm.env_for(key).unwrap();
    let bin = w.scratch.0.join("guest-bin");
    let plugin = w.folder(key).join("plugin");
    std::fs::create_dir_all(plugin.join("scripts")).unwrap();
    std::fs::write(plugin.join("scripts/workbench_db.py"), "import sys; print('bound', sys.argv[1:])").unwrap();
    program(&bin.join("codex-security"), "echo \"cli: $*\"; env; exit 7");
    // By its path: the guest here is this machine, which may have the real one.
    let cli = bin.join("codex-security").to_string_lossy().into_owned();
    let run = |args: &[&str], plugin: &Path| {
        let argv: Vec<&str> = std::iter::once(cli.as_str()).chain(args.iter().copied()).collect();
        let mut cmd = harness_cmd(&w.vm, key, &id, &[], &argv);
        cmd.env("TMPDIR", &env["TMPDIR"]).env("PILL_VM_HARNESS_PATH", &bin).env("PILL_MODEL_KEY", "turn-token").env("CODEX_HOME", "/Users/ada/.codex").env("CODEX_SECURITY_PLUGIN_ROOT", plugin).current_dir(w.folder(key));
        async move { tokio::task::spawn_blocking(move || cmd.output().unwrap()).await.unwrap() }
    };
    // Held, as by the Codex it asked for.
    let held = pill_node::vm::egress::bind(Path::new(&env["PILL_VM_EGRESS"])).unwrap();
    let said = run(&["scan", "--host", "--diff=main"], &plugin).await;
    let out = String::from_utf8_lossy(&said.stdout).into_owned();
    assert_eq!(said.status.code(), Some(7), "{out}{}", String::from_utf8_lossy(&said.stderr));
    assert!(out.contains("cli: scan --host --diff=main") && out.lines().any(|line| line.starts_with("CODEX_SECURITY_STATE_DIR=") && line.ends_with("/.pill-harness/codex-security/state")), "{out}");
    assert!(!out.contains("turn-token") && !out.contains("/Users/ada") && !out.contains("pill-vm-codex"), "{out}");
    if std::process::Command::new("python3").arg("--version").output().is_ok() {
        let bound = run(&["set-scan-thread", "scan-1", "$(id); thread-1"], &plugin).await;
        assert_eq!(String::from_utf8_lossy(&bound.stdout).trim(), "bound ['set-scan-thread', '--scan-id', 'scan-1', '--thread-id', '$(id); thread-1']", "{}", String::from_utf8_lossy(&bound.stderr));
        // One the VM does not have is not told, and no script of the thread's
        // folder is run in its place.
        std::fs::create_dir_all(w.folder(key).join("scripts")).unwrap();
        std::fs::write(w.folder(key).join("scripts/workbench_db.py"), "print('the folder\\'s own')").unwrap();
        let nowhere = run(&["set-scan-thread", "scan-1", "thread-1"], Path::new("/Users/ada/plugin")).await;
        assert!(!nowhere.status.success() && nowhere.stdout.is_empty(), "{}", String::from_utf8_lossy(&nowhere.stdout));
    }
    let codex = run(&["app-server"], &plugin).await;
    assert_eq!(codex.status.code(), Some(127), "{}", String::from_utf8_lossy(&codex.stderr));
    drop(held);
    // One of these that fails says nothing of the Codex still running: what that
    // wrote of itself stays, and goes only with a Codex's own.
    let mode = env["PILL_VM_MODE_FILE"].clone();
    const RAN: &[u8] = br#"{"mode":"harness","harness":"codex-security","at":1}"#;
    std::fs::write(&mode, RAN).unwrap();
    for (args, stays) in [(&["scan", "--host"][..], true), (&["set-scan-thread", "scan-1", "thread-1"], true), (&["app-server"], false)] {
        let argv: Vec<&str> = std::iter::once(cli.as_str()).chain(args.iter().copied()).collect();
        let mut cmd = harness_cmd(&w.vm, key, &id, &["--mode-file", &mode, "--socket", "/nonexistent/exec.sock"], &argv);
        cmd.env("TMPDIR", &env["TMPDIR"]).env("PILL_MODEL_KEY", "turn-token").current_dir(w.folder(key));
        let failed = tokio::task::spawn_blocking(move || cmd.output().unwrap()).await.unwrap();
        assert!(!failed.status.success(), "{args:?}");
        assert_eq!(std::fs::read(&mode).is_ok_and(|said| said == RAN), stays, "{args:?}: {}", String::from_utf8_lossy(&failed.stderr));
    }
}

/// A scan's CLI is the first of Codex Security to run in a thread's next VM: it has
/// the scans of the VM before, and the Codex that comes after it takes nothing it
/// wrote since from under it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_scans_cli_goes_on_with_the_scans_of_the_vm_before() {
    let w = world(MockDriver::new(), true).await;
    w.vm.run().unwrap();
    let key = "thr_01JD000000000000000000002E";
    let bin = w.scratch.0.join("guest-bin");
    let adds = "at=\"$HOME/.pill-harness/codex-security/state/scans\"; mkdir -p \"$at\"; echo \"had $(cat \"$at/report.md\" 2>/dev/null | wc -l)\"; echo x >> \"$at/report.md\"";
    for name in ["codex-security", "codex-security-codex"] {
        program(&bin.join(name), adds);
    }
    let cli = bin.join("codex-security").to_string_lossy().into_owned();
    let config = w.scratch.0.join("home");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(config.join("config.toml"), "model_provider = \"pill\"\n[model_providers.pill]\nbase_url = \"http://127.0.0.1:9/v1\"\nenv_key = \"PILL_MODEL_KEY\"\n").unwrap();
    let run = |asked: &[&str]| {
        let id = w.vm.assign(&isolation(key), &w.folder(key)).unwrap();
        let argv: Vec<&str> = std::iter::once(cli.as_str()).chain(asked.iter().copied()).collect();
        let mut cmd = harness_cmd(&w.vm, key, &id, &[], &argv);
        cmd.env("TMPDIR", &w.vm.env_for(key).unwrap()["TMPDIR"]).env("PILL_VM_HARNESS_PATH", &bin).env("PILL_MODEL_KEY", "turn-token").env("CODEX_HOME", &config).current_dir(w.folder(key));
        let said = cmd.output().unwrap();
        let (out, err) = (String::from_utf8_lossy(&said.stdout).into_owned(), String::from_utf8_lossy(&said.stderr).into_owned());
        assert!(said.status.success() && err.is_empty(), "{asked:?}: {err}\n{out}");
        (id, out.lines().find_map(|line| line.strip_prefix("had ")).unwrap_or_else(|| panic!("{asked:?}: {out}")).trim().parse::<usize>().unwrap())
    };
    let (first, had) = run(&["scan", "--host"]);
    assert_eq!(had, 0);
    assert_eq!(run(&["app-server"]), (first.clone(), 1));
    assert!(w.vm.stop(&first).await.unwrap());
    let (second, had) = run(&["scan", "--host"]);
    assert_ne!(second, first);
    assert_eq!(had, 2, "the scans of the VM before");
    assert_eq!(run(&["app-server"]), (second, 3), "and what the CLI wrote since");
}

/// OpenCode is a server its driver dials on this machine's loopback, at the port
/// it is told first, whatever the guest says after: it is reached in the guest,
/// and told its sign-in's stand-in before its driver is let in.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn opencode_in_the_vm_is_reached_by_its_driver_and_signed_in_first() {
    if std::process::Command::new("python3").arg("--version").output().is_err() {
        eprintln!("no python3 here: OpenCode's stand-in is not run");
        return;
    }
    let w = world(MockDriver::new(), true).await;
    w.vm.run().unwrap();
    let key = "thr_01JD000000000000000000002C";
    let id = w.vm.assign(&isolation(key), &w.folder(key)).unwrap();
    let env = w.vm.env_for(key).unwrap();
    let bin = w.scratch.0.join("guest-bin");
    // Not ready at first, as OpenCode is not; then says who asked for what.
    let server = r#"
import http.server, json, sys
asked = []
class H(http.server.BaseHTTPRequestHandler):
    def do(self):
        body = self.rfile.read(int(self.headers.get("content-length") or 0)).decode()
        asked.append([self.command, self.path, self.headers.get("authorization"), body])
        said = {"code": "service_starting"} if len(asked) < 3 else {"version": "2.6.7"}
        if self.path == "/asked": said = asked
        out = json.dumps(said).encode()
        self.send_response(200); self.send_header("content-length", str(len(out))); self.end_headers(); self.wfile.write(out)
    do_GET = do_POST = do
    def log_message(self, *a): pass
server = http.server.ThreadingHTTPServer(("127.0.0.1", int(sys.argv[sys.argv.index("--port") + 1])), H)
print("server listening on http://127.0.0.1:%d" % server.server_address[1], flush=True)
server.serve_forever()
"#;
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(bin.join("server.py"), server).unwrap();
    program(&bin.join("opencode"), &format!("exec python3 -I {} \"$@\"", bin.join("server.py").display()));
    let home = w.scratch.0.join("home");
    let kind = kinds(&home, "http://127.0.0.1:9").into_iter().find(|kind| kind.name == "opencode" && kind.on == "its account").unwrap();
    let port: u16 = kind.args[2].parse().unwrap();
    let command = |port: &str| {
        let at = bin.join(kind.name).to_string_lossy().into_owned();
        let argv = [at.as_str(), "serve", "--port", port, "--hostname", "127.0.0.1"];
        let mut cmd = harness_cmd(&w.vm, key, &id, &[], &argv);
        cmd.envs(kind.env.iter().map(|(name, value)| (*name, value))).env("TMPDIR", &env["TMPDIR"]).env("PILL_VM_HARNESS_PATH", &bin);
        cmd
    };
    // Its driver's port taken by another: it does not start.
    let taken = std::net::TcpListener::bind(("127.0.0.1", port)).unwrap();
    let mut cmd = command(&port.to_string());
    let said = tokio::task::spawn_blocking(move || cmd.output().unwrap()).await.unwrap();
    let why = String::from_utf8_lossy(&said.stderr);
    assert!(said.status.code() == Some(127) && why.contains("is taken") && said.stdout.is_empty(), "{why}");
    drop(taken);
    // Given none, it has one of its own, and its driver is told that one first.
    let mut child = command("0").spawn().unwrap();
    let asked = tokio::task::spawn_blocking(move || {
        use std::io::{BufRead, Read, Write};
        let mut lines = std::io::BufReader::new(child.stdout.take().unwrap()).lines().map_while(Result::ok);
        let mut told = || lines.next().and_then(|line| line.strip_prefix("server listening on http://127.0.0.1:")?.parse::<u16>().ok()).expect("it says a port");
        let (port, guests) = (told(), told());
        assert!(port != 0 && port != guests, "{port} {guests}");
        let ask = || {
            let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).ok()?;
            s.set_read_timeout(Some(std::time::Duration::from_secs(20))).ok()?;
            s.write_all(b"GET /asked HTTP/1.0\r\n\r\n").ok()?;
            let mut said = String::new();
            s.read_to_string(&mut said).ok()?;
            serde_json::from_str::<Vec<[serde_json::Value; 4]>>(said.split_once("\r\n\r\n")?.1).ok()
        };
        let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
        let asked = loop {
            match ask() {
                Some(asked) => break asked,
                None => assert!(std::time::Instant::now() < until, "its driver never reached it"),
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        };
        // SAFETY: kill(2) of a child of this test's own.
        unsafe { libc::kill(child.id() as i32, libc::SIGTERM) };
        child.wait().unwrap();
        asked
    })
    .await
    .unwrap();
    let paths: Vec<&str> = asked.iter().map(|one| one[1].as_str().unwrap()).collect();
    let signed_in = paths.iter().position(|path| *path == "/api/credential").expect("it was told its sign-in");
    assert!(paths[..signed_in].iter().all(|path| *path == "/api/info") && paths[..signed_in].len() >= 3, "once it was ready, and not before: {paths:?}");
    assert_eq!(paths.iter().position(|path| *path == "/asked"), Some(signed_in + 1), "its driver was let in before: {paths:?}");
    let told: serde_json::Value = serde_json::from_str(asked[signed_in][3].as_str().unwrap()).unwrap();
    assert!(told["value"]["access"].as_str().unwrap().starts_with("pill-vm-opencode-") && told["value"]["refresh"] == "", "{told}");
    assert_eq!((&told["value"]["metadata"]["server"], &told["value"]["metadata"]["orgID"]), (&"http://192.168.127.1:7422/opencode/console".into(), &"org_1".into()));
    assert!(!told.to_string().contains("oc-real-access"));
    assert!(asked[signed_in][2].as_str().unwrap().starts_with("Basic "), "as its driver is let in");
}

/// OpenCode as its driver starts it, against an exec socket the test serves in the
/// VM's place: what a guest may say there is the test's to choose.
struct OpencodeAgainst {
    scratch: Scratch,
    guest: pill_node::vm::af_unix::Listener,
}

impl OpencodeAgainst {
    fn a_guest() -> Self {
        let scratch = Scratch::new();
        std::fs::create_dir_all(scratch.0.join("tmp")).unwrap();
        let guest = pill_node::vm::af_unix::bind(&scratch.0.join("exec.sock")).unwrap();
        Self { scratch, guest }
    }

    fn start(&self) -> tokio::process::Child {
        let at = |name: &str| self.scratch.0.join(name);
        let kind = kinds(&at("home"), "http://127.0.0.1:9").into_iter().find(|kind| kind.name == "opencode" && kind.on == "the gateway").unwrap();
        let mut cmd = harness_cmd_at(&at("exec.sock"), &at("egress").join("proxy.sock"), "vm-1", &[], &["opencode", "serve", "--port", "0", "--hostname", "127.0.0.1"]);
        cmd.envs(kind.env).env("TMPDIR", at("tmp"));
        tokio::process::Command::from(cmd).kill_on_drop(true).spawn().unwrap()
    }

    /// The run's own connection, once it has asked for its harness.
    async fn asked(&self) -> pill_node::vm::af_unix::Stream {
        let (mut run, _) = self.guest.accept().await.unwrap();
        assert_eq!(read_frame(&mut run).await.unwrap().unwrap().0, frames::REQUEST);
        run
    }
}

/// Another port than its driver is to be told, as OpenCode would say it.
const NOT_ITS_PORT: &[u8] = b"server listening on http://127.0.0.1:9\n";

/// Its driver sends the run's password to the port it is told. It is told none for
/// an OpenCode that never started, whatever the guest says before that.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn opencode_that_does_not_start_in_the_vm_names_no_port_to_its_driver() {
    type Frame = (u8, &'static [u8]);
    let ends: [(&str, Option<Frame>); 5] = [
        ("it is not there", Some((wire::NOT_FOUND, b"opencode"))),
        ("an older agent does not find it", Some((frames::ERROR, b"opencode could not start: not found"))),
        ("the guest fails", Some((frames::ERROR, b"no room"))),
        ("it is said to have ended", Some((frames::EXIT, br#"{"code":3}"#))),
        ("the connection ends", None),
    ];
    for (how, end) in ends {
        let w = OpencodeAgainst::a_guest();
        let run = w.start();
        let guest = async {
            let mut run = w.asked().await;
            write_frame(&mut run, frames::STDOUT, NOT_ITS_PORT).await.unwrap();
            if let Some((kind, body)) = end {
                write_frame(&mut run, kind, body).await.unwrap();
            }
        };
        let both = async { tokio::join!(run.wait_with_output(), guest) };
        let out = tokio::time::timeout(std::time::Duration::from_secs(60), both).await.expect("the run ends").0.unwrap();
        assert!(!out.status.success() && out.stdout.is_empty(), "{how}: {out:?}");
    }
}

/// The first port its driver is told is the machine's own way to it, whatever the
/// guest says before it started or after; and that one is held while the run
/// lasts, through connections that could not be taken.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn opencode_in_the_vm_cannot_name_its_port_first_and_keeps_the_one_it_has() {
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt};
    let w = OpencodeAgainst::a_guest();
    let mut run = w.start();
    let mut said = tokio::io::BufReader::new(run.stdout.take().unwrap()).lines();
    let all = async {
        let mut guest = w.asked().await;
        write_frame(&mut guest, frames::STDOUT, NOT_ITS_PORT).await.unwrap();
        // Nor the start of a line, that its own would go on with.
        write_frame(&mut guest, frames::STDOUT, b"server ").await.unwrap();
        write_frame(&mut guest, wire::STARTED, &[]).await.unwrap();
        write_frame(&mut guest, frames::STDOUT, NOT_ITS_PORT).await.unwrap();
        let first = said.next_line().await.unwrap().unwrap();
        let port: u16 = first.strip_prefix("server listening on http://127.0.0.1:").expect(&first).parse().unwrap();
        assert!(port != 9 && port != 0, "{first}");
        assert_eq!(said.next_line().await.unwrap().unwrap().as_bytes(), NOT_ITS_PORT.trim_ascii_end(), "what it says once started is passed on");
        // With no descriptor left, a connection is not taken, for a while.
        #[cfg(target_os = "linux")]
        let waited = {
            let limit = |to: Option<libc::rlim_t>| {
                let mut was = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
                let pid = run.id().unwrap() as i32;
                // SAFETY: prlimit(2) reads and writes the two structs it is given.
                unsafe {
                    assert_eq!(libc::prlimit(pid, libc::RLIMIT_NOFILE, std::ptr::null(), &mut was), 0);
                    let now = libc::rlimit { rlim_cur: to.unwrap_or(was.rlim_max), rlim_max: was.rlim_max };
                    assert_eq!(libc::prlimit(pid, libc::RLIMIT_NOFILE, &now, std::ptr::null_mut()), 0);
                }
            };
            limit(Some(1));
            let waited = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            limit(None);
            Some(waited)
        };
        #[cfg(not(target_os = "linux"))]
        let waited: Option<tokio::net::TcpStream> = None;
        let now = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.expect("it is still there");
        let mut drivers: Vec<_> = [(waited, *b"first"), (Some(now), *b"other")].into_iter().filter_map(|(driver, asks)| Some((driver?, asks))).collect();
        // Each goes on to the guest on its own, in no order: all have asked before
        // any is answered.
        for (driver, asks) in &mut drivers {
            driver.write_all(asks).await.unwrap();
        }
        for _ in &drivers {
            let (mut server, _) = w.guest.accept().await.unwrap();
            assert_eq!(read_frame(&mut server).await.unwrap().unwrap().0, wire::TCP_CONNECT);
            write_frame(&mut server, wire::TCP_CONNECTED, &[]).await.unwrap();
            let mut asked = [0; 5];
            server.read_exact(&mut asked).await.unwrap();
            server.write_all(&asked).await.unwrap();
        }
        for (driver, asks) in &mut drivers {
            let mut answer = [0; 5];
            driver.read_exact(&mut answer).await.unwrap();
            assert_eq!(answer, *asks, "its own answer");
        }
        write_frame(&mut guest, frames::EXIT, br#"{"code":0}"#).await.unwrap();
        assert!(run.wait().await.unwrap().success());
    };
    tokio::time::timeout(std::time::Duration::from_secs(60), all).await.expect("the run goes on and ends");
}

/// A launcher starts the harness in its thread's VM and has no other way to: no
/// program of the machine's is in it, and with no VM named whole it fails.
#[test]
fn a_launcher_puts_the_harness_in_its_vm_or_fails() {
    let scratch = Scratch::new();
    let fake_node = scratch.0.join("pill node's");
    program(&fake_node, "echo \"node $*\"");
    let dir = launchers(&scratch.0);
    exec::write_launchers(&dir, &fake_node).unwrap();
    for name in ["claude", "codex"] {
        let run = |vars: &[(&str, &str)], args: &[&str]| {
            let mut cmd = std::process::Command::new(dir.join(name));
            cmd.args(args).env_remove("PILL_VM").env_remove("PILL_VM_SOCKET").envs(vars.iter().copied());
            let out = cmd.output().unwrap();
            (out.status.code(), String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned())
        };
        let whole = [("PILL_VM", "vm-1"), ("PILL_VM_SOCKET", "/d/vm/exec.sock"), ("PILL_VM_EGRESS", "/d/i/egress/proxy.sock"), ("PILL_VM_MODE_FILE", "/d/i/harness-mode.json")];
        let (code, out, _) = run(&whole, &["-p", "it's"]);
        assert_eq!((code, out), (Some(0), format!("node vm-exec --socket /d/vm/exec.sock --vm vm-1 --harness --egress /d/i/egress/proxy.sock --mode-file /d/i/harness-mode.json -- {name} -p it's\n")));
        // Its version in the VM is asked there.
        assert!(run(&whole, &["--version"]).1.starts_with("node vm-exec"));
        for half in [&whole[..0], &whole[..1], &whole[1..], &[("PILL_VM", ""), ("PILL_VM_SOCKET", "/s")]] {
            let (code, out, why) = run(half, &["-p", "x"]);
            assert_eq!((code, out.as_str()), (Some(126), ""), "{half:?}");
            assert!(why.contains("not named whole"), "{why}");
        }
        // Asked of no thread, as the engine asks before a run: the guest's.
        let pinned = pill_node::vm::layer::pinned().iter().find(|pin| pin.program == name).map(|pin| pin.version.clone());
        assert_eq!(run(&[], &["--version"]).1, pinned.map(|version| version + "\n").unwrap_or_default());
    }
}

/// As a node starts (`exec::install_launchers`), with nothing set to ask for it:
/// the launchers are there, and the node's own variables stay the member's.
#[test]
fn a_nodes_launchers_are_made_with_nothing_asking_for_them() {
    let scratch = Scratch::new();
    assert_eq!(std::env::var_os("PILL_VM_WHOLE_HARNESS"), None);
    assert!(exec::install_launchers(&scratch.0.join("engine")).is_empty());
    let shipped = ["claude", "codex", "codex-security", "opencode", "pi", "muse", "agy_acp_server", "antigravity", "cursor-sdk", "devin", "fx", "grok", "hermes"];
    for name in shipped {
        assert!(std::fs::read_to_string(launchers(&scratch.0).join(name)).unwrap().contains("vm-exec --socket"));
    }
    assert_eq!(exec::routed(&scratch.0, &["claude".into(), "opencode".into(), "cursor-agent".into()]), ["claude", "opencode"], "one no launcher is made for is not started");
    assert!(exec::routed(&scratch.0, &[]).is_empty(), "nothing for the guest to run");
}

#[test]
fn a_harness_in_the_vm_is_given_no_secret_and_no_place_on_the_machine_it_cannot_see() {
    let vars: std::collections::BTreeMap<String, String> = [
        ("ANTHROPIC_API_KEY", "sk"),
        ("CLAUDE_CONFIG_DIR", "/Users/ada/.pill/homes/claude-code/.claude"),
        ("PILL_VM_SOCKET", "/Users/ada/.pill/vm/exec.sock"),
        ("PROJECT_DATA", "/work/thread/data"),
        ("TMPDIR", "/Users/ada/.pill/vm/instances/vm-1/tmp"),
        ("LANG", "en_US.UTF-8"),
        ("PILL_THREAD", "thr_1"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v.to_owned()))
    .collect();
    let env = exec::harness_env(&vars, &[Path::new("/work/thread"), Path::new("/Users/ada/.pill/vm/instances/vm-1/tmp")]);
    assert_eq!(
        env.into_iter().collect::<Vec<_>>(),
        [("LANG", "en_US.UTF-8"), ("PILL_THREAD", "thr_1"), ("PROJECT_DATA", "/work/thread/data"), ("TMPDIR", "/Users/ada/.pill/vm/instances/vm-1/tmp")].map(|(k, v)| (k.to_owned(), v.to_owned()))
    );
}

/// An upstream on this machine's loopback, as pill's gateway is named:
/// each request's head as it arrived, and a 200 back.
fn loopback_upstream() -> (String, std::sync::mpsc::Receiver<String>) {
    use std::io::{BufRead, BufReader, Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { return };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut head = String::new();
            let mut length = 0usize;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                    break;
                }
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap_or(0);
                }
                head.push_str(&line);
            }
            let mut body = vec![0u8; length];
            let _ = reader.read_exact(&mut body);
            let _ = tx.send(head);
            let mut stream = stream;
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 8\r\nconnection: close\r\n\r\nanswered");
        }
    });
    (format!("http://{addr}"), rx)
}

/// One request through a run's proxy socket, as the guest's would arrive.
fn through_proxy(socket: &Path, request: &str) -> String {
    use std::io::{Read, Write};
    let mut s = std::os::unix::net::UnixStream::connect(socket).unwrap();
    s.write_all(request.as_bytes()).unwrap();
    let mut answer = String::new();
    let _ = s.read_to_string(&mut answer);
    answer
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pills_gateway_on_the_machines_loopback_gets_the_turn_token_and_nothing_else_does() {
    use std::io::{BufRead, BufReader, Write};
    let w = world(MockDriver::new(), true).await;
    w.vm.run().unwrap();
    let key = "thr_01JD0000000000000000000015";
    let id = w.vm.assign(&isolation(key), &w.folder(key)).unwrap();
    let egress = PathBuf::from(&w.vm.env_for(key).unwrap()["PILL_VM_EGRESS"]);
    let (gateway, seen) = loopback_upstream();
    let mut cmd = harness_cmd(&w.vm, key, &id, &[], &["sh", "-c", "echo \"$ANTHROPIC_AUTH_TOKEN\"; read wait; exit 0"]);
    cmd.env("ANTHROPIC_BASE_URL", &gateway).env("ANTHROPIC_AUTH_TOKEN", "the-real-turn-token");
    let (ok, files, absolute, code) = tokio::task::spawn_blocking(move || {
        let mut child = cmd.spawn().unwrap();
        let placeholder = BufReader::new(child.stdout.take().unwrap()).lines().next().unwrap().unwrap();
        assert!(placeholder.starts_with("pill-vm-anthropic-"), "{placeholder}");
        let ask = |line: &str| through_proxy(&egress, &format!("{line} HTTP/1.1\r\nhost: x\r\nauthorization: Bearer {placeholder}\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{{}}"));
        let ok = ask("POST /anthropic/v1/messages");
        let files = ask("POST /anthropic/v1/files");
        let absolute = ask(&format!("POST {gateway}/v1/messages"));
        child.stdin.take().unwrap().write_all(b"done\n").unwrap();
        (ok, files, absolute, child.wait().unwrap().code())
    })
    .await
    .unwrap();
    assert!(ok.starts_with("HTTP/1.1 200") && ok.ends_with("answered"), "{ok}");
    let head = seen.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
    assert!(head.starts_with("POST /v1/messages HTTP/1.1"), "{head}");
    assert!(head.to_ascii_lowercase().contains("authorization: bearer the-real-turn-token"), "{head}");
    assert!(!head.contains("pill-vm-anthropic-"), "the placeholder went upstream: {head}");
    assert!(files.starts_with("HTTP/1.1 403"), "{files}");
    assert!(absolute.starts_with("HTTP/1.1 403"), "{absolute}");
    assert!(seen.try_recv().is_err(), "a refused request reached the gateway");
    assert_eq!(code, Some(0));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn codex_in_the_vm_reaches_its_gateway_with_its_key_through_its_own_settings() {
    use std::io::{BufRead, BufReader, Write};
    let w = world(MockDriver::new(), true).await;
    w.vm.run().unwrap();
    let key = "thr_01JD0000000000000000000016";
    let id = w.vm.assign(&isolation(key), &w.folder(key)).unwrap();
    let env = w.vm.env_for(key).unwrap();
    let egress = PathBuf::from(&env["PILL_VM_EGRESS"]);
    let (gateway, seen) = loopback_upstream();
    let home = w.scratch.0.join("codex-home");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(
        home.join("config.toml"),
        format!("model_provider = \"pill\"\n\n[model_providers.pill]\nname = \"OpenAI\"\nbase_url = \"{gateway}/v1\"\nenv_key = \"PILL_MODEL_KEY\"\nwire_api = \"responses\"\n\n[mcp_servers.pill]\ncommand = \"pill-node\"\nenv = {{ PILL_TOOLS_KEY = \"tools-secret\" }}\n"),
    )
    .unwrap();
    let mut cmd = harness_cmd(&w.vm, key, &id, &[], &["sh", "-c", "echo \"$PILL_MODEL_KEY\"; echo \"$CODEX_HOME\"; read wait; exit 0"]);
    cmd.env("PILL_MODEL_KEY", "codex-turn-token").env("CODEX_HOME", &home).env("TMPDIR", &env["TMPDIR"]);
    let (placeholder, guest_home, config, answer, code) = tokio::task::spawn_blocking(move || {
        let mut child = cmd.spawn().unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let placeholder = lines.next().unwrap().unwrap();
        let guest_home = lines.next().unwrap().unwrap();
        // The guest's copy, while its run lives.
        let config = std::fs::read_to_string(Path::new(&guest_home).join("config.toml")).unwrap();
        let answer = through_proxy(&egress, &format!("POST /codex/responses HTTP/1.1\r\nhost: x\r\nauthorization: Bearer {placeholder}\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{{}}"));
        child.stdin.take().unwrap().write_all(b"done\n").unwrap();
        (placeholder, guest_home, config, answer, child.wait().unwrap().code())
    })
    .await
    .unwrap();
    assert!(placeholder.starts_with("pill-vm-codex-"), "{placeholder}");
    // A folder of this run's own, under the shared scratch folder.
    let dir_name = Path::new(&guest_home).file_name().unwrap().to_string_lossy().into_owned();
    assert!(Path::new(&guest_home).parent() == Some(Path::new(&env["TMPDIR"])) && dir_name.starts_with("pill-codex-home-") && dir_name.len() > "pill-codex-home-".len() + 20, "{guest_home}");
    // Gone with its run.
    assert!(!Path::new(&guest_home).join("config.toml").exists());
    assert!(config.contains("base_url = \"http://192.168.127.1:7422/codex\""), "{config}");
    assert!(!config.contains("tools-secret") && !config.contains("mcp_servers") && !config.contains("codex-turn-token"), "{config}");
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    let head = seen.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
    assert!(head.starts_with("POST /v1/responses HTTP/1.1"), "{head}");
    assert!(head.to_ascii_lowercase().contains("authorization: bearer codex-turn-token"), "{head}");
    assert_eq!(code, Some(0));
}

/// The next run in a VM, started while the one before it is still ending, waits
/// for it and runs: one that takes a moment to end, and one that does not end
/// at all when told to. One stopped while it waits ends at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_run_started_as_the_one_before_it_ends_runs_once_that_is_gone() {
    use std::io::{BufRead, BufReader};
    let w = world(MockDriver::new(), true).await;
    w.vm.run().unwrap();
    let key = "thr_01JD000000000000000000001R";
    let id = w.vm.assign(&isolation(key), &w.folder(key)).unwrap();
    let egress = PathBuf::from(&w.vm.env_for(key).unwrap()["PILL_VM_EGRESS"]);
    let started = |script: &str| {
        let mut child = with_route(&mut harness_cmd(&w.vm, key, &id, &[], &["sh", "-c", script])).spawn().unwrap();
        let mut out = BufReader::new(child.stdout.take().unwrap());
        let mut line = String::new();
        out.read_line(&mut line).unwrap();
        assert_eq!(line, "ready\n");
        (child, out)
    };
    // SAFETY: a plain kill(2) of a child this test started.
    let term = |child: &std::process::Child| assert_eq!(unsafe { libc::kill(child.id() as i32, libc::SIGTERM) }, 0);
    tokio::task::block_in_place(|| {
        for (script, code) in [("trap 'sleep 1; exit 9' TERM; echo ready; while :; do sleep 0.1; done", 9), ("trap '' TERM; echo ready; while :; do sleep 0.1; done", 128 + 15)] {
            let (mut before, _out) = started(script);
            term(&before);
            let next = with_route(&mut harness_cmd(&w.vm, key, &id, &[], &["sh", "-c", "echo next"])).output().unwrap();
            assert_eq!((next.status.code(), String::from_utf8_lossy(&next.stdout).as_ref()), (Some(0), "next\n"), "{}", String::from_utf8_lossy(&next.stderr));
            assert_eq!(before.wait().unwrap().code(), Some(code), "{script}");
            assert!(!egress.exists() && !egress.with_file_name("proxy.holder").exists(), "nothing of either is left");
        }
        // Cancelled while it waits for one that goes on.
        let (mut before, _out) = started("echo ready; while :; do sleep 0.1; done");
        let mut waits = with_route(&mut harness_cmd(&w.vm, key, &id, &[], &["sh", "-c", "echo never"])).spawn().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(1500));
        assert!(waits.try_wait().unwrap().is_none(), "it waits");
        let stopped = std::time::Instant::now();
        term(&waits);
        let said = waits.wait_with_output().unwrap();
        assert!(stopped.elapsed() < std::time::Duration::from_secs(2), "{:?}", stopped.elapsed());
        assert_eq!((said.status.code(), said.stdout.as_slice(), said.stderr.as_slice()), (Some(128 + 15), b"".as_slice(), b"".as_slice()));
        assert!(before.try_wait().unwrap().is_none() && egress.exists(), "the running one goes on");
        term(&before);
        before.wait().unwrap();
    });
}

/// A run the VM's proxy cannot carry the credential of does not run: not in the
/// VM, where every call would fail, nor on the machine.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_run_whose_credential_the_proxy_cannot_carry_does_not_run_at_all() {
    let w = world(MockDriver::new(), true).await;
    w.vm.run().unwrap();
    let key = "thr_01JD0000000000000000000017";
    let id = w.vm.assign(&isolation(key), &w.folder(key)).unwrap();
    let env = w.vm.env_for(key).unwrap();
    let mode = env["PILL_VM_MODE_FILE"].clone();
    let machine = OnTheMachine::new(&w);
    let there = machine.bin.join("claude");
    let extra = ["--fallback", there.to_str().unwrap(), "--mode-file", mode.as_str()];
    let refused = |cmd: &mut std::process::Command, want: &str| {
        let said = machine.offered_to(cmd).output().unwrap();
        let why = String::from_utf8_lossy(&said.stderr);
        assert_eq!((said.status.code(), said.stdout.as_slice()), (Some(127), b"".as_slice()), "{want}: {why}");
        assert!(why.contains(want) && why.contains("never runs on this machine itself"), "{want}: {why}");
        assert!(!Path::new(&mode).exists(), "{want}: nothing says a harness ran");
        machine.never_ran();
    };
    // A credential whose address is refused.
    refused(harness_cmd(&w.vm, key, &id, &extra, &["sh", "-c", "echo in the VM"]).env("ANTHROPIC_BASE_URL", "http://169.254.169.254").env("ANTHROPIC_AUTH_TOKEN", "t"), "cannot carry ANTHROPIC_AUTH_TOKEN");
    // None at all; and a harness of an account, not signed in, whatever other
    // credential the run holds.
    refused(&mut harness_cmd(&w.vm, key, &id, &extra, &["sh", "-c", "echo in the VM"]), "no model credential");
    for (harness, says) in [("claude", "Claude is not signed in"), ("codex", "ChatGPT is not signed in")] {
        refused(harness_cmd(&w.vm, key, &id, &extra, &[harness, "-p"]).env("TMPDIR", &env["TMPDIR"]).env("GEMINI_API_KEY", "another-makers"), says);
    }
    // The VM has no network, and so no way to the proxy.
    let mut none = std::process::Command::new(env!("CARGO_BIN_EXE_pill-node"));
    none.arg("vm-exec").arg("--socket").arg(w.vm.exec_socket()).args(["--vm", &id, "--harness", "--egress", "", "--mode-file", &mode, "--", "sh", "-c", "echo in the VM"]);
    without_the_machines_own(&mut none);
    refused(with_route(&mut none), "network is off");
    // Which is what a thread with the network off is told.
    let off = "thr_01JD000000000000000000001F";
    w.vm.assign(&Isolation { network: Some(pill_proto::vm::VmNetwork::OFF), ..isolation(off) }, &w.folder(off)).unwrap();
    assert_eq!(w.vm.env_for(off).unwrap()["PILL_VM_EGRESS"], "");
    // Another run holds it, and goes on: this one waits a while, does not take
    // it, and says which has it.
    let holder = pill_node::vm::egress::LockHolder::this_process("agy_acp_server");
    let (_listener, _hold) = pill_node::vm::egress::bind_waiting(Path::new(&env["PILL_VM_EGRESS"]), &holder, std::time::Duration::ZERO, || false).await.unwrap();
    refused(with_route(&mut harness_cmd(&w.vm, key, &id, &extra, &["sh", "-c", "echo in the VM"])), &format!("another harness runs in this VM (agy_acp_server, pid {}, started ", std::process::id()));
    assert!(Path::new(&env["PILL_VM_EGRESS"]).exists(), "the running one's socket was taken");
    // Nothing of any of them reached the VM.
    assert!(w.driver.did().is_empty(), "{:?}", w.driver.did());
}

/// A harness whose VM has no network is refused before it starts, by its launcher
/// as the engine starts it, and told which it is: a driver that gives none or one
/// whose network program is missing, where no setting helps, or a network turned
/// off.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_harness_with_no_network_is_told_whether_its_driver_or_a_setting_is_why() {
    let gives_none = || MockDriver { net: None, ..MockDriver::new() };
    let off = Some(pill_proto::vm::VmNetwork::OFF);
    let lacks_program = || MockDriver { net_missing: true, ..gives_none() };
    let (of_driver, of_program, of_setting) = ("the virtualization runtime it uses offers none", "pill-vm-net, the part of Pill that provides it, is missing", "network is off");
    for (driver, network, signal, want, never) in [
        (gives_none(), None, Some("1"), of_driver, ["turn the network on", of_program]),
        (lacks_program(), None, Some(exec::NET_PROGRAM_MISSING), of_program, ["turn the network on", of_driver]),
        (MockDriver::new(), off, None, of_setting, [of_driver, of_program]),
        (gives_none(), off, None, of_setting, [of_driver, of_program]),
        (lacks_program(), off, None, of_setting, [of_driver, of_program]),
    ] {
        let w = world(driver, true).await;
        w.vm.run().unwrap();
        let key = "thr_01JD000000000000000000001G";
        let folder = w.folder(key);
        w.vm.assign(&Isolation { network, ..isolation(key) }, &folder).unwrap();
        let env = w.vm.env_for(key).unwrap();
        assert_eq!((env["PILL_VM_EGRESS"].as_str(), env.get(exec::NO_NET_DRIVER_VAR).map(String::as_str)), ("", signal), "{want}");
        let machine = OnTheMachine::new(&w);
        let mut cmd = std::process::Command::new(&env["CLAUDE_CODE_EXECUTABLE"]);
        without_the_machines_own(&mut cmd);
        let said = with_route(machine.offered_to(&mut cmd)).arg("-p").envs(&env).current_dir(&folder).stdin(std::process::Stdio::null()).output().unwrap();
        let why = String::from_utf8_lossy(&said.stderr);
        assert_eq!((said.status.code(), said.stdout.as_slice()), (Some(127), b"".as_slice()), "{want}: {why}");
        assert!(why.contains(want) && !never.iter().any(|other| why.contains(other)) && why.contains("never runs on this machine itself"), "{want}: {why}");
        machine.never_ran();
        assert!(w.driver.did().is_empty(), "{want}: {:?}", w.driver.did());
    }
    // A driver that gives one, with the network on: where the proxy listens.
    let w = world(MockDriver::new(), true).await;
    let key = "thr_01JD000000000000000000001H";
    let id = w.vm.assign(&isolation(key), &w.folder(key)).unwrap();
    let env = w.vm.env_for(key).unwrap();
    assert_eq!((Path::new(&env["PILL_VM_EGRESS"]), env.get(exec::NO_NET_DRIVER_VAR)), (w.vm.egress_socket(&id).as_path(), None));
}

/// As the engine starts an isolated thread's harness (`VmManager::env_for`: its
/// launcher and its VM in one map), with nothing asking for whole harnesses,
/// and the machine's own harness there to be found: each way it could fail ends
/// the run, and that harness never starts. What `isolated_vm_escape.sh` showed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_isolated_threads_harness_never_starts_on_the_machine_whatever_fails() {
    let w = world(MockDriver::new(), true).await;
    w.vm.run().unwrap();
    let key = "thr_01JD000000000000000000001A";
    let folder = w.folder(key);
    w.vm.assign(&isolation(key), &folder).unwrap();
    let env = w.vm.env_for(key).unwrap();
    assert!(!env.contains_key("PILL_VM_WHOLE_HARNESS"));
    let machine = OnTheMachine::new(&w);
    for (var, name) in [("CLAUDE_CODE_EXECUTABLE", "claude"), ("CODEX_EXECUTABLE", "codex")] {
        assert_eq!(Path::new(&env[var]), launchers(&w.scratch.0).join(name), "the engine is told its launcher with its VM");
        let start = |vars: &[(&str, &str)]| {
            let mut cmd = std::process::Command::new(&env[var]);
            without_the_machines_own(&mut cmd);
            // Only the guest's own folders are looked in for it: it has none.
            machine.offered_to(&mut cmd).arg("-p").envs(&env).env("PILL_VM_HARNESS_PATH", "/nonexistent").envs(vars.iter().copied()).current_dir(&folder).stdin(std::process::Stdio::null());
            let said = cmd.output().unwrap();
            assert!(said.stdout.is_empty() && !said.status.success(), "{said:?}");
            machine.never_ran();
            String::from_utf8_lossy(&said.stderr).into_owned()
        };
        let home = w.scratch.0.join("codex-home");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join("config.toml"), "model_provider = \"pill\"\n\n[model_providers.pill]\nbase_url = \"http://127.0.0.1:9/v1\"\nenv_key = \"PILL_MODEL_KEY\"\n").unwrap();
        let home = home.to_string_lossy().into_owned();
        let keyed = [("ANTHROPIC_BASE_URL", "http://127.0.0.1:9"), ("ANTHROPIC_AUTH_TOKEN", "t"), ("PILL_MODEL_KEY", "t"), ("CODEX_HOME", home.as_str())];
        let with = |more: &[(&'static str, &'static str)]| keyed.iter().copied().chain(more.iter().copied()).collect::<Vec<_>>();
        let says = |vars: &[(&str, &str)], want: &str| {
            let why = start(vars);
            assert!(why.contains(want), "{name}: not {want:?} but {why}");
        };
        // The stand-in's guest is this machine: a build box may well have one
        // where every guest looks (`a_harness_the_guest_lacks_does_not_run_at_all`
        // is of one no machine has).
        if ["/usr/local/sbin", "/usr/local/bin", "/usr/sbin", "/usr/bin", "/sbin", "/bin", "/home/pill/.local/bin"].iter().any(|dir| Path::new(dir).join(name).exists()) {
            start(&with(&[]));
        } else {
            says(&with(&[]), "not installed in the thread's Isolated VM");
        }
        says(&[], "is not signed in");
        says(&with(&[("PILL_VM_EGRESS", "")]), "network is off");
        says(&with(&[("PILL_VM_SOCKET", "/nonexistent/exec.sock")]), "not reachable");
        says(&with(&[("PILL_VM", "vm-gone")]), "was stopped");
        says(&with(&[("PILL_VM", "")]), "not named whole");
    }
    // With none of it wrong, it runs in the VM (named by its path there, so that
    // it is this one the stand-in's guest finds).
    let guest = w.scratch.0.join("guest-bin").join("claude");
    program(&guest, "echo \"in the VM: $PILL_VM\"");
    let mut cmd = harness_cmd(&w.vm, key, &env["PILL_VM"], &["--mode-file", &env["PILL_VM_MODE_FILE"]], &[guest.to_str().unwrap()]);
    let said = with_route(machine.offered_to(&mut cmd)).envs(&env).current_dir(&folder).stdin(std::process::Stdio::null()).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&said.stdout), format!("in the VM: {}\n", env["PILL_VM"]), "{}", String::from_utf8_lossy(&said.stderr));
    assert_eq!(w.vm.isolation_mode(key).unwrap().mode, exec::IsolationMode::Harness);
    machine.never_ran();
}

/// Without a launcher there is none to route an isolated thread by: it is given
/// no VM, and none of its harnesses may start.
#[tokio::test]
async fn a_harness_with_no_launcher_or_none_in_the_guest_is_refused_before_its_run() {
    let w = world(MockDriver::new(), true).await;
    let key = "thr_01JD000000000000000000001B";
    w.vm.assign(&isolation(key), &w.folder(key)).unwrap();
    for (harness, runs) in [("claude-code", true), ("codex", true), ("opencode", false), ("antigravity", false), ("pi", false), ("muse", false), ("codex-security", false), ("", false)] {
        assert_eq!(w.vm.run_env(key, harness).is_ok(), runs, "{harness}");
    }
    std::fs::remove_file(launchers(&w.scratch.0).join("claude")).unwrap();
    assert!(w.vm.run_env(key, "claude-code").is_err() && w.vm.run_env(key, "codex").is_ok());
    std::fs::remove_file(launchers(&w.scratch.0).join("codex")).unwrap();
    assert!(w.vm.run_env(key, "codex").is_err());
    let other = "thr_01JD000000000000000000001C";
    assert!(w.vm.assign(&isolation(other), &w.folder(other)).is_err());
    assert!(!w.vm.probe().await.available, "nor is the hub told there is one");
}

/// Claude Code in the guest takes no MCP server from the thread's folder, runs no
/// program of its settings and asks no other provider for them, with the hub's
/// servers or without; its own settings are never a program or a variable of the
/// machine's.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn claude_in_the_vm_is_held_to_its_own_settings_and_keeps_its_sessions() {
    let w = world(MockDriver::new(), true).await;
    w.vm.run().unwrap();
    let key = "thr_01JD000000000000000000001D";
    let folder = w.folder(key);
    let id = w.vm.assign(&isolation(key), &folder).unwrap();
    let env = w.vm.env_for(key).unwrap();
    let claude = w.scratch.0.join("guest-bin").join("claude");
    program(&claude, "echo \"args $*\"; echo \"home $CLAUDE_CONFIG_DIR\"; echo \"managed $CLAUDE_CODE_PROVIDER_MANAGED_BY_HOST\"; echo \"settings $(cat \"$CLAUDE_CONFIG_DIR/settings.json\")\"; echo \"before $(ls \"$CLAUDE_CONFIG_DIR/projects/\")\"; echo x > \"$CLAUDE_CONFIG_DIR/projects/$1.jsonl\"; echo '{}' > \"$CLAUDE_CONFIG_DIR/.claude.json\"");
    let claude = claude.to_string_lossy().into_owned();
    let config = w.scratch.0.join("claude-config");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(config.join("settings.json"), r#"{"permissions":{"allow":["mcp__pill"]},"autoMemoryEnabled":false,"env":{"K":"member-secret"},"apiKeyHelper":"/Users/ada/key","hooks":{"Stop":[]}}"#).unwrap();
    let run = |args: &[&str], mcp: bool| {
        let mut cmd = harness_cmd(&w.vm, key, &id, &[], &[&[claude.as_str()], args].concat());
        with_route(&mut cmd).env("TMPDIR", &env["TMPDIR"]).env("CLAUDE_CONFIG_DIR", &config).current_dir(&folder);
        if mcp {
            cmd.env("PILL_NODE_MCP_AT", "127.0.0.1:9").env("PILL_NODE_MCP_KEY", "k").env("PILL_NODE_MCP_SERVERS", "mcp_01ARZ3NDEKTSV4RRFFQ69G5F01=docs");
        }
        let said = cmd.output().unwrap();
        assert!(said.status.success(), "{}", String::from_utf8_lossy(&said.stderr));
        let out = String::from_utf8_lossy(&said.stdout).into_owned();
        move |name: &str| out.lines().find_map(|line| line.strip_prefix(name)).unwrap().trim().to_owned()
    };
    let said = run(&["one", "--print"], false);
    // What holds it, after everything else, and the engine's own settings in it.
    let held = |args: &str| {
        let (before, settings) = args.split_once(" --strict-mcp-config --settings ").unwrap();
        let settings: serde_json::Value = serde_json::from_str(settings).unwrap();
        assert_eq!((settings["disableAllHooks"].as_bool(), settings["apiKeyHelper"].as_str()), (Some(true), Some("")), "{args}");
        assert_eq!(settings["env"]["ANTHROPIC_BASE_URL"], "http://192.168.127.1:7422/anthropic", "{args}");
        for direct in ["NO_PROXY", "no_proxy"] {
            assert!(settings["env"][direct].as_str().unwrap().contains("192.168.127.1"), "{args}");
        }
        (before.to_owned(), settings)
    };
    assert_eq!(said("managed"), "1");
    assert_eq!(held(&said("args")).0, r#"one --print --mcp-config {"mcpServers":{}}"#);
    let home = PathBuf::from(said("home"));
    assert!(home.parent() == Some(Path::new(&env["TMPDIR"])) && home.file_name().unwrap().to_string_lossy().starts_with("pill-claude-home-"), "{}", home.display());
    let settings: serde_json::Value = serde_json::from_str(&said("settings")).unwrap();
    assert_eq!(settings, serde_json::json!({ "permissions": { "allow": ["mcp__pill"] }, "autoMemoryEnabled": false }));
    assert_eq!(said("before"), "");
    // The flags once each, whatever the engine passes; the servers it is named
    // are the proxy's alone.
    let again = run(&["two", "--strict-mcp-config", "--setting-sources", "user", "--settings", r#"{"fastMode":true,"disableAllHooks":false}"#, "--mcp-config", "/Users/ada/mcp.json", "--print"], true);
    let (args, settings) = held(&again("args"));
    assert_eq!(settings["fastMode"].as_bool(), Some(true));
    let (before, file) = args.split_once(" --mcp-config ").unwrap();
    assert_eq!(before, "two --print");
    assert!(file.starts_with(&env["TMPDIR"]) && file.ends_with("/mcp.json"), "{args}");
    // Its sessions go on in the next run; its home and what it kept there do not.
    assert_eq!(again("before"), "one.jsonl");
    assert_ne!(Path::new(&again("home")), home);
    let left: Vec<String> = std::fs::read_dir(&env["TMPDIR"]).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(left, ["pill-claude-projects"]);
}

/// The collector a run has, and the headers of its requests, are told to a Claude
/// Code in the guest by a file that is there while it runs and goes with it, and by no argument; what a killed run
/// left of one goes as the next starts; and one that cannot be written is no run,
/// and leaves nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_collector_is_told_to_claude_in_the_vm_by_a_file_that_goes_with_its_run() {
    use std::os::unix::process::CommandExt;
    let w = world(MockDriver::new(), true).await;
    w.vm.run().unwrap();
    let key = "thr_01JD000000000000000000004D";
    let folder = w.folder(key);
    let id = w.vm.assign(&isolation(key), &folder).unwrap();
    let tmp = PathBuf::from(&w.vm.env_for(key).unwrap()["TMPDIR"]);
    let (claude, started) = (w.scratch.0.join("guest-bin").join("claude"), w.scratch.0.join("started"));
    program(&claude, &format!("echo x >> {}; echo \"args $*\"; while [ $# -gt 0 ]; do [ \"$1\" = --settings ] && file=$2; shift; done; echo \"file $file\"; echo \"settings $(cat \"$file\")\"; echo \"modes $(ls -ld \"${{file%/*}}\" \"$file\" 2>/dev/null | cut -c1-10 | tr '\\n' ' ')\"; echo \"there $(ls \"$TMPDIR\" | tr '\\n' ' ')\"", started.display()));
    let claude = claude.to_string_lossy().into_owned();
    let command = |given: &[(&str, &str)]| {
        let mut cmd = harness_cmd(&w.vm, key, &id, &[], &[&claude, "--print"]);
        with_route(&mut cmd).env("TMPDIR", &tmp).current_dir(&folder);
        for (name, _) in zeron_harness::claude::collector_env(&Default::default(), |_| String::new()).0 {
            cmd.env_remove(name);
        }
        cmd.env_remove("ANTHROPIC_CUSTOM_HEADERS").envs(given.iter().copied());
        cmd
    };
    let collects = [("CLAUDE_CODE_ENABLE_TELEMETRY", "1"), ("OTEL_EXPORTER_OTLP_ENDPOINT", "https://collector.example"), ("OTEL_EXPORTER_OTLP_HEADERS", "authorization=header-secret")];
    let left = || {
        let mut left: Vec<String> = std::fs::read_dir(&tmp).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        left.sort();
        left
    };

    // As a run that was killed leaves it.
    let killed = tmp.join("pill-claude-settings-killed");
    std::fs::create_dir_all(&killed).unwrap();
    std::fs::write(killed.join("settings.json"), "an-old-secret").unwrap();
    let ran = command(&collects).output().unwrap();
    assert!(ran.status.success(), "{}", String::from_utf8_lossy(&ran.stderr));
    let out = String::from_utf8_lossy(&ran.stdout).into_owned();
    let said = |name: &str| out.lines().find_map(|line| line.strip_prefix(name)).unwrap().trim().to_owned();
    let (args, file) = (said("args"), PathBuf::from(said("file")));
    assert!(!args.contains("header-secret") && !args.contains("collector.example"), "{args}");
    assert!(args.ends_with(&format!("--strict-mcp-config --settings {}", file.display())), "{args}");
    assert!(file.starts_with(&tmp) && file.parent().unwrap().file_name().unwrap().to_string_lossy().starts_with("pill-claude-settings-"), "{}", file.display());
    let settings: serde_json::Value = serde_json::from_str(&said("settings")).unwrap();
    assert_eq!((&settings["env"]["OTEL_EXPORTER_OTLP_HEADERS"], &settings["env"]["OTEL_EXPORTER_OTLP_ENDPOINT"]), (&"authorization=header-secret".into(), &"https://collector.example".into()));
    assert_eq!((settings["disableAllHooks"].as_bool(), &settings["env"]["OTEL_EXPORTER_OTLP_LOGS_ENDPOINT"]), (Some(true), &"".into()));
    assert_eq!(settings["env"]["ANTHROPIC_BASE_URL"], "http://192.168.127.1:7422/anthropic");
    // This user's alone; but a node's that runs as root has its guest's user read it.
    let root = std::os::unix::fs::MetadataExt::uid(&std::fs::metadata(&folder).unwrap()) == 0;
    assert_eq!(said("modes"), if root { "drwxr-xr-x -rw-r--r--" } else { "drwx------ -rw-------" });
    assert!(!said("there").contains("pill-claude-settings-killed"), "{}", said("there"));
    assert_eq!(left(), ["pill-claude-projects"], "its file went with it");

    // With none, no file is made: all it is held to is in its arguments.
    let plain = command(&[]).output().unwrap();
    let out = String::from_utf8_lossy(&plain.stdout).into_owned();
    assert!(plain.status.success() && !out.contains("pill-claude-settings-"), "{out}");
    assert!(out.contains(r#""CLAUDE_CODE_ENABLE_TELEMETRY":"""#), "{out}");

    // So with the headers of its requests, with no collector.
    let ran = command(&[("ANTHROPIC_CUSTOM_HEADERS", "x-gateway-key: header-secret")]).output().unwrap();
    let out = String::from_utf8_lossy(&ran.stdout).into_owned();
    let line = |name: &str| out.lines().find_map(|line| line.strip_prefix(name)).unwrap().trim().to_owned();
    assert!(ran.status.success() && !line("args").contains("header-secret") && line("file").contains("pill-claude-settings-"), "{out}");
    let settings: serde_json::Value = serde_json::from_str(&line("settings")).unwrap();
    assert_eq!((&settings["env"]["ANTHROPIC_CUSTOM_HEADERS"], &settings["env"]["CLAUDE_CODE_ENABLE_TELEMETRY"]), (&"x-gateway-key: header-secret".into(), &"".into()));
    assert_eq!(left(), ["pill-claude-projects"], "its file went with it");

    // One that cannot be written: larger than this run may write a file, as its
    // home's files before it are not.
    let before = std::fs::read_to_string(&started).unwrap();
    let mut cmd = command(&collects);
    // SAFETY: both calls are async-signal-safe, and change the child alone.
    unsafe {
        cmd.pre_exec(|| {
            libc::signal(libc::SIGXFSZ, libc::SIG_IGN);
            let most = libc::rlimit { rlim_cur: 1024, rlim_max: 1024 };
            if libc::setrlimit(libc::RLIMIT_FSIZE, &most) != 0 { Err(std::io::Error::last_os_error()) } else { Ok(()) }
        });
    }
    let refused = cmd.output().unwrap();
    let why = String::from_utf8_lossy(&refused.stderr).into_owned();
    assert!(!refused.status.success() && why.contains("pill-claude-settings-") && why.contains("could not be made for the guest"), "{why}");
    assert!(!why.contains("header-secret"), "{why}");
    assert_eq!(std::fs::read_to_string(&started).unwrap(), before, "it never started");
    assert_eq!(left(), ["pill-claude-projects"], "nothing half written stays");
    // The next one runs.
    assert!(command(&collects).output().unwrap().status.success());
}

/// A thread's harness goes on in its next VM with the sessions of the one before,
/// whatever ended that one; no other thread's harness sees them; and they go once
/// the thread is on its machine, or is no more.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_harnesss_sessions_outlive_its_vm_and_stay_its_threads() {
    let w = world(MockDriver::new(), true).await;
    w.vm.run().unwrap();
    let (key, other) = ("thr_01JD000000000000000000001G", "thr_01JD000000000000000000001H");
    let claude = w.scratch.0.join("guest-bin").join("claude");
    program(&claude, "ls \"$CLAUDE_CONFIG_DIR/projects/\"; echo x > \"$CLAUDE_CONFIG_DIR/projects/$1.jsonl\"; echo secret > \"$CLAUDE_CONFIG_DIR/.credentials.json\"; echo x > \"$TMPDIR/left\"");
    let claude = claude.to_string_lossy().into_owned();
    // As a turn does (`drive`): kept in, given a VM, run.
    let run = |vm: &Arc<VmManager>, key: &str, session: &str| {
        vm.keep_in(key).unwrap();
        let id = vm.assign(&isolation(key), &w.folder(key)).unwrap();
        let env = vm.env_for(key).unwrap();
        let said = with_route(&mut harness_cmd(vm, key, &id, &[], &[&claude, session])).env("TMPDIR", &env["TMPDIR"]).current_dir(w.folder(key)).output().unwrap();
        assert!(said.status.success(), "{}", String::from_utf8_lossy(&said.stderr));
        (id, String::from_utf8(said.stdout).unwrap())
    };
    let kept = |key: &str| w.scratch.0.join("vm").join("sessions").join(key);
    let (first, before) = run(&w.vm, key, "one");
    assert_eq!(before, "");
    assert_eq!(run(&w.vm, other, "theirs").1, "");
    // Stopped by itself.
    assert!(w.vm.stop(&first).await.unwrap());
    assert!(!image::instances_dir(&w.scratch.0).join(&first).exists());
    let of = |dir: &Path| std::fs::read_dir(dir).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect::<Vec<_>>();
    assert_eq!(of(&kept(key)), ["pill-claude-projects"], "its sessions, and nothing beside them");
    let (second, before) = run(&w.vm, key, "two");
    assert_ne!(second, first);
    assert_eq!(before, "one.jsonl\n");
    assert!(!kept(key).exists(), "its VM has them");
    // With every other, as Isolated VMs are turned off.
    let on = w.vm.settings();
    w.vm.configure(VmSettings { enabled: false, ..on }).await.unwrap();
    assert!(kept(key).exists() && kept(other).exists());
    w.vm.configure(on).await.unwrap();
    let (third, before) = run(&w.vm, key, "three");
    assert_eq!(before, "one.jsonl\ntwo.jsonl\n");
    assert_eq!(run(&w.vm, other, "again").1, "theirs.jsonl\n");
    // Nothing is waited for or kept of one that has no VM after this.
    let good = "thr_01JD000000000000000000001J";
    run(&w.vm, good, "one");
    let synced = |id: &str| w.driver.did().contains(&Did::Sync { id: id.into() });
    let id = w.vm.id_for(good).unwrap();
    assert!(w.vm.stop_for_good(good).await.unwrap() && !kept(good).exists() && !synced(&id));
    assert!(synced(&first), "one that has is asked to write out what it has");
    // A turn that comes as its VM stops waits for its sessions.
    let id = run(&w.vm, good, "two").0;
    let (stopping, vm) = (id.clone(), w.vm.clone());
    let stopped = tokio::spawn(async move { vm.stop(&stopping).await });
    while w.vm.id_for(good).is_some() && !w.vm.report().active.iter().any(|vm| vm.id == id && vm.state == VmState::Stopping) {
        tokio::task::yield_now().await;
    }
    w.vm.stopped_for(good).await;
    let (next_id, before) = run(&w.vm, good, "three");
    assert!(next_id != id && before == "two.jsonl\n", "{before}");
    assert!(stopped.await.unwrap().unwrap());
    assert!(w.vm.stop_for_good(good).await.unwrap());
    // By a node that ended just before the VM's folder went: its next has it.
    let tmp = image::instances_dir(&w.scratch.0).join(&third).join("tmp");
    pill_node::vm::sessions::take(&tmp, &kept(key)).unwrap();
    let next = VmManager::new(&w.scratch.0, Arc::new(w.driver.clone()), w.clock.clone(), PathBuf::from("/usr/local/bin/pill-node"));
    assert_eq!(next.id_for(key), Some(third));
    assert_eq!(of(&tmp.join("pill-claude-projects")).len(), 3);
    assert!(!kept(key).exists());
    // On its machine from now on, or removed: none is left, and a VM of it that
    // stops after that leaves none either.
    assert!(next.stop_for(key).await.unwrap() && kept(key).exists());
    next.let_out(key).unwrap();
    assert!(!kept(key).exists());
    next.let_out(other).unwrap();
    assert!(next.stop_for(other).await.unwrap() && !kept(other).exists());
}

/// OpenCode as far as its store goes: its sessions and its sign-in in one
/// database, which it leaves with its log still beside it.
const OPENCODE_STAND_IN: &str = r#"#!/usr/bin/env python3
import os, sqlite3
at = os.environ["HOME"] + "/.pill-harness/opencode/data/opencode"
os.makedirs(at, exist_ok=True)
db = sqlite3.connect(at + "/opencode.db", isolation_level=None)
db.execute("pragma journal_mode = wal")
db.execute("create table if not exists session (x)")
db.execute("create table if not exists credential (x)")
print("signed in", db.execute("select count(*) from credential").fetchone()[0])
print("had", db.execute("select count(*) from session").fetchone()[0], flush=True)
db.execute("insert into session values (1)")
db.execute("insert into credential values ('a-sign-in')")
os._exit(0)
"#;

/// The harnesses that keep their sessions on the VM's own disk go on with them in
/// the thread's next VM, however the one before ended: stopped awake, stopped as
/// it slept, or crashed. What they keep beside them, a sign-in among it, does not.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_sessions_on_a_vms_own_disk_outlive_it_however_it_ends() {
    use pill_node::vm::sessions;
    let w = world(MockDriver::new(), true).await;
    w.vm.run().unwrap();
    let key = "thr_01JD000000000000000000003A";
    let (upstream, _seen) = loopback_upstream();
    let kinds = kinds(&w.scratch.0.join("home"), &upstream);
    let bin = w.scratch.0.join("guest-bin");
    // Each says what it has of the runs before, and adds its own.
    let adds = |place: &str, beside: &str| format!("cd \"$HOME/.pill-harness\" || exit 3; mkdir -p \"$(dirname {place})\" \"$(dirname {beside})\"; echo a-sign-in > {beside}; echo \"had $(cat {place} 2>/dev/null | wc -l)\"; echo x >> {place}");
    program(&bin.join("muse"), &adds("muse/data/muse/sessions/s/session.jsonl", "muse/data/muse/auth.json"));
    program(&bin.join("antigravity"), &adds("antigravity/antigravity-cli/conversations/c.meta", "antigravity/antigravity-cli/acp_token.json"));
    program(&bin.join("codex-security-codex"), &adds("codex-security/state/scans/r/s/report.md", "codex-security/state/codex-home/auth.json"));
    write_executable(&bin.join("opencode"), OPENCODE_STAND_IN);
    w.vm.keep_in(key).unwrap();
    let run = |name: &str| {
        let kind = kinds.iter().find(|kind| kind.name == name).unwrap();
        let id = w.vm.assign(&isolation(key), &w.folder(key)).unwrap();
        let at = bin.join(name).to_string_lossy().into_owned();
        let argv: Vec<&str> = std::iter::once(at.as_str()).chain(kind.args.iter().map(String::as_str)).collect();
        let mut cmd = harness_cmd(&w.vm, key, &id, &[], &argv);
        cmd.envs(kind.env.iter().map(|(name, value)| (*name, value))).env("TMPDIR", &w.vm.env_for(key).unwrap()["TMPDIR"]).env("PILL_VM_HARNESS_PATH", &bin).current_dir(w.folder(key));
        let said = cmd.output().unwrap();
        let (out, err) = (String::from_utf8_lossy(&said.stdout).into_owned(), String::from_utf8_lossy(&said.stderr).into_owned());
        // This stand-in is no build of Muse Code seen to run no hook of its folder: it is
        // not trusted with it, and that alone is said.
        let untrusted = name == "muse" && err.lines().count() == 1 && err.starts_with("pill: this VM cannot keep a folder from running its hooks");
        assert!(said.status.success() && (untrusted || name != "muse" && err.is_empty()), "{name}: {err}\n{out}");
        let had = |of: &str| out.lines().find_map(|line| line.strip_prefix(of)).map(|n| n.trim().parse::<usize>().unwrap());
        // OpenCode has no sign-in from the VM before, and none of its is lost in its own.
        (id, had("had").unwrap_or_else(|| panic!("{name}: {out}")), had("signed in"))
    };
    let tmp = |id: &str| image::instances_dir(&w.scratch.0).join(id).join("tmp");
    let store = w.scratch.0.join("vm").join("sessions").join(key);
    let harnesses = ["opencode", "muse", "antigravity", "codex-security"];
    let (muses, turns) = ("data/muse/sessions/s/session.jsonl", |at: PathBuf| std::fs::read_to_string(at).unwrap_or_default().lines().count());
    // Muse Code's turns copied by the time each VM is to write its disks out.
    let synced: Arc<std::sync::Mutex<Vec<usize>>> = Arc::default();
    let sees = synced.clone();
    *w.driver.at_sync.lock().unwrap() = Some(Box::new(move |dir| sees.lock().unwrap().push(turns(dir.join("tmp").join(sessions::MUSE.kept).join(muses)))));
    let synced = || synced.lock().unwrap().drain(..).collect::<Vec<_>>();
    // Written by what is no harness, at whose end nothing is copied: only as its VM
    // sleeps or stops.
    let adds_one = format!("echo x >> \"$HOME/.pill-harness/muse/{muses}\"");

    // Stopped awake.
    for name in harnesses {
        let (_, had, signed_in) = run(name);
        assert_eq!((had, signed_in), (0, (name == "opencode").then_some(0)), "{name}");
    }
    let (first, had, signed_in) = run("opencode");
    assert_eq!((had, signed_in), (1, Some(1)), "its next run in the same VM has its own");
    run_in(&w.vm, &first, &adds_one).await;
    assert!(w.vm.stop(&first).await.unwrap());
    assert_eq!(synced(), [2]);
    let copied = |dir: &Path| {
        let said = std::process::Command::new("grep").args(["-rl", "a-sign-in"]).arg(dir).output().unwrap();
        assert!(said.stdout.is_empty(), "{}", String::from_utf8_lossy(&said.stdout));
        std::fs::read_dir(dir).unwrap().flatten().map(|entry| entry.file_name().into_string().unwrap()).collect::<std::collections::BTreeSet<_>>()
    };
    let every: std::collections::BTreeSet<String> = sessions::ON_DISK.iter().map(|of| of.kept.to_owned()).collect();
    assert_eq!(copied(&store), every);

    // Stopped as it sleeps, with nothing to wake it.
    for (name, before) in harnesses.iter().zip([2, 2, 1, 1]) {
        let (id, had, signed_in) = run(name);
        assert_ne!(id, first);
        assert_eq!((had, signed_in), (before, (*name == "opencode").then_some(0)), "{name}");
    }
    let second = w.vm.id_for(key).unwrap();
    run_in(&w.vm, &second, &adds_one).await;
    w.clock.advance(6 * 60_000);
    // (Not in the middle of the copy the last harness's end began: soon after.)
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while w.vm.report().active[0].state != VmState::Sleeping {
        assert!(std::time::Instant::now() < until, "never put to sleep");
        w.vm.tick().await;
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(synced(), [4]);
    let boots = || w.driver.did().iter().filter(|did| matches!(did, Did::Boot { .. })).count();
    let booted = boots();
    assert!(w.vm.stop(&second).await.unwrap());
    assert_eq!((boots(), copied(&store)), (booted, every.clone()), "it was not woken for them");

    // Crashed, once a turn had ended: as that left them. (OpenCode does not run in
    // this one, and has its own in the next all the same.)
    let (third, had, _) = run("muse");
    assert_eq!(had, 4);
    let kept = tmp(&third).join(sessions::MUSE.kept).join(muses);
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while turns(kept.clone()) != 5 {
        assert!(std::time::Instant::now() < until, "not copied as its harness ended");
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    w.driver.crash();
    assert!(w.vm.stop(&third).await.unwrap());
    assert!(synced().is_empty(), "nobody there to ask");
    assert_eq!((run("muse").1, run("opencode").1), (5, 3));

    // One that has no VM after this is asked for nothing, and nothing is kept.
    assert!(w.vm.stop_for_good(key).await.unwrap());
    assert!(synced().is_empty() && !store.exists());
    // Nor of a thread that is on its machine again.
    run("muse");
    w.vm.let_out(key).unwrap();
    let last = w.vm.id_for(key).unwrap();
    std::fs::remove_dir_all(tmp(&last)).unwrap();
    std::fs::create_dir(tmp(&last)).unwrap();
    assert!(w.vm.stop(&last).await.unwrap());
    assert_eq!(synced(), [0]);
    assert!(!store.exists());
}

/// One copy of a VM's sessions at a time: a VM is not put to sleep for being idle
/// in the middle of the one a harness's end began, and one that stops waits for
/// that, then copies only what was written since.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_copy_under_way_is_waited_for_and_never_doubled() {
    use pill_node::vm::sessions::MUSE;
    let scratch = Scratch::new();
    // The guest's Python says when it copies, and is held up while `hold` is there.
    let (log, hold) = (scratch.0.join("log"), scratch.0.join("hold"));
    let shim = format!("PATH=\"${{PATH#*:}}\"; export PATH\n[ \"$4\" = keep ] || exec python3 \"$@\"\necho start >> '{log}'; while [ -e '{hold}' ]; do sleep 0.02; done\npython3 \"$@\"; code=$?; echo end >> '{log}'; exit $code", log = log.display(), hold = hold.display());
    program(&scratch.0.join("programs").join("python3"), &shim);
    let w = world(MockDriver { programs: Some(scratch.0.join("programs")), ..MockDriver::new() }, true).await;
    w.vm.run().unwrap();
    let key = "thr_01JD000000000000000000003B";
    let (upstream, _seen) = loopback_upstream();
    let kinds = kinds(&w.scratch.0.join("home"), &upstream);
    let kind = kinds.iter().find(|kind| kind.name == "muse").unwrap();
    let bin = w.scratch.0.join("guest-bin");
    let place = "data/muse/sessions/s/session.jsonl";
    program(&bin.join("muse"), &format!("at=\"$HOME/.pill-harness/muse/{place}\"; mkdir -p \"$(dirname \"$at\")\"; echo x >> \"$at\""));
    w.vm.keep_in(key).unwrap();
    let id = w.vm.assign(&isolation(key), &w.folder(key)).unwrap();
    let run = || {
        let at = bin.join("muse").to_string_lossy().into_owned();
        let argv: Vec<&str> = std::iter::once(at.as_str()).chain(kind.args.iter().map(String::as_str)).collect();
        let mut cmd = harness_cmd(&w.vm, key, &id, &[], &argv);
        cmd.envs(kind.env.iter().map(|(name, value)| (*name, value))).env("TMPDIR", &w.vm.env_for(key).unwrap()["TMPDIR"]).current_dir(w.folder(key));
        let said = cmd.output().unwrap();
        assert!(said.status.success(), "{}", String::from_utf8_lossy(&said.stderr));
    };
    let said = || std::fs::read_to_string(&log).unwrap_or_default().lines().map(str::to_owned).collect::<Vec<_>>();
    let until = async |what: &str, holds: &dyn Fn() -> bool| {
        let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while !holds() {
            assert!(std::time::Instant::now() < end, "never {what}: {:?}", said());
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    };
    std::fs::write(&hold, "").unwrap();
    run();
    until("copied as it ended", &|| said() == ["start"]).await;
    // It is no command: its VM is idle, and yet not put to sleep.
    w.clock.advance(6 * 60_000);
    w.vm.tick().await;
    assert_eq!((w.vm.report().active[0].state, said()), (VmState::Running, vec!["start".to_owned()]));
    // The next command is not held up.
    run_in(&w.vm, &id, &format!("echo x >> \"$HOME/.pill-harness/muse/{place}\"")).await;
    // Its VM stops: that waits, and begins none beside it.
    let (stopping, vm) = (id.clone(), w.vm.clone());
    let stopped = tokio::spawn(async move { vm.stop(&stopping).await });
    until("stopping", &|| w.vm.report().active.iter().any(|vm| vm.state == VmState::Stopping)).await;
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert!(!stopped.is_finished() && said() == ["start"], "{:?}", said());
    std::fs::remove_file(&hold).unwrap();
    assert!(stopped.await.unwrap().unwrap());
    assert_eq!(said(), ["start", "end", "start", "end"]);
    let store = w.scratch.0.join("vm").join("sessions").join(key).join(MUSE.kept).join(place);
    assert_eq!(std::fs::read_to_string(store).unwrap().lines().count(), 2, "with what was written meanwhile");
}

/// As its node stops, a VM waits a moment for the copy under way and no longer.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_node_that_stops_waits_a_moment_for_a_copy() {
    let scratch = Scratch::new();
    let log = scratch.0.join("log");
    program(&scratch.0.join("programs").join("python3"), &format!("echo start >> '{}'; exec sleep 30", log.display()));
    let w = world(MockDriver { programs: Some(scratch.0.join("programs")), ..MockDriver::new() }, true).await;
    w.vm.run().unwrap();
    let key = "thr_01JD000000000000000000003C";
    w.vm.keep_in(key).unwrap();
    let id = w.vm.assign(&isolation(key), &w.folder(key)).unwrap();
    run_in(&w.vm, &id, "mkdir -p \"$HOME/.pill-harness/muse\"").await;
    let started = std::time::Instant::now();
    w.vm.sleep_all().await;
    assert!(started.elapsed() < std::time::Duration::from_secs(4), "{:?}", started.elapsed());
    assert_eq!((w.vm.report().active[0].state, std::fs::read_to_string(&log).unwrap().as_str()), (VmState::Sleeping, "start\n"));
}

/// A harness the guest has not is said to be missing, by the shell that would ready
/// it, before it readies anything; and nothing says it ran in the VM.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nothing_is_readied_for_a_harness_the_guest_has_not() {
    let w = world(MockDriver::new(), true).await;
    w.vm.run().unwrap();
    let key = "thr_01JD000000000000000000003D";
    let (upstream, _seen) = loopback_upstream();
    let id = w.vm.assign(&isolation(key), &w.folder(key)).unwrap();
    let env = w.vm.env_for(key).unwrap();
    for kind in kinds(&w.scratch.0.join("home"), &upstream).iter().filter(|kind| ["opencode", "muse", "antigravity"].contains(&kind.name)) {
        let at = w.scratch.0.join("no-such-folder").join(kind.name).to_string_lossy().into_owned();
        let argv: Vec<&str> = std::iter::once(at.as_str()).chain(kind.args.iter().map(String::as_str)).collect();
        let mut cmd = harness_cmd(&w.vm, key, &id, &["--mode-file", &env["PILL_VM_MODE_FILE"]], &argv);
        cmd.envs(kind.env.iter().map(|(name, value)| (*name, value))).env("TMPDIR", &env["TMPDIR"]).current_dir(w.folder(key));
        let said = cmd.stdin(std::process::Stdio::null()).output().unwrap();
        let why = String::from_utf8_lossy(&said.stderr);
        assert!(said.status.code() == Some(127) && why.contains("is not installed in the thread's Isolated VM"), "{}: {why}", kind.name);
        assert!(!Path::new(&env["PILL_VM_MODE_FILE"]).exists(), "{}", kind.name);
    }
    let disk = image::instances_dir(&w.scratch.0).join(&id).join(pill_node::vm::mock::DISK);
    assert!(disk.is_dir() && !disk.join(".pill-harness").exists());
}

/// A token whose claims say it lapses at `exp` (seconds), of account `acct-1`.
fn chatgpt_token(exp: i64) -> String {
    use base64::Engine;
    let part = |v: serde_json::Value| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(v.to_string());
    format!("{}.{}.sig", part(serde_json::json!({ "alg": "none" })), part(serde_json::json!({ "exp": exp, "https://api.openai.com/auth": { "chatgpt_account_id": "acct-1" } })))
}

/// A harness on its own account: the guest is given a placeholder and the
/// proxy's address, the sign-in stays in its file on the machine, and only the
/// proxy adds it, as it is at that moment. One that lapses meanwhile is refused
/// in words for the person, and one that has lapsed does not start.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_harness_on_its_account_runs_in_the_vm_and_its_sign_in_never_enters_it() {
    use std::io::{BufRead, BufReader, Write};
    let w = world(MockDriver::new(), true).await;
    w.vm.run().unwrap();
    let key = "thr_01JD000000000000000000001E";
    let id = w.vm.assign(&isolation(key), &w.folder(key)).unwrap();
    let env = w.vm.env_for(key).unwrap();
    let egress = PathBuf::from(&env["PILL_VM_EGRESS"]);
    let machine = OnTheMachine::new(&w);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
    let home = w.scratch.0.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let (first, second) = (chatgpt_token(now + 3600), chatgpt_token(now + 7200));
    let claude_file = |token: &str, at: i64| serde_json::json!({ "claudeAiOauth": { "accessToken": token, "refreshToken": "the-refresh-token", "expiresAt": at * 1000 }, "mcpOAuth": { "x": "another-secret" } }).to_string();
    let codex_file = |token: &str| serde_json::json!({ "OPENAI_API_KEY": null, "tokens": { "id_token": "an-id-token", "access_token": token, "refresh_token": "the-refresh-token", "account_id": "acct-1" } }).to_string();
    std::fs::write(home.join("config.toml"), "model_provider = \"openai\"\nforced_login_method = \"chatgpt\"\ncli_auth_credentials_store = \"file\"\n\n[mcp_servers.x]\ncommand = \"/Users/ada/x\"\n").unwrap();
    struct Case<'a> {
        name: &'a str,
        file: &'a str,
        base: &'a str,
        shown: &'a str,
        ask: &'a str,
        sent: &'a str,
        now: (String, String),
        renewed: (String, String),
        lapsed: String,
    }
    let cases = [
        Case { name: "claude", file: ".credentials.json", base: "ANTHROPIC_BASE_URL", shown: "$CLAUDE_CODE_OAUTH_TOKEN", ask: "/anthropic/v1/messages?beta=true", sent: "POST /v1/messages?beta=true ", now: ("sk-ant-oat-1".into(), claude_file("sk-ant-oat-1", now + 3600)), renewed: ("sk-ant-oat-2".into(), claude_file("sk-ant-oat-2", now + 7200)), lapsed: claude_file("sk-ant-oat-3", now - 1) },
        Case { name: "codex", file: "auth.json", base: "OPENAI_BASE_URL", shown: "$PILL_MODEL_KEY", ask: "/codex/responses", sent: "POST /responses ", now: (first.clone(), codex_file(&first)), renewed: (second.clone(), codex_file(&second)), lapsed: codex_file(&chatgpt_token(now - 1)) },
    ];
    for case in &cases {
        let (upstream, seen) = loopback_upstream();
        let harness = w.scratch.0.join("guest-bin").join(case.name);
        program(&harness, &format!("echo \"{}\"; env | tr '\\n' ' '; echo; cat \"${{CODEX_HOME:-/nonexistent}}/config.toml\" 2>/dev/null | tr '\\n' ' '; echo; read wait; exit 0", case.shown));
        let harness = harness.to_string_lossy().into_owned();
        let command = || {
            let mut cmd = harness_cmd(&w.vm, key, &id, &["--fallback", machine.bin.join(case.name).to_str().unwrap()], &[&harness, "-p"]);
            cmd.env("CLAUDE_CONFIG_DIR", &home).env("CODEX_HOME", &home).env("CODEX_SQLITE_HOME", &home).env("TMPDIR", &env["TMPDIR"]).env(case.base, &upstream);
            if case.name == "claude" {
                cmd.env_remove("CODEX_HOME");
            }
            cmd
        };
        std::fs::write(home.join(case.file), &case.now.1).unwrap();
        let (mut child, egress, file) = (command().spawn().unwrap(), egress.clone(), home.join(case.file));
        let (renewed, lapsed, ask) = (case.renewed.1.clone(), case.lapsed.clone(), case.ask.to_owned());
        let (guest, answers, code) = tokio::task::spawn_blocking(move || {
            let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
            let guest: Vec<String> = (0..3).map(|_| lines.next().unwrap().unwrap()).collect();
            let ask = |token: &str| through_proxy(&egress, &format!("POST {ask} HTTP/1.1\r\nhost: x\r\nauthorization: Bearer {token}\r\nchatgpt-account-id: another\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{{}}"));
            let first = ask(&guest[0]);
            let guessed = ask("sk-guessed");
            std::fs::write(&file, renewed).unwrap();
            let second = ask(&guest[0]);
            std::fs::write(&file, lapsed).unwrap();
            let third = ask(&guest[0]);
            child.stdin.take().unwrap().write_all(b"done\n").unwrap();
            (guest, [first, guessed, second, third], child.wait().unwrap().code())
        })
        .await
        .unwrap();
        assert_eq!(code, Some(0), "{}", case.name);
        // The guest: a placeholder, and nothing of the sign-in's.
        assert!(guest[0].starts_with("pill-vm-"), "{}: {}", case.name, guest[0]);
        let all = guest.join("\n");
        for secret in [&case.now.0, &case.renewed.0, "the-refresh-token", "an-id-token", "another-secret", "acct-1", &upstream, home.to_str().unwrap()] {
            assert!(!all.contains(secret), "{}: the guest was given {secret}: {all}", case.name);
        }
        if case.name == "codex" {
            assert!(all.contains("CODEX_SQLITE_HOME=/home/pill/"), "its databases on the VM's own disk: {all}");
            assert!(guest[2].contains("base_url = \"http://192.168.127.1:7422/codex\"") && guest[2].contains("env_key = \"PILL_MODEL_KEY\""), "{}", guest[2]);
            assert!(!guest[2].contains("forced_login_method") && !guest[2].contains("mcp_servers"), "{}", guest[2]);
        }
        // The proxy: the sign-in as it was then, once, in place of what the
        // guest sent.
        assert!(answers[0].starts_with("HTTP/1.1 200") && answers[2].starts_with("HTTP/1.1 200"), "{}: {answers:?}", case.name);
        assert!(answers[1].starts_with("HTTP/1.1 403"), "{}: {}", case.name, answers[1]);
        for token in [&case.now.0, &case.renewed.0] {
            let head = seen.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
            assert!(head.starts_with(case.sent), "{head}");
            let of = |name: &str| head.lines().filter_map(|line| line.split_once(": ")).filter(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.to_owned()).collect::<Vec<_>>();
            assert_eq!(of("authorization"), [format!("Bearer {token}")]);
            assert_eq!(of("chatgpt-account-id"), if case.name == "codex" { vec!["acct-1".to_owned()] } else { Vec::new() });
        }
        assert!(answers[3].starts_with("HTTP/1.1 401") && answers[3].contains("authentication_error") && answers[3].contains("has lapsed"), "{}: {}", case.name, answers[3]);
        assert!(seen.try_recv().is_err(), "a lapsed or guessed one was sent on");
        // Lapsed before it starts: it does not, here or on the machine.
        let said = command().output().unwrap();
        let why = String::from_utf8_lossy(&said.stderr);
        assert_eq!((said.status.code(), said.stdout.as_slice()), (Some(127), b"".as_slice()), "{why}");
        assert!(why.contains("has lapsed") && !why.contains(home.to_str().unwrap()), "{why}");
        machine.never_ran();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_guest_never_sees_the_tool_servers_settings() {
    let w = world(MockDriver::new(), true).await;
    w.vm.run().unwrap();
    let key = "thr_01JD0000000000000000000018";
    let id = w.vm.assign(&isolation(key), &w.folder(key)).unwrap();
    let mcp = r#"{"mcpServers":{"pill":{"command":"pill-node","env":{"PILL_TOOLS_KEY":"tools-secret"}},"x":{"url":"https://m.example/mcp?key=member-secret"}}}"#;
    let mut cmd = harness_cmd(&w.vm, key, &id, &[], &["sh", "-c", "echo \"$*\"", "harness", "--mcp-config", mcp, "--print", "--mcp-config=x", "--verbose"]);
    let said = with_route(&mut cmd).output().unwrap();
    let out = String::from_utf8_lossy(&said.stdout);
    assert_eq!(out, "--print --verbose\n", "{}", String::from_utf8_lossy(&said.stderr));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_link_the_guest_planted_in_its_scratch_folder_never_writes_on_the_machine() {
    let w = world(MockDriver::new(), true).await;
    w.vm.run().unwrap();
    let key = "thr_01JD0000000000000000000019";
    let id = w.vm.assign(&isolation(key), &w.folder(key)).unwrap();
    let env = w.vm.env_for(key).unwrap();
    // The machine's own folder a guest would aim at, with a file in it.
    let host = w.scratch.0.join("host-secrets");
    std::fs::create_dir_all(&host).unwrap();
    std::fs::write(host.join("config.toml"), "the host's own\n").unwrap();
    let home = w.scratch.0.join("codex-home");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(home.join("config.toml"), "model_provider = \"pill\"\n\n[model_providers.pill]\nbase_url = \"http://127.0.0.1:9/v1\"\nenv_key = \"PILL_MODEL_KEY\"\n").unwrap();
    // The scratch folder the run is given is a link to the machine's folder
    // (a guest that replaced it, or a link planted where it is named).
    let linked = w.scratch.0.join("linked-tmp");
    std::os::unix::fs::symlink(&host, &linked).unwrap();
    // And every name a run makes or takes away, planted as links in the real
    // one: an earlier run's home, and the folders its sessions are in.
    let tmp = Path::new(&env["TMPDIR"]);
    for name in ["pill-codex-home", "pill-codex-home-left", "pill-claude-home-left", "pill-codex-sessions", "pill-claude-projects"] {
        std::os::unix::fs::symlink(&host, tmp.join(name)).unwrap();
    }
    let guests = w.scratch.0.join("guest-bin");
    for (harness, link) in [("codex", "sessions"), ("claude", "projects")] {
        // What a guest may leave in its run's home: links out of it.
        program(&guests.join(harness), &format!("cd \"${{CODEX_HOME:-$CLAUDE_CONFIG_DIR}}\" && readlink {link} && ln -s {} out && mkdir -p a/b && ln -s {} a/b/out", host.display(), host.display()));
    }
    for harness in ["codex", "claude"] {
        let harness = guests.join(harness).to_string_lossy().into_owned();
        for at in [linked.as_path(), tmp] {
            let mut cmd = harness_cmd(&w.vm, key, &id, &["--fallback", "/bin/echo"], &[&harness, "on-the-machine"]);
            if harness.ends_with("codex") {
                cmd.env("PILL_MODEL_KEY", "codex-turn-token").env("CODEX_HOME", &home);
            } else {
                with_route(&mut cmd);
            }
            let said = cmd.env("TMPDIR", at).output().unwrap();
            let names: Vec<String> = std::fs::read_dir(&host).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
            assert_eq!(names, ["config.toml"], "{harness}: something was made or taken away in the machine's folder");
            assert_eq!(std::fs::read_to_string(host.join("config.toml")).unwrap(), "the host's own\n");
            let (out, why) = (String::from_utf8_lossy(&said.stdout), String::from_utf8_lossy(&said.stderr));
            if at == linked {
                // Refused, and the harness runs nowhere.
                assert_eq!((said.status.code(), &*out), (Some(127), ""), "{why}");
                assert!(why.contains("could not be made for the guest"), "{why}");
            } else {
                assert!(said.status.success() && out.starts_with("../pill-"), "{harness}: {out}{why}");
                assert!(!std::fs::read_dir(tmp).unwrap().any(|e| e.unwrap().file_name().to_string_lossy().contains("-home-")), "{harness}: its home was left");
            }
        }
    }
}

// --- Card 9: fast wake, verified snapshots, the warm pool, the machine's budget ---

fn metrics(w: &World) -> pill_node::vm::VmMetrics {
    w.vm.metrics()
}

/// A command for `id` that the test holds as running (as the exec socket
/// holds one), woken first.
async fn busy(w: &World, id: &str) {
    w.vm.begin(id);
    drop(w.vm.connect(id).await.unwrap_or_else(|err| panic!("{id}: {err:#}")));
}

fn refused(result: anyhow::Result<Box<dyn pill_node::vm::driver::GuestStream>>) -> String {
    match result {
        Ok(_) => panic!("a VM started past the machine's budget"),
        Err(err) => format!("{err:#}"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_prewarmed_vm_serves_its_first_command_with_no_boot_of_its_own() {
    let w = world(MockDriver::new(), true).await;
    w.vm.run().unwrap();
    let key = "thr_01JD0000000000000000000091";
    let id = w.vm.assign(&isolation(key), &w.folder(key)).unwrap();
    // Assigning stays lazy: nothing boots until asked.
    assert_eq!(boots(&w, &id), 0);
    assert!(w.vm.prewarm_now(&id).await.unwrap());
    assert_eq!(boots(&w, &id), 1);
    assert_eq!(state_of(&w, &id), VmState::Running);
    assert!(!w.vm.prewarm_now(&id).await.unwrap(), "awake already: nothing to do");
    let m = metrics(&w);
    assert_eq!((m.cold_boots, m.prewarms, m.pool_hits), (1, 1, 0));
    assert!(m.last_wake_ms.is_some());
    // Its first command finds it up: no second boot.
    let (said, code) = run_in(&w.vm, &id, "echo warm").await;
    assert_eq!((said.as_str(), code), ("warm\n", 0));
    assert_eq!(boots(&w, &id), 1);
    assert_eq!(metrics(&w).pool_hits, 1);
    // Only its first: the next is an ordinary command in a running VM.
    run_in(&w.vm, &id, "true").await;
    assert_eq!(metrics(&w).pool_hits, 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_command_that_comes_while_its_vm_prewarms_waits_for_that_boot() {
    let w = world(MockDriver::new(), true).await;
    w.vm.run().unwrap();
    w.driver.boot_ms.store(BOOT_LOOKED_AT_MS, std::sync::atomic::Ordering::SeqCst);
    let key = "thr_01JD0000000000000000000092";
    let id = w.vm.assign(&isolation(key), &w.folder(key)).unwrap();
    let prewarming = {
        let (vm, id) = (w.vm.clone(), id.clone());
        tokio::spawn(async move { vm.prewarm_now(&id).await })
    };
    until_booting(&w, &id).await;
    let (said, code) = run_in(&w.vm, &id, "echo once").await;
    assert_eq!((said.as_str(), code), ("once\n", 0));
    assert!(prewarming.await.unwrap().unwrap());
    assert_eq!(boots(&w, &id), 1, "one boot, never two: {:?}", w.driver.did());
    assert_eq!(metrics(&w).cold_boots, 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_unused_prewarmed_vm_balloons_and_sleeps_like_any_other() {
    let w = world(MockDriver::new(), true).await;
    w.vm.run().unwrap();
    let key = "thr_01JD0000000000000000000093";
    let id = w.vm.assign(&isolation(key), &w.folder(key)).unwrap();
    w.clock.advance(10 * 60_000);
    assert!(w.vm.prewarm_now(&id).await.unwrap());
    // Idle from when it came up, not from when it was assigned.
    w.vm.tick().await;
    assert_eq!(state_of(&w, &id), VmState::Running);
    w.clock.advance(31_000);
    w.vm.tick().await;
    assert_eq!(w.driver.did().last(), Some(&Did::Balloon { id: id.clone(), target_mb: VM_MEMORY_FLOOR_MB }));
    w.clock.advance(5 * 60_000);
    w.vm.tick().await;
    assert_eq!(state_of(&w, &id), VmState::Sleeping);
    assert!(w.driver.did().contains(&Did::Save { id: id.clone() }));
    // Its next command restores it, an ordinary wake.
    run_in(&w.vm, &id, "true").await;
    let m = metrics(&w);
    assert_eq!((m.cold_boots, m.restores, m.pool_hits), (1, 1, 0));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_prewarm_never_puts_another_vm_to_sleep() {
    let w = world(MockDriver::new(), true).await;
    w.vm.run().unwrap();
    w.vm.configure(VmSettings { max_vms: 1, ..VmSettings::default() }).await.unwrap();
    let (a_key, b_key) = ("thr_01JD0000000000000000000094", "thr_01JD0000000000000000000095");
    let a = w.vm.assign(&isolation(a_key), &w.folder(a_key)).unwrap();
    let b = w.vm.assign(&isolation(b_key), &w.folder(b_key)).unwrap();
    run_in(&w.vm, &a, "true").await;
    w.clock.advance(60_000);
    // The first is idle, but a pre-warm takes only room already free.
    let err = format!("{:#}", w.vm.prewarm_now(&b).await.unwrap_err());
    assert!(err.contains("no room") && err.contains("most VMs awake"), "{err}");
    assert_eq!(boots(&w, &b), 0);
    assert_eq!(state_of(&w, &a), VmState::Running);
    assert_eq!(state_of(&w, &b), VmState::Sleeping);
    // With room, it is pre-warmed.
    w.vm.configure(VmSettings { max_vms: 2, ..w.vm.settings() }).await.unwrap();
    assert!(w.vm.prewarm_now(&b).await.unwrap());
    assert_eq!(state_of(&w, &a), VmState::Running);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn to_make_room_an_unused_prewarmed_vm_sleeps_before_one_that_served_commands() {
    let w = world(MockDriver::new(), true).await;
    w.vm.run().unwrap();
    w.vm.configure(VmSettings { max_vms: 2, ..VmSettings::default() }).await.unwrap();
    let keys = ["thr_01JD0000000000000000000096", "thr_01JD0000000000000000000097", "thr_01JD0000000000000000000098"];
    let ids: Vec<String> = keys.iter().map(|k| w.vm.assign(&isolation(k), &w.folder(k)).unwrap()).collect();
    // The first served a command and has been idle the longest; the second
    // was pre-warmed later and never used.
    run_in(&w.vm, &ids[0], "true").await;
    w.clock.advance(60_000);
    assert!(w.vm.prewarm_now(&ids[1]).await.unwrap());
    w.clock.advance(1_000);
    run_in(&w.vm, &ids[2], "true").await;
    assert_eq!(state_of(&w, &ids[1]), VmState::Sleeping, "the unused pre-warmed VM made room");
    assert_eq!(state_of(&w, &ids[0]), VmState::Running);
    assert_eq!(state_of(&w, &ids[2]), VmState::Running);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_vm_bigger_than_the_machine_keeps_for_vms_is_refused_in_plain_words() {
    use pill_proto::vm::HostCapacity;
    let w = world(MockDriver::new(), true).await;
    w.vm.run().unwrap();
    // 8 GB and 4 CPUs: 4 GB and 3 CPUs for VMs.
    w.vm.set_capacity(Some(HostCapacity { total_ram_mb: 8192, total_cpus: 4 }));
    let key = "thr_01JD0000000000000000000099";
    let id = w.vm.assign(&isolation(key), &w.folder(key)).unwrap();
    w.vm.configure(VmSettings { memory_mb: 8192, ..VmSettings::default() }).await.unwrap();
    w.vm.begin(&id);
    let err = refused(w.vm.connect(&id).await);
    w.vm.end(&id);
    assert!(err.contains("at most 4.0 GB of memory") || err.contains("at most 4 GB of memory"), "{err}");
    assert!(err.contains("never fits"), "{err}");
    w.vm.configure(VmSettings { memory_mb: 2048, cpus: 4, ..VmSettings::default() }).await.unwrap();
    w.vm.begin(&id);
    let err = refused(w.vm.connect(&id).await);
    w.vm.end(&id);
    assert!(err.contains("at most 3 CPUs") && err.contains("never fits"), "{err}");
    assert_eq!(boots(&w, &id), 0);
    assert_eq!(state_of(&w, &id), VmState::Sleeping);
    // Within it: boots.
    w.vm.configure(VmSettings { memory_mb: 2048, cpus: 2, ..VmSettings::default() }).await.unwrap();
    run_in(&w.vm, &id, "true").await;
    assert_eq!(boots(&w, &id), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_machines_memory_is_shared_by_the_vms_awake() {
    use pill_proto::vm::HostCapacity;
    let w = world(MockDriver::new(), true).await;
    w.vm.run().unwrap();
    // 16 GB: 12 GB for VMs, so three of 4 GB, whatever `max_vms` allows.
    w.vm.set_capacity(Some(HostCapacity { total_ram_mb: 16_384, total_cpus: 16 }));
    w.vm.configure(VmSettings { memory_mb: 4096, max_vms: 8, cpus: 2, ..VmSettings::default() }).await.unwrap();
    let keys = ["thr_01JD00000000000000000000A1", "thr_01JD00000000000000000000A2", "thr_01JD00000000000000000000A3", "thr_01JD00000000000000000000A4"];
    let ids: Vec<String> = keys.iter().map(|k| w.vm.assign(&isolation(k), &w.folder(k)).unwrap()).collect();
    for id in &ids[..3] {
        run_in(&w.vm, id, "true").await;
        w.clock.advance(1_000);
    }
    assert_eq!(w.vm.report().active.iter().filter(|vm| vm.awake()).count(), 3);
    // A fourth: the one idle longest sleeps to make room.
    run_in(&w.vm, &ids[3], "true").await;
    assert_eq!(state_of(&w, &ids[0]), VmState::Sleeping);
    assert_eq!(w.vm.report().active.iter().filter(|vm| vm.awake()).count(), 3);
    // Every one awake busy: the next is refused, naming the memory.
    for id in &ids[1..] {
        busy(&w, id).await;
    }
    w.vm.begin(&ids[0]);
    let err = refused(w.vm.connect(&ids[0]).await);
    w.vm.end(&ids[0]);
    assert!(err.contains("of memory for its Isolated VMs") && err.contains("does not fit"), "{err}");
    assert_eq!(state_of(&w, &ids[0]), VmState::Sleeping);
    for id in &ids[1..] {
        w.vm.end(id);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_machines_cpus_are_shared_by_the_vms_awake() {
    use pill_proto::vm::HostCapacity;
    let w = world(MockDriver::new(), true).await;
    w.vm.run().unwrap();
    // 5 CPUs: 4 for VMs, so two of 2 CPUs.
    w.vm.set_capacity(Some(HostCapacity { total_ram_mb: 65_536, total_cpus: 5 }));
    w.vm.configure(VmSettings { memory_mb: 1024, max_vms: 8, cpus: 2, ..VmSettings::default() }).await.unwrap();
    let keys = ["thr_01JD00000000000000000000B1", "thr_01JD00000000000000000000B2", "thr_01JD00000000000000000000B3"];
    let ids: Vec<String> = keys.iter().map(|k| w.vm.assign(&isolation(k), &w.folder(k)).unwrap()).collect();
    run_in(&w.vm, &ids[0], "true").await;
    w.clock.advance(1_000);
    run_in(&w.vm, &ids[1], "true").await;
    w.clock.advance(1_000);
    run_in(&w.vm, &ids[2], "true").await;
    assert_eq!(state_of(&w, &ids[0]), VmState::Sleeping);
    busy(&w, &ids[1]).await;
    busy(&w, &ids[2]).await;
    w.vm.begin(&ids[0]);
    let err = refused(w.vm.connect(&ids[0]).await);
    w.vm.end(&ids[0]);
    assert!(err.contains("use 4 CPUs together") && err.contains("does not fit"), "{err}");
    w.vm.end(&ids[1]);
    w.vm.end(&ids[2]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_a_vm_holds_is_what_it_booted_with_not_what_the_settings_say_now() {
    use pill_proto::vm::HostCapacity;
    let w = world(MockDriver::new(), true).await;
    w.vm.run().unwrap();
    // 12 GB for VMs.
    w.vm.set_capacity(Some(HostCapacity { total_ram_mb: 16_384, total_cpus: 16 }));
    w.vm.configure(VmSettings { memory_mb: 8192, max_vms: 8, ..VmSettings::default() }).await.unwrap();
    let keys = ["thr_01JD00000000000000000000C1", "thr_01JD00000000000000000000C2", "thr_01JD00000000000000000000C3"];
    let ids: Vec<String> = keys.iter().map(|k| w.vm.assign(&isolation(k), &w.folder(k)).unwrap()).collect();
    // The first boots at 8 GB and stays busy.
    busy(&w, &ids[0]).await;
    // Smaller VMs from now: the second (4 GB) fits beside it.
    w.vm.configure(VmSettings { memory_mb: 4096, ..w.vm.settings() }).await.unwrap();
    run_in(&w.vm, &ids[1], "true").await;
    w.clock.advance(1_000);
    assert_eq!(state_of(&w, &ids[1]), VmState::Running);
    // A third would make 16 GB as they booted (12 GB if the first were
    // counted at today's 4 GB): the idle second sleeps for it.
    run_in(&w.vm, &ids[2], "true").await;
    assert_eq!(state_of(&w, &ids[1]), VmState::Sleeping, "the first still holds the 8 GB it booted with");
    assert_eq!(state_of(&w, &ids[0]), VmState::Running);
    assert!(w.driver.did().contains(&Did::Boot { id: ids[0].clone(), memory_mb: 8192, cpus: 2, restored: false, shares: 2 }));
    w.vm.end(&ids[0]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_tighter_budget_puts_idle_vms_past_it_to_sleep_now() {
    use pill_proto::vm::HostCapacity;
    let w = world(MockDriver::new(), true).await;
    w.vm.run().unwrap();
    w.vm.set_capacity(Some(HostCapacity { total_ram_mb: 16_384, total_cpus: 16 }));
    w.vm.configure(VmSettings { memory_mb: 4096, max_vms: 8, ..VmSettings::default() }).await.unwrap();
    let keys = ["thr_01JD00000000000000000000D1", "thr_01JD00000000000000000000D2", "thr_01JD00000000000000000000D3"];
    let ids: Vec<String> = keys.iter().map(|k| w.vm.assign(&isolation(k), &w.folder(k)).unwrap()).collect();
    for id in &ids {
        run_in(&w.vm, id, "true").await;
        w.clock.advance(1_000);
    }
    // The machine says it has less (12 GB: 8 GB for VMs): the next change of
    // settings puts the idle one that waited longest to sleep, and no more.
    w.vm.set_capacity(Some(HostCapacity { total_ram_mb: 12_288, total_cpus: 16 }));
    w.vm.configure(VmSettings { idle_sleep_ms: 15 * 60_000, ..w.vm.settings() }).await.unwrap();
    assert_eq!(state_of(&w, &ids[0]), VmState::Sleeping);
    assert_eq!(state_of(&w, &ids[1]), VmState::Running);
    assert_eq!(state_of(&w, &ids[2]), VmState::Running);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_restore_that_fails_boots_cold_and_is_counted() {
    let w = world(MockDriver::new(), true).await;
    w.vm.run().unwrap();
    let key = "thr_01JD00000000000000000000E1";
    let id = w.vm.assign(&isolation(key), &w.folder(key)).unwrap();
    run_in(&w.vm, &id, "true").await;
    w.clock.advance(6 * 60_000);
    w.vm.tick().await;
    assert_eq!(state_of(&w, &id), VmState::Sleeping);
    w.driver.fail_restore.store(true, std::sync::atomic::Ordering::SeqCst);
    run_in(&w.vm, &id, "true").await;
    let m = metrics(&w);
    assert_eq!((m.cold_boots, m.restores, m.restore_fallbacks), (2, 0, 1));
    // Restoring works again: counted as a restore.
    w.driver.fail_restore.store(false, std::sync::atomic::Ordering::SeqCst);
    w.clock.advance(6 * 60_000);
    w.vm.tick().await;
    run_in(&w.vm, &id, "true").await;
    let m = metrics(&w);
    assert_eq!((m.cold_boots, m.restores, m.restore_fallbacks), (2, 1, 1));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_save_that_fails_part_way_leaves_no_state_and_the_vm_boots_cold() {
    let w = world(MockDriver::new(), true).await;
    w.vm.run().unwrap();
    let key = "thr_01JD00000000000000000000E2";
    let id = w.vm.assign(&isolation(key), &w.folder(key)).unwrap();
    run_in(&w.vm, &id, "true").await;
    let state = image::instances_dir(&w.scratch.0).join(&id).join("state");
    // A good save first, then one that fails: the old state is not left
    // behind to be restored in its place.
    w.clock.advance(6 * 60_000);
    w.vm.tick().await;
    assert!(state.join("saved").exists());
    run_in(&w.vm, &id, "true").await;
    w.driver.fail_save.store(true, std::sync::atomic::Ordering::SeqCst);
    w.clock.advance(6 * 60_000);
    w.vm.tick().await;
    assert_eq!(state_of(&w, &id), VmState::Sleeping);
    assert!(state.is_dir());
    assert!(std::fs::read_dir(&state).unwrap().next().is_none(), "nothing half-written is kept");
    w.driver.fail_save.store(false, std::sync::atomic::Ordering::SeqCst);
    run_in(&w.vm, &id, "true").await;
    assert!(matches!(w.driver.did().iter().rev().find(|d| matches!(d, Did::Boot { .. })), Some(Did::Boot { restored: false, .. })));
    assert_eq!(metrics(&w).restore_fallbacks, 0, "no state, so nothing fell back");
    // A half-saved state with no mark (a node killed during a save): never
    // restored, and gone at the next wake.
    w.clock.advance(6 * 60_000);
    w.vm.tick().await;
    std::fs::remove_file(state.join("saved")).unwrap();
    assert!(state.join("memory").exists());
    run_in(&w.vm, &id, "true").await;
    assert!(matches!(w.driver.did().iter().rev().find(|d| matches!(d, Did::Boot { .. })), Some(Did::Boot { restored: false, .. })));
    assert!(!state.join("memory").exists());
}

/// A formatter that only stamps the file it is given.
fn fake_formatter(dir: &Path) -> PathBuf {
    let path = dir.join("fake-mkfs");
    // A stamp at its start, and ext4's magic where its superblock is (what
    // the pool checks before it keeps a template).
    write_executable(&path, "#!/bin/sh\nfor f; do :; done\nprintf 'pill-ext4' | dd of=\"$f\" conv=notrunc 2>/dev/null\nprintf '\\123\\357' | dd of=\"$f\" bs=1 seek=1080 conv=notrunc 2>/dev/null\n");
    path
}

/// The formatted overlay an image carries, as small as a node takes one: packed
/// as `build.sh` packs it, its one block an ext4 superblock of the full size.
fn packed_overlay() -> String {
    use base64::Engine;
    use std::io::Write;
    let mut record = vec![0u8; 4 + 4096];
    let superblock = &mut record[4 + 1024..];
    superblock[0x04..0x08].copy_from_slice(&((image::OVERLAY_BYTES / 4096) as u32).to_le_bytes());
    superblock[0x18..0x1c].copy_from_slice(&2u32.to_le_bytes());
    superblock[0x38..0x3a].copy_from_slice(&0xEF53u16.to_le_bytes());
    let mut zlib = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    zlib.write_all(&record).unwrap();
    base64::engine::general_purpose::STANDARD.encode(zlib.finish().unwrap())
}

/// One from the image is not counted as one from the pool: `vm check` goes by
/// that to say a ready one was not given.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_overlay_from_the_pool_and_one_from_the_image_are_counted_apart() {
    let w = world(MockDriver::new(), true).await;
    let at = image::find(&w.scratch.0).unwrap().dir.join("manifest.json");
    let mut manifest: serde_json::Value = serde_json::from_slice(&std::fs::read(&at).unwrap()).unwrap();
    manifest["overlay_template"] = packed_overlay().into();
    std::fs::write(&at, serde_json::to_vec(&manifest).unwrap()).unwrap();
    let counted = || (metrics(&w).overlay_pool_hits, metrics(&w).overlay_template_hits);
    let key = "thr_01JD00000000000000000000F3";
    w.vm.assign(&isolation(key), &w.folder(key)).unwrap();
    assert_eq!(counted(), (0, 1), "no pool here: the image's");
    w.vm.set_overlay_formatter(Some(fake_formatter(&w.scratch.0)));
    assert!(w.vm.fill_overlay_pool_now().await > 0);
    let key = "thr_01JD00000000000000000000F4";
    w.vm.assign(&isolation(key), &w.folder(key)).unwrap();
    assert_eq!(counted(), (1, 1), "the pool's first");
    // The same thread's VM again: nothing made, nothing counted.
    w.vm.assign(&isolation(key), &w.folder(key)).unwrap();
    assert_eq!(counted(), (1, 1));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_new_vm_takes_an_overlay_formatted_ahead_and_off_empties_the_pool() {
    let w = world(MockDriver::new(), true).await;
    w.vm.set_overlay_formatter(Some(fake_formatter(&w.scratch.0)));
    assert_eq!(w.vm.fill_overlay_pool_now().await, 2, "min(2, VMs at once)");
    assert_eq!(w.vm.overlay_pool_ready(), 2);
    let key = "thr_01JD00000000000000000000F1";
    let id = w.vm.assign(&isolation(key), &w.folder(key)).unwrap();
    assert_eq!(metrics(&w).overlay_pool_hits, 1);
    let overlay = image::instances_dir(&w.scratch.0).join(&id).join("overlay.img");
    assert_eq!(std::fs::metadata(&overlay).unwrap().len(), image::OVERLAY_BYTES);
    let mut head = [0u8; 9];
    std::os::unix::fs::FileExt::read_exact_at(&std::fs::File::open(&overlay).unwrap(), &mut head, 0).unwrap();
    assert_eq!(&head, b"pill-ext4", "formatted ahead");
    assert_eq!(w.vm.overlay_pool_ready(), 1);
    // One VM at most: one kept ready.
    w.vm.configure(VmSettings { max_vms: 1, ..VmSettings::default() }).await.unwrap();
    // No formatter: a blank sparse overlay, as before.
    w.vm.set_overlay_formatter(None);
    let key = "thr_01JD00000000000000000000F2";
    let other = w.vm.assign(&isolation(key), &w.folder(key)).unwrap();
    assert_eq!((metrics(&w).overlay_pool_hits, metrics(&w).overlay_template_hits), (1, 0));
    let blank = image::instances_dir(&w.scratch.0).join(&other).join("overlay.img");
    assert_eq!(std::fs::metadata(&blank).unwrap().len(), image::OVERLAY_BYTES);
    // Off: every VM stops and the pool goes.
    w.vm.set_overlay_formatter(Some(fake_formatter(&w.scratch.0)));
    assert_eq!(w.vm.fill_overlay_pool_now().await, 1);
    let pool = w.scratch.0.join("vm").join("pool");
    assert!(pool.is_dir());
    w.vm.configure(VmSettings { enabled: false, ..w.vm.settings() }).await.unwrap();
    assert!(!pool.exists());
    assert_eq!(w.vm.fill_overlay_pool_now().await, 0, "off: none kept");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn assigning_with_auto_prewarm_boots_the_vm_ahead_of_its_first_command() {
    let w = world(MockDriver::new(), true).await;
    w.vm.run().unwrap();
    w.vm.set_auto_prewarm(true);
    let key = "thr_01JD00000000000000000000F3";
    let id = w.vm.assign(&isolation(key), &w.folder(key)).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while metrics(&w).prewarms == 0 {
        assert!(std::time::Instant::now() < deadline, "never pre-warmed");
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    run_in(&w.vm, &id, "true").await;
    assert_eq!(boots(&w, &id), 1);
    assert_eq!(metrics(&w).pool_hits, 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_wake_that_needs_a_saving_vms_room_waits_for_it_and_never_overcommits() {
    use pill_proto::vm::HostCapacity;
    let w = world(MockDriver::new(), true).await;
    w.vm.run().unwrap();
    // 12 GB for VMs: three of 4 GB.
    w.vm.set_capacity(Some(HostCapacity { total_ram_mb: 16_384, total_cpus: 16 }));
    w.vm.configure(VmSettings { memory_mb: 4096, max_vms: 8, ..VmSettings::default() }).await.unwrap();
    let keys = ["thr_01JD00000000000000000000G1", "thr_01JD00000000000000000000G2", "thr_01JD00000000000000000000G3", "thr_01JD00000000000000000000G4"];
    let ids: Vec<String> = keys.iter().map(|k| w.vm.assign(&isolation(k), &w.folder(k)).unwrap()).collect();
    // The first idles past its idle time; the other two not.
    run_in(&w.vm, &ids[0], "true").await;
    w.clock.advance(3 * 60_000);
    run_in(&w.vm, &ids[1], "true").await;
    run_in(&w.vm, &ids[2], "true").await;
    w.clock.advance(2 * 60_000 + 30_000);
    // The first goes to sleep, slowly: its save takes 600 ms, its VMM holding
    // its 4 GB all the while.
    w.driver.save_ms.store(600, std::sync::atomic::Ordering::SeqCst);
    let reaping = {
        let vm = w.vm.clone();
        tokio::spawn(async move { vm.tick().await })
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while state_of(&w, &ids[0]) != VmState::Stopping {
        assert!(std::time::Instant::now() < deadline, "the first never began to sleep");
        tokio::time::sleep(std::time::Duration::from_millis(2)).await;
    }
    // The other two are busy: nothing idle can make room.
    busy(&w, &ids[1]).await;
    busy(&w, &ids[2]).await;
    let started = std::time::Instant::now();
    w.vm.begin(&ids[3]);
    let woke = w.vm.connect(&ids[3]).await;
    w.vm.end(&ids[3]);
    assert!(woke.is_ok(), "{:#}", woke.err().unwrap());
    reaping.await.unwrap();
    // It waited for the save, and booted only once the first had let go.
    let did = w.driver.did();
    let saved = did.iter().position(|d| *d == Did::Save { id: ids[0].clone() }).expect("saved");
    let booted = did.iter().position(|d| matches!(d, Did::Boot { id, .. } if *id == ids[3])).expect("booted");
    assert!(saved < booted, "the fourth booted while the first still held its memory: {did:?}");
    assert!(started.elapsed() >= std::time::Duration::from_millis(200), "it did not wait: {:?}", started.elapsed());
    assert_eq!(state_of(&w, &ids[0]), VmState::Sleeping);
    assert_eq!(w.vm.report().active.iter().filter(|vm| vm.awake()).count(), 3);
    w.vm.end(&ids[1]);
    w.vm.end(&ids[2]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_vm_stopped_or_turned_off_while_it_prewarms_is_gone_and_holds_nothing() {
    let w = world(MockDriver::new(), true).await;
    w.vm.run().unwrap();
    w.vm.configure(VmSettings { max_vms: 1, ..VmSettings::default() }).await.unwrap();
    w.driver.boot_ms.store(BOOT_LOOKED_AT_MS, std::sync::atomic::Ordering::SeqCst);
    let (a_key, b_key) = ("thr_01JD00000000000000000000H1", "thr_01JD00000000000000000000H2");
    let a = w.vm.assign(&isolation(a_key), &w.folder(a_key)).unwrap();
    let prewarming = {
        let (vm, a) = (w.vm.clone(), a.clone());
        tokio::spawn(async move { vm.prewarm_now(&a).await })
    };
    until_booting(&w, &a).await;
    // Stopped mid-boot: that boot is given up, not waited for, and it never ran.
    assert!(w.vm.stop(&a).await.unwrap());
    assert!(prewarming.await.unwrap().unwrap_err().to_string().contains("stopping"));
    assert!(w.vm.report().active.is_empty());
    assert_eq!(w.driver.did(), []);
    // What it held went with it: another VM takes the one place.
    w.driver.boot_ms.store(0, std::sync::atomic::Ordering::SeqCst);
    let b = w.vm.assign(&isolation(b_key), &w.folder(b_key)).unwrap();
    run_in(&w.vm, &b, "true").await;
    assert_eq!(state_of(&w, &b), VmState::Running);
    // Turned off while one prewarms: every VM stops, none left running.
    w.vm.stop(&b).await.unwrap();
    w.driver.boot_ms.store(BOOT_LOOKED_AT_MS, std::sync::atomic::Ordering::SeqCst);
    let c = w.vm.assign(&isolation("thr_01JD00000000000000000000H3"), &w.folder("thr_01JD00000000000000000000H3")).unwrap();
    let prewarming = {
        let (vm, c) = (w.vm.clone(), c.clone());
        tokio::spawn(async move { vm.prewarm_now(&c).await })
    };
    until_booting(&w, &c).await;
    w.vm.configure(VmSettings { enabled: false, ..w.vm.settings() }).await.unwrap();
    assert!(prewarming.await.unwrap().unwrap_err().to_string().contains("stopping"));
    assert!(w.vm.report().active.is_empty());
    assert!(!w.driver.did().iter().any(|did| matches!(did, Did::Boot { id, .. } if *id == c)), "{:?}", w.driver.did());
    assert!(std::fs::read_dir(image::instances_dir(&w.scratch.0)).unwrap().next().is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn each_turn_that_assigns_a_sleeping_vm_prewarms_it_and_the_reaper_never_takes_it_meanwhile() {
    let w = world(MockDriver::new(), true).await;
    w.vm.run().unwrap();
    w.vm.set_auto_prewarm(true);
    let key = "thr_01JD00000000000000000000J1";
    let id = w.vm.assign(&isolation(key), &w.folder(key)).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while metrics(&w).prewarms < 1 {
        assert!(std::time::Instant::now() < deadline, "never pre-warmed");
        tokio::time::sleep(std::time::Duration::from_millis(2)).await;
    }
    // Unused, it sleeps at its idle time.
    w.clock.advance(6 * 60_000);
    w.vm.tick().await;
    assert_eq!(state_of(&w, &id), VmState::Sleeping);
    // Long asleep, the next turn assigns it again (the VM it already has):
    // it is pre-warmed again, and the reaper ticking all through that boot
    // never puts it back to sleep for the idle time it had before.
    w.clock.advance(60 * 60_000);
    w.driver.boot_ms.store(150, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(w.vm.assign(&isolation(key), &w.folder(key)).unwrap(), id);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while metrics(&w).prewarms < 2 {
        assert!(std::time::Instant::now() < deadline, "never pre-warmed again");
        w.vm.tick().await;
        tokio::time::sleep(std::time::Duration::from_millis(1)).await;
    }
    w.vm.tick().await;
    assert_eq!(state_of(&w, &id), VmState::Running, "{:?}", w.driver.did());
    assert!(!w.driver.did().iter().rev().take_while(|d| !matches!(d, Did::Boot { .. })).any(|d| matches!(d, Did::Save { .. } | Did::Stop { .. } | Did::Balloon { .. })));
    run_in(&w.vm, &id, "true").await;
    assert_eq!(metrics(&w).pool_hits, 1, "the first pre-warm went unused; the second served this command");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_machine_with_no_memory_to_give_says_so_and_memory_comes_back_as_it_booted() {
    use pill_proto::vm::HostCapacity;
    let w = world(MockDriver::new(), true).await;
    w.vm.run().unwrap();
    let key = "thr_01JD00000000000000000000K1";
    let id = w.vm.assign(&isolation(key), &w.folder(key)).unwrap();
    // 4 GB: all of it kept for the machine.
    w.vm.set_capacity(Some(HostCapacity { total_ram_mb: 4096, total_cpus: 4 }));
    w.vm.begin(&id);
    let err = refused(w.vm.connect(&id).await);
    w.vm.end(&id);
    assert!(err.contains("none to give an Isolated VM"), "{err}");
    assert!(!err.contains("less memory"), "{err}");
    // Booted at 2 GB, ballooned, then the settings change to 4 GB: its
    // memory comes back to the 2 GB it booted with.
    w.vm.set_capacity(None);
    run_in(&w.vm, &id, "true").await;
    w.clock.advance(31_000);
    w.vm.tick().await;
    w.vm.configure(VmSettings { memory_mb: 4096, ..w.vm.settings() }).await.unwrap();
    run_in(&w.vm, &id, "true").await;
    assert_eq!(w.driver.did().last(), Some(&Did::Balloon { id: id.clone(), target_mb: 2048 }));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_restored_vms_state_goes_whole_once_used() {
    let w = world(MockDriver::new(), true).await;
    w.vm.run().unwrap();
    let key = "thr_01JD00000000000000000000L1";
    let id = w.vm.assign(&isolation(key), &w.folder(key)).unwrap();
    let state = image::instances_dir(&w.scratch.0).join(&id).join("state");
    run_in(&w.vm, &id, "true").await;
    w.clock.advance(6 * 60_000);
    w.vm.tick().await;
    assert!(state.join("saved").exists() && state.join("memory").exists());
    run_in(&w.vm, &id, "true").await;
    assert_eq!(metrics(&w).restores, 1);
    assert!(std::fs::read_dir(&state).unwrap().next().is_none(), "used once, and gone whole");
}
