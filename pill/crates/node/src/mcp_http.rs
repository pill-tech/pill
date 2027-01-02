//! `pill-node mcp-http` (the address in [`URL_VAR`]): an MCP server over
//! stdio that carries every message to one MCP server reached at an
//! address (Streamable HTTP) and every answer back.
//!
//! A run is given its tool servers as commands it starts, so a project's
//! MCP server reached at an address is given to a run as this command, the
//! address in its environment ([`URL_VAR`]), never its arguments
//! ([`crate::harness_tools::project_tool_servers`]), whatever the harness.
//! It runs on the node's host, beside the harness.
//!
//! What a harness writes on stdin, one JSON-RPC message a line, is sent as
//! its own `POST` to the address. What comes back, one JSON object or a
//! batch, or an event stream of them, is written on stdout one message a
//! line, as it comes, in the server's own bytes (whitespace outside strings
//! dropped, U+2028 and U+2029 escaped). The session `initialize` starts
//! (`Mcp-Session-Id`) and the protocol version its answer names
//! (`MCP-Protocol-Version`) are sent with every later message. A session
//! the server has forgotten (a `404`) is started again with the harness's
//! own `initialize` and `notifications/initialized`, and the message sent
//! once more.
//!
//! A request is never left unanswered: when the server cannot be reached,
//! answers with an HTTP error, or ends its reply without answering, the
//! harness is given a JSON-RPC error for it instead. A notification that
//! fails is only said on stderr. A request the harness cancels
//! (`notifications/cancelled`) is dropped, and the cancel passed on.
//!
//! `initialize` is sent alone, and the next line read once it is answered,
//! so the session it starts is the one every later message carries.
//! Notifications and responses are sent in order, each given at most
//! [`NOTICE`]; the next line is read once the server has taken it. Other
//! requests go side by side (at most [`IN_FLIGHT`]), so a slow tool call
//! never holds up the rest. A reply is read until every request it carries
//! is answered, never longer. Every line reaches stdout whole, through one
//! writer.
//!
//! The client is a clean one: no proxy from the environment, no cookies, no
//! redirect to another origin. Nothing the bridge says on stderr or to the
//! harness carries the address, which may hold a key.
//!
//! Told by [`crate::tools::HARNESS_VAR`] that its harness reads a failed
//! call's text as a format string, it escapes that text, as a relay does
//! (`crate::tools::escape_error_percents`).
//!
//! Not carried: the server's own stream (`GET`), resuming a broken stream,
//! headers of the member's (a key goes in the address), and servers of the
//! older HTTP+SSE transport.

use std::collections::HashMap;
use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use reqwest::header::{ACCEPT, CONTENT_TYPE};
use reqwest::StatusCode;
use serde_json::{json, Value};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::{mpsc, Semaphore};
use tokio::task::{AbortHandle, JoinSet};

/// Said on stderr, never failing: a harness that has gone away (a closed
/// stderr) is no reason to stop.
macro_rules! say {
    ($($arg:tt)*) => {{
        let _ = std::io::Write::write_fmt(&mut std::io::stderr(), format_args!("pill-node mcp-http: {}\n", format_args!($($arg)*)));
    }};
}

/// The node's argument for this bridge: `pill-node mcp-http`, the address
/// in [`URL_VAR`].
pub const ARG: &str = "mcp-http";
/// Where the bridge reads the server's address: the environment, never the
/// command line, as the address may hold a key (`?key=`), and any local
/// user reads a process's arguments with `ps`. A harness hands a server's
/// environment to it unseen (Claude Code's MCP config is a file of the
/// run's own).
pub const URL_VAR: &str = "PILL_MCP_HTTP_URL";

/// The session the server names, sent back with every later message.
const SESSION_HEADER: &str = "mcp-session-id";
/// The protocol version `initialize` settled on, sent with every later
/// message.
const VERSION_HEADER: &str = "mcp-protocol-version";

/// Requests sent side by side at most.
const IN_FLIGHT: usize = 32;
/// How long requests still under way are waited for once stdin is closed.
const DRAIN: Duration = Duration::from_secs(3);
/// How long a notification or a response to the server is given, whole;
/// and a session's `initialize` the bridge sends again.
const NOTICE: Duration = Duration::from_secs(30);
/// How long a session's `DELETE` is given.
const GOODBYE: Duration = Duration::from_secs(2);
const CONNECT: Duration = Duration::from_secs(30);
/// A connection that has gone quiet is checked on: one that died silently
/// (a sleep, another network) is noticed.
const KEEPALIVE: Duration = Duration::from_secs(30);
const KEEPALIVE_INTERVAL: Duration = Duration::from_secs(10);
const KEEPALIVE_RETRIES: u32 = 3;
/// The longest a reply may say nothing: past any harness's own tool time.
const SILENCE: Duration = Duration::from_secs(3720);
/// The largest reply, or one event of a stream, taken.
const MOST: usize = 64 << 20;
/// Redirects followed at most, all within the address's origin.
const REDIRECTS: usize = 5;
/// Lines waiting for stdout at most.
const OUT_QUEUE: usize = 1024;

/// JSON-RPC's code for an error of the server's (the bridge's, here).
pub(crate) const SERVER_ERROR: i64 = -32000;
/// JSON-RPC's code for a line that is not JSON.
const PARSE_ERROR: i64 = -32700;

/// `pill-node mcp-http`, the address in [`URL_VAR`]: runs until stdin
/// closes. The exit code. Any argument is refused, and never repeated: an
/// address there would already have been shown to `ps`.
pub fn main(args: &[String]) -> i32 {
    let url = match address(args, std::env::var(URL_VAR).ok()) {
        Ok(url) => url,
        Err(why) => {
            say!("{why}");
            return 2;
        }
    };
    let url = match parse_url(&url) {
        Ok(url) => url,
        Err(why) => {
            say!("{why}");
            return 2;
        }
    };
    let runtime = match tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build() {
        Ok(runtime) => runtime,
        Err(err) => {
            say!("{err}");
            return 1;
        }
    };
    let escapes = std::env::var(crate::tools::HARNESS_VAR).is_ok_and(|harness| harness == crate::tools::ESCAPES_ERROR_PERCENTS);
    let result = runtime.block_on(async {
        let input = tokio::io::BufReader::new(tokio::io::stdin());
        if !escapes {
            return bridge(url, input, tokio::io::stdout()).await;
        }
        let (lines, session) = tokio::io::duplex(crate::tools::ESCAPING_PIPE);
        let (bridged, sent) = tokio::join!(bridge(url, input, session), crate::tools::escaping_error_percents(lines, tokio::io::stdout()));
        bridged?;
        Ok(sent?)
    });
    runtime.shutdown_timeout(Duration::from_millis(200));
    match result {
        Ok(()) => 0,
        Err(err) => {
            say!("{err}");
            1
        }
    }
}

/// What is said when the bridge is given any argument. Fixed words: the
/// argument itself is never repeated, as it may be an address with a key.
const NO_ARGUMENTS: &str = "takes no arguments: the MCP server's http:// or https:// address goes in PILL_MCP_HTTP_URL";
/// What is said when [`URL_VAR`] names no address.
const NO_ADDRESS: &str = "takes the MCP server's http:// or https:// address in PILL_MCP_HTTP_URL";

/// The address [`main`] bridges to: [`URL_VAR`]'s (`from_env`), with no
/// argument. Any argument is refused, as is an empty or missing address;
/// what is said ([`NO_ARGUMENTS`], [`NO_ADDRESS`]) never holds either.
fn address(args: &[String], from_env: Option<String>) -> Result<String, &'static str> {
    if !args.is_empty() {
        return Err(NO_ARGUMENTS);
    }
    match from_env {
        Some(url) if !url.trim().is_empty() => Ok(url),
        _ => Err(NO_ADDRESS),
    }
}

/// An MCP server's address, read: `http://` or `https://` (in any case),
/// with no whitespace or control character in it, and a whole host right
/// after the scheme ([`whole_authority`]). What is said of a bad one never
/// repeats it.
pub fn parse_url(text: &str) -> Result<reqwest::Url, String> {
    let text = text.trim();
    let lower = text.get(..8).unwrap_or(text).to_ascii_lowercase();
    let Some(scheme) = ["http://", "https://"].into_iter().find(|scheme| lower.starts_with(scheme)) else {
        return Err("the MCP server's address must start with http:// or https://".into());
    };
    if text.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("the MCP server's address holds a space or a control character".into());
    }
    if !whole_authority(&text[scheme.len()..]) {
        return Err("the MCP server's address names no whole host right after its scheme".into());
    }
    // A user name, token or password in it: the client would sign in with
    // it. Refused, as the hub and the node refuse it, and never said.
    if pill_proto::userinfo::mcp_address_has_userinfo(text) {
        return Err("the MCP server's address has a user name, token or password in it: give it without them".into());
    }
    let url = reqwest::Url::parse(text).map_err(|err| format!("the MCP server's address cannot be read: {err}"))?;
    if url.host_str().is_none_or(str::is_empty) {
        return Err("the MCP server's address names no host".into());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("the MCP server's address has a user name, token or password in it: give it without them".into());
    }
    Ok(url)
}

/// What follows an address's scheme starts with a whole host: one rule
/// for the node, the hub and the record (`pill_proto::whole_authority`).
pub use pill_proto::whole_authority;

/// How the bridge paces itself; the tests make it quicker.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Tuning {
    pub in_flight: usize,
    pub notice: Duration,
    pub drain: Duration,
}

impl Default for Tuning {
    fn default() -> Self {
        Tuning { in_flight: IN_FLIGHT, notice: NOTICE, drain: DRAIN }
    }
}

/// Carry every line of `input` to the server at `url`, and every answer to
/// `output`, until `input` ends.
pub async fn bridge<R, W>(url: reqwest::Url, input: R, output: W) -> anyhow::Result<()>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin + Send + 'static,
{
    bridge_tuned(url, input, output, Tuning::default()).await
}

