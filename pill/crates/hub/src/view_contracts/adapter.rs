//! A connected integration filling a View's slot (Foundations F3): its
//! manifest's declarative adapter (`provides` + `adapters`), the profiles
//! a View may use of it, and the one way it runs.
//!
//! - **Access.** A View's slot sees an integration's profile only where
//!   [`pill_proto::resolve_integration_access`] gives it to the View's own
//!   place (its project, or Personal & Home for a Home View), as a place's
//!   own work run on the machine that keeps the profile
//!   ([`pill_proto::IntegrationWork::place_at`]): never an Allow once,
//!   never a thread's or a contact's grant, never another sidebar's. That
//!   is held again to the machine (paired, not revoked), the profile's own
//!   level, the integration's offered levels, the adapter's mode and the
//!   slot's: read-write only where every one of them says so.
//! - **Runs.** A CLI op's argv is the manifest's fixed words and each
//!   input through one strict scalar encoder ([`encode`]): no input is a
//!   flag, a path, two words or a control character. It runs through the
//!   same planning as `integration_exec` (`plan_run_for_tier`,
//!   `plan_profile`, the level's allowlist, bound args, the path check),
//!   `DO_NOT_TRACK=1` forced, on the hosting machine. An MCP op names a
//!   fixed tool whose input schema is pinned (`tool_schema_sha256`), called
//!   by the hub in a session of the View's own
//!   ([`crate::mcp_proxy::McpHub::view_adapter_call`]): a `remote_mcp`
//!   server's by the hub itself, a `stdio_mcp` one's on its hosting
//!   machine; never an elicitation, never above the View's level.
//! - **Native compare-and-set.** A write passing `/expected_rev` may say
//!   how its provider tells a lost compare-and-set (`conflict`): checked
//!   here, on the provider's answer, and said `conflict` alone.
//! - **Closed output.** Only what the projection names crosses
//!   ([`project_list`], [`project_write`]): every row checked against the
//!   contract, a malformed or oversized one refusing the whole answer.
//!   Raw output, stderr and exit codes never reach a View, an error or a
//!   log.
//! - **Injectable.** Everything runs through an [`AdapterExecutor`]: the
//!   live one sends to the hosting node; the conformance suites drive an
//!   offline one with no network at all.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use pill_plugin::integration::{AdapterConflictMatch, AdapterMode, ArgEncoding, ArgRef, CliArgToken, ContractAdapterOp, ContractAdapterSpec, ContractResultProjection, McpArgValue, RemoteMcpEndpoint, RuntimeMode};
use pill_proto::integrations_exec::{IntegrationOp, IntegrationResult, IntegrationRunSpec};
use pill_proto::view_contracts::{row_id, ContractOp, ContractSpec, ViewContractErrorCode};
use pill_proto::{
    resolve_integration_access, CapabilityTier, Compartment, EffectiveIntegrationAccess, EffectiveRuntime, IntegrationAccessPolicy, IntegrationAccessView, IntegrationConnectionId, IntegrationConnectionRow, IntegrationPlace, IntegrationProfileId, IntegrationProfileRow, IntegrationWork, NodeId,
    Project, ProjectId, ReachCtx, Reaching, RuntimeScope, ViewContractMode,
};
use serde_json::{json, Map, Value};

use crate::integrations::{Catalog, Entry, Planned};
use crate::record::Record;
use crate::remote_mcp::RemoteMcpTokenStore;

use super::synthetic::ProviderRow;

/// The most bytes of output one adapter run may give: more is refused
/// whole, never cut.
pub const ADAPTER_OUTPUT_MOST: usize = 4 * 1024 * 1024;
/// How long one adapter run may take.
pub const ADAPTER_TIMEOUT_MS: u64 = 60_000;
/// The most bytes of a row's revision as a provider gives it.
pub const ADAPTER_REV_MOST: usize = 128;
/// What a `list` asks a provider for when its argv reads `/limit`: the hub
/// pages the rows itself.
pub const ADAPTER_LIST_LIMIT: u32 = 500;
/// A provider reference's text for an integration with no profiles.
pub const NO_PROFILE: &str = "default";

/// A run's future, on the heap.
pub type Running = Pin<Box<dyn Future<Output = Result<AdapterOutput, ExecFailure>> + Send + 'static>>;

/// One adapter op, ready to run: nothing in it was the View's but the
/// encoded inputs.
#[derive(Clone, Debug, PartialEq)]
pub enum AdapterCall {
    /// A run of the integration's program on its hosting machine.
    /// `connection_id`: what it runs under where it has no profile.
    Cli { integration: String, profile: Option<IntegrationProfileId>, connection_id: IntegrationConnectionId, host: NodeId, run: Box<IntegrationRunSpec>, writes: bool, conflict: Option<AdapterConflictMatch> },
    /// A call of one MCP tool: a `stdio_mcp` server's on its hosting
    /// machine (`host`), a `remote_mcp` one's by the hub (`host` none), at
    /// the View's own `tier`, its input schema pinned.
    Mcp {
        integration: String,
        profile: Option<IntegrationProfileId>,
        /// The connection's id: a profile-less `stdio_mcp` server's key.
        connection_id: String,
        host: Option<NodeId>,
        server: String,
        tool: String,
        args: Map<String, Value>,
        tool_schema_sha256: String,
        tier: CapabilityTier,
        writes: bool,
        conflict: Option<AdapterConflictMatch>,
    },
}

impl AdapterCall {
    pub fn writes(&self) -> bool {
        match self {
            AdapterCall::Cli { writes, .. } | AdapterCall::Mcp { writes, .. } => *writes,
        }
    }
}

/// What a run gave: its standard output, or an MCP tool's result.
#[derive(Clone, Debug, PartialEq)]
pub enum AdapterOutput {
    Text(String),
    Json(Value),
}

/// Why a run gave nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExecFailure {
    /// It never ran (refused before it left, its machine away, a level or
    /// path refused): a write may be tried again.
    NotRun,
    /// It may have run (timed out, the line lost, a failing exit after it
    /// started): a write is never tried again blindly.
    Ambiguous,
    /// Too busy now.
    RateLimited,
    /// The provider refused a write's own compare-and-set (its row moved
    /// since `/expected_rev`, as its adapter's `conflict` reads it): it
    /// did not run, and a View reads it again.
    Conflict,
}

/// Runs an adapter's calls. The live one sends them to the hosting
/// machine; the conformance suites' runs none.
pub trait AdapterExecutor: Send + Sync {
    fn run(&self, call: AdapterCall) -> Running;
}

/// The live executor: a CLI op through the hosting machine's integration
/// runner, as `integration_exec` sends one; an MCP op through the hub's
/// MCP servers, in a session of the View's own.
pub struct LiveExecutor {
    pub files: Option<Arc<crate::files::Files>>,
    pub mcp: Option<Arc<crate::mcp_proxy::McpHub>>,
}

/// Whether a hosting machine's refusal came as the run timed out (its
/// reason says so, or it came at or past the run's own time): a write may
/// have run by then.
pub fn refused_late(reason: &str, elapsed: Duration) -> bool {
    elapsed >= Duration::from_millis(ADAPTER_TIMEOUT_MS) || reason.to_ascii_lowercase().contains("timed out")
}

