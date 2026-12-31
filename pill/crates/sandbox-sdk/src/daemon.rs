//! `pill-sandbox-<name> daemon` (v1.7): a plugin that stays running and takes
//! its commands as lines of JSON on stdin, many at once
//! (`docs/pill-sandbox-plugin-spec.md`, `daemon`).
//!
//! A plugin gives [`run`] one function: what it does with a command line.
//! Each request is turned into the one it stands for ([`command_line`]), so
//! the daemon checks and does exactly what a command run by itself does, and
//! an answer is what that would have printed.
//!
//! - **One reader** takes the lines. It answers `ping` and `cancel` itself,
//!   however busy the daemon is, and never waits for the work or for stdout.
//! - **Workers**, at most [`WORKERS`], each do one request at a time, the
//!   rest waiting their turn. A request that waits is answered `cancelled`,
//!   or `timeout`, with nothing done.
//! - **One writer** puts each answer on stdout whole, and flushes it.
//! - **One answer each.** Whatever becomes of a request (cancelled, out of
//!   time, a panic, an answer longer than a line) it is answered, once, and a
//!   `create` that was given a sandbox ([`Ticket::made`]) with its `id`.
//! - **No secret** reaches stdout or stderr: every answer, error, note and
//!   panic is scrubbed first.

use crate::fail::{codes, finish, Done, Fail};
use crate::protocol::{CreateAnswer, DaemonCancel, DaemonReady, DaemonRequest, DaemonResponse, ErrorAnswer, ExecAnswer, DAEMON_MAX_LINE_BYTES};
use crate::redact::{base64, redact_bytes, redact_secrets, redact_url_tokens};
use crate::ticket::Ticket;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Read, Write};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{mpsc, Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// How many requests are under way at once: a command in a sandbox takes one
/// for as long as it runs. A thread each, and few of them busy.
pub const WORKERS: usize = 128;
/// The most bytes of requests that wait their turn: past it, one is refused
/// (`overloaded`), as nothing was done of it.
const WAITING_MOST: usize = 4 * DAEMON_MAX_LINE_BYTES;
/// How long what is under way as stdin ends may take to be answered. All of
/// it is cancelled, so only a `create` whose sandbox is being made at that
/// moment takes any time: its `id` is still said.
const DRAIN: Duration = Duration::from_secs(65);
/// How long the last answers may take to be read.
const LAST_LINES: Duration = Duration::from_secs(5);
/// The most of each of `exec`'s streams an answer holds (the spec's).
pub const EXEC_MOST: usize = 4 * 1024 * 1024;

/// A plugin's daemon, as it says and hides things.
pub struct Daemon {
    /// The program's name, for its notes.
    pub plugin: &'static str,
    /// Its credentials, never printed.
    pub secrets: Vec<String>,
    /// The options of `create` it declares ([`crate::Describe::create`]): any
    /// other a request holds is one it does not know, and is passed over.
    pub takes: Vec<String>,
}

/// The command line a request stands for.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Asked {
    pub args: Vec<String>,
    /// `exec`'s stdin, in base64: none, it reads nothing.
    pub stdin_b64: Option<String>,
    /// `resume`'s keep-alive time, a command's `PILL_SANDBOX_TTL_S`.
    pub ttl_s: Option<u64>,
}

/// Its `Debug` never shows what a command is given.
impl std::fmt::Debug for Asked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Asked").field("command", &self.args.first()).field("args", &self.args.len()).field("stdin_b64", &self.stdin_b64.as_ref().map(String::len)).field("ttl_s", &self.ttl_s).finish()
    }
}

/// Runs a plugin's `daemon` on its stdin and stdout: the code to exit with.
/// `start` gives what answers a request, or why there is no daemon (no key,
/// one refused): that is printed as a command's failure is, before the
/// daemon ever said it was ready.
pub fn run<H>(daemon: Daemon, start: impl FnOnce() -> Result<H, Fail>) -> i32
where
    H: Fn(&Ticket, &Asked) -> Result<Done, Fail> + Send + Sync + 'static,
{
    // A panic is one request's failure ([`answer`]), said on stderr alone:
    // stdout is the requests' own.
    let (plugin, held) = (daemon.plugin, daemon.secrets.clone());
    std::panic::set_hook(Box::new(move |info| note(plugin, &held, &info.to_string())));
    match start() {
        Ok(handler) => serve(daemon, std::io::stdin(), std::io::stdout(), handler),
        Err(fail) => {
            let held: Vec<&str> = daemon.secrets.iter().map(String::as_str).collect();
            finish(Err(fail), &held, &mut std::io::stdout().lock(), &mut std::io::stderr().lock())
        }
    }
}

/// Says something on stderr, on one line, with no secret in it.
fn note(plugin: &str, secrets: &[String], what: &str) {
    let what = redact_url_tokens(&redact_secrets(what, &secrets.iter().map(String::as_str).collect::<Vec<_>>()));
    let line: String = what.split_whitespace().collect::<Vec<_>>().join(" ");
    // A stderr nobody reads any more is no reason to fail.
    let _ = writeln!(std::io::stderr(), "{plugin}: {line}");
}

/// Why a daemon ends.
enum End {
    /// Its stdin ended.
    Stdin,
    /// Its stdout takes nothing any more.
    Stdout,
    /// A line longer than any may be, of no request it could tell.
    TooLong,
}

/// What the writer is given.
enum Out {
    Line(Vec<u8>),
    /// Everything before it is written: say so.
    Last(mpsc::Sender<()>),
}

/// A request that waits its turn.
struct Request {
    id: u64,
    method: String,
    params: Value,
    ticket: Ticket,
    bytes: usize,
}

#[derive(Default)]
struct Now {
    /// The last request's id: each is larger than the one before.
    last: Option<u64>,
    waiting: VecDeque<Request>,
    waiting_bytes: usize,
    under_way: HashMap<u64, Ticket>,
    workers: usize,
    idle: usize,
    ended: bool,
}

struct Shared<H> {
    daemon: Daemon,
    handler: H,
    now: Mutex<Now>,
    /// A request waits, or the daemon ends.
    work: Condvar,
    /// A request was answered.
    answered: Condvar,
    out: mpsc::Sender<Out>,
}

