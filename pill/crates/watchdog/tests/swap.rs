//! The watchdog swapping a hub, with a stand-in for the hub that does what
//! `pill-hub run` does on its side: says its phases on the pipe, serves
//! the clients' address on the socket it is handed, and asks for a swap by
//! writing `upgrade/request.json` and exiting 76.
//!
//! Shown: a new release that migrates for longer than the stall window,
//! saying so as it goes, is given the time; the address answers the
//! holding page all through the swap; a release that crashes, one that goes
//! silent, and one whose `/healthz` fails are each put back, binaries and
//! databases both (the failed run's databases kept aside), and the old hub
//! runs again. A swap that cannot be made says so with both versions. A
//! hub that keeps crashing before it is ever healthy is reported on
//! `/healthz` and given up on; a stop is never followed by a new hub; a
//! watchdog whose parent dies stops the hub and its gateway; a new hub put
//! in place by someone else runs on probation; a swap stopped half way is
//! undone on the next start. The web app goes to the folder `PILL_HUB_APP`
//! names and comes back from it on a rollback; one that cannot be swapped
//! is refused before the databases are copied.

// A stand-in hub handed the clients' socket and status pipe as descriptors
// (`PILL_HUB_CLIENTS_FD`, `PILL_HUB_STATUS_FD`) and run as a script: Unix's.
#![cfg(unix)]

use std::io::{Read, Write};
use std::net::TcpStream;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const HUB: &str = r#"#!/usr/bin/env python3
import json, os, select, socket, sys, time
VERSION = "@VERSION@"
MODE = "@MODE@"
MIGRATE_S = float("@MIGRATE_S@")
if len(sys.argv) > 1 and sys.argv[1] == "self-check":
    print(json.dumps({"ok": True, "version": VERSION})); sys.exit(0)
if len(sys.argv) > 1 and sys.argv[1] == "gateway":
    open(os.path.join(os.environ["PILL_HUB_DATA"], "gateway-stopped"), "w").write(VERSION); sys.exit(0)
data = os.environ["PILL_HUB_DATA"]
open(os.path.join(data, "hub.pid"), "w").write(str(os.getpid()))
open(os.path.join(data, "hub.features"), "w").write(os.environ.get("PILL_WATCHDOG_FEATURES", "-"))
pipe = os.fdopen(int(os.environ["PILL_HUB_STATUS_FD"]), "w", buffering=1)
def say(**k):
    pipe.write(json.dumps(k) + "\n"); pipe.flush()
listener = socket.socket(fileno=int(os.environ["PILL_HUB_CLIENTS_FD"]))
say(phase="booting", part="record")
record = os.path.join(data, "record.db")
if MODE == "crash":
    open(record, "w").write("half-migrated by " + VERSION)
    sys.exit(3)
if MODE == "stall":
    open(record, "w").write("half-migrated by " + VERSION)
    time.sleep(3600)
if MIGRATE_S > 0:
    # A long migration that says how it goes.
    started = time.time(); step = 0
    while time.time() - started < MIGRATE_S:
        say(phase="migrating_schema", step=1, total=2, kind="tick"); time.sleep(0.1)
    open(record, "w").write("migrated by " + VERSION)
say(phase="binding")
say(phase="healthy")
last = 0
while True:
    if time.time() - last > 0.3:
        say(phase="healthy", kind="beat"); last = time.time()
    if os.path.exists(os.path.join(data, "ask-swap")):
        os.remove(os.path.join(data, "ask-swap"))
        os.makedirs(os.path.join(data, "upgrade"), exist_ok=True)
        staged = os.path.join(os.environ["INSTALL"], ".staging-" + os.environ["TO"])
        request = {"version": os.environ["TO"], "from": VERSION, "staged": staged}
        if os.environ.get("WARM_SNAPSHOT"):
            request["warm_snapshot"] = os.environ["WARM_SNAPSHOT"]
        if os.environ.get("NODE_APP"):
            request["node_app"] = os.environ["NODE_APP"]
        json.dump(request, open(os.path.join(data, "upgrade", "request.json"), "w"))
        say(phase="updating", to=os.environ["TO"])
        time.sleep(0.2)
        sys.exit(76)
    ready, _, _ = select.select([listener], [], [], 0.05)
    if not ready:
        continue
    try:
        conn, _ = listener.accept()
    except (BlockingIOError, InterruptedError):
        continue
    conn.setblocking(True); conn.settimeout(2)
    try:
        head = conn.recv(4096).decode(errors="replace")
        path = head.split(" ")[1] if " " in head else "/"
        if path.startswith("/healthz"):
            ok = MODE != "unhealthy"
            body = json.dumps({"ok": ok, "phase": "healthy", "version": VERSION})
            status = "200 OK" if ok else "503 Service Unavailable"
        else:
            body = "hub " + VERSION; status = "200 OK"
        conn.sendall(("HTTP/1.1 %s\r\ncontent-length: %d\r\nconnection: close\r\n\r\n%s" % (status, len(body), body)).encode())
    except Exception:
        pass
    conn.close()
