//! The node's tool servers over Streamable HTTP, on the same loopback port
//! as the relays ([`super::session`] tells the two apart by the first byte).
//!
//! A harness that speaks the tool protocol over HTTP itself
//! ([`crate::node::speaks_http_mcp`]: Claude Code, Codex, OpenCode, Pi)
//! needs no `pill-node tools` process of its own: it reaches the node
//! directly, so a thread's run carries no helper process for `pill` or
//! `pill_cua`. The relay stays for every harness that does not.
//!
//! - `POST /mcp` is the thread's [`super::SERVER`], `POST /mcp/cua` its
//!   computer use ([`pill_proto::cua::CUA_SERVER`]).
//! - Every request shows the thread's key as `Authorization: Bearer <key>`,
//!   the very key a relay's first line shows, so the node knows which thread
//!   calls without being told by the harness. A request with no key, or a
//!   key no thread has, is `401`; a session another thread's key opened is
//!   `404` to it, as one that never was.
//! - A request with an `Origin` header (a web page's) is refused: nothing in
//!   a browser has a reason to call a thread's tools.
//! - `initialize` with no `Mcp-Session-Id` opens a session; its answer
//!   carries the session's id, and every later request names it. A session
//!   is the same server a relay is served by, over an in-memory pipe in
//!   place of a socket ([`Session`]): every call is gated, waited for, sent
//!   again, cancelled (`notifications/cancelled`) and answered exactly as a
//!   relay's is, and a session's list is the relay's list.
//! - A session opened with [`HARNESS_HEADER`] naming the harness that reads a
//!   failed call's text as a format string has it escaped
//!   ([`super::escape_error_percents`]), as a relay marked for it does. Only
//!   an Isolated VM's egress proxy sends it ([`crate::vm::egress`]).
//! - A `POST` with requests is answered as a server-sent event stream where
//!   the harness takes one (`Accept: text/event-stream`), with a comment
//!   every [`KEEPALIVE`] so no idle timer of the harness's own cuts a long
//!   call; otherwise as JSON once every answer is in. One with only notices
//!   or answers is `202`. A request on an event stream asked with a progress
//!   token (`params._meta.progressToken`) has the server's
//!   `notifications/progress` under that token on its own stream
//!   ([`Session::route`]), so a long call is heard of with no `GET` stream
//!   open; any other progress goes to the stream of notices.
//! - `GET` with a session is its stream of notices
//!   (`notifications/tools/list_changed`); a second one replaces the first.
//! - `DELETE` ends a session, and its calls with it, as a relay's harness
//!   exiting does: its pipe is shut, so its server reads the end and drops
//!   every call it waits on (the hub is told, where it takes cancels). A
//!   session nobody has sent to for [`IDLE`], with no request or stream
//!   open, ends the same way ([`Sessions::reap`]).
//! - A `notifications/cancelled` the harness sends ends the waiting of the
//!   request it names: its response ends with no answer, as a relay's
//!   harness is sent none. A request to one of the hub's MCP servers whose
//!   harness hung up before its answer is cancelled the same way (its
//!   server sent `notifications/cancelled`), so nothing goes on for an
//!   answer nobody can be sent.
//! - A session a `POST`'s `initialize` opened is kept only once that
//!   `initialize` is answered with a result (and, on an event stream,
//!   written to it): one answered with an error, or whose harness hung up
//!   first, ends there and then, never waiting out [`IDLE`].
//! - A connection that has not sent a whole request's headers within
//!   [`super::KEY_WAIT`] is dropped, as a relay that shows no key is.
//! - At most [`SESSIONS_PER_THREAD`] sessions per thread and server, and
//!   [`SESSIONS_MOST`] in all: a thread at its own limit has its longest
//!   idle session ended for a new one (refused only while all of them are
//!   busy), so no thread can take another's room.
//! - A session whose harness held its stream of notices open, and has had
//!   nothing open since for [`STREAM_GONE`], ends at the next reap rather
//!   than after [`IDLE`]: a harness that lives keeps its stream (Claude Code
//!   holds it for its whole run, and opens it again if it drops), so one
//!   lost and never taken up again is a harness that exited or was evicted
//!   without a `DELETE` (Claude Code sends none on exit).
//! - A thread the node no longer has (forgotten) keeps no session: each of
//!   its sessions ends at the next reap, idle or not ([`Sessions::reap_orphans`]).
//!   A session's notices wait for its stream at most [`NOTICES_MOST`] at
//!   once: a stream the harness stopped reading drops the newest rather
//!   than holding them without end.

use std::collections::HashMap;
use std::convert::Infallible;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bytes::Bytes;
use futures::future::BoxFuture;
use http_body_util::{BodyExt, Full, StreamBody, combinators::UnsyncBoxBody};
use hyper::body::{Frame, Incoming};
use hyper::header::{HeaderValue, ACCEPT, ALLOW, AUTHORIZATION, CACHE_CONTROL, CONTENT_TYPE, ORIGIN, WWW_AUTHENTICATE};
use hyper::{Method, Request, Response, StatusCode};
use pill_proto::ThreadId;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream, ReadHalf, WriteHalf};
use tokio::sync::{mpsc, oneshot};

use crate::node::Node;

/// Where a harness reaches the thread's [`super::SERVER`].
pub const PILL_PATH: &str = "/mcp";
/// Where a harness reaches the thread's computer use.
pub const CUA_PATH: &str = "/mcp/cua";
/// Where a harness reaches one of the hub's MCP servers its thread's turn
/// was given: this, then the server's id (`/mcp/hub/<id>`).
pub const HUB_MCP_PREFIX: &str = "/mcp/hub/";
/// Which harness's reading of a tool's error a session is opened for, as
/// [`super::HARNESS_VAR`] says it of a relay. No secret.
pub const HARNESS_HEADER: &str = "x-pill-tools-harness";
/// The header that names a session.
pub const SESSION_HEADER: &str = "mcp-session-id";
/// The largest request body taken.
pub const BODY_MOST: usize = 8 << 20;
/// How long a session nobody sends to, with nothing open, is kept.
pub const IDLE: Duration = Duration::from_secs(10 * 60);
/// How long a session whose stream of notices was open and is no more, with
/// nothing else open, is kept: its harness is gone ([`Sessions::reap`]).
pub const STREAM_GONE: Duration = Duration::from_secs(60);
/// How often an open event stream says it is still there.
pub const KEEPALIVE: Duration = Duration::from_secs(15);
/// The most sessions kept at once, over every thread.
pub const SESSIONS_MOST: usize = 1024;
/// The most sessions one thread keeps with one server at once.
pub const SESSIONS_PER_THREAD: usize = 16;
/// How much a session's pipe holds each way before a writer waits.
const PIPE: usize = 1 << 20;
/// The most notices that wait for a session's stream to be read: past it,
/// a notice is dropped, as one is while no stream is open. What the server
/// tells unasked (`notifications/tools/list_changed`, progress) is said
/// again or superseded, never owed.
pub const NOTICES_MOST: usize = 64;

type Body = UnsyncBoxBody<Bytes, Infallible>;

/// Which of the node's tool servers a session is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Server {
    /// The hub's tools: [`super::SERVER`].
    Pill,
    /// Computer use: [`pill_proto::cua::CUA_SERVER`].
    Cua,
    /// One of the hub's MCP servers, by its id ([`HUB_MCP_PREFIX`]).
    Mcp(pill_proto::McpServerId),
}

impl Server {
    fn at(path: &str) -> Option<Server> {
        let path = path.trim_end_matches('/');
        match path {
            PILL_PATH => Some(Server::Pill),
            CUA_PATH => Some(Server::Cua),
            _ => path.strip_prefix(HUB_MCP_PREFIX).and_then(|id| pill_proto::McpServerId::parse(id).ok()).map(Server::Mcp),
        }
    }
}

/// The read side of a session's pipe, as a server reads it.
pub type SessionRead = BufReader<ReadHalf<DuplexStream>>;
/// The write side of a session's pipe, as a server writes it.
pub type SessionWrite = WriteHalf<DuplexStream>;

/// What the HTTP side needs of the node: whose a key is, a server to run
/// over a session's pipe, and where sessions are kept.
pub trait Backend: Send + Sync + 'static {
    /// The thread whose tools key `key` is, if any.
    fn thread_of(&self, key: &str) -> Option<ThreadId>;
    /// `server` for `thread`, a line each way over `read` and `write` until
    /// `read` ends, or `key`, which opened it, is the thread's no longer:
    /// what a relay of that thread is served.
    fn serve(&self, thread: ThreadId, key: &str, server: Server, read: SessionRead, write: SessionWrite) -> BoxFuture<'static, anyhow::Result<()>>;
    /// The sessions open now.
    fn sessions(&self) -> &Sessions;
}

/// The node itself, as the HTTP side's [`Backend`].
pub struct NodeBackend(pub Arc<Node>);

impl Backend for NodeBackend {
    fn thread_of(&self, key: &str) -> Option<ThreadId> {
        self.0.store().thread_of_tools_key(key).ok().flatten()
    }

    fn serve(&self, thread: ThreadId, key: &str, server: Server, read: SessionRead, write: SessionWrite) -> BoxFuture<'static, anyhow::Result<()>> {
        let node = self.0.clone();
        let read = node.shared.tools.until_revoked(key, read);
        let key = key.to_owned();
        Box::pin(async move {
            // Retired since the request showed it: nothing is served.
            anyhow::ensure!(node.store().thread_of_tools_key(&key)?.as_ref() == Some(&thread), super::REVOKED);
            match server {
                Server::Pill => super::serve(&node, thread, key, read, write).await,
                Server::Cua => node.shared.cua.clone().session(thread, read, write).await,
                Server::Mcp(server) => node.shared.mcp.clone().session(thread, server, read, write).await,
            }
        })
    }

    fn sessions(&self) -> &Sessions {
        &self.0.shared.tools.http
    }
}

/// The sessions open now, by id.
#[derive(Default)]
pub struct Sessions {
    /// Shared, so a session's opening request can take it out
    /// ([`InitGuard`]) wherever its answer is written.
    by_id: Arc<Mutex<HashMap<String, Arc<Session>>>>,
}

impl Sessions {
    fn locked(&self) -> std::sync::MutexGuard<'_, HashMap<String, Arc<Session>>> {
        self.by_id.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// How many sessions are open.
    pub fn len(&self) -> usize {
        self.locked().len()
    }

    /// Whether no session is open.
    pub fn is_empty(&self) -> bool {
        self.locked().is_empty()
    }

    /// The session `id`, if `thread` opened it for `server`.
    fn get(&self, id: &str, thread: &ThreadId, server: &Server) -> Option<Arc<Session>> {
        self.locked().get(id).filter(|session| session.thread == *thread && session.server == *server && !session.ended()).cloned()
    }

    /// Ends every session `thread` opened before `opened_before`, with
    /// either server: its harness's process was ended (HC-2A,
    /// [`crate::engine::RunHook::processes_ended`]), and a process killed
    /// never sends a `DELETE`. Its calls end with it, as a relay's do when
    /// its harness exits (the hub is told, where it takes cancels). A
    /// session opened since is a process's started after the end began,
    /// and stays. Says how many ended.
    pub fn end_thread(&self, thread: &ThreadId, opened_before: Instant) -> usize {
        self.end_where(|session| session.thread == *thread && session.opened < opened_before)
    }

    /// Ends every session `key` opened: it is its thread's no longer
    /// ([`super::Tools::revoke_key`]). Says how many ended.
    pub fn end_key(&self, key: &str) -> usize {
        self.end_where(|session| session.key == key)
    }

    /// How many sessions `thread` has open, with either server.
    pub fn of_thread(&self, thread: &ThreadId) -> usize {
        self.locked().values().filter(|session| session.thread == *thread && !session.ended()).count()
    }

    fn end(&self, id: &str) -> bool {
        let gone = self.locked().remove(id);
        match gone {
            Some(session) => {
                session.end();
                true
            }
            None => false,
        }
    }

    /// Ends every session whose server ended, every one nobody has sent to
    /// for `idle` with no request or stream open, and every one whose stream
    /// was open once and has had nothing open for [`STREAM_GONE`] (or
    /// `idle`, if shorter). Says how many ended; those ended for a stream
    /// gone ([`Reaped::StreamGone`]) are logged apart, so a harness that
    /// exited reads apart from a session left idle.
    pub fn reap(&self, idle: Duration) -> usize {
        let gone = reaped(&mut self.locked(), idle);
        let stream_gone = gone.iter().filter(|(_, why)| *why == Reaped::StreamGone).count();
        if stream_gone > 0 {
            tracing::info!(stream_gone, "tool sessions over HTTP whose harness dropped its stream ended");
        }
        gone.iter().for_each(|(session, _)| session.end());
        gone.len()
    }

    /// Ends every session of a thread `kept` says the node no longer has,
    /// open or not: a forgotten thread's harness has no use for its tools,
    /// and its sessions would otherwise wait out [`IDLE`] (or never end,
    /// with a stream left open). `kept` is asked once a thread, with the
    /// sessions let go. Says how many ended.
    pub fn reap_orphans(&self, kept: impl Fn(&ThreadId) -> bool) -> usize {
        let mut threads: Vec<ThreadId> = self.locked().values().map(|session| session.thread.clone()).collect();
        threads.sort_unstable_by(|a, b| a.as_str().cmp(b.as_str()));
        threads.dedup();
        let gone: Vec<ThreadId> = threads.into_iter().filter(|thread| !kept(thread)).collect();
        if gone.is_empty() {
            return 0;
        }
        self.end_where(|session| gone.contains(&session.thread))
    }

    /// The threads with a session open now, each once: for tests (the
    /// node's own and `tests/bounded_residency.rs`).
    #[doc(hidden)]
    pub fn threads(&self) -> usize {
        let sessions = self.locked();
        let mut threads: Vec<&ThreadId> = sessions.values().map(|session| &session.thread).collect();
        threads.sort_unstable_by(|a, b| a.as_str().cmp(b.as_str()));
        threads.dedup();
        threads.len()
    }

