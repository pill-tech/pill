//! A real microVM, booted by this machine's driver (libkrun first, then
//! Virtualization.framework or cloud-hypervisor), checked as `pill-node vm
//! check` checks one: a command runs in the guest through the guest agent as
//! a user (never root), its output and exit come back, a file it writes shows
//! up in the shared folder on the machine; with the network on the guest
//! has eth0, resolves a name and fetches https://example.com, and never
//! reaches the machine's loopback, cloud metadata or the tailnet; off, it has
//! loopback alone, and turned off while it sleeps the VM boots again
//! without it. Its root is its own, not a `chroot`: a command there may make a
//! user namespace, and with it a sandbox that holds, as an agent's does. What
//! root in such a namespace could ask of the kernel and nothing here needs
//! (BPF, netfilter, io_uring, the kernel's ciphers, KCM) is refused or not
//! there.
//! Ignored unless asked for (CI's KVM job runs it):
//!
//!   PILL_VM_IMAGE=<dir build.sh filled> PILL_VM_KRUN=<pill-vm-krun> PILL_VM_NET=<pill-vm-net> \
//!     cargo test --manifest-path crates/node/Cargo.toml --test vm_real -- --ignored --nocapture
//!
//! `PILL_VM_DRIVER=krun|vz|ch` keeps one driver. `PILL_VM_CODEX=<folder>` (one
//! with Codex's `bin/codex` for the guest's processor, as `harness-pins.json`
//! pins it) also tries Codex's own sandbox in the guest. `PILL_VM_MUSE=1` runs the
//! pinned Muse Code in one (half a gigabyte, fetched; no sign-in). Each runs in a folder of its
//! own under /tmp (never a node's), with one VM, stopped at the end. The root
//! test's working folder is under /var/tmp, and goes however the test ends; what
//! is under /tmp stays where it fails, with the VM's console.

use pill_node::vm::check::{Options, Report, run};
use pill_proto::vm::VmNetwork;

async fn check(network: VmNetwork, switch: bool) -> Report {
    let image = std::env::var_os("PILL_VM_IMAGE").map(std::path::PathBuf::from);
    let report = run(Options { image, data: None, keep: false, memory_mb: None, network: Some(network), switch }).await.expect("the check ran");
    eprintln!("{}", serde_json::to_string_pretty(&report).unwrap());
    report
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "boots a real VM: needs KVM or Apple's hypervisor, an image and the helpers"]
async fn a_real_vm_with_the_network_reaches_the_internet_and_nothing_of_the_machines() {
    let report = check(VmNetwork::default(), true).await;
    assert!(report.problems.is_empty(), "{:#?}", report.problems);
    assert!(report.stdout.starts_with("Linux "), "uname -a: {}", report.stdout);
    let net = report.net.expect("the network was examined");
    assert_eq!(net.https, "200");
    assert!(net.reached.iter().all(|(_, code)| code == "000"), "{:?}", net.reached);
    // Its network turned off while it slept: booted again, loopback alone.
    let switched = report.switched.expect("the network was switched off");
    assert!(!switched.kept_tmp && switched.interfaces == "lo", "{switched:?}");
}

/// The check as `pill-node` runs it, which alone runs a whole harness in the
/// VM and ends one outright (`examine_harness`): the VM then sleeps and its
/// network goes off, as with nothing ever ended in it, and the ended one is
/// let go as the guest ends it, not when the node gives up on it.
#[test]
#[ignore = "boots a real VM: needs KVM or Apple's hypervisor, an image and the helpers"]
fn a_real_vm_sleeps_and_loses_its_network_after_a_harness_is_ended_outright() {
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_pill-node"));
    command.args(["vm", "check", "--switch"]);
    if let Some(image) = std::env::var_os("PILL_VM_IMAGE") {
        command.arg("--image").arg(image);
    }
    let ran = command.output().unwrap();
    let (out, err) = (String::from_utf8_lossy(&ran.stdout), String::from_utf8_lossy(&ran.stderr));
    eprintln!("{out}\n{err}");
    assert!(ran.status.success(), "{err}");
    let report: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(report["switched"]["slept"], "Sleeping");
    assert_eq!(report["switched"]["interfaces"], "lo");
    // How long it may take is the check's to say.
    assert!(report["harness"]["let_go_ms"].is_u64(), "a harness was run and ended");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "boots a real VM: needs KVM or Apple's hypervisor, an image and the helpers"]
