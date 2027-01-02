//! Routines' scripts, their watches, and a page's actions.

use super::*;

// ---------------------------------------------------------------------------
// Routines' scripts on a node
// ---------------------------------------------------------------------------

fn routine_yes() -> bool {
    true
}

fn routine_is_zero(n: &u64) -> bool {
    *n == 0
}

/// The most payloads one [`RoutineWatchEventFrame`] carries; past it (or
/// past [`crate::ROUTINE_PAYLOAD_MAX`] bytes in all) lines are counted in
/// `dropped`.
pub const ROUTINE_WATCH_EVENT_PAYLOADS_MAX: usize = 64;

/// An environment, said with its names alone: a `{:?}` of a frame that
/// carries one never prints a secret.
struct EnvNames<'a>(&'a BTreeMap<String, String>);

impl std::fmt::Debug for EnvNames<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.0.keys()).finish()
    }
}

/// The supervised watchers a node is to run, all of them: the node starts
/// those it does not run, stops those not here, and restarts one whose
/// script, environment or settings changed. One said again unchanged is
/// left running as it is.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RoutineWatchSync {
    #[serde(default)]
    pub watches: Vec<RoutineWatchSpec>,
}

/// One routine's watcher. `env` holds the values of the routine's
/// `env_keys`, resolved by the hub: the node never writes them to disk and
/// scrubs them from everything it says back.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct RoutineWatchSpec {
    pub routine: RoutineId,
    pub script: RoutineScript,
    /// The hub's fingerprint of this watcher's settings, said back on every
    /// event and state so a stale one is told apart.
    pub fingerprint: String,
    /// An inline script's SHA-256 ([`RoutineScript::content_sha256`]): the
    /// node runs nothing else.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_sha256: Option<String>,
    #[serde(default = "routine_debounce_default")]
    pub debounce_ms: u64,
    #[serde(default = "routine_yes")]
    pub coalesce: bool,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
    /// Raised by the hub to start a watcher again with nothing else
    /// changed: a parked one (after repeated crashes), or one the member
    /// asked to restart.
    #[serde(default, skip_serializing_if = "routine_is_zero")]
    pub restart_nonce: u64,
    /// An integration's trigger to run in place of `script` (which is then
    /// a placeholder no node runs: an older node refuses it). Sent only to
    /// a node that says [`INTEGRATION_TRIGGERS_FEATURE`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub integration: Option<IntegrationTriggerRun>,
}

impl RoutineWatchSpec {
    /// The script that stands in for an integration trigger's: an empty
    /// program, which no node runs (an older node refuses it as
    /// malformed).
    pub fn trigger_placeholder() -> RoutineScript {
        RoutineScript::Argv { program: String::new(), args: Vec::new(), cwd: None }
    }
}

