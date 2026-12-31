//! Meta's Muse Code agent, driven natively over the Muse Session Protocol
//! (MSP): `muse serve` speaking newline-delimited JSON-RPC 2.0 on stdio —
//! the protocol Muse's own SDK drives, with no adapter in between.
//!
//! - One host process per Zeron runtime, one session in it ([`session`]).
//!   The session is resumed by id on the next runtime; one the host no
//!   longer has starts fresh with a visible notice.
//! - Turns end on the host's `turn/completed`, including the turns Muse
//!   starts itself when background subagents finish, so the turn end is
//!   deterministic. Steers ride `turn/start` with `ifBusy: "steer"`, a stop
//!   is `turn/interrupt` and leaves the host (and its background agents)
//!   running. A model retry Muse schedules mid-turn rewinds what the failed
//!   attempt streamed ([`AgentEvent::AttemptReset`]); a failed turn's typed
//!   `TurnError` (kind, quota, request denied) is said in plain words.
//! - Protocol: MSP v1 as Muse Code 1.4.28 serves it. The account host opts
//!   into the experimental surface, and so does a coding session, for one
//!   member: it starts the MCP servers the host gives it and none a folder's
//!   `.mcp.json` names ([`own_servers`]). In an Isolated VM the driver never
//!   says the folder is trusted, so that its hooks do not run ([`host::Mode`]).
//! - The model catalog and title generation run on a separate read-only
//!   host (`--disable-shell --disable-write --no-session-log`).
//! - Full access is `allowAll` with the `:unrestricted` profile outside the
//!   sandbox; supervised is `promptUnmatched` with `:ask-me` in it, each
//!   approval asked of the person. Either way every stage of a staged
//!   approval (`a && b` is two) is answered: Muse does not carry `allowAll`
//!   to workflow children, and each stage waits on its own decision.
//! - The host's environment drops an inherited `META_API_KEY` (so the
//!   user's own Muse login is used) and turns off Muse's self-update.
pub mod account;
mod catalog;
mod host;
mod normalize;
mod own_servers;
mod rpc;
mod session;

use std::path::{Path, PathBuf};
use std::time::Duration;

pub use own_servers::ADMISSION_ENV as SESSION_MCP_ADMISSION_ENV;

/// The host's mark (in [`RunRequest::env`]) naming the MCP servers it adds
/// to the session on the way to a Muse Code that runs whole in an Isolated
/// VM, a JSON array: this driver is told none of them, and Muse names each in
/// its answer ([`own_servers`]). Read only beside [`crate::ISOLATED_VM_ENV`];
/// never reaches the child itself.
pub const GUEST_SERVERS_ENV: &str = "ZERON_MUSE_GUEST_MCP_SERVERS";

use async_trait::async_trait;
use futures::{StreamExt, stream::BoxStream};
use serde_json::json;
use tokio::sync::mpsc;
use zeron_proto::{
    AccessMode, AgentEvent, HarnessId, Model, ReasoningLevel, RunRequest, SteeringMode,
};

use crate::{Harness, HarnessError, RunControls, WatchdogConfig};
use host::{Host, Mode};

/// The Muse Code harness. Construct with [`MuseHarness::new`]; tests point it
/// at a fake CLI with [`MuseHarness::with_executable`].
pub struct MuseHarness {
    executable: Option<PathBuf>,
    models_cache: crate::catalog::Catalog,
    interrupt_grace: Duration,
    kill_grace: Duration,
    stop_deadline: Duration,
    /// The mid-turn watchdog's bounds (see [`crate::watchdog`]), before the
    /// environment's overrides.
    watchdog: WatchdogConfig,
}

impl Default for MuseHarness {
    fn default() -> Self {
        Self {
            executable: None,
            models_cache: Default::default(),
            interrupt_grace: Duration::from_secs(2),
            kill_grace: Duration::from_secs(2),
            stop_deadline: session::DEFAULT_STOP_DEADLINE,
            watchdog: WatchdogConfig::default(),
        }
    }
}