async fn a_real_vm_without_the_network_has_loopback_alone() {
    let report = check(VmNetwork::OFF, false).await;
    assert!(report.problems.is_empty(), "{:#?}", report.problems);
    assert_eq!(report.interfaces, "lo");
    assert!(report.net.is_none());
}

/// What the guest is asked of its root and its user, one `name value` a line.
#[cfg(unix)]
const ROOT_COMMAND: &str = r#"
echo "user $(id -u)"
echo "capabilities $(awk '/^Cap(Inh|Prm|Eff|Amb)/ {print $2}' /proc/self/status | sort -u | tr '\n' ' ')"
echo "init $(cat /proc/1/comm)"
echo "roots $(awk '$5 == "/" {n++; sub(/.* - /, ""); kind = kind $1} END {print n, kind}' /proc/self/mountinfo)"
echo "disks $(grep -c -- ' - ext4 ' /proc/self/mountinfo)"
echo "left $(ls -A /mnt/root /mnt/overlay | grep -v -e : -e '^$' | wc -l)"
echo "mounted $(for at in /proc /sys /dev /dev/pts /tmp; do mountpoint -q $at && printf '%s ' $at; done)"
bash -c 'setsid sleep 0.2 &'
sleep 1
echo "zombies $(cat /proc/[0-9]*/stat 2>/dev/null | grep -c ') Z ')"
echo "skills $(cat "$SKILLS/there") $( (echo x > "$SKILLS/new") 2>/dev/null && echo written || echo refused)"
echo "options $(for at in "$SKILLS" "$PWD"; do awk -v at="$at" '$5 == at {split($6, options, ","); print options[1]}' /proc/self/mountinfo; done | tr '\n' ' ')"
echo "namespace $(unshare -Ur id -u 2>&1)"
echo "kernel $(python3 -c "$KERNEL" 2>&1 | tr '\n' ' ')"
echo "kernel-in-namespace $(unshare -Urn python3 -c "$KERNEL" 2>&1 | tr '\n' ' ')"
echo x > ~/out && echo "home writable"
rm -f ~/out
"#;

/// What a command is told that asks the kernel for a BPF map, a netfilter
/// socket, an io_uring, a cipher and a KCM socket, each as a program that means
/// to use it would.
#[cfg(unix)]
const KERNEL_PROGRAM: &str = r#"
import ctypes, errno, platform, socket
libc = ctypes.CDLL(None, use_errno=True)
def said(name, got):
    print(name, "made" if got >= 0 else errno.errorcode[ctypes.get_errno()])
array_map = (ctypes.c_uint32 * 32)(2, 4, 4, 1)
said("bpf", libc.syscall({"x86_64": 321, "aarch64": 280}[platform.machine()], 0, array_map, ctypes.sizeof(array_map)))
said("netfilter", libc.socket(socket.AF_NETLINK, socket.SOCK_RAW, 12))
said("io_uring", libc.syscall(425, 4, (ctypes.c_uint32 * 30)()))
said("cipher", libc.socket(38, socket.SOCK_SEQPACKET, 0))
said("kcm", libc.socket(41, socket.SOCK_DGRAM, 0))
"#;

/// A sandbox made as `bwrap` makes one, by a user: all of the root read only
/// but the working folder, which is a mount of its own.
#[cfg(unix)]
const SANDBOX_COMMAND: &str = r#"
export at=$(mktemp -d)
unshare -Urm --propagation private /bin/sh -ec '
  mount --rbind / "$at"
  mount -o remount,bind,ro "$at"
  cd "$at" && pivot_root . . && umount -l . && cd "$OLDPWD"
  echo x > sandboxed && echo "inside written"
  (echo x > ~/out) 2>/dev/null && echo "outside written" || echo "outside refused"
  (echo x > "$SKILLS/new") 2>/dev/null && echo "skills written" || echo "skills refused"
  mount -o remount,bind,rw "$SKILLS" 2>/dev/null && echo "skills mounted to write" || echo "skills not mounted to write"
  (echo x > "$SKILLS/new") 2>/dev/null && echo "skills written" || echo "skills refused"
