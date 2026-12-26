//! Retention enforcement (`architecture/integrations/retention-enforcement`):
//! an integration's manifest may bound what Pill keeps of its data
//! (`retention`: `purge_on_disconnect`, `derived_max_days`). The hub holds
//! every place that data reaches to it:
//!
//! - **Transcripts and Memory**: each action that called it (an MCP tool
//!   of one of its servers, an `integration_exec` run of it) is redacted in
//!   place, what it was given and returned deleted, and Memory's entry of
//!   it with it ([`crate::transcripts::Transcripts::redact_retention`],
//!   matched by [`Matcher`]).
//! - **Harness sessions**: each thread that called it owes its session a
//!   purge: its node deletes them at once where it is idle
//!   ([`IntegrationOp::PurgeThreadSessions`]), else once it is; an older
//!   node's thread, or one away, starts its next turn on a fresh session.
//! - **The record**: what a thread wrote after calling it (wiki pages and
//!   revisions, board messages, decisions) carries the hub's stamp of it
//!   ([`stamp`]) and is purged by `hub.retention_purge`, with the
//!   Assistant's memory of those threads.
//! - **Synced documents** (DL-4): what the deliverable provider it reaches
//!   synced ([`crate::deliverable_providers::ProviderService::purge_for_integration`]).
//!
//! All of it at once on a disconnect, a profile's removal, a profile's
//! secrets cleared, a plugin's removal or a hosted sign-in let go
//! ([`on_disconnect`]); what is older than `derived_max_days`, every hour
//! ([`Sweep`]).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, LazyLock, Mutex};

use pill_plugin::integration::RuntimeMode;
use pill_proto::integrations_exec::{IntegrationOp, IntegrationResult, DEFAULT_PROFILE};
use pill_proto::{Command, IntegrationProfileId, Millis, NodeId, RetentionPurge, RetentionSource, ThreadId};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::custom_plugins::Known;
use crate::integrations::{Catalog, Entry};
use crate::mcp_proxy::{bundle_member_key, bundle_member_name, deduped_server_name, integration_server_id, integration_server_name, legacy_bundle_member_name, legacy_deduped_server_name, legacy_integration_server_name, stdio_server_ids};
use crate::transcripts::{RetentionJob, RetentionOrder, RetentionScope, RetentionSpan};
use crate::way_in::WayIn;

/// How long a node is given to purge its threads' sessions.
const PURGE_WAIT: std::time::Duration = std::time::Duration::from_secs(60);

/// One day, in milliseconds.
const DAY_MS: Millis = 86_400_000;

/// How long after a disconnect's purge it runs once more, for a call that
/// was in flight and a write a node deferred.
pub const RECONCILE_AFTER_MS: Millis = 2 * 60_000;

/// How far back past its last cut-off a `derived_max_days` sweep reads
/// again: an action a node sent late, stamped before it, is still read.
pub const LATE_MARGIN_MS: Millis = 15 * 60_000;

/// How often the hub looks at the purges it owes (and, each
/// [`crate::deliverable_providers::SWEEP_EVERY`], sweeps).
pub const REPLAY_EVERY: std::time::Duration = std::time::Duration::from_secs(60);

/// A failed purge is tried again after this, doubling, at most
/// [`RETRY_MOST_MS`].
const RETRY_FIRST_MS: Millis = 60_000;
const RETRY_MOST_MS: Millis = 60 * 60_000;

/// The purges running now, by id: one run of each at a time.
static RUNNING: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(|| Mutex::new(HashSet::new()));

/// A profile of an integration, by every name a call may give it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileRef {
    pub id: IntegrationProfileId,
    pub slug: String,
    pub name: String,
}

/// What a disconnect purges: an integration, or one profile of it. A
/// profile's takes what was called under no profile (the integration's
/// bare server, a run that named none or the default) only when
/// `include_bare`: it was the integration's sole profile before it went, or
/// its default one. A secondary profile's removal leaves its siblings'.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scope {
    pub integration_id: String,
    pub profile: Option<ProfileRef>,
    pub include_bare: bool,
    /// For the whole integration: its profiles, and its connections' ids
    /// (what a connection with no profiles names its server's id by), as
    /// the record held them, so their servers are taken by every name the
    /// hub gives them where `<base>_` does not begin it ([`Matcher`]).
    pub held: Held,
}

/// An integration's profiles and connections as the record holds them
/// ([`Scope::held`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Held {
    pub profiles: Vec<ProfileRef>,
    pub connections: Vec<String>,
}

impl Scope {
    /// The whole integration, with nothing of it held ([`Scope::whole_in`]
    /// reads what the record holds).
    pub fn whole(integration_id: impl Into<String>) -> Scope {
        Scope { integration_id: integration_id.into(), profile: None, include_bare: true, held: Held::default() }
    }

    /// The whole integration, with its profiles and connections as `store`
    /// holds them now.
    pub fn whole_in(store: &pill_record::SqliteStore, integration_id: impl Into<String>) -> Scope {
        let mut scope = Scope::whole(integration_id);
        let id = scope.integration_id.as_str();
        if let Ok(profiles) = store.all::<pill_proto::IntegrationProfileRow>() {
            scope.held.profiles = profiles.into_iter().filter(|p| p.integration_id.eq_ignore_ascii_case(id)).map(|p| ProfileRef { id: p.id, slug: p.slug, name: p.name }).collect();
        }
        if let Ok(connections) = store.all::<pill_proto::IntegrationConnectionRow>() {
            scope.held.connections = connections.into_iter().filter(|c| c.integration_id.eq_ignore_ascii_case(id)).map(|c| c.id.as_str().to_owned()).collect();
        }
        scope
    }

    /// As the transcript store reads it.
    pub fn transcripts(&self) -> RetentionScope {
        RetentionScope { integration_id: self.integration_id.clone(), profile_id: self.profile.as_ref().map(|p| p.id.to_string()), include_bare: self.profile.is_none() || self.include_bare }
    }
}

/// Whether a profile's purge takes what was called under no profile: it
/// was its integration's sole profile (`profiles`: how many it had, it
/// among them), or its default.
pub fn bare_for(profile: &ProfileRef, profiles: usize) -> bool {
    profiles <= 1 || profile.slug.eq_ignore_ascii_case(DEFAULT_PROFILE)
}

/// Whether an action called a retention-bound integration (or one profile
/// of it): by its server's name, exact at its boundary, for an MCP tool
/// (`mcp:<server>:<tool>`, or `mcp__<server>__<tool>` as a harness names
/// it); by what it was given for an `integration_exec` run (under a
/// `tool_run` too); by what its code names for a `codemode` run. A
/// profile's matcher takes the calls under the integration's bare name
/// only with `include_bare` ([`Scope`]). Kept with the purge it is for
/// ([`RetentionJob::matcher`]), so a replay matches as the first run did
/// even once the integration's entry is gone.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Matcher {
    integration_id: String,
    /// Server names taken whole: the bare one and its bundle's members
    /// (for a profile, only with `include_bare`), a profile's own and its
    /// members (for the whole integration, each profile's it held); each as
    /// the hub names it now and as it did before names were held to 40
    /// characters (cut at 64), and as either is named where another
    /// server's name met it (`_` and its id's last 6).
    exact: Vec<String>,
    /// Taken by its start, for the whole integration: `<base>_`, any
    /// profile's server or member.
    prefix: Option<String>,
    /// Other integrations' server names under that start, never taken.
    excluded: Vec<String>,
    /// For one profile: the names a run may give it.
    profile: Option<Vec<String>>,
    /// For one profile: a run that named none, or the default, is taken.
    #[serde(default)]
    include_bare: bool,
}

impl Matcher {
    /// For `entry`, or one profile of it; `catalog` names the other
    /// integrations whose servers' names start like its own.
    pub fn new(entry: &Entry, profile: Option<&ProfileRef>, include_bare: bool, catalog: &Catalog) -> Matcher {
        let base = integration_server_name(&entry.id, None, false);
        let include_bare = profile.is_none() || include_bare;
        let names = |named: Vec<(String, bool)>| named.into_iter().map(|(name, _)| name);
        let mut exact: Vec<String> = if include_bare { names(server_names(entry, None, false, None)).collect() } else { Vec::new() };
        let prefix = match profile {
            None => Some(format!("{base}_")),
            Some(profile) => {
                exact.extend(names(server_names(entry, Some(&profile.slug), true, Some(profile.id.as_str()))));
                // Named as a lone profile (or the default) is, by the bare
                // name, where another's met it: its own id's tail names it
                // apart from its siblings'.
                exact.extend(server_names(entry, None, false, Some(profile.id.as_str())).into_iter().filter_map(|(name, apart)| apart.then_some(name)));
                None
            }
        };
        exact.sort();
        exact.dedup();
        let under = format!("{base}_");
        let mut excluded: Vec<String> = catalog
            .iter()
            .filter(|other| other.id != entry.id)
            .flat_map(|other| [integration_server_name(&other.id, None, false), legacy_integration_server_name(&other.id, None, false)])
            .filter(|name| name.starts_with(&under))
            .collect();
        excluded.sort();
        excluded.dedup();
        Matcher {
            integration_id: entry.id.to_lowercase(),
            exact,
            prefix,
            excluded,
            profile: profile.map(|p| vec![p.id.to_string().to_lowercase(), p.slug.to_lowercase(), p.name.to_lowercase()]),
            include_bare,
        }
    }