    /// Ends every session `of` picks, taken out under one hold and ended
    /// with it let go. Says how many ended.
    fn end_where(&self, of: impl Fn(&Session) -> bool) -> usize {
        let gone: Vec<Arc<Session>> = {
            let mut sessions = self.locked();
            let ids: Vec<String> = sessions.iter().filter(|(_, session)| of(session)).map(|(id, _)| id.clone()).collect();
            ids.iter().filter_map(|id| sessions.remove(id)).collect()
        };
        gone.iter().for_each(Session::end);
        gone.len()
    }

    /// A new session for `thread` with `server`, made by `start` and kept
    /// under a new id, if there is room: checked and taken under one hold
    /// of the sessions, so two at once never pass the limits together.
    /// A thread at [`SESSIONS_PER_THREAD`] has its longest idle session
    /// with that server ended to make room; with none idle it is refused,
    /// and every other thread still has room. Past [`SESSIONS_MOST`] in all,
    /// sessions idle for a minute are ended first.
    fn admit(&self, thread: &ThreadId, server: &Server, start: impl FnOnce() -> Arc<Session>) -> Result<(String, Arc<Session>), (StatusCode, &'static str)> {
        let mut gone = Vec::new();
        let admitted = {
            let mut sessions = self.locked();
            let mine = |sessions: &HashMap<String, Arc<Session>>| sessions.values().filter(|session| session.thread == *thread && session.server == *server && !session.ended()).count();
            if mine(&sessions) >= SESSIONS_PER_THREAD {
                gone.extend(reaped(&mut sessions, IDLE).into_iter().map(|(session, _)| session));
            }
            if mine(&sessions) >= SESSIONS_PER_THREAD {
                let oldest = sessions
                    .iter()
                    .filter(|(_, session)| session.thread == *thread && session.server == *server)
                    .filter_map(|(id, session)| session.idle_for().map(|idle| (idle, id.clone())))
                    .max_by_key(|(idle, _)| *idle)
                    .map(|(_, id)| id);
                gone.extend(oldest.and_then(|id| sessions.remove(&id)));
            }
            if sessions.len() >= SESSIONS_MOST {
                gone.extend(reaped(&mut sessions, IDLE.min(Duration::from_secs(60))).into_iter().map(|(session, _)| session));
            }
            if mine(&sessions) >= SESSIONS_PER_THREAD {
                Err((StatusCode::TOO_MANY_REQUESTS, "this thread has too many tool sessions busy at once"))
            } else if sessions.len() >= SESSIONS_MOST {
                Err((StatusCode::SERVICE_UNAVAILABLE, "too many tool sessions are open"))
            } else {
                let session = start();
                let id = uuid::Uuid::new_v4().simple().to_string();
                sessions.insert(id.clone(), session.clone());
                Ok((id, session))
            }
        };
        gone.iter().for_each(Session::end);
        admitted
    }
}

/// Takes out of `sessions` every one whose server ended, every one idle
/// for `idle` with nothing open, and every one whose harness held a stream
/// and has had nothing open for [`STREAM_GONE`]: the caller ends them, the
/// hold let go, each with why.
fn reaped(sessions: &mut HashMap<String, Arc<Session>>, idle: Duration) -> Vec<(Arc<Session>, Reaped)> {
    let ids: Vec<(String, Reaped)> = sessions.iter().filter_map(|(id, session)| Reaped::why(session, idle).map(|why| (id.clone(), why))).collect();
    ids.into_iter().filter_map(|(id, why)| sessions.remove(&id).map(|session| (session, why))).collect()
}

/// Why [`reaped`] takes a session out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reaped {
    /// Its server ended.
    Ended,
    /// Nobody sent to it for the reap's `idle`, with nothing open.
    Idle,
    /// Its harness held a stream and has had nothing open for
    /// [`STREAM_GONE`] (short of `idle`): the harness is gone.
    StreamGone,
}

impl Reaped {
    /// Why `session` is reaped with `idle`, if it is.
    fn why(session: &Session, idle: Duration) -> Option<Reaped> {
        if session.ended() {
            return Some(Reaped::Ended);
        }
        let quiet = session.idle_for()?;
        if quiet >= idle {
            Some(Reaped::Idle)
        } else if session.streamed.load(Ordering::Acquire) && quiet >= STREAM_GONE {
            Some(Reaped::StreamGone)
        } else {
            None
        }
    }
}

/// One harness's session with a server: that server run over an in-memory
/// pipe, its answers routed to the requests waiting for them, its notices
/// to the session's event stream.
pub struct Session {
    thread: ThreadId,
    /// The thread's key that opened it. Never said.
    key: String,
    server: Server,
    /// The pipe's end the harness's messages are written into; `None` once
    /// the session is ended, which ends the server's reading.
    input: tokio::sync::Mutex<Option<SessionWrite>>,
    /// Requests waiting for their answers, by id as JSON, each with its
    /// number ([`Session::asks`]), so letting a request go forgets only its
    /// own waiter, never a later one under the same id. `None` is sent for
    /// one the harness cancelled: its response ends with no answer.
    ///
    /// Held before [`Session::following`] where both are ([`Session::send`]),
    /// never after.
    waiting: Mutex<HashMap<String, (u64, Waiter)>>,
    /// The number of the next waiter.
    asks: AtomicU64,
    /// The task that routes the server's lines: stopped when the session
    /// ends, so the pipe goes with it.
    router: Mutex<Option<tokio::task::AbortHandle>>,
    /// Where notices go: the open `GET` stream, if one is, holding at most
    /// [`NOTICES_MOST`] unread.
    notices: Mutex<Option<mpsc::Sender<Value>>>,
    /// Where progress goes for a request on an event stream asked with a
    /// progress token: that request's own stream, by the token as JSON,
    /// each with the number of the [`Following`] that put it there. Taken
    /// out as its stream goes, and all of it as the session ends.
    following: Mutex<HashMap<String, (u64, mpsc::Sender<Value>)>>,
    /// The number of the next [`Following`].
    follows: AtomicU64,
    /// Requests and streams open now.
    open: AtomicUsize,
    /// When the harness last sent anything.
    last: Mutex<Instant>,
    /// When it was opened ([`Sessions::end_thread`]).
    opened: Instant,
    /// The server's side ended.
    over: std::sync::atomic::AtomicBool,
    /// Its harness has opened a stream of notices: it is gone once it holds
    /// nothing open for [`STREAM_GONE`].
    streamed: std::sync::atomic::AtomicBool,
    /// Whether a failed call's text is escaped ([`HARNESS_HEADER`]).
    escapes: bool,
}

impl Session {
    /// Starts `server` for `thread`, which showed `key`, over a new pipe; its
    /// errors escaped where it `escapes` ([`HARNESS_HEADER`]).
    pub fn start(backend: &dyn Backend, thread: ThreadId, key: &str, server: Server, escapes: bool) -> Arc<Session> {
        let (ours, theirs) = tokio::io::duplex(PIPE);
        let (their_read, their_write) = tokio::io::split(theirs);
        let (our_read, our_write) = tokio::io::split(ours);
        let session = Arc::new(Session {
            thread: thread.clone(),
            key: key.to_owned(),
            server: server.clone(),
            input: tokio::sync::Mutex::new(Some(our_write)),
            waiting: Mutex::default(),
            asks: AtomicU64::new(0),
            router: Mutex::default(),
            notices: Mutex::default(),
            following: Mutex::default(),
            follows: AtomicU64::new(0),
            open: AtomicUsize::new(0),
            last: Mutex::new(Instant::now()),
            opened: Instant::now(),
            over: std::sync::atomic::AtomicBool::new(false),
            streamed: std::sync::atomic::AtomicBool::new(false),
            escapes,
        });
        let serving = backend.serve(thread.clone(), key, server, BufReader::new(their_read), their_write);
        tokio::spawn(async move {
            if let Err(err) = serving.await {
                tracing::debug!(%thread, error = %err, "a tool session over HTTP ended");
            }
        });
        let routed = Arc::downgrade(&session);
        let router = tokio::spawn(async move {
            let mut lines = BufReader::new(our_read).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let Some(session) = routed.upgrade() else { return };
                match serde_json::from_str::<Value>(&line) {
                    Ok(Value::Array(many)) => many.into_iter().for_each(|message| session.route(message)),
                    Ok(message) => session.route(message),
                    Err(_) => {}
                }
            }
            if let Some(session) = routed.upgrade() {
                session.over.store(true, Ordering::Release);
                // Nothing will answer them now: each waiting request is told.
                session.waiting_locked().clear();
                *session.notices_locked() = None;
                session.following_locked().clear();
            }
        });
        *session.router.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(router.abort_handle());
        session
    }

    fn waiting_locked(&self) -> std::sync::MutexGuard<'_, HashMap<String, (u64, Waiter)>> {
        self.waiting.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn notices_locked(&self) -> std::sync::MutexGuard<'_, Option<mpsc::Sender<Value>>> {
        self.notices.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn following_locked(&self) -> std::sync::MutexGuard<'_, HashMap<String, (u64, mpsc::Sender<Value>)>> {
        self.following.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Has progress under `tokens` (each as JSON) go to a stream of its
    /// own from now on, until the [`Following`] given back goes. A token
    /// already followed (against the protocol: one token, two requests) is
    /// the newest request's.
    fn follow(self: &Arc<Self>, tokens: Vec<String>) -> (Following, mpsc::Receiver<Value>) {
        let (to, heard) = mpsc::channel(NOTICES_MOST);
        let number = self.follows.fetch_add(1, Ordering::Relaxed);
        let mut following = self.following_locked();
        for token in &tokens {
            following.insert(token.clone(), (number, to.clone()));
        }
        (Following { session: self.clone(), tokens, number }, heard)
    }

    fn ended(&self) -> bool {
        self.over.load(Ordering::Acquire)
    }

    /// How long nobody has sent to it, while nothing is open; `None` while
    /// a request or stream is.
    fn idle_for(&self) -> Option<Duration> {
        (self.open.load(Ordering::Acquire) == 0).then(|| self.last.lock().unwrap_or_else(std::sync::PoisonError::into_inner).elapsed())
    }

    fn touch(&self) {
        *self.last.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Instant::now();
    }

    /// The server said `message`: an answer goes to the request waiting for
    /// it (none waits: it is dropped), progress to the stream of the request
    /// that asked for it under its token ([`Session::follow`]), anything
    /// else (and progress no such stream follows) to the event stream.
    fn route(&self, mut message: Value) {
        let answers = message.get("method").is_none() && (message.get("result").is_some() || message.get("error").is_some());
        if answers {
            if let Some(id) = message.get("id").filter(|id| !id.is_null())
                && let Some((_, waiter)) = self.waiting_locked().remove(&id.to_string())
            {
                if self.escapes {
                    super::escape_error_percents(&mut message);
                }
                let _ = waiter.send(Some(message));
            }
            return;
        }
        if message.get("method").and_then(Value::as_str) == Some("notifications/progress")
            && let Some(token) = message.pointer("/params/progressToken")
        {
            let to = self.following_locked().get(&token.to_string()).map(|(_, to)| to.clone());
            if let Some(to) = to {
                // Never queued past its room, as a notice is not.
                let _ = to.try_send(message);
                return;
            }
        }
        // A stream not read (its harness stalled) is never queued past its
        // room: the notice is dropped, as with no stream open.
        if let Some(stream) = self.notices_locked().as_ref() {
            let _ = stream.try_send(message);
        }
    }

    /// Ends the session: the server reads no more, so it ends and its calls
    /// with it, as a relay's do when its harness exits. A request still
    /// waiting is told the session ended; an open stream ends.
    ///
    /// Dropping the pipe's write half is not enough: the router still holds
    /// the read half, and the pipe closes only once both are gone. So the
    /// write half is shut (the server reads its end at once), and then the
    /// router is stopped.
    ///
    /// Marked over at once, before anything is let go: a request or stream
    /// that comes after finds it over ([`Session::send`],
    /// [`Session::listen`]), and one that came before is let go here. The
    /// router keeps draining the server until the pipe is shut, so a server
    /// with much to say never stops reading while a write waits on it.
    fn end(self: &Arc<Self>) {
        self.over.store(true, Ordering::Release);
        self.waiting_locked().clear();
        *self.notices_locked() = None;
        self.following_locked().clear();
        let session = self.clone();
        // After any write under way.
        tokio::spawn(async move {
            let pipe = session.input.lock().await.take();
            if let Some(mut pipe) = pipe {
                let _ = pipe.shutdown().await;
            }
            session.stop();
        });
    }

    /// Everything of ending but the pipe: marked over (first, so nothing
    /// waits after the waiters are let go), no answer is waited for, no
    /// notice goes out, and the router stops.
    fn stop(&self) {
        self.over.store(true, Ordering::Release);
        if let Some(router) = self.router.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take() {
            router.abort();
        }
        self.waiting_locked().clear();
        *self.notices_locked() = None;
        self.following_locked().clear();
    }

    /// Its server told each of `cancels` (requests nobody waits for now),
    /// and, with `end`, the session ended after them: its pipe shut, its
    /// router stopped.
    async fn abandon(self: Arc<Self>, cancels: Vec<Value>, end: bool) {
        let mut input = self.input.lock().await;
        if let Some(pipe) = input.as_mut() {
            for cancel in &cancels {
                let Ok(line) = pill_proto::json_line::line(cancel) else { continue };
                if pipe.write_all(&line).await.is_err() {
                    break;
                }
            }
            let _ = pipe.flush().await;
        }
        if end {
            if let Some(mut pipe) = input.take() {
                let _ = pipe.shutdown().await;
            }
            drop(input);
            self.stop();
        }
    }

    /// Writes the harness's messages into the pipe, each request's answer
    /// to come to its receiver. `Err` once the session has ended.
    ///
    /// With `follows` (they are answered on an event stream), the progress
    /// tokens of the requests that wait here are followed
    /// ([`Session::follow`]) before the server can hear them, so no
    /// progress comes before their stream is there. A request refused here
    /// follows nothing: its token, if another request's, stays that one's.
    async fn send(self: &Arc<Self>, messages: &[Value], follows: bool) -> Result<(Vec<Asked>, Option<Followed>), ()> {
        self.touch();
        let mut asked = Vec::new();
        let mut early = Vec::new();
        // Which messages go to the server: all but a request refused here.
        let mut passed = Vec::with_capacity(messages.len());
        let following = {
            let mut waiting = self.waiting_locked();
            let mut tokens = Vec::new();
            for message in messages {
                let Some(id) = request_id(message) else {
                    // The harness gave up on a request: the server is told
                    // (it drops the call), and the request's response ends
                    // with no answer, as a relay's harness is sent none.
                    if message.get("method").and_then(Value::as_str) == Some("notifications/cancelled")
                        && let Some(cancelled) = message.pointer("/params/requestId")
                        && let Some((_, waiter)) = waiting.remove(&cancelled.to_string())
                    {
                        let _ = waiter.send(None);
                    }
                    passed.push(message);
                    continue;
                };
                let (answer, answered) = oneshot::channel();
                let key = id.to_string();
                if waiting.contains_key(&key) {
                    // Against the protocol: one id, two requests. The first
                    // keeps its answer; this one is refused here, and never
                    // reaches the server (a call is never run twice).
                    // Never waits under the id either: letting its response
                    // go must not forget the first one's waiter.
                    let _ = answer.send(Some(failure(id.clone(), -32600, "a request with this id is already waiting in this session")));
                    early.push(Asked { id: id.clone(), answered, number: None });
                    continue;
                }
                let number = self.asks.fetch_add(1, Ordering::Relaxed);
                waiting.insert(key, (number, answer));
                asked.push(Asked { id: id.clone(), answered, number: Some(number) });
                if follows && let Some(token) = progress_token(message) {
                    tokens.push(token);
                }
                passed.push(message);
            }
            // Under the same hold as the waiters, so whose a token is
            // follows whose request waits.
            (!tokens.is_empty()).then(|| self.follow(tokens))
        };
        let mut input = self.input.lock().await;
        // Ended, its pipe not yet shut: refused as one whose pipe is. Its
        // end marked it over before letting the waiters go, so a waiter put
        // in after that is seen here and never left waiting, and nothing is
        // written to a server that is being shut.
        let Some(pipe) = input.as_mut().filter(|_| !self.ended()) else {
            self.forget(&Asked::waiting(&asked));
            return Err(());
        };
        for message in passed {
            let written = match pill_proto::json_line::line(message) {
                Ok(line) => pipe.write_all(&line).await,
                Err(_) => continue,
            };
            if written.is_err() {
                // The server is gone: the pipe is shut and the session ends.
                if let Some(mut pipe) = input.take() {
                    let _ = pipe.shutdown().await;
                }
                drop(input);
                self.stop();
                return Err(());
            }
        }
        let _ = pipe.flush().await;
        drop(input);
        asked.extend(early);
        Ok((asked, following))
    }

    /// Lets go of the waiters of `asked` (each id with its waiter's number):
    /// each only while still its own, so a later request that took the id
    /// once the first was answered keeps its waiter.
    fn forget(&self, asked: &[(Value, u64)]) {
        let mut waiting = self.waiting_locked();
        for (id, number) in asked {
            let key = id.to_string();
            if waiting.get(&key).is_some_and(|(own, _)| own == number) {
                waiting.remove(&key);
            }
        }
    }

    /// Opens the session's event stream, replacing one open before; `None`
    /// once the session has ended (checked under the same hold its end lets
    /// the stream go under, so a stream is never left open on an ended one).
    fn listen(&self) -> Option<mpsc::Receiver<Value>> {
        let mut open = self.notices_locked();
        if self.ended() {
            return None;
        }
        let (stream, notices) = mpsc::channel(NOTICES_MOST);
        *open = Some(stream);
        self.streamed.store(true, Ordering::Release);
        Some(notices)
    }
}

