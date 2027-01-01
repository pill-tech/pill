//! A node started by a hub on its own machine, tied to that hub by its
//! standard input (`run --exit-with-parent`), stops when the hub is gone,
//! however it went. One started without the tie runs on, as a node started
//! by hand or by a service manager always has.
//!
//! The hub is played by this test binary run again as a process of its own
//! ([`stand_in_parent`]): it starts the node the way `pill-hub`'s `local`
//! does (a pipe for standard input, held and never written to, and a process
//! group of the node's own), says the node's pid, and waits to be killed.

// Unix only: process groups, signals and exec.
#![cfg(unix)]

mod common;

use std::ffi::OsStr;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use common::*;

/// Set on the copy of this binary that plays the hub: how it starts the node.
const ROLE: &str = "PILL_TEST_STAND_IN_PARENT";
/// Where the node it starts writes what it says.
const NODE_LOG: &str = "PILL_TEST_NODE_LOG";
/// A file whose appearing tells the stand-in hub to let go of the lifeline
/// while it lives on.
const LET_GO: &str = "PILL_TEST_LET_GO";
/// The program the stand-in hub starts, where it is not this build's own.
const NODE_PROGRAM: &str = "PILL_TEST_NODE_PROGRAM";
/// Has the stand-in hub answer to macOS for itself first, as what launchd
/// starts does, whatever this test was run from.
#[cfg(target_os = "macos")]
const RESPONSIBLE: &str = "PILL_TEST_RESPONSIBLE";
const SOON: Duration = Duration::from_secs(60);
/// How long a node whose hub is gone has to stop.
const PROMPTLY: Duration = Duration::from_secs(20);

/// Not a test of its own: the stand-in hub, which the tests below start and
/// kill. Does nothing unless [`ROLE`] is set.
#[test]
fn stand_in_parent() {
    use std::os::unix::process::CommandExt;
    let Ok(role) = std::env::var(ROLE) else { return };
    #[cfg(target_os = "macos")]
    if std::env::var_os(RESPONSIBLE).is_some() {
        // SAFETY: this copy of the binary runs this one test, and nothing
        // else in it reads or changes the environment.
        unsafe { std::env::remove_var(RESPONSIBLE) };
        // SAFETY: as above.
        let err = unsafe { pill_node::responsible::start_again_disclaimed(&std::env::current_exe().unwrap()) };
        panic!("{err}");
    }
    let log = std::fs::OpenOptions::new().create(true).append(true).open(std::env::var(NODE_LOG).unwrap()).unwrap();
    let mut command = Command::new(std::env::var_os(NODE_PROGRAM).unwrap_or_else(|| env!("CARGO_BIN_EXE_pill-node").into()));
    command.arg("run").env_remove(ROLE).env_remove(NODE_LOG).env_remove(LET_GO).env_remove(NODE_PROGRAM).stdout(log.try_clone().unwrap()).stderr(log).process_group(0);
    match role.as_str() {
        // As `pill-hub` starts it now.
        "managed" => command.arg("--exit-with-parent").stdin(Stdio::piped()),
        // As it was started before: nothing ties it to the hub.
        "unmanaged" => command.stdin(Stdio::null()),
        other => panic!("no such role: {other}"),
    };
    // Never waited for: this process holds the node until it is killed.
    #[allow(clippy::zombie_processes)]
    let mut child = command.spawn().unwrap();
    let mut out = std::io::stdout();
    writeln!(out, "node-pid={}", child.id()).unwrap();
    out.flush().unwrap();
    let let_go = std::env::var_os(LET_GO).map(std::path::PathBuf::from);
    loop {
        std::thread::sleep(Duration::from_millis(50));
        if let_go.as_deref().is_some_and(Path::exists) {
            drop(child.stdin.take());
        }
    }
}

/// The stand-in hub, and the node it started (not this process's child).
struct Parent {
    child: Child,
    node: u32,
    log: std::path::PathBuf,
}

impl Parent {
    fn start(role: &str, dir: &Path, hub: &str, let_go: Option<&Path>) -> Parent {
        Parent::start_with(role, dir, hub, let_go, &[])
    }