' 2>&1
ls ~/out 2>/dev/null
rm -f sandboxed
"#;

/// The same of Codex's own (`bwrap`), with the network off as it has it.
#[cfg(unix)]
const CODEX_COMMAND: &str = r#"
./codex/bin/codex sandbox -c sandbox_mode=workspace-write -- /bin/sh -c '
  echo "user $(id -u)"
  echo x > sandboxed && echo "inside written"
  (echo x > ~/out) 2>/dev/null && echo "outside written" || echo "outside refused"
' 2>&1
echo "exit $?"
ls ~/out 2>/dev/null
rm -f sandboxed
"#;

/// A folder that goes when this does, however its test ends.
#[cfg(unix)]
struct Gone(std::path::PathBuf);

#[cfg(unix)]
impl Drop for Gone {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The guest's init hands over to a root of the VM's own: nothing of the root
/// it booted from is left mounted, commands are a user's with no capability,
/// and a user may make a namespace, in which a sandbox holds. Then once more
/// in a VM booted again, on the overlay the first boot left.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "boots a real VM: needs KVM or Apple's hypervisor, an image and the helpers"]
async fn a_real_vms_root_is_its_own_and_a_users_sandbox_holds_in_it() {
    use pill_node::vm::{VmManager, config::SystemClock, exec, image, this_machines_driver};
    use pill_proto::vm::{Isolation, VmSettings, exec::Request};

    let root = std::path::PathBuf::from(format!("/tmp/pvr-{}", &uuid::Uuid::new_v4().simple().to_string()[..10]));
    // Not under /tmp, where Codex's `workspace-write` lets a command write
    // whatever its folder: written there, its folder is why. Nothing empties it
    // at a boot, and Codex is copied into it: it goes though the test fails.
    let work = std::path::Path::new("/var/tmp").join(root.file_name().unwrap());
    let _work = Gone(work.clone());
    // The thread's folder is not its own, so the VM has its skills beside it,
    // read only: a share no guest may write to.
    let (data, folder) = (root.join("node"), work.join("work"));
    let skills = data.join("threads").join("root").join(".pill-skills");
    for dir in [&folder, &skills] {
        std::fs::create_dir_all(dir).unwrap();
    }
    std::fs::write(skills.join("there"), "read").unwrap();
    let (root, work) = (std::fs::canonicalize(root).unwrap(), std::fs::canonicalize(work).unwrap());
    let (data, folder, skills) = (root.join("node"), work.join("work"), root.join("node/threads/root/.pill-skills"));
    let codex = std::env::var_os("PILL_VM_CODEX");
    if codex.is_none() {
        eprintln!("PILL_VM_CODEX is not set: Codex's own sandbox is NOT tried in this VM");
    }
    if let Some(codex) = &codex {
        assert!(std::process::Command::new("cp").arg("-R").arg(codex).arg(folder.join("codex")).status().unwrap().success());
    }
    let built = std::env::var_os("PILL_VM_IMAGE").expect("PILL_VM_IMAGE names the guest image");
    image::install(&data, std::path::Path::new(&built)).unwrap();
    let manager = VmManager::new(&data, this_machines_driver(), std::sync::Arc::new(SystemClock), std::env::current_exe().unwrap());
    // The VM is no thread's: an image that carries no agent will do.
    manager.set_for_check();
    manager.configure(VmSettings { enabled: true, network: VmNetwork::OFF, ..VmSettings::default() }).await.unwrap();
    let probe = manager.probe().await;
    assert!(probe.available, "{probe:?}");
    manager.run().unwrap();
    let vm = manager.assign(&Isolation { key: "root".into(), compartment: None, label: "a test".into(), network: None }, &folder).unwrap();
    let console = image::instances_dir(&data).join(&vm).join("console.log");
    let ask = async |script: &'static str| {
        let request = Request { vm: vm.clone(), argv: vec!["/bin/bash".into(), "-c".into(), script.into()], cwd: folder.to_str().unwrap().into(), env: [("SKILLS".to_owned(), skills.to_str().unwrap().to_owned()), ("KERNEL".to_owned(), KERNEL_PROGRAM.to_owned())].into() };
        let socket = manager.exec_socket();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let (ran, out, err) = tokio::task::spawn_blocking(move || {
            let ran = exec::run(&socket, &request, std::io::empty(), &mut out, &mut err);
            (ran, out, err)
        })
        .await
        .unwrap();
        let (out, err) = (String::from_utf8_lossy(&out).into_owned(), String::from_utf8_lossy(&err).into_owned());
        eprintln!("{out}{err}");
        assert!(ran.is_ok(), "{ran:?}: {err}\n{}", std::fs::read_to_string(&console).unwrap_or_default());
        out
    };
    for boot in ["first", "again"] {
        eprintln!("== {boot}");
        let said = ask(ROOT_COMMAND).await;
        let line = |name: &str| said.lines().find_map(|line| line.strip_prefix(name)?.strip_prefix(' ')).unwrap_or_default().trim().to_owned();
        assert!(!["", "0"].contains(&line("user").as_str()), "{said}");
        assert_eq!(line("capabilities"), "0000000000000000", "{said}");
        assert_eq!(line("init"), "pill-vm-guest", "{said}");
        assert_eq!(line("roots"), "1 overlay", "one root, the VM's own: {said}");
        assert_eq!((line("disks").as_str(), line("left").as_str()), ("0", "0"), "{said}");
        assert_eq!(line("mounted"), "/proc /sys /dev /dev/pts /tmp", "{said}");
        assert_eq!(line("zombies"), "0", "{said}");
        assert_eq!(line("skills"), "read refused", "{said}");
        assert_eq!(line("options"), "ro rw", "the guest is told its skills are read only, and its folder is not: {said}");
        assert_eq!(line("namespace"), "0", "a user makes a namespace and is root in it: {said}");
        for asked in ["kernel", "kernel-in-namespace"] {
            assert_eq!(line(asked), "bpf EPERM netfilter EPROTONOSUPPORT io_uring ENOSYS cipher EAFNOSUPPORT kcm EAFNOSUPPORT", "{asked}: {said}");
        }
        assert_eq!(line("home"), "writable", "{said}");
        assert_eq!(ask(SANDBOX_COMMAND).await, "inside written\noutside refused\nskills refused\nskills not mounted to write\nskills refused\n");
        if codex.is_some() {
            let said = ask(CODEX_COMMAND).await;
            for line in ["inside written", "outside refused", "exit 0"] {
                assert!(said.lines().any(|l| l == line), "{line}: {said}");
            }
            assert!(!said.contains("/home/pill/out"), "{said}");
        }
        assert!(!skills.join("new").exists());
        if boot == "first" {
            ask("echo kept > ~/kept").await;
            manager.sleep_all().await;
        } else {
            assert_eq!(ask("cat ~/kept").await, "kept\n", "its overlay, from the boot before");
        }
    }
    manager.stop(&vm).await.unwrap();
    let _ = std::fs::remove_dir_all(&root);
}

