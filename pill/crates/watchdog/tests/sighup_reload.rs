//! SIGHUP to the watchdog reloads the hub and leaves the watchdog (and the
//! service it is the main process of) running. The stand-in hub does what
//! `pill-hub run` does with signals: SIGHUP is its default (it dies of it)
//! until it is up, then it drains, answering `/healthz` 503 while it does,
//! and exits 75; SIGTERM stops it. Like pill-hub it can say `healthy` a
//! little before it handles SIGHUP.
//!
//! Shown: a healthy hub is passed SIGHUP once and the `pill-hub` now on
//! disk starts, on probation after a snapshot when it is a new version,
//! with its version kept as the healthy one; a reload asked while the hub
//! starts waits until it is healthy and handles SIGHUP; a second SIGHUP
//! while it drains is the next start, never a second signal; a drain that
//! hangs is killed after the grace; a reload asked while the watchdog
//! waits out a crash backoff, or during the last boot before it gives up,
//! starts the hub at once; a reload on probation is not rolled back, even
//! when it lands as the probation is judged, but a reloaded hub that then
//! fails its probation is; exit 75 before healthy is a failure; a reload
//! into a broken new version puts the databases back and holds, gateway
//! up, until the next SIGHUP, which starts the build put back (or, with the
//! same broken build still there, runs it on probation once more and holds
//! again), and SIGTERM ends the hold with exit 0; a watchdog started again
//! while that broken build is still on disk holds too, with no probation,
//! while one started with another build on disk (another version, or a
//! fixed file of the same one) runs it as usual; a reload
//! into another build during a start's probation that then fails holds as
//! well; only the newest 3 snapshots are kept; a hub that crashes while it drains still
//! makes way for the build on disk; a SIGHUP the watchdog was started
//! ignoring stays ignored; SIGTERM still stops both, exit 0.

// A stand-in hub handed the clients' socket and status pipe as descriptors
// (`PILL_HUB_CLIENTS_FD`, `PILL_HUB_STATUS_FD`) and run as a script: Unix's.
#![cfg(unix)]

use std::io::{Read, Write};
use std::net::TcpStream;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const HUB: &str = r#"#!/usr/bin/env python3
import json, os, select, signal, socket, sys, time
VERSION = "@VERSION@"
MODE = "@MODE@"
BOOT_S = float("@BOOT_S@")
LATE_S = float("@LATE_S@")
DRAIN_S = float("@DRAIN_S@")
if len(sys.argv) > 1 and sys.argv[1] == "self-check":
    print(json.dumps({"ok": True, "version": VERSION})); sys.exit(0)
if len(sys.argv) > 1 and sys.argv[1] == "gateway":
    sys.exit(0)
data = os.environ["PILL_HUB_DATA"]
pid = os.getpid()
open(os.path.join(data, "hub.pid"), "w").write(str(pid))
with open(os.path.join(data, "hubs"), "a") as f:
    f.write("%d %s\n" % (pid, VERSION))
pipe = os.fdopen(int(os.environ["PILL_HUB_STATUS_FD"]), "w", buffering=1)
def say(**k):
    pipe.write(json.dumps(k) + "\n"); pipe.flush()
listener = socket.socket(fileno=int(os.environ["PILL_HUB_CLIENTS_FD"]))
say(phase="booting")
started = time.time()
while time.time() - started < BOOT_S:
    say(phase="booting", kind="tick"); time.sleep(0.1)
if MODE in ("crash", "crashlost"):
    open(os.path.join(data, "record.db"), "w").write("half-migrated by " + VERSION)
    if MODE == "crashlost":
        os.remove(os.path.join(data, "backups", "pre-" + VERSION, "record.db"))
    sys.exit(3)
if MODE == "exit75boot":
    sys.exit(75)
hups = [0]
def on_hup(signum, frame):
    hups[0] += 1
    open(os.path.join(data, "hups-%d" % pid), "w").write(str(hups[0]))
def serve(draining):
    try:
        ready, _, _ = select.select([listener], [], [], 0.05)
    except InterruptedError:
        return
    if not ready:
        return
    try:
        conn, _ = listener.accept()
    except (BlockingIOError, InterruptedError):
        return
    conn.setblocking(True); conn.settimeout(2)
    try:
        head = conn.recv(4096).decode(errors="replace")
        path = head.split(" ")[1] if " " in head else "/"
        if path.startswith("/healthz"):
            ok = not draining and MODE != "unhealthy"
            body = json.dumps({"ok": ok, "phase": "draining" if draining else "healthy", "version": VERSION})
            status = "200 OK" if ok else "503 Service Unavailable"
        else:
            body = ("draining " if draining else "hub ") + VERSION; status = "200 OK"
        conn.sendall(("HTTP/1.1 %s\r\ncontent-length: %d\r\nconnection: close\r\n\r\n%s" % (status, len(body), body)).encode())
    except Exception:
        pass
    conn.close()
say(phase="binding")
if LATE_S <= 0:
    signal.signal(signal.SIGHUP, on_hup)
say(phase="healthy")
if LATE_S > 0:
    # As pill-hub: it says healthy, then installs its handler.
    time.sleep(LATE_S)
    signal.signal(signal.SIGHUP, on_hup)
last = 0
while True:
    if hups[0]:
        say(phase="draining")
        if MODE == "crashdrain":
            sys.exit(3)
        drained = time.time(); beat = 0
        while MODE == "hang" or time.time() - drained < DRAIN_S:
            if time.time() - beat > 0.3:
                say(phase="draining", kind="beat"); beat = time.time()
            serve(True)
        sys.exit(75)
    if time.time() - last > 0.3:
        say(phase="healthy", kind="beat"); last = time.time()
    serve(False)