    /// For `scope`, with `entry`'s servers: for the whole integration,
    /// every name each profile and connection it held ([`Scope::held`])
    /// gave its servers that `<base>_` does not begin too (a catalog id of
    /// 32 characters or more has its profiles' cut short,
    /// [`crate::mcp_proxy::fit_server_name`]). A profile removed, or given
    /// another slug, before the scope was read is held no more by that name:
    /// `<base>_` takes it where it begins it (a shorter id's); a long id's
    /// is taken by the names each thread was seen calling it by, kept with
    /// its taint ([`crate::transcripts::Transcripts::taint_by`]), not here.
    pub fn for_scope(entry: &Entry, scope: &Scope, catalog: &Catalog) -> Matcher {
        let mut matcher = Matcher::new(entry, scope.profile.as_ref(), scope.include_bare, catalog);
        if scope.profile.is_none() {
            matcher.take_held(entry, &scope.held);
        }
        matcher
    }

    /// The whole integration's matcher takes `held`'s servers by every
    /// name: each profile's own (`<catalog>_<slug>`), bare (a lone or
    /// default profile's) and members', now and before, and each as it is
    /// named where another's name met it; a connection with no profiles'
    /// bare names met by another's. One the matcher takes already (by
    /// `<base>_`, say) is not kept again. A name one of `excluded` begins
    /// (another integration's, under its name) is never taken but where
    /// its id's tail names it apart.
    fn take_held(&mut self, entry: &Entry, held: &Held) {
        let excluded = |name: &str| self.excluded.iter().any(|other| name == other || name.strip_prefix(other.as_str()).is_some_and(|rest| rest.starts_with('_')));
        let mut more = Vec::new();
        for profile in &held.profiles {
            let key = profile.id.as_str();
            more.extend(server_names(entry, Some(&profile.slug), true, Some(key)).into_iter().filter(|(name, apart)| *apart || !excluded(name)).map(|(name, _)| name));
            more.extend(server_names(entry, None, false, Some(key)).into_iter().filter_map(|(name, apart)| apart.then_some(name)));
        }
        for connection in &held.connections {
            more.extend(server_names(entry, None, false, Some(connection)).into_iter().filter_map(|(name, apart)| apart.then_some(name)));
        }
        more.retain(|name| !self.server(name));
        self.exact.extend(more);
        self.exact.sort();
        self.exact.dedup();
    }

    /// Whether an action with `tool_id`, given `input`, is a call of it.
    /// `input` as a node keeps it, its engine's envelope
    /// ([`call_envelope`]), is read for the call it carries; any other is
    /// the call's own arguments. A node keeps what names a large call and
    /// cuts the rest, but one from before cut its envelope whole to words,
    /// and none is kept for some steps: a step it names `server: tool` is
    /// then told by that name.
    pub fn matches(&self, tool_id: &str, input: Option<&Value>) -> bool {
        let tool_id = tool_id.trim();
        if tool_id.starts_with("mcp:") || tool_id.starts_with("mcp__") {
            return server_called(tool_id).is_some_and(|server| self.server(server));
        }
        // A tool's name has no space: `<server>: <words>` is a title.
        let named = || tool_id.split_once(": ").filter(|(_, tool)| !tool.is_empty() && !tool.contains(char::is_whitespace));
        if input.is_none_or(Value::is_string) && named().is_some_and(|(server, _)| self.server(server)) {
            return true;
        }
        if let Some(envelope) = input.and_then(call_envelope) {
            // A tool server's call, by the server it went to (a subagent's
            // step names it `server: tool`).
            if envelope.server.is_some_and(|server| self.server(server)) {
                return true;
            }
            // What it was given left out or cut to words: by the server its
            // name calls, else as a call's own arguments (which may have a
            // `kind` of their own).
            let Some(given) = envelope.input else {
                return self.given_flat(envelope.name, None) || self.given_flat(tool_id, input);
            };
            // Another server's `call_tool` is its own tool, whatever its
            // name: only as the action names it.
            if envelope.server.is_some_and(|server| server != pill_proto::tool_run::PILL_SERVER) {
                return self.given(tool_id, given);
            }
            // Through `tool_run`: the tool it ran, given what it ran it with.
            let run = pill_proto::tool_run::unwrap(envelope.name, given, &pill_proto::tool_run::served);
            if matches!(run.shape, pill_proto::tool_run::Shape::ToolRun { .. }) {
                return self.ran(&run);
            }
            // As the action names it, or as its envelope does (a subagent's
            // step: its engine's name).
            return self.given(tool_id, given) || (envelope.name != tool_id && self.given(envelope.name, given));
        }
        self.given_flat(tool_id, input)
    }

    /// Whether what a `tool_run` ran is a call of it: a tool of its servers
    /// (`mcp:<server>:<tool>` or `mcp__<server>__<tool>`), else by what it
    /// was given. Its arguments are its own, never read as an envelope, so
    /// this goes no deeper than [`pill_proto::tool_run::unwrap`] did.
    fn ran(&self, run: &pill_proto::tool_run::Unwrapped) -> bool {
        server_called(&run.tool).is_some_and(|server| self.server(server)) || (run.tool != pill_proto::tool_run::TOOL_RUN && self.given(&run.tool, &run.arguments))
    }

    /// Whether a call of `tool_id` given its own arguments `args` is a
    /// call of it.
    fn given(&self, tool_id: &str, args: &Value) -> bool {
        self.given_flat(tool_id, Some(args))
    }

    fn given_flat(&self, tool_id: &str, input: Option<&Value>) -> bool {
        // As the hub names it: a harness's title and Pill's prefix aside
        // (`Running tool_run`, `mcp__pill__integration_exec`).
        let tool_id = pill_proto::tool_run::untitled(tool_id);
        let named = pill_proto::tool_run::normalized_name(tool_id, &pill_proto::tool_run::served);
        match named.as_str() {
            "integration_exec" => input.is_some_and(|input| self.exec(&exec_args(input))),
            // A Code Mode call of any harness (Pi's `codemode`, OpenCode's
            // `execute`, Claude Code's `REPL`, Codex's `code_mode`, an
            // `exec` given a script): by the script it ran, whichever key
            // holds it.
            _ if pill_proto::transcript::is_code_mode_call(tool_id, input) => {
                input.and_then(pill_proto::transcript::code_mode_source).is_some_and(|code| self.code(code))
            }
            _ if pill_proto::tool_run::is_run(tool_id) => input.is_some_and(|input| {
                self.ran(&pill_proto::tool_run::unwrap(pill_proto::tool_run::TOOL_RUN, input, &pill_proto::tool_run::served))
            }),
            _ => tool_id.strip_prefix("mcp__").and_then(|rest| rest.split_once("__")).is_some_and(|(server, _)| self.server(server)),
        }
    }

    /// An `integration_exec` run's arguments: of it, and of the profile.
    fn exec(&self, args: &Value) -> bool {
        let named = |key: &str| args.get(key).and_then(Value::as_str).map(|text| text.trim().to_lowercase());
        if named("integration").as_deref() != Some(self.integration_id.as_str()) {
            return false;
        }
        match (&self.profile, named("profile")) {
            (None, _) => true,
            // None named (its route, or its only one), or the default: it
            // may have been this one only if this one was the bare one.
            (Some(_), None) => self.include_bare,
            (Some(_), Some(named)) if named.is_empty() || named == DEFAULT_PROFILE => self.include_bare,
            (Some(names), Some(named)) => names.contains(&named),
        }
    }

    /// A `codemode` run's code: whether it names one of its servers, or
    /// runs `integration_exec` of it.
    fn code(&self, code: &str) -> bool {
        let code = code.to_lowercase();
        let words: Vec<&str> = code.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-')).filter(|word| !word.is_empty()).collect();
        let named = words.iter().any(|word| self.server(word) || word.split("__").any(|part| self.server(part)));
        named || (code.contains("integration_exec") && code.contains(&self.integration_id))
    }

    fn server(&self, server: &str) -> bool {
        // Sorted as it was made, and kept so on disk.
        if self.exact.binary_search_by(|name| name.as_str().cmp(server)).is_ok() {
            return true;
        }
        let Some(prefix) = &self.prefix else { return false };
        server.starts_with(prefix.as_str()) && !self.excluded.iter().any(|other| server == other || server.strip_prefix(other.as_str()).is_some_and(|rest| rest.starts_with('_')))
    }

