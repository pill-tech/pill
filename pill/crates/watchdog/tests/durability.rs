//! The watchdog keeping a hub up that was healthy before, however long it
//! takes, with a stand-in for the hub whose behaviour each start is read
//! from `<data>/mode-<version>` or else `<data>/mode` (so a test can break
//! it and mend it while the watchdog runs), whose self-check says nothing
//! while `<data>/selfcheck` says `fail`, and which counts its starts in
//! `<data>/starts`.
//!
//! Shown: a known good build (its version in `upgrade/healthy.json`) that
//! crashes, or goes silent, far more than `PILL_WATCHDOG_MAX_CRASHES` times
//! is never given up on: the address holds, `/healthz` says where the last
//! run was, why it ended and when the next start is, and the hub is back as
//! soon as a start succeeds. `PILL_WATCHDOG_MAX_CRASHES=0` never gives up,
//! even on a build never seen healthy; a build never seen healthy still is
//! given up on (exit 3). A new build on probation is still put back on its
//! first failure. A hub that keeps saying it is alive while it boots and
//! binds, each for longer than the stall window, is never taken for stalled.
//!
//! Another `pill-hub` put in place in a crash loop with no SIGHUP (a
//! deploy) is read again before it starts: it does not inherit the last
//! build's known good, goes on probation as another version, and has its
//! own version written as healthy once it is. A known good build whose
//! self-check does not answer (a box too busy) is still known good by its
//! file; another file of the same version whose self-check does not answer
//! is not. A build put in place whose version is only learned at a later
//! start is still a reload's build: put back and held, not exit 4. One put
//! in place during the last failing boot of a build never seen healthy is
//! started, not given up on with the build it replaced.

// A stand-in hub handed the clients' socket and status pipe as descriptors
// (`PILL_HUB_CLIENTS_FD`, `PILL_HUB_STATUS_FD`) and run as a script: Unix's.
#![cfg(unix)]

use std::io::{Read, Write};
use std::net::TcpStream;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::Value;

const HUB: &str = r#"#!/usr/bin/env python3
import json, os, select, socket, sys, time
VERSION = "@VERSION@"
def read(name):
    try:
        return open(os.path.join(data, name)).read().strip()
    except OSError:
        return None
if len(sys.argv) > 1 and sys.argv[1] == "self-check":
    # The lane's data folder is beside the folder of the binaries.
    data = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "data")
    if read("selfcheck") == "fail":
        sys.exit(1)
    print(json.dumps({"ok": True, "version": VERSION})); sys.exit(0)
if len(sys.argv) > 1 and sys.argv[1] == "gateway":
    sys.exit(0)
data = os.environ["PILL_HUB_DATA"]
MODE = read("mode-" + VERSION) or read("mode") or "good"
starts = os.path.join(data, "starts")
try:
    n = int(open(starts).read().strip() or "0")
except (OSError, ValueError):
    n = 0
open(starts, "w").write(str(n + 1))
open(os.path.join(data, "hub.pid"), "w").write(str(os.getpid()))
pipe = os.fdopen(int(os.environ["PILL_HUB_STATUS_FD"]), "w", buffering=1)
def say(**k):
    pipe.write(json.dumps(k) + "\n"); pipe.flush()
listener = socket.socket(fileno=int(os.environ["PILL_HUB_CLIENTS_FD"]))
say(phase="booting", part="starting")
if MODE == "rotate":
    # As pill-stdio-log does past its limit: the file its output goes to
    # (named in <data>/stderr-path) moved to .old, a fresh one opened at the
    # path under its own descriptors. Then a crash, the first time.
    sys.stderr.write("hub start %d\n" % (n + 1)); sys.stderr.flush()
    if n == 0:
        log = read("stderr-path")
        os.rename(log, log + ".old")
        fresh = os.open(log, os.O_WRONLY | os.O_CREAT | os.O_APPEND, 0o644)
        os.dup2(fresh, 1); os.dup2(fresh, 2)
        sys.stderr.write("hub: moved aside\n"); sys.stderr.flush()
        sys.exit(3)
if MODE == "crash":
    say(phase="booting", part="clients", detail="opening the clients' feed")
    sys.exit(3)
if MODE == "slowcrash":
    # Alive while it boots for BOOT_S, then crashes.
    BOOT_S = float(os.environ.get("BOOT_S", "2"))
    t = time.time()
    while time.time() - t < BOOT_S:
        say(phase="booting", kind="beat"); time.sleep(0.1)
    sys.exit(3)
if MODE == "stall":
    say(phase="booting", part="clients", detail="opening the clients' feed")
    time.sleep(3600)
