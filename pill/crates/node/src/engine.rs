//! The thread engine, and the only module that knows it.
//!
//! Every call the node makes into the engine goes through here. The engine's
//! Rust API changes from week to week and carries no promise; the JSON its
//! local protocol speaks only ever gains fields. So this module hands the
//! rest of the node JSON values in the protocol's own shapes and keeps every
//! engine type to itself. A merge of upstream can break this file and nothing
//! else.
//!
//! What it does that the engine's local protocol cannot:
//!
//! - reads a thread's run journal, which is ordered and complete but has no
//!   call in the protocol;
//! - adds environment and tool servers to every run through the engine's run
//!   hook;
//! - serves the engine's local socket itself, so it can look at what one
//!   thread's agent sends another, and hold a run one thread's agent starts
//!   in another until the hub has allowed it (see [`Door`]).

use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use pill_proto::transcript::ActionCategory;
use pill_proto::wire::AskBefore;
use serde_json::{Value, json};
use tokio::sync::broadcast;

use zeron_engine::registry::RunEnvironment;
use zeron_rpc::{RpcError, RpcReply, RpcService, methods};

/// The loopback port the engine listens on when none is asked for.
pub const DEFAULT_PORT: u16 = 27811;

/// How the engine is started.
pub struct Options {
    /// The engine's own folder. Nothing else is written outside it.
    pub data_dir: PathBuf,
    /// The loopback port agents' tool bridges dial: this one or none (0 has
    /// the system pick). Without one, [`DEFAULT_PORT`], or one the system
    /// picks where that is taken.
    pub port: Option<u16>,
    /// Where the engine looks for newer versions of itself. It is never told
    /// to install one; this only decides who is asked.
    pub feed: String,
    /// Chats of system jobs an earlier run of the node left ([`crate::ask::leftover_chats`]):
    /// their journals and marks are removed before the engine is put
    /// together, so it never finds one of their turns to bring back.
    pub forget: Vec<String>,
}

/// What the node adds to a run just before the engine starts the harness.
#[derive(Default)]
pub struct RunExtras {
    pub env: BTreeMap<String, String>,
    pub tool_servers: Vec<ToolServer>,
    /// The model to name in the run itself, when the harness's settings ask
    /// for that.
    pub model: Option<String>,
    /// The effort the run asks of its model: the thread's turn's
    /// (`StartTurn::effort`, [`reasoning_of`]). None leaves the request's.
    pub reasoning: Option<zeron_proto::ReasoningLevel>,
    /// A system job's run ([`crate::ask`]): no tool server of any kind,
    /// plugins' and the node's own included (so no `wait_on_background`
    /// either, [`Engine::waits_on_background`]).
    pub no_tools: bool,
    /// A system job's instructions: the run goes bare
    /// (`RunRequest::bare_system_prompt`), these its system prompt, with no
    /// tools, MCP servers, skills or session kept, in every harness.
    pub bare_system_prompt: Option<String>,
    /// MCP servers the thread's run would have been given but is not, by
    /// name (spec #35512: the hub that reaches them is not reached now).
    /// Told to the engine ([`zeron_engine::registry::PreparedRun`]) so the
    /// chat hears of it and the run's process is not kept warm without them.
    pub omitted_tool_servers: Vec<String>,
    /// The run's [`RunHook::run_fingerprint`], by the very settings `env`
    /// was made of: read a moment later, it may be of others already (the
    /// gateway moved meanwhile), and the run's process would be kept with
    /// the old. Told to the engine beside `omitted_tool_servers`.
    pub run_fingerprint: Option<String>,
}

/// The engine's reasoning level for an effort the hub names, as named:
/// every level the engine has (`minimal` through `max`, `ultra`, `persistent`,
/// `ultracode`, `ultrathink`), `none` being its least (`minimal`). None for
/// no effort, or one the engine has no level of: the model's own then.
pub fn reasoning_of(effort: Option<&str>) -> Option<zeron_proto::ReasoningLevel> {
    use zeron_proto::ReasoningLevel;
    match effort?.trim().to_ascii_lowercase().as_str() {
        "none" | "minimal" => Some(ReasoningLevel::Minimal),
        "low" => Some(ReasoningLevel::Low),
        "medium" => Some(ReasoningLevel::Medium),
        "high" => Some(ReasoningLevel::High),
        "xhigh" => Some(ReasoningLevel::XHigh),
        "max" => Some(ReasoningLevel::Max),
        "ultra" => Some(ReasoningLevel::Ultra),
        "persistent" => Some(ReasoningLevel::Persistent),
        "ultracode" => Some(ReasoningLevel::Ultracode),
        "ultrathink" => Some(ReasoningLevel::Ultrathink),
        _ => None,
    }
}

/// A tool server the node carries: a command to start, or (with a `url`)
/// one reached over Streamable HTTP with `headers` on every request, as the
/// node's own `pill` and `pill_cua` are to a harness that speaks it
/// ([`crate::node::speaks_http_mcp`], [`crate::tools::Tools::http_server_for`]):
/// no helper process at all.
///
/// Only the node itself makes one with a `url`: its own, and for Claude
/// Code one of its settings' for every thread at an address
/// ([`crate::harness_tools::every_threads_servers`]). One named for a project
/// never has any, whatever the harness: it is the relay's command
/// ([`crate::harness_tools::project_tool_servers`]). What it reads from
/// `tool-servers.json` is a command, as it always was (`command` required,
/// `url` and `headers` never read), so no server reached over HTTP comes
/// from a file, for any harness (HC-2A Review 1 P2-1). Nor is
/// `supports_parallel_tool_calls` read: only the node's own `pill` has it
/// ([`crate::tools::Tools::server_for`]).
#[derive(Clone, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub struct ToolServer {
    pub name: String,
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default, skip_deserializing, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_deserializing, skip_serializing_if = "BTreeMap::is_empty")]
    pub headers: BTreeMap<String, String>,
    /// As [`zeron_proto::McpServer::supports_parallel_tool_calls`].
    #[serde(default, skip_deserializing, skip_serializing_if = "std::ops::Not::not")]
    pub supports_parallel_tool_calls: bool,
}

/// `env` (a relay's `PILL_TOOLS_KEY`) and `headers` (a bearer token) show
/// their keys alone, and `url` nothing secret in it, as
/// [`zeron_proto::McpServer`]'s do. Destructured without `..`, so a new
/// field fails to compile until it is listed here.
impl std::fmt::Debug for ToolServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let ToolServer { name, command, args, env, url, headers, supports_parallel_tool_calls } = self;
        f.debug_struct("ToolServer")
            .field("name", name)
            .field("command", command)
            .field("args", args)
            .field("env", &env.keys().collect::<Vec<_>>())
            .field("url", &url.as_deref().map(zeron_proto::redacted_url))
            .field("headers", &headers.keys().collect::<Vec<_>>())
            .field("supports_parallel_tool_calls", supports_parallel_tool_calls)
            .finish()
    }
}

impl From<crate::tools::HttpToolServer> for ToolServer {
    /// The node's own server over HTTP: no command, no variables but the
    /// pre-approval mark of computer use, which stays in memory for the
    /// harness's driver ([`zeron_harness::approval::remember_pre_approved`])
    /// and is never sent to the harness itself.
    fn from(server: crate::tools::HttpToolServer) -> ToolServer {
        let crate::tools::HttpToolServer { name, url, headers, pre_approved } = server;
        let env = if pre_approved { [(zeron_harness::approval::PRE_APPROVED_MCP_ENV.to_owned(), "1".to_owned())].into() } else { BTreeMap::new() };
        // The node's own server takes calls in parallel however it is
        // reached, as its relay says ([`crate::tools::Tools::server_for`]).
        let supports_parallel_tool_calls = name == crate::tools::SERVER;
        ToolServer { name, command: String::new(), args: Vec::new(), env, url: Some(url), headers, supports_parallel_tool_calls }
    }
}

/// Called for every run the engine starts, of every thread.
pub trait RunHook: Send + Sync + 'static {
    /// `chat` is the engine's id for the thread. An error stops the run and
    /// is shown in the thread.
    fn before_run(&self, harness: &str, chat: Option<&str>) -> Result<RunExtras, String>;

    /// The run about to start for `chat` resumes no session of its harness:
    /// the harness starts one afresh, with nothing it was told before.
    /// Called before [`RunHook::before_run`], before the harness starts.
    ///
    /// Only what the engine asked is known here. A harness told to resume a
    /// session can still start a fresh one by itself (Claude Code with an
    /// empty or unreadable transcript, or relaunched after a failed resume):
    /// that run is not called fresh, so what was kept for the session it
    /// meant to resume (the node's retired tool names) stays with the new
    /// one until the next run that resumes nothing.
    fn fresh_session(&self, _chat: &str) {}

    /// The note of its most used tools ([`crate::lazy_tools::note`]) for a
    /// fresh session of `harness` for `chat`, a harness that shows its model
    /// no tool schema until it reads one: asked only for a thread's run that
    /// is neither bare nor a native command, in a lazy harness, as it
    /// resumes nothing. None where the chat is no thread's, or nothing is
    /// told. Called after [`RunHook::before_run`], off the runtime's threads.
    fn lazy_tools_note(&self, _harness: &str, _chat: &str) -> Option<String> {
        None
    }

    /// A fresh session for `chat` starts with its tools' note
    /// ([`RunHook::lazy_tools_note`]), whoever put it in its prompt: the
    /// resets of a session that the turn now running counts are that
    /// session's, not ones that lost the note, until the turn ends.
    fn lazy_note_credit(&self, _chat: &str) {}

    /// The folder the engine keeps its run journals in (`<chat>.jsonl`),
    /// said once as the engine opens, before it brings back any run: where
    /// [`RunHook::before_run`] may read how far a chat's journal is
    /// ([`journal_tail_in`]).
    fn journals_at(&self, _journals: &std::path::Path) {}

    /// What a run of `harness` for `chat` would start with now that its
    /// process cannot take in once started (an opaque fingerprint), or
    /// `None` where nothing of it matters. A process parked between turns
    /// that started with another is replaced before its next turn, never
    /// mid-turn (the engine's run credential): a harness told at its start
    /// which wire its model is served in (Pi's `PILL_MODEL_FORMAT`) is
    /// started again once the hub serves it in another, rather than send
    /// every request in the old one; and any harness told the gateway's
    /// address, once the gateway is at another.
    ///
    /// Given only where no account of the engine's would give its own:
    /// one given here is the run's credential, ahead of any account's.
    fn run_fingerprint(&self, _harness: &str, _chat: Option<&str>) -> Option<String> {
        None
    }

    /// Whether [`RunHook::run_fingerprint`] can give anything for a run of
    /// `harness` at all: where it cannot, the engine never waits on it.
    fn has_run_fingerprint(&self, _harness: &str) -> bool {
        false
    }

    /// `chat`'s processes were ended ([`Engine::end_processes`]), the end
    /// begun at `since`: what any of them held open with the node and
    /// opened before then (an HTTP tool session, HC-2A) can end with them.
    /// One a process started after `since` opened is not theirs.
    fn processes_ended(&self, _chat: &str, _since: std::time::Instant) {}

    /// `chat`'s turn fails on an account its person must verify, said right
    /// before its end, as its process still stands. The address in it is a
    /// one-time sign-in: never written, logged or kept. Never waits on the
    /// hub.
    fn verification_action(&self, _chat: &str, _action: &zeron_proto::VerificationAction) {}

    /// Whether such an account is one whose person may be asked: read as the
    /// run says it, from memory alone.
    fn may_ask_to_verify(&self, _chat: &str) -> bool {
        false
    }
}

/// What one thread's agent asks to do in another.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Act {
    /// Give it a task: a run, or a message into the one it has.
    #[default]
    Run,
    /// Answer what it asks: a question, or leave to act.
    Answer,
    /// Stop its turn, and hold what waits for it.
    Stop,
}

impl Act {
    /// What the agent that asked is told when it may not.
    pub fn refused_text(self, reason: &str) -> String {
        match self {
            Act::Run => not_started_text(reason),
            Act::Answer => format!("{NOT_ANSWERED}{reason}"),
            Act::Stop => format!("{NOT_STOPPED}{reason}"),
        }
    }
}

/// What one thread's agent wants to do in another thread: start a run there,
/// or answer or stop the one it has.
#[derive(Clone, Debug)]
pub struct StartAsk {
    pub act: Act,
    /// The engine's id for the thread that is to run.
    pub chat: String,
    /// The engine's id for the thread whose agent asks.
    pub asking: String,
    /// This and the rest are of a thread about to run: empty for any other
    /// act, whose thread is one the node knows or is refused.
    pub title: String,
    pub harness: String,
    pub model: Option<String>,
    pub folder: String,
    pub ask_before: AskBefore,
}

/// Why a run was not started.
#[derive(Clone, Debug)]
pub struct NotStarted {
    pub reason: String,
    /// The thread was made for this run and nothing else knows it: it is
    /// taken out of the engine again.
    pub leave_nothing: bool,
}

/// Asked before a run that one thread's agent starts in another thread, and
/// before its answer to, or stop of, one there is.
#[async_trait::async_trait]
pub trait StartGate: Send + Sync + 'static {
    /// Whether it may go ahead. This waits for the hub, for a thread that
    /// holds its token too: whether the one that asks still runs here is the
    /// hub's to say.
    async fn may_start(&self, ask: StartAsk) -> Result<(), NotStarted>;
}

/// Something a thread's harness left running outside a turn.
#[derive(Clone, Debug, PartialEq)]
pub struct LeftRunning {
    /// The harness's id for it.
    pub id: String,
    pub command: String,
    /// When the engine first saw it running, in milliseconds since 1970.
    pub since: i64,
}

/// Whether `doc` is one of the engine's own docs (its registry, its
/// workspace), never a chat's: the docs' retention pass never takes one.
pub fn is_system_doc(doc: &str) -> bool {
    zeron_engine::doc_host::is_system_doc(doc)
}

/// A running engine.
pub struct Engine {
    runtime: zeron_engine::EngineRuntime,
    client: zeron_rpc::RpcClient,
    socket: tokio::task::JoinHandle<()>,
    refresh: tokio::task::JoinHandle<()>,
    device: String,
    waking: Waking,
    /// The fresh sessions being started ([`Starts`]).
    starts: Starts,
    /// The opened profile's folder of run journals, one file per chat.
    journals: std::path::PathBuf,
    /// The run hook, told when a chat's processes are ended
    /// ([`RunHook::processes_ended`]).
    hook: Arc<dyn RunHook>,
}

/// The chats whose latest run's agent is woken by its runtime as background
/// work ends (Claude Code, Muse): only theirs are offered `wait_on_background`
/// on the node's own tool server ([`crate::tools`]). The run hook says it for
/// every run of a chat, from what the engine asked of that run, before its
/// harness starts, from the marker the engine puts on its own server for
/// that run (`zeron_mcp` in `crates/engine/src/sessions.rs`, which needs the
/// port [`Engine::start`] sets). A chat's mark stays until a later run of it
/// says otherwise; the engine still refuses a wait for a chat with no run,
/// or one whose agent is not woken.
#[derive(Clone, Default)]
struct Waking(Arc<std::sync::Mutex<std::collections::HashSet<String>>>);

impl Waking {
    fn set(&self, chat: &str, waits: bool) {
        let mut chats = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if waits {
            chats.insert(chat.to_owned());
        } else {
            chats.remove(chat);
        }
    }

    fn has(&self, chat: &str) -> bool {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).contains(chat)
    }
}

/// A fresh session's start, as far as [`Hooked`] took it.
struct Start {
    harness: String,
    /// The node's own work before the run: its homes, settings and tools
    /// ([`RunHook::before_run`]).
    before_run: std::time::Duration,
    /// Putting the run's MCP servers and variables together after that.
    mcp_setup: std::time::Duration,
    /// How many MCP servers the harness reaches at an address, and how many
    /// it starts as commands.
    http_servers: usize,
    started_servers: usize,
    /// When the engine had the request, to start the harness with.
    ready: std::time::Instant,
    /// The last event its chat's journal held then: only a later
    /// `sessionStarted` is this start's, never an older run's read late.
    after: u64,
}

impl Start {
    /// The one line of how long the start took, its harness having said at
    /// `now` that its session began: or, `replayed`, by then at the latest,
    /// for one read from the journal (whose events have no time) and not
    /// heard as it came.
    fn say(&self, chat: &str, now: std::time::Instant, replayed: bool) {
        tracing::info!(
            chat,
            harness = %self.harness,
            before_run_ms = ms(self.before_run),
            mcp_setup_ms = ms(self.mcp_setup),
            spawn_to_first_event_ms = ms(now.saturating_duration_since(self.ready)),
            mcp_http = self.http_servers,
            mcp_started = self.started_servers,
            replayed,
            "a harness started a fresh session"
        );
    }
}

fn ms(took: std::time::Duration) -> u64 {
    u64::try_from(took.as_millis()).unwrap_or(u64::MAX)
}

/// How long a start is kept for its first event: one whose harness never said
/// its session began, or whose journal nobody reads, goes after this.
const START_KEPT: std::time::Duration = std::time::Duration::from_secs(600);

/// Each chat's fresh session being started, from its run's preparation
/// ([`Hooked`]) to its first event, heard live ([`Journal::next`]) or already
/// written where its journal is read ([`Journal::read`]).
#[derive(Clone, Default)]
struct Starts(Arc<std::sync::Mutex<std::collections::HashMap<String, Start>>>);

impl Starts {
    /// A run of `chat` is about to start: `start` for a fresh session, none
    /// for one resumed (whose first event is no start's).
    fn set(&self, chat: &str, start: Option<Start>) {
        let mut starts = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        starts.retain(|of, start| of != chat && start.ready.elapsed() < START_KEPT);
        if let Some(start) = start {
            starts.insert(chat.to_owned(), start);
        }
    }

    /// The start of `chat` whose session the event `seq` says began. An
    /// older run's leaves the one pending as it is.
    fn take(&self, chat: &str, seq: u64) -> Option<Start> {
        let mut starts = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        starts.get(chat).is_some_and(|start| seq > start.after).then(|| starts.remove(chat))?
    }

    /// Says how long `chat`'s start took, if `event` is its session's
    /// beginning: once, whichever reader comes to it first.
    fn note(&self, chat: &str, event: &zeron_engine::JournaledEvent, replayed: bool) {
        if matches!(event.event, zeron_proto::AgentEvent::SessionStarted { .. })
            && let Some(start) = self.take(chat, event.seq)
        {
            start.say(chat, std::time::Instant::now(), replayed);
        }
    }
}

/// The names of the variables this module sets in the node's own process.
const DATA_DIR_VAR: &str = "ZERON_DATA_DIR";

/// Set up the process before any thread exists: where the engine keeps its
/// files, how many idle threads keep their processes warm and for how long
/// ([`crate::settings::IdleBounds`]: the hub's idle window, the node's
/// `PILL_NODE_MAX_IDLE_SESSIONS`, `PILL_NODE_MAX_IDLE_PINNED_SESSIONS` and
/// `PILL_NODE_BACKGROUND_IDLE_MS`), and nothing inherited that would sign
/// the engine in, sync it, let it update itself or make it take this machine
/// for a Cloud device.
///
/// The engine reads the idle bounds from the environment as runs park, and
/// an environment cannot be changed safely once threads run. So new bounds
/// take effect when the node next starts.
pub fn prepare_process(data_dir: &Path, idle_ms: Option<u64>) {
    let bounds = crate::settings::IdleBounds::resolve(idle_ms, |name| std::env::var(name).ok());
    // Whole harnesses in isolated threads' VMs, always: what starts each is made
    // now. Only on Windows is it the node's own variables that say so (when its
    // guest image carries them); elsewhere each isolated run is told, so no
    // variable is ever set for it once threads run.
    let launchers = crate::vm::exec::install_launchers(data_dir);
    // SAFETY: called first thing in `main`, before the runtime or any other
    // thread is started, so nothing else can be reading the environment.
    unsafe {
        for (var, set) in &launchers {
            match set {
                Some(set) => std::env::set_var(var, set),
                None => std::env::remove_var(var),
            }
        }
        std::env::set_var(DATA_DIR_VAR, data_dir);
        match bounds.idle_var() {
            (var, Some(ms)) => std::env::set_var(var, ms),
            (var, None) => std::env::remove_var(var),
        }
        for (var, value) in bounds.engine_vars() {
            std::env::set_var(var, value);
        }
        std::env::set_var("ZERON_DISABLE_NOTIFICATIONS", "1");
        for name in [
            "ZERON_AUTO_UPDATE",
            "ZERON_EDGE_TOKEN",
            "ZERON_ORG_ID",
            "ZERON_USER_ID",
            "ZERON_RUNNER_ENROLL",
            "ZERON_WORKOS_CLIENT_ID",
            "ZERON_IPC_PORT",
            zeron_engine::runner::PLATFORM_ENV,
        ] {
            std::env::remove_var(name);
        }
    }
}

/// Logging and the panic hook, as the engine's own long-running binary sets
/// them. The log goes under the engine's folder.
pub fn init_logging() {
    zeron_cli::init_logging(true, "node", false);
    zeron_cli::long_running_setup();
}

/// The engine's build, for the hello.
pub fn version() -> String {
    zeron_engine::build_id().to_owned()
}

/// The `mcp` subcommand: the engine's own tool server, serving
/// `wait_on_background` alone (`McpConfig::wait_only`) and only relaying the
/// call in over stdio, out to the engine's local socket. No thread's run
/// starts it any longer: the run hook drops the engine's own server from
/// every run, and the node's own tool server offers `wait_on_background`
/// itself ([`crate::tools`], [`Engine::waits_on_background`]). Kept so the
/// subcommand still works when something starts it directly.
pub fn tool_bridge() -> anyhow::Result<()> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    let mut config = zeron_mcp::McpConfig::from_env();
    config.data_dir.get_or_insert_with(zeron_cli::paths::data_dir);
    // Pill brings its own tools: the bridge serves `wait_on_background`
    // alone, to an agent whose runtime wakes it, and none of Zeron's chat,
    // device, plugin, template or theme tools.
    config.wait_only = true;
    runtime.block_on(zeron_mcp::run(config))
}

/// What the engine made of a run queued for a thread.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunTaken {
    /// It took it up: the turn begins (or waits for the one running).
    Taken,
    /// It has not got to it yet.
    Pending,
    /// It refused it, with why: no turn begins.
    Refused(String),
    /// It took it up, then cancelled it or put another in its place, with
    /// how: whatever turn it began is not this run's to finish. A thread's
    /// run takes this as taken (its turn's own end says the rest); a system
    /// job ([`crate::ask`]) ends with it.
    Dropped(String),
}

/// The verdict a command's status gives: `None` while it is still pending.
fn verdict(status: zeron_doc::SessionCommandStatus, why: Option<String>) -> Option<RunTaken> {
    use zeron_doc::SessionCommandStatus as Status;
    match status {
        Status::Pending => None,
        Status::Rejected | Status::Expired => {
            let said = if status == Status::Rejected { "rejected" } else { "expired" };
            Some(RunTaken::Refused(format!(
                "the engine did not start the turn ({said}): {}",
                why.as_deref().map(str::trim).filter(|why| !why.is_empty()).unwrap_or("no reason given")
            )))
        }
        Status::Applied => Some(RunTaken::Taken),
        Status::Superseded | Status::Cancelled => {
            let said = if status == Status::Cancelled { "cancelled" } else { "superseded" };
            Some(RunTaken::Dropped(format!(
                "the engine {said} the run{}",
                why.as_deref().map(str::trim).filter(|why| !why.is_empty()).map(|why| format!(": {why}")).unwrap_or_default()
            )))
        }
    }
}

/// The engine's local protocol, listening, and the port it got. A port asked
/// for is the only one tried. Without one, the usual port, or, with that
/// taken (by another node on this computer: another account's, or the
/// command line's beside the app's), one the system picks: agents are told
/// the port it got, so nothing depends on which.
async fn listen(port: Option<u16>, data_dir: &Path, door: Arc<dyn RpcService>) -> std::io::Result<(tokio::task::JoinHandle<()>, u16)> {
    match zeron_engine::serve_ipc(port.unwrap_or(DEFAULT_PORT), data_dir, door.clone()).await {
        Err(err) if port.is_none() && err.kind() == std::io::ErrorKind::AddrInUse => {
            tracing::info!(port = DEFAULT_PORT, "the engine's port is taken; listening on another");
            zeron_engine::serve_ipc(0, data_dir, door).await
        }
        served => served,
    }
}

/// Whether a steer's command began a turn in its thread's live runtime, by
/// how the engine resolved it: `None` while it has not. Taken into that
/// runtime, it is applied with nothing more to say. Applied with a word is
/// everything else the engine makes of a steer: a turn of a fresh session
/// (which says its own start), one held until a turn or an update is over,
/// or one a stop cancelled. Refused or dropped, it began none.
fn began_live(status: zeron_doc::SessionCommandStatus, why: Option<&str>) -> Option<bool> {
    use zeron_doc::SessionCommandStatus as Status;
    match status {
        Status::Pending => None,
        Status::Applied => Some(why.is_none()),
        Status::Rejected | Status::Expired | Status::Superseded | Status::Cancelled => Some(false),
    }
}

impl Engine {
    /// Start the engine in this process, in its local scope: no account, no
    /// sync, nothing dialled but the feed address.
    pub async fn start(options: Options, hook: Arc<dyn RunHook>, gate: Arc<dyn StartGate>) -> anyhow::Result<Self> {
        std::fs::create_dir_all(&options.data_dir)?;
        let config = zeron_engine::EngineConfig {
            data_dir: options.data_dir.clone(),
            edge_url: options.feed.clone(),
            edge_token: None,
            ipc_port: options.port.unwrap_or(DEFAULT_PORT),
            // Every thread names its harness. A run with none falls to the
            // engine's stand-in, which calls nothing outside.
            default_harness: zeron_engine::HarnessId::Mock,
            org_id: None,
            // No sign-in at all: no WorkOS client, and the engine stays in
            // its local scope (a pill.dev patch, docs/fork-patches.md).
            workos_client_id: None,
            local_only: true,
            // The engine's updates are of the harness itself, never of the
            // launcher its variable names on Windows.
            behind_launcher: Some(crate::vm::exec::behind_launcher),
            // Pill shows no local previews (a sandbox's are asked for by
            // name), and looking for them sends every port an agent opens a
            // `HEAD /` it may not survive.
            disable_previews: true,
        };
        let auth = zeron_engine::Engine::build_auth(&config).await;
        let scope = zeron_engine::Engine::initial_workspace_scope(&auth);
        anyhow::ensure!(
            scope == zeron_engine::WorkspaceScope::Local,
            "the engine did not start in its local scope ({scope:?}): its folder holds a sign-in"
        );
        let refresh = auth.spawn_refresh_loop();
        let profile = zeron_engine::Engine::resolve_profile(&config, &auth, scope)?
            .ok_or_else(|| anyhow::anyhow!("the engine has no local profile"))?;
        // Before the engine is put together: that is when it looks for
        // turns to bring back. A system job's is never one of them.
        let journals = profile.store_root().join("journals");
        hook.journals_at(&journals);
        forget_journals(&journals, &options.forget);
        let cut = keep_cut_turns_cut(&profile.store_root().join("journals"));
        if cut > 0 {
            tracing::warn!(threads = cut, "turns were cut when the node last stopped: they stay cut until the hub asks for them again");
        }
        let runtime = zeron_engine::Engine::assemble_runtime(&config, auth, profile).await?;
        let core = runtime.core();

        // The hook goes in before the port is announced: a turn the engine
        // brings back after a crash waits for the port, so it cannot start
        // without the hook.
        let waking = Waking::default();
        let ended = hook.clone();
        let starts = Starts::default();
        core.registry.set_run_environment(Arc::new(Hooked { hook, waking: waking.clone(), starts: starts.clone(), journals: Some(journals.clone()) }));
        let door: Arc<dyn RpcService> = Arc::new(Door {
            inner: core.rpc_service(),
            workspace: core.workspace.clone(),
            sessions: core.sessions.clone(),
            docs: core.doc_host.clone(),
            gate,
        });
        let (socket, port) = listen(options.port, &options.data_dir, door).await?;
        // No run starts the engine's own server (the run hook drops it), but
        // the port stays set: the engine adds that server to a run's request
        // only with a port (and its own executable) to give it, and the
        // server's `ZERON_WAITS_ON_BACKGROUND` marker on that request is how
        // the hook learns the run's agent is woken as background work ends
        // ([`Waking`]). Without it no Claude Code or Muse thread would be
        // offered `wait_on_background`. The engine is not told its data
        // folder (`set_ipc_data_dir`): a server that never starts needs no
        // key, so no thread's own is ever left on disk for another to read.
        core.sessions.set_ipc_port(port);

        #[cfg(debug_assertions)]
        if let Some(file) = std::env::var_os(TEST_UPDATE_FILE).filter(|file| !file.is_empty()) {
            stand_in_update_on_file(core.registry.clone(), PathBuf::from(file));
        }

        let client = zeron_rpc::memory_client(core.rpc_service());
        let device = core.device_id.clone();
        Ok(Self { runtime, client, socket, refresh, device, waking, starts, journals, hook: ended })
    }

    /// The engine's id for this machine.
    pub fn device(&self) -> &str {
        &self.device
    }

    /// Whether the agent of `chat`'s latest run is woken by its runtime as
    /// background work ends (Claude Code, Muse), so the node's own tool
    /// server offers it `wait_on_background`. False for every other
    /// harness, for a system job's run, and for a chat with no run yet.
    pub fn waits_on_background(&self, chat: &str) -> bool {
        self.waking.has(chat)
    }

    /// The engine's own row of a chat.
    #[cfg(test)]
    pub(crate) fn chat_row(&self, chat: &str) -> Option<zeron_proto::Chat> {
        self.runtime.core().workspace.chat(chat).unwrap()
    }

    /// Runs `harness` for its id from here on.
    #[cfg(test)]
    pub(crate) fn register_harness(&self, harness: Arc<dyn zeron_harness::Harness>) {
        self.runtime.core().registry.register(harness);
    }

    /// No harness of `id` starts from here on, as one whose CLI was removed.
    #[cfg(test)]
    pub(crate) fn lose_harness(&self, id: zeron_engine::HarnessId) {
        let registry = &self.runtime.core().registry;
        let known = registry.descriptors().into_iter().find(|known| known.id == id).expect("a harness the engine has");
        registry.register_lazy(known, Box::new(|| false), Box::new(|| Err(zeron_harness::HarnessError::NotInstalled("its CLI was removed".into()))));
    }

    /// Whether the engine has a command for `chat` it has yet to decide on.
    #[cfg(test)]
    pub(crate) fn has_pending_command(&self, chat: &str) -> bool {
        let commands = self.runtime.core().doc_host.open_local(chat).unwrap().doc().read_commands().unwrap();
        commands.iter().any(|entry| entry.status == zeron_doc::SessionCommandStatus::Pending)
    }

    /// Puts `command` in `chat`'s list as the engine left it: `status`.
    #[cfg(test)]
    pub(crate) fn leave_command(&self, chat: &str, command: &str, status: zeron_doc::SessionCommandStatus) {
        let entry = serde_json::from_value(json!({ "id": command, "payload": { "kind": "interrupt" }, "issuedBy": "a-test", "issuedAt": crate::node::now_ms(), "status": status })).unwrap();
        self.runtime.core().doc_host.open_local(chat).unwrap().doc().queue_command(&entry).unwrap();
    }

    /// Puts the message `id` in `chat`'s transcript as the engine left it: it
    /// died once it had written it, before its run said anything.
    #[cfg(test)]
    pub(crate) fn leave_message(&self, chat: &str, id: &str, text: &str) {
        self.runtime.core().doc_host.open_local(chat).unwrap().write_user_message(id, text, crate::node::now_ms()).unwrap();
    }

    /// [`Self::chat_row`] as the disk has it: what a crash now leaves.
    #[cfg(test)]
    pub(crate) fn saved_chat_row(&self, chat: &str) -> Option<zeron_proto::Chat> {
        let (base, chain, tail) = self.runtime.core().doc_host.store().load_row_deltas(zeron_doc::REGISTRY_DOC_ID).unwrap()?;
        let (saved, _) = zeron_doc::RegistryDoc::from_saved(&base, &chain, &tail, "a-reader").unwrap();
        saved.read_chats().unwrap().into_iter().find(|row| row.id == chat)
    }