impl MuseHarness {
    pub fn new() -> Self {
        Self::default()
    }

    /// Use a fixed CLI binary instead of PATH/known-location resolution.
    pub fn with_executable(mut self, path: impl Into<PathBuf>) -> Self {
        self.executable = Some(path.into());
        self
    }

    /// Tune how long a teardown waits for Muse to confirm the stop, and the
    /// SIGTERM→SIGKILL grace after it.
    pub fn with_graces(mut self, interrupt: Duration, kill: Duration) -> Self {
        self.interrupt_grace = interrupt;
        self.kill_grace = kill;
        self
    }

    /// Tune how long a turn stop Muse does not confirm is waited for before
    /// the host is retired (see [`session::DEFAULT_STOP_DEADLINE`]).
    pub fn with_stop_deadline(mut self, stop_deadline: Duration) -> Self {
        self.stop_deadline = stop_deadline;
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
            .or_else(|| std::env::var_os("MUSE_EXECUTABLE").map(PathBuf::from))
        {
            return crate::executable::validate_native_override(&path);
        }
        let home = crate::executable::home_or_current_dir();
        crate::executable::find_on_paths(
            "muse",
            vec![
                home.join(".local/bin/muse"),
                PathBuf::from("/opt/homebrew/bin/muse"),
                PathBuf::from("/usr/local/bin/muse"),
            ],
        )
        .ok_or_else(|| {
            HarnessError::NotInstalled(
                "Muse Code CLI: install it (curl -fsSL https://dev.meta.ai/install.sh | bash) or \
                 set MUSE_EXECUTABLE"
                    .into(),
            )
        })
    }

    /// `model/list` from a short-lived read-only host.
    async fn discover_models(&self) -> Result<Vec<Model>, HarnessError> {
        let exe = self.resolve_executable()?;
        let cwd = std::env::current_dir()?;
        let mut host = Host::spawn(&exe, &cwd, Mode::ReadOnly, &Default::default())?;
        let grace = self.kill_grace;
        let result = tokio::time::timeout(Duration::from_secs(20), async {
            host.initialize(true).await?;
            host.call("model/list", json!({}), &mut Vec::new())
                .await?
                .map_err(|failure| host::failed("model/list", &failure))
        })
        .await
        .unwrap_or_else(|_| {
            Err(HarnessError::Protocol(
                "Muse model discovery timed out".into(),
            ))
        });
        host.shutdown(grace).await;
        let entries = catalog::entries(&result?);
        for entry in &entries {
            tracing::debug!(
                target: "zeron_harness::muse",
                model = %entry.model.id,
                default = entry.is_default,
                default_effort = ?entry.default_effort,
                context_limit = ?entry.context_limit,
                output_limit = ?entry.output_limit,
                "Muse catalog row"
            );
        }
        let models: Vec<Model> = entries.into_iter().map(|entry| entry.model).collect();
        if models.is_empty() {
            return Err(HarnessError::Protocol(
                "Muse returned no models; run `muse` and sign in with /login".into(),
            ));
        }
        Ok(models)
    }

