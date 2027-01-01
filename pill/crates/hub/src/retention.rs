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
//! - **What its triggers keep** between polls (cursors, the ids seen, the
//!   fields watched) in the hub's own store and on the machines that ran them
//!   ([`IntegrationOp::TriggerStatePurge`]). What is past `derived_max_days`
//!   each forgets by itself (`pill_trigger_engine::TriggerStore::hold`).
//!
//! All of it at once on a disconnect, a profile's removal, a profile's
//! secrets cleared, a plugin's removal or a hosted sign-in let go
//! ([`on_disconnect`]); what is older than `derived_max_days`, every hour
//! ([`Sweep`]).

use std::cell::LazyCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, LazyLock, Mutex};

use pill_plugin::integration::RuntimeMode;
use pill_proto::integrations_exec::{IntegrationOp, IntegrationResult, DEFAULT_PROFILE};
use pill_proto::{Command, IntegrationProfileId, Millis, NodeId, RetentionPurge, RetentionSource, ThreadId};
use pill_record::StoreError;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::custom_plugins::Known;
use crate::integrations::{Catalog, Entry};
use crate::mcp_proxy::{bundle_member_key, bundle_member_name, deduped_server_name, integration_server_id, integration_server_name, legacy_bundle_member_name, legacy_deduped_server_name, legacy_integration_server_name, stdio_server_ids};
use crate::transcripts::{RetentionJob, RetentionOrder, RetentionScope, RetentionSpan, TriggerPurge};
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

/// How long after its `tries`th failed try in a row a purge is tried again.
fn retry_after(tries: u32) -> Millis {
    RETRY_FIRST_MS.saturating_mul(1 << tries.min(10).saturating_sub(1)).min(RETRY_MOST_MS)
}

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
    /// The machines that keep its sign-ins, where its triggers run.
    pub nodes: Vec<NodeId>,
}

impl Scope {
    /// The whole integration, with nothing of it held ([`Scope::whole_in`]
    /// reads what the record holds).
    pub fn whole(integration_id: impl Into<String>) -> Scope {
        Scope { integration_id: integration_id.into(), profile: None, include_bare: true, held: Held::default() }
    }

    /// The whole integration, with its profiles and connections as `store`
    /// holds them now. An error where one of its own does not read: never as
    /// if it held nothing. Another integration's that does not is no error.
    pub fn whole_in(store: &pill_record::SqliteStore, integration_id: impl Into<String>) -> Result<Scope, StoreError> {
        let mut scope = Scope::whole(integration_id);
        let id = scope.integration_id.as_str();
        let held = Held {
            nodes: hosts(store, id, None)?,
            profiles: store.integration_profiles_of(id)?.into_iter().map(|p| ProfileRef { id: p.id, slug: p.slug, name: p.name }).collect(),
            connections: store.integration_connection_of(id)?.into_iter().map(|c| c.id.as_str().to_owned()).collect(),
        };
        scope.held = held;
        Ok(scope)
    }

    /// As the transcript store reads it.
    pub fn transcripts(&self) -> RetentionScope {
        RetentionScope { integration_id: self.integration_id.clone(), profile_id: self.profile.as_ref().map(|p| p.id.to_string()), include_bare: self.profile.is_none() || self.include_bare }
    }
}