/// Whether a CLI write's run said its compare-and-set was lost, as its
/// adapter's `conflict` reads it: a non-zero exit (its code, its words),
/// or, where a JSON envelope is named, its answer on any exit. Read here
/// alone: nothing of it goes further.
pub fn cli_conflict(conflict: Option<&AdapterConflictMatch>, exit_code: Option<i32>, stdout: &str, stderr: &str) -> bool {
    let Some(conflict) = conflict else { return false };
    let json: Option<Value> = conflict.json_pointer.as_ref().and_then(|_| serde_json::from_str(stdout.trim()).ok());
    match exit_code {
        Some(0) => json.is_some() && conflict.matches(None, None, &[], json.as_ref()),
        Some(code) => conflict.matches(Some(code), None, &[stderr, stdout], json.as_ref()),
        // Ended by a signal (killed, out of memory, crashed): it may have
        // written, so never read as a conflict that says it did not.
        None => false,
    }
}

/// Whether an MCP write's answer said its compare-and-set was lost, as its
/// adapter's `conflict` reads it: a JSON-RPC error (its code, its
/// message), a result marked `isError` (its text), or a JSON envelope the
/// result names.
pub fn mcp_conflict(conflict: Option<&AdapterConflictMatch>, error: Option<&Value>, result: Option<&Value>) -> bool {
    let Some(conflict) = conflict else { return false };
    if let Some(error) = error {
        let code = error.get("code").and_then(Value::as_i64);
        let message = error.get("message").and_then(Value::as_str).unwrap_or_default();
        let data = error.get("data");
        return conflict.matches(None, code, &[message], data);
    }
    let Some(result) = result else { return false };
    let texts: Vec<&str> = result.get("content").and_then(Value::as_array).into_iter().flatten().filter_map(|b| b.get("text").and_then(Value::as_str)).collect();
    let json = output_json(&AdapterOutput::Json(result.clone()));
    if result.get("isError").and_then(Value::as_bool) == Some(true) {
        return conflict.matches(None, None, &texts, json.as_ref());
    }
    conflict.json_pointer.is_some() && conflict.matches(None, None, &[], json.as_ref())
}

impl AdapterExecutor for LiveExecutor {
    fn run(&self, call: AdapterCall) -> Running {
        let (files, mcp) = (self.files.clone(), self.mcp.clone());
        Box::pin(async move {
            let writes = call.writes();
            let lost = if writes { ExecFailure::Ambiguous } else { ExecFailure::NotRun };
            match call {
                AdapterCall::Cli { profile, connection_id, host, run, conflict, .. } => {
                    let files = files.ok_or(ExecFailure::NotRun)?;
                    let op = IntegrationOp::Exec { run: *run, timeout_ms: ADAPTER_TIMEOUT_MS, max_output_bytes: ADAPTER_OUTPUT_MOST, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default(), input_files: Vec::new(), input_spool: None };
                    let started = std::time::Instant::now();
                    let planned = profile.map_or(Planned::Connection(connection_id), Planned::Profile);
                    let answered = files.integration_checked_planned(&host, &planned, op, Duration::from_millis(ADAPTER_TIMEOUT_MS) + crate::integrations::ANSWER_GRACE).await;
                    match answered {
                        // A provider's own error envelope on a clean exit,
                        // where the adapter names one.
                        Ok(IntegrationResult::Ran(out)) if writes && cli_conflict(conflict.as_ref(), out.exit_code, &out.stdout, &out.stderr) => Err(ExecFailure::Conflict),
                        Ok(IntegrationResult::Ran(out)) if out.exit_code == Some(0) && !out.truncated => Ok(AdapterOutput::Text(out.stdout)),
                        Ok(IntegrationResult::Ran(_)) => Err(lost),
                        // Refused as timed out (said so, or past its time): a
                        // write may have run before its node gave up on it.
                        Ok(IntegrationResult::Refused { reason }) if writes && refused_late(&reason, started.elapsed()) => Err(ExecFailure::Ambiguous),
                        Ok(IntegrationResult::Refused { .. }) => Err(ExecFailure::NotRun),
                        Ok(_) => Err(lost),
                        // Refused before it left the hub: a write did not run.
                        Err(why) if why.not_sent() => Err(ExecFailure::NotRun),
                        Err(_) => Err(lost),
                    }
                }
                AdapterCall::Mcp { integration, profile, connection_id, host, server, tool, args, tool_schema_sha256, tier, writes, conflict } => {
                    let mcp = mcp.ok_or(ExecFailure::NotRun)?;
                    let call = crate::mcp_proxy::ViewMcpCall { integration, profile, connection_id, host, server, tool, args, tool_schema_sha256, tier, writes, conflict };
                    mcp.view_adapter_call(call).await.map(AdapterOutput::Json)
                }
            }
        })
    }
}

// ------------------------------------------------------------- encoders

/// One input through its encoder: the word (or MCP value) a run gets, or
/// `invalid`. `inputs` holds `limit` for a list; `id`, `expected_rev` and
/// the op's params for a write.
pub fn encode(arg: &ArgRef, inputs: &Map<String, Value>, cli: bool) -> Result<Value, ViewContractErrorCode> {
    const BAD: ViewContractErrorCode = ViewContractErrorCode::Invalid;
    let name = arg.arg.strip_prefix('/').ok_or(BAD)?;
    let value = inputs.get(name).filter(|v| !v.is_null()).ok_or(BAD)?;
    let no_flag = |text: &str| arg.prefix.is_some() || !text.starts_with('-');
    let encoded = match arg.encoding {
        ArgEncoding::Id => {
            let text = value.as_str().ok_or(BAD)?;
            row_id(text).map_err(|_| BAD)?;
            Value::String(text.to_owned())
        }
        ArgEncoding::Int => match value {
            Value::Number(n) if n.is_i64() || n.is_u64() => Value::Number(n.clone()),
            Value::String(text) => {
                let digits = text.strip_prefix('-').unwrap_or(text);
                if digits.is_empty() || digits.len() > 18 || !digits.bytes().all(|b| b.is_ascii_digit()) {
                    return Err(BAD);
                }
                // A negative number is a word starting with `-`: a flag to
                // most programs, so never passed bare.
                if text.starts_with('-') && arg.prefix.is_none() && cli {
                    return Err(BAD);
                }
                Value::Number(text.parse::<i64>().map_err(|_| BAD)?.into())
            }
            _ => return Err(BAD),
        },
        ArgEncoding::Enum => {
            let word = value.as_str().ok_or(BAD)?;
            let out = if arg.map.is_empty() { word.to_owned() } else { arg.map.get(word).cloned().ok_or(BAD)? };
            if out.is_empty() || out.chars().any(char::is_control) {
                return Err(BAD);
            }
            Value::String(out)
        }
        ArgEncoding::Cursor => {
            let text = value.as_str().ok_or(BAD)?;
            if !cursor_ok(text) {
                return Err(BAD);
            }
            Value::String(text.to_owned())
        }
        ArgEncoding::Bool => Value::Bool(value.as_bool().ok_or(BAD)?),
        ArgEncoding::Text => {
            let text = value.as_str().ok_or(BAD)?;
            if text.is_empty() || text.len() > 4096 || text.chars().any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}')) {
                return Err(BAD);
            }
            Value::String(text.to_owned())
        }
        ArgEncoding::Json => {
            if cli {
                return Err(BAD);
            }
            value.clone()
        }
    };
    if !cli {
        return Ok(encoded);
    }
    let word = match &encoded {
        Value::String(text) => text.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        _ => return Err(BAD),
    };
    if !no_flag(&word) {
        return Err(BAD);
    }
    Ok(Value::String(format!("{}{word}", arg.prefix.as_deref().unwrap_or(""))))
}