"#;

/// How a stand-in hub behaves.
#[derive(Clone, Copy)]
struct Hub<'a> {
    version: &'a str,
    /// `good`, `crash` (after its boot), `crashlost` (the same, the record's
    /// snapshot gone with it), `exit75boot`, `unhealthy`
    /// (`/healthz` 503), `hang` (never finishes draining), `crashdrain`
    /// (exits 3 once it starts draining).
    mode: &'a str,
    boot_s: f64,
    /// How long after saying `healthy` it handles SIGHUP.
    late_s: f64,
    drain_s: f64,
}

impl<'a> Hub<'a> {
    fn good(version: &'a str) -> Hub<'a> {
        Hub { version, mode: "good", boot_s: 0.0, late_s: 0.0, drain_s: 0.3 }
    }

    fn mode(self, mode: &'a str) -> Hub<'a> {
        Hub { mode, ..self }
    }

    fn boot(self, boot_s: f64) -> Hub<'a> {
        Hub { boot_s, ..self }
    }
}

/// Puts a stand-in hub in place in one rename, as a deploy does.
fn write_hub(path: &Path, hub: Hub) {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).unwrap();
    }
    let text = HUB
        .replace("@VERSION@", hub.version)
        .replace("@MODE@", hub.mode)
        .replace("@BOOT_S@", &hub.boot_s.to_string())
        .replace("@LATE_S@", &hub.late_s.to_string())
        .replace("@DRAIN_S@", &hub.drain_s.to_string());
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, text).unwrap();
    std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::rename(&tmp, path).unwrap();
}

struct Lane {
    dir: PathBuf,
    install: PathBuf,
    data: PathBuf,
    /// The clients' address the watchdog bound (port 0: the system's
    /// pick), read from its `watchdog.json` once it is up.
    address: String,
    child: Option<Child>,
}