/// The machines that keep the sign-ins of `integration` (or of its one
/// `profile`), as the record says: each profile's own, else its connection's.
/// Read from its own rows alone ([`Scope::whole_in`]).
fn hosts(store: &pill_record::SqliteStore, integration: &str, profile: Option<&pill_proto::IntegrationProfileRow>) -> Result<Vec<NodeId>, StoreError> {
    let of_connection = store.integration_connection_of(integration)?.and_then(|c| c.default_node_id);
    let mut nodes: Vec<NodeId> = match profile {
        Some(profile) => profile.node_id.clone().into_iter().chain(of_connection).collect(),
        None => store.integration_profiles_of(integration)?.into_iter().filter_map(|p| p.node_id).chain(of_connection).collect(),
    };
    nodes.sort_by(|a, b| a.as_str().cmp(b.as_str()));
    nodes.dedup();
    Ok(nodes)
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
#[serde(from = "KeptMatcher")]
pub struct Matcher {
    integration_id: String,
    /// Server names taken whole: the bare one and its bundle's members
    /// (for a profile, only with `include_bare`), a profile's own and its
    /// members (for the whole integration, each profile's it held). For one
    /// profile of a bundle, its members' alone ([`given_names`]). Each as
    /// the hub names it now and as it did before names were held to 40
    /// characters (cut at 64), and as either is named where another
    /// server's name met it (`_` and its id's last 6).
    /// Compared as [`same_server`] does, in any order.
    exact: Vec<String>,
    /// Taken by its start, for the whole integration: `<base>_`, any
    /// profile's server or member.
    prefix: Option<String>,
    /// Other integrations' server names under that start, never taken.
    excluded: Vec<String>,
    /// For one profile: the names a run may give it (its id, slug and name).
    profile: Option<Vec<String>>,
    /// For one profile: a run that named none, or the default, is taken.
    #[serde(default)]
    include_bare: bool,
}

/// A [`Matcher`] as it is kept with its purge, by this hub or an older one.
#[derive(Deserialize)]
struct KeptMatcher {
    integration_id: String,
    exact: Vec<String>,
    prefix: Option<String>,
    excluded: Vec<String>,
    profile: Option<Vec<String>>,
    #[serde(default)]
    include_bare: bool,
}

impl From<KeptMatcher> for Matcher {
    fn from(kept: KeptMatcher) -> Matcher {
        let KeptMatcher { integration_id, exact, prefix, excluded, profile, include_bare } = kept;
        let mut matcher = Matcher { integration_id, exact, prefix, excluded, profile, include_bare };
        matcher.forget_memberless();
        matcher
    }
}

impl Matcher {
    /// For `entry`, or one profile of it; `catalog` names the other
    /// integrations whose servers' names start like its own.
    pub fn new(entry: &Entry, profile: Option<&ProfileRef>, include_bare: bool, catalog: &Catalog) -> Matcher {
        Matcher::among(entry, profile, include_bare, catalog.iter().map(|other| other.id.as_str()))
    }

    /// [`Matcher::new`], with every integration's id (`ids`) for the
    /// catalog, of which it reads no more.
    fn among<'a>(entry: &Entry, profile: Option<&ProfileRef>, include_bare: bool, ids: impl IntoIterator<Item = &'a str>) -> Matcher {
        let base = integration_server_name(&entry.id, None, false);
        let include_bare = profile.is_none() || include_bare;
        let names = |named: Vec<(String, bool)>| named.into_iter().map(|(name, _)| name);
        let mut exact: Vec<String> = match profile {
            None => names(server_names(entry, None, false, None)).collect(),
            Some(_) if include_bare => names(given_names(entry, None, false, None)).collect(),
            Some(_) => Vec::new(),
        };
        let prefix = match profile {
            None => Some(format!("{base}_")),
            Some(profile) => {
                exact.extend(names(given_names(entry, Some(&profile.slug), true, Some(profile.id.as_str()))));
                // Named as a lone profile (or the default) is, by the bare
                // name, where another's met it: its own id's tail names it
                // apart from its siblings'.
                exact.extend(given_names(entry, None, false, Some(profile.id.as_str())).into_iter().filter_map(|(name, apart)| apart.then_some(name)));
                None
            }
        };
        exact.sort();
        exact.dedup();
        let under = format!("{base}_");
        let mut excluded: Vec<String> = ids
            .into_iter()
            .filter(|other| *other != entry.id)
            .flat_map(|other| [integration_server_name(other, None, false), legacy_integration_server_name(other, None, false)])
            // One a harness's `_` for a `-` would put under it too.
            .filter(|name| name.get(..under.len()).is_some_and(|start| same_server(start, &under)))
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
        Matcher::for_scope_among(entry, scope, catalog.iter().map(|other| other.id.as_str()))
    }

    /// [`Matcher::for_scope`], with every integration's id for the catalog.
    fn for_scope_among<'a>(entry: &Entry, scope: &Scope, ids: impl IntoIterator<Item = &'a str>) -> Matcher {
        let mut matcher = Matcher::among(entry, scope.profile.as_ref(), scope.include_bare, ids);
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

    /// Lets go of a bundle's profile's name with no member after it, which an
    /// older hub kept among [`Self::exact`]: never a server's ([`given_names`]),
    /// but a sibling's own once `-` reads as `_`, or as it is (`calendar`'s
    /// is the default profile's Calendar server). Kept where this profile's
    /// own calls go by the bare name and its slug is a member's: that member's.
    fn forget_memberless(&mut self) {
        let Some(slug) = self.profile.as_ref().and_then(|names| names.get(1)) else { return };
        let (now, before) = (integration_server_name(&self.integration_id, Some(slug), true), legacy_integration_server_name(&self.integration_id, Some(slug), true));
        // The name as it was, cut at 64, is no member's of its own: cut again
        // for its last part and given it back, it is the same name.
        let holds = |member: &str| {
            let (now, then) = (bundle_member_name(&now, member), legacy_bundle_member_name(&before, member));
            self.exact.iter().any(|name| *name == now || (*name == then && *name != before))
        };
        // Told by a member's name of any length but 6: a lone server's own may
        // end in its id's last 6 (named apart), as `sheets` would.
        let bundle = self.exact.iter().filter_map(|name| name.rsplit_once('_')).any(|(_, last)| last.len() != 6 && holds(last));
        if bundle && !(self.include_bare && holds(slug)) {
            self.exact.retain(|name| *name != now && *name != before);
        }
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
            match server_called(tool_id) {
                Some(server) if self.server(server) => return true,
                // Pill's own (`mcp__pill__tool_run`): by what it was given,
                // as any other name of it is.
                Some(pill_proto::tool_run::PILL_SERVER) => {}
                // So is one with a single `_` after it (`mcp__pill_tool_run`),
                // which names no server: `mcp__pill_cua__click` does, its own.
                None if pill_proto::tool_run::NAME_PREFIXES.iter().any(|prefix| tool_id.starts_with(prefix)) => {}
                _ => return false,
            }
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
        self.profile_named(named("profile").as_deref())
    }

    /// Whether a run of the integration that named the profile `named`
    /// (lowercase) is one of what it matches.
    fn profile_named(&self, named: Option<&str>) -> bool {
        match (&self.profile, named) {
            (None, _) => true,
            // None named (its route, or its only one), or the default: it
            // may have been this one only if this one was the bare one.
            (Some(_), None) => self.include_bare,
            (Some(_), Some(named)) if named.is_empty() || named == DEFAULT_PROFILE => self.include_bare,
            (Some(names), Some(named)) => names.iter().any(|name| name == named),
        }
    }

    /// A `codemode` run's code: whether it names one of its servers, or
    /// runs `integration_exec` of it. For one profile, as that profile: a
    /// sibling's run stays, and so does another integration's that only
    /// mentions this one, each run told by its own arguments
    /// ([`script::Script`]).
    fn code(&self, code: &str) -> bool {
        let code = code.to_lowercase();
        if self.profile.is_none() {
            return self.names_server(&code) || (code.contains(crate::integrations::EXEC_TOOL) && code.contains(&self.integration_id));
        }
        match script::Script::read(&code) {
            Some(script) => self.script(&script),
            None => self.words(&code) || self.may_name(&code),
        }
    }

    /// One profile's, of `code` (in lowercase) that cannot be read as a
    /// script: whether a run of the integration in it has its profile worked
    /// out, with the profile's name a string somewhere in it.
    fn may_name(&self, code: &str) -> bool {
        code.contains(crate::integrations::EXEC_TOOL) && code.contains(&self.integration_id) && said(code, "profile").contains(&None) && self.quoted(code)
    }

    /// One profile's: whether its name is a string somewhere in `code`.
    fn quoted(&self, code: &str) -> bool {
        let names = self.profile.iter().flatten().map(String::as_str).chain(self.include_bare.then_some(DEFAULT_PROFILE));
        names.filter(|name| !name.is_empty()).any(|name| ['\'', '"', '`'].iter().any(|quote| code.contains(&format!("{quote}{name}{quote}"))))
    }

    /// One profile's: whether `run` is one of it, `written` telling whether
    /// the script says the profile, for a run whose profile it works out.
    fn run_is(&self, run: &script::Run<'_>, written: impl FnOnce() -> bool) -> bool {
        use script::Named;
        run.integration == self.integration_id
            && match run.profile {
                Named::None => self.profile_named(None),
                Named::Said(named) => self.profile_named(Some(named)),
                Named::WorkedOut => written(),
            }
    }

    /// One profile's: whether `script` names one of its servers (a comment
    /// is no call), or makes a run of it that is the profile's. A run whose
    /// profile the script works out is the profile's where some string of the
    /// script is its name, or says it (`'{"profile":"work"}'`); where none
    /// does, only the run's steps can say. Runs not given their arguments in
    /// their own call are told together, by all the script says outside the
    /// ones that are; a default one also by each string alone, since another
    /// profile may be said beside it. Never by the code between them: what an
    /// object there says is its own ([`script::Script::objects`]).
    fn script(&self, script: &script::Script<'_>) -> bool {
        // All the script says, so the same for each run: read once, where
        // one needs it.
        let written = LazyCell::new(|| {
            let texts = script.texts.iter().copied().filter(|text| !text.is_empty());
            texts.chain(said(&script.rest, "profile").into_iter().flatten()).any(|named| self.profile_named(Some(named)))
        });
        let ran = |run: &script::Run<'_>| self.run_is(run, || *written);
        if self.names_server(&script.rest) || script.runs.iter().any(ran) {
            return true;
        }
        // One may be given what another was, so an integration named there
        // counts too.
        if !script.unread || !(script.rest.contains(&self.integration_id) || script.runs.iter().any(|run| run.integration == self.integration_id)) {
            return false;
        }
        script.objects.iter().any(ran) || self.runs_say(&script.rest) || *written || (self.include_bare && script.strings.iter().any(|string| self.bare(string)))
    }

    /// One profile's, of `code` (in lowercase) that cannot be read as a
    /// script: by what follows each run ([`Self::runs_say`]), by the
    /// arguments of each given them in its own call and, where one is not
    /// (`integration_exec(a)`), by all that is said outside the calls that
    /// are, since any of it may be what that run was given. A sibling's run,
    /// its arguments its own, stays.
    fn words(&self, code: &str) -> bool {
        if self.runs_say(code) {
            return true;
        }
        if !code.contains(&self.integration_id) {
            return false;
        }
        let Some(script::Unreadable { runs, rest, unread }) = script::left_unread(code) else { return false };
        let written = LazyCell::new(|| self.quoted(&rest) || said(&rest, "profile").into_iter().flatten().any(|named| self.profile_named(Some(named))));
        if runs.iter().any(|run| self.run_is(run, || *written)) {
            return true;
        }
        unread && (*written || (self.include_bare && rest.split(['{', '}']).any(|object| self.bare(object))))
    }

    /// Whether `words` (in lowercase), an object's or a string's, say the
    /// integration and name no profile: the bare one's.
    fn bare(&self, words: &str) -> bool {
        said(words, "integration").contains(&Some(self.integration_id.as_str())) && names_none(words)
    }

    /// One profile's: whether `code` (in lowercase) names one of its
    /// servers, or runs `integration_exec` of it as the profile, by its words
    /// alone: each run by what is said after it, up to the next; where none
    /// says the integration there (its arguments made before it), by the
    /// whole.
    fn runs_say(&self, code: &str) -> bool {
        let id = self.integration_id.as_str();
        if self.names_server(code) {
            return true;
        }
        if !code.contains(crate::integrations::EXEC_TOOL) || !code.contains(id) {
            return false;
        }
        let runs: Vec<&str> = code.split(crate::integrations::EXEC_TOOL).skip(1).filter(|run| run.contains(id)).collect();
        let runs = if runs.is_empty() { vec![code] } else { runs };
        runs.into_iter().any(|run| {
            if names_none(run) { self.profile_named(None) } else { said(run, "profile").into_iter().flatten().any(|named| self.profile_named(Some(named))) }
        })
    }

    /// Whether `code` (in lowercase) has a word that is one of its servers'
    /// names, alone or within an MCP tool's.
    fn names_server(&self, code: &str) -> bool {
        let id = self.integration_id.as_str();
        let words = code.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-')).filter(|word| !word.is_empty());
        if words.clone().any(|word| word != id && (self.server(word) || word.split("__").any(|part| self.server(part)))) {
            return true;
        }
        // The integration's id given a run is no server's name, though the
        // bare server's is the same word: for one profile, whose run it is
        // is read apart.
        let given = if self.profile.is_some() { said(code, "integration").into_iter().filter(|named| *named == Some(id)).count() } else { 0 };
        self.server(id) && words.filter(|word| *word == id).count() > given
    }

    /// Whether `server`, as a harness names it, is one of its servers
    /// ([`same_server`]). A name just as the hub gave it wins; one that may
    /// be another integration's (`acme-tools`, called `acme_tools`, beside
    /// `acme`'s own `acme_<slug>`) is that one's. The `_` after `<base>` is
    /// the hub's own and never read from a `-`: `acme-notes` is a server
    /// somebody added by hand.
    fn server(&self, server: &str) -> bool {
        let server = server.trim();
        if self.exact.iter().any(|name| name == server) {
            return true;
        }
        if self.excluded.iter().any(|other| same_server(server, other) || named_under(server, other)) {
            return false;
        }
        self.exact.iter().any(|name| same_server(server, name)) || self.prefix.as_deref().is_some_and(|prefix| named_under(server, prefix.strip_suffix('_').unwrap_or(prefix)))
    }

    /// As the transcript store takes it.
    pub fn into_match(self) -> crate::transcripts::RetentionMatch {
        Arc::new(move |tool_id: &str, input: Option<&Value>| self.matches(tool_id, input))
    }
}