/// An integration's trigger, as the hub worked it out for its node: the
/// run the manifest's `command_args` make for the routine's profile (every
/// check the hub made for an agent's call, the node makes again), and how
/// its events are read. Nothing in it is secret: the profile's secrets are
/// the node's own.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IntegrationTriggerRun {
    /// `run.argv` is the manifest's `command_args`, `{cursor}` in them
    /// filled on the node ([`crate::integrations_exec::substitute_cursor`]).
    pub run: crate::integrations_exec::IntegrationRunSpec,
    /// As the routine names them, said back in every event.
    pub integration_id: String,
    pub profile_id: String,
    pub trigger_id: String,
    pub kind: crate::routine_script::TriggerRunKind,
    /// A poll's interval, in seconds: already the slowest of the manifest's,
    /// the routine's and the least (ignored for a stream).
    #[serde(default)]
    pub poll_interval_secs: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor_field: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dedupe_key: Option<String>,
    /// The mark of the routine's last reset (`routine.reset_position`): a
    /// node that kept another forgets the trigger's cursor and seen items.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub cursor_epoch: String,
    /// A poll's: where its events are in the JSON object it prints
    /// (`data`), the manifest's `items_path`. None: a JSON array or one
    /// object per line, as before. Left out when none, so an older node
    /// reads the frame as it always has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub items_path: Option<String>,
    /// A poll's: the order its page lists events in, the manifest's
    /// `order`; `newest_first` is turned around on the node. Left out when
    /// oldest first.
    #[serde(default, skip_serializing_if = "crate::integrations_exec::TriggerOrder::is_oldest_first")]
    pub order: crate::integrations_exec::TriggerOrder,
    /// A poll's quiet ending, the manifest's `empty_exit`: a code other
    /// than 0 read as an empty page ([`crate::integrations_exec::TriggerEmptyExit`]).
    /// Left out when none, so an older node reads the frame as it always has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub empty_exit: Option<crate::integrations_exec::TriggerEmptyExit>,
    /// What fills the `{param:<name>}`s in `run.argv`, and what each is
    /// held to: both sent only where the routine sets one (with none set
    /// the hub leaves their words out itself, so an older node reads the
    /// frame as it always has). The node checks them again.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub param_specs: BTreeMap<String, crate::integrations_exec::TriggerParamSpec>,
    /// A poll's that reads a state rather than a list of events: the fields
    /// whose change is the event. Empty: a poll by cursor, as before.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub diff_fields: Vec<String>,
    /// Only the events that match are passed on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub match_filter: Option<crate::routine_script::TriggerMatchFilter>,
    /// Several listen to it, and the hub reads each one's filter: every
    /// event is passed on (never with a `match_filter`), in as many frames
    /// as it takes, none dropped past a frame's bounds.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shared: bool,
    /// Someone's filter on the hub reads a WhatsApp address
    /// ([`crate::routine_script::WHATSAPP_JID_FIELDS`]): where a LID cannot
    /// be asked for, the read fails and is made again, as it does for a
    /// `match_filter` that reads one, rather than pass on (and note as seen)
    /// a message no filter would know.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub require_jid_resolve: bool,
    /// The trigger's own `filter_fields`: kept of an event whose payload is
    /// too long for one line
    /// ([`crate::routine_script::NormalizedTriggerEvent::line_keeping`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keep_fields: Vec<String>,
    /// The watchers that ran this same trigger before it, oldest first: what
    /// they kept becomes this one's, so nothing is passed on twice and
    /// nothing in between is lost. What is kept moves from one to the next,
    /// so only one of them has it: the oldest that still does, where a node
    /// never came to run those after it. Done once; with nothing there to
    /// take, nothing is.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub adopt: Vec<TriggerStateFrom>,
    /// An `mcp_poll`'s: the tool it calls and how its answer reads. `run` is
    /// then the server's own, as a session of it is hosted, with no words of
    /// a trigger's in `argv`. Left out for every other kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mcp: Option<crate::integrations_exec::McpPollRun>,
    /// How its answer is read, and how long what is kept of it stays. Left
    /// out when its manifest says nothing of it.
    #[serde(default, skip_serializing_if = "crate::integrations_exec::TriggerHow::is_plain")]
    pub how: crate::integrations_exec::TriggerHow,
}

impl IntegrationTriggerRun {
    /// What its watcher is started afresh for when it changes: all of it but
    /// whether its profile's last check passed
    /// ([`crate::integrations_exec::ForgeTokenUse::checked`]), which comes and
    /// goes with the profile's health and moves nothing of what it watches.
    pub fn restarts_on(&self) -> String {
        let mut run = self.clone();
        if let Some(used) = &mut run.run.forge_token {
            used.checked = None;
        }
        serde_json::to_string(&run).unwrap_or_default()
    }
}

/// Whose kept state a trigger goes on from ([`IntegrationTriggerRun::adopt`]):
/// the watcher it was kept for, as it named the profile and under the mark it
/// was planned with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TriggerStateFrom {
    pub routine: String,
    pub profile_id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub cursor_epoch: String,
}

impl IntegrationTriggerRun {
    /// The same trigger for a node without
    /// [`crate::integrations_exec::INTEGRATION_SECRET_ENV_HELPER_FEATURE`]
    /// ([`crate::integrations_exec::IntegrationRunSpec::lower_secret_env_helper`]).
    pub fn lower_secret_env_helper(&mut self) {
        self.run.lower_secret_env_helper();
    }

