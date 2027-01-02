//! The hub's commands, offered to a thread's harness as tools.
//!
//! An agent acts on the record through the hub's own commands, and the node
//! knows none of them. For each thread the hub sends a list of tools: a name,
//! what the tool is for and the shape of its input. The node adds one tool
//! server of its own to every run, under the name [`SERVER`] (the engine's
//! own server is started for no run: [`crate::engine`]'s run hook drops
//! it). That server lists exactly the thread's tools. A call goes to the hub
//! as a frame and the hub's answer comes back as the tool's result.
//!
//! The server a harness starts is this binary with the argument `tools`
//! ([`relay`]). It only carries lines: in over stdio, out to a loopback
//! socket of the running node, and back. The first line it sends is the key
//! of the thread it was started for, which the node made for that thread,
//! keeps in its store beside the thread's token and gives to nothing else.
//! So the node knows which thread calls without being told by the harness.
//!
//! What the node speaks on that socket is the tool protocol itself, one
//! JSON-RPC message to a line: `initialize`, `tools/list`, `tools/call`, and
//! a notice when the thread's list changes.
//!
//! The same port speaks the tool protocol over Streamable HTTP too
//! ([`http`]): a harness that reaches a tool server at an address itself
//! ([`crate::node::speaks_http_mcp`]) is given `http://127.0.0.1:<port>/mcp` (or `/mcp/cua`) and the thread's key
//! as a bearer token ([`Tools::http_server_for`]), and starts no relay
//! process at all. What it is served is the relay's very session.
//!
//! A call waits in memory only. Until the hub answers, the node sends it
//! again after every reconnect, under the same id, so the hub may see it
//! twice and does it once. A long poll sent again asks only for the
//! `wait` it has left (B93): a restarted hub starts its poll afresh, and
//! with the whole `wait` again it would outlast the time the node still
//! waits, so a quiet poll would fail as unanswered. With no answer in
//! time the harness is told the hub did not answer: every call has a
//! time, Memory's `recall_ask` the harnesses' own ceiling
//! ([`RECALL_ASK_WAIT`]), a long poll (`board_read`, `board_task_claim`)
//! the `wait` it asks for plus `LONG_POLL_GRACE`; and none longer than its
//! harness itself waits on a tool ([`answer_by`]), or the harness would say
//! only that the call timed out. A call the harness
//! cancels (`notifications/cancelled`), or whose relay ends, is no longer
//! waited for or sent again. However a call stops being waited for before
//! the hub answers (cancelled, its relay gone, its time up, its turn
//! stopped), it is taken off the line's queue, so it never leaves the node
//! after that; and if it had already gone out on a line, a hub that says
//! `cancel_tool_call` is told ([`CancelToolCall`]), so it stops a read, or
//! a call that has not started its work, a Memory answer it was waiting on
//! included; a command that started is let finish, and its late answer
//! finds nothing waiting here ([`answered`]). A call that never left
//! was never seen by the hub, so it is not told of it. A thread with no turn running can call nothing,
//! unless its harness still holds model work between turns (background
//! agents of its own, or a wake turn that is due:
//! [`crate::engine::Engine::holds_model_work`]), whose calls the node then
//! passes on to the hub ([`gate_call`]). Commands and shells left running
//! alone never count. Otherwise the node refuses by itself and the hub is
//! not asked; so it does for a thread whose turn is being stopped. What the
//! node passes on between turns is not a turn's: the hub still holds it to
//! each tool's own rules, refuses all of it while the thread is held from
//! new work (its project or the hub paused, an open blocking ask of its
//! own) or parked, and refuses what only a running turn may do (a blocking
//! `thread_ask_peer`); a blocking consult asked then has no turn to wait in,
//! and the thread's next turn ending stops it.
//!
//! A `tools/call` asked with a progress token (`params._meta.progressToken`)
//! is said to be still working every [`PROGRESS_EVERY`] until it is
//! answered (`notifications/progress`), so a harness that gives up on a
//! call it hears nothing of keeps waiting for a long one ([`run_call`]);
//! asked with none, nothing is said until the answer.
//!
//! One tool is the node's own and never goes to the hub:
//! [`WAIT_ON_BACKGROUND`]. It is listed only to a thread whose run's agent
//! is woken by its runtime as background work ends (Claude Code, Muse;
//! [`crate::engine::Engine::waits_on_background`]), and a call of it is
//! answered here, by the engine in this process, for that thread's chat.
//! Every other thread is neither shown it nor let call it.
//!
//! No name a thread's harness was listed goes missing from its list while
//! its session goes on. On the full surface a tool the hub no longer offers
//! it is listed as a retired stub, and so is [`WAIT_ON_BACKGROUND`] (on
//! either surface) once its agent no longer waits; a call of one is
//! answered here with a `tool_retired` error. On the tiered surface (its
//! list holds [`TOOL_RUN`]) the node cannot tell a hub tool moved off the
//! list from one the hub dropped: any other name no longer listed stays as
//! an unlisted stub that says to run it with [`TOOL_RUN`] if it may still
//! be called, and a call of it goes to the hub, which answers or refuses
//! it. Claude Code, resuming a session, reads one name gone from a server
//! as the whole server disconnected. A run that starts its harness's
//! session afresh lets those names go
//! ([`crate::engine::RunHook::fresh_session`]).
//!
//! Lines go out with U+2028 and U+2029 escaped (`\u2028`, `\u2029`): JSON
//! allows them raw in a string, but a harness that splits its input the way
//! Node's `readline` does would cut the message there and lose it.

use std::collections::HashMap;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::task::{Context, Poll};
use std::time::Duration;

use futures::future::BoxFuture;
use pill_proto::ThreadId;
use pill_proto::tool_run::{reads_from_folder, through_view};
use pill_proto::board::{CLAIM_WAIT_MOST, READ_WAIT_MOST};
use pill_proto::wire::{CancelToolCall, NodeFrame, ToolCallFrame, ToolResult, ToolResultImage, ToolSpec};
use serde_json::{Value, json};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader, ReadBuf};
use tokio::sync::{broadcast, mpsc, oneshot, watch};

use crate::engine::{CALL_AWAIT_BACKGROUND, ToolServer};
use crate::node::{Node, now_ms};
use crate::store::Store;

pub mod http;

/// The name every harness knows the node's tool server by.
pub const SERVER: &str = pill_proto::tool_run::PILL_SERVER;
/// Where the relay finds the node, and the key it shows.
const ADDRESS_VAR: &str = "PILL_TOOLS_AT";
const KEY_VAR: &str = "PILL_TOOLS_KEY";
/// Which of the node's servers a relay is for: unset for [`SERVER`],
/// [`crate::cua::RELAY_SERVER`] for computer use ([`pill_proto::cua::CUA_SERVER`]).
const SERVER_VAR: &str = "PILL_TOOLS_SERVER";
/// Which harness's reading of a tool's error a relay's lines are written
/// for: [`ESCAPES_ERROR_PERCENTS`], or unset. No secret. On a relay's own
/// environment alone ([`mark_error_percents_escaped`]), never on the run's:
/// `pill-tool`, run from the agent's shell, reads an error as it is. The
/// bridge to a server at an address reads it too ([`crate::mcp_http`]).
pub const HARNESS_VAR: &str = "PILL_TOOLS_HARNESS";
/// The one harness that reads a tool's error through a format string
/// ([`escape_error_percents`]).
pub const ESCAPES_ERROR_PERCENTS: &str = "antigravity";
/// What a session holds of its lines until [`escaping_error_percents`]
/// passes them on; a longer line goes through in pieces, whole.
pub(crate) const ESCAPING_PIPE: usize = 64 * 1024;
/// How long the hub has to answer a call when the settings do not say.
const DEFAULT_WAIT_MS: u64 = 30_000;
/// How long Memory's `recall_ask` is waited for: only a safety net for an
/// answer the hub never sends (a frame lost), so it can never hold a turn
/// for ever. Memory itself has no deadline (the owner's rule: "if memory
/// takes longer than so be it"), so this is the harnesses' own ceiling for
/// a tool (the engine's `ZERON_TOOL_TIMEOUT_SECS`, 3600 + 120 s): a slow
/// answer is never cut off here before the harness would cut it off itself.
pub const RECALL_ASK_WAIT: Duration = Duration::from_secs(3600 + 120);
/// B70: the longest the hub itself waits in a call that long-polls on its
/// `wait` argument (seconds), by tool: [`READ_WAIT_MOST`] for `board_read`
/// and [`CLAIM_WAIT_MOST`] for `board_task_claim`, the same constants the
/// hub clamps to, so the two can never drift apart. A larger `wait` is
/// clamped to it, as the hub clamps it.
const LONG_POLLS: [(&str, u64); 2] = [("board_read", READ_WAIT_MOST as u64), ("board_task_claim", CLAIM_WAIT_MOST as u64)];
/// B70: how long past a long poll's own `wait` the node still waits, so the
/// hub's deadline (and a claim's last try after it) always answers first.
const LONG_POLL_GRACE: Duration = Duration::from_secs(30);
/// How far under its harness's own ceiling for a tool
/// ([`pill_proto::api::harness_tool_ceiling`]) the node answers a call the
/// hub has not: enough for the answer to reach the harness first.
const HARNESS_CEILING_MARGIN: Duration = Duration::from_secs(5);
/// The hub's limit on each git command it runs for a git handoff or origin
/// call (the hub's `git_handoff::HUB_GIT_WAIT`, said again here as the node
/// does not depend on the hub). The hub answers a `branch_publish`,
/// `branch_fetch` or `git_fetch` sooner than this, done or not (its
/// `git_handoff::FLOW_WAIT`), saying what became of it: with
/// [`LONG_POLL_GRACE`] on top, only a hub that is not heard at all, or one
/// from before that, leaves the node to give up first.
const GIT_HANDOFF_WAIT: Duration = Duration::from_secs(600);
/// How long the hub may take over a `git_remote_refs`, one listing it
/// bounds as a whole: a CLI's token waited on, then origin asked, a stalled
/// try made again (the hub's `git::TOKEN_WAIT` and
/// `git_handoff::REMOTE_REFS_TOTAL_WAIT`). With [`LONG_POLL_GRACE`] past
/// it, the hub answers first.
const GIT_REMOTE_REFS_WAIT: Duration = Duration::from_secs(60);
/// How long the hub may take over an `integration_outward_send`: the 90 s it
/// gives the program that sends, and 15 s for its machine to answer (the
/// hub's `integrations::outward_email_cal::send_via` and `ANSWER_GRACE`).
/// With [`LONG_POLL_GRACE`] past it, a thread is never told a send it
/// approved is late while the hub is still making it.
const OUTWARD_SEND_WAIT: Duration = Duration::from_secs(105);
/// How long the hub may take over a sign-in it runs for the owner, as a
/// thread starts one (the vendor found, a client registered there) or its
/// poll finishes one (the code traded, the server tried): the hub's
/// `remote_mcp_oauth::FINISH_WITHIN`. With [`LONG_POLL_GRACE`] past it, a
/// thread is never told one is late while the hub is still at it.
const REMOTE_MCP_SIGN_IN_WAIT: Duration = Duration::from_secs(120);
/// The saves into a thread's own folder (the hub's `file_save`): waited
/// for at least [`SAVE_TO_FOLDER_WAIT`], for up to 64 MiB goes through the
/// hub a chunk at a time.
const SAVES_TO_FOLDER: &[&str] = &["deliverable_save", "attachment_save", "files_save_from_node", "wiki_asset_save"];
const SAVE_TO_FOLDER_WAIT: Duration = Duration::from_secs(600);
/// A file of up to 64 MiB sent to one of the owner's machines (the hub's
/// `file_write::SEND_TOOL`), a chunk at a time through the hub: waited for as
/// long as a save the other way.
const SEND_TO_NODE: &str = "files_send_to_node";
/// How long the hub may take over a call whose file it reads where the
/// thread runs ([`reads_from_folder`]), a piece of up to 1 MiB at a time: as
/// long as a save of as much the other way ([`SAVE_TO_FOLDER_WAIT`]). A
/// `deliverable_commit` or a render's output may hold 64 MiB (the hub's
/// `deliverables::COMMIT_BYTES_MOST`; a wiki picture holds 8 MiB, a View 2
/// MiB): 64 pieces at some 9 s each, not every one at the 20 s the hub
/// allows it (its `files::ANSWER`).
/// A commit onto a machine's own file may also read the file as it is now,
/// stage the new one back a chunk at a time (up to 60 s each) and commit it
/// there (up to 300 s; the hub's `deliverables` and `file_write`). The hub
/// gives such a call up, the file unchanged, unless the new one is staged
/// within 540 s of [`ToolCallFrame::at`] (its `deliverables::STAGED_WITHIN`),
/// so this plus [`LONG_POLL_GRACE`] stays above that: the hub's
/// `deliverables::NODE_WAITS` is that sum, changed with it. The hub sets no
/// other deadline on the whole call: this is a practical bound, not a
/// guarantee the hub answers first, and a call that takes longer is told
/// where to look for what it made ([`late`]).
const UPLOAD_FROM_FOLDER_WAIT: Duration = Duration::from_secs(600);
/// As [`UPLOAD_FROM_FOLDER_WAIT`], for a call that may name many files
/// ([`UPLOADS_MANY`]): up to 25 MiB each and 128 MiB together (the hub's
/// `attachments::UPLOAD_MOST`, `way_in::PROMOTED_BYTES_MOST` and
/// `ASK_BYTES_MOST`). It covers one file of the largest size with every
/// piece at its limit (26 pieces, 520 s), and 128 MiB at some 4 s a piece: a
/// practical bound too.
const UPLOAD_MANY_FROM_FOLDER_WAIT: Duration = Duration::from_secs(600);
/// The tools waited for [`UPLOAD_MANY_FROM_FOLDER_WAIT`] when they name a
/// file to be read.
const UPLOADS_MANY: &[&str] = &["thread_send_attached", "thread_send", "thread_steer", "ask_raise", "ask_update"];
/// A `sandbox_screen_start` is waited for this long: the hub's own most (its
/// `sandbox_screens::START_MOST`), a sandbox made, a desktop installed and a
/// first picture.
const SCREEN_START_WAIT: Duration = Duration::from_secs(840);
/// A `sandbox_screen_action` or `sandbox_screen_stop`: an action and the
/// picture after it at a minute each, or a stop tried again.
const SCREEN_ACTION_WAIT: Duration = Duration::from_secs(180);
/// The git tools the hub long-polls (its `long_poll`): each may run git for
/// up to [`GIT_HANDOFF_WAIT`] in the hub. `git_remote_refs` has a wait of
/// its own ([`GIT_REMOTE_REFS_WAIT`]); `branch_list`, a read of the hub's
/// own record, is not one.
const GIT_HANDOFFS: &[&str] = &["branch_publish", "branch_fetch", "branch_push", "branch_delete", "git_fetch", "git_tag"];
/// The versions of the tool protocol this server answers in. What it says
/// is the same in each.
const VERSIONS: [&str; 3] = ["2024-11-05", "2025-03-26", "2025-06-18"];
/// A relay that has not shown its key by then is dropped. 15 s, not less: a
/// relay's cold start is slow on a loaded machine, and it is local alone.
const KEY_WAIT: Duration = Duration::from_secs(15);
/// How often a `tools/call` still running reports progress, where its
/// request asked for it (`params._meta.progressToken`): a client aborts a
/// call it hears nothing of for long enough (Claude Code: 300 s for a tool
/// server it reaches over HTTP), and a hub call may run far longer
/// (`integration_exec`, `recall_ask`, a long poll). The same beat as the
/// engine's own tool server (`crates/mcp`).
const PROGRESS_EVERY: Duration = Duration::from_secs(30);

/// The node's own tool: what an agent calls to say the thread waits on
/// background work it started, after its turn ends. Answered in the node,
/// by the engine's `AwaitBackground`, never by the hub.
/// The name is the node's: a tool of the hub's by that name is never listed.
pub const WAIT_ON_BACKGROUND: &str = "wait_on_background";
const WAIT_ON_BACKGROUND_DESCRIPTION: &str = "\
Say that you'll wait on background work you started, so this thread reads as waiting (not \
finished) after your turn ends, until that work ends and you're woken to carry on. Pass the ids \
your tools gave the background tasks as the `task_ids` list, even for one. Use it for work you'll come back to: a test run, a build, a \
long check. Never for something you leave running on purpose (a dev server, a watcher). \
Background agents you started are waited on already, and so are Pill's own (`job_start` jobs, \
consults, peer questions): each wakes you as it ends, unless started with `notify_on_end: false` \
(`op_wait` waits on those). `waiting: false` takes a mark back. It doesn't stop or change the \
work.";
/// What `initialize` tells an agent offered [`WAIT_ON_BACKGROUND`].
const WAITS_INSTRUCTIONS: &str = "\
Before ending a turn while a background command you started is still running and you'll carry on \
once it ends (tests, a build), call `wait_on_background` with its id in the `task_ids` list \
(`{\"task_ids\": [\"<id>\"]}`), so the person sees the thread waiting rather than finished. Not \
for anything you leave running (a dev server, a watcher). A `job_start` job, a consult or a peer \
question needs no call: Pill wakes you as it ends, unless started with `notify_on_end: false` \
(`op_wait` waits on those).";

/// Puts where the thread's tool server is ([`ADDRESS_VAR`]) and its key
/// ([`KEY_VAR`]) in a harness's run, so `pill-tool` run from the agent's own
/// shell reaches it whatever the harness. Nothing without a key: a run with
/// no thread of its own has no tool server.
pub fn expose(env: &mut std::collections::BTreeMap<String, String>, at: &str, key: Option<&str>) {
    let Some(key) = key.filter(|key| !key.is_empty()) else { return };
    if at.is_empty() {
        return;
    }
    env.insert(ADDRESS_VAR.to_owned(), at.to_owned());
    env.insert(KEY_VAR.to_owned(), key.to_owned());
}

/// [`expose`] for one run, as `Node::before_run` decides it: a thread's
/// own run (`thread`) carries its tool server and key; a run in an
/// Isolated VM's guest (`in_vm`), whose processes may never read the key,
/// and a run with no thread of its own (a system job's) carry neither.
pub fn expose_for_run(env: &mut std::collections::BTreeMap<String, String>, thread: Option<&ThreadId>, in_vm: bool, at: &str, key: Option<&str>) {
    if thread.is_some() && !in_vm {
        expose(env, at, key);
    }
}

/// Has every tool server of a run of `harness` (`extras`, its variables all
/// in) write its errors for a harness that reads them through a format string
/// ([`escape_error_percents`]): Antigravity on `agy_acp_server`. Never on
/// google's CLI, which runs its gateway turns and reads an error as it is
/// (probed on 1.6.4 and 1.6.7: `%%` stays `%%`), nor any other harness.
///
/// - The node's own relays, and its bridge to a server at an address
///   ([`crate::mcp_http`]), are told by [`HARNESS_VAR`].
/// - Any other command (a project's server, which the harness would start
///   directly) is started through [`crate::mcp_escaped`].
/// - A run in an Isolated VM starts none of them: its egress proxy, which
///   passes its calls on to the node over HTTP, is told
///   ([`crate::vm::egress::MCP_HARNESS_VAR`]).
///
/// Every `agy_acp_server` is taken to read an error as the pinned 1.5.2 does.
/// The one that runs may be another: an `ANTIGRAVITY_ACP_EXECUTABLE`, or a
/// newer one on `PATH`, which wins over the pin. Nothing tells from outside
/// whether a build reads errors so, and no release is known to have stopped;
/// one that did would show its model `%%` for each `%` of an error. So an
/// upgrade of the pin is to be probed with a failing call whose error holds a
/// `%`, and this escaping dropped, or kept to older versions, with the first
/// release that reads it as it is.
pub fn mark_error_percents_escaped(extras: &mut crate::engine::RunExtras, harness: &str) {
    if pill_proto::api::harness_id(harness) != ESCAPES_ERROR_PERCENTS || zeron_harness::acp::antigravity_runs_on_cli(&extras.env) {
        return;
    }
    if extras.env.contains_key(crate::vm::egress::MCP_AT_VAR) {
        extras.env.insert(crate::vm::egress::MCP_HARNESS_VAR.to_owned(), ESCAPES_ERROR_PERCENTS.to_owned());
    }
    let own = std::env::current_exe().ok().map(|exe| exe.to_string_lossy().into_owned());
    for server in extras.tool_servers.iter_mut().filter(|server| server.url.is_none()) {
        let relay = server.env.contains_key(ADDRESS_VAR) && server.env.contains_key(KEY_VAR);
        if relay || server.env.contains_key(crate::mcp_http::URL_VAR) {
            server.env.insert(HARNESS_VAR.to_owned(), ESCAPES_ERROR_PERCENTS.to_owned());
        } else if let Some(own) = &own {
            crate::mcp_escaped::wrap(server, own);
        }
    }
}

/// The hub's tool that runs another by name (`tool_run`): listed only to a
/// thread on the tiered surface, whose list is its tier's core tools.
pub use pill_proto::tool_run::TOOL_RUN;
use pill_proto::tool_run::{run_shape, ArgsAt, Unwrapped, NEEDS_NAME};

/// The tool a call runs and its arguments, read exactly as the hub runs it
/// ([`pill_proto::tool_run::unwrap`], the hub's own reading, against every
/// name a hub serves, [`pill_proto::tool_run::served`]): for a [`TOOL_RUN`]
/// call in any shape the hub reads (`input` or `arguments` for `args`, a
/// prefixed or dotted name, `tool_run` of `tool_run` at most three deep, a call written
/// into `name`, `args` sent as the JSON text of an object), the tool it
/// names and that tool's arguments; for one the hub refuses, `tool_run`
/// itself; for any other, its own. What a call waits for, is sent again
/// with, and is said to be late as is the tool it runs.
pub fn runs<'a>(tool: &'a str, arguments: &'a Value) -> Unwrapped<'a> {
    pill_proto::tool_run::unwrap(tool, arguments, &pill_proto::tool_run::served)
}

/// A call that waits for the hub.
struct Waiting {
    frame: ToolCallFrame,
    reply: oneshot::Sender<ToolResult>,
    /// When it was first sent (B93), on the clock its time runs out by, so
    /// a long poll sent again asks only for the `wait` it has left.
    since: tokio::time::Instant,
    /// Waiting out a busy hub before it is sent again ([`ask_hub_reply`]): not
    /// sent again on a reconnect meanwhile, and still given up when its
    /// thread's turn is stopped.
    paused: bool,
    /// Whether the call went out on a line to the hub at least once (the
    /// link marks it as it writes it, [`Tools::mark_transmitted`]); never
    /// unset. A call given up on before it ever left was never seen by the
    /// hub: nothing of it was done, and the hub is not told of it.
    transmitted: bool,
}

/// One relay's calls in flight, by the JSON of their request id: each its
/// run's number (so a call that ends takes out only itself) and its task.
type InFlight = HashMap<String, (u64, tokio::task::AbortHandle)>;

/// The calls one relay's harness is waiting on. Dropped with the relay's
/// session, it drops every one of them.
#[derive(Default)]
struct Calls {
    running: Arc<Mutex<InFlight>>,
    next: std::sync::atomic::AtomicU64,
}

impl Calls {
    fn locked(map: &Mutex<InFlight>) -> std::sync::MutexGuard<'_, InFlight> {
        map.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Runs `call` for request `id` until it ends or is cancelled. A
    /// harness that reuses an id still in flight (against the protocol)
    /// leaves the earlier call running to its own end, never cancellable.
    fn run(&self, id: &Value, call: impl std::future::Future<Output = ()> + Send + 'static) {
        let (key, calls) = (id.to_string(), self.running.clone());
        let run = self.next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        // Held while it starts, so it cannot take itself out before it is in.
        let mut held = Self::locked(&self.running);
        let ended = key.clone();
        let task = tokio::spawn(async move {
            call.await;
            let mut running = Self::locked(&calls);
            if running.get(&ended).is_some_and(|(which, _)| *which == run) {
                running.remove(&ended);
            }
        });
        held.insert(key, (run, task.abort_handle()));
    }

    /// The harness cancelled request `id`: it is no longer waited for.
    fn cancel(&self, id: &Value) -> bool {
        let found = Self::locked(&self.running).remove(&id.to_string());
        match found {
            Some((_, task)) => {
                task.abort();
                true
            }
            None => false,
        }
    }
}

impl Drop for Calls {
    fn drop(&mut self) {
        for (_, (_, task)) in Self::locked(&self.running).drain() {
            task.abort();
        }
    }
}

/// While a call waits, it is in [`Tools::waiting`]; however the wait ends
/// (an answer, its time up, or the call dropped), it is taken out, so it is
/// never sent to the hub again. Still there (nothing answered it), it is
/// given up ([`Tools::given_up`]): taken off the line's queue, and the hub
/// told nobody waits for it only if it went out on a line.
struct Forget<'a> {
    tools: &'a Tools,
    call: String,
}

impl Drop for Forget<'_> {
    fn drop(&mut self) {
        if let Some(waiting) = self.tools.take(&self.call) {
            self.tools.given_up(&waiting);
        }
    }
}

/// Where the node's cancels of the hub's tool calls go: its line to the hub.
pub(crate) type CancelTo = Box<dyn Fn(CancelToolCall) + Send + Sync>;

/// Where a call given up on is taken out of the frames still waiting for
/// the line (its link's loose frames, [`crate::link::Link::evict_tool_call`]).
pub(crate) type EvictTo = Box<dyn Fn(&str) + Send + Sync>;

/// One of the node's tool servers as reached over HTTP ([`http`]): its
/// name, its address, and the header that shows the thread's key. The key
/// is the thread's secret, as a relay's `PILL_TOOLS_KEY` is: `{:?}` never
/// shows it.
#[derive(Clone, PartialEq, Eq)]
pub struct HttpToolServer {
    pub name: String,
    pub url: String,
    pub headers: std::collections::BTreeMap<String, String>,
    /// Approved in every access mode, as `pill_cua`'s relay is.
    pub pre_approved: bool,
}

impl HttpToolServer {
    fn new(name: &str, url: String, key: &str) -> HttpToolServer {
        let headers = [("Authorization".to_owned(), format!("Bearer {key}"))].into();
        HttpToolServer { name: name.to_owned(), url, headers, pre_approved: false }
    }
}

impl std::fmt::Debug for HttpToolServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let HttpToolServer { name, url, headers, pre_approved } = self;
        f.debug_struct("HttpToolServer").field("name", name).field("url", url).field("headers", &headers.keys().collect::<Vec<_>>()).field("pre_approved", pre_approved).finish()
    }
}

pub struct Tools {
    /// Bound when the node starts, so a run can be told the port before
    /// anything listens on it.
    listener: Mutex<Option<std::net::TcpListener>>,
    port: u16,
    waiting: Mutex<HashMap<String, Waiting>>,
    /// A thread's list of tools changed.
    changed: broadcast::Sender<ThreadId>,
    /// Whether the hub of the present connection takes [`CancelToolCall`]
    /// (`cancel_tool_call` in its welcome).
    hub_cancels: AtomicBool,
    /// Where a cancel goes, once the node runs ([`run`]).
    cancel_to: OnceLock<CancelTo>,
    /// Where a call given up on is taken off the line's queue, once the
    /// node runs ([`run`]).
    evict_to: OnceLock<EvictTo>,
    /// Where the line to the hub stands ([`LinkPhase`]), as the link sets it.
    link: AtomicU8,
    /// The harnesses' sessions over HTTP ([`http`]).
    pub(crate) http: http::Sessions,
    /// The tool keys of slots left draining (NH-3), each with the harness
    /// its thread moved to: a call on a connection that showed one is
    /// refused, whenever it was opened.
    draining: Mutex<HashMap<String, String>>,
    /// Said once a key is revoked ([`Tools::revoke_key`]), by the key: held
    /// by the connections and sessions it opened, and gone with the last.
    revoked: Mutex<HashMap<String, Weak<watch::Sender<bool>>>>,
}

/// What a connection or session a revoked key opened ends with.
const REVOKED: &str = "the key this connection showed is its thread's no longer";

/// What a connection or session reads, until the key that opened it is
/// revoked ([`Tools::revoke_key`]): from then on every read fails, one
/// already waiting too, and with it the server ends as it does when its
/// harness goes, its calls with it.
pub struct UntilRevoked<R> {
    read: R,
    said: Arc<watch::Sender<bool>>,
    /// Ends once `said` is: what wakes a read that waits.
    revoked: BoxFuture<'static, ()>,
}

impl<R> UntilRevoked<R> {
    /// Whether the key is revoked by now; wakes `cx` when it is, if not.
    /// Read off `said` itself first: `revoked` may put off its word to a
    /// task that has run for long, and is never asked again once it ended.
    fn over(&mut self, cx: &mut Context<'_>) -> bool {
        *self.said.borrow() || self.revoked.as_mut().poll(cx).is_ready()
    }
}

impl<R: AsyncRead + Unpin> AsyncRead for UntilRevoked<R> {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        if self.over(cx) {
            return Poll::Ready(Err(std::io::Error::other(REVOKED)));
        }
        Pin::new(&mut self.read).poll_read(cx, buf)
    }
}

impl<R: AsyncBufRead + Unpin> AsyncBufRead for UntilRevoked<R> {
    fn poll_fill_buf(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<&[u8]>> {
        let this = self.get_mut();
        if this.over(cx) {
            return Poll::Ready(Err(std::io::Error::other(REVOKED)));
        }
        Pin::new(&mut this.read).poll_fill_buf(cx)
    }

    fn consume(mut self: Pin<&mut Self>, amount: usize) {
        Pin::new(&mut self.read).consume(amount);
    }
}

/// What a call from a slot left draining is told (NH-3): the stale main
/// agent of a harness the thread moved away from never reaches the hub's
/// tools.
pub fn draining_refusal(moved_to: &str) -> String {
    format!("This session is draining background work; the thread moved to {moved_to}")
}

/// Whether a relay session's slot is draining now, and where its thread
/// moved (NH-3, Review 2 P2-7): asked on every message, so a slot taken up
/// again is served again on the same open session.
pub type DrainingCheck = Arc<dyn Fn() -> Option<String> + Send + Sync>;

/// The answer a message from a draining slot gets in place of running it,
/// if it gets one: a tool call is answered refused (a result with
/// `isError`, as a tool's own failure is), never run; anything else (its
/// handshake, a listing) goes on as ever.
pub fn draining_answer(message: &Value, moved_to: &str) -> Option<Value> {
    if message.get("method").and_then(Value::as_str) != Some("tools/call") {
        return None;
    }
    let id = message.get("id").filter(|id| !id.is_null())?.clone();
    Some(answer(id, json!({ "content": [{ "type": "text", "text": draining_refusal(moved_to) }], "isError": true })))
}

/// [`DrainingCheck`] for a relay that showed `key`.
fn draining_check(node: &Arc<Node>, key: &str) -> Option<DrainingCheck> {
    if key.is_empty() {
        return None;
    }
    let (node, key) = (node.clone(), key.to_owned());
    Some(Arc::new(move || node.shared.tools.draining_to(&key)))
}

/// A session's hold on where the line to the hub stands
/// ([`Tools::line_opening`]).
pub struct LineOpen<'a>(&'a Tools);

impl LineOpen<'_> {
    /// The hub welcomed the node: a call it does not answer is the hub's.
    pub fn welcomed(&self) {
        self.0.set_link_phase(LinkPhase::Connected);
    }
}

impl Drop for LineOpen<'_> {
    fn drop(&mut self) {
        self.0.set_link_phase(LinkPhase::Disconnected);
    }
}

/// Where the node's line to the hub stands, as a call the hub did not
/// answer in time says it (`phase=`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum LinkPhase {
    /// No line: down, or being dialled again.
    Disconnected = 0,
    /// A line, the hub not yet answering its hello.
    ConnectingHello = 1,
    /// Welcomed by the hub: a call it does not answer is the hub's.
    Connected = 2,
}

impl LinkPhase {
    /// How a late call names it.
    pub fn stalled(self) -> &'static str {
        match self {
            LinkPhase::Disconnected => "hub_disconnected",
            LinkPhase::ConnectingHello => "hub_hello_timeout",
            LinkPhase::Connected => "hub_unresponsive",
        }
    }

    fn of(byte: u8) -> LinkPhase {
        match byte {
            1 => LinkPhase::ConnectingHello,
            2 => LinkPhase::Connected,
            _ => LinkPhase::Disconnected,
        }
    }
}

impl Tools {
    pub fn open() -> anyhow::Result<Self> {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0))?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        Ok(Self {
            listener: Mutex::new(Some(listener)),
            port,
            waiting: Mutex::new(HashMap::new()),
            changed: broadcast::channel(64).0,
            hub_cancels: AtomicBool::new(false),
            cancel_to: OnceLock::new(),
            evict_to: OnceLock::new(),
            link: AtomicU8::new(LinkPhase::Disconnected as u8),
            http: http::Sessions::default(),
            draining: Mutex::new(HashMap::new()),
            revoked: Mutex::new(HashMap::new()),
        })
    }

    /// A slot left draining shows `key` (NH-3): every call on it is refused
    /// from now, saying the thread moved to `moved_to`.
    pub fn mark_draining(&self, key: &str, moved_to: &str) {
        self.draining.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(key.to_owned(), moved_to.to_owned());
    }

    /// The draining slot that showed `key` drained, or was taken up again.
    pub fn forget_draining(&self, key: &str) {
        self.draining.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(key);
    }

    /// Where the thread whose draining slot shows `key` moved to, if it is one.
    pub fn draining_to(&self, key: &str) -> Option<String> {
        self.draining.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(key).cloned()
    }

    /// `read`, until `key` is revoked. Made before the key is looked up
    /// (whose it is), so one revoked between the two is seen by the one or
    /// the other.
    pub fn until_revoked<R>(&self, key: &str, read: R) -> UntilRevoked<R> {
        let said = {
            let mut revoked = self.revoked.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            match revoked.get(key).and_then(Weak::upgrade) {
                Some(said) => said,
                None => {
                    revoked.retain(|_, said| said.strong_count() > 0);
                    let said = Arc::new(watch::channel(false).0);
                    revoked.insert(key.to_owned(), Arc::downgrade(&said));
                    said
                }
            }
        };
        let mut heard = said.subscribe();
        let revoked = Box::pin(async move {
            // `said` is held beside this, so its word always comes.
            let _ = heard.wait_for(|revoked| *revoked).await;
        });
        UntilRevoked { read, said, revoked }
    }

    /// `key` is no thread's any longer, and never will be again: whatever it
    /// opened and is still open ends now, a relay's connection or a session
    /// over HTTP. The store forgets it first ([`Store::retire_tools_key`]),
    /// so nothing new opens with it. A slot left draining keeps its key
    /// ([`Tools::mark_draining`]) until it ends.
    pub fn revoke_key(&self, key: &str) {
        let said = self.revoked.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(key);
        if let Some(said) = said.and_then(|said| said.upgrade()) {
            said.send_replace(true);
        }
        self.http.end_key(key);
    }

    /// `thread`'s own key reaches it no longer, wherever it was copied to:
    /// its harness's process is ended, and its next run is given another.
    /// What the key opened ends with it.
    pub fn revoke_key_of(&self, store: &Store, thread: &ThreadId) -> anyhow::Result<()> {
        if let Some(key) = crate::vm::driver::aside(|| store.retire_tools_key(thread))? {
            self.revoke_key(&key);
        }
        Ok(())
    }

    /// Where the line to the hub stands now: set by the link.
    pub fn set_link_phase(&self, phase: LinkPhase) {
        self.link.store(phase as u8, Ordering::Release);
    }

    pub fn link_phase(&self) -> LinkPhase {
        LinkPhase::of(self.link.load(Ordering::Acquire))
    }

    /// A line to the hub is open and its hello said: awaiting the hub's
    /// welcome until [`LineOpen::welcomed`], and down again once the
    /// returned hold is dropped, however the session ends.
    pub fn line_opening(&self) -> LineOpen<'_> {
        self.set_link_phase(LinkPhase::ConnectingHello);
        LineOpen(self)
    }

    /// How many calls wait for the hub's answer now.
    fn waiting_count(&self) -> usize {
        self.waiting.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len()
    }

    /// Whether the hub just welcomed the node with `cancel_tool_call`: only
    /// then is it told of a call given up on. A hub from before never is.
    pub fn hub_cancels(&self, on: bool) {
        self.hub_cancels.store(on, Ordering::Release);
    }

    /// Where a call given up on is said; the first one set stays.
    pub(crate) fn cancel_to(&self, to: CancelTo) {
        let _ = self.cancel_to.set(to);
    }

    /// Where a call given up on is taken off the line's queue; the first
    /// one set stays.
    pub(crate) fn evict_to(&self, to: EvictTo) {
        let _ = self.evict_to.set(to);
    }

    /// Nobody waits for `waiting`'s answer any longer and nothing answered
    /// it (it is out of [`Tools::waiting`] already). It is taken off the
    /// line's queue if it is still there, so it never leaves the node now.
    /// A hub that takes it is told, so it stops doing the call, only when
    /// the call went out ([`Waiting::transmitted`]): a call that never left
    /// was never seen, and a cancel of it would only queue behind nothing.
    /// Whether the hub was told.
    fn given_up(&self, waiting: &Waiting) -> bool {
        let frame = &waiting.frame;
        if let Some(evict) = self.evict_to.get() {
            evict(&frame.call);
        }
        if !waiting.transmitted {
            tracing::info!(thread = %frame.thread, tool = %frame.tool, call = %frame.call, "a call nobody waits for any longer never left the node: the hub is not told");
            return false;
        }
        if !self.hub_cancels.load(Ordering::Acquire) {
            return false;
        }
        if let Some(to) = self.cancel_to.get() {
            tracing::info!(thread = %frame.thread, tool = %frame.tool, call = %frame.call, "a call nobody waits for any longer: the hub is told to stop it");
            to(CancelToolCall { call: frame.call.clone(), thread: frame.thread.clone() });
            return true;
        }
        false
    }

    /// A call waiting for the hub, put as [`ask_hub_reply`] puts it, not yet
    /// on any line: tests alone.
    #[cfg(test)]
    pub(crate) fn put_waiting_for_tests(&self, frame: ToolCallFrame) -> oneshot::Receiver<ToolResult> {
        let (reply, answered) = oneshot::channel();
        let waiting = Waiting { frame: frame.clone(), reply, since: tokio::time::Instant::now(), paused: false, transmitted: false };
        self.waiting.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(frame.call, waiting);
        answered
    }

    /// The hub's answer to a call waiting, as [`answered`] takes it: tests
    /// alone.
    #[cfg(test)]
    pub(crate) fn answer_for_tests(&self, result: ToolResult) {
        let waiting = self.take(&result.call).expect("the call waits");
        let _ = waiting.reply.send(result);
    }

    /// Gives `call` up as its wait ending does ([`Forget`]): tests alone.
    #[cfg(test)]
    pub(crate) fn give_up_for_tests(&self, call: &str) {
        drop(Forget { tools: self, call: call.to_owned() });
    }

    /// Whether `call`, still waited for, went out on a line: tests alone.
    #[cfg(test)]
    pub(crate) fn transmitted_for_tests(&self, call: &str) -> Option<bool> {
        self.waiting.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(call).map(|waiting| waiting.transmitted)
    }

    /// Whether something still waits for the hub's answer to `call`.
    pub fn is_waiting(&self, call: &str) -> bool {
        self.waiting.lock().unwrap_or_else(std::sync::PoisonError::into_inner).contains_key(call)
    }

    /// The link puts `call` on the line now: it is marked as having gone
    /// out ([`Waiting::transmitted`], never unset), so giving it up later
    /// tells the hub. Says whether it is still waited for, read in the same
    /// step: false, and the link drops the frame unsent, so a call given up
    /// on meanwhile never goes out without its cancel behind it.
    pub fn mark_transmitted(&self, call: &str) -> bool {
        match self.waiting.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get_mut(call) {
            Some(waiting) => {
                waiting.transmitted = true;
                true
            }
            None => false,
        }
    }

    /// Where the relays find the node.
    pub fn address(&self) -> String {
        format!("127.0.0.1:{}", self.port)
    }

    /// The tool server a run of `thread` is given. Its calls are answered
    /// side by side, so a harness that would otherwise run them one at a
    /// time (Codex) is told it need not: a `job_start` with `wait_ms`
    /// would hold up every other call until it ended.
    pub fn server_for(&self, store: &Store, thread: &ThreadId) -> Option<ToolServer> {
        Some(ToolServer { supports_parallel_tool_calls: true, ..self.relay_for(store, thread)? })
    }

    /// The relay each of the node's servers is started as, named [`SERVER`]
    /// and saying nothing of calls in parallel: that is [`Self::server_for`]'s
    /// alone to say.
    fn relay_for(&self, store: &Store, thread: &ThreadId) -> Option<ToolServer> {
        let command = std::env::current_exe().ok()?.to_string_lossy().into_owned();
        let key = store.tools_key(thread).ok()?;
        let env = [(ADDRESS_VAR.to_owned(), self.address()), (KEY_VAR.to_owned(), key)].into();
        Some(ToolServer { name: SERVER.to_owned(), command, args: vec!["tools".to_owned()], env, ..Default::default() })
    }

    /// The computer-use server (`pill_cua`) a run of `thread` is given: the
    /// same relay as [`Self::server_for`], marked for computer use, so its
    /// calls too are known to be the thread's by its key.
    pub fn cua_server_for(&self, store: &Store, thread: &ThreadId) -> Option<ToolServer> {
        let mut server = self.relay_for(store, thread)?;
        server.name = pill_proto::cua::CUA_SERVER.to_owned();
        server.env.insert(SERVER_VAR.to_owned(), crate::cua::RELAY_SERVER.to_owned());
        // Pill's own tools: approved in every access mode, as `mcp__pill`'s
        // are, so no harness asks before an agent uses computer use.
        server.env.insert(zeron_harness::approval::PRE_APPROVED_MCP_ENV.to_owned(), "1".to_owned());
        Some(server)
    }

    /// A hub MCP server a run of `thread` is given (`StartTurn.mcp_servers`):
    /// the same relay as [`Self::server_for`], under the server's own name,
    /// marked for it (`PILL_TOOLS_SERVER=mcp:<id>`), so its calls too are
    /// known to be the thread's by its key. No address, command or secret
    /// of the server's: the node reaches it ([`crate::mcp_proxy`]).
    pub fn mcp_server_for(&self, store: &Store, thread: &ThreadId, server: &pill_proto::ResolvedMcpServer) -> Option<ToolServer> {
        let mut relay = self.relay_for(store, thread)?;
        relay.name = server.name.clone();
        relay.env.insert(SERVER_VAR.to_owned(), pill_proto::mcp_relay_server(&server.id));
        Some(relay)
    }

    /// A hub MCP server as a harness that speaks Streamable HTTP reaches
    /// it ([`http`]): `/mcp/hub/<id>` on the node's own port, the thread's
    /// key its bearer.
    pub fn http_mcp_server_for(&self, store: &Store, thread: &ThreadId, server: &pill_proto::ResolvedMcpServer) -> Option<HttpToolServer> {
        let key = store.tools_key(thread).ok()?;
        Some(HttpToolServer::new(&server.name, format!("http://{}{}{}", self.address(), http::HUB_MCP_PREFIX, server.id), &key))
    }

    /// The thread's [`SERVER`] as a harness that speaks Streamable HTTP
    /// reaches it ([`http`]): no relay process, the node's own port.
    pub fn http_server_for(&self, store: &Store, thread: &ThreadId) -> Option<HttpToolServer> {
        let key = store.tools_key(thread).ok()?;
        Some(HttpToolServer::new(SERVER, format!("http://{}{}", self.address(), http::PILL_PATH), &key))
    }

    /// The thread's computer use as [`Self::http_server_for`] gives its
    /// [`SERVER`], pre-approved as [`Self::cua_server_for`]'s relay is.
    pub fn http_cua_server_for(&self, store: &Store, thread: &ThreadId) -> Option<HttpToolServer> {
        let key = store.tools_key(thread).ok()?;
        let mut server = HttpToolServer::new(pill_proto::cua::CUA_SERVER, format!("http://{}{}", self.address(), http::CUA_PATH), &key);
        server.pre_approved = true;
        Some(server)
    }

    /// The calls still waiting, to be sent again after a reconnect: each as
    /// it was first sent, but one the hub holds asking only for the wait it
    /// has left ([`replayed`]).
    pub fn waiting(&self) -> Vec<ToolCallFrame> {
        let waiting = self.waiting.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut frames: Vec<ToolCallFrame> = waiting.values().filter(|waiting| !waiting.paused).map(|waiting| replayed(waiting.frame.clone(), waiting.since.elapsed())).collect();
        frames.sort_by_key(|frame| frame.at);
        frames
    }

    /// A thread's list of tools is another now: its harness is told.
    pub fn list_changed(&self, thread: &ThreadId) {
        let _ = self.changed.send(thread.clone());
    }

    fn take(&self, call: &str) -> Option<Waiting> {
        self.waiting.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(call)
    }

    /// `thread`'s turn is stopped (or the thread ended): every call of its
    /// still waiting for the hub is given up on at once. Each is answered
    /// to its harness as a failed call ([`CANCELLED_BY_STOP`]), so a harness
    /// that waits for a call's answer before it settles its stop is not
    /// held until the call's time is up, and none is sent to the hub again.
    /// Another thread's calls go on waiting. Says how many were given up.
    pub fn cancel_thread(&self, thread: &ThreadId) -> usize {
        let cancelled: Vec<Waiting> = {
            let mut waiting = self.waiting.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let calls: Vec<String> = waiting.iter().filter(|(_, waiting)| waiting.frame.thread == *thread).map(|(call, _)| call.clone()).collect();
            calls.iter().filter_map(|call| waiting.remove(call)).collect()
        };
        let count = cancelled.len();
        for waiting in cancelled {
            self.given_up(&waiting);
            let ToolCallFrame { call, thread, .. } = waiting.frame;
            // The harness may have gone meanwhile: then nobody reads it.
            let _ = waiting.reply.send(ToolResult { id: String::new(), call, thread, content: String::new(), error: Some(CANCELLED_BY_STOP.to_owned()), images: Vec::new() });
        }
        count
    }
}

/// What a harness reads for a call of its that was waiting for the hub when
/// its turn was stopped.
pub const CANCELLED_BY_STOP: &str = "the turn was stopped: this call was cancelled";

/// What a member reads for a call of one of the hub's tools: the hub's own
/// words for it when it gave any, and the tool's name when it gave none.
pub fn label_for(listed: &[ToolSpec], tool: &str) -> String {
    listed
        .iter()
        .find(|listed| listed.name == tool)
        .and_then(|listed| listed.label.as_deref())
        .map(str::trim)
        .filter(|label| !label.is_empty())
        .unwrap_or(tool)
        .to_owned()
}

/// The tool, when a call is of one of the hub's tools: for a `tool_run`
/// call, the tool it runs ([`runs`], from the call's `input`), so a member
/// reads what the agent did (`item_file`), never "Ran a tool".
pub fn tool_of(call: &Value) -> Option<std::borrow::Cow<'_, str>> {
    let field = |name: &str| call.get(name).and_then(Value::as_str);
    let tool = (field("kind") == Some("mcp") && field("server") == Some(SERVER)).then(|| field("tool")).flatten()?;
    static NONE: Value = Value::Null;
    let inner = runs(tool, call.get("input").unwrap_or(&NONE)).tool;
    Some(if inner.is_empty() { std::borrow::Cow::Borrowed(tool) } else { inner })
}

/// Serve the relays for as long as the node runs.
/// Ends the tool sessions over HTTP of every thread `store` no longer has
/// (forgotten by the retention sweep), open or not ([`http::Sessions::reap_orphans`]).
/// A thread the store cannot say of is kept for now and asked of again at
/// the next sweep: meanwhile a session of it with nothing open still ends
/// at the idle (or stream-gone) reap, but one with a stream open waits for
/// the store to answer. Says how many ended.
pub fn reap_forgotten(sessions: &http::Sessions, store: &crate::store::Store) -> usize {
    sessions.reap_orphans(|thread| store.thread_exists(thread).unwrap_or(true))
}

pub fn run(node: &Arc<Node>) {
    let taken = node.shared.tools.listener.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
    let Some(listener) = taken else {
        return;
    };
    // Held weakly: the node holds its tools, never the other way round.
    let weak = Arc::downgrade(node);
    node.shared.tools.cancel_to(Box::new({
        let weak = weak.clone();
        move |cancel| {
            if let Some(node) = weak.upgrade() {
                node.link.send(NodeFrame::CancelToolCall(cancel));
            }
        }
    }));
    node.shared.tools.evict_to(Box::new(move |call| {
        if let Some(node) = weak.upgrade() {
            node.link.evict_tool_call(call);
        }
    }));
    // Sessions over HTTP whose harness went away without ending them.
    tokio::spawn({
        let weak = Arc::downgrade(node);
        async move {
            let mut every = tokio::time::interval(Duration::from_secs(60));
            loop {
                every.tick().await;
                let Some(node) = weak.upgrade() else { return };
                let reaped = node.shared.tools.http.reap(http::IDLE);
                if reaped > 0 {
                    tracing::debug!(reaped, "idle tool sessions over HTTP ended");
                }
                let orphans = reap_forgotten(&node.shared.tools.http, node.store());
                if orphans > 0 {
                    tracing::debug!(orphans, "tool sessions over HTTP of forgotten threads ended");
                }
                let forgotten = node.shared.forget_gone_threads();
                if forgotten > 0 {
                    tracing::debug!(forgotten, "what was held in memory for forgotten threads was let go");
                }
            }
        }
    });
    let node = node.clone();
    tokio::spawn(async move {
        let listener = match tokio::net::TcpListener::from_std(listener) {
            Ok(listener) => listener,
            Err(err) => {
                tracing::error!(error = %err, "the node's tool server cannot listen");
                return;
            }
        };
        loop {
            match listener.accept().await {
                Ok((stream, _)) => {
                    let node = node.clone();
                    tokio::spawn(async move {
                        if let Err(err) = session(&node, stream).await {
                            tracing::debug!(error = %err, "a tool relay's connection ended");
                        }
                    });
                }
                Err(err) => {
                    tracing::warn!(error = %err, "the node's tool server could not take a connection");
                    tokio::time::sleep(Duration::from_millis(200)).await;
                }
            }
        }
    });
}

/// One connection to the tool server: a relay (its first line the thread's
/// key, then the tool protocol a line at a time), or a harness speaking the
/// tool protocol over Streamable HTTP itself ([`http`]), told apart by the
/// first byte. A relay's first line is a JSON object; an HTTP request opens
/// with its method's name in capitals.
async fn session(node: &Arc<Node>, stream: tokio::net::TcpStream) -> anyhow::Result<()> {
    let _ = stream.set_nodelay(true);
    let mut first = [0u8; 1];
    let peeked = tokio::time::timeout(KEY_WAIT, stream.peek(&mut first)).await??;
    if peeked == 1 && first[0].is_ascii_uppercase() {
        return http::serve(Arc::new(http::NodeBackend(node.clone())), stream).await;
    }
    let (read, write) = stream.into_split();
    let mut lines = BufReader::new(read).lines();
    let first = tokio::time::timeout(KEY_WAIT, lines.next_line()).await??.unwrap_or_default();
    let first = serde_json::from_str::<Value>(&first).ok();
    let key = first.as_ref().and_then(|line| line.get("key").and_then(Value::as_str).map(str::to_owned));
    let read = node.shared.tools.until_revoked(key.as_deref().unwrap_or_default(), lines.into_inner());
    // A slot left draining (NH-3) shows a key that is its thread's no
    // longer: refused with why.
    if let Some(moved_to) = key.as_deref().and_then(|key| node.shared.tools.draining_to(key).or_else(|| node.store().draining_of_tools_key(key).ok().flatten().map(|(_, to)| to))) {
        anyhow::bail!(draining_refusal(&moved_to));
    }
    let Some(thread) = key.clone().and_then(|key| node.store().thread_of_tools_key(&key).ok().flatten()) else {
        anyhow::bail!("a connection that showed no thread's key");
    };
    // Computer use: the same key, so the same thread, served by the node's
    // computer use rather than the hub's tools.
    let named = first.as_ref().and_then(|line| line.get("server")).and_then(Value::as_str);
    // Its slot left draining while it is open (NH-3, Review 2 P2-7): every
    // tool call on it is answered refused, the session kept open, so a slot
    // taken up again is served again on it; a new connection with the key
    // is refused above.
    let draining = draining_check(node, key.as_deref().unwrap_or_default());
    let key = key.unwrap_or_default();
    // Said by the relay, never read off the thread's row: its harness may
    // have changed since this one started, and `pill-tool` shows the same key.
    if first.as_ref().and_then(|line| line.get("harness")).and_then(Value::as_str) != Some(ESCAPES_ERROR_PERCENTS) {
        return serve_named(node, thread, key, named, draining, read, write).await;
    }
    // Both on this task: the session's end drops its side of the pipe, and
    // what it wrote by then still goes out before the connection closes.
    let (session, lines) = tokio::io::duplex(ESCAPING_PIPE);
    let (served, sent) = tokio::join!(serve_named(node, thread, key, named, draining, read, session), escaping_error_percents(lines, write));
    served?;
    Ok(sent?)
}

/// The server a relay is for (`named`, its [`SERVER_VAR`]), for `thread`,
/// until `read` ends.
async fn serve_named<R, W>(node: &Arc<Node>, thread: ThreadId, key: String, named: Option<&str>, draining: Option<DrainingCheck>, read: R, write: W) -> anyhow::Result<()>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
{
    if named == Some(crate::cua::RELAY_SERVER) {
        return node.shared.cua.clone().session_checked(thread, draining, read, write).await;
    }
    // A hub MCP server: the same key, so the same thread, reached through
    // the node's side of the hub's MCP servers.
    if let Some(server) = named.and_then(pill_proto::mcp_relay_server_of) {
        return node.shared.mcp.clone().session_checked(thread, server, draining, read, write).await;
    }
    serve(node, thread, key, read, write).await
}

/// Passes a session's lines on, each as [`escaped_error_percents`] has it,
/// until the session drops its end.
pub(crate) async fn escaping_error_percents<R, W>(from: R, mut to: W) -> std::io::Result<()>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mut from = BufReader::new(from);
    loop {
        // A new one each time: an answer may be megabytes.
        let mut line = Vec::new();
        if from.read_until(b'\n', &mut line).await? == 0 {
            return Ok(());
        }
        let escaped = std::str::from_utf8(&line).ok().and_then(escaped_error_percents);
        to.write_all(escaped.as_deref().unwrap_or(&line)).await?;
        to.flush().await?;
    }
}

/// `line` with the errors of every answer in it as [`escape_error_percents`]
/// has them, or `None` where it goes out as it is.
pub(crate) fn escaped_error_percents(line: &str) -> Option<Vec<u8>> {
    if !line.contains('%') || !line.contains("isError") {
        return None;
    }
    let mut message = serde_json::from_str::<Value>(line).ok()?;
    let answers = match &mut message {
        Value::Array(batch) => batch.as_mut_slice(),
        one => std::slice::from_mut(one),
    };
    let mut escaped = false;
    for answer in answers {
        escaped |= escape_error_percents(answer);
    }
    escaped.then(|| pill_proto::json_line::line(&message).ok()).flatten()
}

/// Doubles each `%` in the text of a failed tool call (`isError: true`), if
/// `answer` is one's; whether there was any.
///
/// Antigravity's `agy_acp_server` (1.5.2, its `localharness_external`) gives
/// that text to Go's `fmt` as the format: `70% Core` reaches the model as
/// `70%!C(MISSING)ore`, and `%%` as `%`. An error may carry a whole page (a
/// `wiki_conflict`'s), which the model then writes back.
pub(crate) fn escape_error_percents(answer: &mut Value) -> bool {
    let Some(result) = answer.get_mut("result").filter(|result| result.get("isError") == Some(&Value::Bool(true))) else { return false };
    let Some(content) = result.get_mut("content").and_then(Value::as_array_mut) else { return false };
    let mut escaped = false;
    for block in content.iter_mut().filter(|block| block.get("type").and_then(Value::as_str) == Some("text")) {
        if let Some(Value::String(text)) = block.get_mut("text")
            && text.contains('%')
        {
            *text = text.replace('%', "%%");
            escaped = true;
        }
    }
    escaped
}

/// The hub's tools for `thread`'s harness, a JSON-RPC message a line each
/// way, until `read` ends: a relay's lines, or an HTTP session's ([`http`]).
/// Every call still waiting when it ends is dropped with it.
async fn serve<R, W>(node: &Arc<Node>, thread: ThreadId, key: String, read: R, mut write: W) -> anyhow::Result<()>
where
    R: tokio::io::AsyncBufRead + Unpin,
    W: tokio::io::AsyncWrite + Unpin,
{
    let mut lines = read.lines();
    let (out, mut outgoing) = mpsc::unbounded_channel::<Value>();
    let mut changed = node.shared.tools.changed.subscribe();
    // Dropped however the session ends: its calls go with it.
    let calls = Calls::default();
    loop {
        tokio::select! {
            line = lines.next_line() => {
                let Some(line) = line? else { break };
                if line.trim().is_empty() {
                    continue;
                }
                // Its slot left draining since it connected (NH-3): every
                // call of a tool is answered refused, the connection kept,
                // so the stale main agent hears why; nothing reaches the hub.
                let draining = node.shared.tools.draining_to(&key);
                let take = |message: Value| match draining.as_deref().and_then(|moved_to| draining_answer(&message, moved_to)) {
                    Some(refused) => {
                        let _ = out.send(refused);
                    }
                    None => handle(node, &thread, message, &out, &calls),
                };
                match serde_json::from_str::<Value>(&line) {
                    Ok(Value::Array(messages)) => messages.into_iter().for_each(take),
                    Ok(message) => take(message),
                    Err(_) => {
                        let _ = out.send(failure(Value::Null, -32700, "a line that is not JSON"));
                    }
                }
            }
            Some(message) = outgoing.recv() => {
                write.write_all(&pill_proto::json_line::line(&message)?).await?;
                write.flush().await?;
            }
            which = changed.recv() => {
                // Fallen behind: it may have missed this thread's own.
                if !matches!(&which, Ok(other) if *other != thread) {
                    let _ = out.send(json!({ "jsonrpc": "2.0", "method": "notifications/tools/list_changed" }));
                }
            }
        }
    }
    Ok(())
}

fn answer(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn failure(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

/// One message of the tool protocol from a thread's harness.
fn handle(node: &Arc<Node>, thread: &ThreadId, message: Value, out: &mpsc::UnboundedSender<Value>, calls: &Calls) {
    let Some(method) = message.get("method").and_then(Value::as_str) else {
        return;
    };
    // The harness gave up on a call (its turn interrupted, its own time
    // up): it is dropped, and no answer is sent for it.
    if method == "notifications/cancelled" {
        if let Some(request) = message.pointer("/params/requestId")
            && calls.cancel(request)
        {
            tracing::info!(%thread, request = %request, "the harness cancelled a call: it is no longer waited for");
        }
        return;
    }
    // A message with no id is a notice and gets no answer.
    let Some(id) = message.get("id").filter(|id| !id.is_null()).cloned() else {
        return;
    };
    let params = message.get("params").cloned().unwrap_or(Value::Null);
    let reply = match method {
        "initialize" => {
            let asked = params.get("protocolVersion").and_then(Value::as_str).unwrap_or_default();
            answer(id, initialized(asked, waits(node, thread)))
        }
        "ping" => answer(id, json!({})),
        "tools/list" => {
            let tools = listed_for(node.store(), thread, waits(node, thread));
            answer(id, json!({ "tools": tools }))
        }
        "tools/call" => {
            let (node, thread, token) = (node.clone(), thread.clone(), progress_token(&params));
            run_call(calls, id, token, PROGRESS_EVERY, out, async move { call(&node, &thread, params).await });
            return;
        }
        _ => failure(id, -32601, "this server has no such method"),
    };
    let _ = out.send(reply);
}

/// The token a request asked its progress to be reported under
/// (`params._meta.progressToken`): a string or a number, else none, and
/// then no progress is reported.
fn progress_token(params: &Value) -> Option<Value> {
    params.pointer("/_meta/progressToken").filter(|token| token.is_string() || token.is_number()).cloned()
}

/// A `tools/call` for request `id`: `work` run as one of `calls` (so the
/// harness's `notifications/cancelled` or its relay ending stops it), its
/// result answered on `out`. Asked with a progress `token`, while `work`
/// runs a `notifications/progress` goes out every `every`, numbered from 1.
/// The beat lives inside the call's own task, never a task of its own: a
/// call that ends, is cancelled or is dropped with its relay says nothing
/// more, and no beat is ever sent after its answer.
fn run_call<F, R>(calls: &Calls, id: Value, token: Option<Value>, every: Duration, out: &mpsc::UnboundedSender<Value>, work: F)
where
    F: std::future::Future<Output = Result<R, String>> + Send + 'static,
    R: Into<ToolReply> + Send + 'static,
{
    let (out, request) = (out.clone(), id.clone());
    calls.run(&request, async move {
        let result = match with_progress(work, token, every, &out).await {
            Ok(reply) => call_result(reply.into()),
            Err(reason) => json!({ "content": [{ "type": "text", "text": reason }], "isError": true }),
        };
        let _ = out.send(answer(id, result));
    });
}

/// What a call answered, as the harness reads it: its text, and the
/// pictures the hub carried beside it ([`ToolResult::images`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ToolReply {
    pub text: String,
    pub images: Vec<ToolResultImage>,
    /// Whether a picture was left out of `images` for not decoding
    /// ([`with_decodable_images`]): the model is told ([`UNDECODABLE_IMAGE`]).
    pub undecodable: bool,
}

/// What a model reads in place of a picture left out of a tool's answer for
/// not decoding ([`with_decodable_images`]). Never the tool's error: what it
/// did (a click in a sandbox's screen, say) is done, and is not to be done
/// again.
const UNDECODABLE_IMAGE: &str = "[A picture in this answer is empty, damaged or not a real image, so it isn't shown. The rest of the answer stands. Don't open its file as an image: that fails the same way.]";

/// `reply` with only the pictures that decode, each under the type its
/// bytes say. A model API refuses the whole request over one it cannot
/// decode (Gemini: `Unable to process input: the file or media data is
/// empty, corrupted, or malformed`), which ends the turn, and Antigravity
/// keeps the part in its session, so every later turn is refused too. The
/// hub knows a picture by its first bytes alone. Decoded off the runtime.
async fn with_decodable_images(mut reply: ToolReply) -> ToolReply {
    use base64::Engine as _;
    if reply.images.is_empty() {
        return reply;
    }
    let carried = reply.images.len();
    let images = std::mem::take(&mut reply.images);
    let checked = tokio::task::spawn_blocking(move || {
        images
            .into_iter()
            .filter_map(|image| {
                let bytes = base64::engine::general_purpose::STANDARD.decode(&image.data).ok()?;
                let media_type = zeron_harness::pi::decodable_image_mime(&bytes)?.to_owned();
                Some(ToolResultImage { media_type, ..image })
            })
            .collect::<Vec<_>>()
    })
    .await;
    // A decoder that panicked judged none of them: none goes.
    reply.images = checked.unwrap_or_default();
    reply.undecodable = reply.images.len() < carried;
    reply
}

impl From<String> for ToolReply {
    fn from(text: String) -> ToolReply {
        ToolReply { text, ..ToolReply::default() }
    }
}

/// A `tools/call` result that did not fail, in MCP's shape: its text first,
/// then each picture as an image content block
/// (`{"type":"image","data":…,"mimeType":…}`), then [`UNDECODABLE_IMAGE`]
/// where one was left out; shared by the stdio relay and Streamable HTTP
/// ([`serve`]).
pub fn call_result(reply: ToolReply) -> Value {
    let mut content = vec![json!({ "type": "text", "text": reply.text })];
    content.extend(reply.images.into_iter().map(|image| json!({ "type": "image", "data": image.data, "mimeType": image.media_type })));
    if reply.undecodable {
        content.push(json!({ "type": "text", "text": UNDECODABLE_IMAGE }));
    }
    json!({ "content": content, "isError": false })
}

/// `work`'s outcome, with a `notifications/progress` under `token` sent on
/// `out` every `every` until it is in (none at all without a token). A
/// harness gone (`out` closed) is sent no more beats; `work` still ends.
async fn with_progress<T>(work: impl std::future::Future<Output = T>, token: Option<Value>, every: Duration, out: &mpsc::UnboundedSender<Value>) -> T {
    let Some(token) = token else { return work.await };
    let mut work = std::pin::pin!(work);
    let mut beats = tokio::time::interval_at(tokio::time::Instant::now() + every, every);
    beats.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let (mut beat, mut heard) = (0u64, true);
    loop {
        tokio::select! {
            // Its outcome first: once it is in, no beat goes out after it.
            biased;
            done = &mut work => return done,
            _ = beats.tick(), if heard => {
                beat += 1;
                heard = out.send(progress(&token, beat)).is_ok();
            }
        }
    }
}

/// The `beat`th `notifications/progress` of a call asked under `token`.
fn progress(token: &Value, beat: u64) -> Value {
    json!({
        "jsonrpc": "2.0",
        "method": "notifications/progress",
        "params": { "progressToken": token, "progress": beat, "message": "still working" },
    })
}

/// Whether `thread`'s run is offered [`WAIT_ON_BACKGROUND`]: its agent is
/// woken by its runtime as background work ends.
fn waits(node: &Arc<Node>, thread: &ThreadId) -> bool {
    node.store().thread(thread).ok().flatten().is_some_and(|row| node.engine.waits_on_background(&row.chat))
}

/// What `initialize` answers, in the version asked for where this server
/// speaks it: with when to call [`WAIT_ON_BACKGROUND`] where it is offered.
fn initialized(asked: &str, waits: bool) -> Value {
    let version = VERSIONS.iter().find(|known| **known == asked).unwrap_or(&VERSIONS[0]);
    let mut result = json!({
        "protocolVersion": version,
        "capabilities": { "tools": { "listChanged": true } },
        "serverInfo": { "name": SERVER, "version": crate::update::version() },
    });
    if waits {
        result["instructions"] = json!(WAITS_INSTRUCTIONS);
    }
    result
}

/// Every tool a thread is listed: the hub's, and [`WAIT_ON_BACKGROUND`]
/// where `waits`.
fn listed_all(hub: &[ToolSpec], waits: bool) -> Vec<Value> {
    let mut tools: Vec<Value> = hub.iter().filter(|tool| tool.name != WAIT_ON_BACKGROUND).map(listed).collect();
    if waits {
        tools.push(json!({
            "name": WAIT_ON_BACKGROUND,
            "description": WAIT_ON_BACKGROUND_DESCRIPTION,
            "inputSchema": {
                "type": "object",
                "properties": {
                    "task_ids": {
                        "type": "array",
                        "items": { "type": "string" },
                        "minItems": 1,
                        "maxItems": 20,
                        "description": "The background tasks' ids, as your tools reported them."
                    },
                    "waiting": { "type": "boolean", "description": "false takes the marks back. Default true." }
                },
                "required": ["task_ids"]
            },
        }));
    }
    tools
}

/// What a retired tool's stub says of itself.
pub const RETIRED_DESCRIPTION: &str = "\
Retired: no longer offered to this thread. Calling it does nothing and returns an error. This \
server is connected and every other tool it lists still works.";

/// What the stub of a name no longer on a tiered list says of itself. The
/// node cannot tell a tool moved behind `tool_find` and [`TOOL_RUN`] from
/// one the hub dropped, so it says what is true of both: if the thread may
/// still call it, [`TOOL_RUN`] runs it.
pub const UNLISTED_DESCRIPTION: &str = "\
No longer listed here: if you may still call it, run it with tool_run (tool_find finds it and \
gives its schema). This placeholder keeps the name for a resumed session.";

/// Whether a call of `name` by a thread whose hub list is `tools` goes to
/// the hub though the list does not hold it: on the tiered surface (the
/// list holds [`TOOL_RUN`]) any name but the node's own
/// [`WAIT_ON_BACKGROUND`]. It does not say the tool is still offered: the
/// hub answers or refuses the call as it alone knows.
fn tiered_reaches(tools: &[ToolSpec], name: &str) -> bool {
    name != WAIT_ON_BACKGROUND && !name.trim().is_empty() && tools.iter().any(|tool| tool.name == TOOL_RUN)
}

/// Every tool `thread` is listed now: [`listed_all`], then a stub for each
/// name its harness's session was listed before and is listed no longer:
/// unlisted where a call of it still goes to the hub ([`tiered_reaches`]),
/// retired otherwise. Every name it is listed is noted, so it stays listed
/// to that session until the session starts afresh
/// ([`Store::forget_listed`]).
///
/// A name never goes missing from a session's list: Claude Code, resuming
/// a session, compares the names it is listed with the names its
/// transcript was listed, and one name gone from a server reads to its
/// model as the whole server disconnected (`mcp__pill__*`), every tool of
/// it with it. A stub keeps the name and costs a line: a retired stub
/// ignores its input, an unlisted one hands its arguments to the hub.
fn listed_for(store: &Store, thread: &ThreadId, waits: bool) -> Vec<Value> {
    let hub = store.tools(thread).unwrap_or_default();
    let mut tools = listed_all(&hub, waits);
    let offered: std::collections::BTreeSet<String> = tools.iter().filter_map(|tool| tool["name"].as_str().map(str::to_owned)).collect();
    let before = match store.listed(thread) {
        Ok(before) => before,
        Err(err) => {
            tracing::warn!(%thread, error = %err, "the tool names this thread was listed before could not be read: none is kept as retired");
            Default::default()
        }
    };
    tools.extend(before.difference(&offered).map(|name| if tiered_reaches(&hub, name) { unlisted(name) } else { retired(name) }));
    let new: Vec<&str> = offered.difference(&before).map(String::as_str).collect();
    if !new.is_empty()
        && let Err(err) = store.note_listed(thread, new)
    {
        tracing::warn!(%thread, error = %err, "the tool names this thread was listed were not noted");
    }
    tools
}

/// A tool the thread's session was listed and is offered no longer, as the
/// tool protocol lists it. It does nothing, so it only reads.
fn retired(name: &str) -> Value {
    json!({
        "name": name,
        "description": RETIRED_DESCRIPTION,
        "inputSchema": { "type": "object" },
        "annotations": { "readOnlyHint": true },
    })
}

/// A name the thread's session was listed that its tiered list holds no
/// longer, as the tool protocol lists it: moved behind [`TOOL_RUN`] or
/// dropped by the hub, the node cannot tell which. A call of it goes to
/// the hub, where a tool the thread may still call may change the record,
/// so it claims no `readOnlyHint`.
fn unlisted(name: &str) -> Value {
    json!({
        "name": name,
        "description": UNLISTED_DESCRIPTION,
        "inputSchema": { "type": "object" },
    })
}

/// What a call of a retired tool answers: an error that says what it is,
/// for a model or a program to read, and that the server is still there.
fn retired_error(name: &str) -> String {
    json!({
        "error": "tool_retired",
        "tool": name,
        "message": format!(
            "{name} is no longer offered to this thread, so nothing was done. The pill tool server is connected and every other tool it lists still works."
        ),
    })
    .to_string()
}

/// The ids a call of [`WAIT_ON_BACKGROUND`] names: its `task_ids` list, or,
/// where an agent passed one id the way it was told of it, `task_ids` or
/// `task_id` as a single string (or `task_id` as a list). `task_ids` wins
/// where both are given. A string that opens with `[` is a list an agent
/// JSON-encoded: read as one when it is a list of strings, never taken as a
/// literal id. A whole number is an id as its tool reported it (Muse Code's
/// `session_id: 1`). Neither given (or `null`) is a call that names none,
/// an empty list the engine honours only for a runtime that takes it (Muse
/// Code 1.5.0 calls a tool whose schema its `tool_search` never showed with
/// `{}`) and refuses for any other. `None` for anything else, an explicit
/// empty list or a blank id among them: that names nothing on purpose.
fn task_ids_of(arguments: &Value) -> Option<Vec<String>> {
    fn id_of(id: &Value) -> Option<String> {
        match id {
            Value::String(id) if !id.trim().is_empty() => Some(id.clone()),
            Value::Number(n) if n.is_i64() || n.is_u64() => Some(n.to_string()),
            _ => None,
        }
    }
    let given = [arguments.get("task_ids"), arguments.get("task_id")].into_iter().flatten().find(|ids| !ids.is_null());
    let Some(given) = given else { return Some(Vec::new()) };
    let ids: Vec<String> = match given {
        Value::String(listed) if listed.trim_start().starts_with('[') => {
            serde_json::from_str::<Vec<Value>>(listed).ok()?.iter().map(id_of).collect::<Option<_>>()?
        }
        Value::Array(ids) => ids.iter().map(id_of).collect::<Option<_>>()?,
        id => vec![id_of(id)?],
    };
    (!ids.is_empty()).then_some(ids)
}

/// Whether `id` is the handle of one of Pill's own operations that goes on
/// past its call: a job (`job_start`: `job_` and its id), a consult
/// (`cst_` and hex) or a question put to a peer (`pa_` and its id). A
/// deliberate strict subset of what the hub's `op_wait` reads as one
/// (`hub::ops::Kind::of`, any rest after those prefixes): only well-formed
/// handles are taken from the runtime, so a runtime's own id that merely
/// opens with a prefix (`job_123`) still reaches the engine. The hub tells
/// the thread of each as it ends (a job does unless started with
/// `notify_on_end: false`, and the thread reads as waiting on it while it
/// runs), so none is the runtime's to wait on: the engine never lists one,
/// and would say it ended.
fn is_pill_op(id: &str) -> bool {
    let id = id.trim();
    if pill_proto::JobId::parse(id).is_ok() {
        return true;
    }
    let consult = id.strip_prefix("cst_").is_some_and(|hex| !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit()));
    let peer = id.strip_prefix("pa_").is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-'));
    consult || peer
}

/// What [`wait_on_background`] says of the Pill operations it was named
/// ([`is_pill_op`]): never marked, since each wakes the thread on its own.
const PILL_OPS_WAKE: &str = "`job_start` jobs, consults and peer questions need no mark: Pill wakes you as each ends, unless started with `notify_on_end: false` (`op_wait` waits on those), and the thread reads as waiting on a job of its own while it runs.";

/// A call of [`WAIT_ON_BACKGROUND`] for `chat`, made of the engine in this
/// process (`engine`, its local protocol: `AwaitBackground`), never of the
/// hub. The engine itself refuses a chat whose agent is not woken as
/// background work ends, or that has no run. Ids of Pill's own operations
/// ([`is_pill_op`]) never reach the engine: they are answered apart, as
/// `pill_ops`, and a call naming nothing else asks the engine nothing.
async fn wait_on_background<F, Fut>(chat: &str, arguments: &Value, engine: F) -> Result<String, String>
where
    F: FnOnce(&'static str, Value) -> Fut,
    Fut: std::future::Future<Output = anyhow::Result<Value>>,
{
    if !arguments.is_object() && !arguments.is_null() {
        return Err(r#"task_ids: a list of the background tasks' ids, as your tools reported them, like {"task_ids": ["<id>"]}"#.into());
    }
    let task_ids = task_ids_of(arguments)
        .ok_or(r#"task_ids: a list of the background tasks' ids, as your tools reported them, like {"task_ids": ["<id>"]}"#)?;
    let waiting = match arguments.get("waiting") {
        None | Some(Value::Null) => true,
        Some(Value::Bool(waiting)) => *waiting,
        Some(_) => return Err("waiting: true or false".into()),
    };
    let (pill_ops, task_ids): (Vec<String>, Vec<String>) = task_ids.into_iter().partition(|id| is_pill_op(id));
    // Echoed as the handles they are: trimmed, each once, first seen first.
    let mut seen = std::collections::HashSet::new();
    let pill_ops: Vec<String> = pill_ops.into_iter().map(|id| id.trim().to_owned()).filter(|id| seen.insert(id.clone())).collect();
    if !pill_ops.is_empty() && task_ids.is_empty() {
        return Ok(json!({ "matched": [], "unmatched": [], "pill_ops": pill_ops, "message": PILL_OPS_WAKE }).to_string());
    }
    let method = CALL_AWAIT_BACKGROUND;
    let marked = engine(method, json!({ "chatId": chat, "taskIds": task_ids, "waiting": waiting }))
        .await
        .map_err(|err| {
            let said = err.to_string();
            said.strip_prefix(method).and_then(|rest| rest.strip_prefix(": ")).map_or(said.clone(), str::to_owned)
        })?;
    let none_matched = marked["matched"].as_array().is_none_or(Vec::is_empty);
    let message = if none_matched && task_ids.is_empty() {
        "No background task you started this turn is running now: nothing is waited on."
    } else if none_matched {
        "None of those are running background tasks of yours now (they may have ended): nothing is waited on."
    } else if waiting {
        "This thread reads as waiting on that work after your turn, until it ends and you're woken."
    } else {
        "No longer waited on."
    };
    if pill_ops.is_empty() {
        return Ok(json!({ "matched": marked["matched"], "unmatched": marked["unmatched"], "message": message }).to_string());
    }
    let message = format!("{message} {PILL_OPS_WAKE}");
    Ok(json!({ "matched": marked["matched"], "unmatched": marked["unmatched"], "pill_ops": pill_ops, "message": message }).to_string())
}

/// A tool's input schema as its harness is given it: an object schema, or
/// one that takes any object where the hub gave none (or not an object).
pub(crate) fn input_schema(tool: &ToolSpec) -> std::borrow::Cow<'_, Value> {
    if tool.input.is_object() { std::borrow::Cow::Borrowed(&tool.input) } else { std::borrow::Cow::Owned(json!({ "type": "object" })) }
}

/// What of a listed tool a harness passes to its model or acts on: its
/// name, title, description, input schema and annotations (read-only,
/// destructive: what a harness may approve or run at once by), and the
/// tool protocol's own `_meta` and `icons`, kept for a harness that reads
/// them though none is sent today.
const LISTED_FIELDS: &[&str] = &["name", "title", "description", "inputSchema", "annotations", "_meta", "icons"];

/// A list of tools as a harness is sent it, with nothing it never uses:
/// an `outputSchema` (a harness hands its model a call's content, never
/// the schema of its structured result) and any field the tool protocol
/// does not define (a driver's own `risk` and `capabilities`). What the
/// model sees of each tool is the same, its name, words and input schema
/// byte for byte; only bytes nobody reads are gone, from every harness's
/// start (B: HC-1E, about 55 KB of computer use's 200 KB list).
pub fn slim_listed(tools: Vec<Value>) -> Vec<Value> {
    tools
        .into_iter()
        .map(|tool| match tool {
            Value::Object(mut fields) => {
                fields.retain(|field, _| LISTED_FIELDS.contains(&field.as_str()));
                Value::Object(fields)
            }
            other => other,
        })
        .collect()
}

/// A tool as the tool protocol lists it.
fn listed(tool: &ToolSpec) -> Value {
    let mut listed = json!({ "name": tool.name, "description": tool.description, "inputSchema": input_schema(tool) });
    // A harness is told when a tool only reads, the way tool servers say it.
    if tool.reads {
        listed["annotations"] = json!({ "readOnlyHint": true });
    }
    listed
}

/// What a call that names no tool is told on a thread not listed
/// [`TOOL_RUN`].
const UNNAMED: &str = "a tool call needs the tool's name: call one of this thread's tools by its own name";

/// Who answers a call a thread may make.
#[derive(Debug, PartialEq, Eq)]
enum Answers {
    /// The node itself: [`WAIT_ON_BACKGROUND`], for the thread's own chat.
    Node,
    /// The hub: one of the thread's tools it sent.
    Hub,
    /// Nobody: a tool the thread's session was listed and is offered no
    /// longer. The call is answered here with [`retired_error`].
    Retired,
}

/// The thread that calls `name` and who answers it, or why the thread may
/// not call it. [`WAIT_ON_BACKGROUND`] is the node's alone: offered only
/// where `waits` says the thread's chat's agent may wait (never the hub's
/// tool of that name); any other name only when the hub gave the thread it,
/// or, on the tiered surface (its list holds [`TOOL_RUN`]), any name at
/// all ([`tiered_reaches`]), which the hub answers or refuses as it alone
/// knows. A name the thread's session was listed before and is offered no
/// longer, on a thread listed every tool, is [`Answers::Retired`]; so is
/// [`WAIT_ON_BACKGROUND`] on any thread whose agent no longer waits.
///
/// With what a call of `name` with `arguments` does ([`call_kind`]), read
/// from the same list.
fn answered_by(store: &Store, thread: &ThreadId, name: &str, arguments: &Value, waits: impl FnOnce(&str) -> bool) -> Result<(crate::store::ThreadRow, Answers, CallKind), String> {
    let Ok(Some(row)) = store.thread(thread) else {
        return Err("this machine no longer has the thread".into());
    };
    let (mut kind, mut runs_by_name) = (CallKind::Reads, false);
    let answers = if name == WAIT_ON_BACKGROUND {
        waits(&row.chat).then_some(Answers::Node)
    } else {
        let tools = store.tools(thread).unwrap_or_default();
        kind = call_kind(&tools, name, arguments);
        runs_by_name = tools.iter().any(|tool| tool.name == TOOL_RUN);
        // A thread on the tiered surface (listed `tool_run`) may call any
        // tool it is allowed by its own name, listed or not: the hub, which
        // alone knows what it is allowed, answers or refuses it. A thread
        // listed every tool calls only those.
        (tools.iter().any(|tool| tool.name == name) || tiered_reaches(&tools, name)).then_some(Answers::Hub)
    };
    let answers = answers.or_else(|| store.listed(thread).ok().filter(|listed| listed.contains(name)).map(|_| Answers::Retired));
    match answers {
        Some(answers) => Ok((row, answers, kind)),
        // A call that names nothing: what a call needs, never a guess at the
        // tool meant. Where `tool_run` is listed, as it with no `name` is told
        // it; a thread not listed it would be refused it.
        None if name.trim().is_empty() => Err(if runs_by_name { format!("{NEEDS_NAME}: {}", run_shape(None)) } else { UNNAMED.to_owned() }),
        None => Err(format!("this thread has no tool named {name}")),
    }
}

/// What a call of the hub's does, as a late answer is told it: whether a
/// retry could do it twice, and whether the hub dedupes a retry that gives
/// an idempotency key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CallKind {
    /// Changes nothing: a retry is safe.
    Reads,
    /// One of the record's commands: the hub does a retry with the same
    /// top-level `idempotency_key` once.
    Command,
    /// Does something outside the record (another model's answer, a
    /// picture drawn), with no key the hub honours: it may still run.
    MayRun,
}

/// Tools that do something outside the record: a retry runs them again,
/// whatever key it gives. The git tools that change a repository or origin
/// are among them: the hub honours no `idempotency_key` for them.
/// `git_fetch` is offered to readers (`reads`) yet moves refs (and may
/// check out), so it is listed here to be told it may still run.
/// `branch_list` and `git_remote_refs` only read
/// ([`pill_proto::reads::HUB_TOOL_READS`]). A save into the thread's folder
/// (`deliverable_save`, `attachment_save`, `files_save_from_node`,
/// `wiki_asset_save`) writes a file there: told it may have landed. So does
/// a file sent to a machine (`files_send_to_node`). `deliverable_commit` is the hub's own tool, no command
/// of the record's: a retry may make a second deliverable. Nor is
/// `media_render_update`, which may register a render's output, nor a cloud
/// sandbox's screen's: a click sent again is a second click.
const MAY_RUN: &[&str] = &["consult_model", "render_image", "branch_publish", "branch_fetch", "branch_push", "branch_delete", "git_fetch", "git_tag", "deliverable_save", "attachment_save", "files_save_from_node", "wiki_asset_save", SEND_TO_NODE, "deliverable_commit", "media_render_update", "sandbox_screen_start", "sandbox_screen_action", "sandbox_screen_stop"];

/// The record's reads and commands by the tool names the hub offers them
/// under (`board.read` as `board_read`): reads that write anything
/// (`render.image`) left out of the reads, and the hub's own tools that only
/// read ([`pill_proto::reads::HUB_TOOL_READS`]) among them.
fn proto_kinds() -> &'static (std::collections::HashSet<String>, std::collections::HashSet<String>) {
    static KINDS: OnceLock<(std::collections::HashSet<String>, std::collections::HashSet<String>)> = OnceLock::new();
    KINDS.get_or_init(|| {
        let reads = pill_proto::reads::reads().into_iter().filter(|read| !pill_proto::reads::READS_THAT_WRITE.contains(&read.name)).map(|read| read.name.replace('.', "_")).chain(pill_proto::reads::HUB_TOOL_READS.iter().map(|tool| (*tool).to_owned())).collect();
        let commands = pill_proto::registry().into_iter().map(|spec| spec.name.replace('.', "_")).collect();
        (reads, commands)
    })
}

/// What a call of `name` with `arguments` does: the tool it runs (a
/// `tool_run` call's, [`runs`]) as the thread's list says it, else (a
/// tool the tiered surface does not list) as the record's own lists of
/// reads and commands, and the hub's own tools that only read, say
/// ([`proto_kinds`]); a tool known to none may still run.
pub(crate) fn call_kind(tools: &[ToolSpec], name: &str, arguments: &Value) -> CallKind {
    let run = runs(name, arguments);
    let tool = run.tool.as_ref();
    if MAY_RUN.contains(&tool) {
        return CallKind::MayRun;
    }
    if tool == "tool_find" || tool == TOOL_RUN {
        return CallKind::Reads;
    }
    if let Some(spec) = tools.iter().find(|spec| spec.name == tool) {
        return if spec.reads { CallKind::Reads } else { CallKind::Command };
    }
    let (reads, commands) = proto_kinds();
    if reads.contains(tool) {
        CallKind::Reads
    } else if commands.contains(tool) {
        CallKind::Command
    } else {
        CallKind::MayRun
    }
}

/// What a thread with neither a turn running nor model work in the
/// background is told of a call.
const TURN_ENDED: &str = "this thread's turn has ended: it can call nothing until its next turn";

/// Why the node refuses a thread's call before the hub is asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GateRefusal {
    /// No turn runs, and the harness holds no model work between turns
    /// (background agents, a due wake): nothing of the thread's may call.
    NoActiveWork,
    /// The thread's turn is being stopped.
    Stopping,
}

/// Whether a thread may call a tool now. It may while its turn runs, or
/// between turns while its harness holds model work in the background
/// (its own agents, a wake turn that is due), as long as no stop of it is
/// under way. Background shells alone (`holds_work` without model work)
/// never open the gate: they inherit the thread's env, need no model and
/// must not keep its tools reachable between turns. A thread with neither
/// is refused as one whose turn has ended, before a stop is looked at.
fn gate_call(turn_running: bool, holds_model_work: bool, stopping: bool) -> Result<(), GateRefusal> {
    if !turn_running && !holds_model_work {
        return Err(GateRefusal::NoActiveWork);
    }
    if stopping {
        return Err(GateRefusal::Stopping);
    }
    Ok(())
}

/// Pass one call to the hub and wait for its answer, or answer the node's
/// own tool here. An error is what the harness reads as the tool's error.
async fn call(node: &Arc<Node>, thread: &ThreadId, params: Value) -> Result<ToolReply, String> {
    let name = params.get("name").and_then(Value::as_str).unwrap_or_default().to_owned();
    let arguments = params.get("arguments").filter(|arguments| !arguments.is_null()).cloned().unwrap_or_else(|| json!({}));
    let (row, answers, kind) = answered_by(node.store(), thread, &name, &arguments, |chat| node.engine.waits_on_background(chat))?;
    // What the call runs, as the logs name it: a `tool_run` call's tool.
    let runs_tool = runs(&name, &arguments).tool.into_owned();
    // A retired tool does nothing, so it is answered whether or not a turn
    // runs, and the hub is not asked.
    if answers == Answers::Retired {
        tracing::info!(%thread, tool = %name, "a call of a retired tool: answered here, and the hub was not asked");
        return Err(retired_error(&name));
    }
    let turn_running = node.engine.turn_running(&row.chat);
    // Asked only between turns: a running turn may always call.
    let holds_model_work = !turn_running && node.engine.holds_model_work(&row.chat);
    match gate_call(turn_running, holds_model_work, node.threads.stopping(thread)) {
        Err(GateRefusal::NoActiveWork) => {
            tracing::info!(%thread, tool = %runs_tool, via = %name, "a call with no turn running and no background model work: refused, and the hub was not asked");
            return Err(TURN_ENDED.into());
        }
        // Its turn is being stopped: the calls it was waiting on were given
        // up ([`Tools::cancel_thread`]), and a new one would still do what
        // it says after the stop.
        Err(GateRefusal::Stopping) => {
            tracing::info!(%thread, tool = %runs_tool, via = %name, "a call while the thread's turn is being stopped: refused, and the hub was not asked");
            return Err(CANCELLED_BY_STOP.into());
        }
        Ok(()) if !turn_running => {
            tracing::debug!(%thread, tool = %runs_tool, via = %name, "a call between turns from the harness's background model work: passed on");
        }
        Ok(()) => {}
    }
    if answers == Answers::Node {
        return wait_on_background(&row.chat, &arguments, |method, params| node.engine.call(method, params)).await.map(ToolReply::from);
    }
    let frame = ToolCallFrame { call: uuid::Uuid::new_v4().simple().to_string(), thread: thread.clone(), tool: name.clone(), arguments, at: now_ms() };
    let wait = Duration::from_millis(node.shared.settings().tool_wait_ms.unwrap_or(DEFAULT_WAIT_MS));
    let reply = ask_hub_reply(&node.shared.tools, frame, wait, answer_by(&row.harness), kind, |frame| node.link.send(NodeFrame::ToolCall(frame))).await?;
    let reply = with_decodable_images(reply).await;
    if reply.undecodable {
        tracing::warn!(%thread, tool = %runs_tool, via = %name, "a call's answer carried a picture that does not decode: left out, and the model told");
    }
    Ok(reply)
}

/// Sends `frame` to the hub (`send`) and waits for the answer, as long as
/// [`wait_for`] says for its call with the settings saying `wait`. It is in
/// [`Tools::waiting`] until then, to be sent again after a reconnect.
#[cfg(test)]
async fn ask_hub(tools: &Tools, frame: ToolCallFrame, wait: Duration, send: impl FnMut(ToolCallFrame)) -> Result<String, String> {
    ask_hub_as(tools, frame, wait, CallKind::Reads, send).await
}

/// The most times a call the hub turned away busy is sent again.
const BUSY_RETRIES: u32 = 3;

/// How long to wait before sending a call again that the hub turned away
/// as busy (`{"error":"hub_busy","retry_after_ms":…}`), held to 250 ms to
/// 2 s; None for any other answer.
fn busy_retry_after(reason: &str) -> Option<Duration> {
    let said: Value = serde_json::from_str(reason.trim()).ok()?;
    (said.get("error").and_then(Value::as_str) == Some("hub_busy")).then(|| {
        let after = said.get("retry_after_ms").and_then(Value::as_u64).unwrap_or(250);
        Duration::from_millis(after.clamp(250, 2_000))
    })
}

/// The hub's answer to a call, as its harness reads it: an error alone,
/// or its text with the pictures carried beside it.
fn settled(result: ToolResult) -> Result<ToolReply, String> {
    match result.error {
        Some(reason) if reason.trim().is_empty() => Err("the hub refused the call and gave no reason".into()),
        Some(reason) => Err(reason),
        None => Ok(ToolReply { text: result.content, images: result.images, undecodable: false }),
    }
}

/// [`ask_hub_reply`], its text alone: for tests.
#[cfg(test)]
async fn ask_hub_as(tools: &Tools, frame: ToolCallFrame, wait: Duration, kind: CallKind, send: impl FnMut(ToolCallFrame)) -> Result<String, String> {
    ask_hub_reply(tools, frame, wait, None, kind, send).await.map(|reply| reply.text)
}

/// The most a call from a thread on `harness` is waited for, whatever
/// [`wait_for`] says: [`HARNESS_CEILING_MARGIN`] under the time the harness
/// itself gives a tool. Past that the harness gives up first and tells its
/// agent only that the call timed out, never whether it left the node or
/// may still be running ([`late`]). A hub that knows the ceiling answers a
/// call it holds on purpose before this (its `call_hold`); one that does
/// not, or a call sent again after the hub restarted, ends here. None for a
/// harness that waits as long as the node does.
fn answer_by(harness: &str) -> Option<Duration> {
    pill_proto::api::harness_tool_ceiling(harness).map(|ceiling| ceiling.saturating_sub(HARNESS_CEILING_MARGIN))
}

/// [`ask_hub`] for a call of `kind`: if the hub does not answer in time,
/// the call is told whether and how it may be retried safely ([`late`]).
///
/// A call the hub turned away as busy (nothing of it was done) is sent
/// again as the same call (`frame.call`, so the hub still does it at most
/// once) after the time it asks, up to [`BUSY_RETRIES`] times and only
/// while that leaves time within the call's wait; else its busy answer is
/// the call's. While it waits it stays in [`Tools::waiting`], paused: never
/// sent again by a reconnect meanwhile, and answered at once if its
/// thread's turn is stopped.
///
/// `most` ([`answer_by`]) caps the wait, [`wait_for`]'s own included.
async fn ask_hub_reply(tools: &Tools, frame: ToolCallFrame, wait: Duration, most: Option<Duration>, kind: CallKind, mut send: impl FnMut(ToolCallFrame)) -> Result<ToolReply, String> {
    let started = tokio::time::Instant::now();
    // A call put back to wait out a busy hub went out already: the hub
    // answered it.
    let put = |paused: bool, transmitted: bool| {
        let (reply, answered) = oneshot::channel();
        tools.waiting.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(frame.call.clone(), Waiting { frame: frame.clone(), reply, since: started, paused, transmitted });
        answered
    };
    let mut answered = put(false, false);
    let _forget = Forget { tools, call: frame.call.clone() };
    send(frame.clone());
    let own = wait_for(&frame.tool, &frame.arguments, wait);
    let wait = most.map_or(own, |most| own.min(most));
    let capped = wait < own;
    let deadline = started + wait;
    let thread = &frame.thread;
    let tool = runs(&frame.tool, &frame.arguments).tool.into_owned();
    let tool = tool.as_str();
    let mut retries = 0;
    loop {
        let result = match tokio::time::timeout_at(deadline, &mut answered).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => return Err("the call was dropped before the hub answered".into()),
            Err(_) => {
                let (phase, waiting) = (tools.link_phase(), tools.waiting_count());
                // Given up here, in one step with reading whether it went
                // out: the link cannot put it on the line after this says
                // it never left. Gone already (answered or stopped as its
                // time ran out): said as one that went out.
                let (transmitted, stopped) = match tools.take(&frame.call) {
                    Some(given) => {
                        let told = tools.given_up(&given);
                        (given.transmitted, told)
                    }
                    None => (true, false),
                };
                tracing::warn!(%thread, tool = %tool, via = %frame.tool, call = %frame.call, phase = phase.stalled(), node_waiting = waiting, transmitted, capped, "the hub did not answer a call in time");
                return Err(late(tool, wait, phase, waiting, kind, Attempt { capped, stopped, ..Attempt::of(&frame, transmitted) }));
            }
        };
        let again = result.error.as_deref().and_then(busy_retry_after).filter(|after| retries < BUSY_RETRIES && tokio::time::Instant::now() + *after < deadline);
        let Some(after) = again else { return settled(result) };
        retries += 1;
        tracing::info!(%thread, tool = %tool, call = %frame.call, retry = retries, after_ms = after.as_millis() as u64, "the hub was busy: the same call is sent again");
        answered = put(true, true);
        tokio::select! {
            () = tokio::time::sleep(after) => {}
            // Answered while it waits: its turn was stopped, or the hub
            // answered it after all.
            early = &mut answered => return match early {
                Ok(result) => settled(result),
                Err(_) => Err("the call was dropped before the hub answered".into()),
            },
        }
        let mut waiting = tools.waiting.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match waiting.get_mut(&frame.call) {
            Some(entry) => entry.paused = false,
            // Given up as it woke: its answer is on its way.
            None => continue,
        }
        drop(waiting);
        send(replayed(frame.clone(), started.elapsed()));
    }
}

/// How long a call of `tool` with `arguments` is waited for, the settings
/// saying `wait`: Memory's `recall_ask` at least [`RECALL_ASK_WAIT`], for its
/// answer is written by a model for as long as it takes; a long poll
/// (`LONG_POLLS`) at least the `wait` it asks the hub for, clamped as the
/// hub clamps it, plus `LONG_POLL_GRACE`; a blocking `thread_ask_peer` at
/// least the `wait` (in milliseconds) its turn waits for the answer, or
/// with none the wait with no end, held to the longest the hub holds one
/// call ([`pill_proto::PEER_CALL_MOST`]: a longer wait goes on in the
/// record past it), plus `LONG_POLL_GRACE`; never for ever. A
/// `thread_ask_peer` with `blocking` absent or `null` and a `wait` of more
/// than nothing is blocking too, as the hub reads it
/// (the hub's `tool_args::waits_unsaid`): waited for the same; with no `wait` it is
/// still answered at once. A `blocking` that is neither a bool nor `null`
/// is not read as absent. A git tool the hub long-polls ([`GIT_HANDOFFS`])
/// at least [`GIT_HANDOFF_WAIT`] (the hub's limit on each git command, not
/// on the whole call) plus `LONG_POLL_GRACE`; `git_remote_refs`, which the
/// hub bounds as a whole, at least [`GIT_REMOTE_REFS_WAIT`] plus the grace;
/// `branch_list` keeps the settings' time. A call whose file the hub reads
/// where the thread runs ([`reads_from_folder`]) at least
/// [`UPLOAD_FROM_FOLDER_WAIT`] (one that may name many,
/// [`UPLOAD_MANY_FROM_FOLDER_WAIT`]) plus the grace; the same tool given its
/// content inline keeps the settings' time.
///
/// A [`TOOL_RUN`] call is waited for as the call of the tool it runs, and a
/// `sidebar_page_call` as the call it carries ([`through_view`]).
pub fn wait_for(tool: &str, arguments: &Value, wait: Duration) -> Duration {
    let run = runs(tool, arguments);
    let (tool, arguments) = (run.tool.as_ref(), run.arguments.as_ref());
    if let Some((carried, arguments)) = through_view(tool, arguments) {
        return wait_for(carried, &arguments, wait);
    }
    match tool {
        "recall_ask" => wait.max(RECALL_ASK_WAIT),
        "channel_send" => wait.max(channel_send_wait(arguments)),
        // Not a long poll: its `wait` is never rewritten when the call is
        // sent again ([`replayed`]), as it is a command's argument.
        "thread_ask_peer" => {
            let held = pill_proto::PEER_CALL_MOST as u64;
            // `blocking` absent or `null` with a `wait` of more than nothing
            // blocks, as the hub coerces it (the hub's `tool_args::waits_unsaid`); a
            // `blocking` of any other type (`"true"`, `1`) does not.
            match (arguments.get("blocking"), arguments.get("wait")) {
                (Some(Value::Bool(true)), None | Some(Value::Null)) => wait.max(Duration::from_millis(held) + LONG_POLL_GRACE),
                (Some(Value::Bool(true)) | None | Some(Value::Null), Some(ms)) => match ms.as_u64() {
                    Some(ms) if ms > 0 => wait.max(Duration::from_millis(ms.min(held)) + LONG_POLL_GRACE),
                    _ => wait,
                },
                _ => wait,
            }
        }
        // A blocking consult (the default) is held until the model answers,
        // fails or its call's wait runs out (then it goes on in the
        // background): its `wait_ms` (else `timeout_ms`), clamped as the hub
        // clamps it, and the grace.
        "consult_model" if arguments.get("blocking").and_then(Value::as_bool) != Some(false) => wait.max(consult_within(arguments) + LONG_POLL_GRACE),
        // A wait on operations gone on in the background: its `wait_ms`,
        // clamped as the hub clamps it, and the grace. Given up, it only
        // stops waiting: what it waited on goes on.
        "op_wait" => wait.max(op_wait_within(arguments) + LONG_POLL_GRACE),
        // A job asked to be waited for: its `wait_ms`, clamped as the hub
        // clamps it, and the grace. Not asked (or 0), it answers at once.
        "job_start" => match job_wait_within(arguments) {
            Some(within) => wait.max(within + LONG_POLL_GRACE),
            None => wait,
        },
        // An integration run on the machine that keeps it: its `timeout_s`,
        // clamped as the hub clamps it, and the grace.
        "integration_exec" => wait.max(integration_within(arguments) + LONG_POLL_GRACE),
        // An approved draft sent by the hub: as long as it gives the send.
        "integration_outward_send" => wait.max(OUTWARD_SEND_WAIT + LONG_POLL_GRACE),
        // A sign-in the hub runs, started or finished with its vendor.
        "integration_remote_mcp_oauth_start" | "integration_remote_mcp_oauth_poll" => wait.max(REMOTE_MCP_SIGN_IN_WAIT + LONG_POLL_GRACE),
        // An AppDrop build installed for, read and uploaded where it is (up
        // to 500 MB): as long as the hub may take over every step of it.
        "integration_appdrop_publish" => wait.max(Duration::from_millis(pill_proto::integrations_exec::APPDROP_PUBLISH_MOST_MS) + LONG_POLL_GRACE),
        // A cloud sandbox made and its screen started, or one thing done on
        // it and pictured, or the sandbox destroyed: as long as the hub may
        // take over each (its `sandbox_screens`).
        "sandbox_screen_start" => wait.max(SCREEN_START_WAIT + LONG_POLL_GRACE),
        "sandbox_screen_action" | "sandbox_screen_stop" => wait.max(SCREEN_ACTION_WAIT + LONG_POLL_GRACE),
        // Origin's refs listed: as long as the hub gives the whole call.
        "git_remote_refs" => wait.max(GIT_REMOTE_REFS_WAIT + LONG_POLL_GRACE),
        // A git handoff or origin call: the hub's limit on each git command
        // it runs (`HUB_GIT_WAIT`), and the grace.
        _ if GIT_HANDOFFS.contains(&tool) => wait.max(GIT_HANDOFF_WAIT + LONG_POLL_GRACE),
        // A file of up to 64 MiB saved into the thread's folder, or sent to
        // a machine, a chunk at a time, through the hub.
        _ if SAVES_TO_FOLDER.contains(&tool) || tool == SEND_TO_NODE => wait.max(SAVE_TO_FOLDER_WAIT + LONG_POLL_GRACE),
        // A file the hub reads where the thread runs, a piece at a time.
        _ if reads_from_folder(tool, arguments) => {
            let within = if UPLOADS_MANY.contains(&tool) { UPLOAD_MANY_FROM_FOLDER_WAIT } else { UPLOAD_FROM_FOLDER_WAIT };
            wait.max(within + LONG_POLL_GRACE)
        }
        _ => match long_poll(tool, arguments) {
            Some(asked) => wait.max(asked + LONG_POLL_GRACE),
            None => wait,
        },
    }
}

/// How long the hub may take over an `integration_exec`: its `timeout_s`
/// (120 s when not said), held to 1 s to 600 s as the hub holds it, and
/// the hub's own wait for the machine that runs it past that. Its output
/// written to a file (`output_file`, up to 64 MiB) goes through the hub a
/// piece at a time once the program has ended: [`SAVE_TO_FOLDER_WAIT`] more.
/// So do the files it is given (`input_files`, up to 64 MiB) before it
/// starts: as long again, which the hub holds them to
/// ([`pill_proto::integrations_exec::EXEC_INPUT_STAGE_MOST_MS`]).
fn integration_within(arguments: &Value) -> Duration {
    use pill_proto::integrations_exec::{EXEC_INPUT_STAGE_MOST_MS, EXEC_TIMEOUT_DEFAULT_MS, EXEC_TIMEOUT_MOST_MS};
    let ms = arguments.get("timeout_s").and_then(Value::as_u64).map_or(EXEC_TIMEOUT_DEFAULT_MS, |secs| secs.saturating_mul(1_000).clamp(1_000, EXEC_TIMEOUT_MOST_MS));
    // Absent or `null` is none, as the hub reads it.
    let saves = if arguments.get("output_file").is_some_and(|path| !path.is_null()) { SAVE_TO_FOLDER_WAIT } else { Duration::ZERO };
    // An empty list is none too.
    let given = arguments.get("input_files").and_then(Value::as_array).is_some_and(|files| !files.is_empty());
    let stages = if given { Duration::from_millis(EXEC_INPUT_STAGE_MOST_MS) } else { Duration::ZERO };
    Duration::from_millis(ms) + Duration::from_secs(15) + saves + stages
}

/// The least a `channel_send` is waited for: [`CHANNEL_SEND_WAIT`], and
/// [`CHANNEL_SEND_PER_MESSAGE`] more for each message past the first (a
/// line written in `texting` sends each as its own, one after another),
/// at most [`CHANNEL_SEND_MOST`].
fn channel_send_wait(arguments: &Value) -> Duration {
    let messages = arguments.get("messages").and_then(Value::as_array).map_or(1, Vec::len).max(1);
    let extra = (messages - 1).min(16) as u32;
    (CHANNEL_SEND_WAIT + CHANNEL_SEND_PER_MESSAGE * extra).min(CHANNEL_SEND_MOST)
}

/// A `channel_send` of one message is waited for at least this long: a
/// line's plugin may wait out its provider (20 s an HTTP send) and the
/// sends to the same recipient before it.
const CHANNEL_SEND_WAIT: Duration = Duration::from_secs(60);
/// What each message past the first adds to [`CHANNEL_SEND_WAIT`].
const CHANNEL_SEND_PER_MESSAGE: Duration = Duration::from_secs(15);
/// The most a `channel_send` is waited for, however many messages it has.
const CHANNEL_SEND_MOST: Duration = Duration::from_secs(90);

/// How long the hub may hold a blocking `consult_model` before it answers
/// (the consult going on in the background past it): its `wait_ms`, else
/// its older name `timeout_ms` (300 s when neither is said), held to 5 s to
/// 600 s, as the hub holds it.
fn consult_within(arguments: &Value) -> Duration {
    let asked = arguments.get("wait_ms").and_then(Value::as_u64).or_else(|| arguments.get("timeout_ms").and_then(Value::as_u64)).unwrap_or(300_000);
    Duration::from_millis(asked.clamp(5_000, 600_000))
}

/// How long the hub may hold an `op_wait`: its `wait_ms` (300 s when not
/// said), held to 5 s to 600 s, as the hub holds it.
fn op_wait_within(arguments: &Value) -> Duration {
    let asked = arguments.get("wait_ms").and_then(Value::as_u64).unwrap_or(300_000);
    Duration::from_millis(asked.clamp(5_000, 600_000))
}

/// How long the hub may hold a `job_start` for its job's end: its
/// `wait_ms`, held to 5 s to 600 s as the hub holds it; none when it asks
/// for no wait (left out, 0, or not a whole number).
fn job_wait_within(arguments: &Value) -> Option<Duration> {
    let asked = arguments.get("wait_ms").and_then(Value::as_u64).filter(|ms| *ms > 0)?;
    Some(Duration::from_millis(asked.clamp(5_000, 600_000)))
}

/// The time a call of a long-polling `tool` asks the hub to wait: its
/// `wait` in whole seconds, at most the hub's own most for the tool. None
/// for any other tool, and for a `wait` that is missing, zero, negative or
/// not a JSON integer, and for a `board_task_claim` that names its task
/// (`seq`): the hub waits for none of those.
fn long_poll(tool: &str, arguments: &Value) -> Option<Duration> {
    let (_, most) = LONG_POLLS.iter().find(|(name, _)| *name == tool)?;
    if tool == "board_task_claim" && arguments.get("seq").is_some_and(|seq| !seq.is_null()) {
        return None;
    }
    let seconds = arguments.get("wait")?.as_u64()?.min(*most);
    (seconds > 0).then(|| Duration::from_secs(seconds))
}

/// The least the hub holds a call that says its wait in milliseconds
/// (`op_wait`, a blocking `consult_model`, a `job_start` that waits): any
/// shorter one is held as long. Well within [`LONG_POLL_GRACE`].
const WAIT_MS_LEAST: u64 = 5_000;

/// What a call of `tool` asks the hub to wait when it is sent again
/// `elapsed` after it was first sent, as the argument that says it and what
/// is left of it: a long poll's `wait` in whole seconds ([`long_poll`]);
/// the `wait_ms` of a `job_start` that waits for its job, an `op_wait` or a
/// blocking `consult_model`. None for any other call, and for one whose
/// wait the hub refuses to read: sent again as it was.
///
/// A `job_start` with less than [`WAIT_MS_LEAST`] left asks for no wait:
/// the hub answers with its job's id at once. The other two have no such
/// answer, so they ask for the least the hub holds them.
fn wait_left(tool: &str, arguments: &Value, elapsed: Duration) -> Option<(&'static str, u64)> {
    let ms_left = |asked: Duration| u64::try_from(asked.saturating_sub(elapsed).as_millis()).unwrap_or(u64::MAX);
    // As the hub reads each: left out or null says nothing, anything else
    // that is not a whole number is refused.
    let said = |name: &str| match arguments.get(name) {
        None | Some(Value::Null) => Some(None),
        Some(ms) => ms.as_u64().map(Some),
    };
    match tool {
        "job_start" => {
            let left = ms_left(job_wait_within(arguments)?);
            Some(("wait_ms", if left < WAIT_MS_LEAST { 0 } else { left }))
        }
        "op_wait" => {
            let asked = match (said("wait_ms")?, said("timeout_ms")?) {
                // The hub holds one that says `timeout_ms` alone no longer
                // than one that says nothing.
                (None, Some(ms)) => Duration::from_millis(ms.max(WAIT_MS_LEAST)).min(op_wait_within(arguments)),
                _ => op_wait_within(arguments),
            };
            Some(("wait_ms", ms_left(asked).max(WAIT_MS_LEAST)))
        }
        "consult_model" if arguments.get("blocking").and_then(Value::as_bool) != Some(false) => {
            said("wait_ms")?;
            said("timeout_ms")?;
            Some(("wait_ms", ms_left(consult_within(arguments)).max(WAIT_MS_LEAST)))
        }
        _ => long_poll(tool, arguments).map(|asked| ("wait", asked.saturating_sub(elapsed).as_secs())),
    }
}

/// B93: `frame` as it is sent again `elapsed` after it was first sent. A
/// call the hub holds asks only for what is left of its wait
/// ([`wait_left`]): a long poll for the whole seconds of its `wait`, and
/// for 0 once that is gone, which the hub answers at once; one that says
/// `wait_ms` for the milliseconds of it. The node waits [`LONG_POLL_GRACE`]
/// past the first wait, so the hub answers before the node gives up.
/// Anything else, a wait the hub does not wait on included, is sent again
/// exactly as it was. A `timeout_ms` (the older name of `wait_ms`) beside
/// a `wait_ms` written here says the same, so a hub that reads either
/// waits as long.
///
/// A [`TOOL_RUN`] call of one ([`runs`], in any shape) asks the same of the
/// arguments it runs with, where they sit: its `args`, its `arguments`, or
/// a `tool_run` of `tool_run`'s. One whose arguments sit in no object
/// (written into its `name`, or sent as JSON text) is sent again in the
/// canonical shape, `{"name": <tool>, "args": {...}}`, which every hub reads
/// the same.
///
/// A `sidebar_page_call` of one ([`through_view`]) asks the same in the
/// `args` of the call it carries, however it was itself reached; `args` that
/// are no object the hub refuses, and are left as they were.
fn replayed(mut frame: ToolCallFrame, elapsed: Duration) -> ToolCallFrame {
    let ((name, left), tool, at, arguments, in_view) = {
        let run = runs(&frame.tool, &frame.arguments);
        let carried = through_view(&run.tool, &run.arguments);
        let left = match &carried {
            Some((tool, arguments)) => wait_left(tool, arguments, elapsed),
            None => wait_left(&run.tool, &run.arguments, elapsed),
        };
        let Some(left) = left else { return frame };
        let in_view = carried.is_some();
        let arguments = (run.at == ArgsAt::Written).then(|| run.arguments.clone().into_owned());
        (left, run.tool.into_owned(), run.at, arguments, in_view)
    };
    let ask = |args: &mut serde_json::Map<String, Value>| {
        let args = if in_view {
            let Some(carried) = args.get_mut("args").and_then(Value::as_object_mut) else { return };
            carried
        } else {
            args
        };
        args.insert(name.to_owned(), json!(left));
        if name == "wait_ms" && tool != "job_start" && let Some(older) = args.get_mut("timeout_ms").filter(|older| !older.is_null()) {
            *older = json!(left);
        }
    };
    match at {
        ArgsAt::Own => {
            if let Some(own) = frame.arguments.as_object_mut() {
                ask(own);
            }
        }
        ArgsAt::Under(path) => {
            if let Some(under) = pill_proto::tool_run::args_under(&mut frame.arguments, &path) {
                ask(under);
            }
        }
        ArgsAt::Written => {
            let mut args = arguments.unwrap_or_else(|| json!({}));
            if let Some(args) = args.as_object_mut() {
                ask(args);
            }
            frame.arguments = json!({ "name": tool, "args": args });
        }
    }
    frame
}

/// What the harness reads when the hub did not answer a call of `tool`
/// within `wait`: `tool` the one the call runs ([`runs`]), so a
/// `recall_ask` run through `tool_run` is told its way round too. It says
/// where the call stalled (`phase`: the line down, the hub not answering
/// its hello, or connected and silent) and how many calls this node was
/// waiting on. A call that never left the node is said to be safe to retry
/// (nothing of it was done); one that did, if a command, is told how to
/// retry it safely ([`Attempt`]), and a call that does something outside
/// the record that it may still be running.
///
/// One that went out on a line still up, and was cut short by its harness's
/// own limit ([`answer_by`], [`Attempt::capped`]) before the time the node
/// would give the hub, is no silence of the hub's: it says the harness's
/// limit was reached (`phase=harness_limit`), and what became of the call.
fn late(tool: &str, wait: Duration, phase: LinkPhase, waiting: usize, kind: CallKind, attempt: Attempt) -> String {
    let seconds = wait.as_secs().max(1);
    let limited = attempt.capped && attempt.transmitted && phase == LinkPhase::Connected;
    let head = if limited {
        format!("no answer yet after {seconds} seconds, the most this harness lets a tool call wait (phase=harness_limit, node_waiting={waiting}; the hub is connected)")
    } else {
        format!("the hub did not answer within {seconds} seconds (phase={}, node_waiting={waiting})", phase.stalled())
    };
    match (tool, kind) {
        ("recall_ask", _) if limited => format!("{head}: use recall_search, then recall_read on what it finds, instead"),
        ("recall_ask", _) => format!("the hub never answered within {seconds} seconds (phase={}, node_waiting={waiting}): use recall_search, then recall_read on what it finds, instead", phase.stalled()),
        _ if !attempt.transmitted => format!("{head}: the call never left this node (nothing was changed; safe to retry)"),
        // Given up, a blocking consult is stopped by the hub.
        ("consult_model", _) if limited && attempt.stopped => {
            format!("{head}: a consult this call was waiting on was stopped with it and will not answer. Ask again with `blocking: false`, and its answer comes into this thread")
        }
        // Its question stays open, and its answer is steered into the turn.
        ("thread_ask_peer", _) if limited => format!("{head}: the question may be asked already, and its answer then comes into your turn. Asking the same again (same thread, same words) does not ask it twice"),
        (_, CallKind::Reads) if limited => format!("{head}: nothing was changed, and it is safe to call again"),
        // A fetch that went out may still land its ref: what to look at,
        // and where, before fetching again.
        ("branch_fetch", CallKind::MayRun) => format!("{head}: the call may still be running. Check the target ref (`ref_name`, default `refs/pill/handoffs/<branch>`) in the fetched folder before retrying"),
        ("git_fetch", CallKind::MayRun) => format!("{head}: the call may still be running. Check the target ref (`target_ref`, default `refs/remotes/origin/<branch>`, `refs/tags/<tag>` or `refs/pill/handoffs/commits/<12 hex>`) in the fetched folder before retrying"),
        // Its job may have been made all the same: where to look for it. One
        // that waits on the member's approval has no job yet, only its ask.
        ("job_start", CallKind::Command) if !attempt.keyed => {
            format!("{head}: the job may still have started. Check `record_rows` (`collection: \"jobs\"`, or `\"asks\"` if it waits on an approval, `thread` set to this thread's id) before retrying")
        }
        // Renewing never shortens a lease.
        ("item_renew", CallKind::Command) => format!("{head}: the claim may have been renewed all the same, and renewing it again is safe"),
        (_, CallKind::Command) if attempt.keyed => format!("{head}: the change may still be made; retrying with the same idempotency_key is safe (made once)"),
        // An upload that went out may have landed: where to look for it
        // before sending it again.
        ("wiki_asset_upload", CallKind::Command) => format!("{head}: the upload may still have succeeded. Check with `wiki_asset_list` (retrying the same bytes deduplicates to the same asset)"),
        ("deliverable_register", CallKind::Command) => format!("{head}: the registration may still have succeeded. Check with `deliverables_list` (with `include_working_assets` for a working asset) before retrying"),
        ("deliverable_commit_revision", CallKind::Command) => format!("{head}: the revision may still have been added. Check with `deliverables_revisions` before retrying"),
        ("deliverable_commit", CallKind::MayRun) => format!(
            "{head}: the commit may still have succeeded. Check with `deliverables_list` (with `include_working_assets` for a working asset) (or `deliverables_revisions` for an existing deliverable) before retrying to avoid creating a duplicate"
        ),
        ("media_render_update", CallKind::MayRun) => {
            format!("{head}: the update may still have been made and its output registered. Check with `media_render_status` before retrying")
        }
        // Through `tool_run` the hub reads a key only inside `args`.
        (_, CallKind::Command) if attempt.via_tool_run => format!(
            "{head}: the change may still be made. Check before retrying (a new idempotency_key will not deduplicate against this unkeyed attempt; pass the same idempotency_key inside `args` from the first attempt when retries must be once-only)"
        ),
        (_, CallKind::Command) if IDEMPOTENCY_SCHEMA_TOOLS.contains(&tool) => format!(
            "{head}: the change may still be made. Check before retrying (a new idempotency_key will not deduplicate against this unkeyed attempt; pass the same idempotency_key from the first attempt when retries must be once-only)"
        ),
        (_, CallKind::Command) => format!("{head}: the change may still be made. Check before retrying"),
        (_, CallKind::MayRun) => format!("{head}: the call may still be running. Check before retrying"),
        (_, CallKind::Reads) => head,
    }
}

/// The tools whose schema the hub offers with an optional top-level
/// `idempotency_key` (the hub's `tools::IDEMPOTENCY_SCHEMA_TOOLS`; the node
/// does not depend on the hub, so the list is said again here): the sends
/// that reach someone outside, where a retry made twice is seen.
const IDEMPOTENCY_SCHEMA_TOOLS: &[&str] = &["channel_send", "channel_react", "channel_edit", "channel_unsend", "channel_location_request", "assistant_a2a_send", "assistant_a2a_reply", "assistant_request_reply_once"];

/// What a call the hub did not answer in time was, as [`late`] tells a
/// retry: whether it went out at all, whether it gave an idempotency key
/// (at its top, or in a `tool_run` call's `args`), whether it ran through
/// `tool_run`, whether its harness's limit ([`answer_by`]) ended its wait
/// before the node's own time for it, and whether the hub was told to stop
/// it as it was given up ([`Tools::given_up`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Attempt {
    pub transmitted: bool,
    pub keyed: bool,
    pub via_tool_run: bool,
    pub capped: bool,
    pub stopped: bool,
}

impl Attempt {
    fn of(frame: &ToolCallFrame, transmitted: bool) -> Self {
        let run = runs(&frame.tool, &frame.arguments);
        let keyed = run.arguments.get("idempotency_key").and_then(Value::as_str).is_some_and(|key| !key.trim().is_empty());
        Attempt { transmitted, keyed, via_tool_run: run.through_run(), ..Attempt::default() }
    }
}

/// The hub's answer to a call.
pub fn answered(node: &Arc<Node>, result: ToolResult) -> anyhow::Result<()> {
    let Some(waiting) = node.shared.tools.take(&result.call) else {
        anyhow::bail!("nothing waits for call {}: it was answered before, or not in time", result.call);
    };
    anyhow::ensure!(waiting.frame.thread == result.thread, "call {} is thread {}'s, not thread {}'s", result.call, waiting.frame.thread, result.thread);
    // The harness may have gone meanwhile: then nobody reads the answer.
    let _ = waiting.reply.send(result);
    Ok(())
}

/// A relay's first line: the thread's key, the server it is for
/// ([`SERVER_VAR`]) and the harness it is marked for ([`HARNESS_VAR`]), each
/// where its variable says one.
fn relay_opening(key: &str, server: Option<String>, harness: Option<String>) -> Value {
    let mut first = json!({ "key": key });
    for (name, said) in [("server", server), ("harness", harness)] {
        if let Some(said) = said.filter(|said| !said.is_empty()) {
            first[name] = said.into();
        }
    }
    first
}

/// The `tools` subcommand: what a harness starts as the node's tool
/// server. It carries lines between the harness and the running node and
/// knows nothing of what is in them.
pub fn relay() -> anyhow::Result<()> {
    use std::io::{Read, Write};
    let at = std::env::var(ADDRESS_VAR).map_err(|_| anyhow::anyhow!("{ADDRESS_VAR} is not set: this is started by a harness under the node"))?;
    let key = std::env::var(KEY_VAR).map_err(|_| anyhow::anyhow!("{KEY_VAR} is not set"))?;
    let mut to_node = std::net::TcpStream::connect(&at).map_err(|err| anyhow::anyhow!("the node at {at}: {err}"))?;
    let _ = to_node.set_nodelay(true);
    let mut from_node = to_node.try_clone()?;
    let first = relay_opening(&key, std::env::var(SERVER_VAR).ok(), std::env::var(HARNESS_VAR).ok());
    to_node.write_all(format!("{first}\n").as_bytes())?;

    // The node's side ending ends the relay, and so does the harness's.
    std::thread::spawn(move || {
        let mut out = std::io::stdout().lock();
        let mut buffer = [0u8; 16 * 1024];
        loop {
            match from_node.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if out.write_all(&buffer[..n]).and_then(|()| out.flush()).is_err() {
                        break;
                    }
                }
            }
        }
        std::process::exit(0);
    });
    let mut input = std::io::stdin().lock();
    let mut buffer = [0u8; 16 * 1024];
    loop {
        match input.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if to_node.write_all(&buffer[..n]).is_err() {
                    break;
                }
            }
        }
    }
    let _ = to_node.shutdown(std::net::Shutdown::Both);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What Go's `fmt` makes of a format with no arguments, as Antigravity
    /// reads an error: `%%` is `%`, and any other verb says it is missing.
    fn read_as_go_format(text: &str) -> String {
        let (mut read, mut chars) = (String::new(), text.chars());
        while let Some(c) = chars.next() {
            if c != '%' {
                read.push(c);
                continue;
            }
            match chars.find(|c| !matches!(c, ' ' | '+' | '-' | '#' | '.' | '0'..='9')) {
                Some('%') => read.push('%'),
                Some(verb) => read.push_str(&format!("%!{verb}(MISSING)")),
                None => read.push_str("%!(NOVERB)"),
            }
        }
        read
    }

    fn failed(content: Value) -> Value {
        answer(json!(7), json!({ "content": content, "isError": true }))
    }

    /// A failed call's text reaches Antigravity's model as the tool wrote
    /// it: every `%` of every text block is doubled, one already doubled too,
    /// and nothing else of the message changes.
    #[test]
    fn a_failed_calls_percents_are_read_back_as_they_were_written() {
        let conflict = json!({ "rejected": "wiki_conflict", "slug": "pricing", "version": 23, "body": "# Split\n70% Core, 20% Upside\n>=15% relative, 5.0%\nq=a%20b LIKE '%x' 100%% \u{2028}end%" }).to_string();
        assert!(read_as_go_format(&conflict).contains("70%!C(MISSING)ore"), "what this is for");
        for text in ["70% Core", "5.0%", "%", "100%%", "%d %s %20", conflict.as_str()] {
            let line = failed(json!([{ "type": "text", "text": text }, { "type": "text", "text": "no percent" }, { "type": "text", "text": text }])).to_string();
            let escaped = escaped_error_percents(&line).unwrap_or_else(|| panic!("{text:?} goes out as it is"));
            assert_eq!(escaped.iter().filter(|byte| **byte == b'\n').count(), 1, "one line");
            assert!(escaped.ends_with(b"\n") && !String::from_utf8_lossy(&escaped).contains('\u{2028}'), "a line as `json_line` writes it");
            let mut read: Value = serde_json::from_slice(&escaped).unwrap();
            for at in [0, 2] {
                assert_eq!(read["result"]["content"][at]["text"], text.replace('%', "%%"));
                let said = read_as_go_format(read["result"]["content"][at]["text"].as_str().unwrap());
                read["result"]["content"][at]["text"] = said.into();
            }
            assert_eq!(read, serde_json::from_str::<Value>(&line).unwrap(), "read back whole");
        }
    }

    /// In a batch, the failed calls' alone.
    #[test]
    fn a_batchs_failed_calls_alone_are_escaped() {
        let fine = answer(json!(1), json!({ "content": [{ "type": "text", "text": "5% fine" }], "isError": false }));
        let batch = json!([fine, failed(json!([{ "type": "text", "text": "5% off" }])), failure(json!(3), -32601, "5% none")]);
        let read: Value = serde_json::from_slice(&escaped_error_percents(&batch.to_string()).unwrap()).unwrap();
        assert_eq!(read, json!([fine, failed(json!([{ "type": "text", "text": "5%% off" }])), failure(json!(3), -32601, "5% none")]));
    }

    #[test]
    fn a_line_with_no_failed_calls_percent_goes_out_as_it_is() {
        let text = |text: &str| json!([{ "type": "text", "text": text }]);
        for line in [
            answer(json!(1), json!({ "content": text("70% Core, and \"isError\": true in a page"), "isError": false })).to_string(),
            answer(json!(1), json!({ "content": text("70% Core") })).to_string(),
            answer(json!(1), json!({ "tools": [{ "name": "a", "description": "isError 5%" }] })).to_string(),
            failed(text("no percent")).to_string(),
            failed(json!([{ "type": "image", "data": "%", "text": "%", "mimeType": "image/png" }])).to_string(),
            failed(json!("70% Core")).to_string(),
            failure(json!(1), -32600, "isError 5%").to_string(),
            "not JSON: isError 5%".to_owned(),
        ] {
            assert_eq!(escaped_error_percents(&line), None, "{line}");
        }
    }

    /// A line longer than the pipe goes through whole, a success's `%` as
    /// they are, and what a session wrote before it ended still goes out.
    #[tokio::test]
    async fn an_escaped_sessions_lines_go_out_whole_to_its_last() {
        let page = "70% Core ".repeat(3 * ESCAPING_PIPE / 9);
        let fine = answer(json!(1), json!({ "content": [{ "type": "text", "text": page }], "isError": false }));
        let off = failed(json!([{ "type": "text", "text": page }]));
        let (mut session, lines) = tokio::io::duplex(ESCAPING_PIPE);
        let mut sent = Vec::new();
        let writes = async {
            for message in [&fine, &off] {
                session.write_all(&pill_proto::json_line::line(message).unwrap()).await.unwrap();
            }
            session.write_all(b"cut off \xff 5%").await.unwrap();
            drop(session);
        };
        let ((), passed) = tokio::join!(writes, escaping_error_percents(lines, &mut sent));
        passed.unwrap();
        let sent: Vec<&[u8]> = sent.splitn(3, |byte| *byte == b'\n').collect();
        assert_eq!(serde_json::from_slice::<Value>(sent[0]).unwrap(), fine);
        assert_eq!(serde_json::from_slice::<Value>(sent[1]).unwrap()["result"]["content"][0]["text"], page.replace('%', "%%"));
        assert_eq!(sent[2], b"cut off \xff 5%", "the end, with no newline, as it came");
    }

    /// Over the node's own port, as a relay connects: a failed call of each
    /// of its servers (`pill`, `pill_cua`, a hub MCP server) is escaped for
    /// a relay marked for Antigravity alone. One marked for none (every other
    /// harness's, and `pill-tool`, with the same key of the same Antigravity
    /// thread) or for another harness reads it as it is.
    #[tokio::test]
    async fn a_relay_marked_for_antigravity_alone_is_sent_escaped_errors() {
        let place = crate::node::test_node::Place::new("escaped-errors");
        let node = place.node().await;
        let tools = &node.shared.tools;
        let mcp = pill_proto::mcp_relay_server(&"mcp_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap());
        run(&node);
        for server in [None, Some(crate::cua::RELAY_SERVER), Some(mcp.as_str())] {
            for (harness, escaped) in [(Some("antigravity"), true), (None, false), (Some(""), false), (Some("claude-code"), false), (Some("codex"), false)] {
                let case = format!("{server:?} for {harness:?}");
                let row = place.thread(node.store(), "antigravity-thread", None);
                let key = node.store().tools_key(&row.thread).unwrap();
                let (read, mut write) = tokio::net::TcpStream::connect(tools.address()).await.unwrap().into_split();
                let mut lines = BufReader::new(read).lines();
                let opening = relay_opening(&key, server.map(str::to_owned), harness.map(str::to_owned));
                write.write_all(format!("{opening}\n").as_bytes()).await.unwrap();
                let mut ask = async |message: Value| -> Value {
                    write.write_all(&pill_proto::json_line::line(&message).unwrap()).await.unwrap();
                    loop {
                        let line = tokio::time::timeout(Duration::from_secs(20), lines.next_line()).await.expect(&case).unwrap().expect(&case);
                        let said: Value = serde_json::from_str(&line).unwrap();
                        if said["id"] == message["id"] {
                            return said;
                        }
                    }
                };
                // Answered (by each in its own way) once the session is open.
                ask(json!({ "jsonrpc": "2.0", "id": 1, "method": "ping" })).await;
                let call = |id: u64| json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": { "name": "probe-70%Core-5.0%", "arguments": {} } });
                if server.is_none() {
                    let said = ask(call(2)).await;
                    assert_eq!(said["result"]["isError"], true, "{case}: {said}");
                    let name = if escaped { "probe-70%%Core-5.0%%" } else { "probe-70%Core-5.0%" };
                    assert_eq!(said["result"]["content"][0]["text"], format!("this thread has no tool named {name}"), "{case}");
                }
                // Every server refuses a draining slot's calls alike.
                tools.mark_draining(&key, "50% Pi");
                let said = ask(call(3)).await;
                assert_eq!(said["result"]["isError"], true, "{case}: {said}");
                assert_eq!(said["result"]["content"][0]["text"], draining_refusal(if escaped { "50%% Pi" } else { "50% Pi" }), "{case}");
            }
        }
    }

    /// A relay's first line says what its variables do, and no more: one
    /// with none is told from `pill-tool`'s by nothing.
    #[test]
    fn a_relay_opens_with_what_its_variables_say() {
        let said = |text: &str| Some(text.to_owned());
        assert_eq!(relay_opening("tk", None, None), json!({ "key": "tk" }));
        assert_eq!(relay_opening("tk", said(""), said("")), json!({ "key": "tk" }));
        assert_eq!(relay_opening("tk", said("cua"), None), json!({ "key": "tk", "server": "cua" }));
        assert_eq!(relay_opening("tk", said("mcp:1"), said("antigravity")), json!({ "key": "tk", "server": "mcp:1", "harness": "antigravity" }));
    }

    /// NH-3, Review 2 P2-7: a draining slot's tool call is answered refused
    /// as a tool's own failure (never a JSON-RPC error a client gives up
    /// on); its handshake, listings and notifications go on as ever.
    #[test]
    fn a_draining_slots_tool_call_alone_is_answered_refused() {
        let refused = draining_answer(&json!({ "jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": { "name": "click" } }), "pi").unwrap();
        assert_eq!((refused["id"].clone(), refused["result"]["isError"].clone()), (json!(4), json!(true)));
        assert_eq!(refused["result"]["content"][0]["text"], draining_refusal("pi"));
        assert!(refused.get("error").is_none());
        for message in [
            json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }),
            json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }),
            json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
            json!({ "jsonrpc": "2.0", "method": "tools/call", "params": { "name": "click" } }),
        ] {
            assert!(draining_answer(&message, "pi").is_none(), "{message}");
        }
    }

    /// HC-1E: a list is sent with only what a harness uses of each tool:
    /// the model's view of every tool (name, title, words, input schema,
    /// annotations) is the same, byte for byte, and the rest is gone.
    #[test]
    fn a_listed_tool_keeps_what_the_model_sees_and_drops_what_nobody_reads() {
        let input = json!({ "type": "object", "properties": { "pid": { "type": "integer", "description": "Target process ID." } }, "required": ["pid"], "additionalProperties": false });
        let output = json!({ "anyOf": [{ "type": "object", "properties": { "effect": { "enum": ["confirmed", "partial", "unverifiable", "suspected_noop", "refused"] }, "delivery": { "type": "object", "properties": { "mode": { "enum": ["background", "foreground"] } } } } }, { "type": "null" }] });
        let annotations = json!({ "destructiveHint": true, "idempotentHint": false, "openWorldHint": true, "readOnlyHint": false });
        let driver = |name: &str| {
            json!({
                "name": name,
                "title": format!("{name}, titled"),
                "description": format!("{name}: clicks an element by token or a point; escalates from AX to pixel to foreground."),
                "inputSchema": input,
                "outputSchema": output,
                "annotations": annotations,
                "_meta": { "pill.dev/kind": "pointer" },
                "icons": [{ "src": "data:image/svg+xml;base64,PHN2Zy8+", "mimeType": "image/svg+xml" }],
                "capabilities": ["input.pointer.click", "input.pointer.click.left", "accessibility.element_tokens", "input.delivery_mode"],
                "risk": { "class": "r1", "enforcement": "active", "operation_sensitive": false, "version": "1" },
            })
        };
        let tools: Vec<Value> = ["click", "drag", "type_text", "scroll"].into_iter().map(driver).collect();
        let before = serde_json::to_vec(&json!({ "tools": tools })).unwrap().len();
        let slim = slim_listed(tools.clone());
        let after = serde_json::to_vec(&json!({ "tools": slim })).unwrap().len();
        for (sent, whole) in slim.iter().zip(&tools) {
            for field in LISTED_FIELDS {
                assert_eq!(sent[field], whole[field], "{field} of {} is sent as it came", whole["name"]);
            }
            assert_eq!(sent.as_object().unwrap().len(), LISTED_FIELDS.len(), "every field kept, and nothing else: {sent}");
            assert!(sent.get("outputSchema").is_none() && sent.get("risk").is_none() && sent.get("capabilities").is_none(), "{sent}");
        }
        assert!(after * 100 <= before * 70, "a list sent {after} of {before} bytes");
        // A list with nothing to drop (the hub's own) is sent as it is.
        let hub = listed_all(&[ToolSpec { name: "say_back".into(), description: "Gives a word back.".into(), input: json!({ "type": "object" }), reads: true, ..ToolSpec::default() }], true);
        assert_eq!(slim_listed(hub.clone()), hub);
    }

    /// The node's own tools reached over HTTP: the thread's port, `/mcp`
    /// or `/mcp/cua`, its key as a bearer token, never shown by `{:?}`.
    #[test]
    fn a_tool_server_over_http_is_the_nodes_port_and_the_threads_key_kept_out_of_debug() {
        let server = HttpToolServer::new(SERVER, format!("http://127.0.0.1:4711{}", http::PILL_PATH), "tk_secret");
        assert_eq!((server.url.as_str(), server.headers["Authorization"].as_str()), ("http://127.0.0.1:4711/mcp", "Bearer tk_secret"));
        assert!(!server.pre_approved);
        let shown = format!("{server:?}");
        assert!(!shown.contains("tk_secret") && shown.contains("Authorization"), "{shown}");
    }

    /// Every harness's run carries the thread's tool server and key, for
    /// `pill-tool` run from its shell (the same names the shim reads); a
    /// run with no key or no address carries neither.
    #[test]
    fn every_harness_run_tells_pill_tool_where_its_tool_server_is() {
        assert_eq!((ADDRESS_VAR, KEY_VAR), (pill_shim::tool::ADDRESS_VAR, pill_shim::tool::KEY_VAR), "the names `pill-tool` reads");
        for harness in ["claude-code", "codex", "antigravity", "muse", "pi"] {
            let mut env = std::collections::BTreeMap::from([("HOME".to_owned(), format!("/h/{harness}"))]);
            expose(&mut env, "127.0.0.1:4711", Some("tk_thread"));
            assert_eq!((env["PILL_TOOLS_AT"].as_str(), env["PILL_TOOLS_KEY"].as_str()), ("127.0.0.1:4711", "tk_thread"), "{harness}");
        }
        for (at, key) in [("127.0.0.1:4711", None), ("127.0.0.1:4711", Some("")), ("", Some("tk"))] {
            let mut env = std::collections::BTreeMap::new();
            expose(&mut env, at, key);
            assert!(env.is_empty(), "{at:?} {key:?}");
        }
        // As `before_run` decides it: a thread's own run, never a VM's guest
        // nor a system job.
        let thread: ThreadId = "thr_01M9ECNYV31QHP2887N7N10837".parse().unwrap();
        let mut run = std::collections::BTreeMap::new();
        expose_for_run(&mut run, Some(&thread), false, "127.0.0.1:4711", Some("tk_thread"));
        assert_eq!(run.get("PILL_TOOLS_KEY").map(String::as_str), Some("tk_thread"), "a thread's run");
        let mut guest = std::collections::BTreeMap::new();
        expose_for_run(&mut guest, Some(&thread), true, "127.0.0.1:4711", Some("tk_thread"));
        assert!(guest.is_empty(), "an Isolated VM's guest never reads the key");
        let mut job = std::collections::BTreeMap::new();
        expose_for_run(&mut job, None, false, "127.0.0.1:4711", Some("tk_thread"));
        assert!(job.is_empty(), "a system job has no tool server");
    }

    /// The hub's tool that finds a tiered thread's other tools.
    const TOOL_FIND: &str = "tool_find";

    /// B119: every `(turn_running, holds_model_work, stopping)`. A call
    /// passes while a turn runs or the harness holds model work between
    /// turns, unless a stop is under way; with neither, "turn has ended"
    /// comes first, whatever the stop.
    #[test]
    fn a_call_passes_with_a_turn_or_background_model_work_and_no_stop() {
        use GateRefusal::{NoActiveWork, Stopping};
        let table = [
            ((false, false, false), Err(NoActiveWork)),
            ((false, false, true), Err(NoActiveWork)),
            ((false, true, false), Ok(())),
            ((false, true, true), Err(Stopping)),
            ((true, false, false), Ok(())),
            ((true, false, true), Err(Stopping)),
            ((true, true, false), Ok(())),
            ((true, true, true), Err(Stopping)),
        ];
        for ((turn_running, holds_model_work, stopping), expected) in table {
            assert_eq!(gate_call(turn_running, holds_model_work, stopping), expected, "turn_running={turn_running} holds_model_work={holds_model_work} stopping={stopping}");
        }
        assert_eq!(TURN_ENDED, "this thread's turn has ended: it can call nothing until its next turn", "the words harnesses and tests read");
    }

    #[test]
    fn a_tool_is_listed_with_an_object_for_its_input_whatever_the_hub_sent() {
        let bare = ToolSpec { name: "n".into(), ..ToolSpec::default() };
        assert_eq!(listed(&bare), json!({ "name": "n", "description": "", "inputSchema": { "type": "object" } }));
        let shaped = ToolSpec {
            name: "n".into(),
            description: "what it is for".into(),
            input: json!({ "type": "object", "properties": { "title": { "type": "string" } }, "required": ["title"] }),
            // The label is for a person's list, not for the harness.
            label: Some("Looked a title up".into()),
            reads: true,
        };
        assert_eq!(listed(&shaped)["inputSchema"]["required"], json!(["title"]));
        assert_eq!(listed(&shaped)["description"], "what it is for");
        assert_eq!(listed(&shaped)["annotations"], json!({ "readOnlyHint": true }), "a tool that only reads is said to");
        assert!(listed(&shaped).get("label").is_none() && listed(&shaped).get("title").is_none());
    }

    /// Computer use's server is the node's own relay, marked for computer
    /// use and pre-approved, under the thread's own key; the hub's tools'
    /// server carries neither mark.
    #[test]
    fn the_computer_use_server_is_the_threads_own_relay_marked() {
        let dir = std::env::temp_dir().join(format!("pill-tools-cua-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(&dir.join("node.db")).unwrap();
        let thread: ThreadId = "thr_01M9ECNYV31QHP2887N7N10837".parse().unwrap();
        store
            .add_thread(&crate::store::ThreadRow {
                thread: thread.clone(),
                chat: "chat-1".into(),
                title: String::new(),
                harness: "codex".into(),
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
        let tools = Tools::open().unwrap();
        let pill = tools.server_for(&store, &thread).expect("the hub's tools' server");
        let cua = tools.cua_server_for(&store, &thread).expect("computer use's server");
        assert_eq!(cua.name, pill_proto::cua::CUA_SERVER);
        assert_eq!((cua.command.as_str(), cua.args.as_slice()), (pill.command.as_str(), pill.args.as_slice()));
        assert_eq!(cua.env[KEY_VAR], pill.env[KEY_VAR], "the same thread's key");
        assert_eq!(cua.env[SERVER_VAR], crate::cua::RELAY_SERVER);
        assert_eq!(cua.env[zeron_harness::approval::PRE_APPROVED_MCP_ENV], "1");
        assert!(!pill.env.contains_key(SERVER_VAR) && !pill.env.contains_key(zeron_harness::approval::PRE_APPROVED_MCP_ENV));
        // Only the hub's tools are said to take calls in parallel: not the
        // desktop's, nor a hub MCP server's, which Pill did not write.
        let given = pill_proto::ResolvedMcpServer { id: "mcp_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap(), name: "docs".into(), local: false, integration: None, safety_notes: Vec::new() };
        let docs = tools.mcp_server_for(&store, &thread, &given).expect("a hub MCP server's relay");
        assert_eq!(docs.name, "docs");
        assert_eq!((pill.supports_parallel_tool_calls, cua.supports_parallel_tool_calls, docs.supports_parallel_tool_calls), (true, false, false));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `wait_on_background` is listed, with when to call it, only to a
    /// thread whose agent is woken as background work ends; never twice,
    /// and never as the hub's.
    #[test]
    fn wait_on_background_is_listed_only_where_the_agent_waits() {
        let hub = [
            ToolSpec { name: "board_read".into(), ..ToolSpec::default() },
            ToolSpec { name: WAIT_ON_BACKGROUND.into(), description: "the hub's".into(), ..ToolSpec::default() },
        ];
        let names = |tools: &[Value]| tools.iter().map(|tool| tool["name"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
        let waking = listed_all(&hub, true);
        assert_eq!(names(&waking), ["board_read", WAIT_ON_BACKGROUND]);
        let wait = &waking[1];
        assert_eq!(wait["inputSchema"]["required"], json!(["task_ids"]));
        assert_eq!(wait["inputSchema"]["properties"]["task_ids"]["type"], "array");
        assert_eq!(wait["inputSchema"]["properties"]["waiting"]["type"], "boolean");
        assert_eq!(wait["description"], WAIT_ON_BACKGROUND_DESCRIPTION);
        assert!(serde_json::to_string(wait).unwrap().len() < 1400, "as compact as the engine's own");
        assert_eq!(names(&listed_all(&hub, false)), ["board_read"]);
        assert!(names(&listed_all(&[], false)).is_empty());

        let told = initialized("2025-06-18", true);
        assert_eq!(told["protocolVersion"], "2025-06-18");
        assert_eq!(told["serverInfo"], json!({ "name": SERVER, "version": crate::update::version() }), "the node's own version, as stamped");
        assert!(told["instructions"].as_str().unwrap().contains("call `wait_on_background`"));
        assert!(told["instructions"].as_str().unwrap().contains(r#"{"task_ids": ["<id>"]}"#), "names the list, never a bare task id");
        assert!(!WAITS_INSTRUCTIONS.contains("task id") && WAIT_ON_BACKGROUND_DESCRIPTION.contains("`task_ids`"));
        for text in [WAIT_ON_BACKGROUND_DESCRIPTION, WAITS_INSTRUCTIONS] {
            assert!(text.contains("`job_start`") && text.contains("wakes you"), "says a job needs no mark: {text}");
        }
        // A job started with `notify_on_end: false` wakes nobody: each
        // says so, and where to wait on it instead, never "ends your turn".
        for text in [WAIT_ON_BACKGROUND_DESCRIPTION, WAITS_INSTRUCTIONS, PILL_OPS_WAKE] {
            assert!(text.contains("unless started with `notify_on_end: false` (`op_wait` waits on those)"), "{text}");
        }
        let quiet = initialized("1999-01-01", false);
        assert_eq!(quiet["protocolVersion"], VERSIONS[0]);
        assert!(quiet.get("instructions").is_none());
        for text in [WAIT_ON_BACKGROUND_DESCRIPTION, WAITS_INSTRUCTIONS] {
            assert!(!text.contains("Zeron") && !text.contains("chat"), "{text}");
        }
    }

    /// A key revoked ends what it opened at once, a read already waiting
    /// and lines already buffered with it, and leaves another key's open.
    #[tokio::test]
    async fn a_revoked_key_ends_every_read_it_opened_and_no_other() {
        let tools = Tools::open().unwrap();
        let (mut ours, theirs) = tokio::io::duplex(1024);
        let (_kept, others) = tokio::io::duplex(1024);
        let mut lines = tools.until_revoked("tk_old", BufReader::new(theirs)).lines();
        let mut buffered = tools.until_revoked("tk_old", BufReader::new(&b"one\ntwo\n"[..])).lines();
        let mut other = tools.until_revoked("tk_new", BufReader::new(others)).lines();
        ours.write_all(b"first\nsecond, unfinished").await.unwrap();
        assert_eq!(lines.next_line().await.unwrap().as_deref(), Some("first"));
        assert_eq!(buffered.next_line().await.unwrap().as_deref(), Some("one"));
        let waiting = tokio::spawn(async move { lines.next_line().await });
        tokio::task::yield_now().await;
        tools.revoke_key("tk_old");
        let ended = tokio::time::timeout(Duration::from_secs(5), waiting).await.expect("woken").unwrap();
        assert_eq!(ended.unwrap_err().to_string(), REVOKED);
        assert!(buffered.next_line().await.is_err(), "a line it sent before is not taken after");
        assert!(tokio::time::timeout(Duration::from_millis(50), other.next_line()).await.is_err(), "another key's is still open");
        drop((buffered, other));
        tools.until_revoked("tk_third", tokio::io::empty());
        assert!(!tools.revoked.lock().unwrap().contains_key("tk_new"), "a key nothing holds open is let go");
    }

    /// A call of `wait_on_background` is made of the engine in this
    /// process, `AwaitBackground` for the thread's own chat, and answers as
    /// the engine's own server did; what the engine refuses reads as its
    /// reason, and a malformed call reaches nothing.
    #[tokio::test]
    async fn wait_on_background_is_made_of_the_engine_for_the_threads_chat() {
        let asked = Arc::new(Mutex::new(Vec::<(String, Value)>::new()));
        let engine = |reply: anyhow::Result<Value>| {
            let asked = asked.clone();
            move |method: &'static str, params: Value| {
                asked.lock().unwrap().push((method.to_owned(), params));
                std::future::ready(reply)
            }
        };
        let said = wait_on_background("chat-1", &json!({ "task_ids": ["b1", "b2"] }), engine(Ok(json!({ "matched": ["b1"], "unmatched": ["b2"] })))).await.unwrap();
        assert_eq!(
            asked.lock().unwrap().pop().unwrap(),
            (CALL_AWAIT_BACKGROUND.to_owned(), json!({ "chatId": "chat-1", "taskIds": ["b1", "b2"], "waiting": true }))
        );
        let said: Value = serde_json::from_str(&said).unwrap();
        assert_eq!(said["matched"], json!(["b1"]));
        assert_eq!(said["unmatched"], json!(["b2"]));
        assert!(said["message"].as_str().unwrap().contains("waiting on that work"));

        let said = wait_on_background("chat-1", &json!({ "task_ids": ["b1"], "waiting": false }), engine(Ok(json!({ "matched": ["b1"], "unmatched": [] })))).await.unwrap();
        assert_eq!(asked.lock().unwrap().pop().unwrap().1["waiting"], false);
        assert_eq!(serde_json::from_str::<Value>(&said).unwrap()["message"], "No longer waited on.");

        let said = wait_on_background("chat-1", &json!({ "task_ids": ["gone"], "waiting": null }), engine(Ok(json!({ "matched": [], "unmatched": ["gone"] })))).await.unwrap();
        assert!(serde_json::from_str::<Value>(&said).unwrap()["message"].as_str().unwrap().starts_with("None of those"));

        let refused = wait_on_background(
            "chat-1",
            &json!({ "task_ids": ["b1"] }),
            engine(Err(anyhow::anyhow!("{}: This agent's runtime doesn't wake it", CALL_AWAIT_BACKGROUND))),
        )
        .await
        .unwrap_err();
        assert_eq!(refused, "This agent's runtime doesn't wake it");
        asked.lock().unwrap().clear();

        for bad in [
            json!({ "task_ids": [1.5] }),
            json!({ "task_ids": [true] }),
            json!({ "task_id": false }),
            json!({ "task_ids": { "id": "b1" } }),
            json!({ "task_ids": ["b1"], "waiting": "yes" }),
            json!(["b1"]),
            // An explicit empty or blank list names nothing on purpose.
            json!({ "task_ids": [] }),
            json!({ "task_ids": "[]" }),
            json!({ "task_id": [] }),
            json!({ "task_ids": [" "] }),
            json!({ "task_ids": ["b1", ""] }),
            json!({ "task_ids": " " }),
        ] {
            let refused = wait_on_background("chat-1", &bad, engine(Ok(json!({})))).await;
            assert!(refused.is_err(), "{bad}");
        }
        let refused = wait_on_background("chat-1", &json!({ "task_ids": { "id": "b1" } }), engine(Ok(json!({})))).await.unwrap_err();
        assert!(refused.contains(r#"{"task_ids": ["<id>"]}"#), "the refusal shows the shape: {refused}");
        assert!(asked.lock().unwrap().is_empty(), "a malformed call never reaches the engine");
    }

    /// A call that names no ids (Muse Code 1.5.0 passes `{}` to a tool whose
    /// schema its `tool_search` never showed the model) reaches the engine
    /// as an empty `taskIds`: what it means is the runtime's to say.
    #[tokio::test]
    async fn wait_on_background_naming_no_ids_asks_the_engine_with_none() {
        let asked = Arc::new(Mutex::new(Vec::<Value>::new()));
        let engine = |matched: Value| {
            let asked = asked.clone();
            move |_: &'static str, params: Value| {
                asked.lock().unwrap().push(params);
                std::future::ready(Ok(json!({ "matched": matched, "unmatched": [] })))
            }
        };
        for none in [json!({}), Value::Null, json!({ "task_ids": null }), json!({ "task_ids": null, "task_id": null })] {
            let said = wait_on_background("chat-1", &none, engine(json!(["bg-1"]))).await.unwrap();
            let said: Value = serde_json::from_str(&said).unwrap();
            assert_eq!(said["matched"], json!(["bg-1"]), "{none}");
            assert!(said["message"].as_str().unwrap().contains("waiting on that work"), "{said}");
            assert_eq!(asked.lock().unwrap().pop().unwrap(), json!({ "chatId": "chat-1", "taskIds": [], "waiting": true }));
        }
        let said = wait_on_background("chat-1", &json!({}), engine(json!([]))).await.unwrap();
        let said: Value = serde_json::from_str(&said).unwrap();
        assert_eq!(said["message"], "No background task you started this turn is running now: nothing is waited on.");
    }

    /// The real engine behind the call, no stand-in: a call naming no ids
    /// reaches `AwaitBackground` (answered for the chat, which runs nothing
    /// here), and more than 20 ids are still refused there.
    #[tokio::test]
    async fn wait_on_background_reaches_the_real_engine() {
        let dir = std::env::temp_dir().join(format!("pill-node-engine-wait-{}", uuid::Uuid::new_v4()));
        let core = zeron_engine::EngineCore::assemble(
            &dir,
            Arc::new(zeron_engine::HarnessRegistry::new()),
            zeron_proto::HarnessId::Mock,
            None,
        )
        .unwrap();
        let client = Arc::new(zeron_rpc::memory_client(core.rpc_service()));
        let engine = || {
            let client = client.clone();
            move |method: &'static str, params: Value| async move {
                client.call(method, params).await.map_err(|err| anyhow::anyhow!("{method}: {err}"))
            }
        };
        let refused = wait_on_background("chat-idle", &json!({}), engine()).await.unwrap_err();
        assert!(refused.contains("no running agent"), "past the engine's id check, to the chat: {refused}");
        let many: Vec<String> = (0..21).map(|i| format!("b{i}")).collect();
        let refused = wait_on_background("chat-idle", &json!({ "task_ids": many }), engine()).await.unwrap_err();
        assert!(refused.contains("task ids"), "{refused}");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// One id passed the way an agent was once told of it ("its task id"):
    /// `task_id`, or `task_ids` as a single string, reaches the engine as
    /// the same one-id list `task_ids: ["b1"]` does.
    #[test]
    fn a_single_task_id_is_taken_as_a_list_of_one() {
        for (given, ids) in [
            (json!({ "task_ids": ["b1", "b2"] }), vec!["b1", "b2"]),
            (json!({ "task_ids": "b1" }), vec!["b1"]),
            (json!({ "task_id": "b1" }), vec!["b1"]),
            (json!({ "task_id": ["b1"] }), vec!["b1"]),
            (json!({ "task_ids": null, "task_id": "b1" }), vec!["b1"]),
            (json!({ "task_ids": ["b1"], "task_id": "b2" }), vec!["b1"]),
            (json!({ "task_ids": "[\"b1\", \"b2\"]" }), vec!["b1", "b2"]),
            (json!({ "task_id": " [\"b1\"]" }), vec!["b1"]),
            // Ids as Muse Code reports a yielded command's: `session_id: 1`.
            (json!({ "task_ids": ["work.v1.managed_bash.sha256.e7d5", 1, "exec-1-1"] }), vec!["work.v1.managed_bash.sha256.e7d5", "1", "exec-1-1"]),
            (json!({ "task_id": 1 }), vec!["1"]),
            (json!({ "task_ids": "[\"w\", 2]" }), vec!["w", "2"]),
            (json!({}), vec![]),
            (json!({ "task_ids": null }), vec![]),
        ] {
            assert_eq!(task_ids_of(&given), Some(ids.into_iter().map(str::to_owned).collect()), "{given}");
        }
        // A bracketed string that is no list of strings is refused, never a
        // literal id.
        for bad in [
            json!({ "task_ids": "[1.5]" }),
            json!({ "task_id": "[unclosed" }),
            json!({ "task_ids": [{ "id": "b1" }] }),
            json!({ "task_ids": [] }),
            json!({ "task_ids": "[]" }),
            json!({ "task_id": [] }),
            json!({ "task_ids": [" "] }),
            json!({ "task_ids": "" }),
        ] {
            assert_eq!(task_ids_of(&bad), None, "{bad}");
        }
    }

    /// The handles of Pill's own operations (`job_start`'s job id, a
    /// consult's, a peer question's) are told apart from a runtime's
    /// background task ids: a deliberate strict subset of what the hub's
    /// `op_wait` reads as one (`hub::ops::Kind::of`), so a bare prefix or a
    /// malformed rest (`job_123`, `cst_xyz`) stays the runtime's.
    #[test]
    fn pill_ops_are_told_from_runtime_task_ids() {
        for op in ["job_01MAEKG2V9F1Y352BQ9JYHE7T4", " job_01MAEKG2V9F1Y352BQ9JYHE7T4 ", "cst_0123456789abcdef", "pa_01ARZ3NDEKTSV4RRFFQ69G5FAV"] {
            assert!(is_pill_op(op), "{op}");
        }
        // Claude Code's shell and agent ids, Muse Code's, and prefixes alone.
        for task in ["b1", "bvx3k9q2m", "a4f1c2d3e", "work.v1.managed_bash.sha256.e7d5", "1", "exec-1-1", "job_", "cst_", "pa_", "job_123", "cst_xyz", "pa_a b", "JOB_01MAEKG2V9F1Y352BQ9JYHE7T4"] {
            assert!(!is_pill_op(task), "{task}");
        }
    }

    /// A `job_start` job's id (as the report that found it named it), a
    /// consult's or a peer question's never reaches the engine, which never
    /// lists one and would say it ended: it is answered as one of Pill's own
    /// operations, which wake the thread themselves. Named with a runtime's
    /// own ids, those still reach the engine alone.
    #[tokio::test]
    async fn wait_on_background_answers_pill_ops_without_the_engine() {
        let asked = Arc::new(Mutex::new(Vec::<Value>::new()));
        let engine = |reply: Value| {
            let asked = asked.clone();
            move |_: &'static str, params: Value| {
                asked.lock().unwrap().push(params);
                std::future::ready(Ok(reply))
            }
        };
        let job = "job_01MAEKG2V9F1Y352BQ9JYHE7T4";
        let said = wait_on_background("chat-1", &json!({ "task_ids": [job] }), engine(json!({}))).await.unwrap();
        let said: Value = serde_json::from_str(&said).unwrap();
        assert!(asked.lock().unwrap().is_empty(), "a job's id alone asks the engine nothing");
        assert_eq!(said["pill_ops"], json!([job]));
        assert_eq!((said["matched"].clone(), said["unmatched"].clone()), (json!([]), json!([])), "never said ended: {said}");
        let message = said["message"].as_str().unwrap();
        assert!(!message.starts_with("None of those") && message.contains("Pill wakes you"), "{message}");

        // Its singular form, a consult and a peer question alike; and
        // `waiting: false` marks nothing to take back.
        for call in [
            json!({ "task_id": job }),
            json!({ "task_ids": ["cst_0123456789abcdef", "pa_01ARZ3NDEKTSV4RRFFQ69G5FAV"] }),
            json!({ "task_ids": [job], "waiting": false }),
        ] {
            let said: Value = serde_json::from_str(&wait_on_background("chat-1", &call, engine(json!({}))).await.unwrap()).unwrap();
            assert!(said["pill_ops"].as_array().is_some_and(|ops| !ops.is_empty()) && said["message"] == PILL_OPS_WAKE, "{call}: {said}");
        }
        assert!(asked.lock().unwrap().is_empty());

        // With a runtime's own id: that id alone reaches the engine, and
        // the answer says both.
        let said = wait_on_background("chat-1", &json!({ "task_ids": ["b1", job] }), engine(json!({ "matched": ["b1"], "unmatched": [] })))
            .await
            .unwrap();
        assert_eq!(asked.lock().unwrap().pop().unwrap(), json!({ "chatId": "chat-1", "taskIds": ["b1"], "waiting": true }));
        let said: Value = serde_json::from_str(&said).unwrap();
        assert_eq!((said["matched"].clone(), said["unmatched"].clone(), said["pill_ops"].clone()), (json!(["b1"]), json!([]), json!([job])));
        let message = said["message"].as_str().unwrap();
        assert!(message.contains("waiting on that work") && message.ends_with(PILL_OPS_WAKE), "{message}");

        // Echoed as the handles they are: trimmed, each once, first seen
        // first, alone or beside a runtime's own id.
        let consult = "cst_0123456789abcdef";
        let call = json!({ "task_ids": [format!(" {job} "), consult, job, format!("{consult}\n"), job] });
        let said: Value = serde_json::from_str(&wait_on_background("chat-1", &call, engine(json!({}))).await.unwrap()).unwrap();
        assert!(asked.lock().unwrap().is_empty());
        assert_eq!(said["pill_ops"], json!([job, consult]), "{said}");
        let call = json!({ "task_ids": ["b1", consult, format!(" {job}"), consult] });
        let said = wait_on_background("chat-1", &call, engine(json!({ "matched": ["b1"], "unmatched": [] }))).await.unwrap();
        assert_eq!(asked.lock().unwrap().pop().unwrap(), json!({ "chatId": "chat-1", "taskIds": ["b1"], "waiting": true }));
        let said: Value = serde_json::from_str(&said).unwrap();
        assert_eq!(said["pill_ops"], json!([consult, job]), "{said}");

        // The engine's refusal for the runtime's ids still stands.
        let refused = wait_on_background("chat-1", &json!({ "task_ids": ["b1", job] }), |_: &'static str, _: Value| {
            std::future::ready(Err::<Value, _>(anyhow::anyhow!("{}: This agent's runtime doesn't wake it", CALL_AWAIT_BACKGROUND)))
        })
        .await
        .unwrap_err();
        assert_eq!(refused, "This agent's runtime doesn't wake it");

        // Over the real engine, for a chat running nothing: a job's id is
        // still answered, never refused for the run it does not need.
        let dir = std::env::temp_dir().join(format!("pill-node-engine-wait-op-{}", uuid::Uuid::new_v4()));
        let core = zeron_engine::EngineCore::assemble(&dir, Arc::new(zeron_engine::HarnessRegistry::new()), zeron_proto::HarnessId::Mock, None).unwrap();
        let client = Arc::new(zeron_rpc::memory_client(core.rpc_service()));
        let real = move |method: &'static str, params: Value| {
            let client = client.clone();
            async move { client.call(method, params).await.map_err(|err| anyhow::anyhow!("{method}: {err}")) }
        };
        let said: Value = serde_json::from_str(&wait_on_background("chat-idle", &json!({ "task_ids": [job] }), real).await.unwrap()).unwrap();
        assert_eq!(said["pill_ops"], json!([job]));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The singular form makes the same call of the engine as the list.
    #[tokio::test]
    async fn wait_on_background_takes_a_singular_task_id() {
        let asked = Arc::new(Mutex::new(Vec::<Value>::new()));
        let engine = {
            let asked = asked.clone();
            move |_: &'static str, params: Value| {
                asked.lock().unwrap().push(params);
                std::future::ready(Ok(json!({ "matched": ["b1"], "unmatched": [] })))
            }
        };
        let said = wait_on_background("chat-1", &json!({ "task_id": "b1" }), engine).await.unwrap();
        assert!(serde_json::from_str::<Value>(&said).unwrap()["message"].as_str().unwrap().contains("waiting on that work"));
        assert_eq!(asked.lock().unwrap().pop().unwrap(), json!({ "chatId": "chat-1", "taskIds": ["b1"], "waiting": true }));
    }

    #[test]
    fn a_call_reads_as_the_hub_worded_it_or_by_the_tools_name() {
        let listed = [
            ToolSpec { name: "look_up".into(), label: Some(" Looked a word up ".into()), ..ToolSpec::default() },
            ToolSpec { name: "bare".into(), ..ToolSpec::default() },
            ToolSpec { name: "blank".into(), label: Some("  ".into()), ..ToolSpec::default() },
        ];
        assert_eq!(label_for(&listed, "look_up"), "Looked a word up");
        assert_eq!(label_for(&listed, "bare"), "bare");
        assert_eq!(label_for(&listed, "blank"), "blank");
        assert_eq!(label_for(&listed, "taken_away_since"), "taken_away_since");
        let call = json!({ "kind": "mcp", "server": SERVER, "tool": "look_up" });
        assert_eq!(tool_of(&call).as_deref(), Some("look_up"));
        assert_eq!(tool_of(&json!({ "kind": "mcp", "server": "another", "tool": "look_up" })).as_deref(), None);
    }

    /// B49: a line never carries U+2028 or U+2029 raw, so a harness that
    /// splits its input as Node's `readline` does cannot cut a message in
    /// two; the message reads back exactly, multi-byte text and all.
    #[test]
    fn a_line_escapes_the_line_and_paragraph_separators_and_reads_back_the_same() {
        let text = "one\u{2028}two\u{2029}three \u{e9}\u{1f600} \u{2027}\u{202a} \\u2028 already escaped\nnext";
        let message = answer(json!(7), json!({ "content": [{ "type": "text", "text": text }], "isError": false }));
        let line = pill_proto::json_line::line(&message).unwrap();
        assert_eq!(line.last(), Some(&b'\n'));
        assert_eq!(line.iter().filter(|&&b| b == b'\n').count(), 1, "one line");
        let body = std::str::from_utf8(&line[..line.len() - 1]).unwrap();
        assert!(!body.contains('\u{2028}') && !body.contains('\u{2029}') && !body.contains('\r'), "{body}");
        assert!(body.contains(r"one\u2028two\u2029three"), "{body}");
        assert!(body.contains('\u{1f600}') && body.contains('\u{2027}') && body.contains('\u{202a}'), "other characters stay as they are: {body}");
        let back: Value = serde_json::from_str(body).unwrap();
        assert_eq!(back, message);
        assert_eq!(back["result"]["content"][0]["text"], text);
        // Nothing to escape: the line is serde's own.
        let plain = json!({ "jsonrpc": "2.0", "id": 1, "result": {} });
        assert_eq!(pill_proto::json_line::line(&plain).unwrap(), [serde_json::to_vec(&plain).unwrap(), b"\n".to_vec()].concat());
    }

    /// B48: Memory's answer is waited for as long as a harness would wait
    /// for any tool, never cut off sooner (the owner's rule), and never for
    /// ever; what the harness is told then says what to do.
    #[test]
    fn recall_ask_is_waited_for_as_long_as_a_harness_waits_and_never_for_ever() {
        let settings = Duration::from_millis(DEFAULT_WAIT_MS);
        assert_eq!(RECALL_ASK_WAIT, Duration::from_secs(3720), "the engine's ZERON_TOOL_TIMEOUT_SECS");
        let none = json!({});
        assert_eq!(wait_for("recall_ask", &none, settings), RECALL_ASK_WAIT);
        assert_eq!(wait_for("recall_ask", &none, Duration::from_secs(7200)), Duration::from_secs(7200), "a longer setting still wins");
        assert_eq!(wait_for("recall_ask", &json!({ "wait": 5 }), settings), RECALL_ASK_WAIT, "a `wait` changes nothing for Memory");
        assert_eq!(wait_for("recall_search", &none, settings), settings);
        // An approved draft's send: past the 90 s its program is given and
        // the 15 s its machine is, so the hub always answers first.
        assert_eq!(wait_for("integration_outward_send", &json!({ "ask": "a", "part": "p1" }), settings), Duration::from_secs(135));
        assert_eq!(wait_for(TOOL_RUN, &json!({ "name": "integration_outward_send", "args": {} }), settings), Duration::from_secs(135));
        assert_eq!(wait_for("integration_outward_send", &none, Duration::from_secs(600)), Duration::from_secs(600), "a longer setting still wins");
        // A sign-in the hub runs, started or polled: past the 120 s it gives
        // the vendor. One called off is answered at once.
        for tool in ["integration_remote_mcp_oauth_start", "integration_remote_mcp_oauth_poll"] {
            assert_eq!(wait_for(tool, &json!({ "flow_id": "rmo_1" }), settings), Duration::from_secs(150), "{tool}");
            assert_eq!(wait_for(TOOL_RUN, &json!({ "name": tool, "args": {} }), settings), Duration::from_secs(150), "{tool} through tool_run");
            assert_eq!(wait_for(tool, &none, Duration::from_secs(600)), Duration::from_secs(600), "{tool}: a longer setting still wins");
        }
        assert_eq!(wait_for("integration_remote_mcp_oauth_cancel", &json!({ "flow_id": "rmo_1" }), settings), settings);
        let recall = late("recall_ask", RECALL_ASK_WAIT, LinkPhase::Connected, 1, CallKind::Reads, Attempt::default());
        assert!(recall.contains("within 3720 seconds") && recall.contains("recall_search"), "{recall}");
        assert_eq!(late("board_read", settings, LinkPhase::Connected, 2, CallKind::Reads, Attempt { transmitted: true, ..Attempt::default() }), "the hub did not answer within 30 seconds (phase=hub_unresponsive, node_waiting=2)");
    }

    /// B70: a long poll is waited for as long as the `wait` it asks the hub
    /// for (whole seconds, clamped to the hub's own most for the tool) plus
    /// `LONG_POLL_GRACE`, never less than the settings say; anything else,
    /// and a `wait` the hub would not wait on, keeps the settings' time.
    #[test]
    fn a_long_poll_is_waited_for_as_long_as_its_wait_asks_plus_grace() {
        let settings = Duration::from_millis(DEFAULT_WAIT_MS);
        let secs = Duration::from_secs;
        assert_eq!(LONG_POLL_GRACE, secs(30));
        // A cloud sandbox's screen: made and started, or used, for as long as
        // the hub may take; a call of one given up on may still run.
        assert_eq!(wait_for("sandbox_screen_start", &json!({}), settings), secs(840) + LONG_POLL_GRACE);
        assert_eq!(wait_for("sandbox_screen_action", &json!({ "action": "click" }), settings), secs(180) + LONG_POLL_GRACE);
        assert!(["sandbox_screen_start", "sandbox_screen_action", "sandbox_screen_stop"].iter().all(|tool| MAY_RUN.contains(tool)));

        // The hub's own most for each tool, from `pill_proto::board`.
        assert_eq!(LONG_POLLS, [("board_read", u64::from(READ_WAIT_MOST)), ("board_task_claim", u64::from(CLAIM_WAIT_MOST))]);
        assert_eq!((READ_WAIT_MOST, CLAIM_WAIT_MOST), (300, 600));
        let (read_most, claim_most) = (secs(READ_WAIT_MOST.into()), secs(CLAIM_WAIT_MOST.into()));

        // `board_read`: at most READ_WAIT_MOST seconds.
        assert_eq!(wait_for("board_read", &json!({ "wait": 120 }), settings), secs(150));
        assert_eq!(wait_for("board_read", &json!({ "wait": READ_WAIT_MOST }), settings), read_most + LONG_POLL_GRACE);
        assert_eq!(wait_for("board_read", &json!({ "wait": READ_WAIT_MOST + 1 }), settings), read_most + LONG_POLL_GRACE, "clamped as the hub clamps it");
        assert_eq!(wait_for("board_read", &json!({ "wait": 86_400 }), settings), secs(330));
        assert_eq!(wait_for("board_read", &json!({ "wait": u64::MAX }), settings), secs(330), "never overflows");

        // `board_task_claim`: at most CLAIM_WAIT_MOST seconds.
        assert_eq!(wait_for("board_task_claim", &json!({ "wait": 300 }), settings), secs(330));
        assert_eq!(wait_for("board_task_claim", &json!({ "wait": CLAIM_WAIT_MOST, "labels": ["x"] }), settings), claim_most + LONG_POLL_GRACE);
        assert_eq!(wait_for("board_task_claim", &json!({ "wait": CLAIM_WAIT_MOST + 1 }), settings), claim_most + LONG_POLL_GRACE, "clamped as the hub clamps it");
        assert_eq!(wait_for("board_task_claim", &json!({ "wait": 3600 }), settings), secs(630));
        // A claim naming its task (`seq`) is not waited on by the hub.
        assert_eq!(wait_for("board_task_claim", &json!({ "seq": 42, "wait": 600 }), settings), settings);
        assert_eq!(wait_for("board_task_claim", &json!({ "seq": 0, "wait": 120 }), settings), settings);
        assert_eq!(wait_for("board_task_claim", &json!({ "seq": null, "wait": 120 }), settings), secs(150), "a null `seq` names no task");
        assert_eq!(wait_for("board_read", &json!({ "seq": 42, "wait": 120 }), settings), secs(150), "only a claim's `seq` counts");

        // A short wait still gets its grace, and never shortens the
        // settings' time.
        assert_eq!(wait_for("board_read", &json!({ "wait": 1 }), settings), secs(31));
        assert_eq!(wait_for("board_read", &json!({ "wait": 1 }), secs(45)), secs(45));
        assert_eq!(wait_for("board_task_claim", &json!({ "wait": 1 }), secs(600)), secs(600), "a longer setting still wins");

        // A `wait` the hub does not wait on: the settings' time.
        for arguments in [
            json!({}),
            json!({ "wait": null }),
            json!({ "wait": 0 }),
            json!({ "wait": -5 }),
            json!({ "wait": 12.5 }),
            json!({ "wait": "120" }),
            json!({ "wait": true }),
            json!({ "wait": [120] }),
            json!({ "wait": { "s": 120 } }),
            Value::Null,
            json!([120]),
        ] {
            assert_eq!(wait_for("board_read", &arguments, settings), settings, "{arguments}");
            assert_eq!(wait_for("board_task_claim", &arguments, settings), settings, "{arguments}");
        }

        // `job_output` takes no `wait` (the hub answers it at once), nor do
        // other tools: a `wait` there changes nothing.
        assert_eq!(wait_for("job_output", &json!({ "job": "j", "after": 0 }), settings), settings);
        assert_eq!(wait_for("job_output", &json!({ "job": "j", "wait": 120_000 }), settings), settings);
        assert_eq!(wait_for("board_post", &json!({ "wait": 120 }), settings), settings);

        // B51: a blocking peer question is held by the hub until its answer
        // or its `wait` (milliseconds), at most one call's most
        // (`PEER_CALL_MOST`, twenty minutes; a longer wait, or one with no
        // `wait`, goes on in the record past the call): waited for that
        // long and the grace. One that does not block, or names a wait the
        // record refuses, is answered at once. `blocking` absent or `null`
        // with a `wait` of more than nothing blocks too, as the hub coerces
        // it (the hub's `tool_args::waits_unsaid`); with no `wait` it does not.
        let ms = Duration::from_millis;
        assert_eq!(pill_proto::PEER_CALL_MOST, 20 * 60_000);
        assert_eq!(wait_for("thread_ask_peer", &json!({ "blocking": true, "wait": 600_000 }), settings), secs(600) + LONG_POLL_GRACE);
        assert_eq!(wait_for("thread_ask_peer", &json!({ "blocking": true, "wait": 1_500 }), settings), settings.max(ms(1_500) + LONG_POLL_GRACE));
        assert_eq!(wait_for("thread_ask_peer", &json!({ "blocking": true, "wait": 86_400_000 }), settings), secs(1_200) + LONG_POLL_GRACE, "held to one call's most");
        assert_eq!(wait_for("thread_ask_peer", &json!({ "blocking": true }), settings), secs(1_200) + LONG_POLL_GRACE, "no end: one call's most");
        assert_eq!(wait_for("thread_ask_peer", &json!({ "blocking": true, "wait": null }), settings), secs(1_200) + LONG_POLL_GRACE, "no end: one call's most");
        assert!(secs(1_200) + LONG_POLL_GRACE < RECALL_ASK_WAIT, "under the harnesses' own ceiling for a tool");
        assert_eq!(wait_for("thread_ask_peer", &json!({ "blocking": true, "wait": 600_000 }), secs(3_600)), secs(3_600), "a longer setting still wins");
        // Coerced: `blocking` absent, a `wait` of more than nothing.
        assert_eq!(wait_for("thread_ask_peer", &json!({ "wait": 600_000 }), settings), secs(600) + LONG_POLL_GRACE, "coerced: absent `blocking`");
        assert_eq!(wait_for("thread_ask_peer", &json!({ "wait": 1_500 }), settings), settings.max(ms(1_500) + LONG_POLL_GRACE));
        assert_eq!(wait_for("thread_ask_peer", &json!({ "wait": 86_400_000 }), settings), secs(1_200) + LONG_POLL_GRACE, "coerced: held to one call's most");
        assert_eq!(wait_for("thread_ask_peer", &json!({ "wait": 600_000 }), secs(3_600)), secs(3_600), "coerced: a longer setting still wins");
        assert_eq!(wait_for("thread_ask_peer", &json!({ "wait": u64::MAX }), settings), secs(1_200) + LONG_POLL_GRACE, "coerced: never overflows");
        // Coerced: `blocking: null`, a `wait` of more than nothing.
        assert_eq!(wait_for("thread_ask_peer", &json!({ "blocking": null, "wait": 600_000 }), settings), secs(600) + LONG_POLL_GRACE, "coerced: null `blocking`");
        assert_eq!(wait_for("thread_ask_peer", &json!({ "blocking": null, "wait": 1_500 }), settings), settings.max(ms(1_500) + LONG_POLL_GRACE));
        assert_eq!(wait_for("thread_ask_peer", &json!({ "blocking": null, "wait": 86_400_000 }), settings), secs(1_200) + LONG_POLL_GRACE, "coerced: held to one call's most");
        assert_eq!(wait_for("thread_ask_peer", &json!({ "blocking": null, "wait": u64::MAX }), settings), secs(1_200) + LONG_POLL_GRACE, "coerced: never overflows");
        assert_eq!(wait_for("thread_ask_peer", &json!({ "blocking": null, "wait": 600_000 }), secs(3_600)), secs(3_600), "coerced: a longer setting still wins");
        for arguments in [
            json!({}),
            json!({ "blocking": null }),
            json!({ "blocking": null, "wait": null }),
            json!({ "wait": null }),
            json!({ "wait": 0 }),
            json!({ "blocking": null, "wait": 0 }),
            json!({ "blocking": true, "wait": 0 }),
            json!({ "blocking": false, "wait": 600_000 }),
            json!({ "blocking": false }),
            json!({ "blocking": true, "wait": -5 }),
            json!({ "blocking": true, "wait": 12.5 }),
            json!({ "blocking": true, "wait": "600000" }),
            json!({ "blocking": "true", "wait": 600_000 }),
            json!({ "blocking": 1, "wait": 600_000 }),
            json!({ "blocking": [], "wait": 600_000 }),
            json!({ "blocking": {}, "wait": 600_000 }),
            json!({ "wait": -5 }),
            json!({ "wait": 12.5 }),
            json!({ "wait": "600000" }),
            json!({ "wait": true }),
            json!({ "wait": [600_000] }),
            json!({ "wait": { "ms": 600_000 } }),
            json!({ "blocking": null, "wait": -5 }),
            json!({ "blocking": null, "wait": "600000" }),
            Value::Null,
            json!([600_000]),
        ] {
            assert_eq!(wait_for("thread_ask_peer", &arguments, settings), settings, "{arguments}");
        }

        // Phase 1 (detachable consults): a blocking consult (the default)
        // is held by the hub until the model answers or its call's wait
        // runs out: its `wait_ms`, else `timeout_ms` (300 s when neither),
        // held to 5 s to 600 s, and the grace. One that does not block is
        // answered at once.
        assert_eq!(wait_for("consult_model", &json!({ "question": "q", "model": "m" }), settings), secs(300) + LONG_POLL_GRACE, "blocking by default");
        assert_eq!(wait_for("consult_model", &json!({ "blocking": true, "timeout_ms": 200_000 }), settings), secs(200) + LONG_POLL_GRACE);
        assert_eq!(wait_for("consult_model", &json!({ "wait_ms": 450_000 }), settings), secs(450) + LONG_POLL_GRACE);
        assert_eq!(wait_for("consult_model", &json!({ "wait_ms": 450_000, "timeout_ms": 20_000 }), settings), secs(450) + LONG_POLL_GRACE, "`wait_ms` wins");
        assert_eq!(wait_for("consult_model", &json!({ "timeout_ms": 1 }), settings), settings.max(secs(5) + LONG_POLL_GRACE), "at least 5 s");
        assert_eq!(wait_for("consult_model", &json!({ "timeout_ms": 9_000_000 }), settings), secs(600) + LONG_POLL_GRACE, "clamped to 600 s");
        assert_eq!(wait_for("consult_model", &json!({ "wait_ms": 9_000_000, "read_only": true }), settings), secs(600) + LONG_POLL_GRACE, "read-only waits no longer");
        assert_eq!(wait_for("consult_model", &json!({ "timeout_ms": 9_000 }), secs(3_600)), secs(3_600), "a longer setting still wins");
        assert_eq!(wait_for("consult_model", &Value::Null, settings), secs(300) + LONG_POLL_GRACE);
        assert_eq!(wait_for("consult_model", &json!({ "blocking": false, "wait_ms": 300_000 }), settings), settings, "async: answered at once");
        // `op_wait`: its `wait_ms` (300 s when not said), 5 s to 600 s, and
        // the grace; through `tool_run` alike.
        assert_eq!(wait_for("op_wait", &json!({ "id": "cst_1" }), settings), secs(300) + LONG_POLL_GRACE);
        assert_eq!(wait_for("op_wait", &json!({ "ids": ["cst_1"], "wait_ms": 60_000 }), settings), secs(60) + LONG_POLL_GRACE);
        assert_eq!(wait_for("op_wait", &json!({ "id": "cst_1", "wait_ms": 1 }), settings), secs(5) + LONG_POLL_GRACE);
        assert_eq!(wait_for("op_wait", &json!({ "id": "cst_1", "wait_ms": 9_000_000 }), settings), secs(600) + LONG_POLL_GRACE);
        // `timeout_ms` is not read here: the hub (`ops::parse_wait`) holds a
        // wait that says it alone to the 300 s of one that says nothing.
        assert_eq!(wait_for("op_wait", &json!({ "op": "cst_1", "timeout_ms": 600_000 }), settings), secs(300) + LONG_POLL_GRACE);
        assert_eq!(wait_for(TOOL_RUN, &json!({ "name": "op_wait", "args": { "id": "cst_1", "wait_ms": 120_000 } }), settings), secs(120) + LONG_POLL_GRACE);
        // A job asked to be waited for: its `wait_ms`, clamped; not asked, at once.
        assert_eq!(wait_for("job_start", &json!({ "thread": "thr_1", "command": "make" }), settings), settings);
        assert_eq!(wait_for("job_start", &json!({ "command": "make", "wait_ms": 0 }), settings), settings);
        assert_eq!(wait_for("job_start", &json!({ "command": "make", "wait_ms": 120_000 }), settings), secs(120) + LONG_POLL_GRACE);
        assert_eq!(wait_for("job_start", &json!({ "command": "make", "wait_ms": 1 }), settings), secs(5) + LONG_POLL_GRACE);
        assert_eq!(wait_for("job_start", &json!({ "command": "make", "wait_ms": 9_000_000 }), settings), secs(600) + LONG_POLL_GRACE);
        assert_eq!(wait_for("job_start", &json!({ "command": "make", "wait_ms": "soon" }), settings), settings);
        assert_eq!(wait_for(TOOL_RUN, &json!({ "name": "job_start", "args": { "command": "make", "wait_ms": 60_000 } }), settings), secs(60) + LONG_POLL_GRACE);
        assert_eq!(wait_for("op_cancel", &json!({ "id": "cst_1" }), settings), settings, "a cancel is answered at once");
    }

    /// B70: a `board_read` asking to wait 120 seconds is not cut off at the
    /// settings' 30 seconds: the hub's answer at 120 seconds is the answer,
    /// and one the hub never sends is given up on at 150 seconds, not before.
    #[tokio::test(start_paused = true)]
    async fn a_long_poll_outlives_the_default_wait_and_still_ends() {
        let tools = Tools::open().unwrap();
        let frame = |call: &str| ToolCallFrame { call: call.into(), thread: pill_proto::IdGen::new().id(1), tool: "board_read".into(), arguments: json!({ "channel": "waves/active", "wait": 120 }), at: 1 };
        let settings = Duration::from_millis(DEFAULT_WAIT_MS);

        let asked = ask_hub(&tools, frame("polled"), settings, |_| {});
        tokio::pin!(asked);
        assert!(tokio::time::timeout(Duration::from_secs(120), &mut asked).await.is_err(), "still waiting past the settings' time");
        let waiting = tools.take("polled").unwrap();
        let _ = waiting.reply.send(ToolResult { id: "r".into(), call: "polled".into(), thread: waiting.frame.thread.clone(), content: "news".into(), error: None, images: Vec::new() });
        assert_eq!(asked.await, Ok("news".to_owned()));

        let began = tokio::time::Instant::now();
        let asked = ask_hub(&tools, frame("lost"), settings, |_| {});
        tokio::pin!(asked);
        assert!(tokio::time::timeout(Duration::from_secs(149), &mut asked).await.is_err());
        let why = asked.await.unwrap_err();
        assert_eq!(began.elapsed(), Duration::from_secs(150));
        assert!(why.starts_with("the hub did not answer within 150 seconds (phase=hub_disconnected, node_waiting="), "{why}");
        assert!(tools.waiting().is_empty(), "never sent again");
    }

    /// A harness that gives up on a tool before the node would is answered
    /// just before it does, so its agent reads where the call stood and
    /// whether it may be retried, not a bare timeout. Seen live: an
    /// `integration_exec` with `timeout_s: 150` (195 s here) that met a hub
    /// restart, on Antigravity (180 s).
    #[tokio::test(start_paused = true)]
    async fn a_call_is_answered_before_its_harness_gives_up_on_it() {
        let ceiling = pill_proto::api::ANTIGRAVITY_TOOL_CEILING;
        let most = answer_by("antigravity").expect("Antigravity gives up at 3 minutes");
        assert_eq!(most, Duration::from_secs(175));
        for waits in ["claude-code", "codex", "opencode", ""] {
            assert_eq!(answer_by(waits), None, "{waits:?} waits as long as the node");
        }

        let tools = Tools::open().unwrap();
        let settings = Duration::from_millis(DEFAULT_WAIT_MS);
        let arguments = json!({ "integration": "github", "args": ["run", "watch", "1"], "timeout_s": 150 });
        let frame = |call: &str, tool: &str, arguments: Value| ToolCallFrame { call: call.into(), thread: pill_proto::IdGen::new().id(1), tool: tool.into(), arguments, at: 1 };
        assert!(wait_for("integration_exec", &arguments, settings) > ceiling, "the node alone would outlast the harness");
        // The hub's own answer to that run (its limit and 15 s) still fits.
        assert!(Duration::from_secs(150 + 15) < most);

        // The line down the whole time: it never left, and is safe to retry.
        let began = tokio::time::Instant::now();
        let why = ask_hub_reply(&tools, frame("unsent", "integration_exec", arguments.clone()), settings, Some(most), CallKind::MayRun, |_| {}).await.unwrap_err();
        assert_eq!(began.elapsed(), most);
        assert_eq!(why, "the hub did not answer within 175 seconds (phase=hub_disconnected, node_waiting=1): the call never left this node (nothing was changed; safe to retry)");
        // Sent, then the hub went away: it may still be running.
        let why = ask_hub_reply(&tools, frame("sent", "integration_exec", arguments.clone()), settings, Some(most), CallKind::MayRun, |frame| assert!(tools.mark_transmitted(&frame.call))).await.unwrap_err();
        assert!(why.ends_with("the call may still be running. Check before retrying"), "{why}");
        // Run through `tool_run`, the same.
        let began = tokio::time::Instant::now();
        let through = json!({ "name": "integration_exec", "args": arguments });
        ask_hub_reply(&tools, frame("through", TOOL_RUN, through), settings, Some(most), CallKind::MayRun, |_| {}).await.unwrap_err();
        assert_eq!(began.elapsed(), most);

        // The cap never lengthens a wait, and no cap leaves it whole.
        let began = tokio::time::Instant::now();
        ask_hub_reply(&tools, frame("short", "wiki_read", json!({})), settings, Some(most), CallKind::Reads, |_| {}).await.unwrap_err();
        assert_eq!(began.elapsed(), settings);
        let began = tokio::time::Instant::now();
        ask_hub_reply(&tools, frame("whole", "integration_exec", arguments), settings, None, CallKind::MayRun, |_| {}).await.unwrap_err();
        assert_eq!(began.elapsed(), Duration::from_secs(195));
        assert!(tools.waiting().is_empty(), "none is sent again");
    }

    /// On a line still up, a call its harness's limit cut short is not the
    /// hub's silence: it says the limit was reached and what became of the
    /// call. A blocking consult was stopped (the hub is told as the call is
    /// given up), never "may still be running"; a quiet long poll changed
    /// nothing. A call within the node's own time is still the hub's.
    #[tokio::test(start_paused = true)]
    async fn a_call_cut_by_its_harness_on_a_line_still_up_says_so() {
        let tools = Tools::open().unwrap();
        let cancelled = Arc::new(Mutex::new(Vec::new()));
        tools.cancel_to(Box::new({
            let cancelled = cancelled.clone();
            move |cancel| cancelled.lock().unwrap().push(cancel.call)
        }));
        tools.hub_cancels(true);
        tools.set_link_phase(LinkPhase::Connected);
        let most = answer_by("antigravity");
        let settings = Duration::from_millis(DEFAULT_WAIT_MS);
        let head = "no answer yet after 175 seconds, the most this harness lets a tool call wait (phase=harness_limit, node_waiting=1; the hub is connected)";
        let consult = json!({ "question": "q", "model": "m" });
        let stopped = format!("{head}: a consult this call was waiting on was stopped with it and will not answer. Ask again with `blocking: false`, and its answer comes into this thread");
        for (call, tool, arguments, said) in [
            ("consult", "consult_model", consult.clone(), stopped.clone()),
            ("through", TOOL_RUN, json!({ "name": "consult_model", "args": consult.clone() }), stopped),
            ("ops", "op_wait", json!({ "id": "cst_1" }), format!("{head}: nothing was changed, and it is safe to call again")),
            ("board", "board_read", json!({ "channel": "waves/", "wait": 300 }), format!("{head}: nothing was changed, and it is safe to call again")),
            ("peer", "thread_ask_peer", json!({ "blocking": true }), format!("{head}: the question may be asked already, and its answer then comes into your turn. Asking the same again (same thread, same words) does not ask it twice")),
            ("job", "job_start", json!({ "command": "make", "wait_ms": 300_000 }), format!("{head}: the job may still have started. Check `record_rows` (`collection: \"jobs\"`, or `\"asks\"` if it waits on an approval, `thread` set to this thread's id) before retrying")),
            ("exec", "integration_exec", json!({ "timeout_s": 300 }), format!("{head}: the call may still be running. Check before retrying")),
        ] {
            let kind = match tool {
                "consult_model" | TOOL_RUN | "integration_exec" => CallKind::MayRun,
                "thread_ask_peer" | "job_start" => CallKind::Command,
                _ => CallKind::Reads,
            };
            let frame = ToolCallFrame { call: call.into(), thread: pill_proto::IdGen::new().id(1), tool: tool.into(), arguments, at: 1 };
            let why = ask_hub_reply(&tools, frame, settings, most, kind, |frame| assert!(tools.mark_transmitted(&frame.call))).await.unwrap_err();
            assert_eq!(why, said, "{call}");
            assert_eq!(cancelled.lock().unwrap().last().map(String::as_str), Some(call), "the hub is told");
        }

        // The hub silent past the node's own time, with no limit reached.
        let read = |call: &str| ToolCallFrame { call: call.into(), thread: pill_proto::IdGen::new().id(1), tool: "wiki_read".into(), arguments: json!({}), at: 1 };
        let why = ask_hub_reply(&tools, read("short"), settings, most, CallKind::Reads, |frame| assert!(tools.mark_transmitted(&frame.call))).await.unwrap_err();
        assert_eq!(why, "the hub did not answer within 30 seconds (phase=hub_unresponsive, node_waiting=1)");
        // A hub never told to stop it (one from before cancels): the consult
        // may well go on, and is not said to be stopped.
        tools.hub_cancels(false);
        let frame = ToolCallFrame { call: "untold".into(), thread: pill_proto::IdGen::new().id(1), tool: "consult_model".into(), arguments: consult, at: 1 };
        let why = ask_hub_reply(&tools, frame, settings, most, CallKind::MayRun, |frame| assert!(tools.mark_transmitted(&frame.call))).await.unwrap_err();
        assert_eq!(why, format!("{head}: the call may still be running. Check before retrying"));
    }

    /// A call the hub did not answer in time says where it stalled: the
    /// line down, the hub not answering the hello, or connected and
    /// silent; with how many calls the node was waiting on. One that may
    /// change something is told how to retry it safely.
    #[tokio::test(start_paused = true)]
    async fn a_late_call_says_where_the_line_to_the_hub_stood() {
        let tools = Tools::open().unwrap();
        let frame = |call: &str| ToolCallFrame { call: call.into(), thread: pill_proto::IdGen::new().id(1), tool: "board_read".into(), arguments: json!({ "channel": "waves/" }), at: 1 };
        let wait = Duration::from_millis(DEFAULT_WAIT_MS);
        assert_eq!(tools.link_phase(), LinkPhase::Disconnected, "no line until the link says so");
        for (phase, said) in [(LinkPhase::Disconnected, "hub_disconnected"), (LinkPhase::ConnectingHello, "hub_hello_timeout"), (LinkPhase::Connected, "hub_unresponsive")] {
            tools.set_link_phase(phase);
            let why = ask_hub(&tools, frame(said), wait, |frame| assert!(tools.mark_transmitted(&frame.call))).await.unwrap_err();
            assert_eq!(why, format!("the hub did not answer within 30 seconds (phase={said}, node_waiting=1)"));
        }
        tools.set_link_phase(LinkPhase::Connected);
        let why = ask_hub_as(&tools, frame("a-change"), wait, CallKind::Command, |frame| assert!(tools.mark_transmitted(&frame.call))).await.unwrap_err();
        assert_eq!(why, "the hub did not answer within 30 seconds (phase=hub_unresponsive, node_waiting=1): the change may still be made. Check before retrying");
        // One that never went out on a line: nothing of it was done.
        let why = ask_hub_as(&tools, frame("never-sent"), wait, CallKind::Command, |_| {}).await.unwrap_err();
        assert_eq!(why, "the hub did not answer within 30 seconds (phase=hub_unresponsive, node_waiting=1): the call never left this node (nothing was changed; safe to retry)");
        assert!(tools.waiting().is_empty());
    }

    /// Yields until `ready` holds (the clock never moves meanwhile).
    async fn until_ready(mut ready: impl FnMut() -> bool) {
        for _ in 0..10_000 {
            if ready() {
                return;
            }
            tokio::task::yield_now().await;
        }
        panic!("never ready");
    }

    fn busy_answer(after: u64) -> String {
        json!({ "error": "hub_busy", "retry_after_ms": after, "phase": "queue_wait", "tool": "board_post", "in_flight": 64, "queue_depth": 0 }).to_string()
    }

    /// The node's tools, the thread, the calls it sent and the call itself.
    type BusyWorld = (Arc<Tools>, ThreadId, Arc<Mutex<Vec<String>>>, tokio::task::JoinHandle<Result<String, String>>);

    /// A call `c1` of `thread` waiting in `tools`, every frame it sends
    /// counted in `sent`, and a way to answer it as the hub.
    fn busy_world(wait: Duration) -> BusyWorld {
        let tools = Arc::new(Tools::open().unwrap());
        let thread: ThreadId = pill_proto::IdGen::new().id(1);
        let frame = ToolCallFrame { call: "c1".into(), thread: thread.clone(), tool: "board_post".into(), arguments: json!({ "channel": "a/b", "body": "hi" }), at: 1 };
        let sent = Arc::new(Mutex::new(Vec::<String>::new()));
        let asked = tokio::spawn({
            let (tools, sent) = (tools.clone(), sent.clone());
            async move { ask_hub_as(&tools, frame, wait, CallKind::Command, move |frame| sent.lock().unwrap().push(frame.call)).await }
        });
        (tools, thread, sent, asked)
    }

    fn answer_as_hub(tools: &Tools, thread: &ThreadId, error: Option<String>) {
        let waiting = tools.take("c1").expect("the call waits for the hub");
        let content = if error.is_none() { "done".to_owned() } else { String::new() };
        let _ = waiting.reply.send(ToolResult { id: "r".into(), call: "c1".into(), thread: thread.clone(), content, error, images: Vec::new() });
    }

    /// A call the hub turned away busy (nothing of it done) is sent again
    /// as the same call, after the time the hub asked: never sent by a
    /// reconnect while it waits, and its later answer is the call's.
    #[tokio::test(start_paused = true)]
    async fn a_busy_hub_is_asked_again_with_the_same_call() {
        let (tools, thread, sent, asked) = busy_world(Duration::from_millis(DEFAULT_WAIT_MS));
        until_ready(|| sent.lock().unwrap().len() == 1).await;
        answer_as_hub(&tools, &thread, Some(busy_answer(300)));
        until_ready(|| tools.waiting_count() == 1).await;
        assert!(tools.waiting().is_empty(), "not sent again by a reconnect while it waits out the busy hub");
        tokio::time::sleep(Duration::from_millis(350)).await;
        until_ready(|| sent.lock().unwrap().len() == 2).await;
        assert_eq!(*sent.lock().unwrap(), ["c1", "c1"], "the same call, so the hub does it once");
        assert_eq!(tools.waiting().len(), 1, "waiting for the hub again: sent again on a reconnect");
        answer_as_hub(&tools, &thread, None);
        assert_eq!(asked.await.unwrap(), Ok("done".to_owned()));
    }

    /// A hub busy past three tries, or past the call's time, answers the
    /// call with its busy answer as it is, well within the call's wait.
    #[tokio::test(start_paused = true)]
    async fn a_hub_busy_past_three_tries_or_the_wait_answers_busy() {
        let began = tokio::time::Instant::now();
        let (tools, thread, sent, asked) = busy_world(Duration::from_millis(DEFAULT_WAIT_MS));
        for tries in 1..=3 {
            until_ready(|| sent.lock().unwrap().len() == tries).await;
            answer_as_hub(&tools, &thread, Some(busy_answer(2_000)));
            tokio::time::sleep(Duration::from_millis(2_100)).await;
        }
        until_ready(|| sent.lock().unwrap().len() == 4).await;
        answer_as_hub(&tools, &thread, Some(busy_answer(2_000)));
        assert_eq!(asked.await.unwrap(), Err(busy_answer(2_000)), "the busy answer, as the hub gave it");
        assert!(began.elapsed() < Duration::from_secs(10), "{:?}", began.elapsed());
        assert_eq!(sent.lock().unwrap().iter().filter(|call| *call == "c1").count(), 4);

        // Time left in the call's wait for no wait the hub asks: busy at once.
        let (tools, thread, sent, asked) = busy_world(Duration::from_secs(1));
        until_ready(|| sent.lock().unwrap().len() == 1).await;
        let began = tokio::time::Instant::now();
        answer_as_hub(&tools, &thread, Some(busy_answer(2_000)));
        assert_eq!(asked.await.unwrap(), Err(busy_answer(2_000)));
        assert_eq!(began.elapsed(), Duration::ZERO, "never waits past the call's own time");
    }

    /// A call waiting out a busy hub is given up at once when its thread's
    /// turn is stopped, never sent again.
    #[tokio::test(start_paused = true)]
    async fn a_stop_wakes_a_call_waiting_out_a_busy_hub() {
        let (tools, thread, sent, asked) = busy_world(Duration::from_millis(DEFAULT_WAIT_MS));
        until_ready(|| sent.lock().unwrap().len() == 1).await;
        answer_as_hub(&tools, &thread, Some(busy_answer(2_000)));
        until_ready(|| tools.waiting_count() == 1).await;
        let began = tokio::time::Instant::now();
        assert_eq!(tools.cancel_thread(&thread), 1);
        assert_eq!(asked.await.unwrap(), Err(CANCELLED_BY_STOP.to_owned()));
        assert_eq!(began.elapsed(), Duration::ZERO, "woken at once, not after the hub's two seconds");
        assert_eq!(sent.lock().unwrap().len(), 1, "never sent again");
        assert_eq!(tools.waiting_count(), 0);
    }

    /// A session's line: awaiting the welcome from the hello, connected
    /// once welcomed, and down however the session ends, before the
    /// welcome (a hello never answered) or after it.
    #[test]
    fn a_sessions_line_is_awaiting_then_connected_then_down() {
        let tools = Tools::open().unwrap();
        assert_eq!(tools.link_phase(), LinkPhase::Disconnected);
        {
            let line = tools.line_opening();
            assert_eq!(tools.link_phase(), LinkPhase::ConnectingHello);
            line.welcomed();
            assert_eq!(tools.link_phase(), LinkPhase::Connected);
        }
        assert_eq!(tools.link_phase(), LinkPhase::Disconnected, "the session ended");
        drop(tools.line_opening());
        assert_eq!(tools.link_phase(), LinkPhase::Disconnected, "a hello never answered");
    }

    /// What a call does, as a late answer tells it: a command (the hub
    /// dedupes a keyed retry), a tool that runs outside the record (a retry
    /// runs it again), or a read; a tool the tiered surface does not list
    /// is judged by the record's own lists.
    #[test]
    fn a_late_call_is_told_what_a_retry_would_do() {
        let spec = |name: &str, reads: bool| ToolSpec { name: name.into(), reads, ..ToolSpec::default() };
        let listed = [spec("board_post", false), spec("board_read", true), spec("render_image", false), spec(TOOL_RUN, false)];
        let kind = |name: &str, args: Value| call_kind(&listed, name, &args);
        assert_eq!(kind("board_post", json!({})), CallKind::Command);
        assert_eq!(kind("board_read", json!({})), CallKind::Reads);
        assert_eq!(kind("consult_model", json!({})), CallKind::MayRun);
        assert_eq!(kind("render_image", json!({})), CallKind::MayRun);
        assert_eq!(kind(TOOL_RUN, json!({ "name": "wiki_read", "args": {} })), CallKind::Reads, "an unlisted read through tool_run");
        assert_eq!(kind(TOOL_RUN, json!({ "name": "item_file", "args": {} })), CallKind::Command, "an unlisted command through tool_run");
        assert_eq!(kind(TOOL_RUN, json!({ "name": "consult_model", "args": {} })), CallKind::MayRun);
        assert_eq!(kind("wiki_read", json!({})), CallKind::Reads, "an unlisted read called by its own name");
        assert_eq!(kind("tool_find", json!({})), CallKind::Reads);
        assert_eq!(kind("no_such_tool", json!({})), CallKind::MayRun, "unknown: never promised a safe retry");

        let wait = Duration::from_millis(DEFAULT_WAIT_MS);
        let command = late("board_post", wait, LinkPhase::Connected, 1, CallKind::Command, Attempt { transmitted: true, ..Attempt::default() });
        assert_eq!(command, "the hub did not answer within 30 seconds (phase=hub_unresponsive, node_waiting=1): the change may still be made. Check before retrying");
        // A renewal made twice is as one: no check is asked for.
        assert_eq!(kind("item_renew", json!({})), CallKind::Command);
        for keyed in [false, true] {
            let renewal = late("item_renew", wait, LinkPhase::Connected, 1, CallKind::Command, Attempt { transmitted: true, keyed, ..Attempt::default() });
            assert_eq!(renewal, "the hub did not answer within 30 seconds (phase=hub_unresponsive, node_waiting=1): the claim may have been renewed all the same, and renewing it again is safe");
        }
        let runs = late("consult_model", wait, LinkPhase::Connected, 1, CallKind::MayRun, Attempt { transmitted: true, ..Attempt::default() });
        assert_eq!(runs, "the hub did not answer within 30 seconds (phase=hub_unresponsive, node_waiting=1): the call may still be running. Check before retrying");
        assert_eq!(late("wiki_read", wait, LinkPhase::Connected, 1, CallKind::Reads, Attempt { transmitted: true, ..Attempt::default() }), "the hub did not answer within 30 seconds (phase=hub_unresponsive, node_waiting=1)");
    }

    /// The hub's own tools that only read, in none of the record's lists,
    /// are safe to retry on the tiered surface too, by their own name or
    /// through `tool_run`; `git_fetch`, offered as a read, never is.
    #[test]
    fn a_late_read_of_the_hubs_own_is_safe_to_retry_though_unlisted() {
        let tiered = [ToolSpec { name: TOOL_RUN.into(), ..ToolSpec::default() }];
        let (_, commands) = proto_kinds();
        for tool in pill_proto::reads::HUB_TOOL_READS {
            assert!(!MAY_RUN.contains(tool) && !commands.contains(*tool), "{tool}");
            assert_eq!(call_kind(&tiered, tool, &json!({})), CallKind::Reads, "{tool} unlisted, by its own name");
            for name in [(*tool).to_owned(), format!("mcp__pill__{tool}")] {
                assert_eq!(call_kind(&tiered, TOOL_RUN, &json!({ "name": name, "args": {} })), CallKind::Reads, "{name} through tool_run");
            }
        }
        for tool in ["op_cancel", "card_revoke", "deliverable_patch", "integration_exec", "media_render_start"] {
            assert_ne!(call_kind(&tiered, tool, &json!({})), CallKind::Reads, "{tool} changes something");
        }
    }

    /// A git tool the hub long-polls is waited for as long as the hub may
    /// run git for it (`HUB_GIT_WAIT`) plus the grace, called by its own
    /// name or through `tool_run` (plain, prefixed or dotted), a longer
    /// setting still winning; `git_remote_refs`, which the hub bounds as a
    /// whole, for 90 s; `branch_list` keeps the settings' time.
    #[test]
    fn a_git_handoff_is_waited_for_as_long_as_the_hub_runs_git_for_it() {
        let settings = Duration::from_millis(DEFAULT_WAIT_MS);
        let secs = Duration::from_secs;
        assert_eq!(GIT_HANDOFF_WAIT, secs(600), "the hub's git_handoff::HUB_GIT_WAIT");
        let handoff = GIT_HANDOFF_WAIT + LONG_POLL_GRACE;
        assert_eq!(handoff, secs(630));
        let refs = GIT_REMOTE_REFS_WAIT + LONG_POLL_GRACE;
        assert_eq!(refs, secs(90), "past all the hub spends on a listing of origin's refs");
        let tools = ["branch_fetch", "branch_publish", "branch_push", "branch_delete", "git_fetch", "git_tag"];
        assert_eq!(GIT_HANDOFFS, ["branch_publish", "branch_fetch", "branch_push", "branch_delete", "git_fetch", "git_tag"]);
        for (tool, handoff) in tools.into_iter().map(|tool| (tool, handoff)).chain([("git_remote_refs", refs)]) {
            assert_eq!(wait_for(tool, &json!({}), settings), handoff, "{tool}");
            assert_eq!(wait_for(tool, &json!({}), secs(900)), secs(900), "{tool}: a longer setting still wins");
            assert_eq!(wait_for(TOOL_RUN, &json!({ "name": tool, "args": { "handoff": "h" } }), settings), handoff, "{tool} through tool_run");
            assert_eq!(wait_for(TOOL_RUN, &json!({ "name": format!("mcp__pill__{tool}"), "arguments": {} }), settings), handoff, "{tool} prefixed through tool_run");
            assert_eq!(wait_for(TOOL_RUN, &json!({ "name": tool.replacen('_', ".", 1), "args": {} }), settings), handoff, "{tool} dotted through tool_run");
            assert_eq!(wait_for(TOOL_RUN, &json!({ "name": tool, "args": {} }), secs(900)), secs(900), "{tool} through tool_run: a longer setting still wins");
        }
        assert!(!GIT_HANDOFFS.contains(&"branch_list"));
        assert_eq!(wait_for("branch_list", &json!({}), settings), settings);
        assert_eq!(wait_for(TOOL_RUN, &json!({ "name": "branch_list", "args": {} }), settings), settings);
    }

    /// A save into the thread's folder writes a file, as one sent to a
    /// machine does there: once it went out it may have landed, by its own
    /// name or through `tool_run`.
    #[test]
    fn a_late_save_to_folder_may_still_run() {
        let tiered = [ToolSpec { name: TOOL_RUN.into(), ..ToolSpec::default() }];
        assert_eq!(SAVES_TO_FOLDER, ["deliverable_save", "attachment_save", "files_save_from_node", "wiki_asset_save"]);
        assert!(pill_proto::tool_run::served(SEND_TO_NODE), "a tool the hub serves");
        for tool in SAVES_TO_FOLDER.iter().copied().chain([SEND_TO_NODE]) {
            assert!(MAY_RUN.contains(&tool), "{tool}");
            assert_eq!(call_kind(&tiered, tool, &json!({})), CallKind::MayRun, "{tool} unlisted, by its own name");
            assert_eq!(call_kind(&tiered, TOOL_RUN, &json!({ "name": tool, "args": {} })), CallKind::MayRun, "{tool} through tool_run");
            let settings = Duration::from_millis(DEFAULT_WAIT_MS);
            assert_eq!(wait_for(tool, &json!({}), settings), SAVE_TO_FOLDER_WAIT + LONG_POLL_GRACE, "{tool} waits as long as a save may take");
            assert_eq!(wait_for(TOOL_RUN, &json!({ "name": tool, "args": {} }), settings), SAVE_TO_FOLDER_WAIT + LONG_POLL_GRACE, "{tool} through tool_run");
        }
    }

    /// A few calls whose file the hub reads where the thread runs, and calls
    /// of the same tools that name none: the whole table is beside
    /// `pill_proto::tool_run::reads_from_folder`, which judges them.
    fn folder_reads() -> Vec<(&'static str, Value, bool)> {
        let media = |src: &str| json!({ "kind": "media", "src": src });
        vec![
            ("wiki_asset_upload", json!({ "path": "shots/a.png" }), true),
            ("wiki_asset_upload", json!({ "data_base64": "iVBORw0KGgo=", "filename": "a.png", "path": null }), false),
            ("thread_send_attached", json!({ "thread": "thr_1", "files": [{ "path": "/w/a.png" }] }), true),
            ("thread_send_attached", json!({ "thread": "thr_1", "text": "hi", "files": [] }), false),
            ("ask_raise", json!({ "title": "t", "blocks": [media("/w/a.png")] }), true),
            ("ask_raise", json!({ "title": "t", "blocks": [media("sha256:00")] }), false),
            ("ask_update", json!({ "ask": "ask_1", "reason": "r", "blocks": [media("/w/a.png")] }), true),
            ("ask_update", json!({ "ask": "ask_1", "reason": "r", "add_parts": json!([{ "kind": "choice", "options": [{ "id": "a", "blocks": [media("/w/a.png")] }] }]).to_string() }), true),
            ("ask_update", json!({ "ask": "ask_1", "reason": "r", "blocks": [media("sha256:00")], "replace_parts": [] }), false),
            ("deliverable_commit_revision", json!({}), true),
            ("deliverable_patch", json!({ "deliverable": "del_1" }), true),
            ("media_render_update", json!({ "render": "rnd_1", "state": "succeeded", "output_file_path": "/w/clips.zip" }), true),
            ("media_render_update", json!({ "render": "rnd_1", "state": "running", "output_file_path": null }), false),
            ("sidebar_page_update_meta", json!({ "page": "pag_1", "custom_icon": { "kind": "file", "path": "icon.svg" } }), true),
            ("sidebar_page_update_meta", json!({ "page": "pag_1", "custom_icon": "{\"kind\":\"file\",\"path\":\"icon.svg\"}" }), true),
            ("sidebar_page_update_meta", json!({ "page": "pag_1", "custom_icon": { "kind": "brand", "brand": "x" } }), false),
            ("sidebar_page_update_meta", json!({ "page": "pag_1", "title": "Prices" }), false),
            ("sidebar_page_dataset_put", json!({ "page": "spg_1", "name": "prs", "path": "out/prs.json" }), true),
            ("sidebar_page_dataset_put", json!({ "page": "spg_1", "name": "prs", "attachment": "att_1", "path": "" }), false),
            ("sidebar_page_dataset_put", json!({ "page": "spg_1", "name": "prs", "data": [1], "path": null }), false),
            ("sidebar_page_call", json!({ "page": "spg_1", "tool": "sidebar_page.dataset_put", "args": { "name": "prs", "path": "out/prs.json" } }), true),
            ("sidebar_page_call", json!({ "page": "spg_1", "tool": "sidebar_page_dataset_put", "args": { "name": "prs", "data": [1], "path": "" } }), false),
            ("thread_send", json!({ "thread": "thr_1", "text": "See [[pill:file::/w/a.png]]" }), true),
            ("thread_send", json!({ "thread": "thr_1", "text": "See /w/a.png" }), false),
            ("thread_steer", json!({ "thread": "thr_1", "text": "See [[pill:file::/w/a.png]]" }), true),
            ("thread_steer", json!({ "thread": "thr_1", "text": "hi" }), false),
            ("sidebar_page_call", json!({ "page": "spg_1", "tool": "thread.send", "args": { "thread": "thr_1", "text": "See [[pill:file::/w/a.png]]" } }), true),
            ("sidebar_page_call", json!({ "page": "spg_1", "tool": "thread.send", "args": { "thread": "thr_1", "text": "hi" } }), false),
        ]
    }

    /// A call whose file the hub reads where the thread runs is waited for
    /// as long as a save of the largest one (one that may name many, past all
    /// the hub may spend reading its largest), called by its own name or through `tool_run` in any shape, a longer setting still
    /// winning; the same tool given its content inline, or a field that is
    /// blank, `null` or empty, keeps the settings' time.
    #[test]
    fn an_upload_from_the_folder_is_waited_for_as_long_as_the_hub_reads_it() {
        let settings = Duration::from_millis(DEFAULT_WAIT_MS);
        let secs = Duration::from_secs;
        let (one, many) = (UPLOAD_FROM_FOLDER_WAIT + LONG_POLL_GRACE, UPLOAD_MANY_FROM_FOLDER_WAIT + LONG_POLL_GRACE);
        assert_eq!((one, many), (secs(630), secs(630)));
        // The largest file in pieces: 64 MiB (the hub's `COMMIT_BYTES_MOST`)
        // at 9 s for each, waited for as a save of it is; and 25 MiB of a
        // message's or an ask's, whose first piece is a small one, at the
        // whole 20 s for each.
        let pieces = |bytes: u64| bytes.div_ceil(pill_proto::wire::ATTACHMENT_PIECE_MOST);
        assert_eq!(UPLOAD_FROM_FOLDER_WAIT, SAVE_TO_FOLDER_WAIT, "as long as a save of as much");
        assert!(UPLOAD_FROM_FOLDER_WAIT > secs(9 * pieces(64 << 20)), "past the hub's reads of the largest file at 9 s a piece");
        assert!(UPLOAD_MANY_FROM_FOLDER_WAIT > secs(20 * (pieces(pill_proto::attach::UPLOAD_MOST) + 1)), "past the hub's reads of the largest file");
        for (tool, args, reads) in folder_reads() {
            let carried = through_view(tool, &args).map_or(tool, |(carried, _)| carried);
            let floor = if ["thread_send_attached", "thread_send", "thread_steer", "ask_raise", "ask_update"].contains(&carried) { many } else { one };
            let held = if reads { floor } else { settings };
            assert_eq!(wait_for(tool, &args, settings), held, "{tool} {args}");
            assert_eq!(wait_for(tool, &args, secs(900)), secs(900), "{tool} {args}: a longer setting still wins");
            for run in [
                json!({ "name": tool, "args": args }),
                json!({ "name": tool, "arguments": args }),
                json!({ "name": tool, "args": args.to_string() }),
                json!({ "name": format!("mcp__pill__{tool}"), "args": args }),
                json!({ "name": tool.replacen('_', ".", 1), "args": args }),
                json!({ "name": TOOL_RUN, "args": { "name": tool, "args": args } }),
            ] {
                assert_eq!(wait_for(TOOL_RUN, &run, settings), held, "{run}");
                assert_eq!(wait_for(TOOL_RUN, &run, secs(900)), secs(900), "{run}: a longer setting still wins");
            }
        }
    }

    /// A late upload that went out is told where to look for what it made,
    /// on every surface; one that never left is safe to retry, and a keyed
    /// command safe to retry with its key. `deliverable_commit` and
    /// `media_render_update` take no key: one given promises nothing.
    #[test]
    fn a_late_upload_from_the_folder_says_where_to_look_for_it() {
        let spec = |name: &str| ToolSpec { name: name.into(), ..ToolSpec::default() };
        let full = ["wiki_asset_upload", "deliverable_register", "deliverable_commit", "deliverable_commit_revision", "media_render_update", TOOL_RUN].map(spec);
        let tiered = [spec(TOOL_RUN)];
        let head = "the hub did not answer within 630 seconds (phase=hub_unresponsive, node_waiting=1): ";
        for (tool, kind, hint) in [
            ("wiki_asset_upload", CallKind::Command, "the upload may still have succeeded. Check with `wiki_asset_list` (retrying the same bytes deduplicates to the same asset)"),
            ("deliverable_register", CallKind::Command, "the registration may still have succeeded. Check with `deliverables_list` (with `include_working_assets` for a working asset) before retrying"),
            ("deliverable_commit_revision", CallKind::Command, "the revision may still have been added. Check with `deliverables_revisions` before retrying"),
            (
                "deliverable_commit",
                CallKind::MayRun,
                "the commit may still have succeeded. Check with `deliverables_list` (with `include_working_assets` for a working asset) (or `deliverables_revisions` for an existing deliverable) before retrying to avoid creating a duplicate",
            ),
            ("media_render_update", CallKind::MayRun, "the update may still have been made and its output registered. Check with `media_render_status` before retrying"),
        ] {
            let through = json!({ "name": tool, "args": {} });
            for tools in [&full[..], &tiered[..]] {
                assert_eq!(call_kind(tools, tool, &json!({})), kind, "{tool} by its own name");
                assert_eq!(call_kind(tools, TOOL_RUN, &through), kind, "{tool} through tool_run");
            }
            let wait = UPLOAD_FROM_FOLDER_WAIT + LONG_POLL_GRACE;
            for via_tool_run in [false, true] {
                let said = |transmitted: bool, keyed: bool| late(tool, wait, LinkPhase::Connected, 1, kind, Attempt { transmitted, keyed, via_tool_run, ..Attempt::default() });
                for keyed in [false, true] {
                    assert_eq!(said(false, keyed), format!("{head}the call never left this node (nothing was changed; safe to retry)"), "{tool} never sent");
                }
                assert_eq!(said(true, false), format!("{head}{hint}"), "{tool} sent");
                let with_key = if kind == CallKind::Command { "the change may still be made; retrying with the same idempotency_key is safe (made once)" } else { hint };
                assert_eq!(said(true, true), format!("{head}{with_key}"), "{tool} sent with a key");
            }
        }
    }

    /// An integration's run whose output goes to a file is waited for as
    /// long as the file may take to land once it has ended, one given files
    /// as long as they may take to be staged before it starts, by its own
    /// name or through `tool_run`; any other as long as it always was.
    #[test]
    fn an_integrations_output_file_is_waited_for_past_its_run() {
        let settings = Duration::from_millis(DEFAULT_WAIT_MS);
        let secs = Duration::from_secs;
        for (args, held) in [
            (json!({}), 120 + 15),
            (json!({ "output_file": null }), 120 + 15),
            (json!({ "timeout_s": 600 }), 600 + 15),
            (json!({ "output_file": "out/guide.json" }), 120 + 15 + 600),
            (json!({ "output_file": "out/guide.json", "timeout_s": 600 }), 600 + 15 + 600),
            (json!({ "output_file": "out/guide.json", "timeout_s": 9_999 }), 600 + 15 + 600),
            (json!({ "input_files": null }), 120 + 15),
            (json!({ "input_files": [] }), 120 + 15),
            (json!({ "input_files": ["dist"] }), 120 + 15 + 600),
            (json!({ "input_files": [{ "from": "a/dist", "to": "dist" }], "output_file": "out/x", "timeout_s": 600 }), 600 + 15 + 600 + 600),
        ] {
            assert_eq!(integration_within(&args), secs(held), "{args}");
            let within = secs(held) + LONG_POLL_GRACE;
            assert_eq!(wait_for("integration_exec", &args, settings), within, "{args}");
            assert_eq!(wait_for(TOOL_RUN, &json!({ "name": "integration_exec", "args": args }), settings), within, "{args} through tool_run");
        }
        assert_eq!(wait_for("integration_exec", &json!({ "output_file": "x" }), secs(3_000)), secs(3_000), "a longer setting still wins");
        // Under what the engine gives any tool ([`RECALL_ASK_WAIT`]).
        assert!(integration_within(&json!({ "output_file": "x", "input_files": ["a"], "timeout_s": 600 })) + LONG_POLL_GRACE < RECALL_ASK_WAIT);
    }

    /// Native MCP pictures: a hub's answer with `images` reaches the
    /// harness as a text block then one image block each; one without is
    /// the single text block it always was; an error carries no picture.
    #[test]
    fn a_tool_results_images_become_mcp_image_blocks() {
        let thread = ThreadId::parse("thr_01JD0000000000000000000001").unwrap();
        let image = ToolResultImage { media_type: "image/png".into(), data: "iVBORw0KGgo=".into() };
        let result = ToolResult { id: "r".into(), call: "c".into(), thread: thread.clone(), content: r#"{"attachment":"att_1"}"#.into(), error: None, images: vec![image.clone()] };
        let reply = settled(result).unwrap();
        assert_eq!(reply.images, vec![image]);
        assert_eq!(
            call_result(reply),
            json!({ "content": [{ "type": "text", "text": r#"{"attachment":"att_1"}"# }, { "type": "image", "data": "iVBORw0KGgo=", "mimeType": "image/png" }], "isError": false })
        );
        let plain = ToolResult { id: "r".into(), call: "c".into(), thread: thread.clone(), content: "done".into(), error: None, images: Vec::new() };
        assert_eq!(call_result(settled(plain).unwrap()), json!({ "content": [{ "type": "text", "text": "done" }], "isError": false }));
        let failed = ToolResult { id: "r".into(), call: "c".into(), thread, content: String::new(), error: Some("no".into()), images: vec![ToolResultImage { media_type: "image/png".into(), data: "x".into() }] };
        assert_eq!(settled(failed), Err("no".to_owned()));
    }

    /// A picture a model API would refuse never reaches the harness: empty,
    /// cut short, not base64 or not an image, it is left out, the text kept
    /// and the model told, and the call is no error. One that decodes goes
    /// as it came, under the type its bytes say.
    #[tokio::test]
    async fn a_picture_that_does_not_decode_is_left_out_and_said() {
        use base64::Engine as _;
        let b64 = |bytes: &[u8]| base64::engine::general_purpose::STANDARD.encode(bytes);
        let png: &[u8] = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR\x00\x00\x00\x01\x00\x00\x00\x01\x08\x00\x00\x00\x00\x3a\x7e\x9b\x55\x00\x00\x00\x0aIDAT\x78\x9c\x63\x60\x00\x00\x00\x02\x00\x01\x48\xaf\xa4\x71\x00\x00\x00\x00IEND\xae\x42\x60\x82";
        let image = |media_type: &str, data: String| ToolResultImage { media_type: media_type.into(), data };
        let reply = |images: Vec<ToolResultImage>| ToolReply { text: r#"{"deliverable":"del_1"}"#.into(), images, undecodable: false };
        let good = image("image/png", b64(png));

        let whole = with_decodable_images(reply(vec![good.clone()])).await;
        assert_eq!(whole, reply(vec![good.clone()]));
        assert_eq!(with_decodable_images(reply(vec![image("image/jpeg", b64(png))])).await, whole, "typed by its bytes");
        assert_eq!(with_decodable_images(reply(Vec::new())).await, reply(Vec::new()));

        let text = json!({ "type": "text", "text": r#"{"deliverable":"del_1"}"# });
        let told = json!({ "type": "text", "text": UNDECODABLE_IMAGE });
        for (what, data) in [("empty", String::new()), ("a header alone", b64(&png[..8])), ("cut short", b64(&png[..png.len() / 2])), ("a page", b64(b"<!doctype html>")), ("not base64", "%%%".into())] {
            let checked = with_decodable_images(reply(vec![image("image/png", data)])).await;
            assert_eq!(call_result(checked), json!({ "content": [text, told], "isError": false }), "{what}");
        }

        let mixed = with_decodable_images(reply(vec![image("image/png", b64(&png[..40])), good.clone()])).await;
        assert_eq!(call_result(mixed), json!({ "content": [text, { "type": "image", "data": good.data, "mimeType": "image/png" }, told], "isError": false }));
    }

    /// Through `run_call` (the stdio relay and Streamable HTTP alike), a
    /// reply with pictures is answered with their image blocks.
    #[tokio::test]
    async fn run_call_answers_a_replys_pictures_as_image_blocks() {
        let calls = Calls::default();
        let (out, mut said) = mpsc::unbounded_channel::<Value>();
        run_call(&calls, json!(5), None, Duration::from_secs(30), &out, async move {
            Ok::<_, String>(ToolReply { text: "{}".into(), images: vec![ToolResultImage { media_type: "image/jpeg".into(), data: "/9j/".into() }], undecodable: false })
        });
        let answered = said.recv().await.unwrap();
        assert_eq!(answered["id"], json!(5));
        assert_eq!(answered["result"]["content"][0], json!({ "type": "text", "text": "{}" }));
        assert_eq!(answered["result"]["content"][1], json!({ "type": "image", "data": "/9j/", "mimeType": "image/jpeg" }));
        assert_eq!(answered["result"]["isError"], json!(false));
    }

    /// A git tool that changes a repository or origin may still run once
    /// it went out (the hub honours no key for it), on the full surface
    /// (`git_fetch` though offered as a read) and the tiered one (by its
    /// own name or through `tool_run`); a late fetch is told which ref to
    /// look at and where, and one that never left is still safe to retry.
    #[test]
    fn a_late_git_handoff_may_still_run() {
        let spec = |name: &str, reads: bool| ToolSpec { name: name.into(), reads, ..ToolSpec::default() };
        let may_run = [("branch_fetch", false), ("branch_publish", false), ("branch_push", false), ("branch_delete", false), ("git_tag", false), ("git_fetch", true)];
        let full: Vec<ToolSpec> = may_run.iter().map(|&(tool, reads)| spec(tool, reads)).chain([spec("branch_list", true), spec("git_remote_refs", true)]).collect();
        let tiered = [spec(TOOL_RUN, false)];
        for (tool, _) in may_run {
            assert!(MAY_RUN.contains(&tool), "{tool}");
            assert_eq!(call_kind(&full, tool, &json!({})), CallKind::MayRun, "{tool} on the full surface");
            assert_eq!(call_kind(&tiered, tool, &json!({})), CallKind::MayRun, "{tool} unlisted, by its own name");
            assert_eq!(call_kind(&tiered, TOOL_RUN, &json!({ "name": tool, "args": {} })), CallKind::MayRun, "{tool} through tool_run");
        }
        // Those that only read, said so on every surface: late, never told
        // they may still be running.
        for tool in ["branch_list", "git_remote_refs"] {
            assert!(!MAY_RUN.contains(&tool), "{tool}");
            assert_eq!(call_kind(&full, tool, &json!({})), CallKind::Reads, "{tool} on the full surface");
            assert_eq!(call_kind(&tiered, tool, &json!({})), CallKind::Reads, "{tool} unlisted, by its own name");
            for name in [tool.to_owned(), format!("mcp__pill__{tool}")] {
                let args = json!({ "name": name, "args": {} });
                let kind = call_kind(&tiered, TOOL_RUN, &args);
                assert_eq!(kind, CallKind::Reads, "{name} through tool_run");
                let wait = wait_for(TOOL_RUN, &args, Duration::from_millis(DEFAULT_WAIT_MS));
                let said = late(tool, wait, LinkPhase::Connected, 1, kind, Attempt { transmitted: true, via_tool_run: true, ..Attempt::default() });
                assert_eq!(said, format!("the hub did not answer within {} seconds (phase=hub_unresponsive, node_waiting=1)", if tool == "git_remote_refs" { 90 } else { 30 }), "{name}");
            }
        }

        let wait = GIT_HANDOFF_WAIT + LONG_POLL_GRACE;
        let sent = Attempt { transmitted: true, ..Attempt::default() };
        let late_of = |tool: &str, attempt: Attempt| late(tool, wait, LinkPhase::Connected, 1, CallKind::MayRun, attempt);
        assert_eq!(
            late_of("branch_fetch", sent),
            "the hub did not answer within 630 seconds (phase=hub_unresponsive, node_waiting=1): the call may still be running. Check the target ref (`ref_name`, default `refs/pill/handoffs/<branch>`) in the fetched folder before retrying"
        );
        assert_eq!(
            late_of("git_fetch", sent),
            "the hub did not answer within 630 seconds (phase=hub_unresponsive, node_waiting=1): the call may still be running. Check the target ref (`target_ref`, default `refs/remotes/origin/<branch>`, `refs/tags/<tag>` or `refs/pill/handoffs/commits/<12 hex>`) in the fetched folder before retrying"
        );
        for tool in ["branch_fetch", "git_fetch"] {
            assert_eq!(
                late_of(tool, Attempt::default()),
                "the hub did not answer within 630 seconds (phase=hub_unresponsive, node_waiting=1): the call never left this node (nothing was changed; safe to retry)",
                "{tool} never sent"
            );
        }
        for tool in ["branch_push", "git_tag"] {
            assert_eq!(late_of(tool, sent), "the hub did not answer within 630 seconds (phase=hub_unresponsive, node_waiting=1): the call may still be running. Check before retrying", "{tool}");
        }
    }

    /// A late command that went out is told what a retry would do: with
    /// the key it gave, safe; unkeyed, an outward send (or anything through
    /// `tool_run`) is warned that a new key will not catch this attempt;
    /// any other command is told to check. One that never left the node is
    /// safe to retry, whatever it is.
    #[test]
    fn a_late_call_says_whether_it_left_the_node_and_what_its_key_does() {
        let wait = Duration::from_millis(DEFAULT_WAIT_MS);
        let head = "the hub did not answer within 30 seconds (phase=hub_unresponsive, node_waiting=1): ";
        let sent = |keyed: bool, via_tool_run: bool| Attempt { transmitted: true, keyed, via_tool_run, ..Attempt::default() };
        let late_as = |tool: &str, kind: CallKind, attempt: Attempt| late(tool, wait, LinkPhase::Connected, 1, kind, attempt);
        let never = format!("{head}the call never left this node (nothing was changed; safe to retry)");
        for (tool, kind) in [("channel_send", CallKind::Command), ("board_post", CallKind::Command), ("consult_model", CallKind::MayRun), ("wiki_read", CallKind::Reads)] {
            assert_eq!(late_as(tool, kind, Attempt::default()), never, "{tool}");
            assert_eq!(late_as(tool, kind, Attempt { keyed: true, via_tool_run: true, ..Attempt::default() }), never, "{tool}");
        }
        let keyed = format!("{head}the change may still be made; retrying with the same idempotency_key is safe (made once)");
        assert_eq!(late_as("channel_send", CallKind::Command, sent(true, false)), keyed);
        assert_eq!(late_as("item_file", CallKind::Command, sent(true, true)), keyed);
        let unkeyed = format!(
            "{head}the change may still be made. Check before retrying (a new idempotency_key will not deduplicate against this unkeyed attempt; pass the same idempotency_key from the first attempt when retries must be once-only)"
        );
        for tool in IDEMPOTENCY_SCHEMA_TOOLS {
            assert_eq!(late_as(tool, CallKind::Command, sent(false, false)), unkeyed, "{tool}");
        }
        assert_eq!(
            late_as("item_file", CallKind::Command, sent(false, true)),
            format!(
                "{head}the change may still be made. Check before retrying (a new idempotency_key will not deduplicate against this unkeyed attempt; pass the same idempotency_key inside `args` from the first attempt when retries must be once-only)"
            ),
            "through tool_run: the key goes inside `args`"
        );
        assert!(late_as("channel_send", CallKind::Command, sent(false, true)).contains("inside `args`"), "an outward send through tool_run too");
        assert!(!late_as("channel_send", CallKind::Command, sent(false, false)).contains("inside `args`"), "a direct call puts it at the top");
        assert_eq!(late_as("board_post", CallKind::Command, sent(false, false)), format!("{head}the change may still be made. Check before retrying"));
        // A job may have started: where to look for it, through `tool_run`
        // too. Keyed, or never sent, it is told as any other command.
        let job = format!("{head}the job may still have started. Check `record_rows` (`collection: \"jobs\"`, or `\"asks\"` if it waits on an approval, `thread` set to this thread's id) before retrying");
        assert_eq!(late_as("job_start", CallKind::Command, sent(false, false)), job);
        assert_eq!(late_as("job_start", CallKind::Command, sent(false, true)), job);
        assert_eq!(late_as("job_start", CallKind::Command, sent(true, false)), keyed);
        let unsent = late_as("job_start", CallKind::Command, Attempt::default());
        assert!(unsent.ends_with("the call never left this node (nothing was changed; safe to retry)"), "{unsent}");
        assert_eq!(late_as("consult_model", CallKind::MayRun, sent(false, false)), format!("{head}the call may still be running. Check before retrying"));

        // What a frame says of its key: at its top, or in `tool_run`'s `args`.
        let thread: ThreadId = pill_proto::IdGen::new().id(1);
        let frame = |tool: &str, arguments: Value| ToolCallFrame { call: "c".into(), thread: thread.clone(), tool: tool.into(), arguments, at: 1 };
        assert_eq!(Attempt::of(&frame("channel_send", json!({ "messages": ["hi"], "idempotency_key": "k1" })), true), sent(true, false));
        assert_eq!(Attempt::of(&frame("channel_send", json!({ "messages": ["hi"] })), true), sent(false, false));
        for blank in [json!(null), json!(""), json!("  "), json!(7)] {
            assert!(!Attempt::of(&frame("channel_send", json!({ "idempotency_key": blank })), true).keyed, "{blank}");
        }
        assert_eq!(Attempt::of(&frame(TOOL_RUN, json!({ "name": "item_file", "args": { "idempotency_key": "k" } })), true), sent(true, true));
        assert_eq!(Attempt::of(&frame(TOOL_RUN, json!({ "name": "item_file", "args": {} })), false), Attempt { via_tool_run: true, ..Attempt::default() });
    }

    /// A `channel_send` is waited for at least 60 s, 15 s more for each
    /// message past the first, at most 90 s; a longer setting still wins.
    #[test]
    fn a_channel_send_is_waited_for_as_long_as_its_messages_take() {
        let settings = Duration::from_millis(DEFAULT_WAIT_MS);
        let secs = Duration::from_secs;
        let send = |n: usize| json!({ "to": "member", "messages": (0..n).map(|i| format!("m{i}")).collect::<Vec<_>>() });
        assert_eq!(wait_for("channel_send", &send(1), settings), secs(60));
        assert_eq!(wait_for("channel_send", &send(2), settings), secs(75));
        assert_eq!(wait_for("channel_send", &send(3), settings), secs(90));
        assert_eq!(wait_for("channel_send", &send(5), settings), secs(90), "capped");
        assert_eq!(wait_for("channel_send", &send(500), settings), secs(90), "capped, never overflows");
        assert_eq!(wait_for("channel_send", &json!({ "to": "member" }), settings), secs(60), "no messages: one");
        assert_eq!(wait_for("channel_send", &json!({ "messages": null }), settings), secs(60));
        assert_eq!(wait_for("channel_send", &send(0), settings), secs(60));
        assert_eq!(wait_for("channel_send", &send(2), secs(600)), secs(600), "a longer setting still wins");
        assert_eq!(wait_for(TOOL_RUN, &json!({ "name": "channel_send", "args": send(2) }), settings), secs(75), "through tool_run too");
        assert_eq!(wait_for("channel_react", &json!({}), settings), settings, "only channel_send");
    }

    /// A call given up on is always taken off the line's queue; the hub is
    /// told of it only if it went out (and the hub takes cancels): one that
    /// never left was never seen, so its cancel would only follow nothing.
    #[tokio::test(start_paused = true)]
    async fn a_call_that_never_left_is_evicted_and_never_cancelled_and_one_that_did_is_both() {
        let tools = Arc::new(Tools::open().unwrap());
        let (to, mut told) = mpsc::unbounded_channel::<CancelToolCall>();
        tools.cancel_to(Box::new(move |cancel| {
            let _ = to.send(cancel);
        }));
        let (evict, mut evicted) = mpsc::unbounded_channel::<String>();
        tools.evict_to(Box::new(move |call| {
            let _ = evict.send(call.to_owned());
        }));
        tools.hub_cancels(true);
        let drain = |rx: &mut mpsc::UnboundedReceiver<String>| std::iter::from_fn(|| rx.try_recv().ok()).collect::<Vec<_>>();
        let told_now = |told: &mut mpsc::UnboundedReceiver<CancelToolCall>| std::iter::from_fn(|| told.try_recv().ok()).collect::<Vec<_>>();
        let thread: ThreadId = pill_proto::IdGen::new().id(1);
        let frame = |call: &str| ToolCallFrame { call: call.into(), thread: thread.clone(), tool: "channel_send".into(), arguments: json!({ "messages": ["hi"] }), at: 1 };

        assert!(!tools.mark_transmitted("nobody"), "nothing waits for it");
        assert!(!tools.is_waiting("nobody"));

        // Never on a line: its time runs out, it is evicted, and the hub
        // hears nothing.
        let why = ask_hub_as(&tools, frame("queued"), Duration::from_millis(DEFAULT_WAIT_MS), CallKind::Command, |_| {}).await.unwrap_err();
        assert!(why.ends_with("the call never left this node (nothing was changed; safe to retry)"), "{why}");
        assert_eq!(drain(&mut evicted), ["queued"]);
        assert!(told_now(&mut told).is_empty(), "never cancelled: the hub never saw it");
        assert!(!tools.is_waiting("queued"));

        // On a line: evicted (in case it is queued again) and cancelled.
        let why = ask_hub_as(&tools, frame("on-line"), Duration::from_millis(DEFAULT_WAIT_MS), CallKind::Command, |frame| {
            assert!(tools.is_waiting(&frame.call));
            assert_eq!(tools.transmitted_for_tests(&frame.call), Some(false));
            assert!(tools.mark_transmitted(&frame.call));
            assert!(tools.mark_transmitted(&frame.call), "marked again: still true");
            assert_eq!(tools.transmitted_for_tests(&frame.call), Some(true));
        })
        .await
        .unwrap_err();
        assert!(why.contains("a new idempotency_key will not deduplicate against this unkeyed attempt"), "{why}");
        assert_eq!(drain(&mut evicted), ["on-line"]);
        assert_eq!(told_now(&mut told), [CancelToolCall { call: "on-line".into(), thread: thread.clone() }]);

        // Dropped (its harness cancelled it) before it left: evicted only.
        let asked = tokio::spawn({
            let (tools, frame) = (tools.clone(), frame("dropped"));
            async move { ask_hub(&tools, frame, Duration::from_secs(600), |_| {}).await }
        });
        for _ in 0..20 {
            tokio::task::yield_now().await;
        }
        assert!(tools.is_waiting("dropped"));
        asked.abort();
        let _ = asked.await;
        assert_eq!(drain(&mut evicted), ["dropped"]);
        assert!(told_now(&mut told).is_empty());

        // A stopped turn's calls: the same, each by whether it left.
        let _a = tools.put_waiting_for_tests(frame("stop-unsent"));
        let _b = tools.put_waiting_for_tests(frame("stop-sent"));
        assert!(tools.mark_transmitted("stop-sent"));
        assert_eq!(tools.cancel_thread(&thread), 2);
        let mut gone = drain(&mut evicted);
        gone.sort();
        assert_eq!(gone, ["stop-sent", "stop-unsent"]);
        assert_eq!(told_now(&mut told), [CancelToolCall { call: "stop-sent".into(), thread: thread.clone() }]);
    }

    /// B93: a long poll sent again after a reconnect asks only for the whole
    /// seconds of its `wait` left (clamped as the hub clamps it), and for 0
    /// once that is gone; its id, thread, tool, time and every other
    /// argument stay as they were. Any other call, and a `wait` the hub does
    /// not wait on, is sent again exactly as it was first sent.
    #[test]
    fn a_long_poll_sent_again_asks_only_for_the_wait_it_has_left() {
        let secs = Duration::from_secs;
        let thread: ThreadId = pill_proto::IdGen::new().id(1);
        let frame = |tool: &str, arguments: Value| ToolCallFrame { call: "c1".into(), thread: thread.clone(), tool: tool.into(), arguments, at: 7 };
        let wait_after = |tool: &str, arguments: Value, elapsed: Duration| replayed(frame(tool, arguments), elapsed).arguments["wait"].clone();

        // `board_read`: what is left, in whole seconds, rounded down.
        assert_eq!(wait_after("board_read", json!({ "wait": 120 }), Duration::ZERO), json!(120));
        assert_eq!(wait_after("board_read", json!({ "wait": 120 }), secs(45)), json!(75));
        assert_eq!(wait_after("board_read", json!({ "wait": 120 }), Duration::from_millis(45_400)), json!(74), "rounded down, so the hub answers first");
        assert_eq!(wait_after("board_read", json!({ "wait": 120 }), secs(119)), json!(1));
        // Gone, or past: 0, which the hub answers at once.
        assert_eq!(wait_after("board_read", json!({ "wait": 120 }), Duration::from_millis(119_500)), json!(0));
        assert_eq!(wait_after("board_read", json!({ "wait": 120 }), secs(120)), json!(0));
        assert_eq!(wait_after("board_read", json!({ "wait": 120 }), secs(149)), json!(0));
        // Clamped to the hub's most first, as the hub clamps it.
        assert_eq!(wait_after("board_read", json!({ "wait": 86_400 }), secs(10)), json!(u64::from(READ_WAIT_MOST) - 10));
        assert_eq!(wait_after("board_read", json!({ "wait": u64::MAX }), secs(10)), json!(u64::from(READ_WAIT_MOST) - 10));

        // `board_task_claim` the same, every other argument kept.
        let claim = replayed(frame("board_task_claim", json!({ "wait": 600, "labels": ["x"], "channel": "ops/deploys", "seq": null })), secs(250));
        assert_eq!(claim, frame("board_task_claim", json!({ "wait": 350, "labels": ["x"], "channel": "ops/deploys", "seq": null })));
        assert_eq!(wait_after("board_task_claim", json!({ "wait": 3600 }), secs(30)), json!(u64::from(CLAIM_WAIT_MOST) - 30));
        assert_eq!(wait_after("board_task_claim", json!({ "wait": 60 }), secs(61)), json!(0));

        // Not a long poll: sent again exactly as it was.
        for (tool, arguments) in [
            ("board_task_claim", json!({ "seq": 42, "wait": 600 })),
            ("board_post", json!({ "channel": "waves/active", "wait": 120 })),
            ("recall_ask", json!({ "question": "q", "wait": 120 })),
            ("job_output", json!({ "job": "j", "wait": 120_000 })),
            ("thread_ask_peer", json!({ "blocking": true, "wait": 600_000 })),
            ("thread_ask_peer", json!({ "wait": 600_000 })),
            ("thread_ask_peer", json!({ "blocking": null, "wait": 600_000 })),
            ("board_read", json!({ "channel": "waves/active" })),
            ("board_read", json!({ "wait": 0 })),
            ("board_read", json!({ "wait": null })),
            ("board_read", json!({ "wait": -5 })),
            ("board_read", json!({ "wait": 12.5 })),
            ("board_read", json!({ "wait": "120" })),
            ("board_read", Value::Null),
            ("board_read", json!([120])),
        ] {
            assert_eq!(replayed(frame(tool, arguments.clone()), secs(100)), frame(tool, arguments), "{tool}");
        }
    }

    /// A call that says its wait in `wait_ms` is sent again asking only for
    /// the milliseconds left of it, as the hub clamps and defaults it: a
    /// `job_start` for none under the least the hub holds one, so its job's
    /// id comes back at once; an `op_wait` and a blocking `consult_model`
    /// for that least. A wait the hub does not wait on, or refuses, is sent
    /// again as it was.
    #[test]
    fn a_wait_ms_sent_again_asks_only_for_what_is_left() {
        let ms = Duration::from_millis;
        let thread: ThreadId = pill_proto::IdGen::new().id(1);
        let frame = |tool: &str, arguments: Value| ToolCallFrame { call: "c1".into(), thread: thread.clone(), tool: tool.into(), arguments, at: 7 };
        // Direct, and in every place `tool_run` holds arguments.
        let again = |tool: &str, sent: Value, elapsed: u64, wanted: Value| {
            assert_eq!(replayed(frame(tool, sent.clone()), ms(elapsed)), frame(tool, wanted.clone()), "{tool} {sent} after {elapsed}");
            for key in pill_proto::tool_run::RUN_ARGS_KEYS {
                let run = |arguments: &Value| json!({ "name": tool, key: arguments });
                assert_eq!(replayed(frame(TOOL_RUN, run(&sent)), ms(elapsed)), frame(TOOL_RUN, run(&wanted)), "{tool} {sent} in {key} after {elapsed}");
                let by_tool = |arguments: &Value| json!({ "tool": tool, key: arguments });
                assert_eq!(replayed(frame(TOOL_RUN, by_tool(&sent)), ms(elapsed)), frame(TOOL_RUN, by_tool(&wanted)), "{tool} {sent} by `tool` in {key} after {elapsed}");
                let nested = |arguments: &Value| json!({ "name": TOOL_RUN, "args": run(arguments) });
                assert_eq!(replayed(frame(TOOL_RUN, nested(&sent)), ms(elapsed)), frame(TOOL_RUN, nested(&wanted)), "{tool} {sent} nested after {elapsed}");
            }
        };
        let job = |wait: Value| json!({ "thread": "t", "command": "make", "wait_ms": wait });
        for (asked, elapsed, left) in [
            (420_000, 0, 420_000),
            (420_000, 100_500, 319_500),
            (420_000, 415_000, 5_000),
            (420_000, 415_001, 0),
            (420_000, 420_000, 0),
            (420_000, 434_000, 0),
            // Clamped as the hub clamps it first.
            (9_000_000, 100_000, 500_000),
            (1, 0, 5_000),
            (1, 1, 0),
        ] {
            again("job_start", job(json!(asked)), elapsed, job(json!(left)));
        }
        for (sent, elapsed, wanted) in [
            (json!({ "id": "job_1", "wait_ms": 420_000 }), 100_500, json!({ "id": "job_1", "wait_ms": 319_500 })),
            (json!({ "id": "job_1", "wait_ms": 420_000 }), 416_000, json!({ "id": "job_1", "wait_ms": 5_000 })),
            (json!({ "id": "job_1", "wait_ms": 420_000 }), 434_000, json!({ "id": "job_1", "wait_ms": 5_000 })),
            (json!({ "id": "job_1", "wait_ms": 9_000_000 }), 0, json!({ "id": "job_1", "wait_ms": 600_000 })),
            (json!({ "ids": ["a", "b"], "mode": "all" }), 60_000, json!({ "ids": ["a", "b"], "mode": "all", "wait_ms": 240_000 })),
            (json!({ "id": "job_1", "wait_ms": null }), 60_000, json!({ "id": "job_1", "wait_ms": 240_000 })),
            // `timeout_ms` alone: what the hub would have held it, never
            // the longer default.
            (json!({ "id": "job_1", "timeout_ms": 45_000 }), 10_000, json!({ "id": "job_1", "timeout_ms": 35_000, "wait_ms": 35_000 })),
            (json!({ "id": "job_1", "timeout_ms": 600_000 }), 10_000, json!({ "id": "job_1", "timeout_ms": 290_000, "wait_ms": 290_000 })),
        ] {
            again("op_wait", sent, elapsed, wanted);
        }
        for (sent, elapsed, wanted) in [
            (json!({ "question": "q", "wait_ms": 420_000 }), 100_500, json!({ "question": "q", "wait_ms": 319_500 })),
            (json!({ "question": "q", "blocking": true, "wait_ms": 60_000 }), 59_000, json!({ "question": "q", "blocking": true, "wait_ms": 5_000 })),
            (json!({ "question": "q" }), 60_000, json!({ "question": "q", "wait_ms": 240_000 })),
            (json!({ "question": "q", "blocking": null, "timeout_ms": 90_000 }), 30_000, json!({ "question": "q", "blocking": null, "timeout_ms": 60_000, "wait_ms": 60_000 })),
            (json!({ "question": "q", "timeout_ms": 600_000, "wait_ms": 90_000 }), 30_000, json!({ "question": "q", "timeout_ms": 60_000, "wait_ms": 60_000 })),
            (json!({ "question": "q", "timeout_ms": null, "wait_ms": 90_000 }), 30_000, json!({ "question": "q", "timeout_ms": null, "wait_ms": 60_000 })),
        ] {
            again("consult_model", sent, elapsed, wanted);
        }
        // Written into its `name`: the canonical shape.
        let written = replayed(frame(TOOL_RUN, json!({ "name": "op_wait\", \"args\": {\"id\": \"job_1\", \"wait_ms\": 120000}}" })), ms(45_000));
        assert_eq!(written.arguments, json!({ "name": "op_wait", "args": { "id": "job_1", "wait_ms": 75_000 } }));
        for (tool, sent) in [
            ("job_start", json!({ "thread": "t", "command": "make" })),
            ("job_start", job(json!(0))),
            ("job_start", job(Value::Null)),
            ("job_start", job(json!("60000"))),
            ("op_wait", json!({ "id": "job_1", "wait_ms": "soon" })),
            ("op_wait", json!({ "id": "job_1", "wait_ms": 60_000, "timeout_ms": -5 })),
            ("consult_model", json!({ "question": "q", "blocking": false })),
            ("consult_model", json!({ "question": "q", "blocking": false, "wait_ms": 60_000 })),
            ("consult_model", json!({ "question": "q", "wait_ms": 12.5 })),
            ("thread_ask_peer", json!({ "blocking": true, "wait": 600_000 })),
            ("job_output", json!({ "job": "j", "wait_ms": 60_000 })),
        ] {
            again(tool, sent.clone(), 30_000, sent);
        }
    }

    /// Whenever a call that says `wait_ms` is sent again, the hub, holding
    /// it as long as it then asks, answers before the node gives it up:
    /// up to [`LONG_POLL_GRACE`] less the hub's least past the wait asked.
    #[test]
    fn a_wait_ms_sent_again_ends_before_the_node_gives_up() {
        let thread: ThreadId = pill_proto::IdGen::new().id(1);
        let grace = LONG_POLL_GRACE.as_millis() as u64;
        for tool in ["job_start", "op_wait", "consult_model"] {
            for asked in [5_000, 60_000, 420_000, 600_000] {
                let arguments = json!({ "wait_ms": asked });
                let gives_up = wait_for(tool, &arguments, Duration::ZERO).as_millis() as u64;
                assert_eq!(gives_up, asked + grace, "{tool}");
                for elapsed in [0, 1, asked / 2, asked - 1, asked, asked + grace - WAIT_MS_LEAST] {
                    let frame = ToolCallFrame { call: "c1".into(), thread: thread.clone(), tool: tool.into(), arguments: arguments.clone(), at: 7 };
                    let left = replayed(frame, Duration::from_millis(elapsed)).arguments["wait_ms"].as_u64().unwrap();
                    assert!(elapsed + left <= gives_up, "{tool} asking {asked}, sent again after {elapsed} asking {left}");
                    assert!(left == 0 || (WAIT_MS_LEAST..=600_000).contains(&left), "{tool}: {left}");
                }
            }
        }
    }

    /// B93 end to end: a `board_read` asking to wait 120 seconds whose hub
    /// restarts 100 seconds in is sent again asking for the 20 it has left,
    /// and again at 110 for the 10 left then, so a fresh hub that waits all
    /// of it and finds nothing answers at 120 seconds, before the node's 150. Sent again with the whole 120 (as
    /// before B93), the same quiet poll would fail as unanswered at 150. And
    /// a restart between its `wait` and the node's time asks for 0: the hub
    /// answers at once.
    #[tokio::test(start_paused = true)]
    async fn a_long_poll_sent_again_after_a_hub_restart_is_answered_in_time() {
        let tools = Arc::new(Tools::open().unwrap());
        let frame = |call: &str| ToolCallFrame { call: call.into(), thread: pill_proto::IdGen::new().id(1), tool: "board_read".into(), arguments: json!({ "channel": "waves/active", "wait": 120 }), at: 1 };
        let settings = Duration::from_millis(DEFAULT_WAIT_MS);
        let secs = Duration::from_secs;
        // A fresh hub, as it does a `board_read` it is sent: waits all of
        // the `wait` the frame asks for, nothing comes, it says so.
        let fresh_hub = |frame: ToolCallFrame| {
            let tools = tools.clone();
            tokio::spawn(async move {
                tokio::time::sleep(secs(frame.arguments["wait"].as_u64().unwrap())).await;
                if let Some(waiting) = tools.take(&frame.call) {
                    let _ = waiting.reply.send(ToolResult { id: "r".into(), call: frame.call.clone(), thread: frame.thread.clone(), content: "nothing new".into(), error: None, images: Vec::new() });
                }
            })
        };

        let began = tokio::time::Instant::now();
        let asked = ask_hub(&tools, frame("restarted"), settings, |_| {});
        tokio::pin!(asked);
        assert!(tokio::time::timeout(secs(100), &mut asked).await.is_err(), "the first hub is gone with the poll");
        let again = tools.waiting();
        assert_eq!(again.len(), 1);
        assert_eq!(again[0].arguments, json!({ "channel": "waves/active", "wait": 20 }));
        assert_eq!((again[0].call.as_str(), again[0].tool.as_str(), again[0].at), ("restarted", "board_read", 1));
        // That hub goes too, 10 seconds on: sent again a second time, it
        // still counts from the first send (not 0, as from the 20 asked the
        // last time, nor 110, as from that send).
        assert!(tokio::time::timeout(secs(10), &mut asked).await.is_err());
        let again = tools.waiting();
        assert_eq!(again.len(), 1);
        assert_eq!(again[0].arguments, json!({ "channel": "waves/active", "wait": 10 }));
        let hub = fresh_hub(again[0].clone());
        assert_eq!(asked.await, Ok("nothing new".to_owned()));
        assert_eq!(began.elapsed(), secs(120), "answered when its first `wait` was up");
        hub.await.unwrap();

        // Negative control: the whole `wait` sent again outlasts the node.
        let began = tokio::time::Instant::now();
        let asked = ask_hub(&tools, frame("whole"), settings, |_| {});
        tokio::pin!(asked);
        assert!(tokio::time::timeout(secs(100), &mut asked).await.is_err());
        let hub = fresh_hub(frame("whole"));
        let why = asked.await.unwrap_err();
        assert!(why.starts_with("the hub did not answer within 150 seconds (phase=hub_disconnected, node_waiting="), "{why}");
        assert_eq!(began.elapsed(), secs(150));
        hub.await.unwrap();

        // A restart 140 seconds in: past its `wait`, within the node's time.
        let began = tokio::time::Instant::now();
        let asked = ask_hub(&tools, frame("late"), settings, |_| {});
        tokio::pin!(asked);
        assert!(tokio::time::timeout(secs(140), &mut asked).await.is_err());
        let again = tools.waiting();
        assert_eq!(again[0].arguments["wait"], json!(0));
        let hub = fresh_hub(again[0].clone());
        assert_eq!(asked.await, Ok("nothing new".to_owned()));
        assert_eq!(began.elapsed(), secs(140), "answered at once");
        hub.await.unwrap();
        assert!(tools.waiting().is_empty());
    }

    /// B48: a `recall_ask` the hub never answers (its frame lost) is given
    /// up on at [`RECALL_ASK_WAIT`] and not a moment before, forgotten so it
    /// is never sent again; one the hub answers in time is the answer.
    #[tokio::test(start_paused = true)]
    async fn a_recall_ask_the_hub_never_answers_ends_at_the_ceiling() {
        let tools = Tools::open().unwrap();
        let frame = |call: &str| ToolCallFrame { call: call.into(), thread: pill_proto::IdGen::new().id(1), tool: "recall_ask".into(), arguments: json!({}), at: 1 };
        let settings = Duration::from_millis(DEFAULT_WAIT_MS);
        let sent = Mutex::new(Vec::new());
        let began = tokio::time::Instant::now();
        let asked = ask_hub(&tools, frame("lost"), settings, |frame| sent.lock().unwrap().push(frame.call));
        tokio::pin!(asked);
        // Still waiting a second before the ceiling, and still to be sent
        // again after a reconnect.
        assert!(tokio::time::timeout(RECALL_ASK_WAIT - Duration::from_secs(1), &mut asked).await.is_err());
        assert_eq!(tools.waiting().len(), 1);
        let why = asked.await.unwrap_err();
        assert_eq!(began.elapsed(), RECALL_ASK_WAIT);
        assert!(why.contains("never answered within 3720 seconds"), "{why}");
        assert!(tools.waiting().is_empty(), "never sent again");
        assert_eq!(*sent.lock().unwrap(), ["lost"]);

        // Answered after an hour of thinking: the answer, not cut off.
        let asked = ask_hub(&tools, frame("slow"), settings, |_| {});
        tokio::pin!(asked);
        assert!(tokio::time::timeout(Duration::from_secs(3600), &mut asked).await.is_err());
        let waiting = tools.take("slow").unwrap();
        let _ = waiting.reply.send(ToolResult { id: "r".into(), call: "slow".into(), thread: waiting.frame.thread.clone(), content: "Milo".into(), error: None, images: Vec::new() });
        assert_eq!(asked.await, Ok("Milo".to_owned()));
    }

    /// A call the harness cancels, or whose relay ends, is dropped: it no
    /// longer waits, and is never sent to the hub again.
    #[tokio::test]
    async fn a_cancelled_call_and_a_relays_calls_are_dropped_and_forgotten() {
        let tools = Arc::new(Tools::open().unwrap());
        let (calls, (dropped, mut gone)) = (Calls::default(), mpsc::unbounded_channel::<&'static str>());
        struct Told(&'static str, mpsc::UnboundedSender<&'static str>);
        impl Drop for Told {
            fn drop(&mut self) {
                let _ = self.1.send(self.0);
            }
        }
        let (started, mut running) = mpsc::unbounded_channel::<()>();
        // As `call` does: in `waiting`, and its `Forget`, in one step.
        let waits = |name: &'static str, id: &str| {
            let (tools, told, started, id) = (tools.clone(), Told(name, dropped.clone()), started.clone(), id.to_owned());
            async move {
                let _told = told;
                let (reply, _answered) = oneshot::channel();
                let frame = ToolCallFrame { call: name.into(), thread: pill_proto::IdGen::new().id(1), tool: "recall_ask".into(), arguments: json!({}), at: 1 };
                tools.waiting.lock().unwrap().insert(id.clone(), Waiting { frame, reply, since: tokio::time::Instant::now(), paused: false, transmitted: false });
                let _forget = Forget { tools: &tools, call: id };
                let _ = started.send(());
                std::future::pending::<()>().await;
            }
        };
        calls.run(&json!(1), waits("first", "c1"));
        calls.run(&json!("two"), waits("second", "c2"));
        for _ in 0..2 {
            tokio::time::timeout(Duration::from_secs(5), running.recv()).await.unwrap().unwrap();
        }
        assert_eq!(tools.waiting().len(), 2);
        assert!(!calls.cancel(&json!(3)), "no such request");
        assert!(calls.cancel(&json!(1)));
        assert_eq!(tokio::time::timeout(Duration::from_secs(5), gone.recv()).await.unwrap(), Some("first"));
        assert_eq!(tools.waiting().iter().map(|frame| frame.call.as_str()).collect::<Vec<_>>(), ["second"]);
        assert!(!calls.cancel(&json!(1)), "cancelled once");
        // The relay's session ends: its calls go with it.
        drop(calls);
        assert_eq!(tokio::time::timeout(Duration::from_secs(5), gone.recv()).await.unwrap(), Some("second"));
        assert!(tools.waiting().is_empty());
        // A harness that reuses an id in flight: the earlier call's end
        // never takes out the later one, which stays cancellable.
        let calls = Calls::default();
        let (finish, finished) = oneshot::channel::<()>();
        calls.run(&json!(5), async move {
            let _ = finished.await;
        });
        calls.run(&json!(5), std::future::pending::<()>());
        let _ = finish.send(());
        for _ in 0..10 {
            tokio::task::yield_now().await;
        }
        assert!(calls.cancel(&json!(5)), "the later call is still in flight");
        // A call that ends by itself takes itself out.
        let calls = Calls::default();
        calls.run(&json!(9), async {});
        tokio::time::timeout(Duration::from_secs(5), async {
            while !Calls::locked(&calls.running).is_empty() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
    }

    /// Only a string or a number is a progress token: anything else, or
    /// none, asks for no progress.
    #[test]
    fn a_progress_token_is_a_string_or_a_number_under_meta() {
        let token = |params: Value| progress_token(&params);
        assert_eq!(token(json!({ "name": "x", "_meta": { "progressToken": "t-1" } })), Some(json!("t-1")));
        assert_eq!(token(json!({ "name": "x", "_meta": { "progressToken": 7 } })), Some(json!(7)));
        for none in [json!({ "name": "x" }), json!({ "_meta": {} }), json!({ "_meta": { "progressToken": null } }), json!({ "_meta": { "progressToken": { "a": 1 } } }), json!({ "_meta": { "progressToken": true } }), Value::Null] {
            assert_eq!(token(none.clone()), None, "{none}");
        }
    }

    /// The node's [`PROGRESS_EVERY`] is the engine's own server's beat.
    #[test]
    fn progress_beats_every_thirty_seconds() {
        assert_eq!(PROGRESS_EVERY, Duration::from_secs(30));
    }

    fn drained(said: &mut mpsc::UnboundedReceiver<Value>) -> Vec<Value> {
        std::iter::from_fn(|| said.try_recv().ok()).collect()
    }

    /// A call asked under a progress token (a string or a number) says it is
    /// still working every beat, numbered from 1, until its answer; after
    /// its answer, nothing more.
    #[tokio::test(start_paused = true)]
    async fn a_slow_call_with_a_progress_token_beats_until_its_answer_and_never_after() {
        for (id, token) in [(json!(7), json!("tok-7")), (json!("call-b"), json!(42))] {
            let calls = Calls::default();
            let (out, mut said) = mpsc::unbounded_channel::<Value>();
            let (finish, finished) = oneshot::channel::<()>();
            let every = Duration::from_secs(30);
            run_call(&calls, id.clone(), Some(token.clone()), every, &out, async move {
                let _ = finished.await;
                Ok("done".to_owned())
            });
            for beat in 1..=3u64 {
                let note = said.recv().await.unwrap();
                assert_eq!(note, progress(&token, beat));
                assert_eq!(note["method"], "notifications/progress");
                assert_eq!(note["params"]["progressToken"], token);
                assert_eq!(note["params"]["progress"], beat);
            }
            let _ = finish.send(());
            let answered = said.recv().await.unwrap();
            assert_eq!((answered["id"].clone(), answered["result"]["content"][0]["text"].clone(), answered["result"]["isError"].clone()), (id.clone(), json!("done"), json!(false)));
            tokio::time::sleep(every * 5).await;
            assert!(drained(&mut said).is_empty(), "no beat after the answer");
            assert!(Calls::locked(&calls.running).is_empty(), "the call took itself out");
        }
    }

    /// A call the harness cancels mid-way stops beating at once: no beat
    /// leaks after `notifications/cancelled`.
    #[tokio::test(start_paused = true)]
    async fn a_cancelled_call_stops_its_progress_at_once() {
        let calls = Calls::default();
        let (out, mut said) = mpsc::unbounded_channel::<Value>();
        let every = Duration::from_secs(30);
        run_call(&calls, json!(3), Some(json!("tok")), every, &out, std::future::pending::<Result<String, String>>());
        assert_eq!(said.recv().await.unwrap(), progress(&json!("tok"), 1));
        assert!(calls.cancel(&json!(3)));
        tokio::time::sleep(every * 5).await;
        assert!(drained(&mut said).is_empty(), "no beat, and no answer, after a cancel");
        // So does a relay's session ending with its calls.
        run_call(&calls, json!(4), Some(json!(9)), every, &out, std::future::pending::<Result<String, String>>());
        assert_eq!(said.recv().await.unwrap(), progress(&json!(9), 1));
        drop(calls);
        tokio::time::sleep(every * 5).await;
        assert!(drained(&mut said).is_empty(), "no beat after the relay's calls are dropped");
    }

    /// A call asked with no progress token says nothing until its answer,
    /// however long it runs.
    #[tokio::test(start_paused = true)]
    async fn a_call_with_no_progress_token_says_nothing_until_its_answer() {
        let calls = Calls::default();
        let (out, mut said) = mpsc::unbounded_channel::<Value>();
        let (finish, finished) = oneshot::channel::<()>();
        let every = Duration::from_secs(30);
        let params = json!({ "name": "integration_exec", "arguments": {} });
        run_call(&calls, json!(1), progress_token(&params), every, &out, async move {
            let _ = finished.await;
            Err::<String, String>("refused".to_owned())
        });
        tokio::time::sleep(every * 10).await;
        assert!(drained(&mut said).is_empty(), "no progress without a token");
        let _ = finish.send(());
        let answered = said.recv().await.unwrap();
        assert_eq!((answered["id"].clone(), answered["result"]["isError"].clone()), (json!(1), json!(true)));
        assert!(drained(&mut said).is_empty());
    }

    /// A thread's turn is stopped: each of its calls waiting for the hub is
    /// answered at once as cancelled (its harness unblocked, not left on an
    /// open call until its time is up) and forgotten, never sent again;
    /// another thread's call goes on waiting for the hub's answer.
    #[tokio::test]
    async fn a_stop_cancels_the_threads_waiting_calls_and_no_others() {
        let tools = Arc::new(Tools::open().unwrap());
        let mut ids = pill_proto::IdGen::new();
        let (stopped, other): (ThreadId, ThreadId) = (ids.id(1), ids.id(2));
        let frame = |call: &str, thread: &ThreadId, tool: &str| ToolCallFrame { call: call.into(), thread: thread.clone(), tool: tool.into(), arguments: json!({}), at: 1 };
        let wait = Duration::from_secs(600);
        let ask = |frame: ToolCallFrame| {
            let tools = tools.clone();
            tokio::spawn(async move { ask_hub(&tools, frame, wait, |_| {}).await })
        };
        let first = ask(frame("a1", &stopped, "board_read"));
        let second = ask(frame("a2", &stopped, "recall_ask"));
        let theirs = ask(frame("b1", &other, "board_read"));
        tokio::time::timeout(Duration::from_secs(5), async {
            while tools.waiting().len() < 3 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();

        let began = std::time::Instant::now();
        assert_eq!(tools.cancel_thread(&stopped), 2);
        for call in [first, second] {
            let said = tokio::time::timeout(Duration::from_secs(1), call).await.expect("unblocked at once").unwrap();
            assert_eq!(said, Err(CANCELLED_BY_STOP.to_owned()));
        }
        assert!(began.elapsed() < Duration::from_millis(500), "{:?}", began.elapsed());
        assert_eq!(tools.waiting().iter().map(|frame| frame.call.as_str()).collect::<Vec<_>>(), ["b1"], "only the other thread's call is sent again");
        assert_eq!(tools.cancel_thread(&stopped), 0, "nothing left of it");

        // The other thread's call still takes the hub's answer.
        assert!(!theirs.is_finished());
        let waiting = tools.take("b1").unwrap();
        let _ = waiting.reply.send(ToolResult { id: "r".into(), call: "b1".into(), thread: other.clone(), content: "posts".into(), error: None, images: Vec::new() });
        assert_eq!(tokio::time::timeout(Duration::from_secs(1), theirs).await.unwrap().unwrap(), Ok("posts".to_owned()));
        assert!(tools.waiting().is_empty());
    }

    /// B48 follow-up (P2-1): however a call stops being waited for before
    /// the hub answers it (dropped by a cancel or its relay, its time up,
    /// its turn stopped), a hub that takes it is told once, by the call's id
    /// and thread; an answered call never is, and a hub from before never
    /// hears of any.
    #[tokio::test(start_paused = true)]
    async fn a_call_given_up_on_is_said_to_a_hub_that_takes_it_and_an_answered_one_never_is() {
        let tools = Arc::new(Tools::open().unwrap());
        let (to, mut told) = mpsc::unbounded_channel::<CancelToolCall>();
        tools.cancel_to(Box::new(move |cancel| {
            let _ = to.send(cancel);
        }));
        let mut ids = pill_proto::IdGen::new();
        let (thread, other): (ThreadId, ThreadId) = (ids.id(1), ids.id(2));
        let frame = |call: &str, thread: &ThreadId| ToolCallFrame { call: call.into(), thread: thread.clone(), tool: "recall_ask".into(), arguments: json!({}), at: 1 };
        let settle = || async {
            for _ in 0..20 {
                tokio::task::yield_now().await;
            }
        };
        let told_now = |told: &mut mpsc::UnboundedReceiver<CancelToolCall>| std::iter::from_fn(|| told.try_recv().ok()).collect::<Vec<_>>();

        // A hub from before: nothing is said, whatever becomes of a call.
        let asked = tokio::spawn({
            let tools = tools.clone();
            let frame = frame("old-hub", &thread);
            async move { ask_hub(&tools, frame, Duration::from_secs(1), |_| {}).await }
        });
        settle().await;
        asked.abort();
        let _ = asked.await;
        assert!(told_now(&mut told).is_empty(), "never said to a hub that does not take it");

        tools.hub_cancels(true);
        // Dropped while it waits (the harness's cancel, its relay gone).
        let asked = tokio::spawn({
            let tools = tools.clone();
            let frame = frame("dropped", &thread);
            async move { ask_hub(&tools, frame, Duration::from_secs(600), |frame| assert!(tools.mark_transmitted(&frame.call))).await }
        });
        settle().await;
        assert_eq!(tools.waiting().len(), 1);
        asked.abort();
        let _ = asked.await;
        assert_eq!(told_now(&mut told), [CancelToolCall { call: "dropped".into(), thread: thread.clone() }]);
        assert!(tools.waiting().is_empty());

        // Its time up: the hub is told too, so it stops the work.
        let why = ask_hub(&tools, frame("late", &thread), Duration::from_millis(DEFAULT_WAIT_MS), |frame| assert!(tools.mark_transmitted(&frame.call))).await;
        assert!(why.is_err());
        // `recall_ask` is waited for RECALL_ASK_WAIT: the paused clock ran it out.
        assert_eq!(told_now(&mut told), [CancelToolCall { call: "late".into(), thread: thread.clone() }]);

        // Answered: nothing to stop.
        let asked = tokio::spawn({
            let tools = tools.clone();
            let frame = frame("answered", &thread);
            async move { ask_hub(&tools, frame, Duration::from_secs(600), |_| {}).await }
        });
        settle().await;
        let result = ToolResult { id: "r".into(), call: "answered".into(), thread: thread.clone(), content: "Milo".into(), error: None, images: Vec::new() };
        let waiting = tools.take("answered").unwrap();
        let _ = waiting.reply.send(result);
        assert_eq!(asked.await.unwrap(), Ok("Milo".to_owned()));
        assert!(told_now(&mut told).is_empty(), "an answered call is never cancelled");

        // Its turn stopped: each of its calls is said once, another
        // thread's is not.
        let spawn = |call: &'static str, thread: &ThreadId| {
            let (tools, frame) = (tools.clone(), frame(call, thread));
            tokio::spawn(async move { ask_hub(&tools, frame, Duration::from_secs(600), |frame| assert!(tools.mark_transmitted(&frame.call))).await })
        };
        let (stopped, theirs) = (spawn("stopped", &thread), spawn("theirs", &other));
        settle().await;
        assert_eq!(tools.cancel_thread(&thread), 1);
        assert_eq!(stopped.await.unwrap(), Err(CANCELLED_BY_STOP.to_owned()));
        assert_eq!(told_now(&mut told), [CancelToolCall { call: "stopped".into(), thread: thread.clone() }], "said once, not again when its wait ends");
        theirs.abort();
        let _ = theirs.await;
        assert_eq!(told_now(&mut told), [CancelToolCall { call: "theirs".into(), thread: other.clone() }]);
    }

    #[test]
    fn each_thread_has_a_key_of_its_own_that_stays() {
        let dir = std::env::temp_dir().join(format!("pill-node-tools-{}", uuid::Uuid::new_v4()));
        let store = Store::open(&dir.join("node.sqlite3")).unwrap();
        let tools = Tools::open().unwrap();
        let mut ids = pill_proto::IdGen::new();
        let (one, two, never): (ThreadId, ThreadId, ThreadId) = (ids.id(1), ids.id(2), ids.id(3));
        for thread in [&one, &two] {
            store
                .add_thread(&crate::store::ThreadRow {
                    thread: thread.clone(),
                    chat: uuid::Uuid::new_v4().to_string(),
                    title: "A thread".into(),
                    harness: "p".into(),
                    model: None,
                    folder: "/tmp".into(),
                    parent: None,
                    token: None,
                    merge: "{}".into(),
                    quiet_after_ms: None,
                    created_at: 1,
                    ask_before: pill_proto::wire::AskBefore::Nothing,
                    effort: None,
                    run_auth: None,
                })
                .unwrap();
        }
        let key = |thread: &ThreadId| tools.server_for(&store, thread).unwrap().env[KEY_VAR].clone();
        assert_eq!(key(&one), key(&one));
        assert_ne!(key(&one), key(&two));
        assert_eq!(store.thread_of_tools_key(&key(&two)).unwrap(), Some(two));
        assert_eq!(store.thread_of_tools_key("not a key").unwrap(), None);
        // A thread the node does not have is given no tool server.
        assert!(tools.server_for(&store, &never).is_none());
        let server = tools.server_for(&store, &one).unwrap();
        assert_eq!((server.name.as_str(), server.args.as_slice()), (SERVER, &["tools".to_owned()][..]));
        assert_eq!(server.env[ADDRESS_VAR], tools.address());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The path a real call takes: `wait_on_background` is the node's to
    /// answer only for a thread whose chat's agent waits, never the hub's
    /// tool of that name, and its `AwaitBackground` names the chat of the
    /// thread behind the relay's key, as the store holds it.
    #[tokio::test]
    async fn a_wait_is_answered_for_the_calling_threads_own_chat_and_only_where_it_waits() {
        let dir = std::env::temp_dir().join(format!("pill-node-tools-{}", uuid::Uuid::new_v4()));
        let store = Store::open(&dir.join("node.sqlite3")).unwrap();
        let mut ids = pill_proto::IdGen::new();
        let (waking, still, gone): (ThreadId, ThreadId, ThreadId) = (ids.id(1), ids.id(2), ids.id(3));
        let mut chats = Vec::new();
        for thread in [&waking, &still] {
            let chat = uuid::Uuid::new_v4().to_string();
            chats.push(chat.clone());
            store
                .add_thread(&crate::store::ThreadRow {
                    thread: thread.clone(),
                    chat,
                    title: "A thread".into(),
                    harness: "p".into(),
                    model: None,
                    folder: "/tmp".into(),
                    parent: None,
                    token: None,
                    merge: "{}".into(),
                    quiet_after_ms: None,
                    created_at: 1,
                    ask_before: pill_proto::wire::AskBefore::Nothing,
                    effort: None,
                    run_auth: None,
                })
                .unwrap();
            // The hub offers each a tool of the node's name too.
            store.set_tools(thread, &[ToolSpec { name: "board_read".into(), ..ToolSpec::default() }, ToolSpec { name: WAIT_ON_BACKGROUND.into(), ..ToolSpec::default() }]).unwrap();
        }
        let waits = |chat: &str| chat == chats[0];

        // The waking thread's call is the node's, for its own chat.
        let (row, answers, _) = answered_by(&store, &waking, WAIT_ON_BACKGROUND, &json!({}), waits).unwrap();
        assert_eq!((row.chat.as_str(), answers), (chats[0].as_str(), Answers::Node));
        let asked = Arc::new(Mutex::new(None));
        let seen = asked.clone();
        let said = wait_on_background(&row.chat, &json!({ "task_ids": ["b1"] }), move |method: &'static str, params: Value| {
            *seen.lock().unwrap() = Some((method, params));
            std::future::ready(Ok(json!({ "matched": ["b1"], "unmatched": [] })))
        })
        .await;
        assert!(said.is_ok(), "{said:?}");
        let (method, params) = asked.lock().unwrap().take().unwrap();
        assert_eq!(method, CALL_AWAIT_BACKGROUND);
        assert_eq!(params["chatId"], json!(chats[0]), "the calling thread's own chat, from the store");
        // Its other tools are still the hub's.
        assert_eq!(answered_by(&store, &waking, "board_read", &json!({}), waits).unwrap().1, Answers::Hub);

        // A thread whose agent does not wait may not call it, whatever the
        // hub offered: refused before the hub or the engine hears of it.
        let refused = answered_by(&store, &still, WAIT_ON_BACKGROUND, &json!({}), waits).unwrap_err();
        assert_eq!(refused, "this thread has no tool named wait_on_background");
        assert_eq!(answered_by(&store, &still, "board_read", &json!({}), waits).unwrap().1, Answers::Hub);
        assert_eq!(answered_by(&store, &still, "not_given", &json!({}), waits).unwrap_err(), "this thread has no tool named not_given");
        assert_eq!(answered_by(&store, &gone, WAIT_ON_BACKGROUND, &json!({}), |_| true).unwrap_err(), "this machine no longer has the thread");
        let _ = std::fs::remove_dir_all(dir);
    }

    fn thread_row(thread: &ThreadId) -> crate::store::ThreadRow {
        crate::store::ThreadRow {
            thread: thread.clone(),
            chat: uuid::Uuid::new_v4().to_string(),
            title: "A thread".into(),
            harness: "p".into(),
            model: None,
            folder: "/tmp".into(),
            parent: None,
            token: None,
            merge: "{}".into(),
            quiet_after_ms: None,
            created_at: 1,
            ask_before: pill_proto::wire::AskBefore::Nothing,
            effort: None,
            run_auth: None,
        }
    }

    /// MCP Surface Phase 2: a thread listed `tool_run` (the tiered surface)
    /// may call any tool by its own name, listed or not, and the hub, which
    /// alone knows what it is allowed, answers or refuses it; a thread listed
    /// every tool (the full surface), or none, calls only those it was given.
    /// `wait_on_background` stays the node's either way.
    #[test]
    fn a_tiered_thread_calls_an_unlisted_tool_through_the_hub_and_a_full_one_never() {
        let dir = std::env::temp_dir().join(format!("pill-node-tools-{}", uuid::Uuid::new_v4()));
        let store = Store::open(&dir.join("node.sqlite3")).unwrap();
        let mut ids = pill_proto::IdGen::new();
        let (tiered, full, empty): (ThreadId, ThreadId, ThreadId) = (ids.id(1), ids.id(2), ids.id(3));
        for thread in [&tiered, &full, &empty] {
            store.add_thread(&thread_row(thread)).unwrap();
        }
        let tool = |name: &str| ToolSpec { name: name.into(), ..ToolSpec::default() };
        store.set_tools(&tiered, &[tool("tool_find"), tool(TOOL_RUN), tool("item_claim")]).unwrap();
        store.set_tools(&full, &[tool("item_claim"), tool("wiki_history")]).unwrap();
        let never = |_: &str| false;

        // Tiered: listed or not, the hub's to answer.
        for name in ["item_claim", "tool_find", TOOL_RUN, "wiki_history", "thread_create", "no_such_tool"] {
            assert_eq!(answered_by(&store, &tiered, name, &json!({}), never).unwrap().1, Answers::Hub, "{name}");
        }
        // Never an empty name, and never the node's own where it may not wait.
        // It is told what a call needs, whatever its arguments: as `tool_run`
        // with no `name` is, or never of `tool_run` where that is not listed.
        let needs = "`tool_run` needs `name`, the tool's name (`tool_find` finds it), and its `args`: {\"name\": \"<tool>\", \"args\": {...}}";
        for (thread, needs) in [(&tiered, needs), (&full, UNNAMED), (&empty, UNNAMED)] {
            for name in ["", "   ", "\t\n"] {
                for arguments in [json!({}), json!({ "query": "x" })] {
                    assert_eq!(answered_by(&store, thread, name, &arguments, never).unwrap_err(), needs, "{name:?}");
                }
            }
        }
        assert_eq!(answered_by(&store, &tiered, WAIT_ON_BACKGROUND, &json!({}), never).unwrap_err(), "this thread has no tool named wait_on_background");
        assert_eq!(answered_by(&store, &tiered, WAIT_ON_BACKGROUND, &json!({}), |_| true).unwrap().1, Answers::Node);

        // Full: only what it was given.
        assert_eq!(answered_by(&store, &full, "wiki_history", &json!({}), never).unwrap().1, Answers::Hub);
        assert_eq!(answered_by(&store, &full, "thread_create", &json!({}), never).unwrap_err(), "this thread has no tool named thread_create");
        assert_eq!(answered_by(&store, &full, TOOL_RUN, &json!({}), never).unwrap_err(), "this thread has no tool named tool_run");
        // No list at all: nothing.
        assert_eq!(answered_by(&store, &empty, "item_claim", &json!({}), never).unwrap_err(), "this thread has no tool named item_claim");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A `tool_run` call is waited for, sent again and said to be late as
    /// the call of the tool it runs: a long poll's `wait`, Memory's answer
    /// and a blocking peer question keep their times through it.
    #[test]
    fn a_tool_run_call_waits_and_is_sent_again_as_the_tool_it_runs() {
        let settings = Duration::from_millis(DEFAULT_WAIT_MS);
        let secs = Duration::from_secs;
        let run = |name: &str, args: Value| json!({ "name": name, "args": args });
        let read = |tool: &str, arguments: Value| {
            let run = runs(tool, &arguments);
            (run.tool.into_owned(), run.arguments.into_owned())
        };
        assert_eq!(read(TOOL_RUN, run("board_read", json!({ "wait": 5 }))), ("board_read".into(), json!({ "wait": 5 })));
        assert_eq!(read("board_read", json!({ "wait": 5 })), ("board_read".into(), json!({ "wait": 5 })));
        assert_eq!(read(TOOL_RUN, json!({ "args": {} })).0, TOOL_RUN, "no name: the call as it is");
        // Its tool named by `tool` (Hill-Climb Wave 11B): `name` first.
        assert_eq!(read(TOOL_RUN, json!({ "tool": "board_read", "args": { "wait": 5 } })), ("board_read".into(), json!({ "wait": 5 })));
        assert_eq!(read(TOOL_RUN, json!({ "name": "board_read", "tool": "recall_ask" })).0, "board_read");
        assert_eq!(wait_for(TOOL_RUN, &json!({ "tool": "board_read", "args": { "wait": 120 } }), settings), secs(120) + LONG_POLL_GRACE);
        assert_eq!(wait_for(TOOL_RUN, &json!({ "name": " ", "tool": "recall_ask" }), settings), RECALL_ASK_WAIT);
        assert_eq!(call_kind(&[], TOOL_RUN, &json!({ "tool": "item_file", "args": {} })), call_kind(&[], TOOL_RUN, &run("item_file", json!({}))), "a late command is told as one");

        assert_eq!(wait_for(TOOL_RUN, &run("board_read", json!({ "wait": 120 })), settings), secs(120) + LONG_POLL_GRACE);
        assert_eq!(wait_for(TOOL_RUN, &run("board_task_claim", json!({ "ready": "chores/", "wait": 600 })), settings), secs(600) + LONG_POLL_GRACE);
        assert_eq!(wait_for(TOOL_RUN, &run("recall_ask", json!({ "question": "q" })), settings), RECALL_ASK_WAIT);
        assert_eq!(wait_for(TOOL_RUN, &run("thread_ask_peer", json!({ "blocking": true, "wait": 120_000 })), settings), secs(120) + LONG_POLL_GRACE);
        assert_eq!(wait_for(TOOL_RUN, &run("thread_ask_peer", json!({ "wait": 120_000 })), settings), secs(120) + LONG_POLL_GRACE, "coerced through tool_run");
        assert_eq!(wait_for(TOOL_RUN, &run("thread_ask_peer", json!({ "blocking": null, "wait": 120_000 })), settings), secs(120) + LONG_POLL_GRACE, "coerced through tool_run");
        assert_eq!(wait_for(TOOL_RUN, &run(" thread_ask_peer ", json!({ "wait": 120_000 })), settings), secs(120) + LONG_POLL_GRACE, "coerced through tool_run with trimmed name");
        assert_eq!(wait_for(TOOL_RUN, &run("thread_ask_peer", json!({ "blocking": false, "wait": 120_000 })), settings), settings, "not blocking through tool_run");
        assert_eq!(wait_for(TOOL_RUN, &json!({ "name": "recall_ask" }), settings), RECALL_ASK_WAIT, "no args");
        assert_eq!(wait_for(TOOL_RUN, &run("wiki_read", json!({ "wait": 120 })), settings), settings);
        assert!(late("recall_ask", RECALL_ASK_WAIT, LinkPhase::Disconnected, 1, CallKind::Reads, Attempt::default()).contains("recall_search"));

        // B93: sent again, a long poll through `tool_run` asks only for the
        // `wait` its `args` have left; the rest stays as it was.
        let thread: ThreadId = pill_proto::IdGen::new().id(1);
        let frame = |arguments: Value| ToolCallFrame { call: "c1".into(), thread: thread.clone(), tool: TOOL_RUN.into(), arguments, at: 7 };
        let again = replayed(frame(run("board_read", json!({ "channel": "ops/", "wait": 120 }))), secs(45));
        assert_eq!(again, frame(run("board_read", json!({ "channel": "ops/", "wait": 75 }))));
        let again = replayed(frame(run("board_task_claim", json!({ "ready": "chores/", "wait": 60 }))), secs(61));
        assert_eq!(again.arguments["args"]["wait"], json!(0));
        assert!(again.arguments.get("wait").is_none(), "never a `wait` of tool_run's own");
        for arguments in [run("board_task_claim", json!({ "seq": 4, "wait": 60 })), run("recall_ask", json!({ "wait": 60 })), json!({ "name": "board_read" }), json!({ "args": { "wait": 60 } })] {
            assert_eq!(replayed(frame(arguments.clone()), secs(30)), frame(arguments.clone()), "{arguments}");
        }
    }

    /// A member reads what an agent did: a `tool_run` call's label is the
    /// tool it runs, by the hub's words for it when the thread is listed it,
    /// else by its name; any other call reads as before.
    #[test]
    fn a_tool_run_call_reads_as_the_tool_it_runs() {
        let listed = vec![
            ToolSpec { name: "item_claim".into(), label: Some("Claimed an item".into()), ..ToolSpec::default() },
            ToolSpec { name: TOOL_RUN.into(), label: Some("Ran a tool".into()), ..ToolSpec::default() },
        ];
        let call = |tool: &str, input: Value| json!({ "kind": "mcp", "server": SERVER, "tool": tool, "input": input });
        let through = call(TOOL_RUN, json!({ "name": "item_file", "args": { "title": "x" } }));
        assert_eq!(tool_of(&through).as_deref(), Some("item_file"));
        assert_eq!(label_for(&listed, tool_of(&through).unwrap().as_ref()), "item_file");
        let listed_through = call(TOOL_RUN, json!({ "name": "item_claim" }));
        assert_eq!(label_for(&listed, tool_of(&listed_through).unwrap().as_ref()), "Claimed an item");
        // No name to run, or no input: the call as it is.
        assert_eq!(tool_of(&call(TOOL_RUN, json!({ "args": {} }))).as_deref(), Some(TOOL_RUN));
        assert_eq!(tool_of(&json!({ "kind": "mcp", "server": SERVER, "tool": TOOL_RUN })).as_deref(), Some(TOOL_RUN));
        assert_eq!(tool_of(&call(TOOL_RUN, json!({ "name": "  " }))).as_deref(), Some(TOOL_RUN));
        assert_eq!(tool_of(&call("item_claim", json!({ "name": "item_file" }))).as_deref(), Some("item_claim"));
        // Another server's `tool_run` is not ours.
        assert_eq!(tool_of(&json!({ "kind": "mcp", "server": "other", "tool": TOOL_RUN, "input": { "name": "item_file" } })).as_deref(), None);
    }

    /// Wave 23D: the hub runs `args` given as the JSON text of an object as
    /// that object (`tools::unwrapped`), and the node reads them so too: it
    /// waits as long, and sends a long poll again in the canonical shape with
    /// the `wait` it has left. Any other text is refused by both.
    #[test]
    fn args_as_json_text_are_read_as_the_hub_reads_them() {
        let settings = Duration::from_millis(DEFAULT_WAIT_MS);
        let text = json!({ "name": "board_task_claim", "args": "{\"ready\":\"x/\",\"wait\":120}" });
        let run = runs(TOOL_RUN, &text);
        assert_eq!((run.tool.as_ref(), run.arguments.as_ref()), ("board_task_claim", &json!({ "ready": "x/", "wait": 120 })));
        assert_eq!(wait_for(TOOL_RUN, &text, settings), Duration::from_secs(120) + LONG_POLL_GRACE);
        let thread: ThreadId = pill_proto::IdGen::new().id(1);
        let frame = |arguments: Value| ToolCallFrame { call: "c1".into(), thread: thread.clone(), tool: TOOL_RUN.into(), arguments, at: 7 };
        let again = json!({ "name": "board_task_claim", "args": { "ready": "x/", "wait": 90 } });
        assert_eq!(replayed(frame(text), Duration::from_secs(30)), frame(again));
        // Refused by the hub at once: read as `tool_run` itself.
        let text = json!({ "name": "board_task_claim", "args": "[{\"ready\":\"x/\",\"wait\":120}]" });
        let run = runs(TOOL_RUN, &text);
        assert_eq!((run.tool.as_ref(), run.arguments.as_ref()), (TOOL_RUN, &text));
        assert!(matches!(run.shape, pill_proto::tool_run::Shape::Refused(_)));
        // Not a long poll the node waits on: the hub refuses it at once.
        assert_eq!(wait_for(TOOL_RUN, &text, settings), settings);
        assert_eq!(replayed(frame(text.clone()), Duration::from_secs(30)), frame(text));
    }

    /// Hill-Climb Wave 5A-Node: every `tool_run` shape the hub runs
    /// (`arguments` for `args`, prefixed or dotted names, `pill_call_tool`,
    /// `tool_run` of `tool_run` at most three deep, a call written into
    /// `name`) is waited for as the tool it runs, as long as the hub may
    /// take over it.
    #[test]
    fn every_tool_run_shape_the_hub_runs_is_waited_for_as_its_tool() {
        let settings = Duration::from_millis(DEFAULT_WAIT_MS);
        let secs = Duration::from_secs;
        let long = secs(120) + LONG_POLL_GRACE;
        for (tool, arguments, wanted) in [
            (TOOL_RUN, json!({ "name": "board_read", "arguments": { "wait": 120 } }), long),
            (TOOL_RUN, json!({ "name": "board_read", "input": { "wait": 120 } }), long),
            (TOOL_RUN, json!({ "name": "board_read", "args": null, "input": { "wait": 120 }, "arguments": { "wait": 0 } }), long),
            (TOOL_RUN, json!({ "name": "board_read", "args": { "wait": 0 }, "input": { "wait": 120 } }), settings),
            (TOOL_RUN, json!({ "name": "mcp__pill__board_read", "args": { "wait": 120 } }), long),
            (TOOL_RUN, json!({ "name": "pill.board.read", "args": { "wait": 120 } }), long),
            (TOOL_RUN, json!({ "name": "pill_board_read", "arguments": { "wait": 120 } }), long),
            (TOOL_RUN, json!({ "name": "board.read", "args": { "wait": 120 } }), long),
            ("pill_call_tool", json!({ "name": "board_read", "args": { "wait": 120 } }), long),
            ("mcp__pill__tool_run", json!({ "name": "board_read", "args": { "wait": 120 } }), long),
            ("call_tool", json!({ "name": "board_task_claim", "arguments": { "ready": "x/", "wait": 120 } }), long),
            (TOOL_RUN, json!({ "name": TOOL_RUN, "args": { "name": "board_read", "arguments": { "wait": 120 } } }), long),
            (TOOL_RUN, json!({ "name": "pill_call_tool", "arguments": { "name": TOOL_RUN, "args": { "name": "board_read", "args": { "wait": 120 } } } }), long),
            (TOOL_RUN, json!({ "name": "board_read\", \"args\": {\"wait\": 120}}" }), long),
            (TOOL_RUN, json!({ "name": "board_read','arguments':{'wait':120}}" }), long),
            (TOOL_RUN, json!({ "name": "thread_ask_peer", "arguments": { "wait": 120_000 } }), long),
            (TOOL_RUN, json!({ "name": "mcp__pill__thread_ask_peer", "arguments": { "blocking": true, "wait": 120_000 } }), long),
            (TOOL_RUN, json!({ "name": "recall.ask", "arguments": { "question": "q" } }), RECALL_ASK_WAIT),
            (TOOL_RUN, json!({ "name": TOOL_RUN, "args": { "name": "recall_ask" } }), RECALL_ASK_WAIT),
            (TOOL_RUN, json!({ "name": "pill.consult_model", "arguments": { "prompt": "p", "timeout_ms": 60_000 } }), secs(60) + LONG_POLL_GRACE),
            (TOOL_RUN, json!({ "name": "mcp__pill__channel_send", "arguments": { "text": "hi" } }), CHANNEL_SEND_WAIT),
            // Not waited on by the hub, in any shape.
            (TOOL_RUN, json!({ "name": "pill.consult_model", "arguments": { "prompt": "p", "blocking": false } }), settings),
            (TOOL_RUN, json!({ "name": "board_task_claim", "arguments": { "seq": 4, "wait": 120 } }), settings),
            (TOOL_RUN, json!({ "name": "board_read", "arguments": { "wait": 0 } }), settings),
            // Its arguments as the JSON text of an object.
            (TOOL_RUN, json!({ "name": "board_read", "arguments": "{\"wait\": 120}" }), long),
            // Refused by the hub at once: four deep, `args` as other text, no name.
            (TOOL_RUN, json!({ "name": TOOL_RUN, "args": { "name": TOOL_RUN, "args": { "name": TOOL_RUN, "args": { "name": "board_read", "args": { "wait": 120 } } } } }), settings),
            (TOOL_RUN, json!({ "name": "board_read", "arguments": "{\"wait\": 120} and on" }), settings),
            (TOOL_RUN, json!({ "arguments": { "wait": 120 } }), settings),
            (TOOL_RUN, json!({ "name": "no_such_tool\", \"args\": {\"wait\": 120}" }), settings),
        ] {
            assert_eq!(wait_for(tool, &arguments, settings), wanted, "{tool} {arguments}");
        }
        // Three deep is the most: the tool at the bottom of three is waited for.
        let three = json!({ "name": TOOL_RUN, "args": { "name": TOOL_RUN, "args": { "name": "board_read", "args": { "wait": 120 } } } });
        assert_eq!(wait_for(TOOL_RUN, &three, settings), long);
    }

    /// B93 in every shape: a long poll sent again asks only for the `wait`
    /// it has left, in the object its arguments sit in (`args`,
    /// `arguments`, a nested `tool_run`'s); one written into its `name` is
    /// sent again in the canonical shape. Nothing else is changed.
    #[test]
    fn every_tool_run_shape_of_a_long_poll_is_sent_again_with_the_wait_it_has_left() {
        let thread: ThreadId = pill_proto::IdGen::new().id(1);
        let frame = |tool: &str, arguments: Value| ToolCallFrame { call: "c1".into(), thread: thread.clone(), tool: tool.into(), arguments, at: 7 };
        let secs = Duration::from_secs;
        for (tool, sent, again) in [
            (TOOL_RUN, json!({ "name": "board_read", "arguments": { "channel": "ops/", "wait": 120 } }), json!({ "name": "board_read", "arguments": { "channel": "ops/", "wait": 75 } })),
            (TOOL_RUN, json!({ "name": "mcp__pill__board_read", "args": { "wait": 120 } }), json!({ "name": "mcp__pill__board_read", "args": { "wait": 75 } })),
            ("pill_call_tool", json!({ "name": "board_task_claim", "arguments": { "ready": "x/", "wait": 120 } }), json!({ "name": "board_task_claim", "arguments": { "ready": "x/", "wait": 75 } })),
            (
                TOOL_RUN,
                json!({ "name": TOOL_RUN, "args": { "name": "board_read", "arguments": { "wait": 120 } } }),
                json!({ "name": TOOL_RUN, "args": { "name": "board_read", "arguments": { "wait": 75 } } }),
            ),
            (
                "call_tool",
                json!({ "name": "pill_call_tool", "arguments": { "name": TOOL_RUN, "args": { "name": "board_read", "args": { "wait": 120 } } } }),
                json!({ "name": "pill_call_tool", "arguments": { "name": TOOL_RUN, "args": { "name": "board_read", "args": { "wait": 75 } } } }),
            ),
            // `args` win over `arguments`: only they are changed.
            (TOOL_RUN, json!({ "name": "board_read", "args": { "wait": 120 }, "arguments": { "wait": 120 } }), json!({ "name": "board_read", "args": { "wait": 75 }, "arguments": { "wait": 120 } })),
            // Written into `name`: the canonical shape.
            (TOOL_RUN, json!({ "name": "board_read\", \"args\": {\"channel\": \"ops/\", \"wait\": 120}}" }), json!({ "name": "board_read", "args": { "channel": "ops/", "wait": 75 } })),
            (TOOL_RUN, json!({ "name": TOOL_RUN, "args": { "name": "mcp__pill__board_read','arguments':{'wait':120}" } }), json!({ "name": "board_read", "args": { "wait": 75 } })),
            // Sent as JSON text, at either level: the canonical shape too.
            (TOOL_RUN, json!({ "name": "board_read", "arguments": "{\"channel\": \"ops/\", \"wait\": 120}" }), json!({ "name": "board_read", "args": { "channel": "ops/", "wait": 75 } })),
            (TOOL_RUN, json!({ "name": TOOL_RUN, "args": "{\"name\": \"board_read\", \"args\": {\"wait\": 120}}" }), json!({ "name": "board_read", "args": { "wait": 75 } })),
        ] {
            assert_eq!(replayed(frame(tool, sent.clone()), secs(45)), frame(tool, again), "{tool} {sent}");
            // Once its wait is gone, 0: the hub answers at once.
            let gone = replayed(frame(tool, sent.clone()), secs(200));
            let run = runs(&gone.tool, &gone.arguments);
            assert_eq!((run.tool.as_ref(), run.arguments.get("wait")), (runs(tool, &sent).tool.as_ref(), Some(&json!(0))), "{tool} {sent}");
            assert!(gone.arguments.get("wait").is_none(), "never a `wait` of tool_run's own: {sent}");
        }
        // Not a long poll, or refused by the hub: sent again as it was.
        for (tool, sent) in [
            (TOOL_RUN, json!({ "name": "board_task_claim", "arguments": { "seq": 4, "wait": 60 } })),
            (TOOL_RUN, json!({ "name": "recall_ask", "arguments": { "wait": 60 } })),
            (TOOL_RUN, json!({ "name": "board_read", "arguments": "[{\"wait\": 60}]" })),
            (TOOL_RUN, json!({ "name": TOOL_RUN, "args": { "name": TOOL_RUN, "args": { "name": TOOL_RUN, "args": { "name": "board_read", "args": { "wait": 60 } } } } })),
            (TOOL_RUN, json!({ "name": "no_such_tool\", \"args\": {\"wait\": 60}" })),
            ("board_read", json!({ "wait": 0 })),
        ] {
            assert_eq!(replayed(frame(tool, sent.clone()), secs(30)), frame(tool, sent.clone()), "{tool} {sent}");
        }
        // A direct long poll, as before.
        assert_eq!(replayed(frame("board_read", json!({ "wait": 120 })), secs(45)).arguments, json!({ "wait": 75 }));
    }

    /// A board read that waits, made through a View (`sidebar_page_call`), is
    /// waited for as the direct one is, and sent again asking only for the
    /// `wait` it has left, in the carried call's own `args`, directly and in
    /// every shape of `tool_run`. Any other call through a View is sent again
    /// as it was.
    #[test]
    fn a_long_poll_through_a_view_is_waited_for_and_sent_again_as_the_direct_one() {
        let thread: ThreadId = pill_proto::IdGen::new().id(1);
        let frame = |tool: &str, arguments: Value| ToolCallFrame { call: "c1".into(), thread: thread.clone(), tool: tool.into(), arguments, at: 7 };
        let secs = Duration::from_secs;
        let settings = Duration::from_millis(DEFAULT_WAIT_MS);
        const VIEW: &str = "sidebar_page_call";
        let call = |said: &str, wait: Value| json!({ "page": "spg_1", "tool": said, "args": { "channel": "ops/", "wait": wait }, "call": "k" });
        for said in ["board.read", "board_read"] {
            let (sent, again, gone) = (call(said, json!(120)), call(said, json!(75)), call(said, json!(0)));
            assert_eq!(wait_for(VIEW, &sent, settings), secs(150), "{said}");
            assert_eq!(wait_for(VIEW, &sent, secs(900)), secs(900), "{said}: a longer setting still wins");
            assert_eq!(wait_for(VIEW, &call(said, json!(86_400)), settings), secs(u64::from(READ_WAIT_MOST)) + LONG_POLL_GRACE, "{said}: clamped as the hub clamps it");
            assert_eq!(replayed(frame(VIEW, sent.clone()), secs(45)), frame(VIEW, again.clone()), "{said}");
            assert_eq!(replayed(frame(VIEW, sent.clone()), secs(200)), frame(VIEW, gone), "{said}: its wait gone");
            for (run, rerun) in [
                (json!({ "name": VIEW, "args": sent }), json!({ "name": VIEW, "args": again })),
                (json!({ "name": VIEW, "arguments": sent }), json!({ "name": VIEW, "arguments": again })),
                (json!({ "name": TOOL_RUN, "args": { "name": VIEW, "args": sent } }), json!({ "name": TOOL_RUN, "args": { "name": VIEW, "args": again } })),
                // In no object of the call: the canonical shape.
                (json!({ "name": VIEW, "args": sent.to_string() }), json!({ "name": VIEW, "args": again })),
            ] {
                assert_eq!(wait_for(TOOL_RUN, &run, settings), secs(150), "{run}");
                assert_eq!(replayed(frame(TOOL_RUN, run.clone()), secs(45)), frame(TOOL_RUN, rerun), "{run}");
            }
        }
        for sent in [
            call("board_read", json!(0)),
            call("board_read", json!(null)),
            // Refused a View by the hub at once, or no long poll.
            call("board_task_claim", json!(120)),
            call("board_search", json!(120)),
            // A `wait` of the View's call itself is none of the read's.
            json!({ "page": "spg_1", "tool": "board_read", "args": {}, "wait": 120 }),
            json!({ "page": "spg_1", "tool": "board_read", "wait": 120 }),
        ] {
            assert_eq!(wait_for(VIEW, &sent, settings), settings, "{sent}");
            assert_eq!(replayed(frame(VIEW, sent.clone()), secs(30)), frame(VIEW, sent.clone()), "{sent}");
        }
        // `args` as text, which the hub refuses, and a file read: as they were.
        for sent in [
            json!({ "page": "spg_1", "tool": "board_read", "args": "{\"wait\": 120}" }),
            json!({ "page": "spg_1", "tool": "thread.send", "args": { "thread": "thr_1", "text": "See [[pill:file::/w/a.png]]", "wait": 120 } }),
        ] {
            assert_eq!(replayed(frame(VIEW, sent.clone()), secs(30)), frame(VIEW, sent.clone()), "{sent}");
        }
    }

    /// What a late answer is told of a call in any `tool_run` shape: what
    /// the tool it runs does (a nested command is a command), and whether
    /// it gave a key where the hub reads it (in the arguments it runs with).
    #[test]
    fn every_tool_run_shape_is_told_late_as_the_tool_it_runs() {
        let listed = [ToolSpec { name: TOOL_RUN.into(), ..ToolSpec::default() }, ToolSpec { name: "board_read".into(), reads: true, ..ToolSpec::default() }];
        let kind = |name: &str, args: Value| call_kind(&listed, name, &args);
        for (name, args, wanted) in [
            (TOOL_RUN, json!({ "name": TOOL_RUN, "args": { "name": "item_file", "args": { "title": "x" } } }), CallKind::Command),
            ("pill_call_tool", json!({ "name": "pill_call_tool", "arguments": { "name": "mcp__pill__tool_run", "args": { "name": "board_post", "args": {} } } }), CallKind::Command),
            (TOOL_RUN, json!({ "name": TOOL_RUN, "args": { "name": "consult_model", "args": {} } }), CallKind::MayRun),
            (TOOL_RUN, json!({ "name": TOOL_RUN, "args": { "name": "board_read" } }), CallKind::Reads),
            (TOOL_RUN, json!({ "name": "mcp__pill__item_file", "arguments": { "title": "x" } }), CallKind::Command),
            (TOOL_RUN, json!({ "name": "item.file", "args": { "title": "x" } }), CallKind::Command),
            (TOOL_RUN, json!({ "name": "item_file\", \"args\": {\"title\": \"x\"}" }), CallKind::Command),
            (TOOL_RUN, json!({ "name": "pill.consult_model", "arguments": { "prompt": "p" } }), CallKind::MayRun),
            (TOOL_RUN, json!({ "name": "pill_search_tools", "arguments": { "query": "q" } }), CallKind::Reads),
            ("call_tool", json!({ "name": "wiki_read", "arguments": { "slug": "s" } }), CallKind::Reads),
            (TOOL_RUN, json!({ "name": "item_file", "arguments": "{\"title\": \"x\"}" }), CallKind::Command),
            // Refused by the hub at once: nothing was done.
            (TOOL_RUN, json!({ "name": TOOL_RUN, "args": { "name": TOOL_RUN, "args": { "name": TOOL_RUN, "args": { "name": "item_file" } } } }), CallKind::Reads),
            (TOOL_RUN, json!({ "name": "item_file", "arguments": "{\"title\": \"x\"" }), CallKind::Reads),
        ] {
            assert_eq!(kind(name, args.clone()), wanted, "{name} {args}");
        }

        let thread: ThreadId = pill_proto::IdGen::new().id(1);
        let frame = |tool: &str, arguments: Value| ToolCallFrame { call: "c".into(), thread: thread.clone(), tool: tool.into(), arguments, at: 1 };
        let keyed = |tool: &str, arguments: Value| Attempt::of(&frame(tool, arguments), true);
        let through = |keyed: bool| Attempt { transmitted: true, keyed, via_tool_run: true, ..Attempt::default() };
        assert_eq!(keyed(TOOL_RUN, json!({ "name": "item_file", "arguments": { "idempotency_key": "k" } })), through(true));
        assert_eq!(keyed("pill_call_tool", json!({ "name": "item_file", "args": { "idempotency_key": "k" } })), through(true));
        assert_eq!(keyed(TOOL_RUN, json!({ "name": TOOL_RUN, "args": { "name": "item_file", "arguments": { "idempotency_key": "k" } } })), through(true));
        assert_eq!(keyed(TOOL_RUN, json!({ "name": "item_file\", \"args\": {\"idempotency_key\": \"k\"}" })), through(true));
        assert_eq!(keyed(TOOL_RUN, json!({ "name": "item_file", "args": "{\"idempotency_key\": \"k\"}" })), through(true));
        assert_eq!(keyed(TOOL_RUN, json!({ "name": "mcp__pill__item_file", "arguments": { "idempotency_key": " " } })), through(false));
        // A key beside `tool_run`'s own name is not the tool's: the hub never reads it.
        assert_eq!(keyed(TOOL_RUN, json!({ "name": "item_file", "idempotency_key": "k", "args": {} })), through(false));
        // Refused by the hub (it runs nothing), or `tool_find` called
        // directly by a harness's name for it: neither runs a tool through
        // `tool_run`. (`tool_find` named inside `tool_run` is through it.)
        assert_eq!(keyed(TOOL_RUN, json!({ "name": "item_file", "arguments": [1] })), Attempt { transmitted: true, ..Attempt::default() });
        assert_eq!(keyed("pill_search_tools", json!({ "query": "q" })), Attempt { transmitted: true, ..Attempt::default() });
        assert_eq!(keyed(TOOL_RUN, json!({ "name": "pill_search_tools", "args": { "query": "q" } })), through(false));
        // Labels name the tool the call runs, in any shape.
        let call = |tool: &str, input: Value| json!({ "kind": "mcp", "server": SERVER, "tool": tool, "input": input });
        assert_eq!(tool_of(&call(TOOL_RUN, json!({ "name": "mcp__pill__item_file", "arguments": {} }))).as_deref(), Some("item_file"));
        assert_eq!(tool_of(&call("pill_call_tool", json!({ "name": TOOL_RUN, "args": { "name": "board.post" } }))).as_deref(), Some("board_post"));
    }

    fn thread_in(store: &Store, thread: &ThreadId) {
        store
            .add_thread(&crate::store::ThreadRow {
                thread: thread.clone(),
                chat: uuid::Uuid::new_v4().to_string(),
                title: "A thread".into(),
                harness: "claude-code".into(),
                model: None,
                folder: "/tmp".into(),
                parent: None,
                token: None,
                merge: "{}".into(),
                quiet_after_ms: None,
                created_at: 1,
                ask_before: pill_proto::wire::AskBefore::Nothing,
                effort: None,
                run_auth: None,
            })
            .unwrap();
    }

    fn offered(names: &[&str]) -> Vec<ToolSpec> {
        names
            .iter()
            .map(|name| ToolSpec { name: (*name).into(), description: format!("{name}, as the hub words it"), input: json!({ "type": "object", "properties": { "a": { "type": "string" } } }), ..ToolSpec::default() })
            .collect()
    }

    fn names(tools: &[Value]) -> Vec<&str> {
        tools.iter().map(|tool| tool["name"].as_str().unwrap()).collect()
    }

    /// A tool the hub drops from a thread's list (as `thread_allow_paths`
    /// was dropped from a worker's) is still listed to the session its
    /// harness resumes, as a retired stub, so Claude Code never reads the
    /// whole `pill` server as disconnected; a call of it is answered here
    /// with a clean, structured error. A thread new to the node, and the
    /// same thread once its harness starts a session afresh, are listed the
    /// hub's list alone. What was listed outlasts a restart of the node.
    #[test]
    fn a_tool_the_hub_drops_stays_listed_retired_to_a_resumed_session_and_a_fresh_one_gets_the_clean_list() {
        let dir = std::env::temp_dir().join(format!("pill-node-tools-{}", uuid::Uuid::new_v4()));
        let path = dir.join("node.sqlite3");
        let store = Store::open(&path).unwrap();
        let mut ids = pill_proto::IdGen::new();
        let (resumed, fresh): (ThreadId, ThreadId) = (ids.id(1), ids.id(2));
        thread_in(&store, &resumed);
        thread_in(&store, &fresh);
        let no_wait = |_: &str| false;

        store.set_tools(&resumed, &offered(&["board_read", "item_close", "thread_allow_paths"])).unwrap();
        assert_eq!(names(&listed_for(&store, &resumed, false)), ["board_read", "item_close", "thread_allow_paths"]);

        // The hub's latest list drops one; the node restarts in between.
        store.set_tools(&resumed, &offered(&["board_read", "item_close"])).unwrap();
        drop(store);
        let store = Store::open(&path).unwrap();
        let listed = listed_for(&store, &resumed, false);
        assert_eq!(names(&listed), ["board_read", "item_close", "thread_allow_paths"], "no name the session was listed goes missing");
        assert_eq!(listed[0]["description"], "board_read, as the hub words it", "a tool still offered is listed as the hub words it");
        let stub = &listed[2];
        assert_eq!(stub["description"], RETIRED_DESCRIPTION);
        assert_eq!(stub["inputSchema"], json!({ "type": "object" }), "a stub takes any input and asks for none");
        assert_eq!(stub["annotations"]["readOnlyHint"], true);
        // Listed again, it is the same list: nothing piles up.
        assert_eq!(listed_for(&store, &resumed, false), listed);

        // A call of the retired tool is answered here, never by the hub.
        let (_, answers, _) = answered_by(&store, &resumed, "thread_allow_paths", &json!({}), no_wait).unwrap();
        assert_eq!(answers, Answers::Retired);
        let said: Value = serde_json::from_str(&retired_error("thread_allow_paths")).unwrap();
        assert_eq!(said["error"], "tool_retired");
        assert_eq!(said["tool"], "thread_allow_paths");
        assert!(said["message"].as_str().unwrap().contains("every other tool it lists still works"), "{said}");
        // The tools still offered are the hub's; a name never listed is no tool.
        assert_eq!(answered_by(&store, &resumed, "item_close", &json!({}), no_wait).unwrap().1, Answers::Hub);
        assert_eq!(answered_by(&store, &resumed, "never_listed", &json!({}), no_wait).unwrap_err(), "this thread has no tool named never_listed");

        // Offered again, it is the hub's tool again, listed once.
        store.set_tools(&resumed, &offered(&["board_read", "item_close", "thread_allow_paths"])).unwrap();
        let back = listed_for(&store, &resumed, false);
        assert_eq!(names(&back), ["board_read", "item_close", "thread_allow_paths"]);
        assert_eq!(back[2]["description"], "thread_allow_paths, as the hub words it");
        assert_eq!(answered_by(&store, &resumed, "thread_allow_paths", &json!({}), no_wait).unwrap().1, Answers::Hub);
        store.set_tools(&resumed, &offered(&["board_read", "item_close"])).unwrap();

        // A thread new to the node is listed the hub's latest list alone.
        store.set_tools(&fresh, &offered(&["board_read", "item_close"])).unwrap();
        assert_eq!(names(&listed_for(&store, &fresh, false)), ["board_read", "item_close"]);
        assert_eq!(answered_by(&store, &fresh, "thread_allow_paths", &json!({}), no_wait).unwrap_err(), "this thread has no tool named thread_allow_paths");

        // Its harness starting a session afresh, the resumed thread is too.
        store.forget_listed(&resumed).unwrap();
        assert_eq!(names(&listed_for(&store, &resumed, false)), ["board_read", "item_close"]);
        assert_eq!(answered_by(&store, &resumed, "thread_allow_paths", &json!({}), no_wait).unwrap_err(), "this thread has no tool named thread_allow_paths");
        // One thread's names are never another's.
        assert!(store.listed(&fresh).unwrap().iter().map(String::as_str).eq(["board_read", "item_close"]));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// MCP Surface Phase 4 (N4), full to tiered: a session resumed after
    /// its thread moved to the tiered surface keeps every name it was
    /// listed (the tools no longer listed as unlisted stubs that say to run
    /// them with `tool_run` if they may still be called, never as retired,
    /// never claiming they are still offered, and claiming no
    /// `readOnlyHint`: they may change the record), and a call of one of
    /// them is still the hub's to answer or refuse: the thread may call
    /// every tool it is allowed by name. A session started afresh is
    /// listed the tiered list alone, and still reaches them.
    #[test]
    fn full_to_tiered_a_resumed_session_still_reaches_the_tools_no_longer_listed_and_a_fresh_one_has_no_stubs() {
        let dir = std::env::temp_dir().join(format!("pill-node-tools-{}", uuid::Uuid::new_v4()));
        let store = Store::open(&dir.join("node.sqlite3")).unwrap();
        let thread: ThreadId = pill_proto::IdGen::new().id(1);
        thread_in(&store, &thread);
        let no_wait = |_: &str| false;
        // The full surface: every tool it is allowed, wiki_history among them.
        store.set_tools(&thread, &offered(&["board_read", "item_close", "thread_register", "wiki_history"])).unwrap();
        assert_eq!(names(&listed_for(&store, &thread, false)), ["board_read", "item_close", "thread_register", "wiki_history"]);
        // The hub moves the thread to the tiered surface.
        store.set_tools(&thread, &offered(&[TOOL_FIND, TOOL_RUN, "board_read", "item_close"])).unwrap();
        let listed = listed_for(&store, &thread, false);
        let mut got = names(&listed);
        got.sort_unstable();
        assert_eq!(got, ["board_read", "item_close", "thread_register", TOOL_FIND, TOOL_RUN, "wiki_history"], "no name the session was listed goes missing");
        let stubs: Vec<&Value> = listed.iter().filter(|tool| ["thread_register", "wiki_history"].contains(&tool["name"].as_str().unwrap())).collect();
        assert_eq!(stubs.len(), 2);
        for stub in stubs {
            assert_eq!(stub["description"], UNLISTED_DESCRIPTION, "{stub}");
            let said = stub["description"].as_str().unwrap();
            assert!(said.contains(TOOL_RUN) && said.contains(TOOL_FIND), "{stub}");
            assert!(!said.contains("still offered"), "the node cannot tell a tool moved off the list from one the hub dropped: {stub}");
            assert_eq!(stub["inputSchema"], json!({ "type": "object" }), "{stub}");
            assert!(stub.get("annotations").is_none(), "a call goes to the hub, where the tool may change the record: {stub}");
        }
        assert!(!listed.iter().any(|tool| tool["description"] == RETIRED_DESCRIPTION), "nothing is retired");
        // Listed again, it is the same list: nothing piles up.
        assert_eq!(listed_for(&store, &thread, false), listed);
        // Called by name, a stubbed tool is the hub's: never `Retired`.
        for name in ["thread_register", "wiki_history", TOOL_FIND, TOOL_RUN, "board_read"] {
            assert_eq!(answered_by(&store, &thread, name, &json!({}), no_wait).unwrap().1, Answers::Hub, "{name}");
        }
        // A session started afresh: the tiered list alone, the rest still reached.
        store.forget_listed(&thread).unwrap();
        assert_eq!(names(&listed_for(&store, &thread, false)), [TOOL_FIND, TOOL_RUN, "board_read", "item_close"]);
        assert_eq!(answered_by(&store, &thread, "wiki_history", &json!({}), no_wait).unwrap().1, Answers::Hub);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// MCP Surface Phase 4 (N4), tiered to full: a session resumed after its
    /// thread moved back to the full surface keeps `tool_find` and
    /// `tool_run` as retired stubs, and a stale call of either is answered
    /// here with the retired error, never sent to the hub. A session
    /// started afresh is listed the full list alone: no stub, and neither
    /// name is a tool.
    #[test]
    fn tiered_to_full_a_resumed_sessions_tool_find_and_tool_run_are_retired_and_a_fresh_one_has_no_stubs() {
        let dir = std::env::temp_dir().join(format!("pill-node-tools-{}", uuid::Uuid::new_v4()));
        let store = Store::open(&dir.join("node.sqlite3")).unwrap();
        let thread: ThreadId = pill_proto::IdGen::new().id(1);
        thread_in(&store, &thread);
        let no_wait = |_: &str| false;
        store.set_tools(&thread, &offered(&[TOOL_FIND, TOOL_RUN, "board_read", "item_close"])).unwrap();
        assert_eq!(names(&listed_for(&store, &thread, false)), [TOOL_FIND, TOOL_RUN, "board_read", "item_close"]);
        // A tiered thread reaches an unlisted tool through the hub.
        assert_eq!(answered_by(&store, &thread, "wiki_history", &json!({}), no_wait).unwrap().1, Answers::Hub);
        // The hub moves the thread to the full surface.
        store.set_tools(&thread, &offered(&["board_read", "item_close", "thread_register", "wiki_history"])).unwrap();
        let listed = listed_for(&store, &thread, false);
        assert_eq!(names(&listed), ["board_read", "item_close", "thread_register", "wiki_history", TOOL_FIND, TOOL_RUN]);
        assert_eq!(listed[4]["description"], RETIRED_DESCRIPTION);
        assert_eq!(listed[5]["description"], RETIRED_DESCRIPTION);
        for name in [TOOL_FIND, TOOL_RUN] {
            assert_eq!(answered_by(&store, &thread, name, &json!({}), no_wait).unwrap().1, Answers::Retired, "{name}");
            let said: Value = serde_json::from_str(&retired_error(name)).unwrap();
            assert_eq!(said["error"], "tool_retired");
        }
        // Listed whole now: every tool is the hub's by name, nothing else is.
        assert_eq!(answered_by(&store, &thread, "wiki_history", &json!({}), no_wait).unwrap().1, Answers::Hub);
        assert_eq!(answered_by(&store, &thread, "never_listed", &json!({}), no_wait).unwrap_err(), "this thread has no tool named never_listed");
        // A session started afresh: the full list alone.
        store.forget_listed(&thread).unwrap();
        assert_eq!(names(&listed_for(&store, &thread, false)), ["board_read", "item_close", "thread_register", "wiki_history"]);
        for name in [TOOL_FIND, TOOL_RUN] {
            assert_eq!(answered_by(&store, &thread, name, &json!({}), no_wait).unwrap_err(), format!("this thread has no tool named {name}"));
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The node's own `wait_on_background` is kept like the hub's tools: a
    /// session it was listed to keeps the name, retired, if its thread's
    /// agent no longer waits, and a call of it is the retired answer.
    #[test]
    fn the_nodes_own_tool_is_kept_listed_like_the_hubs() {
        let dir = std::env::temp_dir().join(format!("pill-node-tools-{}", uuid::Uuid::new_v4()));
        let store = Store::open(&dir.join("node.sqlite3")).unwrap();
        let thread: ThreadId = pill_proto::IdGen::new().id(1);
        thread_in(&store, &thread);
        store.set_tools(&thread, &offered(&["board_read"])).unwrap();
        assert_eq!(names(&listed_for(&store, &thread, true)), ["board_read", WAIT_ON_BACKGROUND]);
        let listed = listed_for(&store, &thread, false);
        assert_eq!(names(&listed), ["board_read", WAIT_ON_BACKGROUND]);
        assert_eq!(listed[1]["description"], RETIRED_DESCRIPTION);
        assert_eq!(answered_by(&store, &thread, WAIT_ON_BACKGROUND, &json!({}), |_| false).unwrap().1, Answers::Retired);
        assert_eq!(answered_by(&store, &thread, WAIT_ON_BACKGROUND, &json!({}), |_| true).unwrap().1, Answers::Node);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// On the tiered surface too, the node's own `wait_on_background`, once
    /// its thread's agent no longer waits, is retired, not unlisted: the
    /// hub never answers it, `tool_run` cannot reach it, and a call of it
    /// is the retired answer. A hub tool moved off the same list beside it
    /// is unlisted, still the hub's.
    #[test]
    fn on_the_tiered_surface_wait_on_background_no_longer_waited_is_retired_not_unlisted() {
        let dir = std::env::temp_dir().join(format!("pill-node-tools-{}", uuid::Uuid::new_v4()));
        let store = Store::open(&dir.join("node.sqlite3")).unwrap();
        let thread: ThreadId = pill_proto::IdGen::new().id(1);
        thread_in(&store, &thread);
        store.set_tools(&thread, &offered(&[TOOL_FIND, TOOL_RUN, "board_read", "item_close"])).unwrap();
        assert_eq!(names(&listed_for(&store, &thread, true)), [TOOL_FIND, TOOL_RUN, "board_read", "item_close", WAIT_ON_BACKGROUND]);
        // The agent no longer waits, and the hub moves item_close off the list.
        store.set_tools(&thread, &offered(&[TOOL_FIND, TOOL_RUN, "board_read"])).unwrap();
        let listed = listed_for(&store, &thread, false);
        assert_eq!(names(&listed), [TOOL_FIND, TOOL_RUN, "board_read", "item_close", WAIT_ON_BACKGROUND]);
        assert_eq!(listed[3]["description"], UNLISTED_DESCRIPTION);
        assert!(listed[3].get("annotations").is_none(), "{}", listed[3]);
        assert_eq!(listed[4]["description"], RETIRED_DESCRIPTION);
        assert_eq!(listed[4]["annotations"]["readOnlyHint"], true, "a retired stub does nothing");
        assert_eq!(answered_by(&store, &thread, WAIT_ON_BACKGROUND, &json!({}), |_| false).unwrap().1, Answers::Retired);
        assert_eq!(answered_by(&store, &thread, "item_close", &json!({}), |_| false).unwrap().1, Answers::Hub);
        // Listed again, it is the same list: nothing piles up.
        assert_eq!(listed_for(&store, &thread, false), listed);
        // Waiting again, it is the node's tool again, listed as such.
        let back = listed_for(&store, &thread, true);
        assert_eq!(names(&back), [TOOL_FIND, TOOL_RUN, "board_read", WAIT_ON_BACKGROUND, "item_close"]);
        assert_eq!(back[3]["description"], WAIT_ON_BACKGROUND_DESCRIPTION);
        assert_eq!(back[4]["description"], UNLISTED_DESCRIPTION);
        assert_eq!(answered_by(&store, &thread, WAIT_ON_BACKGROUND, &json!({}), |_| true).unwrap().1, Answers::Node);
        let _ = std::fs::remove_dir_all(dir);
    }
}
