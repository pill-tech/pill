//! Native Pi JSONL RPC driver. See PROTOCOL.md for the legacy ACK barrier.
mod catalog;
/// A provider's name as people say it (`openai-codex` → Codex), for every
/// agent that reaches models through several providers.
pub(crate) use catalog::provider_name;
mod history;
mod mcp;
mod normalize;
mod rpc;
mod sessions;
mod ui;

use crate::{
    Harness, HarnessError, RunControls,
    process::{Command, Stdio, owned::Child},
    watchdog::{ExternalHolds, HumanWaits, TurnWatchdog, WatchdogConfig, WatchdogTrigger},
};
use async_trait::async_trait;
use futures::{StreamExt, stream::BoxStream};
use normalize::{Normalizer, string};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::sync::mpsc;
use zeron_proto::{AgentEvent, HarnessId, Model, ReasoningLevel, RunRequest, SteeringMode};

/// Bound on silence while a state query (`get_state`, `get_entries`) a
/// turn's end waits on is outstanding. Pi answers them at once even mid-run,
/// but its stdout is one ordered stream: the answer can sit behind a burst of
/// streaming frames. So every frame Pi sends restarts this bound, and only
/// this long with nothing at all from Pi is a wedged process, which fails
/// the run instead of leaving it Working forever.
const STATE_QUERY_TIMEOUT: Duration = Duration::from_secs(15);
/// Hard ceiling on waiting for a state query's answer, however busy Pi keeps
/// its stdout meanwhile. Restarted only by an answer: a Pi that streams
/// forever yet never answers still fails the run cleanly at this bound.
const STATE_QUERY_CAP: Duration = Duration::from_secs(90);
/// Frames still read once STATE_QUERY_CAP has passed, while input stays
/// ready, before the cap is enforced anyway. Ready input goes first, so an
/// answer queued when the cap passed is still read; but a Pi flooding its
/// stdout with no gap would never let the cap's timer be polled. This is
/// more than the transport holds queued (256 frames and a pipe's buffer).
const STATE_QUERY_CAP_DRAIN: usize = 4096;
/// Bound on the overflow backstop's own `compact` (a model call that
/// summarizes the conversation). Past it the run ends with the overflow
/// error that started the backstop instead of staying Working.
const OVERFLOW_COMPACT_TIMEOUT: Duration = Duration::from_secs(600);
/// Overflow backstops one turn may run. Each after the first needs a
/// productive model step since the last compaction; the cap bounds a turn
/// that keeps outgrowing its context one step after every compaction.
const OVERFLOW_BACKSTOPS_PER_TURN: u32 = 3;
/// What the overflow backstop sends once its compaction is done. Pi keeps
/// the turn's input in its history; like Pi's own overflow recovery (which
/// continues the run with no new input), this only asks the model to go on,
/// with no attachments, so the task is neither restated nor redone.
const OVERFLOW_CONTINUE_NUDGE: &str = "The conversation was compacted because the last request went over the model's context limit. Continue where you left off; don't redo work that's already done.";
/// Bound on applying a mid-session model or thinking change (several
/// queries, one of which lists the available models).
const CONFIGURE_TIMEOUT: Duration = Duration::from_secs(30);
/// How long an idle Pi may hold queued input before the turn settles as it
/// stands. Pi starts queued input at once; input it leaves queued while idle
/// has no settle event coming, so the barrier is re-polled until this bound.
const IDLE_QUEUE_TIMEOUT: Duration = Duration::from_secs(15);
const IDLE_QUEUE_POLL: Duration = Duration::from_millis(250);
/// The note shown when a stored session can no longer be reopened, the same
/// words as ACP's. No session id or raw error: those go to the log.
const LOST_CONTEXT_NOTICE: &str = "Pi couldn't restore the earlier session, so this reply starts a new one without the conversation so far";

pub struct PiHarness {
    models_cache: crate::catalog::Catalog,
    workspace_commands: crate::skills::CommandDiscovery,
    session_store: Option<PathBuf>,
    agent_dir: Option<PathBuf>,
    executable: Option<PathBuf>,
    interrupt_grace: Duration,
    kill_grace: Duration,
    idle_queue_timeout: Duration,
    state_query_timeout: Duration,
    state_query_cap: Duration,
    overflow_compact_timeout: Duration,
    /// The mid-turn watchdog's bounds (see [`crate::watchdog`]), before the
    /// environment's overrides.
    watchdog: WatchdogConfig,
}
impl Default for PiHarness {
    fn default() -> Self {
        Self {
            executable: None,
            session_store: None,
            agent_dir: None,
            models_cache: Default::default(),
            workspace_commands: Default::default(),
            interrupt_grace: Duration::from_secs(2),
            kill_grace: Duration::from_secs(3),
            idle_queue_timeout: IDLE_QUEUE_TIMEOUT,
            state_query_timeout: STATE_QUERY_TIMEOUT,
            state_query_cap: STATE_QUERY_CAP,
            overflow_compact_timeout: OVERFLOW_COMPACT_TIMEOUT,
            watchdog: WatchdogConfig::default(),
        }
    }
}
impl PiHarness {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn with_executable(mut self, path: impl Into<PathBuf>) -> Self {
        self.executable = Some(path.into());
        self
    }
    pub fn with_session_store(mut self, path: impl Into<PathBuf>) -> Self {
        self.session_store = Some(path.into());
        self
    }
    /// Pi's settings/credentials directory (`PI_CODING_AGENT_DIR`) for the
    /// child and for Zeron's own reads of it; defaults to the inherited one.
    pub fn with_agent_dir(mut self, path: impl Into<PathBuf>) -> Self {
        self.agent_dir = Some(path.into());
        self
    }
    pub fn with_graces(mut self, interrupt: Duration, kill: Duration) -> Self {
        self.interrupt_grace = interrupt;
        self.kill_grace = kill;
        self
    }
    /// Tune the idle-with-queued-input bound (tests shrink it; default 15s).
    #[doc(hidden)]
    pub fn with_idle_queue_timeout(mut self, timeout: Duration) -> Self {
        self.idle_queue_timeout = timeout;
        self
    }
    /// Tune the state-query silence bound and its hard cap (tests shrink
    /// them; defaults 15s and 90s, see STATE_QUERY_TIMEOUT / STATE_QUERY_CAP).
    #[doc(hidden)]
    pub fn with_state_query_timeouts(mut self, silence: Duration, cap: Duration) -> Self {
        self.state_query_timeout = silence;
        self.state_query_cap = cap;
        self
    }
    /// Tune the overflow backstop's compaction bound (tests shrink it;
    /// default 10 minutes, see OVERFLOW_COMPACT_TIMEOUT).
    #[doc(hidden)]
    pub fn with_overflow_compact_timeout(mut self, timeout: Duration) -> Self {
        self.overflow_compact_timeout = timeout;
        self
    }
    /// The mid-turn watchdog's idle bound, with the tiers it implies
    /// ([`WatchdogConfig::from_idle`]); `None` turns the watchdog off.
    /// `ZERON_HARNESS_TURN_SILENCE_MS` still overrides it.
    pub fn with_turn_silence(mut self, bound: Option<Duration>) -> Self {
        self.watchdog = WatchdogConfig::from_idle(bound);
        self
    }
    /// The mid-turn watchdog's bounds, tier by tier (see
    /// [`crate::watchdog`]). The environment's overrides still apply.
    pub fn with_turn_watchdog(mut self, config: WatchdogConfig) -> Self {
        self.watchdog = config;
        self
    }
    /// The watchdog's keepalive-only (stalled) bound; `None` turns that
    /// tier off.
    pub fn with_stalled_timeout(mut self, bound: Option<Duration>) -> Self {
        self.watchdog = self.watchdog.with_stalled(bound);
        self
    }
    pub fn resolve_executable(&self) -> Result<PathBuf, HarnessError> {
        if let Some(path) = self
            .executable
            .clone()
            .or_else(|| std::env::var_os("PI_EXECUTABLE").map(PathBuf::from))
        {
            return crate::executable::validate_native_override(&path);
        }
        let home = crate::executable::home_or_current_dir();
        crate::executable::find_on_paths(
            "pi",
            vec![
                home.join(".local/bin/pi"),
                home.join(".npm-global/bin/pi"),
                PathBuf::from("/opt/homebrew/bin/pi"),
                PathBuf::from("/usr/local/bin/pi"),
            ],
        )
        .ok_or_else(|| {
            HarnessError::NotInstalled(
                "Pi CLI: install Pi or set PI_EXECUTABLE (the pi-acp adapter is not used)".into(),
            )
        })
    }
    async fn probe(&self, cwd: &Path, models: bool) -> Result<Value, HarnessError> {
        let mut process = self.spawn(
            cwd,
            &["--no-session".into()],
            None,
            &[],
            &Default::default(),
            false,
            false,
        )?;
        let (mut tx, rx) = tokio::sync::oneshot::channel();
        let grace = self.kill_grace;
        tokio::spawn(async move {
            let result = tokio::select! {
                result=tokio::time::timeout(Duration::from_secs(60),async {
                    if models {Ok(serde_json::to_value(catalog::models(&mut process).await?).unwrap())}
                    else {process.query(json!({"type":"get_commands"}),&mut vec![]).await}
                })=>result.unwrap_or_else(|_|Err(HarnessError::Protocol("Pi discovery timed out".into()))),
                _=tx.closed()=>Err(HarnessError::Protocol("Pi discovery cancelled".into())),
            };
            process.shutdown(grace).await;
            let _ = tx.send(result);
        });
        rx.await
            .map_err(|_| HarnessError::Protocol("Pi discovery task failed".into()))?
    }
    #[allow(clippy::too_many_arguments)]
    fn spawn(
        &self,
        cwd: &Path,
        args: &[String],
        mcp: Option<&zeron_proto::McpServer>,
        extra_mcp: &[zeron_proto::McpServer],
        run_env: &std::collections::BTreeMap<String, String>,
        repair_history: bool,
        code_mode: bool,
    ) -> Result<Process, HarnessError> {
        let exe = crate::executable_in(run_env, "PI_EXECUTABLE").unwrap_or_else(|| self.resolve_executable())?;
        if self.executable.is_none()
            && let Some(version) = version_of(&exe)
            && version < semver::Version::new(0, 85, 1)
        {
            return Err(HarnessError::Protocol(format!(
                "Pi {version} is unsupported; update Pi to 0.85.1 or newer"
            )));
        }
        let mut cmd = Command::new(&exe);
        // Process group plus the same env scrubbing the ACP launch applied.
        crate::process::owned::configure(&mut cmd);
        crate::compose_child_path(&mut cmd, &exe);
        if let Some(dir) = &self.agent_dir {
            cmd.env("PI_CODING_AGENT_DIR", dir);
        }
        crate::apply_run_env(&mut cmd, run_env);
        cmd.args(["--mode", "rpc", "--no-themes"])
            .args(args)
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let scratch = self::mcp::configure_all(&mut cmd, mcp, extra_mcp, code_mode)?;
        // Every conversation's requests go out repaired ([`history`]); a
        // bare job or a probe has no history to repair.
        let history = repair_history
            .then(|| self::history::configure(&mut cmd))
            .transpose()?;
        let child = crate::process::spawn_agent(&mut cmd).map_err(|e| {
            crate::executable::spawn_error(e, Some(cwd), || crate::executable::binary_hint(&exe))
        })?;
        let mut child = Child::new(child);
        let tail = crate::StderrTail::default();
        let mut lines = crate::lossy_lines::lossy_lines(child.stderr.take().expect("piped stderr"));
        let stderr = tail.clone();
        let stderr_task = tokio::spawn(async move {
            while let Ok(Some(line)) = lines.next_line().await {
                // The MCP bridge's own reports (B101: a failed handshake it
                // recovers from) reach the node log, not only the tail.
                if line.starts_with("zeron-pi:") {
                    tracing::warn!(target: "zeron_harness::pi", "{line}");
                }
                stderr.push(&line);
            }
            stderr.close();
        });
        let transport = rpc::Transport::new(
            child.stdin.take().expect("piped stdin"),
            child.stdout.take().expect("piped stdout"),
        );
        Ok(Process {
            child,
            _scratch: scratch,
            _history: history,
            transport,
            tail,
            stderr_task,
            dialogs: Default::default(),
            exit_deadline: None,
            _system: None,
        })
    }
}
struct Process {
    child: Child,
    _scratch: Option<crate::scratch::ScratchDir>,
    _history: Option<crate::scratch::ScratchDir>,
    transport: rpc::Transport,
    tail: crate::StderrTail,
    stderr_task: tokio::task::JoinHandle<()>,
    dialogs: ui::Dialogs,
    exit_deadline: Option<tokio::time::Instant>,
    /// A bare run's system prompt's file ([`system_prompt_file`]): removed
    /// with the process, after its child (dropped first) is gone.
    _system: Option<crate::scratch::ScratchDir>,
}
impl Drop for Process {
    fn drop(&mut self) {
        self.stderr_task.abort();
    }
}
impl Process {
    async fn next(&mut self) -> Result<Value, HarnessError> {
        loop {
            tokio::select! {
                // Drain buffered output before reporting process death. A descendant
                // may retain stdout, so EOF alone cannot govern liveness.
                biased;
                _ = async {
                    match self.exit_deadline {
                        Some(deadline) => tokio::time::sleep_until(deadline).await,
                        None => std::future::pending().await,
                    }
                } => return Err(HarnessError::Protocol("Pi exited".into())),
                status = self.child.wait(), if self.exit_deadline.is_none() => {
                    status?;
                    self.exit_deadline = Some(tokio::time::Instant::now() + crate::EXIT_DRAIN_TIMEOUT);
                }
                frame = self.transport.incoming.recv() => return frame.unwrap_or_else(|| Err(HarnessError::Protocol("Pi disconnected".into()))),
            }
        }
    }
    async fn query(
        &mut self,
        command: Value,
        backlog: &mut Vec<Value>,
    ) -> Result<Value, HarnessError> {
        self.try_query(command, backlog).await?
    }
    /// [`Self::query`], keeping Pi's own refusal (the inner `Err`) apart
    /// from a broken process or pipe (the outer `Err`).
    async fn try_query(
        &mut self,
        command: Value,
        backlog: &mut Vec<Value>,
    ) -> Result<Result<Value, HarnessError>, HarnessError> {
        let id = self.transport.client.request(command)?;
        loop {
            let frame = self.next().await?;
            if frame["type"] == "response" && frame["id"] == id {
                return Ok(response_data(frame));
            }
            if frame["type"] == "extension_ui_request" {
                self.dialogs.request(self.transport.client.clone(), &frame);
            } else {
                backlog.push(frame);
            }
        }
    }
    async fn shutdown(&mut self, grace: Duration) {
        self.dialogs.cancel(&self.transport.client);
        self.transport.close_input_for_teardown();
        self.child.shutdown(grace).await;
    }
}
/// The first Pi with `--no-mcp` (1.0.4). Earlier ones ship MCP as a
/// built-in extension, which `--no-extensions` already leaves out (0.99.0).
const PI_NO_MCP: semver::Version = semver::Version::new(1, 0, 4);

/// The version of the Pi at `exe`: read off a Pill node's managed wrapper,
/// which says the version that was installed and answered, so a fresh
/// machine's first run starts no `pi --version` before its Pi (Node.js, and
/// Pi's modules, loaded for nothing); any other Pi is asked, once.
pub(crate) fn version_of(exe: &Path) -> Option<semver::Version> {
    crate::executable::managed_version(exe, "pi").or_else(|| crate::executable::binary_version(exe))
}