/// [`bridge`], with headers of the server's own sent with every request
/// (a hub MCP server's plain and secret headers, `crate::mcp_host`): held
/// in memory, marked sensitive, and never said.
pub(crate) async fn bridge_with<R, W>(url: reqwest::Url, extra: reqwest::header::HeaderMap, input: R, output: W) -> anyhow::Result<()>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin + Send + 'static,
{
    bridge_headed(url, extra, input, output, Tuning::default()).await
}

pub(crate) async fn bridge_tuned<R, W>(url: reqwest::Url, input: R, output: W, tuning: Tuning) -> anyhow::Result<()>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin + Send + 'static,
{
    bridge_headed(url, reqwest::header::HeaderMap::new(), input, output, tuning).await
}

async fn bridge_headed<R, W>(url: reqwest::Url, extra: reqwest::header::HeaderMap, mut input: R, output: W, tuning: Tuning) -> anyhow::Result<()>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin + Send + 'static,
{
    let mut link = Link::new(url, tuning.notice)?;
    link.extra = extra;
    let link = Arc::new(link);
    let (out, lines) = mpsc::channel::<String>(OUT_QUEUE);
    let writer = tokio::spawn(write_lines(output, lines));
    let room = Arc::new(Semaphore::new(tuning.in_flight.max(1)));
    let flying = Flying::default();
    let mut running = JoinSet::new();
    let mut line = Vec::new();
    loop {
        line.clear();
        if input.read_until(b'\n', &mut line).await? == 0 {
            break;
        }
        while running.try_join_next().is_some() {}
        let Ok(text) = std::str::from_utf8(&line) else {
            say!("a line on stdin is not UTF-8: left out");
            send(&out, error_line(Value::Null, PARSE_ERROR, "the message is not UTF-8")).await;
            continue;
        };
        let text = text.trim();
        if text.is_empty() {
            continue;
        }
        let message: Value = match serde_json::from_str(text) {
            Ok(message) => message,
            Err(err) => {
                say!("a line on stdin is not JSON ({err}): left out");
                send(&out, error_line(Value::Null, PARSE_ERROR, "the message is not JSON")).await;
                continue;
            }
        };
        let body = text.to_owned();
        match Kind::of(&message) {
            Kind::Initialize => {
                if message.is_object() {
                    link.opening.lock().unwrap_or_else(std::sync::PoisonError::into_inner).initialize = Some(body.clone());
                }
                link.initialize(body, &message, &out).await;
            }
            Kind::Request => {
                let keys: Vec<String> = request_ids(&message).iter().map(id_key).collect();
                let (link, out, room, done) = (link.clone(), out.clone(), room.clone(), flying.clone());
                let task_keys = keys.clone();
                // The slot is taken in the task: stdin is read on, so a
                // cancel or a response that frees one always arrives.
                flying.spawn(&mut running, keys, move |generation| async move {
                    let Ok(_slot) = room.acquire_owned().await else { return };
                    link.exchange(body, &message, Mode::Request, Some(&out)).await;
                    done.done(&task_keys, generation);
                });
            }
            Kind::InOrder => {
                match message.get("method").and_then(Value::as_str) {
                    Some("notifications/initialized") => {
                        link.opening.lock().unwrap_or_else(std::sync::PoisonError::into_inner).initialized = Some(body.clone());
                    }
                    Some("notifications/cancelled") => {
                        if let Some(id) = message.pointer("/params/requestId") {
                            flying.cancel(id);
                        }
                    }
                    _ => {}
                }
                if let Some(rest) = link.notice(body, &out).await {
                    running.spawn(rest);
                }
            }
        }
    }
    // stdin is closed: what is under way is given a moment to be answered.
    if tokio::time::timeout(tuning.drain, async { while running.join_next().await.is_some() {} }).await.is_err() {
        say!("stdin closed with {} requests still under way: left unanswered", running.len());
        running.abort_all();
        while running.join_next().await.is_some() {}
    }
    link.goodbye().await;
    drop(out);
    let _ = writer.await;
    Ok(())
}

type Out = mpsc::Sender<String>;

/// The one writer of stdout: each line whole, flushed. A task dropped
/// half way (a cancelled request) can never leave half a line.
async fn write_lines<W: AsyncWrite + Unpin>(mut output: W, mut lines: mpsc::Receiver<String>) {
    let mut broken = false;
    while let Some(line) = lines.recv().await {
        if broken {
            continue;
        }
        let written = async {
            output.write_all(line.as_bytes()).await?;
            output.flush().await
        };
        if let Err(err) = written.await {
            say!("stdout: {err}");
            broken = true;
        }
    }
    let _ = output.flush().await;
}

async fn send(out: &Out, line: String) {
    let _ = out.send(line).await;
}

/// Requests under way, by id, to be dropped when the harness cancels one.
#[derive(Clone, Default)]
struct Flying {
    inner: Arc<StdMutex<FlyingMap>>,
}

#[derive(Default)]
struct FlyingMap {
    next: u64,
    tasks: HashMap<String, (u64, Arc<AbortHandle>)>,
}

impl Flying {
    fn locked(&self) -> std::sync::MutexGuard<'_, FlyingMap> {
        self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Start the task for the requests `keys`, kept under each until it is
    /// done ([`Flying::done`] with the generation it is given). The map is
    /// held while it starts, so it is there before it can be done.
    fn spawn<F>(&self, running: &mut JoinSet<()>, keys: Vec<String>, task: impl FnOnce(u64) -> F)
    where
        F: Future<Output = ()> + Send + 'static,
    {
        let mut map = self.locked();
        map.next += 1;
        let generation = map.next;
        let handle = Arc::new(running.spawn(task(generation)));
        for key in keys {
            map.tasks.insert(key, (generation, handle.clone()));
        }
    }

    /// A task is done: its keys go, unless a later request took them.
    fn done(&self, keys: &[String], generation: u64) {
        let mut map = self.locked();
        for key in keys {
            if map.tasks.get(key).is_some_and(|(kept, _)| *kept == generation) {
                map.tasks.remove(key);
            }
        }
    }

    /// The request `id` is cancelled: its task, if still under way, is
    /// dropped, and with it its connection and its slot.
    fn cancel(&self, id: &Value) -> bool {
        let Some((_, handle)) = self.locked().tasks.remove(&id_key(id)) else { return false };
        handle.abort();
        true
    }
}

/// An id as a key: its JSON text, so `1` and `"1"` are two.
fn id_key(id: &Value) -> String {
    id.to_string()
}

/// How one message from the harness is sent.
#[derive(Debug, PartialEq, Eq)]
enum Kind {
    /// `initialize` (alone, or in a batch): the next line is read once it
    /// is answered, in a new session.
    Initialize,
    /// Any other request, or a batch with requests: side by side.
    Request,
    /// A notification, a response, a batch of them: in order.
    InOrder,
}

impl Kind {
    fn of(message: &Value) -> Kind {
        let requests: Vec<&Value> = match message {
            Value::Array(items) => items.iter().filter(|item| is_request(item)).collect(),
            message if is_request(message) => vec![message],
            _ => Vec::new(),
        };
        if requests.iter().any(|request| request["method"] == "initialize") {
            Kind::Initialize
        } else if requests.is_empty() {
            Kind::InOrder
        } else {
            Kind::Request
        }
    }
}

/// A JSON-RPC request: a method, and an id that is not null.
fn is_request(message: &Value) -> bool {
    message.get("method").is_some_and(Value::is_string) && message.get("id").is_some_and(|id| !id.is_null())
}

/// The ids of the requests in a message (one, or a batch's).
pub(crate) fn request_ids(message: &Value) -> Vec<Value> {
    match message {
        Value::Array(items) => items.iter().filter(|item| is_request(item)).map(|item| item["id"].clone()).collect(),
        message if is_request(message) => vec![message["id"].clone()],
        _ => Vec::new(),
    }
}

/// The bridge's own JSON-RPC error, as a line.
pub(crate) fn error_line(id: Value, code: i64, message: &str) -> String {
    error_line_with(id, code, message, None)
}

/// [`error_line`], with `data` when there is some.
fn error_line_with(id: Value, code: i64, message: &str, data: Option<Value>) -> String {
    let mut error = json!({ "code": code, "message": message });
    if let Some(data) = data {
        error["data"] = data;
    }
    let mut line = minify(&json!({ "jsonrpc": "2.0", "id": id, "error": error }).to_string());
    line.push('\n');
    line
}

/// What [`TRANSIENT_KEY`] says of a bridge's own error that is passing.
const TRANSIENT: &str = "transient";
/// Where, in a bridge's own error's `data`, it says it is passing.
const TRANSIENT_KEY: &str = "pill_bridge";

/// Why the bridge answered a request itself: what it says, and whether it
/// is passing (the way to the server failed: unreachable, a reply cut
/// short or not JSON, or an HTTP status worth asking again for: 408, 429,
/// 5xx), never the server's own refusal (another 4xx, or a JSON-RPC error
/// it wrote).
struct Failed {
    why: String,
    transient: bool,
}

impl Failed {
    fn passing(why: impl Into<String>) -> Failed {
        Failed { why: why.into(), transient: true }
    }

    fn lasting(why: impl Into<String>) -> Failed {
        Failed { why: why.into(), transient: false }
    }

    /// Its line for request `id`: [`SERVER_ERROR`], marked passing in its
    /// `data` when it is ([`is_transient_bridge_error`]).
    fn line(&self, id: Value) -> String {
        let data = self.transient.then(|| json!({ TRANSIENT_KEY: TRANSIENT }));
        error_line_with(id, SERVER_ERROR, &self.why, data)
    }
}

/// An HTTP status worth asking again for: a time-out, too many requests,
/// or the server's own failure.
fn retryable(status: StatusCode) -> bool {
    status == StatusCode::REQUEST_TIMEOUT || status == StatusCode::TOO_MANY_REQUESTS || status.is_server_error()
}

