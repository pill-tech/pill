//! `pill-node mcp-http` (the address in `PILL_MCP_HTTP_URL`) as a run
//! starts it: the node's own program, a process of its own, carrying
//! JSON-RPC over stdio to an MCP server on loopback over HTTP and back.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

fn node() -> Command {
    Command::new(env!("CARGO_BIN_EXE_pill-node"))
}

/// One request the stand-in server took: its method, its session header
/// and its JSON-RPC message.
#[derive(Clone, Debug)]
struct Seen {
    method: String,
    session: Option<String>,
    message: Value,
}

/// Read one HTTP/1.1 request off `socket`.
fn read_request(socket: &mut TcpStream) -> Option<Seen> {
    let mut reader = BufReader::new(socket.try_clone().ok()?);
    let mut first = String::new();
    reader.read_line(&mut first).ok()?;
    let method = first.split(' ').next()?.to_owned();
    let (mut length, mut session) = (0usize, None);
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).ok()?;
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        let (name, value) = line.split_once(':')?;
        match name.trim().to_ascii_lowercase().as_str() {
            "content-length" => length = value.trim().parse().ok()?,
            "mcp-session-id" => session = Some(value.trim().to_owned()),
            _ => {}
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).ok()?;
    let message = serde_json::from_slice(&body).unwrap_or(Value::Null);
    Some(Seen { method, session, message })
}

/// A stand-in Streamable HTTP MCP server: `initialize` starts a session,
/// `tools/call` answers with an event stream written in pieces (or, called
/// `fail`, with an error that holds a `%`), the rest with JSON. A message without the session is refused.
fn serve() -> (String, Arc<Mutex<Vec<Seen>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/mcp", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    std::thread::spawn(move || {
        for socket in listener.incoming() {
            let Ok(mut socket) = socket else { return };
            let log = log.clone();
            std::thread::spawn(move || {
                let Some(request) = read_request(&mut socket) else { return };
                log.lock().unwrap().push(request.clone());
                let id = request.message["id"].clone();
                let method = request.message["method"].as_str().unwrap_or_default().to_owned();
                let json_reply = |extra: &str, body: &Value| {
                    let body = body.to_string();
                    format!("HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: application/json\r\n{extra}Content-Length: {}\r\n\r\n{body}", body.len())
                };
                let reply = if request.method == "DELETE" {
                    "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: 0\r\n\r\n".to_owned()
                } else if method == "initialize" {
                    let result = json!({"jsonrpc": "2.0", "id": id, "result": {"protocolVersion": "2025-06-18", "capabilities": {"tools": {}}, "serverInfo": {"name": "stand-in", "version": "1"}}});
                    json_reply("Mcp-Session-Id: s-42\r\n", &result)
                } else if request.session.as_deref() != Some("s-42") {
                    "HTTP/1.1 400 Bad Request\r\nConnection: close\r\nContent-Length: 0\r\n\r\n".to_owned()
                } else if method == "notifications/initialized" {
                    "HTTP/1.1 202 Accepted\r\nConnection: close\r\nContent-Length: 0\r\n\r\n".to_owned()
                } else if method == "tools/call" && request.message["params"]["name"] == "fail" {
                    json_reply("", &json!({"jsonrpc": "2.0", "id": id, "result": {"content": [{"type": "text", "text": "70% Core"}], "isError": true}}))
                } else if method == "tools/call" {
                    let _ = socket.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: text/event-stream\r\n\r\n: open\r\n\r\n");
                    let pieces = [
                        "data: {\"jsonrpc\":\"2.0\",\"method\":\"notifications/progress\",\"params\":{\"progress\":1}}\r\n\r\nda".to_owned(),
                        format!("ta: {{\"jsonrpc\":\"2.0\",\"id\":{id},\n"),
                        "data: \"result\":{\"content\":[{\"type\":\"text\",\"text\":\"a\u{2028}b\"}]}}\n\n".to_owned(),
                    ];
                    for piece in pieces {
                        std::thread::sleep(Duration::from_millis(40));
                        let _ = socket.write_all(piece.as_bytes());
                        let _ = socket.flush();
                    }
                    return;
                } else {
                    json_reply("", &json!({"jsonrpc": "2.0", "id": id, "result": {"tools": [{"name": "echo", "inputSchema": {"type": "object"}}]}}))
                };
                let _ = socket.write_all(reply.as_bytes());
            });
        }
    });
    (url, seen)
}

/// The bridge as a child: killed if a test fails half way, never left
/// behind; its stdout read on a thread of its own, so every read has a
/// time limit.
struct Bridge {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: mpsc::Receiver<String>,
}

impl Bridge {
    fn start(url: &str) -> Bridge {
        Bridge::start_for(url, None)
    }

    /// Started for `harness`'s reading of a tool's error.
    fn start_for(url: &str, harness: Option<&str>) -> Bridge {
        // As a run starts it: the address in its environment, never its
        // arguments (it may hold a key).
        let mut command = node();
        command.arg("mcp-http").env("PILL_MCP_HTTP_URL", url).env_remove("PILL_TOOLS_HARNESS");
        command.envs(harness.map(|harness| ("PILL_TOOLS_HARNESS", harness)));
        let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
        let stdin = child.stdin.take();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        let (tx, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in stdout.lines() {
                let Ok(line) = line else { return };
                if tx.send(line).is_err() {
                    return;
                }
            }
        });
        Bridge { child, stdin, lines }
    }

    fn say(&mut self, message: Value) {
        let stdin = self.stdin.as_mut().expect("stdin is open");
        writeln!(stdin, "{message}").and_then(|()| stdin.flush()).unwrap();
    }

    fn next(&self) -> Value {
        let line = self.lines.recv_timeout(SOON).expect("a line from the bridge in time");
        serde_json::from_str(&line).unwrap_or_else(|err| panic!("{line:?}: {err}"))
    }

    /// stdin closed: how the bridge exited, and anything it wrote after.
    fn end(mut self) -> (std::process::ExitStatus, Vec<String>) {
        drop(self.stdin.take());
        let started = Instant::now();
        let status = loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                break status;
            }
            assert!(started.elapsed() < SOON, "the bridge never exited after stdin closed");
            std::thread::sleep(Duration::from_millis(20));
        };
        let mut rest = Vec::new();
        while let Ok(line) = self.lines.recv_timeout(Duration::from_secs(2)) {
            rest.push(line);
        }
        (status, rest)
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

