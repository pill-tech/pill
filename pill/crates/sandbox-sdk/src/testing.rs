//! Test support for provider plugins (feature `testing`): a stand-in HTTP
//! API that records every request and answers faults on demand, a runner
//! that runs the plugin's binary as pill does and fails on any secret it
//! prints, and the conformance checks every provider passes alike.
//!
//! ```ignore
//! let mock = MockApi::start(|req| match req.path() { "/sandboxes" => Reply::json(200, json!([])), _ => Reply::error(404, "not_found", "no") });
//! let plugin = Plugin::new(env!("CARGO_BIN_EXE_pill-sandbox-acme")).env("ACME_API_URL", &mock.url).secret("ACME_API_KEY", "acme_test_key");
//! conformance::ids_are_checked_first(&plugin, &mock, &["status", "stop", "kill", "destroy", "resume", "exec", "sync", "endpoint"]);
//! // `true`: 402 is `payment_required` and 429 `rate_limited` (`Provider { v12_codes: true, .. }`).
//! conformance::refusals_are_json(&plugin, &mock, &["status", "--", "sbx_1"], true);
//! conformance::broken_answers_are_json(&plugin, &mock, &["status", "--", "sbx_1"]);
//! conformance::no_secret_is_echoed(&plugin, &mock, &["status", "--", "sbx_1"]);
//! conformance::answers_within_its_time(&plugin, &mock, &["resume", "--", "sbx_1"], 5);
//! // v1.7, for one that declares `capabilities.daemon`:
//! let mut daemon = plugin.daemon();
//! assert_eq!(daemon.ask("status", json!({ "sandbox_id": "sbx_1" }))["ok"], true);
//! ```

use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

/// One request the stand-in got.
#[derive(Debug, Clone, PartialEq)]
pub struct Seen {
    pub method: String,
    /// The path and query, as sent.
    pub target: String,
    /// Header names lowercased.
    pub headers: BTreeMap<String, String>,
    /// The body as JSON (`null` if none, or not JSON).
    pub body: Value,
    pub raw_body: Vec<u8>,
}

impl Seen {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(&name.to_ascii_lowercase()).map(String::as_str)
    }

    /// The path without its query.
    pub fn path(&self) -> &str {
        self.target.split_once('?').map(|(p, _)| p).unwrap_or(&self.target)
    }

    pub fn query(&self) -> &str {
        self.target.split_once('?').map(|(_, q)| q).unwrap_or("")
    }
}

/// A fault in place of an answer.
#[derive(Debug, Clone, PartialEq)]
pub enum Fault {
    /// A `200` whose `Content-Length` says more than is sent: the
    /// connection closes after these bytes (JSON cut short).
    Truncated(String),
    /// Nothing for this long, then the connection closes.
    Stall(Duration),
    /// The connection closes with no answer.
    Close,
    /// A `500` whose error message repeats every header and the target the
    /// request came with: a plugin that shows an API's message as it is
    /// prints its own key back (the runner then fails).
    EchoRequest,
}

/// What the stand-in answers.
#[derive(Debug, Clone, PartialEq)]
pub struct Reply {
    pub status: u16,
    pub body: Vec<u8>,
    pub fault: Option<Fault>,
    /// Its `Content-Type`; None: `application/json`.
    pub content_type: Option<&'static str>,
}

impl Reply {
    pub fn json(status: u16, body: Value) -> Reply {
        let body = if body.is_null() { Vec::new() } else { body.to_string().into_bytes() };
        Reply { status, body, fault: None, content_type: None }
    }

    /// `{"error": {"code", "message"}}`.
    pub fn error(status: u16, code: &str, message: &str) -> Reply {
        Reply::json(status, json!({ "error": { "code": code, "message": message } }))
    }

    /// A body as it is, JSON or not.
    pub fn raw(status: u16, body: &str) -> Reply {
        Reply { status, body: body.as_bytes().to_vec(), fault: None, content_type: None }
    }

    /// Server-sent events, as written on the wire.
    pub fn events(body: &str) -> Reply {
        Reply { content_type: Some("text/event-stream"), ..Reply::raw(200, body) }
    }

    pub fn fault(fault: Fault) -> Reply {
        Reply { status: 0, body: Vec::new(), fault: Some(fault), content_type: None }
    }
}

type Handler = dyn Fn(&Seen) -> Reply + Send + Sync;

/// A stand-in HTTP API on `127.0.0.1`: `url` is its base, every request is
/// kept in [`MockApi::seen`], and [`MockApi::always`] answers every request
/// alike (a fault, a refusal) until [`MockApi::clear`].
#[derive(Clone)]
pub struct MockApi {
    pub url: String,
    seen: Arc<Mutex<Vec<Seen>>>,
    always: Arc<Mutex<Option<Reply>>>,
    connections: Arc<AtomicUsize>,
}