    /// As the transcript store takes it.
    pub fn into_match(self) -> crate::transcripts::RetentionMatch {
        Arc::new(move |tool_id: &str, input: Option<&Value>| self.matches(tool_id, input))
    }
}

/// The server an MCP tool's name calls (`mcp:<server>:<tool>`, or
/// `mcp__<server>__<tool>` as a harness names it); none for any other tool.
pub(crate) fn server_called(tool_id: &str) -> Option<&str> {
    if let Some(rest) = tool_id.strip_prefix("mcp:") {
        return rest.split(':').next().filter(|server| !server.is_empty());
    }
    tool_id.strip_prefix("mcp__")?.split_once("__").map(|(server, _)| server).filter(|server| !server.is_empty())
}

/// Every name the hub gives (or gave) `entry`'s server named for `slug`
/// (`many`: one of several profiles, [`integration_server_name`]) and its
/// bundle's members: as it names them now, and as it did before names were
/// held to 40 characters (cut at 64), what a transcript written then names
/// them by. With `key` (the profile's id, or a connection's with none, as
/// its servers' ids are worked out from, [`integration_server_id`]), each
/// also as it is named apart where another server's name met it, now
/// ([`deduped_server_name`]) and before ([`legacy_deduped_server_name`]).
/// Each with whether it is named apart so (`true`): only that server's.
fn server_names(entry: &Entry, slug: Option<&str>, many: bool, key: Option<&str>) -> Vec<(String, bool)> {
    let (name, legacy) = (integration_server_name(&entry.id, slug, many), legacy_integration_server_name(&entry.id, slug, many));
    let members = &entry.manifest.runtime.remote_mcp_servers;
    let mut out = vec![(name.clone(), false), (legacy.clone(), false)];
    if let Some(key) = key {
        // A `stdio_mcp` server has one id more for each level that pins its
        // own switches: all of them, whatever the manifest pins now.
        let ids = if entry.manifest.runtime.mode == RuntimeMode::StdioMcp { stdio_server_ids(&entry.id, key).to_vec() } else { vec![integration_server_id(&entry.id, key)] };
        for id in ids {
            out.push((deduped_server_name(&name, &id), true));
            out.push((legacy_deduped_server_name(&legacy, &id), true));
        }
    }
    for member in members.iter().map(|member| member.id.as_str()) {
        let (now, before) = (bundle_member_name(&name, member), legacy_bundle_member_name(&legacy, member));
        if let Some(key) = key {
            let id = integration_server_id(&entry.id, &bundle_member_key(key, member));
            out.push((deduped_server_name(&now, &id), true));
            out.push((legacy_deduped_server_name(&before, &id), true));
        }
        out.push((now, false));
        out.push((before, false));
    }
    out
}

/// A node's envelope of a call (`{kind: "mcp", server, tool, input}`,
/// `{kind: "unknown", name, input}`), as its engine wrote it: the server
/// (an MCP call's), the name it called (a harness's title of it aside,
/// [`pill_proto::tool_run::untitled`]; empty where an MCP call says none) and
/// what it was given (none where that is no object: left out, or cut to
/// words).
struct CallEnvelope<'a> {
    server: Option<&'a str>,
    name: &'a str,
    input: Option<&'a Value>,
}

/// `input` read as a node's call envelope ([`CallEnvelope`]): none when it
/// is no `mcp` or `unknown` call (a call's own arguments, as the hub and an
/// older node keep them).
fn call_envelope(input: &Value) -> Option<CallEnvelope<'_>> {
    let field = |key: &str| input.get(key).and_then(Value::as_str);
    let (server, name) = match field("kind")? {
        "mcp" => (field("server"), field("tool").unwrap_or_default()),
        "unknown" => (None, field("name")?),
        _ => return None,
    };
    let input = input.get("input").filter(|inner| inner.is_object());
    Some(CallEnvelope { server, name: pill_proto::tool_run::untitled(name), input })
}

/// Whether `input`, a node's envelope of a call of Pill's, no longer says
/// what it called: its name scrubbed, or a `tool_run` with no tool or
/// arguments that read (a call written into its `name`, cut for its size).
pub(crate) fn names_no_call(input: &Value) -> bool {
    use pill_proto::tool_run::{is_run, served, unwrap, Shape, PILL_SERVER, TOOL_RUN};
    let Some(envelope) = call_envelope(input).filter(|envelope| envelope.server.is_none_or(|server| server == PILL_SERVER)) else { return false };
    envelope.name == pill_proto::REDACTED_RECORD_TEXT
        || (is_run(envelope.name) && envelope.input.is_none_or(|given| matches!(unwrap(TOOL_RUN, given, &served).shape, Shape::Refused(_))))
}

/// What an `integration_exec` call was given: the run's own arguments,
/// under a `tool_run` that carried it.
fn exec_args(input: &Value) -> Value {
    let unwrapped = pill_proto::tool_run::unwrap(pill_proto::tool_run::TOOL_RUN, input, &pill_proto::tool_run::served);
    if unwrapped.tool == "integration_exec" {
        return unwrapped.arguments.into_owned();
    }
    input.clone()
}

/// The retention-bound integrations `thread` called in its session, as the
/// hub stamps them on its record writes; none for any other caller.
pub fn sources_of(way: &WayIn, actor: &pill_proto::Actor) -> Vec<RetentionSource> {
    match actor {
        pill_proto::Actor::Thread { thread } => way.transcripts.retention_sources(thread),
        _ => Vec::new(),
    }
}

/// Whether `command` is one the hub stamps ([`stamp`]).
pub fn stampable(command: &Command) -> bool {
    matches!(
        command,
        Command::WikiWrite(_)
            | Command::WikiSplit(_)
            | Command::BoardPost(_)
            | Command::BoardReply(_)
            | Command::BoardPostMany(_)
            | Command::BoardEdit(_)
            | Command::BoardTaskCreate(_)
            | Command::BoardTaskPlan(_)
            | Command::BoardTaskRenew(_)
            | Command::BoardTaskComplete(_)
            | Command::BoardTaskFail(_)
            | Command::BoardTaskBlock(_)
            | Command::BoardTaskRelease(_)
            | Command::BoardTaskMove(_)
            | Command::BoardTaskUnblock(_)
            | Command::BoardTaskCancel(_)
            | Command::BoardTaskReopen(_)
            | Command::BoardSchedule(_)
            | Command::DecisionRecord(_)
            | Command::AskRaise(_)
            | Command::AskEdit(_)
            | Command::AskAnswer(_)
            | Command::AskAnswerMany(_)
            | Command::AskWithdraw(_)
            | Command::AskUpdate(_)
            | Command::ItemFile(_)
            | Command::ItemHold(_)
            | Command::ItemStuck(_)
            | Command::ItemClose(_)
            | Command::ItemReopen(_)
            | Command::ItemDrop(_)
            | Command::ItemBatch(_)
            | Command::PageCreate(_)
            | Command::PageAddVersion(_)
            | Command::NoteAdd(_)
            | Command::NoteAddress(_)
            | Command::AssistantNoteWrite(_)
            | Command::SnippetSave(_)
            | Command::AskCombine(_)
            | Command::AskEscalate(_)
            | Command::WaitAdd(_)
            | Command::HoldSet(_)
    )
}

/// The sources the hub holds for a held write an owner approved, by the
/// id of the envelope it is applied in ([`hold_for_approval`]).
static HELD: LazyLock<Mutex<HashMap<String, Vec<RetentionSource>>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

