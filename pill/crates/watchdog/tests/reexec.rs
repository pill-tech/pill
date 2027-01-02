//! The watchdog taking up the `pill-watchdog` a release put in its place,
//! with a stand-in for the hub and the real program, run from the folder it
//! swaps.
//!
//! Shown: once the release's hub is through, the process goes on as the new
//! file with the same process id, the clients' address never refusing, the
//! lock still held and the hub not started again; that process then sees
//! its hub's crash, reload, next update and stop as one that started it. A
//! new program that fails its self-check, does not answer or takes another
//! hand-off is never run; one that ends up running another file than the one
//! in place is not run again; a release rolled back puts the old
//! `pill-watchdog` back unrun; and a stop or a reload asked while the new
//! program starts is neither lost nor ends it with its hub left behind.
#![cfg(unix)]

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::Value;

/// Longer than a hub is healthy before a new program is looked for, and its
/// self-check.
const LOOKED: Duration = Duration::from_millis(4_500);
const SOON: Duration = Duration::from_secs(30);

const HUB: &str = r#"#!/usr/bin/env python3
import json, os, select, signal, socket, sys, time
VERSION = "@VERSION@"
MODE = "@MODE@"
if len(sys.argv) > 1 and sys.argv[1] == "self-check":
    print(json.dumps({"ok": True, "version": VERSION})); sys.exit(0)
if len(sys.argv) > 1 and sys.argv[1] == "gateway":
    sys.exit(0)
signal.signal(signal.SIGHUP, lambda *_: os._exit(75))
signal.signal(signal.SIGTERM, lambda *_: os._exit(0))
data = os.environ["PILL_HUB_DATA"]
pipe = os.fdopen(int(os.environ["PILL_HUB_STATUS_FD"]), "w", buffering=1)
def say(**k):
    pipe.write(json.dumps(k) + "\n"); pipe.flush()
listener = socket.socket(fileno=int(os.environ["PILL_HUB_CLIENTS_FD"]))
open(os.path.join(data, "hub.env"), "w").write("\n".join(os.environ))
say(phase="booting", part="record")
if MODE == "crash":
    sys.exit(3)
say(phase="healthy")
ask = os.path.join(data, "ask-swap")
last = 0
while True:
    if time.time() - last > 0.3:
        say(phase="healthy", kind="beat"); last = time.time()
    if os.path.exists(ask):
        to = open(ask).read(); os.remove(ask)
        os.makedirs(os.path.join(data, "upgrade"), exist_ok=True)
        staged = os.path.join(os.environ["INSTALL"], ".staging-" + to)
        json.dump({"version": to, "from": VERSION, "staged": staged}, open(os.path.join(data, "upgrade", "request.json"), "w"))
        say(phase="updating", to=to)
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
        body = json.dumps({"ok": True, "phase": "healthy", "version": VERSION, "pid": os.getpid()})
        conn.sendall(("HTTP/1.1 200 OK\r\ncontent-length: %d\r\nconnection: close\r\n\r\n%s" % (len(body), body)).encode())
    except Exception:
        pass
    conn.close()
"#;