/// The arguments of a bare run (a host's system job): the file at `system`
/// as the whole system prompt ([`system_prompt_file`]), no session file, no
/// tools (built-in, extension or MCP), no extensions, skills, prompt
/// templates or context files (`AGENTS.md`, `CLAUDE.md`), and no
/// project-local files. Every flag but `--no-mcp` is in Pi 0.85.1, the
/// oldest this driver runs; `--no-mcp` rides a Pi known to have it, or one
/// whose version is unknown. `extension`: the one extension named explicitly
/// ([`gateway_extension`]: the host's model provider), which
/// `--no-extensions` still loads and `--no-tools` leaves without a tool.
///
/// The system prompt's words never ride the arguments, which every local
/// user reads (`ps`): Pi reads `--system-prompt <value>` as the contents of
/// the file at `value` wherever that path exists (`resolvePromptInput` in
/// its resource loader, read in 0.85.1 and 1.5.2 alike), and the path is
/// all the arguments carry.
fn bare_args(system: &Path, version: Option<&semver::Version>, extension: Option<&Path>) -> Vec<String> {
    let mut args: Vec<String> = [
        "--no-session",
        "--no-tools",
        "--no-extensions",
        "--no-skills",
        "--no-prompt-templates",
        "--no-context-files",
        "--no-approve",
    ]
    .map(str::to_owned)
    .into();
    if version.is_none_or(|version| *version >= PI_NO_MCP) {
        args.push("--no-mcp".into());
    }
    if let Some(extension) = extension {
        args.extend(["--extension".to_owned(), extension.to_string_lossy().into_owned()]);
    }
    args.extend(["--system-prompt".to_owned(), system.to_string_lossy().into_owned()]);
    args
}

/// A bare run's system prompt written to a file of its own, `system.md`
/// (0600, created new) in a folder of its own (0700, [`crate::scratch`]),
/// for [`bare_args`]: the folder goes with the run's process
/// ([`Process::_system`]), however the run ends.
fn system_prompt_file(system: &str) -> Result<(crate::scratch::ScratchDir, PathBuf), HarnessError> {
    use std::io::Write;
    let dir = crate::scratch::ScratchDir::new("pi-system").map_err(HarnessError::Io)?;
    let path = dir.path().join("system.md");
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&path).map_err(HarnessError::Io)?;
    file.write_all(system.as_bytes()).map_err(HarnessError::Io)?;
    Ok((dir, path))
}

/// Pi's own modifier adding its Code Mode tool to `defaultTools` (`+`
/// adds a tool to the ones Pi has by default).
const CODE_MODE_TOOL: &str = "+codemode";

/// Pi's own modifier taking its Code Mode tool out of `defaultTools` (`-`
/// removes it). Never an empty list: Pi 1.10 reads `[]` as no tools at all,
/// not its defaults (`resolveDefaultTools`), so off is said as a removal.
const NO_CODE_MODE_TOOL: &str = "-codemode";

/// `body`, Pi's `settings.json` (None: no file yet), with Code Mode turned
/// `on` or off: on, `+codemode` in `defaultTools` (the array made where
/// there is none, a `-codemode` taken out) and `codemode`
/// `{mode: "on", inlineBudget: 0}` (no tool listed in the system prompt: a
/// script finds them); off, `-codemode` in `defaultTools` in place of any
/// `+codemode` (so Pi's own tools stay: read, bash, edit, write) and
/// `codemode.mode` taken out (Pi's schema knows only `on` and `only`).
/// Every other key, and every other key of `codemode`, kept. `Ok(None)`:
/// already so. `Err`: a body that is not a JSON object, or a `defaultTools`
/// or `codemode` of another shape, left for Pi's own reading.
fn code_mode_settings(body: Option<&str>, on: bool) -> Result<Option<String>, String> {
    let before: Value = match body.map(str::trim).filter(|body| !body.is_empty()) {
        Some(body) => serde_json::from_str(body).map_err(|err| format!("not JSON: {err}"))?,
        None => json!({}),
    };
    let mut doc = before.clone();
    let settings = doc.as_object_mut().ok_or("not a JSON object")?;
    let (wanted, unwanted) = if on { (CODE_MODE_TOOL, NO_CODE_MODE_TOOL) } else { (NO_CODE_MODE_TOOL, CODE_MODE_TOOL) };
    match settings.get_mut("defaultTools") {
        Some(Value::Array(tools)) => {
            tools.retain(|tool| tool.as_str() != Some(unwanted));
            if !tools.iter().any(|tool| tool.as_str() == Some(wanted)) {
                tools.push(json!(wanted));
            }
        }
        None => {
            settings.insert("defaultTools".into(), json!([wanted]));
        }
        Some(_) => return Err("`defaultTools` is not an array".into()),
    }
    if on {
        let codemode = settings.entry("codemode").or_insert_with(|| json!({}));
        let codemode = codemode.as_object_mut().ok_or("`codemode` is not an object")?;
        codemode.insert("mode".into(), json!("on"));
        codemode.insert("inlineBudget".into(), json!(0));
    } else if let Some(codemode) = settings.get_mut("codemode") {
        // Off wins over any mode, `only` included: the tool is gone.
        codemode.as_object_mut().ok_or("`codemode` is not an object")?.remove("mode");
    }
    if doc == before && body.is_some() {
        return Ok(None);
    }
    let mut out = serde_json::to_string_pretty(&doc).map_err(|err| err.to_string())?;
    out.push('\n');
    Ok(Some(out))
}

/// Code Mode turned on or off in the `settings.json` of the run's own Pi
/// agent folder `dir` ([`code_mode_settings`]), written whole in its place
/// (a file beside it, renamed over it) and only where it changes. One that
/// cannot be read or changed is left as it is, and said in the log: Code
/// Mode never keeps a run from starting.
fn write_code_mode_settings(dir: &Path, on: bool) {
    let path = dir.join("settings.json");
    let body = match std::fs::read_to_string(&path) {
        Ok(body) => Some(body),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
        Err(err) => {
            tracing::warn!(target: "zeron_harness::pi", file = %path.display(), "Pi's settings could not be read: Code Mode left as it is: {err}");
            return;
        }
    };
    let next = match code_mode_settings(body.as_deref(), on) {
        Ok(Some(next)) => next,
        Ok(None) => return,
        Err(why) => {
            tracing::warn!(target: "zeron_harness::pi", file = %path.display(), "Pi's settings left as they are: Code Mode not switched: {why}");
            return;
        }
    };
    let written = std::fs::create_dir_all(dir).and_then(|()| {
        let staged = dir.join(format!(".settings.json.{}.{}.tmp", std::process::id(), uuid::Uuid::new_v4().simple()));
        std::fs::write(&staged, next.as_bytes()).and_then(|()| std::fs::rename(&staged, &path)).inspect_err(|_| {
            let _ = std::fs::remove_file(&staged);
        })
    });
    if let Err(err) = written {
        tracing::warn!(target: "zeron_harness::pi", file = %path.display(), "Pi's settings could not be written: Code Mode not switched: {err}");
    }
}

/// How long a bare standby's Pi may take to start and answer its
/// bootstrap ([`PiStandby`]).
const STANDBY_SETUP: Duration = Duration::from_secs(60);

/// The host's model-provider extension for a bare run through its gateway:
/// `{PI_CODING_AGENT_DIR}/extensions/pill.ts`, where the run's env names a
/// gateway (`PILL_MODELS_AT`) and the file is there. Its model is named
/// `pill/<model>`, a provider only that extension registers, so with
/// discovery off (`--no-extensions`) it is named to Pi explicitly. Run with
/// no tool server of the host's (`PILL_TOOLS_AT`/`PILL_TOOLS_KEY` empty), it
/// registers the provider alone.
fn gateway_extension(env: &std::collections::BTreeMap<String, String>) -> Option<std::path::PathBuf> {
    env.get("PILL_MODELS_AT").filter(|at| !at.trim().is_empty())?;
    let dir = env.get("PI_CODING_AGENT_DIR").filter(|dir| !dir.trim().is_empty())?;
    let path = Path::new(dir).join("extensions").join("pill.ts");
    path.is_file().then_some(path)
}

/// Pi's thinking levels, lowest first.
const PI_THINKING: &[&str] = &[
    "off", "minimal", "low", "medium", "high", "xhigh", "max", "ultra", "persistent",
];

/// The level Pi is set to for `desired`, of the `levels` it offers for the
/// model: the highest offered at or below it, else the lowest offered above
/// it, never a level the model does not offer. `off` only when asked, or
/// when it is the one level offered. `ultracode` is `xhigh`, as the other
/// harnesses read it; a level of no known name is the highest.
fn thinking_level(desired: &str, levels: &[String]) -> Option<&'static str> {
    let desired = if desired == "ultracode" { "xhigh" } else { desired };
    let rank = PI_THINKING
        .iter()
        .position(|s| *s == desired)
        .unwrap_or(PI_THINKING.len() - 1);
    let offered = |s: &&&str| levels.iter().any(|v| v == **s);
    let on = |s: &&&str| rank == 0 || **s != "off";
    PI_THINKING[..=rank]
        .iter()
        .rev()
        .filter(on)
        .find(offered)
        .or_else(|| PI_THINKING[rank + 1..].iter().find(offered))
        .or_else(|| PI_THINKING[..=rank].iter().rev().find(offered))
        .copied()
}

/// Whether `request` picks a thinking level (an effort, or thinking off).
fn thinking_selected(request: &RunRequest) -> bool {
    request.reasoning.is_some()
        || request
            .model_options
            .get("pi_thinking")
            .is_some_and(|v| v == "off")
}
fn response_data(frame: Value) -> Result<Value, HarnessError> {
    if frame["success"] == true {
        Ok(frame["data"].clone())
    } else {
        Err(HarnessError::Protocol(format!(
            "Pi {}: {}",
            string(&frame, "command"),
            frame["error"].as_str().unwrap_or("command failed")
        )))
    }
}
#[async_trait]
impl Harness for PiHarness {
    fn id(&self) -> HarnessId {
        HarnessId::Pi
    }
    fn display_name(&self) -> &str {
        "Pi"
    }
    fn supports_steering(&self) -> bool {
        true
    }
    fn steering_mode(&self) -> SteeringMode {
        SteeringMode::StepBoundary
    }
    fn reasoning_levels(&self) -> &[ReasoningLevel] {
        &[]
    }
    fn installed(&self) -> bool {
        self.resolve_executable().is_ok()
    }
    fn executable_path(&self) -> Option<PathBuf> {
        self.resolve_executable().ok()
    }
    fn deterministic_turn_end(&self) -> bool {
        true
    }
    /// `set_model` and `set_thinking_level` change the live process. Clearing
    /// either back to the default cannot be expressed that way.
    fn reconfigures_in_place(&self, live: &RunRequest, next: &RunRequest) -> bool {
        let model = |r: &RunRequest| r.model.as_deref().filter(|m| *m != "default").is_some();
        live.cwd == next.cwd
            && (model(next) || !model(live))
            && (thinking_selected(next) || !thinking_selected(live))
            // The folders passed at launch (`--skill`) are fixed then.
            && crate::extra_skill_dirs(live) == crate::extra_skill_dirs(next)
            // So is Code Mode: in its settings and its MCP bridge.
            && crate::code_mode(live) == crate::code_mode(next)
    }
    async fn models(&self) -> Result<Vec<Model>, HarnessError> {
        Ok(self.model_catalog(false).await?.models)
    }
    fn model_context(&self) -> Result<Option<crate::ModelContext>, HarnessError> {
        let root = sessions::agent_dir(self.agent_dir.clone());
        crate::model_context::context(
            HarnessId::Pi,
            &self.resolve_executable()?,
            &[root.join("models.json"), root.join("settings.json")],
        )
        .map(Some)
    }
    async fn model_catalog(&self, force: bool) -> Result<crate::ModelCatalog, HarnessError> {
        self.models_cache
            .get_with_timeout(
                force,
                Duration::from_secs(65),
                || Ok(self.model_context()?.expect("Pi model context").key()),
                || async {
                    let value = self.probe(&std::env::current_dir()?, true).await?;
                    serde_json::from_value(value).map_err(|e| HarnessError::Protocol(e.to_string()))
                },
            )
            .await
    }
    async fn commands(&self) -> Result<Vec<zeron_proto::SlashCommand>, HarnessError> {
        self.commands_for(&std::env::current_dir()?).await
    }
    async fn commands_for(
        &self,
        cwd: &Path,
    ) -> Result<Vec<zeron_proto::SlashCommand>, HarnessError> {
        self.workspace_commands
            .get(cwd, async {
                Ok(catalog::commands(&self.probe(cwd, false).await?))
            })
            .await
    }
    async fn skills(
        &self,
        cwd: &Path,
    ) -> Result<Option<Vec<zeron_proto::invocation::Skill>>, HarnessError> {
        let mut skills = crate::skills::discover(HarnessId::Pi, cwd).await?;
        let commands = self.commands_for(cwd).await?;
        crate::skills::attach_advertised_commands(HarnessId::Pi, &mut skills, &commands);
        Ok(Some(skills))
    }
    fn fallback_models(&self) -> Vec<Model> {
        vec![Model {
            default: false,
            id: "default".into(),
            label: "Pi default".into(),
            provider: None,
            description: Some("Model configured in Pi".into()),
            reasoning_levels: vec![],
            options: vec![],
        }]
    }
    async fn run(
        &self,
        request: RunRequest,
        controls: RunControls,
    ) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
        let mut request = request;
        let store = self.store_for(&request.env);
        let mut lost_context = None;
        let process = if request.bare_system_prompt.is_some() {
            // A host's system job: see [`bare_args`].
            crate::strip_for_bare_run(&mut request);
            self.spawn_bare(&request)?
        } else {
            let mut args = match &request.resume {
                Some(id) => match store.resume_args(id, Path::new(&request.cwd)) {
                    Ok(args) => args,
                    // Like every other harness, a session that can no longer be
                    // reopened starts fresh with a visible notice. Failing instead
                    // would strand the chat: the engine resumes the same id forever.
                    // The notice says what it means for the reply; the session id
                    // and the store's error stay in the log.
                    Err(error) => {
                        tracing::warn!(
                            target: "zeron_harness::pi",
                            session = %id,
                            "Pi session restore failed (starting fresh): {error}"
                        );
                        lost_context = Some(LOST_CONTEXT_NOTICE.to_owned());
                        vec![]
                    }
                },
                None => vec![],
            };
            if lost_context.is_some() {
                request.resume = None;
            }
            // The host's folders of skills beside the working folder's, loaded
            // as Pi loads its own (`--skill`, [`crate::EXTRA_SKILL_DIRS_ENV`]).
            // Never for a bare run.
            for dir in crate::extra_skill_dirs(&request) {
                args.extend(["--skill".to_owned(), dir]);
            }
            // Code Mode as the host says ([`crate::CODE_MODE_ENV`]): in the
            // run's own Pi settings, and in how its MCP tools are offered.
            // Never for a bare run, which has no tools at all.
            let code_mode = crate::code_mode(&request);
            if let Some(dir) = self.run_agent_dir(&request.env) {
                write_code_mode_settings(&dir, code_mode);
            }
            self.spawn(
                Path::new(&request.cwd),
                &args,
                request.mcp.as_ref(),
                &request.extra_mcp,
                &request.env,
                true,
                code_mode,
            )?
        };
        let (tx, rx) = mpsc::channel(256);
        let runner = self.runner(store, process, tx, request, lost_context);
        tokio::spawn(drive(runner, controls, self.interrupt_grace, self.kill_grace));
        Ok(
            futures::stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|v| (v, rx)) })
                .boxed(),
        )
    }

    /// A host's system job's Pi started now, bare, as [`Self::run`] would
    /// start it ([`bare_args`], its system prompt in its own file), and
    /// bootstrapped: its model and thinking level set, its commands and
    /// state read. No `prompt` line is written: nothing reaches the model
    /// until [`PiStandby`] is asked. Only a bare system job.
    async fn open_bare(&self, mut request: RunRequest) -> Result<Option<Box<dyn crate::BareStandby>>, HarnessError> {
        if request.bare_system_prompt.is_none() {
            return Ok(None);
        }
        crate::strip_for_bare_run(&mut request);
        request.prompt.clear();
        let process = self.spawn_bare(&request)?;
        let store = self.store_for(&request.env);
        let (tx, rx) = mpsc::channel(256);
        let mut runner = self.runner(store, process, tx, request, None);
        let mut backlog = vec![];
        match tokio::time::timeout(STANDBY_SETUP, runner.bootstrap(&mut backlog)).await {
            Ok(Ok(state)) => runner.prepared = Some((state, backlog)),
            Ok(Err(error)) => {
                runner.process.shutdown(self.kill_grace).await;
                return Err(error);
            }
            Err(_) => {
                runner.process.shutdown(self.kill_grace).await;
                return Err(HarnessError::Protocol(format!(
                    "Pi's bare process was not ready within {}s",
                    STANDBY_SETUP.as_secs()
                )));
            }
        }
        Ok(Some(Box::new(PiStandby {
            inner: std::sync::Mutex::new(Some(PiReady {
                runner,
                rx,
                interrupt_grace: self.interrupt_grace,
                kill_grace: self.kill_grace,
                lease: None,
            })),
        })))
    }
}

