//! `pill-node mcp-escaped <command> [args...]` as a run on Antigravity's
//! `agy_acp_server` starts a project's own MCP server: the node's own
//! program, a process of its own, between the harness and the server.
#![cfg(unix)]

use std::io::{BufRead, BufReader, Read, Write};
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
        assert!(started.elapsed() < SOON, "the server {pid} still runs");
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

/// What a server leaves running, its stdout still open, does not hold this.
#[test]
fn a_process_a_server_leaves_behind_does_not_hold_it_open() {
    let mut server = Running::start(wrapped("sleep 30 & echo $!; exit 0", &[]));
    let left: i32 = server.next().parse().unwrap();
    let started = Instant::now();
    assert!(server.ended().success());
    assert!(started.elapsed() < Duration::from_secs(15), "{:?}", started.elapsed());
    // SAFETY: started by this test's own server.
    unsafe { libc::kill(left, libc::SIGKILL) };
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
