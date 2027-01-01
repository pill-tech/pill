//! Codex harness: spawns the installed `codex` CLI as `codex app-server` and
//! speaks JSON-RPC 2.0 over stdio — the same interface the Codex IDE extension
//! uses. Resurrected from the pre-ACP driver and modernized.
//!
//! VERSION PIN: the app-server API is EXPERIMENTAL (`capabilities.
//! experimentalApi`); this driver is validated against codex-cli 0.153.4 —
//! imageGeneration additionally follows the 0.154.0 schema (savedPath only).
//! Revalidate the method/notification surface when bumping past it. A CLI
//! older than [`MIN_CODEX_VERSION`] is refused up front.
//!
//! - `initialize` handshake (clientInfo + `capabilities.experimentalApi`,
//!   opting out of the high-volume notifications nothing consumes) then the
//!   `initialized` notification; unknown notification methods tolerated.
//! - `thread/start` (or `thread/resume`, unarchiving an archived thread; only
//!   a conversation that is gone falls back to a fresh thread, with a visible
//!   notice) → `SessionStarted`; `turn/start` carries the prompt, model,
//!   effort, `sandboxPolicy`, approval policy and (plan mode) the
//!   `collaborationMode`.
//! - Notifications map to [`AgentEvent`]s: agentMessage/reasoning deltas (both
//!   `delta`/`textDelta` spellings), item lifecycles → typed ToolCall/ToolResult,
//!   `thread/tokenUsage/updated` → Usage, turn/completed|failed|aborted → Done.
//!   An `error` Codex will retry is progress, not an error; a final one is
//!   reported once, by the turn's Done.
//! - Approvals + sandbox follow the run's [`AccessMode`], on every
//!   `turn/start` (so a change applies from the next turn in place): full
//!   access is `"never"` + `danger-full-access`, as every run was before
//!   modes, except a read-only request (its `sandbox` is `read-only`),
//!   which stays `read-only` in every mode (`"never"` under full access,
//!   `"untrusted"` otherwise: see [`permissions`]); auto-accept edits is
//!   `"untrusted"` + `workspace-write`; supervised is `"untrusted"` +
//!   `read-only`. A title run stays `"never"` + `read-only`, and so does a
//!   read-only consult ([`run_permissions`]).
//!   Under `"untrusted"` Codex 0.179 asks before every command no
//!   exec-policy rule matches, a plain `cat` too, whatever the sandbox. The
//!   driver accepts the ones it knows only read the workspace
//!   ([`plain_read`]); auto-accept edits accepts file changes in the
//!   thread's folder too, and asks before any other ([`edits`]). An
//!   accepted command runs in the mode's sandbox, unless the model asked to
//!   leave it: with no reason given Codex's request does not say so, which is
//!   why a plain read must be harmless with no sandbox at all.
//!   Every other `item/commandExecution/requestApproval`,
//!   `item/fileChange/requestApproval` and `item/permissions/requestApproval`
//!   the mode does not cover round-trips through
//!   [`RunControls::request_input`] as a yes/no question (a refusal
//!   declines). MCP elicitations (sent whatever the policy) are asked when
//!   they are a flat form and declined otherwise. A title run, a bare run
//!   and a read-only consult ask nobody: whatever Codex asks there is
//!   declined ([`decline_server_request`]).
//! - Plan mode is Codex's `plan` collaboration mode. It sticks to the thread
//!   (across a resume too), so once a thread has planned every turn names
//!   its mode. The proposed plan arrives as its own `plan` item, rendered
//!   as reply text.
//! - Subagents are full child app-server threads. Parent spawn items establish
//!   their stable ownership; content arriving before the spawn is buffered.
//!   A registered child's notifications route through an EXPLICIT table
//!   ([`normalize::route_child_notification`]) — content, errors and child turns
//!   become tagged [`AgentEvent::Subagent`] events; unrelated child bookkeeping is
//!   consumed so it can never settle the parent turn, and unknown methods
//!   fall through to the parent path (fail open, never silent loss).
//! - Steering: `turn/steer { expectedTurnId, clientUserMessageId }` into the
//!   live turn, confirmed when its userMessage item (carrying that id) joins
//!   the turn; a rejected steer (the turn-completed race) is queued and
//!   delivered as the next `turn/start` on the same thread. The session is
//!   persistent across turns while the steering mailbox lives; a steer's
//!   changed model/effort/tier rides the next `turn/start`.
//! - Only the turn in flight settles: a stale or duplicate completion is
//!   ignored. Commands still running past their turn report as background
//!   work, so the host never reaps the app-server from under them.
//! - Turn stop ([`crate::TurnControl::stop_turn`]): `turn/interrupt` ends the
//!   turn `Interrupted`; the app-server and its threads (child agents
//!   included) stay up for the next `turn/start`.
//! - Interrupt: cancelling [`RunControls::interrupt`] tears the runtime down —
//!   `turn/interrupt`, escalating to SIGTERM → SIGKILL if the child is
//!   unresponsive; the stream always ends with `Done { status: Interrupted }`.

pub(crate) mod catalog;
mod edits;
mod elicitation;
mod normalize;
pub mod npm_repair;
mod plain_read;
pub use plain_read::VOUCHED_GIT_DIR_ENV;
pub mod realtime;
mod subagents;
mod writers;

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use futures::StreamExt;
use futures::stream::BoxStream;
use serde_json::{Value, json};
use tokio::sync::mpsc;

use zeron_proto::run_errors::is_gateway_token_refusal;
use zeron_proto::{
    AccessMode, AgentEvent, DoneStatus, HarnessId, Model, ModelOption, ModelOptionChoice,
    ReasoningLevel, RunRequest, SandboxLevel, SlashCommand, SteeringMode, UserInputAnswer,
    UserInputQuestion,
};

use crate::jsonrpc::{Incoming, RpcClient, transport_lost};
use crate::process::owned::Child;
use crate::process::{Command, Stdio};
use crate::watchdog::{ExternalHolds, TurnWatchdog, WatchdogConfig};
use crate::{Harness, HarnessError, RunControls};
use catalog::{REASONING_LEVELS, clamp_to_model, sandbox_mode, sandbox_policy_value, static_models, to_effort};
use normalize::{
    ChildRoute, Phase, ReasoningStream, delta_text, item_id, item_type, notification_thread_id,
    route_child_notification, settle_turn_error, turn_error_message, turn_id, usage_event,
};

/// Locate the device's installed Codex CLI: `CODEX_EXECUTABLE`, then our own
/// PATH, then the login-shell PATH snapshot (the user's shell init shapes
/// PATH in ways a GUI/service launch never sees — see [`crate::shell_env`]),
/// then known install locations as a last resort. Resolved per call — cheap
/// after the snapshot is cached.
pub fn resolve_codex_executable() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("CODEX_EXECUTABLE").filter(|p| !p.is_empty()) {
        return crate::executable::validate_native_override(&PathBuf::from(p)).ok();
    }
    let mut extra = Vec::new();
    if let Some(home) = crate::executable::home_dir() {
        extra.push(home.join(".local").join("bin").join("codex"));
        extra.push(home.join(".codex").join("bin").join("codex"));
        extra.push(home.join(".npm-global").join("bin").join("codex"));
    }
    extra.push(PathBuf::from("/opt/homebrew/bin/codex"));
    extra.push(PathBuf::from("/usr/local/bin/codex"));
    crate::executable::find_on_paths("codex", extra)
}

/// `canonicalize` yields `\\?\`-prefixed verbatim paths on Windows, which
/// cmd.exe cannot launch batch shims through; keep the plain drive/UNC form.
fn plain_executable(path: PathBuf) -> PathBuf {
    crate::executable::plain_path(path)
}

/// `thread/start` / `thread/resume` config keys that, set to false, take the
/// agent tools away (title runs, side-chats-only runs). The app-server merges
/// that `config` into its `-c` overrides (openai/codex rust-v0.153.4,
/// codex-rs/app-server/src/config_manager.rs `load_with_cli_overrides`), and
/// "Setting `agents.enabled=false` disables agent tools"
/// (docs/research/codex-subagents.md). An enabled `features.multi_agent_v2`
/// takes precedence over `agents.enabled` (codex-rs/core/config.schema.json).
const AGENT_TOOLS: [&str; 3] = [
    "features.multi_agent",
    "features.multi_agent_v2",
    "agents.enabled",
];

/// [`AGENT_TOOLS`] as config overrides that switch them off.
fn agent_tools_off() -> [(String, Value); 3] {
    AGENT_TOOLS.map(|key| (key.to_owned(), Value::Bool(false)))
}

/// How Codex reaches `mcp`: a command it starts, or an address it speaks
/// Streamable HTTP to itself (`url`, with `http_headers` on every request).
/// Codex refuses a table with keys of both, so an address is sent none of
/// the command's (its `env` is the host's marks for this driver alone).
fn codex_mcp_transport(mcp: &zeron_proto::McpServer) -> Vec<(String, Value)> {
    let key = |field: &str| format!("mcp_servers.{}.{field}", mcp.name);
    match mcp.url.as_deref().filter(|_| mcp.is_http()) {
        Some(url) => {
            let mut keys = vec![(key("url"), url.into())];
            if !mcp.headers.is_empty() {
                keys.push((key("http_headers"), json!(mcp.headers)));
            }
            keys
        }
        None => vec![
            (key("command"), mcp.command.clone().into()),
            (key("args"), json!(mcp.args)),
            (key("env"), json!(mcp.env)),
        ],
    }
}

/// Dotted `thread/start` config overrides that add an injected MCP server
/// to the user's `mcp_servers` table.
fn codex_mcp_overrides(mcp: &zeron_proto::McpServer) -> Vec<(String, Value)> {
    let key = |field: &str| format!("mcp_servers.{}.{field}", mcp.name);
    let mut overrides = codex_mcp_transport(mcp);
    overrides.extend([
        // Our injected server's tools are Zeron's own: approve them in every
        // access mode, so Codex neither rejects a call under `never` nor
        // asks about one under the others.
        (key("default_tools_approval_mode"), "approve".into()),
        // Codex gives up on a tool call after 60 s by default, and a Zeron
        // `wait_for_turn` (or a send that waits) may block for up to an hour
        // while another chat works: past the longest wait, plus margin.
        (key("tool_timeout_sec"), ZERON_TOOL_TIMEOUT_SECS.into()),
        // A cold start (a fresh machine paging the binary in) can outlast
        // the 10 s default before the server answers `initialize`.
        (key("startup_timeout_sec"), 30.into()),
        // Codex lets no other tool run beside a call of a server it is not
        // told this of (unless the tool is marked read-only), so one long
        // wait would hold up every other call until it ended.
        (key("supports_parallel_tool_calls"), true.into()),
    ]);
    overrides
}

/// Dotted `thread/start` config overrides for the servers a host added to
/// a run ([`RunRequest::extra_mcp`]): plugins' native servers and the
/// host's own. A plugin's server gets no `default_tools_approval_mode`: its
/// tools are a plugin's, so Codex asks (or refuses) under the chat's access
/// mode like any user-configured server. Only a server the host marked
/// pre-approved ([`crate::approval::PRE_APPROVED_MCP_ENV`], Pill's computer
/// use) gets `approve`, as Zeron's own server does. Likewise only a server
/// the host says takes calls in parallel
/// ([`zeron_proto::McpServer::supports_parallel_tool_calls`], Pill's own) is
/// said to: Codex keeps its default for every other.
fn codex_extra_mcp_overrides(extras: &[zeron_proto::McpServer]) -> Vec<(String, Value)> {
    extras
        .iter()
        .flat_map(|mcp| {
            let key = |field: &str| format!("mcp_servers.{}.{field}", mcp.name);
            let mut overrides = codex_mcp_transport(mcp);
            overrides.extend([
                // Codex gives up on a tool call after 60 s by default; a
                // plugin's tool may run for minutes (Pill's `recall_ask`
                // reads sessions with a model). Same ceiling as Zeron's own.
                (key("tool_timeout_sec"), ZERON_TOOL_TIMEOUT_SECS.into()),
                // A cold start can outlast the 10 s default.
                (key("startup_timeout_sec"), 30.into()),
            ]);
            // The host's own tools (Pill's computer use), which it marked
            // approved in every access mode, as Zeron's own server's are.
            if crate::approval::pre_approved(mcp) {
                overrides.push((key("default_tools_approval_mode"), "approve".into()));
            }
            if mcp.supports_parallel_tool_calls {
                overrides.push((key("supports_parallel_tool_calls"), true.into()));
            }
            overrides
        })
        .collect()
}

/// A `thread/start` / `thread/resume` refusal of a configuration in which
/// one of the servers this run adds ([`codex_mcp_overrides`],
/// [`codex_extra_mcp_overrides`]) has the very name of one in Codex's own
/// settings (its home's `config.toml`, a project's `.codex/config.toml`),
/// said as that, with Codex's own words after. Codex merges the run's
/// dotted overrides into the table of that name, never replaces it (live,
/// `codex-cli 0.179.0`: neither a whole table under the server's key, a
/// whole `mcp_servers`, nor a null for `url` takes the settings' keys
/// away), so one there reached at an address (`url`, `http_headers`...)
/// leaves the run's, started as a command, unloadable ("url is not
/// supported for stdio in `mcp_servers.<name>`"); one started as a command
/// there clashes the same way with a run's reached at an address. The host
/// keeps such a server out of the settings the run reads where it can; this
/// says which one is left. Anything else as it was.
fn explain_mcp_clash(error: HarnessError, request: &RunRequest) -> HarnessError {
    let HarnessError::Protocol(message) = &error else {
        return error;
    };
    if !message.contains("failed to load configuration") {
        return error;
    }
    let ours = request.mcp.iter().chain(request.extra_mcp.iter());
    let Some(name) = ours
        .map(|mcp| mcp.name.as_str())
        .find(|name| names_mcp_server(message, name))
    else {
        return error;
    };
    HarnessError::Protocol(format!(
        "Codex could not load its settings: this run's MCP server `{name}` has the name of one in Codex's own config.toml ([mcp_servers.{name}]), which Codex merges it into; rename or remove that entry. Codex: {}",
        message.trim_end()
    ))
}

/// Whether `message` names `mcp_servers.<name>` itself (followed by a
/// backtick, a `.`, a quote or its end), never a longer name it starts.
fn names_mcp_server(message: &str, name: &str) -> bool {
    let key = format!("mcp_servers.{name}");
    message.match_indices(&key).any(|(at, _)| {
        message[at + key.len()..]
            .chars()
            .next()
            .is_none_or(|next| !(next.is_ascii_alphanumeric() || next == '_' || next == '-'))
    })
}

/// Feature flags of every Codex tool family that does more than read the
/// workspace (patches, apps, browsers, computer use, REPLs, image
/// generation, memories, hooks, plugins, skill installs, tool suggestions,
/// goals, sleeping), switched off for a bare thread and for a read-only
/// consult ([`read_only_consult_thread_params`]). An unknown or removed key
/// is ignored by Codex, so a flag an older or newer release lacks does no
/// harm: on `codex-cli 0.179.0` `features.apply_patch_freeform`,
/// `features.js_repl` and `features.skill_search` are `removed` (no-ops),
/// kept here for the older releases that still read them.
///
/// Not every tool has a switch: Codex's `apply_patch` and its built-in MCP
/// resource tools have no config knob that turns them off. A read-only
/// consult is held off them by its `read-only` sandbox under a policy that
/// never escalates ([`run_permissions`]), and the node's watch ending the
/// job on any such call (`applyPatch` is never let through), never by a
/// flag here.
const NON_READ_FEATURES_OFF: [&str; 20] = [
    "features.apply_patch_freeform",
    "features.apps",
    "features.browser_use",
    "features.browser_use_external",
    "features.browser_use_full_cdp_access",
    "features.in_app_browser",
    "features.computer_use",
    "features.js_repl",
    // Code Mode's opt-in switches ([`CODE_MODE_OFF`]), never its host: a
    // `code_mode_only` model reads through it ([`BARE_ONLY_FEATURES_OFF`]).
    "features.code_mode",
    "features.code_mode_only",
    "features.image_generation",
    "features.memories",
    "features.hooks",
    "features.plugins",
    "features.remote_plugin",
    "features.skill_search",
    "features.skill_mcp_dependency_install",
    "features.tool_suggest",
    "features.goals",
    "features.sleep_tool",
];

/// The tools a read-only consult keeps and a bare thread switches off too:
/// commands and looking at an image. Commands run in Codex's `read-only`
/// sandbox, no writes and no network, under `never` ([`run_permissions`]):
/// under `untrusted` each would be asked, a plain read too, and a consult's
/// asks are all declined ([`decline_server_request`]), never read as
/// [`plain_read`]s.
const READ_FEATURES: [&str; 3] = [
    "features.shell_tool",
    "features.unified_exec",
    "features.view_image",
];

/// What a bare thread alone switches off besides: Code Mode's host, which a
/// `code_mode_only` model (every modern one) needs to call any tool, a
/// read-only consult's reads too. On Codex 0.179 the host is the
/// app-server's own, read from its home's `config.toml`: this key on a
/// thread changes nothing there, and is sent for a release that reads it.
const BARE_ONLY_FEATURES_OFF: [&str; 1] = ["features.code_mode_host"];

/// Feature flags a bare thread switches off: every tool family Codex has
/// ([`READ_FEATURES`], [`NON_READ_FEATURES_OFF`] and
/// [`BARE_ONLY_FEATURES_OFF`]), hooks, plugins (their skills and MCP
/// servers) and memories among them.
fn bare_features_off() -> impl Iterator<Item = &'static str> {
    READ_FEATURES.into_iter().chain(NON_READ_FEATURES_OFF).chain(BARE_ONLY_FEATURES_OFF)
}

/// A host's mark (in [`RunRequest::env`]) that a read-only run is a
/// read-only consult ([`is_read_only_consult`]): its thread keeps the tools
/// that read and nothing else ([`read_only_consult_thread_params`]). Set by
/// the host alone, never by a request; never reaches the child
/// ([`crate::DRIVER_MARKS`]).
pub const READ_ONLY_CONSULT_ENV: &str = "ZERON_CODEX_READ_ONLY_CONSULT";

/// A read-only consult's run: [`READ_ONLY_CONSULT_ENV`] on a read-only
/// request ([`read_only`]). The mark on a run that may write changes
/// nothing.
fn is_read_only_consult(request: &RunRequest) -> bool {
    request.env.contains_key(READ_ONLY_CONSULT_ENV) && read_only(request)
}

/// `thread/start` params of a read-only consult: the run's own prompt and
/// instructions, but no project docs, no web search, no agent tools and no
/// tool family that does more than read ([`NON_READ_FEATURES_OFF`]);
/// commands and images stay ([`READ_FEATURES`]), and Code Mode's host with
/// them, under the `read-only` sandbox, never asking ([`run_permissions`]).
/// Every MCP server is switched off by name once they are known
/// ([`mcp_servers_off`]).
/// Ephemeral unless a warm consult keeps its thread ([`keeps_session`]).
/// What has no switch (`apply_patch`, the built-in MCP resource tools) is
/// held off by the sandbox and the node's watch, never by these params (see
/// [`NON_READ_FEATURES_OFF`]).
fn read_only_consult_thread_params(keep: bool) -> serde_json::Map<String, Value> {
    let mut config = serde_json::Map::new();
    config.insert("project_doc_max_bytes".into(), 0.into());
    config.insert("web_search".into(), "disabled".into());
    for key in NON_READ_FEATURES_OFF {
        config.insert(key.into(), false.into());
    }
    config.extend(agent_tools_off());
    let mut p = serde_json::Map::new();
    p.insert("ephemeral".into(), (!keep).into());
    p.insert("config".into(), Value::Object(config));
    p
}

/// Code Mode's switches, set false on a thread whose harness has it turned
/// off: the opt-in script tool and the model running only it. Never its
/// host (`features.code_mode_host`): in Codex 0.179 it is a stable runtime,
/// on by default, that every model whose catalog says
/// `tool_mode: "code_mode_only"` (every modern one: `gpt-5.6-*`, `gpt-6*`)
/// needs to call any tool at all; without it each tool call fails closed
/// ("code-mode host is disabled"). Only a bare thread, which calls no tool,
/// turns the host off ([`BARE_ONLY_FEATURES_OFF`]).
const CODE_MODE_OFF: [&str; 2] = ["features.code_mode", "features.code_mode_only"];

/// `thread/start` params of a bare thread (a title, or a host's system
/// job): `system` as both instruction slots, ephemeral (no rollout written),
/// and config overrides that leave it no tools, no web search, no project
/// docs and no agent tools. The user's MCP servers are switched off by name
/// once they are known ([`mcp_servers_off`]). A warm consult's thread
/// (`keep`, [`keeps_session`]) alone is not ephemeral: its rollout is
/// written in its own `CODEX_HOME`, for a later turn to resume.
fn bare_thread_params(system: &str, keep: bool) -> serde_json::Map<String, Value> {
    let mut config = serde_json::Map::new();
    config.insert("project_doc_max_bytes".into(), 0.into());
    config.insert("web_search".into(), "disabled".into());
    for key in bare_features_off() {
        config.insert(key.into(), false.into());
    }
    config.extend(agent_tools_off());
    let mut p = serde_json::Map::new();
    p.insert("baseInstructions".into(), system.into());
    p.insert("developerInstructions".into(), system.into());
    p.insert("ephemeral".into(), (!keep).into());
    p.insert("config".into(), Value::Object(config));
    p
}

/// Whether a run whose `thread/resume` failed for good may start a fresh
/// thread in its place (visibly, with a restore notice): never a bare run,
/// never a warm consult's kept session ([`keeps_session`], a bare or a
/// read-only one: its earlier turns would be lost while it reads as going
/// on), and never a slash command.
fn may_start_fresh_after_lost_resume(asker: &str, request: &RunRequest, title_only: bool, resume: &str) -> Result<bool, HarnessError> {
    Ok(!(title_only || keeps_session(request) || command_request(asker, &request.prompt, resume)?.is_some()))
}

/// Whether a bare run keeps its thread between turns (a warm consult): the
/// host's mark ([`crate::KEEP_SESSION_ENV`]) names exactly the run's own
/// `CODEX_HOME`, a home made for the job alone.
fn keeps_session(request: &RunRequest) -> bool {
    crate::keeps_session_in(request, "CODEX_HOME")
}

/// A run with every MCP server switched off and checked off: a bare run
/// (a title, a host's system job) or a read-only consult. Names it in why
/// the run fails.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LockedJob {
    Bare,
    ReadOnlyConsult,
}

impl LockedJob {
    /// A bare run's lockdown wins over a consult's mark.
    fn of(title_only: bool, consult: bool) -> Option<LockedJob> {
        match (title_only, consult) {
            (true, _) => Some(LockedJob::Bare),
            (false, true) => Some(LockedJob::ReadOnlyConsult),
            (false, false) => None,
        }
    }

    fn said(self) -> &'static str {
        match self {
            LockedJob::Bare => "a bare system job",
            LockedJob::ReadOnlyConsult => "a read-only consult",
        }
    }
}

/// Overrides that switch off every MCP server a `config/read` answer lists.
/// A `mcp_servers` that is there but not a table is not read as none: the
/// run fails closed.
fn mcp_servers_off(config_read: &Value, job: LockedJob) -> Result<Vec<(String, Value)>, HarnessError> {
    let servers = match &config_read["config"]["mcp_servers"] {
        Value::Null => return Ok(Vec::new()),
        Value::Object(servers) => servers,
        other => {
            return Err(HarnessError::Protocol(format!(
                "Codex cannot run {}: its config's mcp_servers is not a table ({})",
                job.said(),
                match other {
                    Value::Array(_) => "a list",
                    Value::String(_) => "a string",
                    _ => "a value",
                }
            )));
        }
    };
    Ok(servers
        .keys()
        .map(|name| (format!("mcp_servers.{name}.enabled"), Value::Bool(false)))
        .collect())
}

/// How long a bare thread's MCP servers may take to be listed before the
/// run fails closed: switched off, they list at once.
const BARE_MCP_CHECK: Duration = Duration::from_secs(20);