/// The host's mark (in [`RunRequest::env`]) naming the folder this run's Pi
/// keeps its sessions in, where that is not one of its home's: a thread's VM is
/// replaced and its sessions move to the next one's folder, so the path one was
/// remembered by leads nowhere. Read by this driver alone
/// ([`crate::DRIVER_MARKS`]).
pub const SESSIONS_AT_ENV: &str = "ZERON_PI_SESSIONS_AT";

impl PiHarness {
    /// The session store for a run: in the agent folder its Pi is started
    /// with ([`Self::run_agent_dir`]), so the pointers it writes, and the
    /// sessions and settings it reads, are that run's own and never the
    /// person's `~/.pi/agent` when the run's home is an isolated one.
    fn store_for(&self, env: &std::collections::BTreeMap<String, String>) -> sessions::Store {
        sessions::Store::new(self.session_store.clone(), self.run_agent_dir(env))
            .with_sessions_at(env.get(SESSIONS_AT_ENV).filter(|at| !at.trim().is_empty()).map(PathBuf::from))
    }
    /// The `PI_CODING_AGENT_DIR` a run's Pi sees: the run's own (the node's
    /// isolated `<home>/agent`, applied over [`Self::with_agent_dir`] by
    /// [`crate::apply_run_env`]), else the harness's; `None` leaves it to the
    /// inherited one ([`sessions::agent_dir`]). A blank value names none.
    fn run_agent_dir(&self, env: &std::collections::BTreeMap<String, String>) -> Option<PathBuf> {
        env.get("PI_CODING_AGENT_DIR")
            .filter(|dir| !dir.trim().is_empty())
            .map(PathBuf::from)
            .or_else(|| self.agent_dir.clone())
    }

    /// A bare run's process ([`bare_args`]): its system prompt in a file of
    /// its own ([`system_prompt_file`]), which goes with the process, and
    /// no history to repair. `request` is stripped already.
    fn spawn_bare(&self, request: &RunRequest) -> Result<Process, HarnessError> {
        let version = if self.executable.is_none() {
            let exe = crate::executable_in(&request.env, "PI_EXECUTABLE").unwrap_or_else(|| self.resolve_executable())?;
            version_of(&exe)
        } else {
            None
        };
        let extension = gateway_extension(&request.env);
        let (dir, file) = system_prompt_file(crate::bare_system_prompt(request))?;
        let args = bare_args(&file, version.as_ref(), extension.as_deref());
        let mut process = self.spawn(
            Path::new(&request.cwd),
            &args,
            request.mcp.as_ref(),
            &request.extra_mcp,
            &request.env,
            false,
            false,
        )?;
        process._system = Some(dir);
        Ok(process)
    }

    /// The run's driver over `process`, its events to `tx`.
    fn runner(
        &self,
        store: sessions::Store,
        process: Process,
        tx: mpsc::Sender<Result<AgentEvent, HarnessError>>,
        request: RunRequest,
        lost_context: Option<String>,
    ) -> Runner {
        // The MCP tools the bridge registers by their bare names: shown as
        // their server's tools (`normalize::bare_tools`).
        let bare_named = normalize::bare_tools(request.mcp.iter().chain(request.extra_mcp.iter()));
        Runner {
            store,
            interrupted: false,
            extension_commands: HashSet::new(),
            auto_compaction: true,
            initial_pending: true,
            deliveries: VecDeque::new(),
            native_queue: Vec::new(),
            queued: VecDeque::new(),
            process,
            tx,
            request,
            norm: Normalizer::with_bare(bare_named),
            active: true,
            epoch: 0,
            pending: HashMap::new(),
            session: String::new(),
            assistant: uuid::Uuid::new_v4().to_string(),
            lost_context,
            recheck_state: false,
            state_deadline: None,
            state_cap: None,
            frames_past_cap: 0,
            state_query_timeout: self.state_query_timeout,
            state_query_cap: self.state_query_cap,
            turn_opened_by_input: false,
            overflow: OverflowBackstop::default(),
            overflow_compact_timeout: self.overflow_compact_timeout,
            idle_queue_timeout: self.idle_queue_timeout,
            idle_queue_deadline: None,
            idle_poll: None,
            prepared: None,
            watchdog: TurnWatchdog::new(WatchdogConfig::resolve(self.watchdog)),
            waits: HumanWaits::default(),
            compacting_since: None,
        }
    }
}

/// A run driven to its end on its own task: its turn (and steers) until it
/// settles, is interrupted, or nobody reads it any longer; then its process
/// shut down, and only after that its execution lease let go.
async fn drive(mut runner: Runner, controls: RunControls, interrupt_grace: Duration, kill_grace: Duration) {
    let bare = runner.request.bare_system_prompt.is_some();
    // The lease lives through shutdown even if the consumer drops its stream.
    let RunControls {
        realtime: _,
        execution_lease: _lease,
        request_input,
        mut steering,
        interrupt,
        turn: _,
    } = controls;
    // A bare run asks nobody: with no input every dialog (an
    // extension's confirm, select or input) is cancelled.
    if !bare {
        runner.process.dialogs.input = Some(runner.waits.wrap(request_input));
    }
    let consumer = runner.tx.clone();
    let result = tokio::select! {
        result=runner.run(&mut steering)=>result,
        _=interrupt.cancelled()=>{ runner.interrupt(interrupt_grace).await; Ok(()) },
        _=consumer.closed()=>Ok(()),
    };
    if let Err(error) = result {
        // The first symptom of a crash is usually the pipe's ("Pi
        // stdout closed", EPIPE), racing the exit itself: give the exit
        // and the stderr tail a moment so the message names the crash.
        let status =
            tokio::time::timeout(crate::EXIT_DRAIN_TIMEOUT, runner.process.child.wait())
                .await
                .ok()
                .and_then(Result::ok);
        if status.is_some() {
            runner.process.tail.wait_closed().await;
        }
        runner.norm.error = Some(if status.is_some() {
            crate::crash_message("Pi", status, &runner.process.tail)
        } else {
            error.to_string()
        });
    }
    runner.process.shutdown(kill_grace).await;
    let _ = runner.finish().await;
}

/// Pi's [`crate::BareStandby`]: a bare `pi --mode rpc` ([`bare_args`], its
/// system prompt in its own 0600 file, never on its arguments) bootstrapped
/// as a run's start bootstraps it (model, thinking level, commands, state:
/// RPC queries Pi answers itself) and holding no `prompt` line, so it
/// spends nothing while it waits. Asked once: the one `prompt` line is
/// written and its turn streamed; the process and its system prompt's file
/// go with the turn. Dropped unasked, they go at once.
struct PiStandby {
    inner: std::sync::Mutex<Option<PiReady>>,
}

struct PiReady {
    runner: Runner,
    rx: mpsc::Receiver<Result<AgentEvent, HarnessError>>,
    interrupt_grace: Duration,
    kill_grace: Duration,
    /// Held until its process is reaped ([`crate::BareStandby::hold_lease`]).
    lease: Option<crate::ExecutionLease>,
}

impl PiStandby {
    fn take(&self) -> Option<PiReady> {
        self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take()
    }
}

#[async_trait]
impl crate::BareStandby for PiStandby {
    fn is_alive(&self) -> bool {
        let mut inner = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        inner.as_mut().is_some_and(|ready| matches!(ready.runner.process.child.try_wait(), Ok(None)))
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
        if !matches!(ready.runner.process.child.try_wait(), Ok(None)) {
            // Its process ended on its own: the host runs the job cold.
            reap_pi_standby(ready);
            return Err(HarnessError::Protocol("the standby's pi process had already ended".into()));
        }
        ready.runner.request.prompt = prompt;
        let PiReady { runner, rx, interrupt_grace, kill_grace, lease } = ready;
        // The run holds the lease from here until its process is reaped.
        let mut controls = controls;
        if controls.execution_lease.is_none() {
            controls.execution_lease = lease;
        }
        tokio::spawn(drive(runner, controls, interrupt_grace, kill_grace));
        Ok(crate::ending_at_done(
            futures::stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|v| (v, rx)) }).boxed(),
        ))
    }
}

impl Drop for PiStandby {
    fn drop(&mut self) {
        if let Some(ready) = self.take() {
            reap_pi_standby(ready);
        }
    }
}