impl MockApi {
    /// Started at `http://127.0.0.1:<port>`, answering with `handler`, each
    /// request on a connection of its own.
    pub fn start(handler: impl Fn(&Seen) -> Reply + Send + Sync + 'static) -> MockApi {
        MockApi::started(None, handler)
    }

    /// As [`MockApi::start`], but each connection is kept for the next
    /// request, and closed, with no word of it, once `idle` passes without one.
    pub fn start_kept(idle: Duration, handler: impl Fn(&Seen) -> Reply + Send + Sync + 'static) -> MockApi {
        MockApi::started(Some(idle), handler)
    }

    fn started(kept: Option<Duration>, handler: impl Fn(&Seen) -> Reply + Send + Sync + 'static) -> MockApi {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port for the stand-in");
        let url = format!("http://{}", listener.local_addr().expect("its address"));
        let mock = MockApi { url, seen: Arc::default(), always: Arc::default(), connections: Arc::default() };
        let handler: Arc<Handler> = Arc::new(handler);
        let (seen, always, connections) = (mock.seen.clone(), mock.always.clone(), mock.connections.clone());
        std::thread::spawn(move || {
            for conn in listener.incoming() {
                let Ok(conn) = conn else { continue };
                connections.fetch_add(1, Ordering::Relaxed);
                let (handler, seen, always) = (handler.clone(), seen.clone(), always.clone());
                std::thread::spawn(move || serve(conn, kept, handler.as_ref(), &seen, &always));
            }
        });
        mock
    }

    /// Every request so far, oldest first.
    pub fn seen(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }

    /// How many connections were made to it so far.
    pub fn connections(&self) -> usize {
        self.connections.load(Ordering::Relaxed)
    }

    pub fn forget(&self) {
        self.seen.lock().unwrap().clear();
    }

    /// Every request answered `reply` from now on.
    pub fn always(&self, reply: Reply) {
        *self.always.lock().unwrap() = Some(reply);
    }

    /// Back to the handler.
    pub fn clear(&self) {
        *self.always.lock().unwrap() = None;
    }
}

fn send(conn: &mut TcpStream, kept: bool, status: u16, content_type: &str, body: &[u8]) {
    let closes = if kept { "" } else { "Connection: close\r\n" };
    let mut whole = format!("HTTP/1.1 {status} X\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\n{closes}\r\n", body.len()).into_bytes();
    whole.extend_from_slice(body);
    let _ = conn.write_all(&whole);
    let _ = conn.flush();
}

fn serve(mut conn: TcpStream, kept: Option<Duration>, handler: &Handler, seen: &Mutex<Vec<Seen>>, always: &Mutex<Option<Reply>>) {
    let Ok(clone) = conn.try_clone() else { return };
    let _ = conn.set_read_timeout(kept);
    let mut reader = BufReader::new(clone);
    while serve_one(&mut conn, &mut reader, kept.is_some(), handler, seen, always) && kept.is_some() {}
}

/// Answers one request: whether the connection may carry another.
fn serve_one(conn: &mut TcpStream, reader: &mut BufReader<TcpStream>, kept: bool, handler: &Handler, seen: &Mutex<Vec<Seen>>, always: &Mutex<Option<Reply>>) -> bool {
    let mut line = String::new();
    if reader.read_line(&mut line).unwrap_or(0) == 0 {
        return false;
    }
    let mut parts = line.split_whitespace();
    let (method, target) = (parts.next().unwrap_or("").to_owned(), parts.next().unwrap_or("").to_owned());
    let mut headers = BTreeMap::new();
    loop {
        let mut h = String::new();
        if reader.read_line(&mut h).unwrap_or(0) == 0 {
            return false;
        }
        let h = h.trim_end();
        if h.is_empty() {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_owned());
        }
    }
    let len: usize = headers.get("content-length").and_then(|v| v.parse().ok()).unwrap_or(0);
    let mut raw_body = vec![0; len];
    if reader.read_exact(&mut raw_body).is_err() {
        return false;
    }
    let body: Value = serde_json::from_slice(&raw_body).unwrap_or(Value::Null);
    let req = Seen { method, target, headers, body, raw_body };
    seen.lock().unwrap().push(req.clone());
    let fixed = always.lock().unwrap().clone();
    let reply = fixed.unwrap_or_else(|| handler(&req));
    match reply.fault {
        None => {
            send(conn, kept, reply.status, reply.content_type.unwrap_or("application/json"), &reply.body);
            return true;
        }
        Some(Fault::Truncated(part)) => {
            let _ = write!(conn, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{part}", part.len() + 64);
            let _ = conn.flush();
        }
        Some(Fault::Stall(d)) => std::thread::sleep(d),
        Some(Fault::Close) => {}
        Some(Fault::EchoRequest) => {
            let said: Vec<String> = req.headers.iter().map(|(k, v)| format!("{k}: {v}")).collect();
            let body = json!({ "error": { "code": "echo", "message": format!("{} {} {}", req.target, said.join("; "), String::from_utf8_lossy(&req.raw_body)) } });
            send(conn, false, 500, "application/json", body.to_string().as_bytes());
        }
    }
    false
}