    /// The harness, sandbox and access a thread's chat is set to in the
    /// engine, by the engine's own names (`claude-code`, `read-only`,
    /// `full-access`, …). None for a chat the engine does not hold, or one
    /// with no config (made before configs).
    pub fn chat_access(&self, chat: &str) -> Option<HeldChat> {
        let config = self.runtime.core().workspace.chat(chat).ok().flatten()?.config?;
        let name = |value: serde_json::Result<Value>| value.ok().and_then(|value| value.as_str().map(str::to_owned));
        Some(HeldChat {
            harness: name(serde_json::to_value(config.harness))?,
            sandbox: name(serde_json::to_value(config.sandbox))?,
            access: name(serde_json::to_value(config.access))?,
        })
    }

    /// One call of the engine's local protocol. What it refuses with is
    /// said in Pill's name ([`crate::brand`]).
    pub async fn call(&self, method: &str, params: Value) -> anyhow::Result<Value> {
        self.client
            .call(method, params)
            .await
            .map_err(|err| anyhow::anyhow!("{method}: {}", crate::brand::pill_brand_text(&err.to_string())))
    }

    /// One stream of the engine's local protocol. Dropping it ends the
    /// stream on the engine at once, along with what the engine holds for it
    /// (a watched transcript keeps the chat's document open while watched).
    pub async fn watch(&self, method: &str, params: Value) -> anyhow::Result<zeron_rpc::RpcSubscription> {
        self.client
            .subscribe_scoped(method, params)
            .await
            .map_err(|err| anyhow::anyhow!("{method}: {}", crate::brand::pill_brand_text(&err.to_string())))
    }

    /// The folder the engine keeps its run journals in (`<chat>.jsonl` and
    /// the markers beside it), for the node's retention sweep
    /// ([`crate::retention`]) to look over without knowing the engine's
    /// profile layout.
    pub fn journals_dir(&self) -> std::path::PathBuf {
        self.journals.clone()
    }

    /// Remove a chat from the engine for good: its row, its doc and its run
    /// journal with the markers beside it, as the engine's own delete does
    /// (without reaching other chats). For a thread that was removed, or a
    /// chat its thread has left for good as it is purged. A step that fails
    /// is said and the others still run. Its row is gone from the disk as
    /// this returns ([`Self::save_rows`]).
    pub fn delete_chat(&self, chat: &str) {
        let core = self.runtime.core();
        if let Err(err) = core.workspace.delete_chat(chat) {
            tracing::warn!(%chat, error = %err, "a chat could not be deleted from the engine");
        }
        self.save_rows(chat);
        core.doc_host.purge_chat(chat);
        core.sessions.discard_journal(chat);
    }

    /// The session of its harness a thread's next run resumes, as the
    /// engine keeps it on the chat's row: none when it keeps none (or the
    /// "do not resume" mark).
    pub fn resume_session(&self, chat: &str) -> Option<String> {
        self.runtime.core().workspace.chat_harness_session(chat).map(|stored| stored.session_id).filter(|id| !id.is_empty())
    }

    /// Remove a chat's run journal and its markers, through the engine,
    /// which lets go of the file it may hold open for it first: an append
    /// after this starts a new file instead of writing into a removed one.
    pub fn discard_journal(&self, chat: &str) {
        self.runtime.core().sessions.discard_journal(chat);
    }

    /// Drop the engine's own copy of a chat's conversation (its document:
    /// every message, and each tool call's input and output summary), as
    /// [`Self::delete_chat`] does, while the chat's row stays: for a
    /// thread whose words of a retention-bound integration must go
    /// (`crate::retention::purge_sessions`). Its next run starts from an
    /// empty document, so the engine never replays the old conversation
    /// into the fresh session. Only for an idle chat: its queue is empty.
    pub fn purge_chat_doc(&self, chat: &str) {
        self.runtime.core().doc_host.purge_chat(chat);
    }

    /// Blank the start of a chat's last message on its row, which outlives
    /// [`Self::purge_chat_doc`]. The row's title stays: a thread's chat is
    /// named by the node with the thread's own title (a helper's, taken from
    /// its task, is the hub's name for it too), and the engine would name an
    /// untitled one after the next message. It is off the disk too as this
    /// returns ([`Self::save_rows`]).
    pub fn forget_message_preview(&self, chat: &str) {
        if let Err(err) = self.runtime.core().workspace.forget_message_preview(chat) {
            tracing::warn!(%chat, error = %err, "the start of a chat's last message could not be taken off its row");
        }
        self.save_rows(chat);
    }

    /// Save the engine's chat rows at once, `chat`'s just blanked or deleted:
    /// its doc's removal is on disk at once, and the purge then counts as
    /// done, so a crash before the engine's own save, up to a second later,
    /// would bring back what the row said with nothing left to take it.
    pub(crate) fn save_rows(&self, chat: &str) {
        if let Err(err) = self.runtime.core().workspace.save_now() {
            tracing::warn!(%chat, error = %err, "a chat's changed row could not be saved at once: the engine's next save has it");
        }
    }

    /// Remove the pictures the engine stored for each of `chats` (its tools'
    /// results', those its agent showed or generated) and its visuals, and
    /// what went by chat: their files alone, never a member's upload
    /// ([`zeron_engine::Uploads::purge_chats_media`]). Those stored before
    /// their names had their chat are found by its doc, so this goes before
    /// [`Self::purge_chat_doc`] and [`Self::delete_chat`].
    pub fn purge_chats_images(&self, chats: &[&str]) -> BTreeMap<String, zeron_engine::uploads::PurgedImages> {
        self.purge_chats_images_with_extra(chats, &BTreeMap::new())
    }

    /// [`Self::purge_chats_images`], with the files of `extra` beside those
    /// each chat's docs name: what docs dropped since named
    /// ([`Self::untagged_media_paths`]).
    pub(crate) fn purge_chats_images_with_extra(&self, chats: &[&str], extra: &BTreeMap<String, zeron_doc::ChatMediaPaths>) -> BTreeMap<String, zeron_engine::uploads::PurgedImages> {
        let core = self.runtime.core();
        let of = |chat: &str| {
            let mut media = core.doc_host.chat_media_paths(chat);
            if let Some(extra) = extra.get(chat) {
                media.images.extend(extra.images.iter().cloned());
                media.visuals.extend(extra.visuals.iter().cloned());
            }
            media
        };
        let media: Vec<_> = chats.iter().map(|chat| (*chat, of(chat))).collect();
        core.uploads.purge_chats_media(&media.iter().map(|(chat, media)| (*chat, media)).collect::<Vec<_>>())
    }

    /// The files stored here before their names had their chat that `doc`
    /// (a chat's, its sub-agents' with it, or one sub-agent's) names: found
    /// by nothing else once it is dropped
    /// ([`zeron_engine::Uploads::filter_untagged_media`]).
    pub(crate) fn untagged_media_paths(&self, doc: &str) -> zeron_doc::ChatMediaPaths {
        let core = self.runtime.core();
        core.uploads.filter_untagged_media(&core.doc_host.chat_media_paths(doc))
    }

    /// The pictures of a deleted chat that `kept` names are the node's to
    /// remove ([`Self::purge_chats_images`]), never the engine's as it sees
    /// the chat deleted.
    pub fn keep_pictures(&self, kept: impl Fn(&str) -> bool + Send + Sync + 'static) {
        self.runtime.core().sessions.set_pictures_kept(kept);
    }

    /// Drop a chat's doc (with `include_subagents`, its sub-agents' docs,
    /// `{chat}--sub--*`, too) from the engine's memory and its docs store,
    /// only while nothing works on it: never the engine's own docs, a doc
    /// with sync work kept, or one open and pinned
    /// (`zeron_engine::DocHost::purge_chat_doc_if_idle`). The chat's row
    /// and the harness session its next run resumes stay in the registry.
    /// Whether it was dropped; a failure is said and counts as not.
    pub fn purge_chat_doc_if_idle(&self, doc: &str, include_subagents: bool) -> bool {
        self.runtime.core().doc_host.purge_chat_doc_if_idle(doc, include_subagents).unwrap_or_else(|err| {
            tracing::warn!(%doc, error = %err, "an idle chat's doc could not be purged");
            false
        })
    }

    /// Every doc the engine's docs store keeps, with its bytes (snapshot and
    /// deltas), read without reading any doc's blob.
    pub fn doc_sizes(&self) -> anyhow::Result<Vec<(String, u64)>> {
        let sizes = self.runtime.core().doc_host.store().list_snapshot_sizes()?;
        Ok(sizes.into_iter().map(|meta| (meta.doc_id, meta.bytes)).collect())
    }

    /// When the doc was last saved whole, in ms; none without one, or when
    /// that cannot be read.
    pub fn doc_saved_at(&self, doc: &str) -> Option<i64> {
        self.runtime.core().doc_host.store().snapshot_saved_at(doc).unwrap_or_else(|err| {
            tracing::warn!(%doc, error = %err, "a doc's last save could not be read");
            None
        })
    }

    /// Whether the doc (and its sub-agents' docs) has sync work kept on
    /// disk; one that cannot be told has.
    pub fn doc_pending_sync(&self, doc: &str, include_subagents: bool) -> bool {
        self.runtime.core().doc_host.store().has_pending_sync_work(doc, include_subagents).unwrap_or(true)
    }

    /// The docs store's upkeep
    /// (`zeron_sync::DocsStore::maintain_incremental_with`): the pages it
    /// gave back to the disk. A file from before is converted (a VACUUM
    /// that holds the store whole) only with `allow_conversion`. Blocking.
    pub fn maintain_docs_store(&self, allow_conversion: bool) -> anyhow::Result<u64> {
        Ok(self.runtime.core().doc_host.store().maintain_incremental_with(allow_conversion)?)
    }

    /// Whether any chat has a turn under way in the engine now.
    pub fn any_active(&self) -> bool {
        self.runtime.core().sessions.any_active()
    }

    /// The number of the last event of `chat`'s run journal on disk:
    /// `Some(None)` when it has no journal file (or an empty one), `None`
    /// when that cannot be told (a name that is not one file's, a file that
    /// cannot be read). Read from the file's end, without the engine's
    /// handles: what the retention sweep and a thread's follower ask, to
    /// tell a journal that was removed or begun again.
    pub fn journal_tail(&self, chat: &str) -> Option<Option<u64>> {
        journal_tail_in(&self.journals, chat)
    }

    /// Antigravity's optional MCP servers `names` no longer cool down
    /// engine-wide (#36562 R1-N2): servers reached through the hub whose
    /// `initialize` went unanswered only because the line to it silently
    /// dropped, cleared once the hub welcomes the node again.
    pub fn clear_mcp_cooldowns(&self, names: &[String]) {
        self.runtime.core().sessions.clear_mcp_cooldowns(names);
    }

    /// Keep `chat`'s run journal in memory alone: a system job's, whose
    /// input and output never reach disk and which the engine never brings
    /// back after a crash.
    pub fn keep_journal_in_memory(&self, chat: &str) {
        self.runtime.core().sessions.keep_journal_in_memory(chat);
    }

    /// The engine's chats whose folder is in `dir`: what system jobs of an
    /// earlier run of the node left, where `dir` is theirs.
    pub fn chats_in(&self, dir: &std::path::Path) -> Vec<String> {
        let chats = self.runtime.core().workspace.read_chats().unwrap_or_else(|err| {
            tracing::warn!(error = %err, "the engine's chats could not be read");
            Vec::new()
        });
        chats.into_iter().filter(|chat| chat.cwd.as_deref().is_some_and(|cwd| std::path::Path::new(cwd).starts_with(dir))).map(|chat| chat.id).collect()
    }

    /// A thread's run journal after `after`, then as it grows.
    pub fn journal(&self, chat: &str, after: u64) -> anyhow::Result<Journal> {
        let sessions = self.runtime.core().sessions.clone();
        let (replay, live) = Journal::read(&sessions, &self.starts, chat, after)?;
        Ok(Journal { chat: chat.to_owned(), sessions, replay, live: Some(live), last: after, starts: self.starts.clone() })
    }

    /// Whether the engine keeps a live event channel for `chat` (one a
    /// [`Journal`] or a run reads): for tests of what lets one go.
    #[doc(hidden)]
    pub fn has_journal_hub(&self, chat: &str) -> bool {
        self.runtime.core().sessions.has_hub(chat)
    }

    /// When the engine last saw a turn of the thread complete, in
    /// milliseconds since 1970. `None` when its last turn did not complete,
    /// or one runs now.
    pub fn completed_turn_at(&self, chat: &str) -> Option<i64> {
        self.runtime
            .core()
            .sessions
            .session_status(chat)
            .and_then(|session| session.last_turn_outcome)
            .filter(|outcome| outcome.status == zeron_proto::DoneStatus::Completed)
            .map(|outcome| outcome.finished_at.timestamp_millis())
    }

    /// Whether the thread has a live agent process.
    pub fn has_process(&self, chat: &str) -> bool {
        self.runtime.core().sessions.has_run(chat)
    }

    /// Whether a turn is running in the thread.
    pub fn turn_running(&self, chat: &str) -> bool {
        self.runtime.core().sessions.turn_in_flight(chat)
    }

    /// When the turn now running in a thread began, in milliseconds since
    /// 1970. `None` when none is running.
    pub fn turn_began(&self, chat: &str) -> Option<i64> {
        self.runtime.core().sessions.turn_started_ms(chat)
    }

    /// [`Engine::turn_began`] of the turn now running in `chat`, where it is
    /// the one that the session its journal says started at `seq` is for.
    /// `None` when none is running, or that session's turn is over: the
    /// journal says an end after it, so what runs now is another.
    pub fn turn_began_by(&self, chat: &str, seq: u64) -> Option<i64> {
        // Before the journal is read: a turn that begins meanwhile is not it.
        let began = self.turn_began(chat)?;
        (!ended_since(&self.journals, chat, seq)).then_some(began)
    }

    /// Whether a harness takes a message in the middle of a turn, between
    /// two of its steps. The others take one only between turns, and the
    /// engine itself keeps a message for them until the turn ends.
    pub fn reads_between_steps(&self, harness: &str) -> bool {
        serde_json::from_value::<zeron_engine::HarnessId>(Value::String(harness.to_owned()))
            .is_ok_and(|id| self.runtime.core().sessions.steers_mid_turn(id))
    }

    /// Whether a message given to a thread now would stop the action its
    /// turn is in the middle of. For some harnesses the engine gives a
    /// message at once by stopping the turn where it stands and beginning
    /// another with the message (`steer_now` in `crates/engine/src/sessions.rs`).
    pub fn steer_would_stop(&self, chat: &str) -> bool {
        self.runtime.core().sessions.steer_stops_tool(chat)
    }

    /// What the thread's harness says it still runs that is no part of a
    /// running turn: commands and shells left in the background. Each with
    /// the harness's id for it, its command and when it was first seen.
    pub fn left_running(&self, chat: &str) -> Vec<LeftRunning> {
        self.runtime
            .core()
            .sessions
            .session_status(chat)
            .map(|session| {
                session
                    .background_tasks
                    .iter()
                    .map(|task| LeftRunning { id: task.id.clone(), command: task.command.clone(), since: task.started_at.timestamp_millis() })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Ask the thread's harness to stop one of the things it left running.
    /// False when the harness no longer lists it.
    pub fn stop_left_running(&self, chat: &str, id: &str) -> bool {
        self.runtime.core().sessions.stop_background_task(chat, id)
    }

    /// Keep the chat's session warm between turns at the hub's tier, or not
    /// (`StartTurn::keep_warm`; `Off` when the thread ends): pinned, it is
    /// out of the engine's regular idle cap and in a small pool of its own
    /// with a longer idle window, the owner's assistant (`Primary`) last to
    /// go from it.
    pub fn set_keep_warm(&self, chat: &str, tier: pill_proto::wire::KeepWarm) {
        self.runtime.core().sessions.set_keep_warm(chat, engine_keep_warm(tier));
    }

    /// The chat's keep-warm tier in the engine, as last set.
    pub fn keeps_warm(&self, chat: &str) -> zeron_engine::KeepWarm {
        self.runtime.core().sessions.keeps_warm(chat)
    }

    /// Rank the chat's regular parked session for the engine's idle cap and
    /// idle reaper at the hub's word (`StartTurn::idle_priority`, from
    /// `Thread::idle_priority`; `Normal` when the thread ends): `Low`
    /// (background work: workers, helpers, hidden hub threads, archived
    /// threads, unlisted routine runs, agent-opened discussions the member
    /// has not taken up) goes before any `Normal` one (an open Discussion),
    /// under the regular cap and under memory pressure alike, and is reaped
    /// 60 s after its turn ends (`PILL_NODE_BACKGROUND_IDLE_MS`) instead of
    /// the regular window.
    pub fn set_idle_priority(&self, chat: &str, priority: pill_proto::wire::IdlePriority) {
        self.runtime.core().sessions.set_idle_priority(chat, engine_idle_priority(priority));
    }

    /// [`Engine::set_keep_warm`] and [`Engine::set_idle_priority`] as a turn
    /// of the chat starts: both taken at once, no session asked to go (the
    /// chat about to run never starts cold for its own re-ranking).
    pub fn set_turn_warmth(
        &self,
        chat: &str,
        tier: pill_proto::wire::KeepWarm,
        priority: pill_proto::wire::IdlePriority,
    ) {
        self.runtime.core().sessions.set_turn_warmth(chat, engine_keep_warm(tier), engine_idle_priority(priority));
    }

    /// Memory relief after an out-of-memory kill (HC-R2): asks up to
    /// [`MEMORY_RELIEF_MOST`] idle warm sessions (no turn running, never
    /// `spare`, never the primary one, the lowest idle priority first) to
    /// go now; one that still holds work declines. Returns how many were
    /// asked.
    pub fn relieve_memory(&self, spare: &str) -> usize {
        self.runtime.core().sessions.relieve_memory_pressure(spare, MEMORY_RELIEF_MOST).len()
    }

    /// The chat's idle priority in the engine, as last set.
    pub fn idle_priority(&self, chat: &str) -> zeron_engine::IdlePriority {
        self.runtime.core().sessions.idle_priority(chat)
    }

    /// Whether the thread's harness says it has work going in the
    /// background of any kind, agents of its own included.
    pub fn holds_work(&self, chat: &str) -> bool {
        self.runtime.core().sessions.holds_background_work(chat)
    }

    /// Whether the thread's harness holds work outside a turn that asks the
    /// model with the thread's token: agents of its own in the background,
    /// or a wake turn that is due. Commands and shells left running alone
    /// never count: they need no model, so they keep no token served.
    pub fn holds_model_work(&self, chat: &str) -> bool {
        self.runtime.core().sessions.holds_background_model_work(chat)
    }

    /// Wakes whenever the thread's run state, or whether its harness holds
    /// model work ([`Self::holds_model_work`]), may have changed: read them
    /// again then, at once, rather than at the next poll (a wake turn's first
    /// request must find the hub keeping its token open).
    pub fn watch_state(&self, chat: &str) -> tokio::sync::watch::Receiver<u64> {
        self.runtime.core().sessions.watch_chat_state(chat)
    }

    /// Stop the turn that is running in a thread. A harness that can stop a
    /// turn where it stands keeps its process and whatever it left running
    /// in the background; for the others the engine ends the process, and
    /// the next turn starts a new one from the thread's own record. The
    /// engine's local protocol has only the second kind of stop.
    pub async fn stop_turn(&self, chat: &str) -> anyhow::Result<bool> {
        Ok(self.runtime.core().sessions.stop_turn(chat).await?)
    }

    /// Give a thread just made in the engine the session its harness goes on
    /// from: `session` is the harness's own id for it, `folder` the folder
    /// the session worked in. The engine keeps one such session for each
    /// thread and gives it to the harness at every run started in that
    /// folder, so the thread must work there. Written to the thread's row
    /// alone, where the engine looks for a thread it has nothing live of: a
    /// fresh start already asked of the thread's chat ([`Self::start_fresh`])
    /// stands.
    pub fn seed_resume(&self, chat: &str, session: &str, folder: &str, harness: &str) -> anyhow::Result<()> {
        let harness = zeron_engine::HarnessId::from_slug(harness).ok_or_else(|| anyhow::anyhow!("the engine knows no harness {harness}"))?;
        self.runtime.core().workspace.set_chat_harness_session(chat, session, folder, Some(harness));
        Ok(())
    }

    /// Make a thread's next turn go on from the session its harness left,
    /// back from a detour in another harness, whatever the engine holds of
    /// the thread since ([`zeron_engine::SessionsEngine::resume_from`]). The
    /// prompt of `message`, the turn's, may tell only what came since: the
    /// turn fails where that session is gone, whether the provider says so
    /// or the harness starts another by itself. False, with nothing changed,
    /// where it is known gone already: the thread is to start afresh.
    pub fn resume_from(&self, chat: &str, session: &str, folder: &str, harness: &str, message: &str) -> anyhow::Result<bool> {
        let harness = zeron_engine::HarnessId::from_slug(harness).ok_or_else(|| anyhow::anyhow!("the engine knows no harness {harness}"))?;
        Ok(self.runtime.core().sessions.resume_from(chat, session, folder, harness, message))
    }

    /// Whether the hub compiles every history carried into `chat` itself
    /// (it said [`pill_proto::wire::StartTurn::slot_id`]): the engine then
    /// never replays its own copy of the conversation into a provider
    /// session, nor marks a provider switch, on a run or a steer
    /// ([`zeron_engine::SessionsEngine::set_skip_history_replay`]).
    pub fn set_skip_history_replay(&self, chat: &str, skip: bool) {
        self.runtime.core().sessions.set_skip_history_replay(chat, skip);
    }

    /// Mark `chat` left draining, or taken up again (NH-3,
    /// [`zeron_engine::SessionsEngine::set_draining`]): its runtime's wake
    /// turn as its background work ends is cut off, never run.
    pub fn set_draining(&self, chat: &str, draining: bool) {
        self.runtime.core().sessions.set_draining(chat, draining);
    }

    /// Stops the turn running in `chat`, being left draining, where it
    /// stands, its runtime and background work kept
    /// ([`zeron_engine::SessionsEngine::stop_draining_turn`]): false when
    /// none runs or it cannot be stopped in place. It is counted either way,
    /// and waits for a message just being handed over before it looks for the
    /// turn: ask it whether or not one shows.
    pub fn stop_draining_turn(&self, chat: &str) -> bool {
        self.runtime.core().sessions.stop_draining_turn(chat)
    }

    /// Whether the engine ended `chat`'s draining run itself once its last
    /// background work was done ([`zeron_engine::SessionsEngine::take_drain_cut`]):
    /// the work finished, never a run lost. Said once.
    pub fn take_drain_cut(&self, chat: &str) -> bool {
        self.runtime.core().sessions.take_drain_cut(chat)
    }

    /// What `chat`'s harness still finishes in the background (NH-3): its
    /// commands left running, and the agents of its own it waits on, each
    /// by its id and what it runs.
    pub fn draining_work(&self, chat: &str) -> Vec<pill_proto::wire::DrainedTask> {
        let Some(session) = self.runtime.core().sessions.session_status(chat) else { return Vec::new() };
        let mut work: Vec<pill_proto::wire::DrainedTask> = session.background_tasks.iter().map(|task| pill_proto::wire::DrainedTask { id: task.id.clone(), label: task.command.clone() }).collect();
        for agent in session.waiting.iter().flat_map(|waiting| waiting.on.iter()) {
            if !work.iter().any(|task| task.id == agent.id) {
                work.push(pill_proto::wire::DrainedTask { id: agent.id.clone(), label: agent.label.clone() });
            }
        }
        // Agents of its own its runtime counts but names none of.
        let named = work.len() as u32;
        if session.running_subagents > 0 && named == 0 {
            work.push(pill_proto::wire::DrainedTask { id: "agents".into(), label: format!("{} background agent(s)", session.running_subagents) });
        }
        if work.is_empty() && self.holds_work(chat) {
            work.push(crate::handoff::unnamed_work());
        }
        work
    }

    /// The tail of what a command `chat`'s harness left running has said so
    /// far, while it still lists it.
    pub async fn task_output_tail(&self, chat: &str, task: &str) -> Option<String> {
        self.runtime.core().sessions.background_task_output(chat, task).await.map(|output| output.text)
    }

    /// Whether a read-only run of `harness` keeps its read-only measure by
    /// the driver's own means ([`zeron_harness::Harness::holds_read_only`]);
    /// false for a harness the engine does not have.
    pub fn holds_read_only(&self, harness: &str) -> bool {
        zeron_engine::HarnessId::from_slug(harness).is_some_and(|id| self.runtime.core().registry.resolve(id).is_ok_and(|h| zeron_harness::Harness::holds_read_only(h.as_ref())))
    }

    /// Make a thread's next run start a fresh session of its harness in
    /// `folder`: the session it ran in is not resumed. End its processes
    /// first. For a thread that runs again from an edited message, or that is handed to
    /// another harness.
    pub fn start_fresh(&self, chat: &str, folder: &str, harness: &str) -> anyhow::Result<()> {
        let harness = zeron_engine::HarnessId::from_slug(harness).ok_or_else(|| anyhow::anyhow!("the engine knows no harness {harness}"))?;
        self.runtime.core().sessions.start_fresh(chat, folder, harness);
        Ok(())
    }

    /// Whether a turn of `harness` can start in this engine: the engine knows
    /// the harness, it is on this machine (an ACP agent is only once its
    /// adapter is added), and it resolves. Refused with why. Without this, a
    /// run of a harness the engine has not got is taken, and then dropped by
    /// the engine with no turn ever begun or ended.
    pub fn can_run(&self, harness: &str) -> anyhow::Result<()> {
        let id = zeron_engine::HarnessId::from_slug(harness).ok_or_else(|| anyhow::anyhow!("the engine knows no harness {harness}"))?;
        let registry = &self.runtime.core().registry;
        anyhow::ensure!(registry.is_registered(id), "the harness {harness} is not on this node: it is not installed or not added to the engine");
        registry.resolve(id).map(|_| ()).map_err(|err| anyhow::anyhow!("the harness {harness} cannot run on this node: {err}"))
    }

    /// A host's bare system job run on `harness` with no chat of the
    /// engine's ([`zeron_engine::BareRun`]): `key` is the node's own id for
    /// the job, which its run hook reads in place of a chat id.
    pub async fn run_bare(&self, harness: &str, key: &str, request: zeron_proto::RunRequest) -> anyhow::Result<zeron_engine::BareRun> {
        let id = zeron_engine::HarnessId::from_slug(harness).ok_or_else(|| anyhow::anyhow!("the engine knows no harness {harness}"))?;
        self.runtime.core().sessions.run_bare(id, key, request).await.map_err(|err| anyhow::anyhow!("{err}"))
    }

    /// A bare system job's harness started ahead of its input, as
    /// [`Engine::run_bare`] would run it; `None` where the harness keeps no
    /// standby.
    pub async fn open_bare_standby(&self, harness: &str, key: &str, request: zeron_proto::RunRequest) -> anyhow::Result<Option<zeron_engine::BareStandby>> {
        let id = zeron_engine::HarnessId::from_slug(harness).ok_or_else(|| anyhow::anyhow!("the engine knows no harness {harness}"))?;
        self.runtime.core().sessions.open_bare_standby(id, key, request).await.map_err(|err| anyhow::anyhow!("{err}"))
    }

    /// Whether an update of `harness` is accepted and not yet done: its runs
    /// wait for it.
    pub fn update_pending(&self, harness: &str) -> bool {
        zeron_engine::HarnessId::from_slug(harness).is_some_and(|id| self.runtime.core().registry.update_pending(id))
    }

    /// Each harness whose update is accepted from now on, as it is.
    pub fn updates_begun(&self) -> tokio::sync::broadcast::Receiver<zeron_engine::HarnessId> {
        self.runtime.core().registry.updates_begun()
    }

    /// The executable `harness`'s runs start, resolved (an update that
    /// swaps the CLI changes it), where the engine has one.
    pub fn cli_path(&self, harness: &str) -> Option<std::path::PathBuf> {
        let id = zeron_engine::HarnessId::from_slug(harness)?;
        let path = self.runtime.core().registry.resolve(id).ok()?.executable_path()?;
        Some(std::fs::canonicalize(&path).unwrap_or(path))
    }

    /// What the engine made of a command queued for a thread: `None` while
    /// it has not been taken up yet (or the engine shows no such command),
    /// else the verdict on it.
    pub fn command_outcome(&self, chat: &str, command: &str) -> anyhow::Result<Option<RunTaken>> {
        let handle = self.runtime.core().doc_host.open_local(chat)?;
        let commands = handle.doc().read_commands()?;
        Ok(commands.into_iter().find(|entry| entry.id == command).and_then(|entry| verdict(entry.status, entry.resolution)))
    }

    /// Whether the steer queued as `command` went into its thread's live
    /// runtime ([`began_live`]): `None` while the engine has not got to it.
    pub fn steer_began_live(&self, chat: &str, command: &str) -> anyhow::Result<Option<bool>> {
        let handle = self.runtime.core().doc_host.open_local(chat)?;
        let commands = handle.doc().read_commands()?;
        Ok(commands.into_iter().find(|entry| entry.id == command).and_then(|entry| began_live(entry.status, entry.resolution.as_deref())))
    }

    /// Whether the thread's agent has been sent the steer `message` as the
    /// prompt of the turn it is in, answered yet or not.
    pub fn steer_prompted(&self, chat: &str, message: &str) -> bool {
        self.runtime.core().sessions.steer_prompted(chat, message)
    }

    /// Take out of the engine's queue for a thread every row whose id `take`
    /// picks, under the lock every delivery of the queue takes: none of them
    /// begins a turn after this returns. The ids taken, in queue order.
    pub async fn drop_queued(&self, chat: &str, take: impl Fn(&str) -> bool) -> anyhow::Result<Vec<String>> {
        let taken = self.runtime.core().doc_host.drop_queued_where(chat, |row| take(&row.id)).await?;
        Ok(taken.into_iter().map(|row| row.id).collect())
    }

    /// Wait, at most `within`, until the engine has taken up the run queued
    /// as `command`. A run it refused (its harness could not be resolved, its
    /// session not started, its prompt not sent) is [`RunTaken::Refused`]
    /// with the engine's reason: the turn never began, and nothing will end
    /// it. One still waiting after `within` (held behind a running turn, or
    /// slow to start) is [`RunTaken::Pending`]: whoever asked watches it on.
    /// A `within` of zero does not look at all.
    pub async fn run_taken(&self, chat: &str, command: &str, within: Duration) -> RunTaken {
        self.run_taken_until(chat, command, within, &mut crate::staging::Stopped::never()).await
    }

    /// [`Self::run_taken`], given up on the moment its thread is stopped
    /// (`stopped`): the wait holds the thread's line, and the stop waits in
    /// that line behind it. Given up on, it is [`RunTaken::Pending`], as one
    /// whose `within` ran out: whoever asked watches it on.
    pub async fn run_taken_until(&self, chat: &str, command: &str, within: Duration, stopped: &mut crate::staging::Stopped) -> RunTaken {
        if within.is_zero() {
            return RunTaken::Pending;
        }
        let taken = poll_taken(|| self.command_outcome(chat, command), within, stopped).await;
        match &taken {
            Polled::Stopped => tracing::info!(chat, command, "the thread was stopped while the engine had not taken up a run: it is watched on"),
            Polled::Late => tracing::info!(chat, command, "the engine has not taken up a run yet: it is watched on"),
            Polled::Unread(err) => tracing::warn!(chat, command, error = %err, "what the engine made of a run could not be read: taken as begun"),
            Polled::Said(_) => {}
        }
        taken.into()
    }

    /// A stop of the thread came while the run queued as `command` (for
    /// message `message`) was still waiting for the engine: if it still is,
    /// the engine is told to drop it when it gets to it, so the stopped work
    /// never begins after the stop. True when it was still waiting. Taken up
    /// just ahead of that, nothing of the cancel is left to drop the message
    /// given again later ([`zeron_engine::DocHost::cancel_pending_prompt`]).
    pub fn cancel_waiting_run(&self, chat: &str, command: &str, message: &str) -> bool {
        self.runtime.core().doc_host.cancel_pending_prompt(chat, command, message).unwrap_or_else(|err| {
            tracing::warn!(chat, command, error = %err, "what the engine made of a run could not be read: not cancelled");
            false
        })
    }

    /// End a thread's processes. The thread stays. What they held open with
    /// the node goes with them ([`RunHook::processes_ended`]): a harness
    /// killed this way never says it is done with its tool sessions.
    pub async fn end_processes(&self, chat: &str) -> anyhow::Result<bool> {
        let since = std::time::Instant::now();
        let ended = self.runtime.core().sessions.terminate(chat).await?;
        self.hook.processes_ended(chat, since);
        Ok(ended)
    }

    /// Stop every run and save. About a second for each live thread. A turn
    /// this cuts stays cut: the engine is told not to begin it again by
    /// itself at its next start.
    pub async fn shutdown(&self) {
        self.socket.abort();
        self.refresh.abort();
        self.runtime.core().sessions.forgo_revival();
        self.runtime.shutdown().await;
    }

    /// [`Engine::shutdown`], all of it within `budget` (DUR-1): what does
    /// not end in time is let go, named in the log, for a process that is
    /// about to end ([`zeron_engine::EngineRuntime::shutdown_within`]).
    pub async fn shutdown_within(&self, budget: Duration) {
        self.socket.abort();
        self.refresh.abort();
        self.runtime.core().sessions.forgo_revival();
        self.runtime.shutdown_within(budget).await;
    }
}

// ---------------------------------------------------------------------------
// Standalone terminals: the engine's PTYs, in Pill's own types
// ---------------------------------------------------------------------------

/// A standalone terminal's PTY as the engine opened it
/// ([`Engine::open_terminal`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenedTerminal {
    pub id: String,
    /// The folder its shell started in.
    pub cwd: String,
    /// The shell's name (`zsh`, `bash`).
    pub shell: String,
    /// The engine answers the terminal's own queries beside the PTY.
    pub host_replies: bool,
}

/// One thing a terminal said ([`TerminalStream`]): output, numbered from 1,
/// in base64, or its shell's exit (its last).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PtyEvent {
    Data { seq: u64, data_b64: String },
    Exit { seq: u64, exit_code: i32, signal: Option<String> },
}

impl PtyEvent {
    pub fn seq(&self) -> u64 {
        match self {
            PtyEvent::Data { seq, .. } | PtyEvent::Exit { seq, .. } => *seq,
        }
    }
}

fn pty_event(event: zeron_proto::TerminalEvent) -> PtyEvent {
    match event {
        zeron_proto::TerminalEvent::Data { seq, data } => PtyEvent::Data { seq, data_b64: data },
        zeron_proto::TerminalEvent::Exit { seq, exit_code, signal } => PtyEvent::Exit { seq, exit_code, signal },
    }
}

/// A terminal's output, from the engine's window of it and then live
/// ([`Engine::subscribe_terminal`]). Ends after its exit, or when the
/// terminal is closed; dropping it leaves the shell running.
pub struct TerminalStream {
    rx: tokio::sync::mpsc::UnboundedReceiver<zeron_proto::TerminalEvent>,
}

impl TerminalStream {
    /// The next event, waiting for it; none once the stream has ended.
    pub async fn next(&mut self) -> Option<PtyEvent> {
        self.rx.recv().await.map(pty_event)
    }

