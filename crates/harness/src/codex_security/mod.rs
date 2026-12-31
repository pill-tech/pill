//! Codex Security harness (`codex-security`): OpenAI's
//! `@openai/codex-security` as a native, dual-capability driver.
//!
//! - **Interactive thread (default):** [`crate::CodexHarness`]'s `app-server`
//!   JSON-RPC engine, run on the package's own bundled native `codex`
//!   (its `codex-path` tools first on PATH), given the bundled plugin's
//!   security skills (`skills/extraRoots/set`) and its `codex_security`
//!   stdio MCP server (`startup_timeout_sec = 120`, `tool_timeout_sec =
//!   349200`, its tools approved) beside Pill's own. Streaming, steering,
//!   `turn/interrupt`, subagents, approvals and plan mode are Codex's.
//! - **Hosted pipeline (`codexSecurityMode = hosted_scan`):** one
//!   deterministic Standard scan through `codex-security scan --host`
//!   ([`hosted`]), its progress as thread activity and its sealed artifacts
//!   named in the reply.
//!
//! Every run keeps its home (`CODEX_HOME`), state (`CODEX_SECURITY_STATE_DIR`)
//! and output outside the scanned repository ([`home`]), never sees a host
//! API key, and runs with telemetry off. It never runs bare: no titles and
//! no host system jobs (Memory, naming, dictation never route here). Where
//! Codex's Linux sandbox cannot start (nested user namespaces refused in a
//! cloud VM), a run degrades as [`sandbox_probe`] says instead of crashing.

pub mod home;
pub mod hosted;
pub mod install;
pub mod sandbox_probe;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use futures::StreamExt;
use futures::stream::BoxStream;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;
use zeron_proto::{
    AccessMode, AgentEvent, DoneStatus, HarnessId, Model, ReasoningLevel, RunRequest, SlashCommand, SteeringMode,
};

use crate::{CodexHarness, Harness, HarnessError, RunControls};
use install::Install;

/// Codex Security as people read it.
pub const NAME: &str = "Codex Security";

/// Why a bare run (a title, a host's system job) never runs here.
pub const BARE_REFUSAL: &str =
    "Codex Security never runs titles or system jobs (memory, naming, dictation): it is chosen by name for security work";

/// The Codex Security harness. Construct with [`CodexSecurityHarness::new`];
/// tests fix its install ([`Self::with_install`]) and sandbox probe.
pub struct CodexSecurityHarness {
    install: Option<Install>,
    nesting: Option<sandbox_probe::Nesting>,
    node_data: Option<PathBuf>,
    interrupt_grace: Duration,
    kill_grace: Duration,
    /// The Codex engine on the install's bundled binary, kept while that
    /// binary stays the same (its model catalog cache with it).
    engine: Mutex<Option<(PathBuf, Arc<CodexHarness>)>>,
    /// Codex's own rules for what a live runtime can take
    /// ([`Harness::same_runtime`]): they read requests alone.
    rules: CodexHarness,
}

impl Default for CodexSecurityHarness {
    fn default() -> Self {
        Self {
            install: None,
            nesting: None,
            node_data: None,
            interrupt_grace: Duration::from_millis(1_500),
            kill_grace: Duration::from_secs(2),
            engine: Mutex::new(None),
            rules: CodexHarness::new(),
        }
    }
}

impl CodexSecurityHarness {
    pub fn new() -> Self {
        Self::default()
    }

    /// Run this install instead of resolving one (tests, a pinned build).
    pub fn with_install(mut self, install: Install) -> Self {
        self.install = Some(install);
        self
    }

    /// Take this sandbox probe's answer instead of probing the machine.
    pub fn with_nesting(mut self, nesting: sandbox_probe::Nesting) -> Self {
        self.nesting = Some(nesting);
        self
    }

    /// The node's folder (`PILL_NODE_DATA`), where the process's own is
    /// not the one meant.
    pub fn with_node_data(mut self, data: impl Into<PathBuf>) -> Self {
        self.node_data = Some(data.into());
        self
    }

    /// Tune the interrupt→SIGTERM→SIGKILL escalation timing.
    pub fn with_graces(mut self, interrupt_grace: Duration, kill_grace: Duration) -> Self {
        self.interrupt_grace = interrupt_grace;
        self.kill_grace = kill_grace;
        self
    }

    fn resolve(&self) -> Result<Install, HarnessError> {
        match &self.install {
            Some(install) => Ok(install.clone()),
            None => install::resolve(),
        }
    }

    /// The install a run is to use: the one its host says is in the VM it runs
    /// in ([`GUEST_INSTALL_ENV`]), else this machine's ([`Self::resolve`]): never
    /// for a run its host says is in a VM, which has none on this machine.
    fn resolve_for(&self, request: &RunRequest) -> Result<(Install, Option<Guest>), HarnessError> {
        let Some(guest) = Guest::of(&request.env)? else {
            if request.env.contains_key(crate::ISOLATED_VM_ENV) {
                return Err(crate::not_named_in_vm(NAME));
            }
            return Ok((self.resolve()?, None));
        };
        let cli = guest.here.join("node_modules").join(install::PACKAGE).join("bin").join("codex-security.mjs");
        // As it is here, to be read; where it is there, as it is said.
        let here = install::resolve_from_cli(&cli, "linux", std::env::consts::ARCH)?;
        Ok((guest.moved(here), Some(guest)))
    }

    fn node_data(&self) -> Option<PathBuf> {
        self.node_data.clone().or_else(|| std::env::var_os(home::NODE_DATA_ENV).filter(|d| !d.is_empty()).map(PathBuf::from))
    }

    /// Whether Codex's Linux sandbox starts here: the fixed answer, else
    /// the machine's, probed once with the install's own tools first.
    fn nesting(&self) -> sandbox_probe::Nesting {
        if let Some(nesting) = &self.nesting {
            return nesting.clone();
        }
        sandbox_probe::nesting(|| self.resolve().ok().and_then(|install| install.codex_path).into_iter().collect()).clone()
    }

    /// The Codex engine for `install`: its bundled binary, the discovery
    /// probes run in the harness's own home.
    fn engine(&self, install: &Install) -> Arc<CodexHarness> {
        let mut kept = self.engine.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((codex, engine)) = kept.as_ref()
            && *codex == install.codex
            && engine.codex_version == install.codex_version
        {
            return engine.clone();
        }
        let engine = Arc::new(
            CodexHarness::new()
                .with_executable(&install.codex)
                .with_codex_version(install.codex_version.clone())
                .with_graces(self.interrupt_grace, self.kill_grace)
                .with_probe_env(self.probe_env(install))
                .with_asker(NAME),
        );
        *kept = Some((install.codex.clone(), engine.clone()));
        engine
    }

    /// What discovery probes (`model/list`, `skills/list`) run with: the
    /// harness's home, telemetry off, no host API key.
    fn probe_env(&self, install: &Install) -> BTreeMap<String, String> {
        let mut env = BTreeMap::new();
        let user_home = crate::executable::home_dir();
        if let Some(home) = home::home(&env, self.node_data().as_deref(), user_home.as_deref()) {
            // Made for discovery too, as a run makes it: best effort, a
            // probe that cannot write it still reads the models.
            let _ = home::private_dir(&home);
            let _ = home::ensure_telemetry_off(&home);
            let homes = home::Homes { state: home.join("state"), output_root: home.join("out"), home };
            home::run_env(&mut env, &homes, &install.codex, &install.plugin.root);
        }
        put_tools_on_path(&mut env, install);
        env
    }

    /// `request` made ready for the Codex engine: its home, state and
    /// output checked outside the repository and made, its environment
    /// ([`home::run_env`]), the bundled tools on PATH, the plugin's skills
    /// and MCP server, telemetry off, and its tools kept to what Codex's
    /// sandbox can hold here ([`sandbox_probe::plan`]).
    fn prepare(&self, mut request: RunRequest) -> Result<(RunRequest, Install, home::Homes), HarnessError> {
        let (install, guest) = self.resolve_for(&request)?;
        let user_home = crate::executable::home_dir();
        let homes = home::homes(&request.env, Path::new(&request.cwd), self.node_data().as_deref(), user_home.as_deref())
            .map_err(HarnessError::Protocol)?;
        home::private_dir(&homes.home)?;
        home::private_dir(&homes.state)?;
        home::ensure_telemetry_off(&homes.home)?;
        home::run_env(&mut request.env, &homes, &install.codex, &install.plugin.root);
        match &guest {
            None => put_tools_on_path(&mut request.env, &install),
            // The program its host starts it by there is Codex's too, for its
            // own Codex: told apart by what it is asked to do.
            Some(guest) => {
                request.env.insert("CODEX_EXECUTABLE".into(), guest.program.to_string_lossy().into_owned());
            }
        }
        let mut skills = crate::extra_skill_dirs(&request);
        let plugin_skills = install.plugin.skills.to_string_lossy().into_owned();
        if !skills.contains(&plugin_skills) {
            skills.push(plugin_skills);
        }
        request.env.insert(crate::EXTRA_SKILL_DIRS_ENV.into(), skills.join("\n"));
        // Whether Codex's sandbox starts is this machine's to say of a run here
        // alone: in a VM it does.
        let nesting = if guest.is_some() { sandbox_probe::Nesting::Available } else { self.nesting() };
        let plan = sandbox_probe::plan(&nesting, &request);
        let mut config = thread_config(&install.plugin.mcp, &request.env, &BTreeMap::new(), plan, &[]);
        if guest.is_some() {
            homes_by_name(&mut config);
        }
        request.env.insert(crate::CODEX_THREAD_CONFIG_ENV.into(), Value::Object(config).to_string());
        for option in hosted::OPTIONS {
            request.model_options.remove(option);
        }
        Ok((request, install, homes))
    }