/// A server's name as every harness's spelling of it reads: in lowercase,
/// `_` for each `-` (one that allows no `-` in a server's name says
/// `better_stack`), as a node matches it.
pub(crate) fn plain_server(name: &str) -> String {
    name.trim().to_ascii_lowercase().replace('-', "_")
}

/// Whether `a` and `b` are one server's name ([`plain_server`]), neither
/// needing to be plain: a matcher kept on disk holds names as the hub gave
/// them.
fn same_server(a: &str, b: &str) -> bool {
    let plain = |byte: u8| if byte == b'-' { b'_' } else { byte.to_ascii_lowercase() };
    a.len() == b.len() && a.bytes().zip(b.bytes()).all(|(a, b)| plain(a) == plain(b))
}

/// Whether `server` is `<base>_` and more ([`same_server`]), the `_` its own.
fn named_under(server: &str, base: &str) -> bool {
    server.as_bytes().get(base.len()) == Some(&b'_') && server.get(..base.len()).is_some_and(|start| same_server(start, base))
}

/// Each `key` a script says (an argument's or a variable's), by the string
/// it is given there; none for one given anything else.
fn said<'a>(code: &'a str, key: &str) -> Vec<Option<&'a str>> {
    let string = |value: &'a str| {
        let quote = value.chars().next().filter(|c| matches!(c, '"' | '\'' | '`'))?;
        value[1..].split(quote).next().map(|named| named.trim_end_matches('\\').trim())
    };
    values(code, key).map(|value| value.and_then(string)).collect()
}