    fn start(
        &self,
        request: RunRequest,
        controls: RunControls,
        read_only: bool,
    ) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
        let exe = crate::run_executable(&request, "MUSE_EXECUTABLE").unwrap_or_else(|| self.resolve_executable())?;
        let mode = if read_only {
            Mode::ReadOnly
        } else {
            Mode::Session {
                sandbox: !full_access(&request)
                    && request.sandbox != zeron_proto::SandboxLevel::DangerFullAccess,
                trusted: !request.env.contains_key(crate::ISOLATED_VM_ENV),
            }
        };
        let host = Host::spawn(&exe, Path::new(&request.cwd), mode, &request.env)?;
        let (tx, rx) = mpsc::channel(256);
        let kill_grace = self.kill_grace;
        let interrupt_grace = self.interrupt_grace;
        let stop_deadline = self.stop_deadline;
        let watchdog = crate::watchdog::TurnWatchdog::new(WatchdogConfig::resolve(self.watchdog));
        tokio::spawn(async move {
            let mut runner = session::Runner::new(host, tx, request, read_only);
            runner.stop_deadline = stop_deadline;
            runner.watchdog = watchdog;
            // The lease lives through shutdown even if the consumer drops its stream.
            let RunControls {
                realtime: _,
                execution_lease: _lease,
                request_input,
                mut steering,
                interrupt,
                turn,
            } = controls;
            runner.input = Some(runner.waits.wrap(request_input));
            runner.turn = turn;
            let consumer = runner.tx.clone();
            let result = tokio::select! {
                result = runner.run(&mut steering) => result,
                _ = interrupt.cancelled() => { runner.interrupt(interrupt_grace).await; Ok(()) },
                _ = consumer.closed() => Ok(()),
            };
            if let Err(error) = result {
                // The first symptom of a crash is usually the pipe's ("Muse
                // stdout closed"), racing the exit itself: give the exit and
                // the stderr tail a moment so the message names the crash (as
                // the Pi driver does).
                let status =
                    tokio::time::timeout(crate::EXIT_DRAIN_TIMEOUT, runner.host.child.wait())
                        .await
                        .ok()
                        .and_then(Result::ok);
                runner.error = Some(if status.is_some() {
                    // Bounded (T3 Code / Zed's 250 ms exit drain): a
                    // grandchild holding stderr open must not wedge the end.
                    runner.host.drain_stderr().await;
                    crate::crash_message("Muse", status, &runner.host.tail)
                } else {
                    error.to_string()
                });
            }
            if runner.retired_by_stop {
                // Muse never confirmed the stop: the mailbox closes, so no
                // prompt lands in the host that is going, and the turn ends
                // stopped now, before the host's shutdown grace (the
                // engine's settle for the stop is not spent waiting on it).
                // The stream stays open until the host is gone.
                drop(steering);
                let _ = runner.finish().await;
            }
            runner.host.shutdown(kill_grace).await;
            // A turn still open (a teardown, a crash) ends here; one settled
            // above says nothing more.
            let _ = runner.finish().await;
        });
        Ok(
            futures::stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|v| (v, rx)) })
                .boxed(),
        )
    }
}

#[async_trait]
impl Harness for MuseHarness {
    fn id(&self) -> HarnessId {
        HarnessId::Muse
    }
    /// It starts a wake turn of its own when a background subagent ends.
    fn wakes_on_background(&self) -> bool {
        true
    }
    fn display_name(&self) -> &str {
        "Muse Code"
    }
    fn supports_steering(&self) -> bool {
        true
    }
    /// `turn/steer` lands at the running turn's next model step.
    fn steering_mode(&self) -> SteeringMode {
        SteeringMode::StepBoundary
    }
    /// Tiers are per model (`model/list` variants).
    fn reasoning_levels(&self) -> &[ReasoningLevel] {
        &[]
    }
    /// Supervised asks for what Muse's policy does not already allow; full
    /// access is `allowAll` outside the sandbox. Muse has no plan mode.
    fn access_modes(&self) -> &[AccessMode] {
        &[AccessMode::Supervised, AccessMode::FullAccess]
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
    fn stops_turn_in_place(&self) -> bool {
        true
    }
    /// The launch reads the sandbox and approval posture; the model moves
    /// with `session/setModel` and the effort rides each turn.
    fn same_runtime(&self, live: &RunRequest, next: &RunRequest) -> bool {
        live.model == next.model
            && live.reasoning == next.reasoning
            && crate::same_model_options(&live.model_options, &next.model_options)
            && launch_matches(live, next)
    }
    fn reconfigures_in_place(&self, live: &RunRequest, next: &RunRequest) -> bool {
        launch_matches(live, next)
    }
    async fn models(&self) -> Result<Vec<Model>, HarnessError> {
        Ok(self.model_catalog(false).await?.models)
    }
    fn model_context(&self) -> Result<Option<crate::ModelContext>, HarnessError> {
        crate::model_context::context(HarnessId::Muse, &self.resolve_executable()?, &[]).map(Some)
    }
    async fn model_catalog(&self, force: bool) -> Result<crate::ModelCatalog, HarnessError> {
        self.models_cache
            .get_with_timeout(
                force,
                Duration::from_secs(25),
                || Ok(self.model_context()?.expect("Muse model context").key()),
                || self.discover_models(),
            )
            .await
    }
    fn fallback_models(&self) -> Vec<Model> {
        vec![Model {
            default: false,
            id: "muse-spark-1.3".into(),
            label: "Muse Spark 1.3".into(),
            provider: None,
            description: Some("Muse Code's default coding model".into()),
            reasoning_levels: vec![
                ReasoningLevel::Low,
                ReasoningLevel::Medium,
                ReasoningLevel::High,
                ReasoningLevel::XHigh,
                ReasoningLevel::Max,
            ],
            options: vec![],
        }]
    }
    /// A read-only session (no shell, no writes, approvals denied) asked
    /// for the title as quoted data.
    async fn run_title(
        &self,
        request: RunRequest,
        controls: RunControls,
    ) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
        crate::approval::remember_pre_approved(&request.extra_mcp);
        refuse_bare(&request)?;
        self.start(request, controls, true)
    }
    async fn run(
        &self,
        request: RunRequest,
        controls: RunControls,
    ) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
        refuse_bare(&request)?;
        self.start(request, controls, false)
    }
}