/// The MCP servers an `mcpServerStatus/list` page (0.167.1: `{data: [{name,
/// runtimeStatus}], nextCursor}`) shows not switched off: any status but
/// `disabled` (`connected`, `starting`, `failed`, none at all...).
fn live_mcp_servers(page: &Value) -> Vec<String> {
    page["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|server| server["runtimeStatus"].as_str() != Some("disabled"))
        .map(|server| server["name"].as_str().unwrap_or("(unnamed)").to_owned())
        .collect()
}

/// Fails a bare thread that still has an MCP server on: every server the
/// thread's own MCP connection lists (`mcpServerStatus/list`, every page)
/// must be `disabled`. Checked after `thread/start` and before `turn/start`;
/// an answer that does not come in [`BARE_MCP_CHECK`], or an error, fails
/// the run too.
async fn ensure_no_live_mcp(client: &RpcClient, thread_id: &str, job: LockedJob) -> Result<(), HarnessError> {
    let check = async {
        let mut live = Vec::new();
        let mut cursor: Option<String> = None;
        for _ in 0..64 {
            let mut params = json!({"threadId": thread_id, "detail": "toolsAndAuthOnly"});
            if let Some(cursor) = &cursor {
                params["cursor"] = cursor.clone().into();
            }
            let page = client.request("mcpServerStatus/list", params).await?;
            live.extend(live_mcp_servers(&page));
            match page["nextCursor"].as_str().filter(|next| !next.is_empty()) {
                Some(next) => cursor = Some(next.to_owned()),
                None => return Ok(live),
            }
        }
        Err(HarnessError::Protocol("mcpServerStatus/list did not end".into()))
    };
    let live = tokio::time::timeout(BARE_MCP_CHECK, check).await.map_err(|_| {
        HarnessError::Protocol(format!(
            "Codex cannot run {}: its MCP servers were not listed within {}s",
            job.said(),
            BARE_MCP_CHECK.as_secs()
        ))
    })??;
    if live.is_empty() {
        Ok(())
    } else {
        Err(HarnessError::Protocol(format!(
            "Codex cannot run {}: MCP servers {} stay enabled",
            job.said(),
            live.join(", ")
        )))
    }
}

/// How long a normal Codex thread waits for its injected MCP servers
/// (`pill`, `pill_cua`, ...) before its first `turn/start`, and how often it
/// looks.
#[derive(Clone, Copy)]
struct InjectedMcpLimits {
    /// The whole wait: past it the turn starts without them, said in the log.
    ready: std::time::Duration,
    /// For a server the list does not name yet.
    appear: std::time::Duration,
    /// For one still starting, before it is nudged by a reload.
    stuck: std::time::Duration,
    /// Between looks: the first, doubled each time up to the second. A look
    /// is not free: Codex starts a server at rest again for each.
    poll: (std::time::Duration, std::time::Duration),
}

const INJECTED_MCP_LIMITS: InjectedMcpLimits = InjectedMcpLimits {
    ready: std::time::Duration::from_secs(30),
    appear: std::time::Duration::from_secs(3),
    stuck: std::time::Duration::from_secs(5),
    poll: (std::time::Duration::from_millis(100), std::time::Duration::from_secs(1)),
};
/// The most `config/mcpServer/reload`s asked when a server fails as it
/// starts (a cold binary paged in under load) or stays starting.
const INJECTED_MCP_RELOADS_MOST: u8 = 2;
/// The most looks at a server a reload left at rest (`notStarted`): one that
/// has not begun by then does not begin by being looked at.
const INJECTED_MCP_REST_LOOKS_MOST: u8 = 3;

/// The `expected` servers of `mcpServerStatus/list`, by how each stands.
#[derive(Debug, Default, PartialEq, Eq)]
struct InjectedMcpScan {
    /// Told of at all.
    seen: Vec<String>,
    /// On their way up (`starting`).
    starting: Vec<String>,
    /// Not begun (`notStarted`, or `null`).
    at_rest: Vec<String>,
    /// `failed` or `cancelled`, or their tools could not be listed.
    failed: Vec<String>,
    /// Named with no `runtimeStatus`: an older Codex, which never says.
    untold: bool,
}

/// Adds a page of `mcpServerStatus/list` to `scan`. A `connected` server is
/// ready whatever tools it lists: one may have none (`pill_cua` whose
/// machine is away).
fn scan_injected_mcp_servers(scan: &mut InjectedMcpScan, page: &Value, expected: &[&str]) {
    for server in page["data"].as_array().into_iter().flatten() {
        let Some(name) = server["name"].as_str().filter(|name| expected.contains(name)) else {
            continue;
        };
        scan.seen.push(name.to_owned());
        let Some(status) = server.get("runtimeStatus") else {
            scan.untold = true;
            continue;
        };
        let unlisted = server["toolsError"].as_str().is_some_and(|e| !e.is_empty());
        let stands = match status.as_str() {
            _ if unlisted => &mut scan.failed,
            Some("failed" | "cancelled") => &mut scan.failed,
            Some("starting") => &mut scan.starting,
            None | Some("notStarted") => &mut scan.at_rest,
            Some(_) => continue,
        };
        stands.push(name.to_owned());
    }
}

/// How the wait for the injected servers ended.
#[derive(Debug, PartialEq, Eq)]
enum InjectedMcpWait {
    /// Every one is up.
    Ready,
    /// This Codex does not say how its servers stand: nothing to wait for.
    Untold,
    /// The turn starts without these, and why.
    Without(Vec<String>, &'static str),
}

/// Every page of the thread's servers; `None` when Codex cannot say (no
/// such method, an error, or an answer that is no list).
async fn injected_mcp_status(client: &RpcClient, thread_id: &str, expected: &[&str]) -> Option<InjectedMcpScan> {
    let mut scan = InjectedMcpScan::default();
    let mut cursor: Option<String> = None;
    for _ in 0..64 {
        let mut params = json!({"threadId": thread_id, "detail": "toolsAndAuthOnly"});
        if let Some(cursor) = &cursor {
            params["cursor"] = cursor.clone().into();
        }
        let page = client.request("mcpServerStatus/list", params).await.ok()?;
        if !page["data"].is_array() {
            return None;
        }
        scan_injected_mcp_servers(&mut scan, &page, expected);
        match page["nextCursor"].as_str().filter(|next| !next.is_empty()) {
            Some(next) => cursor = Some(next.to_owned()),
            None => break,
        }
    }
    Some(scan)
}

/// Looks until the injected servers are up or will not be. `lacking` holds
/// those not up at the last look, for a wait cut short.
async fn injected_mcp_settled(client: &RpcClient, thread_id: &str, expected: &[&str], limits: InjectedMcpLimits, lacking: &mut Vec<String>) -> InjectedMcpWait {
    let began = tokio::time::Instant::now();
    let mut waiting_since = began;
    let mut poll = limits.poll.0;
    let mut reloads = 0u8;
    let mut rest_looks = 0u8;
    *lacking = expected.iter().map(|name| (*name).to_owned()).collect();
    loop {
        let Some(scan) = injected_mcp_status(client, thread_id, expected).await else {
            return InjectedMcpWait::Untold;
        };
        if scan.untold {
            return InjectedMcpWait::Untold;
        }
        let missing: Vec<String> = expected.iter().filter(|name| !scan.seen.iter().any(|seen| seen == *name)).map(|name| (*name).to_owned()).collect();
        *lacking = [&scan.starting, &scan.at_rest, &scan.failed, &missing].into_iter().flatten().cloned().collect();
        if lacking.is_empty() {
            return InjectedMcpWait::Ready;
        }
        let coming = !scan.starting.is_empty() || (!scan.at_rest.is_empty() && reloads == 0);
        let failed = !scan.failed.is_empty() && !coming;
        let stuck = coming && waiting_since.elapsed() >= limits.stuck;
        if (failed || stuck) && reloads < INJECTED_MCP_RELOADS_MOST {
            reloads += 1;
            tracing::warn!(
                target: "zeron_harness::codex",
                thread_id = %thread_id,
                servers = %lacking.join(", "),
                attempt = reloads,
                stuck,
                "injected MCP servers failed or stuck starting; requesting config/mcpServer/reload"
            );
            let _ = tokio::time::timeout(limits.stuck, client.request("config/mcpServer/reload", json!({}))).await;
            waiting_since = tokio::time::Instant::now();
            rest_looks = 0;
            poll = limits.poll.0;
        } else if failed {
            return InjectedMcpWait::Without(std::mem::take(lacking), "still failed after reloads");
        } else if !coming && !scan.at_rest.is_empty() {
            rest_looks += 1;
            if rest_looks >= INJECTED_MCP_REST_LOOKS_MOST {
                return InjectedMcpWait::Without(std::mem::take(lacking), "at rest after a reload");
            }
        } else if !coming && began.elapsed() >= limits.appear {
            return InjectedMcpWait::Without(std::mem::take(lacking), "not listed");
        }
        tokio::time::sleep(poll).await;
        poll = (poll * 2).min(limits.poll.1);
    }
}

/// Waits after `thread/start` until every injected MCP server (`mcp` or
/// `extra_mcp`) is up, reloading them (`config/mcpServer/reload`) at most
/// [`INJECTED_MCP_RELOADS_MOST`] times when one fails or stays starting, so
/// `turn/start` does not run short of `pill`'s tools. Best effort: a Codex
/// that does not say how its servers stand is not waited for, and one that
/// is not up in time is started without, always said in the log.
async fn wait_for_injected_mcp(client: &RpcClient, thread_id: &str, expected: &[&str], limits: InjectedMcpLimits) -> InjectedMcpWait {
    if expected.is_empty() {
        return InjectedMcpWait::Ready;
    }
    let mut lacking = Vec::new();
    let settled = tokio::time::timeout(limits.ready, injected_mcp_settled(client, thread_id, expected, limits, &mut lacking)).await;
    let ended = settled.unwrap_or(InjectedMcpWait::Without(lacking, "not up in time"));
    if let InjectedMcpWait::Without(servers, why) = &ended {
        tracing::warn!(
            target: "zeron_harness::codex",
            thread_id = %thread_id,
            servers = %servers.join(", "),
            why,
            "injected MCP servers not ready; proceeding with turn/start"
        );
    }
    ended
}

/// Answer a server request in a locked run ([`LockedJob`]: a bare run or a
/// read-only consult), whatever its access mode: nobody is asked and nothing
/// is let through. Approvals are declined, an elicitation is declined, a
/// tool's question is answered with nothing, and anything else is refused as
/// unsupported.
fn decline_server_request(client: &RpcClient, id: Value, method: &str, params: &Value) {
    match method {
        "item/commandExecution/requestApproval" | "item/fileChange/requestApproval" => {
            client.respond(&id, json!({ "decision": "decline" }))
        }
        "item/permissions/requestApproval" => {
            client.respond(&id, json!({ "permissions": {}, "scope": "turn" }))
        }
        "mcpServer/elicitation/request" => client.respond(&id, elicitation::decline()),
        "item/tool/requestUserInput" => client.respond(&id, json!({ "answers": {} })),
        _ => client.respond_error(&id, -32601, &format!("unsupported method: {method}")),
    }
    tracing::debug!(
        target: "zeron_harness::codex",
        "declined {method} in a run that asks nobody ({})",
        params["itemId"].as_str().unwrap_or_default()
    );
}

/// The longest a Zeron MCP tool may take: its longest wait (an hour) plus
/// margin for the reply.
const ZERON_TOOL_TIMEOUT_SECS: u64 = 3600 + 120;

/// A ready-to-spawn `codex login` command for the engine's account flow.
///
/// Shares the harness's full resolution (`CODEX_EXECUTABLE`, PATH, login-shell
/// snapshot, install locations — including the Windows npm payload layout) and
/// its child-PATH composition, so "Add account" launches exactly the binary
/// the harness itself would run. `CODEX_HOME` isolates the login from the live
/// `~/.codex` session; the caller owns stdio wiring and cancellation.
pub fn login_command(codex_home: &std::path::Path) -> Result<Command, HarnessError> {
    let exe = CodexHarness::new().resolve_executable()?;
    let mut cmd = Command::new(&exe);
    crate::compose_child_path(&mut cmd, &exe);
    cmd.arg("login").env("CODEX_HOME", codex_home);
    Ok(cmd)
}

/// The Codex harness. Construct with [`CodexHarness::new`]; tests point it at a
/// fake app server with [`CodexHarness::with_executable`].
pub struct CodexHarness {
    models_cache: crate::catalog::Catalog,
    executable: Option<PathBuf>,
    /// The version of a fixed `executable`, as whoever fixed it knows it.
    pub(crate) codex_version: Option<semver::Version>,
    /// Grace between `turn/interrupt` and SIGTERM.
    interrupt_grace: Duration,
    /// Grace between SIGTERM and SIGKILL.
    kill_grace: Duration,
    /// How long a turn stop the app-server does not end is waited for
    /// before the turn ends stopped and the app-server is retired (see
    /// [`DEFAULT_STOP_DEADLINE`]).
    stop_deadline: Duration,
    /// The mid-turn watchdog's bounds (see [`crate::watchdog`]), under the
    /// process environment's overrides.
    watchdog: WatchdogConfig,
    /// Environment the short-lived discovery probes (`model/list`,
    /// `skills/list`) are given, as a run's [`RunRequest::env`] is: a
    /// composed driver's isolated home ([`crate::codex_security`]). Empty
    /// for Codex itself.
    probe_env: std::collections::BTreeMap<String, String>,
    /// Who its approvals, questions and errors name ([`ASKER`]): a composed
    /// driver's own name ([`crate::codex_security`]).
    asker: &'static str,
    /// Which thread each of this harness's sessions has open, held until
    /// its app-server is reaped ([`writers`]).
    writers: writers::Writers,
    /// How long a resume waits for a thread's earlier runtime to let go of
    /// it (see [`DEFAULT_WRITER_WAIT`]).
    writer_wait: Duration,
}

/// The harness's display name, as the registry's descriptor has it.
const CODEX_NAME: &str = "Codex";

/// Codex by the name Pill shows it by: who asks, in an approval or a question
/// a person answers ("ChatGPT wants to run `cargo test`. Allow it?"), and who
/// a run's errors name ("ChatGPT stopped responding for 10 min, …").
const ASKER: &str = "ChatGPT";

/// How long a turn stop (`TurnControl::stop_turn`) may go without the
/// stopped turn's end (`turn/completed`, failed or aborted): then the turn
/// ends stopped and the app-server is retired; the next message resumes the
/// thread in a fresh one. Under the engine's own 5 s settle for a stop in
/// place, so the engine never has to tear the runtime down itself.
pub const DEFAULT_STOP_DEADLINE: Duration = Duration::from_secs(4);

impl Default for CodexHarness {
    fn default() -> Self {
        Self {
            models_cache: crate::catalog::Catalog::default(),
            executable: None,
            codex_version: None,
            interrupt_grace: Duration::from_millis(1_500),
            kill_grace: Duration::from_secs(2),
            stop_deadline: DEFAULT_STOP_DEADLINE,
            watchdog: WatchdogConfig::default(),
            probe_env: std::collections::BTreeMap::new(),
            asker: ASKER,
            writers: writers::Writers::default(),
            writer_wait: DEFAULT_WRITER_WAIT,
        }
    }
}

impl CodexHarness {
    pub fn new() -> Self {
        Self::default()
    }

    /// Use a fixed CLI binary instead of PATH/known-location resolution.
    pub fn with_executable(mut self, path: impl Into<PathBuf>) -> Self {
        self.executable = Some(path.into());
        self
    }

    /// The version of the Codex [`Self::with_executable`] fixed, which is never
    /// asked for it. Of one not known, auto-accept edits asks before every edit.
    pub fn with_codex_version(mut self, version: Option<semver::Version>) -> Self {
        self.codex_version = version;
        self
    }

    /// Tune the interrupt→SIGTERM→SIGKILL escalation timing.
    pub fn with_graces(mut self, interrupt_grace: Duration, kill_grace: Duration) -> Self {
        self.interrupt_grace = interrupt_grace;
        self.kill_grace = kill_grace;
        self
    }

    /// Tune how long a resume waits for the thread's earlier runtime to
    /// let go of it (see [`DEFAULT_WRITER_WAIT`]).
    pub fn with_writer_wait(mut self, writer_wait: Duration) -> Self {
        self.writer_wait = writer_wait;
        self
    }

    /// The catalog a run clamps its effort with ([`clamp_to_model`]): the
    /// last good `model/list` for this sign-in of `exe` (the run's resolved
    /// binary), never waited on, else the curated fallback. Never runs
    /// `<exe> --version`: a cold cache, or a version not already cached
    /// (always so for a fixed test executable no discovery has probed),
    /// takes the fallback, so a run's start never forks on a Tokio worker.
    pub(crate) fn effort_catalog(&self, exe: &Path) -> Vec<Model> {
        if !self.models_cache.is_warm() {
            return static_models();
        }
        crate::model_context::cached_context(self.id(), exe, &self.probe_home_files())
            .ok()
            .flatten()
            .and_then(|context| self.models_cache.cached_for(context.key()))
            .unwrap_or_else(static_models)
    }

    /// A composed driver's own sign-in files ([`Self::probe_env`]'s
    /// `CODEX_HOME`), which key its catalog as well as Codex's.
    fn probe_home_files(&self) -> Vec<PathBuf> {
        self.probe_env
            .get("CODEX_HOME")
            .map(|home| vec![Path::new(home).join("auth.json"), Path::new(home).join("config.toml")])
            .unwrap_or_default()
    }

    /// Tune how long a turn stop the app-server does not end is waited for
    /// (see [`DEFAULT_STOP_DEADLINE`]).
    pub fn with_stop_deadline(mut self, stop_deadline: Duration) -> Self {
        self.stop_deadline = stop_deadline;
        self
    }

    /// Bound a turn's silence (see `crate::watchdog`): every tier derived
    /// from `bound`; `None` turns the watchdog off. The
    /// `ZERON_HARNESS_*_MS` overrides still win.
    pub fn with_turn_silence(mut self, bound: Option<Duration>) -> Self {
        self.watchdog = WatchdogConfig::from_idle(bound);
        self
    }

    /// Set every tier of the turn watchdog (see `crate::watchdog`).
    pub fn with_turn_watchdog(mut self, config: WatchdogConfig) -> Self {
        self.watchdog = config;
        self
    }

    /// Set the turn watchdog's keepalive-only (stalled) bound alone.
    pub fn with_stalled_timeout(mut self, bound: Option<Duration>) -> Self {
        self.watchdog = self.watchdog.with_stalled(bound);
        self
    }

    /// The environment discovery probes run with ([`Self::probe_env`]):
    /// a composed driver's home, its PATH ahead and scrubbed names
    /// ([`crate::apply_run_env`]).
    pub(crate) fn with_probe_env(mut self, env: std::collections::BTreeMap<String, String>) -> Self {
        self.probe_env = env;
        self
    }

    /// Ask, and say what went wrong, in `asker`'s name (see [`ASKER`]).
    pub(crate) fn with_asker(mut self, asker: &'static str) -> Self {
        self.asker = asker;
        self
    }

    /// A discovery probe's `codex app-server` command: the executable's
    /// PATH (with [`crate::PATH_AHEAD_ENV`]'s folders first) and
    /// [`Self::probe_env`].
    fn probe_command(&self, exe: &Path) -> Command {
        let mut cmd = Command::new(exe);
        cmd.arg("app-server");
        crate::compose_child_path_ahead(&mut cmd, exe, &crate::path_ahead(&self.probe_env));
        crate::apply_run_env(&mut cmd, &self.probe_env);
        cmd
    }

    fn resolve_executable(&self) -> Result<PathBuf, HarnessError> {
        if let Some(p) = &self.executable {
            return crate::executable::validate_native_override(p);
        }
        if let Some(p) = std::env::var_os("CODEX_EXECUTABLE")
            && !p.is_empty()
        {
            return crate::executable::validate_native_override(&PathBuf::from(p));
        }
        resolve_codex_executable().ok_or_else(|| {
            HarnessError::NotInstalled(
                "codex (searched PATH, the login shell's PATH, ~/.local/bin, \
                 ~/.codex/bin, ~/.npm-global/bin, /opt/homebrew/bin, /usr/local/bin, \
                 and fnm/nvm/volta/pnpm/bun install dirs; Windows also checks USERPROFILE \
                 and explicit NVM_SYMLINK/VOLTA_HOME/PNPM_HOME; set CODEX_EXECUTABLE \
                 to override)"
                    .into(),
            )
        })
    }

    /// Short-lived discovery probe: a `codex app-server` handshake followed by
    /// `skills/list` — the only invocable-listing method the 0.146.x wire has
    /// (custom `~/.codex/prompts` are NOT exposed; the TUI-only built-ins
    /// aren't either). Preserve each skill's path and project context;
    /// skills are separate from the slash-command catalog.
    async fn discover_skills(&self, cwd: Option<&std::path::Path>) -> Result<Value, HarnessError> {
        let exe = self.resolve_executable()?;
        let mut cmd = self.probe_command(&exe);
        if let Some(cwd) = cwd {
            cmd.current_dir(cwd);
        }
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        let mut child = crate::process::spawn_agent(&mut cmd).map_err(|e| {
            crate::executable::spawn_error(e, cwd, || crate::executable::binary_hint(&exe))
        })?;
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            shutdown_child(&mut child, self.kill_grace).await;
            return Err(HarnessError::Protocol("codex child has no stdio".into()));
        };
        // The receiver must stay alive for the client's reader loop; agent →
        // client traffic during the probe is ignored.
        let (client, _incoming) = RpcClient::new(stdin, stdout);
        let discovery = async {
            client
                .request(
                    "initialize",
                    json!({
                        "clientInfo": {
                            "name": "zeron-native",
                            "title": "Pill",
                            "version": env!("CARGO_PKG_VERSION"),
                        },
                        "capabilities": { "experimentalApi": true },
                    }),
                )
                .await?;
            client.notify("initialized", None);
            let params = cwd
                .map(|cwd| json!({ "cwds": [cwd], "forceReload": true }))
                .unwrap_or_else(|| json!({}));
            let skills = client.request("skills/list", params).await?;
            Ok::<Value, HarnessError>(skills)
        };
        let result = tokio::time::timeout(Duration::from_secs(10), discovery).await;
        client.close_stdin_for_teardown();
        shutdown_child(&mut child, self.kill_grace).await;
        match result {
            Ok(inner) => inner,
            Err(_) => Err(HarnessError::Protocol("command discovery timed out".into())),
        }
    }

    /// Short-lived live catalog probe. `model/list` is paginated and already
    /// applies the signed-in account's rollout/visibility policy, so hidden or
    /// unavailable models (including staged Astra rollouts) never leak into a
    /// successful picker response.
    async fn discover_models(&self) -> Result<Vec<Model>, HarnessError> {
        let exe = self.resolve_executable()?;
        let mut cmd = self.probe_command(&exe);
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        let mut child = crate::process::spawn_agent(&mut cmd).map_err(|e| {
            crate::executable::spawn_error(e, None, || crate::executable::binary_hint(&exe))
        })?;
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            shutdown_child(&mut child, self.kill_grace).await;
            return Err(HarnessError::Protocol("codex child has no stdio".into()));
        };
        let (client, _incoming) = RpcClient::new(stdin, stdout);
        let discovery = async {
            client
                .request(
                    "initialize",
                    json!({
                        "clientInfo": {
                            "name": "zeron-native",
                            "title": "Pill",
                            "version": env!("CARGO_PKG_VERSION"),
                        },
                        "capabilities": { "experimentalApi": true },
                    }),
                )
                .await?;
            client.notify("initialized", None);

            let mut models = Vec::new();
            let mut model_ids = HashSet::new();
            let mut seen_cursors = HashSet::new();
            let mut cursor: Option<String> = None;
            let mut default_model_id: Option<String> = None;
            loop {
                let mut params = json!({ "limit": 20, "includeHidden": false });
                if let Some(cursor) = cursor.as_deref() {
                    params["cursor"] = Value::String(cursor.to_owned());
                }
                let page = client.request("model/list", params).await?;
                if legacy_model_page(&page) {
                    tracing::warn!(binary_path = %exe.display(), binary_version = ?crate::executable::binary_version(&exe), "Model discovery response lacks hidden flags; CLI may be outdated");
                }
                let (page_models, next_cursor) = parse_model_list_page(&page);
                for (model, is_default) in page_models {
                    if model_ids.insert(model.id.clone()) {
                        if is_default && default_model_id.is_none() {
                            default_model_id = Some(model.id.clone());
                        }
                        models.push(model);
                    }
                }
                let Some(next) = next_cursor.filter(|next| !next.is_empty()) else {
                    break;
                };
                if !seen_cursors.insert(next.clone()) {
                    break;
                }
                cursor = Some(next);
            }

            if let Some(default_id) = default_model_id
                && let Some(index) = models.iter().position(|model| model.id == default_id)
                && index != 0
            {
                let default_model = models.remove(index);
                models.insert(0, default_model);
            }
            if models.is_empty() {
                return Err(crate::CatalogFailure {
                    code: crate::CatalogFailureCode::Failed,
                    message: "Codex returned an empty model catalog".into(),
                }
                .into());
            }
            Ok::<Vec<Model>, HarnessError>(models)
        };
        let result = tokio::time::timeout(Duration::from_secs(10), discovery).await;
        client.close_stdin_for_teardown();
        shutdown_child(&mut child, self.kill_grace).await;
        match result {
            Ok(inner) => inner,
            Err(_) => Err(HarnessError::Protocol("model discovery timed out".into())),
        }
    }
}

/// The `serviceTier` a request runs with; "default" (Standard) is omitted.
fn service_tier(request: &RunRequest) -> Option<String> {
    request
        .model_options
        .get("serviceTier")
        .and_then(Value::as_str)
        .filter(|t| *t != "default")
        .map(str::to_owned)
}

/// A run that may not change files: its request's sandbox is
/// [`SandboxLevel::ReadOnly`] (a pill thread whose role only reads, a side
/// chat under a read-only ceiling). Held in every access mode
/// ([`permissions`]).
fn read_only(request: &RunRequest) -> bool {
    request.sandbox == SandboxLevel::ReadOnly
}

/// What a request may do without asking: `auto_approve` still means full
/// access.
fn run_access(request: &RunRequest) -> AccessMode {
    if request.auto_approve {
        AccessMode::FullAccess
    } else {
        request.access
    }
}

/// The approval policy and sandbox a run's thread and turns get. Full access
/// is codex's `--dangerously-bypass-approvals-and-sandbox`, as every run was
/// before modes; auto-accept edits writes the workspace and, like
/// supervised, is `"untrusted"`: Codex 0.179 asks before every command, and
/// the driver answers for the person on plain reads alone
/// ([`plain_read`]). (Under `"on-request"` a sandboxed `rm -rf` or
/// `git push` would run unasked, and an exec-policy rule that allows a
/// command takes it out of the sandbox.)
/// A title run never asks and never writes, whatever its chat's mode.
/// Auto writes the workspace and asks on request, and its requests go to
/// codex's auto-review rather than the person ([`approvals_reviewer`]).
/// A read-only run ([`read_only`]) stays in codex's `read-only` sandbox
/// whatever its mode: full access never asks (a command that would write
/// fails in the sandbox and is never escalated), every other mode asks
/// the person as Supervised does (and, but for Auto, lets the same plain
/// reads through).
fn permissions(access: AccessMode, read_only: bool, title_only: bool) -> (&'static str, SandboxLevel) {
    match access {
        _ if title_only => ("never", SandboxLevel::ReadOnly),
        AccessMode::FullAccess if read_only => ("never", SandboxLevel::ReadOnly),
        _ if read_only => ("untrusted", SandboxLevel::ReadOnly),
        AccessMode::FullAccess => ("never", SandboxLevel::DangerFullAccess),
        AccessMode::Auto => ("on-request", SandboxLevel::WorkspaceWrite),
        AccessMode::AutoAcceptEdits => ("untrusted", SandboxLevel::WorkspaceWrite),
        AccessMode::Supervised => ("untrusted", SandboxLevel::ReadOnly),
    }
}

/// The approval policy and sandbox `request`'s thread and turns get: its
/// access mode's ([`permissions`]), but a read-only consult's (`consult`, as
/// [`CodexHarness::run_with_mode`] read it) are `never` + `read-only`
/// whatever its mode. Nobody answers a consult (the driver declines every
/// ask, [`decline_server_request`], as the host would),
/// and under `untrusted` Codex 0.179 asks before every command, a plain
/// `cat` or `ls` too, so each read would be refused. Under `never` a command
/// runs in the `read-only` sandbox (no writes, no network) and one it blocks
/// fails there, never escalated.
fn run_permissions(request: &RunRequest, title_only: bool, consult: bool) -> (&'static str, SandboxLevel) {
    if consult {
        return ("never", SandboxLevel::ReadOnly);
    }
    permissions(run_access(request), read_only(request), title_only)
}

/// Who answers a run's approval requests: codex's auto-review in Auto (it
/// escalates what it won't decide), the person in the other asking modes
/// and in a read-only run's Auto, and nobody to name in full access or a
/// title run (they never ask). A read-only consult never asks either
/// ([`run_permissions`]), but in an asking mode still names the person, so a
/// configured AI reviewer never stands in.
fn approvals_reviewer(access: AccessMode, read_only: bool, title_only: bool) -> Option<&'static str> {
    match access {
        _ if title_only => None,
        AccessMode::FullAccess => None,
        AccessMode::Auto if !read_only => Some("auto_review"),
        AccessMode::Auto => Some("user"),
        AccessMode::Supervised | AccessMode::AutoAcceptEdits => Some("user"),
    }
}

/// `turn/start`'s `collaborationMode` (`plan` or `default`). Its settings
/// take precedence over the turn's model and effort, so they repeat them;
/// a null `developer_instructions` keeps the mode's built-in ones (0.164.0
/// schema).
fn collaboration_mode(plan: bool, model: &str, effort: Option<&str>) -> Value {
    json!({
        "mode": if plan { "plan" } else { "default" },
        "settings": {
            "model": model,
            "reasoning_effort": effort,
            "developer_instructions": null,
        },
    })
}

fn reasoning_level(value: &str) -> Option<ReasoningLevel> {
    Some(match value {
        "minimal" => ReasoningLevel::Minimal,
        "low" => ReasoningLevel::Low,
        "medium" => ReasoningLevel::Medium,
        "high" => ReasoningLevel::High,
        "xhigh" => ReasoningLevel::XHigh,
        "max" => ReasoningLevel::Max,
        "ultra" => ReasoningLevel::Ultra,
        "persistent" => ReasoningLevel::Persistent,
        "ultracode" => ReasoningLevel::Ultracode,
        "ultrathink" => ReasoningLevel::Ultrathink,
        _ => return None,
    })
}

/// Codex accepts both names, but Zeron has historically persisted `fast`.
/// Normalize the app server's `priority` id so live and fallback catalogs do
/// not produce two different settings for the same tier.
fn normalized_service_tier(value: &str) -> &str {
    match value {
        "priority" => "fast",
        other => other,
    }
}

fn service_tier_label(value: &str) -> String {
    match value {
        "fast" | "priority" => "Fast".into(),
        "flex" => "Flex".into(),
        "ultrafast" => "Ultra Fast".into(),
        other => other.to_owned(),
    }
}

fn model_service_tier(item: &Value) -> Option<ModelOption> {
    let mut choices = vec![ModelOptionChoice {
        id: "default".into(),
        label: "Standard".into(),
    }];
    let mut seen = HashSet::from(["default".to_owned()]);
    for tier in item
        .get("serviceTiers")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
    {
        let Some(wire_id) = tier.get("id").and_then(Value::as_str) else {
            continue;
        };
        let id = normalized_service_tier(wire_id).to_owned();
        if !seen.insert(id.clone()) {
            continue;
        }
        let label = tier
            .get("name")
            .and_then(Value::as_str)
            .filter(|name| !name.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| service_tier_label(wire_id));
        choices.push(ModelOptionChoice { id, label });
    }
    for tier in item
        .get("additionalSpeedTiers")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
    {
        let Some(wire_id) = tier.as_str() else {
            continue;
        };
        let id = normalized_service_tier(wire_id).to_owned();
        if seen.insert(id.clone()) {
            choices.push(ModelOptionChoice {
                id,
                label: service_tier_label(wire_id),
            });
        }
    }
    if choices.len() == 1 {
        return None;
    }
    let default_choice = item
        .get("defaultServiceTier")
        .and_then(Value::as_str)
        .map(normalized_service_tier)
        .filter(|id| seen.contains(*id))
        .unwrap_or("default")
        .to_owned();
    Some(ModelOption {
        id: "serviceTier".into(),
        label: "Service Tier".into(),
        choices,
        default_choice,
    })
}

fn legacy_model_page(page: &Value) -> bool {
    page.get("data")
        .and_then(Value::as_array)
        .is_some_and(|items| {
            !items.is_empty() && items.iter().all(|item| item.get("hidden").is_none())
        })
}

/// Parse one `model/list` page. Unknown future reasoning levels are ignored
/// independently instead of invalidating the complete catalog.
fn parse_model_list_page(result: &Value) -> (Vec<(Model, bool)>, Option<String>) {
    let mut models = Vec::new();
    for item in result
        .get("data")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
    {
        if item.get("hidden").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        let Some(id) = item
            .get("model")
            .and_then(Value::as_str)
            .or_else(|| item.get("id").and_then(Value::as_str))
            .map(str::trim)
            .filter(|id| !id.is_empty())
        else {
            continue;
        };
        let label = item
            .get("displayName")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|label| !label.is_empty())
            .unwrap_or(id)
            .to_owned();
        let description = item
            .get("description")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|description| !description.is_empty())
            .map(str::to_owned);
        let description = match item
            .get("upgrade")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())
        {
            Some(upgrade) => Some(format!(
                "{}(upgrade: {upgrade})",
                description.map(|d| format!("{d} ")).unwrap_or_default()
            )),
            None => description,
        };
        let reasoning_levels = item
            .get("supportedReasoningEfforts")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|effort| {
                effort
                    .get("reasoningEffort")
                    .and_then(Value::as_str)
                    .or_else(|| effort.as_str())
                    .and_then(reasoning_level)
            })
            .collect();
        let options = model_service_tier(item).into_iter().collect();
        models.push((
            Model {
                default: false,
                id: id.to_owned(),
                label,
                provider: None,
                description,
                reasoning_levels,
                options,
            },
            item.get("isDefault").and_then(Value::as_bool) == Some(true),
        ));
    }
    let next_cursor = result
        .get("nextCursor")
        .and_then(Value::as_str)
        .map(str::to_owned);
    (models, next_cursor)
}

/// `skills/list` result → typed skills. Keep distinct paths for duplicate names.
/// Identical name/path pairs are deduplicated across cwd groups. The interface's
/// shortDescription is picker-sized; the model-facing description is a fallback.
fn parse_skills(result: &Value) -> Vec<zeron_proto::invocation::Skill> {
    let mut seen = HashSet::new();
    result
        .get("data")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .flat_map(|group| {
            group
                .get("skills")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
        })
        .filter_map(|skill| {
            let name = skill.get("name")?.as_str()?;
            let path = skill.get("path")?.as_str()?;
            if !zeron_proto::invocation::valid_invocation_name(name)
                || !zeron_proto::invocation::valid_skill_path(path)
                || !seen.insert((name.to_owned(), path.to_owned()))
            {
                return None;
            }
            Some(zeron_proto::invocation::Skill {
                command: None,
                name: name.to_owned(),
                path: path.to_owned(),
                description: skill
                    .pointer("/interface/shortDescription")
                    .and_then(Value::as_str)
                    .or_else(|| skill.get("description").and_then(Value::as_str))
                    .unwrap_or_default()
                    .to_owned(),
                enabled: skill
                    .get("enabled")
                    .and_then(Value::as_bool)
                    .unwrap_or(true),
            })
        })
        .collect()
}

#[async_trait]
impl Harness for CodexHarness {
    fn id(&self) -> HarnessId {
        HarnessId::Codex
    }
    fn display_name(&self) -> &str {
        // "Codex" (not "Codex CLI") — comet composer/defaults.ts
        // HARNESS_LABEL; must also match the registry's lazy descriptor so
        // the catalog entry doesn't change after the first resolve.
        CODEX_NAME
    }
    fn supports_steering(&self) -> bool {
        true
    }
    /// Native `turn/steer` injects into the active turn; a steer that misses
    /// the turn falls back to a follow-up `turn/start` on the same thread.
    fn steering_mode(&self) -> SteeringMode {
        SteeringMode::StepBoundary
    }
    fn reasoning_levels(&self) -> &[ReasoningLevel] {
        REASONING_LEVELS
    }
    fn installed(&self) -> bool {
        self.resolve_executable().is_ok()
    }
    fn executable_path(&self) -> Option<PathBuf> {
        self.resolve_executable().ok()
    }
    /// Done is the CLI's own terminal frame, for wake turns too.
    fn deterministic_turn_end(&self) -> bool {
        true
    }
    /// `turn/interrupt` ends the turn; the app-server and its thread — child
    /// agent threads included — stay up for the next `turn/start`.
    fn stops_turn_in_place(&self) -> bool {
        true
    }
    /// Supervised asks before every edit and every command but a plain read
    /// ([`plain_read`]); auto-accept edits asks before the same commands,
    /// inside the workspace sandbox too, and accepts edits.
    fn access_modes(&self) -> &[AccessMode] {
        &AccessMode::WITH_AUTO
    }
    /// A read-only run stays in codex's `read-only` sandbox in every mode
    /// ([`permissions`]): full access never asks and never escalates.
    fn holds_read_only(&self) -> bool {
        true
    }
    /// Codex's own `plan` collaboration mode.
    fn supports_plan(&self) -> bool {
        true
    }
    /// What the app-server launch and its turns read: the sandbox follows
    /// the access mode and the request's read-only level ([`permissions`]),
    /// and `serviceTier` is the only model option used. A read-only request
    /// is never routed as is to a runtime launched for one that may write
    /// (it would keep that one's `danger-full-access` turns): it goes in
    /// place, its turns then naming `read-only`.
    fn same_runtime(&self, live: &RunRequest, next: &RunRequest) -> bool {
        live.cwd == next.cwd
            && live.model == next.model
            && to_effort(live.reasoning) == to_effort(next.reasoning)
            && service_tier(live) == service_tier(next)
            && run_access(live) == run_access(next)
            && read_only(live) == read_only(next)
            // A read-only consult's tools are its thread's, set as it starts.
            && is_read_only_consult(live) == is_read_only_consult(next)
            && live.plan == next.plan
            // Roots of skills set once, as the app-server starts.
            && crate::extra_skill_dirs(live) == crate::extra_skill_dirs(next)
    }
    /// `turn/start` carries model, effort, service tier, approval policy,
    /// sandbox and collaboration mode, and each sticks for later turns — so
    /// a change applies from the next turn without a new app-server.
    /// Clearing a model, effort or tier back to the default cannot be
    /// expressed that way (an omitted parameter keeps the previous value).
    fn reconfigures_in_place(&self, live: &RunRequest, next: &RunRequest) -> bool {
        live.cwd == next.cwd
            // Never a read-only consult into another run's thread, or back.
            && is_read_only_consult(live) == is_read_only_consult(next)
            && (next.model.is_some() || live.model.is_none())
            && (to_effort(next.reasoning).is_some() || to_effort(live.reasoning).is_none())
            && (service_tier(next).is_some() || service_tier(live).is_none())
            && crate::extra_skill_dirs(live) == crate::extra_skill_dirs(next)
    }

    /// The signed-in account's visible `model/list` is authoritative. A
    /// curated snapshot keeps the picker operational when the experimental
    /// discovery call is unavailable and no last-good catalog exists. Explicit
    /// picker refreshes bypass cooldowns while overlapping callers coalesce.
    /// Keyed on the sign-in discovery runs with: a composed driver's own
    /// home ([`Self::probe_env`]'s `CODEX_HOME`) as well as Codex's.
    fn model_context(&self) -> Result<Option<crate::ModelContext>, HarnessError> {
        crate::model_context::context(self.id(), &self.resolve_executable()?, &self.probe_home_files()).map(Some)
    }
    fn fallback_models(&self) -> Vec<Model> {
        static_models()
    }
    async fn model_catalog(&self, force: bool) -> Result<crate::ModelCatalog, HarnessError> {
        self.model_context()?.unwrap().log();
        self.models_cache
            .get_with(
                force,
                || self.model_context().map(|c| c.unwrap().key()),
                || self.discover_models(),
            )
            .await
    }
    async fn models(&self) -> Result<Vec<Model>, HarnessError> {
        self.resolve_executable()?;
        match self.model_catalog(false).await {
            Ok(catalog) => Ok(catalog.models),
            Err(error) if !crate::CatalogFailure::classify(&error).allows_stale() => Err(error),
            Err(error) => {
                tracing::warn!(%error, source = "static", "Model discovery failed");
                Ok(self.fallback_models())
            }
        }
    }

    async fn skills(
        &self,
        cwd: &std::path::Path,
    ) -> Result<Option<Vec<zeron_proto::invocation::Skill>>, HarnessError> {
        self.discover_skills(Some(cwd))
            .await
            .map(|value| Some(parse_skills(&value)))
    }

    async fn commands(&self) -> Result<Vec<SlashCommand>, HarnessError> {
        Ok(vec![
            SlashCommand {
                name: "compact".into(),
                description: "Compact this conversation's context".into(),
                input_hint: None,
            },
            SlashCommand {
                name: "review".into(),
                description: "Review uncommitted changes, or supply review instructions".into(),
                input_hint: Some("optional instructions".into()),
            },
        ])
    }

    async fn run(
        &self,
        request: RunRequest,
        controls: RunControls,
    ) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
        // A host's system job runs bare, like a title, with its own
        // instructions (see [`bare_thread_params`]).
        if request.bare_system_prompt.is_some() {
            return self.run_title(request, controls).await;
        }
        self.run_with_mode(request, controls, false, false).await
    }

    async fn start_idle(
        &self,
        request: RunRequest,
        controls: RunControls,
    ) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
        // An idle runtime is an ordinary one: a system job never starts as one.
        if request.bare_system_prompt.is_some() {
            return Err(HarnessError::Protocol(
                "Codex cannot start a bare system job idle: it runs as one turn".into(),
            ));
        }
        self.run_with_mode(request, controls, false, true).await
    }

    /// A bare run: a title, or (with `bare_system_prompt`) a host's system
    /// job. An ephemeral thread with its instructions and no tools, MCP
    /// servers, project docs or approvals (every request is declined).
    async fn run_title(
        &self,
        mut request: RunRequest,
        controls: RunControls,
    ) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
        // A warm consult's turn resumes the thread its own home keeps.
        let keep = keeps_session(&request);
        crate::strip_for_bare_run_keeping(&mut request, keep);
        // Its policy never asks; anything that still would is declined.
        request.access = AccessMode::Supervised;
        self.run_with_mode(request, controls, true, false).await
    }

    /// A host's system job's `codex app-server` started now, bare, as
    /// [`Self::run_title`] would start it, up to its ephemeral thread: the
    /// handshake, every MCP server off and checked off, `thread/start` with
    /// the job's instructions and no tools. No `turn/start`: nothing reaches
    /// the model until [`CodexStandby`] is asked. Only a bare system job.
    async fn open_bare(&self, mut request: RunRequest) -> Result<Option<Box<dyn crate::BareStandby>>, HarnessError> {
        if request.bare_system_prompt.is_none() {
            return Ok(None);
        }
        crate::strip_for_bare_run(&mut request);
        request.access = AccessMode::Supervised;
        request.prompt.clear();
        let exe = plain_executable(self.resolve_executable()?.canonicalize().map_err(HarnessError::Io)?);
        if self.executable.is_none() {
            let probe = exe.clone();
            let version = tokio::task::spawn_blocking(move || crate::executable::binary_version(&probe)).await.ok().flatten();
            check_codex_version(version.as_ref())?;
        }
        request.sandbox = permissions(run_access(&request), read_only(&request), true).1;
        let AppServer { mut child, client, incoming, stderr_tail } = spawn_app_server(&exe, &request)?;
        let effort_catalog = self.effort_catalog(&exe);
        let ready = match tokio::time::timeout(STANDBY_SETUP, bare_thread(&client, &request)).await {
            Ok(Ok(ready)) => ready,
            Ok(Err(e)) => {
                let error = setup_failure(e, &client, &mut child, &stderr_tail).await;
                client.close_stdin_for_teardown();
                shutdown_child(&mut child, self.kill_grace).await;
                return Err(HarnessError::Protocol(error));
            }
            Err(_) => {
                client.close_stdin_for_teardown();
                shutdown_child(&mut child, self.kill_grace).await;
                return Err(HarnessError::Protocol(format!(
                    "Codex's bare thread was not ready within {}s",
                    STANDBY_SETUP.as_secs()
                )));
            }
        };
        Ok(Some(Box::new(CodexStandby {
            inner: std::sync::Mutex::new(Some(CodexReady {
                exe,
                request,
                server: AppServer { child, client, incoming, stderr_tail },
                thread: ready,
                interrupt_grace: self.interrupt_grace,
                kill_grace: self.kill_grace,
                stop_deadline: self.stop_deadline,
                watchdog: self.watchdog,
                lease: None,
                effort_catalog,
                writers: self.writers.clone(),
                writer_wait: self.writer_wait,
            })),
        })))
    }
}