/// A standby never asked, or found dead: its process ended and reaped, then
/// its system prompt's file removed, then its lease let go. Off the
/// caller's thread where a runtime is there to run it; at once (its group
/// killed as its child drops, its file removed) where not.
fn reap_pi_standby(ready: PiReady) {
    let PiReady { mut runner, kill_grace, lease, .. } = ready;
    match tokio::runtime::Handle::try_current() {
        Ok(handle) => {
            handle.spawn(async move {
                runner.process.shutdown(kill_grace).await;
                drop(runner);
                // Only now may an update swap the CLI.
                drop(lease);
            });
        }
        Err(_) => {
            drop(runner);
            drop(lease);
        }
    }
}
#[derive(Clone)]
enum Pending {
    Prompt(u64),
    Barrier(u64),
    Command(u64),
    EmptyEntries(u64, String),
    EmptyState(u64, String, bool),
    /// The `compact` of the running context-overflow backstop.
    OverflowCompact(u64),
}
impl Pending {
    /// A state query the turn's end waits on, under the state-query bounds.
    fn is_state_query(&self) -> bool {
        matches!(
            self,
            Pending::Barrier(_) | Pending::EmptyEntries(..) | Pending::EmptyState(..)
        )
    }
}
/// The harness-side backstop for a provider's context-overflow error Pi did
/// not recognize (and so did not compact for): one `compact`, then one
/// continue nudge (OVERFLOW_CONTINUE_NUDGE). Never twice in a row: a second
/// backstop needs a productive model step since the last compaction (Pi's or
/// its own), and a turn gets at most OVERFLOW_BACKSTOPS_PER_TURN of them.
#[derive(Default)]
struct OverflowBackstop {
    /// Pi compacted on its own (its overflow recovery, or a threshold
    /// compaction) and no model step has succeeded since: an overflow now
    /// follows straight on that compaction, so never compact again on top of
    /// it. A productive step clears it (`observe`): a long turn that later
    /// outgrows the compacted context again gets the backstop.
    pi_compacted: bool,
    /// A compaction (Pi's or the backstop's) has started and not yet ended:
    /// steps reported meanwhile do not count as progress after it.
    pi_compacting: bool,
    /// The provider error that started the running backstop; set while it
    /// runs and until its retry makes progress, so an overflow on the retry
    /// itself is surfaced, not retried.
    original: Option<String>,
    /// The continue nudge was sent (compaction succeeded).
    retried: bool,
    /// Backstops started this turn (at most OVERFLOW_BACKSTOPS_PER_TURN).
    started: u32,
    /// When the backstop's `compact` gives up (see OVERFLOW_COMPACT_TIMEOUT).
    deadline: Option<tokio::time::Instant>,
}
impl OverflowBackstop {
    /// Follow Pi's frames: its own compaction latches `pi_compacted`; a
    /// productive model step after it (or after the backstop's retry)
    /// releases the latch and the retry guard.
    fn observe(&mut self, frame: &Value) {
        match string(frame, "type") {
            "compaction_start" | "auto_compaction_start" => {
                self.pi_compacting = true;
                // The backstop's own `compact` (while `original` is set) is
                // not Pi compacting on its own.
                if self.original.is_none() {
                    self.pi_compacted = true;
                }
            }
            "compaction_end" | "auto_compaction_end" => self.pi_compacting = false,
            "message_end" if !self.pi_compacting && is_productive_step(frame) => {
                self.pi_compacted = false;
                if self.retried {
                    // The retry got the turn going again: a later overflow
                    // is a new one, not this backstop failing.
                    self.original = None;
                    self.retried = false;
                }
            }
            _ => {}
        }
    }
    /// No compaction (Pi's or the backstop's) without progress since, and
    /// the turn's cap not reached.
    fn available(&self) -> bool {
        !self.pi_compacted && self.original.is_none() && self.started < OVERFLOW_BACKSTOPS_PER_TURN
    }
    fn start(&mut self, original: String) {
        self.original = Some(original);
        self.retried = false;
        self.started += 1;
    }
}
/// Whether a frame is a model step that succeeded: an assistant message that
/// ended in a reply (`stop`) or a tool call (`toolUse`). An error, an abort,
/// a cut-off reply (`length`, which Pi's own overflow recovery does not count
/// either) and a missing or unknown reason are not progress.
fn is_productive_step(frame: &Value) -> bool {
    let message = &frame["message"];
    message["role"] == "assistant"
        && matches!(message["stopReason"].as_str(), Some("stop" | "toolUse"))
}
struct Delivery {
    epoch: u64,
    // Queue acceptance permits sending the next steer, but is not consumption.
    queued: bool,
    // Sent while no turn ran: it starts its own turn rather than joining one.
    opens_turn: bool,
    // The user message it carries, named on its `Steered` confirmation.
    message_id: Option<String>,
}
struct Runner {
    extension_commands: HashSet<String>,
    auto_compaction: bool,
    interrupted: bool,
    initial_pending: bool,
    deliveries: VecDeque<Delivery>,
    native_queue: Vec<String>,
    queued: VecDeque<crate::SteerMessage>,
    store: sessions::Store,
    process: Process,
    tx: mpsc::Sender<Result<AgentEvent, HarnessError>>,
    request: RunRequest,
    norm: Normalizer,
    active: bool,
    epoch: u64,
    pending: HashMap<String, Pending>,
    session: String,
    assistant: String,
    lost_context: Option<String>,
    /// The last state barrier found Pi busy (streaming, compacting, queued
    /// input) with no settle event guaranteed to follow: re-check at the end
    /// of compaction or of an automatic retry.
    recheck_state: bool,
    /// When an outstanding state query gives up for Pi's silence (see
    /// STATE_QUERY_TIMEOUT); pushed back by every frame Pi sends.
    state_deadline: Option<tokio::time::Instant>,
    /// When an outstanding state query gives up however busy Pi is (see
    /// STATE_QUERY_CAP); pushed back only by an answer.
    state_cap: Option<tokio::time::Instant>,
    /// Frames read since `state_cap` passed (see STATE_QUERY_CAP_DRAIN).
    frames_past_cap: usize,
    state_query_timeout: Duration,
    state_query_cap: Duration,
    /// An input of ours opened the running turn (not Pi or an extension on
    /// its own): only such a turn gets the overflow backstop.
    turn_opened_by_input: bool,
    overflow: OverflowBackstop,
    overflow_compact_timeout: Duration,
    idle_queue_timeout: Duration,
    /// Since the barrier first found Pi idle with input queued: past it the
    /// turn settles as it stands (see IDLE_QUEUE_TIMEOUT).
    idle_queue_deadline: Option<tokio::time::Instant>,
    /// The next re-poll of that idle state.
    idle_poll: Option<tokio::time::Instant>,
    /// A bare standby's bootstrap, done before it was asked
    /// ([`PiStandby`]): its state and the frames read beside it. The run
    /// goes from there instead of bootstrapping again.
    prepared: Option<(Value, Vec<Value>)>,
    /// The mid-turn watchdog (see [`crate::watchdog`]): armed while a turn
    /// is open, disarmed as it settles.
    watchdog: TurnWatchdog,
    /// Dialogs waiting on the person: they hold the watchdog.
    waits: HumanWaits,
    /// Since when Pi has been compacting on its own: a hold, within the
    /// watchdog's cap.
    compacting_since: Option<tokio::time::Instant>,
}
impl Runner {
    async fn emit(&self, event: AgentEvent) -> Result<(), HarnessError> {
        self.tx
            .send(Ok(event))
            .await
            .map_err(|_| HarnessError::Protocol("Pi event consumer closed".into()))
    }
    async fn started(&self, model: String) -> Result<(), HarnessError> {
        self.emit(AgentEvent::SessionStarted {
            harness: HarnessId::Pi,
            model,
            tools: vec![],
            cwd: self.request.cwd.clone(),
            session_id: self.session.clone(),
            assistant_message_id: self.assistant.clone(),
        })
        .await
    }
    async fn finish(&mut self) -> Result<(), HarnessError> {
        if !self.active {
            return Ok(());
        }
        self.active = false;
        self.watchdog.disarm();
        self.compacting_since = None;
        self.idle_queue_deadline = None;
        self.idle_poll = None;
        // A turn that still failed after its overflow backstop keeps the
        // error that started the backstop beside the one it ended with.
        // Only when the retry overflowed again: any other retry failure (a
        // 503, a 429) goes on as it is, so the hub still reads it as
        // retryable (an error naming the context is not); the first error
        // is in the log (`start_overflow_backstop`).
        if let Some(original) = self.overflow.original.take()
            && self.overflow.retried
            && let Some(error) = self.norm.error.take()
        {
            self.norm.error = Some(if is_context_overflow(&error) {
                overflow_retry_failed(&error, &original)
            } else {
                error
            });
        }
        self.process.dialogs.cancel(&self.process.transport.client);
        self.emit(AgentEvent::Done {
            status: if self.interrupted {
                zeron_proto::DoneStatus::Interrupted
            } else {
                self.norm.status()
            },
            result: None,
            error: self.norm.error.clone(),
            session_id: (!self.session.is_empty()).then(|| self.session.clone()),
        })
        .await
    }
    fn control_command(&self, text: &str) -> Option<Value> {
        let name = text
            .split_whitespace()
            .next()
            .unwrap_or("")
            .trim_start_matches('/');
        if self.extension_commands.contains(name) {
            None
        } else {
            catalog::builtin(text, self.auto_compaction)
        }
    }
    /// Sends `text` with its attachments' image blocks: a built-in command
    /// alone, a prompt told of any image left out for not decoding
    /// ([`LoadedImages::told`]).
    fn submit(&mut self, text: String, images: LoadedImages, steer: bool) -> Result<(), HarnessError> {
        self.store.mark_submitted(&self.session)?;
        let control = self.control_command(&text);
        let command = control.clone().unwrap_or_else(|| {
            json!({
                "type": "prompt",
                "message": images.told(&text),
                "images": images.images,
                "streamingBehavior": if steer { "steer" } else { "followUp" },
            })
        });
        let id = self.process.transport.client.request(command)?;
        self.pending.insert(
            id,
            if control.is_some() {
                Pending::Command(self.epoch)
            } else {
                Pending::Prompt(self.epoch)
            },
        );
        Ok(())
    }
    fn prompt(&mut self, text: String, images: LoadedImages) -> Result<(), HarnessError> {
        self.epoch += 1;
        self.active = true;
        self.norm.reset();
        self.open_turn(true);
        self.submit(text, images, false)
    }
    /// A new turn: its own overflow backstop, and whether an input of ours
    /// opened it.
    fn open_turn(&mut self, by_input: bool) {
        self.turn_opened_by_input = by_input;
        self.overflow = OverflowBackstop::default();
        self.compacting_since = None;
        self.watchdog.start_turn(tokio::time::Instant::now());
    }
    /// What holds the watchdog beside its own tool holds: a dialog waiting
    /// on the person, the overflow backstop's compaction (under its own
    /// bound), and Pi compacting on its own (within the watchdog's cap).
    fn watchdog_holds(&self) -> ExternalHolds {
        let ExternalHolds {
            waiting,
            answered_at,
            ..
        } = self.waits.holds();
        let compacting = self
            .compacting_since
            .map(|since| since + self.watchdog.hold_cap());
        ExternalHolds {
            waiting,
            answered_at,
            held_until: crate::watchdog::later_hold(self.overflow.deadline, compacting),
        }
    }
    /// The watchdog ran out: the turn ends Errored (never Completed: #296)
    /// with the session kept, and the run ends, so the wedged process is
    /// retired and the next message resumes the session in a fresh one.
    async fn watchdog_fired(&mut self, trigger: WatchdogTrigger) -> Result<(), HarnessError> {
        let ended = trigger.ended("Pi");
        tracing::warn!(
            target: "zeron_harness::pi",
            session = %self.session,
            tier = ?trigger.tier,
            silent_ms = trigger.silent_ms(),
            bound_ms = trigger.bound.as_millis() as u64,
            abandoned_holds = self.watchdog.holds.len(),
            "Pi {} for {}; ending the turn and retiring the process",
            trigger.what(),
            trigger.span()
        );
        self.emit(AgentEvent::Error {
            message: trigger.said("Pi"),
        })
        .await?;
        self.queued.clear();
        self.deliveries.clear();
        self.overflow.original = None;
        self.norm.aborted = false;
        self.norm.error = Some(ended);
        self.finish().await
    }
    async fn bootstrap(&mut self, backlog: &mut Vec<Value>) -> Result<Value, HarnessError> {
        // Pi defaults to one-at-a-time. Zeron's pending steers belong together
        // at the next model step. Pi persists this in its global settings, so
        // select it only while no mode is configured: an explicit choice (the
        // user's, or `/steering` in a chat) is never overwritten.
        // (Not from a bare run, which writes nothing of its own.)
        if self.request.bare_system_prompt.is_none()
            && !self
                .store
                .steering_mode_configured(Path::new(&self.request.cwd))
        {
            self.process
                .query(json!({"type":"set_steering_mode","mode":"all"}), backlog)
                .await?;
        }
        let request = self.request.clone();
        self.configure(&request, backlog).await?;
        let commands = self
            .process
            .query(json!({"type":"get_commands"}), backlog)
            .await?;
        self.extension_commands = commands["commands"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|c| c["source"] == "extension")
            .map(|c| string(c, "name").to_owned())
            .collect();
        self.emit(AgentEvent::AvailableCommands {
            commands: catalog::commands(&commands),
        })
        .await?;
        self.process
            .query(json!({"type":"get_state"}), backlog)
            .await
    }
    /// Select `request`'s model and thinking level on the live process.
    async fn configure(
        &mut self,
        request: &RunRequest,
        backlog: &mut Vec<Value>,
    ) -> Result<(), HarnessError> {
        if let Some(model) = request.model.as_deref().filter(|s| *s != "default") {
            let models = self
                .process
                .query(json!({"type":"get_available_models"}), backlog)
                .await?;
            let options = models["models"]
                .as_array()
                .ok_or_else(|| HarnessError::Protocol("Pi returned no models".into()))?;
            let found = options
                .iter()
                .find(|m| format!("{}/{}", string(m, "provider"), string(m, "id")) == model)
                .or_else(|| {
                    let mut matches = options.iter().filter(|m| string(m, "id") == model);
                    let first = matches.next()?;
                    matches.next().is_none().then_some(first)
                })
                .ok_or_else(|| {
                    HarnessError::Protocol(format!("Pi model is not available: {model}"))
                })?;
            self.process
                .query(
                    json!({"type":"set_model","provider":found["provider"],"modelId":found["id"]}),
                    backlog,
                )
                .await?;
        }
        if thinking_selected(request) {
            let supported = self
                .process
                .query(json!({"type":"get_available_thinking_levels"}), backlog)
                .await?;
            let levels: Vec<String> = supported["levels"]
                .as_array()
                .map(|levels| {
                    levels
                        .iter()
                        .filter_map(|v| v.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default();
            let desired = if request
                .model_options
                .get("pi_thinking")
                .is_some_and(|v| v == "off")
            {
                "off".to_string()
            } else {
                serde_json::to_value(request.reasoning)
                    .unwrap()
                    .as_str()
                    .unwrap_or("medium")
                    .to_owned()
            };
            let effective = thinking_level(&desired, &levels).ok_or_else(|| {
                HarnessError::Protocol("Pi returned no supported thinking level".into())
            })?;
            self.process
                .query(
                    json!({"type":"set_thinking_level","level":effective}),
                    backlog,
                )
                .await?;
        }
        Ok(())
    }
    async fn run(
        &mut self,
        steering: &mut mpsc::Receiver<crate::SteerMessage>,
    ) -> Result<(), HarnessError> {
        let (state, backlog) = match self.prepared.take() {
            Some(prepared) => prepared,
            None => {
                let mut backlog = vec![];
                // Same budget the ACP handshake gave Pi: extensions can start cold.
                let state =
                    tokio::time::timeout(Duration::from_secs(120), self.bootstrap(&mut backlog))
                        .await
                        .map_err(|_| HarnessError::Protocol("Pi startup timed out".into()))??;
                (state, backlog)
            }
        };
        self.run_from(state, backlog, steering).await
    }
    /// The run from its bootstrapped state on ([`Self::bootstrap`]'s answer
    /// and the frames read beside it): the session started, the prompt
    /// sent, its turn and any steers driven to the end. A bare standby
    /// ([`PiStandby`]) bootstrapped already comes in here once asked.
    async fn run_from(
        &mut self,
        state: Value,
        backlog: Vec<Value>,
        steering: &mut mpsc::Receiver<crate::SteerMessage>,
    ) -> Result<(), HarnessError> {
        self.session = string(&state, "sessionId").into();
        if self.session.is_empty() {
            return Err(HarnessError::Protocol(
                "Pi get_state omitted sessionId".into(),
            ));
        }
        if self
            .request
            .resume
            .as_ref()
            .is_some_and(|id| id != &self.session)
        {
            return Err(HarnessError::Protocol(
                "Pi resumed a different session".into(),
            ));
        }
        if let Some(file) = state["sessionFile"].as_str() {
            self.store.remember(&self.session, Path::new(file))?;
        }
        self.auto_compaction = state["autoCompactionEnabled"].as_bool().unwrap_or(true);
        self.norm.window = state["model"]["contextWindow"].as_u64();
        // Said before the session starts, as ACP does: pill shows an error
        // from then as a note, and drops one said later once the turn completes.
        if let Some(message) = self.lost_context.take() {
            self.emit(AgentEvent::Error { message }).await?;
        }
        self.started(state["model"]["id"].as_str().unwrap_or("default").into())
            .await?;
        for frame in backlog {
            self.frame(frame).await?;
        }
        let images = load_images(&self.request.attachments).await;
        // Pi's RPC takes images alone: a routed PDF, audio or video file is
        // told of (MM-2), its path riding the text as before.
        let text = crate::media::with_withheld_media(self.request.prompt.clone(), &self.request.attachments, "Pi").await;
        self.prompt(text, images)?;
        let mut open = true;
        loop {
            if self.deliveries.iter().all(|delivery| delivery.queued)
                && !self.initial_pending
                && !self.pending.values().any(|p| {
                    matches!(
                        p,
                        Pending::Prompt(_)
                            | Pending::Barrier(_)
                            | Pending::Command(_)
                            | Pending::EmptyEntries(..)
                            | Pending::EmptyState(..)
                            | Pending::OverflowCompact(_)
                    )
                })
                && !self.queued.front().is_some_and(|s| {
                    (self.active && self.control_command(&s.prompt).is_some())
                        || (!self.deliveries.is_empty()
                            && s.prompt.strip_prefix('/').is_some_and(|command| {
                                self.extension_commands
                                    .contains(command.split_whitespace().next().unwrap_or(""))
                            }))
                })
                && let Some(steer) = self.queued.pop_front()
            {
                // A changed model or thinking level applies on the
                // live process before the message it was sent with.
                if let Some(next) = &steer.config {
                    let mut backlog = vec![];
                    tokio::time::timeout(
                        CONFIGURE_TIMEOUT,
                        self.configure(next, &mut backlog),
                    )
                    .await
                    .map_err(|_| {
                        HarnessError::Protocol(format!(
                            "Pi did not apply the model change within {}s",
                            CONFIGURE_TIMEOUT.as_secs()
                        ))
                    })??;
                    self.request.model = next.model.clone();
                    self.request.reasoning = next.reasoning;
                    self.request.model_options = next.model_options.clone();
                    for frame in backlog {
                        self.frame(frame).await?;
                    }
                }
                let opens_turn = !self.active;
                if opens_turn {
                    self.norm.reset();
                    self.open_turn(true);
                }
                self.epoch += 1;
                self.active = true;
                // Atomic Pi operation: queue at a step boundary if busy, start if idle.
                // A separate get_state + steer pair would strand an input on the idle race.
                let images = load_images(&steer.attachments).await;
                let text = crate::media::with_withheld_media(steer.prompt.clone(), &steer.attachments, "Pi").await;
                self.submit(text, images, true)?;
                self.deliveries.push_back(Delivery {
                    epoch: self.epoch,
                    queued: false,
                    opens_turn,
                    message_id: steer.message_id.clone(),
                });
            }
            if !self.active && !open && self.queued.is_empty() {
                return Ok(());
            }
            if !self.pending.values().any(Pending::is_state_query) {
                self.state_deadline = None;
                self.state_cap = None;
                self.frames_past_cap = 0;
            } else if self.state_cap.is_none() {
                self.frames_past_cap = 0;
                self.state_cap = Some(tokio::time::Instant::now() + self.state_query_cap);
            }
            // Whichever bound comes first: Pi's silence, or the hard cap.
            let state_deadline = self
                .state_deadline
                .map(|silence| self.state_cap.map_or(silence, |cap| silence.min(cap)));
            let idle_poll = self.idle_poll;
            let compact_deadline = self.overflow.deadline;
            // Armed only while a turn is open (and never once interrupted:
            // the interrupt owns the turn's end).
            let watchdog_deadline = if self.active && !self.interrupted {
                self.watchdog.deadline(&self.watchdog_holds())
            } else {
                None
            };
            tokio::select! {
                // Ready input strictly before any deadline: a state answer
                // already queued (behind a burst of streaming, or while this
                // loop was blocked on its own consumer) must never lose to a
                // deadline that elapsed meanwhile. Steers first of all: they
                // come at a person's pace and cost one push, and a busy Pi
                // must not hold one back from its step boundary.
                biased;
                steer=steering.recv(),if open=>match steer {Some(steer)=>self.queued.push_back(steer),None=>open=false},
                incoming=self.process.next()=>{
                    let frame = incoming?;
                    // Any frame is a sign of life; its events say whether
                    // it is progress (`frame`).
                    if self.active {
                        self.watchdog.note_activity(tokio::time::Instant::now());
                    }
                    self.frame(frame).await?;
                    // Pi is alive and talking: its silence is counted again
                    // from now, after this frame's handling, so time spent
                    // blocked on the consumer is never Pi's. The cap stands.
                    if let Some(deadline) = &mut self.state_deadline {
                        *deadline = tokio::time::Instant::now() + self.state_query_timeout;
                    }
                    // Past the cap, input that never stops being ready is
                    // read only so far (see STATE_QUERY_CAP_DRAIN).
                    if self.state_cap.is_some_and(|cap| tokio::time::Instant::now() >= cap) {
                        self.frames_past_cap += 1;
                        if self.frames_past_cap > STATE_QUERY_CAP_DRAIN {
                            return Err(self.state_query_timed_out());
                        }
                    }
                }
                _ = tokio::time::sleep_until(state_deadline.unwrap_or_else(tokio::time::Instant::now)),
                    if state_deadline.is_some() =>
                {
                    return Err(self.state_query_timed_out());
                }
                _ = tokio::time::sleep_until(compact_deadline.unwrap_or_else(tokio::time::Instant::now)),
                    if compact_deadline.is_some() =>
                {
                    // Ends the run (and the Pi still compacting with it):
                    // the next message starts afresh on the same session.
                    return Err(HarnessError::Protocol(format!(
                        "{} (compacting the conversation to recover did not finish within {:?})",
                        self.overflow.original.as_deref().unwrap_or_default(),
                        self.overflow_compact_timeout
                    )));
                }
                _ = tokio::time::sleep_until(idle_poll.unwrap_or_else(tokio::time::Instant::now)),
                    if idle_poll.is_some() =>
                {
                    self.idle_poll = None;
                    if self.active {
                        self.query_state(json!({"type":"get_state"}), Pending::Barrier(self.epoch))?;
                    }
                }
                // Mid-turn watchdog (see [`crate::watchdog`]): last, so
                // ready input (biased above) is always read first.
                _ = tokio::time::sleep_until(watchdog_deadline.unwrap_or_else(tokio::time::Instant::now)),
                    if watchdog_deadline.is_some() =>
                {
                    let now = tokio::time::Instant::now();
                    let holds = self.watchdog_holds();
                    if let Some(trigger) = self.watchdog.check(now, &holds) {
                        return self.watchdog_fired(trigger).await;
                    }
                }
            }
        }
    }
    async fn confirm_delivery(&mut self) -> Result<(), HarnessError> {
        if let Some(delivery) = self.deliveries.pop_front() {
            let old = std::mem::replace(&mut self.assistant, uuid::Uuid::new_v4().to_string());
            self.emit(AgentEvent::Steered {
                assistant_message_id: Some(old),
                next_assistant_message_id: Some(self.assistant.clone()),
                message_id: delivery.message_id,
            })
            .await?;
        }
        Ok(())
    }
    async fn interrupt(&mut self, grace: Duration) {
        self.interrupted = true;
        self.process.dialogs.cancel(&self.process.transport.client);
        self.queued.clear();
        self.deliveries.clear();
        if !self.active {
            return;
        }
        let _ = self
            .process
            .transport
            .client
            .request(json!({"type":"clear_queue"}));
        let Ok(abort) = self
            .process
            .transport
            .client
            .request(json!({"type":"abort"}))
        else {
            return;
        };
        let _ = tokio::time::timeout(grace, async {
            while let Ok(frame) = self.process.next().await {
                if frame["id"] == abort && frame["success"] == true {
                    break;
                }
                if self.frame(frame).await.is_err() {
                    break;
                }
            }
        })
        .await;
    }
    /// Send a state query the turn's end depends on, under STATE_QUERY_TIMEOUT
    /// (silence) and STATE_QUERY_CAP (the run loop sets the cap).
    fn query_state(&mut self, command: Value, pending: Pending) -> Result<(), HarnessError> {
        let id = self.process.transport.client.request(command)?;
        self.pending.insert(id, pending);
        self.state_deadline = Some(tokio::time::Instant::now() + self.state_query_timeout);
        self.idle_poll = None;
        Ok(())
    }
    /// The error for a state query that went unanswered: Pi silent past the
    /// silence bound, or talking but not answering past the hard cap.
    fn state_query_timed_out(&self) -> HarnessError {
        HarnessError::Protocol(
            if self
                .state_cap
                .is_some_and(|cap| tokio::time::Instant::now() >= cap)
            {
                format!(
                    "Pi did not answer a state query within {:?} (it kept sending other output; hard cap)",
                    self.state_query_cap
                )
            } else {
                format!(
                    "Pi did not answer a state query within {:?} (no output from Pi in that time)",
                    self.state_query_timeout
                )
            },
        )
    }
    /// Whether the turn about to settle failed on a context overflow the
    /// backstop should recover: no compaction (Pi's or the backstop's)
    /// without a productive step since, no backstop running, the turn's cap
    /// (OVERFLOW_BACKSTOPS_PER_TURN) not reached, and an input of ours
    /// opened the turn. Left
    /// alone: an interrupt, a bare run (a lone prompt, nothing to compact),
    /// and a session whose automatic compaction is switched off.
    fn overflow_backstop_due(&self) -> bool {
        !self.interrupted
            && self.request.bare_system_prompt.is_none()
            && self.auto_compaction
            && self.overflow.available()
            && self.turn_opened_by_input
            && self.norm.error.as_deref().is_some_and(is_context_overflow)
    }
    /// Start the backstop: one `compact`, under OVERFLOW_COMPACT_TIMEOUT. Its
    /// answer sends the continue nudge once ([`Self::overflow_compacted`]).
    fn start_overflow_backstop(&mut self) -> Result<(), HarnessError> {
        let original = self.norm.error.clone().unwrap_or_default();
        self.overflow.start(original.clone());
        tracing::warn!(
            target: "zeron_harness::pi",
            error = %original,
            attempt = self.overflow.started,
            max = OVERFLOW_BACKSTOPS_PER_TURN,
            "Pi turn failed on a context overflow Pi did not compact for; compacting and retrying"
        );
        let id = self
            .process
            .transport
            .client
            .request(json!({"type":"compact"}))?;
        self.pending.insert(id, Pending::OverflowCompact(self.epoch));
        self.overflow.deadline = Some(tokio::time::Instant::now() + self.overflow_compact_timeout);
        Ok(())
    }
    /// The backstop's `compact` answered: send the continue nudge once, or,
    /// if compaction failed, settle with both errors.
    async fn overflow_compacted(
        &mut self,
        epoch: u64,
        result: Result<(), HarnessError>,
    ) -> Result<(), HarnessError> {
        self.overflow.deadline = None;
        // Stopped meanwhile (the answer read while the interrupt drains):
        // nothing more goes to Pi, and the turn keeps its own error rather
        // than the cancelled compaction's.
        if epoch != self.epoch || !self.active || self.interrupted {
            return Ok(());
        }
        match result {
            Ok(()) => {}
            Err(error) => {
                let original = self.overflow.original.take().unwrap_or_default();
                let error = match error {
                    HarnessError::Protocol(message) => message,
                    other => other.to_string(),
                };
                self.norm.error = Some(format!(
                    "{original} (compacting the conversation to recover failed: {error})"
                ));
                return self.finish().await;
            }
        }
        self.norm.reset();
        self.overflow.retried = true;
        // The backstop's compaction held the watchdog: the retry counts
        // afresh from its end.
        self.watchdog.note_resume(tokio::time::Instant::now());
        // Sent as a fresh input: unconsumed until its `message_start`, and a
        // refusal fails the turn (see `rejected`). No attachments: those of
        // the turn's input are in Pi's history already.
        self.initial_pending = true;
        self.submit(OVERFLOW_CONTINUE_NUDGE.to_owned(), LoadedImages::default(), false)
    }
    /// Pi refused a submission: a steer it would not take, a failed command.
    /// That fails the input, not the run. A turn the input joined goes on; a
    /// turn it opened settles Errored through the usual state barrier.
    async fn rejected(&mut self, epoch: u64, error: HarnessError) -> Result<(), HarnessError> {
        let message = error.to_string();
        let opened = match self.deliveries.iter().position(|d| d.epoch == epoch) {
            Some(0) if self.deliveries[0].opens_turn => {
                // Its own segment, as if consumed, so the error lands there.
                self.confirm_delivery().await?;
                true
            }
            Some(index) => {
                // It will never see a consumption event.
                self.deliveries.remove(index);
                false
            }
            None => std::mem::take(&mut self.initial_pending),
        };
        if opened {
            self.norm.error = Some(message.clone());
        }
        self.emit(AgentEvent::Error { message }).await?;
        if epoch == self.epoch && self.active {
            self.query_state(json!({"type":"get_state"}), Pending::Barrier(epoch))?;
        }
        Ok(())
    }
    async fn state(&mut self, data: Value, empty_proof: Option<bool>) -> Result<(), HarnessError> {
        let session = data["sessionId"]
            .as_str()
            .filter(|id| !id.is_empty())
            .ok_or_else(|| HarnessError::Protocol("Pi get_state omitted sessionId".into()))?;
        let changed = self.session != session;
        self.session = session.into();
        let file = data["sessionFile"].as_str().map(Path::new);
        if let Some(file) = file {
            self.store.remember(&self.session, file)?;
        }
        if changed {
            self.started(data["model"]["id"].as_str().unwrap_or("default").into())
                .await?;
        }
        self.auto_compaction = data["autoCompactionEnabled"]
            .as_bool()
            .unwrap_or(self.auto_compaction);
        self.norm.window = data["model"]["contextWindow"].as_u64().or(self.norm.window);
        if self.pending.values().any(|p| {
            matches!(
                p,
                Pending::Prompt(_)
                    | Pending::Command(_)
                    | Pending::EmptyEntries(..)
                    | Pending::EmptyState(..)
                    | Pending::OverflowCompact(_)
            )
        }) {
            return Ok(());
        }
        // Busy: the next agent_settled normally re-checks. Compaction and
        // automatic retries can end without one, so remember to re-check
        // when they end (see `frame`).
        let busy = data["isStreaming"] != false || data["isCompacting"] != false;
        let queued = data["pendingMessageCount"].as_u64().unwrap_or(0);
        if busy {
            self.idle_queue_deadline = None;
            self.recheck_state = true;
            return Ok(());
        }
        if queued > 0 {
            // Idle, yet input queued: Pi normally starts it at once, and that
            // run settles. Input it leaves queued has no event coming, so poll
            // the barrier, and past the bound settle as the turn stands.
            let now = tokio::time::Instant::now();
            let deadline = *self
                .idle_queue_deadline
                .get_or_insert(now + self.idle_queue_timeout);
            if now < deadline {
                self.recheck_state = true;
                self.idle_poll = Some(now + IDLE_QUEUE_POLL);
                return Ok(());
            }
            tracing::warn!(
                queued,
                "Pi stayed idle with input queued for {:?}; settling the turn",
                self.idle_queue_timeout
            );
        }
        self.recheck_state = false;
        if file.is_some_and(|p| {
            p.metadata()
                .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
        }) && data["messageCount"] == 0
            && !self.interrupted
        {
            if let Some(clean) = empty_proof {
                if clean {
                    self.store
                        .remember_empty(&data, Path::new(&self.request.cwd))?;
                }
            } else {
                let pending = Pending::EmptyEntries(self.epoch, self.session.clone());
                self.query_state(json!({"type":"get_entries"}), pending)?;
                return Ok(());
            }
        }
        self.initial_pending = false;
        if !self.interrupted {
            // Only an unqueued input may have been handled without a model run.
            // Never turn an accepted-but-unconsumed queued steer into a receipt.
            if self.deliveries.iter().any(|delivery| delivery.queued) {
                return Err(HarnessError::Protocol(
                    "Pi settled with unconsumed steering messages".into(),
                ));
            }
            while !self.deliveries.is_empty() {
                self.confirm_delivery().await?;
            }
        }
        if self.overflow_backstop_due() {
            return self.start_overflow_backstop();
        }
        self.finish().await
    }
    async fn frame(&mut self, frame: Value) -> Result<(), HarnessError> {
        if frame["type"] == "queue_update" {
            let queue: Vec<String> = frame["steering"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|text| text.as_str().map(str::to_owned))
                .collect();
            // Preflight requests stay serialized through their ordered state
            // barrier. An appended queue entry therefore belongs to the one
            // submission in flight, including Pi's input/template expansions.
            if queue.len() > self.native_queue.len()
                && queue.starts_with(&self.native_queue)
                && let Some(delivery) = self.deliveries.back_mut()
                && self.pending.values().any(
                    |pending| matches!(pending, Pending::Prompt(epoch) if *epoch == delivery.epoch),
                )
            {
                delivery.queued = true;
            }
            self.native_queue = queue;
            return Ok(());
        }
        if frame["type"] == "extension_ui_request" {
            if !self.active {
                // A background notification must not reopen a completed engine turn.
                // No foreground run can own a dialog here, so cancel it explicitly.
                ui::Dialogs::default().request(self.process.transport.client.clone(), &frame);
                tracing::debug!(method = %string(&frame, "method"), "Pi UI request outside a run");
                return Ok(());
            }
            self.process
                .dialogs
                .request(self.process.transport.client.clone(), &frame);
            if frame["method"] == "notify" {
                let event = AgentEvent::TextDelta {
                    text: format!("\n{}\n", string(&frame, "message")),
                };
                self.watchdog.observe(&event, tokio::time::Instant::now());
                self.emit(event).await?;
            }
            return Ok(());
        }
        if frame["type"] == "response" {
            let Some(pending) = self.pending.remove(string(&frame, "id")) else {
                return Ok(());
            };
            if pending.is_state_query() {
                // An answer: the hard cap counts afresh for any still out.
                self.state_cap = None;
            }
            let data = match (response_data(frame), &pending) {
                (Ok(data), _) => data,
                (Err(error), Pending::Prompt(epoch) | Pending::Command(epoch)) => {
                    return self.rejected(*epoch, error).await;
                }
                (Err(error), Pending::OverflowCompact(epoch)) => {
                    return self.overflow_compacted(*epoch, Err(error)).await;
                }
                (Err(error), _) => return Err(error),
            };
            if let Pending::Command(epoch) = pending {
                if epoch == self.epoch {
                    self.initial_pending = false;
                    self.confirm_delivery().await?;
                    let text = if data.is_null() {
                        "Pi command completed.".into()
                    } else {
                        serde_json::to_string_pretty(&data).unwrap()
                    };
                    self.emit(AgentEvent::TextDelta { text }).await?;
                    self.query_state(json!({"type":"get_state"}), Pending::Barrier(epoch))?;
                }
                return Ok(());
            }
            match pending {
                Pending::Prompt(epoch) if epoch == self.epoch && self.active => {
                    self.query_state(json!({"type":"get_state"}), Pending::Barrier(epoch))?;
                }
                Pending::Barrier(epoch) if epoch == self.epoch && self.active => {
                    self.state(data, None).await?;
                }
                Pending::EmptyEntries(epoch, session) if epoch == self.epoch && self.active => {
                    let clean = data["entries"].as_array().is_some_and(|entries| {
                        entries.iter().all(|entry| {
                            matches!(
                                entry["type"].as_str(),
                                Some("model_change" | "thinking_level_change")
                            )
                        })
                    });
                    self.query_state(
                        json!({"type":"get_state"}),
                        Pending::EmptyState(epoch, session, clean),
                    )?;
                }
                Pending::EmptyState(epoch, session, clean)
                    if epoch == self.epoch && self.active =>
                {
                    let proof = (data["sessionId"] == session).then_some(clean);
                    self.state(data, proof).await?;
                }
                Pending::OverflowCompact(epoch) => {
                    self.overflow_compacted(epoch, Ok(())).await?;
                }
                _ => {}
            }
            return Ok(());
        }
        if frame["type"] == "agent_start" {
            self.store.mark_submitted(&self.session)?;
        }
        if frame["type"] == "agent_start" && !self.active {
            self.epoch += 1;
            self.active = true;
            self.norm.reset();
            // Started by Pi or an extension: no input of ours to re-attempt.
            self.open_turn(false);
            self.assistant = uuid::Uuid::new_v4().to_string();
            self.started(
                self.request
                    .model
                    .clone()
                    .unwrap_or_else(|| "default".into()),
            )
            .await?;
        }
        if frame["type"] == "message_start" && frame["message"]["role"] == "user" {
            if self.initial_pending {
                self.initial_pending = false;
            } else {
                self.confirm_delivery().await?;
            }
        }
        // Pi compacting on its own (its overflow recovery, or a threshold
        // compaction; `auto_compaction_*` before Pi renamed them) rules out
        // the backstop's own compaction until a model step succeeds after
        // it: never compact twice in a row.
        self.overflow.observe(&frame);
        match string(&frame, "type") {
            "compaction_start" | "auto_compaction_start" => {
                self.compacting_since.get_or_insert_with(tokio::time::Instant::now);
            }
            // Compaction ended: the turn counts afresh from here.
            "compaction_end" | "auto_compaction_end" if self.compacting_since.take().is_some() => {
                self.watchdog.note_resume(tokio::time::Instant::now());
            }
            _ => {}
        }
        for event in self.norm.map(&frame) {
            self.watchdog.observe(&event, tokio::time::Instant::now());
            self.emit(event).await?;
        }
        if frame["type"] == "agent_settled"
            || (matches!(
                string(&frame, "type"),
                "compaction_end" | "auto_compaction_end" | "auto_retry_end"
            ) && self.active
                && std::mem::take(&mut self.recheck_state))
        {
            self.query_state(json!({"type":"get_state"}), Pending::Barrier(self.epoch))?;
        }
        Ok(())
    }
}
/// Phrases providers use for a request over the model's context window, for
/// the overflow backstop: wordings Pi's own overflow detection may not know
/// (a gateway's "Model rejected the request or context limits").
const CONTEXT_OVERFLOW_PHRASES: &[&str] = &[
    "context limit",
    "context length",
    "context_length_exceeded",
    "context window",
    "maximum context",
    "prompt is too long",
    "too many tokens",
];
/// Rate limits, throttling and unavailability can speak of tokens too ("too
/// many tokens per minute", Bedrock's "Throttling error: Too many tokens,
/// please wait"): compacting would not help those. As Pi's own overflow
/// detection leaves them out (pi-ai `NON_OVERFLOW_PATTERNS`).
const RATE_LIMIT_PHRASES: &[&str] = &[
    "rate limit",
    "rate_limit",
    "per min",
    "throttl",
    "too many requests",
    "service unavailable",
];

/// Whether a provider error reads as a context overflow (case aside).
fn is_context_overflow(error: &str) -> bool {
    let error = error.to_lowercase();
    CONTEXT_OVERFLOW_PHRASES.iter().any(|p| error.contains(p))
        && !RATE_LIMIT_PHRASES.iter().any(|p| error.contains(p))
}

/// The error of a turn whose overflow backstop (one compact, one retry) did
/// not save it, keeping the error that started the backstop.
fn overflow_retry_failed(error: &str, original: &str) -> String {
    if error == original {
        format!("{error} (still failing after compacting the conversation and retrying once)")
    } else {
        format!(
            "{error} (retried once after compacting the conversation; the first attempt failed with: {original})"
        )
    }
}

/// Inline attachments as native image blocks, best-effort like the Claude
/// driver: the path refs already ride the prompt text, so an unreadable,
/// oversized or non-inlinable file (SVG, HEIC, TIFF, ...) must not fail the turn.
/// The blocks are ACP's image content shape, so the ACP driver shares them.
pub(crate) async fn load_images(paths: &[String]) -> LoadedImages {
    load_images_capped(paths, 20 * 1024 * 1024, u64::MAX).await
}

/// A message's attachments as loaded for inlining ([`load_images_capped`]).
#[derive(Debug)]
pub(crate) struct LoadedImages {
    /// The image blocks to inline: a JSON array.
    pub images: Value,
    /// How many attachments were images by their heads but did not decode
    /// ([`image_decodes`]): left out of `images`, so the model is told
    /// ([`DAMAGED_IMAGES_NOTE`]).
    pub damaged: usize,
}

impl Default for LoadedImages {
    fn default() -> Self {
        Self { images: json!([]), damaged: 0 }
    }
}

impl LoadedImages {
    /// `text` as the model gets it: with [`DAMAGED_IMAGES_NOTE`] after it
    /// when an attached image was left out for not decoding.
    pub(crate) fn told(&self, text: &str) -> String {
        if self.damaged > 0 {
            format!("{text}\n\n{DAMAGED_IMAGES_NOTE}")
        } else {
            text.to_owned()
        }
    }
}

/// What a model is told after a message one of whose attached images did
/// not decode ([`image_decodes`]) and so was not sent: else it reads the
/// path the text carries, opens the damaged file itself and is refused the
/// same way (Gemini: `The provided file is malformed or corrupted`).
pub(crate) const DAMAGED_IMAGES_NOTE: &str = "[One or more attached images are damaged and can't be decoded, \
                                              so they weren't shown to you. Don't try to open them.]";

/// A real 1x1 grey PNG, for tests that inline an image: inlined images
/// must decode ([`image_decodes`]).
#[cfg(test)]
pub(crate) const TINY_PNG: &[u8] = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR\x00\x00\x00\x01\x00\x00\x00\x01\x08\x00\x00\x00\x00\x3a\x7e\x9b\x55\x00\x00\x00\x0aIDAT\x78\x9c\x63\x60\x00\x00\x00\x02\x00\x01\x48\xaf\xa4\x71\x00\x00\x00\x00IEND\xae\x42\x60\x82";

/// How much of a file's head [`image_mime`] reads.
pub(crate) const IMAGE_HEADER_LEN: usize = 12;

/// The image type a file's head says it is, for the types agents take
/// inline; `None` for anything else.
pub(crate) fn image_mime(head: &[u8]) -> Option<&'static str> {
    if head.starts_with(b"\x89PNG") {
        Some("image/png")
    } else if head.starts_with(b"\xff\xd8\xff") {
        Some("image/jpeg")
    } else if head.starts_with(b"GIF8") {
        Some("image/gif")
    } else if head.starts_with(b"RIFF") && head.get(8..12) == Some(b"WEBP") {
        Some("image/webp")
    } else {
        None
    }
}

/// Whether `bytes`, an image of type `mime` by its head ([`image_mime`]),
/// decode as one (B96 follow-up 9). A truncated or corrupt image inlined
/// into a prompt is refused by the model API (Gemini: `The provided file is
/// malformed or corrupted and could not be decoded`), and agents that keep
/// the part in their session history (Antigravity) are then refused on
/// every later turn. Only a decoding failure is `false`: an image this
/// decoder cannot judge (over [`IMAGE_DECODE_MAX_ALLOC`] or
/// [`IMAGE_DECODE_MAX_SIDE`], or a variant it does not support) still goes,
/// as it did before. The limits are checked from the header, before the
/// pixels are allocated, so a huge screenshot never balloons the node's
/// memory. Only the first frame of an animated GIF, WebP or APNG is decoded.
/// The JPEG decoder fills in what a file cut short lacks and calls it
/// decoded, so a JPEG must also reach its end ([`jpeg_ends`]).
pub(crate) fn image_decodes(mime: &str, bytes: &[u8]) -> bool {
    use image::{ImageError, ImageFormat};
    let format = match mime {
        "image/png" => ImageFormat::Png,
        "image/jpeg" => ImageFormat::Jpeg,
        "image/gif" => ImageFormat::Gif,
        "image/webp" => ImageFormat::WebP,
        _ => return true,
    };
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(IMAGE_DECODE_MAX_ALLOC);
    limits.max_image_width = Some(IMAGE_DECODE_MAX_SIDE);
    limits.max_image_height = Some(IMAGE_DECODE_MAX_SIDE);
    let mut reader = image::ImageReader::with_format(std::io::Cursor::new(bytes), format);
    reader.limits(limits);
    match reader.decode() {
        Ok(_) => format != ImageFormat::Jpeg || jpeg_ends(bytes),
        Err(ImageError::Limits(_) | ImageError::Unsupported(_)) => true,
        Err(ImageError::Decoding(_) | ImageError::IoError(_) | ImageError::Parameter(_) | ImageError::Encoding(_)) => false,
    }
}

/// Whether a JPEG has its end-of-image marker after its first scan: one cut
/// short has none. Each segment is stepped over by its length, so the end of
/// an EXIF thumbnail within one is not taken for the picture's; bytes after
/// the end are fine. A picture that lacks the marker alone counts as cut.
fn jpeg_ends(bytes: &[u8]) -> bool {
    const START_OF_IMAGE: u8 = 0xd8;
    const END_OF_IMAGE: u8 = 0xd9;
    const START_OF_SCAN: u8 = 0xda;
    let mut at = 0;
    let mut scanned = false;
    // The next marker. A scan's own bytes hold none: there `FF` is followed
    // by `00`, or by a restart marker (`D0` to `D7`), which has no segment.
    while let Some(found) = bytes.get(at..).and_then(|rest| {
        rest.windows(2).position(|pair| {
            pair[0] == 0xff && !matches!(pair[1], 0x00 | 0x01 | 0xd0..=0xd7 | 0xff)
        })
    }) {
        let marker = bytes[at + found + 1];
        at += found + 2;
        match marker {
            END_OF_IMAGE if scanned => return true,
            START_OF_IMAGE | END_OF_IMAGE => continue,
            START_OF_SCAN => scanned = true,
            _ => {}
        }
        let Some(&[high, low]) = bytes.get(at..at + 2) else { return false };
        at += usize::from(u16::from_be_bytes([high, low]));
    }
    false
}

/// The type `bytes` are by their head ([`image_mime`]) when they decode as
/// it ([`image_decodes`]); `None` for bytes a model API would refuse as an
/// image: empty, truncated, corrupt or not one. For a picture a tool's
/// answer carries, which pill-node checks as [`load_images`] checks an
/// attachment.
pub fn decodable_image_mime(bytes: &[u8]) -> Option<&'static str> {
    image_mime(bytes).filter(|mime| image_decodes(mime, bytes))
}

/// The most [`image_decodes`] lets the decoder allocate for one image: a
/// 5K RGBA screenshot (59 MB) fits.
const IMAGE_DECODE_MAX_ALLOC: u64 = 64 * 1024 * 1024;

/// The widest or tallest image [`image_decodes`] decodes, in pixels.
const IMAGE_DECODE_MAX_SIDE: u32 = 16_384;

/// [`load_images`] under a cap per file and a cap on all inlined files
/// together, in bytes. A file over either rides as its path ref only, as
/// does one that does not decode as the image its head says it is
/// ([`image_decodes`]), counted in [`LoadedImages::damaged`].
pub(crate) async fn load_images_capped(paths: &[String], each: u64, total: u64) -> LoadedImages {
    use base64::Engine;
    let mut images = vec![];
    let mut damaged = 0;
    let mut inlined = 0u64;
    for path in paths {
        // Off the runtime, opened as a regular file within what is left of
        // both caps (re-checked while reading, so a file that grows is still
        // refused), and only past an image header: a huge file, a FIFO or
        // `/dev/zero` is never read into memory.
        let cap = each.min(total.saturating_sub(inlined));
        let owned = std::path::PathBuf::from(path);
        let read = tokio::task::spawn_blocking(move || {
            crate::bounded_file::read_if_header(&owned, cap, IMAGE_HEADER_LEN, image_mime)
            .map(|found| {
                found.map(|(mime, bytes)| {
                    if !image_decodes(mime, &bytes) {
                        return Err(mime);
                    }
                    let len = bytes.len() as u64;
                    let data = base64::engine::general_purpose::STANDARD.encode(bytes);
                    Ok((mime, len, data))
                })
            })
        })
        .await;
        match read {
            Ok(Ok(Some(Ok((mime, len, data))))) => {
                inlined += len;
                images.push(json!({"type":"image","data":data,"mimeType":mime}));
            }
            Ok(Ok(Some(Err(mime)))) => {
                damaged += 1;
                tracing::warn!(%path, %mime, "attachment is a truncated or corrupt image; path ref only");
            }
            Ok(Ok(None)) => {
                tracing::debug!(%path, "Pi attachment is not an inlinable image; path ref only");
            }
            Ok(Err(error)) if error.kind() == std::io::ErrorKind::FileTooLarge => {
                tracing::debug!(%path, "Pi attachment over inline cap; path ref only");
            }
            Ok(Err(error)) => {
                tracing::warn!(%path, %error, "Pi attachment unreadable; path ref only");
            }
            Err(error) => {
                tracing::warn!(%path, %error, "Pi attachment reader task failed; path ref only");
            }
        }
    }
    LoadedImages { images: Value::Array(images), damaged }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The store follows the folder the run's Pi is started with: the run's
    /// own `PI_CODING_AGENT_DIR` (pill-node's isolated home) over the
    /// harness's, never the host's `~/.pi/agent` while either names one.
    #[test]
    fn the_session_store_follows_the_runs_own_agent_dir() {
        let env = |dir: &str| std::collections::BTreeMap::from([("PI_CODING_AGENT_DIR".to_owned(), dir.to_owned())]);
        let bare = PiHarness::new();
        let pinned = PiHarness::new().with_agent_dir("/pinned/agent");
        assert_eq!(bare.run_agent_dir(&env("/node/homes/pi/agent")), Some(PathBuf::from("/node/homes/pi/agent")));
        assert_eq!(pinned.run_agent_dir(&env("/node/homes/pi/agent")), Some(PathBuf::from("/node/homes/pi/agent")));
        assert_eq!(pinned.run_agent_dir(&env("  ")), Some(PathBuf::from("/pinned/agent")));
        assert_eq!(pinned.run_agent_dir(&Default::default()), Some(PathBuf::from("/pinned/agent")));
        assert_eq!(bare.run_agent_dir(&Default::default()), None);
    }

    /// A managed Pi's version is read off its wrapper, by its link too, for
    /// a run and for the model list alike: neither starts it to ask. Any
    /// other Pi, and a wrapper that is another harness's or says no version,
    /// is asked.
    #[cfg(unix)]
    #[test]
    fn a_managed_pi_is_not_run_to_learn_its_version() {
        let dir = tempfile::tempdir().unwrap();
        let asked = dir.path().join("asked");
        let put = |name: &str, says: &str| {
            let path = dir.path().join(name);
            let body = format!("#!/bin/sh\n{says}echo x >> '{}'\necho 0.90.1\n", asked.display());
            crate::test_exec::exec_ready_source(&path, &body);
            path
        };
        let wrapper = |of: &str| format!("# pill-harness: {of} sha512-x\n# pill-harness-target: /d/pi/cli.js\n");
        let managed = put("pi", &wrapper("pi 0.86.0"));
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&managed, &link).unwrap();
        for exe in [&managed, &link] {
            assert_eq!(version_of(exe), Some(semver::Version::new(0, 86, 0)));
            let context = crate::model_context::context(HarnessId::Pi, exe, &[]).unwrap();
            assert_eq!(context.binary_version.as_deref(), Some("0.86.0"));
        }
        assert!(!asked.exists(), "it was run");
        let others = [put("own", ""), put("codex", &wrapper("codex 0.86.0")), put("odd", &wrapper("pi latest"))];
        for (n, exe) in others.iter().enumerate() {
            assert_eq!(version_of(exe), Some(semver::Version::new(0, 90, 1)), "{}", exe.display());
            assert_eq!(std::fs::read_to_string(&asked).unwrap().lines().count(), n + 1);
        }
    }