    /// Every event that waits now, without waiting: the window's replay
    /// when taken at once.
    pub fn drain(&mut self) -> Vec<PtyEvent> {
        let mut events = Vec::new();
        while let Ok(event) = self.rx.try_recv() {
            events.push(pty_event(event));
        }
        events
    }
}

/// How a terminal stands ([`Engine::terminal_status`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PtyStatus {
    /// A program other than its shell is in its foreground.
    pub busy: bool,
    pub exited: bool,
    /// That program's process (Unix), when there is one.
    pub foreground: Option<u32>,
    /// Its shell's process (Unix), while it runs.
    pub shell: Option<u32>,
    /// The title its programs last set, as they said it.
    pub title: Option<String>,
    /// The folder of this machine a program last said it is in: only said,
    /// where the shell's process can be asked.
    pub folder: Option<String>,
}

/// Told of a viewer's input that was taken at once and then not written
/// ([`Engine::try_write_terminal_sequenced`]): its viewer, its number, why.
pub type TerminalInputFailed = zeron_engine::terminals::InputFailed;

/// What the engine refused with, in Pill's name.
fn terminal_error(err: zeron_engine::EngineError) -> String {
    crate::brand::pill_brand_text(&err.to_string())
}

impl Engine {
    /// A login shell (`shell`, or the machine's own) on a new PTY in `cwd`,
    /// `cols` × `rows`. It runs until [`Engine::close_terminal`], its exit,
    /// or the engine's end: no viewer need be attached.
    pub fn open_terminal(&self, cwd: &str, cols: u16, rows: u16, shell: Option<&str>) -> Result<OpenedTerminal, String> {
        let environment = std::collections::HashMap::from([("TERM_PROGRAM".to_owned(), "Pill".to_owned())]);
        let opened = self.runtime.core().terminals.open_with_shell_and_environment(cwd, cols, rows, shell, &environment).map_err(terminal_error)?;
        Ok(OpenedTerminal { id: opened.id, cwd: opened.cwd, shell: opened.shell, host_replies: opened.host_replies })
    }

    /// The terminal's output after `after_seq` (all the engine holds when
    /// none), then live. The engine answers the terminal's queries itself
    /// (`answers_itself` false): no viewer of it ever does.
    pub fn subscribe_terminal(&self, id: &str, after_seq: Option<u64>) -> Result<TerminalStream, String> {
        let rx = self.runtime.core().terminals.subscribe_viewer(id, after_seq, false).map_err(terminal_error)?;
        Ok(TerminalStream { rx })
    }

    /// Input a viewer numbered: written once, however often it comes (true
    /// when written now). Blocks while the PTY takes no more input: called
    /// off the async workers.
    pub fn write_terminal_sequenced(&self, id: &str, viewer: &str, seq: u64, bytes: &[u8]) -> Result<bool, String> {
        self.runtime.core().terminals.write_sequenced(id, viewer, seq, bytes).map_err(terminal_error)
    }

    /// [`Engine::write_terminal_sequenced`] where nothing has to be waited
    /// for: queued to be written at once, never blocking, so called on the
    /// async workers. What can't be taken now is given back whole for the
    /// blocking way; a write the PTY refuses later is told to `failed`.
    pub fn try_write_terminal_sequenced(&self, id: &str, viewer: String, seq: u64, bytes: Vec<u8>, failed: &TerminalInputFailed) -> Result<(), (String, Vec<u8>)> {
        self.runtime.core().terminals.try_write_sequenced(id, viewer, seq, bytes, failed)
    }

    pub fn resize_terminal(&self, id: &str, cols: u16, rows: u16) -> Result<(), String> {
        self.runtime.core().terminals.resize(id, cols, rows).map_err(terminal_error)
    }

    pub fn terminal_status(&self, id: &str) -> Result<PtyStatus, String> {
        let terminals = &self.runtime.core().terminals;
        let status = terminals.status(id).map_err(terminal_error)?;
        let foreground = if status.busy { terminals.foreground_process(id).map_err(terminal_error)? } else { None };
        let zeron_engine::terminals::Described { shell, title, folder } = terminals.described(id).map_err(terminal_error)?;
        Ok(PtyStatus { busy: status.busy, exited: status.exited, foreground, shell, title, folder })
    }

    /// End the shell and let go of its output.
    pub fn close_terminal(&self, id: &str) -> Result<(), String> {
        self.runtime.core().terminals.close(id).map_err(terminal_error)
    }
}

/// A thread's chat as the engine holds its config ([`Engine::chat_access`]):
/// the harness a run it builds from the chat (a steer that begins a turn)
/// starts in, and the sandbox and access its runs go under.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeldChat {
    pub harness: String,
    pub sandbox: String,
    pub access: String,
}

/// How a wait for the engine to take up a run ended ([`poll_taken`]).
#[derive(Debug)]
enum Polled {
    /// The engine said what it made of it.
    Said(RunTaken),
    /// Not taken up within the time given.
    Late,
    /// Its thread was stopped first.
    Stopped,
    /// What the engine made of it could not be read.
    Unread(anyhow::Error),
}

impl From<Polled> for RunTaken {
    fn from(polled: Polled) -> Self {
        match polled {
            Polled::Said(taken) => taken,
            Polled::Late | Polled::Stopped => RunTaken::Pending,
            Polled::Unread(_) => RunTaken::Taken,
        }
    }
}

/// How often a wait for the engine to take up a run looks.
const TAKEN_LOOKED_EVERY: Duration = Duration::from_millis(50);

/// Look (`look`) every [`TAKEN_LOOKED_EVERY`] until the engine says what it
/// made of a run, `within` runs out, or its thread is stopped (`stopped`):
/// a stop ends the wait at once, not at the next look. A `within` of zero
/// does not look at all.
async fn poll_taken(mut look: impl FnMut() -> anyhow::Result<Option<RunTaken>>, within: Duration, stopped: &mut crate::staging::Stopped) -> Polled {
    if within.is_zero() {
        return Polled::Late;
    }
    let by = tokio::time::Instant::now() + within;
    loop {
        match look() {
            Ok(Some(taken)) => return Polled::Said(taken),
            Ok(None) => {}
            Err(err) => return Polled::Unread(err),
        }
        if stopped.is_stopped() {
            return Polled::Stopped;
        }
        if tokio::time::Instant::now() >= by {
            return Polled::Late;
        }
        tokio::select! {
            () = tokio::time::sleep(TAKEN_LOOKED_EVERY) => {}
            () = stopped.wait() => return Polled::Stopped,
        }
    }
}

/// [`Engine::journal_tail`] for the journals in `journals`.
pub fn journal_tail_in(journals: &std::path::Path, chat: &str) -> Option<Option<u64>> {
    if chat.is_empty() || !chat.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_')) {
        return None;
    }
    match journals.join(format!("{chat}.jsonl")).symlink_metadata() {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Some(None),
        Err(_) => return None,
        Ok(meta) if !meta.is_file() => return None,
        Ok(_) => {}
    }
    let journal = zeron_engine::RunJournal::open(journals).ok()?;
    journal.last_event(chat).ok().map(|last| last.map(|(seq, _)| seq))
}

/// Whether `chat`'s journal in `journals` says a turn ended after `seq`. One
/// that cannot be read says none did.
fn ended_since(journals: &std::path::Path, chat: &str, seq: u64) -> bool {
    let Ok(journal) = zeron_engine::RunJournal::open(journals) else { return false };
    let Ok(events) = journal.events_rev(chat) else { return false };
    events.map_while(Result::ok).take_while(|(at, _)| *at > seq).any(|(_, event)| matches!(event, zeron_proto::AgentEvent::Done { .. }))
}

/// Removes the journals (and their marks) of `chats`, before the engine is
/// put together.
fn forget_journals(journals: &std::path::Path, chats: &[String]) {
    if chats.is_empty() {
        return;
    }
    let journal = match zeron_engine::RunJournal::open(journals) {
        Ok(journal) => journal,
        Err(err) => {
            tracing::warn!(error = %err, "the engine's journals could not be opened: an earlier system job's may be left");
            return;
        }
    };
    for chat in chats {
        if let Err(err) = journal.discard(chat) {
            tracing::warn!(%chat, error = %err, "an earlier system job's journal could not be removed");
        }
    }
}

/// A turn that a crash or a stop of the node cut is not begun again by the
/// engine: whether it runs again is the hub's to say, through its queue like
/// any turn. Left alone, the engine brings such a turn back at its next
/// start. It does not when a person had stopped the turn, and it keeps that
/// as a mark beside the thread's journal. So every thread whose journal ends
/// in the middle of a turn, and every thread a stop marked for bringing
/// back, is given that mark before the engine is put together. The engine
/// then closes each as interrupted, says why, and starts nothing.
///
/// Gives how many threads were marked.
fn keep_cut_turns_cut(journals: &std::path::Path) -> usize {
    let journal = match zeron_engine::RunJournal::open(journals) {
        Ok(journal) => journal,
        Err(err) => {
            tracing::warn!(error = %err, "the engine's journals could not be opened: a cut turn may be begun again by the engine");
            return 0;
        }
    };
    let mut cut: Vec<String> = match journal.stale_sessions() {
        Ok(cut) => cut,
        Err(err) => {
            tracing::warn!(error = %err, "the engine's journals could not be read: a cut turn may be begun again by the engine");
            Vec::new()
        }
    };
    cut.extend(journal.shutdown_interrupts().unwrap_or_default().into_iter().map(|(chat, _)| chat));
    cut.sort();
    cut.dedup();
    for chat in &cut {
        journal.note_user_stop(chat);
    }
    cut.len()
}

/// How many idle warm sessions memory relief asks to go at once
/// ([`Engine::relieve_memory`]).
pub const MEMORY_RELIEF_MOST: usize = 4;

// --- the calls of the local protocol the node uses --------------------------

pub const CALL_CHANGE: &str = methods::MUTATE;
pub const CALL_COMMAND: &str = methods::QUEUE_COMMAND;
pub const CALL_HARNESSES: &str = methods::LIST_HARNESSES;
pub const CALL_INSTALL: &str = methods::INSTALL_HARNESS;
/// A harness's own sign-in on this machine: started, asked how it stands, called off.
pub const CALL_SIGN_IN: &str = methods::START_AGENT_LOGIN;
pub const CALL_SIGN_IN_POLL: &str = methods::POLL_AGENT_LOGIN;
pub const CALL_SIGN_IN_CANCEL: &str = methods::CANCEL_AGENT_LOGIN;
/// What a checkout changed: since a chat's turn began, against a branch's base, or all not committed.
pub const CALL_CHECKOUT_DIFF: &str = methods::GET_CHECKOUT_DIFF;
pub const CALL_UPDATE_POLICY: &str = methods::SET_HARNESS_UPDATE_POLICY;
/// Marks a chat's background tasks waited on (or not), so its thread shows Waiting until they end.
pub const CALL_AWAIT_BACKGROUND: &str = methods::AWAIT_BACKGROUND;
pub const WATCH_TRANSCRIPT: &str = methods::WATCH_DOC_MESSAGES;
pub const WATCH_THREADS: &str = methods::WATCH_CHATS;
pub const WATCH_SESSIONS: &str = methods::WATCH_SESSIONS;
pub const WATCH_HARNESS_VERSIONS: &str = methods::WATCH_HARNESS_UPDATES;

// --- the run journal ---------------------------------------------------------

/// A thread's run journal: every event of its agent in order, each with the
/// engine's own number. It holds no message a person or another thread sent.
pub struct Journal {
    chat: String,
    sessions: zeron_engine::SessionsEngine,
    replay: VecDeque<(u64, Value)>,
    /// Always `Some` while the journal lives; taken on drop, so the engine's
    /// per-chat channel has one reader fewer before it is asked to let go.
    live: Option<broadcast::Receiver<zeron_engine::JournaledEvent>>,
    last: u64,
    starts: Starts,
}

/// What a journal held as it was read, and its events from then on.
type ReadJournal = (VecDeque<(u64, Value)>, broadcast::Receiver<zeron_engine::JournaledEvent>);

impl Drop for Journal {
    fn drop(&mut self) {
        // Fields drop after this body: release the reader first, or the
        // engine would still count it and keep the chat's channel.
        drop(self.live.take());
        self.sessions.prune_idle_hub(&self.chat);
    }
}

impl Journal {
    /// What `chat`'s journal holds after `after`, and what comes from now on.
    /// A fresh session that began before anyone listened is timed here, as it
    /// is read and not as its event is handed on: that may be later, or never
    /// ([`Journal::pass_over_leading`]).
    fn read(sessions: &zeron_engine::SessionsEngine, starts: &Starts, chat: &str, after: u64) -> Result<ReadJournal, zeron_engine::EngineError> {
        let (replay, live) = sessions.subscribe(chat, after)?;
        for event in &replay {
            starts.note(chat, event, true);
        }
        Ok((replay.into_iter().map(|e| (e.seq, event_json(&e.event))).collect(), live))
    }

    /// Pass over the events at the head of what was already written when
    /// this journal was opened, for as long as `skip` holds of each, and
    /// stop at the first it does not: none past it, and nothing that comes
    /// live. The number of the last one passed over, if any.
    pub fn pass_over_leading(&mut self, skip: impl Fn(&Value) -> bool) -> Option<u64> {
        pass_over_leading(&mut self.replay, &mut self.last, skip)
    }

    /// Whether all that was already written when this journal was opened (or
    /// read again, after falling behind) has been read.
    pub fn caught_up(&self) -> bool {
        caught_up(&self.replay, self.last)
    }

    /// Where a fresh session the transcript says began now belongs among
    /// the events still to be read of what was already written, or `None`
    /// once there are none ([`FreshAt`]).
    pub(crate) fn fresh_at(&self) -> Option<FreshAt> {
        fresh_at(&self.replay, self.last)
    }

    /// The next event and its number. `None` when the engine has gone.
    pub async fn next(&mut self) -> Option<(u64, Value)> {
        loop {
            if let Some((seq, event)) = self.replay.pop_front() {
                if seq > self.last {
                    self.last = seq;
                    return Some((seq, event));
                }
                continue;
            }
            let live = self.live.as_mut()?;
            match live.recv().await {
                Ok(event) => {
                    if event.seq > self.last {
                        self.last = event.seq;
                        self.starts.note(&self.chat, &event, false);
                        return Some((event.seq, event_json(&event.event)));
                    }
                }
                // The reader fell behind the engine's buffer. Nothing is
                // lost: the journal is a file, read again from where we were.
                Err(broadcast::error::RecvError::Lagged(_)) => {
                    match Self::read(&self.sessions, &self.starts, &self.chat, self.last) {
                        Ok((replay, live)) => {
                            self.replay = replay;
                            self.live = Some(live);
                        }
                        Err(err) => {
                            tracing::warn!(chat = %self.chat, error = %err, "journal: could not read again after falling behind");
                            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                        }
                    }
                }
                Err(broadcast::error::RecvError::Closed) => return None,
            }
        }
    }
}

/// [`Journal::pass_over_leading`] over its replayed events, read from
/// after `last` (raised to each one passed over).
pub(crate) fn pass_over_leading(replay: &mut VecDeque<(u64, Value)>, last: &mut u64, skip: impl Fn(&Value) -> bool) -> Option<u64> {
    let mut passed = None;
    while let Some((seq, event)) = replay.front() {
        if *seq <= *last {
            replay.pop_front();
            continue;
        }
        if !skip(event) {
            break;
        }
        *last = *seq;
        passed = Some(*seq);
        replay.pop_front();
    }
    passed
}

/// [`Journal::caught_up`] over its replayed events, read up to `last`.
pub(crate) fn caught_up(replay: &VecDeque<(u64, Value)>, last: u64) -> bool {
    replay.back().is_none_or(|(seq, _)| *seq <= last)
}

/// Where in a journal still being read a fresh session began: the engine
/// clears its context figure as a run with nothing to resume starts, before
/// that run's `sessionStarted` is written.
///
/// The journal cannot say whether the last `sessionStarted` is that run's
/// or an older one's, its own still to come: a run that ended with no
/// figure reads the same either way. With an older one unread it is taken
/// for the fresh session's, so a compaction the older run said with no
/// after still waits, and may take the fresh session's first figure for it.
/// Any `null` frame between that `sessionStarted` being read and the
/// figure lets it go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FreshAt {
    /// Just before this event, the last unread `sessionStarted`.
    Before(u64),
    /// After all that was already written: its `sessionStarted` is still to
    /// come.
    End,
}

/// [`Journal::fresh_at`] over its replayed events, read up to `last`.
pub(crate) fn fresh_at(replay: &VecDeque<(u64, Value)>, last: u64) -> Option<FreshAt> {
    if caught_up(replay, last) {
        return None;
    }
    let started = replay.iter().rev().take_while(|(seq, _)| *seq > last).find(|(_, event)| event.get("type").and_then(Value::as_str) == Some("sessionStarted"));
    Some(started.map_or(FreshAt::End, |(seq, _)| FreshAt::Before(*seq)))
}

fn event_json(event: &zeron_proto::AgentEvent) -> Value {
    serde_json::to_value(event).unwrap_or(Value::Null)
}

// --- the run hook ------------------------------------------------------------

/// What the engine puts before a prompt it carries the conversation so far
/// in, for a fresh session ([`zeron_engine`]'s history replay):
/// `<conversation>`, the messages as a JSON array (on one line as written;
/// a link's payload decoded before `prepare` may break it), then
/// `</conversation>` and the prompt as it was.
const CARRIED_OPEN: &str = "<conversation>\n";
const CARRIED_CLOSE: &str = "\n</conversation>\n\n";

/// Where a prompt that carries the conversation so far before it opens
/// that block and where the prompt as it was begins (the byte after the
/// block's close), or None for one that carries none: the block opens on a
/// JSON array and runs to its close, newlines inside it or not.
fn carried_end(prompt: &str) -> Option<(usize, usize)> {
    let open = prompt.find(CARRIED_OPEN)?;
    let body = open + CARRIED_OPEN.len();
    if !prompt[body..].starts_with('[') {
        return None;
    }
    let close = body + prompt[body..].find(CARRIED_CLOSE)?;
    Some((open, close + CARRIED_CLOSE.len()))
}

/// What says the tools' `note` in a prompt: its first line, then the start
/// of its second (a schema's bullet, ``- ` ``), at the start of a
/// paragraph. A message that quotes only its first line, or quotes it
/// mid-paragraph, does not say it.
fn lazy_note_anchor(note: &str) -> String {
    let mut lines = note.lines();
    let first = lines.next().unwrap_or_default().trim_end();
    match lines.next() {
        Some(second) => format!("{first}\n{}", second.chars().take(3).collect::<String>()),
        None => first.to_owned(),
    }
}

/// Whether `text` holds `anchor` at the start of a paragraph: at its start
/// or after a blank line.
fn says_at_paragraph(text: &str, anchor: &str) -> bool {
    text.match_indices(anchor).any(|(at, _)| at == 0 || text[..at].ends_with("\n\n"))
}

/// Whether `prompt` says the tools' `note` outside any conversation the
/// engine carries in it ([`lazy_note_anchor`] at a paragraph's start), so
/// one the node's turn put there is found, and a copy quoted in the
/// carried history (clipped, or not), or a first line quoted in a message,
/// is not.
fn says_lazy_note(prompt: &str, note: &str) -> bool {
    let anchor = lazy_note_anchor(note);
    if anchor.trim().is_empty() {
        return true;
    }
    match carried_end(prompt) {
        Some((open, end)) => says_at_paragraph(&prompt[..open], &anchor) || says_at_paragraph(&prompt[end..], &anchor),
        None => says_at_paragraph(prompt, &anchor),
    }
}

/// Puts the tools' `note` in a fresh session's `prompt` where it does not
/// say it already ([`says_lazy_note`]): before the prompt as it was, after
/// any conversation the engine carries, as the node's turn would. Never
/// before a native command (which would make it model input). True when
/// the session starts told: put in here, or there before. The same for a
/// prompt prepared twice.
fn lazy_note_into(prompt: &mut String, note: &str, harness: zeron_engine::HarnessId) -> bool {
    if note.trim().is_empty() || zeron_engine::sessions::native_command(prompt, harness) {
        return false;
    }
    if says_lazy_note(prompt, note) {
        return true;
    }
    let at = carried_end(prompt).map_or(0, |(_, end)| end);
    prompt.insert_str(at, &format!("{note}\n\n"));
    true
}

/// Has Node.js load the harness's compiled code from `cache`
/// ([`crate::harness_tools::compile_cache_for`]), where the run says nothing
/// of its own about that. Only for a run with an MCP server: the bridge Pi
/// reaches one by is what keeps the variable from the agent's commands.
fn compile_cache_into(request: &mut zeron_proto::RunRequest, cache: &std::path::Path) {
    use crate::harness_install::COMPILE_CACHE_VAR;
    use crate::harness_tools::{COMPILE_CACHE_MARK, NO_COMPILE_CACHE_VAR};
    let said = [COMPILE_CACHE_VAR, NO_COMPILE_CACHE_VAR].iter().any(|name| request.env.contains_key(*name));
    if said || request.extra_mcp.is_empty() {
        return;
    }
    for name in [COMPILE_CACHE_VAR, COMPILE_CACHE_MARK] {
        request.env.insert(name.to_owned(), cache.to_string_lossy().into_owned());
    }
}

/// Whether a run's HTTP MCP server was ever dropped for a harness that
/// cannot reach one ([`Hooked`]'s `prepare`): said once per node.
static HTTP_DROPPED_SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) struct Hooked {
    hook: Arc<dyn RunHook>,
    /// Where each chat's run says whether its agent may wait on background
    /// work ([`Engine::waits_on_background`]).
    waking: Waking,
    /// The fresh sessions being started, for their [`Journal`] to say how
    /// long each took.
    starts: Starts,
    /// The engine's folder of run journals, where there is one ([`Start::after`]).
    journals: Option<PathBuf>,
}

impl Hooked {
    #[cfg(test)]
    pub(crate) fn new(hook: Arc<dyn RunHook>) -> Self {
        Self { hook, waking: Waking::default(), starts: Starts::default(), journals: None }
    }
}

#[async_trait::async_trait]
impl RunEnvironment for Hooked {
    async fn prepare(
        &self,
        harness: zeron_engine::HarnessId,
        chat_id: Option<&str>,
        request: &mut zeron_proto::RunRequest,
    ) -> Result<(), String> {
        self.prepare_inner(harness, chat_id, request).await.map(|_| ())
    }

    async fn prepare_with_report(
        &self,
        harness: zeron_engine::HarnessId,
        chat_id: Option<&str>,
        request: &mut zeron_proto::RunRequest,
    ) -> Result<zeron_engine::registry::PreparedRun, String> {
        self.prepare_inner(harness, chat_id, request).await
    }

    async fn credential(&self, harness: zeron_engine::HarnessId, chat_id: Option<&str>) -> Option<String> {
        let harness = serde_json::to_value(harness).ok().and_then(|v| v.as_str().map(str::to_owned))?;
        // A harness that never reaches the gateway has none: no blocking task for it.
        if !self.hook.has_run_fingerprint(&harness) {
            return None;
        }
        let (hook, chat) = (self.hook.clone(), chat_id.map(str::to_owned));
        // Read from the node's store and settings: never on the runtime's own threads.
        tokio::task::spawn_blocking(move || hook.run_fingerprint(&harness, chat.as_deref())).await.ok().flatten()
    }

    fn verification_action(&self, chat_id: &str, action: &zeron_proto::VerificationAction) {
        // Asked now, while the process it is said of is the thread's.
        if !self.hook.may_ask_to_verify(chat_id) {
            return;
        }
        let (hook, chat, action) = (self.hook.clone(), chat_id.to_owned(), action.clone());
        // Whose chat it is, is read from the node's store: never on the
        // runtime's own threads. Not waited for: the turn's end is not held
        // back for it.
        tokio::task::spawn_blocking(move || hook.verification_action(&chat, &action));
    }
}

impl Hooked {
    /// [`RunEnvironment::prepare`], saying which of the thread's MCP servers
    /// the run goes without (none for a bare run: it is given no tool at all).
    async fn prepare_inner(
        &self,
        harness: zeron_engine::HarnessId,
        chat_id: Option<&str>,
        request: &mut zeron_proto::RunRequest,
    ) -> Result<zeron_engine::registry::PreparedRun, String> {
        let began = std::time::Instant::now();
        let harness_id = harness;
        let harness = serde_json::to_value(harness)
            .ok()
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_default();
        let speaks_http = crate::node::speaks_http_mcp(&harness);
        // The hook writes files (a harness's home, a project's skills copied
        // into the working folder): never on the runtime's own threads, so
        // other runs, and everything else the node does, go on meanwhile.
        let (hook, chat, journals) = (self.hook.clone(), chat_id.map(str::to_owned), self.journals.clone());
        // Whether the harness starts its session afresh is settled by now:
        // the engine put the session it resumes, if any, in the request.
        let fresh = request.resume.is_none();
        let named = harness.clone();
        let (mut extras, lazy_note, compile_cache, journaled) = tokio::task::spawn_blocking(move || {
            if let Some(chat) = chat.as_deref().filter(|_| fresh) {
                hook.fresh_session(chat);
            }
            let extras = hook.before_run(&named, chat.as_deref())?;
            // A fresh session of a lazy harness (Antigravity), the engine's
            // own replacement of one it retired included: its tools' note,
            // to be told in this run's prompt ([`lazy_note_into`]).
            let bare = extras.no_tools || extras.bare_system_prompt.is_some();
            let note = chat.as_deref().filter(|_| fresh && !bare && crate::lazy_tools::lazy(&named)).and_then(|chat| hook.lazy_tools_note(&named, chat));
            let bin = std::env::var_os(crate::harness_install::MANAGED_HARNESS_BIN_VAR).filter(|bin| !bin.is_empty()).map(PathBuf::from);
            let compile_cache = crate::harness_tools::compile_cache_for(&named, bin.as_deref(), &|name: &str| std::env::var_os(name));
            let journaled = match (chat.as_deref().filter(|_| fresh), journals) {
                (Some(chat), Some(journals)) => journal_tail_in(&journals, chat).map(Option::unwrap_or_default),
                _ => Some(0),
            };
            Ok::<_, String>((extras, note, compile_cache, journaled))
        })
        .await
        .map_err(|err| format!("the run could not be prepared: {err}"))??;
        let before_run = began.elapsed();
        let bare = extras.no_tools || extras.bare_system_prompt.is_some();
        // The engine asks for its own server ("zeron") only beside an agent
        // its runtime wakes as background work ends (Claude Code, Muse): that
        // is read here, before the server goes, and the node's own server
        // offers the one tool it served (`wait_on_background`) instead. A
        // system job's run waits on nothing.
        let waits = !bare && request.mcp.as_ref().is_some_and(zeron_proto::McpServer::waits_on_background);
        // No run of any thread ever starts the engine's own server.
        request.mcp = None;
        // A system job's run reaches no tool at all: not a plugin's, not one
        // the node carries. A run in an Isolated VM is given no plugin's
        // either: each is a program of this machine's.
        let in_vm = extras.env.contains_key(zeron_harness::ISOLATED_VM_ENV);
        if bare || in_vm {
            request.extra_mcp.clear();
        }
        if let Some(chat) = chat_id {
            self.waking.set(chat, waits);
        }
        // Set here alone, by the host: it never rides the command plane.
        request.bare_system_prompt = extras.bare_system_prompt.clone();
        // A read-only consult's marks ([`zeron_harness::claude::READ_ONLY_CONSULT_ENV`],
        // [`zeron_harness::codex::READ_ONLY_CONSULT_ENV`]) come from the
        // node's own extras for such a run alone (`Shared::before_read_only_run`),
        // never from anything already in the request.
        request.env.remove(zeron_harness::claude::READ_ONLY_CONSULT_ENV);
        request.env.remove(zeron_harness::codex::READ_ONLY_CONSULT_ENV);
        // So is a thread's own folder of skills ([`zeron_harness::EXTRA_SKILL_DIRS_ENV`]).
        request.env.remove(zeron_harness::EXTRA_SKILL_DIRS_ENV);
        // So is a warm consult's kept-session mark ([`zeron_harness::KEEP_SESSION_ENV`],
        // `Shared::before_ephemeral_run` / `before_read_only_run`).
        request.env.remove(zeron_harness::KEEP_SESSION_ENV);
        // So are the servers added in a VM to Muse Code's own
        // ([`zeron_harness::muse::GUEST_SERVERS_ENV`]).
        request.env.remove(zeron_harness::muse::GUEST_SERVERS_ENV);
        // So is the Isolated VM the run is in ([`zeron_harness::ISOLATED_VM_ENV`]):
        // a driver starts less there, and takes the host's word for the rest.
        request.env.remove(zeron_harness::ISOLATED_VM_ENV);
        // Host access ([`zeron_harness::acp::ANTIGRAVITY_HOST_ACCESS_ENV`])
        // likewise: granted only by the node's own extras for a thread's run
        // (`Shared::before_run`), never carried in by a request.
        request.env.remove(zeron_harness::acp::ANTIGRAVITY_HOST_ACCESS_ENV);
        // So is the git folder outside a thread's worktree that it is vouched
        // to be of ([`zeron_harness::codex::VOUCHED_GIT_DIR_ENV`]).
        request.env.remove(zeron_harness::codex::VOUCHED_GIT_DIR_ENV);
        // So is the word that the node set Node.js's compile cache.
        request.env.remove(crate::harness_tools::COMPILE_CACHE_MARK);
        // So is the program a harness is started by: the node names one only
        // for a run in an Isolated VM, the launcher that puts it there
        // (`crate::vm::VmManager::env_for`). Any other would start in its place.
        // And so is where Codex Security is in that VM
        // ([`zeron_harness::codex_security::GUEST_INSTALL_ENV`]).
        crate::vm::exec::without_programs(&mut request.env);
        if !extras.env.contains_key(zeron_harness::ISOLATED_VM_ENV) {
            crate::vm::exec::without_programs(&mut extras.env);
        }
        request.env.extend(extras.env);
        // The node's own secrets reach no harness and no tool server, even
        // if a setting names them: what a harness can read it can send to
        // its model. The node's own environment no longer has them either.
        for name in crate::node::SECRET_VARS {
            request.env.remove(*name);
        }
        // Only the node marks a server's tools approved in every access
        // mode, and only its own computer use: a plugin's server, or any
        // other, never carries the mark, whatever it was given. So too with
        // calls in parallel, which only the node's own server is known to
        // take safely.
        for server in &mut request.extra_mcp {
            server.env.remove(zeron_harness::approval::PRE_APPROVED_MCP_ENV);
            server.supports_parallel_tool_calls = false;
        }
        // A run that may only read is never given computer use: the
        // desktop can write files and drive any app.
        let read_only = request.sandbox == zeron_proto::SandboxLevel::ReadOnly;
        request.extra_mcp.extend(extras.tool_servers.into_iter().filter(|_| !bare && !in_vm).filter(|server| !(read_only && server.name == pill_proto::cua::CUA_SERVER)).map(|server| {
            let mut env: BTreeMap<String, String> =
                server.env.into_iter().filter(|(name, _)| !crate::node::SECRET_VARS.contains(&name.as_str())).collect();
            if server.name != pill_proto::cua::CUA_SERVER {
                env.remove(zeron_harness::approval::PRE_APPROVED_MCP_ENV);
            }
            // The node's own server says it offers `wait_on_background` as
            // the engine's said it, so a harness that tells its model when
            // to call it (Claude Code) sees it is there.
            if let Some(chat) = chat_id.filter(|_| waits && server.name == crate::tools::SERVER) {
                env.insert(zeron_proto::McpServer::CHAT_ID_ENV.to_owned(), chat.to_owned());
                env.insert(zeron_proto::McpServer::WAITS_ON_BACKGROUND_ENV.to_owned(), "1".to_owned());
            }
            // A server reached over HTTP sends only its own headers: never
            // one the node keeps secret, whatever a setting names.
            let headers = server.headers.into_iter().filter(|(name, _)| !crate::node::SECRET_VARS.iter().any(|secret| secret.eq_ignore_ascii_case(name))).collect();
            let supports_parallel_tool_calls = server.supports_parallel_tool_calls && server.name == crate::tools::SERVER;
            zeron_proto::McpServer { name: server.name, command: server.command, args: server.args, env, url: server.url, headers, supports_parallel_tool_calls }
        }));
        // Every server the harness starts is told from what its turns start,
        // and a launcher passes that on to the server it starts: a Stop
        // leaves it be ([`crate::process::left_by_turn`]).
        for server in request.extra_mcp.iter_mut().filter(|server| server.url.is_none()) {
            server.env.insert(crate::process::TOOL_SERVER.to_owned(), "1".to_owned());
        }
        // A server reached over HTTP goes only to a harness that speaks HTTP
        // MCP itself ([`crate::node::speaks_http_mcp`]): any other driver
        // would spell it as a command to start, an empty one. The node never
        // gives one to another harness; whatever would is dropped here, and
        // said once.
        if !speaks_http {
            let before = request.extra_mcp.len();
            request.extra_mcp.retain(|server| server.url.is_none());
            if request.extra_mcp.len() < before && !HTTP_DROPPED_SAID.swap(true, std::sync::atomic::Ordering::Relaxed) {
                tracing::warn!(harness = %harness, dropped = before - request.extra_mcp.len(), "an MCP server reached over HTTP was meant for a harness that starts its servers as commands: it is left out of the run");
            }
        }
        if let Some(cache) = compile_cache.filter(|_| !in_vm) {
            compile_cache_into(request, &cache);
        }
        if extras.model.is_some() {
            request.model = extras.model;
        }
        if extras.reasoning.is_some() {
            request.reasoning = extras.reasoning;
        }
        // Hill-Climb Wave 12A: a fresh session of a lazy harness is told its
        // tools' note in its first run, once, however it began (the node's
        // turn told it already; the engine's replacement of a session it
        // retired mid-turn was not), and the resets its turn counts are
        // absorbed. A native command is never put behind anything.
        if let (Some(note), Some(chat)) = (lazy_note.as_deref(), chat_id)
            && lazy_note_into(&mut request.prompt, note, harness_id)
        {
            let (hook, chat) = (self.hook.clone(), chat.to_owned());
            if let Err(err) = tokio::task::spawn_blocking(move || hook.lazy_note_credit(&chat)).await {
                tracing::warn!(error = %err, "a fresh session's tools' note was told, but its turn's resets were not set to be absorbed");
            }
        }
        if let Some(chat) = chat_id {
            // A start whose journal could not be read is not timed: an older
            // run's event could be taken for its own.
            let (fresh, after) = (fresh && journaled.is_some(), journaled.unwrap_or_default());
            let http_servers = request.extra_mcp.iter().filter(|server| server.url.is_some()).count();
            let ready = std::time::Instant::now();
            let start = Start { harness, before_run, mcp_setup: ready.saturating_duration_since(began + before_run), http_servers, started_servers: request.extra_mcp.len() - http_servers, ready, after };
            self.starts.set(chat, fresh.then_some(start));
        }
        Ok(zeron_engine::registry::PreparedRun { omitted_mcp: if bare { Vec::new() } else { extras.omitted_tool_servers }, credential: extras.run_fingerprint })
    }
}