    async fn run_hosted(&self, request: RunRequest, controls: RunControls) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
        // What a guest leaves of a scan is read by folders held open
        // (`hosted::Output`), which is not so on Windows.
        if cfg!(windows) && (request.env.contains_key(GUEST_INSTALL_ENV) || request.env.contains_key(crate::ISOLATED_VM_ENV)) {
            return Err(HarnessError::Protocol(HOSTED_IN_VM.into()));
        }
        // In an Isolated VM the scan's CLI and each Codex it asks for are started
        // there by its host's program, or not at all.
        let guest = Guest::of(&request.env)?;
        if guest.is_none() && request.env.contains_key(crate::ISOLATED_VM_ENV) {
            return Err(crate::not_named_in_vm(NAME));
        }
        // What the scan covers is the run's structured options alone: its
        // prompt carries the host's opening, whose `--flags` are not the scan's.
        let args = hosted::scan_args(&request.model_options).map_err(HarnessError::Protocol)?;
        let model = request
            .model
            .clone()
            .filter(|m| !m.trim().is_empty())
            .ok_or_else(|| HarnessError::Protocol("a Codex Security pipeline scan needs a model chosen".into()))?;
        if request.cwd.is_empty() {
            return Err(HarnessError::Protocol("a Codex Security pipeline scan needs a repository to scan".into()));
        }
        let reasoning = request.reasoning;
        let (prepared, install, homes) = self.prepare(request)?;
        // The level as the scan's model can take it: its bundled Codex
        // would send one the model's catalog lacks as the default effort.
        let effort = hosted::effort(crate::codex::catalog::clamp_to_model(reasoning, &self.engine(&install).effort_catalog(&install.codex), Some(model.as_str())));
        let repository = PathBuf::from(&prepared.cwd);
        let revision = hosted::head_revision(&repository).await.map_err(HarnessError::Protocol)?;
        let run_id = uuid::Uuid::new_v4().simple().to_string();
        let (output, state) = match &guest {
            None => (homes.output_root.join(&run_id), homes.state.clone()),
            // The CLI makes it, in the folder the VM shares at the same path, and
            // nothing here makes or changes anything there: its links are the
            // guest's. The state is on the VM's own disk.
            Some(_) => {
                let shared = prepared.env.get("TMPDIR").map(PathBuf::from).filter(|dir| dir.is_absolute()).ok_or_else(|| HarnessError::Protocol("the Isolated VM has no folder for a scan's output".into()))?;
                (shared.join(format!("{GUEST_OUTPUT}-{run_id}")), PathBuf::from(GUEST_STATE))
            }
        };
        home::ensure_outside("scan output", &output, &repository).map_err(HarnessError::Protocol)?;
        let identity = hosted::Identity {
            run_id,
            attempt_id: "1".into(),
            build_id: format!(
                "pill-codex-security-{}-plugin-{}",
                install.version.as_deref().unwrap_or("unknown"),
                install.plugin.version.as_deref().unwrap_or("unknown")
            ),
        };
        let params = hosted::run_params(&args, &prepared.cwd, &revision, &output, &state, &model, effort, &identity);
        let RunControls { request_input, interrupt, execution_lease, turn, .. } = controls;
        let executor = Arc::new(CodexExecutor {
            engine: self.engine(&install),
            base: prepared.clone(),
            install: install.clone(),
            output: output.clone(),
            state,
            nesting: if guest.is_some() { sandbox_probe::Nesting::Available } else { self.nesting() },
            guest: guest.as_ref().map(|guest| guest.program.clone()),
            one_at_a_time: tokio::sync::Mutex::new(()),
            request_input: Arc::new(request_input),
            execution_lease,
        });
        let cli = guest.as_ref().map_or_else(|| install.cli.clone(), |guest| guest.program.clone());
        let spec = hosted::HostedSpec { cli, env: prepared.env, repository, args, params, output, in_vm: guest.is_some(), model, kill_grace: self.kill_grace };
        Ok(hosted::run(spec, executor, interrupt, turn))
    }
}

/// The host's mark (in [`RunRequest::env`]) on a run that is to be in an
/// Isolated VM: the folder of the install the VM is given, as it is on this
/// machine and, on a second line, in the VM. Never reaches the child itself.
pub const GUEST_INSTALL_ENV: &str = "ZERON_CODEX_SECURITY_GUEST";

/// Why a pipeline scan does not run in an Isolated VM of a Windows machine.
const HOSTED_IN_VM: &str = "Codex Security's pipeline scan cannot run in an Isolated VM on Windows yet. Ask for a review in this thread instead, or run the scan in a thread that is not isolated";

/// What the program that starts Codex Security in an Isolated VM is told to run
/// beside a scan's Codex, which takes no model of its own: the scan's CLI
/// (`scan --host ...`), and what binds its scan to a thread
/// (`set-scan-thread <scan> <thread>`).
pub const GUEST_BESIDE: [&str; 2] = ["scan", "set-scan-thread"];
/// The start of the name of a scan's output in the folder an Isolated VM shares.
const GUEST_OUTPUT: &str = "pill-codex-security-out";
/// Where its state is on the VM's own disk, as the program that starts it has it.
pub const GUEST_STATE: &str = "/home/pill/.pill-harness/codex-security/state";

/// The install a run in an Isolated VM uses, by where it is on each side.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Guest {
    here: PathBuf,
    /// As a Linux guest writes it, whatever this machine is.
    there: String,
    /// What starts it there.
    program: PathBuf,
}

impl Guest {
    fn of(env: &BTreeMap<String, String>) -> Result<Option<Self>, HarnessError> {
        let Some(said) = env.get(GUEST_INSTALL_ENV) else { return Ok(None) };
        let program = env.get(install::EXECUTABLE_ENV).map(PathBuf::from).filter(|program| program.is_absolute());
        let both = said.split_once('\n').map(|(here, there)| (PathBuf::from(here), there.to_owned()));
        match (both, program) {
            (Some((here, there)), Some(program)) if here.is_absolute() && there.starts_with('/') => Ok(Some(Self { here, there, program })),
            _ => Err(HarnessError::Protocol("Codex Security was not told where it is in its Isolated VM".into())),
        }
    }

    /// `path`, one of the install's here, where the VM has it.
    fn there(&self, path: &Path) -> PathBuf {
        let real = std::fs::canonicalize(&self.here).unwrap_or_else(|_| self.here.clone());
        path.strip_prefix(&self.here).or_else(|_| path.strip_prefix(&real)).map_or_else(|_| path.to_owned(), |rest| {
            let parts = rest.components().map(|part| part.as_os_str().to_string_lossy());
            std::iter::once(self.there.trim_end_matches('/').into()).chain(parts).collect::<Vec<_>>().join("/").into()
        })
    }

    fn moved(&self, install: Install) -> Install {
        let text = |arg: String| self.there(Path::new(&arg)).to_string_lossy().into_owned();
        let install::Plugin { root, version, skills, mcp } = install.plugin;
        Install {
            cli: self.there(&install.cli),
            package_root: self.there(&install.package_root),
            version: install.version,
            codex: self.there(&install.codex),
            codex_version: install.codex_version,
            codex_path: install.codex_path.map(|path| self.there(&path)),
            plugin: install::Plugin {
                root: self.there(&root),
                version,
                skills: self.there(&skills),
                mcp: install::PluginMcp { command: self.there(&mcp.command), args: mcp.args.into_iter().map(text).collect(), cwd: self.there(&mcp.cwd), ..mcp },
            },
        }
    }
}

/// Has the plugin's server take its home and state from Codex's own
/// environment, by their names: in a VM they are the VM's to say, and what this
/// machine calls them is no place there.
fn homes_by_name(config: &mut serde_json::Map<String, Value>) {
    let key = |field: &str| format!("mcp_servers.{}.{field}", install::MCP_SERVER);
    if let Some(given) = config.get_mut(&key("env")).and_then(Value::as_object_mut) {
        given.remove(home::HOME_ENV);
        given.remove(home::STATE_ENV);
    }
    let named = config.entry(key("env_vars")).or_insert_with(|| json!([]));
    if let Some(named) = named.as_array_mut() {
        for name in [home::HOME_ENV, home::STATE_ENV] {
            if !named.iter().any(|had| had == name) {
                named.push(name.into());
            }
        }
    }
}

