//! The hub's MCP servers as a thread's harness reaches them
//! (`architecture/centralized-skills-and-mcp`, Slice 3).
//!
//! A turn is given the servers it may use (`StartTurn.mcp_servers`), by id
//! and name alone ([`McpProxy::set_turn`]). Each is offered to its harness
//! as a tool server of the node's own: the `pill-node tools` relay
//! (`PILL_TOOLS_SERVER=mcp:<id>`), Streamable HTTP on the node's loopback
//! port (`/mcp/hub/<id>`), or, from an Isolated VM's guest, its egress
//! proxy (`/mcp/<id>`): never an address, a command or a secret.
//!
//! Each harness session is one [`McpProxy::session`]: every message the
//! harness sends goes to the server's host as it is, and what comes back
//! (answers, and the server's own messages) to the harness. A server
//! hosted on this very node (`local`) is reached in this process
//! (`crate::mcp_host`); any other through the hub ([`McpProxyReq`]), which
//! checks every message against the thread's access. Whether a server is
//! the thread's to use is looked up again for every message: one taken
//! away (a later turn not given it, or the hub closing it for the thread
//! when its access changed, [`McpProxyClose`] with no session) is refused
//! from the next message on ([`MCP_ACCESS_DENIED`]). A server's session
//! that its host no longer holds ([`MCP_SESSION_GONE`]: idle, its server
//! changed) is opened again with the harness's own `initialize` and
//! `notifications/initialized`, once however many messages found it gone
//! (a generation of the opening, under one lock), and each message sent
//! once more. The session ending (the harness went) ends it on its host.
//!
//! A harness's line is at most [`MCP_PROXY_REPLY_MOST`] bytes; what goes
//! back to it waits in a bounded queue, a server's own messages dropped
//! when it is full.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use pill_proto::wire::{HubFrame, NodeFrame};
use pill_proto::{
    mcp_request_id, mcp_rpc_error, McpProxyCancel, McpProxyClose, McpProxyReply, McpProxyReq, McpProxyServerNotice, McpServerId, ResolvedMcpServer, ThreadId, MCP_ACCESS_DENIED, MCP_BUSY, MCP_HOST_OFFLINE,
    mcp_proxy_wait_ms, MCP_PROXY_PER_HOST_MOST, MCP_PROXY_REPLY_MOST, MCP_SESSION_GONE,
};
use serde_json::Value;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::{mpsc, oneshot};

use crate::mcp_host::{HeldCall, Key, McpHost, Notices};

/// What a harness is told of a server not given to its thread's turn.
pub const NOT_GIVEN: &str = "this MCP server is not given to this thread's turn";
/// What a harness is told when the hub cannot be reached. It begins with
/// [`zeron_proto::MCP_INIT_HUB_UNREACHABLE`], the words the engine reads to
/// tell the hub's absence from the server's own failure (spec #35512): it
/// never cools the server down for it.
pub const NO_HUB: &str = "the hub cannot be reached now, or does not carry MCP servers: try again shortly";
/// What a harness is told when the hub did not answer in time.
pub const NO_ANSWER: &str = "this MCP server took too long to answer";
/// What a harness is told of a server hosted here while this machine
/// answers as many of the hub's messages as it may.
const MACHINE_BUSY: &str = "this MCP server's machine is busy: try again shortly";
/// What a harness is told when a server's host answered with nothing.
const GAVE_NO_ANSWER: &str = "this MCP server gave no answer";
/// What a harness is told of a server whose session its host let go: before
/// it was ever opened, where it could not be opened again, and otherwise.
const NEVER_OPENED: &str = "this MCP server's session ended and was never opened: start it again";
const NOT_REOPENED: &str = "this MCP server's session ended and could not be opened again";
const SESSION_ENDED: &str = "this MCP server's session ended";
/// What a harness is told of a line past [`MCP_PROXY_REPLY_MOST`].
pub const LINE_TOO_LONG: &str = "this message is larger than an MCP server is passed (8 MiB)";
/// How long past a call's own time a caller waits for the hub's answer.
const CALL_GRACE: Duration = Duration::from_secs(10);
/// How long a message sent through the hub is waited for: its own time
/// ([`mcp_proxy_wait_ms`]: an `initialize` handshake far shorter than a
/// call, so a server stuck starting is told apart well inside a harness's
/// own watchdogs) and [`CALL_GRACE`].
fn through_hub_wait(message: &Value) -> Duration {
    Duration::from_millis(mcp_proxy_wait_ms(message)) + CALL_GRACE
}

/// What waits to go back to one harness session at most.
pub const OUT_QUEUE: usize = 256;

/// Where a frame for the hub goes: false when it cannot go now.
pub type SendTo = Box<dyn Fn(NodeFrame) -> bool + Send + Sync>;

/// The node's side of the hub's MCP servers: what it hosts, what each
/// thread's turn may use, and the calls it waits on through the hub.
pub struct McpProxy {
    pub host: Arc<McpHost>,
    turns: Mutex<HashMap<ThreadId, Vec<ResolvedMcpServer>>>,
    /// The turns' starts that arrived and have not begun, oldest first, with
    /// what was closed for each since ([`McpProxy::start_arrived`]). Locked
    /// before `turns` where both are.
    starts: Mutex<VecDeque<OnItsWay>>,
    pending: Mutex<HashMap<String, oneshot::Sender<McpProxyReply>>>,
    sinks: Mutex<HashMap<Key, mpsc::Sender<Value>>>,
    send_to: OnceLock<SendTo>,
    hub_speaks: AtomicBool,
    next: AtomicU64,
    /// The hub's messages for servers hosted here being answered now.
    hosting: Arc<tokio::sync::Semaphore>,
    /// Whether a thread may call a server hosted here now
    /// ([`McpProxy::set_live`]).
    live: OnceLock<Live>,
    /// Servers reached through the hub, by name, whose `initialize` the hub
    /// never answered in time ([`NO_ANSWER`]) and that it has not answered
    /// since: kept across [`Self::line_down`], taken at the hub's next
    /// welcome ([`Self::take_timed_out_remote`], #36562 R1-N2), dropped once
    /// the hub is heard from on a live line ([`Self::note_hub_alive`]).
    timed_out_remote: Mutex<HashSet<String>>,
    /// Whether `timed_out_remote` may hold any: read on every frame of the
    /// hub's without its lock ([`Self::note_hub_alive`]).
    any_timed_out_remote: AtomicBool,
}

/// A turn's start between its arrival and its turn: it may wait behind its
/// thread's line, for files it copies, or for the node to put back what its
/// last run left, while a close is taken as it comes.
struct OnItsWay {
    /// The id of its frame.
    id: String,
    thread: ThreadId,
    /// The servers the hub closed for its thread since it arrived.
    closed: HashSet<McpServerId>,
}

/// How many starts on their way are remembered; the oldest go first (one
/// that never comes to its turn is let go as it is answered).
const STARTS_REMEMBERED: usize = 1024;

/// Whether a thread may call a tool now: as the node's own tool server
/// gates its calls (`crate::tools`), its turn running, or its harness
/// holding model work between turns, and no stop of it under way.
pub type Live = Box<dyn Fn(&ThreadId) -> bool + Send + Sync>;

/// What a harness is told of a call of a server hosted here with no turn
/// of its thread running.
pub const TURN_ENDED: &str = "this thread's turn has ended: it can call nothing until its next turn";

/// Whether a message does something a turn must be running for, by its
/// method whatever its id ([`pill_proto::mcp_needs_a_turn`]): the same gate
/// the hub holds calls through it to.
fn needs_a_turn(message: &Value) -> bool {
    pill_proto::mcp_needs_a_turn(message)
}

impl Default for McpProxy {
    fn default() -> Self {
        McpProxy {
            host: McpHost::new(),
            turns: Mutex::default(),
            starts: Mutex::default(),
            pending: Mutex::default(),
            sinks: Mutex::default(),
            send_to: OnceLock::new(),
            hub_speaks: AtomicBool::new(false),
            next: AtomicU64::new(0),
            hosting: Arc::new(tokio::sync::Semaphore::new(MCP_PROXY_PER_HOST_MOST * 2)),
            live: OnceLock::new(),
            timed_out_remote: Mutex::default(),
            any_timed_out_remote: AtomicBool::new(false),
        }
    }
}

/// Why a message got no answer: its JSON-RPC code and words, or its
/// host's session gone.
#[derive(Debug, PartialEq)]
enum Failed {
    Gone,
    Error(i64, String),
}

impl McpProxy {
    /// The servers `thread`'s turn may use, as its turn said, in place of
    /// what its last turn said.
    pub fn set_turn(&self, thread: &ThreadId, servers: Vec<ResolvedMcpServer>) {
        let mut turns = self.turns.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if servers.is_empty() {
            turns.remove(thread);
        } else {
            turns.insert(thread.clone(), servers);
        }
    }

    /// The start `id` of a turn of `thread` arrived: a server the hub closes
    /// for the thread from now on is not given to its turn, which that start
    /// named it to ([`Self::begin_turn`]). The same one sent again while the
    /// first is on its way keeps what was closed since the first.
    pub fn start_arrived(&self, id: &str, thread: &ThreadId) {
        let mut starts = self.starts();
        if starts.iter().any(|start| start.id == id) {
            return;
        }
        if starts.len() >= STARTS_REMEMBERED {
            starts.pop_front();
        }
        starts.push_back(OnItsWay { id: id.to_owned(), thread: thread.clone(), closed: HashSet::new() });
    }

    /// The turn the start `id` names `servers` to begins: [`Self::set_turn`]
    /// with those the hub has not closed since that start arrived, which are
    /// what it is given. A close is either seen here or takes the server
    /// from what is set here, never neither.
    pub fn begin_turn(&self, id: &str, thread: &ThreadId, mut servers: Vec<ResolvedMcpServer>) -> Vec<ResolvedMcpServer> {
        let starts = self.starts();
        if let Some(start) = starts.iter().find(|start| start.id == id) {
            servers.retain(|server| !start.closed.contains(&server.id));
        }
        self.set_turn(thread, servers.clone());
        servers
    }

    /// The start `id` is done with, its turn begun or not.
    pub fn start_over(&self, id: &str) {
        self.starts().retain(|start| start.id != id);
    }

    fn starts(&self) -> std::sync::MutexGuard<'_, VecDeque<OnItsWay>> {
        self.starts.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// `server` is no longer `thread`'s (the hub closed it for the thread):
    /// taken from what its turn was given, so its next message is refused.
    pub fn revoke(&self, thread: &ThreadId, server: &McpServerId) {
        let mut turns = self.turns.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(servers) = turns.get_mut(thread) {
            servers.retain(|given| &given.id != server);
            if servers.is_empty() {
                turns.remove(thread);
            }
        }
    }

    /// Forgets what the last turns of threads `gone` says are gone were
    /// given.
    pub fn forget_gone(&self, gone: impl Fn(&ThreadId) -> bool) {
        self.turns.lock().unwrap_or_else(std::sync::PoisonError::into_inner).retain(|thread, _| !gone(thread));
    }

    /// The servers `thread`'s last turn may use.
    pub fn servers_of(&self, thread: &ThreadId) -> Vec<ResolvedMcpServer> {
        self.turns.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(thread).cloned().unwrap_or_default()
    }

    /// `server` as `thread`'s last turn was given it, if it was.
    pub fn given(&self, thread: &ThreadId, server: &McpServerId) -> Option<ResolvedMcpServer> {
        self.turns.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(thread).and_then(|servers| servers.iter().find(|s| &s.id == server).cloned())
    }

    /// Where frames for the hub go; the first one set stays.
    pub fn send_to(&self, to: SendTo) {
        let _ = self.send_to.set(to);
    }

    /// How a server hosted here is gated: a call of one (anything but the
    /// session's opening, a ping or a list) is refused when `live` says the
    /// thread's turn has ended. One reached through the hub, the hub gates.
    /// The first one set stays.
    pub fn set_live(&self, live: Live) {
        let _ = self.live.set(live);
    }

    /// What the hub said at its welcome of carrying MCP servers.
    pub fn set_hub_speaks(&self, speaks: bool) {
        self.hub_speaks.store(speaks, Ordering::Release);
    }

    fn send(&self, frame: NodeFrame) -> bool {
        self.send_to.get().is_some_and(|to| to(frame))
    }

    /// Whether the hub is reached now and carries MCP servers: said at its
    /// welcome, unsaid when its line drops ([`Self::line_down`]) until the
    /// next welcome says it again.
    pub fn hub_connected(&self) -> bool {
        self.hub_speaks.load(Ordering::Acquire)
    }

    /// The servers reached through the hub whose `initialize` went
    /// unanswered in time ([`NO_ANSWER`]) with no answer of the hub's for
    /// them since, taken: at the hub's welcome, so their cooldowns, which
    /// the engine read as a hang, are cleared once it is back (#36562
    /// R1-N2). A server whose host answered (a refusal too) is never one.
    pub fn take_timed_out_remote(&self) -> Vec<String> {
        let mut kept = self.timed_out_remote.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        self.any_timed_out_remote.store(false, Ordering::Release);
        let mut taken: Vec<String> = std::mem::take(&mut *kept).into_iter().collect();
        taken.sort();
        taken
    }

    /// `server`, reached through the hub, had its `initialize` go unanswered
    /// in time ([`NO_ANSWER`]): kept for the hub's next welcome
    /// ([`Self::take_timed_out_remote`]).
    pub(crate) fn note_timed_out_remote(&self, server: &str) {
        let mut kept = self.timed_out_remote.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        kept.insert(server.to_owned());
        self.any_timed_out_remote.store(true, Ordering::Release);
    }