/// How long a standby's app-server may take to start its bare thread.
const STANDBY_SETUP: Duration = Duration::from_secs(60);

/// A bare thread started on an app-server, its turn not yet started.
struct ReadyThread {
    thread_id: String,
    children: subagents::Subagents,
    voice_context: realtime::ThreadContext,
    thread_mode: ThreadMode,
}

/// The handshake and a bare thread on a fresh app-server, as a bare run's
/// session makes them ([`run_session`]): `initialize` (again without the
/// notification opt-outs where an older app-server refuses them), every
/// configured MCP server switched off and checked off, and `thread/start`
/// with the job's instructions, ephemeral, with no tools.
async fn bare_thread(client: &RpcClient, request: &RunRequest) -> Result<ReadyThread, HarnessError> {
    if let Err(e) = client.request("initialize", initialize_params(true)).await {
        if client.is_closed() {
            return Err(e);
        }
        client.request("initialize", initialize_params(false)).await?;
    }
    client.notify("initialized", None);
    let mut start_params = thread_start_params(request, true, false);
    let config = read_config(client, &request.cwd).await?;
    start_params
        .get_mut("config")
        .and_then(Value::as_object_mut)
        .expect("a bare thread has config overrides")
        .extend(mcp_servers_off(&config, LockedJob::Bare)?);
    let thread = client.request("thread/start", Value::Object(start_params)).await?;
    let thread_id = thread["thread"]["id"].as_str().unwrap_or("").to_owned();
    // Before any turn: not one MCP server of the thread's is on.
    ensure_no_live_mcp(client, &thread_id, LockedJob::Bare).await?;
    let mut children = subagents::Subagents::new(thread_id.clone());
    children.restore(&thread["thread"]);
    let voice_context = realtime::ThreadContext {
        cwd: thread["cwd"].as_str().unwrap_or(&request.cwd).to_owned(),
        model_provider: thread["modelProvider"].as_str().map(str::to_owned),
    };
    let thread_mode = ThreadMode {
        model: thread["model"].as_str().unwrap_or_default().to_owned(),
        effort: thread["reasoningEffort"].as_str().map(str::to_owned),
        plan: thread.pointer("/collaborationMode/mode") == Some(&json!("plan")),
    };
    Ok(ReadyThread { thread_id, children, voice_context, thread_mode })
}

/// Codex's [`crate::BareStandby`]: a bare `codex app-server` with its
/// ephemeral thread started ([`bare_thread`]) and no turn. Asked once: the
/// one `turn/start` with the job's input, streamed to its end; the process
/// (and with it the ephemeral thread, never written to disk) goes with the
/// turn. Dropped unasked, it goes at once.
struct CodexStandby {
    inner: std::sync::Mutex<Option<CodexReady>>,
}

struct CodexReady {
    exe: PathBuf,
    request: RunRequest,
    server: AppServer,
    thread: ReadyThread,
    interrupt_grace: Duration,
    kill_grace: Duration,
    stop_deadline: Duration,
    /// The mid-turn watchdog's bounds, as [`CodexHarness`] has them.
    watchdog: WatchdogConfig,
    /// Held until its process is reaped ([`crate::BareStandby::hold_lease`]).
    lease: Option<crate::ExecutionLease>,
    /// What its session clamps efforts with and records its thread in, as
    /// [`CodexHarness`] has them.
    effort_catalog: Vec<Model>,
    writers: writers::Writers,
    writer_wait: Duration,
}

impl CodexStandby {
    fn take(&self) -> Option<CodexReady> {
        self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take()
    }
}

#[async_trait]
impl crate::BareStandby for CodexStandby {
    fn is_alive(&self) -> bool {
        let mut inner = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        inner
            .as_mut()
            .is_some_and(|ready| !ready.server.client.is_closed() && matches!(ready.server.child.try_wait(), Ok(None)))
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
        if ready.server.client.is_closed() || !matches!(ready.server.child.try_wait(), Ok(None)) {
            reap_codex_standby(ready);
            return Err(HarnessError::Protocol("the standby's codex app-server had already ended".into()));
        }
        ready.request.prompt = prompt;
        let CodexReady { exe, request, server, thread, interrupt_grace, kill_grace, stop_deadline, watchdog, lease, effort_catalog, writers, writer_wait } = ready;
        // The session holds the lease from here until its process is reaped.
        let mut controls = controls;
        if controls.execution_lease.is_none() {
            controls.execution_lease = lease;
        }
        let AppServer { child, client, incoming, stderr_tail } = server;
        let (event_tx, event_rx) = mpsc::channel::<Result<AgentEvent, HarnessError>>(256);
        tokio::spawn(run_session(Session {
            title_only: true,
            consult: false,
            idle: false,
            prepared: Some(thread),
            executable: exe,
            // A bare run's edits are declined, whatever the version.
            codex_version: None,
            // It asks nobody anything.
            asker: ASKER,
            child,
            client,
            incoming,
            event_tx,
            controls,
            request,
            interrupt_grace,
            kill_grace,
            stop_deadline,
            watchdog,
            stderr_tail,
            effort_catalog,
            writers,
            writer_wait,
        }));
        Ok(crate::ending_at_done(
            futures::stream::unfold(event_rx, |mut rx| async move { rx.recv().await.map(|ev| (ev, rx)) }).boxed(),
        ))
    }
}

impl Drop for CodexStandby {
    fn drop(&mut self) {
        if let Some(ready) = self.take() {
            reap_codex_standby(ready);
        }
    }
}

/// A standby never asked, or found dead: its app-server ended and reaped,
/// off the caller's thread where a runtime is there to run it (killed at
/// once on drop where not).
fn reap_codex_standby(ready: CodexReady) {
    let CodexReady { server, kill_grace, lease, .. } = ready;
    let AppServer { mut child, client, .. } = server;
    match tokio::runtime::Handle::try_current() {
        Ok(handle) => {
            handle.spawn(async move {
                client.close_stdin_for_teardown();
                shutdown_child(&mut child, kill_grace).await;
                // Only now may an update swap the CLI.
                drop(lease);
            });
        }
        Err(_) => {
            client.close_stdin_for_teardown();
            let _ = child.start_kill();
            drop(lease);
        }
    }
}

impl CodexHarness {
    async fn run_with_mode(
        &self,
        mut request: RunRequest,
        controls: RunControls,
        title_only: bool,
        idle: bool,
    ) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
        // A bare run's prompt is data, never a command.
        let native = if title_only {
            None
        } else {
            command_request(self.asker, &request.prompt, "")?
        };
        if native
            .as_ref()
            .is_some_and(|(method, _)| *method == "thread/compact/start")
            && request.resume.is_none()
        {
            return Err(HarnessError::Protocol(format!(
                "/compact needs an existing {} conversation",
                self.asker
            )));
        }
        if native.is_some() && !request.attachments.is_empty() {
            return Err(HarnessError::Protocol(format!(
                "{} commands cannot include attachments; send them in a separate prompt",
                self.asker
            )));
        }
        // Pin the physical release for this process and its voice helper: an
        // installer may move the current symlink while this runtime stays warm.
        let exe = plain_executable(
            crate::run_executable(&request, "CODEX_EXECUTABLE")
                .unwrap_or_else(|| self.resolve_executable())?
                .canonicalize()
                .map_err(HarnessError::Io)?,
        );
        // Cached per binary; a fixed executable is never version-probed.
        let codex_version = if self.executable.is_none() {
            let probe = exe.clone();
            let version =
                tokio::task::spawn_blocking(move || crate::executable::binary_version(&probe))
                    .await
                    .ok()
                    .flatten();
            check_codex_version(version.as_ref())?;
            version
        } else {
            self.codex_version.clone()
        };
        // A read-only consult is read off the request as it came, before its
        // sandbox becomes the access mode's: Supervised makes any run's
        // sandbox `read-only`, and a marked run that may write is no consult.
        let consult = !title_only && is_read_only_consult(&request);
        // A composed driver's overrides that do not read fail the run
        // before anything starts ([`composed_thread_config`]).
        if !title_only && !consult {
            composed_thread_config(&request)?;
        }
        // The sandbox is the access mode's (see [`permissions`]), never the
        // request's own level, but read-only when the request is.
        request.sandbox = permissions(run_access(&request), read_only(&request), title_only).1;
        let AppServer {
            child,
            client,
            incoming,
            stderr_tail,
        } = spawn_app_server(&exe, &request)?;
        // Read of the installed Codex, which its catalog is kept by.
        let effort_catalog = self.effort_catalog(&self.resolve_executable().unwrap_or_else(|_| exe.clone()));
        let (event_tx, event_rx) = mpsc::channel::<Result<AgentEvent, HarnessError>>(256);
        tokio::spawn(run_session(Session {
            title_only,
            consult,
            idle,
            prepared: None,
            executable: exe,
            codex_version,
            asker: self.asker,
            child,
            client,
            incoming,
            event_tx,
            controls,
            request,
            interrupt_grace: self.interrupt_grace,
            kill_grace: self.kill_grace,
            stop_deadline: self.stop_deadline,
            watchdog: self.watchdog,
            stderr_tail,
            effort_catalog,
            writers: self.writers.clone(),
            writer_wait: self.writer_wait,
        }));

        Ok(futures::stream::unfold(event_rx, |mut rx| async move {
            rx.recv().await.map(|ev| (ev, rx))
        })
        .boxed())
    }
}

/// One `codex app-server` process and its wire.
struct AppServer {
    child: Child,
    client: RpcClient,
    incoming: mpsc::Receiver<Incoming>,
    stderr_tail: crate::StderrTail,
}

fn spawn_app_server(exe: &Path, request: &RunRequest) -> Result<AppServer, HarnessError> {
    let mut cmd = Command::new(exe);
    cmd.arg("app-server");
    // A composed driver's bundled tools first ([`crate::PATH_AHEAD_ENV`]).
    crate::compose_child_path_ahead(&mut cmd, exe, &crate::path_ahead(&request.env));
    // Host-resolved credentials (a Cloud device's managed CODEX_HOME,
    // GH_TOKEN, …). Absent on laptops: the CLI's own login is used.
    crate::apply_run_env(&mut cmd, &request.env);
    if !request.cwd.is_empty() {
        cmd.current_dir(&request.cwd);
    }
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    // Its own process group: a command or MCP server the app-server leaves
    // behind (holding stdout open, say) goes with it.
    crate::process::owned::configure(&mut cmd);
    let child = crate::process::spawn_agent(&mut cmd).map_err(|e| {
        let cwd = (!request.cwd.is_empty()).then(|| Path::new(&request.cwd));
        crate::executable::spawn_error(e, cwd, || crate::executable::binary_hint(exe))
    })?;
    let mut child = Child::new(child);
    let stdin = child
        .stdin
        .take()
        .ok_or_else(|| HarnessError::Protocol("codex child has no stdin".into()))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| HarnessError::Protocol("codex child has no stdout".into()))?;
    let stderr_tail = crate::StderrTail::default();
    if let Some(stderr) = child.stderr.take() {
        let tail = stderr_tail.clone();
        tokio::spawn(async move {
            let mut lines = crate::lossy_lines::lossy_lines(stderr);
            while let Ok(Some(line)) = lines.next_line().await {
                tracing::debug!(target: "zeron_harness::codex", "stderr: {line}");
                tail.push(&line);
            }
            // The tail is complete: a crash report need not wait it out.
            tail.close();
        });
    }
    let (client, incoming) = RpcClient::new(stdin, stdout);
    Ok(AppServer {
        child,
        client,
        incoming,
        stderr_tail,
    })
}

/// Waits before relaunching an app-server that died before answering
/// `initialize`: a just-started machine can lose the first launch (a CLI
/// still finishing its install, a cold disk), and nothing has run yet.
const STARTUP_RETRY_DELAYS: [Duration; 3] = [
    Duration::from_secs(1),
    Duration::from_secs(3),
    Duration::from_secs(8),
];

/// High-volume notifications nothing here consumes: the turn's running diff
/// and every patch's output stream. Opting out at `initialize` spares the
/// wire (and the reader) from parsing them only to drop them. Command output
/// is kept: a command that outlives its turn shows its tail.
const OPTED_OUT_NOTIFICATIONS: &[&str] = &["turn/diff/updated", "item/fileChange/outputDelta"];

/// The oldest Codex CLI whose app-server speaks the wire this driver maps:
/// nested `error` notifications, `turn/steer`, child-thread routing (the
/// live captures under `tests/fixtures/codex` start at 0.146.1). An older
/// CLI fails confusingly mid-run instead of saying it needs an update.
const MIN_CODEX_VERSION: semver::Version = semver::Version::new(0, 146, 0);

/// `Err` when `version` is known and older than [`MIN_CODEX_VERSION`]; an
/// unknown version (a wrapper, a dev build) is given the benefit of the doubt.
/// A pre-release counts as its release: `0.146.0-alpha.2` already speaks the
/// wire, though semver orders it before `0.146.0`.
fn check_codex_version(version: Option<&semver::Version>) -> Result<(), HarnessError> {
    let release = version.map(|v| semver::Version::new(v.major, v.minor, v.patch));
    match (version, release) {
        (Some(version), Some(release)) if release < MIN_CODEX_VERSION => {
            Err(HarnessError::Protocol(format!(
                "Codex CLI {version} is too old; update it to {MIN_CODEX_VERSION} or newer \
                 (npm install -g @openai/codex@latest)"
            )))
        }
        _ => Ok(()),
    }
}

fn initialize_params(opt_out: bool) -> Value {
    let mut capabilities = json!({ "experimentalApi": true });
    if opt_out {
        capabilities["optOutNotificationMethods"] = json!(OPTED_OUT_NOTIFICATIONS);
    }
    json!({
        "clientInfo": {
            "name": "zeron-native",
            "title": "Pill",
            "version": env!("CARGO_PKG_VERSION"),
        },
        "capabilities": capabilities,
    })
}

/// A setup request's failure as display text. When the app-server died
/// under it, "exited before responding" says nothing: report its exit
/// status and last stderr lines instead.
async fn setup_failure(
    error: HarnessError,
    client: &RpcClient,
    child: &mut Child,
    stderr_tail: &crate::StderrTail,
) -> String {
    // Only a lost answer: a refusal that arrived before the exit says more.
    if !client.is_closed() || !transport_lost(&error) {
        return error.to_string();
    }
    crash_report(child, stderr_tail).await
}

/// The exited app-server's status and last stderr lines, once its stderr
/// has drained and it has been reaped (each briefly waited for).
async fn crash_report(child: &mut Child, stderr_tail: &crate::StderrTail) -> String {
    stderr_tail.wait_closed().await;
    let status = match tokio::time::timeout(Duration::from_millis(500), child.wait()).await {
        Ok(Ok(status)) => Some(status),
        _ => child.try_wait().ok().flatten(),
    };
    crate::crash_message("codex app-server", status, stderr_tail)
}

/// Tell the app-server the extra roots it reads skills from
/// (`skills/extraRoots/set`, Codex 0.167.1): none named, nothing said. A
/// Codex that does not know the method (an older one), or refuses it, runs
/// on without them, warned of; never a failed run.
async fn set_extra_skill_roots(client: &RpcClient, roots: &[String]) {
    set_extra_skill_roots_within(client, roots, EXTRA_SKILL_ROOTS_WITHIN).await;
}

/// [`set_extra_skill_roots`], waiting for its answer `within` at most.
async fn set_extra_skill_roots_within(client: &RpcClient, roots: &[String], within: Duration) {
    if roots.is_empty() {
        return;
    }
    match tokio::time::timeout(within, client.request("skills/extraRoots/set", json!({ "extraRoots": roots }))).await {
        Ok(Ok(_)) => {}
        Ok(Err(err)) => tracing::warn!(target: "zeron_harness::codex", "the host's folders of skills were not given to Codex (skills/extraRoots/set): {err}"),
        Err(_) => tracing::warn!(target: "zeron_harness::codex", "the host's folders of skills were not given to Codex: skills/extraRoots/set did not answer within {} ms", within.as_millis()),
    }
}

/// How long Codex may take to take the host's folders of skills
/// ([`set_extra_skill_roots`]): the run goes on without them after.
const EXTRA_SKILL_ROOTS_WITHIN: Duration = Duration::from_secs(10);

/// Why a `thread/resume` failure means the conversation is gone for good,
/// in words for the restore notice: no rollout on this machine, one Codex
/// can't read (empty, not UTF-8, unparseable — live, 0.164.0: "failed to
/// read thread: thread-store internal error: …"), a thread id Codex never
/// issued. A fresh thread is the only way forward then. `None` for anything
/// else — a dead process, a config error — which would fail a fresh start
/// too, or lose history needlessly. A bare "not found" is no such sign: an
/// I/O error ("entity not found"), a missing environment variable or helper
/// binary say it too.
fn resume_unrecoverable(error: &HarnessError) -> Option<&'static str> {
    let HarnessError::Protocol(message) = error else {
        return None;
    };
    if transport_lost(error) {
        return None;
    }
    let message = message.to_ascii_lowercase();
    let says = |needles: &[&str]| needles.iter().any(|needle| message.contains(needle));
    if says(&[
        "no rollout",
        "thread not found",
        "session not found",
        "conversation not found",
    ]) {
        Some("it isn't saved on this device")
    } else if says(&["failed to read thread", "rollout at"]) {
        // Only a history that is empty or unreadable as data is gone. One
        // the OS would not hand over (permissions, a lock, a busy disk) is
        // still there for the next message.
        if says(&[
            "os error",
            "permission denied",
            "locked",
            "busy",
            "too many open files",
            "timed out",
        ]) {
            None
        } else if message.contains("is empty") {
            Some("its saved history is empty")
        } else if says(&[
            "valid utf-8",
            "failed to parse",
            "parse error",
            "expected value",
            "eof while parsing",
            "invalid json",
        ]) {
            Some("its saved history couldn't be read")
        } else {
            None
        }
    } else if says(&["invalid session id", "invalid thread id"]) {
        Some("its id isn't recognized")
    } else {
        None
    }
}

/// The note shown when a stored thread can no longer be reopened: ACP's words,
/// with [`resume_unrecoverable`]'s plain reason. No thread id or raw error:
/// those go to the log.
fn restore_notice_for(asker: &str, reason: &str) -> String {
    format!(
        "{asker} couldn't restore the earlier session ({reason}), so this reply starts a new one \
         without the conversation so far"
    )
}

/// `thread/resume`, unarchiving the thread first when Codex reports it
/// archived (the CLI's own archive command, or another client's). A thread
/// another process still writes ([`writers::is_active_writer`]: one this
/// harness did not start, so no [`writers::WriterLease`] was waited for) is
/// asked for again, backing off, for `busy_within` at most; then Codex's
/// refusal fails the run as any other. No other refusal is retried.
async fn resume_thread(client: &RpcClient, params: Value, busy_within: Duration) -> Result<Value, HarnessError> {
    open_thread(client, "thread/resume", params, busy_within).await
}

/// `thread/fork`, as [`resume_thread`] asks for `thread/resume`: unarchiving
/// an archived source first, and asking again, backing off, for
/// `busy_within` at most while another process still writes it.
async fn fork_thread(client: &RpcClient, params: Value, busy_within: Duration) -> Result<Value, HarnessError> {
    open_thread(client, "thread/fork", params, busy_within).await
}

/// One way of opening a stored thread (`method`: `thread/resume` or
/// `thread/fork`, both naming it by `params.threadId`), with
/// [`resume_thread`]'s unarchive and busy-thread backoff.
async fn open_thread(
    client: &RpcClient,
    method: &'static str,
    params: Value,
    busy_within: Duration,
) -> Result<Value, HarnessError> {
    let started = tokio::time::Instant::now();
    let mut backoff = RESUME_BUSY_FIRST_BACKOFF;
    loop {
        match open_thread_once(client, method, params.clone()).await {
            Err(HarnessError::Protocol(message))
                if writers::is_active_writer(&message)
                    && !client.is_closed()
                    && started.elapsed() + backoff <= busy_within =>
            {
                tracing::info!(
                    target: "zeron_harness::codex",
                    "{method}: the thread is still open in another Codex process; asking again in {} ms",
                    backoff.as_millis()
                );
                tokio::time::sleep(backoff).await;
                backoff = (backoff * 2).min(RESUME_BUSY_MAX_BACKOFF);
            }
            other => return other,
        }
    }
}

/// [`resume_thread`]'s backoff while a thread is still open elsewhere.
const RESUME_BUSY_FIRST_BACKOFF: Duration = Duration::from_millis(250);
const RESUME_BUSY_MAX_BACKOFF: Duration = Duration::from_secs(2);

/// How long a resume waits for the thread's earlier runtime to let go of
/// it: this harness's own ([`writers::Writers::acquire`], its teardown
/// taking up to about three kill graces), then any other process's
/// ([`resume_thread`]'s retries), each.
pub const DEFAULT_WRITER_WAIT: Duration = Duration::from_secs(10);

/// One [`open_thread`] request (and the unarchive it may need).
async fn open_thread_once(client: &RpcClient, method: &'static str, params: Value) -> Result<Value, HarnessError> {
    match client.request(method, params.clone()).await {
        Err(HarnessError::Protocol(message)) if message.contains("is archived") => {
            tracing::info!(
                target: "zeron_harness::codex",
                "{method}: thread archived; unarchiving it"
            );
            client
                .request("thread/unarchive", json!({ "threadId": params["threadId"] }))
                .await?;
            client.request(method, params).await
        }
        other => other,
    }
}

/// The effective config (`config/read`, without its layers), read from the
/// run's working folder when it has one so a project layer counts too.
async fn read_config(client: &RpcClient, cwd: &str) -> Result<Value, HarnessError> {
    client
        .request(
            "config/read",
            if cwd.is_empty() {
                json!({"includeLayers": false})
            } else {
                json!({"includeLayers": false, "cwd": cwd})
            },
        )
        .await
}

/// The model provider a `config/read` answer makes new threads use: its
/// `model_provider`, else Codex's default, `openai` (live, 0.179.0).
fn configured_model_provider(config: &Value) -> &str {
    config
        .pointer("/config/model_provider")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("openai")
}

/// The model provider a `thread/resume` (or `thread/fork`) answer says the
/// thread runs on, when it says one.
fn resumed_provider(thread: &Value) -> Option<String> {
    thread["modelProvider"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

/// Whether a `thread/resume` was refused because the thread's model provider
/// has no config here (live, 0.179.0: code -32600, data
/// `{"type":"modelProviderNotConfigured","modelProvider":"pill"}`, "This
/// chat uses model provider “pill”, which is no longer configured. …"). A
/// lost transport is never one.
fn is_model_provider_not_configured(error: &HarnessError) -> bool {
    let HarnessError::Protocol(message) = error else {
        return false;
    };
    if transport_lost(error) {
        return false;
    }
    let message = message.to_ascii_lowercase();
    message.contains("modelprovidernotconfigured")
        || (message.contains("model provider")
            && (message.contains("no longer configured") || message.contains("not configured")))
}

/// `thread/resume` params turned into `thread/fork`'s: the same thread
/// settings (every one is a `ThreadForkParams` field, 0.179.0), from
/// `resume`, onto `target_provider`.
fn fork_params(start_params: &serde_json::Map<String, Value>, resume: &str, target_provider: &str) -> Value {
    let mut p = start_params.clone();
    p.insert("threadId".into(), Value::String(resume.to_owned()));
    p.insert("modelProvider".into(), Value::String(target_provider.to_owned()));
    Value::Object(p)
}

/// A fork is only taken when it is a thread on the provider asked for: a
/// forked thread with no id, or on another provider, fails the run rather
/// than running a turn where this mode's credentials do not reach.
fn verify_forked_thread(forked: &Value, expected_provider: &str) -> Result<(), HarnessError> {
    if forked["thread"]["id"].as_str().is_none_or(str::is_empty) {
        return Err(HarnessError::Protocol(
            "thread/fork: Codex answered without a thread id".into(),
        ));
    }
    match forked["modelProvider"].as_str().map(str::trim) {
        None => Ok(()),
        Some(provider) if provider == expected_provider => Ok(()),
        Some(provider) => Err(HarnessError::Protocol(format!(
            "thread/fork: Codex put the thread on model provider `{provider}`, not this mode's `{expected_provider}`"
        ))),
    }
}

/// `thread/unsubscribe`, letting go of a thread this app-server has loaded
/// before it is forked. Any answer is taken (live, codex-cli 0.179.0:
/// `{"status":"unsubscribed"}`, or `{"status":"notLoaded"}` for a thread it
/// never loaded, both results). A refusal that is not a lost transport (an
/// older app-server's unknown method) is only logged; a lost transport
/// fails the run.
async fn unsubscribe_thread(client: &RpcClient, thread_id: &str) -> Result<(), HarnessError> {
    match client.request("thread/unsubscribe", json!({ "threadId": thread_id })).await {
        Ok(_) => Ok(()),
        Err(e) if transport_lost(&e) || client.is_closed() => Err(e),
        Err(e) => {
            tracing::info!(
                target: "zeron_harness::codex",
                "thread/unsubscribe refused before a fork (going on): {e}"
            );
            Ok(())
        }
    }
}

// ---------------------------------------------------------------------------
// Session
// ---------------------------------------------------------------------------

struct Session {
    executable: PathBuf,
    /// `executable`'s, if it is known.
    codex_version: Option<semver::Version>,
    /// Who its approvals, questions and errors name ([`ASKER`]).
    asker: &'static str,
    title_only: bool,
    /// A read-only consult ([`is_read_only_consult`]), read off the request
    /// as it came, before its sandbox became the access mode's; never a
    /// bare run.
    consult: bool,
    idle: bool,
    /// A bare thread a standby already started on this process
    /// ([`CodexStandby`]): the handshake and `thread/start` are done, and
    /// the session goes straight to its turn.
    prepared: Option<ReadyThread>,
    child: Child,
    client: RpcClient,
    incoming: mpsc::Receiver<Incoming>,
    event_tx: mpsc::Sender<Result<AgentEvent, HarnessError>>,
    controls: RunControls,
    request: RunRequest,
    interrupt_grace: Duration,
    kill_grace: Duration,
    stop_deadline: Duration,
    watchdog: WatchdogConfig,
    /// Rolling stderr tail for the crash message on an unexpected exit.
    stderr_tail: crate::StderrTail,
    /// The models whose ladders each turn's effort is clamped to
    /// ([`clamp_to_model`]).
    effort_catalog: Vec<Model>,
    /// Where the session holds its thread's writer until its app-server is
    /// reaped, and how long a resume waits for an earlier one ([`writers`]).
    writers: writers::Writers,
    writer_wait: Duration,
}

/// Turn-routing state (port of codex.ts's activeTurnId/completedTurnIds): the
/// `turn/start` response and the turn lifecycle notifications are separate
/// app-server messages that may arrive in either order — never revive a turn
/// that `turn/completed` already declared finished.
#[derive(Default)]
struct TurnRouter {
    active: Option<String>,
    /// The app-server announced `active` (`turn/started`). Until then it may
    /// not have registered the turn: `turn/interrupt` answers "no active
    /// turn to interrupt" (live, 0.159.3, an interrupt right after the
    /// `turn/start` response) and the turn would run to its end.
    announced: bool,
    completed: VecDeque<String>,
}

impl TurnRouter {
    fn is_completed(&self, id: &str) -> bool {
        self.completed.iter().any(|c| c == id)
    }

    fn note_started(&mut self, id: String) {
        if id.is_empty() || self.is_completed(&id) {
            return;
        }
        // A replacement `turn/started` is authoritative evidence that a stale
        // active turn is over, even if its completion notification was lost.
        if let Some(prev) = self.active.take()
            && prev != id
        {
            self.remember_completed(prev);
        }
        self.active = Some(id);
        self.announced = true;
    }

    fn note_completed(&mut self, id: &str) {
        if id.is_empty() {
            return;
        }
        self.remember_completed(id.to_owned());
        if self.active.as_deref() == Some(id) {
            self.active = None;
            self.announced = false;
        }
    }

    /// Adopt a turn id from a `turn/start` RESPONSE (the notification is
    /// allowed to beat it). A turn already running keeps its id: a follow-up
    /// `turn/start` folds into it and answers with that same id anyway, and
    /// an announced turn is authoritative.
    fn adopt_started(&mut self, id: String) {
        if self.active.is_some() || id.is_empty() || self.is_completed(&id) {
            return;
        }
        self.active = Some(id);
        self.announced = false;
    }

    /// Whether a `turn/completed` (or failed/aborted) for `id` ends the turn
    /// in flight. A completion for a turn already settled, or for another
    /// turn while ours runs, is stale: settling on it marked the running
    /// turn done mid-way.
    fn settles(&self, id: &str) -> bool {
        id.is_empty() || (!self.is_completed(id) && self.active.as_deref().is_none_or(|a| a == id))
    }

    fn remember_completed(&mut self, id: String) {
        self.completed.push_back(id);
        // Bounded so a months-long persistent session can't grow it forever.
        while self.completed.len() > 32 {
            self.completed.pop_front();
        }
    }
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

/// Preserve the selected path in the app-server's native skill input. Text
/// stays first for command routing; repeated selections do not load a skill twice.
/// Staged image files (`images`: `RunRequest::attachments`, a steer's own)
/// follow as `localImage` items, which the app server reads from disk:
/// each once, only an image file that is there. A native command (`/compact`,
/// `/review`) carries none, as it can carry no other item; the paths still
/// ride the prompt's text either way.
fn prompt_input(text: &str, images: &[String]) -> Value {
    use zeron_proto::invocation::{Invocation, invocation_links, invocation_prompt};
    let mut input = vec![json!({"type": "text", "text": invocation_prompt(text)})];
    let mut seen = std::collections::HashSet::new();
    for (_, invocation) in invocation_links(text) {
        if let Invocation::Skill { name, path, .. } = invocation
            && !zeron_proto::invocation::native_skill_identity(&path)
            && seen.insert((name.clone(), path.clone()))
        {
            input.push(json!({"type": "skill", "name": name, "path": path}));
        }
    }
    if !images.is_empty() && matches!(command_request(ASKER, text, ""), Ok(None)) {
        input.extend(local_images(images).into_iter().map(|path| json!({"type": "localImage", "path": path})));
        // Codex's app server has no input item for a PDF, audio or video:
        // one routed here natively is told of, never dropped in silence.
        if let Some(note) = crate::media::withheld_media_note(images, "Codex") {
            input[0]["text"] = json!(format!("{}\n\n{note}", input[0]["text"].as_str().unwrap_or_default()));
        }
    }
    Value::Array(input)
}

/// The image types Codex reads from a `localImage` item, by extension.
const LOCAL_IMAGE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "gif", "webp"];

/// Of `paths`, the image files that are there, each once and in order: by
/// extension, else (a staged copy keeps its sender's name: `IMG_1234`,
/// `image`) by its first bytes, PNG, JPEG, GIF or WebP. A missing file, a
/// folder, or a file of another type (a PDF, a HEIC) is left to the
/// prompt's text, never failing the turn.
fn local_images(paths: &[String]) -> Vec<String> {
    let mut images: Vec<String> = Vec::new();
    for path in paths {
        let file = std::path::Path::new(path);
        if !file.is_file() || images.contains(path) {
            continue;
        }
        let by_extension = file
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| LOCAL_IMAGE_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()));
        if by_extension || image_by_magic(file) {
            images.push(path.clone());
        }
    }
    images
}

/// Whether a file's first bytes are an image Codex reads: PNG, JPEG, GIF or
/// WebP. Unreadable: not one.
fn image_by_magic(file: &std::path::Path) -> bool {
    use std::io::Read;
    let mut head = [0u8; 12];
    let Ok(mut opened) = std::fs::File::open(file) else { return false };
    let mut read = 0;
    while read < head.len() {
        match opened.read(&mut head[read..]) {
            Ok(0) | Err(_) => break,
            Ok(n) => read += n,
        }
    }
    let head = &head[..read];
    head.starts_with(b"\x89PNG\r\n\x1a\n")
        || head.starts_with(&[0xFF, 0xD8, 0xFF])
        || head.starts_with(b"GIF87a")
        || head.starts_with(b"GIF89a")
        || (head.starts_with(b"RIFF") && head.get(8..12) == Some(b"WEBP".as_slice()))
}

/// Map supported leading commands to native app-server operations. A refusal
/// names `asker` ([`ASKER`]).
fn command_request(
    asker: &str,
    text: &str,
    thread_id: &str,
) -> Result<Option<(&'static str, Value)>, HarnessError> {
    let decoded = zeron_proto::invocation::invocation_prompt(text);
    let Some((name, args)) = zeron_proto::invocation::leading_command(&decoded) else {
        return Ok(None);
    };
    if matches!(name, "compact" | "review")
        && zeron_proto::invocation::invocation_links(text)
            .iter()
            .any(|(_, invocation)| {
                matches!(
                    invocation,
                    zeron_proto::invocation::Invocation::Skill { .. }
                )
            })
    {
        return Err(HarnessError::Protocol(format!(
            "{asker} commands cannot include skill selections; send them in a separate prompt"
        )));
    }
    match name {
        "compact" if args.is_empty() => Ok(Some((
            "thread/compact/start",
            json!({"threadId": thread_id}),
        ))),
        "compact" => Err(HarnessError::Protocol(
            "/compact takes no arguments; send other text separately".into(),
        )),
        "review" => Ok(Some((
            "review/start",
            json!({
                "threadId": thread_id, "delivery": "inline",
                "target": if args.is_empty() { json!({"type":"uncommittedChanges"}) }
                    else { json!({"type":"custom", "instructions":args}) },
            }),
        ))),
        // Known client commands need explicit UI mappings. Do not silently
        // send those to the model; unknown slash tokens and paths stay literal.
        "model" | "permissions" | "approvals" | "new" | "clear" | "resume" | "fork" | "status"
        | "diff" | "mention" | "mcp" | "skills" | "plan" | "fast" | "logout" | "quit" | "exit"
        | "init" | "rename" | "feedback" | "ps" | "stop" | "clean" | "archive" | "delete" => {
            Err(HarnessError::Protocol(format!(
                "/{name} isn't available with {asker} in Pill. Available commands: /compact and /review."
            )))
        }
        _ => Ok(None),
    }
}