/// Whether `text` is an opaque revision, cursor or ETag a `cursor` input
/// takes: 1 to 512 of `A-Za-z0-9._:+=-`, `"` (an RFC 9110 entity tag,
/// `W/"…"` included) and `/`, never `/` first nor `..` or `//` anywhere,
/// so no such word reads as a path to climb out of a folder by, nor as an
/// address (`https://…`). No whitespace,
/// control character or other shell word; a CLI word still never starts
/// with `-` ([`encode`]) and its run still passes the path check.
pub fn cursor_ok(text: &str) -> bool {
    !text.is_empty() && text.len() <= 512 && text.bytes().all(|b| b.is_ascii_alphanumeric() || b"._:+=-\"/".contains(&b)) && !text.starts_with('/') && !text.contains("..") && !text.contains("//")
}

/// A CLI op's whole argv, its inputs encoded.
pub fn cli_argv(argv: &[CliArgToken], inputs: &Map<String, Value>) -> Result<Vec<String>, ViewContractErrorCode> {
    argv.iter()
        .map(|token| match token {
            CliArgToken::Literal(word) => Ok(word.clone()),
            CliArgToken::Arg(arg) => match encode(arg, inputs, true)? {
                Value::String(word) => Ok(word),
                _ => Err(ViewContractErrorCode::Invalid),
            },
        })
        .collect()
}

/// An MCP op's arguments, its inputs encoded.
pub fn mcp_args(args: &std::collections::BTreeMap<String, McpArgValue>, inputs: &Map<String, Value>) -> Result<Map<String, Value>, ViewContractErrorCode> {
    let mut out = Map::new();
    for (key, value) in args {
        let v = match value {
            McpArgValue::Literal(v) => v.clone(),
            McpArgValue::Arg(arg) => encode(arg, inputs, false)?,
        };
        out.insert(key.clone(), v);
    }
    Ok(out)
}

// ----------------------------------------------------------- projection

/// A run's output as JSON: an MCP tool's structured result (or its first
/// text block's JSON), or a program's standard output. None: not JSON.
pub fn output_json(output: &AdapterOutput) -> Option<Value> {
    match output {
        AdapterOutput::Text(text) => serde_json::from_str(text.trim()).ok(),
        AdapterOutput::Json(value) => {
            if let Some(structured) = value.get("structuredContent").filter(|v| !v.is_null()) {
                return Some(structured.clone());
            }
            if let Some(Value::Array(blocks)) = value.get("content") {
                return blocks.iter().find_map(|b| (b.get("type").and_then(Value::as_str) == Some("text")).then(|| b.get("text").and_then(Value::as_str)).flatten()).and_then(|t| serde_json::from_str(t).ok());
            }
            Some(value.clone())
        }
    }
}

fn scalar_text(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) if n.is_i64() || n.is_u64() => Some(n.to_string()),
        _ => None,
    }
}

/// A row's revision as a provider gives it, or the hub's digest of its
/// fields where it gives none: a change of any field is another revision.
fn rev_of(projection: &ContractResultProjection, item: &Value, fields: &Map<String, Value>) -> Result<String, ViewContractErrorCode> {
    match &projection.rev {
        Some(pointer) => {
            let rev = item.pointer(pointer).and_then(scalar_text).ok_or(ViewContractErrorCode::Unavailable)?;
            if rev.is_empty() || rev.len() > ADAPTER_REV_MOST || rev.chars().any(char::is_control) {
                return Err(ViewContractErrorCode::Unavailable);
            }
            Ok(rev)
        }
        None => Ok(format!("h{}", &pill_plugin::integration::canonical_sha256(&Value::Object(fields.clone()))[7..23])),
    }
}

/// The contract's fields of one item, as the projection reads them.
fn fields_of(spec: &ContractSpec, projection: &ContractResultProjection, item: &Value) -> Map<String, Value> {
    let mut out = Map::new();
    for f in spec.fields {
        if let Some(p) = projection.fields.get(f.name) {
            if let Some(v) = p.read(item, pill_plugin::integration::contract_field_is_text(f.kind)) {
                out.insert(f.name.to_owned(), v);
            }
        }
    }
    out
}

/// `list`'s rows from a run's output: every item projected and checked,
/// or none at all (`unavailable`). Rows the provider repeats are its first
/// by id; the hub sorts and pages them.
pub fn project_list(spec: &ContractSpec, projection: &ContractResultProjection, output: &AdapterOutput) -> Result<Vec<ProviderRow>, ViewContractErrorCode> {
    const NONE: ViewContractErrorCode = ViewContractErrorCode::Unavailable;
    let out = output_json(output).ok_or(NONE)?;
    let items_at = projection.items.as_deref().ok_or(NONE)?;
    let wildcard = items_at.split('/').any(|t| t == "*");
    let found = pill_plugin::integration::pointer_all(&out, items_at);
    if found.is_empty() && !wildcard {
        return Err(NONE);
    }
    let mut items: Vec<&Value> = Vec::new();
    for v in found {
        match v {
            Value::Array(inner) => items.extend(inner.iter()),
            Value::Object(_) => items.push(v),
            _ => return Err(NONE),
        }
        if items.len() > super::PROVIDER_ROWS_MOST {
            return Err(NONE);
        }
    }
    let id_at = projection.id.as_deref().ok_or(NONE)?;
    let mut rows = Vec::with_capacity(items.len());
    for item in items {
        let id = item.pointer(id_at).and_then(scalar_text).ok_or(NONE)?;
        row_id(&id).map_err(|_| NONE)?;
        let fields = spec.check_row(&Value::Object(fields_of(spec, projection, item))).map_err(|_| NONE)?;
        let rev = rev_of(projection, item, &fields)?;
        rows.push(ProviderRow { id, rev, data: Value::Object(fields) });
    }
    Ok(rows)
}