    /// Whether only a node with [`INTEGRATION_TRIGGER_SHARED_FEATURE`] may be
    /// sent it.
    pub fn needs_trigger_shared_feature(&self) -> bool {
        self.shared || self.require_jid_resolve || !self.adopt.is_empty()
    }

    /// Whether only a node with [`INTEGRATION_MCP_TRIGGERS_FEATURE`] may be
    /// sent it.
    pub fn needs_mcp_triggers_feature(&self) -> bool {
        self.kind == crate::routine_script::TriggerRunKind::McpPoll || self.mcp.is_some()
    }

    /// Whether only a node with [`INTEGRATION_TRIGGER_V3_FEATURE`] may be
    /// sent it.
    pub fn needs_trigger_v3_feature(&self) -> bool {
        use crate::integrations_exec::{any_text, fills_structured};
        !self.how.is_plain() || self.run.argv.iter().any(|word| fills_structured(word)) || self.mcp.as_ref().is_some_and(|call| call.tool_args.values().any(|value| any_text(value, &fills_structured)))
    }

    /// Whether only a node with [`INTEGRATION_TRIGGER_V2_FEATURE`] may be
    /// sent it.
    pub fn needs_trigger_v2_feature(&self) -> bool {
        !self.params.is_empty() || !self.param_specs.is_empty() || !self.diff_fields.is_empty() || self.match_filter.is_some() || self.dedupe_key.as_deref().is_some_and(crate::is_composite_key)
    }
}

fn routine_debounce_default() -> u64 {
    crate::DEBOUNCE_DEFAULT_MS
}

impl std::fmt::Debug for RoutineWatchSpec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RoutineWatchSpec")
            .field("routine", &self.routine)
            .field("script", &self.script)
            .field("fingerprint", &self.fingerprint)
            .field("content_sha256", &self.content_sha256)
            .field("debounce_ms", &self.debounce_ms)
            .field("coalesce", &self.coalesce)
            .field("env", &EnvNames(&self.env))
            .field("restart_nonce", &self.restart_nonce)
            .field("integration", &self.integration)
            .finish()
    }
}

/// Which part of a routine a one-shot run is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RoutineScriptStage {
    /// Its gate, read by `mode` ([`crate::evaluate_gate_result`]).
    Gate {
        #[serde(default)]
        mode: GateMode,
    },
    /// Its script action.
    Script,
}

/// Run a routine's gate or script action once. `given` is what set the run
/// off (a trigger's payloads), on the script's standard input. `env` as in
/// [`RoutineWatchSpec`].
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct RoutineScriptRun {
    pub run: RunId,
    pub routine: RoutineId,
    pub stage: RoutineScriptStage,
    pub script: RoutineScript,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_sha256: Option<String>,
    /// Held by the node to 1 s ..= 600 s.
    pub timeout_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub given: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
    /// A gate that filters an integration's call (`integration_poll`):
    /// `given` is what that call printed, and the node says whose it was
    /// (`PILL_INTEGRATION_ID`, `PILL_INTEGRATION_PROFILE_ID`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub integration: Option<RoutineScriptIntegration>,
}

/// Whose call a gate's `given` came from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoutineScriptIntegration {
    pub integration_id: String,
    pub profile_id: String,
}

impl std::fmt::Debug for RoutineScriptRun {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RoutineScriptRun")
            .field("run", &self.run)
            .field("routine", &self.routine)
            .field("stage", &self.stage)
            .field("script", &self.script)
            .field("content_sha256", &self.content_sha256)
            .field("timeout_ms", &self.timeout_ms)
            .field("given", &self.given.as_ref().map(String::len))
            .field("env", &EnvNames(&self.env))
            .field("integration", &self.integration)
            .finish()
    }
}

/// A one-shot run is no longer wanted.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoutineScriptCancel {
    pub run: RunId,
}