async fn start_turn(client: &RpcClient, asker: &str, params: Value) -> Result<String, HarnessError> {
    let text = params
        .pointer("/input/0/text")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let thread_id = params["threadId"].as_str().unwrap_or_default();
    let native = command_request(asker, text, thread_id)?;
    if native.is_some()
        && params["input"]
            .as_array()
            .is_some_and(|input| input.len() > 1)
    {
        return Err(HarnessError::Protocol(format!(
            "{asker} commands cannot include skill selections; send them in a separate prompt"
        )));
    }
    let (method, params) = native.unwrap_or(("turn/start", params));
    let started = client.request(method, params).await?;
    Ok(started["turn"]["id"].as_str().unwrap_or("").to_owned())
}

/// What `thread/start` / `thread/resume` reports the thread runs with: the
/// model and effort a collaboration mode falls back to when the request
/// names none, and whether a resumed thread is still in plan mode.
struct ThreadMode {
    model: String,
    effort: Option<String>,
    plan: bool,
}

/// `thread/start` params for a run: a bare thread's instructions and every
/// tool off ([`bare_thread_params`]), a read-only consult's (`consult`, as
/// [`CodexHarness::run_with_mode`] read it) tools that read alone
/// ([`read_only_consult_thread_params`]), or the run's own servers; its access
/// mode's approval policy and sandbox; its model and service tier.
fn thread_start_params(request: &RunRequest, title_only: bool, consult: bool) -> serde_json::Map<String, Value> {
    let (approval_policy, sandbox) = run_permissions(request, title_only, consult);
    // A bare run or a read-only consult: none of the run's own servers, and
    // no composed driver's overrides laid over its tools off.
    let locked = LockedJob::of(title_only, consult).is_some();
    let mut p = serde_json::Map::new();
    if title_only {
        p.extend(bare_thread_params(crate::bare_system_prompt(request), keeps_session(request)));
    } else if consult {
        p.extend(read_only_consult_thread_params(keeps_session(request)));
    }
    p.insert("cwd".into(), Value::String(request.cwd.clone()));
    if let Some(mcp) = request.mcp.as_ref().filter(|_| !locked) {
        // Zeron's own MCP server as dotted config overrides on top of the
        // user's `mcp_servers` table (the same layer the title run uses
        // to switch servers off).
        let overrides = p
            .entry("config")
            .or_insert_with(|| json!({}))
            .as_object_mut()
            .expect("thread/start config overrides are an object");
        overrides.extend(codex_mcp_overrides(mcp));
        // Delegation goes through that server's side chats only. The
        // engine doesn't ask this of Codex yet: see
        // `crate::switches_native_subagents`.
        if mcp.side_chats_only() {
            overrides.extend(agent_tools_off());
        }
    }
    if !locked && !request.extra_mcp.is_empty() {
        p.entry("config")
            .or_insert_with(|| json!({}))
            .as_object_mut()
            .expect("thread/start config overrides are an object")
            .extend(codex_extra_mcp_overrides(&request.extra_mcp));
    }
    if !locked && !crate::code_mode(request) {
        // Code Mode turned off for the harness ([`crate::CODE_MODE_ENV`]):
        // its opt-in switches off for the thread too, over whatever its home
        // says, never its host ([`CODE_MODE_OFF`]: a `code_mode_only` model
        // calls no tool without it). On, nothing is forced: the model's own
        // catalog turns it on where the model runs it.
        p.entry("config")
            .or_insert_with(|| json!({}))
            .as_object_mut()
            .expect("thread/start config overrides are an object")
            .extend(CODE_MODE_OFF.iter().map(|key| ((*key).to_owned(), Value::Bool(false))));
    }
    if !locked {
        // Checked before the app-server starts ([`CodexHarness::run_with_mode`]).
        let composed = composed_thread_config(request).unwrap_or_default();
        if !composed.is_empty() {
            p.entry("config")
                .or_insert_with(|| json!({}))
                .as_object_mut()
                .expect("thread/start config overrides are an object")
                .extend(composed);
        }
    }
    p.insert("approvalPolicy".into(), approval_policy.into());
    p.insert("sandbox".into(), sandbox_mode(sandbox).into());
    if let Some(reviewer) = approvals_reviewer(run_access(request), read_only(request), title_only) {
        p.insert("approvalsReviewer".into(), reviewer.into());
    }
    if let Some(model) = &request.model {
        p.insert("model".into(), Value::String(model.clone()));
    }
    if let Some(tier) = &service_tier(request) {
        p.insert("serviceTier".into(), Value::String(tier.clone()));
    }
    p
}

/// A composed driver's `thread/start` config overrides
/// ([`crate::CODEX_THREAD_CONFIG_ENV`]): a JSON object, else none. Laid
/// over the run's own servers, never under a bare run's (whose every tool
/// stays off).
/// One that is there but no JSON object fails the run closed
/// ([`HarnessError::Protocol`]): what a composed driver asks for (its tools
/// off where its sandbox cannot start) is never silently dropped.
fn composed_thread_config(request: &RunRequest) -> Result<serde_json::Map<String, Value>, HarnessError> {
    let Some(text) = request.env.get(crate::CODEX_THREAD_CONFIG_ENV) else {
        return Ok(serde_json::Map::new());
    };
    match serde_json::from_str::<Value>(text) {
        Ok(Value::Object(map)) => Ok(map),
        _ => Err(HarnessError::Protocol(format!("{} is not a JSON object of config overrides", crate::CODEX_THREAD_CONFIG_ENV))),
    }
}

