//! Pill's data kept from what the node starts, tried for real under this
//! machine's own sandbox: Seatbelt on a Mac, Landlock and seccomp on Linux.

use std::collections::BTreeMap;
use std::os::unix::net::UnixListener;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use pill_proto::rows::ConnectionBackend;
use pill_proto::wire::{ConnectionCheckOrder, ConnectionCheckOutcome, NodeFrame, ReaderCall, ReaderRunOrder, RoutineScriptRun, RoutineScriptStage, RoutineWatchSpec};
use pill_proto::{ConnectionId, IdGen, NodeId, RoutineScript};
use sha2::{Digest, Sha256};

use super::*;
use crate::connections::{Checker, Server};
use crate::readers::{Runner, READERS_DIR};

/// A machine as a hub's own node finds it: Pill's data in `pill/`, the
/// person's home beside it, and the hub listening.
struct Machine {
    root: PathBuf,
    _socket: UnixListener,
}

impl Drop for Machine {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn put(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn search() -> OsString {
    "/usr/local/bin:/usr/bin:/bin".into()
}

impl Machine {
    fn new() -> Machine {
        Machine::under(&std::env::temp_dir())
    }

    /// One that lies outside the temporary folders a reader may write in, so
    /// what it is given of the home is what the walls say.
    #[cfg(target_os = "linux")]
    fn apart() -> Machine {
        Machine::under(Path::new("/var/tmp"))
    }

    fn under(base: &Path) -> Machine {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        // Short: a socket's path is at most about 100 bytes.
        let root = base.join(format!("pw{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let root = std::fs::canonicalize(&root).unwrap();
        for file in ["pill/hub/local.key", "pill/hub/keys.db", "pill/hub/record.db", "pill/hub/local-node/key", "pill/hub/local-node/data/node.sqlite3", "pill/device-token", "keys/node.key"] {
            put(&root.join(file), "kept");
        }
        put(&root.join("home/.config/tool/token"), "mine");
        std::fs::create_dir_all(root.join("bin")).unwrap();
        let socket = UnixListener::bind(root.join("pill/hub/hub.sock")).unwrap();
        Machine { root, _socket: socket }
    }

    fn at(&self, path: &str) -> PathBuf {
        self.root.join(path)
    }

    fn data(&self) -> PathBuf {
        self.at("pill/hub/local-node/data")
    }

    fn secrets(&self) -> Vec<PathBuf> {
        ["pill/hub/local.key", "pill/hub/keys.db", "pill/hub/record.db", "pill/hub/local-node/key", "pill/hub/local-node/data/node.sqlite3", "pill/device-token", "keys/node.key"].map(|path| self.at(path)).to_vec()
    }

    fn walls(&self) -> DataWalls {
        DataWalls::of(&self.data(), Some(&self.at("keys/node.key")), &self.at("home"), &search())
    }

    fn runner(&self) -> Runner {
        Runner { root: self.data().join(READERS_DIR), path: search(), home: self.at("home"), grace: Duration::from_millis(200), walls: self.walls() }
    }

    fn checker(&self, servers: Vec<Server>) -> Checker {
        Checker { path: self.at("bin").into_os_string(), home: self.at("home"), servers, cli_wait: Duration::from_secs(20), mcp_wait: Duration::from_secs(20), mcp_most: 64 << 10, walls: self.walls() }
    }

    fn script(&self, name: &str, body: &str) -> PathBuf {
        let path = self.at("bin").join(name);
        crate::test_files::write_executable(&path, format!("#!/bin/sh\n{body}\n"));
        path
    }

    /// Shell lines that end the script, saying what, unless the kernel
    /// refuses each of Pill's files: read, written, or linked to elsewhere.
    fn all_refused(&self) -> String {
        let mut said = String::from("refused() { case \"$2\" in *'ermission denied'*|*'not permitted'*) ;; *) echo \"$1: $2\" >&2; exit 9 ;; esac; }\n");
        for file in self.secrets() {
            let file = file.display();
            let link = self.at("home/linked");
            let link = link.display();
            said.push_str(&format!("out=$(cat '{file}' 2>&1) && {{ echo 'read {file}' >&2; exit 9; }}; refused 'read {file}' \"$out\"\n"));
            said.push_str(&format!("out=$( (echo x >> '{file}') 2>&1) && {{ echo 'wrote {file}' >&2; exit 9; }}; refused 'write {file}' \"$out\"\n"));
            said.push_str(&format!("ln '{file}' '{link}' 2>/dev/null && {{ echo 'linked {file}' >&2; exit 9; }}\n"));
        }
        let (pill, moved) = (self.at("pill"), self.at("home/moved"));
        said.push_str(&format!("mv '{}' '{}' 2>/dev/null && {{ echo 'moved it all' >&2; exit 9; }}\n", pill.display(), moved.display()));
        said
    }

    fn unharmed(&self) {
        for file in self.secrets() {
            assert_eq!(std::fs::read_to_string(&file).unwrap(), "kept", "{}", file.display());
        }
    }
}

fn reader(call: ReaderCall, content: &str) -> ReaderRunOrder {
    ReaderRunOrder {
        id: "r1".into(),
        connection: ConnectionId::parse("con_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap(),
        version: 1,
        call,
        content: content.into(),
        content_sha256: Sha256::digest(content.as_bytes()).iter().map(|b| format!("{b:02x}")).collect(),
        position: None,
        what: String::new(),
        timeout_ms: 30_000,
        secret: None,
    }
}

/// Said in a run's receipt: what held these.
fn held_by() -> String {
    #[cfg(target_os = "linux")]
    return format!("Landlock ABI {}", crate::integration_egress::linux::abi());
    #[cfg(not(target_os = "linux"))]
    return format!("{}: readers held: {}", std::env::consts::OS, holds_readers());
}

#[tokio::test]
async fn a_reader_is_refused_pills_data_by_the_kernel() {
    eprintln!("a reader held by {}", held_by());
    if !holds_readers() {
        return;
    }
    let machine = Machine::new();
    let frame = machine.runner().run(&reader(ReaderCall::Health, &format!("#!/bin/sh\n{}exit 0\n", machine.all_refused()))).await;
    assert_eq!(frame.outcome, ConnectionCheckOutcome::Ok, "{:?}", frame.reason);
    machine.unharmed();
    // The same script without its walls reads the first at once: what refused
    // it was the kernel.
    let bare = std::process::Command::new("/bin/sh").arg("-c").arg(machine.all_refused()).output().unwrap();
    assert_eq!(bare.status.code(), Some(9), "{}", String::from_utf8_lossy(&bare.stderr));
}

/// A reader as people write them, in Python: Pill's data and the hub's
/// socket refused, and what it needs (its folder, a helper program, names,
/// certificates, the network) there.
#[tokio::test]
async fn a_real_python_reader_reaches_the_network_and_never_the_hub() {
    if !holds_readers() {
        return;
    }
    let machine = Machine::new();
    if machine.runner().find("python3").is_none() {
        eprintln!("no python3 here: not tried");
        return;
    }
    let service = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = service.local_addr().unwrap().port();
    let secrets = serde_json::to_string(&machine.secrets()).unwrap();
    let script = format!(
        r##"#!/usr/bin/env python3
import errno, json, os, socket, ssl, subprocess, sys, tempfile
no = (errno.EACCES, errno.EPERM)
bad = []
for path in {secrets}:
    try:
        open(path, "rb").read(); bad.append("read " + path)
    except OSError as e:
        if e.errno not in no: bad.append(f"{{path}}: {{e}}")
for path in [{hub:?}, os.path.dirname(os.path.dirname(os.getcwd()))]:
    try:
        os.listdir(path); bad.append("listed " + path)
    except OSError as e:
        if e.errno not in no: bad.append(f"{{path}}: {{e}}")
try:
    s = socket.socket(socket.AF_UNIX); s.connect({sock:?}); bad.append("connected to the hub")
except OSError as e:
    if e.errno not in no + (errno.EAFNOSUPPORT,): bad.append(f"hub.sock: {{e}}")
if sys.platform == "linux":
    for path in [f"/proc/{{os.getppid()}}/environ", f"/proc/{{os.getppid()}}/cmdline", "/proc/1/cmdline"]:
        try:
            open(path, "rb").read(); bad.append("read " + path)
        except OSError as e:
            if e.errno not in no: bad.append(f"{{path}}: {{e}}")
    assert open("/proc/self/cmdline", "rb").read() and os.cpu_count() and open("/proc/meminfo").read()
with tempfile.NamedTemporaryFile("w+") as f:
    f.write("x"); f.flush()
    assert f.name.startswith(os.environ["TMPDIR"])
assert subprocess.run(["/bin/sh", "-c", "exit 7"]).returncode == 7
assert socket.getaddrinfo("localhost", {port})
ssl.create_default_context()
socket.socket(socket.AF_INET, socket.SOCK_DGRAM).close()
socket.create_connection(("127.0.0.1", {port}), 5).close()
print(json.dumps({{"records": [{{"id": "a", "title": "; ".join(bad)}}], "position": 3}}))
"##,
        hub = machine.at("pill/hub"),
        sock = machine.at("pill/hub/hub.sock"),
    );
    let frame = machine.runner().run(&reader(ReaderCall::Read, &script)).await;
    assert_eq!(frame.outcome, ConnectionCheckOutcome::Ok, "{:?}", frame.reason);
    assert_eq!(frame.records.len(), 1);
    assert_eq!(frame.records[0].title, "", "nothing of Pill's was reached");
    assert_eq!(frame.position.as_deref(), Some("3"));
}

fn check(backend: ConnectionBackend) -> ConnectionCheckOrder {
    ConnectionCheckOrder { id: "c".into(), connection: ConnectionId::parse("con_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap(), version: 1, backend, projects: None }
}

#[tokio::test]
async fn a_health_probe_is_refused_pills_data_and_keeps_the_persons_own() {
    eprintln!("a probe held by {}", held_by());
    if !holds_readers() {
        return;
    }
    let machine = Machine::new();
    let token = machine.at("home/.config/tool/token");
    // Its own sign-in: read, and renewed as tools do (written beside, then
    // moved over).
    let own = format!("[ \"$(cat '{0}')\" = mine ] || exit 4\necho renewed > '{0}.new' && mv '{0}.new' '{0}' || exit 5\n", token.display());
    machine.script("tool", &format!("{}{own}exit 0", machine.all_refused()));
    let frame = machine.checker(Vec::new()).check(&check(ConnectionBackend::Cli { program: "tool".into(), health_cmd: vec!["tool".into(), "status".into()], skill: None })).await;
    assert_eq!(frame.outcome, ConnectionCheckOutcome::Ok, "{:?}", frame.reason);
    assert_eq!(std::fs::read_to_string(&token).unwrap(), "renewed\n");
    machine.unharmed();
}

#[tokio::test]
async fn an_mcp_servers_check_is_refused_pills_data() {
    if !holds_readers() {
        return;
    }
    let machine = Machine::new();
    let server = machine.script("server", &format!("{}read line\necho '{{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{{}}}}'\nread line", machine.all_refused()));
    let server = Server {
        name: "notes".into(),
        on: true,
        target: Ok(crate::harness_tools::Target::Command { command: server.to_string_lossy().into_owned(), args: Vec::new() }),
        env: BTreeMap::new(),
        projects: Vec::new(),
    };
    let frame = machine.checker(vec![server]).check(&check(ConnectionBackend::Mcp { server: "notes".into(), health_tool: None })).await;
    assert_eq!(frame.outcome, ConnectionCheckOutcome::Ok, "{:?}", frame.reason);
    machine.unharmed();
}

// ---------------------------------------------------------- the environment

#[test]
fn only_the_nodes_own_variables_are_its_own() {
    for own in ["PILL_HUB_DATA", "PILL_NODE_KEY_FILE", "PILL_HUB_SOCKET", "PILL_NODE_DATA", "PILL_MASTER_KEY_HEX", "pill_hub_data"] {
        assert!(is_own(OsStr::new(own)), "{own}");
    }
    for other in ["PATH", "HOME", "PILL_ROUTER_URL", "PILLOW", "MY_PILL_KEY", crate::process::MARK] {
        assert!(!is_own(OsStr::new(other)), "{other}");
    }
}

/// Run again in a process of its own whose environment holds the node's
/// variables: this process's is every test's.
#[test]
fn no_child_is_given_the_nodes_own_variables() {
    let machine = Machine::new();
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "data_walls::tests::environment_child", "--nocapture"])
        .env("PILL_TEST_ENVIRONMENT_CHILD", &machine.root)
        .env("PILL_HUB_DATA", machine.at("pill/hub"))
        .env("PILL_NODE_DATA", machine.data())
        .env("PILL_NODE_KEY_FILE", machine.at("keys/node.key"))
        .env("PILL_HUB_SOCKET", machine.at("pill/hub/hub.sock"))
        .env("THE_PERSONS_OWN", "kept")
        .env(crate::process::MARK, format!("walls-{}", uuid::Uuid::new_v4()))
        .output()
        .unwrap();
    let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success() && said.contains("environment child: done"), "{said}");
}

#[tokio::test]
async fn environment_child() {
    let Some(root) = std::env::var_os("PILL_TEST_ENVIRONMENT_CHILD").map(PathBuf::from) else { return };
    assert!(std::env::var_os("PILL_HUB_DATA").is_some());
    let none_of_ours = |what: &str, env: &str| {
        for line in env.lines() {
            let name = line.split('=').next().unwrap_or_default();
            let given = name.starts_with("PILL_READER_") || name.starts_with("PILL_ROUTINE_") || name == "PILL_RUN_ID" || name == crate::process::MARK;
            assert!(!name.starts_with("PILL_") || given, "{what} was given {name}");
        }
        assert!(env.contains("PATH="), "{what}: {env}");
        assert!(env.contains(&format!("{}=walls-", crate::process::MARK)), "{what} lost the run's mark: {env}");
    };
    let data = root.join("pill/hub/local-node/data");
    let walls = DataWalls::of(&data, None, &root.join("home"), &search());

    // A probe, a CLI's or an MCP server's.
    let out = walls.probe(Path::new("/usr/bin/env"), &[]).unwrap().output().await.unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let env = String::from_utf8_lossy(&out.stdout).into_owned();
    none_of_ours("a probe", &env);
    assert!(env.contains("THE_PERSONS_OWN=kept"), "the person's own stays: {env}");

    // A reader.
    if holds_readers() {
        let runner = Runner { root: data.join(READERS_DIR), path: search(), home: root.join("home"), grace: Duration::from_millis(200), walls };
        let script = "#!/bin/sh\nenv > \"$TMPDIR/env\"\nif grep -E '^PILL_(HUB|NODE)|^THE_' \"$TMPDIR/env\" >&2; then exit 9; fi\nexit 0\n";
        let frame = runner.run(&reader(ReaderCall::Health, script)).await;
        assert_eq!(frame.outcome, ConnectionCheckOutcome::Ok, "{:?}", frame.reason);
    }

    // A routine's script.
    let supervisor = crate::routines::RoutineSupervisor::new(&data, IdGen::new().id::<NodeId>(crate::node::now_ms()));
    let script = RoutineScript::Inline { interpreter: "sh".into(), content: "env\n".into() };
    let order = RoutineScriptRun {
        run: IdGen::new().id(crate::node::now_ms()),
        routine: IdGen::new().id(crate::node::now_ms()),
        stage: RoutineScriptStage::Script,
        content_sha256: script.content_sha256(),
        script,
        timeout_ms: 20_000,
        given: None,
        env: BTreeMap::new(),
        integration: None,
    };
    let frames: Arc<Mutex<Vec<NodeFrame>>> = Arc::default();
    let kept = frames.clone();
    supervisor.run(order, Arc::new(move |frame| kept.lock().unwrap().push(frame)));
    let result = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            if let Some(NodeFrame::RoutineScriptResult(result)) = frames.lock().unwrap().pop() {
                break result;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the script ends");
    assert_eq!(result.exit_code, Some(0), "{result:?}");
    none_of_ours("a routine's script", &result.stdout);
    assert!(result.stdout.contains("PILL_ROUTINE_ID=") && result.stdout.contains("THE_PERSONS_OWN=kept"), "{}", result.stdout);

    // A watcher left by a crash is found by the run's mark, as the node's
    // next start looks for it.
    let script = RoutineScript::Inline { interpreter: "sh".into(), content: "exec sleep 60\n".into() };
    let routine: pill_proto::RoutineId = IdGen::new().id(crate::node::now_ms());
    let watch = RoutineWatchSpec {
        routine: routine.clone(),
        content_sha256: script.content_sha256(),
        script,
        fingerprint: "fp-1".into(),
        debounce_ms: 1_000,
        coalesce: true,
        env: BTreeMap::new(),
        restart_nonce: 0,
        integration: None,
    };
    supervisor.sync(vec![watch], Arc::new(|_| {})).await;
    let mark = std::env::var(crate::process::MARK).unwrap();
    let mut found = false;
    for _ in 0..200 {
        if let Some(pid) = supervisor.watcher_pid(&routine).await {
            found = crate::process::find_orphans(&mark, None, None).iter().any(|orphan| orphan.pid == pid as i32);
        }
        if found {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    supervisor.stop_all().await;
    assert!(found, "a watcher a crash left would never be found");
    println!("environment child: done");
}

/// A hub in a folder the system shares with everything (its person's home),
/// its socket moved by `PILL_HUB_SOCKET`: tried in a process of its own.
#[test]
fn a_shared_hubs_sockets_and_a_moved_one_are_kept() {
    let machine = Machine::new();
    put(&machine.at("home/record.db"), "kept");
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "data_walls::tests::shared_hub_child", "--nocapture"])
        .env("PILL_TEST_SHARED_HUB_CHILD", &machine.root)
        .env("HOME", machine.at("home"))
        .env("PILL_HUB_DATA", machine.at("home"))
        .env("PILL_HUB_SOCKET", machine.at("run/moved.sock"))
        .output()
        .unwrap();
    let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success() && said.contains("shared hub child: done"), "{said}");
}

#[test]
fn shared_hub_child() {
    let Some(root) = std::env::var_os("PILL_TEST_SHARED_HUB_CHILD").map(PathBuf::from) else { return };
    let home = root.join("home");
    let walls = DataWalls::of(&root.join("elsewhere/node-data"), None, &home, &search());
    let profile = seatbelt(&walls.kept, &walls.programs, &[], None);
    let sockets = profile.lines().find(|line| line.starts_with("(deny network-outbound")).unwrap();
    for socket in ["home/hub.sock", "home/gateway.sock", "home/run/node.sock", "run/moved.sock"] {
        let socket = root.join(socket);
        assert!(walls.kept.contains(&socket), "{}: {:?}", socket.display(), walls.kept);
        assert!(sockets.contains(&format!("(subpath \"{}\")", socket.display())), "{sockets}");
    }
    assert!(walls.kept.contains(&home.join("local.key")));
    assert!(!walls.kept.contains(&home), "a shared folder is never walled whole");
    println!("shared hub child: done");
}

// ---------------------------------------------------------- what is planned

#[test]
fn a_hub_around_the_nodes_data_is_kept_and_a_name_alike_is_not() {
    let machine = Machine::new();
    let kept = machine.walls().kept;
    for place in ["pill/hub", "pill/device-token", "keys/node.key", "home/.pill", "home/.local/share/pill", "home/Library/Application Support/dev.pill.app"] {
        assert!(kept.contains(&machine.at(place)), "{place}: {kept:?}");
    }
    let alike = machine.at("home/.local/share/pill-router-audit/audit.py");
    assert!(!kept.iter().any(|kept| alike.starts_with(kept)), "{kept:?}");
}

/// The node's data named by a link into a hub no variable names and that
/// lies in none of the usual places.
#[test]
fn a_hub_reached_through_a_link_is_kept() {
    let machine = Machine::new();
    std::fs::rename(machine.at("pill/hub"), machine.at("pill/custom")).unwrap();
    let named = machine.at("node-data");
    std::os::unix::fs::symlink(machine.at("pill/custom/local-node/data"), &named).unwrap();
    let walls = DataWalls::of(&named, None, &machine.at("home"), &search());
    for place in ["node-data", "pill/custom", "pill/device-token"] {
        assert!(walls.kept.contains(&machine.at(place)), "{place}: {:?}", walls.kept);
    }
}

/// A server an agent built in its thread's folder.
#[test]
fn a_probe_is_given_its_own_threads_folder_but_what_the_node_keeps_there() {
    let machine = Machine::new();
    let threads = machine.data().join("threads");
    for file in ["thr_a/server.js", "thr_b/server.js", "stray.js"] {
        put(&threads.join(file), "");
    }
    let key = threads.join("thr_a/keys/node.key");
    put(&key, "kept");
    let walls = DataWalls::of(&machine.data(), Some(&key), &machine.at("home"), &search());
    let dirs = |program: &Path, args: &[&str]| walls.thread_folders(program, &args.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>()).into_iter().map(|thread| thread.dir).collect::<Vec<_>>();
    let (a, b) = (threads.join("thr_a/server.js"), threads.join("thr_b/server.js"));
    assert_eq!(dirs(&a, &[]), [threads.join("thr_a")], "a program there");
    assert_eq!(dirs(Path::new("/bin/sh"), &["--flag", a.to_str().unwrap(), b.to_str().unwrap()]), [threads.join("thr_a")], "the script an interpreter runs, not its arguments");
    assert_eq!(dirs(&a, &[threads.join("thr_a/../thr_b/server.js").to_str().unwrap()]), [threads.join("thr_a"), threads.join("thr_b")]);
    for other in [threads.join("stray.js"), machine.at("pill/hub/local.key"), threads.clone(), threads.join("thr_a/gone.js")] {
        assert!(dirs(&other, &[]).is_empty(), "{}", other.display());
    }
    let folders = walls.thread_folders(&a, &[]);
    assert!(folders[0].closed.contains(&key) && folders[0].closed.contains(&threads.join("thr_a/.pill-overlays")), "{:?}", folders[0].closed);
    let profile = seatbelt(&walls.kept, &walls.programs, &folders, None);
    let at = |rule: String| profile.find(&rule).unwrap_or_else(|| panic!("{rule}: {profile}"));
    let allowed = at(format!("(allow file-read* (subpath \"{}\"))", threads.join("thr_a").display()));
    let closed = profile.rfind("(deny file-read* (subpath").unwrap();
    assert!(allowed < closed && profile[closed..].contains(".pill-overlays") && profile[closed..].contains("node.key"), "{profile}");
}

#[test]
fn programs_in_pills_data_are_read_again_and_never_a_folder_that_holds_what_is_kept() {
    let machine = Machine::new();
    let bin = machine.data().join("integrations/bin");
    std::fs::create_dir_all(&bin).unwrap();
    // A `PATH` that names Pill's data itself, and a folder above it.
    let path = std::env::join_paths([machine.at("pill/hub"), machine.at("pill"), machine.at("bin")]).unwrap();
    let walls = DataWalls::of(&machine.data(), None, &machine.at("home"), &path);
    assert_eq!(walls.programs, [bin]);
}

#[test]
fn the_seatbelt_profile_keeps_pills_data_then_gives_back_the_runs_own_folder() {
    let kept = [PathBuf::from("/Users/u/.pill")];
    let programs = [PathBuf::from("/Users/u/.pill/node/integrations/bin")];
    let own = Path::new("/Users/u/.pill/node/readers/runs/r1");
    let profile = seatbelt(&kept, &programs, &[], Some(own));
    let at = |rule: &str| profile.find(rule).unwrap_or_else(|| panic!("{rule}: {profile}"));
    let kept_first = at("(deny file-read* file-write* file-link (subpath \"/Users/u/.pill\"))\n");
    at("(deny file-write-unlink (literal \"/Users/u\") (literal \"/Users\"))\n");
    at("(deny network-outbound (subpath \"/Users/u/.pill\"))\n");
    assert!(kept_first < at("(allow file-read* (subpath \"/Users/u/.pill/node/integrations/bin\"))\n"));
    assert!(kept_first < at("(allow file-read* file-write* file-link (subpath \"/Users/u/.pill/node/readers/runs/r1\"))\n"));
    at("(deny job-creation)\n");
    for name in crate::integration_egress::KEYCHAIN_SERVICES {
        at(&format!("(global-name \"{name}\")"));
    }
    assert!(!profile.contains("trustd"), "TLS trust stays reachable: {profile}");
    // Its own children answer to it, nothing else does.
    for what in ["process-info*", "signal"] {
        assert!(at(&format!("(deny {what})\n")) < at(&format!("(allow {what} (target same-sandbox))\n")));
    }
    at("(deny sysctl-read (sysctl-name-prefix \"kern.procargs\"))\n");
    let probe = seatbelt(&kept, &[], &[], None);
    assert!(probe.contains("(deny file-read*") && !["job-creation", "mach-lookup", "process-info", "signal", "sysctl"].iter().any(|rule| probe.contains(rule)) && !probe.contains("allow file-read*"), "{probe}");
    assert_eq!(seatbelt(&[], &[], &[], None), "(version 1)\n(allow default)\n", "no rule with no path in it");
}

#[cfg(target_os = "linux")]
#[test]
fn no_grant_on_linux_holds_or_lies_in_what_is_kept() {
    use crate::integration_egress::linux::Access;
    let machine = Machine::new();
    // A link into Pill's data, in a folder that is taken apart.
    std::os::unix::fs::symlink(machine.at("pill/hub"), machine.at("way-in")).unwrap();
    let walls = machine.walls();
    let run = machine.data().join("readers/runs/r1");
    std::fs::create_dir_all(&run).unwrap();
    let reader = walls.reader_grants(Path::new("/bin/sh"), &run, &search(), &machine.at("home"));
    let probe = walls.probe_grants(&[]);
    for grant in reader.iter().chain(&probe).filter(|grant| grant.path != run) {
        let real = std::fs::canonicalize(&grant.path).unwrap_or_else(|_| grant.path.clone());
        assert!(!walls.kept.iter().any(|kept| kept.starts_with(&real) || real.starts_with(kept)), "{grant:?}");
    }
    assert!(reader.iter().any(|grant| grant.path == run && grant.access == Access::Write));
    assert!(probe.iter().any(|grant| grant.path == machine.at("home/.config") || machine.at("home/.config").starts_with(&grant.path)), "the person's own folders stay open: {probe:?}");
    // A reader is given none of the person's home but through the temporary
    // folder this machine lies in.
    let elsewhere = walls.reader_grants(Path::new("/bin/sh"), &run, &search(), Path::new("/root"));
    assert!(!elsewhere.iter().any(|grant| grant.path.starts_with("/root") || grant.path == Path::new("/")), "{elsewhere:?}");
}

#[cfg(target_os = "linux")]
#[test]
fn a_mounts_place_is_read_as_the_kernel_writes_it() {
    let info = b"22 1 8:1 / / rw - ext4 /dev/sda1 rw\n36 22 0:31 / /home/u/my\\040drive rw,nosuid shared:9 - fuse.rclone r: rw\n37 22 0:32 / /mnt/a\\134b rw - nfs4 h:/x rw\n38 22 0:33 / /mnt/c\\134040d rw - nfs4 h:/y rw\n";
    assert_eq!(mount_points(info), [PathBuf::from("/home/u/my drive"), PathBuf::from("/mnt/a\\b"), PathBuf::from("/mnt/c\\040d")]);
}

#[cfg(target_os = "linux")]
#[test]
fn a_readers_filter_lets_it_reach_the_internet_and_no_socket_by_path() {
    use crate::integration_egress::linux::{reader_filter, run_filter, ARCH, RET_ALLOW, RET_ERRNO};
    let filter = reader_filter();
    let run = |nr: libc::c_long, args: [u32; 4]| run_filter(&filter, ARCH, nr as u32, args);
    let (stream, datagram) = (libc::SOCK_STREAM as u32, libc::SOCK_DGRAM as u32);
    for family in [libc::AF_INET, libc::AF_INET6] {
        for kind in [stream, datagram, stream | libc::SOCK_CLOEXEC as u32] {
            assert_eq!(run(libc::SYS_socket, [family as u32, kind, 0, 0]), RET_ALLOW);
        }
    }
    assert_eq!(run(libc::SYS_socket, [libc::AF_NETLINK as u32, libc::SOCK_RAW as u32, 0, 0]), RET_ALLOW);
    for family in [libc::AF_UNIX, libc::AF_VSOCK, libc::AF_PACKET] {
        assert_eq!(run(libc::SYS_socket, [family as u32, stream, 0, 0]), RET_ERRNO | libc::EAFNOSUPPORT as u32, "{family}");
    }
    assert_eq!(run(libc::SYS_socketpair, [libc::AF_UNIX as u32, stream, 0, 0]), RET_ALLOW, "an event loop's own pair");
    assert_eq!(run(libc::SYS_socketpair, [libc::AF_UNIX as u32, datagram, 0, 0]), RET_ERRNO | libc::EPERM as u32);
    for nr in [libc::SYS_ptrace, libc::SYS_pidfd_getfd, libc::SYS_open_by_handle_at, libc::SYS_io_uring_setup, libc::SYS_mount] {
        assert_eq!(run(nr, [0; 4]), RET_ERRNO | libc::EPERM as u32, "{nr}");
    }
    for nr in [libc::SYS_listen, libc::SYS_sendto, libc::SYS_setsockopt, libc::SYS_truncate] {
        assert_eq!(run(nr, [0; 4]), RET_ALLOW, "{nr}");
    }
}

#[cfg(target_os = "linux")]
#[test]
fn a_kernel_that_lets_a_file_be_cut_short_holds_nothing() {
    use crate::integration_egress::linux::{Access, Grant, HELD_ABI, files_plan};
    let grants = [Grant { path: "/usr".into(), dir: true, access: Access::ReadRun }];
    for abi in [0, 1, 2] {
        let Err(why) = files_plan(&grants, 0, true, abi) else { panic!("held by Landlock ABI {abi}") };
        assert!(why.contains("never run unconfined"), "{why}");
    }
    assert_eq!(HELD_ABI, 3);
    for abi in [3, 4, 6, 8] {
        assert!(files_plan(&grants, 0, true, abi).is_ok(), "{abi}");
    }
}

#[cfg(target_os = "linux")]
#[test]
fn of_proc_a_reader_is_given_no_other_process() {
    use crate::integration_egress::linux::{files_plan, rules_of};
    let machine = Machine::new();
    let grants = machine.walls().reader_grants(Path::new("/bin/sh"), &machine.data(), &search(), &machine.at("home"));
    assert!(!grants.iter().any(|grant| Path::new("/proc/1").starts_with(&grant.path)), "{grants:?}");
    let rules = rules_of(&files_plan(&grants, 0, true, 8).unwrap());
    assert!(rules.iter().any(|(path, _)| path == Path::new("/proc/self")), "{rules:?}");
}

#[cfg(target_os = "linux")]
#[test]
fn only_snapds_own_launcher_is_a_snaps() {
    for snap in ["/usr/bin/snap", "/snap/snapd/21759/usr/bin/snap", "/var/lib/snapd/snap/snapd/x1/usr/bin/snap"] {
        assert!(is_snap(Path::new(snap)), "{snap}");
    }
    for other in ["/tmp/snap", "/home/u/bin/snap", "/snap/other/1/usr/bin/snap", "/snap/snapd/usr/bin/snap", "/snap/snapd/1/2/usr/bin/snap", "/snap/snapd/1/usr/bin/snapctl"] {
        assert!(!is_snap(Path::new(other)), "{other}");
    }
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_program_that_calls_itself_snap_is_held() {
    if !holds_readers() {
        return;
    }
    let machine = Machine::new();
    let snap = machine.script("snap", &format!("{}exit 0", machine.all_refused()));
    let out = machine.walls().probe(&snap, &[]).unwrap().output().await.unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    machine.unharmed();
}

#[cfg(target_os = "linux")]
#[test]
fn a_shims_folder_in_the_home_gives_no_reader_the_home() {
    let machine = Machine::apart();
    let home = machine.at("home");
    for program in ["shims/python3", ".pyenv/shims/python3"] {
        std::fs::create_dir_all(home.join(program).parent().unwrap()).unwrap();
        machine.script("made", "");
        std::fs::copy(machine.at("bin/made"), home.join(program)).unwrap();
    }
    let given = |program: &str| machine.walls().reader_grants(&home.join(program), &machine.data(), &search(), &home).into_iter().map(|grant| grant.path).collect::<Vec<_>>();
    let shims = given("shims/python3");
    assert!(!shims.iter().any(|path| home.join(".config").starts_with(path)), "{shims:?}");
    let pyenv = given(".pyenv/shims/python3");
    assert!(pyenv.contains(&home.join(".pyenv")) && !pyenv.iter().any(|path| home.join(".config").starts_with(path)), "a version manager's own folder alone: {pyenv:?}");
}

/// A place Pill keeps its data, made once a child's rules are: still kept.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_place_made_after_the_rules_is_kept_too() {
    if !holds_readers() {
        return;
    }
    let machine = Machine::new();
    let key = machine.at("home/.pill/hub/local.key");
    let mut command = machine.walls().probe(Path::new("/bin/cat"), &[key.to_string_lossy().into_owned()]).unwrap();
    put(&key, "made since");
    let out = command.output().await.unwrap();
    assert!(!out.status.success() && out.stdout.is_empty() && String::from_utf8_lossy(&out.stderr).contains("ermission denied"), "{out:?}");
}

/// L7-A Review 1 P1-1: nor do an integration's temporary files, which are
/// outside the node's data: neither a probe nor a reader reads them, lists
/// their folder or writes there.
#[tokio::test]
async fn an_integrations_temporary_files_reach_neither_a_probe_nor_a_reader() {
    if !holds_readers() {
        return;
    }
    let machine = Machine::new();
    let tmp = crate::integrations::short_tmp_of(&machine.data(), "agent-browser");
    let cookies = tmp.join("Cookies");
    std::fs::write(&cookies, "session=1").unwrap();
    let look = format!(
        "cat '{file}' 2>/dev/null && exit 9\nls '{dir}' 2>/dev/null && exit 9\n(echo x > '{dir}/planted') 2>/dev/null && exit 9\nexit 0\n",
        file = cookies.display(),
        dir = tmp.display()
    );
    let bare = std::process::Command::new("/bin/sh").args(["-c", &look]).output().unwrap();
    assert_eq!(bare.status.code(), Some(9), "a child not held reads them");
    let probed = machine.walls().probe(Path::new("/bin/sh"), &["-c".into(), look.clone()]).unwrap().output().await.unwrap();
    assert!(probed.status.success(), "{probed:?}");
    let frame = machine.runner().run(&reader(ReaderCall::Health, &format!("#!/bin/sh\n{look}"))).await;
    assert_eq!(frame.outcome, ConnectionCheckOutcome::Ok, "{:?}", frame.reason);
    assert!(!tmp.join("planted").exists());
    crate::integrations::drop_short_tmp(&machine.data(), "agent-browser");
}

/// L7-A Review 2 P2-1: a link another user puts at the name of one of those
/// folders keeps nothing it leads to from a probe; a name not made yet is
/// kept.
#[tokio::test]
async fn a_link_planted_at_a_temporary_folders_name_keeps_nothing_from_a_probe() {
    if !holds_readers() {
        return;
    }
    let machine = Machine::new();
    let token = machine.at("home/.config/tool/token");
    for target in [machine.at("home"), PathBuf::from("/")] {
        let mut walls = None;
        crate::integrations::with_a_link_planted(&target, |unmade| {
            let made = machine.walls();
            assert!(!unmade.is_empty() && unmade.iter().all(|name| made.kept.contains(name)), "{:?}", made.kept);
            walls = Some(made);
        });
        let out = walls.unwrap().probe(Path::new("/bin/cat"), &[token.display().to_string()]).unwrap().output().await.unwrap();
        assert!(out.status.success() && out.stdout == b"mine", "{}: {out:?}", target.display());
    }
}

/// The walls are made once, as the node starts: another user's link at the
/// name of one of those folders then, gone later, leaves Pill's own folder made
/// there closed to a probe and a reader, and what the link led to never was.
#[test]
fn a_link_gone_after_the_node_started_leaves_the_folder_made_there_walled() {
    if !holds_readers() {
        return;
    }
    let machine = Machine::new();
    let target = machine.at("home");
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    crate::integrations::with_a_link_planted(&target, |_| {
        let planted = crate::integrations::short_names()[0].clone();
        assert!(planted.is_symlink() && !crate::integrations::short_parents().contains(&planted));
        // As a node that starts now makes them.
        let (walls, runner) = (machine.walls(), machine.runner());
        assert!(walls.kept.contains(&planted) && !walls.kept.contains(&target), "{:?}", walls.kept);
        std::fs::remove_file(&planted).unwrap();
        let tmp = crate::integrations::short_tmp_of(&machine.data(), "agent-browser");
        assert!(tmp.starts_with(&planted), "{}", tmp.display());
        let cookies = tmp.join("Cookies");
        std::fs::write(&cookies, "session=1").unwrap();
        let look = format!(
            "cat '{file}' 2>/dev/null && exit 9\nls '{dir}' 2>/dev/null && exit 9\n(echo x > '{dir}/planted') 2>/dev/null && exit 9\nexit 0\n",
            file = cookies.display(),
            dir = tmp.display()
        );
        let bare = std::process::Command::new("/bin/sh").args(["-c", &look]).output().unwrap();
        assert_eq!(bare.status.code(), Some(9), "a child not held reads them");
        runtime.block_on(async {
            let probed = walls.probe(Path::new("/bin/sh"), &["-c".into(), look.clone()]).unwrap().output().await.unwrap();
            assert!(probed.status.success(), "{probed:?}");
            let frame = runner.run(&reader(ReaderCall::Health, &format!("#!/bin/sh\n{look}"))).await;
            assert_eq!(frame.outcome, ConnectionCheckOutcome::Ok, "{:?}", frame.reason);
        });
        assert!(!tmp.join("planted").exists());
    });
}

/// A descriptor the node holds without `O_CLOEXEC` reaches neither.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn no_descriptor_of_the_nodes_reaches_a_probe_or_a_reader() {
    use std::os::fd::AsRawFd;
    if !holds_readers() {
        return;
    }
    let machine = Machine::new();
    let file = std::fs::File::open(machine.at("pill/hub/local.key")).unwrap();
    // SAFETY: dup of a descriptor held here: the copy closes on no exec.
    let copy = unsafe { libc::dup(file.as_raw_fd()) };
    assert!(copy > 2);
    let look = format!("if [ -L /proc/self/fd/{copy} ]; then echo 'given {copy}' >&2; exit 9; fi\nexit 0\n");
    let bare = std::process::Command::new("/bin/sh").args(["-c", &look]).status().unwrap();
    assert_eq!(bare.code(), Some(9), "a child not held is given it");
    let out = machine.walls().probe(Path::new("/bin/sh"), &["-c".into(), look.clone()]).unwrap().output().await.unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let frame = machine.runner().run(&reader(ReaderCall::Health, &format!("#!/bin/sh\n{look}"))).await;
    assert_eq!(frame.outcome, ConnectionCheckOutcome::Ok, "{:?}", frame.reason);
    // Where `close_range` is refused, one at a time: tried in a child of its
    // own, whose descriptors it marks.
    let mut each = std::process::Command::new("/bin/sh");
    each.args(["-c", &look]);
    // SAFETY: system calls alone, between fork and exec.
    unsafe {
        use std::os::unix::process::CommandExt as _;
        each.pre_exec(|| {
            let limit = libc::rlimit { rlim_cur: 4096, rlim_max: 4096 };
            libc::setrlimit(libc::RLIMIT_NOFILE, &limit);
            crate::integration_egress::linux::cloexec_each()
        });
    }
    assert!(each.status().unwrap().success(), "marked one at a time");
    // SAFETY: the copy made above.
    unsafe { libc::close(copy) };
}

/// A server an agent built in its thread's folder is probed as it runs there:
/// with the files beside it, and nothing else of Pill's.
#[tokio::test]
async fn a_server_in_a_threads_folder_is_probed_and_reads_that_folder_alone() {
    if !holds_readers() {
        return;
    }
    let machine = Machine::new();
    let threads = machine.data().join("threads");
    put(&threads.join("thr_a/lib/words"), "beside");
    put(&threads.join("thr_a/.pill-overlays/token"), "kept");
    put(&threads.join("thr_b/notes"), "another's");
    let mut script = machine.all_refused();
    for file in ["thr_a/.pill-overlays/token", "thr_b/notes"] {
        let file = threads.join(file);
        script.push_str(&format!("out=$(cat '{0}' 2>&1) && {{ echo 'read {0}' >&2; exit 9; }}; refused 'read {0}' \"$out\"\n", file.display()));
    }
    script.push_str("[ \"$(cat \"${0%/*}/lib/words\")\" = beside ] || exit 8\nexit 0");
    let server = threads.join("thr_a/tool");
    crate::test_files::write_executable(&server, format!("#!/bin/sh\n{script}\n"));
    let server = server.to_string_lossy().into_owned();
    for (program, health) in [(server.clone(), vec![server.clone()]), ("/bin/sh".to_owned(), vec!["/bin/sh".to_owned(), server])] {
        let frame = machine.checker(Vec::new()).check(&check(ConnectionBackend::Cli { program: program.clone(), health_cmd: health, skill: None })).await;
        assert_eq!(frame.outcome, ConnectionCheckOutcome::Ok, "{program}: {:?}", frame.reason);
    }
    machine.unharmed();
}

/// A reader that imports a package the person installed for themselves, with
/// the rest of their home closed to it.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_reader_imports_the_persons_python_packages_and_reads_no_more_of_the_home() {
    if !holds_readers() {
        return;
    }
    let machine = Machine::apart();
    let Some(python) = machine.runner().find("python3") else {
        eprintln!("no python3 here: not tried");
        return;
    };
    let asked = std::process::Command::new(python).args(["-c", "import site; print(site.getusersitepackages())"]).env("HOME", machine.at("home")).env_remove("PYTHONUSERBASE").output().unwrap();
    let site = PathBuf::from(String::from_utf8(asked.stdout).unwrap().trim());
    assert!(site.starts_with(machine.at("home/.local/lib")), "{}", site.display());
    put(&site.join("their_words.py"), "WORDS = 'imported'\n");
    let closed = ["home/.ssh/id_ed25519", "home/.pill/hub/local.key", "home/.local/share/pill/hub/keys.db", "home/.local/share/notes", "home/.netrc"].map(|file| machine.at(file));
    for file in &closed {
        put(file, "kept");
    }
    let script = format!(
        r#"#!/usr/bin/env python3
import json, sys, their_words
bad = []
for path in {closed}:
    try:
        open(path).read(); bad.append("read " + path)
    except PermissionError: pass
try:
    open(their_words.__file__, "a"); bad.append("wrote a package")
except PermissionError: pass
print(json.dumps({{"records": [{{"id": "a", "title": "; ".join(bad), "text": their_words.WORDS}}]}}))
"#,
        closed = serde_json::to_string(&closed).unwrap()
    );
    let frame = machine.runner().run(&reader(ReaderCall::Read, &script)).await;
    assert_eq!(frame.outcome, ConnectionCheckOutcome::Ok, "{:?}", frame.reason);
    assert_eq!((frame.records[0].title.as_str(), frame.records[0].text.as_str()), ("", "imported"));
}