    /// A frame of the hub's arrived on the live line, after its welcome:
    /// the line is up, so an `initialize` unanswered before now hung on a
    /// line that worked, the server's own doing, not a silent drop. Those
    /// kept are dropped, and only one met by the hub's silence until the
    /// line goes down is taken at the next welcome (#36562 R1-N2). Called
    /// on every frame: nothing kept, it takes no lock.
    pub fn note_hub_alive(&self) {
        if !self.any_timed_out_remote.load(Ordering::Acquire) {
            return;
        }
        let mut kept = self.timed_out_remote.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        kept.clear();
        self.any_timed_out_remote.store(false, Ordering::Release);
    }

    /// The line to the hub dropped: every call waiting on it fails now, and
    /// none reached through the hub is tried until it welcomes the node
    /// again. Servers whose `initialize` went unanswered are kept for the
    /// next welcome ([`Self::take_timed_out_remote`]).
    pub fn line_down(&self) {
        self.hub_speaks.store(false, Ordering::Release);
        self.pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clear();
    }

    /// A frame of the hub's for MCP servers: a host's order (its catalog, a
    /// message for a server it hosts, a cancel, a close, a test), or an
    /// answer or a server's message for a session of this node's. A
    /// catalog is never taken in a sandbox: it hosts none. A close with no
    /// session is every session of the thread with the server, here and as
    /// a caller: the server is no longer the thread's, nor that of a turn of
    /// it whose start is here and has not begun.
    pub fn take(self: &Arc<Self>, frame: HubFrame, in_sandbox: bool) {
        match frame {
            HubFrame::McpHostCatalog(catalog) => {
                if in_sandbox {
                    tracing::warn!("hub: a sandbox hosts no MCP servers; the catalog is passed over");
                    return;
                }
                let servers = catalog.servers.len();
                let ended = self.host.set_catalog(catalog);
                tracing::info!(servers, ended, "the hub's MCP servers hosted here");
            }
            HubFrame::McpProxyReq(req) => {
                let expects = expects_reply(&req.message);
                let Ok(permit) = self.hosting.clone().try_acquire_owned() else {
                    if expects {
                        let busy = mcp_rpc_error(mcp_request_id(&req.message), MCP_BUSY, MACHINE_BUSY);
                        self.send(NodeFrame::McpProxyReply(McpProxyReply { call_id: req.call_id, session_id: req.session_id, message: Some(busy), error: None }));
                    }
                    return;
                };
                // Held before its task is spawned: its cancel, or its
                // session's close, may be the very next frame, taken before
                // that task first runs.
                let key: Key = (req.thread.clone(), req.server.clone(), req.session_id.clone().unwrap_or_default());
                let held = self.host.hold_call(&key, &req.call_id, &req.message);
                let me = self.clone();
                tokio::spawn(async move {
                    let _permit = permit;
                    me.host_req(key, req, held).await;
                });
            }
            HubFrame::McpProxyCancel(cancel) => self.host.cancel(&cancel.call_id),
            HubFrame::McpProxyClose(close) => {
                // Taken away first: an opening the close stops is not made
                // again ([`Self::send_one`]).
                if close.session_id.is_none() {
                    for start in self.starts().iter_mut().filter(|start| start.thread == close.thread) {
                        start.closed.insert(close.server.clone());
                    }
                    self.revoke(&close.thread, &close.server);
                }
                self.host.close(&close.thread, &close.server, close.session_id.as_deref());
            }
            HubFrame::McpTest(test) => {
                let me = self.clone();
                tokio::spawn(async move {
                    let result = me.host.test(test.id, test.server).await;
                    me.send(NodeFrame::McpTestResult(result));
                });
            }
            HubFrame::McpProxyReply(reply) => {
                if let Some(to) = self.pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&reply.call_id) {
                    let _ = to.send(reply);
                }
            }
            HubFrame::McpProxyServerNotice(notice) => {
                let key: Key = (notice.thread, notice.server, notice.session_id.unwrap_or_default());
                if let Some(sink) = self.sinks.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(&key) {
                    let _ = sink.try_send(notice.message);
                }
            }
            _ => {}
        }
    }

    /// A message the hub passed on for a server this node hosts: answered
    /// under the hub's call id when it holds requests (its own to say);
    /// the server's own messages for the session go back through the hub.
    /// `held`: held as it came, for its cancel and its session's close.
    async fn host_req(self: Arc<Self>, key: Key, req: McpProxyReq, held: Option<HeldCall>) {
        let notices: Notices = {
            let me = Arc::downgrade(&self);
            let (thread, server, session_id) = (req.thread.clone(), req.server.clone(), req.session_id.clone());
            Arc::new(move |message| {
                if let Some(me) = me.upgrade() {
                    me.send(NodeFrame::McpProxyServerNotice(McpProxyServerNotice { thread: thread.clone(), server: server.clone(), session_id: session_id.clone(), message }));
                }
            })
        };
        let expects = expects_reply(&req.message);
        let done = self.host.run_call(key, held, req.message, notices).await;
        if !expects {
            return;
        }
        let reply = match done {
            Ok(message) => McpProxyReply { call_id: req.call_id, session_id: req.session_id, message, error: None },
            Err(error) => McpProxyReply { call_id: req.call_id, session_id: req.session_id, message: None, error: Some(error) },
        };
        self.send(NodeFrame::McpProxyReply(reply));
    }

    /// One message of a session to its server, here or through the hub:
    /// its answer (none for a notification or a response), or why not.
    async fn send_one(&self, given: &ResolvedMcpServer, key: &Key, message: Value, notices: &Notices) -> Result<Option<Value>, Failed> {
        let expects = expects_reply(&message);
        if given.local {
            let call = format!("local-{}", self.next.fetch_add(1, Ordering::Relaxed));
            // An Integration's server run in place is never proxied: its
            // opening is given the manifest's safety notes here, as the hub
            // gives every one it proxies (itm_01MABXYEQEFM9C7ABS5ZA7N9M2 M1).
            let notes: &[String] = if pill_proto::is_mcp_init_request(&message) { &given.safety_notes } else { &[] };
            // Held, then looked up once more: a server taken away meanwhile
            // is refused here, or its close finds this held and stops it.
            let held = self.host.hold_call(key, &call, &message);
            if self.given(&key.0, &key.1).is_none() {
                return Err(Failed::Error(MCP_ACCESS_DENIED, NOT_GIVEN.to_owned()));
            }
            return match self.host.run_call(key.clone(), held, message, notices.clone()).await {
                Ok(Some(mut answer)) if !notes.is_empty() => {
                    pill_proto::attach_mcp_initialize_safety_notes(&mut answer, notes);
                    Ok(Some(answer))
                }
                Ok(answer) => Ok(answer),
                Err(why) if why == MCP_SESSION_GONE => Err(Failed::Gone),
                Err(why) => Err(Failed::Error(MCP_HOST_OFFLINE, why)),
            };
        }
        if !self.hub_speaks.load(Ordering::Acquire) {
            return Err(Failed::Error(MCP_HOST_OFFLINE, NO_HUB.to_owned()));
        }
        let is_init = pill_proto::is_mcp_init_request(&message);
        let call_id = format!("mcpc-{}", self.next.fetch_add(1, Ordering::Relaxed) + 1);
        let answer = expects.then(|| {
            let (to, from) = oneshot::channel();
            self.pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(call_id.clone(), to);
            from
        });
        // However this call stops being waited for (an answer, its time, the
        // harness's cancel), it is let go; given up on, the hub is told.
        let mut waiting = Waiting { proxy: self, call_id: call_id.clone(), thread: key.0.clone(), server: key.1.clone(), answered: answer.is_none() };
        let wait = through_hub_wait(&message);
        let req = McpProxyReq { call_id: call_id.clone(), thread: key.0.clone(), server: key.1.clone(), session_id: Some(key.2.clone()), message, expects_reply: expects };
        if !self.send(NodeFrame::McpProxyReq(req)) {
            waiting.answered = true;
            self.pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&call_id);
            return Err(Failed::Error(MCP_HOST_OFFLINE, NO_HUB.to_owned()));
        }
        let Some(answer) = answer else { return Ok(None) };
        let got = tokio::time::timeout(wait, answer).await;
        let reply = match got {
            Ok(Ok(reply)) => {
                waiting.answered = true;
                // The hub answered for it: whatever it says, the line is up.
                self.timed_out_remote.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&given.name);
                reply
            }
            Ok(Err(_)) => {
                waiting.answered = true;
                return Err(Failed::Error(MCP_HOST_OFFLINE, NO_HUB.to_owned()));
            }
            Err(_) => {
                // Its opening unanswered: a hang, or a line that dropped
                // without a word. Told apart at the hub's next welcome.
                if is_init {
                    self.note_timed_out_remote(&given.name);
                }
                return Err(Failed::Error(MCP_HOST_OFFLINE, NO_ANSWER.to_owned()));
            }
        };
        match (reply.message, reply.error) {
            (Some(message), _) => Ok(Some(message)),
            (None, Some(error)) if error == MCP_SESSION_GONE => Err(Failed::Gone),
            (None, error) => Err(Failed::Error(MCP_HOST_OFFLINE, error.unwrap_or_else(|| GAVE_NO_ANSWER.to_owned()))),
        }
    }

    /// One message, and once more after its session was opened again when
    /// its host no longer held it: one opening for however many messages
    /// found it gone at once (the first to take the lock opens it; the
    /// rest see its generation moved on and only send again).
    async fn send_opening(&self, given: &ResolvedMcpServer, key: &Key, message: Value, opening: &Reopen, notices: &Notices) -> Result<Option<Value>, Failed> {
        let generation = opening.generation();
        match self.send_one(given, key, message.clone(), notices).await {
            Err(Failed::Gone) => {}
            done => return done,
        }
        {
            let _one = opening.one.lock().await;
            if opening.generation() == generation {
                let (initialize, initialized) = {
                    let held = opening.held.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    (held.initialize.clone(), held.initialized.clone())
                };
                let Some(initialize) = initialize else {
                    return Err(Failed::Error(MCP_HOST_OFFLINE, NEVER_OPENED.to_owned()));
                };
                match self.send_one(given, key, initialize, notices).await {
                    Ok(Some(answer)) if answer.get("error").is_none() => {}
                    // Closed because it was taken away: said so.
                    Err(Failed::Error(MCP_ACCESS_DENIED, why)) => return Err(Failed::Error(MCP_ACCESS_DENIED, why)),
                    Ok(_) | Err(_) => return Err(Failed::Error(MCP_HOST_OFFLINE, NOT_REOPENED.to_owned())),
                }
                if let Some(initialized) = initialized {
                    let _ = self.send_one(given, key, initialized, notices).await;
                }
                opening.held.lock().unwrap_or_else(std::sync::PoisonError::into_inner).generation += 1;
            }
        }
        match self.send_one(given, key, message, notices).await {
            Err(Failed::Gone) => Err(Failed::Error(MCP_HOST_OFFLINE, SESSION_ENDED.to_owned())),
            done => done,
        }
    }

    /// One harness session with the hub's server `server`, for `thread`: a
    /// JSON-RPC message a line each way over `read` and `write`, until
    /// `read` ends; then its session is ended on its host.
    ///
    /// The loop never waits on its own queue: what it refuses itself (a
    /// line it cannot read, a server not given, a call with no turn) is
    /// written to the harness there and then, and a session's opening runs
    /// as a task while the loop goes on draining what goes back, the next
    /// line held until the opening is answered. The harness going ends it
    /// whatever is in flight: with a line held, its end is still looked for
    /// (its stream peeked, nothing taken), until more of what it sent is
    /// there to read once the opening is answered.
    pub async fn session<R, W>(self: Arc<Self>, thread: ThreadId, server: McpServerId, read: R, write: W) -> anyhow::Result<()>
    where
        R: AsyncBufRead + Unpin,
        W: AsyncWrite + Unpin,
    {
        self.session_checked(thread, server, None, read, write).await
    }

    /// [`Self::session`], each tool call first weighed by `draining` (NH-3):
    /// while it says the slot drains, the call is answered refused, never
    /// sent on, and the session stays open for when the slot is taken up
    /// again.
    pub async fn session_checked<R, W>(self: Arc<Self>, thread: ThreadId, server: McpServerId, draining: Option<crate::tools::DrainingCheck>, mut read: R, mut write: W) -> anyhow::Result<()>
    where
        R: AsyncBufRead + Unpin,
        W: AsyncWrite + Unpin,
    {
        let (out, mut outgoing) = mpsc::channel::<Value>(OUT_QUEUE);
        let session_id = format!("mcps-{}", uuid::Uuid::new_v4().simple());
        let key: Key = (thread.clone(), server.clone(), session_id.clone());
        let notices: Notices = {
            let out = out.clone();
            Arc::new(move |message| {
                // A harness that stops reading loses the server's own
                // messages, never its answers.
                let _ = out.try_send(message);
            })
        };
        self.sinks.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(key.clone(), out.clone());
        let state = SessionState { key: key.clone(), opening: Arc::new(Reopen::default()), notices, out, running: Arc::default(), went_remote: Arc::new(AtomicBool::new(false)) };
        let mut lines = crate::mcp_host::CappedLines::new(MCP_PROXY_REPLY_MOST);
        let mut opening_task: Option<tokio::task::JoinHandle<()>> = None;
        let mut parked: Option<Line> = None;
        // With a line held: more of the harness's stream is already there
        // (its end is no longer looked for until the line is taken).
        let mut ahead = false;
        let result: anyhow::Result<()> = async {
            loop {
                let line = tokio::select! {
                    // One read of `read`: the next line; or, with one held,
                    // a look at whether the harness has gone (an empty
                    // stream), nothing taken from it.
                    got = async {
                        if parked.is_none() {
                            Got::Line(lines.next(&mut read).await)
                        } else {
                            Got::Ended(read.fill_buf().await.map(|ahead| ahead.is_empty()))
                        }
                    }, if parked.is_none() || !ahead => {
                        match got {
                            Got::Ended(ended) => {
                                if ended? {
                                    break;
                                }
                                // More is there to read: read once the
                                // opening is answered, looked at no more.
                                ahead = true;
                                continue;
                            }
                            Got::Line(line) => {
                                let Some(whole) = line? else { break };
                                let line = if whole { Line::Bytes(lines.line().to_vec()) } else { Line::TooLong };
                                if opening_task.is_some() {
                                    // The session's opening is not answered
                                    // yet: this line waits for it.
                                    parked = Some(line);
                                    ahead = false;
                                    continue;
                                }
                                line
                            }
                        }
                    }
                    _ = async {
                        if let Some(task) = opening_task.as_mut() {
                            let _ = task.await;
                        }
                    }, if opening_task.is_some() => {
                        opening_task = None;
                        ahead = false;
                        let Some(line) = parked.take() else { continue };
                        // The stream may have failed since the line was
                        // held, unlooked at with more there to read: the key
                        // that opened it revoked
                        // ([`crate::tools::UntilRevoked`]). The line then
                        // goes nowhere.
                        still_reads(&mut read).await?;
                        line
                    }
                    Some(message) = outgoing.recv() => {
                        write.write_all(&pill_proto::json_line::line(&message)?).await?;
                        write.flush().await?;
                        continue;
                    }
                };
                // Draining (NH-3): each tool call is answered refused, one
                // in a batch too, and what else the line holds goes on.
                let drained = match (&line, draining.as_ref().and_then(|draining| draining())) {
                    (Line::Bytes(bytes), Some(moved_to)) => drained_line(bytes, &moved_to),
                    _ => None,
                };
                let line = match drained {
                    None => line,
                    Some(Drained { refusals, rest }) => {
                        for refused in &refusals {
                            write.write_all(&pill_proto::json_line::line(refused)?).await?;
                        }
                        write.flush().await?;
                        match rest {
                            Some(rest) => Line::Bytes(rest),
                            None => continue,
                        }
                    }
                };
                let taken = self.take_line(&state, line);
                for refusal in &taken.refusals {
                    write.write_all(&pill_proto::json_line::line(refusal)?).await?;
                }
                if !taken.refusals.is_empty() {
                    write.flush().await?;
                }
                opening_task = taken.opening;
            }
            Ok(())
        }
        .await;
        if let Some(task) = opening_task.take() {
            task.abort();
        }
        for (_, task) in state.running.lock().unwrap_or_else(std::sync::PoisonError::into_inner).drain() {
            task.abort();
        }
        self.sinks.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&key);
        // Ended on its host, wherever it went: here, and through the hub.
        self.host.close(&thread, &server, Some(&session_id));
        if state.went_remote.load(Ordering::Acquire) {
            self.send(NodeFrame::McpProxyClose(McpProxyClose { thread, server, session_id: Some(session_id) }));
        }
        result
    }

    /// One line of a harness's session taken: what the loop refuses itself
    /// (to be written to the harness as it is, never queued), and the
    /// session's opening when the line holds one (the next line waits for
    /// it). Anything else goes on in a task of its own.
    fn take_line(self: &Arc<Self>, state: &SessionState, line: Line) -> Taken {
        let refuse = |refusals: Vec<Value>| Taken { refusals, opening: None };
        let bytes = match line {
            Line::TooLong => return refuse(vec![mcp_rpc_error(None, -32600, LINE_TOO_LONG)]),
            Line::Bytes(bytes) => bytes,
        };
        let Ok(text) = String::from_utf8(bytes) else {
            return refuse(vec![mcp_rpc_error(None, -32700, "a line that is not UTF-8")]);
        };
        if text.trim().is_empty() {
            return refuse(Vec::new());
        }
        let Ok(message) = serde_json::from_str::<Value>(&text) else {
            return refuse(vec![mcp_rpc_error(None, -32700, "a line that is not JSON")]);
        };
        let (thread, server) = (&state.key.0, &state.key.1);
        let ids = request_ids(&message);
        // Still the thread's to use, as its last turn and the hub say now,
        // for every message.
        let Some(given) = self.given(thread, server) else {
            return refuse(ids.iter().map(|id| mcp_rpc_error(Some(id), MCP_ACCESS_DENIED, NOT_GIVEN)).collect());
        };
        if !given.local {
            state.went_remote.store(true, Ordering::Release);
        } else if needs_a_turn(&message) && self.live.get().is_some_and(|live| !live(thread)) {
            // Reached here, gated here, as the node's own tools are: no
            // turn of its thread running.
            return refuse(ids.iter().map(|id| mcp_rpc_error(Some(id), MCP_ACCESS_DENIED, TURN_ENDED)).collect());
        }
        state.opening.note(&message);
        if let Some(id) = cancelled(&message)
            && let Some(task) = state.running.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&id)
        {
            task.abort();
        }
        let initialize = is_initialize(&message);
        let task_ids: Vec<String> = ids.iter().map(Value::to_string).collect();
        let (me, key, opening, notices, out, running, task_ids_c) = (self.clone(), state.key.clone(), state.opening.clone(), state.notices.clone(), state.out.clone(), state.running.clone(), task_ids.clone());
        let task = async move {
            let done = me.send_opening(&given, &key, message, &opening, &notices).await;
            match done {
                Ok(Some(answer)) => {
                    let _ = out.send(answer).await;
                }
                Ok(None) => {}
                Err(Failed::Error(code, why)) => {
                    for id in &ids {
                        let _ = out.send(mcp_rpc_error(Some(id), code, &why)).await;
                    }
                }
                Err(Failed::Gone) => {
                    for id in &ids {
                        let _ = out.send(mcp_rpc_error(Some(id), MCP_HOST_OFFLINE, SESSION_ENDED)).await;
                    }
                }
            }
            let mut running = running.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            for id in &task_ids_c {
                running.remove(id);
            }
        };
        if initialize {
            // Its answer opens the session every later message goes to: the
            // next line waits for it, the loop draining meanwhile.
            return Taken { refusals: Vec::new(), opening: Some(tokio::spawn(task)) };
        }
        if task_ids.is_empty() {
            tokio::spawn(task);
        } else {
            // Held while it starts, so the task's own end (which takes the
            // map) always comes after.
            let mut held = state.running.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let handle = tokio::spawn(task).abort_handle();
            for id in task_ids {
                held.insert(id, handle.clone());
            }
        }
        Taken::default()
    }
}