/// Whether `answer` is the bridge's own error for a request it could not
/// have answered for a passing reason ([`Failed`]): asking again may be
/// answered, and what the server said before still stands. A server's own
/// refusal is never one.
pub(crate) fn is_transient_bridge_error(answer: &Value) -> bool {
    answer.pointer("/error/code").and_then(Value::as_i64) == Some(SERVER_ERROR) && answer.pointer(&format!("/error/data/{TRANSIENT_KEY}")).and_then(Value::as_str) == Some(TRANSIENT)
}

fn json_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r')
}

/// A JSON text (valid) as one line, in its own bytes: whitespace outside
/// strings dropped, U+2028 and U+2029 escaped (JSON lets them stand bare in
/// a string; a reader splitting lines may not). Key order and numbers are
/// as written.
pub(crate) fn minify(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let (mut in_string, mut escaped) = (false, false);
    for c in text.chars() {
        if in_string {
            match c {
                '\u{2028}' => out.push_str("\\u2028"),
                '\u{2029}' => out.push_str("\\u2029"),
                c => out.push(c),
            }
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_string = false;
            }
        } else if c == '"' {
            in_string = true;
            out.push(c);
        } else if !json_space(c) {
            out.push(c);
        }
    }
    out
}

/// The elements of a JSON array's text (valid, trimmed), each as written.
fn split_array(text: &str) -> Vec<&str> {
    let inner = text.strip_prefix('[').and_then(|text| text.strip_suffix(']')).unwrap_or_default();
    let mut pieces = Vec::new();
    let (mut depth, mut in_string, mut escaped, mut start) = (0usize, false, false, 0usize);
    for (at, c) in inner.char_indices() {
        if in_string {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_string = false;
            }
            continue;
        }
        match c {
            '"' => in_string = true,
            '[' | '{' => depth += 1,
            ']' | '}' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                pieces.push(inner[start..at].trim_matches(json_space));
                start = at + 1;
            }
            _ => {}
        }
    }
    let last = inner[start..].trim_matches(json_space);
    if !last.is_empty() || !pieces.is_empty() {
        pieces.push(last);
    }
    pieces
}

/// The messages of one JSON text from the server (one, or a batch's): each
/// as its own line, and read, for routing alone.
fn messages(raw: &str) -> Result<Vec<(String, Value)>, serde_json::Error> {
    let text = raw.trim_matches(json_space);
    let value: Value = serde_json::from_str(text)?;
    Ok(match value {
        Value::Array(items) => {
            let pieces = split_array(text);
            if pieces.len() == items.len() {
                pieces.into_iter().map(minify).zip(items).collect()
            } else {
                items.into_iter().map(|item| (minify(&item.to_string()), item)).collect()
            }
        }
        value => vec![(minify(text), value)],
    })
}

/// A reqwest error, said without the address it was for, with its causes.
fn plain(err: reqwest::Error) -> String {
    let err = err.without_url();
    let mut text = err.to_string();
    let mut source = std::error::Error::source(&err);
    while let Some(cause) = source {
        text.push_str(": ");
        text.push_str(&cause.to_string());
        source = cause.source();
    }
    text
}

/// A header value the bridge may send back: visible ASCII, not empty.
fn sendable(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|b| b.is_ascii_graphic())
}

/// Why a message is sent, and so what of its reply is taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// The harness's `initialize`: the session and version are taken.
    Initialize,
    /// Any other request.
    Request,
    /// The bridge's own `initialize`, for a session the server forgot: the
    /// session and version are taken, and nothing reaches the harness.
    Reinit,
}

impl Mode {
    fn initializing(self) -> bool {
        matches!(self, Mode::Initialize | Mode::Reinit)
    }
}

/// The harness's own opening, kept to start a session again.
#[derive(Clone, Default)]
struct Opening {
    initialize: Option<String>,
    initialized: Option<String>,
}

/// The server, and what is kept of the session with it.
struct Link {
    client: reqwest::Client,
    url: reqwest::Url,
    /// Headers of the server's own, sent with every request.
    extra: reqwest::header::HeaderMap,
    session: StdMutex<Option<String>>,
    version: StdMutex<Option<String>>,
    opening: StdMutex<Opening>,
    /// One `initialize` at a time: the harness's, or a session started
    /// again.
    starting: tokio::sync::Mutex<()>,
    own_ids: AtomicU64,
    notice: Duration,
}

impl Link {
    fn new(url: reqwest::Url, notice: Duration) -> anyhow::Result<Link> {
        let client = reqwest::Client::builder()
            .no_proxy()
            .connect_timeout(CONNECT)
            .tcp_keepalive(KEEPALIVE)
            .tcp_keepalive_interval(KEEPALIVE_INTERVAL)
            .tcp_keepalive_retries(KEEPALIVE_RETRIES)
            .read_timeout(SILENCE)
            .user_agent(concat!("pill-node/", env!("PILL_STAMPED_VERSION"), " mcp-http"))
            .redirect(reqwest::redirect::Policy::custom(|attempt| {
                let same = attempt.previous().first().is_some_and(|first| first.origin() == attempt.url().origin());
                if attempt.previous().len() > REDIRECTS {
                    attempt.error("too many redirects")
                } else if same {
                    attempt.follow()
                } else {
                    attempt.stop()
                }
            }))
            .build()
            .map_err(|err| anyhow::anyhow!("the HTTP client did not start: {}", plain(err)))?;
        Ok(Link {
            client,
            url,
            extra: reqwest::header::HeaderMap::new(),
            session: StdMutex::new(None),
            version: StdMutex::new(None),
            opening: StdMutex::new(Opening::default()),
            starting: tokio::sync::Mutex::new(()),
            own_ids: AtomicU64::new(1),
            notice,
        })
    }

    fn session(&self) -> Option<String> {
        self.session.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    /// The session and its version, forgotten; what they were.
    fn forget_session(&self) -> (Option<String>, Option<String>) {
        let session = self.session.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        let version = self.version.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        (session, version)
    }

    fn headers(&self, mut request: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        if !self.extra.is_empty() {
            request = request.headers(self.extra.clone());
        }
        if let Some(session) = self.session() {
            request = request.header(SESSION_HEADER, session);
        }
        if let Some(version) = self.version.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone() {
            request = request.header(VERSION_HEADER, version);
        }
        request
    }

    fn post(&self, body: String) -> reqwest::RequestBuilder {
        let request = self.client.post(self.url.clone()).header(CONTENT_TYPE, "application/json").header(ACCEPT, "application/json, text/event-stream").body(body);
        self.headers(request)
    }

    /// The harness's `initialize`: a new session, the one before ended
    /// (best effort, on its own).
    async fn initialize(&self, body: String, message: &Value, out: &Out) {
        let _one = self.starting.lock().await;
        if let (Some(session), version) = self.forget_session() {
            let mut request = self.client.delete(self.url.clone()).headers(self.extra.clone()).header(SESSION_HEADER, session).timeout(GOODBYE);
            if let Some(version) = version {
                request = request.header(VERSION_HEADER, version);
            }
            tokio::spawn(async move {
                let _ = request.send().await;
            });
        }
        self.exchange(body, message, Mode::Initialize, Some(out)).await;
    }

    /// Send one request (or a batch with requests) and write what answers
    /// it; a request left unanswered is given an error. A session the
    /// server forgot is started again, and the message sent once more.
    async fn exchange(&self, body: String, message: &Value, mode: Mode, out: Option<&Out>) {
        let mut waiting = request_ids(message);
        let mut again = mode == Mode::Request;
        let why = loop {
            let sent = self.session();
            let response = match self.post(body.clone()).send().await {
                Ok(response) => response,
                Err(err) => break Some(Failed::passing(format!("the MCP server could not be reached: {}", plain(err)))),
            };
            if response.status() == StatusCode::NOT_FOUND
                && again
                && let Some(expired) = sent
            {
                again = false;
                drop(response);
                if self.restart(&expired).await {
                    continue;
                }
                break Some(Failed::lasting("the MCP server forgot its session (HTTP 404) and a new one could not be started"));
            }
            break match self.reply(response, &mut waiting, mode, out).await {
                Ok(()) if waiting.is_empty() => None,
                Ok(()) => Some(Failed::passing("the MCP server's reply did not answer this request")),
                Err(failed) => Some(failed),
            };
        };
        let Some(failed) = why else { return };
        say!("{}", failed.why);
        if let Some(out) = out {
            for id in waiting {
                send(out, failed.line(id)).await;
            }
        }
    }

    /// Send a notification or a response (or a batch of them), in order:
    /// once the server has taken it (the head of its reply, within the
    /// notice), the next line is read. A body, which is rare, is read on
    /// its own, within the same time.
    async fn notice(self: &Arc<Self>, body: String, out: &Out) -> Option<impl Future<Output = ()> + Send + 'static> {
        let mut again = true;
        loop {
            let sent = self.session();
            let response = match self.post(body.clone()).timeout(self.notice).send().await {
                Ok(response) => response,
                Err(err) => {
                    say!("a notification could not be sent: {}", plain(err));
                    return None;
                }
            };
            if response.status() == StatusCode::NOT_FOUND
                && again
                && let Some(expired) = sent
            {
                again = false;
                drop(response);
                if self.restart(&expired).await {
                    continue;
                }
                say!("the MCP server forgot its session (HTTP 404) and a new one could not be started");
                return None;
            }
            if matches!(response.status(), StatusCode::ACCEPTED | StatusCode::NO_CONTENT) {
                return None;
            }
            let (link, out) = (self.clone(), out.clone());
            return Some(async move {
                if let Err(failed) = link.reply(response, &mut Vec::new(), Mode::Request, Some(&out)).await {
                    say!("{}", failed.why);
                }
            });
        }
    }