/// A file to run, put in place whole.
fn write_program(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn inode(path: &Path) -> u64 {
    std::fs::metadata(path).unwrap().ino()
}

fn signal(pid: i32, signal: i32) {
    // SAFETY: a signal to a process this test started.
    assert_eq!(unsafe { libc::kill(pid, signal) }, 0, "{pid}");
}

/// Whether a process is there (a zombie too).
fn there(pid: i32) -> bool {
    // SAFETY: signal 0 only asks.
    unsafe { libc::kill(pid, 0) == 0 }
}

fn until<T>(what: &str, log: impl Fn() -> String, mut look: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + SOON;
    loop {
        if let Some(seen) = look() {
            return seen;
        }
        assert!(Instant::now() < deadline, "{what}: not seen in {SOON:?}\n{}", log());
        std::thread::sleep(Duration::from_millis(20));
    }
}

struct Lane {
    dir: PathBuf,
    install: PathBuf,
    data: PathBuf,
    address: SocketAddr,
    watchdog: Child,
    /// Asks the clients' address without a break, and answers what refused.
    asking: Option<Asking>,
}

/// Set to end it, and how often it asked and what refused it.
type Asking = (Arc<AtomicBool>, std::thread::JoinHandle<(u32, Vec<String>)>);

impl Drop for Lane {
    fn drop(&mut self) {
        let hub = self.hub();
        let _ = self.watchdog.kill();
        let _ = self.watchdog.wait();
        if let Some((_, pid)) = hub {
            // SAFETY: the stand-in hub this test started.
            unsafe {
                libc::kill(pid, libc::SIGKILL);
            }
        }
        if let Some((over, asking)) = self.asking.take() {
            over.store(true, Ordering::SeqCst);
            let _ = asking.join();
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Lane {
    /// Hub `0.1.0` run by the watchdog in its folder, and `0.2.0` staged,
    /// its hub in `mode`.
    fn start(name: &str, mode: &str) -> Lane {
        let dir = std::env::temp_dir().join(format!("pill-watchdog-reexec-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (install, data) = (dir.join("bin"), dir.join("data"));
        std::fs::create_dir_all(&data).unwrap();
        std::fs::create_dir_all(&install).unwrap();
        std::fs::write(data.join("record.db"), "v1 record").unwrap();
        write_program(&install.join("pill-hub"), &HUB.replace("@VERSION@", "0.1.0").replace("@MODE@", "good"));
        std::fs::copy(env!("CARGO_BIN_EXE_pill-watchdog"), install.join("pill-watchdog")).unwrap();
        let log = std::fs::File::create(dir.join("watchdog.log")).unwrap();
        let mut command = Command::new(install.join("pill-watchdog"));
        command
            .arg("--data")
            .arg(&data)
            .args(["--clients", "127.0.0.1:0"])
            .env("PILL_WATCHDOG_INSTALL", &install)
            .env("PILL_WATCHDOG_PROBATION_MS", "300")
            .env("PILL_WATCHDOG_SELF_CHECK_MS", "1000")
            .env("INSTALL", &install)
            .env_remove("PILL_HUB_APP")
            .env_remove("PILL_HUB_PLUGINS")
            .stdin(Stdio::null())
            .stdout(log.try_clone().unwrap())
            .stderr(log);
        // Another test starting a program just as this one was written holds
        // it open for a moment.
        let deadline = Instant::now() + Duration::from_secs(5);
        let watchdog = loop {
            match command.spawn() {
                Ok(child) => break child,
                Err(err) if err.raw_os_error() == Some(libc::ETXTBSY) && Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
                Err(err) => panic!("{err}"),
            }
        };
        let mut lane = Lane { dir, install, data, address: ([127, 0, 0, 1], 0).into(), watchdog, asking: None };
        lane.stage("0.2.0", mode);
        lane.address = until("watchdog.json", || lane.log(), || lane.info()["clients"].as_str().and_then(|at| at.parse().ok()));
        lane.up("0.1.0");
        let (over, address) = (Arc::new(AtomicBool::new(false)), lane.address);
        let told = over.clone();
        let asking = std::thread::spawn(move || {
            let (mut asked, mut refused) = (0, Vec::new());
            while !told.load(Ordering::SeqCst) {
                match TcpStream::connect(address) {
                    Ok(mut stream) => {
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                        let _ = stream.write_all(b"GET / HTTP/1.1\r\nhost: hub\r\nconnection: close\r\n\r\n");
                        let _ = stream.read_to_end(&mut Vec::new());
                    }
                    Err(err) => refused.push(err.to_string()),
                }
                asked += 1;
                std::thread::sleep(Duration::from_millis(2));
            }
            (asked, refused)
        });
        lane.asking = Some((over, asking));
        lane
    }

    fn staged(&self, version: &str) -> PathBuf {
        self.install.join(format!(".staging-{version}"))
    }

    fn stage(&self, version: &str, mode: &str) {
        write_program(&self.staged(version).join("pill-hub"), &HUB.replace("@VERSION@", version).replace("@MODE@", mode));
    }

    /// The release's own `pill-watchdog`: the real one, as another file.
    fn stage_real(&self, version: &str) -> u64 {
        let to = self.staged(version).join("pill-watchdog");
        std::fs::copy(env!("CARGO_BIN_EXE_pill-watchdog"), &to).unwrap();
        inode(&to)
    }

    /// The release's own `pill-watchdog`: a script that notes each call in
    /// `calls`, `check` for a self-check and `run` for the rest, and then
    /// does as given.
    fn stage_script(&self, version: &str, check: &str, run: &str) -> u64 {
        let calls = self.dir.join("calls");
        let text = format!(
            "#!/bin/sh\nif [ \"$1\" = --self-check ]; then echo check >> '{calls}'; {check}\nfi\necho run >> '{calls}'\n{run}\n",
            calls = calls.display()
        );
        let to = self.staged(version).join("pill-watchdog");
        write_program(&to, &text);
        inode(&to)
    }

    fn calls(&self) -> String {
        std::fs::read_to_string(self.dir.join("calls")).unwrap_or_default().replace('\n', " ")
    }

    fn swap(&self, to: &str) {
        // Whole as the hub finds it.
        std::fs::write(self.data.join("ask"), to).unwrap();
        std::fs::rename(self.data.join("ask"), self.data.join("ask-swap")).unwrap();
    }

    fn pid(&self) -> i32 {
        self.watchdog.id() as i32
    }

    fn json(&self, name: &str) -> Value {
        std::fs::read(self.data.join(name)).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
    }

    fn info(&self) -> Value {
        self.json("watchdog.json")
    }

    /// The hub that answers: its version and process id.
    fn hub(&self) -> Option<(String, i32)> {
        let mut stream = TcpStream::connect(self.address).ok()?;
        stream.set_read_timeout(Some(Duration::from_secs(3))).ok()?;
        stream.write_all(b"GET / HTTP/1.1\r\nhost: hub\r\nconnection: close\r\n\r\n").ok()?;
        let mut all = String::new();
        stream.read_to_string(&mut all).ok()?;
        let said: Value = serde_json::from_str(all.split_once("\r\n\r\n")?.1).ok()?;
        Some((said["version"].as_str()?.to_owned(), said["pid"].as_i64()? as i32))
    }

    fn up(&self, version: &str) -> i32 {
        self.up_after(version, 0)
    }

    /// The process id of the hub `version`, once one other than `before`
    /// answers.
    fn up_after(&self, version: &str, before: i32) -> i32 {
        until(&format!("hub {version}"), || self.log(), || self.hub().filter(|(is, pid)| is == version && *pid != before).map(|(_, pid)| pid))
    }

    /// Waits for `execs` programs run in the first one's place.
    fn taken_up(&self, execs: u64) -> Value {
        until(&format!("{execs} taken up"), || self.log(), || Some(self.info()).filter(|info| info["execs"] == execs))
    }

    fn said(&self, what: &str) {
        until(what, || self.log(), || self.log().contains(what).then_some(()));
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.dir.join("watchdog.log")).unwrap_or_default()
    }

    /// The same process, and the clients' address never refused anyone.
    fn held_all_along(&mut self) {
        assert!(self.watchdog.try_wait().unwrap().is_none(), "the watchdog runs\n{}", self.log());
        assert_eq!(self.info()["pid"], self.pid(), "{}", self.log());
        let (over, asking) = self.asking.take().unwrap();
        over.store(true, Ordering::SeqCst);
        let (asked, refused) = asking.join().unwrap();
        assert!(asked > 50, "asked {asked} times");
        assert!(refused.is_empty(), "{refused:?}\n{}", self.log());
    }

    /// Ends as on SIGTERM: with 0, and the hub gone.
    fn ends(&mut self, hub: i32) {
        let status = until("the watchdog's end", || std::fs::read_to_string(self.dir.join("watchdog.log")).unwrap_or_default(), || self.watchdog.try_wait().unwrap());
        assert_eq!(status.code(), Some(0), "{status}\n{}", self.log());
        assert!(!there(hub), "the hub was stopped\n{}", self.log());
        assert!(!self.data.join("watchdog.json").exists());
    }
}

const TAKES_IT: &str = r#"echo '{"ok":true,"handoff":1}'; exit 0"#;
/// Goes on as the watchdog the release replaced.
const RUNS_THE_OLD_ONE: &str = r#"exec "$INSTALL/pill-watchdog.prev" "$@""#;

#[test]
fn a_new_watchdog_goes_on_as_the_same_process_with_the_address_the_lock_and_the_hub() {
    let mut lane = Lane::start("taken-up", "good");
    let before = lane.info();
    assert_eq!(before["execs"], 0, "{before}");
    let new = lane.stage_real("0.2.0");
    lane.swap("0.2.0");
    let hub = lane.up("0.2.0");
    let after = lane.taken_up(1);
    assert_eq!(after["pid"], before["pid"]);
    assert_eq!(after["clients"], before["clients"]);
    assert!(after["at"].as_i64() > before["at"].as_i64(), "{before} {after}");
    assert!(after["features"].as_array().is_some_and(|features| !features.is_empty()), "{after}");
    assert_ne!(after["program"], before["program"]);
    assert_eq!(inode(&lane.install.join("pill-watchdog")), new);
    #[cfg(target_os = "linux")]
    assert_eq!(inode(Path::new(&format!("/proc/{}/exe", lane.pid()))), new, "it runs the new file");
    lane.said("this is the new pill-watchdog; the hub 0.2.0 runs on");
    assert_eq!(lane.hub(), Some(("0.2.0".into(), hub)), "not started again");
    assert_eq!(lane.json("upgrade/last.json")["result"], "done");

    // The lock went with it.
    let second = Command::new(env!("CARGO_BIN_EXE_pill-watchdog")).arg("--data").arg(&lane.data).args(["--clients", "127.0.0.1:0"]).output().unwrap();
    assert_eq!(second.status.code(), Some(1), "{second:?}");
    assert_eq!(lane.info()["pid"], lane.pid(), "the second one wrote nothing");

    // A crash of the hub it took over is seen, and the next one started with
    // nothing of the hand-off.
    signal(hub, libc::SIGKILL);
    let hub = lane.up_after("0.2.0", hub);
    assert!(!std::fs::read_to_string(lane.data.join("hub.env")).unwrap().contains("HANDOFF"));
    #[cfg(target_os = "linux")]
    for fd in std::fs::read_dir(format!("/proc/{hub}/fd")).unwrap() {
        let to = std::fs::read_link(fd.unwrap().path()).unwrap_or_default();
        assert!(!to.ends_with("watchdog.lock"), "the hub has the lock open");
    }
    // A reload too.
    signal(lane.pid(), libc::SIGHUP);
    let hub = lane.up_after("0.2.0", hub);
    // Nothing new in place: nothing run.
    std::thread::sleep(LOOKED);
    assert_eq!(lane.info()["execs"], 1, "{}", lane.log());
    assert_eq!(lane.hub().unwrap().1, hub);

    // The next release's as well, and a stop reaches the hub taken over.
    lane.stage("0.3.0", "good");
    lane.stage_real("0.3.0");
    lane.swap("0.3.0");
    let hub = lane.up("0.3.0");
    lane.taken_up(2);
    lane.held_all_along();
    signal(lane.pid(), libc::SIGTERM);
    lane.ends(hub);
}

/// A release whose `pill-watchdog` is not fit to run is run by the old one.
fn never_run(name: &str, check: &str, why: &str) {
    let mut lane = Lane::start(name, "good");
    lane.stage_script("0.2.0", check, "exit 9");
    let program = lane.info()["program"].clone();
    lane.swap("0.2.0");
    let hub = lane.up("0.2.0");
    lane.said(why);
    lane.said("this one runs on");
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(lane.calls(), "check ", "asked once, never run\n{}", lane.log());
    let info = lane.info();
    assert_eq!((&info["execs"], &info["program"]), (&0.into(), &program));
    assert_eq!(lane.hub(), Some(("0.2.0".into(), hub)), "the hub runs on");
    lane.held_all_along();
    signal(lane.pid(), libc::SIGTERM);
    lane.ends(hub);
}

#[test]
fn a_new_watchdog_that_fails_its_self_check_is_never_run() {
    never_run("fails", "exit 1", "its self-check failed");
}

#[test]
fn a_new_watchdog_that_does_not_answer_is_never_run() {
    never_run("silent", "exec sleep 60", "its self-check did not answer in 1s");
}

#[test]
fn a_new_watchdog_that_takes_another_hand_off_is_never_run() {
    never_run("other-form", r#"echo '{"ok":true,"handoff":99}'; exit 0"#, "it takes a hand-off of form 99");
}

#[test]
fn a_program_run_once_is_not_run_again_whatever_it_became() {
    let mut lane = Lane::start("loop", "good");
    // What runs in the end is not the file in place, for good.
    lane.stage_script("0.2.0", TAKES_IT, RUNS_THE_OLD_ONE);
    lane.swap("0.2.0");
    let hub = lane.up("0.2.0");
    lane.taken_up(1);
    assert_eq!(lane.hub().unwrap().1, hub);
    std::thread::sleep(LOOKED);
    assert_eq!(lane.calls(), "check run ", "{}", lane.log());
    // Nor once a hub it started itself is through.
    signal(lane.pid(), libc::SIGHUP);
    let hub = lane.up_after("0.2.0", hub);
    std::thread::sleep(LOOKED);
    assert_eq!(lane.calls(), "check run ", "{}", lane.log());
    assert_eq!(lane.info()["execs"], 1);
    lane.held_all_along();
    signal(lane.pid(), libc::SIGTERM);
    lane.ends(hub);
}

#[test]
fn a_release_rolled_back_puts_the_old_watchdog_back_and_its_own_is_never_run() {
    let mut lane = Lane::start("rolled-back", "crash");
    let old = inode(&lane.install.join("pill-watchdog"));
    let new = lane.stage_script("0.2.0", TAKES_IT, "exit 9");
    assert_ne!(old, new);
    let before = lane.up("0.1.0");
    lane.swap("0.2.0");
    let last = until("the rollback", || lane.log(), || Some(lane.json("upgrade/last.json")).filter(|last| last["result"].is_string()));
    assert_eq!(last["result"], "rolled_back", "{last}\n{}", lane.log());
    let hub = lane.up_after("0.1.0", before);
    assert_eq!(inode(&lane.install.join("pill-watchdog")), old);
    std::thread::sleep(LOOKED);
    assert_eq!(lane.calls(), "", "{}", lane.log());
    assert_eq!(lane.info()["execs"], 0);
    assert_eq!(lane.hub().unwrap().1, hub);
    lane.held_all_along();
    signal(lane.pid(), libc::SIGTERM);
    lane.ends(hub);
}

/// [`RUNS_THE_OLD_ONE`] after a moment. Not with the shell's `sleep`: a
/// shell that waited for a child lets every signal through again, and no
/// `pill-watchdog` is one.
const STARTS_SLOWLY: &str = r#"exec python3 -c 'import os, sys, time; time.sleep(1); os.execv(sys.argv[1], sys.argv[1:])' "$INSTALL/pill-watchdog.prev" "$@""#;

/// A new program that takes a moment to start, and has started.
fn starting(name: &str) -> (Lane, i32) {
    let lane = Lane::start(name, "good");
    lane.stage_script("0.2.0", TAKES_IT, STARTS_SLOWLY);
    lane.swap("0.2.0");
    let hub = lane.up("0.2.0");
    until("the new program", || lane.log(), || lane.calls().contains("run").then_some(()));
    assert_eq!(lane.info()["execs"], 0, "it has no handler yet\n{}", lane.log());
    (lane, hub)
}

#[test]
fn a_stop_asked_while_the_new_watchdog_starts_stops_the_hub_too() {
    let (mut lane, hub) = starting("stop");
    signal(lane.pid(), libc::SIGTERM);
    lane.ends(hub);
}

#[test]
fn a_reload_asked_while_the_new_watchdog_starts_is_done_by_it() {
    let (mut lane, hub) = starting("reload");
    signal(lane.pid(), libc::SIGHUP);
    lane.taken_up(1);
    lane.up_after("0.2.0", hub);
    lane.held_all_along();
}