"#;

fn write_hub(path: &Path, version: &str, mode: &str, migrate_s: f64) {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).unwrap();
    }
    let text = HUB.replace("@VERSION@", version).replace("@MODE@", mode).replace("@MIGRATE_S@", &migrate_s.to_string());
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

struct Lane {
    dir: PathBuf,
    install: PathBuf,
    data: PathBuf,
    /// The clients' address the watchdog bound (port 0: the system's
    /// pick), read from its `watchdog.json` once it is up.
    address: String,
    child: Option<Child>,
    /// How the watchdog ended, when it did before it said its address.
    early: Option<std::process::ExitStatus>,
    /// More of the watchdog's environment. The runner's `PILL_HUB_APP` and
    /// `PILL_HUB_PLUGINS` never reach it: only what a test sets here.
    env: Vec<(String, String)>,
}

impl Drop for Lane {
    fn drop(&mut self) {
        if let Some(child) = self.child.as_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
        if let Some(pid) = self.hub_pid() {
            // SAFETY: the stand-in hub this test started.
            unsafe {
                libc::kill(pid, libc::SIGKILL);
            }
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Lane {
    /// The folders, the old hub (`0.1.0`, in `old_mode`) in place, and the
    /// new release staged beside it. Nothing running yet.
    fn new(name: &str, old_mode: &str, new_mode: &str, new_migrate_s: f64) -> Lane {
        let dir = std::env::temp_dir().join(format!("pill-watchdog-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (install, data) = (dir.join("bin"), dir.join("data"));
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(data.join("record.db"), "v1 record").unwrap();
        std::fs::write(data.join("keys.db"), "v1 keys").unwrap();
        write_hub(&install.join("pill-hub"), "0.1.0", old_mode, 0.0);
        std::fs::write(install.join("pill-node"), "old node").unwrap();
        // The release the old hub unpacked and checked.
        write_hub(&install.join(".staging-0.2.0/pill-hub"), "0.2.0", new_mode, new_migrate_s);
        std::fs::write(install.join(".staging-0.2.0/pill-node"), "new node").unwrap();
        std::fs::write(install.join(".staging-0.2.0/LICENSE"), "license").unwrap();
        Lane { dir, install, data, address: String::new(), child: None, early: None, env: Vec::new() }
    }

    /// Starts the watchdog, and reads the address it bound. A port picked
    /// here and let go could be taken by another test's watchdog before
    /// this one binds it: the watchdog binds port 0 and says what it got.
    fn spawn(&mut self, stall_ms: u64, extra: &[&str]) {
        let log = std::fs::OpenOptions::new().create(true).append(true).open(self.dir.join("watchdog.log")).unwrap();
        let _ = std::fs::remove_file(self.data.join("watchdog.json"));
        let child = Command::new(env!("CARGO_BIN_EXE_pill-watchdog"))
            .args(["--data"])
            .arg(&self.data)
            .args(["--clients", "127.0.0.1:0"])
            .args(extra)
            .env("PILL_WATCHDOG_INSTALL", &self.install)
            .env("PILL_WATCHDOG_STALL_MS", stall_ms.to_string())
            .env("PILL_WATCHDOG_PROBATION_MS", "600")
            .env("INSTALL", &self.install)
            .env("TO", "0.2.0")
            .env_remove("PILL_HUB_APP")
            .env_remove("PILL_HUB_PLUGINS")
            .envs(self.env.iter().map(|(k, v)| (k, v)))
            .stdin(Stdio::null())
            .stdout(log.try_clone().unwrap())
            .stderr(log)
            .spawn()
            .unwrap();
        let pid = child.id() as i64;
        self.child = Some(child);
        (self.address, self.early) = (String::new(), None);
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let info: Option<serde_json::Value> = std::fs::read(self.data.join("watchdog.json")).ok().and_then(|b| serde_json::from_slice(&b).ok());
            if let Some(clients) = info.filter(|w| w["pid"].as_i64() == Some(pid)).and_then(|w| w["clients"].as_str().map(str::to_owned)) {
                self.address = clients;
                return;
            }
            // One that is done already (a rollback that exits 4) took its
            // `watchdog.json` with it: its exit is what the test reads. A
            // test that wanted it up is told how it ended, with its log.
            if let Some(status) = self.child.as_mut().unwrap().try_wait().unwrap() {
                self.early = Some(status);
                return;
            }
            assert!(Instant::now() < deadline, "no watchdog.json in 5s\n{}", self.log());
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn start(name: &str, new_mode: &str, new_migrate_s: f64, stall_ms: u64) -> Lane {
        let mut lane = Lane::new(name, "good", new_mode, new_migrate_s);
        lane.spawn(stall_ms, &[]);
        lane.wait_for("the old hub", Duration::from_secs(20), |body| body == "hub 0.1.0");
        lane
    }

    /// The watchdog's exit, waited for.
    fn exit(&mut self, within: Duration) -> std::process::ExitStatus {
        let child = self.child.as_mut().unwrap();
        let deadline = Instant::now() + within;
        while Instant::now() < deadline {
            if let Some(status) = child.try_wait().unwrap() {
                return status;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        panic!("the watchdog did not exit in {within:?}\n{}", self.log());
    }

    fn term(&self) {
        // SAFETY: a signal to our own child.
        unsafe {
            libc::kill(self.child.as_ref().unwrap().id() as i32, libc::SIGTERM);
        }
    }

    fn hub_pid(&self) -> Option<i32> {
        std::fs::read_to_string(self.data.join("hub.pid")).ok()?.trim().parse().ok()
    }

    fn get(&self, path: &str) -> Option<(u16, String)> {
        assert!(!self.address.is_empty(), "the watchdog ended ({:?}) before it said its address\n{}", self.early, self.log());
        let mut stream = TcpStream::connect_timeout(&self.address.parse().unwrap(), Duration::from_secs(2)).ok()?;
        stream.set_read_timeout(Some(Duration::from_secs(3))).ok()?;
        stream.write_all(format!("GET {path} HTTP/1.1\r\nhost: hub\r\nconnection: close\r\n\r\n").as_bytes()).ok()?;
        let mut all = Vec::new();
        let _ = stream.read_to_end(&mut all);
        let text = String::from_utf8_lossy(&all).into_owned();
        let (head, body) = text.split_once("\r\n\r\n")?;
        Some((head.split_whitespace().nth(1)?.parse().ok()?, body.to_owned()))
    }

    fn wait_for(&self, what: &str, within: Duration, ok: impl Fn(&str) -> bool) {
        let deadline = Instant::now() + within;
        while Instant::now() < deadline {
            if self.get("/").is_some_and(|(_, body)| ok(&body)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("{what}: not seen in {within:?}\n{}", self.log());
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.dir.join("watchdog.log")).unwrap_or_default()
    }

    fn ask_swap(&self) {
        std::fs::write(self.data.join("ask-swap"), "").unwrap();
    }

    fn last(&self) -> serde_json::Value {
        self.file("upgrade/last.json")
    }

    fn file(&self, name: &str) -> serde_json::Value {
        let path = self.data.join(name);
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            if let Ok(bytes) = std::fs::read(&path) {
                if let Ok(value) = serde_json::from_slice(&bytes) {
                    return value;
                }
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("no {name}\n{}", self.log());
    }
}

#[test]
fn a_release_that_migrates_longer_than_the_stall_window_is_given_the_time_and_the_address_holds() {
    // The new hub migrates for 3 s; the stall window is 2 s (room for a
    // loaded box between two ticks). It says it is advancing all the while,
    // so it is never stopped for taking long.
    let lane = Lane::start("good", "good", 3.0, 2_000);
    lane.ask_swap();
    // All through the swap and the migration, the address answers: the
    // holding page, and /healthz with the phase.
    let deadline = Instant::now() + Duration::from_secs(20);
    let (mut held, mut migrating) = (false, false);
    while Instant::now() < deadline {
        match lane.get("/") {
            Some((503, body)) => {
                assert!(body.contains("Hub is restarting…"), "{body}");
                held = true;
            }
            Some((200, body)) if body == "hub 0.2.0" => break,
            Some(_) => {}
            None => panic!("the clients' address went dark mid-swap\n{}", lane.log()),
        }
        if let Some((503, body)) = lane.get("/healthz") {
            migrating |= body.contains("migrating_schema") && body.contains("\"total\":2");
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    assert!(held, "the holding page was served");
    assert!(migrating, "/healthz said the migration's step");
    lane.wait_for("the new hub", Duration::from_secs(10), |body| body == "hub 0.2.0");
    let last = lane.last();
    assert_eq!(last["result"], "done", "{last}");
    assert_eq!(last["to"], "0.2.0");
    // The old binaries are kept beside the new, and the databases copied.
    assert_eq!(std::fs::read_to_string(lane.install.join("pill-node")).unwrap(), "new node");
    assert_eq!(std::fs::read_to_string(lane.install.join("pill-node.prev")).unwrap(), "old node");
    assert_eq!(std::fs::read_to_string(lane.data.join("backups/pre-0.2.0/record.db")).unwrap(), "v1 record");
    assert_eq!(std::fs::read_to_string(lane.data.join("backups/pre-0.2.0/keys.db")).unwrap(), "v1 keys");
    assert_eq!(std::fs::read_to_string(lane.data.join("record.db")).unwrap(), "migrated by 0.2.0");
    // Only programs went beside the programs.
    assert!(!lane.install.join("LICENSE").exists());
    assert!(!lane.data.join("upgrade/swap.json").exists());
    assert_eq!(lane.file("upgrade/healthy.json")["version"], "0.2.0");
    // How long each phase took, said with what is through.
    assert!(matches!(last["timings"]["snapshot_method"].as_str(), Some("copy" | "reflink")), "{last}");
}

#[test]
fn a_warm_snapshot_the_hub_made_is_used_and_the_swap_says_how_long_each_phase_took() {
    let mut lane = Lane::new("warm", "good", "good", 0.0);
    let warm = lane.data.join("backups/.pre-0.2.0.warm");
    lane.env.push(("WARM_SNAPSHOT".into(), warm.display().to_string()));
    lane.env.push(("PILL_WATCHDOG_NO_REFLINK".into(), "1".into()));
    lane.spawn(2_000, &[]);
    lane.wait_for("the old hub", Duration::from_secs(20), |body| body == "hub 0.1.0");
    // The hub's warm copy of its database, made while it was up (one there
    // as the watchdog starts is a leftover, and deleted) and moved on since
    // (not pinned): patched where it differs. A stale log in it never goes
    // back.
    std::fs::create_dir_all(&warm).unwrap();
    std::fs::write(warm.join("record.db"), "v0 recorX").unwrap();
    std::fs::write(warm.join("record.db-wal"), "stale").unwrap();
    let manifest = serde_json::json!({ "version": "0.2.0", "at": 1, "files": { "record.db": { "len": 9, "header_100b_hex": "00", "pinned": false } } });
    std::fs::write(warm.join("warm.json"), manifest.to_string()).unwrap();
    // The watchdog says it takes a warm snapshot: to the hub it runs, and
    // in `watchdog.json`.
    assert_eq!(std::fs::read_to_string(lane.data.join("hub.features")).unwrap(), "warm_snapshot,node_app");
    let info = lane.file("watchdog.json");
    assert!(info["features"].as_array().is_some_and(|f| ["warm_snapshot", "node_app"].iter().all(|does| f.iter().any(|f| f == does))), "{info}");
    lane.ask_swap();
    lane.wait_for("the new hub", Duration::from_secs(20), |body| body == "hub 0.2.0");
    let last = lane.last();
    assert_eq!(last["result"], "done", "{last}\n{}", lane.log());
    let timings = &last["timings"];
    for key in ["stop_ms", "snapshot_ms", "start_ms", "ready_ms", "offline_ms", "copied_bytes", "reused_bytes"] {
        assert!(timings[key].is_u64(), "{key}: {last}");
    }
    assert_eq!(timings["snapshot_method"], "warm_delta", "{last}");
    // The stand-in says `updating` 0.2 s before it exits.
    assert!(timings["stop_ms"].as_u64().unwrap() >= 150, "{last}");
    assert!(timings["offline_ms"].as_u64().unwrap() >= timings["snapshot_ms"].as_u64().unwrap(), "{last}");
    let snap = lane.data.join("backups/pre-0.2.0");
    assert_eq!(std::fs::read_to_string(snap.join("record.db")).unwrap(), "v1 record");
    assert_eq!(std::fs::read_to_string(snap.join("keys.db")).unwrap(), "v1 keys");
    assert!(!snap.join("record.db-wal").exists() && !snap.join("warm.json").exists());
    assert!(!warm.exists(), "renamed into place");
    let listed = lane.file("backups/pre-0.2.0/snapshot.json");
    assert_eq!(listed["method"], "warm_delta", "{listed}");
    let log = lane.log();
    assert!(log.contains("swapped to 0.2.0; the databases are copied to") && log.contains("method=warm_delta"), "{log}");
    for said in ["stop_ms=", "snapshot_ms=", "start_ms=", "ready_ms=", "offline_ms=", "snapshot_method=warm_delta"] {
        assert!(log.contains(said), "{said}\n{log}");
    }
}

#[test]
fn a_warm_snapshot_named_outside_the_backups_is_passed_over_and_left_alone() {
    let mut lane = Lane::new("warm-outside", "good", "good", 0.0);
    let outside = lane.dir.join(".pre-0.2.0.warm");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("record.db"), "not the hub's").unwrap();
    std::fs::write(outside.join("warm.json"), serde_json::json!({ "version": "0.2.0", "files": {} }).to_string()).unwrap();
    std::fs::create_dir_all(lane.data.join("backups")).unwrap();
    let named = lane.data.join("backups/../../.pre-0.2.0.warm");
    lane.env.push(("WARM_SNAPSHOT".into(), named.display().to_string()));
    lane.spawn(2_000, &[]);
    lane.wait_for("the old hub", Duration::from_secs(20), |body| body == "hub 0.1.0");
    lane.ask_swap();
    lane.wait_for("the new hub", Duration::from_secs(20), |body| body == "hub 0.2.0");
    let last = lane.last();
    assert_eq!(last["result"], "done", "{last}");
    assert_ne!(last["timings"]["snapshot_method"], "warm_delta", "{last}");
    assert_eq!(std::fs::read_to_string(lane.data.join("backups/pre-0.2.0/record.db")).unwrap(), "v1 record");
    assert_eq!(std::fs::read_to_string(outside.join("record.db")).unwrap(), "not the hub's", "left as it was");
    assert!(lane.log().contains("is not used"), "{}", lane.log());
}

fn rolled_back(name: &str, mode: &str, stall_ms: u64, reason: &str) {
    let lane = Lane::start(name, mode, 0.0, stall_ms);
    lane.ask_swap();
    let last = lane.last();
    assert_eq!(last["result"], "rolled_back", "{last}\n{}", lane.log());
    assert!(last["reason"].as_str().unwrap().contains(reason), "{last}");
    assert_eq!(last["problems"], serde_json::json!([]), "{last}");
    // The old hub runs again, on the old binaries and the old databases.
    lane.wait_for("the old hub again", Duration::from_secs(20), |body| body == "hub 0.1.0");
    assert_eq!(std::fs::read_to_string(lane.install.join("pill-node")).unwrap(), "old node");
    assert!(!lane.install.join("pill-node.prev").exists());
    assert_eq!(std::fs::read_to_string(lane.data.join("record.db")).unwrap(), "v1 record");
    assert_eq!(std::fs::read_to_string(lane.data.join("keys.db")).unwrap(), "v1 keys");
    assert!(!lane.data.join("upgrade/pending.json").exists());
    assert_eq!((last["from"].clone(), last["to"].clone()), (serde_json::json!("0.1.0"), serde_json::json!("0.2.0")), "{last}");
    if mode != "unhealthy" {
        // What the failed run wrote is kept beside the backups.
        let kept = PathBuf::from(last["kept"].as_str().unwrap_or_else(|| panic!("{last}")));
        assert!(kept.file_name().unwrap().to_str().unwrap().starts_with("failed-0.2.0-"), "{}", kept.display());
        assert_eq!(std::fs::read_to_string(kept.join("record.db")).unwrap(), "half-migrated by 0.2.0");
    }
}

#[test]
fn a_release_that_crashes_is_put_back_with_its_databases() {
    rolled_back("crash", "crash", 5_000, "before it was healthy");
}

#[test]
fn a_release_that_goes_silent_is_put_back() {
    rolled_back("stall", "stall", 2_000, "said nothing");
}

#[test]
fn a_release_whose_healthz_fails_is_put_back() {
    rolled_back("unhealthy", "unhealthy", 5_000, "/healthz");
}

#[test]
fn a_swap_that_cannot_be_made_says_both_versions() {
    let lane = Lane::start("refused", "good", 0.0, 5_000);
    // The request names a folder that is not one of the install's own.
    std::fs::create_dir_all(lane.dir.join("elsewhere")).unwrap();
    std::fs::create_dir_all(lane.data.join("upgrade")).unwrap();
    let request = serde_json::json!({ "version": "0.2.0", "from": "0.1.0", "staged": lane.dir.join("elsewhere") });
    std::fs::write(lane.data.join("ask-swap"), "").unwrap();
    // The stand-in writes its own request; this one replaces it.
    let deadline = Instant::now() + Duration::from_secs(10);
    while lane.data.join("ask-swap").exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    // After the stand-in wrote its own, before it exits.
    std::thread::sleep(Duration::from_millis(80));
    std::fs::write(lane.data.join("upgrade/request.json"), request.to_string()).unwrap();
    let last = lane.last();
    assert_eq!(last["result"], "refused", "{last}\n{}", lane.log());
    assert_eq!(last["to"], "0.2.0", "{last}");
    assert_eq!(last["from"], "0.1.0", "{last}");
    assert!(last["reason"].as_str().unwrap().contains("not a staging folder"), "{last}");
    lane.wait_for("the old hub again", Duration::from_secs(20), |body| body == "hub 0.1.0");

    // A request that cannot be read at all still says from.
    let lane = Lane::start("unreadable", "good", 0.0, 5_000);
    lane.ask_swap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while lane.data.join("ask-swap").exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    std::thread::sleep(Duration::from_millis(80));
    std::fs::write(lane.data.join("upgrade/request.json"), "{ not json").unwrap();
    let last = lane.last();
    assert_eq!(last["result"], "refused", "{last}\n{}", lane.log());
    assert_eq!(last["from"], "0.1.0", "{last}");
    assert!(last["to"].is_string(), "{last}");
}

#[test]
fn a_hub_that_keeps_crashing_before_it_is_ever_healthy_is_reported_and_given_up_on() {
    let mut lane = Lane::new("crashloop", "crash", "good", 0.0);
    lane.spawn(5_000, &[]);
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut seen = None;
    while Instant::now() < deadline && seen.is_none() {
        if let Some((503, body)) = lane.get("/healthz") {
            let said: serde_json::Value = serde_json::from_str(&body).unwrap();
            if said["crash_count"].as_u64().unwrap_or(0) >= 2 {
                seen = Some(said);
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let said = seen.unwrap_or_else(|| panic!("no crash count on /healthz\n{}", lane.log()));
    assert_eq!(said["phase"], "crashed", "{said}");
    assert_eq!(said["last_exit"], "exit 3", "{said}");
    assert_eq!(said["holding"], true);
    let status = lane.exit(Duration::from_secs(60));
    assert_eq!(status.code(), Some(3), "{}", lane.log());
    assert!(lane.log().contains("giving up"), "{}", lane.log());
}

#[test]
fn a_stop_during_the_wait_after_a_crash_starts_no_new_hub() {
    let mut lane = Lane::new("stopcrash", "crash", "good", 0.0);
    lane.spawn(5_000, &[]);
    // Wait for two crashes: the wait before the third start is a second.
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline && lane.log().matches("starting it again").count() < 3 {
        std::thread::sleep(Duration::from_millis(10));
    }
    let starts = lane.log().matches("starting it again").count();
    assert!(starts >= 3, "{}", lane.log());
    std::fs::remove_file(lane.data.join("hub.pid")).ok();
    let asked = Instant::now();
    lane.term();
    let status = lane.exit(Duration::from_secs(10));
    assert_eq!(status.code(), Some(0), "{}", lane.log());
    assert!(asked.elapsed() < Duration::from_secs(2), "the wait was not cut short: {:?}", asked.elapsed());
    assert!(!lane.data.join("hub.pid").exists(), "a hub was started after the stop\n{}", lane.log());
}

#[test]
fn a_watchdog_whose_parent_dies_stops_the_hub_and_its_gateway() {
    let mut lane = Lane::new("parent", "good", "good", 0.0);
    let mut parent = Command::new("sleep").arg("60").spawn().unwrap();
    let pid = parent.id().to_string();
    lane.spawn(5_000, &["--parent-pid", &pid]);
    lane.wait_for("the hub", Duration::from_secs(20), |body| body == "hub 0.1.0");
    let info = lane.file("watchdog.json");
    assert_eq!(info["clients"], lane.address.as_str(), "{info}");
    assert_eq!(info["parent"].as_i64(), Some(parent.id() as i64), "{info}");
    let hub = lane.hub_pid().unwrap();
    // A second watchdog for the same folder refuses to start.
    let second = Command::new(env!("CARGO_BIN_EXE_pill-watchdog"))
        .args(["--data"])
        .arg(&lane.data)
        .args(["--clients", "127.0.0.1:0"])
        .env("PILL_WATCHDOG_INSTALL", &lane.install)
        .env_remove("PILL_HUB_APP")
        .env_remove("PILL_HUB_PLUGINS")
        .output()
        .unwrap();
    assert!(!second.status.success());
    assert!(String::from_utf8_lossy(&second.stderr).contains("another pill-watchdog"), "{}", String::from_utf8_lossy(&second.stderr));

    parent.kill().unwrap();
    parent.wait().unwrap();
    let status = lane.exit(Duration::from_secs(20));
    assert_eq!(status.code(), Some(0), "{}", lane.log());
    // SAFETY: signal 0 only asks whether the process is there.
    assert!(unsafe { libc::kill(hub, 0) } != 0, "the hub outlived its watchdog");
    assert_eq!(std::fs::read_to_string(lane.data.join("gateway-stopped")).unwrap(), "0.1.0", "the gateway was stopped");
    assert!(!lane.data.join("watchdog.json").exists());
}

#[test]
fn a_new_hub_put_in_place_by_someone_else_runs_on_probation() {
    // The first run is healthy: 0.1.0 is kept as the version seen healthy.
    let mut lane = Lane::new("bundled", "good", "good", 0.0);
    lane.spawn(5_000, &[]);
    lane.wait_for("the old hub", Duration::from_secs(20), |body| body == "hub 0.1.0");
    assert_eq!(lane.file("upgrade/healthy.json")["version"], "0.1.0");
    lane.term();
    assert_eq!(lane.exit(Duration::from_secs(10)).code(), Some(0));

    // The app puts a 0.2.0 in place that dies after it touched the record.
    write_hub(&lane.install.join("pill-hub"), "0.2.0", "crash", 0.0);
    lane.spawn(5_000, &[]);
    let status = lane.exit(Duration::from_secs(30));
    assert_eq!(status.code(), Some(4), "{}", lane.log());
    let last = lane.last();
    assert_eq!(last["result"], "rolled_back", "{last}");
    assert_eq!((last["from"].clone(), last["to"].clone()), (serde_json::json!("0.1.0"), serde_json::json!("0.2.0")), "{last}");
    assert_eq!(std::fs::read_to_string(lane.data.join("record.db")).unwrap(), "v1 record");
    assert_eq!(std::fs::read_to_string(lane.data.join("backups/pre-0.2.0/record.db")).unwrap(), "v1 record");
    assert_eq!(lane.file("upgrade/healthy.json")["version"], "0.1.0");

    // One that comes up passes its probation and is kept as healthy.
    std::fs::remove_file(lane.data.join("upgrade/last.json")).unwrap();
    write_hub(&lane.install.join("pill-hub"), "0.2.0", "good", 0.0);
    lane.spawn(5_000, &[]);
    let last = lane.last();
    assert_eq!(last["result"], "done", "{last}\n{}", lane.log());
    assert_eq!(last["to"], "0.2.0");
    assert_eq!(lane.file("upgrade/healthy.json")["version"], "0.2.0");
}

#[test]
fn a_swap_stopped_half_way_is_undone_on_the_next_start() {
    let mut lane = Lane::new("halfway", "good", "good", 0.0);
    // As a power cut leaves it: pill-hub swapped, pill-node moved aside
    // and not yet replaced, and the intent on disk.
    std::fs::rename(lane.install.join("pill-hub"), lane.install.join("pill-hub.prev")).unwrap();
    std::fs::rename(lane.install.join(".staging-0.2.0/pill-hub"), lane.install.join("pill-hub")).unwrap();
    std::fs::rename(lane.install.join("pill-node"), lane.install.join("pill-node.prev")).unwrap();
    std::fs::create_dir_all(lane.data.join("upgrade")).unwrap();
    let intent = serde_json::json!({ "from": "0.1.0", "to": "0.2.0", "swapped": ["pill-hub", "pill-node"], "added": [] });
    std::fs::write(lane.data.join("upgrade/swap.json"), intent.to_string()).unwrap();
    lane.spawn(5_000, &[]);
    lane.wait_for("the old hub", Duration::from_secs(20), |body| body == "hub 0.1.0");
    let last = lane.last();
    assert_eq!(last["result"], "rolled_back", "{last}");
    assert_eq!((last["from"].clone(), last["to"].clone()), (serde_json::json!("0.1.0"), serde_json::json!("0.2.0")), "{last}");
    assert_eq!(std::fs::read_to_string(lane.install.join("pill-node")).unwrap(), "old node");
    assert!(!lane.install.join("pill-hub.prev").exists() && !lane.install.join("pill-node.prev").exists());
    assert!(!lane.data.join("upgrade/swap.json").exists());
}

impl Lane {
    /// A web app staged with the release, and the folder `PILL_HUB_APP`
    /// names (given with a trailing `/`) serving the old one.
    fn serving_app_from_a_named_folder(&mut self) -> PathBuf {
        let staged = self.install.join(".staging-0.2.0/app");
        std::fs::create_dir_all(&staged).unwrap();
        std::fs::write(staged.join("index.html"), "new app").unwrap();
        let served = self.dir.join("web/app");
        std::fs::create_dir_all(&served).unwrap();
        std::fs::write(served.join("index.html"), "old app").unwrap();
        self.env.push(("PILL_HUB_APP".into(), format!("{}/", served.display())));
        served
    }
}

#[test]
fn the_app_goes_to_the_folder_pill_hub_app_names_and_comes_back_from_it() {
    // A release that comes up: its app is where the hub reads it.
    let mut lane = Lane::new("override-done", "good", "good", 0.0);
    let served = lane.serving_app_from_a_named_folder();
    lane.spawn(5_000, &[]);
    lane.wait_for("the old hub", Duration::from_secs(20), |body| body == "hub 0.1.0");
    lane.ask_swap();
    lane.wait_for("the new hub", Duration::from_secs(20), |body| body == "hub 0.2.0");
    let last = lane.last();
    assert_eq!(last["result"], "done", "{last}\n{}", lane.log());
    assert_eq!(std::fs::read_to_string(served.join("index.html")).unwrap(), "new app");
    assert_eq!(std::fs::read_to_string(lane.dir.join("web/app.prev/index.html")).unwrap(), "old app");
    assert!(!lane.dir.join("share/pill/app").exists() && !lane.install.join("app").exists(), "nowhere else");

    // A release that crashes: the named folder is put back with the rest.
    let mut lane = Lane::new("override-rollback", "good", "crash", 0.0);
    let served = lane.serving_app_from_a_named_folder();
    lane.spawn(5_000, &[]);
    lane.wait_for("the old hub", Duration::from_secs(20), |body| body == "hub 0.1.0");
    lane.ask_swap();
    let last = lane.last();
    assert_eq!(last["result"], "rolled_back", "{last}\n{}", lane.log());
    assert_eq!(last["problems"], serde_json::json!([]), "{last}");
    lane.wait_for("the old hub again", Duration::from_secs(20), |body| body == "hub 0.1.0");
    assert_eq!(std::fs::read_to_string(served.join("index.html")).unwrap(), "old app");
    assert!(!lane.dir.join("web/app.prev").exists());
    assert_eq!(std::fs::read_to_string(lane.install.join("pill-node")).unwrap(), "old node");
    assert!(!lane.dir.join("share/pill/app").exists());
}

/// The node's app at `dir`, its node saying `says`; the node's text there.
fn node_app(dir: &Path, says: &str) -> PathBuf {
    let app = dir.join("PillNode.app");
    std::fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
    std::fs::write(app.join("Contents/MacOS/pill-node"), says).unwrap();
    app
}

fn node_of(app: &Path) -> Option<String> {
    std::fs::read_to_string(app.join("Contents/MacOS/pill-node")).ok()
}

#[test]
fn the_nodes_app_goes_with_the_hub_that_names_it_and_comes_back_with_it() {
    // (the new hub's mode, whether the hub names the app, what is then in
    // place, and beside it as `.prev` and `.failed`)
    for (name, mode, named, here, prev, failed) in [
        ("done", "good", true, "new", Some("old"), None),
        ("rollback", "crash", true, "old", None, Some("new")),
        // A release that leaves the node running: its app is not touched.
        ("kept", "good", false, "old", None, None),
    ] {
        let mut lane = Lane::new(&format!("node-app-{name}"), "good", mode, 0.0);
        let share = lane.dir.join("share/pill");
        let app = node_app(&share, "old");
        node_app(&lane.install.join(".staging-0.2.0"), "new");
        if named {
            lane.env.push(("NODE_APP".into(), app.display().to_string()));
        }
        lane.spawn(5_000, &[]);
        lane.wait_for("the old hub", Duration::from_secs(20), |body| body == "hub 0.1.0");
        lane.ask_swap();
        let last = lane.last();
        assert_eq!(last["result"], if mode == "good" { "done" } else { "rolled_back" }, "{name}: {last}\n{}", lane.log());
        if mode != "good" {
            assert_eq!(last["problems"], serde_json::json!([]), "{name}: {last}");
            lane.wait_for("the old hub again", Duration::from_secs(20), |body| body == "hub 0.1.0");
        }
        let beside = |what: &str| node_of(&share.join(format!("PillNode.app.{what}")));
        assert_eq!((node_of(&app).as_deref(), beside("prev").as_deref(), beside("failed").as_deref()), (Some(here), prev, failed), "{name}");
        assert!(!lane.install.join(".staging-0.2.0").exists() || mode != "good", "{name}: nothing staged is left");
    }
}

#[test]
fn a_nodes_app_swapped_as_the_watchdog_stopped_is_put_back_on_the_next_start() {
    let mut lane = Lane::new("node-app-halfway", "good", "good", 0.0);
    let share = lane.dir.join("share/pill");
    // As a power cut leaves it: the old app aside, the new one in place.
    let app = node_app(&share, "old");
    std::fs::rename(&app, share.join("PillNode.app.prev")).unwrap();
    node_app(&share, "new");
    std::fs::create_dir_all(lane.data.join("upgrade")).unwrap();
    let intent = serde_json::json!({ "from": "0.1.0", "to": "0.2.0", "swapped": [app], "added": [] });
    std::fs::write(lane.data.join("upgrade/swap.json"), intent.to_string()).unwrap();
    lane.spawn(5_000, &[]);
    lane.wait_for("the old hub", Duration::from_secs(20), |body| body == "hub 0.1.0");
    let last = lane.last();
    assert_eq!((&last["result"], &last["problems"]), (&serde_json::json!("rolled_back"), &serde_json::json!([])), "{last}");
    assert_eq!(node_of(&app).as_deref(), Some("old"));
    assert!(!share.join("PillNode.app.prev").exists());
}

#[test]
fn a_nodes_app_that_is_a_link_is_refused_before_the_snapshot() {
    let mut lane = Lane::new("node-app-refused", "good", "good", 0.0);
    let real = node_app(&lane.dir.join("real"), "old");
    node_app(&lane.install.join(".staging-0.2.0"), "new");
    let link = lane.dir.join("PillNode.app");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    lane.env.push(("NODE_APP".into(), link.display().to_string()));
    lane.spawn(5_000, &[]);
    lane.wait_for("the old hub", Duration::from_secs(20), |body| body == "hub 0.1.0");
    lane.ask_swap();
    let last = lane.last();
    assert!(last["result"] == "refused" && last["reason"].as_str().unwrap().contains("the node's app"), "{last}");
    assert_eq!(std::fs::read_to_string(lane.install.join("pill-node")).unwrap(), "old node", "nothing moved");
    assert_eq!(node_of(&real).as_deref(), Some("old"));
    assert!(!lane.data.join("backups").exists());
}

#[test]
fn a_pill_hub_app_that_cannot_be_swapped_is_refused_before_the_snapshot() {
    let mut lane = Lane::new("override-refused", "good", "good", 0.0);
    lane.serving_app_from_a_named_folder();
    // The hub's data folder: the swap would move the databases aside.
    lane.env = vec![("PILL_HUB_APP".into(), lane.data.to_str().unwrap().to_owned())];
    lane.spawn(5_000, &[]);
    lane.wait_for("the old hub", Duration::from_secs(20), |body| body == "hub 0.1.0");
    lane.ask_swap();
    let last = lane.last();
    assert_eq!(last["result"], "refused", "{last}\n{}", lane.log());
    let reason = last["reason"].as_str().unwrap();
    assert!(reason.contains("PILL_HUB_APP") && reason.contains("data folder"), "{last}");
    assert_eq!((last["from"].clone(), last["to"].clone()), (serde_json::json!("0.1.0"), serde_json::json!("0.2.0")), "{last}");
    lane.wait_for("the old hub again", Duration::from_secs(20), |body| body == "hub 0.1.0");
    assert!(!lane.data.join("backups/pre-0.2.0").exists(), "refused before the snapshot");
    assert_eq!(std::fs::read_to_string(lane.data.join("record.db")).unwrap(), "v1 record");
    assert_eq!(std::fs::read_to_string(lane.install.join("pill-node")).unwrap(), "old node");
    assert!(!lane.install.join("pill-node.prev").exists());
}