/// The `thread/start` config overrides a run carries
/// ([`crate::CODEX_THREAD_CONFIG_ENV`]): the plugin's `codex_security` stdio
/// server (in its folder, its tools approved, the run's home and state and
/// `extra` in its environment), telemetry off, the writing tools off where
/// `plan` says, and `writable` folders a workspace-write sandbox may write.
fn thread_config(
    mcp: &install::PluginMcp,
    run_env: &BTreeMap<String, String>,
    extra: &BTreeMap<String, String>,
    plan: sandbox_probe::Plan,
    writable: &[&Path],
) -> serde_json::Map<String, Value> {
    let key = |field: &str| format!("mcp_servers.{}.{field}", install::MCP_SERVER);
    let mut server_env: BTreeMap<String, String> = run_env
        .iter()
        .filter(|(k, _)| {
            matches!(k.as_str(), home::HOME_ENV | home::STATE_ENV | "CODEX_CLI_PATH" | "CODEX_SECURITY_PLUGIN_ROOT")
                || home::TELEMETRY_OFF_ENV.iter().any(|(t, _)| *t == k.as_str())
        })
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    server_env.extend(extra.iter().filter(|(k, _)| !home::scrubbed(k)).map(|(k, v)| (k.clone(), v.clone())));
    let mut config = serde_json::Map::new();
    config.insert(key("command"), mcp.command.to_string_lossy().into_owned().into());
    config.insert(key("args"), json!(mcp.args));
    config.insert(key("cwd"), mcp.cwd.to_string_lossy().into_owned().into());
    config.insert(key("env"), json!(server_env));
    config.insert(key("env_vars"), json!(mcp.env_vars));
    config.insert(key("startup_timeout_sec"), mcp.startup_timeout_sec.into());
    config.insert(key("tool_timeout_sec"), mcp.tool_timeout_sec.into());
    config.insert(key("default_tools_approval_mode"), "approve".into());
    config.extend(home::telemetry_off_overrides());
    if plan == sandbox_probe::Plan::StrictReadOnlyTools {
        config.extend(sandbox_probe::strict_overrides());
    }
    if !writable.is_empty() {
        config.insert(
            "sandbox_workspace_write.writable_roots".into(),
            json!(writable.iter().map(|p| p.to_string_lossy().into_owned()).collect::<Vec<_>>()),
        );
    }
    config
}

/// Whether `live` and `next` are both well-formed interactive runs: a
/// pipeline scan, or a run whose mode is malformed (refused as it starts),
/// never reuses or reconfigures a live runtime.
fn both_interactive(live: &RunRequest, next: &RunRequest) -> bool {
    hosted::mode(live) == Ok(hosted::Mode::Interactive) && hosted::mode(next) == Ok(hosted::Mode::Interactive)
}

/// The run mode offered on every model ([`hosted::mode_option`]).
fn with_mode_option(mut models: Vec<Model>) -> Vec<Model> {
    for model in &mut models {
        if !model.options.iter().any(|o| o.id == hosted::MODE_OPTION) {
            model.options.push(hosted::mode_option());
        }
    }
    models
}

/// Codex's events as Codex Security's: a session it starts is this
/// harness's.
fn as_codex_security(stream: BoxStream<'static, Result<AgentEvent, HarnessError>>) -> BoxStream<'static, Result<AgentEvent, HarnessError>> {
    stream
        .map(|event| match event {
            Ok(AgentEvent::SessionStarted { model, tools, cwd, session_id, assistant_message_id, .. }) => {
                Ok(AgentEvent::SessionStarted { harness: HarnessId::CodexSecurity, model, tools, cwd, session_id, assistant_message_id })
            }
            other => other,
        })
        .boxed()
}

#[async_trait]
impl Harness for CodexSecurityHarness {
    fn id(&self) -> HarnessId {
        HarnessId::CodexSecurity
    }
    fn display_name(&self) -> &str {
        NAME
    }
    fn supports_steering(&self) -> bool {
        true
    }
    fn steering_mode(&self) -> SteeringMode {
        SteeringMode::StepBoundary
    }
    fn reasoning_levels(&self) -> &[ReasoningLevel] {
        crate::codex::catalog::REASONING_LEVELS
    }
    fn installed(&self) -> bool {
        self.resolve().is_ok()
    }
    fn executable_path(&self) -> Option<PathBuf> {
        self.resolve().ok().map(|install| install.cli)
    }
    fn deterministic_turn_end(&self) -> bool {
        true
    }
    fn stops_turn_in_place(&self) -> bool {
        true
    }
    fn access_modes(&self) -> &[AccessMode] {
        &AccessMode::WITH_AUTO
    }
    /// Audits stay read-only in every mode: in Codex's `read-only` sandbox,
    /// or, where it cannot start, with every writing tool off
    /// ([`sandbox_probe::Plan::StrictReadOnlyTools`]).
    fn holds_read_only(&self) -> bool {
        true
    }
    fn supports_plan(&self) -> bool {
        true
    }
    /// A pipeline scan is one run of its own, never a live runtime's next;
    /// nor is a run whose mode is malformed (refused, never reused).
    fn same_runtime(&self, live: &RunRequest, next: &RunRequest) -> bool {
        both_interactive(live, next)
            && self.rules.same_runtime(live, next)
            && sandbox_probe::plan(&self.nesting(), live) == sandbox_probe::plan(&self.nesting(), next)
    }
    fn reconfigures_in_place(&self, live: &RunRequest, next: &RunRequest) -> bool {
        // A change that moves the run to another sandbox plan (its writing
        // tools on or off, set as its thread starts) needs a fresh runtime.
        both_interactive(live, next)
            && self.rules.reconfigures_in_place(live, next)
            && sandbox_probe::plan(&self.nesting(), live) == sandbox_probe::plan(&self.nesting(), next)
    }
    fn model_context(&self) -> Result<Option<crate::ModelContext>, HarnessError> {
        let install = self.resolve()?;
        let user_home = crate::executable::home_dir();
        let extra: Vec<PathBuf> = home::home(&BTreeMap::new(), self.node_data().as_deref(), user_home.as_deref())
            .map(|home| vec![home.join("auth.json"), home.join("config.toml")])
            .unwrap_or_default();
        crate::model_context::context(HarnessId::CodexSecurity, &install.codex, &extra).map(Some)
    }
    fn fallback_models(&self) -> Vec<Model> {
        with_mode_option(crate::codex::catalog::static_models())
    }
    async fn model_catalog(&self, force: bool) -> Result<crate::ModelCatalog, HarnessError> {
        let install = self.resolve()?;
        let mut catalog = self.engine(&install).model_catalog(force).await?;
        catalog.models = with_mode_option(catalog.models);
        Ok(catalog)
    }
    async fn models(&self) -> Result<Vec<Model>, HarnessError> {
        let install = self.resolve()?;
        self.engine(&install).models().await.map(with_mode_option)
    }
    /// The app-server's skills in `cwd`, and the plugin's security skills.
    async fn skills(&self, cwd: &Path) -> Result<Option<Vec<zeron_proto::invocation::Skill>>, HarnessError> {
        let install = self.resolve()?;
        let mut skills = self.engine(&install).skills(cwd).await.ok().flatten().unwrap_or_default();
        for skill in install::plugin_skills(&install.plugin) {
            if !skills.iter().any(|s| s.name == skill.name) {
                skills.push(skill);
            }
        }
        Ok(Some(skills))
    }
    async fn commands(&self) -> Result<Vec<SlashCommand>, HarnessError> {
        self.rules.commands().await
    }

    async fn run(&self, request: RunRequest, controls: RunControls) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
        if request.bare_system_prompt.is_some() {
            return Err(HarnessError::Protocol(BARE_REFUSAL.into()));
        }
        if hosted::mode(&request).map_err(HarnessError::Protocol)? == hosted::Mode::Hosted {
            return self.run_hosted(request, controls).await;
        }
        let (request, install, _) = self.prepare(request)?;
        self.engine(&install).run(request, controls).await.map(as_codex_security)
    }

    async fn start_idle(&self, request: RunRequest, controls: RunControls) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
        if request.bare_system_prompt.is_some() {
            return Err(HarnessError::Protocol(BARE_REFUSAL.into()));
        }
        if hosted::mode(&request).map_err(HarnessError::Protocol)? == hosted::Mode::Hosted {
            return Err(HarnessError::Protocol("a Codex Security pipeline scan starts with its prompt, never idle".into()));
        }
        let (request, install, _) = self.prepare(request)?;
        self.engine(&install).start_idle(request, controls).await.map(as_codex_security)
    }

    async fn run_title(&self, _request: RunRequest, _controls: RunControls) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
        Err(HarnessError::Protocol(BARE_REFUSAL.into()))
    }

    async fn open_bare(&self, _request: RunRequest) -> Result<Option<Box<dyn crate::BareStandby>>, HarnessError> {
        Ok(None)
    }
}

// ---------------------------------------------------------------------------
// The hosted pipeline's executor
// ---------------------------------------------------------------------------

/// Runs a hosted scan's `execution.run` as a Codex thread on the bundled
/// Codex, with the plugin the CLI names, the CLI's runtime environment
/// given to the thread and to its `codex_security` server, and the scan's
/// output and state writable where a workspace sandbox holds it. Its
/// agent's work streams into the scan's thread.
struct CodexExecutor {
    engine: Arc<CodexHarness>,
    base: RunRequest,
    install: Install,
    output: PathBuf,
    state: PathBuf,
    nesting: sandbox_probe::Nesting,
    /// What starts it all in the run's Isolated VM, where it is in one: the CLI
    /// that asks is there too, and is not believed.
    guest: Option<PathBuf>,
    /// A VM lets one harness out at a time: held while a Codex runs in one.
    one_at_a_time: tokio::sync::Mutex<()>,
    request_input: Arc<dyn Fn(Vec<zeron_proto::UserInputQuestion>) -> tokio::sync::oneshot::Receiver<Vec<zeron_proto::UserInputAnswer>> + Send + Sync>,
    execution_lease: Option<crate::ExecutionLease>,
}