/// What one run of the plugin did.
#[derive(Debug, Clone)]
pub struct Out {
    pub code: i32,
    pub stdout: String,
    /// Stdout's bytes as printed (`exec` passes binary output through).
    pub raw_stdout: Vec<u8>,
    pub stderr: String,
    /// The last line of stdout, as JSON (`null` if none, or not JSON).
    pub json: Value,
    pub took: Duration,
}

impl Out {
    /// The error code, for a failure.
    pub fn error_code(&self) -> Option<&str> {
        self.json["error"]["code"].as_str()
    }
}

/// The environment pill passes a plugin besides its own variables, each
/// when it is set (`docs/pill-sandbox-plugin-spec.md`).
pub const PASSED_ENV: &[&str] = &["PATH", "HOME", "TMPDIR", "LANG"];

/// A plugin's binary, run as pill runs it: a clean environment holding
/// [`PASSED_ENV`], what [`Plugin::env`] adds, and its secrets. Every run
/// fails the test if any secret reaches stdout or stderr, if a failed run
/// shows a failure-only secret, or if it panics (bare, or as the JSON
/// answer [`crate::json_panics`] makes of one).
#[derive(Clone)]
pub struct Plugin {
    pub bin: PathBuf,
    pub env: Vec<(String, String)>,
    /// Values never to be printed: its credentials.
    pub secrets: Vec<String>,
    /// Values a successful run may print but a failed one never does (a
    /// private endpoint's header values, on stdout for the hub).
    pub failure_secrets: Vec<String>,
}

impl std::fmt::Debug for Plugin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let hidden = |v: &str| self.secrets.iter().chain(&self.failure_secrets).any(|s| s == v);
        let env: Vec<String> = self.env.iter().map(|(k, v)| if hidden(v) { format!("{k}=[redacted]") } else { format!("{k}={v}") }).collect();
        f.debug_struct("Plugin")
            .field("bin", &self.bin)
            .field("env", &env)
            .field("secrets", &format_args!("[{} redacted]", self.secrets.len()))
            .field("failure_secrets", &format_args!("[{} redacted]", self.failure_secrets.len()))
            .finish()
    }
}

/// Whether an answer is a panic [`crate::json_panics`] made JSON of.
pub fn is_panic_answer(json: &Value) -> bool {
    json["error"]["code"] == "internal" && json["error"]["message"].as_str().is_some_and(|m| m.contains("panicked at"))
}

impl Plugin {
    pub fn new(bin: impl Into<PathBuf>) -> Plugin {
        Plugin { bin: bin.into(), env: Vec::new(), secrets: Vec::new(), failure_secrets: Vec::new() }
    }

    pub fn env(mut self, name: &str, value: &str) -> Plugin {
        self.env.push((name.into(), value.into()));
        self
    }

    /// A secret set under `name`, never to be printed.
    pub fn secret(mut self, name: &str, value: &str) -> Plugin {
        self.secrets.push(value.into());
        self.env(name, value)
    }

    /// A value never to be printed, success or failure, that the plugin is
    /// not given in its environment.
    pub fn never_print(mut self, value: &str) -> Plugin {
        self.secrets.push(value.into());
        self
    }

    /// A value a failed run never prints, though a successful one may on
    /// stdout, in its answer: a header value its API hands it for
    /// `endpoint`'s answer, which the plugin scrubs from its failures
    /// ([`crate::Fail::scrub`]). It is never printed on stderr.
    pub fn never_print_on_failure(mut self, value: &str) -> Plugin {
        self.failure_secrets.push(value.into());
        self
    }

    pub fn run(&self, args: &[&str]) -> Out {
        self.run_with(args, None, &[])
    }

    /// The command that runs it, with pill's environment and its own.
    fn command(&self, args: &[&str]) -> Command {
        let mut cmd = Command::new(&self.bin);
        cmd.args(args).env_clear();
        for name in PASSED_ENV {
            if let Some(value) = std::env::var_os(name) {
                cmd.env(name, value);
            }
        }
        for (k, v) in &self.env {
            cmd.env(k, v);
        }
        cmd
    }