    fn start_with(role: &str, dir: &Path, hub: &str, let_go: Option<&Path>, more: &[(&str, &OsStr)]) -> Parent {
        let home = dir.join("home");
        std::fs::create_dir_all(&home).unwrap();
        let log = dir.join("node.log");
        let mut command = Command::new(std::env::current_exe().unwrap());
        for (name, _) in std::env::vars() {
            if name.starts_with("ZERON_") || name.starts_with("PILL_") {
                command.env_remove(name);
            }
        }
        command
            .args(["--exact", "stand_in_parent", "--nocapture", "--test-threads=1"])
            .env(ROLE, role)
            .env(NODE_LOG, &log)
            .env("PILL_NODE_DATA", dir.join("node"))
            .env("PILL_HUB", hub)
            .env("PILL_NODE_KEY", "a-key-for-the-test")
            .env("PILL_ENGINE_PORT", free_port().to_string())
            .env("PILL_HEARTBEAT_MS", "300")
            .env("HOME", &home)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());
        if let Some(let_go) = let_go {
            command.env(LET_GO, let_go);
        }
        command.envs(more.iter().copied());
        let mut child = command.spawn().expect("the stand-in hub starts");
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let node = loop {
            let line = lines.next().expect("the stand-in hub says the node's pid").unwrap();
            // libtest may have begun the line (`test stand_in_parent ... `).
            if let Some((_, pid)) = line.split_once("node-pid=") {
                break pid.trim().parse().unwrap();
            }
        };
        Parent { child, node, log }
    }

    /// Kills the stand-in hub outright, as a crash or `kill -9` does.
    fn kill(&mut self) {
        // SAFETY: a signal to this process's own child.
        unsafe { libc::kill(self.child.id() as i32, libc::SIGKILL) };
        let _ = self.child.wait();
    }

    fn log(&self) -> String {
        std::fs::read_to_string(&self.log).unwrap_or_default()
    }

    /// Ends the node, when a test leaves it running.
    fn end_node(&self) {
        if alive(self.node) {
            // SAFETY: a signal to the node this test started.
            unsafe { libc::kill(self.node as i32, libc::SIGKILL) };
            let _ = gone(self.node, PROMPTLY);
        }
    }
}

impl Drop for Parent {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        self.end_node();
    }
}

/// On Linux this process takes in what is orphaned under it, so a node whose
/// hub was killed is its to reap, and its exit is seen whatever runs as
/// pid 1 (in a container, often nothing that reaps).
fn adopt_orphans() {
    #[cfg(target_os = "linux")]
    {
        // SAFETY: marks this process as a reaper of its descendants' orphans.
        let marked = unsafe { libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0) };
        assert_eq!(marked, 0, "{}", std::io::Error::last_os_error());
    }
}