/// Where a request's answer goes: `None` for one the harness cancelled.
type Waiter = oneshot::Sender<Option<Value>>;

/// The progress some requests followed on their stream
/// ([`Session::follow`]), and that stream's end of it.
type Followed = (Following, mpsc::Receiver<Value>);

/// A request [`Session::send`] took: its answer to come, and the number of
/// its waiter in the session under its id, if it waits there. One refused
/// there (its id already waiting) never does, so letting it go never
/// forgets another's waiter.
struct Asked {
    id: Value,
    answered: oneshot::Receiver<Option<Value>>,
    number: Option<u64>,
}

impl Asked {
    /// The ids, each with its waiter's number, of those among `asked` that
    /// wait in the session: what an [`Open`] forgets when it goes.
    fn waiting(asked: &[Asked]) -> Vec<(Value, u64)> {
        asked.iter().filter_map(|asked| Some((asked.id.clone(), asked.number?))).collect()
    }
}

/// Holds a request or stream open on a session, so it is never reaped
/// under it; the requests it waits for are forgotten when it goes (the
/// harness hung up: an answer to come is dropped, the call itself goes on
/// as a relay's does until the session ends).
struct Open {
    session: Arc<Session>,
    /// The ids it waits for, each with its waiter's number.
    ids: Vec<(Value, u64)>,
    /// The progress its requests asked for on its stream, followed until
    /// it goes.
    following: Option<Following>,
    /// The `initialize` that opened its session, until it is answered with
    /// a result.
    init: Option<InitGuard>,
}

impl Open {
    fn new(session: Arc<Session>, ids: Vec<(Value, u64)>) -> Open {
        session.open.fetch_add(1, Ordering::AcqRel);
        Open { session, ids, following: None, init: None }
    }

