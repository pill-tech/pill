//! Native opencode driver — the same HTTP + SSE protocol the opencode
//! desktop app speaks, replacing the ACP path (`opencode acp`).
//!
//! Why not ACP: opencode's own ACP layer settles a prompt on the FIRST
//! `session.status{idle}` it observes after subscribing, uncorrelated with
//! the submitted turn, and it ignores `session.error` and `session.idle`
//! entirely (`packages/opencode/src/acp/event.ts`, 1.18.x) — the source of
//! "done while still working" and silently-hung turns. It also drops all
//! subagent traffic and thinking never reaches the ACP wire usefully. The
//! desktop app doesn't use ACP; neither do we.
//!
//! Only the OpenCode 2.x `/api/*` wire is spoken (2.0.3 turns; 2.0.11
//! discovery and schema, with scripted coverage for the 2.0.4+ command and
//! agent routes). OpenCode 1.x is refused with an upgrade instruction
//! ([`opencode_1_unsupported`]): by its `--version` before it is launched,
//! or by a server that only answers the 1.x `/global/health`.
//! - spawn `opencode serve --port <free> --hostname 127.0.0.1` with
//!   `OPENCODE_SERVER_PASSWORD=<uuid>` (HTTP Basic, username `opencode`);
//!   readiness probes `/api/info`, `/api/status`, `/api/health`, accepting
//!   version-bearing JSON.
//! - discovery uses `GET /api/model` (with a plugin-settle poll),
//!   `/api/agent` (Agent model option), and `/api/command`.
//! - sessions are created via `POST /api/session` with `location.directory`
//!   and optional `agent`; resumed selection uses `/api/session/{id}/agent`.
//!   Session model selection uses `/api/session/{id}/model`; cancellation
//!   uses `/api/session/{id}/interrupt`; recovery uses `GET /api/session/active`.
//! - slash commands use `POST /api/session/{id}/command`: `command` through
//!   2.0.3, `name` from 2.0.4, with `text` arguments. Directory scoping
//!   uses the `x-opencode-directory` header.
//! - one global SSE bus (`GET /api/event`) carries every session's traffic,
//!   child (subagent) sessions included, token-level. Its frames are
//!   rewritten into the engine's internal `{type, properties}` payloads
//!   ([`normalize_v2_frame`]), which the turn engine consumes.
//! - a turn is `POST /api/session/{id}/prompt` (model set once on the
//!   session); the END of the turn is the terminal execution frame for
//!   THAT session — exactly what the desktop's working-predicate keys on.
//!   Busy is re-asserted at the top of every agent-loop iteration, so idle
//!   after busy is authoritative, not a lull.
//! - reasoning streams as reasoning items → [`AgentEvent::ReasoningDelta`],
//!   the thinking feed.
//! - the agent's `question` tool (2.0.24+) creates a session FORM titled
//!   "Questions" (`form.created`, reply
//!   `POST /api/session/{id}/form/{formID}/reply` with `{answer:{q0:..}}`;
//!   verified live against 2.0.24), folded into the engine's input bridge.
//! - permission requests (`permission.asked`, `action` + `resources`) are
//!   answered `once` in full access. Auto-accept edits and supervised add
//!   `ask` rules to the server's inline config ([`access_config`]), since
//!   opencode's defaults allow everything, and put each request they do not
//!   cover to the person: yes is `once`, anything else `reject`.
//! - plan mode is opencode's read-only `plan` agent, set on the session
//!   (`/api/session/{id}/agent`).
//!
//! Failure surfacing (the #169 class): a dying provider is VISIBLE here —
//! `session.status{type:"retry", attempt, message}` streams per attempt.
//! Attempt ≥ [`RETRY_REPORT_ATTEMPT`] surfaces an error chip; attempt ≥
//! [`RETRY_ABORT_ATTEMPT`] aborts the turn instead of retrying forever.
//! A prompt that produces NO session-scoped event within
//! [`default_stall_bound`] (`ZERON_OPENCODE_STALL_MS`, 0 disables) of the
//! server accepting it errors out instead of spinning "Working" forever.
//! The server reports busy within milliseconds of accepting a prompt, before
//! any provider bootstrap, so a slow first turn never trips it (verified
//! live, 2.1.2). A server process that dies is noticed within
//! [`SERVER_POLL`], and a bus silent past [`BUS_SILENCE`] is reconnected —
//! unless the server, still alive, fails a health check there
//! ([`BUS_PROBE_TIMEOUT`]) or the bus stays frameless past
//! [`BUS_WEDGE_BUDGET`]: then the run errors and the server is shut down.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use async_trait::async_trait;
use futures::StreamExt;
use futures::stream::BoxStream;
use serde_json::{Value, json};
use tokio::sync::mpsc;

use zeron_proto::{
    AccessMode, AgentEvent, DoneStatus, HarnessId, Model, ModelOption, ModelOptionChoice,
    ModelProvider, ReasoningLevel, RunRequest, SlashCommand, SteeringMode, TodoItem, TodoStatus,
    ToolCall, UserInputAnswer, UserInputQuestion,
};

use crate::process::{Child, Command, Stdio};
use crate::{Harness, HarnessError, RunControls};

/// opencode loads plugins and MCP config before the server answers; cold
/// plugin-heavy starts can take minutes. Shared by chat startup and model
/// discovery (same boot either way).
const DEFAULT_STARTUP_TIMEOUT: Duration = Duration::from_secs(300);
const STARTUP_TIMEOUT_ENV: &str = "ZERON_OPENCODE_STARTUP_TIMEOUT_SECS";

/// Health-poll cadence while the server boots.
const HEALTH_POLL: Duration = Duration::from_millis(150);

/// How long a server that closed its stdout is given to exit, before it is
/// taken for one that runs on and will say no port.
const EXIT_AFTER_STDOUT: Duration = Duration::from_secs(2);

/// Bound on ordinary (non-SSE) HTTP calls: everything is loopback and the
/// only slow route is a cold /provider catalog. The synchronous per-turn
/// command endpoint deliberately bypasses this because its response can take
/// the whole turn; its detached task still reports HTTP and transport errors
/// to the generation that launched it.
const CALL_TIMEOUT: Duration = Duration::from_secs(60);
/// The note shown when a stored session can no longer be reopened, the same
/// words as ACP's. No session id or raw error: those go to the log.
const LOST_CONTEXT_NOTICE: &str = "OpenCode couldn't restore the earlier session, so this reply starts a new one without the conversation so far";
/// The run's error when a stored session could not be looked up for a
/// reason other than its being gone (no answer, a timeout, a server error):
/// Muse's words for a refused reopen. The session is kept for the next try.
const RESUME_FAILED: &str = "OpenCode couldn't reopen the earlier session, so this message wasn't answered. The next message tries again";

/// Bus reconnect: the server is our own child on loopback, so a dropped
/// stream with a live process is transient — retry briefly, then treat the
/// run as dead (transcript integrity is gone once frames are missed).
const BUS_RECONNECT_DELAY: Duration = Duration::from_millis(250);
const BUS_RECONNECT_ATTEMPTS: u32 = 40;

/// Longest the bus may stay silent before the stream is presumed wedged and
/// reconnected (the reconnect re-syncs status and pending requests). The
/// server keeps an idle stream talking with a `: heartbeat` comment every
/// 15s (verified live, 2.1.2).
const BUS_SILENCE: Duration = Duration::from_secs(45);

/// A bus silent past [`BUS_SILENCE`] gets the server checked before it is
/// reconnected: a process that is stopped or hung still accepts loopback
/// connections (the kernel completes the handshake), so each reconnect
/// would otherwise wait out another silence, and the reconnect budget only
/// runs out after half an hour of "Working" (observed live, 1.18.21 and
/// 2.1.2, against a SIGSTOPped server: the connect succeeds, the request is
/// never answered). Any HTTP answer to its info route proves it alive;
/// none within this bound ends the run.
const BUS_PROBE_TIMEOUT: Duration = Duration::from_secs(5);

/// Longest the bus may go without one frame (heartbeats included) before
/// the server is presumed wedged even though it still answers health
/// checks: a few silences' worth of reconnects.
const BUS_WEDGE_BUDGET: Duration = Duration::from_secs(150);

/// Bus liveness bounds; tests shrink them.
#[derive(Clone, Copy, Debug)]
struct BusTimeouts {
    silence: Duration,
    probe: Duration,
    wedged: Duration,
}

impl Default for BusTimeouts {
    fn default() -> Self {
        Self {
            silence: BUS_SILENCE,
            probe: BUS_PROBE_TIMEOUT,
            wedged: BUS_WEDGE_BUDGET,
        }
    }
}

/// How often the run checks that its own server process is still alive. A
/// crash otherwise surfaces only once the bus exhausts its reconnects, and
/// each refused loopback connect costs about 2s on Windows.
const SERVER_POLL: Duration = Duration::from_millis(500);

/// Prompt deliveries: one retry, posted only once the session is checked
/// for the message (see [`deliver_prompt`]).
const PROMPT_ATTEMPTS: u32 = 2;
const PROMPT_RETRY_DELAY: Duration = Duration::from_millis(500);

/// Permission and question replies: the agent blocks until one lands.
const REPLY_ATTEMPTS: u32 = 3;
const REPLY_TIMEOUT: Duration = Duration::from_secs(10);

/// Budget for aborting a stopped turn's subagent sessions.
const CHILD_ABORT_BUDGET: Duration = Duration::from_secs(15);
/// How long a stop's (or an interrupt's) `session.abort` call may take. The
/// stop then waits the interrupt grace (1.5 s) for the session to go idle,
/// so a stop settles within 4.5 s, under the engine's own 5 s settle for a
/// stop in place: one that is not acknowledged ends the turn stopped then,
/// and the server is shut down after (its kill grace is not waited for
/// first).
const STOP_ABORT_TIMEOUT: Duration = Duration::from_secs(3);

/// Provider-retry surfacing: report at 3 (a chip; the turn keeps trying),
/// abort at 8 (opencode itself would retry forever — #169's silent loop).
const RETRY_REPORT_ATTEMPT: u64 = 3;
const RETRY_ABORT_ATTEMPT: u64 = 8;

/// Default bound on prompt-send → first session-scoped bus event.
const DEFAULT_STALL_BOUND: Duration = Duration::from_secs(60);
const STALL_ENV: &str = "ZERON_OPENCODE_STALL_MS";

/// What a wedged/silent run usually means for opencode.
const STALL_HINT: &str = "The model provider is likely unreachable or rejecting requests. \
     Check the model/provider setup (`opencode auth list`, opencode.json) or the opencode \
     log (~/.local/share/opencode/log).";

fn startup_timeout() -> Duration {
    std::env::var(STARTUP_TIMEOUT_ENV)
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .filter(|s| *s > 0)
        .map(Duration::from_secs)
        .unwrap_or(DEFAULT_STARTUP_TIMEOUT)
}

fn stall_bound() -> Option<Duration> {
    match std::env::var(STALL_ENV) {
        Ok(v) => match v.parse::<u64>() {
            Ok(0) => None,
            Ok(ms) => Some(Duration::from_millis(ms)),
            Err(_) => Some(DEFAULT_STALL_BOUND),
        },
        Err(_) => Some(DEFAULT_STALL_BOUND),
    }
}

fn opencode_install_paths() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    // `crate::executable::home_dir` checks USERPROFILE too, so the Unix-style
    // install locations resolve on Windows (`~/.local/bin/opencode.exe`, the
    // bun layout) instead of silently vanishing with an unset HOME.
    if let Some(home) = crate::executable::home_dir() {
        dirs.push(home.join(".opencode").join("bin").join("opencode"));
        dirs.push(home.join(".local").join("bin").join("opencode"));
        dirs.push(home.join(".bun").join("bin").join("opencode"));
        dirs.push(home.join(".npm-global").join("bin").join("opencode"));
    }
    dirs.push(PathBuf::from("/opt/homebrew/bin/opencode"));
    dirs.push(PathBuf::from("/usr/local/bin/opencode"));
    dirs
}

const INSTALL_HINT: &str = "opencode (searched PATH, the login shell's PATH, ~/.opencode/bin, \
     ~/.local/bin, ~/.bun/bin, ~/.npm-global/bin, /opt/homebrew/bin, /usr/local/bin, and \
     fnm/nvm/volta/pnpm/bun install dirs; Windows also checks USERPROFILE, \
     %APPDATA%\\npm, and explicit NVM_SYMLINK/VOLTA_HOME/PNPM_HOME; install with \
     `curl -fsSL https://opencode.ai/v2/install | bash` or \
     `npm install -g @opencode/cli` (OpenCode 2.x is required), then `opencode auth login`; set \
     OPENCODE_EXECUTABLE to override)";

/// The user's opencode: `OPENCODE_EXECUTABLE` when it exists, else PATH (plus
/// install locations). The override is validated at launch through
/// [`crate::executable::validate_native_override`] — including the `.cmd`
/// shims npm installs on Windows. With OpenCode 1 and 2 both installed, the
/// newest 2.x (its pre-releases, `0.0.0-<tag>`, count as 2.x though they
/// sort below 1.x); with only a 1.x, that one (the launch then says to
/// upgrade).
fn resolve_opencode_executable() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("OPENCODE_EXECUTABLE")
        && !path.is_empty()
    {
        let path = PathBuf::from(path);
        if path.is_file() {
            return Some(path);
        }
    }
    pick_opencode(
        crate::executable::all_on_paths("opencode", opencode_install_paths()),
        crate::executable::binary_version,
    )
}

/// Of the opencode binaries found, the newest that says a version that is
/// not OpenCode 1 (a 2.x pre-release counts); else the first found, for the
/// launch to say why it is not run. One whose version cannot be read (it
/// timed out, say) is never preferred. pill's node picks the same way
/// (`pill/crates/node/src/setup.rs`, `find`).
fn pick_opencode(
    found: Vec<PathBuf>,
    version: impl Fn(&std::path::Path) -> Option<semver::Version>,
) -> Option<PathBuf> {
    let first = found.first()?.clone();
    let mut best: Option<(PathBuf, semver::Version)> = None;
    for path in found {
        let Some(said) = version(&path) else { continue };
        if opencode_1_release(&said) {
            continue;
        }
        if best
            .as_ref()
            .is_none_or(|(_, newest)| said.cmp_precedence(newest).is_gt())
        {
            best = Some((path, said));
        }
    }
    Some(best.map_or(first, |(path, _)| path))
}

/// Effort ladder surfaced in the picker; applied per run by picking the
/// first of these variant ids the chosen model actually advertises. Must
/// mirror the registry descriptor.
const REASONING_LEVELS: &[ReasoningLevel] = &[
    ReasoningLevel::Low,
    ReasoningLevel::Medium,
    ReasoningLevel::High,
    ReasoningLevel::XHigh,
    ReasoningLevel::Max,
];

/// Preference-ordered variant ids for a requested effort (opencode's
/// reasoning variants: models.dev metadata or `variants` in opencode.json).
fn variant_candidates(reasoning: Option<ReasoningLevel>) -> Vec<&'static str> {
    let Some(level) = reasoning else {
        return Vec::new();
    };
    match level {
        ReasoningLevel::Minimal => vec!["minimal", "low"],
        ReasoningLevel::Low => vec!["low", "minimal"],
        ReasoningLevel::Medium => vec!["medium"],
        ReasoningLevel::High => vec!["high"],
        ReasoningLevel::XHigh => vec!["xhigh", "x-high", "high"],
        ReasoningLevel::Max => vec!["max", "xhigh", "high"],
        ReasoningLevel::Ultra | ReasoningLevel::Ultracode | ReasoningLevel::Ultrathink => {
            vec!["ultra", "max", "high"]
        }
        ReasoningLevel::Persistent => {
            vec!["persistent", "ultra", "max", "xhigh", "x-high", "high"]
        }
    }
}

fn variant_to_level(id: &str) -> Option<ReasoningLevel> {
    match id {
        "minimal" => Some(ReasoningLevel::Minimal),
        "low" => Some(ReasoningLevel::Low),
        "medium" => Some(ReasoningLevel::Medium),
        "high" => Some(ReasoningLevel::High),
        "xhigh" | "x-high" => Some(ReasoningLevel::XHigh),
        "max" => Some(ReasoningLevel::Max),
        _ => None,
    }
}

/// Startup retries for a server that exited on a transient fault (a locked
/// database, a lost migration race, a port it tried and found taken), backing
/// off linearly from [`SPAWN_RETRY_DELAY`].
const SPAWN_RETRIES: u32 = 4;
const SPAWN_RETRY_DELAY: Duration = Duration::from_millis(250);

/// How long an attached server still starting up is given to answer its
/// health routes, and how often it is asked meanwhile.
const ATTACH_BOOT_WAIT: Duration = Duration::from_secs(10);
const ATTACH_BOOT_POLL: Duration = Duration::from_millis(250);

/// The oldest OpenCode this driver speaks to: the 2.x `/api/*` wire.
pub const MIN_OPENCODE_MAJOR: u64 = 2;

/// How to get OpenCode 2. OpenCode 1's own `opencode upgrade` (and its
/// installer at `opencode.ai/install`) stays on the 1.x line.
pub const OPENCODE_2_INSTALL: &str = "curl -fsSL https://opencode.ai/v2/install | bash";

/// Whether a version OpenCode printed (`1.18.31`, `v2.0.22`) is an OpenCode
/// 1 (or older) release. 2.x's pre-releases are numbered `0.0.0-<tag>`
/// (`0.0.0-beta-17236`, `0.0.0-dev-4821`): those are 2.x. Text that names no
/// version is not said to be 1.x.
pub fn is_opencode_1(version: &str) -> bool {
    let version = version.trim().trim_start_matches(['v', 'V']);
    if version.starts_with("0.0.0-") {
        return false;
    }
    version
        .split(['.', '-', '+'])
        .next()
        .and_then(|major| major.parse::<u64>().ok())
        .is_some_and(|major| major < MIN_OPENCODE_MAJOR)
}

/// [`is_opencode_1`] for a parsed version.
fn opencode_1_release(version: &semver::Version) -> bool {
    let prerelease_of_2 = (version.major, version.minor, version.patch) == (0, 0, 0) && !version.pre.is_empty();
    version.major < MIN_OPENCODE_MAJOR && !prerelease_of_2
}

/// The error for an OpenCode 1.x install or server: what was found, and
/// how to get 2.x.
pub fn opencode_1_unsupported(found: &str) -> HarnessError {
    HarnessError::Protocol(format!(
        "OpenCode 2.x is required (found {found}). Upgrade it: `{OPENCODE_2_INSTALL}` \
         (or `npm install -g @opencode/cli`); OpenCode 1's own `opencode upgrade` stays on 1.x"
    ))
}

enum SpawnFailure {
    /// Launching again can succeed.
    Retryable(HarnessError),
    Fatal(HarnessError),
}

/// opencode's report of its shared SQLite database held by another process.
fn is_database_locked(line: &str) -> bool {
    let line = line.to_ascii_lowercase();
    line.contains("database is locked") || line.contains("sqlite_busy")
}

/// A schema migration that lost a race with another process's: concurrent
/// first starts on a fresh database each run the migration DDL, and the
/// losers exit with "Unexpected error" / "Failed query:", the statement on
/// the lines after it (observed live, 1.18.21: 3-5 of 6 at once). A relaunch
/// finds the schema in place. Fed line by line.
#[derive(Default)]
struct MigrationRace {
    /// The last non-blank line was a bare "Failed query:".
    after_failed_query: bool,
}

impl MigrationRace {
    fn feed(&mut self, line: &str) -> bool {
        let line = line.trim().to_ascii_lowercase();
        let is_ddl = |sql: &str| {
            ["create ", "alter ", "drop "]
                .iter()
                .any(|verb| sql.starts_with(verb))
        };
        if let Some((_, sql)) = line.split_once("failed query:") {
            let sql = sql.trim();
            self.after_failed_query = sql.is_empty();
            return is_ddl(sql);
        }
        if line.is_empty() {
            return false;
        }
        std::mem::take(&mut self.after_failed_query) && is_ddl(&line)
    }
}

/// The server found the port it tried taken.
fn is_address_in_use(text: &str) -> bool {
    let text = text.to_ascii_lowercase();
    text.contains("eaddrinuse")
        || text.contains("address already in use")
        || text.contains("failed to start server. is port")
        // WSAEADDRINUSE's message.
        || text.contains("only one usage of each socket address")
}

/// The most of one stdout line that is read whole: the listening line is far
/// shorter, and a longer one is read past without being held.
const STDOUT_LINE: u64 = 4096;

/// The port in the line `opencode serve` prints once it has bound it (`server
/// listening on http://127.0.0.1:4096`, 1.x with `opencode ` before it). None
/// for any other line, one that only quotes it among them, or for another
/// address than the one it was given.
fn port_said(line: &str) -> Option<u16> {
    let line = line.trim();
    let url = line
        .strip_prefix("opencode ")
        .unwrap_or(line)
        .strip_prefix("server listening on http://")?;
    let address: std::net::SocketAddrV4 = url.trim_end_matches('/').parse().ok()?;
    (*address.ip() == std::net::Ipv4Addr::LOCALHOST && address.port() != 0)
        .then_some(address.port())
}

/// Reads all the server prints for as long as it runs (a full pipe would block
/// its next write). The first port it says it listens on is kept in `port`,
/// and `said` is told; no later line changes it. `None` is kept where it closed
/// its stdout and had said none: it never will.
async fn read_port(
    stdout: impl tokio::io::AsyncRead + Unpin,
    port: &OnceLock<Option<u16>>,
    said: &tokio::sync::Notify,
) {
    use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _};
    let mut stdout = tokio::io::BufReader::new(stdout);
    let mut piece = Vec::new();
    // `piece` starts a line, rather than going on with one past the bound.
    let mut starts = true;
    while matches!((&mut stdout).take(STDOUT_LINE).read_until(b'\n', &mut piece).await, Ok(n) if n > 0)
    {
        let ends = piece.ends_with(b"\n");
        let text = String::from_utf8_lossy(&piece);
        tracing::debug!(target: "zeron_harness::opencode", "stdout: {}", text.trim_end());
        // Only a whole line: one cut short may hold a port cut short.
        if starts
            && ends
            && let Some(found) = port_said(&text)
            && port.set(Some(found)).is_ok()
        {
            said.notify_one();
        }
        starts = ends;
        piece.clear();
    }
    if port.set(None).is_ok() {
        said.notify_one();
    }
}

// ---------------------------------------------------------------------------
// Harness
// ---------------------------------------------------------------------------

pub struct OpencodeHarness {
    executable: Option<PathBuf>,
    /// Test seam: an already-running server (no spawn, no auth unless given).
    base_url: Option<String>,
    interrupt_grace: Duration,
    kill_grace: Duration,
    bus_timeouts: BusTimeouts,
    startup_timeout: Duration,
    models_cache: crate::catalog::Catalog,
    commands_cache: tokio::sync::OnceCell<Vec<SlashCommand>>,
    /// Coalesce concurrent picker/title probes: several cold opencode boots
    /// at once are slower than one.
    probe_lock: tokio::sync::Mutex<()>,
}

impl Default for OpencodeHarness {
    fn default() -> Self {
        Self {
            executable: None,
            base_url: None,
            interrupt_grace: Duration::from_millis(1_500),
            kill_grace: Duration::from_secs(2),
            bus_timeouts: BusTimeouts::default(),
            startup_timeout: startup_timeout(),
            models_cache: crate::catalog::Catalog::default(),
            commands_cache: tokio::sync::OnceCell::new(),
            probe_lock: tokio::sync::Mutex::new(()),
        }
    }
}

impl OpencodeHarness {
    pub fn new() -> Self {
        Self::default()
    }

    /// Use a fixed binary instead of PATH/known-location resolution.
    pub fn with_executable(mut self, path: impl Into<PathBuf>) -> Self {
        self.executable = Some(path.into());
        self
    }

    /// Drive an already-running server (tests): no spawn, no basic auth.
    pub fn with_base_url(mut self, base: impl Into<String>) -> Self {
        self.base_url = Some(base.into());
        self
    }

    pub fn with_graces(mut self, interrupt: Duration, kill: Duration) -> Self {
        self.interrupt_grace = interrupt;
        self.kill_grace = kill;
        self
    }

    /// Shrink the event-bus liveness bounds (tests): the silence that gets
    /// the server health-checked, that check's answer bound, and the
    /// longest the bus may go without a frame.
    pub fn with_bus_timeouts(
        mut self,
        silence: Duration,
        probe: Duration,
        wedged: Duration,
    ) -> Self {
        self.bus_timeouts = BusTimeouts {
            silence,
            probe,
            wedged,
        };
        self
    }

    /// The binary runs use: the fixed one, else the one PATH and the known
    /// install locations hold.
    pub fn resolve_executable(&self) -> Result<PathBuf, HarnessError> {
        if let Some(exe) = &self.executable {
            return Ok(exe.clone());
        }
        resolve_opencode_executable().ok_or_else(|| HarnessError::NotInstalled(INSTALL_HINT.into()))
    }

    /// Boot (or attach to) a server for a run/probe. Probes have no chat cwd:
    /// they boot in the user's home, where global provider config lives.
    async fn server(
        &self,
        cwd: Option<&str>,
        mcp: Option<&zeron_proto::McpServer>,
    ) -> Result<Server, HarnessError> {
        self.server_with_env(cwd, mcp, &[], &Default::default(), AccessMode::FullAccess)
            .await
    }

    /// [`Self::server`] for a run: the host-resolved run environment
    /// ([`RunRequest::env`]) rides the spawned `opencode serve`, with the
    /// permission rules of its access mode.
    async fn server_with_env(
        &self,
        cwd: Option<&str>,
        mcp: Option<&zeron_proto::McpServer>,
        extra_mcp: &[zeron_proto::McpServer],
        run_env: &std::collections::BTreeMap<String, String>,
        access: AccessMode,
    ) -> Result<Server, HarnessError> {
        if let Some(base) = &self.base_url {
            if !extra_mcp.is_empty() {
                tracing::warn!(
                    target: "zeron_harness::opencode",
                    count = extra_mcp.len(),
                    "attached to an existing opencode server; plugin MCP servers are skipped"
                );
            }
            let server = Server::attached(base.clone());
            server.require_v2().await?;
            return Ok(server);
        }
        let exe = crate::executable_in(run_env, "OPENCODE_EXECUTABLE").unwrap_or_else(|| self.resolve_executable())?;
        Server::spawn_with_extras(
            &exe,
            cwd,
            self.startup_timeout,
            mcp,
            extra_mcp,
            run_env,
            access,
        )
        .await
    }

    /// One short-lived server answers both discovery calls. Also primes the
    /// commands cache so concurrent picker/composer fetches share one boot.
    async fn probe_models(&self) -> Result<Vec<Model>, HarnessError> {
        let _guard = self.probe_lock.lock().await;
        let mut server = self.server(None, None).await?;
        let result = async {
            let providers = server.provider_catalog(None).await?;
            let mut models = models_from_providers(&providers);
            let agents = server.get_json("/api/agent", None).await?;
            let option = agent_option(&agents);
            for model in &mut models {
                model.options.push(option.clone());
            }
            if models.is_empty() {
                return Err(HarnessError::Protocol(
                    "opencode advertised no models (`opencode auth login` to configure a provider)"
                        .into(),
                ));
            }
            if let Ok(commands) = server.commands_wire(None).await {
                let _ = self.commands_cache.set(commands_from_wire(&commands));
            }
            Ok(models)
        }
        .await;
        server.shutdown(self.kill_grace).await;
        result
    }

    async fn probe_commands(&self) -> Result<Vec<SlashCommand>, HarnessError> {
        let _guard = self.probe_lock.lock().await;
        if let Some(commands) = self.commands_cache.get() {
            return Ok(commands.clone());
        }
        let mut server = self.server(None, None).await?;
        let result = server
            .commands_wire(None)
            .await
            .map(|v| commands_from_wire(&v));
        server.shutdown(self.kill_grace).await;
        result
    }
}

#[async_trait]
impl Harness for OpencodeHarness {
    fn id(&self) -> HarnessId {
        HarnessId::Opencode
    }
    fn display_name(&self) -> &str {
        // Must match the registry's lazy descriptor.
        "OpenCode"
    }
    fn supports_steering(&self) -> bool {
        true
    }
    /// Steers queue and deliver as the next prompt when the live turn goes
    /// idle — opencode has no mid-turn injection on this wire.
    fn steering_mode(&self) -> SteeringMode {
        // A member's steer preempts the generation (never a running tool)
        // and continues the turn immediately; a system steer
        // (`non_preemptive`) waits for the turn to go idle. See
        // `maybe_preempt!`.
        SteeringMode::StepBoundary
    }
    fn reasoning_levels(&self) -> &[ReasoningLevel] {
        REASONING_LEVELS
    }
    fn installed(&self) -> bool {
        self.executable.is_some()
            || self.base_url.is_some()
            || resolve_opencode_executable().is_some()
    }
    fn executable_path(&self) -> Option<PathBuf> {
        self.resolve_executable().ok()
    }
    /// `session.status{idle}` is a real terminal frame per turn: the engine
    /// can retire its quiesce watchdogs.
    fn deterministic_turn_end(&self) -> bool {
        true
    }
    /// Aborting the session ends the turn; the server and the session take
    /// the next prompt.
    fn stops_turn_in_place(&self) -> bool {
        true
    }
    /// The model and effort are set on the session, so a change applies from
    /// the next prompt without a new server. Clearing one back to the
    /// default cannot be expressed that way. Plan mode is opencode's `plan`
    /// agent, also set on the session, so it too changes in place. The access mode
    /// does not: its permission rules are read when the server starts.
    fn reconfigures_in_place(&self, live: &RunRequest, next: &RunRequest) -> bool {
        live.cwd == next.cwd
            && (next.model.is_some() || live.model.is_none())
            && (next.reasoning.is_some() || live.reasoning.is_none())
            && access(live) == access(next)
            // Folders of skills are read when the server starts.
            && crate::extra_skill_dirs(live) == crate::extra_skill_dirs(next)
    }
    /// Full access approves every permission request, as every run did
    /// before modes; the others add `ask` rules to the server's config so
    /// opencode raises what they ask about (its defaults allow everything),
    /// and put each of those to the person.
    fn access_modes(&self) -> &[AccessMode] {
        &AccessMode::ALL
    }
    fn supports_plan(&self) -> bool {
        true
    }

    /// Live discovery off `GET /provider` (what the desktop app populates its
    /// picker from). Account/config changes invalidate the last-good catalog;
    /// explicit refreshes bypass cooldown while overlapping probes coalesce.
    fn model_context(&self) -> Result<Option<crate::ModelContext>, HarnessError> {
        let binary = if let Some(base) = &self.base_url {
            PathBuf::from(base)
        } else {
            self.resolve_executable()?
        };
        crate::model_context::context(self.id(), &binary, &[]).map(Some)
    }
    async fn model_catalog(&self, force: bool) -> Result<crate::ModelCatalog, HarnessError> {
        self.model_context()?.unwrap().log();
        self.models_cache
            .get_with_timeout(
                force,
                self.startup_timeout * 3 + Duration::from_secs(1),
                || self.model_context().map(|c| c.unwrap().key()),
                || self.probe_models(),
            )
            .await
    }
    async fn models(&self) -> Result<Vec<Model>, HarnessError> {
        self.model_catalog(true).await.map(|c| c.models)
    }

    async fn skills(
        &self,
        cwd: &std::path::Path,
    ) -> Result<Option<Vec<zeron_proto::invocation::Skill>>, HarnessError> {
        let mut skills = crate::skills::discover(self.id(), cwd).await?;
        let _guard = self.probe_lock.lock().await;
        let directory = cwd
            .to_str()
            .ok_or_else(|| HarnessError::Protocol("Project path is not UTF-8".into()))?;
        let mut server = self.server(Some(directory), None).await?;
        let result = server.commands_wire(Some(directory)).await;
        server.shutdown(self.kill_grace).await;
        let commands = result?;
        merge_skill_commands(&mut skills, &commands);
        Ok(Some(skills))
    }

    async fn commands(&self) -> Result<Vec<SlashCommand>, HarnessError> {
        self.commands_cache
            .get_or_try_init(|| self.probe_commands())
            .await
            .cloned()
    }

    async fn commands_for(&self, cwd: &std::path::Path) -> Result<Vec<SlashCommand>, HarnessError> {
        let _guard = self.probe_lock.lock().await;
        let directory = cwd
            .to_str()
            .ok_or_else(|| HarnessError::Protocol("Project path is not UTF-8".into()))?;
        let mut server = self.server(Some(directory), None).await?;
        let result = server
            .commands_wire(Some(directory))
            .await
            .map(|v| commands_from_wire(&v));
        server.shutdown(self.kill_grace).await;
        result
    }

    async fn run(
        &self,
        mut request: RunRequest,
        controls: RunControls,
    ) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
        let bare = request.bare_system_prompt.is_some();
        let initial_native_command_selected = if bare {
            // A host's system job: its prompt is data, sent as is.
            if self.base_url.is_some() {
                // A server Zeron did not start keeps its own tools and
                // servers.
                return Err(crate::bare_unsupported("OpenCode (an attached server)"));
            }
            bare_request(&mut request)?;
            false
        } else {
            // The engine intentionally leaves OpenCode's canonical invocation
            // intact. Capture the selected identity before converting it to the
            // provider's `/command arguments` text.
            let selected = selected_native_command(&request.prompt, self.id());
            request.prompt = zeron_proto::invocation::harness_prompt(&request.prompt, self.id());
            // The host's folders of skills beside the working folder's, in
            // the run's inline config before its server is started or
            // picked by its environment ([`crate::EXTRA_SKILL_DIRS_ENV`]).
            with_extra_skill_dirs(&mut request)?;
            // Code Mode on or off for this run, in the same inline layer
            // ([`with_code_mode`]), before its server is started.
            with_code_mode(&mut request)?;
            selected
        };
        let cwd = (!request.cwd.is_empty()).then(|| request.cwd.clone());
        let server = self
            .server_with_env(
                cwd.as_deref(),
                request.mcp.as_ref(),
                &request.extra_mcp,
                &request.env,
                access(&request),
            )
            .await?;
        let (event_tx, event_rx) = mpsc::channel::<Result<AgentEvent, HarnessError>>(256);
        tokio::spawn(run_session(Session {
            server,
            event_tx,
            controls,
            request,
            interrupt_grace: self.interrupt_grace,
            kill_grace: self.kill_grace,
            bus_timeouts: self.bus_timeouts,
            known_commands: None, // Resolve the live session directory, never a global probe cache.
            initial_native_command_selected,
            prepared: None,
        }));
        Ok(futures::stream::unfold(event_rx, |mut rx| async move {
            rx.recv().await.map(|ev| (ev, rx))
        })
        .boxed())
    }

    /// A host's system job's `opencode serve` started now, bare, as
    /// [`Self::run`] would start it ([`bare_request`]: its agent and every
    /// permission denied in its inline config, every MCP server off, project
    /// config unread, listening on loopback alone), up to its session: the
    /// config checked for any server left on, the [`BARE_AGENT`] session
    /// made, its model set. No prompt is posted: nothing reaches the model
    /// until [`OpencodeStandby`] is asked. Only a bare system job, on a
    /// server this driver starts (an attached one runs none).
    async fn open_bare(&self, mut request: RunRequest) -> Result<Option<Box<dyn crate::BareStandby>>, HarnessError> {
        if request.bare_system_prompt.is_none() || self.base_url.is_some() {
            return Ok(None);
        }
        bare_request(&mut request)?;
        request.prompt.clear();
        let cwd = (!request.cwd.is_empty()).then(|| request.cwd.clone());
        let server = self
            .server_with_env(cwd.as_deref(), None, &[], &request.env, access(&request))
            .await?;
        // Killed at once if this is given up on (dropped) part-way: the
        // harness's lease goes as that unwinds ([`BareServer`]).
        let mut opening = BareServer { inner: Some((server, None)) };
        let setup = {
            let (server, session) = opening.inner.as_mut().expect("just opened");
            tokio::time::timeout(
                STANDBY_SETUP,
                prepare_bare_session(server, session, &request, cwd.as_deref()),
            )
            .await
            .unwrap_or_else(|_| {
                Err(HarnessError::Protocol(format!(
                    "OpenCode's bare session was not ready within {}s",
                    STANDBY_SETUP.as_secs()
                )))
            })
        };
        let (mut server, session) = opening.inner.take().expect("still open");
        let prepared = match setup {
            Ok(prepared) => prepared,
            Err(error) => {
                // Failed or timed out: its session deleted and its server
                // ended and reaped before the error is said, so the
                // harness's lease (let go once this returns) never outlives
                // its process, as every other driver's open.
                if let Some(id) = session {
                    server.forget_session(&id, cwd.as_deref()).await;
                }
                server.shutdown(self.kill_grace).await;
                return Err(error);
            }
        };
        Ok(Some(Box::new(OpencodeStandby {
            inner: std::sync::Mutex::new(Some(OpencodeReady {
                server,
                prepared,
                request,
                interrupt_grace: self.interrupt_grace,
                kill_grace: self.kill_grace,
                bus_timeouts: self.bus_timeouts,
                lease: None,
            })),
        })))
    }
}