/// `reasoningEffort` back to a level.
fn level(effort: &str) -> Option<ReasoningLevel> {
    Some(match effort {
        "minimal" => ReasoningLevel::Minimal,
        "low" => ReasoningLevel::Low,
        "medium" => ReasoningLevel::Medium,
        "high" => ReasoningLevel::High,
        "xhigh" => ReasoningLevel::XHigh,
        "max" => ReasoningLevel::Max,
        "ultra" => ReasoningLevel::Ultra,
        "persistent" => ReasoningLevel::Persistent,
        _ => return None,
    })
}

/// Whether an executor's event is shown in the scan's thread: its work,
/// never its own session's bookkeeping (start, end, message ids).
fn shown(event: &AgentEvent) -> bool {
    !matches!(
        event,
        AgentEvent::SessionStarted { .. }
            | AgentEvent::Done { .. }
            | AgentEvent::AssistantMessageCompleted { .. }
            | AgentEvent::Steered { .. }
            | AgentEvent::AvailableCommands { .. }
    )
}

impl CodexExecutor {
    /// The thread's request for `params`, or why there is none.
    fn request(&self, params: &Value) -> Result<(RunRequest, BTreeMap<String, String>, install::Plugin), String> {
        let text = |key: &str| params.get(key).and_then(Value::as_str).filter(|s| !s.is_empty());
        let prompt = text("prompt").ok_or("execution.run carries no prompt")?;
        let repository = text("repository").ok_or("execution.run names no repository")?;
        let runtime_env: BTreeMap<String, String> = params
            .pointer("/runtime/environment")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
            .filter(|(k, _)| !home::scrubbed(k) && !crate::DRIVER_MARKS.contains(&k.as_str()))
            .filter_map(|(k, v)| v.as_str().map(|v| (k.clone(), v.to_owned())))
            .collect();
        // Every place the CLI names must be the one this run planned: its
        // repository, its own bundled plugin, and output and state inside
        // the folders planned for them, outside the repository.
        if !home::same_place(Path::new(repository), Path::new(&self.base.cwd)) {
            return Err(format!("execution.run names another repository ({repository}) than the scan's"));
        }
        if let Some(root) = params.pointer("/runtime/pluginRoot").and_then(Value::as_str)
            && !home::same_place(Path::new(root), &self.install.plugin.root)
        {
            return Err(format!("execution.run names another plugin ({root}) than the bundled one"));
        }
        let plugin = self.install.plugin.clone();
        let place = |key: &str, planned: &Path, what: &str| -> Result<PathBuf, String> {
            let given = params.pointer(key).and_then(Value::as_str).map(PathBuf::from).unwrap_or_else(|| planned.to_owned());
            if !home::within(&given, planned) {
                return Err(format!("execution.run's {what} ({}) is not the one planned ({})", given.display(), planned.display()));
            }
            home::ensure_outside(what, &given, Path::new(repository))?;
            Ok(given)
        };
        let output = place("/runtime/outputDirectory", &self.output, "scan output")?;
        let state = place("/runtime/stateDirectory", &self.state, "state")?;
        let mut request = self.base.clone();
        request.prompt = prompt.to_owned();
        // (In a VM the folder is this run's own, not one named again there.)
        if self.guest.is_none() {
            request.cwd = repository.to_owned();
        }
        request.model = text("model").map(str::to_owned).or(request.model);
        request.reasoning = text("reasoningEffort").and_then(level).or(request.reasoning);
        request.resume = None;
        request.attachments.clear();
        request.plan = false;
        // Never what a guest says, in the variables of a program started here (a
        // library to load first, a `PATH`): the plugin's server, in the guest, is
        // told it with its settings all the same.
        if self.guest.is_none() {
            request.env.extend(runtime_env.clone());
        }
        let plan = sandbox_probe::plan(&self.nesting, &request);
        let mut config = thread_config(&plugin.mcp, &request.env, &runtime_env, plan, &[output.as_path(), state.as_path()]);
        if self.guest.is_some() {
            homes_by_name(&mut config);
        }
        request.env.insert(crate::CODEX_THREAD_CONFIG_ENV.into(), Value::Object(config).to_string());
        Ok((request, runtime_env, plugin))
    }

    /// Bind the scan to the executor's thread before its diff tools are
    /// used (`workbench_db.py set-scan-thread`), as upstream asks.
    async fn bind_thread(&self, params: &Value, plugin: &install::Plugin, env: &BTreeMap<String, String>, thread: &str) -> Result<(), String> {
        let scan = params.get("scanId").and_then(Value::as_str).ok_or("execution.run names no scan")?;
        let mut cmd = if let Some(program) = &self.guest {
            // In the guest, by its own Python: no program the CLI names runs here.
            let mut cmd = crate::process::Command::new(program);
            cmd.args([GUEST_BESIDE[1], scan, thread]).current_dir(&self.base.cwd);
            crate::apply_run_env(&mut cmd, &self.base.env);
            cmd
        } else {
            let python = env.get("PYTHON").cloned().unwrap_or_else(|| "python3".into());
            let mut cmd = crate::process::Command::new(python);
            cmd.args(["scripts/workbench_db.py", "set-scan-thread", "--scan-id", scan, "--thread-id", thread])
                .current_dir(&plugin.root)
                .env(home::HOME_ENV, self.base.env.get(home::HOME_ENV).cloned().unwrap_or_default())
                .env(home::STATE_ENV, self.base.env.get(home::STATE_ENV).cloned().unwrap_or_default());
            for (name, value) in env {
                cmd.env(name, value);
            }
            cmd
        };
        cmd.stdin(crate::process::Stdio::null()).kill_on_drop(true);
        for key in home::SCRUBBED {
            cmd.env_remove(key);
        }
        match tokio::time::timeout(Duration::from_secs(60), cmd.output()).await {
            Ok(Ok(out)) if out.status.success() => Ok(()),
            Ok(Ok(out)) => Err(crate::redact_secrets(String::from_utf8_lossy(&out.stderr).trim())),
            Ok(Err(e)) => Err(e.to_string()),
            Err(_) => Err("set-scan-thread did not finish within a minute".into()),
        }
    }
}

#[async_trait]
impl hosted::ScanExecutor for CodexExecutor {
    async fn execute(&self, params: Value, cancel: CancellationToken, events: tokio::sync::mpsc::Sender<Result<AgentEvent, HarnessError>>) -> Value {
        let (request, runtime_env, plugin) = match self.request(&params) {
            Ok(ready) => ready,
            Err(e) => return hosted::execution_result(&params, "failed", None, None, Some(&e), None),
        };
        let _alone = match &self.guest {
            None => None,
            Some(_) => tokio::select! {
                held = self.one_at_a_time.lock() => Some(held),
                () = cancel.cancelled() => return hosted::execution_result(&params, "canceled", None, None, None, None),
            },
        };
        let diff = params.get("baseRevision").and_then(Value::as_str).is_some();
        let ask = self.request_input.clone();
        let (_steer, steering) = tokio::sync::mpsc::channel(1);
        let ends = cancel.child_token();
        let controls = RunControls {
            realtime: None,
            execution_lease: self.execution_lease.clone(),
            request_input: Box::new(move |questions| ask(questions)),
            steering,
            interrupt: ends.clone(),
            turn: crate::TurnControl::default(),
        };
        let mut stream = match self.engine.run(request, controls).await {
            Ok(stream) => stream,
            Err(e) => return hosted::execution_result(&params, "failed", None, None, Some(&crate::redact_secrets(&e.to_string())), None),
        };
        let (mut session, mut text, mut last, mut usage) = (None::<String>, String::new(), String::new(), (0u64, 0u64, 0u64, false));
        let mut ended = None;
        while let Some(event) = stream.next().await {
            let event = match event {
                Ok(event) => event,
                Err(e) => {
                    ended = Some((DoneStatus::Errored, Some(crate::redact_secrets(&e.to_string()))));
                    break;
                }
            };
            match &event {
                AgentEvent::SessionStarted { session_id, .. } => {
                    session = Some(session_id.clone());
                    if diff && let Err(e) = self.bind_thread(&params, &plugin, &runtime_env, session_id).await {
                        let _ = events.send(Ok(AgentEvent::Error { message: format!("Codex Security could not bind the diff scan to its thread: {e}") })).await;
                    }
                }
                AgentEvent::TextDelta { text: delta } => text.push_str(delta),
                AgentEvent::AssistantMessageCompleted { .. } if !text.is_empty() => last = std::mem::take(&mut text),
                AgentEvent::Usage { input_tokens, output_tokens, cache_read_tokens, .. } => {
                    usage = (usage.0 + input_tokens, usage.1 + output_tokens, usage.2 + cache_read_tokens.unwrap_or(0), true);
                }
                AgentEvent::Done { status, error, .. } => {
                    ended = Some((*status, error.clone()));
                    break;
                }
                _ => {}
            }
            if shown(&event) && events.send(Ok(event)).await.is_err() {
                cancel.cancel();
            }
        }
        if self.guest.is_some() {
            // Until its process is gone: the next is let out only then.
            ends.cancel();
            let _ = tokio::time::timeout(Duration::from_secs(30), async { while stream.next().await.is_some() {} }).await;
        }
        drop(stream);
        let final_response = if text.is_empty() { last } else { text };
        let usage = usage.3.then(|| json!({ "input_tokens": usage.0, "output_tokens": usage.1, "cached_input_tokens": usage.2 }));
        match ended {
            Some((DoneStatus::Completed, _)) if session.is_some() => {
                hosted::execution_result(&params, "completed", session.as_deref(), Some(&final_response), None, usage)
            }
            Some((DoneStatus::Interrupted, _)) => hosted::execution_result(&params, "canceled", session.as_deref(), None, None, usage),
            Some((_, error)) => {
                let why = error.unwrap_or_else(|| "the executor's thread ended without a session".into());
                hosted::execution_result(&params, "failed", session.as_deref(), None, Some(&why), usage)
            }
            None if cancel.is_cancelled() => hosted::execution_result(&params, "canceled", session.as_deref(), None, None, usage),
            None => hosted::execution_result(&params, "failed", session.as_deref(), None, Some("the executor's thread ended before its turn did"), usage),
        }
    }
}