    /// `answer` came for the request `id`: the session's opening, answered
    /// with a result, keeps it.
    fn answered(&mut self, id: &Value, answer: &Value) {
        if let Some(init) = self.init.as_mut()
            && init.init_id.as_ref() == Some(id)
            && answer.get("result").is_some()
            && answer.get("error").is_none()
        {
            init.armed = false;
        }
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        // Its stream gone (answered, cancelled, or the harness hung up):
        // the session no longer sends progress to it.
        drop(self.following.take());
        // One of the hub's MCP servers: what it still waits for, nobody
        // can be sent, so its server is told to stop it.
        let abandoned: Vec<Value> = if matches!(self.session.server, Server::Mcp(_)) && !self.session.ended() {
            let waiting = self.session.waiting_locked();
            self.ids.iter().filter(|(id, number)| waiting.get(&id.to_string()).is_some_and(|(own, _)| own == number)).map(|(id, _)| id.clone()).collect()
        } else {
            Vec::new()
        };
        self.session.forget(&self.ids);
        self.session.touch();
        self.session.open.fetch_sub(1, Ordering::AcqRel);
        // Its opening never answered with a result: the session goes now,
        // after the cancels.
        let end = self.init.as_mut().is_some_and(InitGuard::take_out);
        if abandoned.is_empty() && !end {
            return;
        }
        if end {
            self.session.over.store(true, Ordering::Release);
            self.session.waiting_locked().clear();
            *self.session.notices_locked() = None;
            self.session.following_locked().clear();
        }
        let cancels: Vec<Value> = abandoned.into_iter().map(|id| json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": id, "reason": "the HTTP client disconnected" } })).collect();
        let session = self.session.clone();
        match tokio::runtime::Handle::try_current() {
            Ok(runtime) => {
                runtime.spawn(session.abandon(cancels, end));
            }
            Err(_) if end => session.stop(),
            Err(_) => {}
        }
    }
}

/// A session a `POST`'s `initialize` opened, kept only once that
/// `initialize` is answered with a result: taken out of the sessions and
/// ended as it is dropped, while armed.
struct InitGuard {
    sessions: std::sync::Weak<Mutex<HashMap<String, Arc<Session>>>>,
    id: String,
    session: Arc<Session>,
    /// The id of the `initialize` request.
    init_id: Option<Value>,
    armed: bool,
}

impl InitGuard {
    /// Taken out of the sessions, if armed (and disarmed): whether it was.
    fn take_out(&mut self) -> bool {
        if !self.armed {
            return false;
        }
        self.armed = false;
        if let Some(sessions) = self.sessions.upgrade() {
            let mut sessions = sessions.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if sessions.get(&self.id).is_some_and(|held| Arc::ptr_eq(held, &self.session)) {
                sessions.remove(&self.id);
            }
        }
        true
    }
}

impl Drop for InitGuard {
    fn drop(&mut self) {
        if self.take_out() {
            self.session.end();
        }
    }
}

/// Progress under some tokens going to one request's stream
/// ([`Session::follow`]): taken out of its session when it goes, each token
/// only while still its own, so nothing is left behind however the request
/// ends (it was never sent, answered, cancelled, or its harness hung up).
struct Following {
    session: Arc<Session>,
    tokens: Vec<String>,
    number: u64,
}

impl Drop for Following {
    fn drop(&mut self) {
        let mut following = self.session.following_locked();
        for token in &self.tokens {
            if following.get(token).is_some_and(|(number, _)| *number == self.number) {
                following.remove(token);
            }
        }
    }
}

/// The progress token (as JSON) a request asks its progress to be
/// reported under: a string or a number, as the server takes one
/// (`super::progress_token`).
fn progress_token(request: &Value) -> Option<String> {
    request.pointer("/params/_meta/progressToken").filter(|token| token.is_string() || token.is_number()).map(Value::to_string)
}

/// A request's id: a message with a method and an id that is not null.
pub(crate) fn request_id(message: &Value) -> Option<&Value> {
    message.get("method")?;
    message.get("id").filter(|id| !id.is_null())
}

fn failure(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

fn whole(status: StatusCode, content: Option<(&'static str, Vec<u8>)>) -> Response<Body> {
    let mut response = Response::builder().status(status);
    let body = match content {
        Some((kind, bytes)) => {
            response = response.header(CONTENT_TYPE, kind);
            Bytes::from(bytes)
        }
        None => Bytes::new(),
    };
    response.body(Full::new(body).boxed_unsync()).unwrap_or_else(|_| Response::new(Full::new(Bytes::new()).boxed_unsync()))
}

/// A refusal, with a JSON-RPC error saying why (the id unknown: null).
fn refuse(status: StatusCode, why: &str) -> Response<Body> {
    let body = serde_json::to_vec(&failure(Value::Null, -32600, why)).unwrap_or_default();
    whole(status, Some(("application/json", body)))
}

/// The refusal of a request that shows no thread's key.
fn no_key() -> Response<Body> {
    let mut refused = refuse(StatusCode::UNAUTHORIZED, "show the thread's tools key as a bearer token");
    refused.headers_mut().insert(WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
    refused
}

fn event(message: &Value) -> Bytes {
    let json = serde_json::to_string(message).unwrap_or_default();
    Bytes::from(format!("event: message\ndata: {json}\n\n"))
}

/// An event stream fed by `frames` until it ends.
fn stream(frames: mpsc::Receiver<Bytes>) -> Response<Body> {
    let body = StreamBody::new(futures::stream::unfold(frames, |mut frames| async move {
        frames.recv().await.map(|bytes| (Ok::<_, Infallible>(Frame::data(bytes)), frames))
    }));
    Response::builder()
        .status(StatusCode::OK)
        .header(CONTENT_TYPE, "text/event-stream")
        .header(CACHE_CONTROL, "no-cache")
        .body(BodyExt::boxed_unsync(body))
        .unwrap_or_else(|_| refuse(StatusCode::INTERNAL_SERVER_ERROR, "the stream could not be opened"))
}

fn takes_events(request: &Request<Incoming>) -> bool {
    request.headers().get_all(ACCEPT).iter().any(|value| value.to_str().is_ok_and(|accept| accept.contains("text/event-stream")))
}

fn bearer(request: &Request<Incoming>) -> Option<&str> {
    let value = request.headers().get(AUTHORIZATION)?.to_str().ok()?;
    let (scheme, key) = value.trim().split_once(' ')?;
    scheme.eq_ignore_ascii_case("bearer").then(|| key.trim()).filter(|key| !key.is_empty())
}

fn session_id(request: &Request<Incoming>) -> Option<String> {
    request.headers().get(SESSION_HEADER)?.to_str().ok().map(str::trim).filter(|id| !id.is_empty()).map(str::to_owned)
}

/// Serves one HTTP connection, as many requests as it carries. One whose
/// request's headers are not all in within [`super::KEY_WAIT`] is dropped.
pub async fn serve<B: Backend>(backend: Arc<B>, stream: tokio::net::TcpStream) -> anyhow::Result<()> {
    serve_within(backend, stream, super::KEY_WAIT).await
}

/// [`serve`], with how long a request's headers may take.
async fn serve_within<B: Backend>(backend: Arc<B>, stream: tokio::net::TcpStream, headers_within: Duration) -> anyhow::Result<()> {
    let service = hyper::service::service_fn(move |request| {
        let backend = backend.clone();
        async move { Ok::<_, Infallible>(answer(backend.as_ref(), request).await) }
    });
    hyper::server::conn::http1::Builder::new()
        .timer(hyper_util::rt::TokioTimer::new())
        .header_read_timeout(headers_within)
        .serve_connection(hyper_util::rt::TokioIo::new(stream), service)
        .await?;
    Ok(())
}

/// One HTTP request to the tool server.
pub async fn answer<B: Backend>(backend: &B, request: Request<Incoming>) -> Response<Body> {
    if request.headers().contains_key(ORIGIN) {
        return refuse(StatusCode::FORBIDDEN, "a thread's tools are not for a web page");
    }
    let Some(server) = Server::at(request.uri().path()) else {
        return refuse(StatusCode::NOT_FOUND, "no tool server here: /mcp, /mcp/cua or /mcp/hub/<id>");
    };
    let Some((key, thread)) = bearer(&request).and_then(|key| Some((key.to_owned(), backend.thread_of(key)?))) else {
        return no_key();
    };
    let named = session_id(&request);
    match *request.method() {
        Method::POST => post(backend, thread, &key, server, named, request).await,
        Method::GET => {
            let Some(id) = named else { return refuse(StatusCode::BAD_REQUEST, "a stream of notices needs a session: initialize first") };
            if !takes_events(&request) {
                return refuse(StatusCode::NOT_ACCEPTABLE, "a stream of notices is text/event-stream");
            }
            let Some(session) = backend.sessions().get(&id, &thread, &server) else { return refuse(StatusCode::NOT_FOUND, "no such session") };
            session.touch();
            listen(session)
        }
        Method::DELETE => {
            let Some(id) = named else { return refuse(StatusCode::BAD_REQUEST, "which session? name it in Mcp-Session-Id") };
            if backend.sessions().get(&id, &thread, &server).is_none() || !backend.sessions().end(&id) {
                return refuse(StatusCode::NOT_FOUND, "no such session");
            }
            whole(StatusCode::OK, None)
        }
        _ => {
            let mut refused = refuse(StatusCode::METHOD_NOT_ALLOWED, "POST, GET or DELETE");
            refused.headers_mut().insert(ALLOW, HeaderValue::from_static("POST, GET, DELETE"));
            refused
        }
    }
}

async fn post<B: Backend>(backend: &B, thread: ThreadId, key: &str, server: Server, named: Option<String>, request: Request<Incoming>) -> Response<Body> {
    let events = takes_events(&request);
    let escapes = request.headers().get(HARNESS_HEADER).is_some_and(|harness| harness.as_bytes() == super::ESCAPES_ERROR_PERCENTS.as_bytes());
    let body = match read_body(request.into_body()).await {
        Ok(body) => body,
        Err(refused) => return *refused,
    };
    // The body may be long in coming: the key may have been retired since.
    if backend.thread_of(key).as_ref() != Some(&thread) {
        return no_key();
    }
    let (messages, batch) = match serde_json::from_slice::<Value>(&body) {
        Ok(Value::Array(many)) if !many.is_empty() => (many, true),
        Ok(one @ Value::Object(_)) => (vec![one], false),
        _ => return whole(StatusCode::BAD_REQUEST, Some(("application/json", serde_json::to_vec(&failure(Value::Null, -32700, "the body is not a JSON-RPC message")).unwrap_or_default()))),
    };
    // The `initialize` request (with its own id) and where it is.
    let opening = messages.iter().enumerate().find_map(|(at, message)| (message.get("method").and_then(Value::as_str) == Some("initialize")).then(|| request_id(message)).flatten().map(|id| (at, id.clone())));
    let init_id = opening.as_ref().map(|(_, id)| id.clone());
    let initializes = init_id.is_some();
    let (session, opened) = match named {
        Some(id) => match backend.sessions().get(&id, &thread, &server) {
            Some(session) => (session, None),
            None => return refuse(StatusCode::NOT_FOUND, "no such session: initialize again"),
        },
        None if initializes => match backend.sessions().admit(&thread, &server, || Session::start(backend, thread.clone(), key, server.clone(), escapes)) {
            Ok((id, session)) => (session, Some(id)),
            Err((status, why)) => return refuse(status, why),
        },
        None => return refuse(StatusCode::BAD_REQUEST, "no session: initialize first, then name it in Mcp-Session-Id"),
    };
    // A session opened here is kept only once its `initialize` is answered
    // with a result: ended at once otherwise, however this request ends.
    let mut init = opened.as_ref().map(|id| InitGuard { sessions: Arc::downgrade(&backend.sessions().by_id), id: id.clone(), session: session.clone(), init_id: init_id.clone(), armed: true });
    // Progress followed on the requests' own stream, only when there is
    // one: a request answered as JSON has its progress on the session's.
    let Ok((asked, following)) = session.send(&messages, events).await else {
        return refuse(StatusCode::NOT_FOUND, "the session has ended: initialize again");
    };
    // Only an `initialize` that went to its server can keep the session:
    // one refused here (an earlier request of the same message holds its
    // id) never answers for it, whatever answers under its id.
    if let (Some(guard), Some((at, id))) = (init.as_mut(), opening.as_ref())
        && messages[..*at].iter().any(|earlier| request_id(earlier) == Some(id))
    {
        guard.init_id = None;
    }
    let mut response = if asked.is_empty() {
        whole(StatusCode::ACCEPTED, None)
    } else if events {
        answers_as_events(session, asked, following, init)
    } else {
        answers_as_json(session, asked, batch, init).await
    };
    if let Some(id) = opened
        && let Ok(value) = HeaderValue::from_str(&id)
    {
        response.headers_mut().insert(SESSION_HEADER, value);
    }
    response
}

/// Waits for a request's answer: what came, `None` for one the harness
/// cancelled, or an error for one that never will come (the session ended).
async fn next_answer(id: Value, answered: oneshot::Receiver<Option<Value>>) -> Option<Value> {
    answered.await.unwrap_or_else(|_| Some(failure(id, -32603, "the tool session ended before it answered")))
}

async fn answers_as_json(session: Arc<Session>, asked: Vec<Asked>, batch: bool, init: Option<InitGuard>) -> Response<Body> {
    let mut open = Open::new(session, Asked::waiting(&asked));
    open.init = init;
    let mut answers = Vec::with_capacity(asked.len());
    for Asked { id, answered, .. } in asked {
        let answer = next_answer(id.clone(), answered).await;
        if let Some(answer) = &answer {
            open.answered(&id, answer);
        }
        answers.extend(answer);
    }
    // Every request cancelled: nothing to answer.
    if answers.is_empty() {
        return whole(StatusCode::ACCEPTED, None);
    }
    let body = if batch { json!(answers) } else { answers.pop().unwrap_or(Value::Null) };
    whole(StatusCode::OK, Some(("application/json", serde_json::to_vec(&body).unwrap_or_default())))
}

/// The next progress `heard` for a stream, `None` once nothing more can
/// come (or nothing is followed).
async fn heard_next(heard: &mut Option<mpsc::Receiver<Value>>) -> Option<Value> {
    match heard {
        Some(heard) => heard.recv().await,
        None => None,
    }
}

fn answers_as_events(session: Arc<Session>, asked: Vec<Asked>, following: Option<Followed>, init: Option<InitGuard>) -> Response<Body> {
    let (frames, taken) = mpsc::channel::<Bytes>(16);
    let mut open = Open::new(session, Asked::waiting(&asked));
    open.init = init;
    let mut heard = following.map(|(following, heard)| {
        open.following = Some(following);
        heard
    });
    tokio::spawn(async move {
        let mut open = open;
        let mut beat = tokio::time::interval_at(tokio::time::Instant::now() + KEEPALIVE, KEEPALIVE);
        for Asked { id, answered, .. } in asked {
            let mut answered = std::pin::pin!(next_answer(id.clone(), answered));
            loop {
                tokio::select! {
                    // Progress first: what the server said before its answer
                    // goes out before it.
                    biased;
                    Some(progress) = heard_next(&mut heard) => {
                        if frames.send(event(&progress)).await.is_err() {
                            return;
                        }
                    }
                    message = &mut answered => {
                        // A cancelled request is sent no answer.
                        if let Some(message) = message {
                            if frames.send(event(&message)).await.is_err() {
                                return;
                            }
                            // Written: an opening answered with a result
                            // keeps its session.
                            open.answered(&id, &message);
                        }
                        break;
                    }
                    _ = beat.tick() => {
                        if frames.send(Bytes::from_static(b": still working\n\n")).await.is_err() {
                            return;
                        }
                    }
                    () = frames.closed() => return,
                }
            }
        }
    });
    stream(taken)
}

fn listen(session: Arc<Session>) -> Response<Body> {
    let Some(mut notices) = session.listen() else { return refuse(StatusCode::NOT_FOUND, "the session has ended: initialize again") };
    let (frames, taken) = mpsc::channel::<Bytes>(16);
    let open = Open::new(session, Vec::new());
    tokio::spawn(async move {
        let _open = open;
        let mut beat = tokio::time::interval_at(tokio::time::Instant::now() + KEEPALIVE, KEEPALIVE);
        loop {
            let frame = tokio::select! {
                notice = notices.recv() => match notice {
                    Some(notice) => event(&notice),
                    None => return,
                },
                _ = beat.tick() => Bytes::from_static(b": open\n\n"),
                () = frames.closed() => return,
            };
            if frames.send(frame).await.is_err() {
                return;
            }
        }
    });
    stream(taken)
}

/// The request's whole body, up to [`BODY_MOST`]; the refusal is boxed to
/// keep the `Result` small.
async fn read_body(mut body: Incoming) -> Result<Bytes, Box<Response<Body>>> {
    let mut whole_body = Vec::new();
    while let Some(frame) = body.frame().await {
        let Ok(frame) = frame else { return Err(Box::new(refuse(StatusCode::BAD_REQUEST, "the body was cut short"))) };
        if let Ok(data) = frame.into_data() {
            if whole_body.len() + data.len() > BODY_MOST {
                return Err(Box::new(refuse(StatusCode::PAYLOAD_TOO_LARGE, "the body is too large")));
            }
            whole_body.extend_from_slice(&data);
        }
    }
    Ok(Bytes::from(whole_body))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stand-in for the node: one key, one thread, and a server that
    /// answers `initialize`, `tools/list` and `tools/call` (an echo, or an
    /// error with a `%` when called `fail`), holds
    /// `slow` until told, says `list_changed` when called `change`, and
    /// holds `beats` until told while it says `notifications/progress`
    /// under the call's own progress token every 10 ms.
    struct Fake {
        sessions: Sessions,
        thread: ThreadId,
        other: ThreadId,
        served: AtomicUsize,
        /// Servers whose future has ended (their pipe read its end).
        ended: Arc<AtomicUsize>,
        release: tokio::sync::watch::Sender<bool>,
        /// Every message a server read, in order.
        seen: Arc<Mutex<Vec<Value>>>,
    }

    const KEY: &str = "tk_the_threads_key";
    /// Another thread's key.
    const OTHER_KEY: &str = "tk_another_threads_key";

    impl Fake {
        fn new() -> Arc<Fake> {
            Arc::new(Fake {
                sessions: Sessions::default(),
                thread: "thr_01M9ECNYV31QHP2887N7N10837".parse().unwrap(),
                other: "thr_01M9ECNYV31QHP2887N7N10838".parse().unwrap(),
                served: AtomicUsize::new(0),
                ended: Arc::default(),
                release: tokio::sync::watch::channel(false).0,
                seen: Arc::default(),
            })
        }

        /// Waits until `n` servers have ended, or fails after 5 s.
        async fn servers_ended(&self, n: usize) {
            let until = Instant::now() + Duration::from_secs(5);
            while self.ended.load(Ordering::SeqCst) < n {
                assert!(Instant::now() < until, "{} of {n} servers ended", self.ended.load(Ordering::SeqCst));
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }

        /// The one session open, of the thread's.
        fn only_session(&self) -> Arc<Session> {
            self.sessions.locked().values().next().cloned().expect("a session")
        }
    }

    /// Counts a server's future as ended however it ends.
    struct EndedOnDrop(Arc<AtomicUsize>);

    impl Drop for EndedOnDrop {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// Waits for `test` to hold, or fails after 5 s.
    async fn until(what: &str, test: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !test() {
            assert!(Instant::now() < deadline, "{what}: not in time");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    impl Backend for Fake {
        fn thread_of(&self, key: &str) -> Option<ThreadId> {
            match key {
                KEY => Some(self.thread.clone()),
                OTHER_KEY => Some(self.other.clone()),
                _ => None,
            }
        }

        fn serve(&self, _thread: ThreadId, _key: &str, server: Server, read: SessionRead, mut write: SessionWrite) -> BoxFuture<'static, anyhow::Result<()>> {
            self.served.fetch_add(1, Ordering::SeqCst);
            let release = self.release.subscribe();
            let ended = EndedOnDrop(self.ended.clone());
            let seen = self.seen.clone();
            Box::pin(async move {
                let _ended = ended;
                let mut lines = read.lines();
                let (out, mut outgoing) = mpsc::unbounded_channel::<Value>();
                loop {
                    tokio::select! {
                        line = lines.next_line() => {
                            let Some(line) = line? else { break };
                            let message: Value = serde_json::from_str(&line)?;
                            seen.lock().unwrap().push(message.clone());
                            let id = message["id"].clone();
                            let reply = match message["method"].as_str() {
                                // Held unanswered, or refused, when asked.
                                Some("initialize") if message["params"]["hold"] == true => continue,
                                Some("initialize") if message["params"]["refuse"] == true => json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32000, "message": "refused" } }),
                                Some("initialize") => json!({ "jsonrpc": "2.0", "id": id, "result": { "serverInfo": { "name": if server == Server::Pill { "pill" } else { "pill_cua" } } } }),
                                Some("tools/list") => json!({ "jsonrpc": "2.0", "id": id, "result": { "tools": [{ "name": "say_back" }] } }),
                                Some("tools/call") if message["params"]["name"] == "change" => {
                                    let _ = out.send(json!({ "jsonrpc": "2.0", "method": "notifications/tools/list_changed" }));
                                    json!({ "jsonrpc": "2.0", "id": id, "result": { "content": [] } })
                                }
                                Some("tools/call") if message["params"]["name"] == "slow" => {
                                    let (out, mut release) = (out.clone(), release.clone());
                                    tokio::spawn(async move {
                                        let _ = release.wait_for(|go| *go).await;
                                        let _ = out.send(json!({ "jsonrpc": "2.0", "id": id, "result": { "content": [{ "type": "text", "text": "slow done" }] } }));
                                    });
                                    continue;
                                }
                                Some("tools/call") if message["params"]["name"] == "beats" => {
                                    let token = message["params"]["_meta"]["progressToken"].clone();
                                    let (out, mut release) = (out.clone(), release.clone());
                                    tokio::spawn(async move {
                                        let mut every = tokio::time::interval(Duration::from_millis(10));
                                        let mut beat = 0u64;
                                        loop {
                                            tokio::select! {
                                                _ = release.wait_for(|go| *go) => break,
                                                _ = every.tick() => {
                                                    beat += 1;
                                                    let note = json!({ "jsonrpc": "2.0", "method": "notifications/progress", "params": { "progressToken": token, "progress": beat, "message": "still working" } });
                                                    if out.send(note).is_err() {
                                                        return;
                                                    }
                                                }
                                            }
                                        }
                                        let _ = out.send(json!({ "jsonrpc": "2.0", "id": id, "result": { "content": [{ "type": "text", "text": "beats done" }] } }));
                                    });
                                    continue;
                                }
                                Some("tools/call") if message["params"]["name"] == "fail" => json!({ "jsonrpc": "2.0", "id": id, "result": { "content": [{ "type": "text", "text": "70% Core" }], "isError": true } }),
                                Some("tools/call") => json!({ "jsonrpc": "2.0", "id": id, "result": { "content": [{ "type": "text", "text": message["params"]["arguments"]["word"] }] } }),
                                _ if id.is_null() => continue,
                                _ => json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601 } }),
                            };
                            let _ = out.send(reply);
                        }
                        Some(message) = outgoing.recv() => {
                            write.write_all(&pill_proto::json_line::line(&message)?).await?;
                        }
                    }
                }
                Ok(())
            })
        }

        fn sessions(&self) -> &Sessions {
            &self.sessions
        }
    }

    async fn listening(fake: Arc<Fake>) -> String {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let at = listener.local_addr().unwrap();
        tokio::spawn(async move {
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                tokio::spawn(serve(fake.clone(), stream));
            }
        });
        format!("http://{at}")
    }