    /// Its daemon (v1.7), started and ready.
    pub fn daemon(&self) -> Daemon {
        Daemon::start(self)
    }

    pub fn run_with(&self, args: &[&str], stdin: Option<&[u8]>, extra: &[(&str, &str)]) -> Out {
        let mut cmd = self.command(args);
        for (k, v) in extra {
            cmd.env(k, v);
        }
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped()).stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() });
        let started = Instant::now();
        let mut child = cmd.spawn().unwrap_or_else(|err| panic!("{} could not start: {err}", self.bin.display()));
        if let Some(input) = stdin {
            let mut pipe = child.stdin.take().expect("its stdin");
            let _ = pipe.write_all(input);
        }
        let out = child.wait_with_output().expect("its end");
        let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
        let json = stdout.lines().rev().find(|l| !l.trim().is_empty()).and_then(|l| serde_json::from_str(l).ok()).unwrap_or(Value::Null);
        let o = Out { code: out.status.code().unwrap_or(-1), stdout, raw_stdout: out.stdout.clone(), stderr: String::from_utf8_lossy(&out.stderr).into_owned(), json, took: started.elapsed() };
        let failed = o.code != 0;
        let long = |s: &&String| s.len() >= crate::redact::SECRET_LEAST;
        for secret in self.secrets.iter().filter(long) {
            assert!(!o.stdout.contains(secret.as_str()) && !o.stderr.contains(secret.as_str()), "{args:?} printed a secret: {} / {}", o.stdout, o.stderr);
        }
        // A failure-only secret is the answer on stdout of a run that works,
        // and nowhere else: never on stderr, whatever the run did.
        for secret in self.failure_secrets.iter().filter(long) {
            assert!(!o.stderr.contains(secret.as_str()), "{args:?} printed a failure-only secret on stderr: {}", o.stderr);
            assert!(!failed || !o.stdout.contains(secret.as_str()), "{args:?} failed and printed a failure-only secret: {}", o.stdout);
        }
        assert!(!o.stderr.contains("panicked"), "{args:?} panicked bare: {}", o.stderr);
        assert!(!is_panic_answer(&o.json), "{args:?} panicked: {}", o.stdout);
        o
    }
}

/// The longest a test waits for a daemon to say anything.
const SAYS_WITHIN: Duration = Duration::from_secs(60);

/// A plugin's daemon (`<plugin> daemon`), asked as pill asks one. Every line
/// it says is looked through for its secrets, as a run's output is, and every
/// request is held to one answer.
pub struct Daemon {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: mpsc::Receiver<String>,
    stderr: Option<std::thread::JoinHandle<String>>,
    plugin: Plugin,
    last: u64,
    /// Answers that came while another was waited for.
    early: BTreeMap<u64, Value>,
    answered: Vec<u64>,
}

impl Daemon {
    fn start(plugin: &Plugin) -> Daemon {
        let mut child = plugin.command(&["daemon"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap_or_else(|err| panic!("{} could not start: {err}", plugin.bin.display()));
        let (stdin, stdout, stderr) = (child.stdin.take(), child.stdout.take().expect("its stdout"), child.stderr.take().expect("its stderr"));
        let (says, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if says.send(line).is_err() {
                    return;
                }
            }
        });
        let stderr = std::thread::spawn(move || {
            let mut said = Vec::new();
            let _ = BufReader::new(stderr).read_to_end(&mut said);
            String::from_utf8_lossy(&said).into_owned()
        });
        let mut daemon = Daemon { child, stdin, lines, stderr: Some(stderr), plugin: plugin.clone(), last: 0, early: BTreeMap::new(), answered: Vec::new() };
        assert_eq!(daemon.line(), json!({ "ready": true, "api": 1, "protocol": "1.7" }));
        daemon
    }

    /// The next line it says, looked through for its secrets.
    fn line(&mut self) -> Value {
        let line = self.lines.recv_timeout(SAYS_WITHIN).expect("a line of the daemon's");
        for secret in &self.plugin.secrets {
            assert!(!line.contains(secret.as_str()), "the daemon printed a secret: {line}");
        }
        let said: Value = serde_json::from_str(&line).unwrap_or_else(|err| panic!("not JSON ({err}): {line}"));
        if said["ok"] == false {
            for secret in &self.plugin.failure_secrets {
                assert!(!line.contains(secret.as_str()), "a failure showed a failure-only secret: {line}");
            }
        }
        said
    }