if MODE == "slowboot":
    # Alive all through: a beat every 100 ms, naming no part, in each part
    # for longer than the stall window.
    BOOT_S = float(os.environ.get("BOOT_S", "2"))
    say(phase="booting", part="clients", detail="12000 rows")
    t = time.time()
    while time.time() - t < BOOT_S:
        say(phase="booting", kind="beat"); time.sleep(0.1)
    say(phase="binding", part="nodes")
    t = time.time()
    while time.time() - t < BOOT_S:
        say(phase="binding", kind="tick"); time.sleep(0.1)
say(phase="binding")
say(phase="healthy")
last = 0
while True:
    if time.time() - last > 0.3:
        say(phase="healthy", kind="beat"); last = time.time()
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
            body = json.dumps({"ok": True, "phase": "healthy", "version": VERSION})
        else:
            body = "hub " + VERSION
        conn.sendall(("HTTP/1.1 200 OK\r\ncontent-length: %d\r\nconnection: close\r\n\r\n%s" % (len(body), body)).encode())
    except Exception:
        pass
    conn.close()
"#;

fn write_hub(path: &Path, version: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, HUB.replace("@VERSION@", version)).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

struct Lane {
    dir: PathBuf,
    install: PathBuf,
    data: PathBuf,
    address: String,
    child: Option<Child>,
}