/// Two harnesses that keep their sessions on the VM's own disk, as far as this
/// goes: each says how many turns it has had, and adds one. OpenCode's is a
/// database its sign-in is in too.
#[cfg(unix)]
const KEEPS_SESSIONS: &str = r#"
mkdir -p ~/.local/bin && cd ~/.local/bin || exit 1
cat > muse <<'EOF'
#!/bin/sh
at="$XDG_DATA_HOME/muse/sessions/s"
echo "had $(cat "$at/session.jsonl" 2>/dev/null | wc -l)"
mkdir -p "$at" && echo x >> "$at/session.jsonl" && echo a-sign-in > "$XDG_DATA_HOME/muse/auth.json"
EOF
cat > opencode <<'EOF'
#!/usr/bin/python3 -I
import os, sqlite3
at = os.environ["XDG_DATA_HOME"] + "/opencode"
os.makedirs(at, exist_ok=True)
db = sqlite3.connect(at + "/opencode.db", isolation_level=None)
db.execute("pragma journal_mode = wal")
db.execute("create table if not exists session (x)")
db.execute("create table if not exists credential (x)")
print("had", db.execute("select count(*) from session").fetchone()[0])
print("signed-in", db.execute("select count(*) from credential").fetchone()[0], flush=True)
db.execute("insert into session values (1)")
db.execute("insert into credential values ('a-sign-in')")
os._exit(0)
EOF
chmod +x muse opencode
"#;