/// Whether `read` has failed by now: looked at once, nothing taken from it
/// and nothing waited for.
async fn still_reads<R: AsyncBufRead + Unpin>(read: &mut R) -> std::io::Result<()> {
    std::future::poll_fn(|cx| match std::pin::Pin::new(&mut *read).poll_fill_buf(cx) {
        std::task::Poll::Ready(Err(err)) => std::task::Poll::Ready(Err(err)),
        _ => std::task::Poll::Ready(Ok(())),
    })
    .await
}

/// What one read of a harness's stream found: a line (none at its end), or,
/// with a line held, whether the stream has ended.
enum Got {
    Line(std::io::Result<Option<bool>>),
    Ended(std::io::Result<bool>),
}

/// A line a harness sent: its bytes, or past the cap.
enum Line {
    Bytes(Vec<u8>),
    TooLong,
}

/// What a line from a draining slot comes to ([`drained_line`]).
#[derive(Debug, PartialEq)]
struct Drained {
    /// The refusal each tool call in it gets, in its order.
    refusals: Vec<serde_json::Value>,
    /// What else it held, still to go on: a batch of the rest. None when
    /// nothing is left.
    rest: Option<Vec<u8>>,
}

/// A line from a slot draining to `moved_to` (NH-3), as the node's own
/// tools take one ([`crate::tools::draining_answer`]): a tool call is
/// answered refused, never sent on, whether alone or in a JSON-RPC batch;
/// anything else in a batch (a handshake, a listing, a notice) goes on.
/// None when nothing in it is refused: the line goes on as it is.
fn drained_line(bytes: &[u8], moved_to: &str) -> Option<Drained> {
    match serde_json::from_slice::<serde_json::Value>(bytes).ok()? {
        serde_json::Value::Array(batch) => {
            let mut refusals = Vec::new();
            let mut rest = Vec::new();
            for message in batch {
                match crate::tools::draining_answer(&message, moved_to) {
                    Some(refused) => refusals.push(refused),
                    None => rest.push(message),
                }
            }
            if refusals.is_empty() {
                return None;
            }
            let rest = (!rest.is_empty()).then(|| serde_json::to_vec(&serde_json::Value::Array(rest))).transpose().ok()?;
            Some(Drained { refusals, rest })
        }
        message => crate::tools::draining_answer(&message, moved_to).map(|refused| Drained { refusals: vec![refused], rest: None }),
    }
}

/// What one line of a session came to ([`McpProxy::take_line`]).
#[derive(Default)]
struct Taken {
    refusals: Vec<Value>,
    opening: Option<tokio::task::JoinHandle<()>>,
}

/// What a harness session's lines share with the tasks they start.
struct SessionState {
    key: Key,
    opening: Arc<Reopen>,
    notices: Notices,
    out: mpsc::Sender<Value>,
    running: Arc<Mutex<HashMap<String, tokio::task::AbortHandle>>>,
    went_remote: Arc<AtomicBool>,
}

/// A call through the hub still waited for: let go however the wait ends,
/// and the hub told when it was given up on before its answer.
struct Waiting<'a> {
    proxy: &'a McpProxy,
    call_id: String,
    thread: ThreadId,
    server: McpServerId,
    answered: bool,
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        if self.answered {
            return;
        }
        self.proxy.pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&self.call_id);
        self.proxy.send(NodeFrame::McpProxyCancel(McpProxyCancel { call_id: self.call_id.clone(), thread: self.thread.clone(), server: self.server.clone() }));
    }
}

/// The harness's own opening of a session, kept to open it again, and how
/// many times it was opened again ([`McpProxy::send_opening`]).
#[derive(Default)]
struct Opening {
    initialize: Option<Value>,
    initialized: Option<Value>,
    generation: u64,
}

/// A session's [`Opening`], and the one lock its reopening takes.
#[derive(Default)]
struct Reopen {
    held: Mutex<Opening>,
    one: tokio::sync::Mutex<()>,
}

impl Reopen {
    fn generation(&self) -> u64 {
        self.held.lock().unwrap_or_else(std::sync::PoisonError::into_inner).generation
    }

    fn note(&self, message: &Value) {
        let mut held = self.held.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match message.get("method").and_then(Value::as_str) {
            Some("initialize") if message.is_object() && mcp_request_id(message).is_some() => held.initialize = Some(message.clone()),
            Some("notifications/initialized") => held.initialized = Some(message.clone()),
            _ => {}
        }
    }
}

fn is_initialize(message: &Value) -> bool {
    let is = |m: &Value| m.get("method").and_then(Value::as_str) == Some("initialize");
    match message {
        Value::Array(items) => items.iter().any(is),
        one => is(one),
    }
}

/// The request a `notifications/cancelled` names, as a key.
fn cancelled(message: &Value) -> Option<String> {
    (message.get("method").and_then(Value::as_str) == Some("notifications/cancelled")).then(|| message.pointer("/params/requestId").map(Value::to_string)).flatten()
}

/// Whether a message waits for an answer: it holds a request.
pub fn expects_reply(message: &Value) -> bool {
    !request_ids(message).is_empty()
}

