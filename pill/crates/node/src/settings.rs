//! What the node writes before a run.
//!
//! Each harness reads its settings in its own way: some from variables
//! in its environment, some from a file in its own folder. The node knows
//! none of them by name. The hub sends one table for each harness, as data,
//! and the node fills in the places it marks:
//!
//! - `{address}`: the one address for model requests;
//! - `{token}`: the thread's token, the harness's key for those requests;
//! - `{model}`: the thread's model, or the harness's `default`;
//! - `{models.<name>}`: one of the harness's model names;
//! - `{model_format}`: the request format the thread's model is served in
//!   (`messages`, `responses`, `chat`, `gemini`), as the hub says
//!   (`Settings::model_formats`); `messages` where it says none;
//! - `{model_provider}`: the provider pill's harness settings name the
//!   gateway under for that format: `pill-google` for `gemini`,
//!   `pill-openai` for `responses`, `pill-chat` for `chat` (OpenAI's chat
//!   completions), else `pill`. A harness that speaks
//!   more than one format (OpenCode) is pointed at the right one with it;
//! - `{api_models}`: on an API provider, the names of the models it serves
//!   (`StartTurn::api_models`), comma-separated: each trimmed, none blank or
//!   with a comma in it, none twice, in the order given, and the run's model
//!   among them (first) where it is not; the run's model alone where the hub
//!   sent none. Antigravity is told its gateway fleet with it;
//! - `{tools_at}`, `{tools_key}`: where the node's own tool server listens
//!   and the key that names the run's thread to it (a variable's alone);
//!   empty for a run with no thread of its own;
//! - `{mcp_servers}`: this node's MCP servers, as the `mcpServers` object
//!   harnesses read (`{"name": {"command": .., "args": [..]}}`, or
//!   `{"type": "http", "url": ..}` for an https address);
//! - `{skills}`: always `[]` now: the hub keeps the skills, laid out in a
//!   thread's working folder for each turn (`crate::skill_sync`), and a
//!   node's own (the deprecated `node.set_skills`) reach no run;
//! - `{home}`: the harness's own folder inside the node's
//!   (`<data>/homes/<harness>`), and `{data}`: the node's folder.
//!
//! A body that begins with `{verbatim}` ([`pill_proto::wire::VERBATIM`]) is
//! written as it is after it, with nothing filled in: a program's source the
//! hub ships as a file (Pi's extension), whose own braces are its own.
//!
//! Every file is written in the node's folder, under `{home}`: never in the
//! person's home folder ([`harness_tools::Paths`]). A harness is told where
//! its home is by the variables of its settings' `home`, which every run
//! gets. `HOME` itself is left as it is on macOS, where the person's
//! Keychain is reached through it.
//!
//! Every run's process is also given `PILL_MCP_SERVERS` holding the same,
//! when the node has any, but one in an Isolated VM. A node's MCP servers
//! are its own: the hub sends each node only its own.
//!
//! Those reach a harness where its settings say it reads them
//! ([`HarnessSettings::tools`]): the servers merged into its own file, in
//! its own shape, and the skills linked into its own folder
//! ([`harness_tools`]). Claude Code's and Muse Code's go with each run
//! instead ([`harness_tools::every_threads_servers`]).
//!
//! A variable goes to one thread's process, so it may hold the token. A file
//! is shared by every thread of the harness on the node, so it may not.

use std::collections::BTreeMap;
use std::path::PathBuf;

use pill_proto::wire::{HarnessSettings, Settings, SettingsFile, VERBATIM};
use serde_json::{json, Map, Value};

pub use crate::grants::RunAuth;
use crate::harness_tools::{self, Paths, Target};

#[cfg(any(windows, test))]
pub(crate) mod mode_links;

/// The node's notes of the hard links in a folder (`mode_links`, Windows).
pub(crate) const LINK_NOTES: &str = ".pill-links.json";

/// This node's MCP servers that are on, as the `mcpServers` object. A
/// command line is split as a shell would; one that cannot be read is left
/// out.
pub fn mcp_servers(settings: &Settings) -> Value {
    let mut servers = Map::new();
    for (name, target) in harness_tools::targets(settings) {
        let entry = match target {
            Target::Address(url) => json!({ "type": "http", "url": url }),
            Target::Command { command, args } => json!({ "command": command, "args": args }),
        };
        servers.insert(name, entry);
    }
    Value::Object(servers)
}

/// What `{skills}` is filled with: none. The hub keeps the skills (Slice
/// 2), laid out for each turn in the thread's working folder; the node's
/// own (`Settings::skills`, from the deprecated `node.set_skills`) are
/// never written where a harness reads them, nor named to a run.
pub fn skills(_settings: &Settings) -> Value {
    Value::Array(Vec::new())
}

/// What the tool places are filled with.
struct Tools {
    mcp_servers: String,
    skills: String,
}

impl Tools {
    fn of(settings: &Settings) -> Tools {
        Tools { mcp_servers: mcp_servers(settings).to_string(), skills: skills(settings).to_string() }
    }
}

/// Check a table of settings before it is taken.
pub fn check(settings: &Settings) -> Result<(), String> {
    for harness in &settings.harnesses {
        if harness.harness.trim().is_empty() {
            return Err("a harness's settings have no harness name".into());
        }
        for file in &harness.files {
            // A body written as it is holds no name of ours: its `{token}` is its own.
            let filled = !file.body.starts_with(VERBATIM) && file.body.contains("{token}");
            if filled || file.path.contains("{token}") {
                return Err(format!(
                    "the file {} of {} holds the thread's token: a file is shared by every thread, only a variable may hold it",
                    file.path, harness.harness
                ));
            }
        }
    }
    Ok(())
}

/// The node's knob for the engine's regular idle cap: how many threads'
/// agents stay warm between turns at once, the least recently used one
/// ended past it (its next message resumes its harness session). `0` lifts
/// the cap. Unset, the engine's default by the host's memory: 4 up to
/// 10 GiB, 10 up to 20 GiB, 16 up to 40 GiB, else 24 (8 when unknown).
pub const ENV_MAX_IDLE_SESSIONS: &str = "PILL_NODE_MAX_IDLE_SESSIONS";
/// The node's knob for the engine's pinned pool (the owner's assistant,
/// channel threads), apart from the regular cap. `0` lifts it. Unset, the
/// engine's default (4), or lifted when the regular cap is
/// (`PILL_NODE_MAX_IDLE_SESSIONS=0`): a node that lifts the regular cap
/// never caps its pinned threads tighter.
pub const ENV_MAX_IDLE_PINNED_SESSIONS: &str = "PILL_NODE_MAX_IDLE_PINNED_SESSIONS";
/// The node's knob for how long a background thread's agent stays warm
/// after its turn ends, in milliseconds. Background is the hub's `Low` idle
/// priority (`Thread::idle_priority`): workers, helpers, hidden hub
/// threads, archived threads, unlisted routine runs, and agent-opened
/// discussions the member has not taken up. `0` gives it the regular
/// window. Unset, the engine's default (60 s). A turn the engine only
/// guessed had ended (no harness turn end yet) keeps the regular window.
pub const ENV_BACKGROUND_IDLE_MS: &str = "PILL_NODE_BACKGROUND_IDLE_MS";

/// The engine variables the bounds are said in.
const ENGINE_IDLE_MS: &str = "ZERON_SESSION_IDLE_MS";
const ENGINE_MAX_IDLE_SESSIONS: &str = "ZERON_MAX_IDLE_SESSIONS";
const ENGINE_MAX_IDLE_PINNED_SESSIONS: &str = "ZERON_MAX_IDLE_PINNED_SESSIONS";
const ENGINE_BACKGROUND_IDLE_MS: &str = "ZERON_BACKGROUND_SESSION_IDLE_MS";

/// The bounds on the engine's warm-process pool: how many idle threads keep
/// their agent's processes (a `claude`, its MCP servers) between turns, and
/// for how long. A thread with a turn running, background work, a wait or a
/// queued message is never ended by them; an ended one resumes its harness
/// session on its next message. Each bound left `None` is the engine's own
/// default (a regular window of 10 minutes; 4 to 24 regular threads warm by
/// the host's memory, and 4 pinned; 60 s for a background thread).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IdleBounds {
    /// How long an idle thread keeps its processes (the hub's
    /// [`Settings::idle_ms`]).
    pub idle_ms: Option<u64>,
    /// [`ENV_MAX_IDLE_SESSIONS`].
    pub max_idle_sessions: Option<u64>,
    /// [`ENV_MAX_IDLE_PINNED_SESSIONS`].
    pub max_idle_pinned_sessions: Option<u64>,
    /// [`ENV_BACKGROUND_IDLE_MS`].
    pub background_idle_ms: Option<u64>,
}

impl IdleBounds {
    /// The bounds from the hub's idle window and the node's knobs, read
    /// through `env`. A knob that is not a whole number is left unset (the
    /// engine's default, or an engine variable the node was started with),
    /// silently: this runs before the node's logging starts.
    pub fn resolve(idle_ms: Option<u64>, env: impl Fn(&str) -> Option<String>) -> IdleBounds {
        let number = |name: &str| env(name).and_then(|value| value.trim().parse::<u64>().ok());
        IdleBounds {
            idle_ms,
            max_idle_sessions: number(ENV_MAX_IDLE_SESSIONS),
            max_idle_pinned_sessions: number(ENV_MAX_IDLE_PINNED_SESSIONS),
            background_idle_ms: number(ENV_BACKGROUND_IDLE_MS),
        }
    }

    /// The engine's idle window variable and its value: `None` clears it
    /// (the engine's default window).
    pub fn idle_var(&self) -> (&'static str, Option<String>) {
        (ENGINE_IDLE_MS, self.idle_ms.map(|ms| ms.to_string()))
    }

    /// The engine variables the node's knobs set, those that are set: the
    /// rest are left as the node's process has them.
    pub fn engine_vars(&self) -> Vec<(&'static str, String)> {
        [
            (ENGINE_MAX_IDLE_SESSIONS, self.max_idle_sessions),
            (ENGINE_MAX_IDLE_PINNED_SESSIONS, self.max_idle_pinned_sessions),
            (ENGINE_BACKGROUND_IDLE_MS, self.background_idle_ms),
        ]
        .into_iter()
        .filter_map(|(name, value)| value.map(|value| (name, value.to_string())))
        .collect()
    }
}

pub fn for_harness<'a>(settings: &'a Settings, harness: &str) -> Option<&'a HarnessSettings> {
    settings.harnesses.iter().find(|entry| entry.harness == harness)
}

/// The model a run uses: the thread's, or the harness's default.
pub fn model_for(harness: &HarnessSettings, thread_model: Option<&str>) -> Option<String> {
    thread_model
        .filter(|model| !model.trim().is_empty())
        .map(str::to_owned)
        .or_else(|| harness.models.get("default").cloned())
}

/// The model a run names to the engine (`model_in_run`): the run's model,
/// as the harness's settings name it there (`model_in_run_as`, `{model}`
/// the model).
pub fn model_in_run(harness: &HarnessSettings, thread_model: Option<&str>) -> Option<String> {
    let model = model_for(harness, thread_model)?;
    Some(match harness.model_in_run_as.as_deref().filter(|named| named.contains("{model}")) {
        Some(named) => named.replace("{model}", &model),
        None => model,
    })
}

/// The format a model is served in, as the hub says: `messages` where it
/// says none.
pub fn format_of<'a>(settings: &'a Settings, model: Option<&str>) -> &'a str {
    model.and_then(|model| settings.model_formats.get(model)).map(String::as_str).filter(|f| !f.trim().is_empty()).unwrap_or("messages")
}

/// What a run of `harness` for a thread on `thread_model` is told at its
/// start of the wire the gateway serves its model in ([`format_of`] of the
/// run's model, [`model_for`]): the same for the same wire however it is
/// written, another once the hub serves the model in another, or the
/// thread moves to a model served in another.
pub fn wire_fingerprint(settings: &Settings, harness: &HarnessSettings, thread_model: Option<&str>) -> String {
    let model = model_for(harness, thread_model);
    format!("pill-gateway-format:{}", canonical_format(format_of(settings, model.as_deref())))
}

/// What a run of `harness` through the gateway for a thread on
/// `thread_model` is told of it at its start, and holds to until it ends:
/// the gateway's address, as runs here reach it (`settings` as
/// [`crate::node::Shared::settings`] gives them), and for Pi its model's
/// wire ([`wire_fingerprint`]). Another once the gateway is at another
/// address: a process parked with the old one would send every request
/// where no gateway is.
pub fn gateway_fingerprint(settings: &Settings, harness: &HarnessSettings, thread_model: Option<&str>) -> String {
    let address = settings.address.as_deref().unwrap_or_default();
    match pill_proto::api::harness_id(&harness.harness).as_str() {
        "pi" => format!("pill-gateway:{address} {}", wire_fingerprint(settings, harness, thread_model)),
        _ => format!("pill-gateway:{address}"),
    }
}

/// A gateway format by one name for each wire, however the hub writes it
/// (as Pi's extension takes them, `apiFor()`): `anthropic` is `messages`,
/// `openai` is `responses`, `chat_completions` is `chat` and `google` is
/// `gemini`; any other, trimmed and in lower case.
pub fn canonical_format(format: &str) -> String {
    let format = pill_proto::rows::request_format(&format.trim().to_ascii_lowercase());
    match format.as_str() {
        "chat_completions" => "chat".to_owned(),
        _ => format,
    }
}

/// Where Pi's settings stage pill's extension for it.
const PI_EXTENSION_PATH: &str = "{home}/agent/extensions/pill.ts";
/// The line that marks a copy of the extension as pill's own, kept up to
/// date by the hub (`pill-hub` at its start); a member's own has it taken out.
const PI_EXTENSION_MARKER: &str = "// pill-extension:";

/// Whether a Pi run through the gateway can start with the copy of pill's
/// extension its settings stage (`agent/extensions/pill.ts`): one that
/// does not speak the wire the run's model is served in (Pi's API for it:
/// `openai-completions` for chat completions, `openai-responses` for the
/// Responses API) would send every request in another, each refused as a
/// model no account serves. Said before the run starts, with what to do,
/// rather than every turn failing with nothing of why. Messages and any
/// other wire (one a member's own copy may speak) are never refused here;
/// nor is a Pi off the gateway, or one with no copy staged.
pub fn check_pi_extension_wire(settings: &Settings, harness: &HarnessSettings, thread_model: Option<&str>, mode: RunAuth) -> Result<(), String> {
    if pill_proto::api::harness_id(&harness.harness) != "pi" || !reaches_gateway(harness, mode) {
        return Ok(());
    }
    let Some(file) = files_of(harness, mode).into_iter().find(|file| file.path.trim() == PI_EXTENSION_PATH) else {
        return Ok(());
    };
    let body = file.body.strip_prefix(VERBATIM).unwrap_or(&file.body);
    let model = model_for(harness, thread_model);
    let format = canonical_format(format_of(settings, model.as_deref()));
    let (api, served) = match format.as_str() {
        "chat" => ("openai-completions", "chat completions"),
        "responses" => ("openai-responses", "the Responses API"),
        _ => return Ok(()),
    };
    if body.contains(api) {
        return Ok(());
    }
    let model = model.as_deref().unwrap_or("its default model");
    let fix = if body.lines().any(|line| line.trim_start().starts_with(PI_EXTENSION_MARKER)) {
        "It is pill.dev's own copy, from an earlier version: restart pill-hub so it brings the copy up to date, then send the message again.".to_owned()
    } else {
        format!(
            "It is your own copy (its `{PI_EXTENSION_MARKER}` line taken out), so pill.dev never updates it. Update `file.{PI_EXTENSION_PATH}` on the pi harness (harness.set, or ask your Home assistant), or put back its `{PI_EXTENSION_MARKER} 2` line and restart pill-hub to take pill.dev's copy."
        )
    };
    Err(format!(
        "This Pi turn did not start: the gateway serves {model} over {served} ({format}), and Pi's extension (agent/extensions/pill.ts) does not speak it (it has no `{api}`), so every request would be refused. {fix}"
    ))
}

/// Every provider OpenCode's settings name the gateway under
/// ([`provider_for`]): all its runs through the gateway may use
/// ([`with_mode_providers`]).
const OPENCODE_GATEWAY_PROVIDERS: [&str; 4] = ["pill", "pill-google", "pill-openai", "pill-chat"];

/// The provider pill's harness settings name the gateway under for a format.
pub fn provider_for(format: &str) -> &'static str {
    match format.trim().to_ascii_lowercase().as_str() {
        "gemini" | "google" => "pill-google",
        "responses" | "openai" => "pill-openai",
        // OpenAI's chat completions: a model served in them alone (one a
        // pill-router routes over no other wire).
        "chat" | "chat_completions" => "pill-chat",
        _ => "pill",
    }
}

/// The models an API provider serves, as `{api_models}` gives them: trimmed,
/// none blank or with a comma in it (the list is split on commas), none
/// twice, in the order given; the run's model first where it is not among
/// them.
pub fn api_models_line(models: &[String], model: Option<&str>) -> String {
    let usable = |id: &str| !id.is_empty() && !id.contains(',');
    let mut out: Vec<&str> = Vec::new();
    for id in models.iter().map(|id| id.trim()).filter(|id| usable(id)) {
        if !out.contains(&id) {
            out.push(id);
        }
    }
    if let Some(model) = model.map(str::trim).filter(|model| usable(model))
        && !out.contains(&model)
    {
        out.insert(0, model);
    }
    out.join(",")
}

/// What the places in a template are filled with.
#[derive(Clone)]
struct Fill<'a> {
    address: &'a str,
    /// `{api_models}`, as [`api_models_line`] gives it.
    api_models: String,
    /// `{tools_at}` and `{tools_key}`: a run's alone.
    tools_at: Option<String>,
    tools_key: Option<String>,
    token: Option<&'a str>,
    model: Option<&'a str>,
    /// The format the model is served in.
    format: &'a str,
    models: &'a BTreeMap<String, String>,
    tools: &'a Tools,
    /// The harness's own folder, and the node's.
    home: Option<String>,
    data: Option<String>,
}

impl Fill<'_> {
    fn fill(&self, template: &str) -> Result<String, String> {
        if let Some(as_it_is) = template.strip_prefix(VERBATIM) {
            return Ok(as_it_is.to_owned());
        }
        let mut out = String::with_capacity(template.len());
        let mut rest = template;
        while let Some(start) = rest.find('{') {
            out.push_str(&rest[..start]);
            let after = &rest[start + 1..];
            // To the next brace of either kind, never past a `{`: no place's
            // name holds one, and a search on to a far `}` from each of many
            // would take minutes.
            let Some(end) = after.find(['{', '}']) else {
                out.push_str(&rest[start..]);
                return Ok(out);
            };
            if after[end..].starts_with('{') {
                out.push('{');
                out.push_str(&after[..end]);
                rest = &after[end..];
                continue;
            }
            let name = &after[..end];
            let value = match name {
                "address" => Some(self.address.to_owned()),
                "mcp_servers" => Some(self.tools.mcp_servers.clone()),
                "skills" => Some(self.tools.skills.clone()),
                "home" => self.home.clone(),
                "data" => self.data.clone(),
                "token" => Some(self.token.ok_or("the thread has no token for model requests")?.to_owned()),
                "model" => Some(self.model.ok_or("no model is named for this thread or as the harness's default")?.to_owned()),
                "model_format" => Some(self.format.to_owned()),
                "model_provider" => Some(provider_for(self.format).to_owned()),
                "api_models" => Some(self.api_models.clone()),
                // Empty where the run has none (no thread of its own): the
                // harness then goes without the hub's tools, never without
                // its run.
                "tools_at" => Some(self.tools_at.clone().unwrap_or_default()),
                "tools_key" => Some(self.tools_key.clone().unwrap_or_default()),
                _ => match name.strip_prefix("models.") {
                    Some(key) => Some(self.models.get(key).cloned().ok_or_else(|| format!("the settings name no model called {key}"))?),
                    None => None,
                },
            };
            match value {
                Some(value) => {
                    out.push_str(&value);
                    rest = &after[end + 1..];
                }
                // Not one of ours: a brace of the harness's own format (JSON,
                // say), which may hold one of ours further in.
                None => {
                    out.push('{');
                    rest = after;
                }
            }
        }
        out.push_str(rest);
        Ok(out)
    }
}

/// The variables for one run of `harness` in `mode`: its settings' own,
/// then its home's, which tell it to keep everything in its folder inside
/// the node's.
pub fn env_for(
    settings: &Settings,
    harness: &HarnessSettings,
    token: Option<&str>,
    thread_model: Option<&str>,
    mode: RunAuth,
    paths: &Paths,
) -> Result<BTreeMap<String, String>, String> {
    env_with_models(settings, harness, token, thread_model, &[], mode, paths)
}

/// What a run's variables may hold beside its token and model, all of them
/// its thread's alone.
#[derive(Clone, Debug, Default)]
pub struct RunValues {
    /// `{api_models}`: the models of the API provider the run is on.
    pub api_models: Vec<String>,
    /// `{tools_at}` and `{tools_key}`: where the node's own tool server
    /// listens, and the key that names the thread to it, for a harness that
    /// reaches the hub's tools itself (Pi's extension) as well as through
    /// the tool server the node adds to every run.
    pub tools_at: Option<String>,
    pub tools_key: Option<String>,
}

/// [`env_for`], with the models of the API provider the run is on
/// (`{api_models}`).
pub fn env_with_models(
    settings: &Settings,
    harness: &HarnessSettings,
    token: Option<&str>,
    thread_model: Option<&str>,
    api_models: &[String],
    mode: RunAuth,
    paths: &Paths,
) -> Result<BTreeMap<String, String>, String> {
    env_with(settings, harness, token, thread_model, &RunValues { api_models: api_models.to_vec(), ..RunValues::default() }, mode, paths)
}

/// Why a run that reaches the gateway cannot start while the node knows no
/// gateway address: the node's loopback proxy's own words for it, which the
/// hub reads as its relay away for a moment and runs the turn again.
pub const NO_GATEWAY_ADDRESS: &str = "no hub gateway is set for this node: try again shortly";

/// [`env_for`], with the rest of what a run's variables may hold.
///
/// Antigravity's home variables (`GEMINI_HOME`) and Codex's `CODEX_HOME`
/// name the home of the run's mode ([`prepare_mode_home`]), never the
/// shared one: a run on its own account and one through the gateway each
/// read a `settings.json` (`config.toml`) of their own, which no turn of
/// the other mode ever writes. Codex's SQLite state stays in the shared
/// home (`CODEX_SQLITE_HOME`), as do Codex Security's other variables.
/// OpenCode's `OPENCODE_CONFIG` names its mode's `opencode.json` and its
/// `OPENCODE_CONFIG_DIR` its mode's config folder; its XDG folders stay the
/// shared home's, so its sessions, skills, state,
/// cache and sign-in are one for both modes. Muse's `XDG_CONFIG_HOME` names
/// its mode's, where its `muse/settings.json` is; its data, state and cache
/// stay the shared home's, one for both modes too. Where its home's own
/// variables name none, or any other folder, the run is refused
/// ([`muse_run_config_root`]); so is one through the gateway whose
/// `settings.json` does not name it ([`muse_names_gateway`]).
pub fn env_with(
    settings: &Settings,
    harness: &HarnessSettings,
    token: Option<&str>,
    thread_model: Option<&str>,
    run: &RunValues,
    mode: RunAuth,
    paths: &Paths,
) -> Result<BTreeMap<String, String>, String> {
    env_with_host(settings, harness, token, thread_model, run, mode, paths, |name| std::env::var(name).ok())
}

/// The provider base-URL variable a harness on its own account keeps from
/// the node's own environment, by harness: Claude Code's
/// `ANTHROPIC_BASE_URL`, Codex's `OPENAI_BASE_URL`. A local proxy or replay
/// (`launchctl setenv ANTHROPIC_BASE_URL http://127.0.0.1:8787`) then
/// reaches the run whatever the node's process boundary clears.
fn account_base_url_var(harness: &HarnessSettings) -> Option<&'static str> {
    match pill_proto::api::harness_id(&harness.harness).as_str() {
        "claude-code" => Some("ANTHROPIC_BASE_URL"),
        "codex" => Some("OPENAI_BASE_URL"),
        _ => None,
    }
}

/// A host's base URL, trimmed, when it is one: an absolute `http(s)` URL
/// with a host, no whitespace or control characters in it. Anything else
/// (empty, `file:`, `ftp:`, a bare word) is never passed on.
fn host_base_url(value: Option<&str>) -> Option<String> {
    let value = value?.trim();
    if value.is_empty() || value.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    let url = reqwest::Url::parse(value).ok()?;
    let web = matches!(url.scheme(), "http" | "https");
    (web && url.host_str().is_some_and(|host| !host.is_empty())).then(|| value.to_owned())
}

/// [`env_with`], the node's own environment read through `host_env`: a
/// test names it, never setting the process's.
#[allow(clippy::too_many_arguments)]
fn env_with_host(
    settings: &Settings,
    harness: &HarnessSettings,
    token: Option<&str>,
    thread_model: Option<&str>,
    run: &RunValues,
    mode: RunAuth,
    paths: &Paths,
    host_env: impl Fn(&str) -> Option<String>,
) -> Result<BTreeMap<String, String>, String> {
    // A run that reaches the gateway before the hub has said where it is
    // (just after a hub or node restart) would point its harness at an
    // empty address, and the harness, finding no gateway, says it is not
    // signed in. Refused instead, in the relay's own words, so the hub
    // runs it again once the address is here, never fails it for good.
    if reaches_gateway(harness, mode) && settings.address.as_deref().map(str::trim).unwrap_or_default().is_empty() {
        return Err(NO_GATEWAY_ADDRESS.to_owned());
    }
    let api_models = run.api_models.as_slice();
    let model = model_for(harness, thread_model);
    let tools = Tools::of(settings);
    let home = paths.harness_home(&harness.harness)?;
    let fill = Fill {
        address: settings.address.as_deref().unwrap_or_default(),
        api_models: api_models_line(api_models, model.as_deref()),
        tools_at: run.tools_at.clone(),
        tools_key: run.tools_key.clone(),
        token,
        model: model.as_deref(),
        format: format_of(settings, model.as_deref()),
        models: &harness.models,
        tools: &tools,
        home: Some(home.to_string_lossy().into_owned()),
        data: Some(paths.data.to_string_lossy().into_owned()),
    };
    let mut env = BTreeMap::new();
    if settings.mcp_servers.iter().any(|server| server.on) {
        env.insert("PILL_MCP_SERVERS".to_owned(), tools.mcp_servers.clone());
    }
    // On its own account it runs straight against its provider: nothing
    // points it at the gateway, and it holds no token of the gateway's. The
    // variables it drops are never filled in, so one that would hold the
    // gateway's token does not stop a run that has none.
    let own = own_account(harness, mode);
    let dropped = |name: &str| own.is_some_and(|own| own.drop_env.iter().any(|gone| gone == name));
    for (name, template) in harness.env.iter().filter(|(name, _)| !dropped(name.as_str())) {
        env.insert(name.clone(), fill.fill(template)?);
    }
    if let Some(own) = own {
        for name in &own.drop_env {
            env.remove(name);
        }
        for (name, template) in &own.env {
            env.insert(name.clone(), fill.fill(template)?);
        }
    }
    // On its own account, a provider base URL the node was started with
    // (a local proxy or replay) is kept, said outright rather than left to
    // the process's inheritance. Only the address: never a token
    // (`ANTHROPIC_AUTH_TOKEN`) nor anything of the gateway's. Through the
    // gateway, the gateway's address always wins.
    if mode == RunAuth::Account
        && let Some(name) = account_base_url_var(harness)
        && !env.contains_key(name)
        && let Some(url) = host_base_url(host_env(name).as_deref())
    {
        env.insert(name.to_owned(), url);
    }
    // Antigravity on a lease of the hub's, on its own account: its Cloud
    // Code calls go through the node's loopback proxy, which sends them on
    // with the newest token of the lease ([`crate::antigravity_ccpa_proxy`]).
    // Never through the gateway, never on a sign-in it renews itself, and
    // never over an address its settings give it.
    if mode == RunAuth::Account
        && pill_proto::api::harness_id(&harness.harness) == "antigravity"
        && !env.contains_key(crate::antigravity_ccpa_proxy::BASE_URL_ENV)
        && crate::grants::holds_leased_grant(paths, &harness.harness)
        && let Some(url) = crate::antigravity_ccpa_proxy::base_url(paths)
    {
        env.insert(crate::antigravity_ccpa_proxy::BASE_URL_ENV.to_owned(), url);
    }
    if let Some(spec) = &harness.home {
        // Its home's variables name the mode's home where it has one:
        // Antigravity's every one (`GEMINI_HOME`); Codex's `CODEX_HOME`
        // alone, its others (Codex Security's workbench state) staying in
        // the shared home; OpenCode's none (its `OPENCODE_CONFIG` and
        // `OPENCODE_CONFIG_DIR` are set below), its XDG folders staying the shared home's;
        // Muse's `XDG_CONFIG_HOME` alone, its data, state and cache staying there.
        let kind = mode_home_kind(harness);
        let in_mode = match kind {
            Some(_) => Fill { home: Some(mode_home(paths, &harness.harness, mode)?.to_string_lossy().into_owned()), ..fill.clone() },
            None => fill.clone(),
        };
        for (name, template) in &spec.env {
            let mode_named = match kind {
                Some(ModeHomeKind::Antigravity) => true,
                Some(ModeHomeKind::Codex) => name == CODEX_HOME_VAR,
                Some(ModeHomeKind::Muse) => name == XDG_CONFIG_HOME_VAR,
                Some(ModeHomeKind::OpenCode) | None => false,
            };
            let by = if mode_named { &in_mode } else { &fill };
            env.insert(name.clone(), by.fill(template)?);
        }
        // Codex keeps its SQLite databases (and their `-wal`/`-shm`) in the
        // shared home whichever mode runs, never split across mode homes,
        // unless its settings name a place of their own for them.
        if kind == Some(ModeHomeKind::Codex) {
            env.entry(CODEX_SQLITE_HOME_VAR.to_owned()).or_insert_with(|| home.to_string_lossy().into_owned());
        }
        // OpenCode reads its mode's own settings file, where its settings
        // name it in its home: never a shared one the other mode writes. One
        // they name anywhere else stops the run: no mode's file would be
        // there, and OpenCode would run on no settings at all, on whatever
        // provider it picks.
        if kind == Some(ModeHomeKind::OpenCode) {
            let elsewhere = harness.env.get(OPENCODE_CONFIG_VAR).into_iter().chain(own.and_then(|own| own.env.get(OPENCODE_CONFIG_VAR)));
            let config = opencode_written_config(harness, mode)?;
            if let Some(named) = elsewhere.map(|named| named.trim()).find(|named| *named != config) {
                return Err(format!("{}: {OPENCODE_CONFIG_VAR} is `{named}` in its variables and `{config}` in its home: name it in its home's alone", harness.harness));
            }
            env.insert(OPENCODE_CONFIG_VAR.to_owned(), opencode_mode_config(paths, &harness.harness, mode, config)?.to_string_lossy().into_owned());
            // Said whatever its settings or the node's own environment name.
            env.insert(OPENCODE_CONFIG_DIR_VAR.to_owned(), opencode_config_dir(paths, &harness.harness, mode)?.to_string_lossy().into_owned());
        }
        // On macOS the person's Keychain is found through their own HOME.
        if spec.replace_home && !cfg!(target_os = "macos") {
            env.insert("HOME".to_owned(), home.to_string_lossy().into_owned());
        }
    }
    // Muse reads its settings and its sign-in where its home's variables say,
    // or else in the person's own `~/.config/muse`: on their account, not the
    // one the hub granted, or sending Meta the gateway's token. One its other
    // variables name, or any folder but the mode's own, is no better: the
    // mode's `settings.json`, which names the gateway, is not there, nor is
    // the granted sign-in.
    if mode_home_kind(harness) == Some(ModeHomeKind::Muse) {
        let named = harness.home.as_ref().and_then(|spec| spec.env.get(XDG_CONFIG_HOME_VAR));
        if named.is_none() {
            env.remove(XDG_CONFIG_HOME_VAR);
        }
        let root = mode_home(paths, &harness.harness, mode)?;
        muse_run_config_root(&env, named.map_or("", String::as_str), &root)?;
        if mode == RunAuth::Api {
            muse_names_gateway(harness, &file_fill(settings, harness, &tools, &root, paths), ANY_CASE, cfg!(windows))?;
        }
    }
    // Whether a harness with a native Code Mode runs it: the member's word
    // on the harness (on by default), said to its driver alone
    // ([`zeron_harness::CODE_MODE_ENV`], never its process), which turns it
    // on or off for the run and never on for a bare one. A harness without
    // one is told nothing.
    if let Some(mark) = code_mode_mark(harness) {
        env.insert(zeron_harness::CODE_MODE_ENV.to_owned(), mark.to_owned());
    }
    Ok(env)
}

/// What [`zeron_harness::CODE_MODE_ENV`] says for `harness`: `1` where its
/// Code Mode is on ([`HarnessSettings::effective_code_mode`]), `0` where it
/// is off, nothing for a harness that has none.
fn code_mode_mark(harness: &HarnessSettings) -> Option<&'static str> {
    pill_proto::wire::supports_code_mode(&harness.harness).then(|| if harness.effective_code_mode() { "1" } else { "0" })
}

/// What changes of `harness`'s settings for a run of it in `mode`: its
/// account's settings on its own account, nothing through the gateway.
fn own_account(harness: &HarnessSettings, mode: RunAuth) -> Option<&pill_proto::wire::AccountSettings> {
    harness.account.as_ref().filter(|_| mode == RunAuth::Account)
}

/// Whether a run of `harness` in `mode` sends its model requests through
/// the gateway, which counts them: its variables or files, as they are
/// written for that mode, name the gateway's address or the thread's
/// token. Muse's do so in the `settings.json` of its gateway runs, which a
/// run is refused without ([`muse_names_gateway`]). On its own account, or
/// with settings that never point it at the gateway, a harness goes straight
/// to its provider and nothing counts its requests but what the node reads
/// of them.
pub fn reaches_gateway(harness: &HarnessSettings, mode: RunAuth) -> bool {
    gateway_named(harness, own_account(harness, mode))
}

/// Whether `harness`, off its own account (on an API provider, or on
/// pill-router through the gateway), sends its model requests through the
/// gateway: its variables or files name the gateway's address or the
/// thread's token (Muse Code's do in its `settings.json`). One whose
/// settings never do runs on a sign-in of its own wherever it runs.
pub fn names_gateway(harness: &HarnessSettings) -> bool {
    gateway_named(harness, None)
}

/// [`reaches_gateway`], `own` being its account's settings where it runs
/// on its account.
fn gateway_named(harness: &HarnessSettings, own: Option<&pill_proto::wire::AccountSettings>) -> bool {
    let dropped = |name: &str| own.is_some_and(|own| own.drop_env.iter().any(|gone| gone == name));
    let names_it = |template: &str| !template.starts_with(VERBATIM) && (template.contains("{address}") || template.contains("{token}"));
    harness.env.iter().any(|(name, template)| !dropped(name) && names_it(template))
        || own.is_some_and(|own| own.env.values().any(|template| names_it(template)))
        || files_in(harness, own).iter().any(|file| names_it(&file.body))
}

/// The files written for a run of `harness` in `mode`: its own, with those
/// of its account settings (on its own account) in place of the ones of
/// the same path, and beside them.
fn files_of(harness: &HarnessSettings, mode: RunAuth) -> Vec<&SettingsFile> {
    files_in(harness, own_account(harness, mode))
}

/// Whether a file of `harness`'s is written for one mode alone: its
/// account's settings name its path (the account's own body of it, or one
/// the gateway's runs alone have). Antigravity's and Muse's `settings.json`
/// and Codex's `config.toml` always are, named by its account's settings or not
/// (B126 M4): their runs read them from their mode's home alone, which
/// would otherwise have none. So is the file OpenCode reads its settings
/// from, `opencode.json` or the one its home names ([`opencode_config`],
/// P1-4).
fn mode_file(harness: &HarnessSettings, file: &SettingsFile) -> bool {
    let always = match mode_home_kind(harness) {
        Some(ModeHomeKind::Antigravity) => Some(format!("{{home}}/{ANTIGRAVITY_ACP}/settings.json")),
        Some(ModeHomeKind::Codex) => Some(format!("{{home}}/{CODEX_CONFIG}")),
        Some(ModeHomeKind::OpenCode) => Some(opencode_config_of(harness).to_owned()),
        Some(ModeHomeKind::Muse) => Some(format!("{{home}}/{MUSE_CONFIG_DIR}/{MUSE_SETTINGS}")),
        None => None,
    };
    // One at OpenCode's shipped place too where its settings name another: a
    // shared one there is taken away as soon as it is written.
    let retired = mode_home_kind(harness) == Some(ModeHomeKind::OpenCode) && file.path.trim() == OPENCODE_CONFIG;
    retired || harness.account.as_ref().is_some_and(|own| own.files.iter().any(|o| o.path == file.path)) || always.is_some_and(|always| file.path.trim() == always)
}

/// The paths (as the settings name them) of `harness`'s files that are
/// written in its mode homes alone ([`mode_file`]), in either mode: never
/// in its shared home, so nothing else ([`harness_tools::apply`]) writes
/// there under that path either. None for a harness with no mode homes.
fn mode_file_paths(harness: &HarnessSettings) -> Vec<String> {
    if !has_mode_homes(harness) {
        return Vec::new();
    }
    let own = harness.account.iter().flat_map(|own| own.files.iter());
    harness.files.iter().chain(own).filter(|file| mode_file(harness, file)).map(|file| file.path.clone()).collect()
}

/// `harness`'s files that are the same in either mode: written in its
/// shared home whenever settings arrive and before every run.
fn shared_files(harness: &HarnessSettings) -> Vec<&SettingsFile> {
    harness.files.iter().filter(|file| !mode_file(harness, file)).collect()
}

/// `harness`'s files with those of `own` (its account's settings) in place
/// of the ones at the same paths.
fn files_in<'a>(harness: &'a HarnessSettings, own: Option<&'a pill_proto::wire::AccountSettings>) -> Vec<&'a SettingsFile> {
    let Some(own) = own else { return harness.files.iter().collect() };
    let mut files: Vec<&SettingsFile> = harness.files.iter().filter(|file| !own.files.iter().any(|o| o.path == file.path)).collect();
    files.extend(own.files.iter());
    files
}

/// The variables that tell a harness its home is its folder inside the
/// node's: its settings' `home`, filled in, and `HOME` where the settings
/// ask for it and this is not macOS. A variable that needs a thread's token
/// or model is a run's alone, and left out.
pub fn home_env(table: &HarnessSettings, paths: &Paths) -> Result<BTreeMap<String, String>, String> {
    let Some(spec) = &table.home else { return Ok(BTreeMap::new()) };
    let folder = paths.harness_home(&table.harness)?;
    let (tools, models) = (Tools { mcp_servers: String::new(), skills: String::new() }, BTreeMap::new());
    let fill = Fill {
        address: "",
        api_models: String::new(),
        tools_at: None,
        tools_key: None,
        token: None,
        model: None,
        format: "messages",
        models: &models,
        tools: &tools,
        home: Some(folder.to_string_lossy().into_owned()),
        data: Some(paths.data.to_string_lossy().into_owned()),
    };
    let mut env = BTreeMap::new();
    for (name, template) in &spec.env {
        if let Ok(value) = fill.fill(template) {
            env.insert(name.clone(), value);
        }
    }
    if spec.replace_home && !cfg!(target_os = "macos") {
        env.insert("HOME".to_owned(), folder.to_string_lossy().into_owned());
    }
    // OpenCode outside a run (a sign-in, its sessions read) reads its
    // account's settings file ([`write_account_files`]): there is no shared
    // one.
    if mode_home_kind(table) == Some(ModeHomeKind::OpenCode) {
        let config = opencode_written_config(table, RunAuth::Account)?;
        env.insert(OPENCODE_CONFIG_VAR.to_owned(), opencode_mode_config(paths, &table.harness, RunAuth::Account, config)?.to_string_lossy().into_owned());
        env.insert(OPENCODE_CONFIG_DIR_VAR.to_owned(), opencode_config_dir(paths, &table.harness, RunAuth::Account)?.to_string_lossy().into_owned());
    }
    Ok(env)
}

/// Where Antigravity reads its settings and its sign-in, in a home.
const ANTIGRAVITY_ACP: &str = ".gemini/antigravity-acp";
/// agy's own skills folder, in a home: it gives it as its commands'
/// default working folder, ahead of the run's (its workspaces are listed in
/// name order, and `{data}/homes/…` comes before `{data}/threads/…`), and a
/// command run there fails where it is missing. Every Antigravity thread of
/// the node shares it, and agy loads it as a skills folder of its own, so
/// it is made read-only (0500, [`dir_with_mode`]): a command that names no
/// working folder still runs there, but what it would write there fails
/// loudly, and the agent runs it again in the thread's folder. agy only
/// reads it; the node's skills go to `config/skills` (`tools.skills`).
const ANTIGRAVITY_CLI_SKILLS: &str = ".gemini/antigravity-cli/skills";

/// Where google's CLI keeps its sessions, in a home: its conversations and
/// their brains. A gateway turn gives the CLI its home by `--gemini-dir`
/// (the run's `GEMINI_HOME`), whose `antigravity-cli` is the shared home's
/// ([`ANTIGRAVITY_SHARED`]): made there first (0700), beside the read-only
/// [`ANTIGRAVITY_CLI_SKILLS`], so the CLI writes its sessions in the
/// node's folder alone, every mode's in one place.
const ANTIGRAVITY_CLI_SESSIONS: [&str; 2] = [".gemini/antigravity-cli/conversations", ".gemini/antigravity-cli/brain"];

/// A bare system job's Antigravity home (`job_home`, in the job's own
/// folder, never its working folder): `.gemini/antigravity-acp/settings.json`
/// as a run in the job's `mode` has it (the gateway's, or its own
/// account's), and on its own account the sign-in it holds
/// (`acp_token.json`), copied (0600). Nothing shared is written for it. Nothing else: no `config/mcp_config.json`,
/// no skills (`config/skills`, `antigravity-cli/skills`), no conversations
/// or brain of the shared home. `antigravity-cli/skills` is made empty and
/// read-only, as agy's commands run there by default and fail where it is
/// missing.
/// Whatever the agent keeps while it runs goes with the job's folder. The
/// variables that point it there are [`bare_antigravity_env`]'s.
pub fn bare_antigravity_home(harness: &HarnessSettings, mode: RunAuth, paths: &Paths, job_home: &std::path::Path) -> Result<(), String> {
    use pill_platform::storage::{OsStorage, PrivateStorage};
    let dir = job_home.join(ANTIGRAVITY_ACP);
    private_dir(job_home)?;
    private_dir(&job_home.join(".gemini"))?;
    private_dir(&dir)?;
    dir_with_mode(&job_home.join(ANTIGRAVITY_CLI_SKILLS), 0o500)?;
    for sessions in ANTIGRAVITY_CLI_SESSIONS {
        private_dir(&job_home.join(sessions))?;
    }
    let write = |path: &std::path::Path, body: &[u8]| -> Result<(), String> {
        use std::io::Write;
        // Made anew (a retried run writes it again), never written through
        // anything that was there.
        match std::fs::remove_file(path) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(format!("{}: {err}", path.display())),
        }
        let mut file = OsStorage.create_file_private(path).map_err(|err| format!("{}: {err}", path.display()))?;
        file.write_all(body).map_err(|err| format!("{}: {err}", path.display()))
    };
    let wanted = format!("{{home}}/{ANTIGRAVITY_ACP}/settings.json");
    if let Some(file) = files_of(harness, mode).into_iter().find(|file| file.path.trim() == wanted) {
        // No thread's token or model goes in a file: as `write_harness`.
        let (tools, models) = (Tools { mcp_servers: String::new(), skills: String::new() }, BTreeMap::new());
        let fill = Fill {
            address: "",
            api_models: String::new(),
            tools_at: None,
            tools_key: None,
            token: None,
            model: None,
            format: "messages",
            models: &models,
            tools: &tools,
            home: Some(job_home.to_string_lossy().into_owned()),
            data: Some(paths.data.to_string_lossy().into_owned()),
        };
        let body = fill.fill(&file.body).map_err(|why| format!("{}: {why}", file.path))?;
        write(&dir.join("settings.json"), body.as_bytes())?;
    }
    if own_account(harness, mode).is_some() {
        let held = paths.harness_home(&harness.harness)?.join(ANTIGRAVITY_ACP).join("acp_token.json");
        match std::fs::read(&held) {
            Ok(token) => write(&dir.join("acp_token.json"), &token)?,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(format!("{}: {err}", held.display())),
        }
    }
    Ok(())
}

/// The variables that point a bare job's Antigravity at its own home
/// ([`bare_antigravity_home`]): `HOME` (where it reads `~/.gemini/config`)
/// and `GEMINI_HOME` both there, its file storage, no update, no tracking.
pub fn bare_antigravity_env(job_home: &std::path::Path) -> BTreeMap<String, String> {
    let home = job_home.to_string_lossy().into_owned();
    BTreeMap::from([
        ("HOME".to_owned(), home.clone()),
        ("GEMINI_HOME".to_owned(), format!("{home}/.gemini")),
        ("AGY_ACP_FORCE_FILE_STORAGE".to_owned(), "1".to_owned()),
        ("AGY_CLI_DISABLE_AUTO_UPDATE".to_owned(), "true".to_owned()),
        ("DO_NOT_TRACK".to_owned(), "1".to_owned()),
    ])
}

/// The folder in a harness's home its homes of each mode are in
/// ([`prepare_mode_home`]).
pub(crate) const MODE_HOMES: &str = ".modes";

/// What a mode's home links in Antigravity's shared home, beside its own
/// `antigravity-acp`: the node's MCP servers and skills (`config`) and agy's
/// own skills folder, kept in one place for every mode.
const ANTIGRAVITY_SHARED: [&str; 2] = ["config", "antigravity-cli"];

/// What every mode's `antigravity-acp` links in the shared one, made there
/// first so agy never makes them in a mode's home: the sessions, so a
/// thread that moves from one mode to the other keeps its session.
const ANTIGRAVITY_SESSIONS: [&str; 2] = ["conversations", "brain"];

/// The sign-in Antigravity reads on its own account, in `antigravity-acp`:
/// written by the hub's grants in the shared home alone.
const ANTIGRAVITY_TOKEN: &str = "acp_token.json";

/// The harnesses whose runs each read their settings from a home of their
/// mode's ([`prepare_mode_home`]), and how that home is laid out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ModeHomeKind {
    /// Antigravity, which reads its `settings.json` again every time it
    /// uses it, from `GEMINI_HOME` alone.
    Antigravity,
    /// Codex and Codex Security, which read `config.toml` (and `auth.json`)
    /// from `CODEX_HOME` as their process starts: a run of one mode
    /// starting while the other's rewrote a shared one would read the
    /// other's provider.
    Codex,
    /// OpenCode, which reads `opencode.json` from `OPENCODE_CONFIG` as its
    /// process starts: a turn on its account and one through the gateway
    /// at once would otherwise write one shared file under each other
    /// (P1-4). Its mode home holds that file and its config folder
    /// ([`opencode_config_dir`]); its XDG folders (its sessions, skills,
    /// state, cache and sign-in) stay the shared home's.
    OpenCode,
    /// Muse Code, which reads `muse/settings.json`, and its sign-in beside
    /// it, from `XDG_CONFIG_HOME` as its process starts: that one names the
    /// gateway (`endpoint_transport`) for the gateway's runs alone, so a run
    /// on its account starting while the other's rewrote a shared one would
    /// go through the gateway (B126-FU2). Its other XDG folders (its
    /// sessions, state and cache) stay the shared home's.
    Muse,
}

/// Which mode homes `harness` has, if any.
fn mode_home_kind(harness: &HarnessSettings) -> Option<ModeHomeKind> {
    mode_home_kind_of(&harness.harness)
}

/// [`mode_home_kind`], by the harness's name.
fn mode_home_kind_of(harness: &str) -> Option<ModeHomeKind> {
    let id = pill_proto::api::harness_id(harness);
    if id == "antigravity" {
        Some(ModeHomeKind::Antigravity)
    } else if id == "codex" || pill_proto::api::is_codex_security(harness) {
        Some(ModeHomeKind::Codex)
    } else if id == "opencode" {
        Some(ModeHomeKind::OpenCode)
    } else if id == "muse" {
        Some(ModeHomeKind::Muse)
    } else {
        None
    }
}

/// Whether runs of `harness` each read their settings from a home of their
/// mode's ([`prepare_mode_home`]): Antigravity, Codex, OpenCode and Muse
/// ([`ModeHomeKind`]).
fn has_mode_homes(harness: &HarnessSettings) -> bool {
    mode_home_kind(harness).is_some()
}

/// The variable that names Codex's home: its mode's ([`mode_home`]).
const CODEX_HOME_VAR: &str = "CODEX_HOME";
/// The variable that names where Codex keeps its SQLite databases: the
/// shared home, whichever mode runs ([`env_with`]).
const CODEX_SQLITE_HOME_VAR: &str = "CODEX_SQLITE_HOME";
/// Codex's settings, in its home: one of each mode's own.
const CODEX_CONFIG: &str = "config.toml";
/// Codex's sign-in and the lock it takes to write it, in its home: linked
/// from its account's mode home alone.
const CODEX_SIGN_IN: [&str; 2] = ["auth.json", "auth.lock"];
/// The variable that names the file OpenCode reads its settings from: its
/// mode's ([`opencode_mode_config`]).
///
/// OpenCode reads `OPENCODE_CONFIG` as the path of a whole config file of
/// its own, merged over its global config (`$XDG_CONFIG_HOME/opencode/`
/// `opencode.json`, then `opencode.jsonc`, as 2.6.7 reads it; its
/// `config.json` is one of OpenCode 1's) and under a project's config and
/// `OPENCODE_CONFIG_CONTENT`. A file it names that is missing reads as
/// empty. A shared one in the global folder would be merged under either
/// mode's (the gateway's providers under a run on its account): the node
/// never writes one, none left there is read
/// ([`retire_shared_opencode_config`]), and each mode has a global folder of
/// its own ([`OPENCODE_CONFIG_DIR_VAR`]).
const OPENCODE_CONFIG_VAR: &str = "OPENCODE_CONFIG";
/// The variable that names OpenCode's global config folder, in place of
/// `$XDG_CONFIG_HOME/opencode` (2.3.1 and 2.6.7): its mode's
/// ([`opencode_config_dir`]).
const OPENCODE_CONFIG_DIR_VAR: &str = "OPENCODE_CONFIG_DIR";
/// OpenCode's global config folder, in a mode's home.
const OPENCODE_CONFIG_DIR: &str = ".opencode-config";
/// The file in it that is the node's own ([`write_mode_home`]).
const OPENCODE_GLOBAL_CONFIG: &str = "opencode.json";
/// The other config OpenCode reads in it: the shared home's, or none
/// ([`link_opencode_config_dir`]).
const OPENCODE_GLOBAL_JSONC: &str = "opencode.jsonc";
/// OpenCode's global config folder, in its shared home.
const OPENCODE_SHARED_CONFIG_DIR: &str = "xdg/config/opencode";
/// OpenCode's settings, in a home: one of each mode's own.
const OPENCODE_MODE_CONFIG: &str = "xdg/config/opencode/opencode.json";
/// The other file of OpenCode's global config, beside `opencode.json`, in a
/// home. The node never wrote one: it is OpenCode's own, or someone's.
const OPENCODE_SHARED_JSONC: &str = "xdg/config/opencode/opencode.jsonc";
/// The variable that names where Muse reads its configuration: its mode's
/// ([`env_with`]).
const XDG_CONFIG_HOME_VAR: &str = "XDG_CONFIG_HOME";

/// The config root `env` (a Muse home's variables) gives Muse: its
/// `XDG_CONFIG_HOME`. An error where it names none, or one that is no
/// absolute path, which the XDG rules say to pass over: Muse would read, and
/// keep its sign-in in, a folder that is not its home's, the person's own
/// `~/.config/muse` where its `HOME` is theirs. Only a table of the
/// operator's own can leave it out; the one pill ships names it.
pub(crate) fn muse_config_root(env: &BTreeMap<String, String>) -> Result<PathBuf, String> {
    env.get(XDG_CONFIG_HOME_VAR)
        .map(PathBuf::from)
        .filter(|root| root.is_absolute())
        .ok_or_else(|| format!("Muse was not run: its settings name no absolute {XDG_CONFIG_HOME_VAR} for its home"))
}

/// That a run's `env` gives Muse the config root of its own mode's home
/// `root`, where its `settings.json` and its account's sign-in are
/// ([`link_muse_mode_home`]): an error where it gives none
/// ([`muse_config_root`]) or any other, which its settings name as `named`.
/// There a gateway run would find no gateway named and send Meta the
/// gateway's token, and one on its account would find no sign-in, or one the
/// hub never granted.
fn muse_run_config_root(env: &BTreeMap<String, String>, named: &str, root: &std::path::Path) -> Result<(), String> {
    // Put together as the settings' `{home}/xdg/config` is filled in, so the
    // two are the same path on Windows too.
    let own = PathBuf::from(format!("{}/{XDG_CONFIG}", root.to_string_lossy()));
    if muse_config_root(env)? == own {
        return Ok(());
    }
    Err(format!("Muse was not run: its settings name `{named}` as {XDG_CONFIG_HOME_VAR} for its home, where its settings file and sign-in are not: name it `{{home}}/{XDG_CONFIG}`"))
}

/// That the `settings.json` written for `harness`'s (Muse's) gateway runs,
/// filled in with `fill`, names the gateway as its models' address
/// (`endpoint_transport.base_url`, the gateway's `/v1`): an error where its
/// settings have no such file, or one that names none or another. Muse would
/// send its requests, and the gateway's token with them, to Meta or there.
///
/// An isolated VM's turn is checked here too, on the host ([`env_with`], from
/// `node.rs`), before the guest makes its own, looser check of the address it
/// is given (`vm/guest.rs`).
///
/// The gateway's address is the one this run is given, which may be the
/// node's loopback proxy or a sandbox's tunnel in place of the hub's
/// ([`crate::node::Shared::settings`]). So a table of the operator's own that
/// spells out the hub's address, not `{address}`, is refused wherever another
/// stands in for it. That is meant: its requests would go round the proxy or
/// tunnel the run is to use.
///
/// Read from the settings, as [`write_mode_home`] writes them
/// ([`muse_settings_files`], which `any_case` and `ends_dropped` are for),
/// never from the mode's home: one an earlier table wrote there may be left.
/// Where more than one may be the file Muse reads, each must name it.
fn muse_names_gateway(harness: &HarnessSettings, fill: &Fill<'_>, any_case: bool, ends_dropped: bool) -> Result<(), String> {
    let path = format!("{{home}}/{MUSE_CONFIG_DIR}/{MUSE_SETTINGS}");
    let refused = |what: &str| format!("Muse was not run: {what}, so Pill's gateway would not get its requests: give {path} an `endpoint_transport` whose `base_url` is `{{address}}/v1`");
    let gateway = fill.address.trim().trim_end_matches('/');
    let files = muse_settings_files(harness, any_case, ends_dropped);
    if files.is_empty() {
        return Err(refused("its settings have no settings.json for its runs through the gateway"));
    }
    for file in files {
        let body = fill.fill(&file.body).map_err(|why| format!("{}: {why}", file.path))?;
        let doc: Value = serde_json::from_str(&body).map_err(|err| refused(&format!("its settings.json is not JSON ({err})")))?;
        let named = doc["endpoint_transport"]["base_url"].as_str().map(|at| at.trim().trim_end_matches('/')).filter(|at| !at.is_empty());
        let named = named.ok_or_else(|| refused("its settings.json names no address for its models"))?;
        if gateway.is_empty() || named.strip_suffix("/v1").is_none_or(|base| base.trim_end_matches('/') != gateway) {
            return Err(refused("its settings.json names an address for its models that is not the gateway's"));
        }
    }
    Ok(())
}

/// The files of `harness`'s (Muse's) settings that its gateway runs may read
/// as their `settings.json`: of those [`write_mode_home`] writes in the
/// mode's home, in its order, the last of that very name and each one after
/// it that may land at the same path. Never one written in the shared home
/// alone, whatever its name.
///
/// One in other letters may land there where a disk takes a name in any
/// (`any_case`: [`ANY_CASE`]), and one with dots or spaces after it where
/// they are dropped from a name's end (`ends_dropped`: on Windows). May, as
/// the disk is not asked: a Mac's may tell letters apart, and Windows keeps
/// the dots, though not the letters, of a path long enough to be given to it
/// verbatim (`pill_platform`'s `long_path`). So which of them is read is not
/// known here, and all are given. One before the last of that very name is
/// never read: it is written over, or is another file. With none of that very
/// name, none is given, whatever else may land there: where the disk keeps
/// them apart, Muse would read a `settings.json` an earlier table left, or
/// with none may go to its own default address, with the gateway's token.
///
/// Only the name can differ: a mode's file in any other folder, or whose name
/// has letters past ASCII (`ſettings.json` is `settings.json` to a Mac), is
/// refused as its home is made ([`muse_mode_file`]). One that names the
/// file's own stream on Windows (`settings.json::$DATA`) is not looked for:
/// its body is written beside it first ([`crate::grants::write_private`]),
/// under a name Windows refuses (`.settings.json::$DATA.…`), which stops the run.
/// Nor is one that names the file by its short (8.3) name on Windows
/// (`SETTIN~1.JSO`), which may be the same file: which short name a file has,
/// if any, only the disk knows. Only a table an operator wrote so has one.
fn muse_settings_files(harness: &HarnessSettings, any_case: bool, ends_dropped: bool) -> Vec<&SettingsFile> {
    let mut found = Vec::new();
    for file in files_of(harness, RunAuth::Api).into_iter().filter(|file| mode_file(harness, file)) {
        let Some(name) = muse_mode_file(&file.path, ends_dropped) else { continue };
        if name == MUSE_SETTINGS {
            found = vec![file];
        } else if !found.is_empty() && as_known(name_opened(name, ends_dropped).to_owned(), [MUSE_SETTINGS], any_case) == MUSE_SETTINGS {
            found.push(file);
        }
    }
    found
}

/// Where Muse's `XDG_CONFIG_HOME` is, in a home: a folder of each mode's own.
const XDG_CONFIG: &str = "xdg/config";
/// Muse's folder in it, in a home: likewise.
const MUSE_CONFIG_DIR: &str = "xdg/config/muse";
/// Muse's settings, in that folder: one of each mode's own.
const MUSE_SETTINGS: &str = "settings.json";
/// Its skills there, made in the shared home first, so every mode's link
/// leads somewhere from its first run.
const MUSE_SKILLS: &str = "skills";
/// Muse's sign-in and the lock it takes to write it, there: linked from its
/// account's mode home alone. The lock's name starts with `.`, so it is
/// looked for before what is being written (`.*`) is passed over.
const MUSE_SIGN_IN: [&str; 2] = ["auth.json", ".auth.json.lock"];
/// Codex's scratch folder for each process (`tmp/arg0`): each mode home
/// keeps its own.
const CODEX_TMP: &str = "tmp";
/// Codex's folder of the pictures it makes: each home keeps its own, a real folder.
/// The engine takes a run's from there alone, and through no link, which its agent
/// may have put there (`zeron_engine`'s `import_own_generated_image`).
pub(crate) const CODEX_PICTURES: &str = "generated_images";
/// What Codex keeps in its shared home that every mode home links: made
/// there first, so the links lead somewhere from a mode's first run. A
/// folder Codex made in each mode home at once (both modes' first runs
/// before either was moved into the shared home) would be kept apart for
/// good. Its sessions (live and archived) and skills; the per-thread writer
/// locks Codex coordinates a session's writers by (seen on `codex-cli
/// 0.178.0`), which kept apart would never coordinate; and the folders its
/// first run makes (approved command `rules`, `shell_snapshots`, `log`).
const CODEX_SHARED: [&str; 7] = ["sessions", "archived_sessions", "skills", "thread-writer-locks", "rules", "shell_snapshots", "log"];
/// What Codex Security alone keeps in its shared home besides: `out`, where
/// a scan whose thread's own output folder is inside the scanned folder
/// writes its runs (`CODEX_HOME/out/<thread>`), and where the node reads
/// them ([`crate::codex_security_scan::turn_ended`]). Made in a mode home
/// instead, a scan's run would never be told to the hub (B126-FU P2-1).
const CODEX_SECURITY_SHARED: [&str; 1] = ["out"];

/// Whether `name`, in a Codex home, is one of its SQLite databases or their
/// journals: kept in the shared home alone (`CODEX_SQLITE_HOME`), never
/// linked from a mode home (SQLite would put its `-wal`/`-shm` beside each
/// link, apart from the database) and never moved there from one.
fn codex_sqlite(name: &str) -> bool {
    [".sqlite", ".sqlite-wal", ".sqlite-shm", ".sqlite-journal"].iter().any(|end| name.ends_with(end))
}

/// Where the home of `harness`'s runs in `mode` is: `<home>/.modes/<mode>`.
pub fn mode_home(paths: &Paths, harness: &str, mode: RunAuth) -> Result<PathBuf, String> {
    Ok(paths.harness_home(harness)?.join(MODE_HOMES).join(mode.as_str()))
}

/// The file OpenCode reads its settings from, as its settings name it: what
/// its home's `OPENCODE_CONFIG` says, else [`OPENCODE_CONFIG`]. An error
/// where that is no plain path in its home (`{home}/…`, each part of it named
/// once: no `//`, `.`, `..`, `\` or `/` at its end): each mode's home has one of
/// its own there, and nowhere else, and it is told from its other files by
/// how it is written. Nor may it be the `opencode.json` or `opencode.jsonc` of
/// a mode's global config folder, in whatever letters: those are the node's. It
/// writes its own over the first for the gateway's runs and takes it away for
/// the account's ([`write_mode_home`]), and puts the second aside, or links it
/// to the shared home's, before each ([`link_opencode_config_dir`]): a run
/// starting meanwhile would find no settings there.
fn opencode_config(home: Option<&pill_proto::wire::HarnessHome>) -> Result<&str, String> {
    let Some(named) = home.and_then(|home| home.env.get(OPENCODE_CONFIG_VAR)).map(|named| named.trim()) else { return Ok(OPENCODE_CONFIG) };
    let plain = named.strip_prefix("{home}/").is_some_and(|rest| {
        !rest.contains(['{', '}', '\\'])
            && rest.split('/').all(|part| !matches!(part, "" | "." | ".."))
            && std::path::Path::new(rest).components().all(|part| matches!(part, std::path::Component::Normal(_)))
    });
    if !plain {
        return Err(format!("{OPENCODE_CONFIG_VAR} is `{named}`: OpenCode's settings are read only from a file in its home ({{home}}/…)"));
    }
    if [OPENCODE_GLOBAL_CONFIG, OPENCODE_GLOBAL_JSONC].iter().any(|own| named.eq_ignore_ascii_case(&format!("{{home}}/{OPENCODE_CONFIG_DIR}/{own}"))) {
        return Err(format!("{OPENCODE_CONFIG_VAR} is `{named}`: Pill manages that file itself, in place of any other. Name another file in its home, such as `{OPENCODE_CONFIG}`"));
    }
    Ok(named)
}

/// [`opencode_config`] of `harness`, OpenCode: its shipped place where what
/// its settings name is none, which no run or sign-in starts on
/// ([`opencode_written_config`]).
fn opencode_config_of(harness: &HarnessSettings) -> &str {
    opencode_config(harness.home.as_ref()).unwrap_or(OPENCODE_CONFIG)
}

/// Whether `path`, as `harness`'s settings name it, is the file its OpenCode
/// reads its settings from ([`opencode_config`]). Never of another harness.
fn is_opencode_config(harness: &HarnessSettings, path: &str) -> bool {
    mode_home_kind(harness) == Some(ModeHomeKind::OpenCode) && path.trim() == opencode_config_of(harness)
}

/// [`opencode_config`], for a run of `harness` (OpenCode) in `mode`. An error
/// where none of the files written for that mode is there: OpenCode takes a
/// file that is missing for an empty one, and would run on no settings at all.
fn opencode_written_config(harness: &HarnessSettings, mode: RunAuth) -> Result<&str, String> {
    let config = opencode_config(harness.home.as_ref())?;
    let files = files_of(harness, mode);
    if files.iter().any(|file| file.path.trim() == config) {
        return Ok(config);
    }
    let written = files.iter().map(|file| format!("`{}`", file.path.trim())).collect::<Vec<_>>().join(", ");
    let written = if written.is_empty() { "no file".to_owned() } else { written };
    Err(format!("{}: {OPENCODE_CONFIG_VAR} is `{config}`, but its settings write {written}: name the same file in both", harness.harness))
}

/// The settings file OpenCode's runs in `mode` read: `config`, as its
/// settings name it ([`opencode_config`]), in the mode's home
/// (`<home>/.modes/<mode>/xdg/config/opencode/opencode.json`).
fn opencode_mode_config(paths: &Paths, harness: &str, mode: RunAuth, config: &str) -> Result<PathBuf, String> {
    let rest = config.strip_prefix("{home}/").unwrap_or(OPENCODE_MODE_CONFIG);
    Ok(mode_home(paths, harness, mode)?.join(rest))
}

/// The global config folder of OpenCode's runs in `mode`, in the mode's home
/// ([`link_opencode_config_dir`]).
fn opencode_config_dir(paths: &Paths, harness: &str, mode: RunAuth) -> Result<PathBuf, String> {
    Ok(mode_home(paths, harness, mode)?.join(OPENCODE_CONFIG_DIR))
}

/// The `opencode.jsonc` that `harness`'s settings write in OpenCode's shared
/// home, for both its modes, if they do.
fn shared_jsonc(harness: &HarnessSettings) -> Option<&SettingsFile> {
    shared_files(harness).into_iter().rfind(|file| file.path.trim().strip_prefix("{home}/") == Some(OPENCODE_SHARED_JSONC))
}

/// Keeps OpenCode from reading a config of its shared home's under either
/// mode's own ([`OPENCODE_CONFIG_VAR`]): an `opencode.json` left there (by a
/// node from before its mode homes) is taken away, and an `opencode.jsonc`,
/// which no node wrote, is put aside under another name
/// ([`put_aside`]), unless `harness`'s settings write one there themselves.
/// A folder in the place of either is left as it is, and warned of once.
///
/// `home` is `harness`'s shared home, in the node's folder. Its caller holds
/// [`MODE_HOMES_WRITTEN`].
fn retire_shared_opencode_config(harness: &HarnessSettings, home: &std::path::Path, paths: &Paths) -> Result<(), String> {
    // Never through a link: the home is a real folder in the node's, and
    // each folder from it down to the files' a real one of the home's, or
    // nothing is taken away (a link would lead out of the node's folder, to
    // a file that is not the node's).
    if paths.inside(home).is_err() {
        warn_kept_apart(home);
        return Ok(());
    }
    let below = std::path::Path::new(OPENCODE_MODE_CONFIG).parent().into_iter().flat_map(|parent| parent.components());
    let mut folder = home.to_path_buf();
    for part in std::iter::once(None).chain(below.map(Some)) {
        folder.extend(part);
        match std::fs::symlink_metadata(&folder) {
            Ok(meta) if pill_platform::sealed_root::is_link(&meta) || !meta.is_dir() => {
                warn_kept_apart(&folder);
                return Ok(());
            }
            Ok(_) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(err) => return Err(format!("{}: {err}", folder.display())),
        }
    }
    let written = shared_jsonc(harness).is_some();
    for (name, retire) in [(OPENCODE_MODE_CONFIG, remove_entry as fn(&std::path::Path) -> Result<(), String>), (OPENCODE_SHARED_JSONC, put_aside)] {
        if name == OPENCODE_SHARED_JSONC && written {
            continue;
        }
        let at = home.join(name);
        match std::fs::symlink_metadata(&at) {
            Ok(meta) if meta.is_dir() => warn_kept_apart(&at),
            Ok(_) => retire(&at)?,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(format!("{}: {err}", at.display())),
        }
    }
    Ok(())
}

/// The most of a file put aside that is read to tell whether one like it was
/// put aside before ([`put_aside`]): a settings file is far smaller.
const ASIDE_READ_MOST: u64 = 1 << 20;

/// Moves the file (or link) at `at` to a name beside it nothing reads:
/// `<name>.aside`, or the first of `<name>.aside-2`, … that is free. One that
/// says the same as one put aside before is let go of, so a file written
/// again and again never leaves more than one behind; one larger than
/// [`ASIDE_READ_MOST`] is always kept. Nothing there is nothing to do.
///
/// Another process of the node's (`pill-node sign-in`) may do the same
/// meanwhile, and whoever wrote the file may write it again: its new name is
/// taken first, by a file made there, so none put aside is ever replaced, and
/// it is read only once it was moved, so what is let go of is what was read.
fn put_aside(at: &std::path::Path) -> Result<(), String> {
    let failed = |err: std::io::Error| format!("{}: {err}", at.display());
    let named = |n: usize| {
        let mut name = at.as_os_str().to_owned();
        name.push(if n == 1 { ".aside".to_owned() } else { format!(".aside-{n}") });
        PathBuf::from(name)
    };
    let mut n = 1;
    let aside = loop {
        let aside = named(n);
        let make = || std::fs::OpenOptions::new().write(true).create_new(true).open(&aside);
        // A name another just let go of may be refused for a moment.
        #[cfg(windows)]
        let made = mode_links::patiently(make);
        #[cfg(not(windows))]
        let made = make();
        match made {
            Ok(_) => break aside,
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => n += 1,
            Err(err) => return Err(format!("{}: {err}", aside.display())),
        }
    };
    #[cfg(windows)]
    let moved = mode_links::patiently(|| std::fs::rename(at, &aside));
    #[cfg(not(windows))]
    let moved = std::fs::rename(at, &aside);
    if let Err(err) = moved {
        remove_entry(&aside)?;
        return if err.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(failed(err)) };
    }
    let read = |at: &std::path::Path| {
        use std::io::Read;
        std::fs::symlink_metadata(at).ok().filter(|meta| meta.is_file() && meta.len() <= ASIDE_READ_MOST)?;
        let mut bytes = Vec::new();
        std::fs::File::open(at).ok()?.take(ASIDE_READ_MOST + 1).read_to_end(&mut bytes).ok()?;
        (bytes.len() as u64 <= ASIDE_READ_MOST).then_some(bytes)
    };
    if n > 1
        && let Some(moved) = read(&aside)
        && (1..n).any(|before| read(&named(before)).as_ref() == Some(&moved))
    {
        return remove_entry(&aside);
    }
    tracing::warn!(file = %at.display(), aside = %aside.display(), "OpenCode would read this file on its own account and through the gateway alike: it was put aside, and its settings here are the harness's own");
    Ok(())
}

/// What `at`, a path in `harness`'s home of `mode` ([`mode_home`]), stands
/// for in the shared home: the same path under the harness's own home, as
/// what a mode's home links (its sessions' `brain`, `conversations`) is
/// really there. `at` itself where it is not in that mode's home. What
/// reads a mode's home's sessions without following its links (a thread's
/// own home seeded with its brains) reads them there.
pub fn shared_of_mode_path(paths: &Paths, harness: &str, mode: RunAuth, at: &std::path::Path) -> PathBuf {
    let (Ok(shared), Ok(home)) = (paths.harness_home(harness), mode_home(paths, harness, mode)) else { return at.to_path_buf() };
    match at.strip_prefix(&home) {
        Ok(rest) => shared.join(rest),
        Err(_) => at.to_path_buf(),
    }
}

/// The home of `harness`'s runs in `mode` (`M`, [`mode_home`]), made and
/// set right, so runs on its own account and runs through the gateway at
/// once never share the settings they read: Antigravity's `settings.json`
/// (agy reads it again every time it uses it: one written for the other
/// mode under a running process signs it out, B126) and Codex's
/// `config.toml` (read as its process starts: one rewritten for the other
/// mode as it starts gives it the other's provider, B126-FU). Nothing in
/// it is ever written for the other mode.
///
/// Antigravity:
/// - `M/.gemini` is a folder of its own; its `config` and `antigravity-cli`
///   are links to the shared home's (the node's MCP servers and skills,
///   one place for both modes).
/// - `M/.gemini/antigravity-acp` is a folder of its own (0700) holding the
///   mode's own `settings.json` (0600, written only where it reads
///   otherwise), and links to everything else of the shared
///   `antigravity-acp`: the sessions (`conversations`, `brain`, made there
///   first) and whatever else agy keeps there, but never its `settings.json`
///   or a file being written (`.*`). `acp_token.json` (the grants' sign-in)
///   is linked on its own account alone, and through the gateway nothing of
///   it is in `M`, so a gateway run never falls back on a sign-in.
///
/// Codex and Codex Security ([`ModeHomeKind::Codex`]):
/// - `M` holds the mode's own `config.toml` (0600, written only where it
///   reads otherwise, the node's MCP servers merged in) and links to
///   everything else of the shared home (its sessions, skills, logs and
///   Codex Security's `state` and `out`, made there first, its history,
///   caches...),
///   so a thread that moves from one mode to the other keeps its sessions.
/// - Never linked or moved: a name starting with `.` (`.modes` itself, a
///   file being written), `config.toml`, the SQLite databases and their
///   journals (`CODEX_SQLITE_HOME` keeps them in the shared home alone,
///   [`env_with`]) and `tmp` (each process's scratch, its mode's own).
/// - `auth.json` and `auth.lock` (the sign-in and the lock Codex takes to
///   renew it) are linked on its own account alone; through the gateway
///   neither is in `M`, so a gateway run never falls back on a sign-in.
///   Codex renews the sign-in through the link (it writes where a link
///   leads); one it wrote over the link instead is kept as the shared one
///   where it is the newer and no lease of the hub's is held
///   ([`adopt_account_token`]), and linked again.
///
/// OpenCode ([`ModeHomeKind::OpenCode`]):
/// - `M/xdg/config/opencode/opencode.json` is the mode's own (0600, the
///   node's MCP servers merged in), the file its runs' `OPENCODE_CONFIG`
///   names ([`env_with`]). Its XDG folders stay the shared home's.
/// - `M/.opencode-config` is the mode's own global config folder, the one its
///   runs' `OPENCODE_CONFIG_DIR` names: links to everything in the shared
///   home's (its skills, agents, plugins...) but its config files. Through the
///   gateway its `opencode.json` is the node's, and names the providers the
///   run may use ([`link_opencode_config_dir`]).
/// - The shared home holds no `opencode.json` or `opencode.jsonc`: the first
///   is taken away, the second put aside ([`retire_shared_opencode_config`]).
///
/// Muse ([`ModeHomeKind::Muse`]):
/// - `M/xdg/config`, the one its runs' `XDG_CONFIG_HOME` names ([`env_with`]),
///   and `M/xdg/config/muse` are folders of the mode's own (0700). The first
///   links everything else of the shared `xdg/config` (git's settings...).
/// - `M/xdg/config/muse` holds the mode's own `settings.json` (0600) and
///   links to everything else of the shared one (its skills, made there
///   first, the folders it trusts...), but never a name starting with `.`.
/// - Its `auth.json` and `.auth.json.lock` ([`MUSE_SIGN_IN`]) are linked on
///   its own account alone, and kept as Codex's are, but that a lock of the
///   mode's own is always let go, never moved to the shared home.
///
/// Set right again every time: a link missing is made, one that leads
/// elsewhere is pointed back. A file the harness put in place of the
/// sign-in's link is taken away and the link made again (the grants keep
/// the shared one). Anything else it made in `M` itself is moved into the
/// shared home and linked back, unless the shared home has one of that
/// name already: then both are left as they are, and it is warned of once.
/// Every link is relative, so the home reads the same moved elsewhere.
///
/// On Windows, where only an administrator (or Developer Mode) may make a
/// symbolic link, a folder's link is a junction and a file's a hard link
/// (`mode_links`), kept the same way: a hard link to a file replaced or
/// taken away since is known for what it is, pointed again or taken away.
///
/// The mode's own files are written as [`write_files`] writes the shared
/// home's ([`render_file`]): the gateway's address and default model
/// filled in, the node's MCP servers merged in, background compaction
/// switched as the member says; and OpenCode kept to the gateway's providers
/// through it ([`with_mode_providers`]).
///
/// One at a time, and never on the runtime's own threads (it reads and
/// writes the disk). Gives `M`.
pub fn prepare_mode_home(settings: &Settings, harness: &HarnessSettings, mode: RunAuth, paths: &Paths) -> Result<PathBuf, String> {
    let (tools, targets) = (Tools::of(settings), harness_tools::targets(settings));
    write_mode_home(settings, harness, mode, &tools, &targets, paths, &TakesSwitch::default()).map(|(root, _)| root)
}

/// Held while a mode's home is made and written, and while what a shared one
/// may no longer hold is taken out of it: one at a time in this node.
static MODE_HOMES_WRITTEN: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// [`prepare_mode_home`] with the node's tools and MCP targets as its
/// caller already read them ([`write_files`]), saying how many of the
/// mode's files it wrote. `takes`: one for every mode of the harness its
/// caller writes.
fn write_mode_home(
    settings: &Settings,
    harness: &HarnessSettings,
    mode: RunAuth,
    tools: &Tools,
    targets: &[(String, harness_tools::Target)],
    paths: &Paths,
    takes: &TakesSwitch,
) -> Result<(PathBuf, usize), String> {
    let kind = mode_home_kind(harness).ok_or_else(|| format!("{}: its runs have no home of each mode", harness.harness))?;
    // Before anything is made, so a refused table leaves nothing behind.
    check_mode_files(harness, cfg!(windows))?;
    let files: Vec<&SettingsFile> = files_of(harness, mode).into_iter().filter(|file| mode_file(harness, file)).collect();
    // Before its turn here: it may wait for the harness to say its version,
    // which no other harness's home waits for.
    let takes_switch = takes.in_files(harness, &files);
    let _one = MODE_HOMES_WRITTEN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let home = paths.harness_home(&harness.harness)?;
    paths.inside(&home)?;
    private_dir(&paths.homes())?;
    own_dir(&home)?;
    own_dir(&home.join(MODE_HOMES))?;
    let root = mode_home(paths, &harness.harness, mode)?;
    own_dir(&root)?;
    match kind {
        ModeHomeKind::Antigravity => link_antigravity_mode_home(harness, mode, paths, &home, &root)?,
        ModeHomeKind::Codex => link_codex_mode_home(harness, mode, paths, &home, &root)?,
        ModeHomeKind::OpenCode => {
            retire_shared_opencode_config(harness, &home, paths)?;
            link_opencode_config_dir(harness, &home, &root)?;
        }
        ModeHomeKind::Muse => link_muse_mode_home(harness, mode, paths, &home, &root)?,
    }
    // The mode's own files, Antigravity's and Muse's `settings.json`, Codex's
    // `config.toml` and OpenCode's `opencode.json` among them, written in
    // it alone.
    let fill = file_fill(settings, harness, tools, &root, paths);
    let mut written = 0;
    let mut providers = OPENCODE_GATEWAY_PROVIDERS.to_vec();
    if let (ModeHomeKind::OpenCode, RunAuth::Api, Some(file)) = (kind, mode, shared_jsonc(harness)) {
        let said = fill.fill(&file.body).and_then(|body| opencode_jsonc(&body)).map_err(|why| format!("{}: {why}", file.path))?;
        providers = opencode_providers_left(providers, &said);
    }
    for file in files {
        let at = mode_target(&root, &file.path)?;
        let body = render_file(harness, file, &fill, targets, &at, takes_switch)?;
        let body = with_mode_providers(harness, mode, &file.path, body)?;
        if is_opencode_config(harness, &file.path) {
            providers = opencode_providers_left(providers, &serde_json::from_str(&body).unwrap_or_default());
        }
        if crate::grants::write_private(paths, &root, &at, &body)? {
            written += 1;
        }
    }
    // Last, so nothing its settings write is left in its place.
    //
    // Needed beside [`gateway_policies`], though both name the gateway's
    // providers alone. OpenCode fills in `{env:…}` in a config's text before it
    // reads it as JSON, so a variable named in any string of the settings can
    // close that string and add a whole `policies` list, which nothing here saw
    // and which rules after `enabled_providers` in its own file. This file is
    // the first OpenCode reads, and the first that rules on a provider decides:
    // it alone keeps the providers signed in on the account out of such a run.
    // So nothing of the settings' text ever goes in it.
    if kind == ModeHomeKind::OpenCode {
        let at = root.join(OPENCODE_CONFIG_DIR).join(OPENCODE_GLOBAL_CONFIG);
        match mode {
            RunAuth::Api => {
                let rules = serde_json::json!({ "$schema": "https://opencode.ai/config.json", "enabled_providers": providers });
                crate::grants::write_private(paths, &root, &at, &format!("{rules}\n"))?;
            }
            RunAuth::Account => remove_entry(&at)?,
        }
    }
    Ok((root, written))
}

/// Antigravity's mode home `root` linked to its shared `home`
/// ([`prepare_mode_home`]).
fn link_antigravity_mode_home(harness: &HarnessSettings, mode: RunAuth, paths: &Paths, home: &std::path::Path, root: &std::path::Path) -> Result<(), String> {
    let gemini = root.join(".gemini");
    own_dir(&gemini)?;
    // The shared home's folders first, so every link leads somewhere.
    let shared_gemini = home.join(".gemini");
    let shared_acp = home.join(ANTIGRAVITY_ACP);
    for name in ANTIGRAVITY_SHARED {
        private_dir(&shared_gemini.join(name))?;
    }
    for sessions in ANTIGRAVITY_CLI_SESSIONS {
        private_dir(&home.join(sessions))?;
    }
    private_dir(&shared_acp)?;
    for name in ANTIGRAVITY_SESSIONS {
        private_dir(&shared_acp.join(name))?;
    }
    for name in ANTIGRAVITY_SHARED {
        let at = gemini.join(name);
        if is_own(&at, &shared_gemini.join(name))? || !link_to(&at, &std::path::Path::new("../../..").join(".gemini").join(name))? {
            warn_kept_apart(&at);
        }
    }
    let acp = root.join(ANTIGRAVITY_ACP);
    own_dir(&acp)?;
    let known = |name: String| as_known(name, [ANTIGRAVITY_TOKEN, "settings.json"].into_iter().chain(ANTIGRAVITY_SESSIONS), ANY_CASE);
    let linked = |name: &str| !name.starts_with('.') && name != "settings.json" && (mode == RunAuth::Account || name != ANTIGRAVITY_TOKEN);
    let mut wanted: std::collections::BTreeSet<String> = ANTIGRAVITY_SESSIONS.iter().map(|name| (*name).to_owned()).collect();
    if mode == RunAuth::Account {
        wanted.insert(ANTIGRAVITY_TOKEN.to_owned());
    }
    wanted.extend(names_in(&shared_acp)?.into_iter().map(known).filter(|name| linked(name)));
    for name in names_in(&acp)?.into_iter().map(known) {
        let at = acp.join(&name);
        if name.starts_with('.') {
            continue;
        }
        if name == ANTIGRAVITY_TOKEN && mode == RunAuth::Api {
            // A gateway run never reads a sign-in.
            remove_entry(&at)?;
            continue;
        }
        if name == "settings.json" {
            // The mode's own file, never a link to another.
            if !std::fs::symlink_metadata(&at).is_ok_and(|meta| meta.file_type().is_file()) {
                remove_entry(&at)?;
            }
            continue;
        }
        if !is_own(&at, &shared_acp.join(&name))? {
            continue;
        }
        if name == ANTIGRAVITY_TOKEN {
            // agy wrote a sign-in of its own over the link (it renews one it
            // can): kept in the shared home where it is the newer and no
            // lease of the hub's is held, else let go; either way linked
            // again (B126 P2-2).
            if std::fs::symlink_metadata(&at).is_ok_and(|meta| meta.is_file()) {
                adopt_antigravity_token(paths, &harness.harness, &at)?;
            } else {
                warn_kept_apart(&at);
                wanted.remove(&name);
            }
            continue;
        }
        if !adopt_into_shared(&at, &shared_acp.join(&name), root)? {
            wanted.remove(&name);
        } else {
            wanted.insert(name);
        }
    }
    for name in &wanted {
        let at = acp.join(name);
        // Something agy made there meanwhile (since the names were read) is
        // its own: kept, never a reason to refuse the run (B126 M5).
        if !link_to(&at, &std::path::Path::new("../../../..").join(ANTIGRAVITY_ACP).join(name))? {
            warn_kept_apart(&at);
        }
    }
    Ok(())
}

/// OpenCode's global config folder in its mode home `root`, linked to the one
/// of its shared `home` ([`prepare_mode_home`]).
///
/// OpenCode ranks the providers' rules of its global folder above those of the
/// file `OPENCODE_CONFIG` names, and in the folder those of `opencode.json`
/// above `opencode.jsonc`'s. So one folder for both modes would let what a run
/// on its account leaves there (OpenCode writes its own changes of its
/// settings to it) rule on the gateway's runs; and the gateway's `opencode.json`,
/// which its caller writes, is what no other file of its settings outranks.
///
/// An `opencode.jsonc` is linked where the settings write one in the shared
/// home, and otherwise put aside, as the shared home's is.
fn link_opencode_config_dir(harness: &HarnessSettings, home: &std::path::Path, root: &std::path::Path) -> Result<(), String> {
    let (dir, shared) = (root.join(OPENCODE_CONFIG_DIR), home.join(OPENCODE_SHARED_CONFIG_DIR));
    own_dir(&dir)?;
    // The shared folders its settings name first, so their links lead
    // somewhere from a mode's first run.
    let made: std::collections::BTreeSet<String> = harness
        .home
        .iter()
        .flat_map(|spec| spec.dirs.iter())
        .filter_map(|dir| dir.trim_start_matches('/').strip_prefix(OPENCODE_SHARED_CONFIG_DIR)?.strip_prefix('/')?.split('/').next())
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect();
    let written = shared_jsonc(harness).is_some();
    // Its config files (and those put aside), in whatever letters: on macOS
    // and Windows OpenCode opens one written otherwise too.
    let apart = |name: &str| name.starts_with('.') || (name.to_ascii_lowercase().starts_with("opencode.json") && !(written && name == OPENCODE_GLOBAL_JSONC));
    let mut wanted: std::collections::BTreeSet<String> = names_in(&shared)?.into_iter().chain(made.iter().cloned()).filter(|name| !apart(name)).collect();
    for name in made.iter().filter(|name| !apart(name)) {
        private_dir(&shared.join(name))?;
    }
    for name in names_in(&dir)? {
        let at = dir.join(&name);
        let own = is_own(&at, &shared.join(&name))?;
        if name.eq_ignore_ascii_case("opencode.json") {
            // The node's own file, never a link to another.
            if !own {
                remove_entry(&at)?;
            }
        } else if name.eq_ignore_ascii_case(OPENCODE_GLOBAL_JSONC) && !written {
            if own { put_aside(&at)? } else { remove_entry(&at)? }
        } else if !apart(&name) && own {
            if adopt_into_shared(&at, &shared.join(&name), root)? {
                wanted.insert(name);
            } else {
                wanted.remove(&name);
            }
        }
    }
    for name in &wanted {
        let at = dir.join(name);
        // Something OpenCode made there meanwhile is its own: kept, never a
        // reason to refuse the run.
        if !link_to(&at, &std::path::Path::new("../../..").join(OPENCODE_SHARED_CONFIG_DIR).join(name))? {
            warn_kept_apart(&at);
        }
    }
    Ok(())
}

/// Codex's (or Codex Security's) mode home `root` linked to its shared
/// `home` ([`prepare_mode_home`]).
fn link_codex_mode_home(harness: &HarnessSettings, mode: RunAuth, paths: &Paths, home: &std::path::Path, root: &std::path::Path) -> Result<(), String> {
    // Before anything is made, so a refused table leaves nothing behind.
    let own = codex_own_names(harness, cfg!(windows))?;
    // The shared home's folders first, so every link leads somewhere:
    // [`CODEX_SHARED`] (and Codex Security's `out`), and the folders its
    // settings name in it (Codex Security's `state`), by their first part.
    let mut made: std::collections::BTreeSet<String> = CODEX_SHARED.iter().map(|name| (*name).to_owned()).collect();
    if pill_proto::api::is_codex_security(&harness.harness) {
        made.extend(CODEX_SECURITY_SHARED.iter().map(|name| (*name).to_owned()));
    }
    for dir in harness.home.iter().flat_map(|spec| spec.dirs.iter()) {
        if let Some(std::path::Component::Normal(first)) = std::path::Path::new(dir.trim_start_matches('/')).components().next() {
            made.insert(first.to_string_lossy().into_owned());
        }
    }
    // Never linked, never moved: what is written (`.*`), the mode's own
    // files, the databases and their journals, each process's scratch, the
    // pictures.
    let apart = |name: &str| name.starts_with('.') || own.contains(name) || codex_sqlite(name) || name == CODEX_TMP || name == CODEX_PICTURES;
    let sign_in = |name: &str| CODEX_SIGN_IN.contains(&name);
    made.retain(|name| !apart(name.as_str()) && !sign_in_place(&paths.homes(), &home.join(name), cfg!(windows)));
    for name in &made {
        private_dir(&home.join(name))?;
    }
    let known: Vec<&str> = CODEX_SIGN_IN.into_iter().chain([CODEX_TMP, CODEX_PICTURES]).chain(own.iter().map(String::as_str)).chain(made.iter().map(String::as_str)).collect();
    let known = |name: String| as_known(name, known.iter().copied(), ANY_CASE);
    let mut wanted: std::collections::BTreeSet<String> = names_in(home)?.into_iter().map(known).filter(|name| !apart(name.as_str()) && !sign_in(name.as_str())).collect();
    wanted.extend(made.iter().cloned());
    if mode == RunAuth::Account {
        wanted.extend(CODEX_SIGN_IN.iter().map(|name| (*name).to_owned()));
    }
    for name in names_in(root)?.into_iter().map(known) {
        let at = root.join(&name);
        if name.starts_with('.') || codex_sqlite(&name) || name == CODEX_TMP {
            continue;
        }
        if name == CODEX_PICTURES {
            // An older node linked it to the shared home's, where the pictures
            // made till then stay.
            if std::fs::symlink_metadata(&at).is_ok_and(|meta| pill_platform::sealed_root::is_link(&meta)) {
                remove_entry(&at)?;
                private_dir(&at)?;
            }
            continue;
        }
        if own.contains(&name) {
            // The mode's own file, never a link to another.
            if !std::fs::symlink_metadata(&at).is_ok_and(|meta| meta.file_type().is_file()) {
                remove_entry(&at)?;
            }
            continue;
        }
        if sign_in(&name) && mode == RunAuth::Api {
            // A gateway run never reads a sign-in, nor takes its lock.
            remove_entry(&at)?;
            continue;
        }
        if !is_own(&at, &home.join(&name))? {
            continue;
        }
        if sign_in(&name) {
            let is_file = std::fs::symlink_metadata(&at).is_ok_and(|meta| meta.is_file());
            if !is_file {
                warn_kept_apart(&at);
                wanted.remove(&name);
            } else if name == "auth.json" {
                // Codex wrote a sign-in of its own over the link (one that
                // replaces a link rather than write where it leads): kept
                // as the shared one where it is the newer, no grant of the
                // hub's is held and it is none taken back, else let go;
                // either way linked again.
                adopt_account_token(paths, &harness.harness, "auth.json", &at)?;
            } else {
                // A lock file Codex made in place of the link: the shared
                // home's where it has none, else let go.
                if !adopt_lock(&at, &home.join(&name))? {
                    wanted.remove(&name);
                }
            }
            continue;
        }
        if adopt_into_shared(&at, &home.join(&name), root)? {
            wanted.insert(name);
        } else {
            wanted.remove(&name);
        }
    }
    // Two of Codex's processes share the lock only as one file, and a hard
    // link needs one to lead to. It holds nothing: only `auth.json`, which
    // does, is never made for it.
    #[cfg(windows)]
    if wanted.contains("auth.lock") {
        made_lock(&home.join("auth.lock"))?;
    }
    for name in &wanted {
        let at = root.join(name);
        // Something Codex made there meanwhile (since the names were read)
        // is its own: kept, never a reason to refuse the run.
        if !link_to(&at, &std::path::Path::new("../..").join(name))? {
            warn_kept_apart(&at);
        }
    }
    Ok(())
}

/// The names in a Codex mode's home of the files of one mode's, its
/// `config.toml` among them: an error for one in a folder, anywhere else or in
/// its sign-in's place ([`codex_mode_file`]).
///
/// One with dots or spaces at its end is there by both its names where they
/// are dropped (`ends_dropped`: on Windows), as Muse's are
/// ([`muse_own_names`]).
fn codex_own_names(harness: &HarnessSettings, ends_dropped: bool) -> Result<std::collections::BTreeSet<String>, String> {
    let mut own = std::collections::BTreeSet::from([CODEX_CONFIG.to_owned()]);
    for path in mode_file_paths(harness) {
        let name = codex_mode_file(&path, ends_dropped).ok_or_else(|| format!("{}'s settings: {}: a file of one mode's is written only straight in {{home}}, by a name in ASCII letters, and never as its sign-in", harness.harness, path.trim()))?;
        own.extend([name, name_opened(name, ends_dropped)].map(str::to_owned));
    }
    Ok(own)
}

/// The name in Codex's home of a file of one mode's (`path`, as the settings
/// name it): none where it is not straight in it, is Codex's sign-in or its
/// lock, or has letters past ASCII ([`mode_file_name`]).
///
/// One in a folder would be in a folder linked to the shared home's, for the
/// other mode to read, or keep that folder from being linked. One in the
/// sign-in's place would be written over the shared sign-in, or give the
/// gateway's home one.
fn codex_mode_file(path: &str, ends_dropped: bool) -> Option<&str> {
    mode_file_name(path.trim().strip_prefix("{home}/")?, &CODEX_SIGN_IN, ends_dropped)
}

/// Muse's mode home `root` linked to its shared `home`
/// ([`prepare_mode_home`]).
fn link_muse_mode_home(harness: &HarnessSettings, mode: RunAuth, paths: &Paths, home: &std::path::Path, root: &std::path::Path) -> Result<(), String> {
    // Before anything is made, so a refused table leaves nothing behind.
    let own = muse_own_names(harness, cfg!(windows))?;
    // Folders of the mode's own, never links: what is written in them is its
    // alone.
    let (config, muse) = (root.join(XDG_CONFIG), root.join(MUSE_CONFIG_DIR));
    for dir in [&root.join("xdg"), &config, &muse] {
        own_dir(dir)?;
    }
    // The shared home's folders first, so every link leads somewhere: its
    // skills, and the folders its settings name in Muse's, by their first part.
    let (shared_config, shared_muse) = (home.join(XDG_CONFIG), home.join(MUSE_CONFIG_DIR));
    private_dir(&shared_muse)?;
    let first = |path: &str| path.strip_prefix(MUSE_CONFIG_DIR)?.strip_prefix('/')?.split('/').next().filter(|name| !name.is_empty()).map(str::to_owned);
    let sign_in = |name: &str| MUSE_SIGN_IN.contains(&name);
    // Never linked, never moved: what is written (`.*`) and the mode's own
    // files.
    let apart = |name: &str| name.starts_with('.') || own.contains(name);
    let mut made: std::collections::BTreeSet<String> = harness.home.iter().flat_map(|spec| spec.dirs.iter()).filter_map(|dir| first(dir.trim_start_matches('/'))).chain([MUSE_SKILLS.to_owned()]).collect();
    made.retain(|name| !apart(name) && !sign_in_place(&paths.homes(), &shared_muse.join(name), cfg!(windows)));
    for name in &made {
        private_dir(&shared_muse.join(name))?;
    }

    // Beside Muse's folder, everything of the shared one's.
    let known = |name: String| as_known(name, ["muse", "git"], ANY_CASE);
    let beside = |name: &String| !name.starts_with('.') && name != "muse";
    let mut wanted: std::collections::BTreeSet<String> = names_in(&shared_config)?.into_iter().map(known).filter(beside).collect();
    for name in names_in(&config)?.into_iter().map(known).filter(beside) {
        let (at, there) = (config.join(&name), shared_config.join(&name));
        if !is_own(&at, &there)? {
            continue;
        }
        if adopt_into_shared(&at, &there, root)? {
            wanted.insert(name);
        } else {
            wanted.remove(&name);
        }
    }
    // The person's git settings are a link in the shared home already
    // ([`prepare_home`]), and on Windows [`link_to`] links to none.
    #[cfg(windows)]
    if wanted.remove("git") && !link_apart(&config.join("git"), &shared_config.join("git"))? {
        warn_kept_apart(&config.join("git"));
    }
    link_all(&config, &wanted, &std::path::Path::new("../../../..").join(XDG_CONFIG))?;

    // In it, everything of the shared one's but its settings; its sign-in on
    // its own account alone.
    let known: Vec<&str> = MUSE_SIGN_IN.into_iter().chain(own.iter().map(String::as_str)).chain(made.iter().map(String::as_str)).collect();
    let known = |name: String| as_known(name, known.iter().copied(), ANY_CASE);
    let mut wanted: std::collections::BTreeSet<String> = names_in(&shared_muse)?.into_iter().map(known).filter(|name| !apart(name) && !sign_in(name)).collect();
    wanted.extend(made.iter().cloned());
    if mode == RunAuth::Account {
        wanted.extend(MUSE_SIGN_IN.iter().map(|name| (*name).to_owned()));
    }
    for name in names_in(&muse)?.into_iter().map(known) {
        let (at, there) = (muse.join(&name), shared_muse.join(&name));
        if sign_in(&name) {
            if mode == RunAuth::Api {
                // A gateway run never reads a sign-in, nor takes its lock.
                drop_entry(&at)?;
            } else if is_own(&at, &there)? {
                if !std::fs::symlink_metadata(&at).is_ok_and(|meta| meta.is_file()) {
                    warn_kept_apart(&at);
                    wanted.remove(&name);
                } else if name == MUSE_SIGN_IN[0] {
                    // Muse wrote a sign-in of its own over the link: kept as
                    // the shared one where it may be, else let go; either way
                    // linked again.
                    adopt_muse_token(paths, &harness.harness, &at)?;
                } else if !let_go_lock(&at)? {
                    // Its lock is never moved over the shared one
                    // ([`let_go_muse_lock`]).
                    wanted.remove(&name);
                }
            }
            continue;
        }
        if name.starts_with('.') {
            continue;
        }
        if own.contains(&name) {
            // The mode's own file, never a link to another.
            if !std::fs::symlink_metadata(&at).is_ok_and(|meta| meta.file_type().is_file()) {
                remove_entry(&at)?;
            }
            continue;
        }
        if !is_own(&at, &there)? {
            continue;
        }
        if adopt_into_shared(&at, &there, root)? {
            wanted.insert(name);
        } else {
            wanted.remove(&name);
        }
    }
    // As Codex's `auth.lock`: a hard link needs one to lead to.
    #[cfg(windows)]
    if wanted.contains(MUSE_SIGN_IN[1]) {
        made_lock(&shared_muse.join(MUSE_SIGN_IN[1]))?;
    }
    link_all(&muse, &wanted, &std::path::Path::new("../../../../..").join(MUSE_CONFIG_DIR))
}

/// The names in Muse's folder ([`MUSE_CONFIG_DIR`]) of the files of one
/// mode's, its settings among them: an error for one anywhere else, rather
/// than written where the other mode or no run at all would read it
/// ([`muse_mode_file`]).
///
/// One with dots or spaces at its end is there by both its names where they
/// are dropped (`ends_dropped`: on Windows): `theme.json.` is `theme.json` on
/// the disk, and would else be taken for something Muse made and moved into
/// the shared home; in a path long enough to be given verbatim
/// (`pill_platform`'s `long_path`) it keeps its dots.
fn muse_own_names(harness: &HarnessSettings, ends_dropped: bool) -> Result<std::collections::BTreeSet<String>, String> {
    let mut own = std::collections::BTreeSet::from([MUSE_SETTINGS.to_owned()]);
    for path in mode_file_paths(harness) {
        let name = muse_mode_file(&path, ends_dropped).ok_or_else(|| format!("{}'s settings: {}: a file of one mode's is written only straight in {{home}}/{MUSE_CONFIG_DIR}, by a name in ASCII letters, and never as its sign-in", harness.harness, path.trim()))?;
        own.extend([name, name_opened(name, ends_dropped)].map(str::to_owned));
    }
    Ok(own)
}

/// The name in Muse's folder ([`MUSE_CONFIG_DIR`]) of a file of one mode's
/// (`path`, as the settings name it): none where it is not straight in it, is
/// Muse's sign-in or its lock, or has letters past ASCII.
///
/// Everything else of the mode's folders is linked to the shared home's or
/// moved there. So one in a folder below would be in a shared folder, or keep
/// that folder from being linked; one beside Muse's folder would be moved into
/// the shared home, for the other mode to read; and one in the sign-in's place
/// would be kept as the shared sign-in ([`mode_file_name`]).
fn muse_mode_file(path: &str, ends_dropped: bool) -> Option<&str> {
    mode_file_name(path.trim().strip_prefix("{home}/")?.strip_prefix(MUSE_CONFIG_DIR)?.strip_prefix('/')?, &MUSE_SIGN_IN, ends_dropped)
}

/// `name`, of a file of one mode's in its harness's folder of the mode's home,
/// where it is one straight in it, in ASCII, and none of `sign_in` (the
/// harness's sign-in and its lock) in any letters: else none.
///
/// Some disks take letters past ASCII for others (a Mac's `ſ` for `s`), so a
/// name with any could be the harness's settings' or its sign-in's without
/// being known for it. Windows may drop dots and spaces from a name's end
/// (`ends_dropped`), so `auth.json.` is the sign-in's there.
///
/// A sign-in named by its short (8.3) name on Windows (`AUTH~1.JSO`) is not
/// known for it, as with [`muse_settings_files`]: which short name a file has,
/// if any, only the disk knows. Only a table an operator wrote so has one.
fn mode_file_name<'a>(name: &'a str, sign_in: &[&str], ends_dropped: bool) -> Option<&'a str> {
    let straight = std::path::Path::new(name).file_name() == Some(std::ffi::OsStr::new(name));
    let opened = name_opened(name, ends_dropped);
    (straight && name.is_ascii() && !sign_in.iter().any(|sign_in| sign_in.eq_ignore_ascii_case(opened))).then_some(name)
}

/// The name of the file that one named `name` may open: without the dots and
/// spaces at its end where they are dropped (`ends_dropped`: on Windows).
fn name_opened(name: &str, ends_dropped: bool) -> &str {
    if ends_dropped { name.trim_end_matches(['.', ' ']) } else { name }
}

/// That each file of one mode's that `harness`'s settings name is where its
/// mode home takes one, and never in its sign-in's place: Codex's
/// ([`codex_own_names`]), Muse's ([`muse_own_names`]) and Antigravity's, which
/// may be anywhere else in its home ([`antigravity_mode_files`]). OpenCode's
/// pass: its sign-in and its store are in the shared home, which nothing in a
/// mode's leads to.
fn check_mode_files(harness: &HarnessSettings, ends_dropped: bool) -> Result<(), String> {
    match mode_home_kind(harness) {
        Some(ModeHomeKind::Codex) => codex_own_names(harness, ends_dropped).map(drop),
        Some(ModeHomeKind::Muse) => muse_own_names(harness, ends_dropped).map(drop),
        Some(ModeHomeKind::Antigravity) => antigravity_mode_files(harness, ends_dropped),
        Some(ModeHomeKind::OpenCode) | None => Ok(()),
    }
}

/// That no file of one mode's that Antigravity's settings name is in its
/// sign-in's place, beneath it, or where a folder it is in goes
/// ([`sign_in_place`], [`above_a_sign_in`]): one there would be written over the
/// link its account's mode home has to the shared sign-in, or give the
/// gateway's home one. One not in `{home}/` is refused as it is written
/// ([`mode_target`]).
fn antigravity_mode_files(harness: &HarnessSettings, ends_dropped: bool) -> Result<(), String> {
    let homes = std::path::Path::new("");
    for path in mode_file_paths(harness) {
        let Some(rel) = path.trim().strip_prefix("{home}/") else { continue };
        let at = std::path::Path::new(&harness.harness).join(rel);
        if sign_in_place(homes, &at, ends_dropped) || above_a_sign_in(homes, &at, ends_dropped) {
            return Err(format!("{}'s settings: {}", harness.harness, not_a_sign_in(&path)));
        }
    }
    Ok(())
}

/// Where `harness` keeps its sign-in and the lock it takes to write it, in its
/// home: the node's grants write the first ([`crate::grants::sign_in_path`]),
/// and Codex's and Muse's locks are known. None for a harness whose sign-in the
/// node does not know.
fn sign_ins_of(harness: &str) -> Vec<PathBuf> {
    match mode_home_kind_of(harness) {
        Some(ModeHomeKind::Codex) => CODEX_SIGN_IN.iter().map(PathBuf::from).collect(),
        Some(ModeHomeKind::Muse) => MUSE_SIGN_IN.iter().map(|name| std::path::Path::new(MUSE_CONFIG_DIR).join(name)).collect(),
        Some(ModeHomeKind::Antigravity | ModeHomeKind::OpenCode) | None => crate::grants::sign_in_path(harness).map(PathBuf::from).into_iter().collect(),
    }
}

/// The folder `harness` keeps its credentials in by itself, in its home, by
/// names of its own: OpenCode's store, where the sign-in the hub's grant staged
/// ([`sign_ins_of`]) is once it is handed over. None for any other harness.
fn sign_in_store_of(harness: &str) -> Option<PathBuf> {
    (mode_home_kind_of(harness) == Some(ModeHomeKind::OpenCode)).then(|| PathBuf::from(crate::grants::opencode::STORE))
}

/// The parts of `path` as a disk may open them: in any letters, and without
/// the dots and spaces at a name's end where they are dropped
/// ([`name_opened`]).
fn opened_parts(path: &std::path::Path, ends_dropped: bool) -> Vec<String> {
    // `ſ` is the one letter past ASCII that lower case leaves and a Mac's disk
    // takes for one in ASCII.
    any_case_parts(path).iter().map(|part| name_opened(&part.to_string_lossy().replace('ſ', "s"), ends_dropped).to_owned()).collect()
}

/// The harness whose folder of `homes` `at` is in, and the parts of `at` in
/// that home ([`opened_parts`]): in its shared home, or in a mode's home there,
/// whose sign-in is a link to the shared one or, through the gateway, not to be
/// there at all. No parts for a home itself, a mode's too, and for the folder
/// the modes' are in.
///
/// The harness is the one whose home it is, never the one whose settings name
/// it: one's may name a place in another's home (`{data}/homes/codex/…`).
fn in_a_home(homes: &std::path::Path, at: &std::path::Path, ends_dropped: bool) -> Option<(String, Vec<String>)> {
    let mut parts = opened_parts(at.strip_prefix(homes).ok()?, ends_dropped).into_iter();
    let harness = parts.next()?;
    let mut within: Vec<String> = parts.collect();
    let known = |mode: &String| [RunAuth::Account, RunAuth::Api].iter().any(|known| known.as_str() == mode);
    if within.first().is_some_and(|modes| modes == MODE_HOMES) && within.get(1).is_none_or(known) {
        within.drain(..within.len().min(2));
    }
    Some((harness, within))
}

/// Whether `at`, where something a harness's settings name is written or made
/// ([`Paths::write_target`]), is the place of a harness's sign-in or its lock
/// ([`sign_ins_of`]), or is beneath one or in the folder it keeps its
/// credentials in ([`sign_in_store_of`]), in that harness's shared home or a
/// mode's ([`in_a_home`]).
///
/// One beneath it would have a folder made in the sign-in's place while nobody
/// is signed in, and no sign-in could be written there after.
///
/// Known in any letters, its folders' too, and by a name that only some disks
/// take for it, as a file of one mode's is ([`mode_file_name`]). Any other
/// file, in a folder or not, is none: a shared one may be anywhere else in the
/// home, by the sign-in's name in another folder too. Nor is a folder a sign-in
/// is in, OpenCode's store itself too, which is made for it: a file there is
/// known by [`above_a_sign_in`].
fn sign_in_place(homes: &std::path::Path, at: &std::path::Path, ends_dropped: bool) -> bool {
    let Some((harness, within)) = in_a_home(homes, at, ends_dropped) else { return false };
    let in_store = |store: PathBuf| {
        let store = opened_parts(&store, ends_dropped);
        within.len() > store.len() && within.starts_with(&store)
    };
    sign_ins_of(&harness).iter().any(|sign_in| within.starts_with(&opened_parts(sign_in, ends_dropped))) || sign_in_store_of(&harness).is_some_and(in_store)
}

/// Whether `at` is where a folder goes that a harness's sign-in or its lock is
/// in, at any depth: any harness's home itself, a mode's, a folder in one on the
/// way to a sign-in ([`sign_ins_of`]), or OpenCode's store or one on the way to
/// it ([`sign_in_store_of`]). Known as [`sign_in_place`] knows one.
///
/// A folder may be made there. A file may not be: with one there before its
/// folder is, the harness's home could not be made, nor its sign-in written.
fn above_a_sign_in(homes: &std::path::Path, at: &std::path::Path, ends_dropped: bool) -> bool {
    let Some((harness, within)) = in_a_home(homes, at, ends_dropped) else { return false };
    let on_the_way = |to: &PathBuf| opened_parts(to, ends_dropped).starts_with(&within);
    within.is_empty() || sign_ins_of(&harness).iter().chain(&sign_in_store_of(&harness)).any(on_the_way)
}

/// Why what a harness's settings name as `path` is not written or made.
fn not_a_sign_in(path: &str) -> String {
    format!("{}: what a harness's settings name is never written as its sign-in or its lock, or as another harness's, nor beneath one, nor as a file where a folder one is in goes", path.trim())
}

/// That a file may be written at `at`, which a harness's settings name as
/// `path`: it is neither the place of a harness's sign-in or its lock, its own
/// or another's, nor beneath one ([`sign_in_place`]), nor that of a folder one is
/// in ([`above_a_sign_in`]). Asked before any file its settings name is written
/// there, the one its MCP servers go in (`tools.mcp`) too.
pub(crate) fn never_a_sign_in(path: &str, at: &std::path::Path, paths: &Paths) -> Result<(), String> {
    if above_a_sign_in(&paths.homes(), at, cfg!(windows)) {
        return Err(not_a_sign_in(path));
    }
    never_a_sign_ins_folder(path, at, paths)
}

/// [`never_a_sign_in`], of a folder a harness's settings name, asked before any
/// is made ([`prepare_home`]): one that a sign-in is in may be made.
fn never_a_sign_ins_folder(path: &str, at: &std::path::Path, paths: &Paths) -> Result<(), String> {
    if sign_in_place(&paths.homes(), at, cfg!(windows)) { Err(not_a_sign_in(path)) } else { Ok(()) }
}

/// Each of `names` in `dir`, a folder of a mode's home, linked to the same
/// name in `shared` (relative to `dir`). Something the harness made there
/// meanwhile (since the names were read) is its own: kept, never a reason to
/// refuse the run.
fn link_all(dir: &std::path::Path, names: &std::collections::BTreeSet<String>, shared: &std::path::Path) -> Result<(), String> {
    for name in names {
        let at = dir.join(name);
        if !link_to(&at, &shared.join(name))? {
            warn_kept_apart(&at);
        }
    }
    Ok(())
}

/// Takes away a sign-in or its lock (`at`, a file or a link) in a mode's
/// home through the gateway. A folder in its place is left alone, warned of
/// once: never a reason to refuse the run.
fn drop_entry(at: &std::path::Path) -> Result<(), String> {
    if std::fs::symlink_metadata(at).is_ok_and(|meta| meta.is_dir() && !pill_platform::sealed_root::is_link(&meta)) {
        warn_kept_apart(at);
        return Ok(());
    }
    remove_entry(at)
}

/// A lock file Codex made at `at` in a mode's home, in place of the link
/// to `there`, its shared home's: moved there where that has none, else let
/// go. Under [`MODE_HOMES_WRITTEN`]. Whether it is to be linked again: not
/// where another run holds it, which Windows does not let be moved nor taken
/// away: that run's until one finds it let go.
fn adopt_lock(at: &std::path::Path, there: &std::path::Path) -> Result<bool, String> {
    match std::fs::symlink_metadata(there) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => match std::fs::rename(at, there) {
            #[cfg(windows)]
            Err(err) if mode_links::in_use(&err) => Ok(false),
            moved => moved.map(|()| true).map_err(|err| format!("{}: {err}", at.display())),
        },
        Err(err) => Err(format!("{}: {err}", there.display())),
        Ok(_) => let_go_lock(at),
    }
}

/// Takes away a lock file a harness made at `at`, in place of a link to its
/// shared home's. Whether it is gone: not where another run holds it, which
/// Windows does not let be taken away: that run's until one finds it let go.
fn let_go_lock(at: &std::path::Path) -> Result<bool, String> {
    match removed(at) {
        #[cfg(windows)]
        Err(err) if mode_links::in_use(&err) => Ok(false),
        removed => removed.map(|()| true).map_err(|err| format!("{}: {err}", at.display())),
    }
}

/// A harness's lock made at `lock` in its shared home where there is none.
#[cfg(windows)]
fn made_lock(lock: &std::path::Path) -> Result<(), String> {
    use pill_platform::storage::{OsStorage, PrivateStorage};
    match OsStorage.create_file_private(lock) {
        Err(err) if !lock.is_file() => Err(format!("{}: {err}", lock.display())),
        _ => Ok(()),
    }
}

/// Something a harness made in its mode home `root` at `at`, a real file
/// or folder: moved to `there` in its shared home where that has nothing of
/// the name (true: to be linked back), else kept apart and warned of once
/// (false: left as it is).
fn adopt_into_shared(at: &std::path::Path, there: &std::path::Path, root: &std::path::Path) -> Result<bool, String> {
    match std::fs::symlink_metadata(there) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            match std::fs::rename(at, there) {
                Ok(()) => {}
                // Windows moves nothing another run has open: left for a run
                // that finds it closed, never a reason to refuse this one.
                #[cfg(windows)]
                Err(err) if mode_links::in_use(&err) => {
                    tracing::info!(entry = %at.display(), "what the harness made in a mode's home is open in another run: moved into its shared home later");
                    return Ok(false);
                }
                Err(err) => return Err(format!("{}: {err}", at.display())),
            }
            tracing::info!(entry = %at.display(), home = %root.display(), "what the harness made in a mode's home was moved into its shared home and linked back");
            Ok(true)
        }
        Err(err) => Err(format!("{}: {err}", there.display())),
        Ok(_) => {
            warn_kept_apart(at);
            Ok(false)
        }
    }
}

/// Where a file of one mode's is written in that mode's home `root`: its
/// path under `{home}/`, in `root` and through no link (a link would lead it
/// to the shared home, which every mode reads).
fn mode_target(root: &std::path::Path, path: &str) -> Result<PathBuf, String> {
    let said = path.trim();
    let rest = said.strip_prefix("{home}/").ok_or_else(|| format!("{said}: a file of one mode's is written only in its home ({{home}}/…)"))?;
    let rel = std::path::Path::new(rest);
    if !rel.components().all(|part| matches!(part, std::path::Component::Normal(_))) {
        return Err(format!("{said}: not a plain path in the home"));
    }
    let at = root.join(rel);
    let mut on_the_way = root.to_path_buf();
    for part in rel.parent().into_iter().flat_map(std::path::Path::components) {
        on_the_way.push(part);
        // Refused where it is a link.
        own_dir(&on_the_way).map_err(|why| format!("{said}: {why}"))?;
    }
    Ok(at)
}

/// A folder of its own at `dir` (0700 where made), never a link: one that
/// is a link or a file is refused.
fn own_dir(dir: &std::path::Path) -> Result<(), String> {
    match std::fs::symlink_metadata(dir) {
        Ok(meta) if meta.is_dir() && !pill_platform::sealed_root::is_link(&meta) => Ok(()),
        Ok(_) => Err(format!("{}: not a folder of its own (a link or a file); a mode's home is not made through it", dir.display())),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            use pill_platform::storage::{OsStorage, PrivateStorage};
            match OsStorage.create_dir_private(dir) {
                Ok(()) => Ok(()),
                // Made there meanwhile (by another run, or loose): looked
                // at as one found, a link or a file refused.
                // Still nothing there (a parent this user may not write in):
                // the refusal as it was said.
                Err(err) if matches!(err.kind(), std::io::ErrorKind::AlreadyExists | std::io::ErrorKind::PermissionDenied) => match std::fs::symlink_metadata(dir) {
                    Ok(meta) if meta.is_dir() && !pill_platform::sealed_root::is_link(&meta) => Ok(()),
                    Err(missing) if missing.kind() == std::io::ErrorKind::NotFound => Err(format!("{}: {err}", dir.display())),
                    _ => Err(format!("{}: not a folder of its own (a link or a file); a mode's home is not made through it", dir.display())),
                },
                Err(err) => Err(format!("{}: {err}", dir.display())),
            }
        }
        Err(err) => Err(format!("{}: {err}", dir.display())),
    }
}

/// Whether there is something of the harness's own at `at`, where the
/// node's link to `shared` goes: false where there is nothing, or a link.
/// On Windows, a file's link is known by its identity
/// (`mode_links::is_own`), looked at under the grants' write lock, so no
/// grant replaces or takes away the shared sign-in meanwhile (the lock taken
/// after [`write_mode_home`]'s own, as [`adopt_account_token`] takes it).
pub(crate) fn is_own(at: &std::path::Path, shared: &std::path::Path) -> Result<bool, String> {
    #[cfg(windows)]
    {
        crate::grants::with_write_lock(|| mode_links::is_own(at, shared))
    }
    #[cfg(not(windows))]
    {
        let _ = shared;
        is_real(at)
    }
}

/// Whether there is something at `at` that is not a link (a file or a
/// folder of its own). False where there is nothing, or a link.
#[cfg(not(windows))]
fn is_real(at: &std::path::Path) -> Result<bool, String> {
    match std::fs::symlink_metadata(at) {
        Ok(meta) => Ok(!meta.file_type().is_symlink()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(format!("{}: {err}", at.display())),
    }
}

/// Whether a file is opened by its name in any letters: on Windows, and on a
/// Mac as its disk comes. On a Mac's disk that tells them apart, a sign-in in
/// other letters is held back as the one known is, and nothing else changes.
pub(crate) const ANY_CASE: bool = cfg!(any(windows, target_os = "macos"));

/// `name`, read from a folder, in the letters it is known by where it is one
/// of `known` in others (`any_case`: [`ANY_CASE`], where both open one file),
/// so what is held of a sign-in is held of it however it was written.
fn as_known<'a>(name: String, known: impl IntoIterator<Item = &'a str>, any_case: bool) -> String {
    if !any_case {
        return name;
    }
    known.into_iter().find(|known| known.eq_ignore_ascii_case(&name)).map_or(name, str::to_owned)
}

/// The names in `dir`, none where it is missing.
fn names_in(dir: &std::path::Path) -> Result<Vec<String>, String> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(format!("{}: {err}", dir.display())),
    };
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|err| format!("{}: {err}", dir.display()))?;
        names.push(entry.file_name().to_string_lossy().into_owned());
    }
    Ok(names)
}

/// Takes away a file or link at `at` (a folder in its place is refused):
/// nothing there is nothing to do.
///
/// On Windows a link to a folder is itself removed as a folder is: the link
/// alone, never what it leads to (`remove_dir`, nothing in it looked at).
pub(crate) fn remove_entry(at: &std::path::Path) -> Result<(), String> {
    removed(at).map_err(|err| format!("{}: {err}", at.display()))
}

/// [`remove_entry`], the failure as the system says it.
fn removed(at: &std::path::Path) -> std::io::Result<()> {
    #[cfg(windows)]
    let to_folder = {
        use std::os::windows::fs::MetadataExt;
        /// `FILE_ATTRIBUTE_DIRECTORY`: what the link itself is, wherever it leads.
        const DIRECTORY: u32 = 0x10;
        std::fs::symlink_metadata(at).is_ok_and(|meta| pill_platform::sealed_root::is_link(&meta) && meta.file_attributes() & DIRECTORY != 0)
    };
    #[cfg(not(windows))]
    let to_folder = false;
    let remove = || if to_folder { std::fs::remove_dir(at) } else { std::fs::remove_file(at) };
    #[cfg(windows)]
    let done = mode_links::patiently(remove);
    #[cfg(not(windows))]
    let done = remove();
    match done {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        done => done,
    }
}

/// A link at `at` leading to `target` (relative to `at`'s folder): made
/// where missing, pointed back where it leads elsewhere. Never over a file
/// or folder of its own: one there (or made there as the link was) is left
/// as it is, and false said. True once the link leads to `target`.
#[cfg(not(windows))]
fn link_to(at: &std::path::Path, target: &std::path::Path) -> Result<bool, String> {
    match std::fs::symlink_metadata(at) {
        Ok(meta) if meta.file_type().is_symlink() => {
            if std::fs::read_link(at).is_ok_and(|now| now == target) {
                return Ok(true);
            }
            remove_entry(at)?;
        }
        Ok(_) => return Ok(false),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(format!("{}: {err}", at.display())),
    }
    match symlink(target, at) {
        Ok(()) => Ok(true),
        // Made there meanwhile: the same link is as good; anything else is
        // left as it is.
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => Ok(std::fs::read_link(at).is_ok_and(|now| now == target)),
        Err(err) => Err(format!("{}: {err}", at.display())),
    }
}

/// [`link_to`] on Windows, with no symbolic link (`mode_links::link_to`):
/// where `target` is not there, no link is made, and that is no failure.
/// Under the grants' write lock, as [`is_own`] is.
#[cfg(windows)]
fn link_to(at: &std::path::Path, target: &std::path::Path) -> Result<bool, String> {
    crate::grants::with_write_lock(|| mode_links::link_to(at, target))
}

/// A link at `at`, in a thread's own home, to `to`, the same name in the
/// home it reads as (`mode_links::link_apart`). Under the grants' write
/// lock, as [`is_own`] is.
#[cfg(windows)]
pub(crate) fn link_apart(at: &std::path::Path, to: &std::path::Path) -> Result<bool, String> {
    crate::grants::with_write_lock(|| mode_links::link_apart(at, to))
}

/// Every hard link the node made to the shared file `shared` of the
/// harness's `home`, where that is a sign-in: its account's mode home's
/// ([`account_link`]) and those of the threads' own homes over it
/// ([`harness_tools::sign_in_links`]). With them, why any could not be
/// looked for.
#[cfg(any(windows, test))]
pub(crate) fn sign_in_links(paths: &Paths, home: &std::path::Path, shared: &std::path::Path) -> (Vec<PathBuf>, Vec<String>) {
    let Some(sign_in) = sign_in_of(home, shared) else { return (Vec::new(), Vec::new()) };
    let (mut links, mut failed) = harness_tools::sign_in_links(paths, home, shared, &sign_in);
    match account_link(home, &sign_in) {
        Ok(at) => links.extend(at),
        Err(why) => failed.push(why),
    }
    (links, failed)
}

/// Which sign-in of the harness's `home` the file `shared` is, by its path
/// there; none where it is no sign-in.
pub(crate) fn sign_in_of(home: &std::path::Path, shared: &std::path::Path) -> Option<PathBuf> {
    // The home's own path too: a grant's note keeps the path it was written
    // under.
    let (within, shared) = (any_case_parts(home), any_case_parts(shared));
    let rel = shared.strip_prefix(within.as_slice())?;
    [PathBuf::from(CODEX_SIGN_IN[0]), std::path::Path::new(ANTIGRAVITY_ACP).join(ANTIGRAVITY_TOKEN), PathBuf::from(crate::grants::MUSE_AUTH)].into_iter().find(|sign_in| any_case_parts(sign_in) == rel)
}

/// `path` a part at a time, in lower case: Windows opens one file by a name
/// in any letters (not ASCII's alone), its folders apart by `\` or `/`, its
/// drive or share named plainly or as the system resolves it (`\\?\C:\`,
/// `\\?\UNC\server\share`).
fn any_case_parts(path: &std::path::Path) -> Vec<std::ffi::OsString> {
    use std::path::{Component, Prefix};
    let folded = |part: &std::ffi::OsStr| part.to_str().map_or_else(|| part.to_ascii_lowercase(), |part| part.to_lowercase().into());
    path.components()
        .map(|part| match part {
            Component::Prefix(prefix) => match prefix.kind() {
                Prefix::Disk(drive) | Prefix::VerbatimDisk(drive) => format!("{}:", char::from(drive.to_ascii_lowercase())).into(),
                Prefix::UNC(server, share) | Prefix::VerbatimUNC(server, share) => {
                    let mut named = std::ffi::OsString::from(r"\\");
                    named.push(folded(server));
                    named.push(r"\");
                    named.push(folded(share));
                    named
                }
                _ => folded(prefix.as_os_str()),
            },
            part => folded(part.as_os_str()),
        })
        .collect()
}

/// Where the home of `home`'s runs on their own account has its link to the
/// shared sign-in `sign_in` (its path in `home`), if that home is made: its
/// folders its own, never links. An error where that could not be looked at.
#[cfg(any(windows, test))]
fn account_link(home: &std::path::Path, sign_in: &std::path::Path) -> Result<Option<PathBuf>, String> {
    harness_tools::in_real_folders(home.join(MODE_HOMES), &std::path::Path::new(RunAuth::Account.as_str()).join(sign_in))
}

/// Runs `replace`, which puts another file in the place of `shared`, a file
/// of the harness's `home`. A mode's home reads a shared sign-in through a
/// symbolic link, which leads to the new one at once; on Windows its hard
/// link, and that of each thread's own home, is pointed at the new one here
/// (`mode_links::replacing`), so a harness already running never goes on
/// with the one before. Under the grants' write lock where `shared` is a
/// sign-in.
pub(crate) fn replace_shared<T>(paths: &Paths, home: &std::path::Path, shared: &std::path::Path, replace: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    #[cfg(windows)]
    {
        let (links, failed) = sign_in_links(paths, home, shared);
        for why in failed {
            tracing::warn!("a sign-in's links could not all be looked for: one from before may be left until its thread's next run: {why}");
        }
        mode_links::replacing(&links, shared, replace)
    }
    #[cfg(not(windows))]
    {
        let _ = (paths, home, shared);
        replace()
    }
}

/// Before `shared`, a file of the harness's `home`, is taken away: a mode's
/// home's symbolic link to it then leads nowhere; on Windows its hard link,
/// and that of each thread's own home, which would keep a sign-in that was
/// taken back, is taken away here (`mode_links::withdraw`): every one that
/// can be, whatever comes of another. An error where one is left, or could
/// not be looked for. Under the grants' write lock.
pub(crate) fn unlink_shared(paths: &Paths, home: &std::path::Path, shared: &std::path::Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        let (links, mut failed) = sign_in_links(paths, home, shared);
        failed.extend(links.iter().filter_map(|at| mode_links::withdraw(at, shared).err()));
        if failed.is_empty() { Ok(()) } else { Err(failed.join("; ")) }
    }
    #[cfg(not(windows))]
    {
        let _ = (paths, home, shared);
        Ok(())
    }
}

/// Once a sign-in taken back is replaced by the one before it: an error
/// where a link to the one taken back is left in a home ([`replace_shared`]
/// only says so in the log), or could not be looked for, so the take-back
/// is tried again. Windows' alone. Under the grants' write lock.
pub(crate) fn none_left_of_before(paths: &Paths, home: &std::path::Path, shared: &std::path::Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        let (links, mut failed) = sign_in_links(paths, home, shared);
        failed.extend(links.iter().filter(|at| mode_links::is_old(at, shared)).map(|at| format!("{}: still the sign-in that was taken back", at.display())));
        if failed.is_empty() { Ok(()) } else { Err(failed.join("; ")) }
    }
    #[cfg(not(windows))]
    {
        let _ = (paths, home, shared);
        Ok(())
    }
}

/// Once a sign-in was taken back and `shared` put back (or away), a link to
/// the one taken back still in a home ([`none_left_of_before`],
/// [`unlink_shared`]): looked for again, and pointed at `shared` as it is
/// now, or taken away where there is none. `shared` itself, by now the
/// person's own to change, is never written nor taken away. An error where
/// one is left still. Windows' alone. Under the grants' write lock.
pub(crate) fn clear_old_links(paths: &Paths, home: &std::path::Path, shared: &std::path::Path) -> Result<(), String> {
    match std::fs::symlink_metadata(shared) {
        Ok(_) => replace_shared(paths, home, shared, || Ok(())).and_then(|()| none_left_of_before(paths, home, shared)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => unlink_shared(paths, home, shared),
        Err(err) => Err(format!("{}: {err}", shared.display())),
    }
}

/// A sign-in agy wrote of its own at `at` (a file, where a link to the
/// grants' shared one of `harness`, `<home>/.gemini/antigravity-acp/acp_token.json`,
/// was: in its account's mode home, or a thread's own home over it), as it
/// does when it renews the sign-in it reads (B126 P2-2):
/// [`adopt_account_token`] of Antigravity's. Gives whether it was kept.
/// Blocking.
pub(crate) fn adopt_antigravity_token(paths: &Paths, harness: &str, at: &std::path::Path) -> Result<bool, String> {
    adopt_account_token(paths, harness, &format!("{ANTIGRAVITY_ACP}/{ANTIGRAVITY_TOKEN}"), at)
}

/// A sign-in Muse wrote of its own at `at` (a file, where a link to the
/// grants' shared one of `harness`, `<home>/xdg/config/muse/auth.json`, was:
/// in its account's mode home, or a thread's own configuration folder over
/// it), as it does with a key it mints: [`adopt_account_token`] of Muse's.
/// Gives whether it was kept. Blocking.
pub(crate) fn adopt_muse_token(paths: &Paths, harness: &str, at: &std::path::Path) -> Result<bool, String> {
    adopt_account_token(paths, harness, crate::grants::MUSE_AUTH, at)
}

/// The lock Muse takes to write its sign-in, made of its own at `at` (where a
/// thread's own configuration folder has its link): let go, so the link is
/// made again. Never moved to the shared home, whether that has one or not:
/// another Muse may make the shared one and take it at any moment, and a file
/// moved over it would leave two of them each holding a lock of its own. It
/// holds nothing to keep, and the next Muse to take it makes the shared one
/// through the links (on Windows [`link_muse_mode_home`] does). Nothing to do
/// where `at` is no file of its own, or is the shared one itself, reached
/// through a link on the way. Blocking.
pub(crate) fn let_go_muse_lock(paths: &Paths, harness: &str, at: &std::path::Path) -> Result<(), String> {
    let shared_dir = paths.harness_home(harness)?.join(MUSE_CONFIG_DIR);
    let there = shared_dir.join(MUSE_SIGN_IN[1]);
    let real_dir = |dir: Option<&std::path::Path>| dir.and_then(|dir| std::fs::canonicalize(dir).ok());
    if real_dir(at.parent()).is_some_and(|dir| Some(dir) == real_dir(Some(&shared_dir))) || !std::fs::symlink_metadata(at).is_ok_and(|meta| meta.is_file()) || !is_own(at, &there)? {
        return Ok(());
    }
    let_go_lock(at).map(drop)
}

/// A sign-in a harness wrote of its own at `at` (a file, where a link to
/// the grants' shared one of `harness`, `<home>/<shared_rel>`, was), as
/// agy does when it renews the sign-in it reads (B126 P2-2), an older
/// Codex might in place of its `auth.json` link, and Muse does with a key
/// it mints. Moved onto the shared one (0600) where it is the newer (or
/// there is none) and no grant only the hub renews is held
/// ([`crate::grants::holds_non_renewable_grant`]), nor may a copy of one
/// taken back be left ([`crate::grants::copies_left`], looked for once more
/// first), nor is it a copy of the hub's, by its own words or as one taken
/// back before ([`crate::grants::is_taken_back`]); else let go. A shared one
/// a take-back put back is as old as it was before the grant, so one made
/// since is the newer.
/// Under the grants' write lock, so no grant lands between the look and the move: taken
/// after [`write_mode_home`]'s own, never the other way round. Nothing to
/// do where `at` is not a file, or is in the shared one's own folder. Gives whether
/// it was kept. Blocking.
pub(crate) fn adopt_account_token(paths: &Paths, harness: &str, shared_rel: &str, at: &std::path::Path) -> Result<bool, String> {
    use pill_platform::storage::{OsStorage, PrivateStorage};
    let home = paths.harness_home(harness)?;
    let shared = home.join(shared_rel);
    let shared_dir = shared.parent().map(std::path::Path::to_path_buf).unwrap_or_else(|| home.clone());
    // Never the shared one itself, reached through a link on the way.
    let real_dir = |dir: Option<&std::path::Path>| dir.and_then(|dir| std::fs::canonicalize(dir).ok());
    if real_dir(at.parent()).is_some_and(|dir| Some(dir) == real_dir(Some(&shared_dir))) {
        return Ok(false);
    }
    crate::grants::with_write_lock(|| {
        // Copies and links a take-back left: tried again, so one let go
        // since holds back no sign-in of the harness's own. `at` may go
        // with them: looked at only now.
        crate::grants::retry_pending_cleanup(paths, harness);
        // The node's own link, by now: a hard link is told from a file of
        // the harness's own only while no grant can be written.
        #[cfg(windows)]
        if !mode_links::is_own(at, &shared)? {
            return Ok(false);
        }
        let meta = match std::fs::symlink_metadata(at) {
            Ok(meta) if meta.is_file() => meta,
            Ok(_) => return Ok(false),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(err) => return Err(format!("{}: {err}", at.display())),
        };
        // A copy of a grant of the hub's its harness never renews
        // (Antigravity's lease, Codex's): never the shared sign-in, whatever
        // is held now. Muse's own words for a key say nothing of whose it is:
        // it, and Codex's, are known by what was taken back too.
        let hubs: Option<fn(&str) -> bool> = match shared_rel {
            rel if rel.ends_with(ANTIGRAVITY_TOKEN) => Some(is_lease_copy),
            rel if rel == CODEX_SIGN_IN[0] => Some(crate::grants::is_codex_grant_copy),
            _ => None,
        };
        let text = std::fs::read_to_string(at).unwrap_or_default();
        if hubs.is_some_and(|hubs| hubs(&text)) || crate::grants::is_taken_back(paths, harness, &text) {
            tracing::info!(at = %at.display(), "a copy of a grant of the hub's left over the harness's link: let go");
            remove_entry(at)?;
            return Ok(false);
        }
        let theirs = match std::fs::symlink_metadata(&shared) {
            Ok(now) => now.modified().ok(),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
            Err(err) => return Err(format!("{}: {err}", shared.display())),
        };
        let newer = match (meta.modified().ok(), theirs) {
            (Some(mine), Some(theirs)) => mine > theirs,
            (_, None) => true,
            (None, Some(_)) => false,
        };
        if !newer || crate::grants::holds_non_renewable_grant(paths, harness) || crate::grants::copies_left(paths, harness) {
            tracing::info!(at = %at.display(), "a sign-in the harness wrote of its own over its link, older than the shared one, under a grant only the hub renews or maybe one taken back: let go");
            remove_entry(at)?;
            return Ok(false);
        }
        OsStorage.make_file_private(at).map_err(|err| format!("{}: {err}", at.display()))?;
        private_dir(&shared_dir)?;
        // Every other home that links the one before is given this one.
        if replace_shared(paths, &home, &shared, || std::fs::rename(at, &shared).map_err(|err| err.to_string())).is_err() {
            // Another disk: written beside the shared one and moved onto it.
            let body = std::fs::read_to_string(at).map_err(|err| format!("{}: {err}", at.display()))?;
            crate::grants::write_private(paths, &home, &shared, &body)?;
            // Kept by now: on Windows one still open here is let go by a
            // later run, never a reason to refuse this one.
            match remove_entry(at) {
                Err(why) if cfg!(windows) => tracing::info!("a sign-in kept as the shared one is still open where it was written: left there for now: {why}"),
                removed => removed?,
            }
        }
        tracing::info!(at = %at.display(), to = %shared.display(), "a sign-in the harness renewed over its link: kept as the shared one");
        Ok(true)
    })
}

/// Whether an Antigravity `acp_token.json` is a lease of the hub's, never
/// a sign-in Antigravity renews: written with its proxy's expiry
/// ([`crate::antigravity_ccpa_proxy::SENTINEL_EXPIRY`]), with no refresh
/// token, or with a relay's (`pill-relay-…`). One that is not a JSON
/// object says nothing of it.
fn is_lease_copy(text: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(text).is_ok_and(|token| token.is_object() && is_lease(&token))
}

/// [`is_lease_copy`], of what the file holds.
pub(crate) fn is_lease(token: &serde_json::Value) -> bool {
    let refresh = token["refresh_token"].as_str().map(str::trim).unwrap_or_default();
    token["expiry"].as_str() == Some(crate::antigravity_ccpa_proxy::SENTINEL_EXPIRY) || refresh.is_empty() || refresh.starts_with("pill-relay-")
}

/// Something a harness made in a mode's home that its shared home has too:
/// both kept as they are, nothing taken away, and said once.
fn warn_kept_apart(at: &std::path::Path) {
    static WARNED: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());
    let mut warned = WARNED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if !warned.iter().any(|seen| seen == at) {
        warned.push(at.to_path_buf());
        tracing::warn!(entry = %at.display(), "a mode's home holds something of its own that its shared home has too: both are kept as they are, and that mode reads its own");
    }
}

/// Make the harness's own folder inside the node's, and the folders its
/// settings name in it, for this person alone (0700), before it runs;
/// Antigravity's shared default command folder read-only (0500, see
/// [`ANTIGRAVITY_CLI_SKILLS`]) unless its skills are written there. With
/// `XDG_CONFIG_HOME` moved into it, the person's own git settings are linked
/// in, so the agent's git reads them as before (`<config>/git ->
/// ~/.config/git`, only read through). A harness whose settings name no
/// home still gets its folder, and a warning: it keeps its files wherever it
/// does by itself.
///
/// A folder they name, or an `XDG_CONFIG_HOME`, in the place of a harness's
/// sign-in or its lock, or beneath one ([`never_a_sign_ins_folder`]), is an error before
/// anything is made: this runs before a sign-in too, which could not be written
/// where a folder is.
pub fn prepare_home(harness: &HarnessSettings, paths: &Paths) -> Result<PathBuf, String> {
    let homes = paths.homes();
    let home = paths.harness_home(&harness.harness)?;
    paths.inside(&home)?;
    let in_home = |dir: &str| format!("{{home}}/{}", dir.trim_start_matches('/'));
    if let Some(spec) = &harness.home {
        // One with no place to be made is refused in its turn below.
        for path in spec.dirs.iter().map(|dir| in_home(dir)).chain(spec.env.get("XDG_CONFIG_HOME").cloned()) {
            if let Ok(at) = paths.write_target(&harness.harness, &path) {
                never_a_sign_ins_folder(&path, &at, paths)?;
            }
        }
    }
    private_dir(&homes)?;
    private_dir(&home)?;
    let Some(spec) = &harness.home else {
        warn_once(&harness.harness);
        return Ok(home);
    };
    let cli_skills = (pill_proto::api::harness_id(&harness.harness) == "antigravity")
        .then(|| paths.write_target(&harness.harness, &format!("{{home}}/{ANTIGRAVITY_CLI_SKILLS}")).ok())
        .flatten();
    for dir in &spec.dirs {
        let at = paths.write_target(&harness.harness, &in_home(dir))?;
        if cli_skills.as_ref() == Some(&at) {
            // Written in only where the node's skills go there.
            dir_with_mode(&at, if skills_written_in(harness, paths, &at) { 0o700 } else { 0o500 })?;
        } else {
            private_dir(&at)?;
        }
    }
    if cli_skills.is_some() {
        for sessions in ANTIGRAVITY_CLI_SESSIONS {
            private_dir(&paths.write_target(&harness.harness, &format!("{{home}}/{sessions}"))?)?;
        }
    }
    if let Some(config) = spec.env.get("XDG_CONFIG_HOME") {
        // The folder is checked; the link in it leads to the person's own
        // git settings by design, and is never written through.
        let link = paths.write_target(&harness.harness, config)?.join("git");
        // Part by part: a junction names its target as Windows writes it.
        let theirs = paths.real_home.join(".config").join("git");
        if !paths.real_home.as_os_str().is_empty() && theirs.is_dir() && link.symlink_metadata().is_err() {
            if let Some(dir) = link.parent() {
                private_dir(dir)?;
            }
            match symlink(&theirs, &link) {
                Ok(()) => {}
                // Made meanwhile by another run preparing the same home.
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {}
                #[cfg(windows)]
                Err(err) => warn_no_git_settings(&link, &err.to_string()),
                #[cfg(not(windows))]
                Err(err) => return Err(format!("{}: {err}", link.display())),
            }
        }
        // A link this process may not follow would fail the agent's every
        // git command: better none, and git without the person's settings.
        #[cfg(windows)]
        if let Err(why) = mode_links::followed(&link) {
            warn_no_git_settings(&link, &why);
            if link.symlink_metadata().is_ok_and(|meta| pill_platform::sealed_root::is_link(&meta)) {
                remove_entry(&link)?;
            }
        }
    }
    Ok(home)
}

/// The person's own git settings could not be linked into a harness's home:
/// said once for each, and never a reason to refuse a run.
#[cfg(windows)]
fn warn_no_git_settings(link: &std::path::Path, why: &str) {
    static WARNED: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());
    let mut warned = WARNED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if !warned.iter().any(|seen| seen == link) {
        warned.push(link.to_path_buf());
        tracing::warn!(at = %link.display(), "git runs without the person's own settings here: they could not be linked: {why}");
    }
}

/// A folder made for this person alone, with every folder on the way made
/// the same.
fn private_dir(dir: &std::path::Path) -> Result<(), String> {
    use pill_platform::storage::{OsStorage, PrivateStorage};
    if !dir.is_dir() {
        OsStorage.create_dir_all_private(dir).map_err(|err| format!("{}: {err}", dir.display()))?;
        OsStorage.make_dir_private(dir).map_err(|err| format!("{}: {err}", dir.display()))?;
    }
    Ok(())
}

/// A symbolic link at `at` leading to `target`; on Windows, where making one
/// takes Developer Mode or the privilege, a junction to the folder `target`,
/// which takes neither.
fn symlink(target: &std::path::Path, at: &std::path::Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, at)
    }
    #[cfg(windows)]
    {
        mode_links::junction(target, at)
    }
}

/// A folder made as [`private_dir`] makes one (every folder on the way
/// 0700), then given `mode` whatever it had: 0500 is one this person may
/// read and enter but not write in, and one made writable before (by an
/// earlier node, or by hand) is made read-only again. What it holds is
/// left as it is. A link in its place (to a folder in the node's, as
/// `write_target` lets through) is left as it is too: the folder it leads
/// to is not this one to change. Read-only binds only an owner who is not
/// root; [`unseal_homes`] gives the write back before the node's folder is
/// removed.
///
/// On Windows a folder has no mode: it is made owner-only
/// ([`private_dir`]) and left writable by its owner.
fn dir_with_mode(dir: &std::path::Path, mode: u32) -> Result<(), String> {
    private_dir(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let meta = std::fs::symlink_metadata(dir).map_err(|err| format!("{}: {err}", dir.display()))?;
        if !meta.is_dir() {
            return Ok(());
        }
        if meta.permissions().mode() & 0o777 != mode {
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(mode)).map_err(|err| format!("{}: {err}", dir.display()))?;
        }
    }
    #[cfg(not(unix))]
    let _ = mode;
    Ok(())
}

/// Give the read-only folders the node makes in its harnesses' homes
/// ([`ANTIGRAVITY_CLI_SKILLS`]) their owner's write back (0700), so the
/// node's folder (`data`) can be removed whole: what a folder holds can
/// only be removed by one who may write in it. A folder that is missing,
/// or that is reached through a link anywhere on the way, is passed over:
/// only real folders inside `data` are changed, never what a link leads to.
#[cfg(unix)]
pub fn unseal_homes(data: &std::path::Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let real_dir = |path: &std::path::Path| std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir());
    let homes = Paths::new(data).homes();
    if !real_dir(&homes) {
        return Ok(());
    }
    for entry in std::fs::read_dir(&homes).map_err(|err| format!("{}: {err}", homes.display()))? {
        let mut at = entry.map_err(|err| format!("{}: {err}", homes.display()))?.path();
        let mut real = real_dir(&at);
        for part in std::path::Path::new(ANTIGRAVITY_CLI_SKILLS).components() {
            at.push(part);
            real = real && real_dir(&at);
        }
        if !real {
            continue;
        }
        let mode = std::fs::symlink_metadata(&at).map_err(|err| format!("{}: {err}", at.display()))?.permissions().mode();
        if mode & 0o200 == 0 {
            std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o700)).map_err(|err| format!("{}: {err}", at.display()))?;
        }
    }
    Ok(())
}

/// [`unseal_homes`] where nothing is made read-only ([`dir_with_mode`] on
/// Windows): nothing to do.
#[cfg(not(unix))]
pub fn unseal_homes(_data: &std::path::Path) -> Result<(), String> {
    Ok(())
}

/// Whether `harness`'s skills (`tools.skills`) are written in `dir` or a
/// folder in it: such a folder is never made read-only. The paths are
/// matched as written (both through `write_target`, links not followed,
/// letter case kept), so a `tools.skills` that reaches the folder through
/// a link or in other letter case is not seen as in it.
fn skills_written_in(harness: &HarnessSettings, paths: &Paths, dir: &std::path::Path) -> bool {
    let skills = harness.tools.as_ref().and_then(|tools| tools.skills.as_deref());
    skills.and_then(|skills| paths.write_target(&harness.harness, skills).ok()).is_some_and(|skills| skills.starts_with(dir))
}

fn warn_once(harness: &str) {
    static WARNED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    let mut warned = WARNED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if !warned.iter().any(|name| name == harness) {
        warned.push(harness.to_owned());
        tracing::warn!(harness = %harness, "its settings name no home: it gets a folder in the node's, but nothing tells it to keep its files there");
    }
}

/// Write every harness's settings files, leaving alone a file that already
/// reads as it should, and put the node's MCP servers and skills where each
/// harness reads them ([`harness_tools`]). Called when settings arrive
/// (`only` none) and again before a run of `only`'s harness in its mode.
///
/// A file of one mode alone ([`mode_file`]) is written only for a run in
/// that mode, never when settings arrive: two runs of one harness in
/// different modes would take turns writing it under each other.
/// Antigravity's are written in the home of each mode
/// ([`prepare_mode_home`]), never the shared one: before a run, its
/// mode's; when settings arrive, each one made already.
///
/// A file is written only in the node's folder ([`Paths::write_target`]).
/// Before a run of `only`, anything of its own that cannot be written (a
/// place that cannot be filled in, a file that would land anywhere else)
/// stops the run. When settings arrive for every harness, each harness is
/// written on its own: what one cannot write is left out and warned of, and
/// the others are written all the same. One harness whose settings are not
/// complete (no default model named, say) never keeps the others' files,
/// and the homes they tell their harness of, from being written.
pub fn write_files(settings: &Settings, only: Option<(&str, RunAuth)>, paths: &Paths) -> Result<usize, String> {
    let tools = Tools::of(settings);
    let targets = harness_tools::targets(settings);
    let mut written = 0;
    for harness in settings.harnesses.iter().filter(|entry| only.is_none_or(|(name, _)| name == entry.harness)) {
        let mode = only.map(|(_, mode)| mode);
        let files = match mode {
            Some(mode) if !has_mode_homes(harness) => files_of(harness, mode),
            _ => shared_files(harness),
        };
        let wrote = write_harness(settings, harness, &files, only.is_some(), &tools, &targets, paths).and_then(|(count, left_out)| {
            if !has_mode_homes(harness) {
                return Ok((count, left_out));
            }
            // No shared `opencode.json`, even before either mode's first
            // run: OpenCode would merge it under the mode's own.
            if mode_home_kind(harness) == Some(ModeHomeKind::OpenCode) {
                let _one = MODE_HOMES_WRITTEN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                retire_shared_opencode_config(harness, &paths.harness_home(&harness.harness)?, paths)?;
            }
            // Before a run, its mode's home; when settings arrive, each
            // mode's home there is (one never run in is left for its first
            // run).
            let modes = match mode {
                Some(mode) => vec![mode],
                None => [RunAuth::Account, RunAuth::Api].into_iter().filter(|mode| mode_home(paths, &harness.harness, *mode).is_ok_and(|home| home.is_dir())).collect(),
            };
            let mut count = count;
            let takes = TakesSwitch::default();
            for mode in modes {
                count += write_mode_home(settings, harness, mode, &tools, &targets, paths, &takes)?.1;
            }
            Ok((count, left_out))
        });
        match wrote {
            Ok((count, left_out)) => {
                written += count;
                if !left_out.is_empty() {
                    tracing::warn!(harness = %harness.harness, left_out = left_out.len(), "settings not all written: {}", left_out.join("; "));
                }
            }
            Err(why) if only.is_none() => {
                tracing::warn!(harness = %harness.harness, "settings not written: {why}");
            }
            Err(why) => return Err(why),
        }
    }
    Ok(written)
}

/// Write `harness`'s files as it has them on its own account, whatever its
/// last turn here ran on: before it signs in to that account, so the
/// sign-in reads its account's settings, never those of its runs through
/// the gateway. Strict, as before a run. Gives how many were written.
///
/// OpenCode's `opencode.json` is written in its account's mode home
/// ([`prepare_mode_home`]), the one [`home_env`] names to a sign-in: never
/// in its shared home.
///
/// Codex's and Muse's are written in the shared home, where their sign-in
/// is: a table with a file that their mode homes refuse is refused here too,
/// before anything is written ([`check_mode_files`]). So is Antigravity's.
pub fn write_account_files(settings: &Settings, harness: &str, paths: &Paths) -> Result<usize, String> {
    let Some(table) = settings.harnesses.iter().find(|entry| entry.harness == harness) else { return Ok(0) };
    check_mode_files(table, cfg!(windows))?;
    let files = files_in(table, table.account.as_ref());
    let (tools, targets) = (Tools::of(settings), harness_tools::targets(settings));
    if mode_home_kind(table) == Some(ModeHomeKind::OpenCode) {
        let shared: Vec<&SettingsFile> = files.into_iter().filter(|file| !mode_file(table, file)).collect();
        let (written, _) = write_harness(settings, table, &shared, true, &tools, &targets, paths)?;
        let (_, in_mode) = write_mode_home(settings, table, RunAuth::Account, &tools, &targets, paths, &TakesSwitch::default())?;
        return Ok(written + in_mode);
    }
    write_harness(settings, table, &files, true, &tools, &targets, paths).map(|(written, _)| written)
}

/// Write one harness's settings files (`files`, as its mode has them). `strict` (before a run of it):
/// anything that cannot be written is an error. Otherwise a file that cannot
/// be is warned of and left out, and the rest are written. Gives how many
/// files were written and why each one left out was.
///
/// One in the place of a harness's sign-in or its lock, its own or another's,
/// beneath one, or where a folder one is in goes ([`never_a_sign_in`]), cannot
/// be: `strict`, that is an error before anything is written.
fn write_harness(
    settings: &Settings,
    harness: &HarnessSettings,
    files: &[&SettingsFile],
    strict: bool,
    tools: &Tools,
    targets: &[(String, harness_tools::Target)],
    paths: &Paths,
) -> Result<(usize, Vec<String>), String> {
    let home = match paths.harness_home(&harness.harness) {
        Ok(home) => home,
        Err(why) if !strict => {
            tracing::warn!(harness = %harness.harness, "settings not written: {why}");
            return Ok((0, Vec::new()));
        }
        Err(why) => return Err(why),
    };
    let never_a_sign_in =
        |file: &SettingsFile, at: &std::path::Path| never_a_sign_in(&file.path, at, paths).map_err(|why| format!("{}'s settings: {why}", harness.harness));
    if strict {
        // One with no place to be written is refused in its turn below.
        for file in files {
            if let Ok(at) = paths.write_target(&harness.harness, &file.path) {
                never_a_sign_in(file, &at)?;
            }
        }
    }
    // The folders it is written in are this person's alone, however the
    // harness's first file reaches them.
    if !files.is_empty() || harness.tools.is_some() {
        paths.inside(&home).and_then(|()| private_dir(&paths.homes())).and_then(|()| private_dir(&home))?;
    }
    let fill = file_fill(settings, harness, tools, &home, paths);
    let mut written = 0;
    let mut left_out = Vec::new();
    let takes_switch = TakesSwitch::default().in_files(harness, files);
    for file in files {
        let one = || -> Result<bool, String> {
            let path = match paths.write_target(&harness.harness, &file.path) {
                Ok(path) => path,
                Err(why) if !strict => {
                    tracing::warn!(harness = %harness.harness, file = %file.path, "not written: {why}");
                    return Ok(false);
                }
                Err(why) => return Err(format!("{}'s settings: {why}", harness.harness)),
            };
            never_a_sign_in(file, &path)?;
            let body = render_file(harness, file, &fill, targets, &path, takes_switch)?;
            if std::fs::read_to_string(&path).is_ok_and(|now| now == body) {
                return Ok(false);
            }
            harness_tools::write_whole(&paths.data, &path, &body)?;
            Ok(true)
        };
        match one() {
            Ok(true) => written += 1,
            Ok(false) => {}
            Err(why) if !strict => left_out.push(why),
            Err(why) => return Err(why),
        }
    }
    // A file of a mode's home alone is never the shared home's: the node's
    // MCP servers go in it as each mode's is written ([`write_mode_home`]),
    // never in a shared one under its path. Nor is OpenCode's shipped place
    // for its settings where they name another: the shared one there is
    // taken away ([`retire_shared_opencode_config`]), and the servers go in
    // the one they name ([`mcp_path`]).
    let mut in_files: Vec<String> = files.iter().map(|file| file.path.clone()).collect();
    in_files.extend(mode_file_paths(harness));
    if mode_home_kind(harness) == Some(ModeHomeKind::OpenCode) {
        in_files.extend([OPENCODE_CONFIG, opencode_config_of(harness)].map(str::to_owned));
    }
    harness_tools::apply(settings, harness, &in_files, paths, strict);
    Ok((written, left_out))
}

/// What a file of `harness`'s written in `home` (its shared home, or a
/// mode's) is filled with: the gateway's address and the harness's default
/// model, never a thread's token or model, nor one provider's models.
fn file_fill<'a>(settings: &'a Settings, harness: &'a HarnessSettings, tools: &'a Tools, home: &std::path::Path, paths: &Paths) -> Fill<'a> {
    let model = harness.models.get("default").map(String::as_str);
    Fill {
        address: settings.address.as_deref().unwrap_or_default(),
        // A file is every thread's: no one provider's models, and no
        // thread's key.
        api_models: String::new(),
        tools_at: None,
        tools_key: None,
        token: None,
        model,
        format: format_of(settings, model),
        models: &harness.models,
        tools,
        home: Some(home.to_string_lossy().into_owned()),
        data: Some(paths.data.to_string_lossy().into_owned()),
    }
}

/// The file `harness` reads MCP servers from, as its settings name its path
/// (`tools.mcp`). For OpenCode, its shipped place stands for the file it
/// reads its settings from ([`opencode_config`]): settings that name another
/// there need not name it again here.
fn mcp_path<'a>(harness: &'a HarnessSettings, mcp: &'a pill_proto::wire::McpFile) -> &'a str {
    let path = mcp.path.trim();
    if mode_home_kind(harness) == Some(ModeHomeKind::OpenCode) && path == OPENCODE_CONFIG { opencode_config_of(harness) } else { path }
}

/// The body of `file`, one of `harness`'s, as it is written at `place`
/// (in its shared home or a mode's): filled in (`fill`), the node's MCP
/// servers merged in where it is the file the harness reads them from,
/// and its background compaction switched as the member says where the
/// harness installed here knows the switch (`takes_switch`, from
/// [`TakesSwitch::in_files`]). The same for the shared home
/// ([`write_harness`]) and a mode's ([`write_mode_home`]), so neither reads
/// otherwise (B126 Review 1 M1).
fn render_file(
    harness: &HarnessSettings,
    file: &SettingsFile,
    fill: &Fill<'_>,
    targets: &[(String, harness_tools::Target)],
    place: &std::path::Path,
    takes_switch: bool,
) -> Result<String, String> {
    let mut body = fill.fill(&file.body).map_err(|why| format!("{}: {why}", file.path))?;
    // The file the harness reads MCP servers from is one of these: they go
    // in as it is written, so it still reads right after. What is warned of
    // there is kept by where the file is, never by its path as the settings
    // name it: two harnesses naming the same `{home}/…` never take turns
    // clearing each other's warning.
    // Never for a harness given them with each run (Claude Code, Muse Code).
    if let Some(mcp) = harness.tools.as_ref().and_then(|tools| tools.mcp.as_ref()).filter(|mcp| mcp_path(harness, mcp) == file.path.trim() && !harness_tools::servers_given_by_run(&harness.harness)) {
        let place = place.display().to_string();
        body = harness_tools::merge_written(mcp, &body, &harness_tools::shaped_for(&harness.harness, mcp, targets), &Default::default(), &place)
            .map(|(body, _)| body)
            .map_err(|why| format!("{}: {why}", file.path))?;
    }
    // Whether it compacts in the background is the member's word on the
    // harness (on by default where it can), said in the file the harness
    // reads it from, whatever the body held, unless the one installed here
    // would refuse the switch. So is whether it runs Code Mode.
    let body = if takes_switch { with_background_compaction(harness, &file.path, body) } else { body };
    Ok(with_code_mode(harness, &file.path, body))
}

/// `body`, the file at `path` (as `harness`'s settings name it) written for
/// its runs in `mode`, with the providers OpenCode may use there where it is
/// the file OpenCode reads its settings from ([`opencode_config`]); any
/// other file as it is.
///
/// OpenCode keeps every sign-in in its data folder, which both its modes
/// share, and offers each run all the providers signed in there. So through
/// the gateway `enabled_providers` names the gateway's alone, whatever this
/// file's settings say: they may be a row saved since the hub last started, or
/// an older hub's. OpenCode (2.3.1 and 2.6.7) reads that list as policies and
/// has the file's own `experimental.policies` and `policies`, in that order,
/// rule after it, so what they allow is kept to the gateway's too
/// ([`gateway_policies`]). An error where the body is no JSON object, or
/// either of those no list of rules: the run could have every provider.
///
/// Its other files cannot let one back in either: the first of its config
/// layers that rules on a provider decides, a project's config and a run's
/// `OPENCODE_CONFIG_CONTENT` come after this file, and its global folder,
/// which comes before, says the same list ([`link_opencode_config_dir`]). What
/// still comes before both is the machine's managed config and that of an
/// organization its account is signed in to.
///
/// On its account the gateway's list is taken out where the settings have
/// the one file for both modes: its own providers are what it runs on.
fn with_mode_providers(harness: &HarnessSettings, mode: RunAuth, path: &str, body: String) -> Result<String, String> {
    const KEY: &str = "enabled_providers";
    if !is_opencode_config(harness, path) {
        return Ok(body);
    }
    let gateways = serde_json::json!(OPENCODE_GATEWAY_PROVIDERS);
    let doc = serde_json::from_str::<serde_json::Map<String, Value>>(&body);
    let said = match (doc, mode) {
        (Ok(doc), _) => doc,
        (Err(_), RunAuth::Account) => return Ok(body),
        (Err(err), RunAuth::Api) => return Err(format!("{path}: not a JSON object, so OpenCode cannot be kept to Pill's gateway: {err}")),
    };
    let mut doc = said.clone();
    match mode {
        RunAuth::Api => {
            doc.insert(KEY.to_owned(), gateways);
            if let Some(policies) = doc.get_mut("policies") {
                *policies = gateway_policies(policies).map_err(|why| format!("{path}: `policies` {why}"))?;
            }
            if let Some(policies) = doc.get_mut("experimental").and_then(|experimental| experimental.get_mut("policies")) {
                *policies = gateway_policies(policies).map_err(|why| format!("{path}: `experimental.policies` {why}"))?;
            }
        }
        RunAuth::Account if doc.get(KEY) == Some(&gateways) => drop(doc.remove(KEY)),
        RunAuth::Account => {}
    }
    if doc == said { Ok(body) } else { serde_json::to_string(&doc).map_err(|err| err.to_string()) }
}

/// OpenCode's action that rules on which providers a run may use.
const OPENCODE_PROVIDER_USE: &str = "provider.use";

/// `policies`, a list of OpenCode's rules, allowing no provider but the
/// gateway's: an allow of several (`*`) becomes one of each of the gateway's it
/// matches, so a rule before it that denies them all still leaves those. Every
/// denial and every rule on anything else is kept. OpenCode matches an action
/// letter for letter; one it fills in as it reads the file (`{env:…}`) may
/// turn out to allow a provider, and is left out.
fn gateway_policies(policies: &Value) -> Result<Value, String> {
    let refused = || "is not a list of rules, so OpenCode cannot be kept to Pill's gateway".to_owned();
    let mut kept = Vec::new();
    for rule in policies.as_array().ok_or_else(refused)? {
        let said = |key: &str| rule.get(key).and_then(Value::as_str).unwrap_or_default();
        let (action, resource) = (said("action"), said("resource"));
        if !rule.is_object() {
            return Err(refused());
        }
        if said("effect") == "deny" || (action != OPENCODE_PROVIDER_USE && !action.contains(['{', '}'])) {
            kept.push(rule.clone());
        } else if action == OPENCODE_PROVIDER_USE {
            kept.extend(OPENCODE_GATEWAY_PROVIDERS.iter().filter(|id| opencode_matches(resource, id)).map(|id| {
                let mut rule = rule.clone();
                rule["resource"] = (*id).into();
                rule
            }));
        }
    }
    Ok(kept.into())
}

/// `body`, an `opencode.jsonc` of the settings' own: JSON with comments and
/// commas at the end of a list. One with nothing in it but those comments says
/// nothing, as OpenCode has it. An error where it cannot be read as an object:
/// it may deny a provider of the gateway's, and nobody would know. In words
/// that quote none of it.
fn opencode_jsonc(body: &str) -> Result<Value, String> {
    pill_proto::jsonc::object(body).map(Value::Object).ok_or_else(|| "not a JSON object (comments and trailing commas are fine), so which of Pill's providers it denies cannot be told".to_owned())
}

/// Those of `providers`, the gateway's, that `doc`, one of OpenCode's configs,
/// does not deny in its rules: the last one that matches decides. Its
/// `enabled_providers` denies none: the gateway's list stands in its place.
///
/// Asked of each config a run through the gateway reads (an `opencode.jsonc`
/// of the settings' own, and the file `OPENCODE_CONFIG` names, as
/// [`with_mode_providers`] gives it), as the node's own global config comes
/// before both and would allow what either denies. One that any of them denies
/// is left out, even where OpenCode alone would have had the other allow it.
fn opencode_providers_left(providers: Vec<&'static str>, doc: &Value) -> Vec<&'static str> {
    let list = |at: &str| doc.pointer(at).and_then(Value::as_array).into_iter().flatten();
    let disabled = list("/disabled_providers").filter_map(|id| Some((id.as_str()?, false)));
    let ruled = list("/experimental/policies")
        .chain(list("/policies"))
        .filter(|rule| rule["action"] == OPENCODE_PROVIDER_USE)
        .filter_map(|rule| Some((rule["resource"].as_str()?, rule["effect"] != "deny")));
    let rules: Vec<(&str, bool)> = disabled.chain(ruled).collect();
    providers.into_iter().filter(|id| rules.iter().rev().find(|(resource, _)| opencode_matches(resource, id)).is_none_or(|(_, allowed)| *allowed)).collect()
}

/// Whether `resource`, as an OpenCode rule names it, is the provider `id`: `*`
/// is any text and `?` any one letter; ` *` at its end may be nothing at all;
/// on Windows, in whatever letters.
fn opencode_matches(resource: &str, id: &str) -> bool {
    let id: Vec<char> = id.chars().collect();
    let matches = |pattern: &str| {
        // Which beginnings of `id` the pattern so far matches, by length.
        let mut ends = vec![false; id.len() + 1];
        ends[0] = true;
        for c in pattern.chars() {
            if c == '*' {
                let first = ends.iter().position(|end| *end).unwrap_or(ends.len());
                ends[first..].fill(true);
                continue;
            }
            let same = |at: &char| c == '?' || c == *at || (cfg!(windows) && c.eq_ignore_ascii_case(at));
            ends = std::iter::once(false).chain(id.iter().zip(&ends).map(|(at, end)| *end && same(at))).collect();
        }
        ends[id.len()]
    };
    matches(resource) || resource.strip_suffix(" *").is_some_and(matches)
}

/// `body`, the file at `path` (as `harness`'s settings name it), with the
/// harness's Code Mode switched on or off as its settings say
/// ([`HarnessSettings::effective_code_mode`]) where the harness reads that
/// from a file of its settings:
///
/// - Codex and Codex Security, `{home}/config.toml`: `features.code_mode_host`
///   on whichever way (Codex then runs Code Mode on each model its catalog
///   marks for it; a `code_mode_only` model, every modern one, fails every
///   tool call closed without the host, so off never turns it off); on
///   never forces `code_mode`; off turns `code_mode` and `code_mode_only`
///   off.
/// - OpenCode, the file it reads its settings from ([`opencode_config`]):
///   `experimental.full_codemode` on or off; off also turns `codemode` off
///   on every MCP server written in it.
///
/// Pi and Claude Code say it elsewhere (their drivers, from
/// [`zeron_harness::CODE_MODE_ENV`]). Any other file, a harness without
/// Code Mode, or a body that does not read as its format, is left as it
/// is: a switch never keeps a harness's settings from being written.
fn with_code_mode(harness: &HarnessSettings, path: &str, body: String) -> String {
    if !pill_proto::wire::supports_code_mode(&harness.harness) {
        return body;
    }
    let on = harness.effective_code_mode();
    let switched = match harness.harness.as_str() {
        "codex" | "codex-security" if path == "{home}/config.toml" => {
            let hosted = toml_switched(&body, &["features", "code_mode_host"], true);
            if on {
                hosted
            } else {
                hosted.and_then(|body| ["code_mode", "code_mode_only"].iter().try_fold(body, |body, key| toml_switched(&body, &["features", *key], false)))
            }
        }
        "opencode" if is_opencode_config(harness, path) => json_switched(&body, &["experimental", "full_codemode"], on).and_then(|body| if on { Ok(body) } else { opencode_mcp_codemode_off(&body) }),
        _ => return body,
    };
    match switched {
        Ok(switched) => switched,
        Err(why) => {
            tracing::warn!(harness = %harness.harness, file = %path, "code mode not switched: {why}");
            body
        }
    }
}

/// OpenCode's settings file, as its shipped settings name its path: they may
/// name another ([`opencode_config`]).
const OPENCODE_CONFIG: &str = "{home}/xdg/config/opencode/opencode.json";

/// An OpenCode settings body with `codemode` off on every MCP server under
/// its `mcp`, every other key kept; as it is where it has none.
fn opencode_mcp_codemode_off(body: &str) -> Result<String, String> {
    let mut doc: Value = serde_json::from_str(body).map_err(|err| format!("not JSON: {err}"))?;
    let Some(servers) = doc.get_mut("mcp").and_then(Value::as_object_mut) else { return Ok(body.to_owned()) };
    let mut changed = false;
    for server in servers.values_mut().filter_map(Value::as_object_mut) {
        if server.get("codemode") != Some(&Value::Bool(false)) {
            server.insert("codemode".to_owned(), Value::Bool(false));
            changed = true;
        }
    }
    if !changed {
        return Ok(body.to_owned());
    }
    serde_json::to_string(&doc).map_err(|err| err.to_string())
}

/// Where a harness's own settings say whether it compacts its context in
/// the background: the file, as the settings name its path, its format, and
/// the keys down to the switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CompactionSwitch<'a> {
    Json(&'a str, &'static [&'static str]),
    Toml(&'a str, &'static [&'static str]),
}

impl<'a> CompactionSwitch<'a> {
    /// Its file, as the settings name its path.
    fn path(self) -> &'a str {
        match self {
            CompactionSwitch::Json(at, _) | CompactionSwitch::Toml(at, _) => at,
        }
    }
}

/// The switch of each harness that has one. A harness Pill cannot turn it on
/// or off for ([`pill_proto::wire::supports_background_compaction`]) is
/// never written one, whatever is here, nor one installed here older than
/// the switch ([`compaction_switch_since`]). OpenCode's is in the file it
/// reads its settings from ([`opencode_config`]).
fn compaction_switch(harness: &HarnessSettings) -> Option<CompactionSwitch<'_>> {
    match harness.harness.as_str() {
        "claude-code" => Some(CompactionSwitch::Json("{home}/.claude/settings.json", &["precomputeCompactionEnabled"])),
        "codex" => Some(CompactionSwitch::Toml("{home}/config.toml", &["features", "async_compaction"])),
        "opencode" => Some(CompactionSwitch::Json(opencode_config_of(harness), &["compaction", "background"])),
        _ => None,
    }
}

/// The earliest version of a harness that knows its switch, where an earlier
/// one refuses its settings for a key it does not know: OpenCode's
/// `compaction.background` is known from v2.3.1, and OpenCode 2.0 to 2.3.0
/// refuse it. None: every version Pill runs knows it.
fn compaction_switch_since(harness: &str) -> Option<semver::Version> {
    match harness {
        "opencode" => Some(semver::Version::new(2, 3, 1)),
        _ => None,
    }
}

/// Whether the harness installed here knows its switch
/// ([`compaction_switch_since`]): as the command its setup finds says its
/// version ([`crate::setup::found_version`]). One that says an earlier
/// version, or none (not installed, or it does not say), is written no
/// switch: it compacts as its own default has it, and its settings still
/// read. Once a newer one is installed, its next write puts the switch in.
/// Nor is one where the engine would run an earlier one passed over here
/// ([`engine_may_run_earlier`]).
fn takes_compaction_switch(harness: &HarnessSettings) -> bool {
    let Some(since) = compaction_switch_since(&harness.harness) else { return true };
    let found = harness.setup.as_ref().and_then(crate::setup::found_version);
    let (said, passed_over) = found.map_or((None, Vec::new()), |found| (Some(found.said), found.passed_over));
    let takes = said_takes_switch(said.as_deref(), &since) && !engine_may_run_earlier(said.as_deref(), &passed_over, &since);
    if !takes {
        tracing::debug!(harness = %harness.harness, ?said, ?passed_over, %since, "background compaction switch left out: the version here does not know it");
    }
    takes
}

/// Whether one harness takes its switch ([`takes_compaction_switch`]), asked
/// at most once however many of its homes one write goes through.
#[derive(Default)]
struct TakesSwitch(std::cell::OnceCell<bool>);

impl TakesSwitch {
    /// Whether `files`, `harness`'s about to be written, are given its
    /// background compaction switch: never asked unless the file that holds
    /// the switch is one of them.
    fn in_files(&self, harness: &HarnessSettings, files: &[&SettingsFile]) -> bool {
        let holds = compaction_switch(harness).is_some_and(|switch| files.iter().any(|file| switch.path() == file.path.trim()));
        holds && *self.0.get_or_init(|| takes_compaction_switch(harness))
    }
}

/// Whether what a harness's command said (`said`) names a version from
/// `since` on. A build of its own source (`0.0.0-…`) is taken as its newest;
/// a version that is not one (or nothing said) is not.
fn said_takes_switch(said: Option<&str>, since: &semver::Version) -> bool {
    said.and_then(version_in).is_some_and(|version| own_build(&version) || version.cmp_precedence(since).is_ge())
}

/// Whether the engine may run a version before `since` though the one found
/// here (`said`) is a build of its own source. The engine picks the newest
/// by precedence, where a `0.0.0-…` build sorts below every release, and
/// passes over the majors before `since`'s alone: beside such a build it
/// runs an earlier one of that major that `setup.unsupported` had
/// `passed_over` here.
fn engine_may_run_earlier(said: Option<&str>, passed_over: &[String], since: &semver::Version) -> bool {
    let earlier = |version: semver::Version| version.major == since.major && version.cmp_precedence(since).is_lt();
    said.and_then(version_in).is_some_and(|version| own_build(&version)) && passed_over.iter().filter_map(|said| version_in(said)).any(earlier)
}

/// The version in what a harness's command said, where it names one.
fn version_in(said: &str) -> Option<semver::Version> {
    pill_proto::wire::UnsupportedVersions::version_in(said).and_then(|version| semver::Version::parse(version).ok())
}

/// A build of a harness's own source (`0.0.0-…`), not a release.
fn own_build(version: &semver::Version) -> bool {
    (version.major, version.minor, version.patch) == (0, 0, 0) && !version.pre.is_empty()
}

/// `body`, the file at `path` (as `harness`'s settings name it), with the
/// harness's background compaction switched on or off as its settings say
/// ([`HarnessSettings::effective_background_compaction`]). Any other file,
/// a harness that cannot, or a body that does not read as its format, is
/// left as it is: a switch never keeps a harness's settings from being
/// written.
fn with_background_compaction(harness: &HarnessSettings, path: &str, body: String) -> String {
    if !pill_proto::wire::supports_background_compaction(&harness.harness) {
        return body;
    }
    let Some(switch) = compaction_switch(harness) else { return body };
    let path = path.trim();
    let on = harness.effective_background_compaction();
    let switched = match switch {
        CompactionSwitch::Json(at, keys) if at == path => json_switched(&body, keys, on),
        CompactionSwitch::Toml(at, keys) if at == path => toml_switched(&body, keys, on),
        _ => return body,
    };
    match switched {
        Ok(switched) => switched,
        Err(why) => {
            tracing::warn!(harness = %harness.harness, file = %path, "background compaction not switched: {why}");
            body
        }
    }
}

/// A JSON object's switch at `keys` set to `on`, the objects on the way made
/// where missing (or put in place of a value there that is not one, which
/// the harness would refuse anyway); every other key kept, those beside the
/// switch in its own object too.
fn json_switched(body: &str, keys: &[&str], on: bool) -> Result<String, String> {
    let Some((last, path)) = keys.split_last() else { return Ok(body.to_owned()) };
    let mut doc: Value = serde_json::from_str(body).map_err(|err| format!("not JSON: {err}"))?;
    let mut at = doc.as_object_mut().ok_or("not a JSON object")?;
    for key in path {
        let next = at.entry((*key).to_owned()).or_insert_with(|| Value::Object(serde_json::Map::new()));
        if !next.is_object() {
            *next = Value::Object(serde_json::Map::new());
        }
        at = next.as_object_mut().ok_or_else(|| format!("{key} is not an object"))?;
    }
    if at.get(*last) == Some(&Value::Bool(on)) {
        return Ok(body.to_owned());
    }
    at.insert((*last).to_owned(), Value::Bool(on));
    serde_json::to_string(&doc).map_err(|err| err.to_string())
}

/// A TOML document's switch at `keys` set to `on`, the tables on the way
/// made where missing; every other table and key (`[mcp_servers]` merged
/// in, the other `[features]`) kept as written.
fn toml_switched(body: &str, keys: &[&str], on: bool) -> Result<String, String> {
    let Some((last, path)) = keys.split_last() else { return Ok(body.to_owned()) };
    let mut doc: toml_edit::DocumentMut = body.parse().map_err(|err| format!("not TOML: {err}"))?;
    let mut at = doc.as_table_mut();
    for key in path {
        let item = at.entry(key).or_insert_with(|| toml_edit::Item::Table(toml_edit::Table::new()));
        at = item.as_table_mut().ok_or_else(|| format!("{key} is not a table"))?;
    }
    if at.get(last).and_then(toml_edit::Item::as_bool) == Some(on) {
        return Ok(body.to_owned());
    }
    at.insert(last, toml_edit::value(on));
    Ok(doc.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use pill_proto::wire::{HarnessHome, SettingsFile};
    use std::path::Path;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pill-node-{name}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_name_inside_the_programs_own_braces_is_filled_in() {
        let models = BTreeMap::from([("default".to_owned(), "m".to_owned())]);
        let tools = Tools::of(&Settings::default());
        let fill = Fill { address: "http://hub:1", api_models: String::new(), tools_at: None, tools_key: None, token: None, model: None, format: "messages", models: &models, tools: &tools, home: Some("/d/homes/h".into()), data: Some("/d".into()) };
        let body = r#"{"a":{"url":"{address}/v1","key":"{env:KEY}"},"model":"{models.default}","n":{},"at":"{home}/x","in":"{data}"}"#;
        assert_eq!(fill.fill(body).unwrap(), r#"{"a":{"url":"http://hub:1/v1","key":"{env:KEY}"},"model":"m","n":{},"at":"/d/homes/h/x","in":"/d"}"#);
        for (body, want) in [
            ("{{address}}", "{http://hub:1}"),
            ("{a{b{home}c}", "{a{b/d/homes/hc}"),
            ("{models.{data}}", "{models./d}"),
            ("}{data}{", "}/d{"),
            ("{日本{data}日本", "{日本/d日本"),
            ("{data", "{data"),
            ("{{data", "{{data"),
        ] {
            assert_eq!(fill.fill(body).unwrap(), want, "{body}");
        }
    }

    /// Many braces before the one that closes are read in one pass. A search
    /// for it from each took over half a minute at this size.
    #[test]
    fn many_open_braces_are_filled_in_at_once() {
        let (models, tools) = (BTreeMap::new(), Tools::of(&Settings::default()));
        let fill = Fill { address: "http://hub:1", api_models: String::new(), tools_at: None, tools_key: None, token: None, model: None, format: "messages", models: &models, tools: &tools, home: None, data: Some("/d".into()) };
        let open = "{".repeat(1_000_000);
        let began = std::time::Instant::now();
        for (last, want) in [("}", "{}"), ("data}", "/d"), ("", "{")] {
            let said = fill.fill(&format!("{open}{last}")).unwrap();
            assert!(said == format!("{}{want}", &open[1..]), "ends in {last:?}");
        }
        assert!(began.elapsed() < std::time::Duration::from_secs(5), "took {:?}", began.elapsed());
    }

    fn table() -> Settings {
        Settings {
            id: "s".into(),
            address: Some("http://hub:1".into()),
            harnesses: vec![HarnessSettings {
                harness: "p".into(),
                env: BTreeMap::from([
                    ("ADDRESS".into(), "{address}/v1".into()),
                    ("KEY".into(), "{token}".into()),
                    ("MODEL".into(), "{model}".into()),
                    ("SMALL".into(), "{models.small}".into()),
                    ("QUIET".into(), "1".into()),
                    ("OWN".into(), "{\"a\": 1}".into()),
                ]),
                files: vec![],
                models: BTreeMap::from([("default".into(), "big".into()), ("small".into(), "little".into())]),
                model_in_run: false,
                model_in_run_as: None,
                sessions: None,
                setup: None,
                tools: None,
                home: None,
                account: None,
                background_compaction: None,
                code_mode: None,
            }],
            idle_ms: None,
            quiet_after_ms: None,
            helper_wait_ms: None,
            tool_wait_ms: None,
            skills: Vec::new(),
            mcp_servers: Vec::new(),
            model_formats: Default::default(),
            retention: Default::default(),
            spotlight: Default::default(),
            spotlight_project_folders: Vec::new(),
            vm: None,
            computer_use: None,
            remote_commands: false,
        }
    }

    fn paths(dir: &Path) -> Paths {
        Paths::with_home(&dir.join("node"), dir.join("realhome"))
    }

    /// The node's own skills are never in `{skills}` since the hub keeps
    /// the skills: an address with a user name, token or password in it
    /// least of all, which a harness's file would keep.
    #[test]
    fn a_skill_address_with_a_user_name_or_password_is_left_out_of_the_skills_list() {
        let skill = |name: &str, from: &str| pill_proto::NodeSkill { name: name.into(), from: from.into(), on: true, projects: Vec::new() };
        let settings = Settings {
            skills: vec![
                skill("clean", "https://git.example/org/clean.git"),
                skill("ssh", "git@github.com:org/ssh.git"),
                skill("folder", "~/skills/folder"),
                skill("https", "https://user:s3cr3t-a@git.example/org/kit.git"),
                skill("transport", "https::https://user:s3cr3t-b@git.example/org/kit.git"),
                skill("ftp", "ftp://s3cr3t-c@git.example/org/kit.git"),
                skill("ssh-password", "ssh://user:s3cr3t-d@git.example/org/kit.git"),
                skill("scp-password", "user:s3cr3t-e@git.example:org/kit.git"),
            ],
            ..table()
        };
        assert_eq!(skills(&settings), json!([]), "none of the node's own");
        let written = Tools::of(&settings).skills;
        assert_eq!(written, "[]");
    }

    #[test]
    fn a_run_gets_the_address_the_token_and_the_model_names() {
        let settings = table();
        let paths = paths(Path::new("/nowhere"));
        let env = env_for(&settings, &settings.harnesses[0], Some("tok"), None, RunAuth::Api, &paths).unwrap();
        assert_eq!(env["ADDRESS"], "http://hub:1/v1");
        assert_eq!(env["KEY"], "tok");
        assert_eq!(env["MODEL"], "big");
        assert_eq!(env["SMALL"], "little");
        assert_eq!(env["QUIET"], "1");
        assert_eq!(env["OWN"], "{\"a\": 1}", "braces that are not ours are left alone");
        assert!(!env.contains_key("HOME"));
        let env = env_for(&settings, &settings.harnesses[0], Some("tok"), Some("other"), RunAuth::Api, &paths).unwrap();
        assert_eq!(env["MODEL"], "other");
    }

    /// A run that reaches the gateway before the hub has said where it is
    /// is refused in the relay's own words, never pointed at an empty
    /// address (`ANTHROPIC_BASE_URL=""`, which Claude Code reads as "Not
    /// logged in"). One on its own account, or that never names the
    /// gateway, runs as before.
    #[test]
    fn a_gateway_run_without_the_gateways_address_is_refused_as_the_relay_away() {
        let dir = scratch("no-address");
        let paths = paths(&dir);
        for address in [None, Some(String::new()), Some("   ".to_owned())] {
            let settings = Settings { address: address.clone(), ..table() };
            let refused = env_with(&settings, &settings.harnesses[0], Some("tok"), None, &RunValues::default(), RunAuth::Api, &paths).unwrap_err();
            assert_eq!(refused, "no hub gateway is set for this node: try again shortly", "{address:?}");
            assert_eq!(refused, NO_GATEWAY_ADDRESS);
            assert!(env_for(&settings, &settings.harnesses[0], Some("tok"), None, RunAuth::Api, &paths).is_err(), "{address:?}");
        }
        // A harness whose settings never name the gateway runs without it.
        let mut settings = Settings { address: None, ..table() };
        settings.harnesses[0].env = BTreeMap::from([("QUIET".into(), "1".into()), ("MODEL".into(), "{model}".into())]);
        let env = env_for(&settings, &settings.harnesses[0], None, None, RunAuth::Api, &paths).unwrap();
        assert_eq!((env["QUIET"].as_str(), env["MODEL"].as_str()), ("1", "big"));
        // On its own account it never reaches the gateway: no address
        // needed.
        let mut settings = Settings { address: None, ..table() };
        settings.harnesses[0].account = Some(pill_proto::wire::AccountSettings { drop_env: vec!["ADDRESS".into(), "KEY".into()], env: BTreeMap::new(), files: vec![] });
        let mode = crate::grants::take_turn(&paths, &settings, "p", Some(&pill_proto::wire::TurnAuth::Account { grant: None })).unwrap();
        assert!(!reaches_gateway(&settings.harnesses[0], mode));
        let env = env_for(&settings, &settings.harnesses[0], None, None, mode, &paths).unwrap();
        assert!(!env.contains_key("ADDRESS") && !env.contains_key("KEY"), "{env:?}");
        // Back through the gateway with no address: refused again.
        let mode = crate::grants::take_turn(&paths, &settings, "p", Some(&pill_proto::wire::TurnAuth::Api)).unwrap();
        assert_eq!(env_for(&settings, &settings.harnesses[0], Some("tok"), None, mode, &paths).unwrap_err(), NO_GATEWAY_ADDRESS);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn on_its_own_account_a_harness_is_pointed_at_nothing_of_the_gateways() {
        let dir = scratch("own-account");
        let paths = paths(&dir);
        let mut settings = table();
        settings.harnesses[0].files = vec![SettingsFile { path: "{home}/config".into(), body: "base = \"{address}\"\n".into() }];
        settings.harnesses[0].account = Some(pill_proto::wire::AccountSettings {
            drop_env: vec!["ADDRESS".into(), "KEY".into()],
            env: BTreeMap::from([("SIGNED_IN".into(), "{home}/own".into())]),
            files: vec![SettingsFile { path: "{home}/config".into(), body: "own = true\n".into() }],
        });
        // Through the gateway, as before.
        let env = env_for(&settings, &settings.harnesses[0], Some("tok"), None, RunAuth::Api, &paths).unwrap();
        assert_eq!((env["KEY"].as_str(), env.contains_key("SIGNED_IN")), ("tok", false));
        write_files(&settings, Some(("p", RunAuth::Api)), &paths).unwrap();
        let config = paths.write_target("p", "{home}/config").unwrap();
        assert!(std::fs::read_to_string(&config).unwrap().contains("http://hub:1"));
        // A turn on its own account: no address, no token, its own file.
        let mode = crate::grants::take_turn(&paths, &settings, "p", Some(&pill_proto::wire::TurnAuth::Account { grant: None })).unwrap();
        let env = env_for(&settings, &settings.harnesses[0], Some("tok"), None, mode, &paths).unwrap();
        assert!(!env.contains_key("KEY") && !env.contains_key("ADDRESS"), "{env:?}");
        assert!(Path::new(&env["SIGNED_IN"]).ends_with("homes/p/own"));
        write_files(&settings, Some(("p", mode)), &paths).unwrap();
        assert_eq!(std::fs::read_to_string(&config).unwrap(), "own = true\n");
        // Back through the gateway.
        let mode = crate::grants::take_turn(&paths, &settings, "p", Some(&pill_proto::wire::TurnAuth::Api)).unwrap();
        write_files(&settings, Some(("p", mode)), &paths).unwrap();
        assert!(std::fs::read_to_string(&config).unwrap().contains("http://hub:1"));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A host's base URL is passed on only when it is an absolute
    /// `http(s)` URL with a host, trimmed and otherwise as given.
    #[test]
    fn a_host_base_url_is_kept_only_when_it_is_an_http_url() {
        for (given, kept) in [
            (Some("http://127.0.0.1:8787"), Some("http://127.0.0.1:8787")),
            (Some("  https://proxy.example/v1 "), Some("https://proxy.example/v1")),
            (Some("HTTP://127.0.0.1:8787/v1"), Some("HTTP://127.0.0.1:8787/v1")),
            (None, None),
            (Some(""), None),
            (Some("   "), None),
            (Some("file:///etc/passwd"), None),
            (Some("ftp://x"), None),
            (Some("127.0.0.1:8787"), None),
            (Some("http://"), None),
            (Some("http://a b"), None),
            (Some("http://127.0.0.1:8787\n"), Some("http://127.0.0.1:8787")),
            (Some("http://127.0.0.1:8787/\nX-Evil: 1"), None),
            (Some("http://127.0.0.1:\u{7}8787"), None),
        ] {
            assert_eq!(host_base_url(given).as_deref(), kept, "{given:?}");
        }
    }

    /// On its own account Claude Code keeps the node's `ANTHROPIC_BASE_URL`
    /// (a local proxy or replay), never a token; through the gateway the
    /// gateway's address and the thread's token win whatever the node's
    /// environment says.
    #[test]
    fn claude_code_on_its_own_account_keeps_the_hosts_anthropic_base_url_and_no_token() {
        let paths = paths(Path::new("/nowhere"));
        let mut settings = table();
        settings.harnesses = shipped().into_iter().filter(|table| table.harness == "claude-code").collect();
        let claude = &settings.harnesses[0];
        let host = |value: Option<&'static str>| {
            move |name: &str| match name {
                "ANTHROPIC_BASE_URL" => value.map(str::to_owned),
                "ANTHROPIC_AUTH_TOKEN" => Some("host-token".to_owned()),
                "OPENAI_BASE_URL" => Some("http://127.0.0.1:9999/v1".to_owned()),
                _ => None,
            }
        };
        let run = |mode: RunAuth, value: Option<&'static str>| env_with_host(&settings, claude, Some("tok"), None, &RunValues::default(), mode, &paths, host(value)).unwrap();

        let env = run(RunAuth::Account, Some("http://127.0.0.1:8787"));
        assert_eq!(env["ANTHROPIC_BASE_URL"], "http://127.0.0.1:8787");
        assert!(!env.contains_key("ANTHROPIC_AUTH_TOKEN"), "{env:?}");
        assert!(!env.contains_key("OPENAI_BASE_URL"), "only Claude Code's own variable: {env:?}");
        assert!(!env.values().any(|value| value == "tok" || value.contains("http://hub:1")), "nothing of the gateway's: {env:?}");
        assert!(!reaches_gateway(claude, RunAuth::Account));

        for value in [None, Some(""), Some("   "), Some("file:///etc/passwd"), Some("ftp://x")] {
            let env = run(RunAuth::Account, value);
            assert!(!env.contains_key("ANTHROPIC_BASE_URL"), "{value:?}: {env:?}");
            assert!(!env.contains_key("ANTHROPIC_AUTH_TOKEN"), "{value:?}: {env:?}");
        }

        let env = run(RunAuth::Api, Some("http://127.0.0.1:8787"));
        assert_eq!(env["ANTHROPIC_BASE_URL"], "http://hub:1");
        assert_eq!(env["ANTHROPIC_AUTH_TOKEN"], "tok");
        assert!(reaches_gateway(claude, RunAuth::Api));
    }

    /// On its own account Codex keeps the node's `OPENAI_BASE_URL`; through
    /// the gateway it is never set, the gateway named in its `config.toml`.
    #[test]
    fn codex_on_its_own_account_keeps_the_hosts_openai_base_url_and_never_through_the_gateway() {
        let paths = paths(Path::new("/nowhere"));
        let mut settings = table();
        settings.harnesses = shipped().into_iter().filter(|table| table.harness == "codex").collect();
        let codex = &settings.harnesses[0];
        let host = |value: Option<&'static str>| {
            move |name: &str| match name {
                "OPENAI_BASE_URL" => value.map(str::to_owned),
                "ANTHROPIC_BASE_URL" => Some("http://127.0.0.1:8787".to_owned()),
                _ => None,
            }
        };
        let run = |mode: RunAuth, value: Option<&'static str>| env_with_host(&settings, codex, Some("tok"), None, &RunValues::default(), mode, &paths, host(value)).unwrap();

        let env = run(RunAuth::Account, Some("http://127.0.0.1:8787/v1"));
        assert_eq!(env["OPENAI_BASE_URL"], "http://127.0.0.1:8787/v1");
        assert!(!env.contains_key("ANTHROPIC_BASE_URL"), "only Codex's own variable: {env:?}");
        assert!(!env.contains_key("PILL_MODEL_KEY"), "{env:?}");
        assert!(!reaches_gateway(codex, RunAuth::Account));

        for value in [None, Some(""), Some(" "), Some("file:///etc/passwd"), Some("ftp://x")] {
            assert!(!run(RunAuth::Account, value).contains_key("OPENAI_BASE_URL"), "{value:?}");
        }

        let env = run(RunAuth::Api, Some("http://127.0.0.1:8787/v1"));
        assert!(!env.contains_key("OPENAI_BASE_URL"), "{env:?}");
        assert_eq!(env["PILL_MODEL_KEY"], "tok");
        assert!(reaches_gateway(codex, RunAuth::Api));
    }

    /// A harness other than Claude Code and Codex is given neither
    /// variable, and one its own account's settings already name is never
    /// replaced by the host's.
    #[test]
    fn only_claude_code_and_codex_keep_a_host_base_url_and_their_own_settings_win() {
        let paths = paths(Path::new("/nowhere"));
        let host = |name: &str| match name {
            "ANTHROPIC_BASE_URL" => Some("http://127.0.0.1:8787".to_owned()),
            "OPENAI_BASE_URL" => Some("http://127.0.0.1:8787/v1".to_owned()),
            _ => None,
        };
        let mut settings = table();
        settings.harnesses[0].account = Some(pill_proto::wire::AccountSettings { drop_env: vec!["ADDRESS".into(), "KEY".into()], env: BTreeMap::new(), files: vec![] });
        let env = env_with_host(&settings, &settings.harnesses[0], Some("tok"), None, &RunValues::default(), RunAuth::Account, &paths, host).unwrap();
        assert!(!env.contains_key("ANTHROPIC_BASE_URL") && !env.contains_key("OPENAI_BASE_URL"), "{env:?}");

        settings.harnesses = shipped().into_iter().filter(|table| table.harness == "claude-code").collect();
        settings.harnesses[0].account.as_mut().unwrap().env.insert("ANTHROPIC_BASE_URL".into(), "https://own.example".into());
        let env = env_with_host(&settings, &settings.harnesses[0], Some("tok"), None, &RunValues::default(), RunAuth::Account, &paths, host).unwrap();
        assert_eq!(env["ANTHROPIC_BASE_URL"], "https://own.example");
    }

    #[test]
    fn a_run_is_told_its_home_inside_the_node_and_home_moves_only_off_macos() {
        let mut settings = table();
        let paths = paths(Path::new("/x"));
        // On Windows, on the drive the test runs on.
        let node = std::path::absolute("/x/node").unwrap();
        settings.harnesses[0].home = Some(HarnessHome {
            env: BTreeMap::from([("P_HOME".into(), "{home}/.p".into()), ("P_DATA".into(), "{data}".into()), ("KEY".into(), "home wins".into())]),
            dirs: vec![],
            replace_home: true,
        });
        let env = env_for(&settings, &settings.harnesses[0], Some("tok"), None, RunAuth::Api, &paths).unwrap();
        assert_eq!(Path::new(&env["P_HOME"]), &*node.join("homes/p/.p"));
        assert_eq!(Path::new(&env["P_DATA"]), node);
        assert_eq!(env["KEY"], "home wins", "the home's variables are set last");
        if cfg!(target_os = "macos") {
            assert!(!env.contains_key("HOME"), "the Keychain is found through the person's own HOME");
        } else {
            assert_eq!(Path::new(&env["HOME"]), node.join("homes/p"));
        }
        // What a sign-in runs with: the home's variables alone, no token.
        let signin = home_env(&settings.harnesses[0], &paths).unwrap();
        assert_eq!(signin.get("P_HOME").map(Path::new), Some(&*node.join("homes/p/.p")));
        assert!(!signin.contains_key("ADDRESS") && !signin.contains_key("MODEL"));
        // A harness's name that would reach out of the homes.
        settings.harnesses[0].harness = "../evil".into();
        assert!(env_for(&settings, &settings.harnesses[0], Some("tok"), None, RunAuth::Api, &paths).is_err());
    }

    #[test]
    fn a_run_with_no_token_does_not_start() {
        let settings = table();
        let err = env_for(&settings, &settings.harnesses[0], None, None, RunAuth::Api, &paths(Path::new("/x"))).unwrap_err();
        assert!(err.contains("no token"), "{err}");
    }

    #[test]
    fn a_file_may_not_hold_the_token() {
        let mut settings = table();
        settings.harnesses[0].files.push(SettingsFile { path: "{home}/x".into(), body: "key = {token}".into() });
        assert!(check(&settings).unwrap_err().contains("token"));
    }

    #[test]
    fn a_file_is_written_once_and_left_alone_when_it_already_reads_right() {
        let dir = scratch("settings");
        let paths = paths(&dir);
        let mut settings = table();
        settings.harnesses[0].files.push(SettingsFile { path: "{home}/deep/config".into(), body: "base = \"{address}\"\nmodel = \"{model}\"\nat = \"{home}\"\n".into() });
        check(&settings).unwrap();
        assert_eq!(write_files(&settings, None, &paths).unwrap(), 1);
        let home = dir.join("node").join("homes").join("p");
        assert_eq!(std::fs::read_to_string(home.join("deep/config")).unwrap(), format!("base = \"http://hub:1\"\nmodel = \"big\"\nat = \"{}\"\n", home.display()));
        assert_eq!(write_files(&settings, Some(("p", RunAuth::Api)), &paths).unwrap(), 0);
        assert_eq!(write_files(&settings, Some(("another", RunAuth::Api)), &paths).unwrap(), 0);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A body the hub ships from a file of its own (`body_from`) comes
    /// marked `{verbatim}`: its braces are its own, written as they are,
    /// beside a body of the settings' that is filled in as before.
    #[test]
    fn a_body_marked_verbatim_is_written_as_it_is_and_the_rest_still_filled_in() {
        let dir = scratch("verbatim");
        let paths = paths(&dir);
        let mut settings = table();
        let source = "const key = \"{token}\";\nconst at = `${home}/{model}`;\nconst m = \"{models.default}\" + \"{address}\";\n";
        settings.harnesses[0].files.push(SettingsFile { path: "{home}/ext/pill.ts".into(), body: format!("{VERBATIM}{source}") });
        settings.harnesses[0].files.push(SettingsFile { path: "{home}/config".into(), body: "model = \"{model}\"\nat = \"{home}\"\n".into() });
        check(&settings).expect("a {token} written as it is is no token");
        assert_eq!(write_files(&settings, Some(("p", RunAuth::Api)), &paths).unwrap(), 2);
        let home = dir.join("node").join("homes").join("p");
        assert_eq!(std::fs::read_to_string(home.join("ext/pill.ts")).unwrap(), source, "nothing filled, the mark not written");
        assert_eq!(std::fs::read_to_string(home.join("config")).unwrap(), format!("model = \"big\"\nat = \"{}\"\n", home.display()));
        assert_eq!(write_files(&settings, Some(("p", RunAuth::Api)), &paths).unwrap(), 0, "and it reads right after");
        // Only at the start: a mark further in is a body's own text.
        settings.harnesses[0].files[1].body = format!("model = \"{{model}}\" # {VERBATIM}\n");
        write_files(&settings, Some(("p", RunAuth::Api)), &paths).unwrap();
        assert_eq!(std::fs::read_to_string(home.join("config")).unwrap(), format!("model = \"big\" # {VERBATIM}\n"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_file_in_the_home_folder_is_never_written() {
        let dir = scratch("settings-home");
        let paths = paths(&dir);
        std::fs::create_dir_all(dir.join("realhome")).unwrap();
        let mut settings = table();
        settings.harnesses[0].files.push(SettingsFile { path: "~/.p/config".into(), body: "x".into() });
        settings.harnesses[0].files.push(SettingsFile { path: dir.join("elsewhere").to_string_lossy().into_owned(), body: "x".into() });
        // When settings arrive: left out, and warned of.
        assert_eq!(write_files(&settings, None, &paths).unwrap(), 0);
        // Before a run: the run does not start.
        assert!(write_files(&settings, Some(("p", RunAuth::Api)), &paths).unwrap_err().contains("never in the home folder"));
        assert!(!dir.join("realhome/.p").exists() && !dir.join("elsewhere").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_harness_home_is_made_for_this_person_alone_with_the_persons_git_linked_in() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("prepare");
        let paths = paths(&dir);
        std::fs::create_dir_all(dir.join("realhome/.config/git")).unwrap();
        let mut harness = table().harnesses.remove(0);
        // No home named: a folder all the same.
        assert_eq!(prepare_home(&harness, &paths).unwrap(), dir.join("node/homes/p"));
        harness.home = Some(HarnessHome {
            env: BTreeMap::from([("XDG_CONFIG_HOME".into(), "{home}/xdg/config".into())]),
            dirs: vec!["xdg/data/p".into(), "xdg/config".into()],
            replace_home: false,
        });
        prepare_home(&harness, &paths).unwrap();
        prepare_home(&harness, &paths).unwrap();
        let home = dir.join("node/homes/p");
        for folder in [dir.join("node/homes"), home.clone(), home.join("xdg/data/p")] {
            assert_eq!(std::fs::metadata(&folder).unwrap().permissions().mode() & 0o777, 0o700, "{}", folder.display());
        }
        assert_eq!(std::fs::read_link(home.join("xdg/config/git")).unwrap(), dir.join("realhome/.config/git"));
        // A folder that would leave the home is refused.
        harness.home.as_mut().unwrap().dirs = vec!["../../out".into()];
        assert!(prepare_home(&harness, &paths).is_err());
        assert!(!dir.join("node/out").exists());
        // No git folder of the person's own: no link.
        let other = scratch("prepare-nogit");
        harness.home.as_mut().unwrap().dirs.clear();
        prepare_home(&harness, &Paths::with_home(&other.join("node"), other.join("realhome"))).unwrap();
        assert!(other.join("node/homes/p/xdg/config/git").symlink_metadata().is_err());
        let _ = std::fs::remove_dir_all(dir);
        let _ = std::fs::remove_dir_all(other);
    }

    #[test]
    fn a_nodes_own_skills_and_mcp_servers_reach_its_runs_and_files() {
        use pill_proto::{McpServer, NodeSkill};
        let dir = scratch("tools");
        let paths = paths(&dir);
        let mut settings = table();
        settings.skills = vec![
            NodeSkill { name: "clean-copy".into(), from: "~/skills/clean-copy".into(), on: true, projects: Vec::new() },
            NodeSkill { name: "off-one".into(), from: String::new(), on: false, projects: Vec::new() },
        ];
        settings.mcp_servers = vec![
            McpServer { name: "github".into(), target: "gh-mcp --stdio".into(), on: true, projects: Vec::new() },
            McpServer { name: "docs".into(), target: "https://docs.example/mcp".into(), on: true, projects: Vec::new() },
            McpServer { name: "off".into(), target: "x".into(), on: false, projects: Vec::new() },
        ];
        settings.harnesses[0].files.push(SettingsFile { path: "{home}/mcp.json".into(), body: "{\"mcpServers\": {mcp_servers}}".into() });
        let env = env_for(&settings, &settings.harnesses[0], Some("tok"), None, RunAuth::Api, &paths).unwrap();
        let servers: Value = serde_json::from_str(&env["PILL_MCP_SERVERS"]).unwrap();
        assert_eq!(servers, json!({
            "github": { "command": "gh-mcp", "args": ["--stdio"] },
            "docs": { "type": "http", "url": "https://docs.example/mcp" },
        }));
        assert!(!env.contains_key("PILL_SKILLS"), "the node's own skills are named to no run: the hub keeps the skills");
        assert_eq!(write_files(&settings, None, &paths).unwrap(), 1);
        let file: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("node/homes/p/mcp.json")).unwrap()).unwrap();
        assert_eq!(file["mcpServers"], servers);
        // A node with none gives its runs nothing of the kind.
        let bare = table();
        let env = env_for(&bare, &bare.harnesses[0], Some("tok"), None, RunAuth::Api, &paths).unwrap();
        assert!(!env.contains_key("PILL_MCP_SERVERS") && !env.contains_key("PILL_SKILLS"));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Every shipped harness's defaults, as the hub sends them.
    fn shipped() -> Vec<HarnessSettings> {
        let mut tables = Vec::new();
        // Kept in the program: it may be tried on a machine without the sources.
        for (name, text) in [
            ("claude-code", include_str!("../../../harnesses/claude-code.json")),
            ("codex", include_str!("../../../harnesses/codex.json")),
            ("opencode", include_str!("../../../harnesses/opencode.json")),
            ("antigravity", include_str!("../../../harnesses/antigravity.json")),
            ("muse", include_str!("../../../harnesses/muse.json")),
            ("codex-security", include_str!("../../../harnesses/codex-security.json")),
        ] {
            let mut table: HarnessSettings = serde_json::from_str(text).unwrap();
            // The hub's row names the default model; the files ask for it.
            table.models.insert("default".into(), "a-model".into());
            assert!(table.tools.as_ref().and_then(|tools| tools.mcp.as_ref()).is_some(), "{name} says where it reads MCP servers and skills");
            assert!(table.home.is_some(), "{name} says where its home is");
            tables.push(table);
        }
        tables
    }

    /// The npm package OpenCode loads a provider of its config with.
    fn read_provider_npm(body: &str, provider: &str) -> String {
        let read: Value = serde_json::from_str(body).unwrap();
        read["provider"][provider]["npm"].as_str().unwrap_or_default().to_owned()
    }

    /// OpenCode's `{env:NAME}`, filled as OpenCode fills its config.
    fn opencode_reads(body: &str, env: &BTreeMap<String, String>) -> Value {
        let mut text = body.to_owned();
        for (name, value) in env {
            text = text.replace(&format!("{{env:{name}}}"), value);
        }
        serde_json::from_str(&text).unwrap()
    }

    #[test]
    fn an_opencode_thread_speaks_the_format_its_model_is_served_in() {
        let dir = scratch("opencode-format");
        let paths = paths(&dir);
        let mut settings = table();
        settings.harnesses = shipped().into_iter().filter(|h| h.harness == "opencode").collect();
        settings.model_formats = BTreeMap::from([
            ("gemini-2.5-pro".into(), "gemini".into()),
            ("claude-sonnet".into(), "messages".into()),
            ("gpt-5".into(), "responses".into()),
            ("glm-5".into(), "chat".into()),
        ]);
        let opencode = settings.harnesses[0].clone();
        prepare_home(&opencode, &paths).unwrap();
        write_files(&settings, Some(("opencode", RunAuth::Api)), &paths).unwrap();
        // One file for every thread of the mode: the provider is each run's own.
        let body = std::fs::read_to_string(paths.harness_home("opencode").unwrap().join(".modes/api/xdg/config/opencode/opencode.json")).unwrap();
        for (model, provider, base) in [
            ("gemini-2.5-pro", "pill-google", "http://hub:1/v1beta"),
            ("claude-sonnet", "pill", "http://hub:1/v1"),
            ("gpt-5", "pill-openai", "http://hub:1/v1"),
            // Served in chat completions alone: the OpenAI-compatible provider.
            ("glm-5", "pill-chat", "http://hub:1/v1"),
            // A model the hub says nothing of: the Messages format, as before.
            ("unknown-model", "pill", "http://hub:1/v1"),
        ] {
            let env = env_for(&settings, &opencode, Some("tok"), Some(model), RunAuth::Api, &paths).unwrap();
            assert_eq!(env["PILL_MODEL_PROVIDER"], provider, "{model}");
            let read = opencode_reads(&body, &env);
            let wanted = format!("{provider}/{model}");
            assert_eq!(read["model"], wanted.as_str(), "{model}");
            assert_eq!(read["small_model"], wanted.as_str(), "{model}");
            assert_eq!(read["agent"]["build"]["model"], wanted.as_str(), "{model}");
            assert_eq!(read["agent"]["plan"]["model"], wanted.as_str(), "{model}");
            assert_eq!(read["provider"][provider]["options"]["baseURL"], base, "{model}");
            assert_eq!(read["provider"][provider]["options"]["apiKey"], "tok", "{model}");
            assert!(read["provider"][provider]["models"].get(model).is_some(), "{model}");
        }
        assert_eq!(provider_for("google"), "pill-google");
        assert_eq!(provider_for(" Chat "), "pill-chat");
        assert_eq!(read_provider_npm(&body, "pill-chat"), "@ai-sdk/openai-compatible");
        assert_eq!(format_of(&settings, None), "messages");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// OpenCode on its own account (OpenCode Go or Zen, signed in by the
    /// hub's grant): none of the gateway's providers, model or token in its
    /// `opencode.json` or its variables, the node's MCP servers still merged
    /// in; back on an API provider or pill-router, the gateway's again.
    #[test]
    fn opencodes_settings_name_the_gateway_on_api_and_nothing_of_it_on_its_account_with_its_mcp_servers_either_way() {
        use pill_proto::McpServer;
        use pill_proto::wire::TurnAuth;
        let dir = scratch("opencode-modes");
        let paths = paths(&dir);
        let mut settings = table();
        settings.harnesses = shipped().into_iter().filter(|h| h.harness == "opencode").collect();
        settings.mcp_servers = vec![
            McpServer { name: "github".into(), target: "gh-mcp --stdio".into(), on: true, projects: Vec::new() },
            McpServer { name: "docs".into(), target: "https://docs.example/mcp".into(), on: true, projects: Vec::new() },
        ];
        check(&settings).unwrap();
        let opencode = settings.harnesses[0].clone();
        prepare_home(&opencode, &paths).unwrap();
        // Each mode's own file, as the run's `OPENCODE_CONFIG` names it.
        let file = |mode: RunAuth| paths.harness_home("opencode").unwrap().join(".modes").join(mode.as_str()).join("xdg/config/opencode/opencode.json");
        let read_mode = |mode: RunAuth| -> Value { serde_json::from_str(&std::fs::read_to_string(file(mode)).unwrap()).unwrap() };
        let servers = json!({
            "github": { "type": "local", "command": ["gh-mcp", "--stdio"], "enabled": true, "environment": { "PILL_TOOL_SERVER": "1" } },
            "docs": { "type": "remote", "url": "https://docs.example/mcp", "enabled": true },
        });
        let gateway = |config: &Value, env: &BTreeMap<String, String>| {
            assert_eq!(config["provider"]["pill"]["options"]["baseURL"], "http://hub:1/v1", "{config}");
            assert_eq!(config["enabled_providers"], json!(OPENCODE_GATEWAY_PROVIDERS), "its account's sign-ins are never on offer");
            assert_eq!(config["model"], "{env:PILL_MODEL_PROVIDER}/{env:PILL_MODEL}");
            assert_eq!(config["mcp"], servers);
            assert_eq!(env.get("PILL_MODEL_KEY").map(String::as_str), Some("tok"));
            assert_eq!(env.get("PILL_MODEL").map(String::as_str), Some("a-model"));
            assert_eq!(env.get("PILL_MODEL_PROVIDER").map(String::as_str), Some("pill"));
        };

        // Through the gateway.
        let mode = crate::grants::take_turn(&paths, &settings, "opencode", Some(&TurnAuth::Api)).unwrap();
        write_files(&settings, Some(("opencode", mode)), &paths).unwrap();
        gateway(&read_mode(mode), &env_for(&settings, &opencode, Some("tok"), None, mode, &paths).unwrap());
        assert!(reaches_gateway(&opencode, mode));

        // On its own account: its own config, nothing of the gateway's.
        let mode = crate::grants::take_turn(&paths, &settings, "opencode", Some(&TurnAuth::Account { grant: None })).unwrap();
        write_files(&settings, Some(("opencode", mode)), &paths).unwrap();
        let own = read_mode(mode);
        assert_eq!(own["$schema"], "https://opencode.ai/config.json");
        assert_eq!((own["autoupdate"].as_bool(), own["share"].as_str()), (Some(false), Some("disabled")));
        for key in ["provider", "enabled_providers", "model", "small_model", "agent"] {
            assert!(own.get(key).is_none(), "{key} on its own account: {own}");
        }
        assert!(!own.to_string().contains("hub:1") && !own.to_string().contains("PILL_MODEL"), "{own}");
        assert_eq!(own["mcp"], servers, "the node's MCP servers are merged in beside it");
        assert!(!reaches_gateway(&opencode, mode));
        let env = env_for(&settings, &opencode, Some("tok"), None, mode, &paths).unwrap();
        for name in ["PILL_MODEL_KEY", "PILL_MODEL", "PILL_MODEL_PROVIDER"] {
            assert!(!env.contains_key(name), "{name} on its own account: {env:?}");
        }
        assert_eq!(env.get("OPENCODE_DISABLE_AUTOUPDATE").map(String::as_str), Some("1"));
        assert!(Path::new(&env["XDG_DATA_HOME"]).ends_with("homes/opencode/xdg/data"));
        // On its own account with no gateway at all (a sandbox's tunnel down): runs.
        let bare = Settings { address: None, ..settings.clone() };
        assert!(env_for(&bare, &opencode, None, None, mode, &paths).is_ok());

        // Back through the gateway: the gateway's config and variables again.
        let mode = crate::grants::take_turn(&paths, &settings, "opencode", Some(&TurnAuth::Api)).unwrap();
        write_files(&settings, Some(("opencode", mode)), &paths).unwrap();
        gateway(&read_mode(mode), &env_for(&settings, &opencode, Some("tok"), None, mode, &paths).unwrap());
        assert!(reaches_gateway(&opencode, mode));
        // Written as its account has it before a sign-in, whatever ran last:
        // in its account's mode home, which a sign-in's variables name.
        write_account_files(&settings, "opencode", &paths).unwrap();
        let signing_in = read_mode(RunAuth::Account);
        assert!(signing_in.get("provider").is_none(), "{signing_in}");
        assert_eq!(signing_in["mcp"], servers);
        let signin = home_env(&opencode, &paths).unwrap();
        assert_eq!(Path::new(&signin["OPENCODE_CONFIG"]), file(RunAuth::Account));
        assert!(!paths.harness_home("opencode").unwrap().join("xdg/config/opencode/opencode.json").exists(), "no shared opencode.json");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Whatever `enabled_providers` OpenCode's settings have (a row saved since
    /// the hub started, an older hub's, a list of a member's own, a config file
    /// of their own), its runs through the gateway may use the gateway's providers alone, never
    /// those signed in on its account, whose own runs keep them all, even
    /// where the settings have the one file for both.
    #[test]
    fn opencode_through_the_gateway_is_kept_to_its_providers_whatever_list_its_settings_have() {
        let dir = scratch("opencode-providers");
        let paths = paths(&dir);
        let mut settings = table();
        settings.harnesses = shipped().into_iter().filter(|h| h.harness == "opencode").collect();
        let gateways = json!(OPENCODE_GATEWAY_PROVIDERS);
        let body: Value = serde_json::from_str(&settings.harnesses[0].files[0].body).unwrap();
        assert_eq!(body["enabled_providers"], gateways, "as shipped");
        assert_eq!(body["provider"].as_object().unwrap().keys().map(String::as_str).collect::<std::collections::BTreeSet<_>>(), OPENCODE_GATEWAY_PROVIDERS.into());
        for format in ["claude", "gemini", "responses", "chat"] {
            assert!(OPENCODE_GATEWAY_PROVIDERS.contains(&provider_for(format)), "{format}");
        }
        for config in [OPENCODE_CONFIG, "{home}/mine/settings.json"] {
            for said in [None, Some(json!([])), Some(json!(["pill", "anthropic"])), Some(json!("anthropic")), Some(gateways.clone())] {
                let mut body = body.clone();
                body["theme"] = "dark".into();
                match &said {
                    Some(said) => body["enabled_providers"] = said.clone(),
                    None => drop(body.as_object_mut().unwrap().remove("enabled_providers")),
                }
                let table = &mut settings.harnesses[0];
                table.home.as_mut().unwrap().env.insert(OPENCODE_CONFIG_VAR.into(), config.into());
                (table.files[0].path, table.files[0].body) = (config.into(), body.to_string());
                // Its account's file as shipped: beside a file of one's own,
                // its runs read that one, the gateway's.
                let home = prepare_home(&settings.harnesses[0], &paths).unwrap();
                let read = |mode: RunAuth| -> Value {
                    write_files(&settings, Some(("opencode", mode)), &paths).unwrap();
                    let at = home.join(".modes").join(mode.as_str()).join(config.strip_prefix("{home}/").unwrap());
                    serde_json::from_str(&std::fs::read_to_string(at).unwrap()).unwrap()
                };
                let api = read(RunAuth::Api);
                assert_eq!((&api["enabled_providers"], &api["theme"]), (&gateways, &json!("dark")), "{config} {said:?}");
                let account = read(RunAuth::Account);
                assert_ne!(account.get("enabled_providers"), Some(&gateways), "{config} {said:?}");
                assert_eq!(account.get("theme").is_some(), config != OPENCODE_CONFIG, "{config} {said:?}");
            }
        }

        // One that cannot be kept to them: no run through the gateway starts
        // on it, and its account's still do.
        for body in ["// mine\n{}", "", "[]"] {
            settings.harnesses[0].files[0].body = body.into();
            let refused = write_files(&settings, Some(("opencode", RunAuth::Api)), &paths).unwrap_err();
            assert!(refused.contains("Pill's gateway"), "{refused}");
            write_files(&settings, Some(("opencode", RunAuth::Account)), &paths).unwrap();
        }
        // Any other file of its is left as it is.
        let other = with_mode_providers(&settings.harnesses[0], RunAuth::Api, "{home}/xdg/config/opencode/other.json", "{}".into());
        assert_eq!(other.unwrap(), "{}");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Rules in OpenCode's settings, which it applies after
    /// `enabled_providers`, let no provider but the gateway's into a run
    /// through it, in either place it reads them from; every denial and every
    /// other rule stays, and its account's runs keep them all, even where both
    /// modes have the one file. A list that is none stops the gateway's runs
    /// alone, and settings with no rules are given none.
    #[test]
    fn opencodes_policies_let_no_other_provider_into_a_run_through_the_gateway() {
        let dir = scratch("opencode-policies");
        let paths = paths(&dir);
        let mut settings = table();
        settings.harnesses = shipped().into_iter().filter(|h| h.harness == "opencode").collect();
        let config = "{home}/mine/settings.json";
        let table = &mut settings.harnesses[0];
        table.home.as_mut().unwrap().env.insert(OPENCODE_CONFIG_VAR.into(), config.into());
        table.files[0].path = config.into();
        let body: Value = serde_json::from_str(&table.files[0].body).unwrap();
        let home = prepare_home(&settings.harnesses[0], &paths).unwrap();
        let mut written = |mode: RunAuth, body: &Value| -> Result<(Value, Option<Value>), String> {
            settings.harnesses[0].files[0].body = body.to_string();
            write_files(&settings, Some(("opencode", mode)), &paths)?;
            let read = |at: &str| std::fs::read_to_string(home.join(".modes").join(mode.as_str()).join(at)).ok().map(|body| serde_json::from_str(&body).unwrap());
            Ok((read("mine/settings.json").unwrap(), read(".opencode-config/opencode.json")))
        };
        let rule = |action: &str, resource: &str, effect: &str| json!({ "action": action, "resource": resource, "effect": effect });
        let allow = |resource: &str| rule("provider.use", resource, "allow");
        let deny = |resource: &str| rule("provider.use", resource, "deny");
        let four: Vec<Value> = OPENCODE_GATEWAY_PROVIDERS.iter().map(|id| allow(id)).collect();
        let others = [rule("tool.use", "shell:git *", "allow"), rule("mcp.use", "*", "deny"), rule("integration.use", "*", "allow")];
        // What is said, what the gateway's runs have of it, and the providers
        // they are left with.
        let all = OPENCODE_GATEWAY_PROVIDERS.to_vec();
        let cases: Vec<(Vec<Value>, Vec<Value>, Vec<&str>)> = vec![
            (vec![], vec![], all.clone()),
            (vec![allow("anthropic")], vec![], all.clone()),
            (vec![allow("*")], four.clone(), all.clone()),
            (vec![allow("open*"), allow("anthropi?")], vec![], all.clone()),
            (others.to_vec(), others.to_vec(), all.clone()),
            (vec![deny("anthropic"), others[0].clone(), allow("openai")], vec![deny("anthropic"), others[0].clone()], all.clone()),
            (vec![deny("*"), allow("pill*")], [vec![deny("*")], four.clone()].concat(), all.clone()),
            (vec![deny("pill-google")], vec![deny("pill-google")], vec!["pill", "pill-openai", "pill-chat"]),
            (vec![deny("*"), allow("pill"), allow("anthropic")], vec![deny("*"), allow("pill")], vec!["pill"]),
            // One it fills in as it reads the file.
            (vec![rule("{env:ACT}", "*", "allow"), allow("{env:WHO}")], vec![], all.clone()),
        ];
        for (said, kept, left) in cases {
            for experimental in [false, true] {
                let mut body = body.clone();
                if experimental { body["experimental"] = json!({ "policies": said, "mcp_apps": true }) } else { body["policies"] = json!(said) }
                let at = |config: &Value| if experimental { config["experimental"]["policies"].clone() } else { config["policies"].clone() };
                let (api, rules) = written(RunAuth::Api, &body).unwrap();
                assert_eq!(at(&api), json!(kept), "{said:?}");
                assert_eq!(api["enabled_providers"], json!(OPENCODE_GATEWAY_PROVIDERS), "{said:?}");
                assert_eq!(rules.unwrap()["enabled_providers"], json!(left), "{said:?}");
                assert_eq!(api["experimental"].get("mcp_apps").is_some(), experimental, "{said:?}");
                let (account, rules) = written(RunAuth::Account, &body).unwrap();
                assert_eq!((at(&account), rules), (json!(said), None), "its account's: {said:?}");
            }
        }
        // The later list decides over the earlier.
        let mut both = body.clone();
        (both["experimental"], both["policies"]) = (json!({ "policies": [deny("pill")] }), json!([allow("*")]));
        assert_eq!(written(RunAuth::Api, &both).unwrap().1.unwrap()["enabled_providers"], json!(all));
        both["disabled_providers"] = json!(["pill-chat"]);
        both.as_object_mut().unwrap().remove("policies");
        assert_eq!(written(RunAuth::Api, &both).unwrap().1.unwrap()["enabled_providers"], json!(["pill-google", "pill-openai"]));
        // None said, none given.
        let (api, _) = written(RunAuth::Api, &body).unwrap();
        assert!(api.get("policies").is_none() && api["experimental"].get("policies").is_none(), "{api}");
        for wrong in [json!({}), json!("*"), json!(null), json!([allow("pill"), "allow"])] {
            for key in ["policies", "experimental.policies"] {
                let mut body = body.clone();
                if key == "policies" { body[key] = wrong.clone() } else { body["experimental"] = json!({ "policies": wrong }) }
                let refused = written(RunAuth::Api, &body).unwrap_err();
                assert!(refused.contains(&format!("`{key}`")) && refused.contains("Pill's gateway"), "{refused}");
                written(RunAuth::Account, &body).unwrap();
            }
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// OpenCode fills in `{env:…}` in a config's text before it reads it, so a
    /// variable can add rules to the settings' file that the node never saw.
    /// The global file the node writes is read first and rules on every
    /// provider, so those signed in on the account stay out all the same.
    #[test]
    fn a_variable_that_adds_rules_to_opencodes_settings_lets_no_other_provider_in() {
        let dir = scratch("opencode-injected-policies");
        let paths = paths(&dir);
        let mut settings = table();
        settings.harnesses = shipped().into_iter().filter(|h| h.harness == "opencode").collect();
        let mut body: Value = serde_json::from_str(&settings.harnesses[0].files[0].body).unwrap();
        body["username"] = "{env:WHO}".into();
        settings.harnesses[0].files[0].body = body.to_string();
        let home = prepare_home(&settings.harnesses[0], &paths).unwrap();
        write_files(&settings, Some(("opencode", RunAuth::Api)), &paths).unwrap();
        // As OpenCode reads one: its text filled in, then parsed.
        let who = r#"me","policies":[{"action":"provider.use","resource":"*","effect":"allow"}],"shell":"sh"#;
        let read = |at: &str| -> Value { serde_json::from_str(&std::fs::read_to_string(home.join(".modes/api").join(at)).unwrap().replace("{env:WHO}", who)).unwrap() };
        let (global, config) = (read(".opencode-config/opencode.json"), read(OPENCODE_MODE_CONFIG));
        assert_eq!(config["policies"][0]["resource"], "*", "the rule is in: {config}");
        assert_eq!(global, json!({ "$schema": "https://opencode.ai/config.json", "enabled_providers": OPENCODE_GATEWAY_PROVIDERS }));
        // The last rule of a config that matches is its word, and the first
        // config with one decides.
        let word = |config: &Value, id: &str| -> Option<bool> {
            let listed = config["enabled_providers"].as_array().map(|list| list.iter().any(|said| said == id));
            let ruled = config["policies"].as_array().into_iter().flatten().rev().find(|rule| opencode_matches(rule["resource"].as_str().unwrap(), id));
            ruled.map(|rule| rule["effect"] == "allow").or(listed)
        };
        let may = |configs: &[&Value], id: &str| configs.iter().find_map(|config| word(config, id)).unwrap_or(true);
        assert!(may(&[&config], "anthropic"), "without the node's own file it would be let in");
        assert!(!may(&[&global, &config], "anthropic"));
        assert!(OPENCODE_GATEWAY_PROVIDERS.iter().all(|id| may(&[&global, &config], id)));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A provider of the gateway's that an `opencode.jsonc` of the settings'
    /// own denies is kept from the gateway's runs, as one denied in the file
    /// `OPENCODE_CONFIG` names is; neither lets in one the other denies, or any
    /// other provider. One that cannot be read stops the gateway's runs alone.
    #[test]
    fn a_provider_an_opencode_jsonc_denies_is_kept_from_the_gateways_runs() {
        let dir = scratch("opencode-jsonc-denies");
        let paths = paths(&dir);
        let mut settings = table();
        settings.harnesses = shipped().into_iter().filter(|h| h.harness == "opencode").collect();
        let shipped_body: Value = serde_json::from_str(&settings.harnesses[0].files[0].body).unwrap();
        settings.harnesses[0].files.push(SettingsFile { path: format!("{{home}}/{OPENCODE_SHARED_JSONC}"), body: String::new() });
        let home = prepare_home(&settings.harnesses[0], &paths).unwrap();
        let mut left = |jsonc: &str, config: Value| -> Result<Value, String> {
            let files = &mut settings.harnesses[0].files;
            let mut body = shipped_body.clone();
            body.as_object_mut().unwrap().extend(config.as_object().unwrap().clone());
            (files[0].body, files[1].body) = (body.to_string(), jsonc.to_owned());
            write_files(&settings, Some(("opencode", RunAuth::Account)), &paths).unwrap();
            assert!(!home.join(".modes/account/.opencode-config/opencode.json").exists(), "its account's: {jsonc}");
            write_files(&settings, Some(("opencode", RunAuth::Api)), &paths)?;
            assert_eq!(std::fs::read_to_string(home.join(".modes/api/.opencode-config/opencode.jsonc")).unwrap(), jsonc, "as it was written");
            let rules: Value = serde_json::from_str(&std::fs::read_to_string(home.join(".modes/api/.opencode-config/opencode.json")).unwrap()).unwrap();
            Ok(rules["enabled_providers"].clone())
        };
        let rule = |resource: &str, effect: &str| json!({ "action": "provider.use", "resource": resource, "effect": effect });
        let all = json!(OPENCODE_GATEWAY_PROVIDERS);
        let but_google = json!(["pill", "pill-openai", "pill-chat"]);
        for (jsonc, want) in [
            ("{}".to_owned(), &all),
            (json!({ "policies": [rule("pill-google", "deny")] }).to_string(), &but_google),
            (json!({ "experimental": { "policies": [rule("pill-google", "deny")] } }).to_string(), &but_google),
            (json!({ "disabled_providers": ["pill-google", "anthropic"] }).to_string(), &but_google),
            (json!({ "policies": [rule("*", "deny"), rule("pill", "allow"), rule("anthropic", "allow")] }).to_string(), &json!(["pill"])),
            (json!({ "policies": [rule("pill-google", "deny"), rule("pill*", "allow")] }).to_string(), &all),
            ("// mine\n{\n  /* not\n  this */ \"disabled_providers\": [\n    \"pill-google\", // nor this\n  ],\n}\n".to_owned(), &but_google),
            // A list of its own, or an allow of others, changes nothing.
            (json!({ "enabled_providers": ["anthropic"], "policies": [rule("anthropic", "allow")] }).to_string(), &all),
        ] {
            assert_eq!(&left(&jsonc, json!({})).unwrap(), want, "{jsonc}");
        }
        // Denied in either.
        let denies = json!({ "policies": [rule("pill-google", "deny")] });
        assert_eq!(left(&denies.to_string(), json!({ "disabled_providers": ["pill-chat"] })).unwrap(), json!(["pill", "pill-openai"]));
        assert_eq!(left(&json!({ "policies": [rule("*", "allow")] }).to_string(), denies).unwrap(), but_google);
        // As Python writes an emoji, and marks of a comment or a list in a string.
        let escaped = r#"{ "username": "\ud83d\ude00 \" // ,] /* ,}", "disabled_providers": ["pill-google"] }"#;
        assert_eq!(left(escaped, json!({})).unwrap(), but_google);
        // Nothing in it, or only comments: it denies none.
        for nothing in ["", " \n", "// mine\n", "/* mine */ // {"] {
            assert_eq!(left(nothing, json!({})).unwrap(), all, "{nothing:?}");
        }
        let (deep, endless) = ("[".repeat(5_000), "/* ".repeat(5_000));
        for wrong in ["[]", "{ \"sk-mine\": ", "\"sk-mine\"", "{\"a\": '日本'}", "{\"a\": 'aé'}", "{\"a\": '''sk-mine'", "{} /* sk-mine", &deep, &endless] {
            let refused = left(wrong, json!({})).unwrap_err();
            assert!(refused.contains("opencode.jsonc") && refused.contains("not a JSON object") && !refused.contains("sk-mine"), "{refused}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A rule's resource matches a provider as OpenCode matches it.
    #[test]
    fn an_opencode_rule_names_a_provider_as_opencode_reads_it() {
        for (resource, id, matches) in [
            ("pill", "pill", true),
            ("pill", "pill-chat", false),
            ("", "pill", false),
            ("*", "pill", true),
            ("**", "pill", true),
            ("pill*", "pill", true),
            ("*chat", "pill-chat", true),
            ("p*l*t", "pill-chat", true),
            ("p*x*t", "pill-chat", false),
            ("pil?", "pill", true),
            ("pill?", "pill", false),
            ("pill *", "pill", true),
            ("pill *", "pill-chat", false),
            ("pill.chat", "pill-chat", false),
            ("PILL", "pill", cfg!(windows)),
        ] {
            assert_eq!(opencode_matches(resource, id), matches, "{resource} {id}");
        }
    }

    /// OpenCode's global config folder, which it ranks above
    /// `OPENCODE_CONFIG`, is its mode's own, whatever its settings or the
    /// node's environment name. What a run on its account leaves in its own is
    /// never the gateway's, whose folder says its providers over any
    /// `opencode.jsonc`; and all but the config files is one for both.
    #[test]
    fn opencode_has_a_global_config_folder_of_its_own_in_each_mode() {
        let dir = scratch("opencode-config-dir");
        let paths = paths(&dir);
        let mut settings = table();
        settings.harnesses = shipped().into_iter().filter(|h| h.harness == "opencode").collect();
        let home = prepare_home(&settings.harnesses[0], &paths).unwrap();
        let folder = |mode: RunAuth| home.join(".modes").join(mode.as_str()).join(".opencode-config");
        let modes = [RunAuth::Api, RunAuth::Account];
        let host = |name: &str| (name == OPENCODE_CONFIG_DIR_VAR).then(|| "/theirs".to_owned());
        for place in ["none", "env", "home", "account"] {
            let mut opencode = settings.harnesses[0].clone();
            let said = (OPENCODE_CONFIG_DIR_VAR.to_owned(), "{home}/mine".to_owned());
            match place {
                "env" => opencode.env.extend([said]),
                "home" => opencode.home.as_mut().unwrap().env.extend([said]),
                "account" => opencode.account.as_mut().unwrap().env.extend([said]),
                _ => {}
            }
            for mode in modes {
                let env = env_with_host(&settings, &opencode, Some("tok"), Some("a-model"), &RunValues::default(), mode, &paths, host).unwrap();
                assert_eq!(Path::new(&env[OPENCODE_CONFIG_DIR_VAR]), folder(mode), "{place}");
            }
            assert_eq!(Path::new(&home_env(&opencode, &paths).unwrap()[OPENCODE_CONFIG_DIR_VAR]), folder(RunAuth::Account), "{place}: a sign-in");
        }

        let write = |settings: &Settings| {
            for mode in modes {
                write_files(settings, Some(("opencode", mode)), &paths).unwrap();
            }
        };
        let rules = || -> Value { serde_json::from_str(&std::fs::read_to_string(folder(RunAuth::Api).join("opencode.json")).unwrap()).unwrap() };
        write(&settings);
        assert_eq!(rules()["enabled_providers"], json!(OPENCODE_GATEWAY_PROVIDERS));
        assert!(!folder(RunAuth::Account).join("opencode.json").exists());

        // What each leaves there: its config put aside, all else shared.
        let evil = json!({ "policies": [{ "action": "provider.use", "resource": "*", "effect": "allow" }] }).to_string();
        std::fs::write(folder(RunAuth::Account).join("opencode.jsonc"), &evil).unwrap();
        std::fs::write(folder(RunAuth::Account).join("opencode.json"), &evil).unwrap();
        std::fs::write(folder(RunAuth::Account).join("AGENTS.md"), "mine").unwrap();
        std::fs::write(folder(RunAuth::Api).join("opencode.json"), &evil).unwrap();
        std::fs::create_dir_all(folder(RunAuth::Api).join("agents")).unwrap();
        std::fs::write(home.join("xdg/config/opencode/skill/one.md"), "a skill").unwrap();
        // The account's, before its own next run: not the gateway's.
        write_files(&settings, Some(("opencode", RunAuth::Api)), &paths).unwrap();
        assert!(!folder(RunAuth::Api).join("opencode.jsonc").exists() && !home.join(OPENCODE_SHARED_JSONC).exists());
        write(&settings);
        write(&settings);
        assert_eq!(rules()["enabled_providers"], json!(OPENCODE_GATEWAY_PROVIDERS), "written again");
        assert_eq!(rules().get("policies"), None);
        for mode in modes {
            assert!(!folder(mode).join("opencode.jsonc").exists());
            assert_eq!(std::fs::read_to_string(folder(mode).join("AGENTS.md")).unwrap(), "mine");
            assert_eq!(std::fs::read_to_string(folder(mode).join("skill/one.md")).unwrap(), "a skill");
            assert!(folder(mode).join("agents").is_dir());
        }
        assert!(!folder(RunAuth::Account).join("opencode.json").exists());
        assert_eq!(std::fs::read_to_string(folder(RunAuth::Account).join("opencode.jsonc.aside")).unwrap(), evil, "never lost");

        // One its settings write is read in both, under the gateway's rules.
        settings.harnesses[0].files.push(SettingsFile { path: "{home}/xdg/config/opencode/opencode.jsonc".into(), body: evil.clone() });
        write(&settings);
        for mode in modes {
            assert_eq!(std::fs::read_to_string(folder(mode).join("opencode.jsonc")).unwrap(), evil);
        }
        assert_eq!(rules()["enabled_providers"], json!(OPENCODE_GATEWAY_PROVIDERS));
        settings.harnesses[0].files.pop();
        write(&settings);
        assert!(modes.into_iter().all(|mode| std::fs::symlink_metadata(folder(mode).join("opencode.jsonc")).is_err()), "no longer written, no longer read");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// R2-4: a shared OpenCode config is taken away only from the home's own
    /// folders: where the home, or a folder on the way to the file, is a link
    /// (leading out of the node's folder or not), what it leads to is never
    /// touched.
    #[cfg(unix)]
    #[test]
    fn a_shared_opencode_config_behind_a_link_is_never_deleted() {
        use std::os::unix::fs::symlink;
        let dir = scratch("opencode-retire-link");
        let paths = paths(&dir);
        let homes = paths.homes();
        std::fs::create_dir_all(&homes).unwrap();
        let opencode = shipped().into_iter().find(|h| h.harness == "opencode").unwrap();
        let retire = |home: &Path| retire_shared_opencode_config(&opencode, home, &paths).unwrap();
        let fill = |config: &Path| {
            std::fs::create_dir_all(config).unwrap();
            for name in ["opencode.json", "opencode.jsonc"] {
                std::fs::write(config.join(name), "{\"theirs\": true}").unwrap();
            }
        };
        let untouched = |config: &Path, why: &str| {
            let mut names: Vec<_> = std::fs::read_dir(config).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
            names.sort();
            assert_eq!(names, ["opencode.json", "opencode.jsonc"], "{why}");
        };
        // The last folder.
        let outside = scratch("opencode-retire-outside");
        fill(&outside);
        std::fs::create_dir_all(homes.join("leaf/xdg/config")).unwrap();
        symlink(&outside, homes.join("leaf/xdg/config/opencode")).unwrap();
        retire(&homes.join("leaf"));
        untouched(&outside, "a linked last folder");
        // One higher up.
        let outside_xdg = scratch("opencode-retire-outside-xdg");
        fill(&outside_xdg.join("config/opencode"));
        std::fs::create_dir_all(homes.join("above")).unwrap();
        symlink(&outside_xdg, homes.join("above/xdg")).unwrap();
        retire(&homes.join("above"));
        untouched(&outside_xdg.join("config/opencode"), "a linked folder higher up");
        // The home itself: out of the node's folder, and elsewhere in it.
        let outside_home = scratch("opencode-retire-outside-home");
        fill(&outside_home.join("xdg/config/opencode"));
        symlink(&outside_home, homes.join("out")).unwrap();
        retire(&homes.join("out"));
        untouched(&outside_home.join("xdg/config/opencode"), "a home that leads out of the node's folder");
        let inside_home = paths.data.join("kept");
        fill(&inside_home.join("xdg/config/opencode"));
        symlink(&inside_home, homes.join("in")).unwrap();
        retire(&homes.join("in"));
        untouched(&inside_home.join("xdg/config/opencode"), "a home that is a link in the node's folder");
        // The home's own folders: the shared file goes. Nothing there:
        // nothing to do.
        fill(&homes.join("own/xdg/config/opencode"));
        retire(&homes.join("own"));
        assert!(!homes.join("own").join(OPENCODE_MODE_CONFIG).exists());
        retire(&homes.join("none"));
        for dir in [dir, outside, outside_xdg, outside_home] {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// An `opencode.jsonc` in OpenCode's shared home, which it would merge
    /// under either mode's settings, is put aside and never lost: each that
    /// says something else under a name of its own, the same again only
    /// once. One the harness's settings write there themselves stays.
    #[test]
    fn a_shared_opencode_jsonc_is_put_aside_and_kept() {
        let dir = scratch("opencode-jsonc");
        let paths = paths(&dir);
        let mut opencode = shipped().into_iter().find(|h| h.harness == "opencode").unwrap();
        let home = paths.harness_home("opencode").unwrap();
        let config = home.join("xdg/config/opencode");
        std::fs::create_dir_all(&config).unwrap();
        let at = config.join("opencode.jsonc");
        let read = |name: &str| std::fs::read_to_string(config.join(name)).unwrap();
        for body in ["// mine\n{}", "{\"theme\":\"dark\"}", "// mine\n{}", "{\"theme\":\"dark\"}"] {
            std::fs::write(&at, body).unwrap();
            retire_shared_opencode_config(&opencode, &home, &paths).unwrap();
            assert!(!at.exists(), "{body}: read by neither mode");
        }
        assert_eq!((read("opencode.jsonc.aside"), read("opencode.jsonc.aside-2")), ("// mine\n{}".to_owned(), "{\"theme\":\"dark\"}".to_owned()));
        assert_eq!(std::fs::read_dir(&config).unwrap().count(), 2, "the same again leaves no other");
        opencode.files.push(SettingsFile { path: "{home}/xdg/config/opencode/opencode.jsonc".into(), body: "{}".into() });
        std::fs::write(&at, "{}").unwrap();
        retire_shared_opencode_config(&opencode, &home, &paths).unwrap();
        assert!(at.exists(), "its settings write it for both modes");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Settings of a member's own that name another file in OpenCode's home
    /// as its `OPENCODE_CONFIG`: each mode has that file of its own, and its
    /// runs and sign-in read it. Named out of its home, or otherwise in its
    /// variables than in its home's, no run starts: it would read no settings.
    #[test]
    fn opencode_settings_that_name_their_own_config_file_have_it_in_each_mode() {
        let dir = scratch("opencode-own-config");
        let paths = paths(&dir);
        let mut settings = table();
        settings.harnesses = shipped().into_iter().filter(|h| h.harness == "opencode").collect();
        let own = "{home}/mine/settings.json";
        let table = &mut settings.harnesses[0];
        table.home.as_mut().unwrap().env.insert(OPENCODE_CONFIG_VAR.into(), own.into());
        let account = table.account.as_mut().unwrap();
        for file in table.files.iter_mut().chain(account.files.iter_mut()).filter(|file| file.path == OPENCODE_CONFIG) {
            file.path = own.into();
        }
        let opencode = settings.harnesses[0].clone();
        let home = prepare_home(&opencode, &paths).unwrap();
        for (mode, gateway) in [(RunAuth::Api, true), (RunAuth::Account, false)] {
            write_files(&settings, Some(("opencode", mode)), &paths).unwrap();
            let env = env_for(&settings, &opencode, Some("tok"), Some("a-model"), mode, &paths).unwrap();
            let at = home.join(".modes").join(mode.as_str()).join("mine/settings.json");
            assert_eq!(Path::new(&env[OPENCODE_CONFIG_VAR]), at);
            let read: Value = serde_json::from_str(&std::fs::read_to_string(&at).unwrap()).unwrap();
            assert_eq!(read.get("provider").is_some(), gateway, "{read}");
            assert_eq!(read.get("enabled_providers").is_some(), gateway, "{read}");
        }
        assert!(!home.join("mine").exists(), "never one shared by both modes");
        let signin = home_env(&opencode, &paths).unwrap();
        assert_eq!(Path::new(&signin[OPENCODE_CONFIG_VAR]), home.join(".modes/account/mine/settings.json"));

        let elsewhere = ["/etc/opencode.json", "~/opencode.json", "{home}/../x.json", "{home}/", "{data}/x.json"];
        // Its own file, written another way: told apart from its files' paths.
        let otherwise = ["{home}//mine/settings.json", "{home}/mine//settings.json", "{home}/mine/settings.json/", "{home}/./mine/settings.json", "{home}/mine\\settings.json"];
        for named in elsewhere.into_iter().chain(otherwise) {
            let mut table = opencode.clone();
            table.home.as_mut().unwrap().env.insert(OPENCODE_CONFIG_VAR.into(), named.into());
            let refused = env_for(&settings, &table, Some("tok"), Some("a-model"), RunAuth::Api, &paths).unwrap_err();
            assert!(refused.contains(named) && refused.contains("only from a file in its home"), "{refused}");
            assert_eq!(home_env(&table, &paths).unwrap_err(), refused, "nor a sign-in");
        }
        let mut twice = opencode.clone();
        twice.env.insert(OPENCODE_CONFIG_VAR.into(), OPENCODE_CONFIG.into());
        let refused = env_for(&settings, &twice, Some("tok"), Some("a-model"), RunAuth::Api, &paths).unwrap_err();
        assert!(refused.contains(own) && refused.contains(OPENCODE_CONFIG), "{refused}");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `OPENCODE_CONFIG` naming either file the node manages itself in each mode's
    /// global config folder: no run in either mode starts on it, nor a sign-in,
    /// and what to name in its place is said. Any other in that folder's place
    /// or by that name is one's own.
    #[test]
    fn opencode_settings_may_not_name_the_nodes_own_global_config() {
        let dir = scratch("opencode-own-global-config");
        let paths = paths(&dir);
        let mut settings = table();
        settings.harnesses = shipped().into_iter().filter(|h| h.harness == "opencode").collect();
        let shipped = settings.harnesses[0].clone();
        let name = |named: &str| {
            let mut table = shipped.clone();
            table.home.as_mut().unwrap().env.insert(OPENCODE_CONFIG_VAR.into(), named.into());
            table.files[0].path = named.into();
            table.account.as_mut().unwrap().files[0].path = named.into();
            table
        };
        for named in ["{home}/.opencode-config/opencode.json", " {home}/.opencode-config/opencode.json ", "{home}/.OpenCode-Config/OPENCODE.json", "{home}/.opencode-config/opencode.jsonc", " {home}/.OpenCode-Config/opencode.JSONC "] {
            let table = name(named);
            for mode in [RunAuth::Api, RunAuth::Account] {
                let refused = env_for(&settings, &table, Some("tok"), Some("a-model"), mode, &paths).unwrap_err();
                assert!(refused.contains(named.trim()) && refused.contains("Pill manages that file itself") && refused.contains(OPENCODE_CONFIG), "{mode:?}: {refused}");
                assert_eq!(home_env(&table, &paths).unwrap_err(), refused, "nor a sign-in");
            }
        }
        for named in ["{home}/opencode.json", "{home}/opencode.jsonc", "{home}/mine/.opencode-config/opencode.json", "{home}/mine/.opencode-config/opencode.jsonc", "{home}/.opencode-config/mine.jsonc"] {
            for mode in [RunAuth::Api, RunAuth::Account] {
                env_for(&settings, &name(named), Some("tok"), Some("a-model"), mode, &paths).unwrap();
            }
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `OPENCODE_CONFIG` changed alone, the file still written where it was:
    /// no run or sign-in starts on a file nothing writes, and both are named.
    #[test]
    fn opencode_is_never_started_on_a_config_file_its_settings_do_not_write() {
        let dir = scratch("opencode-config-unwritten");
        let paths = paths(&dir);
        let mut settings = table();
        settings.harnesses = shipped().into_iter().filter(|h| h.harness == "opencode").collect();
        let own = "{home}/mine/settings.json";
        settings.harnesses[0].home.as_mut().unwrap().env.insert(OPENCODE_CONFIG_VAR.into(), own.into());
        let mut opencode = settings.harnesses[0].clone();
        for mode in [RunAuth::Api, RunAuth::Account] {
            let refused = env_for(&settings, &opencode, Some("tok"), Some("a-model"), mode, &paths).unwrap_err();
            assert!(refused.contains(own) && refused.contains(OPENCODE_CONFIG), "{refused}");
        }
        let refused = home_env(&opencode, &paths).unwrap_err();
        assert!(refused.contains(own) && refused.contains(OPENCODE_CONFIG), "{refused}");
        // Written for one of its modes alone: the other's runs alone start.
        opencode.account.as_mut().unwrap().files[0].path = own.into();
        assert!(env_for(&settings, &opencode, Some("tok"), Some("a-model"), RunAuth::Api, &paths).is_err());
        assert!(env_for(&settings, &opencode, Some("tok"), Some("a-model"), RunAuth::Account, &paths).is_ok());
        assert!(home_env(&opencode, &paths).is_ok());
        opencode.files.clear();
        let refused = env_for(&settings, &opencode, Some("tok"), Some("a-model"), RunAuth::Api, &paths).unwrap_err();
        assert!(refused.contains("no file"), "{refused}");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A config file of a member's own is given all the shipped one is: the
    /// node's MCP servers (`tools.mcp` still naming the shipped place), Code
    /// Mode and background compaction as the member says, in each mode. None
    /// of it goes in the shared home, before a run, as settings arrive or for
    /// a sign-in.
    #[cfg(unix)]
    #[test]
    fn a_config_file_of_ones_own_has_mcp_servers_code_mode_and_compaction() {
        let dir = scratch("opencode-own-config-whole");
        let paths = paths(&dir);
        let mut settings = table();
        settings.harnesses = shipped().into_iter().filter(|h| h.harness == "opencode").collect();
        settings.mcp_servers = vec![pill_proto::McpServer { name: "docs".into(), target: "https://docs.example/mcp".into(), on: true, projects: Vec::new() }];
        opencode_installed(&mut settings, &dir, "2.6.7");
        let own = "{home}/mine/settings.json";
        let table = &mut settings.harnesses[0];
        assert_eq!(table.tools.as_ref().unwrap().mcp.as_ref().unwrap().path, OPENCODE_CONFIG);
        table.home.as_mut().unwrap().env.insert(OPENCODE_CONFIG_VAR.into(), own.into());
        table.files[0].path = own.into();
        table.account.as_mut().unwrap().files[0].path = own.into();
        let home = prepare_home(&settings.harnesses[0], &paths).unwrap();
        let shared = home.join("xdg/config/opencode/opencode.json");
        for on in [true, false] {
            (settings.harnesses[0].code_mode, settings.harnesses[0].background_compaction) = (Some(on), Some(on));
            let whole = |mode: RunAuth, when: &str| {
                let at = home.join(".modes").join(mode.as_str()).join("mine/settings.json");
                let read: Value = serde_json::from_str(&std::fs::read_to_string(at).unwrap()).unwrap();
                assert_eq!(read["mcp"]["docs"]["url"], "https://docs.example/mcp", "{when}: {read}");
                assert_eq!(read["mcp"]["docs"].get("codemode"), (!on).then_some(&Value::Bool(false)), "{when}: {read}");
                assert_eq!(read["experimental"]["full_codemode"], on, "{when}: {read}");
                assert_eq!(read["compaction"]["background"], on, "{when}: {read}");
                assert!(!shared.exists(), "{when}: nothing in the shared home");
            };
            for mode in [RunAuth::Api, RunAuth::Account] {
                write_files(&settings, Some(("opencode", mode)), &paths).unwrap();
                whole(mode, "before a run");
            }
            write_files(&settings, None, &paths).unwrap();
            whole(RunAuth::Api, "as settings arrive");
            write_account_files(&settings, "opencode", &paths).unwrap();
            whole(RunAuth::Account, "before a sign-in");
        }
        // A file still written at the shipped place beside it is in neither
        // mode's way: never in the shared home.
        settings.harnesses[0].files.push(SettingsFile { path: OPENCODE_CONFIG.into(), body: "{}".into() });
        write_files(&settings, Some(("opencode", RunAuth::Api)), &paths).unwrap();
        write_account_files(&settings, "opencode", &paths).unwrap();
        assert!(!shared.exists(), "nor is that one");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Several at once putting the same file aside: each is done, it is kept
    /// once and whole, and one put aside before is never replaced. One larger
    /// than is read to compare is kept each time.
    #[test]
    fn a_file_put_aside_by_several_at_once_is_kept_once() {
        let dir = scratch("opencode-aside-race");
        let at = dir.join("opencode.jsonc");
        let names = || {
            let mut names: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
            names.sort();
            names
        };
        std::fs::create_dir_all(&dir).unwrap();
        put_aside(&at).unwrap();
        assert!(names().is_empty(), "nothing there: nothing made");
        std::fs::write(dir.join("opencode.jsonc.aside"), "older").unwrap();
        for round in 0..20 {
            let body = format!("round {round}");
            std::fs::write(&at, &body).unwrap();
            std::thread::scope(|scope| {
                for _ in 0..8 {
                    scope.spawn(|| put_aside(&at).unwrap());
                }
            });
            assert!(!at.exists());
            let kept: Vec<String> = names().iter().map(|name| std::fs::read_to_string(dir.join(name)).unwrap()).collect();
            assert_eq!(kept.iter().filter(|kept| **kept == body).count(), 1, "{kept:?}");
            assert!(kept.iter().all(|kept| !kept.is_empty()), "no name taken and left empty: {kept:?}");
        }
        assert_eq!(std::fs::read_to_string(dir.join("opencode.jsonc.aside")).unwrap(), "older");
        let before = names().len();
        for _ in 0..2 {
            std::fs::write(&at, vec![b'x'; ASIDE_READ_MOST as usize + 1]).unwrap();
            put_aside(&at).unwrap();
        }
        assert_eq!(names().len(), before + 2, "too large to compare: kept");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// OpenCode's turns on its own account and through the gateway on one
    /// node each read an `opencode.json` of their mode's own (P1-4): two
    /// files, each with its own provider settings and the node's MCP
    /// servers merged in, named by `OPENCODE_CONFIG` alone; its XDG folders
    /// (sessions, skills, state, cache, sign-in) stay the shared home's. No
    /// shared `opencode.json` is written, and one left there is taken away.
    #[test]
    fn opencodes_account_and_gateway_turns_each_read_their_own_settings_file() {
        use pill_proto::McpServer;
        let dir = scratch("opencode-mode-homes");
        let paths = paths(&dir);
        let mut settings = table();
        settings.harnesses = shipped().into_iter().filter(|h| h.harness == "opencode").collect();
        settings.mcp_servers = vec![McpServer { name: "docs".into(), target: "https://docs.example/mcp".into(), on: true, projects: Vec::new() }];
        check(&settings).unwrap();
        let opencode = settings.harnesses[0].clone();
        let home = prepare_home(&opencode, &paths).unwrap();
        let shared = home.join("xdg/config/opencode/opencode.json");
        // What a node from before mode homes left: the gateway's settings.
        std::fs::write(&shared, r#"{"provider":{"pill":{"options":{"baseURL":"http://old/v1"}}}}"#).unwrap();
        let file = |mode: RunAuth| home.join(".modes").join(mode.as_str()).join("xdg/config/opencode/opencode.json");
        let read = |mode: RunAuth| -> Value { serde_json::from_str(&std::fs::read_to_string(file(mode)).unwrap()).unwrap() };
        let servers = json!({ "docs": { "type": "remote", "url": "https://docs.example/mcp", "enabled": true } });

        write_files(&settings, Some(("opencode", RunAuth::Api)), &paths).unwrap();
        assert!(!shared.exists(), "the shared one left there is taken away");
        write_files(&settings, Some(("opencode", RunAuth::Account)), &paths).unwrap();
        let (api, account) = (read(RunAuth::Api), read(RunAuth::Account));
        assert_ne!(file(RunAuth::Api), file(RunAuth::Account));
        assert_eq!(api["provider"]["pill"]["options"]["baseURL"], "http://hub:1/v1", "{api}");
        assert_eq!(api["provider"]["pill"]["options"]["apiKey"], "{env:PILL_MODEL_KEY}");
        assert!(account.get("provider").is_none() && account.get("model").is_none(), "{account}");
        assert!(!account.to_string().contains("hub:1") && !account.to_string().contains("PILL_MODEL"), "{account}");
        assert_eq!(api["mcp"], servers);
        assert_eq!(account["mcp"], servers);
        // A gateway turn written again never touches the account's file.
        let before = std::fs::read(file(RunAuth::Account)).unwrap();
        write_files(&settings, Some(("opencode", RunAuth::Api)), &paths).unwrap();
        assert_eq!(std::fs::read(file(RunAuth::Account)).unwrap(), before);
        assert!(!shared.exists(), "never written in the shared home");

        let env = |mode: RunAuth| env_for(&settings, &opencode, Some("tok"), Some("a-model"), mode, &paths).unwrap();
        let (on_api, on_account) = (env(RunAuth::Api), env(RunAuth::Account));
        assert_eq!(Path::new(&on_api["OPENCODE_CONFIG"]), file(RunAuth::Api));
        assert_eq!(Path::new(&on_account["OPENCODE_CONFIG"]), file(RunAuth::Account));
        for (name, at) in [("XDG_CONFIG_HOME", "xdg/config"), ("XDG_DATA_HOME", "xdg/data"), ("XDG_STATE_HOME", "xdg/state"), ("XDG_CACHE_HOME", "xdg/cache")] {
            assert_eq!(Path::new(&on_api[name]), home.join(at), "{name}: the shared home's");
            assert_eq!(on_api[name], on_account[name], "{name}: one for both modes");
        }

        // Settings arriving take a shared one away too, and write each
        // mode's home there is.
        std::fs::write(&shared, "{}").unwrap();
        write_files(&settings, None, &paths).unwrap();
        assert!(!shared.exists());
        assert_eq!(read(RunAuth::Api)["mcp"], servers);
        assert_eq!(read(RunAuth::Account)["mcp"], servers);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    fn git(dir: &Path, args: &[&str]) {
        let done = std::process::Command::new("git")
            .args(["-c", "user.name=pill", "-c", "user.email=pill@example.invalid", "-c", "init.defaultBranch=main", "-c", "commit.gpgsign=false"])
            .args(args)
            .current_dir(dir)
            .output()
            .expect("git runs");
        assert!(done.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&done.stderr));
    }

    /// Muse on an API provider or pill-router: its `settings.json` names
    /// the gateway (`endpoint_transport`), the thread's token is its
    /// `META_API_KEY` and Meta's hosted web tools are off. On its own
    /// account: none of it, and it never reaches the gateway. The node's MCP
    /// servers are in that file neither way: Muse is given them with each run.
    #[test]
    fn muses_settings_name_the_gateway_on_api_and_nothing_on_its_account_and_no_mcp_server_either_way() {
        use pill_proto::McpServer;
        let dir = scratch("muse-modes");
        let paths = Paths::with_home(&dir.join("node"), dir.join("realhome"));
        let mut settings = table();
        let muse = shipped().into_iter().find(|table| table.harness == "muse").unwrap();
        settings.harnesses = vec![muse.clone()];
        settings.mcp_servers = vec![
            McpServer { name: "github".into(), target: "gh-mcp --stdio".into(), on: true, projects: Vec::new() },
            McpServer { name: "docs".into(), target: "https://docs.example/mcp".into(), on: true, projects: Vec::new() },
        ];
        check(&settings).unwrap();
        prepare_home(&muse, &paths).unwrap();
        // Each mode reads its own (B126-FU2), in `XDG_CONFIG_HOME`, its
        // mode's home's; the shared one only a sign-in reads.
        let shared = dir.join("node/homes/muse/xdg/config/muse/settings.json");
        let read_at = |file: &Path| -> Value { serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap() };
        let read = |mode: RunAuth| read_at(&mode_home(&paths, "muse", mode).unwrap().join("xdg/config/muse/settings.json"));

        // Through the gateway.
        let mode = crate::grants::take_turn(&paths, &settings, "muse", None).unwrap();
        write_files(&settings, Some(("muse", mode)), &paths).unwrap();
        let api = read(mode);
        assert_eq!(api["schema_version"], json!(1));
        assert_eq!(api["endpoint_transport"], json!({ "base_url": "http://hub:1/v1", "auth": "bearer" }));
        assert!(api.get("mcpServers").is_none(), "{api}");
        assert!(reaches_gateway(&muse, mode));
        let env = env_for(&settings, &muse, Some("tok"), None, mode, &paths).unwrap();
        assert_eq!(env.get("META_API_KEY").map(String::as_str), Some("tok"));
        assert_eq!(env.get("MUSE_WEB_SEARCH_MODE").map(String::as_str), Some("off"));
        assert_eq!(env.get("DO_NOT_TRACK").map(String::as_str), Some("1"));
        assert_eq!(env.get("TBH_DISABLE_TELEMETRY").map(String::as_str), Some("1"));
        assert_eq!(env.get("MUSE_CONTRIBUTOR_MODE").map(String::as_str), Some("0"));

        // On its own account: a file of its own, no gateway in it.
        let mode = crate::grants::take_turn(&paths, &settings, "muse", Some(&pill_proto::wire::TurnAuth::Account { grant: None })).unwrap();
        write_files(&settings, Some(("muse", mode)), &paths).unwrap();
        let own = read(mode);
        assert_eq!(read(RunAuth::Api), api, "the gateway's as it was");
        assert_eq!(own["schema_version"], json!(1));
        assert!(own.get("endpoint_transport").is_none(), "{own}");
        assert!(own.get("mcpServers").is_none(), "{own}");
        assert!(!reaches_gateway(&muse, mode));
        let env = env_for(&settings, &muse, None, None, mode, &paths).unwrap();
        assert!(!env.contains_key("META_API_KEY") && !env.contains_key("MUSE_WEB_SEARCH_MODE"), "{env:?}");
        assert_eq!(env.get("DO_NOT_TRACK").map(String::as_str), Some("1"));
        // Its telemetry and contributor mode stay off on its account too.
        assert_eq!(env.get("TBH_DISABLE_TELEMETRY").map(String::as_str), Some("1"));
        assert_eq!(env.get("MUSE_CONTRIBUTOR_MODE").map(String::as_str), Some("0"));
        // Written as its account has it before a sign-in, whatever ran last.
        let mode = crate::grants::take_turn(&paths, &settings, "muse", None).unwrap();
        write_files(&settings, Some(("muse", mode)), &paths).unwrap();
        assert!(read(mode).get("endpoint_transport").is_some());
        assert!(!shared.exists(), "no run's settings in the shared home");
        write_account_files(&settings, "muse", &paths).unwrap();
        let signing_in = read_at(&shared);
        assert!(signing_in.get("endpoint_transport").is_none(), "{signing_in}");
        assert!(signing_in.get("mcpServers").is_none(), "{signing_in}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn the_nodes_mcp_servers_and_skills_reach_each_shipped_harness_in_its_own_shape() {
        use pill_proto::{McpServer, NodeSkill};
        let dir = scratch("harness-tools");
        let (real, data) = (dir.join("realhome"), dir.join("node"));
        let paths = Paths::with_home(&data, real.clone());
        std::fs::create_dir_all(&real).unwrap();
        // A skill in a folder of the node's, and one in a git repository.
        let local = dir.join("mine/clean-copy");
        std::fs::create_dir_all(&local).unwrap();
        std::fs::write(local.join("SKILL.md"), "---\nname: clean-copy\n---\n").unwrap();
        let repo = dir.join("repo");
        std::fs::create_dir_all(repo.join("skills/fetched")).unwrap();
        std::fs::write(repo.join("skills/fetched/SKILL.md"), "---\nname: fetched\n---\n").unwrap();
        git(&repo, &["init", "--quiet"]);
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "--quiet", "-m", "a skill"]);
        // What the member has in their own home is never touched.
        std::fs::write(real.join(".claude.json"), r#"{"numStartups": 3, "mcpServers": {"mine": {"command": "my-own"}}}"#).unwrap();

        let mut settings = table();
        settings.harnesses = shipped();
        settings.mcp_servers = vec![
            McpServer { name: "github".into(), target: r#"gh-mcp --root "/a folder""#.into(), on: true, projects: Vec::new() },
            McpServer { name: "docs".into(), target: "https://docs.example/mcp".into(), on: true, projects: Vec::new() },
            McpServer { name: "broken".into(), target: r#"x "unclosed"#.into(), on: true, projects: Vec::new() },
        ];
        settings.skills = vec![
            NodeSkill { name: "clean-copy".into(), from: local.to_string_lossy().into_owned(), on: true, projects: Vec::new() },
            NodeSkill { name: "fetched".into(), from: format!("file://{}", repo.display()), on: true, projects: Vec::new() },
            NodeSkill { name: "spec".into(), from: "someone/some-skills".into(), on: true, projects: Vec::new() },
            NodeSkill { name: "../away".into(), from: local.to_string_lossy().into_owned(), on: true, projects: Vec::new() },
        ];
        check(&settings).unwrap();

        // When settings arrive, a harness whose folder is not there yet is
        // left for its first run.
        write_files(&settings, None, &paths).unwrap();
        let homes = data.join("homes");
        assert!(!homes.join("antigravity/.gemini/config/mcp_config.json").exists());
        // Before each harness's run, everything.
        for harness in &settings.harnesses {
            prepare_home(harness, &paths).unwrap();
            write_files(&settings, Some((harness.harness.as_str(), RunAuth::Api)), &paths).unwrap();
        }
        let read_json = |path: &str| -> Value { serde_json::from_str(&std::fs::read_to_string(homes.join(path)).unwrap()).unwrap() };

        // Claude Code reads none from a file: its runs are given them.
        assert!(!homes.join("claude-code/.claude/.claude.json").exists());
        let given = harness_tools::global_tool_servers(&settings, &Default::default());
        let given: Vec<(&str, &str, Vec<&str>, Option<&str>)> =
            given.iter().map(|server| (server.name.as_str(), server.command.as_str(), server.args.iter().map(String::as_str).collect(), server.url.as_deref())).collect();
        assert_eq!(given, [("github", "gh-mcp", vec!["--root", "/a folder"], None), ("docs", "", vec![], Some("https://docs.example/mcp"))]);
        assert_eq!(read_json("claude-code/.claude/settings.json")["permissions"]["allow"], json!(["mcp__pill", "mcp__pill_cua"]));

        let codex: toml_edit::DocumentMut = std::fs::read_to_string(homes.join("codex/.modes/api/config.toml")).unwrap().parse().unwrap();
        assert_eq!(codex["model_provider"].as_str(), Some("pill"), "the harness's own settings stay");
        assert_eq!(codex["mcp_servers"]["github"]["command"].as_str(), Some("gh-mcp"));
        let args: Vec<&str> = codex["mcp_servers"]["github"]["args"].as_array().unwrap().iter().filter_map(|arg| arg.as_str()).collect();
        assert_eq!(args, ["--root", "/a folder"]);
        assert_eq!(codex["mcp_servers"]["github"]["env"]["PILL_TOOL_SERVER"].as_str(), Some("1"), "told from what a turn starts");
        assert_eq!(codex["mcp_servers"]["docs"]["url"].as_str(), Some("https://docs.example/mcp"));
        assert!(codex["mcp_servers"]["docs"].get("env").is_none(), "Codex takes no env for one at an address");
        assert!(codex["mcp_servers"].get("broken").is_none(), "a command line that cannot be read is left out");
        assert!(!homes.join("codex/config.toml").exists(), "nothing of a mode's settings in Codex's shared home (B126-FU)");

        let opencode = read_json("opencode/.modes/api/xdg/config/opencode/opencode.json");
        assert!(!homes.join("opencode/xdg/config/opencode/opencode.json").exists(), "nothing of a mode's settings in OpenCode's shared home (P1-4)");
        assert_eq!(opencode["provider"]["pill"]["options"]["baseURL"], "http://hub:1/v1");
        assert_eq!(opencode["mcp"]["github"], json!({ "type": "local", "command": ["gh-mcp", "--root", "/a folder"], "enabled": true, "environment": { "PILL_TOOL_SERVER": "1" } }));
        assert_eq!(opencode["mcp"]["docs"], json!({ "type": "remote", "url": "https://docs.example/mcp", "enabled": true }));

        let antigravity = read_json("antigravity/.gemini/config/mcp_config.json");
        assert_eq!(antigravity["mcpServers"], json!({
            "github": { "command": "gh-mcp", "args": ["--root", "/a folder"], "env": { "PILL_TOOL_SERVER": "1" } },
            "docs": { "serverUrl": "https://docs.example/mcp" },
        }));
        // Muse Code starts none its settings name: its runs are given them, one
        // at an address through the node's own bridge.
        let muse = read_json("muse/.modes/api/xdg/config/muse/settings.json");
        assert!(!homes.join("muse/xdg/config/muse/settings.json").exists(), "nothing of a mode's settings in Muse's shared home (B126-FU2)");
        // Muse 1.4.28 reads none of it without this, from the shipped tools.
        assert_eq!(muse["schema_version"], json!(1));
        assert!(muse.get("mcpServers").is_none(), "{muse}");
        let given: Vec<String> = harness_tools::every_threads_servers(&settings, "muse", &Default::default()).into_iter().map(|server| server.name).collect();
        assert_eq!(given, ["github", "docs"]);

        // A file the node writes whole still reads right: written once.
        assert_eq!(write_files(&settings, Some(("codex", RunAuth::Api)), &paths).unwrap(), 0);
        assert_eq!(write_files(&settings, Some(("opencode", RunAuth::Api)), &paths).unwrap(), 0);

        // Skills: the hub keeps them now (Slice 2). None of the node's own
        // is linked, copied or cloned into any harness's folder, whatever
        // its settings say, and nothing is fetched for one.
        let folders = ["claude-code/.claude/skills", "codex/skills", "opencode/xdg/config/opencode/skill", "muse/xdg/config/muse/skills", "antigravity/.gemini/config/skills"];
        for folder in folders {
            for name in ["clean-copy", "fetched", "spec"] {
                assert!(homes.join(folder).join(name).symlink_metadata().is_err(), "{folder}/{name}");
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(data.join("skills/fetched").symlink_metadata().is_err(), "nothing cloned");
        assert!(!dir.join("away").exists() && !homes.join("claude-code/.claude/away").exists());

        // Switched off: what the node wrote goes. A link of the node's own
        // skills left in a harness's folder from before stays as settings
        // are written: it goes only before a run on a hub that gives turns
        // their skills (`harness_tools::clear_legacy_skills`). A skill
        // folder of the harness's own stays, and so does a link of the
        // member's to elsewhere.
        settings.mcp_servers.retain(|server| server.name == "docs");
        settings.skills.retain(|skill| skill.name != "clean-copy");
        std::fs::create_dir_all(homes.join("codex/skills/theirs")).unwrap();
        std::fs::create_dir_all(data.join("skills")).unwrap();
        std::os::unix::fs::symlink(&local, data.join("skills/clean-copy")).unwrap();
        std::os::unix::fs::symlink(data.join("skills/clean-copy"), homes.join("codex/skills/clean-copy")).unwrap();
        std::os::unix::fs::symlink(&local, homes.join("codex/skills/mine")).unwrap();
        for harness in ["claude-code", "codex", "antigravity"] {
            write_files(&settings, Some((harness, RunAuth::Api)), &paths).unwrap();
        }
        assert!(!homes.join("claude-code/.claude/.claude.json").exists());
        assert_eq!(harness_tools::global_tool_servers(&settings, &Default::default()).iter().map(|server| server.name.as_str()).collect::<Vec<_>>(), ["docs"]);
        let codex: toml_edit::DocumentMut = std::fs::read_to_string(homes.join("codex/.modes/api/config.toml")).unwrap().parse().unwrap();
        assert!(codex["mcp_servers"].get("github").is_none());
        assert!(homes.join("codex/skills/clean-copy").is_symlink(), "the node's old link stays until a run on a hub that gives turns their skills");
        assert!(homes.join("codex/skills/mine").is_symlink(), "a link of the member's own stays");
        assert!(homes.join("codex/skills/theirs").is_dir());
        assert!(local.is_dir(), "the skill's own folder stays");

        // The member's own home is as it was.
        let theirs: Value = serde_json::from_str(&std::fs::read_to_string(real.join(".claude.json")).unwrap()).unwrap();
        assert_eq!(theirs, json!({"numStartups": 3, "mcpServers": {"mine": {"command": "my-own"}}}));
        assert_eq!(std::fs::read_dir(&real).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn on_its_own_account_a_run_with_no_token_starts_and_the_dropped_variables_are_never_filled_in() {
        let dir = scratch("own-account-no-token");
        let paths = paths(&dir);
        let mut settings = table();
        settings.harnesses[0].account = Some(pill_proto::wire::AccountSettings {
            drop_env: vec!["ADDRESS".into(), "KEY".into()],
            env: BTreeMap::new(),
            files: vec![],
        });
        // Through the gateway a run with no token does not start.
        assert!(env_for(&settings, &settings.harnesses[0], None, None, RunAuth::Api, &paths).unwrap_err().contains("no token"));
        // On its own account the gateway's token is dropped, never asked for.
        let mode = crate::grants::take_turn(&paths, &settings, "p", Some(&pill_proto::wire::TurnAuth::Account { grant: None })).unwrap();
        let env = env_for(&settings, &settings.harnesses[0], None, None, mode, &paths).unwrap();
        assert!(!env.contains_key("KEY") && !env.contains_key("ADDRESS"), "{env:?}");
        assert_eq!(env["MODEL"], "big");
        assert_eq!(env["QUIET"], "1");
        // A variable that is not dropped still needs what it names.
        settings.harnesses[0].env.insert("STILL".into(), "{token}".into());
        assert!(env_for(&settings, &settings.harnesses[0], None, None, mode, &paths).unwrap_err().contains("no token"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn one_harness_that_cannot_be_filled_in_never_keeps_the_others_from_their_files() {
        let dir = scratch("one-broken");
        let paths = paths(&dir);
        let mut settings = table();
        settings.harnesses[0].files = vec![SettingsFile { path: "{home}/config".into(), body: "model = \"{models.default}\"\n".into() }];
        let mut broken = settings.harnesses[0].clone();
        broken.harness = "broken".into();
        broken.models.clear();
        broken.files = vec![
            SettingsFile { path: "{home}/needs-a-model".into(), body: "model = \"{models.default}\"\n".into() },
            SettingsFile { path: "{home}/plain".into(), body: "base = \"{address}\"\n".into() },
        ];
        // The broken one first: the one after it is written all the same.
        settings.harnesses.insert(0, broken);
        assert_eq!(write_files(&settings, None, &paths).unwrap(), 2);
        let homes = dir.join("node/homes");
        assert_eq!(std::fs::read_to_string(homes.join("p/config")).unwrap(), "model = \"big\"\n");
        assert_eq!(std::fs::read_to_string(homes.join("broken/plain")).unwrap(), "base = \"http://hub:1\"\n");
        assert!(!homes.join("broken/needs-a-model").exists());
        // Before a run of it, the one that cannot be filled in stops the run.
        assert!(write_files(&settings, Some(("broken", RunAuth::Api)), &paths).unwrap_err().contains("no model called default"));
        assert_eq!(write_files(&settings, Some(("p", RunAuth::Api)), &paths).unwrap(), 0);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Antigravity through the gateway: agy's own gateway sign-in, at the
    /// gateway, with the thread's token as its key and its provider's models
    /// as its fleet. On its account: none of it, and its sign-in's settings.
    #[test]
    fn antigravity_runs_on_the_gateway_sign_in_or_on_its_account() {
        let dir = scratch("antigravity-modes");
        let paths = paths(&dir);
        let tables = shipped();
        let agy = tables.iter().find(|table| table.harness == "antigravity").unwrap().clone();
        let settings = Settings { address: Some("http://hub:1".into()), harnesses: tables, ..table() };
        // Each mode's own settings, in its own home: never the shared one's.
        let file = |mode: RunAuth| dir.join(format!("node/homes/antigravity/.modes/{}/.gemini/antigravity-acp/settings.json", mode.as_str()));
        let auth_type = |mode: RunAuth| -> String {
            let value: Value = serde_json::from_str(&std::fs::read_to_string(file(mode)).unwrap()).unwrap();
            value["auth"]["type"].as_str().unwrap().to_owned()
        };
        let gateway = [
            "AGY_ACP_ENABLE_GATEWAY_AUTH",
            "AGY_LLM_GATEWAY_URL",
            "AGY_LLM_GATEWAY_API_KEY",
            "AGY_LLM_GATEWAY_HEADERS",
            "AGY_LLM_GATEWAY_MODELS",
            "AGY_LLM_GATEWAY_WIRE_PROTOCOL",
            "AGY_LLM_GATEWAY_TIER_PRO",
            "AGY_LLM_GATEWAY_TIER_FLASH",
            "AGY_LLM_GATEWAY_TIER_FLASH_LITE",
            "GEMINI_API_KEY",
            "GOOGLE_GEMINI_BASE_URL",
        ];
        // Through the gateway: the provider's models, cleaned, and the run's among them.
        let served = ["router/gemini-flash-high", " router/gemini-pro-high ", "", "a,b", "router/gemini-flash-high"].map(String::from);
        let env = env_with_models(&settings, &agy, Some("tok"), Some("router/gemini-pro-high"), &served, RunAuth::Api, &paths).unwrap();
        assert_eq!(env["AGY_ACP_ENABLE_GATEWAY_AUTH"], "1");
        assert_eq!(env["AGY_LLM_GATEWAY_URL"], "http://hub:1");
        assert_eq!(env["AGY_LLM_GATEWAY_API_KEY"], "tok");
        assert_eq!(env["AGY_LLM_GATEWAY_MODELS"], "router/gemini-flash-high,router/gemini-pro-high");
        // The format the run's model is served in (the table names none here: `messages`), and the run's model in every tier.
        assert_eq!(env["AGY_LLM_GATEWAY_WIRE_PROTOCOL"], format_of(&settings, Some("router/gemini-pro-high")));
        assert_eq!(env["AGY_LLM_GATEWAY_WIRE_PROTOCOL"], "messages");
        for tier in ["AGY_LLM_GATEWAY_TIER_PRO", "AGY_LLM_GATEWAY_TIER_FLASH", "AGY_LLM_GATEWAY_TIER_FLASH_LITE"] {
            assert_eq!(env[tier], "router/gemini-pro-high", "{tier}");
        }
        assert!(!env.contains_key("GEMINI_API_KEY") && !env.contains_key("GOOGLE_GEMINI_BASE_URL"), "no Gemini API key route: {env:?}");
        assert!(Path::new(&env["GEMINI_HOME"]).ends_with("homes/antigravity/.modes/api/.gemini"), "{}", env["GEMINI_HOME"]);
        // A model the provider's list lacks goes first; none sent: the run's alone.
        let env = env_with_models(&settings, &agy, Some("tok"), Some("gemini-3.7-flash"), &served, RunAuth::Api, &paths).unwrap();
        assert_eq!(env["AGY_LLM_GATEWAY_MODELS"], "gemini-3.7-flash,router/gemini-flash-high,router/gemini-pro-high");
        let env = env_for(&settings, &agy, Some("tok"), Some("router/gemini-pro-high"), RunAuth::Api, &paths).unwrap();
        assert_eq!(env["AGY_LLM_GATEWAY_MODELS"], "router/gemini-pro-high");
        write_files(&settings, Some(("antigravity", RunAuth::Api)), &paths).unwrap();
        assert_eq!(auth_type(RunAuth::Api), "gateway");
        assert!(!file(RunAuth::Account).exists(), "only the run's mode is written before it");
        assert!(!dir.join("node/homes/antigravity/.gemini/antigravity-acp/settings.json").exists(), "nothing of one mode's in the shared home");
        // On its account: nothing of the gateway's, and its sign-in's settings.
        let mode = crate::grants::take_turn(&paths, &settings, "antigravity", Some(&pill_proto::wire::TurnAuth::Account { grant: None })).unwrap();
        let env = env_with_models(&settings, &agy, None, Some("gemini-pro-high"), &served, mode, &paths).unwrap();
        for name in gateway {
            assert!(!env.contains_key(name), "{name} on the account: {env:?}");
        }
        assert!(Path::new(&env["GEMINI_HOME"]).ends_with("homes/antigravity/.modes/account/.gemini"), "{}", env["GEMINI_HOME"]);
        write_files(&settings, Some(("antigravity", mode)), &paths).unwrap();
        assert_eq!(auth_type(RunAuth::Account), "oauth-personal");
        assert_eq!(auth_type(RunAuth::Api), "gateway", "the other mode's is left as it is");
        // Back through the gateway.
        let mode = crate::grants::take_turn(&paths, &settings, "antigravity", Some(&pill_proto::wire::TurnAuth::Api)).unwrap();
        write_files(&settings, Some(("antigravity", mode)), &paths).unwrap();
        assert_eq!(auth_type(RunAuth::Api), "gateway");
        assert_eq!(auth_type(RunAuth::Account), "oauth-personal");
        assert!(env_for(&settings, &agy, None, None, mode, &paths).unwrap_err().contains("no token"));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// agy gives `$GEMINI_HOME/antigravity-cli/skills` as its commands'
    /// default working folder: a thread's home and a bare job's both have
    /// it before a run (a bare job's empty), so a command run there by
    /// default does not fail on a missing folder; and it is read-only, so
    /// what such a command writes fails instead of landing in a folder
    /// every Antigravity thread of the node shares.
    #[cfg(unix)]
    #[test]
    fn antigravitys_default_command_folder_is_made_read_only_before_it_runs() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let dir = scratch("antigravity-cli-skills");
        let paths = paths(&dir);
        // Root writes through any mode: only the modes are checked then.
        let root = std::fs::metadata(&dir).unwrap().uid() == 0;
        let agy = shipped().into_iter().find(|table| table.harness == "antigravity").unwrap();
        let home = prepare_home(&agy, &paths).unwrap();
        // Where it is told its home is, and the folder in it it runs commands in.
        let env = home_env(&agy, &paths).unwrap();
        let gemini = PathBuf::from(&env["GEMINI_HOME"]);
        assert_eq!(gemini, home.join(".gemini"));
        let mode = |folder: &Path| {
            assert!(folder.is_dir(), "{}", folder.display());
            std::fs::metadata(folder).unwrap().permissions().mode() & 0o777
        };
        let unwritable = |folder: &Path| {
            assert_eq!(mode(folder), 0o500, "{}", folder.display());
            if !root {
                let err = std::fs::write(folder.join("out.json"), "x").unwrap_err();
                assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied, "{}", folder.display());
                assert!(std::fs::create_dir(folder.join("repo")).is_err(), "{}", folder.display());
            }
        };
        // Its own folder and the skills the node gives it: this person's
        // alone, and written in. Its default command folder: read and
        // entered, never written in.
        for folder in [gemini.join("antigravity-cli"), gemini.join("config/skills")] {
            assert_eq!(mode(&folder), 0o700, "{}", folder.display());
        }
        // Where the CLI keeps its sessions (`--gemini-dir`): made, this
        // person's alone, and written in beside the read-only skills.
        for folder in [gemini.join("antigravity-cli/conversations"), gemini.join("antigravity-cli/brain")] {
            assert_eq!(mode(&folder), 0o700, "{}", folder.display());
        }
        let cli_skills = gemini.join("antigravity-cli/skills");
        unwritable(&cli_skills);
        assert!(std::fs::read_dir(&cli_skills).is_ok(), "agy reads its skills there");
        // A home made before it was shipped gets it on the next run's preparation.
        std::fs::remove_dir_all(gemini.join("antigravity-cli")).unwrap();
        prepare_home(&agy, &paths).unwrap();
        assert_eq!(mode(&gemini.join("antigravity-cli")), 0o700);
        unwritable(&cli_skills);
        // One made writable before (0700, as the node before this one made
        // it) is read-only again after the next preparation; what it holds
        // stays.
        std::fs::set_permissions(&cli_skills, std::fs::Permissions::from_mode(0o700)).unwrap();
        std::fs::write(cli_skills.join("shared.md"), "x").unwrap();
        prepare_home(&agy, &paths).unwrap();
        unwritable(&cli_skills);
        assert_eq!(std::fs::read_to_string(cli_skills.join("shared.md")).unwrap(), "x");
        // A bare job's home: the folder, read-only, and none of the shared
        // home's skills.
        let job_home = dir.join("job/home");
        bare_antigravity_home(&agy, RunAuth::Api, &paths, &job_home).unwrap();
        let skills = PathBuf::from(&bare_antigravity_env(&job_home)["GEMINI_HOME"]).join("antigravity-cli/skills");
        unwritable(&skills);
        assert_eq!(std::fs::read_dir(&skills).unwrap().count(), 0, "a bare job's skills folder is empty");
        assert_eq!(mode(&job_home.join(".gemini/antigravity-cli")), 0o700);
        for folder in ["conversations", "brain"] {
            assert_eq!(mode(&job_home.join(".gemini/antigravity-cli").join(folder)), 0o700, "{folder}");
        }
        assert!(!job_home.join(".gemini/config/skills").exists());
        // Made again by a retried run, and gone with the job's folder.
        bare_antigravity_home(&agy, RunAuth::Api, &paths, &job_home).unwrap();
        unwritable(&skills);
        std::fs::remove_dir_all(dir.join("job")).unwrap();
        // Settings that write the node's skills in that folder (or one in
        // it) keep it writable: the skills could not be linked there else.
        for skills_at in ["{home}/.gemini/antigravity-cli/skills", "{home}/.gemini/antigravity-cli/skills/pill"] {
            let mut mine = agy.clone();
            mine.tools.as_mut().unwrap().skills = Some(skills_at.into());
            prepare_home(&mine, &paths).unwrap();
            assert_eq!(mode(&cli_skills), 0o700, "{skills_at}");
            prepare_home(&agy, &paths).unwrap();
            unwritable(&cli_skills);
        }
        // Only Antigravity's: another harness naming the same folder gets it
        // as any other (0700).
        let mut other = agy.clone();
        other.harness = "other".into();
        let other_home = prepare_home(&other, &paths).unwrap();
        assert_eq!(mode(&other_home.join(".gemini/antigravity-cli/skills")), 0o700);
        // What is left in it is taken out by hand; once it holds nothing,
        // the read-only folder goes with its home.
        std::fs::set_permissions(&cli_skills, std::fs::Permissions::from_mode(0o700)).unwrap();
        std::fs::remove_file(cli_skills.join("shared.md")).unwrap();
        prepare_home(&agy, &paths).unwrap();
        unwritable(&cli_skills);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A link in place of the read-only folder (to a folder in the node's,
    /// as `write_target` lets through) is left as it is: the folder it
    /// leads to keeps its mode, and the link stays a link.
    #[cfg(unix)]
    #[test]
    fn a_link_in_place_of_the_read_only_folder_is_not_changed_through() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("antigravity-cli-skills-link");
        let paths = paths(&dir);
        let agy = shipped().into_iter().find(|table| table.harness == "antigravity").unwrap();
        let home = paths.harness_home("antigravity").unwrap();
        let (cli, skills) = (home.join(".gemini/antigravity-cli"), home.join(".gemini/config/skills"));
        std::fs::create_dir_all(&cli).unwrap();
        std::fs::create_dir_all(&skills).unwrap();
        std::fs::set_permissions(&skills, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::os::unix::fs::symlink("../config/skills", cli.join("skills")).unwrap();
        prepare_home(&agy, &paths).unwrap();
        assert!(cli.join("skills").symlink_metadata().unwrap().file_type().is_symlink());
        assert_eq!(std::fs::metadata(&skills).unwrap().permissions().mode() & 0o777, 0o755, "the link's folder is not changed");
        dir_with_mode(&cli.join("skills"), 0o500).unwrap();
        assert_eq!(std::fs::metadata(&skills).unwrap().permissions().mode() & 0o777, 0o755);
        // Nor when the node's folder is let go of: the folder the link leads
        // to lacks its owner's write, as one `unseal_homes` changes would.
        std::fs::set_permissions(&skills, std::fs::Permissions::from_mode(0o555)).unwrap();
        unseal_homes(&paths.data).unwrap();
        assert_eq!(std::fs::metadata(&skills).unwrap().permissions().mode() & 0o777, 0o555, "never through a link");
        std::fs::set_permissions(&skills, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A link at any step on the way to a home's read-only folder (its
    /// `.gemini`, `antigravity-cli` or `skills`) is not gone through: the
    /// read-only folder it leads to keeps its mode, while a real home's
    /// beside them is given its write back.
    #[cfg(unix)]
    #[test]
    fn a_link_on_the_way_to_the_read_only_folder_is_not_gone_through() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("antigravity-cli-skills-unseal-links");
        let paths = paths(&dir);
        let mode = |folder: &Path| std::fs::symlink_metadata(folder).unwrap().permissions().mode() & 0o777;
        let agy = shipped().into_iter().find(|table| table.harness == "antigravity").unwrap();
        let cli_skills = prepare_home(&agy, &paths).unwrap().join(ANTIGRAVITY_CLI_SKILLS);
        assert_eq!(mode(&cli_skills), 0o500);
        let steps: Vec<&Path> = Path::new(ANTIGRAVITY_CLI_SKILLS).ancestors().filter(|step| !step.as_os_str().is_empty()).collect();
        assert_eq!(steps.len(), 3, "{steps:?}");
        let mut led_to = Vec::new();
        for (at, step) in steps.iter().enumerate() {
            // `homes/link-<at>/<step>` is a link to a folder outside the
            // node's, where the rest of the way leads to a read-only folder.
            let home = paths.homes().join(format!("link-{at}"));
            let link = home.join(step);
            std::fs::create_dir_all(link.parent().unwrap()).unwrap();
            let outside = dir.join(format!("outside-{at}"));
            let target = outside.join(Path::new(ANTIGRAVITY_CLI_SKILLS).strip_prefix(step).unwrap());
            std::fs::create_dir_all(&target).unwrap();
            std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o555)).unwrap();
            std::os::unix::fs::symlink(&outside, &link).unwrap();
            assert!(home.join(ANTIGRAVITY_CLI_SKILLS).is_dir(), "the link leads to it");
            led_to.push(target);
        }
        unseal_homes(&paths.data).unwrap();
        assert_eq!(mode(&cli_skills), 0o700);
        for target in &led_to {
            assert_eq!(mode(target), 0o555, "never through a link: {}", target.display());
        }
        std::fs::remove_dir_all(&paths.data).unwrap();
        for target in &led_to {
            assert!(target.is_dir(), "a link's folder is not removed with it");
            std::fs::set_permissions(target, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Before the node's folder is removed, each home's read-only folder is
    /// given its write back, so one that holds files is removed with it; a
    /// read-only folder a link in `homes/` leads to, outside, is not.
    #[cfg(unix)]
    #[test]
    fn the_read_only_folders_are_given_their_write_back_to_be_removed() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("antigravity-cli-skills-unseal");
        let paths = paths(&dir);
        // Nothing made yet: nothing to do.
        unseal_homes(&paths.data).unwrap();
        let agy = shipped().into_iter().find(|table| table.harness == "antigravity").unwrap();
        let home = prepare_home(&agy, &paths).unwrap();
        let cli_skills = home.join(ANTIGRAVITY_CLI_SKILLS);
        std::fs::set_permissions(&cli_skills, std::fs::Permissions::from_mode(0o700)).unwrap();
        std::fs::create_dir(cli_skills.join("repo")).unwrap();
        std::fs::write(cli_skills.join("repo/out.json"), "x").unwrap();
        prepare_home(&agy, &paths).unwrap();
        let mode = |folder: &Path| std::fs::symlink_metadata(folder).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&cli_skills), 0o500);
        // Another home a link leads to, outside the node's folder.
        let outside = dir.join("outside");
        std::fs::create_dir_all(outside.join(ANTIGRAVITY_CLI_SKILLS)).unwrap();
        std::fs::set_permissions(outside.join(ANTIGRAVITY_CLI_SKILLS), std::fs::Permissions::from_mode(0o500)).unwrap();
        std::os::unix::fs::symlink(&outside, paths.homes().join("linked")).unwrap();
        unseal_homes(&paths.data).unwrap();
        assert_eq!(mode(&cli_skills), 0o700);
        assert_eq!(mode(&outside.join(ANTIGRAVITY_CLI_SKILLS)), 0o500, "never through a link");
        std::fs::remove_dir_all(&paths.data).unwrap();
        assert!(!paths.data.exists());
        assert!(outside.join(ANTIGRAVITY_CLI_SKILLS).is_dir(), "a link's folder is not removed with it");
        std::fs::set_permissions(outside.join(ANTIGRAVITY_CLI_SKILLS), std::fs::Permissions::from_mode(0o700)).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Which runs send their model requests through the gateway, which
    /// counts them: on an API provider, every harness pointed at it; on its
    /// own account, none. Muse among them: on its own account it goes
    /// straight to Meta.
    #[test]
    fn a_run_reaches_the_gateway_only_where_its_settings_point_it_there() {
        let dir = scratch("reaches-gateway");
        std::fs::create_dir_all(dir.join("node")).unwrap();
        let paths = paths(&dir);
        let tables = shipped();
        let settings = Settings { address: Some("http://hub:1".into()), harnesses: tables.clone(), ..table() };
        let reaches = |name: &str, mode: RunAuth| reaches_gateway(tables.iter().find(|table| table.harness == name).unwrap(), mode);
        for name in ["claude-code", "codex", "opencode", "antigravity", "muse", "codex-security"] {
            assert!(reaches(name, RunAuth::Api), "{name} on an API provider");
        }
        for name in ["claude-code", "codex", "opencode", "antigravity", "muse", "codex-security"] {
            let mode = crate::grants::take_turn(&paths, &settings, name, Some(&pill_proto::wire::TurnAuth::Account { grant: None })).unwrap();
            assert!(!reaches(name, mode), "{name} on its own account");
            // Another harness's turn on its own account changes nothing of
            // this one's runs through the gateway.
            assert!(reaches(name, RunAuth::Api), "{name}: an API run beside it");
            let mode = crate::grants::take_turn(&paths, &settings, name, Some(&pill_proto::wire::TurnAuth::Api)).unwrap();
            assert!(reaches(name, mode), "{name} back on an API provider");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Pi's table as the hub sends it: the extension's body put in where
    /// the shipped defaults name it (`body_from`).
    fn pi_table() -> HarnessSettings {
        let folder = crate::test_files::source("../../harnesses");
        let mut value: Value = serde_json::from_str(&std::fs::read_to_string(folder.join("pi.json")).unwrap()).unwrap();
        let body = std::fs::read_to_string(folder.join("pi/pill.ts")).unwrap();
        let file = value["files"][0].as_object_mut().unwrap();
        assert_eq!(file.remove("body_from"), Some(Value::String("pi/pill.ts".into())));
        file.insert("body".into(), Value::String(format!("{VERBATIM}{body}")));
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn pi_runs_on_the_gateway_with_pills_extension_staged_in_its_own_home() {
        let dir = scratch("pi");
        let paths = paths(&dir);
        let pi = pi_table();
        let settings = Settings { address: Some("http://hub:1".into()), harnesses: vec![pi.clone()], ..table() };
        let run = RunValues {
            api_models: ["shared", " lyber-large ", ""].map(String::from).to_vec(),
            tools_at: Some("127.0.0.1:4711".into()),
            tools_key: Some("tk_thread".into()),
        };
        let env = env_with(&settings, &pi, Some("tok"), Some("lyber-large"), &run, RunAuth::Api, &paths).unwrap();
        assert_eq!(env["PILL_MODELS_AT"], "http://hub:1");
        assert_eq!(env["PILL_MODEL_KEY"], "tok");
        assert_eq!(env["PILL_MODEL"], "lyber-large");
        assert_eq!(env["PILL_MODEL_FORMAT"], "messages");
        assert_eq!(env["PILL_API_MODELS"], "shared,lyber-large");
        assert_eq!((env["PILL_TOOLS_AT"].as_str(), env["PILL_TOOLS_KEY"].as_str()), ("127.0.0.1:4711", "tk_thread"));
        assert_eq!((env["PI_OFFLINE"].as_str(), env["PI_TELEMETRY"].as_str()), ("1", "0"));
        assert!(Path::new(&env["PI_CODING_AGENT_DIR"]).ends_with("homes/pi/agent"), "{env:?}");
        // The engine picks the model by provider and id: the extension's provider.
        assert_eq!(model_in_run(&pi, Some("lyber-large")).as_deref(), Some("pill/lyber-large"));
        // A run with no thread of its own: no tool server for it, so empty
        // (the extension then gives no thread tools), never the placeholder.
        let bare = RunValues { tools_at: None, tools_key: None, ..run };
        let env = env_with(&settings, &pi, Some("tok"), Some("lyber-large"), &bare, RunAuth::Api, &paths).unwrap();
        assert_eq!((env["PILL_TOOLS_AT"].as_str(), env["PILL_TOOLS_KEY"].as_str()), ("", ""));

        write_files(&settings, Some(("pi", RunAuth::Api)), &paths).unwrap();
        let staged = std::fs::read_to_string(dir.join("node/homes/pi/agent/extensions/pill.ts")).unwrap();
        assert_eq!(staged, std::fs::read_to_string(crate::test_files::source("../../harnesses/pi/pill.ts")).unwrap());
        assert!(!staged.contains("tk_thread"), "the file holds no thread's key");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// B123: a warm Pi keeps the `PILL_MODEL_FORMAT` it started with. The
    /// fingerprint it is replaced on follows that variable exactly: another
    /// once the hub serves the model in another wire, or the thread moves
    /// to a model served in another; the same while neither changes.
    #[test]
    fn the_wire_fingerprint_follows_the_format_a_run_is_told() {
        let dir = scratch("pi-wire");
        let paths = paths(&dir);
        let mut pi = pi_table();
        pi.models.insert("default".into(), "lyber-large".into());
        let mut settings = Settings { address: Some("http://hub:1".into()), harnesses: vec![pi.clone()], ..table() };
        let run = RunValues::default();
        let told = |settings: &Settings, model: Option<&str>| env_with(settings, &pi, Some("tok"), model, &run, RunAuth::Api, &paths).unwrap()["PILL_MODEL_FORMAT"].clone();
        let check = |settings: &Settings, model: Option<&str>| {
            let fingerprint = wire_fingerprint(settings, &pi, model);
            assert_eq!(fingerprint, format!("pill-gateway-format:{}", told(settings, model)), "{model:?}");
            fingerprint
        };
        // None said: messages, for the thread's model and the default alike.
        let messages = check(&settings, Some("glm-5"));
        assert_eq!(messages, "pill-gateway-format:messages");
        assert_eq!(check(&settings, None), messages);
        // The hub moves the model to chat completions: another.
        settings.model_formats = BTreeMap::from([("glm-5".to_owned(), "chat".to_owned()), ("gpt-6".to_owned(), "responses".to_owned())]);
        let chat = check(&settings, Some("glm-5"));
        assert_ne!(chat, messages);
        // The thread moves to a model served in another wire: another.
        assert_ne!(check(&settings, Some("gpt-6")), chat);
        // The default model, still on messages: unchanged.
        assert_eq!(check(&settings, None), messages);
        // The same wire however it is written: the same.
        settings.model_formats.insert("glm-5".to_owned(), " Chat ".to_owned());
        assert_eq!(wire_fingerprint(&settings, &pi, Some("glm-5")), chat);
        // Another name for the same wire, as Pi's extension takes it: the same.
        let named = |settings: &mut Settings, format: &str| {
            settings.model_formats.insert("glm-5".to_owned(), format.to_owned());
            wire_fingerprint(settings, &pi, Some("glm-5"))
        };
        assert_eq!(named(&mut settings, "chat_completions"), named(&mut settings, "chat"));
        assert_eq!(named(&mut settings, "anthropic"), named(&mut settings, "messages"));
        assert_eq!(named(&mut settings, "anthropic"), messages);
        assert_eq!(named(&mut settings, " OpenAI "), named(&mut settings, "responses"));
        assert_eq!(named(&mut settings, "google"), named(&mut settings, "gemini"));
        assert_ne!(named(&mut settings, "openai"), named(&mut settings, "chat"));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// B123: a Pi run on the gateway whose staged `pill.ts` does not speak
    /// the wire its model is served in is refused before it starts, said
    /// with what to do; messages, other wires, a Pi off the gateway and one
    /// with no copy staged are never refused.
    #[test]
    fn a_pi_run_whose_extension_lacks_its_models_wire_does_not_start() {
        let dir = scratch("pi-wire-check");
        let shipped = pi_table();
        let mut settings = Settings { address: Some("http://hub:1".into()), harnesses: vec![shipped.clone()], ..table() };
        settings.model_formats = BTreeMap::from([
            ("claude".to_owned(), "messages".to_owned()),
            ("gpt".to_owned(), "responses".to_owned()),
            ("gpt-alias".to_owned(), "openai".to_owned()),
            ("glm".to_owned(), "chat".to_owned()),
            ("glm-alias".to_owned(), "chat_completions".to_owned()),
            ("gem".to_owned(), "gemini".to_owned()),
        ]);
        let with_body = |body: String| {
            let mut pi = shipped.clone();
            pi.files.iter_mut().find(|file| file.path == PI_EXTENSION_PATH).unwrap().body = format!("{VERBATIM}{body}");
            pi
        };
        let check = |pi: &HarnessSettings, model: &str| check_pi_extension_wire(&settings, pi, Some(model), RunAuth::Api);
        // Pill's copy as shipped: every wire it speaks.
        assert!(reaches_gateway(&shipped, RunAuth::Api));
        for model in ["claude", "gpt", "gpt-alias", "glm", "glm-alias", "gem"] {
            assert_eq!(check(&shipped, model), Ok(()), "{model}");
        }
        let own: String = shipped.files[0].body.strip_prefix(VERBATIM).unwrap().lines().filter(|line| !line.trim_start().starts_with(PI_EXTENSION_MARKER)).map(|line| format!("{line}\n")).collect();
        // A member's own copy from before chat completions: refused on chat, said how to fix.
        let stale = with_body(own.replace("openai-completions", "anthropic-messages"));
        for model in ["glm", "glm-alias"] {
            let why = check(&stale, model).unwrap_err();
            assert!(why.contains("chat completions") && why.contains("openai-completions") && why.contains("agent/extensions/pill.ts"), "{why}");
            assert!(why.contains("file.{home}/agent/extensions/pill.ts") && why.contains("harness.set") && why.contains("// pill-extension: 2"), "{why}");
        }
        assert_eq!(check(&stale, "claude"), Ok(()));
        assert_eq!(check(&stale, "gpt"), Ok(()));
        // Pill's own copy from an earlier version (marker kept): restart the hub.
        let earlier = with_body(format!("// pill-extension: 1\n{}", own.replace("openai-completions", "anthropic-messages")));
        let why = check(&earlier, "glm").unwrap_err();
        assert!(why.contains("restart pill-hub") && !why.contains("harness.set"), "{why}");
        // One that lacks the Responses API: refused on responses, under either name.
        let no_responses = with_body(own.replace("openai-responses", "anthropic-messages"));
        for model in ["gpt", "gpt-alias"] {
            let why = check(&no_responses, model).unwrap_err();
            assert!(why.contains("Responses API") && why.contains("openai-responses"), "{why}");
        }
        assert_eq!(check(&no_responses, "glm"), Ok(()));
        // A custom copy for another wire: never refused on it.
        let custom = with_body("export default function mine() { /* speaks gemini */ }\n".to_owned());
        assert_eq!(check(&custom, "gem"), Ok(()));
        assert_eq!(check(&custom, "claude"), Ok(()));
        // No copy staged at all: nothing to check.
        let mut bare = shipped.clone();
        bare.files.clear();
        assert_eq!(check(&bare, "glm"), Ok(()));
        // Off the gateway (nothing of it in its settings): never refused.
        let mut off = stale.clone();
        off.env.retain(|_, template| !template.contains("{address}") && !template.contains("{token}"));
        assert!(!reaches_gateway(&off, RunAuth::Api));
        assert_eq!(check(&off, "glm"), Ok(()));
        // Another harness: never refused.
        let mut other = stale.clone();
        other.harness = "claude-code".into();
        assert_eq!(check(&other, "glm"), Ok(()));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Codex Security lives in a home of its own (never Codex's): its
    /// `CODEX_HOME` and workbench state there, telemetry off in its
    /// `config.toml` and its variables, the gateway's Responses wire with
    /// the thread's token as its only key, and on its own account the
    /// ChatGPT sign-in kept in a file there (no OS keychain), the gateway's
    /// key dropped.
    #[test]
    fn codex_security_runs_in_a_home_of_its_own_on_either_route() {
        use pill_proto::McpServer;
        let dir = scratch("codex-security-home");
        let paths = paths(&dir);
        let tables = shipped();
        let security = tables.iter().find(|table| table.harness == "codex-security").unwrap().clone();
        assert!(security.model_in_run, "codex-security is given the thread's model with each run");
        let mut settings = Settings { address: Some("http://hub:1".into()), harnesses: tables, ..table() };
        settings.mcp_servers = vec![McpServer { name: "docs".into(), target: "https://docs.example/mcp".into(), on: true, projects: Vec::new() }];
        check(&settings).unwrap();
        prepare_home(&security, &paths).unwrap();
        write_files(&settings, Some(("codex-security", RunAuth::Api)), &paths).unwrap();
        let home = dir.join("node/homes/codex-security");
        assert!(home.join("state").is_dir(), "the workbench's state folder is made");
        assert!(!dir.join("node/homes/codex/config.toml").exists(), "Codex's own home is never written for it");
        let config_at = |mode: RunAuth| home.join(".modes").join(mode.as_str()).join("config.toml");
        let config = |mode: RunAuth| -> toml_edit::DocumentMut { std::fs::read_to_string(config_at(mode)).unwrap().parse().unwrap() };
        let telemetry_off = |config: &toml_edit::DocumentMut| {
            assert_eq!(config["analytics"]["enabled"].as_bool(), Some(false));
            assert_eq!(config["otel"]["exporter"].as_str(), Some("none"));
            assert_eq!(config["otel"]["log_user_prompt"].as_bool(), Some(false));
            assert_eq!(config["check_for_update_on_startup"].as_bool(), Some(false));
        };
        let on_gateway = config(RunAuth::Api);
        telemetry_off(&on_gateway);
        assert_eq!(on_gateway["model_provider"].as_str(), Some("pill"));
        assert_eq!(on_gateway["model_providers"]["pill"]["base_url"].as_str(), Some("http://hub:1/v1"));
        assert_eq!(on_gateway["model_providers"]["pill"]["wire_api"].as_str(), Some("responses"));
        assert_eq!(on_gateway["model_providers"]["pill"]["env_key"].as_str(), Some("PILL_MODEL_KEY"));
        assert_eq!(on_gateway["model_providers"]["pill"]["requires_openai_auth"].as_bool(), Some(false));
        assert!(on_gateway["mcp_servers"].get("docs").is_some(), "the node's MCP servers are merged in");
        assert!(!std::fs::read_to_string(config_at(RunAuth::Api)).unwrap().contains("seat-key-0xC0DE"), "no key in a file");
        assert!(!home.join("config.toml").exists(), "nothing of a mode's settings in its shared home");
        let env = env_for(&settings, &security, Some("seat-key-0xC0DE"), Some("gpt-6-sol"), RunAuth::Api, &paths).unwrap();
        assert!(Path::new(&env["CODEX_HOME"]).ends_with("homes/codex-security/.modes/api"), "{}", env["CODEX_HOME"]);
        assert!(Path::new(&env["CODEX_SECURITY_STATE_DIR"]).ends_with("homes/codex-security/state"), "{}", env["CODEX_SECURITY_STATE_DIR"]);
        assert!(Path::new(&env["CODEX_SQLITE_HOME"]).ends_with("homes/codex-security"), "{}", env["CODEX_SQLITE_HOME"]);
        assert!(std::fs::symlink_metadata(home.join(".modes/api/state")).is_ok_and(|meta| meta.file_type().is_symlink()), "the workbench's state is shared");
        assert_eq!(env["PILL_MODEL_KEY"], "seat-key-0xC0DE");
        for (key, value) in [("OTEL_SDK_DISABLED", "1"), ("DO_NOT_TRACK", "1"), ("CODEX_SECURITY_TELEMETRY", "0")] {
            assert_eq!(env[key], value, "{key}");
        }
        for key in ["OPENAI_API_KEY", "CODEX_API_KEY"] {
            assert!(!env.contains_key(key), "{key}");
        }
        assert!(reaches_gateway(&security, RunAuth::Api));
        // On its own account: ChatGPT's sign-in, in a file, no gateway key.
        let mode = crate::grants::take_turn(&paths, &settings, "codex-security", Some(&pill_proto::wire::TurnAuth::Account { grant: None })).unwrap();
        write_files(&settings, Some(("codex-security", mode)), &paths).unwrap();
        let on_account = config(RunAuth::Account);
        telemetry_off(&on_account);
        assert_eq!(on_account["model_provider"].as_str(), Some("openai"));
        assert_eq!(on_account["cli_auth_credentials_store"].as_str(), Some("file"), "zero OS keychain: the grant's auth.json");
        assert_eq!(on_account["forced_login_method"].as_str(), Some("chatgpt"));
        let env = env_for(&settings, &security, None, Some("gpt-6-sol"), mode, &paths).unwrap();
        assert!(!env.contains_key("PILL_MODEL_KEY"));
        assert!(Path::new(&env["CODEX_HOME"]).ends_with("homes/codex-security/.modes/account"), "{}", env["CODEX_HOME"]);
        assert!(Path::new(&env["CODEX_SECURITY_STATE_DIR"]).ends_with("homes/codex-security/state"), "{}", env["CODEX_SECURITY_STATE_DIR"]);
        assert!(Path::new(&env["CODEX_SQLITE_HOME"]).ends_with("homes/codex-security"), "{}", env["CODEX_SQLITE_HOME"]);
        assert_eq!(config(RunAuth::Api)["model_provider"].as_str(), Some("pill"), "the gateway's own kept");
        assert!(!reaches_gateway(&security, mode));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_api_models_line_is_trimmed_unique_comma_free_and_holds_the_runs_model() {
        let line = |models: &[&str], model: Option<&str>| api_models_line(&models.iter().map(|m| (*m).to_owned()).collect::<Vec<_>>(), model);
        assert_eq!(line(&["b", " a ", "b", "", "  ", "x,y"], None), "b,a");
        assert_eq!(line(&["b", "a"], Some("a")), "b,a", "already among them: the order stays");
        assert_eq!(line(&["b"], Some(" c ")), "c,b");
        assert_eq!(line(&["b"], Some("c,d")), "b", "a model with a comma is never put in");
        assert_eq!(line(&[], None), "");
    }

    #[test]
    fn codex_with_no_default_model_is_written_and_runs_on_the_threads_model() {
        let dir = scratch("codex-no-default");
        let paths = paths(&dir);
        let mut tables = shipped();
        for table in &mut tables {
            table.models.clear();
        }
        let codex = tables.iter().find(|table| table.harness == "codex").unwrap().clone();
        assert!(codex.model_in_run, "codex is given the thread's model with each run");
        let settings = Settings { address: Some("http://hub:1".into()), harnesses: tables, ..table() };
        write_files(&settings, None, &paths).unwrap();
        write_files(&settings, Some(("codex", RunAuth::Api)), &paths).unwrap();
        let config: toml_edit::DocumentMut = std::fs::read_to_string(dir.join("node/homes/codex/.modes/api/config.toml")).unwrap().parse().unwrap();
        assert_eq!(config["model_provider"].as_str(), Some("pill"));
        assert!(config.get("model").is_none(), "the model is the run's, not the file's");
        let env = env_for(&settings, &codex, Some("tok"), None, RunAuth::Api, &paths).unwrap();
        assert_eq!(env["PILL_MODEL_KEY"], "tok");
        assert!(Path::new(&env["CODEX_HOME"]).ends_with("homes/codex/.modes/api"), "{}", env["CODEX_HOME"]);
        assert_eq!(model_for(&codex, None), None);
        assert_eq!(model_for(&codex, Some("gpt-x")).as_deref(), Some("gpt-x"));
        // On its own account, the same.
        let mode = crate::grants::take_turn(&paths, &settings, "codex", Some(&pill_proto::wire::TurnAuth::Account { grant: None })).unwrap();
        write_files(&settings, Some(("codex", mode)), &paths).unwrap();
        let config: toml_edit::DocumentMut = std::fs::read_to_string(dir.join("node/homes/codex/.modes/account/config.toml")).unwrap().parse().unwrap();
        assert_eq!(config["model_provider"].as_str(), Some("openai"));
        let env = env_for(&settings, &codex, None, None, mode, &paths).unwrap();
        assert!(!env.contains_key("PILL_MODEL_KEY"));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The built-ins of a harness that compete with pill's own (drawing,
    /// publishing, memory, goals, plugins and connections) are off in the
    /// files the node writes, through the gateway and on the harness's own
    /// account alike, with the node's MCP servers merged in beside them.
    #[test]
    fn the_homes_the_node_writes_switch_off_the_built_ins_that_compete_with_pill() {
        use pill_proto::McpServer;
        let dir = scratch("built-ins");
        let paths = paths(&dir);
        let mut settings = table();
        settings.address = Some("http://hub:1".into());
        settings.harnesses = shipped();
        settings.mcp_servers = vec![McpServer { name: "docs".into(), target: "https://docs.example/mcp".into(), on: true, projects: Vec::new() }];
        check(&settings).unwrap();
        let codex_off = |config: &toml_edit::DocumentMut| {
            for feature in ["goals", "memories", "tool_suggest", "pets", "pets_creation", "external_agent_memory_import"] {
                assert_eq!(config["features"][feature].as_bool(), Some(false), "codex features.{feature}");
            }
            assert_eq!(config["memories"]["generate_memories"].as_bool(), Some(false));
            assert_eq!(config["memories"]["use_memories"].as_bool(), Some(false));
            for plugin in ["visualize", "sites", "pages", "work-pets", "plugin-management"] {
                let key = format!("{plugin}@openai-curated-remote");
                assert_eq!(config["plugins"][key.as_str()]["enabled"].as_bool(), Some(false), "codex plugin {key}");
            }
            for plugin in ["visualize@openai-bundled", "sites@openai-bundled"] {
                assert_eq!(config["plugins"][plugin]["enabled"].as_bool(), Some(false), "codex plugin {plugin}");
            }
            assert!(config["plugins"].get("openai-templates@openai-curated-remote").is_none(), "templates make files pill shows: kept");
            for app in ["connector_openai_visualize", "connector_openai_pages", "connector_openai_chatgpt_pets", "connector_openai_plugin_management"] {
                assert_eq!(config["apps"][app]["enabled"].as_bool(), Some(false), "codex app {app}");
            }
            assert!(config["mcp_servers"].get("docs").is_some(), "the node's MCP servers are merged in beside them");
        };
        let claude_off = |paths: &Paths| {
            let text = std::fs::read_to_string(dir.join("node/homes/claude-code/.claude/settings.json")).unwrap();
            let claude: Value = serde_json::from_str(&text).unwrap();
            assert_eq!(claude["autoMemoryEnabled"], false);
            assert_eq!(claude["enableArtifact"], false);
            assert_eq!(claude["disableClaudeAiConnectors"], true);
            assert_eq!(claude["syncClaudeAiPlugins"], false);
            assert_eq!(claude["syncClaudeAiSkills"], false);
            assert_eq!(claude["permissions"]["allow"], json!(["mcp__pill", "mcp__pill_cua"]));
            let table = settings.harnesses.iter().find(|table| table.harness == "claude-code").unwrap();
            assert_eq!(env_for(&settings, table, Some("tok"), None, RunAuth::Api, paths).unwrap()["CLAUDE_CODE_DISABLE_OFFICIAL_MARKETPLACE_AUTOINSTALL"], "1");
        };
        let agy_off = |mode: RunAuth| {
            let text = std::fs::read_to_string(dir.join(format!("node/homes/antigravity/.modes/{}/.gemini/antigravity-acp/settings.json", mode.as_str()))).unwrap();
            let agy: Value = serde_json::from_str(&text).unwrap();
            assert_eq!(agy["artifactReviewPolicy"], "always-proceed", "agy's own review gate is left to pill's");
        };
        let codex_config = |mode: RunAuth| -> toml_edit::DocumentMut { std::fs::read_to_string(dir.join(format!("node/homes/codex/.modes/{}/config.toml", mode.as_str()))).unwrap().parse().unwrap() };

        for harness in ["codex", "claude-code", "antigravity"] {
            write_files(&settings, Some((harness, RunAuth::Api)), &paths).unwrap();
        }
        codex_off(&codex_config(RunAuth::Api));
        assert_eq!(codex_config(RunAuth::Api)["model_provider"].as_str(), Some("pill"));
        claude_off(&paths);
        agy_off(RunAuth::Api);

        // On their own accounts, the same.
        for harness in ["codex", "claude-code", "antigravity"] {
            let mode = crate::grants::take_turn(&paths, &settings, harness, Some(&pill_proto::wire::TurnAuth::Account { grant: None })).unwrap();
            write_files(&settings, Some((harness, mode)), &paths).unwrap();
        }
        codex_off(&codex_config(RunAuth::Account));
        assert_eq!(codex_config(RunAuth::Account)["model_provider"].as_str(), Some("openai"));
        claude_off(&paths);
        agy_off(RunAuth::Account);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Background compaction is switched on in the files Claude Code, Codex
    /// and OpenCode read (on the gateway and on their own accounts alike) by
    /// default, and off where the member turned it off, every other key kept:
    /// Claude's competing built-ins and its telemetry switches, Codex's other
    /// features, OpenCode's own settings, and the node's MCP servers merged in.
    #[cfg(unix)]
    #[test]
    fn background_compaction_is_switched_in_claude_codex_and_opencode_files_on_either_route() {
        use pill_proto::McpServer;
        let dir = scratch("background-compaction");
        let paths = paths(&dir);
        let mut settings = table();
        settings.address = Some("http://hub:1".into());
        settings.harnesses = shipped();
        opencode_installed(&mut settings, &dir, "2.5.1");
        settings.mcp_servers = vec![McpServer { name: "docs".into(), target: "https://docs.example/mcp".into(), on: true, projects: Vec::new() }];
        check(&settings).unwrap();
        let claude = || -> Value { serde_json::from_str(&std::fs::read_to_string(dir.join("node/homes/claude-code/.claude/settings.json")).unwrap()).unwrap() };
        // Codex's, as the last write left it: a mode's own (B126-FU), or the
        // shared home's written before it signs in.
        let codex_at = std::cell::Cell::new("node/homes/codex/.modes/api/config.toml");
        let codex = || -> toml_edit::DocumentMut { std::fs::read_to_string(dir.join(codex_at.get())).unwrap().parse().unwrap() };
        // OpenCode's, as the last write left it: a mode's own (P1-4); its
        // account's, written before it signs in.
        let opencode_at = std::cell::Cell::new("node/homes/opencode/.modes/api/xdg/config/opencode/opencode.json");
        let opencode = || -> Value { serde_json::from_str(&std::fs::read_to_string(dir.join(opencode_at.get())).unwrap()).unwrap() };
        let kept = |settings: &Settings, paths: &Paths| {
            let claude = claude();
            assert_eq!(claude["autoMemoryEnabled"], false);
            assert_eq!(claude["enableArtifact"], false);
            assert_eq!(claude["disableClaudeAiConnectors"], true);
            assert_eq!(claude["syncClaudeAiPlugins"], false);
            assert_eq!(claude["syncClaudeAiSkills"], false);
            assert_eq!(claude["permissions"]["allow"], json!(["mcp__pill", "mcp__pill_cua"]));
            let table = settings.harnesses.iter().find(|table| table.harness == "claude-code").unwrap();
            for (name, value) in [("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1"), ("DISABLE_TELEMETRY", "1"), ("DISABLE_ERROR_REPORTING", "1"), ("DO_NOT_TRACK", "1")] {
                assert_eq!(table.env.get(name).map(String::as_str), Some(value), "claude's {name} is left as shipped");
                assert_eq!(env_for(settings, table, Some("tok"), None, RunAuth::Api, paths).unwrap()[name], value, "a run through the gateway is still given {name}");
            }
            let codex = codex();
            for feature in ["goals", "memories", "tool_suggest"] {
                assert_eq!(codex["features"][feature].as_bool(), Some(false), "codex features.{feature} kept");
            }
            assert!(codex["mcp_servers"].get("docs").is_some(), "the node's MCP servers are kept merged in");
            let opencode = opencode();
            assert_eq!(opencode["$schema"], "https://opencode.ai/config.json");
            assert_eq!((opencode["autoupdate"].as_bool(), opencode["share"].as_str()), (Some(false), Some("disabled")), "opencode's own settings kept");
            assert_eq!(opencode["mcp"]["docs"], json!({ "type": "remote", "url": "https://docs.example/mcp", "enabled": true }), "the node's MCP servers are kept merged in");
            assert_eq!(opencode["compaction"].as_object().map(|compaction| compaction.len()), Some(1), "its switch alone: {opencode}");
            let table = settings.harnesses.iter().find(|table| table.harness == "opencode").unwrap();
            assert_eq!(table.env.get("OPENCODE_DISABLE_CLAUDE_CODE").map(String::as_str), Some("1"), "opencode reads none of Claude Code's CLAUDE.md");
            assert_eq!(env_for(settings, table, Some("tok"), None, RunAuth::Api, paths).unwrap()["OPENCODE_DISABLE_CLAUDE_CODE"], "1", "on the gateway");
            assert_eq!(env_for(settings, table, Some("tok"), None, RunAuth::Account, paths).unwrap()["OPENCODE_DISABLE_CLAUDE_CODE"], "1", "on its account");
        };
        let switched = |on: bool| {
            assert_eq!(claude()["precomputeCompactionEnabled"], on, "claude's precomputeCompactionEnabled");
            assert_eq!(codex()["features"]["async_compaction"].as_bool(), Some(on), "codex's features.async_compaction");
            assert_eq!(opencode()["compaction"]["background"], on, "opencode's compaction.background");
        };
        let harnesses = ["codex", "claude-code", "opencode"];
        let api = |settings: &Settings| {
            for harness in harnesses {
                let mode = crate::grants::take_turn(&paths, settings, harness, Some(&pill_proto::wire::TurnAuth::Api)).unwrap();
                write_files(settings, Some((harness, mode)), &paths).unwrap();
            }
            codex_at.set("node/homes/codex/.modes/api/config.toml");
            opencode_at.set("node/homes/opencode/.modes/api/xdg/config/opencode/opencode.json");
            assert_eq!(codex()["model_provider"].as_str(), Some("pill"));
        };
        let account = |settings: &Settings| {
            for harness in harnesses {
                let mode = crate::grants::take_turn(&paths, settings, harness, Some(&pill_proto::wire::TurnAuth::Account { grant: None })).unwrap();
                write_files(settings, Some((harness, mode)), &paths).unwrap();
            }
            codex_at.set("node/homes/codex/.modes/account/config.toml");
            opencode_at.set("node/homes/opencode/.modes/account/xdg/config/opencode/opencode.json");
            assert_eq!(codex()["model_provider"].as_str(), Some("openai"));
        };
        let before_sign_in = |settings: &Settings| {
            for harness in harnesses {
                crate::grants::take_turn(&paths, settings, harness, Some(&pill_proto::wire::TurnAuth::Api)).unwrap();
                write_account_files(settings, harness, &paths).unwrap();
            }
            codex_at.set("node/homes/codex/config.toml");
            opencode_at.set("node/homes/opencode/.modes/account/xdg/config/opencode/opencode.json");
            assert_eq!(codex()["model_provider"].as_str(), Some("openai"), "the account's settings, whatever the last turn ran on");
        };

        // By default: on, on every route.
        for write in [&api as &dyn Fn(&Settings), &account, &before_sign_in] {
            write(&settings);
            switched(true);
            kept(&settings, &paths);
        }

        // Turned off by the member: off on every route, the rest the same.
        for table in settings.harnesses.iter_mut() {
            table.background_compaction = Some(false);
        }
        for write in [&api as &dyn Fn(&Settings), &account, &before_sign_in] {
            write(&settings);
            switched(false);
            kept(&settings, &paths);
        }

        // On again: the same files, written again.
        for table in settings.harnesses.iter_mut() {
            table.background_compaction = Some(true);
        }
        api(&settings);
        switched(true);
        kept(&settings, &paths);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Code Mode is switched in Codex's and Codex Security's `config.toml`
    /// and OpenCode's `opencode.json` as the member says (on by default),
    /// every other key kept; any other file, harness or unreadable body is
    /// left as it is.
    #[test]
    fn code_mode_is_switched_in_codex_and_opencode_files() {
        let config = "model_provider = \"pill\"\n\n[features]\ngoals = false\n";
        for name in ["codex", "codex-security"] {
            let on = HarnessSettings { harness: name.into(), ..HarnessSettings::default() };
            let out = with_code_mode(&on, "{home}/config.toml", config.to_owned());
            let doc: toml_edit::DocumentMut = out.parse().unwrap();
            assert_eq!(doc["features"]["code_mode_host"].as_bool(), Some(true), "{name}: on by default: {out}");
            assert!(doc["features"].get("code_mode").is_none(), "{name}: never forced on a model: {out}");
            assert_eq!(doc["features"]["goals"].as_bool(), Some(false), "{name}: kept");
            assert_eq!(doc["model_provider"].as_str(), Some("pill"));
            let off = HarnessSettings { code_mode: Some(false), ..on.clone() };
            let out = with_code_mode(&off, "{home}/config.toml", config.to_owned());
            let doc: toml_edit::DocumentMut = out.parse().unwrap();
            for key in ["code_mode", "code_mode_only"] {
                assert_eq!(doc["features"][key].as_bool(), Some(false), "{name}: {key} off: {out}");
            }
            assert_eq!(doc["features"]["code_mode_host"].as_bool(), Some(true), "{name}: off keeps the host a code_mode_only model needs: {out}");
            assert_eq!(with_code_mode(&off, "{home}/other.toml", config.to_owned()), config, "another file: untouched");
            assert_eq!(with_code_mode(&off, "{home}/config.toml", "not = [toml".to_owned()), "not = [toml", "unreadable: as it is");
        }

        let opencode = r#"{"mcp":{"pill":{"type":"local","command":["pill-node"]},"other":{"type":"remote","url":"http://x"}},"share":"disabled"}"#;
        let on = HarnessSettings { harness: "opencode".into(), ..HarnessSettings::default() };
        let out: Value = serde_json::from_str(&with_code_mode(&on, OPENCODE_CONFIG, opencode.to_owned())).unwrap();
        assert_eq!(out["experimental"]["full_codemode"], true);
        assert!(out["mcp"]["pill"].get("codemode").is_none(), "on: each server's own default stands");
        assert_eq!(out["share"], "disabled");
        let off = HarnessSettings { code_mode: Some(false), ..on };
        let out: Value = serde_json::from_str(&with_code_mode(&off, OPENCODE_CONFIG, opencode.to_owned())).unwrap();
        assert_eq!(out["experimental"]["full_codemode"], false);
        assert_eq!(out["mcp"]["pill"]["codemode"], false);
        assert_eq!(out["mcp"]["other"]["codemode"], false);
        assert_eq!(out["mcp"]["pill"]["command"][0], "pill-node", "the rest of each server kept");
        let none: Value = serde_json::from_str(&with_code_mode(&off, OPENCODE_CONFIG, "{}".to_owned())).unwrap();
        assert_eq!(none, serde_json::json!({ "experimental": { "full_codemode": false } }), "no servers: only the switch");
        assert_eq!(with_code_mode(&off, OPENCODE_CONFIG, "[]".to_owned()), "[]", "not an object: as it is");

        for name in ["antigravity", "muse"] {
            let none = HarnessSettings { harness: name.into(), code_mode: Some(true), ..HarnessSettings::default() };
            assert_eq!(with_code_mode(&none, "{home}/config.toml", config.to_owned()), config, "{name} has none");
        }
        let pi = HarnessSettings { harness: "pi".into(), ..HarnessSettings::default() };
        assert_eq!(with_code_mode(&pi, "{home}/agent/extensions/pill.ts", "x".to_owned()), "x", "pi: its driver's, never a file here");
    }

    /// Each harness with Code Mode is told by its driver's mark whether it
    /// runs it: `1` by default, `0` turned off; one without is told nothing.
    #[test]
    fn code_modes_mark_says_the_members_word_to_the_driver() {
        for name in ["pi", "opencode", "codex", "codex-security", "claude-code"] {
            let table = HarnessSettings { harness: name.into(), ..HarnessSettings::default() };
            assert_eq!(code_mode_mark(&table), Some("1"), "{name}");
            assert_eq!(code_mode_mark(&HarnessSettings { code_mode: Some(false), ..table }), Some("0"), "{name}");
        }
        for name in ["antigravity", "muse"] {
            assert_eq!(code_mode_mark(&HarnessSettings { harness: name.into(), code_mode: Some(true), ..HarnessSettings::default() }), None, "{name}");
        }
        assert!(zeron_harness::DRIVER_MARKS.contains(&zeron_harness::CODE_MODE_ENV), "the mark never reaches the harness's process");
    }

    /// A stand-in OpenCode in `dir` that says `said` as its version, made the
    /// command `settings` find OpenCode by.
    #[cfg(unix)]
    fn opencode_installed(settings: &mut Settings, dir: &Path, said: &str) {
        use std::os::unix::fs::PermissionsExt;
        let bin = dir.join(format!("opencode-{}", uuid::Uuid::new_v4()));
        std::fs::write(&bin, format!("#!/bin/sh\necho '{said}'\n")).unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        until_it_runs(&bin);
        let table = settings.harnesses.iter_mut().find(|table| table.harness == "opencode").unwrap();
        table.setup.as_mut().expect("opencode's setup is shipped").command = bin.to_string_lossy().into_owned();
    }

    /// Waits until `bin`, just written, can run: another test's child forked
    /// while it was open for writing holds it until it execs ("text file
    /// busy").
    #[cfg(unix)]
    fn until_it_runs(bin: &Path) {
        for _ in 0..500 {
            match std::process::Command::new(bin).output() {
                Err(err) if err.raw_os_error() == Some(libc::ETXTBSY) => std::thread::sleep(std::time::Duration::from_millis(10)),
                _ => break,
            }
        }
    }

    /// OpenCode is written its `compaction.background` only where the
    /// OpenCode installed here says v2.3.1 or later (or a build of its own
    /// source): 2.0 to 2.3.0 refuse settings with a key they do not know, so
    /// there, or where none is found or it says no version, its file is
    /// written with no switch, the rest of it as ever, on either route.
    #[cfg(unix)]
    #[test]
    fn opencode_older_than_its_background_compaction_switch_is_written_none() {
        let dir = scratch("opencode-switch-since");
        let paths = paths(&dir);
        let mut settings = table();
        settings.address = Some("http://hub:1".into());
        settings.harnesses = shipped();
        check(&settings).unwrap();
        // Each mode's own (P1-4), as its write left it.
        let opencode = |mode: &str| -> Value { serde_json::from_str(&std::fs::read_to_string(dir.join(format!("node/homes/opencode/.modes/{mode}/xdg/config/opencode/opencode.json"))).unwrap()).unwrap() };
        let write = |settings: &Settings| -> [Value; 5] {
            let mut out = Vec::new();
            for (at, auth) in [("api", pill_proto::wire::TurnAuth::Api), ("account", pill_proto::wire::TurnAuth::Account { grant: None })] {
                let mode = crate::grants::take_turn(&paths, settings, "opencode", Some(&auth)).unwrap();
                write_files(settings, Some(("opencode", mode)), &paths).unwrap();
                out.push(opencode(at));
            }
            // Before it signs in, and as settings arrive (every mode's).
            write_account_files(settings, "opencode", &paths).unwrap();
            out.push(opencode("account"));
            write_files(settings, None, &paths).unwrap();
            out.extend([opencode("api"), opencode("account")]);
            out.try_into().unwrap()
        };
        for said in ["2.2.9", "2.3.0", "opencode 2.0.22", "2.3.1-beta.1", "1.14.3", "not a version"] {
            opencode_installed(&mut settings, &dir, said);
            for file in write(&settings) {
                assert!(file.get("compaction").is_none(), "{said}: no switch: {file}");
                assert_eq!((file["share"].as_str(), file["autoupdate"].as_bool()), (Some("disabled"), Some(false)), "{said}: the rest as ever");
            }
        }
        settings.harnesses.iter_mut().find(|table| table.harness == "opencode").unwrap().setup.as_mut().unwrap().command = dir.join("no-opencode-here").to_string_lossy().into_owned();
        for file in write(&settings) {
            assert!(file.get("compaction").is_none(), "none installed: no switch: {file}");
        }
        for said in ["2.3.1", "v2.5.1", "3.0.0", "0.0.0-dev-202612171200"] {
            opencode_installed(&mut settings, &dir, said);
            for file in write(&settings) {
                assert_eq!(file["compaction"], json!({ "background": true }), "{said}: on by default");
            }
        }
        // Back to an older one: the switch it would refuse is gone again.
        opencode_installed(&mut settings, &dir, "2.2.9");
        for file in write(&settings) {
            assert!(file.get("compaction").is_none(), "older again: no switch: {file}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Beside a build of OpenCode's own source (`0.0.0-…`), an OpenCode 2
    /// before v2.3.1 is what the engine runs, though it is passed over here:
    /// no switch is written, which it would refuse. Alone, beside an OpenCode
    /// 1 (the engine passes over it too) or beside one that knows it: written.
    #[cfg(unix)]
    #[test]
    fn opencodes_switch_is_left_out_where_the_engine_runs_an_earlier_one_than_found_here() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("opencode-switch-engine");
        let table = shipped().into_iter().find(|table| table.harness == "opencode").unwrap();
        let takes = |versions: &[&str]| {
            let mut table = table.clone();
            let setup = table.setup.as_mut().unwrap();
            // A name of its own: the machine's OpenCode is no part of it.
            setup.command = format!("opencode-{}", uuid::Uuid::new_v4());
            setup.places = Vec::new();
            for said in versions {
                let place = dir.join(uuid::Uuid::new_v4().to_string());
                std::fs::create_dir_all(&place).unwrap();
                let bin = place.join(&setup.command);
                std::fs::write(&bin, format!("#!/bin/sh\necho '{said}'\n")).unwrap();
                std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
                until_it_runs(&bin);
                setup.places.push(place.to_string_lossy().into_owned());
            }
            takes_compaction_switch(&table)
        };
        for none in [&["0.0.0-dev", "2.2.9"][..], &["2.2.9", "0.0.0-dev"], &["0.0.0-dev", "v2.3.0"], &["1.18.31", "0.0.0-dev", "2.0.22"]] {
            assert!(!takes(none), "{none:?}: no switch");
        }
        for switch in [&["0.0.0-dev"][..], &["0.0.0-dev", "2.5.1"], &["2.5.1", "0.0.0-dev"], &["0.0.0-dev", "1.18.31"], &["2.2.9", "2.5.1"], &["2.2.9", "0.0.0-dev", "2.3.1"]] {
            assert!(takes(switch), "{switch:?}: the switch");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// An OpenCode that hangs when asked its version is waited for once: the
    /// next writes of its settings do not wait again, and write no switch.
    #[cfg(unix)]
    #[test]
    fn an_opencode_that_hangs_on_its_version_is_not_waited_for_by_every_write() {
        use std::time::{Duration, Instant};
        let dir = scratch("opencode-switch-late");
        let paths = paths(&dir);
        let mut settings = table();
        settings.address = Some("http://hub:1".into());
        settings.harnesses = shipped();
        opencode_installed(&mut settings, &dir, "2.5.1");
        let setup = settings.harnesses.iter().find(|table| table.harness == "opencode").and_then(|table| table.setup.clone()).unwrap();
        let bin = Path::new(&setup.command);
        std::fs::write(bin, "#!/bin/sh\n[ \"$1\" = --version ] || exit 0\nexec sleep 60\n").unwrap();
        until_it_runs(bin);
        assert_eq!(crate::setup::said_version_within(bin, &setup, Duration::from_millis(200), crate::setup::LATE_KEPT), None);
        let began = Instant::now();
        for mode in [RunAuth::Api, RunAuth::Account] {
            write_files(&settings, Some(("opencode", mode)), &paths).unwrap();
        }
        write_files(&settings, None, &paths).unwrap();
        assert!(began.elapsed() < Duration::from_secs(10), "waited again: {:?}", began.elapsed());
        for mode in ["api", "account"] {
            let file: Value = serde_json::from_str(&std::fs::read_to_string(dir.join(format!("node/homes/opencode/.modes/{mode}/xdg/config/opencode/opencode.json"))).unwrap()).unwrap();
            assert!(file.get("compaction").is_none(), "{mode}: no switch: {file}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_harness_takes_its_switch_from_the_version_that_knows_it() {
        let since = compaction_switch_since("opencode").unwrap();
        assert_eq!(since, semver::Version::new(2, 3, 1));
        for said in ["2.3.1", "v2.3.1", "opencode 2.5.1", "2.10.0", "3.0.0", "0.0.0-main-202612171200", "v0.0.0-dev"] {
            assert!(said_takes_switch(Some(said), &since), "{said}");
        }
        for said in ["2.3.0", "2.2.9", "2.0.22", "1.14.3", "0.15.0", "2.3.1-rc.1", "2.5", "", "opencode"] {
            assert!(!said_takes_switch(Some(said), &since), "{said}");
        }
        assert!(!said_takes_switch(None, &since), "nothing said");
        for harness in ["claude-code", "codex", "pi"] {
            assert_eq!(compaction_switch_since(harness), None, "{harness}: every version Pill runs knows it");
            assert!(takes_compaction_switch(&HarnessSettings { harness: harness.into(), ..HarnessSettings::default() }), "{harness}: never asked");
        }
        assert!(!takes_compaction_switch(&HarnessSettings { harness: "opencode".into(), ..HarnessSettings::default() }), "no setup to find it by: none");
    }

    /// The switch is put in only where it belongs, and a body that does not
    /// read as its file's format is written as it is.
    #[test]
    fn the_background_compaction_switch_touches_only_its_own_file() {
        let codex = HarnessSettings { harness: "codex".into(), background_compaction: Some(false), ..HarnessSettings::default() };
        let config = "model_provider = \"pill\"\n\n[features]\ngoals = false\n\n[mcp_servers.docs]\nurl = \"https://docs.example/mcp\"\n";
        let out = with_background_compaction(&codex, "{home}/config.toml", config.to_owned());
        let doc: toml_edit::DocumentMut = out.parse().unwrap();
        assert_eq!(doc["features"]["async_compaction"].as_bool(), Some(false));
        assert_eq!(doc["features"]["goals"].as_bool(), Some(false));
        assert_eq!(doc["mcp_servers"]["docs"]["url"].as_str(), Some("https://docs.example/mcp"));
        assert_eq!(with_background_compaction(&codex, "{home}/config.toml", out.clone()), out, "already so: as it is");
        assert_eq!(with_background_compaction(&codex, "{home}/other.toml", config.to_owned()), config, "another file: untouched");
        assert_eq!(with_background_compaction(&codex, "{home}/config.toml", "not = [toml".to_owned()), "not = [toml", "unreadable: written as it is");
        let bare = with_background_compaction(&HarnessSettings { harness: "codex".into(), ..HarnessSettings::default() }, "{home}/config.toml", "model_provider = \"pill\"\n".to_owned());
        assert_eq!(bare.parse::<toml_edit::DocumentMut>().unwrap()["features"]["async_compaction"].as_bool(), Some(true), "a [features] table is made, on by default");

        let claude = HarnessSettings { harness: "claude-code".into(), ..HarnessSettings::default() };
        let out = with_background_compaction(&claude, "{home}/.claude/settings.json", r#"{"autoMemoryEnabled":false}"#.to_owned());
        assert_eq!(serde_json::from_str::<Value>(&out).unwrap(), json!({ "autoMemoryEnabled": false, "precomputeCompactionEnabled": true }));
        assert_eq!(with_background_compaction(&claude, "{home}/.claude/.claude.json", "{}".to_owned()), "{}", "its MCP file: untouched");
        assert_eq!(with_background_compaction(&claude, "{home}/.claude/settings.json", "[]".to_owned()), "[]", "not an object: as it is");

        let opencode = HarnessSettings { harness: "opencode".into(), background_compaction: Some(false), ..HarnessSettings::default() };
        let file = "{home}/xdg/config/opencode/opencode.json";
        let config = r#"{"$schema":"https://opencode.ai/config.json","autoupdate":false,"share":"disabled","compaction":{"auto":true,"prune":false},"mcp":{"docs":{"type":"remote","url":"https://docs.example/mcp","enabled":true}}}"#;
        let out = with_background_compaction(&opencode, file, config.to_owned());
        let read: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(read["compaction"], json!({ "auto": true, "prune": false, "background": false }), "the keys beside it in compaction kept");
        assert_eq!((read["$schema"].as_str(), read["autoupdate"].as_bool(), read["share"].as_str()), (Some("https://opencode.ai/config.json"), Some(false), Some("disabled")));
        assert_eq!(read["mcp"]["docs"]["url"], "https://docs.example/mcp");
        assert_eq!(with_background_compaction(&opencode, file, out.clone()), out, "already so: as it is");
        assert_eq!(with_background_compaction(&opencode, "{home}/xdg/config/opencode/other.json", config.to_owned()), config, "another file: untouched");
        let fresh = HarnessSettings { harness: "opencode".into(), ..HarnessSettings::default() };
        assert_eq!(with_background_compaction(&fresh, file, "{}".to_owned()), r#"{"compaction":{"background":true}}"#, "made where missing, on by default");
        let odd = with_background_compaction(&fresh, file, r#"{"share":"disabled","compaction":true}"#.to_owned());
        assert_eq!(serde_json::from_str::<Value>(&odd).unwrap(), json!({ "share": "disabled", "compaction": { "background": true } }), "a compaction that is not an object: set cleanly");
        assert_eq!(with_background_compaction(&fresh, file, "not json".to_owned()), "not json", "unreadable: written as it is");
        let pi = HarnessSettings { harness: "pi".into(), background_compaction: Some(true), ..HarnessSettings::default() };
        assert_eq!(with_background_compaction(&pi, "{home}/agent/settings.json", "{}".to_owned()), "{}", "a harness that cannot: as it is");
    }

    /// HC-1D: the warm-pool bounds come from the hub's idle window and the
    /// node's own knobs; unset or junk knobs leave the engine its defaults.
    #[test]
    fn idle_bounds_take_the_hubs_window_and_the_nodes_knobs() {
        let none = |_: &str| None;
        let bounds = IdleBounds::resolve(None, none);
        assert_eq!(bounds, IdleBounds::default());
        assert_eq!(bounds.idle_var(), ("ZERON_SESSION_IDLE_MS", None), "no window: the engine's default");
        assert!(bounds.engine_vars().is_empty(), "nothing set: the engine's defaults");

        let knobs = |name: &str| match name {
            "PILL_NODE_MAX_IDLE_SESSIONS" => Some(" 6 ".to_owned()),
            "PILL_NODE_MAX_IDLE_PINNED_SESSIONS" => Some("0".to_owned()),
            "PILL_NODE_BACKGROUND_IDLE_MS" => Some("15000".to_owned()),
            _ => None,
        };
        let bounds = IdleBounds::resolve(Some(120_000), knobs);
        assert_eq!(
            bounds,
            IdleBounds {
                idle_ms: Some(120_000),
                max_idle_sessions: Some(6),
                max_idle_pinned_sessions: Some(0),
                background_idle_ms: Some(15_000),
            }
        );
        assert_eq!(bounds.idle_var(), ("ZERON_SESSION_IDLE_MS", Some("120000".to_owned())));
        assert_eq!(
            bounds.engine_vars(),
            vec![
                ("ZERON_MAX_IDLE_SESSIONS", "6".to_owned()),
                ("ZERON_MAX_IDLE_PINNED_SESSIONS", "0".to_owned()),
                ("ZERON_BACKGROUND_SESSION_IDLE_MS", "15000".to_owned()),
            ],
            "0 is passed on: the engine reads it as lifted (caps) or off (background window)"
        );

        let junk = |name: &str| (name == ENV_MAX_IDLE_SESSIONS).then(|| "lots".to_owned());
        assert_eq!(IdleBounds::resolve(None, junk).max_idle_sessions, None, "junk is left to the engine");
    }

    fn agy_settings(dir: &Path) -> (Paths, Settings, HarnessSettings) {
        let paths = paths(dir);
        let tables = shipped();
        let agy = tables.iter().find(|table| table.harness == "antigravity").unwrap().clone();
        let settings = Settings { address: Some("http://hub:1".into()), harnesses: tables, ..table() };
        (paths, settings, agy)
    }

    /// Sets `at`'s time `by` seconds from now: times far enough apart that
    /// a file system's coarse clock never makes two of them the same.
    #[cfg(unix)]
    fn aged(at: &Path, by: i64) {
        let now = std::time::SystemTime::now();
        let then = if by < 0 { now - std::time::Duration::from_secs(by.unsigned_abs()) } else { now + std::time::Duration::from_secs(by.unsigned_abs()) };
        std::fs::File::options().write(true).open(at).unwrap().set_modified(then).unwrap();
    }

    /// A grant of Antigravity's sign-in, as the hub sends it with a turn:
    /// leased (no refresh token) or one agy renews (`refresh`).
    fn agy_grant(token: &str, refresh: &str, version: u64) -> pill_proto::wire::HarnessGrant {
        let body = serde_json::json!({ "token": token, "access_token": token, "token_type": "Bearer", "refresh_token": refresh });
        pill_proto::wire::HarnessGrant {
            harness: "antigravity".into(),
            account: "pill-router:ag-1".into(),
            version,
            expires_at: None,
            files: vec![pill_proto::wire::GrantFile { path: "{home}/.gemini/antigravity-acp/acp_token.json".into(), write: pill_proto::wire::GrantWrite::Whole { body: format!("{body:#}\n") } }],
            revoked: false,
        }
    }

    fn turn_auth(mode: RunAuth) -> pill_proto::wire::TurnAuth {
        match mode {
            RunAuth::Account => pill_proto::wire::TurnAuth::Account { grant: None },
            RunAuth::Api => pill_proto::wire::TurnAuth::Api,
        }
    }

    /// B126: thread A's Antigravity turns on its own account and thread B's
    /// through the gateway, taking turns 50 times over, each prepared as a
    /// run is (`before_run`): A always reads `oauth-personal` and B
    /// `gateway`, byte for byte, each from its own mode's home; A's run is
    /// given nothing of the gateway's and B's all of it; and nothing
    /// node-wide says a mode.
    #[test]
    fn account_and_api_runs_of_antigravity_taking_turns_never_change_each_others_settings() {
        let dir = scratch("agy-interleaved");
        let (paths, settings, agy) = agy_settings(&dir);
        let body = |files: &[SettingsFile]| files.iter().find(|file| file.path.ends_with("/antigravity-acp/settings.json")).unwrap().body.clone();
        let (account_body, api_body) = (body(&agy.account.as_ref().unwrap().files), body(&agy.files));
        assert!(account_body.contains("oauth-personal") && api_body.contains("\"gateway\""));
        let home_of = |mode: RunAuth| mode_home(&paths, "antigravity", mode).unwrap();
        let read = |mode: RunAuth| std::fs::read_to_string(home_of(mode).join(ANTIGRAVITY_ACP).join("settings.json")).unwrap();
        let prepare = |mode: RunAuth| {
            let mode = crate::grants::take_turn(&paths, &settings, "antigravity", Some(&turn_auth(mode))).unwrap();
            prepare_home(&agy, &paths).unwrap();
            write_files(&settings, Some(("antigravity", mode)), &paths).unwrap();
            let token = (mode == RunAuth::Api).then_some("tok");
            (mode, env_for(&settings, &agy, token, Some("gemini-pro-high"), mode, &paths).unwrap())
        };
        for step in 0..100 {
            let wanted = if step % 2 == 0 { RunAuth::Account } else { RunAuth::Api };
            let (mode, env) = prepare(wanted);
            assert_eq!(mode, wanted);
            assert_eq!(PathBuf::from(&env["GEMINI_HOME"]), home_of(mode).join(".gemini"), "step {step}");
            match mode {
                RunAuth::Account => {
                    assert!(!env.keys().any(|name| name.starts_with("AGY_LLM_GATEWAY_") || name == "AGY_ACP_ENABLE_GATEWAY_AUTH"), "step {step}: {env:?}");
                    assert!(!reaches_gateway(&agy, mode));
                }
                RunAuth::Api => {
                    assert_eq!(env["AGY_LLM_GATEWAY_URL"], "http://hub:1", "step {step}");
                    assert_eq!(env["AGY_ACP_ENABLE_GATEWAY_AUTH"], "1", "step {step}");
                    assert!(reaches_gateway(&agy, mode));
                }
            }
            assert_eq!(read(RunAuth::Account), account_body, "step {step}: A's settings");
            if step > 0 {
                assert_eq!(read(RunAuth::Api), api_body, "step {step}: B's settings");
            }
            assert!(!paths.data.join("grants/modes.json").exists(), "step {step}: nothing node-wide");
        }
        // Settings arriving write both modes' own, and nothing of either
        // in the shared home.
        assert!(write_files(&settings, None, &paths).is_ok());
        assert_eq!((read(RunAuth::Account), read(RunAuth::Api)), (account_body, api_body));
        assert!(!paths.harness_home("antigravity").unwrap().join(ANTIGRAVITY_ACP).join("settings.json").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// B126: each mode's home holds its own `settings.json` alone and links
    /// everything else of the shared home (sessions shared, so a thread that
    /// changes mode keeps its session); the sign-in only on its own account;
    /// set right again every time; every link relative.
    #[cfg(unix)]
    #[test]
    fn a_modes_home_shares_the_sessions_and_the_sign_in_but_never_the_settings() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("agy-mode-homes");
        let (paths, settings, agy) = agy_settings(&dir);
        prepare_home(&agy, &paths).unwrap();
        let shared = paths.harness_home("antigravity").unwrap().join(ANTIGRAVITY_ACP);
        let account = prepare_mode_home(&settings, &agy, RunAuth::Account, &paths).unwrap();
        let api = prepare_mode_home(&settings, &agy, RunAuth::Api, &paths).unwrap();
        let (acp_account, acp_api) = (account.join(ANTIGRAVITY_ACP), api.join(ANTIGRAVITY_ACP));
        let is_link = |at: &Path| std::fs::symlink_metadata(at).is_ok_and(|meta| meta.file_type().is_symlink());
        let mode_of = |at: &Path| std::fs::metadata(at).unwrap().permissions().mode() & 0o777;
        // Folders of their own, this person's alone; settings their own.
        for acp in [&acp_account, &acp_api] {
            assert!(!is_link(acp) && acp.is_dir());
            assert_eq!(mode_of(acp), 0o700);
            assert!(!is_link(&acp.join("settings.json")));
            assert_eq!(mode_of(&acp.join("settings.json")), 0o600);
            for name in ["conversations", "brain"] {
                assert!(is_link(&acp.join(name)), "{name}");
                assert!(std::fs::read_link(acp.join(name)).unwrap().is_relative());
            }
        }
        for gemini in [account.join(".gemini"), api.join(".gemini")] {
            for name in ["config", "antigravity-cli"] {
                assert!(is_link(&gemini.join(name)) && gemini.join(name).is_dir(), "{name}");
            }
        }
        // A session written through one mode's home is read through the other's.
        std::fs::write(acp_account.join("conversations/x.db"), "session").unwrap();
        assert_eq!(std::fs::read_to_string(acp_api.join("conversations/x.db")).unwrap(), "session");
        assert!(shared.join("conversations/x.db").is_file(), "kept in the shared home");
        // The sign-in: linked on its own account alone.
        std::fs::write(shared.join(ANTIGRAVITY_TOKEN), "{\"token\":\"granted\"}").unwrap();
        prepare_mode_home(&settings, &agy, RunAuth::Account, &paths).unwrap();
        prepare_mode_home(&settings, &agy, RunAuth::Api, &paths).unwrap();
        assert!(is_link(&acp_account.join(ANTIGRAVITY_TOKEN)));
        assert_eq!(std::fs::read_to_string(acp_account.join(ANTIGRAVITY_TOKEN)).unwrap(), "{\"token\":\"granted\"}");
        assert!(std::fs::symlink_metadata(acp_api.join(ANTIGRAVITY_TOKEN)).is_err(), "no sign-in through the gateway");
        // agy wrote a file of its own over the link, older than the shared
        // one: linked again, the shared one kept (a newer one is kept as the
        // shared one: see
        // `a_sign_in_agy_renewed_in_a_modes_home_is_kept_unless_a_lease_is_held`).
        std::fs::remove_file(acp_account.join(ANTIGRAVITY_TOKEN)).unwrap();
        std::fs::write(acp_account.join(ANTIGRAVITY_TOKEN), "{\"token\":\"agy's own\"}").unwrap();
        aged(&acp_account.join(ANTIGRAVITY_TOKEN), -60);
        prepare_mode_home(&settings, &agy, RunAuth::Account, &paths).unwrap();
        assert!(is_link(&acp_account.join(ANTIGRAVITY_TOKEN)));
        assert_eq!(std::fs::read_to_string(acp_account.join(ANTIGRAVITY_TOKEN)).unwrap(), "{\"token\":\"granted\"}");
        // A stray sign-in in the gateway's home: taken away.
        std::fs::write(acp_api.join(ANTIGRAVITY_TOKEN), "{\"token\":\"stray\"}").unwrap();
        prepare_mode_home(&settings, &agy, RunAuth::Api, &paths).unwrap();
        assert!(std::fs::symlink_metadata(acp_api.join(ANTIGRAVITY_TOKEN)).is_err());
        // Something agy made in one mode's home alone: moved into the shared
        // home, linked back there and into the other mode's.
        std::fs::write(acp_account.join("new-thing.json"), "new").unwrap();
        prepare_mode_home(&settings, &agy, RunAuth::Account, &paths).unwrap();
        prepare_mode_home(&settings, &agy, RunAuth::Api, &paths).unwrap();
        assert_eq!(std::fs::read_to_string(shared.join("new-thing.json")).unwrap(), "new");
        for acp in [&acp_account, &acp_api] {
            assert!(is_link(&acp.join("new-thing.json")));
            assert_eq!(std::fs::read_to_string(acp.join("new-thing.json")).unwrap(), "new");
        }
        // One the shared home has too: both kept, nothing taken away.
        std::fs::write(shared.join("both.json"), "shared").unwrap();
        std::fs::write(acp_api.join("both.json"), "mine").unwrap();
        prepare_mode_home(&settings, &agy, RunAuth::Api, &paths).unwrap();
        assert_eq!(std::fs::read_to_string(acp_api.join("both.json")).unwrap(), "mine");
        assert_eq!(std::fs::read_to_string(shared.join("both.json")).unwrap(), "shared");
        // A file being written (`.*`) is left where it is.
        std::fs::write(acp_api.join(".settings.json.tmp"), "half").unwrap();
        prepare_mode_home(&settings, &agy, RunAuth::Api, &paths).unwrap();
        assert!(acp_api.join(".settings.json.tmp").is_file() && !shared.join(".settings.json.tmp").exists());
        // A link put where the mode's settings are: its own file again.
        std::fs::remove_file(acp_api.join("settings.json")).unwrap();
        std::os::unix::fs::symlink("../../../../.gemini/antigravity-acp/settings.json", acp_api.join("settings.json")).unwrap();
        prepare_mode_home(&settings, &agy, RunAuth::Api, &paths).unwrap();
        assert!(!is_link(&acp_api.join("settings.json")));
        assert!(std::fs::read_to_string(acp_api.join("settings.json")).unwrap().contains("\"gateway\""));
        // A link that leads elsewhere is pointed back.
        std::fs::remove_file(acp_api.join("brain")).unwrap();
        std::os::unix::fs::symlink("/tmp", acp_api.join("brain")).unwrap();
        prepare_mode_home(&settings, &agy, RunAuth::Api, &paths).unwrap();
        assert_eq!(std::fs::read_link(acp_api.join("brain")).unwrap(), Path::new("../../../../.gemini/antigravity-acp/brain"));
        // Every link relative: the whole folder moved, it reads the same.
        let moved = dir.join("moved");
        std::fs::rename(dir.join("node"), &moved).unwrap();
        let acp_moved = moved.join("homes/antigravity/.modes/api/.gemini/antigravity-acp");
        assert_eq!(std::fs::read_to_string(acp_moved.join("conversations/x.db")).unwrap(), "session");
        assert!(moved.join("homes/antigravity/.modes/account/.gemini/config").is_dir());
        assert_eq!(std::fs::read_to_string(moved.join("homes/antigravity/.modes/account/.gemini/antigravity-acp").join(ANTIGRAVITY_TOKEN)).unwrap(), "{\"token\":\"granted\"}");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// B126 P2-2: a sign-in agy wrote over its account mode home's link (as
    /// it renews one) is kept as the shared one where it is the newer and no
    /// lease of the hub's is held: the node's own sign-in, or a grant agy
    /// renews. Under a lease, or older than the shared one, it is let go.
    /// Either way the link is made again.
    #[cfg(unix)]
    #[test]
    fn a_sign_in_agy_renewed_in_a_modes_home_is_kept_unless_a_lease_is_held() {
        let dir = scratch("agy-renewed-sign-in");
        let (paths, settings, agy) = agy_settings(&dir);
        prepare_home(&agy, &paths).unwrap();
        let shared = paths.harness_home("antigravity").unwrap().join(ANTIGRAVITY_ACP).join(ANTIGRAVITY_TOKEN);
        let acp = prepare_mode_home(&settings, &agy, RunAuth::Account, &paths).unwrap().join(ANTIGRAVITY_ACP);
        let at = acp.join(ANTIGRAVITY_TOKEN);
        let is_link = |at: &Path| std::fs::symlink_metadata(at).is_ok_and(|meta| meta.file_type().is_symlink());
        let read = |at: &Path| std::fs::read_to_string(at).unwrap();
        // agy writes beside the link and moves its file onto it.
        let agy_writes = |body: &str, by: i64| {
            let beside = acp.join(".acp_token.json.tmp");
            std::fs::write(&beside, body).unwrap();
            aged(&beside, by);
            std::fs::rename(&beside, &at).unwrap();
        };
        let mode_of = |at: &Path| {
            use std::os::unix::fs::PermissionsExt;
            std::fs::metadata(at).unwrap().permissions().mode() & 0o777
        };

        // The node's own sign-in (no grant held): agy's newer one is kept.
        std::fs::write(&shared, "own").unwrap();
        aged(&shared, -60);
        agy_writes("renewed", 0);
        prepare_mode_home(&settings, &agy, RunAuth::Account, &paths).unwrap();
        assert!(is_link(&at), "linked again");
        assert_eq!(read(&shared), "renewed", "kept as the shared one");
        assert_eq!(read(&at), "renewed");
        assert_eq!(mode_of(&shared), 0o600);
        // An older one: let go, the shared one kept.
        agy_writes("stale", -600);
        prepare_mode_home(&settings, &agy, RunAuth::Account, &paths).unwrap();
        assert!(is_link(&at));
        assert_eq!(read(&shared), "renewed");

        // A grant agy renews (a refresh token): a newer one is kept.
        crate::grants::take_turn(&paths, &settings, "antigravity", Some(&pill_proto::wire::TurnAuth::Account { grant: Some(agy_grant("ya29.r", "1//r", 1)) })).unwrap();
        assert!(!crate::grants::holds_leased_grant(&paths, "antigravity"));
        aged(&shared, -60);
        agy_writes("{\"token\":\"ya29.r2\",\"refresh_token\":\"1//r\"}", 0);
        prepare_mode_home(&settings, &agy, RunAuth::Account, &paths).unwrap();
        assert!(is_link(&at));
        assert!(read(&shared).contains("ya29.r2"), "renewed by agy, kept");

        // A lease of the hub's: agy's own, newer as it is, is let go.
        crate::grants::take_turn(&paths, &settings, "antigravity", Some(&pill_proto::wire::TurnAuth::Account { grant: Some(agy_grant("ya29.lease", "", 2)) })).unwrap();
        assert!(crate::grants::holds_leased_grant(&paths, "antigravity"));
        aged(&shared, -60);
        agy_writes("{\"token\":\"agy's own\"}", 0);
        prepare_mode_home(&settings, &agy, RunAuth::Account, &paths).unwrap();
        assert!(is_link(&at), "linked again");
        assert!(read(&shared).contains("ya29.lease"), "the lease kept: {}", read(&shared));
        assert!(read(&at).contains("ya29.lease"));

        // Never anything of a sign-in through the gateway.
        let api = prepare_mode_home(&settings, &agy, RunAuth::Api, &paths).unwrap().join(ANTIGRAVITY_ACP);
        assert!(std::fs::symlink_metadata(api.join(ANTIGRAVITY_TOKEN)).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// B126 M4: an Antigravity table whose account names no `settings.json`
    /// (or that has no account at all) still has one written in each mode's
    /// home, never in the shared one: a mode's home with none fails agy.
    #[test]
    fn a_modes_home_gets_its_settings_whatever_the_account_names() {
        let dir = scratch("agy-no-account");
        let (paths, settings, mut agy) = agy_settings(&dir);
        agy.account = None;
        prepare_home(&agy, &paths).unwrap();
        let wanted = agy.files.iter().find(|file| file.path.ends_with("/antigravity-acp/settings.json")).unwrap().body.clone();
        for mode in [RunAuth::Account, RunAuth::Api] {
            let at = prepare_mode_home(&settings, &agy, mode, &paths).unwrap().join(ANTIGRAVITY_ACP).join("settings.json");
            let meta = std::fs::symlink_metadata(&at).unwrap_or_else(|err| panic!("{mode:?}: {err}"));
            assert!(meta.is_file(), "{mode:?}: a file of its own");
            assert_eq!(std::fs::read_to_string(&at).unwrap().contains("gateway"), wanted.contains("gateway"), "{mode:?}");
        }
        let only = Settings { harnesses: vec![agy.clone()], ..table() };
        write_files(&only, None, &paths).unwrap();
        assert!(!paths.harness_home("antigravity").unwrap().join(ANTIGRAVITY_ACP).join("settings.json").exists(), "nothing of it in the shared home");
        // An account that names other files but not it: the same.
        agy.account = Some(pill_proto::wire::AccountSettings::default());
        let at = prepare_mode_home(&settings, &agy, RunAuth::Api, &paths).unwrap().join(ANTIGRAVITY_ACP).join("settings.json");
        assert!(std::fs::symlink_metadata(&at).unwrap().is_file());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// B126 M5: a file or folder made where a mode's home's link would go
    /// (agy, between the look and the link) is left as it is, never a
    /// reason to refuse the run. (Windows' links: `mode_links` and
    /// `tests/settings_windows.rs`.)
    #[cfg(unix)]
    #[test]
    fn a_real_entry_where_a_link_goes_is_kept_and_never_refuses_the_run() {
        let dir = scratch("agy-link-race");
        std::fs::create_dir_all(&dir).unwrap();
        let (file, folder, link) = (dir.join("file"), dir.join("folder"), dir.join("link"));
        std::fs::write(&file, "agy's").unwrap();
        std::fs::create_dir(&folder).unwrap();
        let target = Path::new("elsewhere");
        assert!(!link_to(&file, target).unwrap(), "a file kept");
        assert!(!link_to(&folder, target).unwrap(), "a folder kept");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "agy's");
        assert!(folder.is_dir());
        assert!(link_to(&link, target).unwrap());
        assert!(link_to(&link, target).unwrap(), "the same link again");
        assert_eq!(std::fs::read_link(&link).unwrap(), target);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A lock another run holds is that run's; any other reason it cannot be
    /// taken away is said, on Windows as elsewhere.
    #[test]
    fn a_lock_is_left_only_where_another_run_holds_it() {
        let dir = scratch("let-go-lock");
        let lock = dir.join("auth.lock");
        assert_eq!(let_go_lock(&lock), Ok(true), "nothing there");
        std::fs::write(&lock, "").unwrap();
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // FILE_SHARE_READ | FILE_SHARE_WRITE, and not FILE_SHARE_DELETE.
            let held = std::fs::OpenOptions::new().read(true).share_mode(3).open(&lock).unwrap();
            assert_eq!(let_go_lock(&lock), Ok(false));
            drop(held);
            // ERROR_INVALID_NAME.
            assert!(let_go_lock(&dir.join("auth|lock")).is_err());
        }
        assert_eq!(let_go_lock(&lock), Ok(true));
        assert!(!lock.exists());
        #[cfg(not(windows))]
        {
            std::fs::create_dir(&lock).unwrap();
            assert!(let_go_lock(&lock).is_err());
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_name_in_other_letters_is_the_one_known_where_the_system_says_so() {
        let known = |name: &str, any_case| as_known(name.to_owned(), CODEX_SIGN_IN, any_case);
        assert_eq!((known("AUTH.json", true).as_str(), known("Auth.LOCK", true).as_str()), ("auth.json", "auth.lock"));
        assert_eq!((known("History.jsonl", true).as_str(), known("auth.json", true).as_str()), ("History.jsonl", "auth.json"));
        assert_eq!(known("AUTH.json", false), "AUTH.json", "two files elsewhere");
    }

    /// Windows' alone to use, and the same on every system: which file of a
    /// home is a sign-in its account's home links, in any letter case.
    #[test]
    fn a_sign_in_is_known_in_any_letter_case_and_nothing_else_is() {
        let dir = scratch("account-link");
        let home = dir.join("homes/codex");
        let acp = home.join(".modes/account").join(ANTIGRAVITY_ACP);
        let account_link = |home: &Path, shared: &Path| sign_in_of(home, shared).and_then(|sign_in| account_link(home, &sign_in).unwrap());
        assert_eq!(account_link(&home, &home.join("auth.json")), None, "no home of its account made");
        std::fs::create_dir_all(&acp).unwrap();
        let named = |path: &Path| PathBuf::from(path.to_string_lossy().to_ascii_uppercase());
        for (shared, at) in [(home.join("auth.json"), home.join(".modes/account/auth.json")), (home.join(ANTIGRAVITY_ACP).join(ANTIGRAVITY_TOKEN), acp.join(ANTIGRAVITY_TOKEN))] {
            assert_eq!(account_link(&home, &shared), Some(at.clone()));
            assert_eq!(account_link(&home, &named(&shared)), Some(at), "the home's own path too");
        }
        for other in [home.join("auth.lock"), home.join("config.toml"), home.join("x/auth.json"), dir.join("homes/other/auth.json"), home.clone()] {
            assert_eq!(account_link(&home, &other), None, "{}", other.display());
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// One folder by any of Windows' names for it: in other letters than
    /// ASCII's too, its drive or share as the system resolves it.
    #[test]
    fn a_path_is_known_by_its_parts_in_any_letters() {
        let same = |a: &str, b: &str| any_case_parts(Path::new(a)) == any_case_parts(Path::new(b));
        assert!(same("/homes/\u{c9}l\u{e8}ne/AUTH.json", "/homes/\u{e9}l\u{c8}ne/auth.json"));
        assert!(!same("/homes/a/auth.json", "/homes/b/auth.json"));
        #[cfg(windows)]
        {
            assert!(same(r"\\?\C:\Users\a", r"c:\users\A") && same(r"\\?\UNC\Server\Share\a", r"\\server\share\A"));
            assert!(!same(r"\\?\C:\a", r"D:\a") && !same(r"\\server\one\a", r"\\server\two\a"));
        }
    }

    /// A mode's home that cannot be looked at is said, never taken for one
    /// with no link: a take-back would be thought done.
    #[cfg(unix)]
    #[test]
    fn an_accounts_home_that_cannot_be_read_is_said() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("account-link-shut");
        let paths = paths(&dir);
        let home = paths.harness_home("antigravity").unwrap();
        let shared = home.join(ANTIGRAVITY_ACP).join(ANTIGRAVITY_TOKEN);
        let account = home.join(".modes/account");
        std::fs::create_dir_all(account.join(ANTIGRAVITY_ACP)).unwrap();
        let linked = account.join(ANTIGRAVITY_ACP).join(ANTIGRAVITY_TOKEN);
        assert_eq!(sign_in_links(&paths, &home, &shared), (vec![linked], Vec::new()));
        std::fs::set_permissions(&account, std::fs::Permissions::from_mode(0o000)).unwrap();
        // Root looks at it all the same.
        let shut = std::fs::symlink_metadata(account.join(ANTIGRAVITY_ACP)).is_err();
        let (links, failed) = sign_in_links(&paths, &home, &shared);
        std::fs::set_permissions(&account, std::fs::Permissions::from_mode(0o700)).unwrap();
        if shut {
            assert!(links.is_empty() && failed.len() == 1 && failed[0].contains("account"), "{links:?} {failed:?}");
        }
        // A link, or a file, on the way is no home of its account's.
        std::fs::remove_dir_all(&account).unwrap();
        std::fs::write(&account, "").unwrap();
        assert_eq!(sign_in_links(&paths, &home, &shared), (Vec::new(), Vec::new()));
        std::fs::remove_file(&account).unwrap();
        std::fs::create_dir_all(dir.join("away").join(ANTIGRAVITY_ACP)).unwrap();
        std::os::unix::fs::symlink(dir.join("away"), &account).unwrap();
        assert_eq!(sign_in_links(&paths, &home, &shared), (Vec::new(), Vec::new()));
        let _ = std::fs::remove_dir_all(dir);
    }

    fn codex_settings(dir: &Path, name: &str) -> (Paths, Settings, HarnessSettings) {
        use pill_proto::McpServer;
        let paths = paths(dir);
        let tables = shipped();
        let codex = tables.iter().find(|table| table.harness == name).unwrap().clone();
        let mut settings = Settings { address: Some("http://hub:1".into()), harnesses: tables, ..table() };
        settings.mcp_servers = vec![McpServer { name: "docs".into(), target: "https://docs.example/mcp".into(), on: true, projects: Vec::new() }];
        check(&settings).unwrap();
        (paths, settings, codex)
    }

    fn is_link(at: &Path) -> bool {
        std::fs::symlink_metadata(at).is_ok_and(|meta| meta.file_type().is_symlink())
    }

    /// B126-FU: thread A's Codex (and Codex Security) turns on its own
    /// account and thread B's through the gateway, taking turns 100 times
    /// over, each prepared as a run is: each reads its own `config.toml`
    /// byte for byte from its own mode's home (`CODEX_HOME`), with the
    /// node's MCP servers merged in and background compaction on in both;
    /// the shared home's `config.toml` is never written, whatever writes;
    /// SQLite stays in the shared home (`CODEX_SQLITE_HOME`).
    #[test]
    fn account_and_api_runs_of_codex_taking_turns_never_change_each_others_config() {
        for name in ["codex", "codex-security"] {
            let dir = scratch(&format!("{name}-interleaved"));
            let (paths, settings, codex) = codex_settings(&dir, name);
            let shared = paths.harness_home(name).unwrap();
            let home_of = |mode: RunAuth| mode_home(&paths, name, mode).unwrap();
            let read = |mode: RunAuth| std::fs::read_to_string(home_of(mode).join("config.toml")).unwrap();
            let prepare = |mode: RunAuth| {
                let mode = crate::grants::take_turn(&paths, &settings, name, Some(&turn_auth(mode))).unwrap();
                prepare_home(&codex, &paths).unwrap();
                write_files(&settings, Some((name, mode)), &paths).unwrap();
                let token = (mode == RunAuth::Api).then_some("tok");
                (mode, env_for(&settings, &codex, token, Some("gpt-6-sol"), mode, &paths).unwrap())
            };
            let mut bodies: BTreeMap<&str, String> = BTreeMap::new();
            for step in 0..100 {
                let wanted = if step % 2 == 0 { RunAuth::Account } else { RunAuth::Api };
                let (mode, env) = prepare(wanted);
                assert_eq!(mode, wanted);
                assert_eq!(PathBuf::from(&env["CODEX_HOME"]), home_of(mode), "{name} step {step}");
                assert_eq!(PathBuf::from(&env["CODEX_SQLITE_HOME"]), shared, "{name} step {step}");
                let config: toml_edit::DocumentMut = read(mode).parse().unwrap();
                assert!(config["mcp_servers"].get("docs").is_some(), "{name} step {step}: the node's MCP servers merged in");
                if name == "codex" {
                    assert_eq!(config["features"]["async_compaction"].as_bool(), Some(true), "{name} step {step}");
                }
                match mode {
                    RunAuth::Account => {
                        assert_eq!(config["model_provider"].as_str(), Some("openai"), "{name} step {step}");
                        assert!(!env.contains_key("PILL_MODEL_KEY"), "{name} step {step}");
                    }
                    RunAuth::Api => {
                        assert_eq!(config["model_provider"].as_str(), Some("pill"), "{name} step {step}");
                        assert_eq!(config["model_providers"]["pill"]["base_url"].as_str(), Some("http://hub:1/v1"));
                        assert_eq!(env["PILL_MODEL_KEY"], "tok", "{name} step {step}");
                    }
                }
                // Each mode's reads exactly as it did: the other's run never
                // wrote it.
                for other in [RunAuth::Account, RunAuth::Api] {
                    if let Some(was) = bodies.get(other.as_str()) {
                        assert_eq!(&read(other), was, "{name} step {step}: {other:?}'s config.toml");
                    }
                }
                bodies.insert(mode.as_str(), read(mode));
                assert!(!shared.join("config.toml").exists(), "{name} step {step}: never the shared home's");
                assert!(std::fs::symlink_metadata(home_of(RunAuth::Api).join("auth.json")).is_err(), "{name} step {step}: no sign-in through the gateway");
            }
            // Settings arriving write both modes' own, and nothing in the
            // shared home, by `apply` either.
            write_files(&settings, None, &paths).unwrap();
            assert_eq!(read(RunAuth::Account), bodies["account"]);
            assert_eq!(read(RunAuth::Api), bodies["api"]);
            assert!(!shared.join("config.toml").exists());
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// B126-FU P2-1: on a fresh home, Codex Security's `out` (where a scan
    /// whose thread's own output folder is inside the scanned folder writes
    /// its runs, `CODEX_HOME/out/<thread>`) is the shared home's from each
    /// mode's very first run, so the node finds the run where it reads
    /// ([`crate::codex_security_scan::turn_ended`]); its `state` likewise
    /// (the harness sets `CODEX_SECURITY_STATE_DIR` to `CODEX_HOME/state`).
    /// Plain Codex makes no `out`. And what Codex makes on its first run in
    /// each mode at once (archived sessions, rules, logs...) is never kept
    /// apart: made in the shared home first.
    #[test]
    fn a_codex_security_scan_written_in_either_modes_home_is_found_in_the_shared_out() {
        let dir = scratch("codex-security-out");
        let (paths, settings, security) = codex_settings(&dir, "codex-security");
        prepare_home(&security, &paths).unwrap();
        let shared = paths.harness_home("codex-security").unwrap();
        assert!(!shared.join("out").exists(), "a fresh home: no out yet");
        let thread = pill_proto::ThreadId::parse("thr_01M9J0TFCCPYV3DERX693PRR8C").unwrap();
        let began = std::time::SystemTime::now();
        for (mode, run) in [(RunAuth::Api, "run-api"), (RunAuth::Account, "run-account")] {
            write_files(&settings, Some(("codex-security", mode)), &paths).unwrap();
            let env = env_for(&settings, &security, Some("seat-key"), Some("gpt-6-sol"), mode, &paths).unwrap();
            let home = PathBuf::from(&env["CODEX_HOME"]);
            assert_eq!(home, mode_home(&paths, "codex-security", mode).unwrap());
            for name in ["out", "state"] {
                assert!(is_link(&home.join(name)), "{mode:?}: {name} is a link");
                assert_eq!(std::fs::canonicalize(home.join(name)).unwrap(), std::fs::canonicalize(shared.join(name)).unwrap(), "{mode:?}: {name} is the shared one");
            }
            // The harness's fallback: `CODEX_HOME/out/<thread>/<run>`.
            let at = home.join("out").join(thread.as_str()).join(run);
            std::fs::create_dir_all(&at).unwrap();
            std::fs::write(at.join("report.md"), "# report").unwrap();
        }
        let found = crate::codex_security_scan::sealed_runs(&[shared.join("out").join(thread.as_str())], began, &thread);
        let mut runs: Vec<&str> = found.iter().map(|frame| frame.run_id.as_str()).collect();
        runs.sort_unstable();
        assert_eq!(runs, ["run-account", "run-api"], "both modes' runs are read where the node reads");
        for mode in [RunAuth::Api, RunAuth::Account] {
            let home = mode_home(&paths, "codex-security", mode).unwrap();
            for name in CODEX_SHARED {
                assert!(is_link(&home.join(name)), "{mode:?}: {name}");
                assert!(shared.join(name).is_dir(), "{name}: made in the shared home first");
            }
        }
        // Plain Codex has no scan output of its own.
        let (paths, settings, codex) = codex_settings(&dir.join("plain"), "codex");
        prepare_home(&codex, &paths).unwrap();
        let home = prepare_mode_home(&settings, &codex, RunAuth::Api, &paths).unwrap();
        assert!(std::fs::symlink_metadata(home.join("out")).is_err());
        assert!(!paths.harness_home("codex").unwrap().join("out").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The pictures of one run after another, in either mode, are each taken by the
    /// engine from the run's own home: its folder of them is never made a link, and
    /// one an older node made is a folder again, the pictures in the shared home left.
    #[test]
    fn a_codex_homes_pictures_are_taken_from_every_run_not_the_first_alone() {
        for name in ["codex", "codex-security"] {
            let dir = scratch(&format!("{name}-pictures"));
            let (paths, settings, codex) = codex_settings(&dir, name);
            prepare_home(&codex, &paths).unwrap();
            let shared = paths.harness_home(name).unwrap().join(CODEX_PICTURES);
            std::fs::create_dir_all(&shared).unwrap();
            std::fs::write(shared.join("before.png"), "made before").unwrap();
            let uploads = zeron_engine::uploads::Uploads::from_root(&dir.join("uploads"));
            for mode in [RunAuth::Account, RunAuth::Api] {
                let own = mode_home(&paths, name, mode).unwrap().join(CODEX_PICTURES);
                if mode == RunAuth::Account {
                    // As an older node left it.
                    write_files(&settings, Some((name, mode)), &paths).unwrap();
                    symlink(&shared, &own).unwrap();
                }
                for run in ["one", "two", "three"] {
                    write_files(&settings, Some((name, mode)), &paths).unwrap();
                    // Codex makes its folder where there is none.
                    let made = own.join(run).join("p.png");
                    std::fs::create_dir_all(made.parent().unwrap()).unwrap();
                    std::fs::write(&made, b"\x89PNG\r\n\x1a\nfixture").unwrap();
                    let taken = uploads.import_own_generated_image("a-chat", &made, &own, &format!("{mode:?} {run}"));
                    assert!(taken.is_ok(), "{name}, {mode:?}, run {run}: {:?}", taken.err());
                }
                assert!(own.join("one").join("p.png").is_file(), "those of the runs before are left");
            }
            assert_eq!(names_in(&shared).unwrap(), ["before.png"]);
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// B126-FU: each Codex mode's home holds its own `config.toml` alone and
    /// links everything else of the shared home (sessions, skills, history,
    /// Codex Security's state...), every link relative; the sign-in and its
    /// lock only on its own account; never a database, its journals, `tmp`
    /// or a file being written; set right again every time.
    #[cfg(unix)]
    #[test]
    fn a_codex_modes_home_shares_its_sessions_and_sign_in_but_never_its_config_or_databases() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("codex-mode-homes");
        let (paths, settings, codex) = codex_settings(&dir, "codex");
        prepare_home(&codex, &paths).unwrap();
        let shared = paths.harness_home("codex").unwrap();
        std::fs::write(shared.join("history.jsonl"), "{\"one\":1}\n").unwrap();
        std::fs::write(shared.join("auth.json"), "{\"tokens\":\"granted\"}").unwrap();
        std::fs::write(shared.join("state_5.sqlite"), "db").unwrap();
        std::fs::write(shared.join("state_5.sqlite-wal"), "wal").unwrap();
        std::fs::create_dir_all(shared.join("tmp/arg0")).unwrap();
        let account = prepare_mode_home(&settings, &codex, RunAuth::Account, &paths).unwrap();
        let api = prepare_mode_home(&settings, &codex, RunAuth::Api, &paths).unwrap();
        let mode_of = |at: &Path| std::fs::metadata(at).unwrap().permissions().mode() & 0o777;
        for home in [&account, &api] {
            assert!(!is_link(home) && home.is_dir());
            assert_eq!(mode_of(home), 0o700);
            assert!(!is_link(&home.join("config.toml")));
            assert_eq!(mode_of(&home.join("config.toml")), 0o600);
            for name in CODEX_SHARED.into_iter().chain(["history.jsonl"]) {
                assert!(is_link(&home.join(name)), "{name}");
                assert_eq!(std::fs::read_link(home.join(name)).unwrap(), Path::new("../..").join(name), "{name}: relative");
            }
            for name in ["state_5.sqlite", "state_5.sqlite-wal", "tmp", ".modes"] {
                assert!(std::fs::symlink_metadata(home.join(name)).is_err(), "{name} never linked");
            }
        }
        // A session written through one mode's home is read through the other's.
        std::fs::create_dir_all(api.join("sessions/2026/12/18")).unwrap();
        std::fs::write(api.join("sessions/2026/12/18/rollout-x.jsonl"), "session").unwrap();
        assert_eq!(std::fs::read_to_string(account.join("sessions/2026/12/18/rollout-x.jsonl")).unwrap(), "session");
        assert!(shared.join("sessions/2026/12/18/rollout-x.jsonl").is_file(), "kept in the shared home");
        // The sign-in and its lock: linked on its own account alone.
        for name in ["auth.json", "auth.lock"] {
            assert!(is_link(&account.join(name)), "{name}");
            assert_eq!(std::fs::read_link(account.join(name)).unwrap(), Path::new("../..").join(name));
            assert!(std::fs::symlink_metadata(api.join(name)).is_err(), "{name}: nothing through the gateway");
        }
        assert_eq!(std::fs::read_to_string(account.join("auth.json")).unwrap(), "{\"tokens\":\"granted\"}");
        // Codex renews it through the link: the shared one is written.
        std::fs::write(account.join("auth.json"), "{\"tokens\":\"renewed\"}").unwrap();
        assert_eq!(std::fs::read_to_string(shared.join("auth.json")).unwrap(), "{\"tokens\":\"renewed\"}");
        // A stray sign-in or lock in the gateway's home, a file or a link:
        // taken away.
        std::fs::write(api.join("auth.json"), "{\"tokens\":\"stray\"}").unwrap();
        std::os::unix::fs::symlink("../../auth.lock", api.join("auth.lock")).unwrap();
        prepare_mode_home(&settings, &codex, RunAuth::Api, &paths).unwrap();
        for name in ["auth.json", "auth.lock"] {
            assert!(std::fs::symlink_metadata(api.join(name)).is_err(), "{name}");
        }
        // A lock file Codex made in place of the link: the shared home's
        // where it has none, then linked; else let go.
        std::fs::remove_file(account.join("auth.lock")).unwrap();
        std::fs::write(account.join("auth.lock"), "").unwrap();
        prepare_mode_home(&settings, &codex, RunAuth::Account, &paths).unwrap();
        assert!(is_link(&account.join("auth.lock")) && shared.join("auth.lock").is_file());
        std::fs::remove_file(account.join("auth.lock")).unwrap();
        std::fs::write(account.join("auth.lock"), "mine").unwrap();
        prepare_mode_home(&settings, &codex, RunAuth::Account, &paths).unwrap();
        assert!(is_link(&account.join("auth.lock")));
        assert_eq!(std::fs::read_to_string(shared.join("auth.lock")).unwrap(), "", "the shared lock kept");
        // Something Codex made in one mode's home alone: moved into the
        // shared home, linked back there and into the other mode's.
        std::fs::write(account.join("models_cache.json"), "models").unwrap();
        std::fs::create_dir_all(account.join("memories")).unwrap();
        prepare_mode_home(&settings, &codex, RunAuth::Account, &paths).unwrap();
        prepare_mode_home(&settings, &codex, RunAuth::Api, &paths).unwrap();
        assert_eq!(std::fs::read_to_string(shared.join("models_cache.json")).unwrap(), "models");
        assert!(shared.join("memories").is_dir() && !is_link(&shared.join("memories")));
        for home in [&account, &api] {
            assert!(is_link(&home.join("models_cache.json")) && is_link(&home.join("memories")));
            assert_eq!(std::fs::read_to_string(home.join("models_cache.json")).unwrap(), "models");
        }
        // One the shared home has too: both kept, nothing taken away.
        std::fs::write(shared.join("version.json"), "shared").unwrap();
        std::fs::write(api.join("version.json"), "mine").unwrap();
        prepare_mode_home(&settings, &codex, RunAuth::Api, &paths).unwrap();
        assert_eq!(std::fs::read_to_string(api.join("version.json")).unwrap(), "mine");
        assert_eq!(std::fs::read_to_string(shared.join("version.json")).unwrap(), "shared");
        // Databases, their journals, `tmp` and files being written stay
        // where Codex made them: never linked, never moved.
        for name in ["logs_2.sqlite", "logs_2.sqlite-wal", "logs_2.sqlite-shm", "logs_2.sqlite-journal", ".auth-x.tmp", ".config.toml.pill-new.1"] {
            std::fs::write(api.join(name), "its own").unwrap();
        }
        std::fs::create_dir_all(api.join("tmp/arg0")).unwrap();
        prepare_mode_home(&settings, &codex, RunAuth::Api, &paths).unwrap();
        for name in ["logs_2.sqlite", "logs_2.sqlite-wal", "logs_2.sqlite-shm", "logs_2.sqlite-journal", ".auth-x.tmp", ".config.toml.pill-new.1", "tmp"] {
            assert!(!is_link(&api.join(name)) && api.join(name).exists(), "{name} kept where it is");
            assert!(!shared.join(name).exists() || name == "tmp", "{name} never moved");
        }
        assert!(std::fs::symlink_metadata(account.join("logs_2.sqlite")).is_err());
        // A link put where the mode's config is: its own file again.
        std::fs::remove_file(api.join("config.toml")).unwrap();
        std::os::unix::fs::symlink("../../config.toml", api.join("config.toml")).unwrap();
        prepare_mode_home(&settings, &codex, RunAuth::Api, &paths).unwrap();
        assert!(!is_link(&api.join("config.toml")));
        assert!(std::fs::read_to_string(api.join("config.toml")).unwrap().contains("model_provider = \"pill\""));
        assert!(!shared.join("config.toml").exists());
        // A link that leads elsewhere is pointed back.
        std::fs::remove_file(api.join("sessions")).unwrap();
        std::os::unix::fs::symlink("/tmp", api.join("sessions")).unwrap();
        prepare_mode_home(&settings, &codex, RunAuth::Api, &paths).unwrap();
        assert_eq!(std::fs::read_link(api.join("sessions")).unwrap(), Path::new("../../sessions"));
        // Every link relative: the whole folder moved, it reads the same.
        let moved = dir.join("moved");
        std::fs::rename(dir.join("node"), &moved).unwrap();
        let api_moved = moved.join("homes/codex/.modes/api");
        assert_eq!(std::fs::read_to_string(api_moved.join("sessions/2026/12/18/rollout-x.jsonl")).unwrap(), "session");
        assert_eq!(std::fs::read_to_string(moved.join("homes/codex/.modes/account/auth.json")).unwrap(), "{\"tokens\":\"renewed\"}");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// B126-FU: a sign-in Codex wrote over its account mode home's link (an
    /// older Codex replacing the link) is kept as the shared one where it is
    /// the newer; an older one is let go. Either way the link is made again,
    /// and nothing of it reaches the gateway's home.
    #[cfg(unix)]
    #[test]
    fn a_sign_in_codex_wrote_over_its_link_is_kept_where_it_is_the_newer() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("codex-renewed-sign-in");
        let (paths, settings, codex) = codex_settings(&dir, "codex");
        prepare_home(&codex, &paths).unwrap();
        let shared = paths.harness_home("codex").unwrap().join("auth.json");
        let account = prepare_mode_home(&settings, &codex, RunAuth::Account, &paths).unwrap();
        let at = account.join("auth.json");
        let read = |at: &Path| std::fs::read_to_string(at).unwrap();
        let codex_writes = |body: &str, by: i64| {
            let beside = account.join(".auth-renewed.tmp");
            std::fs::write(&beside, body).unwrap();
            aged(&beside, by);
            std::fs::rename(&beside, &at).unwrap();
        };
        // None shared yet: kept.
        codex_writes("first", 0);
        prepare_mode_home(&settings, &codex, RunAuth::Account, &paths).unwrap();
        assert!(is_link(&at));
        assert_eq!(read(&shared), "first");
        assert_eq!(std::fs::metadata(&shared).unwrap().permissions().mode() & 0o777, 0o600);
        // Newer than the shared one: kept.
        aged(&shared, -60);
        codex_writes("renewed", 0);
        prepare_mode_home(&settings, &codex, RunAuth::Account, &paths).unwrap();
        assert!(is_link(&at), "linked again");
        assert_eq!(read(&shared), "renewed", "kept as the shared one");
        // Older: let go, the shared one kept.
        codex_writes("stale", -600);
        prepare_mode_home(&settings, &codex, RunAuth::Account, &paths).unwrap();
        assert!(is_link(&at));
        assert_eq!(read(&shared), "renewed");
        assert_eq!(read(&at), "renewed");
        let api = prepare_mode_home(&settings, &codex, RunAuth::Api, &paths).unwrap();
        assert!(std::fs::symlink_metadata(api.join("auth.json")).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// B126-FU: a Codex table with no account still has a `config.toml`
    /// written in each mode's home, never in the shared one.
    #[test]
    fn a_codex_modes_home_gets_its_config_with_no_account() {
        let dir = scratch("codex-no-account");
        let (paths, settings, mut codex) = codex_settings(&dir, "codex");
        codex.account = None;
        prepare_home(&codex, &paths).unwrap();
        for mode in [RunAuth::Account, RunAuth::Api] {
            let at = prepare_mode_home(&settings, &codex, mode, &paths).unwrap().join("config.toml");
            assert!(std::fs::symlink_metadata(&at).unwrap_or_else(|err| panic!("{mode:?}: {err}")).is_file(), "{mode:?}");
            let config: toml_edit::DocumentMut = std::fs::read_to_string(&at).unwrap().parse().unwrap();
            assert_eq!(config["model_provider"].as_str(), Some("pill"), "{mode:?}: the one body there is");
            assert!(config["mcp_servers"].get("docs").is_some(), "{mode:?}");
        }
        let only = Settings { harnesses: vec![codex.clone()], ..settings.clone() };
        write_files(&only, None, &paths).unwrap();
        write_files(&only, Some(("codex", RunAuth::Api)), &paths).unwrap();
        assert!(!paths.harness_home("codex").unwrap().join("config.toml").exists(), "nothing of it in the shared home");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A file of one Codex mode's is its own by the name Windows gives it on
    /// the disk too, and stays in its mode's home.
    #[test]
    fn a_codex_file_of_one_mode_is_its_own_by_each_of_its_names() {
        let dir = scratch("codex-own-names");
        let (paths, settings, codex) = codex_settings(&dir, "codex");
        let with = |names: &[&str]| {
            let mut table = codex.clone();
            table.account.as_mut().unwrap().files.extend(names.iter().map(|name| SettingsFile { path: format!("{{home}}/{name}"), body: "one mode's\n".into() }));
            table
        };
        let own = |names: &[&str], ends_dropped| codex_own_names(&with(names), ends_dropped).unwrap().into_iter().collect::<Vec<_>>();
        let dotted = ["theme.json.", "Keys.json. ."];
        assert_eq!(own(&dotted, false), ["Keys.json. .", "config.toml", "theme.json."]);
        assert_eq!(own(&dotted, true), ["Keys.json", "Keys.json. .", "config.toml", "theme.json", "theme.json."]);

        let table = with(&["theme.json."]);
        prepare_home(&table, &paths).unwrap();
        let themes = |home: &Path| names_in(home).unwrap().iter().filter(|name| name.starts_with("theme.json")).count();
        for _ in 0..3 {
            let [account, api] = [RunAuth::Account, RunAuth::Api].map(|mode| prepare_mode_home(&settings, &table, mode, &paths).unwrap_or_else(|why| panic!("{mode:?}: {why}")));
            assert_eq!(std::fs::read_to_string(account.join("theme.json.")).unwrap(), "one mode's\n");
            assert_eq!((themes(&account), themes(&api), themes(&paths.harness_home("codex").unwrap())), (1, 0, 0));
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A file of one Codex mode's is straight in its home, as the shipped
    /// settings have it. Settings that name one in a folder, outside the home,
    /// in the sign-in's place (in any letters; on Windows, with dots or spaces
    /// after its name too) or in letters a disk may take for others are
    /// refused from the first run on, in either mode, with nothing linked,
    /// written or moved. A file both modes share may be in a folder.
    #[test]
    fn a_codex_file_of_one_mode_is_straight_in_its_home_or_refused() {
        for (path, name) in [("config.toml", Some("config.toml")), ("theme.json.", Some("theme.json.")), ("themes/dark.json", None), ("themes/dark.json.", None), ("themes/", None), ("./theme.json", None), ("..", None), ("", None), ("auth.json", None), ("AUTH.json", None), ("auth.lock", None), ("Auth.LOCK", None), ("auth.jſon", None)] {
            for ends_dropped in [false, true] {
                assert_eq!(codex_mode_file(&format!("{{home}}/{path}"), ends_dropped), name, "{path:?}, ends_dropped {ends_dropped}");
            }
        }
        // Dots and spaces after the sign-in's name are dropped on Windows,
        // and another file's elsewhere.
        for name in ["auth.json.", "AUTH.json. .", "auth.lock.", "Auth.LOCK .."] {
            let path = format!("{{home}}/{name}");
            assert_eq!((codex_mode_file(&path, false), codex_mode_file(&path, true)), (Some(name), None), "{name:?}");
        }
        assert_eq!(codex_mode_file(" {home}/theme.json\n", cfg!(windows)), Some("theme.json"));
        assert_eq!(codex_mode_file("/etc/theme.json", cfg!(windows)), None);

        for harness in ["codex", "codex-security"] {
            let dir = scratch(&format!("{harness}-mode-file-place"));
            let (paths, settings, shipped) = codex_settings(&dir, harness);
            prepare_home(&shipped, &paths).unwrap();
            let home = paths.harness_home(harness).unwrap();
            std::fs::write(home.join("auth.json"), "signed in").unwrap();
            let named = |rel: &str| SettingsFile { path: format!("{{home}}/{rel}"), body: "one mode's\n".into() };
            let shared = || names_in(&home).unwrap().into_iter().filter(|name| name != MODE_HOMES).collect::<std::collections::BTreeSet<_>>();
            let before = shared();
            for rel in ["themes/dark.json", "auth.json", "AUTH.json", "auth.lock", "theme.jſon"] {
                let mut codex = shipped.clone();
                codex.account.as_mut().unwrap().files.push(named(rel));
                for mode in [RunAuth::Account, RunAuth::Api, RunAuth::Account] {
                    let why = prepare_mode_home(&settings, &codex, mode, &paths).unwrap_err();
                    assert!(why.contains(rel) && why.contains("straight in {home}") && why.contains("never as its sign-in"), "{harness} {mode:?}: {why}");
                    assert_eq!(names_in(&home.join(MODE_HOMES).join(mode.as_str())).unwrap(), Vec::<String>::new(), "{harness} {mode:?} {rel}");
                }
            }
            assert_eq!(shared(), before, "{harness}");
            assert_eq!(std::fs::read_to_string(home.join("auth.json")).unwrap(), "signed in", "{harness}");
            // Straight in it: each run again, its account's alone.
            let mut codex = shipped.clone();
            codex.account.as_mut().unwrap().files.push(named("theme.json"));
            // A shared one in a folder: neither mode's own.
            codex.files.push(named("themes/dark.json"));
            for _ in 0..3 {
                let [account, api] = [RunAuth::Account, RunAuth::Api].map(|mode| prepare_mode_home(&settings, &codex, mode, &paths).unwrap_or_else(|why| panic!("{harness} {mode:?}: {why}")));
                assert_eq!(std::fs::read_to_string(account.join("theme.json")).unwrap(), "one mode's\n");
                assert!(!api.join("theme.json").exists() && !home.join("theme.json").exists() && !api.join("auth.json").exists(), "{harness}");
            }
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// The shipped settings with an MCP server of the node's, and Muse's own.
    fn muse_settings(dir: &Path) -> (Paths, Settings, HarnessSettings) {
        let (paths, mut settings, _) = codex_settings(dir, "codex");
        settings.harnesses = shipped();
        let muse = settings.harnesses.iter().find(|entry| entry.harness == "muse").unwrap().clone();
        (paths, settings, muse)
    }

    /// No run of Muse, on its account or through the gateway, where its
    /// home's own variables name no absolute `XDG_CONFIG_HOME`: it would read
    /// the person's own `~/.config/muse`. One its other variables name does
    /// not stand in: the mode's `settings.json` is not written there.
    #[test]
    fn a_muse_run_is_refused_where_its_home_names_no_config_root() {
        let dir = scratch("muse-no-config-root");
        let (paths, settings, muse) = muse_settings(&dir);
        let run = |table: &HarnessSettings, mode: RunAuth| env_for(&settings, table, Some("tok"), None, mode, &paths);
        let named = |value: Option<&str>| {
            let mut table = muse.clone();
            let env = &mut table.home.as_mut().unwrap().env;
            env.remove(XDG_CONFIG_HOME_VAR).expect("the shipped table names it");
            env.extend(value.map(|value| (XDG_CONFIG_HOME_VAR.to_owned(), value.to_owned())));
            table
        };
        let mut beside = named(None);
        beside.env.insert(XDG_CONFIG_HOME_VAR.to_owned(), "{home}/xdg/config".to_owned());
        let mut homeless = beside.clone();
        homeless.home = None;
        for mode in [RunAuth::Account, RunAuth::Api] {
            for (what, table) in [("left out", named(None)), ("empty", named(Some(""))), ("relative", named(Some("xdg/config"))), ("beside its home", beside.clone()), ("no home", homeless.clone())] {
                let why = run(&table, mode).expect_err(what);
                assert!(why.contains("name no absolute XDG_CONFIG_HOME"), "{what}, {mode:?}: {why}");
            }
            assert!(run(&muse, mode).is_ok(), "{mode:?}: the shipped table runs");
            assert!(run(&named(Some("{home}/xdg/config/")), mode).is_ok(), "{mode:?}: the same folder");
        }
        // Why nothing beside its home stands in: no settings of the mode's there.
        prepare_home(&beside, &paths).unwrap();
        write_files(&Settings { harnesses: vec![beside], ..settings.clone() }, Some(("muse", RunAuth::Api)), &paths).unwrap();
        assert!(!paths.harness_home("muse").unwrap().join("xdg/config/muse/settings.json").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Nor where they name an absolute folder that is not its mode's
    /// `xdg/config`, in either mode: no `settings.json` that names the gateway
    /// is there for a gateway run, which holds the gateway's token, and no
    /// sign-in of the hub's for one on its account.
    #[test]
    fn a_muse_run_is_refused_where_its_config_root_is_not_its_modes() {
        let dir = scratch("muse-other-config-root");
        let (paths, settings, muse) = muse_settings(&dir);
        let home = paths.harness_home("muse").unwrap();
        let outside = dir.join("outside").to_string_lossy().into_owned();
        let shared = home.join(XDG_CONFIG).to_string_lossy().into_owned();
        for named in ["{home}/elsewhere", "{home}/xdg", "{home}/xdg/config/muse", "{home}/xdg/config/../config", outside.as_str(), shared.as_str()] {
            let mut table = muse.clone();
            table.home.as_mut().unwrap().env.insert(XDG_CONFIG_HOME_VAR.to_owned(), named.to_owned());
            for mode in [RunAuth::Account, RunAuth::Api] {
                let why = env_for(&settings, &table, Some("tok"), None, mode, &paths).expect_err(named);
                assert!(why.contains(&format!("name `{named}` as XDG_CONFIG_HOME")) && why.ends_with("name it `{home}/xdg/config`"), "{named}, {mode:?}: {why}");
            }
        }
        // Why: the gateway run's settings are written in its mode's folder
        // alone, whatever the home's variables name.
        let mut table = muse.clone();
        table.home.as_mut().unwrap().env.insert(XDG_CONFIG_HOME_VAR.to_owned(), "{home}/elsewhere".to_owned());
        prepare_home(&table, &paths).unwrap();
        write_files(&Settings { harnesses: vec![table], ..settings.clone() }, Some(("muse", RunAuth::Api)), &paths).unwrap();
        let api = mode_home(&paths, "muse", RunAuth::Api).unwrap();
        assert!(api.join("xdg/config/muse/settings.json").is_file() && !api.join("elsewhere/muse/settings.json").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Nor a run through the gateway whose mode's `settings.json` does not
    /// name it: it holds the gateway's token, and would send it to Meta, or to
    /// whatever address is named. On its account it holds none, and runs.
    #[test]
    fn a_muse_gateway_run_is_refused_where_its_settings_file_does_not_name_the_gateway() {
        const AT: &str = "{home}/xdg/config/muse/settings.json";
        let dir = scratch("muse-no-gateway-named");
        let (paths, settings, muse) = muse_settings(&dir);
        let address = settings.address.clone().unwrap();
        let run = |table: &HarnessSettings, mode: RunAuth| env_for(&settings, table, Some("tok"), None, mode, &paths);
        let with = |files: &[(&str, &str)]| {
            let mut table = muse.clone();
            table.files = files.iter().map(|(path, body)| SettingsFile { path: (*path).to_owned(), body: (*body).to_owned() }).collect();
            table
        };
        let naming = |base: &str| json!({ "schema_version": 1, "endpoint_transport": { "base_url": base, "auth": "bearer" } }).to_string();
        let good = naming("{address}/v1");
        let verbatim = format!("{VERBATIM}{good}");

        let none = "no address for its models";
        let other = "not the gateway's";
        for (what, table, says) in [
            ("no file", with(&[]), "no settings.json"),
            ("one beside it", with(&[("{home}/xdg/config/muse/other.json", &good)]), "no settings.json"),
            ("no endpoint_transport", with(&[(AT, r#"{"schema_version":1}"#)]), none),
            ("no base_url", with(&[(AT, r#"{"schema_version":1,"endpoint_transport":{"auth":"bearer"}}"#)]), none),
            ("no object", with(&[(AT, r#"{"schema_version":1,"endpoint_transport":"auto"}"#)]), none),
            ("an empty one", with(&[(AT, &naming(" "))]), none),
            ("not JSON", with(&[(AT, "endpoint_transport = 1")]), "not JSON"),
            ("another address", with(&[(AT, &naming("https://api.example/v1"))]), other),
            ("one that starts as the gateway's", with(&[(AT, &naming("{address}.example/v1"))]), other),
            ("not its /v1", with(&[(AT, &naming("{address}"))]), other),
            ("never filled in", with(&[(AT, &verbatim)]), other),
            ("taken back by a later one", with(&[(AT, &good), (AT, r#"{"schema_version":1}"#)]), none),
        ] {
            let why = run(&table, RunAuth::Api).expect_err(what);
            assert!(why.starts_with("Muse was not run: ") && why.contains(says) && why.contains(AT), "{what}: {why}");
            assert!(run(&table, RunAuth::Account).is_ok_and(|env| !env.contains_key("META_API_KEY")), "{what}: its account's runs hold no token");
        }

        for (what, table) in [
            ("the shipped table", muse.clone()),
            ("its path and address with room round them", with(&[(&format!(" {AT} "), &naming(" {address}/v1/ "))])),
            ("the address itself", with(&[(AT, &naming(&format!("{address}/v1")))])),
            ("given by a later one", with(&[(AT, r#"{"schema_version":1}"#), (AT, &good)])),
        ] {
            let env = run(&table, RunAuth::Api).unwrap_or_else(|why| panic!("{what}: {why}"));
            assert_eq!(env["META_API_KEY"], "tok", "{what}");
        }

        // A settings.json an earlier table left in the mode's home does not
        // stand in for one the settings no longer have.
        prepare_home(&muse, &paths).unwrap();
        write_files(&settings, Some(("muse", RunAuth::Api)), &paths).unwrap();
        let bare = with(&[]);
        write_files(&Settings { harnesses: vec![bare.clone()], ..settings.clone() }, Some(("muse", RunAuth::Api)), &paths).unwrap();
        assert!(mode_home(&paths, "muse", RunAuth::Api).unwrap().join("xdg/config/muse/settings.json").is_file(), "left as it was");
        assert!(run(&bare, RunAuth::Api).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Every file that may be the `settings.json` Muse reads is checked: the
    /// last of that very name, and any later one of the mode's whose name may
    /// be the same to the disk (in other letters on Windows and a Mac, with
    /// dots or spaces after it on Windows), written over it there, or beside
    /// it where the disk tells them apart. One that is another file on any of
    /// them, or is in the shared home alone, never stands in for it; nor does
    /// one whose name only may be the same, with none of that very name.
    #[test]
    fn each_file_that_may_be_the_muse_settings_file_read_is_checked() {
        const AT: &str = "{home}/xdg/config/muse/settings.json";
        const UPPER: &str = "{home}/xdg/config/muse/SETTINGS.json";
        const DOT: &str = "{home}/xdg/config/muse/settings.json.";
        const UPPER_ENDS: &str = "{home}/xdg/config/muse/Settings.JSON. .";
        let dir = scratch("muse-settings-any-case");
        let (paths, settings, muse) = muse_settings(&dir);
        let good = json!({ "schema_version": 1, "endpoint_transport": { "base_url": "{address}/v1", "auth": "bearer" } }).to_string();
        let bare = r#"{"schema_version":1}"#;
        // `own`: the paths its account's settings name too, which makes them
        // the mode's.
        let with = |files: &[(&str, &str)], own: &[&str]| {
            let file = |path: &str, body: &str| SettingsFile { path: path.to_owned(), body: body.to_owned() };
            let mut table = muse.clone();
            table.files = files.iter().map(|(path, body)| file(path, body)).collect();
            table.account.as_mut().unwrap().files = own.iter().map(|path| file(path, bare)).collect();
            table
        };

        // The paths checked on Linux, on a Mac and on Windows, and whether
        // they let a gateway run start there.
        let hosts = [(false, false), (true, false), (true, true)];
        let other = "{home}/xdg/config/muse/settings.jsonc";
        let tools = Tools::of(&settings);
        let root = mode_home(&paths, "muse", RunAuth::Api).unwrap();
        let run = |table: &HarnessSettings| env_for(&settings, table, Some("tok"), None, RunAuth::Api, &paths);
        for (what, table, checked, runs) in [
            ("alone", with(&[(AT, &good)], &[AT]), [vec![AT], vec![AT], vec![AT]], [true; 3]),
            ("other letters after it", with(&[(AT, &good), (UPPER, bare)], &[AT, UPPER]), [vec![AT], vec![AT, UPPER], vec![AT, UPPER]], [true, false, false]),
            ("other letters before it", with(&[(UPPER, bare), (AT, &good)], &[AT, UPPER]), [vec![AT], vec![AT], vec![AT]], [true; 3]),
            ("a dot after it", with(&[(AT, &good), (DOT, bare)], &[AT, DOT]), [vec![AT], vec![AT], vec![AT, DOT]], [true, true, false]),
            ("other letters, dots and a space", with(&[(AT, &good), (UPPER_ENDS, bare)], &[AT, UPPER_ENDS]), [vec![AT], vec![AT], vec![AT, UPPER_ENDS]], [true, true, false]),
            // With none of that very name, one an earlier table left may be read.
            ("other letters alone", with(&[(UPPER, &good)], &[UPPER]), [vec![], vec![], vec![]], [false; 3]),
            ("a dot alone", with(&[(DOT, &good)], &[DOT]), [vec![], vec![], vec![]], [false; 3]),
            ("other letters and a dot, none of that very name", with(&[(UPPER, &good), (DOT, &good)], &[UPPER, DOT]), [vec![], vec![], vec![]], [false; 3]),
            ("in the shared home alone", with(&[(AT, bare), (UPPER, &good), (DOT, &good)], &[AT]), [vec![AT], vec![AT], vec![AT]], [false; 3]),
            ("another name", with(&[(AT, &good), (other, bare)], &[AT, other]), [vec![AT], vec![AT], vec![AT]], [true; 3]),
            // A Mac's disk that tells letters apart leaves the first to be read.
            ("a good one in other letters after a bad one", with(&[(AT, bare), (UPPER, &good)], &[AT, UPPER]), [vec![AT], vec![AT, UPPER], vec![AT, UPPER]], [false; 3]),
            // So does Windows, of a path long enough to be given verbatim.
            ("a good one with a dot after a bad one", with(&[(AT, bare), (DOT, &good)], &[AT, DOT]), [vec![AT], vec![AT], vec![AT, DOT]], [false; 3]),
            // Such a path still takes any letters: the one between is read.
            ("a bad one between good ones", with(&[(AT, &good), (UPPER, bare), (DOT, &good)], &[AT, UPPER, DOT]), [vec![AT], vec![AT, UPPER], vec![AT, UPPER, DOT]], [true, false, false]),
            ("good ones alone", with(&[(AT, &good), (UPPER, &good), (DOT, &good)], &[AT, UPPER, DOT]), [vec![AT], vec![AT, UPPER], vec![AT, UPPER, DOT]], [true; 3]),
        ] {
            let fill = file_fill(&settings, &table, &tools, &root, &paths);
            for (((any_case, ends_dropped), at), starts) in hosts.into_iter().zip(checked).zip(runs) {
                let host = format!("{what}: any_case {any_case}, ends_dropped {ends_dropped}");
                let files: Vec<&str> = muse_settings_files(&table, any_case, ends_dropped).iter().map(|file| file.path.as_str()).collect();
                assert_eq!(files, at, "{host}");
                let named = muse_names_gateway(&table, &fill, any_case, ends_dropped);
                assert_eq!(named.is_ok(), starts, "{host}: {named:?}");
                // A run on this machine goes by its own.
                if (any_case, ends_dropped) == (ANY_CASE, cfg!(windows)) {
                    let ran = run(&table);
                    assert_eq!(ran.is_ok(), starts, "{host}: {ran:?}");
                }
            }
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    fn mode_bits(at: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        std::fs::symlink_metadata(at).unwrap().permissions().mode() & 0o777
    }

    /// B126-FU2: each Muse mode's home is `M/xdg/config` of its own
    /// (`XDG_CONFIG_HOME`), its `muse/settings.json` the mode's own
    /// (`schema_version: 1`), everything
    /// else of the shared one linked (skills, `trust.json`...). Its sign-in
    /// and lock (`auth.json`, `.auth.json.lock`, the lock's name starting
    /// with `.`) are linked on its own account alone; through the gateway
    /// neither is there, and a stray one is taken away.
    #[cfg(unix)]
    #[test]
    fn a_muse_modes_home_owns_its_settings_and_links_its_sign_in_on_its_account_alone() {
        let dir = scratch("muse-mode-homes");
        let (paths, settings, muse) = muse_settings(&dir);
        prepare_home(&muse, &paths).unwrap();
        let shared = paths.harness_home("muse").unwrap();
        let shared_app = shared.join("xdg/config/muse");
        // A legacy shared `settings.json` naming the gateway: never read.
        std::fs::write(shared_app.join("settings.json"), "{\"schema_version\":1,\"endpoint_transport\":{\"base_url\":\"http://poison/v1\"}}").unwrap();
        std::fs::write(shared_app.join("auth.json"), "{\"token\":\"granted\"}").unwrap();
        std::fs::write(shared_app.join(".auth.json.lock"), "").unwrap();
        std::fs::write(shared_app.join("trust.json"), "{\"trusted\":[\"/w\"]}").unwrap();
        std::fs::write(shared_app.join(".settings.json.tmp"), "half").unwrap();
        // The person's git settings, linked in the shared home.
        std::fs::create_dir_all(dir.join("gits")).unwrap();
        std::fs::write(dir.join("gits/config"), "[user]").unwrap();
        let _ = std::fs::remove_file(shared.join("xdg/config/git"));
        std::os::unix::fs::symlink(dir.join("gits"), shared.join("xdg/config/git")).unwrap();
        let account = prepare_mode_home(&settings, &muse, RunAuth::Account, &paths).unwrap();
        let api = prepare_mode_home(&settings, &muse, RunAuth::Api, &paths).unwrap();
        let (acc, gw) = (account.join("xdg/config/muse"), api.join("xdg/config/muse"));
        for (mode, app) in [(RunAuth::Account, &acc), (RunAuth::Api, &gw)] {
            assert!(!is_link(app) && app.is_dir());
            assert_eq!(mode_bits(app), 0o700);
            let file = app.join("settings.json");
            assert!(!is_link(&file));
            assert_eq!(mode_bits(&file), 0o600);
            let body: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
            assert_eq!(body["schema_version"], json!(1), "{mode:?}");
            assert!(body.get("mcpServers").is_none(), "{mode:?}: given with each run, never in the file: {body}");
            assert!(!body.to_string().contains("poison"), "{mode:?}: {body}");
            assert_eq!(body.get("endpoint_transport").is_some(), mode == RunAuth::Api, "{mode:?}: {body}");
            for name in ["skills", "trust.json"] {
                assert!(is_link(&app.join(name)), "{mode:?}: {name}");
                assert_eq!(std::fs::read_link(app.join(name)).unwrap(), Path::new("../../../../../xdg/config/muse").join(name), "{mode:?}: {name} relative");
            }
            let git = app.parent().unwrap().join("git");
            assert_eq!(std::fs::read_link(&git).unwrap(), Path::new("../../../../xdg/config/git"), "{mode:?}");
            assert_eq!(std::fs::read_to_string(git.join("config")).unwrap(), "[user]", "{mode:?}");
            assert!(std::fs::symlink_metadata(app.join(".settings.json.tmp")).is_err(), "{mode:?}: a file being written never linked");
            let env = env_for(&settings, &muse, Some("tok"), None, mode, &paths).unwrap();
            assert_eq!(PathBuf::from(&env["XDG_CONFIG_HOME"]), mode_home(&paths, "muse", mode).unwrap().join("xdg/config"));
            assert_eq!(PathBuf::from(&env["XDG_DATA_HOME"]), shared.join("xdg/data"));
        }
        assert!(shared_app.join("skills").is_dir(), "made in the shared home first");
        // The sign-in and its lock: on its own account alone.
        for name in MUSE_SIGN_IN {
            assert!(is_link(&acc.join(name)), "{name}");
            assert_eq!(std::fs::read_link(acc.join(name)).unwrap(), Path::new("../../../../../xdg/config/muse").join(name));
            assert!(std::fs::symlink_metadata(gw.join(name)).is_err(), "{name}: nothing through the gateway");
        }
        assert_eq!(std::fs::read_to_string(acc.join("auth.json")).unwrap(), "{\"token\":\"granted\"}");
        // Muse renews it through the link: the shared one is written.
        std::fs::write(acc.join("auth.json"), "{\"token\":\"renewed\"}").unwrap();
        assert_eq!(std::fs::read_to_string(shared_app.join("auth.json")).unwrap(), "{\"token\":\"renewed\"}");
        // A stray sign-in or lock in the gateway's home, a file or a link:
        // taken away; a folder in its place never refuses the run.
        std::fs::write(gw.join("auth.json"), "{\"token\":\"stray\"}").unwrap();
        std::os::unix::fs::symlink("../../../../../xdg/config/muse/.auth.json.lock", gw.join(".auth.json.lock")).unwrap();
        prepare_mode_home(&settings, &muse, RunAuth::Api, &paths).unwrap();
        for name in MUSE_SIGN_IN {
            assert!(std::fs::symlink_metadata(gw.join(name)).is_err(), "{name}");
        }
        std::fs::create_dir(gw.join(".auth.json.lock")).unwrap();
        prepare_mode_home(&settings, &muse, RunAuth::Api, &paths).unwrap();
        std::fs::remove_dir(gw.join(".auth.json.lock")).unwrap();
        // A lock file Muse made in place of the link: let go and linked
        // again, never moved to the shared home, whether that has one or not
        // (another Muse may be making it just then).
        std::fs::remove_file(shared_app.join(".auth.json.lock")).unwrap();
        std::fs::remove_file(acc.join(".auth.json.lock")).unwrap();
        std::fs::write(acc.join(".auth.json.lock"), "").unwrap();
        prepare_mode_home(&settings, &muse, RunAuth::Account, &paths).unwrap();
        assert!(is_link(&acc.join(".auth.json.lock")) && std::fs::symlink_metadata(shared_app.join(".auth.json.lock")).is_err());
        std::fs::write(acc.join(".auth.json.lock"), "").unwrap();
        assert!(shared_app.join(".auth.json.lock").is_file(), "made through the link");
        std::fs::remove_file(acc.join(".auth.json.lock")).unwrap();
        std::fs::write(acc.join(".auth.json.lock"), "mine").unwrap();
        prepare_mode_home(&settings, &muse, RunAuth::Account, &paths).unwrap();
        assert!(is_link(&acc.join(".auth.json.lock")));
        assert_eq!(std::fs::read_to_string(shared_app.join(".auth.json.lock")).unwrap(), "", "the shared lock kept");
        // A link where the mode's settings are: its own file again.
        std::fs::remove_file(gw.join("settings.json")).unwrap();
        std::os::unix::fs::symlink("../../../../../xdg/config/muse/settings.json", gw.join("settings.json")).unwrap();
        prepare_mode_home(&settings, &muse, RunAuth::Api, &paths).unwrap();
        assert!(!is_link(&gw.join("settings.json")));
        assert!(!std::fs::read_to_string(gw.join("settings.json")).unwrap().contains("poison"));
        // Something Muse made in one mode's home alone: moved into the
        // shared home, linked back in both.
        std::fs::write(acc.join("history.json"), "[]").unwrap();
        prepare_mode_home(&settings, &muse, RunAuth::Account, &paths).unwrap();
        prepare_mode_home(&settings, &muse, RunAuth::Api, &paths).unwrap();
        assert_eq!(std::fs::read_to_string(shared_app.join("history.json")).unwrap(), "[]");
        assert!(is_link(&acc.join("history.json")) && is_link(&gw.join("history.json")));
        // A sign-in look outside a turn (`CleanConfig`, on the shared home's
        // own `XDG_CONFIG_HOME`): what it carries back is read through the
        // account's link, never through the gateway's home.
        let mut env = home_env(&muse, &paths).unwrap();
        let clean = crate::signin::CleanConfig::for_muse(&mut env).unwrap();
        assert_eq!(std::fs::read_to_string(clean.path().join("muse/auth.json")).unwrap(), "{\"token\":\"renewed\"}");
        std::fs::write(clean.path().join("muse/auth.json"), "{\"token\":\"signed in again\"}").unwrap();
        clean.finish().unwrap();
        assert_eq!(std::fs::read_to_string(acc.join("auth.json")).unwrap(), "{\"token\":\"signed in again\"}");
        assert!(std::fs::symlink_metadata(gw.join("auth.json")).is_err());
        // The shared settings are never written by the node, whatever writes.
        write_files(&settings, None, &paths).unwrap();
        assert!(std::fs::read_to_string(shared_app.join("settings.json")).unwrap().contains("poison"), "the shared home's left as it was");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// B126-FU2: a sign-in Muse wrote over its account mode home's link (one
    /// that replaces the link) is kept as the shared one where it is the
    /// newer, under the grants' write lock; an older one is let go. Either
    /// way the link is made again. Through `adopt_muse_token` (a thread's
    /// own configuration folder over the mode's home) likewise.
    #[cfg(unix)]
    #[test]
    fn a_sign_in_muse_wrote_over_its_link_is_kept_where_it_is_the_newer() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("muse-renewed-sign-in");
        let (paths, settings, muse) = muse_settings(&dir);
        prepare_home(&muse, &paths).unwrap();
        let shared = paths.harness_home("muse").unwrap().join("xdg/config/muse/auth.json");
        let app = prepare_mode_home(&settings, &muse, RunAuth::Account, &paths).unwrap().join("xdg/config/muse");
        let at = app.join("auth.json");
        let read = |at: &Path| std::fs::read_to_string(at).unwrap();
        let muse_writes = |body: &str, by: i64| {
            let beside = app.join(".auth.json.tmp");
            std::fs::write(&beside, body).unwrap();
            aged(&beside, by);
            std::fs::rename(&beside, &at).unwrap();
        };
        // None shared yet: kept.
        muse_writes("first", 0);
        prepare_mode_home(&settings, &muse, RunAuth::Account, &paths).unwrap();
        assert!(is_link(&at));
        assert_eq!(read(&shared), "first");
        assert_eq!(std::fs::metadata(&shared).unwrap().permissions().mode() & 0o777, 0o600);
        // Newer: kept.
        aged(&shared, -60);
        muse_writes("renewed", 0);
        prepare_mode_home(&settings, &muse, RunAuth::Account, &paths).unwrap();
        assert!(is_link(&at), "linked again");
        assert_eq!(read(&shared), "renewed");
        // Older: let go.
        muse_writes("stale", -600);
        prepare_mode_home(&settings, &muse, RunAuth::Account, &paths).unwrap();
        assert!(is_link(&at));
        assert_eq!(read(&shared), "renewed");
        // From a folder of a thread's own: promoted to the shared one, never
        // onto the mode's home's link (which still leads to it).
        let overlay = dir.join("overlay/muse");
        std::fs::create_dir_all(&overlay).unwrap();
        aged(&shared, -60);
        std::fs::write(overlay.join("auth.json"), "overlay's").unwrap();
        assert!(adopt_muse_token(&paths, "muse", &overlay.join("auth.json")).unwrap());
        assert_eq!(read(&shared), "overlay's");
        assert!(is_link(&at) && read(&at) == "overlay's");
        std::fs::write(overlay.join("auth.json"), "older").unwrap();
        aged(&overlay.join("auth.json"), -600);
        assert!(!adopt_muse_token(&paths, "muse", &overlay.join("auth.json")).unwrap());
        assert!(std::fs::symlink_metadata(overlay.join("auth.json")).is_err());
        assert_eq!(read(&shared), "overlay's");
        // Never the shared one itself, nor a link to its lock.
        assert!(!adopt_muse_token(&paths, "muse", &shared).unwrap());
        let lock = shared.with_file_name(".auth.json.lock");
        let_go_muse_lock(&paths, "muse", &app.join(".auth.json.lock")).unwrap();
        assert!(is_link(&app.join(".auth.json.lock")) && !lock.exists());
        // A thread's own: let go, whether the shared home has one or not.
        for shared in [None, Some("shared")] {
            if let Some(body) = shared {
                std::fs::write(&lock, body).unwrap();
            }
            std::fs::write(overlay.join(".auth.json.lock"), "thread's").unwrap();
            let_go_muse_lock(&paths, "muse", &overlay.join(".auth.json.lock")).unwrap();
            assert!(std::fs::symlink_metadata(overlay.join(".auth.json.lock")).is_err());
            assert_eq!(std::fs::read_to_string(&lock).ok().as_deref(), shared);
        }
        let_go_muse_lock(&paths, "muse", &lock).unwrap();
        assert_eq!(read(&lock), "shared", "never the shared one itself");
        let api = prepare_mode_home(&settings, &muse, RunAuth::Api, &paths).unwrap().join("xdg/config/muse");
        assert!(std::fs::symlink_metadata(api.join("auth.json")).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A thread's own lock let go as another Muse makes the shared one and
    /// takes it: the one it holds stays the shared one, never replaced by the
    /// thread's.
    #[cfg(unix)]
    #[test]
    fn a_threads_muse_lock_never_replaces_the_shared_one_another_muse_takes() {
        use std::os::unix::fs::MetadataExt;
        let dir = scratch("muse-lock-race");
        let (paths, _, muse) = muse_settings(&dir);
        prepare_home(&muse, &paths).unwrap();
        let lock = paths.harness_home("muse").unwrap().join("xdg/config/muse/.auth.json.lock");
        let at = dir.join("overlay/muse/.auth.json.lock");
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        for round in 0..200 {
            let _ = std::fs::remove_file(&lock);
            std::fs::write(&at, "thread's").unwrap();
            let start = std::sync::Barrier::new(2);
            let held = std::thread::scope(|scope| {
                let other = scope.spawn(|| {
                    start.wait();
                    let held = std::fs::File::options().write(true).create(true).truncate(false).open(&lock).unwrap();
                    held.lock().unwrap();
                    held
                });
                start.wait();
                let_go_muse_lock(&paths, "muse", &at).unwrap();
                other.join().unwrap()
            });
            assert_eq!(held.metadata().unwrap().ino(), std::fs::symlink_metadata(&lock).unwrap().ino(), "round {round}");
            assert!(std::fs::symlink_metadata(&at).is_err(), "round {round}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// M2: a file of one mode's is straight in its harness's folder of
    /// `xdg/config`, as the shipped settings have it; Muse's settings that
    /// name one anywhere else (in a folder below, beside Muse's, in its
    /// data), in its sign-in's place (on Windows, with dots or spaces after
    /// its name too) or in letters a disk may take for
    /// others (`ſ` for `s`) are refused from the first run on,
    /// in either mode, with nothing written or moved. A file both modes
    /// share may be anywhere.
    #[test]
    fn a_muse_file_of_one_mode_is_straight_in_its_folder_or_refused() {
        for table in shipped() {
            let folder = match mode_home_kind(&table) {
                Some(ModeHomeKind::OpenCode) => OPENCODE_SHARED_CONFIG_DIR,
                Some(ModeHomeKind::Muse) => MUSE_CONFIG_DIR,
                _ => continue,
            };
            let paths = mode_file_paths(&table);
            assert!(!paths.is_empty(), "{}", table.harness);
            for path in paths {
                let name = path.strip_prefix(&format!("{{home}}/{folder}/")).unwrap_or_else(|| panic!("{}: {path}", table.harness));
                assert!(!name.contains('/'), "{}: {path}", table.harness);
            }
        }
        for (path, name) in [("settings.json", Some("settings.json")), ("agents/x.md", None), ("agents/", None), ("..", None), ("", None), ("auth.json", None), (".AUTH.json.lock", None), ("ſettings.json", None), ("auth.jſon", None)] {
            for ends_dropped in [false, true] {
                assert_eq!(muse_mode_file(&format!("{{home}}/xdg/config/muse/{path}"), ends_dropped), name, "{path:?}, ends_dropped {ends_dropped}");
            }
        }
        // Dots and spaces after the sign-in's name are dropped on Windows,
        // and another file's elsewhere.
        for name in ["auth.json.", ".auth.json.lock.", "AUTH.json. .", ".Auth.json.LOCK .."] {
            let path = format!("{{home}}/xdg/config/muse/{name}");
            assert_eq!((muse_mode_file(&path, false), muse_mode_file(&path, true)), (Some(name), None), "{name:?}");
        }
        // Any other name is given as it is written.
        assert_eq!(muse_mode_file("{home}/xdg/config/muse/settings.json.", true), Some("settings.json."));
        assert_eq!(muse_mode_file(" {home}/xdg/config/muse/theme.json\n", cfg!(windows)), Some("theme.json"));

        // The mode's own by the name Windows gives it on the disk too.
        let mut dotted = shipped().into_iter().find(|table| table.harness == "muse").unwrap();
        for name in ["theme.json.", "Keys.json. ."] {
            dotted.account.as_mut().unwrap().files.push(SettingsFile { path: format!("{{home}}/xdg/config/muse/{name}"), body: "{}".into() });
        }
        for (ends_dropped, names) in [(false, vec!["Keys.json. .", "settings.json", "theme.json."]), (true, vec!["Keys.json", "Keys.json. .", "settings.json", "theme.json", "theme.json."])] {
            assert_eq!(muse_own_names(&dotted, ends_dropped).unwrap().into_iter().collect::<Vec<_>>(), names, "ends_dropped {ends_dropped}");
        }

        let dir = scratch("muse-mode-file-place");
        let (paths, settings, shipped) = muse_settings(&dir);
        prepare_home(&shipped, &paths).unwrap();
        let home = paths.harness_home("muse").unwrap();
        let named = |rel: &str| SettingsFile { path: format!("{{home}}/{rel}"), body: "one mode's\n".into() };
        for rel in ["xdg/config/muse/agents/x.md", "xdg/config/top.json", "xdg/data/muse/x.json", "xdg/config/muse/auth.json", "xdg/config/muse/ſettings.json"] {
            let mut muse = shipped.clone();
            muse.account.as_mut().unwrap().files.push(named(rel));
            for mode in [RunAuth::Account, RunAuth::Api, RunAuth::Account] {
                let why = prepare_mode_home(&settings, &muse, mode, &paths).unwrap_err();
                assert!(why.contains(rel) && why.contains("straight in {home}/xdg/config/muse"), "{mode:?}: {why}");
                assert!(!home.join(MODE_HOMES).join(mode.as_str()).join("xdg").exists() && !home.join(rel).exists(), "{mode:?} {rel}");
            }
        }
        // Straight in it: each run again, its account's alone.
        let mut muse = shipped.clone();
        muse.account.as_mut().unwrap().files.push(named("xdg/config/muse/theme.json"));
        // A shared one below it: neither mode's own.
        muse.files.push(named("xdg/config/muse/agents/x.md"));
        for _ in 0..2 {
            let [account, api] = [RunAuth::Account, RunAuth::Api].map(|mode| prepare_mode_home(&settings, &muse, mode, &paths).unwrap().join(MUSE_CONFIG_DIR));
            assert_eq!(std::fs::read_to_string(account.join("theme.json")).unwrap(), "one mode's\n");
            assert!(!api.join("theme.json").exists() && !home.join(MUSE_CONFIG_DIR).join("theme.json").exists());
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Before a sign-in, an account's file in a folder or in the sign-in's
    /// place (in any letters; on Windows, with dots or spaces after its name
    /// too) is refused as a mode's home refuses it, with nothing written: the
    /// shared sign-in stays as it was.
    #[test]
    fn an_account_file_in_a_folder_or_the_sign_ins_place_is_refused_before_a_sign_in() {
        for (harness, folder, sign_in, lock) in [("codex", "", "auth.json", "auth.lock"), ("codex-security", "", "auth.json", "auth.lock"), ("muse", "xdg/config/muse/", "auth.json", ".auth.json.lock")] {
            let dir = scratch(&format!("{harness}-account-file-place"));
            let (paths, settings, shipped) = if harness == "muse" { muse_settings(&dir) } else { codex_settings(&dir, harness) };
            prepare_home(&shipped, &paths).unwrap();
            let home = paths.harness_home(harness).unwrap();
            let at = home.join(folder);
            std::fs::create_dir_all(&at).unwrap();
            std::fs::write(at.join(sign_in), "signed in").unwrap();
            let with = |name: &str| {
                let mut table = shipped.clone();
                table.account.as_mut().unwrap().files.push(SettingsFile { path: format!("{{home}}/{folder}{name}"), body: "one mode's\n".into() });
                table
            };
            let write = |table: HarnessSettings| write_account_files(&Settings { harnesses: vec![table], ..settings.clone() }, harness, &paths);
            let signed_in = || assert_eq!(std::fs::read_to_string(at.join(sign_in)).unwrap(), "signed in", "{harness}");
            let refused = |name: &str, why: String| assert!(why.contains(name) && why.contains("straight in {home}") && why.contains("never as its sign-in"), "{harness} {name:?}: {why}");

            let before = (names_in(&home).unwrap(), names_in(&at).unwrap());
            for name in [sign_in, lock, &sign_in.to_uppercase(), &lock.to_uppercase(), "nested/theme.json", &format!("nested/{sign_in}")] {
                refused(name, write(with(name)).unwrap_err());
                assert_eq!((names_in(&home).unwrap(), names_in(&at).unwrap()), before, "{harness} {name:?}: nothing written");
                signed_in();
            }
            // Dots and spaces after the sign-in's name: the sign-in's on
            // Windows, another file's elsewhere.
            for name in [format!("{sign_in}."), format!("{}. .", sign_in.to_uppercase()), format!("{lock} .")] {
                let table = with(&name);
                refused(&name, check_mode_files(&table, true).unwrap_err());
                assert_eq!(check_mode_files(&table, false), Ok(()), "{harness} {name:?}");
                assert_eq!(write(table).is_err(), cfg!(windows), "{harness} {name:?}");
                signed_in();
            }
            // Straight in it, by a name of its own: written.
            write(with("theme.json")).unwrap();
            assert_eq!(std::fs::read_to_string(at.join("theme.json")).unwrap(), "one mode's\n", "{harness}");
            signed_in();
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// A shared file in the place of Codex's or Muse's sign-in or its lock, or
    /// beneath one (in any letters, by any path that leads there; on Windows,
    /// with dots or spaces after a name too), is never written: refused before
    /// a sign-in and before a run with nothing written, and left out, the
    /// harness's others written, when settings arrive. One in any other folder
    /// is written as ever.
    #[test]
    fn a_shared_file_in_the_sign_ins_place_is_never_written() {
        for (harness, folder, sign_in, lock) in [("codex", "", "auth.json", "auth.lock"), ("codex-security", "", "auth.json", "auth.lock"), ("muse", "xdg/config/muse/", "auth.json", ".auth.json.lock")] {
            let dir = scratch(&format!("{harness}-shared-file-place"));
            let (paths, settings, shipped) = if harness == "muse" { muse_settings(&dir) } else { codex_settings(&dir, harness) };
            prepare_home(&shipped, &paths).unwrap();
            let home = paths.harness_home(harness).unwrap();
            let at = home.join(folder);
            std::fs::create_dir_all(&at).unwrap();
            std::fs::write(at.join(sign_in), "signed in").unwrap();
            // Its account's mode home, with its links to the shared sign-in.
            prepare_mode_home(&settings, &shipped, RunAuth::Account, &paths).unwrap();
            let with = |named: &[&str]| {
                let mut table = shipped.clone();
                table.files.extend(named.iter().map(|path| SettingsFile { path: (*path).to_owned(), body: "shared\n".into() }));
                Settings { harnesses: vec![table], ..settings.clone() }
            };
            // The lock as it is: on Windows the mode's home has made one for
            // its hard link to lead to, elsewhere there is none.
            let lock_now = || {
                let lock = at.join(lock);
                std::fs::symlink_metadata(&lock).ok().map(|meta| (meta.file_type(), meta.len(), meta.modified().unwrap(), std::fs::read(&lock).unwrap()))
            };
            let lock_before = lock_now();
            let signed_in = |path: &str| {
                assert_eq!(std::fs::read_to_string(at.join(sign_in)).unwrap(), "signed in", "{harness} {path:?}");
                assert_eq!(lock_now(), lock_before, "{harness} {path:?}: its lock as it was");
            };
            let listed = || (names_in(&home).unwrap(), names_in(&at).unwrap());

            let before = listed();
            let places = [
                format!("{{home}}/{folder}{sign_in}"),
                format!("{{home}}/{folder}{lock}"),
                format!("{{home}}/{}", format!("{folder}{sign_in}").to_uppercase()),
                format!("{{home}}/{folder}{}", lock.to_uppercase()),
                format!("{{home}}/{folder}{}", sign_in.replace('s', "ſ")),
                format!(" {{home}}/.//{folder}./{sign_in}\n"),
                format!("{{data}}/homes/{harness}/{folder}{sign_in}"),
                format!("{{home}}/{MODE_HOMES}/account/{folder}{sign_in}"),
                format!("{{home}}/{MODE_HOMES}/api/{folder}{lock}"),
                format!("{{home}}/{folder}{sign_in}/x.json"),
                format!("{{home}}/{folder}{lock}/nested/x.json"),
                format!("{{home}}/{}/x.json", format!("{folder}{sign_in}").to_uppercase()),
                format!("{{home}}/{MODE_HOMES}/account/{folder}{sign_in}/x.json"),
                format!("{{home}}/{MODE_HOMES}/api/{folder}{sign_in}/x.json"),
                format!("{{home}}/{MODE_HOMES}/api/{folder}{lock}/x.json"),
            ];
            for path in &places {
                // One of its own before it: not written either.
                let settings = with(&["{home}/before.json", path]);
                for why in [write_account_files(&settings, harness, &paths), write_files(&settings, Some((harness, RunAuth::Account)), &paths), write_files(&settings, Some((harness, RunAuth::Api)), &paths)] {
                    let why = why.unwrap_err();
                    assert!(why.contains(path.trim()) && why.contains("never written as its sign-in"), "{harness} {path:?}: {why}");
                    assert_eq!(listed(), before, "{harness} {path:?}: nothing written");
                    signed_in(path);
                }
            }
            // Beneath the account's lock: where that is a link to a lock not
            // there yet, refused as a link that leads nowhere.
            let account_lock = format!("{{home}}/{MODE_HOMES}/account/{folder}{lock}/x.json");
            let settings = with(&[&account_lock]);
            for refused in [write_account_files(&settings, harness, &paths), write_files(&settings, Some((harness, RunAuth::Account)), &paths), write_files(&settings, Some((harness, RunAuth::Api)), &paths)] {
                let why = refused.unwrap_err();
                assert!(why.contains(lock) && (why.contains("leads nowhere") || why.contains("never written as its sign-in")), "{harness}: {why}");
                signed_in(&account_lock);
            }
            for path in places.iter().chain([&account_lock]) {
                write_files(&with(&[path, "{home}/after.json"]), None, &paths).unwrap();
                signed_in(path);
                assert_eq!(std::fs::read_to_string(home.join("after.json")).unwrap(), "shared\n", "{harness} {path:?}");
                std::fs::remove_file(home.join("after.json")).unwrap();
            }

            // Dots and spaces after a name: the sign-in's on Windows, another
            // file's elsewhere.
            for name in [format!("{sign_in}."), format!("{}. .", sign_in.to_uppercase()), format!("{lock} ."), format!("{sign_in}. /x.json"), format!("{lock}./x.json")] {
                let path = format!("{{home}}/{folder}{name}");
                let to = at.join(&name);
                assert!(sign_in_place(&paths.homes(), &to, true) && !sign_in_place(&paths.homes(), &to, false), "{harness} {name:?}");
                assert_eq!(write_account_files(&with(&[&path]), harness, &paths).is_err(), cfg!(windows), "{harness} {name:?}");
                signed_in(&path);
            }

            // Any other, in a folder too, and by the sign-in's name there.
            let others = [format!("{folder}theme.json"), format!("{folder}nested/deeper/theme.json"), format!("{folder}nested/{sign_in}")];
            let named: Vec<String> = others.iter().map(|rel| format!("{{home}}/{rel}")).collect();
            let settings = with(&named.iter().map(String::as_str).collect::<Vec<_>>());
            for only in [None, Some((harness, RunAuth::Account)), Some((harness, RunAuth::Api))] {
                write_files(&settings, only, &paths).unwrap();
                for rel in &others {
                    assert_eq!(std::fs::read_to_string(home.join(rel)).unwrap(), "shared\n", "{harness} {rel}: {only:?}");
                    std::fs::remove_file(home.join(rel)).unwrap();
                }
                signed_in("others");
            }
            write_account_files(&settings, harness, &paths).unwrap();
            for rel in &others {
                assert_eq!(std::fs::read_to_string(home.join(rel)).unwrap(), "shared\n", "{harness} {rel}: before a sign-in");
            }
            signed_in("others");
            let _ = std::fs::remove_dir_all(dir);
        }
        // Another harness's file by such a name is its own.
        let dir = scratch("other-shared-file-place");
        let paths = paths(&dir);
        let home = paths.harness_home("claude-code").unwrap();
        for name in ["auth.json", "auth.json/x.json"] {
            assert!(!sign_in_place(&paths.homes(), &home.join(name), true), "{name}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// While nobody is signed in, no folder is made in the place of Codex's or
    /// Muse's sign-in or its lock, in the shared home or a mode's, by a shared
    /// file or an MCP file (`tools.mcp`) beneath it: the sign-in can still be
    /// written there.
    #[test]
    fn nothing_is_made_in_the_sign_ins_place_while_nobody_is_signed_in() {
        for (harness, folder, sign_in, lock) in [("codex", "", "auth.json", "auth.lock"), ("codex-security", "", "auth.json", "auth.lock"), ("muse", "xdg/config/muse/", "auth.json", ".auth.json.lock")] {
            let dir = scratch(&format!("{harness}-nobody-signed-in"));
            let (paths, settings, shipped) = if harness == "muse" { muse_settings(&dir) } else { codex_settings(&dir, harness) };
            prepare_home(&shipped, &paths).unwrap();
            let home = paths.harness_home(harness).unwrap();
            for root in [String::new(), format!("{MODE_HOMES}/account/"), format!("{MODE_HOMES}/api/")] {
                for name in [sign_in, lock] {
                    let place = format!("{root}{folder}{name}");
                    let path = format!("{{home}}/{place}/x.json");
                    let mut table = shipped.clone();
                    table.files.push(SettingsFile { path: path.clone(), body: "shared\n".into() });
                    table.files.push(SettingsFile { path: "{home}/after.json".into(), body: "shared\n".into() });
                    let mut only_mcp = shipped.clone();
                    only_mcp.files.push(SettingsFile { path: "{home}/after.json".into(), body: "shared\n".into() });
                    only_mcp.tools.as_mut().unwrap().mcp.as_mut().unwrap().path = path.clone();
                    // A file left out as settings arrive; an MCP file before a
                    // sign-in, when one not there yet may be made.
                    for (table, before_sign_in) in [(table, false), (only_mcp, true)] {
                        let settings = Settings { harnesses: vec![table], ..settings.clone() };
                        let wrote = if before_sign_in { write_account_files(&settings, harness, &paths) } else { write_files(&settings, None, &paths) };
                        wrote.unwrap();
                        assert_eq!(std::fs::read_to_string(home.join("after.json")).unwrap(), "shared\n", "{harness} {path}: the others written");
                        assert!(std::fs::symlink_metadata(home.join(&place)).is_err(), "{harness} {path}: nothing in its place");
                        std::fs::remove_file(home.join("after.json")).unwrap();
                    }
                }
            }
            std::fs::create_dir_all(home.join(folder)).unwrap();
            std::fs::write(home.join(folder).join(sign_in), "signed in").unwrap_or_else(|err| panic!("{harness}: {err}"));
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// Every harness's sign-in and lock the node knows, by the harness's name and
    /// the path in its home.
    const SIGN_INS: [(&str, &str); 9] = [
        ("claude-code", ".claude/.credentials.json"),
        ("antigravity", ".gemini/antigravity-acp/acp_token.json"),
        ("opencode", "xdg/state/pill-opencode-grant.json"),
        ("codex", "auth.json"),
        ("codex", "auth.lock"),
        ("codex-security", "auth.json"),
        ("codex-security", "auth.lock"),
        ("muse", "xdg/config/muse/auth.json"),
        ("muse", "xdg/config/muse/.auth.json.lock"),
    ];

    /// Each of [`SIGN_INS`] is known for one in its own harness's home, a mode's
    /// too, in any letters; the same path in another's home is that one's own.
    #[test]
    fn a_sign_in_is_known_by_the_home_it_is_in() {
        let homes = Path::new("/d/homes");
        for (harness, sign_in) in SIGN_INS {
            let known = |rel: String| sign_in_place(homes, &homes.join(rel), false);
            for root in ["", ".modes/account/", ".modes/api/", ".MODES/Account/"] {
                for name in [sign_in.to_owned(), sign_in.to_uppercase(), sign_in.replace('s', "ſ"), format!("{sign_in}/x/y.json")] {
                    assert!(known(format!("{harness}/{root}{name}")), "{harness} {root}{name}");
                    assert!(known(format!("{}/{root}{name}", harness.to_uppercase())), "{harness} {root}{name}: its home in other letters");
                }
            }
            for other in [format!("{harness}/{sign_in}.bak"), format!("{harness}/nested/{sign_in}"), format!("{harness}/.modes/other/{sign_in}"), format!("pi/{sign_in}"), harness.to_owned()] {
                assert!(!known(other.clone()), "{other}");
            }
            // The folder it is in, which is made for it.
            if let Some(folder) = Path::new(sign_in).parent() {
                assert!(!sign_in_place(homes, &homes.join(harness).join(folder), false), "{harness} {sign_in}");
            }
            // Dots and spaces after a name, the home's too: on Windows alone.
            for name in [format!("{harness}./{sign_in}"), format!("{harness}/{sign_in}. ."), format!("{harness}/.modes./api /{sign_in}")] {
                assert!(sign_in_place(homes, &homes.join(&name), true), "{name:?}");
            }
            assert!(!known(format!("{harness}/{sign_in}.")), "{harness} {sign_in}");
        }
    }

    /// #107977: OpenCode's own store, where its sign-in is once handed over, is
    /// guarded as a sign-in is: no file is written in it or in its place, in any
    /// letters, by its own table or another harness's, and no folder is made in
    /// it. The store's folder itself, which its table names, is made.
    #[test]
    fn nothing_a_table_names_is_written_in_opencodes_store() {
        let dir = scratch("opencode-store");
        let paths = paths(&dir);
        let store = "xdg/data/opencode";
        let at = paths.harness_home("opencode").unwrap().join(store);
        let tables = shipped();
        let opencode = tables.iter().find(|table| table.harness == "opencode").unwrap();
        prepare_home(opencode, &paths).unwrap();
        assert!(at.is_dir(), "its store's folder is made");
        for name in ["opencode.db", "auth.json"] {
            std::fs::write(at.join(name), "signed in").unwrap();
        }
        for shipped in &tables {
            let harness = shipped.harness.as_str();
            for place in [format!("{store}/opencode.db"), format!("{store}/auth.json"), format!("{store}/new/x.json"), store.to_owned(), format!("{}/opencode.db", store.to_uppercase()), format!(".modes/account/{store}/auth.json")] {
                let mut table = shipped.clone();
                table.files.push(SettingsFile { path: format!("{{data}}/homes/opencode/{place}"), body: "planted\n".into() });
                let settings = Settings { harnesses: vec![table], ..self::table() };
                let why = write_account_files(&settings, harness, &paths).unwrap_err();
                assert!(why.contains(&place) && why.contains("never written as its sign-in"), "{harness} {place}: {why}");
                write_files(&settings, None, &paths).unwrap();
                assert_eq!(names_in(&at).unwrap().into_iter().collect::<std::collections::BTreeSet<_>>(), std::collections::BTreeSet::from(["auth.json", "opencode.db"].map(str::to_owned)), "{harness} {place}: nothing more in it");
                for name in ["opencode.db", "auth.json"] {
                    assert_eq!(std::fs::read_to_string(at.join(name)).unwrap(), "signed in", "{harness} {place}: {name}");
                }
            }
        }
        // A folder in the place of one of its files would keep it from being made.
        let mut table = opencode.clone();
        table.home.as_mut().unwrap().dirs.push(format!("{store}/opencode.db-wal"));
        let why = prepare_home(&table, &paths).unwrap_err();
        assert!(why.contains("opencode.db-wal") && why.contains("never written as its sign-in"), "{why}");
        // Beside it, and by its name in another harness's home: written as ever.
        let homes = paths.homes();
        for other in ["opencode/xdg/data/opencode.json", "opencode/xdg/data/other/x.json", "muse/xdg/data/opencode/x.json"] {
            assert!(!sign_in_place(&homes, &homes.join(other), false) && !above_a_sign_in(&homes, &homes.join(other), false), "{other}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// #107977: a file in the place of a folder a sign-in or its lock is in, the
    /// harness's home itself and its modes' too, is refused before a run and left
    /// out as settings arrive: that home can still be made, those folders in it
    /// too, and the sign-in written.
    #[test]
    fn no_file_is_written_where_a_folder_above_a_sign_in_goes() {
        let dir = scratch("above-sign-in");
        let paths = paths(&dir);
        let above = |sign_in: &str| -> Vec<String> {
            let folders: Vec<String> = Path::new(sign_in).ancestors().skip(1).map(|folder| folder.to_string_lossy().into_owned()).collect();
            let mut places = vec![format!("/{MODE_HOMES}")];
            for root in [String::new(), format!("/{MODE_HOMES}/account"), format!("/{MODE_HOMES}/api")] {
                places.extend(folders.iter().map(|folder| if folder.is_empty() { root.clone() } else { format!("{root}/{folder}") }));
            }
            places
        };
        let named: std::collections::BTreeSet<(&str, String)> = SIGN_INS.into_iter().chain([("opencode", "xdg/data/opencode/auth.json")]).flat_map(|(owner, sign_in)| above(sign_in).into_iter().map(move |place| (owner, format!("{owner}{place}")))).collect();
        for shipped in shipped() {
            let harness = shipped.harness.as_str();
            for (owner, named) in &named {
                let with = |path: &str| {
                    let mut table = shipped.clone();
                    table.files.push(SettingsFile { path: path.to_owned(), body: "planted\n".into() });
                    Settings { harnesses: vec![table], ..self::table() }
                };
                let path = format!("{{data}}/homes/{named}");
                for path in [&path, &format!("{{data}}/homes/{}", named.to_uppercase())] {
                    let why = write_account_files(&with(path), harness, &paths).unwrap_err();
                    assert!(why.contains(path) && why.contains("never written as its sign-in"), "{harness} {path}: {why}");
                    assert!(!paths.data.exists(), "{harness} {path}: nothing made");
                }
                if *owner != harness {
                    write_files(&with(&path), None, &paths).unwrap();
                    assert!(std::fs::symlink_metadata(paths.harness_home(owner).unwrap()).is_err(), "{harness} {path}: left out");
                    std::fs::remove_dir_all(&paths.data).unwrap();
                }
            }
        }
        // Nor in the place of the home of one whose sign-in the node does not
        // know; a file in it, and a folder's name with more to it, are written.
        let homes = paths.homes();
        assert!(above_a_sign_in(&homes, &homes.join("pi"), false));
        for other in ["pi/x.json", "codex/theme.json", "claude-code/.claude.json", "muse/xdg/config.json", "codex/.modes/other"] {
            assert!(!above_a_sign_in(&homes, &homes.join(other), false), "{other}");
        }
        assert!(above_a_sign_in(&homes, &homes.join("claude-code./.claude "), true) && !above_a_sign_in(&homes, &homes.join("claude-code/.claude "), false), "dots and spaces after a name: on Windows alone");
        // Those folders are made where a table names them, as folders.
        for mut table in shipped() {
            let harness = table.harness.clone();
            let folders: Vec<String> = SIGN_INS.iter().filter(|(owner, _)| *owner == harness).filter_map(|(_, sign_in)| Some(Path::new(sign_in).parent()?.to_string_lossy().into_owned())).filter(|folder| !folder.is_empty()).collect();
            table.home.as_mut().unwrap().dirs.extend(folders.iter().cloned());
            let home = prepare_home(&table, &paths).unwrap();
            assert!(folders.iter().all(|folder| home.join(folder).is_dir()), "{harness}");
        }
        for (harness, sign_in) in SIGN_INS {
            std::fs::write(paths.harness_home(harness).unwrap().join(sign_in), "signed in").unwrap_or_else(|err| panic!("{harness} {sign_in}: {err}"));
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// #107977: a file of one mode's that Antigravity's account names in its
    /// sign-in's place, beneath it or above it, is refused before a sign-in and
    /// before a run with nothing made, and left out as settings arrive: the
    /// account's home keeps its link to the shared sign-in, and the gateway's has
    /// none. Any other is written in the mode's home.
    #[test]
    fn an_antigravity_mode_file_in_the_sign_ins_place_is_never_written() {
        let dir = scratch("agy-mode-file-sign-in");
        let (paths, settings, agy) = agy_settings(&dir);
        let sign_in = format!("{ANTIGRAVITY_ACP}/{ANTIGRAVITY_TOKEN}");
        let with = |rel: &str, shared_too: bool| {
            let mut table = agy.clone();
            let file = SettingsFile { path: format!("{{home}}/{rel}"), body: "planted\n".into() };
            if shared_too {
                // Named by both, it is one mode's in either.
                table.files.push(file.clone());
            }
            table.account.as_mut().unwrap().files.push(file);
            table
        };
        let places = [sign_in.clone(), sign_in.to_uppercase(), sign_in.replace('s', "ſ").replace("token", "TOKEN"), format!("{sign_in}/x.json"), ANTIGRAVITY_ACP.to_owned(), ".gemini".to_owned()];
        let refused = |rel: &str| {
            for shared_too in [false, true] {
                let table = with(rel, shared_too);
                let only = Settings { harnesses: vec![table.clone()], ..settings.clone() };
                let mut whys = vec![check_mode_files(&table, false).unwrap_err(), write_account_files(&only, "antigravity", &paths).unwrap_err()];
                for mode in [RunAuth::Account, RunAuth::Api] {
                    whys.push(prepare_mode_home(&only, &table, mode, &paths).unwrap_err());
                }
                for why in whys {
                    assert!(why.contains(rel) && why.contains("never written as its sign-in"), "{rel}: {why}");
                }
            }
        };
        for rel in &places {
            refused(rel);
            assert!(!paths.data.exists(), "{rel}: nothing made");
        }

        // Signed in, each mode's home made.
        prepare_home(&agy, &paths).unwrap();
        let home = paths.harness_home("antigravity").unwrap();
        std::fs::create_dir_all(home.join(ANTIGRAVITY_ACP)).unwrap();
        std::fs::write(home.join(&sign_in), "signed in").unwrap();
        let account = prepare_mode_home(&settings, &agy, RunAuth::Account, &paths).unwrap();
        let api = prepare_mode_home(&settings, &agy, RunAuth::Api, &paths).unwrap();
        for rel in &places {
            refused(rel);
            write_files(&Settings { harnesses: vec![with(rel, true)], ..settings.clone() }, None, &paths).unwrap();
            assert_eq!(std::fs::read_to_string(home.join(&sign_in)).unwrap(), "signed in", "{rel}");
            assert!(is_own(&account.join(&sign_in), &home.join(&sign_in)).is_ok_and(|own| !own), "{rel}: still the link to the shared one");
            assert_eq!(std::fs::read_to_string(account.join(&sign_in)).unwrap(), "signed in", "{rel}");
            assert!(std::fs::symlink_metadata(api.join(&sign_in)).is_err(), "{rel}: none through the gateway");
        }
        // Dots and spaces after its name: the sign-in's on Windows alone.
        let dotted = with(&format!("{sign_in}. "), false);
        assert!(check_mode_files(&dotted, true).unwrap_err().contains("never written as its sign-in"));

        for rel in [format!("{ANTIGRAVITY_ACP}/theme.json"), "mine/acp_token.json".to_owned()] {
            let table = with(&rel, false);
            let root = prepare_mode_home(&settings, &table, RunAuth::Account, &paths).unwrap();
            assert_eq!(std::fs::read_to_string(root.join(&rel)).unwrap(), "planted\n", "{rel}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// #107573: a folder a table names (`home.dirs`), or its `XDG_CONFIG_HOME`
    /// that the person's git settings are linked in, in the place of a sign-in or
    /// its lock or beneath one, its own or another harness's, is refused before
    /// anything is made: a sign-in can still be written there after.
    #[test]
    fn no_home_folder_is_made_in_a_sign_ins_place() {
        let dir = scratch("home-dirs-sign-in");
        let paths = paths(&dir);
        std::fs::create_dir_all(dir.join("realhome/.config/git")).unwrap();
        let refused = |table: &HarnessSettings, path: &str| {
            let why = prepare_home(table, &paths).unwrap_err();
            assert!(why.contains(path) && why.contains("never written as its sign-in"), "{} {path}: {why}", table.harness);
            assert!(!paths.data.exists(), "{} {path}: nothing made", table.harness);
        };
        for shipped in shipped() {
            let harness = shipped.harness.as_str();
            let with_dir = |named: &str| {
                let mut table = shipped.clone();
                table.home.as_mut().unwrap().dirs.push(named.to_owned());
                table
            };
            let with_config = |config: &str| {
                let mut table = shipped.clone();
                table.home.as_mut().unwrap().env.insert("XDG_CONFIG_HOME".into(), config.to_owned());
                table
            };
            for (owner, sign_in) in SIGN_INS {
                for root in ["", ".modes/account/", ".modes/api/"] {
                    for place in [format!("{root}{sign_in}"), format!("{root}{sign_in}/nested"), format!("{root}{}", sign_in.to_uppercase())] {
                        if owner == harness {
                            refused(&with_dir(&place), &place);
                            refused(&with_dir(&format!("/{place}/")), &place);
                            refused(&with_config(&format!("{{home}}/{place}")), &place);
                        }
                        refused(&with_config(&format!("{{data}}/homes/{owner}/{place}")), &place);
                    }
                }
            }
        }
        // As shipped, and with folders of other names, every home is made and
        // each sign-in can be written in it.
        for mut table in shipped() {
            table.home.as_mut().unwrap().dirs.extend(["nested/auth.json".to_owned(), "auth.json.d".to_owned()]);
            let home = prepare_home(&table, &paths).unwrap();
            assert!(home.join("nested/auth.json").is_dir() && home.join("auth.json.d").is_dir(), "{}", table.harness);
        }
        for (harness, sign_in) in SIGN_INS {
            let at = paths.harness_home(harness).unwrap().join(sign_in);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(&at, "signed in").unwrap_or_else(|err| panic!("{harness} {sign_in}: {err}"));
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// #107573: nor is one made as a mode's home is, which happens as settings
    /// arrive too, with no [`prepare_home`] before it: Codex's and Muse's make the
    /// folders their tables name in the shared home.
    #[test]
    fn a_modes_home_makes_no_folder_in_the_sign_ins_place() {
        for (harness, folder, lock) in [("codex", "", "auth.lock"), ("codex-security", "", "auth.lock"), ("muse", "xdg/config/muse/", ".auth.json.lock")] {
            for name in ["auth.json", "AUTH.json", "auth.jſon", lock, &lock.to_uppercase()] {
                let dir = scratch(&format!("{harness}-mode-dirs-sign-in"));
                let (paths, settings, mut table) = if harness == "muse" { muse_settings(&dir) } else { codex_settings(&dir, harness) };
                table.home.as_mut().unwrap().dirs.extend([format!("{folder}{name}/nested"), format!("{folder}mine")]);
                let shared = paths.harness_home(harness).unwrap().join(folder);
                for mode in [RunAuth::Api, RunAuth::Account] {
                    prepare_mode_home(&settings, &table, mode, &paths).unwrap();
                    assert!(shared.join("mine").is_dir(), "{harness} {name}: {mode:?}");
                    assert!(!shared.join(name).is_dir(), "{harness} {name}: {mode:?}");
                }
                let _ = std::fs::remove_dir_all(dir);
            }
        }
    }

    /// #107554: a shared file of one harness's table that names the place of
    /// another's sign-in or its lock, or one beneath it, is refused before a run,
    /// and left out as settings arrive; any other place in that home is written.
    #[test]
    fn no_harnesss_file_is_written_in_anothers_sign_ins_place() {
        let dir = scratch("cross-harness-sign-in");
        let paths = paths(&dir);
        for shipped in shipped() {
            let harness = shipped.harness.clone();
            let with = |named: String| {
                let mut table = shipped.clone();
                table.files.push(SettingsFile { path: named, body: "shared\n".into() });
                Settings { harnesses: vec![table], ..self::table() }
            };
            for (owner, sign_in) in SIGN_INS.into_iter().filter(|(owner, _)| *owner != harness) {
                let theirs = paths.harness_home(owner).unwrap();
                for place in [sign_in.to_owned(), format!("{sign_in}/x.json"), format!(".modes/api/{sign_in}"), format!(".modes/account/{}", sign_in.to_uppercase())] {
                    let settings = with(format!("{{data}}/homes/{owner}/{place}"));
                    let why = write_account_files(&settings, &harness, &paths).unwrap_err();
                    assert!(why.contains(&place) && why.contains("never written as its sign-in"), "{harness} {owner} {place}: {why}");
                    let _ = write_files(&settings, None, &paths);
                    assert!(!theirs.exists(), "{harness} {owner} {place}: nothing made");
                }
                write_files(&with(format!("{{data}}/homes/{owner}/theme.json")), None, &paths).unwrap();
                assert_eq!(std::fs::read_to_string(theirs.join("theme.json")).unwrap(), "shared\n", "{harness} {owner}");
                std::fs::remove_dir_all(&theirs).unwrap();
            }
            let _ = std::fs::remove_dir_all(paths.homes());
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// B126-FU2 (B126 M4): a Muse table with no account still has its
    /// `settings.json` written in each mode's home, never in the shared one.
    #[test]
    fn a_muse_modes_home_gets_its_settings_with_no_account() {
        let dir = scratch("muse-no-account");
        let (paths, settings, mut muse) = muse_settings(&dir);
        muse.account = None;
        prepare_home(&muse, &paths).unwrap();
        let file = "xdg/config/muse/settings.json";
        for mode in [RunAuth::Account, RunAuth::Api] {
            let at = prepare_mode_home(&settings, &muse, mode, &paths).unwrap().join(file);
            let body: Value = serde_json::from_str(&std::fs::read_to_string(&at).unwrap_or_else(|err| panic!("{mode:?}: {err}"))).unwrap();
            assert_eq!(body["endpoint_transport"]["base_url"], "http://hub:1/v1", "{mode:?}: the one body there is");
        }
        let only = Settings { harnesses: vec![muse.clone()], ..settings.clone() };
        write_files(&only, None, &paths).unwrap();
        write_files(&only, Some(("muse", RunAuth::Api)), &paths).unwrap();
        assert!(!paths.harness_home("muse").unwrap().join(file).exists(), "nothing of it in the shared home");
        assert_eq!(mode_file_paths(&muse), vec![format!("{{home}}/{file}")]);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// B126: a bare system job's Antigravity home is its own job's mode's:
    /// through the gateway, `gateway` and no sign-in; on its own account,
    /// `oauth-personal` and the sign-in copied. Nothing of the shared home's
    /// or either mode's home is written for it.
    #[test]
    fn a_bare_jobs_antigravity_home_follows_the_jobs_own_mode() {
        let dir = scratch("agy-bare-modes");
        let (paths, _settings, agy) = agy_settings(&dir);
        let shared = paths.harness_home("antigravity").unwrap().join(ANTIGRAVITY_ACP);
        std::fs::create_dir_all(&shared).unwrap();
        std::fs::write(shared.join(ANTIGRAVITY_TOKEN), "{\"token\":\"granted\"}").unwrap();
        for (mode, auth) in [(RunAuth::Api, "\"gateway\""), (RunAuth::Account, "oauth-personal")] {
            let job_home = dir.join(format!("job-{}/home", mode.as_str()));
            bare_antigravity_home(&agy, mode, &paths, &job_home).unwrap();
            let acp = job_home.join(ANTIGRAVITY_ACP);
            assert!(std::fs::read_to_string(acp.join("settings.json")).unwrap().contains(auth), "{mode:?}");
            assert_eq!(acp.join(ANTIGRAVITY_TOKEN).is_file(), mode == RunAuth::Account, "{mode:?}");
        }
        assert!(!shared.join("settings.json").exists(), "nothing written in the shared home");
        assert!(!paths.harness_home("antigravity").unwrap().join(MODE_HOMES).exists(), "nor any mode's home");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Antigravity's Cloud Code proxy running for the node folder, on a
    /// runtime of its own until dropped (the guard first).
    struct Proxied {
        _guard: crate::antigravity_ccpa_proxy::ProxyGuard,
        _runtime: tokio::runtime::Runtime,
    }

    fn proxied(paths: &Paths) -> Proxied {
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
        let guard = runtime.block_on(crate::antigravity_ccpa_proxy::start(paths)).unwrap();
        Proxied { _guard: guard, _runtime: runtime }
    }

    /// A lease of pill-router's for Antigravity, as the hub's broker writes it.
    fn agy_lease(token: &str, version: u64) -> pill_proto::wire::HarnessGrant {
        let body = serde_json::json!({ "token": token, "access_token": token, "token_type": "Bearer", "refresh_token": "", "client_id": "", "client_secret": "", "expiry": "2026-12-20T18:00:00Z" });
        pill_proto::wire::HarnessGrant { expires_at: Some(1_797_789_600_000), files: vec![pill_proto::wire::GrantFile { path: "{home}/.gemini/antigravity-acp/acp_token.json".into(), write: pill_proto::wire::GrantWrite::Whole { body: format!("{body:#}\n") } }], ..agy_grant(token, "", version) }
    }

    /// `AGY_ACP_CCPA_BASE_URL` (the node's proxy) is given to Antigravity on
    /// a lease of the hub's on its own account alone: never through the
    /// gateway, never on a sign-in it renews itself, never to another
    /// harness, and never with no proxy running.
    #[test]
    fn only_a_leased_antigravity_run_on_its_own_account_is_given_the_proxy() {
        let dir = scratch("agy-ccpa-env");
        let (paths, settings, agy) = agy_settings(&dir);
        prepare_home(&agy, &paths).unwrap();
        let var = crate::antigravity_ccpa_proxy::BASE_URL_ENV;
        let env = |table: &HarnessSettings, mode: RunAuth| env_with_host(&settings, table, Some("tok"), None, &RunValues::default(), mode, &paths, |_| None).unwrap();
        crate::grants::take_turn(&paths, &settings, "antigravity", Some(&pill_proto::wire::TurnAuth::Account { grant: Some(agy_lease("ya29.lease", 1)) })).unwrap();
        assert!(!env(&agy, RunAuth::Account).contains_key(var), "no proxy running: none given");

        let proxy = proxied(&paths);
        crate::grants::take_turn(&paths, &settings, "antigravity", Some(&pill_proto::wire::TurnAuth::Account { grant: Some(agy_lease("ya29.lease", 2)) })).unwrap();
        assert!(crate::grants::holds_leased_grant(&paths, "antigravity"));
        let url = crate::antigravity_ccpa_proxy::base_url(&paths).unwrap();
        assert_eq!(env(&agy, RunAuth::Account).get(var), Some(&url));
        assert!(!env(&agy, RunAuth::Api).contains_key(var), "never through the gateway");
        // Another harness on its own account, with the lease held all the same.
        for other in settings.harnesses.iter().filter(|table| table.harness != "antigravity" && table.account.is_some()) {
            if let Ok(env) = env_with_host(&settings, other, Some("tok"), None, &RunValues::default(), RunAuth::Account, &paths, |_| None) {
                assert!(!env.contains_key(var), "{}", other.harness);
            }
        }
        // An address the settings give it is never written over.
        let mut own_url = agy.clone();
        own_url.env.insert(var.to_owned(), "http://127.0.0.1:1/mine".to_owned());
        assert_eq!(env(&own_url, RunAuth::Account).get(var).map(String::as_str), Some("http://127.0.0.1:1/mine"));
        // A sign-in Antigravity renews itself: none.
        crate::grants::take_turn(&paths, &settings, "antigravity", Some(&pill_proto::wire::TurnAuth::Account { grant: Some(agy_grant("ya29.own", "1//r", 3)) })).unwrap();
        assert!(!crate::grants::holds_leased_grant(&paths, "antigravity"));
        assert!(!env(&agy, RunAuth::Account).contains_key(var));

        // A bare system job on the lease keeps it beside its own home's variables.
        crate::grants::take_turn(&paths, &settings, "antigravity", Some(&pill_proto::wire::TurnAuth::Account { grant: Some(agy_lease("ya29.lease-2", 4)) })).unwrap();
        let job_home = dir.join("job/home");
        bare_antigravity_home(&agy, RunAuth::Account, &paths, &job_home).unwrap();
        let mut job = env(&agy, RunAuth::Account);
        job.extend(bare_antigravity_env(&job_home));
        assert_eq!(job.get(var), Some(&url));
        let copied: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(job_home.join(ANTIGRAVITY_ACP).join(ANTIGRAVITY_TOKEN)).unwrap()).unwrap();
        assert_eq!(copied["expiry"], crate::antigravity_ccpa_proxy::SENTINEL_EXPIRY, "the job reads the lease as its proxy serves it");
        assert_eq!(copied["refresh_token"], "");
        drop(proxy);
        assert!(!env(&agy, RunAuth::Account).contains_key(var), "the proxy gone: none given");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// P1-1a: a copy of a lease left as a file of its own over a link (the
    /// proxy's expiry, no refresh token, or a relay's) is never kept as the
    /// shared sign-in, whatever is held now, a shared one absent too.
    #[test]
    fn a_copy_of_a_lease_is_never_adopted_as_antigravitys_own_sign_in() {
        let dir = scratch("agy-lease-copy");
        let (paths, settings, agy) = agy_settings(&dir);
        prepare_home(&agy, &paths).unwrap();
        let shared = paths.harness_home("antigravity").unwrap().join(ANTIGRAVITY_ACP).join(ANTIGRAVITY_TOKEN);
        let acp = prepare_mode_home(&settings, &agy, RunAuth::Account, &paths).unwrap().join(ANTIGRAVITY_ACP);
        let at = acp.join(ANTIGRAVITY_TOKEN);
        assert!(!crate::grants::holds_leased_grant(&paths, "antigravity"), "no lease held");
        for copy in [
            serde_json::json!({ "token": "ya29.l", "refresh_token": "1//r", "expiry": crate::antigravity_ccpa_proxy::SENTINEL_EXPIRY }),
            serde_json::json!({ "token": "ya29.l", "refresh_token": "" }),
            serde_json::json!({ "token": "ya29.l" }),
            serde_json::json!({ "token": "ya29.l", "refresh_token": "pill-relay-abc" }),
        ] {
            let _ = std::fs::remove_file(&shared);
            let _ = std::fs::remove_file(&at);
            std::fs::write(&at, copy.to_string()).unwrap();
            assert_eq!(adopt_antigravity_token(&paths, "antigravity", &at), Ok(false), "{copy}");
            assert!(std::fs::symlink_metadata(&at).is_err(), "let go: {copy}");
            assert!(!shared.exists(), "never the shared sign-in: {copy}");
        }
        // One Antigravity renews of its own is still kept, as before.
        std::fs::write(&at, serde_json::json!({ "token": "ya29.own", "refresh_token": "1//own", "expiry": "2026-12-20T18:00:00Z" }).to_string()).unwrap();
        assert_eq!(adopt_antigravity_token(&paths, "antigravity", &at), Ok(true));
        assert!(std::fs::read_to_string(&shared).unwrap().contains("ya29.own"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