/// Waits up to `limit` for `pid` to be gone. Its exit code when this process
/// reaped it, `Some(None)` when it went elsewhere, `None` when it still runs.
fn gone(pid: u32, limit: Duration) -> Option<Option<i32>> {
    let deadline = Instant::now() + limit;
    loop {
        #[cfg(target_os = "linux")]
        {
            let mut status = 0;
            // SAFETY: waits without blocking for this process's adopted
            // orphan, and reads the status it gave.
            unsafe {
                if libc::waitpid(pid as i32, &mut status, libc::WNOHANG) == pid as i32 {
                    return Some(if libc::WIFEXITED(status) { Some(libc::WEXITSTATUS(status)) } else { None });
                }
            }
        }
        if !alive(pid) {
            // It may have ended between the look above and this one: then it
            // waits, a zombie, for this process to reap it.
            #[cfg(target_os = "linux")]
            {
                let mut status = 0;
                // SAFETY: an ended process gives its status at once; one that
                // is not this process's to reap gives an error.
                unsafe {
                    if libc::waitpid(pid as i32, &mut status, 0) == pid as i32 {
                        return Some(if libc::WIFEXITED(status) { Some(libc::WEXITSTATUS(status)) } else { None });
                    }
                }
            }
            return Some(None);
        }
        if Instant::now() >= deadline {
            return None;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The node is still started as it always was when nothing ties it: a node
/// whose hub is killed runs on. This is the fault the lifeline mends, shown
/// here so the test below is known to see it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_the_lifeline_a_node_runs_on_after_its_hub_is_killed() {
    adopt_orphans();
    let scratch = Scratch::new("pdeath-unmanaged");
    let hub = Hub::start().await;
    let mut parent = Parent::start("unmanaged", &scratch.dir, &hub.address(), None);
    hub.hellos(1, SOON).await;
    parent.kill();
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert!(alive(parent.node), "a node started with nothing to tie it exited with its hub: {}", parent.log());
    assert!(!parent.log().contains("node stopping"), "{}", parent.log());
    parent.end_node();
}

/// The fix: the hub is killed outright and its node stops by itself,
/// promptly and the clean way, and leaves nothing running.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_managed_node_stops_when_its_hub_is_killed() {
    adopt_orphans();
    let scratch = Scratch::new("pdeath-managed");
    let hub = Hub::start().await;
    let mut parent = Parent::start("managed", &scratch.dir, &hub.address(), None);
    hub.hellos(1, SOON).await;
    // The pipe is off standard input: what the node starts reads
    // `/dev/null`, as before, and does not hold the lifeline.
    #[cfg(target_os = "linux")]
    assert_eq!(std::fs::read_link(format!("/proc/{}/fd/0", parent.node)).unwrap(), Path::new("/dev/null"));
    // While its hub lives, the node runs.
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert!(alive(parent.node), "a managed node stopped with its hub alive: {}", parent.log());

    parent.kill();
    let killed = Instant::now();
    let exit = gone(parent.node, PROMPTLY);
    let log = parent.log();
    assert!(exit.is_some(), "the node runs on {PROMPTLY:?} after its hub was killed: {log}");
    eprintln!("the hub was killed; its node was gone {:?} later ({exit:?})", killed.elapsed());
    // The stop the hub would have asked for: the node said why, and exited 0.
    assert!(log.contains("node stopping:"), "it did not stop the clean way: {log}");
    #[cfg(target_os = "linux")]
    assert_eq!(exit, Some(Some(0)), "{log}");
    #[cfg(not(target_os = "linux"))]
    assert!(log.contains("node stopping: the process that started it is gone"), "{log}");
}

/// The pipe alone, with no signal on any system: the hub lets go of it and
/// lives on, and the node stops because the pipe ended.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_managed_node_stops_when_its_lifeline_ends() {
    adopt_orphans();
    let scratch = Scratch::new("pdeath-let-go");
    let hub = Hub::start().await;
    let let_go = scratch.dir.join("let-go");
    let mut parent = Parent::start("managed", &scratch.dir, &hub.address(), Some(&let_go));
    hub.hellos(1, SOON).await;
    std::fs::write(&let_go, b"").unwrap();
    assert!(gone(parent.node, PROMPTLY).is_some(), "the lifeline ended and the node runs on: {}", parent.log());
    let log = parent.log();
    assert!(log.contains("node stopping: the process that started it is gone"), "{log}");
    assert!(matches!(parent.child.try_wait(), Ok(None)), "the stand-in hub lives on");
}

/// Set on the copy of this binary that takes a lifeline and then restarts
/// through [`pill_node::update::exec`]: the file the program it becomes
/// makes once its standard input has ended.
const EXEC_MARK: &str = "PILL_TEST_EXEC_MARK";

/// Not a test of its own: a managed node's restart on a new binary, in
/// small. It takes its standard input as the lifeline, as `main` does, then
/// becomes, by `update::exec`, a program that reads its standard input to
/// the end and makes a file. Does nothing unless [`EXEC_MARK`] is set.
#[test]
fn exec_through_update() {
    let Some(mark) = std::env::var_os(EXEC_MARK) else { return };
    pill_node::lifeline::take().expect("standard input is the lifeline");
    let script = format!("cat >/dev/null; touch '{}'", Path::new(&mark).display());
    let plan = pill_node::update::Restart { exe: "/bin/sh".into(), argv: vec!["sh".into(), "-c".into(), script.into()], env: Vec::new(), guard: None };
    let err = pill_node::update::exec(&plan);
    panic!("the restart did not happen: {err}");
}