/// A write's row from its run's output, over the contract's own `after`:
/// what the provider says of its fields wins, checked whole; an id it
/// names must be the one written. `rev` none: the provider said none.
pub fn project_write(spec: &ContractSpec, projection: &ContractResultProjection, output: &AdapterOutput, id: &str, after: &Map<String, Value>) -> Result<(Map<String, Value>, Option<String>), ViewContractErrorCode> {
    const LOST: ViewContractErrorCode = ViewContractErrorCode::UnknownOutcome;
    let named = projection.id.is_some() || projection.rev.is_some() || !projection.fields.is_empty();
    if !named {
        return Ok((after.clone(), None));
    }
    let out = output_json(output).ok_or(LOST)?;
    if let Some(at) = &projection.id {
        let said = out.pointer(at).and_then(scalar_text).ok_or(LOST)?;
        if said != id {
            return Err(LOST);
        }
    }
    let mut merged = after.clone();
    merged.extend(fields_of(spec, projection, &out));
    let fields = spec.check_row(&Value::Object(merged)).map_err(|_| LOST)?;
    let rev = match &projection.rev {
        Some(_) => Some(rev_of(projection, &out, &fields).map_err(|_| LOST)?),
        None => None,
    };
    Ok((fields, rev))
}

// --------------------------------------------------------------- access

/// One integration profile a View's slot may be filled from, as the
/// record and the catalog say now.
#[derive(Clone, Debug)]
pub struct IntegrationOption {
    pub entry: Entry,
    pub adapter: ContractAdapterSpec,
    pub profile: Option<IntegrationProfileRow>,
    pub access: EffectiveIntegrationAccess,
    /// Its connection's id (a profile-less `stdio_mcp` server is keyed by it).
    pub connection_id: IntegrationConnectionId,
    /// The machine it runs on: a CLI's or a `stdio_mcp` server's; none for
    /// a `remote_mcp` server, which the hub calls itself.
    pub host: Option<NodeId>,
    /// The level a run of it runs at: the place's grant held to the
    /// profile's own and to what the integration offers.
    pub tier: CapabilityTier,
    /// Whether it may fill the slot read-write.
    pub writes: bool,
    /// Connected read-only where the slot and adapter would write: the
    /// member may raise it (never silently).
    pub step_up: bool,
    /// Whether other machines may reach it: the connection's own say, else
    /// on by default (#26009).
    pub proxy_allowed: bool,
    /// Its machine's own words for its system (`Windows 11`, `macOS 27`):
    /// what a run's words are held to there (`#51068` N2). None for a
    /// `remote_mcp` server's.
    pub host_os: Option<String>,
}

impl IntegrationOption {
    /// Its opaque reference in a binding: the integration and profile.
    pub fn provider_ref(&self) -> String {
        format!("{}|{}", self.entry.id, self.profile.as_ref().map_or(NO_PROFILE.to_owned(), |p| p.id.to_string()))
    }

    /// How the Data sources sheet names it (the host's alone).
    pub fn label(&self) -> String {
        match &self.profile {
            Some(p) => format!("{} \u{b7} {}", self.entry.manifest.display(), p.name),
            None => self.entry.manifest.display().to_owned(),
        }
    }
}

/// An integration that provides a slot's contract but serves this View
/// nothing yet: not connected, or not given to its place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Connectable {
    pub integration: String,
    pub label: String,
}

/// The place's own work, as a View's slot is: its project's (with its
/// compartment and seal), or outside projects.
fn view_work(store: &pill_record::SqliteStore, project: Option<&ProjectId>) -> Result<Option<Reaching>, pill_record::StoreError> {
    let Some(project) = project else { return Ok(Some(Reaching::work(ReachCtx::default()))) };
    let Some(row) = store.find::<Project>(project.as_str())? else { return Ok(None) };
    let compartment = match &row.compartment {
        Some(id) => store.find::<Compartment>(id.as_str())?,
        None => None,
    };
    Ok(Some(Reaching::work(ReachCtx::project(Some(&row), compartment.as_ref()))))
}

/// The server of `endpoints` an MCP op names: `default`, the one server
/// with no id (or the only one); else the bundle's server by its id.
pub fn remote_endpoint<'a>(endpoints: &'a [RemoteMcpEndpoint], server: &str) -> Option<&'a RemoteMcpEndpoint> {
    if server == "default" {
        return endpoints.iter().find(|e| e.id.is_none()).or_else(|| (endpoints.len() == 1).then(|| &endpoints[0]));
    }
    endpoints.iter().find(|e| e.id.as_deref() == Some(server))
}

/// Whether a `remote_mcp` profile may serve a View's adapter now: every
/// server its ops name resolves for the profile, it signs in the way its
/// manifest says, and is signed in for each of those servers, as a
/// thread's bridge reads it ([`crate::mcp_proxy::remote_signed_in`]). No
/// key store: signed out, unless it takes no sign-in.
fn remote_ready(entry: &Entry, adapter: &ContractAdapterSpec, profile: Option<&IntegrationProfileRow>, tokens: Option<&RemoteMcpTokenStore>) -> bool {
    let provider = profile.and_then(|p| p.provider.as_deref());
    let fields = entry.kept_fields(profile);
    let (Ok(endpoints), Ok(auth)) = (entry.remote_mcp_endpoints(provider, &fields), crate::integrations::remote_mcp_auth(entry, provider)) else { return false };
    let token_key = crate::remote_mcp::token_key(&entry.id, profile.map(|p| p.id.as_str()));
    let holds = auth.signs_in && tokens.is_some_and(|store| store.holds(&token_key));
    let kept = if holds { tokens.and_then(|store| store.load(&token_key)).map(|(kept, _)| kept) } else { None };
    adapter.ops.values().all(|op| match op {
        ContractAdapterOp::Mcp { server, .. } => remote_endpoint(&endpoints, server).is_some_and(|endpoint| crate::mcp_proxy::remote_signed_in(auth.signs_in, holds, kept.as_ref(), endpoint)),
        ContractAdapterOp::Cli { .. } => false,
    })
}

/// What the record holds of one integration.
struct Held {
    connection: IntegrationConnectionRow,
    profiles: Vec<IntegrationProfileRow>,
    policies: Vec<IntegrationAccessPolicy>,
}

/// What the record holds of `integration`, read alone; none where it is not
/// connected.
fn held_of(store: &pill_record::SqliteStore, integration: &str) -> Result<Option<Held>, pill_record::StoreError> {
    let Some(connection) = store.integration_connection_of(integration)? else { return Ok(None) };
    Ok(Some(Held { connection, profiles: store.integration_profiles_of(integration)?, policies: store.integration_policies_of(integration)? }))
}