/// Lines a watcher printed, oldest first: each one line, cut to
/// [`crate::ROUTINE_PAYLOAD_MAX`], at most
/// [`ROUTINE_WATCH_EVENT_PAYLOADS_MAX`] of them and
/// [`crate::ROUTINE_PAYLOAD_MAX`] bytes in all; `dropped` counts lines left
/// out past those bounds. `instance` names one start of the watcher by a
/// sync (or a reconnect): it only ever grows on a node, across restarts of
/// the node too. `seq` counts up from 1 within an instance (restarts after
/// a failure keep counting), so `(routine, instance, seq)` names an event
/// once.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoutineWatchEventFrame {
    pub routine: RoutineId,
    pub fingerprint: String,
    #[serde(default)]
    pub instance: u64,
    pub seq: u64,
    pub at: Millis,
    #[serde(default)]
    pub payloads: Vec<String>,
    #[serde(default)]
    pub dropped: u32,
}

/// How a watcher stands, with its process id while it runs. `parked`: it
/// failed too often too fast and the node starts it again only when its
/// routine changes (or its `restart_nonce` does).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoutineWatchStateFrame {
    pub routine: RoutineId,
    pub fingerprint: String,
    #[serde(default)]
    pub instance: u64,
    pub report: RoutineWatchReport,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub parked: bool,
    /// Not started for want of room on the node ([`RoutineWatchSync`] holds
    /// more than it runs at once): no failure of the watcher's own. It is
    /// tried again with the next sync.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub capacity_limit: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,
    pub at: Millis,
}

/// How a one-shot run ended. `exit_code` is None when a signal ended it or
/// it never started; `error` says why the node did not run it, or lost it.
/// `stdout` and `stderr` are cut to [`crate::ROUTINE_PAYLOAD_MAX`] each, with
/// every secret the run was given scrubbed. A gate's `gate` is its reading
/// ([`crate::evaluate_gate_result`]), none when it was cancelled.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoutineScriptResultFrame {
    pub run: RunId,
    pub routine: RoutineId,
    pub stage: RoutineScriptStage,
    #[serde(default)]
    pub duration_ms: u64,
    #[serde(default)]
    pub exit_code: Option<i32>,
    #[serde(default)]
    pub timed_out: bool,
    #[serde(default)]
    pub cancelled: bool,
    #[serde(default)]
    pub stdout: String,
    #[serde(default)]
    pub stderr: String,
    #[serde(default)]
    pub gate: Option<GateEvaluation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// One run of a Sidebar Page's action on the node it targets. The node
/// hashes what it was sent ([`crate::SidebarPageClosure`]) and runs it only
/// when that is `closure_sha256` and `target_node` is itself: a closure
/// changed on the way, or on the hub's disk, is never run. Its arguments go
/// on stdin as JSON, never on its command line or through a shell.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct PageActionRun {
    /// The hub's id for this run, which the answer carries.
    pub id: String,
    pub page: crate::SidebarPageId,
    /// The action's name, for what it says.
    pub action: String,
    pub interpreter: crate::SidebarPageInterpreter,
    /// The script's whole text.
    pub script: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub args_schema: Option<Value>,
    /// Its plain environment.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
    /// The secrets it names, by environment name: the hub's are given in
    /// `secrets`, the node's own (`node:<name>`) it reads from its keychain.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub secret_refs: BTreeMap<String, String>,
    /// The values of the hub's secrets it names, by environment name. Never
    /// logged, never sent back: what it prints is scrubbed of them.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub secrets: BTreeMap<String, String>,
    pub timeout_ms: u32,
    pub target_node: NodeId,
    /// `sha256:<hex>` ([`crate::sidebar_page_closure`]).
    pub closure_sha256: String,
    /// Its arguments as JSON text: its stdin.
    #[serde(default)]
    pub stdin: String,
    /// Only check it can run: its interpreter and `uv` on the node's
    /// `PATH`, its dependencies, its secrets. Nothing of it runs.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub preflight: bool,
    /// The member sign-ins it names, by environment name (part of its
    /// closure, as `secret_refs` is): `provider`, `page:provider` or
    /// `workspace:provider`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub auth_refs: BTreeMap<String, String>,
    /// The viewing member's sign-ins it is given, one for each of
    /// `auth_refs`: never logged, never sent back but as a newer version
    /// ([`PageActionResult::auth_updates`]); what it prints is scrubbed of
    /// them. Empty for a preflight.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub auth_inputs: Vec<PageActionAuthInput>,
}