    /// Writes one line, as it is.
    pub fn write(&mut self, line: &str) {
        let stdin = self.stdin.as_mut().expect("its stdin is open");
        stdin.write_all(line.as_bytes()).and_then(|()| stdin.write_all(b"\n")).and_then(|()| stdin.flush()).expect("the daemon reads");
    }

    /// Asks one thing, given `timeout_ms`: its id.
    pub fn send(&mut self, method: &str, params: Value, timeout_ms: u64) -> u64 {
        self.last += 1;
        self.write(&json!({ "id": self.last, "method": method, "params": params, "timeout_ms": timeout_ms }).to_string());
        self.last
    }

    pub fn cancel(&mut self, id: u64) {
        self.write(&json!({ "method": "cancel", "params": { "id": id } }).to_string());
    }

    /// The next answer that comes, whichever request it is of.
    pub fn next_answer(&mut self) -> Value {
        if let Some((_, early)) = self.early.pop_first() {
            return early;
        }
        self.read_answer()
    }

    fn read_answer(&mut self) -> Value {
        let said = self.line();
        let id = said["id"].as_u64().unwrap_or_else(|| panic!("an answer with no id: {said}"));
        assert!(!self.answered.contains(&id), "{id} was answered twice: {said}");
        self.answered.push(id);
        said
    }

    /// The one answer to `id`.
    pub fn answer(&mut self, id: u64) -> Value {
        loop {
            if let Some(said) = self.early.remove(&id) {
                return said;
            }
            let said = self.read_answer();
            self.early.insert(said["id"].as_u64().unwrap_or_default(), said);
        }
    }

    /// Asks one thing and waits for its answer.
    pub fn ask(&mut self, method: &str, params: Value) -> Value {
        let id = self.send(method, params, 60_000);
        self.answer(id)
    }