    /// The version a managed Pi's wrapper says is held to the oldest one
    /// supported like any other's.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_managed_pi_too_old_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("pi");
        crate::test_exec::exec_ready_source(&exe, "#!/bin/sh\n# pill-harness: pi 0.85.0 sha512-x\n# pill-harness-target: /d/pi/cli.js\nexit 9\n");
        let env = std::collections::BTreeMap::from([("PI_EXECUTABLE".to_owned(), exe.display().to_string())]);
        let refused = PiHarness::new().spawn(dir.path(), &[], None, &[], &env, false, false).err().unwrap();
        assert!(refused.to_string().contains("Pi 0.85.0 is unsupported"), "{refused}");
    }
    use super::{
        DAMAGED_IMAGES_NOTE, IMAGE_DECODE_MAX_SIDE, LoadedImages, TINY_PNG, image_decodes, load_images,
        load_images_capped,
    };

    #[tokio::test]
    async fn unsupported_or_missing_attachments_do_not_fail_the_turn() {
        let dir = tempfile::tempdir().unwrap();
        let png = dir.path().join("a.png");
        std::fs::write(&png, TINY_PNG).unwrap();
        let svg = dir.path().join("b.svg");
        std::fs::write(&svg, b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>").unwrap();
        let missing = dir.path().join("gone.jpg");
        let images = load_images(&[
            svg.display().to_string(),
            missing.display().to_string(),
            png.display().to_string(),
        ])
        .await;
        // Not an image, or not there: no image was damaged.
        assert_eq!(images.damaged, 0);
        let images = images.images.as_array().unwrap();
        assert_eq!(images.len(), 1);
        assert_eq!(images[0]["mimeType"], "image/png");
    }

    #[tokio::test]
    async fn files_over_either_cap_ride_as_path_refs_only() {
        use base64::Engine;
        let dir = tempfile::tempdir().unwrap();
        // A real PNG with `extra` bytes after its end, which decoders pass
        // over.
        let png = |name: &str, extra: usize| {
            let mut bytes = TINY_PNG.to_vec();
            bytes.resize(TINY_PNG.len() + extra, b'.');
            let path = dir.path().join(name);
            std::fs::write(&path, bytes).unwrap();
            path.display().to_string()
        };
        let base = TINY_PNG.len();
        // `base + 4` bytes each, `2 * base + 4` together: `big` is over its
        // own cap, `third` over what is left of the total, `small` still
        // fits.
        let paths = [
            png("first", 2),
            png("big", 6),
            png("third", 3),
            png("small", 0),
        ];
        let images = load_images_capped(&paths, base as u64 + 4, 2 * base as u64 + 4).await;
        assert_eq!(images.damaged, 0, "over a cap is not damaged");
        let lengths: Vec<_> = images
            .images
            .as_array()
            .unwrap()
            .iter()
            .map(|image| {
                base64::engine::general_purpose::STANDARD
                    .decode(image["data"].as_str().unwrap())
                    .unwrap()
                    .len()
            })
            .collect();
        assert_eq!(lengths, [base + 2, base]);
    }

    /// B96 follow-up 9: an image whose head says PNG, JPEG, GIF or WebP but
    /// whose body does not decode (cut short, corrupt) rides as its path
    /// ref only, so a model API never refuses it (Gemini: `The provided file
    /// is malformed or corrupted and could not be decoded`) and poisons the
    /// session that keeps it; real images still inline, and an image's
    /// readable sibling goes on without it.
    #[tokio::test]
    async fn images_that_do_not_decode_ride_as_path_refs_only() {
        let dir = tempfile::tempdir().unwrap();
        let write = |name: &str, bytes: &[u8]| {
            let path = dir.path().join(name);
            std::fs::write(&path, bytes).unwrap();
            path.display().to_string()
        };
        assert!(image_decodes("image/png", TINY_PNG));
        let corrupt: [(&str, &str, &[u8]); 5] = [
            ("cut.png", "image/png", &TINY_PNG[..TINY_PNG.len() - 20]),
            ("fake.png", "image/png", b"\x89PNG\r\n\x1a\nnot a png at all"),
            ("fake.jpg", "image/jpeg", b"\xff\xd8\xff\xe0not a jpeg"),
            ("fake.gif", "image/gif", b"GIF89a\x01"),
            ("fake.webp", "image/webp", b"RIFF\x24\x00\x00\x00WEBPVP8 \x18\x00\x00\x00garbage-garbage-garbage!"),
        ];
        let mut paths = Vec::new();
        for (name, mime, bytes) in corrupt {
            assert!(!image_decodes(mime, bytes), "{name}");
            paths.push(write(name, bytes));
        }
        paths.push(write("ok.png", TINY_PNG));
        let loaded = load_images(&paths).await;
        // Each left out is counted, for the model's note.
        assert_eq!(loaded.damaged, 5);
        let images = loaded.images.as_array().unwrap();
        assert_eq!(images.len(), 1, "{images:?}");
        assert_eq!(images[0]["mimeType"], "image/png");
        assert_eq!(loaded.told("look"), format!("look\n\n{DAMAGED_IMAGES_NOTE}"));
        // A type it does not judge goes as before.
        assert!(image_decodes("image/heic", b"anything"));
    }

    /// A tool's picture is typed by its bytes, and only when they decode.
    #[test]
    fn a_decodable_images_type_is_read_from_its_bytes() {
        assert_eq!(super::decodable_image_mime(TINY_PNG), Some("image/png"));
        for bytes in [&b""[..], b"\x89PNG\r\n\x1a\n", &TINY_PNG[..TINY_PNG.len() / 2], b"<!doctype html>", b"RIFF\0\0\0\0WEBP"] {
            assert_eq!(super::decodable_image_mime(bytes), None, "{bytes:?}");
        }
    }

    /// A real 32x32 grey JPEG, baseline, in base64.
    const BASELINE_JPEG: &str = "/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDABQODxIPDRQSEBIXFRQYHjIhHhwcHj0sLiQySUBMS0dARkVQWnNiUFVtVkVGZIhlbXd7gYKBTmCNl4x9lnN+gXz/wAALCAAgACABAREA/8QAGAAAAwEBAAAAAAAAAAAAAAAAAQIDAAT/xAAtEAACAgEDBAECBAcAAAAAAAABAgMRIRITMQAEIkFhI4EUJFFxMjNCUpGh0f/aAAgBAQAAPwBRHtxGBY9qORTt9ui/UlXA8jnSOftY8q6Z4WlOxHEpKEq0KkiNPY1n+o3WPg8HpWZNzQ6bojI1GQaIYjihpsWfIrmiDjPWmOpEnBO0n8XcTJQF6QNC1j9D4/8AeiRFEHjQvtuhYrR3O4zkk1aqf8kXzwC08m0sMsekrp/KwErqsV5HPya+RdjPS6ZncRG5pA5AhQFUjI4uuSLr9eQT1QzI7bg2pZENB3WoowWz7Fk4/exk11Ldcbki9yYw4onG9NeLUcgYoVVfHApvUNjuozFHLkxx28sho3qY1gnHH+r6aWMO4SRSpA0ntoXvTgHyP716x6BNnrniDTPpDfi2VkbaQ1EFNk5HJo17PkOaPVmjUfUjKpuudfclyBq/tT4HAb0AfQvozARx/TZoVBsSL4yzHFBF9AY+1cCx1PMXY0qLBH/L2EcM8rYJJNYFEfY+7rohSybQRXuUflYnsivTHIvk8ZJ+PH//2Q==";

    /// The same picture as a progressive JPEG of six scans.
    const PROGRESSIVE_JPEG: &str = "/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDABQODxIPDRQSEBIXFRQYHjIhHhwcHj0sLiQySUBMS0dARkVQWnNiUFVtVkVGZIhlbXd7gYKBTmCNl4x9lnN+gXz/wgALCAAgACABAREA/8QAFwABAQEBAAAAAAAAAAAAAAAAAQIAA//aAAgBAQAAAAETZKinnbO//8QAGhAAAwEAAwAAAAAAAAAAAAAAAAERIQIxQf/aAAgBAQABBQKRSnrMRXNKUo0LSDxdcD//xAAlEAACAQMDAgcAAAAAAAAAAAAAARExQVECIWFSoRIyQoGCkrH/2gAIAQEABj8CiITppuyEvaxmM0RNupkW76iGviiKvGCdm+yG/FH6yNShOyqzf6o6uLEq/qNtubswqRkjnyo//8QAIhAAAgEEAgIDAQAAAAAAAAAAAREAITFBUXHwgbFhweHR/9oACAEBAAE/IbCgoCh867eE6JShGzncJFBGyzxeVKwMVw8WH5LgNg10QhUUSxvmIztW0EKTYMkZI1Cp3E++ByGMKBYbbmMabggph33CGANVs6H9mYI6U4RNIGJLJRMUA7Xvv5//2gAIAQEAAAAQCPn/xAAhEAEBAQADAAICAwEAAAAAAAABESEAMUFRYXGBkaHB8f/aAAgBAQABPxApsj4JGtjv9U6cZtLUE9S/VmfT086L0ULchorrURzeKOvxiFgyz4f+uIbbah7NVlT+UvfRqk7F0Jrftn2Wm8hugwFUdWdpZ89i8Yy7CYnXpVz801nJ0QYuaZR2GQkn10YLNrR0bSYudf1eEbEFW9B1+Z5ngteGFqLhVXTtjPXHceA0r3Yf4To8A+F4DADTRZDyDP1OinNl4p8ZVZhE/T7ZwUdp7aTxaXt61frj/9k=";

    /// The JPEG decoder calls a file cut short decoded, so its end is looked
    /// for too: past every scan, and never an EXIF thumbnail's.
    #[test]
    fn a_jpeg_cut_short_does_not_decode() {
        use base64::Engine;
        for (name, encoded) in [("baseline", BASELINE_JPEG), ("progressive", PROGRESSIVE_JPEG)] {
            let whole = base64::engine::general_purpose::STANDARD.decode(encoded).unwrap();
            let scan = whole.windows(2).position(|pair| pair == b"\xff\xda").unwrap();
            let header = scan + 2 + usize::from(u16::from_be_bytes([whole[scan + 2], whole[scan + 3]]));
            let trailing = [&whole[..], b"\0\0more"].concat();
            // The whole picture as its own thumbnail, in an APP1 segment.
            let mut thumbnailed = b"\xff\xd8\xff\xe1".to_vec();
            thumbnailed.extend(u16::try_from(whole.len() + 8).unwrap().to_be_bytes());
            thumbnailed.extend(b"Exif\0\0");
            thumbnailed.extend(&whole);
            let thumbnail = thumbnailed.len() - 2;
            thumbnailed.extend(&whole[2..]);

            for (what, bytes) in [("whole", &whole), ("trailing bytes", &trailing), ("a thumbnail", &thumbnailed)] {
                assert_eq!(super::decodable_image_mime(bytes), Some("image/jpeg"), "{name}: {what}");
            }
            // Past the half, a cut falls within the scans.
            assert!(header < whole.len() / 2, "{name}");
            for (what, bytes) in [
                ("90%", &whole[..whole.len() * 9 / 10]),
                ("half", &whole[..whole.len() / 2]),
                ("the header", &whole[..header]),
                ("no end marker", &whole[..whole.len() - 2]),
                ("half, a thumbnail", &thumbnailed[..thumbnail + whole.len() / 2]),
                ("the header, a thumbnail", &thumbnailed[..thumbnail + header]),
            ] {
                assert_eq!(super::decodable_image_mime(bytes), None, "{name}: {what}");
            }
        }
    }

    /// Nothing damaged, nothing said: the text goes as written.
    #[tokio::test]
    async fn the_damaged_images_note_is_only_told_when_one_was_left_out() {
        let dir = tempfile::tempdir().unwrap();
        let png = dir.path().join("ok.png");
        std::fs::write(&png, TINY_PNG).unwrap();
        let loaded = load_images(&[png.display().to_string()]).await;
        assert_eq!(loaded.damaged, 0);
        assert_eq!(loaded.told("look"), "look");
        assert_eq!(LoadedImages::default().told("hi"), "hi");
        assert_eq!(LoadedImages::default().images, json!([]));
    }

    /// B96 follow-up 9 (Step 3 P2 #2): an image over the decoder's bounds
    /// (a side over [`IMAGE_DECODE_MAX_SIDE`], or pixels over
    /// [`IMAGE_DECODE_MAX_ALLOC`]) is judged from its header alone, without
    /// allocating its pixels, and still goes, as it did before the check.
    #[test]
    fn images_over_the_decoder_bounds_pass_without_being_decoded() {
        // A PNG chunk: length, type, data, CRC-32 over type and data.
        fn chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
            let mut crc = !0u32;
            for byte in kind.iter().chain(data) {
                crc ^= u32::from(*byte);
                for _ in 0..8 {
                    crc = if crc & 1 == 1 { (crc >> 1) ^ 0xedb8_8320 } else { crc >> 1 };
                }
            }
            let mut out = (data.len() as u32).to_be_bytes().to_vec();
            out.extend_from_slice(kind);
            out.extend_from_slice(data);
            out.extend_from_slice(&(!crc).to_be_bytes());
            out
        }
        // An 8-bit greyscale PNG of `width` x `height` whose one IDAT holds a
        // single pixel: only its header is honest.
        let png = |width: u32, height: u32| {
            let mut ihdr = width.to_be_bytes().to_vec();
            ihdr.extend_from_slice(&height.to_be_bytes());
            ihdr.extend_from_slice(&[8, 0, 0, 0, 0]);
            let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
            bytes.extend(chunk(b"IHDR", &ihdr));
            bytes.extend(chunk(b"IDAT", b"\x78\x9c\x63\x60\x00\x00\x00\x02\x00\x01"));
            bytes.extend(chunk(b"IEND", b""));
            bytes
        };
        // The helper's own 1x1 is TINY_PNG, byte for byte.
        assert_eq!(png(1, 1), TINY_PNG);
        let started = std::time::Instant::now();
        // Too wide: refused from the header.
        assert!(image_decodes("image/png", &png(IMAGE_DECODE_MAX_SIDE + 1, 1)));
        // Within each side, but 244 MiB of pixels: refused before allocating.
        assert!(image_decodes("image/png", &png(16_000, 16_000)));
        assert!(
            started.elapsed() < std::time::Duration::from_secs(5),
            "judged without decoding: {:?}",
            started.elapsed()
        );
        // Within both bounds but cut short: still damaged.
        assert!(!image_decodes("image/png", &png(64, 64)));
    }

    /// Upstream #1853: a 2 GiB sparse file, `/dev/zero` and a FIFO named
    /// `.png` are skipped without being read; the one real PNG still inlines.
    /// ACP (Antigravity) shares this loader.
    #[tokio::test]
    async fn huge_and_non_regular_files_are_skipped_without_reading() {
        let dir = tempfile::tempdir().unwrap();
        let png = dir.path().join("ok.png");
        std::fs::write(&png, TINY_PNG).unwrap();

        let huge = dir.path().join("huge.bin");
        let file = std::fs::File::create(&huge).unwrap();
        file.set_len(2 * 1024 * 1024 * 1024).unwrap();
        drop(file);

        let mut paths = vec![huge.display().to_string(), png.display().to_string()];
        #[cfg(unix)]
        {
            let zero = dir.path().join("zero.png");
            std::os::unix::fs::symlink("/dev/zero", &zero).unwrap();
            paths.push(zero.display().to_string());
            let fifo = dir.path().join("pipe.png");
            let c_path = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
            // SAFETY: a valid NUL-terminated path.
            assert_eq!(unsafe { libc::mkfifo(c_path.as_ptr(), 0o600) }, 0);
            paths.push(fifo.display().to_string());
        }

        let images = tokio::time::timeout(std::time::Duration::from_secs(10), load_images(&paths))
            .await
            .expect("loading attachments hung");
        assert_eq!(images.damaged, 0, "skipped unread is not damaged");
        let images = images.images.as_array().unwrap();
        assert_eq!(images.len(), 1);
        assert_eq!(images[0]["mimeType"], "image/png");
    }
}