/// One member sign-in a run is given, under `env`, as the hub keeps it at
/// `version`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageActionAuthInput {
    pub env: String,
    pub provider: String,
    #[serde(default)]
    pub scope: crate::PageAuthScope,
    pub version: u64,
    pub bundle: crate::PageAuthBundle,
}

impl std::fmt::Debug for PageActionAuthInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PageActionAuthInput").field("env", &self.env).field("provider", &self.provider).field("scope", &self.scope).field("version", &self.version).field("bundle", &self.bundle).finish()
    }
}

/// A sign-in a run renewed (an `oauth` token refreshed, a cookie jar
/// written back): kept by the hub only over `expected_version`, the one
/// the run was given, so a member's reconnect or disconnect meanwhile is
/// never written over.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageActionAuthUpdate {
    pub env: String,
    pub provider: String,
    #[serde(default)]
    pub scope: crate::PageAuthScope,
    pub expected_version: u64,
    pub bundle: crate::PageAuthBundle,
}

impl std::fmt::Debug for PageActionAuthUpdate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PageActionAuthUpdate")
            .field("env", &self.env)
            .field("provider", &self.provider)
            .field("scope", &self.scope)
            .field("expected_version", &self.expected_version)
            .field("bundle", &self.bundle)
            .finish()
    }
}

impl std::fmt::Debug for PageActionRun {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PageActionRun")
            .field("id", &self.id)
            .field("page", &self.page)
            .field("action", &self.action)
            .field("interpreter", &self.interpreter)
            .field("script", &self.script.len())
            .field("env", &EnvNames(&self.env))
            .field("secret_refs", &self.secret_refs)
            .field("secrets", &EnvNames(&self.secrets))
            .field("timeout_ms", &self.timeout_ms)
            .field("target_node", &self.target_node)
            .field("closure_sha256", &self.closure_sha256)
            .field("stdin", &self.stdin.len())
            .field("preflight", &self.preflight)
            .field("auth_refs", &self.auth_refs)
            .field("auth_inputs", &self.auth_inputs)
            .finish()
    }
}

/// One thing a preflight checked, and what it found.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageActionCheck {
    /// `node`, `interpreter`, `uv`, `dependencies`, `secret:<NAME>`, `closure`.
    pub check: String,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detail: String,
}

/// How a [`PageActionRun`] went.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageActionResult {
    pub id: String,
    /// It ran and exited 0 (or, a preflight, every check passed).
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub timed_out: bool,
    /// What it printed on stdout, at most [`crate::SIDEBAR_PAGE_STDOUT_MOST`]
    /// bytes, scrubbed of its secrets.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub stdout: String,
    /// It printed more than that: refused.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stdout_over: bool,
    /// The tail of its stderr, at most [`crate::SIDEBAR_PAGE_STDERR_TAIL`]
    /// bytes, scrubbed of its secrets.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub stderr_tail: String,
    /// Why it did not run, or failed, in a line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default)]
    pub ms: u64,
    /// A preflight's checks.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub checks: Vec<PageActionCheck>,
    /// The sign-ins it renewed, when it ran and exited 0: for the hub to
    /// keep, each only over the version it was given.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub auth_updates: Vec<PageActionAuthUpdate>,
}

impl std::fmt::Debug for PageActionResult {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PageActionResult")
            .field("id", &self.id)
            .field("ok", &self.ok)
            .field("exit_code", &self.exit_code)
            .field("timed_out", &self.timed_out)
            .field("stdout", &self.stdout.len())
            .field("stdout_over", &self.stdout_over)
            .field("stderr_tail", &self.stderr_tail.len())
            .field("error", &self.error)
            .field("ms", &self.ms)
            .field("checks", &self.checks)
            .field("auth_updates", &self.auth_updates)
            .finish()
    }
}