/// Serves `input` until it ends, writing to `output`: the code to exit with.
/// 0 where stdin ended, with everything asked answered.
pub fn serve<H, R, W>(daemon: Daemon, input: R, mut output: W, handler: H) -> i32
where
    H: Fn(&Ticket, &Asked) -> Result<Done, Fail> + Send + Sync + 'static,
    R: Read + Send + 'static,
    W: Write + Send + 'static,
{
    let (out, lines) = mpsc::channel::<Out>();
    let (ends, end) = mpsc::channel::<End>();
    let shared = Arc::new(Shared { daemon, handler, now: Mutex::default(), work: Condvar::new(), answered: Condvar::new(), out });
    // First of all, before anything can be answered.
    shared.say(&DaemonReady::default());
    let mute = ends.clone();
    let writes = move || {
        for out in lines {
            match out {
                Out::Line(line) => {
                    if output.write_all(&line).and_then(|()| output.flush()).is_err() {
                        let _ = mute.send(End::Stdout);
                        return;
                    }
                }
                Out::Last(written) => {
                    let _ = written.send(());
                }
            }
        }
    };
    let reader = shared.clone();
    let reads = move || {
        let _ = ends.send(reader.read(BufReader::with_capacity(64 * 1024, input)));
    };
    let started = std::thread::Builder::new().name("writer".into()).spawn(writes).and_then(|_| std::thread::Builder::new().name("reader".into()).spawn(reads));
    if let Err(err) = started {
        shared.note(&format!("could not start: {err}"));
        return 1;
    }
    let end = end.recv().unwrap_or(End::Stdin);
    shared.drain();
    match end {
        End::Stdin => 0,
        End::Stdout => 1,
        End::TooLong => {
            shared.note(&format!("was sent a line longer than {} MiB", DAEMON_MAX_LINE_BYTES / (1024 * 1024)));
            1
        }
    }
}

/// A line of stdin.
enum Line {
    Whole(Vec<u8>),
    /// Longer than one may be, and passed over: how it began and ended.
    TooLong { head: Vec<u8>, tail: Vec<u8> },
    /// Stdin ended; a line it cut short is none.
    End,
}

/// How much of each end of a line too long is kept, to tell whose it is.
const ENDS_KEPT: usize = 64;

/// The next line, of `most` bytes at most: a longer one is never held whole.
fn next_line(from: &mut impl BufRead, most: usize) -> Line {
    let mut line = Vec::new();
    let mut tail: Option<Vec<u8>> = None;
    loop {
        let got = match from.fill_buf() {
            Ok(got) if !got.is_empty() => got,
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            _ => return Line::End,
        };
        let end = got.iter().position(|b| *b == b'\n');
        let part = &got[..end.unwrap_or(got.len())];
        if tail.is_none() && line.len() + part.len() > most {
            tail = Some(line[line.len().saturating_sub(ENDS_KEPT)..].to_vec());
            line.extend_from_slice(&part[..part.len().min(ENDS_KEPT)]);
            line.truncate(ENDS_KEPT);
            line.shrink_to_fit();
        }
        match &mut tail {
            Some(tail) => {
                tail.extend_from_slice(&part[part.len().saturating_sub(ENDS_KEPT)..]);
                tail.drain(..tail.len().saturating_sub(ENDS_KEPT));
            }
            None => line.extend_from_slice(part),
        }
        let read = part.len() + usize::from(end.is_some());
        from.consume(read);
        if end.is_some() {
            return match tail {
                Some(tail) => Line::TooLong { head: line, tail },
                None => Line::Whole(line),
            };
        }
    }
}

/// The id of a line too long to be read, where it is the first or the last
/// thing the line says (`{"id":7,...` or `...,"id":7}`): anywhere else, what
/// looks like one may be part of what the request holds.
fn id_at_an_end(head: &[u8], tail: &[u8]) -> Option<u64> {
    let (head, tail) = (String::from_utf8_lossy(head), String::from_utf8_lossy(tail));
    let first = || {
        let rest = head.trim_start().strip_prefix('{')?.trim_start().strip_prefix("\"id\"")?.trim_start().strip_prefix(':')?.trim_start();
        let (id, after) = rest.split_at(rest.find(|c: char| !c.is_ascii_digit())?);
        after.trim_start().starts_with(',').then(|| id.parse().ok())?
    };
    let last = || {
        let rest = tail.trim_end().strip_suffix('}')?.trim_end();
        let (before, id) = rest.split_at(rest.trim_end_matches(|c: char| c.is_ascii_digit()).len());
        let before = before.trim_end().strip_suffix(':')?.trim_end().strip_suffix("\"id\"")?;
        before.trim_end().ends_with(',').then(|| id.parse().ok())?
    };
    first().or_else(last)
}

