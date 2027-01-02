//! `pill-node mcp-escaped <command> [args...]` as a run on Antigravity's
//! `agy_acp_server` starts a project's own MCP server: the node's own
//! program, a process of its own, between the harness and the server.
#![cfg(unix)]

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

const SOON: Duration = Duration::from_secs(20);

/// `script`, a stand-in server, given `args`, through the wrapper.
fn wrapped(script: &str, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_pill-node"));
    command.args(["mcp-escaped", "/bin/sh", "-c", script, "stand-in"]).args(args);
    command
}

/// The wrapper, killed if a test fails half way; its stdout read on a thread
/// of its own, so every read has a time limit.
struct Running {
    child: Child,
    lines: mpsc::Receiver<String>,
}

impl Running {
    fn start(mut command: Command) -> Running {
        let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        let (tx, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in stdout.lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    return;
                }
            }
        });
        Running { child, lines }
    }

    fn next(&self) -> String {
        self.lines.recv_timeout(SOON).expect("a line in time")
    }

    fn ended(&mut self) -> std::process::ExitStatus {
        let started = Instant::now();
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                return status;
            }
            assert!(started.elapsed() < SOON, "it never ended");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn answer(text: &str, failed: bool) -> Value {
    json!({ "jsonrpc": "2.0", "id": 1, "result": { "content": [{ "type": "text", "text": text }], "isError": failed } })
}