#[cfg(test)]
mod overflow_tests {
    use super::{
        OVERFLOW_BACKSTOPS_PER_TURN, OverflowBackstop, is_context_overflow, overflow_retry_failed,
    };
    use serde_json::{Value, json};

    #[test]
    fn overflow_wordings_match_case_aside_and_rate_limits_do_not() {
        for error in [
            "Model rejected the request or context limits",
            "400 {\"error\":{\"code\":\"context_length_exceeded\"}}",
            "This model's maximum context length is 128000 tokens",
            "prompt is too long: 214290 tokens > 200000 maximum",
            "Input exceeds the Context Window of this model",
            "Too many tokens in the request",
        ] {
            assert!(is_context_overflow(error), "{error}");
        }
        for error in [
            "mock provider failure",
            "529 overloaded",
            "Rate limit reached: too many tokens per minute",
            "Throttling error: Too many tokens, please wait before trying again.",
            "ThrottlingException: context window busy",
            "429 Too Many Requests: too many tokens",
            "503 Service Unavailable: maximum context capacity reached",
            "",
        ] {
            assert!(!is_context_overflow(error), "{error}");
        }
    }

    #[test]
    fn a_failed_retry_keeps_the_first_error() {
        assert_eq!(
            overflow_retry_failed("a", "a"),
            "a (still failing after compacting the conversation and retrying once)"
        );
        let both = overflow_retry_failed("b", "context limits");
        assert!(both.starts_with("b ") && both.contains("context limits"), "{both}");
    }