impl<H> Shared<H> {
    fn now(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn note(&self, what: &str) {
        note(self.daemon.plugin, &self.daemon.secrets, what);
    }

    /// Queues one line for stdout.
    fn say(&self, what: &impl serde::Serialize) {
        if let Ok(mut line) = serde_json::to_vec(what) {
            line.push(b'\n');
            // Gone only once stdout is, as the daemon ends.
            let _ = self.out.send(Out::Line(line));
        }
    }

    fn secrets(&self) -> Vec<&str> {
        self.daemon.secrets.iter().map(String::as_str).collect()
    }

    /// A failure as it is said: no address's key in it, nor any secret.
    fn failed(&self, id: u64, fail: Fail) -> DaemonResponse {
        let said = ErrorAnswer::from(fail);
        let held = self.secrets();
        DaemonResponse::failed(id, ErrorAnswer { code: redact_secrets(&said.code, &held), message: redact_secrets(&said.message, &held) })
    }

    /// What `answer` gives, or a failure should it panic, in doing the request
    /// or in saying what came of it: with the sandbox made, if one was.
    fn answered(&self, id: u64, ticket: &Ticket, answer: impl FnOnce() -> Vec<u8>) -> Vec<u8> {
        catch_unwind(AssertUnwindSafe(answer)).unwrap_or_else(|panic| {
            let said = match ticket.sandbox() {
                Some(sandbox) => DaemonResponse::done(id, starting(&sandbox)),
                None => {
                    let fail = Fail::new(1, codes::INTERNAL, format!("{} failed: {}", self.daemon.plugin, panicked(panic.as_ref())));
                    // Hiding the secrets in it may be what panicked: then why
                    // is left unsaid.
                    catch_unwind(AssertUnwindSafe(|| self.failed(id, fail))).unwrap_or_else(|_| DaemonResponse::failed(id, ErrorAnswer { code: codes::INTERNAL.into(), message: "it panicked".into() }))
                }
            };
            line_of(&said)
        })
    }

    /// Cancels everything, answers what waits, and gives the rest [`DRAIN`].
    fn drain(&self) {
        let mut now = self.now();
        now.ended = true;
        now.waiting_bytes = 0;
        for request in std::mem::take(&mut now.waiting) {
            self.say(&DaemonResponse::cancelled(request.id));
        }
        now.under_way.values().for_each(Ticket::cancel);
        self.work.notify_all();
        let (now, late) = self.answered.wait_timeout_while(now, DRAIN, |now| !now.under_way.is_empty()).unwrap_or_else(PoisonError::into_inner);
        if late.timed_out() {
            self.note(&format!("ended with {} requests unanswered", now.under_way.len()));
        }
        drop(now);
        let (written, last) = mpsc::channel();
        if self.out.send(Out::Last(written)).is_ok() {
            let _ = last.recv_timeout(LAST_LINES);
        }
    }
}

impl<H> Shared<H>
where
    H: Fn(&Ticket, &Asked) -> Result<Done, Fail> + Send + Sync + 'static,
{
    /// Takes lines until there are no more.
    fn read(self: &Arc<Self>, mut input: impl BufRead) -> End {
        loop {
            match next_line(&mut input, DAEMON_MAX_LINE_BYTES) {
                Line::Whole(line) if line.iter().all(u8::is_ascii_whitespace) => {}
                Line::Whole(line) => self.take(&line),
                Line::TooLong { head, tail } => {
                    let Some(id) = id_at_an_end(&head, &tail) else { return End::TooLong };
                    if self.is_next(id) {
                        self.say(&self.failed(id, Fail::invalid_input(format!("a request is at most {} MiB", DAEMON_MAX_LINE_BYTES / (1024 * 1024)))));
                    }
                }
                Line::End => return End::Stdin,
            }
        }
    }

    /// Whether `id` is a new request's: larger than every one before. One that
    /// is not was answered, or will be, and is never answered twice.
    fn is_next(&self, id: u64) -> bool {
        let mut now = self.now();
        let next = now.last.is_none_or(|last| id > last);
        if next {
            now.last = Some(id);
        }
        drop(now);
        if !next {
            self.note(&format!("was asked {id} after a later request: passed over"));
        }
        next
    }

    /// One line: a request, a cancel, or nothing it knows.
    fn take(self: &Arc<Self>, line: &[u8]) {
        let asked: DaemonRequest = match serde_json::from_slice(line) {
            Ok(asked) => asked,
            Err(err) => {
                // Answered all the same where it says whose it is.
                match serde_json::from_slice::<Value>(line).ok().and_then(|v| v.get("id")?.as_u64()) {
                    Some(id) if self.is_next(id) => self.say(&self.failed(id, Fail::usage(format!("not a request: {err}")))),
                    Some(_) => {}
                    None => self.note("was sent a line that is no request: passed over"),
                }
                return;
            }
        };
        if asked.method == "cancel" {
            if let Ok(DaemonCancel { id }) = serde_json::from_value(asked.params.clone()) {
                self.cancel(id);
            }
        }
        // With no id it is a notification, and none but `cancel` is known.
        let Some(id) = asked.id else { return };
        if !self.is_next(id) {
            return;
        }
        if matches!(asked.method.as_str(), "ping" | "cancel") {
            return self.say(&DaemonResponse::done(id, json!({})));
        }
        // An `upload_tar` may say its time among its `params`.
        let its_own = || asked.params.get("timeout_ms").and_then(Value::as_u64).filter(|_| asked.method == "upload_tar");
        let ticket = Ticket::new(asked.timeout_ms.or_else(its_own).filter(|ms| *ms > 0).map(Duration::from_millis));
        self.queue(Request { id, method: asked.method, params: asked.params, ticket, bytes: line.len() });
    }

    fn cancel(&self, id: u64) {
        let mut now = self.now();
        if let Some(at) = now.waiting.iter().position(|r| r.id == id) {
            now.waiting_bytes -= now.waiting.remove(at).map_or(0, |r| r.bytes);
            self.say(&DaemonResponse::cancelled(id));
        } else if let Some(ticket) = now.under_way.get(&id).cloned() {
            drop(now);
            ticket.cancel();
        }
    }

    /// Has a worker do `request`: one that is idle, else one more, else the
    /// next to be done with its own.
    fn queue(self: &Arc<Self>, request: Request) {
        let id = request.id;
        let mut now = self.now();
        if now.ended {
            drop(now);
            return self.say(&DaemonResponse::cancelled(id));
        }
        if !now.waiting.is_empty() && now.waiting_bytes + request.bytes > WAITING_MOST {
            drop(now);
            return self.say(&self.failed(id, Fail::new(1, codes::OVERLOADED, "too many requests wait their turn")));
        }
        now.waiting_bytes += request.bytes;
        now.waiting.push_back(request);
        if now.waiting.len() > now.idle && now.workers < WORKERS {
            let worker = self.clone();
            match std::thread::Builder::new().name("worker".into()).spawn(move || worker.work()) {
                Ok(_) => now.workers += 1,
                // Done by the others as they can; with none, never.
                Err(err) if now.workers == 0 => {
                    now.waiting_bytes -= now.waiting.pop_back().map_or(0, |r| r.bytes);
                    drop(now);
                    return self.say(&self.failed(id, Fail::new(1, codes::OVERLOADED, format!("no thread could be started: {err}"))));
                }
                Err(_) => {}
            }
        }
        self.work.notify_one();
    }

    /// Does one request after another until the daemon ends.
    fn work(&self) {
        let mut now = self.now();
        loop {
            now.idle += 1;
            now = self.work.wait_while(now, |now| now.waiting.is_empty() && !now.ended).unwrap_or_else(PoisonError::into_inner);
            now.idle -= 1;
            let Some(request) = now.waiting.pop_front() else {
                now.workers -= 1;
                return;
            };
            now.waiting_bytes -= request.bytes;
            now.under_way.insert(request.id, request.ticket.clone());
            drop(now);
            let id = request.id;
            let said = self.answer(request);
            now = self.now();
            // Queued under the lock: a daemon that ends once nothing is under
            // way has every answer queued by then.
            let _ = self.out.send(Out::Line(said));
            now.under_way.remove(&id);
            self.answered.notify_all();
        }
    }

    /// A request's one answer, as a line, whatever its work does.
    fn answer(&self, request: Request) -> Vec<u8> {
        let (id, ticket) = (request.id, request.ticket.clone());
        self.answered(id, &ticket, || self.done(request))
    }

    /// Does one request: its answer, as a line.
    fn done(&self, request: Request) -> Vec<u8> {
        let Request { id, method, params, ticket, .. } = request;
        let done = if ticket.answer_left().is_some_and(|left| left.is_zero()) {
            Err(Fail::timeout("its time ran out before its turn came"))
        } else {
            command_line(&method, &params, &self.daemon.takes).and_then(|asked| (self.handler)(&ticket, &asked))
        };
        let said = match done {
            Ok(done) => self.said(id, done),
            Err(fail) => match ticket.sandbox() {
                Some(sandbox) => {
                    if !ticket.is_cancelled() {
                        self.note(&format!("sandbox {sandbox} is there though its `{method}` failed ({}), and is said to be starting: {}", fail.code, fail.message));
                    }
                    DaemonResponse::done(id, starting(&sandbox))
                }
                // A `create` that failed may have made a sandbox it was never
                // told of, and says so: `cancelled` would say none was.
                None if ticket.is_cancelled() && method != "create" => DaemonResponse::cancelled(id),
                None => self.failed(id, fail),
            },
        };
        let line = line_of(&said);
        if line.len() > DAEMON_MAX_LINE_BYTES + 1 {
            return line_of(&self.failed(id, Fail::bad_answer(format!("its answer is longer than {} MiB", DAEMON_MAX_LINE_BYTES / (1024 * 1024)))));
        }
        line
    }

    /// What a command printed, as an answer.
    fn said(&self, id: u64, done: Done) -> DaemonResponse {
        let held = self.secrets();
        match done {
            Done::Json(mut result) => {
                redact_value(&mut result, &held);
                DaemonResponse::done(id, result)
            }
            Done::Passed { stdout, stderr, exit } => {
                // Cut short it would pass for whole: what reads it (an archive
                // printed, say) could not tell.
                let too_much = || self.failed(id, Fail::bad_answer(format!("the command printed more than {} MiB", EXEC_MOST / (1024 * 1024))));
                if stdout.len() > EXEC_MOST {
                    return too_much();
                }
                // Hidden first, then measured: what stands for a secret may be
                // longer than it, and a cut through one would leave its start.
                let stdout = redact_bytes(&stdout, &held);
                if stdout.len() > EXEC_MOST {
                    return too_much();
                }
                let mut stderr = redact_bytes(&stderr, &held);
                stderr.truncate(EXEC_MOST);
                let ran = ExecAnswer { exit_code: exit, stdout_b64: base64(&stdout), stderr_b64: base64(&stderr) };
                DaemonResponse::done(id, serde_json::to_value(ran).unwrap_or_default())
            }
        }
    }
}

/// An answer as it goes on stdout.
fn line_of(said: &DaemonResponse) -> Vec<u8> {
    let mut line = serde_json::to_vec(said).unwrap_or_default();
    line.push(b'\n');
    line
}

/// A sandbox made for a `create` that was let go of, or that failed and left
/// it there: pill destroys it.
fn starting(sandbox: &str) -> Value {
    let made = CreateAnswer { id: sandbox.to_owned(), state: "starting".into(), ..CreateAnswer::default() };
    serde_json::to_value(made).unwrap_or_default()
}

fn panicked(panic: &(dyn Any + Send)) -> String {
    let said = panic.downcast_ref::<String>().map(String::as_str).or_else(|| panic.downcast_ref::<&str>().copied());
    format!("panicked: {}", said.unwrap_or("no reason given"))
}

/// `value` with every one of `secrets` hidden in what it says.
fn redact_value(value: &mut Value, secrets: &[&str]) {
    match value {
        Value::String(text) => {
            if secrets.iter().any(|s| text.contains(s)) {
                *text = redact_secrets(text, secrets);
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|v| redact_value(v, secrets)),
        Value::Object(fields) => {
            let named: Vec<String> = fields.keys().filter(|name| secrets.iter().any(|s| name.contains(s))).cloned().collect();
            for name in named {
                if let Some(value) = fields.remove(&name) {
                    fields.insert(redact_secrets(&name, secrets), value);
                }
            }
            fields.values_mut().for_each(|v| redact_value(v, secrets));
        }
        _ => {}
    }
}

/// The command line `method` with `params` stands for, `create`'s options
/// those of `takes`. A parameter the spec does not name is passed over; one
/// that is not what it should be is `bad_args`, and a method the spec does not
/// name `unknown_command`. What the values may be is the command's to check.
pub fn command_line(method: &str, params: &Value, takes: &[String]) -> Result<Asked, Fail> {
    if !matches!(params, Value::Object(_) | Value::Null) {
        return Err(Fail::usage("`params` is an object"));
    }
    let bad = |name: &str, is: &str| Fail::usage(format!("`{name}` is {is}"));
    let given = |name: &str| params.get(name).filter(|v| !v.is_null());
    let text = |name: &str| match given(name) {
        None => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(bad(name, "text")),
    };
    let count = |name: &str| match given(name) {
        None => Ok(None),
        Some(n) => n.as_u64().map(Some).ok_or_else(|| bad(name, "a whole number")),
    };
    let set = |name: &str| match given(name) {
        None => Ok(false),
        Some(v) => v.as_bool().ok_or_else(|| bad(name, "true or false")),
    };
    let needed = |name: &str| text(name)?.ok_or_else(|| Fail::usage(format!("`{method}` needs `{name}`")));
    let words = |words: &[&str]| words.iter().map(|w| (*w).to_owned()).collect::<Vec<String>>();

    let mut asked = Asked::default();
    asked.args = match method {
        "create" => {
            let mut args = words(&["create"]);
            for name in ["image", "thread"].into_iter().chain(takes.iter().map(String::as_str)) {
                let option = format!("--{}", name.replace('_', "-"));
                match name {
                    "isolated" | "ephemeral" => args.extend(set(name)?.then_some(option)),
                    "ttl" | "vcpu" | "ram_gb" | "endpoint_port" => args.extend(count(name)?.into_iter().flat_map(|n| [option.clone(), n.to_string()])),
                    _ => args.extend(text(name)?.into_iter().flat_map(|v| [option.clone(), v])),
                }
            }
            args
        }
        "status" | "stop" | "kill" | "destroy" => words(&[method, "--", &needed("sandbox_id")?]),
        "resume" => {
            asked.ttl_s = count("ttl_s")?;
            words(&["resume", "--", &needed("sandbox_id")?])
        }
        "exec" => {
            asked.stdin_b64 = text("stdin_b64")?;
            let mut args = words(&["exec", "--", &needed("sandbox_id")?]);
            for word in given("command").and_then(Value::as_array).ok_or_else(|| bad("command", "a list: the program and its arguments"))? {
                args.push(word.as_str().ok_or_else(|| bad("command", "a list of text"))?.to_owned());
            }
            args
        }
        "endpoint" | "endpoint_revoke" => {
            let mut args = words(&[&method.replace('_', "-"), "--port", &count("port")?.ok_or_else(|| Fail::usage(format!("`{method}` needs `port`")))?.to_string()]);
            args.extend(set("public")?.then(|| "--public".to_owned()));
            args.extend(words(&["--", &needed("sandbox_id")?]));
            args
        }
        "upload_tar" => {
            // Always a file: with none, a command reads the archive on its
            // stdin, which here is the requests' own.
            let mut args = words(&["upload-tar", "--dest", &needed("dest")?, "--file", &needed("source_path")?]);
            for (name, option) in [("compression", "--compression"), ("sha256", "--sha256")] {
                args.extend(text(name)?.into_iter().flat_map(|v| [option.to_owned(), v]));
            }
            args.extend(words(&["--", &needed("sandbox_id")?]));
            args
        }
        "sync" => words(&["sync", "--to", &needed("to")?, "--", &needed("sandbox_id")?]),
        "count" => words(&["count"]),
        "list" | "warm_list" => {
            let mut args: Vec<String> = method.split('_').map(str::to_owned).collect();
            args.extend(text("cursor")?.into_iter().flat_map(|v| ["--cursor".to_owned(), v]));
            args
        }
        "warm_save" => words(&["warm", "save", "--name", &needed("name")?, "--", &needed("sandbox_id")?]),
        "warm_delete" => {
            let mut args = words(&["warm", "delete"]);
            for (name, option) in [("name", "--name"), ("id", "--id")] {
                args.extend(text(name)?.into_iter().flat_map(|v| [option.to_owned(), v]));
            }
            args
        }
        other => return Err(Fail::unknown_command(other)),
    };
    Ok(asked)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{PipeReader, PipeWriter};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Instant;

    const KEY: &str = "acme_key_0123456789";
    const SOON: Duration = Duration::from_secs(30);

    /// A daemon served in this process, asked over pipes.
    struct Lab {
        to: Option<PipeWriter>,
        lines: mpsc::Receiver<Value>,
        served: std::thread::JoinHandle<i32>,
        last: u64,
    }

    fn hears(from: PipeReader) -> mpsc::Receiver<Value> {
        let (says, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(from).lines().map_while(Result::ok) {
                assert!(!line.contains(KEY), "a secret was printed: {line}");
                if says.send(serde_json::from_str(&line).expect("JSON, a line each")).is_err() {
                    return;
                }
            }
        });
        lines
    }

    impl Lab {
        fn new(handler: impl Fn(&Ticket, &Asked) -> Result<Done, Fail> + Send + Sync + 'static) -> Lab {
            Lab::hiding(KEY, handler)
        }

        fn hiding(secret: &str, handler: impl Fn(&Ticket, &Asked) -> Result<Done, Fail> + Send + Sync + 'static) -> Lab {
            let ((stdin, to), (from, stdout)) = (std::io::pipe().unwrap(), std::io::pipe().unwrap());
            let daemon = Daemon { plugin: "pill-sandbox-acme", secrets: vec![secret.into()], takes: vec!["ttl".into(), "isolated".into(), "endpoint_port".into()] };
            let served = std::thread::spawn(move || serve(daemon, stdin, stdout, handler));
            let lab = Lab { to: Some(to), lines: hears(from), served, last: 0 };
            assert_eq!(lab.next(), json!({ "ready": true, "api": 1, "protocol": "1.7" }));
            lab
        }

        fn next(&self) -> Value {
            self.lines.recv_timeout(SOON).expect("a line")
        }

        /// Nothing more is said for a moment.
        fn quiet(&self) {
            if let Ok(said) = self.lines.recv_timeout(Duration::from_millis(100)) {
                panic!("said {said}");
            }
        }

        fn write(&mut self, line: &[u8]) {
            let to = self.to.as_mut().unwrap();
            to.write_all(line).and_then(|()| to.write_all(b"\n")).unwrap();
        }

        fn send(&mut self, method: &str, params: Value) -> u64 {
            self.last += 1;
            self.write(json!({ "method": method, "params": params, "id": self.last }).to_string().as_bytes());
            self.last
        }

        fn ask(&mut self, method: &str, params: Value) -> Value {
            let id = self.send(method, params);
            let said = self.next();
            assert_eq!(said["id"], id, "{said}");
            said
        }

        fn cancel(&mut self, id: u64) {
            self.write(json!({ "method": "cancel", "params": { "id": id } }).to_string().as_bytes());
        }

        /// Ends its stdin: what it still said, and the code it ends with.
        fn end(mut self) -> (Vec<Value>, i32) {
            drop(self.to.take());
            let code = self.served.join().unwrap();
            (self.lines.iter().collect(), code)
        }
    }

    fn id_of(asked: &Asked) -> &str {
        asked.args.last().map_or("", String::as_str)
    }

    /// `slow` waits to be cancelled, or for 30 s; anything else is running.
    fn slow_or_not(ticket: &Ticket, asked: &Asked) -> Result<Done, Fail> {
        if id_of(asked) == "slow" && !ticket.sleep(SOON) {
            return Err(Fail::new(1, codes::NETWORK, "let go of"));
        }
        Ok(Done::Json(json!({ "id": id_of(asked), "state": "running" })))
    }

    fn status(id: &str) -> Value {
        json!({ "sandbox_id": id })
    }

    #[test]
    fn a_daemon_says_it_is_ready_answers_a_ping_and_ends_with_its_stdin() {
        let mut lab = Lab::new(slow_or_not);
        assert_eq!(lab.ask("ping", Value::Null), json!({ "id": 1, "ok": true, "result": {} }));
        assert_eq!(lab.ask("status", status("sb-1")), json!({ "id": 2, "ok": true, "result": { "id": "sb-1", "state": "running" } }));
        assert_eq!(lab.ask("fly", json!({}))["error"]["code"], "unknown_command");
        assert_eq!(lab.end(), (vec![], 0));
    }

    #[test]
    fn many_are_answered_at_once_in_any_order() {
        let mut lab = Lab::new(slow_or_not);
        let slow = lab.send("status", status("slow"));
        for _ in 0..20 {
            assert_eq!(lab.ask("status", status("sb-1"))["ok"], true, "one that waits holds up no other");
        }
        lab.cancel(slow);
        assert_eq!(lab.next(), json!({ "id": slow, "ok": false, "error": { "code": "cancelled", "message": "cancelled" } }));
        assert_eq!(lab.end(), (vec![], 0));
    }

    /// Every worker taken, `ping` is answered and what waits can be let go of.
    #[test]
    fn a_busy_daemon_still_answers_a_ping_and_cancels_what_waits() {
        let started = Arc::new(AtomicUsize::new(0));
        let count = started.clone();
        let mut lab = Lab::new(move |ticket, asked| {
            count.fetch_add(1, Ordering::SeqCst);
            slow_or_not(ticket, asked)
        });
        let busy: Vec<u64> = (0..WORKERS).map(|_| lab.send("status", status("slow"))).collect();
        let since = Instant::now();
        while started.load(Ordering::SeqCst) < WORKERS {
            assert!(since.elapsed() < SOON);
            std::thread::sleep(Duration::from_millis(5));
        }
        let (waits, next) = (lab.send("status", status("slow")), lab.send("status", status("sb-1")));
        assert_eq!(lab.ask("ping", json!({}))["ok"], true);
        lab.cancel(waits);
        assert_eq!(lab.next()["error"]["code"], "cancelled");
        assert_eq!(started.load(Ordering::SeqCst), WORKERS, "what waited was never begun");
        // The next has the turn of the first that is done.
        lab.cancel(busy[0]);
        let mut said = [lab.next(), lab.next()];
        said.sort_by_key(|s| s["id"].as_u64());
        assert_eq!((said[0]["id"].as_u64(), said[1]["id"].as_u64(), &said[1]["ok"]), (Some(busy[0]), Some(next), &json!(true)));
        // As it ends, all that is under way is cancelled, and answered.
        let (late, code) = lab.end();
        assert_eq!((late.len(), code), (WORKERS - 1, 0));
        assert!(late.iter().all(|s| s["error"]["code"] == "cancelled"));
    }

    #[test]
    fn a_cancel_of_what_is_answered_or_was_never_asked_does_nothing() {
        let mut lab = Lab::new(slow_or_not);
        let done = lab.ask("status", status("sb-1"))["id"].as_u64().unwrap();
        lab.cancel(done);
        lab.cancel(99);
        lab.write(br#"{"method":"cancel"}"#);
        lab.write(br#"{"method":"news","params":{}}"#);
        lab.quiet();
        assert_eq!(lab.ask("status", status("sb-1"))["ok"], true);
        assert_eq!(lab.end(), (vec![], 0));
    }

    /// Whatever becomes of a `create` whose sandbox has its id, that is said.
    #[test]
    fn a_sandbox_made_is_always_answered() {
        let create = |ticket: &Ticket, asked: &Asked| {
            let how = asked.args[2].as_str();
            if how == "early" {
                ticket.sleep(SOON);
                return Err(Fail::new(1, codes::CANCELLED, "cancelled"));
            }
            if how == "lost" {
                ticket.sleep(SOON);
                return Err(Fail::new(1, codes::CREATE_FAILED, "an answer was lost, so a sandbox may have been made"));
            }
            ticket.made("sb-7");
            match how {
                "panics" => panic!("no way on with {KEY}"),
                "fails" => return Err(Fail::new(1, codes::CREATE_FAILED, "sb-7 would not start")),
                _ => ticket.sleep(SOON),
            };
            if how == "deleted" {
                ticket.unmade();
            }
            Err(Fail::new(1, codes::NETWORK, "let go of"))
        };
        let mut lab = Lab::new(create);
        let image = |how: &str| json!({ "image": how, "thread": "t" });
        let starting = json!({ "id": "sb-7", "state": "starting" });
        let id = lab.send("create", image("made"));
        std::thread::sleep(Duration::from_millis(50));
        lab.cancel(id);
        assert_eq!(lab.next(), json!({ "id": id, "ok": true, "result": starting }));
        assert_eq!(lab.ask("create", image("panics"))["result"], starting);
        assert_eq!(lab.ask("create", image("fails"))["result"], starting, "though nobody let go of it");
        for (how, code) in [("early", "cancelled"), ("deleted", "network"), ("lost", "create_failed")] {
            let id = lab.send("create", image(how));
            std::thread::sleep(Duration::from_millis(50));
            lab.cancel(id);
            assert_eq!(lab.next()["error"]["code"], code, "{how}");
        }
        // One under way as stdin ends is answered with its sandbox too.
        let id = lab.send("create", image("made"));
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(lab.end(), (vec![json!({ "id": id, "ok": true, "result": starting })], 0));
    }

    #[test]
    fn a_line_too_long_is_refused_by_its_id_or_ends_the_daemon() {
        let mut lab = Lab::new(slow_or_not);
        let long = "x".repeat(DAEMON_MAX_LINE_BYTES);
        // As pill writes one (its id last), and as the spec shows one.
        for line in [format!(r#"{{"method":"status","params":{{"sandbox_id":"{long}"}},"id":1}}"#), format!(r#"{{"id":2,"method":"status","params":{{"sandbox_id":"{long}"}}}}"#)] {
            lab.write(line.as_bytes());
            let said = lab.next();
            assert_eq!((said["ok"].as_bool(), said["error"]["code"].as_str()), (Some(false), Some("invalid_input")), "{said}");
        }
        lab.last = 2;
        assert_eq!(lab.ask("status", status("sb-1"))["ok"], true, "the line after is read as ever");
        let held = lab.send("status", status("slow"));
        lab.write(format!("{long}x").as_bytes());
        // Whose it was nothing says: it ends, as pill runs what is left itself.
        let said = lab.next();
        assert_eq!((said["id"].as_u64(), said["error"]["code"].as_str()), (Some(held), Some("cancelled")));
        assert_eq!(lab.served.join().unwrap(), 1);
    }

    #[test]
    fn a_line_s_length_is_told_without_holding_it() {
        let read = |text: &str, most: usize| {
            // In small pieces, as a pipe may give them.
            let mut from = BufReader::with_capacity(7, text.as_bytes());
            next_line(&mut from, most)
        };
        assert!(matches!(read("12345678\n", 8), Line::Whole(line) if line == b"12345678"));
        assert!(matches!(read("123456789\n", 8), Line::TooLong { head, tail } if head == b"123456789" && tail == b"123456789"));
        assert!(matches!(read("12345678", 8), Line::End));
        let long = format!("{}{}", "a".repeat(100), "b".repeat(100));
        assert!(matches!(read(&format!("{long}\n"), 80), Line::TooLong { head, tail } if head == "a".repeat(ENDS_KEPT).as_bytes() && tail == "b".repeat(ENDS_KEPT).as_bytes()));
        let id = |head: &str, tail: &str| id_at_an_end(head.as_bytes(), tail.as_bytes());
        assert_eq!((id(r#"{"id":7,"me"#, "x"), id(r#" { "id" : 7 , "#, "x"), id("x", r#"..,"id":18446744073709551615}"#), id("x", r#"}, "id" : 7 } "#)), (Some(7), Some(7), Some(u64::MAX), Some(7)));
        for (head, tail) in [(r#"{"id":"7","#, "x"), (r#"{"idx":7,"#, "x"), ("x", r#"{"id":7}}"#), ("x", r#""a":{"id":7}"#), ("x", r#"é}"#), ("", ""), (r#"{"id":-7,"#, r#","id":}"#), ("x", r#","id":18446744073709551616}"#)] {
            assert_eq!(id(head, tail), None, "{head} {tail}");
        }
    }

    #[test]
    fn a_panic_is_one_request_s_failure() {
        let mut lab = Lab::new(|_, asked| match id_of(asked) {
            "bad" => panic!("no way on with {KEY}"),
            _ => Ok(Done::Json(json!({}))),
        });
        let said = lab.ask("status", status("bad"));
        assert_eq!(said["error"], json!({ "code": "internal", "message": "pill-sandbox-acme failed: panicked: no way on with [redacted]" }));
        assert_eq!(lab.ask("status", status("sb-1"))["ok"], true);
        assert_eq!(lab.end(), (vec![], 0));
    }

    #[test]
    fn no_answer_holds_a_secret() {
        let mut lab = Lab::new(|_, asked| match (asked.args[0].as_str(), id_of(asked)) {
            ("status", "refused") => Err(Fail::new(1, KEY, format!("{KEY} is refused at https://a.example/?_token=s3cr3t-token"))),
            ("status", _) => Ok(Done::Json(json!({ "a": [{ KEY: format!("b {KEY}") }], "url": "https://a.example/?_token=t0k3n" }))),
            _ => Ok(Done::Passed { stdout: format!("k={KEY}").into_bytes(), stderr: KEY.into(), exit: 3 }),
        });
        let refused = lab.ask("status", status("refused"));
        assert_eq!(refused["error"], json!({ "code": "[redacted]", "message": "[redacted] is refused at https://a.example/?_token=[redacted]" }));
        // An address's key is what a success is for.
        assert_eq!(lab.ask("status", status("sb-1"))["result"], json!({ "a": [{ "[redacted]": "b [redacted]" }], "url": "https://a.example/?_token=t0k3n" }));
        let ran = lab.ask("exec", json!({ "sandbox_id": "sb-1", "command": ["env"] }));
        assert_eq!(ran["result"], json!({ "exit_code": 3, "stdout_b64": base64(b"k=[redacted]"), "stderr_b64": base64(b"[redacted]") }));
    }

    #[test]
    fn what_a_command_printed_comes_back_byte_for_byte_or_not_at_all() {
        let mut lab = Lab::new(|_, asked| {
            let size: usize = asked.args[3].parse().unwrap();
            Ok(Done::Passed { stdout: vec![0xff; size], stderr: vec![b'e'; size], exit: 0 })
        });
        let mut run = |size: usize| lab.ask("exec", json!({ "sandbox_id": "sb-1", "command": [size.to_string()] }));
        assert_eq!(run(4)["result"], json!({ "exit_code": 0, "stdout_b64": "/////w==", "stderr_b64": "ZWVlZQ==" }));
        assert_eq!(run(0)["result"], json!({ "exit_code": 0, "stdout_b64": "", "stderr_b64": "" }));
        assert_eq!(run(EXEC_MOST)["result"]["stdout_b64"].as_str().map(str::len), Some(EXEC_MOST.div_ceil(3) * 4));
        let most = run(EXEC_MOST + 1);
        assert_eq!((most["ok"].as_bool(), most["error"]["code"].as_str()), (Some(false), Some("bad_answer")), "never cut short as if whole");
    }

    /// A secret is hidden before a stream is measured or cut: none leaves its
    /// start at the cut, and what stands for one counts.
    #[test]
    fn a_secret_across_the_most_a_stream_holds_leaves_no_part_of_it() {
        const SHORT: &str = "k3y!";
        // `end`, `before` bytes of it within the most a stream holds.
        let across = |end: &str, before: usize| [vec![b'x'; EXEC_MOST - before], end.as_bytes().to_vec()].concat();
        let last = |end: &str| across(end, end.len());
        let run = |secret: &str, stdout: Vec<u8>, stderr: Vec<u8>| {
            let mut lab = Lab::hiding(secret, move |_, _| Ok(Done::Passed { stdout: stdout.clone(), stderr: stderr.clone(), exit: 0 }));
            lab.ask("exec", json!({ "sandbox_id": "sb-1", "command": ["x"] }))
        };
        for (end, kept) in [(KEY, "[reda"), ("_token=s3cr3t", "_token=[re")] {
            let said = run(KEY, vec![], across(end, kept.len()));
            assert!(said["result"]["stderr_b64"] == base64(&last(kept)), "{end}: {:?}", said["result"]["stderr_b64"].as_str().map(|b| b[b.len() - 24..].to_owned()));
        }
        // As long as may be, until its secret is hidden.
        let said = run(SHORT, last(SHORT), vec![]);
        assert_eq!((said["ok"].as_bool(), said["error"]["code"].as_str()), (Some(false), Some("bad_answer")));
        let said = run(SHORT, vec![], last(SHORT));
        assert!(said["result"]["stderr_b64"] == base64(&last("[red")), "stderr is cut, never refused");
        // One that shrinks still fits.
        assert_eq!(run(KEY, last(KEY), vec![])["ok"], true);
    }

    /// A panic past the handler, in saying what came of a request, is answered.
    #[test]
    fn a_panic_in_making_an_answer_is_answered_too() {
        let shared = Shared { daemon: Daemon { plugin: "pill-sandbox-acme", secrets: vec![KEY.into()], takes: vec![] }, handler: (), now: Mutex::default(), work: Condvar::new(), answered: Condvar::new(), out: mpsc::channel().0 };
        let ticket = Ticket::default();
        let said = |ticket: &Ticket| serde_json::from_slice::<Value>(&shared.answered(7, ticket, || panic!("no words for {KEY}"))).unwrap();
        assert_eq!(said(&ticket), json!({ "id": 7, "ok": false, "error": { "code": "internal", "message": "pill-sandbox-acme failed: panicked: no words for [redacted]" } }));
        ticket.made("sb-7");
        assert_eq!(said(&ticket), json!({ "id": 7, "ok": true, "result": { "id": "sb-7", "state": "starting" } }));
        assert_eq!(shared.answered(7, &ticket, || b"as it is".to_vec()), b"as it is");
    }

    #[test]
    fn an_answer_longer_than_a_line_is_a_failure() {
        let mut lab = Lab::new(|_, _| Ok(Done::Json(json!({ "x": "y".repeat(DAEMON_MAX_LINE_BYTES) }))));
        assert_eq!(lab.ask("count", json!({}))["error"]["code"], "bad_answer");
        assert_eq!(lab.end(), (vec![], 0));
    }

    #[test]
    fn a_request_has_the_time_it_is_given() {
        let mut lab = Lab::new(|ticket, _| Ok(Done::Json(json!({ "s": ticket.time_left().map(|t| t.as_secs_f64().ceil()) }))));
        let mut time = |method: &str, params: Value, ms: Value| {
            lab.last += 1;
            lab.write(json!({ "id": lab.last, "method": method, "params": params, "timeout_ms": ms }).to_string().as_bytes());
            lab.next()["result"]["s"].clone()
        };
        let tar = |ms: Value| json!({ "sandbox_id": "sb-1", "dest": "/w", "source_path": "/t", "timeout_ms": ms });
        assert_eq!(time("count", json!({}), json!(30_000)), 30.0);
        assert_eq!((time("count", json!({}), Value::Null), time("count", json!({}), json!(0))), (Value::Null, Value::Null));
        assert_eq!((time("upload_tar", tar(json!(50_000)), Value::Null), time("upload_tar", tar(json!(50_000)), json!(20_000))), (json!(50.0), json!(20.0)), "its frame's own time first");
        assert_eq!(time("count", json!({ "timeout_ms": 50_000 }), Value::Null), Value::Null, "`upload_tar`'s alone");
    }

    #[test]
    fn what_is_no_request_is_answered_where_it_says_whose_it_is() {
        let mut lab = Lab::new(slow_or_not);
        for junk in ["", "   ", "not JSON", "[]", r#"{"ok":true}"#, r#"{"id":"1","method":"status"}"#] {
            lab.write(junk.as_bytes());
        }
        lab.write(br#"{"id":1}"#);
        assert_eq!((lab.next()["error"]["code"].as_str(), lab.last), (Some("bad_args"), 0));
        lab.last = 1;
        for (method, params) in [("status", json!([])), ("status", json!({})), ("status", json!({ "sandbox_id": 7 })), ("exec", json!({ "sandbox_id": "a", "command": "ls" }))] {
            assert_eq!(lab.ask(method, params.clone())["error"]["code"], "bad_args", "{method} {params}");
        }
        // An id asked before is never answered again.
        lab.write(br#"{"id":1,"method":"ping"}"#);
        lab.write(br#"{"id":5,"method":"status","params":{"sandbox_id":"sb-1"}}"#);
        lab.quiet();
        assert_eq!(lab.end(), (vec![], 0));
    }

    #[test]
    fn a_daemon_whose_stdout_is_gone_ends() {
        let ((stdin, mut to), (from, stdout)) = (std::io::pipe().unwrap(), std::io::pipe().unwrap());
        let daemon = Daemon { plugin: "pill-sandbox-acme", secrets: vec![], takes: vec![] };
        let served = std::thread::spawn(move || serve(daemon, stdin, stdout, slow_or_not));
        drop(from);
        to.write_all(b"{\"id\":1,\"method\":\"ping\"}\n").unwrap();
        assert_eq!(served.join().unwrap(), 1);
        drop(to);
    }

    #[test]
    fn a_request_is_the_command_line_it_stands_for() {
        let takes: Vec<String> = ["project", "ttl", "from", "isolated", "ram_gb", "ephemeral", "endpoint_port"].map(String::from).to_vec();
        let line = |method: &str, params: Value| command_line(method, &params, &takes).map(|asked| asked.args.join(" ")).map_err(|fail| fail.code);
        let on = |more: Value| {
            let mut params = status("sb-1");
            params.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            params
        };
        for (method, params, is) in [
            ("create", json!({ "image": "default", "thread": "thr_1" }), "create --image default --thread thr_1"),
            (
                "create",
                json!({ "image": "x", "thread": "t", "ttl": 600, "isolated": true, "ephemeral": false, "ram_gb": 4, "endpoint_port": 41932, "project": null, "gpu": "T4", "colour": "red" }),
                "create --image x --thread t --ttl 600 --isolated --ram-gb 4 --endpoint-port 41932",
            ),
            ("status", on(json!({})), "status -- sb-1"),
            ("stop", on(json!({})), "stop -- sb-1"),
            ("kill", on(json!({})), "kill -- sb-1"),
            ("destroy", on(json!({})), "destroy -- sb-1"),
            ("resume", on(json!({ "ttl_s": 900 })), "resume -- sb-1"),
            ("exec", on(json!({ "command": ["sh", "-c", "--", "a b"] })), "exec -- sb-1 sh -c -- a b"),
            ("endpoint", on(json!({ "port": 80 })), "endpoint --port 80 -- sb-1"),
            ("endpoint_revoke", on(json!({ "port": 80, "public": true })), "endpoint-revoke --port 80 --public -- sb-1"),
            ("upload_tar", on(json!({ "dest": "/w", "compression": "gzip", "source_path": "/t/a", "sha256": "ab" })), "upload-tar --dest /w --file /t/a --compression gzip --sha256 ab -- sb-1"),
            ("sync", on(json!({ "to": "/t/w" })), "sync --to /t/w -- sb-1"),
            ("count", Value::Null, "count"),
            ("list", json!({ "cursor": "p2" }), "list --cursor p2"),
            ("warm_list", json!({}), "warm list"),
            ("warm_save", on(json!({ "name": "base" })), "warm save --name base -- sb-1"),
            ("warm_delete", json!({ "name": "base" }), "warm delete --name base"),
            ("warm_delete", json!({ "id": "7" }), "warm delete --id 7"),
        ] {
            assert_eq!(line(method, params.clone()).as_deref(), Ok(is), "{method} {params}");
        }
        for method in crate::DAEMON_METHODS.iter().filter(|m| **m != "ping") {
            assert_ne!(line(method, json!({})), Err("unknown_command".into()), "{method}");
        }
        assert_eq!(line("screen_start", json!({})), Err("unknown_command".into()));
        for (method, params) in [("create", json!({ "image": "x", "ttl": "600" })), ("create", json!({ "isolated": "yes" })), ("endpoint", on(json!({}))), ("endpoint", on(json!({ "port": -1 }))), ("sync", on(json!({}))), ("exec", on(json!({ "command": [1] }))), ("upload_tar", on(json!({ "dest": "/w", "compression": "gzip" }))), ("upload_tar", on(json!({ "dest": "/w", "source_path": null })))] {
            assert_eq!(line(method, params.clone()), Err("bad_args".into()), "{method} {params}");
        }
        let run = command_line("exec", &on(json!({ "command": ["cat", "s3cr3t"], "stdin_b64": "czNjcjN0" })), &takes).unwrap();
        assert_eq!(run.stdin_b64.as_deref(), Some("czNjcjN0"));
        let shown = format!("{run:?}");
        assert!(!shown.contains("s3cr3t") && !shown.contains("czNjcjN0"), "{shown}");
        assert_eq!(command_line("resume", &on(json!({ "ttl_s": 900 })), &takes).unwrap().ttl_s, Some(900));
    }
}