/// The sources a write already carries (as the hub stamped it).
pub fn sources_in(command: &Command) -> Vec<RetentionSource> {
    let carried: Vec<RetentionSource> = match command {
        Command::WikiWrite(write) => write.retention_sources.clone(),
        Command::WikiSplit(split) => split.retention_sources.clone(),
        Command::BoardPost(post) | Command::BoardReply(post) => post.retention_sources.clone(),
        Command::BoardPostMany(many) => many.posts.iter().flat_map(|post| post.retention_sources.clone()).collect(),
        Command::BoardEdit(edit) => edit.retention_sources.clone(),
        Command::BoardTaskCreate(create) => create.retention_sources.clone(),
        Command::BoardTaskPlan(plan) => plan.retention_sources.clone(),
        Command::BoardTaskRenew(fence) | Command::BoardTaskComplete(fence) | Command::BoardTaskFail(fence) | Command::BoardTaskBlock(fence) | Command::BoardTaskRelease(fence) => fence.retention_sources.clone(),
        Command::BoardTaskMove(task_move) => task_move.retention_sources.clone(),
        Command::BoardTaskUnblock(settle) | Command::BoardTaskCancel(settle) | Command::BoardTaskReopen(settle) => settle.retention_sources.clone(),
        Command::BoardSchedule(schedule) => schedule.retention_sources.clone(),
        Command::DecisionRecord(decision) => decision.retention_sources.clone(),
        Command::AskRaise(raise) => raise.retention_sources.clone(),
        Command::AskEdit(edit) => edit.retention_sources.clone(),
        Command::AskAnswer(answer) => answer.retention_sources.clone(),
        Command::AskAnswerMany(many) => many.retention_sources.clone(),
        Command::AskWithdraw(withdraw) => withdraw.retention_sources.clone(),
        Command::AskUpdate(update) => update.retention_sources.clone(),
        Command::ItemFile(file) => file.retention_sources.clone(),
        Command::ItemHold(hold) => hold.retention_sources.clone(),
        Command::ItemStuck(stuck) => stuck.retention_sources.clone(),
        Command::ItemClose(close) => close.retention_sources.clone(),
        Command::ItemReopen(note) | Command::ItemDrop(note) => note.retention_sources.clone(),
        Command::ItemBatch(batch) => batch.retention_sources.clone(),
        Command::PageCreate(page) => page.retention_sources.clone(),
        Command::PageAddVersion(page) => page.retention_sources.clone(),
        Command::NoteAdd(note) => note.retention_sources.clone(),
        Command::NoteAddress(note) => note.retention_sources.clone(),
        Command::AssistantNoteWrite(note) => note.retention_sources.clone(),
        Command::SnippetSave(snippet) => snippet.retention_sources.clone(),
        Command::AskCombine(combine) => combine.retention_sources.clone(),
        Command::AskEscalate(escalate) => escalate.retention_sources.clone(),
        Command::WaitAdd(wait) => wait.retention_sources.clone(),
        Command::HoldSet(hold) => hold.retention_sources.clone(),
        _ => Vec::new(),
    };
    pill_proto::merge_retention_sources(&[], &carried)
}

/// A thread's write held for the owner's yes (a pinned wiki page's, say)
/// is applied as the owner once approved (`WayIn::finish_held`): it keeps
/// the sources the hub stamped on it when the thread asked (kept in the
/// ask, the hub's own word), with what the asking thread called since.
/// Held for that one envelope (`envelope_id`, the hub's own) and taken by
/// [`stamp`]; any other write by a member still carries none.
pub fn hold_for_approval(way: &WayIn, envelope_id: &str, asker: Option<&ThreadId>, command: &Command) {
    if !stampable(command) {
        return;
    }
    let mut sources = sources_in(command);
    if let Some(thread) = asker {
        sources = pill_proto::merge_retention_sources(&sources, &way.transcripts.retention_sources(thread));
    }
    HELD.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(envelope_id.to_owned(), sources);
}

/// What [`hold_for_approval`] held for `envelope_id`, if [`stamp`] never
/// took it (the write was refused before): let go.
pub fn release_held(envelope_id: &str) {
    HELD.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(envelope_id);
}

/// Stamps a record write with where its words may have come from
/// (`retention_sources`): the hub's word, never the caller's, so no caller
/// can leave a tag off nor put one on. A thread's carries what it called
/// in its session; a held write an owner approved, what the hub held for
/// it ([`hold_for_approval`]); any other caller's (a member, a thread that
/// called nothing bound) carries none, whatever it sent. Every other
/// command is left as it is, at once.
pub fn stamp(way: &WayIn, actor: &pill_proto::Actor, envelope_id: &str, command: &mut Command) {
    if !stampable(command) {
        return;
    }
    // Only an owner's yes the hub applies (`WayIn::finish_held`'s own
    // envelope) is ever taken as held.
    let approval = matches!(actor, pill_proto::Actor::Member { .. }) && envelope_id.starts_with("setting-approved:");
    let held = if approval { HELD.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(envelope_id) } else { None };
    let sources = held.unwrap_or_else(|| sources_of(way, actor));
    match command {
        Command::WikiWrite(write) => write.retention_sources = sources,
        Command::WikiSplit(split) => split.retention_sources = sources,
        Command::BoardPost(post) | Command::BoardReply(post) => post.retention_sources = sources,
        Command::BoardPostMany(many) => many.posts.iter_mut().for_each(|post| post.retention_sources = sources.clone()),
        Command::BoardEdit(edit) => edit.retention_sources = sources,
        Command::BoardTaskCreate(create) => create.retention_sources = sources,
        Command::BoardTaskPlan(plan) => plan.retention_sources = sources,
        Command::BoardTaskRenew(fence) | Command::BoardTaskComplete(fence) | Command::BoardTaskFail(fence) | Command::BoardTaskBlock(fence) | Command::BoardTaskRelease(fence) => fence.retention_sources = sources,
        Command::BoardTaskMove(task_move) => task_move.retention_sources = sources,
        Command::BoardTaskUnblock(settle) | Command::BoardTaskCancel(settle) | Command::BoardTaskReopen(settle) => settle.retention_sources = sources,
        Command::BoardSchedule(schedule) => schedule.retention_sources = sources,
        Command::DecisionRecord(decision) => decision.retention_sources = sources,
        Command::AskRaise(raise) => raise.retention_sources = sources,
        Command::AskEdit(edit) => edit.retention_sources = sources,
        Command::AskAnswer(answer) => answer.retention_sources = sources,
        Command::AskAnswerMany(many) => many.retention_sources = sources,
        Command::AskWithdraw(withdraw) => withdraw.retention_sources = sources,
        Command::AskUpdate(update) => update.retention_sources = sources,
        Command::ItemFile(file) => file.retention_sources = sources,
        Command::ItemHold(hold) => hold.retention_sources = sources,
        Command::ItemStuck(stuck) => stuck.retention_sources = sources,
        Command::ItemClose(close) => close.retention_sources = sources,
        Command::ItemReopen(note) | Command::ItemDrop(note) => note.retention_sources = sources,
        Command::ItemBatch(batch) => batch.retention_sources = sources,
        Command::PageCreate(page) => page.retention_sources = sources,
        Command::PageAddVersion(page) => page.retention_sources = sources,
        Command::NoteAdd(note) => note.retention_sources = sources,
        Command::NoteAddress(note) => note.retention_sources = sources,
        Command::AssistantNoteWrite(note) => note.retention_sources = sources,
        Command::SnippetSave(snippet) => snippet.retention_sources = sources,
        Command::AskCombine(combine) => combine.retention_sources = sources,
        Command::AskEscalate(escalate) => escalate.retention_sources = sources,
        Command::WaitAdd(wait) => wait.retention_sources = sources,
        Command::HoldSet(hold) => hold.retention_sources = sources,
        _ => {}
    }
}

/// `profile`'s scope, with whether it takes the bare calls, read from the
/// record (before the profile goes).
pub fn profile_scope(store: &pill_record::SqliteStore, row: &pill_proto::IntegrationProfileRow) -> Scope {
    let profiles = store.all::<pill_proto::IntegrationProfileRow>().map(|all| all.iter().filter(|p| p.integration_id == row.integration_id).count()).unwrap_or(1);
    let profile = ProfileRef { id: row.id.clone(), slug: row.slug.clone(), name: row.name.clone() };
    let include_bare = bare_for(&profile, profiles);
    Scope { integration_id: row.integration_id.clone(), profile: Some(profile), include_bare, held: Held::default() }
}

/// The integration (and profile) a disconnect-like command lets go of, read
/// before it is applied (a removed profile is gone after). None for any
/// other command.
pub fn scope_of(store: &pill_record::SqliteStore, command: &Command) -> Option<Scope> {
    use pill_proto::{IntegrationConnectionRow, IntegrationProfileRow};
    match command {
        Command::IntegrationDisconnect(disconnect) => {
            let row = store.find::<IntegrationConnectionRow>(disconnect.connection.as_str()).ok()??;
            Some(Scope::whole_in(store, row.integration_id))
        }
        Command::IntegrationProfileRemove(remove) => {
            let row = store.find::<IntegrationProfileRow>(remove.profile.as_str()).ok()??;
            Some(profile_scope(store, &row))
        }
        Command::IntegrationProfileSecretClear(clear) => {
            let integration = clear.integration_id.trim().to_lowercase();
            let named = clear.profile_id.trim();
            let row = store.all::<IntegrationProfileRow>().ok()?.into_iter().find(|p| p.integration_id == integration && (p.id.as_str() == named || p.slug.eq_ignore_ascii_case(named)));
            Some(match row {
                Some(row) => profile_scope(store, &row),
                None => Scope::whole_in(store, integration),
            })
        }
        Command::IntegrationPluginRemove(remove) => Some(Scope::whole_in(store, remove.plugin.trim().to_lowercase())),
        _ => None,
    }
}

/// The catalog entry of `integration_id`, as the owner's catalog has it
/// now (a plugin of the owner's own included, still kept), when it bounds
/// what Pill keeps.
pub fn bound_entry(way: &WayIn, integration_id: &str) -> Option<Entry> {
    let catalog = way.custom_plugins.for_owner();
    catalog.get(integration_id).filter(|entry| entry.manifest.retention.is_some()).cloned()
}