/// How long a standby's server may take to make its bare session.
const STANDBY_SETUP: Duration = Duration::from_secs(60);

/// A bare session made on a fresh server, its prompt not yet posted
/// ([`prepare_bare_session`]).
struct PreparedSession {
    session_id: String,
    providers: ProviderCatalog,
}

/// A bare run's setup on `server` up to its prompt, as [`run_session`]
/// makes it: the merged config checked (fail closed: a server some layer
/// still enables must not reach the model), the [`BARE_AGENT`] session made
/// with every permission denied (its id put in `made` at once, so it is
/// deleted however the setup ends), the provider catalog read and the
/// model (and its advertised variant) set on the session.
async fn prepare_bare_session(
    server: &Server,
    made: &mut Option<String>,
    request: &RunRequest,
    dir: Option<&str>,
) -> Result<PreparedSession, HarnessError> {
    no_mcp_server_enabled(server, dir).await?;
    let session_id = create_session(server, dir, Some(BARE_AGENT), true).await?;
    *made = Some(session_id.clone());
    let providers = server.provider_catalog(dir).await.unwrap_or_default();
    if let Some((provider, model_id)) = request.model.as_deref().and_then(|m| m.split_once('/')) {
        let variant = pick_variant(&providers, provider, model_id, request.reasoning);
        server
            .set_model(&session_id, provider, model_id, variant.as_deref(), dir)
            .await?;
    }
    Ok(PreparedSession { session_id, providers })
}

/// A bare run's fail-closed check of the merged config: a server some
/// layer still enables (one the run could not name ahead) must not reach
/// the model.
async fn no_mcp_server_enabled(server: &Server, dir: Option<&str>) -> Result<(), HarnessError> {
    let config = server.get_json("/api/config", dir).await?;
    let enabled = enabled_mcp_servers(&config);
    if enabled.is_empty() {
        Ok(())
    } else {
        Err(HarnessError::Protocol(format!(
            "OpenCode cannot run a bare system job: MCP servers {} stay enabled",
            enabled.join(", ")
        )))
    }
}

/// A bare server while its standby opens, and the session made on it so
/// far. Taken out once the open succeeds or fails (a failure ends it, its
/// session deleted, before its error is said). Dropped with it still in,
/// the open given up on part-way, it is killed at once: the harness's
/// lease goes as that drop unwinds, and must not outlive the process. Its
/// session, never prompted, is left to the server's own store.
struct BareServer {
    inner: Option<(Server, Option<String>)>,
}

impl Drop for BareServer {
    fn drop(&mut self) {
        if let Some((server, _session)) = self.inner.take() {
            // `kill_on_drop`: the process is killed as its child drops.
            drop(server);
        }
    }
}

/// A standby's server's end, never handed to a run (dropped unasked, or
/// found dead): its session deleted
/// (best effort, bounded), then its process ended and reaped, and only
/// then its lease let go. Off the caller's thread where a runtime is there
/// to run it; at once (the process killed, the session left to the
/// server's own database) where not.
fn end_bare_server(
    mut server: Server,
    session: Option<String>,
    dir: Option<String>,
    kill_grace: Duration,
    lease: Option<crate::ExecutionLease>,
) {
    match tokio::runtime::Handle::try_current() {
        Ok(handle) => {
            handle.spawn(async move {
                if let Some(id) = session {
                    server.forget_session(&id, dir.as_deref()).await;
                }
                server.shutdown(kill_grace).await;
                drop(server);
                // Only now may an update swap the CLI.
                drop(lease);
            });
        }
        Err(_) => {
            drop(server);
            drop(lease);
        }
    }
}

/// OpenCode's [`crate::BareStandby`]: a bare `opencode serve` on loopback
/// with its [`BARE_AGENT`] session made ([`prepare_bare_session`]) and no
/// prompt posted, so it spends nothing while it waits. Asked once: the one
/// prompt posted to that session and its turn streamed; the session is
/// deleted and the server goes with the turn. Dropped unasked, both go at
/// once.
struct OpencodeStandby {
    inner: std::sync::Mutex<Option<OpencodeReady>>,
}

struct OpencodeReady {
    server: Server,
    prepared: PreparedSession,
    request: RunRequest,
    interrupt_grace: Duration,
    kill_grace: Duration,
    bus_timeouts: BusTimeouts,
    /// Held until its process is reaped ([`crate::BareStandby::hold_lease`]).
    lease: Option<crate::ExecutionLease>,
}

impl OpencodeStandby {
    fn take(&self) -> Option<OpencodeReady> {
        self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take()
    }
}

fn reap_opencode_standby(ready: OpencodeReady) {
    let OpencodeReady { server, prepared, request, kill_grace, lease, .. } = ready;
    let dir = (!request.cwd.is_empty()).then_some(request.cwd);
    end_bare_server(server, Some(prepared.session_id), dir, kill_grace, lease);
}

#[async_trait]
impl crate::BareStandby for OpencodeStandby {
    fn is_alive(&self) -> bool {
        let mut inner = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        inner
            .as_mut()
            .is_some_and(|ready| ready.server.child.is_some() && ready.server.exited().is_none())
    }

    fn hold_lease(&mut self, lease: crate::ExecutionLease) {
        if let Some(ready) = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_mut() {
            ready.lease = Some(lease);
        }
    }

    async fn ask(
        self: Box<Self>,
        prompt: String,
        controls: RunControls,
    ) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
        let Some(mut ready) = self.take() else {
            return Err(HarnessError::Protocol("this standby was already asked".into()));
        };
        if ready.server.exited().is_some() {
            // Its server ended on its own: the host runs the job cold.
            reap_opencode_standby(ready);
            return Err(HarnessError::Protocol("the standby's opencode server had already ended".into()));
        }
        ready.request.prompt = prompt;
        let OpencodeReady { server, prepared, request, interrupt_grace, kill_grace, bus_timeouts, lease } = ready;
        // The session holds the lease from here until its server is reaped.
        let mut controls = controls;
        if controls.execution_lease.is_none() {
            controls.execution_lease = lease;
        }
        let (event_tx, event_rx) = mpsc::channel::<Result<AgentEvent, HarnessError>>(256);
        tokio::spawn(run_session(Session {
            server,
            event_tx,
            controls,
            request,
            interrupt_grace,
            kill_grace,
            bus_timeouts,
            known_commands: None,
            initial_native_command_selected: false,
            prepared: Some(prepared),
        }));
        Ok(crate::ending_at_done(
            futures::stream::unfold(event_rx, |mut rx| async move { rx.recv().await.map(|ev| (ev, rx)) }).boxed(),
        ))
    }
}

impl Drop for OpencodeStandby {
    fn drop(&mut self) {
        if let Some(ready) = self.take() {
            reap_opencode_standby(ready);
        }
    }
}

// ---------------------------------------------------------------------------
// Server process + HTTP plumbing
// ---------------------------------------------------------------------------

struct Server {
    child: Option<Child>,
    base: String,
    /// `Authorization` header value (`Basic <b64>`), when we own the process.
    auth: Option<String>,
    client: reqwest::Client,
    stderr_tail: crate::StderrTail,
    /// The server's version, from its version-bearing health answer:
    /// resolved during spawn readiness, else on first use. `None` when no
    /// health route named one.
    version: tokio::sync::OnceCell<Option<ServerVersion>>,
    /// Keeps preview discovery off our own server's port while it lives.
    _port: Option<crate::agent_ports::Reservation>,
}

#[derive(Clone, Debug)]
struct ServerVersion {
    raw: String,
    number: Option<(u64, u64, u64)>,
}

impl ServerVersion {
    /// Whether the server is `min` or newer. A version that says no number,
    /// or 2.x's pre-release `0.0.0-<tag>`, is taken as the newest: the
    /// request formats follow what OpenCode ships now.
    fn at_least(&self, min: (u64, u64, u64)) -> bool {
        match self.number {
            None | Some((0, 0, 0)) => true,
            Some(number) => number >= min,
        }
    }

    fn parse(raw: &str) -> Self {
        let number = (|| {
            let start = raw.find(|c: char| c.is_ascii_digit())?;
            let mut parts = raw[start..].split('.');
            let major = parts.next()?.parse().ok()?;
            let minor = parts.next()?.parse().ok()?;
            let patch = parts
                .next()?
                .split(|c: char| !c.is_ascii_digit())
                .next()?
                .parse()
                .ok()?;
            Some((major, minor, patch))
        })();
        Self {
            raw: raw.to_owned(),
            number,
        }
    }
}

/// What a readiness probe found.
#[derive(Debug)]
enum Probe {
    /// A 2.x health route answered with its version.
    Ready(ServerVersion),
    /// Nothing version-bearing answered yet: still booting (or not opencode).
    Booting,
}

impl Probe {
    /// Probe the 2.x health routes. A version-bearing JSON response
    /// distinguishes the API from web UI catch-alls. With `legacy`, a server
    /// answering none of them is also asked the 1.x `/global/health`, and a
    /// 1.x version there is refused ([`opencode_1_unsupported`]). That probe
    /// is skipped when `--version` already said 2.x: while the port is still
    /// closed each extra probe costs a refused loopback connect — about 2s
    /// on Windows, which retries the SYN.
    ///
    /// `child` is the process being asked, where it is ours: once it has
    /// exited its port may be another program's, so nothing more is sent there.
    async fn run(
        server: &Server,
        mut child: Option<&mut Child>,
        legacy: bool,
    ) -> Result<Self, HarnessError> {
        let mut gone = || {
            child
                .as_mut()
                .is_some_and(|child| matches!(child.try_wait(), Ok(Some(_))))
        };
        for path in ["/api/info", "/api/status", "/api/health"] {
            if gone() {
                return Ok(Probe::Booting);
            }
            if let Some(version) = health_version(server, path).await? {
                return Ok(Probe::Ready(version));
            }
        }
        if legacy
            && !gone()
            && let Some(version) = health_version(server, "/global/health").await?
            && is_opencode_1(&version.raw)
        {
            return Err(opencode_1_unsupported(version.raw.trim()));
        }
        Ok(Probe::Booting)
    }
}

/// The version a health route answers with; `None` for no answer, a non-2xx
/// or a body without one (a web UI catch-all).
async fn health_version(
    server: &Server,
    path: &str,
) -> Result<Option<ServerVersion>, HarnessError> {
    let Ok(resp) = server.get_raw(path).await else {
        return Ok(None);
    };
    if matches!(resp.status().as_u16(), 401 | 403) {
        return Err(HarnessError::Protocol(format!(
            "opencode authentication rejected at {path}: {}",
            resp.status()
        )));
    }
    if !resp.status().is_success() {
        return Ok(None);
    }
    let Ok(v) = resp.json::<Value>().await else {
        return Ok(None);
    };
    Ok(v.get("version")
        .and_then(Value::as_str)
        .filter(|v| !v.trim().is_empty())
        .or_else(|| {
            v.pointer("/data/version")
                .and_then(Value::as_str)
                .filter(|v| !v.trim().is_empty())
        })
        .map(ServerVersion::parse))
}

impl Server {
    fn attached(base: String) -> Self {
        Self {
            child: None,
            base: base.trim_end_matches('/').to_owned(),
            auth: None,
            client: http_client(),
            stderr_tail: crate::StderrTail::default(),
            version: tokio::sync::OnceCell::new(),
            _port: None,
        }
    }

    /// The server's version: probed on first use unless spawn readiness
    /// already found it.
    async fn version(&self) -> Option<&ServerVersion> {
        self.version
            .get_or_init(|| async {
                match Probe::run(self, None, false).await {
                    Ok(Probe::Ready(version)) => Some(version),
                    _ => None,
                }
            })
            .await
            .as_ref()
    }

    /// An attached server must speak the 2.x wire: a 1.x one is refused with
    /// the upgrade instruction. One still starting up is given
    /// [`ATTACH_BOOT_WAIT`] to answer; one that answers no health route by
    /// then is refused too.
    async fn require_v2(&self) -> Result<(), HarnessError> {
        let until = tokio::time::Instant::now() + ATTACH_BOOT_WAIT;
        loop {
            match Probe::run(self, None, true).await? {
                Probe::Ready(version) => {
                    let _ = self.version.set(Some(version));
                    return Ok(());
                }
                Probe::Booting if tokio::time::Instant::now() < until => {
                    tokio::time::sleep(ATTACH_BOOT_POLL).await;
                }
                Probe::Booting => {
                    return Err(HarnessError::Protocol(format!(
                        "the opencode server at {} answered none of /api/info, /api/status or \
                         /api/health with a version in {} s; OpenCode 2.x is required",
                        self.base,
                        ATTACH_BOOT_WAIT.as_secs()
                    )));
                }
            }
        }
    }

    #[cfg(test)]
    async fn spawn(
        exe: &std::path::Path,
        cwd: Option<&str>,
        startup: Duration,
        mcp: Option<&zeron_proto::McpServer>,
    ) -> Result<Self, HarnessError> {
        Self::spawn_with_env(
            exe,
            cwd,
            startup,
            mcp,
            &Default::default(),
            AccessMode::FullAccess,
        )
        .await
    }

    /// [`Self::spawn_with_extras`] without plugin MCP servers.
    #[cfg(test)]
    async fn spawn_with_env(
        exe: &std::path::Path,
        cwd: Option<&str>,
        startup: Duration,
        mcp: Option<&zeron_proto::McpServer>,
        run_env: &std::collections::BTreeMap<String, String>,
        access: AccessMode,
    ) -> Result<Self, HarnessError> {
        Self::spawn_with_extras(exe, cwd, startup, mcp, &[], run_env, access).await
    }