    const OVERFLOW: &str = "pill API error (400): \"Model rejected the request or context limits\"";

    fn frame(kind: &str) -> Value {
        json!({ "type": kind, "reason": "threshold" })
    }
    fn step(stop: &str) -> Value {
        json!({"type":"message_end","message":{"role":"assistant","content":[],"stopReason":stop}})
    }
    fn overflow() -> Value {
        json!({"type":"message_end","message":{"role":"assistant","content":[],"stopReason":"error","errorMessage":OVERFLOW}})
    }
    fn play(backstop: &mut OverflowBackstop, frames: &[Value]) {
        for frame in frames {
            backstop.observe(frame);
        }
    }
    /// The backstop runs to its retry: `compact` (Pi reports it like its
    /// own) answered, continue nudge sent.
    fn run_backstop(backstop: &mut OverflowBackstop) {
        assert!(backstop.available());
        backstop.start(OVERFLOW.into());
        play(
            backstop,
            &[frame("compaction_start"), frame("compaction_end")],
        );
        backstop.retried = true;
    }

    #[test]
    fn a_productive_step_after_a_threshold_compaction_rearms_the_backstop() {
        let mut backstop = OverflowBackstop::default();
        play(&mut backstop, &[step("toolUse"), frame("compaction_start")]);
        assert!(!backstop.available(), "latched while Pi compacts");
        backstop.observe(&frame("compaction_end"));
        assert!(
            !backstop.available(),
            "latched until a step succeeds after it"
        );
        // The turn goes on productively over the compacted context, then
        // outgrows it: this overflow gets the backstop.
        play(
            &mut backstop,
            &[step("toolUse"), step("toolUse"), overflow()],
        );
        assert!(backstop.available());
        run_backstop(&mut backstop);
        assert_eq!(backstop.original.as_deref(), Some(OVERFLOW));
        assert_eq!(backstop.started, 1);
    }