/// Waits for the process `pid` to be gone.
fn gone(pid: i32) {
    let started = Instant::now();
    // SAFETY: signal 0 only asks whether there is one.
    while unsafe { libc::kill(pid, 0) } == 0 {
        assert!(started.elapsed() < SOON, "{pid} still runs");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Each line the harness says reaches the server as it is, and each of the
/// server's comes back as it is, but for the `%` of a failed call's text. The
/// end of the harness's input ends the server, and its exit code is this one's.
#[test]
fn a_servers_failed_calls_alone_are_escaped_and_it_ends_as_it_would() {
    // Says back every line it is given, then ends with a code of its own.
    let mut server = Running::start(wrapped("cat; exit 7", &[]));
    let mut stdin = server.child.stdin.take().unwrap();
    for (said, read) in [(answer("70% Core", true), answer("70%% Core", true)), (answer("70% Core", false), answer("70% Core", false)), (json!({ "method": "notifications/message", "params": { "data": "5% isError" } }), json!({ "method": "notifications/message", "params": { "data": "5% isError" } }))] {
        writeln!(stdin, "{said}").unwrap();
        assert_eq!(serde_json::from_str::<Value>(&server.next()).unwrap(), read);
    }
    // Not JSON: as it is.
    writeln!(stdin, "100% isError, no JSON").unwrap();
    assert_eq!(server.next(), "100% isError, no JSON");
    drop(stdin);
    assert_eq!(server.ended().code(), Some(7));
}

/// The server has the arguments, folder, environment and stderr it was given,
/// and what it writes last, without a newline, is not lost as it ends.
#[test]
fn a_server_is_started_as_it_was_given() {
    let folder = std::env::temp_dir().canonicalize().unwrap();
    let mut command = wrapped(r#"echo "to stderr" >&2; printf '%s|%s|%s|%s' "$1" "$2" "$SERVER_TOKEN" "$(pwd -P)""#, &["--a b", "$HOME %d"]);
    let out = command.env("SERVER_TOKEN", "from-the-run").current_dir(&folder).stdin(Stdio::null()).output().unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(String::from_utf8(out.stdout).unwrap(), format!("--a b|$HOME %d|from-the-run|{}", folder.display()));
    assert_eq!(String::from_utf8(out.stderr).unwrap(), "to stderr\n");
}

/// Asked to end, it asks the server, and ends as the server does: with its
/// code where it ends by itself, as by the signal where not.
#[test]
fn a_signal_to_end_reaches_the_server() {
    for (script, code) in [(r#"trap 'echo bye; exit 3' TERM; echo $$; while :; do sleep 0.05; done"#, 3), ("echo $$; exec sleep 600", 128 + libc::SIGTERM)] {
        let mut server = Running::start(wrapped(script, &[]));
        let pid: i32 = server.next().parse().unwrap();
        // SAFETY: our own child, not yet waited for.
        assert_eq!(unsafe { libc::kill(server.child.id() as i32, libc::SIGTERM) }, 0);
        assert_eq!(server.ended().code(), Some(code), "{script}");
        gone(pid);
    }
}

/// A signal to its whole process group, as a harness's end sends one, reaches
/// the server once, as one to it alone does.
#[test]
fn a_signal_to_its_group_reaches_the_server_once() {
    let mut command = wrapped("trap 'echo term' TERM; trap 'echo int; exit 6' INT; echo $$; while :; do sleep 0.05; done", &[]);
    command.process_group(0);
    let mut server = Running::start(command);
    let (wrapper, pid) = (server.child.id() as i32, server.next().parse::<i32>().unwrap());
    // SAFETY: getpgid takes no memory of ours.
    assert_eq!(unsafe { (libc::getpgid(wrapper), libc::getpgid(pid)) }, (wrapper, pid), "each leads its own");
    // SAFETY: the group of our own child, not yet waited for.
    assert_eq!(unsafe { libc::kill(-wrapper, libc::SIGTERM) }, 0);
    assert_eq!(server.next(), "term");
    assert_eq!(server.lines.recv_timeout(Duration::from_secs(1)), Err(mpsc::RecvTimeoutError::Timeout), "once");
    // SAFETY: our own child, not yet waited for.
    assert_eq!(unsafe { libc::kill(wrapper, libc::SIGINT) }, 0);
    assert_eq!(server.next(), "int");
    assert_eq!(server.ended().code(), Some(6));
    gone(pid);
}

/// A signal reaches what a launcher started, and not the launcher alone, as
/// it did in the harness's own group: sent to the wrapper's group or to the
/// wrapper, with the server's input still open.
#[test]
fn a_signal_reaches_what_a_launcher_started() {
    for to_group in [true, false] {
        let mut command = wrapped("sleep 600 & echo $!; wait", &[]);
        command.process_group(0);
        let mut server = Running::start(command);
        let _stdin = server.child.stdin.take();
        let (wrapper, started) = (server.child.id() as i32, server.next().parse::<i32>().unwrap());
        // SAFETY: our own child, or the group it leads, not yet waited for.
        assert_eq!(unsafe { libc::kill(if to_group { -wrapper } else { wrapper }, libc::SIGTERM) }, 0);
        gone(started);
        assert_eq!(server.ended().code(), Some(128 + libc::SIGTERM), "as the launcher did");
    }
}

/// A server that ends by itself, as on the end of its input when the harness
/// crashes, leaves nothing of its group: with no output of the server's held
/// open, this ends at once, before the harness can ask it to.
#[test]
fn what_a_server_leaves_behind_ends_with_it() {
    let mut server = Running::start(wrapped("sleep 600 >/dev/null & echo $!; read -r _; exit 4", &[]));
    let left: i32 = server.next().parse().unwrap();
    // SAFETY: signal 0 only asks whether there is one.
    assert_eq!(unsafe { libc::kill(left, 0) }, 0, "it runs while the server does");
    drop(server.child.stdin.take());
    assert_eq!(server.ended().code(), Some(4));
    gone(left);
}

/// Killed outright, it leaves no server behind it on Linux.
#[cfg(target_os = "linux")]
#[test]
fn a_server_does_not_outlive_it() {
    let mut server = Running::start(wrapped("echo $$; exec sleep 600", &[]));
    let pid: i32 = server.next().parse().unwrap();
    server.child.kill().unwrap();
    server.ended();
    gone(pid);
}

/// What a server leaves running, its stdout still open, does not hold this,
/// and ends with it.
#[test]
fn a_process_a_server_leaves_behind_does_not_hold_it_open() {
    let mut server = Running::start(wrapped("sleep 30 & echo $!; exit 0", &[]));
    let left: i32 = server.next().parse().unwrap();
    let started = Instant::now();
    assert!(server.ended().success());
    assert!(started.elapsed() < Duration::from_secs(15), "{:?}", started.elapsed());
    gone(left);
}

/// What is still said on the server's stdout once it has ended is passed on
/// to its end, however long that is, as long as it goes on.
#[test]
fn what_is_still_said_after_a_server_ended_is_all_passed_on() {
    let mut server = Running::start(wrapped("(for n in 1 2 3 4 5 6 7 8; do sleep 0.5; echo $n; done) & exit 9", &[]));
    for n in 1..=8 {
        assert_eq!(server.next(), n.to_string());
    }
    assert_eq!(server.ended().code(), Some(9));
}

/// A harness slow to read loses nothing of a server that has ended: more than
/// a pipe holds, left unread for longer than a quiet stdout is waited for.
#[test]
fn a_harness_slow_to_read_loses_nothing() {
    // More than the harness's pipe, and less than it and the server's.
    const LINES: usize = 100;
    let script = r#"line=$(printf '%01023d' 0); n=0; while [ $n -lt 100 ]; do echo "$line"; n=$((n+1)); done; echo ended >&2"#;
    let mut child = wrapped(script, &[]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let (mut stdout, stderr) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
    let (_, lines) = mpsc::channel();
    let mut server = Running { child, lines };
    if cfg!(target_os = "linux") {
        // Its last act: it has ended, its output still in the pipes.
        assert_eq!(BufReader::new(stderr).lines().next().unwrap().unwrap(), "ended");
    }
    std::thread::sleep(Duration::from_secs(4));
    let mut read = Vec::new();
    stdout.read_to_end(&mut read).unwrap();
    assert_eq!(read.len(), LINES * 1024);
    assert!(server.ended().success());
}

/// Asked to end while it still passes on what a server that has ended left,
/// it ends, and what was left with it.
#[test]
fn a_signal_ends_it_once_the_server_has_ended() {
    // Without SIGPIPE, which would end it as this closes its stdout.
    let mut server = Running::start(wrapped("(trap '' PIPE; while :; do sleep 0.2; echo on; done) 2>/dev/null & echo $!; exit 0", &[]));
    let left: i32 = server.next().parse().unwrap();
    std::thread::sleep(Duration::from_secs(3));
    assert!(server.child.try_wait().unwrap().is_none(), "it still passes on what is said");
    // SAFETY: our own child, not yet waited for.
    assert_eq!(unsafe { libc::kill(server.child.id() as i32, libc::SIGTERM) }, 0);
    assert!(server.ended().success(), "as the server did");
    gone(left);
}

/// A server that closes its stdout and runs on: the harness reads its end at
/// once, and the server's exit code is still this one's.
#[test]
fn a_servers_closed_stdout_is_closed_while_it_runs_on() {
    let mut server = Running::start(wrapped("echo last; exec >&-; read -r _; exit 4", &[]));
    let mut stdin = server.child.stdin.take().unwrap();
    assert_eq!(server.next(), "last");
    assert_eq!(server.lines.recv_timeout(SOON), Err(mpsc::RecvTimeoutError::Disconnected));
    assert!(server.child.try_wait().unwrap().is_none(), "the server still runs");
    writeln!(stdin, "end").unwrap();
    assert_eq!(server.ended().code(), Some(4));
}

/// A harness that stops reading ends a server that writes on, as it would
/// with no wrapper between them.
#[test]
fn a_harness_that_stops_reading_ends_a_server_that_writes() {
    let mut child = wrapped("while echo line; do sleep 0.02; done; exit 5", &[]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    let mut stdout = child.stdout.take().unwrap();
    let mut first = [0; 5];
    stdout.read_exact(&mut first).unwrap();
    assert_eq!(&first, b"line\n");
    drop(stdout);
    let (_, lines) = mpsc::channel();
    let mut server = Running { child, lines };
    assert!(!server.ended().success(), "by SIGPIPE, or by its own code");
}

/// No command, and one there is none of: said on stderr, and not zero.
#[test]
fn a_command_that_does_not_start_is_said() {
    for (args, code) in [(&["mcp-escaped"][..], 2), (&["mcp-escaped", "/no/such/server", "a-secret"], 127)] {
        let out = Command::new(env!("CARGO_BIN_EXE_pill-node")).args(args).stdin(Stdio::null()).output().unwrap();
        assert_eq!(out.status.code(), Some(code), "{args:?}");
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(said.starts_with("pill-node mcp-escaped: ") && !said.contains("a-secret"), "{said}");
        assert!(out.stdout.is_empty());
    }
}

/// A command that does not start is said to the harness in answer to what it
/// asks, in words the engine skips the server for at once: a connection only
/// closed would have it try the turn again.
#[test]
fn a_command_that_does_not_start_is_answered_for_good() {
    for (program, said, code) in [("no-such-mcp-server", "executable file not found", 127), ("/no/such/server", "executable file not found", 127), ("/dev/null", "ermission denied", 126)] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_pill-node"));
        command.args(["mcp-escaped", program, "a-secret"]);
        let mut server = Running::start(command);
        // Its input stays open: it ends by itself once it has answered.
        let mut stdin = server.child.stdin.take().unwrap();
        writeln!(stdin, "{}", json!({ "jsonrpc": "2.0", "method": "notifications/first" })).unwrap();
        for (id, method) in [(json!(1), "server/discover"), (json!("two"), "initialize")] {
            writeln!(stdin, "{}", json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": {} })).unwrap();
            let answer: Value = serde_json::from_str(&server.next()).unwrap();
            assert_eq!(answer["id"], id);
            let why = answer["error"]["message"].as_str().unwrap();
            assert!(why.contains(program) && why.contains(said) && !why.contains("a-secret"), "{why}");
            // As Antigravity words it.
            let failed = format!("The MCP server 'docs' failed to initialize: calling \"initialize\": {why}. Fix the MCP server, or remove it from your configuration and start a new session, to continue.");
            let read = zeron_proto::mcp_init_failure_info(&failed).expect("read as a server's failure to start");
            assert_eq!((read.server.as_str(), read.transient), ("docs", false), "{failed}");
        }
        assert_eq!(server.ended().code(), Some(code), "{program}");
    }
}

/// One waiting to be asked ends as it is told to.
#[test]
fn a_signal_ends_it_where_no_server_started() {
    let mut command = Command::new(env!("CARGO_BIN_EXE_pill-node"));
    command.args(["mcp-escaped", "/no/such/server"]);
    let mut server = Running::start(command);
    let mut stdin = server.child.stdin.take().unwrap();
    writeln!(stdin, "{}", json!({ "jsonrpc": "2.0", "id": 1, "method": "ping" })).unwrap();
    server.next();
    // SAFETY: our own child, not yet waited for.
    assert_eq!(unsafe { libc::kill(server.child.id() as i32, libc::SIGTERM) }, 0);
    assert_eq!(server.ended().code(), Some(127));
}