/// The ids of the requests in a message (one, or a batch's).
fn request_ids(message: &Value) -> Vec<Value> {
    match message {
        Value::Array(items) => items.iter().filter_map(mcp_request_id).cloned().collect(),
        one => mcp_request_id(one).cloned().into_iter().collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pill_proto::McpHostCatalog;
    use serde_json::json;
    use tokio::io::AsyncBufReadExt;

    /// #29511 Part 1: through the hub, an `initialize` is waited for the
    /// handshake time and its grace, any other request the call time.
    #[test]
    fn through_the_hub_an_initialize_is_waited_for_the_handshake_time() {
        let init = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} });
        assert_eq!(through_hub_wait(&init), Duration::from_millis(pill_proto::MCP_PROXY_INIT_TIMEOUT_MS) + CALL_GRACE);
        let call = json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": { "name": "x" } });
        assert_eq!(through_hub_wait(&call), Duration::from_millis(pill_proto::MCP_PROXY_CALL_TIMEOUT_MS) + CALL_GRACE);
        assert!(through_hub_wait(&init) < Duration::from_secs(60), "under the harness's 60s post-cancel stall");
    }

    fn server_id() -> McpServerId {
        McpServerId::parse("mcp_01ARZ3NDEKTSV4RRFFQ69G5F01").unwrap()
    }

    fn thread() -> ThreadId {
        ThreadId::parse("thr_01ARZ3NDEKTSV4RRFFQ69G5F01").unwrap()
    }

    /// Spec #35512 M2: [`NO_HUB`] carries the words the engine reads as the
    /// hub not reached ([`zeron_proto::MCP_INIT_HUB_UNREACHABLE`]), so a
    /// rewording on either side fails here, not silently in the field.
    #[test]
    fn no_hub_says_the_words_the_engine_reads() {
        assert!(NO_HUB.to_ascii_lowercase().contains(zeron_proto::MCP_INIT_HUB_UNREACHABLE), "the engine reads these words: {NO_HUB}");
    }

    /// Every passing failure this proxy words itself opens with words
    /// zeron-proto reads as Pill's own proxy away or busy
    /// ([`zeron_proto::MCP_INIT_PILL_PROXY_SAID`]), so a server that fails to
    /// start on one has its turn run again: a rewording on either side fails
    /// here.
    #[test]
    fn its_passing_failures_say_the_words_that_run_a_turn_again() {
        for said in [NO_HUB, NO_ANSWER, crate::mcp_host::TOO_SLOW, crate::mcp_host::SIGNING_OUT, MACHINE_BUSY, GAVE_NO_ANSWER, NEVER_OPENED, NOT_REOPENED, SESSION_ENDED] {
            let lower = said.to_ascii_lowercase();
            assert!(zeron_proto::MCP_INIT_PILL_PROXY_SAID.iter().any(|passing| lower.starts_with(passing)), "{said}");
            let error = format!("MCP load failed for docs: calling \"initialize\": {said}");
            assert!(zeron_proto::is_transient_mcp_init_error(&error), "{error}");
        }
    }

    /// Spec #35512: the hub is reached once its welcome says it carries
    /// MCP servers, no longer once its line drops, and again at the next
    /// welcome; with its line down, a server reached through it fails its
    /// opening at once with [`NO_HUB`], nothing sent.
    #[tokio::test]
    async fn the_hub_is_not_reached_once_its_line_drops_until_it_welcomes_again() {
        let proxy = Arc::new(McpProxy::default());
        assert!(!proxy.hub_connected(), "never welcomed");
        proxy.set_hub_speaks(true);
        assert!(proxy.hub_connected());
        proxy.line_down();
        assert!(!proxy.hub_connected(), "its line dropped");
        proxy.set_hub_speaks(true);
        assert!(proxy.hub_connected(), "welcomed again");
        proxy.line_down();

        proxy.set_turn(&thread(), vec![ResolvedMcpServer { id: server_id(), name: "docs".into(), local: false, integration: None, safety_notes: Vec::new() }]);
        let sent = Arc::new(Mutex::new(Vec::new()));
        {
            let sent = sent.clone();
            proxy.send_to(Box::new(move |frame| {
                sent.lock().unwrap().push(frame);
                true
            }));
        }
        let (mut harness, node) = tokio::io::duplex(1 << 16);
        let (read, write) = tokio::io::split(node);
        let session = tokio::spawn(proxy.clone().session(thread(), server_id(), tokio::io::BufReader::new(read), write));
        harness.write_all(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{}}\n").await.unwrap();
        let mut lines = tokio::io::BufReader::new(&mut harness).lines();
        let answer: Value = serde_json::from_str(&tokio::time::timeout(Duration::from_secs(10), lines.next_line()).await.expect("answered at once").unwrap().unwrap()).unwrap();
        assert_eq!((answer["id"].clone(), answer["error"]["code"].clone()), (json!(1), json!(MCP_HOST_OFFLINE)), "{answer}");
        assert_eq!(answer["error"]["message"], json!(NO_HUB), "{answer}");
        drop(lines);
        drop(harness);
        session.await.unwrap().unwrap();
        assert!(sent.lock().unwrap().iter().all(|frame| !matches!(frame, NodeFrame::McpProxyReq(_))), "nothing asked of the hub");
        assert!(proxy.pending.lock().unwrap().is_empty());
    }

    /// A close of a thread's server that comes once a turn's start arrived
    /// and before that turn begins holds for that turn, whichever copy of the
    /// start came first; not for a start that came after it, another
    /// thread's, or one of its sessions alone. A start done with is
    /// forgotten, and so are the oldest past [`STARTS_REMEMBERED`].
    #[test]
    fn a_close_that_overtakes_a_turns_start_holds_for_that_turn() {
        let proxy = Arc::new(McpProxy::default());
        let other = ThreadId::parse("thr_01ARZ3NDEKTSV4RRFFQ69G5F02").unwrap();
        let notes = McpServerId::parse("mcp_01ARZ3NDEKTSV4RRFFQ69G5F02").unwrap();
        let named = |id: &McpServerId, name: &str| ResolvedMcpServer { id: id.clone(), name: name.into(), local: true, integration: None, safety_notes: Vec::new() };
        let servers = || vec![named(&server_id(), "docs"), named(&notes, "notes")];
        let close = |session: Option<&str>| proxy.take(HubFrame::McpProxyClose(McpProxyClose { thread: thread(), server: server_id(), session_id: session.map(str::to_owned) }), false);

        // Nothing closed: given what its start names.
        proxy.start_arrived("one", &thread());
        assert_eq!(proxy.begin_turn("one", &thread(), servers()), servers());
        proxy.start_over("one");

        proxy.start_arrived("two", &thread());
        proxy.start_arrived("other", &other);
        close(Some("session-1"));
        assert!(proxy.given(&thread(), &server_id()).is_some(), "one session's end takes nothing away");
        close(None);
        assert!(proxy.given(&thread(), &server_id()).is_none(), "the turn before loses it at once");
        // Sent again meanwhile: the same start.
        proxy.start_arrived("two", &thread());
        proxy.start_arrived("three", &thread());
        assert_eq!(proxy.begin_turn("two", &thread(), servers()), [named(&notes, "notes")]);
        assert!(proxy.given(&thread(), &server_id()).is_none() && proxy.given(&thread(), &notes).is_some());
        assert_eq!(proxy.servers_of(&thread()), [named(&notes, "notes")]);
        proxy.start_over("two");
        assert_eq!(proxy.begin_turn("other", &other, servers()), servers(), "another thread's");
        proxy.start_over("other");
        assert_eq!(proxy.begin_turn("three", &thread(), servers()), servers(), "one that came after the close");
        // Begun, and not done with yet: taken from its turn.
        close(None);
        assert!(proxy.given(&thread(), &server_id()).is_none());
        proxy.start_over("three");
        assert!(proxy.starts().is_empty());

        for n in 0..=STARTS_REMEMBERED {
            proxy.start_arrived(&format!("start-{n}"), &thread());
        }
        let starts = proxy.starts();
        assert_eq!((starts.len(), starts.front().unwrap().id.as_str()), (STARTS_REMEMBERED, "start-1"));
    }

    /// A server not given to the thread's turn is refused here, each
    /// request answered with a JSON-RPC error, nothing sent anywhere.
    #[tokio::test]
    async fn a_server_not_given_to_the_turn_is_refused_at_the_node() {
        let proxy = Arc::new(McpProxy::default());
        let sent = Arc::new(Mutex::new(Vec::new()));
        {
            let sent = sent.clone();
            proxy.send_to(Box::new(move |frame| {
                sent.lock().unwrap().push(frame);
                true
            }));
        }
        let (mut harness, node) = tokio::io::duplex(1 << 16);
        let (read, write) = tokio::io::split(node);
        let session = tokio::spawn(proxy.clone().session(thread(), server_id(), tokio::io::BufReader::new(read), write));
        harness.write_all(b"{\"jsonrpc\":\"2.0\",\"id\":7,\"method\":\"tools/list\"}\n").await.unwrap();
        let mut lines = tokio::io::BufReader::new(&mut harness).lines();
        let answer: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
        assert_eq!((answer["id"].clone(), answer["error"]["code"].clone()), (json!(7), json!(MCP_ACCESS_DENIED)));
        drop(lines);
        drop(harness);
        session.await.unwrap().unwrap();
        assert!(sent.lock().unwrap().is_empty(), "nothing went to the hub");
    }

    /// A server hosted elsewhere is reached through the hub under a call id
    /// of the node's own, its answer passed back as it came, a session its
    /// host lost opened again with the harness's own `initialize`, and the
    /// session closed on its host as the harness goes.
    #[tokio::test]
    async fn a_remote_server_is_reached_through_the_hub_and_its_lost_session_opened_again() {
        let proxy = Arc::new(McpProxy::default());
        proxy.set_hub_speaks(true);
        proxy.set_turn(&thread(), vec![ResolvedMcpServer { id: server_id(), name: "docs".into(), local: false, integration: None, safety_notes: Vec::new() }]);
        let (frames_tx, mut frames) = mpsc::unbounded_channel::<NodeFrame>();
        proxy.send_to(Box::new(move |frame| frames_tx.send(frame).is_ok()));
        // The hub's side: the first `tools/list` finds the session gone.
        let hub = {
            let proxy = proxy.clone();
            tokio::spawn(async move {
                let mut lists = 0;
                let mut seen = Vec::new();
                while let Some(frame) = frames.recv().await {
                    match frame {
                        NodeFrame::McpProxyReq(req) => {
                            seen.push(req.message["method"].as_str().unwrap_or_default().to_owned());
                            if !req.expects_reply {
                                continue;
                            }
                            let id = req.message["id"].clone();
                            let reply = match req.message["method"].as_str() {
                                Some("tools/list") if lists == 0 => {
                                    lists += 1;
                                    McpProxyReply { call_id: req.call_id, session_id: req.session_id, message: None, error: Some(MCP_SESSION_GONE.into()) }
                                }
                                _ => McpProxyReply { call_id: req.call_id, session_id: req.session_id, message: Some(json!({ "jsonrpc": "2.0", "id": id, "result": {} })), error: None },
                            };
                            proxy.take(HubFrame::McpProxyReply(reply), false);
                        }
                        NodeFrame::McpProxyClose(close) => {
                            seen.push(format!("close:{}", close.session_id.is_some()));
                            return seen;
                        }
                        _ => {}
                    }
                }
                seen
            })
        };
        let (mut harness, node) = tokio::io::duplex(1 << 16);
        let (read, write) = tokio::io::split(node);
        let session = tokio::spawn(proxy.clone().session(thread(), server_id(), tokio::io::BufReader::new(read), write));
        let (harness_read, mut harness_write) = tokio::io::split(&mut harness);
        let mut lines = tokio::io::BufReader::new(harness_read).lines();
        harness_write.write_all(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{}}\n").await.unwrap();
        let opened: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
        assert_eq!(opened["id"], 1);
        harness_write.write_all(b"{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n").await.unwrap();
        harness_write.write_all(b"{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/list\"}\n").await.unwrap();
        let listed: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
        assert_eq!((listed["id"].clone(), listed.get("error").is_none()), (json!(2), true), "{listed}");
        drop(lines);
        drop(harness_write);
        drop(harness);
        session.await.unwrap().unwrap();
        let seen = hub.await.unwrap();
        assert_eq!(seen, ["initialize", "notifications/initialized", "tools/list", "initialize", "notifications/initialized", "tools/list", "close:true"]);
        assert!(proxy.pending.lock().unwrap().is_empty());
    }

    /// NH-3, Review 2 P2-7: while the slot that opened a session drains,
    /// each tool call on it is answered refused (`isError`), never sent on,
    /// and the session stays open; taken up again, the same session's calls
    /// reach the server again.
    #[tokio::test]
    async fn a_draining_slots_calls_are_refused_one_by_one_and_served_again_once_it_is_taken_up() {
        let proxy = Arc::new(McpProxy::default());
        proxy.set_hub_speaks(true);
        proxy.set_turn(&thread(), vec![ResolvedMcpServer { id: server_id(), name: "docs".into(), local: false, integration: None, safety_notes: Vec::new() }]);
        let (frames_tx, mut frames) = mpsc::unbounded_channel::<NodeFrame>();
        proxy.send_to(Box::new(move |frame| frames_tx.send(frame).is_ok()));
        let hub = {
            let proxy = proxy.clone();
            tokio::spawn(async move {
                let mut seen = Vec::new();
                while let Some(frame) = frames.recv().await {
                    match frame {
                        NodeFrame::McpProxyReq(req) => {
                            seen.push(req.message["method"].as_str().unwrap_or_default().to_owned());
                            if !req.expects_reply {
                                continue;
                            }
                            let id = req.message["id"].clone();
                            let reply = McpProxyReply { call_id: req.call_id, session_id: req.session_id, message: Some(json!({ "jsonrpc": "2.0", "id": id, "result": { "content": [] } })), error: None };
                            proxy.take(HubFrame::McpProxyReply(reply), false);
                        }
                        NodeFrame::McpProxyClose(_) => return seen,
                        _ => {}
                    }
                }
                seen
            })
        };
        let draining = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let check: crate::tools::DrainingCheck = {
            let draining = draining.clone();
            Arc::new(move || draining.load(std::sync::atomic::Ordering::SeqCst).then(|| "pi".to_owned()))
        };
        let (mut harness, node) = tokio::io::duplex(1 << 16);
        let (read, write) = tokio::io::split(node);
        let session = tokio::spawn(proxy.clone().session_checked(thread(), server_id(), Some(check), tokio::io::BufReader::new(read), write));
        let (harness_read, mut harness_write) = tokio::io::split(&mut harness);
        let mut lines = tokio::io::BufReader::new(harness_read).lines();
        harness_write.write_all(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{}}\n").await.unwrap();
        let _opened: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
        // Left draining: refused, as a tool's own failure, and kept open.
        draining.store(true, std::sync::atomic::Ordering::SeqCst);
        harness_write.write_all(b"{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/call\",\"params\":{\"name\":\"search\"}}\n").await.unwrap();
        let refused: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
        assert_eq!((refused["id"].clone(), refused["result"]["isError"].clone()), (json!(2), json!(true)), "{refused}");
        assert!(refused["result"]["content"][0]["text"].as_str().unwrap().contains("moved to pi"), "{refused}");
        // Taken up again: the same session's call reaches the server.
        draining.store(false, std::sync::atomic::Ordering::SeqCst);
        harness_write.write_all(b"{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"tools/call\",\"params\":{\"name\":\"search\"}}\n").await.unwrap();
        let served: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
        assert_eq!((served["id"].clone(), served["result"].get("isError").is_none()), (json!(3), true), "{served}");
        drop(lines);
        drop(harness_write);
        drop(harness);
        session.await.unwrap().unwrap();
        let seen = hub.await.unwrap();
        assert_eq!(seen.iter().filter(|method| *method == "tools/call").count(), 1, "only the call made after it was taken up went on: {seen:?}");
    }

    /// A line held while the session's opening is unanswered goes nowhere
    /// once the key that opened the connection is revoked, with more of the
    /// harness's stream already there behind it: the session ends instead.
    #[tokio::test]
    async fn a_line_held_for_the_opening_goes_nowhere_once_its_key_is_revoked() {
        let proxy = Arc::new(McpProxy::default());
        proxy.set_hub_speaks(true);
        proxy.set_turn(&thread(), vec![ResolvedMcpServer { id: server_id(), name: "docs".into(), local: false, integration: None, safety_notes: Vec::new() }]);
        let (frames_tx, mut frames) = mpsc::unbounded_channel::<NodeFrame>();
        proxy.send_to(Box::new(move |frame| frames_tx.send(frame).is_ok()));
        let tools = crate::tools::Tools::open().unwrap();
        let (mut harness, node) = tokio::io::duplex(1 << 16);
        let (read, write) = tokio::io::split(node);
        let read = tools.until_revoked("tk_old", tokio::io::BufReader::new(read));
        let session = tokio::spawn(proxy.clone().session(thread(), server_id(), read, write));
        harness.write_all(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{}}\n").await.unwrap();
        let Some(NodeFrame::McpProxyReq(opening)) = frames.recv().await else { panic!("the opening goes on") };
        // One line to be held, and one behind it, both found by the loop
        // before the key goes. The one held is a notice: sent on, nothing
        // would take it back as the session ends, as a call is.
        for line in ["{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n", "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/call\",\"params\":{\"name\":\"search\"}}\n"] {
            harness.write_all(line.as_bytes()).await.unwrap();
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        tools.revoke_key("tk_old");
        let reply = McpProxyReply { call_id: opening.call_id, session_id: opening.session_id, message: Some(json!({ "jsonrpc": "2.0", "id": 1, "result": {} })), error: None };
        proxy.take(HubFrame::McpProxyReply(reply), false);
        let ended = tokio::time::timeout(std::time::Duration::from_secs(5), session).await.expect("the session ends").unwrap();
        assert!(ended.is_err(), "ended for its key");
        // Time for one sent on to go.
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        while let Ok(frame) = frames.try_recv() {
            assert!(!matches!(&frame, NodeFrame::McpProxyReq(_)), "a held line went on: {frame:?}");
        }
    }

    /// NH-3 Review 2b: a JSON-RPC batch from a draining slot is taken apart
    /// as the node's own tools take one: each tool call in it refused, in
    /// its order, and the rest of the batch goes on; a batch with no tool
    /// call, a line that is no JSON, or one call alone are as before.
    #[test]
    fn a_draining_batch_refuses_its_tool_calls_and_sends_the_rest_on() {
        let call = |id: u64| json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": { "name": "search" } });
        let list = json!({ "jsonrpc": "2.0", "id": 9, "method": "tools/list" });
        let notice = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
        let bytes = |v: &Value| serde_json::to_vec(v).unwrap();

        let mixed = drained_line(&bytes(&json!([call(4), list.clone(), call(5), notice.clone()])), "pi").expect("tool calls in it");
        assert_eq!(mixed.refusals.iter().map(|r| r["id"].clone()).collect::<Vec<_>>(), vec![json!(4), json!(5)]);
        assert!(mixed.refusals.iter().all(|r| r["result"]["isError"] == json!(true) && r["result"]["content"][0]["text"].as_str().unwrap().contains("moved to pi")), "{:?}", mixed.refusals);
        let rest: Value = serde_json::from_slice(&mixed.rest.expect("the rest goes on")).unwrap();
        assert_eq!(rest, json!([list.clone(), notice.clone()]), "the rest, still a batch, in order");

        let calls = drained_line(&bytes(&json!([call(6), call(7)])), "pi").expect("tool calls in it");
        assert_eq!((calls.refusals.len(), calls.rest), (2, None), "nothing left to send on");
        let one = drained_line(&bytes(&call(8)), "pi").expect("a call alone");
        assert_eq!((one.refusals[0]["id"].clone(), one.rest), (json!(8), None));

        assert_eq!(drained_line(&bytes(&json!([list.clone(), notice])), "pi"), None, "no tool call: the line goes on as it is");
        assert_eq!(drained_line(&bytes(&list), "pi"), None);
        assert_eq!(drained_line(&bytes(&json!([])), "pi"), None);
        assert_eq!(drained_line(b"not json", "pi"), None, "left for the line's own refusal");
    }

    /// NH-3 Review 2b: a batch of tool calls on a draining session is
    /// answered refused call by call, nothing of it sent on, the session
    /// kept open.
    #[tokio::test]
    async fn a_draining_sessions_batch_of_calls_never_reaches_the_server() {
        let proxy = Arc::new(McpProxy::default());
        proxy.set_hub_speaks(true);
        proxy.set_turn(&thread(), vec![ResolvedMcpServer { id: server_id(), name: "docs".into(), local: false, integration: None, safety_notes: Vec::new() }]);
        let (frames_tx, mut frames) = mpsc::unbounded_channel::<NodeFrame>();
        proxy.send_to(Box::new(move |frame| frames_tx.send(frame).is_ok()));
        let hub = {
            let proxy = proxy.clone();
            tokio::spawn(async move {
                let mut seen = Vec::new();
                while let Some(frame) = frames.recv().await {
                    match frame {
                        NodeFrame::McpProxyReq(req) => {
                            seen.push(req.message.clone());
                            if !req.expects_reply {
                                continue;
                            }
                            let id = req.message["id"].clone();
                            let reply = McpProxyReply { call_id: req.call_id, session_id: req.session_id, message: Some(json!({ "jsonrpc": "2.0", "id": id, "result": {} })), error: None };
                            proxy.take(HubFrame::McpProxyReply(reply), false);
                        }
                        NodeFrame::McpProxyClose(_) => return seen,
                        _ => {}
                    }
                }
                seen
            })
        };
        let check: crate::tools::DrainingCheck = Arc::new(|| Some("pi".to_owned()));
        let (mut harness, node) = tokio::io::duplex(1 << 16);
        let (read, write) = tokio::io::split(node);
        let session = tokio::spawn(proxy.clone().session_checked(thread(), server_id(), Some(check), tokio::io::BufReader::new(read), write));
        let (harness_read, mut harness_write) = tokio::io::split(&mut harness);
        let mut lines = tokio::io::BufReader::new(harness_read).lines();
        harness_write.write_all(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{}}\n").await.unwrap();
        let _opened: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
        harness_write
            .write_all(b"[{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/call\",\"params\":{\"name\":\"search\"}},{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"tools/call\",\"params\":{\"name\":\"write\"}}]\n")
            .await
            .unwrap();
        for id in [2, 3] {
            let refused: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
            assert_eq!((refused["id"].clone(), refused["result"]["isError"].clone()), (json!(id), json!(true)), "{refused}");
        }
        drop(lines);
        drop(harness_write);
        drop(harness);
        session.await.unwrap().unwrap();
        let seen = hub.await.unwrap();
        assert!(!seen.iter().any(|message| message.to_string().contains("tools/call")), "no call of the batch went on: {seen:?}");
    }

    /// #36562 R1-N2: a server reached through the hub whose `initialize`
    /// went unanswered ([`NO_ANSWER`]) is kept, across the line dropping,
    /// for the hub's next welcome to take once; any other call unanswered,
    /// a server hosted here, or one the hub answered for (a refusal too)
    /// never is, and an answer takes back one kept before.
    #[tokio::test(start_paused = true)]
    async fn an_initialize_unanswered_through_the_hub_is_kept_for_its_next_welcome() {
        let init = || json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} });
        let call = json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": { "name": "search" } });
        let quiet: Notices = Arc::new(|_| {});
        let key: Key = (thread(), server_id(), "mcps-a".into());
        let remote = ResolvedMcpServer { id: server_id(), name: "perplexity".into(), local: false, integration: None, safety_notes: Vec::new() };

        // The hub never answers: the line went silent.
        let silent = Arc::new(McpProxy::default());
        silent.set_hub_speaks(true);
        silent.send_to(Box::new(|_| true));
        let timed_out = silent.send_one(&remote, &key, init(), &quiet).await;
        assert_eq!(timed_out, Err(Failed::Error(MCP_HOST_OFFLINE, NO_ANSWER.to_owned())));
        silent.line_down();
        assert_eq!(silent.take_timed_out_remote(), ["perplexity"], "kept across the line dropping");
        assert!(silent.take_timed_out_remote().is_empty(), "taken once");
        // Another call unanswered is no opening's.
        silent.set_hub_speaks(true);
        assert_eq!(silent.send_one(&remote, &key, call.clone(), &quiet).await, Err(Failed::Error(MCP_HOST_OFFLINE, NO_ANSWER.to_owned())));
        assert!(silent.take_timed_out_remote().is_empty(), "a tools/call is never kept");
        // The line cut while it waits: the hub's absence, never kept.
        silent.set_hub_speaks(true);
        let waiting = {
            let silent = silent.clone();
            let (remote, key, quiet) = (remote.clone(), key.clone(), quiet.clone());
            tokio::spawn(async move { silent.send_one(&remote, &key, init(), &quiet).await })
        };
        while silent.pending.lock().unwrap().is_empty() {
            tokio::task::yield_now().await;
        }
        silent.line_down();
        assert_eq!(waiting.await.unwrap(), Err(Failed::Error(MCP_HOST_OFFLINE, NO_HUB.to_owned())));
        assert!(silent.take_timed_out_remote().is_empty());

        // The hub answers (a refusal here): kept no longer.
        let answering = Arc::new(McpProxy::default());
        answering.set_hub_speaks(true);
        let (frames_tx, mut frames) = mpsc::unbounded_channel::<NodeFrame>();
        answering.send_to(Box::new(move |frame| frames_tx.send(frame).is_ok()));
        answering.note_timed_out_remote("perplexity");
        let hub = {
            let answering = answering.clone();
            tokio::spawn(async move {
                while let Some(frame) = frames.recv().await {
                    if let NodeFrame::McpProxyReq(req) = frame {
                        let reply = McpProxyReply { call_id: req.call_id, session_id: req.session_id, message: None, error: Some("401 Unauthorized".into()) };
                        answering.take(HubFrame::McpProxyReply(reply), false);
                        return;
                    }
                }
            })
        };
        let refused = answering.send_one(&remote, &key, init(), &quiet).await;
        hub.await.unwrap();
        assert_eq!(refused, Err(Failed::Error(MCP_HOST_OFFLINE, "401 Unauthorized".to_owned())));
        assert!(answering.take_timed_out_remote().is_empty(), "the hub answered for it");

        // A server hosted here that hangs is the node's own to time out:
        // never kept for the hub's welcome.
        let here = Arc::new(McpProxy::default());
        here.send_to(Box::new(|_| panic!("nothing goes to the hub for a local server")));
        let hung = pill_proto::McpHostSpec { id: server_id(), name: "docs".into(), transport: pill_proto::McpTransport::Stdio { command: "sh".into(), args: vec!["-c".into(), "cat >/dev/null".into()], cwd: None, env: Default::default() }, secrets: Default::default(), integration: None };
        here.host.set_catalog(McpHostCatalog { id: "c".into(), servers: vec![hung] });
        let local = ResolvedMcpServer { id: server_id(), name: "docs".into(), local: true, integration: None, safety_notes: Vec::new() };
        here.set_turn(&thread(), vec![local.clone()]);
        assert_eq!(
            here.send_one(&local, &key, init(), &quiet).await,
            Err(Failed::Error(MCP_HOST_OFFLINE, crate::mcp_host::TOO_SLOW.to_owned())),
            "never answered: the node's own time-out"
        );
        assert!(here.take_timed_out_remote().is_empty(), "a local server is never kept");
    }

    /// #36562 R1-N2 follow-up (#36848): an `initialize` unanswered through
    /// the hub, then a frame of the hub's on the live line, hung on a line
    /// that worked: dropped, never cleared at the next welcome.
    #[tokio::test(start_paused = true)]
    async fn an_initialize_unanswered_on_a_line_the_hub_spoke_on_after_is_not_kept() {
        let init = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} });
        let quiet: Notices = Arc::new(|_| {});
        let key: Key = (thread(), server_id(), "mcps-a".into());
        let remote = ResolvedMcpServer { id: server_id(), name: "perplexity".into(), local: false, integration: None, safety_notes: Vec::new() };
        let proxy = Arc::new(McpProxy::default());
        proxy.set_hub_speaks(true);
        proxy.send_to(Box::new(|_| true));
        assert_eq!(proxy.send_one(&remote, &key, init, &quiet).await, Err(Failed::Error(MCP_HOST_OFFLINE, NO_ANSWER.to_owned())));
        proxy.note_hub_alive();
        proxy.line_down();
        assert!(proxy.take_timed_out_remote().is_empty(), "the hub spoke after it: a hang, not a silent drop");
        // Nothing kept: the hub's frames take no lock and keep nothing.
        proxy.note_hub_alive();
        assert!(proxy.take_timed_out_remote().is_empty());
    }

    /// #36562 R1-N2 follow-up (#36848): an `initialize` unanswered through
    /// the hub, then silence from the hub until the line drops, is kept
    /// for the next welcome; one met by a frame before it is not, however
    /// many were kept.
    #[tokio::test(start_paused = true)]
    async fn an_initialize_unanswered_until_the_line_drops_is_kept() {
        let init = || json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} });
        let quiet: Notices = Arc::new(|_| {});
        let key: Key = (thread(), server_id(), "mcps-a".into());
        let remote = |name: &str| ResolvedMcpServer { id: server_id(), name: name.into(), local: false, integration: None, safety_notes: Vec::new() };
        let proxy = Arc::new(McpProxy::default());
        proxy.set_hub_speaks(true);
        proxy.send_to(Box::new(|_| true));
        // Heard from before it went unanswered: the line was up then.
        proxy.note_hub_alive();
        assert_eq!(proxy.send_one(&remote("perplexity"), &key, init(), &quiet).await, Err(Failed::Error(MCP_HOST_OFFLINE, NO_ANSWER.to_owned())));
        proxy.line_down();
        assert_eq!(proxy.take_timed_out_remote(), ["perplexity"], "the hub was silent from then until the line dropped");

        // Two kept, then a frame: both dropped; one after it is kept.
        proxy.set_hub_speaks(true);
        for name in ["perplexity", "better-stack"] {
            assert!(proxy.send_one(&remote(name), &key, init(), &quiet).await.is_err());
        }
        proxy.note_hub_alive();
        assert!(proxy.send_one(&remote("exa"), &key, init(), &quiet).await.is_err());
        proxy.line_down();
        assert_eq!(proxy.take_timed_out_remote(), ["exa"]);
    }

    /// A server hosted here is reached in this process, never through the hub.
    #[tokio::test]
    async fn a_local_server_is_reached_in_process() {
        let proxy = Arc::new(McpProxy::default());
        proxy.send_to(Box::new(|_| panic!("nothing goes to the hub for a local server")));
        let script = r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p'); [ -n "$id" ] && printf '{"jsonrpc":"2.0","id":%s,"result":{}}\n' "$id"; done"#;
        let spec = pill_proto::McpHostSpec { id: server_id(), name: "docs".into(), transport: pill_proto::McpTransport::Stdio { command: "sh".into(), args: vec!["-c".into(), script.into()], cwd: None, env: Default::default() }, secrets: Default::default(), integration: None };
        proxy.host.set_catalog(McpHostCatalog { id: "c".into(), servers: vec![spec] });
        proxy.set_turn(&thread(), vec![ResolvedMcpServer { id: server_id(), name: "docs".into(), local: true, integration: None, safety_notes: Vec::new() }]);
        let (mut harness, node) = tokio::io::duplex(1 << 16);
        let (read, write) = tokio::io::split(node);
        let session = tokio::spawn(proxy.clone().session(thread(), server_id(), tokio::io::BufReader::new(read), write));
        let (harness_read, mut harness_write) = tokio::io::split(&mut harness);
        let mut lines = tokio::io::BufReader::new(harness_read).lines();
        harness_write.write_all(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{}}\n").await.unwrap();
        let opened: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
        assert_eq!(opened["id"], 1);
        assert_eq!(proxy.host.open_sessions(), 1);
        drop(lines);
        drop(harness_write);
        drop(harness);
        session.await.unwrap().unwrap();
        assert_eq!(proxy.host.open_sessions(), 0, "the harness gone, its session ends on its host");
    }

    /// itm_01MABXYEQEFM9C7ABS5ZA7N9M2 M1: an Integration's server run in
    /// place (never proxied by the hub) has its opening given the
    /// manifest's safety notes the hub sent with the turn, one line each;
    /// any other answer of it, and a server with none, is passed on as its
    /// server said it.
    #[tokio::test]
    async fn a_local_integrations_opening_carries_its_safety_notes() {
        let quiet: Notices = Arc::new(|_| {});
        let proxy = Arc::new(McpProxy::default());
        proxy.send_to(Box::new(|_| panic!("nothing goes to the hub for a local server")));
        hosting(&proxy);
        let noted = ResolvedMcpServer { id: server_id(), name: "openscad".into(), local: true, integration: Some("openscad".into()), safety_notes: vec!["Ask before\nexporting.".into(), "  ".into(), "Never overwrite files.".into()] };
        proxy.set_turn(&thread(), vec![noted.clone()]);
        let key: Key = (thread(), server_id(), "mcps-a".into());
        let opening = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} });
        let opened = proxy.send_one(&noted, &key, opening.clone(), &quiet).await.unwrap().expect("an answer");
        assert_eq!(opened["result"]["instructions"], json!(format!("{}\n- Ask before exporting.\n- Never overwrite files.", pill_proto::MCP_SAFETY_NOTES_HEADING)), "{opened}");
        assert_eq!(opened["id"], 1);
        let pinged = proxy.send_one(&noted, &key, json!({ "jsonrpc": "2.0", "id": 2, "method": "ping" }), &quiet).await.unwrap().expect("an answer");
        assert_eq!(pinged, json!({ "jsonrpc": "2.0", "id": 2, "result": {} }), "only its opening");
        let bare = ResolvedMcpServer { safety_notes: Vec::new(), ..noted };
        let key: Key = (thread(), server_id(), "mcps-b".into());
        let opened = proxy.send_one(&bare, &key, opening, &quiet).await.unwrap().expect("an answer");
        assert_eq!(opened, json!({ "jsonrpc": "2.0", "id": 1, "result": {} }), "none to give");
    }

    /// A thread's own server at Standard on its own machine never passes
    /// the hub: a sign-out here ends its session all the same, and the
    /// harness's next call, its session opened again for it, is signed out.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_sign_out_ends_a_local_session_the_hub_never_sees() {
        use crate::mcp_host::keeps_its_account;
        let proxy = Arc::new(McpProxy::default());
        proxy.send_to(Box::new(|_| panic!("nothing goes to the hub for a local server")));
        let (runner, accounts) = keeps_its_account::signed_in(&proxy.host);
        proxy.host.set_catalog(McpHostCatalog { id: "c".into(), servers: vec![keeps_its_account::hosted(server_id().as_str(), false)] });
        proxy.set_turn(&thread(), vec![ResolvedMcpServer { id: server_id(), name: "example".into(), local: true, integration: Some("example".into()), safety_notes: Vec::new() }]);
        let (harness, node) = tokio::io::duplex(1 << 16);
        let (read, write) = tokio::io::split(node);
        let session = tokio::spawn(proxy.clone().session(thread(), server_id(), tokio::io::BufReader::new(read), write));
        let (harness_read, mut harness_write) = tokio::io::split(harness);
        let mut lines = tokio::io::BufReader::new(harness_read).lines();
        let mut ask = async |message: Value| -> Value {
            harness_write.write_all(format!("{message}\n").as_bytes()).await.unwrap();
            serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap()
        };
        ask(serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} })).await;
        let me = |id: u32| serde_json::json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": { "name": "me" } });
        assert_eq!(ask(me(2)).await["result"]["as"], "alice ");
        keeps_its_account::ran(&runner.answer(keeps_its_account::step(&["--logout"], pill_proto::integrations_exec::OwnerStep::Logout)).await);
        assert_eq!(proxy.host.live_sessions(), 0);
        assert_eq!(ask(me(3)).await["result"]["as"], "", "answered, by a session of after");
        assert!(!accounts.exists(), "and nothing wrote it back");
        session.abort();
        let _ = std::fs::remove_dir_all(runner.data.parent().unwrap());
    }

    const ANSWERING: &str = r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p'); [ -n "$id" ] && printf '{"jsonrpc":"2.0","id":%s,"result":{}}\n' "$id"; done"#;

    fn hosting(proxy: &McpProxy) {
        let spec = pill_proto::McpHostSpec { id: server_id(), name: "docs".into(), transport: pill_proto::McpTransport::Stdio { command: "sh".into(), args: vec!["-c".into(), ANSWERING.into()], cwd: None, env: Default::default() }, secrets: Default::default(), integration: None };
        proxy.host.set_catalog(McpHostCatalog { id: "c".into(), servers: vec![spec] });
    }

    /// The hub's close of every session of a thread with a server (no
    /// session named) ends each of them here, and takes the server from
    /// what the thread's turn was given: its next message is refused.
    #[tokio::test]
    async fn a_close_naming_no_session_ends_every_one_and_takes_the_server_away() {
        let proxy = Arc::new(McpProxy::default());
        proxy.send_to(Box::new(|_| true));
        hosting(&proxy);
        proxy.set_turn(&thread(), vec![ResolvedMcpServer { id: server_id(), name: "docs".into(), local: true, integration: None, safety_notes: Vec::new() }]);
        let quiet: Notices = Arc::new(|_| {});
        for session in ["mcps-a", "mcps-b"] {
            proxy.host.call((thread(), server_id(), session.into()), None, json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }), quiet.clone()).await.unwrap();
        }
        assert_eq!(proxy.host.open_sessions(), 2);
        // One named closes that one alone.
        proxy.take(HubFrame::McpProxyClose(McpProxyClose { thread: thread(), server: server_id(), session_id: Some("mcps-a".into()) }), false);
        assert_eq!(proxy.host.open_sessions(), 1);
        assert!(proxy.given(&thread(), &server_id()).is_some(), "still the thread's");
        proxy.take(HubFrame::McpProxyClose(McpProxyClose { thread: thread(), server: server_id(), session_id: None }), false);
        assert_eq!(proxy.host.open_sessions(), 0, "every session, whatever its id");
        assert!(proxy.given(&thread(), &server_id()).is_none(), "no longer the thread's");
    }

    /// Two messages that find their session gone at once open it again
    /// once: one `initialize` replayed, both sent again.
    #[tokio::test]
    async fn a_lost_session_is_opened_again_once_for_every_message_that_found_it_gone() {
        let proxy = Arc::new(McpProxy::default());
        proxy.set_hub_speaks(true);
        proxy.set_turn(&thread(), vec![ResolvedMcpServer { id: server_id(), name: "docs".into(), local: false, integration: None, safety_notes: Vec::new() }]);
        let (frames_tx, mut frames) = mpsc::unbounded_channel::<NodeFrame>();
        proxy.send_to(Box::new(move |frame| frames_tx.send(frame).is_ok()));
        let hub = {
            let proxy = proxy.clone();
            tokio::spawn(async move {
                let mut initializes = 0;
                let mut held: Vec<McpProxyReq> = Vec::new();
                let mut gone_given = false;
                while let Some(frame) = frames.recv().await {
                    let req = match frame {
                        NodeFrame::McpProxyReq(req) => req,
                        NodeFrame::McpProxyClose(_) => return initializes,
                        _ => continue,
                    };
                    let answer = |req: &McpProxyReq| McpProxyReply { call_id: req.call_id.clone(), session_id: req.session_id.clone(), message: Some(json!({ "jsonrpc": "2.0", "id": req.message["id"], "result": {} })), error: None };
                    match req.message["method"].as_str() {
                        Some("initialize") => {
                            initializes += 1;
                            proxy.take(HubFrame::McpProxyReply(answer(&req)), false);
                        }
                        Some("tools/list") if !gone_given => {
                            // Both found gone together.
                            held.push(req);
                            if held.len() == 2 {
                                gone_given = true;
                                for req in held.drain(..) {
                                    proxy.take(HubFrame::McpProxyReply(McpProxyReply { call_id: req.call_id, session_id: req.session_id, message: None, error: Some(MCP_SESSION_GONE.into()) }), false);
                                }
                            }
                        }
                        _ if req.expects_reply => proxy.take(HubFrame::McpProxyReply(answer(&req)), false),
                        _ => {}
                    }
                }
                initializes
            })
        };
        let (mut harness, node) = tokio::io::duplex(1 << 16);
        let (read, write) = tokio::io::split(node);
        let session = tokio::spawn(proxy.clone().session(thread(), server_id(), tokio::io::BufReader::new(read), write));
        let (harness_read, mut harness_write) = tokio::io::split(&mut harness);
        let mut lines = tokio::io::BufReader::new(harness_read).lines();
        harness_write.write_all(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{}}\n").await.unwrap();
        lines.next_line().await.unwrap().unwrap();
        harness_write.write_all(b"{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/list\"}\n{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"tools/list\"}\n").await.unwrap();
        let mut answered = Vec::new();
        for _ in 0..2 {
            let answer: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
            assert!(answer.get("error").is_none(), "{answer}");
            answered.push(answer["id"].as_i64().unwrap());
        }
        answered.sort();
        assert_eq!(answered, [2, 3]);
        drop(lines);
        drop(harness_write);
        drop(harness);
        session.await.unwrap().unwrap();
        assert_eq!(hub.await.unwrap(), 2, "the harness's own, and one more for both");
    }

    /// #30691 §B.3: a hub's `initialize` for a server hosted here holds its
    /// place among those being answered only while it runs: its cancel lets
    /// the place go at once, the session stuck starting with it.
    #[tokio::test]
    async fn a_cancelled_hosted_initialize_lets_its_place_and_its_session_go() {
        let proxy = Arc::new(McpProxy::default());
        let (frames_tx, mut frames) = mpsc::unbounded_channel::<NodeFrame>();
        proxy.send_to(Box::new(move |frame| frames_tx.send(frame).is_ok()));
        let spec = pill_proto::McpHostSpec { id: server_id(), name: "docs".into(), transport: pill_proto::McpTransport::Stdio { command: "sh".into(), args: vec!["-c".into(), "while IFS= read -r line; do :; done".into()], cwd: None, env: Default::default() }, secrets: Default::default(), integration: None };
        proxy.host.set_catalog(McpHostCatalog { id: "c".into(), servers: vec![spec] });
        let full = proxy.hosting.available_permits();
        let init = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} });
        proxy.take(HubFrame::McpProxyReq(McpProxyReq { call_id: "h-1".into(), thread: thread(), server: server_id(), session_id: Some("s".into()), message: init, expects_reply: true }), false);
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while proxy.hosting.available_permits() == full {
            assert!(std::time::Instant::now() < deadline, "taken");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        proxy.take(HubFrame::McpProxyCancel(McpProxyCancel { call_id: "h-1".into(), thread: thread(), server: server_id() }), false);
        let reply = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if let Some(NodeFrame::McpProxyReply(reply)) = frames.recv().await {
                    break reply;
                }
            }
        })
        .await
        .expect("answered at once");
        assert_eq!((reply.call_id.as_str(), reply.error.as_deref()), ("h-1", Some(crate::mcp_host::ENDED)));
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while proxy.hosting.available_permits() != full {
            assert!(std::time::Instant::now() < deadline, "its place let go");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert_eq!((proxy.host.open_sessions(), proxy.host.live_sessions()), (0, 0), "nothing left of it");
    }

    /// #87727 Minor 1: a cancel that is the very next frame after its
    /// request, taken before the request's task first runs, is never lost:
    /// each call is answered as ended with nothing started for it, and its
    /// place and its cancel are let go. On one thread no task runs between
    /// the two frames, so the order is certain, not a matter of timing.
    #[tokio::test]
    async fn a_cancel_right_behind_its_request_is_never_lost() {
        const CALLS: usize = 40;
        let proxy = Arc::new(McpProxy::default());
        let (frames_tx, mut frames) = mpsc::unbounded_channel::<NodeFrame>();
        proxy.send_to(Box::new(move |frame| frames_tx.send(frame).is_ok()));
        // Never answers: a call whose cancel is lost runs on.
        let spec = pill_proto::McpHostSpec { id: server_id(), name: "docs".into(), transport: pill_proto::McpTransport::Stdio { command: "sh".into(), args: vec!["-c".into(), "while IFS= read -r line; do :; done".into()], cwd: None, env: Default::default() }, secrets: Default::default(), integration: None };
        proxy.host.set_catalog(McpHostCatalog { id: "c".into(), servers: vec![spec] });
        let full = proxy.hosting.available_permits();
        for n in 0..CALLS {
            let init = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} });
            proxy.take(HubFrame::McpProxyReq(McpProxyReq { call_id: format!("h-{n}"), thread: thread(), server: server_id(), session_id: Some(format!("s-{n}")), message: init, expects_reply: true }), false);
            proxy.take(HubFrame::McpProxyCancel(McpProxyCancel { call_id: format!("h-{n}"), thread: thread(), server: server_id() }), false);
        }
        let mut ended = HashSet::new();
        let _ = tokio::time::timeout(Duration::from_secs(5), async {
            while ended.len() < CALLS {
                if let Some(NodeFrame::McpProxyReply(reply)) = frames.recv().await {
                    assert_eq!(reply.error.as_deref(), Some(crate::mcp_host::ENDED), "{}", reply.call_id);
                    ended.insert(reply.call_id);
                }
            }
        })
        .await;
        assert_eq!(CALLS - ended.len(), 0, "cancels lost, of {CALLS}");
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while proxy.hosting.available_permits() != full {
            assert!(std::time::Instant::now() < deadline, "their places let go");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert_eq!(proxy.host.held_and_spawned(), (0, 0), "no cancel kept, no process started");
        assert_eq!((proxy.host.open_sessions(), proxy.host.live_sessions()), (0, 0), "nothing left of them");
    }

    /// #87948: a close that is the very next frame after the request that
    /// opens its session stops that opening: no session is kept, and no
    /// process left or even started.
    #[tokio::test]
    async fn a_close_right_behind_an_opening_leaves_no_session() {
        closed_right_behind(false).await;
    }

    /// The same for a batch, whose session would be live at once: a process
    /// each.
    #[tokio::test]
    async fn a_close_right_behind_a_batch_opening_leaves_no_process() {
        closed_right_behind(true).await;
    }

    async fn closed_right_behind(batch: bool) {
        const OPENINGS: usize = 10;
        for every_one in [false, true] {
            let how = format!("batch {batch}, every session closed {every_one}");
            let proxy = Arc::new(McpProxy::default());
            let (frames_tx, mut frames) = mpsc::unbounded_channel::<NodeFrame>();
            proxy.send_to(Box::new(move |frame| frames_tx.send(frame).is_ok()));
            hosting(&proxy);
            let full = proxy.hosting.available_permits();
            for n in 0..OPENINGS {
                let init = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} });
                let message = if batch { json!([init]) } else { init };
                let session_id = Some(format!("s-{n}"));
                proxy.take(HubFrame::McpProxyReq(McpProxyReq { call_id: format!("h-{n}"), thread: thread(), server: server_id(), session_id: session_id.clone(), message, expects_reply: true }), false);
                proxy.take(HubFrame::McpProxyClose(McpProxyClose { thread: thread(), server: server_id(), session_id: session_id.filter(|_| !every_one) }), false);
            }
            let deadline = std::time::Instant::now() + Duration::from_secs(20);
            while proxy.hosting.available_permits() != full {
                assert!(std::time::Instant::now() < deadline, "their places let go");
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            assert_eq!((proxy.host.open_sessions(), proxy.host.processes()), (0, 0), "{how}: nothing left of them");
            assert_eq!(proxy.host.held_and_spawned(), (0, 0), "{how}: none held, no process started");
            // An `initialize` alone: gone, so a caller that may opens it
            // again; a batch, never sent twice, is not.
            let said = if batch { crate::mcp_host::ENDED } else { MCP_SESSION_GONE };
            for _ in 0..OPENINGS {
                let frame = tokio::time::timeout(Duration::from_secs(5), frames.recv()).await.expect("each answered").unwrap();
                let NodeFrame::McpProxyReply(reply) = frame else { panic!("{how}: {frame:?}") };
                assert_eq!((reply.message, reply.error.as_deref()), (None, Some(said)), "{how}: {}", reply.call_id);
            }
        }
    }

    /// #87948: a close while an opening's process has started and not yet
    /// answered ends that process, and leaves another session's opening alone.
    #[tokio::test]
    async fn a_close_ends_the_process_an_opening_waits_on_and_no_other() {
        let proxy = Arc::new(McpProxy::default());
        let (frames_tx, mut frames) = mpsc::unbounded_channel::<NodeFrame>();
        proxy.send_to(Box::new(move |frame| frames_tx.send(frame).is_ok()));
        // Never answers.
        let spec = pill_proto::McpHostSpec { id: server_id(), name: "docs".into(), transport: pill_proto::McpTransport::Stdio { command: "sh".into(), args: vec!["-c".into(), "while IFS= read -r line; do :; done".into()], cwd: None, env: Default::default() }, secrets: Default::default(), integration: None };
        proxy.host.set_catalog(McpHostCatalog { id: "c".into(), servers: vec![spec] });
        let open = |call: &str, session: &str| {
            let message = json!([{ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }]);
            proxy.take(HubFrame::McpProxyReq(McpProxyReq { call_id: call.into(), thread: thread(), server: server_id(), session_id: Some(session.into()), message, expects_reply: true }), false);
        };
        let running = async |count: usize| {
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            while (proxy.host.processes(), proxy.host.held_and_spawned().1) != (count, 2) {
                assert!(std::time::Instant::now() < deadline, "{} running, not {count}; held and spawned: {:?}", proxy.host.processes(), proxy.host.held_and_spawned());
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        open("h-1", "a");
        open("h-2", "b");
        running(2).await;
        proxy.take(HubFrame::McpProxyClose(McpProxyClose { thread: thread(), server: server_id(), session_id: Some("a".into()) }), false);
        let frame = tokio::time::timeout(Duration::from_secs(5), frames.recv()).await.expect("answered at once").unwrap();
        let NodeFrame::McpProxyReply(reply) = frame else { panic!("{frame:?}") };
        assert_eq!((reply.call_id.as_str(), reply.error.as_deref()), ("h-1", Some(crate::mcp_host::ENDED)));
        running(1).await;
        assert_eq!(proxy.host.held_and_spawned().0, 1, "the other's opening still waits");
        proxy.take(HubFrame::McpProxyClose(McpProxyClose { thread: thread(), server: server_id(), session_id: None }), false);
        running(0).await;
    }

    /// #87948: an opening whose answer comes as its close does, on another
    /// thread, is never kept after that close.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn an_opening_answered_as_its_close_comes_is_never_kept() {
        let proxy = Arc::new(McpProxy::default());
        proxy.send_to(Box::new(|_| true));
        hosting(&proxy);
        let init = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} });
        // What its server says to `initialize` is kept: every opening after
        // is answered at once.
        proxy.host.call((thread(), server_id(), "first".into()), None, init.clone(), Arc::new(|_| {})).await.unwrap();
        proxy.host.close(&thread(), &server_id(), None);
        let full = proxy.hosting.available_permits();
        for n in 0..5000_u32 {
            let session_id = Some(format!("s-{n}"));
            proxy.take(HubFrame::McpProxyReq(McpProxyReq { call_id: format!("h-{n}"), thread: thread(), server: server_id(), session_id: session_id.clone(), message: init.clone(), expects_reply: true }), false);
            // Closed a little later each time, across the opening's run.
            for _ in 0..(n % 100) * 20 {
                std::hint::spin_loop();
            }
            proxy.take(HubFrame::McpProxyClose(McpProxyClose { thread: thread(), server: server_id(), session_id }), false);
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            while proxy.hosting.available_permits() != full {
                assert!(std::time::Instant::now() < deadline, "its place let go");
                tokio::task::yield_now().await;
            }
            assert_eq!(proxy.host.open_sessions(), 0, "opening {n} kept after its close");
        }
    }

    /// #87948: a server hosted here, taken from its thread while a harness's
    /// session with it opens: the opening is refused, never made again.
    #[tokio::test]
    async fn a_server_taken_away_while_its_local_session_opens_is_not_opened_again() {
        let proxy = Arc::new(McpProxy::default());
        proxy.send_to(Box::new(|_| true));
        let spec = pill_proto::McpHostSpec { id: server_id(), name: "docs".into(), transport: pill_proto::McpTransport::Stdio { command: "sh".into(), args: vec!["-c".into(), "while IFS= read -r line; do :; done".into()], cwd: None, env: Default::default() }, secrets: Default::default(), integration: None };
        proxy.host.set_catalog(McpHostCatalog { id: "c".into(), servers: vec![spec] });
        proxy.set_turn(&thread(), vec![ResolvedMcpServer { id: server_id(), name: "docs".into(), local: true, integration: None, safety_notes: Vec::new() }]);
        let (harness, node) = tokio::io::duplex(1 << 16);
        let (read, write) = tokio::io::split(node);
        let session = tokio::spawn(proxy.clone().session(thread(), server_id(), tokio::io::BufReader::new(read), write));
        let (harness_read, mut harness_write) = tokio::io::split(harness);
        let mut lines = tokio::io::BufReader::new(harness_read).lines();
        harness_write.write_all(format!("{}\n", json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} })).as_bytes()).await.unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while proxy.host.held_and_spawned() != (1, 1) {
            assert!(std::time::Instant::now() < deadline, "its process started");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        proxy.take(HubFrame::McpProxyClose(McpProxyClose { thread: thread(), server: server_id(), session_id: None }), false);
        let said = tokio::time::timeout(Duration::from_secs(5), lines.next_line()).await.expect("answered at once").unwrap().unwrap();
        let said: Value = serde_json::from_str(&said).unwrap();
        assert_eq!((said["id"].clone(), said["error"]["code"].clone(), said["error"]["message"].clone()), (json!(1), json!(MCP_ACCESS_DENIED), json!(NOT_GIVEN)));
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while proxy.host.processes() != 0 {
            assert!(std::time::Instant::now() < deadline, "its process ended");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert_eq!((proxy.host.open_sessions(), proxy.host.held_and_spawned()), (0, (0, 1)), "none started again");
        session.abort();
    }

    /// #30691 §B.3: a lost session whose `initialize` fails when said again
    /// is opened again once, never in a loop: the message is answered with
    /// an error.
    #[tokio::test]
    async fn a_lost_session_that_cannot_be_opened_again_is_tried_once() {
        let proxy = Arc::new(McpProxy::default());
        proxy.set_hub_speaks(true);
        proxy.set_turn(&thread(), vec![ResolvedMcpServer { id: server_id(), name: "docs".into(), local: false, integration: None, safety_notes: Vec::new() }]);
        let (frames_tx, mut frames) = mpsc::unbounded_channel::<NodeFrame>();
        proxy.send_to(Box::new(move |frame| frames_tx.send(frame).is_ok()));
        let hub = {
            let proxy = proxy.clone();
            tokio::spawn(async move {
                let mut seen = Vec::new();
                while let Some(frame) = frames.recv().await {
                    let req = match frame {
                        NodeFrame::McpProxyReq(req) => req,
                        NodeFrame::McpProxyClose(_) => return seen,
                        _ => continue,
                    };
                    let method = req.message["method"].as_str().unwrap_or_default().to_owned();
                    seen.push(method.clone());
                    if !req.expects_reply {
                        continue;
                    }
                    let id = req.message["id"].clone();
                    let reply = match (method.as_str(), seen.iter().filter(|m| *m == "initialize").count()) {
                        ("initialize", 1) => McpProxyReply { call_id: req.call_id, session_id: req.session_id, message: Some(json!({ "jsonrpc": "2.0", "id": id, "result": {} })), error: None },
                        ("initialize", _) => McpProxyReply { call_id: req.call_id, session_id: req.session_id, message: Some(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32000, "message": "cannot start" } })), error: None },
                        _ => McpProxyReply { call_id: req.call_id, session_id: req.session_id, message: None, error: Some(MCP_SESSION_GONE.into()) },
                    };
                    proxy.take(HubFrame::McpProxyReply(reply), false);
                }
                seen
            })
        };
        let (mut harness, node) = tokio::io::duplex(1 << 16);
        let (read, write) = tokio::io::split(node);
        let session = tokio::spawn(proxy.clone().session(thread(), server_id(), tokio::io::BufReader::new(read), write));
        let (harness_read, mut harness_write) = tokio::io::split(&mut harness);
        let mut lines = tokio::io::BufReader::new(harness_read).lines();
        harness_write.write_all(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{}}\n").await.unwrap();
        lines.next_line().await.unwrap().unwrap();
        harness_write.write_all(b"{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/call\",\"params\":{\"name\":\"x\"}}\n").await.unwrap();
        let answer: Value = serde_json::from_str(&tokio::time::timeout(Duration::from_secs(10), lines.next_line()).await.expect("answered").unwrap().unwrap()).unwrap();
        assert_eq!((answer["id"].clone(), answer["error"]["code"].clone()), (json!(2), json!(MCP_HOST_OFFLINE)), "{answer}");
        drop(lines);
        drop(harness_write);
        drop(harness);
        session.await.unwrap().unwrap();
        assert_eq!(hub.await.unwrap(), ["initialize", "tools/call", "initialize"], "opened again once, never sent again");
        assert!(proxy.pending.lock().unwrap().is_empty());
    }

    /// A harness's line past the cap is refused, and the session goes on.
    #[tokio::test]
    async fn a_harness_line_past_the_cap_is_refused() {
        let proxy = Arc::new(McpProxy::default());
        proxy.send_to(Box::new(|_| true));
        let (harness, node) = tokio::io::duplex(1 << 20);
        let (read, write) = tokio::io::split(node);
        let session = tokio::spawn(proxy.clone().session(thread(), server_id(), tokio::io::BufReader::new(read), write));
        let (harness_read, mut harness_write) = tokio::io::split(harness);
        let writer = tokio::spawn(async move {
            let big = vec![b'x'; MCP_PROXY_REPLY_MOST + 10];
            harness_write.write_all(&big).await.unwrap();
            harness_write.write_all(b"\n{\"jsonrpc\":\"2.0\",\"id\":5,\"method\":\"ping\"}\n").await.unwrap();
            harness_write
        });
        let mut lines = tokio::io::BufReader::new(harness_read).lines();
        let first: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
        assert_eq!(first["error"]["message"], LINE_TOO_LONG);
        let second: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
        assert_eq!((second["id"].clone(), second["error"]["code"].clone()), (json!(5), json!(MCP_ACCESS_DENIED)), "the next line is read, refused as not given");
        drop(writer.await.unwrap());
        drop(lines);
        session.await.unwrap().unwrap();
    }

    /// P2-A: a server that says more than the session's queue holds before
    /// it answers the opening never stalls the session: the loop drains
    /// while the opening is in flight, the answer reaches the harness, and
    /// the harness going still ends the session.
    #[tokio::test]
    async fn a_server_saying_more_than_the_queue_holds_before_its_opening_answer_never_stalls_the_session() {
        let proxy = Arc::new(McpProxy::default());
        proxy.set_hub_speaks(true);
        proxy.set_turn(&thread(), vec![ResolvedMcpServer { id: server_id(), name: "docs".into(), local: false, integration: None, safety_notes: Vec::new() }]);
        let (frames_tx, mut frames) = mpsc::unbounded_channel::<NodeFrame>();
        proxy.send_to(Box::new(move |frame| frames_tx.send(frame).is_ok()));
        let hub = {
            let proxy = proxy.clone();
            tokio::spawn(async move {
                while let Some(frame) = frames.recv().await {
                    match frame {
                        NodeFrame::McpProxyReq(req) if req.expects_reply => {
                            if req.message["method"] == "initialize" {
                                for i in 0..(OUT_QUEUE + 64) {
                                    let message = json!({ "jsonrpc": "2.0", "method": "notifications/message", "params": { "i": i } });
                                    proxy.take(HubFrame::McpProxyServerNotice(McpProxyServerNotice { thread: thread(), server: server_id(), session_id: req.session_id.clone(), message }), false);
                                }
                            }
                            let message = json!({ "jsonrpc": "2.0", "id": req.message["id"], "result": {} });
                            proxy.take(HubFrame::McpProxyReply(McpProxyReply { call_id: req.call_id, session_id: req.session_id, message: Some(message), error: None }), false);
                        }
                        NodeFrame::McpProxyClose(_) => return true,
                        _ => {}
                    }
                }
                false
            })
        };
        let (mut harness, node) = tokio::io::duplex(1 << 20);
        let (read, write) = tokio::io::split(node);
        let session = tokio::spawn(proxy.clone().session(thread(), server_id(), tokio::io::BufReader::new(read), write));
        let (harness_read, mut harness_write) = tokio::io::split(&mut harness);
        let mut lines = tokio::io::BufReader::new(harness_read).lines();
        harness_write.write_all(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{}}\n{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"ping\"}\n").await.unwrap();
        let answered = tokio::time::timeout(Duration::from_secs(10), async {
            let mut answered = Vec::new();
            while answered.len() < 2 {
                let line: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
                if let Some(id) = line.get("id") {
                    answered.push(id.as_i64().unwrap());
                }
            }
            answered
        })
        .await
        .expect("the opening's answer reaches the harness however much the server said first");
        assert_eq!(answered, [1, 2], "the opening answered first, the line held behind it after");
        drop(lines);
        drop(harness_write);
        drop(harness);
        tokio::time::timeout(Duration::from_secs(10), session).await.expect("the harness's end ends the session").unwrap().unwrap();
        assert!(hub.await.unwrap(), "its session closed on its host");
    }

    /// P2-A: the harness going while its opening is still unanswered ends
    /// the session there and then.
    #[tokio::test]
    async fn the_harness_going_while_its_opening_is_unanswered_ends_the_session() {
        let proxy = Arc::new(McpProxy::default());
        proxy.set_hub_speaks(true);
        proxy.set_turn(&thread(), vec![ResolvedMcpServer { id: server_id(), name: "docs".into(), local: false, integration: None, safety_notes: Vec::new() }]);
        let (frames_tx, mut frames) = mpsc::unbounded_channel::<NodeFrame>();
        proxy.send_to(Box::new(move |frame| frames_tx.send(frame).is_ok()));
        let (harness, node) = tokio::io::duplex(1 << 16);
        let (read, write) = tokio::io::split(node);
        let session = tokio::spawn(proxy.clone().session(thread(), server_id(), tokio::io::BufReader::new(read), write));
        let (harness_read, mut harness_write) = tokio::io::split(harness);
        harness_write.write_all(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{}}\n").await.unwrap();
        // The opening reached the hub, which never answers it.
        assert!(matches!(frames.recv().await, Some(NodeFrame::McpProxyReq(_))));
        drop(harness_write);
        drop(harness_read);
        tokio::time::timeout(Duration::from_secs(5), session).await.expect("ended, not held by the opening").unwrap().unwrap();
        assert!(proxy.pending.lock().unwrap().is_empty(), "the opening's wait let go");
    }

    /// F7: the harness going while a line waits behind its unanswered
    /// opening ends the session there and then, not once the opening's
    /// wait runs out.
    #[tokio::test]
    async fn the_harness_going_with_a_line_held_behind_its_opening_ends_the_session() {
        let proxy = Arc::new(McpProxy::default());
        proxy.set_hub_speaks(true);
        proxy.set_turn(&thread(), vec![ResolvedMcpServer { id: server_id(), name: "docs".into(), local: false, integration: None, safety_notes: Vec::new() }]);
        let (frames_tx, mut frames) = mpsc::unbounded_channel::<NodeFrame>();
        proxy.send_to(Box::new(move |frame| frames_tx.send(frame).is_ok()));
        let (harness, node) = tokio::io::duplex(1 << 16);
        let (read, write) = tokio::io::split(node);
        let session = tokio::spawn(proxy.clone().session(thread(), server_id(), tokio::io::BufReader::new(read), write));
        let (harness_read, mut harness_write) = tokio::io::split(harness);
        harness_write.write_all(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{}}\n{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"ping\"}\n").await.unwrap();
        // The opening reached the hub, which never answers it; the ping waits.
        assert!(matches!(frames.recv().await, Some(NodeFrame::McpProxyReq(_))));
        tokio::time::sleep(Duration::from_millis(100)).await;
        drop(harness_write);
        drop(harness_read);
        tokio::time::timeout(Duration::from_secs(5), session).await.expect("ended, not held by the opening").unwrap().unwrap();
    }

    /// P2-A: one batch with more request ids than the session's queue holds,
    /// for a server not given or a local call with no turn, is refused id
    /// by id without the loop waiting on its own queue, and the harness
    /// going still ends the session.
    #[tokio::test]
    async fn a_refused_batch_larger_than_the_queue_is_answered_in_full() {
        for local_without_a_turn in [false, true] {
            let proxy = Arc::new(McpProxy::default());
            proxy.send_to(Box::new(|_| true));
            if local_without_a_turn {
                hosting(&proxy);
                proxy.set_turn(&thread(), vec![ResolvedMcpServer { id: server_id(), name: "docs".into(), local: true, integration: None, safety_notes: Vec::new() }]);
                proxy.set_live(Box::new(|_| false));
            }
            let (mut harness, node) = tokio::io::duplex(1 << 16);
            let (read, write) = tokio::io::split(node);
            let session = tokio::spawn(proxy.clone().session(thread(), server_id(), tokio::io::BufReader::new(read), write));
            let (harness_read, mut harness_write) = tokio::io::split(&mut harness);
            let count = OUT_QUEUE + 44;
            let batch: Vec<Value> = (0..count).map(|id| json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": { "name": "x" } })).collect();
            let mut line = serde_json::to_vec(&batch).unwrap();
            line.push(b'\n');
            let mut lines = tokio::io::BufReader::new(harness_read).lines();
            let ((), refused) = tokio::time::timeout(Duration::from_secs(10), async {
                let write = async { harness_write.write_all(&line).await.unwrap() };
                let read = async {
                    let mut refused = 0;
                    while refused < count {
                        let answer: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
                        assert_eq!(answer["error"]["code"], json!(MCP_ACCESS_DENIED), "{answer}");
                        refused += 1;
                    }
                    refused
                };
                tokio::join!(write, read)
            })
            .await
            .expect("every id refused, the loop never stalled on its own queue");
            assert_eq!(refused, count, "local without a turn: {local_without_a_turn}");
            drop(lines);
            drop(harness_write);
            drop(harness);
            tokio::time::timeout(Duration::from_secs(5), session).await.expect("the harness's end ends the session").unwrap().unwrap();
        }
    }


    /// A server hosted here is gated as the node's own tools are: with no
    /// turn of its thread running, a call is refused, while the session's
    /// opening and its lists are not.
    #[test]
    fn a_local_call_needs_a_turn_but_an_opening_or_a_list_does_not() {
        for method in ["initialize", "ping", "tools/list", "prompts/list"] {
            assert!(!needs_a_turn(&json!({ "jsonrpc": "2.0", "id": 1, "method": method })), "{method}");
        }
        assert!(needs_a_turn(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call" })));
        assert!(needs_a_turn(&json!([{ "jsonrpc": "2.0", "method": "notifications/initialized" }, { "jsonrpc": "2.0", "id": 2, "method": "resources/read" }])));
        assert!(!needs_a_turn(&json!({ "jsonrpc": "2.0", "method": "notifications/cancelled" })), "a notification that keeps a session in step is never held");
        assert!(!needs_a_turn(&json!({ "jsonrpc": "2.0", "id": 3, "result": {} })), "nor an answer to the server");
        // F3: by its method, whatever its id.
        assert!(needs_a_turn(&json!({ "jsonrpc": "2.0", "id": null, "method": "tools/call" })), "an `id: null` call is held");
        assert!(needs_a_turn(&json!({ "jsonrpc": "2.0", "method": "tools/call" })), "an id-less call is held");
        assert!(needs_a_turn(&json!({ "jsonrpc": "2.0", "method": "notifications/message" })), "a notification not on the list is held");
    }

}