/// Every integration of `catalog` whose adapter provides `spec`'s contract,
/// as this View's place may use it now: the profiles it may fill the slot
/// from, and the integrations it could connect (none connected yet).
///
/// A View is a caller from elsewhere (the member's device, never the
/// hosting machine): its place's grant is held to the runtime scope at the
/// host, the integration must be one other machines may reach
/// ([`crate::integrations::hosting_node`]: on by default, off where the
/// owner turned the connection's `proxy_allowed` off), and the grant is
/// held to the profile's own and clamped as any proxied call's
/// ([`crate::integrations::proxy_granted`]) before a level is chosen.
///
/// A CLI and a `stdio_mcp` server run on the machine that keeps the
/// profile (a `stdio_mcp` one only where the hub would host it,
/// [`crate::integrations::plan_mcp_run_for_tier`]). A `remote_mcp` server runs
/// nowhere a place names: the hub calls it, so it serves a View only where
/// its place's grant is not held to named machines, sandboxes or VMs
/// ([`RuntimeScope::All`]), and only signed in (`tokens`).
///
/// Each is read alone ([`held_of`]): one whose own rows do not read is
/// neither a source nor one to connect, said in the hub's log, and keeps no
/// other from being. Any other error is the whole's.
#[allow(clippy::too_many_arguments)]
pub fn options_in(store: &pill_record::SqliteStore, catalog: &Catalog, project: Option<&ProjectId>, spec: &ContractSpec, slot_mode: ViewContractMode, now: pill_proto::Millis, tokens: Option<&RemoteMcpTokenStore>) -> Result<(Vec<IntegrationOption>, Vec<Connectable>), pill_record::StoreError> {
    let (mut options, mut connectable) = (Vec::new(), Vec::new());
    let Some(work) = view_work(store, project)? else { return Ok((options, connectable)) };
    let place = match project {
        Some(project) => IntegrationPlace::Project { project: project.clone() },
        None => IntegrationPlace::Home,
    };
    for entry in catalog.iter() {
        let Some(adapter) = entry.manifest.adapters.get(spec.contract) else { continue };
        let mode = entry.manifest.runtime.mode;
        let Held { connection, profiles, policies } = match held_of(store, &entry.id) {
            Ok(Some(held)) => held,
            Ok(None) => {
                // Never connected: the Data sources sheet offers to connect
                // it, unless it is held back (its Connect is refused).
                if !crate::integrations::is_hidden_built_in(&entry.id) {
                    connectable.push(Connectable { integration: entry.id.clone(), label: entry.manifest.display().to_owned() });
                }
                continue;
            }
            Err(err) if crate::mcp_proxy::is_unreadable_row_error(&err) => {
                eprintln!("pill-hub: {} fills no View's slot, as what the record holds of it could not be read: {err}", entry.name());
                continue;
            }
            Err(err) => return Err(err),
        };
        // Connected, switched off by the owner: neither a source nor one to
        // connect again (connecting would not turn it back on).
        if !connection.enabled {
            continue;
        }
        let view = IntegrationAccessView { connections: std::slice::from_ref(&connection), profiles: &profiles, policies: &policies, thread_grants: &[] };
        let proxy_allowed = crate::integrations::reach_allowed(entry, Some(&connection));
        let candidates: Vec<Option<&IntegrationProfileRow>> = if profiles.is_empty() { vec![None] } else { profiles.iter().map(Some).collect() };
        for profile in candidates {
            let (host, access, host_os) = match mode {
                RuntimeMode::RemoteMcp => {
                    let at = IntegrationWork::place(&work);
                    let Some(access) = resolve_integration_access(&view, &at, &entry.id, profile.map(|p| &p.id), now) else { continue };
                    if matches!(access.via, pill_proto::IntegrationAccessVia::AllowOnce { .. }) {
                        continue;
                    }
                    // A View's call runs at no machine, sandbox or VM its
                    // place could name: a grant held to some is none here.
                    if policies.iter().any(|p| p.place == place && !matches!(p.runtime, RuntimeScope::All)) {
                        continue;
                    }
                    if !remote_ready(entry, adapter, profile, tokens) {
                        continue;
                    }
                    (None, access, None)
                }
                RuntimeMode::Cli | RuntimeMode::StdioMcp => {
                    let Some(host) = profile.and_then(|p| p.node_id.clone()).or_else(|| connection.default_node_id.clone()) else { continue };
                    let Some(hosting) = store.find::<pill_proto::Node>(host.as_str())?.filter(|n| !n.revoked) else {
                        continue;
                    };
                    let runtime = EffectiveRuntime::Node { node: host.clone() };
                    let at = IntegrationWork::place_at(&work, &runtime);
                    let Some(access) = resolve_integration_access(&view, &at, &entry.id, profile.map(|p| &p.id), now) else { continue };
                    // Never an Allow once: a View's slot is a place's own work.
                    if matches!(access.via, pill_proto::IntegrationAccessVia::AllowOnce { .. }) {
                        continue;
                    }
                    match crate::integrations::hosting_node(entry, proxy_allowed, &access, None) {
                        Ok(at) if at == host => {}
                        _ => continue,
                    }
                    (Some(host), access, Some(hosting.os))
                }
            };
            let own_tier = profile.map_or(CapabilityTier::Admin, |p| p.capability_tier);
            let granted = crate::integrations::proxy_granted(entry, access.capability_tier.min(own_tier), true);
            let Some(tier) = crate::integrations::effective_tier(entry, granted) else { continue };
            // A `stdio_mcp` server the hub would not host there at this
            // level serves no View either.
            if mode == RuntimeMode::StdioMcp && crate::integrations::plan_mcp_run_for_tier(entry, profile, Some(tier)).is_err() {
                continue;
            }
            let write_tier = spec.write_op().map(|op| contract_tier(op.min_tier));
            let would_write = slot_mode == ViewContractMode::ReadWrite && adapter.mode == AdapterMode::ReadWrite && write_tier.is_some();
            let writes = would_write && write_tier.is_some_and(|need| tier >= need);
            let step_up = would_write && !writes && profile.is_some_and(|p| p.capability_tier < write_tier.unwrap_or(CapabilityTier::Standard));
            options.push(IntegrationOption { entry: entry.clone(), adapter: adapter.clone(), profile: profile.cloned(), access, connection_id: connection.id.clone(), host, tier, writes, step_up, proxy_allowed, host_os });
        }
    }
    Ok((options, connectable))
}

/// A contract's least level, as the record says levels.
pub fn contract_tier(tier: pill_proto::view_contracts::ContractTier) -> CapabilityTier {
    match tier {
        pill_proto::view_contracts::ContractTier::ReadOnly => CapabilityTier::ReadOnly,
        pill_proto::view_contracts::ContractTier::Standard => CapabilityTier::Standard,
        pill_proto::view_contracts::ContractTier::Admin => CapabilityTier::Admin,
    }
}

/// The option a binding's reference names, if this View's place may still
/// use it as bound: the same integration and profile, its adapter at the
/// digest approved (whether it still writes is the caller's to check).
#[allow(clippy::too_many_arguments)]
pub async fn resolve(record: &Record, catalog: crate::custom_plugins::Known, project: Option<ProjectId>, spec: &'static ContractSpec, slot_mode: ViewContractMode, provider_ref: String, digest: String, now: pill_proto::Millis, tokens: Option<RemoteMcpTokenStore>) -> Option<IntegrationOption> {
    let (options, _) = record.read(move |store| options_in(store, &catalog, project.as_ref(), spec, slot_mode, now, tokens.as_ref())).await.ok()?;
    options.into_iter().find(|o| o.provider_ref() == provider_ref && o.adapter.digest() == digest)
}