/// What a disconnect-like `command` lets go of, read before it is applied,
/// with its integration's entry where that bounds what Pill keeps: boxed,
/// so the way in holds a pointer across the command's await. A profile's
/// secrets cleared only in part lets go of nothing when what it clears
/// leaves it signed in ([`secret_clear_disconnects`]).
pub async fn bound_scope(way: &WayIn, command: Command) -> Option<Box<(Scope, Entry)>> {
    let keys = match &command {
        Command::IntegrationProfileSecretClear(clear) => Some(clear.keys.clone()),
        _ => None,
    };
    let (scope, provider) = way
        .record
        .read(move |store| {
            Ok(scope_of(store, &command).map(|scope| {
                let provider = scope.profile.as_ref().and_then(|profile| store.find::<pill_proto::IntegrationProfileRow>(profile.id.as_str()).ok().flatten()).and_then(|row| row.provider);
                (scope, provider)
            }))
        })
        .await
        .ok()
        .flatten()?;
    let entry = bound_entry(way, &scope.integration_id)?;
    if keys.is_some_and(|keys| !secret_clear_disconnects(&entry, provider.as_deref(), &keys)) {
        return None;
    }
    Some(Box::new((scope, entry)))
}

/// Whether clearing a profile's secrets `keys` (by their names in its way
/// in, or their `env`) signs it out, so what Pill keeps of its data goes:
/// all of them (none named); a hosted server's API key the hub keeps
/// (`auth.remote_mcp_api_key`, its only one); any secret its way in
/// requires (`required`, the default); or every secret its way in keeps.
/// Only optional ones cleared, its required ones kept, it stays signed in
/// and nothing is purged. Fails closed: a way in that cannot be read, one
/// with no secrets, or a name it does not keep, signs it out.
pub fn secret_clear_disconnects(entry: &Entry, provider: Option<&str>, keys: &[String]) -> bool {
    let keys: Vec<&str> = keys.iter().map(|key| key.trim()).filter(|key| !key.is_empty()).collect();
    if keys.is_empty() {
        return true;
    }
    let manifest = &entry.manifest;
    if let Ok(key) = manifest.remote_mcp_api_key(provider) {
        if keys.iter().any(|named| *named == key.secret || *named == key.env) {
            return true;
        }
    }
    let Ok(way_in) = manifest.way(provider) else { return true };
    let secrets: Vec<&pill_plugin::integration::AuthSecret> = way_in.secrets.iter().chain(manifest.auth.secrets.iter()).collect();
    let named = |secret: &pill_plugin::integration::AuthSecret| keys.iter().any(|key| *key == secret.name || *key == secret.env);
    if secrets.is_empty() || keys.iter().any(|key| !secrets.iter().any(|secret| secret.name == *key || secret.env == *key)) {
        return true;
    }
    secrets.iter().any(|secret| secret.required && named(secret)) || secrets.iter().all(|secret| named(secret))
}

/// The disconnect-like command an owner's setup step named by his screen
/// (`crate::integrations::unrecorded`) amounts to, whose scope is read
/// before it runs: a profile's secrets cleared, a plugin removed, or a
/// profile signed out (`integration.owner_step` `logout`, as all of its
/// secrets cleared: with no profile named, the `default` one, else the
/// whole integration where none is kept so). None for any other step.
pub fn setup_letting_go(name: &str, args: &Value) -> Option<Command> {
    use pill_proto::integrations_exec::{OWNER_STEP_COMMAND, UNRECORDED_PLUGIN_COMMANDS};
    let text = |key: &str| args.get(key).and_then(Value::as_str).map(str::trim).filter(|text| !text.is_empty()).map(str::to_owned);
    match name {
        "integration.profile_secret_clear" => {
            let keys = match args.get("keys") {
                None | Some(Value::Null) => Vec::new(),
                Some(Value::Array(keys)) => keys.iter().map(|key| key.as_str().map(str::to_owned)).collect::<Option<Vec<_>>>()?,
                Some(_) => return None,
            };
            Some(Command::IntegrationProfileSecretClear(pill_proto::IntegrationProfileSecretClear { integration_id: text("integration_id")?, profile_id: text("profile_id")?, keys }))
        }
        _ if name == UNRECORDED_PLUGIN_COMMANDS[3] => Some(Command::IntegrationPluginRemove(pill_proto::IntegrationPluginNamed { plugin: text("plugin")? })),
        _ if name == OWNER_STEP_COMMAND && text("step").as_deref() == Some("logout") => Some(Command::IntegrationProfileSecretClear(pill_proto::IntegrationProfileSecretClear {
            integration_id: text("integration_id")?,
            profile_id: text("profile_id").unwrap_or_else(|| DEFAULT_PROFILE.to_owned()),
            keys: Vec::new(),
        })),
        _ => None,
    }
}

/// Whether a disconnect-like setup step's answer let go of what it names:
/// a profile's secrets cleared, a profile signed out (its program said
/// so), a plugin removed. A refusal, a failed sign-out, lets go of nothing.
pub fn setup_let_go(output: &pill_proto::Output) -> bool {
    use pill_proto::Output;
    match output {
        Output::IntegrationSecretsCleared { ok, .. } | Output::IntegrationOwnerStep { ok, .. } => *ok,
        Output::IntegrationPluginRemoved { .. } => true,
        _ => false,
    }
}

/// A disconnect-like change was kept: when `entry` says nothing of its data
/// is kept once disconnected, everything Pill holds of it is purged. The
/// purge is kept on disk first ([`RetentionJob`]), then run in a task of
/// its own so the device's ordered lane never waits on it; what of it
/// fails, or is stopped by a restart, runs again on the hub's tick.
pub fn on_disconnect(way: &WayIn, scope: Scope, entry: Entry) {
    if !entry.manifest.retention.as_ref().is_some_and(|policy| policy.purge_on_disconnect) {
        return;
    }
    let Some(way) = way.me.get().and_then(std::sync::Weak::upgrade) else { return };
    tokio::spawn(async move {
        let catalog = way.custom_plugins.for_owner();
        let matcher = Matcher::for_scope(&entry, &scope, &catalog);
        match purge(&way, &scope, matcher, RetentionSpan::default(), true).await {
            Ok(done) => eprintln!("pill-hub: {}'s data was purged on its disconnect: {done}", scope.integration_id),
            Err(err) => eprintln!("pill-hub: {}'s data was not all purged on its disconnect (tried again soon): {err}", scope.integration_id),
        }
    });
}

/// What one purge did, said in a line.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Purged {
    pub actions: u64,
    pub threads: usize,
    pub record: bool,
    pub documents: usize,
    pub sessions_purged: usize,
    pub sessions_owed: usize,
}

impl std::fmt::Display for Purged {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} action(s) redacted in {} thread(s), record rows {}, {} document(s), {} session(s) purged, {} owed",
            self.actions,
            self.threads,
            if self.record { "purged" } else { "untouched" },
            self.documents,
            self.sessions_purged,
            self.sessions_owed
        )
    }
}

/// A new purge of `scope`, as kept before it runs. A sweep's (`span`
/// with a cut-off) reads its span; a disconnect's is held to what was
/// taken in by the time of the disconnect (`before`, now), so what the
/// integration gives once connected again (a reconnect while it, or its
/// second pass, is still to run) is never taken: an action in flight as it
/// was disconnected began before then, and its whole block goes.
pub fn new_job(way: &WayIn, scope: &Scope, matcher: &Matcher, span: RetentionSpan, documents: bool) -> RetentionJob {
    let now = way.clock.now();
    let sweep = span.before.is_some();
    let span = if sweep { span } else { RetentionSpan { after: None, before: Some(now) } };
    RetentionJob {
        id: format!("rtn_{}", way.fresh_ulid()),
        scope: scope.transcripts(),
        matcher: serde_json::to_value(matcher).unwrap_or(Value::Null),
        span,
        documents,
        sweep,
        threads: Vec::new(),
        done: Default::default(),
        attempts: 0,
        // A sweep's purge is a pass of its own; a disconnect's runs once more
        // a while after it (`RECONCILE_AFTER_MS`).
        reconciled: sweep,
        due_at: now,
        created_at: now,
        page_blobs: Vec::new(),
        kept_files: Vec::new(),
        let_go_attempts: 0,
    }
}