/// Each `key` a script says, by all that follows its `:` or `=`; none for
/// one with neither (`{ key }`).
fn values<'a, 'k>(code: &'a str, key: &'k str) -> impl Iterator<Item = Option<&'a str>> + use<'a, 'k> {
    let whole = move |(at, key): &(usize, &str)| !code[..*at].ends_with(in_name) && !code[at + key.len()..].starts_with(in_name);
    code.match_indices(key).filter(whole).map(move |(at, key)| {
        // The key's own closing quote, and those of a script in a string.
        let rest = code[at + key.len()..].trim_start_matches(['\\', '"', '\'', '`']).trim_start();
        Some(rest.strip_prefix([':', '='])?.trim_start().trim_start_matches('\\'))
    })
}

/// Whether `code` names no profile: it says none, or each it says is nothing.
fn names_none(code: &str) -> bool {
    values(code, "profile").all(|value| value.is_some_and(nothing))
}

/// Whether a value ([`values`]) is `null` or `undefined`: as good as none.
fn nothing(value: &str) -> bool {
    ["null", "undefined"].iter().any(|word| value.strip_prefix(word).is_some_and(|rest| !rest.starts_with(in_name)))
}

fn in_name(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '$' | '-')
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
/// A bundle's own, with no member after it, is among them though no server
/// has it ([`given_names`]). Each with whether it is named apart so (`true`): only that server's.
fn server_names(entry: &Entry, slug: Option<&str>, many: bool, key: Option<&str>) -> Vec<(String, bool)> {
    let (name, legacy) = (integration_server_name(&entry.id, slug, many), legacy_integration_server_name(&entry.id, slug, many));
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
    out.extend(member_names(entry, slug, many, key));
    out
}

/// Of [`server_names`], those a server is (or was) really given: a bundle's
/// servers are its members, never the bundle itself. For one profile's
/// purge, as the name no server has can be a sibling's server's: `work-gmail`'s
/// `<base>_work-gmail`, where a harness says `_` for `-`, is `work`'s Gmail.
fn given_names(entry: &Entry, slug: Option<&str>, many: bool, key: Option<&str>) -> Vec<(String, bool)> {
    if entry.manifest.runtime.remote_mcp_servers.is_empty() {
        return server_names(entry, slug, many, key);
    }
    member_names(entry, slug, many, key)
}