/// The least level `entry` offers from `least` up to `most` at which a
/// run of `words` is allowed: what a View's run runs at, never more. An
/// integration that names no levels offers every one (as
/// [`pill_proto::integrations_exec::required_tier_offered`] reads it).
fn least_tier(entry: &Entry, least: CapabilityTier, most: CapabilityTier, own: CapabilityTier, words: &[String]) -> Option<CapabilityTier> {
    let offered = entry.offered_tiers();
    let rules = entry.tier_rules();
    [CapabilityTier::ReadOnly, CapabilityTier::Standard, CapabilityTier::Admin]
        .into_iter()
        .filter(|t| pill_proto::tier_offered(&offered, *t) && *t >= least && *t <= most)
        .find(|t| pill_proto::integrations_exec::tier_allows_offered(&rules, &offered, *t, own, words).is_ok())
}

/// The call one op of `option` makes for `inputs`: the live manifest's
/// argv, planned as `integration_exec` plans a call from elsewhere (the
/// hosting machine reachable by other machines, the grant clamped, the run
/// confined and its words held to its folder), at the least level that
/// allows it; or its MCP tool. Refused (`invalid`, `denied`, `unavailable`)
/// before anything runs.
pub fn plan_call(option: &IntegrationOption, op: &ContractOp, inputs: &Map<String, Value>) -> Result<AdapterCall, ViewContractErrorCode> {
    let adapter_op = option.adapter.ops.get(op.name).ok_or(ViewContractErrorCode::Unsupported)?;
    let writes = !op.reads();
    let entry = &option.entry;
    // A program or a `stdio_mcp` server: on the machine that keeps it, as
    // it was offered. A `remote_mcp` server: the hub's own call, no machine.
    if let Some(host) = &option.host {
        match crate::integrations::hosting_node(entry, option.proxy_allowed, &option.access, None) {
            Ok(at) if &at == host => {}
            _ => return Err(ViewContractErrorCode::Unavailable),
        }
    }
    let least = if writes { contract_tier(op.min_tier) } else { CapabilityTier::ReadOnly };
    let conflict = adapter_op.conflict().filter(|_| writes).cloned();
    match adapter_op {
        ContractAdapterOp::Cli { argv, .. } => {
            let Some(host) = option.host.clone().filter(|_| entry.manifest.runtime.mode == RuntimeMode::Cli) else { return Err(ViewContractErrorCode::Unavailable) };
            let words = cli_argv(argv, inputs)?;
            let own = option.profile.as_ref().map_or(CapabilityTier::Admin, |p| p.capability_tier);
            if writes && option.tier < least {
                return Err(ViewContractErrorCode::Denied);
            }
            let tier = least_tier(entry, least, option.tier, own, &words).ok_or(ViewContractErrorCode::Unavailable)?;
            let slug = option.profile.as_ref().map_or_else(|| pill_proto::integrations_exec::DEFAULT_PROFILE.to_owned(), |p| p.slug.clone());
            let unavailable = |_: String| ViewContractErrorCode::Unavailable;
            let mut run = crate::integrations::plan_profile(entry, option.profile.as_ref(), crate::integrations::plan_run_for_tier(entry, &slug, tier, &words).map_err(unavailable)?).map_err(unavailable)?;
            crate::integrations::bound_args(&run, &words).map_err(unavailable)?;
            // A call from elsewhere: confined on its machine, its words held
            // to its own folder here and again there. It is given no standard
            // input ([`LiveExecutor`]), so none of its words may name it.
            run.proxied = true;
            run.disallow_stdin = true;
            crate::integrations::proxied_path_check_for_os(&run, option.host_os.as_deref()).map_err(|_| ViewContractErrorCode::Invalid)?;
            run.env_defaults.insert("DO_NOT_TRACK".into(), "1".into());
            Ok(AdapterCall::Cli { integration: entry.id.clone(), profile: option.profile.as_ref().map(|row| row.id.clone()), connection_id: option.connection_id.clone(), host, run: Box::new(run), writes, conflict })
        }
        ContractAdapterOp::Mcp { server, tool, args, tool_schema_sha256, .. } => {
            // As its runtime runs it: a `stdio_mcp` server on its machine,
            // a `remote_mcp` one by the hub, never the other way about.
            let fits = match entry.manifest.runtime.mode {
                RuntimeMode::StdioMcp => option.host.is_some(),
                RuntimeMode::RemoteMcp => option.host.is_none(),
                RuntimeMode::Cli => false,
            };
            if !fits {
                return Err(ViewContractErrorCode::Unavailable);
            }
            if writes && option.tier < least {
                return Err(ViewContractErrorCode::Denied);
            }
            let pin = tool_schema_sha256.clone().ok_or(ViewContractErrorCode::Unavailable)?;
            Ok(AdapterCall::Mcp {
                integration: entry.id.clone(),
                profile: option.profile.as_ref().map(|p| p.id.clone()),
                connection_id: option.connection_id.to_string(),
                host: option.host.clone(),
                server: server.clone(),
                tool: tool.clone(),
                args: mcp_args(args, inputs)?,
                tool_schema_sha256: pin,
                tier: option.tier,
                writes,
                conflict,
            })
        }
    }
}

/// The inputs a `list` passes its encoders.
pub fn list_inputs() -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("limit".into(), json!(ADAPTER_LIST_LIMIT));
    m
}

/// The inputs a write passes its encoders.
pub fn write_inputs(id: &str, expected_rev: &str, params: &Map<String, Value>) -> Map<String, Value> {
    let mut m = params.clone();
    m.insert("id".into(), json!(id));
    m.insert("expected_rev".into(), json!(expected_rev));
    m
}