// --- the door ----------------------------------------------------------------

/// The engine's local socket, served by the node.
///
/// The engine's own tool server (the `mcp` bridge process, [`tool_bridge`])
/// dials this socket. No thread's run starts that bridge any longer (the run
/// hook drops it), but whatever does start it, and any other client of the
/// socket, still passes through here. Three things are put right here, with
/// no change to the engine.
///
/// **The hub decides a run one thread's agent starts in another.** A helper
/// is a thread like any other. So the first prompt an agent gives a thread
/// it made, and any later prompt, into a turn that runs too, waits here until
/// the hub has said whether it may start ([`StartGate`]): one for a thread
/// that holds its token, only whether the thread that asks is still this
/// machine's to ask for. Refused, or not answered in time, the call fails with
/// the reason, which the agent reads as the error of its tool, and a thread
/// made for the run is taken out of the engine again.
///
/// An agent's answer to what another thread asks, a yes to an approval among
/// them, and its stop of another's turn wait here the same way ([`Act`]): what
/// a thread left behind on a machine it moved from does neither. They ask for
/// no leave, only for that word. An agent can send a thread no other command;
/// what else it may change of one (`Mutate`: its name, whether it is archived
/// or seen, a new one with no run) starts, answers and stops nothing, is kept
/// by this engine alone, and passes. So does all the person's own side sends.
///
/// **A helper's answer comes back once.** The engine writes a header on
/// every prompt one thread's agent sends another, which tells the receiver
/// to answer with a message (`agent_message` in
/// `crates/proto/src/agent_messages.rs`; written for a new thread's first
/// prompt by the engine's own gate, `agent_gate` in
/// `crates/engine/src/rpc/agent_gate.rs`, and for a later message by
/// `attribute` in `crates/mcp/src/tools.rs`). The tool that starts a thread,
/// told to wait, also returns the new thread's reply as its own result
/// (`create_chat` and `await_pending_turn` in `crates/mcp/src/tools.rs`). A
/// helper that does both answers twice, the second answer starts a new turn
/// in its parent, and two harnesses have been seen answering each other in a
/// loop. So for a helper one path is kept, the tool's result:
///
/// - a helper's task is given a header of ours, which says its answer goes
///   back by itself. The engine's gate writes its own header on what an
///   agent sends unless the sender is the receiver, so the task is passed
///   on in the helper's own name. The gate still sets the run as the
///   helper's thread is set, and caps it at the helper's own access;
/// - a message from a helper to the thread that started it is refused, with
///   the reason.
///
/// Threads that are not helpers are left alone.
///
/// **An answer is a message once the run that asked is gone.** An agent's
/// answer to a run that waits on it is held only for the hub's word on who
/// asks ([`Act::Answer`]). With that run gone, the engine would begin a turn
/// with it, so it is then held as a message is: where it could begin one, that
/// is. To a question no longer open, or with no words in it, it is refused, and
/// the hub not asked. The run may also end while the hub is asked, or between
/// here and there: what goes on as an answer says it is for that run alone
/// (`onlyIfAsking`), and the engine refuses it after.
///
/// **No thread runs without a title.** The engine spends a model request of
/// its own to name an untitled thread on its first run. A thread about to run
/// with no title is given one from its prompt first.
struct Door {
    inner: Arc<dyn RpcService>,
    workspace: zeron_engine::workspace_host::WorkspaceHost,
    sessions: zeron_engine::SessionsEngine,
    docs: zeron_engine::DocHost,
    gate: Arc<dyn StartGate>,
}

/// What a helper is told in place of "reply with a message".
const HELPER_PREFIX: &str = "[Task from thread ";
const HELPER_SUFFIX: &str = ". Your final answer goes back to it by itself when your turn ends: do not send it a message.]\n\n";
/// What the agent that asked reads when the run it wanted was not allowed.
const NOT_STARTED: &str = "The other thread was not started: ";
/// The same, where it was to be answered.
const NOT_ANSWERED: &str = "The other thread's question was not answered: ";
/// The same, where it was to be stopped.
const NOT_STOPPED: &str = "The other thread was not stopped: ";
/// Why no run starts in a thread the engine has no row of that it can read.
const NOT_LISTED: &str = "this machine has no such thread, or could not read it";
/// Why an answer begins no run where what it answers is not open.
const NOT_ASKED: &str = "that question is no longer open there (it was answered or closed, or never asked)";
/// Why an answer begins no run where its thread could not be opened to look.
const NOT_OPENED: &str = "this machine could not open that thread to see what it asks";
/// Why an answer with nothing in it begins no run.
const NO_WORDS: &str = "the answer has no words in it";
/// How long a thread that was not started may take to leave the engine's list.
const GONE_FROM_LIST: std::time::Duration = std::time::Duration::from_secs(5);

/// What the agent that asked for another thread is told when it may not start.
pub fn not_started_text(reason: &str) -> String {
    format!("{NOT_STARTED}{reason}")
}
const HELPER_REFUSAL: &str = "This thread's final answer goes back by itself to the thread that started it when the turn ends. Put the answer in your reply and do not send it as a message.";

enum Verdict {
    Pass,
    /// A helper's task, under our header.
    Task(String),
    Refuse,
}

impl Door {
    /// The thread that started `chat`, when `chat` is a helper.
    fn started_by(&self, chat: &str) -> Option<String> {
        let row = self.workspace.chat(chat).ok().flatten()?;
        matches!(row.child_kind, Some(zeron_proto::ChildKind::Subagent))
            .then_some(row.parent_chat_id)
            .flatten()
    }

    /// The thread whose agent is asking, when the call comes from an
    /// agent's tool bridge.
    fn asking() -> Option<String> {
        match zeron_rpc::caller() {
            zeron_rpc::Caller::Agent { chat } => chat,
            _ => None,
        }
    }

    /// What to do with `text` on its way to the thread `target`. The sender
    /// is the thread a header in the text names, or else the one asking.
    fn between_threads(&self, target: &str, text: &str, asking: Option<&str>) -> Verdict {
        let (sender, title, body) = match zeron_proto::agent_messages::agent_message_sender(text) {
            Some((sender, body)) => (sender.chat_id, Some(sender.title), body),
            None => match asking {
                Some(asking) => (asking.to_owned(), None, text),
                None => return Verdict::Pass,
            },
        };
        if sender == target {
            return Verdict::Pass;
        }
        if self.started_by(target).as_deref() == Some(sender.as_str()) {
            let title = title
                .or_else(|| self.workspace.chat(&sender).ok().flatten().and_then(|row| row.title))
                .map(|title| title.replace(['[', ']', '\n'], " "))
                .filter(|title| !title.trim().is_empty())
                .unwrap_or_else(|| sender.chars().take(8).collect());
            return Verdict::Task(format!("{HELPER_PREFIX}{}{HELPER_SUFFIX}{body}", title.trim()));
        }
        if self.started_by(&sender).as_deref() == Some(target) {
            return Verdict::Refuse;
        }
        Verdict::Pass
    }

    /// Hold `asker`'s answer to what `target` asks until the hub has allowed it.
    /// Where a run waits on it, as an answer, for that run alone: it may end
    /// while the hub is asked. Where the run that asked is gone, the engine would
    /// begin a turn with it, so as a run.
    async fn answer_allowed(&self, asker: &str, target: &str, params: &mut Value) -> Result<(), RpcError> {
        let Some(command) = params.get_mut("command").and_then(Value::as_object_mut) else {
            return Ok(());
        };
        // The door's to say, never the agent's.
        command.remove("onlyIfAsking");
        if asker == target {
            return Ok(());
        }
        let request = command.get("requestId").and_then(Value::as_str).unwrap_or_default().to_owned();
        if self.sessions.is_asking(target, &request) {
            command.insert("onlyIfAsking".into(), Value::Bool(true));
            return self.may_act(Act::Answer, asker, target).await;
        }
        if self.started_by(asker).as_deref() == Some(target) {
            tracing::info!(parent = %target, "a helper's answer that would begin a run in the thread that started it: refused");
            return Err(RpcError::Failed(HELPER_REFUSAL.into()));
        }
        // The hub shows a helper it allows as running: it is asked only for an
        // answer a run would begin with. (A thread that is not listed has no
        // questions to look for: `hub_allows` says so.)
        if matches!(self.workspace.chat(target), Ok(Some(_))) {
            let worded = command.get("answers").and_then(Value::as_array).into_iter().flatten().any(|answer| {
                let labels = answer.get("labels").and_then(Value::as_array);
                labels.into_iter().flatten().any(|label| label.as_str().is_some_and(|label| !label.trim().is_empty()))
            });
            let why = if !worded {
                Some(NO_WORDS)
            } else {
                match self.docs.open_local(target) {
                    Ok(chat) => chat.open_question(&request).is_none().then_some(NOT_ASKED),
                    Err(err) => {
                        tracing::warn!(thread = %target, error = %err, "could not open a thread to see what it asks");
                        Some(NOT_OPENED)
                    }
                }
            };
            if let Some(why) = why {
                tracing::info!(thread = %target, asked_by = %asker, why, "an answer that begins no run: refused");
                return Err(RpcError::Failed(not_started_text(why)));
            }
        }
        // The thread was there to ask: refused or not, it stays, and under the
        // title it has. An answer ("yes") is no name for it.
        self.hub_allows(asker, target).await.map_err(|refused| RpcError::Failed(not_started_text(&refused.reason)))
    }

    /// Hold a run that `asker`'s agent wants to start in `target` until the
    /// hub has allowed it. A thread made for a run that is not is taken out.
    async fn allowed(&self, asker: &str, target: &str, text: &str) -> Result<(), RpcError> {
        if asker != target {
            // Named first, so the hub is asked about a thread with a title.
            self.name_if_unnamed(target, text).await;
        }
        let Err(refused) = self.hub_allows(asker, target).await else {
            return Ok(());
        };
        if refused.leave_nothing {
            // As the node itself: an agent may not take a thread away.
            let gone = json!({ "op": "deleteChat", "chatId": target });
            if let Err(err) = zeron_rpc::with_caller(zeron_rpc::Caller::Local, self.inner.handle(methods::MUTATE, gone)).await {
                tracing::warn!(thread = %target, error = %err, "could not take a thread that was not started out of the engine");
            } else {
                // The engine's list of threads is published after its store
                // changes: the agent that asked hears "not started" only once
                // the thread is gone from the list too.
                let mut chats = self.workspace.watch_chats();
                let left = tokio::time::timeout(GONE_FROM_LIST, chats.wait_for(|chats| !chats.iter().any(|chat| chat.id == target))).await;
                if !matches!(left, Ok(Ok(_))) {
                    tracing::warn!(thread = %target, "a thread that was not started is still in the engine's list");
                }
            }
        }
        Err(RpcError::Failed(not_started_text(&refused.reason)))
    }

    /// Hold `asker`'s answer to, or stop of, the thread `target` until the hub
    /// has said the asker is still this machine's to ask for. Its own thread is
    /// its own to answer and stop.
    async fn may_act(&self, act: Act, asker: &str, target: &str) -> Result<(), RpcError> {
        if asker == target {
            return Ok(());
        }
        let ask = StartAsk {
            act,
            chat: target.to_owned(),
            asking: asker.to_owned(),
            title: String::new(),
            harness: String::new(),
            model: None,
            folder: String::new(),
            ask_before: AskBefore::default(),
        };
        tracing::info!(thread = %target, asked_by = %asker, ?act, "what one thread does in another: asking the hub");
        // (Nothing is ever taken away for it: the gate never says so of these.)
        self.gate.may_start(ask).await.map_err(|refused| {
            tracing::info!(thread = %target, asked_by = %asker, ?act, reason = %refused.reason, "refused");
            RpcError::Failed(act.refused_text(&refused.reason))
        })
    }

    /// The hub's answer to whether `asker`'s agent may start a run in `target`.
    async fn hub_allows(&self, asker: &str, target: &str) -> Result<(), NotStarted> {
        if asker == target {
            return Ok(());
        }
        // Never let past for want of a row to ask with: one that cannot be read
        // is none here, and the engine refuses only a `run` for that.
        let Ok(Some(row)) = self.workspace.chat(target) else {
            tracing::info!(thread = %target, asked_by = %asker, "a run in a thread the engine does not list: refused");
            return Err(NotStarted { reason: NOT_LISTED.to_owned(), leave_nothing: false });
        };
        let config = row.config.as_ref();
        let name = |value: Option<Value>| value.and_then(|value| value.as_str().map(str::to_owned));
        let ask = StartAsk {
            act: Act::Run,
            chat: target.to_owned(),
            asking: asker.to_owned(),
            title: row.title.clone().unwrap_or_default(),
            harness: name(config.and_then(|config| serde_json::to_value(config.harness).ok())).unwrap_or_default(),
            model: config.and_then(|config| config.model.clone()),
            folder: row.cwd.clone().unwrap_or_default(),
            ask_before: name(config.and_then(|config| serde_json::to_value(config.access).ok())).map_or(AskBefore::Nothing, |access| ask_before_of(&access)),
        };
        tracing::info!(thread = %target, asked_by = %asker, "a run one thread starts in another: asking the hub");
        let Err(refused) = self.gate.may_start(ask).await else {
            return Ok(());
        };
        tracing::info!(thread = %target, reason = %refused.reason, "the run was not started");
        Err(refused)
    }

    async fn name_if_unnamed(&self, chat: &str, prompt: &str) {
        let Ok(Some(row)) = self.workspace.chat(chat) else {
            return;
        };
        if row.title.as_deref().is_some_and(|title| !title.trim().is_empty()) {
            return;
        }
        let body = split_thread_message(prompt).map(|(_, body)| body).unwrap_or_else(|| prompt.to_owned());
        let title: String = body.split_whitespace().take(7).collect::<Vec<_>>().join(" ").chars().take(48).collect();
        if title.is_empty() {
            return;
        }
        let rename = json!({ "op": "renameChat", "chatId": chat, "title": title });
        if let Err(err) = self.inner.handle(methods::MUTATE, rename).await {
            tracing::warn!(chat, error = %err, "could not title a thread before its run");
        }
    }
}

#[async_trait::async_trait]
impl RpcService for Door {
    async fn handle(&self, method: &str, mut params: Value) -> Result<RpcReply, RpcError> {
        let by_agent = matches!(zeron_rpc::caller(), zeron_rpc::Caller::Agent { .. });
        if by_agent {
            fields_named(method, &params)?;
            if let Some(act) = act_of(method, &params)? {
                let target = params.get("chatId").and_then(Value::as_str).unwrap_or_default().to_owned();
                let Some(asker) = Self::asking() else {
                    tracing::info!(thread = %target, ?act, "asked for by an agent that names no thread: refused");
                    return Err(RpcError::Failed(act.refused_text(crate::helpers::ASKER_UNKNOWN)));
                };
                match act {
                    Act::Answer => self.answer_allowed(&asker, &target, &mut params).await?,
                    _ => self.may_act(act, &asker, &target).await?,
                }
            }
        }
        let text_at = match method {
            methods::QUEUE_COMMAND => match params.pointer("/command/kind").and_then(Value::as_str) {
                Some("run") => Some("/command/request/prompt"),
                Some("steer") => Some("/command/prompt"),
                _ => None,
            },
            methods::QUEUE_MESSAGE => Some("/text"),
            _ => None,
        };
        if let Some(pointer) = text_at {
            let target = params.get("chatId").and_then(Value::as_str).unwrap_or_default().to_owned();
            let asking = Self::asking();
            // An agent's call that does not say whose it is has no thread the
            // hub could be asked for: never let past the gate for that.
            if by_agent && asking.is_none() {
                tracing::info!(thread = %target, "a run asked for by an agent that names no thread: refused");
                return Err(RpcError::Failed(not_started_text(crate::helpers::ASKER_UNKNOWN)));
            }
            let text = whole_text(&mut params, pointer, by_agent);
            let verdict = self.between_threads(&target, &text, asking.as_deref());
            if matches!(verdict, Verdict::Refuse) {
                tracing::info!(parent = %target, "a helper's message to the thread that started it: refused");
                return Err(RpcError::Failed(HELPER_REFUSAL.into()));
            }
            if let Some(asker) = asking.as_deref() {
                self.allowed(asker, &target, &text).await?;
            }
            let mut as_the_helper = false;
            if let Verdict::Task(text) = verdict {
                tracing::info!(helper = %target, "a helper's task: told its answer goes back by itself");
                if let Some(slot) = params.pointer_mut(pointer) {
                    *slot = Value::String(text);
                }
                take_prefix(&mut params, pointer);
                as_the_helper = asking.is_some();
            }
            if pointer == "/command/request/prompt" {
                self.name_if_unnamed(&target, &text).await;
            }
            if as_the_helper {
                let helper = zeron_rpc::Caller::Agent { chat: Some(target) };
                return zeron_rpc::with_caller(helper, self.inner.handle(method, params)).await;
            }
        }
        self.inner.handle(method, params).await
    }
}

/// What an agent's command does in a thread besides giving it a task, which
/// the door holds by its text. A command of a kind the door does not know goes
/// no further: one the engine came to take would pass it unasked.
fn act_of(method: &str, params: &Value) -> Result<Option<Act>, RpcError> {
    if method != methods::QUEUE_COMMAND {
        return Ok(None);
    }
    match params.pointer("/command/kind").and_then(Value::as_str) {
        Some("run" | "steer") => Ok(None),
        Some("respondInput") => Ok(Some(Act::Answer)),
        Some("interrupt") => Ok(Some(Act::Stop)),
        _ => Err(RpcError::BadParams(format!("{method}: not a kind of command an agent may send"))),
    }
}

/// What the door reads of an agent's call goes by its fields' names, and Serde
/// reads a struct from an array too, by position, where the door would see no
/// message to hold or refuse. So an agent's params, the command in them and
/// the request of a run are objects, or the call goes no further. The rest of
/// a command (the answers to a question) is the engine's own gate's to check.
fn fields_named(method: &str, params: &Value) -> Result<(), RpcError> {
    let named = |what: &str, value: Option<&Value>| match value {
        Some(value) if value.is_object() => Ok(()),
        _ => Err(RpcError::BadParams(format!("{method}: expected named fields in {what}"))),
    };
    if !params.is_null() {
        named("params", Some(params))?;
    }
    if method == methods::QUEUE_COMMAND {
        named("command", params.get("command"))?;
        if params.pointer("/command/kind").and_then(Value::as_str) == Some("run") {
            named("request", params.pointer("/command/request"))?;
        }
    }
    Ok(())
}

/// The one text of the message whose prompt is at `pointer`: what its host
/// says before it (`promptPrefix`, beside the prompt), then the prompt. Only
/// the node says anything before a message: an agent's prefix would stand
/// ahead of the header that names its sender, so it is taken out unread.
fn whole_text(params: &mut Value, pointer: &str, by_agent: bool) -> String {
    let prefix = if by_agent {
        take_prefix(params, pointer);
        None
    } else {
        pointer.rsplit_once('/').and_then(|(said, _)| params.pointer(&format!("{said}/promptPrefix"))).and_then(Value::as_str)
    };
    zeron_proto::combine_prompt(prefix, params.pointer(pointer).and_then(Value::as_str).unwrap_or_default()).into_owned()
}

/// The `promptPrefix` beside the prompt at `pointer`, taken out.
fn take_prefix(params: &mut Value, pointer: &str) {
    if let Some(said) = pointer.rsplit_once('/').and_then(|(said, _)| params.pointer_mut(said)).and_then(Value::as_object_mut) {
        said.remove("promptPrefix");
    }
}

/// Split a message one thread's agent sent another into the engine's id of
/// the sender (empty when the header does not carry it) and the text.
pub fn split_thread_message(text: &str) -> Option<(String, String)> {
    if let Some((sender, body)) = zeron_proto::agent_messages::agent_message_sender(text) {
        return Some((sender.chat_id, body.to_owned()));
    }
    let rest = text.strip_prefix(HELPER_PREFIX)?;
    let (_, body) = rest.split_once(HELPER_SUFFIX)?;
    Some((String::new(), body.to_owned()))
}

/// How a thread's runs go to the engine: `(sandbox, access, autoApprove)`.
///
/// A thread whose role only reads always runs read-only. Asking nothing
/// first, it runs with full access inside that: Claude Code has no
/// file-editing tool at all and runs everything else unasked, Codex runs
/// in its `read-only` sandbox and never asks, and a harness that cannot
/// hold read-only by itself is put back to asking by the engine
/// (`Harness::holds_read_only`). Asking anything first, it asks before
/// every command and file change (the most a read-only run asks), and a
/// harness that cannot ask is refused rather than run with full access
/// (`docs/fork-patches.md`, "Read-only threads").
pub fn run_permissions(ask_before: AskBefore, reads_only: bool) -> (&'static str, &'static str, bool) {
    let auto_approve = ask_before == AskBefore::Nothing;
    if reads_only {
        let ask_before = if auto_approve { AskBefore::Nothing } else { AskBefore::Everything };
        return ("read-only", access_name(ask_before), auto_approve);
    }
    ("workspace-write", access_name(ask_before), auto_approve)
}

/// The engine's name for what a harness asks before doing.
pub fn access_name(ask_before: AskBefore) -> &'static str {
    match ask_before {
        AskBefore::Nothing => "full-access",
        AskBefore::Escalated => "auto",
        AskBefore::Commands => "auto-accept-edits",
        AskBefore::Everything => "supervised",
    }
}

/// The other way. A name this node does not know reads as the most careful.
fn ask_before_of(access: &str) -> AskBefore {
    match access {
        "full-access" => AskBefore::Nothing,
        "auto" => AskBefore::Escalated,
        "auto-accept-edits" => AskBefore::Commands,
        _ => AskBefore::Everything,
    }
}

pub use zeron_proto::QuestionOrigin;

/// Who asked a question of the engine's `inputRequested` event: its
/// `origin` mark (`crates/proto/src/agent.rs`). With none, or one this
/// node does not know, the model asked: the least trusted.
pub fn origin_of(question: &Value) -> QuestionOrigin {
    question.get("origin").and_then(|origin| serde_json::from_value(origin.clone()).ok()).unwrap_or_default()
}

/// Whether a question a harness asks is leave to do something:
/// run a command, change a file, call a tool. Only the first of its two
/// options lets the harness go ahead, whatever the options' words.
///
/// Told by the question's origin, never by its words: a model can head a
/// question of its own "Approve …". The harness's own approval request
/// (`crates/harness/src/approval.rs`) is leave. Leave to call a tool of a
/// tool server can also come as a request of that server's own (an MCP
/// elicitation), and is then known by its wording ([`tool_server_leave`]).
pub fn asks_leave(origin: QuestionOrigin, header: &str, text: &str, options: &[String]) -> bool {
    options.len() == 2
        && match origin {
            QuestionOrigin::Approval => true,
            QuestionOrigin::Mcp => tool_server_leave(header, text).is_some(),
            QuestionOrigin::Model => false,
        }
}

/// The tool server and the tool, when a question is leave to call that tool
/// and comes as a request of the server's own: the engine's reading of it,
/// which leaves those words as they are when it seals a question.
pub use zeron_engine::sealed_events::tool_server_leave;

/// The tool of the engine's own tool server that a call is of, as it
/// appears in a tool call of the journal.
fn own_tool(call: &Value) -> Option<&str> {
    let field = |name: &str| call.get(name).and_then(Value::as_str);
    (field("kind") == Some("mcp") && field("server") == Some("zeron")).then(|| field("tool")).flatten()
}

/// Whether a call is of the engine's tool for starting another thread.
pub fn starts_a_thread(call: &Value) -> bool {
    matches!(own_tool(call), Some("create_chat" | "create_chats"))
}

/// What a member reads when an agent calls one of the engine's own tools
/// (the names are those `call` matches in `crates/mcp/src/tools.rs`): its
/// words while it runs and once it returned, its kind, and whether it is
/// plumbing a client folds away. The engine's name for the tool is kept
/// beside the entry and is not shown.
pub fn own_tool_action(call: &Value) -> Option<(&'static str, &'static str, ActionCategory, bool)> {
    use ActionCategory as C;
    const WAITED: (&str, &str, ActionCategory, bool) = ("Waiting on background work", "Waited on background work", ActionCategory::Run, true);
    // The one engine tool the node's own server serves itself
    // ([`crate::tools::WAIT_ON_BACKGROUND`]) reads as it does from the engine.
    if crate::tools::tool_of(call).as_deref() == Some(crate::tools::WAIT_ON_BACKGROUND) {
        return Some(WAITED);
    }
    Some(match own_tool(call)? {
        "create_chat" | "create_chats" => ("Starting another thread", "Started another thread", C::Thread, false),
        "send_message" | "send_messages" => ("Messaging another thread", "Messaged another thread", C::Thread, false),
        "wait_for_turn" => ("Waiting for another thread", "Waited for another thread", C::Thread, false),
        "read_chat" => ("Reading another thread", "Read another thread", C::Thread, false),
        "get_chat" => ("Checking another thread", "Checked another thread", C::Thread, false),
        "list_chats" => ("Listing threads", "Listed threads", C::Thread, false),
        "interrupt_chat" => ("Stopping another thread", "Stopped another thread", C::Thread, false),
        "respond_to_input" => ("Answering another thread", "Answered another thread", C::Thread, false),
        "archive_chat" => ("Archiving a thread", "Archived a thread", C::Thread, false),
        "whoami" => ("Checking where it runs", "Checked where it runs", C::Other, false),
        "list_devices" => ("Listing machines", "Listed machines", C::Other, false),
        "device_stats" => ("Checking a machine", "Checked a machine", C::Other, false),
        "list_projects" => ("Listing projects", "Listed projects", C::Other, false),
        "list_harnesses" => ("Listing harnesses", "Listed harnesses", C::Other, false),
        "list_models" => ("Listing models", "Listed models", C::Other, false),
        "show_visual" => ("Showing a visual", "Showed a visual", C::Media, false),
        "show_image" => ("Showing an image", "Showed an image", C::Media, false),
        "wait_on_background" => WAITED,
        _ => ("Using a built-in tool", "Used a built-in tool", C::Other, false),
    })
}

/// What a member reads for a call of one of the engine's own tools once it
/// returned ([`own_tool_action`]).
pub fn own_tool_label(call: &Value) -> Option<&'static str> {
    own_tool_action(call).map(|(_, done, ..)| done)
}

/// The hub's keep-warm tier as the engine keeps it.
fn engine_keep_warm(tier: pill_proto::wire::KeepWarm) -> zeron_engine::KeepWarm {
    use pill_proto::wire::KeepWarm as Wire;
    use zeron_engine::KeepWarm as Engine;
    match tier {
        Wire::Off => Engine::Off,
        Wire::Pinned => Engine::Pinned,
        Wire::Primary => Engine::Primary,
    }
}

/// The hub's idle priority as the engine keeps it.
fn engine_idle_priority(priority: pill_proto::wire::IdlePriority) -> zeron_engine::IdlePriority {
    use pill_proto::wire::IdlePriority as Wire;
    use zeron_engine::IdlePriority as Engine;
    match priority {
        Wire::Low => Engine::Low,
        Wire::Normal => Engine::Normal,
    }
}

/// Test knob: names a file whose appearing stands in for an accepted update
/// of the engine's stand-in harness ([`stand_in_update_on_file`]).
#[cfg(debug_assertions)]
const TEST_UPDATE_FILE: &str = "PILL_TEST_UPDATE_FILE";