impl Drop for Lane {
    fn drop(&mut self) {
        if let Some(child) = self.child.as_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
        if let Some(pid) = std::fs::read_to_string(self.data.join("hub.pid")).ok().and_then(|p| p.trim().parse::<i32>().ok()) {
            // SAFETY: the stand-in hub this test started.
            unsafe {
                libc::kill(pid, libc::SIGKILL);
            }
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Lane {
    /// A hub `0.1.0` in place, in `mode`; `healthy`: its version is the
    /// one last seen healthy here.
    fn new(name: &str, mode: &str, healthy: bool) -> Lane {
        let dir = std::env::temp_dir().join(format!("pill-watchdog-durability-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (install, data) = (dir.join("bin"), dir.join("data"));
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(data.join("record.db"), "v1 record").unwrap();
        write_hub(&install.join("pill-hub"), "0.1.0");
        if healthy {
            std::fs::create_dir_all(data.join("upgrade")).unwrap();
            std::fs::write(data.join("upgrade/healthy.json"), r#"{"version":"0.1.0","at":1}"#).unwrap();
        }
        let lane = Lane { dir, install, data, address: String::new(), child: None };
        lane.mode(mode);
        lane
    }

    fn mode(&self, mode: &str) {
        std::fs::write(self.data.join("mode"), mode).unwrap();
    }

    /// A deploy's way: a new `pill-hub` written beside it and renamed over
    /// it (a new file), with no SIGHUP.
    fn put(&self, version: &str) {
        let new = self.install.join("pill-hub.new");
        write_hub(&new, version);
        std::fs::rename(&new, self.install.join("pill-hub")).unwrap();
    }

    fn file(&self, name: &str) -> Value {
        serde_json::from_slice(&std::fs::read(self.data.join(name)).unwrap_or_default()).unwrap_or(Value::Null)
    }

    fn wait_log(&self, what: &str, within: Duration) {
        let deadline = Instant::now() + within;
        while !self.log().contains(what) {
            assert!(Instant::now() < deadline, "never said {what:?} in {within:?}\n{}", self.log());
            std::thread::sleep(Duration::from_millis(25));
        }
    }

    fn starts(&self) -> u64 {
        std::fs::read_to_string(self.data.join("starts")).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(0)
    }

    fn spawn(&mut self, stall_ms: u64, env: &[(&str, &str)]) {
        let log = std::fs::OpenOptions::new().create(true).append(true).open(self.dir.join("watchdog.log")).unwrap();
        let _ = std::fs::remove_file(self.data.join("watchdog.json"));
        let child = Command::new(env!("CARGO_BIN_EXE_pill-watchdog"))
            .arg("--data")
            .arg(&self.data)
            .args(["--clients", "127.0.0.1:0"])
            .env("PILL_WATCHDOG_INSTALL", &self.install)
            .env("PILL_WATCHDOG_STALL_MS", stall_ms.to_string())
            .env("PILL_WATCHDOG_PROBATION_MS", "600")
            .env("PILL_WATCHDOG_MAX_BACKOFF_MS", "1000")
            .env_remove("PILL_HUB_APP")
            .env_remove("PILL_HUB_PLUGINS")
            .env_remove("PILL_WATCHDOG_MAX_CRASHES")
            .envs(env.iter().copied())
            .stdin(Stdio::null())
            .stdout(log.try_clone().unwrap())
            .stderr(log)
            .spawn()
            .unwrap();
        let pid = child.id() as i64;
        self.child = Some(child);
        self.address = String::new();
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let info: Option<Value> = std::fs::read(self.data.join("watchdog.json")).ok().and_then(|b| serde_json::from_slice(&b).ok());
            if let Some(clients) = info.filter(|w| w["pid"].as_i64() == Some(pid)).and_then(|w| w["clients"].as_str().map(str::to_owned)) {
                self.address = clients;
                return;
            }
            if self.child.as_mut().unwrap().try_wait().unwrap().is_some() {
                return;
            }
            assert!(Instant::now() < deadline, "no watchdog.json in 5s\n{}", self.log());
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn running(&mut self) -> bool {
        self.child.as_mut().unwrap().try_wait().unwrap().is_none()
    }

    fn exit(&mut self, within: Duration) -> std::process::ExitStatus {
        let deadline = Instant::now() + within;
        while Instant::now() < deadline {
            if let Some(status) = self.child.as_mut().unwrap().try_wait().unwrap() {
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

    fn get(&self, path: &str) -> Option<(u16, String)> {
        let mut stream = TcpStream::connect_timeout(&self.address.parse().ok()?, Duration::from_secs(2)).ok()?;
        stream.set_read_timeout(Some(Duration::from_secs(3))).ok()?;
        stream.write_all(format!("GET {path} HTTP/1.1\r\nhost: hub\r\nconnection: close\r\n\r\n").as_bytes()).ok()?;
        let mut all = Vec::new();
        let _ = stream.read_to_end(&mut all);
        let text = String::from_utf8_lossy(&all).into_owned();
        let (head, body) = text.split_once("\r\n\r\n")?;
        Some((head.split_whitespace().nth(1)?.parse().ok()?, body.to_owned()))
    }

    /// The first `/healthz` the watchdog answers (503, while it holds) for
    /// which `ok` holds.
    fn holding_until(&self, what: &str, within: Duration, ok: impl Fn(&Value) -> bool) -> Value {
        let deadline = Instant::now() + within;
        while Instant::now() < deadline {
            if let Some((503, body)) = self.get("/healthz") {
                if let Ok(said) = serde_json::from_str::<Value>(&body) {
                    if ok(&said) {
                        return said;
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        panic!("{what}: not on /healthz in {within:?}\n{}", self.log());
    }

    fn wait_for_hub(&self, within: Duration) {
        self.wait_for_hub_version("0.1.0", within);
    }

    fn wait_for_hub_version(&self, version: &str, within: Duration) {
        let want = format!("hub {version}");
        let deadline = Instant::now() + within;
        while Instant::now() < deadline {
            if self.get("/").is_some_and(|(status, body)| status == 200 && body == want) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("the hub was not back in {within:?}\n{}", self.log());
    }

    fn wait_for_starts(&mut self, n: u64, within: Duration) {
        let deadline = Instant::now() + within;
        while self.starts() < n {
            assert!(self.running(), "the watchdog exited after {} starts\n{}", self.starts(), self.log());
            assert!(Instant::now() < deadline, "only {} starts in {within:?}\n{}", self.starts(), self.log());
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.dir.join("watchdog.log")).unwrap_or_default()
    }
}

#[test]
fn a_known_good_hub_that_keeps_crashing_is_never_given_up_on_and_comes_back() {
    let mut lane = Lane::new("knowngood-crash", "crash", true);
    lane.spawn(5_000, &[("PILL_WATCHDOG_MAX_CRASHES", "2")]);
    // Far past the 2 crashes a build never seen healthy is given.
    lane.wait_for_starts(7, Duration::from_secs(40));
    assert!(lane.running(), "{}", lane.log());
    let said = lane.holding_until("a crash loop waiting for its next start", Duration::from_secs(10), |s| s["crash_count"].as_u64().unwrap_or(0) > 2 && s["next_retry_ms"].is_i64());
    assert_eq!((said["ok"].clone(), said["holding"].clone(), said["phase"].clone()), (Value::Bool(false), Value::Bool(true), Value::from("crashed")), "{said}");
    assert_eq!(said["known_good"], true, "{said}");
    assert_eq!(said["last_exit"], "exit 3", "{said}");
    assert_eq!(said["last_phase"], "booting:clients", "{said}");
    assert_eq!(said["last_error"], "it exited (3) before it was healthy", "{said}");
    assert_eq!((said["part"].clone(), said["detail"].clone()), (Value::from("clients"), Value::from("opening the clients' feed")), "{said}");
    let next = said["next_retry_ms"].as_i64().unwrap();
    assert!((0..=1_000).contains(&next), "the wait is capped by PILL_WATCHDOG_MAX_BACKOFF_MS: {said}");
    assert!(said["phase_elapsed_ms"].is_u64(), "{said}");

    // Mended: the next start comes up, and the address is the hub's again.
    lane.mode("good");
    lane.wait_for_hub(Duration::from_secs(10));
    assert!(lane.running(), "{}", lane.log());
    let log = lane.log();
    assert!(!log.contains("giving up"), "{log}");
    assert!(log.contains("it was healthy before (0.1.0), so it keeps being started"), "{log}");
    lane.term();
    assert_eq!(lane.exit(Duration::from_secs(10)).code(), Some(0), "{}", lane.log());
}

#[test]
fn a_known_good_hub_that_keeps_going_silent_is_never_given_up_on_and_says_where_it_stalled() {
    let mut lane = Lane::new("knowngood-stall", "stall", true);
    lane.spawn(1_000, &[("PILL_WATCHDOG_MAX_CRASHES", "1")]);
    lane.wait_for_starts(4, Duration::from_secs(40));
    let said = lane.holding_until("a stall loop", Duration::from_secs(15), |s| {
        s["crash_count"].as_u64().unwrap_or(0) >= 2 && s["last_exit"] == "stalled" && s["last_phase"] == "booting:clients"
    });
    assert_eq!(said["known_good"], true, "{said}");
    assert_eq!(said["last_phase"], "booting:clients", "{said}");
    assert_eq!(said["last_error"], "it said nothing for too long while booting:clients", "{said}");
    assert!(lane.log().contains("it said nothing for too long while booting:clients"), "{}", lane.log());
    lane.mode("good");
    lane.wait_for_hub(Duration::from_secs(10));
    assert!(lane.running() && !lane.log().contains("giving up"), "{}", lane.log());
}

#[test]
fn max_crashes_0_never_gives_up_even_on_a_build_never_seen_healthy() {
    let mut lane = Lane::new("maxcrashes0", "crash", false);
    lane.spawn(5_000, &[("PILL_WATCHDOG_MAX_CRASHES", "0")]);
    // Past the default 5.
    lane.wait_for_starts(7, Duration::from_secs(40));
    let said = lane.holding_until("a crash loop", Duration::from_secs(10), |s| s["crash_count"].as_u64().unwrap_or(0) >= 6);
    assert_eq!(said["known_good"], false, "{said}");
    assert_eq!(said["last_phase"], "booting:clients", "{said}");
    lane.mode("good");
    lane.wait_for_hub(Duration::from_secs(10));
    assert!(lane.running() && !lane.log().contains("giving up"), "{}", lane.log());
}

#[test]
fn a_sighup_in_the_wait_after_a_crash_starts_the_count_again() {
    // Never seen healthy, given up on after 3 stops in a row. Two stops,
    // then a SIGHUP in the 1 s wait before the third start: the count
    // starts again, so it takes 3 more stops (5 starts) to give up, not 1.
    let mut lane = Lane::new("hup-in-backoff", "crash", false);
    lane.spawn(5_000, &[("PILL_WATCHDOG_MAX_CRASHES", "3"), ("PILL_WATCHDOG_MAX_BACKOFF_MS", "10000")]);
    let said = lane.holding_until("the wait after the second stop", Duration::from_secs(15), |s| s["crash_count"] == 2 && s["next_retry_ms"].as_i64().is_some_and(|ms| ms >= 400));
    assert_eq!(said["known_good"], false, "{said}");
    assert_eq!(lane.starts(), 2, "{}", lane.log());
    // SAFETY: a signal to our own child.
    unsafe {
        libc::kill(lane.child.as_ref().unwrap().id() as i32, libc::SIGHUP);
    }
    // The count on /healthz starts again too, and no wait is said.
    let reset = lane.holding_until("the count started again", Duration::from_secs(10), |s| s["crash_count"].as_u64().is_some_and(|n| n < 2));
    assert!(reset["crash_count"] == 0 || reset["crash_count"] == 1, "{reset}");
    assert_eq!(lane.exit(Duration::from_secs(30)).code(), Some(3), "{}", lane.log());
    assert_eq!(lane.starts(), 5, "{}", lane.log());
    assert!(lane.log().contains("the hub stopped 3 times in a row before it was ever healthy"), "{}", lane.log());
}

#[test]
fn a_build_never_seen_healthy_is_still_given_up_on() {
    let mut lane = Lane::new("neverhealthy", "crash", false);
    lane.spawn(5_000, &[("PILL_WATCHDOG_MAX_CRASHES", "2")]);
    assert_eq!(lane.exit(Duration::from_secs(20)).code(), Some(3), "{}", lane.log());
    assert_eq!(lane.starts(), 2, "{}", lane.log());
    assert!(lane.log().contains("giving up"), "{}", lane.log());
}

#[test]
fn a_new_build_on_probation_is_still_put_back_on_its_first_failure() {
    // 0.1.0 was seen healthy; the app puts a 0.2.0 that crashes in its
    // place. Never giving up on known good builds must not reach it, even
    // with MAX_CRASHES=0.
    let mut lane = Lane::new("probation", "crash", true);
    write_hub(&lane.install.join("pill-hub"), "0.2.0");
    lane.spawn(5_000, &[("PILL_WATCHDOG_MAX_CRASHES", "0")]);
    assert_eq!(lane.exit(Duration::from_secs(30)).code(), Some(4), "{}", lane.log());
    assert_eq!(lane.starts(), 1, "it was started again\n{}", lane.log());
    let last: Value = serde_json::from_slice(&std::fs::read(lane.data.join("upgrade/last.json")).unwrap()).unwrap();
    assert_eq!((last["result"].clone(), last["from"].clone(), last["to"].clone()), (Value::from("rolled_back"), Value::from("0.1.0"), Value::from("0.2.0")), "{last}");
}

#[test]
fn a_hub_that_says_it_is_alive_while_it_boots_and_binds_is_never_taken_for_stalled() {
    let mut lane = Lane::new("slowboot", "slowboot", true);
    // Each of booting and binding takes 2.5 s, three times the stall
    // window, saying a beat or tick every 100 ms that names no part.
    lane.spawn(800, &[("BOOT_S", "2.5")]);
    // A known good build says so from its first start, before any stop.
    let first = lane.holding_until("the first boot", Duration::from_secs(10), |s| s["phase"] == "booting");
    assert_eq!((first["known_good"].clone(), first["crash_count"].clone()), (Value::Bool(true), Value::from(0)), "{first}");
    let booting = lane.holding_until("booting past the stall window", Duration::from_secs(10), |s| s["phase"] == "booting" && s["part"] == "clients" && s["phase_elapsed_ms"].as_u64().unwrap_or(0) > 1_200);
    assert_eq!((booting["detail"].clone(), booting["crash_count"].clone(), booting["known_good"].clone()), (Value::from("12000 rows"), Value::from(0), Value::Bool(true)), "{booting}");
    let binding = lane.holding_until("binding past the stall window", Duration::from_secs(10), |s| s["phase"] == "binding" && s["part"] == "nodes" && s["phase_elapsed_ms"].as_u64().unwrap_or(0) > 1_200);
    assert_eq!(binding["detail"], Value::Null, "the detail of another part: {binding}");
    lane.wait_for_hub(Duration::from_secs(10));
    assert_eq!(lane.starts(), 1, "{}", lane.log());
    assert!(!lane.log().contains("said nothing"), "{}", lane.log());
}

#[test]
fn a_build_put_in_place_with_no_reload_in_a_crash_loop_goes_on_probation_and_is_kept_as_healthy_under_its_own_version() {
    // 0.1.0, known good, crashes over and over; a deploy puts a 0.2.0 that
    // comes up in its place and sends no SIGHUP.
    let mut lane = Lane::new("put-midloop-good", "crash", true);
    lane.spawn(5_000, &[("PILL_WATCHDOG_MAX_CRASHES", "2")]);
    lane.wait_for_starts(3, Duration::from_secs(20));
    let said = lane.holding_until("the crash loop", Duration::from_secs(10), |s| s["crash_count"].as_u64().unwrap_or(0) >= 2);
    assert_eq!(said["known_good"], true, "{said}");
    std::fs::write(lane.data.join("mode-0.2.0"), "good").unwrap();
    lane.put("0.2.0");
    lane.wait_for_hub_version("0.2.0", Duration::from_secs(20));
    lane.wait_log("another pill-hub was put in place with no reload", Duration::from_secs(5));
    // Another version: snapshot and probation, as after a reload.
    let deadline = Instant::now() + Duration::from_secs(10);
    while lane.file("upgrade/last.json")["result"] != "done" {
        assert!(Instant::now() < deadline, "the probation never passed\n{}", lane.log());
        std::thread::sleep(Duration::from_millis(25));
    }
    let last = lane.file("upgrade/last.json");
    assert_eq!((last["from"].clone(), last["to"].clone()), (Value::from("0.1.0"), Value::from("0.2.0")), "{last}");
    assert!(lane.data.join("backups/pre-0.2.0/record.db").exists(), "{}", lane.log());
    // Its own version is the one written as healthy, with its file; not
    // the version of the build before it.
    let healthy = lane.file("upgrade/healthy.json");
    assert_eq!(healthy["version"], "0.2.0", "{healthy}\n{}", lane.log());
    assert!(healthy["file"]["ino"].is_u64(), "{healthy}");
    assert!(lane.running() && !lane.log().contains("giving up"), "{}", lane.log());
    lane.term();
    assert_eq!(lane.exit(Duration::from_secs(10)).code(), Some(0), "{}", lane.log());
}

#[test]
fn a_broken_build_put_in_place_with_no_reload_in_a_crash_loop_does_not_inherit_known_good() {
    // 0.1.0, known good, crashes over and over; a deploy puts a 0.2.0 that
    // crashes too. It is not 0.1.0: on probation, put back on its first
    // failure, and the watchdog holds (as after a reload's build) instead
    // of starting it forever as known good.
    let mut lane = Lane::new("put-midloop-broken", "crash", true);
    lane.spawn(5_000, &[("PILL_WATCHDOG_MAX_CRASHES", "2")]);
    lane.wait_for_starts(3, Duration::from_secs(20));
    lane.put("0.2.0");
    lane.wait_log("holding until SIGHUP or SIGTERM", Duration::from_secs(20));
    let said = lane.holding_until("the hold", Duration::from_secs(10), |s| s["phase"] == "rolled_back");
    assert_eq!(said["known_good"], false, "{said}");
    let last = lane.file("upgrade/last.json");
    assert_eq!((last["result"].clone(), last["from"].clone(), last["to"].clone()), (Value::from("rolled_back"), Value::from("0.1.0"), Value::from("0.2.0")), "{last}");
    assert_eq!(lane.file("upgrade/healthy.json")["version"], "0.1.0");
    assert_eq!(lane.file("upgrade/held.json")["version"], "0.2.0", "{}", lane.log());
    let starts = lane.starts();
    std::thread::sleep(Duration::from_millis(1_500));
    assert_eq!(lane.starts(), starts, "it holds; no more starts\n{}", lane.log());
    assert!(lane.running(), "{}", lane.log());
    lane.term();
    assert_eq!(lane.exit(Duration::from_secs(10)).code(), Some(0), "{}", lane.log());
}

#[test]
fn a_build_put_in_place_in_a_crash_loop_whose_self_check_does_not_answer_is_given_up_on() {
    // 0.1.0, known good, crashes; a deploy puts another build in its place
    // whose self-check says nothing (a busy box). Its version is unknown,
    // and it is not taken for 0.1.0: it is given up on after its own 2
    // crashes.
    let mut lane = Lane::new("put-midloop-silent", "crash", true);
    lane.spawn(5_000, &[("PILL_WATCHDOG_MAX_CRASHES", "2")]);
    lane.wait_for_starts(3, Duration::from_secs(20));
    std::fs::write(lane.data.join("selfcheck"), "fail").unwrap();
    lane.put("0.2.0");
    assert_eq!(lane.exit(Duration::from_secs(30)).code(), Some(3), "{}", lane.log());
    let log = lane.log();
    assert!(log.contains("another pill-hub was put in place with no reload"), "{log}");
    assert!(log.contains("the hub stopped 2 times in a row before it was ever healthy"), "{log}");
    assert_eq!(lane.file("upgrade/healthy.json")["version"], "0.1.0");
}

/// The hub moves the file their output goes to aside (`.old`) and opens a
/// fresh one for itself; the watchdog, left on `.old`, follows to the fresh
/// one before it starts the hub again, so the next hub is handed that and
/// not `.old`, which no one moves again.
#[test]
fn a_hub_started_after_it_moved_its_output_aside_is_handed_the_fresh_file() {
    let mut lane = Lane::new("follow", "rotate", true);
    let log = lane.dir.join("watchdog.log");
    std::fs::write(lane.data.join("stderr-path"), log.to_str().unwrap()).unwrap();
    lane.spawn(5000, &[]);
    lane.wait_log("hub start 2", Duration::from_secs(10));
    let old = std::fs::read_to_string(lane.dir.join("watchdog.log.old")).unwrap();
    assert!(old.contains("pill-watchdog: holding") && old.contains("hub start 1"), "{old}");
    assert!(!old.contains("hub start 2"), "the next hub writes to the fresh file, not .old\n{old}");
    let fresh = lane.log();
    assert!(fresh.contains("hub: moved aside") && fresh.contains("was moved aside by the hub; writing to the fresh one"), "{fresh}");
    assert!(lane.running());
}

/// Runs 0.1.0 once until it is healthy, so `healthy.json` names it and its
/// file, and stops the watchdog.
fn seen_healthy(lane: &mut Lane) -> Value {
    lane.spawn(5_000, &[]);
    lane.wait_for_hub(Duration::from_secs(20));
    let deadline = Instant::now() + Duration::from_secs(10);
    while lane.file("upgrade/healthy.json")["version"] != "0.1.0" {
        assert!(Instant::now() < deadline, "no healthy.json\n{}", lane.log());
        std::thread::sleep(Duration::from_millis(25));
    }
    lane.term();
    assert_eq!(lane.exit(Duration::from_secs(10)).code(), Some(0), "{}", lane.log());
    let healthy = lane.file("upgrade/healthy.json");
    assert!(healthy["file"]["ino"].is_u64() && healthy["file"]["size"].is_u64(), "{healthy}");
    healthy
}

#[test]
fn a_known_good_build_whose_self_check_does_not_answer_is_still_known_good_by_its_file() {
    let mut lane = Lane::new("selfcheck-knowngood", "good", false);
    let healthy = seen_healthy(&mut lane);
    // The box is too busy for its self-check, and the same build crashes
    // over and over: still the build seen healthy, never given up on.
    std::fs::write(lane.data.join("selfcheck"), "fail").unwrap();
    lane.mode("crash");
    let before = lane.starts();
    lane.spawn(5_000, &[("PILL_WATCHDOG_MAX_CRASHES", "2")]);
    lane.wait_for_starts(before + 5, Duration::from_secs(30));
    let said = lane.holding_until("the crash loop", Duration::from_secs(10), |s| s["crash_count"].as_u64().unwrap_or(0) > 2);
    assert_eq!(said["known_good"], true, "{said}");
    let log = lane.log();
    assert!(log.contains("it is the build seen healthy (0.1.0)"), "{log}");
    assert!(log.contains("it was healthy before (0.1.0), so it keeps being started"), "{log}");
    assert!(!log.contains("giving up") && !log.contains("replaced"), "no probation and no giving up\n{log}");
    // Mended: it comes back, and healthy.json still names it and its file.
    lane.mode("good");
    lane.wait_for_hub(Duration::from_secs(10));
    let kept = lane.file("upgrade/healthy.json");
    assert_eq!((kept["version"].clone(), kept["file"].clone()), (healthy["version"].clone(), healthy["file"].clone()), "{kept}");
    lane.term();
    assert_eq!(lane.exit(Duration::from_secs(10)).code(), Some(0), "{}", lane.log());
}

#[test]
fn another_file_of_the_same_version_whose_self_check_does_not_answer_is_not_known_good() {
    let mut lane = Lane::new("selfcheck-otherfile", "good", false);
    seen_healthy(&mut lane);
    // The same version string, another file (a rebuild), that crashes and
    // whose self-check says nothing: not the build seen healthy.
    std::fs::write(lane.data.join("selfcheck"), "fail").unwrap();
    lane.mode("crash");
    lane.put("0.1.0");
    let before = lane.starts();
    lane.spawn(5_000, &[("PILL_WATCHDOG_MAX_CRASHES", "2")]);
    assert_eq!(lane.exit(Duration::from_secs(30)).code(), Some(3), "{}", lane.log());
    assert_eq!(lane.starts(), before + 2, "{}", lane.log());
    let log = lane.log();
    assert!(!log.contains("it is the build seen healthy"), "{log}");
    assert!(log.contains("giving up"), "{log}");
}

#[test]
fn a_build_put_in_place_with_no_reload_whose_version_is_learned_at_a_later_start_is_held_not_exit_4() {
    // 0.1.0, known good, crashes over and over; a deploy puts a broken
    // 0.2.0 in its place with no SIGHUP while the box is too busy for its
    // self-check. Its version is unknown at its first start; once the
    // self-check answers it goes on probation as a reload's build, so its
    // failure is put back and held rather than exit 4 into a service
    // manager that would start it, on probation, again and again.
    let mut lane = Lane::new("put-midloop-late-version", "crash", true);
    lane.spawn(5_000, &[("PILL_WATCHDOG_MAX_CRASHES", "5")]);
    lane.wait_for_starts(3, Duration::from_secs(20));
    std::fs::write(lane.data.join("selfcheck"), "fail").unwrap();
    lane.put("0.2.0");
    lane.wait_log("another pill-hub was put in place with no reload", Duration::from_secs(10));
    // 0.2.0 crashed once, its version unknown: not known good.
    let said = lane.holding_until("0.2.0's first stop", Duration::from_secs(15), |s| s["crash_count"].as_u64().unwrap_or(0) >= 1 && s["known_good"] == false);
    assert_eq!(said["last_exit"], "exit 3", "{said}");
    assert!(lane.running(), "{}", lane.log());
    // The self-check answers again.
    std::fs::remove_file(lane.data.join("selfcheck")).unwrap();
    lane.wait_log("the hub's self-check says 0.2.0 now", Duration::from_secs(15));
    lane.wait_log("holding until SIGHUP or SIGTERM", Duration::from_secs(20));
    let said = lane.holding_until("the hold", Duration::from_secs(10), |s| s["phase"] == "rolled_back");
    assert_eq!(said["known_good"], false, "{said}");
    let last = lane.file("upgrade/last.json");
    assert_eq!((last["result"].clone(), last["from"].clone(), last["to"].clone()), (Value::from("rolled_back"), Value::from("0.1.0"), Value::from("0.2.0")), "{last}");
    assert_eq!(lane.file("upgrade/held.json")["version"], "0.2.0", "{}", lane.log());
    assert_eq!(lane.file("upgrade/healthy.json")["version"], "0.1.0");
    let starts = lane.starts();
    std::thread::sleep(Duration::from_millis(1_500));
    assert_eq!(lane.starts(), starts, "it holds; no more starts\n{}", lane.log());
    assert!(lane.running(), "held, not exit 4\n{}", lane.log());
    lane.term();
    assert_eq!(lane.exit(Duration::from_secs(10)).code(), Some(0), "{}", lane.log());
}

#[test]
fn a_known_good_build_whose_self_check_answers_only_at_a_later_start_is_known_good_again() {
    // A healthy.json of an older watchdog (a version, no file) names 0.1.0;
    // 0.1.0's self-check says nothing at the watchdog's start, so its
    // version is unknown and its first stop is not known good. The
    // self-check answers before the second start: it is 0.1.0, known good,
    // and is started for as long as it takes, past MAX_CRASHES.
    let mut lane = Lane::new("selfcheck-late-legacy", "crash", true);
    assert!(lane.file("upgrade/healthy.json")["file"].is_null());
    std::fs::write(lane.data.join("selfcheck"), "fail").unwrap();
    lane.spawn(5_000, &[("PILL_WATCHDOG_MAX_CRASHES", "2")]);
    lane.wait_for_starts(1, Duration::from_secs(20));
    std::fs::remove_file(lane.data.join("selfcheck")).unwrap();
    lane.wait_for_starts(5, Duration::from_secs(30));
    let said = lane.holding_until("the crash loop", Duration::from_secs(10), |s| s["crash_count"].as_u64().unwrap_or(0) > 2);
    assert_eq!(said["known_good"], true, "{said}");
    let log = lane.log();
    assert!(log.contains("the hub's self-check says 0.1.0 now"), "{log}");
    assert!(log.contains("it was healthy before (0.1.0), so it keeps being started"), "{log}");
    assert!(!log.contains("giving up") && !log.contains("replaced"), "no probation and no giving up\n{log}");
    // Mended: it comes back, and healthy.json now names its file too.
    lane.mode("good");
    lane.wait_for_hub(Duration::from_secs(10));
    let deadline = Instant::now() + Duration::from_secs(10);
    while !lane.file("upgrade/healthy.json")["file"]["ino"].is_u64() {
        assert!(Instant::now() < deadline, "healthy.json never named its file\n{}", lane.log());
        std::thread::sleep(Duration::from_millis(25));
    }
    assert_eq!(lane.file("upgrade/healthy.json")["version"], "0.1.0");
    lane.term();
    assert_eq!(lane.exit(Duration::from_secs(10)).code(), Some(0), "{}", lane.log());
}

#[test]
fn a_build_put_in_place_with_no_reload_during_the_last_failing_boot_starts_instead_of_giving_up() {
    // The no-SIGHUP twin of sighup_reload's
    // a_reload_during_the_last_failing_boot_starts_the_new_hub_instead_of_giving_up:
    // 0.1.0, never seen healthy, is given up on after 2 stops; a fixed
    // 0.2.0 put in place during its second boot, with no SIGHUP, is
    // started instead.
    let mut lane = Lane::new("put-lastboot", "slowcrash", false);
    std::fs::write(lane.data.join("mode-0.2.0"), "good").unwrap();
    lane.spawn(5_000, &[("PILL_WATCHDOG_MAX_CRASHES", "2"), ("BOOT_S", "1.5")]);
    lane.wait_for_starts(2, Duration::from_secs(20));
    lane.put("0.2.0");
    lane.wait_for_hub_version("0.2.0", Duration::from_secs(20));
    assert!(lane.running(), "{}", lane.log());
    let log = lane.log();
    assert!(!log.contains("giving up"), "{log}");
    assert!(log.contains("another pill-hub was put in place with no reload"), "{log}");
    let deadline = Instant::now() + Duration::from_secs(10);
    while lane.file("upgrade/healthy.json")["version"] != "0.2.0" {
        assert!(Instant::now() < deadline, "0.2.0 never kept as healthy\n{}", lane.log());
        std::thread::sleep(Duration::from_millis(25));
    }
    lane.term();
    assert_eq!(lane.exit(Duration::from_secs(10)).code(), Some(0), "{}", lane.log());
}