    /// Ends its stdin and waits for it to exit: its code, the answers that
    /// came meanwhile, and what it said on stderr.
    pub fn close(mut self) -> (i32, Vec<Value>, String) {
        drop(self.stdin.take());
        let mut late: Vec<Value> = std::mem::take(&mut self.early).into_values().collect();
        // Its stdout ends as it does.
        while let Ok(line) = self.lines.recv_timeout(SAYS_WITHIN) {
            let said: Value = serde_json::from_str(&line).expect("JSON");
            assert!(!self.answered.contains(&said["id"].as_u64().expect("an id")), "answered twice: {line}");
            late.push(said);
        }
        let code = self.child.wait().expect("its end").code().unwrap_or(-1);
        let stderr = self.stderr.take().and_then(|said| said.join().ok()).unwrap_or_default();
        for secret in self.plugin.secrets.iter().chain(&self.plugin.failure_secrets) {
            assert!(!stderr.contains(secret.as_str()), "the daemon printed a secret on stderr: {stderr}");
        }
        assert!(!stderr.contains("panicked"), "the daemon panicked: {stderr}");
        (code, late, stderr)
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The checks every provider plugin passes alike.
pub mod conformance {
    use super::*;

    /// Ids after `--` that must be refused before anything is asked.
    pub const BAD_IDS: &[&str] = &["-rf", "--x", "a\nb", "a\rb", ""];

    /// Every command that takes a sandbox's id refuses a bad one, a missing
    /// barrier and a missing id, `bad_args` with exit 2, before a single
    /// request. `commands` are those it has (`status`, `stop`, ...).
    pub fn ids_are_checked_first(plugin: &Plugin, mock: &MockApi, commands: &[&str]) {
        mock.forget();
        for command in commands {
            let mut cases: Vec<Vec<&str>> = BAD_IDS.iter().map(|id| vec![*command, "--", id]).collect();
            cases.push(vec![*command, "sbx_1"]);
            cases.push(vec![*command, "--"]);
            for args in cases {
                let out = plugin.run(&args);
                assert_eq!((out.code, out.error_code()), (2, Some("bad_args")), "{args:?}: {}", out.stdout);
            }
        }
        assert!(mock.seen().is_empty(), "a request went out before the arguments were checked: {:?}", mock.seen());
    }

    /// The statuses [`refusals_are_json`] answers, and the code each must be
    /// told as: `None` is any code the plugin names. `v1_2`: 402 is
    /// `payment_required` and 429 `rate_limited` (Protocol v1.2,
    /// `Provider { v12_codes: true, .. }`); otherwise the provider's own.
    pub fn refusal_codes(v1_2: bool) -> [(u16, Option<&'static str>); 7] {
        let (payment, rate) = if v1_2 { (Some(crate::codes::PAYMENT_REQUIRED), Some(crate::codes::RATE_LIMITED)) } else { (None, None) };
        [(401, Some("unauthorized")), (402, payment), (403, Some("unauthorized")), (404, Some("not_found")), (409, None), (429, rate), (502, None)]
    }

    /// Whether `out` tells the API's `status` refusal as the spec has it:
    /// a non-zero exit, one JSON error, and the code [`refusal_codes`]
    /// asks. Why not, if it does not.
    pub fn refusal_told(status: u16, out: &Out, v1_2: bool) -> Result<(), String> {
        if out.code == 0 || out.error_code().is_none() || !out.json["error"]["message"].is_string() {
            return Err(format!("{status}: no JSON error with a non-zero exit: {}", out.stdout));
        }
        let wanted = refusal_codes(v1_2).iter().find(|(s, _)| *s == status).and_then(|(_, code)| *code);
        match wanted {
            Some(code) if out.error_code() != Some(code) => Err(format!("{status}: told as {:?}, not {code:?}", out.error_code())),
            _ => Ok(()),
        }
    }

    /// The API's refusals as the spec's errors: a non-zero exit with one
    /// JSON error. `401` and `403` are `unauthorized`, `404` `not_found`;
    /// with `v1_2`, `402` is `payment_required` and `429` `rate_limited`;
    /// `409`, `502` (and, without `v1_2`, `402` and `429`) each an error the
    /// plugin names.
    pub fn refusals_are_json(plugin: &Plugin, mock: &MockApi, args: &[&str], v1_2: bool) {
        for (status, _) in refusal_codes(v1_2) {
            mock.always(Reply::error(status, &format!("e_{status}"), "refused"));
            let out = plugin.run(args);
            if let Err(why) = refusal_told(status, &out, v1_2) {
                panic!("{args:?}: {why}");
            }
        }
        mock.clear();
    }

    /// An answer cut short, not JSON, or a connection closed: a JSON error.
    pub fn broken_answers_are_json(plugin: &Plugin, mock: &MockApi, args: &[&str]) {
        for reply in [Reply::fault(Fault::Truncated(r#"{"id": "sbx_"#.into())), Reply::raw(200, "<html>"), Reply::fault(Fault::Close)] {
            mock.always(reply.clone());
            let out = plugin.run(args);
            assert!(out.code != 0 && out.error_code().is_some(), "{reply:?} {args:?}: {}", out.stdout);
        }
        mock.clear();
    }

    /// An API that repeats what it was sent (its key among it) in its
    /// error: the plugin's answer shows none of its secrets.
    pub fn no_secret_is_echoed(plugin: &Plugin, mock: &MockApi, args: &[&str]) {
        mock.always(Reply::fault(Fault::EchoRequest));
        let out = plugin.run(args);
        assert!(out.code != 0 && out.error_code().is_some(), "{args:?}: {}", out.stdout);
        mock.clear();
    }

    /// Slack [`answer_budget`] gives a call past its answer deadline: the
    /// process's start, its TLS setup and its exit, on a busy machine.
    pub const ANSWER_SLACK: Duration = Duration::from_secs(2);

    /// The most a call given `call_s` by pill may take: its time less
    /// [`crate::ANSWER_MARGIN`], and [`ANSWER_SLACK`] for starting the
    /// process, always half a second short of `call_s`, when the hub kills
    /// it. Past it, the plugin races the hub's kill.
    pub fn answer_budget(call_s: u64) -> Duration {
        let call = Duration::from_secs(call_s);
        (call.saturating_sub(crate::ANSWER_MARGIN) + ANSWER_SLACK).min(call.saturating_sub(Duration::from_millis(500)))
    }

    /// An API that never answers: given `call_s` by pill
    /// (`PILL_SANDBOX_TIMEOUT_S`), the plugin answers within
    /// [`answer_budget`], a JSON error or a `starting` state.
    pub fn answers_within_its_time(plugin: &Plugin, mock: &MockApi, args: &[&str], call_s: u64) {
        mock.always(Reply::fault(Fault::Stall(Duration::from_secs(call_s + 30))));
        let secs = call_s.to_string();
        let out = plugin.run_with(args, None, &[(crate::TIMEOUT_VAR, secs.as_str())]);
        assert!(out.took <= answer_budget(call_s), "{args:?} took {:?}, past {:?} of a {call_s} s call", out.took, answer_budget(call_s));
        assert!(out.json.is_object(), "{args:?}: {}", out.stdout);
        mock.clear();
    }

    /// v1.7: with no key, or one the API refuses, `daemon` exits non-zero
    /// with a JSON error and never says it is ready. `keyless` is `plugin`
    /// given no secret.
    pub fn a_daemon_needs_its_key(keyless: &Plugin, plugin: &Plugin, mock: &MockApi) {
        let out = keyless.run(&["daemon"]);
        assert!(out.code != 0 && out.error_code() == Some(crate::codes::NO_CREDENTIAL) && !out.stdout.contains("ready"), "{}", out.stdout);
        mock.always(Reply::error(401, "unauthorized", "no such key"));
        let out = plugin.run(&["daemon"]);
        assert!(out.code != 0 && out.error_code() == Some(crate::codes::UNAUTHORIZED) && !out.stdout.contains("ready"), "{}", out.stdout);
        mock.clear();
    }

    /// A command (its arguments and stdin), and the daemon's `method` and
    /// `params` that stand for it.
    pub type Alike<'a> = (&'a [&'a str], Option<&'a [u8]>, &'a str, Value);

    /// v1.7: each command (`args`, its stdin) is answered by the daemon, asked
    /// `method` with `params`, as it is run by itself: what it prints, its
    /// error's code and message, and `exec`'s output and exit code.
    pub fn a_daemon_answers_as_commands_do(plugin: &Plugin, asked: &[Alike]) {
        let mut daemon = plugin.daemon();
        for (args, stdin, method, params) in asked {
            let ran = plugin.run_with(args, *stdin, &[]);
            let said = daemon.ask(method, params.clone());
            let wanted = if *method == "exec" && ran.json["error"].is_null() {
                let b64 = |bytes: &[u8]| crate::redact::base64(bytes);
                json!({ "id": said["id"], "ok": true, "result": { "exit_code": ran.code, "stdout_b64": b64(&ran.raw_stdout), "stderr_b64": b64(ran.stderr.as_bytes()) } })
            } else if ran.code == 0 {
                json!({ "id": said["id"], "ok": true, "result": ran.json })
            } else {
                json!({ "id": said["id"], "ok": false, "error": ran.json["error"] })
            };
            assert_eq!(said, wanted, "{method} {params}, as {args:?}");
        }
        assert_eq!(daemon.close(), (0, vec![], String::new()));
    }

    /// v1.7: an API that repeats what it was sent, or breaks off, is told as an
    /// error with no secret in it, and the daemon goes on.
    pub fn a_daemon_outlives_a_broken_api(plugin: &Plugin, mock: &MockApi, method: &str, params: &Value) {
        let mut daemon = plugin.daemon();
        for fault in [Fault::EchoRequest, Fault::Close, Fault::Truncated(r#"{"id": "sbx_"#.into())] {
            mock.always(Reply::fault(fault.clone()));
            let said = daemon.ask(method, params.clone());
            assert!(said["ok"] == false && said["error"]["code"].is_string(), "{fault:?}: {said}");
        }
        mock.clear();
        assert_eq!(daemon.ask(method, params.clone())["ok"], true);
        assert_eq!(daemon.close(), (0, vec![], String::new()));
    }
}

#[cfg(test)]
mod tests {
    use super::conformance::{answer_budget, refusal_codes, refusal_told};
    use super::*;

    fn out(code: i32, json: Value) -> Out {
        Out { code, stdout: json.to_string(), raw_stdout: json.to_string().into_bytes(), stderr: String::new(), json, took: Duration::ZERO }
    }

    fn failed(code: &str) -> Out {
        out(1, json!({ "error": { "code": code, "message": "refused" } }))
    }

    #[test]
    fn v1_2_refusals_must_be_told_by_their_codes() {
        // A v1.2 provider: 402 and 429 by the spec's codes alone.
        assert!(refusal_told(402, &failed("payment_required"), true).is_ok());
        assert!(refusal_told(429, &failed("rate_limited"), true).is_ok());
        for wrong in ["e_402", "billing", "unauthorized"] {
            assert!(refusal_told(402, &failed(wrong), true).is_err(), "{wrong}");
        }
        assert!(refusal_told(429, &failed("e_429"), true).is_err());
        // Missing: no code, no JSON, or a success.
        assert!(refusal_told(402, &out(1, json!({ "error": { "message": "x" } })), true).is_err());
        assert!(refusal_told(429, &out(1, Value::Null), true).is_err());
        assert!(refusal_told(402, &out(0, json!({ "id": "x" })), true).is_err());
        // A v1.1 provider (boat.dev) names its own.
        assert!(refusal_told(402, &failed("e_402"), false).is_ok() && refusal_told(429, &failed("slow_down"), false).is_ok());
        // Either way, 401/403 are `unauthorized` and 404 `not_found`.
        for v1_2 in [false, true] {
            assert!(refusal_told(401, &failed("e_401"), v1_2).is_err() && refusal_told(403, &failed("unauthorized"), v1_2).is_ok());
            assert!(refusal_told(404, &failed("not_found"), v1_2).is_ok() && refusal_told(404, &failed("gone"), v1_2).is_err());
        }
        assert_eq!(refusal_codes(true).iter().filter(|(_, c)| c.is_some()).count(), 5);
        assert_eq!(refusal_codes(false).iter().filter(|(_, c)| c.is_some()).count(), 3);
    }

    #[cfg(unix)]
    #[test]
    fn a_panic_told_in_json_fails_the_run() {
        let panicked = json!({ "error": { "code": "internal", "message": "pill-sandbox-acme failed: panicked at src/lib.rs:1:1:\nboom" } });
        assert!(is_panic_answer(&panicked));
        assert!(!is_panic_answer(&json!({ "error": { "code": "internal", "message": "could not start" } })));
        assert!(!is_panic_answer(&json!({ "error": { "code": "bad_answer", "message": "it panicked at us" } })));
        let line = panicked.to_string();
        let plugin = Plugin::new("/bin/sh");
        let run = std::panic::catch_unwind(|| plugin.run(&["-c", &format!("printf '%s\\n' '{line}'; exit 1")]));
        let said = run.err().and_then(|p| p.downcast_ref::<String>().cloned()).expect("a panic answer fails the run");
        assert!(said.contains("panicked"), "{said}");
        // The same plugin failing plainly is a run like any other.
        let plain = plugin.run(&["-c", r#"echo '{"error":{"code":"internal","message":"could not start"}}'; exit 1"#]);
        assert_eq!((plain.code, plain.error_code()), (1, Some("internal")));
    }

    #[cfg(unix)]
    #[test]
    fn the_runner_hides_secrets_passes_pill_s_environment_and_keeps_failure_secrets_off_failures() {
        let plugin = Plugin::new("/bin/sh").secret("ACME_API_KEY", "acme-k3y-xyz").env("ACME_API_URL", "http://127.0.0.1:9").never_print_on_failure("hdr-s3cr3t");
        let shown = format!("{plugin:?}");
        assert!(!shown.contains("acme-k3y-xyz") && !shown.contains("hdr-s3cr3t") && shown.contains("ACME_API_URL=http://127.0.0.1:9"), "{shown}");
        // pill's environment, and nothing else of the test's.
        let out = plugin.run(&["-c", "echo \"path=${PATH:+set} home=${HOME:+set} url=$ACME_API_URL cargo=${CARGO_PKG_NAME:-unset}\""]);
        assert!(out.stdout.contains("path=set") && out.stdout.contains("url=http://127.0.0.1:9") && out.stdout.contains("cargo=unset"), "{}", out.stdout);
        assert_eq!(out.stdout.contains("home=set"), std::env::var_os("HOME").is_some());
        // A header value on success is the answer; on failure, a leak.
        let ok = plugin.run(&["-c", r#"echo '{"url":"https://a","public":false,"headers":{"X-T":"hdr-s3cr3t"}}'"#]);
        assert_eq!(ok.json["headers"]["X-T"], "hdr-s3cr3t");
        let leak = std::panic::catch_unwind(|| plugin.run(&["-c", r#"echo '{"error":{"code":"x","message":"hdr-s3cr3t"}}'; exit 1"#]));
        assert!(leak.is_err(), "a failure that shows a failure-only secret fails the run");
        let key = std::panic::catch_unwind(|| plugin.run(&["-c", "echo acme-k3y-xyz"]));
        assert!(key.is_err(), "a credential is never shown, even on success");
        // A header value on stderr is a leak even when the run works.
        let logged = std::panic::catch_unwind(|| plugin.run(&["-c", r#"echo 'hdr-s3cr3t' >&2; echo '{"url":"https://a","public":false,"headers":{"X-T":"hdr-s3cr3t"}}'"#]));
        assert!(logged.is_err(), "a failure-only secret on stderr fails the run, success or not");
    }

    #[test]
    fn a_call_answers_its_margin_before_pill_s_time() {
        assert_eq!(answer_budget(5), Duration::from_secs(4));
        assert_eq!(answer_budget(180), Duration::from_secs(179));
        // Always strictly under the hub's kill at `call_s`.
        assert_eq!(answer_budget(4), Duration::from_secs(3));
        assert_eq!(answer_budget(2), Duration::from_millis(1500));
        assert_eq!(answer_budget(1), Duration::from_millis(500));
        for call_s in 0..300 {
            assert!(answer_budget(call_s) < Duration::from_secs(call_s).max(Duration::from_millis(1)), "{call_s}");
        }
    }
}