/// Of [`server_names`], its bundle's members'.
fn member_names(entry: &Entry, slug: Option<&str>, many: bool, key: Option<&str>) -> Vec<(String, bool)> {
    let (name, legacy) = (integration_server_name(&entry.id, slug, many), legacy_integration_server_name(&entry.id, slug, many));
    let mut out = Vec::new();
    for member in entry.manifest.runtime.remote_mcp_servers.iter().map(|member| member.id.as_str()) {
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

/// Whether a call of `tool`, given `input` (a node's envelope of a call of
/// Pill's, or a call's own arguments, as a Code Mode step's are), no longer
/// says what it called: its name scrubbed, a `tool_run` with no tool or
/// arguments that read (a call written into its `name`, cut for its size),
/// or an `integration_exec` that names no integration (one so written,
/// scrubbed: its name is kept, never what was written after it).
pub(crate) fn names_no_call(tool: &str, input: &Value) -> bool {
    use pill_proto::tool_run::{is_run, normalized_name, served, untitled, unwrap, Shape, PILL_SERVER, TOOL_RUN};
    use pill_proto::REDACTED_RECORD_TEXT;
    let (name, given) = match call_envelope(input) {
        Some(envelope) if envelope.server.is_some_and(|server| server != PILL_SERVER) => return false,
        Some(envelope) => (envelope.name, envelope.input),
        None => (untitled(tool), Some(input)),
    };
    let unnamed = |args: &Value| {
        let named = args.get("integration").and_then(Value::as_str).map(str::trim);
        named.is_none_or(|named| named.is_empty() || named == REDACTED_RECORD_TEXT)
    };
    if name == REDACTED_RECORD_TEXT {
        return true;
    }
    if !is_run(name) {
        // Its arguments as [`Matcher::given_flat`] reads them, here and where
        // a `tool_run` ran it.
        return normalized_name(name, &served) == crate::integrations::EXEC_TOOL && given.is_none_or(|given| unnamed(&exec_args(given)));
    }
    let Some(given) = given else { return true };
    let run = unwrap(TOOL_RUN, given, &served);
    // Or the name it ran, as an older hub scrubbed it, however many
    // `tool_run`s deep.
    matches!(run.shape, Shape::Refused(_)) || run.tool == REDACTED_RECORD_TEXT || (run.tool == crate::integrations::EXEC_TOOL && unnamed(&exec_args(&run.arguments)))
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
            | Command::ItemUpdate(_)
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
        Command::ItemUpdate(update) => update.retention_sources.clone(),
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
        Command::ItemUpdate(update) => update.retention_sources = sources,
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
/// record (before the profile goes). An error where a profile of its
/// integration, or its connection, does not read: never taken as its sole
/// one, whose purge would take its siblings' bare calls.
pub fn profile_scope(store: &pill_record::SqliteStore, row: &pill_proto::IntegrationProfileRow) -> Result<Scope, StoreError> {
    let profiles = store.integration_profiles_of(&row.integration_id)?.len();
    let profile = ProfileRef { id: row.id.clone(), slug: row.slug.clone(), name: row.name.clone() };
    let include_bare = bare_for(&profile, profiles);
    let nodes = hosts(store, &row.integration_id, Some(row))?;
    Ok(Scope { integration_id: row.integration_id.clone(), profile: Some(profile), include_bare, held: Held { nodes, ..Held::default() } })
}

/// The integration (and profile) a disconnect-like command lets go of, read
/// before it is applied (a removed profile is gone after). None for any
/// other command, or where what it names is not there. An error where a row
/// of that integration does not read, never another's.
pub fn scope_of(store: &pill_record::SqliteStore, command: &Command) -> Result<Option<Scope>, StoreError> {
    use pill_proto::{IntegrationConnectionRow, IntegrationProfileRow};
    let scope = match command {
        Command::IntegrationDisconnect(disconnect) => match store.find::<IntegrationConnectionRow>(disconnect.connection.as_str())? {
            Some(row) => Scope::whole_in(store, row.integration_id)?,
            None => return Ok(None),
        },
        Command::IntegrationProfileRemove(remove) => match store.find::<IntegrationProfileRow>(remove.profile.as_str())? {
            Some(row) => profile_scope(store, &row)?,
            None => return Ok(None),
        },
        Command::IntegrationProfileSecretClear(clear) => {
            let integration = clear.integration_id.trim().to_lowercase();
            let named = clear.profile_id.trim();
            let row = store.integration_profiles_of(&integration)?.into_iter().find(|p| p.id.as_str() == named || p.slug.eq_ignore_ascii_case(named));
            match row {
                Some(row) => profile_scope(store, &row)?,
                None => Scope::whole_in(store, integration)?,
            }
        }
        Command::IntegrationPluginRemove(remove) => Scope::whole_in(store, remove.plugin.trim().to_lowercase())?,
        _ => return Ok(None),
    };
    Ok(Some(scope))
}

/// The catalog entry of `integration_id`, as the owner's catalog has it
/// now (a plugin of the owner's own included, still kept), when it bounds
/// what Pill keeps.
pub fn bound_entry(way: &WayIn, integration_id: &str) -> Option<Entry> {
    let entry = match way.custom_plugins.for_owner() {
        Known::Joined(catalog) => catalog.get(integration_id).cloned(),
        Known::BuiltIn => crate::integrations::built_in(integration_id),
    };
    entry.filter(|entry| entry.manifest.retention.is_some())
}

/// The matchers of the retention-bound integrations `ids` (those a fork's
/// source called, or was cleared of), as the owner's catalog has them now,
/// each for the whole integration: what finds the calls its copy holds
/// unredacted ([`crate::transcripts::ForkMatchers`]). One the catalog no
/// longer bounds has none, nor one whose own rows do not read: its taint is
/// carried without one, never matched as if it held nothing.
pub async fn fork_matchers(way: &WayIn, ids: &[String]) -> crate::transcripts::ForkMatchers {
    let mut matchers = HashMap::new();
    if ids.is_empty() {
        return crate::transcripts::ForkMatchers(matchers);
    }
    let catalog = way.custom_plugins.for_owner();
    for id in ids {
        let Some(entry) = catalog.get(id).filter(|entry| entry.manifest.retention.is_some()).cloned() else { continue };
        let owned = id.clone();
        let Ok(scope) = way.record.read(move |store| Scope::whole_in(store, owned)).await else { continue };
        matchers.insert(id.clone(), Matcher::for_scope(&entry, &scope, &catalog).into_match());
    }
    crate::transcripts::ForkMatchers(matchers)
}

/// What a disconnect-like `command` lets go of, read before it is applied,
/// with its integration's entry where that bounds what Pill keeps: boxed,
/// so the way in holds a pointer across the command's await. A profile's
/// secrets cleared only in part lets go of nothing when what it clears
/// leaves it signed in ([`secret_clear_disconnects`]). An error where the
/// record does not say what it lets go of ([`scope_of`]): never nothing.
pub async fn bound_scope(way: &WayIn, command: Command) -> Result<Option<Box<(Scope, Entry)>>, crate::record::RecordError> {
    let keys = match &command {
        Command::IntegrationProfileSecretClear(clear) => Some(clear.keys.clone()),
        _ => None,
    };
    let read = way.record.read(move |store| {
        let Some(scope) = scope_of(store, &command)? else { return Ok(None) };
        let row = match &scope.profile {
            Some(profile) => store.find::<pill_proto::IntegrationProfileRow>(profile.id.as_str())?,
            None => None,
        };
        Ok(Some((scope, row.and_then(|row| row.provider))))
    });
    let Some((scope, provider)) = read.await? else { return Ok(None) };
    let Some(entry) = bound_entry(way, &scope.integration_id) else { return Ok(None) };
    if keys.is_some_and(|keys| !secret_clear_disconnects(&entry, provider.as_deref(), &keys)) {
        return Ok(None);
    }
    Ok(Some(Box::new((scope, entry))))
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
            Some(Command::IntegrationProfileSecretClear(pill_proto::IntegrationProfileSecretClear { integration_id: text("integration_id")?, profile_id: text("profile_id")?, keys, node_id: None, hub_keyed: false }))
        }
        _ if name == UNRECORDED_PLUGIN_COMMANDS[3] => Some(Command::IntegrationPluginRemove(pill_proto::IntegrationPluginNamed { plugin: text("plugin")? })),
        _ if name == OWNER_STEP_COMMAND && text("step").as_deref() == Some("logout") => Some(Command::IntegrationProfileSecretClear(pill_proto::IntegrationProfileSecretClear {
            integration_id: text("integration_id")?,
            profile_id: text("profile_id").unwrap_or_else(|| DEFAULT_PROFILE.to_owned()),
            keys: Vec::new(),
            node_id: None,
            hub_keyed: false,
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
        in_flight: Vec::new(),
        redacting: Vec::new(),
        attempts: 0,
        untried_attempts: 0,
        // A sweep's purge is a pass of its own; a disconnect's runs once more
        // a while after it (`RECONCILE_AFTER_MS`).
        reconciled: sweep,
        triggers_untried: false,
        due_at: now,
        created_at: now,
        page_blobs: Vec::new(),
        kept_files: Vec::new(),
        let_go_attempts: 0,
        triggers: (!sweep).then(|| {
            let mut profiles: Vec<String> = scope.profile.iter().flat_map(|profile| [profile.id.to_string(), profile.slug.clone()]).collect();
            if scope.include_bare && !profiles.is_empty() {
                profiles.push(DEFAULT_PROFILE.to_owned());
            }
            TriggerPurge { profiles, nodes: scope.held.nodes.clone(), owed: scope.held.nodes.clone() }
        }),
    }
}

/// Why [`purge_triggers`] is not over.
enum Unpurged {
    /// What it goes by did not read: no machine was asked, and each is owed as
    /// it was, none known to be away.
    Unasked(String),
    /// So many were asked, or known to be away, and owe it still.
    Away(usize),
}

impl std::fmt::Display for Unpurged {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Unpurged::Unasked(why) => f.write_str(why),
            Unpurged::Away(left) => write!(f, "{left} machine(s) away"),
        }
    }
}

/// The triggers' stage: what `purge` names is forgotten in the hub's own store
/// and on each machine still owed it. One no longer paired, or from before
/// triggers were held to a retention (never sent one that is), owes nothing;
/// one away is asked as it is back ([`on_node_welcomed`]), or when the job runs
/// again. `here`: in the hub's own store too.
///
/// Which are paired is read from the owed machines' rows alone, another's that
/// does not read being no error, and all of them before any is asked: one of
/// theirs that does not read is never taken for no longer paired, nor asked.
async fn purge_triggers(way: &WayIn, integration_id: &str, purge: &mut TriggerPurge, here: bool) -> Result<(), Unpurged> {
    if here {
        let (data, integration, profiles) = (way.data.clone(), integration_id.to_owned(), purge.profiles.clone());
        let done = tokio::task::spawn_blocking(move || {
            if !pill_trigger_engine::TriggerStore::path(&data).exists() {
                return Ok(0);
            }
            pill_trigger_engine::TriggerStore::open(&data)?.purge_profile(&integration, &profiles)
        });
        done.await.map_err(|err| err.to_string()).and_then(|done| done).map_err(Unpurged::Unasked)?;
    }
    if purge.owed.is_empty() {
        return Ok(());
    }
    let owed = purge.owed.clone();
    let paired = way.record.read(move |store| {
        let mut paired = HashSet::new();
        for node in owed {
            if store.find::<pill_proto::Node>(node.as_str())?.is_some_and(|row| !row.revoked) {
                paired.insert(node);
            }
        }
        Ok(paired)
    });
    let paired = paired.await.map_err(|err| Unpurged::Unasked(err.to_string()))?;
    let files = way.files().cloned();
    let mut owed = Vec::new();
    for node in std::mem::take(&mut purge.owed) {
        let Some(files) = files.as_ref().filter(|_| paired.contains(&node)) else { continue };
        match files.bounds_triggers(&node) {
            Some(false) => continue,
            None => owed.push(node),
            Some(true) => {
                let op = IntegrationOp::TriggerStatePurge { integration_id: integration_id.to_owned(), profiles: purge.profiles.clone() };
                match files.integration(&node, op, PURGE_WAIT).await {
                    Ok(IntegrationResult::TriggerStateCleared { .. }) => {}
                    Ok(_) => owed.push(node),
                    Err(why) => {
                        eprintln!("pill-hub: what triggers keep was not purged on their machine: {why}");
                        owed.push(node);
                    }
                }
            }
        }
    }
    purge.owed = owed;
    if purge.owed.is_empty() { Ok(()) } else { Err(Unpurged::Away(purge.owed.len())) }
}

/// Whether what a disconnect's purge of synced documents lets go of was
/// connected, signed in or changed again after `since`: then it lets the new
/// sign-in be. For the whole integration (`profile_id` none): its connection
/// or any of its profiles. For one profile: that profile alone (signed in
/// again after its secrets were cleared, say), or a connection made anew; a
/// sibling profile's change, or a route's, never keeps the removed one's
/// copies.
///
/// Read from its integration's rows alone: another's that does not read is no
/// error. One of its own that does not is, never "not since": the new
/// sign-in's would be let go of.
async fn reconnected(way: &WayIn, integration_id: &str, profile_id: Option<&str>, since: Millis) -> Result<bool, crate::record::RecordError> {
    let id = integration_id.to_owned();
    let profile = profile_id.map(str::to_owned);
    way.record
        .read(move |store| {
            let connection = store.integration_connection_of(&id)?;
            let profiles = store.integration_profiles_of(&id)?;
            Ok(reconnected_in(connection.as_ref(), &profiles, profile.as_deref(), since))
        })
        .await
}

/// [`reconnected`], over its integration's rows as the record holds them.
fn reconnected_in(connection: Option<&pill_proto::IntegrationConnectionRow>, profiles: &[pill_proto::IntegrationProfileRow], profile_id: Option<&str>, since: Millis) -> bool {
    match profile_id {
        None => connection.is_some_and(|c| c.enabled && (c.created_at > since || c.updated_at > since)) || profiles.iter().any(|p| p.created_at > since || p.updated_at > since),
        Some(profile) => connection.is_some_and(|c| c.enabled && c.created_at > since) || profiles.iter().any(|p| p.id.as_str() == profile && (p.created_at > since || p.updated_at > since)),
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
///
/// Run as it is kept once its turn is had, never as `job` was read before:
/// another run may have moved it on since, or done all of it, and a machine
/// asked again to forget its triggers would forget a new sign-in's.
pub async fn run_job(way: &WayIn, job: RetentionJob) -> Result<Purged, String> {
    if !RUNNING.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(job.id.clone()) {
        return Err("it is running already".into());
    }
    let id = job.id;
    let kept = way.transcripts.retention_jobs().into_iter().find(|job| job.id == id);
    let result = match kept {
        Some(mut job) => Box::pin(run_stages(way, &mut job)).await,
        None => Ok(Purged::default()),
    };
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
                    Err(err) => {
                        // What it had come to change is kept on it: never
                        // written over as it was before.
                        if let Some(kept) = way.transcripts.retention_jobs().into_iter().find(|kept| kept.id == job.id) {
                            job.redacting = kept.redacting;
                            job.in_flight = kept.in_flight;
                        }
                        failed.push(format!("transcripts: {err}"));
                    }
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
    // would let go of the new sign-in, nor while that cannot be told.
    if !job.documents {
        job.done.documents = true;
    } else if !job.done.documents {
        match reconnected(way, &job.scope.integration_id, job.scope.profile_id.as_deref(), job.created_at).await {
            Ok(true) => job.done.documents = true,
            Ok(false) => match way.deliverable_providers().purge_for_integration(way, &job.scope.integration_id, job.scope.profile_id.as_deref(), job.scope.include_bare).await {
                Ok(report) => {
                    done.documents = report.deliverables;
                    job.done.documents = true;
                }
                Err(err) => failed.push(format!("documents: {err}")),
            },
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
    // 5. What its triggers keep. Once connected again since, the new sign-in's
    // triggers may have begun anywhere, and would be made to start afresh: the
    // first pass then asks nobody, here or on a machine. The second asks the
    // machines alone that were found away since it was let go, and not
    // reached: what they keep is the old sign-in's still. While that cannot be
    // told, neither asks anybody. `untried`: a first pass that never came to
    // ask them, for want of that or of what else the stage reads. It stays
    // theirs while it has not, though all the rest is in its second by then.
    let mut untried = false;
    let second = triggers_in_second_pass(job);
    let first_try = !second && job.attempts == 0;
    if !job.done.triggers {
        match job.triggers.as_mut() {
            None => job.done.triggers = true,
            Some(purge) => match reconnected(way, &job.scope.integration_id, job.scope.profile_id.as_deref(), job.created_at).await {
                Ok(true) if !second => {
                    // Never tried before, none is known to have been away.
                    if job.attempts == 0 {
                        purge.owed.clear();
                    }
                    job.done.triggers = true;
                }
                Ok(again) => {
                    if again {
                        let TriggerPurge { nodes, owed, .. } = purge;
                        owed.retain(|node| nodes.contains(node));
                    }
                    match purge_triggers(way, &job.scope.integration_id, purge, !again).await {
                        Ok(()) => job.done.triggers = true,
                        Err(err) => {
                            // With none to ask, none can be taken for away.
                            untried = first_try && !purge.owed.is_empty() && matches!(err, Unpurged::Unasked(_));
                            failed.push(format!("triggers: {err}"));
                        }
                    }
                    if second {
                        let TriggerPurge { nodes, owed, .. } = purge;
                        nodes.retain(|node| owed.contains(node));
                    }
                }
                Err(err) => {
                    untried = first_try;
                    failed.push(format!("triggers: {err}"));
                }
            },
        }
    }
    if !untried {
        job.untried_attempts = 0;
        // Asked at last, a while after it was let go: that is their second
        // pass too, and those that owe it still were found away.
        if std::mem::take(&mut job.triggers_untried) {
            if let Some(purge) = &mut job.triggers {
                purge.nodes = purge.owed.clone();
            }
        }
    }
    let rest = job.done.transcripts && job.done.record && job.done.documents && job.done.sessions;
    let all = rest && job.done.triggers;
    // What its triggers keep holds back only itself, never the second pass over
    // all the rest: not a machine away, nor a first pass that never came to ask
    // them.
    if rest && !job.reconciled {
        // Once more in a while: a call in flight as it ran, a write a node
        // deferred. Synced documents were let go of already: never again,
        // over a sign-in made since.
        job.reconciled = true;
        job.done = crate::transcripts::RetentionStages { documents: true, ..Default::default() };
        if untried {
            // Its triggers' first pass is still to come: each machine is owed
            // as it was, and none is known to be away. Taken for found away,
            // they would be asked over a sign-in made since.
            job.triggers_untried = true;
            job.untried_attempts = job.untried_attempts.saturating_add(1);
            if let Some(purge) = &mut job.triggers {
                purge.nodes.clear();
            }
        } else if let Some(purge) = &mut job.triggers {
            // Each once more, and known which were never reached.
            let away = std::mem::take(&mut purge.owed);
            purge.owed = std::mem::replace(&mut purge.nodes, away);
        }
        job.attempts = 0;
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
        // Nor is it a try, by which they would be taken for that too: counted
        // apart, it waits longer each time as one does.
        let tries = if untried { &mut job.untried_attempts } else { &mut job.attempts };
        *tries = tries.saturating_add(1);
        job.due_at = now + retry_after(*tries);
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
/// (`crate::attachments::forget`). Asked of them all first, holding none;
/// then of each to go again, held alone until it is gone
/// (`crate::deliverables::hold_alone`), so no ask on its way that names it is
/// left showing nothing. What could not be read or let go of is given back.
async fn let_go_of_ask_files(way: &WayIn, ids: Vec<String>) -> Vec<String> {
    if ids.is_empty() {
        return ids;
    }
    let Some(stores) = way.stores.get() else { return Vec::new() };
    let named = match asks_naming(way, ids.clone()).await {
        Ok(named) => named,
        Err(err) => {
            eprintln!("pill-hub: files a retention purge's asks showed were not checked for other asks naming them: {err}");
            return ids;
        }
    };
    let mut left = Vec::new();
    for id in ids.into_iter().filter(|id| !named.contains(id)) {
        let Ok(file) = pill_proto::AttachmentId::parse(&id) else { continue };
        let alone = crate::deliverables::hold_alone(&file).await;
        match asks_naming(way, vec![id.clone()]).await {
            Ok(named) if named.is_empty() => {}
            Ok(_) => continue,
            Err(err) => {
                eprintln!("pill-hub: a file a retention purge's asks showed was not checked for other asks naming it: {err}");
                left.push(id);
                continue;
            }
        }
        let root = stores.uploads.clone();
        let forgotten = tokio::task::spawn_blocking(move || {
            crate::attachments::forget(&root, &file);
            drop(alone);
        });
        if forgotten.await.is_err() {
            left.push(id);
        }
    }
    left
}

/// Which of the kept files `ids` any ask names (`Store::asks_naming`).
async fn asks_naming(way: &WayIn, ids: Vec<String>) -> Result<std::collections::BTreeSet<String>, crate::record::RecordError> {
    way.record.read(move |store| store.asks_naming(&ids).map_err(|err| pill_record::StoreError::Other(format!("{err:?}")))).await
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

/// Whether what `job`'s triggers keep is in its second pass, those it owes
/// having been asked before: not while its first never came to ask them,
/// though all the rest went on to its second
/// ([`RetentionJob::triggers_untried`]).
fn triggers_in_second_pass(job: &RetentionJob) -> bool {
    job.reconciled && !job.triggers_untried
}

/// Whether `job` still has `node` forget what its triggers keep, not reached
/// since the integration was let go. In their first pass, only while it was not
/// connected again since ([`purge_triggers_on`]).
fn owes_triggers(job: &RetentionJob, node: &NodeId) -> bool {
    !job.done.triggers && job.triggers.as_ref().is_some_and(|purge| purge.owed.contains(node) && (!triggers_in_second_pass(job) || purge.nodes.contains(node)))
}

/// Has a machine that is back forget what it still keeps of the triggers of
/// what was let go while it was away: at once, before the job is next due,
/// for a trigger of the same name signed in since would go on from it there.
async fn purge_triggers_on(way: &WayIn, node: &NodeId) {
    let owing: Vec<String> = way.transcripts.retention_jobs().into_iter().filter(|job| owes_triggers(job, node)).map(|job| job.id).collect();
    for id in owing {
        // A pass under way may have found it away: after that one.
        let mut mine = false;
        for _ in 0..PURGE_WAIT.as_secs() {
            mine = RUNNING.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(id.clone());
            if mine {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        }
        if !mine {
            continue;
        }
        if let Some(mut job) = way.transcripts.retention_jobs().into_iter().find(|job| job.id == id).filter(|job| owes_triggers(job, node)) {
            // As the first pass itself does ([`run_stages`]): not asked, and
            // owed still, while whether it was connected again cannot be told.
            let second = triggers_in_second_pass(&job);
            let left = !second
                && reconnected(way, &job.scope.integration_id, job.scope.profile_id.as_deref(), job.created_at).await.unwrap_or_else(|err| {
                    eprintln!("pill-hub: a returning machine was not asked to forget what its triggers keep, as the record could not be read: {err}");
                    true
                });
            if let Some(purge) = job.triggers.as_mut().filter(|_| !left) {
                let mut its = TriggerPurge { owed: vec![node.clone()], ..purge.clone() };
                if purge_triggers(way, &job.scope.integration_id, &mut its, false).await.is_ok() {
                    purge.owed.retain(|owed| owed != node);
                    if second {
                        purge.nodes.retain(|away| away != node);
                    }
                    if let Err(err) = way.transcripts.keep_retention_job(&job).await {
                        eprintln!("pill-hub: a returning machine's trigger purge was not noted, and is asked of it again: {err}");
                    }
                }
            }
        }
        RUNNING.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&id);
    }
}

/// The purges still owed a node that came back: asked of it again.
pub fn on_node_welcomed(way: &WayIn, node: &NodeId) {
    let owed: Vec<ThreadId> = way.transcripts.session_purges_owed().into_iter().filter(|thread| way.transcripts.view(thread).and_then(|view| view.node).as_ref() == Some(node)).collect();
    let triggers = way.transcripts.retention_jobs().iter().any(|job| owes_triggers(job, node));
    if owed.is_empty() && !triggers {
        return;
    }
    let Some(way) = way.me.get().and_then(std::sync::Weak::upgrade) else { return };
    let node = node.clone();
    tokio::spawn(async move {
        if triggers {
            purge_triggers_on(&way, &node).await;
        }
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
            forget_stale_triggers(way).await;
            ran += self.run(way).await;
        }
        ran
    }

    /// The sweep alone: how many integrations had something go.
    pub async fn run(&mut self, way: &WayIn) -> usize {
        // With no plugin of the owner's, only the bounded built-ins are read,
        // never the whole catalog: this runs at every start, and hourly.
        let (bounded, ids) = match way.custom_plugins.for_owner() {
            Known::Joined(catalog) => catalog.bounded(),
            Known::BuiltIn if built_ins_may_owe(way).await => crate::integrations::bounded_built_ins(),
            Known::BuiltIn => Default::default(),
        };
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
            // long catalog id's servers' names begin with no `<base>_`. Not
            // read, it is left to the next sweep: one with nothing held would
            // miss those, and count them as swept.
            let id = entry.id.clone();
            let scope = match way.record.read(move |store| Scope::whole_in(store, id)).await {
                Ok(scope) => scope,
                Err(err) => {
                    eprintln!("pill-hub: {}'s data past {days} day(s) was not swept, as what the record holds of it could not be read (tried again soon): {err}", entry.id);
                    continue;
                }
            };
            let matcher = Matcher::for_scope_among(&entry, &scope, ids.iter().map(String::as_str));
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

/// What the hub's own triggers keep past what their integration's retention
/// gives it is forgotten, whether or not one runs now.
async fn forget_stale_triggers(way: &WayIn) {
    let (data, now) = (way.data.clone(), way.clock.now());
    let done = tokio::task::spawn_blocking(move || {
        if !pill_trigger_engine::TriggerStore::path(&data).exists() {
            return Ok(0);
        }
        pill_trigger_engine::TriggerStore::open(&data)?.forget_stale(now)
    });
    if let Err(err) = done.await.map_err(|err| err.to_string()).and_then(|done| done) {
        eprintln!("pill-hub: what triggers keep past its time was not forgotten: {err}");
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

mod script;
#[cfg(test)]
mod tests;