    /// The server forgot the session `expired` (a `404`): start a new one
    /// with the harness's own `initialize` (under an id of the bridge's;
    /// its answer reaches nobody) and `notifications/initialized`. Done
    /// once whoever asks first: one that finds the session already
    /// changed only sends again. Whether there is a session to send in.
    async fn restart(&self, expired: &str) -> bool {
        let _one = self.starting.lock().await;
        match self.session() {
            Some(now) if now != expired => return true,
            None => return false,
            Some(_) => {}
        }
        let opening = self.opening.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let Some(mut message) = opening.initialize.and_then(|line| serde_json::from_str::<Value>(&line).ok()) else {
            return false;
        };
        message["id"] = json!(format!("pill-mcp-http-{}", self.own_ids.fetch_add(1, Ordering::Relaxed)));
        self.forget_session();
        let mut waiting = vec![message["id"].clone()];
        let answered = match self.post(message.to_string()).timeout(self.notice).send().await {
            Ok(response) if response.status().is_success() => self.reply(response, &mut waiting, Mode::Reinit, None).await.is_ok() && waiting.is_empty(),
            Ok(_) | Err(_) => false,
        };
        if !answered {
            return false;
        }
        if let Some(initialized) = opening.initialized
            && let Ok(response) = self.post(initialized).timeout(self.notice).send().await
        {
            drop(response);
        }
        say!("the MCP server forgot its session: a new one was started");
        true
    }

    /// Read one reply: a stream of events, or a body of JSON (or nothing),
    /// until every request it carries is answered, never longer.
    async fn reply(&self, mut response: reqwest::Response, waiting: &mut Vec<Value>, mode: Mode, out: Option<&Out>) -> Result<(), Failed> {
        // Only `initialize` names the session: a late reply to a message
        // of a session before never brings it back.
        if mode.initializing()
            && let Some(session) = response.headers().get(SESSION_HEADER).and_then(|value| value.to_str().ok()).filter(|value| sendable(value))
        {
            *self.session.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(session.to_owned());
        }
        let status = response.status();
        let ok = status.is_success();
        let kind = response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .map(|value| value.split(';').next().unwrap_or_default().trim().to_ascii_lowercase())
            .unwrap_or_default();
        let expecting = !waiting.is_empty();
        let mut answer = Answer { ok, waiting, mode, said: None };
        if kind == "text/event-stream" {
            let mut events = Sse::default();
            // Once its requests are answered the rest of the stream is not
            // waited for: the response is dropped, and its connection.
            while !(expecting && answer.waiting.is_empty()) {
                match response.chunk().await {
                    Ok(Some(chunk)) => {
                        for data in events.feed(&chunk).map_err(Failed::lasting)? {
                            self.event(&data, &mut answer, out).await;
                        }
                    }
                    Ok(None) => {
                        if let Some(data) = events.finish() {
                            self.event(&data, &mut answer, out).await;
                        }
                        break;
                    }
                    Err(err) => return Err(Failed::passing(format!("the MCP server's stream broke off: {}", plain(err)))),
                }
            }
        } else {
            let mut body = Vec::new();
            loop {
                match response.chunk().await {
                    Ok(Some(chunk)) if body.len() + chunk.len() > MOST => return Err(Failed::lasting("the MCP server's reply is too large")),
                    Ok(Some(chunk)) => body.extend_from_slice(&chunk),
                    Ok(None) => break,
                    Err(err) if ok => return Err(Failed::passing(format!("the MCP server's reply broke off: {}", plain(err)))),
                    Err(_) => break,
                }
            }
            if !body.trim_ascii().is_empty() {
                let text = String::from_utf8_lossy(&body);
                if self.emit(&text, &mut answer, out).await.is_err() && ok {
                    return Err(Failed::passing("the MCP server's reply is not JSON"));
                }
            }
        }
        if ok {
            return Ok(());
        }
        let mut why = format!("the MCP server answered HTTP {status}");
        if let Some(said) = answer.said {
            why.push_str(": ");
            why.push_str(&said.chars().take(200).collect::<String>());
        }
        Err(Failed { why, transient: retryable(status) })
    }

    /// One event of a stream: its data, JSON.
    async fn event(&self, data: &str, answer: &mut Answer<'_>, out: Option<&Out>) {
        if let Err(err) = self.emit(data, answer, out).await {
            say!("an event of the MCP server's stream is not JSON ({err}): left out");
        }
    }

    /// Write the messages of one JSON text (one, or a batch's), each a
    /// line in the server's own bytes. Only JSON-RPC 2.0 messages are
    /// passed on.
    async fn emit(&self, raw: &str, answer: &mut Answer<'_>, out: Option<&Out>) -> Result<(), serde_json::Error> {
        for (mut line, message) in messages(raw)? {
            if message.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
                if answer.ok {
                    say!("the MCP server sent something that is not a JSON-RPC 2.0 message: left out");
                } else if answer.said.is_none() {
                    answer.said = message.pointer("/error/message").and_then(Value::as_str).map(str::to_owned);
                }
                continue;
            }
            let answers = match (message.get("method"), message.get("id")) {
                (None, Some(id)) => answer.waiting.iter().position(|waiting| waiting == id),
                _ => None,
            };
            if !answer.ok {
                // An error's body is passed on only where it answers a
                // request of this message; what it says is kept for the rest.
                if answer.said.is_none() {
                    answer.said = message.pointer("/error/message").and_then(Value::as_str).map(str::to_owned);
                }
                if answers.is_none() {
                    continue;
                }
            }
            if let Some(at) = answers {
                answer.waiting.swap_remove(at);
                if answer.mode.initializing()
                    && let Some(version) = message.pointer("/result/protocolVersion").and_then(Value::as_str).filter(|version| sendable(version))
                {
                    *self.version.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(version.to_owned());
                }
            }
            if let Some(out) = out {
                line.push('\n');
                send(out, line).await;
            }
        }
        Ok(())
    }

    /// The end of the session, said to the server; best effort.
    async fn goodbye(&self) {
        if self.session().is_none() {
            return;
        }
        let request = self.headers(self.client.delete(self.url.clone())).timeout(GOODBYE);
        let _ = request.send().await;
    }
}

/// What is known of one reply as it is read.
struct Answer<'a> {
    /// A 2xx.
    ok: bool,
    /// The requests of the message sent that are not answered yet.
    waiting: &'a mut Vec<Value>,
    mode: Mode,
    /// What an error reply said, its first `error.message`.
    said: Option<String>,
}

/// An event stream read as it comes: the data of each event, whole. Lines
/// end in `\n`, `\r\n` or `\r`, and may be split anywhere between chunks;
/// comments and fields other than `data` are left out. What is kept of a
/// line not ended yet is never scanned twice.
#[derive(Default)]
pub(crate) struct Sse {
    pending: Vec<u8>,
    /// How much of `pending` holds no line end.
    scanned: usize,
    data: String,
    has_data: bool,
    started: bool,
}

impl Sse {
    /// Take one chunk; the data of each event it ends.
    pub(crate) fn feed(&mut self, bytes: &[u8]) -> Result<Vec<String>, String> {
        self.pending.extend_from_slice(bytes);
        let mut events = Vec::new();
        let (mut start, mut from) = (0, self.scanned);
        loop {
            let Some(at) = self.pending[from..].iter().position(|&b| b == b'\n' || b == b'\r') else {
                from = self.pending.len();
                break;
            };
            let end = from + at;
            let next = if self.pending[end] == b'\r' {
                match self.pending.get(end + 1) {
                    Some(b'\n') => end + 2,
                    Some(_) => end + 1,
                    // A `\r` last: a `\n` may follow in the next chunk.
                    None => {
                        from = end;
                        break;
                    }
                }
            } else {
                end + 1
            };
            let line = String::from_utf8_lossy(&self.pending[start..end]).into_owned();
            self.line(&line, &mut events);
            start = next;
            from = next;
        }
        self.pending.drain(..start);
        self.scanned = from - start;
        if self.pending.len() > MOST || self.data.len() > MOST {
            return Err("an event of the MCP server's stream is too large".into());
        }
        Ok(events)
    }

    /// The stream ended: the data of an event it did not end with a blank
    /// line, if any.
    pub(crate) fn finish(&mut self) -> Option<String> {
        if !self.pending.is_empty() {
            let pending = std::mem::take(&mut self.pending);
            self.scanned = 0;
            let line = String::from_utf8_lossy(pending.strip_suffix(b"\r").unwrap_or(&pending)).into_owned();
            self.line(&line, &mut Vec::new());
        }
        self.dispatch()
    }

    fn line(&mut self, line: &str, events: &mut Vec<String>) {
        let line = if self.started {
            line
        } else {
            self.started = true;
            line.strip_prefix('\u{feff}').unwrap_or(line)
        };
        if line.is_empty() {
            events.extend(self.dispatch());
            return;
        }
        if line.starts_with(':') {
            return;
        }
        let (field, value) = match line.split_once(':') {
            Some((field, value)) => (field, value.strip_prefix(' ').unwrap_or(value)),
            None => (line, ""),
        };
        if field == "data" {
            self.data.push_str(value);
            self.data.push('\n');
            self.has_data = true;
        }
    }