/// The per-run event loop: one task multiplexing app-server messages, the
/// steering mailbox, the interrupt token, and consumer liveness.
async fn run_session(session: Session) {
    let Session {
        executable,
        codex_version,
        asker,
        title_only,
        consult,
        idle,
        prepared,
        mut child,
        mut client,
        mut incoming,
        event_tx,
        controls,
        request,
        interrupt_grace,
        kill_grace,
        stop_deadline,
        watchdog,
        mut stderr_tail,
        effort_catalog,
        writers,
        writer_wait,
    } = session;
    let RunControls {
        realtime,
        execution_lease: _execution_lease,
        request_input,
        mut steering,
        interrupt,
        turn,
    } = controls;
    let request_input = Arc::new(request_input);

    // ---- wire params ------------------------------------------------------
    // The access mode's approval policy and sandbox (see [`permissions`]).
    // A mode that asks routes its approvals to the person explicitly: a
    // configured `approvals_reviewer` could otherwise hand them to an AI
    // reviewer instead.
    let reviewer = |live: &RunRequest| approvals_reviewer(run_access(live), read_only(live), title_only);
    let start_params = thread_start_params(&request, title_only, consult);
    // Every MCP server off and checked off: a bare run's, a read-only consult's.
    let locked = LockedJob::of(title_only, consult);

    // The thread's writer, held from before Codex opens it until this
    // session's app-server is reaped (dropped last, after the teardown at
    // every return below): a resume of the thread in a new runtime waits
    // for it ([`writers`]).
    let mut writer: Option<writers::WriterLease> = None;
    let (thread_id, mut children, voice_context, restore_notice, thread_mode) = 'ready: {
    // A standby's thread is started already: straight to its turn.
    if let Some(ready) = prepared {
        writer = writers.take(&ready.thread_id);
        break 'ready (ready.thread_id, ready.children, ready.voice_context, None, ready.thread_mode);
    }
    // ---- handshake (interruptible; relaunches a process that died first) ---
    let mut attempt = 0;
    let mut opt_out = true;
    loop {
        let handshake = client.request("initialize", initialize_params(opt_out));
        let failed = tokio::select! {
            res = handshake => match res {
                Ok(_) => break,
                Err(e) => e,
            },
            _ = interrupt.cancelled() => {
                let _ = event_tx
                    .send(Ok(AgentEvent::Done {
                        status: DoneStatus::Interrupted,
                        result: None,
                        error: None,
                        session_id: None,
                    }))
                    .await;
                client.close_stdin_for_teardown();
                child.shutdown(kill_grace).await;
                return;
            }
        };
        // Only a process that is gone gets another launch: an answer that
        // refuses (bad config, unsupported version) would refuse again.
        let exited = client.is_closed();
        // An app-server that predates notification opt-outs may reject the
        // capability outright; the opt-out is an optimization, so ask again
        // without it.
        if !exited && std::mem::take(&mut opt_out) {
            tracing::debug!(
                target: "zeron_harness::codex",
                "initialize refused ({failed}); retrying without notification opt-outs"
            );
            continue;
        }
        if exited && attempt < STARTUP_RETRY_DELAYS.len() {
            let status = child.try_wait().ok().flatten();
            tracing::warn!(
                target: "zeron_harness::codex",
                attempt = attempt + 1,
                error = %crate::crash_message("codex app-server", status, &stderr_tail),
                "app-server died before initialize; relaunching"
            );
            client.close_stdin_for_teardown();
            child.shutdown(kill_grace).await;
            tokio::select! {
                _ = tokio::time::sleep(STARTUP_RETRY_DELAYS[attempt]) => {}
                _ = interrupt.cancelled() => {
                    let _ = event_tx
                        .send(Ok(AgentEvent::Done {
                            status: DoneStatus::Interrupted,
                            result: None,
                            error: None,
                            session_id: None,
                        }))
                        .await;
                    return;
                }
            }
            attempt += 1;
            match spawn_app_server(&executable, &request) {
                Ok(next) => {
                    child = next.child;
                    client = next.client;
                    incoming = next.incoming;
                    stderr_tail = next.stderr_tail;
                    continue;
                }
                Err(e) => {
                    let _ = event_tx
                        .send(Ok(AgentEvent::Done {
                            status: DoneStatus::Errored,
                            result: None,
                            error: Some(e.to_string()),
                            session_id: None,
                        }))
                        .await;
                    return;
                }
            }
        }
        // Out of launches: say why, with what the process printed.
        let error = if exited {
            stderr_tail.wait_closed().await;
            format!(
                "initialize: {}",
                crate::crash_message(
                    "codex app-server",
                    child.try_wait().ok().flatten(),
                    &stderr_tail
                )
            )
        } else {
            failed.to_string()
        };
        let _ = event_tx
            .send(Ok(AgentEvent::Done {
                status: DoneStatus::Errored,
                result: None,
                error: Some(error),
                session_id: None,
            }))
            .await;
        client.close_stdin_for_teardown();
        child.shutdown(kill_grace).await;
        return;
    }
    client.notify("initialized", None);
    // The host's folders of skills beside the working folder's
    // ([`crate::EXTRA_SKILL_DIRS_ENV`]): roots the app-server reads skills
    // from too, set before any thread starts or resumes. Never a bare run's
    // or a read-only consult's.
    if locked.is_none() {
        set_extra_skill_roots(&client, &crate::extra_skill_dirs(&request)).await;
    }

    // ---- thread + first turn (interruptible) ------------------------------
    let setup = async {
        if realtime.is_some() {
            // Codex's first account/read announces the initial auth snapshot
            // via account/updated. Load it before attaching the voice router,
            // which must keep aborting media on subsequent identity updates.
            // A failed warmup must not block text; voice probes still verify auth.
            let _ = client
                .request("account/read", json!({"refreshToken": false}))
                .await;
        }

        let mut start_params = start_params.clone();
        // The effective `config/read` answer, read once: a bare run's MCP
        // check and a resume's provider check share it.
        let mut effective_config: Option<Value> = None;
        // A bare run and a read-only consult alike: no MCP server on.
        if let Some(job) = locked {
            // Disable each configured MCP server explicitly: an empty table
            // would merge with user configuration and leave servers enabled.
            // Read from the run's directory, so a project layer's servers
            // are switched off too (live, 0.167.1: `config/read` returns the
            // effective `mcp_servers` table; an empty `mcp_servers = {}`
            // override leaves every server enabled, `enabled = false` per
            // server disables it).
            let config = read_config(&client, &request.cwd).await?;
            let overrides = start_params
                .get_mut("config")
                .and_then(Value::as_object_mut)
                .expect("a bare thread or a read-only consult has config overrides");
            overrides.extend(mcp_servers_off(&config, job)?);
            effective_config = Some(config);
        }
        let mut restore_notice = None;
        let thread = if let Some(resume) = &request.resume {
            // The thread's earlier runtime in this harness lets go of it
            // once its app-server is reaped: waited for, boundedly.
            writer = writers.acquire(resume, writer_wait).await;
            // Never a `modelProvider` here: Codex refuses a `thread/resume`
            // naming another provider than the thread's (live, codex-cli
            // 0.178.0: -32600 "Cannot change this thread's model provider …
            // on resume") rather than switching, and that refusal is neither
            // a fork's cue nor a lost resume. A change of provider is a
            // `thread/fork` below, onto the provider `config/read` names.
            let mut p = start_params.clone();
            p.insert("threadId".into(), Value::String(resume.clone()));
            match resume_thread(&client, Value::Object(p), writer_wait)
                .await
                .map_err(|e| (resume_unrecoverable(&e), e))
            {
                // Resumed, but maybe on another provider than this mode's:
                // Codex keeps a thread on the provider it was made with
                // (live, 0.179.0: an Account thread resumed in Gateway mode
                // answers `modelProvider: "openai"`, whatever config.toml or
                // the params say), so its turns would skip the gateway.
                // Forked onto this mode's provider instead, history and all.
                // An answer that names no provider is taken as it is.
                Ok(thread) => match resumed_provider(&thread) {
                    Some(resumed) => {
                        let config = match effective_config.take() {
                            Some(config) => config,
                            None => read_config(&client, &request.cwd).await?,
                        };
                        let target = configured_model_provider(&config);
                        if resumed == target {
                            thread
                        } else {
                            tracing::info!(
                                target: "zeron_harness::codex",
                                session = %resume,
                                from = %resumed,
                                to = %target,
                                "thread/resume: the thread is on another model provider; forking it onto this mode's"
                            );
                            unsubscribe_thread(&client, resume).await?;
                            let forked =
                                fork_thread(&client, fork_params(&start_params, resume, target), writer_wait)
                                    .await?;
                            verify_forked_thread(&forked, target)?;
                            forked
                        }
                    }
                    None => thread,
                },
                // Made on a provider this mode has no config for (live,
                // 0.179.0: a Gateway thread resumed in Account mode is
                // refused, `modelProviderNotConfigured`): forked onto this
                // mode's provider, history and all. The fork failing for
                // good is a lost resume as below; any other way, the run
                // fails rather than dropping the conversation.
                Err((_, e)) if is_model_provider_not_configured(&e) => {
                    let config = match effective_config.take() {
                        Some(config) => config,
                        None => read_config(&client, &request.cwd).await?,
                    };
                    let target = configured_model_provider(&config);
                    tracing::info!(
                        target: "zeron_harness::codex",
                        session = %resume,
                        to = %target,
                        "thread/resume refused ({e}); forking the thread onto this mode's model provider"
                    );
                    match fork_thread(&client, fork_params(&start_params, resume, target), writer_wait).await {
                        Ok(forked) => {
                            verify_forked_thread(&forked, target)?;
                            forked
                        }
                        Err(fork_err) => match resume_unrecoverable(&fork_err) {
                            Some(reason) if may_start_fresh_after_lost_resume(asker, &request, title_only, resume)? => {
                                tracing::warn!(
                                    target: "zeron_harness::codex",
                                    session = %resume,
                                    "thread/fork failed (starting fresh): {fork_err}"
                                );
                                restore_notice = Some(restore_notice_for(asker, reason));
                                client
                                    .request("thread/start", Value::Object(start_params.clone()))
                                    .await?
                            }
                            _ => return Err(fork_err),
                        },
                    }
                }
                // A missing/unreadable/foreign rollout falls back to a fresh
                // thread — visibly: the reply will not know the earlier
                // conversation. The log keeps Codex's own words.
                Err((Some(reason), e)) => {
                    if !may_start_fresh_after_lost_resume(asker, &request, title_only, resume)? {
                        return Err(e);
                    }
                    tracing::warn!(
                        target: "zeron_harness::codex",
                        session = %resume,
                        "thread/resume failed (starting fresh): {e}"
                    );
                    restore_notice = Some(restore_notice_for(asker, reason));
                    client
                        .request("thread/start", Value::Object(start_params.clone()))
                        .await?
                }
                // A dead process or a refusal a fresh thread would hit too:
                // fail the run rather than silently dropping its history.
                Err((None, e)) => return Err(e),
            }
        } else {
            client
                .request("thread/start", Value::Object(start_params.clone()))
                .await?
        };
        let thread_id = thread["thread"]["id"].as_str().unwrap_or("").to_owned();
        // A new thread (or a fresh one in a lost resume's place): its own.
        if writer.as_ref().is_none_or(|w| w.thread() != thread_id) {
            writer = writers.take(&thread_id);
        }
        if let Some(job) = locked {
            // Before any turn: not one MCP server of the thread's is on.
            ensure_no_live_mcp(&client, &thread_id, job).await?;
        } else {
            let injected: Vec<&str> = request
                .mcp
                .iter()
                .chain(request.extra_mcp.iter())
                .map(|mcp| mcp.name.as_str())
                .collect();
            wait_for_injected_mcp(&client, &thread_id, &injected, INJECTED_MCP_LIMITS).await;
        }
        let mut children = subagents::Subagents::new(thread_id.clone());
        children.restore(&thread["thread"]);
        let voice_context = realtime::ThreadContext {
            cwd: thread["cwd"].as_str().unwrap_or(&request.cwd).to_owned(),
            model_provider: thread["modelProvider"].as_str().map(str::to_owned),
        };
        let thread_mode = ThreadMode {
            model: thread["model"].as_str().unwrap_or_default().to_owned(),
            effort: thread["reasoningEffort"].as_str().map(str::to_owned),
            plan: thread.pointer("/collaborationMode/mode") == Some(&json!("plan")),
        };
        Ok::<_, HarnessError>((thread_id, children, voice_context, restore_notice, thread_mode))
    };
    tokio::select! {
        res = setup => match res {
            Ok(thread_id) => thread_id,
            Err(e) => {
                let e = if locked.is_some() { e } else { explain_mcp_clash(e, &request) };
                let error = setup_failure(e, &client, &mut child, &stderr_tail).await;
                let _ = event_tx
                    .send(Ok(AgentEvent::Done {
                        status: DoneStatus::Errored,
                        result: None,
                        error: Some(error),
                        session_id: None,
                    }))
                    .await;
                client.close_stdin_for_teardown();
                child.shutdown(kill_grace).await;
                return;
            }
        },
        _ = interrupt.cancelled() => {
            let _ = event_tx
                .send(Ok(AgentEvent::Done {
                    status: DoneStatus::Interrupted,
                    result: None,
                    error: None,
                    session_id: None,
                }))
                .await;
            client.close_stdin_for_teardown();
            child.shutdown(kill_grace).await;
            return;
        }
    }
    };

    // Model, effort, service tier, access and plan ride every `turn/start`
    // (each sticks for later turns): a steer's in-place `config` takes
    // effect from the next turn the runtime starts.
    let mut live = request.clone();
    // Plan mode sticks to the thread, across a resume too (live, 0.164.0).
    // Once this runtime has asked for it, or the resumed thread is in it,
    // every turn names its mode so that leaving plan is explicit; a thread
    // that never planned is sent none, as before modes.
    let mut names_mode = thread_mode.plan;
    let mut turn_params = |live: &RunRequest, text: &str, images: &[String]| -> Value {
        let mut p = serde_json::Map::new();
        p.insert("threadId".into(), Value::String(thread_id.clone()));
        p.insert("input".into(), prompt_input(text, images));
        let (approval_policy, sandbox) = run_permissions(live, title_only, consult);
        p.insert("approvalPolicy".into(), approval_policy.into());
        p.insert("sandboxPolicy".into(), sandbox_policy_value(sandbox));
        if let Some(reviewer) = reviewer(live) {
            p.insert("approvalsReviewer".into(), reviewer.into());
        }
        // Reasoning summaries stream (`item/reasoning/summaryTextDelta`) only
        // when asked for — without this codex "thinks" in silence for minutes:
        // nothing renders and the UI's 45s staleness gate flips Working off
        // (user report: "not streaming, doesn't say it's working").
        p.insert("summary".into(), "auto".into());
        if let Some(model) = &live.model {
            p.insert("model".into(), Value::String(model.clone()));
        }
        // The level as this turn's model can take it ([`clamp_to_model`]):
        // the named model, else the one the thread runs.
        let level = clamp_to_model(
            live.reasoning,
            &effort_catalog,
            live.model.as_deref().or((!thread_mode.model.is_empty()).then_some(thread_mode.model.as_str())),
        );
        if to_effort(level) != to_effort(live.reasoning) {
            tracing::info!(
                target: "zeron_harness::codex",
                asked = ?live.reasoning,
                sent = ?level,
                "the model's catalog does not list the asked effort; clamped to its nearest"
            );
        }
        if let Some(effort) = to_effort(level) {
            p.insert("effort".into(), effort.into());
        }
        if let Some(tier) = service_tier(live) {
            p.insert("serviceTier".into(), Value::String(tier));
        }
        names_mode |= live.plan;
        if names_mode {
            let model = live.model.as_deref().unwrap_or(&thread_mode.model);
            let effort = to_effort(level).or(thread_mode.effort.as_deref());
            if model.is_empty() {
                tracing::warn!(
                    target: "zeron_harness::codex",
                    "no model to name the collaboration mode with; leaving it unchanged"
                );
            } else {
                p.insert(
                    "collaborationMode".into(),
                    collaboration_mode(live.plan, model, effort),
                );
            }
        }
        Value::Object(p)
    };

    // Said before the session starts, as ACP does: pill shows an error from
    // then as a note, and drops one said later once the turn completes.
    if let Some(message) = restore_notice
        && !send(&event_tx, AgentEvent::Error { message }).await
    {
        client.close_stdin_for_teardown();
        child.shutdown(kill_grace).await;
        return;
    }
    let mut assistant_message_id = new_message_id();
    if !send(
        &event_tx,
        AgentEvent::SessionStarted {
            harness: HarnessId::Codex,
            model: request.model.clone().unwrap_or_default(),
            tools: Vec::new(),
            cwd: request.cwd.clone(),
            session_id: thread_id.clone(),
            assistant_message_id: assistant_message_id.clone(),
        },
    )
    .await
    {
        client.close_stdin_for_teardown();
        child.shutdown(kill_grace).await;
        return;
    }

    let mut router = TurnRouter::default();
    // What this app-server, and so its commands, started from.
    let run_context = Arc::new(plain_read::RunContext::new(&executable, &request.env));
    let _voice_bridge = realtime.map(|controls| {
        realtime::attach(
            client.clone(),
            thread_id.clone(),
            executable,
            voice_context,
            controls,
        )
    });
    if !idle {
        let first = if title_only {
            // The prompt as plain text: no command, no skill attachment.
            let mut params = turn_params(&live, &request.prompt, &[]);
            params["input"] = json!([{"type": "text", "text": request.prompt}]);
            client
                .request("turn/start", params)
                .await
                .map(|started| started["turn"]["id"].as_str().unwrap_or("").to_owned())
        } else {
            start_turn(&client, asker, turn_params(&live, &request.prompt, &request.attachments)).await
        };
        match first {
            Ok(id) => router.adopt_started(id),
            Err(e) => {
                let error = setup_failure(e, &client, &mut child, &stderr_tail).await;
                let _ = event_tx
                    .send(Ok(AgentEvent::Done {
                        status: DoneStatus::Errored,
                        result: None,
                        error: Some(error),
                        session_id: Some(thread_id.clone()),
                    }))
                    .await;
                client.close_stdin_for_teardown();
                child.shutdown(kill_grace).await;
                return;
            }
        }
    }

    // ---- main loop --------------------------------------------------------
    // Deltas seen per agent-message item, so a model that never streams
    // (item/completed only) still emits its text exactly once.
    let mut streamed_text: HashSet<String> = HashSet::new();
    // The request in flight streamed words since its last boundary (an
    // item that is not the reply's own words, a turn's start or end): only
    // then does a retry take anything back.
    let mut attempt_streamed = false;
    let mut reasoning_streams: HashMap<String, ReasoningStream> = HashMap::new();
    // Token usage is held until the turn ends, emitted just before Done.
    let mut pending_usage: Option<AgentEvent> = None;
    // The turn's last final `error` notification, reported by its end (see
    // [`settle_turn_error`]): never as an error part AND the Done's error.
    let mut held_error: Option<String> = None;
    // The pill.dev gateway's own token refusal Codex last retried in this
    // turn (`turn_closed`, the B50 race): if Codex's reconnects run out and
    // the turn ends on a bare 401, these words say whose token it was.
    // Cleared at every turn's end; never shown for a turn that succeeds.
    let mut retry_gateway_refusal: Option<String> = None;
    // The pill-router's terminal empty-completion 502 (`upstream returned an
    // empty completion on 2 targets; not trying further targets`) Codex
    // would retry into: the same request gets the same empty answer every
    // time, and Codex ignores `x-should-retry: false` (0.178.0: up to 30
    // identical requests a turn). The turn is interrupted on the first; its
    // end settles Errored with these words, not Interrupted. The gateway's
    // token and the app-server are fine, so the app-server stays up.
    let mut aborting_retry_error: Option<String> = None;
    // The same words, for the turn's settled error when someone else's
    // interrupt or stop ends it first: a bare 502 or "exceeded retry limit"
    // gives way to them (see `normalize::prefer_terminal_upstream_refusal`).
    let mut retry_terminal_upstream: Option<String> = None;
    // An interrupt for `aborting_retry_error` waiting for the app-server
    // to announce the turn.
    let mut abort_retry_when_announced = false;
    // When an interrupted turn the app-server never ends gives up on it:
    // the turn ends Errored and the wedged app-server is retired.
    let mut abort_retry_deadline_at: Option<tokio::time::Instant> = None;
    // The account's rate-limit windows (`account/rateLimits/updated`), for
    // a limit error's reset time.
    let mut rate_limits: Option<Value> = None;
    // Server→client requests answered from their own task (approvals and
    // questions waiting on a person), bounded.
    let request_slots = RequestSlots::default();
    // The edits and `git` reads under way, any thread's of this session, held
    // apart from every other session's too.
    let edit_fence = plain_read::EditFence::new();
    let names_every_file = edits::names_every_file(codex_version.as_ref());
    // An interrupted turn's background-terminal query in flight: the turn
    // and the process ids Codex still runs (`None`: it could not say).
    let mut prune_query: Option<tokio::sync::oneshot::Receiver<(String, Option<HashSet<String>>)>> =
        None;
    // Steers whose `turn/steer` lost the turn-completed race; delivered as the
    // next `turn/start` when the expected turn's end notification arrives.
    // Each carries the configuration it was sent with, adopted when its own
    // `turn/start` goes out.
    // Each with its own image files, delivered with it whenever it goes.
    // Each with the user message it carries (named on its `Steered`).
    let mut queued_steers: VecDeque<QueuedSteer> = VecDeque::new();
    // Steers the app-server accepted into the running turn, by the
    // `clientUserMessageId` they were sent with. Each is confirmed
    // (`Steered`) when its userMessage item joins the turn — not when
    // `turn/steer` returns, which split the reply still streaming ahead of
    // it into the steer's segment. Each with the user message it carries.
    let mut accepted_steers: VecDeque<(String, Option<String>)> = VecDeque::new();
    // A turn stop waiting for the app-server to announce the turn.
    let mut stop_when_announced = false;
    // Commands the parent thread started and the app-server has not reported
    // finished, with their process id and the turn that started them. One
    // still open after its turn is background work (a dev server, a
    // watcher): its `item/completed` arrives when the process exits, turns
    // later (live, 0.159.3). The host's idle reaper must not retire the
    // app-server — and the process with it — while it runs.
    let mut open_commands: HashMap<String, OpenCommand> = HashMap::new();
    // An interrupted turn's foreground command is killed WITHOUT an
    // `item/completed`: once its process has had a moment to go, drop the
    // turn's commands whose process is gone (background ones live on).
    let mut prune_at: Option<(tokio::time::Instant, String)> = None;
    // The turn being pruned: its commands are not listed as background
    // processes until the prune says which of them still run.
    let mut pruning: Option<String> = None;
    let mut steering_open = true;
    let mut interrupted = false;
    let mut interrupt_sent = false;
    // A turn stop (`TurnControl::stop_turn`) in flight: the turn's end reads
    // as Interrupted and the app-server stays up for the next turn.
    let mut stopping = false;
    // When a stop in flight gives up on the app-server ending the turn (see
    // [`DEFAULT_STOP_DEADLINE`]).
    let mut stop_deadline_at: Option<tokio::time::Instant> = None;
    // A Done has been emitted for the turn currently/last in flight.
    let mut done_current = idle;
    let mut current_native = !title_only
        && command_request(asker, &request.prompt, &thread_id)
            .ok()
            .flatten()
            .is_some();
    let mut done_after_interrupt = false;
    let mut escalation: Option<tokio::task::JoinHandle<()>> = None;
    // The runtime's process tree when its teardown began (see
    // [`crate::shutdown_agent`]).
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut torn_down: Vec<crate::process::Tracked> = Vec::new();

    // Mid-turn watchdog (see [`crate::watchdog`]): armed while a turn is
    // open (`!done_current`), never between turns, never once a stop or an
    // interrupt owns the turn's end. Every frame is a sign of life; what the
    // turn produces (words, reasoning, items, a command's output) is its
    // progress. A question or approval waiting on the person holds it, as
    // a compaction in progress does (within the hold cap).
    let mut wd = TurnWatchdog::new(WatchdogConfig::resolve(watchdog));
    let mut compacting_since: Option<tokio::time::Instant> = None;
    // The compaction last said, so one Codex says twice (its completed
    // `contextCompaction` item and `thread/compacted`) is said once.
    let mut compaction_said = normalize::CompactionSaid::default();
    // The app-server exited: what it already wrote is drained, briefly (a
    // descendant can hold its stdout open for good), then the run ends.
    let mut child_exit: Option<Option<std::process::ExitStatus>> = None;
    let mut exit_drain_deadline: Option<tokio::time::Instant> = None;
    // Every event the turn emits passes the watchdog first; a Done ends the
    // turn it watched.
    macro_rules! emit {
        ($ev:expr $(,)?) => {{
            let ev = $ev;
            if matches!(ev, AgentEvent::Done { .. }) {
                wd.disarm();
            } else {
                wd.observe(&ev, tokio::time::Instant::now());
            }
            send(&event_tx, ev)
        }};
    }

    // A persistent session after its turn settled: a steer that lost the
    // race with the turn's end becomes the next turn now; otherwise it stays
    // alive for the mailbox (the caller owns teardown). False: the loop ends.
    macro_rules! next_turn {
        () => {{
            current_native = false;
            if let Some((text, config, images, message_id)) = queued_steers.pop_front() {
                if let Some(next) = config {
                    live = *next;
                }
                current_native = command_request(asker, &text, &thread_id).ok().flatten().is_some();
                steer_as_new_turn(
                    &client,
                    asker,
                    turn_params(&live, &text, &images),
                    &mut router,
                    &event_tx,
                    &mut assistant_message_id,
                    &mut done_current,
                    message_id,
                )
                .await
            } else {
                steering_open
            }
        }};
    }

    'main: loop {
        if done_current {
            wd.disarm();
            compacting_since = None;
        } else {
            wd.ensure_armed(tokio::time::Instant::now());
        }
        let wd_holds = ExternalHolds {
            waiting: request_slots.waiting(),
            answered_at: request_slots.answered_at(),
            held_until: compacting_since.map(|since| since + wd.hold_cap()),
        };
        let wd_deadline = wd.deadline(&wd_holds);
        tokio::select! {
            inc = incoming.recv() => match inc {
                Some(Incoming::Notification { method, params }) => {
                // Any frame is a sign of life, a child thread's included.
                wd.note_activity(tokio::time::Instant::now());
                edit_fence.note(&method, &params);
                // Foreign-thread traffic FIRST: a child thread's turn/thread
                // bookkeeping must never reach the parent turn router below
                // (a child's turn/completed would settle the PARENT turn).
                if let Some(nthread) = notification_thread_id(&method, &params)
                    && !nthread.is_empty()
                    && nthread != thread_id
                {
                    match route_child_notification(&method) {
                        ChildRoute::Parent => {
                            // Unknown/parent-owned: fall through so a codex
                            // update degrades to "the parent sees it",
                            // never silent loss.
                        }
                        ChildRoute::Consumed => continue,
                        ChildRoute::Subagent => {
                            // A child retrying into the router's terminal
                            // empty-completion 502: its turn is interrupted
                            // on the first, and settles Errored in the
                            // router's words (`ChildStream`).
                            if method == "error"
                                && let Some(child_turn) = children.abort_upstream_retry(&nthread, &params)
                            {
                                if child_turn.is_empty() {
                                    tracing::warn!(
                                        target: "zeron_harness::codex",
                                        child = %nthread,
                                        "the router refused a subagent's request for good (empty completion), but no turn of it is known: no interrupt sent"
                                    );
                                } else {
                                    tracing::warn!(
                                        target: "zeron_harness::codex",
                                        child = %nthread,
                                        turn = %child_turn,
                                        "the router refused a subagent's request for good (empty completion); interrupting its turn"
                                    );
                                    send_turn_interrupt(&client, &nthread, child_turn);
                                }
                            }
                            for event in children.notification(&nthread, &method, &params) {
                                if !emit!(event).await {
                                    break 'main;
                                }
                            }
                            continue;
                        }
                    }
                }
                match method.as_str() {
                    "turn/started" => {
                        attempt_streamed = false;
                        let id = turn_id(&params);
                        // Native voice handoffs start a turn without going through turn/start.
                        // Publish the boundary before its text/tool deltas reach the parked engine.
                        if done_current && !id.is_empty() && !router.is_completed(&id) {
                            done_current = false;
                            let (prev, next) = rotate(&mut assistant_message_id);
                            if !emit!(AgentEvent::Steered {
                                assistant_message_id: Some(prev),
                                next_assistant_message_id: Some(next),
                                message_id: None,
                            }).await {
                                break 'main;
                            }
                        }
                        router.note_started(id);
                        if (std::mem::take(&mut stop_when_announced)
                            | std::mem::take(&mut abort_retry_when_announced))
                            && let Some(active) = router.active.clone()
                        {
                            send_turn_interrupt(&client, &thread_id, active);
                        }
                    }

                    // Auto's reviewer on a call: shown on the call.
                    "item/autoApprovalReview/started" | "item/autoApprovalReview/completed" => {
                        if let Some(event) = normalize::auto_review_event(&params)
                            && !emit!(event).await
                        {
                            break 'main;
                        }
                    }

                    // Kept for commands still open: one that outlives its
                    // turn shows its tail (`TurnControl::background_output`).
                    "item/commandExecution/outputDelta" => {
                        if let (Some(id), Some(delta)) = (
                            params.get("itemId").and_then(Value::as_str),
                            params.get("delta").and_then(Value::as_str),
                        ) && open_commands.contains_key(id)
                        {
                            turn.append_background_output(id, delta);
                        }
                        // A command writing output is the turn under way.
                        if params.get("delta").and_then(Value::as_str).is_some_and(|d| !d.is_empty()) {
                            wd.note_progress(tokio::time::Instant::now());
                        }
                    }

                    "item/agentMessage/delta" => {
                        streamed_text.insert(item_id(&params));
                        if let Some(text) = delta_text(&params) {
                            attempt_streamed = true;
                            if !emit!(AgentEvent::TextDelta { text }).await {
                                break 'main;
                            }
                        }
                    }

                    "item/reasoning/textDelta" | "item/reasoning/summaryTextDelta"
                    | "item/reasoning/summaryPartAdded" => {
                        for event in reasoning_streams.entry(thread_id.clone()).or_default()
                            .map(&method, &params)
                        {
                            attempt_streamed = true;
                            if !emit!(event).await {
                                break 'main;
                            }
                        }
                    }

                    "item/started" | "item/completed" => {
                        let phase = if method == "item/started" {
                            Phase::Started
                        } else {
                            Phase::Completed
                        };
                        let item = params.get("item").unwrap_or(&Value::Null);
                        if phase == Phase::Started && normalize::ends_attempt(item) {
                            attempt_streamed = false;
                        }
                        // Every item is the turn under way; a compaction
                        // holds the watchdog until it completes.
                        let now = tokio::time::Instant::now();
                        wd.note_progress(now);
                        if matches!(item_type(item), "contextCompaction" | "context_compaction") {
                            compacting_since = (phase == Phase::Started).then_some(now);
                            // Said as a compaction, never as words of the
                            // reply: "Context compacted." glued itself onto
                            // the prose streaming around it.
                            let id = item.get("id").and_then(Value::as_str);
                            if phase == Phase::Completed
                                && compaction_said.fresh(id, now)
                                && !emit!(AgentEvent::Compacted {
                                    before_tokens: None,
                                    after_tokens: None,
                                    trigger: None,
                                }).await
                            {
                                break 'main;
                            }
                        }
                        if matches!(item_type(item), "commandExecution" | "command_execution") {
                            let id = item.get("id").and_then(Value::as_str).unwrap_or_default();
                            let changed = if phase == Phase::Started {
                                let command = OpenCommand {
                                    process: item.get("processId").and_then(Value::as_str).map(str::to_owned),
                                    turn: router.active.clone(),
                                    command: shown_command(
                                        item.get("command").and_then(Value::as_str).unwrap_or_default(),
                                    ),
                                    since: chrono::Utc::now(),
                                };
                                open_commands.insert(id.to_owned(), command).is_none()
                            } else {
                                turn.clear_background_output(id);
                                open_commands.remove(id).is_some()
                            };
                            if changed {
                                turn.set_background(open_commands.len());
                                publish_background(&turn, &open_commands, router.active.as_deref(), pruning.as_deref());
                            }
                        }
                        if matches!(item_type(item), "userMessage" | "user_message")
                            && let Some(at) = item
                                .get("clientId")
                                .and_then(Value::as_str)
                                .and_then(|id| accepted_steers.iter().position(|(s, _)| s == id))
                        {
                            for _ in 0..=at {
                                let message_id = accepted_steers.pop_front().and_then(|(_, m)| m);
                                let (prev, next) = rotate(&mut assistant_message_id);
                                if !emit!(AgentEvent::Steered {
                                    assistant_message_id: Some(prev),
                                    next_assistant_message_id: Some(next),
                                    message_id,
                                }).await {
                                    break 'main;
                                }
                            }
                        }
                        if phase == Phase::Completed {
                            let plan = matches!(item_type(item), "plan");
                            let output = match item_type(item) {
                                "exitedReviewMode" => {
                                    item.get("review").and_then(Value::as_str).map(str::to_owned)
                                }
                                // Plan mode's proposed plan: Codex lifts it
                                // out of the agent message into its own item
                                // (the completed one is authoritative, its
                                // `item/plan/delta`s may not add up to it).
                                "plan" => item.get("text").and_then(Value::as_str)
                                    .filter(|text| !text.trim().is_empty())
                                    .map(|text| format!("{}\n\n", text.trim_end())),
                                _ => None,
                            };
                            if let Some(text) = output {
                                // A proposed plan is the reply's own words:
                                // a retry of the request takes it back.
                                attempt_streamed |= plan;
                                if !emit!(AgentEvent::TextDelta { text }).await { break 'main; }
                            }
                        }
                        if matches!(item_type(item), "agentMessage" | "agent_message") {
                            if phase == Phase::Completed {
                                // Fallback for non-streamed messages only.
                                let id = item.get("id").and_then(Value::as_str).unwrap_or("");
                                let text = item.get("text").and_then(Value::as_str).unwrap_or("");
                                if !streamed_text.contains(id)
                                    && !text.is_empty()
                                    && !emit!(AgentEvent::TextDelta { text: text.into() }).await
                                {
                                    break 'main;
                                }
                                // Codex emits several assistant messages per
                                // turn (commentary, final answer); their
                                // deltas carry no separator, so consecutive
                                // messages rendered concatenated
                                // ("…waiting.Beta's 90-second…" — live
                                // finding). Close each message as a
                                // paragraph.
                                if !emit!(AgentEvent::TextDelta {
                                        text: "\n\n".into(),
                                    },
                                )
                                .await
                                {
                                    break 'main;
                                }
                                // Deltas are token chunks, not steering
                                // boundaries: the completed item is the
                                // provider-authoritative end of the text part.
                                let (prev, _next) = rotate(&mut assistant_message_id);
                                if !emit!(AgentEvent::AssistantMessageCompleted {
                                        assistant_message_id: prev,
                                    },
                                )
                                .await
                                {
                                    break 'main;
                                }
                            }
                        } else {
                            for ev in children.parent_item(phase, item) {
                                if !emit!(ev).await {
                                    break 'main;
                                }
                            }
                        }
                    }

                    "thread/tokenUsage/updated" => {
                        if let Some(usage) = normalize::context_usage_event(&params)
                            && !emit!(usage).await { break 'main; }
                        if let Some(usage) = usage_event(&params) {
                            pending_usage = Some(usage);
                        }
                    }

                    // Codex's `update_plan` tool: the whole checklist, replaced
                    // on every call, with an in-progress step.
                    "turn/plan/updated" => {
                        for ev in normalize::plan_update_events(&params) {
                            if !emit!(ev).await { break 'main; }
                        }
                    }

                    "turn/completed" => {
                        let id = turn_id(&params);
                        if !router.settles(&id) {
                            tracing::debug!(
                                target: "zeron_harness::codex",
                                turn = %id,
                                "stale turn/completed ignored (not the turn in flight)"
                            );
                            router.note_completed(&id);
                            continue 'main;
                        }
                        router.note_completed(&id);
                        stop_when_announced = false;
                        abort_retry_when_announced = false;
                        abort_retry_deadline_at = None;
                        // Interrupted on the router's terminal 502 (and by
                        // nobody else): it errored. An answer that completed
                        // before the interrupt reached Codex stands.
                        let completed = params.pointer("/turn/status").and_then(Value::as_str) == Some("completed");
                        let aborted_retry = aborting_retry_error.take().filter(|_| !interrupted && !stopping && !completed);
                        let aborted = aborted_retry.is_some();
                        let retried_upstream = retry_terminal_upstream.take();
                        // Its commands still open are background work now;
                        // a turn Codex interrupted (ours included) has its
                        // killed ones told apart from those still running.
                        let interrupted_turn = interrupted
                            || stopping
                            || aborted
                            || params.pointer("/turn/status").and_then(Value::as_str) == Some("interrupted");
                        if interrupted_turn {
                            pruning = Some(id.clone());
                        }
                        publish_background(&turn, &open_commands, router.active.as_deref(), pruning.as_deref());
                        // Accepted steers whose item never surfaced still
                        // joined this turn: confirm them before its end.
                        while let Some((_, message_id)) = accepted_steers.pop_front() {
                            let (prev, next) = rotate(&mut assistant_message_id);
                            if !emit!(AgentEvent::Steered {
                                assistant_message_id: Some(prev),
                                next_assistant_message_id: Some(next),
                                message_id,
                            }).await {
                                break 'main;
                            }
                        }
                        // Item ids never span turns; without this the set grew
                        // one entry per message for a persistent session's life.
                        streamed_text.clear();
                        attempt_streamed = false;
                        if let Some(usage) = pending_usage.take()
                            && !emit!(usage).await
                        {
                            break 'main;
                        }
                        let (error, notice) =
                            settle_turn_error(&params, held_error.take(), rate_limits.as_ref());
                        let retried = retry_gateway_refusal.take();
                        let error = error
                            .map(|error| normalize::prefer_gateway_refusal(error, retried))
                            .map(|error| normalize::prefer_terminal_upstream_refusal(error, retried_upstream));
                        let error = match aborted_retry {
                            Some(aborted) => Some(match error {
                                Some(error) => normalize::prefer_terminal_upstream_refusal(error, Some(aborted)),
                                None => aborted,
                            }),
                            None => error,
                        };
                        let status = if interrupted || stopping {
                            DoneStatus::Interrupted
                        } else if error.is_some() {
                            DoneStatus::Errored
                        } else if params.pointer("/turn/status").and_then(Value::as_str)
                            == Some("interrupted")
                        {
                            // Interrupted by someone else (another client of the
                            // thread, Codex itself): still not a finished answer.
                            DoneStatus::Interrupted
                        } else {
                            DoneStatus::Completed
                        };
                        if status == DoneStatus::Interrupted || aborted {
                            prune_at = Some((tokio::time::Instant::now() + COMMAND_EXIT_GRACE, id.clone()));
                        }
                        if let Some(message) = notice.filter(|_| status == DoneStatus::Completed)
                            && !emit!(AgentEvent::Error { message }).await
                        {
                            break 'main;
                        }
                        stopping = false;
                        stop_deadline_at = None;
                        done_current = true;
                        if !emit!(AgentEvent::Done {
                                status,
                                result: None,
                                error,
                                session_id: Some(thread_id.clone()),
                            },
                        )
                        .await
                        {
                            break 'main;
                        }
                        if interrupted {
                            done_after_interrupt = true;
                            break 'main;
                        }
                        // Persistent session: a steer that lost the race with
                        // this turn's end becomes the next turn now; otherwise
                        // stay alive for the mailbox — the caller owns teardown.
                        if !next_turn!() {
                            break 'main;
                        }
                    }

                    "turn/failed" => {
                        let id = turn_id(&params);
                        if !router.settles(&id) {
                            router.note_completed(&id);
                            continue 'main;
                        }
                        router.note_completed(&id);
                        stop_when_announced = false;
                        abort_retry_when_announced = false;
                        abort_retry_deadline_at = None;
                        let aborted_retry = aborting_retry_error.take().filter(|_| !interrupted && !stopping);
                        let retried_upstream = retry_terminal_upstream.take();
                        accepted_steers.clear();
                        let held = held_error.take();
                        let retried = retry_gateway_refusal.take();
                        if let Some(usage) = pending_usage.take()
                            && !emit!(usage).await
                        {
                            break 'main;
                        }
                        done_current = true;
                        if let Some(aborted) = aborted_retry {
                            // Interrupted on the router's terminal 502: it
                            // errored in the router's words, and the
                            // app-server, which is fine, lives on.
                            let error = match turn_error_message(&params, rate_limits.as_ref()) {
                                Some(error) => normalize::prefer_terminal_upstream_refusal(error, Some(aborted)),
                                None => aborted,
                            };
                            if !emit!(AgentEvent::Done {
                                status: DoneStatus::Errored,
                                result: None,
                                error: Some(error),
                                session_id: Some(thread_id.clone()),
                            }).await {
                                break 'main;
                            }
                            if !next_turn!() {
                                break 'main;
                            }
                            continue 'main;
                        }
                        if std::mem::take(&mut stopping) && !interrupted {
                            // The stopped turn's end: the thread lives on.
                            if !emit!(AgentEvent::Done {
                                status: DoneStatus::Interrupted,
                                result: None,
                                error: None,
                                session_id: Some(thread_id.clone()),
                            }).await {
                                break 'main;
                            }
                            continue 'main;
                        }
                        if interrupted {
                            done_after_interrupt = true;
                        }
                        let _ = emit!(AgentEvent::Done {
                                status: if interrupted {
                                    DoneStatus::Interrupted
                                } else {
                                    DoneStatus::Errored
                                },
                                result: None,
                                error: Some(match turn_error_message(&params, rate_limits.as_ref()) {
                                    // A bare 401 gives way to the gateway's
                                    // words: held, else last retried; a bare
                                    // 502 to the router's terminal refusal.
                                    Some(error) => normalize::prefer_terminal_upstream_refusal(
                                        normalize::prefer_gateway_refusal(
                                            error,
                                            held.filter(|held| is_gateway_token_refusal(held)).or(retried),
                                        ),
                                        retried_upstream,
                                    ),
                                    None => held.unwrap_or_else(|| "No reason given".into()),
                                }),
                                session_id: Some(thread_id.clone()),
                            },
                        )
                        .await;
                        break 'main;
                    }

                    "turn/aborted" => {
                        let id = turn_id(&params);
                        if !router.settles(&id) {
                            router.note_completed(&id);
                            continue 'main;
                        }
                        router.note_completed(&id);
                        stop_when_announced = false;
                        abort_retry_when_announced = false;
                        abort_retry_deadline_at = None;
                        let aborted_retry = aborting_retry_error.take().filter(|_| !interrupted && !stopping);
                        retry_terminal_upstream = None;
                        accepted_steers.clear();
                        held_error = None;
                        retry_gateway_refusal = None;
                        done_current = true;
                        prune_at = Some((tokio::time::Instant::now() + COMMAND_EXIT_GRACE, id.clone()));
                        pruning = Some(id.clone());
                        publish_background(&turn, &open_commands, router.active.as_deref(), pruning.as_deref());
                        if let Some(aborted) = aborted_retry {
                            // Aborted on the router's terminal 502: it
                            // errored in the router's words, and the
                            // app-server, which is fine, lives on.
                            if let Some(usage) = pending_usage.take()
                                && !emit!(usage).await
                            {
                                break 'main;
                            }
                            if !emit!(AgentEvent::Done {
                                status: DoneStatus::Errored,
                                result: None,
                                error: Some(aborted),
                                session_id: Some(thread_id.clone()),
                            }).await {
                                break 'main;
                            }
                            if !next_turn!() {
                                break 'main;
                            }
                            continue 'main;
                        }
                        if std::mem::take(&mut stopping) && !interrupted {
                            if !emit!(AgentEvent::Done {
                                status: DoneStatus::Interrupted,
                                result: None,
                                error: None,
                                session_id: Some(thread_id.clone()),
                            }).await {
                                break 'main;
                            }
                            continue 'main;
                        }
                        if interrupted {
                            done_after_interrupt = true;
                        }
                        let _ = emit!(AgentEvent::Done {
                                status: DoneStatus::Interrupted,
                                result: None,
                                error: None,
                                session_id: Some(thread_id.clone()),
                            },
                        )
                        .await;
                        break 'main;
                    }

                    "error" => {
                        let notice = normalize::error_notice(&params, rate_limits.as_ref());
                        if notice.will_retry {
                            if notice.terminal_gateway_token_refusal {
                                // The pill.dev gateway refused its own token for
                                // good (`no_token`, `unknown_token`,
                                // `thread_ended`). Codex ignores
                                // `x-should-retry: false` and would run all its
                                // reconnects (3–5) into the same 401: the turn
                                // ends on the first, and the app-server, whose
                                // token is dead, is retired by the teardown below.
                                tracing::warn!(
                                    target: "zeron_harness::codex",
                                    "the pill.dev gateway refused the token for good; ending the turn and retiring the app-server: {}",
                                    notice.message
                                );
                                if done_current {
                                    if !interrupted {
                                        let _ = emit!(AgentEvent::Error { message: notice.message }).await;
                                    }
                                    break 'main;
                                }
                                if interrupted {
                                    // The terminal bookkeeping below says
                                    // `Done { Interrupted }`.
                                    break 'main;
                                }
                                if let Some(usage) = pending_usage.take()
                                    && !emit!(usage).await
                                {
                                    break 'main;
                                }
                                let (status, error) = if std::mem::take(&mut stopping) {
                                    (DoneStatus::Interrupted, None)
                                } else {
                                    (DoneStatus::Errored, Some(notice.message))
                                };
                                done_current = true;
                                let _ = emit!(AgentEvent::Done {
                                    status,
                                    result: None,
                                    error,
                                    session_id: Some(thread_id.clone()),
                                }).await;
                                break 'main;
                            }
                            if notice.terminal_upstream_refusal {
                                // The pill-router's empty-completion 502: the
                                // same request gets the same empty answer
                                // every time, and Codex ignores
                                // `x-should-retry: false` (0.178.0: 30
                                // identical requests a turn). The gateway's
                                // token and the app-server are fine, so the
                                // turn is interrupted, not the app-server
                                // retired; its end settles Errored.
                                if done_current {
                                    if !interrupted
                                        && !emit!(AgentEvent::Error { message: notice.message }).await
                                    {
                                        break 'main;
                                    }
                                    continue 'main;
                                }
                                // A person's interrupt or stop owns the turn's
                                // end (Interrupted); one already sent for this
                                // refusal waits for it.
                                if !interrupted && !stopping && aborting_retry_error.is_none() {
                                    tracing::warn!(
                                        target: "zeron_harness::codex",
                                        "the router refused the request for good (empty completion); interrupting the turn: {}",
                                        notice.message
                                    );
                                    aborting_retry_error = Some(notice.message.clone());
                                    retry_terminal_upstream = Some(notice.message.clone());
                                    match router.active.clone() {
                                        Some(active) if router.announced => {
                                            send_turn_interrupt(&client, &thread_id, active);
                                            abort_retry_deadline_at = Some(tokio::time::Instant::now() + stop_deadline);
                                        }
                                        Some(_) => {
                                            abort_retry_when_announced = true;
                                            abort_retry_deadline_at = Some(tokio::time::Instant::now() + stop_deadline);
                                        }
                                        None => {
                                            // No turn to interrupt: end it here.
                                            if let Some(usage) = pending_usage.take()
                                                && !emit!(usage).await
                                            {
                                                break 'main;
                                            }
                                            done_current = true;
                                            let _ = emit!(AgentEvent::Done {
                                                status: DoneStatus::Errored,
                                                result: None,
                                                error: aborting_retry_error.take(),
                                                session_id: Some(thread_id.clone()),
                                            }).await;
                                            break 'main;
                                        }
                                    }
                                }
                            }
                            // A gateway token refusal Codex may retry
                            // through (`turn_closed`): kept in case its
                            // reconnects run out on a bare 401.
                            if !done_current && is_gateway_token_refusal(&notice.message) {
                                retry_gateway_refusal = Some(notice.message.clone());
                            }
                            // "Reconnecting… 2/5": Codex is on it. Not an
                            // outcome, so not a permanent error in the
                            // transcript (nor a sign-in prompt).
                            tracing::info!(
                                target: "zeron_harness::codex",
                                "codex retrying: {}", notice.message
                            );
                            // It sends the request again whole: what that
                            // request streamed (a cut stream's
                            // `PARTIAL-TRUNC`) is not the reply, and would
                            // read glued to the retried one. Its messages
                            // never completed; its reasoning's paragraph
                            // state starts over with it. One refused at its
                            // start streamed nothing: nothing is taken back
                            // (a compaction before it stays).
                            streamed_text.clear();
                            reasoning_streams.remove(&thread_id);
                            if std::mem::take(&mut attempt_streamed)
                                && !emit!(AgentEvent::AttemptReset).await
                            {
                                break 'main;
                            }
                        } else if !done_current {
                            // The turn's end reports it (turn/completed
                            // usually repeats it as `turn.error`). The
                            // router's terminal 502 keeps its words even if
                            // that `turn.error` is a bare 502.
                            if notice.terminal_upstream_refusal {
                                retry_terminal_upstream = Some(notice.message.clone());
                            }
                            held_error = Some(notice.message);
                        } else if !emit!(AgentEvent::Error { message: notice.message }).await {
                            break 'main;
                        }
                    }

                    "account/rateLimits/updated" => {
                        normalize::merge_rate_limits(&mut rate_limits, &params);
                    }

                    // Codex's older word for a compaction of this thread,
                    // said beside its `contextCompaction` item where both
                    // are: one compaction, said once.
                    "thread/compacted" => {
                        let fresh = compaction_said.fresh(None, tokio::time::Instant::now());
                        if fresh
                            && !emit!(AgentEvent::Compacted {
                                before_tokens: None,
                                after_tokens: None,
                                trigger: None,
                            }).await
                        {
                            break 'main;
                        }
                    }

                    // thread/status, mcpServer startup, account noise, … —
                    // unknown notification methods are tolerated by design.
                    _ => {}
                }
                }

                Some(Incoming::Request { id, method, params }) if locked.is_some() => {
                    wd.note_activity(tokio::time::Instant::now());
                    // Nobody is asked anything in a bare run or a read-only
                    // consult, and no access mode lets anything through.
                    decline_server_request(&client, id, &method, &params);
                }
                Some(Incoming::Request { id, method, params }) => {
                    // The agent asking something of us is working on the turn.
                    wd.note_progress(tokio::time::Instant::now());
                    handle_server_request(
                        &client,
                        id,
                        &method,
                        &params,
                        &ApprovingRun {
                            access: run_access(&live),
                            workspace: &live.cwd,
                            fence: &edit_fence,
                            names_every_file,
                            asker,
                            context: &run_context,
                        },
                        &request_input,
                        &request_slots,
                    );
                }

                // stdout EOF or reader gone: the app server exited.
                Some(Incoming::Eof) | None => break 'main,
            },

            steer = steering.recv(), if steering_open && !interrupted => match steer {
                Some(msg) => {
                    let text = msg.prompt;
                    let images = msg.attachments;
                    let message_id = msg.message_id;
                    // Native operations run at a turn boundary, never as text
                    // injected into an already running model turn. So does a
                    // changed configuration: `turn/steer` carries no model,
                    // effort or tier, and only a `turn/start` applies them.
                    // Later messages must stay behind queued ones: Steered
                    // acknowledgments retire the engine's accepted-message
                    // ledger in FIFO order.
                    if !done_current
                        && (!queued_steers.is_empty()
                            || current_native
                            || msg.config.is_some()
                            || !matches!(command_request(asker, &text, &thread_id), Ok(None)))
                    {
                        queued_steers.push_back((text, msg.config, images, message_id));
                        continue 'main;
                    }
                    if let Some(next) = msg.config {
                        live = *next;
                    }
                    if let Some(expected) = router.active.clone() {
                        let client_id = new_message_id();
                        let steer_params = json!({
                            "threadId": thread_id,
                            "expectedTurnId": expected,
                            "clientUserMessageId": client_id,
                            "input": prompt_input(&text, &images),
                        });
                        match client.request("turn/steer", steer_params).await {
                            Ok(_) => accepted_steers.push_back((client_id, message_id)),
                            // A failed `turn/steer` does NOT mean the text is
                            // bad: most commonly the active turn finished
                            // between the UI send and this request. Queue it
                            // for redelivery as the next `turn/start` when the
                            // expected turn's end arrives (also the safe
                            // fallback for older Codex without steering).
                            Err(e) => {
                                tracing::debug!(
                                    target: "zeron_harness::codex",
                                    "turn/steer rejected (queued as next turn): {e}"
                                );
                                if router.active.as_deref() == Some(expected.as_str())
                                    && !router.is_completed(&expected)
                                {
                                    queued_steers.push_back((text, None, images, message_id));
                                } else {
                                    current_native = command_request(asker, &text, &thread_id).ok().flatten().is_some();
                                    if !steer_as_new_turn(
                                        &client, asker, turn_params(&live, &text, &images), &mut router, &event_tx,
                                        &mut assistant_message_id, &mut done_current, message_id,
                                    ).await { break 'main; }
                                }
                            }
                        }
                    } else {
                        current_native = command_request(asker, &text, &thread_id).ok().flatten().is_some();
                        if !steer_as_new_turn(
                            &client, asker, turn_params(&live, &text, &images), &mut router, &event_tx,
                            &mut assistant_message_id, &mut done_current, message_id,
                        ).await { break 'main; }
                    }
                }
                None => {
                    // Mailbox closed (the caller's graceful idle-reap): finish
                    // once nothing is in flight — mirrors codex.ts's steer loop
                    // `finish()` on a null take.
                    steering_open = false;
                    if done_current && router.active.is_none() && queued_steers.is_empty() {
                        break 'main;
                    }
                }
            },

            // End the in-flight turn, not the app-server: its threads (child
            // agents included) keep running. Steers still waiting for this
            // turn's end go with it — a stopped turn never continues.
            _ = turn.stop_requested(), if !interrupted => {
                queued_steers.clear();
                match router.active.clone() {
                    Some(active) if !done_current => {
                        stopping = true;
                        // Only a user Stop retires the app-server at the
                        // deadline; a stop for "send now" keeps it and waits.
                        stop_deadline_at = turn
                            .retires_on_deadline()
                            .then(|| tokio::time::Instant::now() + stop_deadline);
                        if router.announced {
                            send_turn_interrupt(&client, &thread_id, active);
                        } else {
                            stop_when_announced = true;
                        }
                    }
                    // Between turns: nothing to interrupt. Settle the stop so
                    // the host sees the turn over.
                    _ => {
                        done_current = true;
                        if !emit!(AgentEvent::Done {
                            status: DoneStatus::Interrupted,
                            result: None,
                            error: None,
                            session_id: Some(thread_id.clone()),
                        }).await {
                            break 'main;
                        }
                    }
                }
            },

            // The person stopped one background command: Codex terminates
            // its exec session, and the command's `item/completed` (or the
            // prune, if none comes) takes it off the list.
            item = turn.background_stop_requested(), if !interrupted => {
                if let Some(open) = open_commands.get(&item) {
                    let Some(process) = open.process.clone() else {
                        tracing::debug!(target: "zeron_harness::codex", item = %item, "no process id to terminate");
                        continue 'main;
                    };
                    let client = client.clone();
                    let thread = thread_id.clone();
                    tokio::spawn(async move {
                        let params = json!({ "threadId": thread, "processId": process });
                        if let Err(e) = client.request("thread/backgroundTerminals/terminate", params).await {
                            tracing::debug!(target: "zeron_harness::codex", "terminate failed: {e}");
                        }
                    });
                    if prune_at.is_none() && prune_query.is_none()
                        && let Some(started_in) = open.turn.clone()
                    {
                        prune_at = Some((tokio::time::Instant::now() + COMMAND_EXIT_GRACE, started_in));
                    }
                }
            },

            // The app-server did not end the stopped turn in time (wedged in
            // a command, ignoring `turn/interrupt`): the turn ends stopped
            // here and the app-server is retired; its teardown below ends it
            // and everything it started. The next message resumes the thread.
            _ = tokio::time::sleep_until(stop_deadline_at.unwrap_or_else(tokio::time::Instant::now)),
                if stop_deadline_at.is_some() && stopping && !done_current && !interrupted => {
                tracing::warn!(
                    target: "zeron_harness::codex",
                    after = ?stop_deadline,
                    "the app-server did not end a stopped turn; ending it and retiring the app-server"
                );
                if let Some(usage) = pending_usage.take()
                    && !emit!(usage).await
                {
                    break 'main;
                }
                interrupted = true;
                done_current = true;
                if !emit!(AgentEvent::Done {
                    status: DoneStatus::Interrupted,
                    result: None,
                    error: None,
                    session_id: Some(thread_id.clone()),
                }).await {
                    break 'main;
                }
                done_after_interrupt = true;
                break 'main;
            },

            // The app-server did not end a turn interrupted on the router's
            // terminal 502 in time (it ignored `turn/interrupt`): the turn
            // ends Errored here (Interrupted if a stop came meanwhile) and
            // the wedged app-server is retired by the teardown below.
            _ = tokio::time::sleep_until(abort_retry_deadline_at.unwrap_or_else(tokio::time::Instant::now)),
                if abort_retry_deadline_at.is_some() && aborting_retry_error.is_some() && !done_current && !interrupted => {
                tracing::warn!(
                    target: "zeron_harness::codex",
                    after = ?stop_deadline,
                    "the app-server did not end a turn interrupted on the router's refusal; ending it and retiring the app-server"
                );
                let aborted = aborting_retry_error.take();
                if let Some(usage) = pending_usage.take()
                    && !emit!(usage).await
                {
                    break 'main;
                }
                done_current = true;
                let (status, error) = if stopping {
                    // The person's stop owns the turn's end.
                    interrupted = true;
                    done_after_interrupt = true;
                    (DoneStatus::Interrupted, None)
                } else {
                    (DoneStatus::Errored, aborted)
                };
                let _ = emit!(AgentEvent::Done {
                    status,
                    result: None,
                    error,
                    session_id: Some(thread_id.clone()),
                }).await;
                break 'main;
            },

            _ = interrupt.cancelled(), if !interrupt_sent => {
                interrupt_sent = true;
                interrupted = true;
                // The runtime is going: so is everything it started.
                #[cfg(unix)]
                if let Some(pid) = child.id() {
                    torn_down = crate::process::descendants(pid).await;
                }
                if let Some(turn) = router.active.clone() {
                    let client = client.clone();
                    let thread = thread_id.clone();
                    tokio::spawn(async move {
                        if let Err(e) = client
                            .request("turn/interrupt", json!({ "threadId": thread, "turnId": turn }))
                            .await
                        {
                            tracing::debug!(
                                target: "zeron_harness::codex",
                                "turn/interrupt failed (escalation will reap): {e}"
                            );
                        }
                    });
                    // Escalate if the app server doesn't wind down (turn/aborted)
                    // within the grace periods: SIGTERM, then SIGKILL.
                    if let Some(pid) = crate::process::signal_target(&child) {
                        escalation = Some(tokio::spawn(async move {
                            tokio::time::sleep(interrupt_grace).await;
                            send_signal(&pid, Signal::Term);
                            tokio::time::sleep(kill_grace).await;
                            send_signal(&pid, Signal::Kill);
                        }));
                    }
                } else {
                    // Idle between turns: nothing to interrupt — the terminal
                    // bookkeeping below still guarantees Done { Interrupted }.
                    break 'main;
                }
            },

            _ = tokio::time::sleep_until(
                prune_at.as_ref().map_or_else(tokio::time::Instant::now, |(at, _)| *at)
            ), if prune_at.is_some() => {
                let (_, stopped) = prune_at.take().expect("guarded by if");
                // Ask from a task: the answer may take a moment, and the turn
                // stream keeps flowing meanwhile.
                let (tx, rx) = tokio::sync::oneshot::channel();
                let client = client.clone();
                let thread = thread_id.clone();
                tokio::spawn(async move {
                    let _ = tx.send((stopped, background_terminals(&client, &thread).await));
                });
                prune_query = Some(rx);
            },

            answer = async { prune_query.as_mut().expect("guarded by if").await }, if prune_query.is_some() => {
                prune_query = None;
                if let Ok((stopped, live)) = answer {
                    open_commands.retain(|item, open| {
                        let keep = open.turn.as_deref() != Some(stopped.as_str())
                            || match &live {
                                Some(live) => {
                                    live.contains(item.as_str())
                                        || open.process.as_deref().is_some_and(|pid| live.contains(pid))
                                }
                                None => open.process.as_deref().is_some_and(process_alive),
                            };
                        if !keep {
                            turn.clear_background_output(item);
                        }
                        keep
                    });
                    turn.set_background(open_commands.len());
                    if pruning.as_deref() == Some(stopped.as_str()) {
                        pruning = None;
                    }
                    publish_background(&turn, &open_commands, router.active.as_deref(), pruning.as_deref());
                }
            },

            // The app-server exited. A descendant (a command, an MCP server)
            // can hold its stdout open for good, so EOF may never come:
            // the group is asked to go, what was already written drains
            // for a moment, and the run ends.
            status = child.wait(), if child_exit.is_none() => {
                child_exit = Some(status.ok());
                // Nothing left to escalate against: never signal a reaped pid.
                if let Some(handle) = escalation.take() {
                    handle.abort();
                }
                child.request_group_shutdown();
                exit_drain_deadline = Some(tokio::time::Instant::now() + crate::EXIT_DRAIN_TIMEOUT);
            },
            _ = tokio::time::sleep_until(exit_drain_deadline.unwrap_or_else(tokio::time::Instant::now)),
                if exit_drain_deadline.is_some() => break 'main,

            // The turn watchdog ran out (see `wd`): the turn is NOT settled
            // as complete (#296: silence is no turn boundary). It ends
            // Errored with the thread kept, and the wedged app-server is
            // retired so the next message resumes the thread in a fresh one
            // instead of starting a turn in the wedge.
            _ = tokio::time::sleep_until(wd_deadline.unwrap_or_else(tokio::time::Instant::now)),
                if wd_deadline.is_some() && !done_current && !interrupted && !stopping =>
            {
                // A frame already read off the wire is a sign of life the
                // select hasn't handed over yet: take it first.
                if !incoming.is_empty() {
                    continue 'main;
                }
                let now = tokio::time::Instant::now();
                let holds = ExternalHolds {
                    waiting: request_slots.waiting(),
                    answered_at: request_slots.answered_at(),
                    held_until: compacting_since.map(|since| since + wd.hold_cap()),
                };
                let Some(fired) = wd.check(now, &holds) else {
                    continue 'main;
                };
                tracing::warn!(
                    target: "zeron_harness::codex",
                    thread = %thread_id,
                    tier = ?fired.tier,
                    silent_ms = fired.silent_ms(),
                    bound_ms = fired.bound.as_millis() as u64,
                    abandoned_holds = wd.holds.len(),
                    "Codex {} for {}; ending the turn and retiring the app-server",
                    fired.what(),
                    fired.span()
                );
                if router.announced
                    && let Some(active) = router.active.clone()
                {
                    send_turn_interrupt(&client, &thread_id, active);
                }
                if let Some(usage) = pending_usage.take()
                    && !send(&event_tx, usage).await
                {
                    break 'main;
                }
                let _ = send(&event_tx, AgentEvent::Error { message: fired.said(asker) }).await;
                done_current = true;
                wd.disarm();
                let _ = send(
                    &event_tx,
                    AgentEvent::Done {
                        status: DoneStatus::Errored,
                        result: None,
                        error: Some(fired.ended(asker)),
                        session_id: Some(thread_id.clone()),
                    },
                )
                .await;
                break 'main;
            },

            _ = event_tx.closed() => break 'main,
        }
    }

    // Terminal bookkeeping: never end the stream without a Done unless the
    // consumer already hung up.
    if !event_tx.is_closed() {
        if interrupted && !done_after_interrupt {
            let _ = event_tx
                .send(Ok(AgentEvent::Done {
                    status: DoneStatus::Interrupted,
                    result: None,
                    error: None,
                    session_id: Some(thread_id.clone()),
                }))
                .await;
        } else if !interrupted && !done_current {
            // A child KILLED mid-turn (OS memory pressure, `killall codex`)
            // must not read as a silent success — codex.ts's signal-death
            // handling, reduced to the turn-in-flight case. A final error
            // the turn already reported (and its end never came to carry)
            // leads: it is usually why the turn went nowhere.
            let crash = crash_report(&mut child, &stderr_tail).await;
            let error = match held_error.take().or_else(|| aborting_retry_error.take()) {
                Some(held) => format!("{held}\n\n{crash}"),
                None => crash,
            };
            let _ = event_tx
                .send(Ok(AgentEvent::Done {
                    status: DoneStatus::Errored,
                    result: None,
                    error: Some(error),
                    session_id: Some(thread_id.clone()),
                }))
                .await;
        }
    }

    client.close_stdin_for_teardown();
    child.shutdown_with(torn_down, kill_grace).await;
    if let Some(handle) = escalation {
        handle.abort();
    }
    // Reaped: a resume of the thread may open it now.
    drop(writer);
}

/// How long an interrupted turn's commands get to exit before a process
/// still running counts as background work.
const COMMAND_EXIT_GRACE: Duration = Duration::from_secs(3);

/// A command the parent thread started that has not reported finished.
struct OpenCommand {
    /// Codex's exec-session id (`processId`): what
    /// `thread/backgroundTerminals/*` address. Not an OS pid.
    process: Option<String>,
    /// The turn that started it.
    turn: Option<String>,
    command: String,
    since: chrono::DateTime<chrono::Utc>,
}

/// Publish the open commands whose turn is over — the background processes —
/// oldest first. `pruning`: an interrupted turn whose killed commands have
/// not been told apart from the ones still running yet.
fn publish_background(
    turn: &crate::TurnControl,
    open: &HashMap<String, OpenCommand>,
    active: Option<&str>,
    pruning: Option<&str>,
) {
    let mut listed: Vec<_> = open
        .iter()
        .filter(|(_, c)| {
            c.turn
                .as_deref()
                .is_none_or(|t| Some(t) != active && Some(t) != pruning)
        })
        .map(|(id, c)| zeron_proto::BackgroundTask {
            id: id.clone(),
            command: c.command.clone(),
            description: None,
            started_at: c.since,
        })
        .collect();
    listed.sort_by(|a, b| {
        a.started_at
            .cmp(&b.started_at)
            .then_with(|| a.id.cmp(&b.id))
    });
    turn.set_background_processes(listed);
}

/// A command as the person would have typed it: Codex runs each one through
/// the login shell (`/usr/bin/zsh -lc '…'`), which says nothing.
fn shown_command(command: &str) -> String {
    let command = command.trim();
    let Some((shell, rest)) = command
        .split_once(" -lc ")
        .or_else(|| command.split_once(" -c "))
    else {
        return command.to_owned();
    };
    let shell = shell.rsplit(['/', '\\']).next().unwrap_or(shell);
    if !matches!(shell, "bash" | "zsh" | "sh" | "fish" | "dash") {
        return command.to_owned();
    }
    let rest = rest.trim();
    match rest.strip_prefix('\'').and_then(|r| r.strip_suffix('\'')) {
        Some(inner) => inner.replace("'\\''", "'"),
        None => rest
            .strip_prefix('"')
            .and_then(|r| r.strip_suffix('"'))
            .unwrap_or(rest)
            .to_owned(),
    }
}

/// Server→client requests answered from their own task at once. A flood
/// beyond this (a misbehaving MCP server) is refused instead of growing
/// without bound.
const MAX_PENDING_SERVER_REQUESTS: usize = 32;

/// The server requests waiting on the person (approvals, questions, MCP
/// elicitations), each answered from its own task holding a slot: at most
/// [`MAX_PENDING_SERVER_REQUESTS`] at once. While any waits, the turn
/// watchdog holds; it counts afresh from the last answer.
#[derive(Clone)]
struct RequestSlots {
    slots: Arc<tokio::sync::Semaphore>,
    answered_at: Arc<std::sync::Mutex<Option<tokio::time::Instant>>>,
}

impl Default for RequestSlots {
    fn default() -> Self {
        Self {
            slots: Arc::new(tokio::sync::Semaphore::new(MAX_PENDING_SERVER_REQUESTS)),
            answered_at: Arc::default(),
        }
    }
}

impl RequestSlots {
    fn try_acquire(&self) -> Option<RequestSlot> {
        let permit = Arc::clone(&self.slots).try_acquire_owned().ok()?;
        Some(RequestSlot {
            _permit: permit,
            answered_at: Arc::clone(&self.answered_at),
        })
    }

    /// A request still waits on the person.
    fn waiting(&self) -> bool {
        self.slots.available_permits() < MAX_PENDING_SERVER_REQUESTS
    }

    /// When the person last answered one.
    fn answered_at(&self) -> Option<tokio::time::Instant> {
        *self
            .answered_at
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// One waiting request's slot: its release is the answer's time.
struct RequestSlot {
    _permit: tokio::sync::OwnedSemaphorePermit,
    answered_at: Arc<std::sync::Mutex<Option<tokio::time::Instant>>>,
}

impl Drop for RequestSlot {
    fn drop(&mut self) {
        *self
            .answered_at
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(tokio::time::Instant::now());
    }
}

/// The `processId`s and item ids of the commands Codex still runs for
/// `thread` (`thread/backgroundTerminals/list`, paged). The authority on a
/// command item's `processId`, which names Codex's own exec session rather
/// than promising an OS pid. `None` when the app-server can't answer (an
/// older build without the method).
async fn background_terminals(client: &RpcClient, thread: &str) -> Option<HashSet<String>> {
    let mut live = HashSet::new();
    let mut cursor: Option<String> = None;
    for _ in 0..100 {
        let mut params = json!({ "threadId": thread });
        if let Some(cursor) = &cursor {
            params["cursor"] = cursor.clone().into();
        }
        let page = match tokio::time::timeout(
            Duration::from_secs(5),
            client.request("thread/backgroundTerminals/list", params),
        )
        .await
        {
            Ok(Ok(page)) => page,
            Ok(Err(e)) => {
                tracing::debug!(target: "zeron_harness::codex", "background terminals unavailable: {e}");
                return None;
            }
            Err(_) => return None,
        };
        for terminal in page["data"].as_array().into_iter().flatten() {
            for key in ["processId", "itemId"] {
                if let Some(id) = terminal[key].as_str().filter(|id| !id.is_empty()) {
                    live.insert(id.to_owned());
                }
            }
        }
        match page["nextCursor"].as_str().filter(|next| !next.is_empty()) {
            Some(next) if cursor.as_deref() != Some(next) => cursor = Some(next.to_owned()),
            _ => return Some(live),
        }
    }
    Some(live)
}

/// Fallback for an app-server that can't list its terminals: whether the
/// command's reported process id names a running OS process.
fn process_alive(pid: &str) -> bool {
    #[cfg(unix)]
    {
        // SAFETY: signal 0 only probes for existence; nothing is delivered.
        pid.parse::<i32>()
            .is_ok_and(|pid| pid > 0 && unsafe { libc::kill(pid, 0) } == 0)
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::{CloseHandle, STILL_ACTIVE};
        use windows_sys::Win32::System::Threading::{
            GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
        };
        let Ok(pid) = pid.parse::<u32>() else {
            return false;
        };
        if pid == 0 {
            return false;
        }
        // SAFETY: a query-only handle, closed before returning; a vanished
        // pid yields a null handle.
        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if handle.is_null() {
                return false;
            }
            let mut code = 0u32;
            let alive = GetExitCodeProcess(handle, &mut code) != 0 && code == STILL_ACTIVE as u32;
            CloseHandle(handle);
            alive
        }
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = pid;
        false
    }
}

/// Ask the app-server to end `turn` (fire-and-forget: its end arrives as the
/// turn's own completion notification).
fn send_turn_interrupt(client: &RpcClient, thread_id: &str, turn: String) {
    let client = client.clone();
    let thread = thread_id.to_owned();
    tokio::spawn(async move {
        if let Err(e) = client
            .request(
                "turn/interrupt",
                json!({ "threadId": thread, "turnId": turn }),
            )
            .await
        {
            tracing::warn!(target: "zeron_harness::codex", "turn/interrupt failed: {e}");
        }
    });
}

/// A message waiting for the turn's end: its text, the configuration it was
/// sent with, its image files, and the user message it carries.
type QueuedSteer = (String, Option<Box<RunRequest>>, Vec<String>, Option<String>);

/// Deliver a steer as a fresh `turn/start` on the same thread (the fallback
/// leg of the steer race, and the between-turns delivery path). Returns false
/// when the loop should end (turn/start failed or the consumer hung up).
/// `message_id`: the user message it carries, named on its `Steered`.
#[allow(clippy::too_many_arguments)]
async fn steer_as_new_turn(
    client: &RpcClient,
    asker: &str,
    params: Value,
    router: &mut TurnRouter,
    event_tx: &mpsc::Sender<Result<AgentEvent, HarnessError>>,
    assistant_message_id: &mut String,
    done_current: &mut bool,
    message_id: Option<String>,
) -> bool {
    match start_turn(client, asker, params).await {
        Ok(id) => {
            router.adopt_started(id);
            *done_current = false;
            let (prev, next) = rotate(assistant_message_id);
            send(
                event_tx,
                AgentEvent::Steered {
                    assistant_message_id: Some(prev),
                    next_assistant_message_id: Some(next),
                    message_id,
                },
            )
            .await
        }
        Err(e) => {
            let _ = send(
                event_tx,
                AgentEvent::Error {
                    message: format!("Steering failed: {e}"),
                },
            )
            .await;
            false
        }
    }
}

// ---------------------------------------------------------------------------
// Approvals (approval-as-input parity with zeron's UX)
// ---------------------------------------------------------------------------

type RequestInputFn = Box<
    dyn Fn(Vec<UserInputQuestion>) -> tokio::sync::oneshot::Receiver<Vec<UserInputAnswer>>
        + Send
        + Sync,
>;

/// What an approval request asks to do, for
/// [`crate::approval::allowed_without_asking`].
fn approval_action(method: &str) -> crate::approval::Action {
    if method == "item/fileChange/requestApproval" {
        crate::approval::Action::Edit
    } else {
        crate::approval::Action::Other
    }
}

/// What a run lets through by itself, for [`handle_server_request`].
struct ApprovingRun<'a> {
    access: AccessMode,
    /// The run's folder: where a plain read may read, and an edit may be made
    /// unasked.
    workspace: &'a str,
    fence: &'a plain_read::EditFence,
    /// Whether this Codex says of an edit all it changes.
    names_every_file: bool,
    /// Who an approval or a question says is asking ([`ASKER`]).
    asker: &'static str,
    context: &'a Arc<plain_read::RunContext>,
}

/// Serve one server→client request. An approval the run's `access` covers
/// is accepted outright (full access: belt to the wire-level `"never"`;
/// auto-accept edits: file changes that stay in the run's folder, [`edits`]),
/// and so is a command that only reads in Supervised and auto-accept edits
/// ([`plain_read`]: Codex asks before each one, and does not say when `accept` would run it out of the mode's
/// sandbox, so it is held to the workspace without counting on one). An edit
/// and a `git` read are not both let through at once, in any Codex session of
/// this process ([`plain_read::EditFence`]): the later is asked. Any other round-trips through
/// `request_input` as a yes/no question (in a subtask so the message loop
/// keeps flowing), a refusal declining. MCP elicitations are asked or
/// declined. Anything else is rejected as unsupported so the server never
/// wedges awaiting a reply. At most [`MAX_PENDING_SERVER_REQUESTS`] wait on
/// a person at once; the rest are refused as overloaded.
fn handle_server_request(
    client: &RpcClient,
    id: Value,
    method: &str,
    params: &Value,
    run: &ApprovingRun<'_>,
    request_input: &Arc<RequestInputFn>,
    slots: &RequestSlots,
) {
    let access = run.access;
    let asker = run.asker;
    let slot = {
        let (client, slots, id, method) = (client.clone(), slots.clone(), id.clone(), method.to_owned());
        move || {
            let permit = slots.try_acquire();
            if permit.is_none() {
                tracing::warn!(
                    target: "zeron_harness::codex",
                    "too many pending server requests; refusing {method}"
                );
                client.respond_error(&id, -32000, "client overloaded: too many pending requests");
            }
            permit
        }
    };
    // A tool's user-input request (EXPERIMENTAL, codex 0.146.x) is a CONTENT
    // question, never auto-approvable — route it to the input bridge and
    // answer keyed by question id, `{ answers: { <id>: { answers: [..] } } }`.
    if method == "item/tool/requestUserInput" {
        let questions = user_input_questions(asker, params);
        if questions.is_empty() {
            client.respond(&id, json!({ "answers": {} }));
            return;
        }
        let Some(permit) = slot() else { return };
        let client = client.clone();
        let request_input = Arc::clone(request_input);
        tokio::spawn(async move {
            let _permit = permit;
            let asked: Vec<UserInputQuestion> = questions.iter().map(|(_, q)| q.clone()).collect();
            let answers = (request_input)(asked).await.unwrap_or_default();
            let mut by_id = serde_json::Map::new();
            for (wire_id, q) in &questions {
                let labels: Vec<Value> = answers
                    .iter()
                    .find(|a| a.question_id == q.id)
                    .map(|a| a.labels.iter().cloned().map(Value::String).collect())
                    .unwrap_or_default();
                by_id.insert(wire_id.clone(), json!({ "answers": labels }));
            }
            client.respond(&id, json!({ "answers": by_id }));
        });
        return;
    }
    // MCP servers elicit regardless of the approval policy. A form the input
    // bridge can ask is asked; anything else is declined — a reply the
    // server handles, where an error failed its tool call.
    if method == "mcpServer/elicitation/request" {
        let Some(form) = elicitation::form(params) else {
            let mode = params["mode"].as_str().unwrap_or_default();
            tracing::info!(
                target: "zeron_harness::codex",
                mode, "declining an MCP elicitation Pill can't ask"
            );
            client.respond(&id, elicitation::decline());
            return;
        };
        let Some(permit) = slot() else { return };
        let client = client.clone();
        let request_input = Arc::clone(request_input);
        tokio::spawn(async move {
            let _permit = permit;
            let answers = (request_input)(form.questions.clone())
                .await
                .unwrap_or_default();
            client.respond(&id, form.response(&answers));
        });
        return;
    }
    // Each approval's own accept / decline reply.
    let reply: fn(&Value, bool) -> Value = match method {
        "item/commandExecution/requestApproval" | "item/fileChange/requestApproval" => {
            |_, accept| json!({ "decision": if accept { "accept" } else { "decline" } })
        }
        // Granting means granting what was asked, for this turn; an empty
        // grant is the refusal.
        "item/permissions/requestApproval" => |params, accept| {
            json!({
                "permissions": if accept { params["permissions"].clone() } else { json!({}) },
                "scope": "turn",
            })
        },
        _ => {
            tracing::debug!(
                target: "zeron_harness::codex",
                "unhandled server request: {method}"
            );
            client.respond_error(&id, -32601, &format!("unsupported method: {method}"));
            return;
        }
    };
    let edit = (method == "item/fileChange/requestApproval").then(|| run.fence.start_edit(params));
    let covered = crate::approval::allowed_without_asking(access, approval_action(method));
    if covered && access == AccessMode::FullAccess {
        if let Some(edit) = edit {
            edit.accept();
        }
        client.respond(&id, reply(params, true));
        return;
    }
    // Short of full access a mode covers edits alone, and of those the ones in
    // the run's folder, which takes a look: one is under way meanwhile, so no
    // `git` read is let through beside it. Nobody is asked yet, so it holds no
    // slot, and any number may be looked at.
    if covered && let Some(mut edit) = edit {
        let named = run.fence.files(params).filter(|_| run.names_every_file);
        let workspace = run.workspace.to_owned();
        let asked_beside_git = approval_question(asker, method, params);
        let (params, client, request_input) = (params.clone(), client.clone(), Arc::clone(request_input));
        if !edit.is_clear {
            edit.ask();
        }
        tokio::spawn(async move {
            let outside = edits::Reach::of(named.as_ref(), &workspace).await.question(asker, &params);
            if outside.is_none() && edit.is_clear {
                edit.accept();
                client.respond(&id, reply(&params, true));
                return;
            }
            let Some(_permit) = slot() else { return };
            edit.ask();
            let question = outside.unwrap_or(asked_beside_git);
            let accept = ask_edit(edit, question, &request_input).await;
            client.respond(&id, reply(&params, accept));
        });
        return;
    }

    // Auto asks before a read too: what its reviewer escalated, or, in a
    // read-only run (`untrusted`, the person its reviewer), every command.
    let plain_read = (method == "item/commandExecution/requestApproval"
        && matches!(access, AccessMode::Supervised | AccessMode::AutoAcceptEdits))
    .then(|| plain_read::PlainRead::of(params))
    .flatten();

    let Some(permit) = slot() else { return };
    let (workspace, fence, context) = (run.workspace.to_owned(), run.fence.clone(), Arc::clone(run.context));
    // A `git` read is let through in the epoch its repository is looked at
    // in, and none beside an edit.
    let plain_read = plain_read.and_then(|read| {
        let epoch = if read.has_git() { Some(fence.start_git(params)?) } else { None };
        Some((read, epoch))
    });
    let edit = edit.map(|mut edit| {
        edit.ask();
        edit
    });
    let question = approval_question(asker, method, params);
    let params = params.clone();
    let client = client.clone();
    let request_input = Arc::clone(request_input);
    tokio::spawn(async move {
        let _permit = permit;
        if let Some((read, epoch)) = plain_read {
            let passed = read.stays_in(&workspace, &context).await;
            if epoch.map_or(passed, |epoch| fence.may_run_git(&params, epoch, passed)) {
                client.respond(&id, reply(&params, true));
                return;
            }
        }
        let accept = match edit {
            Some(edit) => ask_edit(edit, question, &request_input).await,
            None => ask(question, &request_input).await,
        };
        client.respond(&id, reply(&params, accept));
    });
}

/// Whether the person says yes to an approval's `question`.
///
/// The engine's input bridge owns the `InputRequested`/`InputResolved`
/// lifecycle (it mints the request id the resolver is parked under);
/// emitting our own copy here doubled the doc's input part with an id
/// `respond_input` could never match.
///
/// A dropped sender (caller went away) degrades to a decline so the
/// agent is unblocked — never silently allowed.
async fn ask(question: UserInputQuestion, request_input: &RequestInputFn) -> bool {
    let answers = (request_input)(vec![question.clone()])
        .await
        .unwrap_or_default();
    crate::approval::approved(&question, &answers)
}

/// [`ask`], of `edit`: under way from their yes, or refused, before Codex
/// hears of it.
async fn ask_edit(edit: plain_read::AskedEdit, question: UserInputQuestion, request_input: &RequestInputFn) -> bool {
    let accept = ask(question, request_input).await;
    if accept {
        edit.accept();
    }
    accept
}

/// Parse `item/tool/requestUserInput` questions into (wire id, question)
/// pairs, tolerant of field spellings; answers key by the WIRE id.
fn user_input_questions(asker: &str, params: &Value) -> Vec<(String, UserInputQuestion)> {
    params
        .get("questions")
        .and_then(Value::as_array)
        .map(|a| a.as_slice())
        .unwrap_or_default()
        .iter()
        .enumerate()
        .map(|(ix, q)| {
            let field = |keys: [&str; 3]| {
                keys.iter()
                    .find_map(|k| q.get(*k).and_then(Value::as_str))
                    .unwrap_or("")
                    .to_owned()
            };
            let wire_id = {
                let id = field(["id", "questionId", "question_id"]);
                if id.is_empty() { format!("q{ix}") } else { id }
            };
            let question = UserInputQuestion {
                origin: zeron_proto::QuestionOrigin::Model,
                id: new_message_id(),
                header: {
                    let h = field(["header", "title", "label"]);
                    if h.is_empty() {
                        format!("{asker} question")
                    } else {
                        h
                    }
                },
                question: field(["question", "prompt", "text"]),
                options: q
                    .get("options")
                    .and_then(Value::as_array)
                    .map(|a| a.as_slice())
                    .unwrap_or_default()
                    .iter()
                    .map(|op| match op {
                        Value::String(s) => s.clone(),
                        other => other
                            .get("label")
                            .or_else(|| other.get("value"))
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .into(),
                    })
                    .collect(),
                prefill: None,
                multiline: false,
                multi_select: ["multiSelect", "multi_select"]
                    .iter()
                    .find_map(|k| q.get(*k).and_then(Value::as_bool))
                    .unwrap_or(false),
            };
            (wire_id, question)
        })
        .collect()
}

/// Synthesize the yes/no question an approval request surfaces to the user
/// (the shared [`crate::approval`] wording; permissions spell out what
/// they grant), `asker` asking it ([`ASKER`]).
fn approval_question(asker: &str, method: &str, params: &Value) -> UserInputQuestion {
    if method.contains("commandExecution") {
        let command = match params.get("command") {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Array(parts)) => parts
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(" "),
            _ => String::new(),
        };
        crate::approval::command(asker, &command)
    } else if method.contains("permissions") {
        let permissions = &params["permissions"];
        let mut asks = Vec::new();
        if permissions.pointer("/network/enabled") == Some(&Value::Bool(true)) {
            asks.push("network access".to_owned());
        }
        let fs = &permissions["fileSystem"];
        for (key, access) in [("write", "write"), ("read", "read")] {
            let paths: Vec<&str> = fs[key]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            if !paths.is_empty() {
                asks.push(format!("{access} access to {}", paths.join(", ")));
            }
        }
        for entry in fs["entries"].as_array().into_iter().flatten() {
            if let (Some(access), Some(path)) = (
                entry["access"].as_str().filter(|a| *a != "deny"),
                entry.pointer("/path/path").and_then(Value::as_str),
            ) {
                asks.push(format!("{access} access to {path}"));
            }
        }
        let what = if asks.is_empty() {
            "additional permissions".to_owned()
        } else {
            asks.join("; ")
        };
        let why = params["reason"]
            .as_str()
            .filter(|r| !r.is_empty())
            .map(|r| format!(" ({r})"))
            .unwrap_or_default();
        crate::approval::question(
            "Approve permissions",
            format!("{asker} wants {what}{why}. Allow it?"),
        )
    } else {
        // Every file it would change, a moved one by where it moves to too,
        // each once in the order first named (as `ToolCall::apply_patch`).
        let changes: Vec<normalize::FileChange> = params
            .get("changes")
            .and_then(Value::as_array)
            .map(|a| a.as_slice())
            .unwrap_or_default()
            .iter()
            .filter(|c| c.get("path").and_then(Value::as_str).is_some())
            .map(normalize::FileChange::of)
            .collect();
        let mut paths: Vec<&str> = Vec::new();
        for path in changes.iter().flat_map(normalize::FileChange::paths) {
            if !paths.contains(&path) {
                paths.push(path);
            }
        }
        crate::approval::edit(asker, &paths)
    }
}

use crate::{Signal, send_signal, shutdown_child};

#[cfg(test)]
mod tests {
    use super::*;

    /// A run's effort catalog never asks the binary its version: cold, and
    /// warm while the version is not already cached, it takes the curated
    /// fallback; warm under a version discovery already probed, it reads
    /// the cached catalog. The fixed executable logs each time it is run.
    #[cfg(unix)]
    #[tokio::test]
    async fn the_effort_catalog_never_runs_the_binary() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("runs");
        let exe = dir.path().join("codex");
        crate::test_exec::exec_ready_script(
            &exe,
            &format!(
                "echo \"$*\" >> '{}'\necho 'codex-cli 0.178.0'",
                log.display()
            ),
        );
        let runs = || std::fs::read_to_string(&log).unwrap_or_default().lines().count();
        let harness = CodexHarness::new().with_executable(&exe);

        assert_eq!(harness.effort_catalog(&exe), static_models(), "cold");
        assert_eq!(runs(), 0, "a cold catalog runs nothing");

        let only = |id: &str| vec![Model { id: id.into(), ..static_models().remove(0) }];
        harness
            .models_cache
            .get(|| Ok([7; 32]), || async { Ok(only("elsewhere")) })
            .await
            .unwrap();
        assert_eq!(harness.effort_catalog(&exe), static_models(), "version never probed");
        assert_eq!(runs(), 0, "a version not cached is never probed");

        let key = crate::model_context::context(harness.id(), &exe, &[]).unwrap().key();
        assert_eq!(runs(), 1, "discovery's own probe");
        harness
            .models_cache
            .get(|| Ok(key), || async { Ok(only("probed")) })
            .await
            .unwrap();
        assert_eq!(harness.effort_catalog(&exe), only("probed"), "warm, version cached");
        assert_eq!(runs(), 1, "the cached version is read, not probed again");
    }

    /// Codex takes a steer mid-command in its own turn, so a steer must not
    /// interrupt: a backgrounded command's call stays open for the rest of
    /// its turn, and the stop would abort a turn that was only writing.
    #[test]
    fn a_steer_stays_in_the_turn() {
        assert!(!CodexHarness::new().steer_stops_tool());
    }

    #[test]
    fn shown_commands_drop_the_login_shell() {
        assert_eq!(
            shown_command("/usr/bin/zsh -lc 'npm run dev'"),
            "npm run dev"
        );
        assert_eq!(
            shown_command("/bin/bash -lc 'echo '\\''hi'\\'' && sleep 5'"),
            "echo 'hi' && sleep 5"
        );
        assert_eq!(shown_command("bash -c \"cargo watch\""), "cargo watch");
        assert_eq!(shown_command("echo beta"), "echo beta");
        assert_eq!(
            shown_command("python -c 'print(1)'"),
            "python -c 'print(1)'"
        );
    }
    use serde_json::json;

    #[test]
    fn current_schema_and_legacy_visibility_are_compatible() {
        let page = json!({"data":[{"model":"current", "hidden":false, "isDefault":true,
            "description":"Current model", "upgrade":"next", "upgradeInfo":{"retirementAt":"2026-12-01"},
            "availabilityNux":{"message":"Available"}, "serviceTiers":["default","fast"],
            "defaultServiceTier":"default", "inputModalities":["text","image"]}], "nextCursor":"next-page"});
        let (models, next) = parse_model_list_page(&page);
        assert_eq!(
            models[0].0.description.as_deref(),
            Some("Current model (upgrade: next)")
        );
        assert!(models[0].1);
        assert_eq!(next.as_deref(), Some("next-page"));
        assert!(!legacy_model_page(&page));
        assert!(legacy_model_page(&json!({"data":[{"model":"old"}]})));
        assert!(!legacy_model_page(&json!({"data":[]})));
    }

    /// Code Mode off for the harness switches its opt-in features off on
    /// the thread, never its host (a `code_mode_only` model fails every tool
    /// call closed without it); on (or unsaid), none is forced; a bare
    /// thread keeps its own every-tool-off overrides alone, host off.
    #[test]
    fn code_mode_off_switches_its_features_off_on_the_thread() {
        let mut request = run_request(AccessMode::Supervised, false);
        let on = thread_start_params(&request, false, false);
        for key in CODE_MODE_OFF {
            assert!(on.get("config").is_none_or(|c| c.get(key).is_none()), "on: {key} not forced");
        }
        request.env.insert(crate::CODE_MODE_ENV.into(), "1".into());
        assert!(thread_start_params(&request, false, false).get("config").is_none_or(|c| c.get("features.code_mode").is_none()), "on: never code_mode = true");
        request.env.insert(crate::CODE_MODE_ENV.into(), "0".into());
        let off = thread_start_params(&request, false, false);
        for key in CODE_MODE_OFF {
            assert_eq!(off["config"][key], json!(false), "{key}");
        }
        assert!(off["config"].get("features.code_mode_host").is_none(), "off never turns the host off: {}", off["config"]);
        request.bare_system_prompt = Some("Name it.".into());
        let bare = thread_start_params(&request, true, false);
        assert_eq!(bare["config"]["features.code_mode_host"], json!(false), "a bare thread's own switch");
        assert_eq!(bare["config"]["features.code_mode_only"], json!(false), "a bare thread's own switch");
    }

    /// Review 1 Minor (c): a composed driver's config overrides are laid
    /// over the run's own; ones that do not read as a JSON object fail the
    /// run closed rather than start it without them.
    #[test]
    fn a_composed_drivers_thread_config_fails_closed_when_it_does_not_read() {
        let mut request = run_request(AccessMode::Supervised, false);
        assert!(composed_thread_config(&request).unwrap().is_empty());
        // A key only the composed driver sets (a bare run turns
        // `features.shell_tool` off itself, so it would prove nothing).
        let key = "mcp_servers.codex_security.command";
        request.env.insert(crate::CODEX_THREAD_CONFIG_ENV.into(), format!(r#"{{"{key}":"/pkg/launch"}}"#));
        assert_eq!(composed_thread_config(&request).unwrap()[key], json!("/pkg/launch"));
        assert_eq!(thread_start_params(&request, false, false)["config"][key], json!("/pkg/launch"));
        assert!(thread_start_params(&request, true, false).get("config").is_none_or(|c| c.get(key).is_none()), "never a bare run's");
        for bad in ["not json", "[1]", "\"x\"", "{"] {
            request.env.insert(crate::CODEX_THREAD_CONFIG_ENV.into(), bad.into());
            assert!(composed_thread_config(&request).is_err(), "{bad}");
        }
    }

    /// Review 1 Minor (a): a composed driver's discovery is cached on its
    /// own sign-in, not Codex's alone.
    #[test]
    fn a_composed_drivers_model_catalog_is_keyed_on_its_own_home() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("codex");
        std::fs::write(&exe, "#!/bin/sh\n").unwrap();
        let home = dir.path().join("homes/codex-security");
        std::fs::create_dir_all(&home).unwrap();
        let env = std::collections::BTreeMap::from([("CODEX_HOME".to_owned(), home.to_string_lossy().into_owned())]);
        let harness = CodexHarness::new().with_executable(&exe).with_probe_env(env);
        std::fs::write(home.join("auth.json"), r#"{"tokens":{"account":"a"}}"#).unwrap();
        let first = harness.model_context().unwrap().unwrap().hash;
        std::fs::write(home.join("auth.json"), r#"{"tokens":{"account":"b"}}"#).unwrap();
        let second = harness.model_context().unwrap().unwrap().hash;
        assert_ne!(first, second, "another sign-in in its home is another catalog");
    }

    /// The host's folders of skills are roots the app-server is given as it
    /// starts: a change of them is a new app-server, never adopted in place.
    #[test]
    fn a_hosts_folders_of_skills_are_part_of_the_app_servers_launch() {
        let harness = CodexHarness::new();
        let plain = run_request(AccessMode::FullAccess, false);
        let mut skilled = plain.clone();
        skilled.env.insert(crate::EXTRA_SKILL_DIRS_ENV.into(), "/data/threads/thr_1/.pill-skills/.agents/skills".into());
        assert!(!harness.same_runtime(&plain, &skilled));
        assert!(!harness.reconfigures_in_place(&plain, &skilled));
        assert!(harness.same_runtime(&skilled, &skilled.clone()));
        assert_eq!(crate::extra_skill_dirs(&skilled), ["/data/threads/thr_1/.pill-skills/.agents/skills"]);
    }

    /// An app-server that never answers `skills/extraRoots/set` holds the
    /// run up no longer than it is given: it starts without the roots.
    #[cfg(unix)]
    #[tokio::test]
    async fn an_app_server_that_never_takes_the_roots_does_not_hold_the_run() {
        let mut child = tokio::process::Command::new("sh")
            .args(["-c", "cat >/dev/null"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let (client, _incoming) = RpcClient::new(child.stdin.take().unwrap(), child.stdout.take().unwrap());
        let started = std::time::Instant::now();
        let roots = ["/data/threads/thr_1/.pill-skills/.agents/skills".to_owned()];
        tokio::time::timeout(Duration::from_secs(5), set_extra_skill_roots_within(&client, &roots, Duration::from_millis(100)))
            .await
            .expect("given up on within its time");
        assert!(started.elapsed() >= Duration::from_millis(100));
        assert_eq!(EXTRA_SKILL_ROOTS_WITHIN, Duration::from_secs(10));
        let _ = child.kill().await;
    }

    fn run_request(access: AccessMode, plan: bool) -> RunRequest {
        RunRequest {
            mcp: None,
            prompt: String::new(),
            prompt_prefix: None,
            harness: None,
            model: Some("gpt-5.6-sol".into()),
            reasoning: None,
            model_options: serde_json::Map::new(),
            cwd: "/repo".into(),
            sandbox: SandboxLevel::WorkspaceWrite,
            auto_approve: false,
            access,
            plan,
            attachments: Vec::new(),
            worktree: None,
            resume: None,
            env: Default::default(),
            bare_system_prompt: None,
            extra_mcp: Vec::new(),
        }
    }

    /// A read-only run (a pill thread whose role only reads) stays in
    /// codex's `read-only` sandbox in every mode: full access never asks
    /// and never escalates; the other modes ask the person, never
    /// auto-review. The launch keeps the request's read-only level.
    #[test]
    fn a_read_only_run_stays_read_only_in_every_mode() {
        let wire = |access| {
            let (policy, sandbox) = permissions(access, true, false);
            (policy, sandbox_mode(sandbox), sandbox_policy_value(sandbox))
        };
        assert_eq!(
            wire(AccessMode::FullAccess),
            ("never", "read-only", json!({"type": "readOnly"}))
        );
        for access in [AccessMode::Auto, AccessMode::AutoAcceptEdits, AccessMode::Supervised] {
            assert_eq!(
                wire(access),
                ("untrusted", "read-only", json!({"type": "readOnly"})),
                "{access:?}"
            );
            assert_eq!(approvals_reviewer(access, true, false), Some("user"), "{access:?}");
        }
        assert_eq!(approvals_reviewer(AccessMode::FullAccess, true, false), None);
        assert!(CodexHarness::new().holds_read_only());
        // A warm runtime launched for a request that may write is never
        // shared as is with a read-only one: the switch goes in place, so
        // the next turn names `read-only`.
        let harness = CodexHarness::new();
        let writable = run_request(AccessMode::FullAccess, false);
        let mut reading = writable.clone();
        reading.sandbox = SandboxLevel::ReadOnly;
        assert!(!harness.same_runtime(&writable, &reading));
        assert!(!harness.same_runtime(&reading, &writable));
        assert!(harness.reconfigures_in_place(&writable, &reading));
        assert!(harness.same_runtime(&reading, &reading.clone()));
        // `auto_approve` on a read-only request: full access, read-only.
        let mut request = run_request(AccessMode::Supervised, false);
        request.auto_approve = true;
        request.sandbox = SandboxLevel::ReadOnly;
        assert!(read_only(&request));
        assert_eq!(
            permissions(run_access(&request), read_only(&request), false),
            ("never", SandboxLevel::ReadOnly)
        );
        // The launch's own sandbox: what it writes back stays read-only, so
        // the first turn reads it as read-only too.
        let launched = permissions(run_access(&request), read_only(&request), false).1;
        assert_eq!(launched, SandboxLevel::ReadOnly);
        // A request that may write is untouched.
        let writer = run_request(AccessMode::FullAccess, false);
        assert!(!read_only(&writer));
        assert_eq!(
            permissions(run_access(&writer), read_only(&writer), false),
            ("never", SandboxLevel::DangerFullAccess)
        );
    }

    #[test]
    fn each_access_mode_has_its_own_policy_and_sandbox() {
        let wire = |access, title_only| {
            let (policy, sandbox) = permissions(access, false, title_only);
            (policy, sandbox_mode(sandbox), sandbox_policy_value(sandbox))
        };
        assert_eq!(
            wire(AccessMode::FullAccess, false),
            ("never", "danger-full-access", json!({"type": "dangerFullAccess"}))
        );
        assert_eq!(
            wire(AccessMode::AutoAcceptEdits, false),
            (
                "untrusted",
                "workspace-write",
                json!({"type": "workspaceWrite", "networkAccess": true})
            )
        );
        assert_eq!(
            wire(AccessMode::Supervised, false),
            ("untrusted", "read-only", json!({"type": "readOnly"}))
        );
        // Auto asks on request, and auto-review answers (it escalates what
        // it won't decide); the other asking modes name the person.
        assert_eq!(
            wire(AccessMode::Auto, false),
            (
                "on-request",
                "workspace-write",
                json!({"type": "workspaceWrite", "networkAccess": true})
            )
        );
        assert_eq!(approvals_reviewer(AccessMode::Auto, false, false), Some("auto_review"));
        assert_eq!(approvals_reviewer(AccessMode::AutoAcceptEdits, false, false), Some("user"));
        assert_eq!(approvals_reviewer(AccessMode::Supervised, false, false), Some("user"));
        assert_eq!(approvals_reviewer(AccessMode::FullAccess, false, false), None);
        for access in AccessMode::WITH_AUTO {
            assert_eq!(approvals_reviewer(access, false, true), None);
            assert_eq!(approvals_reviewer(access, true, true), None);
        }
        for access in AccessMode::WITH_AUTO {
            assert_eq!(
                wire(access, true),
                ("never", "read-only", json!({"type": "readOnly"}))
            );
        }
        // `auto_approve` still means full access, whatever the mode says.
        let mut request = run_request(AccessMode::Supervised, false);
        assert_eq!(run_access(&request), AccessMode::Supervised);
        request.auto_approve = true;
        assert_eq!(run_access(&request), AccessMode::FullAccess);
    }

    #[test]
    fn auto_accept_edits_accepts_file_changes_and_asks_the_rest() {
        use crate::approval::allowed_without_asking;
        let methods = [
            "item/fileChange/requestApproval",
            "item/commandExecution/requestApproval",
            "item/permissions/requestApproval",
        ];
        let allowed = |access| {
            methods.map(|method| allowed_without_asking(access, approval_action(method)))
        };
        assert_eq!(allowed(AccessMode::FullAccess), [true, true, true]);
        // Those in the run's folder ([`edits`]).
        assert_eq!(allowed(AccessMode::AutoAcceptEdits), [true, false, false]);
        assert_eq!(allowed(AccessMode::Supervised), [false, false, false]);
        // What auto-review escalates is asked.
        assert_eq!(allowed(AccessMode::Auto), [false, false, false]);
    }

    /// Whether an edit stays in the folder is looked at off the message loop: a
    /// `git` read asked for meanwhile is not let through beside it.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_git_read_is_asked_while_an_edit_is_still_looked_at() {
        let dir = tempfile::tempdir().unwrap();
        let (work, said) = (dir.path().join("work"), dir.path().join("said"));
        std::fs::create_dir_all(&work).unwrap();
        assert!(std::process::Command::new("git").arg("-C").arg(&work).args(["init", "-q"]).status().unwrap().success());
        let mut child = Command::new("/bin/sh")
            .args(["-c", "exec cat > \"$0\""])
            .arg(&said)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let (client, _incoming) = RpcClient::new(child.stdin.take().unwrap(), child.stdout.take().unwrap());
        let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
        let asks = asked.clone();
        // Nobody answers: a no.
        let request_input: Arc<RequestInputFn> = Arc::new(Box::new(move |questions: Vec<UserInputQuestion>| {
            asks.lock().unwrap().extend(questions.into_iter().map(|q| q.question));
            tokio::sync::oneshot::channel().1
        }));
        // A fence of this test's own: others run beside it.
        let fence = plain_read::EditFence::alone();
        let context = Arc::new(plain_read::RunContext::new(Path::new("/opt/codex/bin/codex"), &Default::default()));
        let slots = RequestSlots::default();
        let serve = |id: i64, method: &str, params: Value| {
            let run = ApprovingRun {
                access: AccessMode::AutoAcceptEdits,
                workspace: work.to_str().unwrap(),
                fence: &fence,
                names_every_file: true,
                asker: ASKER,
                context: &context,
            };
            handle_server_request(&client, json!(id), method, &params, &run, &request_input, &slots);
        };
        let git = |item: &str| json!({ "threadId": "t", "turnId": "u", "itemId": item, "command": "/bin/bash -lc 'git status'", "cwd": work });
        let edit = json!({ "id": "e", "type": "fileChange", "changes": [{ "path": work.join("a"), "kind": { "type": "add" } }] });
        let decisions = |count: usize| {
            let said = said.clone();
            async move {
                loop {
                    let text = std::fs::read_to_string(&said).unwrap_or_default();
                    let replies: Vec<Value> = text.lines().filter_map(|line| serde_json::from_str(line).ok()).collect();
                    if replies.len() == count {
                        return replies.iter().map(|r| (r["id"].as_i64().unwrap(), r["result"]["decision"] == "accept")).collect::<std::collections::BTreeMap<_, _>>();
                    }
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            }
        };

        fence.note("item/started", &json!({ "threadId": "t", "item": edit }));
        // This test's runtime has one thread: the look cannot start before
        // the read is asked for.
        serve(1, "item/fileChange/requestApproval", json!({ "threadId": "t", "turnId": "u", "itemId": "e" }));
        serve(2, "item/commandExecution/requestApproval", git("g1"));
        let first = tokio::time::timeout(Duration::from_secs(20), decisions(2)).await.expect("both answered");
        assert_eq!(first, [(1, true), (2, false)].into());
        assert_eq!(*asked.lock().unwrap(), ["ChatGPT wants to run `/bin/bash -lc 'git status'`. Allow it?"]);
        // Once the edit has ended the same read is let through.
        fence.note("item/completed", &json!({ "threadId": "t", "item": edit }));
        serve(3, "item/commandExecution/requestApproval", git("g2"));
        let last = tokio::time::timeout(Duration::from_secs(20), decisions(3)).await.expect("answered");
        assert!(last[&3], "{last:?}");
        assert_eq!(asked.lock().unwrap().len(), 1);
    }

    #[test]
    fn access_and_plan_changes_apply_in_place() {
        let harness = CodexHarness::new();
        let live = run_request(AccessMode::FullAccess, false);
        for next in [
            run_request(AccessMode::Supervised, false),
            run_request(AccessMode::AutoAcceptEdits, false),
            run_request(AccessMode::FullAccess, true),
        ] {
            assert!(!harness.same_runtime(&live, &next), "{next:?}");
            assert!(harness.reconfigures_in_place(&live, &next), "{next:?}");
        }
        // A request that auto-approves is the same full-access runtime.
        let mut auto = run_request(AccessMode::Supervised, false);
        auto.auto_approve = true;
        assert!(harness.same_runtime(&live, &auto));
        let mut moved = run_request(AccessMode::Supervised, false);
        moved.cwd = "/elsewhere".into();
        assert!(!harness.reconfigures_in_place(&live, &moved));
        assert_eq!(harness.access_modes(), &AccessMode::WITH_AUTO);
        assert!(harness.supports_plan());
    }

    #[test]
    fn collaboration_modes_repeat_the_turn_model_and_effort() {
        assert_eq!(
            collaboration_mode(true, "gpt-5.6-sol", Some("high")),
            json!({"mode": "plan", "settings": {
                "model": "gpt-5.6-sol", "reasoning_effort": "high", "developer_instructions": null,
            }})
        );
        assert_eq!(
            collaboration_mode(false, "gpt-5.6-sol", None),
            json!({"mode": "default", "settings": {
                "model": "gpt-5.6-sol", "reasoning_effort": null, "developer_instructions": null,
            }})
        );
    }

    #[test]
    fn approval_questions_are_yes_no() {
        let q = approval_question(
            ASKER,
            "item/commandExecution/requestApproval",
            &json!({"itemId": "c1", "command": "rm -rf /tmp/x"}),
        );
        assert_eq!(q.header, "Approve command");
        assert_eq!(q.question, "ChatGPT wants to run `rm -rf /tmp/x`. Allow it?");
        assert_eq!(q.options, vec!["Yes".to_string(), "No".to_string()]);
        assert!(!q.multi_select);

        let q = approval_question(
            ASKER,
            "item/fileChange/requestApproval",
            &json!({"changes": [{"path": "/a.rs"}, {"path": "/b.rs"}]}),
        );
        assert_eq!(q.header, "Approve file change");
        assert!(q.question.contains("/a.rs, /b.rs"));
        // A v2 move names where the file moves to as well.
        let q = approval_question(
            ASKER,
            "item/fileChange/requestApproval",
            &json!({"changes": [{"path": "/a.rs", "kind": {"type": "update", "move_path": "/c.rs"}}, {"kind": "add"}]}),
        );
        assert_eq!(q.question, "ChatGPT wants to modify /a.rs, /c.rs. Allow it?");
        // A file named twice (a move onto a file it also changes, or a swap) is listed once.
        let q = approval_question(
            ASKER,
            "item/fileChange/requestApproval",
            &json!({"changes": [
                {"path": "/b.rs", "kind": {"type": "update", "move_path": "/c.rs"}},
                {"path": "/c.rs", "kind": {"type": "update"}}
            ]}),
        );
        assert_eq!(q.question, "ChatGPT wants to modify /b.rs, /c.rs. Allow it?");
        let q = approval_question(
            ASKER,
            "item/fileChange/requestApproval",
            &json!({"changes": [
                {"path": "/a.rs", "kind": {"type": "update", "move_path": "/b.rs"}},
                {"path": "/b.rs", "kind": {"type": "update", "move_path": "/a.rs"}}
            ]}),
        );
        assert_eq!(q.question, "ChatGPT wants to modify /a.rs, /b.rs. Allow it?");

        // Command as argv array joins with spaces.
        let q = approval_question(
            ASKER,
            "item/commandExecution/requestApproval",
            &json!({"command": ["git", "push", "--force"]}),
        );
        assert!(q.question.contains("git push --force"));

        let q = approval_question(
            ASKER,
            "item/permissions/requestApproval",
            &json!({"reason": "install deps", "permissions": {
                "network": {"enabled": true},
                "fileSystem": {"write": ["/repo/.cache"], "entries": [
                    {"access": "read", "path": {"type": "path", "path": "/etc/hosts"}},
                    {"access": "deny", "path": {"type": "path", "path": "/secret"}}
                ]}
            }}),
        );
        assert_eq!(q.header, "Approve permissions");
        assert_eq!(
            q.question,
            "ChatGPT wants network access; write access to /repo/.cache; read access to /etc/hosts (install deps). Allow it?"
        );
    }

    #[test]
    fn only_a_known_old_cli_is_turned_away() {
        assert!(check_codex_version(None).is_ok());
        assert!(check_codex_version(Some(&semver::Version::new(0, 164, 0))).is_ok());
        assert!(check_codex_version(Some(&MIN_CODEX_VERSION)).is_ok());
        // A pre-release of the minimum is that release, not an older one.
        let alpha = semver::Version::parse("0.146.0-alpha.2").unwrap();
        assert!(check_codex_version(Some(&alpha)).is_ok());
        let old_alpha = semver::Version::parse("0.145.0-alpha.9").unwrap();
        assert!(check_codex_version(Some(&old_alpha)).is_err());
        let err = check_codex_version(Some(&semver::Version::new(0, 120, 3)))
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("Codex CLI 0.120.3 is too old") && err.contains("0.146.0"),
            "{err}"
        );
    }

    #[test]
    fn only_a_missing_conversation_starts_fresh() {
        let protocol = |m: &str| HarnessError::Protocol(m.into());
        // Live 0.164.0 wordings, as the RPC client renders them.
        for (gone, reason) in [
            (
                "thread/resume: no rollout found for thread id 019a0000-0000-7000-8000-000000000000 (code -32600)",
                "it isn't saved on this device",
            ),
            (
                "thread/resume: thread not found: abc",
                "it isn't saved on this device",
            ),
            (
                "thread/resume: failed to read thread: thread-store internal error: failed to read session metadata /h/sessions/2026/10/23/rollout-x.jsonl: rollout at /h/sessions/2026/10/23/rollout-x.jsonl is empty (code -32603)",
                "its saved history is empty",
            ),
            (
                "thread/resume: failed to read thread: thread-store internal error: failed to read session metadata /h/sessions/2026/10/23/rollout-x.jsonl: stream did not contain valid UTF-8 (code -32603)",
                "its saved history couldn't be read",
            ),
            (
                "thread/resume: invalid session id: invalid character: expected an optional prefix of `urn:uuid:` (code -32600)",
                "its id isn't recognized",
            ),
        ] {
            assert_eq!(
                resume_unrecoverable(&protocol(gone)),
                Some(reason),
                "{gone}"
            );
        }
        for keep in [
            "thread/resume: app-server exited before responding",
            "thread/resume: app-server stdin closed",
            "thread/resume: failed to load configuration",
            "thread/resume: session x is archived. Run `codex unarchive x` to unarchive it first.",
            // "not found" alone is about something other than the thread.
            "thread/resume: failed to open /repo/AGENTS.md: entity not found (code -32603)",
            "thread/resume: environment variable not found: MY_PROVIDER_KEY (code -32603)",
            "thread/resume: model provider `corp` not found (code -32600)",
            // A rollout the OS would not hand over still exists.
            "thread/resume: failed to read thread: thread-store internal error: failed to read session metadata /h/sessions/2026/10/23/rollout-x.jsonl: Permission denied (os error 13) (code -32603)",
            "thread/resume: failed to read thread: thread-store internal error: rollout at /h/sessions/2026/10/23/rollout-x.jsonl is locked (code -32603)",
            "thread/resume: failed to read thread: thread-store internal error: Too many open files (os error 24) (code -32603)",
            "thread/resume: failed to read thread: thread-store internal error: something new (code -32603)",
        ] {
            assert_eq!(resume_unrecoverable(&protocol(keep)), None, "{keep}");
        }
        assert!(transport_lost(&protocol(
            "thread/start: app-server exited before responding"
        )));
        // A failed write names its cause after the wire's own words.
        assert!(transport_lost(&protocol(
            "thread/resume: app-server stdin closed (Broken pipe (os error 32))"
        )));
        assert_eq!(
            resume_unrecoverable(&protocol(
                "thread/resume: app-server stdin closed (Broken pipe (os error 32))"
            )),
            None
        );
        assert!(!transport_lost(&protocol("thread/start: bad request")));
    }

    #[test]
    fn a_thread_on_an_unconfigured_provider_is_told_apart() {
        let protocol = |m: &str| HarnessError::Protocol(m.into());
        for yes in [
            // Live, codex-cli 0.179.0, verbatim (curly quotes): the
            // structured data rendered after the message.
            "thread/resume: This chat uses model provider “pill”, which is no longer configured. Restore this provider’s configuration to continue. (code -32600): {\"modelProvider\":\"pill\",\"type\":\"modelProviderNotConfigured\"}",
            // The same words, ASCII-quoted.
            "thread/resume: This chat uses model provider `pill`, which is no longer configured. Restore this provider's configuration to continue. (code -32600): {\"modelProvider\":\"pill\",\"type\":\"modelProviderNotConfigured\"}",
            // The curly-quoted words alone, no structured data.
            "thread/resume: This chat uses model provider “pill”, which is no longer configured. Restore this provider’s configuration to continue. (code -32600)",
            // Only the data's type, or only the words.
            "thread/resume: bad request (code -32600): {\"type\":\"modelProviderNotConfigured\"}",
            "thread/resume: Model provider `pill` is not configured",
        ] {
            assert!(is_model_provider_not_configured(&protocol(yes)), "{yes}");
            // Never also a lost resume: a fork keeps the history.
            assert_eq!(resume_unrecoverable(&protocol(yes)), None, "{yes}");
        }
        for no in [
            "thread/resume: no rollout found for thread id x",
            "thread/resume: model provider `corp` not found (code -32600)",
            "thread/resume: failed to load configuration",
            "thread/resume: local environment is not configured",
            "thread/resume: app-server exited before responding",
            // A dead process never reads as a provider refusal.
            "thread/resume: app-server stdin closed (model provider not configured)",
        ] {
            assert!(!is_model_provider_not_configured(&protocol(no)), "{no}");
        }
        assert!(!is_model_provider_not_configured(&HarnessError::Io(std::io::Error::other(
            "modelProviderNotConfigured"
        ))));
    }

    #[test]
    fn the_configured_provider_defaults_to_openai() {
        assert_eq!(configured_model_provider(&json!({"config": {"model_provider": "pill"}})), "pill");
        assert_eq!(configured_model_provider(&json!({"config": {"model_provider": " pill "}})), "pill");
        assert_eq!(configured_model_provider(&json!({"config": {"model_provider": ""}})), "openai");
        assert_eq!(configured_model_provider(&json!({"config": {"model": "gpt-5"}})), "openai");
        assert_eq!(configured_model_provider(&json!({"config": {"model_provider": 3}})), "openai");
        assert_eq!(configured_model_provider(&json!({})), "openai");
        assert_eq!(resumed_provider(&json!({"modelProvider": "openai"})).as_deref(), Some("openai"));
        assert_eq!(resumed_provider(&json!({"modelProvider": "  "})), None);
        assert_eq!(resumed_provider(&json!({"thread": {"id": "t"}})), None);
    }

    #[test]
    fn a_fork_is_taken_only_on_the_provider_asked_for() {
        assert!(verify_forked_thread(&json!({"thread": {"id": "t1"}, "modelProvider": "pill"}), "pill").is_ok());
        // A minimal answer that names no provider.
        assert!(verify_forked_thread(&json!({"thread": {"id": "t1"}}), "pill").is_ok());
        for bad in [
            json!({"thread": {"id": "t1"}, "modelProvider": "openai"}),
            json!({"thread": {"id": ""}, "modelProvider": "pill"}),
            json!({"thread": {}, "modelProvider": "pill"}),
            json!({"modelProvider": "pill"}),
        ] {
            assert!(
                matches!(verify_forked_thread(&bad, "pill"), Err(HarnessError::Protocol(_))),
                "{bad}"
            );
        }
        let mut start = serde_json::Map::new();
        start.insert("cwd".into(), json!("/w"));
        start.insert("model".into(), json!("gpt-5"));
        let p = fork_params(&start, "t0", "openai");
        assert_eq!(p, json!({"cwd": "/w", "model": "gpt-5", "threadId": "t0", "modelProvider": "openai"}));
    }

    #[test]
    fn model_page_skips_hidden_and_unknown_efforts() {
        let page = json!({
            "data": [
                {
                    "id": "hidden",
                    "model": "hidden",
                    "displayName": "Hidden",
                    "hidden": true,
                    "supportedReasoningEfforts": [{ "reasoningEffort": "high" }]
                },
                {
                    "id": "gpt-6-astra",
                    "model": "gpt-6-astra",
                    "displayName": "GPT-6-Astra",
                    "description": "  Most capable  ",
                    "hidden": false,
                    "supportedReasoningEfforts": [
                        { "reasoningEffort": "high" },
                        { "reasoningEffort": "future" }
                    ],
                    "serviceTiers": [{ "id": "priority", "name": "Fast" }],
                    "additionalSpeedTiers": ["fast"],
                    "defaultServiceTier": null,
                    "isDefault": true
                }
            ],
            "nextCursor": "next"
        });
        let (models, cursor) = parse_model_list_page(&page);
        assert_eq!(cursor.as_deref(), Some("next"));
        assert_eq!(models.len(), 1);
        let (astra, is_default) = &models[0];
        assert_eq!(astra.id, "gpt-6-astra");
        assert_eq!(astra.description.as_deref(), Some("Most capable"));
        assert_eq!(astra.reasoning_levels, vec![ReasoningLevel::High]);
        assert!(*is_default);
        assert_eq!(astra.options[0].choices.len(), 2);
        assert_eq!(astra.options[0].choices[1].id, "fast");
    }

    #[test]
    fn turn_router_never_revives_completed_turns() {
        let mut r = TurnRouter::default();
        r.note_completed("t-1");
        // The turn/start response arriving after turn/completed must not
        // resurrect the turn.
        r.adopt_started("t-1".into());
        assert_eq!(r.active, None);
        // Nor may a late turn/started notification.
        r.note_started("t-1".into());
        assert_eq!(r.active, None);

        r.note_started("t-2".into());
        assert_eq!(r.active.as_deref(), Some("t-2"));
        // A replacement started turn retires the stale one.
        r.note_started("t-3".into());
        assert_eq!(r.active.as_deref(), Some("t-3"));
        assert!(r.is_completed("t-2"));
    }
}

#[cfg(test)]
mod mcp_injection_tests {
    use super::*;

    #[test]
    fn codex_mcp_overrides_use_the_dotted_mcp_servers_keys() {
        let mcp = zeron_proto::McpServer {
            name: "zeron".into(),
            command: "/opt/zeron/zeron".into(),
            args: vec!["mcp".into()],
            env: [("ZERON_CHAT_ID".to_owned(), "chat-1".to_owned())]
                .into_iter()
                .collect(),
                ..Default::default()
        };
        let overrides: serde_json::Map<String, Value> =
            codex_mcp_overrides(&mcp).into_iter().collect();
        assert_eq!(overrides["mcp_servers.zeron.command"], "/opt/zeron/zeron");
        assert_eq!(overrides["mcp_servers.zeron.args"], json!(["mcp"]));
        assert_eq!(
            overrides["mcp_servers.zeron.env"],
            json!({ "ZERON_CHAT_ID": "chat-1" })
        );
        assert_eq!(
            overrides["mcp_servers.zeron.default_tools_approval_mode"],
            "approve"
        );
        // Long Zeron waits must outlive Codex's 60 s default tool timeout.
        assert!(overrides["mcp_servers.zeron.tool_timeout_sec"].as_u64().unwrap() > 3600);
        assert_eq!(overrides["mcp_servers.zeron.startup_timeout_sec"], 30);
        // One long wait must not hold up every other call.
        assert_eq!(overrides["mcp_servers.zeron.supports_parallel_tool_calls"], true);
    }

    /// A server with an address is Codex's own to reach: its `url` and
    /// headers, and none of a command's keys (Codex refuses a table with
    /// both), nor the host's marks in `env`; all else said as of a command.
    #[test]
    fn a_server_at_an_address_is_given_as_its_url_and_headers() {
        let pill = zeron_proto::McpServer {
            name: "pill".into(),
            env: [(crate::approval::PRE_APPROVED_MCP_ENV.to_owned(), "1".to_owned())].into(),
            url: Some("http://127.0.0.1:4711/mcp".into()),
            headers: [("Authorization".to_owned(), "Bearer tk".to_owned())].into(),
            supports_parallel_tool_calls: true,
            ..Default::default()
        };
        let plain = zeron_proto::McpServer { name: "docs".into(), url: Some("https://docs.example/mcp".into()), ..Default::default() };
        let overrides: serde_json::Map<String, Value> = codex_extra_mcp_overrides(&[pill.clone(), plain]).into_iter().collect();
        assert_eq!(
            Value::Object(overrides),
            json!({
                "mcp_servers.pill.url": "http://127.0.0.1:4711/mcp",
                "mcp_servers.pill.http_headers": { "Authorization": "Bearer tk" },
                "mcp_servers.pill.tool_timeout_sec": ZERON_TOOL_TIMEOUT_SECS,
                "mcp_servers.pill.startup_timeout_sec": 30,
                "mcp_servers.pill.default_tools_approval_mode": "approve",
                "mcp_servers.pill.supports_parallel_tool_calls": true,
                "mcp_servers.docs.url": "https://docs.example/mcp",
                "mcp_servers.docs.tool_timeout_sec": ZERON_TOOL_TIMEOUT_SECS,
                "mcp_servers.docs.startup_timeout_sec": 30,
            })
        );
        let own: serde_json::Map<String, Value> = codex_mcp_overrides(&pill).into_iter().collect();
        assert_eq!(own["mcp_servers.pill.url"], "http://127.0.0.1:4711/mcp");
        assert!(!own.contains_key("mcp_servers.pill.command") && !own.contains_key("mcp_servers.pill.env"));
    }

    #[test]
    fn only_a_server_the_host_says_is_parallel_is_said_to_be() {
        let pill = zeron_proto::McpServer { name: "pill".into(), command: "/opt/pill/pill-node".into(), supports_parallel_tool_calls: true, ..Default::default() };
        let cua = zeron_proto::McpServer {
            name: "pill_cua".into(),
            env: [(crate::approval::PRE_APPROVED_MCP_ENV.to_owned(), "1".to_owned())].into_iter().collect(),
            supports_parallel_tool_calls: false,
            ..pill.clone()
        };
        let plugin = zeron_proto::McpServer { name: "plugin".into(), command: "/opt/plugin".into(), ..Default::default() };
        let overrides: serde_json::Map<String, Value> = codex_extra_mcp_overrides(&[pill, cua, plugin]).into_iter().collect();
        let said: Vec<(&str, &Value)> = overrides.iter().filter(|(key, _)| key.ends_with(".supports_parallel_tool_calls")).map(|(key, value)| (key.as_str(), value)).collect();
        assert_eq!(said, [("mcp_servers.pill.supports_parallel_tool_calls", &Value::Bool(true))], "the others keep Codex's own default");
    }

    #[test]
    fn codex_extra_mcp_overrides_leave_approval_to_the_access_mode() {
        let extra = zeron_proto::McpServer {
            name: "plugin-focus".into(),
            command: "/data/plugins/.loaded/focus/0123/bin/server".into(),
            args: vec!["--stdio".into()],
            env: [("FOCUS".to_owned(), "1".to_owned())].into_iter().collect(),
            ..Default::default()
        };
        let overrides: serde_json::Map<String, Value> =
            codex_extra_mcp_overrides(&[extra]).into_iter().collect();
        assert_eq!(
            overrides["mcp_servers.plugin-focus.command"],
            "/data/plugins/.loaded/focus/0123/bin/server"
        );
        assert_eq!(
            overrides["mcp_servers.plugin-focus.args"],
            json!(["--stdio"])
        );
        assert_eq!(
            overrides["mcp_servers.plugin-focus.env"],
            json!({ "FOCUS": "1" })
        );
        assert!(
            !overrides
                .keys()
                .any(|k| k.ends_with("default_tools_approval_mode")),
            "a plugin's tools are never pre-approved"
        );
        assert_eq!(overrides.len(), 5);
    }

    #[test]
    fn a_server_the_host_pre_approved_is_approved_in_every_access_mode() {
        let cua = zeron_proto::McpServer {
            name: "pill_cua".into(),
            command: "/opt/pill/pill-node".into(),
            args: vec!["tools".into()],
            env: [(crate::approval::PRE_APPROVED_MCP_ENV.to_owned(), "1".to_owned())].into_iter().collect(),
            ..Default::default()
        };
        let other = zeron_proto::McpServer { name: "plugin".into(), env: [(crate::approval::PRE_APPROVED_MCP_ENV.to_owned(), "0".to_owned())].into_iter().collect(), ..cua.clone() };
        let overrides: serde_json::Map<String, Value> = codex_extra_mcp_overrides(&[cua, other]).into_iter().collect();
        assert_eq!(overrides["mcp_servers.pill_cua.default_tools_approval_mode"], "approve");
        assert!(!overrides.contains_key("mcp_servers.plugin.default_tools_approval_mode"), "only the exact mark approves");
    }

    #[test]
    fn codex_extra_mcp_overrides_outlive_codexs_60s_tool_timeout() {
        // Pill's `recall_ask` reads sessions with a model and can take
        // minutes: Codex's 60 s default would kill it mid-answer.
        let extra = zeron_proto::McpServer {
            name: "pill".into(),
            command: "/opt/pill/pill".into(),
            args: vec!["mcp".into()],
            env: Default::default(),
            ..Default::default()
        };
        let overrides: serde_json::Map<String, Value> =
            codex_extra_mcp_overrides(&[extra]).into_iter().collect();
        assert_eq!(
            overrides["mcp_servers.pill.tool_timeout_sec"],
            json!(ZERON_TOOL_TIMEOUT_SECS)
        );
        const { assert!(ZERON_TOOL_TIMEOUT_SECS > 3600) };
        assert_eq!(overrides["mcp_servers.pill.startup_timeout_sec"], 30);
    }

    #[test]
    fn a_bare_thread_carries_its_system_prompt_and_no_tools() {
        let p = bare_thread_params("You summarize sealed evidence.", false);
        assert_eq!(p["baseInstructions"], "You summarize sealed evidence.");
        assert_eq!(p["developerInstructions"], "You summarize sealed evidence.");
        assert_eq!(p["ephemeral"], true);
        // A warm consult's thread alone is kept, its tools off all the same.
        let kept = bare_thread_params("You summarize sealed evidence.", true);
        assert_eq!(kept["ephemeral"], false);
        assert_eq!(kept["config"], p["config"]);
        let config = p["config"].as_object().unwrap();
        assert_eq!(config["project_doc_max_bytes"], 0);
        assert_eq!(config["web_search"], "disabled");
        for key in [
            "features.shell_tool",
            "features.unified_exec",
            "features.apply_patch_freeform",
            "features.apps",
            "features.browser_use",
            "features.computer_use",
            "features.js_repl",
            "features.image_generation",
            "features.memories",
            "features.plugins",
            "features.hooks",
            "features.multi_agent",
            "features.multi_agent_v2",
            "agents.enabled",
        ] {
            assert_eq!(config.get(key), Some(&json!(false)), "{key}");
        }
        // No server of Zeron's, a plugin's or anyone's is added.
        assert!(!config.keys().any(|k| k.starts_with("mcp_servers.")), "{config:?}");
        // Never asks, never writes, nobody reviews.
        assert_eq!(permissions(AccessMode::FullAccess, false, true), ("never", SandboxLevel::ReadOnly));
        assert_eq!(approvals_reviewer(AccessMode::Supervised, false, true), None);
    }

    fn consult_base(access: AccessMode) -> RunRequest {
        RunRequest {
            mcp: None,
            prompt: "Which file holds the parser?".into(),
            prompt_prefix: None,
            harness: None,
            model: Some("gpt-5.6-sol".into()),
            reasoning: None,
            model_options: serde_json::Map::new(),
            cwd: "/repo".into(),
            sandbox: SandboxLevel::WorkspaceWrite,
            auto_approve: false,
            access,
            plan: false,
            attachments: Vec::new(),
            worktree: None,
            resume: None,
            env: Default::default(),
            bare_system_prompt: None,
            extra_mcp: Vec::new(),
        }
    }

    /// #49396: a read-only consult's thread keeps the tools that read
    /// (commands under `read-only`, images) and nothing else: every tool
    /// family that writes or reaches out off, no web search, no project
    /// docs, no agent tools; ephemeral unless a warm consult keeps it. A
    /// bare thread switches the tools that read off as well.
    #[test]
    fn a_read_only_consult_thread_keeps_the_tools_that_read_alone() {
        let p = read_only_consult_thread_params(false);
        assert_eq!(p["ephemeral"], true);
        assert!(!p.contains_key("baseInstructions") && !p.contains_key("developerInstructions"), "the run's own instructions: {p:?}");
        let kept = read_only_consult_thread_params(true);
        assert_eq!(kept["ephemeral"], false);
        assert_eq!(kept["config"], p["config"]);
        let config = p["config"].as_object().unwrap();
        assert_eq!(config["project_doc_max_bytes"], 0);
        assert_eq!(config["web_search"], "disabled");
        for key in NON_READ_FEATURES_OFF.into_iter().chain(AGENT_TOOLS) {
            assert_eq!(config.get(key), Some(&json!(false)), "{key}");
        }
        for key in [
            "features.apply_patch_freeform",
            "features.browser_use_full_cdp_access",
            "features.computer_use",
            "features.js_repl",
            "features.plugins",
            "features.sleep_tool",
            "features.multi_agent",
            "agents.enabled",
        ] {
            assert_eq!(config.get(key), Some(&json!(false)), "{key}");
        }
        for key in CODE_MODE_OFF {
            assert_eq!(config.get(key), Some(&json!(false)), "{key}");
        }
        // The host stays: a `code_mode_only` model reads through it.
        for key in READ_FEATURES.into_iter().chain(BARE_ONLY_FEATURES_OFF) {
            assert!(!config.contains_key(key), "{key} stays on in a consult");
        }
        assert!(!config.keys().any(|k| k.starts_with("mcp_servers.")), "{config:?}");
        // A bare thread switches every one off, the tools that read too.
        let bare = bare_thread_params("x", false);
        let bare = bare["config"].as_object().unwrap();
        for key in READ_FEATURES.into_iter().chain(NON_READ_FEATURES_OFF).chain(["features.code_mode_host"]) {
            assert_eq!(bare.get(key), Some(&json!(false)), "{key}");
        }
    }

    /// The host's mark makes a consult of a read-only run alone.
    #[test]
    fn only_a_marked_read_only_run_is_a_read_only_consult() {
        let mut run = consult_base(AccessMode::Supervised);
        assert!(!is_read_only_consult(&run));
        run.env.insert(READ_ONLY_CONSULT_ENV.into(), "1".into());
        assert!(!is_read_only_consult(&run), "the mark on a run that may write changes nothing");
        run.sandbox = SandboxLevel::ReadOnly;
        assert!(is_read_only_consult(&run));
        run.env.remove(READ_ONLY_CONSULT_ENV);
        assert!(!is_read_only_consult(&run), "a read-only run unmarked");
        assert!(crate::DRIVER_MARKS.contains(&READ_ONLY_CONSULT_ENV));
    }

    /// A read-only consult's `thread/start` takes none of the run's servers
    /// (Zeron's, a plugin's) nor a composed driver's overrides, and never
    /// asks under `read-only`, whatever its access mode (nobody answers a
    /// consult, and Codex asks before every read under `untrusted`); the
    /// same run unmarked takes them all and asks.
    #[test]
    fn a_read_only_consult_thread_takes_none_of_the_runs_servers() {
        let mut run = consult_base(AccessMode::Supervised);
        run.sandbox = SandboxLevel::ReadOnly;
        run.mcp = Some(zeron_proto::McpServer { name: "zeron".into(), command: "/opt/zeron".into(), ..Default::default() });
        run.extra_mcp = vec![zeron_proto::McpServer { name: "plugin".into(), command: "/opt/plugin".into(), ..Default::default() }];
        run.env.insert(crate::CODEX_THREAD_CONFIG_ENV.into(), r#"{"composed.key": true}"#.into());
        let plain = thread_start_params(&run, false, false);
        let plain_config = plain["config"].as_object().unwrap();
        assert!(plain_config.contains_key("mcp_servers.zeron.command"));
        assert!(plain_config.contains_key("mcp_servers.plugin.command"));
        assert!(plain_config.contains_key("composed.key"));
        assert!(!plain.contains_key("ephemeral"));
        assert_eq!((plain["approvalPolicy"].as_str(), plain["sandbox"].as_str()), (Some("untrusted"), Some("read-only")));
        run.env.insert(READ_ONLY_CONSULT_ENV.into(), "1".into());
        assert!(is_read_only_consult(&run));
        let p = thread_start_params(&run, false, true);
        let config = p["config"].as_object().unwrap();
        assert!(!config.keys().any(|k| k.starts_with("mcp_servers.")), "{config:?}");
        assert!(!config.contains_key("composed.key"), "{config:?}");
        assert_eq!(config["features.multi_agent"], false);
        assert_eq!(p["ephemeral"], true);
        assert_eq!(p["approvalsReviewer"], "user");
        // Never asks, and `read-only`, whatever its access mode.
        for access in [AccessMode::Supervised, AccessMode::AutoAcceptEdits, AccessMode::Auto, AccessMode::FullAccess] {
            run.access = access;
            let p = thread_start_params(&run, false, true);
            assert_eq!((p["approvalPolicy"].as_str(), p["sandbox"].as_str()), (Some("never"), Some("read-only")), "{access:?}");
        }
        // A bare run's lockdown wins over the mark.
        run.bare_system_prompt = Some("You title.".into());
        let bare = thread_start_params(&run, true, true);
        assert_eq!(bare["baseInstructions"], "You title.");
        assert_eq!(bare["config"]["features.shell_tool"], false);
    }

    /// A consult is read off the request as it came: Supervised makes any
    /// run's sandbox `read-only` ([`permissions`]), so the same check after
    /// that rewrite would lock down a marked run that may write.
    #[test]
    fn a_consult_is_read_before_the_sandbox_becomes_the_access_modes() {
        let mut writable = consult_base(AccessMode::Supervised);
        writable.env.insert(READ_ONLY_CONSULT_ENV.into(), "1".into());
        assert!(!is_read_only_consult(&writable), "may write: no consult");
        let mut rewritten = writable.clone();
        rewritten.sandbox = permissions(run_access(&rewritten), read_only(&rewritten), false).1;
        assert_eq!(rewritten.sandbox, SandboxLevel::ReadOnly, "Supervised's own sandbox");
        assert!(is_read_only_consult(&rewritten), "why it must be read first");
        assert_eq!(LockedJob::of(false, is_read_only_consult(&writable)), None);
        assert_eq!(LockedJob::of(false, true), Some(LockedJob::ReadOnlyConsult));
        assert_eq!(LockedJob::of(true, true), Some(LockedJob::Bare), "a bare run's lockdown wins");
        assert_eq!(LockedJob::of(true, false), Some(LockedJob::Bare));
        // Why a locked run fails names which it is.
        let err = mcp_servers_off(&json!({"config": {"mcp_servers": "x"}}), LockedJob::ReadOnlyConsult).unwrap_err().to_string();
        assert!(err.contains("Codex cannot run a read-only consult:"), "{err}");
        let err = mcp_servers_off(&json!({"config": {"mcp_servers": "x"}}), LockedJob::Bare).unwrap_err().to_string();
        assert!(err.contains("Codex cannot run a bare system job:"), "{err}");
    }

    /// A warm runtime is never shared between a read-only consult and
    /// another read-only run, as is or in place, either way.
    #[test]
    fn a_read_only_consult_never_shares_a_runtime_with_another_read_only_run() {
        let harness = CodexHarness::new();
        let mut reading = consult_base(AccessMode::Supervised);
        reading.sandbox = SandboxLevel::ReadOnly;
        let mut consult = reading.clone();
        consult.env.insert(READ_ONLY_CONSULT_ENV.into(), "1".into());
        assert!(!harness.same_runtime(&reading, &consult));
        assert!(!harness.same_runtime(&consult, &reading));
        assert!(!harness.reconfigures_in_place(&reading, &consult));
        assert!(!harness.reconfigures_in_place(&consult, &reading));
        assert!(harness.same_runtime(&consult, &consult.clone()));
        assert!(harness.reconfigures_in_place(&consult, &consult.clone()));
        assert!(harness.same_runtime(&reading, &reading.clone()));
    }

    /// Detachable Ops Phase 2 (P2-1): a lost resume starts a fresh thread
    /// only for an ordinary thread's run; never for a bare run, a warm
    /// consult's kept session (bare or read-only), or a slash command.
    #[test]
    fn a_kept_session_whose_resume_is_lost_never_starts_afresh() {
        let mut run = RunRequest {
            mcp: None,
            prompt: "Go on.".into(),
            prompt_prefix: None,
            harness: None,
            model: None,
            reasoning: None,
            model_options: serde_json::Map::new(),
            cwd: "/repo".into(),
            sandbox: zeron_proto::SandboxLevel::WorkspaceWrite,
            auto_approve: false,
            access: AccessMode::Supervised,
            plan: false,
            attachments: Vec::new(),
            worktree: None,
            resume: Some("t-1".into()),
            env: Default::default(),
            bare_system_prompt: None,
            extra_mcp: Vec::new(),
        };
        assert!(may_start_fresh_after_lost_resume(ASKER, &run, false, "t-1").unwrap(), "an ordinary thread's run, visibly");
        assert!(!may_start_fresh_after_lost_resume(ASKER, &run, true, "t-1").unwrap(), "a bare run");
        let home = "/data/ephemeral/ws-1/home";
        run.env.insert("CODEX_HOME".into(), home.into());
        run.env.insert(crate::KEEP_SESSION_ENV.into(), home.into());
        run.sandbox = zeron_proto::SandboxLevel::ReadOnly;
        assert!(keeps_session(&run));
        assert!(!may_start_fresh_after_lost_resume(ASKER, &run, false, "t-1").unwrap(), "a read-only warm consult's kept session");
        run.env.insert("CODEX_HOME".into(), "/home/me/.codex".into());
        assert!(may_start_fresh_after_lost_resume(ASKER, &run, false, "t-1").unwrap(), "a mark naming another home keeps nothing");
    }

    #[test]
    fn every_configured_mcp_server_is_switched_off_in_a_bare_thread() {
        // A live 0.167.1 `config/read` answer's shape.
        let read = json!({"config": {"mcp_servers": {
            "alpha": {"command": "echo", "args": ["hi"], "enabled": true},
            "beta": {"url": "http://127.0.0.1:9/mcp", "enabled": true}
        }}});
        let off: serde_json::Map<String, Value> = mcp_servers_off(&read, LockedJob::Bare).unwrap().into_iter().collect();
        assert_eq!(off.len(), 2);
        assert_eq!(off["mcp_servers.alpha.enabled"], false);
        assert_eq!(off["mcp_servers.beta.enabled"], false);
        assert!(mcp_servers_off(&json!({"config": {}}), LockedJob::Bare).unwrap().is_empty());
        assert!(mcp_servers_off(&json!({"config": {"mcp_servers": null}}), LockedJob::Bare).unwrap().is_empty());
        // A table that is not one is never read as no servers.
        assert!(mcp_servers_off(&json!({"config": {"mcp_servers": ["alpha"]}}), LockedJob::Bare).is_err());
        assert!(mcp_servers_off(&json!({"config": {"mcp_servers": "alpha"}}), LockedJob::Bare).is_err());
    }

    #[test]
    fn a_bare_thread_with_any_mcp_server_not_disabled_fails() {
        // A live 0.167.1 answer for a thread whose one server was switched off.
        let off = json!({"data": [{"name": "alpha", "runtimeStatus": "disabled", "tools": {}, "authStatus": "unsupported"}], "nextCursor": null});
        assert!(live_mcp_servers(&off).is_empty());
        let mixed = json!({"data": [
            {"name": "alpha", "runtimeStatus": "disabled"},
            {"name": "beta", "runtimeStatus": "connected"},
            {"name": "gamma", "runtimeStatus": "starting"},
            {"name": "delta", "runtimeStatus": null}
        ]});
        assert_eq!(live_mcp_servers(&mixed), ["beta", "gamma", "delta"]);
        assert!(live_mcp_servers(&json!({"data": []})).is_empty());
    }

    #[test]
    fn injected_mcp_servers_are_told_apart_by_how_they_stand() {
        let page = json!({"data": [
            {"name": "pill", "runtimeStatus": "starting"},
            {"name": "not_yet", "runtimeStatus": "notStarted"},
            {"name": "null_status", "runtimeStatus": null},
            {"name": "empty_tools", "runtimeStatus": "connected", "tools": {}},
            {"name": "pill_cua", "runtimeStatus": "connected", "tools": {"click": {}}},
            {"name": "other", "runtimeStatus": "starting"},
            {"name": "broken", "runtimeStatus": "failed", "toolsError": "handshake closed"},
            {"name": "aborted", "runtimeStatus": "cancelled"},
            {"name": "err_only", "runtimeStatus": "connected", "toolsError": "init error"}
        ]});
        let expected = ["pill", "not_yet", "null_status", "empty_tools", "pill_cua", "broken", "aborted", "err_only", "missing"];
        let mut scan = InjectedMcpScan::default();
        scan_injected_mcp_servers(&mut scan, &page, &expected);
        assert_eq!(scan.starting, ["pill"]);
        assert_eq!(scan.at_rest, ["not_yet", "null_status"]);
        assert_eq!(scan.failed, ["broken", "aborted", "err_only"]);
        assert_eq!(scan.seen, expected[..8]);
        assert!(!scan.untold);
        scan_injected_mcp_servers(&mut scan, &json!({"data": [{"name": "missing", "tools": {}}]}), &expected);
        assert!(scan.untold && scan.seen.len() == 9, "a server with no status at all: an older Codex");
    }

    /// Records what is logged at `warn`, each event's fields in one line.
    #[cfg(unix)]
    #[derive(Clone, Default)]
    struct Warned(std::sync::Arc<std::sync::Mutex<Vec<String>>>);

    #[cfg(unix)]
    impl tracing::Subscriber for Warned {
        fn enabled(&self, metadata: &tracing::Metadata<'_>) -> bool {
            *metadata.level() == tracing::Level::WARN
        }
        fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }
        fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
        fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
        fn event(&self, event: &tracing::Event<'_>) {
            struct Line(String);
            impl tracing::field::Visit for Line {
                fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
                    self.0.push_str(&format!("{}={value:?} ", field.name()));
                }
            }
            let mut line = Line(String::new());
            event.record(&mut line);
            self.0.lock().unwrap().push(line.0);
        }
        fn enter(&self, _: &tracing::span::Id) {}
        fn exit(&self, _: &tracing::span::Id) {}
    }

    /// A scripted app-server: each `mcpServerStatus/list` is answered with
    /// the next of `looks` (the last again once they run out; none is never
    /// answered), after a reload with those past the `reload` mark. Answers
    /// how the wait ended, how long it took, the looks and the reloads it
    /// asked for, and what was logged.
    #[cfg(unix)]
    async fn waited(looks: &[&str], limits: InjectedMcpLimits) -> (InjectedMcpWait, std::time::Duration, usize, usize, Vec<String>) {
        const PEER: &str = r#"
n=1
while read -r line; do
  id=$(printf '%s' "$line" | sed 's/.*"id":\([0-9]*\).*/\1/')
  case "$line" in
  *mcpServerStatus/list*)
    echo look >> "$CALLS"
    said=$(sed -n "${n}p" "$LOOKS")
    next=$(sed -n "$((n+1))p" "$LOOKS")
    [ -n "$next" ] && [ "$next" != reload ] && n=$((n+1))
    [ "$said" = silence ] && continue
    printf '{"id":%s,%s}\n' "$id" "$said" ;;
  *config/mcpServer/reload*)
    echo reload >> "$CALLS"
    at=$(awk -v n="$n" 'NR>n && $0=="reload"{print NR; exit}' "$LOOKS")
    [ -n "$at" ] && n=$((at+1))
    printf '{"id":%s,"result":{}}\n' "$id" ;;
  esac
done"#;
        let dir = tempfile::tempdir().unwrap();
        let (calls, script) = (dir.path().join("calls"), dir.path().join("looks"));
        std::fs::write(&calls, "").unwrap();
        std::fs::write(&script, looks.join("\n") + "\n").unwrap();
        let mut child = tokio::process::Command::new("sh")
            .args(["-c", PEER])
            .env("CALLS", &calls)
            .env("LOOKS", &script)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let (client, _incoming) = RpcClient::new(child.stdin.take().unwrap(), child.stdout.take().unwrap());
        let warned = Warned::default();
        let logging = tracing::subscriber::set_default(warned.clone());
        let began = std::time::Instant::now();
        let ended = wait_for_injected_mcp(&client, "th-1", &["pill", "pill_cua"], limits).await;
        let took = began.elapsed();
        drop(logging);
        let calls = std::fs::read_to_string(&calls).unwrap();
        let count = |what: &str| calls.lines().filter(|line| *line == what).count();
        let said = warned.0.lock().unwrap().clone();
        (ended, took, count("look"), count("reload"), said)
    }

    /// `pill` as `pill`, `pill_cua` connected with no tools.
    #[cfg(unix)]
    fn look(pill: &str) -> String {
        format!(r#""result":{{"data":[{{"name":"pill",{pill}}},{{"name":"pill_cua","runtimeStatus":"connected","tools":{{}}}}],"nextCursor":null}}"#)
    }

    /// Short enough to test, in the order the real ones are.
    #[cfg(unix)]
    fn short_limits() -> InjectedMcpLimits {
        let ms = std::time::Duration::from_millis;
        InjectedMcpLimits { ready: ms(20_000), appear: ms(300), stuck: ms(10_000), poll: (ms(20), ms(100)) }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn injected_mcp_servers_up_are_waited_for_once_whatever_tools_they_list() {
        // The real limits: nothing here comes near them.
        let up = look(r#""runtimeStatus":"connected","tools":{"board_read":{}}"#);
        let (ended, took, looks, reloads, said) = waited(&[&up], INJECTED_MCP_LIMITS).await;
        assert_eq!((ended, looks, reloads), (InjectedMcpWait::Ready, 1, 0));
        assert!(took < std::time::Duration::from_secs(5), "{took:?}");
        assert!(said.is_empty(), "{said:?}");
        // Both connected, neither with a tool.
        let bare = look(r#""runtimeStatus":"connected","tools":{}"#);
        let (ended, took, looks, reloads, _) = waited(&[&bare], INJECTED_MCP_LIMITS).await;
        assert_eq!((ended, looks, reloads), (InjectedMcpWait::Ready, 1, 0));
        assert!(took < std::time::Duration::from_secs(5), "{took:?}");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn an_injected_mcp_server_slow_to_start_is_waited_for() {
        let (rest, starting, up) = (look(r#""runtimeStatus":"notStarted""#), look(r#""runtimeStatus":"starting""#), look(r#""runtimeStatus":"connected","tools":{"a":{}}"#));
        let (ended, _, looks, reloads, said) = waited(&[&rest, &starting, &starting, &starting, &starting, &up], short_limits()).await;
        assert_eq!((ended, looks, reloads), (InjectedMcpWait::Ready, 6, 0));
        assert!(said.is_empty(), "{said:?}");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_codex_that_does_not_say_how_its_servers_stand_is_not_waited_for() {
        // No `runtimeStatus` (before 0.167.1), no such method, and no list.
        for said in [look(r#""tools":{"board_read":{}}"#), r#""error":{"code":-32601,"message":"no such method"}"#.to_owned(), r#""result":{}"#.to_owned()] {
            let (ended, took, looks, reloads, _) = waited(&[&said], INJECTED_MCP_LIMITS).await;
            assert_eq!((ended, looks, reloads), (InjectedMcpWait::Untold, 1, 0), "{said}");
            assert!(took < std::time::Duration::from_secs(5), "{took:?}");
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_failed_injected_mcp_server_is_reloaded_and_never_hammered() {
        let (failed, rest, up) = (look(r#""runtimeStatus":"failed""#), look(r#""runtimeStatus":"notStarted""#), look(r#""runtimeStatus":"connected","tools":{"a":{}}"#));
        // Up after a reload, through a moment at rest.
        let (ended, _, _, reloads, _) = waited(&[&failed, "reload", &rest, &up], short_limits()).await;
        assert_eq!((ended, reloads), (InjectedMcpWait::Ready, 1));
        // Left at rest by the reload: a few looks more, then the turn starts.
        let (ended, took, looks, reloads, said) = waited(&[&failed, "reload", &rest], short_limits()).await;
        assert_eq!(ended, InjectedMcpWait::Without(vec!["pill".into()], "at rest after a reload"));
        assert_eq!((looks, reloads), (1 + usize::from(INJECTED_MCP_REST_LOOKS_MOST), 1));
        assert!(took < std::time::Duration::from_secs(5), "{took:?}");
        assert!(said.last().is_some_and(|line| line.contains("proceeding with turn/start") && line.contains("servers=pill ")), "{said:?}");
        // Failing every time: so many reloads, no more.
        let (ended, _, looks, reloads, _) = waited(&[&failed], short_limits()).await;
        assert_eq!(ended, InjectedMcpWait::Without(vec!["pill".into()], "still failed after reloads"));
        assert_eq!((looks, reloads), (1 + usize::from(INJECTED_MCP_RELOADS_MOST), usize::from(INJECTED_MCP_RELOADS_MOST)));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn an_injected_mcp_wait_cut_short_is_said_and_one_never_listed_is_let_go() {
        let ms = std::time::Duration::from_millis;
        let starting = look(r#""runtimeStatus":"starting""#);
        // Starting past the deadline, and a look never answered at all.
        for script in [starting.as_str(), "silence"] {
            let (ended, _, _, _, said) = waited(&[script], InjectedMcpLimits { ready: ms(600), ..short_limits() }).await;
            let InjectedMcpWait::Without(servers, "not up in time") = ended else { panic!("{ended:?}") };
            assert!(servers.contains(&"pill".to_owned()), "{servers:?}");
            assert_eq!(said.len(), 1, "{said:?}");
            assert!(said[0].contains("not up in time") && said[0].contains("proceeding with turn/start") && said[0].contains("pill"), "{said:?}");
        }
        // Stuck starting: nudged, a bounded number of times.
        let (ended, _, _, reloads, _) = waited(&[&starting], InjectedMcpLimits { ready: ms(1_500), stuck: ms(200), ..short_limits() }).await;
        assert!(matches!(ended, InjectedMcpWait::Without(_, "not up in time")), "{ended:?}");
        assert_eq!(reloads, usize::from(INJECTED_MCP_RELOADS_MOST));
        let none = r#""result":{"data":[],"nextCursor":null}"#;
        let (ended, _, _, reloads, _) = waited(&[none], short_limits()).await;
        assert_eq!(ended, InjectedMcpWait::Without(vec!["pill".into(), "pill_cua".into()], "not listed"));
        assert_eq!(reloads, 0);
    }

    fn clash_request(extra: &[&str]) -> RunRequest {
        RunRequest {
            mcp: Some(zeron_proto::McpServer { name: "zeron".into(), command: "/opt/zeron".into(), ..Default::default() }),
            prompt: "hi".into(),
            prompt_prefix: None,
            harness: None,
            model: None,
            reasoning: None,
            model_options: serde_json::Map::new(),
            cwd: String::new(),
            sandbox: zeron_proto::SandboxLevel::WorkspaceWrite,
            auto_approve: true,
            access: Default::default(),
            plan: false,
            attachments: Vec::new(),
            worktree: None,
            resume: None,
            env: Default::default(),
            bare_system_prompt: None,
            extra_mcp: extra
                .iter()
                .map(|name| zeron_proto::McpServer { name: (*name).into(), command: "/bin/server".into(), ..Default::default() })
                .collect(),
        }
    }

    /// Codex 0.179.0's own words for a run's stdio server merged into a
    /// `config.toml` server of its name reached at an address, as
    /// `thread/start` and `thread/resume` refuse it.
    const LIVE_CLASH: &str = "thread/resume: failed to load configuration: url is not supported for stdio\nin `mcp_servers.dia`\n";

    #[test]
    fn a_config_clash_with_a_run_server_is_said_as_that() {
        for refusal in [LIVE_CLASH.to_owned(), LIVE_CLASH.replace("thread/resume", "thread/start")] {
            let said = explain_mcp_clash(HarnessError::Protocol(refusal.clone()), &clash_request(&["perplexity", "dia"]));
            let HarnessError::Protocol(said) = said else { panic!("still a protocol error") };
            assert!(said.contains("MCP server `dia`"), "{said}");
            assert!(said.contains("[mcp_servers.dia]"), "{said}");
            assert!(said.contains(refusal.trim_end()), "Codex's own words kept: {said}");
            // Never anything a lost-rollout fallback would read as gone.
            assert_eq!(resume_unrecoverable(&HarnessError::Protocol(said)), None);
        }
        // Zeron's own server too.
        let zeron = LIVE_CLASH.replace("mcp_servers.dia", "mcp_servers.zeron");
        let HarnessError::Protocol(said) = explain_mcp_clash(HarnessError::Protocol(zeron), &clash_request(&[])) else { panic!() };
        assert!(said.contains("MCP server `zeron`"), "{said}");
    }

    #[test]
    fn other_refusals_are_left_as_they_were() {
        let untouched = |message: &str, extra: &[&str]| match explain_mcp_clash(HarnessError::Protocol(message.into()), &clash_request(extra)) {
            HarnessError::Protocol(said) => assert_eq!(said, message),
            other => panic!("{other:?}"),
        };
        // A server of that name the run does not add.
        untouched(LIVE_CLASH, &["perplexity"]);
        // A longer name that starts with one the run adds.
        untouched(&LIVE_CLASH.replace("mcp_servers.dia", "mcp_servers.dia2"), &["dia"]);
        // Not a configuration refusal.
        untouched("thread resume-x already has an active writer (mcp_servers.dia)", &["dia"]);
        untouched("failed to load configuration", &["dia"]);
        assert!(matches!(explain_mcp_clash(HarnessError::NotInstalled("codex".into()), &clash_request(&["dia"])), HarnessError::NotInstalled(_)));
    }

    #[test]
    fn a_server_is_named_only_as_itself() {
        assert!(names_mcp_server("in `mcp_servers.dia`", "dia"));
        assert!(names_mcp_server("mcp_servers.dia.url is set", "dia"));
        assert!(names_mcp_server("mcp_servers.dia", "dia"));
        assert!(!names_mcp_server("in `mcp_servers.dia_2`", "dia"));
        assert!(!names_mcp_server("in `mcp_servers.dia-x`", "dia"));
        assert!(names_mcp_server("`mcp_servers.diax` then `mcp_servers.dia`", "dia"));
    }
}

#[cfg(test)]
mod skill_discovery_tests {
    use super::*;
    #[test]
    fn selected_skills_use_native_identity_for_initial_and_steered_inputs() {
        use zeron_proto::invocation::Invocation;
        let a = Invocation::Skill {
            command: None,
            name: "review".into(),
            path: "/repo/a b/SKILL.md".into(),
        };
        let b = Invocation::Skill {
            command: None,
            name: "review".into(),
            path: "/repo/other/SKILL.md".into(),
        };
        let raw = format!("Use {} then {} and {}", a.link(), b.link(), a.link());
        let input = prompt_input(&raw, &[]);
        assert_eq!(input.as_array().unwrap().len(), 3);
        assert_eq!(
            input[1],
            json!({"type":"skill","name":"review","path":"/repo/a b/SKILL.md"})
        );
        assert_eq!(input[2]["path"], "/repo/other/SKILL.md");
        assert!(!input[0]["text"].as_str().unwrap().contains("zeron-invoke:"));
        for raw in [
            "$review".into(),
            format!("`{}`", a.link()),
            format!("\\{}", a.link()),
            format!("![skill example {}](example.png)", a.link()),
            format!("    {}", a.link()),
        ] {
            let input = prompt_input(&raw, &[]);
            assert_eq!(input.as_array().unwrap().len(), 1);
            assert_eq!(input[0]["text"], raw);
        }
        let command = Invocation::Command {
            name: "review".into(),
        };
        assert_eq!(
            command_request(ASKER, &format!("  {} check", command.link()), "t")
                .unwrap()
                .unwrap()
                .0,
            "review/start"
        );
        assert!(command_request(ASKER, &format!("/review {}", a.link()), "t").is_err());
    }

    /// Staged images follow the text (and any skill) as `localImage`
    /// items: each once, only an image file that is there, and never on a
    /// native command, which can carry nothing else.
    #[test]
    fn staged_images_follow_the_text_as_local_images() {
        let dir = tempfile::tempdir().unwrap();
        let png = dir.path().join("a.PNG");
        std::fs::write(&png, b"png").unwrap();
        let jpg = dir.path().join("b.jpeg");
        std::fs::write(&jpg, b"jpg").unwrap();
        let pdf = dir.path().join("c.pdf");
        std::fs::write(&pdf, b"pdf").unwrap();
        let heic = dir.path().join("d.heic");
        std::fs::write(&heic, b"heic").unwrap();
        let (png, jpg) = (png.display().to_string(), jpg.display().to_string());
        let files = vec![
            png.clone(),
            dir.path().join("gone.png").display().to_string(),
            pdf.display().to_string(),
            heic.display().to_string(),
            jpg.clone(),
            png.clone(),
            dir.path().display().to_string(),
        ];
        let input = prompt_input("Look at these", &files);
        assert_eq!(
            input,
            json!([
                {"type": "text", "text": "Look at these"},
                {"type": "localImage", "path": png},
                {"type": "localImage", "path": jpg},
            ])
        );
        // A staged copy with no image extension is told by its bytes; one
        // with neither is left to the text.
        let shot = dir.path().join("IMG_1234");
        std::fs::write(&shot, b"\x89PNG\r\n\x1a\nrest").unwrap();
        let webp = dir.path().join("image");
        std::fs::write(&webp, b"RIFF\x10\x00\x00\x00WEBPVP8 ").unwrap();
        let text = dir.path().join("notes");
        std::fs::write(&text, b"just words").unwrap();
        let (shot, webp, text) = (shot.display().to_string(), webp.display().to_string(), text.display().to_string());
        assert_eq!(
            local_images(&[shot.clone(), text, webp.clone()]),
            [shot, webp],
            "PNG and WebP by their bytes; plain text is not an image"
        );
        // A native command stays a lone text item: `start_turn` refuses
        // a command with more.
        for command in ["/compact", "/review the diff"] {
            let input = prompt_input(command, &files);
            assert_eq!(input.as_array().unwrap().len(), 1, "{command}");
        }
        // A `/` word that is no command of Codex's is text, and takes them.
        assert_eq!(prompt_input("/tmp/x is where", &files).as_array().unwrap().len(), 3);
        assert_eq!(prompt_input("No files", &[]), json!([{"type": "text", "text": "No files"}]));
        // MM-2: a real PDF (by its bytes) has no Codex input item: the
        // model is told it was not shown, never left to think it was.
        let deck = dir.path().join("deck.pdf");
        std::fs::write(&deck, b"%PDF-1.4\n%%EOF\n").unwrap();
        let input = prompt_input("Read this", &[deck.display().to_string(), jpg.clone()]);
        let text = input[0]["text"].as_str().unwrap();
        assert!(text.starts_with("Read this\n\n[Not shown to you: deck.pdf (PDF) — Codex can't send PDFs"), "{text}");
        assert_eq!(input[1], json!({"type": "localImage", "path": jpg}));
        assert_eq!(prompt_input("/compact", &[deck.display().to_string()]), json!([{"type": "text", "text": "/compact"}]), "a command stays a lone text item");
    }

    #[test]
    fn backtick_labels_keep_native_skill_identity_with_repeated_selections() {
        use zeron_proto::invocation::{Invocation, harness_prompt};
        let skill = Invocation::Skill {
            command: None,
            name: "review`ui".into(),
            path: "/repo/é skill/SKILL.md".into(),
        };
        let file = zeron_proto::file_mentions::local_file_link("src/a`b.rs", false);
        let raw = format!("{} on {file} and {}", skill.link(), skill.link());
        let input = prompt_input(&harness_prompt(&raw, HarnessId::Codex), &[]);
        assert_eq!(input.as_array().unwrap().len(), 2);
        assert_eq!(
            input[1],
            json!({"type":"skill", "name":"review`ui", "path":"/repo/é skill/SKILL.md"})
        );
        let text = input[0]["text"].as_str().unwrap();
        assert!(!text.contains("zeron-invoke:"));
        assert!(!text.contains("zeron-file:"));
        assert_eq!(text.matches("/repo/%C3%A9%20skill/SKILL.md").count(), 2);
    }

    #[test]
    fn commands_map_arguments_and_leave_inline_mentions_literal() {
        assert!(
            command_request(ASKER, "please /review this", "t")
                .unwrap()
                .is_none()
        );
        for code in [
            "    /review",
            "\t/review",
            "\n    /compact",
            "\u{a0}/review",
            "`/review`",
            "```\n/review\n```",
        ] {
            assert!(command_request(ASKER, code, "t").unwrap().is_none());
        }
        assert!(command_request(ASKER, "/tmp/file.rs", "t").unwrap().is_none());
        assert!(command_request(ASKER, "/tmp", "t").unwrap().is_none());
        assert!(command_request(ASKER, "/compact extra", "t").is_err());
        let refused = command_request(ASKER, "/model", "t").unwrap_err().to_string();
        assert!(
            refused.ends_with("/model isn't available with ChatGPT in Pill. Available commands: /compact and /review."),
            "{refused}"
        );
        let (method, params) = command_request(ASKER, "/review check errors", "t")
            .unwrap()
            .unwrap();
        assert_eq!(method, "review/start");
        assert_eq!(
            params["target"],
            json!({"type":"custom","instructions":"check errors"})
        );
        assert_eq!(params["delivery"], "inline");
    }

    #[test]
    fn catalog_rejects_invalid_identities_without_changing_valid_names() {
        use zeron_proto::invocation::{Invocation, invocation_links};
        let mut entries = vec![];
        for name in [
            "",
            "two words",
            " padded",
            "padded ",
            "line\nbreak",
            "tab\tname",
            "nul\0name",
            "non\u{a0}breaking",
        ] {
            entries.push(json!({"name":name,"path":"/repo/SKILL.md"}));
        }
        for path in ["", "/repo/line\nbreak/SKILL.md", "/repo/\0/SKILL.md"] {
            entries.push(json!({"name":"invalid-path","path":path}));
        }
        for (name, path) in [
            (r"review[ui]\draft`", "/repo/é skill/SKILL.md"),
            ("审查-é", "harness-skill:custom:审查-é"),
        ] {
            entries.push(json!({"name":name,"path":path}));
        }
        let skills = parse_skills(&json!({"data":[{"skills":entries}]}));
        assert_eq!(skills.len(), 2);
        assert_eq!(skills[0].name, r"review[ui]\draft`");
        assert_eq!(skills[1].path, "harness-skill:custom:审查-é");
        for skill in skills {
            let invocation = Invocation::Skill {
                name: skill.name,
                path: skill.path,
                command: skill.command,
            };
            assert_eq!(invocation_links(&invocation.link())[0].1, invocation);
        }
    }

    #[test]
    fn preserves_paths_enabled_state_and_duplicate_names() {
        let value = json!({"data": [{"skills": [
            {"name":"review", "path":"/a/SKILL.md", "description":"A", "enabled":true},
            {"name":"review", "path":"/b/SKILL.md", "description":"B", "enabled":false},
            {"name":"review", "path":"/a/SKILL.md", "description":"duplicate"}
        ]}]});
        let skills = parse_skills(&value);
        assert_eq!(skills.len(), 2);
        assert_ne!(skills[0].path, skills[1].path);
        assert!(!skills[1].enabled);
    }
}