    /// Spawn `opencode serve` on a loopback port of its own choosing with a
    /// per-run Basic password, read the port it bound from its stdout, and wait
    /// for a version-bearing health answer. Nothing is sent before it has said
    /// its port: one picked here could be another program's by the time the
    /// server binds, and that program would be sent the password. An OpenCode
    /// 1.x is refused before it is launched ([`opencode_1_unsupported`]).
    /// `run_env` is the host-resolved run environment
    /// ([`RunRequest::env`]); `access` adds its permission
    /// rules ([`access_config`]). The plugins' native MCP servers
    /// ([`RunRequest::extra_mcp`]) ride beside Zeron's own `mcp`.
    ///
    /// Every opencode process shares one SQLite database; a server booting
    /// while another migrates or checkpoints it can exit with "database is
    /// locked" (more often on Windows, whose file locks are mandatory and
    /// whose malware scan holds new WAL files), and concurrent first starts
    /// race each other's schema migration ([`MigrationRace`]). Those exits, and
    /// one over a port it tried and found taken, alone are retried.
    async fn spawn_with_extras(
        exe: &std::path::Path,
        cwd: Option<&str>,
        startup: Duration,
        mcp: Option<&zeron_proto::McpServer>,
        extra_mcp: &[zeron_proto::McpServer],
        run_env: &std::collections::BTreeMap<String, String>,
        access: AccessMode,
    ) -> Result<Self, HarnessError> {
        // Known up front (cached per binary): a 1.x is refused here, and a
        // known 2.x skips the 1.x health probe.
        let version = opencode_version(exe).await;
        if let Some(version) = &version
            && opencode_1_release(version)
        {
            return Err(opencode_1_unsupported(&version.to_string()));
        }
        let mut attempt = 0;
        loop {
            match Self::spawn_once(
                exe,
                cwd,
                startup,
                mcp,
                extra_mcp,
                run_env,
                access,
                version.as_ref(),
            )
            .await
            {
                Err(SpawnFailure::Retryable(error)) if attempt < SPAWN_RETRIES => {
                    attempt += 1;
                    tracing::warn!(
                        target: "zeron_harness::opencode",
                        attempt,
                        %error,
                        "opencode serve exited at startup on a transient fault; retrying"
                    );
                    tokio::time::sleep(SPAWN_RETRY_DELAY * attempt).await;
                }
                Err(SpawnFailure::Retryable(error) | SpawnFailure::Fatal(error)) => {
                    return Err(error);
                }
                Ok(server) => return Ok(server),
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn spawn_once(
        exe: &std::path::Path,
        cwd: Option<&str>,
        startup: Duration,
        mcp: Option<&zeron_proto::McpServer>,
        extra_mcp: &[zeron_proto::McpServer],
        run_env: &std::collections::BTreeMap<String, String>,
        access: AccessMode,
        version: Option<&semver::Version>,
    ) -> Result<Self, SpawnFailure> {
        let fatal = SpawnFailure::Fatal;
        let password = uuid::Uuid::new_v4().to_string();
        let mut cmd = Command::new(exe);
        cmd.arg("serve")
            .arg("--port")
            .arg("0")
            .arg("--hostname")
            .arg("127.0.0.1");
        crate::compose_child_path(&mut cmd, exe);
        crate::apply_run_env(&mut cmd, run_env);
        let restricted = !access.is_full_access();
        if mcp.is_some() || !extra_mcp.is_empty() || restricted {
            // Set after the run env, merging into its inline config (the
            // user's layer for this run) rather than replacing it.
            let mut inline = run_env
                .get("OPENCODE_CONFIG_CONTENT")
                .cloned()
                .or_else(|| std::env::var("OPENCODE_CONFIG_CONTENT").ok());
            inline = mcp_configs(inline, mcp, extra_mcp).map_err(fatal)?;
            if restricted {
                let policies = version.is_some_and(|version| *version >= ASK_POLICY_VERSION);
                inline = Some(access_config(inline.as_deref(), access, policies).map_err(fatal)?);
            }
            if let Some(inline) = inline {
                cmd.env("OPENCODE_CONFIG_CONTENT", inline);
            }
        }
        // Ours win over anything inherited: 2.x prefers OPENCODE_PASSWORD
        // over the legacy name, and a user's own value (or username) would
        // otherwise lock us out of our own server (401).
        cmd.env("OPENCODE_PASSWORD", &password)
            .env("OPENCODE_SERVER_PASSWORD", &password)
            .env("OPENCODE_SERVER_USERNAME", "opencode")
            .env("OPENCODE_CLIENT", "zeron");
        // Probes have no project: run them from home, where the global
        // config lives, never the engine's own working directory (which for
        // a GUI or service launch can be System32 or the install folder).
        match cwd {
            Some(cwd) => {
                cmd.current_dir(cwd);
            }
            None => {
                if let Some(home) = crate::executable::home_dir().filter(|h| h.is_dir()) {
                    cmd.current_dir(home);
                }
            }
        }
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let mut child = crate::process::spawn_agent(&mut cmd).map_err(|e| {
            let cwd = cwd.map(std::path::Path::new);
            fatal(crate::executable::spawn_error(e, cwd, || {
                crate::executable::binary_hint(exe)
            }))
        })?;
        let stderr_tail = crate::StderrTail::default();
        // Matched per line: the tail keeps only the last few, and Node prints
        // the EADDRINUSE message above a stack trace that scrolls it out.
        let transient = Arc::new(std::sync::atomic::AtomicBool::new(false));
        if let Some(stderr) = child.stderr.take() {
            let tail = stderr_tail.clone();
            let transient = transient.clone();
            tokio::spawn(async move {
                let mut lines = crate::lossy_lines::lossy_lines(stderr);
                let mut migration = MigrationRace::default();
                while let Ok(Some(line)) = lines.next_line().await {
                    tracing::debug!(target: "zeron_harness::opencode", "stderr: {line}");
                    if migration.feed(&line)
                        || is_database_locked(&line)
                        || is_address_in_use(&line)
                    {
                        transient.store(true, std::sync::atomic::Ordering::Release);
                    }
                    tail.push(&line);
                }
                tail.close();
            });
        }
        let port = Arc::new(OnceLock::new());
        let listening = Arc::new(tokio::sync::Notify::new());
        if let Some(stdout) = child.stdout.take() {
            let (port, listening) = (port.clone(), listening.clone());
            tokio::spawn(async move { read_port(stdout, &port, &listening).await });
        }

        use base64::Engine as _;
        let auth = format!(
            "Basic {}",
            base64::engine::general_purpose::STANDARD.encode(format!("opencode:{password}"))
        );
        let mut server = Self {
            child: Some(child),
            // Known once it says its port.
            base: String::new(),
            auth: Some(auth),
            client: http_client(),
            stderr_tail,
            version: tokio::sync::OnceCell::new(),
            _port: None,
        };

        // Readiness: the server binds a few seconds into the process's life
        // (minutes on plugin-heavy cold starts). An exited child fails fast
        // with its stderr tail instead of burning the whole budget.
        let deadline = tokio::time::Instant::now() + startup;
        loop {
            let said = port.get().copied();
            if server._port.is_none()
                && let Some(Some(port)) = said
            {
                server.base = format!("http://127.0.0.1:{port}");
                server._port = Some(crate::agent_ports::reserve(port));
            }
            let probed = if server._port.is_some() {
                // Out of `server` while that is borrowed, to be looked at
                // before each request.
                let mut child = server.child.take();
                let probed = Probe::run(&server, child.as_mut(), version.is_none()).await;
                server.child = child;
                probed
            } else {
                Ok(Probe::Booting)
            };
            // One that closes its stdout is most often exiting: how it did
            // says more than that it did.
            if said == Some(None)
                && let Some(child) = server.child.as_mut()
            {
                let _ = tokio::time::timeout(EXIT_AFTER_STDOUT, child.wait()).await;
            }
            // After the probe, and whatever it found: what answered for a
            // child that is gone is another program, on the port it had.
            if let Some(status) = server.exited() {
                server.stderr_tail.wait_closed().await;
                let error = HarnessError::Protocol(crate::crash_message(
                    "opencode serve",
                    Some(status),
                    &server.stderr_tail,
                ));
                return Err(if transient.load(std::sync::atomic::Ordering::Acquire) {
                    SpawnFailure::Retryable(error)
                } else {
                    fatal(error)
                });
            }
            if said == Some(None) {
                server.shutdown(Duration::from_secs(1)).await;
                return Err(fatal(HarnessError::Protocol(
                    "opencode serve closed its output before it said which port it listens on"
                        .into(),
                )));
            }
            match probed {
                Ok(Probe::Ready(found)) => {
                    tracing::debug!(version = found.raw.as_str(), "opencode ready");
                    let _ = server.version.set(Some(found));
                    break;
                }
                Ok(Probe::Booting) => {}
                Err(error) => {
                    server.shutdown(Duration::from_secs(1)).await;
                    return Err(fatal(error));
                }
            }
            if tokio::time::Instant::now() >= deadline {
                server.shutdown(Duration::from_secs(1)).await;
                let version = version.map_or_else(|| "unknown".to_owned(), |v| v.to_string());
                let silent = if server._port.is_none() {
                    " (it never said which port it listens on)"
                } else {
                    ""
                };
                return Err(fatal(HarnessError::Protocol(format!(
                    "opencode serve (version {version}) did not become healthy within {}s{silent}. \
                     OpenCode 2.x is required (`{OPENCODE_2_INSTALL}`); otherwise raise {} \
                     if this machine's plugin load is genuinely slow",
                    startup.as_secs(),
                    STARTUP_TIMEOUT_ENV,
                ))));
            }
            // The listening line means the port is bound: probe right away
            // rather than finishing the poll interval.
            tokio::select! {
                _ = tokio::time::sleep(HEALTH_POLL) => {}
                _ = listening.notified() => {}
            }
        }
        Ok(server)
    }

    fn request(&self, method: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        let mut req = self.client.request(method, format!("{}{path}", self.base));
        if let Some(auth) = &self.auth {
            req = req.header(reqwest::header::AUTHORIZATION, auth.clone());
        }
        req
    }

    /// Bounded health probe. opencode's boot window ACCEPTS connections but
    /// parks the request until the app is ready — and a request parked early
    /// enough is never answered at all (observed live, 1.18.18), so an
    /// unbounded send() wedges the whole startup. Abandon and re-poll.
    async fn get_raw(&self, path: &str) -> Result<reqwest::Response, reqwest::Error> {
        self.request(reqwest::Method::GET, path)
            .timeout(Duration::from_secs(2))
            .send()
            .await
    }

    /// GET with the session's directory scope (the server's per-request
    /// instance selector; both carriers set, matching the official SDK).
    async fn get_json(&self, path: &str, directory: Option<&str>) -> Result<Value, HarnessError> {
        self.get_response(path, directory)
            .await?
            .json()
            .await
            .map_err(|e| HarnessError::Protocol(format!("opencode GET {path}: {e}")))
    }

    async fn get<T: serde::de::DeserializeOwned + Send + 'static>(
        &self,
        path: &str,
        directory: Option<&str>,
    ) -> Result<T, HarnessError> {
        let response = self.get_response(path, directory).await?;
        decode_json_response(response)
            .await
            .map_err(|e| HarnessError::Protocol(format!("opencode GET {path}: {e}")))
    }

    async fn get_response(
        &self,
        path: &str,
        directory: Option<&str>,
    ) -> Result<reqwest::Response, HarnessError> {
        let req = self
            .request(reqwest::Method::GET, path)
            .timeout(CALL_TIMEOUT);
        let resp = self
            .scoped(req, directory)
            .send()
            .await
            .map_err(|e| HarnessError::Protocol(format!("opencode GET {path}: {e}")))?;
        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(HarnessError::Protocol(format!(
                "opencode GET {path}: {status} {}",
                truncate_body(&body)
            )));
        }
        Ok(resp)
    }

    async fn post_json(
        &self,
        path: &str,
        directory: Option<&str>,
        body: &Value,
    ) -> Result<Value, HarnessError> {
        let (status, text) = self.post_json_raw(path, directory, body).await?;
        if !status.is_success() {
            return Err(HarnessError::Protocol(post_error_message(
                path, status, &text,
            )));
        }
        Ok(serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    /// POST returning `(status, raw body)`; only transport failures error.
    /// HTTP status handling is the caller's (the lazy-migration retry in
    /// [`create_session`] needs to see 5xx, not a preformatted message).
    async fn post_json_raw(
        &self,
        path: &str,
        directory: Option<&str>,
        body: &Value,
    ) -> Result<(reqwest::StatusCode, String), HarnessError> {
        let req = self
            .request(reqwest::Method::POST, path)
            .timeout(CALL_TIMEOUT)
            .json(body);
        let resp = self
            .scoped(req, directory)
            .send()
            .await
            .map_err(|e| HarnessError::Protocol(format!("opencode POST {path}: {e}")))?;
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        Ok((status, text))
    }

    /// Directory scope: the server's per-request instance selector. Its
    /// strict query validation rejects unknown params, so the header alone
    /// scopes the request (verified live, 2.0.3).
    fn scoped(
        &self,
        req: reqwest::RequestBuilder,
        directory: Option<&str>,
    ) -> reqwest::RequestBuilder {
        match directory {
            Some(dir) => req.header("x-opencode-directory", encode_directory(dir)),
            None => req,
        }
    }

    /// Delete a session, best effort (a bare run leaves none behind).
    async fn forget_session(&self, session_id: &str, directory: Option<&str>) {
        let path = format!("/api/session/{session_id}");
        let req = self
            .request(reqwest::Method::DELETE, &path)
            .timeout(Duration::from_secs(5));
        match self.scoped(req, directory).send().await {
            Ok(response) if response.status().is_success() => {}
            Ok(response) => tracing::debug!(
                target: "zeron_harness::opencode",
                status = %response.status(),
                "could not delete a bare run's session"
            ),
            Err(error) => tracing::debug!(
                target: "zeron_harness::opencode",
                %error,
                "could not delete a bare run's session"
            ),
        }
    }

    async fn shutdown(&mut self, kill_grace: Duration) {
        if let Some(child) = self.child.as_mut() {
            // The server and every command it started.
            crate::shutdown_agent(child, Vec::new(), kill_grace).await;
        }
    }

    /// Session lookup for resume: the info object (wrapped in `{data}`), or
    /// [`SessionLookup::Gone`] when the server says it has no such session
    /// ([`session_gone`]). Any other failure (no answer, a timeout, an auth
    /// or server error, a body that is not JSON) is an `Err`: the run fails
    /// and the stored session is kept for the next message.
    async fn session_info(
        &self,
        session_id: &str,
        directory: Option<&str>,
    ) -> Result<SessionLookup, HarnessError> {
        let path = format!("/api/session/{session_id}");
        let req = self
            .request(reqwest::Method::GET, &path)
            .timeout(CALL_TIMEOUT);
        let resp = self
            .scoped(req, directory)
            .send()
            .await
            .map_err(|e| HarnessError::Protocol(format!("opencode GET {path}: {e}")))?;
        let status = resp.status();
        if !status.is_success() {
            let body = truncate_body(&resp.text().await.unwrap_or_default());
            if session_gone(status, &body) {
                return Ok(SessionLookup::Gone(format!("{status} {body}")));
            }
            return Err(HarnessError::Protocol(format!(
                "opencode GET {path}: {status} {body}"
            )));
        }
        let info: Value = resp
            .json()
            .await
            .map_err(|e| HarnessError::Protocol(format!("opencode GET {path}: {e}")))?;
        Ok(SessionLookup::Found(unwrap_data(info)))
    }

    /// Provider catalog for the picker, variant picking, and context
    /// windows: the flat enabled-model list on `/api/model`, folded into the
    /// provider-keyed [`ProviderCatalog`].
    async fn provider_catalog(
        &self,
        directory: Option<&str>,
    ) -> Result<ProviderCatalog, HarnessError> {
        // The catalog syncs from models.dev shortly after the health
        // endpoint opens: an empty list right then is a race, not a fact —
        // poll briefly before believing it.
        for attempt in 0..5 {
            let list: V2ModelList = self.get("/api/model", directory).await?;
            if !list.data.is_empty() || attempt == 4 {
                return Ok(catalog_from_v2_models(list.data));
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
        unreachable!("loop returns on the last attempt")
    }

    /// Slash commands: `{name, description}` entries wrapped in `{data}`.
    async fn commands_wire(&self, directory: Option<&str>) -> Result<Value, HarnessError> {
        let raw = self.get_json("/api/command", directory).await?;
        Ok(unwrap_data(raw))
    }

    /// Is the session mid-turn? `/api/session/active` lists the running
    /// sessions. `Err` = can't tell — the caller treats that as still running.
    async fn session_running(
        &self,
        session_id: &str,
        directory: Option<&str>,
    ) -> Result<bool, HarnessError> {
        let map = unwrap_data(self.get_json("/api/session/active", directory).await?);
        Ok(map
            .get(session_id)
            .is_some_and(|state| state.get("type").and_then(Value::as_str) != Some("idle")))
    }

    /// End the live turn.
    async fn abort_session(
        &self,
        session_id: &str,
        directory: Option<&str>,
    ) -> Result<Value, HarnessError> {
        let path = format!("/api/session/{session_id}/interrupt");
        self.post_json(&path, directory, &Value::Null).await
    }

    /// Model and reasoning variant ride the SESSION (set once per run, and
    /// again when a steer changes them), not the prompt.
    async fn set_model(
        &self,
        session_id: &str,
        provider: &str,
        model: &str,
        variant: Option<&str>,
        directory: Option<&str>,
    ) -> Result<(), HarnessError> {
        let mut model_ref = json!({ "providerID": provider, "id": model });
        if let Some(variant) = variant {
            model_ref["variant"] = json!(variant);
        }
        let path = format!("/api/session/{session_id}/model");
        self.post_json(&path, directory, &json!({ "model": model_ref }))
            .await
            .map(|_| ())
    }

    /// The same server for a detached task (no process ownership).
    fn handle(&self) -> Server {
        Server {
            child: None,
            base: self.base.clone(),
            auth: self.auth.clone(),
            client: self.client.clone(),
            stderr_tail: crate::StderrTail::default(),
            version: self.version.clone(),
            _port: None,
        }
    }

    /// The process exit, once our own server has died.
    fn exited(&mut self) -> Option<std::process::ExitStatus> {
        self.child.as_mut()?.try_wait().ok().flatten()
    }

    /// Did a prompt whose POST went unanswered reach the session anyway?
    /// Running means it did; so does its message existing under the id we
    /// minted (the server stores the prompt under it).
    async fn prompt_landed(&self, session_id: &str, message_id: &str, dir: Option<&str>) -> bool {
        let bound = Duration::from_secs(5);
        if let Ok(Ok(true)) =
            tokio::time::timeout(bound, self.session_running(session_id, dir)).await
        {
            return true;
        }
        let path = format!("/api/session/{session_id}/message/{message_id}");
        match tokio::time::timeout(bound, self.get_json(&path, dir)).await {
            Ok(Ok(message)) => [
                message.pointer("/info/id"),
                message.pointer("/data/id"),
                message.get("id"),
            ]
            .into_iter()
            .flatten()
            .any(|id| id.as_str() == Some(message_id)),
            _ => false,
        }
    }

    /// Requests still waiting on an answer, as bus payloads. The bus never
    /// replays, so a `permission.asked` or question emitted while it was
    /// reconnecting exists only here; unanswered, it blocks the turn for
    /// good. They are listed per session (forms from 2.0.11). Ownership is checked where the
    /// payloads are handled, like live ones. Best effort: a failed list adds
    /// nothing.
    async fn pending_requests(&self, sessions: &[String], dir: Option<&str>) -> Vec<Value> {
        let mut payloads = Vec::new();
        let listed = |path: String| async move {
            match self.get_json(&path, dir).await {
                Ok(list) => unwrap_data(list).as_array().cloned().unwrap_or_default(),
                Err(e) => {
                    tracing::debug!(
                        target: "zeron_harness::opencode",
                        "pending request sweep: {e}"
                    );
                    Vec::new()
                }
            }
        };
        let asked = |kind: &str, properties: Value| json!({"type": kind, "properties": properties});
        for session in sessions {
            for request in listed(format!("/api/session/{session}/permission")).await {
                payloads.push(asked("permission.asked", request));
            }
            for form in listed(format!("/api/session/{session}/form")).await {
                payloads.extend(v2_question_form_payload(&form));
            }
        }
        payloads
    }

    /// Abort `known` subagent sessions after their root was stopped. Only
    /// foreground subagents end with their parent; a background one keeps
    /// running (and spending) on a server a stopped turn leaves up. Bounded;
    /// failures (an already-idle or vanished child) are ignored.
    async fn abort_children(&self, mut known: Vec<String>, dir: Option<&str>) {
        let work = async {
            known.sort();
            known.dedup();
            futures::future::join_all(known.iter().map(|child| self.abort_session(child, dir)))
                .await;
        };
        if tokio::time::timeout(CHILD_ABORT_BUDGET, work)
            .await
            .is_err()
        {
            tracing::warn!(
                target: "zeron_harness::opencode",
                "aborting subagent sessions timed out"
            );
        }
    }
}

fn http_client() -> reqwest::Client {
    reqwest::Client::builder()
        // Every call goes to our own loopback `opencode serve` and carries its
        // Basic-auth password. reqwest's system/env proxy has no loopback
        // exemption, so without this a machine-wide proxy would receive it.
        .no_proxy()
        .connect_timeout(Duration::from_secs(2))
        // No global timeout: the SSE stream lives for the whole run and
        // sync calls are bounded per call site.
        .build()
        .unwrap_or_default()
}

/// The official SDK sends `x-opencode-directory` percent-encoded. Both
/// generations decode it with `decodeURIComponent`, so a Windows path
/// (`C%3A%5CUsers%5C…`) arrives byte-identical to what the SDK's
/// `encodeURIComponent` produces; `/` is left as is, which decodes the same.
fn encode_directory(dir: &str) -> String {
    percent_encode_path(dir)
}

/// Percent-encode every byte outside the unreserved set, keeping `/`.
fn percent_encode_path(dir: &str) -> String {
    let mut out = String::with_capacity(dir.len());
    for b in dir.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// The words a run whose setup failed ends with: [`RESUME_FAILED`] as it
/// is (no "harness protocol error"), any other failure as it says itself.
fn setup_error(error: HarnessError) -> String {
    match error {
        HarnessError::Protocol(message) if message == RESUME_FAILED => message,
        error => error.to_string(),
    }
}

/// What a resume's session lookup found ([`Server::session_info`]).
enum SessionLookup {
    /// The session's info object.
    Found(Value),
    /// The server has no such session: its status and body, for the log.
    Gone(String),
}

/// Whether a failed session lookup means the server has no such session
/// (verified live on 2.0.22): `404` (`SessionNotFoundError`), or `400`
/// refusing the id itself (`InvalidRequestError` on `sessionID`, an id not
/// in its `ses…` shape). Only then does a resume start fresh, as ACP's
/// `session_unrestorable` does.
fn session_gone(status: reqwest::StatusCode, body: &str) -> bool {
    status == reqwest::StatusCode::NOT_FOUND
        || (status == reqwest::StatusCode::BAD_REQUEST && body.contains("sessionID"))
}

fn truncate_body(body: &str) -> String {
    let trimmed = body.trim();
    if trimmed.len() <= 300 {
        trimmed.to_owned()
    } else {
        let mut end = 300;
        while end > 0 && !trimmed.is_char_boundary(end) {
            end -= 1;
        }
        format!("{}…", &trimmed[..end])
    }
}

/// POST failure text; 5xx adds where the body's `ref` resolves — opencode's
/// own error bodies say only "Check server logs for details.", which sends
/// users to us instead of the log that holds the actual cause.
fn post_error_message(path: &str, status: reqwest::StatusCode, body: &str) -> String {
    let base = format!("opencode POST {path}: {status} {}", truncate_body(body));
    if status.is_server_error() {
        format!(
            "{base} (server-side fault; the body's ref keys the cause in \
             ~/.local/share/opencode/log/opencode.log)"
        )
    } else {
        base
    }
}

// ---------------------------------------------------------------------------
// Discovery mapping
// ---------------------------------------------------------------------------

/// `GET /provider` → picker models: `{providerID}/{modelID}` ids, effort
/// ladder from the model's reasoning variants.
///
/// Only retain what the picker and run setup consume. `/provider` includes
/// the entire models.dev catalog, with large nested capabilities/config maps.
/// Building and cloning a Value for it measured a 112 MB engine heap peak.
/// Serde skips unknown fields and variant bodies without allocating trees.
#[derive(Debug, Default, serde::Deserialize)]
struct ProviderCatalog {
    all: Option<Vec<Provider>>,
    connected: Option<Vec<String>>,
}

#[derive(Debug, serde::Deserialize)]
struct Provider {
    id: Option<String>,
    name: Option<String>,
    models: Option<std::collections::BTreeMap<String, ProviderModel>>,
}

#[derive(Debug, serde::Deserialize)]
struct ProviderModel {
    #[serde(default)]
    limit: ProviderLimit,
    name: Option<String>,
    variants: Option<std::collections::BTreeMap<String, serde::de::IgnoredAny>>,
}

#[derive(Debug, Default, serde::Deserialize)]
struct ProviderLimit {
    context: Option<u64>,
}

/// Decode large catalogs without collecting a second, full HTTP body first.
/// The blocking parser reads through a 64KiB buffer; network reads stay on
/// Tokio. Dropping the caller also interrupts an outstanding body read.
async fn decode_json_response<T: serde::de::DeserializeOwned + Send + 'static>(
    response: reqwest::Response,
) -> Result<T, String> {
    let cancel = tokio_util::sync::CancellationToken::new();
    let _cancel_on_drop = cancel.clone().drop_guard();
    let stream = response
        .bytes_stream()
        .map(|chunk| chunk.map_err(std::io::Error::other))
        .take_until(cancel.cancelled_owned());
    let reader = tokio_util::io::StreamReader::new(Box::pin(stream));
    let reader = tokio_util::io::SyncIoBridge::new(reader);
    tokio::task::spawn_blocking(move || {
        serde_json::from_reader(std::io::BufReader::with_capacity(64 * 1024, reader))
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Filtered to CONNECTED providers: `all` is the entire models.dev catalog
/// (measured live: 194 providers / 7,203 models, nearly all needing an API
/// key the user hasn't set) — offering it verbatim made the picker slow to
/// open, slow to scroll, and full of models every run of which fails with
/// "Model not found" (field report, v0.2.21). `connected` names exactly
/// the usable set (credentialed + config-declared + the anonymous Zen
/// tier). An absent/empty `connected` (older server) falls back to `all`.
fn models_from_providers(providers: &ProviderCatalog) -> Vec<Model> {
    let connected: std::collections::HashSet<&str> = providers
        .connected
        .iter()
        .flatten()
        .map(String::as_str)
        .collect();
    let mut out = Vec::new();
    for provider in providers.all.iter().flatten() {
        let Some(provider_id) = provider.id.as_deref() else {
            continue;
        };
        if !connected.is_empty() && !connected.contains(provider_id) {
            continue;
        }
        let provider_name = provider.name.as_deref().unwrap_or(provider_id);
        let Some(models) = &provider.models else {
            continue;
        };
        let mut provider_models: Vec<Model> = models
            .iter()
            .map(|(model_id, model)| {
                let label = model.name.as_deref().unwrap_or(model_id).to_owned();
                let mut levels: Vec<ReasoningLevel> = model
                    .variants
                    .as_ref()
                    .map(|variants| {
                        variants
                            .keys()
                            .filter_map(|k| variant_to_level(k))
                            .collect()
                    })
                    .unwrap_or_default();
                levels.sort();
                levels.dedup();
                Model {
                    default: false,
                    id: format!("{provider_id}/{model_id}"),
                    label,
                    provider: Some(ModelProvider {
                        id: provider_id.to_owned(),
                        name: provider_name.to_owned(),
                    }),
                    description: Some(provider_name.to_owned()),
                    reasoning_levels: levels,
                    options: Vec::new(),
                }
            })
            .collect();
        provider_models.sort_by(|a, b| a.label.cmp(&b.label));
        out.extend(provider_models);
    }
    out
}

/// Stored with the models so overlapping discovery calls share the same probe.
fn agent_option(agents: &Value) -> ModelOption {
    let mut choices = vec![ModelOptionChoice {
        id: String::new(),
        label: "Server default".into(),
    }];
    for agent in agents
        .get("data")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        if agent.get("hidden").and_then(Value::as_bool) == Some(true)
            || agent.get("mode").and_then(Value::as_str) == Some("subagent")
        {
            continue;
        }
        if let (Some(id), Some(name)) = (
            agent.get("id").and_then(Value::as_str),
            agent.get("name").and_then(Value::as_str),
        ) && !id.is_empty()
        {
            choices.push(ModelOptionChoice {
                id: id.into(),
                label: name.into(),
            });
        }
    }
    ModelOption {
        id: "agent".into(),
        label: "Agent".into(),
        choices,
        default_choice: String::new(),
    }
}

/// OpenCode exposes plugin/configured skills in its native command catalog.
/// Source metadata prevents a command with the same name being misclassified.
fn merge_skill_commands(skills: &mut Vec<zeron_proto::invocation::Skill>, commands: &Value) {
    for command in commands.as_array().into_iter().flatten() {
        if command["source"] != "skill" {
            continue;
        }
        let Some(name) = command["name"]
            .as_str()
            .filter(|name| zeron_proto::invocation::valid_skill_command_name(name))
        else {
            continue;
        };
        if let Some(skill) = skills.iter_mut().find(|skill| skill.name == name) {
            skill.command = Some(zeron_proto::invocation::SkillCommand {
                name: name.into(),
                harness: HarnessId::Opencode,
            });
        } else {
            skills.push(zeron_proto::invocation::Skill {
                name: name.into(),
                path: format!("opencode-skill:{name}"),
                description: command["description"].as_str().unwrap_or_default().into(),
                enabled: true,
                command: Some(zeron_proto::invocation::SkillCommand {
                    name: name.into(),
                    harness: HarnessId::Opencode,
                }),
            });
        }
    }
}

fn commands_from_wire(commands: &Value) -> Vec<SlashCommand> {
    commands
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|c| {
                    let name = c.get("name").and_then(Value::as_str)?;
                    Some(SlashCommand {
                        name: name.to_owned(),
                        description: c
                            .get("description")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned(),
                        input_hint: None,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// `GET /api/model` (2.x): `{"location": .., "data": [Model.Info]}`.
#[derive(Debug, serde::Deserialize)]
struct V2ModelList {
    #[serde(default)]
    data: Vec<V2Model>,
}

#[derive(Debug, serde::Deserialize)]
struct V2Model {
    #[serde(rename = "providerID")]
    provider_id: String,
    id: String,
    name: Option<String>,
    #[serde(default)]
    limit: ProviderLimit,
    #[serde(default)]
    variants: Vec<V2Variant>,
    enabled: Option<bool>,
}

/// 2.x carries each variant as `{id, settings}` (settings ignored).
#[derive(Debug, serde::Deserialize)]
struct V2Variant {
    id: String,
}

/// The flat model list folds into the provider-keyed catalog shape that
/// variant picking and context windows read.
/// Providers keep their id as display name (`/api/model` names no
/// providers).
fn catalog_from_v2_models(models: Vec<V2Model>) -> ProviderCatalog {
    let mut order: Vec<String> = Vec::new();
    let mut grouped: HashMap<String, Vec<(String, ProviderModel)>> = HashMap::new();
    for model in models {
        if model.enabled == Some(false) {
            continue;
        }
        let provider_id = model.provider_id.clone();
        let entry = grouped.entry(provider_id.clone()).or_insert_with(|| {
            order.push(provider_id);
            Vec::new()
        });
        entry.push((
            model.id.clone(),
            ProviderModel {
                limit: model.limit,
                name: model.name,
                variants: Some(
                    model
                        .variants
                        .into_iter()
                        .map(|v| (v.id, serde::de::IgnoredAny))
                        .collect(),
                ),
            },
        ));
    }
    let all = order
        .into_iter()
        .map(|id| {
            let mut models = grouped.remove(&id).unwrap_or_default();
            models.sort_by(|a, b| a.0.cmp(&b.0));
            Provider {
                id: Some(id.clone()),
                name: Some(id),
                models: Some(models.into_iter().collect()),
            }
        })
        .collect();
    ProviderCatalog {
        all: Some(all),
        connected: None,
    }
}

/// Responses are wrapped in `{data}`; unwrap when present.
fn unwrap_data(value: Value) -> Value {
    value
        .get("data")
        .cloned()
        .filter(|d| d.is_object() || d.is_array())
        .unwrap_or(value)
}

// ---------------------------------------------------------------------------
// Session
// ---------------------------------------------------------------------------

struct Session {
    server: Server,
    event_tx: mpsc::Sender<Result<AgentEvent, HarnessError>>,
    controls: RunControls,
    request: RunRequest,
    interrupt_grace: Duration,
    kill_grace: Duration,
    bus_timeouts: BusTimeouts,
    known_commands: Option<Vec<SlashCommand>>,
    /// True only when the composer supplied a canonical leading command or
    /// provider-backed skill. Raw slash text deliberately stays false.
    initial_native_command_selected: bool,
    /// A bare session a standby already made on this server
    /// ([`OpencodeStandby`]): the setup is done, and the run goes straight
    /// to its prompt (the session still deleted however the run ends).
    prepared: Option<PreparedSession>,
}

fn new_message_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// Rotate the assistant message id; returns (previous, next).
fn rotate(id: &mut String) -> (String, String) {
    let prev = std::mem::replace(id, new_message_id());
    (prev, id.clone())
}

async fn send(tx: &mpsc::Sender<Result<AgentEvent, HarnessError>>, ev: AgentEvent) -> bool {
    tx.send(Ok(ev)).await.is_ok()
}

/// What the bus reader hands the session loop.
enum BusMsg {
    /// A stream (re)connected and delivered its first frame. The FIRST one
    /// gates the initial prompt: the bus has NO replay, and a
    /// fast-failing turn (bad model id errors in ~200ms) can emit
    /// busy → error → idle before a late subscription exists, leaving only
    /// the stall watchdog. Later ones mean a reconnect gap that may have
    /// swallowed our idle: the loop re-syncs from `GET /api/session/active`.
    Connected,
    Event(Value),
    /// The stream is gone past the reconnect budget (or the reader saw the
    /// consumer close).
    Disconnected,
    /// The server is up but no longer serving: the bus went silent and the
    /// server failed its health check, or no frame came within the wedge
    /// budget. Carries the run's error.
    Unresponsive(String),
}

/// Per-part streaming state (dedup between full-part snapshots and deltas).
#[derive(Default)]
struct PartState {
    /// "text" | "reasoning" | "tool".
    kind: String,
    /// Bytes of part text already emitted (snapshots resend the full text).
    emitted: usize,
    tool_started: bool,
    tool_done: bool,
    /// A Code Mode `execute` call's steps said so far, by their index in
    /// its `toolCalls`: (call said, result said). Snapshots resend the whole
    /// list, so each step is said once ([`execute_steps`]).
    steps: Vec<(bool, bool)>,
    /// What an open `shell` call was given, for the approval it may raise
    /// ([`permission_question`]).
    shell: Option<ShellInput>,
}

/// A `shell` call's own input: the command as written, and the directory it
/// asked to run in.
#[derive(Clone, Debug, PartialEq, Eq)]
struct ShellInput {
    command: String,
    workdir: Option<String>,
}

impl ShellInput {
    /// `None` unless `input` says its command as text. The directory is
    /// `workdir`; opencode takes a model's `cwd` for it when there is none.
    fn parse(input: &Value) -> Option<Self> {
        let command = input
            .get("command")
            .and_then(Value::as_str)
            .filter(|command| !command.trim().is_empty())?;
        let workdir = match input.get("workdir").or_else(|| input.get("cwd")) {
            None | Some(Value::Null) => None,
            Some(Value::String(dir)) => Some(dir.clone()),
            // Not a path as sent: shown as it came, never left out.
            Some(other) => Some(other.to_string()),
        };
        Some(Self {
            command: command.to_owned(),
            workdir: workdir.filter(|dir| !dir.trim().is_empty()),
        })
    }
}

/// Streaming state for one opencode session's feed (ours or a child's).
#[derive(Default)]
struct SessionFeed {
    /// messageID → is-assistant (user prompt echoes must not render).
    assistant_messages: HashMap<String, bool>,
    /// Parts whose message ROLE isn't known yet, replayed when it lands.
    pending_parts: Vec<Value>,
    parts: HashMap<String, PartState>,
}

impl SessionFeed {
    /// The input of the `shell` call a permission request came from, by its
    /// `source` (`{messageID, id}`). `None` when the call is not known or is
    /// not `shell` itself: a command run from Code Mode names the `execute`
    /// call around it.
    fn shell_input(&self, session: &str, request: &Value) -> Option<&ShellInput> {
        let source = request.get("source")?;
        let message = source.get("messageID").and_then(Value::as_str)?;
        let call = source.get("id").and_then(Value::as_str)?;
        self.parts
            .get(&v2_tool_part_id(session, message, call))?
            .shell
            .as_ref()
    }
}

/// A spawned subagent (a `task` tool call on OUR session).
struct ChildRun {
    /// The parent-feed tool part id its traffic is tagged with.
    parent_tool_use_id: String,
    feed: SessionFeed,
    /// Chip settled (tagged Done sent); late traffic drops.
    done: bool,
}

/// A `task` chip awaiting its child session id.
struct PendingSpawn {
    tool_part_id: String,
    description: String,
}

struct TurnState {
    /// A prompt is in flight (busy expected/observed; idle settles it).
    active: bool,
    /// An idle belongs to this prompt only after its busy/retry transition,
    /// or after we explicitly abort it. A trailing idle from the previous
    /// turn must not settle a just-submitted boundary steer.
    idle_ready: bool,
    idle_confirmations: u8,
    status_poll: Option<tokio::time::Instant>,
    status_backoff: Duration,
    /// Bus events about our session seen since the prompt was posted.
    saw_activity: bool,
    /// Renderable content (text/reasoning/tool) seen this turn.
    saw_content: bool,
    /// Terminal error to fold into Done.
    error: Option<String>,
    /// Provider-retry chip already surfaced this turn.
    retry_reported: bool,
    /// This turn was aborted because the provider retry loop hit the cap.
    aborted_for_retry: bool,
    /// Deadline for the first session-scoped event after the prompt.
    stall_deadline: Option<tokio::time::Instant>,
    /// The prompt POST has not been answered yet. The stall clock waits for
    /// it: a server slow to admit a prompt (a contended database on Windows)
    /// has not yet had the chance to make progress, and the POST is bounded
    /// on its own.
    prompt_in_flight: bool,
    /// Main-session tool calls started and not yet finished.
    open_tools: std::collections::HashSet<String>,
    /// Aborted to deliver a steer immediately: its idle/interrupted frame is
    /// a steer boundary, not the end of the run.
    preempted: bool,
}

/// What a detached turn request reports back. `generation` binds it to the
/// turn that launched it: the synchronous command endpoint (or a slow
/// prompt, or a reply the user took minutes to give) can answer after the
/// event bus has already settled that turn and started a queued successor.
struct TurnUpdate {
    generation: u64,
    signal: TurnSignal,
}

enum TurnSignal {
    /// The server took the prompt: the stall clock starts now.
    PromptAccepted,
    /// The prompt never reached the server's queue.
    PromptFailed(String),
    /// The native command endpoint answered with an error.
    CommandFailed(String),
    /// A permission or question answer could not be delivered: the agent is
    /// blocked on a reply it will never get.
    ReplyFailed(String),
}

/// A canonical leading command or provider-backed skill was selected in the
/// composer. Raw slash text is deliberately excluded: OpenCode's command set
/// is live, project-scoped state and cannot be inferred by static preflight.
fn selected_native_command(prompt: &str, harness: HarnessId) -> bool {
    let delivered = zeron_proto::invocation::harness_prompt(prompt, harness);
    if zeron_proto::invocation::leading_command(&delivered).is_none() {
        return false;
    }
    zeron_proto::invocation::invocation_links(prompt)
        .into_iter()
        .any(|(range, invocation)| {
            let selected_for_harness = match invocation {
                zeron_proto::invocation::Invocation::Command { .. } => true,
                zeron_proto::invocation::Invocation::Skill {
                    command: Some(command),
                    ..
                } => command.harness == harness,
                _ => false,
            };
            selected_for_harness
                && prompt[..range.start]
                    .trim_matches([' ', '\t', '\r', '\n'])
                    .is_empty()
        })
}

impl TurnState {
    /// `prompt_in_flight`: [`post_prompt`] posted a prompt whose acceptance
    /// will be reported (a native command reports only failure).
    fn begin(stall: Option<Duration>, prompt_in_flight: bool) -> Self {
        Self {
            prompt_in_flight,
            active: true,
            idle_ready: false,
            idle_confirmations: 0,
            status_poll: None,
            status_backoff: Duration::from_millis(100),
            saw_activity: false,
            saw_content: false,
            error: None,
            retry_reported: false,
            aborted_for_retry: false,
            stall_deadline: stall.map(|d| tokio::time::Instant::now() + d),
            open_tools: Default::default(),
            preempted: false,
        }
    }

    fn note_activity(&mut self) {
        self.saw_activity = true;
        self.stall_deadline = None;
    }
}

async fn run_session(session: Session) {
    let Session {
        mut server,
        event_tx,
        controls,
        request,
        interrupt_grace,
        kill_grace,
        bus_timeouts,
        known_commands,
        initial_native_command_selected,
        prepared,
    } = session;
    let RunControls {
        realtime: _,
        execution_lease: _execution_lease,
        request_input,
        mut steering,
        interrupt,
        turn: turn_control,
    } = controls;
    let request_input = Arc::new(request_input);
    let directory = (!request.cwd.is_empty()).then(|| request.cwd.clone());
    let dir = directory.as_deref();

    let access = access(&request);
    let bare = request.bare_system_prompt.is_some();
    // Plan mode as of the live prompt: the session holds the plan agent
    // (and keeps it there across runs).
    let mut plan = request.plan;
    let agent = if bare {
        Some(BARE_AGENT)
    } else if plan {
        Some(PLAN_AGENT)
    } else {
        chosen_agent(&request)
    };

    // ---- session create/resume -------------------------------------------
    // A bare run's session, once made: deleted however the run ends, a
    // failed or stopped setup included (OpenCode keeps every session).
    let bare_session: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
    let setup = async {
        // A standby's session is made and its model set already (its
        // config checked first): straight to the prompt.
        if let Some(PreparedSession { session_id, providers }) = prepared {
            *bare_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(session_id.clone());
            // Checked again right before its prompt, as a cold run checks
            // it: the config may have changed while the standby waited.
            no_mcp_server_enabled(&server, dir).await?;
            return Ok((session_id, providers, None));
        }
        if bare {
            no_mcp_server_enabled(&server, dir).await?;
        }
        let mut lost_context = None;
        let session_id = match &request.resume {
            Some(resume) => {
                // Sessions are durable server-side: resume = reuse the id.
                // A lookup that fails for any reason but the session being
                // gone ends the run in plain words and keeps the session for
                // the next message (as Muse's refusal does); the server's own
                // answer goes to the log. Its raw status would mislead: a
                // 401 here is this server's own password, not a sign-in.
                let lookup = server.session_info(resume, dir).await.map_err(|e| {
                    tracing::warn!(
                        target: "zeron_harness::opencode",
                        session = %resume,
                        "session lookup failed (the next message tries again): {e}"
                    );
                    HarnessError::Protocol(RESUME_FAILED.to_owned())
                })?;
                match lookup {
                    SessionLookup::Found(info) => {
                        let id = info
                            .get("id")
                            .and_then(Value::as_str)
                            .unwrap_or(resume)
                            .to_owned();
                        // A session a plan-mode run left on the plan agent
                        // goes back to the default one.
                        let agent = agent.or_else(|| {
                            (info.get("agent").and_then(Value::as_str) == Some(PLAN_AGENT))
                                .then_some(DEFAULT_AGENT)
                        });
                        if let Some(agent) = agent {
                            server
                                .post_json(
                                    &format!("/api/session/{id}/agent"),
                                    dir,
                                    &json!({"agent": agent}),
                                )
                                .await?;
                        }
                        id
                    }
                    // The server no longer has it: starting fresh is visible,
                    // the reply will not know the earlier conversation. The
                    // note says what it means for the reply; the session id
                    // and OpenCode's own answer stay in the log. Any other
                    // lookup failure fails the run above and keeps the
                    // session for the next message.
                    SessionLookup::Gone(answer) => {
                        tracing::warn!(
                            target: "zeron_harness::opencode",
                            session = %resume,
                            "session resume failed (starting fresh): {answer}"
                        );
                        lost_context = Some(LOST_CONTEXT_NOTICE.to_owned());
                        create_session(&server, dir, agent, bare).await?
                    }
                }
            }
            None => create_session(&server, dir, agent, bare).await?,
        };
        if bare {
            *bare_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(session_id.clone());
        }

        // Provider catalog: resolves the model's advertised reasoning
        // variants so the requested effort only rides models that have it.
        let providers = server.provider_catalog(dir).await.unwrap_or_default();

        // The requested model (+ variant) is set on the session once;
        // prompts carry only text and files.
        if let Some((provider, model_id)) = request
            .model
            .as_deref()
            .and_then(|m| m.split_once('/'))
            .map(|(p, m)| (p.to_owned(), m.to_owned()))
        {
            let variant = pick_variant(&providers, &provider, &model_id, request.reasoning);
            server
                .set_model(&session_id, &provider, &model_id, variant.as_deref(), dir)
                .await?;
        }
        Ok::<(String, ProviderCatalog, Option<String>), HarnessError>((
            session_id,
            providers,
            lost_context,
        ))
    };
    let (session_id, providers, lost_context) = tokio::select! {
        res = setup => match res {
            Ok(v) => v,
            Err(e) => {
                let _ = send(&event_tx, AgentEvent::Done {
                    status: DoneStatus::Errored,
                    result: None,
                    error: Some(setup_error(e)),
                    session_id: None,
                }).await;
                forget_bare_session(&server, &bare_session, dir).await;
                server.shutdown(kill_grace).await;
                return;
            }
        },
        _ = interrupt.cancelled() => {
            let _ = send(&event_tx, AgentEvent::Done {
                status: DoneStatus::Interrupted,
                result: None,
                error: None,
                session_id: None,
            }).await;
            forget_bare_session(&server, &bare_session, dir).await;
            server.shutdown(kill_grace).await;
            return;
        }
    };

    let context_windows: HashMap<String, u64> = providers
        .all
        .iter()
        .flatten()
        .flat_map(|provider| {
            provider
                .models
                .iter()
                .flat_map(|models| models.iter())
                .filter_map(|(id, model)| {
                    Some((
                        format!("{}/{}", provider.id.as_deref()?, id),
                        model.limit.context.filter(|n| *n > 0)?,
                    ))
                })
        })
        .collect();
    drop(providers);

    // Said before the session starts, as ACP does: pill shows an error from
    // then as a note, and drops one said later once the turn completes.
    if let Some(message) = lost_context
        && !send(&event_tx, AgentEvent::Error { message }).await
    {
        forget_bare_session(&server, &bare_session, dir).await;
        server.shutdown(kill_grace).await;
        return;
    }
    let mut assistant_message_id = new_message_id();
    if !send(
        &event_tx,
        AgentEvent::SessionStarted {
            harness: HarnessId::Opencode,
            model: request.model.clone().unwrap_or_default(),
            tools: Vec::new(),
            cwd: request.cwd.clone(),
            session_id: session_id.clone(),
            assistant_message_id: assistant_message_id.clone(),
        },
    )
    .await
    {
        forget_bare_session(&server, &bare_session, dir).await;
        server.shutdown(kill_grace).await;
        return;
    }

    // Advertise slash commands (composer popup); a warm cache skips the call.
    let commands = match known_commands {
        // A bare run offers no commands: a slash prompt stays text.
        _ if bare => Vec::new(),
        Some(commands) => commands,
        None => server
            .commands_wire(dir)
            .await
            .map(|v| commands_from_wire(&v))
            .unwrap_or_default(),
    };
    if !commands.is_empty()
        && !send(
            &event_tx,
            AgentEvent::AvailableCommands {
                commands: commands.clone(),
            },
        )
        .await
    {
        forget_bare_session(&server, &bare_session, dir).await;
        server.shutdown(kill_grace).await;
        return;
    }

    // ---- SSE bus ----------------------------------------------------------
    let (bus_tx, mut bus_rx) = mpsc::channel::<BusMsg>(256);
    let bus_handle = tokio::spawn(bus_task(
        server.base.clone(),
        server.auth.clone(),
        bus_tx.clone(),
        bus_timeouts,
    ));

    // ---- first prompt -----------------------------------------------------
    // The bus has no replay: wait for the subscription to be LIVE before
    // prompting, or a fast-failing turn's whole lifecycle can slip into the
    // gap (observed live: busy → error → idle inside ~200ms). Bounded — the
    // stall watchdog still guards a bus that never comes up.
    let connect_wait = tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            match bus_rx.recv().await {
                Some(BusMsg::Connected) | None => return,
                // Nothing else can arrive before Connected; drop defensively.
                Some(_) => {}
            }
        }
    })
    .await;
    if connect_wait.is_err() {
        tracing::debug!(
            target: "zeron_harness::opencode",
            "event bus not connected within 15s; prompting anyway"
        );
    }
    let stall = stall_bound();
    let (updates_tx, mut updates_rx) = mpsc::unbounded_channel::<TurnUpdate>();
    let mut turn_generation = 0_u64;
    // The live prompt's delivery: a stop or interrupt cancels it, so a
    // retry can never post the stopped prompt again.
    let mut delivery = tokio_util::sync::CancellationToken::new();
    let first_post = post_prompt(
        &server,
        &session_id,
        dir,
        &commands,
        &request.prompt,
        initial_native_command_selected,
        turn_generation,
        &updates_tx,
        &delivery,
        &request.attachments,
    )
    .await;
    let awaiting_ack = match first_post {
        Ok(awaiting_ack) => awaiting_ack,
        Err(e) => {
            let _ = send(
                &event_tx,
                AgentEvent::Error {
                    message: e.to_string(),
                },
            )
            .await;
            let _ = send(
                &event_tx,
                AgentEvent::Done {
                    status: DoneStatus::Errored,
                    result: None,
                    error: Some(e.to_string()),
                    session_id: Some(session_id.clone()),
                },
            )
            .await;
            bus_handle.abort();
            forget_bare_session(&server, &bare_session, dir).await;
            server.shutdown(kill_grace).await;
            return;
        }
    };
    let mut turn = TurnState::begin(stall, awaiting_ack);
    let mut server_poll = tokio::time::interval(SERVER_POLL);
    server_poll.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    // Permission and question ids already handled: a reconnect's sweep
    // re-lists requests the live bus may also have delivered.
    let mut seen_requests: std::collections::HashSet<String> = Default::default();

    // ---- main loop --------------------------------------------------------
    let mut main_feed = SessionFeed::default();
    let mut children: HashMap<String, ChildRun> = HashMap::new();
    let mut pending_spawns: VecDeque<PendingSpawn> = VecDeque::new();
    // Child sessions created before their spawn chip was seen (id → title).
    let mut unbound_children: HashMap<String, String> = HashMap::new();
    let mut queued_steers: VecDeque<QueuedSteer> = VecDeque::new();
    let mut steering_open = true;
    let mut interrupt_requested = false;
    // A turn stop (`TurnControl::stop_turn`) in flight: the session is
    // aborted like an interrupt, but the server and session stay up.
    let mut stopping = false;
    // A stop the server never acknowledged: the turn may still be running,
    // so the runtime is torn down and the stop reported only once it is gone.
    let mut stop_teardown = false;
    let mut pending_usage = UsageFeed::default();
    let mut done_sent = false;

    // Post-abort grace: the abort endpoint promised an idle; if it never
    // arrives the run hard-stops. Unlike the stall bound this is NOT
    // disarmed by activity — only idle ends an abort.
    let mut abort_deadline: Option<tokio::time::Instant> = None;

    // Idle settlement, shared by the idle bus events and the post-reconnect
    // status re-sync (a macro so `break`/`continue` act on the caller's
    // loop): emit held usage, then Interrupted / next queued steer /
    // AssistantMessageCompleted + Done.
    macro_rules! settle_idle {
        ($label:lifetime) => {{
            if !turn.active {
                continue $label;
            }
            turn.active = false;
            // What an unfinished answer used is said only for a turn that
            // ended on its own; a finished one's was said as it finished.
            let held = pending_usage.settle();
            if !interrupt_requested && !stopping {
                let mut gone = false;
                for usage in held {
                    if !send(&event_tx, usage).await {
                        gone = true;
                        break;
                    }
                }
                if gone {
                    break $label;
                }
            }
            if interrupt_requested || stopping {
                settle_children(&mut children, &event_tx, DoneStatus::Interrupted).await;
                let _ = send(&event_tx, AgentEvent::Done {
                    status: DoneStatus::Interrupted,
                    result: None,
                    error: None,
                    session_id: Some(session_id.clone()),
                }).await;
                done_sent = true;
                if interrupt_requested {
                    break $label;
                }
                // A stopped turn: the server and session take the next prompt.
                stopping = false;
                abort_deadline = None;
                continue $label;
            }
            if let Some(first) = queued_steers.pop_front() {
                turn_generation = turn_generation.wrapping_add(1);
                let native_command_selected = first.native;
                let config = first.config;
                let mut attachments = first.attachments;
                // Plain-text steers waiting together go out as one prompt,
                // each confirmed by its own Steered boundary; a native
                // command always travels alone, and a changed configuration
                // starts a new prompt (the ones after it were sent with it).
                let mut texts = vec![first.text];
                let mut message_ids = vec![first.message_id];
                while !native_command_selected
                    && queued_steers
                        .front()
                        .is_some_and(|next| !next.native && next.config.is_none())
                {
                    let next = queued_steers.pop_front().expect("front checked");
                    texts.push(next.text);
                    message_ids.push(next.message_id);
                    attachments.extend(next.attachments);
                }
                let mut consumer_gone = false;
                for message_id in message_ids {
                    let (prev, next) = rotate(&mut assistant_message_id);
                    if !send(&event_tx, AgentEvent::Steered {
                        assistant_message_id: Some(prev),
                        next_assistant_message_id: Some(next),
                        message_id,
                    }).await {
                        consumer_gone = true;
                        break;
                    }
                }
                if consumer_gone {
                    break $label;
                }
                let steer = texts.join("\n\n");
                let adopted = match config {
                    Some(next) => adopt_config(&server, &session_id, dir, &next, &mut plan).await,
                    None => Ok(()),
                };
                delivery = tokio_util::sync::CancellationToken::new();
                let sent = match adopted {
                    Ok(()) => post_prompt(
                        &server,
                        &session_id,
                        dir,
                        &commands,
                        &steer,
                        native_command_selected,
                        turn_generation,
                        &updates_tx,
                        &delivery,
                        &attachments,
                    )
                    .await,
                    Err(e) => Err(e),
                };
                match sent {
                    Ok(awaiting_ack) => {
                        turn = TurnState::begin(stall, awaiting_ack);
                        continue $label;
                    }
                    Err(e) => {
                        let _ = send(&event_tx, AgentEvent::Error {
                            message: e.to_string(),
                        }).await;
                        turn.error = Some(e.to_string());
                        turn.aborted_for_retry = true;
                        // Fall through to Done below.
                    }
                }
            }
            let (prev, _next) = rotate(&mut assistant_message_id);
            if !send(&event_tx, AgentEvent::AssistantMessageCompleted {
                assistant_message_id: prev,
            }).await {
                break $label;
            }
            let errored = turn.aborted_for_retry
                || (turn.error.is_some() && !turn.saw_content);
            let _ = send(&event_tx, AgentEvent::Done {
                status: if errored {
                    DoneStatus::Errored
                } else {
                    DoneStatus::Completed
                },
                result: None,
                error: if errored { turn.error.clone() } else { None },
                session_id: Some(session_id.clone()),
            }).await;
            done_sent = true;
            if errored || !steering_open {
                break $label;
            }
            // Keep the mailbox and server alive between successful turns.
            // Closing here races the engine's next queued dispatch: it may
            // accept a prompt into a dying mailbox and replay it out of order.
            continue $label;
        }};
    }

    // Immediate steering: a queued steer aborts the current generation as
    // soon as no tool is running (a running tool is never killed), and the
    // abort's idle promotes the steer — the way Codex `turn/steer` behaves.
    // Only the person's own: a system steer (`non_preemptive`) waits for the
    // turn's natural end, unless a steer of theirs preempts for both.
    macro_rules! maybe_preempt {
        () => {{
            if turn.active
                && !turn.preempted
                && !interrupt_requested
                && !stopping
                && queued_steers.iter().any(|steer| !steer.non_preemptive)
                && turn.open_tools.is_empty()
            {
                turn.preempted = true;
                turn.idle_ready = true;
                let abort = tokio::time::timeout(
                    Duration::from_secs(5),
                    server.abort_session(&session_id, dir),
                )
                .await;
                if !matches!(abort, Ok(Ok(_))) {
                    // Deliver at the natural turn end instead.
                    tracing::warn!(
                        target: "zeron_harness::opencode",
                        "steer preempt abort failed; delivering at turn end"
                    );
                }
            }
        }};
    }

    // The server is gone: it exited (`Some` status), or its bus could not be
    // revived. Settle everything still open — the turn as errored unless it
    // was being interrupted or stopped — and end the run, so the next
    // message starts a fresh server rather than failing against a dead
    // port. Between turns the Done still carries the crash message, never a
    // later transport error.
    macro_rules! settle_lost_server {
        ($label:lifetime, message: $message:expr) => {{
            let message: String = $message;
            if turn.active {
                let _ = send(
                    &event_tx,
                    AgentEvent::Error {
                        message: message.clone(),
                    },
                )
                .await;
            }
            settle_children(&mut children, &event_tx, DoneStatus::Interrupted).await;
            let halted = interrupt_requested || stopping;
            let _ = send(
                &event_tx,
                AgentEvent::Done {
                    status: if halted {
                        DoneStatus::Interrupted
                    } else {
                        DoneStatus::Errored
                    },
                    result: None,
                    error: (!halted).then_some(message),
                    session_id: Some(session_id.clone()),
                },
            )
            .await;
            done_sent = true;
            break $label;
        }};
        ($label:lifetime, $status:expr) => {{
            let message = crate::crash_message("opencode serve", $status, &server.stderr_tail);
            settle_lost_server!($label, message: message)
        }};
    }

    // Route one bus payload through the turn engine and act on the outcome.
    macro_rules! dispatch_bus_event {
        ($label:lifetime, $event:expr) => {{
            let event: Value = $event;
            let outcome = handle_bus_event(BusCtx {
                event: &event,
                session_id: &session_id,
                server: &server,
                dir,
                event_tx: &event_tx,
                request_input: &request_input,
                main_feed: &mut main_feed,
                children: &mut children,
                pending_spawns: &mut pending_spawns,
                unbound_children: &mut unbound_children,
                turn: &mut turn,
                pending_usage: &mut pending_usage,
                context_windows: &context_windows,
                seen_requests: &mut seen_requests,
                generation: turn_generation,
                updates_tx: &updates_tx,
                access,
                bare,
            })
            .await;
            match outcome {
                BusOutcome::Continue => maybe_preempt!(),
                BusOutcome::ConsumerGone => break $label,
                BusOutcome::TurnIdle => settle_idle!($label),
                // Our own steer preempt: a steer boundary.
                BusOutcome::TurnInterrupted
                    if turn.preempted && !interrupt_requested && !stopping =>
                {
                    settle_idle!($label)
                }
                // Our own give-up on a provider that keeps failing: 2.x
                // answers the interrupt with `execution.interrupted`, and
                // the turn ends errored with the reason, not as a stop.
                BusOutcome::TurnInterrupted
                    if turn.aborted_for_retry && !interrupt_requested && !stopping =>
                {
                    settle_idle!($label)
                }
                BusOutcome::TurnInterrupted => {
                    interrupt_requested = true;
                    settle_idle!($label);
                }
            }
        }};
    }

    // After the root is aborted (stop or interrupt), its subagent sessions
    // go too; detached, so the turn settles on the root's own idle.
    macro_rules! abort_children {
        () => {{
            let known: Vec<String> = children
                .keys()
                .chain(unbound_children.keys())
                .cloned()
                .collect();
            let handle = server.handle();
            let dir = directory.clone();
            tokio::spawn(async move {
                handle.abort_children(known, dir.as_deref()).await;
            });
        }};
    }

    'main: loop {
        // The stall watchdog only arms while a turn awaits its first sign of
        // life; a running tool's silence never trips it (events already
        // proved the turn alive and disarmed it). Computed by value each
        // iteration so the future doesn't hold a borrow of `turn`.
        let deadline = abort_deadline.or_else(|| {
            (turn.active && !turn.saw_activity && !turn.prompt_in_flight)
                .then_some(turn.stall_deadline)
                .flatten()
        });
        let stall_sleep = async {
            match deadline {
                Some(deadline) => tokio::time::sleep_until(deadline).await,
                None => std::future::pending().await,
            }
        };

        tokio::select! {
            biased;

            _ = event_tx.closed() => break 'main,

            // End the turn, not the server: abort the session's generation
            // and keep both up for the next prompt. Steers still waiting for
            // this turn's end go with it.
            _ = turn_control.stop_requested(), if !interrupt_requested => {
                queued_steers.clear();
                if turn.active && !stopping {
                    stopping = true;
                    delivery.cancel();
                    turn.idle_ready = true;
                    let abort = tokio::time::timeout(
                        STOP_ABORT_TIMEOUT,
                        server.abort_session(&session_id, dir),
                    )
                    .await;
                    if matches!(abort, Ok(Ok(_))) {
                        abort_deadline = Some(tokio::time::Instant::now() + interrupt_grace);
                        abort_children!();
                    } else {
                        // The turn may still be running: this session must
                        // never take a prompt on top of it.
                        tracing::warn!(
                            target: "zeron_harness::opencode",
                            "turn stop abort failed; tearing the runtime down"
                        );
                        stop_teardown = true;
                        break 'main;
                    }
                } else if !turn.active {
                    // Between turns: nothing to abort. Settle the stop so the
                    // host sees the turn over.
                    let _ = send(&event_tx, AgentEvent::Done {
                        status: DoneStatus::Interrupted,
                        result: None,
                        error: None,
                        session_id: Some(session_id.clone()),
                    }).await;
                    done_sent = true;
                }
            }

            _ = interrupt.cancelled(), if !interrupt_requested => {
                interrupt_requested = true;
                delivery.cancel();
                if turn.active {
                    turn.idle_ready = true;
                    let abort = tokio::time::timeout(
                        STOP_ABORT_TIMEOUT,
                        server.abort_session(&session_id, dir),
                    )
                    .await;
                    if !matches!(abort, Ok(Ok(_))) {
                        // The abort endpoint failing means the server itself
                        // is wedged: settle now and tear down hard.
                        settle_children(&mut children, &event_tx, DoneStatus::Interrupted).await;
                        let _ = send(&event_tx, AgentEvent::Done {
                            status: DoneStatus::Interrupted,
                            result: None,
                            error: None,
                            session_id: Some(session_id.clone()),
                        }).await;
                        done_sent = true;
                        break 'main;
                    }
                    // Abort emits session.status{idle} (with or without a
                    // live runner) — the settle path below finishes up. The
                    // grace guards a server that never delivers it.
                    abort_deadline = Some(tokio::time::Instant::now() + interrupt_grace);
                    abort_children!();
                } else {
                    let _ = send(&event_tx, AgentEvent::Done {
                        status: DoneStatus::Interrupted,
                        result: None,
                        error: None,
                        session_id: Some(session_id.clone()),
                    }).await;
                    done_sent = true;
                    break 'main;
                }
            }

            update = updates_rx.recv() => {
                let Some(update) = update else { continue 'main; };
                if update.generation != turn_generation || !turn.active || interrupt_requested || stopping {
                    tracing::debug!(
                        target: "zeron_harness::opencode",
                        update_generation = update.generation,
                        active_generation = turn_generation,
                        "ignoring a request outcome from a retired turn"
                    );
                    continue 'main;
                }
                let message = match update.signal {
                    TurnSignal::PromptAccepted => {
                        turn.prompt_in_flight = false;
                        if !turn.saw_activity {
                            turn.stall_deadline = stall.map(|d| tokio::time::Instant::now() + d);
                        }
                        continue 'main;
                    }
                    // Its POST failed, but the bus already shows the turn
                    // running: the server took the prompt after all.
                    TurnSignal::PromptFailed(message) if turn.idle_ready => {
                        tracing::warn!(
                            target: "zeron_harness::opencode",
                            "prompt POST failed but the turn is running: {message}"
                        );
                        turn.prompt_in_flight = false;
                        continue 'main;
                    }
                    TurnSignal::PromptFailed(message) | TurnSignal::CommandFailed(message) => message,
                    TurnSignal::ReplyFailed(message) => {
                        // Whatever waits on the reply would never resume.
                        let _ = tokio::time::timeout(
                            Duration::from_secs(5),
                            server.abort_session(&session_id, dir),
                        )
                        .await;
                        message
                    }
                };
                // A request that failed because the server died reports the
                // crash, not the transport error it caused.
                if let Some(status) = server.exited() {
                    server.stderr_tail.wait_closed().await;
                    settle_lost_server!('main, Some(status));
                }
                settle_children(&mut children, &event_tx, DoneStatus::Interrupted).await;
                let _ = send(
                    &event_tx,
                    AgentEvent::Error {
                        message: message.clone(),
                    },
                )
                .await;
                let _ = send(
                    &event_tx,
                    AgentEvent::Done {
                        status: DoneStatus::Errored,
                        result: None,
                        error: Some(message),
                        session_id: Some(session_id.clone()),
                    },
                )
                .await;
                done_sent = true;
                break 'main;
            }

            steer = steering.recv(), if steering_open => {
                match steer {
                    Some(steer) => {
                        let native_command_selected =
                            selected_native_command(&steer.prompt, HarnessId::Opencode);
                        let prompt = zeron_proto::invocation::harness_prompt(
                            &steer.prompt,
                            HarnessId::Opencode,
                        );
                        if turn.active {
                            queued_steers.push_back(QueuedSteer {
                                text: prompt,
                                native: native_command_selected,
                                attachments: steer.attachments,
                                config: steer.config,
                                non_preemptive: steer.non_preemptive,
                                message_id: steer.message_id,
                            });
                            maybe_preempt!();
                        } else {
                            // A server that died since the last turn reports
                            // its crash, not this prompt's refused connect.
                            if let Some(status) = server.exited() {
                                server.stderr_tail.wait_closed().await;
                                settle_lost_server!('main, Some(status));
                            }
                            turn_generation = turn_generation.wrapping_add(1);
                            // Between turns: the engine routes the next message
                            // of a parked session here — images included.
                            let (prev, next) = rotate(&mut assistant_message_id);
                            let _ = send(&event_tx, AgentEvent::Steered {
                                assistant_message_id: Some(prev),
                                next_assistant_message_id: Some(next),
                                message_id: steer.message_id.clone(),
                            }).await;
                            let adopted = match &steer.config {
                                Some(next) => {
                                    adopt_config(&server, &session_id, dir, next, &mut plan).await
                                }
                                None => Ok(()),
                            };
                            delivery = tokio_util::sync::CancellationToken::new();
                            let sent = match adopted {
                                Ok(()) => post_prompt(
                                    &server,
                                    &session_id,
                                    dir,
                                    &commands,
                                    &prompt,
                                    native_command_selected,
                                    turn_generation,
                                    &updates_tx,
                                    &delivery,
                                    &steer.attachments,
                                )
                                .await,
                                Err(e) => Err(e),
                            };
                            match sent {
                                Ok(awaiting_ack) => turn = TurnState::begin(stall, awaiting_ack),
                                Err(error) => {
                                    let message = error.to_string();
                                    let _ = send(
                                        &event_tx,
                                        AgentEvent::Error {
                                            message: message.clone(),
                                        },
                                    )
                                    .await;
                                    let _ = send(
                                        &event_tx,
                                        AgentEvent::Done {
                                            status: DoneStatus::Errored,
                                            result: None,
                                            error: Some(message),
                                            session_id: Some(session_id.clone()),
                                        },
                                    )
                                    .await;
                                    done_sent = true;
                                    break 'main;
                                }
                            }
                        }
                    }
                    None => {
                        steering_open = false;
                        if !turn.active { break 'main; }
                    },
                }
            }

            _ = stall_sleep => {
                if abort_deadline.is_some() && stopping {
                    // The stop's abort acknowledged nothing within the grace:
                    // the turn may still be running. Tear the runtime down.
                    tracing::warn!(
                        target: "zeron_harness::opencode",
                        "turn stop unacknowledged; tearing the runtime down"
                    );
                    stop_teardown = true;
                    break 'main;
                }
                if abort_deadline.is_some() {
                    // Abort acknowledged nothing within the grace: hard stop.
                    settle_children(&mut children, &event_tx, DoneStatus::Interrupted).await;
                    let _ = send(&event_tx, AgentEvent::Done {
                        status: DoneStatus::Interrupted,
                        result: None,
                        error: None,
                        session_id: Some(session_id.clone()),
                    }).await;
                    done_sent = true;
                    break 'main;
                }
                let message = format!(
                    "opencode made no progress for {}s after the prompt. {STALL_HINT}",
                    stall.unwrap_or(DEFAULT_STALL_BOUND).as_secs()
                );
                let _ = send(&event_tx, AgentEvent::Error { message: message.clone() }).await;
                let _ = tokio::time::timeout(
                    Duration::from_secs(5),
                    server.abort_session(&session_id, dir),
                )
                .await;
                settle_children(&mut children, &event_tx, DoneStatus::Interrupted).await;
                let _ = send(&event_tx, AgentEvent::Done {
                    status: DoneStatus::Errored,
                    result: None,
                    error: Some(message),
                    session_id: Some(session_id.clone()),
                }).await;
                done_sent = true;
                break 'main;
            }

            _ = tokio::time::sleep_until(turn.status_poll.unwrap_or_else(tokio::time::Instant::now)),
                if turn.status_poll.is_some() && turn.active => {
                match tokio::time::timeout(Duration::from_secs(2), server.session_running(&session_id, dir)).await {
                    Ok(Ok(false)) => settle_idle!('main),
                    _ => {
                        turn.status_backoff = (turn.status_backoff * 2).min(Duration::from_secs(2));
                        turn.status_poll = Some(tokio::time::Instant::now() + turn.status_backoff);
                    }
                }
            }

            msg = bus_rx.recv() => {
                let Some(msg) = msg else { break 'main };
                match msg {
                    BusMsg::Connected => {
                        // A RECONNECT may have swallowed frames (no replay).
                        // Requests asked in the gap are re-listed and handled
                        // like live ones (the agent waits on them), then the
                        // turn re-syncs from the server's own status surface
                        // — not running means idle. Can't tell: leave the
                        // turn running; the next disconnect or event decides.
                        if !interrupt_requested && !stopping {
                            let sessions: Vec<String> = std::iter::once(session_id.clone())
                                .chain(children.keys().cloned())
                                .chain(unbound_children.keys().cloned())
                                .collect();
                            let pending = tokio::time::timeout(
                                Duration::from_secs(10),
                                server.pending_requests(&sessions, dir),
                            )
                            .await
                            .unwrap_or_default();
                            for event in pending {
                                dispatch_bus_event!('main, event);
                            }
                        }
                        // A prompt the server has not answered yet may simply
                        // not be queued yet: not running proves nothing.
                        if turn.active
                            && !turn.prompt_in_flight
                            && !server
                                .session_running(&session_id, dir)
                                .await
                                .unwrap_or(true)
                        {
                            settle_idle!('main);
                        }
                    }
                    BusMsg::Disconnected => {
                        let crashed = server.exited();
                        if crashed.is_some() {
                            server.stderr_tail.wait_closed().await;
                        }
                        settle_lost_server!('main, crashed);
                    }
                    BusMsg::Unresponsive(message) => {
                        // A server that died meanwhile reports its crash.
                        if let Some(status) = server.exited() {
                            server.stderr_tail.wait_closed().await;
                            settle_lost_server!('main, Some(status));
                        }
                        tracing::warn!(target: "zeron_harness::opencode", "{message}");
                        // Ending the run tears the server down.
                        settle_lost_server!('main, message: message);
                    }
                    BusMsg::Event(event) => {
                        if interrupt_requested || stopping {
                            // Only the terminal idle/interrupt acknowledgement may
                            // affect an aborted turn; discard late content and usage.
                            let payload = &event;
                            let kind = payload.get("type").and_then(Value::as_str);
                            let ours = payload.pointer("/properties/sessionID").and_then(Value::as_str) == Some(session_id.as_str());
                            let idle = kind == Some("session.idle") || kind == Some("session.interrupted")
                                || (kind == Some("session.status") && payload.pointer("/properties/status/type").and_then(Value::as_str) == Some("idle"));
                            if ours && idle { settle_idle!('main); }
                            continue;
                        }
                        dispatch_bus_event!('main, event);
                    }
                }
            }

            // Last, so frames the server wrote before dying are handled
            // before its crash ends the run.
            _ = server_poll.tick(), if server.child.is_some() => {
                if let Some(status) = server.exited() {
                    server.stderr_tail.wait_closed().await;
                    settle_lost_server!('main, Some(status));
                }
            }
        }
    }

    // A run that ended mid-delivery never posts its prompt again.
    delivery.cancel();
    // OpenCode keeps every session in its database: a bare run's goes.
    forget_bare_session(&server, &bare_session, dir).await;
    if stop_teardown {
        // Close the mailbox before the stop reads settled: the next prompt
        // must start a fresh runtime, never land in this one. The stop is
        // settled before the server is shut down, so the shutdown's grace
        // never counts against the engine's settle for the stop; the stream
        // stays open until the server is gone, so it is always reaped.
        drop(steering);
        bus_handle.abort();
        settle_children(&mut children, &event_tx, DoneStatus::Interrupted).await;
        let _ = send(
            &event_tx,
            AgentEvent::Done {
                status: DoneStatus::Interrupted,
                result: None,
                error: None,
                session_id: Some(session_id.clone()),
            },
        )
        .await;
        server.shutdown(kill_grace).await;
        return;
    }
    if !done_sent {
        // Consumer went away (stream dropped): nothing to report to.
        tracing::debug!(target: "zeron_harness::opencode", "run loop ended without settling");
    }
    bus_handle.abort();
    server.shutdown(kill_grace).await;
}

/// Delete a bare run's session where one was made ([`Server::forget_session`]),
/// once: every way a bare run ends calls this before its server goes.
async fn forget_bare_session(
    server: &Server,
    session: &std::sync::Mutex<Option<String>>,
    dir: Option<&str>,
) {
    let made = session.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
    if let Some(id) = made {
        server.forget_session(&id, dir).await;
    }
}

async fn create_session(
    server: &Server,
    dir: Option<&str>,
    agent: Option<&str>,
    bare: bool,
) -> Result<String, HarnessError> {
    // The run directory rides the BODY (`location.directory`) — the header
    // is ignored on this route (observed live, 2.0.3) — and the answer is
    // wrapped in `{data}`.
    let mut body = match dir {
        Some(dir) => json!({ "location": { "directory": dir } }),
        None => json!({}),
    };
    if let Some(agent) = agent {
        body["agent"] = json!(agent);
    }
    if bare {
        // The session's own rules come last: nothing is allowed.
        body["permissions"] = deny_all();
    }
    let created = server.post_json("/api/session", dir, &body).await?;
    created
        .pointer("/data/id")
        .or_else(|| created.get("id"))
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| HarnessError::Protocol("opencode session create returned no id".into()))
}

/// The usage of a turn's assistant messages, one request each: said once
/// for each message, when it finishes.
#[derive(Default)]
struct UsageFeed {
    /// Messages not finished yet, their latest usage, in the order they came.
    pending: Vec<(String, AgentEvent)>,
    /// Messages whose usage was said.
    said: std::collections::HashSet<String>,
}

/// How many said messages are remembered; past it the oldest turns' are
/// let go of.
const USAGE_SAID_MOST: usize = 4096;

impl UsageFeed {
    /// An update of `message`'s usage: what to say now. A message whose
    /// usage was said says nothing more; another message's update means the
    /// ones still held before it are done.
    fn update(&mut self, message: &str, usage: AgentEvent, finished: bool) -> Vec<AgentEvent> {
        if self.said.contains(message) {
            return Vec::new();
        }
        let (mut out, mine): (Vec<_>, Vec<_>) = std::mem::take(&mut self.pending).into_iter().partition(|(id, _)| id != message);
        self.pending = mine;
        let mut said: Vec<AgentEvent> = out.drain(..).map(|(id, usage)| self.say(id, usage)).collect();
        if finished {
            self.pending.clear();
            said.push(self.say(message.to_owned(), usage));
        } else {
            self.pending = vec![(message.to_owned(), usage)];
        }
        said
    }

    /// The turn settled: every message still held is done.
    fn settle(&mut self) -> Vec<AgentEvent> {
        let held = std::mem::take(&mut self.pending);
        held.into_iter().map(|(id, usage)| self.say(id, usage)).collect()
    }

    fn say(&mut self, message: String, usage: AgentEvent) -> AgentEvent {
        if self.said.len() >= USAGE_SAID_MOST {
            self.said.clear();
        }
        self.said.insert(message);
        usage
    }
}

/// An assistant message's `tokens` as the turn's usage: its uncached
/// input, its output with the reasoning in it (OpenCode counts the
/// reasoning apart from the output), and what the cache served and took.
/// None when it used nothing.
fn opencode_usage_event(tokens: &Value) -> Option<AgentEvent> {
    let n = |value: Option<&Value>| value.and_then(Value::as_u64).unwrap_or(0);
    let input = n(tokens.get("input"));
    let reasoning = n(tokens.get("reasoning"));
    let output = n(tokens.get("output")).saturating_add(reasoning);
    let cache = tokens.get("cache");
    let read = n(cache.and_then(|cache| cache.get("read")));
    let write = n(cache.and_then(|cache| cache.get("write")));
    if input == 0 && output == 0 && read == 0 && write == 0 {
        return None;
    }
    let some = |count: u64| (count > 0).then_some(count);
    Some(AgentEvent::Usage {
        input_tokens: input,
        output_tokens: output,
        cache_read_tokens: some(read),
        cache_write_tokens: some(write),
        reasoning_tokens: some(reasoning),
    })
}

fn context_usage_event(info: &Value, context_windows: &HashMap<String, u64>) -> Option<AgentEvent> {
    let tokens = info.get("tokens")?;
    let counts: Vec<u64> = [
        tokens.get("input"),
        tokens.get("output"),
        tokens.pointer("/cache/read"),
        tokens.pointer("/cache/write"),
    ]
    .into_iter()
    .flatten()
    .filter_map(Value::as_u64)
    .collect();
    let tokens = tokens
        .get("total")
        .and_then(Value::as_u64)
        .filter(|n| *n > 0)
        .or_else(|| {
            (!counts.is_empty()).then(|| counts.into_iter().fold(0u64, u64::saturating_add))
        });
    // New assistant placeholders carry zero counters before the request runs.
    if tokens == Some(0) && info.pointer("/time/completed").is_none() {
        return None;
    }
    let window = info
        .get("providerID")
        .and_then(Value::as_str)
        .zip(info.get("modelID").and_then(Value::as_str))
        .and_then(|(provider, model)| context_windows.get(&format!("{provider}/{model}")).copied());
    (tokens.is_some() || window.is_some()).then_some(AgentEvent::ContextUsage { tokens, window })
}

/// The requested effort as a variant id the model actually advertises.
/// A message waiting for the turn's end.
struct QueuedSteer {
    text: String,
    /// It selects a native command (which always travels alone).
    native: bool,
    attachments: Vec<String>,
    /// The configuration it was sent with, adopted before its prompt.
    config: Option<Box<RunRequest>>,
    /// A steer of the system's ([`crate::SteerMessage::non_preemptive`]):
    /// it never aborts the generation (`maybe_preempt!`).
    non_preemptive: bool,
    /// The user message it carries, named on its `Steered` confirmation.
    message_id: Option<String>,
}

/// The `provider/model` pair and reasoning variant a request runs with.
fn model_selection(
    providers: &ProviderCatalog,
    request: &RunRequest,
) -> (Option<(String, String)>, Option<String>) {
    let model = request
        .model
        .as_deref()
        .and_then(|m| m.split_once('/'))
        .map(|(provider, model)| (provider.to_owned(), model.to_owned()));
    let variant = model.as_ref().and_then(|(provider, model_id)| {
        pick_variant(providers, provider, model_id, request.reasoning)
    });
    (model, variant)
}

/// Adopt `next`'s model, effort and plan mode for the prompts that follow,
/// set on the session before them — leaving plan mode for the agent `next`
/// chose, else the default one. The catalog is fetched again here rather
/// than held for the session's life.
async fn adopt_config(
    server: &Server,
    session_id: &str,
    dir: Option<&str>,
    next: &RunRequest,
    plan: &mut bool,
) -> Result<(), HarnessError> {
    let providers = server.provider_catalog(dir).await.unwrap_or_default();
    let (model, variant) = model_selection(&providers, next);
    if let Some((provider, model_id)) = &model {
        server
            .set_model(session_id, provider, model_id, variant.as_deref(), dir)
            .await?;
    }
    if next.plan != *plan {
        let agent = if next.plan {
            PLAN_AGENT
        } else {
            chosen_agent(next).unwrap_or(DEFAULT_AGENT)
        };
        server
            .post_json(
                &format!("/api/session/{session_id}/agent"),
                dir,
                &json!({ "agent": agent }),
            )
            .await?;
    }
    *plan = next.plan;
    Ok(())
}

/// opencode's read-only planning agent, and the agent it hands back to.
const PLAN_AGENT: &str = "plan";
/// The agent a bare system job runs as, defined in its inline config
/// ([`bare_config`]): the job's system prompt and no permission at all.
const BARE_AGENT: &str = "zeron-system";
const DEFAULT_AGENT: &str = "build";

/// The agent picked in the model's Agent option, if any.
fn chosen_agent(request: &RunRequest) -> Option<&str> {
    request
        .model_options
        .get("agent")
        .and_then(Value::as_str)
        .filter(|a| !a.is_empty())
}

fn pick_variant(
    providers: &ProviderCatalog,
    provider_id: &str,
    model_id: &str,
    reasoning: Option<ReasoningLevel>,
) -> Option<String> {
    let candidates = variant_candidates(reasoning);
    if candidates.is_empty() {
        return None;
    }
    let variants = providers
        .all
        .as_ref()?
        .iter()
        .find(|p| p.id.as_deref() == Some(provider_id))?
        .models
        .as_ref()?
        .get(model_id)?
        .variants
        .as_ref()?;
    candidates
        .into_iter()
        .find(|c| variants.contains_key(*c))
        .map(str::to_owned)
}

/// Prompt body: plain text plus `{uri, name}` file attachments. Model and
/// variant do NOT ride here — they were set on the session at run start
/// (`POST /api/session/{id}/model`).
fn prompt_body_v2(prompt: &str, attachments: &[String], message_id: Option<&str>) -> Value {
    let files: Vec<Value> = attachments
        .iter()
        .map(|path| json!({ "uri": file_url(path), "name": attachment_name(path) }))
        .collect();
    let mut body = json!({ "text": prompt, "files": files });
    if let Some(id) = message_id {
        body["id"] = json!(id);
    }
    body
}

fn attachment_name(path: &str) -> String {
    std::path::Path::new(path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// `path` as the `file:` URL Node's `fileURLToPath` (how the server reads an
/// attachment) maps back to the same path. Every byte outside the unreserved
/// set is percent-encoded, so `#`, `?`, `%` and spaces survive; a Windows
/// drive path becomes `file:///C:/…`, a UNC path `file://server/share/…`
/// (its server is the URL's host), and verbatim `\\?\` prefixes are dropped.
fn file_url(path: &str) -> String {
    let unc = path.strip_prefix(r"\\?\UNC\").or_else(|| {
        path.strip_prefix(r"\\")
            .filter(|rest| !rest.starts_with(r"?\"))
    });
    if let Some(unc) = unc {
        let unc = unc.replace('\\', "/");
        let (host, share) = unc.split_once('/').unwrap_or((&unc, ""));
        return format!("file://{host}/{}", percent_encode_path(share));
    }
    let path = path.strip_prefix(r"\\?\").unwrap_or(path);
    let bytes = path.as_bytes();
    if bytes.len() >= 2
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes.get(2), None | Some(b'\\' | b'/'))
    {
        let rest = path[2..].replace('\\', "/");
        return format!("file:///{}:{}", &path[..1], percent_encode_path(&rest));
    }
    let root = if path.starts_with('/') { "" } else { "/" };
    format!("file://{root}{}", percent_encode_path(path))
}

fn command_body_v2(
    version: Option<&ServerVersion>,
    name: &str,
    text: &str,
    attachments: &[String],
) -> Value {
    // A server whose version is not known is taken as the newest.
    if version.is_none_or(|v| v.at_least((2, 0, 4))) {
        let mut body = json!({"name": name, "text": text});
        if !attachments.is_empty() {
            body["files"] = prompt_body_v2(text, attachments, None)["files"].clone();
        }
        body
    } else {
        json!({"command": name, "text": text})
    }
}

/// Send a turn: a leading `/command` known to the agent routes through the
/// command endpoint (the desktop parity — the server does NOT parse slash
/// text out of an ordinary prompt); everything else is a prompt.
/// Both are fire-and-forget for the loop: the command endpoint is
/// synchronous on the wire, so it rides a detached task and the bus
/// delivers the actual turn.
///
/// `Ok(true)`: a prompt whose acceptance (or failure) `updates` will carry;
/// `Ok(false)`: a native command, which reports only failure. Cancelling
/// `delivery` (the turn was stopped) ends a prompt's delivery: it is never
/// posted again, and nothing is reported.
#[allow(clippy::too_many_arguments)]
async fn post_prompt(
    server: &Server,
    session_id: &str,
    dir: Option<&str>,
    commands: &[SlashCommand],
    prompt: &str,
    native_command_selected: bool,
    turn_generation: u64,
    updates: &mpsc::UnboundedSender<TurnUpdate>,
    delivery: &tokio_util::sync::CancellationToken,
    attachments: &[String],
) -> Result<bool, HarnessError> {
    if let Some((name, arguments)) =
        native_command_request(prompt, commands, native_command_selected)?
    {
        if !attachments.is_empty() {
            return Err(HarnessError::Protocol(
                "OpenCode commands cannot include attachments; send them in a separate prompt"
                    .into(),
            ));
        }
        let path = format!("/api/session/{session_id}/command");
        let cmd_body = command_body_v2(server.version().await, name, arguments, attachments);
        let server = server.handle();
        let dir_owned = dir.map(str::to_owned);
        let path_owned = path.clone();
        let updates = updates.clone();
        tokio::spawn(async move {
            // The command endpoint blocks for the whole turn; the bus
            // carries the real events, so this response is ignored —
            // but it must not be cut off mid-turn by CALL_TIMEOUT.
            let mut req = server
                .request(reqwest::Method::POST, &path_owned)
                .json(&cmd_body);
            req = server.scoped(req, dir_owned.as_deref());
            let failure = match req.send().await {
                Ok(response) if response.status().is_success() => None,
                Ok(response) => {
                    let status = response.status();
                    let body = response.text().await.unwrap_or_default();
                    Some(post_error_message(&path_owned, status, &body))
                }
                Err(error) => Some(format!("opencode POST {path_owned}: {error}")),
            };
            if let Some(message) = failure {
                let _ = updates.send(TurnUpdate {
                    generation: turn_generation,
                    signal: TurnSignal::CommandFailed(message),
                });
            }
        });
        return Ok(false);
    }
    let message_id = prompt_message_id();
    let path = format!("/api/session/{session_id}/prompt");
    // Only a file that is there goes as one (a staged copy swept since, say,
    // rides as its path in the text alone): OpenCode fails a prompt whose
    // file it cannot read.
    let present: Vec<String> = attachments.iter().filter(|path| std::path::Path::new(path.as_str()).is_file()).cloned().collect();
    let body = prompt_body_v2(prompt, &present, Some(&message_id));
    let server = server.handle();
    let session_id = session_id.to_owned();
    let updates = updates.clone();
    let dir = dir.map(str::to_owned);
    let delivery = delivery.clone();
    // The bus owns turn completion. A stalled HTTP acknowledgement must not
    // prevent cancellation or event consumption; each POST is bounded.
    tokio::spawn(async move {
        let delivered = deliver_prompt(
            &server,
            &path,
            &body,
            &session_id,
            &message_id,
            dir.as_deref(),
            &delivery,
        )
        .await;
        if delivery.is_cancelled() {
            return;
        }
        let signal = match delivered {
            Ok(()) => TurnSignal::PromptAccepted,
            Err(message) => TurnSignal::PromptFailed(message),
        };
        let _ = updates.send(TurnUpdate {
            generation: turn_generation,
            signal,
        });
    });
    Ok(true)
}

/// POST a prompt until the server has it. A 4xx is a definitive rejection.
/// A timeout, a dropped connection or a 5xx is ambiguous — the server may
/// have queued the prompt and only the answer was lost — so before posting
/// again (and before giving up) the session is checked for it: running, or
/// holding the message under the id we minted, and only a prompt it does
/// not have is posted again. That check, not the server, is what keeps a
/// repeat from being a duplicate turn: the server does not reject a known id, it
/// answers 200 and updates the stored message in place (verified live,
/// 2.1.2). A stopped turn's prompt (`cancel`) is never posted again.
async fn deliver_prompt(
    server: &Server,
    path: &str,
    body: &Value,
    session_id: &str,
    message_id: &str,
    dir: Option<&str>,
    cancel: &tokio_util::sync::CancellationToken,
) -> Result<(), String> {
    let mut last_error = String::new();
    for attempt in 0..PROMPT_ATTEMPTS {
        if attempt > 0 {
            tokio::select! {
                _ = cancel.cancelled() => return Err("prompt delivery cancelled".into()),
                _ = tokio::time::sleep(PROMPT_RETRY_DELAY * attempt) => {}
            }
            if server.prompt_landed(session_id, message_id, dir).await {
                return Ok(());
            }
            if cancel.is_cancelled() {
                return Err("prompt delivery cancelled".into());
            }
        }
        match server.post_json_raw(path, dir, body).await {
            Ok((status, _)) if status.is_success() => return Ok(()),
            Ok((status, text)) if status.is_client_error() => {
                return Err(post_error_message(path, status, &text));
            }
            Ok((status, text)) => last_error = post_error_message(path, status, &text),
            Err(error) => last_error = error.to_string(),
        }
        tracing::warn!(
            target: "zeron_harness::opencode",
            attempt,
            "prompt POST failed: {last_error}"
        );
    }
    if server.prompt_landed(session_id, message_id, dir).await {
        return Ok(());
    }
    Err(last_error)
}

/// A message id in opencode's own ascending form: `msg_`, 12 hex digits of
/// the millisecond clock ×4096 plus a per-millisecond counter, then 14
/// base62 characters. Sessions order their messages by id, so ours must
/// sort like one the server would mint at the same moment. The prompt
/// carries it (`id`), which makes a lost answer checkable and a retry safe
/// ([`deliver_prompt`]).
fn prompt_message_id() -> String {
    static CLOCK: std::sync::Mutex<(u64, u64)> = std::sync::Mutex::new((0, 0));
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or_default();
    let counter = {
        let mut clock = CLOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if clock.0 != now {
            *clock = (now, 0);
        }
        clock.1 += 1;
        clock.1
    };
    let stamp = now.wrapping_mul(0x1000).wrapping_add(counter) & 0xFFFF_FFFF_FFFF;
    const BASE62: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
    let random: String = uuid::Uuid::new_v4().as_bytes()[..14]
        .iter()
        .map(|b| BASE62[usize::from(*b) % BASE62.len()] as char)
        .collect();
    format!("msg_{stamp:012x}{random}")
}

/// Resolve a delivered leading slash command against the run's live,
/// project-scoped catalog. Canonical composer selections must remain commands:
/// if their discovered entry vanished, reporting that race is safer than
/// silently submitting the decoded slash text as an ordinary model prompt.
/// Raw slash text retains OpenCode's historical prompt fallback.
fn native_command_request<'a>(
    prompt: &'a str,
    commands: &[SlashCommand],
    selected: bool,
) -> Result<Option<(&'a str, &'a str)>, HarnessError> {
    let Some((name, arguments)) = zeron_proto::invocation::leading_command(prompt) else {
        return if selected {
            Err(HarnessError::Protocol(
                "The selected OpenCode command is no longer available in this project".into(),
            ))
        } else {
            Ok(None)
        };
    };
    if commands.iter().any(|command| command.name == name) {
        Ok(Some((name, arguments)))
    } else if selected {
        Err(HarnessError::Protocol(format!(
            "The selected OpenCode command /{name} is no longer available in this project"
        )))
    } else {
        Ok(None)
    }
}

// ---------------------------------------------------------------------------
// Bus event handling
// ---------------------------------------------------------------------------

enum BusOutcome {
    Continue,
    /// Our session's turn reached idle.
    TurnIdle,
    TurnInterrupted,
    ConsumerGone,
}

type RequestInput = Box<
    dyn Fn(Vec<UserInputQuestion>) -> tokio::sync::oneshot::Receiver<Vec<UserInputAnswer>>
        + Send
        + Sync,
>;

struct BusCtx<'a> {
    event: &'a Value,
    session_id: &'a str,
    server: &'a Server,
    dir: Option<&'a str>,
    event_tx: &'a mpsc::Sender<Result<AgentEvent, HarnessError>>,
    request_input: &'a Arc<RequestInput>,
    main_feed: &'a mut SessionFeed,
    children: &'a mut HashMap<String, ChildRun>,
    pending_spawns: &'a mut VecDeque<PendingSpawn>,
    unbound_children: &'a mut HashMap<String, String>,
    turn: &'a mut TurnState,
    pending_usage: &'a mut UsageFeed,
    context_windows: &'a HashMap<String, u64>,
    /// Permission/question ids already handled (a reconnect re-lists them).
    seen_requests: &'a mut std::collections::HashSet<String>,
    /// The live turn, for reply failures.
    generation: u64,
    updates_tx: &'a mpsc::UnboundedSender<TurnUpdate>,
    /// Which permission requests are approved without asking the person.
    access: AccessMode,
    /// A host's bare system job: every permission is refused unasked.
    bare: bool,
}

/// Deliver an answer the agent is blocked on. Each round tries `routes` in
/// order; a timeout, a transport fault
/// or a 5xx retries with backoff. A request every route reports missing
/// (404) is no longer pending — answered elsewhere, or gone with its turn —
/// so that counts as delivered rather than failing the turn.
async fn deliver_reply(
    server: &Server,
    routes: &[(String, Value)],
    dir: Option<&str>,
) -> Result<(), String> {
    let mut last_error = String::new();
    for attempt in 0..REPLY_ATTEMPTS {
        if attempt > 0 {
            tokio::time::sleep(Duration::from_secs(1) * attempt).await;
        }
        let mut missing = 0;
        let mut retryable = false;
        for (path, body) in routes {
            match tokio::time::timeout(REPLY_TIMEOUT, server.post_json_raw(path, dir, body)).await {
                Ok(Ok((status, _))) if status.is_success() => return Ok(()),
                Ok(Ok((status, text))) => {
                    missing += usize::from(status == reqwest::StatusCode::NOT_FOUND);
                    retryable |= !status.is_client_error();
                    last_error = post_error_message(path, status, &text);
                }
                Ok(Err(error)) => {
                    retryable = true;
                    last_error = error.to_string();
                }
                Err(_) => {
                    retryable = true;
                    last_error = format!(
                        "opencode POST {path}: no answer within {}s",
                        REPLY_TIMEOUT.as_secs()
                    );
                }
            }
        }
        if missing == routes.len() {
            return Ok(());
        }
        if !retryable {
            break;
        }
    }
    Err(last_error)
}

/// Wrap an event as subagent-attributed traffic.
fn tag(parent: &str, event: AgentEvent) -> AgentEvent {
    AgentEvent::Subagent {
        parent_tool_use_id: parent.to_owned(),
        event: Box::new(event),
    }
}

async fn settle_children(
    children: &mut HashMap<String, ChildRun>,
    event_tx: &mpsc::Sender<Result<AgentEvent, HarnessError>>,
    status: DoneStatus,
) {
    for child in children.values_mut() {
        if child.done {
            continue;
        }
        child.done = true;
        let _ = event_tx
            .send(Ok(tag(
                &child.parent_tool_use_id,
                AgentEvent::Done {
                    status,
                    result: None,
                    error: None,
                    session_id: None,
                },
            )))
            .await;
    }
}

/// Route one bus payload: a `{type, properties}` payload normalized from an
/// `/api/event` frame ([`normalize_v2_frame`]).
async fn handle_bus_event(ctx: BusCtx<'_>) -> BusOutcome {
    let BusCtx {
        event,
        session_id,
        server,
        dir,
        event_tx,
        request_input,
        main_feed,
        children,
        pending_spawns,
        unbound_children,
        turn,
        pending_usage,
        context_windows,
        seen_requests,
        generation,
        updates_tx,
        access,
        bare,
    } = ctx;
    let payload = event;
    let kind = payload.get("type").and_then(Value::as_str).unwrap_or("");
    if kind.is_empty() {
        return BusOutcome::Continue;
    }
    let props = payload.get("properties").unwrap_or(&Value::Null);
    let event_session = props
        .get("sessionID")
        .and_then(Value::as_str)
        .or_else(|| {
            props
                .get("info")
                .and_then(|i| i.get("sessionID").or_else(|| i.get("id")))
                .and_then(Value::as_str)
        })
        .or_else(|| {
            props
                .get("part")
                .and_then(|p| p.get("sessionID"))
                .and_then(Value::as_str)
        });

    let is_ours = event_session == Some(session_id);
    if is_ours && kind == "session.interrupted" {
        return BusOutcome::TurnInterrupted;
    }
    let status = props
        .get("status")
        .and_then(|s| s.get("type"))
        .and_then(Value::as_str);
    if is_ours && (kind == "session.idle" || (kind == "session.status" && status == Some("idle"))) {
        // OpenCode can emit both idle encodings for one completion. The first
        // may submit a queued prompt before we consume the second. Until that
        // prompt starts (or fails/gets aborted), the second is stale. It must
        // neither complete the prompt nor disarm its startup watchdog.
        if turn.idle_ready || turn.error.is_some() {
            turn.idle_confirmations += 1;
            if turn.idle_confirmations >= 2 {
                return BusOutcome::TurnIdle;
            }
        }
        turn.status_poll = Some(tokio::time::Instant::now() + turn.status_backoff);
        return BusOutcome::Continue;
    }
    if is_ours && turn.active {
        turn.idle_confirmations = 0;
        turn.status_poll = None;
        turn.status_backoff = Duration::from_millis(100);
        turn.note_activity();
    }

    match kind {
        "session.status" if is_ours => {
            let status = props.get("status").unwrap_or(&Value::Null);
            match status.get("type").and_then(Value::as_str) {
                Some("busy") => turn.idle_ready = true,
                Some("retry") => {
                    turn.idle_ready = true;
                    let attempt = status.get("attempt").and_then(Value::as_u64).unwrap_or(0);
                    let message = status
                        .get("message")
                        .and_then(Value::as_str)
                        .unwrap_or("provider error");
                    if attempt >= RETRY_ABORT_ATTEMPT && !turn.aborted_for_retry {
                        turn.aborted_for_retry = true;
                        turn.error = Some(format!(
                            "the provider kept failing after {attempt} attempts: {message}"
                        ));
                        let msg = format!(
                            "Giving up after {attempt} provider retries: {message}. {STALL_HINT}"
                        );
                        if !send(event_tx, AgentEvent::Error { message: msg }).await {
                            return BusOutcome::ConsumerGone;
                        }
                        let _ = tokio::time::timeout(
                            Duration::from_secs(5),
                            server.abort_session(session_id, dir),
                        )
                        .await;
                    } else if attempt >= RETRY_REPORT_ATTEMPT && !turn.retry_reported {
                        turn.retry_reported = true;
                        let msg = format!(
                            "The provider is failing and opencode is retrying (attempt \
                             {attempt}): {message}"
                        );
                        if !send(event_tx, AgentEvent::Error { message: msg }).await {
                            return BusOutcome::ConsumerGone;
                        }
                    }
                }
                _ => {}
            }
            BusOutcome::Continue
        }
        "session.error" | "session.warning" => {
            // Errors are session-scoped but a missing id still concerns us
            // (global provider failures).
            if event_session.is_some() && !is_ours {
                return BusOutcome::Continue;
            }
            let error = props.get("error").unwrap_or(&Value::Null);
            let name = error.get("name").and_then(Value::as_str).unwrap_or("");
            if name == "MessageAbortedError" {
                // The abort echo of an interrupt — not an error chip.
                return BusOutcome::Continue;
            }
            let message = error
                .get("data")
                .and_then(|d| d.get("message"))
                .and_then(Value::as_str)
                .map(str::to_owned)
                .unwrap_or_else(|| {
                    if name.is_empty() {
                        "opencode reported an error".to_owned()
                    } else {
                        name.to_owned()
                    }
                });
            // opencode emits the same failure twice (once bare, once wrapped
            // with an exception-name/stack prefix) — one chip per distinct
            // failure: dedupe when either first line contains the other.
            let first = |m: &str| m.lines().next().unwrap_or(m).trim().to_owned();
            let line = first(&message);
            let duplicate = turn.error.as_deref().is_some_and(|prev| {
                let prev = first(prev);
                !line.is_empty() && (prev.contains(&line) || line.contains(&prev))
            });
            if kind == "session.error" {
                turn.error = Some(message.clone());
            }
            if !duplicate && !send(event_tx, AgentEvent::Error { message }).await {
                return BusOutcome::ConsumerGone;
            }
            BusOutcome::Continue
        }
        "session.created" => {
            let info = props.get("info").unwrap_or(&Value::Null);
            // Only DIRECT children bind; a grandchild's parentID is the
            // child's session and renders inside the child's own doc.
            if info.get("parentID").and_then(Value::as_str) != Some(session_id) {
                return BusOutcome::Continue;
            }
            let Some(child_id) = info.get("id").and_then(Value::as_str) else {
                return BusOutcome::Continue;
            };
            if children.contains_key(child_id) {
                return BusOutcome::Continue;
            }
            let title = info
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if !bind_child(children, pending_spawns, child_id, title) {
                unbound_children.insert(child_id.to_owned(), title.to_owned());
            }
            BusOutcome::Continue
        }
        "message.updated" => {
            let info = props.get("info").unwrap_or(&Value::Null);
            let (Some(session), Some(message), Some(role)) = (
                info.get("sessionID").and_then(Value::as_str),
                info.get("id").and_then(Value::as_str),
                info.get("role").and_then(Value::as_str),
            ) else {
                return BusOutcome::Continue;
            };
            if session == session_id {
                main_feed
                    .assistant_messages
                    .entry(message.to_owned())
                    .or_insert(role == "assistant");
                // Token usage rides each assistant message: said once for
                // each, as it finishes (a 2.x step's end, a 1.x message's
                // completion), else when the next one begins or the turn
                // settles. A message's updates as it streams are not said.
                if role == "assistant"
                    && let Some(tokens) = info.get("tokens")
                {
                    if let Some(usage) = context_usage_event(info, context_windows)
                        && !send(event_tx, usage).await
                    {
                        return BusOutcome::ConsumerGone;
                    }
                    if let Some(usage) = opencode_usage_event(tokens) {
                        let of = info.get("usageOf").and_then(Value::as_str);
                        let finished = of.is_some() || info.pointer("/time/completed").is_some_and(|at| !at.is_null());
                        for usage in pending_usage.update(of.unwrap_or(message), usage, finished) {
                            if !send(event_tx, usage).await {
                                return BusOutcome::ConsumerGone;
                            }
                        }
                    }
                }
                let events = replay_pending(main_feed, message, true, turn);
                return forward(event_tx, events).await;
            }
            if let Some(child) = children.get_mut(session) {
                child
                    .feed
                    .assistant_messages
                    .entry(message.to_owned())
                    .or_insert(role == "assistant");
                // A NEW user message on a settled child is a steer resuming
                // it: un-latch so resumed traffic streams to the same chip.
                if role == "user" && child.done {
                    child.done = false;
                }
                let events = replay_pending(&mut child.feed, message, false, turn);
                let parent = child.parent_tool_use_id.clone();
                let tagged = events.into_iter().map(|ev| tag(&parent, ev)).collect();
                return forward(event_tx, tagged).await;
            }
            BusOutcome::Continue
        }
        "message.part.updated" => {
            let part = props.get("part").unwrap_or(&Value::Null);
            let Some(session) = part.get("sessionID").and_then(Value::as_str) else {
                return BusOutcome::Continue;
            };
            if session == session_id {
                let events = part_snapshot_events(
                    main_feed,
                    part,
                    true,
                    Some((children, pending_spawns, unbound_children)),
                );
                mark_content(turn, &events);
                let mut settle: Vec<AgentEvent> = Vec::new();
                // A completed `task` part settles its child chip.
                if let Some((child_session, failed)) = task_completion(part) {
                    let by_meta = children
                        .get_mut(&child_session)
                        .map(|c| (child_session.clone(), c));
                    let target = match by_meta {
                        Some(v) => Some(v),
                        None => {
                            // No metadata binding: settle whichever child
                            // streams to this part's chip.
                            let part_id = part.get("id").and_then(Value::as_str).unwrap_or("");
                            children
                                .iter_mut()
                                .find(|(_, c)| c.parent_tool_use_id == part_id)
                                .map(|(id, c)| (id.clone(), c))
                        }
                    };
                    if let Some((_, child)) = target
                        && !child.done
                    {
                        child.done = true;
                        settle.push(tag(
                            &child.parent_tool_use_id,
                            AgentEvent::Done {
                                status: if failed {
                                    DoneStatus::Errored
                                } else {
                                    DoneStatus::Completed
                                },
                                result: None,
                                error: None,
                                session_id: None,
                            },
                        ));
                    }
                }
                let mut all = events;
                all.extend(settle);
                return forward(event_tx, all).await;
            }
            if let Some(child) = children.get_mut(session) {
                if child.done {
                    return BusOutcome::Continue;
                }
                let events = part_snapshot_events(&mut child.feed, part, false, None);
                let parent = child.parent_tool_use_id.clone();
                let tagged = events.into_iter().map(|ev| tag(&parent, ev)).collect();
                return forward(event_tx, tagged).await;
            }
            BusOutcome::Continue
        }
        "message.part.delta" => {
            let (Some(session), Some(part_id), Some(delta)) = (
                props.get("sessionID").and_then(Value::as_str),
                props.get("partID").and_then(Value::as_str),
                props.get("delta").and_then(Value::as_str),
            ) else {
                return BusOutcome::Continue;
            };
            if props.get("field").and_then(Value::as_str) != Some("text") {
                return BusOutcome::Continue;
            }
            if session == session_id {
                let events = part_delta_events(main_feed, props, part_id, delta);
                mark_content(turn, &events);
                return forward(event_tx, events).await;
            }
            if let Some(child) = children.get_mut(session) {
                if child.done {
                    return BusOutcome::Continue;
                }
                let events = part_delta_events(&mut child.feed, props, part_id, delta);
                let parent = child.parent_tool_use_id.clone();
                let tagged = events.into_iter().map(|ev| tag(&parent, ev)).collect();
                return forward(event_tx, tagged).await;
            }
            BusOutcome::Continue
        }
        "permission.asked" => {
            // A global bus includes unrelated sessions. Never answer their
            // requests, or a malformed request without an explicit owner.
            let Some(session) = event_session.filter(|session| {
                *session == session_id
                    || children.get(*session).is_some_and(|child| !child.done)
                    || unbound_children.contains_key(*session)
            }) else {
                return BusOutcome::Continue;
            };
            let Some(id) = props.get("id").and_then(Value::as_str) else {
                return BusOutcome::Continue;
            };
            if !seen_requests.insert(id.to_owned()) {
                return BusOutcome::Continue;
            }
            // The reply rides the session's permission route (the key changed
            // from reply to decision in 2.0.4).
            let reply_path = format!("/api/session/{session}/permission/{id}/reply");
            // A server whose version is not known is taken as the newest.
            let reply_key = if server
                .version()
                .await
                .is_none_or(|v| v.at_least((2, 0, 4)))
            {
                "decision"
            } else {
                "reply"
            };
            let server = server.handle();
            let dir_owned = dir.map(str::to_owned);
            let updates_tx = updates_tx.clone();
            // Full access approves each owned request, as every run did
            // before modes; what a restricted mode does not cover is put to
            // the person, and only a yes approves. Never "always": that
            // would write a durable permission rule. Genuine agent questions
            // use the separate question.asked path.
            let permission = props
                .get("action")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let action = if is_edit_permission(permission) {
                crate::approval::Action::Edit
            } else {
                crate::approval::Action::Other
            };
            // `Some(None)`: refused unasked, as everything is in a bare run.
            let ask =
                (bare || !crate::approval::allowed_without_asking(access, action)).then(|| {
                    (!bare).then(|| {
                        let feed = if session == session_id {
                            Some(&*main_feed)
                        } else {
                            children.get(session).map(|child| &child.feed)
                        };
                        let shell = feed.and_then(|feed| feed.shell_input(session, props));
                        let question = permission_question(props, dir, shell);
                        (question.clone(), (request_input)(vec![question]))
                    })
                });
            tokio::spawn(async move {
                let reply = match ask {
                    None => "once",
                    Some(None) => "reject",
                    Some(Some((question, answers))) => {
                        let answers = answers.await.unwrap_or_default();
                        if crate::approval::approved(&question, &answers) {
                            "once"
                        } else {
                            "reject"
                        }
                    }
                };
                let routes = [(reply_path, json!({ reply_key: reply }))];
                if let Err(error) = deliver_reply(&server, &routes, dir_owned.as_deref()).await {
                    let _ = updates_tx.send(TurnUpdate {
                        generation,
                        signal: TurnSignal::ReplyFailed(format!(
                            "Could not {} an opencode permission request, so the \
                             agent cannot continue: {error}",
                            if reply == "once" { "approve" } else { "refuse" }
                        )),
                    });
                }
            });
            BusOutcome::Continue
        }
        "question.asked" => {
            // A global bus includes unrelated sessions. Never answer their
            // requests, or a malformed request without an explicit owner.
            let Some(session) = event_session.filter(|session| {
                *session == session_id
                    || children.get(*session).is_some_and(|child| !child.done)
                    || unbound_children.contains_key(*session)
            }) else {
                return BusOutcome::Continue;
            };
            let session = session.to_owned();
            let Some(id) = props.get("id").and_then(Value::as_str) else {
                return BusOutcome::Continue;
            };
            // Panel ids are minted per question, like Claude and Codex; the
            // paired key is what a 2.x form reply addresses.
            let pairs = map_questions(props);
            if pairs.is_empty() || !seen_requests.insert(id.to_owned()) {
                return BusOutcome::Continue;
            }
            // The `question` tool (2.0.24+) is a session form; its answers
            // ride the session's form route, keyed by field.
            // The engine's input bridge is the SOLE emitter of
            // `InputRequested`/`InputResolved`: it mints the request id,
            // parks the resolver for `respond_input`, and surfaces both
            // events. Emitting our own copy here (keyed by opencode's id)
            // folded a SECOND, unanswerable input part into the doc whose id
            // no resolver knew — the QuestionPanel answered that twin and the
            // run never resumed (the same fix Claude and Codex got).
            let rx = (request_input)(pairs.iter().map(|(_, question)| question.clone()).collect());
            let server = server.handle();
            let dir_owned = dir.map(str::to_owned);
            let request_id = id.to_owned();
            let updates_tx = updates_tx.clone();
            tokio::spawn(async move {
                let answer = match rx.await {
                    Ok(answers) => Some((
                        format!("/api/session/{session}/form/{request_id}/reply"),
                        form_answer_body(&pairs, &answers),
                    )),
                    // A dropped resolver means the run — and with it this
                    // OpenCode child — is already going away. Pending forms
                    // are instance state and die with it, so there is nothing
                    // left to cancel.
                    Err(_) => None,
                };
                if let Some(route) = answer
                    && let Err(error) = deliver_reply(&server, &[route], dir_owned.as_deref()).await
                {
                    let _ = updates_tx.send(TurnUpdate {
                        generation,
                        signal: TurnSignal::ReplyFailed(format!(
                            "Could not deliver the answer to opencode, so the agent \
                             cannot continue: {error}"
                        )),
                    });
                }
            });
            BusOutcome::Continue
        }
        _ => BusOutcome::Continue,
    }
}

async fn forward(
    event_tx: &mpsc::Sender<Result<AgentEvent, HarnessError>>,
    events: Vec<AgentEvent>,
) -> BusOutcome {
    for ev in events {
        if event_tx.send(Ok(ev)).await.is_err() {
            return BusOutcome::ConsumerGone;
        }
    }
    BusOutcome::Continue
}

fn mark_content(turn: &mut TurnState, events: &[AgentEvent]) {
    for ev in events {
        match ev {
            AgentEvent::ToolCall { id, .. } => {
                turn.open_tools.insert(id.clone());
            }
            AgentEvent::ToolResult { id, .. } => {
                turn.open_tools.remove(id);
            }
            _ => {}
        }
    }
    if turn.active
        && events.iter().any(|ev| {
            matches!(
                ev,
                AgentEvent::TextDelta { .. }
                    | AgentEvent::ReasoningDelta { .. }
                    | AgentEvent::ToolCall { .. }
            )
        })
    {
        turn.saw_content = true;
    }
}

/// A completed/errored `task` part → (child session id, failed).
fn task_completion(part: &Value) -> Option<(String, bool)> {
    if part.get("type").and_then(Value::as_str) != Some("tool")
        || !matches!(
            part.get("tool").and_then(Value::as_str),
            Some("task" | "subagent")
        )
    {
        return None;
    }
    let state = part.get("state")?;
    let status = state.get("status").and_then(Value::as_str)?;
    if !matches!(status, "completed" | "error") {
        return None;
    }
    let child = state
        .get("metadata")
        .and_then(|m| m.get("sessionId").or_else(|| m.get("sessionID")))
        .and_then(Value::as_str)
        .unwrap_or_default();
    Some((child.to_owned(), status == "error"))
}

/// Bind a fresh child session to a spawn chip: description match against the
/// child title (`"{description} (@{agent} subagent)"`), else FIFO.
fn bind_child(
    children: &mut HashMap<String, ChildRun>,
    pending: &mut VecDeque<PendingSpawn>,
    child_id: &str,
    title: &str,
) -> bool {
    let ix = pending
        .iter()
        .position(|p| !p.description.is_empty() && title.starts_with(&p.description))
        .or(if pending.is_empty() { None } else { Some(0) });
    match ix.and_then(|i| pending.remove(i)) {
        Some(p) => {
            children.insert(
                child_id.to_owned(),
                ChildRun {
                    parent_tool_use_id: p.tool_part_id,
                    feed: SessionFeed::default(),
                    done: false,
                },
            );
            true
        }
        None => false,
    }
}

/// Replay parts that raced ahead of their message's role fact.
fn replay_pending(
    feed: &mut SessionFeed,
    message: &str,
    is_main: bool,
    turn: &mut TurnState,
) -> Vec<AgentEvent> {
    let held: Vec<Value> = std::mem::take(&mut feed.pending_parts)
        .into_iter()
        .filter(|part| part.get("messageID").and_then(Value::as_str) == Some(message))
        .collect();
    let events: Vec<AgentEvent> = held
        .iter()
        .flat_map(|part| part_snapshot_events(feed, part, is_main, None))
        .collect();
    if is_main {
        mark_content(turn, &events);
    }
    events
}

/// Spawn-registration context for the MAIN feed (`task` parts register
/// pending chips; child feeds pass `None` — no recursive viz).
type SpawnCtx<'a> = (
    &'a mut HashMap<String, ChildRun>,
    &'a mut VecDeque<PendingSpawn>,
    &'a mut HashMap<String, String>,
);

/// A part snapshot: emit whatever text extends what already streamed, open /
/// resolve tool chips. Snapshots and deltas interleave — `emitted` (bytes of
/// part text already sent) is the dedup line between them.
fn part_snapshot_events(
    feed: &mut SessionFeed,
    part: &Value,
    is_main: bool,
    spawn_ctx: Option<SpawnCtx<'_>>,
) -> Vec<AgentEvent> {
    let Some(part_id) = part.get("id").and_then(Value::as_str) else {
        return Vec::new();
    };
    let message_id = part
        .get("messageID")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let kind = part.get("type").and_then(Value::as_str).unwrap_or_default();
    match kind {
        "text" | "reasoning" => {
            if kind == "text" && !feed.assistant_messages.contains_key(message_id) {
                // Role unknown: hold the part instead of guessing (dedup by
                // part id — snapshots re-deliver).
                if !feed
                    .pending_parts
                    .iter()
                    .any(|p| p.get("id").and_then(Value::as_str) == Some(part_id))
                {
                    feed.pending_parts.push(part.clone());
                }
                return Vec::new();
            }
            if kind == "text" && feed.assistant_messages.get(message_id) == Some(&false) {
                // A user-role text part. On the MAIN feed it is our own
                // prompt echo (the engine already wrote the user entry);
                // on a child feed it is the message INTO the child — its
                // spawn prompt or a steer, rendered as a user entry.
                if is_main {
                    return Vec::new();
                }
                let text = part.get("text").and_then(Value::as_str).unwrap_or_default();
                if text.trim().is_empty() {
                    return Vec::new();
                }
                let entry = feed
                    .parts
                    .entry(part_id.to_owned())
                    .or_insert_with(|| PartState {
                        kind: kind.to_owned(),
                        ..PartState::default()
                    });
                if entry.emitted > 0 {
                    return Vec::new();
                }
                entry.emitted = text.len();
                return vec![AgentEvent::UserMessage {
                    text: text.to_owned(),
                }];
            }
            if feed.assistant_messages.get(message_id) != Some(&true) {
                // Reasoning ahead of its message.updated: hold it too.
                if kind == "reasoning"
                    && !feed
                        .pending_parts
                        .iter()
                        .any(|p| p.get("id").and_then(Value::as_str) == Some(part_id))
                {
                    feed.pending_parts.push(part.clone());
                }
                return Vec::new();
            }
            let text = part.get("text").and_then(Value::as_str).unwrap_or_default();
            let entry = feed
                .parts
                .entry(part_id.to_owned())
                .or_insert_with(|| PartState {
                    kind: kind.to_owned(),
                    ..PartState::default()
                });
            let Some(suffix) = text
                .get(entry.emitted..)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
            else {
                // Shorter (or mid-char) snapshot: a rewrite this decoder
                // doesn't model — drop it rather than duplicate text.
                return Vec::new();
            };
            entry.emitted = text.len();
            vec![if entry.kind == "reasoning" {
                AgentEvent::ReasoningDelta { text: suffix }
            } else {
                AgentEvent::TextDelta { text: suffix }
            }]
        }
        "tool" => {
            let tool = part.get("tool").and_then(Value::as_str).unwrap_or_default();
            let status = part
                .get("state")
                .and_then(|s| s.get("status"))
                .and_then(Value::as_str)
                .unwrap_or_default();
            let input = part
                .get("state")
                .and_then(|s| s.get("input"))
                .cloned()
                .unwrap_or(Value::Null);
            // The task chip's stable id is the PART id (the completion and
            // the child settle key on it); ordinary tools key on callID.
            let call_id = if matches!(tool, "task" | "subagent") && is_main {
                part_id.to_owned()
            } else {
                part.get("callID")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(part_id)
                    .to_owned()
            };
            let entry = feed
                .parts
                .entry(part_id.to_owned())
                .or_insert_with(|| PartState {
                    kind: "tool".to_owned(),
                    ..PartState::default()
                });
            let mut events = Vec::new();
            let has_input = input.as_object().is_some_and(|o| !o.is_empty());
            if matches!(status, "completed" | "error") {
                entry.shell = None;
            } else if has_input && matches!(tool, "shell" | "bash") {
                entry.shell = ShellInput::parse(&input);
            }
            // `running` means the input is final — including a tool that takes
            // no arguments, which must count as open so a steer never aborts
            // it (preemption waits for open tools).
            if !entry.tool_started
                && (has_input || matches!(status, "running" | "completed" | "error"))
            {
                entry.tool_started = true;
                events.push(AgentEvent::ToolCall {
                    id: call_id.clone(),
                    call: oc_tool_call(tool, &input),
                });
                // A task spawn on the MAIN feed registers a pending chip so
                // the child's session.created (or its metadata) can bind.
                if matches!(tool, "task" | "subagent")
                    && is_main
                    && let Some((children, pending, unbound)) = spawn_ctx
                {
                    register_spawn(children, pending, unbound, part, part_id, &input);
                }
            }
            // A Code Mode script's own tool calls, under its call, as they
            // come: each step said once however often the part is resent,
            // and before the script's own result.
            if tool == "execute" && entry.tool_started {
                events.extend(execute_steps(part, &call_id, &mut entry.steps));
            }
            if entry.tool_started && !entry.tool_done && matches!(status, "completed" | "error") {
                entry.tool_done = true;
                let output = part
                    .get("state")
                    .and_then(|s| {
                        s.get("output")
                            .or_else(|| s.get("error"))
                            .and_then(Value::as_str)
                    })
                    .filter(|t| !t.is_empty())
                    .map(|t| cap_text(t, OUTPUT_CAP));
                events.push(AgentEvent::ToolResult {
                    id: call_id,
                    is_error: status == "error",
                    output,
                    diff: None,
                    preview_paths: Vec::new(),
                    image_payloads: Vec::new(),
                    exit_code: None,
                });
            }
            events
        }
        // step-start / step-finish / snapshot / patch bookkeeping: not
        // transcript.
        _ => Vec::new(),
    }
}

/// The steps of a Code Mode `execute` part not said yet: its
/// `state.metadata.metadata.toolCalls` (else `state.metadata.toolCalls`),
/// each `{ tool, status, input, output?, error?, durationMs? }`, said under
/// the script's call `parent` as its subagent's traffic
/// ([`AgentEvent::Subagent`]), the step's id `<parent>:<index>`. A step's
/// call is said once, and its result once it has ended; `said` keeps what
/// was (the part is resent whole as it runs).
fn execute_steps(part: &Value, parent: &str, said: &mut Vec<(bool, bool)>) -> Vec<AgentEvent> {
    let metadata = part.get("state").and_then(|state| state.get("metadata"));
    let Some(calls) = metadata
        .and_then(|m| m.get("metadata"))
        .and_then(|m| m.get("toolCalls"))
        .and_then(Value::as_array)
        .or_else(|| metadata.and_then(|m| m.get("toolCalls")).and_then(Value::as_array))
    else {
        return Vec::new();
    };
    let mut events = Vec::new();
    for (index, step) in calls.iter().enumerate() {
        if said.len() <= index {
            said.push((false, false));
        }
        let tool = step.get("tool").and_then(Value::as_str).unwrap_or_default();
        if tool.is_empty() {
            continue;
        }
        let id = format!("{parent}:{index}");
        let status = step.get("status").and_then(Value::as_str).unwrap_or_default();
        let error = step
            .get("error")
            .filter(|e| !e.is_null())
            .map(|e| e.as_str().map(str::to_owned).unwrap_or_else(|| e.to_string()))
            .filter(|e| !e.is_empty());
        let failed = matches!(status, "error" | "failed" | "errored") || error.is_some();
        let ended = failed || matches!(status, "completed" | "done" | "success" | "succeeded");
        let (called, answered) = &mut said[index];
        if !*called {
            *called = true;
            // OpenCode 2.6 says a step's arguments as `args` (CM-3 live);
            // `input` where a version says that.
            let given = |key: &str| step.get(key).filter(|given| !given.is_null());
            let input = given("input").or_else(|| given("args")).cloned().unwrap_or(Value::Null);
            events.push(tag(
                parent,
                AgentEvent::ToolCall {
                    id: id.clone(),
                    call: oc_tool_call(tool, &input),
                },
            ));
        }
        if ended && !*answered {
            *answered = true;
            let said_back = if failed {
                error
            } else {
                step.get("output")
                    .filter(|o| !o.is_null())
                    .map(|o| o.as_str().map(str::to_owned).unwrap_or_else(|| o.to_string()))
            };
            let output = said_back.filter(|t| !t.is_empty()).map(|t| cap_text(&t, OUTPUT_CAP));
            events.push(tag(
                parent,
                AgentEvent::ToolResult {
                    id,
                    is_error: failed,
                    output,
                    diff: None,
                    preview_paths: Vec::new(),
                    image_payloads: Vec::new(),
                    exit_code: None,
                },
            ));
        }
    }
    events
}

/// Register a `task` spawn chip and bind it eagerly when the tool's own
/// metadata already names the child session (opencode stamps
/// `state.metadata.sessionId` at spawn).
fn register_spawn(
    children: &mut HashMap<String, ChildRun>,
    pending: &mut VecDeque<PendingSpawn>,
    unbound: &mut HashMap<String, String>,
    part: &Value,
    part_id: &str,
    input: &Value,
) {
    let known = pending.iter().any(|p| p.tool_part_id == part_id)
        || children.values().any(|c| c.parent_tool_use_id == part_id);
    if known {
        return;
    }
    let child_id = part
        .get("state")
        .and_then(|s| s.get("metadata"))
        .and_then(|m| m.get("sessionId").or_else(|| m.get("sessionID")))
        .and_then(Value::as_str)
        .unwrap_or_default();
    if !child_id.is_empty() && !children.contains_key(child_id) {
        unbound.remove(child_id);
        children.insert(
            child_id.to_owned(),
            ChildRun {
                parent_tool_use_id: part_id.to_owned(),
                feed: SessionFeed::default(),
                done: false,
            },
        );
        return;
    }
    let description = input
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    // A child that raced ahead of its chip binds now.
    let matched = unbound
        .iter()
        .find(|(_, title)| !description.is_empty() && title.starts_with(&description))
        .map(|(id, _)| id.clone())
        .or_else(|| {
            (unbound.len() == 1)
                .then(|| unbound.keys().next().cloned())
                .flatten()
        });
    if let Some(id) = matched {
        unbound.remove(&id);
        children.insert(
            id,
            ChildRun {
                parent_tool_use_id: part_id.to_owned(),
                feed: SessionFeed::default(),
                done: false,
            },
        );
        return;
    }
    pending.push_back(PendingSpawn {
        tool_part_id: part_id.to_owned(),
        description,
    });
}

/// A text delta appends to its part. Deltas follow the part's opening
/// `message.part.updated` (which fixes the kind); an unknown part defaults
/// to assistant text only when its message is known assistant.
fn part_delta_events(
    feed: &mut SessionFeed,
    props: &Value,
    part_id: &str,
    delta: &str,
) -> Vec<AgentEvent> {
    if delta.is_empty() {
        return Vec::new();
    }
    let message_id = props
        .get("messageID")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if feed.assistant_messages.get(message_id) != Some(&true) {
        return Vec::new();
    }
    let entry = feed
        .parts
        .entry(part_id.to_owned())
        .or_insert_with(|| PartState {
            kind: "text".to_owned(),
            ..PartState::default()
        });
    if entry.kind == "tool" {
        return Vec::new();
    }
    entry.emitted += delta.len();
    vec![if entry.kind == "reasoning" {
        AgentEvent::ReasoningDelta {
            text: delta.to_owned(),
        }
    } else {
        AgentEvent::TextDelta {
            text: delta.to_owned(),
        }
    }]
}

/// The approval question for a `permission.asked` request: the command for
/// `shell`, the file for an edit (`metadata.filepath`, shown relative to the
/// run's directory), else the action and its resources.
///
/// A `shell` request itself carries only the commands opencode parsed out of
/// the line, without the operators between them, a `cd` inside the project or
/// the directory asked for. So the command comes from the call's own input
/// (`shell`), else `metadata.command` (the older `bash`); without either the
/// parsed commands are listed, never joined into a line nobody wrote.
fn permission_question(
    props: &Value,
    dir: Option<&str>,
    shell: Option<&ShellInput>,
) -> UserInputQuestion {
    const AGENT: &str = "OpenCode";
    let permission = props
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let patterns: Vec<&str> = props
        .get("resources")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let metadata = |key: &str| {
        props
            .pointer(&format!("/metadata/{key}"))
            .and_then(Value::as_str)
    };
    // `path` inside the run's directory, relative to it ("" for itself).
    let relative = |path: &str| {
        dir.and_then(|dir| std::path::Path::new(path).strip_prefix(dir).ok())
            .and_then(|relative| relative.to_str())
            .map(str::to_owned)
    };
    match permission {
        "shell" | "bash" => match (shell, metadata("command")) {
            (Some(shell), _) => {
                let workdir = shell
                    .workdir
                    .as_deref()
                    .map(|path| relative(path).unwrap_or_else(|| path.to_owned()))
                    .filter(|path| !path.is_empty());
                crate::approval::command_in(AGENT, &shell.command, workdir.as_deref())
            }
            (None, Some(command)) => crate::approval::command(AGENT, command),
            (None, None) => crate::approval::commands(AGENT, &patterns),
        },
        edit if is_edit_permission(edit) => match metadata("filepath") {
            Some(path) => {
                let relative = relative(path).filter(|relative| !relative.is_empty());
                crate::approval::edit(AGENT, &[relative.as_deref().unwrap_or(path)])
            }
            None => crate::approval::edit(AGENT, &patterns),
        },
        "external_directory" => crate::approval::question(
            "Approve access",
            format!(
                "{AGENT} wants to access {} outside the project. Allow it?",
                metadata("parentDir").map_or_else(|| patterns.join(", "), str::to_owned)
            ),
        ),
        "" => crate::approval::tool(AGENT, "a tool", Some(&patterns.join(", "))),
        other => crate::approval::tool(AGENT, other, Some(&patterns.join(", "))),
    }
}

/// `question.asked` → the input panel's questions, each paired with the key a
/// form reply must address (the form field key; positional `q0`.. when the
/// payload carries none). Panel ids are minted per question, like Claude and
/// Codex — wire values never become panel identity.
fn map_questions(props: &Value) -> Vec<(String, UserInputQuestion)> {
    props
        .get("questions")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .enumerate()
                .filter_map(|(ix, q)| {
                    let question = q.get("question").and_then(Value::as_str)?;
                    let key = q
                        .get("key")
                        .and_then(Value::as_str)
                        .filter(|key| !key.is_empty())
                        .map(str::to_owned)
                        .unwrap_or_else(|| format!("q{ix}"));
                    Some((
                        key,
                        UserInputQuestion {
                            origin: zeron_proto::QuestionOrigin::Model,
                            id: new_message_id(),
                            header: q
                                .get("header")
                                .and_then(Value::as_str)
                                .unwrap_or("Question")
                                .to_owned(),
                            question: question.to_owned(),
                            options: q
                                .get("options")
                                .and_then(Value::as_array)
                                .map(|opts| {
                                    opts.iter()
                                        .filter_map(|o| o.get("label").and_then(Value::as_str))
                                        .map(str::to_owned)
                                        .collect()
                                })
                                .unwrap_or_default(),
                            prefill: None,
                            multiline: false,
                            multi_select: q
                                .get("multiple")
                                .and_then(Value::as_bool)
                                .unwrap_or(false),
                        },
                    ))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// 2.x question forms take answers keyed by field (`q0`..): one label for a
/// single-select `string` field (empty when unanswered), the label array for
/// a `multiselect` field.
fn form_answer_body(pairs: &[(String, UserInputQuestion)], answers: &[UserInputAnswer]) -> Value {
    let mut answer = serde_json::Map::new();
    for (key, q) in pairs {
        let labels = answers
            .iter()
            .find(|a| a.question_id == q.id)
            .map(|a| a.labels.clone())
            .unwrap_or_default();
        let value = if q.multi_select {
            json!(labels)
        } else {
            json!(labels.into_iter().next().unwrap_or_default())
        };
        answer.insert(key.clone(), value);
    }
    json!({ "answer": answer })
}

/// Cap for tool outputs entering the event stream (journal keeps the rest).
const OUTPUT_CAP: usize = 4096;

fn cap_text(text: &str, cap: usize) -> String {
    if text.len() <= cap {
        return text.to_owned();
    }
    let mut end = cap;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &text[..end])
}

/// Type an opencode-native tool invocation.
fn oc_tool_call(name: &str, input: &Value) -> ToolCall {
    let s = |keys: &[&str]| {
        keys.iter()
            .find_map(|k| input.get(*k))
            .and_then(Value::as_str)
            .filter(|v| !v.is_empty())
            .map(str::to_owned)
    };
    match name {
        "shell" | "bash" => ToolCall::Exec {
            command: s(&["command"]).unwrap_or_default(),
            description: s(&["description"])
                .map(|d| d.trim().to_owned())
                .filter(|d| !d.is_empty()),
        },
        "read" => ToolCall::ReadFile {
            path: s(&["filePath", "file_path", "path"]).unwrap_or_default(),
        },
        "write" => ToolCall::WriteFile {
            path: s(&["filePath", "file_path", "path"]).unwrap_or_default(),
            content: s(&["content"]),
        },
        "edit" => ToolCall::EditFile {
            path: s(&["filePath", "file_path", "path"]).unwrap_or_default(),
            old_string: s(&["oldString", "old_string"]),
            new_string: s(&["newString", "new_string"]),
        },
        // `patch` and newer opencode's `apply_patch` (its `patchText`):
        // every file the patch changes.
        "patch" | "apply_patch" => ToolCall::apply_patch(zeron_proto::patch_input_files(input)),
        "grep" => ToolCall::Search {
            pattern: s(&["pattern"]).unwrap_or_default(),
            path: s(&["path", "include"]),
        },
        "glob" => ToolCall::Glob {
            pattern: s(&["pattern"]).unwrap_or_default(),
        },
        "webfetch" => ToolCall::WebFetch {
            url: s(&["url"]).unwrap_or_default(),
            prompt: None,
        },
        "websearch" => ToolCall::WebSearch {
            query: s(&["query"]).unwrap_or_default(),
        },
        "todowrite" => ToolCall::Todo {
            items: input
                .get("todos")
                .and_then(Value::as_array)
                .map(|a| a.as_slice())
                .unwrap_or_default()
                .iter()
                .map(|t| {
                    TodoItem::new(
                        t.get("content").and_then(Value::as_str).unwrap_or_default(),
                        TodoStatus::parse(
                            t.get("status").and_then(Value::as_str).unwrap_or_default(),
                        ),
                    )
                })
                .collect(),
        },
        // The genus-gated spawn naming every driver shares.
        "task" | "subagent" => ToolCall::Unknown {
            name: s(&["description"])
                .map(|d| format!("Agent: {d}"))
                .unwrap_or_else(|| "Agent".into()),
            input: (!input.is_null()).then(|| input.clone()),
        },
        _ => ToolCall::Unknown {
            name: name.to_owned(),
            input: (!input.is_null()).then(|| input.clone()),
        },
    }
}

// ---------------------------------------------------------------------------
// SSE bus reader
// ---------------------------------------------------------------------------

/// Rewrite one `/api/event` frame into the engine's internal bus payloads
/// (`{type, properties}`, the part/message model the session loop consumes:
/// feeds, settle, retries, subagents). The frame is
/// `{id, type, data: {sessionID, assistantMessageID, ..}}` (all shapes
/// captured live from a 2.0.3 server); the names and shapes of the event
/// vocabulary:
/// - turn lifecycle: `session.execution.started` (busy) and
///   `.succeeded`/`.interrupted`/`.failed` (idle; failed carries the error).
/// - per step: `session.step.started` fixes the assistant message id its
///   items stream under.
/// - streaming items: `session.text.delta` (+ started/ended snapshots) and
///   `session.reasoning.started/.ended`; `ordinal` numbers the item within
///   the step — the synthetic part id.
/// - tools: `session.tool.input.started` (carries the NAME),
///   `.input.ended` (args as text), `.called` (args as object),
///   `.success` (content array) / `.error`.
/// - usage: `session.step.ended` carries the step's own tokens; the
///   cumulative `session.usage.updated` totals are ignored.
///
/// `tool_names` tracks pending calls by session, message, and provider call id.
/// `session_models` remembers the latest model for step.ended, which omits it.
type V2ToolKey = (String, String, String);
const MAX_PENDING_V2_TOOLS: usize = 4096;
/// Cache cap; overflow clears the cache instead of failing the run.
const MAX_V2_SESSION_MODELS: usize = 4096;

#[derive(Clone, Debug, PartialEq, Eq)]
struct V2ModelIdentity {
    provider_id: String,
    model_id: String,
}

fn v2_model_identity(model: &Value) -> Option<V2ModelIdentity> {
    let provider_id = model.get("providerID")?.as_str()?;
    let model_id = model.get("id")?.as_str()?;
    (!provider_id.is_empty() && !model_id.is_empty()).then(|| V2ModelIdentity {
        provider_id: provider_id.to_owned(),
        model_id: model_id.to_owned(),
    })
}

#[cfg(test)]
fn normalize_v2_frame(event: Value, tool_names: &mut HashMap<V2ToolKey, String>) -> Vec<Value> {
    normalize_v2_frame_with_session_models(event, tool_names, &mut HashMap::new())
}

fn normalize_v2_frame_with_session_models(
    event: Value,
    tool_names: &mut HashMap<V2ToolKey, String>,
    session_models: &mut HashMap<String, V2ModelIdentity>,
) -> Vec<Value> {
    let kind = event.get("type").and_then(Value::as_str).unwrap_or("");
    let data = event.get("data").cloned().unwrap_or(Value::Null);
    // Form frames keep their owner inside `data.form` (the question tool's
    // 2.0.24+ transport); everything else must name a session.
    if kind == "form.created" {
        return v2_question_form_payload(data.get("form").unwrap_or(&data));
    }
    if data
        .get("sessionID")
        .and_then(Value::as_str)
        .is_none_or(str::is_empty)
    {
        return Vec::new();
    }
    let session = || data.get("sessionID").cloned().unwrap_or(Value::Null);
    let message = || {
        data.get("assistantMessageID")
            .cloned()
            .unwrap_or(Value::Null)
    };
    let tool_key = || {
        (
            data.get("sessionID")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            data.get("assistantMessageID")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            data.get("id")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
        )
    };
    if matches!(
        kind,
        "session.execution.succeeded"
            | "session.execution.interrupted"
            | "session.execution.failed"
    ) {
        tool_names.retain(|(owner, _, _), _| {
            Some(owner.as_str()) != data.get("sessionID").and_then(Value::as_str)
        });
    }
    match kind {
        "session.status" => vec![json!({"type": "session.status", "properties": data})],
        // Its `error` is the one a failed step carries, `status` and all.
        "session.retry.scheduled" => {
            let said = v2_error_message(data.get("error").unwrap_or(&Value::Null));
            let message = if said.is_empty() { "provider retry" } else { &said };
            vec![json!({
                "type": "session.status",
                "properties": {"sessionID": session(), "status": {
                    "type": "retry", "attempt": data.get("attempt"), "next": data.get("at"),
                    "message": message,
                }}
            })]
        }
        "session.tool.progress" => {
            let id = data.get("id").and_then(Value::as_str).unwrap_or_default();
            let name = tool_names
                .get(&tool_key())
                .map(String::as_str)
                .unwrap_or_default();
            vec![v2_tool_part(
                &data,
                id,
                name,
                &json!({"status": "running", "metadata": data.get("metadata")}),
            )]
        }
        "session.execution.started" => vec![json!({
            "type": "session.status",
            "properties": { "sessionID": session(), "status": { "type": "busy" } }
        })],
        "session.execution.interrupted" => vec![json!({
            "type": "session.interrupted",
            "properties": { "sessionID": session() }
        })],
        "session.execution.succeeded" => vec![json!({
            "type": "session.idle",
            "properties": { "sessionID": session() }
        })],
        "session.execution.failed" => {
            vec![
                v2_error_payload(&data),
                json!({
                    "type": "session.idle",
                    "properties": { "sessionID": session() }
                }),
            ]
        }
        "session.step.failed" => {
            // An interrupt surfaces as step.failed{aborted}; the terminal
            // execution.interrupted frame settles the turn. Any other
            // failure is a step-level provider error: surface it as a chip,
            // the turn itself keeps going (execution.* decides its end).
            if data.pointer("/error/type").and_then(Value::as_str) == Some("aborted") {
                return Vec::new();
            }
            let mut warning = v2_error_payload(&data);
            warning["type"] = json!("session.warning");
            vec![warning]
        }
        "session.step.started" => {
            if let (Some(session_id), Some(model)) = (
                data.get("sessionID").and_then(Value::as_str),
                data.get("model").and_then(v2_model_identity),
            ) {
                session_models.insert(session_id.to_owned(), model);
            }
            vec![json!({
                "type": "message.updated",
                "properties": {
                    "info": { "sessionID": session(), "id": message(), "role": "assistant" }
                }
            })]
        }
        "session.text.started" | "session.text.ended" => {
            vec![v2_stream_part(
                &data,
                "text",
                data.get("text").cloned().unwrap_or(json!("")),
            )]
        }
        "session.text.delta" | "session.reasoning.delta" => vec![json!({
            "type": "message.part.delta",
            "properties": {
                "sessionID": session(),
                "messageID": message(),
                "partID": v2_part_id(&data, if kind == "session.reasoning.delta" { 'r' } else { 't' }),
                "field": "text",
                "delta": data.get("delta").cloned().unwrap_or(json!("")),
            }
        })],
        "session.reasoning.started" | "session.reasoning.ended" => vec![v2_stream_part(
            &data,
            "reasoning",
            data.get("text").cloned().unwrap_or(json!("")),
        )],
        "session.tool.input.started" => {
            let id = data.get("id").and_then(Value::as_str).unwrap_or_default();
            let name = data.get("name").and_then(Value::as_str).unwrap_or_default();
            tool_names.insert(tool_key(), name.to_owned());
            vec![v2_tool_part(
                &data,
                id,
                name,
                &json!({ "status": "pending" }),
            )]
        }
        "session.tool.called" => {
            let id = data.get("id").and_then(Value::as_str).unwrap_or_default();
            let name = tool_names
                .get(&tool_key())
                .map(String::as_str)
                .unwrap_or_default();
            let state = json!({
                "status": "running",
                "input": data.get("input").cloned().unwrap_or(json!({})),
            });
            vec![v2_tool_part(&data, id, name, &state)]
        }
        "session.tool.success" => {
            let id = data.get("id").and_then(Value::as_str).unwrap_or_default();
            let name = tool_names.remove(&tool_key()).unwrap_or_default();
            let output = data
                .get("content")
                .and_then(Value::as_array)
                .map(|parts| {
                    parts
                        .iter()
                        .filter_map(|p| p.get("text").and_then(Value::as_str))
                        .collect::<Vec<_>>()
                        .join("\n")
                })
                .unwrap_or_default();
            // Its `metadata` rides along (an `execute` call's final
            // `toolCalls`), so the steps' last word is the call's own end,
            // never only its last progress.
            let mut state = json!({ "status": "completed", "output": output });
            if let Some(metadata) = data.get("metadata").filter(|m| !m.is_null()) {
                state["metadata"] = metadata.clone();
            }
            vec![v2_tool_part(&data, id, &name, &state)]
        }
        "session.tool.failed" | "session.tool.error" => {
            let id = data.get("id").and_then(Value::as_str).unwrap_or_default();
            let name = tool_names.remove(&tool_key()).unwrap_or_default();
            let error = data.get("error").cloned().unwrap_or(Value::Null);
            let message = error
                .get("message")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .or_else(|| error.as_str().map(str::to_owned))
                .unwrap_or_default();
            let mut state = json!({ "status": "error", "error": message });
            if let Some(metadata) = data.get("metadata").filter(|m| !m.is_null()) {
                state["metadata"] = metadata.clone();
            }
            vec![v2_tool_part(&data, id, &name, &state)]
        }
        "session.step.ended" => {
            let tokens = data.get("tokens").cloned().unwrap_or(Value::Null);
            if !tokens.is_object() {
                return Vec::new();
            }
            // One step's tokens are the prompt it sent plus its reply, which
            // is what an assistant message's usage carries. The frame omits the
            // model, so the session's latest step supplies it and the
            // advertised context limit resolves.
            let mut info = json!({
                "sessionID": session(),
                "id": "usage",
                "role": "assistant",
                "tokens": tokens,
                // The step that ended: its usage is final, said once.
                "usageOf": message(),
            });
            if let Some(model) = data
                .get("sessionID")
                .and_then(Value::as_str)
                .and_then(|id| session_models.get(id))
            {
                info["providerID"] = json!(model.provider_id);
                info["modelID"] = json!(model.model_id);
            }
            vec![json!({
                "type": "message.updated",
                "properties": { "info": info }
            })]
        }
        // Cumulative session totals (every step, title, and compaction
        // summed), so they measure spend, not context occupancy.
        "session.usage.updated" => Vec::new(),
        "session.created" => {
            let Some(id) = data.get("sessionID").and_then(Value::as_str) else {
                return Vec::new();
            };
            vec![json!({
                "type": "session.created",
                "properties": {
                    "info": {
                        "id": id,
                        "parentID": data.get("parentID").cloned().unwrap_or(Value::Null),
                        "title": data
                            .get("title")
                            .or_else(|| data.get("slug"))
                            .cloned()
                            .unwrap_or(Value::Null),
                    }
                }
            })]
        }
        // Preserve permission details for the reply and any interactive
        // approval. Observed live
        // on 2.0.3 when a tool reaches outside the workspace.
        "permission.asked" => {
            if data.get("id").and_then(Value::as_str).is_none() {
                return Vec::new();
            }
            vec![json!({
                "type": "permission.asked",
                "properties": data
            })]
        }
        _ => Vec::new(),
    }
}

/// 2.x (2.0.24+) implements the agent's `question` tool as a session FORM:
/// `form.created` carries `form.metadata.kind == "question"` and one field
/// per question (`q0`..: `title` = header, `description` = question text,
/// `options`, `multiselect` for multi-select; observed live against 2.0.24).
/// Fold it into the internal `question.asked` payload — the question flow —
/// carrying each field's key so the reply, which rides the session's form
/// route, can address it (panel ids are minted downstream). Forms from other
/// features (metadata kind absent) are not the question panel's to answer.
fn v2_question_form_payload(form: &Value) -> Vec<Value> {
    if form.pointer("/metadata/kind").and_then(Value::as_str) != Some("question") {
        return Vec::new();
    }
    let (Some(id), Some(session_id)) = (
        form.get("id").and_then(Value::as_str),
        form.get("sessionID").and_then(Value::as_str),
    ) else {
        return Vec::new();
    };
    let questions: Vec<Value> = form
        .get("fields")
        .and_then(Value::as_array)
        .map(|fields| {
            fields
                .iter()
                .filter_map(|field| {
                    let question = field
                        .get("description")
                        .and_then(Value::as_str)
                        .filter(|q| !q.trim().is_empty())
                        .or_else(|| field.get("title").and_then(Value::as_str))
                        .filter(|q| !q.trim().is_empty())?;
                    Some(json!({
                        "key": field
                            .get("key")
                            .and_then(Value::as_str)
                            .unwrap_or_default(),
                        "header": field
                            .get("title")
                            .and_then(Value::as_str)
                            .filter(|h| !h.is_empty())
                            .unwrap_or("Question"),
                        "question": question,
                        "multiple": field.get("type").and_then(Value::as_str)
                            == Some("multiselect"),
                        // The answer is the option's VALUE (the question tool
                        // sets value == label, so display stays right).
                        "options": field
                            .get("options")
                            .and_then(Value::as_array)
                            .map(|opts| {
                                opts.iter()
                                    .filter_map(|o| {
                                        o.get("value")
                                            .and_then(Value::as_str)
                                            .or_else(|| o.get("label").and_then(Value::as_str))
                                            .map(|label| json!({ "label": label }))
                                    })
                                    .collect::<Vec<_>>()
                            })
                            .unwrap_or_default(),
                    }))
                })
                .collect()
        })
        .unwrap_or_default();
    if questions.is_empty() {
        return Vec::new();
    }
    vec![json!({
        "type": "question.asked",
        "properties": {
            "id": id,
            "sessionID": session_id,
            "form": true,
            "questions": questions,
        }
    })]
}

/// What a 2.x error (`{type, message, status?}`) says, as one line of text.
/// Provider failures can carry an EMPTY message (observed live:
/// `provider.auth` with `message: ""`) — fall back to the type so the chip
/// isn't blank. The provider's HTTP `status`, where the error carries one,
/// leads it (`HTTP 400: …`) unless the message already opens on `HTTP 400`:
/// what reads the error tells a refusal from a limit by it, and a bare `400`
/// there may as well be a count.
fn v2_error_message(error: &Value) -> String {
    let name = error.get("type").and_then(Value::as_str).unwrap_or("");
    let message = error
        .get("message")
        .and_then(Value::as_str)
        .filter(|message| !message.is_empty());
    let status = error
        .get("status")
        .and_then(Value::as_u64)
        .filter(|code| (400..600).contains(code));
    match (status, message) {
        (Some(code), Some(message)) => {
            let headline = format!("HTTP {code}");
            // The status whole: never the `HTTP 400` of an `HTTP 4001`.
            let led = message
                .get(..headline.len())
                .is_some_and(|lead| lead.eq_ignore_ascii_case(&headline))
                && !message
                    .as_bytes()
                    .get(headline.len())
                    .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_');
            if led {
                message.to_owned()
            } else {
                format!("{headline}: {message}")
            }
        }
        (Some(code), None) if name.is_empty() => format!("HTTP {code}"),
        (Some(code), None) => format!("HTTP {code} {name}"),
        (None, message) => message.unwrap_or(name).to_owned(),
    }
}

/// The error shape folded into the internal `session.error` properties
/// (`{name, data: {message}}`), its message as [`v2_error_message`] says it.
fn v2_error_payload(data: &Value) -> Value {
    let error = data.get("error").unwrap_or(&Value::Null);
    let name = error.get("type").and_then(Value::as_str).unwrap_or("");
    let message = v2_error_message(error);
    json!({
        "type": "session.error",
        "properties": {
            "sessionID": data.get("sessionID").cloned().unwrap_or(Value::Null),
            "error": {
                "name": name,
                "data": { "message": message },
            },
        }
    })
}

/// Synthetic part id for a streamed 2.x text/reasoning item: message id +
/// kind + ordinal (text and reasoning number separately).
fn v2_part_id(data: &Value, kind: char) -> String {
    let message = data
        .get("assistantMessageID")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let ordinal = data.get("ordinal").and_then(Value::as_u64).unwrap_or(0);
    format!("{message}:{kind}{ordinal}")
}

/// A text/reasoning item snapshot in the internal part shape.
fn v2_stream_part(data: &Value, part_type: &str, text: Value) -> Value {
    let kind_char = if part_type == "text" { 't' } else { 'r' };
    json!({
        "type": "message.part.updated",
        "properties": { "part": {
            "sessionID": data.get("sessionID").cloned().unwrap_or(Value::Null),
            "id": v2_part_id(data, kind_char),
            "messageID": data.get("assistantMessageID").cloned().unwrap_or(Value::Null),
            "type": part_type,
            "text": text,
        }}
    })
}

/// A tool call's part id. Provider call ids can repeat across assistant
/// messages. Both the feed's state key and the emitted chip id must keep
/// those calls distinct.
fn v2_tool_part_id(session: &str, message: &str, call: &str) -> String {
    format!("{session}:{message}:{call}")
}

/// A tool frame in the internal tool-part shape (`callID` keys the chip).
fn v2_tool_part(data: &Value, id: &str, name: &str, state: &Value) -> Value {
    let id = v2_tool_part_id(
        data.get("sessionID")
            .and_then(Value::as_str)
            .unwrap_or_default(),
        data.get("assistantMessageID")
            .and_then(Value::as_str)
            .unwrap_or_default(),
        id,
    );
    json!({
        "type": "message.part.updated",
        "properties": { "part": {
            "sessionID": data.get("sessionID").cloned().unwrap_or(Value::Null),
            "messageID": data.get("assistantMessageID").cloned().unwrap_or(Value::Null),
            "id": id,
            "callID": id,
            "type": "tool",
            "tool": name,
            "state": state,
        }}
    })
}

/// Tail the event bus into the session loop: `/api/event` (which serves
/// nothing unless `Accept: text/event-stream` is sent — observed live, 2.0.3). Reconnects on
/// transient drops (the server is our own child on loopback); past the
/// budget the loop learns via [`BusMsg::Disconnected`] and errors the run —
/// missed frames mean the transcript can no longer be trusted. A server
/// that stops serving without exiting ends it via [`BusMsg::Unresponsive`]
/// ([`BUS_PROBE_TIMEOUT`], [`BUS_WEDGE_BUDGET`]).
async fn bus_task(
    base: String,
    auth: Option<String>,
    tx: mpsc::Sender<BusMsg>,
    timeouts: BusTimeouts,
) {
    let BusTimeouts {
        silence,
        probe,
        wedged,
    } = timeouts;
    let client = http_client();
    let url = format!("{base}/api/event");
    // 2.1.2 answers 404 on `/api/health`; `/api/info` is its live route.
    let health = format!("{base}/api/info");
    // The server just answered its startup and session calls.
    let mut last_frame = tokio::time::Instant::now();
    // Attempts in a row that ended in silence.
    let mut silences: u32 = 0;
    let mut failures: u32 = 0;
    let mut v2_tool_names: HashMap<V2ToolKey, String> = HashMap::new();
    let mut v2_session_models: HashMap<String, V2ModelIdentity> = HashMap::new();
    loop {
        if tx.is_closed() {
            return;
        }
        let mut req = client
            .get(&url)
            .header(reqwest::header::ACCEPT, "text/event-stream");
        if let Some(auth) = &auth {
            req = req.header(reqwest::header::AUTHORIZATION, auth.clone());
        }
        // A server that accepts the connection but never answers it must
        // not park the bus forever either.
        let attempt = tokio::time::Instant::now();
        match tokio::time::timeout(silence, req.send()).await {
            Ok(Ok(resp)) if resp.status().is_success() => {
                let framed = stream_bus(
                    &tx,
                    resp,
                    silence,
                    &mut last_frame,
                    &mut v2_tool_names,
                    &mut v2_session_models,
                )
                .await;
                if tx.is_closed() {
                    return;
                }
                // Only a stream that delivered a frame proves the server
                // healthy: one accepted and closed (or wedged) before its
                // first frame keeps counting toward the budget, or an
                // accept-then-close server would be retried forever.
                if framed {
                    failures = 0;
                }
            }
            _ => {}
        }
        // (stream_bus sends Connected itself once the first frame lands —
        // an accepted-but-parked boot-window connection must not count.)
        let quiet = last_frame.elapsed();
        if quiet < silence {
            silences = 0;
        } else {
            // A stream that framed, then fell silent, is the first silence.
            silences = if last_frame >= attempt {
                1
            } else {
                silences + 1
            };
            // Any answer at all proves the process is serving.
            let mut check = client.get(&health).timeout(probe);
            if let Some(auth) = &auth {
                check = check.header(reqwest::header::AUTHORIZATION, auth.clone());
            }
            let unresponsive = if check.send().await.is_err() {
                Some(format!(
                    "opencode server stopped responding: no event for {}s, and no answer \
                     to a health check within {}s",
                    quiet.as_secs(),
                    probe.as_secs_f32()
                ))
            } else {
                // Two silences waited out, so a clock that jumped across a
                // machine sleep (one timer firing late) never trips it.
                (silences >= 2 && quiet >= wedged).then(|| {
                    format!(
                        "opencode server stopped responding: no event for {}s",
                        quiet.as_secs()
                    )
                })
            };
            if let Some(message) = unresponsive {
                let message =
                    format!("{message}. It was shut down; the next message starts a fresh one");
                let _ = tx.send(BusMsg::Unresponsive(message)).await;
                return;
            }
        }
        failures += 1;
        if failures > BUS_RECONNECT_ATTEMPTS {
            let _ = tx.send(BusMsg::Disconnected).await;
            return;
        }
        tokio::time::sleep(BUS_RECONNECT_DELAY).await;
    }
}

/// Forward one stream's events; returns whether it delivered a frame, and
/// stamps `last_frame` with each. A stream silent for `silence` (heartbeats
/// included) is abandoned so the caller reconnects.
async fn stream_bus(
    tx: &mpsc::Sender<BusMsg>,
    resp: reqwest::Response,
    silence: Duration,
    last_frame: &mut tokio::time::Instant,
    v2_tool_names: &mut HashMap<V2ToolKey, String>,
    v2_session_models: &mut HashMap<String, V2ModelIdentity>,
) -> bool {
    let mut stream = resp.bytes_stream();
    let mut decoder = SseDecoder::default();
    let mut announced = false;
    loop {
        let bytes = match tokio::time::timeout(silence, stream.next()).await {
            Ok(Some(Ok(bytes))) => bytes,
            Ok(Some(Err(_)) | None) => return announced,
            Err(_) => {
                tracing::warn!(
                    target: "zeron_harness::opencode",
                    "event bus silent for {}s; reconnecting",
                    silence.as_secs()
                );
                return announced;
            }
        };
        let frames = decoder.frames;
        let events = decoder.feed(&bytes);
        if decoder.frames > frames {
            *last_frame = tokio::time::Instant::now();
        }
        if !announced && decoder.frames > 0 {
            announced = true;
            if tx.send(BusMsg::Connected).await.is_err() {
                return announced;
            }
        }
        for data in events {
            let Ok(event) = serde_json::from_str::<Value>(&data) else {
                continue;
            };
            let payloads =
                normalize_v2_frame_with_session_models(event, v2_tool_names, v2_session_models);
            if v2_tool_names.len() > MAX_PENDING_V2_TOOLS {
                let _ = tx.send(BusMsg::Disconnected).await;
                return announced;
            }
            // Model identity only feeds usage frames. Dropping the cache
            // degrades to "window preserved" and refills on the next
            // step.started, so — unlike leaked pending tools — it must not
            // fail the run, especially now that the cache survives
            // reconnects.
            if v2_session_models.len() > MAX_V2_SESSION_MODELS {
                v2_session_models.clear();
            }
            for payload in payloads {
                if tx.send(BusMsg::Event(payload)).await.is_err() {
                    return announced;
                }
            }
        }
    }
}

/// Incremental `text/event-stream` decoder (the WHATWG framing). Lines end
/// in LF, CR or CRLF — a CR closing one chunk may pair with the LF opening
/// the next — `:` lines are comments, an event's `data` lines join with LF,
/// and a blank line dispatches it. Each line decodes lossily on its own, so
/// an invalid byte costs a character rather than the event, and every byte
/// is scanned once however large a frame grows.
#[derive(Default)]
struct SseDecoder {
    line: Vec<u8>,
    data: String,
    has_data: bool,
    /// The current block has seen a line (a comment or any field).
    in_frame: bool,
    /// The last chunk ended in CR: an LF opening the next one belongs to it.
    after_cr: bool,
    /// The first line has been read (a leading byte-order mark is dropped).
    started: bool,
    /// Complete blocks seen, comment-only ones (heartbeats) included.
    frames: u64,
}

impl SseDecoder {
    /// Feed one chunk; returns the data of every event it completed.
    fn feed(&mut self, mut bytes: &[u8]) -> Vec<String> {
        let mut events = Vec::new();
        if bytes.is_empty() {
            return events;
        }
        if std::mem::take(&mut self.after_cr) && bytes[0] == b'\n' {
            bytes = &bytes[1..];
        }
        while let Some(end) = bytes.iter().position(|b| matches!(b, b'\n' | b'\r')) {
            self.line.extend_from_slice(&bytes[..end]);
            let cr = bytes[end] == b'\r';
            bytes = &bytes[end + 1..];
            if cr {
                match bytes.first() {
                    Some(b'\n') => bytes = &bytes[1..],
                    Some(_) => {}
                    None => self.after_cr = true,
                }
            }
            self.end_line(&mut events);
        }
        self.line.extend_from_slice(bytes);
        events
    }

    fn end_line(&mut self, events: &mut Vec<String>) {
        let raw = std::mem::take(&mut self.line);
        let decoded = String::from_utf8_lossy(&raw);
        let mut line: &str = &decoded;
        if !std::mem::replace(&mut self.started, true) {
            line = line.strip_prefix('\u{feff}').unwrap_or(line);
        }
        if line.is_empty() {
            if std::mem::take(&mut self.in_frame) {
                self.frames += 1;
            }
            if std::mem::take(&mut self.has_data) {
                events.push(std::mem::take(&mut self.data));
            }
            return;
        }
        self.in_frame = true;
        if line.starts_with(':') {
            return;
        }
        let (field, value) = line.split_once(':').unwrap_or((line, ""));
        if field == "data" {
            if self.has_data {
                self.data.push('\n');
            }
            self.data.push_str(value.strip_prefix(' ').unwrap_or(value));
            self.has_data = true;
        }
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod context_tests {
    use super::*;
    #[test]
    fn context_includes_cache_and_uses_reported_model_limit() {
        let windows = HashMap::from([("provider/model".into(), 200000)]);
        let info = json!({"providerID":"provider","modelID":"model", "tokens": {
            "input": 200, "output": 100, "reasoning": 50, "cache": {"read":40000,"write":1800}
        }});
        assert_eq!(
            context_usage_event(&info, &windows),
            Some(AgentEvent::ContextUsage {
                tokens: Some(42100),
                window: Some(200000)
            })
        );
        assert_eq!(
            context_usage_event(&json!({"tokens":{"input":0,"output":0}}), &windows),
            None
        );
        assert_eq!(
            context_usage_event(
                &json!({"time":{"completed":1},"tokens":{"input":0,"output":0}}),
                &windows
            ),
            Some(AgentEvent::ContextUsage {
                tokens: Some(0),
                window: None
            })
        );
    }

    #[test]
    fn malformed_usage_is_ignored_without_panicking() {
        let windows = HashMap::from([("provider/model".to_owned(), 200_000)]);
        for info in [
            json!({}),
            json!({"tokens": null}),
            json!({"tokens": "12"}),
            json!({"tokens": [1, 2]}),
            json!({"tokens": {"input": -1, "output": 1.5, "cache": "x"}}),
            json!({"providerID": 1, "modelID": null, "tokens": {"input": "3"}}),
        ] {
            assert_eq!(context_usage_event(&info, &windows), None, "{info}");
        }
        // Unexpected model fields drop only the window, never the count.
        assert_eq!(
            context_usage_event(
                &json!({"providerID": ["provider"], "modelID": "model",
                        "tokens": {"input": 7, "cache": {"read": "x", "write": 3}}}),
                &windows
            ),
            Some(AgentEvent::ContextUsage {
                tokens: Some(10),
                window: None
            })
        );
    }

    #[test]
    fn unknown_model_preserves_the_previous_window() {
        // A catalog that failed to load (or lags the 2.x model sync)
        // advertises nothing; an absent model must not read as "no limit".
        let info = json!({"providerID":"provider","modelID":"unknown",
                          "tokens":{"input":10,"output":2}});
        assert_eq!(
            context_usage_event(&info, &HashMap::new()),
            Some(AgentEvent::ContextUsage {
                tokens: Some(12),
                window: None
            })
        );
    }
}

/// Budget for a `--version` the shared probe gave up on: a freshly installed
/// binary's first exec waits on the OS malware scan (1.1s on an M-series Mac
/// for 2.0.20, longer on slower machines and under Windows Defender).
const COLD_VERSION_TIMEOUT: Duration = Duration::from_secs(30);

/// The shared probe caps `--version` at 2s and caches a timeout for the
/// binary's lifetime, so one cold first exec after an upgrade failed every
/// later run instantly until restart. Retry past that cache with a longer
/// budget, and on success clear the cached failure for other callers.
async fn opencode_version(exe: &std::path::Path) -> Option<semver::Version> {
    let cached_exe = exe.to_path_buf();
    let cached =
        tokio::task::spawn_blocking(move || crate::executable::binary_version(&cached_exe))
            .await
            .ok()
            .flatten();
    if cached.is_some() {
        return cached;
    }
    let mut cmd = Command::new(exe);
    cmd.arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let output = tokio::time::timeout(COLD_VERSION_TIMEOUT, cmd.output())
        .await
        .ok()?
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let version = crate::executable::parse_version(&output.stdout)
        .or_else(|| crate::executable::parse_version(&output.stderr))?;
    if let Some(stem) = exe.file_stem().and_then(|s| s.to_str()) {
        crate::executable::invalidate_versions(&[stem]);
    }
    Some(version)
}

/// The inherited inline config (none is an empty one), to add ours to.
fn inline_config(inherited: Option<&str>) -> Result<Value, HarnessError> {
    let config: Value = match inherited.filter(|s| !s.trim().is_empty()) {
        Some(raw) => deser_hjson::from_str(raw).map_err(|_| {
            HarnessError::Protocol("OPENCODE_CONFIG_CONTENT must be a valid config object".into())
        })?,
        None => json!({}),
    };
    if !config.is_object() {
        return Err(HarnessError::Protocol(
            "OPENCODE_CONFIG_CONTENT must be an object".into(),
        ));
    }
    Ok(config)
}

/// Inline config is the final user config layer. Preserve inherited overrides
/// and other MCP servers; never write chat identity into a shared config file.
fn mcp_config(
    inherited: Option<&str>,
    mcp: &zeron_proto::McpServer,
) -> Result<String, HarnessError> {
    let mut config = inline_config(inherited)?;
    // Code Mode turned off for the run ([`with_code_mode`]): every server
    // written here says so too, so none of its tools is reached only from
    // a script.
    let code_mode_off = config.pointer("/experimental/full_codemode") == Some(&Value::Bool(false));
    let object = config.as_object_mut().expect("inline config is an object");
    let servers = object
        .entry("mcp")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or_else(|| {
            HarnessError::Protocol("OPENCODE_CONFIG_CONTENT.mcp must be an object".into())
        })?
        .entry("servers")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or_else(|| {
            HarnessError::Protocol("OPENCODE_CONFIG_CONTENT.mcp.servers must be an object".into())
        })?;
    let mut server = match mcp.url.as_deref().filter(|_| mcp.is_http()) {
        // Reached over Streamable HTTP by OpenCode itself. Its headers are
        // all the sign-in it has: no OAuth is looked for when one is refused.
        // `env` is the host's marks for the driver, never sent.
        Some(url) => json!({
            "type": "remote",
            "url": url,
            "headers": mcp.headers,
            "oauth": false,
            "disabled": false,
        }),
        None => {
            let command: Vec<&str> = std::iter::once(mcp.command.as_str())
                .chain(mcp.args.iter().map(String::as_str))
                .collect();
            json!({
                "type": "local",
                "command": command,
                "environment": mcp.env,
                "disabled": false,
            })
        }
    };
    if code_mode_off {
        server["codemode"] = Value::Bool(false);
    }
    servers.insert(mcp.name.clone(), server);
    Ok(config.to_string())
}

/// [`mcp_config`] for Zeron's own server and then each plugin server
/// ([`RunRequest::extra_mcp`]); the inherited config passes through
/// untouched when there are none.
fn mcp_configs(
    inherited: Option<String>,
    mcp: Option<&zeron_proto::McpServer>,
    extras: &[zeron_proto::McpServer],
) -> Result<Option<String>, HarnessError> {
    let mut inline = inherited;
    for server in mcp.into_iter().chain(extras) {
        inline = Some(mcp_config(inline.as_deref(), server)?);
    }
    Ok(inline)
}

/// A permission ruleset that refuses everything: every tool (built-in,
/// plugin or MCP) and every resource.
fn deny_all() -> Value {
    json!([{"action": "*", "resource": "*", "effect": "deny"}])
}

/// Add the host's folders of skills ([`crate::extra_skill_dirs`]) to the
/// run's inline config layer (`OPENCODE_CONFIG_CONTENT`, the run's own or
/// else the process's), in its `skills` list after what it names already,
/// each once. None named: the request as it was.
fn with_extra_skill_dirs(request: &mut RunRequest) -> Result<(), HarnessError> {
    let dirs = crate::extra_skill_dirs(request);
    if dirs.is_empty() {
        return Ok(());
    }
    let inherited = request.env.get("OPENCODE_CONFIG_CONTENT").cloned().or_else(|| std::env::var("OPENCODE_CONFIG_CONTENT").ok());
    let mut config: Value = match inherited.as_deref().map(str::trim).filter(|text| !text.is_empty()) {
        Some(text) => serde_json::from_str(text).map_err(|_| HarnessError::Protocol("OPENCODE_CONFIG_CONTENT must be a valid config object".into()))?,
        None => json!({}),
    };
    let object = config.as_object_mut().ok_or_else(|| HarnessError::Protocol("OPENCODE_CONFIG_CONTENT must be an object".into()))?;
    let skills = object.entry("skills").or_insert_with(|| json!([]));
    let Some(list) = skills.as_array_mut() else {
        // The member's own inline config, of a shape this does not know:
        // left as it is, and the run goes on without the host's folders.
        tracing::warn!(target: "zeron_harness::opencode", "OPENCODE_CONFIG_CONTENT.skills is not a list: the host's folders of skills are not added to it");
        return Ok(());
    };
    for dir in dirs {
        if !list.iter().any(|named| named.as_str() == Some(dir.as_str())) {
            list.push(Value::String(dir));
        }
    }
    request.env.insert("OPENCODE_CONFIG_CONTENT".into(), config.to_string());
    Ok(())
}

/// Say in the run's inline config layer (`OPENCODE_CONFIG_CONTENT`, the
/// run's own or else the process's) whether OpenCode runs its whole Code
/// Mode ([`crate::code_mode`]): `experimental.full_codemode` true or false.
/// Off, every MCP server the layer names already (`mcp.servers`, 2.x) says
/// `codemode: false` too, as each the run adds does ([`mcp_config`]). Every
/// other key is kept. Never a bare run's: its layer is [`bare_config`]'s.
fn with_code_mode(request: &mut RunRequest) -> Result<(), HarnessError> {
    if request.bare_system_prompt.is_some() {
        return Ok(());
    }
    let on = crate::code_mode(request);
    let inherited = request.env.get("OPENCODE_CONFIG_CONTENT").cloned().or_else(|| std::env::var("OPENCODE_CONFIG_CONTENT").ok());
    let mut config = inline_config(inherited.as_deref())?;
    let object = config.as_object_mut().expect("inline config is an object");
    let Some(experimental) = object.entry("experimental").or_insert_with(|| json!({})).as_object_mut() else {
        // The member's own inline config, of a shape this does not know:
        // left as it is, the run goes on with OpenCode's own default.
        tracing::warn!(target: "zeron_harness::opencode", "OPENCODE_CONFIG_CONTENT.experimental is not an object: Code Mode is not switched in it");
        return Ok(());
    };
    experimental.insert("full_codemode".into(), Value::Bool(on));
    if !on
        && let Some(servers) = object.get_mut("mcp").and_then(|mcp| mcp.get_mut("servers")).and_then(Value::as_object_mut)
    {
        for server in servers.values_mut().filter_map(Value::as_object_mut) {
            server.insert("codemode".into(), Value::Bool(false));
        }
    }
    request.env.insert("OPENCODE_CONFIG_CONTENT".into(), config.to_string());
    Ok(())
}

/// Make `request` a bare system job's ([`RunRequest::bare_system_prompt`]):
/// stripped of tool servers, resume and attachments, in supervised access
/// (whose asks the bus refuses unasked), and with an inline config layer
/// ([`bare_config`]) that defines the job's agent and switches off every MCP
/// server the user's global config names. Project config is not read.
fn bare_request(request: &mut RunRequest) -> Result<(), HarnessError> {
    crate::strip_for_bare_run(request);
    request.access = AccessMode::Supervised;
    let inherited = request
        .env
        .get("OPENCODE_CONFIG_CONTENT")
        .cloned()
        .or_else(|| std::env::var("OPENCODE_CONFIG_CONTENT").ok());
    let servers = configured_mcp_servers(&request.env);
    let config = bare_config(
        inherited.as_deref(),
        crate::bare_system_prompt(request),
        &servers,
    )?;
    request
        .env
        .insert("OPENCODE_CONFIG_CONTENT".into(), config);
    // Both spellings OpenCode 2.0.22 carries; neither reads project config
    // (a repository's `opencode.json`, `.opencode/`).
    for flag in ["OPENCODE_DISABLE_PROJECT_CONFIG", "OPENCODE_CONFIG_PROJECT_DISABLE"] {
        request.env.insert(flag.into(), "1".into());
    }
    Ok(())
}

/// An MCP server a config document names: its name, `local` or `remote`,
/// and whether it is keyed straight under `mcp` (1.x's shape, switched off
/// with `enabled: false`) rather than in 2.x's `mcp.servers` table
/// (`disabled: true`).
#[derive(Clone, Debug, PartialEq, Eq)]
struct NamedServer {
    name: String,
    kind: String,
    legacy: bool,
}

/// The inline config layer of a bare system job, on top of `inherited`:
/// every permission denied, globally and for its own agent ([`BARE_AGENT`],
/// whose `system` is the job's prompt; an agent's rules are applied after
/// every config layer's, so the user's own `allow` rules cannot win), no
/// instructions or skills, and each MCP server in `servers` — and each in
/// the inherited layer — disabled in the shape it was named in: 2.x's
/// `mcp.servers.<name>: {disabled: true}`, 1.x's `mcp.<name>: {enabled:
/// false}`. A disabled server is a complete entry of its own type, so it
/// stays valid whether OpenCode merges it into the user's entry or replaces
/// it. (2.0.22 reads both shapes and folds 1.x's into `mcp.servers`.)
fn bare_config(
    inherited: Option<&str>,
    system: &str,
    servers: &[NamedServer],
) -> Result<String, HarnessError> {
    let mut config = inline_config(inherited)?;
    let object = config.as_object_mut().expect("inline config is an object");
    rule_list(object, "OPENCODE_CONFIG_CONTENT", "permissions")?
        .extend(deny_all().as_array().cloned().unwrap_or_default());
    object.insert("instructions".into(), json!([]));
    object.insert("skills".into(), json!([]));
    // No Code Mode either, whatever the shared `opencode.json` says (on by
    // default there): a system job reaches no tool, not even a script of
    // them. A layer's `experimental` of another shape is replaced.
    match object.get_mut("experimental").and_then(Value::as_object_mut) {
        Some(experimental) => {
            experimental.insert("full_codemode".into(), false.into());
        }
        None => {
            object.insert("experimental".into(), json!({ "full_codemode": false }));
        }
    }
    object
        .entry("agents")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or_else(|| {
            HarnessError::Protocol("OPENCODE_CONFIG_CONTENT.agents must be an object".into())
        })?
        .insert(
            BARE_AGENT.into(),
            json!({
                "system": system,
                "description": "A host system job: text only, no tools.",
                "mode": "primary",
                "hidden": true,
                "permissions": deny_all(),
            }),
        );
    let mcp = object
        .entry("mcp")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or_else(|| {
            HarnessError::Protocol("OPENCODE_CONFIG_CONTENT.mcp must be an object".into())
        })?;
    // The inherited layer's 1.x entries: switched off where they are.
    for (key, entry) in mcp.iter_mut() {
        if matches!(key.as_str(), "servers" | "timeout") {
            continue;
        }
        if let Some(entry) = entry.as_object_mut() {
            entry.insert("enabled".into(), false.into());
        }
    }
    let stub = |kind: &str, off: (&str, bool)| {
        let mut stub = if kind == "remote" {
            json!({"type": "remote", "url": "http://127.0.0.1:9/disabled"})
        } else {
            json!({"type": "local", "command": ["false"]})
        };
        stub[off.0] = off.1.into();
        stub
    };
    for server in servers.iter().filter(|server| server.legacy) {
        if !mcp.contains_key(&server.name) && !matches!(server.name.as_str(), "servers" | "timeout") {
            mcp.insert(server.name.clone(), stub(&server.kind, ("enabled", false)));
        }
    }
    let table = mcp
        .entry("servers")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or_else(|| {
            HarnessError::Protocol("OPENCODE_CONFIG_CONTENT.mcp.servers must be an object".into())
        })?;
    for entry in table.values_mut() {
        if let Some(entry) = entry.as_object_mut() {
            entry.insert("disabled".into(), true.into());
        }
    }
    for server in servers.iter().filter(|server| !server.legacy) {
        if !table.contains_key(&server.name) {
            table.insert(server.name.clone(), stub(&server.kind, ("disabled", true)));
        }
    }
    Ok(config.to_string())
}

/// The MCP servers a config document names: 2.x's `mcp.servers` table, and
/// 1.x's servers keyed straight under `mcp`.
fn mcp_servers_in(config: &Value) -> Vec<NamedServer> {
    let Some(mcp) = config.get("mcp").and_then(Value::as_object) else {
        return Vec::new();
    };
    let kind = |entry: &Value| {
        let remote = entry.get("type").and_then(Value::as_str) == Some("remote")
            || entry.get("url").is_some();
        if remote { "remote" } else { "local" }.to_owned()
    };
    let modern = mcp
        .get("servers")
        .and_then(Value::as_object)
        .into_iter()
        .flatten();
    let legacy = mcp
        .iter()
        .filter(|(key, entry)| !matches!(key.as_str(), "servers" | "timeout") && entry.is_object());
    modern
        .map(|entry| (entry, false))
        .chain(legacy.map(|entry| (entry, true)))
        .map(|((name, entry), legacy)| NamedServer { name: name.clone(), kind: kind(entry), legacy })
        .collect()
}

/// The MCP servers the user's global OpenCode config names: `OPENCODE_CONFIG`,
/// `OPENCODE_CONFIG_DIR`, and `$XDG_CONFIG_HOME/opencode` (else
/// `~/.config/opencode`), as the run's environment (else this process's)
/// sets them. A file that cannot be read or parsed names none; the server's
/// own `/api/config` is checked once it runs ([`enabled_mcp_servers`]).
fn configured_mcp_servers(run_env: &std::collections::BTreeMap<String, String>) -> Vec<NamedServer> {
    let var = |key: &str| {
        run_env
            .get(key)
            .cloned()
            .or_else(|| std::env::var(key).ok())
            .filter(|v| !v.is_empty())
    };
    const NAMES: [&str; 3] = ["config.json", "opencode.json", "opencode.jsonc"];
    let mut files: Vec<PathBuf> = Vec::new();
    if let Some(file) = var("OPENCODE_CONFIG") {
        files.push(file.into());
    }
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(dir) = var("OPENCODE_CONFIG_DIR") {
        dirs.push(dir.into());
    }
    match var("XDG_CONFIG_HOME") {
        Some(base) => dirs.push(PathBuf::from(base).join("opencode")),
        None => dirs.extend(
            crate::executable::home_dir().map(|home| home.join(".config").join("opencode")),
        ),
    }
    for dir in dirs {
        files.extend(NAMES.iter().map(|name| dir.join(name)));
    }
    let mut servers: Vec<NamedServer> = Vec::new();
    for file in files {
        let Ok(raw) = std::fs::read_to_string(&file) else {
            continue;
        };
        let Ok(config) = deser_hjson::from_str::<Value>(&raw) else {
            tracing::warn!(
                target: "zeron_harness::opencode",
                file = %file.display(),
                "could not read MCP servers from an OpenCode config"
            );
            continue;
        };
        for server in mcp_servers_in(&config) {
            if !servers.iter().any(|known| known.name == server.name && known.legacy == server.legacy) {
                servers.push(server);
            }
        }
    }
    servers
}

/// Whether one config entry of an MCP server says it is off (`Some(true)`),
/// on (`Some(false)`), or neither: 2.x's `disabled`, 1.x's `enabled`.
fn entry_disabled(entry: &Value) -> Option<bool> {
    match (entry.get("disabled"), entry.get("enabled")) {
        (Some(Value::Bool(true)), _) | (_, Some(Value::Bool(false))) => Some(true),
        (Some(Value::Bool(false)), _) | (_, Some(Value::Bool(true))) => Some(false),
        _ => None,
    }
}

/// The MCP servers a running server's `GET /api/config` leaves enabled once
/// its layers are merged, sorted. 2.0.22 answers with a list of config
/// documents (`{type, path, info}`) in the order they are merged, the inline
/// `OPENCODE_CONFIG_CONTENT` last, each with 1.x entries already folded into
/// `mcp.servers` (`enabled: true` read as `disabled: false`); else one
/// config. Every server any layer names is judged by its merged state
/// alone: the last layer that says whether it is on (`disabled`, or 1.x's
/// `enabled`, in either shape) decides, and one no layer turns off is on.
fn enabled_mcp_servers(answer: &Value) -> Vec<String> {
    let answer = answer.get("data").unwrap_or(answer);
    let documents: Vec<&Value> = match answer.as_array() {
        Some(list) => list.iter().map(|doc| doc.get("info").unwrap_or(doc)).collect(),
        None => vec![answer],
    };
    let mut merged: std::collections::BTreeMap<String, bool> = Default::default();
    for mcp in documents.into_iter().filter_map(|doc| doc.get("mcp").and_then(Value::as_object)) {
        let modern = mcp.get("servers").and_then(Value::as_object).into_iter().flatten();
        let legacy = mcp
            .iter()
            .filter(|(key, entry)| !matches!(key.as_str(), "servers" | "timeout") && entry.is_object());
        for (name, entry) in modern.chain(legacy) {
            let state = merged.entry(name.clone()).or_insert(false);
            if let Some(disabled) = entry_disabled(entry) {
                *state = disabled;
            }
        }
    }
    merged.into_iter().filter(|(_, disabled)| !disabled).map(|(name, _)| name).collect()
}

/// The access mode `request` runs with; `auto_approve` still means full
/// access.
fn access(request: &RunRequest) -> AccessMode {
    if request.auto_approve {
        AccessMode::FullAccess
    } else {
        request.access
    }
}

/// opencode's permission for changing files: `edit`, which its write and
/// patch tools fold into; their own names are kept too.
fn is_edit_permission(permission: &str) -> bool {
    matches!(
        permission,
        "edit" | "write" | "patch" | "multiedit" | "apply_patch"
    )
}

/// What a restricted mode has opencode ask before, besides file changes in
/// supervised: commands, the network, and opencode's own server API, which
/// 2.7.0 allows its Code Mode by default (`fetch("opencode:///api/...")`).
/// 2.x asks for a command as `shell`; `bash` is the older name, kept so a
/// server that still uses it asks too. Reaching outside the project
/// (`external_directory`) and a repeated identical call (`doom_loop`) are
/// opencode's own asks already.
const ASKED_PERMISSIONS: [&str; 5] = ["shell", "bash", "webfetch", "websearch", "opencode_api"];

/// Where the `plan` agent writes its plan: `~/.opencode/plan/` from 2.7.0;
/// before, `.opencode/plans/` in a repository and opencode's data directory
/// otherwise (a path relative to the worktree). `*` spans directories.
const PLAN_FILES: [&str; 2] = ["*opencode/plans/*.md", "*opencode/plan/*"];

/// opencode's hidden agents that write text and use no tool.
const TOOLLESS_AGENTS: [&str; 2] = ["title", "summary"];

/// The first version whose `experimental.tool.auto` policy is known to work
/// as [`access_config`] needs. Not sent to an older or unknown one: a config
/// it refused would lose the `ask` rules with it.
const ASK_POLICY_VERSION: semver::Version = semver::Version::new(2, 7, 0);

/// The `ask` rules a restricted `access` mode adds to the inline config.
/// opencode allows every tool by default and raises a request only for an
/// `ask` rule. Rules are ordered `{action, resource, effect}` entries, the
/// last match wins: every config layer's own first, then every layer's
/// `agents.<id>` ones. So a project's `agents.build` rules would undo ours if
/// they were said only at the top: the agents that act get them again here,
/// in the last layer.
///
/// A general `ask` also relaxes what the other built-in agents deny
/// themselves, so they get their denials back after it: `opencode_api`
/// (2.7.0) for the read-only `plan` and `explore`, and in supervised `edit`,
/// where plan asks before its plan file instead of allowing it; everything
/// for [`TOOLLESS_AGENTS`].
///
/// An agent the project defines itself is not known here. `policies` has
/// opencode ask for it too: `experimental.tool.auto: deny` turns any agent's
/// `allow` into an ask and leaves a `deny` alone. A project's own `policies`
/// come before ours and can still lift it.
fn access_config(
    inherited: Option<&str>,
    access: AccessMode,
    policies: bool,
) -> Result<String, HarnessError> {
    const ROOT: &str = "OPENCODE_CONFIG_CONTENT";
    let mut config = inline_config(inherited)?;
    let supervised = access == AccessMode::Supervised;
    let mut asked: Vec<&str> = ASKED_PERMISSIONS.to_vec();
    if supervised {
        asked.push("edit");
    }
    let object = config.as_object_mut().expect("inline config is an object");
    let rule = |action: &str, resource: &str, effect: &str| -> Value {
        json!({"action": action, "resource": resource, "effect": effect})
    };
    let asks: Vec<Value> = asked
        .iter()
        .map(|action| rule(action, "*", "ask"))
        .collect();
    rule_list(object, ROOT, "permissions")?.extend(asks.iter().cloned());
    for agent in ["build", "general", "plan", "explore"] {
        let rules = agent_permissions(object, agent)?;
        rules.extend(asks.iter().cloned());
        if matches!(agent, "build" | "general") {
            continue;
        }
        rules.push(rule("opencode_api", "*", "deny"));
        if supervised {
            rules.push(rule("edit", "*", "deny"));
            if agent == "plan" {
                rules.extend(PLAN_FILES.iter().map(|files| rule("edit", files, "ask")));
            }
        }
    }
    for agent in TOOLLESS_AGENTS {
        agent_permissions(object, agent)?.push(rule("*", "*", "deny"));
    }
    if policies {
        rule_list(object, ROOT, "policies")?.extend(
            asked
                .iter()
                .map(|action| rule("experimental.tool.auto", &format!("{action}:*"), "deny")),
        );
    }
    Ok(config.to_string())
}

/// `agents.<agent>.permissions` of an inline config, as a rule list.
fn agent_permissions<'a>(
    config: &'a mut serde_json::Map<String, Value>,
    agent: &str,
) -> Result<&'a mut Vec<Value>, HarnessError> {
    const AGENTS: &str = "OPENCODE_CONFIG_CONTENT.agents";
    let path = format!("{AGENTS}.{agent}");
    let object = |path: &str| HarnessError::Protocol(format!("{path} must be an object"));
    let owner = config
        .entry("agents")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or_else(|| object(AGENTS))?
        .entry(agent)
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or_else(|| object(&path))?;
    rule_list(owner, &path, "permissions")
}

/// `owner.<key>` as a rule list; `path` names `owner`.
fn rule_list<'a>(
    owner: &'a mut serde_json::Map<String, Value>,
    path: &str,
    key: &str,
) -> Result<&'a mut Vec<Value>, HarnessError> {
    owner
        .entry(key)
        .or_insert_with(|| json!([]))
        .as_array_mut()
        .ok_or_else(|| HarnessError::Protocol(format!("{path}.{key} must be a list")))
}

#[cfg(test)]
mod mcp_injection_tests {
    use super::*;

    #[test]
    fn mcp_configs_add_plugin_servers_beside_zeron() {
        let zeron = zeron_proto::McpServer {
            name: "zeron".into(),
            command: "/opt/zeron/zeron".into(),
            args: vec!["mcp".into()],
            env: Default::default(),
            ..Default::default()
        };
        let extra = zeron_proto::McpServer {
            name: "plugin-focus".into(),
            command: "/data/plugins/.loaded/focus/0123/bin/server".into(),
            args: vec!["--stdio".into()],
            env: [("FOCUS".to_owned(), "1".to_owned())].into_iter().collect(),
            ..Default::default()
        };
        assert_eq!(
            mcp_configs(Some("{\"model\":\"keep\"}".into()), None, &[]).unwrap(),
            Some("{\"model\":\"keep\"}".into())
        );
        let inline = mcp_configs(
            Some(r#"{"model":"keep"}"#.into()),
            Some(&zeron),
            std::slice::from_ref(&extra),
        )
        .unwrap()
        .unwrap();
        let config: Value = serde_json::from_str(&inline).unwrap();
        assert_eq!(config["model"], "keep");
        let servers = config.pointer("/mcp/servers").unwrap();
        assert_eq!(
            servers["zeron"]["command"],
            json!(["/opt/zeron/zeron", "mcp"])
        );
        let plugin = &servers["plugin-focus"];
        assert_eq!(
            plugin["command"],
            json!(["/data/plugins/.loaded/focus/0123/bin/server", "--stdio"])
        );
        assert_eq!(plugin["environment"], json!({ "FOCUS": "1" }));
        assert_eq!(plugin["type"], "local");
    }

    /// Write a scripted `opencode` (a Node script) into `dir`.
    #[cfg(unix)]
    fn script(dir: &std::path::Path, name: &str, body: &str) -> PathBuf {
        let exe = dir.join(name);
        crate::test_exec::exec_ready_source(&exe, body);
        exe
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn mcp_injection_reaches_isolated_server_processes() {
        let fixture = tempfile::tempdir().unwrap();
        let exe = script(
            fixture.path(),
            "opencode",
            r#"#!/usr/bin/env node
const http = require('node:http');
const version = '2.0.0';
if (process.argv.includes('--version')) { console.log(version); process.exit(0); }
const config = JSON.parse(process.env.OPENCODE_CONFIG_CONTENT);
const server = config.mcp.servers.zeron;
if (!server || server.command[1] !== 'mcp') throw new Error('missing MCP config');
const port = Number(process.argv[process.argv.indexOf('--port') + 1]);
http.createServer((req, res) => {
  res.setHeader('content-type', 'application/json');
  if (req.url === '/config-probe') { res.end(JSON.stringify(server)); return; }
  if (req.url === '/api/info') { res.end(JSON.stringify({version})); return; }
  res.statusCode = 404; res.end('{}');
}).listen(port, '127.0.0.1', function () { console.log(`server listening on http://127.0.0.1:${this.address().port}`); });
"#,
        );
        let first = zeron_proto::McpServer {
            name: "zeron".into(),
            command: "/path with spaces/zeron".into(),
            args: vec!["mcp".into()],
            env: [("ZERON_CHAT_ID".into(), "first".into())].into(),
            ..Default::default()
        };
        let mut second = first.clone();
        second.env.insert("ZERON_CHAT_ID".into(), "second".into());
        let mut a = Server::spawn(
            &exe,
            fixture.path().to_str(),
            Duration::from_secs(5),
            Some(&first),
        )
        .await
        .unwrap();
        let mut b = Server::spawn(
            &exe,
            fixture.path().to_str(),
            Duration::from_secs(5),
            Some(&second),
        )
        .await
        .unwrap();
        let a_config = a.get_json("/config-probe", None).await.unwrap();
        let b_config = b.get_json("/config-probe", None).await.unwrap();
        a.shutdown(Duration::from_millis(100)).await;
        b.shutdown(Duration::from_millis(100)).await;
        assert_eq!(a_config["environment"]["ZERON_CHAT_ID"], "first");
        assert_eq!(b_config["environment"]["ZERON_CHAT_ID"], "second");
        assert_eq!(
            a_config["command"],
            json!(["/path with spaces/zeron", "mcp"])
        );
    }

    /// An installed OpenCode 1.x is refused before it is launched, with what
    /// was found and how to get 2.x.
    #[cfg(unix)]
    #[tokio::test]
    async fn an_opencode_1_install_is_refused_with_the_upgrade_command() {
        let fixture = tempfile::tempdir().unwrap();
        let launched = fixture.path().join("launched");
        let exe = script(
            fixture.path(),
            "opencode",
            &format!(
                r#"#!/usr/bin/env node
if (process.argv.includes('--version')) {{ console.log('1.18.31'); process.exit(0); }}
require('node:fs').writeFileSync({launched:?}, '');
"#
            ),
        );
        let error = Server::spawn(&exe, fixture.path().to_str(), Duration::from_secs(5), None)
            .await
            .err()
            .expect("OpenCode 1.x must be refused");
        let message = error.to_string();
        assert!(
            message.contains("OpenCode 2.x is required (found 1.18.31)"),
            "{message}"
        );
        assert!(message.contains(OPENCODE_2_INSTALL), "{message}");
        assert!(!launched.exists(), "a 1.x server must never be launched");
    }

    /// When `--version` says nothing, a server that only answers the 1.x
    /// health route with a 1.x version is refused the same way, as is an
    /// attached one.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_server_answering_only_the_1x_health_route_is_refused() {
        let fixture = tempfile::tempdir().unwrap();
        let exe = script(
            fixture.path(),
            "opencode",
            r#"#!/usr/bin/env node
const http = require('node:http');
if (process.argv.includes('--version')) process.exit(1);
const port = Number(process.argv[process.argv.indexOf('--port') + 1]);
http.createServer((req, res) => {
  res.setHeader('content-type', 'application/json');
  if (req.url === '/global/health') {
    res.end(JSON.stringify({healthy: true, version: '1.19.4'})); return;
  }
  res.statusCode = 404; res.end('{}');
}).listen(port, '127.0.0.1', function () { console.log(`server listening on http://127.0.0.1:${this.address().port}`); });
"#,
        );
        let error = Server::spawn(&exe, fixture.path().to_str(), Duration::from_secs(5), None)
            .await
            .err()
            .expect("a 1.x server must be refused");
        assert!(
            error
                .to_string()
                .contains("OpenCode 2.x is required (found 1.19.4)"),
            "{error}"
        );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            loop {
                let (mut socket, _) = listener.accept().await.unwrap();
                tokio::spawn(async move {
                    let mut buf = vec![0; 4096];
                    let n = socket.read(&mut buf).await.unwrap_or(0);
                    let head = String::from_utf8_lossy(&buf[..n]);
                    let (status, body) = if head.starts_with("GET /global/health ") {
                        ("200 OK", r#"{"healthy":true,"version":"1.18.31"}"#)
                    } else {
                        ("404 Not Found", "{}")
                    };
                    let _ = socket
                        .write_all(
                            format!(
                                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\n\
                                 Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                                body.len()
                            )
                            .as_bytes(),
                        )
                        .await;
                });
            }
        });
        let harness = OpencodeHarness::new().with_base_url(base);
        let error = match harness.server(None, None).await {
            Ok(_) => panic!("an attached 1.x server must be refused"),
            Err(error) => error,
        };
        assert!(
            error
                .to_string()
                .contains("OpenCode 2.x is required (found 1.18.31)"),
            "{error}"
        );
    }

    #[test]
    fn opencodes_port_is_read_from_the_line_it_prints_as_it_listens() {
        for (line, port) in [
            ("server listening on http://127.0.0.1:42695\n", 42695),
            ("opencode server listening on http://127.0.0.1:4096/\r\n", 4096),
            ("  server listening on http://127.0.0.1:4096\n", 4096),
        ] {
            assert_eq!(port_said(line), Some(port), "{line:?}");
        }
        for line in [
            "",
            "4096",
            "server listening on http://127.0.0.1",
            "server listening on http://127.0.0.1:",
            "server listening on http://127.0.0.1:0",
            "server listening on http://127.0.0.1:70000",
            "server listening on http://0.0.0.0:4096",
            "server listening on http://192.168.1.4:4096",
            "server listening on http://localhost:4096",
            "server listening on http://[::1]:4096",
            "server listening on https://127.0.0.1:4096",
            "server listening on http://127.0.0.1:4096.example.com",
            "server listening on http://127.0.0.1:4096@example.com",
            "server listening on http://127.0.0.1:4096 or so",
            "a plugin's server listening on http://127.0.0.1:4096",
            "plugin: opencode server listening on http://127.0.0.1:4096",
            "opencode opencode server listening on http://127.0.0.1:4096",
            "my-opencode server listening on http://127.0.0.1:4096",
            "\"server listening on http://127.0.0.1:4096",
        ] {
            assert_eq!(port_said(line), None, "{line:?}");
        }
    }

    #[tokio::test]
    async fn only_a_whole_line_says_the_port_and_the_first_is_kept() {
        let read = async |printed: &[u8]| {
            let port = OnceLock::new();
            let said = tokio::sync::Notify::new();
            read_port(printed, &port, &said).await;
            // It is told either way, here that there is none to come.
            tokio::time::timeout(Duration::from_secs(30), said.notified())
                .await
                .expect("nobody is told");
            port.get().copied().expect("its end says there is none")
        };
        let line = "server listening on http://127.0.0.1:4096\n";
        assert_eq!(read(line.as_bytes()).await, Some(4096));
        // No end: it may go on (`40961`).
        assert_eq!(read(line.trim_end().as_bytes()).await, None);
        assert_eq!(read(format!("\u{1b}[0mhi\n{line}server listening on http://127.0.0.1:5000\n").as_bytes()).await, Some(4096));
        assert_eq!(read(&[b"\xff\xfe\n", line.as_bytes()].concat()).await, Some(4096));
        // One past the bound is no such line wherever it is cut, and the next is
        // read as any other.
        let bound = STDOUT_LINE as usize;
        for before in [bound - 1, bound, bound + 1, 3 * bound] {
            let long = format!("{}{line}", "x".repeat(before));
            assert_eq!(read(long.as_bytes()).await, None, "{before}");
            assert_eq!(read(format!("{long}{line}").as_bytes()).await, Some(4096), "{before}");
        }
    }

    /// A pipe nobody reads would hold the server up at its next write.
    #[tokio::test]
    async fn stdout_is_read_to_its_end_after_the_port_is_known() {
        use tokio::io::AsyncWriteExt as _;
        let (mut server, stdout) = tokio::io::duplex(64);
        let (port, said) = (Arc::new(OnceLock::new()), Arc::new(tokio::sync::Notify::new()));
        let reader = tokio::spawn({
            let (port, said) = (port.clone(), said.clone());
            async move { read_port(stdout, &port, &said).await }
        });
        tokio::time::timeout(Duration::from_secs(30), async {
            // In two writes, as a pipe may give it.
            server.write_all(b"server listening on http://127.").await.unwrap();
            server.write_all(b"0.0.1:4096\n").await.unwrap();
            said.notified().await;
            assert_eq!(port.get(), Some(&Some(4096)));
            server.write_all(&vec![b'x'; 4 * STDOUT_LINE as usize]).await.unwrap();
            drop(server);
            reader.await.unwrap();
        })
        .await
        .expect("what it prints is no longer read");
    }

    /// The server is left to choose its port, and is asked nothing, so sent no
    /// password, until it says which it chose.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_server_is_sent_nothing_before_it_says_its_port() {
        let fixture = tempfile::tempdir().unwrap();
        let exe = script(
            fixture.path(),
            "opencode",
            r#"#!/usr/bin/env node
const http = require('node:http');
if (process.argv.includes('--version')) { console.log('2.7.0'); process.exit(0); }
const args = process.argv.slice(2);
let said = false, early = 0;
http.createServer((req, res) => {
  if (!said) early++;
  res.setHeader('content-type', 'application/json');
  res.end(JSON.stringify({version: '2.7.0', args, early}));
}).listen(Number(args[args.indexOf('--port') + 1]), '127.0.0.1', function () {
  setTimeout(() => {
    said = true;
    console.log(`server listening on http://127.0.0.1:${this.address().port}`);
  }, 700);
});
"#,
        );
        let mut server = Server::spawn(&exe, fixture.path().to_str(), Duration::from_secs(30), None)
            .await
            .unwrap();
        let seen = server.get_json("/seen", None).await.unwrap();
        let port: u16 = server.base.rsplit(':').next().unwrap().parse().unwrap();
        assert!(crate::agent_ports::reserved().contains(&port));
        server.shutdown(Duration::from_millis(100)).await;
        assert_eq!(seen["args"], json!(["serve", "--port", "0", "--hostname", "127.0.0.1"]));
        assert_eq!(seen["early"], 0);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_server_that_never_says_its_port_is_given_up_on() {
        let fixture = tempfile::tempdir().unwrap();
        let exe = script(
            fixture.path(),
            "opencode",
            r#"#!/usr/bin/env node
if (process.argv.includes('--version')) { console.log('2.7.0'); process.exit(0); }
console.log('server listening on http://0.0.0.0:4096');
setInterval(() => {}, 1000);
"#,
        );
        let error = Server::spawn(&exe, fixture.path().to_str(), Duration::from_millis(500), None)
            .await
            .err()
            .expect("it never said its port");
        assert!(error.to_string().contains("never said which port"), "{error}");
    }

    /// One that closes its stdout will never say its port: it is given up on
    /// then, and where it exited, by how.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_server_that_closes_its_stdout_with_no_port_is_given_up_on_at_once() {
        for (ends, says) in [
            ("setInterval(() => {}, 1000);", "closed its output before it said which port"),
            ("setTimeout(() => { console.error('no room'); process.exit(3); }, 100);", "no room"),
        ] {
            let fixture = tempfile::tempdir().unwrap();
            let exe = script(
                fixture.path(),
                "opencode",
                &format!(
                    r#"#!/usr/bin/env node
if (process.argv.includes('--version')) {{ console.log('2.7.0'); process.exit(0); }}
require('node:fs').closeSync(1);
{ends}
"#
                ),
            );
            let spawned = Server::spawn(&exe, fixture.path().to_str(), Duration::from_secs(600), None);
            let error = tokio::time::timeout(Duration::from_secs(60), spawned)
                .await
                .expect("it was waited for")
                .err()
                .expect("it never said its port");
            assert!(error.to_string().contains(says), "{error}");
        }
    }

    /// A server that exits leaves its port to any program, which here answers as
    /// it would. Nothing more is sent there, and it is no server of ours: not
    /// where it exits between two health routes, nor behind the one that
    /// answers, as ready or as refusing our password.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_server_that_exits_while_it_is_asked_is_not_taken_for_ready() {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
        // There, and not only waiting to be reaped.
        fn running(pid: i32) -> bool {
            if cfg!(target_os = "linux") {
                return std::fs::read_to_string(format!("/proc/{pid}/stat"))
                    .is_ok_and(|stat| !stat.contains(") Z ") && !stat.contains(") X "));
            }
            let asked = std::process::Command::new("ps")
                .args(["-o", "stat=", "-p", &pid.to_string()])
                .output()
                .unwrap();
            let state = String::from_utf8_lossy(&asked.stdout);
            !state.trim().is_empty() && !state.trim().starts_with('Z')
        }
        for answer in ["404 Not Found", "200 OK", "401 Unauthorized"] {
            let fixture = tempfile::tempdir().unwrap();
            // The program that has its port: it answers once the server, told to
            // end by the first request, is gone.
            let other = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = other.local_addr().unwrap().port();
            let (end, pid) = (fixture.path().join("end"), fixture.path().join("pid"));
            let exe = script(
                fixture.path(),
                "opencode",
                &format!(
                    r#"#!/usr/bin/env node
const fs = require('node:fs');
if (process.argv.includes('--version')) process.exit(1);
fs.writeFileSync({pid:?}, String(process.pid));
console.log('server listening on http://127.0.0.1:{port}');
setInterval(() => {{ if (fs.existsSync({end:?})) {{ console.error('out of memory'); process.exit(7); }} }}, 10);
"#
                ),
            );
            let requests = Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let answering = tokio::spawn({
                let requests = requests.clone();
                async move {
                    while let Ok((mut socket, _)) = other.accept().await {
                        let mut request = [0u8; 4096];
                        if !matches!(socket.read(&mut request).await, Ok(n) if n > 0) {
                            continue;
                        }
                        requests.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        std::fs::write(&end, "").unwrap();
                        let pid: i32 = std::fs::read_to_string(&pid).unwrap().parse().unwrap();
                        while running(pid) {
                            tokio::time::sleep(Duration::from_millis(5)).await;
                        }
                        // Its last threads too: only then can it be reaped.
                        tokio::time::sleep(Duration::from_millis(100)).await;
                        let body = r#"{"version":"2.7.0"}"#;
                        let head = format!(
                            "HTTP/1.1 {answer}\r\nContent-Type: application/json\r\n\
                             Content-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = socket.write_all(format!("{head}{body}").as_bytes()).await;
                    }
                }
            });
            let spawned = Server::spawn(&exe, fixture.path().to_str(), Duration::from_secs(600), None);
            let error = tokio::time::timeout(Duration::from_secs(60), spawned)
                .await
                .expect("it was waited for")
                .err()
                .expect("another program was taken for it");
            answering.abort();
            assert!(error.to_string().contains("out of memory"), "{answer}: {error}");
            assert_eq!(requests.load(std::sync::atomic::Ordering::SeqCst), 1, "{answer}");
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn startup_retries_a_port_taken_before_bind() {
        let fixture = tempfile::tempdir().unwrap();
        // The first launch finds its port taken, the way Node reports it: the
        // EADDRINUSE line, then more stack than the stderr tail keeps.
        let exe = script(
            fixture.path(),
            "opencode",
            r#"#!/usr/bin/env node
const fs = require('node:fs');
const http = require('node:http');
if (process.argv.includes('--version')) { console.log('2.0.20'); process.exit(0); }
const raced = require('node:path').join(__dirname, 'raced');
if (!fs.existsSync(raced)) {
  fs.writeFileSync(raced, '');
  console.error('Error: listen EADDRINUSE: address already in use 127.0.0.1:1');
  for (let i = 0; i < 12; i++) console.error(`    at frame${i} (node:net:${i})`);
  process.exit(1);
}
const port = Number(process.argv[process.argv.indexOf('--port') + 1]);
http.createServer((req, res) => {
  res.setHeader('content-type', 'application/json');
  res.end(JSON.stringify({version: '2.0.20'}));
}).listen(port, '127.0.0.1', function () { console.log(`opencode server listening on http://127.0.0.1:${this.address().port}`); });
"#,
        );
        let mut server = Server::spawn(&exe, fixture.path().to_str(), Duration::from_secs(5), None)
            .await
            .unwrap();
        server.shutdown(Duration::from_millis(100)).await;
        assert!(fixture.path().join("raced").exists());
    }

    /// `--version` failing (a probe that timed out or printed no version)
    /// no longer costs the Zeron MCP server or a restricted mode's rules:
    /// there is only the 2.x config shape, and the readiness probe still
    /// refuses a 1.x server.
    #[cfg(unix)]
    #[tokio::test]
    async fn unknown_version_still_injects_mcp_and_permission_rules() {
        let fixture = tempfile::tempdir().unwrap();
        let exe = script(
            fixture.path(),
            "opencode",
            r#"#!/usr/bin/env node
const http = require('node:http');
if (process.argv.includes('--version')) process.exit(1);
const config = process.env.OPENCODE_CONFIG_CONTENT ?? null;
const port = Number(process.argv[process.argv.indexOf('--port') + 1]);
http.createServer((req, res) => {
  res.setHeader('content-type', 'application/json');
  if (req.url === '/config-probe') { res.end(JSON.stringify({config})); return; }
  if (req.url === '/api/info') { res.end(JSON.stringify({version: '2.0.20'})); return; }
  res.statusCode = 404; res.end('{}');
}).listen(port, '127.0.0.1', function () { console.log(`server listening on http://127.0.0.1:${this.address().port}`); });
"#,
        );
        let mcp = zeron_proto::McpServer {
            name: "zeron".into(),
            command: "zeron".into(),
            args: vec!["mcp".into()],
            env: Default::default(),
            ..Default::default()
        };
        for access in [AccessMode::FullAccess, AccessMode::Supervised] {
            let mut server = Server::spawn_with_env(
                &exe,
                fixture.path().to_str(),
                Duration::from_secs(5),
                Some(&mcp),
                &Default::default(),
                access,
            )
            .await
            .expect("an unknown version must not fail the run");
            let probe = server.get_json("/config-probe", None).await.unwrap();
            server.shutdown(Duration::from_millis(100)).await;
            let config: Value = serde_json::from_str(probe["config"].as_str().unwrap()).unwrap();
            assert_eq!(
                config["mcp"]["servers"]["zeron"]["command"],
                json!(["zeron", "mcp"])
            );
            let asks_shell = config["permissions"].as_array().is_some_and(|rules| {
                rules.contains(&json!({"action": "shell", "resource": "*", "effect": "ask"}))
            });
            assert_eq!(asks_shell, access == AccessMode::Supervised, "{config}");
        }
    }

    /// A restricted mode's rules reach the server with no MCP server to
    /// inject, merged into the run environment's inline config.
    #[cfg(unix)]
    #[tokio::test]
    async fn restricted_access_injects_permission_rules() {
        // Only 2.7.0 and later get the policies that bind other agents too.
        for (version, policies) in [("2.1.2", false), ("2.7.0", true)] {
            restricted_access_injects(version, policies).await;
        }
    }

    #[cfg(unix)]
    async fn restricted_access_injects(version: &str, policies: bool) {
        let fixture = tempfile::tempdir().unwrap();
        std::fs::write(fixture.path().join("version"), version).unwrap();
        let exe = script(
            fixture.path(),
            "opencode",
            r#"#!/usr/bin/env node
const http = require('node:http');
const version = require('node:fs').readFileSync(`${__dirname}/version`, 'utf8');
if (process.argv.includes('--version')) { console.log(version); process.exit(0); }
const config = process.env.OPENCODE_CONFIG_CONTENT ?? null;
const port = Number(process.argv[process.argv.indexOf('--port') + 1]);
http.createServer((req, res) => {
  res.setHeader('content-type', 'application/json');
  if (req.url === '/config-probe') { res.end(JSON.stringify({config})); return; }
  if (req.url === '/api/info') { res.end(JSON.stringify({version})); return; }
  res.statusCode = 404; res.end('{}');
}).listen(port, '127.0.0.1', function () { console.log(`server listening on http://127.0.0.1:${this.address().port}`); });
"#,
        );
        let run_env = [(
            "OPENCODE_CONFIG_CONTENT".to_owned(),
            r#"{"model": "keep"}"#.to_owned(),
        )]
        .into();
        for access in AccessMode::ALL {
            let mut server = Server::spawn_with_env(
                &exe,
                fixture.path().to_str(),
                Duration::from_secs(5),
                None,
                &run_env,
                access,
            )
            .await
            .unwrap();
            let probe = server.get_json("/config-probe", None).await.unwrap();
            server.shutdown(Duration::from_millis(100)).await;
            let config: Value = serde_json::from_str(probe["config"].as_str().unwrap()).unwrap();
            assert_eq!(config["model"], "keep");
            let restricted = access != AccessMode::FullAccess;
            assert_eq!(config.get("policies").is_some(), policies && restricted);
            let asked = |action: &str| {
                config["permissions"].as_array().is_some_and(|rules| {
                    rules.contains(&json!({"action": action, "resource": "*", "effect": "ask"}))
                })
            };
            match access {
                // Full access passes the run's config through untouched.
                AccessMode::FullAccess => assert_eq!(config, json!({"model": "keep"})),
                AccessMode::AutoAcceptEdits => {
                    assert_eq!((asked("edit"), asked("shell")), (false, true))
                }
                AccessMode::Supervised => assert_eq!((asked("edit"), asked("shell")), (true, true)),
                AccessMode::Auto => unreachable!("OpenCode has no auto mode to offer"),
            }
        }
    }

    /// A freshly installed binary's first `--version` outlasts the shared
    /// 2s probe (OS malware scan). That cached failure used to fail every
    /// run; the cold retry must still find 2.x and inject the MCP config.
    #[cfg(unix)]
    #[tokio::test]
    async fn cold_first_version_probe_still_injects_mcp() {
        let fixture = tempfile::tempdir().unwrap();
        let warmed = fixture.path().join("warmed");
        let exe = script(
            fixture.path(),
            "opencode",
            &format!(
                r#"#!/usr/bin/env node
const fs = require('node:fs');
const http = require('node:http');
if (process.argv.includes('--version')) {{
  const cold = !fs.existsSync({warmed:?});
  fs.writeFileSync({warmed:?}, '');
  setTimeout(() => {{ console.log('opencode v2.0.20'); process.exit(0); }}, cold ? 3000 : 0);
}} else {{
  const config = JSON.parse(process.env.OPENCODE_CONFIG_CONTENT);
  const auth = {{
    password: process.env.OPENCODE_PASSWORD,
    legacy: process.env.OPENCODE_SERVER_PASSWORD,
  }};
  const port = Number(process.argv[process.argv.indexOf('--port') + 1]);
  http.createServer((req, res) => {{
    res.setHeader('content-type', 'application/json');
    if (req.url === '/config-probe') {{
      res.end(JSON.stringify({{server: config.mcp.servers.zeron, auth}})); return;
    }}
    if (req.url === '/api/info') {{ res.end(JSON.stringify({{version: '2.0.20'}})); return; }}
    res.statusCode = 404; res.end('{{}}');
  }}).listen(port, '127.0.0.1', function () {{ console.log(`server listening on http://127.0.0.1:${{this.address().port}}`); }});
}}
"#
            ),
        );
        let mcp = zeron_proto::McpServer {
            name: "zeron".into(),
            command: "zeron".into(),
            args: vec!["mcp".into()],
            env: Default::default(),
            ..Default::default()
        };
        for _ in 0..2 {
            let mut server = Server::spawn(
                &exe,
                fixture.path().to_str(),
                Duration::from_secs(10),
                Some(&mcp),
            )
            .await
            .expect("a slow first --version must not fail the run");
            let probe = server.get_json("/config-probe", None).await.unwrap();
            server.shutdown(Duration::from_millis(100)).await;
            assert_eq!(probe["server"]["command"], json!(["zeron", "mcp"]));
            // 2.x reads OPENCODE_PASSWORD first: both must carry ours.
            assert!(probe["auth"]["password"].is_string());
            assert_eq!(probe["auth"]["password"], probe["auth"]["legacy"]);
        }
    }

    #[test]
    fn mcp_injection_preserves_config_and_scopes_identity() {
        let mut mcp = zeron_proto::McpServer {
            name: "zeron".into(),
            command: "/path with spaces/zeron".into(),
            args: vec!["mcp".into()],
            env: [("ZERON_CHAT_ID".into(), "first".into())].into(),
            ..Default::default()
        };
        let inherited = r#"{"model":"keep", "mcp":{"servers":{"user":{"type":"remote","url":"https://example.test"}}}}"#;
        let first: Value =
            serde_json::from_str(&mcp_config(Some(inherited), &mcp).unwrap()).unwrap();
        mcp.env.insert("ZERON_CHAT_ID".into(), "second".into());
        let second: Value =
            serde_json::from_str(&mcp_config(Some(inherited), &mcp).unwrap()).unwrap();
        assert_eq!(first["model"], "keep");
        let servers = first.pointer("/mcp/servers").unwrap();
        assert_eq!(servers["user"]["url"], "https://example.test");
        assert_eq!(
            servers["zeron"]["command"],
            json!(["/path with spaces/zeron", "mcp"])
        );
        assert_eq!(servers["zeron"]["environment"]["ZERON_CHAT_ID"], "first");
        assert_eq!(
            second.pointer("/mcp/servers").unwrap()["zeron"]["environment"]["ZERON_CHAT_ID"],
            "second"
        );
        assert_eq!(servers["zeron"]["disabled"], false);
        assert!(servers["zeron"].get("enabled").is_none());
        for invalid in ["[]", "{", r#"{"mcp":false}"#, r#"{"mcp":{"servers":1}}"#] {
            assert!(mcp_config(Some(invalid), &mcp).is_err(), "{invalid}");
        }
    }

    /// A server with an address is OpenCode's own to reach, with the run's
    /// headers and no OAuth looked for; the host's marks in `env` are never
    /// written. Code Mode off is said of it as of any other.
    #[test]
    fn a_server_at_an_address_is_a_remote_one() {
        let pill = zeron_proto::McpServer {
            name: "pill".into(),
            env: [("ZERON_CHAT_ID".to_owned(), "chat-1".to_owned())].into(),
            url: Some("http://127.0.0.1:4711/mcp".into()),
            headers: [("Authorization".to_owned(), "Bearer tk".to_owned())].into(),
            ..Default::default()
        };
        let written = |inherited: Option<&str>| -> Value {
            let config: Value = serde_json::from_str(&mcp_config(inherited, &pill).unwrap()).unwrap();
            config["mcp"]["servers"]["pill"].clone()
        };
        let mut remote = json!({
            "type": "remote",
            "url": "http://127.0.0.1:4711/mcp",
            "headers": { "Authorization": "Bearer tk" },
            "oauth": false,
            "disabled": false,
        });
        assert_eq!(written(None), remote);
        remote["codemode"] = json!(false);
        assert_eq!(written(Some(r#"{"experimental":{"full_codemode":false}}"#)), remote);
    }
}

#[cfg(test)]
mod bare_tests {
    use super::*;

    fn request(env: &[(&str, &str)]) -> RunRequest {
        RunRequest {
            prompt: "/init please".into(),
            prompt_prefix: None,
            harness: None,
            model: None,
            reasoning: None,
            model_options: Default::default(),
            cwd: "/tmp".into(),
            sandbox: zeron_proto::SandboxLevel::DangerFullAccess,
            auto_approve: true,
            access: AccessMode::FullAccess,
            plan: true,
            resume: Some("ses_old".into()),
            attachments: vec![],
            worktree: None,
            mcp: Some(zeron_proto::McpServer {
                name: "zeron".into(),
                command: "zeron".into(),
                args: vec!["mcp".into()],
                env: Default::default(),
                ..Default::default()
            }),
            extra_mcp: vec![],
            env: env
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
            bare_system_prompt: Some("You clean up dictation.".into()),
        }
    }

    /// Code Mode rides the run's inline layer: on by default
    /// (`experimental.full_codemode: true`, servers left to their default),
    /// off at the host's word (`full_codemode: false` and `codemode: false`
    /// on every server named there and every one the run adds), every other
    /// key kept; a bare job's layer is never touched.
    #[test]
    fn code_mode_is_switched_in_the_runs_inline_config() {
        let inherited = r#"{"model":"keep","experimental":{"other":1},"mcp":{"servers":{"mine":{"type":"local","command":["x"]}}}}"#;
        let mut on = request(&[("OPENCODE_CONFIG_CONTENT", inherited)]);
        on.bare_system_prompt = None;
        with_code_mode(&mut on).unwrap();
        let config: Value = serde_json::from_str(&on.env["OPENCODE_CONFIG_CONTENT"]).unwrap();
        assert_eq!(config["experimental"], json!({"other": 1, "full_codemode": true}));
        assert_eq!(config["model"], "keep");
        assert!(config["mcp"]["servers"]["mine"].get("codemode").is_none(), "on: the server's own default");
        let added: Value = serde_json::from_str(&mcp_config(Some(&on.env["OPENCODE_CONFIG_CONTENT"]), on.mcp.as_ref().unwrap()).unwrap()).unwrap();
        assert!(added["mcp"]["servers"]["zeron"].get("codemode").is_none());

        let mut off = request(&[("OPENCODE_CONFIG_CONTENT", inherited), (crate::CODE_MODE_ENV, "0")]);
        off.bare_system_prompt = None;
        with_code_mode(&mut off).unwrap();
        let config: Value = serde_json::from_str(&off.env["OPENCODE_CONFIG_CONTENT"]).unwrap();
        assert_eq!(config["experimental"]["full_codemode"], json!(false));
        assert_eq!(config["mcp"]["servers"]["mine"]["codemode"], json!(false));
        assert_eq!(config["mcp"]["servers"]["mine"]["command"], json!(["x"]));
        let added: Value = serde_json::from_str(&mcp_config(Some(&off.env["OPENCODE_CONFIG_CONTENT"]), off.mcp.as_ref().unwrap()).unwrap()).unwrap();
        assert_eq!(added["mcp"]["servers"]["zeron"]["codemode"], json!(false), "a server the run adds says so too");

        let mut fresh = request(&[]);
        fresh.bare_system_prompt = None;
        with_code_mode(&mut fresh).unwrap();
        let config: Value = serde_json::from_str(&fresh.env["OPENCODE_CONFIG_CONTENT"]).unwrap();
        assert_eq!(config["experimental"]["full_codemode"], json!(true), "no layer before: one made");

        let mut odd = request(&[("OPENCODE_CONFIG_CONTENT", r#"{"experimental":true}"#)]);
        odd.bare_system_prompt = None;
        let before = odd.env.clone();
        with_code_mode(&mut odd).unwrap();
        assert_eq!(odd.env, before, "a shape it does not know: left as it is");

        let mut bare = request(&[("OPENCODE_CONFIG_CONTENT", inherited)]);
        let before = bare.env.clone();
        with_code_mode(&mut bare).unwrap();
        assert_eq!(bare.env, before, "a bare job's layer is bare_config's alone");

        let harness = OpencodeHarness::new();
        let mut plain = request(&[]);
        plain.bare_system_prompt = None;
        let mut switched = request(&[(crate::CODE_MODE_ENV, "0")]);
        switched.bare_system_prompt = None;
        assert!(!harness.same_runtime(&plain, &switched), "turning it off is a new server");
    }

    /// The host's folders of skills ([`crate::EXTRA_SKILL_DIRS_ENV`]) join
    /// the run's inline `skills` after what it names already, each once;
    /// a bare job's keeps none; a change of them is a new server.
    #[test]
    fn a_hosts_folders_of_skills_join_the_runs_inline_config() {
        let dirs = "/data/threads/thr_1/.pill-skills/.opencode/skills\nnot-whole\n/data/threads/thr_1/.pill-skills/.opencode/skills";
        let mut run = request(&[(crate::EXTRA_SKILL_DIRS_ENV, dirs), ("OPENCODE_CONFIG_CONTENT", r#"{"model":"keep","skills":["/mine"]}"#)]);
        run.bare_system_prompt = None;
        with_extra_skill_dirs(&mut run).unwrap();
        let config: Value = serde_json::from_str(&run.env["OPENCODE_CONFIG_CONTENT"]).unwrap();
        assert_eq!(config["skills"], json!(["/mine", "/data/threads/thr_1/.pill-skills/.opencode/skills"]));
        assert_eq!(config["model"], "keep");
        with_extra_skill_dirs(&mut run).unwrap();
        let again: Value = serde_json::from_str(&run.env["OPENCODE_CONFIG_CONTENT"]).unwrap();
        assert_eq!(again["skills"].as_array().unwrap().len(), 2, "each once");
        let mut fresh = request(&[(crate::EXTRA_SKILL_DIRS_ENV, dirs)]);
        fresh.bare_system_prompt = None;
        with_extra_skill_dirs(&mut fresh).unwrap();
        let config: Value = serde_json::from_str(&fresh.env["OPENCODE_CONFIG_CONTENT"]).unwrap();
        assert_eq!(config["skills"], json!(["/data/threads/thr_1/.pill-skills/.opencode/skills"]));
        let mut none = request(&[]);
        none.bare_system_prompt = None;
        let before = none.env.clone();
        with_extra_skill_dirs(&mut none).unwrap();
        assert_eq!(none.env, before, "none named: as it was");
        let mut odd = request(&[(crate::EXTRA_SKILL_DIRS_ENV, dirs), ("OPENCODE_CONFIG_CONTENT", r#"{"skills":{"paths":["/mine"]}}"#)]);
        odd.bare_system_prompt = None;
        let before = odd.env.clone();
        with_extra_skill_dirs(&mut odd).unwrap();
        assert_eq!(odd.env, before, "skills of a shape it does not know: left as they are, and the run goes on");
        let mut bare = request(&[(crate::EXTRA_SKILL_DIRS_ENV, dirs)]);
        bare_request(&mut bare).unwrap();
        let config: Value = serde_json::from_str(&bare.env["OPENCODE_CONFIG_CONTENT"]).unwrap();
        assert_eq!(config["skills"], json!([]), "a bare job's: none");
        let harness = OpencodeHarness::new();
        let plain = request(&[]);
        let skilled = request(&[(crate::EXTRA_SKILL_DIRS_ENV, dirs)]);
        assert!(!harness.same_runtime(&plain, &skilled) && !harness.reconfigures_in_place(&plain, &skilled));
    }

    #[test]
    fn a_bare_config_denies_everything_and_switches_every_server_off() {
        let inherited = r#"{"model":"keep","mcp":{"servers":{"inline":{"type":"local","command":["x"]}}}}"#;
        let named = |name: &str, kind: &str, legacy: bool| NamedServer { name: name.into(), kind: kind.into(), legacy };
        let servers = vec![
            named("betterstack", "remote", false),
            named("dia", "local", false),
            named("old", "remote", true),
        ];
        let config: Value =
            serde_json::from_str(&bare_config(Some(inherited), "SYS", &servers).unwrap()).unwrap();
        assert_eq!(config["model"], "keep");
        let deny = json!({"action": "*", "resource": "*", "effect": "deny"});
        assert_eq!(config["permissions"].as_array().unwrap().last(), Some(&deny));
        let agent = &config["agents"][BARE_AGENT];
        assert_eq!(agent["system"], "SYS");
        assert_eq!(agent["mode"], "primary");
        assert_eq!(agent["permissions"], json!([deny]));
        assert_eq!(config["instructions"], json!([]));
        assert_eq!(config["skills"], json!([]));
        let table = &config["mcp"]["servers"];
        assert_eq!(table.as_object().unwrap().len(), 3);
        for name in ["inline", "betterstack", "dia"] {
            assert_eq!(table[name]["disabled"], true, "{name}");
        }
        assert_eq!(table["betterstack"]["type"], "remote");
        assert_eq!(table["dia"]["type"], "local");
        assert_eq!(table["inline"]["command"], json!(["x"]));
        // A 1.x server is switched off in its own shape.
        assert_eq!(config["mcp"]["old"], json!({"type": "remote", "url": "http://127.0.0.1:9/disabled", "enabled": false}));
        // ...and so is one the inherited layer names that way.
        let inherited = r#"{"mcp":{"mine":{"type":"local","command":["m"],"enabled":true}}}"#;
        let config: Value = serde_json::from_str(&bare_config(Some(inherited), "SYS", &[]).unwrap()).unwrap();
        assert_eq!(config["mcp"]["mine"]["enabled"], false);
        assert_eq!(config["mcp"]["mine"]["command"], json!(["m"]));
        // Code Mode is pinned off for a system job, whatever the layer said.
        assert_eq!(config["experimental"], json!({"full_codemode": false}));
        let on = r#"{"experimental":{"full_codemode":true,"other":1}}"#;
        let config: Value = serde_json::from_str(&bare_config(Some(on), "SYS", &[]).unwrap()).unwrap();
        assert_eq!(config["experimental"], json!({"full_codemode": false, "other": 1}));
        let odd = r#"{"experimental":true}"#;
        let config: Value = serde_json::from_str(&bare_config(Some(odd), "SYS", &[]).unwrap()).unwrap();
        assert_eq!(config["experimental"], json!({"full_codemode": false}));
    }

    #[test]
    fn a_bare_request_names_the_users_global_servers_and_skips_project_config() {
        let home = tempfile::tempdir().unwrap();
        let dir = home.path().join("opencode");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("opencode.jsonc"),
            r#"{
              // the user's servers
              "mcp": {
                "servers": {
                  "betterstack": {"type": "remote", "url": "https://mcp.example"},
                  "dia": {"type": "local", "command": ["dia-mcp"]}
                },
                "legacy": {"type": "local", "command": ["old"]}
              }
            }"#,
        )
        .unwrap();
        let mut request = request(&[("XDG_CONFIG_HOME", home.path().to_str().unwrap())]);
        bare_request(&mut request).unwrap();
        assert!(request.mcp.is_none() && request.extra_mcp.is_empty());
        assert!(request.resume.is_none() && !request.auto_approve && !request.plan);
        assert_eq!(request.access, AccessMode::Supervised);
        assert_eq!(request.prompt, "/init please");
        assert_eq!(request.env["OPENCODE_DISABLE_PROJECT_CONFIG"], "1");
        let inline = &request.env["OPENCODE_CONFIG_CONTENT"];
        let config: Value = serde_json::from_str(inline).unwrap();
        for name in ["betterstack", "dia"] {
            assert_eq!(config["mcp"]["servers"][name]["disabled"], true, "{name} not disabled: {inline}");
        }
        assert_eq!(config["mcp"]["legacy"]["enabled"], false, "a 1.x server, in its shape: {inline}");
        assert!(config["mcp"]["servers"].get("legacy").is_none(), "{inline}");
        assert_eq!(config["agents"][BARE_AGENT]["system"], "You clean up dictation.");
    }

    #[test]
    fn a_server_left_enabled_once_the_layers_merge_fails_a_bare_run() {
        // `GET /api/config` as OpenCode 2.0.22 answered it live for a user
        // layer with a 1.x `{"enabled": true}` server and a 2.x one, under
        // an inline layer switching both off: documents in merge order, the
        // inline one last, 1.x entries folded into `mcp.servers`.
        let live = json!([
            {"type": "document", "path": "/x/opencode/opencode.json", "info": {"mcp": {"servers": {
                "legacyone": {"type": "local", "command": ["false"], "disabled": false},
                "modernone": {"type": "local", "command": ["false"]}
            }}}},
            {"type": "directory", "path": "/x/opencode"},
            {"type": "document", "info": {"mcp": {"servers": {
                "legacyone": {"type": "local", "command": ["false"], "disabled": true},
                "modernone": {"type": "local", "command": ["false"], "disabled": true}
            }}}}
        ]);
        assert!(enabled_mcp_servers(&live).is_empty());
        // Without the inline layer both are on.
        let user_only = json!([live[0].clone()]);
        assert_eq!(enabled_mcp_servers(&user_only), vec!["legacyone", "modernone"]);
        // A 1.x `enabled: true` is on, even where a 2.x entry of another
        // layer (or the same name in the other shape) never turns it off.
        let legacy_on = json!([
            {"info": {"mcp": {"github": {"type": "local", "command": ["g"], "enabled": true}}}},
            {"info": {"mcp": {"servers": {"other": {"type": "local", "command": ["o"], "disabled": true}}}}}
        ]);
        assert_eq!(enabled_mcp_servers(&legacy_on), vec!["github"]);
        // A 1.x `enabled: false` is off; a 2.x `disabled: true` is off.
        let off = json!([
            {"info": {"mcp": {"a": {"type": "local", "command": ["a"], "enabled": false},
                              "servers": {"b": {"type": "remote", "url": "https://b", "disabled": true}}}}}
        ]);
        assert!(enabled_mcp_servers(&off).is_empty());
        // A later layer turning one on again wins.
        let again = json!([
            {"info": {"mcp": {"servers": {"c": {"type": "local", "command": ["c"], "disabled": true}}}}},
            {"info": {"mcp": {"c": {"type": "local", "command": ["c"], "enabled": true}}}}
        ]);
        assert_eq!(enabled_mcp_servers(&again), vec!["c"]);
        assert!(enabled_mcp_servers(&json!({"model": "x"})).is_empty());
        assert_eq!(enabled_mcp_servers(&json!({"data": {"mcp": {"servers": {"d": {}}}}})), vec!["d"], "one config");
    }
}