/// An adapter op's effect as the gate reads it: the contract's, tightened
/// by the adapter's `effect_override` / `requires_ask`, never loosened.
pub fn gate_effect(op: &ContractOp, adapter_op: Option<&ContractAdapterOp>) -> (&'static str, bool) {
    use pill_proto::view_contracts::ContractEffect as E;
    let contract = match op.effect {
        E::Read => "read",
        E::Write => "write",
        E::Destructive => "destructive",
        E::External => "external",
    };
    let contract_asks = matches!(op.effect, E::Destructive | E::External);
    match adapter_op {
        Some(a) => {
            let word = match a.effect_override() {
                Some(pill_plugin::integration::AdapterEffect::Destructive) => "destructive",
                Some(pill_plugin::integration::AdapterEffect::External) => "external",
                Some(pill_plugin::integration::AdapterEffect::Sensitive) => "sensitive",
                Some(pill_plugin::integration::AdapterEffect::Costly) => "costly",
                None => contract,
            };
            (word, contract_asks || a.asks_first())
        }
        None => (contract, contract_asks),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arg(json: Value) -> ArgRef {
        serde_json::from_value(json).unwrap()
    }

    #[test]
    fn encoders_refuse_flags_shell_control_and_traversal() {
        let inputs: Map<String, Value> = json!({ "id": "w1", "state": "done", "title": "Ship", "limit": 5, "expected_rev": "2026-12-01T10:00:00Z", "read": true }).as_object().unwrap().clone();
        assert_eq!(encode(&arg(json!({ "arg": "/id", "as": "id" })), &inputs, true).unwrap(), json!("w1"));
        assert_eq!(encode(&arg(json!({ "arg": "/id", "as": "id", "prefix": "id=" })), &inputs, true).unwrap(), json!("id=w1"));
        assert_eq!(encode(&arg(json!({ "arg": "/state", "as": "enum", "map": { "done": "CLOSED" } })), &inputs, true).unwrap(), json!("CLOSED"));
        assert_eq!(encode(&arg(json!({ "arg": "/limit", "as": "int" })), &inputs, true).unwrap(), json!("5"));
        assert_eq!(encode(&arg(json!({ "arg": "/read", "as": "bool" })), &inputs, true).unwrap(), json!("true"));
        for (name, bad) in [("id", json!("--flag")), ("id", json!("../etc")), ("id", json!("a b")), ("id", json!("a;rm")), ("title", json!("--force")), ("title", json!("a\nb")), ("title", json!("a\u{0}b")), ("expected_rev", json!("-x")), ("expected_rev", json!("a b")), ("expected_rev", json!("$(x)"))] {
            let mut i = inputs.clone();
            i.insert(name.into(), bad.clone());
            let a = match name {
                "id" => arg(json!({ "arg": "/id", "as": "id" })),
                "title" => arg(json!({ "arg": "/title", "as": "text" })),
                _ => arg(json!({ "arg": "/expected_rev", "as": "cursor" })),
            };
            assert_eq!(encode(&a, &i, true), Err(ViewContractErrorCode::Invalid), "{name}={bad}");
        }
        // A word the map does not name, and a missing input.
        let mut i = inputs.clone();
        i.insert("state".into(), json!("blocked"));
        assert_eq!(encode(&arg(json!({ "arg": "/state", "as": "enum", "map": { "done": "CLOSED" } })), &i, true), Err(ViewContractErrorCode::Invalid));
        assert_eq!(encode(&arg(json!({ "arg": "/missing", "as": "text" })), &inputs, true), Err(ViewContractErrorCode::Invalid));
        // JSON never reaches a CLI word.
        assert_eq!(encode(&arg(json!({ "arg": "/state", "as": "json" })), &inputs, true), Err(ViewContractErrorCode::Invalid));
        assert_eq!(encode(&arg(json!({ "arg": "/limit", "as": "int" })), &inputs, false).unwrap(), json!(5));
    }

    /// F3 follow-up: a `cursor` input takes an RFC 9110 entity tag (`"…"`,
    /// `W/"…"`) and a provider's `/`-joined revision, never a path out of
    /// a folder, a flag or a shell word.
    #[test]
    fn a_cursor_takes_an_etag_never_a_path_or_a_flag() {
        let rev = arg(json!({ "arg": "/expected_rev", "as": "cursor" }));
        let prefixed = arg(json!({ "arg": "/expected_rev", "as": "cursor", "prefix": "rev=" }));
        let with = |text: &str| json!({ "expected_rev": text }).as_object().unwrap().clone();
        for good in ["\"33a64df551425fcc55e4d42a148795d9f25f89d4\"", "W/\"0815\"", "v1/rev:2", "2026-12-01T10:00:00Z", "abc+def=="] {
            assert_eq!(encode(&rev, &with(good), true).unwrap(), json!(good), "{good}");
            assert_eq!(encode(&rev, &with(good), false).unwrap(), json!(good), "{good}");
            assert_eq!(encode(&prefixed, &with(good), true).unwrap(), json!(format!("rev={good}")), "{good}");
        }
        for bad in ["/etc/passwd", "a/../b", "..", "a..b", "-x", "a b", "a\tb", "$(x)", "a;b", "a`b", "a'b", "a\\b", "https://x/y", "a//b", "", &*"x".repeat(513)] {
            assert_eq!(encode(&rev, &with(bad), true), Err(ViewContractErrorCode::Invalid), "{bad}");
        }
        // A leading `-` is a flag on a CLI's line alone.
        assert!(encode(&rev, &with("-x"), false).is_ok());
    }

    /// F3 follow-up: a provider's lost compare-and-set is read from its
    /// exit, its words or its own envelope, case aside; nothing else is.
    #[test]
    fn a_lost_compare_and_set_is_read_from_the_providers_answer() {
        let m: AdapterConflictMatch = serde_json::from_value(json!({ "exit_codes": [4], "error_codes": [-32009], "text_contains": ["precondition failed"], "json_pointer": "/error/code", "json_values": ["STALE"] })).unwrap();
        assert!(cli_conflict(Some(&m), Some(4), "", ""));
        assert!(cli_conflict(Some(&m), Some(1), "", "HTTP 412 Precondition Failed"));
        assert!(cli_conflict(Some(&m), Some(0), r#"{"error":{"code":"STALE"}}"#, ""), "an envelope on a clean exit");
        assert!(!cli_conflict(Some(&m), Some(0), r#"{"data":{"ok":true}}"#, ""));
        assert!(!cli_conflict(Some(&m), Some(1), "boom", "boom"));
        assert!(!cli_conflict(None, Some(4), "", "precondition failed"), "no matcher: never a conflict");
        assert!(!cli_conflict(Some(&m), None, r#"{"error":{"code":"STALE"}}"#, "precondition failed"), "ended by a signal: never a conflict");
        // A node's refusal as the run timed out: a write may have run.
        assert!(refused_late("the integration's run timed out after 60s", Duration::from_millis(10)));
        assert!(refused_late("refused", Duration::from_millis(ADAPTER_TIMEOUT_MS)));
        assert!(!refused_late("this level does not allow `api`", Duration::from_millis(10)));
        assert!(mcp_conflict(Some(&m), Some(&json!({ "code": -32009, "message": "x" })), None));
        assert!(mcp_conflict(Some(&m), Some(&json!({ "code": -32000, "message": "Precondition failed: etag" })), None));
        assert!(!mcp_conflict(Some(&m), Some(&json!({ "code": -32000, "message": "boom" })), None));
        assert!(mcp_conflict(Some(&m), None, Some(&json!({ "isError": true, "content": [{ "type": "text", "text": "PRECONDITION FAILED" }] }))));
        assert!(mcp_conflict(Some(&m), None, Some(&json!({ "structuredContent": { "error": { "code": "STALE" } } }))));
        assert!(!mcp_conflict(Some(&m), None, Some(&json!({ "content": [{ "type": "text", "text": "precondition failed" }] }))), "words count on an error alone");
    }

    #[test]
    fn a_list_projection_is_closed_and_atomic() {
        let spec = pill_proto::view_contracts::contract_spec("security.findings@1").unwrap();
        let projection: ContractResultProjection = serde_json::from_value(json!({
            "items": "/Results/*/Vulnerabilities/*", "id": "/VulnerabilityID",
            "fields": { "title": { "pointer": "/Title", "default": "Untitled finding" }, "severity": { "pointer": "/Severity", "value_map": { "HIGH": "high", "LOW": "low" }, "default": "info" }, "state": { "default": "new" } }
        })).unwrap();
        let out = AdapterOutput::Text(json!({ "Results": [{ "Vulnerabilities": [{ "VulnerabilityID": "CVE-1", "Severity": "HIGH", "Title": "Bad", "Secret": "canary-xyz" }] }, { "Target": "x" }, { "Vulnerabilities": [{ "VulnerabilityID": "CVE-2", "Severity": "WEIRD" }] }] }).to_string());
        let rows = project_list(spec, &projection, &out).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].data, json!({ "title": "Bad", "severity": "high", "state": "new", "evidence_ref": null }));
        assert_eq!(rows[1].data["severity"], "info", "a word the map does not name reads its default");
        assert!(!serde_json::to_string(&rows.iter().map(|r| r.data.clone()).collect::<Vec<_>>()).unwrap().contains("canary"), "nothing unprojected crosses");
        assert!(rows[0].rev.starts_with('h'), "no rev pointer: the hub's digest");
        // A clean scan: no Results at all, no rows, no error.
        assert_eq!(project_list(spec, &projection, &AdapterOutput::Text("{}".into())).unwrap(), vec![]);
        // One malformed row refuses the whole answer.
        let bad = AdapterOutput::Text(json!({ "Results": [{ "Vulnerabilities": [{ "VulnerabilityID": "CVE 1", "Severity": "HIGH" }] }] }).to_string());
        assert_eq!(project_list(spec, &projection, &bad), Err(ViewContractErrorCode::Unavailable));
        assert_eq!(project_list(spec, &projection, &AdapterOutput::Text("not json".into())), Err(ViewContractErrorCode::Unavailable));
    }

    /// m4: a View's run takes the least level allowed between `least` and
    /// `most`, as `required_tier_offered` reads levels: an integration that
    /// names none offers every one, never none at all.
    #[test]
    fn least_tier_is_the_least_allowed_level_offered_or_every_level_when_none_is_named() {
        use pill_plugin::integration::CapabilityTier as Manifest;
        let words = |w: &[&str]| w.iter().map(|s| (*s).to_owned()).collect::<Vec<String>>();
        let (read, write) = (words(&["search", "issues"]), words(&["issue", "close", "7"]));
        let with = |tiers: Vec<Manifest>| {
            let mut entry = crate::integrations::catalog().get("github").cloned().expect("github is built in");
            entry.manifest.runtime.capability_tiers = tiers;
            entry
        };
        let (ro, std, admin) = (CapabilityTier::ReadOnly, CapabilityTier::Standard, CapabilityTier::Admin);
        // None named: every level offered.
        let any = with(Vec::new());
        assert!(any.offered_tiers().is_empty());
        assert_eq!(least_tier(&any, ro, admin, admin, &read), Some(ro), "a read on its read-only list: read-only");
        assert_eq!(least_tier(&any, ro, admin, admin, &write), Some(std), "off the read-only list: the next level");
        assert_eq!(least_tier(&any, std, admin, admin, &write), Some(std));
        assert_eq!(least_tier(&any, ro, ro, admin, &write), None, "never above `most`");
        // Every level named: the same.
        let all = with(vec![Manifest::ReadOnly, Manifest::Standard, Manifest::Admin]);
        assert_eq!(least_tier(&all, ro, admin, admin, &read), Some(ro));
        assert_eq!(least_tier(&all, ro, admin, admin, &write), Some(std));
        // Restricted: a level not offered is skipped, never run at.
        let no_standard = with(vec![Manifest::ReadOnly, Manifest::Admin]);
        assert_eq!(least_tier(&no_standard, std, admin, admin, &write), Some(admin), "standard not offered: the next one that is");
        assert_eq!(least_tier(&no_standard, std, std, admin, &write), None, "nothing offered between `least` and `most`");
        let writes_only = with(vec![Manifest::Standard, Manifest::Admin]);
        assert_eq!(least_tier(&writes_only, ro, admin, admin, &read), Some(std), "read-only not offered: the least that is");
        assert_eq!(least_tier(&writes_only, ro, ro, admin, &read), None);
    }

    #[test]
    fn a_write_projection_must_name_the_row_it_wrote() {
        let spec = pill_proto::view_contracts::contract_spec("work.items@1").unwrap();
        let projection: ContractResultProjection = serde_json::from_value(json!({ "id": "/data/issue/id", "rev": "/data/issue/updatedAt", "fields": { "state": { "pointer": "/data/issue/state", "value_map": { "CLOSED": "done" } } } })).unwrap();
        let after = json!({ "title": "Ship", "state": "done" }).as_object().unwrap().clone();
        let out = AdapterOutput::Text(json!({ "data": { "issue": { "id": "I_1", "state": "CLOSED", "updatedAt": "t2" } } }).to_string());
        let (fields, rev) = project_write(spec, &projection, &out, "I_1", &after).unwrap();
        assert_eq!((fields["state"].clone(), rev.as_deref()), (json!("done"), Some("t2")));
        assert_eq!(project_write(spec, &projection, &out, "I_2", &after), Err(ViewContractErrorCode::UnknownOutcome), "another row's answer is never taken for this one");
        let empty = ContractResultProjection::default();
        assert_eq!(project_write(spec, &empty, &AdapterOutput::Text("Updated ENG-1".into()), "ENG-1", &after).unwrap(), (after.clone(), None));
    }

    /// A View's slot is offered each integration that provides its contract
    /// past the rows of any other that do not read, one that provides it or
    /// not. One whose own do not is neither offered nor said to be one to
    /// connect. A store that does not answer is an error, never no sources.
    #[test]
    fn a_slot_is_offered_its_sources_past_an_integration_whose_rows_do_not_read() {
        use crate::integrations::tests::Unread;
        const SOURCES: [&str; 2] = ["github", "tracker"];
        let w = Unread::new("view-options-past", &["github", "tracker", "docker"]);
        // Two more that provide what GitHub does, one never connected.
        let github = crate::integrations::catalog().get("github").unwrap();
        let docker = crate::integrations::catalog().get("docker").unwrap();
        let catalog = Catalog::of([github.clone(), docker.clone(), Entry { id: "tracker".into(), ..github.clone() }, Entry { id: "spare".into(), ..github.clone() }]);
        let spec = pill_proto::view_contracts::contract_spec("work.items@1").unwrap();
        assert!(!docker.manifest.adapters.contains_key(spec.contract), "the premise: Docker provides none");
        let offered = || {
            options_in(&w.store, &catalog, Some(&w.project), spec, ViewContractMode::ReadOnly, Unread::NOW, None)
                .map(|(options, connectable)| (options.into_iter().map(|o| o.entry.id).collect::<Vec<_>>(), connectable.into_iter().map(|c| c.integration).collect::<Vec<_>>()))
        };
        let but = |one: &str| (SOURCES.into_iter().filter(|of| *of != one).map(str::to_owned).collect::<Vec<_>>(), vec!["spare".to_owned()]);
        assert_eq!(offered().unwrap(), but("none"), "the premise");
        for table in [Unread::POLICIES, Unread::PROFILES, Unread::CONNECTIONS] {
            for integration in ["github", "tracker", "docker"] {
                w.spoiled(table, integration, || assert_eq!(offered().unwrap(), but(integration), "{integration}'s {table}"));
            }
            assert_eq!(offered().unwrap(), but("none"), "{table}: read again");
            w.refused_without(table, offered);
        }
    }
}