    fn dispatch(&mut self) -> Option<String> {
        if !std::mem::take(&mut self.has_data) {
            return None;
        }
        let mut data = std::mem::take(&mut self.data);
        if data.ends_with('\n') {
            data.pop();
        }
        (!data.trim().is_empty()).then_some(data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use tokio::io::AsyncReadExt;
    use tokio::net::TcpListener;
    use tokio::sync::Notify;

    /// One request the stand-in server took.
    #[derive(Clone, Debug)]
    struct Seen {
        method: String,
        headers: HashMap<String, String>,
        body: String,
    }

    /// One reply of the stand-in server: its status, headers, and body in
    /// the pieces it is written in, each flushed with a pause between;
    /// written once `gate` (if any) is opened, and the connection kept open
    /// for `hold` after it.
    struct Reply {
        status: u16,
        headers: Vec<(String, String)>,
        chunks: Vec<Vec<u8>>,
        delay: Duration,
        gate: Option<Arc<Notify>>,
        hold: Duration,
    }

    impl Reply {
        fn json(body: &str) -> Reply {
            Reply {
                status: 200,
                headers: vec![("Content-Type".into(), "application/json".into())],
                chunks: vec![body.as_bytes().to_vec()],
                delay: Duration::ZERO,
                gate: None,
                hold: Duration::ZERO,
            }
        }
        fn answer(id: Value, result: Value) -> Reply {
            Reply::json(&json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string())
        }
        fn status(status: u16) -> Reply {
            Reply { status, headers: Vec::new(), chunks: Vec::new(), delay: Duration::ZERO, gate: None, hold: Duration::ZERO }
        }
        fn sse(chunks: &[&[u8]]) -> Reply {
            Reply {
                status: 200,
                headers: vec![("Content-Type".into(), "text/event-stream".into())],
                chunks: chunks.iter().map(|chunk| chunk.to_vec()).collect(),
                delay: Duration::from_millis(30),
                gate: None,
                hold: Duration::ZERO,
            }
        }
        fn with(mut self, name: &str, value: &str) -> Reply {
            self.headers.push((name.into(), value.into()));
            self
        }
        fn after(mut self, delay: Duration) -> Reply {
            self.delay = delay;
            self
        }
        fn gated(mut self, gate: &Arc<Notify>) -> Reply {
            self.gate = Some(gate.clone());
            self
        }
        fn held(mut self, hold: Duration) -> Reply {
            self.hold = hold;
            self
        }
    }

    type Script = Arc<dyn Fn(&Seen) -> Reply + Send + Sync>;
    type Log = Arc<StdMutex<Vec<Seen>>>;

    /// A stand-in Streamable HTTP server on loopback: one request a
    /// connection, each answered by `script`. Every request it took, in
    /// the order taken.
    async fn serve(script: Script) -> (reqwest::Url, Log) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = reqwest::Url::parse(&format!("http://{}/mcp", listener.local_addr().unwrap())).unwrap();
        let seen: Log = Arc::new(StdMutex::new(Vec::new()));
        let log = seen.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else { return };
                let (script, log) = (script.clone(), log.clone());
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut byte = [0u8; 4096];
                    let head_end = loop {
                        if let Some(at) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            break at;
                        }
                        let n = socket.read(&mut byte).await.unwrap_or(0);
                        if n == 0 {
                            return;
                        }
                        buf.extend_from_slice(&byte[..n]);
                    };
                    let head = String::from_utf8_lossy(&buf[..head_end]).into_owned();
                    let mut lines = head.split("\r\n");
                    let method = lines.next().unwrap_or_default().split(' ').next().unwrap_or_default().to_owned();
                    let headers: HashMap<String, String> =
                        lines.filter_map(|line| line.split_once(':')).map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_owned())).collect();
                    let length: usize = headers.get("content-length").and_then(|n| n.parse().ok()).unwrap_or(0);
                    let mut body = buf[head_end + 4..].to_vec();
                    while body.len() < length {
                        let n = socket.read(&mut byte).await.unwrap_or(0);
                        if n == 0 {
                            break;
                        }
                        body.extend_from_slice(&byte[..n]);
                    }
                    let seen = Seen { method, headers, body: String::from_utf8_lossy(&body).into_owned() };
                    log.lock().unwrap().push(seen.clone());
                    let reply = script(&seen);
                    if let Some(gate) = &reply.gate {
                        gate.notified().await;
                    }
                    let mut head = format!("HTTP/1.1 {} X\r\nConnection: close\r\n", reply.status);
                    for (name, value) in &reply.headers {
                        head.push_str(&format!("{name}: {value}\r\n"));
                    }
                    let streaming = reply.headers.iter().any(|(_, value)| value == "text/event-stream");
                    if !streaming {
                        head.push_str(&format!("Content-Length: {}\r\n", reply.chunks.iter().map(Vec::len).sum::<usize>()));
                    }
                    head.push_str("\r\n");
                    if streaming {
                        let _ = socket.write_all(head.as_bytes()).await;
                        let _ = socket.flush().await;
                        for chunk in &reply.chunks {
                            tokio::time::sleep(reply.delay).await;
                            let _ = socket.write_all(chunk).await;
                            let _ = socket.flush().await;
                        }
                    } else {
                        tokio::time::sleep(reply.delay).await;
                        let _ = socket.write_all(head.as_bytes()).await;
                        let _ = socket.write_all(&reply.chunks.concat()).await;
                        let _ = socket.flush().await;
                    }
                    tokio::time::sleep(reply.hold).await;
                    let _ = socket.shutdown().await;
                });
            }
        });
        (url, seen)
    }

    /// Run the bridge over `input` to `url`: every line it wrote.
    async fn run(url: reqwest::Url, input: &str) -> Vec<String> {
        run_tuned(url, input, Tuning::default()).await
    }

    async fn run_tuned(url: reqwest::Url, input: &str, tuning: Tuning) -> Vec<String> {
        let (writer, mut reader) = tokio::io::duplex(1 << 20);
        let input = input.as_bytes().to_vec();
        let done = tokio::spawn(async move { bridge_tuned(url, std::io::Cursor::new(input), writer, tuning).await });
        let mut out = String::new();
        tokio::time::timeout(Duration::from_secs(20), reader.read_to_string(&mut out)).await.expect("stdout ends when the bridge does").unwrap();
        tokio::time::timeout(Duration::from_secs(20), done).await.expect("the bridge ends when stdin does").unwrap().unwrap();
        out.lines().map(str::to_owned).collect()
    }

    /// The bridge on a live stdin: what feeds it, and its stdout line by
    /// line.
    struct Live {
        feed: tokio::io::DuplexStream,
        out: tokio::io::BufReader<tokio::io::DuplexStream>,
        done: tokio::task::JoinHandle<anyhow::Result<()>>,
    }

    impl Live {
        fn start(url: reqwest::Url, tuning: Tuning) -> Live {
            let (writer, reader) = tokio::io::duplex(1 << 16);
            let (feed, input) = tokio::io::duplex(1 << 16);
            let done = tokio::spawn(bridge_tuned(url, tokio::io::BufReader::new(input), writer, tuning));
            Live { feed, out: tokio::io::BufReader::new(reader), done }
        }
        async fn say(&mut self, message: Value) {
            self.feed.write_all(format!("{message}\n").as_bytes()).await.unwrap();
        }
        async fn next(&mut self) -> Value {
            let mut line = String::new();
            tokio::time::timeout(Duration::from_secs(20), self.out.read_line(&mut line)).await.expect("a line in time").unwrap();
            serde_json::from_str(&line).unwrap_or_else(|err| panic!("{line:?}: {err}"))
        }
        async fn end(self) -> String {
            let Live { feed, mut out, done } = self;
            drop(feed);
            tokio::time::timeout(Duration::from_secs(20), done).await.expect("the bridge ends when stdin does").unwrap().unwrap();
            let mut rest = String::new();
            out.read_to_string(&mut rest).await.unwrap();
            rest
        }
    }

    /// Wait until the stand-in has taken a message of `method`.
    async fn taken(seen: &Log, method: &str) {
        let by = std::time::Instant::now() + Duration::from_secs(20);
        while !seen.lock().unwrap().iter().any(|seen| method_of(seen) == method) {
            assert!(std::time::Instant::now() < by, "the server never took {method}");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    fn parsed(lines: &[String]) -> Vec<Value> {
        lines.iter().map(|line| serde_json::from_str(line).unwrap_or_else(|err| panic!("{line}: {err}"))).collect()
    }

    fn method_of(seen: &Seen) -> String {
        serde_json::from_str::<Value>(&seen.body).ok().and_then(|body| body["method"].as_str().map(str::to_owned)).unwrap_or_default()
    }

    fn id_of(seen: &Seen) -> Value {
        serde_json::from_str::<Value>(&seen.body).map(|body| body["id"].clone()).unwrap_or(Value::Null)
    }

    fn session_of(seen: &Seen) -> Option<&str> {
        seen.headers.get("mcp-session-id").map(String::as_str)
    }

    fn opened(seen: &Seen) -> Reply {
        Reply::answer(id_of(seen), json!({"protocolVersion": "2025-06-18", "capabilities": {}, "serverInfo": {"name": "stand-in", "version": "1"}}))
    }

    /// A server that keeps a session: `initialize` starts it, everything
    /// after must carry it.
    fn with_session() -> Script {
        Arc::new(|seen: &Seen| match (seen.method.as_str(), method_of(seen).as_str()) {
            ("DELETE", _) => Reply::status(200),
            (_, "initialize") => opened(seen).with("Mcp-Session-Id", "session-1"),
            _ if session_of(seen) != Some("session-1") => Reply::status(400),
            (_, "notifications/initialized") => Reply::status(202),
            (_, "tools/list") => Reply::answer(id_of(seen), json!({"tools": [{"name": "echo"}]})),
            (_, "tools/call") => Reply::answer(id_of(seen), json!({"content": [{"type": "text", "text": "ok"}]})),
            _ => Reply::status(404),
        })
    }

    const OPENING: &str = concat!(
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"1"}}}"#,
        "\n",
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        "\n",
    );

    /// `initialize` starts the session; every later message carries it and
    /// the protocol version, a notification's `202` writes nothing, and
    /// the session is ended when stdin closes.
    #[tokio::test]
    async fn the_session_initialize_starts_is_carried_by_every_later_message() {
        let (url, seen) = serve(with_session()).await;
        let input = format!(
            "{OPENING}\n{}\n{}\n",
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
            r#"{"jsonrpc":"2.0","id":"three","method":"tools/call","params":{"name":"echo","arguments":{}}}"#
        );
        let lines = run(url, &input).await;
        let out = parsed(&lines);
        assert_eq!(out.len(), 3, "initialize, tools/list and tools/call answered; the notification wrote nothing: {lines:?}");
        assert_eq!(out[0]["id"], 1);
        assert_eq!(out[0]["result"]["serverInfo"]["name"], "stand-in");
        let later: Vec<&Value> = out[1..].iter().map(|message| &message["id"]).collect();
        assert!(later.contains(&&json!(2)) && later.contains(&&json!("three")), "{later:?}");
        assert!(out[1..].iter().all(|message| message.get("error").is_none()), "{out:?}");
        let seen = seen.lock().unwrap().clone();
        assert_eq!(seen.len(), 5, "four POSTs and the DELETE: {seen:?}");
        assert!(!seen[0].headers.contains_key("mcp-session-id"), "initialize starts a session, never carries one");
        assert_eq!(seen[0].headers.get("accept").map(String::as_str), Some("application/json, text/event-stream"));
        assert_eq!(seen[0].headers.get("content-type").map(String::as_str), Some("application/json"));
        for later in &seen[1..] {
            assert_eq!(session_of(later), Some("session-1"), "{later:?}");
            assert_eq!(later.headers.get("mcp-protocol-version").map(String::as_str), Some("2025-06-18"), "{later:?}");
        }
        assert_eq!(seen[1].body, r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#, "sent as the harness wrote it");
        assert_eq!(seen.last().unwrap().method, "DELETE");
    }

    /// A JSON reply with U+2028 and U+2029 in its strings is written as one
    /// line, with both escaped; a batch is a line a message; a 2xx body that
    /// is not JSON-RPC 2.0 is left out.
    #[tokio::test]
    async fn a_json_reply_is_one_line_a_message_with_line_separators_escaped() {
        let script: Script = Arc::new(|seen: &Seen| match method_of(seen).as_str() {
            "tools/call" => Reply::json(&format!(
                "{{\n  \"jsonrpc\": \"2.0\",\n  \"id\": {},\n  \"result\": {{\"text\": \"one\u{2028}two\u{2029}three\\nfour\"}}\n}}",
                id_of(seen)
            )),
            "notifications/lax" => Reply::json("{}"),
            "" => Reply::json("[ {\"jsonrpc\":\"2.0\",\"id\":7,\"result\":{}} ,\n {\"jsonrpc\":\"2.0\",\"id\":8,\"result\":{\"n\":[8, \"x,]\"]}} ]"),
            _ => Reply::status(202),
        });
        let (url, _) = serve(script).await;
        let lines = run(
            url,
            "{\"jsonrpc\":\"2.0\",\"id\":5,\"method\":\"tools/call\"}\n\n{\"jsonrpc\":\"2.0\",\"method\":\"notifications/lax\"}\n[{\"jsonrpc\":\"2.0\",\"id\":7,\"method\":\"a\"},{\"jsonrpc\":\"2.0\",\"id\":8,\"method\":\"b\"}]\n",
        )
        .await;
        assert_eq!(lines.len(), 3, "{lines:?}");
        // The tool call goes side by side with the batch: found by its id.
        let out = parsed(&lines);
        let at = out.iter().position(|message| message["id"] == 5).unwrap_or_else(|| panic!("{lines:?}"));
        assert!(!lines[at].contains('\u{2028}') && !lines[at].contains('\u{2029}'), "{}", lines[at]);
        assert!(lines[at].contains("\\u2028") && lines[at].contains("\\u2029"), "{}", lines[at]);
        assert_eq!(out[at]["result"]["text"], "one\u{2028}two\u{2029}three\nfour", "the same string once read");
        let batch: Vec<&String> = lines.iter().enumerate().filter(|(i, _)| *i != at).map(|(_, line)| line).collect();
        assert_eq!(batch, [r#"{"jsonrpc":"2.0","id":7,"result":{}}"#, r#"{"jsonrpc":"2.0","id":8,"result":{"n":[8,"x,]"]}}"#], "a batch's answers in its order");
    }

    /// The server's own bytes reach the harness: key order, numbers past
    /// 64 bits and spaces inside strings, in a body, a batch and a stream.
    #[tokio::test]
    async fn a_reply_reaches_the_harness_in_the_servers_own_bytes() {
        const RESULT: &str = "{\n  \"properties\": {\"z\": 1, \"a\": 2},\n  \"big\": 1180591620717411303424,\n  \"text\": \"a b  c\"\n}";
        const WANT: &str = r#"{"properties":{"z":1,"a":2},"big":1180591620717411303424,"text":"a b  c"}"#;
        let script: Script = Arc::new(|seen: &Seen| {
            let id = id_of(seen);
            match method_of(seen).as_str() {
                "body" => Reply::json(&format!("{{\"jsonrpc\": \"2.0\", \"id\": {id}, \"result\": {RESULT}}}")),
                "stream" => Reply::sse(&[format!("data: {{\"jsonrpc\":\"2.0\",\"id\":{id},\n").as_bytes(), format!("data: \"result\": {}}}\n\n", RESULT.replace('\n', " ")).as_bytes()]),
                _ => Reply::json(&format!("[{{\"jsonrpc\":\"2.0\",\"id\":3,\"result\":{RESULT}}}]")),
            }
        });
        let (url, _) = serve(script).await;
        let lines = run(
            url,
            "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"body\"}\n{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"stream\"}\n[{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"batch\"}]\n",
        )
        .await;
        let mut lines = lines.clone();
        lines.sort();
        assert_eq!(lines, (1..=3).map(|id| format!(r#"{{"jsonrpc":"2.0","id":{id},"result":{WANT}}}"#)).collect::<Vec<_>>());
    }

    /// An event stream split across chunks anywhere, with `\r\n`, comments,
    /// other fields and `data` over several lines, is written a message a
    /// line, as each event ends.
    #[tokio::test]
    async fn an_event_stream_split_anywhere_is_written_a_message_a_line() {
        let script: Script = Arc::new(|_: &Seen| {
            Reply::sse(&[
                b": a comment\r\nevent: message\r\nid: 1\r\nretry: 10\r\ndata: {\"jsonrpc\":\"2.0\",\"method\":\"notifications/progress\",",
                b"\"params\":{\"progress\":1}}\r",
                b"\n\r\ndata: {\"jsonrpc\":\"2.0\",\n",
                b"data: \"id\":9,\"result\":{\"text\":\"caf\xc3",
                b"\xa9\xe2\x80\xa8\"}}\n\n:keep-alive\n\n",
                b"data: \n\n",
            ])
        });
        let (url, _) = serve(script).await;
        let lines = run(url, "{\"jsonrpc\":\"2.0\",\"id\":9,\"method\":\"tools/call\"}\n").await;
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!(lines[1].contains("\\u2028"));
        let out = parsed(&lines);
        assert_eq!(out[0]["params"]["progress"], 1);
        assert_eq!(out[1]["id"], 9);
        assert_eq!(out[1]["result"]["text"], "café\u{2028}");
    }

    /// A stream the server keeps open after its answer holds nothing up:
    /// `initialize`'s is dropped once answered, so the next line is read.
    #[tokio::test]
    async fn a_stream_kept_open_after_its_answer_holds_nothing_up() {
        let script: Script = Arc::new(|seen: &Seen| match (seen.method.as_str(), method_of(seen).as_str()) {
            ("DELETE", _) => Reply::status(200),
            (_, "initialize") => {
                let event = format!("data: {}\n\n", json!({"jsonrpc": "2.0", "id": id_of(seen), "result": {"protocolVersion": "2025-06-18"}}));
                Reply::sse(&[event.as_bytes()]).with("Mcp-Session-Id", "s").held(Duration::from_secs(120))
            }
            (_, "notifications/initialized") => Reply::status(202),
            (_, "tools/call") => {
                let event = format!("data: {}\n\n", json!({"jsonrpc": "2.0", "id": id_of(seen), "result": {}}));
                Reply::sse(&[event.as_bytes()]).held(Duration::from_secs(120))
            }
            _ => Reply::answer(id_of(seen), json!({"tools": []})),
        });
        let (url, _) = serve(script).await;
        let input = format!("{OPENING}{}\n{}\n", r#"{"jsonrpc":"2.0","id":2,"method":"tools/call"}"#, r#"{"jsonrpc":"2.0","id":3,"method":"tools/list"}"#);
        let started = std::time::Instant::now();
        let out = parsed(&run(url, &input).await);
        let mut ids: Vec<String> = out.iter().map(|message| message["id"].to_string()).collect();
        ids.sort();
        assert_eq!(ids, ["1", "2", "3"]);
        assert!(started.elapsed() < Duration::from_secs(60), "no stream was waited out: {:?}", started.elapsed());
    }

    /// A request the harness cancels is dropped: the cancel is passed on,
    /// nothing is written for it, and its slot is free for the next.
    #[tokio::test]
    async fn a_cancelled_request_is_dropped_and_its_slot_freed() {
        let script: Script = Arc::new(|seen: &Seen| match method_of(seen).as_str() {
            "hang" => Reply::answer(id_of(seen), json!({})).after(Duration::from_secs(120)),
            "notifications/cancelled" => Reply::status(202),
            _ => Reply::answer(id_of(seen), json!({"tools": []})),
        });
        let (url, seen) = serve(script).await;
        let mut live = Live::start(url, Tuning { in_flight: 1, ..Tuning::default() });
        live.say(json!({"jsonrpc": "2.0", "id": 1, "method": "hang"})).await;
        taken(&seen, "hang").await;
        live.say(json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": 1, "reason": "timed out"}})).await;
        live.say(json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"})).await;
        assert_eq!(live.next().await["id"], 2, "the one slot was freed by the cancel");
        assert!(live.end().await.is_empty(), "nothing for the cancelled request");
        assert!(seen.lock().unwrap().iter().any(|seen| method_of(seen) == "notifications/cancelled"), "the cancel was passed on");
    }

    /// A notification the server never takes is given up on in time, and
    /// stdin is read on.
    #[tokio::test]
    async fn a_stalled_notification_never_holds_up_stdin_for_long() {
        let script: Script = Arc::new(|seen: &Seen| match method_of(seen).as_str() {
            "notifications/stall" => Reply::status(202).after(Duration::from_secs(120)),
            _ => Reply::answer(id_of(seen), json!({})),
        });
        let (url, _) = serve(script).await;
        let started = std::time::Instant::now();
        let tuning = Tuning { notice: Duration::from_millis(300), ..Tuning::default() };
        let out = parsed(&run_tuned(url, "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/stall\"}\n{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/list\"}\n", tuning).await);
        assert_eq!(out.len(), 1, "{out:?}");
        assert_eq!(out[0]["id"], 1);
        assert!(started.elapsed() < Duration::from_secs(60), "{:?}", started.elapsed());
    }

    /// A session the server has forgotten (a `404`) is started again with
    /// the harness's own opening, out of its sight, and the request sent
    /// once more; only `initialize` names the session after.
    #[tokio::test]
    async fn a_forgotten_session_is_started_again_out_of_the_harnesss_sight() {
        let starts = Arc::new(AtomicUsize::new(0));
        let script: Script = Arc::new(move |seen: &Seen| match (seen.method.as_str(), method_of(seen).as_str()) {
            ("DELETE", _) => Reply::status(200),
            (_, "initialize") => {
                let n = starts.fetch_add(1, Ordering::SeqCst) + 1;
                opened(seen).with("Mcp-Session-Id", &format!("s{n}"))
            }
            (_, "notifications/initialized") => Reply::status(202),
            _ if session_of(seen) == Some("s1") => Reply::status(404),
            _ if session_of(seen) != Some("s2") => Reply::status(400),
            // A late reply naming another session is never taken up.
            (_, "tools/list") => Reply::answer(id_of(seen), json!({"tools": []})).with("Mcp-Session-Id", "stale"),
            _ => Reply::answer(id_of(seen), json!({"content": []})),
        });
        let (url, seen) = serve(script).await;
        let input = format!("{OPENING}{}\n{}\n", r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#, r#"{"jsonrpc":"2.0","id":3,"method":"tools/call"}"#);
        // One at a time, so the order the server sees is the test's.
        let mut live = Live::start(url, Tuning { in_flight: 1, ..Tuning::default() });
        let mut lines = input.lines();
        live.feed.write_all(format!("{}\n{}\n", lines.next().unwrap(), lines.next().unwrap()).as_bytes()).await.unwrap();
        assert_eq!(live.next().await["id"], 1);
        live.feed.write_all(format!("{}\n", lines.next().unwrap()).as_bytes()).await.unwrap();
        let listed = live.next().await;
        assert_eq!((listed["id"].clone(), listed.get("error")), (json!(2), None), "{listed}");
        live.feed.write_all(format!("{}\n", lines.next().unwrap()).as_bytes()).await.unwrap();
        let called = live.next().await;
        assert_eq!((called["id"].clone(), called.get("error")), (json!(3), None), "{called}");
        assert!(live.end().await.is_empty(), "the bridge's own initialize was answered to nobody");
        let seen = seen.lock().unwrap().clone();
        let what: Vec<(String, Option<&str>)> = seen.iter().map(|seen| (format!("{} {}", seen.method, method_of(seen)), session_of(seen))).collect();
        let want: Vec<(String, Option<&str>)> = vec![
            ("POST initialize".into(), None),
            ("POST notifications/initialized".into(), Some("s1")),
            ("POST tools/list".into(), Some("s1")),
            ("POST initialize".into(), None),
            ("POST notifications/initialized".into(), Some("s2")),
            ("POST tools/list".into(), Some("s2")),
            ("POST tools/call".into(), Some("s2")),
            ("DELETE ".into(), Some("s2")),
        ];
        assert_eq!(what, want);
        let own = id_of(&seen[3]);
        assert!(own.as_str().is_some_and(|id| id.starts_with("pill-mcp-http-")), "under an id of the bridge's own: {own}");
    }

    /// A second `initialize` from the harness ends the session before
    /// (best effort) and starts a new one.
    #[tokio::test]
    async fn a_second_initialize_ends_the_session_before() {
        let starts = Arc::new(AtomicUsize::new(0));
        let script: Script = Arc::new(move |seen: &Seen| match (seen.method.as_str(), method_of(seen).as_str()) {
            ("DELETE", _) => Reply::status(200),
            _ => {
                let n = starts.fetch_add(1, Ordering::SeqCst) + 1;
                opened(seen).with("Mcp-Session-Id", &format!("s{n}"))
            }
        });
        let (url, seen) = serve(script).await;
        let init = |id: u32| format!("{}\n", json!({"jsonrpc": "2.0", "id": id, "method": "initialize", "params": {}}));
        assert_eq!(run(url, &(init(1) + &init(2))).await.len(), 2);
        let by = std::time::Instant::now() + Duration::from_secs(10);
        loop {
            let deletes: Vec<Option<String>> = seen.lock().unwrap().iter().filter(|seen| seen.method == "DELETE").map(|seen| session_of(seen).map(str::to_owned)).collect();
            if deletes.len() == 2 {
                assert!(deletes.contains(&Some("s1".into())) && deletes.contains(&Some("s2".into())), "{deletes:?}");
                break;
            }
            assert!(std::time::Instant::now() < by, "{deletes:?}");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    /// The address comes from the environment only, never the command
    /// line (it may hold a key): any argument is refused, with words that
    /// never repeat it.
    #[test]
    fn the_address_is_read_from_the_environment_only() {
        let at = "https://mcp.example/mcp?key=placeholder";
        assert_eq!(address(&[], Some(at.to_owned())).as_deref(), Ok(at));
        assert_eq!(address(&[], None), Err(NO_ADDRESS));
        assert_eq!(address(&[], Some("  ".into())), Err(NO_ADDRESS));
        assert_eq!(address(&[at.to_owned()], None), Err(NO_ARGUMENTS), "a positional address is refused");
        assert_eq!(address(&[at.to_owned()], Some("https://other.example/".into())), Err(NO_ARGUMENTS), "even beside one in the environment");
        assert_eq!(address(&["a".into(), "b".into()], Some(at.to_owned())), Err(NO_ARGUMENTS));
        for said in [NO_ARGUMENTS, NO_ADDRESS] {
            assert!(said.contains(URL_VAR) && !said.contains("placeholder"), "{said}");
        }
    }

    #[test]
    fn an_event_stream_is_read_line_by_line_whatever_the_line_ends() {
        let mut sse = Sse::default();
        let mut got = Vec::new();
        for piece in ["\u{feff}data: a\r", "\rdata: b\n", "data: c\r", "\n", "\r\n", "event: x\n", "data: d"] {
            got.extend(sse.feed(piece.as_bytes()).unwrap());
        }
        assert_eq!(got, ["a", "b\nc"]);
        assert_eq!(sse.finish().as_deref(), Some("d"), "an event the stream ended without a blank line");
        // One long line in many small chunks: read whole, once.
        let mut sse = Sse::default();
        let long = format!("data: \"{}\"", "x".repeat(100_000));
        let mut got = Vec::new();
        for piece in long.as_bytes().chunks(7) {
            got.extend(sse.feed(piece).unwrap());
        }
        got.extend(sse.feed(b"\r\n\r\n").unwrap());
        assert_eq!(got, [long["data: ".len()..].to_owned()]);
    }

    #[test]
    fn json_is_made_one_line_in_its_own_bytes() {
        assert_eq!(minify("{ \"a b\" : [1 ,\n 2e10],\t\"c\":\"x\\\" y\u{2028}\" }"), "{\"a b\":[1,2e10],\"c\":\"x\\\" y\\u2028\"}");
        assert_eq!(split_array("[ {\"a\":[1,2]} , \"x,]\\\"\" ,3 ]"), ["{\"a\":[1,2]}", "\"x,]\\\"\"", "3"]);
        assert!(split_array("[]").is_empty());
        let line = error_line(json!(4), SERVER_ERROR, "a\u{2028}b");
        assert!(line.ends_with("}\n") && line.matches('\n').count() == 1 && line.contains("a\\u2028b"), "{line:?}");
        assert_eq!(serde_json::from_str::<Value>(&line).unwrap(), json!({"jsonrpc": "2.0", "id": 4, "error": {"code": SERVER_ERROR, "message": "a\u{2028}b"}}));
    }

    /// A request the server answers with an HTTP error, or cannot be
    /// reached for, is answered with a JSON-RPC error of its own id; a
    /// notification is not.
    #[tokio::test]
    async fn a_request_that_fails_is_answered_with_an_error_and_a_notification_is_not() {
        let script: Script = Arc::new(|seen: &Seen| match method_of(seen).as_str() {
            "broken" => Reply::status(500),
            "silent" => Reply::status(202),
            _ => Reply::status(503),
        });
        let (url, _) = serve(script).await;
        let input = concat!(
            r#"{"jsonrpc":"2.0","id":1,"method":"broken"}"#,
            "\n",
            r#"{"jsonrpc":"2.0","method":"notifications/broken"}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":"q","method":"silent"}"#,
            "\n",
            "not json\n",
        );
        let out = parsed(&run(url.clone(), input).await);
        let by_id = |id: Value| out.iter().find(|message| message["id"] == id).unwrap_or_else(|| panic!("no answer for {id}: {out:?}")).clone();
        let broken = by_id(json!(1));
        assert_eq!(broken["error"]["code"], SERVER_ERROR);
        assert!(broken["error"]["message"].as_str().unwrap().contains("HTTP 500"), "{broken}");
        assert_eq!(by_id(json!("q"))["error"]["code"], SERVER_ERROR, "a 202 for a request: it would wait for ever");
        assert_eq!(by_id(Value::Null)["error"]["code"], PARSE_ERROR);
        assert_eq!(out.len(), 3, "nothing for the notification: {out:?}");

        // A 4xx with a JSON-RPC error that answers another id: what it says
        // is passed on in the bridge's own error.
        let (refusing, _) = serve(Arc::new(|_: &Seen| {
            let mut reply = Reply::json(r#"{"jsonrpc":"2.0","id":null,"error":{"code":-32600,"message":"no such session"}}"#);
            reply.status = 404;
            reply
        }))
        .await;
        let out = parsed(&run(refusing, "{\"jsonrpc\":\"2.0\",\"id\":4,\"method\":\"tools/list\"}\n").await);
        assert_eq!(out.len(), 1, "{out:?}");
        assert_eq!(out[0]["id"], 4);
        let said = out[0]["error"]["message"].as_str().unwrap();
        assert!(said.contains("HTTP 404") && said.contains("no such session"), "{said}");

        // A server that drops every connection: an error for the request,
        // nothing for the notification, and the address never in what is
        // said.
        let dropping = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = dropping.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for socket in dropping.incoming() {
                drop(socket);
            }
        });
        let address = reqwest::Url::parse(&format!("http://127.0.0.1:{port}/mcp?key=secret-key")).unwrap();
        let out = parsed(&run(address, "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/x\"}\n{\"jsonrpc\":\"2.0\",\"id\":6,\"method\":\"tools/list\"}\n").await);
        assert_eq!(out.len(), 1, "{out:?}");
        assert_eq!(out[0]["id"], 6);
        let said = out[0]["error"]["message"].as_str().unwrap();
        assert!(said.contains("could not be reached") && !said.contains("secret-key"), "{said}");
    }

    /// The bridge's own error says it is passing (`itm_01MA665FNQAXBG8JG7EJT9RWNT`)
    /// only where the way to the server failed: unreachable, a reply that
    /// did not answer or is not JSON, or 408, 429 and 5xx. Another 4xx and a
    /// JSON-RPC error the server wrote are its refusal, never marked.
    #[tokio::test]
    async fn only_a_passing_failure_of_the_way_to_the_server_is_marked_transient() {
        let script: Script = Arc::new(|seen: &Seen| match method_of(seen).as_str() {
            "silent" => Reply::status(202),
            "notjson" => Reply::json("{not json"),
            "refused" => Reply::json(&json!({"jsonrpc": "2.0", "id": id_of(seen), "error": {"code": SERVER_ERROR, "message": "refused now"}}).to_string()),
            method => Reply::status(method.trim_start_matches('s').parse().unwrap()),
        });
        let (url, _) = serve(script).await;
        let cases = [("s503", true), ("s500", true), ("s408", true), ("s429", true), ("silent", true), ("notjson", true), ("s400", false), ("s401", false), ("s403", false), ("s404", false), ("refused", false)];
        let input: String = cases.iter().enumerate().map(|(n, (method, _))| format!("{}\n", json!({"jsonrpc": "2.0", "id": n, "method": method}))).collect();
        let out = parsed(&run(url, &input).await);
        assert_eq!(out.len(), cases.len(), "{out:?}");
        for (n, (method, transient)) in cases.iter().enumerate() {
            let said = out.iter().find(|message| message["id"] == json!(n)).unwrap_or_else(|| panic!("no answer for {method}: {out:?}"));
            assert_eq!(said["error"]["code"], SERVER_ERROR, "{method}: {said}");
            assert_eq!(is_transient_bridge_error(said), *transient, "{method}: {said}");
        }

        // Unreachable: passing.
        let dropping = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = dropping.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for socket in dropping.incoming() {
                drop(socket);
            }
        });
        let address = reqwest::Url::parse(&format!("http://127.0.0.1:{port}/mcp")).unwrap();
        let out = parsed(&run(address, "{\"jsonrpc\":\"2.0\",\"id\":6,\"method\":\"tools/list\"}\n").await);
        assert!(is_transient_bridge_error(&out[0]), "{out:?}");
        // A server's own error carrying the mark under another code is
        // never taken for the bridge's.
        assert!(!is_transient_bridge_error(&json!({"error": {"code": -32600, "data": {"pill_bridge": "transient"}}})));
    }

    /// A slow tool call never holds up the requests after it: the fast
    /// one is answered while the slow one is still held back by the
    /// server, which lets it go only then.
    #[tokio::test]
    async fn a_slow_request_never_holds_up_the_next() {
        let gate = Arc::new(Notify::new());
        let held = gate.clone();
        let script: Script = Arc::new(move |seen: &Seen| match method_of(seen).as_str() {
            "slow" => Reply::answer(id_of(seen), json!({})).gated(&held),
            _ => Reply::answer(id_of(seen), json!({})),
        });
        let (url, _) = serve(script).await;
        let mut live = Live::start(url, Tuning::default());
        live.say(json!({"jsonrpc": "2.0", "id": 1, "method": "slow"})).await;
        live.say(json!({"jsonrpc": "2.0", "id": 2, "method": "fast"})).await;
        assert_eq!(live.next().await["id"], 2, "the fast one, while the slow one cannot have been answered");
        gate.notify_one();
        assert_eq!(live.next().await["id"], 1);
        assert!(live.end().await.is_empty());
    }

    /// stdin closing with nothing sent ends the bridge at once, cleanly.
    #[tokio::test]
    async fn the_bridge_ends_cleanly_when_stdin_closes() {
        let (url, seen) = serve(with_session()).await;
        assert!(run(url, "").await.is_empty());
        assert!(seen.lock().unwrap().is_empty(), "no session, so no DELETE");
    }

    /// The same table as the record's (`pill-record`'s `whole_address`
    /// test): what one takes the other takes.
    const ADDRESSES: [(&str, bool); 22] = [
        ("http://127.0.0.1:8080/mcp", true),
        ("HTTPS://mcp.example/x?y=1", true),
        ("https://mcp.example:443/x", true),
        ("http://[::1]:9000/mcp", true),
        ("http://my_host.local/mcp", true),
        ("https://mcp.example", true),
        ("http://", false),
        ("https:///path", false),
        ("http://\\mcp", false),
        ("http://h:8080:80/", false),
        ("http://:80/x", false),
        ("http://h:+80/", false),
        ("http://h:/", false),
        ("http://h:99999/", false),
        ("http://h:port/", false),
        ("http://[::1]x/", false),
        ("http://[zzz]/", false),
        ("http://[::1/", false),
        ("http://ex<ample/", false),
        ("http://a b/", false),
        ("http://x/\u{7}", false),
        ("ftp://x", false),
    ];

    #[test]
    fn only_an_http_address_naming_a_whole_host_is_taken() {
        for (address, taken) in ADDRESSES {
            assert_eq!(parse_url(address).is_ok(), taken, "{address:?}");
        }
        assert!(parse_url(" Http://localhost/ ").is_ok());
        for bad in ["", "mcp-server --stdio"] {
            assert!(parse_url(bad).is_err(), "{bad:?}");
        }
        let said = parse_url("ftp://user:secret-key@x").unwrap_err();
        assert!(!said.contains("secret-key"), "{said}");
        // A user name, token or password: the client would sign in with
        // it. Refused, in any spelling a URL parser reads, never said.
        for (address, secret) in [
            ("https://user:secret-a@mcp.example/mcp", "secret-a"),
            ("http://secret-b@127.0.0.1:8080/mcp", "secret-b"),
            ("HTTPS://user:secret-c@mcp.example/mcp", "secret-c"),
            ("  https://us%65r:secret%40d@mcp.example/mcp  ", "secret%40d"),
            ("https://***@mcp.example/mcp", "***"),
        ] {
            let said = parse_url(address).unwrap_err();
            assert!(said.contains("user name, token or password") && !said.contains(secret), "{address}: {said}");
        }
    }

    #[test]
    fn messages_are_sent_alone_in_order_or_side_by_side() {
        assert_eq!(Kind::of(&json!({"jsonrpc": "2.0", "id": 1, "method": "initialize"})), Kind::Initialize);
        assert_eq!(Kind::of(&json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call"})), Kind::Request);
        assert_eq!(Kind::of(&json!({"jsonrpc": "2.0", "id": null, "method": "tools/call"})), Kind::InOrder);
        assert_eq!(Kind::of(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"})), Kind::InOrder);
        assert_eq!(Kind::of(&json!({"jsonrpc": "2.0", "id": 4, "result": {}})), Kind::InOrder, "a response to the server");
        assert_eq!(Kind::of(&json!([{"jsonrpc": "2.0", "id": 1, "method": "initialize"}])), Kind::Initialize);
        assert_eq!(Kind::of(&json!([{"jsonrpc": "2.0", "id": 1, "method": "a"}, {"method": "b"}])), Kind::Request);
        assert_eq!(Kind::of(&json!([{"jsonrpc": "2.0", "method": "b"}, {"id": 2, "result": {}}])), Kind::InOrder);
        assert_eq!(request_ids(&json!([{"id": 1, "method": "a"}, {"method": "b"}, {"id": 2, "result": {}}])), [json!(1)]);
    }

    #[test]
    fn a_cancel_drops_only_the_request_still_under_way_under_its_id() {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(async {
            let flying = Flying::default();
            let mut running = JoinSet::new();
            flying.spawn(&mut running, vec![id_key(&json!(1))], |_| std::future::pending());
            // A later request under the same id: the earlier one's end
            // never takes it away.
            flying.spawn(&mut running, vec![id_key(&json!(1))], |_| std::future::pending());
            flying.done(&[id_key(&json!(1))], 1);
            assert!(!flying.cancel(&json!("1")), "\"1\" is not 1");
            assert!(flying.cancel(&json!(1)));
            assert!(!flying.cancel(&json!(1)), "once");
            running.abort_all();
        });
    }
}