/// Whether what a disconnect's purge of synced documents lets go of was
/// connected, signed in or changed again after `since`: then it lets the new
/// sign-in be. For the whole integration (`profile_id` none): its connection
/// or any of its profiles. For one profile: that profile alone (signed in
/// again after its secrets were cleared, say), or a connection made anew; a
/// sibling profile's change, or a route's, never keeps the removed one's
/// copies.
async fn reconnected(way: &WayIn, integration_id: &str, profile_id: Option<&str>, since: Millis) -> bool {
    let id = integration_id.to_owned();
    let profile = profile_id.map(str::to_owned);
    way.record
        .read(move |store| {
            let connections = store.all::<pill_proto::IntegrationConnectionRow>()?;
            let profiles = store.all::<pill_proto::IntegrationProfileRow>()?;
            Ok(reconnected_in(&connections, &profiles, &id, profile.as_deref(), since))
        })
        .await
        .unwrap_or(false)
}

/// [`reconnected`], over the rows as the record holds them.
fn reconnected_in(connections: &[pill_proto::IntegrationConnectionRow], profiles: &[pill_proto::IntegrationProfileRow], integration_id: &str, profile_id: Option<&str>, since: Millis) -> bool {
    match profile_id {
        None => {
            connections.iter().any(|c| c.integration_id == integration_id && c.enabled && (c.created_at > since || c.updated_at > since))
                || profiles.iter().any(|p| p.integration_id == integration_id && (p.created_at > since || p.updated_at > since))
        }
        Some(profile) => {
            connections.iter().any(|c| c.integration_id == integration_id && c.enabled && c.created_at > since)
                || profiles.iter().any(|p| p.integration_id == integration_id && p.id.as_str() == profile && (p.created_at > since || p.updated_at > since))
        }
    }
}

/// Purges what Pill keeps of `scope`'s integration (or profile):
/// transcripts and Memory within `span`, the record's tagged rows (taken in
/// at or before `span.before`, when set), the threads' sessions, and with
/// `documents` the synced documents (a disconnect's alone). Kept on disk
/// before any of it runs ([`RetentionJob`]); what fails is run again on
/// the hub's tick ([`replay`]).
pub async fn purge(way: &WayIn, scope: &Scope, matcher: Matcher, span: RetentionSpan, documents: bool) -> Result<Purged, String> {
    let job = new_job(way, scope, &matcher, span, documents);
    way.transcripts.keep_retention_job(&job).await?;
    run_job(way, job).await
}

/// Runs a kept purge from the stage it is at: its four stages each on its
/// own (transcripts and Memory with the threads' session debts, the
/// record, synced documents, the threads' sessions), so one that fails
/// never keeps another from running. Kept after each; let go once all
/// ran (a disconnect's after its second pass), a sweep's cut-off kept then.
pub async fn run_job(way: &WayIn, mut job: RetentionJob) -> Result<Purged, String> {
    if !RUNNING.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(job.id.clone()) {
        return Err("it is running already".into());
    }
    let id = job.id.clone();
    let result = Box::pin(run_stages(way, &mut job)).await;
    RUNNING.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&id);
    result
}

async fn run_stages(way: &WayIn, job: &mut RetentionJob) -> Result<Purged, String> {
    let mut done = Purged::default();
    let mut failed: Vec<String> = Vec::new();
    let now = way.clock.now();
    // 1. Transcripts and Memory: the threads it reaches found, and owed
    // their session purges, with the redaction.
    if !job.done.transcripts {
        match serde_json::from_value::<Matcher>(job.matcher.clone()) {
            Ok(matcher) => {
                let order = RetentionOrder { matcher: matcher.into_match(), scope: job.scope.clone(), span: job.span, at: now, job: Some(job.clone()) };
                match way.transcripts.redact_retention(order).await {
                    Ok(redacted) => {
                        done.actions = redacted.blocks;
                        if let Some(kept) = redacted.job {
                            *job = kept;
                        }
                    }
                    Err(err) => failed.push(format!("transcripts: {err}")),
                }
            }
            Err(err) => failed.push(format!("its matcher could not be read: {err}")),
        }
    }
    // Stopped short of its threads, the rest runs all the same with those
    // known now, and again once they are found.
    let found = job.done.transcripts;
    let threads = if found {
        job.threads.clone()
    } else {
        let tainted = way.transcripts.tainted_threads(&job.scope, job.span.before);
        let owed: Vec<ThreadId> = tainted.iter().filter(|t| t.last_at.is_none()).map(|t| t.thread.clone()).collect();
        way.transcripts.owe_session_purge(&owed, now);
        tainted
    };
    done.threads = threads.len();
    // 2. The record.
    if !job.done.record {
        match purge_record(way, &mut *job, &threads).await {
            Ok(purged) => {
                done.record = purged;
                job.done.record = found;
            }
            Err(err) => failed.push(format!("record: {err}")),
        }
    }
    // 3. Synced documents (DL-4): never once connected again since, which
    // would let go of the new sign-in.
    if !job.documents || (!job.done.documents && reconnected(way, &job.scope.integration_id, job.scope.profile_id.as_deref(), job.created_at).await) {
        job.done.documents = true;
    } else if !job.done.documents {
        match way.deliverable_providers().purge_for_integration(way, &job.scope.integration_id, job.scope.profile_id.as_deref(), job.scope.include_bare).await {
            Ok(report) => {
                done.documents = report.deliverables;
                job.done.documents = true;
            }
            Err(err) => failed.push(format!("documents: {err}")),
        }
    }
    // 4. Sessions: owed on disk already; asked of their nodes now (a
    // thread whose session was purged since owes none).
    if !job.done.sessions {
        let ids: Vec<ThreadId> = threads.iter().filter(|t| t.last_at.is_none()).map(|t| t.thread.clone()).collect();
        let (purged, owed) = purge_sessions(way, &ids).await;
        done.sessions_purged = purged;
        done.sessions_owed = owed;
        job.done.sessions = found;
    }
    let all = job.done.transcripts && job.done.record && job.done.documents && job.done.sessions;
    if all && !job.reconciled {
        // Once more in a while: a call in flight as it ran, a write a node
        // deferred. Synced documents were let go of already: never again,
        // over a sign-in made since.
        job.reconciled = true;
        job.done = crate::transcripts::RetentionStages { documents: true, ..Default::default() };
        job.due_at = now + RECONCILE_AFTER_MS;
        way.transcripts.keep_retention_job(job).await?;
    } else if all {
        // The cleared taints whose window it took are let go: a sweep's,
        // those cleared by its cut-off.
        match (job.sweep, job.span.before) {
            (true, Some(before)) => {
                way.transcripts.prune_retention_history(&job.scope, Some(before), None);
                way.transcripts.keep_swept_to(&job.scope.integration_id, before).await;
            }
            // A disconnect's: those begun by its time (its own session
            // purge's included), never one begun after a reconnect since.
            _ => way.transcripts.prune_retention_history(&job.scope, None, job.span.before),
        }
        way.transcripts.drop_retention_job(&job.id).await;
    } else {
        job.attempts += 1;
        let wait = RETRY_FIRST_MS.saturating_mul(1 << job.attempts.min(10).saturating_sub(1)).min(RETRY_MOST_MS);
        job.due_at = now + wait;
        way.transcripts.keep_retention_job(job).await?;
    }
    if failed.is_empty() {
        Ok(done)
    } else {
        Err(format!("{} ({done})", failed.join("; ")))
    }
}

/// The record's stage: `hub.retention_purge`, only when it holds something
/// due (an idle record takes no write). Whether it wrote. What the hub
/// keeps of what it takes (page contents, the files its asks showed) is
/// read first and kept in `job` before the record lets go of it, then let
/// go of here: a hub stopped between the two lets go of it when the job
/// runs again, and a stage that could not let go of all of it is not done
/// and is tried again.
async fn purge_record(way: &WayIn, job: &mut RetentionJob, threads: &[pill_proto::RetentionThread]) -> Result<bool, String> {
    let profile_id = match &job.scope.profile_id {
        Some(profile) => Some(IntegrationProfileId::parse(profile).map_err(|err| format!("{profile}: {err:?}"))?),
        None => None,
    };
    // What the owner is told names it as their catalog does.
    let integration_name = bound_entry(way, &job.scope.integration_id).map(|entry| entry.name().to_owned());
    let order = RetentionPurge { integration_id: job.scope.integration_id.clone(), profile_id, before: job.span.before, threads: threads.to_vec(), integration_name };
    let asked = order.clone();
    let due = way.record.read(move |store| store.retention_due(&asked).map_err(|err| pill_record::StoreError::Other(format!("{err:?}")))).await.map_err(|err| err.to_string())?;
    if due {
        // What the hub keeps of the page versions and asks it takes, read
        // before they are taken (the record keeps no content, only where
        // it is), and kept with the job before the record lets go of it.
        let asked = order.clone();
        let (blobs, asks) = way
            .record
            .read(move |store| {
                let blobs = store.retention_page_blobs(&asked).map_err(|err| pill_record::StoreError::Other(format!("{err:?}")))?;
                let asks = store.retention_asks(&asked).map_err(|err| pill_record::StoreError::Other(format!("{err:?}")))?;
                Ok((blobs, asks))
            })
            .await
            .map_err(|err| err.to_string())?;
        let files = ask_files_kept(way, &asks).await;
        if !blobs.is_empty() {
            // What a purged version reads as is kept before any names it.
            way.pages.put(pill_proto::REDACTED_RECORD_TEXT)?;
        }
        if owe_more(&mut job.page_blobs, blobs) | owe_more(&mut job.kept_files, files) {
            way.transcripts.keep_retention_job(job).await?;
        }
        let id = format!("retention:{}", way.fresh_ulid());
        way.record.hub(id, Command::HubRetentionPurge(order)).await.map_err(|err| format!("{err:?}"))?;
    }
    job.page_blobs = let_go_of_page_blobs(way, std::mem::take(&mut job.page_blobs)).await;
    job.kept_files = let_go_of_ask_files(way, std::mem::take(&mut job.kept_files)).await;
    if let Some(left) = let_go_left(job) {
        return Err(left);
    }
    Ok(due)
}