    fn client() -> reqwest::Client {
        reqwest::Client::builder().no_proxy().build().unwrap()
    }

    fn post(client: &reqwest::Client, url: &str, key: Option<&str>, session: Option<&str>, body: Value) -> reqwest::RequestBuilder {
        let mut request = client.post(url).header("content-type", "application/json").header("accept", "application/json, text/event-stream").body(body.to_string());
        if let Some(key) = key {
            request = request.bearer_auth(key);
        }
        if let Some(session) = session {
            request = request.header(SESSION_HEADER, session);
        }
        request
    }

    /// The messages of an event stream's body.
    fn events(body: &str) -> Vec<Value> {
        body.lines().filter_map(|line| line.strip_prefix("data: ")).map(|data| serde_json::from_str(data).unwrap()).collect()
    }

    async fn initialize(client: &reqwest::Client, url: &str) -> String {
        let said = post(client, url, Some(KEY), None, json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize", "params": { "protocolVersion": "2025-06-18" } })).send().await.unwrap();
        assert_eq!(said.status(), 200);
        let id = said.headers().get(SESSION_HEADER).expect("a session id").to_str().unwrap().to_owned();
        let body = said.text().await.unwrap();
        assert_eq!(events(&body)[0]["result"]["serverInfo"]["name"], "pill", "{body}");
        id
    }

    #[tokio::test]
    async fn a_harness_lists_and_calls_a_threads_tools_over_http_with_its_key_and_no_helper_process() {
        let fake = Fake::new();
        let base = listening(fake.clone()).await;
        let url = format!("{base}{PILL_PATH}");
        let client = client();

        // No key, a wrong key, a web page: refused before any session.
        let refused = post(&client, &url, None, None, json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize" })).send().await.unwrap();
        assert_eq!(refused.status(), 401);
        assert_eq!(refused.headers().get("www-authenticate").unwrap(), "Bearer");
        let refused = post(&client, &url, Some("tk_not_a_threads"), None, json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize" })).send().await.unwrap();
        assert_eq!(refused.status(), 401);
        let refused = post(&client, &url, Some(KEY), None, json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize" })).header("origin", "https://evil.example").send().await.unwrap();
        assert_eq!(refused.status(), 403);
        let refused = post(&client, &format!("{base}/elsewhere"), Some(KEY), None, json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize" })).send().await.unwrap();
        assert_eq!(refused.status(), 404);
        // Anything but `initialize` needs a session first.
        let refused = post(&client, &url, Some(KEY), None, json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" })).send().await.unwrap();
        assert_eq!(refused.status(), 400);
        assert!(fake.sessions.is_empty() && fake.served.load(Ordering::SeqCst) == 0);

        let session = initialize(&client, &url).await;
        // A notice is taken and not answered.
        let noticed = post(&client, &url, Some(KEY), Some(&session), json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).send().await.unwrap();
        assert_eq!(noticed.status(), 202);
        // The list and a call, as JSON where the harness takes only JSON.
        let listed: Value = client
            .post(&url)
            .bearer_auth(KEY)
            .header(SESSION_HEADER, &session)
            .header("accept", "application/json")
            .body(json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }).to_string())
            .send()
            .await
            .unwrap()
            .json_text()
            .await;
        assert_eq!(listed, json!({ "jsonrpc": "2.0", "id": 1, "result": { "tools": [{ "name": "say_back" }] } }));
        let called = post(&client, &url, Some(KEY), Some(&session), json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": { "name": "say_back", "arguments": { "word": "hello" } } }))
            .send()
            .await
            .unwrap();
        assert_eq!(called.headers().get("content-type").unwrap(), "text/event-stream");
        assert_eq!(events(&called.text().await.unwrap()), [json!({ "jsonrpc": "2.0", "id": 2, "result": { "content": [{ "type": "text", "text": "hello" }] } })]);
        // A batch is answered as one, in order.
        let batch: Value = client
            .post(&url)
            .bearer_auth(KEY)
            .header(SESSION_HEADER, &session)
            .body(json!([{ "jsonrpc": "2.0", "id": 3, "method": "tools/list" }, { "jsonrpc": "2.0", "id": "four", "method": "ping" }]).to_string())
            .send()
            .await
            .unwrap()
            .json_text()
            .await;
        assert_eq!(batch[0]["id"], 3);
        assert_eq!(batch[1]["id"], "four");

        // One server per session, and it is the node's own task: no process.
        assert_eq!((fake.served.load(Ordering::SeqCst), fake.sessions.len()), (1, 1));

        // A session is the key's thread's alone: another key never reaches it.
        let other = post(&client, &url, Some("tk_not_a_threads"), Some(&session), json!({ "jsonrpc": "2.0", "id": 5, "method": "tools/list" })).send().await.unwrap();
        assert_eq!(other.status(), 401);
        // Nor does the same key on the other server's path.
        let cua = post(&client, &format!("{base}{CUA_PATH}"), Some(KEY), Some(&session), json!({ "jsonrpc": "2.0", "id": 5, "method": "tools/list" })).send().await.unwrap();
        assert_eq!(cua.status(), 404);

        // Ended: the session is gone, and a request naming it is told so.
        let ended = client.delete(&url).bearer_auth(KEY).header(SESSION_HEADER, &session).send().await.unwrap();
        assert_eq!(ended.status(), 200);
        assert!(fake.sessions.is_empty());
        let gone = post(&client, &url, Some(KEY), Some(&session), json!({ "jsonrpc": "2.0", "id": 6, "method": "tools/list" })).send().await.unwrap();
        assert_eq!(gone.status(), 404);
    }

    /// A session opened for the harness that reads a failed call's text as a
    /// format string has it escaped, as JSON and as an event stream; what a
    /// call that did not fail says, and any other session's errors, go out as
    /// they are. What a session is opened for is what it stays.
    #[tokio::test]
    async fn a_failed_calls_percents_are_escaped_for_a_session_opened_for_antigravity_alone() {
        let fake = Fake::new();
        let url = format!("{}{PILL_PATH}", listening(fake.clone()).await);
        let client = client();
        for (harness, failed) in [(Some("antigravity"), "70%% Core"), (Some("codex"), "70% Core"), (None, "70% Core")] {
            let mut opening = post(&client, &url, Some(KEY), None, json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize" }));
            if let Some(harness) = harness {
                opening = opening.header(HARNESS_HEADER, harness);
            }
            let opened = opening.send().await.unwrap();
            let session = opened.headers().get(SESSION_HEADER).expect("a session id").to_str().unwrap().to_owned();
            for (call, said) in [(json!({ "name": "fail" }), failed), (json!({ "name": "say_back", "arguments": { "word": "5% isError" } }), "5% isError")] {
                let body = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": call });
                let streamed = post(&client, &url, Some(KEY), Some(&session), body.clone()).send().await.unwrap().text().await.unwrap();
                assert_eq!(events(&streamed)[0]["result"]["content"][0]["text"], said, "{harness:?}, as events");
            }
            let batch = client.post(&url).bearer_auth(KEY).header(SESSION_HEADER, &session).header("accept", "application/json");
            let batch: Value = batch.body(json!([{ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": { "name": "fail" } }]).to_string()).send().await.unwrap().json_text().await;
            assert_eq!(batch[0]["result"]["content"][0]["text"], failed, "{harness:?}, as JSON");
        }
    }

    #[tokio::test]
    async fn computer_use_is_its_own_session_at_its_own_path() {
        let fake = Fake::new();
        let base = listening(fake.clone()).await;
        let client = client();
        let said = post(&client, &format!("{base}{CUA_PATH}"), Some(KEY), None, json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize" })).send().await.unwrap();
        assert_eq!(said.status(), 200);
        assert!(said.headers().contains_key(SESSION_HEADER));
        assert_eq!(events(&said.text().await.unwrap())[0]["result"]["serverInfo"]["name"], "pill_cua");
    }

    #[tokio::test]
    async fn notices_reach_the_sessions_stream_and_a_long_call_is_kept_alive_until_it_answers() {
        let fake = Fake::new();
        let base = listening(fake.clone()).await;
        let url = format!("{base}{PILL_PATH}");
        let client = client();
        let session = initialize(&client, &url).await;

        let mut stream = client.get(&url).bearer_auth(KEY).header(SESSION_HEADER, &session).header("accept", "text/event-stream").send().await.unwrap();
        assert_eq!(stream.status(), 200);
        let changed = post(&client, &url, Some(KEY), Some(&session), json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "change" } })).send().await.unwrap();
        assert_eq!(events(&changed.text().await.unwrap())[0]["id"], 1);
        let mut seen = String::new();
        while !seen.contains("list_changed") {
            let chunk = tokio::time::timeout(Duration::from_secs(5), stream.chunk()).await.expect("a notice in time").unwrap().expect("the stream stays open");
            seen.push_str(&String::from_utf8_lossy(&chunk));
        }
        assert_eq!(events(&seen), [json!({ "jsonrpc": "2.0", "method": "notifications/tools/list_changed" })]);

        // A call still running holds its session open: never reaped.
        let held = fake.only_session();
        let slow = tokio::spawn(post(&client, &url, Some(KEY), Some(&session), json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": { "name": "slow" } })).send());
        // The stream and the slow call both open.
        until("the slow call, waiting", || held.open.load(Ordering::SeqCst) == 2 && held.waiting_locked().len() == 1).await;
        assert_eq!(fake.sessions.reap(Duration::ZERO), 0, "a session with a request open is kept");
        fake.release.send_replace(true);
        let answered = slow.await.unwrap().unwrap().text().await.unwrap();
        assert_eq!(events(&answered)[0]["result"]["content"][0]["text"], "slow done");
        drop(stream);
        // Nothing open and idle: reaped, and its server ends.
        until("nothing open", || held.open.load(Ordering::SeqCst) == 0).await;
        assert_eq!(fake.sessions.reap(Duration::ZERO), 1);
        assert!(fake.sessions.is_empty());
        fake.servers_ended(1).await;
    }

    /// A stream its harness stopped reading holds at most [`NOTICES_MOST`]
    /// notices: the rest are dropped, never queued without end.
    #[tokio::test]
    async fn a_stream_not_read_holds_at_most_its_room_of_notices() {
        let fake = Fake::new();
        let base = listening(fake.clone()).await;
        initialize(&client(), &format!("{base}{PILL_PATH}")).await;
        let session = fake.only_session();
        let notices = session.listen().expect("a live session takes a stream");
        for _ in 0..NOTICES_MOST * 4 {
            session.route(json!({ "jsonrpc": "2.0", "method": "notifications/tools/list_changed" }));
        }
        assert_eq!(notices.len(), NOTICES_MOST);
    }

    /// A thread's sessions all end at once when it is gone, open or not,
    /// and a thread the node still has keeps its own.
    #[tokio::test]
    async fn a_forgotten_threads_sessions_end_with_it() {
        let fake = Fake::new();
        let base = listening(fake.clone()).await;
        let url = format!("{base}{PILL_PATH}");
        let client = client();
        initialize(&client, &url).await;
        let session = initialize(&client, &url).await;
        let stream = client.get(&url).bearer_auth(KEY).header(SESSION_HEADER, &session).header("accept", "text/event-stream").send().await.unwrap();
        assert_eq!(stream.status(), 200);
        let thread = fake.thread.clone();
        assert_eq!(fake.sessions.threads(), 1);
        assert_eq!(fake.sessions.reap_orphans(|_| true), 0, "a thread the node has keeps its sessions");
        assert_eq!(fake.sessions.len(), 2);
        assert_eq!(fake.sessions.reap_orphans(|of| *of != thread), 2, "both end, the one with a stream open too");
        assert!(fake.sessions.is_empty());
        assert_eq!(fake.sessions.threads(), 0);
        fake.servers_ended(2).await;
        assert_eq!(fake.sessions.reap_orphans(|of| *of != thread), 0, "nothing left of it");
    }

    /// HC-M1 Step 4 (P2-1): the sweep's real look at the store
    /// ([`crate::tools::reap_forgotten`], [`crate::store::Store::thread_exists`]):
    /// a thread the node still has keeps its sessions, its stream open too;
    /// once [`crate::store::Store::forget_thread`] lets it go, they all end.
    #[tokio::test]
    async fn the_sweep_ends_the_sessions_of_a_thread_the_store_forgot() {
        let dir = std::env::temp_dir().join(format!("pill-node-http-forgotten-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = crate::store::Store::open(&dir.join("node.sqlite3")).unwrap();
        let fake = Fake::new();
        store
            .add_thread(&crate::store::ThreadRow {
                thread: fake.thread.clone(),
                chat: "chat-forgotten".into(),
                title: String::new(),
                harness: "claude-code".into(),
                model: None,
                folder: dir.to_string_lossy().into_owned(),
                parent: None,
                token: None,
                merge: String::new(),
                quiet_after_ms: None,
                created_at: 1,
                ask_before: Default::default(),
                effort: None,
                run_auth: None,
            })
            .unwrap();
        let base = listening(fake.clone()).await;
        let url = format!("{base}{PILL_PATH}");
        let client = client();
        let quiet = initialize(&client, &url).await;
        let streaming = initialize(&client, &url).await;
        let stream = client.get(&url).bearer_auth(KEY).header(SESSION_HEADER, &streaming).header("accept", "text/event-stream").send().await.unwrap();
        assert_eq!(stream.status(), 200);
        assert_eq!(crate::tools::reap_forgotten(&fake.sessions, &store), 0, "a thread the store has keeps its sessions");
        assert!(fake.sessions.locked().contains_key(&quiet) && fake.sessions.locked().contains_key(&streaming));
        store.forget_thread(&fake.thread).unwrap();
        assert_eq!(crate::tools::reap_forgotten(&fake.sessions, &store), 2, "forgotten: both end, the one with its stream open too");
        assert!(fake.sessions.is_empty());
        fake.servers_ended(2).await;
        drop((stream, store));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A harness that exits sends no `DELETE` (Claude Code's does not): a
    /// session whose stream was open and dropped, nothing open since, ends
    /// once [`STREAM_GONE`] passes, long before [`IDLE`]. One that never
    /// held a stream waits out [`IDLE`], and one whose stream is open is
    /// never reaped.
    #[tokio::test]
    async fn a_session_whose_stream_dropped_ends_long_before_idle() {
        let fake = Fake::new();
        let base = listening(fake.clone()).await;
        let url = format!("{base}{PILL_PATH}");
        let client = client();
        let streamed = initialize(&client, &url).await;
        let quiet = initialize(&client, &url).await;
        let held = initialize(&client, &url).await;
        let stream = client.get(&url).bearer_auth(KEY).header(SESSION_HEADER, &streamed).header("accept", "text/event-stream").send().await.unwrap();
        assert_eq!(stream.status(), 200);
        let open = client.get(&url).bearer_auth(KEY).header(SESSION_HEADER, &held).header("accept", "text/event-stream").send().await.unwrap();
        assert_eq!(open.status(), 200);
        let session = |id: &str| fake.sessions.locked().get(id).cloned().expect("the session");
        until("both streams open", || session(&streamed).open.load(Ordering::SeqCst) == 1 && session(&held).open.load(Ordering::SeqCst) == 1).await;
        drop(stream); // its harness exits
        until("the dropped stream let go", || session(&streamed).open.load(Ordering::SeqCst) == 0).await;
        assert_eq!(fake.sessions.reap(IDLE), 0, "not yet: a stream dropped a moment ago may be opened again");
        let past = Instant::now() - STREAM_GONE - Duration::from_secs(1);
        for id in [&streamed, &quiet, &held] {
            *session(id).last.lock().unwrap() = past;
        }
        // M1: a stream gone is told apart from a session left idle.
        assert_eq!(Reaped::why(&session(&streamed), IDLE), Some(Reaped::StreamGone));
        assert_eq!(Reaped::why(&session(&quiet), IDLE), None);
        assert_eq!(Reaped::why(&session(&quiet), STREAM_GONE), Some(Reaped::Idle));
        assert_eq!(Reaped::why(&session(&held), Duration::ZERO), None, "a stream open is never reaped");
        assert_eq!(fake.sessions.reap(IDLE), 1, "the one whose stream dropped ends");
        assert!(fake.sessions.locked().get(&streamed).is_none());
        assert!(fake.sessions.locked().contains_key(&quiet), "one that never streamed waits out IDLE");
        assert!(fake.sessions.locked().contains_key(&held), "one with its stream open is kept");
        fake.servers_ended(1).await;
        drop(open);
    }

    /// Review 1 P1: ending a session shuts its pipe, so its server reads its
    /// end and stops (with every call it waits on), on DELETE and on a reap
    /// alike; and its router stops with it.
    #[tokio::test]
    async fn a_session_ended_by_delete_or_reap_ends_its_server() {
        let fake = Fake::new();
        let base = listening(fake.clone()).await;
        let url = format!("{base}{PILL_PATH}");
        let client = client();

        let first = initialize(&client, &url).await;
        let held = fake.only_session();
        assert_eq!(fake.ended.load(Ordering::SeqCst), 0);
        assert_eq!(client.delete(&url).bearer_auth(KEY).header(SESSION_HEADER, &first).send().await.unwrap().status(), 200);
        fake.servers_ended(1).await;
        until("the router, stopped", || held.router.lock().unwrap().is_none()).await;

        let _second = initialize(&client, &url).await;
        let held = fake.only_session();
        until("nothing open", || held.open.load(Ordering::SeqCst) == 0).await;
        assert_eq!(fake.sessions.reap(Duration::ZERO), 1);
        fake.servers_ended(2).await;
        assert!(held.ended() && held.waiting_locked().is_empty());
    }

    /// HC-2A: a thread's processes ended ([`Sessions::end_thread`]): every
    /// session it opened before the end began, with either server, ends
    /// with its calls and its stream of notices, though no `DELETE` came.
    /// One it opened since (a process started after) stays, and so does
    /// every other thread's.
    #[tokio::test]
    async fn ending_a_threads_processes_ends_the_sessions_it_opened_before_and_no_other() {
        let fake = Fake::new();
        let base = listening(fake.clone()).await;
        let (pill, cua) = (format!("{base}{PILL_PATH}"), format!("{base}{CUA_PATH}"));
        let client = client();
        let open = |url: String, key: &'static str| {
            let client = client.clone();
            async move {
                let said = post(&client, &url, Some(key), None, json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {} })).send().await.unwrap();
                assert_eq!(said.status(), 200);
                said.headers().get(SESSION_HEADER).unwrap().to_str().unwrap().to_owned()
            }
        };
        let listed = |url: String, key: &'static str, session: String| {
            let client = client.clone();
            async move { post(&client, &url, Some(key), Some(&session), json!({ "jsonrpc": "2.0", "id": 9, "method": "tools/list" })).send().await.unwrap().status() }
        };
        let mine = initialize(&client, &pill).await;
        let mine_cua = open(cua.clone(), KEY).await;
        let theirs = open(pill.clone(), OTHER_KEY).await;
        // A call under way and a stream of notices, on the session to end.
        let slow = post(&client, &pill, Some(KEY), Some(&mine), json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "slow" } })).send().await.unwrap();
        let notices = client.get(&pill).bearer_auth(KEY).header(SESSION_HEADER, &mine).header("accept", "text/event-stream").send().await.unwrap();
        assert_eq!(notices.status(), 200);

        let since = Instant::now();
        tokio::time::sleep(Duration::from_millis(5)).await;
        let after = initialize(&client, &pill).await;
        assert_eq!(fake.sessions.of_thread(&fake.thread), 3);
        assert_eq!(fake.sessions.end_thread(&fake.thread, since), 2);
        fake.servers_ended(2).await;
        assert_eq!(fake.sessions.of_thread(&fake.thread), 1);
        assert_eq!(fake.sessions.end_thread(&fake.thread, since), 0, "nothing left of what came before");

        let said = tokio::time::timeout(Duration::from_secs(5), slow.text()).await.expect("the call's response ends").unwrap();
        assert!(said.contains("the tool session ended"), "{said}");
        tokio::time::timeout(Duration::from_secs(5), notices.text()).await.expect("the stream of notices ends").unwrap();
        assert_eq!(listed(pill.clone(), KEY, mine).await, 404);
        assert_eq!(listed(cua.clone(), KEY, mine_cua).await, 404);
        assert_eq!(listed(pill.clone(), KEY, after).await, 200, "a session opened since stays");
        assert_eq!(listed(pill.clone(), OTHER_KEY, theirs).await, 200, "another thread's stays");
    }

    /// A key revoked ends every session it opened, with either server, and
    /// no session another key opened.
    #[tokio::test]
    async fn a_revoked_key_ends_the_sessions_it_opened_and_no_other() {
        let fake = Fake::new();
        let base = listening(fake.clone()).await;
        let (pill, cua) = (format!("{base}{PILL_PATH}"), format!("{base}{CUA_PATH}"));
        let client = client();
        let open = async |url: &str, key: &str| {
            let said = post(&client, url, Some(key), None, json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {} })).send().await.unwrap();
            said.headers().get(SESSION_HEADER).unwrap().to_str().unwrap().to_owned()
        };
        let (mine, _cua, theirs) = (open(&pill, KEY).await, open(&cua, KEY).await, open(&pill, OTHER_KEY).await);
        let slow = post(&client, &pill, Some(KEY), Some(&mine), json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "slow" } })).send().await.unwrap();

        assert_eq!(fake.sessions.end_key(KEY), 2);
        fake.servers_ended(2).await;
        assert_eq!((fake.sessions.of_thread(&fake.thread), fake.sessions.of_thread(&fake.other)), (0, 1));
        let said = tokio::time::timeout(Duration::from_secs(5), slow.text()).await.expect("the call's response ends").unwrap();
        assert!(said.contains("the tool session ended"), "{said}");
        let status = async |key: &str, session: &str| post(&client, &pill, Some(key), Some(session), json!({ "jsonrpc": "2.0", "id": 9, "method": "tools/list" })).send().await.unwrap().status();
        assert_eq!(status(KEY, &mine).await, 404);
        assert_eq!(status(OTHER_KEY, &theirs).await, 200);
    }

    /// Review 2 P2: a request that comes as its session ends (a DELETE, a
    /// reap or an eviction just after the request found it) is refused or
    /// answered, never left waiting on a router that is gone.
    #[tokio::test]
    async fn a_request_sent_as_its_session_ends_is_refused_not_left_waiting() {
        let fake = Fake::new();
        let session = Session::start(fake.as_ref(), fake.thread.clone(), KEY, Server::Pill, false);
        session.end(); // DELETE / reap / eviction, just after a POST's get()
        if let Ok((asked, _)) = session.send(&[json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" })], false).await {
            let Asked { id, answered, .. } = asked.into_iter().next().unwrap();
            tokio::time::timeout(Duration::from_secs(2), next_answer(id, answered)).await.expect("answered or refused, never left waiting");
        }
        assert!(session.waiting_locked().is_empty());
        fake.servers_ended(1).await;
    }

    /// Review 2 P2: a stream of notices asked for as its session ends is
    /// refused at once (404 over HTTP), never left open on an ended one.
    #[tokio::test]
    async fn a_stream_asked_of_an_ended_session_is_refused() {
        let fake = Fake::new();
        let session = Session::start(fake.as_ref(), fake.thread.clone(), KEY, Server::Pill, false);
        assert!(session.listen().is_some(), "a live session takes a stream");
        session.end();
        assert!(session.listen().is_none(), "an ended one never does");
        assert!(session.notices_locked().is_none());
        let refused = listen(session.clone());
        assert_eq!(refused.status(), StatusCode::NOT_FOUND);
        assert_eq!(session.open.load(Ordering::SeqCst), 0, "nothing holds it open");
        fake.servers_ended(1).await;
    }

    /// Review 1 P2-2: a request the harness cancels is no longer waited
    /// for: its response ends with no answer at once, its session can be
    /// reaped again, and the other requests of its batch are answered.
    #[tokio::test]
    async fn a_cancelled_request_ends_its_response_with_no_answer() {
        let fake = Fake::new();
        let base = listening(fake.clone()).await;
        let url = format!("{base}{PILL_PATH}");
        let client = client();
        let session = initialize(&client, &url).await;
        let held = fake.only_session();

        // A batch: one slow call, one that answers.
        let batch = tokio::spawn(
            post(&client, &url, Some(KEY), Some(&session), json!([
                { "jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": { "name": "slow" } },
                { "jsonrpc": "2.0", "id": 8, "method": "tools/call", "params": { "name": "say_back", "arguments": { "word": "kept" } } },
            ]))
            .send(),
        );
        until("the slow call, waiting", || held.waiting_locked().contains_key("7")).await;
        let cancelled = post(&client, &url, Some(KEY), Some(&session), json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": 7, "reason": "Esc" } })).send().await.unwrap();
        assert_eq!(cancelled.status(), 202);
        // The stream ends long before any keepalive, with the other answer
        // alone: none for the cancelled call.
        let said = tokio::time::timeout(Duration::from_secs(5), async { batch.await.unwrap().unwrap().text().await.unwrap() }).await.expect("the stream ends");
        let said = events(&said);
        assert_eq!(said.len(), 1, "{said:?}");
        assert_eq!((said[0]["id"].clone(), said[0]["result"]["content"][0]["text"].clone()), (json!(8), json!("kept")));
        until("nothing open", || held.open.load(Ordering::SeqCst) == 0).await;
        assert!(held.waiting_locked().is_empty());
        // A late answer from the server for it goes nowhere.
        fake.release.send_replace(true);
        assert_eq!(fake.sessions.reap(Duration::ZERO), 1, "nothing holds the session open");
        // A single request cancelled, answered as JSON: nothing to answer.
        let session = initialize(&client, &url).await;
        let held = fake.only_session();
        fake.release.send_replace(false);
        let one = tokio::spawn(
            client
                .post(&url)
                .bearer_auth(KEY)
                .header(SESSION_HEADER, &session)
                .header("accept", "application/json")
                .body(json!({ "jsonrpc": "2.0", "id": "s", "method": "tools/call", "params": { "name": "slow" } }).to_string())
                .send(),
        );
        until("the slow call, waiting", || held.waiting_locked().contains_key("\"s\"")).await;
        post(&client, &url, Some(KEY), Some(&session), json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": "s" } })).send().await.unwrap();
        let one = tokio::time::timeout(Duration::from_secs(5), one).await.expect("answered at once").unwrap().unwrap();
        assert_eq!(one.status(), 202);
    }

    /// The cancels a server read, by the request each names.
    fn cancels_seen(fake: &Fake) -> Vec<Value> {
        fake.seen.lock().unwrap().iter().filter(|m| m["method"] == "notifications/cancelled").map(|m| m["params"]["requestId"].clone()).collect()
    }

    /// #30691 §B: a harness hanging up on one of the hub's MCP servers
    /// before its answer has the request cancelled there and then: mid
    /// `initialize`, its session goes too (a later request is told 404);
    /// mid call, the session stays.
    #[tokio::test]
    async fn a_harness_hanging_up_cancels_its_request_and_an_unanswered_opening_ends_its_session() {
        let fake = Fake::new();
        let base = listening(fake.clone()).await;
        let path = format!("{HUB_MCP_PREFIX}mcp_01ARZ3NDEKTSV4RRFFQ69G5F01");
        let url = format!("{base}{path}");
        let client = client();
        let held_opening = json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize", "params": { "hold": true } }).to_string();
        for events in [true, false] {
            let session = if events {
                // Its stream's head names the session; its harness hangs up
                // before the answer.
                let said = client.post(&url).bearer_auth(KEY).header("accept", "application/json, text/event-stream").body(held_opening.clone()).send().await.unwrap();
                let session = said.headers().get(SESSION_HEADER).unwrap().to_str().unwrap().to_owned();
                until("its opening sent", || fake.seen.lock().unwrap().iter().any(|m| m["method"] == "initialize")).await;
                drop(said);
                Some(session)
            } else {
                // As JSON, nothing is said before the answer: the harness's
                // connection closes under it.
                let at = base.trim_start_matches("http://").to_owned();
                let mut stream = tokio::net::TcpStream::connect(&at).await.unwrap();
                let head = format!("POST {path} HTTP/1.1\r\nhost: {at}\r\nauthorization: Bearer {KEY}\r\naccept: application/json\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n", held_opening.len());
                stream.write_all(head.as_bytes()).await.unwrap();
                stream.write_all(held_opening.as_bytes()).await.unwrap();
                until("its opening sent", || fake.seen.lock().unwrap().iter().filter(|m| m["method"] == "initialize").count() == 2).await;
                drop(stream);
                None
            };
            until("the opening cancelled", || cancels_seen(&fake).len() == if events { 1 } else { 2 }).await;
            assert_eq!(cancels_seen(&fake).last(), Some(&json!(0)));
            until("its session gone", || fake.sessions.is_empty()).await;
            fake.servers_ended(if events { 1 } else { 2 }).await;
            if let Some(session) = session {
                let gone = post(&client, &url, Some(KEY), Some(&session), json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" })).send().await.unwrap();
                assert_eq!(gone.status(), 404);
            }
        }

        // Mid call: the call is cancelled, the session goes on.
        let said = post(&client, &url, Some(KEY), None, json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {} })).send().await.unwrap();
        let session = said.headers().get(SESSION_HEADER).unwrap().to_str().unwrap().to_owned();
        assert_eq!(events(&said.text().await.unwrap())[0]["result"]["serverInfo"]["name"], "pill_cua");
        let held = fake.only_session();
        let slow = post(&client, &url, Some(KEY), Some(&session), json!({ "jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": { "name": "slow" } })).send().await.unwrap();
        until("the slow call, waiting", || held.waiting_locked().contains_key("7")).await;
        drop(slow);
        until("the call cancelled", || cancels_seen(&fake).contains(&json!(7))).await;
        assert!(!held.ended(), "the session stays");
        let listed = post(&client, &url, Some(KEY), Some(&session), json!({ "jsonrpc": "2.0", "id": 8, "method": "tools/list" })).send().await.unwrap();
        assert_eq!(listed.status(), 200);
        assert_eq!(events(&listed.text().await.unwrap())[0]["id"], 8);

        // Answered in full: nothing is cancelled.
        let before = cancels_seen(&fake).len();
        let called = post(&client, &url, Some(KEY), Some(&session), json!({ "jsonrpc": "2.0", "id": 9, "method": "tools/call", "params": { "name": "say_back", "arguments": { "word": "x" } } })).send().await.unwrap();
        assert_eq!(events(&called.text().await.unwrap())[0]["id"], 9);
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(cancels_seen(&fake).len(), before);
    }

    /// #30691 §B: an `initialize` answered with an error ends the session
    /// it opened at once, as an event stream and as JSON.
    #[tokio::test]
    async fn an_opening_answered_with_an_error_ends_its_session_at_once() {
        let fake = Fake::new();
        let base = listening(fake.clone()).await;
        let client = client();
        for (n, url) in [format!("{base}{PILL_PATH}"), format!("{base}{HUB_MCP_PREFIX}mcp_01ARZ3NDEKTSV4RRFFQ69G5F01")].into_iter().enumerate() {
            for accept in ["application/json, text/event-stream", "application/json"] {
                let said = client.post(&url).bearer_auth(KEY).header("accept", accept).body(json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize", "params": { "refuse": true } }).to_string()).send().await.unwrap();
                let session = said.headers().get(SESSION_HEADER).unwrap().to_str().unwrap().to_owned();
                let body = said.text().await.unwrap();
                assert!(body.contains("refused"), "{body}");
                until("its session gone", || fake.sessions.is_empty()).await;
                let gone = post(&client, &url, Some(KEY), Some(&session), json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" })).send().await.unwrap();
                assert_eq!(gone.status(), 404, "{url} {accept}");
            }
            fake.servers_ended(2 * (n + 1)).await;
        }
        // Answered with a result: kept.
        let session = initialize(&client, &format!("{base}{PILL_PATH}")).await;
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(fake.sessions.len(), 1);
        let listed = post(&client, &format!("{base}{PILL_PATH}"), Some(KEY), Some(&session), json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" })).send().await.unwrap();
        assert_eq!(listed.status(), 200);
    }

    /// #31026 M10: a batch whose `initialize` shares its id with an earlier
    /// request is refused that `initialize`, and the other request's answer
    /// never keeps the session it opened.
    #[tokio::test]
    async fn an_opening_refused_for_its_id_never_keeps_its_session() {
        let fake = Fake::new();
        let base = listening(fake.clone()).await;
        let url = format!("{base}{PILL_PATH}");
        let client = client();
        let said = client
            .post(&url)
            .bearer_auth(KEY)
            .header("accept", "application/json")
            .body(json!([{ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }, { "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }]).to_string())
            .send()
            .await
            .unwrap();
        let session = said.headers().get(SESSION_HEADER).unwrap().to_str().unwrap().to_owned();
        let body = said.text().await.unwrap();
        assert!(body.contains("already waiting"), "{body}");
        until("its session gone", || fake.sessions.is_empty()).await;
        let gone = post(&client, &url, Some(KEY), Some(&session), json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" })).send().await.unwrap();
        assert_eq!(gone.status(), 404);
    }

    /// The messages of the whole events in `seen` so far: up to its last
    /// blank line, so an event a chunk cut in two is read once it is whole.
    fn whole_events(seen: &str) -> Vec<Value> {
        seen.rfind("\n\n").map_or_else(Vec::new, |end| events(&seen[..end + 2]))
    }

    /// Review 1 N2 (#27439): a request whose id is already waiting is
    /// refused, and letting its response go (as JSON or as an event stream)
    /// never forgets the first one's waiter: the first still has its answer.
    #[tokio::test]
    async fn a_request_refused_for_a_waiting_id_never_costs_the_first_its_answer() {
        let fake = Fake::new();
        let base = listening(fake.clone()).await;
        let url = format!("{base}{PILL_PATH}");
        let client = client();
        let session = initialize(&client, &url).await;
        let held = fake.only_session();
        let slow = json!({ "jsonrpc": "2.0", "id": 5, "method": "tools/call", "params": { "name": "slow" } });
        let first = tokio::spawn(post(&client, &url, Some(KEY), Some(&session), slow.clone()).send());
        until("the slow call, waiting", || held.waiting_locked().contains_key("5")).await;
        until("only the slow call open", || held.open.load(Ordering::SeqCst) == 1).await;

        // The same id again, answered as JSON: refused at once.
        let as_json = client.post(&url).bearer_auth(KEY).header(SESSION_HEADER, &session).header("accept", "application/json").body(slow.to_string()).send().await.unwrap();
        assert_eq!(as_json.status(), 200);
        let refused = as_json.json_text().await;
        assert_eq!((refused["id"].clone(), refused["error"]["code"].clone()), (json!(5), json!(-32600)), "{refused}");
        // And on an event stream: refused at once, its stream ended.
        let as_events = post(&client, &url, Some(KEY), Some(&session), slow.clone()).send().await.unwrap();
        let said = events(&tokio::time::timeout(Duration::from_secs(5), as_events.text()).await.expect("the stream ends").unwrap());
        assert_eq!(said.len(), 1, "{said:?}");
        assert_eq!((said[0]["id"].clone(), said[0]["error"]["code"].clone()), (json!(5), json!(-32600)), "{said:?}");

        // Both let go; the first still waits under its id.
        until("only the slow call open", || held.open.load(Ordering::SeqCst) == 1).await;
        assert!(held.waiting_locked().contains_key("5"), "the first request's waiter was forgotten");
        fake.release.send_replace(true);
        let first = tokio::time::timeout(Duration::from_secs(5), async { first.await.unwrap().unwrap().text().await.unwrap() }).await.expect("the first is answered");
        let said = events(&first);
        assert_eq!(said.len(), 1, "{said:?}");
        assert_eq!((said[0]["id"].clone(), said[0]["result"]["content"][0]["text"].clone()), (json!(5), json!("slow done")), "{said:?}");
        until("nothing open", || held.open.load(Ordering::SeqCst) == 0).await;
        assert!(held.waiting_locked().is_empty());
    }

    /// Two calls side by side on one session: the later one is answered while
    /// the earlier still waits, and each has its own answer under its own id.
    #[tokio::test]
    async fn a_call_is_answered_while_an_earlier_one_of_its_session_waits_and_each_has_its_own() {
        let fake = Fake::new();
        let base = listening(fake.clone()).await;
        let url = format!("{base}{PILL_PATH}");
        let client = client();
        let session = initialize(&client, &url).await;
        let held = fake.only_session();
        let slow = json!({ "jsonrpc": "2.0", "id": 5, "method": "tools/call", "params": { "name": "slow" } });
        let first = tokio::spawn(post(&client, &url, Some(KEY), Some(&session), slow).send());
        until("the slow call, waiting", || held.waiting_locked().contains_key("5")).await;

        let quick = json!({ "jsonrpc": "2.0", "id": 6, "method": "tools/call", "params": { "name": "say_back", "arguments": { "word": "quick" } } });
        let second = tokio::time::timeout(Duration::from_secs(5), async { post(&client, &url, Some(KEY), Some(&session), quick).send().await.unwrap().text().await.unwrap() }).await.expect("answered while the first waits");
        let said = events(&second);
        assert_eq!(said.len(), 1, "{said:?}");
        assert_eq!((said[0]["id"].clone(), said[0]["result"]["content"][0]["text"].clone()), (json!(6), json!("quick")), "{said:?}");
        assert!(held.waiting_locked().contains_key("5"), "the slow call no longer waits");

        fake.release.send_replace(true);
        let first = tokio::time::timeout(Duration::from_secs(5), async { first.await.unwrap().unwrap().text().await.unwrap() }).await.expect("the first is answered");
        let said = events(&first);
        assert_eq!(said.len(), 1, "{said:?}");
        assert_eq!((said[0]["id"].clone(), said[0]["result"]["content"][0]["text"].clone()), (json!(5), json!("slow done")), "{said:?}");
        assert_eq!(fake.served.load(Ordering::SeqCst), 1, "both on one session");
        until("nothing open", || held.open.load(Ordering::SeqCst) == 0).await;
        assert!(held.waiting_locked().is_empty());
    }

    /// Review 1 Minor 1 (#27581): an id used again once its first request
    /// was answered, while that request's response is still open (a batch
    /// waiting on its other calls), is the new request's: letting the first
    /// response go never forgets the new waiter, which keeps its answer.
    #[tokio::test]
    async fn an_id_used_again_after_its_answer_keeps_its_waiter_when_the_first_response_goes() {
        let fake = Fake::new();
        let session = Session::start(fake.as_ref(), fake.thread.clone(), KEY, Server::Pill, false);
        let (first, _) = session.send(&[json!({ "jsonrpc": "2.0", "id": 5, "method": "tools/list" })], false).await.unwrap();
        let first_open = Open::new(session.clone(), Asked::waiting(&first));
        let Asked { id, answered, .. } = first.into_iter().next().unwrap();
        let said = tokio::time::timeout(Duration::from_secs(5), next_answer(id, answered)).await.unwrap().expect("answered");
        assert_eq!(said["result"]["tools"][0]["name"], "say_back", "{said}");
        assert!(session.waiting_locked().is_empty(), "the answered request no longer waits");

        // The same id, now free, for a slow call.
        let (second, _) = session.send(&[json!({ "jsonrpc": "2.0", "id": 5, "method": "tools/call", "params": { "name": "slow" } })], false).await.unwrap();
        assert_eq!(second.len(), 1);
        assert!(second[0].number.is_some(), "the free id is taken, not refused");
        let second_open = Open::new(session.clone(), Asked::waiting(&second));
        assert!(session.waiting_locked().contains_key("5"));

        // The first response goes: the second's waiter stays.
        drop(first_open);
        assert!(session.waiting_locked().contains_key("5"), "the first response forgot the second request's waiter");
        fake.release.send_replace(true);
        let Asked { id, answered, .. } = second.into_iter().next().unwrap();
        let said = tokio::time::timeout(Duration::from_secs(5), next_answer(id, answered)).await.unwrap().expect("answered");
        assert_eq!((said["id"].clone(), said["result"]["content"][0]["text"].clone()), (json!(5), json!("slow done")), "{said}");
        drop(second_open);
        assert!(session.waiting_locked().is_empty());
        assert_eq!(session.open.load(Ordering::SeqCst), 0);
        session.end();
    }

    /// Review 1 Minor 2 (#27581): a request refused for a waiting id, on an
    /// event stream with the first request's own progress token (a retry),
    /// follows nothing: the first request keeps its progress on its stream,
    /// in order with none lost, before and after the refused stream ends.
    #[tokio::test]
    async fn a_refused_request_never_takes_the_first_ones_progress() {
        let fake = Fake::new();
        let base = listening(fake.clone()).await;
        let url = format!("{base}{PILL_PATH}");
        let client = client();
        let session = initialize(&client, &url).await;
        let held = fake.only_session();
        let call = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "beats", "_meta": { "progressToken": "t" } } });
        let mut first = post(&client, &url, Some(KEY), Some(&session), call.clone()).send().await.unwrap();
        let mut seen = String::new();
        read_until(&mut first, &mut seen, |messages| !progress_of(messages).is_empty()).await;
        let followed = held.following_locked().get("\"t\"").map(|(number, _)| *number).expect("the first call's token, followed");

        // The same request again, on its own stream: refused, with nothing
        // of the first's progress, and its token stays the first's.
        let again = post(&client, &url, Some(KEY), Some(&session), call.clone()).send().await.unwrap();
        let said = events(&tokio::time::timeout(Duration::from_secs(5), again.text()).await.expect("the stream ends").unwrap());
        assert_eq!(said.len(), 1, "only its refusal: {said:?}");
        assert_eq!((said[0]["id"].clone(), said[0]["error"]["code"].clone()), (json!(1), json!(-32600)), "{said:?}");
        until("only the first call open", || held.open.load(Ordering::SeqCst) == 1).await;
        assert_eq!(held.following_locked().get("\"t\"").map(|(number, _)| *number), Some(followed), "the refused request took or dropped the first one's token");

        // The first keeps its progress, then its answer.
        let before = progress_of(&whole_events(&seen)).len();
        read_until(&mut first, &mut seen, |messages| progress_of(messages).len() >= before + 3).await;
        fake.release.send_replace(true);
        let rest = tokio::time::timeout(Duration::from_secs(5), first.text()).await.expect("the stream ends").unwrap();
        seen.push_str(&rest);
        let said = events(&seen);
        let (answer, progress) = said.split_last().expect("something said");
        assert_eq!((answer["id"].clone(), answer["result"]["content"][0]["text"].clone()), (json!(1), json!("beats done")), "{said:?}");
        for (n, note) in progress.iter().enumerate() {
            assert_eq!(note["method"], "notifications/progress", "{said:?}");
            assert_eq!(note["params"]["progress"], json!(n as u64 + 1), "in order, none lost: {said:?}");
        }
        until("its progress no longer followed", || held.following_locked().is_empty()).await;
    }

    /// Review 1 m1 (#27439): an event a chunk cut in two, even inside its
    /// `data:` line, is never parsed until it is whole.
    #[test]
    fn whole_events_reads_only_events_that_are_whole() {
        let one = "event: message\ndata: {\"id\":1}\n\n";
        let two = "event: message\ndata: {\"id\":2,\"result\":{}}\n\n";
        let body = format!("{one}: still working\n\n{two}");
        for cut in 0..=body.len() {
            let said = whole_events(&body[..cut]);
            let whole = if cut >= body.len() { 2 } else { usize::from(cut >= one.len()) };
            assert_eq!(said.len(), whole, "cut at {cut}: {said:?}");
        }
        assert_eq!(whole_events(&body), [json!({ "id": 1 }), json!({ "id": 2, "result": {} })]);
    }

    /// Reads `stream` until `enough` holds of its whole messages so far, or
    /// fails after 5 s, all it read kept in `seen`.
    async fn read_until(stream: &mut reqwest::Response, seen: &mut String, enough: impl Fn(&[Value]) -> bool) {
        while !enough(&whole_events(seen)) {
            let chunk = tokio::time::timeout(Duration::from_secs(5), stream.chunk()).await.expect("more in time").unwrap().expect("the stream stays open");
            seen.push_str(&String::from_utf8_lossy(&chunk));
        }
    }

    fn progress_of(messages: &[Value]) -> Vec<Value> {
        messages.iter().filter(|message| message["method"] == "notifications/progress").cloned().collect()
    }

    /// #27303: a call asked on an event stream with a progress token has
    /// the server's progress on that very stream, numbered in order, before
    /// its answer, with no stream of notices open; nothing of it is left in
    /// the session after.
    #[tokio::test]
    async fn a_calls_progress_rides_its_own_event_stream_before_its_answer() {
        for token in [json!("tok-a"), json!(17)] {
            let fake = Fake::new();
            let base = listening(fake.clone()).await;
            let url = format!("{base}{PILL_PATH}");
            let client = client();
            let session = initialize(&client, &url).await;
            let held = fake.only_session();
            let mut called = post(&client, &url, Some(KEY), Some(&session), json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "beats", "_meta": { "progressToken": token } } }))
                .send()
                .await
                .unwrap();
            assert_eq!(called.headers().get("content-type").unwrap(), "text/event-stream");
            assert!(held.notices_locked().is_none(), "no stream of notices open");
            assert_eq!(held.following_locked().keys().cloned().collect::<Vec<_>>(), [token.to_string()]);
            let mut seen = String::new();
            read_until(&mut called, &mut seen, |messages| progress_of(messages).len() >= 2).await;
            fake.release.send_replace(true);
            let rest = tokio::time::timeout(Duration::from_secs(5), called.text()).await.expect("the stream ends").unwrap();
            seen.push_str(&rest);
            let said = events(&seen);
            let (answer, progress) = said.split_last().expect("something said");
            assert_eq!((answer["id"].clone(), answer["result"]["content"][0]["text"].clone()), (json!(1), json!("beats done")));
            assert!(progress.len() >= 2, "{said:?}");
            for (n, note) in progress.iter().enumerate() {
                assert_eq!(note["method"], "notifications/progress", "{said:?}");
                assert_eq!(note["params"]["progressToken"], token);
                assert_eq!(note["params"]["progress"], json!(n as u64 + 1), "in order, none lost: {said:?}");
            }
            until("its progress no longer followed", || held.following_locked().is_empty()).await;
        }
    }

    /// #27303: a call asked with a progress token, answered as JSON, has its
    /// progress on the session's stream of notices, as before; its answer
    /// comes as JSON.
    #[tokio::test]
    async fn a_json_calls_progress_goes_to_the_stream_of_notices() {
        let fake = Fake::new();
        let base = listening(fake.clone()).await;
        let url = format!("{base}{PILL_PATH}");
        let client = client();
        let session = initialize(&client, &url).await;
        let held = fake.only_session();
        let mut notices = client.get(&url).bearer_auth(KEY).header(SESSION_HEADER, &session).header("accept", "text/event-stream").send().await.unwrap();
        assert_eq!(notices.status(), 200);
        let called = tokio::spawn(
            client
                .post(&url)
                .bearer_auth(KEY)
                .header(SESSION_HEADER, &session)
                .header("accept", "application/json")
                .body(json!({ "jsonrpc": "2.0", "id": "j", "method": "tools/call", "params": { "name": "beats", "_meta": { "progressToken": "tok-j" } } }).to_string())
                .send(),
        );
        let mut seen = String::new();
        read_until(&mut notices, &mut seen, |messages| progress_of(messages).len() >= 2).await;
        assert!(held.following_locked().is_empty(), "a JSON request follows nothing");
        let progress = progress_of(&events(&seen));
        assert!(progress.iter().all(|note| note["params"]["progressToken"] == "tok-j"), "{progress:?}");
        fake.release.send_replace(true);
        let answered = tokio::time::timeout(Duration::from_secs(5), called).await.expect("answered").unwrap().unwrap();
        assert_eq!(answered.headers().get("content-type").unwrap(), "application/json");
        let answered = answered.json_text().await;
        assert_eq!((answered["id"].clone(), answered["result"]["content"][0]["text"].clone()), (json!("j"), json!("beats done")));
    }

    /// #27303: however a followed request ends (cancelled, its harness hung
    /// up, its session ended), the session follows its token no more, and
    /// progress under it after goes to the stream of notices.
    #[tokio::test]
    async fn a_followed_request_leaves_nothing_behind_however_it_ends() {
        let fake = Fake::new();
        let base = listening(fake.clone()).await;
        let url = format!("{base}{PILL_PATH}");
        let client = client();
        let session = initialize(&client, &url).await;
        let held = fake.only_session();
        let call = |id: Value, token: &str| post(&client, &url, Some(KEY), Some(&session), json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": { "name": "beats", "_meta": { "progressToken": token } } })).send();

        // Cancelled: its stream ends with no answer, and its token is let go.
        let mut cancelled = call(json!(1), "c").await.unwrap();
        let mut seen = String::new();
        read_until(&mut cancelled, &mut seen, |messages| !progress_of(messages).is_empty()).await;
        post(&client, &url, Some(KEY), Some(&session), json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": 1 } })).send().await.unwrap();
        let rest = tokio::time::timeout(Duration::from_secs(5), cancelled.text()).await.expect("the stream ends").unwrap();
        seen.push_str(&rest);
        assert!(events(&seen).iter().all(|message| message.get("id").is_none()), "no answer for a cancelled call");
        until("the cancelled call's token let go", || held.following_locked().is_empty()).await;

        // Hung up: the next frame finds no harness, and its token is let go.
        let mut hung = call(json!(2), "h").await.unwrap();
        let mut seen = String::new();
        read_until(&mut hung, &mut seen, |messages| !progress_of(messages).is_empty()).await;
        assert!(held.following_locked().contains_key("\"h\""));
        drop(hung);
        until("the hung-up call's token let go", || !held.following_locked().contains_key("\"h\"")).await;
        until("nothing open", || held.open.load(Ordering::SeqCst) == 0).await;

        // Progress under a token nobody follows goes to the stream of
        // notices, as any notice does.
        let mut notices = client.get(&url).bearer_auth(KEY).header(SESSION_HEADER, &session).header("accept", "text/event-stream").send().await.unwrap();
        held.route(json!({ "jsonrpc": "2.0", "method": "notifications/progress", "params": { "progressToken": "h", "progress": 99 } }));
        let mut seen = String::new();
        read_until(&mut notices, &mut seen, |messages| progress_of(messages).iter().any(|note| note["params"]["progress"] == 99)).await;
        drop(notices);

        // Its session ended: everything it followed goes with it.
        let _open = call(json!(3), "e").await.unwrap();
        until("followed", || held.following_locked().contains_key("\"e\"")).await;
        let ended = client.delete(&url).bearer_auth(KEY).header(SESSION_HEADER, &session).send().await.unwrap();
        assert_eq!(ended.status(), 200);
        assert!(held.following_locked().is_empty());
    }

    /// Review 1 P2-3: a connection that never finishes its request's headers
    /// is dropped once their time is up, with no key shown.
    #[tokio::test]
    async fn a_connection_that_never_finishes_its_headers_is_dropped() {
        use tokio::io::AsyncReadExt;
        let fake = Fake::new();
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let at = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let _ = serve_within(fake, stream, Duration::from_millis(300)).await;
        });
        let mut slow = tokio::net::TcpStream::connect(at).await.unwrap();
        slow.write_all(b"POST /mcp HTTP/1.1\r\nHost: x\r\n").await.unwrap();
        let began = Instant::now();
        let mut rest = Vec::new();
        let read = tokio::time::timeout(Duration::from_secs(5), slow.read_to_end(&mut rest)).await;
        assert!(read.is_ok(), "the connection was never dropped");
        assert!(began.elapsed() < Duration::from_secs(3), "{:?}", began.elapsed());
        // And the shipped server holds it no longer than a relay's key wait.
        assert_eq!(super::super::KEY_WAIT, Duration::from_secs(15));
    }

    /// Review 1 P2-4: one thread at its own limit of sessions never keeps
    /// another from opening one; it has its longest idle session ended for
    /// a new one, and is refused only while every one of its own is busy.
    #[tokio::test]
    async fn one_thread_at_its_limit_never_keeps_another_from_a_session() {
        let fake = Fake::new();
        let base = listening(fake.clone()).await;
        let url = format!("{base}{PILL_PATH}");
        let client = client();
        let hello = |key: &'static str| post(&client, &url, Some(key), None, json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize" })).send();
        // The thread's own sessions, every one busy (a stream open on each).
        let mut streams = Vec::new();
        for _ in 0..SESSIONS_PER_THREAD {
            let said = hello(KEY).await.unwrap();
            assert_eq!(said.status(), 200);
            let id = said.headers().get(SESSION_HEADER).unwrap().to_str().unwrap().to_owned();
            streams.push(client.get(&url).bearer_auth(KEY).header(SESSION_HEADER, &id).header("accept", "text/event-stream").send().await.unwrap());
        }
        until("every session busy", || fake.sessions.locked().values().all(|session| session.open.load(Ordering::SeqCst) == 1)).await;
        assert_eq!(hello(KEY).await.unwrap().status(), 429, "all its own busy: refused");
        // Another thread still opens its own.
        let other = hello(OTHER_KEY).await.unwrap();
        assert_eq!(other.status(), 200);
        assert_eq!(fake.sessions.len(), SESSIONS_PER_THREAD + 1);
        // One of the thread's own goes idle: it is ended for the new one.
        drop(streams.pop());
        until("one idle", || fake.sessions.locked().values().any(|session| session.thread == fake.thread && session.open.load(Ordering::SeqCst) == 0)).await;
        assert_eq!(hello(KEY).await.unwrap().status(), 200);
        let mine = fake.sessions.locked().values().filter(|session| session.thread == fake.thread).count();
        assert_eq!(mine, SESSIONS_PER_THREAD, "never more than its limit");
        fake.servers_ended(1).await;
    }

    #[tokio::test]
    async fn a_session_whose_server_ended_answers_its_waiting_requests_and_is_reaped() {
        struct Ends(Sessions);
        impl Backend for Ends {
            fn thread_of(&self, _key: &str) -> Option<ThreadId> {
                Some("thr_01M9ECNYV31QHP2887N7N10837".parse().unwrap())
            }
            fn serve(&self, _: ThreadId, _: &str, _: Server, read: SessionRead, _write: SessionWrite) -> BoxFuture<'static, anyhow::Result<()>> {
                // Reads one line, then ends without answering it.
                Box::pin(async move {
                    let _ = read.lines().next_line().await;
                    Ok(())
                })
            }
            fn sessions(&self) -> &Sessions {
                &self.0
            }
        }
        let backend = Arc::new(Ends(Sessions::default()));
        let session = Session::start(backend.as_ref(), backend.thread_of("").unwrap(), "", Server::Pill, false);
        let (asked, _) = session.send(&[json!({ "jsonrpc": "2.0", "id": 9, "method": "tools/list" })], false).await.unwrap();
        let Asked { id, answered, .. } = asked.into_iter().next().unwrap();
        let said = tokio::time::timeout(Duration::from_secs(5), next_answer(id, answered)).await.unwrap().expect("an answer, not a cancel");
        assert_eq!(said["error"]["code"], -32603, "{said}");
        until("the session, over", || session.ended()).await;
        backend.0.locked().insert("s".into(), session);
        assert_eq!(backend.0.reap(IDLE), 1, "a session whose server ended is reaped at once");
    }

    trait JsonText {
        async fn json_text(self) -> Value;
    }

    impl JsonText for reqwest::Response {
        async fn json_text(self) -> Value {
            serde_json::from_str(&self.text().await.unwrap()).unwrap()
        }
    }
}