const SOON: Duration = Duration::from_secs(20);

/// The real subcommand round-trips a whole MCP session: initialize, the
/// initialized notification (nothing written), a tool list, and a tool
/// call answered as an event stream; then stdin closes and it exits 0,
/// ending the session.
#[test]
fn the_nodes_mcp_http_bridge_round_trips_json_rpc_over_stdio() {
    let (url, seen) = serve();
    let mut bridge = Bridge::start(&url);

    bridge.say(json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "t", "version": "1"}}}));
    let opened = bridge.next();
    assert_eq!((opened["id"].clone(), opened["result"]["serverInfo"]["name"].clone()), (json!(0), json!("stand-in")));
    bridge.say(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
    bridge.say(json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}));
    let listed = bridge.next();
    assert_eq!(listed["id"], 1, "nothing was written for the notification: {listed}");
    assert_eq!(listed["result"]["tools"][0]["name"], "echo");
    bridge.say(json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "echo", "arguments": {}}}));
    let progress = bridge.next();
    assert_eq!(progress["method"], "notifications/progress");
    let called = bridge.next();
    assert_eq!(called["id"], 2);
    assert_eq!(called["result"]["content"][0]["text"], "a\u{2028}b");

    let (status, rest) = bridge.end();
    assert!(status.success(), "{status:?}");
    assert!(rest.is_empty(), "nothing more written: {rest:?}");

    let seen = seen.lock().unwrap().clone();
    let methods: Vec<String> = seen.iter().map(|seen| format!("{} {}", seen.method, seen.message["method"].as_str().unwrap_or_default())).collect();
    assert_eq!(methods, ["POST initialize", "POST notifications/initialized", "POST tools/list", "POST tools/call", "DELETE "]);
    assert_eq!(seen[0].session, None);
    assert!(seen[1..].iter().all(|seen| seen.session.as_deref() == Some("s-42")), "{seen:?}");
}

/// A failed call's `%` is doubled for the harness that reads the error as a
/// format string, and for no other.
#[test]
fn the_bridge_escapes_a_failed_calls_percents_for_antigravity_alone() {
    let (url, _) = serve();
    for (harness, said) in [(Some("antigravity"), "70%% Core"), (Some("codex"), "70% Core"), (None, "70% Core")] {
        let mut bridge = Bridge::start_for(&url, harness);
        bridge.say(json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {}}));
        assert_eq!(bridge.next()["id"], 0);
        bridge.say(json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "fail"}}));
        assert_eq!(bridge.next(), json!({"jsonrpc": "2.0", "id": 1, "result": {"content": [{"type": "text", "text": said}], "isError": true}}), "{harness:?}");
        let (status, rest) = bridge.end();
        assert!(status.success() && rest.is_empty(), "{harness:?}: {status:?} {rest:?}");
    }
}

/// An address that is missing or not `http(s)://` is refused at once,
/// with a non-zero exit and a reason on stderr that never repeats it. So
/// is any argument at all, good address or not, with or without one in
/// the environment: the address goes in `PILL_MCP_HTTP_URL` only.
#[test]
fn the_bridge_refuses_a_bad_address_at_once() {
    let good = "http://127.0.0.1:9/mcp?key=secret-key";
    for args in [
        vec!["mcp-http"],
        vec!["mcp-http", good],
        vec!["mcp-http", "ftp://user:secret-key@x/mcp"],
        vec!["mcp-http", "https:///mcp"],
        vec!["mcp-http", "a", "secret-key"],
    ] {
        for env in [None, Some(good)] {
            if args.len() == 1 && env.is_some() {
                continue; // the one good start: served, not refused
            }
            let mut command = node();
            command.args(&args).stdin(Stdio::null());
            match env {
                Some(url) => command.env("PILL_MCP_HTTP_URL", url),
                None => command.env_remove("PILL_MCP_HTTP_URL"),
            };
            let out = command.output().unwrap();
            assert_eq!(out.status.code(), Some(2), "{args:?} {env:?}");
            let said = String::from_utf8_lossy(&out.stderr);
            assert!(said.contains("pill-node mcp-http:") && said.contains("PILL_MCP_HTTP_URL") && !said.contains("secret-key"), "{args:?}: {said}");
            assert!(out.stdout.is_empty());
        }
    }
    // A bad address through the environment, as a run gives it.
    // One with a user name, token or password, which the client would
    // sign in with, is refused too: the hub and the node never give one.
    for url in ["", "ftp://user:secret-key@x/mcp", "https:///mcp", "http://user:secret-key@127.0.0.1:9/mcp", "HTTPS://secret-key@127.0.0.1:9/mcp"] {
        let out = node().arg("mcp-http").env("PILL_MCP_HTTP_URL", url).stdin(Stdio::null()).output().unwrap();
        assert!(!out.status.success(), "{url:?}");
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(said.contains("pill-node mcp-http:") && !said.contains("secret-key"), "{url:?}: {said}");
        assert!(out.stdout.is_empty());
    }
}