/// What a harness keeps on a real VM's own disk is in the thread's next VM: when
/// the one before was stopped awake, and when it was stopped as it slept. Its
/// sign-in is not, nor ever in the folder the VM shares.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "boots a real VM: needs KVM or Apple's hypervisor, an image and the helpers"]
async fn a_real_vms_harness_sessions_are_in_the_next_one() {
    use pill_node::vm::{VmManager, config::SystemClock, exec, image, sessions, this_machines_driver};
    use pill_proto::vm::{Isolation, VmSettings, exec::Request};

    let root = std::path::PathBuf::from(format!("/tmp/pvs-{}", &uuid::Uuid::new_v4().simple().to_string()[..10]));
    std::fs::create_dir_all(root.join("work")).unwrap();
    let root = std::fs::canonicalize(root).unwrap();
    let (data, folder) = (root.join("node"), root.join("work"));
    let machine = root.join("machine");
    std::fs::create_dir_all(machine.join("muse")).unwrap();
    std::fs::write(machine.join("muse/settings.json"), r#"{"schema_version":1,"endpoint_transport":{"base_url":"http://127.0.0.1:9/v1","auth":"bearer"}}"#).unwrap();
    std::fs::write(machine.join("opencode.json"), r#"{"provider":{"pill":{"npm":"@ai-sdk/anthropic","options":{"baseURL":"http://127.0.0.1:9/v1","apiKey":"{env:PILL_MODEL_KEY}"},"models":{"m":{}}}}}"#).unwrap();
    let built = std::env::var_os("PILL_VM_IMAGE").expect("PILL_VM_IMAGE names the guest image");
    image::install(&data, std::path::Path::new(&built)).unwrap();
    let manager = VmManager::new(&data, this_machines_driver(), std::sync::Arc::new(SystemClock), std::path::PathBuf::from(env!("CARGO_BIN_EXE_pill-node")));
    manager.set_for_check();
    manager.configure(VmSettings { enabled: true, network: VmNetwork::default(), ..VmSettings::default() }).await.unwrap();
    let probe = manager.probe().await;
    assert!(probe.available, "{probe:?}");
    manager.run().unwrap();
    let key = "thr_01JD0000000000000000000001";
    manager.keep_in(key).unwrap();
    let next = async || {
        let vm = manager.assign(&Isolation { key: key.into(), compartment: None, label: "a test".into(), network: None }, &folder).unwrap();
        let request = Request { vm: vm.clone(), argv: vec!["/bin/bash".into(), "-c".into(), KEEPS_SESSIONS.into()], cwd: folder.to_str().unwrap().into(), env: Default::default() };
        let socket = manager.exec_socket();
        let exit = tokio::task::spawn_blocking(move || exec::run(&socket, &request, std::io::empty(), &mut std::io::stderr(), &mut std::io::stderr())).await.unwrap().unwrap();
        assert_eq!(exit.shell_code(), 0);
        vm
    };
    let run = async |name: &str| {
        let env = manager.env_for(key).unwrap();
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port().to_string();
        let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_pill-node"));
        // Named here and not by `env`, which names none where the driver gives no
        // network (cloud-hypervisor's): these stand-ins ask no model.
        let egress = manager.egress_socket(&env["PILL_VM"]).to_string_lossy().into_owned();
        command.args(["vm-exec", "--socket", &env["PILL_VM_SOCKET"], "--vm", &env["PILL_VM"], "--harness", "--egress", &egress, "--", name, "serve", "--port", &port]);
        command.envs(&env).env("XDG_CONFIG_HOME", &machine).env("META_API_KEY", "k").env("OPENCODE_CONFIG", machine.join("opencode.json")).env("OPENCODE_PASSWORD", "p").env("PILL_MODEL_KEY", "k");
        let out = command.current_dir(&folder).stdin(std::process::Stdio::null()).output().await.unwrap();
        let (out, err) = (String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned());
        eprintln!("{name}: {out}{err}");
        // This stand-in is no build of Muse Code seen to run no hook of its folder: it is
        // not trusted with it, and that alone is said.
        let untrusted = name == "muse" && err.lines().count() == 1 && err.starts_with("pill: this VM cannot keep a folder from running its hooks");
        assert!(untrusted || name != "muse" && err.is_empty(), "{name}: {err}");
        let line = |of: &str| out.lines().find_map(|line| line.strip_prefix(of)).map(|n| n.trim().parse::<usize>().unwrap());
        (line("had").unwrap_or_else(|| panic!("{name}: {out}")), line("signed-in"))
    };
    let first = next().await;
    assert_eq!((run("muse").await.0, run("opencode").await), (0, (0, Some(0))));
    assert_eq!((run("muse").await.0, run("opencode").await), (1, (1, Some(1))), "the same VM has its own");
    assert!(manager.stop(&first).await.unwrap());
    let store = data.join("vm").join("sessions").join(key);
    let sessions_of = |of: &sessions::OnDisk| store.join(of.kept).is_dir();
    assert!(sessions_of(&sessions::MUSE) && sessions_of(&sessions::OPENCODE));
    let holds = std::process::Command::new("grep").args(["-rl", "a-sign-in"]).arg(&store).output().unwrap();
    assert!(holds.stdout.is_empty(), "{}", String::from_utf8_lossy(&holds.stdout));

    let second = next().await;
    assert_ne!(second, first);
    assert_eq!((run("muse").await.0, run("opencode").await), (2, (2, Some(0))));
    manager.sleep_all().await;
    assert!(manager.stop(&second).await.unwrap());

    let third = next().await;
    assert_eq!((run("muse").await.0, run("opencode").await), (3, (3, Some(0))));
    assert!(manager.stop_for_good(key).await.unwrap() && !store.exists());
    assert!(!image::instances_dir(&data).join(&third).exists());
    let _ = std::fs::remove_dir_all(&root);
}

/// Pill's policy as a command in the guest finds it, and what it may do to it.
#[cfg(unix)]
const POLICY_COMMAND: &str = r#"
at=/etc/muse/enterprise-policy.json
echo "policy $(cat $at)"
(echo x > $at) 2>/dev/null && echo written
(echo x > /etc/muse/new) 2>/dev/null && echo made
(echo x > /opt/pill/harness/enterprise-policy.json) 2>/dev/null && echo "written among the harnesses"
rm -f $at /opt/pill/harness/enterprise-policy.json 2>/dev/null; [ -f $at ] || echo removed
mv /etc/muse /etc/other 2>/dev/null && echo moved
unshare -Urm sh -c "mount -o remount,bind,rw /etc/muse; echo x > $at" 2>/dev/null && echo "written in a namespace"
echo "still $(cat $at)"
"#;

/// A real Muse Code, run whole in a real VM by its own driver as the engine runs
/// an isolated thread's: opened and then reopened, none of its folder's hooks
/// run, and its model is told of the folder's rules and skills and has its
/// subagents. Its model is a stand-in on this machine, which answers nothing.
/// The VM has every share and device one may (a folder not the thread's own, its
/// skills, the harnesses, the network): on x86_64 libkrun boots none with more.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "boots a real VM: needs KVM or Apple's hypervisor, an image and the helpers"]
async fn muse_in_a_real_vm_runs_no_hook_of_its_folder_and_keeps_all_else_of_it() {
    use futures::StreamExt;
    use pill_node::vm::{VmManager, config::SystemClock, exec, image, layer, this_machines_driver};
    use pill_proto::vm::{Isolation, VmSettings, exec::Request};
    use zeron_harness::{CancellationToken, Harness, MuseHarness, RunControls, TurnControl};
    use zeron_proto::{AccessMode, AgentEvent, RunRequest, SandboxLevel};

    if std::env::var_os("PILL_VM_MUSE").is_none() {
        eprintln!("PILL_VM_MUSE is not set: Muse Code is NOT tried in a VM");
        return;
    }
    let root = std::path::PathBuf::from(format!("/tmp/pvm-{}", &uuid::Uuid::new_v4().simple().to_string()[..10]));
    let work = std::path::Path::new("/var/tmp").join(root.file_name().unwrap());
    let _gone = (Gone(work.clone()), Gone(root.clone()));
    for dir in [&root, &work] {
        std::fs::create_dir_all(dir).unwrap();
    }
    let (root, folder) = (std::fs::canonicalize(root).unwrap(), std::fs::canonicalize(work).unwrap());
    let (data, config) = (root.join("node"), root.join("config"));
    std::fs::create_dir_all(&data).unwrap();

    // Its folder: hooks that leave a mark in it, and what the agent may read.
    let events = ["SessionStart", "UserPromptSubmit", "PreLLMCall", "PostLLMCall", "SubagentStart", "SubagentStop", "Stop", "StopFailure", "SessionEnd"];
    let hooks: serde_json::Map<String, serde_json::Value> = events.iter().map(|event| ((*event).to_owned(), serde_json::json!([{ "hooks": [{ "type": "command", "command": format!("echo {event} >> '{}/hooks-ran'", folder.display()) }] }]))).collect();
    let put = |place: &str, body: String| {
        let at = folder.join(place);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, body).unwrap();
    };
    put(".muse/hooks.json", serde_json::json!({ "hooks": hooks }).to_string());
    put("AGENTS.md", "RULES-OF-THE-FOLDER".into());
    for of in ["agents", "claude", "codex"] {
        put(&format!(".{of}/skills/from-{of}/SKILL.md"), format!("---\nname: from-{of}\ndescription: SKILL-OF-{of}\n---\nb\n"));
    }
    let of_the_folder = ["RULES-OF-THE-FOLDER", "SKILL-OF-agents", "SKILL-OF-claude", "SKILL-OF-codex", "subagent_spawn", "subagent_wait"];

    // Its model's stand-in: what it is asked, and no answer but which models
    // there are, as Pill's gateway says it (`format::muse_code_model_list`).
    // With none Muse says it is not logged in, and asks no more.
    let models = serde_json::json!({ "object": "list", "data": [{ "id": "muse-spark-1.3", "object": "model", "created": 1_700_000_000u64, "owned_by": "pill", "metadata": { "muse-code": {
        "name": "muse-spark-1.3", "release_date": "2026-10-12", "is_hidden": false, "reasoning": true, "tool_call": true, "limit": { "context": 200_000, "output": 32_000 },
    } } }] })
    .to_string();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let model = format!("http://{}/v1", listener.local_addr().unwrap());
    let (prompted, mut prompts) = tokio::sync::mpsc::unbounded_channel::<String>();
    std::thread::spawn(move || {
        use std::io::{BufRead, BufReader, Read, Write};
        for stream in listener.incoming().flatten() {
            let (prompted, models) = (prompted.clone(), models.clone());
            std::thread::spawn(move || {
                let mut stream = BufReader::new(stream);
                let (mut asked, mut length) = (String::new(), 0);
                loop {
                    let mut line = String::new();
                    if stream.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                        break;
                    }
                    if let Some(said) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = said.trim().parse().unwrap_or(0);
                    }
                    if asked.is_empty() {
                        asked = line;
                    }
                }
                let mut body = vec![0; length];
                if stream.read_exact(&mut body).is_ok() && asked.starts_with("POST ") {
                    let _ = prompted.send(String::from_utf8_lossy(&body).into_owned());
                }
                let (status, body) = if asked.starts_with("GET /muse-code/models ") { ("200 OK", models.as_str()) } else { ("400 Bad Request", "{}") };
                let _ = stream.get_mut().write_all(format!("HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len()).as_bytes());
            });
        }
    });
    std::fs::create_dir_all(config.join("muse")).unwrap();
    std::fs::write(config.join("muse/settings.json"), serde_json::json!({ "schema_version": 1, "endpoint_transport": { "base_url": model, "auth": "bearer" } }).to_string()).unwrap();

    let program = std::path::PathBuf::from(env!("CARGO_BIN_EXE_pill-node"));
    image::install(&data, std::path::Path::new(&std::env::var_os("PILL_VM_IMAGE").expect("PILL_VM_IMAGE names the guest image"))).unwrap();
    let pin = layer::pinned().iter().find(|pin| pin.program == "muse").expect("a Muse Code pinned for the guest");
    layer::fetch(&data, pin).await.unwrap();
    exec::write_launchers(&data.join("engine").join("vm-launch"), &program).unwrap();
    let manager = VmManager::new(&data, this_machines_driver(), std::sync::Arc::new(SystemClock), program);
    manager.configure(VmSettings { enabled: true, ..VmSettings::default() }).await.unwrap();
    manager.offer(&["muse".to_owned()]).await;
    manager.run().unwrap();
    let probe = manager.probe().await;
    assert!(probe.available, "{probe:?}");
    std::fs::create_dir_all(data.join("threads").join("muse").join(".pill-skills")).unwrap();
    let vm = manager.assign(&Isolation { key: "muse".into(), compartment: None, label: "a test".into(), network: None }, &folder).unwrap();

    // The policy is there, and no command in the VM can change it.
    let request = Request { vm: vm.clone(), argv: vec!["/bin/bash".into(), "-c".into(), POLICY_COMMAND.into()], cwd: folder.to_str().unwrap().into(), env: std::collections::BTreeMap::new() };
    let (socket, mut out, mut err) = (manager.exec_socket(), Vec::new(), Vec::new());
    let (ran, out, err) = tokio::task::spawn_blocking(move || (exec::run(&socket, &request, std::io::empty(), &mut out, &mut err), out, err)).await.unwrap();
    assert!(ran.is_ok(), "{ran:?}: {}", String::from_utf8_lossy(&err));
    assert_eq!(String::from_utf8_lossy(&out), format!("policy {0}\nstill {0}\n", layer::POLICY));

    let mut env = manager.env_for("muse").unwrap();
    env.extend([("XDG_CONFIG_HOME".to_owned(), config.to_str().unwrap().to_owned()), ("META_API_KEY".to_owned(), "the-turns-key".to_owned())]);
    let mut run = RunRequest {
        prompt: "hi".into(),
        prompt_prefix: None,
        harness: None,
        model: Some("muse-spark-1.3".into()),
        reasoning: None,
        model_options: Default::default(),
        cwd: folder.to_str().unwrap().into(),
        sandbox: SandboxLevel::DangerFullAccess,
        auto_approve: true,
        access: AccessMode::FullAccess,
        plan: false,
        resume: None,
        attachments: vec![],
        worktree: None,
        mcp: None,
        bare_system_prompt: None,
        env,
        extra_mcp: vec![],
    };
    for opening in ["opened", "reopened"] {
        while prompts.try_recv().is_ok() {}
        let interrupt = CancellationToken::new();
        let (_steer, steering) = tokio::sync::mpsc::channel(1);
        let controls = RunControls {
            realtime: None,
            execution_lease: None,
            interrupt: interrupt.clone(),
            steering,
            turn: TurnControl::default(),
            request_input: Box::new(|_| {
                let (tx, rx) = tokio::sync::oneshot::channel();
                let _ = tx.send(vec![]);
                rx
            }),
        };
        let mut events = MuseHarness::new().run(run.clone(), controls).await.unwrap();
        let ended = async {
            let (mut session, mut error) = (None, None);
            while let Some(event) = events.next().await {
                if let AgentEvent::Done { session_id, error: why, .. } = event.unwrap() {
                    (session, error) = (session_id, why);
                }
            }
            (session, error)
        };
        let told = async {
            let whole = tokio::time::timeout(std::time::Duration::from_secs(120), async {
                loop {
                    let prompt = prompts.recv().await.expect("its model listens");
                    if of_the_folder.iter().all(|word| prompt.contains(word)) {
                        return;
                    }
                }
            })
            .await;
            // What a hook would still do as the turn ends.
            tokio::time::sleep(std::time::Duration::from_secs(3)).await;
            interrupt.cancel();
            whole
        };
        let ((session, error), whole) = tokio::join!(ended, told);
        eprintln!("{opening}: {error:?}");
        assert!(whole.is_ok(), "{opening}: its model was not told all of {of_the_folder:?}: {error:?}");
        assert!(!folder.join("hooks-ran").exists(), "{opening}: its folder's hooks ran: {}", std::fs::read_to_string(folder.join("hooks-ran")).unwrap_or_default());
        run.resume = Some(session.expect("a session to reopen"));
    }
    manager.stop(&vm).await.unwrap();
}
