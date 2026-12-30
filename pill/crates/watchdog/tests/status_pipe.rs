//! The hub's status pipe held open by something the hub started, which lives
//! on after it: the watchdog goes by the hub's own end, never the pipe's. A
//! stop (SIGTERM, or the app that started it gone) ends it at once, its lock
//! and `watchdog.json` let go; a hub that crashed is started again; and what a
//! hub says right before it ends is still heard.

// A stand-in hub handed its status pipe as a descriptor
// (`PILL_HUB_STATUS_FD`) and run as a script: Unix's.
#![cfg(unix)]

use std::io::{Read, Write};
use std::net::TcpStream;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// Starts a sleeper that inherits the pipe, and then, by its mode, waits for
/// a signal (which ends it at once) or says a last line and exits 3.
const HUB: &str = r#"#!/usr/bin/env python3
import json, os, signal, subprocess, sys
if len(sys.argv) > 1 and sys.argv[1] == "self-check":
    print(json.dumps({"ok": True, "version": "0.1.0"})); sys.exit(0)
if len(sys.argv) > 1 and sys.argv[1] == "gateway":
    sys.exit(0)
fd = int(os.environ["PILL_HUB_STATUS_FD"])
os.write(fd, b'{"phase":"booting"}\n')
if "@SLEEPER@" == "yes":
    sleeper = subprocess.Popen(["sleep", "60"], pass_fds=[fd])
    with open(os.path.join(os.environ["PILL_HUB_DATA"], "sleepers"), "a") as f:
        f.write("%d\n" % sleeper.pid)
if "@MODE@" == "waits":
    signal.pause()
os.write(fd, b'{"phase":"binding","part":"last-words"}\n')
os._exit(3)
"#;

struct Lane {
    dir: PathBuf,
    data: PathBuf,
    child: Child,
}

impl Drop for Lane {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        for pid in self.sleepers() {
            // SAFETY: a sleeper this test's hub started, which lives longer
            // than the test.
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
    fn start(name: &str, mode: &str, sleeper: bool, parent: Option<u32>) -> Lane {
        let dir = std::env::temp_dir().join(format!("pill-watchdog-pipe-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (install, data) = (dir.join("bin"), dir.join("data"));
        std::fs::create_dir_all(&install).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        let hub = install.join("pill-hub");
        std::fs::write(&hub, HUB.replace("@MODE@", mode).replace("@SLEEPER@", if sleeper { "yes" } else { "no" })).unwrap();
        std::fs::set_permissions(&hub, std::fs::Permissions::from_mode(0o755)).unwrap();
        let log = std::fs::File::create(dir.join("watchdog.log")).unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_pill-watchdog"));
        command.arg("--data").arg(&data).args(["--clients", "127.0.0.1:0"]);
        if let Some(pid) = parent {
            command.args(["--parent-pid", &pid.to_string()]);
        }
        let child = command
            .env("PILL_WATCHDOG_INSTALL", &install)
            .env("PILL_WATCHDOG_MAX_CRASHES", "0")
            .env_remove("PILL_HUB_APP")
            .env_remove("PILL_HUB_PLUGINS")
            .stdin(Stdio::null())
            .stdout(log.try_clone().unwrap())
            .stderr(log)
            .spawn()
            .unwrap();
        Lane { dir, data, child }
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.dir.join("watchdog.log")).unwrap_or_default()
    }

    fn sleepers(&self) -> Vec<i32> {
        std::fs::read_to_string(self.data.join("sleepers")).unwrap_or_default().split_inclusive('\n').filter_map(|line| line.strip_suffix('\n')?.parse().ok()).collect()
    }

    fn until<T>(&self, what: &str, mut answer: impl FnMut(&Lane) -> Option<T>) -> T {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            if let Some(answer) = answer(self) {
                return answer;
            }
            assert!(Instant::now() < deadline, "{what}\n{}", self.log());
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Told to stop just now: it ends well within the sleeper's minute, with
    /// nothing of it left in the way of the next one.
    fn stops(&mut self) {
        let began = Instant::now();
        let status = loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                break status;
            }
            assert!(began.elapsed() < Duration::from_secs(2), "still there after {:?}\n{}", began.elapsed(), self.log());
            std::thread::sleep(Duration::from_millis(10));
        };
        assert_eq!(status.code(), Some(0), "{}", self.log());
        let sleepers = self.sleepers();
        // SAFETY: signal 0 only asks whether the process is there.
        assert!(!sleepers.is_empty() && sleepers.iter().all(|pid| unsafe { libc::kill(*pid, 0) } == 0), "the pipe was held all the while: {sleepers:?}");
        assert!(!self.data.join("watchdog.json").exists());
        let lock = std::fs::File::open(self.data.join("watchdog.lock")).unwrap();
        lock.try_lock().expect("the lock is let go");
    }
}

fn last_phase(data: &Path) -> Option<String> {
    let said: serde_json::Value = serde_json::from_slice(&std::fs::read(data.join("watchdog.json")).ok()?).ok()?;
    let mut stream = TcpStream::connect(said["clients"].as_str()?).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    stream.write_all(b"GET /healthz HTTP/1.1\r\nhost: hub\r\nconnection: close\r\n\r\n").ok()?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer).ok()?;
    let health: serde_json::Value = serde_json::from_str(answer.split_once("\r\n\r\n")?.1).ok()?;
    health["last_phase"].as_str().map(str::to_owned)
}

#[test]
fn a_stop_does_not_wait_for_what_the_hub_left_running() {
    let mut lane = Lane::start("term", "waits", true, None);
    lane.until("no hub", |lane| (!lane.sleepers().is_empty()).then_some(()));
    // SAFETY: a signal to our own child.
    unsafe {
        libc::kill(lane.child.id() as i32, libc::SIGTERM);
    }
    lane.stops();
}

#[test]
fn nor_does_the_end_of_the_app_that_started_it() {
    let mut app = Command::new("sleep").arg("60").spawn().unwrap();
    let mut lane = Lane::start("parent", "waits", true, Some(app.id()));
    lane.until("no hub", |lane| (!lane.sleepers().is_empty()).then_some(()));
    app.kill().unwrap();
    app.wait().unwrap();
    lane.stops();
}

#[test]
fn a_crashed_hub_is_started_again_and_its_last_words_are_heard() {
    for sleeper in [false, true] {
        let lane = Lane::start(&format!("crash-{sleeper}"), "crashes", sleeper, None);
        let heard = lane.until("no crash said", |lane| last_phase(&lane.data));
        assert_eq!(heard, "binding:last-words", "sleeper {sleeper}\n{}", lane.log());
        if sleeper {
            lane.until("not started again", |lane| (lane.sleepers().len() > 1).then_some(()));
        }
    }
}