/// A host's bare system job is refused: even Muse's read-only host keeps
/// its read tools and the user's configured servers. Muse Code 1.4.28's
/// `SessionConfig.developerPrompt` replaces the settings-derived developer
/// instructions, but it turns no tool off, so it cannot make a run bare; the
/// title run uses it for its instructions ([`session`]).
fn refuse_bare(request: &RunRequest) -> Result<(), HarnessError> {
    match request.bare_system_prompt {
        Some(_) => Err(crate::bare_unsupported("Muse Code")),
        None => Ok(()),
    }
}

/// Whether `request` runs without asking: allow everything, unsandboxed.
pub(super) fn full_access(request: &RunRequest) -> bool {
    request.auto_approve || request.access.is_full_access()
}

fn launch_matches(live: &RunRequest, next: &RunRequest) -> bool {
    live.cwd == next.cwd
        && full_access(live) == full_access(next)
        && live.sandbox == next.sandbox
        && live.env == next.env
        && live.mcp == next.mcp
        && live.extra_mcp == next.extra_mcp
}

#[cfg(test)]
mod skill_home_tests {
    use super::*;

    /// Muse reads its skills from its configuration folder
    /// (`XDG_CONFIG_HOME`): a thread's own folder in place of the shared one
    /// is a new process, never adopted in place.
    #[test]
    fn a_new_configuration_folder_is_a_new_process() {
        let shared = RunRequest {
            prompt: "hi".into(),
            prompt_prefix: None,
            harness: None,
            model: None,
            reasoning: None,
            model_options: Default::default(),
            cwd: "/tmp".into(),
            sandbox: zeron_proto::SandboxLevel::WorkspaceWrite,
            auto_approve: true,
            access: Default::default(),
            plan: false,
            resume: None,
            attachments: vec![],
            worktree: None,
            mcp: None,
            extra_mcp: vec![],
            env: std::collections::BTreeMap::from([("XDG_CONFIG_HOME".to_owned(), "/data/homes/muse/xdg/config".to_owned())]),
            bare_system_prompt: None,
        };
        let mut own = shared.clone();
        own.env.insert("XDG_CONFIG_HOME".into(), "/data/threads/thr_1/.pill-skills/xdg-config".into());
        let harness = MuseHarness::new();
        assert!(!harness.same_runtime(&shared, &own));
        assert!(!harness.reconfigures_in_place(&shared, &own));
        assert!(harness.same_runtime(&own, &own.clone()));
    }
}