/// A restart on a new binary keeps the lifeline: the program `update::exec`
/// starts has the pipe as its standard input, and ends only when the hub's
/// end of it does. Were it handed `/dev/null` (the standard input the node
/// keeps for what it runs), it would end at once.
#[test]
fn a_restart_on_a_new_binary_keeps_the_lifeline() {
    let scratch = Scratch::new("pdeath-exec");
    let mark = scratch.dir.join("ended");
    let mut command = Command::new(std::env::current_exe().unwrap());
    for (name, _) in std::env::vars() {
        if name.starts_with("PILL_") {
            command.env_remove(name);
        }
    }
    let mut child = command
        .args(["--exact", "exec_through_update", "--nocapture", "--test-threads=1"])
        .env(EXEC_MARK, &mark)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    // While the hub's end is open, the restarted program reads on.
    std::thread::sleep(Duration::from_secs(3));
    assert!(!mark.exists(), "the restarted program's standard input ended with the lifeline still open");
    assert!(matches!(child.try_wait(), Ok(None)), "the restarted program exited: {:?}", child.try_wait());
    // The hub's end goes: the program reads the end and finishes.
    drop(child.stdin.take());
    let deadline = Instant::now() + PROMPTLY;
    while !mark.exists() {
        assert!(Instant::now() < deadline, "the lifeline ended and the restarted program read on");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(child.wait().unwrap().success());
}

/// A node told it has a lifeline whose standard input is not a pipe was not
/// started by a hub: it says so and exits before it makes or holds its
/// folder.
#[test]
fn a_lifeline_that_is_not_a_pipe_is_refused_before_the_folder_is_held() {
    let scratch = Scratch::new("pdeath-not-a-pipe");
    let data = scratch.dir.join("node");
    let mut command = Command::new(env!("CARGO_BIN_EXE_pill-node"));
    for (name, _) in std::env::vars() {
        if name.starts_with("ZERON_") || name.starts_with("PILL_") {
            command.env_remove(name);
        }
    }
    let mut child = command
        .args(["run", pill_node::lifeline::FLAG])
        .env("PILL_NODE_DATA", &data)
        .env("PILL_HUB", "ws://127.0.0.1:1")
        .env("PILL_NODE_KEY", "a-key-for-the-test")
        .env("HOME", &scratch.dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + PROMPTLY;
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            panic!("a node with /dev/null for a lifeline started");
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let mut said = String::new();
    std::io::Read::read_to_string(&mut child.stderr.take().unwrap(), &mut said).unwrap();
    assert_eq!(status.code(), Some(1), "{said}");
    assert!(said.contains("standard input is not a pipe"), "{said}");
    assert!(!data.exists(), "the folder was made before the lifeline was refused");
}

/// Who macOS asks the person about for what `pid` does: the process it
/// holds responsible for it.
#[cfg(target_os = "macos")]
fn responsible_for(pid: u32) -> u32 {
    // SAFETY: looks a name up among the libraries already loaded.
    let found = unsafe { libc::dlsym(libc::RTLD_DEFAULT, c"responsibility_get_pid_responsible_for_pid".as_ptr()) };
    assert!(!found.is_null(), "this macOS does not say who is responsible");
    // SAFETY: that name's function, as the system's own callers declare it.
    let ask = unsafe { std::mem::transmute::<*mut libc::c_void, unsafe extern "C" fn(libc::pid_t) -> libc::pid_t>(found) };
    // SAFETY: a plain question about a process.
    unsafe { ask(pid as libc::pid_t) as u32 }
}

/// A node its hub starts as `PillNode.app`'s program answers to macOS for
/// itself, in the process the hub started and with its lifeline whole: what
/// it asks for is asked in Pill Node's name, not in that of whatever began
/// the chain. A bare one, in no app, is charged to what started it, as both
/// were before.
#[cfg(target_os = "macos")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_managed_node_in_its_app_is_its_own_responsible_process() {
    let scratch = Scratch::new("pdeath-responsible");
    let contents = scratch.dir.join("PillNode.app/Contents");
    std::fs::create_dir_all(contents.join("MacOS")).unwrap();
    std::fs::write(contents.join("Info.plist"), include_str!("../../../packaging/macos-node/Info.plist")).unwrap();
    let in_app = contents.join("MacOS/pill-node");
    std::fs::copy(env!("CARGO_BIN_EXE_pill-node"), &in_app).unwrap();
    for (name, program, own) in [("bare", Path::new(env!("CARGO_BIN_EXE_pill-node")), false), ("app", in_app.as_path(), true)] {
        let hub = Hub::start().await;
        let dir = scratch.dir.join(name);
        let let_go = dir.join("let-go");
        let more = [(NODE_PROGRAM, program.as_os_str()), (RESPONSIBLE, OsStr::new("1"))];
        let parent = Parent::start_with("managed", &dir, &hub.address(), Some(&let_go), &more);
        hub.hellos(1, SOON).await;
        // The pid the hub started is the node's still.
        assert!(alive(parent.node), "{name}: {}", parent.log());
        let stand_in = parent.child.id();
        assert_eq!(responsible_for(stand_in), stand_in, "{name}: the stand-in hub answers for itself");
        let expected = if own { parent.node } else { stand_in };
        assert_eq!(responsible_for(parent.node), expected, "{name}: node {}, hub {stand_in}: {}", parent.node, parent.log());
        // And its lifeline came through: its end stops the node.
        std::fs::write(&let_go, "").unwrap();
        assert!(gone(parent.node, PROMPTLY).is_some(), "{name}: its lifeline ended and the node runs on: {}", parent.log());
    }
}