impl Drop for Lane {
    fn drop(&mut self) {
        if let Some(child) = self.child.as_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
        // Only the hub running now: the others were reaped, and their
        // process ids may be another's by now.
        if let Some(pid) = self.hub_pid() {
            // SAFETY: the stand-in hub this test started.
            unsafe {
                libc::kill(pid, libc::SIGKILL);
            }
        }
        // A failed test's folder is kept, with the watchdog's log.
        if !std::thread::panicking() {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }
}

impl Lane {
    fn new(name: &str, hub: Hub) -> Lane {
        let dir = std::env::temp_dir().join(format!("pill-watchdog-hup-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (install, data) = (dir.join("bin"), dir.join("data"));
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(data.join("record.db"), "v1 record").unwrap();
        write_hub(&install.join("pill-hub"), hub);
        Lane { dir, install, data, address: String::new(), child: None }
    }

    /// `0.0.9` was the last hub seen healthy here: the one in place runs on
    /// probation, after a snapshot.
    fn last_healthy(&self, version: &str) {
        std::fs::create_dir_all(self.data.join("upgrade")).unwrap();
        std::fs::write(self.data.join("upgrade/healthy.json"), format!(r#"{{"version":"{version}","at":0}}"#)).unwrap();
    }

    fn spawn(&mut self, envs: &[(&str, &str)]) {
        self.spawn_with(envs, false);
    }

    fn spawn_with(&mut self, envs: &[(&str, &str)], hup_ignored: bool) {
        let log = std::fs::OpenOptions::new().create(true).append(true).open(self.dir.join("watchdog.log")).unwrap();
        // A port picked here and let go could be taken by another test's
        // watchdog before this one binds it: the watchdog binds port 0 and
        // says the address it got.
        let _ = std::fs::remove_file(self.data.join("watchdog.json"));
        let mut command = Command::new(env!("CARGO_BIN_EXE_pill-watchdog"));
        command
            .arg("--data")
            .arg(&self.data)
            .args(["--clients", "127.0.0.1:0"])
            .env("PILL_WATCHDOG_INSTALL", &self.install)
            .env("PILL_WATCHDOG_STALL_MS", "10000")
            .env("PILL_WATCHDOG_PROBATION_MS", "600")
            .env_remove("PILL_HUB_APP")
            .env_remove("PILL_HUB_PLUGINS")
            .stdin(Stdio::null())
            .stdout(log.try_clone().unwrap())
            .stderr(log);
        for (key, value) in envs {
            command.env(key, value);
        }
        if hup_ignored {
            // As `nohup` starts it.
            // SAFETY: only signal(), async-signal-safe, between fork and exec.
            unsafe {
                command.pre_exec(|| {
                    libc::signal(libc::SIGHUP, libc::SIG_IGN);
                    Ok(())
                });
            }
        }
        self.child = Some(command.spawn().unwrap());
        let pid = self.child.as_ref().unwrap().id() as i64;
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(clients) = self.json("watchdog.json").filter(|w| w["pid"].as_i64() == Some(pid)).and_then(|w| w["clients"].as_str().map(str::to_owned)) {
                self.address = clients;
                return;
            }
            assert!(Instant::now() < deadline, "no watchdog.json in 5s\n{}", self.log());
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn put(&self, hub: Hub) {
        write_hub(&self.install.join("pill-hub"), hub);
    }

    fn signal(&self, signal: libc::c_int) {
        // SAFETY: a signal to our own child.
        unsafe {
            libc::kill(self.child.as_ref().unwrap().id() as i32, signal);
        }
    }

    fn alive(&mut self) -> bool {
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

    fn stop(&mut self) {
        self.signal(libc::SIGTERM);
        let status = self.exit(Duration::from_secs(20));
        assert_eq!(status.code(), Some(0), "{}", self.log());
    }

    fn hub_pid(&self) -> Option<i32> {
        std::fs::read_to_string(self.data.join("hub.pid")).ok()?.trim().parse().ok()
    }

    /// Every hub started, in order: its process and version.
    fn hubs(&self) -> Vec<(i32, String)> {
        std::fs::read_to_string(self.data.join("hubs"))
            .unwrap_or_default()
            .lines()
            .filter_map(|l| l.split_once(' ').and_then(|(pid, v)| Some((pid.parse().ok()?, v.to_owned()))))
            .collect()
    }

    fn versions(&self) -> Vec<String> {
        self.hubs().into_iter().map(|(_, v)| v).collect()
    }

    fn wait_hubs(&self, count: usize, within: Duration) {
        let deadline = Instant::now() + within;
        while self.hubs().len() < count {
            assert!(Instant::now() < deadline, "{count} hubs not started in {within:?}: {:?}\n{}", self.hubs(), self.log());
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// How many SIGHUPs a hub was passed once it handled them.
    fn hups(&self, pid: i32) -> u32 {
        std::fs::read_to_string(self.data.join(format!("hups-{pid}"))).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(0)
    }

    fn get(&self, path: &str) -> Option<(u16, String)> {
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

    fn wait_log(&self, what: &str, within: Duration) {
        let deadline = Instant::now() + within;
        while Instant::now() < deadline {
            if self.log().contains(what) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("the log never said {what:?} in {within:?}\n{}", self.log());
    }

    fn json(&self, name: &str) -> Option<serde_json::Value> {
        std::fs::read(self.data.join(name)).ok().and_then(|b| serde_json::from_slice(&b).ok())
    }

    /// `upgrade/last.json` once its result is `result`.
    fn last(&self, result: &str) -> serde_json::Value {
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            if let Some(last) = self.json("upgrade/last.json").filter(|l| l["result"] == result) {
                return last;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("last.json never said {result}: {:?}\n{}", self.json("upgrade/last.json"), self.log());
    }

    fn healthy_version(&self, want: &str) -> String {
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut seen = String::new();
        while Instant::now() < deadline {
            if let Some(v) = self.json("upgrade/healthy.json") {
                seen = v["version"].as_str().unwrap_or_default().to_owned();
                if seen == want {
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        seen
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.dir.join("watchdog.log")).unwrap_or_default()
    }

    /// How many `backups/failed-*` the rollbacks kept.
    fn failed(&self) -> usize {
        std::fs::read_dir(self.data.join("backups")).map(|d| d.flatten().filter(|e| e.file_name().to_string_lossy().starts_with("failed-")).count()).unwrap_or(0)
    }

    /// How many times the log says `what`.
    fn said(&self, what: &str) -> usize {
        self.log().matches(what).count()
    }

    /// The address answers `/healthz` 503, phase `rolled_back`, and its
    /// page says the update was rolled back.
    fn assert_holding(&self) {
        let (status, body) = self.get("/healthz").expect("the address answers");
        assert_eq!(status, 503, "{body}");
        assert!(body.contains("\"phase\":\"rolled_back\""), "{body}\n{}", self.log());
        let (status, page) = self.get("/").expect("the address answers");
        assert_eq!(status, 503);
        assert!(page.contains("<h1>Update rolled back</h1>") && !page.contains("restarting"), "{page}");
    }

    /// Runs 0.1.0 healthy, then reloads into 0.2.0, which half-migrates the
    /// record and crashes: rolled back, and holding.
    fn hold_on_a_broken_reload(&mut self) {
        self.spawn(&[]);
        self.wait_for("the first hub", Duration::from_secs(20), |b| b == "hub 0.1.0");
        assert_eq!(self.healthy_version("0.1.0"), "0.1.0");
        self.put(Hub::good("0.2.0").mode("crash"));
        self.signal(libc::SIGHUP);
        self.last("rolled_back");
        self.wait_log("holding until SIGHUP or SIGTERM", Duration::from_secs(10));
        assert_eq!(self.failed(), 1, "{}", self.log());
        self.assert_holding();
    }
}

#[test]
fn sighup_reloads_a_healthy_hub_with_the_binary_now_on_disk_and_the_watchdog_stays() {
    let mut lane = Lane::new("reload", Hub::good("0.1.0"));
    lane.spawn(&[]);
    lane.wait_for("the first hub", Duration::from_secs(20), |b| b == "hub 0.1.0");
    assert_eq!(lane.healthy_version("0.1.0"), "0.1.0");
    let first = lane.hubs()[0].0;
    // A deploy puts a new pill-hub in place, then asks for a reload.
    lane.put(Hub::good("0.2.0"));
    lane.signal(libc::SIGHUP);
    lane.wait_for("the new hub", Duration::from_secs(20), |b| b == "hub 0.2.0");
    assert!(lane.alive(), "the watchdog stays up through a reload\n{}", lane.log());
    let hubs = lane.hubs();
    assert_eq!(hubs.len(), 2, "one new hub: {hubs:?}\n{}", lane.log());
    assert_ne!(hubs[1].0, first);
    assert_eq!(lane.hups(first), 1, "the old hub was passed SIGHUP once\n{}", lane.log());
    // A new version: its databases copied first, and on probation.
    let last = lane.last("done");
    assert_eq!((last["from"].as_str(), last["to"].as_str()), (Some("0.1.0"), Some("0.2.0")), "{last}");
    assert_eq!(std::fs::read_to_string(lane.data.join("backups/pre-0.2.0/record.db")).unwrap(), "v1 record");
    // The version kept as healthy is the new one, not the one before.
    assert_eq!(lane.healthy_version("0.2.0"), "0.2.0", "{}", lane.log());
    assert!(!lane.log().contains("the hub stopped ("), "a reload is not a crash\n{}", lane.log());

    // A second reload works the same.
    lane.put(Hub::good("0.3.0"));
    lane.signal(libc::SIGHUP);
    lane.wait_for("the third hub", Duration::from_secs(20), |b| b == "hub 0.3.0");
    assert!(lane.alive());
    assert_eq!(lane.healthy_version("0.3.0"), "0.3.0");

    // The same version again: no snapshot, no probation.
    lane.signal(libc::SIGHUP);
    lane.wait_hubs(4, Duration::from_secs(20));
    lane.wait_for("the same hub again", Duration::from_secs(20), |b| b == "hub 0.3.0");
    assert_eq!(lane.last("done")["to"], "0.3.0");
    assert!(!lane.data.join("upgrade/pending.json").exists());

    // SIGTERM still stops both, with exit 0.
    let last = lane.hub_pid().unwrap();
    lane.stop();
    // SAFETY: signal 0 only asks whether the process is there.
    assert!(unsafe { libc::kill(last, 0) } != 0, "the hub stopped with the watchdog");
}

#[test]
fn a_reload_asked_while_the_hub_starts_waits_until_it_is_healthy() {
    // The hub boots for 2 s with no SIGHUP handler yet: passed one then,
    // it would die of it.
    let mut lane = Lane::new("boot", Hub::good("0.1.0").boot(2.0));
    lane.spawn(&[]);
    lane.wait_hubs(1, Duration::from_secs(10));
    let first = lane.hubs()[0].0;
    lane.put(Hub::good("0.2.0"));
    std::thread::sleep(Duration::from_millis(300));
    lane.signal(libc::SIGHUP);
    lane.wait_log("it is passed on once the hub is healthy", Duration::from_secs(5));
    lane.wait_for("the reloaded hub", Duration::from_secs(20), |b| b == "hub 0.2.0");
    assert!(lane.alive());
    let log = lane.log();
    assert!(!log.contains("signal 1"), "the booting hub was not killed by SIGHUP\n{log}");
    assert!(!log.contains("the hub stopped ("), "no crash\n{log}");
    assert_eq!(lane.hups(first), 1, "passed once it was healthy\n{log}");
    assert_eq!(lane.hubs().len(), 2, "{:?}\n{log}", lane.hubs());
    lane.stop();
}

#[test]
fn a_hub_that_says_healthy_before_it_handles_sighup_is_not_killed_by_a_reload() {
    // As pill-hub: `healthy`, then 200 ms until its handler is in place. A
    // reload asked during its boot waits for the settle.
    let mut lane = Lane::new("late", Hub { late_s: 0.2, ..Hub::good("0.1.0").boot(1.0) });
    lane.spawn(&[]);
    lane.wait_hubs(1, Duration::from_secs(10));
    let first = lane.hubs()[0].0;
    lane.put(Hub::good("0.2.0"));
    lane.signal(libc::SIGHUP);
    lane.wait_for("the reloaded hub", Duration::from_secs(20), |b| b == "hub 0.2.0");
    let log = lane.log();
    assert!(!log.contains("signal 1"), "killed before it handled SIGHUP\n{log}");
    assert_eq!(lane.hups(first), 1, "{log}");
    assert_eq!(lane.versions(), ["0.1.0", "0.2.0"], "{log}");
    lane.stop();
}

#[test]
fn a_second_sighup_while_the_hub_drains_is_the_next_start() {
    let mut lane = Lane::new("again", Hub { drain_s: 1.5, ..Hub::good("0.1.0") });
    lane.spawn(&[]);
    lane.wait_for("the first hub", Duration::from_secs(20), |b| b == "hub 0.1.0");
    let first = lane.hubs()[0].0;
    lane.put(Hub::good("0.2.0"));
    lane.signal(libc::SIGHUP);
    let deadline = Instant::now() + Duration::from_secs(10);
    while lane.hups(first) == 0 {
        assert!(Instant::now() < deadline, "the reload was never passed on\n{}", lane.log());
        std::thread::sleep(Duration::from_millis(20));
    }
    // While it drains, another release lands and another reload is asked.
    lane.put(Hub::good("0.3.0"));
    lane.signal(libc::SIGHUP);
    lane.wait_for("the latest hub", Duration::from_secs(20), |b| b == "hub 0.3.0");
    lane.wait_log("reload asked again while the hub drains", Duration::from_secs(5));
    assert_eq!(lane.hups(first), 1, "the draining hub got no second SIGHUP\n{}", lane.log());
    assert_eq!(lane.last("done")["to"], "0.3.0");
    // That start was the second reload: no third hub.
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(lane.versions(), ["0.1.0", "0.3.0"], "{}", lane.log());
    lane.stop();
}

#[test]
fn a_reload_drain_that_hangs_is_killed_after_the_grace() {
    let mut lane = Lane::new("hang", Hub::good("0.1.0").mode("hang"));
    lane.spawn(&[("PILL_WATCHDOG_STOP_GRACE_MS", "1000")]);
    lane.wait_for("the first hub", Duration::from_secs(20), |b| b == "hub 0.1.0");
    lane.put(Hub::good("0.2.0"));
    lane.signal(libc::SIGHUP);
    lane.wait_log("did not finish draining for the reload", Duration::from_secs(10));
    lane.wait_for("the new hub", Duration::from_secs(20), |b| b == "hub 0.2.0");
    assert!(lane.alive());
    assert_eq!(lane.last("done")["to"], "0.2.0");
    assert!(!lane.log().contains("the hub stopped ("), "a reload is not a crash\n{}", lane.log());
    lane.stop();
}

#[test]
fn sighup_in_a_crash_backoff_starts_the_hub_at_once() {
    let mut lane = Lane::new("backoff", Hub::good("0.1.0").mode("crash"));
    lane.spawn(&[("PILL_WATCHDOG_MAX_CRASHES", "100")]);
    // Crashes 1..5 wait 0.5, 1, 2, 4 s; the fifth waits 8 s.
    lane.wait_log("starting it again in 8s", Duration::from_secs(30));
    // A good hub put in place, and a reload asked: it starts now, not in
    // what is left of the 8 s.
    lane.put(Hub::good("0.2.0"));
    let asked = Instant::now();
    lane.signal(libc::SIGHUP);
    lane.wait_for("the good hub", Duration::from_secs(20), |b| b == "hub 0.2.0");
    let took = asked.elapsed();
    assert!(took < Duration::from_secs(4), "started {took:?} after the reload\n{}", lane.log());
    assert!(lane.alive(), "{}", lane.log());
    assert_eq!(lane.healthy_version("0.2.0"), "0.2.0", "{}", lane.log());
    // No stale reload left: the good hub is not restarted again.
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(lane.versions().iter().filter(|v| *v == "0.2.0").count(), 1, "{:?}", lane.hubs());
    lane.stop();
}

#[test]
fn a_reload_during_the_last_failing_boot_starts_the_new_hub_instead_of_giving_up() {
    // Two crashes before ever healthy is giving up; a fixed hub and a
    // reload during the second boot start it instead.
    let mut lane = Lane::new("giveup", Hub::good("0.1.0").mode("crash").boot(1.5));
    lane.spawn(&[("PILL_WATCHDOG_MAX_CRASHES", "2")]);
    lane.wait_hubs(2, Duration::from_secs(20));
    lane.put(Hub::good("0.2.0"));
    lane.signal(libc::SIGHUP);
    lane.wait_for("the fixed hub", Duration::from_secs(20), |b| b == "hub 0.2.0");
    assert!(lane.alive(), "{}", lane.log());
    assert!(!lane.log().contains("giving up"), "{}", lane.log());
    lane.stop();
}

#[test]
fn a_reload_on_probation_is_not_rolled_back() {
    // 0.0.9 was the last healthy hub here; 0.1.0 was put in place by
    // someone else, so it runs on probation (5 s).
    let mut lane = Lane::new("probation", Hub::good("0.1.0"));
    lane.last_healthy("0.0.9");
    lane.spawn(&[("PILL_WATCHDOG_PROBATION_MS", "5000")]);
    lane.wait_for("the hub on probation", Duration::from_secs(20), |b| b == "hub 0.1.0");
    assert!(lane.data.join("upgrade/pending.json").exists(), "on probation\n{}", lane.log());
    lane.signal(libc::SIGHUP);
    lane.wait_log("reloaded on probation", Duration::from_secs(10));
    lane.wait_hubs(2, Duration::from_secs(20));
    lane.wait_for("the reloaded hub", Duration::from_secs(20), |b| b == "hub 0.1.0");
    assert!(lane.alive(), "{}", lane.log());
    // Its probation runs again, and passes.
    let last = lane.last("done");
    assert_eq!(last["to"], "0.1.0");
    assert_eq!(lane.healthy_version("0.1.0"), "0.1.0");
    assert_eq!(std::fs::read_to_string(lane.data.join("record.db")).unwrap(), "v1 record");
    lane.stop();
}

#[test]
fn a_reload_passed_as_the_probation_is_judged_is_not_rolled_back() {
    // Probation 0: the first pass that sees `healthy` judges it, and the
    // reload asked during boot is passed on in that same pass. The hub
    // answers `/healthz` 503 at once while it drains.
    let mut lane = Lane::new("same-pass", Hub::good("0.1.0").boot(1.5));
    lane.last_healthy("0.0.9");
    lane.spawn(&[("PILL_WATCHDOG_PROBATION_MS", "0"), ("PILL_WATCHDOG_RELOAD_SETTLE_MS", "0"), ("PILL_WATCHDOG_RELOAD_GRACE_MS", "0")]);
    lane.wait_hubs(1, Duration::from_secs(10));
    lane.signal(libc::SIGHUP);
    lane.wait_log("reloaded on probation", Duration::from_secs(10));
    let last = lane.last("done");
    assert_eq!(last["to"], "0.1.0");
    assert!(lane.alive(), "{}", lane.log());
    assert!(!lane.log().contains("did not come up"), "{}", lane.log());
    lane.stop();
}

#[test]
fn a_reload_into_another_build_on_a_start_probation_that_fails_holds_instead_of_exit_4() {
    // 0.1.0 runs on the probation of a start (put in place by someone
    // else), and is reloaded into 0.1.1, whose /healthz fails: a reload's
    // build, so the watchdog holds rather than exit 4 into a restart loop.
    let mut lane = Lane::new("probation-fails", Hub::good("0.1.0"));
    lane.last_healthy("0.0.9");
    lane.spawn(&[("PILL_WATCHDOG_PROBATION_MS", "3000")]);
    lane.wait_for("the hub on probation", Duration::from_secs(20), |b| b == "hub 0.1.0");
    lane.put(Hub::good("0.1.1").mode("unhealthy"));
    lane.signal(libc::SIGHUP);
    lane.wait_log("reloaded on probation", Duration::from_secs(10));
    let last = lane.last("rolled_back");
    assert_eq!((last["from"].as_str(), last["to"].as_str()), (Some("0.0.9"), Some("0.1.1")), "{last}");
    lane.wait_log("holding until SIGHUP or SIGTERM", Duration::from_secs(10));
    std::thread::sleep(Duration::from_millis(1000));
    assert!(lane.alive(), "no exit 4\n{}", lane.log());
    lane.assert_holding();
    assert_eq!(lane.versions(), ["0.1.0", "0.1.1"], "{}", lane.log());
    assert_eq!(lane.failed(), 1, "{}", lane.log());
    lane.stop();
}

#[test]
fn exit_75_before_healthy_on_probation_is_rolled_back() {
    let mut lane = Lane::new("exit75", Hub::good("0.1.0").mode("exit75boot").boot(0.3));
    lane.last_healthy("0.0.9");
    lane.spawn(&[]);
    let status = lane.exit(Duration::from_secs(30));
    assert_eq!(status.code(), Some(4), "{}", lane.log());
    let last = lane.last("rolled_back");
    assert_eq!(last["to"], "0.1.0", "{last}");
    assert!(!lane.log().contains("reloaded on probation"), "{}", lane.log());
}

#[test]
fn a_reload_into_a_broken_new_version_puts_the_databases_back_and_holds_until_the_next_reload() {
    let mut lane = Lane::new("broken", Hub::good("0.1.0"));
    lane.spawn(&[]);
    lane.wait_for("the first hub", Duration::from_secs(20), |b| b == "hub 0.1.0");
    assert_eq!(lane.healthy_version("0.1.0"), "0.1.0");
    // 0.2.0 half-migrates the record and crashes.
    lane.put(Hub::good("0.2.0").mode("crash"));
    lane.signal(libc::SIGHUP);
    let last = lane.last("rolled_back");
    assert_eq!((last["from"].as_str(), last["to"].as_str()), (Some("0.1.0"), Some("0.2.0")), "{last}");
    lane.wait_log("0.2.0 did not come up; databases put back; holding until SIGHUP or SIGTERM", Duration::from_secs(10));
    assert_eq!(std::fs::read_to_string(lane.data.join("backups/pre-0.2.0/record.db")).unwrap(), "v1 record");
    assert_eq!(std::fs::read_to_string(lane.data.join("record.db")).unwrap(), "v1 record", "{}", lane.log());
    // It holds: no exit 4, no new hub, no second rollback; the address
    // answers the holding page.
    std::thread::sleep(Duration::from_millis(1500));
    assert!(lane.alive(), "no exit 4 into a restart loop\n{}", lane.log());
    assert_eq!(lane.versions(), ["0.1.0", "0.2.0"], "{}", lane.log());
    let failed = std::fs::read_dir(lane.data.join("backups")).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("failed-")).count();
    assert_eq!(failed, 1, "{}", lane.log());
    let (status, body) = lane.get("/healthz").expect("the address answers");
    assert_eq!(status, 503);
    assert!(body.contains("\"rolled_back\""), "{body}");
    // The old build put back, and a reload: it runs again, same watchdog.
    lane.put(Hub::good("0.1.0"));
    lane.signal(libc::SIGHUP);
    lane.wait_for("the old hub again", Duration::from_secs(20), |b| b == "hub 0.1.0");
    assert!(lane.alive());
    assert_eq!(lane.versions(), ["0.1.0", "0.2.0", "0.1.0"], "{}", lane.log());
    assert!(!lane.data.join("upgrade/pending.json").exists(), "the last healthy build needs no probation");
    assert_eq!(std::fs::read_to_string(lane.data.join("record.db")).unwrap(), "v1 record");
    lane.stop();
}

/// The databases could not be put back: it holds all the same, and its log
/// never says they were.
#[test]
fn a_hold_whose_databases_did_not_go_back_says_so() {
    let mut lane = Lane::new("broken-lost", Hub::good("0.1.0"));
    lane.spawn(&[]);
    lane.wait_for("the first hub", Duration::from_secs(20), |b| b == "hub 0.1.0");
    assert_eq!(lane.healthy_version("0.1.0"), "0.1.0");
    lane.put(Hub::good("0.2.0").mode("crashlost"));
    lane.signal(libc::SIGHUP);
    let last = lane.last("rolled_back");
    assert!(last["problems"][0].as_str().is_some_and(|p| p.starts_with("the databases: ")), "the premise: {last}");
    lane.wait_log("holding until SIGHUP or SIGTERM", Duration::from_secs(10));
    assert!(lane.log().contains("0.2.0 did not come up; not every database was put back: the snapshot's record.db: "), "{}", lane.log());
    assert!(!lane.log().contains("databases put back"), "{}", lane.log());
    lane.assert_holding();
    lane.stop();
}

#[test]
fn sighup_while_holding_with_the_same_broken_build_runs_it_once_more_and_holds_again() {
    let mut lane = Lane::new("hold-again", Hub::good("0.1.0"));
    lane.hold_on_a_broken_reload();
    // Nothing put in place: the same broken build. One more probation, one
    // more rollback, and it holds again; no loop.
    lane.signal(libc::SIGHUP);
    lane.wait_hubs(3, Duration::from_secs(20));
    let deadline = Instant::now() + Duration::from_secs(20);
    while lane.said("holding until SIGHUP or SIGTERM") < 2 {
        assert!(Instant::now() < deadline, "it never held again\n{}", lane.log());
        std::thread::sleep(Duration::from_millis(50));
    }
    std::thread::sleep(Duration::from_millis(1500));
    assert!(lane.alive(), "{}", lane.log());
    assert_eq!(lane.versions(), ["0.1.0", "0.2.0", "0.2.0"], "{}", lane.log());
    assert_eq!(lane.failed(), 2, "{}", lane.log());
    assert_eq!(std::fs::read_to_string(lane.data.join("record.db")).unwrap(), "v1 record", "{}", lane.log());
    assert!(!lane.data.join("upgrade/pending.json").exists());
    lane.assert_holding();
    lane.stop();
}

#[test]
fn sigterm_while_holding_stops_the_watchdog_with_exit_0() {
    let mut lane = Lane::new("hold-term", Hub::good("0.1.0"));
    lane.hold_on_a_broken_reload();
    lane.signal(libc::SIGTERM);
    let status = lane.exit(Duration::from_secs(10));
    assert_eq!(status.code(), Some(0), "{}", lane.log());
    assert_eq!(lane.versions(), ["0.1.0", "0.2.0"], "no hub started for the stop\n{}", lane.log());
    assert!(!lane.data.join("watchdog.json").exists(), "{}", lane.log());
    assert_eq!(lane.failed(), 1);
}

#[test]
fn a_watchdog_started_again_with_the_rolled_back_build_still_on_disk_holds_instead_of_exit_4() {
    let mut lane = Lane::new("hold-restart", Hub::good("0.1.0"));
    lane.hold_on_a_broken_reload();
    assert!(lane.data.join("upgrade/held.json").exists(), "{}", lane.log());
    // The service restarts (or the box reboots) while it holds, with the
    // broken 0.2.0 still in place.
    lane.stop();
    lane.spawn(&[]);
    lane.wait_log("did not come up after a reload and is still in place", Duration::from_secs(10));
    std::thread::sleep(Duration::from_millis(1500));
    assert!(lane.alive(), "no exit 4 into a restart loop\n{}", lane.log());
    assert_eq!(lane.versions(), ["0.1.0", "0.2.0"], "no probation of the same build again\n{}", lane.log());
    assert_eq!(lane.failed(), 1, "no second copy of the databases\n{}", lane.log());
    assert!(!lane.data.join("upgrade/pending.json").exists());
    lane.assert_holding();
    // The good build put back, and a reload: it runs, with no probation,
    // and the marker goes.
    lane.put(Hub::good("0.1.0"));
    lane.signal(libc::SIGHUP);
    lane.wait_for("the old hub again", Duration::from_secs(20), |b| b == "hub 0.1.0");
    assert_eq!(lane.versions(), ["0.1.0", "0.2.0", "0.1.0"], "{}", lane.log());
    assert!(!lane.data.join("upgrade/pending.json").exists());
    let deadline = Instant::now() + Duration::from_secs(10);
    while lane.data.join("upgrade/held.json").exists() {
        assert!(Instant::now() < deadline, "held.json stayed\n{}", lane.log());
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(std::fs::read_to_string(lane.data.join("record.db")).unwrap(), "v1 record");
    assert_eq!(lane.failed(), 1);
    lane.stop();
}

#[test]
fn a_watchdog_started_again_with_another_build_on_disk_runs_it_on_probation() {
    let mut lane = Lane::new("hold-other", Hub::good("0.1.0"));
    lane.hold_on_a_broken_reload();
    lane.stop();
    // A fixed 0.2.1 put in place while the watchdog was down: not the
    // build that was rolled back, so a start's probation, and it passes.
    lane.put(Hub::good("0.2.1"));
    lane.spawn(&[]);
    lane.wait_for("the fixed hub", Duration::from_secs(20), |b| b == "hub 0.2.1");
    let last = lane.last("done");
    assert_eq!((last["from"].as_str(), last["to"].as_str()), (Some("0.1.0"), Some("0.2.1")), "{last}");
    assert_eq!(lane.healthy_version("0.2.1"), "0.2.1", "{}", lane.log());
    assert!(!lane.data.join("upgrade/held.json").exists(), "{}", lane.log());
    assert!(!lane.log().contains("is still in place"), "{}", lane.log());
    lane.stop();
}

#[test]
fn a_watchdog_started_again_with_a_fixed_build_of_the_same_version_runs_it_on_probation() {
    let mut lane = Lane::new("hold-same-version", Hub::good("0.1.0"));
    lane.hold_on_a_broken_reload();
    lane.stop();
    // A fixed 0.2.0, the same version as the broken one, put in place while
    // the watchdog was down: another file, so not the build rolled back. A
    // start's probation, and it passes.
    lane.put(Hub::good("0.2.0"));
    lane.spawn(&[]);
    lane.wait_for("the fixed hub", Duration::from_secs(20), |b| b == "hub 0.2.0");
    let last = lane.last("done");
    assert_eq!((last["from"].as_str(), last["to"].as_str()), (Some("0.1.0"), Some("0.2.0")), "{last}");
    assert_eq!(lane.healthy_version("0.2.0"), "0.2.0", "{}", lane.log());
    assert!(!lane.data.join("upgrade/held.json").exists(), "{}", lane.log());
    assert!(!lane.log().contains("is still in place"), "{}", lane.log());
    assert_eq!(lane.versions(), ["0.1.0", "0.2.0", "0.2.0"], "{}", lane.log());
    lane.stop();
}

#[test]
fn reloads_into_new_builds_keep_only_the_newest_3_snapshots() {
    let mut lane = Lane::new("prune", Hub::good("0.1.0"));
    lane.spawn(&[]);
    lane.wait_for("the first hub", Duration::from_secs(20), |b| b == "hub 0.1.0");
    for version in ["0.2.0", "0.3.0", "0.4.0", "0.5.0"] {
        lane.put(Hub::good(version));
        lane.signal(libc::SIGHUP);
        let want = format!("hub {version}");
        lane.wait_for(version, Duration::from_secs(20), |b| b == want);
        let deadline = Instant::now() + Duration::from_secs(20);
        while lane.json("upgrade/last.json").is_none_or(|l| l["to"] != version || l["result"] != "done") {
            assert!(Instant::now() < deadline, "{version} never passed\n{}", lane.log());
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    let mut snapshots: Vec<String> = std::fs::read_dir(lane.data.join("backups"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("pre-"))
        .collect();
    snapshots.sort();
    assert_eq!(snapshots, ["pre-0.3.0", "pre-0.4.0", "pre-0.5.0"], "{}", lane.log());
    lane.stop();
}

/// Four old snapshots, more than are kept whatever room the disk has, and a
/// warm one left behind: a watchdog starting with no update under way deletes
/// the oldest and the warm one, and one holding after a rollback leaves them
/// all.
#[test]
fn a_watchdog_starting_prunes_old_backups_unless_it_holds() {
    let old = [".pre-0.0.9.warm", "pre-0.0.1", "pre-0.0.2", "pre-0.0.3", "pre-0.0.4"];
    let fill = |lane: &Lane| {
        for (at, name) in old.iter().enumerate() {
            let dir = lane.data.join("backups").join(name);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("snapshot.json"), serde_json::json!({ "files": [], "at": at + 1 }).to_string()).unwrap();
        }
    };
    let there = |lane: &Lane| old.map(|name| lane.data.join("backups").join(name).exists());

    let mut lane = Lane::new("start-prune", Hub::good("0.1.0"));
    lane.spawn(&[]);
    lane.wait_for("the first hub", Duration::from_secs(20), |b| b == "hub 0.1.0");
    assert_eq!(lane.healthy_version("0.1.0"), "0.1.0");
    lane.stop();
    fill(&lane);
    lane.spawn(&[]);
    let deadline = Instant::now() + Duration::from_secs(20);
    while there(&lane) != [false, false, true, true, true] {
        assert!(Instant::now() < deadline, "{:?}\n{}", there(&lane), lane.log());
        std::thread::sleep(Duration::from_millis(50));
    }
    lane.wait_for("the same hub", Duration::from_secs(20), |b| b == "hub 0.1.0");
    lane.stop();

    let mut lane = Lane::new("start-prune-held", Hub::good("0.1.0"));
    lane.hold_on_a_broken_reload();
    lane.stop();
    fill(&lane);
    lane.spawn(&[]);
    lane.wait_log("did not come up after a reload and is still in place", Duration::from_secs(10));
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(there(&lane), [true; 5], "{}", lane.log());
    lane.stop();
}

#[test]
fn a_hub_that_crashes_while_it_drains_for_a_reload_makes_way_for_the_build_on_disk() {
    let mut lane = Lane::new("crashdrain", Hub::good("0.1.0").mode("crashdrain"));
    lane.spawn(&[]);
    lane.wait_for("the first hub", Duration::from_secs(20), |b| b == "hub 0.1.0");
    assert_eq!(lane.healthy_version("0.1.0"), "0.1.0");
    lane.put(Hub::good("0.2.0"));
    lane.signal(libc::SIGHUP);
    lane.wait_for("the new hub", Duration::from_secs(20), |b| b == "hub 0.2.0");
    // A crash, not a reload: but the version is read again, and the new
    // build goes through its snapshot and probation.
    assert!(lane.log().contains("the hub stopped (it exited (3))"), "{}", lane.log());
    assert!(lane.log().contains("starting 0.2.0 for the reload"), "{}", lane.log());
    let last = lane.last("done");
    assert_eq!(last["to"], "0.2.0", "{last}");
    assert_eq!(lane.healthy_version("0.2.0"), "0.2.0", "{}", lane.log());
    lane.stop();
}

#[test]
fn a_sighup_the_watchdog_was_started_ignoring_stays_ignored() {
    let mut lane = Lane::new("nohup", Hub::good("0.1.0"));
    lane.spawn_with(&[], true);
    lane.wait_for("the hub", Duration::from_secs(20), |b| b == "hub 0.1.0");
    lane.wait_log("started with SIGHUP ignored", Duration::from_secs(5));
    lane.signal(libc::SIGHUP);
    std::thread::sleep(Duration::from_millis(1500));
    assert!(lane.alive(), "{}", lane.log());
    assert_eq!(lane.hubs().len(), 1, "no reload\n{}", lane.log());
    lane.stop();
}