/// How many times a purge's record stage tries to let go of what it took
/// ([`RetentionJob::page_blobs`], [`RetentionJob::kept_files`]) before it
/// gives up on what is left: a lasting fault (a file that cannot be
/// deleted, a check that always fails) never holds the stage, and so the
/// integration's next `derived_max_days` sweep, back for good.
pub const LET_GO_ATTEMPTS_MOST: u32 = 8;

/// What `job` could not let go of, as an error while it is tried again
/// (none: all of it went). Past [`LET_GO_ATTEMPTS_MOST`] tries it is said
/// in the hub's log by their ids and dropped: page contents to the sweep
/// of what no page names (`collect_pages`), kept files where they are.
/// Either way, a pass that ends with nothing left sets its count back to
/// none: a later pass (its reconcile) has all its tries.
fn let_go_left(job: &mut RetentionJob) -> Option<String> {
    if job.page_blobs.is_empty() && job.kept_files.is_empty() {
        // A pass that let go of all of it: a later one (its reconcile)
        // counts its own tries from none.
        job.let_go_attempts = 0;
        return None;
    }
    job.let_go_attempts = job.let_go_attempts.saturating_add(1);
    let (blobs, files) = (job.page_blobs.len(), job.kept_files.len());
    if job.let_go_attempts < LET_GO_ATTEMPTS_MOST {
        return Some(format!("{blobs} page contents and {files} kept files it took are not let go of yet"));
    }
    // Their ids alone (`sha256:…`, `att_…`), never what they hold: what
    // an operator needs to let go of them by hand.
    eprintln!(
        "pill-hub: warning: retention purge {} gave up letting go of {blobs} page contents [{}] and {files} kept files [{}] after {} tries (page contents are left to the sweep of what no page names; the kept files stay where they are kept)",
        job.id,
        job.page_blobs.join(", "),
        job.kept_files.join(", "),
        job.let_go_attempts
    );
    job.page_blobs.clear();
    job.kept_files.clear();
    job.let_go_attempts = 0;
    None
}

/// `more` added to what a job owes (each once): whether any was new.
fn owe_more(owed: &mut Vec<String>, more: Vec<String>) -> bool {
    let mut added = false;
    for one in more {
        if !owed.contains(&one) {
            owed.push(one);
            added = true;
        }
    }
    added
}

/// The files the hub keeps that `asks` show (their blocks, attachments and
/// parts: `crate::attachments::ask_shown_ids`), each kept by the thread
/// that asked (`crate::attachments::made_in`), carried into its project's
/// files or not: what it kept with words it may not keep. What a member gave in an answer (a note's
/// files, a file part's) is theirs and stays where it is kept, as an
/// answer's files always do (`crate::attachments::forget_unsent`); only
/// the ask's link to it goes. None on a hub that keeps no files.
async fn ask_files_kept(way: &WayIn, asks: &[pill_proto::Ask]) -> Vec<String> {
    let Some(stores) = way.stores.get() else { return Vec::new() };
    let shown: Vec<(pill_proto::ThreadId, Vec<pill_proto::AttachmentId>)> = asks.iter().filter_map(|ask| Some((ask.thread.clone()?, crate::attachments::ask_shown_ids(ask)))).filter(|(_, ids)| !ids.is_empty()).collect();
    if shown.is_empty() {
        return Vec::new();
    }
    let root = stores.uploads.clone();
    tokio::task::spawn_blocking(move || {
        let mut out: Vec<String> = Vec::new();
        for (thread, ids) in shown {
            for id in ids {
                let made_by_asker = crate::attachments::made_in(&root, &id).as_deref() == Some(thread.as_str());
                if made_by_asker && !out.iter().any(|kept| kept.as_str() == id.as_str()) {
                    out.push(id.to_string());
                }
            }
        }
        out
    })
    .await
    .unwrap_or_default()
}

/// The page contents a purge took: no longer read from the hub's cache,
/// and each no page names any more deleted from where the hub keeps it (a
/// content another page holds too stays for it). What could not be read
/// or deleted is said in the hub's log and given back, to be let go of
/// when the job runs again; the sweep of what no page names
/// ([`collect_pages`]) takes what a version written as the purge ran left.
async fn let_go_of_page_blobs(way: &WayIn, blobs: Vec<String>) -> Vec<String> {
    if blobs.is_empty() {
        return blobs;
    }
    for blob in &blobs {
        crate::tiers::page_cache().forget(blob);
    }
    let asked = blobs.clone();
    let named = match way.record.read(move |store| store.page_blobs_named(&asked).map_err(|err| pill_record::StoreError::Other(format!("{err:?}")))).await {
        Ok(named) => named,
        Err(err) => {
            eprintln!("pill-hub: pages a retention purge took were not checked for other pages naming them: {err}");
            return blobs;
        }
    };
    let mut left = Vec::new();
    for blob in blobs.into_iter().filter(|blob| !named.contains(blob) && blob.as_str() != pill_proto::REDACTED_PAGE_BLOB) {
        if let Err(err) = way.pages.remove(&blob) {
            eprintln!("pill-hub: a page's content a retention purge took was not deleted: {err}");
            left.push(blob);
        }
    }
    left
}

/// The files kept for the asks a purge took ([`ask_files_kept`]): each no
/// ask names any more forgotten where the hub keeps it
/// (`crate::attachments::forget`). What could not be read is given back.
async fn let_go_of_ask_files(way: &WayIn, ids: Vec<String>) -> Vec<String> {
    if ids.is_empty() {
        return ids;
    }
    let Some(stores) = way.stores.get() else { return Vec::new() };
    let asked = ids.clone();
    let named = match way.record.read(move |store| store.asks_naming(&asked).map_err(|err| pill_record::StoreError::Other(format!("{err:?}")))).await {
        Ok(named) => named,
        Err(err) => {
            eprintln!("pill-hub: files a retention purge's asks showed were not checked for other asks naming them: {err}");
            return ids;
        }
    };
    let root = stores.uploads.clone();
    let gone: Vec<pill_proto::AttachmentId> = ids.iter().filter(|id| !named.contains(*id)).filter_map(|id| pill_proto::AttachmentId::parse(id).ok()).collect();
    if tokio::task::spawn_blocking(move || gone.iter().for_each(|id| crate::attachments::forget(&root, id))).await.is_err() {
        return ids;
    }
    Vec::new()
}

/// Runs every kept purge that is due: as the hub starts, and on its tick.
/// How many ran.
pub async fn replay(way: &WayIn) -> usize {
    let now = way.clock.now();
    let due: Vec<RetentionJob> = way.transcripts.retention_jobs().into_iter().filter(|job| job.due_at <= now).collect();
    let mut ran = 0;
    for job in due {
        let what = format!("{} ({})", job.scope.integration_id, job.id);
        ran += 1;
        match run_job(way, job).await {
            Ok(done) => eprintln!("pill-hub: a retention purge owed for {what} ran: {done}"),
            Err(err) => eprintln!("pill-hub: a retention purge owed for {what} is not done yet: {err}"),
        }
    }
    ran
}

/// `threads` owe their harness sessions a purge: each node holding one and
/// able to purge is asked to now; what it purged is no longer owed (as of
/// the ask: a call made after it keeps its taint), and its opening is sent
/// whole again. What is left (a node away, from before, or a thread busy)
/// starts its next turn on a fresh session with no brief. How many were
/// purged, and how many are still owed.
pub async fn purge_sessions(way: &WayIn, threads: &[ThreadId]) -> (usize, usize) {
    if threads.is_empty() {
        return (0, 0);
    }
    let as_of = way.clock.now();
    way.transcripts.owe_session_purge(threads, as_of);
    let Some(files) = way.files().cloned() else { return (0, threads.len()) };
    let mut by_node: BTreeMap<NodeId, Vec<ThreadId>> = BTreeMap::new();
    for thread in threads {
        if let Some(node) = way.transcripts.view(thread).and_then(|view| view.node) {
            by_node.entry(node).or_default().push(thread.clone());
        }
    }
    let mut purged = 0;
    for (node, threads) in by_node {
        if !files.purges_retention(&node) {
            continue;
        }
        match files.integration(&node, IntegrationOp::PurgeThreadSessions { threads }, PURGE_WAIT).await {
            Ok(IntegrationResult::ThreadSessionsPurged { purged: done, .. }) => {
                for thread in &done {
                    way.transcripts.session_cleared(thread, as_of, true);
                }
                purged += done.len();
            }
            Ok(_) => eprintln!("pill-hub: a machine answered a retention purge with something else"),
            Err(why) => eprintln!("pill-hub: threads' sessions were not purged on their machine: {why}"),
        }
    }
    (purged, way.transcripts.session_purges_owed().iter().filter(|owed| threads.contains(owed)).count())
}