    #[test]
    fn an_overflow_straight_after_a_compaction_is_surfaced_not_compacted_again() {
        for (start, end) in [
            ("compaction_start", "compaction_end"),
            ("auto_compaction_start", "auto_compaction_end"),
        ] {
            let mut backstop = OverflowBackstop::default();
            // Pi's own overflow recovery: compact, retry, overflow again.
            play(
                &mut backstop,
                &[overflow(), frame(start), frame(end), overflow()],
            );
            assert!(!backstop.available(), "{start}");
            // An interrupted step is no progress either.
            backstop.observe(&step("aborted"));
            assert!(!backstop.available(), "{start}");
            assert_eq!(backstop.started, 0);
        }
    }

    #[test]
    fn steps_reported_while_pi_compacts_are_not_progress_after_it() {
        let mut backstop = OverflowBackstop::default();
        play(&mut backstop, &[frame("compaction_start"), step("stop")]);
        assert!(!backstop.available());
        play(&mut backstop, &[frame("compaction_end"), overflow()]);
        assert!(!backstop.available());
        // A user message is not a model step.
        backstop.observe(&json!({"type":"message_end","message":{"role":"user","content":[]}}));
        assert!(!backstop.available());
        backstop.observe(&step("stop"));
        assert!(backstop.available());
    }

    #[test]
    fn a_retry_that_overflows_again_is_surfaced_and_one_that_progresses_rearms() {
        let mut backstop = OverflowBackstop::default();
        run_backstop(&mut backstop);
        // The backstop's own `compact` is not Pi compacting on its own.
        assert!(!backstop.pi_compacted);
        // The retry overflows straight away: surfaced, keeping the original.
        backstop.observe(&overflow());
        assert!(!backstop.available());
        assert!(backstop.retried && backstop.original.is_some());

        let mut backstop = OverflowBackstop::default();
        run_backstop(&mut backstop);
        // The retry gets the turn going again: a later overflow is new.
        play(
            &mut backstop,
            &[step("toolUse"), step("toolUse"), overflow()],
        );
        assert!(backstop.available());
        assert!(!backstop.retried && backstop.original.is_none());
    }

    #[test]
    fn a_cut_off_or_unexplained_step_is_not_progress() {
        let unexplained = json!({"type":"message_end","message":{"role":"assistant","content":[]}});
        for not_progress in [step("length"), step("pause"), unexplained] {
            // Past Pi's own compaction: the latch holds.
            let mut backstop = OverflowBackstop::default();
            play(
                &mut backstop,
                &[frame("compaction_start"), frame("compaction_end")],
            );
            backstop.observe(&not_progress);
            assert!(backstop.pi_compacted, "{not_progress}");
            assert!(!backstop.available(), "{not_progress}");
            // Past the backstop's retry: the retry guard holds.
            let mut backstop = OverflowBackstop::default();
            run_backstop(&mut backstop);
            backstop.observe(&not_progress);
            assert!(backstop.retried, "{not_progress}");
            assert_eq!(
                backstop.original.as_deref(),
                Some(OVERFLOW),
                "{not_progress}"
            );
            assert!(!backstop.available(), "{not_progress}");
        }
    }

    #[test]
    fn steps_reported_while_a_compaction_runs_keep_the_retry_guard() {
        let mut backstop = OverflowBackstop::default();
        run_backstop(&mut backstop);
        // A compaction starts while the retry runs: a step reported before
        // it ends does not release the guard, and does not latch either.
        play(&mut backstop, &[frame("compaction_start"), step("stop")]);
        assert!(backstop.pi_compacting && !backstop.pi_compacted);
        assert!(backstop.retried && backstop.original.is_some());
        play(&mut backstop, &[frame("compaction_end"), step("stop")]);
        assert!(!backstop.retried && backstop.original.is_none());
        assert!(backstop.available());
    }

    #[test]
    fn a_turn_runs_at_most_its_cap_of_backstops() {
        let mut backstop = OverflowBackstop::default();
        for _ in 0..OVERFLOW_BACKSTOPS_PER_TURN {
            run_backstop(&mut backstop);
            play(&mut backstop, &[step("stop"), overflow()]);
        }
        assert_eq!(backstop.started, OVERFLOW_BACKSTOPS_PER_TURN);
        assert!(!backstop.available(), "the cap holds even after progress");
    }
}

#[cfg(test)]
mod code_mode_tests {
    use super::{CODE_MODE_TOOL, NO_CODE_MODE_TOOL, code_mode_settings, write_code_mode_settings};
    use serde_json::{Value, json};

    fn read(body: &str) -> Value {
        serde_json::from_str(body).unwrap()
    }

    /// On: `+codemode` among the default tools and Code Mode on with no
    /// inline budget, every other key kept; off: taken out and turned off;
    /// already so: nothing to write.
    #[test]
    fn code_mode_is_switched_in_pis_settings_and_nothing_else_is_touched() {
        let fresh = read(&code_mode_settings(None, true).unwrap().unwrap());
        assert_eq!(fresh, json!({"defaultTools": [CODE_MODE_TOOL], "codemode": {"mode": "on", "inlineBudget": 0}}));
        let off_fresh = read(&code_mode_settings(None, false).unwrap().unwrap());
        assert_eq!(off_fresh, json!({"defaultTools": [NO_CODE_MODE_TOOL]}), "off: a removal, never `[]` (no tools in Pi 1.10)");

        let theirs = r#"{"defaultModel":"pill/gpt","defaultTools":["read","bash"],"codemode":{"inlineBudget":4000,"timeoutMs":9},"lastChangelogVersion":"1.10.0"}"#;
        let on = read(&code_mode_settings(Some(theirs), true).unwrap().unwrap());
        assert_eq!(on, json!({"defaultModel":"pill/gpt","defaultTools":["read","bash",CODE_MODE_TOOL],"codemode":{"mode":"on","inlineBudget":0,"timeoutMs":9},"lastChangelogVersion":"1.10.0"}));
        let on_text = serde_json::to_string(&on).unwrap();
        assert_eq!(code_mode_settings(Some(&on_text), true).unwrap(), None, "already on: as it is");

        let off = read(&code_mode_settings(Some(&on_text), false).unwrap().unwrap());
        assert_eq!(off, json!({"defaultModel":"pill/gpt","defaultTools":["read","bash",NO_CODE_MODE_TOOL],"codemode":{"inlineBudget":0,"timeoutMs":9},"lastChangelogVersion":"1.10.0"}));
        assert!(off["codemode"].get("mode").is_none(), "Pi's schema knows only `on` and `only`: never `off`");
        let off_text = serde_json::to_string(&off).unwrap();
        assert_eq!(code_mode_settings(Some(&off_text), false).unwrap(), None, "already off: as it is");

        // Off after on (Pill's own default written first): Pi's defaults
        // stay, only Code Mode goes; and on again puts it back.
        let defaulted = code_mode_settings(None, true).unwrap().unwrap();
        let turned_off = read(&code_mode_settings(Some(&defaulted), false).unwrap().unwrap());
        assert_eq!(turned_off, json!({"defaultTools": [NO_CODE_MODE_TOOL], "codemode": {"inlineBudget": 0}}));
        let turned_on = read(&code_mode_settings(Some(&serde_json::to_string(&turned_off).unwrap()), true).unwrap().unwrap());
        assert_eq!(turned_on, json!({"defaultTools": [CODE_MODE_TOOL], "codemode": {"mode": "on", "inlineBudget": 0}}));
        // Off wins over a mode of the member's own (`only`).
        let only = read(&code_mode_settings(Some(r#"{"codemode":{"mode":"only"}}"#), false).unwrap().unwrap());
        assert_eq!(only, json!({"defaultTools": [NO_CODE_MODE_TOOL], "codemode": {}}));

        // A blank file reads as none.
        assert!(code_mode_settings(Some("  \n"), true).unwrap().is_some());
        // Shapes Pill does not know are Pi's to read: left alone.
        for body in ["[1]", "not json", r#"{"defaultTools":"read"}"#, r#"{"codemode":true}"#] {
            assert!(code_mode_settings(Some(body), true).is_err(), "{body}");
        }
    }

    /// The file in the run's agent folder is written whole, only when it
    /// changes, and one Pill cannot read is never written over.
    #[test]
    fn pis_settings_file_is_written_in_place_and_kept_when_unreadable() {
        let dir = std::env::temp_dir().join(format!("pi-code-mode-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        write_code_mode_settings(&dir, true);
        assert_eq!(read(&std::fs::read_to_string(&path).unwrap())["codemode"]["mode"], "on");
        std::fs::write(&path, r#"{"theme":"dark","defaultTools":["+codemode"],"codemode":{"mode":"on","inlineBudget":0}}"#).unwrap();
        write_code_mode_settings(&dir, false);
        let off = read(&std::fs::read_to_string(&path).unwrap());
        assert_eq!(off, json!({"theme":"dark","defaultTools":[NO_CODE_MODE_TOOL],"codemode":{"inlineBudget":0}}));
        std::fs::write(&path, "{broken").unwrap();
        write_code_mode_settings(&dir, true);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{broken");
        let left: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|entry| entry.unwrap().file_name()).collect();
        assert_eq!(left, vec![std::ffi::OsString::from("settings.json")], "nothing staged is left behind");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A run's Code Mode is part of its launch: turning it is a new Pi,
    /// never the live one reconfigured.
    #[test]
    fn turning_code_mode_starts_a_new_pi() {
        use crate::Harness;
        let pi = super::PiHarness::new();
        let on: zeron_proto::RunRequest = serde_json::from_value(json!({
            "prompt": "",
            "harness": null,
            "model": null,
            "reasoning": null,
            "cwd": "/w",
            "sandbox": zeron_proto::SandboxLevel::ReadOnly,
            "resume": null,
        }))
        .unwrap();
        let mut off = on.clone();
        off.env.insert(crate::CODE_MODE_ENV.into(), "0".into());
        assert!(pi.reconfigures_in_place(&on, &on.clone()));
        assert!(!pi.reconfigures_in_place(&on, &off));
        assert!(!pi.reconfigures_in_place(&off, &on));
    }
}

#[cfg(test)]
mod bare_tests {
    use super::{PI_NO_MCP, bare_args, gateway_extension, system_prompt_file};
    use std::collections::BTreeMap;
    use std::path::Path;

    #[test]
    fn a_bare_gateway_job_loads_the_hosts_provider_extension_alone() {
        let dir = tempfile::tempdir().unwrap();
        let agent = dir.path().join("agent");
        std::fs::create_dir_all(agent.join("extensions")).unwrap();
        let pill = agent.join("extensions").join("pill.ts");
        let env = |models_at: &str| {
            BTreeMap::from([
                ("PILL_MODELS_AT".to_owned(), models_at.to_owned()),
                ("PI_CODING_AGENT_DIR".to_owned(), agent.to_string_lossy().into_owned()),
            ])
        };
        assert_eq!(gateway_extension(&env("http://hub:1")), None, "no file yet");
        std::fs::write(&pill, "export default () => {}").unwrap();
        assert_eq!(gateway_extension(&env("http://hub:1")), Some(pill.clone()));
        assert_eq!(gateway_extension(&env(" ")), None, "on its own account: no gateway");
        assert_eq!(gateway_extension(&BTreeMap::from([("PILL_MODELS_AT".to_owned(), "http://hub:1".to_owned())])), None);
        let args = bare_args(Path::new("/tmp/s.md"), Some(&PI_NO_MCP), Some(&pill));
        for flag in ["--no-extensions", "--no-tools"] {
            assert!(args.iter().any(|a| a == flag), "{flag}: {args:?}");
        }
        let at = args.iter().position(|a| a == "--extension").unwrap();
        assert_eq!(args[at + 1], pill.to_string_lossy());
        assert_eq!(args.iter().filter(|a| *a == "--extension").count(), 1);
        assert!(!bare_args(Path::new("/tmp/s.md"), Some(&PI_NO_MCP), None).iter().any(|a| a == "--extension"));
    }

    #[test]
    fn a_bare_system_job_runs_pi_with_no_tools_session_or_context() {
        let (_dir, file) = system_prompt_file("You summarize evidence.").unwrap();
        let args = bare_args(&file, Some(&PI_NO_MCP), None);
        let at = args.iter().position(|a| a == "--system-prompt").unwrap();
        // The file's path, never its words: those are in the file alone.
        assert_eq!(args[at + 1], file.to_string_lossy());
        assert!(!args.iter().any(|a| a.contains("summarize")), "{args:?}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "You summarize evidence.");
        for flag in [
            "--no-session",
            "--no-tools",
            "--no-extensions",
            "--no-skills",
            "--no-prompt-templates",
            "--no-context-files",
            "--no-approve",
            "--no-mcp",
        ] {
            assert!(args.iter().any(|a| a == flag), "{flag} missing: {args:?}");
        }
        // No resume, session or tool selection rides along.
        for banned in ["--session", "--continue", "--resume", "--tools", "-e", "--extension"] {
            assert!(!args.iter().any(|a| a == banned), "{banned}: {args:?}");
        }
        // A Pi before `--no-mcp` (MCP is a built-in extension there, which
        // `--no-extensions` leaves out) is not handed a flag it lacks.
        let old = bare_args(Path::new("/tmp/s.md"), Some(&semver::Version::new(0, 99, 2)), None);
        assert!(!old.iter().any(|a| a == "--no-mcp"), "{old:?}");
        assert!(bare_args(Path::new("/tmp/s.md"), None, None).iter().any(|a| a == "--no-mcp"));
    }

    /// A bare run's system prompt is in a file for its user alone, in a
    /// folder for its user alone, and both go with the run.
    #[test]
    fn a_bare_runs_system_prompt_file_is_private_and_goes_with_it() {
        let (dir, file) = system_prompt_file("Vocabulary: Zeron, Pill.").unwrap();
        let folder = dir.path().to_path_buf();
        assert!(file.starts_with(&folder));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
            assert_eq!(std::fs::metadata(&folder).unwrap().permissions().mode() & 0o777, 0o700);
        }
        drop(dir);
        assert!(!folder.exists() && !file.exists());
    }

    #[test]
    fn the_mcp_bridge_waits_as_long_as_codex_does() {
        assert!(include_str!("mcp.mjs").contains(r#"method === "tools/call" ? 3_720_000 : 15_000"#));
    }
}

#[cfg(test)]
mod thinking_tests {
    use super::thinking_level;

    fn levels(names: &[&str]) -> Vec<String> {
        names.iter().map(|s| (*s).to_owned()).collect()
    }

    /// Pi is set to the highest level offered at or below the one asked, as
    /// it always was.
    #[test]
    fn a_level_clamps_down_to_the_nearest_offered() {
        let pi = levels(&["off", "minimal", "low", "medium", "high"]);
        assert_eq!(thinking_level("max", &pi), Some("high"));
        assert_eq!(thinking_level("xhigh", &pi), Some("high"));
        assert_eq!(thinking_level("medium", &pi), Some("medium"));
        assert_eq!(thinking_level("persistent", &pi), Some("high"));
        assert_eq!(thinking_level("ultracode", &pi), Some("high"), "ultracode is xhigh");
        assert_eq!(thinking_level("ultrathink", &pi), Some("high"), "no known name: the highest");
        let wide = levels(&["off", "low", "medium", "high", "xhigh", "max"]);
        assert_eq!(thinking_level("ultracode", &wide), Some("xhigh"));
        assert_eq!(thinking_level("ultrathink", &wide), Some("max"));
    }

    /// With nothing offered at or below it, Pi is set to the lowest level
    /// above it rather than failing the turn, and never to `off` unless
    /// asked or the only level there is.
    #[test]
    fn a_level_with_nothing_below_it_clamps_up_never_to_off() {
        let fixture = levels(&["off", "low", "medium", "high"]);
        assert_eq!(thinking_level("minimal", &fixture), Some("low"));
        assert_eq!(thinking_level("off", &fixture), Some("off"));
        let ladder = levels(&["low", "high", "max"]);
        assert_eq!(thinking_level("minimal", &ladder), Some("low"));
        assert_eq!(thinking_level("off", &ladder), Some("low"));
        assert_eq!(thinking_level("medium", &ladder), Some("low"));
        assert_eq!(thinking_level("xhigh", &ladder), Some("high"));
        assert_eq!(thinking_level("high", &levels(&["off"])), Some("off"), "the only level");
        assert_eq!(thinking_level("high", &[]), None);
        assert_eq!(thinking_level("high", &levels(&["turbo"])), None, "nothing Pi names");
    }
}