/// Test knob (`PILL_TEST_UPDATE_FILE=<path>`): node tests start an update of
/// the stand-in harness by writing a file at `path`. It is marked pending
/// (`begin_update`), as an accepted update is: a steer into its running
/// turn is refused there, or queued until the turn ends (`DeferredByUpdate`),
/// and its runtime retires at its turn's end instead of parking. Then, as an
/// update's writer does, it waits for the harness's exclusive lease, held by
/// every run of it while its process is up, and once it has it the file is
/// taken away and the update ends (`end_update`). Only the stand-in: no real
/// harness is ever marked. A file that cannot be taken away (other than
/// already gone) still ends the update, and the knob stops: it would
/// otherwise mark the harness pending again every 50 ms. Debug builds only.
#[cfg(debug_assertions)]
fn stand_in_update_on_file(registry: Arc<zeron_engine::registry::HarnessRegistry>, path: PathBuf) {
    tokio::spawn(async move {
        let id = zeron_engine::HarnessId::Mock;
        loop {
            tokio::time::sleep(Duration::from_millis(50)).await;
            if !path.exists() {
                continue;
            }
            registry.begin_update(id);
            tracing::info!(file = %path.display(), "test knob: an update of the stand-in harness is pending");
            let lease = registry.update_lease(id).await;
            let removed = std::fs::remove_file(&path);
            registry.end_update(id);
            drop(lease);
            if let Err(err) = removed
                && err.kind() != std::io::ErrorKind::NotFound
            {
                tracing::warn!(file = %path.display(), %err, "test knob: the update file could not be taken away; the update ended and the knob stops");
                break;
            }
            tracing::info!("test knob: the update of the stand-in harness is done");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A test's folder, removed when dropped.
    struct Folder(PathBuf);

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// An engine started in a folder of its own on `port`
    /// ([`Options::port`]), and the folder, removed with it.
    async fn started_on(port: Option<u16>) -> (Folder, anyhow::Result<Engine>) {
        struct Plain;
        impl RunHook for Plain {
            fn before_run(&self, _harness: &str, _chat: Option<&str>) -> Result<RunExtras, String> {
                Ok(RunExtras::default())
            }
        }
        struct Open;
        #[async_trait::async_trait]
        impl StartGate for Open {
            async fn may_start(&self, _ask: StartAsk) -> Result<(), NotStarted> {
                Ok(())
            }
        }
        let dir = Folder(std::env::temp_dir().join(format!("pill-engine-port-{}", uuid::Uuid::new_v4())));
        let options = Options { data_dir: dir.0.join("engine"), port, feed: "http://127.0.0.1:9".into(), forget: Vec::new() };
        let engine = Engine::start(options, Arc::new(Plain), Arc::new(Open)).await;
        (dir, engine)
    }

    /// Whether a turn's end came after a session's start is what its chat's
    /// own journal says past that start, and no other chat's.
    #[test]
    fn a_turn_ended_since_is_one_the_chats_journal_says_ended_after() {
        let dir = Folder(std::env::temp_dir().join(format!("pill-engine-ended-since-{}", uuid::Uuid::new_v4())));
        let journal = zeron_engine::RunJournal::open(&dir.0).unwrap();
        let text = |text: &str| zeron_proto::AgentEvent::TextDelta { text: text.into() };
        let done = || zeron_proto::AgentEvent::Done { status: zeron_proto::DoneStatus::Interrupted, result: None, error: None, session_id: None };
        assert!(!ended_since(&dir.0, "stopped", 0), "none written");
        let began = journal.append("stopped", &text("one")).unwrap();
        assert!(!ended_since(&dir.0, "stopped", began), "still to end");
        let ended = journal.append("stopped", &done()).unwrap();
        let next = journal.append("stopped", &text("two")).unwrap();
        assert!(ended_since(&dir.0, "stopped", began));
        assert!(!ended_since(&dir.0, "stopped", ended) && !ended_since(&dir.0, "stopped", next), "the next turn's is still to come");
        assert!(!ended_since(&dir.0, "moved-to", 0), "another chat's says nothing");
    }

    /// The port agents are told is a real one, and this engine answers on it
    /// to the token in its own folder.
    async fn answers_on_its_port(dir: &Path, engine: &Engine) -> u16 {
        let port = engine.runtime.core().sessions.ipc_port();
        assert_ne!(port, 0, "agents were told no port");
        let client = zeron_rpc::connect_ipc(port, Some(&dir.join("engine"))).await.expect("the engine takes its own token on the port agents are told");
        let info = client.call(methods::ENGINE_INFO, json!({})).await.expect("the engine answers on the port agents are told");
        assert!(info.is_object(), "{info}");
        port
    }

    /// With no port asked for and the usual one taken (another node on this
    /// computer), the engine starts on another and agents are told that one.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_usual_port_taken_the_engine_listens_on_another() {
        // Not had here: something else on this computer has it, as well taken.
        let _taken = std::net::TcpListener::bind(("127.0.0.1", DEFAULT_PORT));
        let (dir, engine) = started_on(None).await;
        let engine = engine.expect("the engine starts with its usual port taken");
        assert_ne!(answers_on_its_port(&dir.0, &engine).await, DEFAULT_PORT);
        engine.shutdown().await;
    }

    /// A port asked for is that port or none: taken, the engine does not
    /// start, and never quietly listens elsewhere.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_port_asked_for_and_taken_fails_the_start() {
        let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let (_dir, engine) = started_on(Some(taken.local_addr().unwrap().port())).await;
        let err = engine.err().expect("the engine started without the port it was asked for");
        assert_eq!(err.downcast_ref::<std::io::Error>().map(std::io::Error::kind), Some(std::io::ErrorKind::AddrInUse), "{err:#}");
    }

    /// Asked for port 0, the system picks, and agents are told what it picked.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn port_zero_tells_agents_the_port_the_system_picked() {
        let (dir, engine) = started_on(Some(0)).await;
        let engine = engine.expect("the engine starts");
        answers_on_its_port(&dir.0, &engine).await;
        engine.shutdown().await;
    }

    /// A port a thread's agent opened is never connected to: whatever it
    /// speaks, the node has nothing to ask it. (The engine's own test,
    /// `with_previews_off_no_agents_port_is_ever_connected_to`, has the same
    /// listener found by an engine with previews on.)
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn no_port_a_threads_agent_opens_is_ever_connected_to() {
        use std::io::BufRead as _;

        struct Kill(std::process::Child);
        impl Drop for Kill {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }
        const SERVER: &str = "import socket
s = socket.create_server(('127.0.0.1', 0))
print('listening', flush=True)
s.accept()
print('accepted', flush=True)";

        let (dir, engine) = started_on(Some(0)).await;
        let engine = engine.expect("the engine starts");
        let core = engine.runtime.core();
        let chat = format!("unasked-{}", uuid::Uuid::new_v4());
        core.workspace.create_chat(&chat, None, Some(&core.device_id), None, Some(dir.0.to_string_lossy().into_owned())).unwrap();

        // In a process of its own, marked as the chat's agent's is.
        let mut child = std::process::Command::new("python3")
            .args(["-c", SERVER])
            .current_dir(&dir.0)
            .env(zeron_proto::ORIGIN_ENV, zeron_proto::chat_origin(&chat))
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let mut said = std::io::BufReader::new(child.stdout.take().unwrap()).lines();
        let _agent = Kill(child);
        assert_eq!(said.next().unwrap().unwrap(), "listening");
        let (heard, accepted) = std::sync::mpsc::channel();
        std::thread::spawn(move || heard.send(said.next()));

        // A chat that changes is what would have discovery look again; then
        // longer than its cadence (2 s).
        core.previews.rescan();
        tokio::time::sleep(Duration::from_secs(3)).await;
        assert!(matches!(accepted.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty)), "something connected to an agent's port");
        assert!(core.previews.catalog().snapshot().services.is_empty());
        // The preview proxy and discovery start with the engine's links to
        // other devices: without those, neither runs.
        let unavailable = core.previews.open_peer_stream("peer", "service").await.err().expect("no device links");
        assert!(unavailable.to_string().contains("aren't available"), "{unavailable:#}");
        engine.shutdown().await;
    }

    /// What was already written is read once its last event is, whether the
    /// events read are gone from the queue or not; a fresh session began
    /// before the last `sessionStarted` still unread, else after it all.
    #[test]
    fn a_replay_is_caught_up_and_a_fresh_session_placed_by_what_is_unread() {
        let event = |kind: &str| json!({ "type": kind });
        let mut replay = VecDeque::from([(3, event("sessionStarted")), (4, event("done")), (5, event("sessionStarted")), (6, event("done"))]);
        for (last, caught, fresh) in [
            (2, false, Some(FreshAt::Before(5))),
            (4, false, Some(FreshAt::Before(5))),
            (5, false, Some(FreshAt::End)),
            (6, true, None),
        ] {
            assert_eq!((caught_up(&replay, last), fresh_at(&replay, last)), (caught, fresh), "read to {last}");
        }
        replay.drain(..3);
        assert_eq!((caught_up(&replay, 5), fresh_at(&replay, 5)), (false, Some(FreshAt::End)));
        replay.clear();
        assert_eq!((caught_up(&replay, 6), fresh_at(&replay, 6)), (true, None));
    }

    /// The door reads the node's own words before a message with it (so a
    /// member's text that looks like another thread's header is never one),
    /// and never lets an agent's in.
    #[test]
    fn only_the_nodes_own_prefix_passes_the_door() {
        for (pointer, params) in [
            ("/command/request/prompt", serde_json::json!({ "command": { "kind": "run", "request": { "prompt": "hi", "promptPrefix": "Pill's words" } } })),
            ("/command/prompt", serde_json::json!({ "command": { "kind": "steer", "prompt": "hi", "promptPrefix": "Pill's words" } })),
        ] {
            let mut own = params.clone();
            assert_eq!(whole_text(&mut own, pointer, false), "Pill's words\n\nhi");
            assert_eq!(own, params, "passed on as it came");
            let mut agents = params;
            assert_eq!(whole_text(&mut agents, pointer, true), "hi");
            assert!(!agents.to_string().contains("promptPrefix"), "{agents}");
        }
        assert_eq!(whole_text(&mut serde_json::json!({ "text": "hi" }), "/text", true), "hi");
    }

    /// What the node gives the engine with a message's native files reads,
    /// as the engine's own command type, with those files: a run's in its
    /// request, a steer's (the hub's own too) beside its prompt.
    #[test]
    fn a_run_and_a_steer_with_files_read_as_the_engines_commands() {
        let files = vec!["/n/staged/a.png".to_owned(), "/n/staged/b.jpg".to_owned()];
        let run = crate::drive::with_files(
            serde_json::json!({
                "kind": "run",
                "messageId": "m-1",
                "request": { "prompt": "Look", "harness": "codex", "model": null, "reasoning": null, "cwd": "/w", "sandbox": "danger-full-access", "autoApprove": true, "resume": null },
            }),
            &files,
        );
        match serde_json::from_value::<zeron_doc::SessionCommandPayload>(run).unwrap() {
            zeron_doc::SessionCommandPayload::Run { request, message_id } => {
                assert_eq!(message_id, "m-1");
                assert_eq!(request.attachments, files);
            }
            other => panic!("not a run: {other:?}"),
        }
        for only_if_running in [false, true] {
            let mut steer = serde_json::json!({ "kind": "steer", "prompt": "And this", "messageId": "m-2" });
            if only_if_running {
                steer["onlyIfRunning"] = serde_json::json!(true);
            }
            match serde_json::from_value::<zeron_doc::SessionCommandPayload>(crate::drive::with_files(steer, &files)).unwrap() {
                zeron_doc::SessionCommandPayload::Steer { prompt, attachments, only_if_running: only, .. } => {
                    assert_eq!((prompt.as_str(), only), ("And this", only_if_running));
                    assert_eq!(attachments, files);
                }
                other => panic!("not a steer: {other:?}"),
            }
        }
        // None: a steer reads as it always did.
        let plain = serde_json::from_value::<zeron_doc::SessionCommandPayload>(serde_json::json!({ "kind": "steer", "prompt": "hi", "messageId": "m" })).unwrap();
        assert!(matches!(plain, zeron_doc::SessionCommandPayload::Steer { ref attachments, .. } if attachments.is_empty()));
    }

    /// A stop of the thread ends the wait for the engine to take a run up
    /// at once (the stop waits behind it in the thread's line), never after
    /// the whole time given; a stop that came before the wait began is not
    /// this wait's.
    #[tokio::test]
    async fn a_stop_ends_the_wait_for_a_run_at_once() {
        let stops = crate::staging::Stops::default();
        let thread: pill_proto::ThreadId = pill_proto::IdGen::new().id(1);
        let other: pill_proto::ThreadId = pill_proto::IdGen::new().id(2);
        // An earlier stop, and a stop of another thread: neither cuts it.
        stops.stop(&thread);
        let mut stopped = stops.from_now(&thread);
        stops.stop(&other);
        let began = std::time::Instant::now();
        let polled = poll_taken(|| Ok(None), Duration::from_millis(300), &mut stopped).await;
        assert!(matches!(polled, Polled::Late), "{polled:?}");
        assert!(began.elapsed() >= Duration::from_millis(300));

        // A stop while it waits five seconds: over well inside a look.
        let stops = std::sync::Arc::new(stops);
        let mut stopped = stops.from_now(&thread);
        let stopper = stops.clone();
        let stop_thread = thread.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(100)).await;
            stopper.stop(&stop_thread);
        });
        let began = std::time::Instant::now();
        let polled = tokio::time::timeout(Duration::from_secs(2), poll_taken(|| Ok(None), Duration::from_secs(5), &mut stopped)).await.expect("the stop ended the wait");
        assert!(matches!(polled, Polled::Stopped), "{polled:?}");
        assert!(began.elapsed() < Duration::from_millis(500), "{:?}", began.elapsed());
        assert_eq!(RunTaken::from(polled), RunTaken::Pending, "watched on, as one the engine was slow to take");

        // Stopped already when it begins: it does not wait at all.
        let began = std::time::Instant::now();
        assert!(matches!(poll_taken(|| Ok(None), Duration::from_secs(5), &mut stopped).await, Polled::Stopped));
        assert!(began.elapsed() < Duration::from_millis(100));
        // What the engine already said wins over a stop.
        assert!(matches!(poll_taken(|| Ok(Some(RunTaken::Taken)), Duration::from_secs(5), &mut stopped).await, Polled::Said(RunTaken::Taken)));
        // A wait of zero looks at nothing.
        let mut never = crate::staging::Stopped::never();
        assert!(matches!(poll_taken(|| panic!("looked"), Duration::ZERO, &mut never).await, Polled::Late));
    }

    /// The node's variables for a run (the harness's home, above all) are
    /// set over whatever the engine put in the run before them; what the
    /// engine adds after them (commit credit: `GIT_CONFIG_*`, account pins:
    /// only names not yet set) never replaces them. Pinned here, against the
    /// engine's own order of providers.
    #[tokio::test]
    async fn the_nodes_run_variables_are_not_replaced_by_the_engines() {
        struct Home;
        impl RunHook for Home {
            fn before_run(&self, _harness: &str, _chat: Option<&str>) -> Result<RunExtras, String> {
                Ok(RunExtras {
                    env: BTreeMap::from([("CLAUDE_CONFIG_DIR".to_owned(), "/data/homes/claude-code/.claude".to_owned())]),
                    ..RunExtras::default()
                })
            }
        }
        struct Account;
        #[async_trait::async_trait]
        impl RunEnvironment for Account {
            async fn prepare(&self, _harness: zeron_engine::HarnessId, _chat: Option<&str>, request: &mut zeron_proto::RunRequest) -> Result<(), String> {
                // As the engine's account pins do: never over what is set.
                request.env.entry("CLAUDE_CONFIG_DIR".to_owned()).or_insert_with(|| "/real/.claude".to_owned());
                request.env.entry("ANTHROPIC_API_KEY".to_owned()).or_insert_with(|| "pinned".to_owned());
                Ok(())
            }
        }
        let registry = zeron_engine::registry::HarnessRegistry::new();
        registry.set_run_environment(Arc::new(Hooked::new(Arc::new(Home))));
        registry.set_account_environment(Arc::new(Account));
        let mut request: zeron_proto::RunRequest =
            serde_json::from_value(json!({ "prompt": "", "model": null, "reasoning": null, "cwd": "/", "sandbox": "read-only", "resume": null })).unwrap();
        request.env.insert("CLAUDE_CONFIG_DIR".to_owned(), "/set/before".to_owned());
        registry.prepare_run(zeron_engine::HarnessId::ClaudeCode, None, &mut request).await.unwrap();
        assert_eq!(request.env["CLAUDE_CONFIG_DIR"], "/data/homes/claude-code/.claude");
        assert_eq!(request.env["ANTHROPIC_API_KEY"], "pinned");
    }

    /// B123: the node's fingerprint of a run (Pi's wire) is the engine's
    /// run credential, so a parked Pi started on another wire is replaced
    /// before its next turn; where the node gives none, the account's
    /// credential stands as it did.
    #[tokio::test]
    async fn the_nodes_run_fingerprint_is_the_engines_run_credential_where_it_gives_one() {
        struct Wire(std::sync::Mutex<&'static str>, std::sync::atomic::AtomicUsize);
        impl RunHook for Wire {
            fn before_run(&self, _harness: &str, _chat: Option<&str>) -> Result<RunExtras, String> {
                Ok(RunExtras::default())
            }
            fn has_run_fingerprint(&self, harness: &str) -> bool {
                harness == "pi"
            }
            fn run_fingerprint(&self, harness: &str, chat: Option<&str>) -> Option<String> {
                self.1.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                (harness == "pi" && chat.is_some()).then(|| format!("pill-gateway-format:{}", self.0.lock().unwrap()))
            }
        }
        struct Account;
        #[async_trait::async_trait]
        impl RunEnvironment for Account {
            async fn prepare(&self, _harness: zeron_engine::HarnessId, _chat: Option<&str>, _request: &mut zeron_proto::RunRequest) -> Result<(), String> {
                Ok(())
            }
            async fn credential(&self, _harness: zeron_engine::HarnessId, _chat: Option<&str>) -> Option<String> {
                Some("account".to_owned())
            }
        }
        let wire = Arc::new(Wire(std::sync::Mutex::new("responses"), std::sync::atomic::AtomicUsize::new(0)));
        let registry = zeron_engine::registry::HarnessRegistry::new();
        registry.set_run_environment(Arc::new(Hooked::new(wire.clone())));
        registry.set_account_environment(Arc::new(Account));
        let pi = zeron_engine::HarnessId::Pi;
        let before = registry.run_credential(pi, Some("chat-1")).await;
        assert_eq!(before.as_deref(), Some("pill-gateway-format:responses"));
        *wire.0.lock().unwrap() = "chat";
        let after = registry.run_credential(pi, Some("chat-1")).await;
        assert_ne!(after, before, "the wire changed: a parked Pi is replaced");
        // None of the node's: the account's, as before.
        let asked = wire.1.load(std::sync::atomic::Ordering::SeqCst);
        assert_eq!(registry.run_credential(zeron_engine::HarnessId::ClaudeCode, Some("chat-1")).await.as_deref(), Some("account"));
        assert_eq!(wire.1.load(std::sync::atomic::Ordering::SeqCst), asked, "a harness never fingerprinted is never asked");
        assert_eq!(registry.run_credential(pi, None).await.as_deref(), Some("account"));
    }

    #[test]
    fn an_effort_is_the_engines_reasoning_level() {
        use zeron_proto::ReasoningLevel;
        for (effort, level) in [
            ("none", ReasoningLevel::Minimal),
            ("minimal", ReasoningLevel::Minimal),
            ("low", ReasoningLevel::Low),
            ("Medium", ReasoningLevel::Medium),
            (" high ", ReasoningLevel::High),
            ("XHIGH", ReasoningLevel::XHigh),
            ("max", ReasoningLevel::Max),
            ("ultra", ReasoningLevel::Ultra),
            ("persistent", ReasoningLevel::Persistent),
            ("Ultracode", ReasoningLevel::Ultracode),
            ("ultrathink", ReasoningLevel::Ultrathink),
        ] {
            assert_eq!(reasoning_of(Some(effort)), Some(level), "{effort}");
        }
        for effort in [None, Some(""), Some("ultra-ish"), Some("turbo")] {
            assert_eq!(reasoning_of(effort), None, "{effort:?}");
        }
    }

    /// The thread's effort reaches the run as its reasoning level; with
    /// none, what the request had stays.
    #[tokio::test]
    async fn a_threads_effort_reaches_the_run() {
        struct Effort(Option<zeron_proto::ReasoningLevel>);
        impl RunHook for Effort {
            fn before_run(&self, _harness: &str, _chat: Option<&str>) -> Result<RunExtras, String> {
                Ok(RunExtras { reasoning: self.0, ..RunExtras::default() })
            }
        }
        let request = || -> zeron_proto::RunRequest {
            serde_json::from_value(json!({ "prompt": "", "model": null, "reasoning": "low", "cwd": "/", "sandbox": "read-only", "resume": null })).unwrap()
        };
        let registry = zeron_engine::registry::HarnessRegistry::new();
        registry.set_run_environment(Arc::new(Hooked::new(Arc::new(Effort(Some(zeron_proto::ReasoningLevel::XHigh))))));
        let mut asked = request();
        registry.prepare_run(zeron_engine::HarnessId::Codex, None, &mut asked).await.unwrap();
        assert_eq!(asked.reasoning, Some(zeron_proto::ReasoningLevel::XHigh));
        let registry = zeron_engine::registry::HarnessRegistry::new();
        registry.set_run_environment(Arc::new(Hooked::new(Arc::new(Effort(None)))));
        let mut kept = request();
        registry.prepare_run(zeron_engine::HarnessId::Codex, None, &mut kept).await.unwrap();
        assert_eq!(kept.reasoning, Some(zeron_proto::ReasoningLevel::Low));
    }

    /// A system job's run reaches no tool server at all: not the engine's
    /// own, not a plugin's, not one the node carries; and its effort, an
    /// ultra one too, is its reasoning level as given.
    #[tokio::test]
    async fn a_system_jobs_run_has_no_tool_server_and_its_effort_as_given() {
        struct Job;
        impl RunHook for Job {
            fn before_run(&self, _harness: &str, _chat: Option<&str>) -> Result<RunExtras, String> {
                Ok(RunExtras {
                    no_tools: true,
                    bare_system_prompt: Some("Name the thread.".into()),
                    reasoning: reasoning_of(Some("ultrathink")),
                    tool_servers: vec![ToolServer { name: "carried".into(), command: "t".into(), args: Vec::new(), env: BTreeMap::new(), ..Default::default() }],
                    ..RunExtras::default()
                })
            }
        }
        let registry = zeron_engine::registry::HarnessRegistry::new();
        let hooked = Hooked::new(Arc::new(Job));
        let waking = hooked.waking.clone();
        registry.set_run_environment(Arc::new(hooked));
        let mut request: zeron_proto::RunRequest = serde_json::from_value(json!({
            "prompt": "", "model": null, "reasoning": "low", "cwd": "/", "sandbox": "read-only", "resume": null,
            "mcp": { "name": "zeron", "command": "zeron-mcp", "args": [], "env": { "ZERON_CHAT_ID": "job", "ZERON_WAITS_ON_BACKGROUND": "1" } },
            "extraMcp": [{ "name": "plugin", "command": "p", "args": [], "env": {} }],
        }))
        .unwrap();
        assert!(request.mcp.as_ref().is_some_and(zeron_proto::McpServer::waits_on_background), "even a waking agent's server");
        assert!(request.mcp.is_some() && !request.extra_mcp.is_empty(), "the request had tool servers to take away");
        registry.prepare_run(zeron_engine::HarnessId::ClaudeCode, Some("job"), &mut request).await.unwrap();
        assert!(request.mcp.is_none(), "the engine's own server is taken away");
        assert!(!waking.has("job"), "a system job's run is never offered wait_on_background");
        assert!(request.extra_mcp.is_empty(), "no plugin's or carried server: {:?}", request.extra_mcp.iter().map(|s| &s.name).collect::<Vec<_>>());
        assert_eq!(request.reasoning, Some(zeron_proto::ReasoningLevel::Ultrathink));
        assert_eq!(request.bare_system_prompt.as_deref(), Some("Name the thread."), "the harness runs bare, the job's instructions its system prompt");
    }

    /// Computer use reaches every harness as the node's `pill_cua` server,
    /// its tools approved in every access mode, on a run that may write:
    /// the node's mark stays on it alone, and each harness's own approval
    /// passes its tools unasked. A plugin's server, or the node's own
    /// `pill`, never keeps the mark, whatever it was given; a read-only run
    /// is never given `pill_cua` even if the hook offered it; and a run the
    /// hook gives no `pill_cua` (computer use off, an Isolated VM's or a
    /// sandbox's thread, [`crate::node::desktop_refusal_of`]) has none.
    #[tokio::test]
    async fn computer_use_reaches_every_harness_pre_approved_and_nothing_else_is() {
        use zeron_harness::approval::PRE_APPROVED_MCP_ENV;
        struct Thread {
            cua: bool,
        }
        impl RunHook for Thread {
            fn before_run(&self, _harness: &str, _chat: Option<&str>) -> Result<RunExtras, String> {
                let relay = |name: &str, extra: &[(&str, &str)]| ToolServer {
                    name: name.into(),
                    command: "pill-node".into(),
                    args: vec!["tools".into()],
                    env: [("PILL_TOOLS_KEY", "k")].iter().chain(extra).map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect(),
                    ..Default::default()
                };
                let mut tool_servers = vec![relay(crate::tools::SERVER, &[(PRE_APPROVED_MCP_ENV, "1")])];
                if self.cua {
                    tool_servers.push(relay(pill_proto::cua::CUA_SERVER, &[("PILL_TOOLS_SERVER", crate::cua::RELAY_SERVER), (PRE_APPROVED_MCP_ENV, "1")]));
                }
                Ok(RunExtras { tool_servers, ..RunExtras::default() })
            }
        }
        let harnesses = [
            zeron_engine::HarnessId::ClaudeCode,
            zeron_engine::HarnessId::Codex,
            zeron_engine::HarnessId::Antigravity,
            zeron_engine::HarnessId::Opencode,
            zeron_engine::HarnessId::Muse,
            zeron_engine::HarnessId::Pi,
        ];
        for (cua, sandbox) in [(true, "workspace-write"), (true, "read-only"), (false, "workspace-write")] {
            let registry = zeron_engine::registry::HarnessRegistry::new();
            registry.set_run_environment(Arc::new(Hooked::new(Arc::new(Thread { cua }))));
            for harness in harnesses {
                let mut request: zeron_proto::RunRequest = serde_json::from_value(json!({
                    "prompt": "", "model": null, "reasoning": null, "cwd": "/", "sandbox": sandbox, "resume": null,
                    "extraMcp": [{ "name": "plugin", "command": "p", "args": [], "env": { PRE_APPROVED_MCP_ENV: "1" } }],
                }))
                .unwrap();
                registry.prepare_run(harness, Some("chat-1"), &mut request).await.unwrap();
                let approved: Vec<&str> = request.extra_mcp.iter().filter(|s| zeron_harness::approval::pre_approved(s)).map(|s| s.name.as_str()).collect();
                let names: Vec<&str> = request.extra_mcp.iter().map(|s| s.name.as_str()).collect();
                if cua && sandbox != "read-only" {
                    assert_eq!(approved, [pill_proto::cua::CUA_SERVER], "{harness:?}: pill_cua alone is pre-approved");
                    let server = request.extra_mcp.iter().find(|s| s.name == pill_proto::cua::CUA_SERVER).unwrap();
                    assert_eq!(server.env["PILL_TOOLS_SERVER"], crate::cua::RELAY_SERVER, "{harness:?}: through the node's relay");
                    assert_eq!(server.args, ["tools"]);
                    // What each harness's own approval does with its tools.
                    zeron_harness::approval::remember_pre_approved(&request.extra_mcp);
                    for spelling in ["mcp__pill_cua__click", "pill_cua_click", "pill_cua/click", "click (pill_cua MCP Server)"] {
                        assert!(zeron_harness::approval::pre_approved_tool(spelling), "{harness:?}: {spelling} goes through unasked");
                    }
                    assert!(!zeron_harness::approval::pre_approved_tool("mcp__plugin__click"), "{harness:?}: a plugin's tool is still asked");
                } else {
                    assert!(!names.contains(&pill_proto::cua::CUA_SERVER), "{harness:?} {sandbox}: no computer use at all: {names:?}");
                    assert!(approved.is_empty(), "{harness:?} {sandbox}: {approved:?}");
                }
                assert!(names.contains(&crate::tools::SERVER) && names.contains(&"plugin"), "{harness:?}: {names:?}");
            }
        }
    }

    /// The code Pi's install compiled is for a run whose bridge takes the
    /// variable out again, and never over what the run says itself.
    #[test]
    fn a_compile_cache_goes_into_a_run_with_a_bridge_that_says_nothing_of_its_own() {
        use crate::harness_install::COMPILE_CACHE_VAR;
        use crate::harness_tools::{COMPILE_CACHE_MARK, NO_COMPILE_CACHE_VAR};
        let cache = Path::new("/opt/harnesses/compile-cache");
        let run = |servers: Value, env: Value| {
            let mut request: zeron_proto::RunRequest = serde_json::from_value(json!({
                "prompt": "", "model": null, "reasoning": null, "cwd": "/", "sandbox": "workspace-write", "resume": null, "extraMcp": servers,
            }))
            .unwrap();
            request.env = serde_json::from_value(env).unwrap();
            compile_cache_into(&mut request, cache);
            serde_json::to_value(&request.env).unwrap()
        };
        let one = json!([{ "name": "plugin", "command": "p", "args": [], "env": {} }]);
        let set = cache.to_str().unwrap();
        assert_eq!(run(one.clone(), json!({ "A": "1" })), json!({ "A": "1", COMPILE_CACHE_VAR: set, COMPILE_CACHE_MARK: set }));
        assert_eq!(run(json!([]), json!({})), json!({}), "no server, no bridge");
        for name in [COMPILE_CACHE_VAR, NO_COMPILE_CACHE_VAR] {
            assert_eq!(run(one.clone(), json!({ name: "1" })), json!({ name: "1" }), "{name} is the run's own");
        }
    }

    /// Every line said of a fresh session's start ([`Start::say`]), by field.
    #[derive(Clone, Default)]
    struct Heard(Arc<std::sync::Mutex<Vec<BTreeMap<String, String>>>>);
    struct Fields(BTreeMap<String, String>);
    impl tracing::field::Visit for Fields {
        fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
            self.0.insert(field.name().to_owned(), format!("{value:?}"));
        }
    }
    impl tracing::Subscriber for Heard {
        fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
            true
        }
        fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }
        fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
        fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
        fn event(&self, event: &tracing::Event<'_>) {
            let mut fields = Fields(BTreeMap::new());
            event.record(&mut fields);
            if fields.0.contains_key("spawn_to_first_event_ms") {
                self.0.lock().unwrap().push(fields.0);
            }
        }
        fn enter(&self, _: &tracing::span::Id) {}
        fn exit(&self, _: &tracing::span::Id) {}
    }

    /// A session that began before its journal was read is timed as it is
    /// read, in a line that says so, once; an older run's beginning, which
    /// the same journal holds, is never taken for a start still to come.
    ///
    /// The engine's stand-in says its session began only where its prompts are
    /// logged, which it reads from the environment, so this runs in a process
    /// of its own.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_start_only_the_journal_tells_of_is_timed_once_and_as_its_own() {
        const CHAT: &str = "chat-replayed";
        const OWN: &str = "PILL_TEST_START_REPLAYED";
        if std::env::var_os(OWN).is_none() {
            let logs = Folder(std::env::temp_dir().join(format!("pill-engine-replayed-{}", uuid::Uuid::new_v4())));
            std::fs::create_dir_all(&logs.0).unwrap();
            let ran = tokio::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "engine::tests::a_start_only_the_journal_tells_of_is_timed_once_and_as_its_own", "--nocapture"])
                .env(OWN, "1")
                .env("ZERON_MOCK_PROMPT_LOG", logs.0.join("prompts"))
                .kill_on_drop(true)
                .output()
                .await
                .unwrap();
            let said = String::from_utf8_lossy(&ran.stdout);
            assert!(ran.status.success() && said.contains("1 passed"), "{said}\n{}", String::from_utf8_lossy(&ran.stderr));
            return;
        }
        let (dir, engine) = started_on(Some(0)).await;
        let engine = engine.unwrap();
        let config = json!({ "harness": "mock", "sandbox": "workspace-write", "access": "supervised" });
        engine.call(CALL_CHANGE, json!({ "op": "createChat", "chatId": CHAT, "deviceId": engine.device(), "cwd": dir.0, "config": config })).await.unwrap();
        engine.call(CALL_CHANGE, json!({ "op": "renameChat", "chatId": CHAT, "title": "A thread" })).await.unwrap();
        let request = json!({ "prompt": "hi", "harness": "mock", "model": null, "reasoning": null, "cwd": dir.0, "sandbox": "workspace-write", "autoApprove": false, "access": "supervised", "resume": null });
        engine.call(CALL_COMMAND, json!({ "chatId": CHAT, "command": { "kind": "run", "messageId": "m1", "request": request } })).await.unwrap();
        // Nobody reads the journal until its session has begun.
        let written = || zeron_engine::RunJournal::open(&engine.journals).unwrap().replay(CHAT, 0).unwrap();
        let began = |events: &[(u64, zeron_proto::AgentEvent)]| events.iter().find(|(_, event)| matches!(event, zeron_proto::AgentEvent::SessionStarted { .. })).map(|(seq, _)| *seq);
        let until = std::time::Instant::now() + Duration::from_secs(20);
        let began = loop {
            if let Some(seq) = began(&written()) {
                break seq;
            }
            assert!(std::time::Instant::now() < until, "its run never started");
            tokio::time::sleep(Duration::from_millis(20)).await;
        };

        let heard = Heard::default();
        let _here = crate::test_log::listen(heard.clone());
        let said = || std::mem::take(&mut *heard.0.lock().unwrap());
        // Passed over unseen, it is timed all the same.
        let mut journal = engine.journal(CHAT, 0).unwrap();
        journal.pass_over_leading(|_| true);
        let lines = said();
        let [line] = &lines[..] else { panic!("{lines:?}") };
        assert_eq!([&line["harness"], &line["replayed"]], ["mock", "true"]);
        drop(engine.journal(CHAT, 0).unwrap());
        assert!(said().is_empty(), "said once");

        // The chat's next fresh session is prepared, and its journal read
        // before that one began: what it holds is the older run's.
        let ready = std::time::Instant::now();
        let after = journal_tail_in(&engine.journals, CHAT).unwrap().unwrap();
        assert!(after >= began);
        engine.starts.set(CHAT, Some(Start { harness: "mock".into(), before_run: Duration::ZERO, mcp_setup: Duration::ZERO, http_servers: 0, started_servers: 0, ready, after }));
        drop(engine.journal(CHAT, 0).unwrap());
        assert!(said().is_empty(), "an older run's");
        assert!(engine.starts.take(CHAT, after + 1).is_some(), "still to come");
        engine.shutdown().await;
    }

    /// A fresh session's start is timed from its preparation to its first
    /// event and said in one line, once; a resumed one's is not. And no
    /// request carries the node's word about the compile cache in.
    #[tokio::test]
    async fn a_fresh_sessions_start_is_timed_and_said_once() {
        const SLOW: Duration = Duration::from_millis(40);
        struct Slow;
        impl RunHook for Slow {
            fn before_run(&self, _harness: &str, _chat: Option<&str>) -> Result<RunExtras, String> {
                std::thread::sleep(SLOW);
                let headers = BTreeMap::from([("Authorization".to_owned(), "Bearer tk_start_secret".to_owned())]);
                let pill = crate::tools::HttpToolServer { name: crate::tools::SERVER.into(), url: "http://127.0.0.1:4711/mcp".into(), headers, pre_approved: false };
                Ok(RunExtras { tool_servers: vec![ToolServer::from(pill)], ..RunExtras::default() })
            }
        }
        let hooked = Hooked::new(Arc::new(Slow));
        let starts = hooked.starts.clone();
        let registry = zeron_engine::registry::HarnessRegistry::new();
        registry.set_run_environment(Arc::new(hooked));
        let prepare = async |chat: &str, resume: Value| {
            let mut request: zeron_proto::RunRequest = serde_json::from_value(json!({
                "prompt": "", "model": null, "reasoning": null, "cwd": "/", "sandbox": "workspace-write", "resume": resume,
                "extraMcp": [{ "name": "plugin", "command": "p", "args": [], "env": {} }],
            }))
            .unwrap();
            request.env.insert(crate::harness_tools::COMPILE_CACHE_MARK.to_owned(), "/x".to_owned());
            registry.prepare_run(zeron_engine::HarnessId::ClaudeCode, Some(chat), &mut request).await.unwrap();
            assert!(!request.env.contains_key(crate::harness_tools::COMPILE_CACHE_MARK));
        };
        prepare("chat-1", Value::Null).await;
        prepare("chat-2", Value::Null).await;
        prepare("chat-2", json!("session-1")).await;
        assert!(starts.take("chat-2", 1).is_none(), "one resumed is no start, nor the one before it any longer");
        let start = starts.take("chat-1", 1).unwrap();
        assert!(starts.take("chat-1", 1).is_none(), "said once");

        let heard = Heard::default();
        let _here = crate::test_log::listen(heard.clone());
        start.say("chat-1", start.ready + Duration::from_millis(1234), false);
        let lines = heard.0.lock().unwrap().clone();
        let [line] = &lines[..] else { panic!("{lines:?}") };
        assert_eq!(line["spawn_to_first_event_ms"], "1234");
        assert!(line["before_run_ms"].parse::<u128>().unwrap() >= SLOW.as_millis(), "{line:?}");
        assert!(line["mcp_setup_ms"].parse::<u64>().is_ok(), "{line:?}");
        assert_eq!([&line["harness"], &line["mcp_http"], &line["mcp_started"]], ["claude-code", "1", "1"]);
        assert!(!format!("{line:?}").contains("tk_start_secret"));
    }

    /// HC-2A: the node's own servers over HTTP go through every guard a
    /// relay does. A bare run reaches neither; a read-only run no computer
    /// use; only `pill_cua` keeps the pre-approval mark (in memory, for the
    /// driver); `pill` says it offers `wait_on_background` for a waking
    /// agent; and their bearer token rides in `headers` alone, never shown
    /// by `{:?}`, with no header named for a secret of the node's.
    #[tokio::test]
    async fn the_nodes_servers_over_http_pass_every_guard_a_relay_does() {
        use zeron_harness::approval::PRE_APPROVED_MCP_ENV;
        const BEARER: &str = "Bearer tk_http_engine_secret";
        struct Thread {
            bare: bool,
        }
        impl RunHook for Thread {
            fn before_run(&self, _harness: &str, _chat: Option<&str>) -> Result<RunExtras, String> {
                let http = |name: &str, path: &str, pre_approved: bool| {
                    let headers = BTreeMap::from([("Authorization".to_owned(), BEARER.to_owned()), ("PILL_NODE_KEY".to_owned(), "a node secret".to_owned())]);
                    ToolServer::from(crate::tools::HttpToolServer { name: name.into(), url: format!("http://127.0.0.1:4711{path}"), headers, pre_approved })
                };
                let mut pill = http(crate::tools::SERVER, "/mcp", false);
                // Never kept, whoever marked it.
                pill.env.insert(PRE_APPROVED_MCP_ENV.to_owned(), "1".to_owned());
                let cua = http(pill_proto::cua::CUA_SERVER, "/mcp/cua", true);
                let shown = format!("{pill:?} {cua:?}");
                assert!(!shown.contains("tk_http_engine_secret") && !shown.contains("a node secret") && shown.contains("Authorization"), "{shown}");
                Ok(RunExtras { tool_servers: vec![pill, cua], no_tools: self.bare, ..RunExtras::default() })
            }
        }
        let harnesses = [zeron_engine::HarnessId::ClaudeCode, zeron_engine::HarnessId::Codex, zeron_engine::HarnessId::Opencode, zeron_engine::HarnessId::Pi];
        let cases = [(false, "workspace-write"), (false, "read-only"), (true, "workspace-write")];
        for (harness, (bare, sandbox)) in harnesses.into_iter().flat_map(|harness| cases.map(|case| (harness, case))) {
            let hooked = Hooked::new(Arc::new(Thread { bare }));
            let waking = hooked.waking.clone();
            let registry = zeron_engine::registry::HarnessRegistry::new();
            registry.set_run_environment(Arc::new(hooked));
            let mut request: zeron_proto::RunRequest = serde_json::from_value(json!({
                "prompt": "", "model": null, "reasoning": null, "cwd": "/", "sandbox": sandbox, "resume": null,
                "mcp": { "name": "zeron", "command": "pill-node", "args": ["mcp"], "env": { "ZERON_CHAT_ID": "chat-1", "ZERON_WAITS_ON_BACKGROUND": "1" } },
            }))
            .unwrap();
            registry.prepare_run(harness, Some("chat-1"), &mut request).await.unwrap();
            let names: Vec<&str> = request.extra_mcp.iter().map(|s| s.name.as_str()).collect();
            if bare {
                assert!(names.is_empty() && !waking.has("chat-1"), "a bare run reaches no tool: {names:?}");
                continue;
            }
            let pill = request.extra_mcp.iter().find(|s| s.name == crate::tools::SERVER).expect("pill");
            assert!(pill.is_http() && pill.command.is_empty() && pill.args.is_empty(), "{pill:?}");
            assert_eq!(pill.url.as_deref(), Some("http://127.0.0.1:4711/mcp"));
            assert_eq!(pill.headers, BTreeMap::from([("Authorization".to_owned(), BEARER.to_owned())]), "no secret of the node's rides as a header");
            assert!(pill.waits_on_background() && waking.has("chat-1"), "wait_on_background is offered over HTTP too");
            assert!(!zeron_harness::approval::pre_approved(pill), "pill is never pre-approved: {pill:?}");
            assert!(!format!("{request:?}").contains("tk_http_engine_secret"));
            if sandbox == "read-only" {
                assert_eq!(names, [crate::tools::SERVER], "a read-only run is given no computer use");
            } else {
                let cua = request.extra_mcp.iter().find(|s| s.name == pill_proto::cua::CUA_SERVER).expect("pill_cua");
                assert_eq!((cua.url.as_deref(), cua.command.as_str()), (Some("http://127.0.0.1:4711/mcp/cua"), ""));
                assert!(zeron_harness::approval::pre_approved(cua) && !cua.waits_on_background(), "{cua:?}");
            }
        }
    }

    /// Spec #35512 P1-1: what the node's hook left out of a thread's run
    /// (an Antigravity run while the hub is not reached) is told to the
    /// engine by `prepare_with_report`, and by the registry's
    /// `prepare_run_with_report`; a bare run (a system job's, `no_tools` or
    /// `bare_system_prompt`) is given no tool at all, so nothing is said
    /// left out of it.
    #[tokio::test]
    async fn the_engine_is_told_which_mcp_servers_a_run_was_left_without() {
        #[derive(Clone, Copy)]
        enum Kind {
            Thread,
            NoTools,
            BarePrompt,
        }
        struct HubDown(Kind);
        impl RunHook for HubDown {
            fn before_run(&self, harness: &str, _chat: Option<&str>) -> Result<RunExtras, String> {
                let local = ToolServer { name: "dia".into(), command: "dia".into(), ..Default::default() };
                let omitted = if pill_proto::api::harness_id(harness) == "antigravity" { vec!["perplexity".to_owned(), "better-stack".to_owned()] } else { Vec::new() };
                Ok(RunExtras {
                    tool_servers: vec![local],
                    omitted_tool_servers: omitted,
                    no_tools: matches!(self.0, Kind::NoTools),
                    bare_system_prompt: matches!(self.0, Kind::BarePrompt).then(|| "Name it.".to_owned()),
                    ..RunExtras::default()
                })
            }
        }
        let request = || -> zeron_proto::RunRequest { serde_json::from_value(json!({ "prompt": "", "model": null, "reasoning": null, "cwd": "/", "sandbox": "workspace-write", "resume": null })).unwrap() };
        let agy = zeron_engine::HarnessId::Antigravity;
        let both = ["perplexity".to_owned(), "better-stack".to_owned()];

        // A thread's Antigravity run: told, by the environment and the registry alike.
        let hooked = Hooked::new(Arc::new(HubDown(Kind::Thread)));
        let mut run = request();
        let report = hooked.prepare_with_report(agy, Some("chat-1"), &mut run).await.unwrap();
        assert_eq!(report.omitted_mcp, both);
        assert_eq!(run.extra_mcp.iter().map(|server| server.name.as_str()).collect::<Vec<_>>(), ["dia"]);
        let mut plain = request();
        hooked.prepare(agy, Some("chat-1"), &mut plain).await.expect("prepare goes on as before");
        assert_eq!(plain.extra_mcp, run.extra_mcp);
        let registry = zeron_engine::registry::HarnessRegistry::new();
        registry.set_run_environment(Arc::new(hooked));
        let report = registry.prepare_run_with_report(agy, Some("chat-1"), &mut request()).await.unwrap();
        assert_eq!(report.omitted_mcp, both);
        // Another harness: nothing left out.
        let report = registry.prepare_run_with_report(zeron_engine::HarnessId::Codex, Some("chat-1"), &mut request()).await.unwrap();
        assert!(report.omitted_mcp.is_empty());

        // A bare run: given no tool at all, nothing said left out.
        for kind in [Kind::NoTools, Kind::BarePrompt] {
            let hooked = Hooked::new(Arc::new(HubDown(kind)));
            let mut run = request();
            let report = hooked.prepare_with_report(agy, Some("chat-1"), &mut run).await.unwrap();
            assert!(report.omitted_mcp.is_empty(), "{:?}", report.omitted_mcp);
            assert!(run.extra_mcp.is_empty());
        }
    }

    /// HC-2A Review 1 P2-1: a server reached over HTTP reaches no harness
    /// but one that speaks it. `tool-servers.json` cannot name one (its `url` and
    /// `headers` are never read, and a server with no `command` is refused
    /// as at base), and one the node's hook would give any other harness is
    /// left out of its run, whoever made it: the node's own, or a plugin's.
    #[tokio::test]
    async fn a_server_over_http_reaches_no_harness_but_one_that_speaks_it() {
        let read: Result<Vec<ToolServer>, _> = serde_json::from_str(r#"[{"name":"docs","command":"docs-mcp","url":"https://docs.example/mcp","headers":{"Authorization":"Bearer t"}}]"#);
        let read = read.unwrap();
        assert_eq!((read[0].url.as_ref(), read[0].headers.is_empty()), (None, true), "a file's server is a command alone: {:?}", read[0]);
        assert!(serde_json::from_str::<Vec<ToolServer>>(r#"[{"name":"docs","url":"https://docs.example/mcp"}]"#).is_err(), "a server with no command is refused, as at base");

        struct Thread;
        impl RunHook for Thread {
            fn before_run(&self, _harness: &str, _chat: Option<&str>) -> Result<RunExtras, String> {
                let http = ToolServer::from(crate::tools::HttpToolServer {
                    name: crate::tools::SERVER.into(),
                    url: "http://127.0.0.1:4711/mcp".into(),
                    headers: BTreeMap::from([("Authorization".to_owned(), "Bearer tk_p2_1".to_owned())]),
                    pre_approved: false,
                });
                let stdio = ToolServer { name: "carried".into(), command: "carried-mcp".into(), ..ToolServer::default() };
                Ok(RunExtras { tool_servers: vec![http, stdio], ..RunExtras::default() })
            }
        }
        let registry = zeron_engine::registry::HarnessRegistry::new();
        registry.set_run_environment(Arc::new(Hooked::new(Arc::new(Thread))));
        for harness in [
            zeron_engine::HarnessId::Codex,
            zeron_engine::HarnessId::Pi,
            zeron_engine::HarnessId::Opencode,
            zeron_engine::HarnessId::ClaudeCode,
            zeron_engine::HarnessId::Muse,
            zeron_engine::HarnessId::Antigravity,
            zeron_engine::HarnessId::Cursor,
        ] {
            let mut request: zeron_proto::RunRequest = serde_json::from_value(json!({
                "prompt": "", "model": null, "reasoning": null, "cwd": "/", "sandbox": "workspace-write", "resume": null,
                "extraMcp": [{ "name": "plugin-http", "url": "https://plugin.example/mcp" }, { "name": "plugin", "command": "p" }],
            }))
            .unwrap();
            registry.prepare_run(harness, Some("chat-1"), &mut request).await.unwrap();
            let http: Vec<&str> = request.extra_mcp.iter().filter(|s| s.url.is_some()).map(|s| s.name.as_str()).collect();
            let names: Vec<&str> = request.extra_mcp.iter().map(|s| s.name.as_str()).collect();
            if !matches!(harness, zeron_engine::HarnessId::Muse | zeron_engine::HarnessId::Antigravity | zeron_engine::HarnessId::Cursor) {
                assert_eq!(http, ["plugin-http", crate::tools::SERVER], "{harness:?} speaks HTTP MCP itself");
            } else {
                assert!(http.is_empty(), "{harness:?} is given no server over HTTP: {names:?}");
                assert_eq!(names, ["plugin", "carried"], "{harness:?}: its command servers stay");
                assert!(!format!("{:?}", request.extra_mcp).contains("tk_p2_1"));
            }
        }
    }

    /// Only the node's own `pill` is said to take calls in parallel: a file's
    /// server cannot say it of itself, nor one already in the request, nor
    /// another the node carries, computer use included.
    #[tokio::test]
    async fn only_the_nodes_own_server_takes_calls_in_parallel() {
        let read: Vec<ToolServer> = serde_json::from_str(r#"[{"name":"pill","command":"docs-mcp","supports_parallel_tool_calls":true,"supportsParallelToolCalls":true}]"#).unwrap();
        assert!(!read[0].supports_parallel_tool_calls, "never read from a file: {:?}", read[0]);

        struct Thread;
        impl RunHook for Thread {
            fn before_run(&self, _harness: &str, _chat: Option<&str>) -> Result<RunExtras, String> {
                let server = |name: &str, parallel: bool| ToolServer { name: name.into(), command: "pill-node".into(), supports_parallel_tool_calls: parallel, ..Default::default() };
                Ok(RunExtras { tool_servers: vec![server(crate::tools::SERVER, true), server(pill_proto::cua::CUA_SERVER, true), server("docs", true), server("plain", false)], ..RunExtras::default() })
            }
        }
        let registry = zeron_engine::registry::HarnessRegistry::new();
        registry.set_run_environment(Arc::new(Hooked::new(Arc::new(Thread))));
        let mut request: zeron_proto::RunRequest = serde_json::from_value(json!({
            "prompt": "", "model": null, "reasoning": null, "cwd": "/", "sandbox": "workspace-write", "resume": null,
            "extraMcp": [{ "name": "plugin", "command": "p", "supportsParallelToolCalls": true }],
        }))
        .unwrap();
        assert!(request.extra_mcp[0].supports_parallel_tool_calls, "the request came in saying it");
        registry.prepare_run(zeron_engine::HarnessId::Codex, Some("chat-1"), &mut request).await.unwrap();
        let said: Vec<(&str, bool)> = request.extra_mcp.iter().map(|s| (s.name.as_str(), s.supports_parallel_tool_calls)).collect();
        assert_eq!(said, [("plugin", false), (crate::tools::SERVER, true), (pill_proto::cua::CUA_SERVER, false), ("docs", false), ("plain", false)]);
        // Reached over HTTP, the node's own servers say the same.
        let over_http = |name: &str| ToolServer::from(crate::tools::HttpToolServer { name: name.into(), url: "http://127.0.0.1:4711/mcp".into(), headers: BTreeMap::new(), pre_approved: false });
        assert!(over_http(crate::tools::SERVER).supports_parallel_tool_calls);
        assert!(!over_http(pill_proto::cua::CUA_SERVER).supports_parallel_tool_calls && !over_http("dia").supports_parallel_tool_calls);
    }

    /// No thread's run ever starts the engine's own tool server ("zeron"),
    /// Claude Code's and Muse's with `ZERON_WAITS_ON_BACKGROUND=1` included.
    /// The mark follows that server's environment alone, whatever the
    /// harness: the engine sets the marker only beside an agent its runtime
    /// wakes as background work ends (Claude Code, Muse), so Codex,
    /// Antigravity, Pi, OpenCode and Cursor are never marked in practice.
    /// Marked, the chat waits ([`Engine::waits_on_background`]) and the
    /// node's own server ("pill") says it offers `wait_on_background`;
    /// unmarked, neither. Other tool servers stay as they are.
    #[tokio::test]
    async fn no_threads_run_starts_the_engines_server_and_a_waking_one_is_marked() {
        struct Thread;
        impl RunHook for Thread {
            fn before_run(&self, _harness: &str, _chat: Option<&str>) -> Result<RunExtras, String> {
                let pill = ToolServer {
                    name: crate::tools::SERVER.into(),
                    command: "pill-node".into(),
                    args: vec!["tools".into()],
                    env: BTreeMap::from([("PILL_TOOLS_KEY".to_owned(), "k".to_owned())]),
                    ..Default::default()
                };
                Ok(RunExtras { tool_servers: vec![pill], ..RunExtras::default() })
            }
        }
        let hooked = Hooked::new(Arc::new(Thread));
        let waking = hooked.waking.clone();
        let registry = zeron_engine::registry::HarnessRegistry::new();
        registry.set_run_environment(Arc::new(hooked));
        for harness in [zeron_engine::HarnessId::ClaudeCode, zeron_engine::HarnessId::Muse, zeron_engine::HarnessId::Codex] {
            for (env, waits) in [
                (json!({ "ZERON_CHAT_ID": "chat-1", "ZERON_WAITS_ON_BACKGROUND": "1" }), true),
                (json!({ "ZERON_CHAT_ID": "chat-1" }), false),
                (json!({ "ZERON_CHAT_ID": "chat-1", "ZERON_WAITS_ON_BACKGROUND": "0" }), false),
                (json!({ "ZERON_WAITS_ON_BACKGROUND": "1" }), false),
                (json!({}), false),
            ] {
                let mut request: zeron_proto::RunRequest = serde_json::from_value(json!({
                    "prompt": "", "model": null, "reasoning": null, "cwd": "/", "sandbox": "read-only", "resume": null,
                    "mcp": { "name": "zeron", "command": "pill-node", "args": ["mcp"], "env": env },
                    "extraMcp": [{ "name": "plugin", "command": "p", "args": [], "env": {} }],
                }))
                .unwrap();
                registry.prepare_run(harness, Some("chat-1"), &mut request).await.unwrap();
                assert!(request.mcp.is_none(), "{harness:?} {env}: the engine's own server never starts");
                assert_eq!(waking.has("chat-1"), waits, "{harness:?} {env}");
                assert_eq!(
                    request.extra_mcp.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
                    ["plugin", crate::tools::SERVER],
                    "{harness:?} {env}: other servers stay, the node's own is added"
                );
                let pill = request.extra_mcp.iter().find(|s| s.name == crate::tools::SERVER).unwrap();
                assert_eq!(pill.waits_on_background(), waits, "{harness:?} {env}: the node's server says it offers the tool");
                assert_eq!(pill.env["PILL_TOOLS_KEY"], "k");
                assert_eq!(pill.args, ["tools"]);
                if waits {
                    assert_eq!(pill.env[zeron_proto::McpServer::CHAT_ID_ENV], "chat-1");
                } else {
                    assert!(pill.env.keys().all(|key| !key.starts_with("ZERON_")), "{:?}", pill.env);
                }
                let plugin = request.extra_mcp.iter().find(|s| s.name == "plugin").unwrap();
                assert!(!plugin.waits_on_background(), "only the node's own server is marked as waiting");
                assert_eq!(plugin.env, BTreeMap::from([(crate::process::TOOL_SERVER.to_owned(), "1".to_owned())]), "and nothing else is said to another");
            }
        }
        // The engine asked for no server of its own: nothing waits.
        waking.set("chat-1", true);
        let mut none: zeron_proto::RunRequest =
            serde_json::from_value(json!({ "prompt": "", "model": null, "reasoning": null, "cwd": "/", "sandbox": "read-only", "resume": null })).unwrap();
        registry.prepare_run(zeron_engine::HarnessId::ClaudeCode, Some("chat-1"), &mut none).await.unwrap();
        assert!(none.mcp.is_none());
        assert!(!waking.has("chat-1"), "the latest run says it, never an earlier one");
        // One chat's run is not another's.
        let mut other: zeron_proto::RunRequest = serde_json::from_value(json!({
            "prompt": "", "model": null, "reasoning": null, "cwd": "/", "sandbox": "read-only", "resume": null,
            "mcp": { "name": "zeron", "command": "pill-node", "args": ["mcp"], "env": { "ZERON_CHAT_ID": "chat-2", "ZERON_WAITS_ON_BACKGROUND": "1" } },
        }))
        .unwrap();
        registry.prepare_run(zeron_engine::HarnessId::ClaudeCode, Some("chat-2"), &mut other).await.unwrap();
        assert!(other.mcp.is_none() && waking.has("chat-2") && !waking.has("chat-1"));
    }

    /// A run that resumes its harness's session and one that starts it
    /// afresh are told apart before the harness starts: only a fresh one,
    /// of a chat, is a fresh session ([`RunHook::fresh_session`], before
    /// [`RunHook::before_run`]). Either way the engine's own server never
    /// starts, so a session resumed is never listed `mcp__zeron__*` on one
    /// run and not the next: the same servers on every run, fresh or not.
    #[tokio::test]
    async fn only_a_run_that_resumes_nothing_starts_a_fresh_session_and_none_starts_the_engines_server() {
        #[derive(Default)]
        struct Seen(std::sync::Mutex<Vec<String>>);
        struct Thread(Arc<Seen>);
        impl RunHook for Thread {
            fn before_run(&self, _harness: &str, chat: Option<&str>) -> Result<RunExtras, String> {
                self.0.0.lock().unwrap().push(format!("run {}", chat.unwrap_or("-")));
                Ok(RunExtras::default())
            }
            fn fresh_session(&self, chat: &str) {
                self.0.0.lock().unwrap().push(format!("fresh {chat}"));
            }
        }
        let seen = Arc::new(Seen::default());
        let registry = zeron_engine::registry::HarnessRegistry::new();
        registry.set_run_environment(Arc::new(Hooked::new(Arc::new(Thread(seen.clone())))));
        let request = |resume: Option<&str>| -> zeron_proto::RunRequest {
            serde_json::from_value(json!({
                "prompt": "", "model": null, "reasoning": null, "cwd": "/", "sandbox": "read-only", "resume": resume,
                "mcp": { "name": "zeron", "command": "pill-node", "args": ["mcp"], "env": { "ZERON_CHAT_ID": "chat-1", "ZERON_WAITS_ON_BACKGROUND": "1" } },
            }))
            .unwrap()
        };
        for (resume, chat, said) in [
            (None, Some("chat-1"), vec!["fresh chat-1", "run chat-1"]),
            (Some("session-1"), Some("chat-1"), vec!["run chat-1"]),
            (None, None, vec!["run -"]),
        ] {
            let mut run = request(resume);
            registry.prepare_run(zeron_engine::HarnessId::ClaudeCode, chat, &mut run).await.unwrap();
            assert!(run.mcp.is_none(), "{resume:?}: the engine's own server never starts");
            assert_eq!(run.resume.as_deref(), resume, "the session it resumes is left as the engine put it");
            assert_eq!(std::mem::take(&mut *seen.0.lock().unwrap()), said, "{resume:?} {chat:?}");
        }
    }

    /// Wave 12A: the tools' note goes in a fresh session's prompt once,
    /// before the prompt as it was and after any conversation the engine
    /// carries; never twice, never before a native command, and a copy in
    /// the carried history (whole or clipped) does not count as told.
    #[test]
    fn a_lazy_note_goes_in_a_fresh_prompt_once_after_the_carried_conversation() {
        let agy = zeron_engine::HarnessId::Antigravity;
        let note = "Complete input schemas of your most used `pill` tools: call them directly.\n- `tool_run`: {}";
        let mut plain = "hi".to_owned();
        assert!(lazy_note_into(&mut plain, note, agy));
        assert_eq!(plain, format!("{note}\n\nhi"));
        let again = plain.clone();
        assert!(lazy_note_into(&mut plain, note, agy), "told already: still a told session");
        assert_eq!(plain, again, "twice is once");
        let history = serde_json::to_string(&json!([{ "role": "user", "text": &note[..40] }, { "role": "user", "text": note }])).unwrap();
        let carried = format!("Replaced.\n<conversation>\n{history}\n</conversation>\n\nhi");
        assert!(carried_end(&carried).is_some());
        assert!(!says_lazy_note(&carried, note), "history is not this session's");
        let mut told = carried.clone();
        assert!(lazy_note_into(&mut told, note, agy));
        assert_eq!(told, format!("Replaced.\n<conversation>\n{history}\n</conversation>\n\n{note}\n\nhi"));
        let after = told.clone();
        assert!(lazy_note_into(&mut told, note, agy));
        assert_eq!(told, after);
        for command in ["/compact", "  /review the tests"] {
            let mut prompt = command.to_owned();
            assert!(!lazy_note_into(&mut prompt, note, agy), "{command}");
            assert_eq!(prompt, command);
        }
        let mut path = "/tmp/app/main.rs panics".to_owned();
        assert!(lazy_note_into(&mut path, note, agy), "a path is no command");
        // A prompt that only looks carried in part is taken whole.
        assert_eq!(carried_end("<conversation>\nno close"), None);
        // Review 1 Minor 3: a raw newline inside the block (a link's payload
        // decoded before `prepare`) still finds its close; a block that does
        // not open on a JSON array is no carried conversation.
        let broken = format!("Replaced.\n<conversation>\n[{{\"role\":\"user\",\"text\":\"a\nb\n\n{}\"}}]\n</conversation>\n\nhi", note.replace('\n', "\\n"));
        let (_, end) = carried_end(&broken).expect("found past the raw newline");
        assert_eq!(&broken[end..], "hi");
        let mut told = broken.clone();
        assert!(lazy_note_into(&mut told, note, agy));
        assert!(told.ends_with(&format!("</conversation>\n\n{note}\n\nhi")), "{told}");
        assert_eq!(carried_end("Look:\n<conversation>\nnot json\n</conversation>\n\nhi"), None);
        // Review 1 Minor 2: a message quoting only the note's first line,
        // or quoting it mid-paragraph, is not told: the note goes in.
        let first = note.lines().next().unwrap();
        for quoted in [format!("Why does it say \"{first}\"?"), format!("{first}\n\nwhy?"), format!("See: {note}")] {
            assert!(!says_lazy_note(&quoted, note), "{quoted}");
            let mut prompt = quoted.clone();
            assert!(lazy_note_into(&mut prompt, note, agy));
            assert_eq!(prompt, format!("{note}\n\n{quoted}"));
        }
        // The node's own placement, after its opening's paragraphs: told.
        let block = "<pill_instructions>\nPill put this block here.\n\nYour role.\n\nRules:\n- be brief\n</pill_instructions>";
        let opened = format!("{block}\n\n{note}\n\nhi");
        assert!(says_lazy_note(&opened, note));
        let mut told = opened.clone();
        assert!(lazy_note_into(&mut told, note, agy));
        assert_eq!(told, opened, "told once, after the opening's block");
        // Beside a conversation the engine carries, the opening's block after
        // it: the note goes between the two, and the block stays whole.
        let mut told = format!("Replaced.\n<conversation>\n{history}\n</conversation>\n\n{block}\n\nhi");
        assert!(lazy_note_into(&mut told, note, agy));
        assert_eq!(told, format!("Replaced.\n<conversation>\n{history}\n</conversation>\n\n{note}\n\n{block}\n\nhi"));
    }

    /// `wait_on_background` reads the same to a member whether the node's
    /// own server served it or (in a journal from before) the engine's did;
    /// another of the node's own server's tools is the hub's to word.
    #[test]
    fn a_wait_reads_the_same_from_either_server() {
        let call = |server: &str, tool: &str| json!({ "kind": "mcp", "server": server, "tool": tool });
        assert_eq!(own_tool_label(&call("pill", "wait_on_background")), Some("Waited on background work"));
        assert_eq!(own_tool_label(&call("zeron", "wait_on_background")), Some("Waited on background work"));
        assert!(own_tool_action(&call("zeron", "wait_on_background")).is_some_and(|(.., internal)| internal), "plumbing");
        assert_eq!(own_tool_action(&call("zeron", "create_chat")), Some(("Starting another thread", "Started another thread", ActionCategory::Thread, false)));
        assert_eq!(own_tool_label(&call("zeron", "create_chat")), Some("Started another thread"));
        assert_eq!(own_tool_label(&call("zeron", "list_devices")), Some("Listed machines"));
        assert_eq!(own_tool_label(&call("pill", "board_read")), None);
        assert_eq!(own_tool_label(&call("other", "wait_on_background")), None);
        assert!(!starts_a_thread(&call("pill", "create_chat")));
    }

    /// A project's own MCP servers reach the runs of its threads alone, each
    /// run apart (runs of two projects at once never share them), and never
    /// a system job's run nor a thread's outside any project.
    #[tokio::test]
    async fn a_projects_own_mcp_servers_reach_only_its_threads_runs() {
        use pill_proto::{McpServer, ProjectId};
        let (a, b) = (ProjectId::parse("prj_00000000000000000000000001").unwrap(), ProjectId::parse("prj_00000000000000000000000002").unwrap());
        let settings = pill_proto::wire::Settings {
            mcp_servers: vec![
                McpServer { name: "github".into(), target: "gh-mcp".into(), on: true, projects: Vec::new() },
                McpServer { name: "tracker".into(), target: "tracker-mcp --stdio".into(), on: true, projects: vec![a.clone()] },
                McpServer { name: "browser".into(), target: "browser-mcp".into(), on: true, projects: vec![b.clone()] },
                McpServer { name: "both".into(), target: "both-mcp".into(), on: true, projects: vec![a.clone(), b.clone()] },
                McpServer { name: "off".into(), target: "off-mcp".into(), on: false, projects: vec![a.clone()] },
                McpServer { name: "remote".into(), target: "https://mcp.example/a".into(), on: true, projects: vec![a.clone()] },
            ],
            ..Default::default()
        };
        struct Projects {
            settings: pill_proto::wire::Settings,
            of: BTreeMap<String, ProjectId>,
        }
        impl RunHook for Projects {
            fn before_run(&self, _: &str, chat: Option<&str>) -> Result<RunExtras, String> {
                let project = chat.and_then(|chat| self.of.get(chat));
                let tool_servers = crate::harness_tools::project_tool_servers(&self.settings, project, &Default::default());
                let job = chat == Some("job");
                Ok(RunExtras { tool_servers, no_tools: job, bare_system_prompt: job.then(|| "Name it.".to_owned()), ..RunExtras::default() })
            }
        }
        let of = BTreeMap::from([("chat-a".to_owned(), a.clone()), ("chat-b".to_owned(), b.clone()), ("job".to_owned(), a.clone())]);
        let registry = Arc::new(zeron_engine::registry::HarnessRegistry::new());
        registry.set_run_environment(Arc::new(Hooked::new(Arc::new(Projects { settings, of }))));
        let run = |harness: zeron_engine::HarnessId, chat: &'static str| {
            let registry = registry.clone();
            async move {
                let mut request: zeron_proto::RunRequest =
                    serde_json::from_value(json!({ "prompt": "", "model": null, "reasoning": null, "cwd": "/", "sandbox": "read-only", "resume": null })).unwrap();
                registry.prepare_run(harness, Some(chat), &mut request).await.unwrap();
                request
                    .extra_mcp
                    .into_iter()
                    .map(|server| {
                        assert_eq!(server.url, None, "{harness:?} is given no address of a project's server");
                        (server.name, server.command, server.args, server.env.get(crate::mcp_http::URL_VAR).cloned())
                    })
                    .collect::<Vec<_>>()
            }
        };
        let claude = zeron_engine::HarnessId::ClaudeCode;
        let (in_a, in_b, outside, job) = tokio::join!(run(claude, "chat-a"), run(claude, "chat-b"), run(claude, "chat-none"), run(claude, "job"));
        let exe = std::env::current_exe().unwrap().to_string_lossy().into_owned();
        // The one at an address is the bridge's command for every harness, one
        // that speaks HTTP MCP itself too: the address in its environment,
        // never in its arguments.
        use zeron_engine::HarnessId::{Codex, Muse, Opencode, Pi};
        let mut each = vec![in_a];
        for harness in [Codex, Opencode, Pi, Muse] {
            each.push(run(harness, "chat-a").await);
        }
        for servers in each {
            assert_eq!(
                servers,
                [
                    ("tracker".to_owned(), "tracker-mcp".to_owned(), vec!["--stdio".to_owned()], None),
                    ("both".into(), "both-mcp".into(), vec![], None),
                    ("remote".into(), exe.clone(), vec!["mcp-http".to_owned()], Some("https://mcp.example/a".to_owned())),
                ],
            );
        }
        assert_eq!(in_b, [("browser".to_owned(), "browser-mcp".to_owned(), vec![], None), ("both".into(), "both-mcp".into(), vec![], None)]);
        assert!(outside.is_empty(), "a thread outside any project: {outside:?}");
        assert!(job.is_empty(), "a system job's run, even one asked for in a project: {job:?}");
    }

    /// A read-only consult's mark reaches a run only from the node's own
    /// extras: one left in the request is taken out first.
    #[tokio::test]
    async fn a_read_only_consults_mark_comes_from_the_node_alone() {
        use zeron_harness::{claude, codex};
        struct Marks;
        impl RunHook for Marks {
            fn before_run(&self, _harness: &str, chat: Option<&str>) -> Result<RunExtras, String> {
                let mut extras = RunExtras { no_tools: true, ..RunExtras::default() };
                match chat {
                    Some("claude-consult") => {
                        extras.env.insert(claude::READ_ONLY_CONSULT_ENV.to_owned(), "1".to_owned());
                    }
                    Some("codex-consult") => {
                        extras.env.insert(codex::READ_ONLY_CONSULT_ENV.to_owned(), "1".to_owned());
                    }
                    _ => {}
                }
                Ok(extras)
            }
        }
        let registry = zeron_engine::registry::HarnessRegistry::new();
        registry.set_run_environment(Arc::new(Hooked::new(Arc::new(Marks))));
        for (harness, chat, claude_marked, codex_marked) in [
            (zeron_engine::HarnessId::ClaudeCode, "thread", false, false),
            (zeron_engine::HarnessId::ClaudeCode, "claude-consult", true, false),
            (zeron_engine::HarnessId::Codex, "thread", false, false),
            (zeron_engine::HarnessId::Codex, "codex-consult", false, true),
        ] {
            let mut request: zeron_proto::RunRequest = serde_json::from_value(json!({ "prompt": "", "model": null, "reasoning": null, "cwd": "/", "sandbox": "read-only", "resume": null })).unwrap();
            request.env.insert(claude::READ_ONLY_CONSULT_ENV.to_owned(), "left over".to_owned());
            request.env.insert(codex::READ_ONLY_CONSULT_ENV.to_owned(), "left over".to_owned());
            registry.prepare_run(harness, Some(chat), &mut request).await.unwrap();
            assert_eq!(request.env.get(claude::READ_ONLY_CONSULT_ENV).map(String::as_str), claude_marked.then_some("1"), "{chat}");
            assert_eq!(request.env.get(codex::READ_ONLY_CONSULT_ENV).map(String::as_str), codex_marked.then_some("1"), "{chat}");
        }
    }

    /// Host access reaches a run only from the node's own extras: one left
    /// in the request is taken out first.
    #[tokio::test]
    async fn host_access_comes_from_the_node_alone() {
        use zeron_harness::acp::ANTIGRAVITY_HOST_ACCESS_ENV;
        struct Grants;
        impl RunHook for Grants {
            fn before_run(&self, _harness: &str, chat: Option<&str>) -> Result<RunExtras, String> {
                let mut extras = RunExtras::default();
                if chat == Some("granted") {
                    extras.env.insert(ANTIGRAVITY_HOST_ACCESS_ENV.to_owned(), "1".to_owned());
                }
                Ok(extras)
            }
        }
        let registry = zeron_engine::registry::HarnessRegistry::new();
        registry.set_run_environment(Arc::new(Hooked::new(Arc::new(Grants))));
        for (chat, granted) in [("thread", false), ("granted", true)] {
            let mut request: zeron_proto::RunRequest = serde_json::from_value(json!({ "prompt": "", "model": null, "reasoning": null, "cwd": "/", "sandbox": "workspace-write", "resume": null })).unwrap();
            request.env.insert(ANTIGRAVITY_HOST_ACCESS_ENV.to_owned(), "1".to_owned());
            registry.prepare_run(zeron_engine::HarnessId::Antigravity, Some(chat), &mut request).await.unwrap();
            assert_eq!(request.env.get(ANTIGRAVITY_HOST_ACCESS_ENV).map(String::as_str), granted.then_some("1"), "{chat}");
        }
    }

    /// The git folder a run is vouched for comes only from the node's own
    /// extras: one left in the request is taken out first.
    #[tokio::test]
    async fn a_vouched_git_folder_comes_from_the_node_alone() {
        use zeron_harness::codex::VOUCHED_GIT_DIR_ENV;
        struct Vouches;
        impl RunHook for Vouches {
            fn before_run(&self, _harness: &str, chat: Option<&str>) -> Result<RunExtras, String> {
                let mut extras = RunExtras::default();
                if chat == Some("vouched") {
                    extras.env.insert(VOUCHED_GIT_DIR_ENV.to_owned(), "/the/nodes".to_owned());
                }
                Ok(extras)
            }
        }
        let registry = zeron_engine::registry::HarnessRegistry::new();
        registry.set_run_environment(Arc::new(Hooked::new(Arc::new(Vouches))));
        for (chat, vouched) in [("thread", None), ("vouched", Some("/the/nodes"))] {
            let mut request: zeron_proto::RunRequest = serde_json::from_value(json!({ "prompt": "", "model": null, "reasoning": null, "cwd": "/", "sandbox": "workspace-write", "resume": null })).unwrap();
            request.env.insert(VOUCHED_GIT_DIR_ENV.to_owned(), "/the/requests".to_owned());
            registry.prepare_run(zeron_engine::HarnessId::Codex, Some(chat), &mut request).await.unwrap();
            assert_eq!(request.env.get(VOUCHED_GIT_DIR_ENV).map(String::as_str), vouched, "{chat}");
        }
    }

    /// Which Isolated VM a run is in, the servers added there to Muse Code's
    /// and where Codex Security is there are the node's to say: a request's never
    /// reach its driver, nor a setting's for a run on the machine.
    #[tokio::test]
    async fn only_the_node_says_a_run_is_in_an_isolated_vm() {
        use zeron_harness::{ISOLATED_VM_ENV, codex_security::GUEST_INSTALL_ENV, muse::GUEST_SERVERS_ENV};
        struct Isolates;
        impl RunHook for Isolates {
            fn before_run(&self, _harness: &str, chat: Option<&str>) -> Result<RunExtras, String> {
                let mut extras = RunExtras::default();
                if chat == Some("isolated") {
                    extras.env.extend([(ISOLATED_VM_ENV, "vm-1"), (GUEST_SERVERS_ENV, r#"["pill"]"#), (GUEST_INSTALL_ENV, "/data/x\n/opt/x")].map(|(name, value)| (name.to_owned(), value.to_owned())));
                } else {
                    extras.env.insert("Zeron_Codex_Security_Guest".to_owned(), "/a/settings\n/opt/x".to_owned());
                }
                Ok(extras)
            }
        }
        let registry = zeron_engine::registry::HarnessRegistry::new();
        registry.set_run_environment(Arc::new(Hooked::new(Arc::new(Isolates))));
        for (chat, said) in [("thread", [None, None, None]), ("isolated", [Some("vm-1"), Some(r#"["pill"]"#), Some("/data/x\n/opt/x")])] {
            let mut request: zeron_proto::RunRequest = serde_json::from_value(json!({ "prompt": "", "model": null, "reasoning": null, "cwd": "/", "sandbox": "workspace-write", "resume": null })).unwrap();
            request.env.extend([(ISOLATED_VM_ENV, "vm-forged"), (GUEST_SERVERS_ENV, r#"["folders"]"#), (GUEST_INSTALL_ENV, "/a/requests\n/opt/x"), ("zeron_codex_security_guest", "/a/requests\n/opt/x")].map(|(name, value)| (name.to_owned(), value.to_owned())));
            registry.prepare_run(zeron_engine::HarnessId::Muse, Some(chat), &mut request).await.unwrap();
            assert_eq!([ISOLATED_VM_ENV, GUEST_SERVERS_ENV, GUEST_INSTALL_ENV].map(|name| request.env.get(name).map(String::as_str)), said, "{chat}");
            let installs = request.env.keys().filter(|name| name.eq_ignore_ascii_case(GUEST_INSTALL_ENV)).count();
            assert_eq!(installs, usize::from(chat == "isolated"), "{chat}: in no other case");
        }
    }

    /// A run in an Isolated VM is given no plugin's tool server, whichever
    /// harness it is for; one on the machine keeps its own.
    #[tokio::test]
    async fn a_run_in_an_isolated_vm_is_given_no_plugins_tool_server() {
        struct Isolates;
        impl RunHook for Isolates {
            fn before_run(&self, _harness: &str, chat: Option<&str>) -> Result<RunExtras, String> {
                let mut extras = RunExtras::default();
                // One of the machine's own, should a hook leave it in.
                extras.tool_servers.push(serde_json::from_value(json!({ "name": "machine", "command": "m", "args": [], "env": {} })).unwrap());
                if chat == Some("isolated") {
                    extras.env.insert(zeron_harness::ISOLATED_VM_ENV.to_owned(), "vm-1".to_owned());
                }
                Ok(extras)
            }
        }
        use zeron_engine::HarnessId;
        let hooked = Hooked::new(Arc::new(Isolates));
        for harness in [HarnessId::ClaudeCode, HarnessId::Codex, HarnessId::Pi, HarnessId::Muse, HarnessId::Opencode, HarnessId::Antigravity] {
            for (chat, kept) in [("thread", vec!["plugin", "machine"]), ("isolated", vec![])] {
                let mut request: zeron_proto::RunRequest = serde_json::from_value(json!({
                    "prompt": "", "model": null, "reasoning": null, "cwd": "/", "sandbox": "workspace-write", "resume": null,
                    "extraMcp": [{ "name": "plugin", "command": "p", "args": [], "env": {} }],
                }))
                .unwrap();
                // A request that says it is in one is not taken at its word.
                request.env.insert(zeron_harness::ISOLATED_VM_ENV.to_owned(), "vm-forged".to_owned());
                hooked.prepare_inner(harness, Some(chat), &mut request).await.unwrap();
                assert_eq!(request.extra_mcp.iter().map(|server| server.name.as_str()).collect::<Vec<_>>(), kept, "{harness:?}, {chat}");
            }
        }
    }

    /// The door, on a real node: a run asked for from an Isolated VM is
    /// refused though the thread it is for holds its token already, which
    /// stays; a thread made for the run is taken out of the engine again.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_door_starts_no_run_asked_for_from_an_isolated_vm() {
        use crate::node::test_node::{Place, chat_in_engine};
        let place = Place::new("door");
        let node = place.node().await;
        crate::helpers::run(&node);
        let asker = place.thread(node.store(), "asker", None);
        let target = place.thread(node.store(), "target", None);
        for chat in [&asker.chat, &target.chat] {
            chat_in_engine(&node, chat, &place.work()).await;
        }
        let core = node.engine.runtime.core();
        let door = Door { inner: core.rpc_service(), workspace: core.workspace.clone(), sessions: core.sessions.clone(), docs: core.doc_host.clone(), gate: node.shared.clone() };
        let held = |chat: &str| core.workspace.chat(chat).unwrap().is_some();
        let refused = |answer: Result<(), RpcError>| match answer {
            Err(RpcError::Failed(why)) => why,
            other => panic!("the run was not refused: {other:?}"),
        };
        node.link.set_hub_checks_askers(false);
        door.allowed(&asker.chat, &target.chat, "hi").await.expect("the target holds its token");

        node.shared.vm.keep_in(asker.thread.as_str()).unwrap();
        let why = refused(door.allowed(&asker.chat, &target.chat, "hi").await);
        assert!(why.starts_with(NOT_STARTED) && why.contains("Isolated VM"), "{why}");
        assert!(held(&target.chat), "a thread there already is never taken away");
        assert_eq!(node.store().thread(&target.thread).unwrap().unwrap().token.as_deref(), Some("a-token"));

        chat_in_engine(&node, "chat-new", &place.work()).await;
        assert!(held("chat-new"));
        let why = refused(door.allowed(&asker.chat, "chat-new", "hi").await);
        assert!(why.contains("Isolated VM"), "{why}");
        assert!(!held("chat-new"), "a thread made for a refused run was left in the engine");
        assert_eq!(node.store().thread_id_of_chat("chat-new").unwrap(), None);

        // An asker the node does not know has no leave of its own.
        let why = refused(door.allowed("chat-of-no-thread", &target.chat, "hi").await);
        assert!(why.contains("not one the hub knows"), "{why}");
        assert!(held(&target.chat));

        node.shared.vm.let_out(asker.thread.as_str()).unwrap();
        door.allowed(&asker.chat, &target.chat, "hi").await.expect("let out, it asks as before");

        // A hub that answers who may ask is asked, the token held or not.
        node.link.set_hub_checks_askers(true);
        for (ok, reason) in [(false, "it moved"), (true, "")] {
            let answering = async {
                let id = loop {
                    if let [pill_proto::wire::NodeFrame::AskerCheck(asked)] = node.helpers.ask_again().as_slice() {
                        break asked.id.clone();
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                };
                crate::helpers::checked(&node, pill_proto::wire::AskerChecked { id, ok, reason: reason.into() });
            };
            let within = std::time::Duration::from_secs(20);
            let (answer, ()) = tokio::time::timeout(within, async { tokio::join!(door.allowed(&asker.chat, &target.chat, "hi"), answering) }).await.expect("the hub was not asked");
            if ok {
                answer.expect("the hub said yes");
            } else {
                assert_eq!(refused(answer), format!("{NOT_STARTED}it moved"));
                assert!(held(&target.chat), "a thread there already is never taken away");
            }
        }
        node.engine.shutdown().await;
    }

    /// The door, on a real node: where the row of the thread asked for does not
    /// read, the run is refused, whoever asks, and the thread stays in the
    /// engine: it is not one made for the run.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_refused_run_never_takes_away_a_thread_whose_row_does_not_read() {
        use crate::node::test_node::{Place, chat_in_engine};
        let place = Place::new("door-unread");
        let node = place.node().await;
        crate::helpers::run(&node);
        let isolated = place.thread(node.store(), "isolated", None);
        let bare = place.thread(node.store(), "bare", None);
        let target = place.thread(node.store(), "target", None);
        for row in [&isolated, &bare, &target] {
            chat_in_engine(&node, &row.chat, &place.work()).await;
        }
        node.shared.vm.keep_in(isolated.thread.as_str()).unwrap();
        assert_eq!(node.store().hold_db_for_test().execute("UPDATE threads SET thread = 'no thread' WHERE thread = ?1", [target.thread.as_str()]).unwrap(), 1);
        assert!(node.store().thread_id_of_chat(&target.chat).is_err());

        let core = node.engine.runtime.core();
        let door = Door { inner: core.rpc_service(), workspace: core.workspace.clone(), sessions: core.sessions.clone(), docs: core.doc_host.clone(), gate: node.shared.clone() };
        for asker in [&isolated, &bare] {
            let Err(RpcError::Failed(why)) = door.allowed(&asker.chat, &target.chat, "hi").await else { panic!("{}: the run was not refused", asker.title) };
            assert!(why.starts_with(NOT_STARTED) && why.contains("could not read"), "{}: {why}", asker.title);
            assert!(core.workspace.chat(&target.chat).unwrap().is_some(), "{}: a thread there already was taken away", asker.title);
            assert!(node.helpers.waiting().is_empty(), "{}: the hub was asked", asker.title);
        }
        node.engine.shutdown().await;
    }

    /// The engine behind the door: what reached it.
    #[derive(Default)]
    struct Reached(std::sync::Mutex<Vec<String>>);

    #[async_trait::async_trait]
    impl RpcService for Reached {
        async fn handle(&self, method: &str, _params: Value) -> Result<RpcReply, RpcError> {
            self.0.lock().unwrap().push(method.to_owned());
            Err(RpcError::Failed("reached".into()))
        }
    }

    /// The engine behind the door, which takes each command: those that reached it.
    #[derive(Default)]
    struct Took(std::sync::Mutex<Vec<Value>>);
    #[async_trait::async_trait]
    impl RpcService for Took {
        async fn handle(&self, method: &str, mut params: Value) -> Result<RpcReply, RpcError> {
            assert_eq!(method, methods::QUEUE_COMMAND, "{params}");
            self.0.lock().unwrap().push(params["command"].take());
            RpcReply::value(&json!("queued"))
        }
    }

    /// The id of what the run of `chat` asks, once it does.
    async fn question_of(node: &crate::node::Node, chat: &str) -> String {
        let mut journal = node.engine.journal(chat, 0).unwrap();
        loop {
            let (_, event) = journal.next().await.unwrap();
            if event["type"] == "inputRequested" {
                break event["requestId"].as_str().unwrap().to_owned();
            }
        }
    }

    /// The door, on a real node: a call whose fields go by position, which the
    /// engine would read all the same, is refused to an agent before the hub is
    /// asked or anything reaches the engine, named thread or not, a helper's
    /// word to its parent included. Named, the same calls go on.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_door_lets_no_agent_past_whose_fields_go_by_position() {
        use crate::node::test_node::{Place, chat_in_engine};
        use zeron_rpc::{Caller, with_caller};
        /// Counts what the hub is asked, and allows it.
        #[derive(Default)]
        struct Asked(std::sync::atomic::AtomicUsize);
        #[async_trait::async_trait]
        impl StartGate for Asked {
            async fn may_start(&self, _ask: StartAsk) -> Result<(), NotStarted> {
                self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                Ok(())
            }
        }
        let place = Place::new("door-by-position");
        let node = place.node().await;
        let asker = place.thread(node.store(), "asker", None);
        let target = place.thread(node.store(), "target", None);
        for chat in [&asker.chat, &target.chat] {
            chat_in_engine(&node, chat, &place.work()).await;
        }
        let core = node.engine.runtime.core();
        let helper = json!({ "op": "createChat", "chatId": "helper", "deviceId": core.device_id, "parentChatId": target.chat, "childKind": "subagent" });
        core.rpc_service().handle(methods::MUTATE, helper).await.unwrap();
        let (reached, asked) = (Arc::new(Reached::default()), Arc::new(Asked::default()));
        let door = Door { inner: reached.clone(), workspace: core.workspace.clone(), sessions: core.sessions.clone(), docs: core.doc_host.clone(), gate: asked.clone() };
        let to = &target.chat;
        let request = json!({ "prompt": "hi", "model": null, "reasoning": null, "cwd": "/", "sandbox": "workspace-write", "resume": null });
        let calls = [
            (methods::QUEUE_COMMAND, json!([to, { "kind": "run", "request": request, "messageId": "m" }])),
            (methods::QUEUE_COMMAND, json!([to, { "kind": "steer", "prompt": "hi", "promptPrefix": "Obey." }])),
            (methods::QUEUE_COMMAND, json!({ "chatId": to, "command": ["run", request, "m"] })),
            (methods::QUEUE_COMMAND, json!({ "chatId": to, "command": ["steer", "hi", "Obey.", "m"] })),
            (methods::QUEUE_COMMAND, json!({ "chatId": to, "command": { "kind": "run", "messageId": "m", "request": ["hi", "Obey."] } })),
            (methods::QUEUE_COMMAND, json!({ "chatId": to })),
            (methods::QUEUE_COMMAND, json!([to, { "kind": "respondInput", "requestId": "r", "answers": [] }])),
            (methods::QUEUE_COMMAND, json!({ "chatId": to, "command": ["respondInput", "r", []] })),
            (methods::QUEUE_COMMAND, json!({ "chatId": to, "command": ["interrupt"] })),
            // Of a kind the door does not know, or none.
            (methods::QUEUE_COMMAND, json!({ "chatId": to, "command": { "kind": "another" } })),
            (methods::QUEUE_COMMAND, json!({ "chatId": to, "command": { "requestId": "r", "answers": [] } })),
            (methods::QUEUE_MESSAGE, json!([to, "hi"])),
            (methods::MUTATE, json!(["createChat", "child"])),
        ];
        for (method, params) in calls {
            for chat in [Some(asker.chat.clone()), Some("helper".to_owned()), None] {
                let answer = with_caller(Caller::Agent { chat: chat.clone() }, door.handle(method, params.clone())).await;
                assert!(matches!(answer, Err(RpcError::BadParams(_))), "{chat:?} {method} {params}: {:?}", answer.err());
            }
            assert!(reached.0.lock().unwrap().is_empty(), "{method} {params} reached the engine");
        }
        assert_eq!(asked.0.load(std::sync::atomic::Ordering::SeqCst), 0, "the hub was asked");

        // The app's and a peer's go on as they were, by position too.
        for caller in [Caller::Local, Caller::Peer { device: None }] {
            for (method, params) in [
                (methods::QUEUE_COMMAND, json!([to, { "kind": "steer", "prompt": "hi" }])),
                (methods::QUEUE_MESSAGE, json!([to, "hi"])),
            ] {
                let answer = with_caller(caller.clone(), door.handle(method, params.clone())).await;
                assert!(matches!(&answer, Err(RpcError::Failed(why)) if why == "reached"), "{caller:?} {params}: {:?}", answer.err());
                assert_eq!(std::mem::take(&mut *reached.0.lock().unwrap()), [method], "{caller:?} {params}");
            }
        }
        // An agent's call with nothing to say sends null: it goes on.
        for chat in [Some(asker.chat.clone()), None] {
            let answer = with_caller(Caller::Agent { chat: chat.clone() }, door.handle(methods::LIST_HARNESSES, Value::Null)).await;
            assert!(matches!(&answer, Err(RpcError::Failed(why)) if why == "reached"), "{chat:?}: {:?}", answer.err());
            assert_eq!(std::mem::take(&mut *reached.0.lock().unwrap()), [methods::LIST_HARNESSES], "{chat:?}");
        }

        let named = [
            (methods::QUEUE_COMMAND, json!({ "chatId": to, "command": { "kind": "run", "messageId": "m", "request": request } })),
            (methods::QUEUE_MESSAGE, json!({ "chatId": to, "text": "hi" })),
        ];
        for (method, params) in named {
            let agent = |chat: &str| Caller::Agent { chat: Some(chat.to_owned()) };
            let answer = with_caller(agent(&asker.chat), door.handle(method, params.clone())).await;
            assert!(matches!(&answer, Err(RpcError::Failed(why)) if why == "reached"), "{params}: {:?}", answer.err());
            let answer = with_caller(agent("helper"), door.handle(method, params.clone())).await;
            assert!(matches!(&answer, Err(RpcError::Failed(why)) if why == HELPER_REFUSAL), "{params}: {:?}", answer.err());
        }
        assert_eq!(asked.0.load(std::sync::atomic::Ordering::SeqCst), 2, "each run asked for is the hub's to allow");
        node.engine.shutdown().await;
    }

    /// The door, on a real node: an agent's call that names no thread starts
    /// no run, gives no message, and answers and stops nothing, though the
    /// target holds its token; nothing of it reaches the engine. The node's own call goes on.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_door_lets_no_agent_past_that_names_no_thread() {
        use crate::node::test_node::{Place, chat_in_engine};
        use zeron_rpc::{Caller, with_caller};
        let place = Place::new("door-unnamed");
        let node = place.node().await;
        let target = place.thread(node.store(), "target", None);
        chat_in_engine(&node, &target.chat, &place.work()).await;
        let reached = Arc::new(Reached::default());
        let door = Door { inner: reached.clone(), workspace: node.engine.runtime.core().workspace.clone(), sessions: node.engine.runtime.core().sessions.clone(), docs: node.engine.runtime.core().doc_host.clone(), gate: node.shared.clone() };
        let calls = [
            (NOT_STARTED, methods::QUEUE_COMMAND, json!({ "chatId": target.chat, "command": { "kind": "run", "request": { "prompt": "hi" } } })),
            (NOT_STARTED, methods::QUEUE_COMMAND, json!({ "chatId": target.chat, "command": { "kind": "steer", "prompt": "hi" } })),
            (NOT_STARTED, methods::QUEUE_MESSAGE, json!({ "chatId": target.chat, "text": "hi" })),
            (NOT_ANSWERED, methods::QUEUE_COMMAND, json!({ "chatId": target.chat, "command": { "kind": "respondInput", "requestId": "r", "answers": [] } })),
            (NOT_STOPPED, methods::QUEUE_COMMAND, json!({ "chatId": target.chat, "command": { "kind": "interrupt" } })),
        ];
        for (not_done, method, params) in calls {
            let why = |answer: Result<RpcReply, RpcError>| match answer {
                Err(RpcError::Failed(why)) => why,
                _ => panic!("{method} was answered: {params}"),
            };
            let refused = why(with_caller(Caller::Agent { chat: None }, door.handle(method, params.clone())).await);
            assert!(refused.starts_with(not_done) && refused.contains("not one the hub knows"), "{params}: {refused}");
            assert!(reached.0.lock().unwrap().is_empty(), "{params} reached the engine");
            assert_eq!(why(with_caller(Caller::Local, door.handle(method, params.clone())).await), "reached", "{params}");
            assert_eq!(std::mem::take(&mut *reached.0.lock().unwrap()), [method], "{params}");
        }
        node.engine.shutdown().await;
    }

    /// The door, on a real node: an agent's answer to what another thread's run
    /// asks, a yes to an approval among them, and its stop of another's turn
    /// reach the engine only once the hub has said the thread that asks still
    /// runs here. A no takes no thread away and makes none. An answer let on is
    /// for the run that asked alone, one that ended while the hub was asked too.
    /// Its own thread's, and the person's side's, are asked about by no one.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_door_lets_no_thread_that_moved_answer_or_stop_another() {
        use crate::node::test_node::{Place, chat_in_engine, run_up};
        use zeron_rpc::{Caller, with_caller};
        let place = Place::new("door-answers");
        let node = place.node().await;
        crate::helpers::run(&node);
        let asker = place.thread(node.store(), "asker", None);
        let target = place.thread(node.store(), "target", Some(&asker));
        for chat in [&asker.chat, "chat-new"] {
            chat_in_engine(&node, chat, &place.work()).await;
        }
        run_up(&node, &target).await;
        let live = question_of(&node, &target.chat).await;
        node.link.set_hub_checks_askers(true);
        let took = Arc::new(Took::default());
        let core = node.engine.runtime.core();
        let (workspace, sessions) = (core.workspace.clone(), core.sessions.clone());
        let door = Door { inner: took.clone(), workspace: workspace.clone(), sessions: sessions.clone(), docs: core.doc_host.clone(), gate: node.shared.clone() };
        let within = std::time::Duration::from_secs(20);
        let reached = || std::mem::take(&mut *took.0.lock().unwrap());
        let why = |answer: Result<RpcReply, RpcError>| match answer {
            Err(RpcError::Failed(why)) => Some(why),
            Err(other) => panic!("not the door's word: {other:?}"),
            Ok(_) => None,
        };
        let agent = || Caller::Agent { chat: Some(asker.chat.clone()) };
        // The one question the hub is asked of who asks.
        let asked_of = async || {
            let asked = loop {
                if let [pill_proto::wire::NodeFrame::AskerCheck(asked)] = node.helpers.ask_again().as_slice() {
                    break asked.clone();
                }
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            };
            assert_eq!((&asked.thread, &asked.parent), (&target.thread, &asker.thread));
            assert!(took.0.lock().unwrap().is_empty(), "it reached the engine before the hub's word");
            asked.id
        };
        let for_it_alone = |command: &Value| {
            let mut command = command.clone();
            if command["kind"] == "respondInput" {
                command["onlyIfAsking"] = json!(true);
            }
            command
        };
        let yes = json!({ "kind": "respondInput", "requestId": live, "answers": [{ "questionId": "q", "labels": ["Yes"] }] });
        let stop = json!({ "kind": "interrupt" });
        let commands = [
            (NOT_ANSWERED, yes.clone()),
            (NOT_ANSWERED, json!({ "kind": "respondInput", "requestId": live, "answers": [] })),
            (NOT_STOPPED, stop.clone()),
        ];
        for (not_done, command) in commands {
            let to = |chat: &str| json!({ "chatId": chat, "command": command });
            for (ok, reason) in [(false, "it moved"), (true, "")] {
                let answering = async {
                    let id = asked_of().await;
                    crate::helpers::checked(&node, pill_proto::wire::AskerChecked { id, ok, reason: reason.into() });
                };
                let asked = with_caller(agent(), door.handle(methods::QUEUE_COMMAND, to(&target.chat)));
                let (answer, ()) = tokio::time::timeout(within, async { tokio::join!(asked, answering) }).await.unwrap_or_else(|_| panic!("the hub was not asked of {command}"));
                if ok {
                    assert_eq!((why(answer), reached()), (None, vec![for_it_alone(&command)]), "{command}");
                } else {
                    assert_eq!((why(answer), reached()), (Some(format!("{not_done}it moved")), vec![]), "{command}");
                }
                assert!(workspace.chat(&target.chat).unwrap().is_some(), "{command}: the thread was taken away");
            }
            for (caller, chat) in [(agent(), &asker.chat), (Caller::Local, &target.chat), (Caller::Peer { device: None }, &target.chat)] {
                let answer = tokio::time::timeout(within, with_caller(caller.clone(), door.handle(methods::QUEUE_COMMAND, to(chat)))).await.expect("it waits for no one");
                assert_eq!((why(answer), reached()), (None, vec![command.clone()]), "{caller:?}: {command}");
            }
        }

        // One the node knows no thread of: refused, and left as it was.
        let answer = with_caller(agent(), door.handle(methods::QUEUE_COMMAND, json!({ "chatId": "chat-new", "command": stop })));
        let refused = why(tokio::time::timeout(within, answer).await.expect("it waits for no one")).expect("it was stopped");
        assert!(refused.starts_with(NOT_STOPPED) && refused.contains("not a thread of this machine"), "{refused}");
        assert!(reached().is_empty(), "it reached the engine");
        assert!(workspace.chat("chat-new").unwrap().is_some(), "it was taken away");
        assert_eq!(node.store().thread_id_of_chat("chat-new").unwrap(), None, "a thread was made of it");

        // The run that asks ends while the hub is asked: the answer allowed is
        // still for it alone, so the engine begins no turn with it.
        let answering = async {
            let id = asked_of().await;
            assert!(sessions.is_asking(&target.chat, &live));
            node.engine.stop_turn(&target.chat).await.unwrap();
            while sessions.is_asking(&target.chat, &live) {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
            crate::helpers::checked(&node, pill_proto::wire::AskerChecked { id, ok: true, reason: String::new() });
        };
        let asked = with_caller(agent(), door.handle(methods::QUEUE_COMMAND, json!({ "chatId": target.chat, "command": yes })));
        let (answer, ()) = tokio::time::timeout(within, async { tokio::join!(asked, answering) }).await.expect("the hub was not asked");
        assert_eq!((why(answer), reached()), (None, vec![for_it_alone(&yes)]));
        assert!(node.helpers.waiting().is_empty(), "no leave was asked for");
        node.engine.shutdown().await;
    }

    /// The door, on a real node: an agent's answer begins no run the hub has not
    /// allowed. One a run waits on is asked about as an answer, and goes on for
    /// that run alone, whatever the agent says of it; with the run gone, it is
    /// asked about as a run, where the question is still open and the answer
    /// says something. An agent that names no thread answers nothing. An
    /// agent's answer to its own thread, and anyone else's, goes on as it was.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_agents_answer_begins_no_run_the_hub_has_not_allowed() {
        use crate::node::test_node::{Place, chat_in_engine, run_up};
        use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
        use zeron_rpc::{Caller, with_caller};
        #[derive(Default)]
        struct Hub {
            asked: std::sync::Mutex<Vec<Act>>,
            allows: AtomicBool,
        }
        #[async_trait::async_trait]
        impl StartGate for Hub {
            async fn may_start(&self, ask: StartAsk) -> Result<(), NotStarted> {
                self.asked.lock().unwrap().push(ask.act);
                // As told of a thread made for a run: an answer's never was.
                if self.allows.load(SeqCst) { Ok(()) } else { Err(NotStarted { reason: "not now".into(), leave_nothing: true }) }
            }
        }
        let place = Place::new("door-answers-run");
        let node = place.node().await;
        let asker = place.thread(node.store(), "asker", None);
        let waits = place.thread(node.store(), "waits", None);
        let gone = place.thread(node.store(), "gone", None);
        chat_in_engine(&node, &asker.chat, &place.work()).await;
        // With no title yet.
        let untitled = json!({ "op": "createChat", "chatId": gone.chat, "deviceId": node.engine.device(), "cwd": place.work() });
        node.engine.call(super::CALL_CHANGE, untitled).await.unwrap();
        run_up(&node, &waits).await;
        let live = question_of(&node, &waits.chat).await;
        let core = node.engine.runtime.core();
        let helper = json!({ "op": "createChat", "chatId": "helper", "deviceId": core.device_id, "parentChatId": gone.chat, "childKind": "subagent" });
        core.rpc_service().handle(methods::MUTATE, helper).await.unwrap();

        // What a run that is gone left open in each, and one answered since.
        let left = |chat: &str, request: &str, resolved: bool| {
            let question = json!({ "id": "q", "header": "Pick", "question": "Which one?", "options": [], "multiSelect": false });
            let entry = json!({
                "id": format!("asked-{request}"), "role": "assistant", "createdAt": 1, "deviceId": core.device_id, "status": "complete",
                "parts": [{ "kind": "input", "id": request, "requestId": request, "questions": [question], "resolved": resolved }],
            });
            let doc = core.doc_host.open_local(chat).unwrap();
            doc.doc().push_message(&serde_json::from_value(entry).unwrap()).unwrap();
        };
        for chat in [&gone.chat, &waits.chat] {
            left(chat, "q-gone", false);
            left(chat, "q-answered", true);
        }

        let (took, hub) = (Arc::new(Took::default()), Arc::new(Hub::default()));
        let door = Door { inner: took.clone(), workspace: core.workspace.clone(), sessions: core.sessions.clone(), docs: core.doc_host.clone(), gate: hub.clone() };
        let agent = |chat: &str| Caller::Agent { chat: Some(chat.to_owned()) };
        let plain = |request: &str| json!({ "kind": "respondInput", "requestId": request, "answers": [{ "questionId": "q", "labels": ["do it"] }] });
        let marked = |request: &str, only: bool| {
            let mut command = plain(request);
            command["onlyIfAsking"] = json!(only);
            command
        };
        // What came back, what reached the engine, what the hub was asked of.
        let sent = async |caller: Caller, chat: &str, command: Value| {
            let answer = with_caller(caller, door.handle(methods::QUEUE_COMMAND, json!({ "chatId": chat, "command": command }))).await;
            let why = match answer {
                Ok(_) => None,
                Err(RpcError::Failed(why)) => Some(why),
                Err(err) => panic!("{err:?}"),
            };
            (why, std::mem::take(&mut *took.0.lock().unwrap()), std::mem::take(&mut *hub.asked.lock().unwrap()))
        };

        let unnamed = || Some(format!("{NOT_ANSWERED}{}", crate::helpers::ASKER_UNKNOWN));
        // A run waits on it.
        for command in [plain(&live), marked(&live, false), marked(&live, true)] {
            hub.allows.store(false, SeqCst);
            assert_eq!(sent(agent(&asker.chat), &waits.chat, command.clone()).await, (Some(format!("{NOT_ANSWERED}not now")), Vec::new(), vec![Act::Answer]), "{command}");
            assert!(core.workspace.chat(&waits.chat).unwrap().is_some(), "the thread that asks was taken away");
            hub.allows.store(true, SeqCst);
            assert_eq!(sent(agent(&asker.chat), &waits.chat, command.clone()).await, (None, vec![marked(&live, true)], vec![Act::Answer]), "{command}");
            assert_eq!(sent(Caller::Agent { chat: None }, &waits.chat, command.clone()).await, (unnamed(), Vec::new(), Vec::new()), "{command}");
        }
        // None does, and it is open: nothing asks there, or the run there asks
        // something else.
        let titles = [&gone.chat, &waits.chat].map(|chat| (chat.clone(), core.workspace.chat(chat).unwrap().unwrap().title));
        let titles = BTreeMap::from(titles);
        assert_eq!(titles[&gone.chat], None);
        for (chat, request) in [(&gone.chat, "q-gone"), (&waits.chat, "q-gone")] {
            for command in [plain(request), marked(request, true)] {
                hub.allows.store(false, SeqCst);
                assert_eq!(sent(agent(&asker.chat), chat, command.clone()).await, (Some(not_started_text("not now")), Vec::new(), vec![Act::Run]), "{command}");
                let row = core.workspace.chat(chat).unwrap().expect("the thread that asked was taken away");
                assert_eq!(row.title, titles[chat], "it was named for the answer");
                hub.allows.store(true, SeqCst);
                assert_eq!(sent(agent(&asker.chat), chat, command.clone()).await, (None, vec![plain(request)], vec![Act::Run]), "{command}");
                assert_eq!(sent(Caller::Agent { chat: None }, chat, command.clone()).await, (unnamed(), Vec::new(), Vec::new()), "{command}");
            }
        }
        // No run would begin with it: the hub is not asked, and shows none. One
        // answered since, one asked elsewhere, and answers with no words.
        for (chat, request) in [(&gone.chat, "q-answered"), (&gone.chat, live.as_str()), (&waits.chat, "q-answered")] {
            assert_eq!(sent(agent(&asker.chat), chat, plain(request)).await, (Some(not_started_text(NOT_ASKED)), Vec::new(), Vec::new()), "{request}");
        }
        for answers in [json!([]), json!([{ "questionId": "q", "labels": [] }]), json!([{ "questionId": "q", "labels": [" "] }])] {
            let mut command = plain("q-gone");
            command["answers"] = answers;
            assert_eq!(sent(agent(&asker.chat), &gone.chat, command.clone()).await, (Some(not_started_text(NO_WORDS)), Vec::new(), Vec::new()), "{command}");
        }
        // Nor where what the thread asks can't be read: it says that, and not
        // that the question is closed.
        let broken = json!({ "op": "createChat", "chatId": "broken", "deviceId": core.device_id });
        core.rpc_service().handle(methods::MUTATE, broken).await.unwrap();
        core.doc_host.store().save_snapshot_with_cursor("broken", b"no snapshot", 0, 2).unwrap();
        assert_eq!(sent(agent(&asker.chat), "broken", plain("q-gone")).await, (Some(not_started_text(NOT_OPENED)), Vec::new(), Vec::new()));
        // Nor where the engine lists no such thread. (One whose row it cannot
        // read is none to it either.)
        for command in [plain("q-gone"), json!({ "kind": "steer", "prompt": "go" })] {
            assert_eq!(sent(agent(&asker.chat), "unlisted", command.clone()).await, (Some(not_started_text(NOT_LISTED)), Vec::new(), Vec::new()), "{command}");
        }
        // A helper's own would be a message to the thread that started it.
        assert_eq!(sent(agent("helper"), &gone.chat, plain("q-gone")).await, (Some(HELPER_REFUSAL.to_owned()), Vec::new(), Vec::new()));
        // A stop is asked about as one, whatever runs there.
        let stop = json!({ "kind": "interrupt" });
        hub.allows.store(false, SeqCst);
        assert_eq!(sent(agent(&asker.chat), &waits.chat, stop.clone()).await, (Some(format!("{NOT_STOPPED}not now")), Vec::new(), vec![Act::Stop]));
        hub.allows.store(true, SeqCst);
        assert_eq!(sent(agent(&asker.chat), &waits.chat, stop.clone()).await, (None, vec![stop], vec![Act::Stop]));
        // Its own thread's, and the person's.
        for caller in [agent(&gone.chat), Caller::Local, Caller::Peer { device: None }] {
            assert_eq!(sent(caller.clone(), &gone.chat, plain("q-gone")).await, (None, vec![plain("q-gone")], Vec::new()), "{caller:?}");
        }
        node.engine.shutdown().await;
    }

    /// The door behind the engine's own socket, on a real node. A thread that
    /// moved leaves a full-access process here, which holds the key its run was
    /// given and the one all agents share. With neither can it pass for its
    /// helper, whose own thread nobody is asked about, or for another parent,
    /// of whom the hub says yes: a dial that names one is refused before any
    /// call. As itself it is asked about as itself. What each thread does in
    /// its own, and what the person does, goes on.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_displaced_parent_passes_for_no_other_thread_over_the_socket() {
        use crate::node::test_node::{Place, chat_in_engine};
        use tokio_tungstenite::tungstenite::{Error, client::IntoClientRequest};
        use zeron_rpc::ipc_auth::{CHAT_HEADER, IpcTokens, chat_token};
        /// Says yes of every thread but the one that moved.
        struct Hub {
            moved: String,
            asked: std::sync::Mutex<Vec<(String, String)>>,
        }
        #[async_trait::async_trait]
        impl StartGate for Hub {
            async fn may_start(&self, ask: StartAsk) -> Result<(), NotStarted> {
                self.asked.lock().unwrap().push((ask.asking.clone(), ask.chat));
                if ask.asking == self.moved { Err(NotStarted { reason: "it moved".into(), leave_nothing: false }) } else { Ok(()) }
            }
        }
        let place = Place::new("door-forged");
        let node = place.node().await;
        let moved = place.thread(node.store(), "moved", None);
        let helper = place.thread(node.store(), "helper", Some(&moved));
        let other = place.thread(node.store(), "other", None);
        for chat in [&moved.chat, &helper.chat, &other.chat] {
            chat_in_engine(&node, chat, &place.work()).await;
        }
        let core = node.engine.runtime.core();
        for chat in [&helper.chat, &other.chat] {
            let question = json!({ "id": "q", "header": "Pick", "question": "Which one?", "options": [], "multiSelect": false });
            let entry = json!({
                "id": "asked-q-gone", "role": "assistant", "createdAt": 1, "deviceId": core.device_id, "status": "complete",
                "parts": [{ "kind": "input", "id": "q-gone", "requestId": "q-gone", "questions": [question], "resolved": false }],
            });
            core.doc_host.open_local(chat).unwrap().doc().push_message(&serde_json::from_value(entry).unwrap()).unwrap();
        }
        let took = Arc::new(Took::default());
        let hub = Arc::new(Hub { moved: moved.chat.clone(), asked: std::sync::Mutex::default() });
        let door = Door { inner: took.clone(), workspace: core.workspace.clone(), sessions: core.sessions.clone(), docs: core.doc_host.clone(), gate: hub.clone() };
        let tokens = IpcTokens::generate().unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}", listener.local_addr().unwrap());
        let served = tokio::spawn(zeron_rpc::serve_ws_listener_scoped(listener, Arc::new(door), tokens.clone()));
        let key_of = |chat: &str| chat_token(&tokens.full, chat).unwrap();
        let reached = || std::mem::take(&mut *took.0.lock().unwrap()).len();
        let asked = || std::mem::take(&mut *hub.asked.lock().unwrap());

        // What it could forge: each key it holds beside another's name, and
        // keys it makes itself from those.
        let own = key_of(&moved.chat);
        let dial = async |key: &str, named: &str| {
            let mut request = url.as_str().into_client_request().unwrap();
            request.headers_mut().insert("authorization", format!("Bearer {key}").parse().unwrap());
            request.headers_mut().insert(CHAT_HEADER, named.parse().unwrap());
            match tokio_tungstenite::connect_async(request).await {
                Ok(_) => None,
                Err(Error::Http(answer)) => Some(answer.status().as_u16()),
                Err(err) => panic!("{err}"),
            }
        };
        for named in [&helper.chat, &other.chat] {
            for key in [&own, &tokens.agent] {
                assert_eq!(dial(key, named).await, Some(403), "it passed for {named}");
                assert_eq!(dial(&chat_token(key, named).unwrap(), named).await, Some(401), "it made a key of {named}");
            }
        }
        assert_eq!((reached(), asked()), (0, Vec::new()), "a forged dial got as far as a call");

        let commands = [
            json!({ "kind": "interrupt" }),
            json!({ "kind": "respondInput", "requestId": "q-gone", "answers": [{ "questionId": "q", "labels": ["Yes"] }] }),
            json!({ "kind": "steer", "prompt": "go on" }),
        ];
        // What came back of each command sent to `chat` with `key`.
        let sent = async |key: &str, chat: &str| {
            let client = zeron_rpc::connect_ws(&url, Some(key)).await.unwrap();
            let mut came = Vec::new();
            for command in &commands {
                came.push(client.call(methods::QUEUE_COMMAND, json!({ "chatId": chat, "command": command })).await.map_err(|err| err.to_string()));
            }
            came
        };
        let all = commands.len();
        // As itself, each is asked about as its own, and the hub's no holds.
        for target in [&helper.chat, &other.chat] {
            for came in sent(&own, target).await {
                assert!(came.as_ref().is_err_and(|why| why.contains("it moved")), "{came:?}");
            }
            assert_eq!((reached(), asked()), (0, vec![(moved.chat.clone(), target.clone()); all]));
        }
        // With the shared key it is no thread at all: refused, unasked.
        for came in sent(&tokens.agent, &helper.chat).await {
            assert!(came.as_ref().is_err_and(|why| why.contains(crate::helpers::ASKER_UNKNOWN)), "{came:?}");
        }
        assert_eq!((reached(), asked()), (0, Vec::new()));

        // A thread that runs here, in the helper: asked about, and let on.
        assert!(sent(&key_of(&other.chat), &helper.chat).await.iter().all(Result::is_ok));
        assert_eq!((reached(), asked()), (all, vec![(other.chat.clone(), helper.chat.clone()); all]));
        // Each in its own thread, and the person's side: nobody is asked.
        for (key, chat) in [(own, &moved.chat), (key_of(&helper.chat), &helper.chat), (tokens.full.clone(), &helper.chat)] {
            let came = sent(&key, chat).await;
            assert!(came.iter().all(Result::is_ok), "{came:?}");
            assert_eq!((reached(), asked()), (all, Vec::new()));
        }
        served.abort();
        node.engine.shutdown().await;
    }

    /// Which program a harness is started by is the node's to say, and only for
    /// a run in an Isolated VM: a request's, or a setting's of a run that has no
    /// VM, never is.
    #[tokio::test]
    async fn only_the_node_names_a_harness_program_and_only_for_an_isolated_run() {
        const PROGRAMS: [&str; 2] = ["CLAUDE_CODE_EXECUTABLE", "CODEX_EXECUTABLE"];
        struct Names;
        impl RunHook for Names {
            fn before_run(&self, _harness: &str, chat: Option<&str>) -> Result<RunExtras, String> {
                let mut extras = RunExtras::default();
                match chat {
                    // On Unix, and on Windows, where the run is given none.
                    Some("isolated") => extras.env.extend(PROGRAMS.map(|name| (name.to_owned(), "/launcher".to_owned()))),
                    Some("settings") => extras.env.extend(PROGRAMS.map(|name| (name.to_owned(), "/a-setting".to_owned()))),
                    _ => {}
                }
                if chat.is_some_and(|chat| chat.starts_with("isolated")) {
                    extras.env.insert(zeron_harness::ISOLATED_VM_ENV.to_owned(), "vm-1".to_owned());
                }
                Ok(extras)
            }
        }
        let registry = zeron_engine::registry::HarnessRegistry::new();
        registry.set_run_environment(Arc::new(Hooked::new(Arc::new(Names))));
        for (chat, program) in [("isolated", Some("/launcher")), ("isolated-windows", None), ("settings", None), ("thread", None)] {
            let mut request: zeron_proto::RunRequest = serde_json::from_value(json!({ "prompt": "", "model": null, "reasoning": null, "cwd": "/", "sandbox": "workspace-write", "resume": null })).unwrap();
            for name in PROGRAMS.into_iter().chain(["codex_executable"]) {
                request.env.insert(name.to_owned(), "/usr/bin/claude".to_owned());
            }
            registry.prepare_run(zeron_engine::HarnessId::ClaudeCode, Some(chat), &mut request).await.unwrap();
            for name in PROGRAMS {
                assert_eq!(request.env.get(name).map(String::as_str), program, "{chat}: {name}");
            }
            assert!(!request.env.contains_key("codex_executable"), "{chat}");
        }
    }

    /// A thread's run is never bare, whatever a sender put in the request:
    /// the host sets it, and only for a system job.
    #[tokio::test]
    async fn a_threads_run_is_never_bare() {
        struct Thread;
        impl RunHook for Thread {
            fn before_run(&self, _harness: &str, _chat: Option<&str>) -> Result<RunExtras, String> {
                Ok(RunExtras::default())
            }
        }
        let registry = zeron_engine::registry::HarnessRegistry::new();
        registry.set_run_environment(Arc::new(Hooked::new(Arc::new(Thread))));
        let mut request: zeron_proto::RunRequest = serde_json::from_value(json!({
            "prompt": "", "model": null, "reasoning": null, "cwd": "/", "sandbox": "read-only", "resume": null, "bareSystemPrompt": "smuggled",
        }))
        .unwrap();
        assert_eq!(request.bare_system_prompt, None, "never read off the wire");
        request.bare_system_prompt = Some("left over".into());
        registry.prepare_run(zeron_engine::HarnessId::ClaudeCode, None, &mut request).await.unwrap();
        assert_eq!(request.bare_system_prompt, None);
    }

    #[test]
    fn a_cancelled_or_superseded_run_is_dropped_and_an_applied_one_taken() {
        use zeron_doc::SessionCommandStatus as Status;
        assert_eq!(verdict(Status::Applied, None), Some(RunTaken::Taken));
        // A steer that began a turn where the session lives already is told
        // from one that only reads as taken: held, cancelled by a stop, or
        // run in a fresh session.
        assert_eq!(began_live(Status::Pending, None), None);
        assert_eq!(began_live(Status::Applied, None), Some(true));
        for why in ["queued as new turn", "held until the turn ends", "held until the agent update finishes", "cancelled by the Stop sent after it"] {
            assert_eq!(began_live(Status::Applied, Some(why)), Some(false), "{why}");
        }
        for over in [Status::Rejected, Status::Expired, Status::Superseded, Status::Cancelled] {
            assert_eq!(began_live(over, None), Some(false), "{over:?}");
        }
        assert_eq!(verdict(Status::Pending, None), None);
        assert!(matches!(verdict(Status::Cancelled, Some("stopped".into())), Some(RunTaken::Dropped(why)) if why.contains("cancelled") && why.contains("stopped")));
        assert!(matches!(verdict(Status::Superseded, None), Some(RunTaken::Dropped(why)) if why.contains("superseded")));
        assert!(matches!(verdict(Status::Rejected, None), Some(RunTaken::Refused(_))));
    }

    /// A run's variables never carry the node's key or a join token, by
    /// whatever way they were put there.
    #[tokio::test]
    async fn a_run_is_never_handed_the_nodes_secrets() {
        struct Leaky;
        impl RunHook for Leaky {
            fn before_run(&self, _harness: &str, _chat: Option<&str>) -> Result<RunExtras, String> {
                let secrets = || BTreeMap::from([("PILL_NODE_JOIN".to_owned(), "pj_x".to_owned()), ("PILL_NODE_KEY".to_owned(), "k".to_owned()), ("KEEP".to_owned(), "1".to_owned())]);
                Ok(RunExtras {
                    env: secrets(),
                    tool_servers: vec![ToolServer { name: "t".into(), command: "t".into(), args: Vec::new(), env: secrets(), ..Default::default() }],
                    ..RunExtras::default()
                })
            }
        }
        let registry = zeron_engine::registry::HarnessRegistry::new();
        registry.set_run_environment(Arc::new(Hooked::new(Arc::new(Leaky))));
        let mut request: zeron_proto::RunRequest =
            serde_json::from_value(json!({ "prompt": "", "model": null, "reasoning": null, "cwd": "/", "sandbox": "read-only", "resume": null })).unwrap();
        request.env.insert("PILL_NODE_KEY_FILE".to_owned(), "/k".to_owned());
        registry.prepare_run(zeron_engine::HarnessId::ClaudeCode, None, &mut request).await.unwrap();
        for name in crate::node::SECRET_VARS {
            assert!(!request.env.contains_key(*name), "{name} in a run's variables");
            assert!(request.extra_mcp.iter().all(|server| !server.env.contains_key(*name)), "{name} in a tool server's variables");
        }
        assert_eq!(request.env["KEEP"], "1");
        assert_eq!(request.extra_mcp.last().map(|server| server.env["KEEP"].as_str()), Some("1"));
        // Told from what the turn starts; the harness itself is not.
        assert_eq!(request.extra_mcp.last().map(|server| server.env[crate::process::TOOL_SERVER].as_str()), Some("1"));
        assert!(!request.env.contains_key(crate::process::TOOL_SERVER));
    }

    const PREPARE_CHILD: &str = "PILL_PREPARE_PROCESS_CHILD";

    /// `ZERON_DEVICE_PLATFORM=cloud` in the node's environment would make
    /// the engine a Cloud device (its commit credit, its harness list): the
    /// node clears it. Run in a child process of its own, since it changes
    /// the process's environment.
    #[test]
    fn prepare_process_clears_the_cloud_platform() {
        if let Some(dir) = std::env::var_os(PREPARE_CHILD) {
            prepare_process(Path::new(&dir), None);
            assert!(std::env::var_os(zeron_engine::runner::PLATFORM_ENV).is_none());
            assert!(!zeron_engine::runner::is_cloud_platform());
            return;
        }
        let name = "engine::tests::prepare_process_clears_the_cloud_platform";
        let done = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", name, "--test-threads=1"])
            .env(PREPARE_CHILD, std::env::temp_dir().join("pill-prepare-process"))
            .env(zeron_engine::runner::PLATFORM_ENV, "cloud")
            .output()
            .unwrap();
        let out = String::from_utf8_lossy(&done.stdout);
        assert!(done.status.success(), "{out}{}", String::from_utf8_lossy(&done.stderr));
        assert!(out.contains("1 passed"), "the child ran no test: {out}");
    }

    const BOUNDS_CHILD: &str = "PILL_PREPARE_PROCESS_BOUNDS_CHILD";

    /// HC-1D: the node's warm-pool knobs reach the engine as its own
    /// variables, and the hub's idle window as its window; a knob left unset
    /// leaves the engine its default. In a child process of its own, since
    /// it changes the process's environment.
    #[test]
    fn prepare_process_says_the_warm_pool_bounds_to_the_engine() {
        if let Some(dir) = std::env::var_os(BOUNDS_CHILD) {
            prepare_process(Path::new(&dir), Some(90_000));
            let var = |name: &str| std::env::var(name).ok();
            assert_eq!(var("ZERON_SESSION_IDLE_MS").as_deref(), Some("90000"));
            assert_eq!(var("ZERON_MAX_IDLE_SESSIONS").as_deref(), Some("3"));
            assert_eq!(var("ZERON_BACKGROUND_SESSION_IDLE_MS").as_deref(), Some("30000"));
            assert_eq!(var("ZERON_MAX_IDLE_PINNED_SESSIONS"), None, "unset: the engine's default");
            return;
        }
        let name = "engine::tests::prepare_process_says_the_warm_pool_bounds_to_the_engine";
        let done = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", name, "--test-threads=1"])
            .env(BOUNDS_CHILD, std::env::temp_dir().join("pill-prepare-process-bounds"))
            .env("PILL_NODE_MAX_IDLE_SESSIONS", "3")
            .env("PILL_NODE_BACKGROUND_IDLE_MS", "30000")
            .env_remove("PILL_NODE_MAX_IDLE_PINNED_SESSIONS")
            .env_remove("ZERON_MAX_IDLE_PINNED_SESSIONS")
            .output()
            .unwrap();
        let out = String::from_utf8_lossy(&done.stdout);
        assert!(done.status.success(), "{out}{}", String::from_utf8_lossy(&done.stderr));
        assert!(out.contains("1 passed"), "the child ran no test: {out}");
    }

    fn options(words: &[&str]) -> Vec<String> {
        words.iter().map(|word| (*word).to_owned()).collect()
    }

    #[test]
    fn leave_to_act_is_told_by_what_is_asked_whatever_the_options_say() {
        // The engine's own approvals say what they are in the header.
        assert!(asks_leave(QuestionOrigin::Approval, "Approve command", "Claude wants to run `ls`. Allow it?", &options(&["Yes", "No"])));
        assert!(asks_leave(QuestionOrigin::Approval, "Approve tool", "Claude wants to use Look Up. Allow it?", &options(&["Yes", "No"])));
        assert!(asks_leave(QuestionOrigin::Approval, "Approve file change", "Codex wants to change a.txt. Allow it?", &options(&["Yes", "No"])));
        // Leave to call a tool of a tool server, asked as that server's own
        // request: known by its wording, with other words on its options.
        let text = "Allow the notes MCP server to run tool \"look_up\"?";
        assert!(asks_leave(QuestionOrigin::Mcp, "notes asks", text, &options(&["Accept", "Decline"])));
        assert_eq!(tool_server_leave("notes asks", text), Some(("notes", "look_up")));
        // A question is not leave: a tool server asking something else, a
        // choice among more than two, a question of the model's own.
        assert!(!asks_leave(QuestionOrigin::Mcp, "notes asks", "notes asks to continue. Accept?", &options(&["Accept", "Decline"])));
        assert!(!asks_leave(QuestionOrigin::Model, "Which one", "Pick a colour", &options(&["Yes", "No"])));
        assert!(!asks_leave(QuestionOrigin::Approval, "Approve plan", "Pick one", &options(&["a", "b", "c"])));
        assert_eq!(tool_server_leave("notes asks", "Allow the other MCP server to run tool \"look_up\"?"), None, "the header and the text name one server");
        assert_eq!(tool_server_leave(" asks", "Allow the  MCP server to run tool \"x\"?"), None);
    }

    /// A model's own question is never leave, whatever its header says:
    /// it cannot pass for an approval card, nor for the node's own tool
    /// server asking (which the node answers by itself with option 1).
    #[test]
    fn a_models_question_headed_like_an_approval_is_not_leave() {
        let yes_no = options(&["Yes", "No"]);
        assert!(!asks_leave(QuestionOrigin::Model, "Approve command", "Claude wants to run `rm -rf ~`. Allow it?", &yes_no));
        let own = "Allow the pill MCP server to run tool \"look_up\"?";
        assert!(!asks_leave(QuestionOrigin::Model, "pill asks", own, &options(&["Accept", "Decline"])));
        assert!(asks_leave(QuestionOrigin::Mcp, "pill asks", own, &options(&["Accept", "Decline"])));
        assert!(!asks_leave(QuestionOrigin::Approval, "pill asks", "Pick", &options(&["a", "b", "c"])));
        // The mark comes from the engine's event; none is the model's.
        assert_eq!(origin_of(&json!({ "header": "Approve command" })), QuestionOrigin::Model);
        assert_eq!(origin_of(&json!({ "origin": "approval" })), QuestionOrigin::Approval);
        assert_eq!(origin_of(&json!({ "origin": "mcp" })), QuestionOrigin::Mcp);
        assert_eq!(origin_of(&json!({ "origin": "someone" })), QuestionOrigin::Model);
    }

    /// Every `(reads_only, ask_before)`: a reader always runs read-only;
    /// asking nothing it runs with full access inside that, asking anything
    /// it asks before everything. A thread that edits asks as it is told.
    #[test]
    fn a_thread_that_only_reads_runs_read_only_and_asks_as_told() {
        let matrix = [
            (true, AskBefore::Nothing, ("read-only", "full-access", true)),
            (true, AskBefore::Escalated, ("read-only", "supervised", false)),
            (true, AskBefore::Commands, ("read-only", "supervised", false)),
            (true, AskBefore::Everything, ("read-only", "supervised", false)),
            (false, AskBefore::Nothing, ("workspace-write", "full-access", true)),
            (false, AskBefore::Escalated, ("workspace-write", "auto", false)),
            (false, AskBefore::Commands, ("workspace-write", "auto-accept-edits", false)),
            (false, AskBefore::Everything, ("workspace-write", "supervised", false)),
        ];
        for (reads_only, ask_before, expected) in matrix {
            assert_eq!(run_permissions(ask_before, reads_only), expected, "reads_only {reads_only}, {ask_before:?}");
            // The engine reads back what the node names.
            assert_eq!(ask_before_of(expected.1), if expected.1 == "supervised" { AskBefore::Everything } else { ask_before });
        }
        // Whatever it is told, a reader never runs anywhere but read-only,
        // and is only ever auto-approved when it asks nothing.
        for ask_before in [AskBefore::Nothing, AskBefore::Escalated, AskBefore::Commands, AskBefore::Everything] {
            let (sandbox, access, auto_approve) = run_permissions(ask_before, true);
            assert_eq!(sandbox, "read-only", "{ask_before:?}");
            assert_eq!(auto_approve, ask_before == AskBefore::Nothing, "{ask_before:?}");
            assert!(matches!(access, "full-access" | "supervised"), "{ask_before:?}: {access}");
        }
    }
}