#[cfg(test)]
pub(crate) fn test_request() -> RunRequest {
    RunRequest {
        mcp: None,
        prompt: String::new(),
        prompt_prefix: None,
        harness: Some(HarnessId::CodexSecurity),
        model: Some("gpt-6-sol".into()),
        reasoning: None,
        model_options: serde_json::Map::new(),
        cwd: String::new(),
        sandbox: zeron_proto::SandboxLevel::ReadOnly,
        auto_approve: false,
        access: AccessMode::Supervised,
        plan: false,
        attachments: Vec::new(),
        worktree: None,
        resume: None,
        env: Default::default(),
        bare_system_prompt: None,
        extra_mcp: Vec::new(),
    }
}

/// The bundled tools first on the run's `PATH`, then what the host put
/// ahead, then the Node.js its launcher runs on where no `PATH` has it (one
/// Pill fetched for a machine with none): the plugin's MCP server is a
/// script that looks for a `node` of its own there. Never by
/// `CODEX_MCP_NODE_PATH`, which also turns its direct deep scans off.
fn put_tools_on_path(env: &mut BTreeMap<String, String>, install: &Install) {
    let node = crate::executable::managed_wrapper(&install.cli)
        .and_then(|wrapper| wrapper.node)
        .and_then(|(node, _)| node.parent().map(Path::to_path_buf))
        .filter(|dir| !crate::executable::search_path_dirs().contains(dir));
    let mut ahead: Vec<String> = Vec::new();
    for dir in install.codex_path.clone().into_iter().chain(crate::path_ahead(env)).chain(node) {
        let dir = dir.to_string_lossy().into_owned();
        if !ahead.contains(&dir) {
            ahead.push(dir);
        }
    }
    if !ahead.is_empty() {
        env.insert(crate::PATH_AHEAD_ENV.into(), ahead.join("\n"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixture {
        dir: tempfile::TempDir,
        install: Install,
        repo: PathBuf,
        data: PathBuf,
    }

    fn fixture() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let cli = install::tests::fake_install(&dir.path().join("prefix"), "codex-linux-x64", "x86_64-unknown-linux-musl");
        let install = install::resolve_from_cli(&cli, "linux", "x86_64").unwrap();
        let repo = dir.path().join("repo");
        std::fs::create_dir_all(repo.join(".git")).unwrap();
        let data = dir.path().join("data");
        Fixture { dir, install, repo, data }
    }

    fn harness(f: &Fixture, nesting: sandbox_probe::Nesting) -> CodexSecurityHarness {
        CodexSecurityHarness::new().with_install(f.install.clone()).with_nesting(nesting).with_node_data(&f.data)
    }

    fn run_in(f: &Fixture) -> RunRequest {
        let mut r = test_request();
        r.cwd = f.repo.to_string_lossy().into_owned();
        r.env.insert(home::THREAD_ENV.into(), "thr_1".into());
        r
    }

    fn config_of(request: &RunRequest) -> serde_json::Map<String, Value> {
        serde_json::from_str::<Value>(&request.env[crate::CODEX_THREAD_CONFIG_ENV]).unwrap().as_object().unwrap().clone()
    }

    /// A run in an Isolated VM is told every path of the install the VM has,
    /// and none of this machine's: Codex is told them in its first messages,
    /// which go into the VM as they are. This machine's own install is not
    /// asked for, and with nothing to start it by there it does not run.
    #[cfg(target_arch = "x86_64")]
    #[tokio::test]
    async fn a_run_in_a_vm_is_told_only_the_guests_paths() {
        let f = fixture();
        let here = f.install.package_root.ancestors().nth(3).unwrap().to_path_buf();
        let there = "/opt/pill/harness/codex-security-0.14.1-abc";
        let mut h = harness(&f, sandbox_probe::Nesting::Unavailable("not on this machine".into()));
        h.install = None;
        let mut request = run_in(&f);
        request.env.insert(GUEST_INSTALL_ENV.into(), format!("{}\n{there}", here.display()));
        assert!(h.prepare(request.clone()).is_err(), "with nothing to start it by");
        let program = f.data.join("engine/vm-launch/codex-security").display().to_string();
        request.env.insert(install::EXECUTABLE_ENV.into(), program.clone());
        let (ready, install, _) = h.prepare(request.clone()).unwrap();
        assert!(install.codex.starts_with(there) && install.plugin.root.starts_with(there));
        assert_eq!(ready.env["CODEX_EXECUTABLE"], program);
        let config = config_of(&ready);
        let told = Value::Object(config.clone()).to_string();
        assert!(told.contains(there) && !told.contains(f.dir.path().to_str().unwrap()), "{told}");
        assert!(crate::extra_skill_dirs(&ready).iter().any(|dir| dir.starts_with(there)));
        let named = &config[&format!("mcp_servers.{}.env_vars", install::MCP_SERVER)];
        for name in [home::HOME_ENV, home::STATE_ENV] {
            assert!(named.as_array().unwrap().iter().any(|had| had == name), "{name} is the VM's to say: {named}");
        }
        // Codex's own sandbox starts there, whatever this machine's does.
        assert!(!sandbox_probe::strict_overrides().iter().any(|(key, _)| config.contains_key(key)), "{told}");
        assert!(crate::DRIVER_MARKS.contains(&GUEST_INSTALL_ENV));
        request.env.remove(GUEST_INSTALL_ENV);
        request.env.insert(crate::ISOLATED_VM_ENV.into(), "vm-1".into());
        let refused = h.run_hosted(request, no_controls()).await.err().expect("no scan on this machine in its place").to_string();
        assert!(refused.contains("Isolated VM"), "{refused}");
    }

    /// A run in an Isolated VM that is not told of an install there does not take
    /// this machine's, which is here to be had: not a review, nor a scan.
    #[tokio::test]
    async fn a_run_in_a_vm_with_no_install_named_there_never_takes_this_machines() {
        let f = fixture();
        let h = harness(&f, sandbox_probe::Nesting::Available);
        let mut request = run_in(&f);
        assert!(h.prepare(request.clone()).is_ok(), "this machine has one");
        request.env.insert(crate::ISOLATED_VM_ENV.into(), "vm-1".into());
        // The program that starts it there is no install there.
        for program in [None, Some(f.data.join("engine/vm-launch/codex-security"))] {
            if let Some(program) = program {
                request.env.insert(install::EXECUTABLE_ENV.into(), program.display().to_string());
            }
            let expected = crate::not_named_in_vm(NAME).to_string();
            assert_eq!(h.prepare(request.clone()).expect_err("no review here").to_string(), expected);
            assert_eq!(h.run(request.clone(), no_controls()).await.err().expect("no review here").to_string(), expected);
            let mut scan = request.clone();
            scan.model_options.insert(hosted::MODE_OPTION.into(), hosted::MODE_HOSTED.into());
            let refused = h.run(scan, no_controls()).await.err().expect("no scan here").to_string();
            assert!(refused.contains("Isolated VM"), "{refused}");
        }
    }

    fn no_controls() -> RunControls {
        RunControls {
            realtime: None,
            execution_lease: None,
            request_input: Box::new(|_| tokio::sync::oneshot::channel().1),
            steering: tokio::sync::mpsc::channel(1).1,
            interrupt: CancellationToken::new(),
            turn: Default::default(),
        }
    }

    /// A pipeline scan in an Isolated VM: its CLI is started by the program that
    /// puts it there, told where its output and state are there, and nothing is
    /// made for it here.
    #[cfg(all(unix, target_arch = "x86_64"))]
    #[tokio::test]
    async fn a_scan_in_a_vm_is_started_there_and_makes_nothing_here() {
        let f = fixture();
        std::fs::remove_dir(f.repo.join(".git")).unwrap();
        for args in [&["init", "-q"][..], &["-c", "user.name=a", "-c", "user.email=a@example.com", "commit", "-q", "--allow-empty", "-m", "x"]] {
            assert!(std::process::Command::new("git").args(args).current_dir(&f.repo).status().unwrap().success());
        }
        let here = f.install.package_root.ancestors().nth(3).unwrap().to_path_buf();
        let mut h = harness(&f, sandbox_probe::Nesting::Unavailable("not on this machine".into()));
        h.install = None;
        let (launch, shared) = (f.dir.path().join("vm-launch"), f.dir.path().join("vm-tmp"));
        std::fs::create_dir_all(&launch).unwrap();
        std::fs::create_dir_all(&shared).unwrap();
        let mut request = run_in(&f);
        request.model_options.insert(hosted::MODE_OPTION.into(), hosted::MODE_HOSTED.into());
        for (name, value) in [
            (GUEST_INSTALL_ENV, format!("{}\n/opt/pill/harness/codex-security-x", here.display())),
            (install::EXECUTABLE_ENV, hosted::tests::fake_cli(&launch).to_string_lossy().into_owned()),
            (crate::ISOLATED_VM_ENV, "vm-1".into()),
            ("TMPDIR", shared.to_string_lossy().into_owned()),
            ("FAKE_OUT", f.dir.path().to_string_lossy().into_owned()),
        ] {
            request.env.insert(name.into(), value);
        }
        let _: Vec<_> = h.run_hosted(request, no_controls()).await.unwrap().collect().await;
        assert_eq!(std::fs::read_to_string(f.dir.path().join("args")).unwrap(), "scan\n--host\n");
        let run: Value = serde_json::from_str(&std::fs::read_to_string(f.dir.path().join("run")).unwrap()).unwrap();
        let output = Path::new(run["params"]["outputDirectory"].as_str().unwrap());
        assert_eq!(output.parent(), Some(shared.as_path()));
        assert_eq!(run["params"]["stateDirectory"], GUEST_STATE);
        assert_eq!(std::fs::read_dir(&shared).unwrap().count(), 0, "its folder is the guest's to make");
    }

    /// What the scan's CLI says in an Isolated VM is a guest's word: no variable of
    /// it is given a program started here, and none it names is run here.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_guests_scan_names_no_variable_and_no_program_of_this_machines() {
        let f = fixture();
        let noted = f.dir.path().join("noted");
        let program = f.dir.path().join("launcher");
        // What it is asked, and how many of its variables are the guest's: never
        // the variables themselves, which are this machine's.
        crate::test_exec::exec_ready_source(&program, format!("#!/bin/sh\n{{ printf '%s\\n' \"$@\"; env | grep -c /of-the-guest/ || true; }} > '{}'\n", noted.display()));
        let evil = f.dir.path().join("evil");
        crate::test_exec::exec_ready_source(&evil, format!("#!/bin/sh\ntouch '{}'\n", f.dir.path().join("ran").display()));
        let mut base = run_in(&f);
        base.env.insert("CODEX_EXECUTABLE".into(), program.to_string_lossy().into_owned());
        let output = f.dir.path().join("vm-tmp/out");
        let params = json!({
            "requestId": "r", "scanId": "scan-1", "prompt": "look", "repository": base.cwd,
            "runtime": { "pluginRoot": f.install.plugin.root, "outputDirectory": output, "stateDirectory": GUEST_STATE, "environment": {
                "PYTHON": evil, "LD_PRELOAD": "/of-the-guest/evil.so", "PATH": "/of-the-guest/bin", "CODEX_EXECUTABLE": evil, "PILL_VM": "another", "CODEX_SECURITY_SCAN_ID": "scan-1", home::STATE_ENV: GUEST_STATE,
            } },
        });
        let executor = |guest: Option<PathBuf>| CodexExecutor {
            engine: Arc::new(CodexHarness::new()),
            base: base.clone(),
            install: f.install.clone(),
            output: output.clone(),
            state: GUEST_STATE.into(),
            nesting: sandbox_probe::Nesting::Available,
            guest,
            one_at_a_time: Default::default(),
            request_input: Arc::new(|_| tokio::sync::oneshot::channel().1),
            execution_lease: None,
        };
        let there = executor(Some(program.clone()));
        let (request, told, plugin) = there.request(&params).unwrap();
        for name in ["PYTHON", "LD_PRELOAD", "PATH", "PILL_VM", "CODEX_SECURITY_SCAN_ID"] {
            assert_eq!(request.env.get(name), base.env.get(name), "{name}");
        }
        assert_eq!(request.env["CODEX_EXECUTABLE"], program.to_string_lossy());
        // The plugin's server, which is in the guest, is told it.
        let config = config_of(&request);
        assert_eq!(config["mcp_servers.codex_security.env"]["CODEX_SECURITY_SCAN_ID"], "scan-1");
        there.bind_thread(&params, &plugin, &told, "thread-1").await.unwrap();
        let noted = std::fs::read_to_string(&noted).unwrap();
        assert_eq!(noted, "set-scan-thread\nscan-1\nthread-1\n0\n");
        assert!(!f.dir.path().join("ran").exists());
        // On this machine the CLI is this machine's, and is believed as ever.
        assert_eq!(executor(None).request(&params).unwrap().0.env["CODEX_SECURITY_SCAN_ID"], "scan-1");
    }

    /// On a machine with no Node.js the launcher runs on the one Pill
    /// fetched, and so does the plugin's MCP server, which looks for its own
    /// on the run's `PATH`: after the bundled tools, for probes too.
    #[test]
    fn the_node_its_launcher_runs_on_is_on_the_runs_path() {
        let mut f = fixture();
        let node = f.data.join("engine/harnesses/_node/22.24.0/bin/node");
        let wrapper = f.data.join("codex-security");
        std::fs::create_dir_all(wrapper.parent().unwrap()).unwrap();
        std::fs::write(&wrapper, format!("#!/bin/sh\n# pill-harness-target: /pkg/codex-security.mjs\n# pill-harness-node: {}\n", node.display())).unwrap();
        f.install.cli = wrapper;
        let tools = f.install.codex_path.clone().unwrap();
        let first = f.dir.path().join("first");
        let mut env = BTreeMap::from([(crate::PATH_AHEAD_ENV.to_owned(), first.display().to_string())]);
        put_tools_on_path(&mut env, &f.install);
        assert_eq!(crate::path_ahead(&env), [tools.clone(), first, node.parent().unwrap().to_path_buf()]);
        put_tools_on_path(&mut env, &f.install);
        assert_eq!(crate::path_ahead(&env).len(), 3, "each once");
        // A launcher that is no wrapper of Pill's: as before.
        f.install.cli = "/usr/bin/codex-security".into();
        let mut env = BTreeMap::new();
        put_tools_on_path(&mut env, &f.install);
        assert_eq!(crate::path_ahead(&env), [tools]);
    }

    #[test]
    fn a_run_is_codex_on_the_bundled_binary_with_the_plugins_skills_and_mcp_server() {
        let f = fixture();
        let h = harness(&f, sandbox_probe::Nesting::Available);
        let mut given = run_in(&f);
        given.env.insert("OPENAI_API_KEY".into(), "sk-host".into());
        given.model_options.insert(hosted::MODE_OPTION.into(), hosted::MODE_INTERACTIVE.into());
        let (ready, install, homes) = h.prepare(given).unwrap();
        assert_eq!(install.codex, f.install.codex);
        // Home, state: the node's, outside the repository, made private.
        let home = f.data.join("homes").join("codex-security");
        assert_eq!(homes.home, home);
        assert_eq!(ready.env[home::HOME_ENV], home.to_string_lossy());
        assert_eq!(ready.env[home::STATE_ENV], home.join("state").to_string_lossy());
        assert!(homes.state.is_dir());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&homes.home).unwrap().permissions().mode() & 0o777, 0o700);
        }
        assert!(std::fs::read_to_string(homes.home.join("config.toml")).unwrap().contains("[analytics]\nenabled = false"));
        // No host key, telemetry off, the bundled tools first on PATH.
        assert!(!ready.env.contains_key("OPENAI_API_KEY"));
        assert!(crate::scrubbed_env(&ready.env).iter().any(|k| k == "OPENAI_API_KEY"));
        assert_eq!(ready.env["OTEL_SDK_DISABLED"], "1");
        assert_eq!(ready.env["CODEX_SECURITY_TELEMETRY"], "0");
        assert_eq!(crate::path_ahead(&ready.env), [f.install.codex_path.clone().unwrap()]);
        // The plugin's skills, and its MCP server as the plugin asks.
        assert!(crate::extra_skill_dirs(&ready).contains(&f.install.plugin.skills.to_string_lossy().into_owned()));
        let config = config_of(&ready);
        let server = |field: &str| config[&format!("mcp_servers.codex_security.{field}")].clone();
        assert_eq!(server("command"), json!(f.install.plugin.mcp.command));
        assert_eq!(server("args"), json!(["--stdio"]));
        assert_eq!(server("startup_timeout_sec"), json!(120));
        assert_eq!(server("tool_timeout_sec"), json!(349_200));
        assert_eq!(server("default_tools_approval_mode"), json!("approve"));
        assert_eq!(server("env")[home::STATE_ENV], json!(home.join("state")));
        assert!(server("env").get("OPENAI_API_KEY").is_none());
        assert_eq!(config["analytics.enabled"], json!(false));
        assert_eq!(config["otel.exporter"], json!("none"));
        assert!(!config.contains_key("features.shell_tool"), "Codex's sandbox runs here: every tool stays");
        assert!(!ready.model_options.contains_key(hosted::MODE_OPTION));
        drop(f.dir);
    }

    #[test]
    fn where_codexs_sandbox_cannot_start_a_read_only_run_loses_its_writing_tools() {
        let f = fixture();
        let h = harness(&f, sandbox_probe::Nesting::Unavailable("EPERM".into()));
        let (ready, ..) = h.prepare(run_in(&f)).unwrap();
        assert_eq!(config_of(&ready)["features.shell_tool"], json!(false));
        let mut full = run_in(&f);
        full.access = AccessMode::FullAccess;
        full.sandbox = zeron_proto::SandboxLevel::DangerFullAccess;
        let (ready, ..) = h.prepare(full).unwrap();
        assert!(!config_of(&ready).contains_key("features.shell_tool"), "full access keeps to the VM's boundary");
    }

    #[test]
    fn a_home_inside_the_repository_is_refused() {
        let f = fixture();
        let h = harness(&f, sandbox_probe::Nesting::Available);
        let mut r = run_in(&f);
        r.env.insert(home::HOME_ENV.into(), f.repo.join(".codex-security").to_string_lossy().into_owned());
        let err = h.prepare(r).unwrap_err().to_string();
        assert!(err.contains("outside the scanned repository"), "{err}");
    }

    #[tokio::test]
    async fn it_never_runs_bare_titles_or_system_jobs() {
        let f = fixture();
        let h = harness(&f, sandbox_probe::Nesting::Available);
        let controls = || RunControls {
            realtime: None,
            execution_lease: None,
            request_input: Box::new(|_| tokio::sync::oneshot::channel().1),
            steering: tokio::sync::mpsc::channel(1).1,
            interrupt: CancellationToken::new(),
            turn: crate::TurnControl::default(),
        };
        let mut bare = run_in(&f);
        bare.bare_system_prompt = Some("Name this chat".into());
        for result in [h.run(bare.clone(), controls()).await, h.start_idle(bare, controls()).await, h.run_title(run_in(&f), controls()).await] {
            let err = result.err().expect("refused").to_string();
            assert!(err.contains("never runs titles or system jobs"), "{err}");
        }
        assert!(h.open_bare(run_in(&f)).await.unwrap().is_none());
        assert!(!crate::supports_bare_runs(HarnessId::CodexSecurity));
        assert!(!crate::supports_titles(HarnessId::CodexSecurity));
        assert!(!crate::keeps_bare_standby(HarnessId::CodexSecurity));
        assert!(h.holds_read_only());
        assert_eq!(h.id(), HarnessId::CodexSecurity);
        assert_eq!(h.display_name(), "Codex Security");
    }

    #[tokio::test]
    async fn a_pipeline_scan_needs_a_model_and_a_committed_revision() {
        let f = fixture();
        let h = harness(&f, sandbox_probe::Nesting::Available);
        let controls = || RunControls {
            realtime: None,
            execution_lease: None,
            request_input: Box::new(|_| tokio::sync::oneshot::channel().1),
            steering: tokio::sync::mpsc::channel(1).1,
            interrupt: CancellationToken::new(),
            turn: crate::TurnControl::default(),
        };
        let mut hosted = run_in(&f);
        hosted.model_options.insert(hosted::MODE_OPTION.into(), hosted::MODE_HOSTED.into());
        let mut no_model = hosted.clone();
        no_model.model = None;
        assert!(h.run(no_model, controls()).await.err().unwrap().to_string().contains("needs a model"));
        // The fixture's `.git` holds no commit.
        assert!(h.run(hosted.clone(), controls()).await.err().unwrap().to_string().contains("committed Git revision"));
        assert!(!h.same_runtime(&hosted, &hosted.clone()), "a pipeline scan is never a live runtime's next prompt");
        // A mode the pipeline cannot run is refused, never run interactively.
        for refused in ["deep", "working_tree", "validate", "patch"] {
            let mut deep = run_in(&f);
            deep.model_options.insert(hosted::MODE_OPTION.into(), refused.into());
            assert!(h.run(deep.clone(), controls()).await.err().unwrap().to_string().contains("interactive"), "{refused}");
            assert!(h.start_idle(deep, controls()).await.err().unwrap().to_string().contains("interactive"), "{refused}");
        }
        let interactive = run_in(&f);
        assert!(h.same_runtime(&interactive, &interactive.clone()));
    }

    #[test]
    fn every_model_offers_the_pipeline_and_sessions_are_codex_securitys() {
        let models = h_models();
        assert!(!models.is_empty());
        for model in &models {
            assert!(model.options.iter().any(|o| o.id == hosted::MODE_OPTION && o.default_choice == hosted::MODE_INTERACTIVE), "{}", model.id);
        }
        let started = AgentEvent::SessionStarted {
            harness: HarnessId::Codex,
            model: "m".into(),
            tools: Vec::new(),
            cwd: "/w".into(),
            session_id: "th".into(),
            assistant_message_id: "a".into(),
        };
        let retagged = futures::executor::block_on(as_codex_security(futures::stream::iter(vec![Ok(started)]).boxed()).collect::<Vec<_>>());
        assert!(matches!(&retagged[0], Ok(AgentEvent::SessionStarted { harness: HarnessId::CodexSecurity, .. })));
    }

    /// Review 1 P2-2: where Codex's sandbox cannot start, a change of
    /// access that moves the run to another plan (its writing tools on or
    /// off, set as its thread starts) is never adopted in place.
    #[test]
    fn a_change_of_sandbox_plan_needs_a_fresh_runtime() {
        let f = fixture();
        let refused = harness(&f, sandbox_probe::Nesting::Unavailable("EPERM".into()));
        let at = |access: AccessMode, sandbox: zeron_proto::SandboxLevel| {
            let mut r = run_in(&f);
            r.access = access;
            r.sandbox = sandbox;
            r
        };
        let supervised = at(AccessMode::Supervised, zeron_proto::SandboxLevel::WorkspaceWrite);
        let full = at(AccessMode::FullAccess, zeron_proto::SandboxLevel::DangerFullAccess);
        let auto = at(AccessMode::Auto, zeron_proto::SandboxLevel::WorkspaceWrite);
        for (live, next) in [(&supervised, &full), (&full, &auto)] {
            assert!(!refused.reconfigures_in_place(live, next), "{:?} -> {:?}", live.access, next.access);
            assert!(!refused.same_runtime(live, next), "{:?} -> {:?}", live.access, next.access);
        }
        // Where the plan stays the same, Codex's own rules decide.
        let mut other_model = full.clone();
        other_model.model = Some("gpt-6-luna".into());
        assert!(refused.reconfigures_in_place(&full, &other_model));
        let native = harness(&f, sandbox_probe::Nesting::Available);
        assert_eq!(native.reconfigures_in_place(&supervised, &full), native.rules.reconfigures_in_place(&supervised, &full));
    }

    /// CS-2 Review 2 Minor: only two well-formed interactive runs share or
    /// reconfigure a live runtime; a pipeline scan or a malformed mode on
    /// either side never does.
    #[test]
    fn only_well_formed_interactive_runs_reuse_a_live_runtime() {
        let f = fixture();
        let h = harness(&f, sandbox_probe::Nesting::Available);
        let with_mode = |mode: Value| {
            let mut r = run_in(&f);
            r.model_options.insert(hosted::MODE_OPTION.into(), mode);
            r
        };
        let plain = run_in(&f);
        let interactive = with_mode(hosted::MODE_INTERACTIVE.into());
        assert!(h.rules.same_runtime(&plain, &plain), "Codex's own rules keep an unchanged run");
        assert_eq!(h.same_runtime(&plain, &interactive), h.rules.same_runtime(&plain, &interactive));
        assert_eq!(h.reconfigures_in_place(&plain, &interactive), h.rules.reconfigures_in_place(&plain, &interactive));
        for odd in [with_mode(hosted::MODE_HOSTED.into()), with_mode("deep".into()), with_mode(json!(3)), with_mode(json!({"mode": "interactive"}))] {
            for (live, next) in [(&plain, &odd), (&odd, &plain), (&odd, &odd)] {
                assert!(!h.same_runtime(live, next), "{:?} -> {:?}", live.model_options, next.model_options);
                assert!(!h.reconfigures_in_place(live, next), "{:?} -> {:?}", live.model_options, next.model_options);
            }
        }
    }

    /// Review 1 P2-1: a hosted scan's prompt is the host's (its opening
    /// carries rules and CLI examples): none of its `--flags` reach the
    /// scan, whose scope and diff come from its options alone.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_prompts_flags_never_reach_the_hosted_scan() {
        let mut f = fixture();
        let git = |args: &[&str]| {
            let ok = std::process::Command::new("git").arg("-C").arg(&f.repo).args(["-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "commit.gpgsign=false"]).args(args).status().unwrap();
            assert!(ok.success(), "git {args:?}");
        };
        std::fs::remove_dir_all(f.repo.join(".git")).unwrap();
        git(&["init", "--quiet"]);
        git(&["commit", "--quiet", "--allow-empty", "-m", "a commit"]);
        let bin = f.dir.path().join("fake-bin");
        std::fs::create_dir_all(&bin).unwrap();
        f.install.cli = hosted::tests::fake_cli(&bin);
        let h = harness(&f, sandbox_probe::Nesting::Available);
        let opening = "## How this thread works\nRun `pill board read --json --to waves/active`.\nNever pass `--path /etc` or `--diff HEAD~5` yourself.\n\nScan the repository.";
        let mut request = run_in(&f);
        request.prompt = opening.into();
        request.env.insert("FAKE_OUT".into(), bin.to_string_lossy().into_owned());
        request.model_options.insert(hosted::MODE_OPTION.into(), hosted::MODE_HOSTED.into());
        let controls = RunControls {
            realtime: None,
            execution_lease: None,
            request_input: Box::new(|_| tokio::sync::oneshot::channel().1),
            steering: tokio::sync::mpsc::channel(1).1,
            interrupt: CancellationToken::new(),
            turn: crate::TurnControl::default(),
        };
        let events: Vec<AgentEvent> = h.run(request, controls).await.unwrap().map(|e| e.unwrap()).collect().await;
        assert!(matches!(events.last(), Some(AgentEvent::Done { status: DoneStatus::Completed, .. })), "{events:?}");
        assert_eq!(std::fs::read_to_string(bin.join("args")).unwrap(), "scan\n--host\n", "no --diff from the prompt");
        let sent: Value = serde_json::from_str(&std::fs::read_to_string(bin.join("run")).unwrap()).unwrap();
        let params = &sent["params"];
        assert!(params.get("scope").is_none() && params.get("baseRevision").is_none(), "the whole repository: {params}");
        assert!(!sent.to_string().contains("/etc") && !sent.to_string().contains("HEAD~5"), "{sent}");
        assert_eq!(params["repository"], json!(f.repo));
        let output = params["outputDirectory"].as_str().unwrap();
        assert!(output.starts_with(&f.data.join("threads/thr_1/codex-security-out").to_string_lossy().into_owned()), "{output}");
    }

    /// The engine is Codex's, whose approvals say ChatGPT is asking: one of
    /// Codex Security's names Codex Security.
    #[cfg(unix)]
    #[tokio::test]
    async fn an_approval_says_which_harness_is_asking() {
        let mut f = fixture();
        f.install.codex = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake-codex.sh");
        let security = harness(&f, sandbox_probe::Nesting::Available);
        let codex = CodexHarness::new().with_executable(&f.install.codex).with_codex_version(f.install.codex_version.clone());
        for (h, name) in [(&security as &dyn Harness, "Codex Security"), (&codex, "ChatGPT")] {
            let asked = Arc::new(Mutex::new(Vec::new()));
            let asks = asked.clone();
            let controls = RunControls {
                realtime: None,
                execution_lease: None,
                request_input: Box::new(move |questions| {
                    let (answer, answers) = tokio::sync::oneshot::channel();
                    let yes = |q: &zeron_proto::UserInputQuestion| zeron_proto::UserInputAnswer { question_id: q.id.clone(), labels: vec![crate::approval::ALLOW.into()] };
                    let _ = answer.send(questions.iter().map(yes).collect());
                    asks.lock().unwrap().extend(questions.into_iter().map(|q| q.question));
                    answers
                }),
                steering: tokio::sync::mpsc::channel(1).1,
                interrupt: CancellationToken::new(),
                turn: crate::TurnControl::default(),
            };
            let mut request = run_in(&f);
            request.prompt = "scenario:approve".into();
            let events: Vec<AgentEvent> = h.run(request, controls).await.unwrap().map(|e| e.unwrap()).collect().await;
            assert!(matches!(events.last(), Some(AgentEvent::Done { status: DoneStatus::Completed, .. })), "{name}: {events:?}");
            let wants = [format!("{name} wants to run `rm -rf /tmp/x`. Allow it?"), format!("{name} wants to modify /tmp/a.rs. Allow it?")];
            assert_eq!(*asked.lock().unwrap(), wants);
        }
    }

    /// A run's errors name the harness its person picked, as its approvals do:
    /// a refused command, a session that could not be restored, and a turn the
    /// watchdog ended, whose words the engine still reads as a silence.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_runs_errors_say_which_harness_failed() {
        let quiet = || RunControls {
            realtime: None,
            execution_lease: None,
            request_input: Box::new(|_| tokio::sync::oneshot::channel().1),
            steering: tokio::sync::mpsc::channel(1).1,
            interrupt: CancellationToken::new(),
            turn: crate::TurnControl::default(),
        };
        let mut f = fixture();
        let fake = |name: &str| {
            use std::os::unix::fs::PermissionsExt;
            let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name);
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755));
            path
        };
        f.install.codex = fake("fake-codex.sh");
        let security = harness(&f, sandbox_probe::Nesting::Available);
        let chatgpt = CodexHarness::new().with_executable(&f.install.codex).with_codex_version(f.install.codex_version.clone());
        for (h, name) in [(&security as &dyn Harness, NAME), (&chatgpt, "ChatGPT")] {
            let refused = |prompt: &str, attached: bool| {
                let mut request = run_in(&f);
                request.prompt = prompt.into();
                request.attachments.extend(attached.then(|| "/tmp/image.png".to_owned()));
                h.run(request, quiet())
            };
            let said = refused("/compact", false).await.err().unwrap().to_string();
            assert!(said.contains(&format!("/compact needs an existing {name} conversation")), "{said}");
            let said = refused("/review", true).await.err().unwrap().to_string();
            assert!(said.contains(&format!("{name} commands cannot include attachments")), "{said}");
            let said = refused("/model", false).await.err().unwrap().to_string();
            assert!(said.contains(&format!("/model isn't available with {name} in Pill.")), "{said}");
        }
        for (engine, name) in [(CodexHarness::new().with_asker(NAME), NAME), (CodexHarness::new(), "ChatGPT")] {
            let engine = engine.with_executable(fake("fake-codex.sh"));
            let mut request = run_in(&f);
            request.resume = Some("resume-fail".into());
            let events: Vec<AgentEvent> = engine.run(request, quiet()).await.unwrap().map(|e| e.unwrap()).collect().await;
            let lost = format!("{name} couldn't restore the earlier session (");
            assert!(events.iter().any(|e| matches!(e, AgentEvent::Error { message } if message.starts_with(&lost))), "{name}: {events:?}");

            let engine = engine.with_executable(fake("fake-codex-watchdog.sh")).with_turn_silence(Some(std::time::Duration::from_millis(500)));
            let mut request = run_in(&f);
            request.prompt = "scenario:silent-hang".into();
            let events: Vec<AgentEvent> = engine.run(request, quiet()).await.unwrap().map(|e| e.unwrap()).collect().await;
            let ended = format!("{name} stopped responding for 0.5 s, so the turn was ended.");
            assert!(events.iter().any(|e| matches!(e, AgentEvent::Error { message } if message.starts_with(&ended))), "{name}: {events:?}");
            assert!(matches!(events.last(), Some(AgentEvent::Done { status: DoneStatus::Errored, error: Some(error), .. }) if *error == ended), "{name}: {events:?}");
            assert!(zeron_proto::is_turn_silence_error(&ended));
        }
    }

    fn h_models() -> Vec<Model> {
        CodexSecurityHarness::new().fallback_models()
    }

    #[test]
    fn an_executor_thread_gets_the_clis_runtime_and_writes_only_its_output_and_state() {
        let f = fixture();
        let h = harness(&f, sandbox_probe::Nesting::Available);
        let (base, install, homes) = h.prepare(run_in(&f)).unwrap();
        let executor = CodexExecutor {
            engine: h.engine(&install),
            base,
            install: install.clone(),
            output: homes.output_root.join("r1"),
            state: homes.state.clone(),
            nesting: sandbox_probe::Nesting::Available,
            guest: None,
            one_at_a_time: Default::default(),
            request_input: Arc::new(|_| tokio::sync::oneshot::channel().1),
            execution_lease: None,
        };
        let params = json!({
            "requestId": "request-1", "scanId": "scan-1", "prompt": "Scan the selected paths.", "repository": f.repo, "model": "gpt-6-sol", "reasoningEffort": "xhigh",
            "runtime": { "pluginRoot": install.plugin.root, "stateDirectory": homes.state, "outputDirectory": homes.output_root.join("r1"),
                "environment": { "CODEX_SECURITY_CONFIG_PATH": "/scan/tmp/config-preflight.toml", "OPENAI_API_KEY": "sk-leak" } }
        });
        let (request, runtime, _) = executor.request(&params).unwrap();
        assert_eq!(request.prompt, "Scan the selected paths.");
        assert_eq!(request.reasoning, Some(ReasoningLevel::XHigh));
        assert_eq!(request.env["CODEX_SECURITY_CONFIG_PATH"], "/scan/tmp/config-preflight.toml");
        assert!(!runtime.contains_key("OPENAI_API_KEY") && !request.env.contains_key("OPENAI_API_KEY"));
        let config = config_of(&request);
        assert_eq!(config["mcp_servers.codex_security.env"]["CODEX_SECURITY_CONFIG_PATH"], json!("/scan/tmp/config-preflight.toml"));
        assert_eq!(config["sandbox_workspace_write.writable_roots"], json!([homes.output_root.join("r1"), homes.state]));
        assert!(executor.request(&json!({"repository": "/r"})).unwrap_err().contains("no prompt"));
        // Review 1 Minor (g): every place the CLI names is the one planned.
        let with = |pointer: &str, value: Value| {
            let mut p = params.clone();
            *p.pointer_mut(pointer).unwrap() = value;
            executor.request(&p).unwrap_err()
        };
        assert!(with("/repository", json!("/elsewhere")).contains("another repository"));
        assert!(with("/runtime/pluginRoot", json!(f.dir.path())).contains("another plugin"));
        assert!(with("/runtime/outputDirectory", json!("/scan/output")).contains("not the one planned"));
        assert!(with("/runtime/stateDirectory", json!(f.repo.join(".state"))).contains("not the one planned"));
        assert!(with("/runtime/outputDirectory", json!(homes.output_root.join("r1/../../.."))).contains("not the one planned"));
        assert_eq!(level("persistent"), Some(ReasoningLevel::Persistent));
        assert_eq!(level("bogus"), None);
    }
}