/// The purges still owed a node that came back: asked of it again.
pub fn on_node_welcomed(way: &WayIn, node: &NodeId) {
    let owed: Vec<ThreadId> = way.transcripts.session_purges_owed().into_iter().filter(|thread| way.transcripts.view(thread).and_then(|view| view.node).as_ref() == Some(node)).collect();
    if owed.is_empty() {
        return;
    }
    let Some(way) = way.me.get().and_then(std::sync::Weak::upgrade) else { return };
    tokio::spawn(async move {
        let (purged, owed) = purge_sessions(&way, &owed).await;
        if purged > 0 || owed > 0 {
            eprintln!("pill-hub: owed retention purges on a returning machine: {purged} purged, {owed} still owed");
        }
    });
}

/// Whether any built-in's `derived_max_days` could have come for something,
/// told without reading a manifest. Not where both hold nothing for it:
///
/// - the transcripts: no action a day old (the least a manifest bounds what
///   is kept to, `check_retention`), and no thread kept as having called an
///   integration, its session cleared since or not
///   ([`crate::transcripts::Transcripts::retention_could_take`]);
/// - the record: no row tagged with one, of any age
///   ([`pill_record::SqliteStore::retention_tagged`]). Looked at apart: a
///   row keeps its tag once the thread that wrote it is forgotten
///   ([`crate::transcripts::Transcripts::forget`]), its actions and what was
///   kept of its calls gone with it.
///
/// Yes where either cannot be read.
async fn built_ins_may_owe(way: &WayIn) -> bool {
    let unread = |err: String| {
        eprintln!("pill-hub: whether a retention sweep is due could not be read, so it runs: {err}");
        true
    };
    way.transcripts.flush().await;
    let (transcripts, day_ago) = (way.transcripts.clone(), way.clock.now() - DAY_MS);
    let in_transcripts = tokio::task::spawn_blocking(move || transcripts.retention_could_take(day_ago)).await;
    if in_transcripts.map_err(|err| err.to_string()).and_then(|could| could).unwrap_or_else(unread) {
        return true;
    }
    way.record.read(|store| store.retention_tagged()).await.unwrap_or_else(|err| unread(err.to_string()))
}

/// The hub's retention tick ([`REPLAY_EVERY`]): every kept purge that is
/// due runs again, and each [`crate::deliverable_providers::SWEEP_EVERY`]
/// the `derived_max_days` sweep runs: what each bounded integration (a
/// plugin of the owner's own too) said more than its days ago goes. Each
/// pass reads only the actions written since the cut-off it kept last
/// (less [`LATE_MARGIN_MS`], for a node that sent late), kept on disk once
/// the pass is all done; the record is written only when it holds
/// something due.
#[derive(Default)]
pub struct Sweep {
    last: Option<std::time::Instant>,
}

impl Sweep {
    /// One tick: how many purges ran.
    pub async fn tick(&mut self, way: &WayIn) -> usize {
        let mut ran = replay(way).await;
        if self.last.is_none_or(|last| last.elapsed() >= crate::deliverable_providers::SWEEP_EVERY) {
            self.last = Some(std::time::Instant::now());
            ran += self.run(way).await;
        }
        ran
    }

    /// The sweep alone: how many integrations had something go.
    pub async fn run(&mut self, way: &WayIn) -> usize {
        let catalog = way.custom_plugins.for_owner();
        let due = !matches!(catalog, Known::BuiltIn) || built_ins_may_owe(way).await;
        let bounded: Vec<(Entry, u32)> = if due { catalog.iter().filter_map(|entry| entry.manifest.retention.as_ref().and_then(|policy| policy.derived_max_days).map(|days| (entry.clone(), days))).collect() } else { Vec::new() };
        let pending: Vec<RetentionJob> = way.transcripts.retention_jobs();
        let mut acted = 0;
        for (entry, days) in bounded {
            // One sweep of an integration at a time: one still owed runs
            // on its own.
            if pending.iter().any(|job| job.scope.integration_id == entry.id && job.sweep) {
                continue;
            }
            let cutoff = way.clock.now() - Millis::from(days) * DAY_MS;
            let after = way.transcripts.swept_to(&entry.id).map(|swept| swept - LATE_MARGIN_MS);
            let span = RetentionSpan { after, before: Some(cutoff) };
            // Its profiles and connections as the record holds them now: a
            // long catalog id's servers' names begin with no `<base>_`.
            let id = entry.id.clone();
            let scope = way.record.read(move |store| Ok(Scope::whole_in(store, id))).await.unwrap_or_else(|_| Scope::whole(entry.id.clone()));
            let matcher = Matcher::for_scope(&entry, &scope, &catalog);
            match purge(way, &scope, matcher, span, false).await {
                Ok(done) => {
                    if done.actions > 0 || done.record {
                        acted += 1;
                        eprintln!("pill-hub: {}'s data past {days} day(s) went: {done}", entry.id);
                    }
                }
                Err(err) => eprintln!("pill-hub: {}'s data past {days} day(s) was not all swept (tried again soon): {err}", entry.id),
            }
        }
        // Purges a machine could not take before are asked again.
        let owed = way.transcripts.session_purges_owed();
        if !owed.is_empty() {
            purge_sessions(way, &owed).await;
        }
        // Page contents no page names any more, past their grace: what a
        // purge's version written as it ran left behind, say.
        match collect_pages(way, crate::pages::COLLECT_GRACE).await {
            Ok(0) => {}
            Ok(gone) => eprintln!("pill-hub: {gone} page contents no page names were collected"),
            Err(err) => eprintln!("pill-hub: page contents no page names were not collected: {err}"),
        }
        acted
    }
}

/// Takes the page contents the hub keeps that no page names, kept (or made
/// new) longer than `grace` ago ([`crate::pages::Pages::collect`]): how
/// many went. The record is read first, so a content a page names as the
/// sweep runs was kept within its grace and stays.
pub async fn collect_pages(way: &WayIn, grace: std::time::Duration) -> Result<usize, String> {
    let keep = way.record.read(|store| store.page_blobs().map_err(|err| pill_record::StoreError::Other(format!("{err:?}")))).await.map_err(|err| err.to_string())?;
    let pages = way.pages.clone();
    tokio::task::spawn_blocking(move || pages.collect(&keep, grace)).await.map_err(|err| err.to_string())
}

/// The line a thread offered retention-bound integrations is told: what
/// each lets Pill keep. None when it is offered none (no byte more).
pub fn prompt_line(entries: &[&Entry]) -> Option<String> {
    let said: Vec<String> = entries
        .iter()
        .filter_map(|entry| {
            let policy = entry.manifest.retention.as_ref()?;
            let mut rules = Vec::new();
            if policy.purge_on_disconnect {
                rules.push("purged on disconnect".to_owned());
            }
            if let Some(days) = policy.derived_max_days {
                rules.push(format!("derived data kept <= {days}d"));
            }
            Some(format!("{} ({})", entry.name(), rules.join(", ")))
        })
        .collect();
    if said.is_empty() {
        return None;
    }
    // A bound program run straight from a shell would reach its data past
    // `integration_exec`, where the hub taints the thread and purges it.
    let mut programs: Vec<String> = entries
        .iter()
        .filter(|entry| entry.manifest.retention.is_some() && entry.manifest.runtime.mode == pill_plugin::integration::RuntimeMode::Cli)
        .map(|entry| format!("`{}`", entry.manifest.runtime.command.as_deref().filter(|command| !command.trim().is_empty()).unwrap_or(entry.id.as_str())))
        .collect();
    programs.sort();
    programs.dedup();
    let shell = if programs.is_empty() { String::new() } else { format!(" Run {} only through integration_exec, never directly in a shell or terminal.", programs.join(", ")) };
    Some(format!(
        "Retention: {}. Never copy their data into any durable Pill record (wiki, board, tasks, decisions, asks, items, pages, summaries): what you write after using them is tagged and purged with them.{shell}",
        said.join("; ")
    ))
}

#[cfg(test)]
mod tests;
