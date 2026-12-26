//! Integrations run through the hub (`architecture/integrations` §2.1.4,
//! §5, §7; Wave A3): a thread on any machine, in a cloud sandbox or in an
//! Isolated VM uses an integration another machine keeps, and the owner
//! walks an extension's live setup on the machine whose browser it is.
//!
//! - **Layer-2 tools** ([`TOOLS`]), lazy: found with `tool_find`, never in a
//!   tier's core list; `integration_catalog` and `integration_exec` are
//!   listed beside it to a thread that may run a command-line one
//!   ([`has_usable_cli`], `tools::CLI_INTEGRATIONS_LISTED`).
//!   `integration_catalog` lists what the catalog has and what this thread
//!   may use from where it runs; `integration_suggest` names the ones a
//!   task fits; `integration_exec` runs one; `integration_request_access`
//!   asks the owner for one its place lacks
//!   (`hub.integration_request_access`), and says, rather than asks, when
//!   no grant could let it reach one.
//! - **Held to the thread's access first** ([`exec`]): a runtime the record
//!   knows ([`RUNTIME_UNKNOWN`] otherwise), the record's answer for the
//!   thread where it runs (`pill_record::resolve_integration_access_for_thread`
//!   with `access_policy::runtime_of`: its place's grant within its runtime
//!   scope, or an Allow once), a profile it may use (no other is ever
//!   named to it), its capability tier (the manifest's
//!   `runtime.tier_subcommands`, read strictly:
//!   [`pill_proto::integrations_exec::tier_allows`]), the manifest's
//!   blocked subcommands (the plugin runner's own matcher) and blocked
//!   flags, and whether it may be reached from another machine at all
//!   ([`hosting_node`]: only when the owner opted its connection in
//!   (`proxy_allowed`, Rulings 36 and 42), or, the owner saying nothing, a
//!   manifest that says `"proxy_allowed": true` outright, which only those
//!   audited for it do (the pure-SaaS CLIs of `#14665`).
//! - **Then sent to the machine that keeps it** over its line
//!   ([`crate::files::Files::integration`]), as one argument vector and the
//!   names of the variables its secrets go in: no credential leaves that
//!   machine, and what comes back is scrubbed there. A caller elsewhere is
//!   marked `proxied`: the host holds its run in an empty folder of its own
//!   and refuses any word naming a path out of it.
//! - **Extension setup** ([`extension_pair_step`]): the owner's alone.
//!   Making a pairing link and opening a store page also need a screen on
//!   the machine the profile names ([`pair_gate`], Ruling 44), which the
//!   hub works out itself, never from a flag a client sends: the screen
//!   shows the hosting node's own host proof (a token only a process on
//!   that machine can read; the node never serves that file through a
//!   remote file read, by path or link), and the node checks it. The node
//!   puts the one-time pairing link on its own clipboard; only when it
//!   cannot does the link come back, to that screen and nowhere else: never
//!   kept, never logged. A store page is the manifest's own (`stores[]`),
//!   never an address a client sends. A screen sends each step as the
//!   owner's `integration.extension_pair` command ([`pair_command`],
//!   through the feed's held-aside lane), and reads the checklist with the
//!   member read of that name ([`client_extension_pair`], `poll` alone).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use pill_plugin::integration::{ExecutionLocality, FieldType, IntegrationManifest, IntegrationTier, ProfileIsolationStrategy, RuntimeMode, TierPins};
use pill_plugin::integration::ConfigDirScope;
use pill_proto::integrations_exec::{
    arg_id_check, blocked_arg_prefix, blocked_arg_prefix_reason, blocked_subcommand_reason, starts_with_flag, blocked_arg_substring, blocked_arg_substring_reason, blocked_flag, blocked_flag_value_suffix, blocked_flag_value_suffix_reason, normalized_blocked_flag, dotted_flag, dotted_flag_reason, empty_env_ref_reason, escape_reason, proxied_empty_env_ref, proxied_escaping_word_with, spec_empty_env_vars, EscapeOptions, INVALID_ARG, blocked_flag_reason, check_argv, env_name_ok, env_reserved, program_check, tier_allows_offered, BlockedFlagRule, ExtensionPairSpec, HostProof, IntegrationOp, IntegrationResult, IntegrationRunSpec,
    IntegrationTierRules, DEFAULT_PROFILE, EXEC_OUTPUT_ASKED_MOST, EXEC_OUTPUT_DEFAULT, EXEC_OUTPUT_FILE_DEFAULT, EXEC_OUTPUT_FILE_INLINE_MOST, EXEC_OUTPUT_FILE_MOST, EXEC_OUTPUT_MOST, EXEC_OUTPUT_PIECE_MOST, OutputSpool, output_spool_token_check, refused_after_start, EXEC_STDIN_MOST, EXEC_TIMEOUT_DEFAULT_MS, EXEC_TIMEOUT_MOST_MS, ISOLATED_ENV, ISOLATED_HOME, LINK_PATTERN_MOST, PAIR_STEP_MS,
    PROFILE_DIR, SHARED_DIR, TELEMETRY_BASELINE, baseline_equivalent, exec_helper_check, expect_json_check, http_probe_check, owner_step_code_check, owner_step_code_slot, SecretString, mcp_probe_tool_check, network_cidr_check, network_host_check, NETWORK_CIDRS_MOST, output_redaction_check, profile_file_check, profile_subdir_check, ArgBinding, HttpProbe, HttpProbeAlsoOk, HttpProbeHeader, HttpProbeMethod, InstallOrder, InstallStep, McpProbe, ReleaseAsset, SecretMap,
    INSTALL_DIR, normalize_github_api_endpoint, is_interpreter, is_shell, pinned_len, pins_script, secret_config_flag_override, secret_config_flag_override_normalized, secret_config_spec_check, SecretConfigFileSpec, oauth_device_run_check, OauthDeviceRun, AWS_SSO_CREDENTIAL_ENVS, AwsSsoRun, aws_sso_run_check,
    TelegramAuthRun, TELEGRAM_API_HASH_ENV, TELEGRAM_API_ID_ENV, TELEGRAM_SESSION_STRING_ENV,
};
pub use pill_proto::integrations_exec::OwnerStep;
use pill_proto::wire::ToolSpec;
use pill_proto::{
    clamp_to_offered, format_offered_tiers, highest_offered_tier, offered_tiers_normalize, tier_offered, Actor, CapabilityTier, Command, EffectiveIntegrationAccess, EffectiveRuntime, IntegrationAccessRequestRow,
    IntegrationConnectionRow, IntegrationProfileRow, IntegrationRequestAccess, IntegrationRequestState, Member, MemberRole, NodeId, Rejected, Thread, ThreadId,
};
use pill_record::SqliteStore;
use serde_json::{json, Value};

use crate::projection::{json_bytes, AGENT_READ_BYTE_CAP};
use crate::way_in::WayIn;

pub mod appdrop;
pub mod git_forge;
pub mod health;
pub mod oauth_broker;
pub mod oauth_pkce;
pub mod media_render;
pub mod local_signin;
mod owner_step;
pub mod reconcile;
pub mod outward_email_cal;
pub mod run_cloud_guard;
pub mod stripe_link;
pub mod web_deploy;
pub mod sessions;
pub mod subscriptions;
pub mod vault_lease;
pub mod preflight;
pub mod docusign_envelopes;
pub(crate) use owner_step::Lost;
pub use owner_step::{OwnerStepRegistry, OWNER_STEP_POLL_WAIT_DEFAULT_MS, OWNER_STEP_REGISTRY_MOST};
pub use stripe_link::WALLET_LIST_READ;

/// What the catalog and this thread's use of it are.
pub const CATALOG_TOOL: &str = "integration_catalog";
/// Runs one, on the machine that keeps it.
pub const EXEC_TOOL: &str = "integration_exec";
/// The ones a task fits.
pub const SUGGEST_TOOL: &str = "integration_suggest";
/// Asks the owner for one this thread's place lacks.
pub const REQUEST_ACCESS_TOOL: &str = "integration_request_access";
/// Reads one of the owner's plugin files on a machine: what it would add.
pub const PLUGIN_CHECK_TOOL: &str = "integration_plugin_check";
/// The host's check of a profile's sign-in.
pub const PROFILE_TEST_TOOL: &str = "integration_profile_test";
/// One of the manifest's own setup commands (`login`, `probe`, `logout`).
pub const OWNER_STEP_TOOL: &str = "integration_owner_step";
/// A live sign-in session started on the profile's machine.
pub const OWNER_STEP_START_TOOL: &str = "integration_owner_step_start";
/// What a live sign-in session printed since, and how it stands.
pub const OWNER_STEP_POLL_TOOL: &str = "integration_owner_step_poll";
/// A live sign-in session called off.
pub const OWNER_STEP_CANCEL_TOOL: &str = "integration_owner_step_cancel";
/// What a live sign-in session asked for, answered ([`owner_step`]).
pub const OWNER_STEP_INPUT_TOOL: &str = "integration_owner_step_input";
/// A step of an extension's setup, or its checklist.
pub const EXTENSION_PAIR_TOOL: &str = "integration_extension_pair";
/// The owner's setup steps a thread runs for him unasked
/// (`architecture/mcp-tool-parity` Wave 1): probes, checks and interactive
/// sign-ins that change nothing a thread could not undo, each run as the
/// owner on the machine it names, only for a thread that writes, outside
/// any sealed compartment, never a contact's nor in an Isolated VM
/// ([`setup_thread_owner`]). Those
/// that change what runs or what is kept (an install, a profile's secrets,
/// his plugins) are typed commands the record asks him about instead
/// (`pill_proto::INTEGRATION_SETUP_ASKED`).
pub const SETUP_TOOLS: [&str; 8] = [PLUGIN_CHECK_TOOL, PROFILE_TEST_TOOL, OWNER_STEP_TOOL, OWNER_STEP_START_TOOL, OWNER_STEP_POLL_TOOL, OWNER_STEP_CANCEL_TOOL, OWNER_STEP_INPUT_TOOL, EXTENSION_PAIR_TOOL];
/// The hub's Layer-2 integration tools, metered renders' among them
/// ([`media_render::TOOLS`], NI-W7).
pub const TOOLS: [&str; 26] = [
    CATALOG_TOOL,
    EXEC_TOOL,
    SUGGEST_TOOL,
    REQUEST_ACCESS_TOOL,
    SETUP_TOOLS[0],
    SETUP_TOOLS[1],
    SETUP_TOOLS[2],
    SETUP_TOOLS[3],
    SETUP_TOOLS[4],
    SETUP_TOOLS[5],
    SETUP_TOOLS[6],
    SETUP_TOOLS[7],
    appdrop::TOOLS[0],
    appdrop::TOOLS[1],
    appdrop::TOOLS[2],
    media_render::TOOLS[0],
    media_render::TOOLS[1],
    media_render::TOOLS[2],
    media_render::TOOLS[3],
    media_render::TOOLS[4],
    git_forge::TOOLS[0],
    git_forge::TOOLS[1],
    // NI-W5: an email or invite the member approved in Inbox, sent once.
    outward_email_cal::OUTWARD_SEND_TOOL,
    subscriptions::TOOLS[0],
    subscriptions::TOOLS[1],
    subscriptions::TOOLS[2],
];
/// What the catalog lists at most in one answer.
pub const CATALOG_MOST: usize = 40;
/// The most integrations a query may match and still be told how to use each
/// ([`usage_hints`]): past it, or with no query, the listing stays compact.
pub const CATALOG_NARROW_MOST: usize = 3;
/// What a suggestion names at most.
pub const SUGGEST_MOST: usize = 5;
/// How long past a run's own timeout the hub waits for its machine.
pub const ANSWER_GRACE: Duration = Duration::from_secs(15);
/// How long a machine has to give back one piece of a large output.
const PIECE_WAIT: Duration = Duration::from_secs(30);
/// How long a machine that went away part way through one has to come back
/// before the output is given up on.
const PIECE_RECONNECT_WAIT: Duration = Duration::from_secs(15);
/// How long it has to let go of one given up on, which it does by itself in
/// a few minutes.
const RELEASE_WAIT: Duration = Duration::from_secs(5);
const _: () = assert!(EXEC_OUTPUT_FILE_MOST as u64 <= crate::file_save::SAVE_FILE_MOST, "an output file is at most what the hub saves");
const _: () = assert!(EXEC_OUTPUT_PIECE_MOST <= pill_proto::node_files::STAGE_CHUNK_MOST, "a piece read is staged as one chunk");
/// How much longer a run's answer is waited for where its machine looks up a
/// cloud browser's live view after it: 3 s for the session's daemon to say
/// its browser, 4 s for Browser Use to list them, and 1 s over.
const LIVE_VIEW_GRACE: Duration = Duration::from_secs(8);
/// The folder of the built-in integrations, under the plugins folder.
pub const FOLDER: &str = "integrations";

// ------------------------------------------------------------------ catalog

/// A manifest as written, kept as its text alone and read when asked: the
/// few fields read from here are read seldom, and every built-in's kept
/// read was most of what the catalog held. A built-in's text is the
/// program's own, never copied.
#[derive(Clone, Debug)]
pub struct RawManifest(std::borrow::Cow<'static, str>);

impl RawManifest {
    pub fn new(text: impl Into<std::borrow::Cow<'static, str>>) -> RawManifest {
        RawManifest(text.into())
    }

    /// All of it; `null` where it does not read.
    pub fn read(&self) -> Value {
        serde_json::from_str(&self.0).unwrap_or(Value::Null)
    }

    /// One of its own fields, as [`RawManifest::read`] has it (the last of
    /// two of one name), the rest passed over and never kept.
    pub fn get(&self, key: &str) -> Option<Value> {
        struct Field<'a>(&'a str);
        impl<'de> serde::de::Visitor<'de> for Field<'_> {
            type Value = Option<Value>;

            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a manifest")
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<Option<Value>, A::Error> {
                let mut found = None;
                while let Some(name) = map.next_key::<String>()? {
                    if name == self.0 {
                        found = Some(map.next_value()?);
                    } else {
                        map.next_value::<serde::de::IgnoredAny>()?;
                    }
                }
                Ok(found)
            }
        }
        serde::Deserializer::deserialize_map(&mut serde_json::Deserializer::from_str(&self.0), Field(key)).ok().flatten()
    }

    /// Writes it anew with `change` made.
    pub fn edit(&mut self, change: impl FnOnce(&mut Value)) {
        let mut raw = self.read();
        change(&mut raw);
        *self = raw.into();
    }
}

impl From<Value> for RawManifest {
    fn from(raw: Value) -> RawManifest {
        RawManifest::new(raw.to_string())
    }
}

/// One integration of the catalog.
#[derive(Clone, Debug)]
pub struct Entry {
    /// The catalog's id, as the record names it: `github`, `docker`.
    pub id: String,
    pub manifest: IntegrationManifest,
    /// The manifest as written: what a newer schema adds (an
    /// `extension_pair` sign-in's steps) is read from here.
    pub raw: RawManifest,
    /// A custom plugin's package folder on the machine that keeps it (its
    /// `pill-plugin.json`'s folder, [`crate::custom_plugins::StoredCustomPlugin::entry`]):
    /// where an interpreter's pinned `./script` is, sent with every run of
    /// it ([`IntegrationRunSpec::package_dir`]). None for a built-in.
    pub package_dir: Option<String>,
}

impl Entry {
    /// What a person calls it.
    pub fn name(&self) -> &str {
        &self.manifest.name
    }

    /// The way in a kept profile signs in with: the one it names, else,
    /// for a profile kept from before the manifest's ways in were given,
    /// the manifest's `auth.legacy_provider` (AWS's access keys). None for
    /// no profile, or for an integration with one way in.
    pub fn provider_of<'a>(&'a self, row: Option<&'a IntegrationProfileRow>) -> Option<&'a str> {
        let row = row?;
        row.provider.as_deref().or(self.manifest.auth.legacy_provider.as_deref())
    }

    /// One line of what it does.
    pub fn summary(&self) -> &str {
        self.manifest.summary.as_deref().filter(|s| !s.trim().is_empty()).unwrap_or(&self.manifest.agent_hints.summary_line)
    }

    /// Whether threads on other machines, in sandboxes and in Isolated VMs
    /// may use it through the hub, before its connection's owner says
    /// otherwise: always (`#26009`), whatever its manifest's
    /// `proxy_allowed` or its locality; a manifest cannot block it. The
    /// plugin's own default
    /// ([`pill_plugin::integration::IntegrationRuntime::proxy_allowed`]) is
    /// the same. A call from elsewhere still runs on the machine that keeps
    /// it, held as its runtime says.
    pub fn proxy_allowed(&self) -> bool {
        true
    }

    /// Whether it may be reached through the hub, as its connection's owner
    /// set it (Rulings 36 and 42: `proxy_allowed` on the connection, the
    /// owner's alone), else yes (`#26009`: on by default; only the owner's
    /// `Some(false)` turns it off). A call from elsewhere is still held in
    /// its own folder on the host, with the blocked subcommands and flags
    /// and the path-escape check.
    pub fn proxy_allowed_for(&self, connection: Option<&IntegrationConnectionRow>) -> bool {
        connection.and_then(|c| c.proxy_allowed).unwrap_or(true)
    }

    /// Whether it is a machine's own (Docker, Tailscale, Your Browser).
    pub fn machine_local(&self) -> bool {
        self.manifest.runtime.execution_locality == ExecutionLocality::LocalHostOnly
    }

    /// What each level may run: the manifest's `runtime.tier_subcommands`
    /// (B0.7), each level's allowlist read strictly
    /// ([`pill_proto::integrations_exec::tier_allows`]). A level it leaves
    /// out runs everything not blocked (`read_only`: only a read-only
    /// sign-in).
    pub fn tier_rules(&self) -> IntegrationTierRules {
        let levels = self.manifest.runtime.tier_subcommands.clone().unwrap_or_default();
        IntegrationTierRules { read_only: levels.read_only, standard: levels.standard, admin: levels.admin }
    }

    /// The levels its manifest offers (`runtime.capability_tiers`), in
    /// order, each once; empty: any. Read live, so a connection the record
    /// kept before it kept them is held to them all the same.
    pub fn offered_tiers(&self) -> Vec<CapabilityTier> {
        let tiers: Vec<CapabilityTier> = self
            .manifest
            .runtime
            .capability_tiers
            .iter()
            .map(|tier| match tier {
                pill_plugin::integration::CapabilityTier::ReadOnly => CapabilityTier::ReadOnly,
                pill_plugin::integration::CapabilityTier::Standard => CapabilityTier::Standard,
                pill_plugin::integration::CapabilityTier::Admin => CapabilityTier::Admin,
            })
            .collect();
        offered_tiers_normalize(&tiers)
    }

    /// The flags a caller may never pass (`runtime.blocked_flags`), every
    /// one, a level's own (`tier`) too: the strictest reading, for a run
    /// whose caller's level is not known ([`Entry::blocked_flags_for`]).
    pub fn blocked_flags(&self) -> Vec<BlockedFlagRule> {
        self.blocked_flags_for(None)
    }

    /// The flags a caller at `tier` may never pass: those of every level,
    /// and those of `tier` and the levels above it (`{"flag": "--include",
    /// "tier": "read_only"}` holds for a read-only caller alone). With no
    /// level known, every one. What the hub checks a call against and what
    /// the hosting node checks it again against, so both hold the level's
    /// own rules and nothing goes on the wire a node from before reads
    /// otherwise.
    ///
    /// Beside the manifest's own, the flags pill passes itself
    /// ([`pill_plugin::integration::IntegrationManifest::implicit_blocked_flags`]):
    /// the profile's (`--store`, `--profile`) and every level's pinned
    /// ones, so no caller re-points a run at another profile or turns a
    /// level's switch back off.
    pub fn blocked_flags_for(&self, tier: Option<CapabilityTier>) -> Vec<BlockedFlagRule> {
        self.manifest
            .caller_blocked_flags()
            .iter()
            .filter(|rule| match (tier, rule.tier) {
                (Some(tier), Some(most)) => tier <= proto_tier(most),
                _ => true,
            })
            .map(|rule| BlockedFlagRule { subcommand: rule.subcommand.clone(), flag: rule.flag.clone() })
            .collect()
    }

    /// The manifest's own output redaction, as the node is sent it:
    /// refused, never dropped, when it says nothing or too much.
    pub fn output_redaction(&self) -> Result<Option<pill_proto::integrations_exec::OutputRedactionRule>, String> {
        let Some(redaction) = &self.manifest.runtime.output_redaction else { return Ok(None) };
        let rule = redaction.rule();
        output_redaction_check(&rule).map_err(|why| format!("{}'s manifest: {why}", self.name()))?;
        for pattern in &rule.patterns {
            pill_plugin::integration::redaction_pattern(pattern).map_err(|why| format!("{}'s manifest: {why}", self.name()))?;
        }
        Ok(Some(rule))
    }

    /// The manifest's pairing-link pattern, where it pairs an extension.
    /// One longer than [`LINK_PATTERN_MOST`] is refused, never dropped: a
    /// run whose link could not be scrubbed does not run at all.
    pub fn pair_link_regex(&self) -> Result<Option<String>, String> {
        let auth = self.raw.get("auth");
        let Some(pattern) = auth.as_ref().and_then(pair_section).and_then(|said| said.get("pair_link_regex")).and_then(Value::as_str).map(str::trim).filter(|p| !p.is_empty()) else {
            return Ok(None);
        };
        if pattern.len() > LINK_PATTERN_MOST {
            return Err(format!("{}'s pairing-link pattern is longer than {LINK_PATTERN_MOST} bytes: it is not run until its manifest is fixed", self.name()));
        }
        Ok(Some(pattern.to_owned()))
    }

    /// The store page of its extension for `browser` (`chrome`, `edge`),
    /// as its manifest pins it (`auth.extension_pair.stores[]`): never an
    /// address a client sends (Ruling 39).
    pub fn store_url(&self, browser: &str) -> Option<String> {
        let auth = self.raw.get("auth")?;
        let stores = pair_section(&auth)?.get("stores")?.as_array()?;
        let url = stores.iter().find(|store| store.get("browser").and_then(Value::as_str) == Some(browser))?.get("url")?.as_str()?;
        url.starts_with("https://").then(|| url.to_owned())
    }

    /// When an agent should reach for it or suggest it, as its manifest
    /// says (`agent_hints.recommend_when`).
    pub fn recommend_when(&self) -> Option<&str> {
        self.manifest.agent_hints.recommend_when.as_deref().map(str::trim).filter(|s| !s.is_empty())
    }

    /// Its words, by how much a task word found among them weighs
    /// ([`fit`]): what it is called (a one-word id or name of four letters
    /// or more), what it is tagged (one-word tags, capability tags, aliases
    /// and display name), what it says of itself (summary, about, summary
    /// line, when to recommend it, and each word of a many-word id, name or
    /// tag), and its category and shelf. A parenthetical of how it runs
    /// ("(read-only MCP)", [`without_kind_notes`]) weighs nothing: its words
    /// are only for a catalog query ([`Words::noted`]). A many-word id,
    /// name, tag, alias or display name ("Run Cloud", "fact-check", "Docker
    /// Compose", "10-K")
    /// weighs as a tag only where the task says it whole, so none of its
    /// common words ("cloud", "check", "compose") is a name or a tag alone;
    /// "many" is counted on its words as written, stop words and all. Its
    /// program and any name of three letters or fewer (`tofu`, `pup`, `az`)
    /// name it only beside [`FIT_LEAST`] of other words: said alone, one
    /// weighs what its own tags or text give it (`aws` 3, its tag) and no
    /// [`IDENTITY_BOOST`] ([`Words::identity`]). Only its
    /// `agent_hints.exclude_terms` veto it ([`Words::veto`]): what its note
    /// says it is not for is told to agents, never matched. Each word is a
    /// [`stem`]. Read once per catalog, when first asked for ([`Catalog::words`]), where its
    /// identity is held to what no other integration also claims.
    pub fn words(&self) -> Words {
        let m = &self.manifest;
        let hints = &m.agent_hints;
        let category = serde_json::to_value(m.category).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default().replace('_', " ");
        let shelf = m.subcategory.as_deref().unwrap_or_default().replace('_', " ");
        let mut words = Words::default();
        let mut fragments: Vec<String> = Vec::new();
        // Its id and name, but for the kind of program it is (`mcp`,
        // `server`): one word of four letters or more is a name, and says it
        // outright; a shorter one (`aws`, `opa`) names it only beside other
        // words that fit ([`fit_words`]); a many-word one (`run-cloud`,
        // "Better Stack") is a phrase, its words said.
        for name in [self.id.as_str(), m.name.as_str()] {
            let whole: Vec<String> = raw_words(name).filter(|w| !PROGRAM_WORDS.contains(&w.as_str())).collect();
            match whole.as_slice() {
                [] => continue,
                [one] if one.chars().count() > SHORT_NAME_MOST => {
                    words.named.insert(stem(one));
                    words.written.insert(one.clone());
                }
                [_] => {}
                many => {
                    let phrase: Vec<String> = many.iter().map(|w| stem(w)).collect();
                    if !words.phrases.contains(&phrase) {
                        words.phrases.push(phrase);
                    }
                    fragments.extend(many.iter().cloned());
                }
            }
            words.called.extend(whole.iter().flat_map(|w| [w.clone(), stem(w)]));
            let strong = !matches!(whole.as_slice(), [one] if one.chars().count() <= SHORT_NAME_MOST);
            if !words.identity.iter().any(|known| known.words == whole) {
                words.identity.push(Identity { words: whole, strong });
            }
        }
        // Its program is one word, whole (`gh`, `pscale`: never
        // `slack-mcp-server`'s pieces): a catalog query finds it by it, and a
        // task saying it names it only beside other words that fit.
        if let Some(program) = m.binary_name.as_deref().map(str::to_lowercase).filter(|p| !p.trim().is_empty()) {
            words.called.insert(stem(&program));
            words.called.insert(program.clone());
            let whole: Vec<String> = raw_words(&program).collect();
            if !whole.is_empty() && !words.identity.iter().any(|known| known.words == whole) {
                words.identity.push(Identity { words: whole, strong: false });
            }
        }
        // Tags, aliases and the display name: one word is a tag; many are a
        // phrase, counted only whole, and a tag's words are said.
        let tags = m.tags.iter().chain(hints.capability_tags.iter()).map(|t| (t.as_str(), true));
        let aliases = m.aliases.iter().map(String::as_str).chain(m.display_name.as_deref()).map(|a| (a, false));
        for (text, tag) in tags.chain(aliases) {
            let whole: Vec<String> = raw_words(text).collect();
            match whole.as_slice() {
                [] => {}
                [one] => {
                    if !stop_word(one) {
                        words.tagged.insert(stem(one));
                        words.written.insert(one.clone());
                    }
                }
                many => {
                    let phrase: Vec<String> = many.iter().map(|w| stem(w)).collect();
                    if !words.phrases.contains(&phrase) {
                        words.phrases.push(phrase);
                    }
                    if tag {
                        fragments.extend(many.iter().cloned());
                    }
                }
            }
        }
        words.recommended = stems(hints.recommend_when.as_deref().into_iter().flat_map(fits_when));
        // How it runs ("(read-only MCP)") is no word of what it does, only
        // one a catalog query finds it by.
        let ((summary, summary_notes), (line, line_notes)) = (without_kind_notes(self.summary()), without_kind_notes(&hints.summary_line));
        words.said = stems([summary.as_str(), line.as_str()].into_iter().chain(m.about.as_deref()));
        words.noted = stems([summary_notes.as_str(), line_notes.as_str()].into_iter());
        words.said.extend(words.recommended.iter().cloned());
        words.said.extend(fragments.iter().filter(|w| is_task_word(w)).map(|w| stem(w)));
        words.category = stems([category.as_str(), shelf.as_str()].into_iter());
        words.places = law_places(self, &words.tagged);
        // What it must never be offered for, as its manifest sets it: a
        // word of four letters or more by its stem (`videos`, `animated`),
        // a shorter one (`mov`, `gif`) or one ending in `er` (`trailer`)
        // only as written or with an `s`, a unit (`fps`) only after a
        // number ([`NUMBERED_UNITS`]), and a phrase word by word as written,
        // its last word also in its plural or singular ([`Words::vetoed`]).
        for term in &hints.exclude_terms {
            let whole: Vec<String> = raw_words(term).collect();
            if let [one] = whole.as_slice() {
                if stemmed_veto(one) {
                    words.veto.insert(stem(one));
                }
            }
            if !whole.is_empty() && !words.veto_whole.contains(&whole) {
                words.veto_whole.push(whole);
            }
        }
        words
    }

    /// A hosted MCP server's address for one profile, its region picked
    /// from the manifest's own options
    /// ([`IntegrationManifest::remote_mcp_url`]).
    pub fn remote_mcp_url(&self, provider: Option<&str>, fields: &BTreeMap<String, String>) -> Result<String, String> {
        self.manifest.remote_mcp_url(provider, fields)
    }

    /// Every hosted MCP server one profile reaches behind its one sign-in
    /// ([`IntegrationManifest::remote_mcp_endpoints`]).
    pub fn remote_mcp_endpoints(&self, provider: Option<&str>, fields: &BTreeMap<String, String>) -> Result<Vec<pill_plugin::integration::RemoteMcpEndpoint>, String> {
        self.manifest.remote_mcp_endpoints(provider, fields)
    }

    /// What the record keeps of `row`'s values that this manifest still
    /// declares ([`IntegrationManifest::declared_profile_fields`]): what a
    /// hosted server is called with, never what a member gives now.
    pub fn kept_fields(&self, row: Option<&IntegrationProfileRow>) -> BTreeMap<String, String> {
        row.map(|row| self.manifest.declared_profile_fields(row.provider.as_deref(), &row.fields)).unwrap_or_default()
    }

    /// The OAuth scopes a hosted MCP server's sign-in asks for at `tier`
    /// ([`IntegrationManifest::remote_mcp_oauth_scopes`]).
    pub fn remote_mcp_scopes(&self, provider: Option<&str>, tier: CapabilityTier) -> Result<Vec<String>, String> {
        let tier = match tier {
            CapabilityTier::ReadOnly => pill_plugin::integration::CapabilityTier::ReadOnly,
            CapabilityTier::Standard => pill_plugin::integration::CapabilityTier::Standard,
            CapabilityTier::Admin => pill_plugin::integration::CapabilityTier::Admin,
        };
        self.manifest.remote_mcp_oauth_scopes(provider, tier)
    }
}

/// The words a summary line's parenthetical says of how an integration
/// runs or is held, never what it is for: "(hosted)", "(MCP)", "(read-only
/// MCP)", "(stdio MCP)", "(self-hosted)", "(hosted, public)".
const KIND_NOTE_WORDS: &[&str] = &["hosted", "read", "only", "mcp", "stdio", "self", "public"];

/// A text without its parentheticals of [`KIND_NOTE_WORDS`] alone, and
/// those parentheticals' words: "read" in "(read-only MCP)" is no word of
/// what it does, so a task to "read the bill" never finds a read-only tool
/// by it, while a catalog query for "read-only" still does
/// ([`Words::noted`]). Any other parenthetical stays ("(stdio MCP, WebDAV
/// tools only)", "(remindctl, macOS EventKit)").
fn without_kind_notes(text: &str) -> (String, String) {
    let (mut kept, mut notes) = (String::new(), String::new());
    let mut rest = text;
    while let Some(open) = rest.find('(') {
        let Some(close) = rest[open..].find(')').map(|at| at + open) else { break };
        let inner: Vec<String> = raw_words(&rest[open + 1..close]).collect();
        kept.push_str(&rest[..open]);
        if inner.is_empty() || !inner.iter().all(|w| KIND_NOTE_WORDS.contains(&w.as_str())) {
            kept.push_str(&rest[open..=close]);
        } else {
            notes.push_str(&rest[open + 1..close]);
            notes.push(' ');
        }
        rest = &rest[close + 1..];
    }
    kept.push_str(rest);
    (kept, notes)
}

/// The clauses of a recommend-when note that say what it fits: a clause
/// (split at `. ` and `; `) that starts "Not" or "Never" says what it is
/// *not* for, and names the neighbour to take instead. It is told to agents,
/// never matched, so "Not for video (FFmpeg)" never makes a 3D tool fit a
/// video task; nor does it veto: only `agent_hints.exclude_terms` does
/// ([`Words::veto`]).
pub fn fits_when(note: &str) -> impl Iterator<Item = &str> {
    clauses(note).filter(|clause| !negative(clause))
}

/// The clauses of a recommend-when note that say what it is not for
/// ([`fits_when`]): read by agents only.
pub fn not_for(note: &str) -> impl Iterator<Item = &str> {
    clauses(note).filter(|clause| negative(clause))
}

fn clauses(note: &str) -> impl Iterator<Item = &str> {
    note.split(". ").flat_map(|sentence| sentence.split("; "))
}

fn negative(clause: &str) -> bool {
    let lower = clause.trim_start().to_lowercase();
    lower.starts_with("not ") || lower.starts_with("never ")
}

/// The [`stem`]s of the [`task_words`] of these texts.
fn stems<'a>(texts: impl Iterator<Item = &'a str>) -> std::collections::BTreeSet<String> {
    texts.flat_map(task_words).map(|w| stem(&w)).collect()
}

/// An integration's words, as [`Entry::words`] sorts them: each a [`stem`].
#[derive(Clone, Debug, Default)]
pub struct Words {
    /// A one-word id or name of more than [`SHORT_NAME_MOST`] letters.
    pub named: std::collections::BTreeSet<String>,
    /// Its one-word tags, capability tags, aliases and display name.
    pub tagged: std::collections::BTreeSet<String>,
    /// Its summary, about, summary line and recommend-when note (never a
    /// parenthetical of how it runs, [`without_kind_notes`]), and each word
    /// of a many-word id, name or tag.
    pub said: std::collections::BTreeSet<String>,
    /// The words of its summary line's parentheticals of how it runs
    /// ("(hosted)", "(read-only MCP)"): a catalog query finds it by them
    /// ([`matches_query`]), a task never ([`Words::weight`]).
    pub noted: std::collections::BTreeSet<String>,
    /// What its recommend-when note says it fits (of [`Self::said`]).
    pub recommended: std::collections::BTreeSet<String>,
    /// Its category and shelf: [`CATEGORY_WEIGHT`], never past a veto.
    pub category: std::collections::BTreeSet<String>,
    /// Its many-word ids, names, tags, aliases and display name, each as the
    /// stems of its words as written ([`raw_words`]), counted only whole.
    pub phrases: Vec<Vec<String>>,
    /// Its one-word names, tags, aliases and display name as written, not
    /// stemmed: [`rank`] breaks a tie by them ("todo" as written beats
    /// "printer" as a form of `printing`).
    pub written: std::collections::BTreeSet<String>,
    /// Every word of its id, name and program, as written and as a stem: a
    /// catalog query finds it by any ([`matches_query`]).
    pub called: std::collections::BTreeSet<String>,
    /// The stems of its one-word `exclude_terms` matched by stem
    /// ([`stemmed_veto`]): a task with a word of that stem never offers it,
    /// unless the task names it by its id or name ([`Identity::strong`]).
    pub veto: std::collections::BTreeSet<String>,
    /// Each of its `exclude_terms` as its words as written: a task saying
    /// one whole, its last word also in its plural or singular ("frame
    /// rates", "YouTube Shorts", "motion graphic"), never offers it; a
    /// one-word term not matched by stem with an `s` (`gifs`, `trailers`),
    /// a unit ([`NUMBERED_UNITS`]) only after a number ("24fps", "60 fps").
    pub veto_whole: Vec<Vec<String>>,
    /// Its id, name and program, each as its lower-case words in order
    /// ([`raw_words`]): a task that says one names it.
    pub identity: Vec<Identity>,
    /// The places it reads the law of, where it is tagged `law` or
    /// `legal` ([`law_places`]). Such a law is never offered ([`fit_words`])
    /// for a task that names places, none of them its; nor where the only
    /// words of it the task has are places; nor, where the task names none
    /// of its places, where its other words the task has are only those any
    /// law says ([`GENERIC_LAW`]: "employment law article 5").
    pub places: std::collections::BTreeSet<&'static str>,
}

/// How a task can name an integration ([`Words::identity`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Identity {
    /// Its lower-case words in order ([`raw_words`]).
    pub words: Vec<String>,
    /// Its id or name of more than one word or more than
    /// [`SHORT_NAME_MOST`] letters ("blender", "baku", "better stack"):
    /// said, it names the integration outright, adding [`IDENTITY_BOOST`]
    /// and past any veto. Else (its program, `ba`, `tofu`, or a short name,
    /// `aws`, `opa`) it adds the boost only where the integration already
    /// weighs [`FIT_LEAST`] without the stems of its weak identities the
    /// task says, and never past a veto.
    pub strong: bool,
}

impl Words {
    /// What a task word weighs here: [`NAME_WEIGHT`] where the entry is
    /// called it, [`TAG_WEIGHT`] where it is tagged it, [`TEXT_WEIGHT`]
    /// where it only says it, [`CATEGORY_WEIGHT`] where its category or
    /// shelf does; 0 where it is not found. A many-word alias weighs only
    /// whole ([`fit_words`]).
    pub fn weight(&self, stemmed: &str) -> usize {
        if self.named.contains(stemmed) {
            NAME_WEIGHT
        } else if self.tagged.contains(stemmed) {
            TAG_WEIGHT
        } else if self.said.contains(stemmed) {
            TEXT_WEIGHT
        } else if self.category.contains(stemmed) {
            CATEGORY_WEIGHT
        } else {
            0
        }
    }

    /// Whether a catalog query's word is any of its words, a phrase's, its
    /// program's and how it runs ([`Self::noted`]) included.
    fn has(&self, stemmed: &str) -> bool {
        self.weight(stemmed) > 0 || self.called.contains(stemmed) || self.noted.contains(stemmed) || self.phrases.iter().flatten().any(|w| w == stemmed)
    }

    /// Whether a task says what it must never be offered for. A phrase
    /// is matched word by word as written, its last word (where English
    /// inflects a phrase) also in its plural or singular ([`same_number`]),
    /// never by its stems: "frame rates" and "YouTube Shorts" veto,
    /// "walking through" a door is no "walk-through", nor a character who
    /// "walks through" one. A one-word term matched by stem is matched here
    /// only as written: its other forms are its stem's ([`Words::veto`]).
    fn vetoed(&self, asked: &Asked) -> bool {
        let whole = self.veto_whole.iter().any(|term| match term.as_slice() {
            [unit] if NUMBERED_UNITS.contains(&unit.as_str()) => numbered(&asked.raw, unit),
            [one] if !stemmed_veto(one) => asked.raw.iter().any(|w| w == one || w.strip_suffix('s') == Some(one.as_str())),
            [first @ .., last] if !first.is_empty() => {
                asked.raw.windows(term.len()).any(|run| run.split_last().is_some_and(|(said_last, said)| said == first && same_number(said_last, last)))
            }
            _ => says(&asked.raw, term),
        });
        whole || asked.raw.iter().zip(&asked.raw_stems).any(|(w, stemmed)| w.chars().count() >= STEMMED_VETO_LEAST && self.veto.contains(stemmed))
    }
}

/// The catalog's id of a manifest: its id after `dev.pill.`, else the
/// folder it came from.
pub fn catalog_id(manifest_id: &str, folder: &str) -> String {
    manifest_id.strip_prefix("dev.pill.").filter(|id| pill_proto::integration_id_check(id).is_ok()).map(str::to_owned).unwrap_or_else(|| folder.to_owned())
}

/// The built-in integrations held back until their sign-in is ready (or, as
/// Microsoft Sentinel, until their server starts in the OS's sandbox), by
/// catalog id, sorted: left out of what a member or an agent is offered
/// ([`client_catalog`], `integration_catalog`, `integration_suggest`, a
/// View's integrations to connect) and refused a new connection
/// ([`check_member_command`]). Their manifests stay in the catalog, so one
/// connected before still runs, and `integration_catalog` lists it while
/// its connection is on. To offer one again, take its line out here
/// and in the client's `HIDDEN_CATALOG_IDS`
/// (`client/app/src/settings/integrations/catalog.ts`), held 1:1 by
/// `the_hidden_built_ins_are_the_clients`.
pub const HIDDEN_BUILT_IN_INTEGRATIONS: &[&str] = &[
    "microsoft-sentinel",
    "quickbooks",
    "vdirsyncer",
];

/// The variable that offers built-ins held back on this hub alone, by
/// catalog id, comma separated: for a review or test hub kept apart. The app
/// still draws none of them.
pub const REVIEW_INTEGRATIONS_ENV: &str = "PILL_HUB_REVIEW_INTEGRATIONS";

/// Whether `id` names one of [`HIDDEN_BUILT_IN_INTEGRATIONS`], by its
/// catalog id or its manifest's (`dev.pill.<id>`), in any case, and this hub
/// was not told to offer it ([`REVIEW_INTEGRATIONS_ENV`], read once).
pub fn is_hidden_built_in(id: &str) -> bool {
    static REVIEWED: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    held_back(id, REVIEWED.get_or_init(|| std::env::var(REVIEW_INTEGRATIONS_ENV).unwrap_or_default()))
}

/// [`is_hidden_built_in`], with the ones `reviewed` names offered.
fn held_back(id: &str, reviewed: &str) -> bool {
    let id = id.trim().to_ascii_lowercase();
    let id = id.strip_prefix("dev.pill.").unwrap_or(&id);
    HIDDEN_BUILT_IN_INTEGRATIONS.contains(&id) && !reviewed.split(',').any(|said| said.trim().eq_ignore_ascii_case(id))
}

/// The product feature a hub offers [`STAGED_BUILT_IN_INTEGRATIONS`] by
/// (`pill_proto::features`, [`WayIn::offers_feature`]).
pub const DEV_CLIS_SIGN_IN: &str = "integration_dev_clis_native_login";

/// The built-ins offered only where the hub says [`DEV_CLIS_SIGN_IN`], by
/// catalog id, sorted: anywhere else held back as the
/// [`HIDDEN_BUILT_IN_INTEGRATIONS`] are, one connected before still running.
/// The app holds back the same ones on a hub that does not say it
/// (`STAGED_CATALOG_IDS`, held 1:1 by `the_hidden_built_ins_are_the_clients`).
pub const STAGED_BUILT_IN_INTEGRATIONS: &[&str] = &[
    "flyctl",
    "heroku",
    "netlify",
    "planetscale",
    "railway",
];

/// Whether `id` names a built-in this hub offers no one: a hidden one
/// ([`is_hidden_built_in`]), or a staged one
/// ([`STAGED_BUILT_IN_INTEGRATIONS`]) where the hub does not offer it
/// (`dev_clis`: it says [`DEV_CLIS_SIGN_IN`]). By either of its ids, in any
/// case.
pub fn is_withheld_built_in(id: &str, dev_clis: bool) -> bool {
    let said = id.trim().to_ascii_lowercase();
    let staged = STAGED_BUILT_IN_INTEGRATIONS.contains(&said.strip_prefix("dev.pill.").unwrap_or(&said));
    (staged && !dev_clis) || is_hidden_built_in(id)
}

/// A catalog as a hub's agents are told of it: what is in it, and which of
/// that the hub offers no one. A catalog alone says nothing of its hub, so
/// the staged built-ins are withheld: only [`AgentsCatalog`] offers them, on
/// a hub that says [`DEV_CLIS_SIGN_IN`].
pub trait ToldOf {
    fn catalog(&self) -> &Catalog;
    /// [`is_withheld_built_in`], on this hub.
    fn withholds(&self, id: &str) -> bool {
        is_withheld_built_in(id, false)
    }
}

impl ToldOf for Catalog {
    fn catalog(&self) -> &Catalog {
        self
    }
}

/// The catalog one hub's agents see (`custom_plugins::CustomPlugins::for_agents`),
/// with whether that hub offers the staged built-ins (`dev_clis`: it says
/// [`DEV_CLIS_SIGN_IN`]).
#[derive(Clone)]
pub struct AgentsCatalog {
    pub known: crate::custom_plugins::Known,
    pub dev_clis: bool,
}

impl ToldOf for AgentsCatalog {
    fn catalog(&self) -> &Catalog {
        &self.known
    }
    fn withholds(&self, id: &str) -> bool {
        is_withheld_built_in(id, self.dev_clis)
    }
}

/// What an agent is told of an integration with no connection: to suggest
/// it to the owner, but for one held back ([`is_withheld_built_in`], `dev_clis` as
/// there), which `integration_suggest` never offers and nobody can connect
/// now.
fn not_connected(id: &str, dev_clis: bool) -> String {
    if is_withheld_built_in(id, dev_clis) {
        format!("{id} is not connected, and cannot be now: it is temporarily disabled while its sign-in flow is being upgraded. Do the task another way")
    } else {
        format!("{id} is not connected: suggest it to the owner (`integration_suggest`)")
    }
}

/// The integrations a hub knows, by their catalog id.
#[derive(Clone, Debug, Default)]
pub struct Catalog {
    entries: BTreeMap<String, Entry>,
    /// Each entry's words, read once, when first asked for
    /// ([`Catalog::all_words`]): only a search or a suggestion does.
    words: OnceLock<BTreeMap<String, Words>>,
    /// The folders left out, with why.
    skipped: Vec<(String, String)>,
}

impl Catalog {
    /// The built-in integrations in `<plugins>/integrations/*/pill-plugin.json`:
    /// one that does not read or pass its checks is left out, and said.
    pub fn load(plugins: &Path) -> Catalog {
        let Ok(folders) = std::fs::read_dir(plugins.join(FOLDER)) else { return Catalog::read(BTreeMap::new(), Vec::new()) };
        let mut found: Vec<(String, String)> = folders
            .flatten()
            .filter_map(|folder| {
                let path = folder.path();
                let name = path.file_name()?.to_string_lossy().into_owned();
                let text = std::fs::read_to_string(path.join(pill_plugin::manifest::FILE)).ok()?;
                Some((name, text))
            })
            .collect();
        found.sort();
        Catalog::parse(found.into_iter().map(|(name, text)| (name, text.into())))
    }

    /// The built-in integrations this hub was built with
    /// (`plugins/integrations` at its commit, carried in the program by
    /// `build.rs`), read as [`Catalog::load`] reads them from a folder.
    pub fn load_embedded() -> Catalog {
        Catalog::parse(embedded::EMBEDDED_INTEGRATIONS.iter().map(|(name, text)| ((*name).to_owned(), (*text).into())))
    }

    /// A catalog of these `(folder, pill-plugin.json)` manifests, in folder
    /// order: one that does not read or pass its checks is left out, and said.
    fn parse(found: impl IntoIterator<Item = (String, std::borrow::Cow<'static, str>)>) -> Catalog {
        let (mut entries, mut skipped) = (BTreeMap::new(), Vec::new());
        for (name, text) in found {
            let manifest = match IntegrationManifest::from_json(&text) {
                Ok(manifest) => manifest,
                Err(why) => {
                    eprintln!("pill-hub: built-in integration {name}'s manifest does not read, left out: {why}");
                    skipped.push((name, why));
                    continue;
                }
            };
            // The manifest's own checks; its package (an icon not drawn yet)
            // is the catalog's, not a run's.
            if let Err(why) = manifest.check(None, true) {
                eprintln!("pill-hub: built-in integration {name}'s manifest does not pass its checks, left out: {}", why.join("; "));
                skipped.push((name, why.join("; ")));
                continue;
            }
            let id = catalog_id(&manifest.id, &name);
            entries.insert(id.clone(), Entry { id, manifest, raw: RawManifest::new(text), package_dir: None });
        }
        Catalog::read(entries, skipped)
    }

    /// This catalog with `more` beside its own entries (the owner's
    /// plugins, `crate::custom_plugins`): one whose id is here already is
    /// left out, so a built-in is never shadowed.
    pub fn joined(&self, more: impl IntoIterator<Item = Entry>) -> Catalog {
        let mut entries = self.entries.clone();
        for entry in more {
            entries.entry(entry.id.clone()).or_insert(entry);
        }
        Catalog::read(entries, self.skipped.clone())
    }

    /// A catalog of these entries (tests).
    pub fn of(entries: impl IntoIterator<Item = Entry>) -> Catalog {
        Catalog::read(entries.into_iter().map(|e| (e.id.clone(), e)).collect(), Vec::new())
    }

    /// A catalog of these entries, their words not read yet.
    fn read(entries: BTreeMap<String, Entry>, skipped: Vec<(String, String)>) -> Catalog {
        Catalog { entries, words: OnceLock::new(), skipped }
    }

    /// Every entry's words, by its id, each read once: a one-word
    /// identity (its id, name or program) another entry also names or tags
    /// ("emails" beside Resend's `email`, "datasets" beside Hugging Face's)
    /// names nothing.
    fn all_words(&self) -> &BTreeMap<String, Words> {
        self.words.get_or_init(|| Catalog::words_of(&self.entries))
    }

    fn words_of(entries: &BTreeMap<String, Entry>) -> BTreeMap<String, Words> {
        let mut words: BTreeMap<String, Words> = entries.iter().map(|(id, e)| (id.clone(), e.words())).collect();
        let shared: BTreeMap<String, Vec<Vec<String>>> = words
            .iter()
            .map(|(id, own)| {
                let elsewhere = |w: &str| words.iter().any(|(other, theirs)| other != id && (theirs.named.contains(w) || theirs.tagged.contains(w)));
                (id.clone(), own.identity.iter().filter(|known| matches!(known.words.as_slice(), [one] if elsewhere(&stem(one)))).map(|known| known.words.clone()).collect())
            })
            .collect();
        for (id, gone) in shared {
            if let Some(own) = words.get_mut(&id) {
                own.identity.retain(|known| !gone.contains(&known.words));
            }
        }
        words
    }

    /// An entry's words ([`Entry::words`]), read once with every other's.
    pub fn words(&self, id: &str) -> Option<&Words> {
        self.all_words().get(id.trim())
    }

    /// The folders left out, with why.
    pub fn skipped(&self) -> &[(String, String)] {
        &self.skipped
    }

    pub fn get(&self, id: &str) -> Option<&Entry> {
        self.entries.get(id.trim())
    }

    pub fn iter(&self) -> impl Iterator<Item = &Entry> {
        self.entries.values()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// The built-in integrations the hub's program carries (`build.rs`).
mod embedded {
    include!(concat!(env!("OUT_DIR"), "/embedded_integrations.rs"));
}

/// Where the built-in integrations are read from: the folder `given`
/// (`PILL_HUB_PLUGINS`, trimmed, not empty) when it holds `integrations/`
/// (tests and custom deployments, an empty one too); else none, and the hub
/// reads the ones it was built with ([`Catalog::load_embedded`]). Never the
/// plugins beside the program: a hub updated in place keeps no `plugins/`, a
/// desktop hub's holds only the channels, and one left from an older release
/// would hold that release's manifests, with its older policies.
fn plugins_dir(given: Option<std::ffi::OsString>) -> Option<PathBuf> {
    given.and_then(|f| f.into_string().ok()).map(|f| f.trim().to_owned()).filter(|f| !f.is_empty()).map(PathBuf::from).filter(|dir| dir.join(FOLDER).is_dir())
}

/// The hub's catalog, read once.
pub fn catalog() -> &'static Catalog {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    CATALOG.get_or_init(|| match plugins_dir(std::env::var_os("PILL_HUB_PLUGINS")) {
        Some(dir) => Catalog::load(&dir),
        None => Catalog::load_embedded(),
    })
}

// ------------------------------------------------------------------ planning

/// A level, as the manifest says it.
fn plugin_tier(tier: CapabilityTier) -> pill_plugin::integration::CapabilityTier {
    match tier {
        CapabilityTier::ReadOnly => pill_plugin::integration::CapabilityTier::ReadOnly,
        CapabilityTier::Standard => pill_plugin::integration::CapabilityTier::Standard,
        CapabilityTier::Admin => pill_plugin::integration::CapabilityTier::Admin,
    }
}

/// A manifest's level, as the record says it.
fn proto_tier(tier: pill_plugin::integration::CapabilityTier) -> CapabilityTier {
    match tier {
        pill_plugin::integration::CapabilityTier::ReadOnly => CapabilityTier::ReadOnly,
        pill_plugin::integration::CapabilityTier::Standard => CapabilityTier::Standard,
        pill_plugin::integration::CapabilityTier::Admin => CapabilityTier::Admin,
    }
}

/// The level a call runs at: its grant held down to a level the
/// integration offers, never lifted; none when the grant is below every
/// one (the call is then refused by [`tier_allows_offered`]).
pub fn effective_tier(entry: &Entry, granted: CapabilityTier) -> Option<CapabilityTier> {
    clamp_to_offered(&entry.offered_tiers(), granted)
}

/// The grant a call runs under: held down to the manifest's
/// `runtime.proxy_max_tier` when it comes from another machine or a
/// sandbox (`proxied`), never lifted; as given on the hosting machine.
pub fn proxy_granted(entry: &Entry, granted: CapabilityTier, proxied: bool) -> CapabilityTier {
    match entry.manifest.runtime.proxy_max_tier.map(proto_tier) {
        Some(most) if proxied => granted.min(most),
        _ => granted,
    }
}

/// A refusal of a call [`proxy_granted`] held down, saying why its level
/// is lower than its grant.
fn proxy_clamp_said(entry: &Entry, given: CapabilityTier, granted: CapabilityTier, why: String) -> String {
    if granted >= given {
        return why;
    }
    format!(
        "{why}. Called from another machine or a sandbox, {} runs at most {} whatever the grant (`runtime.proxy_max_tier`): run it from a thread on the machine that keeps it for more",
        entry.name(),
        granted.as_str().replace('_', "-")
    )
}

/// A flag and its value, as one word when the flag ends in `=`.
fn flag(words: &mut Vec<String>, flag: &str, value: &str) {
    if flag.ends_with('=') {
        words.push(format!("{flag}{value}"));
    } else {
        words.push(flag.to_owned());
        words.push(value.to_owned());
    }
}

/// What the hosting node runs for `argv` on `profile`, worked out from the
/// manifest: or why it may not run at all. The blocked subcommands are
/// checked here with the plugin runner's own matcher, on the vector as it
/// will run, and again on the node. Its caller's level unknown, every
/// blocked flag holds, a level's own too ([`plan_run_for_tier`]).
pub fn plan_run(entry: &Entry, profile: &str, argv: &[String]) -> Result<IntegrationRunSpec, String> {
    plan_program(entry, profile, argv, false, None)
}

/// [`plan_run`] for a caller whose call runs at `tier` ([`effective_tier`]):
/// held to the blocked flags that hold there, here and on the node (Stripe
/// Link's `spend-request retrieve --include` at read-only alone).
pub fn plan_run_for_tier(entry: &Entry, profile: &str, tier: CapabilityTier, argv: &[String]) -> Result<IntegrationRunSpec, String> {
    plan_program(entry, profile, argv, false, Some(tier))
}

/// A proxied run's caller's words, held to its own folder before the hub
/// sends it ([`proxied_escaping_word_with`]: `fileb:///etc/hosts`,
/// `--in=$HOME/x`, `../secret`, `${UNSET:-/etc/passwd}`, and, where the
/// manifest says so, a bare `$HOME` or a coder path such as
/// `text:/etc/passwd`; the value of one of its `non_path_flags`, `gh`'s
/// `--jq` filter, and a positional word of one of its
/// `non_path_positionals`, `gh search code /tx/info`, read with fewer
/// heuristics); the node refuses them again. A run on the caller's own machine is its own to name paths on.
/// Held as on a macOS or Linux host ([`proxied_path_check_for_os`] with no
/// OS said): where the hosting machine is known, say its OS.
pub(crate) fn proxied_path_check(run: &IntegrationRunSpec) -> Result<(), String> {
    proxied_path_check_for_os(run, None)
}

/// [`proxied_path_check`] on the machine whose own words for its system
/// are `host_os` (`pill_proto::Node::os`: `Windows 11`, `macOS 27`): on a
/// Windows host a drive-relative `C:x` (`--a=b:c`) and a bare or chained
/// `%NAME%` (`%USERPROFILE%`) name a host path too (`#51068` N2), as the
/// node there says again; on any other, or one not known, they pass
/// (`X:100-200`, `%foo%`).
pub(crate) fn proxied_path_check_for_os(run: &IntegrationRunSpec, host_os: Option<&str>) -> Result<(), String> {
    if !run.proxied {
        return Ok(());
    }
    let windows_host = host_os.and_then(pill_proto::integrations_exec::os_kind_of) == Some("windows");
    let opts = EscapeOptions::of_run_on(run, windows_host);
    match proxied_escaping_word_with(&run.argv, opts, &run.non_path_flags, &run.non_path_positionals) {
        // A build is read where it is by AppDrop's own tools, never named
        // to a run held in its own folder.
        Some(word) if run.integration_id == appdrop::INTEGRATION => Err(format!("{} AppDrop builds are published with `{}` (it reads the build where this thread runs, cloud sandboxes too, and keeps the link's key), and crash reports read with `{}`", escape_reason(word), appdrop::PUBLISH_TOOL, appdrop::CRASHES_TOOL)),
        Some(word) => Err(escape_reason(word)),
        // Where the program expands its arguments, a word naming a
        // variable the run sets empty (`#44663`: `.$FOO_PAGER./etc/passwd`
        // is `../etc/passwd` once expanded), as far as the plan says; the
        // node reads its run's own environment again, kept secrets too.
        None if run.block_bare_env_vars => match proxied_empty_env_ref(&run.argv, spec_empty_env_vars(run)) {
            Some((var, _)) => Err(empty_env_ref_reason(var)),
            None => Ok(()),
        },
        None => Ok(()),
    }
}

/// What a proxied `github` call that ran into the host's `git` block is
/// told, beside its own output (`itm_01MAAXY6A78JFG9HK51WGEKPFJ`).
pub(crate) const GITHUB_GIT_BLOCKED_HINT: &str = "`git` is blocked on proxied/sandbox calls by design. Open pull requests with `gh api -X POST repos/OWNER/REPO/pulls --input -`; pass `--repo OWNER/REPO` for repo-scoped commands; use Pill's hub git tools (`git_fetch`, `branch_publish`, `branch_push`) or workspace `git` for git operations.";

/// A proxied `github` call whose `gh` subcommand always spawns `git`
/// (`pr create`, even with `--repo`, `--base`, `--head` and a body;
/// `pr checkout`; `repo clone`): refused on the hub, before a machine is
/// asked, with the way that works from elsewhere. `git` itself stays
/// blocked on the host (`EXEC_HELPERS_REFUSED`). Read with no false
/// positive: any flag it does not know before the subcommand, a help
/// request, or words after `--` alone leave the call to run.
pub(crate) fn proxied_github_git_check(run: &IntegrationRunSpec) -> Result<(), String> {
    if !run.proxied || run.integration_id != "github" {
        return Ok(());
    }
    let words: Vec<&str> = run.argv.iter().map(String::as_str).take_while(|word| *word != "--").collect();
    // Help is printed, never run: no `git` spawned.
    if words.iter().any(|word| matches!(*word, "-h" | "--help")) {
        return Ok(());
    }
    let mut rest = words.into_iter();
    let Some(cmd) = rest.next() else { return Ok(()) };
    if cmd.starts_with('-') {
        return Ok(());
    }
    let sub = loop {
        let Some(word) = rest.next() else { return Ok(()) };
        match word {
            "-R" | "--repo" => {
                if rest.next().is_none() {
                    return Ok(());
                }
            }
            _ if word.starts_with("-R=") || word.starts_with("--repo=") => {}
            _ if word.starts_with('-') => return Ok(()),
            _ => break word,
        }
    };
    let (cmd, sub) = (cmd.to_ascii_lowercase(), sub.to_ascii_lowercase());
    match (cmd.as_str(), sub.as_str()) {
        // `new` is `gh pr create`'s own alias.
        ("pr", "create" | "new") => Err("`gh pr create` spawns `git`, which is blocked on proxied/sandbox calls by design. Open pull requests with `gh api -X POST repos/OWNER/REPO/pulls --input -` (JSON body with `title`, `head`, `base`, `body`).".into()),
        ("pr", "checkout") | ("repo", "clone") => Err(format!("`gh {cmd} {sub}` spawns `git`, which is blocked on proxied/sandbox calls by design. Use Pill's hub git tools (`git_fetch`, `branch_publish`, `branch_push`) or `git` in your workspace instead.")),
        _ => Ok(()),
    }
}

/// A `gh` run's error output saying its `git` was refused by the host's
/// sandbox: macOS Seatbelt's `operation not permitted`, Linux Landlock's
/// `permission denied`.
pub(crate) fn github_git_blocked_stderr(stderr: &str) -> bool {
    let lower = stderr.to_ascii_lowercase();
    lower.contains("git") && (lower.contains("operation not permitted") || lower.contains("permission denied"))
}

/// [`plan_run`], or, for `setup` (the host's own steps: a profile's check,
/// an owner's sign-in), a `stdio_mcp` server's program too: the hosting
/// machine starts it for its handshake and test tool ([`plan_probe`]),
/// never for an agent's call.
fn plan_program(entry: &Entry, profile: &str, argv: &[String], setup: bool, tier: Option<CapabilityTier>) -> Result<IntegrationRunSpec, String> {
    let manifest = &entry.manifest;
    match manifest.runtime.mode {
        RuntimeMode::Cli => {}
        RuntimeMode::StdioMcp if setup => {}
        RuntimeMode::StdioMcp | RuntimeMode::RemoteMcp => return Err(format!("{} is an MCP server, not a program run once per call: use it through its MCP tools", entry.name())),
    }
    let program = manifest.runtime.command().trim().to_owned();
    program_check(&program).map_err(|_| format!("{} runs a program from its package, which is not run for other machines yet", entry.name()))?;
    // A shell or launcher never runs; an interpreter only with its script
    // or module pinned (`node ./server.js`, `python3 -m tool`), as the
    // manifest's check holds it and the node checks it again.
    if is_shell(&program) || (is_interpreter(&program) && !pins_script(&program, &manifest.runtime.args)) {
        return Err(format!("{} runs {program}, which runs other programs or code: it is never run as an integration", entry.name()));
    }
    check_argv(argv)?;
    pill_proto::integrations_exec::profile_key_check(profile)?;

    let spec = manifest.profile_spec();
    let mut prefix_args = Vec::new();
    let mut profile_env = BTreeMap::new();
    let missing = |what: &str| format!("{}'s manifest names no {what}", entry.name());
    match spec.isolation {
        ProfileIsolationStrategy::XdgEnv => {}
        ProfileIsolationStrategy::ConfigDirFlag => flag(&mut prefix_args, spec.config_dir_flag.as_deref().ok_or_else(|| missing("config_dir_flag"))?, PROFILE_DIR),
        ProfileIsolationStrategy::ProfileFlag => flag(&mut prefix_args, spec.profile_flag.as_deref().ok_or_else(|| missing("profile_flag"))?, profile),
        ProfileIsolationStrategy::KeychainNamespace => {
            profile_env.insert(spec.profile_env_var.clone().ok_or_else(|| missing("profile_env_var"))?, format!("pill.{}.{profile}", manifest.id));
        }
        ProfileIsolationStrategy::OauthTokenSet => {
            profile_env.insert(spec.profile_env_var.clone().ok_or_else(|| missing("profile_env_var"))?, format!("{PROFILE_DIR}/tokens"));
        }
    }
    // A config variable the node already points into the profile (Baku's
    // `BAKU_RUNTIME_DIR`) is left to the node's isolation. One folder per
    // machine (`config_dir_scope: per_machine`, B0.7 P2-2: one `bsk`
    // service on its fixed port for every browser profile) is the
    // integration's shared folder on the host, never one profile's.
    let config_dir = if spec.config_dir_scope == ConfigDirScope::PerMachine { SHARED_DIR } else { PROFILE_DIR };
    if spec.isolation == ProfileIsolationStrategy::ConfigDirFlag && spec.config_dir_scope == ConfigDirScope::PerMachine {
        for word in &mut prefix_args {
            *word = word.replace(PROFILE_DIR, SHARED_DIR);
        }
    }
    if let Some(name) = spec.config_dir_env.as_ref().filter(|name| !isolated(name)) {
        profile_env.insert(name.clone(), config_dir.to_owned());
    }
    // A manifest whose variables the node would refuse fails here, when the
    // run is planned.
    let secret_envs: Vec<String> = manifest.secret_envs().into_iter().collect();
    for name in profile_env.keys().chain(&secret_envs) {
        if !env_name_ok(name) || env_reserved(name) {
            return Err(format!("{}'s manifest names {name} for a profile or a secret, which no integration may set", entry.name()));
        }
    }
    // An interpreter's pinned words (`./script`, `-m module`) run first,
    // ahead of the profile's flag, and are never read as a subcommand (the
    // plugin runner's and the node's rule).
    let (fixed, after) = pinned_split(&program, &prefix_args, &manifest.runtime.args);
    let pinned = manifest.runtime.args.len() - after.len();
    if let Some(prefix) = pill_plugin::runner::blocked_prefix_in(&manifest.runtime.blocked_subcommands, &fixed, after, argv) {
        return Err(blocked_subcommand_reason(prefix, entry.name(), starts_with_flag(argv)));
    }
    let blocked_flags = entry.blocked_flags_for(tier);
    if let Some(rule) = blocked_flag(&blocked_flags, &fixed, after, argv) {
        return Err(blocked_flag_reason(rule, entry.name()));
    }
    // A blocked flag by another spelling (`runtime.normalize_blocked_flags`:
    // `--allowNet` for `--allow-net`, `--L` for `-L`), the plugin runner's
    // and the node's one rule, on every run, proxied or not.
    let normalize = manifest.runtime.normalize_blocked_flags();
    if normalize {
        if let Some(rule) = normalized_blocked_flag(&blocked_flags, &fixed, after, argv) {
            return Err(blocked_flag_reason(rule, entry.name()));
        }
    }
    // A run's secret config file is pill's to name: no call points the tool
    // at another, whatever the manifest's blocked flags say.
    if let Some(config) = spec.secret_config_file.as_ref() {
        let flag_only = SecretConfigFileSpec { flag: config.flag.clone(), ..SecretConfigFileSpec::default() };
        if let Some(rule) = secret_config_flag_override(&flag_only, &prefix_args, &manifest.runtime.args, argv) {
            return Err(blocked_flag_reason(&rule, entry.name()));
        }
        if normalize {
            if let Some(rule) = secret_config_flag_override_normalized(&flag_only, &prefix_args, &manifest.runtime.args, argv) {
                return Err(blocked_flag_reason(&rule, entry.name()));
            }
        }
    }
    if let Some((prefix, _)) = blocked_arg_prefix(&manifest.runtime.blocked_arg_prefixes, argv) {
        return Err(blocked_arg_prefix_reason(prefix, entry.name()));
    }
    if let Some((sub, _)) = blocked_arg_substring(&manifest.runtime.blocked_arg_substrings, argv) {
        return Err(blocked_arg_substring_reason(sub, entry.name()));
    }
    // A flag value ending in a blocked suffix (`runtime.blocked_flag_value_suffixes`:
    // Pandoc's `-t ./wlua`), the plugin runner's and the node's one rule.
    let value_suffixes: Vec<_> = manifest.runtime.blocked_flag_value_suffixes.iter().map(pill_plugin::integration::BlockedFlagValueSuffix::rule).collect();
    if let Some(hit) = blocked_flag_value_suffix(&value_suffixes, argv) {
        return Err(blocked_flag_value_suffix_reason(hit.rule, hit.attached_short, entry.name()));
    }
    if manifest.runtime.block_dotted_flags() && dotted_flag(argv).is_some() {
        return Err(dotted_flag_reason(entry.name()));
    }
    // The opt-outs: the baseline is forced on the node anyway, and a
    // switch of it said the tool's own equal way (`DISABLE_TELEMETRY=true`)
    // goes on as said.
    let mut env_defaults = BTreeMap::new();
    for (name, value) in &manifest.runtime.env_overrides {
        if TELEMETRY_BASELINE.iter().any(|(forced, _)| forced == name) {
            if baseline_equivalent(value) && value != "1" {
                env_defaults.insert(name.clone(), value.clone());
            }
            continue;
        }
        if env_reserved(name) {
            return Err(format!("{}'s manifest sets {name}, which no integration may", entry.name()));
        }
        env_defaults.insert(name.clone(), value.clone());
    }
    // The caller's level's own switches (`runtime.tier_runtime`: wacli's
    // `WACLI_READONLY`, zizmor's `ZIZMOR_OFFLINE`), on an agent's
    // run alone, at its level or, unknown, the lowest offered: never on the
    // host's own setup steps, which are no level's.
    let pins = if setup { TierPins::default() } else { manifest.runtime.tier_pins(tier.map(plugin_tier)) };
    let mut run = IntegrationRunSpec {
        integration_id: entry.id.clone(),
        profile: profile.to_owned(),
        program,
        fixed_args: manifest.runtime.args.clone(),
        prefix_args,
        argv: argv.to_vec(),
        env_defaults,
        profile_env,
        required_secret_envs: required_secret_envs_for(manifest, None, &secret_envs),
        secret_envs,
        proxied: false,
        blocked_subcommands: manifest.runtime.blocked_subcommands.clone(),
        blocked_flags,
        blocked_arg_prefixes: manifest.runtime.blocked_arg_prefixes.clone(),
        blocked_arg_substrings: manifest.runtime.blocked_arg_substrings.clone(),
        blocked_flag_value_suffixes: value_suffixes,
        block_dotted_flags: manifest.runtime.block_dotted_flags(),
        normalize_blocked_flags: manifest.runtime.normalize_blocked_flags(),
        block_bare_env_vars: manifest.runtime.block_bare_env_vars(),
        block_coder_paths: manifest.runtime.block_coder_paths(),
        non_path_flags: manifest.runtime.non_path_flags.iter().map(pill_plugin::integration::NonPathFlag::rule).collect(),
        non_path_positionals: manifest.runtime.non_path_positionals.iter().map(pill_plugin::integration::NonPathPositional::rule).collect(),
        pair_link_regex: entry.pair_link_regex()?,
        allowed_hosts: manifest_hosts(manifest),
        allowed_cidrs: manifest_cidrs(manifest),
        exec_helpers: exec_helpers(entry)?,
        // The manifest's own; its profile's, once it is known
        // ([`plan_profile`]).
        egress_ports: manifest.egress_ports(None, &BTreeMap::new()),
        // Every run of it is scrubbed as its manifest says, an owner's step
        // and a probe's test too.
        output_redaction: entry.output_redaction()?,
        // A custom plugin's package, where an interpreter's pinned script
        // or Java's pinned `-jar ./tool.jar` is found on its machine (the
        // node checks it again). A built-in's JAR is its install's.
        package_dir: if pinned == 1 || (pinned == 2 && pins_jar(&manifest.runtime.args)) { entry.package_dir.clone() } else { None },
        // An agent's run at read-only (or its level unknown, the lowest)
        // takes no standard input unless its manifest says its read-only
        // subcommands read it as data: refused here and on the node. The
        // host's own setup steps are no level's.
        disallow_stdin: !setup && tier.is_none_or(|tier| tier == CapabilityTier::ReadOnly) && !manifest.runtime.allow_read_only_stdin(),
        ..IntegrationRunSpec::default()
    };
    pin_level(entry, pins, &mut run)?;
    Ok(run)
}

/// A level's own switches put on a planned run: its variables beside the
/// opt-outs, never one the profile, a secret or an override sets, and its
/// flags after the profile's own, ahead of every other word.
fn pin_level(entry: &Entry, pins: TierPins, run: &mut IntegrationRunSpec) -> Result<(), String> {
    for (name, value) in pins.env {
        if !env_name_ok(&name) || env_reserved(&name) || run.profile_env.contains_key(&name) || run.secret_envs.contains(&name) || run.env_defaults.contains_key(&name) {
            return Err(format!("{}'s manifest sets {name} for a level, which no integration may", entry.name()));
        }
        run.env_defaults.insert(name, value);
    }
    run.prefix_args.extend(pins.args);
    Ok(())
}

/// Why a call held to read-only is refused its `stdin`
/// ([`IntegrationRunSpec::disallow_stdin`]): never a byte of what it held.
fn read_only_stdin_refused(entry: &Entry) -> String {
    format!("{} takes no `stdin` at read-only: its manifest lets no read-only call pipe input (`runtime.allow_read_only_stdin`); run it without `stdin`, or at a higher level", entry.name())
}

/// A call's `stdin` held to its run: none, or the run allows it. Any
/// `Some`, an empty one included, is input the program would read.
fn stdin_check(entry: &Entry, run: &IntegrationRunSpec, stdin: Option<&str>) -> Result<(), String> {
    if run.disallow_stdin && stdin.is_some() {
        return Err(read_only_stdin_refused(entry));
    }
    Ok(())
}

/// Whether an interpreter's pinned words are Java's `-jar ./tool.jar`
/// (checked with the rest by [`pins_script`]): a file in the package, as a
/// `./script` is.
fn pins_jar(args: &[String]) -> bool {
    args.first().is_some_and(|first| first == "-jar") && args.len() >= 2
}

/// A run's words split as the node and the plugin runner split them: an
/// interpreter's pinned words (`./script`, `-m module`) go first among the
/// fixed ones, ahead of the profile's `prefix`, never read as a subcommand;
/// the rest of the manifest's words come after. Every check the hub makes
/// of the blocked subcommands and flags and the bound arguments reads them
/// so, or `node ./cli.js` never matches a subcommand's rule.
fn pinned_split<'a>(program: &str, prefix: &[String], manifest: &'a [String]) -> (Vec<String>, &'a [String]) {
    let pinned = pinned_len(is_interpreter(program), manifest);
    (manifest[..pinned].iter().chain(prefix).cloned().collect(), &manifest[pinned..])
}

/// A planned run's profile's bound arguments filled into `argv`
/// ([`pill_proto::integrations_exec::bind_args`]), its pinned words read
/// as fixed ([`pinned_split`]): refused here when the profile has none yet,
/// and again on the node.
pub(crate) fn bound_args(run: &IntegrationRunSpec, argv: &[String]) -> Result<Vec<String>, String> {
    let (fixed, after) = pinned_split(&run.program, &run.prefix_args, &run.fixed_args);
    pill_proto::integrations_exec::bind_args(&run.arg_bindings, &fixed, after, argv)
}

/// The helper programs a call from elsewhere may run besides its own, from
/// the manifest's `runtime.exec_helpers`: each checked again
/// ([`exec_helper_check`]), once. One it refuses refuses the run (fail
/// closed): never sent for the node to find.
fn exec_helpers(entry: &Entry) -> Result<Vec<String>, String> {
    let mut helpers: Vec<String> = Vec::new();
    for helper in &entry.manifest.runtime.exec_helpers {
        exec_helper_check(helper).map_err(|why| format!("{}'s manifest names a helper program no run may: {why}", entry.name()))?;
        if !helpers.iter().any(|kept| kept.eq_ignore_ascii_case(helper)) {
            helpers.push(helper.clone());
        }
    }
    if helpers.len() > pill_proto::integrations_exec::EXEC_HELPERS_MOST {
        return Err(format!("{}'s manifest names more than {} helper programs", entry.name(), pill_proto::integrations_exec::EXEC_HELPERS_MOST));
    }
    Ok(helpers)
}

/// The hosts a call from elsewhere may reach, from the manifest's own
/// `permissions.network`: each as [`network_host_check`] says it, once, in
/// the manifest's order. One it refuses (an address, `localhost`, a whole
/// top-level domain) is left out: what is not named is never reached.
fn manifest_hosts(manifest: &IntegrationManifest) -> Vec<String> {
    let mut hosts = Vec::new();
    for host in manifest.permissions.network.iter().filter_map(|host| network_host_check(host.trim()).ok()) {
        if !hosts.contains(&host) {
            hosts.push(host);
        }
    }
    hosts
}

/// The address ranges a call from elsewhere may reach, from the manifest's
/// own `permissions.network_cidrs`: an audited built-in's alone, each as
/// [`network_cidr_check`] says it, once, in the manifest's order, at most
/// [`NETWORK_CIDRS_MOST`]. Any other is left out, as [`manifest_hosts`]
/// leaves one out: what is not named is never reached.
fn manifest_cidrs(manifest: &IntegrationManifest) -> Vec<String> {
    let mut cidrs: Vec<String> = Vec::new();
    if !manifest.built_in || manifest.tier == IntegrationTier::Custom {
        return cidrs;
    }
    for cidr in &manifest.permissions.network_cidrs {
        if network_cidr_check(cidr).is_ok_and(|checked| checked == *cidr) && !cidrs.contains(cidr) {
            cidrs.push(cidr.clone());
        }
    }
    cidrs.truncate(NETWORK_CIDRS_MOST);
    cidrs
}

/// Whether a call of the tool `manifest` describes never reaches the
/// network, whatever profile it runs as, and ends with its run: all a
/// Windows machine without its administrator setup holds of a call from
/// elsewhere ([`crate::files::Files::lets_tool_in`]). A program run once per
/// call that names no host ([`manifest_hosts`]) and no address range
/// ([`manifest_cidrs`]), has no field a profile
/// could name one in ([`profile_hosts`]) and no IAM Identity Center sign-in,
/// and is not a browser's: that one talks to its extension on the machine's
/// own loopback, which no sandboxed run reaches.
pub(crate) fn runs_offline(manifest: &IntegrationManifest) -> bool {
    manifest.runtime.mode == RuntimeMode::Cli
        && manifest_hosts(manifest).is_empty()
        && manifest_cidrs(manifest).is_empty()
        && manifest.auth.ways().iter().all(|way| way.extension_pair.is_none() && way.aws_sso.is_none() && !way.fields.iter().any(|field| matches!(field.field_type, FieldType::Url | FieldType::Host)))
}

/// The host a profile's `url` or `host` field names, when it is a public
/// name a call from elsewhere may reach ([`network_host_check`]): an
/// `https://` or `http://` address's host, or a host field's name, its
/// port, path and query left out. Never an address, a user, a wildcard,
/// this machine or its own network (`localhost`, `*.local`, `*.internal`):
/// none.
fn field_host(value: &str) -> Option<String> {
    let value = value.trim();
    let rest = match value.split_once("://") {
        Some((scheme, rest)) if scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http") => rest,
        Some(_) => return None,
        None => value,
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.contains('@') || authority.starts_with('[') {
        return None;
    }
    let host = match authority.rsplit_once(':') {
        Some((host, port)) if port.parse::<u16>().is_ok() => host,
        Some(_) => return None,
        None => authority,
    };
    // A profile's value names one host, never a wildcard over many.
    network_host_check(host).ok().filter(|host| !host.contains('*'))
}

/// The public hosts a profile's own `url` and `host` fields name, under
/// the way in it signs in with (its own values, else the way's defaults):
/// a self-hosted GitLab's server, a WordPress site.
fn profile_hosts(manifest: &IntegrationManifest, provider: Option<&str>, fields: &BTreeMap<String, String>) -> Vec<String> {
    let (Ok(way), Ok(values)) = (manifest.way(provider), manifest.profile_values(provider, fields)) else { return Vec::new() };
    way.fields.iter().filter(|field| matches!(field.field_type, FieldType::Url | FieldType::Host)).filter_map(|field| values.get(&field.name)).filter_map(|value| field_host(value)).collect()
}

/// `run` with what its profile adds, from the manifest and the profile's
/// own non-secret values (`provider`, `fields`; none for a profile kept
/// from before them): each field's variable (`auth.fields[].env`, checked
/// against the way in: one line, no control character, a select's option,
/// a port, a public `https://` address, its pattern), the profile's
/// `extra_dir_envs` folders, its rendered `seed_files` (and the variables
/// that point at them) and the secrets kept as a file. Never a secret's value: those stay on the hosting machine.
pub fn plan_profile(entry: &Entry, row: Option<&IntegrationProfileRow>, run: IntegrationRunSpec) -> Result<IntegrationRunSpec, String> {
    plan_profile_with_provider(entry, row, entry.provider_of(row), run)
}

/// [`plan_profile`] under the way in `provider` names: a kept profile's own
/// (its caller holds a named one to it), or, with no profile kept yet (the
/// owner's sign-in, sign-out or check before one is), the one the owner
/// picked. Every run of the integration's profile folder gets what its
/// manifest says of it, a profile kept or not: its `extra_dir_envs`
/// folders, `file_envs` files (Stripe Link's `LINK_AUTH_FILE`), seed files,
/// file secrets and bound arguments.
pub fn plan_profile_with_provider(entry: &Entry, row: Option<&IntegrationProfileRow>, provider: Option<&str>, mut run: IntegrationRunSpec) -> Result<IntegrationRunSpec, String> {
    let manifest = &entry.manifest;
    let empty = BTreeMap::new();
    let fields = row.map_or(&empty, |row| &row.fields);
    let name = entry.name();
    pill_proto::profile_field_check(fields).map_err(|why| format!("{name}'s profile: {why}"))?;
    // A profile from before its way in was kept, of a manifest with more
    // than one, names none: it has no values to give.
    let unchosen = provider.is_none() && manifest.auth.providers.len() > 1;
    if unchosen && !fields.is_empty() {
        return Err(format!("{name}'s profile gives values and names no way in (`provider`)"));
    }
    if !unchosen && !manifest.auth.ways().is_empty() {
        for (var, value) in manifest.profile_field_envs(provider, fields).map_err(|why| format!("{name}'s profile: {why}"))? {
            if !env_name_ok(&var) || env_reserved(&var) || run.secret_envs.contains(&var) {
                return Err(format!("{name}'s manifest names {var} for a field, which no integration may set"));
            }
            if run.profile_env.contains_key(&var) {
                return Err(format!("{name}'s manifest names {var} for a field and for the profile"));
            }
            // Never over a level's pin or an override (`env_defaults`): the
            // node sets a field's value after them, so it would win.
            if run.env_defaults.contains_key(&var) {
                return Err(format!("{name}'s manifest names {var} for a field and for a level or an override"));
            }
            run.profile_env.insert(var, value);
        }
        // The site or server the profile names is reached too, when it is
        // a public name (never an address or this machine's network).
        for host in profile_hosts(manifest, provider, fields) {
            if !run.allowed_hosts.contains(&host) {
                run.allowed_hosts.push(host);
            }
        }
        run.egress_ports = manifest.egress_ports(provider, fields);
        plan_aws_sso(entry, provider, fields, &mut run)?;
        local_signin::plan_sealed_fields(entry, provider, &mut run);
    }
    let spec = manifest.profile_spec();
    // `HOME` of the profile's own on macOS too (`profiles.isolate_home`).
    run.isolate_home = spec.isolate_home;
    for (var, sub) in &spec.extra_dir_envs {
        if !env_name_ok(var) || env_reserved(var) || run.profile_env.contains_key(var) || run.secret_envs.contains(var) || run.env_defaults.contains_key(var) {
            return Err(format!("{name}'s manifest points {var} at a folder, which no integration may set"));
        }
        profile_subdir_check(sub)?;
        run.profile_dirs.insert(var.clone(), sub.clone());
    }
    // Files of the profile's own (`profiles.file_envs`): only their folders
    // are made, on the node.
    for (var, file) in &spec.file_envs {
        if !env_name_ok(var) || env_reserved(var) || run.profile_env.contains_key(var) || run.profile_dirs.contains_key(var) || run.secret_envs.contains(var) || run.env_defaults.contains_key(var) {
            return Err(format!("{name}'s manifest points {var} at a file, which no integration may set"));
        }
        profile_file_check(file).map_err(|why| format!("{name}'s manifest: {why}"))?;
        run.profile_files.insert(var.clone(), file.clone());
    }
    // Variables that point at a file the profile is seeded with
    // (`profiles.seed_files[].env`), of the files its own way in gets: none
    // for a profile that has not chosen one of several.
    for (var, path) in manifest.seed_file_envs(if unchosen { None } else { provider }) {
        if !env_name_ok(&var) || env_reserved(&var) || run.profile_env.contains_key(&var) || run.profile_dirs.contains_key(&var) || run.profile_files.contains_key(&var) || run.secret_envs.contains(&var) || run.env_defaults.contains_key(&var) {
            return Err(format!("{name}'s manifest points {var} at a seed file, which no integration may set"));
        }
        profile_subdir_check(&path)?;
        run.profile_env.insert(var, format!("{PROFILE_DIR}/{path}"));
    }
    run.seed_files = manifest.render_seed_files(if unchosen { None } else { provider }, if unchosen { &empty } else { fields }, &run.profile).map_err(|why| format!("{name}'s manifest: {why}"))?;
    run.file_secret_envs = manifest.file_secret_envs().into_iter().filter(|var| run.secret_envs.contains(var)).collect();
    // The secrets its way in requires: the node refuses a run, check or
    // stream without them rather than run as nobody (or as the host's own
    // `~/.netrc`).
    run.required_secret_envs = required_secret_envs_for(manifest, provider, &run.secret_envs);
    plan_telegram_auth(entry, provider, &mut run)?;
    // A config file the hosting machine writes for this run alone
    // (`profiles.secret_config_file`): each secret by its variable, each
    // field by the profile's own value. Checked here as the node checks it
    // again, so a manifest it would refuse fails when the run is planned.
    run.secret_config_file = manifest.render_secret_config_file(if unchosen { None } else { provider }, if unchosen { &empty } else { fields }).map_err(|why| format!("{name}'s manifest: {why}"))?;
    if let Some(config) = &run.secret_config_file {
        secret_config_spec_check(config, &run.secret_envs, &run.file_secret_envs).map_err(|why| format!("{name}'s manifest: {why}"))?;
    }
    // Arguments the profile's own values fill (`profiles.arg_bindings`),
    // each a plain id; one it keeps no value for goes as none, so an
    // agent's call that would be bound is refused, never run unbound.
    for binding in &spec.arg_bindings {
        let value = fields.get(&binding.field).map(|value| value.trim()).unwrap_or_default();
        if !value.is_empty() {
            arg_id_check(&binding.field, value).map_err(|why| format!("{name}'s profile: {why}"))?;
        }
        run.arg_bindings.push(ArgBinding { subcommand: binding.subcommand.clone(), flag: binding.flag.clone(), value: value.to_owned(), unless_flag: binding.unless_flag.clone() });
    }
    Ok(run)
}

/// An AWS IAM Identity Center way in (`auth.aws_sso`): its parameters,
/// from the profile's own values, for the hosting machine, which signs in
/// itself and mints the role's short-lived credentials into
/// [`AWS_SSO_CREDENTIAL_ENVS`] before each run (kept there with the
/// profile's secrets, never sent). A profile missing one is refused: it
/// would only fail on its machine. Its OIDC and portal hosts are named for
/// a call from elsewhere too, though the machine itself reaches them.
fn plan_aws_sso(entry: &Entry, provider: Option<&str>, fields: &BTreeMap<String, String>, run: &mut IntegrationRunSpec) -> Result<(), String> {
    let manifest = &entry.manifest;
    let Ok(way) = manifest.way(provider) else { return Ok(()) };
    let Some(sso) = way.aws_sso else { return Ok(()) };
    let name = entry.name();
    let values = manifest.profile_values(provider, fields).map_err(|why| format!("{name}'s profile: {why}"))?;
    let given = |key: &str| -> Result<String, String> {
        values.get(key).map(|value| value.trim().to_owned()).filter(|value| !value.is_empty()).ok_or_else(|| format!("{name}'s profile gives no {key}: an IAM Identity Center profile names its access portal, its region, the account and the role"))
    };
    let planned = AwsSsoRun { start_url: given("sso_start_url")?, sso_region: given("sso_region")?, account_id: given("sso_account_id")?, role_name: given("sso_role_name")?, registration_scopes: sso.scopes() };
    aws_sso_run_check(&planned).map_err(|why| format!("{name}'s profile: {why}"))?;
    for var in AWS_SSO_CREDENTIAL_ENVS {
        if run.profile_env.contains_key(var) || run.env_defaults.contains_key(var) || run.profile_dirs.contains_key(var) || run.profile_files.contains_key(var) {
            return Err(format!("{name}'s manifest sets {var}, which an IAM Identity Center profile's minted credentials go in"));
        }
        if !run.secret_envs.iter().any(|kept| kept == var) {
            run.secret_envs.push(var.to_owned());
        }
    }
    // A profile that names no default region uses its Identity Center
    // one: its check, and any call naming no `--region`, go there.
    if !run.profile_env.contains_key("AWS_REGION") && !run.env_defaults.contains_key("AWS_REGION") {
        run.profile_env.insert("AWS_REGION".into(), planned.sso_region.clone());
    }
    for host in [format!("oidc.{}.amazonaws.com", planned.sso_region), format!("portal.sso.{}.amazonaws.com", planned.sso_region)] {
        if let Ok(host) = network_host_check(&host) {
            if !run.allowed_hosts.contains(&host) {
                run.allowed_hosts.push(host);
            }
        }
    }
    run.aws_sso = Some(planned);
    Ok(())
}

/// A Telegram way in (`auth.telegram_auth`), for the hosting machine, which
/// signs in itself and seals the session with the profile's secrets there,
/// never sent. It runs on that machine's own Telegram app, which the machine
/// lends each run: the plan names neither its API ID nor its hash. Any run
/// but a sign-in needs the session. Nothing for any other way, so a profile
/// from before (`auth.legacy_provider`, a pasted session string) runs as it
/// did.
fn plan_telegram_auth(entry: &Entry, provider: Option<&str>, run: &mut IntegrationRunSpec) -> Result<(), String> {
    let Ok(way) = entry.manifest.way(provider) else { return Ok(()) };
    let Some(telegram) = way.telegram_auth else { return Ok(()) };
    let name = entry.name();
    for var in [TELEGRAM_API_ID_ENV, TELEGRAM_API_HASH_ENV, TELEGRAM_SESSION_STRING_ENV] {
        if run.profile_env.contains_key(var) || run.env_defaults.contains_key(var) || run.profile_dirs.contains_key(var) || run.profile_files.contains_key(var) {
            return Err(format!("{name}'s manifest sets {var}, which a Telegram sign-in's machine gives"));
        }
    }
    // The session alone: every way's secrets were gathered above, a pasted
    // session's API hash among them, and none of those is this way's.
    run.secret_envs = vec![TELEGRAM_SESSION_STRING_ENV.to_owned()];
    run.required_secret_envs = vec![TELEGRAM_SESSION_STRING_ENV.to_owned()];
    run.telegram_auth = Some(TelegramAuthRun { mode: telegram.modes.first().copied().unwrap_or_default() });
    Ok(())
}

/// Where a [`SiteProbe`] goes: under the address a profile's value gives
/// (its own `site` or `server`, or a way's preset `caldav_url`), at a path;
/// or a service's own fixed address.
enum SiteAt {
    Value { key: &'static str, path: &'static str },
    Fixed(&'static str),
}

/// A way in proved by its site, not its program ([`site_probe`]): the
/// service's own read of who the secret signs in as. The site's check
/// takes the place of `auth.test_args` where a way gives both (Resend's
/// `whoami` never leaves the machine; Figma's, Zotero's and vdirsyncer's
/// prove only the install).
struct SiteProbe {
    /// The catalog id.
    id: &'static str,
    /// The way in it proves: none for an integration of one way.
    provider: Option<&'static str>,
    at: SiteAt,
    /// The profile value holding Basic auth's user: none where the secret
    /// goes in [`SiteProbe::header`].
    user: Option<&'static str>,
    /// The way's secret sent.
    secret: &'static str,
    /// The header the secret goes in, and whether as `Bearer <secret>`.
    header: Option<(&'static str, bool)>,
    method: HttpProbeMethod,
    /// Refusals that prove the secret all the same: status, and the words
    /// the body holds.
    also_ok: &'static [(u16, &'static str)],
}

impl SiteProbe {
    const fn basic(id: &'static str, provider: Option<&'static str>, key: &'static str, path: &'static str, user: &'static str, secret: &'static str) -> Self {
        Self { id, provider, at: SiteAt::Value { key, path }, user: Some(user), secret, header: None, method: HttpProbeMethod::Get, also_ok: &[] }
    }

    const fn keyed(id: &'static str, url: &'static str, secret: &'static str, header: &'static str, bearer: bool) -> Self {
        Self { id, provider: None, at: SiteAt::Fixed(url), user: None, secret, header: Some((header, bearer)), method: HttpProbeMethod::Get, also_ok: &[] }
    }

    /// A CalDAV server's own check: `PROPFIND` of its root, Basic auth.
    const fn dav(provider: &'static str, key: &'static str, path: &'static str, user: &'static str) -> Self {
        Self { method: HttpProbeMethod::Propfind, ..Self::basic("vdirsyncer", Some(provider), key, path, user, "password") }
    }
}

const SITE_CHECKS: &[SiteProbe] = &[
    SiteProbe::basic("wp-cli", Some("site"), "site", "/wp-json/wp/v2/users/me", "username", "app_password"),
    // Every read refuses a sending access key with 401 `restricted_api_key`,
    // which only a real key gets: a key that is none, or was revoked, gets
    // another refusal.
    SiteProbe { also_ok: &[(401, "restricted_api_key")], ..SiteProbe::keyed("resend", "https://api.resend.com/domains", "api_key", "Authorization", true) },
    // `/v1/me` needs `current_user:read`, which Pill's setup steps never
    // ask for: a live token without it gets 403 `Invalid scope(s)`, a dead
    // one 401 or 403 `Invalid token`.
    SiteProbe { also_ok: &[(403, "scope")], ..SiteProbe::keyed("figma", "https://api.figma.com/v1/me", "api_key", "X-Figma-Token", false) },
    SiteProbe { also_ok: &[(403, "scope")], ..SiteProbe::keyed("figma-code-connect", "https://api.figma.com/v1/me", "access_token", "X-Figma-Token", false) },
    SiteProbe::keyed("zotero", "https://api.zotero.org/keys/current", "api_key", "Zotero-API-Key", false),
    SiteProbe::dav("icloud", "caldav_url", "/", "email"),
    // Fastmail's root answers 404; its calendars answer 401 or 207.
    SiteProbe::dav("fastmail", "caldav_url", "/dav/calendars", "email"),
    SiteProbe::dav("nextcloud", "server", "/remote.php/dav/", "username"),
    SiteProbe::dav("custom", "caldav_url", "/", "username"),
];

/// The site's own check of a profile's sign-in ([`SITE_CHECKS`]), where its
/// way in has one: the address its profile gives (or the service's own),
/// held to a public `https://` one ([`http_probe_check`]), the profile's
/// user or the header its secret goes in, and the variable its secret is
/// kept under on the hosting machine.
pub fn site_probe(entry: &Entry, row: Option<&IntegrationProfileRow>) -> Result<Option<HttpProbe>, String> {
    site_probe_for(entry, row, entry.provider_of(row))
}

/// [`site_probe`] under the way in `provider` names: a profile's own, or,
/// for a check named by its way in alone, the one the owner picked. A way
/// in proved by a profile's site checks that site: with no profile named,
/// it is refused, never passed for want of a test.
fn site_probe_for(entry: &Entry, row: Option<&IntegrationProfileRow>, provider: Option<&str>) -> Result<Option<HttpProbe>, String> {
    let Some(probe) = SITE_CHECKS.iter().find(|probe| probe.id == entry.id && probe.provider == provider) else { return Ok(None) };
    let name = entry.name();
    let way = entry.manifest.way(provider)?;
    let empty = BTreeMap::new();
    let fields = row.map_or(&empty, |row| &row.fields);
    let values = entry.manifest.profile_values(provider, fields).map_err(|why| format!("{name}'s profile: {why}"))?;
    let value = |key: &str| values.get(key).map(|value| value.trim()).filter(|value| !value.is_empty()).map(str::to_owned).ok_or_else(|| format!("{name}'s profile gives no {key}"));
    let url = match probe.at {
        SiteAt::Fixed(url) => url.to_owned(),
        SiteAt::Value { key, path } => {
            if row.is_none() {
                return Err(format!("{name}'s {} way in is checked against a profile's site: name the profile to check", provider.unwrap_or("only")));
            }
            let site = value(key)?;
            let site = site.trim_end_matches('/');
            // An address without its scheme is an https one; one with
            // another scheme is refused as it is written.
            let site = if site.contains("://") { site.to_owned() } else { format!("https://{site}") };
            format!("{site}{path}")
        }
    };
    let user = match probe.user {
        Some(key) => value(key)?,
        None => String::new(),
    };
    let password_env = way.secrets.iter().find(|s| s.name == probe.secret).map(|s| s.env.clone()).ok_or_else(|| format!("{name}'s manifest keeps no {}", probe.secret))?;
    let http = HttpProbe {
        url,
        user,
        password_env,
        header: probe.header.map(|(name, bearer)| HttpProbeHeader { name: name.to_owned(), bearer }),
        method: probe.method,
        also_ok: probe.also_ok.iter().map(|(status, words)| HttpProbeAlsoOk { status: *status, body_contains: (*words).to_owned() }).collect(),
        ok_body_contains: None,
    };
    http_probe_check(&http)?;
    Ok(Some(http))
}

/// The host's check of one profile's sign-in, as one op: the manifest's
/// `auth.test_args` (or its provider's), and after them, whatever they did,
/// its `auth.test_cleanup_args` (Baku's `session.shutdown`), both the
/// host's own steps (held to neither of the agents' blocked lists); or the
/// site's own check where the way in proves itself there ([`site_probe`]);
/// or, for a `stdio_mcp` server with no `test_args`, the server's own
/// ([`mcp_probe`]).
pub fn plan_probe(entry: &Entry, row: Option<&IntegrationProfileRow>, timeout_ms: u64) -> Result<IntegrationOp, String> {
    plan_probe_with_provider(entry, row, entry.provider_of(row), timeout_ms)
}

/// [`plan_probe`] under the way in `provider` names (a profile's own, or
/// the one the owner picked for a check with no profile). An integration
/// with ways in of its own (`auth.providers`), or a way in named, is
/// checked under that way or refused: a way in missing or unknown is never
/// passed for want of a test. One with no ways in of its own checks under
/// its only one, if any.
pub fn plan_probe_with_provider(entry: &Entry, row: Option<&IntegrationProfileRow>, provider: Option<&str>, timeout_ms: u64) -> Result<IntegrationOp, String> {
    let slug = row.map_or(DEFAULT_PROFILE, |row| row.slug.as_str());
    let mut run = plan_profile_with_provider(entry, row, provider, plan_setup(entry, slug)?)?;
    // A paired browser's profile is checked by its own browser's pairing
    // ([`pair_checked`]): the helper's test says only that some browser
    // answers it, whichever, and fails where none is open.
    if row.is_some() {
        if let Some(pair) = pair_spec_of(entry, run.clone()).filter(|pair| !pair.browsers_args.is_empty()) {
            return Ok(IntegrationOp::ExtensionPairPoll { pair });
        }
    }
    let way = if !entry.manifest.auth.providers.is_empty() || provider.is_some() {
        Some(entry.manifest.way(provider).map_err(|why| format!("{}: {why}", entry.name()))?)
    } else {
        entry.manifest.way(provider).ok()
    };
    let test_args = way.map(|way| way.test_args.to_vec()).unwrap_or_default();
    let cleanup_args = way.map(|way| way.test_cleanup_args.to_vec()).unwrap_or_default();
    check_argv(&test_args)?;
    check_argv(&cleanup_args)?;
    let http = site_probe_for(entry, row, provider)?;
    let mcp = mcp_probe(entry, provider)?;
    // What the test's JSON must say (`auth.test_json_match`), only of a
    // test that prints it or a stdio MCP server's test tool that answers it
    // (InBody's `{"status": "success"}`, since its tools return their own
    // errors as ordinary answers): a way in that names one is never checked
    // on its exit code or its tool's `isError` alone. Never of a site's
    // check or a bare handshake, which have no JSON of the test's own.
    let expect_json = way.map(|way| way.test_json_match.clone()).unwrap_or_default();
    if !expect_json.is_empty() {
        let mcp_tool = mcp.as_ref().is_some_and(|mcp| mcp.tool.is_some());
        if http.is_some() || (mcp.is_some() && !mcp_tool) || (test_args.is_empty() && !mcp_tool) {
            return Err(format!("{}'s manifest checks a test's JSON and names no test that prints it", entry.name()));
        }
        expect_json_check(&expect_json).map_err(|why| format!("{}'s manifest: {why}", entry.name()))?;
    }
    // The site's check takes the test's place: nothing of the program's
    // runs (the node checks only that it is installed).
    let (test_args, cleanup_args) = if http.is_some() { (Vec::new(), Vec::new()) } else { (test_args, cleanup_args) };
    run.argv = test_args;
    Ok(IntegrationOp::Probe { run, timeout_ms: timeout_ms.clamp(1, EXEC_TIMEOUT_MOST_MS), cleanup_args, http, mcp, expect_json })
}

/// A `stdio_mcp` server's own check of a sign-in, where its way in gives no
/// `test_args` (a CLI test of its program, as EdgarTools' `--test`, runs as
/// any program's): the server started, its `initialize` and `tools/list`
/// answered, and its `auth.test_mcp_tool` called where the way in names
/// one (Perplexity's `perplexity_search`, since its program ignores every
/// argument and reads its key only on a call). Without one, the handshake
/// alone. None for any other runtime. A way in that cannot be worked out
/// (several, and the profile names none) is refused, never checked by a
/// handshake that would pass whatever the key.
pub fn mcp_probe(entry: &Entry, provider: Option<&str>) -> Result<Option<McpProbe>, String> {
    if entry.manifest.runtime.mode != RuntimeMode::StdioMcp {
        return Ok(None);
    }
    let way = entry.manifest.way(provider).map_err(|why| format!("{}: {why}", entry.name()))?;
    if !way.test_args.is_empty() {
        return Ok(None);
    }
    let tool = way.test_mcp_tool.map(|tool| tool.probe());
    if let Some(tool) = &tool {
        mcp_probe_tool_check(tool).map_err(|why| format!("{}'s manifest: {why}", entry.name()))?;
    }
    Ok(Some(McpProbe { tool }))
}

/// What the pairing checklist ([`plan_probe`]'s, for a paired browser) says
/// of `row`'s own browser, as a check's answer; any other answer as it is.
/// Its words are what [`health::classify_reason`] reads: a pairing gone, or
/// never made, is a sign-in that ended; a browser closed, or a helper that
/// does not answer, passes by itself. In a `background` check a closed
/// browser says nothing: it is its owner's to close, never an incident.
pub fn pair_checked(row: Option<&IntegrationProfileRow>, answered: IntegrationResult, background: bool) -> IntegrationResult {
    let (Some(row), IntegrationResult::PairStatus(status)) = (row, &answered) else { return answered };
    let said = |found: bool, reason: String| IntegrationResult::Probed { found, ok: false, reason: Some(reason) };
    if !status.helper_installed {
        return said(false, status.reason.clone().unwrap_or_else(|| "its helper is not installed on that machine".into()));
    }
    let name = &row.name;
    let Some(id) = row.fields.get("browser_id").filter(|id| !id.is_empty()) else { return said(true, format!("{name} is not paired yet: pair it")) };
    let listed = status.browsers.iter().find(|b| b.browser_id.as_ref() == Some(id));
    if listed.is_some_and(|b| b.paired && b.online != Some(false)) {
        return IntegrationResult::Probed { found: true, ok: true, reason: None };
    }
    if !status.daemon_running {
        return said(true, status.reason.clone().unwrap_or_else(|| "the helper's local service is not running".into()));
    }
    if status.paired_ids.as_ref().is_some_and(|ids| !ids.contains(id)) {
        return said(true, format!("{name} is no longer paired: pair it again"));
    }
    let closed = format!("{name} did not answer: it is closed, or its extension is off");
    if background { IntegrationResult::Refused { reason: closed } } else { said(true, closed) }
}

/// A check's answer that an app on the machine is closed
/// ([`pill_proto::integrations_exec::local_app_closed`]), by the app's own
/// name, which its machine does not know; any other answer as it is.
pub fn app_named(entry: &Entry, answered: IntegrationResult) -> IntegrationResult {
    match answered {
        IntegrationResult::Probed { found, ok: false, reason: Some(reason) } => IntegrationResult::Probed { found, ok: false, reason: Some(pill_proto::integrations_exec::local_app_named(reason, entry.name())) },
        other => other,
    }
}

/// The host's check of a profile's sign-in ([`plan_probe`]), for the owner
/// alone, on the machine that keeps it.
pub async fn probe(way: &WayIn, actor: &Actor, node: &NodeId, op: IntegrationOp) -> Result<IntegrationResult, String> {
    if !matches!(op, IntegrationOp::Probe { .. } | IntegrationOp::ExtensionPairPoll { .. }) {
        return Err("only a probe is a profile's check".into());
    }
    let who = actor.clone();
    if !way.record.read(move |store| is_owner(store, &who)).await.map_err(|err| err.to_string())? {
        return Err("an integration's setup is the owner's alone".into());
    }
    let files = way.files().ok_or("the hub is still starting: retry")?;
    // The test and its cleanup, each bounded on the node.
    let wait = match &op {
        IntegrationOp::Probe { timeout_ms, .. } => Duration::from_millis(timeout_ms.saturating_mul(2)),
        _ => Duration::from_millis(EXEC_TIMEOUT_DEFAULT_MS),
    };
    files.integration(node, op, wait + ANSWER_GRACE).await
}

/// What the hosting node runs for one of the manifest's own setup steps
/// (an extension's pairing, revoking and live test, a profile's check):
/// [`plan_run`] with no caller words, so neither blocked list is asked of
/// it here; the node holds the step to neither either (`#11426` note 2).
/// A `stdio_mcp` server's program is planned too, for its own check.
pub fn plan_setup(entry: &Entry, profile: &str) -> Result<IntegrationRunSpec, String> {
    plan_program(entry, profile, &[], true, None)
}

/// Whether the node points `name` into the profile itself.
fn isolated(name: &str) -> bool {
    ISOLATED_ENV.iter().any(|(var, _)| *var == name) || ISOLATED_HOME.0 == name
}

/// A way in as the manifest writes it: `auth`, or the named provider's.
fn raw_way(entry: &Entry, provider: Option<&str>) -> Option<Value> {
    let auth = entry.raw.get("auth")?;
    match provider {
        Some(id) => auth.get("providers")?.as_array()?.iter().find(|p| p.get("id").and_then(Value::as_str) == Some(id)).cloned(),
        None => Some(auth),
    }
}

/// The words of one of the manifest's own setup commands
/// ([`OwnerStep::key`]: `auth.login_args`, `test_args`, `logout_args`),
/// under `auth` or the named provider's way in: none when it declares none.
pub fn owner_step_args(entry: &Entry, provider: Option<&str>, step: OwnerStep) -> Option<Vec<String>> {
    let words: Vec<String> = raw_way(entry, provider)?.get(step.key())?.as_array()?.iter().filter_map(|w| w.as_str().map(str::to_owned)).collect();
    (!words.is_empty()).then_some(words)
}

/// Whether one of the manifest's own setup commands runs at a terminal on
/// its machine ([`IntegrationRunSpec::terminal`]): a `browser_session`
/// way's sign-in, which opens a window on the owner's own screen and may
/// open it only at a terminal (uber-cli's `uber login`), and a
/// `device_code` way's that says so (`login_terminal`: `heroku login`).
/// Its test and its sign-out never do.
fn owner_step_at_terminal(entry: &Entry, provider: Option<&str>, step: OwnerStep) -> bool {
    step == OwnerStep::Login && raw_way(entry, provider).is_some_and(|way| way.get("flow").and_then(Value::as_str) == Some("browser_session") || way.get("login_terminal") == Some(&Value::Bool(true)))
}

/// The OAuth device sign-in the hosting machine runs itself for `step`
/// ([`pill_plugin::integration::AuthWay::oauth_device`]): for the sign-in
/// and the sign-out alone, checked here as the machine checks it again. Its
/// test, and every agent's run, only reads the token kept.
fn oauth_device_of(entry: &Entry, provider: Option<&str>, step: OwnerStep) -> Result<Option<OauthDeviceRun>, String> {
    let Ok(way) = entry.manifest.way(provider) else { return Ok(None) };
    let Some(planned) = way.oauth_device_run().filter(|_| matches!(step, OwnerStep::Login | OwnerStep::Logout)) else { return Ok(None) };
    oauth_device_run_check(&planned, &manifest_hosts(&entry.manifest)).map_err(|why| format!("{}'s manifest: {why}", entry.name()))?;
    Ok(Some(planned))
}

/// The way in an owner's sign-in runs under: a kept profile's own
/// ([`Entry::provider_of`]), else the one `named`. None where neither is one
/// the manifest has: its plan then says so.
fn signing_way<'a>(entry: &'a Entry, row: Option<&IntegrationProfileRow>, named: Option<&str>) -> Option<pill_plugin::integration::AuthWay<'a>> {
    let provider = if row.is_some() { entry.provider_of(row) } else { named };
    entry.manifest.way(provider).ok()
}

/// What a thread is told of a sign-in its owner finishes with a code: the
/// code is a one-time secret, never one for a thread's transcript.
const PASTED_CODE_IS_THE_OWNERS: &str = "this one signs in with a code its page shows the owner: ask them to sign in from Settings, Integrations";

/// What a screen from before pasted codes is told as it asks for such a
/// sign-in in one step.
const PASTED_CODE_NEEDS_A_NEWER_SCREEN: &str = "Update Pill on this device, then try again.";

/// The bare words of one of the manifest's own setup commands for the
/// owner ([`owner_step_args`]): [`plan_setup`] with them as the vector,
/// nothing of the profile's added. Never sent as it is: always through
/// [`plan_owner_step`] or [`plan_owner_step_for`], which add the profile.
/// An OAuth device sign-in or sign-out ([`oauth_device_of`]) has no words:
/// its machine runs no program for it.
fn owner_step_words(entry: &Entry, profile: &str, provider: Option<&str>, step: OwnerStep) -> Result<IntegrationRunSpec, String> {
    if let Some(oauth) = oauth_device_of(entry, provider, step)? {
        return Ok(IntegrationRunSpec { oauth_device: Some(oauth), ..plan_setup(entry, profile)? });
    }
    // A Telegram sign-in or sign-out is the machine's own: no words of any
    // program's, so none to declare.
    let own = step != OwnerStep::Probe && entry.manifest.way(provider).is_ok_and(|way| way.telegram_auth.is_some());
    let words = owner_step_args(entry, provider, step).or_else(|| own.then(Vec::new)).ok_or_else(|| format!("{} declares no `{}`", entry.name(), step.key()))?;
    check_argv(&words)?;
    let mut run = plan_setup(entry, profile)?.with_argv(words);
    run.terminal = owner_step_at_terminal(entry, provider, step);
    if run.terminal {
        run.terminal_enter_on = raw_way(entry, provider).and_then(|way| way.get("login_terminal_enter_on").and_then(Value::as_str).map(str::to_owned));
    }
    Ok(run)
}

/// What the hosting node runs for one of the manifest's own setup commands
/// for the owner, with no profile kept yet (a sign-in or sign-out under the
/// way in `provider` names, on `profile`'s folder): the manifest's words
/// ([`owner_step_args`]) and what its profile folder gets
/// ([`plan_profile_with_provider`]: its folders, files such as Stripe
/// Link's `LINK_AUTH_FILE`, seed files, file secrets and bound arguments),
/// so the step reads and writes where the profile's runs will. Held to
/// neither blocked list, here or on the node (`#11426` note 2): a manifest
/// may block `login` for agents and still sign its owner in (`#11809`).
pub fn plan_owner_step(entry: &Entry, profile: &str, provider: Option<&str>, step: OwnerStep) -> Result<IntegrationRunSpec, String> {
    plan_profile_with_provider(entry, None, provider, owner_step_words(entry, profile, provider, step)?)
}

/// The secrets the profile's way in requires (`auth.secrets` with
/// `required: true`), of those the run carries (`secret_envs`), sorted: the
/// node refuses a run, probe or check missing one rather than spawning the
/// program unauthenticated. A way chosen (or the only one) gives its own; a
/// profile naming none of several gives those every way requires, so an
/// unchosen legacy profile is never refused for another way's secret; a way
/// it names that the manifest does not know gives those any way requires
/// (fail closed). A vault's session is never one, nor is an optional
/// secret; an OAuth token is where Pill itself signs the way in (the hub,
/// or the hosting machine with a device code).
fn required_secret_envs_for(manifest: &IntegrationManifest, provider: Option<&str>, secret_envs: &[String]) -> Vec<String> {
    type Names = std::collections::BTreeSet<String>;
    // A way the hub signs in itself (`oauth_pkce`, [`pill_plugin::integration::AuthWay::hub_pkce`])
    // requires what it hands over alone (its access token or credentials
    // file, and what its return must hand over beside it): its client secret
    // never reaches the machine under a variable of its own.
    let required = |way: &pill_plugin::integration::AuthWay<'_>| -> Names {
        if way.hub_pkce() {
            return way.oauth.into_iter().flat_map(|oauth| oauth.required_envs()).collect();
        }
        // One the machine signs in with a device code
        // ([`pill_plugin::integration::AuthWay::oauth_device`]) requires the
        // token it keeps there.
        if way.oauth_device() {
            return way.oauth.and_then(|oauth| oauth.token_env.clone()).into_iter().collect();
        }
        way.secrets.iter().filter(|s| s.required).map(|s| s.env.clone()).collect()
    };
    let names: Names = if manifest.auth.providers.is_empty() {
        manifest.way(None).ok().map(|way| required(&way)).unwrap_or_default()
    } else if provider.is_some() {
        match manifest.way(provider) {
            Ok(way) => required(&way),
            Err(_) => manifest.auth.ways().iter().flat_map(required).collect(),
        }
    } else if let Some(legacy) = manifest.auth.legacy_provider.as_deref() {
        // A profile from before its ways in signs in the one way it did
        // then (`auth.legacy_provider`): that way's secrets, as before.
        manifest.way(Some(legacy)).ok().map(|way| required(&way)).unwrap_or_default()
    } else {
        // A profile naming no way predates Pill's own sign-ins (each names
        // its way): only the other ways count.
        let mut ways = manifest.auth.ways().into_iter().filter(|way| !way.hub_pkce() && !way.oauth_device()).map(|way| required(&way));
        match ways.next() {
            None => Names::new(),
            Some(first) => ways.fold(first, |acc, way| acc.intersection(&way).cloned().collect()),
        }
    };
    names.into_iter().filter(|var| secret_envs.contains(var)).collect()
}

/// [`plan_owner_step`] for a kept profile, with what it adds to a run
/// ([`plan_profile`]: its values' variables, folders, seed files and file
/// secrets), under the way in it names.
pub fn plan_owner_step_for(entry: &Entry, row: Option<&IntegrationProfileRow>, step: OwnerStep) -> Result<IntegrationRunSpec, String> {
    let slug = row.map_or(DEFAULT_PROFILE, |row| row.slug.as_str());
    plan_profile(entry, row, owner_step_words(entry, slug, entry.provider_of(row), step)?)
}

/// One of the manifest's own setup commands, for the owner alone, on the
/// machine that keeps the profile.
/// `code`: what goes in its one placeholder there, for a sign-in's second
/// step alone ([`OwnerStep::LoginComplete`]).
pub async fn owner_step(way: &WayIn, actor: &Actor, node: &NodeId, run: IntegrationRunSpec, step: OwnerStep, code: Option<SecretString>) -> Result<IntegrationResult, String> {
    let who = actor.clone();
    if !way.record.read(move |store| is_owner(store, &who)).await.map_err(|err| err.to_string())? {
        return Err("an integration's setup is the owner's alone".into());
    }
    let files = way.files().ok_or("the hub is still starting: retry")?;
    let op = IntegrationOp::OwnerStep { run, step, timeout_ms: EXEC_TIMEOUT_DEFAULT_MS, code };
    files.integration(node, op, Duration::from_millis(EXEC_TIMEOUT_DEFAULT_MS) + ANSWER_GRACE).await
}

/// The machine a thread's use of an integration runs on: the profile's (or
/// the connection's), else, for one no machine keeps, the thread's own. A
/// thread anywhere else reaches it only when the integration may be
/// reached through the hub (`proxy_allowed`: for a CLI,
/// [`Entry::proxy_allowed_for`] its connection; for a `stdio_mcp` server,
/// [`mcp_proxy_allowed`], as [`reach_allowed`] says both): a machine's own
/// tool stays that machine's threads' alone. A `remote_mcp` server is
/// never hosted, so never asked for here.
pub fn hosting_node(entry: &Entry, proxy_allowed: bool, access: &EffectiveIntegrationAccess, caller: Option<&EffectiveRuntime>) -> Result<NodeId, String> {
    let own = match caller {
        Some(EffectiveRuntime::Node { node }) => Some(node),
        _ => None,
    };
    let host = match (&access.node_id, own) {
        (Some(host), _) => host.clone(),
        (None, Some(own)) => own.clone(),
        (None, None) => return Err(format!("no machine keeps {}: the owner picks one in Settings, Integrations", entry.name())),
    };
    if own != Some(&host) && !proxy_allowed {
        return Err(format!("{} runs only on the machine that keeps it (its owner turned off Other machines and sandboxes): a thread on that machine may use it", entry.name()));
    }
    Ok(host)
}

// ------------------------------------------------ MCP bridge (Bridge 1)
//
// Read-only helpers the hub's MCP servers (`crate::mcp_proxy`) project an
// Integration's MCP runtime through: never a write, never a secret.

/// Whether an integration is an MCP server the hub's MCP transport carries:
/// `stdio_mcp` (run on its host) or `remote_mcp` (called by the hub).
pub fn is_mcp(entry: &Entry) -> bool {
    matches!(entry.manifest.runtime.mode, RuntimeMode::StdioMcp | RuntimeMode::RemoteMcp)
}

/// What the hosting machine runs one session of a `stdio_mcp` server's
/// profile with: its program and fixed arguments ([`plan_setup`]), what its
/// profile adds ([`plan_profile`]: its values' variables, folders, seed
/// files; never a secret's value, read on the host itself), and whether it
/// is held as a call from elsewhere ([`mcp_confined`]). A machine's own
/// (`local_host_only`, Dia: a loopback browser port, AppleEvents, its own
/// state folder), a Mac's own (`macos_node_only`, Flighty: its app's group
/// container), or one that reads the host's files or needs an OS
/// permission runs unconfined as its own runs do (`proxied: false`), for
/// any thread that may reach it ([`mcp_proxy_allowed`]);
/// every other one runs in the OS's sandbox behind its egress proxy
/// (`proxied: true`), wherever its caller is.
///
/// The server every level without pins of its own shares: started with no
/// level's switch ([`plan_mcp_run_for_tier`] with none).
pub fn plan_mcp_run(entry: &Entry, profile: Option<&IntegrationProfileRow>) -> Result<IntegrationRunSpec, String> {
    plan_mcp_run_for_tier(entry, profile, None)
}

/// [`plan_mcp_run`] of the server `tier`'s sessions run
/// (`runtime.tier_runtime`: Microsoft 365's `--read-only`): what the level
/// pins put on it as on a program's run ([`plan_run_for_tier`]). `None`, or
/// a level that pins nothing: the shared one, never the lowest level's, or
/// a Standard grant would be given a read-only server.
pub fn plan_mcp_run_for_tier(entry: &Entry, profile: Option<&IntegrationProfileRow>, tier: Option<CapabilityTier>) -> Result<IntegrationRunSpec, String> {
    if entry.manifest.runtime.mode != RuntimeMode::StdioMcp {
        return Err(format!("{} is not a stdio MCP server", entry.name()));
    }
    let slug = profile.map_or(DEFAULT_PROFILE, |row| row.slug.as_str());
    let mut run = plan_setup(entry, slug)?;
    if let Some(pins) = tier.and_then(|tier| mcp_tier_pins(entry, tier)) {
        pin_level(entry, pins.clone(), &mut run)?;
    }
    let mut run = plan_profile(entry, profile, run)?;
    run.proxied = mcp_confined(entry);
    Ok(run)
}

/// What a `stdio_mcp` server's level pins (`runtime.tier_runtime`): the
/// level then has a server of its own on the host
/// ([`crate::mcp_proxy::integration_tier_server_id`]). None where it pins
/// nothing, and for any other runtime.
pub fn mcp_tier_pins(entry: &Entry, tier: CapabilityTier) -> Option<&TierPins> {
    let runtime = &entry.manifest.runtime;
    runtime.tier_runtime.as_ref().filter(|_| runtime.mode == RuntimeMode::StdioMcp)?.given(plugin_tier(tier))
}

/// Whether a `stdio_mcp` server's sessions run in the OS's sandbox behind
/// its egress proxy: yes, unless it is a machine's own
/// (`local_host_only`), a Mac's own (`macos_node_only`: what it reads is
/// the Mac's, under the person's home, which the sandbox denies), or its
/// manifest declares files of the host's it reads (`permissions.files`)
/// or an OS permission it needs (`permissions.os_permissions`). Either way
/// it is reached from elsewhere unless its connection's owner turned that
/// off ([`mcp_proxy_allowed`]).
pub fn mcp_confined(entry: &Entry) -> bool {
    let manifest = &entry.manifest;
    !matches!(manifest.runtime.execution_locality, ExecutionLocality::LocalHostOnly | ExecutionLocality::MacosNodeOnly) && manifest.permissions.files.is_empty() && manifest.permissions.os_permissions.is_empty()
}

/// Whether a `stdio_mcp` server runs only on a machine that says
/// [`pill_proto::integrations_exec::INTEGRATION_EGRESS_CIDRS_FEATURE`]: held
/// in the OS's sandbox ([`mcp_confined`]), it names address ranges
/// ([`manifest_cidrs`]), which a machine from before would drop without a
/// word, and run it with no network at all.
pub fn mcp_needs_egress_cidrs(entry: &Entry) -> bool {
    mcp_confined(entry) && !manifest_cidrs(&entry.manifest).is_empty()
}

/// Whether a thread's use of an MCP integration at `tier` must pass through
/// the hub even on the server's own machine: every Read-only grant, whose
/// tools the hub alone holds to reading. One rule wherever its caller is:
/// a Read-only server with write tools among its own (Flighty), or with
/// none annotated, is listed the same on its own machine as from a sandbox.
/// And every server of an integration whose manifest bounds what Pill keeps
/// of its data (`retention`): only a call through the hub taints its thread
/// with the integration and profile it ran as, so a purge reaches what the
/// thread did with it (`architecture/integrations/retention-enforcement`).
/// And every server the hub signs in itself (`oauth_pkce`,
/// [`pill_plugin::integration::AuthWay::hub_pkce`]): only a session opened
/// through the hub has its sign-in renewed and handed over first.
pub fn mcp_held_by_hub(entry: &Entry, tier: CapabilityTier) -> bool {
    tier == CapabilityTier::ReadOnly || entry.manifest.retention.is_some() || entry.manifest.auth.ways().iter().any(|way| way.hub_pkce())
}

/// Whether an integration may be reached from another machine, a sandbox
/// or an Isolated VM, as the way it runs and its connection (if any) say:
/// one rule for the MCP bridge ([`mcp_proxy_allowed`]), what a thread is
/// told ([`described`]'s `remote_ok`) and what it may ask for
/// (`integration_request_access`). A hosted MCP server (`remote_mcp`) is
/// called by the hub itself, so from anywhere; every other one (`#26009`)
/// unless its connection's owner turned it off ([`Entry::proxy_allowed_for`]),
/// a `stdio_mcp` server that runs unconfined ([`mcp_confined`]: a
/// machine's own, as Dia; a Mac's own, as Flighty) included: it still runs
/// on its host as [`plan_mcp_run`] says, reached through the hub's bridge.
pub fn reach_allowed(entry: &Entry, connection: Option<&IntegrationConnectionRow>) -> bool {
    match entry.manifest.runtime.mode {
        RuntimeMode::RemoteMcp => true,
        RuntimeMode::StdioMcp | RuntimeMode::Cli => entry.proxy_allowed_for(connection),
    }
}

/// Whether a `stdio_mcp` integration's connection may be reached from
/// another machine through its host ([`reach_allowed`]).
pub fn mcp_proxy_allowed(entry: &Entry, connection: &IntegrationConnectionRow) -> bool {
    reach_allowed(entry, Some(connection))
}

/// How a `remote_mcp` profile signs in, read from its manifest: whether it
/// signs in at all (`remote_mcp_oauth` or an API key, `api_key_guided`;
/// `none`: an open server), what holds a Read-only grant, the scopes a
/// Read-only sign-in asks for, and whether the server must say what it
/// granted. Fails closed: a way in the manifest does not name is an error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteMcpAuth {
    pub signs_in: bool,
    pub enforcement: pill_plugin::integration::ReadOnlyEnforcement,
    pub read_only_scopes: Vec<String>,
    pub require_granted_scope: bool,
    /// An API key's way (`api_key_guided`): the header it goes in, and the
    /// tools a Read-only grant may call where an allowlist holds it. The
    /// key itself is kept as the profile's sign-in, in the hub's key store
    /// ([`crate::remote_mcp_key`]). Boxed: every hosted server's plan
    /// carries this, and most sign in with OAuth.
    pub api_key: Option<Box<pill_plugin::integration::RemoteMcpApiKey>>,
}

impl RemoteMcpAuth {
    /// How a request goes under `secret` (a sign-in's access token, or the
    /// kept API key): in the API key's own header, else as a bearer token.
    pub fn credential<'a>(&self, secret: Option<&'a str>) -> Option<crate::remote_mcp::McpAuth<'a>> {
        let secret = secret?;
        Some(match &self.api_key {
            Some(key) => crate::remote_mcp::McpAuth::api_key(key.header, secret),
            None => crate::remote_mcp::McpAuth::bearer(secret),
        })
    }
}

/// [`RemoteMcpAuth`] of `entry` under the way in `provider` names.
pub fn remote_mcp_auth(entry: &Entry, provider: Option<&str>) -> Result<RemoteMcpAuth, String> {
    let way = entry.manifest.way(provider)?;
    match way.flow {
        pill_plugin::integration::AuthFlow::None => Ok(RemoteMcpAuth { signs_in: false, enforcement: Default::default(), read_only_scopes: Vec::new(), require_granted_scope: false, api_key: None }),
        pill_plugin::integration::AuthFlow::RemoteMcpOauth => {
            let spec = way.remote_mcp_oauth.cloned().unwrap_or_default();
            let read_only_scopes = if entry.offered_tiers().is_empty() || entry.offered_tiers().contains(&CapabilityTier::ReadOnly) { entry.remote_mcp_scopes(provider, CapabilityTier::ReadOnly)? } else { Vec::new() };
            Ok(RemoteMcpAuth { signs_in: true, enforcement: spec.read_only_enforcement(), read_only_scopes, require_granted_scope: spec.require_granted_scope, api_key: None })
        }
        pill_plugin::integration::AuthFlow::ApiKeyGuided => {
            let key = entry.manifest.remote_mcp_api_key(provider)?;
            Ok(RemoteMcpAuth { signs_in: true, enforcement: Default::default(), read_only_scopes: Vec::new(), require_granted_scope: false, api_key: Some(Box::new(key)) })
        }
        other => Err(format!("{} signs in with {}, which no hosted MCP server does", entry.name(), other.as_str())),
    }
}

// ------------------------------------------------------------------- tools

/// The Layer-2 tools, as a thread is offered them.
pub fn specs() -> Vec<ToolSpec> {
    let mut all = base_specs();
    all.extend(appdrop::specs());
    all.extend(media_render::specs());
    all.extend(git_forge::specs());
    all.push(outward_email_cal::spec());
    all.extend(subscriptions::specs());
    all
}

fn base_specs() -> Vec<ToolSpec> {
    let text = |description: &str| json!({ "type": "string", "description": description });
    let args = json!({ "type": "array", "items": { "type": "string" }, "description": "Arguments, one word each; no shell." });
    let core = vec![
        ToolSpec {
            name: CATALOG_TOOL.to_owned(),
            description: "Integrations, connected or not, with the profiles this thread may use. Check before saying what is available or working around one; never claim one not listed.".to_owned(),
            input: crate::tools::compact_schema(json!({
                "type": "object",
                "properties": {
                    "query": text("Filter words."),
                    "usable_only": { "type": "boolean", "description": "Usable now only." },
                    "setup": { "type": "boolean", "description": "Settings' whole catalog." },
                },
            })),
            label: Some("Listed integrations".to_owned()),
            reads: true,
        },
        ToolSpec {
            name: EXEC_TOOL.to_owned(),
            description: "Run a connected integration's CLI on its host as one of its profiles; credentials stay there.".to_owned(),
            input: crate::tools::compact_schema(json!({
                "type": "object",
                "properties": {
                    "integration": text("Id, e.g. `github`."),
                    "profile": text("Slug or name; optional with one."),
                    "args": args,
                    "timeout_s": { "type": "integer", "description": "1 to 600, default 120." },
                    "output_kb": { "type": "integer", "description": "Per stream: 1 to 1024, default 64; stdout: up to and by default 65536 with output_file." },
                    "stdin": text("UTF-8 stdin, up to 512 KiB (`--body-file -`)."),
                    "output_file": text("Write raw stdout (up to 64 MiB) to this file in the thread's folder; its parent must exist."),
                    // As short as `job_start`'s: every thread is sent it. Its
                    // fields are checked as it is read (`vault_lease::lease_ask`).
                    "secret_lease": { "type": "object", "description": "Approved, once: `{ask, lease_id, env?}`." },
                },
                "required": ["integration", "args"],
            })),
            label: Some("Ran an integration".to_owned()),
            reads: false,
        },
        ToolSpec {
            name: SUGGEST_TOOL.to_owned(),
            description: "Built-in integrations that fit a task, best first, with when to use and how to get each. Call it before a workaround (media, 3D, documents, data, research, cloud, payments, messaging) or offering one. Do what the match's `next` says, no setup questions. Never guess an unnamed vendor; if nothing general or named fits, offer nothing.".to_owned(),
            input: crate::tools::compact_schema(json!({ "type": "object", "properties": { "task": text("The user's task, in plain words.") }, "required": ["task"] })),
            label: Some("Suggested integrations".to_owned()),
            reads: true,
        },
        ToolSpec {
            name: REQUEST_ACCESS_TOOL.to_owned(),
            description: "Ask the owner to grant this project a connected integration, or one profile of it, that its threads lack (`integration_catalog` lists it). Never one not connected yet: suggest connecting it. Say why in plain words.".to_owned(),
            input: crate::tools::compact_schema(json!({
                "type": "object",
                "properties": {
                    "integration": text("Its id."),
                    "profile": text("A profile's slug or name; none: the whole integration."),
                    "tier": { "type": "string", "enum": ["read_only", "standard", "admin"] },
                    "reason": text("Why, for the owner."),
                },
                "required": ["integration", "reason"],
            })),
            label: Some("Asked for an integration".to_owned()),
            reads: false,
        },
    ];
    let integration = text("Its catalog id, e.g. `github`.");
    let profile = text("A profile's id or slug.");
    let node = text("A machine's node id; optional: the profile's or the connection's.");
    let tool = |name: &str, description: &str, properties: Value, required: &[&str], label: &str, reads: bool| ToolSpec {
        name: name.to_owned(),
        description: description.to_owned(),
        input: crate::tools::compact_schema(json!({ "type": "object", "properties": properties, "required": required })),
        label: Some(label.to_owned()),
        reads,
    };
    let mut setup = vec![
        tool(
            PLUGIN_CHECK_TOOL,
            "Check one of the owner's plugin files (`pill-plugin.json`) on one of his machines: what it would add, and the `manifest_sha256` to pass to `integration_plugin_add`. Changes nothing.",
            json!({ "file": text("The file's path on that machine."), "node": text("The machine's node id.") }),
            &["file", "node"],
            "Checked a plugin",
            true,
        ),
        tool(
            PROFILE_TEST_TOOL,
            "Check a profile's sign-in on the machine that keeps it, and keep what it found.",
            json!({ "integration_id": integration, "profile_id": profile, "node_id": node }),
            &["integration_id", "profile_id"],
            "Tested a profile",
            // It keeps what it found (`hub.integration_profile_checked`).
            false,
        ),
        tool(
            OWNER_STEP_TOOL,
            "Run one of an integration's own setup steps once on its machine for the owner (`login` or `probe`) and give back what it said when it ends. For a sign-in that shows a code or a link as it runs, use `integration_owner_step_start`. `open_privacy_pane` opens `pane` of Privacy & Security on its Mac. Signing out is the owner's, from Settings.",
            json!({ "integration_id": integration, "profile_id": profile, "node_id": node, "step": { "type": "string", "enum": ["login", "probe", "open_privacy_pane"] }, "provider": text("The way in, for an integration with several."), "pane": { "type": "string", "enum": ["calendars", "reminders", "full_disk_access", "automation"] } }),
            &["integration_id", "step"],
            "Ran a setup step",
            false,
        ),
        tool(
            OWNER_STEP_START_TOOL,
            "Start an integration's sign-in on its machine for the owner, read as it runs (a device code, a link): answered with a `session_id` to poll. Hand what it shows to the owner.",
            json!({ "integration_id": integration, "profile_id": profile, "node_id": node, "provider": text("The way in, for an integration with several."), "mode": { "type": "string", "enum": ["qr", "phone"], "description": "Telegram: a QR to scan (default), or a phone number and code." } }),
            &["integration_id"],
            "Started a sign-in",
            false,
        ),
        tool(
            OWNER_STEP_POLL_TOOL,
            "What a sign-in started with `integration_owner_step_start` printed since `cursor`, and whether it ended.",
            json!({ "session_id": text("The session's id."), "after_seq": { "type": "integer", "description": "The `seq` the last poll ended at; 0 at first." }, "wait_ms": { "type": "integer", "description": "How long to wait for more, at most a few seconds." } }),
            &["session_id"],
            "Read a sign-in",
            true,
        ),
        tool(
            OWNER_STEP_CANCEL_TOOL,
            "Call off a sign-in started with `integration_owner_step_start` on its machine.",
            json!({ "session_id": text("The session's id.") }),
            &["session_id"],
            "Called off a sign-in",
            false,
        ),
        tool(
            OWNER_STEP_INPUT_TOOL,
            "Answer what a sign-in started with `integration_owner_step_start` asks for now (`parsed.prompt`), with what the owner gave for it. Never a password: for an account that has one, the owner signs in from Settings.",
            json!({ "session_id": text("The session's id."), "kind": { "type": "string", "enum": ["phone", "code"], "description": "The prompt's `kind`." }, "value": text("The phone number with its country code, or the code.") }),
            &["session_id", "kind", "value"],
            "Answered a sign-in",
            false,
        ),
        tool(
            EXTENSION_PAIR_TOOL,
            "A step of a browser extension's setup for the owner: `poll` reads its checklist; `start`, `test` and `open_store` act on its machine. Making a pairing link needs the owner's screen there; revoking or cancelling a pairing is the owner's, from Settings.",
            json!({
                "integration": integration,
                "profile": profile,
                "step": { "type": "string", "enum": ["poll", "start", "test", "open_store"] },
                "browser_id": text("For `test`: one paired browser."),
                "replace_browser_id": text("For `start`: the browser whose pairing it replaces."),
                "browser": text("For `open_store`: the browser whose store page opens."),
            }),
            &["integration", "step"],
            "Set up an extension",
            false,
        ),
    ];
    let mut out = core;
    out.append(&mut setup);
    out
}

/// One call of a Layer-2 tool by `thread`: its answer, or why not.
pub async fn call(way: &WayIn, thread: &ThreadId, tool: &str, args: &Value) -> (String, Option<String>) {
    let done = match tool {
        CATALOG_TOOL if args.get("setup").and_then(Value::as_bool) == Some(true) => catalog_for_thread(way, thread, args).await,
        CATALOG_TOOL => list(way, thread, args).await,
        setup if SETUP_TOOLS.contains(&setup) => Box::pin(setup_tool(way, thread, setup, args)).await,
        SUGGEST_TOOL => suggest(way, thread, args).await,
        EXEC_TOOL => exec(way, thread, args).await,
        REQUEST_ACCESS_TOOL => request_access(way, thread, args).await,
        appdrop if appdrop::TOOLS.contains(&appdrop) => Box::pin(appdrop::call(way, thread, appdrop, args)).await,
        render if media_render::TOOLS.contains(&render) => Box::pin(media_render::call(way, thread, render, args)).await,
        forge if git_forge::TOOLS.contains(&forge) => Box::pin(git_forge::call(way, thread, forge, args)).await,
        outward_email_cal::OUTWARD_SEND_TOOL => Box::pin(outward_email_cal::send(way, thread, args)).await,
        live if subscriptions::TOOLS.contains(&live) => Box::pin(subscriptions::call(way, thread, live, args)).await,
        other => Err(format!("`{other}` is not an integration tool")),
    };
    match done {
        Ok(value) => (value.to_string(), None),
        Err(why) => (String::new(), Some(why)),
    }
}

fn text_arg<'a>(args: &'a Value, name: &str) -> Option<&'a str> {
    args.get(name).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty())
}

/// Why a thread whose runtime the record does not know uses nothing (a
/// sandbox whose provider is gone, a target not chosen yet): as skills and
/// MCP servers refuse it, under any scope.
pub const RUNTIME_UNKNOWN: &str = "where this thread runs is not known: it uses no integration until it runs on a machine, a sandbox or an Isolated VM the workspace knows";

/// The profiles of an integration `thread` may use where it runs, each
/// with its access (for one with no profiles, its whole use); none for a
/// runtime not known. A profile not listed here is invisible to it.
fn usable(store: &SqliteStore, thread: &ThreadId, integration: &str, profiles: &[IntegrationProfileRow], runtime: Option<&EffectiveRuntime>, now: pill_proto::Millis) -> Result<Vec<(Option<IntegrationProfileRow>, EffectiveIntegrationAccess)>, pill_record::StoreError> {
    if runtime.is_none() {
        return Ok(Vec::new());
    }
    let Some(row) = store.find::<Thread>(thread.as_str())? else { return Ok(Vec::new()) };
    let connections = store.all::<IntegrationConnectionRow>()?;
    Ok(ThreadUse::read(store, &row, &connections)?.usable(integration, profiles, runtime, now))
}

/// What a thread's use of every integration is resolved from
/// ([`pill_proto::resolve_integration_access`], as
/// `pill_record::resolve_integration_access_for_thread` resolves one),
/// read once: its opening and its list of tools ask of each integration
/// connected as every turn starts. Its Allow once grants are read by its own
/// index alone (`SqliteStore::integration_grants_of`), the rest from the
/// small integration tables: fit for the record's short readers.
struct ThreadUse<'a> {
    row: &'a Thread,
    reaching: pill_proto::Reaching,
    connections: &'a [IntegrationConnectionRow],
    policies: Vec<pill_proto::IntegrationAccessPolicy>,
    thread_grants: Vec<pill_proto::IntegrationThreadGrant>,
}

impl ThreadUse<'_> {
    /// `connections`: every connection the record keeps, as read already.
    fn read<'a>(store: &SqliteStore, row: &'a Thread, connections: &'a [IntegrationConnectionRow]) -> Result<ThreadUse<'a>, pill_record::StoreError> {
        Ok(ThreadUse { row, reaching: crate::reach::reaching(store, row)?, connections, policies: store.all()?, thread_grants: store.integration_grants_of(&row.id)? })
    }

    /// [`usable`], from these rows and the `profiles` given.
    fn usable(&self, integration: &str, profiles: &[IntegrationProfileRow], runtime: Option<&EffectiveRuntime>, now: pill_proto::Millis) -> Vec<(Option<IntegrationProfileRow>, EffectiveIntegrationAccess)> {
        if runtime.is_none() {
            return Vec::new();
        }
        let view = pill_proto::IntegrationAccessView { connections: self.connections, profiles, policies: &self.policies, thread_grants: &self.thread_grants };
        let work = pill_proto::IntegrationWork::thread(&self.reaching, self.row, runtime);
        let access = |profile: Option<&IntegrationProfileRow>| pill_proto::resolve_integration_access(&view, &work, integration, profile.map(|p| &p.id), now);
        let own: Vec<&IntegrationProfileRow> = profiles.iter().filter(|p| p.integration_id == integration).collect();
        if own.is_empty() {
            return access(None).map(|access| (None, access)).into_iter().collect();
        }
        own.into_iter().filter_map(|p| access(Some(p)).map(|access| (Some(p.clone()), access))).collect()
    }
}

/// The one a call names among the profiles it may use (by id, slug or
/// name, any case), or the only one. A profile that is not there and one
/// that is not this thread's get the same words: no other profile's name
/// is ever said.
fn pick<'a>(usable: &'a [(Option<IntegrationProfileRow>, EffectiveIntegrationAccess)], named: Option<&str>, integration: &str) -> Result<&'a (Option<IntegrationProfileRow>, EffectiveIntegrationAccess), String> {
    let slug = |(p, _): &(Option<IntegrationProfileRow>, EffectiveIntegrationAccess)| p.as_ref().map_or(DEFAULT_PROFILE.to_owned(), |p| p.slug.clone());
    match named {
        Some(named) => usable
            .iter()
            .find(|(p, _)| match p {
                Some(p) => p.id.as_str() == named || p.slug.eq_ignore_ascii_case(named) || p.name.eq_ignore_ascii_case(named),
                None => named.eq_ignore_ascii_case(DEFAULT_PROFILE),
            })
            .ok_or_else(|| format!("{integration} has no profile {named:?} this thread may use (not found, or not given to its place): `integration_catalog` lists those it may")),
        None => match usable {
            [] => Err(format!("this thread may not use {integration} here: ask the owner (`integration_request_access`)")),
            [one] => Ok(one),
            _ => Err(format!("name one of {integration}'s profiles (`profile`): {}", usable.iter().map(slug).collect::<Vec<_>>().join(", "))),
        },
    }
}

/// Why a thread that was given a use of an integration (the profile `named`,
/// else any) runs none of it: its grant, or the profile's own level, is
/// below every level offered, in the words of
/// [`pill_proto::integrations_exec::tier_allows_offered`]. The record gives
/// it nothing then, as it gives one with no grant, so it is read apart
/// ([`pill_record::integration_given_level_for_thread`]). None where it was
/// given none, or given one offered: no profile is spoken of to a thread
/// that was not given it.
#[allow(clippy::too_many_arguments)]
fn given_below_offered(store: &SqliteStore, thread: &ThreadId, integration: &str, profiles: &[IntegrationProfileRow], named: Option<&str>, runtime: &EffectiveRuntime, offered: &[CapabilityTier], now: pill_proto::Millis) -> Result<Option<String>, pill_record::StoreError> {
    let candidates: Vec<Option<&IntegrationProfileRow>> = if profiles.is_empty() { vec![None] } else { profiles.iter().map(Some).collect() };
    let asked = |p: Option<&IntegrationProfileRow>| match (named, p) {
        (None, _) => true,
        (Some(named), Some(p)) => p.id.as_str() == named || p.slug.eq_ignore_ascii_case(named) || p.name.eq_ignore_ascii_case(named),
        (Some(named), None) => named.eq_ignore_ascii_case(DEFAULT_PROFILE),
    };
    for p in candidates.into_iter().filter(|p| asked(*p)) {
        let Some(given) = pill_record::integration_given_level_for_thread(store, thread, integration, p.map(|p| &p.id), Some(runtime), now)? else { continue };
        if clamp_to_offered(offered, given).is_some() {
            continue;
        }
        // The profile's own level is what is below, not only its grant:
        // asking for more would not help.
        let own = p.map_or(CapabilityTier::Admin, |p| p.capability_tier);
        let granted = if clamp_to_offered(offered, own).is_none() { highest_offered_tier(offered) } else { given };
        return Ok(tier_allows_offered(&IntegrationTierRules::default(), offered, granted, own, &[]).err());
    }
    Ok(None)
}

/// `integration_exec`'s `stdin`: absent or null for none, else text of at
/// most [`EXEC_STDIN_MOST`] bytes. What it says when refused names only its
/// size, never what it holds.
pub fn exec_stdin(args: &Value) -> Result<Option<String>, String> {
    match args.get("stdin") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) if text.len() <= EXEC_STDIN_MOST => Ok(Some(text.clone())),
        Some(Value::String(text)) => Err(format!("`stdin` is {} bytes: at most {} KiB", text.len(), EXEC_STDIN_MOST / 1024)),
        Some(_) => Err("`stdin` is text".into()),
    }
}

/// `integration_exec`'s `output_file`: absent or null for none, else a
/// path [`crate::file_write::output_file_path_check`] passes.
pub fn exec_output_file(args: &Value) -> Result<Option<String>, String> {
    match args.get("output_file") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(path)) => crate::file_write::output_file_path_check(path).map(Some),
        Some(_) => Err("`output_file` is a path, as text".into()),
    }
}

/// `integration_exec`'s `output_kb` in bytes, where asked.
fn asked_output_bytes(args: &Value) -> Option<usize> {
    args.get("output_kb").and_then(Value::as_u64).map(|kb| usize::try_from(kb.saturating_mul(1024)).unwrap_or(usize::MAX))
}

/// How much of each stream comes back inline: `output_kb`, 1 to 1024 KiB,
/// 64 KiB when not asked.
pub fn exec_max_output_bytes(args: &Value) -> usize {
    asked_output_bytes(args).map_or(EXEC_OUTPUT_DEFAULT, |bytes| bytes.clamp(1024, EXEC_OUTPUT_ASKED_MOST))
}

/// How much standard output goes to an `output_file`: `output_kb`, up to
/// [`EXEC_OUTPUT_FILE_MOST`], all of it when not asked. From a machine that
/// gives back none past its answer (`streams` false), up to
/// [`EXEC_OUTPUT_FILE_INLINE_MOST`]: none where more was asked for, which it
/// would cut.
pub fn exec_output_file_bytes(args: &Value, streams: bool) -> Option<usize> {
    match asked_output_bytes(args).map(|bytes| bytes.clamp(1024, EXEC_OUTPUT_FILE_MOST)) {
        Some(bytes) => (streams || bytes <= EXEC_OUTPUT_FILE_INLINE_MOST).then_some(bytes),
        None if streams => Some(EXEC_OUTPUT_FILE_DEFAULT),
        None => Some(EXEC_OUTPUT_FILE_INLINE_MOST),
    }
}

/// What the answer of a run whose output was cut at `max_bytes` says of
/// seeing more, as `job_output` does: `output_kb`, which not every thread is
/// shown (`tools::cli_omitted`), where asking for more would give more.
/// `to_file`: for an `output_file`, whether the machine that ran it streams
/// one, as its cap was worked out ([`exec_output_file_bytes`]); none for a
/// run answered inline ([`exec_max_output_bytes`]). A run may have changed
/// something, so only one that reads is to be run again.
fn exec_cut_note(max_bytes: usize, to_file: Option<bool>) -> String {
    let kb = max_bytes / 1024;
    let (kept, most, of) = match to_file {
        // `output_kb` is its standard output's alone.
        Some(streams) => (format!("{kb} KB of stdout and {} KB of stderr", EXEC_OUTPUT_DEFAULT / 1024), if streams { EXEC_OUTPUT_FILE_MOST } else { EXEC_OUTPUT_FILE_INLINE_MOST }, " for more stdout"),
        None => (format!("{kb} KB per stream"), EXEC_OUTPUT_ASKED_MOST, ""),
    };
    let wider = if max_bytes < most { format!(", or with `output_kb` (up to {}){of}", most / 1024) } else { String::new() };
    format!("kept up to {kept}: if the command only reads, run it again narrower{wider}")
}

/// The bytes a run with `raw_stdout` gave back in its answer for its
/// `output_file`: none, more than an answer holds or than was asked
/// (`most`), or not base64 fails closed, nothing written.
fn output_file_bytes(out: &pill_proto::integrations_exec::IntegrationRunOutput, most: usize) -> Result<Vec<u8>, String> {
    use base64::Engine as _;
    let most = most.min(EXEC_OUTPUT_FILE_INLINE_MOST);
    let Some(encoded) = out.stdout_base64.as_deref() else { return Err("the machine gave back no bytes for `output_file`: update pill.dev on it, then retry".into()) };
    if encoded.len() > most.div_ceil(3) * 4 {
        return Err("the machine gave back more than `output_file` holds".into());
    }
    let raw = base64::engine::general_purpose::STANDARD.decode(encoded).map_err(|_| "the machine gave back bytes that are not base64: `output_file` was not written".to_owned())?;
    if raw.len() > most {
        return Err("the machine gave back more than `output_file` holds".into());
    }
    Ok(raw)
}

/// A run's output past what its answer holds, kept on the machine it ran on
/// ([`OutputSpool`]) for the hub to write to its `output_file` a piece at a
/// time: never held whole here, its token never said.
struct KeptOutput<'a> {
    files: &'a crate::files::Files,
    host: &'a NodeId,
    spool: OutputSpool,
}

impl KeptOutput<'_> {
    /// Written to `lease`'s file, whole or not at all: its size and SHA-256.
    /// `most`: what the run was asked for. `seen` is given its first
    /// [`EXEC_OUTPUT_MOST`] bytes, for what follows the run. Given up on, its
    /// stage is dropped where it lands and the output where it is kept.
    async fn write(&self, way: &WayIn, thread: &ThreadId, lease: &crate::file_write::OutputFileLease, most: usize, seen: Option<&mut Vec<u8>>) -> Result<(u64, String), String> {
        let (mut stage, mut released) = (None, false);
        let staged = match self.check(most) {
            Ok(()) => self.stage(lease, &mut stage, &mut released, seen).await,
            Err(why) => Err(why),
        };
        match (staged, stage) {
            (Ok(()), Some(stage)) => {
                self.files.writes().commit_output_file_stage(way, thread, lease, &stage).await?;
                Ok((self.spool.bytes, self.spool.sha256.clone()))
            }
            (staged, stage) => {
                let drop_stage = async {
                    if let Some(stage) = &stage {
                        self.files.writes().abort_output_file_stage(lease, stage).await;
                    }
                };
                let release = async {
                    if !released {
                        self.release().await;
                    }
                };
                tokio::join!(drop_stage, release);
                Err(staged.err().unwrap_or_else(|| "nothing was staged".into()))
            }
        }
    }

    /// Whether what the machine says of it can be so.
    fn check(&self, most: usize) -> Result<(), String> {
        let OutputSpool { token, bytes, sha256 } = &self.spool;
        if !output_spool_token_check(token) || *bytes == 0 || sha256.len() != 64 || !sha256.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
            return Err("the machine said nothing that can be read of a large output".into());
        }
        if *bytes > most.min(EXEC_OUTPUT_FILE_MOST) as u64 {
            return Err("the machine gave back more than `output_file` holds".into());
        }
        Ok(())
    }

    /// Every piece read and staged in turn. The last is staged only once all
    /// of them are what the machine said they were; `released` once they
    /// are, the machine having let go of it as it gave the last.
    async fn stage(&self, lease: &crate::file_write::OutputFileLease, stage: &mut Option<String>, released: &mut bool, mut seen: Option<&mut Vec<u8>>) -> Result<(), String> {
        use base64::Engine as _;
        use sha2::Digest as _;
        let size = self.spool.bytes;
        let mut hash = sha2::Sha256::new();
        let mut offset = 0;
        while offset < size {
            let want = EXEC_OUTPUT_PIECE_MOST.min(size - offset);
            let last = offset + want == size;
            let encoded = match self.piece(offset, want, last).await? {
                IntegrationResult::OutputPiece { offset: at, size: whole, base64 } if at == offset && whole == size => base64,
                IntegrationResult::Refused { reason } => return Err(reason),
                _ => return Err("the machine gave back something else than the rest of its output".into()),
            };
            // Held to its size before it is decoded.
            if encoded.len() as u64 > want.div_ceil(3) * 4 {
                return Err("the machine gave back more than was asked of its output".into());
            }
            let piece = base64::engine::general_purpose::STANDARD.decode(encoded).map_err(|_| "the machine gave back bytes that are not base64".to_owned())?;
            if piece.len() as u64 != want {
                return Err("the machine gave back only part of its output".into());
            }
            hash.update(&piece);
            if let Some(seen) = seen.as_deref_mut() {
                let room = EXEC_OUTPUT_MOST.saturating_sub(seen.len());
                seen.extend_from_slice(&piece[..piece.len().min(room)]);
            }
            let sha256 = last.then(|| hex(&hash.finalize_reset()));
            if let Some(found) = &sha256 {
                if *found != self.spool.sha256 {
                    return Err("the output read back is not the one the machine kept".into());
                }
                *released = true;
            }
            *stage = Some(self.files.writes().stage_output_chunk(lease, stage.as_deref(), offset, &piece, last, sha256.as_deref()).await?);
            offset += want;
        }
        Ok(())
    }

    /// One piece read. One before the last changes nothing there, so where
    /// its machine went away or did not answer it is asked for once more, the
    /// machine back within [`PIECE_RECONNECT_WAIT`]: a dropped connection
    /// costs no paid output. The last, let go of as it is given, is asked
    /// for once alone.
    async fn piece(&self, offset: u64, length: u64, last: bool) -> Result<IntegrationResult, String> {
        let op = IntegrationOp::ReadOutputPiece { token: self.spool.token.clone(), offset, length, release: last };
        if last {
            return self.files.integration(self.host, op, PIECE_WAIT).await;
        }
        match self.files.integration_read(self.host, op.clone(), PIECE_WAIT).await {
            Err(err) if err.is_transport() => {}
            answered => return answered.map_err(|err| err.into_message()),
        }
        let back = async {
            while self.files.integration_ready(self.host, &op).is_err() {
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
        };
        let _ = tokio::time::timeout(PIECE_RECONNECT_WAIT, back).await;
        self.files.integration_read(self.host, op, PIECE_WAIT).await.map_err(|err| err.into_message())
    }

    /// Has the machine let go of it now, best effort: it does by itself in a
    /// few minutes.
    async fn release(&self) {
        if output_spool_token_check(&self.spool.token) {
            let op = IntegrationOp::ReadOutputPiece { token: self.spool.token.clone(), offset: 0, length: 0, release: true };
            let _ = self.files.integration(self.host, op, RELEASE_WAIT).await;
        }
    }
}

/// What is said of a run whose `output_file` could not be written: that it
/// ran, and how it ended, so a step not safe to repeat is not run again
/// blind.
fn output_file_unwritten(program: &str, exit_code: Option<i32>, why: &str) -> String {
    match exit_code {
        Some(code) => format!("{program} ran (exit {code}) but `output_file` was not written: {why}"),
        None => format!("{program} ran (exited without a code) but `output_file` was not written: {why}"),
    }
}

/// `bytes`' SHA-256, lowercase hex.
fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::Digest as _;
    hex(&sha2::Sha256::digest(bytes))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Who a run is planned for: what [`exec_inner`] holds it to beside the
/// thread's access.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ExecFor {
    /// An agent's own `integration_exec`: on a hub that offers renders, a
    /// metered one runs only for a render it started
    /// ([`media_render::direct_check`]).
    Agent,
    /// A render the hub runs, estimated and carded already.
    MediaRender,
    /// Nothing runs: only where it would ([`exec_plan`]).
    Plan,
}

/// `integration_exec`: held to the thread's access, then run on the
/// machine that keeps it. A send as the member through a mail or calendar
/// integration is refused here before anything else
/// ([`outward_email_cal::exec_gate`]): it goes through an approved draft.
pub async fn exec(way: &WayIn, thread: &ThreadId, args: &Value) -> Result<Value, String> {
    exec_inner(way, thread, args, ExecFor::Agent, None).await
}

/// [`exec`] for a render `media_render_start` tracks: held to the same
/// access and checks, but not turned back to the render tools it came from.
pub(crate) async fn exec_for_media_render(way: &WayIn, thread: &ThreadId, args: &Value) -> Result<Value, String> {
    exec_inner(way, thread, args, ExecFor::MediaRender, None).await
}

/// Where `integration_exec` with `args` would run, held to the same access
/// and checks, without running anything: `{"proxied": bool}`, `true` when
/// its machine is not where the thread runs (a metered render's output
/// could not be read back, `media_render`).
pub async fn exec_plan(way: &WayIn, thread: &ThreadId, args: &Value) -> Result<Value, String> {
    exec_inner(way, thread, args, ExecFor::Plan, None).await
}

/// Whether a connected hosted (`remote_mcp`) integration has no sign-in to
/// use now, so no thread is given its MCP tools: on, one that signs in, and
/// none of its profiles (or, with none, its whole use) both found good and
/// signed in as the bridge reads it ([`crate::mcp_proxy::remote_ready`]).
fn hosted_signed_out(entry: &Entry, connection: Option<&IntegrationConnectionRow>, profiles: &[IntegrationProfileRow], tokens: &crate::remote_mcp::RemoteMcpTokenStore) -> bool {
    if entry.manifest.runtime.mode != RuntimeMode::RemoteMcp || !connection.is_some_and(|c| c.enabled) {
        return false;
    }
    let own: Vec<&IntegrationProfileRow> = profiles.iter().filter(|p| p.integration_id == entry.id).collect();
    if own.is_empty() {
        return hosted_signs_in(entry, None) && !crate::mcp_proxy::remote_ready(entry, None, Some(tokens));
    }
    own.into_iter().all(|p| hosted_signs_in(entry, p.provider.as_deref()) && !(p.auth_state.usable() && crate::mcp_proxy::remote_ready(entry, Some(p), Some(tokens))))
}

/// Whether a hosted server's way in is one to sign in by. One its manifest
/// no longer names is: it is signed in again before it is of use.
fn hosted_signs_in(entry: &Entry, provider: Option<&str>) -> bool {
    remote_mcp_auth(entry, provider).map_or(true, |auth| auth.signs_in)
}

/// Why `integration_exec` runs no MCP server: it is used through its MCP
/// tools, or, for a hosted one whose sign-in is not active, whose tools no
/// thread is given, what brings them back.
async fn mcp_not_run(way: &WayIn, entry: &Entry) -> String {
    if entry.manifest.runtime.mode == RuntimeMode::RemoteMcp {
        let read = way.record.read(|store| Ok((store.all::<IntegrationConnectionRow>()?, store.all::<IntegrationProfileRow>()?))).await;
        if let Ok((connections, profiles)) = read {
            let tokens = crate::remote_mcp::RemoteMcpTokenStore::new(way.keys.clone());
            if hosted_signed_out(entry, connections.iter().find(|c| c.integration_id == entry.id), &profiles, &tokens) {
                return format!("{} is a hosted MCP server (not a CLI program), and its sign-in is not active — reconnect it in Settings → Integrations so its MCP tools appear", entry.name());
            }
        }
    }
    format!("{} is an MCP server, not a program run once per call: use it through its MCP tools", entry.name())
}

/// [`exec`] of an argv the hub built itself from a draft the member
/// approved (`integration_outward_send`): every access check held as for
/// any call, then `claim` (the yes spent) awaited right before the machine
/// is sent the run, so a refusal never spends it.
pub(crate) async fn exec_claiming(way: &WayIn, thread: &ThreadId, args: &Value, claim: outward_email_cal::Claim<'_>) -> Result<Value, String> {
    exec_inner(way, thread, args, ExecFor::Agent, Some(claim)).await
}

/// What a thread's run of an integration uses: where it runs, the profile
/// and its access, and the connection (and whether other machines may reach
/// it).
struct RunAs {
    runtime: EffectiveRuntime,
    profile: Option<IntegrationProfileRow>,
    access: EffectiveIntegrationAccess,
    connection: (pill_proto::IntegrationConnectionId, Option<bool>),
}

/// What `thread` runs the integration `key` as, naming the profile `named`
/// or none: the one it may use, or why there is no such one. The one copy:
/// a run ([`exec_inner`]) and what is checked before it ([`run_profile`]).
fn run_as(store: &SqliteStore, thread: &ThreadId, key: &str, named: Option<&str>, offered: &[CapabilityTier], dev_clis: bool, now: pill_proto::Millis) -> Result<Result<RunAs, String>, pill_record::StoreError> {
    let Some(row) = store.find::<Thread>(thread.as_str())? else { return Ok(Err(format!("there is no thread {thread}"))) };
    let runtime = crate::access_policy::runtime_of(store, &row)?;
    let Some(runtime) = runtime else { return Ok(Err(RUNTIME_UNKNOWN.to_owned())) };
    let Some(connection) = store.all::<IntegrationConnectionRow>()?.into_iter().find(|c| c.integration_id == key) else {
        return Ok(Err(not_connected(key, dev_clis)));
    };
    let profiles: Vec<IntegrationProfileRow> = store.all::<IntegrationProfileRow>()?.into_iter().filter(|p| p.integration_id == key).collect();
    let usable = usable(store, thread, key, &profiles, Some(&runtime), now)?;
    // Picked among those the live manifest lets run, as the catalog
    // lists them: one held below every offered level never asks a
    // call to name a profile, nor is named. A lone one still falls
    // through, to be refused below in words.
    let live_usable: Vec<(Option<IntegrationProfileRow>, EffectiveIntegrationAccess)> = usable.iter().filter(|(p, access)| live(offered, p.as_ref(), access)).cloned().collect();
    let among = if live_usable.is_empty() { &usable } else { &live_usable };
    let picked = match pick(among, named, key) {
        // One of several to be named is asked for as it is; a use given
        // below every level offered is said to be that.
        Err(why) if usable.is_empty() || named.is_some() => Err(given_below_offered(store, thread, key, &profiles, named, &runtime, offered, now)?.unwrap_or(why)),
        picked => picked,
    };
    Ok(picked.map(|(profile, access)| RunAs { runtime, profile: profile.clone(), access: access.clone(), connection: (connection.id, connection.proxy_allowed) }))
}

/// The profile a run of `integration` by `thread` naming `named` would use
/// now ([`run_as`]); none where it has no profiles.
pub(crate) async fn run_profile(way: &WayIn, thread: &ThreadId, integration: &str, named: Option<&str>) -> Result<Option<IntegrationProfileRow>, String> {
    let offered = way.custom_plugins.for_agents().get(integration).ok_or_else(|| format!("no integration `{integration}` in the catalog: `integration_catalog` lists them"))?.offered_tiers();
    let (thread, key, named, dev_clis, now) = (thread.clone(), integration.to_owned(), named.map(str::to_owned), way.offers_feature(DEV_CLIS_SIGN_IN), way.clock.now());
    way.record.read(move |store| run_as(store, &thread, &key, named.as_deref(), &offered, dev_clis, now)).await.map_err(|err| err.to_string())?.map(|run| run.profile)
}

/// An approved draft's yes spent (`claim`) once its machine is `ready` for
/// the run: where either refuses, nothing was sent, and a pre-flight held
/// with it says so too.
pub(crate) async fn spend_when_ready(ready: Result<(), String>, claim: outward_email_cal::Claim<'_>, preflight: &mut Option<preflight::Guard>) -> Result<(), String> {
    let spent = match ready {
        Ok(()) => claim.await,
        Err(why) => Err(why),
    };
    spent.map_err(|why| preflight::refused_unsent(preflight, why))
}

async fn exec_inner(way: &WayIn, thread: &ThreadId, args: &Value, run_for: ExecFor, claim: Option<outward_email_cal::Claim<'_>>) -> Result<Value, String> {
    let integration = text_arg(args, "integration").ok_or("name the `integration`, by its id")?.to_lowercase();
    let argv: Vec<String> = match args.get("args") {
        Some(Value::Array(items)) => items.iter().map(|item| item.as_str().map(str::to_owned).ok_or("`args` is a list of strings")).collect::<Result<_, _>>()?,
        Some(Value::String(_)) => return Err("`args` is a list of words, never a command line: [\"pr\", \"list\"]".into()),
        None | Some(Value::Null) => Vec::new(),
        Some(_) => return Err("`args` is a list of strings".into()),
    };
    // A send as the member, on a thread's word alone: refused before
    // anything runs (NI-W5). The hub's own send of an approved draft
    // carries its claim instead. Where drafts are not offered, none is held.
    let drafts = way.offers_feature(outward_email_cal::OUTWARD_EMAIL_CAL_DRAFTS_FEATURE);
    if claim.is_none() && drafts {
        outward_email_cal::exec_gate(&integration, &argv)?;
    }
    let timeout_ms = match args.get("timeout_s").and_then(Value::as_u64) {
        Some(secs) => secs.saturating_mul(1_000).clamp(1_000, EXEC_TIMEOUT_MOST_MS),
        None => EXEC_TIMEOUT_DEFAULT_MS,
    };
    // Its standard output written to a file in the thread's own folder,
    // never inline: the path checked before anything else is looked at.
    let output_file = exec_output_file(args)?;
    // Its own standard input: never logged, never kept, never in an error.
    let stdin = exec_stdin(args)?;
    // An approved Inbox secret lease (NI-W4), checked for its shape now and
    // taken only once every other check passed, right before it runs.
    let secret_lease = vault_lease::exec_lease_arg(args)?;
    if secret_lease.is_some() && !way.offers_feature(vault_lease::FEATURE) {
        return Err(vault_lease::NOT_OFFERED.into());
    }
    // The built-ins and the owner's approved plugins: one in test is never run.
    let entry = way.custom_plugins.for_agents().get(&integration).ok_or_else(|| format!("no integration `{integration}` in the catalog: `integration_catalog` lists them"))?.clone();
    let entry = if drafts { entry } else { outward_email_cal::before_drafts(&entry).into_owned() };
    // An MCP server is used through its MCP tools, wherever its caller is:
    // said before any machine is looked for, as `plan_program` says it.
    if is_mcp(&entry) {
        return Err(mcp_not_run(way, &entry).await);
    }
    // A file outlives what a retention policy purges from the record:
    // refused before anything runs, the thread left untainted.
    if output_file.is_some() && entry.manifest.retention.is_some() {
        return Err("this integration bounds how long Pill keeps its data and cannot write stdout to `output_file`".into());
    }
    // A card's number never lands in a run's output, and so never in the
    // transcript: Stripe Link's `--include card` only with `--output-file`.
    stripe_link::include_card_check(&integration, &argv)?;
    let mut argv = argv;
    // `gh api /user` names its endpoint from the root, as `gh` reads it:
    // its one leading `/` goes before any level or path check reads it, and
    // nothing else does (a flag's value never; the path check unchanged).
    if integration == "github" {
        normalize_github_api_endpoint(&mut argv);
    }
    let named = text_arg(args, "profile").map(str::to_owned);
    let offered = entry.offered_tiers();
    let (id, key, dev_clis, now) = (thread.clone(), integration.clone(), way.offers_feature(DEV_CLIS_SIGN_IN), way.clock.now());
    let decided = way.record.read(move |store| run_as(store, &id, &key, named.as_deref(), &offered, dev_clis, now)).await.map_err(|err| err.to_string())??;
    let RunAs { runtime, profile, access, connection: (connection_id, owner_proxy) } = decided;
    // A run of an integration that bounds what Pill keeps of its data
    // taints the thread: what it writes to the record from now on is
    // tagged with it, and purged with it.
    if entry.manifest.retention.is_some() {
        // No bare name kept for it: a run is matched by what it was given
        // (its integration), never by `integration_exec` alone.
        way.transcripts.taint(thread, &integration, profile.as_ref().map(|p| &p.id), None, way.clock.now());
    }
    let own_tier = profile.as_ref().map_or(CapabilityTier::Admin, |p| p.capability_tier);
    let slug = profile.as_ref().map_or_else(|| DEFAULT_PROFILE.to_owned(), |p| p.slug.clone());
    let proxy_allowed = owner_proxy.unwrap_or_else(|| entry.proxy_allowed());
    let host = match hosting_node(&entry, proxy_allowed, &access, Some(&runtime)) {
        Ok(host) => host,
        // Its owner turned off Other machines and sandboxes, and this thread
        // is elsewhere (`#26009`): the owner is asked to turn it back on,
        // never a dead end.
        // Asked only where turning it back on would open something: a tool
        // from elsewhere runs held in its host's own sandbox (m2), an
        // offline one on Windows without its setup too.
        Err(_) if owner_proxy == Some(false) && hosting_node(&entry, true, &access, Some(&runtime)).is_ok_and(|host| way.files.get().is_some_and(|files| files.lets_tool_in(&host, runs_offline(&entry.manifest)))) => {
            return ask_to_reach(way, thread, &entry, &connection_id).await;
        }
        Err(why) => return Err(why),
    };
    // A caller not on the host is contained there (`proxied`), and runs no
    // higher than the manifest lets a call from elsewhere
    // (`runtime.proxy_max_tier`): its grant held down before any level's
    // rules are read.
    let proxied = runtime != EffectiveRuntime::Node { node: host.clone() };
    if run_for == ExecFor::Plan {
        return Ok(json!({ "proxied": proxied }));
    }
    let granted = proxy_granted(&entry, access.capability_tier, proxied);
    // The blocked flags that hold at the level it runs at, here and on the
    // node: a level's own (Stripe Link's read-only `--include`) too.
    let tier = effective_tier(&entry, granted).unwrap_or(granted);
    let mut run = plan_profile(&entry, profile.as_ref(), plan_run_for_tier(&entry, &slug, tier, &argv)?)?;
    // Held to the live manifest's levels too: a connection kept before the
    // record kept them, and a legacy grant past them, run no higher.
    tier_allows_offered(&entry.tier_rules(), &entry.offered_tiers(), granted, own_tier, &argv).map_err(|why| proxy_clamp_said(&entry, access.capability_tier, granted, why))?;
    // A metered render is tracked, estimated and carded, never run from
    // here: said only to a thread that may run it (one not connected or
    // below its level is told that above), before anything is sent or spent.
    if run_for == ExecFor::Agent && way.offers_feature(media_render::FEATURE) {
        media_render::direct_check(way, thread, &integration, &entry.tier_rules(), &argv)?;
    }
    // A call its profile's bound value fills, refused here when the
    // profile has none yet (the node refuses it again).
    bound_args(&run, &argv)?;
    // A read-only profile holds its calls to read-only whatever the grant:
    // no `stdin` either, unless the manifest lets a read-only call pipe it.
    if own_tier == CapabilityTier::ReadOnly && !entry.manifest.runtime.allow_read_only_stdin() {
        run.disallow_stdin = true;
    }
    // Refused here, before the call leaves the hub (the node refuses it
    // again), saying why a call from elsewhere ran at read-only.
    stdin_check(&entry, &run, stdin.as_deref()).map_err(|why| proxy_clamp_said(&entry, access.capability_tier, granted, why))?;
    run.proxied = proxied;
    // The machine itself, paired and not revoked: never left to a runtime
    // scope of `All` to turn a revoked one away.
    let asked = host.clone();
    let hosting = way.record.read(move |store| Ok(store.find::<pill_proto::Node>(asked.as_str())?.filter(|row| !row.revoked))).await.map_err(|err| err.to_string())?;
    // Refused here, before the call leaves the hub, and again on the node:
    // a drive-relative path or a bare `%NAME%` where it is Windows.
    proxied_path_check_for_os(&run, hosting.as_ref().map(|node| node.os.as_str()))?;
    // A `gh` subcommand that always spawns the host's blocked `git`, said
    // with the way that works from elsewhere, before the round trip.
    proxied_github_git_check(&run)?;
    if hosting.is_none() {
        return Err(format!("the machine that keeps {} is no longer paired: the owner picks another in Settings, Integrations", entry.name()));
    }
    // `output_file`: the host gives back bytes, as many as are asked for,
    // and the file is the thread's to write where it lands (its version
    // read, its lease minted), all before the program runs: nothing runs
    // when any fails.
    // `streams`: whether that machine gives back a large one, read once, for
    // the cap here and for what is said of a cut one after the run.
    let (output_lease, max_output_bytes, streams) = match &output_file {
        Some(path) => {
            let files = way.files().ok_or("the hub is still starting: retry")?;
            if !files.runs_integration_exec_output_file(&host) {
                return Err(format!("{} runs a pill.dev from before integration output files: update pill.dev on that machine, then retry", files.name_of(&host)));
            }
            let streams = files.streams_integration_exec_output_file(&host);
            let Some(most) = exec_output_file_bytes(args, streams) else {
                return Err(crate::files::large_output_refused(&files.name_of(&host)));
            };
            (Some(files.writes().output_file_lease(way, thread, path).await?), most, Some(streams))
        }
        None => (None, exec_max_output_bytes(args), None),
    };
    // A sign-in the hub keeps for the program (`oauth_pkce`): renewed and
    // handed to the machine before the call, never after it fails.
    if let Some(row) = profile.as_ref() {
        oauth_pkce::ensure_fresh(way, &entry, row, &host).await?;
    }
    let files = way.files().ok_or("the hub is still starting: retry")?;
    // A cloud browser whose live view the hub wants: its machine looks it
    // up after the run.
    let mut grace = ANSWER_GRACE;
    if integration == sessions::AGENT_BROWSER {
        if let Some(supervised) = way.sessions.get() {
            run.resolve_browser_use_live_view = Box::pin(supervised.needs_agent_browser_live_view(thread, profile.as_ref(), &host, &argv)).await;
        }
    }
    let live_view = run.resolve_browser_use_live_view;
    if live_view {
        grace += LIVE_VIEW_GRACE;
    }
    // Named in what is said of a run whose output could not be written.
    let program = run.program.clone();
    let ephemeral_secrets = std::collections::BTreeMap::new();
    let mut op = match &output_lease {
        Some(_) => IntegrationOp::Exec { run, timeout_ms, max_output_bytes: max_output_bytes.min(EXEC_OUTPUT_FILE_MOST), stdin, raw_stdout: true, ephemeral_secrets },
        None => IntegrationOp::Exec { run, timeout_ms, max_output_bytes: max_output_bytes.min(EXEC_OUTPUT_MOST), stdin, raw_stdout: false, ephemeral_secrets },
    };
    // NI-W6: whether this run waits on a member's pre-flight yes. One that
    // does takes no lease (it signs in as its profile alone, and a leased
    // variable could turn it elsewhere after the yes), and its machine is
    // there and may be sent it: all said before a lease or a yes is spent.
    let gate = preflight::classify_cli(&integration, &argv);
    if let preflight::Gate::Held(need) = &gate {
        if secret_lease.is_some() {
            return Err(format!("{} `{}` takes no secret lease: it signs in as its profile alone", need.integration, need.op));
        }
        if !way.outbox.connected(&host) {
            return Err(format!("{} is away: nothing was run and no approval was used. Retry once it is back.", files.name_of(&host)));
        }
        files.integration_gates(&host, &op)?;
    }
    // The lease, last: whether its machine may be sent this run at all, then
    // its thread, integration, host, variable and machine checked before the
    // one-shot lease is taken, its value given to this run's environment
    // alone. Never a vault's own run: a vault is read for a lease by the hub
    // alone.
    let mut leased_env: Option<String> = None;
    if let Some(asked) = &secret_lease {
        if pill_proto::integrations_exec::VaultKind::of_integration(&integration).is_some() {
            return Err(format!("{} is read for a lease by the hub alone: a lease is given to the run that uses it", entry.name()));
        }
        files.integration_gates(&host, &op)?;
        if let IntegrationOp::Exec { run, ephemeral_secrets, .. } = &mut op {
            let (env, value) = vault_lease::lease_for_exec(way, thread, asked, &integration, run, &host).await?;
            leased_env = Some(env.clone());
            ephemeral_secrets.insert(env, value);
        }
    }
    // NI-W6: a live financial change waits on a member's pre-flight yes,
    // used once and told to the record as used before the program runs;
    // none fails closed, nothing run. The hub's own checks are behind it,
    // its machine connected and able to run this (above) among them, so a
    // call refused by one never spends a yes. A machine that drops between
    // that check and the send still ends as outcome unknown.
    // However it ends from here (ran, refused, timed out, dropped), its
    // outward action says how ([`preflight::Guard`]).
    let mut preflight = match gate {
        preflight::Gate::Held(need) => Some(preflight::Guard::new(&way.record, preflight::claim(&way.record, thread, need, profile.as_ref().map(|p| &p.id), preflight::Call::Cli(&argv)).await?)),
        preflight::Gate::Pass => None,
    };
    // An approved draft's yes, spent only now: after every check, its
    // machine there and able to run it, right before it is sent the run.
    let claimed = claim.is_some();
    if let Some(claim) = claim {
        spend_when_ready(files.integration_ready(&host, &op), claim, &mut preflight).await?;
    }
    // Lost on the way (a timeout, the machine gone): it may have run, so the
    // guard keeps its outcome unknown.
    let result = files.integration(&host, op, Duration::from_millis(timeout_ms) + grace).await?;
    oauth_pkce::missed(way, &host, &result);
    if matches!(&result, IntegrationResult::Refused { reason } if !refused_after_start(reason)) {
        // The machine refused it before it ran. One refused once its
        // program had started (it ran out of time, its output could not be
        // given back) may have gone through: its outcome stays unknown.
        preflight::mark(&mut preflight, preflight::Ended::NotSent);
    }
    match result {
        // `out.live_view_url` is for the sessions' memory alone: `answer`
        // below names each field it says, and never that one.
        IntegrationResult::Ran(mut out) => {
            // `output_file`: written whatever its exit code (a failing run's
            // output is its own to read), never inline. The run happened
            // either way, so what follows a run (a spend request kept, a
            // cloud browser supervised) runs even when the file could not
            // be written; only then is that said, with how the run ended.
            let mut unwritten: Option<String> = None;
            // Taken out here, so nothing that follows ever sees its token.
            let spool = out.stdout_spool.take();
            // Why its machine lost a large output, where it did.
            let lost = out.stdout_spool_error.take();
            // A web deploy is read and kept only where the hub offers it (NI-W1).
            let web_deploys = web_deploy::is_provider(&integration) && way.offers_feature(web_deploy::FEATURE);
            let mut answer = match &output_lease {
                Some(lease) => {
                    // A view of the bytes for the hooks alone, never said
                    // back, and made only for those that read it.
                    let needs_hook_stdout = integration == stripe_link::INTEGRATION || integration == sessions::AGENT_BROWSER || (web_deploys && web_deploy::reads_output(&integration, &argv)) || preflight.is_some();
                    let inline = out.stdout_base64.is_some();
                    let written = match spool {
                        // Past what its answer holds: read from its machine
                        // and written a piece at a time.
                        Some(spool) => {
                            let kept = KeptOutput { files, host: &host, spool };
                            if inline {
                                out.stdout_base64 = None;
                                kept.release().await;
                                Err("the machine gave back its output twice over".to_owned())
                            } else {
                                let mut seen = Vec::new();
                                let written = Box::pin(kept.write(way, thread, lease, max_output_bytes, needs_hook_stdout.then_some(&mut seen))).await;
                                out.stdout = String::from_utf8_lossy(&seen).into_owned();
                                written
                            }
                        }
                        // It ran, and nothing it printed is left to write.
                        None if lost.is_some() => {
                            out.stdout_base64 = None;
                            Err(format!("its output was not kept on the machine it ran on: {}", lost.unwrap_or_default()))
                        }
                        None => {
                            let raw = output_file_bytes(&out, max_output_bytes);
                            if let (true, Ok(raw)) = (needs_hook_stdout, &raw) {
                                out.stdout = String::from_utf8_lossy(raw).into_owned();
                            }
                            out.stdout_base64 = None;
                            match &raw {
                                Ok(raw) => files.writes().write_output_file(way, thread, lease, raw).await.map(|()| (raw.len() as u64, sha256_hex(raw))),
                                Err(why) => Err(why.clone()),
                            }
                        }
                    };
                    match written {
                        Ok((bytes, sha256)) => json!({
                            "integration": integration,
                            "profile": profile.as_ref().map(|p| p.slug.clone()),
                            "exit_code": out.exit_code,
                            "output_file": lease.path(),
                            "bytes": bytes,
                            "sha256": sha256,
                            "stderr": out.stderr,
                            "truncated": out.truncated,
                            "duration_ms": out.duration_ms,
                        }),
                        Err(why) => {
                            unwritten = Some(why);
                            json!({})
                        }
                    }
                }
                None => json!({
                    "integration": integration,
                    "profile": profile.as_ref().map(|p| p.slug.clone()),
                    "exit_code": out.exit_code,
                    "stdout": out.stdout,
                    "stderr": out.stderr,
                    "truncated": out.truncated,
                    "duration_ms": out.duration_ms,
                }),
            };
            if out.truncated {
                answer["note"] = json!(exec_cut_note(max_output_bytes, streams));
            }
            // One that spawned `git` only at run time (`gh repo sync` with
            // no repo, `gh repo fork --clone`): its output as it was, and
            // the way that works from elsewhere beside it.
            if proxied && integration == "github" && out.exit_code != Some(0) && github_git_blocked_stderr(&out.stderr) {
                answer["hint"] = json!(GITHUB_GIT_BLOCKED_HINT);
            }
            if let Some(env) = &leased_env {
                answer["secret_lease_env"] = json!(env);
            }
            // A Stripe Link spend request kept as an outward action and,
            // waiting on the member, an Inbox ask that settles by itself.
            if integration == stripe_link::INTEGRATION {
                let extra = Box::pin(stripe_link::after_exec(way, thread, profile.as_ref(), &host, &argv, &out)).await;
                if let Some(map) = answer.as_object_mut() {
                    map.extend(extra);
                }
            }
            // A web deploy, promotion or rollback kept as its release card (NI-W1).
            if web_deploys {
                let extra = Box::pin(web_deploy::after_exec(way, thread, profile.as_ref(), &integration, &argv, &out)).await;
                if let Some(map) = answer.as_object_mut() {
                    map.extend(extra);
                }
            }
            // A Browser Use cloud browser kept, touched or ended (NI-P4); a
            // local run is never kept.
            if integration == sessions::AGENT_BROWSER {
                if let Some(supervised) = way.sessions.get() {
                    Box::pin(supervised.agent_browser_ran(thread, profile.as_ref(), &host, &argv, live_view, &out)).await;
                }
            }
            // A held run's outward action brought up to date with the
            // provider's ids and how it ended (NI-W6).
            if let Some(guard) = preflight.take() {
                let extracted = preflight::extract(&out.stdout);
                let ended = match out.exit_code {
                    Some(0) => preflight::Ended::Done,
                    // Killed by a timeout (or a signal): it may have gone through.
                    Some(124 | 137 | 143) | None => preflight::Ended::Unknown,
                    Some(_) => preflight::failure_ended(&format!("{}\n{}", out.stderr, out.stdout)),
                };
                if let Some(oac) = guard.finish(&extracted, ended).await {
                    answer["outward_action_id"] = json!(oac);
                }
            }
            if let Some(why) = unwritten {
                return Err(output_file_unwritten(&program, out.exit_code, &why));
            }
            Ok(answer)
        }
        // A refusal of the hub's own send is told from a lost answer
        // (`outward_email_cal::send_via`).
        IntegrationResult::Refused { reason } if claimed => Ok(json!({ "refused": reason })),
        IntegrationResult::Refused { reason } => Err(reason),
        other => Err(format!("the machine answered something else: {}", kind(&other))),
    }
}

fn kind(result: &IntegrationResult) -> &'static str {
    match result {
        IntegrationResult::Ran(_) => "a run",
        IntegrationResult::Probed { .. } => "a probe",
        IntegrationResult::PairStarted { .. } => "a pairing link",
        IntegrationResult::PairStatus(_) => "a pairing status",
        IntegrationResult::PairTested { .. } => "a pairing test",
        IntegrationResult::PairRevoked { .. } => "a revoked pairing",
        IntegrationResult::PairCancelled { .. } => "a cancelled setup",
        IntegrationResult::StoreOpened { .. } => "a store page opened",
        IntegrationResult::HostChecked { .. } => "a host check",
        IntegrationResult::LocalPermissionAsked { .. } => "a permission asked for",
        IntegrationResult::PrivacyPaneOpened { .. } => "a settings pane opened",
        IntegrationResult::Installed { .. } => "an install",
        IntegrationResult::SecretsStatus { .. } => "a profile's kept secrets",
        IntegrationResult::SecretsSaved { .. } => "secrets kept",
        IntegrationResult::SecretImported { .. } => "a secret read on its machine",
        IntegrationResult::LocalSigninDetected { .. } => "a sign-in looked for",
        IntegrationResult::LocalSigninAdopted { .. } => "a sign-in on its machine used",
        IntegrationResult::LocalSigninCancelled { .. } => "a sign-in on its machine canceled",
        IntegrationResult::SecretsCleared { .. } => "secrets forgotten",
        IntegrationResult::ProfileWiped { .. } => "a profile wiped",
        IntegrationResult::ThreadSessionsPurged { .. } => "threads' sessions purged",
        IntegrationResult::TriggerStateCleared { .. } => "a trigger's state forgotten",
        IntegrationResult::PluginChecked { .. } => "a plugin's file",
        IntegrationResult::GitToken { .. } => "a Git token",
        IntegrationResult::VaultUnlocked { .. } => "a vault opened",
        IntegrationResult::VaultItem { .. } => "a vault item",
        IntegrationResult::VaultLocked => "a vault locked",
        IntegrationResult::OutputPiece { .. } => "a piece of an output",
        IntegrationResult::OwnerStepStarted { .. } => "a sign-in session started",
        IntegrationResult::OwnerStepEvents { .. } => "a sign-in session's output",
        IntegrationResult::OwnerStepCancelled { .. } => "a sign-in session called off",
        IntegrationResult::OwnerStepInputAccepted { .. } => "a sign-in session's answer taken",
        IntegrationResult::AppDropInspected(_) => "an AppDrop build read",
        IntegrationResult::AppDropUploaded { .. } => "an AppDrop build uploaded",
        IntegrationResult::Refused { .. } => "a refusal",
        IntegrationResult::Unknown => "an answer it does not know",
    }
}

/// Whether a use the record resolved still runs under the live manifest's
/// levels: neither its grant nor its profile's own tier (profileless:
/// `admin`) is below every one offered.
fn live(offered: &[CapabilityTier], profile: Option<&IntegrationProfileRow>, access: &EffectiveIntegrationAccess) -> bool {
    let own = profile.map_or(CapabilityTier::Admin, |p| p.capability_tier);
    clamp_to_offered(offered, access.capability_tier).is_some() && clamp_to_offered(offered, own).is_some()
}

/// The level a thread at `runtime` uses one of an integration's profiles
/// at, said as it runs: a CLI as `exec` holds it, an MCP server as
/// `crate::mcp_proxy`'s `bridged` lists its tools. None where the thread
/// may not use it from there (`remote_ok`: [`reach_allowed`]), or where the
/// grant or the profile is below every level the manifest offers.
fn described_tier(entry: &Entry, remote_ok: bool, offered: &[CapabilityTier], profile: Option<&IntegrationProfileRow>, access: &EffectiveIntegrationAccess, runtime: Option<&EffectiveRuntime>) -> Option<CapabilityTier> {
    // A thread whose runtime is not known uses nothing.
    runtime?;
    let proxied = match entry.manifest.runtime.mode {
        // Called by the hub, never by a machine: no host to be on, and
        // held as a call from elsewhere wherever its caller is.
        RuntimeMode::RemoteMcp => true,
        // A `stdio_mcp` server runs only on a machine that keeps it.
        RuntimeMode::StdioMcp if access.node_id.is_none() => return None,
        RuntimeMode::StdioMcp | RuntimeMode::Cli => {
            let host = hosting_node(entry, remote_ok, access, runtime).ok()?;
            runtime != Some(&EffectiveRuntime::Node { node: host })
        }
    };
    // Within the manifest's levels, and not at all where the grant or the
    // profile is below them.
    if !live(offered, profile, access) {
        return None;
    }
    // From another machine, no higher than `runtime.proxy_max_tier`.
    clamp_to_offered(offered, proxy_granted(entry, access.capability_tier, proxied))
}

/// Each profile a thread may use (`uses`: [`usable`]) with the level it uses
/// it at ([`described_tier`]), without those it may not use from there.
fn described_tiers(entry: &Entry, remote_ok: bool, uses: Vec<(Option<IntegrationProfileRow>, EffectiveIntegrationAccess)>, runtime: Option<&EffectiveRuntime>) -> Vec<(Option<IntegrationProfileRow>, CapabilityTier)> {
    let offered = entry.offered_tiers();
    uses.into_iter()
        .filter_map(|(p, access)| {
            let tier = described_tier(entry, remote_ok, &offered, p.as_ref(), &access, runtime)?;
            Some((p, tier))
        })
        .collect()
}

/// Whether a command-line integration can be used by someone, as
/// [`described`] says it: on, and kept with no profiles (used as a whole) or
/// with one signed in ([`pill_proto::ProfileAuthState::usable`]). Never asked
/// of a hosted MCP server, whose sign-in the hub's key store says.
fn is_connected(integration: &str, connection: Option<&IntegrationConnectionRow>, profiles: &[IntegrationProfileRow]) -> bool {
    let mut kept = profiles.iter().filter(|p| p.integration_id == integration).peekable();
    connection.is_some_and(|c| c.enabled) && (kept.peek().is_none() || kept.any(|p| p.auth_state.usable()))
}

/// What a thread is told of one integration: what it is, whether it is
/// connected, and the profiles it may use from where it runs. A tool its
/// owner turned off for other machines is usable only by a thread on the
/// machine that keeps it; a hosted MCP server, by a thread anywhere; a thread
/// whose runtime is not known uses none.
///
/// Connected only once it can be used by someone: on, and kept with no
/// profiles (used as a whole) or with one signed in
/// ([`pill_proto::ProfileAuthState::usable`]). One on whose profiles are
/// none of them signed in is not connected, and says why (`state`):
/// `not_checked` (one is not checked yet: just added, or moved to another
/// machine or way in) or `not_ready` (each is signed out, locked, missing
/// its program or a permission).
///
/// A hosted MCP server's sign-in is read from the hub's key store (`tokens`)
/// as the bridge that gives its tools reads it
/// ([`crate::mcp_proxy::remote_ready`]), never from its last check alone: one
/// whose sign-in is not kept is signed out here too, whatever its row says.
#[allow(clippy::too_many_arguments)]
pub fn described(store: &SqliteStore, entry: &Entry, thread: &ThreadId, runtime: Option<&EffectiveRuntime>, connections: &[IntegrationConnectionRow], profiles: &[IntegrationProfileRow], tokens: Option<&crate::remote_mcp::RemoteMcpTokenStore>, now: pill_proto::Millis) -> Result<Value, pill_record::StoreError> {
    let connection = connections.iter().find(|c| c.integration_id == entry.id);
    let on = connection.is_some_and(|c| c.enabled);
    let mut kept = profiles.iter().filter(|p| p.integration_id == entry.id).peekable();
    let none_kept = kept.peek().is_none();
    let ready = |p: Option<&IntegrationProfileRow>| !on || entry.manifest.runtime.mode != RuntimeMode::RemoteMcp || crate::mcp_proxy::remote_ready(entry, p, tokens);
    let mut unchecked = false;
    let mut signed_in: Vec<&pill_proto::IntegrationProfileId> = Vec::new();
    let mut states = Vec::new();
    for p in kept {
        let state = if p.auth_state.usable() && !ready(Some(p)) { pill_proto::ProfileAuthState::Expired } else { p.auth_state };
        if state.usable() {
            signed_in.push(&p.id);
        }
        unchecked |= state == pill_proto::ProfileAuthState::Unchecked;
        states.push(state);
    }
    let connected = on && if none_kept { ready(None) } else { !signed_in.is_empty() };
    let remote_ok = reach_allowed(entry, connection);
    let mut listed = Vec::new();
    if connected {
        let mut uses = usable(store, thread, &entry.id, profiles, runtime, now)?;
        uses.retain(|(p, _)| p.as_ref().is_none_or(|p| signed_in.contains(&&p.id)));
        for (p, tier) in described_tiers(entry, remote_ok, uses, runtime) {
            listed.push(match p {
                Some(p) => json!({ "profile": p.slug, "name": p.name, "tier": tier.as_str() }),
                None => json!({ "profile": DEFAULT_PROFILE, "tier": tier.as_str() }),
            });
        }
    }
    let mut said = json!({
        "id": entry.id,
        "name": entry.name(),
        "summary": entry.summary(),
        "connected": connected,
        "usable": listed,
        "remote_ok": remote_ok,
    });
    if on && !connected {
        said["state"] = json!(if unchecked { "not_checked" } else { "not_ready" });
        if !unchecked {
            said["blocked"] = json!(blocked_by(&states));
        }
    }
    Ok(said)
}

/// Where a thread's next turn runs, before it is placed: what the record
/// says of it now (`access_policy::runtime_of`), else what its target will
/// make of it. An opening is built before `hub.turn_started` marks the turn
/// placed, and the record clears that mark as each turn ends, so a thread
/// in a cloud sandbox, or one that inherits where it runs, is on no known
/// runtime then. Resolved so, its first opening and every later one say the
/// same of its integrations, and its cached prompt holds.
///
/// A thread its own target takes off the machine it lives on (Thread
/// Mobility) is read by that target, as `runner::context::runs_in_sandbox`
/// reads it. One on a machine that is gone, or whose running turn's
/// provider is, has none: it uses no integration. Which provider of several
/// is named changes nothing a thread may use (a scope holds `sandboxes`,
/// never one provider), so a failover to the next says the same.
///
/// A sandbox its row still names for the work its last turn left running
/// there (`Thread::holds_work`) says where that work runs, never where the
/// next turn will: until that one is placed (`Thread::turn_unsaid`) its
/// target decides, as `runs_in_sandbox` has it.
///
/// A target is read as `targets::place_classified` places it: a sandbox
/// only of a provider whose reach covers the work, and one that runs jobs
/// alone only where the target names it, never for `sandbox:auto` or a list.
/// With no target, only a place that names its machine says where it runs:
/// the runner puts any other on whichever machine is least busy, so it is on
/// none until then, and is told what it may run there once placed. Never a
/// contact's conversation, which uses no integration.
///
/// For what a thread is told and listed alone. What runs a tool
/// ([`exec`]) holds the call to `runtime_of` itself.
pub fn effective_runtime_for_opening(store: &SqliteStore, row: &Thread) -> Result<Option<EffectiveRuntime>, pill_record::StoreError> {
    use pill_proto::targets::{leaves_node, provider_covers, thread_candidates_for, ExecTarget};
    if row.contact_conversation() {
        return Ok(None);
    }
    let known = |runtime: EffectiveRuntime| crate::access_policy::known_runtime(store, &runtime);
    let left_there = row.turn_in_sandbox && (row.turn_unsaid || (row.holds_work && row.state != pill_proto::ThreadState::Running));
    let next = left_there.then(|| Thread { turn_in_sandbox: false, turn_sandbox_provider: None, ..row.clone() });
    let row = next.as_ref().unwrap_or(row);
    let moving = match (&row.target, &row.node) {
        (Some(target), Some(on)) => leaves_node(target, on, store.find::<pill_proto::Node>(on.as_str())?.and_then(|node| node.sandbox).as_ref()),
        _ => false,
    };
    if !moving {
        let now = crate::access_policy::runtime_of(store, row)?;
        let placed = row.node.is_some() || (row.turn_in_sandbox && row.turn_sandbox_provider.is_some());
        if now.is_some() || placed {
            return Ok(now);
        }
    }
    let Some(workspace) = store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)? else { return Ok(None) };
    let project = match &row.project {
        Some(project) => store.find::<pill_proto::Project>(project.as_str())?,
        None => None,
    };
    let target = crate::targets::effective_of(store, row, project.as_ref().and_then(|p| p.target.as_ref()), workspace.default_target.as_ref())?;
    match target {
        Some(ExecTarget::Vm { node }) => known(EffectiveRuntime::Vm { host_node: node }),
        Some(ExecTarget::Node { node }) => known(EffectiveRuntime::Node { node }),
        // The first that runs threads and covers the work; else, for one
        // named alone, a provider that runs jobs alone, whose pool's node
        // (that provider's sandbox too) the turn is put on. No pool sandbox
        // has a place of its own, so none reaches sealed work.
        Some(target) => {
            let (providers, reaching) = (&workspace.sandbox_providers, crate::reach::reaching(store, row)?);
            let pool = |p: &&pill_proto::SandboxProvider| matches!(&target, ExecTarget::Sandbox { provider } if provider == &p.id) && !p.supports_threads() && !reaching.sealed() && provider_covers(Some(&reaching), p);
            let first = thread_candidates_for(&target, providers, false, Some(&reaching)).into_iter().next().or_else(|| providers.iter().find(pool));
            first.map_or(Ok(None), |provider| known(EffectiveRuntime::Sandbox { provider: provider.id.clone() }))
        }
        None => {
            let place = match &row.place {
                Some(place) => store.find::<pill_proto::Place>(place.as_str())?.and_then(|place| place.node),
                None => None,
            };
            place.map_or(Ok(None), |node| known(EffectiveRuntime::Node { node }))
        }
    }
}

/// A command-line integration a thread may run now through [`EXEC_TOOL`],
/// for its opening ([`usable_clis`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsableCli {
    /// The catalog's id, as `integration_exec` takes it.
    pub id: String,
    pub name: String,
    /// The program a person would type (`gh`).
    pub program: String,
    pub summary: String,
    /// The profiles it may use, by slug, each with the level it uses it at;
    /// [`DEFAULT_PROFILE`] alone for one kept with none.
    pub profiles: Vec<(String, CapabilityTier)>,
}

/// The command-line integrations (built-ins and the owner's approved
/// plugins, `catalog`) a thread may run where its turn runs
/// ([`effective_runtime_for_opening`]), exactly those `integration_catalog`
/// calls usable by it ([`described`]): never one this hub holds back
/// ([`ToldOf::withholds`], though connected before), an MCP server
/// (its tools are the thread's already), one off or with no profile signed
/// in, one its work or runtime is not let use, nor a profile it is not
/// given. By name, then id, each one's profiles by slug: nothing said of
/// them moves with a check that finds them as they were. What the clock
/// alone ends goes as it ends: an Allow once past its day, a vault past the
/// time it was opened until.
pub fn usable_clis(store: &SqliteStore, row: &Thread, catalog: &dyn ToldOf, now: pill_proto::Millis) -> Result<Vec<UsableCli>, pill_record::StoreError> {
    let mut found = usable_clis_up_to(store, row, catalog, now, usize::MAX)?;
    found.sort_by_cached_key(|cli| (cli.name.to_lowercase(), cli.id.clone()));
    Ok(found)
}

/// Whether a thread may run any command-line integration ([`usable_clis`]),
/// read no further than the first.
pub fn has_usable_cli(store: &SqliteStore, row: &Thread, catalog: &dyn ToldOf, now: pill_proto::Millis) -> Result<bool, pill_record::StoreError> {
    Ok(!usable_clis_up_to(store, row, catalog, now, 1)?.is_empty())
}

/// The first `most` of [`usable_clis`] found, in no order it promises. A
/// workspace with none on reads its connections alone, and one with none
/// signed in its profiles besides: never where the thread runs, nor what
/// it is given.
fn usable_clis_up_to(store: &SqliteStore, row: &Thread, catalog: &dyn ToldOf, now: pill_proto::Millis, most: usize) -> Result<Vec<UsableCli>, pill_record::StoreError> {
    if row.contact_conversation() {
        return Ok(Vec::new());
    }
    let is_cli = |entry: &&Entry| entry.manifest.runtime.mode == RuntimeMode::Cli && !catalog.withholds(&entry.id);
    let connections = store.all::<IntegrationConnectionRow>()?;
    let mut on: Vec<(&IntegrationConnectionRow, &Entry)> = connections.iter().filter(|c| c.enabled).filter_map(|c| Some((c, catalog.catalog().get(&c.integration_id).filter(is_cli)?))).collect();
    if on.is_empty() {
        return Ok(Vec::new());
    }
    let profiles = store.all::<IntegrationProfileRow>()?;
    on.retain(|(connection, entry)| is_connected(&entry.id, Some(connection), &profiles));
    if on.is_empty() {
        return Ok(Vec::new());
    }
    let Some(runtime) = effective_runtime_for_opening(store, row)? else { return Ok(Vec::new()) };
    let uses = ThreadUse::read(store, row, &connections)?;
    let found = on.into_iter().filter_map(|(connection, entry)| {
        let mut given = described_tiers(entry, reach_allowed(entry, Some(connection)), uses.usable(&entry.id, &profiles, Some(&runtime), now), Some(&runtime));
        if given.is_empty() {
            return None;
        }
        given.sort_by(|(a, _), (b, _)| a.as_ref().map(|p| (&p.slug, &p.id)).cmp(&b.as_ref().map(|p| (&p.slug, &p.id))));
        let program = [entry.manifest.binary_name.as_deref(), entry.manifest.runtime.command.as_deref()].into_iter().flatten().map(str::trim).find(|p| !p.is_empty()).unwrap_or(&entry.id);
        Some(UsableCli {
            id: entry.id.clone(),
            name: entry.name().to_owned(),
            program: program.to_owned(),
            summary: entry.summary().to_owned(),
            profiles: given.into_iter().map(|(p, tier)| (p.map_or_else(|| DEFAULT_PROFILE.to_owned(), |p| p.slug), tier)).collect(),
        })
    });
    Ok(found.take(most).collect())
}

/// Whether every way in to an integration is finished with a code its page
/// shows (`AuthWay::pastes_code`: Google Cloud, Firebase), so a hub that does
/// not offer that sign-in ([`CODE_SIGN_IN`]) gives its owner no way to
/// connect it.
fn signs_in_by_code_alone(entry: &Entry) -> bool {
    let ways = entry.manifest.auth.ways();
    !ways.is_empty() && ways.iter().all(|way| way.pastes_code())
}

/// Whether an agent is told of an integration: not of one its owner cannot
/// connect here (`code_sign_in`: this hub offers [`CODE_SIGN_IN`]), unless he
/// has connected it already.
fn told_of(entry: &Entry, code_sign_in: bool, connected: &BTreeSet<String>) -> bool {
    code_sign_in || connected.contains(&entry.id) || !signs_in_by_code_alone(entry)
}

/// The integrations the owner has a connection to, by id.
async fn connected_ids(way: &WayIn) -> Result<BTreeSet<String>, String> {
    way.record.read(|store| Ok(store.all::<IntegrationConnectionRow>()?.into_iter().map(|c| c.integration_id).collect())).await.map_err(|err| err.to_string())
}

/// `integration_catalog`.
async fn list(way: &WayIn, thread: &ThreadId, args: &Value) -> Result<Value, String> {
    let query = text_arg(args, "query").map(str::to_lowercase);
    let usable_only = args.get("usable_only").and_then(Value::as_bool).unwrap_or(false);
    // The built-ins and the owner's approved plugins: one in test is never
    // listed. One held back ([`is_withheld_built_in`]) is never offered:
    // listed only where it was connected before and is on still.
    let known = way.custom_plugins.for_agents();
    let all = &*known;
    let (code_sign_in, connected) = (way.offers_feature(CODE_SIGN_IN), connected_ids(way).await?);
    let dev_clis = way.offers_feature(DEV_CLIS_SIGN_IN);
    let entries: Vec<Entry> = all.iter().filter(|e| !is_withheld_built_in(&e.id, dev_clis) || connected.contains(&e.id)).filter(|e| told_of(e, code_sign_in, &connected)).filter(|e| query.as_deref().is_none_or(|q| asked_for(all, e, q))).cloned().collect();
    let mut listed = described_for(way, thread, entries, usable_only).await?;
    // One held back and turned off is as one not connected.
    listed.retain(|one| catalog_rank(one) < 2 || !one["id"].as_str().is_some_and(|id| is_withheld_built_in(id, dev_clis)));
    let total = listed.len();
    // A few looked up by name are about to be used: how to use them well is
    // said too. A broad listing stays compact, but always says which are
    // run through the render tools.
    let narrow = query.is_some() && total <= CATALOG_NARROW_MOST;
    let renders = way.offers_feature(media_render::FEATURE);
    let leases = way.offers_feature(vault_lease::FEATURE);
    let subscribes = way.offers_feature(subscriptions::FEATURE);
    let polls_tools = way.offers_feature(pill_proto::wire::INTEGRATION_MCP_TRIGGERS_FEATURE);
    for one in &mut listed {
        let Some(entry) = one["id"].as_str().and_then(|id| known.get(id)) else { continue };
        let Some(fields) = one.as_object_mut() else { continue };
        if let Some(triggers) = subscriptions::catalog_triggers(entry, narrow, polls_tools).filter(|_| subscribes) {
            fields.insert("triggers".into(), triggers);
        }
        if narrow {
            fields.extend(usage_hints(entry, renders));
        }
        if !leases {
            vault_lease::leave_out_unlock(fields);
        }
        if let Some(marker) = media_render::catalog_marker(&entry.id).filter(|_| renders) {
            fields.insert("media_render".into(), marker);
        }
    }
    let listed = prioritize_catalog(listed, query.as_deref());
    let whole = json!({ "integrations": listed, "total": total });
    if listed.len() == total && json_bytes(&whole) <= AGENT_READ_BYTE_CAP {
        return Ok(whole);
    }
    // Past what a harness keeps inline: the index, and with a query as many
    // of its matches in full as fit.
    let note = if query.is_some() {
        "Cut short: a row of `id`, `name`, `connected` and `usable` alone is the index. Pass one's id as `query` for all of it, or narrower words."
    } else {
        "The index alone, cut short: pass `query` (an id or a few words) for what one does and any not listed here, or `usable_only: true`."
    };
    let named = query.as_deref().is_some_and(|q| listed.first().is_some_and(|one| is_named(one, q)));
    let rows = listed.into_iter().map(|one| FitRow { brief: index_row(&one, &["id", "name", "connected", "usable", "state", "media_render"]), full: query.is_some().then_some(one) }).collect();
    Ok(fit_rows(rows, named, |shown| listing(shown, total, note)))
}

/// The plain listing's answer of the rows `shown` of `total`: `truncated`,
/// with `note` on how to read on, only where something was left out (a row,
/// or all but its line of the index). One that matched alone and is over the
/// cap by itself goes out whole, so nothing is said to be cut.
fn listing(shown: &[Value], total: usize, note: &str) -> Value {
    let mut said = json!({ "integrations": shown, "total": total });
    // [`catalog_note`] says when to reach for each one given in full.
    if shown.len() < total || shown.iter().any(|one| one.get("recommend_when").is_none()) {
        said["truncated"] = json!(true);
        said["note"] = json!(note);
    }
    said
}

/// What `thread` is told of each of `entries` ([`described`], with its
/// [`catalog_note`]), in their order; with `usable_only`, only of those it
/// may use now.
async fn described_for(way: &WayIn, thread: &ThreadId, entries: Vec<Entry>, usable_only: bool) -> Result<Vec<Value>, String> {
    let (id, now) = (thread.clone(), way.clock.now());
    let tokens = crate::remote_mcp::RemoteMcpTokenStore::new(way.keys.clone());
    way.record
        .read(move |store| {
            let Some(row) = store.find::<Thread>(id.as_str())? else { return Ok(None) };
            let runtime = crate::access_policy::runtime_of(store, &row)?;
            let connections = store.all::<IntegrationConnectionRow>()?;
            let profiles = store.all::<IntegrationProfileRow>()?;
            let mut out = Vec::new();
            for entry in &entries {
                let mut one = described(store, entry, &id, runtime.as_ref(), &connections, &profiles, Some(&tokens), now)?;
                if !usable_only || one["usable"].as_array().is_some_and(|u| !u.is_empty()) {
                    if let Some(fields) = one.as_object_mut() {
                        fields.extend(catalog_note(entry));
                    }
                    out.push(one);
                }
            }
            Ok(Some(out))
        })
        .await
        .map_err(|err| err.to_string())?
        .ok_or_else(|| format!("there is no thread {thread}"))
}

/// Whether a query is the name of the integration `one` tells of: its id,
/// name or display name, word for word (`run cloud`, `run-cloud`). Such a
/// one is what was asked for, whatever else its words match.
fn is_named(one: &Value, query: &str) -> bool {
    let asked: Vec<String> = raw_words(query).collect();
    !asked.is_empty() && ["id", "name", "display_name"].iter().filter_map(|key| one[*key].as_str()).any(|name| raw_words(name).eq(asked.iter().cloned()))
}

/// Whether a thread's catalog query finds `entry`: its words match
/// ([`matches_query`]), or it is named whole ([`is_named`]), so its id finds
/// it even where a word of that is one no query is matched on
/// (`scancode-toolkit`, [`PROGRAM_WORDS`]).
fn asked_for(catalog: &Catalog, entry: &Entry, query: &str) -> bool {
    catalog.words(&entry.id).is_some_and(|words| matches_query(words, query)) || is_named(&json!({ "id": entry.id, "name": entry.name(), "display_name": entry.manifest.display_name }), query)
}

/// A catalog row's line in an index: those of `keys` it has.
fn index_row(one: &Value, keys: &[&str]) -> Value {
    Value::Object(keys.iter().filter_map(|key| one.get(*key).map(|value| ((*key).to_owned(), value.clone()))).collect())
}

/// One row of a catalog answer held to [`AGENT_READ_BYTE_CAP`]
/// ([`fit_rows`]): its line of the index, and all of it where the answer may
/// give that.
struct FitRow {
    brief: Value,
    full: Option<Value>,
}

/// What the index beside a row that is over the cap by itself may take: that
/// answer is past the cap whatever is left out, so what else matched is
/// still said, in short.
const INDEX_BESIDE_OVER_CAP: usize = 1_024;

/// `answer` of as much of `rows` as [`AGENT_READ_BYTE_CAP`] holds, measured
/// as it is sent. `answer` is given the rows shown, in order.
///
/// Where rows have a `full`, one always goes out whole, never cut inside,
/// even past the cap: the first when `lead` (the one asked for by name),
/// else the first that fits, else the first; it is put first. The rest go
/// in the index while they fit, and then each in full that still fits. At
/// least one row is always kept.
fn fit_rows(mut rows: Vec<FitRow>, lead: bool, answer: impl Fn(&[Value]) -> Value) -> Value {
    if rows.is_empty() {
        return answer(&[]);
    }
    let size = |shown: &[Value]| json_bytes(&answer(shown));
    // All of them, where that fits: measured first, as only a cut answer
    // says how to read on.
    let whole: Vec<Value> = rows.iter().map(|row| row.full.as_ref().unwrap_or(&row.brief).clone()).collect();
    if size(&whole) <= AGENT_READ_BYTE_CAP {
        return answer(&whole);
    }
    if !lead {
        if let Some(at) = rows.iter().position(|row| row.full.as_ref().is_some_and(|full| size(std::slice::from_ref(full)) <= AGENT_READ_BYTE_CAP)) {
            let first = rows.remove(at);
            rows.insert(0, first);
        }
    }
    let mut shown = vec![rows[0].full.clone().unwrap_or_else(|| rows[0].brief.clone())];
    let alone = size(&shown);
    let most = if alone > AGENT_READ_BYTE_CAP { alone + INDEX_BESIDE_OVER_CAP } else { AGENT_READ_BYTE_CAP };
    let indexed: Vec<Value> = shown.iter().cloned().chain(rows[1..].iter().map(|row| row.brief.clone())).collect();
    if size(&indexed) <= most {
        shown = indexed;
    } else {
        for row in &rows[1..] {
            shown.push(row.brief.clone());
            if size(&shown) > most {
                shown.pop();
                break;
            }
        }
    }
    if alone <= AGENT_READ_BYTE_CAP {
        for at in 1..shown.len() {
            let Some(full) = rows[at].full.clone() else { continue };
            let brief = std::mem::replace(&mut shown[at], full);
            if size(&shown) > AGENT_READ_BYTE_CAP {
                shown[at] = brief;
            }
        }
    }
    answer(&shown)
}

/// Where a catalog entry ([`described`]) ranks: 0, usable by this thread; 1,
/// connected and on but not usable from here (its owner turned off other
/// machines, or the place was given none of it), or on with none of its
/// profiles signed in yet (`state`), still listed so the agent may ask for
/// it (`integration_request_access`) or say what it waits for; 2, neither.
fn catalog_rank(one: &Value) -> u8 {
    if one["usable"].as_array().is_some_and(|u| !u.is_empty()) {
        0
    } else if one["connected"].as_bool().unwrap_or(false) || one.get("state").is_some() {
        1
    } else {
        2
    }
}

/// The first [`CATALOG_MOST`] of `listed`: the one `query` names
/// ([`is_named`]), then by [`catalog_rank`] what a thread may use, what is
/// connected and the rest, each in the order given (the catalog's, by id),
/// so a connected integration is never cut behind unconnected ones that
/// sort before it.
fn prioritize_catalog(mut listed: Vec<Value>, query: Option<&str>) -> Vec<Value> {
    // Stable: the order within each rank holds.
    listed.sort_by_key(|one| (!query.is_some_and(|q| is_named(one, q)), catalog_rank(one)));
    listed.truncate(CATALOG_MOST);
    listed
}

/// What a task word weighs where it names an integration (a one-word id
/// or name of more than [`SHORT_NAME_MOST`] letters).
pub const NAME_WEIGHT: usize = 4;
/// Where it is one of its one-word tags or capability tags, aliases or
/// display name, or a word of a many-word id, name, tag, alias or display
/// name the task says whole.
pub const TAG_WEIGHT: usize = 3;
/// Where its summary, about, summary line or recommend-when note says it,
/// or a word of a many-word id, name or tag the task does not say whole.
pub const TEXT_WEIGHT: usize = 2;
/// Where only its category or shelf says it (`video` of
/// `video_audio_images`): it adds to a fit, never makes one ([`rank`]),
/// and never passes a veto.
pub const CATEGORY_WEIGHT: usize = 1;
/// What a task that names an integration ([`Words::identity`]) adds:
/// "export my data from Notion" offers Notion before any mix of common
/// tags. Its program or a short name (`gh`, `aws`) adds it only beside
/// [`FIT_LEAST`] of other words ([`Identity::strong`]).
pub const IDENTITY_BOOST: usize = 8;
/// The least an integration a task does not name must weigh to be offered,
/// its category and shelf words aside: a tag, or more than one word it
/// says. One word it only mentions ("step" of FreeCAD's "export STEP",
/// "word" of Pandoc's "Word (DOCX)"), with or without its shelf ("check"
/// of a calendar's note and "mail" of its `mail_calendar` shelf), is not a
/// fit.
pub const FIT_LEAST: usize = 3;
/// The longest one-word id or name that is no name alone (`aws`, `opa`,
/// `wp`): like a program, it names an integration only beside other words
/// that fit ([`Identity::strong`]), and weighs nothing alone.
pub const SHORT_NAME_MOST: usize = 3;
/// The shortest exclude term matched by its [`stem`] (`videos`,
/// `animated`); a shorter one (`mov`, `gif`) is matched as written, or
/// with an `s`, so `mov` never vetoes "move" ([`stemmed_veto`]).
const STEMMED_VETO_LEAST: usize = 4;

/// Whether a one-word exclude term is matched by its [`stem`]: four letters
/// or more and no `er` ending. A shorter one (`mov`) or one ending in `er`
/// (`trailer`, `teaser`, whose stems are `trail` and `tea`) is matched only
/// as written or with an `s`, so `trailer` never vetoes "trail", nor
/// `teaser` "teas".
fn stemmed_veto(term: &str) -> bool {
    term.chars().count() >= STEMMED_VETO_LEAST && !term.ends_with("er")
}

/// One-word exclude terms that are units: matched only right after a
/// number, glued or spaced ("24fps", "29.97fps", "60 fps"), so a frame rate
/// vetoes and an "FPS game" never does.
const NUMBERED_UNITS: &[&str] = &["fps"];

/// Whether a task's words say `unit` right after a number: glued to it
/// (`24fps`; `29.97fps` reads as `29` and `97fps`) or as the next word
/// (`60 fps`).
fn numbered(raw: &[String], unit: &str) -> bool {
    let number = |w: &str| !w.is_empty() && w.chars().all(|c| c.is_ascii_digit());
    raw.iter().enumerate().any(|(at, w)| w.strip_suffix(unit).is_some_and(number) || (w == unit && at > 0 && number(&raw[at - 1])))
}

/// Whether a word as said is a phrase's last word as written, or its
/// plural or singular by an `s` ("rates" and "rate", "graphic" and
/// "graphics"), or by an `es` after s, x, z, ch or sh ("boxes" and "box"):
/// never another form ("walking" is no "walk", "notes" no "not").
fn same_number(said: &str, written: &str) -> bool {
    let plural = |many: &str, one: &str| {
        many.strip_suffix('s') == Some(one) || (many.strip_suffix("es") == Some(one) && ["s", "x", "z", "ch", "sh"].iter().any(|end| one.ends_with(end)))
    };
    said == written || plural(said, written) || plural(written, said)
}

/// Words too common to say what a task is about: never counted.
const STOP_WORDS: &[&str] = &[
    "the", "and", "for", "with", "from", "that", "this", "into", "onto", "your", "yours", "our", "ours", "their", "them", "they", "you", "its", "need", "needs", "want", "wants", "make", "use",
    "uses", "used", "using", "can", "could", "would", "should", "will", "are", "was", "were", "been", "being", "has", "have", "had", "does", "did", "done", "not", "but", "all", "any", "out", "get",
    "set", "run", "new", "add", "how", "what", "when", "where", "which", "who", "why", "help", "user", "file", "work", "something", "thing", "things", "tool", "app", "please", "about", "over",
    "just", "like", "some", "more", "also", "then", "than", "very", "via", "per", "each", "every", "only", "own", "there", "here", "these", "those", "one", "let", "lets", "owner", "member", "other",
    "others", "else", "nor", "off", "me", "my", "it", "is", "be", "do", "to", "of", "in", "on", "an", "or", "at", "by", "as", "if", "so", "up", "we", "us", "no",
];

/// Words ending in `s` that are no plural: never a stop word's plural, nor
/// stemmed ("news" is never "new", nor "canvas" or "canvases" Canva).
const NO_PLURAL: &[&str] = &["canvas", "news"];

/// Words read as one, before a text is split, longest first: "to-do" is
/// never "to" and "do", both stop words, nor "on-call" or "on call" a
/// "call", nor "log in to", "log in as", "log in with", "log in using" or
/// "log in and" a "log". Any other spaced "log in", and "logged in", stays
/// as written: "the nginx log in the pod" is a log, no sign-in.
const ONE_WORD: &[(&str, &str)] = &[
    ("to-dos", "todos"),
    ("to-do", "todo"),
    ("e-mails", "emails"),
    ("e-mail", "email"),
    ("on-call", "oncall"),
    ("on call", "oncall"),
    ("logged-in", "loggedin"),
    ("log-ins", "logins"),
    ("log-in", "login"),
    ("log in using", "login using"),
    ("log in with", "login with"),
    ("log in and", "login and"),
    ("log in to", "login to"),
    ("log in as", "login as"),
    ("sign-ups", "signups"),
    ("sign-up", "signup"),
    ("sign up", "signup"),
    ("sign-ins", "signins"),
    ("sign-in", "signin"),
    ("sign in", "signin"),
];

/// The places a law is of, by the words that name them (lower case, a
/// name of many words matched whole, its last word also in its plural or
/// singular), each with the place it is within: a task naming Germany
/// names the EU too, so EU law still fits it. "US" names the United States
/// only as a task writes it, in capitals ([`Asked::new`]), never the "us"
/// of "help us"; a tag or alias, never a pronoun, may say `us`
/// ([`law_places`]). "Polish" names Poland only where it is no verb
/// ([`VERB_PLACES`]): "polish law" and "Polish Journal of Laws" are Poland,
/// never "polish this summary" nor "Polish it". A key of "" is a region or
/// a state whose words would otherwise say another place ("Latin American"
/// is not American, "New South Wales" not Wales): it names no law's place.
/// A phrase of US federal Indian law ("Indian Child Welfare", "Indian
/// gaming", "Indian tribes", "Bureau of Indian Affairs", "Indian Health
/// Service") is the United States, never India: the longest name said
/// wins. "Indian reservation" is left out: it is also India's quota
/// policy. "Congressional" ("the Congressional Record", "congressional
/// bills") is the United States too. Words that
/// are mostly something else ("turkey", "georgia", "jersey", "english")
/// are left out. Read by [`Words::places`] and [`Asked::places`].
const JURISDICTIONS: &[(&str, &[&str], Option<&str>)] = &[
    ("eu", &["eu", "european union"], None),
    ("at", &["austria", "austrian"], Some("eu")),
    ("be", &["belgium", "belgian"], Some("eu")),
    ("bg", &["bulgaria", "bulgarian"], Some("eu")),
    ("hr", &["croatia", "croatian"], Some("eu")),
    ("cy", &["cyprus", "cypriot"], Some("eu")),
    ("cz", &["czechia", "czech republic", "czech"], Some("eu")),
    ("dk", &["denmark", "danish"], Some("eu")),
    ("ee", &["estonia", "estonian"], Some("eu")),
    ("fi", &["finland", "finnish"], Some("eu")),
    ("fr", &["france", "french"], Some("eu")),
    ("de", &["germany", "german"], Some("eu")),
    ("gr", &["greece", "greek"], Some("eu")),
    ("hu", &["hungary", "hungarian"], Some("eu")),
    ("ie", &["ireland", "irish"], Some("eu")),
    ("it", &["italy", "italian"], Some("eu")),
    ("lv", &["latvia", "latvian"], Some("eu")),
    ("lt", &["lithuania", "lithuanian"], Some("eu")),
    ("lu", &["luxembourg"], Some("eu")),
    ("mt", &["malta", "maltese"], Some("eu")),
    ("nl", &["netherlands", "dutch", "holland"], Some("eu")),
    ("pl", &["poland", "polish"], Some("eu")),
    ("pt", &["portugal", "portuguese"], Some("eu")),
    ("ro", &["romania", "romanian"], Some("eu")),
    ("sk", &["slovakia", "slovak"], Some("eu")),
    ("si", &["slovenia", "slovenian"], Some("eu")),
    ("es", &["spain", "spanish"], Some("eu")),
    ("se", &["sweden", "swedish"], Some("eu")),
    ("no", &["norway", "norwegian"], None),
    ("ch", &["switzerland", "swiss"], None),
    ("is", &["iceland", "icelandic"], None),
    ("uk", &["uk", "united kingdom", "britain", "great britain", "british", "england", "scotland", "scottish", "wales", "welsh", "northern ireland", "northern irish"], None),
    (
        "us",
        &[
            "usa",
            "united states",
            "american",
            "indian child welfare",
            "indian gaming",
            "indian tribe",
            "indian country",
            "american indian",
            "federal indian",
            "bureau of indian affairs",
            "indian affairs",
            "indian health service",
            "indian civil rights",
            "indian reorganization",
            "indian self determination",
            "indian removal",
            "indian claims",
            "congressional",
        ],
        None,
    ),
    ("ca", &["canada", "canadian"], None),
    ("mx", &["mexico", "mexican"], None),
    ("br", &["brazil", "brazilian"], None),
    ("ar", &["argentina", "argentine", "argentinian"], None),
    ("cl", &["chile", "chilean"], None),
    ("co", &["colombia", "colombian"], None),
    ("pe", &["peru", "peruvian"], None),
    ("uy", &["uruguay", "uruguayan"], None),
    ("au", &["australia", "australian"], None),
    ("nz", &["new zealand"], None),
    ("jp", &["japan", "japanese"], None),
    ("kr", &["korea", "south korea", "korean"], None),
    ("kp", &["north korea", "north korean"], None),
    ("cn", &["china", "chinese"], None),
    ("tw", &["taiwan", "taiwanese"], None),
    ("hk", &["hong kong"], None),
    ("sg", &["singapore", "singaporean"], None),
    ("in", &["india", "indian"], None),
    ("pk", &["pakistan", "pakistani"], None),
    ("id", &["indonesia", "indonesian"], None),
    ("my", &["malaysia", "malaysian"], None),
    ("th", &["thailand", "thai"], None),
    ("vn", &["vietnam", "vietnamese"], None),
    ("ph", &["philippines", "philippine", "filipino"], None),
    ("ru", &["russia", "russian"], None),
    ("ua", &["ukraine", "ukrainian"], None),
    ("tr", &["turkiye", "turkish"], None),
    ("il", &["israel", "israeli"], None),
    ("sa", &["saudi arabia", "saudi"], None),
    ("ae", &["united arab emirates", "uae", "emirati"], None),
    ("eg", &["egypt", "egyptian"], None),
    ("ng", &["nigeria", "nigerian"], None),
    ("ke", &["kenya", "kenyan"], None),
    ("za", &["south africa", "south african"], None),
    // A state whose words would say another place has a law of its own;
    // New Mexico's is also US federal law (CourtListener, GovInfo).
    ("au-nsw", &["new south wales"], None),
    ("us-nm", &["new mexico"], Some("us")),
    (
        "",
        &["europe", "european", "latin america", "latin american", "south america", "south american", "north america", "north american", "central america", "central american", "new england"],
        None,
    ),
];

/// The places ([`JURISDICTIONS`]) these words name, each with the place it
/// is within where `within`, and which of the words name one: at each word
/// the longest name said there wins ("northern ireland" is the UK, never
/// Ireland; "south korea" one place), and a word is read once.
fn places_named(words: &[String], within: bool) -> (std::collections::BTreeSet<&'static str>, Vec<bool>) {
    type Name = (Vec<&'static str>, &'static str, Option<&'static str>);
    // Each name as its words, longest first, read once.
    static NAMES: OnceLock<Vec<Name>> = OnceLock::new();
    let names = NAMES.get_or_init(|| {
        let mut names: Vec<Name> = JURISDICTIONS.iter().flat_map(|&(key, names, parent)| names.iter().map(move |&name| (name.split(' ').collect(), key, parent))).collect();
        names.sort_by_key(|(name, ..)| std::cmp::Reverse(name.len()));
        names
    });
    let (mut places, mut at) = (std::collections::BTreeSet::new(), vec![false; words.len()]);
    let mut i = 0;
    while i < words.len() {
        let found = names.iter().find(|(name, ..)| {
            let Some(run) = words.get(i..i + name.len()) else { return false };
            let (said_last, said) = run.split_last().expect("a name has a word");
            said.iter().zip(name).all(|(w, n)| w == n) && same_number(said_last, name[name.len() - 1])
        });
        let Some(&(ref name, key, parent)) = found else {
            i += 1;
            continue;
        };
        at[i..i + name.len()].fill(true);
        if !key.is_empty() {
            places.insert(key);
            places.extend(parent.filter(|_| within));
        }
        i += name.len();
    }
    (places, at)
}

/// The places an integration tagged `law` or `legal` reads the law of: those
/// its id, name, tags, capability tags, aliases and display name name
/// ([`JURISDICTIONS`]; `us` said there is the United States, as in
/// `us-law`), never their parents, nor what its prose says ("in Chinese"
/// is a language). Empty for any other integration, and for a law
/// integration of no one place (GLEIF, Women, Business and the Law).
fn law_places(entry: &Entry, tagged: &std::collections::BTreeSet<String>) -> std::collections::BTreeSet<&'static str> {
    if !tagged.contains(&stem("law")) && !tagged.contains(&stem("legal")) {
        return std::collections::BTreeSet::new();
    }
    let m = &entry.manifest;
    let texts = [entry.id.as_str(), m.name.as_str()].into_iter().chain(m.tags.iter().chain(&m.agent_hints.capability_tags).chain(&m.aliases).map(String::as_str)).chain(m.display_name.as_deref());
    texts
        .flat_map(|text| {
            let words: Vec<String> = raw_words(text).map(|w| if w == "us" { "usa".to_owned() } else { w }).collect();
            places_named(&words, false).0
        })
        .collect()
}

/// A task's text with "US" and "U.S." as written, in capitals, read as
/// "USA": the United States, never the "us" of "help us" ([`JURISDICTIONS`]).
fn us_written(task: &str) -> String {
    let mut text = task.replace("U.S.A.", "USA").replace("U.S.", "USA");
    let mut from = 0;
    while let Some(at) = text[from..].find("US").map(|at| at + from) {
        let end = at + 2;
        let whole = !text[..at].chars().next_back().is_some_and(char::is_alphanumeric) && !text[end..].chars().next().is_some_and(char::is_alphanumeric);
        if whole {
            text.replace_range(at..end, "USA");
        }
        from = end;
    }
    text
}

/// Place names ([`JURISDICTIONS`]) that are also a verb ("polish this
/// summary"), in any case: one names no place where it is the task's last
/// word or the next word is one a verb takes ([`VERB_NEXT`]: "Polish this
/// summary", "polish it up", "polishes the draft") or joins it to another
/// verb or a purpose with no place after ([`VERB_JOINS`]: "polish and
/// shorten", "polish for clarity"), and the place before any other
/// ("polish law", "Polish Journal of Laws", "Polish and German law"). A
/// tag or alias says them in lower case ([`law_places`]).
const VERB_PLACES: &[&str] = &["polish"];

/// The words that follow a [`VERB_PLACES`] word only where it is the verb:
/// a determiner, a pronoun or a particle.
const VERB_NEXT: &[&str] = &[
    "this", "that", "these", "those", "the", "a", "an", "my", "our", "your", "his", "her", "their", "its", "it", "them", "me", "us", "up", "off", "some", "all", "every", "each", "then",
];

/// The words that follow a [`VERB_PLACES`] word where it is the verb unless
/// a place's name comes next: "polish and shorten my summary", "polish for
/// clarity", but "Polish and German law" and "Polish and North Korean law"
/// are Poland.
const VERB_JOINS: &[&str] = &["and", "or", "for", "so", "until", "before", "again"];

/// A task's words as [`Asked::places`] reads them: [`us_written`], in lower
/// case, with a [`VERB_PLACES`] word (or its plural) read as the verb left
/// empty, so it names no place nor joins a name of many words.
fn place_words(task: &str) -> Vec<String> {
    let words: Vec<String> = us_written(task).split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_lowercase).collect();
    let place_next = |from: usize| words.get(from..).is_some_and(|rest| places_named(rest, false).1.first() == Some(&true));
    let verb = |at: usize| {
        VERB_PLACES.iter().any(|place| same_number(&words[at], place))
            && words.get(at + 1).is_none_or(|next| VERB_NEXT.contains(&next.as_str()) || (VERB_JOINS.contains(&next.as_str()) && !place_next(at + 2)))
    };
    (0..words.len()).map(|at| if verb(at) { String::new() } else { words[at].clone() }).collect()
}

/// Words any law says ("law", "article", "act"): a law of its own places
/// ([`Words::places`]) is no fit for a task that names none of them where
/// these are all of its words the task has, places aside ("Qatar law
/// article 5", "employment law article 5"). Matched by [`stem`].
const GENERIC_LAW: &[&str] = &["law", "legal", "article", "section", "act", "code", "statute", "constitution", "regulation", "legislation"];

/// Whether a stem is one of [`GENERIC_LAW`]'s.
fn generic_law(word: &str) -> bool {
    static STEMS: OnceLock<std::collections::BTreeSet<String>> = OnceLock::new();
    STEMS.get_or_init(|| GENERIC_LAW.iter().map(|w| stem(w)).collect()).contains(word)
}

/// Words in a name that say what kind of program it is, not what it is
/// for ("Nextcloud MCP Server"): never a name's word.
const PROGRAM_WORDS: &[&str] = &["mcp", "cli", "server", "sdk", "toolkit"];

/// Two-letter words that say what a task is about: kept, where every
/// other word under three letters is dropped.
const SHORT_TERMS: &[&str] = &["3d", "2d", "ai", "ml", "pr", "ci", "cd", "db", "fx", "hr", "qa", "ui", "ux", "s3", "ip", "os", "js", "ts", "go", "kv", "ad", "ec"];

/// What [`stem`] strips from a word's end, longest first: `ies` becomes
/// `i`. Never `ion`: "production" is no "product", "station" no "stat",
/// "edition" no "edit". A stem keeps at least three letters.
const SUFFIXES: &[&str] = &["ings", "ies", "ing", "ers", "es", "ed", "er", "s", "e"];

/// A word's stem, for matching plurals and forms (`diagrams` and
/// `diagram`, `transcoding` and `transcode`, `invoices` and `invoice`,
/// `trimming` and `trim`, `cookies` and `cookie`, `modelling` and
/// `model`): suffixes stripped until none is left, each stem keeping three
/// letters or more, then a last `y` after a vowel becomes `i` (`policy`
/// and `policies`) and a last `ll` of a longer word one `l` (`modell`,
/// `install`). A word under four letters is its own stem, and a stem is
/// always a whole word's, never a piece from its middle (`art` never
/// matches `start`, nor `pay` `display`). A word in `-ese` (a demonym or
/// language: "Japanese", "Taiwanese", "Chinese") is its own stem, and
/// its plural in `-eses` too ("cheeses" and "cheese"): never its country's
/// ("japan") nor a piece of another word ("chin").
pub fn stem(word: &str) -> String {
    if NO_PLURAL.contains(&word) {
        return word.to_owned();
    }
    if let Some(ese) = [word, word.strip_suffix('s').unwrap_or_default()].into_iter().find(|w| w.ends_with("ese") && w.chars().count() > 4) {
        return ese.to_owned();
    }
    let once = |w: &str| -> Option<String> {
        if w.chars().count() < 4 {
            return None;
        }
        let stripped = SUFFIXES.iter().find_map(|suffix| {
            let rest = w.strip_suffix(suffix)?;
            if rest.chars().count() < 3 {
                return None;
            }
            if *suffix == "ies" {
                return Some(format!("{rest}i"));
            }
            // `trimming`, `logged`, `shipper`: one of a doubled last
            // letter goes (never `ll`, `ss` or `zz` here: `billing`,
            // `passed`).
            let mut tail = rest.chars().rev();
            let (last, before) = (tail.next(), tail.next());
            let doubled = matches!(*suffix, "ing" | "ings" | "ed" | "er" | "ers") && last == before && last.is_some_and(|c| c.is_alphabetic() && !matches!(c, 'l' | 's' | 'z'));
            Some(if doubled && rest.chars().count() > 3 { rest[..rest.len() - last.map_or(0, char::len_utf8)].to_owned() } else { rest.to_owned() })
        });
        // `policy`, `copy`: a last `y` after a vowel is an `i`, as `ies` is.
        stripped.or_else(|| w.strip_suffix('y').filter(|rest| rest.contains(['a', 'e', 'i', 'o', 'u'])).map(|rest| format!("{rest}i")))
    };
    let mut word = word.to_owned();
    // Each pass is shorter or ends in `i`, so this ends; six is past any
    // real word's.
    for _ in 0..6 {
        match once(&word) {
            Some(shorter) if !NO_PLURAL.contains(&word.as_str()) => word = shorter,
            _ => break,
        }
    }
    if word.ends_with("ll") && word.chars().count() >= 5 {
        word.pop();
    }
    word
}

/// Whether a word is too common to count: a stop word, or its plural
/// (`files`, `users`; never a longer word, so `workers` counts, nor a word
/// that is no plural, [`NO_PLURAL`]).
fn stop_word(word: &str) -> bool {
    STOP_WORDS.contains(&word) || (!NO_PLURAL.contains(&word) && word.strip_suffix('s').is_some_and(|one| one.len() >= 3 && STOP_WORDS.contains(&one)))
}

/// A text in lower case, each hyphenated word read as one ([`ONE_WORD`])
/// where it stands whole.
fn lowered(text: &str) -> String {
    let mut text = text.to_lowercase();
    for (hyphenated, one) in ONE_WORD {
        let mut from = 0;
        while let Some(at) = text[from..].find(hyphenated).map(|at| at + from) {
            let end = at + hyphenated.len();
            let whole = !text[..at].chars().next_back().is_some_and(char::is_alphanumeric) && !text[end..].chars().next().is_some_and(char::is_alphanumeric);
            if whole {
                text.replace_range(at..end, one);
                from = at + one.len();
            } else {
                from = end;
            }
        }
    }
    text
}

/// A text's words, lower case, split at anything not a letter or a digit,
/// stop words and all: what [`Words::identity`] is matched on.
pub fn raw_words(text: &str) -> impl Iterator<Item = String> {
    lowered(text).split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_owned).collect::<Vec<_>>().into_iter()
}

/// A text's words that say what it is about: [`raw_words`], each of three
/// letters or more or a two-letter term ([`SHORT_TERMS`]), and no stop
/// word.
pub fn task_words(text: &str) -> impl Iterator<Item = String> {
    query_words(text).filter(|w| is_task_word(w))
}

/// Whether a word, already no stop word, is long enough to say what a task
/// is about ([`task_words`]).
fn is_task_word(word: &str) -> bool {
    !stop_word(word) && (word.chars().count() >= 3 || SHORT_TERMS.contains(&word))
}

/// A catalog query's words: [`task_words`] of any length, so a short name
/// (`gh`, `az`) is still looked for.
fn query_words(text: &str) -> impl Iterator<Item = String> {
    raw_words(text).filter(|w| !stop_word(w))
}

/// A task, read once for every integration it is fitted to ([`fit_words`]):
/// its [`task_words`]' stems once each, and its [`raw_words`], as written
/// and as stems, for phrases ("10-K", "R Markdown", "Lean 4") and names.
#[derive(Clone, Debug, Default)]
pub struct Asked {
    unique: std::collections::BTreeSet<String>,
    raw: Vec<String>,
    raw_stems: Vec<String>,
    /// The places it names ([`JURISDICTIONS`]), each with the place it is
    /// within ("German" is Germany and the EU); "US" only as written, and
    /// "Polish" only where it is no verb ([`place_words`]).
    places: std::collections::BTreeSet<&'static str>,
    /// The stems of its words that name a place or a region, as written or
    /// not: "polish" in "polish this paragraph" names no place, and is
    /// still no law's subject.
    place_stems: std::collections::BTreeSet<String>,
}

impl Asked {
    pub fn new(task: &str) -> Asked {
        let raw: Vec<String> = raw_words(task).collect();
        let (places, _) = places_named(&place_words(task), true);
        let placed: Vec<String> = raw_words(&us_written(task)).collect();
        let (_, at) = places_named(&placed, false);
        let place_stems = placed.iter().zip(at).filter(|(_, at)| *at).map(|(w, _)| stem(w)).collect();
        Asked { unique: task_words(task).map(|w| stem(&w)).collect(), raw_stems: raw.iter().map(|w| stem(w)).collect(), raw, places, place_stems }
    }
}

/// How an integration fits a task ([`fit_words`]), in the order
/// [`rank`] sorts by after its score: its words the task has (its
/// category and shelf words aside), whether the task names it, and how
/// many of those are its tags or its note's; and what of its score only
/// its category or shelf gives ([`CATEGORY_WEIGHT`] each), which never
/// makes it fit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Fit {
    pub score: usize,
    pub matched: usize,
    pub named: bool,
    pub tagged: usize,
    pub shelf: usize,
}

/// Whether `whole` is a run of `words`.
fn says(words: &[String], whole: &[String]) -> bool {
    !whole.is_empty() && words.windows(whole.len()).any(|run| run == whole)
}

/// How well an integration fits a task: each of the task's words, once
/// (by its [`stem`]), weighs what it weighs where the integration has it
/// ([`Words::weight`]), whole words and their forms only, a phrase's words
/// [`TAG_WEIGHT`] where the task says it whole; plus [`IDENTITY_BOOST`]
/// where the task names it. 0 where the task says what it must never be
/// offered for ([`Words::veto`]), or, for a law integration of its own
/// places ([`Words::places`]), where the task names places, none of them
/// its, or has none of its words but places, or, naming none of its places,
/// none but the words any law says ([`GENERIC_LAW`]); unless the task names
/// it by its id or name. One entry's words, read alone: [`rank`] reads
/// them once per catalog.
pub fn fit(entry: &Entry, task: &str) -> usize {
    fit_words(&entry.words(), &Asked::new(task)).map_or(0, |fit| fit.score)
}

/// [`fit`], over words and a task already read; `None` where it does not
/// fit at all (vetoed, a law of other places, a law of its own places
/// whose words the task has are only places or, naming none of them, only
/// the words any law says, or nothing in common).
pub fn fit_words(words: &Words, asked: &Asked) -> Option<Fit> {
    let said = |known: &&Identity| says(&asked.raw, &known.words);
    let strong = words.identity.iter().filter(said).any(|known| known.strong);
    // The stems of its program or short name the task says: they never
    // count toward the FIT_LEAST that lets one name it ("call Opa", "my
    // pup").
    let weak: std::collections::BTreeSet<String> = words.identity.iter().filter(said).filter(|known| !known.strong).flat_map(|known| known.words.iter().map(|w| stem(w))).collect();
    if !strong && words.vetoed(asked) {
        return None;
    }
    // A law of other places than the task names is no fit: "Singapore law"
    // never offers Japan's statutes, nor "US court records" EU law.
    let bound = !strong && !words.places.is_empty();
    if bound && !asked.places.is_empty() && asked.places.is_disjoint(&words.places) {
        return None;
    }
    let mut fit = Fit::default();
    // What the words other than places weigh, a name, tag or text each:
    // a law integration needs one ("translate the menu into Japanese",
    // "Polish text into German" are no law).
    let mut beside_places = 0;
    // What of that is more than any law says (GENERIC_LAW): a law of its
    // own places needs one where the task names none of them ("Qatar law
    // article 5" is no other country's law).
    let mut specific = 0;
    // What the words other than its weak identity's weigh.
    let mut beside = 0;
    let mut counted: std::collections::BTreeSet<&String> = std::collections::BTreeSet::new();
    // A phrase weighs only where the task says it whole: each of its words
    // (stop words aside) once, as a tag.
    for phrase in words.phrases.iter().filter(|phrase| says(&asked.raw_stems, phrase)) {
        for w in phrase.iter().filter(|w| !stop_word(w)) {
            if counted.insert(w) {
                let weight = words.weight(w).max(TAG_WEIGHT);
                fit.score += weight;
                if !weak.contains(w) {
                    beside += weight;
                }
                if !asked.place_stems.contains(w) {
                    beside_places += weight;
                    if !generic_law(w) {
                        specific += weight;
                    }
                }
                fit.matched += 1;
                fit.tagged += 1;
            }
        }
    }
    for w in asked.unique.iter().filter(|w| !counted.contains(w)) {
        let weight = words.weight(w);
        if weight == CATEGORY_WEIGHT {
            fit.score += weight;
            fit.shelf += weight;
        } else if weight > 0 {
            fit.score += weight;
            if !weak.contains(w) {
                beside += weight;
            }
            if !asked.place_stems.contains(w) {
                beside_places += weight;
                if !generic_law(w) {
                    specific += weight;
                }
            }
            fit.matched += 1;
        }
        if words.tagged.contains(w) || words.recommended.contains(w) {
            fit.tagged += 1;
        }
    }
    // Its id or name names it outright; its program or a short name only
    // beside FIT_LEAST of other words, never its own ("aws" alone weighs
    // its tag, 3, and no boost).
    if strong || (!weak.is_empty() && beside >= FIT_LEAST) {
        fit.named = true;
        fit.score += IDENTITY_BOOST;
    }
    if bound && (beside_places == 0 || (specific == 0 && asked.places.is_disjoint(&words.places))) {
        return None;
    }
    (fit.score > 0).then_some(fit)
}

/// What an agent is told of an integration a task fits, to use it or
/// suggest it well: what a member calls it, what sets it apart, when to
/// reach for it, its line, its tags, examples, what to take care of and,
/// for a cloud integration, how to make an Agent-Managed node through it.
pub fn guidance(entry: &Entry) -> serde_json::Map<String, Value> {
    let m = &entry.manifest;
    let hints = &m.agent_hints;
    let mut said = serde_json::Map::new();
    if let Some(display) = m.display_name.as_deref().filter(|d| !d.trim().is_empty()) {
        said.insert("display_name".into(), json!(display));
    }
    if let Some(about) = m.about.as_deref().filter(|a| !a.trim().is_empty()) {
        said.insert("about".into(), json!(about));
    }
    if let Some(when) = entry.recommend_when() {
        said.insert("recommend_when".into(), json!(when));
    }
    said.insert("summary_line".into(), json!(hints.summary_line));
    said.insert("capability_tags".into(), json!(hints.capability_tags));
    said.extend(usage_hints(entry, true));
    if let Some(node) = agent_managed_node(entry) {
        said.insert("agent_managed_node".into(), node);
    }
    said
}

/// An integration's examples and what to take care of, each only where its
/// manifest says any: for a suggestion ([`guidance`]) and a narrow catalog
/// lookup ([`CATALOG_NARROW_MOST`]). Where the hub offers no `renders`
/// ([`media_render::FEATURE`]), a note on their tools is left out: they
/// would be refused.
fn usage_hints(entry: &Entry, renders: bool) -> serde_json::Map<String, Value> {
    let hints = &entry.manifest.agent_hints;
    let mut said = serde_json::Map::new();
    if !hints.quick_examples.is_empty() {
        said.insert("quick_examples".into(), json!(hints.quick_examples));
    }
    let notes: Vec<&String> = hints.safety_notes.iter().filter(|note| renders || !note.contains("media_render_")).collect();
    if !notes.is_empty() {
        said.insert("safety_notes".into(), json!(notes));
    }
    said
}

/// How an agent makes a server through a cloud, VPS or hypervisor
/// integration and attaches it as an Agent-Managed node
/// (`agent_hints.agent_managed_node`, wiki
/// `architecture/agent-managed-cloud-nodes`), whole, for
/// `integration_suggest` and `integration_catalog`. None where the
/// manifest says nothing, or says it is not supported.
pub fn agent_managed_node(entry: &Entry) -> Option<Value> {
    entry.manifest.agent_hints.agent_managed_node.as_ref().filter(|node| node.supported).map(|node| json!(node))
}

/// The catalog's marker that an integration can make an Agent-Managed
/// node: its transports alone (`{"transports": ["ssh_tunnel", ...]}`).
/// The catalog stays compact (its note alone); `integration_suggest`
/// ([`guidance`]) says how in full. None where [`agent_managed_node`] is.
pub fn agent_managed_node_marker(entry: &Entry) -> Option<Value> {
    entry.manifest.agent_hints.agent_managed_node.as_ref().filter(|node| node.supported).map(|node| json!({ "transports": node.transports }))
}

/// What the catalog says of each beside [`described`]: its display name,
/// when to reach for it (its summary line where it says nothing) and, for a
/// cloud integration, that it can make an Agent-Managed node, by its
/// transports alone ([`agent_managed_node_marker`]).
pub fn catalog_note(entry: &Entry) -> serde_json::Map<String, Value> {
    let mut said = serde_json::Map::new();
    if let Some(display) = entry.manifest.display_name.as_deref().filter(|d| !d.trim().is_empty()) {
        said.insert("display_name".into(), json!(display));
    }
    said.insert("recommend_when".into(), json!(entry.recommend_when().unwrap_or(&entry.manifest.agent_hints.summary_line)));
    if let Some(marker) = agent_managed_node_marker(entry) {
        said.insert("agent_managed_node".into(), marker);
    }
    said
}

/// Whether an integration has every word of a catalog query, each whole
/// or a form of it ([`stem`]), a word of a many-word alias included; a
/// one-letter piece ("owner's" `s`) is no word. A query with no word left
/// (stop words alone) matches nothing.
pub fn matches_query(words: &Words, query: &str) -> bool {
    let asked: Vec<String> = query_words(query).filter(|w| w.chars().count() >= 2).collect();
    !asked.is_empty() && asked.iter().all(|w| words.has(&stem(w)) || words.called.contains(w))
}

/// The integrations of `catalog` a task fits, best first, at most
/// [`SUGGEST_MOST`]: what `integration_suggest` names. One it is not
/// named for must weigh [`FIT_LEAST`] without its category and shelf
/// words. Ties go to the one with more of the task's words (its category
/// and shelf aside), then the one it names, then a law of a place the task
/// names ([`Words::places`]: "the Congressional Record" is GovInfo's, never
/// a call recorder's), then the one with more of them among its tags and
/// note, then the one with more of them among its names
/// and tags as written, not as a form ("to-do" is Todoist's tag; "printer"
/// is only a form of OpenSCAD's "printing"), then the one whose rarest name
/// or tag the task says fewer integrations claim ("subtitles" is FFmpeg's
/// alone, "video" many tools'), then by id. The task is read once, and each entry's words
/// are read once per catalog.
pub fn rank<'a>(catalog: &'a Catalog, task: &str) -> Vec<(usize, &'a Entry)> {
    rank_among(catalog, task, |_| true)
}

/// [`rank`] without the built-ins held back
/// ([`HIDDEN_BUILT_IN_INTEGRATIONS`]), left out before the cut so none takes
/// the place of one that can be offered.
pub fn rank_offered<'a>(catalog: &'a Catalog, task: &str) -> Vec<(usize, &'a Entry)> {
    rank_among(catalog, task, |e| !is_hidden_built_in(&e.id))
}

fn rank_among<'a>(catalog: &'a Catalog, task: &str, offered: impl Fn(&Entry) -> bool) -> Vec<(usize, &'a Entry)> {
    let asked = Asked::new(task);
    let claims = |words: &Words, w: &String| words.named.contains(w) || words.tagged.contains(w);
    let claimed: BTreeMap<&String, usize> = asked.unique.iter().map(|w| (w, catalog.all_words().values().filter(|words| claims(words, w)).count())).collect();
    let raw: std::collections::BTreeSet<&String> = asked.raw.iter().collect();
    let mut ranked: Vec<(Fit, bool, usize, usize, &Entry)> = catalog
        .iter()
        .filter(|e| offered(e))
        .filter_map(|e| {
            let words = catalog.words(&e.id)?;
            let fit = fit_words(words, &asked)?;
            let written = raw.iter().filter(|w| words.written.contains(**w)).count();
            let rarest = claimed.iter().filter(|(w, _)| claims(words, w)).map(|(_, n)| *n).min().unwrap_or(usize::MAX);
            let placed = !words.places.is_disjoint(&asked.places);
            Some((fit, placed, written, rarest, e))
        })
        .filter(|(fit, ..)| fit.named || fit.score - fit.shelf >= FIT_LEAST)
        .collect();
    ranked.sort_by(|(a, pa, wa, ra, x), (b, pb, wb, rb, y)| {
        b.score.cmp(&a.score).then(b.matched.cmp(&a.matched)).then(b.named.cmp(&a.named)).then(pb.cmp(pa)).then(b.tagged.cmp(&a.tagged)).then(wb.cmp(wa)).then(ra.cmp(rb)).then_with(|| x.id.cmp(&y.id))
    });
    ranked.truncate(SUGGEST_MOST);
    ranked.into_iter().map(|(fit, .., e)| (fit.score, e)).collect()
}

/// What holds a connection none of whose profiles is usable, the one the
/// owner fixes first: a sign-in that ended (`signed_out`), else a
/// machine's permission taken back (`permission`), else its program gone
/// (`not_installed`), else a vault locked (`locked`).
fn blocked_by(states: &[pill_proto::ProfileAuthState]) -> &'static str {
    use pill_proto::ProfileAuthState as S;
    if states.contains(&S::Expired) {
        "signed_out"
    } else if states.contains(&S::PermissionRevoked) {
        "permission"
    } else if states.contains(&S::MissingBinary) {
        "not_installed"
    } else if states.contains(&S::Locked) {
        "locked"
    } else {
        "signed_out"
    }
}

/// What a suggestion says to do next: an MCP server it may use, through
/// its MCP tools; any other, through `integration_exec`. A thread in an
/// Isolated VM (`in_vm`) is named no test: it is refused one
/// (`tools::VM_HELD`).
fn next_step(entry: &Entry, one: &Value, in_vm: bool) -> &'static str {
    if one["usable"].as_array().is_some_and(|u| !u.is_empty()) {
        if is_mcp(entry) { "use it through its MCP tools" } else { "use it: `integration_exec`" }
    } else if one["state"] == "not_checked" && in_vm {
        "it is connected but not checked yet: suggest the owner run Test connection in Settings, in plain words"
    } else if one["state"] == "not_checked" {
        "it is connected but not checked yet: `integration_profile_test`, or suggest the owner run Test connection in Settings, in plain words"
    } else if one["state"] == "not_ready" {
        match one["blocked"].as_str() {
            Some("permission") => "its machine took back a permission it needs: suggest the owner allow it again in Settings, in plain words",
            Some("not_installed") => "its program is not installed on the machine that keeps it: suggest the owner install it again in Settings, in plain words",
            Some("locked") => "its vault is locked: suggest the owner unlock it, in plain words",
            _ => "no profile of it is signed in: suggest the owner sign one in again in Settings, in plain words",
        }
    } else if one["connected"] == true && one["remote_ok"] != true {
        "it runs only on the machine that keeps it: a thread there may use it"
    } else if one["connected"] == true {
        "ask for it: `integration_request_access`"
    } else {
        "suggest connecting it to the owner, in plain words"
    }
}

/// `integration_suggest`.
async fn suggest(way: &WayIn, thread: &ThreadId, args: &Value) -> Result<Value, String> {
    let task = text_arg(args, "task").ok_or("say the `task`")?.to_owned();
    // The built-ins and the owner's approved plugins: one in test, or held
    // back, is never suggested.
    let known = way.custom_plugins.for_agents();
    let (code_sign_in, connected) = (way.offers_feature(CODE_SIGN_IN), connected_ids(way).await?);
    let dev_clis = way.offers_feature(DEV_CLIS_SIGN_IN);
    let renders = way.offers_feature(media_render::FEATURE);
    let leases = way.offers_feature(vault_lease::FEATURE);
    // Where drafts are not offered, what is said of one says nothing of them.
    let drafts = way.offers_feature(outward_email_cal::OUTWARD_EMAIL_CAL_DRAFTS_FEATURE);
    let said = |entry: &Entry| if drafts { entry.clone() } else { outward_email_cal::before_drafts(entry).into_owned() };
    let ranked: Vec<(usize, Entry)> = rank_among(&known, &task, |e| !is_withheld_built_in(&e.id, dev_clis) && told_of(e, code_sign_in, &connected)).into_iter().map(|(score, e)| (score, said(e))).collect();
    let (id, now) = (thread.clone(), way.clock.now());
    let tokens = crate::remote_mcp::RemoteMcpTokenStore::new(way.keys.clone());
    let suggested = way
        .record
        .read(move |store| {
            let Some(row) = store.find::<Thread>(id.as_str())? else { return Ok(None) };
            let runtime = crate::access_policy::runtime_of(store, &row)?;
            let in_vm = crate::file_write::runs_in_vm(store, &row)?;
            let connections = store.all::<IntegrationConnectionRow>()?;
            let profiles = store.all::<IntegrationProfileRow>()?;
            let mut out = Vec::new();
            for (_, entry) in &ranked {
                let mut one = described(store, entry, &id, runtime.as_ref(), &connections, &profiles, Some(&tokens), now)?;
                // A thread on the machine that keeps it may still ask.
                let on_host = matches!(runtime.as_ref(), Some(EffectiveRuntime::Node { node }) if hosts_of(&connections, &profiles, &entry.id, None).contains(node));
                let next = if on_host && one["connected"] == true && one["usable"].as_array().is_some_and(Vec::is_empty) { "ask for it: `integration_request_access`" } else { next_step(entry, &one, in_vm) };
                one["next"] = json!(next);
                if let Some(fields) = one.as_object_mut() {
                    fields.extend(guidance(entry));
                    if !renders {
                        fields.remove("safety_notes");
                        fields.extend(usage_hints(entry, renders));
                    }
                    if !leases {
                        vault_lease::leave_out_unlock(fields);
                    }
                }
                out.push(one);
            }
            Ok(Some(out))
        })
        .await
        .map_err(|err| err.to_string())?
        .ok_or_else(|| format!("there is no thread {thread}"))?;
    say_suggestion(way, thread, args, &suggested);
    Ok(json!({ "suggestions": suggested }))
}

/// A number for each suggestion said into a transcript in this run of the
/// hub, so no two share a key.
static SUGGEST_ENTRY_NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// The transcript entry of a suggestion (`integration_suggest`), offering
/// what the card of a direct call offers (`readSuggestion` in the client's
/// `ThreadSuggestCard.tsx`), so a call from inside a Code Mode script shows
/// the same card: the integrations the agent named (`integrations` or
/// `integration`), else the best one suggested that is not connected, alone
/// (a ranked list is the catalog's guess, not the agent's ask), else, where
/// every one is connected, those, said connected. One held back
/// ([`is_withheld_built_in`]; `dev_clis` as there) is never shown, though the
/// agent named it. Its reason is the agent's own words (`reason`, else `task`, else
/// `summary`). None where there is nothing to offer.
fn suggestion_entry(args: &Value, suggested: &[Value], dev_clis: bool) -> Option<pill_proto::transcript::EntryBody> {
    let id_of = |v: &Value| -> Option<String> {
        let id = match v {
            Value::String(id) => Some(id.as_str()),
            _ => ["id", "integration", "catalog_id"].iter().find_map(|key| v.get(*key).and_then(Value::as_str)),
        };
        id.map(str::trim).filter(|id| !id.is_empty()).map(str::to_owned)
    };
    let ids = |v: Option<&Value>| -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let listed: Vec<&Value> = match v {
            Some(Value::Array(items)) => items.iter().collect(),
            Some(one @ Value::String(_)) => vec![one],
            _ => Vec::new(),
        };
        for id in listed.into_iter().filter_map(id_of) {
            if !out.contains(&id) {
                out.push(id);
            }
        }
        out
    };
    let mut named = ids(args.get("integrations").or_else(|| args.get("integration")));
    if !named.is_empty() {
        named.retain(|id| !is_withheld_built_in(id, dev_clis));
        // Only ones held back: no card, never another in their place.
        if named.is_empty() {
            return None;
        }
    }
    let connected = |one: &&Value| one.get("connected") == Some(&Value::Bool(true));
    let offered: Vec<String> = suggested.iter().filter(|one| !connected(one)).filter_map(id_of).take(1).collect();
    let already: Vec<String> = suggested.iter().filter(connected).filter_map(id_of).collect();
    let (integrations, connected) = if !named.is_empty() || !offered.is_empty() {
        let integrations = if named.is_empty() { offered } else { named };
        let connected = already.into_iter().filter(|id| integrations.contains(id)).collect();
        (integrations, connected)
    } else {
        (already.clone(), already)
    };
    if integrations.is_empty() {
        return None;
    }
    let reason = ["reason", "task", "summary"].iter().find_map(|key| args.get(*key).and_then(Value::as_str)).unwrap_or_default().trim().to_owned();
    Some(pill_proto::transcript::EntryBody::IntegrationSuggest { integrations, connected, reason, state: Some("open".into()) })
}

/// Says a suggestion into the calling thread's transcript as an entry of
/// its own, so its card shows with what it named whether the agent called
/// the tool directly or from inside a Code Mode script (whose calls the
/// thread never shows as tool calls of their own). Only on what runs the
/// thread, where that reads such an entry
/// ([`pill_proto::wire::INTEGRATION_SUGGEST_ENTRY_FEATURE`]) and takes the
/// hub's entries ([`crate::consult::send_thread_entry`]): an older node
/// would not read the frame at all. Anywhere else the call's answer is all
/// there is, as before.
fn say_suggestion(way: &WayIn, thread: &ThreadId, args: &Value, suggested: &[Value]) {
    let Some(entry) = suggestion_entry(args, suggested, way.offers_feature(DEV_CLIS_SIGN_IN)) else { return };
    let Some(nodes) = way.places.nodes.get() else { return };
    let Some(runner) = way.transcripts.view(thread).and_then(|view| view.runner()) else { return };
    if !nodes.says(&runner, pill_proto::wire::INTEGRATION_SUGGEST_ENTRY_FEATURE) {
        return;
    }
    let now = way.clock.now();
    let key = format!("integration_suggest:{now}.{}", SUGGEST_ENTRY_NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
    // Where the thread's runner takes no entries of the hub's, nothing is
    // sent: the call's answer is all there is.
    let _ = crate::consult::send_thread_entry(nodes, &way.transcripts, now, thread, &key, false, entry);
}

/// The machines that keep an integration, or one of its profiles: the
/// profile's, else the connection's; for the whole integration, the
/// connection's and every profile's.
pub fn hosts_of(connections: &[IntegrationConnectionRow], profiles: &[IntegrationProfileRow], integration: &str, profile: Option<&IntegrationProfileRow>) -> Vec<NodeId> {
    let connection = connections.iter().find(|c| c.integration_id == integration);
    let mut hosts: Vec<NodeId> = match profile {
        Some(p) => pair_node(connection, Some(p)).into_iter().collect(),
        None => connection
            .and_then(|c| c.default_node_id.clone())
            .into_iter()
            .chain(profiles.iter().filter(|p| p.integration_id == integration).filter_map(|p| p.node_id.clone()))
            .collect(),
    };
    hosts.sort();
    hosts.dedup();
    hosts
}

/// Whether a thread at `runtime` could ever use an integration kept on
/// `hosts` that its owner turned off for other machines: only on one of them
/// (or, with none chosen yet, on a machine at all). A hosted MCP server
/// (`remote_mcp`) is the hub's to call, never a machine's: from anywhere.
/// `Err` names where it runs.
pub fn reachable_from(entry: &Entry, proxy_allowed: bool, hosts: &[NodeId], names: &[String], runtime: Option<&EffectiveRuntime>) -> Result<(), String> {
    if proxy_allowed || entry.manifest.runtime.mode == RuntimeMode::RemoteMcp {
        return Ok(());
    }
    let on = match runtime {
        Some(EffectiveRuntime::Node { node }) => Some(node),
        _ => None,
    };
    let fits = match on {
        Some(node) => hosts.is_empty() || hosts.contains(node),
        None => false,
    };
    if fits {
        return Ok(());
    }
    let place = if names.is_empty() { "a machine of the owner's".to_owned() } else { names.join(" or ") };
    Err(format!(
        "{} runs only on {place}, the machine that keeps it: its owner turned off Other machines and sandboxes, so no grant lets this thread use it",
        entry.name()
    ))
}

/// A thread elsewhere that may use an integration whose owner turned off
/// Other machines and sandboxes (`#26009`): the owner is asked, once, to
/// turn it back on (`integration.update`, `proxy_allowed: true`, as the
/// thread's setting: the owner's yes applies it as theirs). An ask still
/// open for the same thread and connection is said again, never raised
/// twice. What the thread is told: asked, the ask, and to call again once
/// it is answered.
async fn ask_to_reach(way: &WayIn, thread: &ThreadId, entry: &Entry, connection: &pill_proto::IntegrationConnectionId) -> Result<Value, String> {
    // One at a time per thread and connection: two calls at once never
    // raise two asks for the same thing (Review 1 P2-3).
    let lock = reach_lock(thread, connection);
    let _held = lock.lock().await;
    let (by, conn) = (thread.clone(), connection.clone());
    let (open, refused) = way
        .record
        .read(move |store| {
            let asks = store.all::<pill_proto::Ask>()?;
            let since = proxy_changed_at(store, &conn)?;
            Ok((open_reach_ask(&asks, &by, &conn), refused_reach(&asks, &by, &conn, since)))
        })
        .await
        .map_err(|err| err.to_string())?;
    let ask = match (open, refused) {
        (Some(ask), _) => ask,
        // Its owner said no to this thread since the switch last moved:
        // told so, never asked again until it moves.
        (None, true) => {
            return Ok(json!({
                "asked": false,
                "refused": true,
                "integration": entry.id,
                "proxy_allowed": false,
                "why": format!("{} runs only on the machine that keeps it: its owner said no to other machines and sandboxes. Use it from that machine, or work without it", entry.name()),
            }));
        }
        (None, false) => {
            let command = Command::IntegrationUpdate(pill_proto::IntegrationUpdate { label: Some(display_name(entry)), connection: connection.clone(), default_node: None, way: None, vault: None, enabled: None, proxy_allowed: Some(true), clear: Vec::new(), reset_unchecked: Vec::new() });
            let id = way.command_id("integration-reach", &format!("{thread}:{connection}"));
            let applied = way.record.apply(pill_proto::Envelope::new(id, Actor::Thread { thread: thread.clone() }, command)).await.map_err(|err| err.to_string())?;
            match applied.output {
                pill_proto::Output::Raised { ask } => ask.id,
                // So already, or applied outright: it may be reached now.
                _ => return Ok(json!({ "asked": false, "integration": entry.id, "proxy_allowed": true, "why": format!("{} may be used from other machines and sandboxes again: call it again", entry.name()) })),
            }
        }
    };
    Ok(json!({
        "asked": true,
        "ask": ask,
        "integration": entry.id,
        "proxy_allowed": false,
        "why": format!("{} runs only on the machine that keeps it: its owner turned off Other machines and sandboxes, and is asked to turn it back on. Wait for the answer, then call again", entry.name()),
    }))
}

/// The locks [`ask_to_reach`] holds, by thread and connection, kept only
/// while one is held.
type ReachLocks = std::collections::HashMap<(ThreadId, pill_proto::IntegrationConnectionId), std::sync::Weak<tokio::sync::Mutex<()>>>;

/// The lock [`ask_to_reach`] holds for one thread and connection.
fn reach_lock(thread: &ThreadId, connection: &pill_proto::IntegrationConnectionId) -> std::sync::Arc<tokio::sync::Mutex<()>> {
    static LOCKS: OnceLock<std::sync::Mutex<ReachLocks>> = OnceLock::new();
    let mut locks = LOCKS.get_or_init(Default::default).lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    locks.retain(|_, held| held.strong_count() > 0);
    let key = (thread.clone(), connection.clone());
    if let Some(lock) = locks.get(&key).and_then(std::sync::Weak::upgrade) {
        return lock;
    }
    let lock = std::sync::Arc::new(tokio::sync::Mutex::new(()));
    locks.insert(key, std::sync::Arc::downgrade(&lock));
    lock
}

/// When `connection`'s "Other machines and sandboxes" switch last moved
/// (Review 2 m-1): its newest `IntegrationUpdated` that changed
/// `proxy_allowed`, so a write to its machine, route or vault never lapses
/// an owner's no. History compacted away falls back to its last write at
/// all: a no then lapses sooner, never sticks past a move.
pub fn proxy_changed_at(store: &SqliteStore, connection: &pill_proto::IntegrationConnectionId) -> Result<pill_proto::Millis, pill_record::StoreError> {
    use pill_record::RecordStore;
    let Some(row) = store.find::<IntegrationConnectionRow>(connection.as_str())? else { return Ok(0) };
    let at = store
        .events_of(&pill_proto::RowRef::new(pill_proto::RowKind::IntegrationConnection, connection.to_string()), pill_proto::EventKind::IntegrationUpdated)?
        .into_iter()
        .rev()
        .find(|event| event.detail["changed"].as_array().is_some_and(|changed| changed.iter().any(|field| field == "proxy_allowed")))
        .map_or(row.updated_at, |event| event.at);
    Ok(at)
}

/// Whether the owner said no to `thread`'s ask to turn Other machines and
/// sandboxes back on for `connection`, at or after `since` (the
/// connection's last change): a no stands until the switch moves again.
pub fn refused_reach(asks: &[pill_proto::Ask], thread: &ThreadId, connection: &pill_proto::IntegrationConnectionId, since: pill_proto::Millis) -> bool {
    asks.iter().filter(|ask| ask.thread.as_ref() == Some(thread)).any(|ask| {
        ask.parts.iter().any(|part| {
            part.answer.as_ref().is_some_and(|given| matches!(given.value, pill_proto::AnswerValue::No) && given.at >= since)
                && matches!(&part.spec, pill_proto::PartSpec::Change { of: Some(pill_proto::ChangeOf::Setting { command }), .. }
                    if matches!(command.as_ref(), Command::IntegrationUpdate(u) if &u.connection == connection && u.proxy_allowed == Some(true)))
        })
    })
}

/// The open ask `thread` raised to turn Other machines and sandboxes back
/// on for `connection` ([`ask_to_reach`]), if there is one.
pub fn open_reach_ask(asks: &[pill_proto::Ask], thread: &ThreadId, connection: &pill_proto::IntegrationConnectionId) -> Option<pill_proto::AskId> {
    asks.iter()
        .find(|ask| {
            matches!(ask.state, pill_proto::AskState::Open)
                && ask.thread.as_ref() == Some(thread)
                && ask.parts.iter().any(|part| {
                    part.answer.is_none()
                        && matches!(&part.spec, pill_proto::PartSpec::Change { of: Some(pill_proto::ChangeOf::Setting { command }), .. }
                            if matches!(command.as_ref(), Command::IntegrationUpdate(u) if &u.connection == connection && u.proxy_allowed == Some(true)))
                })
        })
        .map(|ask| ask.id.clone())
}

/// The command id `hub.integration_migrate_proxy_default` is always sent
/// under. The record keeps a mark of its own
/// (`Workspace::integrations_proxy_default_migrated`), so it is done once
/// even after the command log forgets this id.
pub const MIGRATE_PROXY_DEFAULT_ID: &str = "migrate-integrations-proxy-default-v1";

/// The key the owner's one notice of the change is posted under: told once.
pub const PROXY_DEFAULT_NOTICE_KEY: &str = "integrations-proxy-default-v1";

/// What a person calls an integration: its display name, else its name.
fn display_name(entry: &Entry) -> String {
    entry.raw.get("display_name").as_ref().and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).unwrap_or_else(|| entry.name()).to_owned()
}

/// The connections the move to on-by-default (`#26009`) opens to other
/// machines and sandboxes, sorted by name: each enabled, its owner having
/// said nothing (`proxy_allowed` none), and unreachable from elsewhere
/// before, as the old rule read it: a hosted server never (the hub called
/// it from anywhere already), a CLI or a confined `stdio_mcp` server unless
/// its manifest opted in with `"proxy_allowed": true`, and an unconfined
/// one (Dia, Flighty) always. One its owner turned off stays off, and one
/// the catalog does not know is left out.
pub fn proxy_default_turned_on(catalog: &Catalog, connections: &[IntegrationConnectionRow]) -> Vec<(String, pill_proto::IntegrationConnectionId)> {
    let opted_in = |entry: &Entry| entry.raw.get("runtime").as_ref().and_then(|runtime| runtime.get("proxy_allowed")).and_then(Value::as_bool) == Some(true);
    let was_reachable = |entry: &Entry| match entry.manifest.runtime.mode {
        RuntimeMode::RemoteMcp => true,
        RuntimeMode::StdioMcp if entry.machine_local() || !mcp_confined(entry) => false,
        RuntimeMode::StdioMcp | RuntimeMode::Cli => opted_in(entry),
    };
    let mut turned: Vec<(String, pill_proto::IntegrationConnectionId)> = connections
        .iter()
        .filter(|c| c.enabled && c.proxy_allowed.is_none())
        .filter_map(|c| catalog.get(&c.integration_id.to_lowercase()).filter(|entry| !was_reachable(entry)).map(|entry| (display_name(entry), c.id.clone())))
        .collect();
    turned.sort();
    turned.dedup();
    turned
}

/// The owner's notice of the move to on-by-default, naming what it turned on.
pub fn proxy_default_notice(turned_on: &[String]) -> String {
    format!(
        "Connected integrations now work from your other machines and cloud sandboxes by default. Each still runs on the machine that keeps it; Pill never copies your sign-in files or saved secrets to other machines or sandboxes, and agents still need a project access grant before calling it.\n\nNow on for other machines and sandboxes: {}.\n\nTo keep one on its own machine, open Settings → Integrations and turn off Other machines and sandboxes.",
        turned_on.join(", ")
    )
}

/// What one start's [`migrate_proxy_default`] did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProxyDefaultMove {
    /// Done before (a new workspace, or an earlier start): nothing sent.
    AlreadyDone,
    /// Recorded now; it opened nothing, so nothing was told.
    Recorded,
    /// Recorded now, and the owner told once of what it opened, by name.
    Told(Vec<String>),
    /// Recorded now, but the notice of what it opened, by name, could not
    /// be written: the owner was not told, and no later start tells them.
    NoticeFailed(Vec<String>),
    /// It could not be read or written: the next start tries again.
    Failed(String),
}

/// Records the move to on-by-default for other machines and sandboxes
/// (`hub.integration_migrate_proxy_default`), once per record, naming the
/// connections it opens, and tells the owner once when it opened any. A
/// record marked done already sends nothing (Review 2 P2-A): a later start
/// that would name other connections never meets its own command id.
pub async fn migrate_proxy_default(record: &crate::record::Record, catalog: &Catalog) -> ProxyDefaultMove {
    migrate_proxy_default_lazy(record, || catalog).await
}

/// [`migrate_proxy_default`], asking for the catalog only where a connection
/// is kept that it may turn on: a start with none, or done before, never
/// reads the built-ins' manifests for it.
pub async fn migrate_proxy_default_lazy<C: std::ops::Deref<Target = Catalog>>(record: &crate::record::Record, catalog: impl FnOnce() -> C) -> ProxyDefaultMove {
    let read = record
        .read(|store| {
            let done = store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)?.is_none_or(|w| w.integrations_proxy_default_migrated);
            Ok((done, if done { Vec::new() } else { store.all::<IntegrationConnectionRow>()? }))
        })
        .await;
    let connections = match read {
        Ok((true, _)) => return ProxyDefaultMove::AlreadyDone,
        Ok((false, rows)) => rows,
        Err(err) => {
            eprintln!("pill-hub: integrations were not turned on for other machines: {err}");
            return ProxyDefaultMove::Failed(err.to_string());
        }
    };
    let turned = if connections.is_empty() { Vec::new() } else { proxy_default_turned_on(&catalog(), &connections) };
    let command = Command::HubIntegrationMigrateProxyDefault(pill_proto::IntegrationMigrateProxyDefault { turned_on: turned.iter().map(|(_, id)| id.clone()).collect() });
    match record.hub(MIGRATE_PROXY_DEFAULT_ID, command).await {
        Ok(applied) if applied.replayed || matches!(applied.output, pill_proto::Output::Skipped { .. }) => ProxyDefaultMove::AlreadyDone,
        Ok(_) if turned.is_empty() => ProxyDefaultMove::Recorded,
        Ok(_) => {
            let names: Vec<String> = turned.into_iter().map(|(name, _)| name).collect();
            eprintln!("pill-hub: integrations turned on for other machines and sandboxes: {}", names.join(", "));
            let key = PROXY_DEFAULT_NOTICE_KEY.to_owned();
            let notice = Command::NoticePost(pill_proto::command::NoticePost { deliverables: Vec::new(), links: Vec::new(), id: None, text: proxy_default_notice(&names), key: Some(key.clone()), project: None, thread: None, supersedes: Vec::new() });
            if let Err(err) = record.hub(format!("notice:{key}"), notice).await {
                eprintln!("pill-hub: the notice of integrations on for other machines could not be written: {err}");
                return ProxyDefaultMove::NoticeFailed(names);
            }
            ProxyDefaultMove::Told(names)
        }
        Err(err) => {
            eprintln!("pill-hub: integrations were not turned on for other machines: {err}");
            ProxyDefaultMove::Failed(err.to_string())
        }
    }
}

/// Where an entry comes from, as the record keeps it on its connection.
fn record_tier(entry: &Entry) -> pill_proto::IntegrationTier {
    use pill_plugin::integration::IntegrationTier as Said;
    match entry.manifest.tier {
        Said::OpenSourceCli => pill_proto::IntegrationTier::OpenSourceCli,
        Said::OpenSourceMcp => pill_proto::IntegrationTier::OpenSourceMcp,
        Said::OfficialRemoteMcp => pill_proto::IntegrationTier::OfficialRemoteMcp,
        Said::Custom => pill_proto::IntegrationTier::Custom,
    }
}

/// The command id `hub.integration_sync_catalog` is sent under at a start,
/// with the start's time after it, and each profile's sign-out found then,
/// with its id after that: run at every start, as any release may move a
/// manifest.
pub const SYNC_CATALOG_ID: &str = "integration-sync-catalog-v1";

/// The connected built-ins whose rows no longer say what their manifests
/// do: a connection's tier or levels, its or a profile's machine for a
/// hosted server (which runs on none), a way in no longer named, or a
/// profile above every offered level at or below its own. Never one of the
/// owner's plugins, by the row's word or the catalog's, nor one the catalog
/// does not hold.
pub fn catalog_drift(catalog: &Catalog, connections: &[IntegrationConnectionRow], profiles: &[IntegrationProfileRow]) -> Vec<pill_proto::IntegrationCatalogSyncEntry> {
    let custom = pill_proto::IntegrationTier::Custom;
    connections
        .iter()
        .filter(|c| c.tier != custom)
        .filter_map(|c| {
            let entry = catalog.get(&c.integration_id.to_lowercase())?;
            let (tier, offered) = (record_tier(entry), entry.offered_tiers());
            if tier == custom {
                return None;
            }
            let hosted = entry.manifest.runtime.mode == RuntimeMode::RemoteMcp;
            let ways: Vec<String> = entry.manifest.auth.providers.iter().map(|way| way.id.clone()).collect();
            let drifted = c.tier != tier
                || c.capability_tiers != offered
                || (hosted && c.default_node_id.is_some())
                || profiles.iter().filter(|p| p.integration_id == c.integration_id).any(|p| {
                    (hosted && p.node_id.is_some()) || p.provider.as_ref().is_some_and(|way| !ways.contains(way)) || clamp_to_offered(&offered, p.capability_tier).is_some_and(|held| held != p.capability_tier)
                });
            drifted.then(|| pill_proto::IntegrationCatalogSyncEntry { connection: c.id.clone(), tier, capability_tiers: offered, clear_default_node: hosted, valid_providers: Some(ways), clear_profile_nodes: hosted })
        })
        .collect()
}

/// Whether a drifted connection was kept by a manifest that did not run the
/// vendor's hosted server. The kept `tier` alone does not tell: the app
/// never named one, so a server hosted all along was kept as a CLI's too.
/// Its levels were always the manifest's of its day, so other levels say
/// the manifest itself changed. Where neither tells, it is not said.
fn moved_to_hosted(connection: &IntegrationConnectionRow, now: &pill_proto::IntegrationCatalogSyncEntry) -> bool {
    let hosted = pill_proto::IntegrationTier::OfficialRemoteMcp;
    now.tier == hosted && connection.tier != hosted && !connection.capability_tiers.is_empty() && connection.capability_tiers != now.capability_tiers
}

/// What one start's [`sync_catalog`] did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CatalogSync {
    /// The record's rows were brought to the catalog's manifests.
    pub synced: bool,
    /// The profiles found signed out, by id.
    pub expired: Vec<pill_proto::IntegrationProfileId>,
}

/// Brings connected built-ins to the manifests this hub ships
/// (`hub.integration_sync_catalog`), then marks each profile of a hosted
/// server that says it is signed in, with no sign-in kept for any server it
/// reaches, as signed out: at once, so the owner is told on the health
/// loop's first pass, not once its next check is due. So is a profile run on
/// a machine whose way in its manifest dropped, which no check may be able
/// to plan any more. The owner's own plugins are left to those checks. Run
/// at every start; with nothing changed it sends nothing.
pub async fn sync_catalog(record: &crate::record::Record, catalog: &Catalog, keys: &std::sync::Arc<crate::keys::Keys>) -> CatalogSync {
    sync_catalog_lazy(record, || catalog, keys).await
}

/// [`sync_catalog`], asking for the catalog only where a connection or a
/// profile is kept to hold to it: a start with neither never reads the
/// built-ins' manifests for it.
pub async fn sync_catalog_lazy<C: std::ops::Deref<Target = Catalog>>(record: &crate::record::Record, catalog: impl FnOnce() -> C, keys: &std::sync::Arc<crate::keys::Keys>) -> CatalogSync {
    let mut did = CatalogSync::default();
    let rows = || record.read(|store| Ok((store.all::<IntegrationConnectionRow>()?, store.all::<IntegrationProfileRow>()?)));
    let (connections, profiles) = match rows().await {
        Ok(rows) => rows,
        Err(err) => {
            eprintln!("pill-hub: connected integrations were not held to the catalog: {err}");
            return did;
        }
    };
    if connections.is_empty() && profiles.is_empty() {
        return did;
    }
    let catalog = catalog();
    let catalog: &Catalog = &catalog;
    let now = record.now();
    let entries = catalog_drift(catalog, &connections, &profiles);
    let mut moved: BTreeSet<String> = entries.iter().filter_map(|entry| connections.iter().find(|c| c.id == entry.connection && moved_to_hosted(c, entry))).map(|c| c.integration_id.clone()).collect();
    // The profiles whose way in goes with the sync, where the integration
    // still signs in; a hosted server's are looked over by their sign-in.
    let mut cleared: Vec<pill_proto::IntegrationProfileId> = Vec::new();
    for entry in entries.iter().filter(|entry| !entry.clear_profile_nodes) {
        let (Some(c), Some(ways)) = (connections.iter().find(|c| c.id == entry.connection), &entry.valid_providers) else { continue };
        if starts_unchecked(catalog, &c.integration_id.to_lowercase(), None) {
            cleared.extend(profiles.iter().filter(|p| p.integration_id == c.integration_id && p.provider.as_ref().is_some_and(|way| !ways.contains(way))).map(|p| p.id.clone()));
        }
    }
    if !entries.is_empty() {
        let command = Command::HubIntegrationSyncCatalog(pill_proto::IntegrationSyncCatalog { entries });
        match record.hub(format!("{SYNC_CATALOG_ID}:{now}"), command).await {
            Ok(applied) if applied.replayed || matches!(applied.output, pill_proto::Output::Skipped { .. }) => {}
            Ok(_) => {
                did.synced = true;
                eprintln!("pill-hub: connected integrations were brought to the manifests this hub ships");
            }
            Err(err) => eprintln!("pill-hub: connected integrations were not brought to the manifests this hub ships: {err}"),
        }
    }
    // Neither is so where the sync did not go through.
    if !did.synced {
        moved.clear();
        cleared.clear();
    }
    // Read again: a way in or a machine may have gone with the sync.
    let (connections, profiles) = match rows().await {
        Ok(rows) => rows,
        Err(err) => {
            eprintln!("pill-hub: hosted integrations' sign-ins were not looked over: {err}");
            return did;
        }
    };
    let mut found = Vec::new();
    for row in profiles.iter().filter(|p| cleared.contains(&p.id) && p.auth_state.usable()) {
        let Some(entry) = catalog.get(&row.integration_id.to_lowercase()) else { continue };
        let why = format!("{} no longer signs in the way this profile did — sign in again in Settings → Integrations", display_name(entry));
        // Said once, as the sync clears it once: of a paused one too, with
        // no incident to tell the owner of.
        let paused = !connections.iter().any(|c| c.integration_id == row.integration_id && c.enabled);
        found.push(pill_proto::IntegrationProfileChecked { quiet: paused, ..pill_proto::IntegrationProfileChecked::found(row.id.clone(), pill_proto::ProfileAuthState::Expired, Some(why)) });
    }
    let tokens = crate::remote_mcp::RemoteMcpTokenStore::new(keys.clone());
    let custom = pill_proto::IntegrationTier::Custom;
    for connection in connections.iter().filter(|c| c.enabled && c.tier != custom) {
        let Some(entry) = catalog.get(&connection.integration_id.to_lowercase()).filter(|entry| entry.manifest.runtime.mode == RuntimeMode::RemoteMcp && record_tier(entry) != custom) else { continue };
        for row in profiles.iter().filter(|p| p.integration_id == connection.integration_id && p.auth_state.usable()) {
            if !hosted_signs_in(entry, row.provider.as_deref()) || crate::mcp_proxy::remote_ready(entry, Some(row), Some(&tokens)) {
                continue;
            }
            let name = display_name(entry);
            let why = if moved.contains(&connection.integration_id) { format!("{name} moved to hosted sign-in — sign in again in Settings → Integrations") } else { format!("{name} is not signed in — sign in again in Settings → Integrations") };
            found.push(pill_proto::IntegrationProfileChecked::found(row.id.clone(), pill_proto::ProfileAuthState::Expired, Some(why)));
        }
    }
    for checked in found {
        let profile = checked.profile.clone();
        match record.hub(format!("{SYNC_CATALOG_ID}:{now}:{profile}"), Command::HubIntegrationProfileChecked(checked)).await {
            Ok(_) => did.expired.push(profile),
            Err(err) => eprintln!("pill-hub: the integration profile {profile} was not marked signed out: {err}"),
        }
    }
    did
}

/// The level an access request that names none asks for: the most the
/// manifest offers (`admin` of three, `standard` of `read_only` and
/// `standard`; none offered: `standard`).
pub fn default_request_tier(offered: &[CapabilityTier]) -> CapabilityTier {
    highest_offered_tier(offered)
}

/// `integration_request_access`: the record keeps the request with the
/// thread's own place, for the owner to answer.
async fn request_access(way: &WayIn, thread: &ThreadId, args: &Value) -> Result<Value, String> {
    let integration = text_arg(args, "integration").ok_or("name the `integration`, by its id")?.to_lowercase();
    let reason = text_arg(args, "reason").ok_or("say why (`reason`): the owner reads it")?.to_owned();
    let entry = way.custom_plugins.for_agents().get(&integration).cloned();
    // One of the owner's plugins still in test, or kept but no longer
    // passing its checks, is not one an agent may ask for: said as any
    // integration not in the catalog is.
    if entry.is_none() && way.custom_plugins.kept_as(&integration).is_some() {
        return Err(format!("no integration `{integration}` in the catalog: `integration_catalog` lists them"));
    }
    // Asked within the manifest's levels: none named, the most it offers;
    // one it does not offer is refused before any card is made.
    let offered = entry.as_ref().map(Entry::offered_tiers).unwrap_or_default();
    let requested_tier = match text_arg(args, "tier") {
        None => default_request_tier(&offered),
        Some(tier) => serde_json::from_value::<CapabilityTier>(json!(tier)).map_err(|_| "`tier` is `read_only`, `standard` or `admin`".to_owned())?,
    };
    if !tier_offered(&offered, requested_tier) {
        return Err(format!("{integration} offers only {}: ask for one of them (`tier`)", format_offered_tiers(&offered)));
    }
    let named = text_arg(args, "profile").map(str::to_owned);
    let (id, key, now, kept) = (thread.clone(), integration.clone(), way.clock.now(), entry.clone());
    let dev_clis = way.offers_feature(DEV_CLIS_SIGN_IN);
    let asked = way
        .record
        .read(move |store| {
            let Some(row) = store.find::<Thread>(id.as_str())? else { return Ok(Err(format!("there is no thread {id}"))) };
            let runtime = crate::access_policy::runtime_of(store, &row)?;
            // A thread whose runtime is not known uses nothing, and is told
            // so before any card is made for the owner (`#11571` note 7).
            if runtime.is_none() {
                return Ok(Err(RUNTIME_UNKNOWN.to_owned()));
            }
            let connections = store.all::<IntegrationConnectionRow>()?;
            // One held back is never one to suggest connecting instead, as
            // the record says of any other not connected.
            if is_withheld_built_in(&key, dev_clis) && !connections.iter().any(|c| c.integration_id == key) {
                return Ok(Err(not_connected(&key, dev_clis)));
            }
            let profiles: Vec<IntegrationProfileRow> = store.all::<IntegrationProfileRow>()?.into_iter().filter(|p| p.integration_id == key).collect();
            // A profile is asked for by name; one not found is said so with
            // no other's name.
            let profile = match named.as_deref() {
                None => None,
                Some(named) => match profiles.iter().find(|p| p.id.as_str() == named || p.slug.eq_ignore_ascii_case(named) || p.name.eq_ignore_ascii_case(named)) {
                    Some(p) => Some(p.clone()),
                    None => return Ok(Err(format!("{key} has no profile {named:?} to ask for: ask for the whole integration instead"))),
                },
            };
            // A grant alone could never let this thread reach a tool kept
            // elsewhere that its owner turned off for other machines.
            if let Some(entry) = &entry {
                let hosts = hosts_of(&connections, &profiles, &key, profile.as_ref());
                let mut names = Vec::new();
                for host in &hosts {
                    names.push(store.find::<pill_proto::Node>(host.as_str())?.map_or_else(|| host.to_string(), |n| n.name));
                }
                let connection = connections.iter().find(|c| c.integration_id == key);
                let remote_ok = reach_allowed(entry, connection);
                if let Err(why) = reachable_from(entry, remote_ok, &hosts, &names, runtime.as_ref()) {
                    // Its owner turned off Other machines and sandboxes
                    // (`#26009`): a thread that may use it already asks the
                    // owner to turn it back on; one that may not asks for
                    // it as any thread does, and the owner's card offers to
                    // turn it back on with the grant.
                    let Some(off) = connection.filter(|c| c.proxy_allowed == Some(false)) else { return Ok(Err(why)) };
                    if !usable(store, &id, &key, &profiles, runtime.as_ref(), now)?.is_empty() {
                        // Asked only where a machine keeps it (Review 1 m2):
                        // with none, the switch would open nothing.
                        if hosts.is_empty() {
                            return Ok(Err(why));
                        }
                        return Ok(Ok(Err((off.id.clone(), hosts, why))));
                    }
                }
            }
            Ok(Ok(Ok(profile.map(|p| p.id))))
        })
        .await
        .map_err(|err| err.to_string())??;
    let profile = match asked {
        Ok(profile) => profile,
        Err((connection, hosts, why)) => {
            let entry = kept.ok_or_else(|| format!("no integration `{integration}` in the catalog: `integration_catalog` lists them"))?;
            // A tool runs held in its host's own sandbox from elsewhere: a
            // host that cannot hold it is told, never asked for (m2).
            let offline = runs_offline(&entry.manifest);
            let lets_in = |host: &NodeId| way.files.get().is_some_and(|files| files.lets_tool_in(host, offline));
            if entry.manifest.runtime.mode == RuntimeMode::Cli && !hosts.iter().all(lets_in) {
                return Err(why);
            }
            return ask_to_reach(way, thread, &entry, &connection).await;
        }
    };
    let all_profiles = profile.is_none();
    let command = Command::HubIntegrationRequestAccess(IntegrationRequestAccess { thread: thread.clone(), integration_id: integration.clone(), profile, all_profiles, requested_tier, reason, blocking: false });
    let applied = way.record.hub(request_command_id(way, thread, &integration), command).await.map_err(|err| err.to_string())?;
    // The level the record keeps it at, held to the profile's own (or the
    // highest signed-in profile's): what the agent was asked for, never
    // the default it named none for. Nothing kept (already given or
    // asked): the level asked.
    let tier = asked_tier_of(&applied).unwrap_or_else(|| requested_tier.as_str().to_owned());
    Ok(json!({ "asked": true, "integration": integration, "tier": tier, "output": applied.output }))
}

/// The level an access request was kept at, from the record's event.
fn asked_tier_of(applied: &pill_proto::Applied) -> Option<String> {
    applied.events.iter().find(|e| e.kind == pill_proto::EventKind::IntegrationAccessRequested).and_then(|e| e.detail.get("tier")).and_then(Value::as_str).map(str::to_owned)
}

/// An access request's command id: a fresh ULID each time, never the
/// clock alone, so two asks from one thread in one millisecond are two
/// requests. On the clock alone the second shared the first's id: the same
/// ask was taken for a replay and dropped, a different one (another tier
/// or reason) refused outright as `IdReused` (IC-3 follow-up Minor #2, as
/// M-c).
fn request_command_id(way: &WayIn, thread: &ThreadId, integration: &str) -> String {
    way.command_id("integration-request", &format!("{thread}:{integration}"))
}

// ------------------------------------------------- a member's tier choices

/// Whether a JSON field is left out or `null`.
fn unsaid(map: &serde_json::Map<String, Value>, key: &str) -> bool {
    map.get(key).is_none_or(Value::is_null)
}

/// A member's `integration.profile_add` or `integration.set_access` with
/// its level left out, filled in from `catalog` before the command is
/// read: the most level the manifest offers (`admin` of three, `standard`
/// of `read_only` and `standard`, `read_only` of `read_only` alone). A
/// level said outright is kept, and one not offered is still refused
/// ([`check_member_command`]); an integration that offers no levels is
/// left to the command's own default (`standard`). A place's grant of a
/// named profile is held to that profile's own level as `profile_tier`
/// reads it (by id or slug), since a place is never given a profile past
/// its own: a profile it does not know is given the most offered, for the
/// record to refuse as it refuses any unknown profile.
pub fn fill_default_tiers_in(catalog: &Catalog, name: &str, args: &mut Value, profile_tier: &dyn Fn(&str) -> Option<CapabilityTier>) {
    if !matches!(name, "integration.profile_add" | "integration.set_access") {
        return;
    }
    let Some(map) = args.as_object_mut() else { return };
    let Some(entry) = map.get("integration_id").and_then(Value::as_str).and_then(|id| catalog.get(&id.to_lowercase())) else { return };
    let offered = entry.offered_tiers();
    if offered.is_empty() {
        return;
    }
    let top = highest_offered_tier(&offered);
    let most = json!(top.as_str());
    match name {
        "integration.profile_add" => {
            if unsaid(map, "capability_tier") {
                map.insert("capability_tier".into(), most);
            }
        }
        _ => {
            if map.get("all_profiles").and_then(Value::as_bool) == Some(true) && unsaid(map, "max_capability_tier") {
                map.insert("max_capability_tier".into(), most.clone());
            }
            if let Some(Value::Array(grants)) = map.get_mut("profiles") {
                for grant in grants.iter_mut().filter_map(Value::as_object_mut) {
                    if unsaid(grant, "max_capability_tier") {
                        let own = grant.get("profile").and_then(Value::as_str).and_then(profile_tier);
                        let tier = own.and_then(|own| clamp_to_offered(&offered, top.min(own))).unwrap_or(top);
                        grant.insert("max_capability_tier".into(), json!(tier.as_str()));
                    }
                }
            }
        }
    }
}

/// The profiles a place's `integration.set_access` names with no level:
/// the ones whose own level the record is read for.
fn grants_to_fill(name: &str, args: &Value) -> Vec<String> {
    if name != "integration.set_access" {
        return Vec::new();
    }
    let Some(Value::Array(grants)) = args.get("profiles") else { return Vec::new() };
    grants.iter().filter_map(Value::as_object).filter(|g| unsaid(g, "max_capability_tier")).filter_map(|g| g.get("profile").and_then(Value::as_str)).map(str::to_owned).collect()
}

/// [`fill_default_tiers_in`] with the hub's catalog (the built-ins and the
/// owner's approved plugins) and, for a place's grants named with no
/// level, each profile's own level as the record keeps it.
pub async fn fill_default_tiers(way: &WayIn, name: &str, args: &mut Value) {
    let wanted = grants_to_fill(name, args);
    let mut own: BTreeMap<String, CapabilityTier> = BTreeMap::new();
    if let (false, Some(integration)) = (wanted.is_empty(), args.get("integration_id").and_then(Value::as_str).map(str::to_lowercase)) {
        let read = way
            .record
            .read(move |store| {
                let mut found = BTreeMap::new();
                for row in store.all::<IntegrationProfileRow>()?.into_iter().filter(|p| p.integration_id.to_lowercase() == integration) {
                    if let Some(key) = wanted.iter().find(|w| row.id.as_str() == w.as_str() || row.slug == **w) {
                        found.insert(key.clone(), row.capability_tier);
                    }
                }
                Ok(found)
            })
            .await;
        // Not read: each grant takes the most offered, and the record
        // holds it to the profile's own as it always does.
        own = read.unwrap_or_default();
    }
    fill_default_tiers_in(&way.custom_plugins.for_agents(), name, args, &|profile| own.get(profile).copied());
}

/// Refused unless `catalog`'s manifest for `integration` offers `tier` (one
/// not in the catalog: any).
pub fn tier_ok_in(catalog: &Catalog, integration: &str, tier: CapabilityTier) -> Result<(), Rejected> {
    let Some(entry) = catalog.get(&integration.to_lowercase()) else { return Ok(()) };
    let offered = entry.offered_tiers();
    if tier_offered(&offered, tier) {
        return Ok(());
    }
    Err(Rejected::invalid(format!("{} offers only {}: {} is not one of its levels", entry.name(), format_offered_tiers(&offered), tier.as_str())))
}

/// Whether a member may grant a request for `requested` on a connection the
/// record keeps with `kept` levels, when the live manifest offers `offered`:
/// a level it does not offer is granted only where the record holds it
/// down to one it does (the connection keeps a non-empty subset of them);
/// never one below them all, and never on a connection that keeps none.
pub fn grant_ok(offered: &[CapabilityTier], kept: &[CapabilityTier], requested: CapabilityTier) -> Result<(), Rejected> {
    if offered.is_empty() || tier_offered(offered, requested) {
        return Ok(());
    }
    let held = !kept.is_empty() && kept.iter().all(|t| offered.contains(t));
    if clamp_to_offered(offered, requested).is_none() || !held {
        return Err(Rejected::conflict(format!(
            "this request is for {}, and this integration offers only {}: deny it, and the thread asks again for one it offers",
            requested.as_str(),
            format_offered_tiers(offered)
        )));
    }
    Ok(())
}

/// Whether a profile may be moved to the way in `provider` (none: its
/// provider cleared, so the manifest's `auth.legacy_provider`): never to or
/// from one that signs in to IAM Identity Center (`auth.aws_sso`). Its
/// session and minted credentials are kept on its machine, and a key's
/// run would be given them beside its own; another profile is added
/// instead. Nor to or from one whose program signs itself in with a pasted
/// code (`AuthWay::pastes_code`): that sign-in is in the profile's own
/// folder and a key among its kept secrets, and the program would go on
/// using whichever it prefers (gcloud the key file, Firebase the account),
/// whatever the profile says. Nor to or from one its machine signs in
/// itself with an OAuth device code (`AuthWay::oauth_device`): that token
/// is among its kept secrets, and would be given beside the other way's.
/// Nor between a program's own sign-in (`auth.login_args`) and a way that
/// keeps secrets: a kept token goes on being handed to every run, and flyctl,
/// Railway, Netlify, Heroku and GitLab's CLIs all prefer it to their own
/// sign-in, so a profile that says `browser` would act as the token's account.
pub fn provider_switch_ok(entry: &Entry, row: &IntegrationProfileRow, provider: Option<&str>) -> Result<(), String> {
    let from = entry.provider_of(Some(row));
    let to = provider.or(entry.manifest.auth.legacy_provider.as_deref());
    if from == to {
        return Ok(());
    }
    let sso = |id: Option<&str>| entry.manifest.way(id).is_ok_and(|way| way.aws_sso.is_some());
    if sso(from) || sso(to) {
        return Err(format!("{}'s profile {} keeps the way it signs in: an IAM Identity Center profile and an access key profile are added apart", entry.name(), row.name));
    }
    let apart = |id: Option<&str>| entry.manifest.way(id).is_ok_and(|way| way.pastes_code() || way.oauth_device());
    let own = |id: Option<&str>| entry.manifest.way(id).is_ok_and(|way| !way.login_args.is_empty() && way.secrets.is_empty());
    let keyed = |id: Option<&str>| entry.manifest.way(id).is_ok_and(|way| !way.secrets.is_empty());
    if apart(from) || apart(to) || (own(from) && keyed(to)) || (keyed(from) && own(to)) {
        return Err(format!("{}'s profile {} keeps the way it signs in: add another profile for the other way", entry.name(), row.name));
    }
    Ok(())
}

/// Whether an update may leave a profile with `provider` and `fields`,
/// where its manifest seeds its folder with files (`profiles.seed_files`):
/// never the way in it has changed or cleared, nor a value it has that is
/// written into those files and says whose account they are for (a required
/// field, a `url` or an `email`). What the tool keeps in the folder
/// (vdirsyncer's copies of a member's calendars) would stay beside another
/// account's; a new profile starts clean. A way or value the profile does
/// not have yet is given freely, and one given again as it is changes
/// nothing.
pub fn seeded_profile_update_ok(entry: &Entry, row: &IntegrationProfileRow, provider: Option<&str>, fields: &BTreeMap<String, String>) -> Result<(), String> {
    use pill_plugin::integration::FieldType;
    let manifest = &entry.manifest;
    if manifest.profile_spec().seed_files.is_empty() {
        return Ok(());
    }
    let set = |value: Option<&str>| value.map(str::trim).filter(|value| !value.is_empty()).map(str::to_owned);
    if let Some(had) = set(row.provider.as_deref()) {
        if set(provider).as_ref() != Some(&had) {
            return Err("Add a new profile to switch providers; changing this profile in place would leave the previous account's local data behind.".into());
        }
    }
    let from = entry.provider_of(Some(row));
    let Ok(way) = manifest.way(from) else { return Ok(()) };
    let written = manifest.seed_template_fields(from);
    for field in way.fields.iter().filter(|field| written.contains(&field.name) && (field.required || matches!(field.field_type, FieldType::Url | FieldType::Email))) {
        // The same address with or without the slash at its end (the sheet
        // drops it) is the same account.
        let value = |fields: &BTreeMap<String, String>| set(fields.get(&field.name).map(String::as_str)).map(|value| if field.field_type == FieldType::Url { value.trim_end_matches('/').to_owned() } else { value });
        let had = value(&row.fields);
        if had.is_some() && value(fields) != had {
            return Err("Add a new profile to connect a different account; changing this profile in place would mix local data from the previous account.".into());
        }
    }
    Ok(())
}

/// A connection's levels are the catalog's manifest's, never a client's:
/// none for an integration the catalog does not hold. Where it comes from
/// (`tier`) is the manifest's too where the client named none, as the app
/// never does: left at its default, a hosted server's would read as drifted
/// at the next start ([`sync_catalog`]).
pub fn connect_tiers_in(catalog: &Catalog, connect: &mut pill_proto::IntegrationConnect) {
    let entry = catalog.get(&connect.integration_id.to_lowercase());
    connect.capability_tiers = entry.map(Entry::offered_tiers).unwrap_or_default();
    if let Some(entry) = entry.filter(|_| connect.tier == pill_proto::IntegrationTier::default()) {
        connect.tier = record_tier(entry);
    }
}

/// A member's integration command held to the levels the catalog's
/// manifest offers, before the record reads it: a connection is kept with
/// the manifest's levels (never a client's), and a profile, a place's
/// access or a granted request at a level it does not offer is refused.
/// Called for a member's command alone: anyone else's is the record's to
/// refuse (`MembersOnly`), with nothing of the catalog said.
pub async fn check_member_command(way: &WayIn, command: &mut Command) -> Result<(), Rejected> {
    // The built-ins and the owner's approved plugins.
    let known = way.custom_plugins.for_agents();
    let catalog = &*known;
    let failed = |err: crate::record::RecordError| Rejected::Failed { error: err.to_string() };
    match command {
        Command::IntegrationConnect(connect) => {
            // A built-in held back until its sign-in is ready.
            if is_withheld_built_in(&connect.integration_id, way.offers_feature(DEV_CLIS_SIGN_IN)) {
                return Err(Rejected::invalid(format!("{} is temporarily disabled while its sign-in flow is being upgraded", connect.integration_id.trim())));
            }
            // One of the owner's plugins is connected once it is approved
            // (`integration.plugin_approve`), never while it is in test, and
            // never once it no longer passes its checks.
            match way.custom_plugins.kept_as(&connect.integration_id) {
                Some(Ok(plugin)) if plugin.state == crate::custom_plugins::CustomPluginState::Test => {
                    return Err(Rejected::invalid(format!("{} is in test: approve it first", plugin.id)));
                }
                Some(Err(why)) => {
                    return Err(Rejected::invalid(format!("{} no longer passes its checks ({why}): remove it, then add it again", connect.integration_id.trim().to_lowercase())));
                }
                _ => {}
            }
            // A machine named as its default whose system the integration
            // does not run on (a Mac-only one on a Linux machine): refused
            // in words, never connected to fail at install. A machine of
            // unknown system is let through.
            if let (Some(node), Some(entry)) = (&connect.default_node, catalog.get(&connect.integration_id.trim().to_lowercase())) {
                if let Some(why) = node_os_refusal(way, entry, node).await? {
                    return Err(Rejected::invalid(why));
                }
            }
            connect_tiers_in(catalog, connect)
        }
        // A connection's default machine moved, or a profile kept on a
        // machine of its own: held to the systems the integration runs on,
        // as Connect is ([`node_os_refusal`]).
        Command::IntegrationUpdate(update) => {
            if let Some(node) = &update.default_node {
                let id = update.connection.clone();
                let row = way.record.read_fast(move |store| store.find::<IntegrationConnectionRow>(id.as_str())).await.map_err(failed)?;
                if let Some(entry) = row.and_then(|row| catalog.get(&row.integration_id.to_lowercase())) {
                    if let Some(why) = node_os_refusal(way, entry, node).await? {
                        return Err(Rejected::invalid(why));
                    }
                }
            }
        }
        Command::IntegrationProfileAdd(add) => {
            tier_ok_in(catalog, &add.integration_id, add.capability_tier)?;
            if let (Some(node), Some(entry)) = (&add.node, catalog.get(&add.integration_id.trim().to_lowercase())) {
                if let Some(why) = node_os_refusal(way, entry, node).await? {
                    return Err(Rejected::invalid(why));
                }
            }
        }
        Command::IntegrationProfileUpdate(update) => {
            if let Some(node) = &update.node {
                let id = update.profile.clone();
                let row = way.record.read_fast(move |store| store.find::<IntegrationProfileRow>(id.as_str())).await.map_err(failed)?;
                if let Some(entry) = row.and_then(|row| catalog.get(&row.integration_id.to_lowercase())) {
                    if let Some(why) = node_os_refusal(way, entry, node).await? {
                        return Err(Rejected::invalid(why));
                    }
                }
            }
            // A way named, or the way cleared (back to the legacy one): both
            // move the profile.
            let cleared = update.clear.contains(&pill_proto::IntegrationProfileField::Provider);
            if update.provider.is_some() || cleared {
                let provider = if cleared { None } else { update.provider.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned) };
                let id = update.profile.clone();
                let row = way.record.read_fast(move |store| store.find::<IntegrationProfileRow>(id.as_str())).await.map_err(failed)?;
                if let Some((row, entry)) = row.as_ref().and_then(|row| catalog.get(&row.integration_id.to_lowercase()).map(|entry| (row, entry))) {
                    provider_switch_ok(entry, row, provider.as_deref()).map_err(Rejected::invalid)?;
                }
            }
            if let Some(tier) = update.capability_tier {
                let id = update.profile.clone();
                let row = way.record.read_fast(move |store| store.find::<IntegrationProfileRow>(id.as_str())).await.map_err(failed)?;
                if let Some(row) = row {
                    tier_ok_in(catalog, &row.integration_id, tier)?;
                }
            }
        }
        Command::IntegrationSetAccess(set) => {
            if set.all_profiles {
                tier_ok_in(catalog, &set.integration_id, set.max_capability_tier)?;
            }
            for grant in &set.profiles {
                tier_ok_in(catalog, &set.integration_id, grant.max_capability_tier).map_err(|refused| match refused {
                    Rejected::Invalid { reason } => Rejected::invalid(format!("profile {}: {reason}", grant.profile)),
                    other => other,
                })?;
            }
        }
        Command::IntegrationResolveAccessRequest(resolve) if resolve.decision != pill_proto::IntegrationAccessDecision::Deny => {
            let id = resolve.request.clone();
            let found = way
                .record
                .read(move |store| {
                    let Some(request) = store.find::<IntegrationAccessRequestRow>(id.as_str())?.filter(|r| r.state == IntegrationRequestState::Open) else { return Ok(None) };
                    let kept = store.all::<IntegrationConnectionRow>()?.into_iter().find(|c| c.integration_id == request.integration_id).map(|c| c.capability_tiers).unwrap_or_default();
                    Ok(Some((request.integration_id, request.requested_tier, kept)))
                })
                .await
                .map_err(failed)?;
            if let Some((integration, requested, kept)) = found {
                if let Some(entry) = catalog.get(&integration) {
                    grant_ok(&entry.offered_tiers(), &kept, requested)?;
                }
            }
        }
        _ => {}
    }
    Ok(())
}

// ------------------------------------------------------- extension setup

/// A live step of an extension's setup (`extension_pair`, B0.6b §6.8),
/// asked from the owner's screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PairStep {
    /// Make a one-time pairing link; `replace` names a browser whose
    /// pairing it replaces (`pair_replace_args`).
    Start { replace: Option<String> },
    Poll,
    /// The live test, of one browser where the manifest's test names one.
    Test { browser: Option<String> },
    /// Revoke one browser's pairing (`Some`), or, asked for outright
    /// (`"all": true`), every one's (`None`).
    Revoke { browser: Option<String> },
    /// The setup called off (Ruling 40). `stop_service` is the hub's to
    /// say: not while another profile on the machine still uses it.
    Cancel { remove_helper: bool, stop_service: bool },
    /// The extension's store page in `browser` (Ruling 39).
    OpenStore { browser: String },
}

impl PairStep {
    /// Whether it needs the owner's screen on the hosting machine itself
    /// (Ruling 44): a pairing link, and a store page opened there.
    pub fn needs_host(&self) -> bool {
        matches!(self, PairStep::Start { .. } | PairStep::OpenStore { .. })
    }

    /// The step a screen asks for by name (`start`, `poll`, `test`,
    /// `revoke`, `cancel`, `open_store`), with its arguments.
    pub fn of(step: &str, args: &Value) -> Result<PairStep, String> {
        let id = |key: &str| opt_id_arg(args, key);
        Ok(match step {
            "start" => PairStep::Start { replace: id("replace_browser_id")? },
            "poll" => PairStep::Poll,
            "test" => PairStep::Test { browser: id("browser_id")? },
            // One browser, or every one asked for outright: never `--all`
            // because an id was left out.
            "revoke" => match (id("browser_id")?, args.get("all")) {
                (Some(_), Some(Value::Bool(true))) => return Err(format!("{INVALID_ARG}: name one `browser_id` or `\"all\": true`, not both")),
                (Some(browser), None | Some(Value::Null) | Some(Value::Bool(false))) => PairStep::Revoke { browser: Some(browser) },
                (None, Some(Value::Bool(true))) => PairStep::Revoke { browser: None },
                (None, Some(Value::Bool(false)) | None | Some(Value::Null)) => return Err(format!("{INVALID_ARG}: name the `browser_id` to revoke, or `\"all\": true` for every browser")),
                (_, Some(_)) => return Err(format!("{INVALID_ARG}: `all` is `true` or left out")),
            },
            "cancel" => PairStep::Cancel {
                remove_helper: match args.get("remove_helper") {
                    None | Some(Value::Null) => false,
                    Some(Value::Bool(remove)) => *remove,
                    Some(_) => return Err(format!("{INVALID_ARG}: `remove_helper` is `true` or `false`")),
                },
                stop_service: true,
            },
            "open_store" => PairStep::OpenStore { browser: text_arg(args, "browser").ok_or("name the `browser` whose store to open")?.to_lowercase() },
            other => return Err(format!("`{other}` is not a step of an extension's setup: start, poll, test, revoke, cancel or open_store")),
        })
    }
}

/// An optional browser id among a step's arguments: left out or `null` is
/// none; anything else must be a plain id ([`arg_id_check`]), never a
/// number, a list, an empty word or one a helper would read as a flag.
fn opt_id_arg(args: &Value, key: &str) -> Result<Option<String>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(id)) => arg_id_check("browser", id).map(|()| Some(id.clone())).map_err(|why| format!("{INVALID_ARG}: `{key}`: {why}")),
        Some(_) => Err(format!("{INVALID_ARG}: `{key}` is a browser's id, as text")),
    }
}

/// Whether another profile of the integration than `picked` is set up on
/// `node`: its helper's one service (and its program) is theirs too.
pub fn shared_on_node(connection: Option<&IntegrationConnectionRow>, profiles: &[IntegrationProfileRow], picked: Option<&IntegrationProfileRow>, node: &NodeId) -> bool {
    profiles.iter().filter(|p| picked.is_none_or(|picked| picked.id != p.id)).any(|p| pair_node(connection, Some(p)).as_ref() == Some(node))
}

/// Whether `actor` is the workspace's owner: an extension's setup reaches
/// into a machine's own browser, so it is the owner's alone.
pub fn is_owner(store: &SqliteStore, actor: &Actor) -> Result<bool, pill_record::StoreError> {
    let Actor::Member { member } = actor else { return Ok(false) };
    Ok(store.find::<Member>(member.as_str())?.is_some_and(|m| m.role == MemberRole::Owner && !m.revoked))
}

/// The machine an extension's profile is set up on: the one it names, or
/// the connection's.
pub fn pair_node(connection: Option<&IntegrationConnectionRow>, profile: Option<&IntegrationProfileRow>) -> Option<NodeId> {
    profile.and_then(|p| p.node_id.clone()).or_else(|| connection.and_then(|c| c.default_node_id.clone()))
}

/// Where a manifest's `auth` says its `extension_pair` sign-in's steps: under
/// `auth.extension_pair`, or `auth` itself whose `flow` is
/// `extension_pair` (Wave B0.7).
fn pair_section(auth: &Value) -> Option<&Value> {
    match auth.get("extension_pair") {
        Some(object @ Value::Object(_)) => Some(object),
        _ if auth.get("flow").and_then(Value::as_str) == Some("extension_pair") || auth.get("kind").and_then(Value::as_str) == Some("extension_pair") => Some(auth),
        _ => None,
    }
}

/// An `extension_pair` sign-in's steps, as its manifest declares them
/// (`auth.extension_pair`, or `auth` itself whose `flow` is
/// `extension_pair`; Wave B0.7), for `run`'s helper and profile. None: the
/// integration has no such sign-in.
pub fn pair_spec_of(entry: &Entry, run: IntegrationRunSpec) -> Option<ExtensionPairSpec> {
    let auth = entry.raw.get("auth")?;
    let said = pair_section(&auth)?;
    let words = |key: &str| -> Vec<String> { said.get(key).and_then(Value::as_array).map(|items| items.iter().filter_map(|w| w.as_str().map(str::to_owned)).collect()).unwrap_or_default() };
    Some(ExtensionPairSpec {
        run,
        extension_name: said.get("extension_name").and_then(Value::as_str).unwrap_or_default().to_owned(),
        daemon_args: words("daemon_args"),
        pair_args: words("pair_args"),
        pair_link_regex: said.get("pair_link_regex").and_then(Value::as_str).map(str::to_owned),
        pair_ttl_secs: said.get("pair_ttl_secs").and_then(Value::as_u64),
        verify_args: words("verify_args"),
        browsers_args: words("browsers_args"),
        devices_args: words("devices_args"),
        smoke_test_args: words("smoke_test_args"),
        smoke_cleanup_args: words("smoke_cleanup_args"),
        pair_replace_args: words("pair_replace_args"),
        revoke_args: words("revoke_args"),
        revoke_one_args: words("revoke_one_args"),
        stop_args: words("stop_args"),
    })
}

/// Ruling 44: an extension is paired from the machine whose browser it is,
/// never from another device. `machine` names that machine for the owner.
pub fn pair_gate(client_on_host: bool, machine: &str) -> Result<(), String> {
    if client_on_host {
        Ok(())
    } else {
        Err(not_on_host(machine))
    }
}

/// What a screen not on the hosting machine is told (Ruling 44).
fn not_on_host(machine: &str) -> String {
    format!("Open Pill on {machine} to connect its browser.")
}

/// The owner's profile of an integration, by id, slug or name (any case),
/// or the only one; none for an integration with no profiles.
fn owners_profile<'a>(profiles: &'a [IntegrationProfileRow], named: Option<&str>, integration: &str) -> Result<Option<&'a IntegrationProfileRow>, String> {
    match named {
        Some(named) => profiles
            .iter()
            .find(|p| p.id.as_str() == named || p.slug.eq_ignore_ascii_case(named) || p.name.eq_ignore_ascii_case(named))
            .map(Some)
            .ok_or_else(|| format!("{integration} has no profile {named:?}")),
        None => match profiles {
            [] => Ok(None),
            [one] => Ok(Some(one)),
            _ => Err(format!("name the profile of {integration} to set up")),
        },
    }
}

/// Whether the hub has the screen's proof to send at all: an empty or
/// missing one is turned away here, before the node is asked.
fn proof_given(proof: Option<&HostProof>) -> bool {
    proof.is_some_and(|p| !p.0.trim().is_empty())
}

/// One live step of an integration's extension setup, from the owner's
/// screen: on the machine its profile (or its connection) names, with the
/// steps its manifest declares. The owner's alone, checked before anything
/// is read. A step that needs the owner's screen on that machine
/// ([`PairStep::needs_host`]) has `client_on_host` worked out here, never
/// taken from the client: the hosting node checks the screen's
/// `host_proof` (its own token, only readable on that machine), and a
/// screen without it is told to open Pill there (Ruling 44) before
/// anything runs.
pub async fn extension_pair_step(way: &WayIn, actor: &Actor, integration: &str, profile: Option<&str>, step: PairStep, host_proof: Option<HostProof>) -> Result<IntegrationResult, String> {
    pair_step_on(way, actor, integration, profile, None, step, host_proof).await
}

/// [`extension_pair_step`], on `on` where one is named: only the checklist
/// (`poll`, a read that changes nothing) of a new browser's setup (no
/// profile named), so the owner's screen can say which browsers a machine
/// has before anything is connected there. The machine must be one of the
/// workspace's, and not revoked; every other step keeps to the machine its
/// profile or connection names.
async fn pair_step_on(way: &WayIn, actor: &Actor, integration: &str, profile: Option<&str>, on: Option<NodeId>, step: PairStep, host_proof: Option<HostProof>) -> Result<IntegrationResult, String> {
    let who = actor.clone();
    if !way.record.read(move |store| is_owner(store, &who)).await.map_err(|err| err.to_string())? {
        return Err("an extension's setup is the owner's alone".into());
    }
    if on.is_some() && (step != PairStep::Poll || profile.is_some()) {
        return Err(format!("{INVALID_ARG}: a `node` is named only to read a new browser's checklist (`\"step\": \"poll\"`, no `profile`)"));
    }
    let integration = integration.trim().to_lowercase();
    let entry = way.custom_plugins.for_owner().get(&integration).ok_or_else(|| format!("no integration `{integration}` in the catalog"))?.clone();
    let (key, named) = (integration.clone(), profile.map(str::to_owned));
    let (node, picked, machine, shared) = way
        .record
        .read(move |store| {
            let connection = store.all::<IntegrationConnectionRow>()?.into_iter().find(|c| c.integration_id == key);
            let profiles: Vec<IntegrationProfileRow> = store.all::<IntegrationProfileRow>()?.into_iter().filter(|p| p.integration_id == key).collect();
            // A machine named outright: one of the workspace's, never a
            // revoked one, read as a new browser's setup there (no profile).
            if let Some(on) = on {
                return Ok(match store.find::<pill_proto::Node>(on.as_str())? {
                    Some(n) if !n.revoked => Ok((Some(on), None, n.name, false)),
                    Some(_) => Err("that machine was removed from the workspace".to_owned()),
                    None => Err(format!("no machine `{on}` in the workspace")),
                });
            }
            let picked = match owners_profile(&profiles, named.as_deref(), &key) {
                Ok(picked) => picked,
                Err(why) => return Ok(Err(why)),
            };
            let node = pair_node(connection.as_ref(), picked);
            let machine = match &node {
                Some(node) => store.find::<pill_proto::Node>(node.as_str())?.map_or_else(|| "that machine".to_owned(), |n| n.name),
                None => "that machine".to_owned(),
            };
            // A profile left unnamed (a new browser's setup, before its
            // profile exists) is none of them: every one on the machine counts.
            let shared = node.as_ref().is_some_and(|node| shared_on_node(connection.as_ref(), &profiles, named.as_deref().and(picked), node));
            Ok(Ok((node, picked.cloned(), machine, shared)))
        })
        .await
        .map_err(|err| err.to_string())??;
    let slug = picked.as_ref().map_or_else(|| DEFAULT_PROFILE.to_owned(), |p| p.slug.clone());
    let node = node.ok_or_else(|| format!("pick the machine {} is set up on first", entry.name()))?;
    // One helper serves every profile on a machine: a profile's cancel
    // never removes it, nor stops its service, under another's feet.
    let step = match step {
        PairStep::Cancel { remove_helper: true, .. } if shared => return Err("another profile on this machine still uses this helper: remove that profile first, or cancel without removing the helper".into()),
        PairStep::Cancel { remove_helper, .. } => PairStep::Cancel { remove_helper, stop_service: !shared },
        // A test that names no browser tests the profile's own, where it
        // keeps one (`fields.browser_id`, A3b-2); a test of a new browser's
        // setup (no profile named yet) never tests another profile's.
        PairStep::Test { browser: None } => PairStep::Test { browser: profile.and(picked.as_ref()).and_then(|p| p.fields.get("browser_id")).filter(|id| arg_id_check("browser", id).is_ok()).cloned() },
        other => other,
    };
    let run = plan_profile(&entry, picked.as_ref(), plan_setup(&entry, &slug)?)?;
    let pair = pair_spec_of(&entry, run).ok_or_else(|| format!("{} has no extension to pair", entry.name()))?;
    // The store page is the manifest's own, never one the client sends.
    let store_url = match &step {
        PairStep::OpenStore { browser } => Some(entry.store_url(browser).ok_or_else(|| format!("{} has no store page for {browser}", entry.name()))?),
        _ => None,
    };
    if step.needs_host() {
        // Worked out here: no proof, no screen on that machine; else the
        // node itself says whether the proof is its own.
        let client_on_host = proof_given(host_proof.as_ref()) && host_checked(way, &node, host_proof.clone()).await?;
        pair_gate(client_on_host, &machine)?;
    }
    let answer = extension_pair(way, actor, &node, step, pair, store_url, host_proof).await?;
    // The node's own word that the screen is not on it, in the owner's.
    match answer {
        IntegrationResult::Refused { reason } if reason.starts_with("not_on_host") => Err(not_on_host(&machine)),
        other => Ok(other),
    }
}

/// Whether `node` says `proof` is its own host proof.
async fn host_checked(way: &WayIn, node: &NodeId, proof: Option<HostProof>) -> Result<bool, String> {
    let files = way.files().ok_or("the hub is still starting: retry")?;
    match files.integration(node, IntegrationOp::HostCheck { host_proof: proof }, Duration::from_millis(PAIR_STEP_MS) + ANSWER_GRACE).await? {
        IntegrationResult::HostChecked { on_host } => Ok(on_host),
        // A node from before host proofs knows none: never on host.
        IntegrationResult::Refused { .. } | IntegrationResult::Unknown => Ok(false),
        other => Err(format!("the machine answered something else: {}", kind(&other))),
    }
}

/// One live step of `pair`'s setup on `node`, for the owner alone
/// ([`is_owner`]). The node puts a pairing link on its own clipboard; only
/// when it cannot does the answer hold the link, which goes to the owner's
/// screen as it is and is never kept or logged here. `store_url`: the
/// manifest's page for [`PairStep::OpenStore`]. `host_proof` goes on to the
/// node for the steps that need it, which checks it again.
pub async fn extension_pair(way: &WayIn, actor: &Actor, node: &NodeId, step: PairStep, pair: ExtensionPairSpec, store_url: Option<String>, host_proof: Option<HostProof>) -> Result<IntegrationResult, String> {
    let who = actor.clone();
    let owner = way.record.read(move |store| is_owner(store, &who)).await.map_err(|err| err.to_string())?;
    if !owner {
        return Err("an extension's setup is the owner's alone".into());
    }
    program_check(&pair.run.program)?;
    pill_proto::integrations_exec::profile_key_check(&pair.run.profile)?;
    if step.needs_host() && !proof_given(host_proof.as_ref()) {
        return Err(not_on_host("that machine"));
    }
    let op = match step {
        PairStep::Start { replace } => IntegrationOp::ExtensionPairStart { pair, replace_browser_id: replace, host_proof },
        PairStep::Poll => IntegrationOp::ExtensionPairPoll { pair },
        PairStep::Test { browser } => IntegrationOp::ExtensionPairTest { pair, browser_id: browser },
        PairStep::Revoke { browser } => IntegrationOp::ExtensionPairRevoke { pair, browser_id: browser },
        PairStep::Cancel { remove_helper, stop_service } => IntegrationOp::ExtensionPairCancel { pair, remove_helper, stop_service },
        PairStep::OpenStore { browser } => IntegrationOp::ExtensionPairOpenStore { browser, url: store_url.ok_or("no store page for that browser")?, host_proof },
    };
    // A step runs a few of the helper's commands, each bounded on the node:
    // a start up to seven (the pairings kept, three checks, its service, the
    // link, the clipboard).
    let steps = if matches!(op, IntegrationOp::ExtensionPairStart { .. }) { 7 } else { 4 };
    let files = way.files().ok_or("the hub is still starting: retry")?;
    files.integration(node, op, Duration::from_millis(PAIR_STEP_MS * steps) + ANSWER_GRACE).await
}

/// The owner's command for a step of an extension's setup, intercepted by
/// the way in before any record command is read (`WayIn::send_now`): never
/// applied to the record, never kept.
pub const PAIR_COMMAND: &str = "integration.extension_pair";

/// `integration.extension_pair` as a command: the step's arguments as
/// [`client_extension_pair`] reads them (`host_proof`, never a
/// `client_on_host` flag). Done when the step did what it should; a link
/// the host's clipboard could not take goes back to this screen alone as
/// [`pill_proto::Output::SignInLink`]; the checklist, which a command's
/// answer cannot hold, is read with the `integration.extension_pair` read.
pub async fn pair_command(way: &WayIn, actor: &Actor, args: &Value) -> Result<pill_proto::Applied, pill_proto::Rejected> {
    use pill_proto::{Applied, Output, Rejected};
    if !matches!(actor, Actor::Member { .. }) {
        return Err(Rejected::MembersOnly { command: PAIR_COMMAND.to_owned() });
    }
    let integration = text_arg(args, "integration").ok_or_else(|| Rejected::invalid("name the `integration`"))?.to_owned();
    let step = PairStep::of(text_arg(args, "step").ok_or_else(|| Rejected::invalid("name the `step`"))?, args).map_err(Rejected::invalid)?;
    if step == PairStep::Poll {
        return Err(Rejected::invalid("the checklist is read, not sent: the `integration.extension_pair` read with `\"step\": \"poll\"`"));
    }
    let proof = text_arg(args, "host_proof").map(|p| HostProof(p.to_owned()));
    let tested = match &step {
        PairStep::Test { browser } => Some(browser.clone()),
        _ => None,
    };
    let result = extension_pair_step(way, actor, &integration, text_arg(args, "profile"), step, proof).await.map_err(|why| if why.contains("owner's alone") { Rejected::not_allowed(why) } else { Rejected::Failed { error: why } })?;
    // What a browser's live test says of the profile it named: signed in
    // where it passed and that browser is paired; signed out where the
    // profile's own browser's pairing is gone; else left as it was.
    if let (Some(browser), IntegrationResult::PairTested { ok, .. }, Some(named)) = (tested, &result, text_arg(args, "profile")) {
        pair_tested(way, actor, &integration, named, browser, *ok).await;
    }
    let failed = |reason: Option<String>, said: &str| Err(Rejected::Failed { error: reason.unwrap_or_else(|| said.to_owned()) });
    let output = match result {
        IntegrationResult::PairStarted { pair_link: None, .. } => Output::Done,
        IntegrationResult::PairStarted { pair_link: Some(link), expires_at, .. } => Output::SignInLink { account: format!("{integration} extension"), link: link.0, lapses_at: pill_proto::Millis::try_from(expires_at).unwrap_or(pill_proto::Millis::MAX), code: None },
        IntegrationResult::PairTested { ok: true, .. } | IntegrationResult::PairRevoked { ok: true, .. } | IntegrationResult::PairCancelled { ok: true, .. } | IntegrationResult::StoreOpened { ok: true, .. } => Output::Done,
        IntegrationResult::PairTested { reason, .. } => return failed(reason, "the live test did not pass"),
        IntegrationResult::PairRevoked { reason, .. } => return failed(reason, "the pairing was not revoked"),
        IntegrationResult::PairCancelled { reason, .. } => return failed(reason, "the setup was not called off"),
        IntegrationResult::StoreOpened { reason, .. } => return failed(reason, "the store page did not open"),
        IntegrationResult::Refused { reason } => return Err(Rejected::Failed { error: reason }),
        other => return Err(Rejected::Failed { error: format!("the machine answered something else: {}", kind(&other)) }),
    };
    Ok(Applied { revision: way.record.revision(), events: Vec::new(), output, replayed: false })
}

/// The profile a step of an extension's setup named, and where it stood as
/// it was read ([`Target::at`]).
async fn pair_row(way: &WayIn, integration: &str, named: &str) -> Option<(IntegrationProfileRow, pill_proto::IntegrationCheckedAt)> {
    let (key, named) = (integration.trim().to_lowercase(), named.to_owned());
    way.record
        .read(move |store| {
            let profiles: Vec<IntegrationProfileRow> = store.all::<IntegrationProfileRow>()?.into_iter().filter(|p| p.integration_id == key).collect();
            let Some(row) = owners_profile(&profiles, Some(&named), &key).ok().flatten().cloned() else { return Ok(None) };
            let at = health::checked_at(store, &row)?;
            Ok(Some((row, at)))
        })
        .await
        .ok()
        .flatten()
}

/// After a browser's live test, what it says of the profile it named, by
/// which browsers are paired now: a test opens a window in any connected
/// browser, paired or not, so one that `passed` is no proof of a pairing.
///
/// - Passed, and the browser tested (`browser`, else the profile's own) is
///   paired: signed in. The browser tested, never the profile's alone: a
///   new browser's profile starts unchecked and is bound to its browser
///   only after its test (`itm_01MA7KBN3MNKNZXSTJW38FBPSA`).
/// - Else, bound to a browser whose pairing is gone ([`pair_checked`]):
///   signed out, so it is offered to pair again.
/// - Else (only closed, being set up, the pairings not read): left as it was.
///
/// Best effort: the step's answer stands whatever this does. A profile
/// moved since it was read here is left alone ([`checked`]).
async fn pair_tested(way: &WayIn, actor: &Actor, integration: &str, named: &str, browser: Option<String>, passed: bool) {
    let Some((row, at)) = pair_row(way, integration, named).await else { return };
    let own = row.fields.get("browser_id");
    if !passed && own.is_none() {
        return;
    }
    let Some(node) = at.node.clone() else { return };
    let Some(entry) = way.custom_plugins.for_owner().get(&integration.trim().to_lowercase()).cloned() else { return };
    let Ok(status) = extension_pair_step(way, actor, integration, Some(row.id.as_str()), PairStep::Poll, None).await else { return };
    let IntegrationResult::PairStatus(pairings) = &status else { return };
    let signed_in = passed && browser_paired(pairings, browser.as_ref().or(own).map(String::as_str));
    let probed = if signed_in { IntegrationResult::Probed { found: true, ok: true, reason: None } } else { pair_checked(Some(&row), status, false) };
    let signed_out = || own.is_some() && matches!(health::classify(&entry, row.provider.as_deref(), &probed, false), health::Found::Broken { state: pill_proto::ProfileAuthState::Expired, .. });
    if signed_in || signed_out() {
        checked(way, &Target { entry, row: Some(row), node, at: Some(at) }, &probed).await;
    }
}

/// Whether the browser `id` is paired, as its helper lists it. None: the
/// test named no browser (a helper from before per-browser tests), so
/// whether its one browser is.
fn browser_paired(status: &pill_proto::integrations_exec::ExtensionPairStatus, id: Option<&str>) -> bool {
    let Some(id) = id else { return status.paired };
    match &status.paired_ids {
        Some(ids) => ids.iter().any(|paired| paired == id),
        None => status.browsers.iter().any(|b| b.paired && b.browser_id.as_deref() == Some(id)),
    }
}

/// The member read `integration.extension_pair`: the checklist alone
/// (`"step": "poll"`), as JSON, for the owner. A read changes nothing: every
/// other step is the `integration.extension_pair` command
/// ([`pair_command`]).
///
/// `node` (or `node_id`), with no `profile`: the checklist of a new
/// browser's setup on that machine, read before anything is connected
/// there, so the sheet can offer the browsers it has ([`pair_step_on`]).
pub async fn client_extension_pair(way: &WayIn, actor: &Actor, args: &Value) -> Result<Value, String> {
    let integration = text_arg(args, "integration").ok_or("name the `integration`")?.to_owned();
    let step = text_arg(args, "step").unwrap_or("poll");
    if step != "poll" {
        return Err(format!("the `integration.extension_pair` read only reads the checklist (`\"step\": \"poll\"`): send `{step}` as the `{PAIR_COMMAND}` command"));
    }
    let on = match text_arg(args, "node").or_else(|| text_arg(args, "node_id")) {
        Some(node) => Some(node.parse::<NodeId>().map_err(|_| format!("{INVALID_ARG}: `node` is not a machine's id"))?),
        None => None,
    };
    let result = pair_step_on(way, actor, &integration, text_arg(args, "profile"), on, PairStep::Poll, None).await?;
    serde_json::to_value(&result).map_err(|err| err.to_string())
}

// ------------------------------------------------- Wave B: the owner's setup

/// The member read `integration.catalog`: every integration the hub knows,
/// sorted by id, as Settings draws it, and what each machine of the
/// workspace can do with one.
pub const CATALOG_READ: &str = "integration.catalog";
/// What a screen that draws Telegram's sign-in in the app (a QR or a phone
/// number and code) names in the read's `draws`. One from before says
/// nothing: it cannot draw that way in, so it is served the one it knows
/// ([`before_in_app_login`]), whatever this hub offers.
pub const CATALOG_DRAWS_TELEGRAM_AUTH: &str = "telegram_auth";

/// Whether `args` name `what` among what their screen `draws`.
fn draws(args: &Value, what: &str) -> bool {
    args.get("draws").and_then(Value::as_array).is_some_and(|named| named.iter().any(|one| one == what))
}
/// The owner's read `integration.profile_secrets_status`: which of a
/// profile's secrets its machine keeps, never their values.
pub const SECRETS_STATUS_READ: &str = "integration.profile_secrets_status";
/// Installs an integration's program on a machine, as its manifest pins it.
pub const INSTALL_COMMAND: &str = "integration.install";
/// Keeps a profile's secrets on its machine.
pub const SECRET_SET_COMMAND: &str = "integration.profile_secret_set";
/// Forgets a profile's secrets on its machine.
pub const SECRET_CLEAR_COMMAND: &str = "integration.profile_secret_clear";
/// The host's check of a profile's sign-in.
pub const TEST_COMMAND: &str = "integration.profile_test";
/// A profile's one secret read by its machine from an app signed in there
/// (a built-in way's `local_secret_import`), never crossing the wire.
pub const SECRET_IMPORT_COMMAND: &str = pill_proto::integrations_exec::PROFILE_SECRET_IMPORT_COMMAND;
/// A sign-in a built-in's own CLI or app keeps on a machine, looked for;
/// used for a profile; and that canceled ([`local_signin`]).
pub const LOCAL_SIGNIN_DETECT_COMMAND: &str = pill_proto::integrations_exec::LOCAL_SIGNIN_DETECT_COMMAND;
pub const LOCAL_SIGNIN_ADOPT_COMMAND: &str = pill_proto::integrations_exec::PROFILE_LOCAL_SIGNIN_ADOPT_COMMAND;
pub const LOCAL_SIGNIN_CANCEL_COMMAND: &str = pill_proto::integrations_exec::PROFILE_LOCAL_SIGNIN_CANCEL_COMMAND;
/// Opens one pane of Privacy & Security on a Mac of the owner's.
pub const OPEN_PRIVACY_PANE_COMMAND: &str = pill_proto::integrations_exec::OPEN_PRIVACY_PANE_COMMAND;
/// One of the manifest's own setup commands (`login`, `probe`).
pub const OWNER_STEP_COMMAND: &str = pill_proto::integrations_exec::OWNER_STEP_COMMAND;
/// A live sign-in session started (§15.3, [`owner_step`]).
pub const OWNER_STEP_START_COMMAND: &str = pill_proto::integrations_exec::OWNER_STEP_START_COMMAND;
/// What a live sign-in session printed since, and how it stands.
pub const OWNER_STEP_POLL_COMMAND: &str = pill_proto::integrations_exec::OWNER_STEP_POLL_COMMAND;
/// A live sign-in session called off on its machine.
pub const OWNER_STEP_CANCEL_COMMAND: &str = pill_proto::integrations_exec::OWNER_STEP_CANCEL_COMMAND;
/// What a live sign-in session asked for, answered by its owner; or the code
/// its page showed him.
pub const OWNER_STEP_INPUT_COMMAND: &str = pill_proto::integrations_exec::OWNER_STEP_INPUT_COMMAND;
/// The hub's own commands a screen sends that are no record command: each
/// the owner's alone, held on the way in, never written, never kept for a
/// replay and never logged with its arguments ([`unrecorded`]). The list the
/// feed holds them aside by, from `pill-proto`, so the two never drift.
pub const UNRECORDED_COMMANDS: [&str; pill_proto::integrations_exec::UNRECORDED_INTEGRATION_COMMANDS.len()] = pill_proto::integrations_exec::UNRECORDED_INTEGRATION_COMMANDS;
/// Reads one of the owner's plugin files on a machine: what it would add.
pub const PLUGIN_CHECK_COMMAND: &str = pill_proto::integrations_exec::UNRECORDED_PLUGIN_COMMANDS[0];
/// Keeps one of the owner's plugins, in test.
pub const PLUGIN_ADD_COMMAND: &str = pill_proto::integrations_exec::UNRECORDED_PLUGIN_COMMANDS[1];
/// Lets agents use one of the owner's plugins, where the owner gives it.
pub const PLUGIN_APPROVE_COMMAND: &str = pill_proto::integrations_exec::UNRECORDED_PLUGIN_COMMANDS[2];
/// Forgets one of the owner's plugins, and its connection; its files stay.
pub const PLUGIN_REMOVE_COMMAND: &str = pill_proto::integrations_exec::UNRECORDED_PLUGIN_COMMANDS[3];
/// How long an install may take on its machine: the node's own 15 minutes
/// (a download or a package manager), and room for the unpack or `uv tool
/// list` after it.
pub const INSTALL_WAIT: Duration = Duration::from_secs(17 * 60);

/// One integration as the catalog read gives it: the manifest's own words
/// for Settings (its way in in full, never a secret's value: a manifest
/// holds none), each secret's `key` its keystore name.
pub fn catalog_entry(entry: &Entry) -> Value {
    let raw = &entry.raw.read();
    let at = |key: &str| raw.get(key).cloned().unwrap_or(Value::Null);
    let runtime = raw.get("runtime").cloned().unwrap_or(Value::Null);
    let hints = raw.get("agent_hints").cloned().unwrap_or(Value::Null);
    let mut auth = at("auth");
    // Each secret's `key` (its `name`), under `auth` and each provider.
    fn keyed(secrets: Option<&mut Value>) {
        if let Some(Value::Array(secrets)) = secrets {
            for secret in secrets.iter_mut() {
                if let Some(name) = secret.get("name").cloned() {
                    secret["key"] = name;
                }
            }
        }
    }
    keyed(auth.get_mut("secrets"));
    if let Some(Value::Array(providers)) = auth.get_mut("providers") {
        for provider in providers.iter_mut() {
            keyed(provider.get_mut("secrets"));
        }
    }
    let manifest = &entry.manifest;
    json!({
        "id": entry.id,
        "manifest_id": manifest.id,
        "name": manifest.name,
        "display_name": at("display_name"),
        "summary_line": entry.summary(),
        "category": at("category"),
        "subcategory": at("subcategory"),
        "aliases": raw.get("aliases").cloned().unwrap_or_else(|| json!([])),
        "tags": raw.get("tags").cloned().unwrap_or_else(|| json!([])),
        "about": at("about"),
        "instead": at("instead"),
        "auth": auth,
        "install": at("install"),
        "runtime": {
            "mode": runtime.get("mode").cloned().unwrap_or(Value::Null),
            "command": runtime.get("command").cloned().unwrap_or(Value::Null),
            "proxy_allowed": entry.proxy_allowed(),
            "tiers": runtime.get("capability_tiers").cloned().unwrap_or(Value::Null),
            "os_support": runtime.get("os_support").cloned().unwrap_or_else(|| json!([])),
            "local_host_only": entry.machine_local(),
            "per_machine": entry.manifest.runtime.per_machine(),
            "proxy_opt_in": entry.manifest.runtime.proxy_allowed(),
            // Read beside `sandboxes_offline_integrations` of the machine
            // that keeps it (`node_capabilities`).
            "offline": runs_offline(manifest),
        },
        "profiles": at("profiles"),
        "triggers": at("triggers"),
        "quick_examples": hints.get("quick_examples").cloned().unwrap_or_else(|| json!([])),
        "official_remote_mcp": runtime.get("remote_mcp_url").or_else(|| runtime.pointer("/remote_mcp_servers/0/url")).cloned().unwrap_or(Value::Null),
        "retention": at("retention"),
        "agent_managed_node": hints.get("agent_managed_node").cloned().unwrap_or(Value::Null),
        "is_builtin": raw.get("built_in").and_then(Value::as_bool).unwrap_or(false),
        "program": manifest.binary_name.clone().or_else(|| manifest.runtime.command.clone()),
        "tier": at("tier"),
        "license": at("license"),
        "upstream_repo": at("upstream_repo"),
        "icon": at("icon"),
        "setup_url": at("setup_url"),
        "setup_note": at("setup_note"),
        "setup_steps": at("setup_steps"),
    })
}

/// Telegram's sign-in in the app, as the product features name it
/// ([`WayIn::offers_feature`]).
pub const IN_APP_LOGIN: &str = "telegram_in_app_login";
/// The product feature a hub offers sign-in with a pasted code by
/// (`pill_proto::features`): where it is not said, the app lists nothing that
/// signs in no other way, and an agent is not told of it ([`told_of`]).
pub const CODE_SIGN_IN: &str = "integration_code_sign_in";
/// Why it is refused on a hub that does not offer it ([`IN_APP_LOGIN`]).
pub const TELEGRAM_LOGIN_NOT_OFFERED: &str = "this Pill does not offer Telegram's sign-in by QR code or phone yet: paste a session string instead";

/// The program that makes a Telegram session string, run by hand: how the step
/// that gives its command is told from the others ([`before_in_app_login`]).
const TELEGRAM_SESSION_COMMAND: &str = "telegram-mcp-generate-session";

/// Whether this hub lets a profile of `entry` sign in with `provider`: no
/// for Telegram's sign-in in the app, unless the hub offers it.
pub fn way_offered(telegram_in_app_login: bool, entry: &Entry, provider: Option<&str>) -> Result<(), String> {
    if !telegram_in_app_login && entry.manifest.way(provider).is_ok_and(|way| way.telegram_auth.is_some()) {
        return Err(TELEGRAM_LOGIN_NOT_OFFERED.to_owned());
    }
    Ok(())
}

/// Telegram's catalog entry as it was before its sign-in in the app, for a
/// hub that does not offer that ([`IN_APP_LOGIN`])
/// and so for any screen of it, an older one too: its legacy way in alone,
/// written as an integration with one way in writes it, and the steps that
/// way takes. Any other entry is left as it is. The manifest itself keeps
/// both ways, so a profile of either still runs.
pub fn before_in_app_login(entry: &Entry) -> std::borrow::Cow<'_, Entry> {
    use std::borrow::Cow;
    let auth = &entry.manifest.auth;
    let Some(legacy) = auth.legacy_provider.as_deref().filter(|_| auth.providers.iter().any(|way| way.telegram_auth.is_some())) else { return Cow::Borrowed(entry) };
    let raw = entry.raw.read();
    let way = raw.pointer("/auth/providers").and_then(Value::as_array).and_then(|ways| ways.iter().find(|way| way["id"] == legacy));
    let mut way = way.and_then(Value::as_object).cloned().unwrap_or_default();
    for of_a_choice in ["id", "name", "note"] {
        way.remove(of_a_choice);
    }
    let mut now = raw.clone();
    now["auth"] = Value::Object(way);
    now["setup_note"] = json!("Create a Telegram app for its API ID and hash, then make a session string by signing in once. Installing needs git on this machine. Connect checks the session by reading your own profile.");
    // The one step that gives the pinned command, as the manifest has it: in
    // its `copy`, or in its words. Left out, never sent empty, where no step
    // does.
    let gives = |step: &&Value| ["copy", "text"].iter().any(|part| step[*part].as_str().is_some_and(|said| said.contains(TELEGRAM_SESSION_COMMAND)));
    let makes = raw["setup_steps"].as_array().into_iter().flatten().find(gives).cloned().map(|mut step| {
        if let Some(rest) = step["text"].as_str().and_then(|text| text.strip_prefix("Then, on ")) {
            step["text"] = json!(format!("On {rest}"));
        }
        step
    });
    let first = json!({ "text": "Sign in at my.telegram.org, open API development tools and create an app. Copy its api_id and api_hash." });
    let last = json!({ "text": "Paste the API ID, the API hash and the session string it prints. Connect reads your own profile once to check them." });
    now["setup_steps"] = std::iter::once(first).chain(makes).chain([last]).collect();
    Cow::Owned(Entry { raw: now.into(), ..entry.clone() })
}

/// The member read `integration.catalog` ([`CATALOG_READ`]): `entries`,
/// sorted by id ([`catalog_entry`]), the built-ins alone; `plugins`, always
/// said (`[]` for none): for the owner every plugin the hub keeps, in test,
/// approved or no longer passing its checks (`error`), for anyone else the
/// approved ones with no file path ([`crate::custom_plugins::CustomPlugins::rows`]);
/// and `node_capabilities`, for every
/// machine paired and not revoked (of a thread's, those its work reaches,
/// [`crate::targets::machines_reached`]): whether it holds a call from elsewhere
/// in its sandbox, whether it runs what Wave A3b-2 and B add, its system,
/// and whether it is connected now.
///
/// With `only: "node_capabilities"` it answers `node_capabilities` alone,
/// and says so (`only` given back): what a screen that already holds the
/// catalog asks again when a machine comes up or the line opens again, never
/// every manifest and plugin anew. Any other `only` is read as nothing and
/// answered in full, as a hub from before answers it.
///
/// `draws` names what the screen can draw that an older one cannot
/// ([`CATALOG_DRAWS_TELEGRAM_AUTH`]); a hub from before reads nothing of it.
/// A thread is given what the hub offers whether or not it says so.
pub async fn client_catalog(way: &WayIn, actor: &Actor, args: &Value) -> Result<Value, String> {
    let capabilities = node_capabilities(way, actor).await?;
    if args.get("only").and_then(Value::as_str) == Some(CATALOG_ONLY_CAPABILITIES) {
        return Ok(json!({ "only": CATALOG_ONLY_CAPABILITIES, "node_capabilities": capabilities }));
    }
    // A thread draws nothing: it starts the sign-in with its own tools
    // (`integration_owner_step_start`), and learns its way's id here.
    let dev_clis = way.offers_feature(DEV_CLIS_SIGN_IN);
    let in_app_login = way.offers_feature(IN_APP_LOGIN) && (matches!(actor, Actor::Thread { .. }) || draws(args, CATALOG_DRAWS_TELEGRAM_AUTH));
    let entries: Vec<Value> = catalog().iter().filter(|e| !is_withheld_built_in(&e.id, dev_clis)).map(|entry| if in_app_login { catalog_entry(entry) } else { catalog_entry(&before_in_app_login(entry)) }).collect();
    // The owner reads every plugin kept, and where each file is; anyone else
    // the approved ones alone.
    let who = actor.clone();
    let owner = matches!(actor, Actor::Member { .. }) && way.record.read(move |store| is_owner(store, &who)).await.map_err(|err| err.to_string())?;
    let mut plugins = way.custom_plugins.rows(owner);
    if owner {
        // A custom-tier connection whose plugin the hub keeps nothing of is
        // listed too, so it (and its access) can be removed.
        let connections = way.record.read(|store| store.all::<IntegrationConnectionRow>()).await.map_err(|err| err.to_string())?;
        for connection in connections.iter().filter(|connection| orphaned(way, connection)) {
            let id = connection.integration_id.to_lowercase();
            if plugins.iter().all(|row| row["id"] != id.as_str()) {
                plugins.push(crate::custom_plugins::orphan_row(&id, connection.default_node_id.as_ref()));
            }
        }
    }
    Ok(json!({ "entries": entries, "plugins": plugins, "node_capabilities": capabilities }))
}

/// `integration.catalog`'s `only` that asks for `node_capabilities` alone.
pub const CATALOG_ONLY_CAPABILITIES: &str = "node_capabilities";

/// What each machine paired and not revoked can do with an integration, by
/// its id: `integration.catalog`'s `node_capabilities`, of those `actor` is
/// told of.
async fn node_capabilities(way: &WayIn, actor: &Actor) -> Result<serde_json::Map<String, Value>, String> {
    let told = crate::targets::machines_told(&way.record, actor).await?;
    let nodes = way.record.read(|store| store.all::<pill_proto::Node>()).await.map_err(|err| err.to_string())?;
    let files = way.files();
    let mut capabilities = serde_json::Map::new();
    for node in nodes.into_iter().filter(|node| !node.revoked && told.as_ref().is_none_or(|told| told.contains(&node.id))) {
        let (sandboxes, egress, profiles_v2, online) = files.map_or((false, false, false, false), |files| (files.sandboxes_integrations(&node.id), files.confines_integration_egress(&node.id), files.runs_integration_profiles_v2(&node.id), files.node_online(&node.id)));
        // Whether it lets in, from elsewhere, a tool that reaches no network
        // (`runtime.offline`): all Windows holds without its administrator
        // setup.
        let sandboxes_offline = files.is_some_and(|files| files.lets_tool_in(&node.id, true));
        let custom_plugins = files.is_some_and(|files| files.reads_custom_plugins(&node.id));
        // Read alone (`#17876` N5): which tier holds a call from elsewhere's
        // network there, and whether it runs a manifest's helper programs and
        // reaches its declared ports.
        let exec_helpers = files.is_some_and(|files| files.runs_integration_exec_helpers(&node.id));
        let egress_ports = files.is_some_and(|files| files.reaches_integration_egress_ports(&node.id));
        let tier = files.and_then(|files| files.integration_confinement_tier(&node.id));
        // Whether a Telegram sign-in can run there: its Pill signs in itself
        // (one from before is to be updated), and holds Pill's own app (a
        // build from source holds none).
        let telegram_auth = files.is_some_and(|files| files.signs_in_telegram(&node.id));
        let telegram_app = files.is_some_and(|files| files.holds_telegram_app(&node.id));
        // Whether it looks for a sign-in already there: a sheet asks no other.
        let local_signin = files.is_some_and(|files| files.adopts_local_signins(&node.id));
        capabilities.insert(node.id.to_string(), json!({ "sandboxes_integrations": sandboxes, "sandboxes_offline_integrations": sandboxes_offline, "egress_confinement": egress, "exec_helpers": exec_helpers, "egress_ports": egress_ports, "confinement_tier": tier, "profiles_v2": profiles_v2, "custom_plugins": custom_plugins, "telegram_auth": telegram_auth, "telegram_default_app": telegram_app, "local_signin_adopt": local_signin, "os": node.os, "online": online }));
    }
    Ok(capabilities)
}

/// The secrets a profile of `entry` keeps, by the manifest's name, with the
/// variable each goes in: its way in's (`provider`'s, or every way's where
/// none is chosen yet), and those `auth.secrets` names beside its
/// providers.
pub fn secret_names(entry: &Entry, provider: Option<&str>) -> BTreeMap<String, String> {
    let manifest = &entry.manifest;
    let ways = match manifest.way(provider) {
        Ok(way) => vec![way],
        Err(_) => manifest.auth.ways(),
    };
    ways.iter().flat_map(|way| way.secrets.iter()).chain(manifest.auth.secrets.iter()).map(|secret| (secret.name.clone(), secret.env.clone())).collect()
}

/// What an owner's setup step is about: the integration, the profile it
/// names (by id or slug), and the machine it runs on (the one named, else
/// the profile's or the connection's).
struct Target {
    entry: Entry,
    row: Option<IntegrationProfileRow>,
    node: NodeId,
    /// Where `row` stood as it was read, for a check of it.
    at: Option<pill_proto::IntegrationCheckedAt>,
}

/// A text argument, trimmed, or none.
pub(crate) fn opt_text(args: &Value, key: &str) -> Result<Option<String>, pill_proto::Rejected> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) if text.trim().is_empty() => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.trim().to_owned())),
        Some(_) => Err(pill_proto::Rejected::invalid(format!("`{key}` is text"))),
    }
}

/// The owner's alone ([`is_owner`]), checked before anything is read.
pub(crate) async fn owner_only(way: &WayIn, actor: &Actor, command: &str) -> Result<(), pill_proto::Rejected> {
    if !matches!(actor, Actor::Member { .. }) {
        return Err(pill_proto::Rejected::MembersOnly { command: command.to_owned() });
    }
    let who = actor.clone();
    if !way.record.read(move |store| is_owner(store, &who)).await.map_err(|err| pill_proto::Rejected::Failed { error: err.to_string() })? {
        return Err(pill_proto::Rejected::not_allowed("an integration's setup is the owner's alone"));
    }
    Ok(())
}

/// [`Target`] from a command's or a read's arguments: `integration_id`,
/// `profile_id` (an id or a slug; `required`: it must be named), `node_id`.
/// The owner's: every profile, whatever its reach.
async fn target_of(way: &WayIn, args: &Value, required: bool) -> Result<Target, pill_proto::Rejected> {
    target_in(way, args, required, None).await
}

/// [`target_of`] for a thread's setup tool or ask: a profile the thread
/// does not see ([`crate::reads::thread_sees_integration_profile`]: a
/// Git-moved one past its account's reach as it was) is told as one that
/// is not there, before its machine is weighed.
async fn target_for(way: &WayIn, thread: &ThreadId, args: &Value, required: bool) -> Result<Target, pill_proto::Rejected> {
    target_in(way, args, required, Some(thread)).await
}

async fn target_in(way: &WayIn, args: &Value, required: bool, by: Option<&ThreadId>) -> Result<Target, pill_proto::Rejected> {
    use pill_proto::Rejected;
    let integration = opt_text(args, "integration_id")?.ok_or_else(|| Rejected::invalid("name the `integration_id`"))?.to_lowercase();
    // The owner's own setup: the built-ins and every plugin of the owner's,
    // in test or approved.
    let entry = way.custom_plugins.for_owner().get(&integration).ok_or_else(|| Rejected::invalid(format!("no integration `{integration}` in the catalog")))?.clone();
    let named = opt_text(args, "profile_id")?;
    if required && named.is_none() {
        return Err(Rejected::invalid("name the `profile_id`"));
    }
    let asked = match opt_text(args, "node_id")? {
        Some(node) => Some(node.parse::<NodeId>().map_err(|_| Rejected::invalid(format!("{INVALID_ARG}: `node_id` is not a machine's id")))?),
        None => None,
    };
    let key = entry.id.clone();
    let by = by.cloned();
    let (row, connection) = way
        .record
        .read(move |store| {
            let connection = store.all::<IntegrationConnectionRow>()?.into_iter().find(|c| c.integration_id == key);
            let profiles: Vec<IntegrationProfileRow> = store.all::<IntegrationProfileRow>()?.into_iter().filter(|p| p.integration_id == key).collect();
            let mut row = named.as_deref().map(|named| profiles.into_iter().find(|p| p.id.as_str() == named || p.slug == named));
            if let (Some(thread), Some(Some(found))) = (by.as_ref(), row.as_ref()) {
                if !crate::reads::thread_sees_integration_profile(store, thread, found)? {
                    row = Some(None);
                }
            }
            Ok((row, connection))
        })
        .await
        .map_err(|err| Rejected::Failed { error: err.to_string() })?;
    let row = match row {
        Some(Some(row)) => Some(row),
        Some(None) => return Err(Rejected::invalid(format!("{} has no profile {:?}", entry.name(), opt_text(args, "profile_id")?.unwrap_or_default()))),
        None => None,
    };
    let kept = pair_node(connection.as_ref(), row.as_ref());
    let at = row.as_ref().map(|row| pill_proto::IntegrationCheckedAt::of(connection.as_ref(), row));
    let node = match (asked, kept) {
        // A profile's secrets and sign-in are on its own machine (its own,
        // or the connection's it inherits): never another's.
        (Some(asked), Some(kept)) if row.is_some() && asked != kept => {
            return Err(Rejected::invalid("that profile is kept on another machine: name its own, or none"));
        }
        (Some(asked), _) => asked,
        (None, Some(kept)) => kept,
        (None, None) => return Err(Rejected::invalid(format!("pick the machine {} is set up on first", entry.name()))),
    };
    Ok(Target { entry, row, node, at })
}

/// The profile's slug on its machine.
fn slug_of(row: Option<&IntegrationProfileRow>) -> String {
    row.map_or_else(|| DEFAULT_PROFILE.to_owned(), |row| row.slug.clone())
}

/// The owner's read `integration.profile_secrets_status`
/// ([`SECRETS_STATUS_READ`]): `{ "keys": { <name>: <kept> } }` for every
/// secret the profile's way in asks for, read from its machine; never a
/// value.
pub async fn client_secrets_status(way: &WayIn, actor: &Actor, args: &Value) -> Result<Value, String> {
    owner_only(way, actor, SECRETS_STATUS_READ).await.map_err(|why| why.to_string())?;
    if let Some(status) = crate::remote_mcp_key::secrets_status(way, args).await? {
        return Ok(status);
    }
    let target = target_of(way, args, true).await.map_err(|why| why.to_string())?;
    let names = secret_names(&target.entry, target.entry.provider_of(target.row.as_ref()));
    let files = way.files().ok_or("the hub is still starting: retry")?;
    let op = IntegrationOp::ProfileSecretsStatus { integration_id: target.entry.id.clone(), profile: slug_of(target.row.as_ref()) };
    let present = match files.integration(&target.node, op, Duration::from_millis(PAIR_STEP_MS) + ANSWER_GRACE).await? {
        IntegrationResult::SecretsStatus { present } => present,
        IntegrationResult::Refused { reason } => return Err(reason),
        other => return Err(format!("the machine answered something else: {}", kind(&other))),
    };
    let keys: serde_json::Map<String, Value> = names.into_iter().map(|(name, env)| (name, Value::Bool(present.contains(&env)))).collect();
    Ok(json!({ "keys": keys }))
}

/// What a machine is ordered to install for `entry`, planned from its
/// manifest's pinned `install` with the plugin's own planner
/// (`pill_plugin::installer`): a package manager's words with the
/// version's folder left for the machine to fill ([`INSTALL_DIR`]), or a
/// release's artifact for each platform it ships, its program's path in
/// the archive filled in for that platform. A custom manifest never runs
/// install scripts.
///
/// The folder it goes in ([`install_folder`]): `<plugin>/<version>`, the
/// version keyed after a `+` by what else decides what is installed
/// ([`pill_plugin::installer::install_key`]: a commit-pinned git source's
/// `<rev12>`, a uv install's `c-<digest12>` constraints, `e-<digest12>`
/// extras and `w-<digest12>` packages installed beside it (`with`), `s`
/// for npm or uv install scripts with no commit pinned, and every uv
/// install's Python last, `py<minor>`), and a
/// built-in sharing its program and `install` with other built-ins in the
/// folder of the first of them by manifest id.
pub fn plan_install(entry: &Entry) -> Result<InstallOrder, String> {
    plan_install_in(entry, catalog())
}

/// The program an entry runs, as an install links it: its `binary_name`,
/// else its `runtime.command`, a bare name ([`program_check`]).
fn install_program(manifest: &IntegrationManifest) -> Option<String> {
    manifest.binary_name.clone().or_else(|| manifest.runtime.command.clone()).filter(|program| program_check(program).is_ok())
}

/// A program's name as Pill's own installs (`<data>/integrations/bin`) hold
/// it, for telling two apart: lower case (a Mac's disk is blind to case, so
/// a link `GH` replaces `gh`), without `.exe`, and without trailing dots
/// (Windows drops them, so `gh.` is written as `gh`, and `gh.exe.` as
/// `gh.exe`, which a spawn of `gh` tries first).
fn bin_key(name: &str) -> String {
    let lower = name.trim().to_ascii_lowercase();
    let lower = lower.trim_end_matches('.');
    lower.strip_suffix(".exe").unwrap_or(lower).trim_end_matches('.').to_owned()
}

/// The end of every refusal [`bin_collision`] gives, for telling it (a
/// plugin's own fault) from a hub that failed to keep it.
pub const BIN_COLLISION_FIX: &str = "give your plugin's program a name of its own (binary_name)";

/// Whether `manifest`'s install links its program into Pill's own installs
/// (`bin/<program>`): a release always, an npm, uv or cargo install from
/// its own folder's `bin`. A system binary, Homebrew or a hosted server
/// links nothing there.
fn links_into_bin(manifest: &IntegrationManifest) -> bool {
    use pill_plugin::installer::InstallStrategy;
    manifest.install.as_ref().is_some_and(|install| matches!(install.strategy, InstallStrategy::GithubRelease | InstallStrategy::Npm | InstallStrategy::Uv | InstallStrategy::Cargo))
}

/// The names `manifest`'s programs are looked for by in Pill's own
/// installs, which a node searches before the `PATH` (and where a
/// built-in's pinned `-jar` JAR is found): its install's program
/// ([`install_program`]), its `runtime.command`, a system binary's
/// `package_spec`, and its `runtime.exec_helpers` (a call from elsewhere's
/// helpers, found in `bin/` first and let into the run's sandbox), each a
/// bare name, as [`bin_key`]s. One that names Pill's own `pill-printenv` holds
/// the system's `printenv` too: a machine from before Pill's own is sent that
/// name in its place
/// ([`pill_proto::integrations_exec::IntegrationRunSpec::lower_secret_env_helper`]),
/// and finds it in `bin/` first.
fn bin_names(manifest: &IntegrationManifest) -> BTreeSet<String> {
    use pill_plugin::installer::InstallStrategy;
    use pill_proto::integrations_exec::{is_secret_env_helper_name, SYSTEM_SECRET_ENV_HELPER};
    let system = manifest.install.as_ref().filter(|install| install.strategy == InstallStrategy::SystemBinary).and_then(|install| install.package_spec.clone());
    install_program(manifest)
        .into_iter()
        .chain(manifest.runtime.command.clone())
        .chain(system)
        .chain(manifest.runtime.exec_helpers.iter().cloned())
        .chain(manifest.runtime.exec_helpers.iter().any(|helper| is_secret_env_helper_name(helper)).then(|| SYSTEM_SECRET_ENV_HELPER.to_owned()))
        .filter(|name| program_check(name).is_ok())
        .map(|name| bin_key(&name))
        .collect()
}

/// `itm_01MA85Y23D7AG8RQ3F2D99Z2J1` (N1, #33296): why `manifest`, a plugin
/// of the owner's, may not install its program, if it may not. Pill's own
/// installs are one flat `bin/` folder for every integration, and a run
/// finds its program there by name alone, so a plugin whose install links
/// `bin/<name>` for a name one of `others` runs (`gh`, a built-in's pinned
/// JAR) would re-point that integration at the plugin's file, run with
/// the other's profile and secrets. `others` are the built-ins, or the
/// owner's other plugins; one of the same id is the plugin itself. None:
/// it links nothing, or nothing another runs.
pub fn bin_collision<'a>(manifest: &IntegrationManifest, others: impl IntoIterator<Item = &'a Entry>) -> Option<String> {
    if !links_into_bin(manifest) {
        return None;
    }
    let program = install_program(manifest)?;
    let mine = bin_key(&program);
    let own = manifest.id.trim().to_ascii_lowercase();
    others
        .into_iter()
        .filter(|other| other.manifest.id.trim().to_ascii_lowercase() != own && other.id.trim().to_ascii_lowercase() != own)
        .find(|other| bin_names(&other.manifest).contains(&mine))
        .map(|other| format!("{program} is a program {} looks for in Pill's installs: {BIN_COLLISION_FIX}", other.name()))
}

/// Where `entry`'s pinned install goes on a machine, as
/// `<data>/integrations/installs/<plugin>/<version>`'s two names:
///
/// - `<version>`: [`pill_plugin::installer::install_key`], the version, then
///   after a `+`, joined by `.` in this order: a commit-pinned git source's
///   `<rev12>`; a `uv` install's `constraints` as `c-<digest12>`; its
///   `package_spec`'s extras as `e-<digest12>` (the normalized set); its
///   `with` pins as `w-<digest12>`; and `s` for an npm or uv install with
///   `allow_scripts` and no commit pinned
///   (`<version>+<rev12>.c-<digest12>.e-<digest12>.w-<digest12>` with the
///   first four). So a new commit, a tightened dependency bound, another
///   set of extras, another pin beside it or scripts turned on at the same
///   version is installed anew, never
///   found "there already". At most 128 bytes in all
///   (`pill_plugin::installer::INSTALL_COMPONENT_MAX_LEN`), as a node takes;
/// - `<plugin>`: its manifest's id, but for a built-in (one of `built_ins`,
///   as written there, never `custom`) whose program other built-ins run
///   from an identical `install` (`nextcloud-files`, `nextcloud-talk`):
///   the least of their manifest ids, so each installs and links one
///   folder, and a second Connect finds the first's in place instead of
///   installing again and turning the program's link to its own. A custom
///   plugin, or a built-in pinned differently, keeps its own folder.
fn install_folder(entry: &Entry, built_ins: &Catalog) -> (String, Option<String>) {
    let manifest = &entry.manifest;
    let version = manifest.install.as_ref().and_then(pill_plugin::installer::install_key);
    let own = manifest.id.clone();
    let (Some(install), Some(program)) = (&manifest.install, install_program(manifest)) else { return (own, version) };
    let built_in = |other: &Entry| other.manifest.tier != IntegrationTier::Custom;
    if manifest.tier == IntegrationTier::Custom || !built_ins.get(&entry.id).is_some_and(|known| built_in(known) && known.manifest == *manifest) {
        return (own, version);
    }
    let shared = built_ins
        .iter()
        .filter(|other| built_in(other) && other.manifest.install.as_ref() == Some(install) && install_program(&other.manifest).as_deref() == Some(program.as_str()))
        .map(|other| other.manifest.id.as_str())
        .min()
        .map_or(own, str::to_owned);
    (shared, version)
}

/// [`plan_install`] with the built-ins `built_ins` ([`install_folder`]).
fn plan_install_in(entry: &Entry, built_ins: &Catalog) -> Result<InstallOrder, String> {
    use pill_plugin::installer::{build_package_install_argv, InstallPlan, InstallStrategy, PlatformTarget, VersionCheck};
    let manifest = &entry.manifest;
    let program = install_program(manifest);
    let Some(spec) = &manifest.install else {
        return if manifest.runtime.mode == RuntimeMode::RemoteMcp {
            Ok(InstallOrder { integration_id: entry.id.clone(), plugin_id: manifest.id.clone(), program: None, version: None, step: InstallStep::Remote, os_support: os_support_of(manifest) })
        } else {
            Err(format!("{} names no install", entry.name()))
        };
    };
    if spec.allow_scripts && manifest.tier == pill_plugin::integration::IntegrationTier::Custom {
        return Err("allow_scripts is only for audited packages pill ships: a custom manifest installs with scripts off".into());
    }
    // A release's own caps (Lean's toolchain is past a machine's 512 MiB /
    // 1 GiB): an audited built-in's alone, never a custom manifest's.
    if spec.overrides_release_caps() && (!manifest.built_in || manifest.tier == pill_plugin::integration::IntegrationTier::Custom) {
        return Err(pill_plugin::installer::RELEASE_CAPS_BUILT_IN_ONLY.into());
    }
    // Packages installed beside it (`install.with`): an audited built-in's
    // alone, never a custom manifest's.
    if spec.installs_with() && (!manifest.built_in || manifest.tier == pill_plugin::integration::IntegrationTier::Custom) {
        return Err(pill_plugin::installer::UV_WITH_BUILT_IN_ONLY.into());
    }
    // Pill's own namespace (`dev.pill`, `dev.pill.*`): a built-in's alone,
    // so a custom manifest never plans into a built-in's folder.
    if pill_proto::integrations_exec::is_reserved_built_in_id(&manifest.id) && (!manifest.built_in || manifest.tier == pill_plugin::integration::IntegrationTier::Custom) {
        return Err(pill_proto::integrations_exec::reserved_id_refused());
    }
    // N1 (#33296): never a built-in's program in Pill's installs, again
    // here however the plugin's entry was made ([`bin_collision`]).
    if manifest.tier == pill_plugin::integration::IntegrationTier::Custom {
        if let Some(why) = bin_collision(manifest, built_ins.iter().filter(|other| other.manifest.tier != pill_plugin::integration::IntegrationTier::Custom)) {
            return Err(why);
        }
    }
    let dir = Path::new(PLANNED_DIR);
    let relative = |path: Option<PathBuf>| path.and_then(|path| path.strip_prefix(dir).ok().map(|rest| rest.to_string_lossy().replace('\\', "/"))).filter(|rest| !rest.is_empty());
    let step = if spec.strategy == InstallStrategy::GithubRelease {
        let mut assets = BTreeMap::new();
        for target in PlatformTarget::ALL {
            if !spec.download_urls.contains_key(&target) {
                continue;
            }
            if let InstallPlan::Download { url, sha256, asset_pattern, .. } = build_package_install_argv(spec, target, dir).map_err(|why| why.to_string())? {
                assets.insert(target.as_str().to_owned(), ReleaseAsset { url, sha256, asset_path: asset_pattern });
            }
        }
        if assets.is_empty() {
            return Err(format!("{} pins no release for any platform", entry.name()));
        }
        InstallStep::Download { assets, max_download_bytes: spec.max_download_bytes, max_unpacked_bytes: spec.max_unpacked_bytes }
    } else {
        let target = PlatformTarget::current().unwrap_or(PlatformTarget::LinuxX86_64);
        match build_package_install_argv(spec, target, dir).map_err(|why| why.to_string())? {
            InstallPlan::Command { argv, env, expected_version, version_check, bin_dir, files, .. } => {
                let argv = argv.into_iter().map(|word| on_the_wire(word, PLANNED_DIR)).collect::<Result<Vec<_>, _>>()?;
                let env = env.into_iter().map(|(name, value)| Ok((name, on_the_wire(value, PLANNED_DIR)?))).collect::<Result<BTreeMap<_, _>, String>>()?;
                let (uv_package, npm_package) = match version_check {
                    VersionCheck::UvToolList { package, .. } => (Some(package), None),
                    VersionCheck::NpmPackageJson { package } => (None, Some(package)),
                    VersionCheck::Program => (None, None),
                };
                // A uv install's `constraints.txt`, by its path in the
                // version's folder, for the machine to write there first.
                let mut kept = BTreeMap::new();
                for (path, content) in files {
                    let at = relative(Some(path.clone())).ok_or_else(|| format!("{}'s install writes {} outside its own folder", entry.name(), path.display()))?;
                    kept.insert(at, content);
                }
                InstallStep::Command { argv, env, expected_version, uv_package, npm_package, bin_dir: relative(bin_dir), files: kept }
            }
            InstallPlan::PathCheck { program: named, expected_version } => {
                let looked = named.or_else(|| program.clone());
                // An interpreter its manifest runs with a pinned script or
                // module (`node ./server.js`) is looked for with those
                // words, which the node checks again; never installed.
                let command = manifest.runtime.command();
                let fixed_args = if looked.as_deref() == Some(command) && is_interpreter(command) { manifest.runtime.args.clone() } else { Vec::new() };
                InstallStep::PathCheck { program: looked, expected_version, fixed_args }
            }
            InstallPlan::Remote => InstallStep::Remote,
            InstallPlan::Download { .. } => return Err(format!("{}'s install is not a release", entry.name())),
        }
    };
    let (plugin_id, version) = install_folder(entry, built_ins);
    Ok(InstallOrder { integration_id: entry.id.clone(), plugin_id, program, version, step, os_support: os_support_of(manifest) })
}

/// The folder an install is planned in, standing for the machine's own: an
/// absolute path where this hub runs, as the planner asks of any folder.
/// [`INSTALL_DIR`] is one on Unix; on Windows a path is absolute only with
/// its drive. Never on the wire: [`on_the_wire`] puts [`INSTALL_DIR`] back.
#[cfg(windows)]
const PLANNED_DIR: &str = r"C:\{install_dir}";
#[cfg(not(windows))]
const PLANNED_DIR: &str = INSTALL_DIR;

/// A word of an install planned in `planned`, as every machine reads it:
/// [`INSTALL_DIR`] in its place and `/` between the parts after it, the same
/// from a hub on any system. One that names `planned` anywhere but at its
/// start, as a folder, is refused: no machine would fill it in.
fn on_the_wire(word: String, planned: &str) -> Result<String, String> {
    if planned == INSTALL_DIR {
        return Ok(word);
    }
    match word.strip_prefix(planned) {
        Some(rest) if (rest.is_empty() || rest.starts_with(['/', '\\'])) && !rest.contains(planned) => Ok(format!("{INSTALL_DIR}{}", rest.replace('\\', "/"))),
        None if !word.contains(planned) => Ok(word),
        _ => Err(format!("the install names its folder inside a word: {word:?}")),
    }
}

/// A manifest's `runtime.os_support` as the wire names it (`macos`,
/// `linux`, `windows`).
fn os_support_of(manifest: &IntegrationManifest) -> Vec<String> {
    use pill_plugin::integration::OsKind;
    manifest
        .runtime
        .os_support
        .iter()
        .map(|os| match os {
            OsKind::Macos => "macos",
            OsKind::Linux => "linux",
            OsKind::Windows => "windows",
        })
        .map(str::to_owned)
        .collect()
}

/// Why `entry` does not run on a machine that names its own system `os`
/// (`macOS 27`, `Ubuntu 24.04`): "Runs on Macs only" for a Mac-only
/// integration on a Linux machine. None where it runs there, or where the
/// machine's system is not known for sure
/// ([`pill_proto::integrations_exec::os_kind_of`]): a machine is never
/// refused on a guess.
pub fn os_refusal(entry: &Entry, os: &str) -> Option<String> {
    let kind = pill_proto::integrations_exec::os_kind_of(os)?;
    pill_proto::integrations_exec::os_support_refusal(&os_support_of(&entry.manifest), kind)
}

/// [`os_refusal`] for a paired machine, by its id, in the words a member
/// reads: "Apple Notes runs on Macs only: Box is a Linux machine". None for
/// a machine the record does not hold, or one of unknown system.
async fn node_os_refusal(way: &WayIn, entry: &Entry, node: &NodeId) -> Result<Option<String>, pill_proto::Rejected> {
    let id = node.clone();
    let row = way.record.read_fast(move |store| store.find::<pill_proto::Node>(id.as_str())).await.map_err(|err| pill_proto::Rejected::Failed { error: err.to_string() })?;
    let Some(row) = row else { return Ok(None) };
    let Some(why) = os_refusal(entry, &row.os) else { return Ok(None) };
    let system = match pill_proto::integrations_exec::os_kind_of(&row.os) {
        Some("macos") => "a Mac",
        Some("windows") => "a Windows machine",
        _ => "a Linux machine",
    };
    let runs = why.strip_prefix("Runs").map_or_else(|| why.clone(), |rest| format!("runs{rest}"));
    Ok(Some(format!("{} {runs}: {} is {system}", entry.name(), row.name)))
}

/// The secrets a command names, each a secret the profile's way in asks
/// for ([`secret_names`]), as (name, variable).
fn named_secrets(entry: &Entry, provider: Option<&str>, keys: impl IntoIterator<Item = String>) -> Result<Vec<(String, String)>, pill_proto::Rejected> {
    let names = secret_names(entry, provider);
    keys.into_iter()
        .map(|key| match names.get(&key) {
            Some(env) => Ok((key, env.clone())),
            None => Err(pill_proto::Rejected::invalid(format!("{key:?} is not a secret {} keeps", entry.name()))),
        })
        .collect()
}

/// One of the owner's unrecorded integration commands
/// ([`UNRECORDED_COMMANDS`]), held on the way in before any record command
/// is read; none for any other name. Never written, never logged with its
/// arguments: a secret given goes to the profile's machine once, over its
/// line, and nowhere else.
pub async fn unrecorded(way: &WayIn, actor: &Actor, name: &str, args: &Value) -> Option<Result<pill_proto::Applied, pill_proto::Rejected>> {
    // A profile's secrets cleared, a plugin removed or a profile signed out,
    // by whichever way it came (his own screen's call by name, his yes to a
    // thread's ask, his direct word): what it bounds of its data goes once
    // it is done, its scope read before (a removed plugin's entry is gone
    // after). On the heap: held across the step's await.
    let letting_go = match crate::retention::setup_letting_go(name, args) {
        Some(command) => Box::pin(crate::retention::bound_scope(way, command)).await,
        None => None,
    };
    let done = Box::pin(unrecorded_step(way, actor, name, args)).await?;
    if let (Ok(applied), Some(bound)) = (&done, letting_go) {
        if crate::retention::setup_let_go(&applied.output) {
            let (scope, entry) = *bound;
            crate::retention::on_disconnect(way, scope, entry);
        }
    }
    Some(done)
}

async fn unrecorded_step(way: &WayIn, actor: &Actor, name: &str, args: &Value) -> Option<Result<pill_proto::Applied, pill_proto::Rejected>> {
    let done = match name {
        PAIR_COMMAND => pair_command(way, actor, args).await,
        INSTALL_COMMAND | SECRET_SET_COMMAND | SECRET_CLEAR_COMMAND | SECRET_IMPORT_COMMAND | TEST_COMMAND | OWNER_STEP_COMMAND => setup_command(way, actor, name, args).await,
        LOCAL_SIGNIN_DETECT_COMMAND | LOCAL_SIGNIN_ADOPT_COMMAND | LOCAL_SIGNIN_CANCEL_COMMAND => Box::pin(local_signin::command(way, actor, name, args)).await,
        OPEN_PRIVACY_PANE_COMMAND => open_privacy_pane(way, actor, args).await,
        OWNER_STEP_START_COMMAND | OWNER_STEP_POLL_COMMAND | OWNER_STEP_CANCEL_COMMAND | OWNER_STEP_INPUT_COMMAND => owner_step::command(way, actor, name, args).await,
        pill_proto::integrations_exec::WALLET_UPDATE_COMMAND | pill_proto::integrations_exec::SPEND_CHECK_COMMAND => return Box::pin(stripe_link::command(way, actor, name, args)).await,
        // A pull request's card refreshed or acted on by the member (NI-W2).
        pill_proto::integrations_exec::PR_REFRESH_COMMAND | pill_proto::integrations_exec::PR_ACTION_COMMAND => return Box::pin(git_forge::command(way, actor, name, args)).await,
        pill_proto::integrations_exec::WEB_DEPLOY_PROMOTE_ASK_COMMAND | pill_proto::integrations_exec::WEB_DEPLOY_ROLLBACK_COMMAND => return Box::pin(web_deploy::command(way, actor, name, args)).await,
        // A lease's vault unlocked or locked, or a lease revoked (NI-P3).
        pill_proto::integrations_exec::SECRET_LEASE_UNLOCK_COMMAND | pill_proto::integrations_exec::SECRET_LEASE_LOCK_COMMAND | pill_proto::integrations_exec::SECRET_LEASE_REVOKE_COMMAND => {
            return Box::pin(crate::secret_leases::command(way, actor, name, args)).await
        }
        PLUGIN_CHECK_COMMAND | PLUGIN_ADD_COMMAND | PLUGIN_APPROVE_COMMAND | PLUGIN_REMOVE_COMMAND => plugin_command(way, actor, name, args).await,
        // A hosted MCP server's sign-in, run by the hub itself (Bridge 2).
        pill_proto::integrations_exec::REMOTE_MCP_OAUTH_START_COMMAND | pill_proto::integrations_exec::REMOTE_MCP_OAUTH_POLL_COMMAND | pill_proto::integrations_exec::REMOTE_MCP_OAUTH_FINISH_COMMAND | pill_proto::integrations_exec::REMOTE_MCP_OAUTH_CANCEL_COMMAND => {
            crate::remote_mcp_oauth::command(way, actor, name, args).await
        }
        // A metered render's Approve, Cancel and the member's own upsert
        // (NI-W7): the hub's renders, never the record's.
        render if pill_proto::media_render::MEDIA_RENDER_COMMANDS.contains(&render) => return Box::pin(media_render::command(way, actor, name, args)).await,
        _ => return None,
    };
    Some(done)
}

// ------------------------------------------------- the owner's own plugins

/// The longest `from` or `written_by` a screen may say of a plugin.
const PLUGIN_FROM_MOST: usize = 80;

/// One of the owner's plugin files, as its machine read it and the hub
/// checked it again ([`crate::custom_plugins::custom_entry`]).
struct PluginRead {
    entry: Entry,
    manifest_json: String,
    canonical_file: String,
    /// The SVG its `icon` names, as its machine read it and the hub
    /// checked it again; None when it names none.
    icon_svg: Option<String>,
    node: NodeId,
}

/// A short line a screen says of a plugin (`from`, `written_by`): one line
/// of plain text, at most [`PLUGIN_FROM_MOST`] characters.
fn plugin_said(args: &Value, key: &str) -> Result<Option<String>, pill_proto::Rejected> {
    let Some(said) = opt_text(args, key)? else { return Ok(None) };
    if said.chars().count() > PLUGIN_FROM_MOST || said.chars().any(char::is_control) {
        return Err(pill_proto::Rejected::invalid(format!("`{key}` is one short line")));
    }
    Ok(Some(said))
}

/// The `manifest_sha256` `integration.plugin_check` answered, where a screen
/// passes it back to `integration.plugin_add`: `sha256:` and 64 hex
/// characters (or the 64 alone).
fn plugin_pin(args: &Value) -> Result<Option<String>, pill_proto::Rejected> {
    let Some(pinned) = opt_text(args, "manifest_sha256")? else { return Ok(None) };
    let hex = pinned.trim().to_ascii_lowercase();
    let hex = hex.strip_prefix("sha256:").unwrap_or(&hex);
    if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(pill_proto::Rejected::invalid("`manifest_sha256` is the hash `integration.plugin_check` answered"));
    }
    Ok(Some(pinned))
}

/// A connection of the custom tier whose plugin the hub keeps nothing of
/// (not a built-in's, not one of the owner's kept, passing or not): left by
/// a plugins file lost or unreadable as a whole. Listed to the owner and
/// removable ([`crate::custom_plugins::orphan_row`]).
fn orphaned(way: &WayIn, connection: &IntegrationConnectionRow) -> bool {
    let id = connection.integration_id.trim().to_lowercase();
    let built_in = catalog().get(&id).is_some() || catalog().iter().any(|entry| entry.manifest.id == id);
    connection.tier == pill_proto::IntegrationTier::Custom && !built_in && way.custom_plugins.kept_as(&id).is_none()
}

/// Reads the plugin file a command names (`file`, on `node`) on its
/// machine, and checks it again here in full: refused for a machine that
/// is not paired, is away or runs a pill.dev from before plugins of one's
/// own, and for a file that machine or the hub refuses.
async fn plugin_read(way: &WayIn, args: &Value) -> Result<PluginRead, pill_proto::Rejected> {
    use pill_proto::integrations_exec::plugin_path_check;
    use pill_proto::Rejected;
    let file = opt_text(args, "file")?.ok_or_else(|| Rejected::invalid("name the plugin's `file`"))?;
    plugin_path_check(&file).map_err(Rejected::invalid)?;
    let named = match opt_text(args, "node")? {
        Some(node) => node,
        None => opt_text(args, "node_id")?.ok_or_else(|| Rejected::invalid("name the `node` the file is on"))?,
    };
    let node = named.parse::<NodeId>().map_err(|_| Rejected::invalid(format!("{INVALID_ARG}: `node` is not a machine's id")))?;
    let id = node.clone();
    let row = way.record.read(move |store| store.find::<pill_proto::Node>(id.as_str())).await.map_err(|err| Rejected::Failed { error: err.to_string() })?;
    match row {
        None => return Err(Rejected::invalid(format!("no machine is paired as {node}"))),
        Some(row) if row.revoked => return Err(Rejected::invalid(format!("{} is no longer paired", row.name))),
        // A cloud sandbox holds none of the owner's files, and a plugin is
        // kept on a machine of the owner's own.
        Some(row) if row.sandbox.is_some() => return Err(Rejected::invalid(format!("{} is a cloud sandbox: add a plugin from one of your own machines", row.name))),
        Some(_) => {}
    }
    let files = way.files().ok_or_else(|| Rejected::Failed { error: "the hub is still starting: retry".into() })?;
    let op = IntegrationOp::PluginCheck { file };
    let (manifest_json, canonical_file, icon_svg) = match files.integration(&node, op, Duration::from_millis(PAIR_STEP_MS) + ANSWER_GRACE).await.map_err(Rejected::invalid)? {
        IntegrationResult::PluginChecked { manifest_json, canonical_file, icon_svg } => (manifest_json, canonical_file, icon_svg),
        IntegrationResult::Refused { reason } => return Err(Rejected::invalid(reason)),
        other => return Err(Rejected::invalid(format!("the machine answered something else: {}", kind(&other)))),
    };
    // What the machine answered is held to the same rules again.
    plugin_path_check(&canonical_file).map_err(|_| Rejected::invalid("the machine read a file not named pill-plugin.json"))?;
    let entry = crate::custom_plugins::custom_entry(&manifest_json, catalog()).map_err(Rejected::invalid)?;
    // Nor another kept plugin's program in Pill's installs (N1): said at
    // the check already, never first when it is added (M2 #41958).
    if let Some(why) = way.custom_plugins.program_taken(&entry.manifest) {
        return Err(Rejected::invalid(why));
    }
    // Its icon, only when its manifest names one, held to the hub's own
    // check: a stale or compromised machine never stores anything else.
    let icon_svg = icon_svg.filter(|_| entry.manifest.icon.as_deref().is_some_and(|icon| !icon.trim().is_empty()));
    if let Some(svg) = &icon_svg {
        pill_proto::integrations_exec::plugin_icon_svg_check(svg).map_err(|why| Rejected::invalid(format!("the plugin's icon: {why}")))?;
    }
    Ok(PluginRead { entry, manifest_json, canonical_file, icon_svg, node })
}

/// The plugin a command names (`plugin`, by its id).
/// Kept passing its checks (`Ok`), or kept but no longer passing them
/// (`Err`, its id and why): removable, never approved.
fn plugin_named(way: &WayIn, args: &Value) -> Result<Result<crate::custom_plugins::StoredCustomPlugin, (String, String)>, pill_proto::Rejected> {
    let id = opt_text(args, "plugin")?.ok_or_else(|| pill_proto::Rejected::invalid("name the `plugin`, by its id"))?.to_lowercase();
    match way.custom_plugins.kept_as(&id) {
        Some(Ok(plugin)) => Ok(Ok(plugin)),
        Some(Err(why)) => Ok(Err((id, why))),
        None => Err(pill_proto::Rejected::invalid(format!("no plugin `{id}` is added"))),
    }
}

/// Refuses a plugin that cannot be added: one of its id kept already, or a
/// connection of that id left from before (a plugin removed half-way, or
/// one connected by hand), which is never taken over: its profiles and
/// access were given to something else.
async fn not_added_yet(way: &WayIn, entry: &Entry) -> Result<(), pill_proto::Rejected> {
    if way.custom_plugins.kept_as(&entry.id).is_some() {
        return Err(pill_proto::Rejected::conflict(format!("{} is already added", entry.name())));
    }
    if connection_for(way, &entry.id).await?.is_some() {
        return Err(pill_proto::Rejected::conflict(format!("{} is connected already: disconnect the existing connection first", entry.id)));
    }
    Ok(())
}

/// The connection the record keeps for `integration`, if any.
async fn connection_for(way: &WayIn, integration: &str) -> Result<Option<IntegrationConnectionRow>, pill_proto::Rejected> {
    let key = integration.to_owned();
    way.record
        .read(move |store| Ok(store.all::<IntegrationConnectionRow>()?.into_iter().find(|c| c.integration_id == key)))
        .await
        .map_err(|err| pill_proto::Rejected::Failed { error: err.to_string() })
}

/// The owner's own plugins (§5.3, §7.3): `integration.plugin_check`,
/// `.plugin_add`, `.plugin_approve` and `.plugin_remove`, the owner's
/// alone and never written to the record. A plugin is added in test (no
/// agent may use it); approved, it is connected on its machine (custom
/// tier, the levels its manifest offers) so access can be given at once;
/// removed, its connection goes with every profile, access and grant of
/// it, and its files stay on its machine.
///
/// A boxed future of a named type, never an opaque one: approving and
/// removing send `integration.connect` and `.disconnect` on the way in
/// ([`WayIn::send_now`]), which holds these very commands, and an opaque
/// future there would need its own `Send` to know its own.
type PluginStep<'a> = std::pin::Pin<Box<dyn std::future::Future<Output = Result<pill_proto::Applied, pill_proto::Rejected>> + Send + 'a>>;

fn plugin_command<'a>(way: &'a WayIn, actor: &'a Actor, name: &'a str, args: &'a Value) -> PluginStep<'a> {
    Box::pin(plugin_step(way, actor, name, args))
}

async fn plugin_step(way: &WayIn, actor: &Actor, name: &str, args: &Value) -> Result<pill_proto::Applied, pill_proto::Rejected> {
    use crate::custom_plugins::{execution_of, pin_matches, plugin_kind, sha256_of, CustomPluginState, StoredCustomPlugin};
    use pill_proto::{Applied, Output, Rejected};
    owner_only(way, actor, name).await?;
    let output = match name {
        PLUGIN_CHECK_COMMAND => {
            let read = plugin_read(way, args).await?;
            let manifest = &read.entry.manifest;
            Output::IntegrationPluginChecked {
                id: read.entry.id.clone(),
                name: manifest.name.clone(),
                plugin_kind: plugin_kind(manifest).to_owned(),
                category: read.entry.raw.get("category").as_ref().and_then(Value::as_str).map(str::to_owned),
                subcategory: manifest.subcategory.clone(),
                program: manifest.binary_name.clone().or_else(|| manifest.runtime.command.clone()),
                summary: Some(read.entry.summary().to_owned()).filter(|line| !line.is_empty()),
                file: read.canonical_file,
                manifest_sha256: sha256_of(&read.manifest_json),
                execution: Some(Box::new(execution_of(manifest))),
                icon_svg: read.icon_svg,
            }
        }
        PLUGIN_ADD_COMMAND => {
            let from = plugin_said(args, "from")?.unwrap_or_else(|| "file".to_owned());
            let written_by = plugin_said(args, "written_by")?;
            let pinned = plugin_pin(args)?;
            let read = plugin_read(way, args).await?;
            // What was checked is what is added: a file changed on its
            // machine since `integration.plugin_check` read it is refused,
            // never added unseen.
            if let Some(pinned) = &pinned {
                if !pin_matches(pinned, &read.manifest_json) {
                    return Err(Rejected::conflict(format!("{} changed since it was checked: check it again, then add it", read.canonical_file)));
                }
            }
            // Nor the same text from another folder: a link pointed
            // elsewhere since the ask showed where it led. The scripts it
            // runs are the ones beside its file.
            if opt_text(args, "canonical_file")?.is_some_and(|shown| shown != read.canonical_file) {
                return Err(Rejected::conflict(format!("the plugin's file is {} now, not the one asked about: check it again, then add it", read.canonical_file)));
            }
            // One owner's step at a time, from here to its write.
            let _step = way.custom_plugins.steps.lock().await;
            not_added_yet(way, &read.entry).await?;
            let plugin = StoredCustomPlugin {
                id: read.entry.id.clone(),
                node: read.node,
                file: read.canonical_file,
                state: CustomPluginState::Test,
                from,
                written_by,
                manifest_sha256: sha256_of(&read.manifest_json),
                manifest_json: read.manifest_json,
                icon_svg: read.icon_svg,
                added_at: way.clock.now(),
                approved_at: None,
            };
            // A refusal of the plugin's own (its program another kept plugin's,
            // M2 #41958) is the owner's to fix, never the hub failing.
            way.custom_plugins
                .add(plugin)
                .map_err(|why| if why.contains("already added") { Rejected::conflict(why) } else if why.ends_with(BIN_COLLISION_FIX) { Rejected::invalid(why) } else { Rejected::Failed { error: why } })?;
            Output::IntegrationPluginAdded { id: read.entry.id, state: CustomPluginState::Test.as_str().to_owned() }
        }
        PLUGIN_APPROVE_COMMAND => {
            let _step = way.custom_plugins.steps.lock().await;
            let plugin = match plugin_named(way, args)? {
                Ok(plugin) => plugin,
                Err((id, why)) => return Err(Rejected::invalid(format!("{id} no longer passes its checks ({why}): remove it, then add it again"))),
            };
            // What the member's ask showed is what is approved: a plugin
            // removed and added again since with another manifest, or with
            // the same one from another folder or machine (whose scripts
            // would run), is refused. His own screen names none of them.
            let text = plugin_pin(args)?.is_none_or(|pinned| pin_matches(&pinned, &plugin.manifest_json));
            let node = opt_text(args, "node")?.is_none_or(|node| node == plugin.node.as_str());
            let file = opt_text(args, "file")?.is_none_or(|file| file == plugin.file);
            if !(text && node && file) {
                return Err(Rejected::conflict(format!("{} changed since its approval was asked for: ask again", plugin.id)));
            }
            let now = way.clock.now();
            // Approved first: only an approved plugin is connected.
            let (plugin, was_test) = way
                .custom_plugins
                .update(&plugin.id, |kept| {
                    let was_test = kept.state != CustomPluginState::Ok;
                    if was_test {
                        kept.state = CustomPluginState::Ok;
                        kept.approved_at = Some(now);
                    }
                    was_test
                })
                .map_err(|error| Rejected::Failed { error })?
                .ok_or_else(|| Rejected::invalid(format!("no plugin `{}` is added", plugin.id)))?;
            // Its connection, made where there is none (approving again
            // makes sure of it): on its machine, the custom tier, the
            // levels its manifest offers (`check_member_command`), and the
            // manifest's say on other machines until the owner gives one.
            let connected: Result<(), Rejected> = async {
                if connection_for(way, &plugin.id).await?.is_some() {
                    return Ok(());
                }
                let connect = json!({ "integration_id": plugin.id, "tier": "custom", "default_node": plugin.node });
                let made: std::pin::Pin<Box<dyn std::future::Future<Output = Result<Applied, Rejected>> + Send + '_>> = Box::pin(way.send_now(actor.clone(), None, "integration.connect", connect, Vec::new()));
                match made.await {
                    Ok(_) => Ok(()),
                    // Made meanwhile by another screen: as good.
                    Err(refused) if matches!(refused, Rejected::Conflict { .. }) && connection_for(way, &plugin.id).await?.is_some() => Ok(()),
                    Err(refused) => Err(refused),
                }
            }
            .await;
            // Not connected, for any reason: back in test, as it was, so no
            // agent sees a plugin no one can be given.
            if let Err(refused) = connected {
                if was_test {
                    // A rollback that cannot be written is said, never in
                    // place of why it was not connected.
                    let back = way.custom_plugins.update(&plugin.id, |kept| {
                        kept.state = CustomPluginState::Test;
                        kept.approved_at = None;
                    });
                    if let Err(error) = back {
                        eprintln!("pill-hub: {} was not connected and could not be put back in test: {error}", plugin.id);
                    }
                }
                return Err(refused);
            }
            Output::IntegrationPluginApproved { id: plugin.id, state: CustomPluginState::Ok.as_str().to_owned() }
        }
        PLUGIN_REMOVE_COMMAND => {
            let _step = way.custom_plugins.steps.lock().await;
            // One that no longer passes its checks is removed all the same,
            // and so is a custom-tier connection whose plugin the hub no
            // longer keeps at all (its whole file lost or unreadable).
            let id = match plugin_named(way, args) {
                Ok(Ok(plugin)) => plugin.id,
                Ok(Err((id, _))) => id,
                Err(none) => {
                    let id = opt_text(args, "plugin")?.unwrap_or_default().to_lowercase();
                    if !connection_for(way, &id).await?.is_some_and(|connection| orphaned(way, &connection)) {
                        return Err(none);
                    }
                    id
                }
            };
            // Its connection first, with every profile, access and grant of
            // it (and each profile's secrets and folder wiped on its
            // machine): a plugin is never forgotten with its access left.
            if let Some(connection) = connection_for(way, &id).await? {
                let disconnect = json!({ "connection": connection.id });
                let gone: std::pin::Pin<Box<dyn std::future::Future<Output = Result<Applied, Rejected>> + Send + '_>> = Box::pin(way.send_now(actor.clone(), None, "integration.disconnect", disconnect, Vec::new()));
                gone.await?;
            }
            way.custom_plugins.remove(&id).map_err(|error| Rejected::Failed { error })?;
            Output::IntegrationPluginRemoved { id }
        }
        other => return Err(Rejected::invalid(format!("`{other}` is not a plugin command"))),
    };
    Ok(Applied { revision: way.record.revision(), events: Vec::new(), output, replayed: false })
}

/// Whether `pane` is one an integration's setup sends its owner to: a
/// built-in whose way in is a machine's permission (`local_permission`),
/// and a pane that way names (`os_permissions`). No other integration opens
/// any.
fn opens_pane(entry: &Entry, pane: pill_proto::integrations_exec::LocalPermissionPane) -> bool {
    use pill_plugin::integration::{AuthFlow, OsPermission};
    use pill_proto::integrations_exec::LocalPermissionPane;
    let permission = match pane {
        LocalPermissionPane::Calendars => OsPermission::Calendars,
        LocalPermissionPane::Reminders => OsPermission::Reminders,
        LocalPermissionPane::FullDiskAccess => OsPermission::FullDiskAccess,
        LocalPermissionPane::Automation => OsPermission::Automation,
        LocalPermissionPane::Unknown => return false,
    };
    entry.manifest.built_in && entry.package_dir.is_none() && entry.manifest.auth.ways().iter().any(|way| way.flow == AuthFlow::LocalPermission && way.os_permissions.contains(&permission))
}

/// `node_id` as a pane's opening takes it: `node` stands in for it where it
/// is left out, as the machine is named elsewhere.
fn node_id_or_node(args: &Value) -> Value {
    let mut args = args.clone();
    if let Some(map) = args.as_object_mut() {
        if map.get("node_id").is_none_or(Value::is_null) {
            if let Some(node) = map.get("node").cloned() {
                map.insert("node_id".into(), node);
            }
        }
    }
    args
}

/// `integration.open_privacy_pane`: one pane of System Settings › Privacy &
/// Security ([`LocalPermissionPane`], a closed list: never an address)
/// opened on the owner's Mac `node_id` (or `node`), for the integration
/// `integration_id`, which must ask for that permission ([`opens_pane`]).
/// The owner's alone; a machine that is no Mac is told so before it is
/// asked, and one from before is told to update
/// ([`crate::files::Files::integration`]'s gates). Never written.
///
/// [`LocalPermissionPane`]: pill_proto::integrations_exec::LocalPermissionPane
async fn open_privacy_pane(way: &WayIn, actor: &Actor, args: &Value) -> Result<pill_proto::Applied, pill_proto::Rejected> {
    use pill_proto::integrations_exec::LocalPermissionPane;
    use pill_proto::{Applied, Output, Rejected};
    owner_only(way, actor, OPEN_PRIVACY_PANE_COMMAND).await?;
    let args = node_id_or_node(args);
    let pane = match args.get("pane").cloned().map(serde_json::from_value::<LocalPermissionPane>) {
        Some(Ok(pane)) if pane != LocalPermissionPane::Unknown => pane,
        _ => return Err(Rejected::invalid("`pane` is `calendars`, `reminders`, `full_disk_access` or `automation`")),
    };
    let Target { entry, node, .. } = target_of(way, &args, false).await?;
    if !opens_pane(&entry, pane) {
        return Err(Rejected::invalid(format!("{}'s setup asks for no such permission of a Mac's", entry.name())));
    }
    let id = node.clone();
    let row = way.record.read_fast(move |store| store.find::<pill_proto::Node>(id.as_str())).await.map_err(|err| Rejected::Failed { error: err.to_string() })?;
    let row = row.ok_or_else(|| Rejected::invalid("no machine of the workspace has that id"))?;
    let said = |ok: bool, error: Option<String>| Ok(Applied { revision: way.record.revision(), events: Vec::new(), output: Output::IntegrationOwnerStep { ok, stdout: None, stderr: None, exit_code: None, error }, replayed: false });
    if matches!(pill_proto::integrations_exec::os_kind_of(&row.os), Some(kind) if kind != "macos") {
        return said(false, Some(format!("Only a Mac has System Settings to open: {} is not one", row.name)));
    }
    let files = way.files().ok_or_else(|| Rejected::Failed { error: "the hub is still starting: retry".into() })?;
    match files.integration(&node, IntegrationOp::OpenPrivacyPane { pane }, Duration::from_millis(PAIR_STEP_MS) + ANSWER_GRACE).await {
        Ok(IntegrationResult::PrivacyPaneOpened { ok, reason }) => said(ok, reason),
        Ok(IntegrationResult::Refused { reason }) | Err(reason) => said(false, Some(reason)),
        Ok(other) => Err(Rejected::Failed { error: format!("the machine answered something else: {}", kind(&other)) }),
    }
}

/// The owner's own check of an integration's machine permissions
/// (`local_permission`), once `probed` failed with its tool there: macOS is
/// asked, on that Mac's screen, for what it has not been asked yet
/// ([`IntegrationOp::LocalPermissionAsk`]), and the check run again once it
/// answered. A check that passed is never asked over, nor its answer
/// changed. A check alone never asks, so nothing the hub runs by itself
/// (the health check) raises a question. A machine from before asks nothing
/// apart: its check stands as it was, as it does where nothing was asked.
///
/// `press`: what the screen said (`ask_permission`). True, the owner's press
/// for it; false, a look of the sheet's own, which asks nothing; not said, a
/// screen from before or a Connect: asked only where the check itself found
/// macOS has not asked, which that screen's check had macOS do before.
async fn asked_first(way: &WayIn, actor: &Actor, target: &Target, provider: Option<&str>, op: IntegrationOp, probed: IntegrationResult, press: Option<bool>) -> Result<IntegrationResult, String> {
    let IntegrationResult::Probed { found: true, ok: false, reason } = &probed else { return Ok(probed) };
    let unasked = reason.as_deref().is_some_and(|reason| reason.contains(pill_proto::integrations_exec::LOCAL_PERMISSION_NOT_ASKED));
    if !press.unwrap_or(unasked) {
        return Ok(probed);
    }
    let entry = &target.entry;
    let asks = entry.manifest.built_in && entry.package_dir.is_none() && entry.manifest.way(provider).is_ok_and(|way| way.flow == pill_plugin::integration::AuthFlow::LocalPermission);
    let Some(files) = way.files().filter(|files| asks && files.asks_local_permissions(&target.node)) else { return Ok(probed) };
    let ask = IntegrationOp::LocalPermissionAsk { integration_id: entry.id.clone() };
    let wait = Duration::from_millis(pill_proto::integrations_exec::LOCAL_PERMISSION_ASK_DEADLINE_MS) + ANSWER_GRACE;
    match files.integration(&target.node, ask, wait).await {
        Ok(IntegrationResult::LocalPermissionAsked { asked: true, reason: Some(reason) }) => Ok(IntegrationResult::Probed { found: true, ok: false, reason: Some(reason) }),
        Ok(IntegrationResult::LocalPermissionAsked { asked: true, reason: None }) => probe(way, actor, &target.node, op).await,
        // Nothing was asked (Dia, a permission refused already, another
        // question up), or it could not be put: the check stands, and is
        // not run a second time.
        _ => Ok(probed),
    }
}

async fn setup_command(way: &WayIn, actor: &Actor, name: &str, args: &Value) -> Result<pill_proto::Applied, pill_proto::Rejected> {
    use pill_proto::{Applied, Output, Rejected};
    owner_only(way, actor, name).await?;
    // A hosted server's API key is the hub's to keep and test, never a
    // machine's ([`crate::remote_mcp_key`]).
    if let Some(output) = crate::remote_mcp_key::setup(way, actor, name, args).await? {
        return Ok(Applied { revision: way.record.revision(), events: Vec::new(), output, replayed: false });
    }
    let files = way.files().ok_or_else(|| Rejected::Failed { error: "the hub is still starting: retry".into() })?;
    let failed = |error: String| Rejected::Failed { error };
    let output = match name {
        INSTALL_COMMAND => {
            if opt_text(args, "node_id")?.is_none() {
                return Err(Rejected::invalid("name the `node_id` to install on"));
            }
            let target = target_of(way, args, false).await?;
            // A machine of a system it does not run on is told so before it
            // is asked; the machine itself refuses it too
            // (`InstallOrder::os_support`).
            if let Some(why) = node_os_refusal(way, &target.entry, &target.node).await? {
                return Ok(Applied { revision: way.record.revision(), events: Vec::new(), output: Output::IntegrationInstalled { ok: false, installed: false, version: None, error: Some(why) }, replayed: false });
            }
            let order = plan_install(&target.entry).map_err(Rejected::invalid)?;
            match files.integration(&target.node, IntegrationOp::Install { install: order }, INSTALL_WAIT + ANSWER_GRACE).await.map_err(failed)? {
                IntegrationResult::Installed { installed, version, reason } => Output::IntegrationInstalled { ok: installed, installed, version, error: reason },
                IntegrationResult::Refused { reason } => Output::IntegrationInstalled { ok: false, installed: false, version: None, error: Some(reason) },
                other => return Err(failed(format!("the machine answered something else: {}", kind(&other)))),
            }
        }
        SECRET_SET_COMMAND => {
            let target = target_of(way, args, true).await?;
            let Some(Value::Object(given)) = args.get("secrets") else { return Err(Rejected::invalid("`secrets` is an object of each secret's name to its value")) };
            if given.is_empty() {
                return Err(Rejected::invalid("give at least one secret to keep"));
            }
            let mut values = BTreeMap::new();
            for (key, value) in given {
                let Value::String(value) = value else { return Err(Rejected::invalid(format!("{key:?}'s value is text"))) };
                if value.is_empty() || value.contains('\0') {
                    return Err(Rejected::invalid(format!("{key:?}'s value is empty or holds a NUL byte")));
                }
                values.insert(key.clone(), value.clone());
            }
            let provider = target.entry.provider_of(target.row.as_ref());
            chosen_way(&target.entry, provider)?;
            let named = named_secrets(&target.entry, provider, values.keys().cloned())?;
            let secrets = SecretMap(named.iter().map(|(key, env)| (env.clone(), values.get(key).cloned().unwrap_or_default())).collect());
            let op = IntegrationOp::ProfileSecretSet { integration_id: target.entry.id.clone(), profile: slug_of(target.row.as_ref()), secrets };
            match files.integration(&target.node, op, Duration::from_millis(PAIR_STEP_MS) + ANSWER_GRACE).await.map_err(failed)? {
                IntegrationResult::SecretsSaved { saved } => {
                    signed_in_again(way, &target.entry, target.row.as_ref());
                    Output::IntegrationSecretsSaved { ok: true, saved_keys: named.into_iter().filter(|(_, env)| saved.contains(env)).map(|(key, _)| key).collect() }
                }
                IntegrationResult::Refused { reason } => return Err(failed(reason)),
                other => return Err(failed(format!("the machine answered something else: {}", kind(&other)))),
            }
        }
        SECRET_IMPORT_COMMAND => {
            let target = target_of(way, args, true).await?;
            let order = plan_secret_import(&target.entry, target.row.as_ref(), opt_text(args, "provider")?.as_deref()).map_err(Rejected::invalid)?;
            let (name, env) = (order.name.clone(), order.env.clone());
            let op = IntegrationOp::ProfileSecretImport { integration_id: target.entry.id.clone(), profile: slug_of(target.row.as_ref()), source: order.source, env: order.env, pattern: order.pattern };
            match files.integration(&target.node, op, Duration::from_millis(PAIR_STEP_MS) + ANSWER_GRACE).await.map_err(failed)? {
                IntegrationResult::SecretImported { saved, account_label } => {
                    signed_in_again(way, &target.entry, target.row.as_ref());
                    Output::IntegrationSecretImported { ok: true, saved_keys: if saved.contains(&env) { vec![name] } else { Vec::new() }, account_label: account_label.as_deref().and_then(shown_account_label) }
                }
                IntegrationResult::Refused { reason } => return Err(failed(reason)),
                other => return Err(failed(format!("the machine answered something else: {}", kind(&other)))),
            }
        }
        SECRET_CLEAR_COMMAND => {
            let target = target_of(way, args, true).await?;
            let provider = target.entry.provider_of(target.row.as_ref());
            chosen_way(&target.entry, provider)?;
            let keys: Vec<String> = match args.get("keys") {
                None | Some(Value::Null) => Vec::new(),
                Some(Value::Array(keys)) => keys.iter().map(|key| key.as_str().map(str::to_owned).ok_or_else(|| Rejected::invalid("`keys` are the secrets' names, as text"))).collect::<Result<_, _>>()?,
                Some(_) => return Err(Rejected::invalid("`keys` is a list of the secrets' names")),
            };
            // A sign-in the hub keeps and hands over (`oauth_pkce`), cleared
            // whole or by any variable it is handed in: signed out for real,
            // never handed over again behind the owner's back.
            let envs = target.row.as_ref().map(|row| oauth_pkce::handed_envs(&target.entry, row.provider.as_deref())).unwrap_or_default();
            let (handed, keys): (Vec<String>, Vec<String>) = keys.into_iter().partition(|key| envs.contains(key));
            // None named: every one the profile's way in asks for.
            // Worked out first: a name it does not know signs nothing out.
            let named = if keys.is_empty() { secret_names(&target.entry, provider).into_iter().collect() } else { named_secrets(&target.entry, provider, keys.clone())? };
            // Why some of it may still be on a machine: said once everything
            // else asked for is cleared too.
            let mut held = None;
            if let Some(row) = target.row.as_ref().filter(|_| !envs.is_empty() && (!handed.is_empty() || keys.is_empty())) {
                held = oauth_pkce::clear(way, &target.entry, row, &target.node).await.map_err(failed)?;
                if keys.is_empty() && !handed.is_empty() {
                    return match held {
                        Some(why) => Err(failed(why)),
                        None => Ok(Applied { revision: way.record.revision(), events: Vec::new(), output: Output::IntegrationSecretsCleared { ok: true, cleared_keys: handed }, replayed: false }),
                    };
                }
            }
            let envs: Vec<String> = if keys.is_empty() { Vec::new() } else { named.iter().map(|(_, env)| env.clone()).collect() };
            let op = IntegrationOp::ProfileSecretClear { integration_id: target.entry.id.clone(), profile: slug_of(target.row.as_ref()), keys: envs };
            let answered = files.integration(&target.node, op, Duration::from_millis(PAIR_STEP_MS) + ANSWER_GRACE).await;
            if let Some(why) = held {
                return Err(failed(why));
            }
            match answered.map_err(failed)? {
                IntegrationResult::SecretsCleared { cleared } => {
                    Output::IntegrationSecretsCleared { ok: true, cleared_keys: handed.into_iter().chain(named.into_iter().filter(|(_, env)| cleared.contains(env)).map(|(key, _)| key)).collect() }
                }
                IntegrationResult::Refused { reason } => return Err(failed(reason)),
                other => return Err(failed(format!("the machine answered something else: {}", kind(&other)))),
            }
        }
        TEST_COMMAND => {
            // A hosted server's profile is checked by the hub itself, as
            // the health check checks it: no machine keeps it.
            if let Some(output) = health::manual_remote_test(way, args, None).await? {
                return Ok(Applied { revision: way.record.revision(), events: Vec::new(), output, replayed: false });
            }
            let target = target_of(way, args, true).await?;
            // A profile of an integration with more than one way in is
            // checked under its own, never passed for want of a test.
            chosen_way(&target.entry, target.entry.provider_of(target.row.as_ref()))?;
            // A sign-in the hub keeps for the program (`oauth_pkce`), renewed
            // and handed to the machine before it is tested.
            let fresh = match &target.row {
                Some(row) => oauth_pkce::ensure_fresh(way, &target.entry, row, &target.node).await,
                None => Ok(()),
            };
            let op = plan_probe(&target.entry, target.row.as_ref(), EXEC_TIMEOUT_DEFAULT_MS).map_err(Rejected::invalid)?;
            let probed = match fresh {
                Ok(()) => app_named(&target.entry, pair_checked(target.row.as_ref(), probe(way, actor, &target.node, op).await.map_err(failed)?, false)),
                Err(reason) => IntegrationResult::Refused { reason },
            };
            oauth_pkce::missed(way, &target.node, &probed);
            checked(way, &target, &probed).await;
            match probed {
                IntegrationResult::Probed { found: false, reason, .. } => Output::IntegrationTested { ok: false, summary: None, error: Some(reason.unwrap_or_else(|| format!("{} is not installed on that machine", target.entry.name()))) },
                IntegrationResult::Probed { ok: true, .. } => {
                    checked_ok(way, &target.entry, target.row.as_ref());
                    Output::IntegrationTested { ok: true, summary: Some(format!("{} answered as {}", target.entry.name(), slug_of(target.row.as_ref()))), error: None }
                }
                IntegrationResult::Probed { reason, .. } => Output::IntegrationTested { ok: false, summary: None, error: Some(reason.unwrap_or_else(|| "its check did not pass".into())) },
                IntegrationResult::Refused { reason } => Output::IntegrationTested { ok: false, summary: None, error: Some(reason) },
                other => return Err(failed(format!("the machine answered something else: {}", kind(&other)))),
            }
        }
        OWNER_STEP_COMMAND => {
            let step = match opt_text(args, "step")?.as_deref() {
                Some("login") => OwnerStep::Login,
                Some("probe") => OwnerStep::Probe,
                Some("logout") => OwnerStep::Logout,
                Some("login_complete") => OwnerStep::LoginComplete,
                _ => return Err(Rejected::invalid("`step` is `login`, `login_complete`, `probe` or `logout`")),
            };
            // The code its page showed, for a sign-in's second step alone:
            // never said back, whatever is wrong with it.
            let code = match (step, opt_text(args, "code")?) {
                (OwnerStep::LoginComplete, Some(code)) => Some(SecretString::new(code)),
                (OwnerStep::LoginComplete, None) => return Err(Rejected::invalid("paste the code the sign-in page showed")),
                (_, Some(_)) => return Err(Rejected::invalid("only `step: login_complete` takes a `code`")),
                (_, None) => None,
            };
            let mut target = target_of(way, args, false).await?;
            // A sign-in finished with a pasted code runs live
            // (`integration.owner_step_start`), never as one step: only a
            // screen from before those asks for it here, and it has nowhere
            // to take the code. Said before anything is sent to the machine.
            if step == OwnerStep::Login && signing_way(&target.entry, target.row.as_ref(), opt_text(args, "provider")?.as_deref()).is_some_and(|auth_way| auth_way.pastes_code()) {
                return Err(Rejected::invalid(PASTED_CODE_NEEDS_A_NEWER_SCREEN));
            }
            // A sign-out with no profile named runs in the `default` folder:
            // where a profile is kept under that slug, it is that profile's,
            // held to its own way in and kept as signed out, never a session
            // gone from its machine while its row still says signed in.
            if step == OwnerStep::Logout && target.row.is_none() && opt_text(args, "profile_id")?.is_none() {
                let key = target.entry.id.clone();
                let kept = way
                    .record
                    .read(move |store| Ok(store.all::<IntegrationProfileRow>()?.into_iter().any(|p| p.integration_id == key && p.slug == DEFAULT_PROFILE)))
                    .await
                    .map_err(|err| Rejected::Failed { error: err.to_string() })?;
                if kept {
                    let mut named = args.clone();
                    named["profile_id"] = json!(DEFAULT_PROFILE);
                    target = target_of(way, &named, true).await?;
                }
            }
            // The host's check runs as `integration.profile_test` does: its
            // test, then its cleanup whatever the test did (Blender's
            // `session.shutdown`), or the site's own check (WordPress).
            if step == OwnerStep::Probe {
                // The profile's way in, else the one the owner names (as
                // `login` takes it), checked as `profile_test` checks it.
                // A profile's check runs under the profile's own way in: a
                // way in named beside it must be that one, never another
                // nor one the profile has not chosen.
                let named = opt_text(args, "provider")?;
                let own = target.entry.provider_of(target.row.as_ref());
                let provider = match (&target.row, named.as_deref()) {
                    (Some(_), Some(given)) if own != Some(given) => {
                        return Err(Rejected::invalid(format!("that profile signs in {}: a check runs under the profile's own way in", own.map_or_else(|| "no way chosen yet".to_owned(), |own| format!("with `{own}`, not `{given}`")))));
                    }
                    (Some(_), _) => own,
                    (None, given) => given,
                };
                chosen_way(&target.entry, provider)?;
                let op = plan_probe_with_provider(&target.entry, target.row.as_ref(), provider, EXEC_TIMEOUT_DEFAULT_MS).map_err(Rejected::invalid)?;
                // OpenBao's one-time token (NI-W4): checked once the address
                // answers, dropped on the machine at once, never kept.
                let verify = vault_lease::credential_arg(&json!({ "credential": args.get("verify_token").cloned().unwrap_or(Value::Null) })).map_err(|why| Rejected::invalid(why.replace("credential", "verify_token")))?;
                let probed = probe(way, actor, &target.node, op.clone()).await.map_err(failed)?;
                // The owner's press (`ask_permission: true`) has macOS ask
                // where it has not yet; a look of the sheet's own never does.
                let press = args.get("ask_permission").and_then(Value::as_bool);
                let probed = asked_first(way, actor, &target, provider, op, probed, press).await.map_err(failed)?;
                let probed = app_named(&target.entry, pair_checked(target.row.as_ref(), probed, false));
                checked(way, &target, &probed).await;
                let output = match probed {
                    IntegrationResult::Probed { found, ok, reason } => {
                        let mut passed = found && ok;
                        let mut error = (!passed).then(|| reason.unwrap_or_else(|| if found { "its check did not pass".into() } else { format!("{} is not installed on that machine", target.entry.name()) }));
                        if let (true, Some(token)) = (passed, verify) {
                            if let Err(why) = vault_lease::verify_token(way, &target.entry, target.row.as_ref(), &target.node, token).await {
                                passed = false;
                                error = Some(why);
                            }
                        }
                        Output::IntegrationOwnerStep { ok: passed, stdout: None, stderr: None, exit_code: Some(if passed { 0 } else { 1 }), error }
                    }
                    IntegrationResult::Refused { reason } => Output::IntegrationOwnerStep { ok: false, stdout: None, stderr: None, exit_code: None, error: Some(reason) },
                    other => return Err(failed(format!("the machine answered something else: {}", kind(&other)))),
                };
                return Ok(Applied { revision: way.record.revision(), events: Vec::new(), output, replayed: false });
            }
            // A profile is signed out, and its sign-in finished, under its
            // own way in, as it is checked: a way in named beside it must be
            // that one.
            if matches!(step, OwnerStep::Logout | OwnerStep::LoginComplete) {
                if let (Some(_), Some(given)) = (&target.row, opt_text(args, "provider")?) {
                    let own = target.entry.provider_of(target.row.as_ref());
                    if own != Some(given.as_str()) {
                        return Err(Rejected::invalid(format!(
                            "that profile signs in {}: it is {} under the profile's own way in",
                            own.map_or_else(|| "no way chosen yet".to_owned(), |own| format!("with `{own}`, not `{given}`")),
                            if step == OwnerStep::Logout { "signed out" } else { "signed in" }
                        )));
                    }
                }
            }
            // A Bitwarden profile on its own server: that server set first
            // (NI-W4), so the sign-in and every unlock reach it.
            if step == OwnerStep::Login {
                vault_lease::bitwarden_server_first(way, actor, &target.entry, target.row.as_ref(), &target.node).await.map_err(Rejected::invalid)?;
            }
            let run = match &target.row {
                Some(row) => plan_owner_step_for(&target.entry, Some(row), step),
                None => plan_owner_step(&target.entry, DEFAULT_PROFILE, opt_text(args, "provider")?.as_deref(), step),
            }
            .map_err(Rejected::invalid)?;
            // Telegram's server reads its session as it starts: one running
            // goes on signed in until it is ended.
            let ends_server = step == OwnerStep::Logout && run.telegram_auth.is_some();
            // Checked before it leaves, on the vector it goes in: the
            // placeholder itself is filled in on the machine alone.
            if let Some(code) = &code {
                let (_, after_dashes) = owner_step_code_slot(&run.argv).map_err(Rejected::invalid)?;
                owner_step_code_check(code.expose(), !after_dashes).map_err(Rejected::invalid)?;
            }
            match owner_step(way, actor, &target.node, run, step, code).await.map_err(failed)? {
                IntegrationResult::Ran(out) => {
                    if ends_server && out.exit_code == Some(0) {
                        signed_in_again(way, &target.entry, target.row.as_ref());
                    }
                    // Signed out: the profile is kept as one, never shown
                    // signed in until a check passes again.
                    if step == OwnerStep::Logout && out.exit_code == Some(0) {
                        signed_out(way, target.row.as_ref()).await;
                    }
                    // In or out, what its server's sessions hold is of
                    // before: ended here too, for a machine that does not
                    // end them itself.
                    if out.exit_code == Some(0) {
                        signed_in_again(way, &target.entry, target.row.as_ref());
                    }
                    Output::IntegrationOwnerStep { ok: out.exit_code == Some(0), stdout: Some(out.stdout), stderr: Some(out.stderr), exit_code: out.exit_code, error: None }
                }
                IntegrationResult::Refused { reason } => Output::IntegrationOwnerStep { ok: false, stdout: None, stderr: None, exit_code: None, error: Some(reason) },
                other => return Err(failed(format!("the machine answered something else: {}", kind(&other)))),
            }
        }
        other => return Err(Rejected::invalid(format!("`{other}` is not an integration's setup command"))),
    };
    Ok(Applied { revision: way.record.revision(), events: Vec::new(), output, replayed: false })
}

/// A profile signed in anew on its machine (its secret read from an app or
/// kept by the owner, or its own sign-in run again), or signed out there:
/// the MCP engine forgets its last refused token and ends the sessions its
/// server opened with the old one, at every level
/// ([`crate::mcp_proxy::McpHub::profile_signed_in_again`]).
fn signed_in_again(way: &WayIn, entry: &Entry, row: Option<&IntegrationProfileRow>) {
    if let Some(row) = row {
        profile_signed_in_again(way, &entry.id, &row.id);
    }
}

/// [`signed_in_again`], by the integration's and the profile's ids.
fn profile_signed_in_again(way: &WayIn, integration: &str, profile: &pill_proto::IntegrationProfileId) {
    if let Some(mcp) = way.mcp.get() {
        mcp.profile_signed_in_again(integration, profile);
    }
}

/// A profile whose test passed with no secret changed: the MCP engine
/// forgets its last refused token, its live sessions kept
/// ([`crate::mcp_proxy::McpHub::profile_checked_ok`]).
fn checked_ok(way: &WayIn, entry: &Entry, row: Option<&IntegrationProfileRow>) {
    if let (Some(row), Some(mcp)) = (row, way.mcp.get()) {
        mcp.profile_checked_ok(&entry.id, &row.id);
    }
}

/// What `integration.profile_secret_import` asks of a profile's machine:
/// the source, and the one secret's manifest name, variable and pattern.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SecretImportOrder {
    pub source: pill_proto::integrations_exec::LocalSecretSource,
    pub name: String,
    pub env: String,
    pub pattern: Option<String>,
}

/// `integration.profile_secret_import` checked against the manifest: a
/// built-in's way in (the profile's own, or `provider` where the owner
/// names one) that reads its one secret from an app on the machine
/// (`local_secret_import`), kept as that importer's own variable. A way
/// named beside a profile keeps the same secret the profile's own way
/// reads, by name and variable: an older pasted-token profile is
/// refreshed from the app, never left with a secret it does not read.
pub fn plan_secret_import(entry: &Entry, row: Option<&IntegrationProfileRow>, provider: Option<&str>) -> Result<SecretImportOrder, String> {
    if !entry.manifest.built_in || entry.package_dir.is_some() {
        return Err(format!("{} reads no app's sign-in: only a built-in integration does", entry.name()));
    }
    let own = entry.provider_of(row);
    let way = entry.manifest.way(provider.or(own))?;
    let Some(import) = way.local_secret_import else {
        return Err(format!("{}'s way in reads no app's sign-in: paste its secret instead", entry.name()));
    };
    let [secret] = way.secrets else {
        return Err(format!("{}'s way in reads one secret from the app", entry.name()));
    };
    if secret.env != import.env() || import.integration_id() != entry.manifest.id {
        return Err(format!("{}'s way in names a secret its importer does not read", entry.name()));
    }
    if let (Some(_), Some(given)) = (row, provider) {
        if Some(given) != own {
            let kept = entry.manifest.way(own)?;
            if !kept.secrets.iter().any(|kept| kept.name == secret.name && kept.env == secret.env) {
                return Err(format!("that profile signs in {}, which keeps another secret: add a profile for this way in", own.map_or_else(|| "no way chosen yet".to_owned(), |own| format!("with `{own}`"))));
            }
        }
    }
    Ok(SecretImportOrder { source: import.source(), name: secret.name.clone(), env: secret.env.clone(), pattern: secret.pattern.clone() })
}

/// An account's name a machine said, as the screen shows it: no control or
/// direction characters, spaces folded, at most
/// [`pill_proto::integrations_exec::ACCOUNT_LABEL_MOST`] characters, and
/// never one that looks like a token. The machine cleans it first; the
/// hub holds it to the same, whatever an older or odd machine says.
pub fn shown_account_label(said: &str) -> Option<String> {
    let invisible = |c: char| c.is_control() || matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}');
    let cleaned: String = said.chars().map(|c| if invisible(c) { ' ' } else { c }).collect();
    let folded = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let label: String = folded.chars().take(pill_proto::integrations_exec::ACCOUNT_LABEL_MOST).collect::<String>().trim_end().to_owned();
    let token_like = label.starts_with("eyJ") || (!label.contains(' ') && label.matches('.').count() >= 2);
    (!label.is_empty() && !token_like).then_some(label)
}

/// Refused while a profile of an integration with more than one way in
/// names none: which secrets it keeps depends on the way it signs in with.
fn chosen_way(entry: &Entry, provider: Option<&str>) -> Result<(), pill_proto::Rejected> {
    if entry.manifest.auth.providers.len() > 1 && provider.is_none() {
        return Err(pill_proto::Rejected::invalid(format!("{} signs in more than one way: pick the profile's way in (`provider`) first", entry.name())));
    }
    Ok(())
}

/// What a host's check of a profile found, kept on its row
/// (`hub.integration_profile_checked`): signed in or not, why, and when it
/// was last tested, as the health check reads a check
/// ([`health::classify`]): a program not found is `missing_binary`, a
/// machine's permission denied `permission_revoked` (one macOS has not
/// asked for, by how the profile stood: [`health::settled`]), a passing
/// outage (a 5xx, a timeout, a lock held) transient, anything else signed
/// out. A machine that refused the check says nothing of the sign-in, and
/// nothing is kept of a profile moved since `target` was read. Best effort:
/// the check's answer stands whatever this does.
async fn checked(way: &WayIn, target: &Target, probed: &IntegrationResult) {
    let Some(row) = &target.row else { return };
    let found = health::settled(&way.record, row, health::classify(&target.entry, row.provider.as_deref(), probed, false)).await;
    checked_as(way, target, found, None).await;
}

/// [`checked`] of what is known already, with whose sign-in it is where the
/// profile's was just replaced ([`local_signin`]): one write for both.
async fn checked_as(way: &WayIn, target: &Target, found: health::Found, account_label: Option<String>) {
    let (Some(row), Some(at)) = (&target.row, &target.at) else { return };
    let Some(checked) = found.command_at(&row.id, at.clone()) else { return };
    let command = Command::HubIntegrationProfileChecked(pill_proto::IntegrationProfileChecked { account_label, ..checked });
    // A fresh ULID, never the clock alone: two checks in one millisecond
    // are two state changes, never one taken for a replay of the other.
    let id = way.command_id("integration-checked", row.id.as_str());
    if let Err(err) = way.record.hub(id, command).await {
        eprintln!("pill-hub: profile {}'s check could not be kept: {err}", row.id);
    }
}

/// A profile its owner signed out (`integration.owner_step` `logout`), kept
/// so on its row (`hub.integration_profile_checked`: expired, "Signed
/// out"). Best effort: the step's answer stands whatever this does.
async fn signed_out(way: &WayIn, row: Option<&IntegrationProfileRow>) {
    let Some(row) = row else { return };
    let command = Command::HubIntegrationProfileChecked(pill_proto::IntegrationProfileChecked::quiet(row.id.clone(), pill_proto::ProfileAuthState::Expired, Some("Signed out".into())));
    let id = way.command_id("integration-signed-out", row.id.as_str());
    if let Err(err) = way.record.hub(id, command).await {
        eprintln!("pill-hub: profile {}'s sign-out could not be kept: {err}", row.id);
    }
}

/// What of the record a removed profile or connection leaves on its
/// machines: each profile's integration, slug and machine
/// (`integration.profile_remove`, `integration.disconnect`), read before the
/// command is applied.
pub fn wipe_targets(store: &SqliteStore, command: &Command) -> Result<Vec<(String, String, NodeId)>, pill_record::StoreError> {
    let profiles: Vec<IntegrationProfileRow> = match command {
        Command::IntegrationProfileRemove(remove) => store.find::<IntegrationProfileRow>(remove.profile.as_str())?.into_iter().collect(),
        Command::IntegrationDisconnect(disconnect) => match store.find::<IntegrationConnectionRow>(disconnect.connection.as_str())? {
            Some(connection) => store.all::<IntegrationProfileRow>()?.into_iter().filter(|p| p.integration_id == connection.integration_id).collect(),
            None => Vec::new(),
        },
        _ => return Ok(Vec::new()),
    };
    let mut targets = Vec::new();
    for profile in profiles {
        targets.extend(wipe_target(store, &profile)?);
    }
    Ok(targets)
}

/// The one machine `profile` may have left its secrets and folder on: its
/// own, or its connection's. None: it names no machine.
pub fn wipe_target(store: &SqliteStore, profile: &IntegrationProfileRow) -> Result<Option<(String, String, NodeId)>, pill_record::StoreError> {
    let connection = store.all::<IntegrationConnectionRow>()?.into_iter().find(|c| c.integration_id == profile.integration_id);
    Ok(pair_node(connection.as_ref(), Some(profile)).map(|node| (profile.integration_id.clone(), profile.slug.clone(), node)))
}

/// Wipes removed profiles off their machines ([`wipe_profiles`]) in a task
/// of its own: the command that removed them is answered at once, and a
/// machine slow or away never holds up the device's other commands. Also a
/// profile that now signs in to a hosted MCP server, which leaves nothing
/// on a machine: what a CLI before it kept there goes.
pub fn spawn_wipe_profiles(way: &WayIn, targets: Vec<(String, String, NodeId)>) {
    let Some(files) = way.files().cloned() else { return };
    if targets.is_empty() {
        return;
    }
    tokio::spawn(wipe_profiles(files, targets));
}

/// Wipes removed profiles off their machines ([`IntegrationOp::ProfileWipe`]):
/// their kept secrets and folders, so a profile of the same slug added later
/// starts clean. Best effort, after the record command is kept: a machine
/// away or from before is logged, never a refusal of what was done.
pub async fn wipe_profiles(files: std::sync::Arc<crate::files::Files>, targets: Vec<(String, String, NodeId)>) {
    let files = &files;
    let wipes = targets.into_iter().map(|(integration_id, profile, node)| async move {
        let op = IntegrationOp::ProfileWipe { integration_id: integration_id.clone(), profile: profile.clone() };
        match files.integration(&node, op, Duration::from_millis(PAIR_STEP_MS)).await {
            Ok(IntegrationResult::ProfileWiped { .. }) => {}
            Ok(other) => eprintln!("pill-hub: profile {integration_id}/{profile} was not wiped from its machine: {}", kind(&other)),
            Err(why) => eprintln!("pill-hub: profile {integration_id}/{profile} was not wiped from its machine: {why}"),
        }
    });
    futures_util::future::join_all(wipes).await;
}

/// A profile's provider and non-secret values, as they would be kept by an
/// `integration.profile_add` or `integration.profile_update`, checked
/// against its integration's manifest when the hub knows it (its way in
/// one of the manifest's, every value a field it declares, one line, a
/// select's option, a port, a public `https://` address, its pattern, each
/// required one given); for one the hub does not know (a custom
/// integration), every value one line of plain text alone. A profile that
/// names no way in and gives no value (one kept from before them) is left
/// as it is.
pub fn check_profile_values(catalog: &Catalog, integration: &str, provider: Option<&str>, fields: &BTreeMap<String, String>) -> Result<(), String> {
    pill_proto::profile_field_check(fields)?;
    let Some(entry) = catalog.get(integration) else { return Ok(()) };
    check_profile_values_of(entry, provider, fields)
}

/// Whether a new profile of `integration`, signing in with `provider`,
/// starts [`pill_proto::ProfileAuthState::Unchecked`]: its way in signs in
/// to anything (any flow but `none`; with no way named where there are
/// several, any of them does). An integration the catalog does not know
/// starts as the record says (`ok`).
///
/// A hosted (`remote_mcp`) server called with nothing to sign in to
/// (CoinGecko, Kiwi) starts unchecked too: never "Connected" before its
/// handshake (`initialize`, then `tools/list`) answers, which the member's
/// own `integration.profile_test` runs on the hub.
pub fn starts_unchecked(catalog: &Catalog, integration: &str, provider: Option<&str>) -> bool {
    let Some(entry) = catalog.get(integration) else { return false };
    if entry.manifest.runtime.mode == RuntimeMode::RemoteMcp {
        return true;
    }
    match entry.manifest.way(provider) {
        Ok(way) => way.flow != pill_plugin::integration::AuthFlow::None,
        Err(_) => entry.manifest.auth.ways().iter().any(|way| way.flow != pill_plugin::integration::AuthFlow::None),
    }
}

/// Whether a profile of `integration` that moved is made not checked yet
/// (`reset_unchecked`): its way in, as it is once moved, starts unchecked
/// ([`starts_unchecked`]), and what moved is where its sign-in is: its way
/// in (`way_moves`), or its machine, save for a hosted (`remote_mcp`)
/// server's, which the hub calls whichever machine is named. An
/// integration the catalog does not know is as it was.
pub fn moved_unchecked(catalog: &Catalog, integration: &str, provider: Option<&str>, way_moves: bool) -> bool {
    let Some(entry) = catalog.get(integration) else { return false };
    starts_unchecked(catalog, integration, provider) && (way_moves || entry.manifest.runtime.mode != RuntimeMode::RemoteMcp)
}

/// [`check_profile_values`] against `entry`'s manifest.
pub fn check_profile_values_of(entry: &Entry, provider: Option<&str>, fields: &BTreeMap<String, String>) -> Result<(), String> {
    pill_proto::profile_field_check(fields)?;
    // The member's own hosted server: its address is given here, or the
    // profile has nothing to call.
    if provider.is_none() && fields.is_empty() && !entry.manifest.custom_host() {
        return Ok(());
    }
    if entry.manifest.auth.ways().is_empty() {
        return Err(format!("{} takes no way in or values", entry.name()));
    }
    entry.manifest.check_profile_fields(provider, fields).map_err(|why| format!("{}'s profile: {why}", entry.name()))?;
    // A hosted server's address, filled in as the hub will call it, is
    // refused now rather than on a thread's first call: a private,
    // loopback, link-local, metadata or single-label host, or a path that
    // is not plain ([`pill_plugin::integration::check_custom_remote_mcp_url`]).
    if entry.manifest.runtime.mode == RuntimeMode::RemoteMcp {
        entry.manifest.remote_mcp_endpoints(provider, fields).map_err(|why| format!("{}'s profile: {why}", entry.name()))?;
    }
    Ok(())
}

// ------------------------------------------- routines' triggers and polls

/// What a routine is told when its place is not given the integration's
/// profile it names: the same words whether the profile is not there, is
/// another integration's, or is not given.
pub const ROUTINE_NOT_GIVEN: &str = "this routine's place is not given that integration's profile: the owner gives it in Settings, Integrations";

/// The place a routine's work is in, as an integration's access names it:
/// its project, or Personal & Home.
pub fn routine_place(scope: &pill_proto::Scope) -> pill_proto::IntegrationPlace {
    match scope {
        pill_proto::Scope::Project { project } => pill_proto::IntegrationPlace::Project { project: project.clone() },
        pill_proto::Scope::Workspace => pill_proto::IntegrationPlace::Home,
    }
}

/// A routine's use of one integration's profile, as the record gives it
/// to the routine's place now.
#[derive(Clone, Debug)]
pub struct RoutineUse {
    /// None for an integration with no profiles.
    pub profile: Option<IntegrationProfileRow>,
    pub access: EffectiveIntegrationAccess,
    /// Whether the owner opted the connection in for other machines.
    pub owner_proxy: Option<bool>,
}

/// What a routine's place (`scope`) may do with an integration's profile,
/// named by its id or slug (`default` for one with no profiles), read
/// from a store: none when it is not given, not there, or another
/// integration's. As a place's own question: no thread, no Allow once.
/// `at`: the runtime the use is made from (a gate's node), held to the
/// place's runtime scope as a thread there would be
/// (`IntegrationWork::place_at`); none for a trigger, which runs on its
/// host's own manifest words.
pub fn routine_use(store: &SqliteStore, scope: &pill_proto::Scope, integration: &str, profile_named: &str, at: Option<&EffectiveRuntime>, now: pill_proto::Millis) -> Result<Option<RoutineUse>, pill_record::StoreError> {
    let profiles: Vec<IntegrationProfileRow> = store.all::<IntegrationProfileRow>()?.into_iter().filter(|p| p.integration_id == integration).collect();
    let profile = profiles.iter().find(|p| p.id.as_str() == profile_named || p.slug == profile_named).cloned();
    if profile.is_none() && !(profiles.is_empty() && profile_named == DEFAULT_PROFILE) {
        return Ok(None);
    }
    let place = routine_place(scope);
    let Some(access) = pill_record::resolve_integration_access_for_place(store, &place, integration, profile.as_ref().map(|p| &p.id), now)? else {
        return Ok(None);
    };
    // The place's policy is the only grant a routine has (no Allow once):
    // where its use is made from is held to that policy's runtime scope,
    // as `IntegrationWork::place_at` holds it.
    if let Some(at) = at {
        let scope = store.all::<pill_proto::IntegrationAccessPolicy>()?.into_iter().find(|p| p.place == place && p.integration_id == integration).map(|p| p.runtime);
        let holds = scope.is_none_or(|runtime| pill_proto::AccessPolicy { audience: pill_proto::AudienceScope::All, runtime }.runtime_allows(Some(at)));
        if !holds {
            return Ok(None);
        }
    }
    let owner_proxy = store.all::<IntegrationConnectionRow>()?.into_iter().find(|c| c.integration_id == integration).and_then(|c| c.proxy_allowed);
    Ok(Some(RoutineUse { profile, access, owner_proxy }))
}

/// The run an integration's trigger makes for a routine, held to every
/// check an agent's call is (the manifest's blocked subcommands and flags,
/// the place's level, the profile's bound arguments), on the node that
/// keeps the profile: or why it may not run. Never on a remote MCP server,
/// never a webhook, never a filter script where the manifest says
/// `filter_script_supported: false` (`filtered`: the routine has a gate).
/// Held in the host's own sandbox, as a call from elsewhere is, unless its
/// manifest declares files of the host's it reads (`permissions.files`:
/// iMessage's `~/Library/Messages`): such a trigger runs on its host as a
/// thread there would, its own manifest's words alone, every other check
/// (blocked subcommands and flags, the cursor's, secrets in its
/// environment alone, scrubbing) kept.
pub fn plan_trigger(entry: &Entry, trigger: &pill_proto::IntegrationTriggerWatch, used: &RoutineUse, filtered: bool, cursor_epoch: &str) -> Result<(NodeId, pill_proto::wire::IntegrationTriggerRun), String> {
    if let Some(why) = trigger.lost_scope() {
        return Err(why);
    }
    let spec = entry.manifest.routine_trigger(&trigger.trigger_id, trigger.poll_interval_secs, filtered)?;
    // As the routine narrows it, its parameters filled: every check below
    // reads the words that run.
    let args = entry.manifest.trigger_args(spec, &trigger.params, trigger.match_filter.as_ref())?;
    plan_trigger_run(entry, spec, args, trigger, used, cursor_epoch, None)
}

/// The machine a hosted (`remote_mcp`) server's triggers run at: this hub,
/// which holds that sign-in and calls the server itself. An id no machine is
/// ever paired under, so nothing kept for one is ever read as a node's.
pub const HUB_TRIGGER_HOST: &str = "nod_00000000000000000000000HVB";

/// [`HUB_TRIGGER_HOST`], as a node's id.
pub fn hub_trigger_host() -> NodeId {
    NodeId::parse(HUB_TRIGGER_HOST).expect("26 Crockford characters, the first a zero, are a ULID")
}

/// Whether what runs at `host` runs in this hub ([`HUB_TRIGGER_HOST`]).
pub fn runs_in_hub(host: &NodeId) -> bool {
    host.as_str() == HUB_TRIGGER_HOST
}

/// Why a trigger that calls an MCP server's tool does not run on a hub that
/// does not offer them.
pub const MCP_TRIGGERS_NOT_OFFERED: &str = "`integration_mcp_triggers` is not enabled on this hub: it runs no trigger that polls an MCP server's tool";

/// Whether `trigger` is one of `entry`'s that polls an MCP server's tool.
pub fn polls_a_tool(entry: &Entry, trigger: &str) -> bool {
    entry.manifest.triggers.iter().any(|t| t.id == trigger && t.kind == pill_plugin::integration::TriggerKind::McpPoll)
}

/// How a trigger's call of a hosted server goes for a profile: its server,
/// its sign-in and its level.
pub(crate) fn polled_server(entry: &Entry, profile: Option<&IntegrationProfileRow>, call: &pill_proto::integrations_exec::McpPollRun) -> Result<crate::mcp_proxy::RemotePlan, String> {
    let provider = profile.and_then(|p| p.provider.as_deref());
    let endpoints = entry.remote_mcp_endpoints(provider, &entry.kept_fields(profile))?;
    let server = call.server_id.as_deref().unwrap_or("default");
    let endpoint = crate::view_contracts::adapter::remote_endpoint(&endpoints, server).cloned().ok_or_else(|| format!("{} has no server `{server}`", entry.name()))?;
    let auth = remote_mcp_auth(entry, provider)?;
    let token_key = crate::remote_mcp::token_key(&entry.id, profile.map(|p| p.id.as_str()));
    Ok(crate::mcp_proxy::RemotePlan { integration: entry.id.clone(), server_name: endpoint.name, url: endpoint.url, headers: endpoint.headers, token_key, tier: call.tier, auth, tool_most: usize::MAX })
}

/// The run an `mcp_poll` trigger the manifest let through (`spec`) makes: one
/// read-only tool of the integration's server, at the level its place is
/// given, never more than its profile's own. A `stdio_mcp` server's runs on
/// the machine that keeps the profile, as a session of it is hosted there for
/// a thread at that level ([`plan_mcp_run_for_tier`]: the same program,
/// profile and sandbox, no word of anyone's); a hosted one's in this hub ([`HUB_TRIGGER_HOST`]).
fn plan_tool_run(entry: &Entry, spec: &pill_plugin::integration::TriggerSpec, trigger: &pill_proto::IntegrationTriggerWatch, used: &RoutineUse, cursor_epoch: &str) -> Result<(NodeId, pill_proto::wire::IntegrationTriggerRun), String> {
    let own = used.profile.as_ref().map_or(CapabilityTier::Admin, |p| p.capability_tier);
    let tier = effective_tier(entry, used.access.capability_tier.min(own)).ok_or_else(|| format!("{} offers no level as low as this place's", entry.name()))?;
    let mut call = entry.manifest.trigger_tool(spec, &trigger.params, trigger.match_filter.as_ref(), tier)?.ok_or_else(|| format!("`{}` calls no tool", spec.id))?;
    let (host, run) = match entry.manifest.runtime.mode {
        RuntimeMode::RemoteMcp => {
            polled_server(entry, used.profile.as_ref(), &call)?;
            call.profile = used.profile.as_ref().map(|p| p.id.clone());
            let profile = used.profile.as_ref().map_or_else(|| DEFAULT_PROFILE.to_owned(), |p| p.slug.clone());
            (hub_trigger_host(), IntegrationRunSpec { integration_id: entry.id.clone(), profile, ..IntegrationRunSpec::default() })
        }
        _ => {
            let host = used.access.node_id.clone().ok_or_else(|| format!("no machine keeps {}: the owner picks one in Settings, Integrations", entry.name()))?;
            // The server its level runs, where a level has one of its own: as
            // its machine is told to host it, word for word.
            (host, plan_mcp_run_for_tier(entry, used.profile.as_ref(), Some(tier))?)
        }
    };
    Ok((
        host,
        pill_proto::wire::IntegrationTriggerRun {
            run,
            integration_id: trigger.integration_id.clone(),
            profile_id: trigger.profile_id.clone(),
            trigger_id: trigger.trigger_id.clone(),
            kind: pill_proto::TriggerRunKind::McpPoll,
            poll_interval_secs: trigger.poll_every(spec.poll_interval_secs),
            cursor_field: spec.cursor_field.clone(),
            dedupe_key: spec.dedupe_key.clone(),
            cursor_epoch: cursor_epoch.to_owned(),
            items_path: spec.items_path.clone(),
            order: spec.order,
            empty_exit: None,
            params: trigger.params.clone(),
            // Whether or not one is set: its arguments name them all, and
            // those not set are left out where they are filled.
            param_specs: wire_params(spec),
            diff_fields: spec.diff_fields.clone(),
            match_filter: trigger.match_filter.clone(),
            shared: false,
            require_jid_resolve: false,
            keep_fields: Vec::new(),
            adopt: Vec::new(),
            mcp: Some(call),
        },
    ))
}

/// A trigger's parameters as its machine is told them: what each is held to,
/// without its description.
fn wire_params(spec: &pill_plugin::integration::TriggerSpec) -> std::collections::BTreeMap<String, pill_proto::integrations_exec::TriggerParamSpec> {
    spec.params.iter().map(|(name, spec)| (name.clone(), pill_proto::integrations_exec::TriggerParamSpec { description: String::new(), ..spec.clone() })).collect()
}

/// [`plan_trigger`] for a thread's live subscription
/// (`integration_subscribe`): one that is `subscription_only` too, since a
/// subscription ends by itself, and one whose words its manifest names among
/// its read-only commands at a read-only grant, as the thread's own call of
/// them (`integration_exec`) would run. Every other check is the same. Never
/// a routine's or a View's. `os_of`: the system of the machine it runs on, in
/// that machine's words.
pub fn plan_subscription_trigger<'a>(entry: &Entry, trigger: &pill_proto::IntegrationTriggerWatch, used: &RoutineUse, cursor_epoch: &str, os_of: impl FnOnce(&NodeId) -> Option<&'a str>) -> Result<(NodeId, pill_proto::wire::IntegrationTriggerRun), String> {
    let (spec, args) = entry.manifest.plan_subscription_trigger(&trigger.trigger_id, &trigger.params, trigger.match_filter.as_ref())?;
    let (host, run) = plan_trigger_run(entry, spec, args.clone(), trigger, used, cursor_epoch, Some(&entry.tier_rules()))?;
    // A tool's arguments are no words of a program's: each parameter's value
    // was held to name no such path as it was checked.
    if run.mcp.is_some() {
        return Ok((host, run));
    }
    // No one approved its parameters, as the owner does a routine's: they
    // name no path outside the run's own folder, as a call's words from
    // elsewhere may not, whether or not the run itself is held in one.
    proxied_path_check_for_os(&IntegrationRunSpec { argv: args, proxied: true, ..run.run.clone() }, os_of(&host))?;
    Ok((host, run))
}

/// The run a trigger the manifest let through (`spec`, its words `args`)
/// makes, held to every check a call's words are. `named`: the commands each
/// level names, where a call of these words by who asks would be let through
/// by them.
fn plan_trigger_run(entry: &Entry, spec: &pill_plugin::integration::TriggerSpec, args: Vec<String>, trigger: &pill_proto::IntegrationTriggerWatch, used: &RoutineUse, cursor_epoch: &str, named: Option<&IntegrationTierRules>) -> Result<(NodeId, pill_proto::wire::IntegrationTriggerRun), String> {
    if spec.kind == pill_plugin::integration::TriggerKind::McpPoll {
        return plan_tool_run(entry, spec, trigger, used, cursor_epoch);
    }
    let slug = used.profile.as_ref().map_or_else(|| DEFAULT_PROFILE.to_owned(), |p| p.slug.clone());
    // At the level its place is given: a level's own blocked flags hold.
    let tier = effective_tier(entry, used.access.capability_tier).unwrap_or(used.access.capability_tier);
    let mut run = plan_profile(entry, used.profile.as_ref(), plan_run_for_tier(entry, &slug, tier, &args)?)?;
    let own_tier = used.profile.as_ref().map_or(CapabilityTier::Admin, |p| p.capability_tier);
    // The manifest's own words, but for a parameter's value (which its
    // manifest holds to a flag's value or a pattern, so it names no
    // subcommand), never a caller's (as its probe and sign-in
    // check are): held to the levels it offers and the read-only rule, but
    // not to a level's list (`tier_subcommands`), which names what a
    // caller may run. GitLab's read-only list leaves out `api`, which its
    // pinned read-only polls run (`#20329` Review 1 P2-1).
    let allows = |rules: &IntegrationTierRules| tier_allows_offered(rules, &entry.offered_tiers(), used.access.capability_tier, own_tier, &args);
    allows(&IntegrationTierRules::default()).or_else(|why| named.map_or(Err(why), allows))?;
    bound_args(&run, &args)?;
    run.proxied = trigger_confined(entry);
    // One that sets a parameter goes as its manifest wrote it, for the node
    // to check and fill again; one that sets none goes with those words
    // already left out, as a trigger always has.
    let mut param_specs = std::collections::BTreeMap::new();
    if !trigger.params.is_empty() {
        run.argv = spec.command_args.clone();
        param_specs = wire_params(spec);
    }
    let host = used.access.node_id.clone().ok_or_else(|| format!("no machine keeps {}: the owner picks one in Settings, Integrations", entry.name()))?;
    let kind = match spec.kind {
        pill_plugin::integration::TriggerKind::Stream => pill_proto::TriggerRunKind::Stream,
        pill_plugin::integration::TriggerKind::Poll => pill_proto::TriggerRunKind::Poll,
        pill_plugin::integration::TriggerKind::McpPoll => pill_proto::TriggerRunKind::McpPoll,
    };
    Ok((
        host,
        pill_proto::wire::IntegrationTriggerRun {
            run,
            integration_id: trigger.integration_id.clone(),
            profile_id: trigger.profile_id.clone(),
            trigger_id: trigger.trigger_id.clone(),
            kind,
            poll_interval_secs: trigger.poll_every(spec.poll_interval_secs),
            cursor_field: spec.cursor_field.clone(),
            dedupe_key: spec.dedupe_key.clone(),
            cursor_epoch: cursor_epoch.to_owned(),
            // How a poll's page is read: the manifest's words, as they are
            // (a stream takes neither; the manifest's check holds it so).
            items_path: spec.items_path.clone(),
            order: spec.order,
            empty_exit: spec.empty_exit.clone(),
            params: trigger.params.clone(),
            param_specs,
            diff_fields: spec.diff_fields.clone(),
            match_filter: trigger.match_filter.clone(),
            // One alone, until the hub finds others listen to the same
            // (`crate::routines`).
            shared: false,
            require_jid_resolve: false,
            keep_fields: Vec::new(),
            adopt: Vec::new(),
            mcp: None,
        },
    ))
}

/// Whether an integration's triggers run in their host's own sandbox: yes,
/// unless its manifest declares files of the host's it reads
/// ([`plan_trigger`]); an MCP server's as its sessions do ([`mcp_confined`]),
/// and a hosted one's, which no machine runs, in none.
pub fn trigger_confined(entry: &Entry) -> bool {
    match entry.manifest.runtime.mode {
        RuntimeMode::Cli => entry.manifest.permissions.files.is_empty(),
        RuntimeMode::StdioMcp => mcp_confined(entry),
        RuntimeMode::RemoteMcp => false,
    }
}

/// The level a gate's integration call runs at: as it says, else the
/// least that lets it run (read-only where its manifest names read-only
/// commands that hold it, and passes no flag blocked at read-only alone,
/// by its exact name or, where the manifest normalizes them, by another
/// spelling, as [`plan_program`] reads it), held by the caller to its
/// place's grant.
pub fn routine_poll_tier(entry: &Entry, own: CapabilityTier, granted: CapabilityTier, said: Option<CapabilityTier>, args: &[String]) -> CapabilityTier {
    if let Some(tier) = said {
        return tier;
    }
    let (rules, offered) = (entry.tier_rules(), entry.offered_tiers());
    let (fixed, after) = pinned_split(entry.manifest.runtime.command().trim(), &[], &entry.manifest.runtime.args);
    [CapabilityTier::ReadOnly, CapabilityTier::Standard, CapabilityTier::Admin]
        .into_iter()
        .filter(|tier| *tier <= granted)
        .find(|tier| {
            let blocked = entry.blocked_flags_for(Some(*tier));
            tier_allows_offered(&rules, &offered, *tier, own, args).is_ok()
                && blocked_flag(&blocked, &fixed, after, args).is_none()
                && (!entry.manifest.runtime.normalize_blocked_flags() || normalized_blocked_flag(&blocked, &fixed, after, args).is_none())
        })
        .unwrap_or(granted)
}

/// The run a gate's integration call makes (`integration_poll`), and the
/// node that keeps its profile: held to every check an agent's call is,
/// at the level it asks (never above its place's), and run from the
/// gate's node only where the integration may be reached from another
/// machine (`proxy_allowed`), contained there as any such call is.
pub fn plan_routine_poll(entry: &Entry, poll: &pill_proto::IntegrationPollSpec, used: &RoutineUse, gate_node: &NodeId) -> Result<(NodeId, IntegrationRunSpec), String> {
    let slug = used.profile.as_ref().map_or_else(|| DEFAULT_PROFILE.to_owned(), |p| p.slug.clone());
    let offered = entry.offered_tiers();
    let own_tier = used.profile.as_ref().map_or(CapabilityTier::Admin, |p| p.capability_tier);
    let proxy_allowed = used.owner_proxy.unwrap_or_else(|| entry.proxy_allowed());
    let host = hosting_node(entry, proxy_allowed, &used.access, Some(&EffectiveRuntime::Node { node: gate_node.clone() }))?;
    // A gate on another machine than the host calls from elsewhere: held
    // down as an agent's call from there is (`runtime.proxy_max_tier`).
    let proxied = &host != gate_node;
    let granted = proxy_granted(entry, used.access.capability_tier, proxied);
    let wanted = routine_poll_tier(entry, own_tier, granted, poll.tier, &poll.args);
    // At the level it asks: a level's own blocked flags hold.
    let tier = effective_tier(entry, wanted).unwrap_or(wanted);
    let mut run = plan_profile(entry, used.profile.as_ref(), plan_run_for_tier(entry, &slug, tier, &poll.args)?)?;
    if wanted > granted {
        let place = if granted < used.access.capability_tier { "a gate on another machine than the one that keeps it may run" } else { "this routine's place is given" };
        return Err(format!("it asks the {} level, and {place} {}", wanted.as_str().replace('_', "-"), granted.as_str().replace('_', "-")));
    }
    tier_allows_offered(&entry.tier_rules(), &offered, wanted, own_tier, &poll.args).map_err(|why| proxy_clamp_said(entry, used.access.capability_tier, granted, why))?;
    bound_args(&run, &poll.args)?;
    run.proxied = proxied;
    // A gate on another machine is a caller elsewhere: held to its own
    // folder before the hub sends the call, as an agent's is.
    proxied_path_check(&run)?;
    Ok((host, run))
}

/// A routine's integration trigger and gate call, held to the catalog's
/// manifests before the record reads them: the integration is known, its
/// trigger is one of its own, a filter script only where it takes one, and
/// what each runs
/// passes the manifest's blocked subcommands and flags. Who may use the
/// profile is the record's to say ([`ROUTINE_NOT_GIVEN`]), with nothing of
/// the catalog said first.
pub fn check_routine_in(catalog: &Catalog, when: &pill_proto::RoutineWhen, gate: Option<&pill_proto::RoutineGate>) -> Result<(), String> {
    if let Some(trigger) = when.integration_trigger() {
        trigger.validate()?;
        let entry = catalog.get(&trigger.integration_id).ok_or_else(|| format!("no integration `{}` in the catalog", trigger.integration_id))?;
        let spec = entry.manifest.routine_trigger(&trigger.trigger_id, trigger.poll_interval_secs, gate.is_some())?;
        let args = entry.manifest.trigger_args(spec, &trigger.params, trigger.match_filter.as_ref())?;
        // One that calls an MCP server's tool runs no words.
        if entry.manifest.trigger_tool(spec, &trigger.params, trigger.match_filter.as_ref(), CapabilityTier::ReadOnly)?.is_some() {
            return check_gate_poll_in(catalog, gate);
        }
        // Its place's level is the record's to say: held here to what holds
        // at every level, and to its level's own flags once it is planned.
        plan_run_for_tier(entry, DEFAULT_PROFILE, CapabilityTier::Admin, &args)?;
    }
    check_gate_poll_in(catalog, gate)
}

fn check_gate_poll_in(catalog: &Catalog, gate: Option<&pill_proto::RoutineGate>) -> Result<(), String> {
    if let Some(poll) = gate.and_then(|gate| gate.integration_poll.as_ref()) {
        poll.validate()?;
        let entry = catalog.get(&poll.integration_id).ok_or_else(|| format!("no integration `{}` in the catalog", poll.integration_id))?;
        plan_run_for_tier(entry, DEFAULT_PROFILE, poll.tier.unwrap_or(CapabilityTier::Admin), &poll.args)?;
        if let Some(tier) = poll.tier {
            tier_ok_in(catalog, &poll.integration_id, tier).map_err(|refused| refused.to_string())?;
        }
    }
    Ok(())
}

/// A routine's making, proposal or change, held to the catalog
/// ([`check_routine_in`]) as it would be after the change, whoever sends
/// it.
pub async fn check_routine_command(way: &WayIn, command: &Command) -> Result<(), Rejected> {
    // Each routine a bundle proposes is held to the catalog as
    // `routine.propose` is: a bundle never carries one past it.
    if let Command::SettingsPropose(bundle) = command {
        for each in &bundle.changes {
            if let pill_proto::command::ProposedChange::RoutinePropose(create) = &each.change {
                if create.when.integration_trigger().is_some() || create.gate.as_ref().is_some_and(|gate| gate.integration_poll.is_some()) {
                    tool_trigger_offered(way, catalog(), &create.when)?;
                    check_routine_in(catalog(), &create.when, create.gate.as_ref()).map_err(Rejected::invalid)?;
                }
            }
        }
        return Ok(());
    }
    let (when, gate) = match command {
        Command::RoutineCreate(create) | Command::RoutinePropose(create) => (create.when.clone(), create.gate.clone()),
        Command::RoutineUpdate(update) if update.when.is_some() || update.gate.is_some() => {
            let id = update.routine.clone();
            let row = way.record.read_fast(move |store| store.find::<pill_proto::Routine>(id.as_str())).await.map_err(|err| Rejected::Failed { error: err.to_string() })?;
            // One not there is the record's to refuse.
            let Some(row) = row else { return Ok(()) };
            (update.when.clone().unwrap_or(row.when), update.gate.clone().unwrap_or(row.gate))
        }
        _ => return Ok(()),
    };
    if when.integration_trigger().is_none() && gate.as_ref().is_none_or(|gate| gate.integration_poll.is_none()) {
        return Ok(());
    }
    // The built-ins and the owner's approved plugins: a routine is never set
    // off one in test.
    let known = way.custom_plugins.for_agents();
    tool_trigger_offered(way, &known, &when)?;
    check_routine_in(&known, &when, gate.as_ref()).map_err(Rejected::invalid)
}

/// Refuses a routine set off by a trigger that calls an MCP server's tool,
/// where this hub runs none ([`MCP_TRIGGERS_NOT_OFFERED`]).
fn tool_trigger_offered(way: &WayIn, catalog: &Catalog, when: &pill_proto::RoutineWhen) -> Result<(), Rejected> {
    let asked = when.integration_trigger().is_some_and(|trigger| catalog.get(&trigger.integration_id).is_some_and(|entry| polls_a_tool(entry, &trigger.trigger_id)));
    if asked && !way.offers_feature(pill_proto::wire::INTEGRATION_MCP_TRIGGERS_FEATURE) {
        return Err(Rejected::invalid(MCP_TRIGGERS_NOT_OFFERED));
    }
    Ok(())
}


// --------------------------------- Wave 1 parity: the owner's setup, by agents

/// Why a thread is refused the owner's integration setup: the same words
/// whatever the reason.
pub const SETUP_REFUSED: &str = "an integration's setup is done only by a thread that writes, outside any sealed compartment and never a contact's conversation: ask the owner";

/// Why a thread in an Isolated VM is refused the owner's integration setup:
/// each step acts on a machine outside its VM, or on what the hub keeps for
/// one. The same words whatever it names.
pub const SETUP_VM_REFUSED: &str = "an integration's setup is refused to a thread in an isolated VM: it acts on a machine outside it. Tell the owner, who does it from Settings";

/// The owner a thread runs the owner's integration setup for, as an actor
/// ([`setup_command`] and the rest hold each step to him): only for a
/// thread that writes, outside any sealed compartment and never a
/// contact's conversation (`tools::kept_from_skills`, fails closed), and
/// never in an Isolated VM (`file_write::runs_in_vm`, [`SETUP_VM_REFUSED`]),
/// in a workspace with an owner (the one with the lowest id).
pub async fn setup_thread_owner(way: &WayIn, thread: &ThreadId) -> Result<Actor, String> {
    let id = thread.clone();
    way.record
        .read(move |store| {
            let Some(row) = store.find::<Thread>(id.as_str())? else { return Ok(Err(SETUP_REFUSED.to_owned())) };
            if crate::file_write::runs_in_vm(store, &row)? {
                return Ok(Err(SETUP_VM_REFUSED.to_owned()));
            }
            if crate::tools::kept_from_skills(store, &row)? {
                return Ok(Err(SETUP_REFUSED.to_owned()));
            }
            let owner = store.all::<Member>()?.into_iter().filter(|m| m.role == MemberRole::Owner && !m.revoked).map(|m| m.id).min_by(|a, b| a.as_str().cmp(b.as_str()));
            Ok(owner.map(|member| Actor::Member { member }).ok_or_else(|| "this workspace has no owner to set an integration up for".to_owned()))
        })
        .await
        .map_err(|err| err.to_string())?
}

/// Settings' catalog for a thread (`integration_catalog` with `setup`, or
/// the `integration.catalog` read): what it holds for anyone but the owner
/// ([`client_catalog`]: the built-ins, the approved plugins with no file
/// path, each machine's capabilities), never a secret. Never a contact's
/// conversation.
///
/// A member's screen reads all of it at once; a thread is given what it asks
/// for, held to [`AGENT_READ_BYTE_CAP`] ([`fit_rows`]). With no `query`, the
/// index alone (`setup_omitted`), what is connected first. With one, the
/// integrations it matches: in full while they fit (one always whole, the one
/// it names first), the rest a line each marked `setup_omitted`. `total` is
/// all that matched, `truncated` said where some are not listed at all, and
/// `note` how to read on. None matching is an empty answer, never an error.
pub async fn catalog_for_thread(way: &WayIn, thread: &ThreadId, args: &Value) -> Result<Value, String> {
    let id = thread.clone();
    let contact = way.record.read(move |store| Ok(store.find::<Thread>(id.as_str())?.is_none_or(|row| row.contact_conversation()))).await.map_err(|err| err.to_string())?;
    if contact {
        return Err("the integrations catalog is not read from a contact's conversation".into());
    }
    let actor = Actor::Thread { thread: thread.clone() };
    // What each machine can do, alone: small, and asked for by name.
    if args.get("only").and_then(Value::as_str) == Some(CATALOG_ONLY_CAPABILITIES) {
        return client_catalog(way, &actor, args).await;
    }
    let query = text_arg(args, "query").map(str::to_lowercase);
    let known = way.custom_plugins.for_agents();
    let asked = |entry: &Entry, own: bool| query.as_deref().is_none_or(|q| asked_for(&known, entry, q) || (own && plugin_says(entry, q)));
    let mut plugins: BTreeMap<String, Value> = way.custom_plugins.rows(false).into_iter().filter_map(|row| Some((row["id"].as_str()?.to_owned(), row))).filter(|(id, _)| catalog().get(id).is_none()).collect();
    let own: BTreeSet<String> = plugins.keys().cloned().collect();
    let dev_clis = way.offers_feature(DEV_CLIS_SIGN_IN);
    let mut found: Vec<Entry> = catalog().iter().filter(|e| !is_withheld_built_in(&e.id, dev_clis)).filter(|e| asked(e, false)).cloned().collect();
    found.extend(plugins.keys().filter_map(|id| known.get(id)).filter(|e| asked(e, true)).cloned());
    let total = found.len();
    let machines = machines_for(node_capabilities(way, &actor).await?, query.is_some().then_some(found.as_slice()));

    let mut listed = described_for(way, thread, found, false).await?;
    listed.sort_by_key(|one| (!query.as_deref().is_some_and(|q| is_named(one, q)), catalog_rank(one), one["connected"] != true));
    let named = query.as_deref().is_some_and(|q| listed.first().is_some_and(|one| is_named(one, q)));
    // A thread draws nothing: it starts Telegram's sign-in with its own
    // tools (`integration_owner_step_start`), and learns its way's id here.
    let in_app_login = way.offers_feature(IN_APP_LOGIN);
    let rows: Vec<FitRow> = listed
        .iter()
        .filter_map(|one| {
            let id = one["id"].as_str()?;
            let mut brief = index_row(one, &["id", "name", "connected", "state"]);
            if query.is_none() {
                return Some(FitRow { brief, full: None });
            }
            brief["setup_omitted"] = json!(true);
            let full = match plugins.remove(id) {
                Some(row) => row,
                None => known.get(id).map(|entry| if in_app_login { catalog_entry(entry) } else { catalog_entry(&before_in_app_login(entry)) })?,
            };
            Some(FitRow { brief, full: Some(full) })
        })
        .collect();
    Ok(fit_rows(rows, named, |shown| {
        let (plugins, entries): (Vec<&Value>, Vec<&Value>) = shown.iter().partition(|one| one["id"].as_str().is_some_and(|id| own.contains(id)));
        let mut said = json!({ "entries": entries, "plugins": plugins, "node_capabilities": machines.said, "total": total });
        let mut notes: Vec<String> = Vec::new();
        if shown.len() < total {
            said["truncated"] = json!(true);
            notes.push(format!("{} more not listed.", total - shown.len()));
        }
        if query.is_none() {
            said["setup_omitted"] = json!(true);
            notes.push("The index alone: pass `query` (an id or a few words) for an integration's full setup manifest.".into());
        } else if total == 0 {
            notes.push("No integration matches: try fewer or other words, or leave `query` out for the index.".into());
        } else if shown.len() < total || shown.iter().any(|one| one["setup_omitted"] == true) {
            notes.push("One marked `setup_omitted` is its index line: pass its id as `query` for its setup, or narrower words.".into());
        }
        notes.extend(machines.note.clone());
        if !notes.is_empty() {
            said["note"] = json!(notes.join(" "));
        }
        said
    }))
}

/// Whether one of the owner's plugins says `query` (lowercase) anywhere in
/// its id, name, summary, description, tags or aliases: found by a part of a
/// word too, as its owner may call it.
fn plugin_says(entry: &Entry, query: &str) -> bool {
    let manifest = &entry.manifest;
    let raw = entry.raw.read();
    let lists = ["tags", "aliases"].iter().filter_map(|key| raw.get(*key).and_then(Value::as_array)).flatten().filter_map(Value::as_str);
    let texts = ["description", "about"].iter().filter_map(|key| raw.get(*key).and_then(Value::as_str));
    let mut said = [entry.id.as_str(), manifest.name.as_str(), entry.name(), entry.summary()].into_iter().chain(lists).chain(texts);
    said.any(|text| text.to_lowercase().contains(query))
}

/// What a thread's catalog answer says of the machines it is told of
/// ([`machines_for`]).
struct Machines {
    said: serde_json::Map<String, Value>,
    note: Option<String>,
}

/// The most of a thread's catalog answer its `node_capabilities` take, so
/// the integrations asked for are what fills it.
const MACHINES_BYTES_MOST: usize = 1_024;

/// `capabilities` ([`node_capabilities`]) as a thread's catalog answer says
/// them: only of machines whose system runs one of `found` (None: no query,
/// so every machine, each its system and whether it is connected alone),
/// within [`MACHINES_BYTES_MOST`]: in full, else shortened the same way, else
/// those connected first with how many were left out. `only:
/// "node_capabilities"` gives every one in full.
fn machines_for(capabilities: serde_json::Map<String, Value>, found: Option<&[Entry]>) -> Machines {
    let runs_one = |machine: &Value| {
        found.is_none_or(|found| found.iter().any(|entry| entry.manifest.runtime.mode != RuntimeMode::RemoteMcp && machine["os"].as_str().is_none_or(|os| os_refusal(entry, os).is_none())))
    };
    let kept: serde_json::Map<String, Value> = capabilities.into_iter().filter(|(_, machine)| runs_one(machine)).collect();
    let fits = |said: &serde_json::Map<String, Value>| json_bytes(&json!(said)) <= MACHINES_BYTES_MOST;
    if kept.is_empty() || (found.is_some() && fits(&kept)) {
        return Machines { said: kept, note: None };
    }
    let mut brief: Vec<(String, Value)> = kept.into_iter().map(|(id, machine)| (id, index_row(&machine, &["os", "online"]))).collect();
    brief.sort_by_key(|(_, machine)| machine["online"] != true);
    let total = brief.len();
    let mut said = serde_json::Map::new();
    for (id, machine) in brief {
        said.insert(id.clone(), machine);
        if !fits(&said) {
            said.remove(&id);
            break;
        }
    }
    let left = match total - said.len() {
        0 => String::new(),
        1 => "1 machine left out: ".to_owned(),
        left => format!("{left} machines left out: "),
    };
    Machines { said, note: Some(format!("{left}`only: \"node_capabilities\"` gives what each machine can do in full.")) }
}

/// The owner's read `integration.profile_secrets_status` for a thread:
/// which of a profile's secrets its machine keeps, never a value, run as
/// the owner for a thread [`setup_thread_owner`] lets through.
pub async fn secrets_status_for_thread(way: &WayIn, thread: &ThreadId, args: &Value) -> Result<Value, String> {
    let owner = setup_thread_owner(way, thread).await?;
    let target = target_for(way, thread, args, true).await.map_err(|why| why.to_string())?;
    node_for_thread(way, thread, &target.node).await.map_err(|why| why.to_string())?;
    client_secrets_status(way, &owner, args).await
}

/// A hosted server's API-key profile a thread's setup names
/// ([`crate::remote_mcp_key::key_target`]): its key is the hub's to keep and
/// test, so no machine is needed. One the thread does not see
/// ([`crate::reads::thread_sees_integration_profile`]) is told as one that is
/// not there, as [`target_for`] tells it. `None`: any other.
async fn hub_keyed_for(way: &WayIn, thread: &ThreadId, args: &Value) -> Result<Option<crate::remote_mcp_key::KeyTarget>, pill_proto::Rejected> {
    use pill_proto::Rejected;
    let Some(target) = crate::remote_mcp_key::key_target(way, args).await? else { return Ok(None) };
    let (row, by) = (target.row.clone(), thread.clone());
    let sees = way.record.read(move |store| crate::reads::thread_sees_integration_profile(store, &by, &row)).await.map_err(|err| Rejected::Failed { error: err.to_string() })?;
    if !sees {
        return Err(Rejected::invalid(format!("{} has no profile {:?}", target.entry.name(), opt_text(args, "profile_id")?.unwrap_or_default())));
    }
    Ok(Some(target))
}

/// Why a thread is refused signing a profile out or ending an extension's
/// pairing: the owner's own, from Settings.
pub const DESTRUCTIVE_SETUP_REFUSED: &str = "signing a profile out, or revoking or cancelling an extension's pairing, is the owner's own to do from Settings: tell the owner (`ask_raise`) instead";

/// Whether `thread` may set an integration up on `node`: a machine paired
/// and not revoked, not a cloud sandbox, every place on it one the thread
/// is told of (`files::place_seen_in`: nothing kept for a sealed
/// compartment it is outside), and connected now. None for a thread in an
/// Isolated VM, or one the record does not hold, whoever calls this. Any
/// other reads alike.
async fn node_for_thread(way: &WayIn, thread: &ThreadId, node: &NodeId) -> Result<(), Rejected> {
    if !node_visible_to_thread(way, thread, node).await? {
        return Err(Rejected::invalid(format!("{node} is no machine this thread may set an integration up on")));
    }
    if !way.files().is_some_and(|files| files.node_online(node)) {
        return Err(Rejected::invalid(format!("{node} is away: retry once it is back")));
    }
    Ok(())
}

/// Whether `node` is a machine `thread` may set an integration up on, as
/// [`node_for_thread`] says, connected now or not.
async fn node_visible_to_thread(way: &WayIn, thread: &ThreadId, node: &NodeId) -> Result<bool, Rejected> {
    let (id, of) = (node.clone(), thread.clone());
    way.record
        .read(move |store| {
            let Some(caller) = store.find::<Thread>(of.as_str())? else { return Ok(false) };
            if crate::file_write::runs_in_vm(store, &caller)? {
                return Ok(false);
            }
            let Some(row) = store.find::<pill_proto::Node>(id.as_str())? else { return Ok(false) };
            if row.revoked || row.sandbox.is_some() {
                return Ok(false);
            }
            let actor = Actor::Thread { thread: of };
            for place in store.all::<pill_proto::Place>()?.into_iter().filter(|place| place.node.as_ref() == Some(&id)) {
                if !crate::files::place_seen_in(store, &actor, &place)? {
                    return Ok(false);
                }
            }
            Ok(true)
        })
        .await
        .map_err(|err| Rejected::Failed { error: err.to_string() })
}

/// A profile's secret staged for an ask ([`crate::way_in::staged_setup_secret`])
/// whose ask has ended, whichever way: answered no, its yes done or
/// refused, withdrawn, its thread archived or gone. Dropped from the key
/// store; one whose ask still waits on the member is kept. Read failing,
/// nothing is dropped.
pub async fn drop_ended_staged_secrets(way: &WayIn) {
    drop_ended_staged_secrets_in(&way.record, &way.keys).await;
}

/// [`drop_ended_staged_secrets`], from the record and the key store alone:
/// run as the hub starts too, so a profile's secret staged for an ask that
/// ended while the hub was down, or as a side effect of another command,
/// is dropped.
pub async fn drop_ended_staged_secrets_in(record: &crate::record::Record, keys: &crate::keys::Keys) {
    let staged: Vec<String> = keys.secret_names().into_iter().map(|(name, _)| name).filter(|name| crate::way_in::staged_setup_secret(name)).collect();
    if staged.is_empty() {
        return;
    }
    let names = staged.clone();
    let waiting = record
        .read(move |store| {
            let mut waiting = std::collections::HashSet::new();
            for ask in store.all::<pill_proto::Ask>()? {
                if !matches!(ask.state, pill_proto::AskState::Open | pill_proto::AskState::Answered) {
                    continue;
                }
                let yes_waits = ask.parts.iter().any(|part| {
                    matches!(&part.spec, pill_proto::PartSpec::Change { of: Some(pill_proto::ChangeOf::Setting { command }), .. } if matches!(command.as_ref(), Command::IntegrationProfileSecretSet(_)))
                        && part.answer.as_ref().is_none_or(|given| given.value == pill_proto::AnswerValue::Yes && given.used.is_none())
                });
                if !yes_waits {
                    continue;
                }
                for part in &ask.parts {
                    if let pill_proto::PartSpec::Secret { name, .. } = &part.spec {
                        if names.contains(name) {
                            waiting.insert(name.clone());
                        }
                    }
                }
            }
            Ok(waiting)
        })
        .await;
    let Ok(waiting) = waiting else { return };
    for name in staged.into_iter().filter(|name| !waiting.contains(name)) {
        if let Err(error) = keys.drop_secret(&name) {
            eprintln!("pill-hub: a profile's staged secret was not dropped: {error}");
        }
    }
}

/// One of [`SETUP_TOOLS`] called by `thread`: run as the owner, its answer
/// as a command's. An extension's pairing link is never made from a
/// thread's call: that needs the owner's screen on its machine (a
/// `host_proof` is never taken from a thread).
async fn setup_tool(way: &WayIn, thread: &ThreadId, tool: &str, args: &Value) -> Result<Value, String> {
    let owner = setup_thread_owner(way, thread).await?;
    let name = tool.replacen('_', ".", 1);
    let mut args = match args {
        Value::Null => json!({}),
        other => other.clone(),
    };
    if let Some(map) = args.as_object_mut() {
        map.remove("host_proof");
        // A thread's check never raises macOS's question on the owner's
        // screen: that is his own press, from the setup sheet.
        if tool == OWNER_STEP_TOOL {
            map.insert("ask_permission".into(), json!(false));
        }
    }
    if tool == OWNER_STEP_TOOL && text_arg(&args, "step") == Some("open_privacy_pane") {
        args = node_id_or_node(&args);
    }
    // What signs a profile out or ends a pairing is the owner's own, from
    // Settings: never done unasked for a thread.
    let step = text_arg(&args, "step").unwrap_or("poll").to_owned();
    if tool == OWNER_STEP_TOOL && step == "login_complete" {
        return Err(PASTED_CODE_IS_THE_OWNERS.to_owned());
    }
    if (tool == OWNER_STEP_TOOL && step == "logout") || (tool == EXTENSION_PAIR_TOOL && matches!(step.as_str(), "revoke" | "cancel")) {
        return Err(DESTRUCTIVE_SETUP_REFUSED.to_owned());
    }
    // The machine each acts on is one this thread may set an integration
    // up on ([`node_for_thread`]); a live session's is bound when started.
    match tool {
        PLUGIN_CHECK_TOOL => {
            let node = opt_text(&args, "node").ok().flatten().or_else(|| opt_text(&args, "node_id").ok().flatten()).ok_or("name the `node` the file is on")?;
            let node = node.parse::<NodeId>().map_err(|_| format!("{INVALID_ARG}: `node` is not a machine's id"))?;
            node_for_thread(way, thread, &node).await.map_err(|why| why.to_string())?;
        }
        // A hosted server's API-key profile is tested by the hub itself: no
        // machine is asked for, or needed online.
        PROFILE_TEST_TOOL if hub_keyed_for(way, thread, &args).await.map_err(|why| why.to_string())?.is_some() => {}
        PROFILE_TEST_TOOL | OWNER_STEP_TOOL | OWNER_STEP_START_TOOL => {
            // A hosted server's profile is checked by the hub itself, as
            // the member's test checks it: no machine keeps it, so none is
            // asked for; a profile the thread does not see is none.
            if tool == PROFILE_TEST_TOOL {
                if let Some(output) = health::manual_remote_test(way, &args, Some(thread)).await.map_err(|why| why.to_string())? {
                    let applied = pill_proto::Applied { revision: way.record.revision(), events: Vec::new(), output, replayed: false };
                    return Ok(crate::tools::command_answer(&applied));
                }
            }
            let target = target_for(way, thread, &args, tool == PROFILE_TEST_TOOL).await.map_err(|why| why.to_string())?;
            node_for_thread(way, thread, &target.node).await.map_err(|why| why.to_string())?;
            let signs_in = tool == OWNER_STEP_START_TOOL || (tool == OWNER_STEP_TOOL && step == "login");
            if signs_in && signing_way(&target.entry, target.row.as_ref(), text_arg(&args, "provider")).is_some_and(|auth_way| auth_way.pastes_code()) {
                return Err(PASTED_CODE_IS_THE_OWNERS.to_owned());
            }
            // The machine weighed is the one a pane is opened on.
            if step == "open_privacy_pane" {
                args["node_id"] = json!(target.node);
            }
        }
        EXTENSION_PAIR_TOOL => {
            let named = json!({ "integration_id": text_arg(&args, "integration"), "profile_id": text_arg(&args, "profile") });
            let target = target_for(way, thread, &named, false).await.map_err(|why| why.to_string())?;
            node_for_thread(way, thread, &target.node).await.map_err(|why| why.to_string())?;
        }
        _ => {}
    }
    let applied = match tool {
        // A thread reads the checklist of the machine its setup is bound
        // to, never one it names.
        EXTENSION_PAIR_TOOL if step == "poll" => {
            let mut args = args.clone();
            if let Some(map) = args.as_object_mut() {
                map.remove("node");
                map.remove("node_id");
            }
            return client_extension_pair(way, &owner, &args).await;
        }
        EXTENSION_PAIR_TOOL => pair_command(way, &owner, &args).await,
        // Bound to this thread: it polls or calls off only what it started.
        OWNER_STEP_START_TOOL | OWNER_STEP_POLL_TOOL | OWNER_STEP_CANCEL_TOOL | OWNER_STEP_INPUT_TOOL => owner_step::command_by(way, &owner, Some(thread), &name, &args).await,
        PLUGIN_CHECK_TOOL => plugin_command(way, &owner, PLUGIN_CHECK_COMMAND, &args).await,
        OWNER_STEP_TOOL if step == "open_privacy_pane" => open_privacy_pane(way, &owner, &args).await,
        PROFILE_TEST_TOOL | OWNER_STEP_TOOL => setup_command(way, &owner, &name, &args).await,
        other => return Err(format!("`{other}` is not an integration setup tool")),
    };
    applied.map(|applied| crate::tools::command_answer(&applied)).map_err(|why| why.to_string())
}

/// What an owner's setup step a thread asked for is run as on the member's
/// yes: the unrecorded command his own screen sends, by name, with its
/// arguments; a profile's secret named, never its value
/// ([`run_setup_step`] reads the value).
fn setup_args(command: &Command) -> Option<(&'static str, Value)> {
    Some(match command {
        Command::IntegrationInstall(a) => (INSTALL_COMMAND, json!({ "integration_id": a.integration_id, "node_id": a.node_id, "profile_id": a.profile_id })),
        Command::IntegrationProfileSecretSet(a) => (SECRET_SET_COMMAND, json!({ "integration_id": a.integration_id, "profile_id": a.profile_id })),
        Command::IntegrationProfileSecretClear(a) => (SECRET_CLEAR_COMMAND, json!({ "integration_id": a.integration_id, "profile_id": a.profile_id, "keys": a.keys })),
        // Held to what the member's ask showed, where a thread asked (the
        // hash the caller checked was held to it then).
        Command::IntegrationPluginAdd(a) => {
            let pinned = a.pinned_sha256.as_ref().or(a.manifest_sha256.as_ref());
            (PLUGIN_ADD_COMMAND, json!({ "file": a.file, "node": a.node, "manifest_sha256": pinned, "canonical_file": a.canonical_file, "from": a.from, "written_by": a.written_by }))
        }
        Command::IntegrationPluginApprove(a) => (PLUGIN_APPROVE_COMMAND, json!({ "plugin": a.plugin, "manifest_sha256": a.manifest_sha256, "node": a.node, "file": a.file })),
        Command::IntegrationPluginRemove(a) => (PLUGIN_REMOVE_COMMAND, json!({ "plugin": a.plugin })),
        _ => return None,
    })
}

/// An owner's setup step a thread asked for, run as `actor` (the member
/// whose yes sends it again, or his own typed call): the same step his own
/// screen's call by name runs ([`unrecorded`]), held to him being the
/// owner there. A profile's secret is read from the key store by the name
/// the thread gave or the member's answer kept it under, never one the hub
/// keeps for itself or a sign-in, and sent to the profile's machine alone.
pub async fn run_setup_step(way: &WayIn, actor: &Actor, command: &Command) -> Result<pill_proto::Applied, Rejected> {
    let Some((name, mut args)) = setup_args(command) else {
        return Err(Rejected::invalid(format!("`{}` is not an integration setup step", command.name())));
    };
    if let Command::IntegrationProfileSecretSet(set) = command {
        let kept = set.secret_ref.trim();
        if kept.is_empty() {
            return Err(Rejected::invalid("name the secret the hub keeps (`secret_ref`)"));
        }
        if pill_proto::ask::secret_name_reserved(kept) || (way.hub_keeps_by_name(kept) && !crate::way_in::staged_setup_secret(kept)) {
            return Err(Rejected::invalid(format!("`{kept}` is a secret the hub keeps for itself: it is never sent to a profile")));
        }
        if let Some(why) = way.keys.typed_refusal(kept) {
            return Err(Rejected::invalid(why));
        }
        let value = match way.keys.try_secret(kept) {
            Ok(Some((value, _))) => value,
            Ok(None) => return Err(Rejected::invalid(format!("no secret is kept under `{kept}`"))),
            Err(why) if crate::keys::vault_lock::is_vault_locked_err(&why) => return Err(Rejected::invalid(format!("`{kept}` is locked by the Vault password: leave `secret_ref` out, and the owner is asked for the value"))),
            Err(_) => return Err(Rejected::invalid(format!("the secret kept under `{kept}` could not be read"))),
        };
        if crate::signed_in::Held::is_held(&value) {
            return Err(Rejected::invalid(format!("`{kept}` holds a sign-in: it is never sent to a profile")));
        }
        let mut secrets = serde_json::Map::new();
        secrets.insert(set.field.trim().to_owned(), Value::String(value));
        args["secrets"] = Value::Object(secrets);
    }
    match unrecorded(way, actor, name, &args).await {
        Some(done) => done,
        None => Err(Rejected::invalid(format!("`{name}` is not an integration setup step"))),
    }
}

/// A thread's call of an owner's setup step, checked before the record
/// asks the member about it, so no ask is raised that is sure to fail: only
/// from a thread [`setup_thread_owner`] lets through; an integration,
/// profile, way in and field that are there; a machine this thread may set
/// it up on ([`node_for_thread`]); an install its manifest plans; a plugin
/// file's name and what is said of it, or a plugin that is added; and a
/// `secret_ref` this thread may name ([`secret_ref_reachable`]). What a
/// thread says of a plugin (`from`, `written_by`) is stamped as its claim,
/// and a plugin added or approved carries what the hub read of it
/// ([`PluginAskPreview`](pill_proto::PluginAskPreview)), its manifest's hash
/// and where it is, so the ask says what it runs and a yes holds for that
/// alone. One already added or connected, or on a machine this thread may
/// not see, is refused.
pub async fn check_thread_setup_step(way: &WayIn, thread: &ThreadId, command: &mut Command) -> Result<(), Rejected> {
    use crate::custom_plugins::{custom_entry_as, execution_of, pin_matches, sha256_of, Leniency};
    use pill_proto::PluginAskPreview;
    setup_thread_owner(way, thread).await.map_err(Rejected::not_allowed)?;
    // What only the hub fills in is never read from the thread's call.
    if let Command::IntegrationPluginAdd(add) = command {
        (add.canonical_file, add.pinned_sha256, add.preview) = (None, None, None);
    }
    let Some((_, args)) = setup_args(command) else { return Ok(()) };
    match command {
        Command::IntegrationInstall(_) => {
            let target = target_for(way, thread, &args, false).await?;
            node_for_thread(way, thread, &target.node).await?;
            plan_install(&target.entry).map_err(Rejected::invalid)?;
        }
        // A hosted server's API key is kept by the hub alone: no machine is
        // asked for, only the profile the thread may see and its one key.
        Command::IntegrationProfileSecretClear(clear) if hub_keyed_for(way, thread, &args).await?.is_some() => {
            let Some(target) = hub_keyed_for(way, thread, &args).await? else { return Ok(()) };
            if let Some(other) = clear.keys.iter().find(|key| **key != target.key.secret) {
                return Err(Rejected::invalid(format!("{other:?} is not a secret {} signs in with", target.entry.name())));
            }
        }
        Command::IntegrationProfileSecretSet(set) if hub_keyed_for(way, thread, &args).await?.is_some() => {
            let Some(target) = hub_keyed_for(way, thread, &args).await? else { return Ok(()) };
            if set.field.trim() != target.key.secret {
                return Err(Rejected::invalid(format!("{:?} is not a secret {} signs in with", set.field.trim(), target.entry.name())));
            }
            let kept = set.secret_ref.trim().to_owned();
            if !kept.is_empty() {
                secret_ref_reachable(way, thread, &kept).await?;
            }
        }
        Command::IntegrationProfileSecretClear(clear) => {
            let target = target_for(way, thread, &args, true).await?;
            let provider = target.entry.provider_of(target.row.as_ref());
            chosen_way(&target.entry, provider)?;
            named_secrets(&target.entry, provider, clear.keys.iter().cloned())?;
            node_for_thread(way, thread, &target.node).await?;
        }
        Command::IntegrationProfileSecretSet(set) => {
            let target = target_for(way, thread, &args, true).await?;
            let provider = target.entry.provider_of(target.row.as_ref());
            chosen_way(&target.entry, provider)?;
            named_secrets(&target.entry, provider, [set.field.trim().to_owned()])?;
            node_for_thread(way, thread, &target.node).await?;
            let kept = set.secret_ref.trim().to_owned();
            if !kept.is_empty() {
                secret_ref_reachable(way, thread, &kept).await?;
            }
        }
        Command::IntegrationPluginAdd(add) => {
            pill_proto::integrations_exec::plugin_path_check(&add.file).map_err(Rejected::invalid)?;
            let pinned = plugin_pin(&args)?;
            plugin_said(&args, "from")?;
            plugin_said(&args, "written_by")?;
            node_for_thread(way, thread, &add.node).await?;
            // Read now, so the member's ask says what it runs, and pinned to
            // what was read: his yes adds that file or none
            // (`plugin_step`).
            let read = plugin_read(way, &args).await?;
            if pinned.is_some_and(|pinned| !pin_matches(&pinned, &read.manifest_json)) {
                return Err(Rejected::conflict(format!("{} changed since it was checked: check it again, then add it", read.canonical_file)));
            }
            // One sure to be refused on his yes is refused now, unasked.
            not_added_yet(way, &read.entry).await?;
            let manifest_sha256 = sha256_of(&read.manifest_json);
            add.pinned_sha256 = Some(manifest_sha256.clone());
            add.canonical_file = Some(read.canonical_file.clone());
            add.preview = Some(Box::new(PluginAskPreview {
                name: read.entry.manifest.name.clone(),
                id: read.entry.id.clone(),
                node: read.node,
                file: read.canonical_file,
                manifest_sha256,
                execution: execution_of(&read.entry.manifest),
            }));
            // What the thread says of it is its claim, said as such in the
            // member's ask and kept so.
            let claim = |said: &str| -> String { format!("agent's word: {said}").chars().take(PLUGIN_FROM_MOST).collect() };
            add.from = Some(claim(add.from.as_deref().unwrap_or("an agent's ask")));
            add.written_by = add.written_by.as_deref().map(claim);
        }
        Command::IntegrationPluginApprove(named) => match plugin_named(way, &json!({ "plugin": named.plugin }))? {
            // On a machine this thread may not see (connected now or not):
            // as one that is not added, so its ask tells it nothing.
            Ok(plugin) if !node_visible_to_thread(way, thread, &plugin.node).await? => return Err(Rejected::invalid(format!("no plugin `{}` is added", plugin.id))),
            // What the hub keeps of it, said in the member's ask and pinned:
            // whatever the thread gave is never what is asked about.
            Ok(plugin) => {
                let entry = custom_entry_as(&plugin.manifest_json, catalog(), Leniency::Kept).map_err(Rejected::invalid)?;
                named.manifest_sha256 = Some(plugin.manifest_sha256.clone());
                named.node = Some(plugin.node.clone());
                named.file = Some(plugin.file.clone());
                named.preview = Some(Box::new(PluginAskPreview {
                    name: entry.manifest.name.clone(),
                    id: plugin.id,
                    node: plugin.node,
                    file: plugin.file,
                    manifest_sha256: plugin.manifest_sha256,
                    execution: execution_of(&entry.manifest),
                }));
            }
            Err((id, why)) => return Err(Rejected::invalid(format!("{id} no longer passes its checks ({why}): remove it, then add it again"))),
        },
        Command::IntegrationPluginRemove(named) => {
            let id = named.plugin.trim().to_lowercase();
            let kept = way.custom_plugins.kept_as(&id).is_some();
            if !kept && !connection_for(way, &id).await?.is_some_and(|connection| orphaned(way, &connection)) {
                return Err(Rejected::invalid(format!("no plugin `{id}` is added")));
            }
        }
        _ => {}
    }
    Ok(())
}

/// Whether `thread` may name the secret kept under `name` for a profile,
/// as a job of its would ([`crate::routines::secret_env`] over
/// [`crate::reads::secret_uses_of_thread`]): kept, within its reach, and
/// not one the hub keeps for itself (a staged one among them). Checked when
/// the thread asks and again on the member's yes. Any other reads alike,
/// missing, out of reach or the hub's own.
pub async fn secret_ref_reachable(way: &WayIn, thread: &ThreadId, name: &str) -> Result<(), Rejected> {
    let refused = || Rejected::invalid(format!("no secret this thread may name is kept under `{name}`: leave `secret_ref` out, and the owner is asked for it"));
    if !pill_proto::ask::secret_name_ok(name) || way.hub_keeps(name) {
        return Err(refused());
    }
    let reached = crate::reads::secret_uses_of_thread(&way.record, &way.keys, thread).await.map_err(|error| Rejected::Failed { error })?;
    let aliased = BTreeMap::from([("PROFILE_SECRET".to_owned(), name.to_owned())]);
    crate::routines::secret_env(&way.keys, &reached, &[], &aliased, None).map_err(|_| refused())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use pill_proto::integrations_exec::{http_probe_said, tier_allows, SeedPart};
    use pill_proto::ProfileAuthState;

    /// F5-2 Wave 2e: the suggestion tool says when to call it (before one is
    /// offered), that each match's own `next` is what to do of it, and that
    /// no match, or a vendor nobody named, is no offer; access is asked for
    /// only where the record takes the ask, an integration connected and not
    /// granted (one not connected is refused:
    /// `reduce::integrations::request_access`). Each is whole within what a
    /// description holds.
    #[test]
    fn the_suggestion_tool_defers_to_next_and_access_is_asked_only_of_a_connected_one() {
        let specs = specs();
        let described = |name: &str| specs.iter().find(|spec| spec.name == name).unwrap().description.as_str();
        let (suggest, access) = (described(SUGGEST_TOOL), described(REQUEST_ACCESS_TOOL));
        for said in ["or offering one. Do what the match's `next` says, no setup questions.", "Never guess an unnamed vendor; if nothing general or named fits, offer nothing."] {
            assert!(suggest.contains(said), "{said}: {suggest}");
        }
        assert!(!suggest.contains(REQUEST_ACCESS_TOOL), "`next` alone says when: {suggest}");
        assert!(access.contains("a connected integration") && access.contains("Never one not connected yet: suggest connecting it."), "{access}");
        for text in [suggest, access] {
            assert!(text.chars().count() <= crate::tools::TOOL_DESCRIPTION_CHARS, "{text}");
        }
    }

    /// A suggestion's entry offers what a direct call's card offers: the
    /// best one not connected alone; the ones the agent named, whatever was
    /// ranked; where every one is connected, those, said connected; and the
    /// agent's own words as its reason. Nothing to offer says nothing.
    #[test]
    fn a_suggestion_is_said_as_the_card_of_a_direct_call_offers_it() {
        let ranked = vec![
            json!({ "id": "github", "connected": true, "usable": [] }),
            json!({ "id": "notion", "connected": false }),
            json!({ "id": "asana", "connected": false }),
            json!({ "id": "  ", "connected": false }),
        ];
        let open = |integrations: &[&str], connected: &[&str], reason: &str| pill_proto::transcript::EntryBody::IntegrationSuggest {
            integrations: integrations.iter().map(|id| (*id).to_owned()).collect(),
            connected: connected.iter().map(|id| (*id).to_owned()).collect(),
            reason: reason.into(),
            state: Some("open".into()),
        };
        assert_eq!(suggestion_entry(&json!({ "task": "  track issues " }), &ranked, true), Some(open(&["notion"], &[], "track issues")), "the best one not connected, alone");
        assert_eq!(
            suggestion_entry(&json!({ "task": "t", "integrations": ["asana", "github", "asana"] }), &ranked, true),
            Some(open(&["asana", "github"], &["github"], "t")),
            "the ones it named, once each, those connected said so"
        );
        assert_eq!(suggestion_entry(&json!({ "integration": "better-stack", "reason": "errors", "task": "t" }), &ranked, true), Some(open(&["better-stack"], &[], "errors")), "one named; its reason before its task");
        let all_in = vec![json!({ "id": "github", "connected": true }), json!({ "id": "slack", "connected": true })];
        assert_eq!(suggestion_entry(&json!({ "summary": "s" }), &all_in, true), Some(open(&["github", "slack"], &["github", "slack"], "s")), "every one connected: those");
        assert_eq!(serde_json::to_value(suggestion_entry(&json!({}), &ranked, true).unwrap()).unwrap()["kind"], "integration_suggest");
        assert_eq!(suggestion_entry(&json!({ "task": "x" }), &[], true), None);
        assert_eq!(suggestion_entry(&json!({ "task": "x" }), &[json!({ "name": "no id" })], true), None);
        // One held back is never shown, though the agent named it; alone, no
        // card, and never another in its place.
        assert_eq!(suggestion_entry(&json!({ "task": "t", "integrations": ["microsoft-sentinel", "notion", "dev.pill.vdirsyncer"] }), &ranked, true), Some(open(&["notion"], &[], "t")));
        assert_eq!(suggestion_entry(&json!({ "task": "t", "integration": "quickbooks" }), &ranked, true), None);
        // A staged one is shown where the hub offers it, and nowhere else.
        assert_eq!(suggestion_entry(&json!({ "task": "t", "integration": "flyctl" }), &ranked, true), Some(open(&["flyctl"], &[], "t")));
        assert_eq!(suggestion_entry(&json!({ "task": "t", "integration": "dev.pill.flyctl" }), &ranked, false), None);
    }

    pub(super) fn bundled() -> Catalog {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins"))
    }

    /// An integration's own id or name as a query finds it and says it was
    /// named, so an answer that lists only its id can say to ask by it.
    #[test]
    fn every_integration_is_found_and_named_by_its_own_id() {
        let catalog = bundled();
        for entry in catalog.iter() {
            let one = json!({ "id": entry.id, "name": entry.name(), "display_name": entry.manifest.display_name });
            for said in [entry.id.clone(), entry.id.replace('-', " "), entry.name().to_lowercase()] {
                assert!(asked_for(&catalog, entry, &said) && is_named(&one, &said), "{said}");
            }
        }
        let one = json!({ "id": "run-cloud", "name": "Run Cloud" });
        assert!(is_named(&one, "run cloud") && !is_named(&one, "cloud") && !is_named(&one, "run cloud builds") && !is_named(&one, " - "));
    }

    /// An answer held to the cap: whole where it fits; else one row whole
    /// (the one asked for by name, or the first that fits), the rest in
    /// short while they fit, and in full where there is room.
    #[test]
    fn a_catalog_answer_keeps_one_row_whole_and_the_rest_while_they_fit() {
        let rows = |sizes: &[usize]| -> Vec<FitRow> { sizes.iter().enumerate().map(|(n, size)| FitRow { brief: json!({ "id": n }), full: Some(json!({ "id": n, "text": "x".repeat(*size) })) }).collect() };
        let fit = |sizes: &[usize], lead: bool| {
            let said = fit_rows(rows(sizes), lead, |shown| json!({ "rows": shown, "left": sizes.len() - shown.len() }));
            let shown: Vec<(u64, bool)> = said["rows"].as_array().unwrap().iter().map(|row| (row["id"].as_u64().unwrap(), row.get("text").is_some())).collect();
            (shown, json_bytes(&said))
        };
        assert_eq!(fit(&[], false).0, []);
        assert_eq!(fit(&[1_000, 1_000], false).0, [(0, true), (1, true)]);
        // In full where there is room, in short where there is not.
        let (shown, bytes) = fit(&[2_000, 3_000, 1_000], false);
        assert_eq!(shown, [(0, true), (1, false), (2, true)]);
        assert!(bytes <= AGENT_READ_BYTE_CAP);
        // Past the cap by itself: whole where it is the one named or the only
        // one, with the others in short; else one that fits goes first.
        let (shown, bytes) = fit(&[9_000, 3_000], true);
        assert_eq!(shown, [(0, true), (1, false)]);
        assert!(bytes > 9_000 && bytes < 9_000 + INDEX_BESIDE_OVER_CAP + 100);
        assert_eq!(fit(&[9_000], false).0, [(0, true)]);
        assert_eq!(fit(&[9_000, 3_000], false).0, [(1, true), (0, false)]);
        assert_eq!(fit(&[9_000, 8_000], false).0, [(0, true), (1, false)], "none fits: the first");
        // Far more than fit: cut, never over.
        let (shown, bytes) = fit(&[500; 2_000], false);
        assert!(shown[0] == (0, true) && shown.len() > 100 && shown.len() < 2_000 && bytes <= AGENT_READ_BYTE_CAP, "{} rows, {bytes} B", shown.len());
        // An index alone: none in full.
        let index: Vec<FitRow> = (0..2_000).map(|n| FitRow { brief: json!({ "id": n }), full: None }).collect();
        let said = fit_rows(index, false, |shown| json!({ "rows": shown }));
        assert!(json_bytes(&said) <= AGENT_READ_BYTE_CAP && said["rows"].as_array().unwrap().len() > 100);
    }

    /// The plain listing says it was cut only where it was: never of a
    /// single match given whole, over the cap though it is.
    #[test]
    fn a_listing_is_said_to_be_cut_only_where_something_is_left_out() {
        let full = |id: &str, size: usize| json!({ "id": id, "recommend_when": "x".repeat(size) });
        let cut = |said: &Value| (said.get("truncated").is_some(), said.get("note").is_some());
        let row = |id: &str, size: usize| FitRow { brief: json!({ "id": id }), full: Some(full(id, size)) };
        let fit = |rows: Vec<FitRow>, total: usize| fit_rows(rows, true, |shown| listing(shown, total, "read on"));

        let alone = fit(vec![row("a", 9_000)], 1);
        assert_eq!(alone, json!({ "integrations": [full("a", 9_000)], "total": 1 }), "whole, and nothing left out");
        assert_eq!(cut(&fit(vec![row("a", 10), row("b", 10)], 2)), (false, false));
        assert_eq!(cut(&fit(vec![row("a", 9_000), row("b", 10)], 2)), (true, true), "one in short");
        assert_eq!(cut(&fit(vec![row("a", 10)], 2)), (true, true), "one not listed");
        assert_eq!(cut(&listing(&[], 0, "read on")), (false, false));
    }

    /// The machines a thread's catalog answer tells of: those that run one
    /// of what was found, in a bounded part of the answer.
    #[test]
    fn a_catalog_answer_tells_of_the_machines_that_run_what_was_found() {
        let catalog = bundled();
        let of = |ids: &[&str]| -> Vec<Entry> { ids.iter().map(|id| catalog.get(id).unwrap().clone()).collect() };
        let machine = |os: &str, online: bool| json!({ "os": os, "online": online, "profiles_v2": true });
        let two: serde_json::Map<String, Value> = [("mac".to_owned(), machine("macOS 27", true)), ("box".to_owned(), machine("Ubuntu 24.04", true))].into_iter().collect();
        let mac_only = catalog.iter().find(|e| e.manifest.runtime.mode != RuntimeMode::RemoteMcp && os_support_of(&e.manifest) == ["macos"]).expect("one runs on Macs alone").id.clone();
        let told = |found: Option<&[Entry]>| machines_for(two.clone(), found);
        assert_eq!(told(Some(&of(&["github"]))).said, two, "it runs on both, each said in full");
        let mac = told(Some(&of(&[&mac_only])));
        assert!(mac.said.len() == 1 && mac.said["mac"] == two["mac"] && mac.note.is_none(), "{mac_only}: {:?}", mac.said);
        assert!(told(Some(&of(&["better-stack"]))).said.is_empty(), "a hosted server runs on none");
        assert!(told(Some(&[])).said.is_empty());
        let index = told(None);
        assert_eq!(index.said["box"], json!({ "os": "Ubuntu 24.04", "online": true }));
        assert!(index.note.is_some_and(|note| note.contains("node_capabilities")));
        // Many: those connected first, bounded, the rest counted.
        let many: serde_json::Map<String, Value> = (0..100).map(|n| (format!("nod_{n:026}"), machine("Ubuntu 24.04", n >= 95))).collect();
        let some = machines_for(many, Some(&of(&["github"])));
        assert!(json_bytes(&json!(some.said)) <= MACHINES_BYTES_MOST && (95..100).all(|n| some.said.contains_key(&format!("nod_{n:026}"))), "{:?}", some.said);
        assert!(some.note.is_some_and(|note| note.starts_with(&format!("{} machines left out", 100 - some.said.len()))));
        // One left out is one machine.
        let fit = some.said.len();
        let one_more: serde_json::Map<String, Value> = (0..=fit).map(|n| (format!("nod_{n:026}"), machine("Ubuntu 24.04", true))).collect();
        let but_one = machines_for(one_more, None);
        assert_eq!(but_one.said.len(), fit);
        assert!(but_one.note.is_some_and(|note| note.starts_with("1 machine left out: ")));
    }

    /// itm_01MA5VXVKJ0332P5SZC2KDMVZJ: the catalog keeps what a thread may
    /// use, then what is connected, then the rest, each by id, before it is
    /// cut to [`CATALOG_MOST`]: a connected integration that sorts late is
    /// never dropped behind unconnected ones.
    #[test]
    fn the_catalog_lists_usable_then_connected_then_the_rest_before_it_is_cut() {
        let one = |id: String, connected: bool, usable: bool| {
            let usable = if usable { json!([{ "profile": DEFAULT_PROFILE, "tier": "standard" }]) } else { json!([]) };
            json!({ "id": id, "connected": connected, "usable": usable })
        };
        // In id order, as the catalog gives them: 60 unconnected, with
        // connected ones and usable ones among them and past the cut.
        let mut listed: Vec<Value> = (0..60).map(|n| one(format!("tool-{n:02}"), false, false)).collect();
        for (n, connected, usable) in [(3, true, false), (45, true, true), (12, true, true), (50, true, false), (59, true, true)] {
            listed[n] = one(format!("tool-{n:02}"), connected, usable);
        }
        let kept = prioritize_catalog(listed, None);
        let ids: Vec<&str> = kept.iter().map(|i| i["id"].as_str().unwrap()).collect();
        assert_eq!(kept.len(), CATALOG_MOST);
        assert_eq!(ids[..5], ["tool-12", "tool-45", "tool-59", "tool-03", "tool-50"], "usable, then connected, each by id: {ids:?}");
        let rest: Vec<String> = (0..60).filter(|n| ![3, 12, 45, 50, 59].contains(n)).map(|n| format!("tool-{n:02}")).take(CATALOG_MOST - 5).collect();
        assert_eq!(ids[5..].iter().map(|id| (*id).to_owned()).collect::<Vec<_>>(), rest, "the unconnected after, by id, cut at {CATALOG_MOST}");
        assert_eq!(kept.iter().map(catalog_rank).collect::<Vec<_>>()[..6], [0, 0, 0, 1, 1, 2]);

        // Fewer than the cut: every one kept, reordered alone.
        let few = prioritize_catalog(vec![one("a".into(), false, false), one("b".into(), true, false), one("c".into(), true, true)], None);
        assert_eq!(few.iter().map(|i| i["id"].as_str().unwrap()).collect::<Vec<_>>(), ["c", "b", "a"]);
        assert!(prioritize_catalog(Vec::new(), None).is_empty());
        // A missing field ranks as neither.
        assert_eq!(catalog_rank(&json!({ "id": "x" })), 2);
    }

    fn v(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| (*w).to_owned()).collect()
    }

    /// A task's places: the longest name said wins, a state within its
    /// country, and "Polish" only where it is no verb, in any case.
    #[test]
    fn a_task_names_its_places_as_written() {
        let places = |task: &str| Asked::new(task).places.into_iter().collect::<Vec<_>>();
        assert_eq!(places("New Mexico court opinions"), ["us", "us-nm"]);
        assert_eq!(places("the Indian Child Welfare Act"), ["us"]);
        assert_eq!(places("Indian Gaming Regulatory Act"), ["us"]);
        assert_eq!(places("Indian Penal Code"), ["in"]);
        assert_eq!(places("Northern Irish law"), ["uk"]);
        assert_eq!(places("North Korean criminal law"), ["kp"]);
        assert_eq!(places("Polish law"), ["eu", "pl"]);
        assert_eq!(places("polish law on employment contracts"), ["eu", "pl"]);
        assert_eq!(places("POLISH constitution article 5"), ["eu", "pl"]);
        assert_eq!(places("Polish and German law"), ["de", "eu", "pl"]);
        assert_eq!(places("Polish and North Korean law"), ["eu", "kp", "pl"]);
        assert_eq!(places("polish or German law"), ["de", "eu", "pl"]);
        assert!(places("help me polish and shorten my summary of court opinions").is_empty());
        assert!(places("polish and tighten this summary").is_empty());
        assert!(places("polish for clarity: summary of court opinions").is_empty());
        assert!(places("polish and").is_empty());
        assert!(places("polish this summary").is_empty());
        assert!(places("Polish this summary of court opinions").is_empty());
        assert!(places("POLISH IT UP").is_empty());
        assert!(places("give the draft a polish").is_empty());
        assert!(places("polishes the draft").is_empty());
        for task in ["Bureau of Indian Affairs regulations", "Indian Health Service court cases", "Indian Civil Rights Act", "Indian Reorganization Act of 1934", "Indian Self-Determination Act", "Indian Removal Act", "Indian Claims Commission", "Indian tribes"] {
            assert_eq!(places(task), ["us"], "{task}");
        }
        for task in ["Indian Contract Act", "Indian Supreme Court judgments", "Indian reservation policy"] {
            assert_eq!(places(task), ["in"], "{task}");
        }
        assert_eq!(places("search the Congressional Record"), ["us"]);
        // "polish" as the verb names no place, and is still no law's subject.
        assert!(Asked::new("polish this paragraph").place_stems.contains("polish"));
        for word in ["law", "laws", "legal", "articles", "section", "Act", "codes", "statutes", "constitution", "regulations", "legislation"] {
            assert!(generic_law(&stem(&word.to_lowercase())), "{word}");
        }
        for word in ["court", "opinions", "labour", "employment", "public"] {
            assert!(!generic_law(&stem(word)), "{word}");
        }
    }

    /// A parenthetical of how it runs is no word of what it does; any other
    /// parenthetical stays.
    #[test]
    fn a_kind_note_says_no_word() {
        let kept = |text: &str| without_kind_notes(text).0;
        assert_eq!(without_kind_notes("GovInfo (MCP): US federal statutes"), ("GovInfo : US federal statutes".to_owned(), "MCP ".to_owned()));
        assert_eq!(without_kind_notes("EUR-Lex (read-only): fetch EU acts (hosted, public)"), ("EUR-Lex : fetch EU acts ".to_owned(), "read-only hosted, public ".to_owned()));
        assert_eq!(kept("Nextcloud (stdio MCP, WebDAV tools only): files"), "Nextcloud (stdio MCP, WebDAV tools only): files");
        assert_eq!(kept("Reminders (remindctl, macOS EventKit)"), "Reminders (remindctl, macOS EventKit)");
        assert_eq!(without_kind_notes("an open ( paren"), ("an open ( paren".to_owned(), String::new()));
    }

    #[test]
    fn the_bundled_catalog_reads_by_catalog_id() {
        let catalog = bundled();
        assert!(catalog.len() >= 10, "{} integrations; left out: {:?}", catalog.len(), catalog.skipped());
        let github = catalog.get("github").expect("github");
        assert_eq!(github.manifest.runtime.command(), "gh");
        assert_eq!(catalog_id("dev.pill.github", "x"), "github");
        assert_eq!(catalog_id("com.example.tool", "my-tool"), "my-tool");
    }

    #[test]
    fn an_extensions_steps_are_read_from_its_manifest_as_written() {
        let mut entry = bundled().get("github").unwrap().clone();
        let run = plan_run(&entry, "studio", &[]).unwrap();
        assert!(pair_spec_of(&entry, run.clone()).is_none(), "github pairs no extension");
        entry.raw.edit(|raw| raw["auth"] = json!({
            "flow": "extension_pair",
            "extension_name": "BrowserSkill",
            "pair_args": ["daemon", "pair"],
            "pair_ttl_secs": 300,
            "verify_args": ["doctor", "--json"],
            "browsers_args": ["browsers", "--json"],
            "smoke_test_args": ["session", "start", "--no-focus", "--json"],
            "smoke_cleanup_args": ["session", "stop", "{session_id}"],
        }));
        let pair = pair_spec_of(&entry, run).unwrap();
        assert_eq!((pair.extension_name.as_str(), pair.pair_args.clone(), pair.ttl_secs()), ("BrowserSkill", v(&["daemon", "pair"]), 300));
        assert_eq!(pair.smoke_cleanup_args, v(&["session", "stop", "{session_id}"]));
        entry.raw.edit(|raw| raw["auth"] = json!({ "flow": "api_key", "extension_pair": { "pair_args": ["pair"] } }));
        assert_eq!(pair_spec_of(&entry, plan_run(&entry, "studio", &[]).unwrap()).unwrap().pair_args, v(&["pair"]));
    }

    /// `runtime.tier_runtime` (`itm_01M9QGEQP5P0TT8NQ9RTFZW91Q`): a level's
    /// own switch rides on an agent's run at that level (and, unknown, at
    /// the lowest offered), never on the owner's setup, and the profile's
    /// own flag is no caller's at any level, listed or not.
    #[test]
    fn a_plan_pins_its_levels_switch_and_keeps_the_profiles_flag() {
        let catalog = bundled();
        for (id, name, value, argv) in [("wacli", "WACLI_READONLY", "1", v(&["--json", "messages", "list"])), ("zizmor", "ZIZMOR_OFFLINE", "true", v(&["--format=json", "."]))] {
            let entry = catalog.get(id).unwrap_or_else(|| panic!("{id}"));
            let read = plan_run_for_tier(entry, "work", CapabilityTier::ReadOnly, &argv).unwrap();
            assert_eq!(read.env_defaults.get(name).map(String::as_str), Some(value), "{id}");
            assert_eq!(plan_run(entry, "work", &argv).unwrap().env_defaults.get(name).map(String::as_str), Some(value), "{id}: unknown is the lowest");
            for tier in [CapabilityTier::Standard, CapabilityTier::Admin] {
                let run = plan_run_for_tier(entry, "work", tier, &argv).unwrap();
                assert!(!run.env_defaults.contains_key(name), "{id} {tier:?}");
            }
            assert!(!plan_setup(entry, "work").unwrap().env_defaults.contains_key(name), "{id}: the owner's setup is no level's");
        }
        // A custom manifest that lists no blocked flag: its profile's flag
        // is still carried to the node as one, at every level.
        let mut raw = catalog.get("wacli").unwrap().raw.read();
        raw["id"] = json!("dev.example.chat");
        raw["built_in"] = json!(false);
        raw["tier"] = json!("custom");
        raw["runtime"]["blocked_flags"] = json!([]);
        let manifest = pill_plugin::integration::IntegrationManifest::from_value(raw).unwrap();
        let mut entry = catalog.get("wacli").unwrap().clone();
        entry.manifest = manifest;
        for tier in [CapabilityTier::ReadOnly, CapabilityTier::Standard] {
            let err = plan_run_for_tier(&entry, "work", tier, &v(&["--store", "/home/me/.wacli", "send", "text"])).unwrap_err();
            assert!(err.contains("--store"), "{tier:?}: {err}");
            assert!(entry.blocked_flags_for(Some(tier)).iter().any(|rule| rule.flag == "--store" && rule.subcommand.is_none()), "{tier:?}");
        }
        let run = plan_run_for_tier(&entry, "work", CapabilityTier::Standard, &v(&["messages", "list"])).unwrap();
        assert_eq!(run.prefix_args.first().map(String::as_str), Some("--store"));

        // A flag pinned at read-only: after the profile's own, ahead of the
        // caller's words, read-only alone; never the caller's to repeat.
        let mut pinned = entry.clone();
        pinned.manifest.runtime.tier_runtime = Some(pill_plugin::integration::TierRuntime {
            read_only: Some(pill_plugin::integration::TierPins { args: v(&["--mode=read"]), env: [("CHAT_READONLY".to_owned(), "1".to_owned())].into() }),
            ..Default::default()
        });
        let read = plan_run_for_tier(&pinned, "work", CapabilityTier::ReadOnly, &v(&["messages", "list"])).unwrap();
        assert_eq!(read.prefix_args, v(&["--store", PROFILE_DIR, "--mode=read"]));
        assert_eq!(read.argv, v(&["messages", "list"]));
        assert_eq!(read.env_defaults.get("CHAT_READONLY").map(String::as_str), Some("1"));
        assert!(read.blocked_flags.iter().any(|rule| rule.flag == "--mode" && rule.subcommand.is_none()), "carried to the node");
        let standard = plan_run_for_tier(&pinned, "work", CapabilityTier::Standard, &v(&["messages", "list"])).unwrap();
        assert_eq!(standard.prefix_args, v(&["--store", PROFILE_DIR]));
        assert!(!standard.env_defaults.contains_key("CHAT_READONLY"));
        assert!(plan_run_for_tier(&pinned, "work", CapabilityTier::Standard, &v(&["--mode=write", "send"])).unwrap_err().contains("--mode"), "at every level");
        assert!(plan_setup(&pinned, "work").unwrap().prefix_args == v(&["--store", PROFILE_DIR]), "the owner's setup is no level's");
    }

    /// A `stdio_mcp` server's levels: the level that pins its own switch has
    /// a run of its own with it, the shared run (every other level's) and
    /// the owner's sign-in, sign-out and check never do; and each account
    /// type's variables reach all of them alike.
    #[test]
    fn a_stdio_servers_level_and_its_account_type_reach_the_runs_they_should() {
        let catalog = bundled();
        let m365 = catalog.get("microsoft-365").unwrap();
        let row = |provider: &str, fields: Value| -> IntegrationProfileRow {
            let mut row = profile(7, provider);
            row.integration_id = "microsoft-365".into();
            row.provider = Some(provider.to_owned());
            row.fields = serde_json::from_value(fields).unwrap();
            row
        };
        let env = |run: &IntegrationRunSpec, name: &str| run.profile_env.get(name).cloned();
        let app = "11111111-2222-3333-4444-555555555555";
        for (at, tenant, client, org) in [
            (row("personal", json!({})), Some("consumers"), None, None),
            (row("work", json!({})), Some("organizations"), None, Some("true")),
            (row("work", json!({ "tenant_id": "contoso.com", "client_id": app })), Some("contoso.com"), Some(app), Some("true")),
        ] {
            let shared = plan_mcp_run(m365, Some(&at)).unwrap();
            let read = plan_mcp_run_for_tier(m365, Some(&at), Some(CapabilityTier::ReadOnly)).unwrap();
            let standard = plan_mcp_run_for_tier(m365, Some(&at), Some(CapabilityTier::Standard)).unwrap();
            assert_eq!(read.prefix_args, v(&["--read-only"]), "{at:?}");
            assert!(shared.prefix_args.is_empty(), "the shared server is no level's, never the lowest's");
            assert_eq!(standard, shared, "a level that pins nothing runs the shared one");
            assert_eq!(IntegrationRunSpec { prefix_args: Vec::new(), ..read.clone() }, shared, "nothing else differs");
            let login = plan_owner_step_for(m365, Some(&at), OwnerStep::Login).unwrap();
            let logout = plan_owner_step_for(m365, Some(&at), OwnerStep::Logout).unwrap();
            assert_eq!((login.argv.as_slice(), logout.argv.as_slice()), (v(&["--login"]).as_slice(), v(&["--logout"]).as_slice()));
            let IntegrationOp::Probe { run: test, mcp, expect_json, .. } = plan_probe(m365, Some(&at), 5_000).unwrap() else { panic!("a probe") };
            assert_eq!(mcp.unwrap().tool.unwrap().name, "verify-login");
            assert_eq!(expect_json.get("success"), Some(&json!(true)), "signed out answers success: false");
            for run in [&shared, &read, &login, &logout, &test] {
                assert_eq!((env(run, "MS365_MCP_TENANT_ID").as_deref(), env(run, "MS365_MCP_CLIENT_ID").as_deref(), env(run, "MS365_MCP_ORG_MODE").as_deref()), (tenant, client, org), "{run:?}");
                assert_eq!(run.env_defaults.get("MS365_MCP_USE_KEYTAR").map(String::as_str), Some("false"));
                assert!(run.profile_files.contains_key("MS365_MCP_TOKEN_CACHE_PATH") && run.profile_files.contains_key("MS365_MCP_SELECTED_ACCOUNT_PATH") && run.profile_dirs.contains_key("MS365_MCP_LOG_DIR"), "its files are the profile's: {run:?}");
            }
            for run in [&login, &logout, &test] {
                assert!(run.prefix_args.is_empty(), "the owner's setup is no level's: {run:?}");
            }
        }
        // Signed in before a profile is kept: under the way the owner picked.
        let first = plan_owner_step(m365, "default", Some("work"), OwnerStep::Login).unwrap();
        assert_eq!(env(&first, "MS365_MCP_ORG_MODE").as_deref(), Some("true"));

        // A pinned variable goes beside the overrides, and never over one a
        // profile sets.
        let mut pinned = m365.clone();
        let pins = |name: &str| Some(pill_plugin::integration::TierRuntime { read_only: Some(TierPins { env: [(name.to_owned(), "1".to_owned())].into(), ..Default::default() }), ..Default::default() });
        pinned.manifest.runtime.tier_runtime = pins("READ_ONLY");
        let run = plan_mcp_run_for_tier(&pinned, Some(&row("work", json!({}))), Some(CapabilityTier::ReadOnly)).unwrap();
        assert_eq!(run.env_defaults.get("READ_ONLY").map(String::as_str), Some("1"));
        for name in ["MS365_MCP_ORG_MODE", "MS365_MCP_USE_KEYTAR", "LD_PRELOAD"] {
            pinned.manifest.runtime.tier_runtime = pins(name);
            assert!(plan_mcp_run_for_tier(&pinned, Some(&row("work", json!({}))), Some(CapabilityTier::ReadOnly)).is_err(), "{name}");
            assert!(plan_mcp_run(&pinned, Some(&row("work", json!({})))).is_ok(), "{name}: the shared one still runs");
        }
        // A cli is no server, whatever its levels pin.
        assert!(mcp_tier_pins(catalog.get("wacli").unwrap(), CapabilityTier::ReadOnly).is_none());
    }

    #[test]
    fn a_plan_holds_blocked_subcommands_and_forced_opt_outs() {
        let catalog = bundled();
        let github = catalog.get("github").unwrap();
        let run = plan_run(github, "work", &v(&["pr", "list", "--json", "number"])).unwrap();
        assert_eq!(run.program, "gh");
        assert_eq!(run.argv, v(&["pr", "list", "--json", "number"]));
        assert!(!run.env_defaults.contains_key("DO_NOT_TRACK"), "the baseline is the node's to force");
        assert_eq!(run.env_defaults.get("GH_PROMPT_DISABLED").map(String::as_str), Some("1"));
        assert!(plan_run(github, "work", &v(&["auth", "token"])).unwrap_err().contains("blocked"));
        assert!(plan_run(github, "work", &v(&["--repo", "a/b", "extension", "install", "x"])).unwrap_err().contains("blocked"));
        assert!(plan_run(github, "../etc", &v(&["pr", "list"])).is_err());
    }

    /// A refused subcommand says to put flags after it only when the
    /// caller's words start with a flag (one may have hidden it).
    #[test]
    fn a_blocked_subcommand_hints_at_a_leading_flag() {
        let catalog = bundled();
        let github = catalog.get("github").unwrap();
        let name = github.name();
        let hint = "(a flag ahead of the subcommand may hide it: put flags after the subcommand)";
        let why = plan_run(github, "work", &v(&["--repo", "a/b", "extension", "install", "x"])).unwrap_err();
        assert_eq!(why, format!("`extension install` is blocked for {name} {hint}"));
        let why = plan_run_for_tier(github, "work", CapabilityTier::Standard, &v(&["-R", "a/b", "auth", "token"])).unwrap_err();
        assert!(why.starts_with("`auth token` is blocked for") && why.ends_with(hint), "{why}");
        let why = plan_run(github, "work", &v(&["extension", "install", "x", "--repo", "a/b"])).unwrap_err();
        assert_eq!(why, format!("`extension install` is blocked for {name}"));
        assert!(!plan_run(github, "work", &v(&["auth", "token"])).unwrap_err().contains(hint));
    }

    /// `runtime.allow_read_only_stdin` (INT-10 N1): an agent's run at
    /// read-only (or its level unknown, the lowest) is planned to take no
    /// `stdin`, unless its manifest opts in (Betterleaks); a higher level,
    /// and the owner's own setup, take it. Refused without a byte of it.
    #[test]
    fn a_read_only_plan_takes_no_stdin_unless_its_manifest_opts_in() {
        let catalog = bundled();
        let github = catalog.get("github").unwrap();
        assert!(!github.manifest.runtime.allow_read_only_stdin());
        let argv = v(&["api", "graphql", "--input", "-"]);
        let read = plan_run_for_tier(github, "work", CapabilityTier::ReadOnly, &argv).unwrap();
        assert!(read.disallow_stdin, "read-only");
        assert!(plan_run(github, "work", &argv).unwrap().disallow_stdin, "unknown is the lowest");
        for tier in [CapabilityTier::Standard, CapabilityTier::Admin] {
            assert!(!plan_run_for_tier(github, "work", tier, &argv).unwrap().disallow_stdin, "{tier:?}");
        }
        assert!(!plan_setup(github, "work").unwrap().disallow_stdin, "the owner's setup is no level's");
        for stdin in [Some("SECRETBODY"), Some("")] {
            let why = stdin_check(github, &read, stdin).unwrap_err();
            assert!(why.contains("takes no `stdin` at read-only") && why.contains("allow_read_only_stdin") && !why.contains("SECRETBODY"), "{why}");
        }
        assert_eq!(stdin_check(github, &read, None), Ok(()));
        let standard = plan_run_for_tier(github, "work", CapabilityTier::Standard, &argv).unwrap();
        assert_eq!(stdin_check(github, &standard, Some("{}")), Ok(()));
        // Betterleaks scans or scrubs what it is piped: read-only takes it.
        let betterleaks = catalog.get("betterleaks").unwrap();
        assert!(betterleaks.manifest.runtime.allow_read_only_stdin());
        let scan = plan_run_for_tier(betterleaks, "default", CapabilityTier::ReadOnly, &v(&["stdin", "--no-banner"])).unwrap();
        assert!(!scan.disallow_stdin);
        assert_eq!(stdin_check(betterleaks, &scan, Some("token=ghp_x")), Ok(()));
        assert!(!plan_run(betterleaks, "default", &v(&["redact"])).unwrap().disallow_stdin);
        // Said with why a call from elsewhere ran at read-only.
        let why = proxy_clamp_said(github, CapabilityTier::Standard, CapabilityTier::ReadOnly, stdin_check(github, &read, Some("x")).unwrap_err());
        assert!(why.contains("takes no `stdin`") && why.contains("proxy_max_tier"), "{why}");
    }

    fn profile(n: u8, name: &str) -> IntegrationProfileRow {
        serde_json::from_value(json!({
            "id": format!("ipf_01ARZ3NDEKTSV4RRFFQ69G5F{n:02}"), "integration_id": "aws", "name": name, "slug": name.to_lowercase(),
            "created_at": 0, "updated_at": 0, "rev": 0, "created_rev": 0,
        }))
        .unwrap()
    }

    fn access() -> EffectiveIntegrationAccess {
        EffectiveIntegrationAccess { integration_id: "aws".into(), profile: None, capability_tier: CapabilityTier::Standard, node_id: None, via: pill_proto::IntegrationAccessVia::WholeIntegration }
    }

    #[test]
    fn every_integration_is_proxied_by_default_whatever_its_manifest_says() {
        // `#26009`: on by default, every kind; only the owner's
        // `proxy_allowed: false` on its connection turns it off.
        let catalog = bundled();
        let mut kept = catalog.get("digitalocean").unwrap().clone();
        for said in [Value::Null, json!(true), json!(false), json!("true")] {
            kept.raw.edit(|raw| raw["runtime"]["proxy_allowed"] = said.clone());
            assert!(kept.proxy_allowed(), "{said}");
        }
        assert!(catalog.iter().all(Entry::proxy_allowed), "every built-in, a machine's own included");
        let conn = |proxy: Option<bool>| -> IntegrationConnectionRow { serde_json::from_value(json!({ "id": "icn_01ARZ3NDEKTSV4RRFFQ69G5F01", "integration_id": "x", "proxy_allowed": proxy, "created_at": 0, "updated_at": 0, "rev": 0, "created_rev": 0 })).unwrap() };
        for id in ["heroku", "docker", "dia", "github", "xero", "flighty", "appdrop"] {
            let Some(entry) = catalog.get(id) else { continue };
            assert!(entry.proxy_allowed_for(None) && entry.proxy_allowed_for(Some(&conn(None))) && entry.proxy_allowed_for(Some(&conn(Some(true)))), "{id}: on");
            assert!(!entry.proxy_allowed_for(Some(&conn(Some(false)))), "{id}: the owner's off");
            assert!(reach_allowed(entry, None) && reach_allowed(entry, Some(&conn(None))), "{id}: reached by default");
            assert_eq!(reach_allowed(entry, Some(&conn(Some(false)))), entry.manifest.runtime.mode == RuntimeMode::RemoteMcp, "{id}: the owner's off, a hosted server aside");
        }
    }

    /// Review 2 m-1: an owner's no stands until the switch itself moves; a
    /// write to the connection's machine or way never lapses it.
    #[test]
    fn a_no_lapses_only_when_the_switch_moves() {
        use pill_record::RecordStore;
        let dir = std::env::temp_dir().join(format!("pill-reach-no-{}-{}", std::process::id(), crate::now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("record.db");
        let mut store = SqliteStore::open(&path).unwrap();
        let owner = store.init("A workspace", "Its owner", 1_000).unwrap();
        let as_owner = |id: &str, command: Command| pill_proto::Envelope::new(id.to_owned(), Actor::Member { member: owner.clone() }, command);
        let connect = pill_proto::IntegrationConnect { integration_id: "docker".into(), tier: pill_proto::IntegrationTier::OpenSourceCli, default_node: None, way: None, vault: None, enabled: None, capability_tiers: Vec::new() };
        let made = store.apply(&as_owner("c", Command::IntegrationConnect(connect)), 2_000).unwrap();
        let pill_proto::Output::Created { row } = made.output else { panic!("{:?}", made.output) };
        let id: pill_proto::IntegrationConnectionId = row.id.parse().unwrap();
        let update = |proxy: Option<bool>, way: Option<&str>| Command::IntegrationUpdate(pill_proto::IntegrationUpdate { label: None, connection: id.clone(), default_node: None, way: way.map(str::to_owned), vault: None, enabled: None, proxy_allowed: proxy, clear: Vec::new(), reset_unchecked: Vec::new() });
        store.apply(&as_owner("off", update(Some(false), None)), 3_000).unwrap();
        assert_eq!(proxy_changed_at(&store, &id).unwrap(), 3_000);
        // A write that is not the switch: the switch's last move stands.
        store.apply(&as_owner("way", update(None, Some("local"))), 9_000).unwrap();
        assert_eq!(store.find::<IntegrationConnectionRow>(id.as_str()).unwrap().unwrap().updated_at, 9_000, "the row did move");
        assert_eq!(proxy_changed_at(&store, &id).unwrap(), 3_000, "an unrelated write never lapses a no");
        // The switch itself: a no before it lapses.
        store.apply(&as_owner("on", update(Some(true), None)), 10_000).unwrap();
        store.apply(&as_owner("off-again", update(Some(false), None)), 11_000).unwrap();
        assert_eq!(proxy_changed_at(&store, &id).unwrap(), 11_000);
        assert!(store.events_of(&pill_proto::RowRef::new(pill_proto::RowKind::IntegrationConnection, id.to_string()), pill_proto::EventKind::IntegrationUpdated).unwrap().len() >= 4);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_move_to_on_by_default_names_what_it_turns_on_and_tells_it_once() {
        let catalog = bundled();
        let conn = |n: u8, integration: &str, proxy: Option<bool>, enabled: bool| -> IntegrationConnectionRow {
            serde_json::from_value(json!({ "id": format!("icn_01ARZ3NDEKTSV4RRFFQ69G5F{n:02}"), "integration_id": integration, "proxy_allowed": proxy, "enabled": enabled, "created_at": 0, "updated_at": 0, "rev": 0, "created_rev": 0 })).unwrap()
        };
        let rows = vec![
            conn(1, "github", None, true),         // opted in by its manifest: reachable before
            conn(2, "heroku", None, true),         // a CLI not opted in: opened now
            conn(3, "docker", Some(false), true),  // its owner's off: kept off
            conn(4, "aws", Some(true), true),      // its owner's on: so already
            conn(5, "dia", None, true),            // a machine's own MCP server: opened now
            conn(6, "better-stack", None, true),   // hosted: the hub called it from anywhere already
            conn(7, "digitalocean", None, false),  // disabled: nothing changes for it
        ];
        let turned = proxy_default_turned_on(&catalog, &rows);
        let ids: Vec<&str> = turned.iter().map(|(_, id)| id.as_str()).collect();
        assert_eq!(ids.len(), 2, "{turned:?}");
        assert!(ids.contains(&rows[1].id.as_str()) && ids.contains(&rows[4].id.as_str()), "{turned:?}");
        let names: Vec<String> = turned.iter().map(|(name, _)| name.clone()).collect();
        assert!(names.contains(&display_name(catalog.get("heroku").unwrap())) && names.contains(&display_name(catalog.get("dia").unwrap())), "{names:?}");
        assert!(proxy_default_turned_on(&catalog, &[rows[0].clone(), rows[2].clone(), rows[3].clone(), rows[5].clone(), rows[6].clone()]).is_empty(), "nothing opened: no notice");
        let text = proxy_default_notice(&names);
        assert!(text.contains("other machines and cloud sandboxes") && text.contains("Settings → Integrations") && names.iter().all(|n| text.contains(n.as_str())), "{text}");
        assert!(text.contains("never copies your sign-in files or saved secrets") && text.contains("project access grant"), "accurate, not overbroad: {text}");
        assert!(!text.contains("icn_") && !text.contains("#26009") && !text.contains("never leaves"), "plain words, no ids: {text}");
    }

    #[test]
    fn a_config_variable_the_node_isolates_is_left_to_it_and_a_bad_one_fails_when_planned() {
        let mut blender = bundled().get("github").unwrap().clone();
        // B0.7's Blender: `profiles.config_dir_env: "BAKU_RUNTIME_DIR"`.
        blender.manifest.profiles = Some(pill_plugin::integration::ProfileSpec { config_dir_env: Some("BAKU_RUNTIME_DIR".into()), ..Default::default() });
        let run = plan_run(&blender, "studio", &v(&["--version"])).unwrap();
        assert!(!run.profile_env.contains_key("BAKU_RUNTIME_DIR"), "the node points it into the profile already: {:?}", run.profile_env);
        blender.manifest.profiles = Some(pill_plugin::integration::ProfileSpec { config_dir_env: Some("GH_CONFIG_DIR".into()), ..Default::default() });
        assert_eq!(plan_run(&blender, "studio", &[]).unwrap().profile_env.get("GH_CONFIG_DIR").map(String::as_str), Some(PROFILE_DIR));
        for bad in ["LD_PRELOAD", "PATH", "lower_case"] {
            blender.manifest.profiles = Some(pill_plugin::integration::ProfileSpec { config_dir_env: Some(bad.into()), ..Default::default() });
            assert!(plan_run(&blender, "studio", &[]).unwrap_err().contains(bad), "{bad}");
        }
    }

    #[test]
    fn a_profile_the_thread_may_not_use_is_never_named_to_it() {
        let (work, orbix) = (profile(1, "Work"), profile(2, "Orbix"));
        // Only Work is this thread's.
        let usable = vec![(Some(work.clone()), access())];
        assert_eq!(pick(&usable, None, "aws").unwrap().0.as_ref().unwrap().slug, "work");
        let missing = pick(&usable, Some("nope"), "aws").unwrap_err();
        let hidden = pick(&usable, Some("Orbix"), "aws").unwrap_err();
        assert_eq!(missing.replace("\"nope\"", "X"), hidden.replace("\"Orbix\"", "X"), "one message for not there and not yours");
        let none: Vec<(Option<IntegrationProfileRow>, EffectiveIntegrationAccess)> = Vec::new();
        assert!(!pick(&none, None, "aws").unwrap_err().contains("orbix"));
        let both = vec![(Some(work), access()), (Some(orbix), access())];
        assert!(pick(&both, None, "aws").unwrap_err().contains("work, orbix"), "several of its own are listed");
    }

    #[test]
    fn an_unknown_runtime_uses_nothing_and_a_host_only_tool_is_asked_for_only_on_its_host() {
        let store = SqliteStore::in_memory().unwrap();
        let thread: ThreadId = "thr_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap();
        assert!(usable(&store, &thread, "aws", &[], None, 0).unwrap().is_empty(), "{RUNTIME_UNKNOWN}");
        let docker = bundled().get("docker").unwrap().clone();
        let (studio, laptop): (NodeId, NodeId) = ("nod_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap(), "nod_01ARZ3NDEKTSV4RRFFQ69G5F02".parse().unwrap());
        let names = vec!["Studio".to_owned()];
        let on = |node: &NodeId| EffectiveRuntime::Node { node: node.clone() };
        assert!(reachable_from(&docker, false, std::slice::from_ref(&studio), &names, Some(&on(&studio))).is_ok());
        let elsewhere = reachable_from(&docker, false, std::slice::from_ref(&studio), &names, Some(&on(&laptop))).unwrap_err();
        assert!(elsewhere.contains("Studio") && elsewhere.contains("turned off Other machines and sandboxes"), "{elsewhere}");
        let sandbox = EffectiveRuntime::Sandbox { provider: "sbx_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap() };
        assert!(reachable_from(&docker, false, &[], &[], Some(&sandbox)).is_err(), "a sandbox, whatever machine is named");
        assert!(reachable_from(&docker, true, &[], &[], Some(&sandbox)).is_ok(), "opted in by the owner: a sandbox may ask");
        assert!(reachable_from(&docker, false, &[], &[], Some(&EffectiveRuntime::Vm { host_node: studio.clone() })).is_err(), "a VM is not its host");
        assert!(reachable_from(&docker, false, &[], &[], None).is_err());
        assert!(reachable_from(&docker, false, &[], &[], Some(&on(&laptop))).is_ok(), "no machine chosen yet: one on a machine may ask");
        // Every machine holding one of a per-machine tool's profiles.
        let conn: IntegrationConnectionRow = serde_json::from_value(json!({ "id": "icn_01ARZ3NDEKTSV4RRFFQ69G5F01", "integration_id": "aws", "default_node_id": studio, "created_at": 0, "updated_at": 0, "rev": 0, "created_rev": 0 })).unwrap();
        let mut on_laptop = profile(3, "Laptop");
        on_laptop.node_id = Some(laptop.clone());
        let mut hosts = vec![studio.clone(), laptop.clone()];
        hosts.sort();
        assert_eq!(hosts_of(std::slice::from_ref(&conn), std::slice::from_ref(&on_laptop), "aws", None), hosts);
        assert_eq!(hosts_of(std::slice::from_ref(&conn), std::slice::from_ref(&on_laptop), "aws", Some(&on_laptop)), vec![laptop]);
    }

    #[test]
    fn pairing_is_the_owners_alone_and_from_the_machine_itself() {
        assert!(pair_gate(true, "Studio").is_ok());
        assert_eq!(pair_gate(false, "Studio").unwrap_err(), "Open Pill on Studio to connect its browser.");
        let mut store = SqliteStore::in_memory().unwrap();
        let owner = store.init("A workspace", "The owner", 1_800_000_000_000).unwrap();
        assert!(is_owner(&store, &Actor::Member { member: owner }).unwrap());
        assert!(!is_owner(&store, &Actor::Member { member: "mem_01ARZ3NDEKTSV4RRFFQ69G5F09".parse().unwrap() }).unwrap(), "no such member");
        assert!(!is_owner(&store, &Actor::Hub).unwrap());
        assert!(!is_owner(&store, &Actor::Thread { thread: "thr_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap() }).unwrap(), "an agent never pairs");
    }

    #[test]
    fn your_browsers_levels_are_its_manifests_strict_allowlist() {
        let browser = bundled().get("your-browser").expect("your-browser").clone();
        let rules = browser.tier_rules();
        let reads = rules.read_only.clone().expect("a read-only list");
        // `session list` left the list in A3b-2 (blocked: it would list
        // every browser's sessions).
        assert_eq!(reads.len(), 18, "{reads:?}");
        assert!(!reads.contains(&v(&["session", "list"])));
        for read in &reads {
            let mut argv = read.clone();
            argv.push("--json".into());
            assert!(tier_allows(&rules, CapabilityTier::ReadOnly, CapabilityTier::Standard, &argv).is_ok(), "{argv:?}");
            assert!(tier_allows(&rules, CapabilityTier::ReadOnly, CapabilityTier::Standard, &[read.clone(), v(&["--session=s1"])].concat()).is_ok(), "`--flag=value` after: {read:?}");
            // `itm_01MA6QHKP3F6RWJ1N98G6AJCJV`: no flag may lead, `=` or not
            // (click `nargs=N` / yargs arrays read on past the `=`).
            for lead in [&["--session=s1"][..], &["-s=s1"], &["--pair=a", "status"]] {
                assert!(tier_allows(&rules, CapabilityTier::ReadOnly, CapabilityTier::Standard, &[v(lead), read.clone()].concat()).is_err(), "{lead:?} first: {read:?}");
            }
            assert!(tier_allows(&rules, CapabilityTier::ReadOnly, CapabilityTier::Standard, &[v(&["--session", "s1"]), read.clone()].concat()).is_err(), "a bare flag first: {read:?}");
            assert!(tier_allows(&rules, CapabilityTier::ReadOnly, CapabilityTier::Standard, &[v(&["--"]), read.clone()].concat()).is_err(), "`--` first: {read:?}");
            let shouted: Vec<String> = read.iter().map(|w| w.to_uppercase()).collect();
            assert!(tier_allows(&rules, CapabilityTier::ReadOnly, CapabilityTier::Standard, &shouted).is_err(), "case exact: {read:?}");
        }
        for act in [&["click", "@e1"][..], &["type", "@e2", "hi"], &["tab", "close"], &["observe"], &["view", "x"], &["mcp"], &[], &["--json"]] {
            assert!(tier_allows(&rules, CapabilityTier::ReadOnly, CapabilityTier::Standard, &v(act)).is_err(), "read-only never runs {act:?}");
        }
        assert!(tier_allows(&rules, CapabilityTier::Standard, CapabilityTier::Standard, &v(&["click", "@e1"])).is_ok(), "standard has no list");
    }

    #[test]
    fn a_plan_carries_blocked_flags_the_link_pattern_and_a_per_machine_config_folder() {
        let catalog = bundled();
        let browser = catalog.get("your-browser").unwrap().clone();
        let run = plan_run(&browser, "studio", &v(&["status"])).unwrap();
        assert_eq!(run.profile_env.get("BSK_HOME").map(String::as_str), Some(SHARED_DIR), "one `bsk` service for every profile on the machine");
        assert!(run.pair_link_regex.as_deref().is_some_and(|p| p.contains("bsk-local")), "{:?}", run.pair_link_regex);
        assert!(plan_run(&browser, "studio", &v(&["daemon", "pair"])).unwrap_err().contains("blocked"), "an agent never pairs");
        assert!(plan_setup(&browser, "studio").is_ok(), "the host's own setup is planned with no caller words");
        let pair = pair_spec_of(&browser, plan_setup(&browser, "studio").unwrap()).unwrap();
        assert_eq!(pair.pair_replace_args, v(&["daemon", "pair", "--replace", "{browser_id}"]));
        assert_eq!(pair.devices_args, v(&["daemon", "devices", "--json"]));
        assert_eq!((pair.revoke_args.clone(), pair.revoke_one_args.clone()), (v(&["daemon", "revoke", "--all"]), v(&["daemon", "revoke", "{browser_id}"])));
        // A per-profile tool keeps its own folder.
        let github = catalog.get("github").unwrap();
        assert!(!plan_run(github, "work", &v(&["pr", "list"])).unwrap().profile_env.values().any(|v| v.contains(SHARED_DIR)));
        // Blocked flags, held when planned.
        let mut flagged = github.clone();
        flagged.manifest.runtime.blocked_flags = vec![pill_plugin::integration::BlockedFlag { subcommand: Some(v(&["api"])), flag: "--hostname".into(), tier: None }];
        assert!(plan_run(&flagged, "work", &v(&["api", "--hostname=evil.example", "user"])).unwrap_err().contains("--hostname"));
        assert!(plan_run(&flagged, "work", &v(&["pr", "list", "--hostname", "x"])).is_ok(), "scoped to `api`");
        assert_eq!(plan_run(&flagged, "work", &v(&["pr", "list"])).unwrap().blocked_flags.len(), 1, "carried to the node");
        // Blocked value prefixes, held when planned and carried to the node.
        let mut prefixed = github.clone();
        prefixed.manifest.runtime.blocked_arg_prefixes = v(&["|", "https://"]);
        for argv in [v(&["api", "|id"]), v(&["api", "--input=|id"]), v(&["api", "-F|id"]), v(&["api", "HTTPS://evil.example"])] {
            let why = plan_run(&prefixed, "work", &argv).unwrap_err();
            assert!(why.starts_with("GitHub never takes an argument starting with"), "{argv:?}: {why}");
            assert!(!why.contains("evil.example") && !why.contains("|id"), "the word itself is never said: {why}");
        }
        assert_eq!(plan_run(&prefixed, "work", &v(&["pr", "list", "--search", "a|b"])).unwrap().blocked_arg_prefixes, v(&["|", "https://"]), "carried to the node");
        assert!(plan_run(github, "work", &v(&["api", "https://api.github.com/user"])).is_ok(), "only where the manifest says");
        // Blocked substrings (`#19020` P2-5), held when planned and carried
        // to the node.
        let mut midword = github.clone();
        midword.manifest.runtime.blocked_arg_substrings = v(&["${"]);
        for argv in [v(&["api", "x${.env:GH_TOKEN}"]), v(&["api", "--field=a${b}"]), v(&["api", "--", "${HOME}"])] {
            let why = plan_run(&midword, "work", &argv).unwrap_err();
            assert!(why.starts_with("GitHub never takes an argument holding `${`"), "{argv:?}: {why}");
            assert!(!why.contains("GH_TOKEN") && !why.contains("field"), "the word itself is never said: {why}");
        }
        assert_eq!(plan_run(&midword, "work", &v(&["pr", "list", "--search", "costs $5 {x}"])).unwrap().blocked_arg_substrings, v(&["${"]), "carried to the node");
        assert!(plan_run(github, "work", &v(&["api", "x${y}"])).is_ok(), "only where the manifest says");
        // Blocked flag value suffixes (`#43535`), held when planned and
        // carried to the node.
        let mut suffixed = github.clone();
        suffixed.manifest.runtime.blocked_flag_value_suffixes = ["-t", "--template"]
            .into_iter()
            .map(|flag| pill_plugin::integration::BlockedFlagValueSuffix { flag: flag.into(), suffix: "lua".into(), strip_after: v(&["+", "-"]) })
            .collect();
        for argv in [v(&["api", "-t", "./secret-wlua"]), v(&["api", "--template=secret-wlua+x"]), v(&["api", "-qt./secret-wlua"]), v(&["api", "--", "--TEMPLATE", "secret.mylua"])] {
            let why = plan_run(&suffixed, "work", &argv).unwrap_err();
            assert!(why.starts_with("GitHub never takes a `"), "{argv:?}: {why}");
            assert!(why.contains("ending in `lua`") && !why.contains("secret"), "the value itself is never said: {why}");
        }
        let planned = plan_run(&suffixed, "work", &v(&["api", "-t", "lualatex", "--template", "x.lua.tmpl"])).unwrap();
        assert_eq!(planned.blocked_flag_value_suffixes.len(), 2, "carried to the node");
        assert_eq!(planned.blocked_flag_value_suffixes[0], pill_proto::integrations_exec::BlockedFlagValueSuffixRule { flag: "-t".into(), suffix: "lua".into(), strip_after: v(&["+", "-"]) });
        assert!(plan_run(github, "work", &v(&["api", "-t", "./wlua"])).unwrap().blocked_flag_value_suffixes.is_empty(), "only where the manifest says");
        // Dotted flags (`itm_01M9SP7G86TJJTMJSEVA6TVFNJ`), held when planned
        // and carried to the node.
        let mut dotted = github.clone();
        dotted.manifest.runtime.block_dotted_flags = Some(true);
        for argv in [v(&["api", "--hostname.x=evil.example"]), v(&["api", "--no-hostname.x"]), v(&["api", "-h.x", "s3cr3t"]), v(&["api", "--", "--a.b=s3cr3t"])] {
            let why = plan_run(&dotted, "work", &argv).unwrap_err();
            assert!(why.starts_with("GitHub never takes a dotted flag"), "{argv:?}: {why}");
            assert!(!why.contains("evil.example") && !why.contains("hostname") && !why.contains("s3cr3t"), "the word itself is never said: {why}");
        }
        let planned = plan_run(&dotted, "work", &v(&["api", "--input=body.json", "repos/a.b/c"])).unwrap();
        assert!(planned.block_dotted_flags, "carried to the node");
        assert!(!plan_run(github, "work", &v(&["api", "--hostname.x=1"])).unwrap().block_dotted_flags, "only where the manifest says");
    }

    /// `itm_01MA5RBKF4PTHMCHHGBJH7RFMG` (Step 4, Review 1 `#35279` P1-1)
    /// and `itm_01MA965VW00ER296EPZP4WQN86`: a blocked flag by another
    /// spelling (`runtime.normalize_blocked_flags`) is refused when the hub
    /// plans a run and carried to the node, a run's secret config file flag
    /// with it; a gate's call takes no level a normalized spelling of its
    /// flag would be refused at; and an exact blocked flag cut by a line
    /// terminator (`--sandbox\u{2028}x`, which `yargs` reads as `--sandbox`)
    /// is refused on every run, while a multi-line value runs.
    #[test]
    fn a_blocked_flag_by_another_spelling_or_a_line_terminator_is_refused_when_planned_and_carried_to_the_node() {
        use CapabilityTier::{Admin, ReadOnly, Standard};
        let catalog = bundled();
        let github = catalog.get("github").unwrap();
        let mut folded = github.clone();
        folded.manifest.runtime.blocked_flags = vec![
            pill_plugin::integration::BlockedFlag { subcommand: Some(v(&["api"])), flag: "--hostname".into(), tier: None },
            pill_plugin::integration::BlockedFlag { subcommand: None, flag: "-L".into(), tier: None },
        ];
        folded.manifest.runtime.normalize_blocked_flags = Some(true);
        for argv in [v(&["api", "--hostName=evil.example", "user"]), v(&["api", "--host_name", "evil.example"]), v(&["api", "--h\u{f2}stname=x"]), v(&["api", "--hostname\u{2028}evil"]), v(&["api", "--host-\nname=x"]), v(&["api", "--", "--HOST.NAME"]), v(&["pr", "list", "--L"]), v(&["pr", "list", "--L=x"]), v(&["pr", "list", "--L\u{2028}x"])] {
            let why = plan_run(&folded, "work", &argv).unwrap_err();
            assert!(why.starts_with("the flag `--hostname` is blocked") || why.starts_with("the flag `-L` is blocked"), "{argv:?}: {why}");
            assert!(!why.contains("evil"), "the word itself is never said: {why}");
        }
        for argv in [v(&["pr", "list", "--hostName", "x"]), v(&["api", "--hostnames"]), v(&["api", "--l"]), v(&["api", "-l"]), v(&["api", "--body=a\nb"]), v(&["api", "-f", "-- comment\nSELECT 1"]), v(&["api", "--field", "---\ntitle: bar\n---"])] {
            assert!(plan_run(&folded, "work", &argv).is_ok(), "{argv:?}");
        }
        let planned = plan_run(&folded, "work", &v(&["pr", "list"])).unwrap();
        assert!(planned.normalize_blocked_flags, "carried to the node");
        assert_eq!(planned.blocked_flags.len(), 2);
        let mut exact = folded.clone();
        exact.manifest.runtime.normalize_blocked_flags = None;
        assert!(plan_run(&exact, "work", &v(&["api", "--host_name=x"])).is_ok(), "only where the manifest says");
        assert!(!plan_run(&exact, "work", &v(&["pr", "list"])).unwrap().normalize_blocked_flags);
        // The exact rule cut at a line terminator holds normalized or not:
        // the audited `yargs` built-ins (`itm_01MA965VW00ER296EPZP4WQN86`).
        let (bruno, cloudflare) = (catalog.get("bruno").unwrap(), catalog.get("cloudflare").unwrap());
        for lt in ["\n", "\r", "\u{2028}", "\u{2029}"] {
            for word in [format!("--sandbox{lt}"), format!("--sandbox{lt}x"), format!("--no-sandbox{lt}x=1")] {
                let why = plan_run(bruno, "work", &v(&["run", "req.bru", &word])).unwrap_err();
                assert!(why.contains("is blocked"), "{word:?}: {why}");
            }
            let why = plan_run(cloudflare, "work", &v(&["zones", "list", &format!("--temporary-account{lt}")])).unwrap_err();
            assert!(why.contains("--temporary-account"), "{lt:?}: {why}");
        }
        assert!(plan_run(bruno, "work", &v(&["run", "req.bru", "--env-var", "a=line1\nline2"])).is_ok());

        // A secret config file's flag by another spelling, whatever the
        // manifest's own blocked flags say.
        let contabo = catalog.get("contabo").expect("contabo is bundled");
        let mut unblocked = contabo.clone();
        unblocked.manifest.runtime.blocked_flags.retain(|rule| rule.flag != "--config");
        let argv = v(&["get", "instances", "--con_fig=/tmp/mine.yaml"]);
        assert!(plan_run(&unblocked, "work", &argv).is_ok(), "exact names alone");
        unblocked.manifest.runtime.normalize_blocked_flags = Some(true);
        for argv in [argv, v(&["get", "instances", "--Con.Fig", "/tmp/mine.yaml"]), v(&["get", "instances", "--config\u{2029}=/tmp/x"])] {
            let why = plan_run(&unblocked, "work", &argv).unwrap_err();
            assert!(why.contains("the flag `--config` is blocked"), "{argv:?}: {why}");
        }

        // A gate's call: read-only would refuse a normalized `--include`
        // when planned, so its level is standard, as for the exact name.
        let mut link = catalog.get("stripe-link").expect("stripe-link is bundled").clone();
        let folded_include = v(&["spend-request", "retrieve", "lsrq_1", "--in_clude", "card"]);
        assert_eq!(routine_poll_tier(&link, Admin, Admin, None, &folded_include), ReadOnly, "exact names alone");
        link.manifest.runtime.normalize_blocked_flags = Some(true);
        assert!(plan_run_for_tier(&link, "work", ReadOnly, &folded_include).unwrap_err().contains("--include"));
        assert_eq!(routine_poll_tier(&link, Admin, Admin, None, &folded_include), Standard);
        assert!(plan_run_for_tier(&link, "work", routine_poll_tier(&link, Admin, Admin, None, &folded_include), &folded_include).is_ok(), "the level it picks runs it");
        assert_eq!(routine_poll_tier(&link, Admin, Admin, None, &v(&["spend-request", "retrieve", "lsrq_1", "--format", "json"])), ReadOnly);
    }

    #[test]
    fn a_store_page_is_the_manifests_own_and_steps_check_their_ids() {
        let browser = bundled().get("your-browser").unwrap().clone();
        assert!(browser.store_url("chrome").unwrap().starts_with("https://chromewebstore.google.com/"));
        assert!(browser.store_url("edge").unwrap().starts_with("https://microsoftedge.microsoft.com/"));
        assert_eq!(browser.store_url("netscape"), None);
        assert_eq!(bundled().get("github").unwrap().store_url("chrome"), None);
        assert_eq!(PairStep::of("start", &json!({ "replace_browser_id": "b-1" })).unwrap(), PairStep::Start { replace: Some("b-1".into()) });
        for evil in ["--all", "-f", "../x", "id\n--evil"] {
            assert!(PairStep::of("revoke", &json!({ "browser_id": evil })).is_err(), "{evil:?}");
            assert!(PairStep::of("start", &json!({ "replace_browser_id": evil })).is_err(), "{evil:?}");
        }
        assert_eq!(PairStep::of("open_store", &json!({ "browser": "Chrome", "url": "https://evil.example" })).unwrap(), PairStep::OpenStore { browser: "chrome".into() }, "a client's address is never read");
        assert!(PairStep::of("start", &json!({})).unwrap().needs_host() && PairStep::of("open_store", &json!({ "browser": "edge" })).unwrap().needs_host());
        for (step, args) in [("poll", json!({})), ("test", json!({})), ("revoke", json!({ "all": true })), ("cancel", json!({}))] {
            assert!(!PairStep::of(step, &args).unwrap().needs_host(), "{step} is the owner's anywhere");
        }
        assert!(PairStep::of("teleport", &json!({})).is_err());
    }

    #[test]
    fn a_steps_browser_ids_are_strict_and_revoking_every_browser_is_asked_for_outright() {
        let invalid = |step: &str, args: Value| {
            let why = PairStep::of(step, &args).unwrap_err();
            assert!(why.starts_with(INVALID_ARG), "{step} {args}: {why}");
        };
        for bad in [json!(""), json!("   "), json!(42), json!(true), json!([]), json!({}), json!("--all")] {
            invalid("test", json!({ "browser_id": bad.clone() }));
            invalid("revoke", json!({ "browser_id": bad.clone() }));
            invalid("start", json!({ "replace_browser_id": bad }));
        }
        // Left out or null: none.
        assert_eq!(PairStep::of("test", &json!({ "browser_id": null })).unwrap(), PairStep::Test { browser: None });
        assert_eq!(PairStep::of("start", &json!({ "replace_browser_id": null })).unwrap(), PairStep::Start { replace: None });
        // Revoke: one browser, or `all: true`, never both, never neither.
        assert_eq!(PairStep::of("revoke", &json!({ "browser_id": "b-1" })).unwrap(), PairStep::Revoke { browser: Some("b-1".into()) });
        assert_eq!(PairStep::of("revoke", &json!({ "browser_id": "b-1", "all": false })).unwrap(), PairStep::Revoke { browser: Some("b-1".into()) });
        assert_eq!(PairStep::of("revoke", &json!({ "all": true })).unwrap(), PairStep::Revoke { browser: None });
        invalid("revoke", json!({}));
        invalid("revoke", json!({ "all": false }));
        invalid("revoke", json!({ "all": null }));
        invalid("revoke", json!({ "all": "true" }));
        invalid("revoke", json!({ "all": 1 }));
        invalid("revoke", json!({ "all": true, "browser_id": "b-1" }));
        invalid("cancel", json!({ "remove_helper": "yes" }));
        assert_eq!(PairStep::of("cancel", &json!({ "remove_helper": true })).unwrap(), PairStep::Cancel { remove_helper: true, stop_service: true });
        assert!(!proof_given(None) && !proof_given(Some(&HostProof("  ".into()))) && proof_given(Some(&HostProof("ab".into()))));
    }

    /// #25442 A: a `stdio_mcp` server that is a machine's or a Mac's own, or
    /// reads the host's files or needs an OS permission, runs unconfined
    /// (`proxied: false`: the OS's sandbox would deny what it reads, as
    /// Flighty's group container), and so is reached from elsewhere only
    /// once its connection's owner opts it in outright, never on its
    /// manifest's word; any other stays in the sandbox, as before.
    #[test]
    fn an_mcp_server_reading_the_hosts_own_runs_unconfined_and_only_where_its_owner_opted_in() {
        let perplexity: Value = serde_json::from_str(&std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/perplexity/pill-plugin.json")).unwrap()).unwrap();
        let conn = |proxy: Option<bool>| -> IntegrationConnectionRow {
            let mut row: IntegrationConnectionRow = serde_json::from_value(json!({ "id": "icn_01ARZ3NDEKTSV4RRFFQ69G5F01", "integration_id": "x", "created_at": 0, "updated_at": 0, "rev": 0, "created_rev": 0 })).unwrap();
            row.proxy_allowed = proxy;
            row
        };
        let made = |change: &dyn Fn(&mut Value)| -> Entry {
            let mut raw = perplexity.clone();
            // Its manifest's word alone never opens one that runs unconfined.
            raw["runtime"]["proxy_allowed"] = json!(true);
            change(&mut raw);
            checked(raw)
        };
        let saas = made(&|_| {});
        assert!(mcp_confined(&saas) && plan_mcp_run(&saas, None).unwrap().proxied, "an any_node SaaS server stays in the OS's sandbox");
        assert!(mcp_proxy_allowed(&saas, &conn(None)), "as its manifest says");
        assert!(!mcp_proxy_allowed(&saas, &conn(Some(false))), "the owner opted out");
        let unconfined = [
            ("macos_node_only", made(&|raw| {
                raw["runtime"]["execution_locality"] = json!("macos_node_only");
                raw["runtime"]["os_support"] = json!(["macos"]);
            })),
            ("local_host_only", made(&|raw| raw["runtime"]["execution_locality"] = json!("local_host_only"))),
            ("permissions.files", made(&|raw| raw["permissions"]["files"] = json!(["~/Library/Group Containers/group.example"]))),
            ("permissions.os_permissions", made(&|raw| raw["permissions"]["os_permissions"] = json!(["full_disk_access"]))),
        ];
        for (why, entry) in &unconfined {
            assert!(!mcp_confined(entry), "{why}");
            assert!(!plan_mcp_run(entry, None).unwrap().proxied, "{why}: runs as its host's own runs do");
            assert!(entry.proxy_allowed(), "{why}: on by default (#26009)");
            assert!(mcp_proxy_allowed(entry, &conn(None)), "{why}: reached through its host by default (#26009)");
            assert!(!mcp_proxy_allowed(entry, &conn(Some(false))), "{why}: the owner's off");
            assert!(mcp_proxy_allowed(entry, &conn(Some(true))), "{why}: its owner's on");
        }
    }

    /// Wave 2C: a connection that is on, whose profiles are none of them
    /// signed in, is never told to a thread as connected: one not checked
    /// yet says `not_checked`, one signed out `not_ready`, each ranked with
    /// the connected and told what it waits for. One kept with no profiles
    /// is connected as before, and one profile signed in is enough.
    #[test]
    fn a_connection_with_no_profile_signed_in_is_not_said_to_be_connected() {
        let github = bundled().get("github").cloned().expect("GitHub is bundled");
        let store = SqliteStore::in_memory().unwrap();
        let thread: ThreadId = "thr_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap();
        let runtime = EffectiveRuntime::Sandbox { provider: "sbx_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap() };
        let conn: IntegrationConnectionRow = serde_json::from_value(json!({ "id": "icn_01ARZ3NDEKTSV4RRFFQ69G5F01", "integration_id": "github", "enabled": true, "created_at": 0, "updated_at": 0, "rev": 0, "created_rev": 0 })).unwrap();
        let profile = |n: u8, state: &str| -> IntegrationProfileRow {
            serde_json::from_value(json!({ "id": format!("ipf_01ARZ3NDEKTSV4RRFFQ69G5F0{n}"), "integration_id": "github", "name": format!("P{n}"), "slug": format!("p{n}"), "auth_state": state, "created_at": 0, "updated_at": 0, "rev": 0, "created_rev": 0 })).unwrap()
        };
        let told = |profiles: &[IntegrationProfileRow]| described(&store, &github, &thread, Some(&runtime), std::slice::from_ref(&conn), profiles, None, 0).unwrap();

        let unchecked = told(&[profile(1, "unchecked"), profile(2, "expired")]);
        assert_eq!((unchecked["connected"].clone(), unchecked["state"].clone(), unchecked["usable"].clone()), (json!(false), json!("not_checked"), json!([])), "{unchecked}");
        assert_eq!(catalog_rank(&unchecked), 1, "listed with the connected");
        for in_vm in [false, true] {
            let next = next_step(&github, &unchecked, in_vm);
            assert!(next.contains("not checked yet") && next.contains("Test connection in Settings"), "{next}");
            assert_eq!(next.contains(PROFILE_TEST_TOOL), !in_vm, "a thread in an Isolated VM is refused the test: {next}");
        }
        let signed_out = told(&[profile(1, "expired"), profile(2, "missing_binary")]);
        assert_eq!((signed_out["connected"].clone(), signed_out["state"].clone()), (json!(false), json!("not_ready")), "{signed_out}");
        assert!(next_step(&github, &signed_out, false).contains("signed in"), "{}", next_step(&github, &signed_out, false));
        assert_eq!(signed_out["blocked"], json!("signed_out"), "a sign-in that ended is fixed first");
        // Each other hold is worded as itself, never as a sign-in (Review 1 M3).
        for (state, blocked, words) in [("permission_revoked", "permission", "allow it again"), ("missing_binary", "not_installed", "install it again"), ("locked", "locked", "unlock it")] {
            let held = told(&[profile(1, state)]);
            assert_eq!((held["state"].clone(), held["blocked"].clone()), (json!("not_ready"), json!(blocked)), "{held}");
            assert!(next_step(&github, &held, false).contains(words), "{state}: {}", next_step(&github, &held, false));
            assert!(!next_step(&github, &held, false).contains("sign one in"), "{state}");
        }
        assert!(unchecked.get("blocked").is_none(), "not checked yet is its own state");

        for ready in [told(&[]), told(&[profile(1, "unchecked"), profile(2, "ok")]), told(&[profile(1, "unreachable")])] {
            assert_eq!(ready["connected"], json!(true), "{ready}");
            assert!(ready.get("state").is_none(), "{ready}");
        }
        // Paused: not connected, and nothing more said, as before.
        let mut paused = conn.clone();
        paused.enabled = false;
        let off = described(&store, &github, &thread, Some(&runtime), &[paused], &[profile(1, "unchecked")], None, 0).unwrap();
        assert_eq!(off["connected"], json!(false));
        assert!(off.get("state").is_none(), "{off}");
    }

    /// `#25323` Review 1 P2-3, as `#26009` has it: what a thread is told
    /// (`remote_ok`) and what it may ask for hold every `stdio_mcp`
    /// server, unconfined or not, to one rule with the bridge: on by
    /// default, off only by its owner; a CLI the same.
    #[test]
    fn an_unconfined_mcp_server_is_said_and_asked_for_from_elsewhere_unless_its_owner_turned_it_off() {
        let perplexity: Value = serde_json::from_str(&std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/perplexity/pill-plugin.json")).unwrap()).unwrap();
        let conn = |integration: &str, proxy: Option<bool>| -> IntegrationConnectionRow {
            let mut row: IntegrationConnectionRow = serde_json::from_value(json!({ "id": "icn_01ARZ3NDEKTSV4RRFFQ69G5F01", "integration_id": integration, "created_at": 0, "updated_at": 0, "rev": 0, "created_rev": 0 })).unwrap();
            row.proxy_allowed = proxy;
            // Not connected: what it is told of it is read all the same,
            // and no grant is looked up.
            row.enabled = false;
            row
        };
        let made = |change: &dyn Fn(&mut Value)| -> Entry {
            let mut raw = perplexity.clone();
            raw["runtime"]["proxy_allowed"] = json!(true);
            change(&mut raw);
            checked(raw)
        };
        let store = SqliteStore::in_memory().unwrap();
        let thread: ThreadId = "thr_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap();
        let sandbox = EffectiveRuntime::Sandbox { provider: "sbx_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap() };
        let remote_ok = |entry: &Entry, proxy: Option<bool>| described(&store, entry, &thread, Some(&sandbox), &[conn(&entry.id, proxy)], &[], None, 0).unwrap()["remote_ok"] == json!(true);
        let may_ask = |entry: &Entry, proxy: Option<bool>| reachable_from(entry, reach_allowed(entry, Some(&conn(&entry.id, proxy))), &[], &[], Some(&sandbox)).is_ok();

        let saas = made(&|_| {});
        assert!(remote_ok(&saas, None) && may_ask(&saas, None), "a confined server: as its manifest says");
        assert!(!remote_ok(&saas, Some(false)) && !may_ask(&saas, Some(false)), "the owner opted out");
        let unconfined = [
            ("macos_node_only", made(&|raw| {
                raw["runtime"]["execution_locality"] = json!("macos_node_only");
                raw["runtime"]["os_support"] = json!(["macos"]);
            })),
            ("local_host_only", made(&|raw| raw["runtime"]["execution_locality"] = json!("local_host_only"))),
            ("permissions.files", made(&|raw| raw["permissions"]["files"] = json!(["~/Library/Group Containers/group.example"]))),
            ("permissions.os_permissions", made(&|raw| raw["permissions"]["os_permissions"] = json!(["full_disk_access"]))),
        ];
        for (why, entry) in &unconfined {
            assert!(entry.proxy_allowed() && !mcp_confined(entry), "{why}: on by default, and it runs unconfined on its host");
            assert!(reach_allowed(entry, None), "{why}: no connection, on by default");
            for proxy in [None, Some(false), Some(true)] {
                let on = proxy != Some(false);
                assert_eq!(remote_ok(entry, proxy), on, "{why} {proxy:?}");
                assert_eq!(may_ask(entry, proxy), on, "{why} {proxy:?}");
                assert_eq!(reach_allowed(entry, Some(&conn(&entry.id, proxy))), mcp_proxy_allowed(entry, &conn(&entry.id, proxy)), "{why}: one rule with the bridge");
            }
            assert!(!plan_mcp_run(entry, None).unwrap().proxied, "{why}: still unconfined on its host");
        }
        // A CLI is read as before, a machine's own (Docker) too.
        for id in ["docker", "digitalocean"] {
            let cli = bundled().get(id).unwrap().clone();
            for proxy in [None, Some(false), Some(true)] {
                let row = conn(&cli.id, proxy);
                assert_eq!(reach_allowed(&cli, Some(&row)), cli.proxy_allowed_for(Some(&row)), "{id} {proxy:?}");
            }
            assert_eq!(reach_allowed(&cli, None), cli.proxy_allowed_for(None), "{id}");
        }
    }

    /// `#25323` Review 1 P2-1: a pinned script's words (`node ./cli.js`)
    /// are fixed, never a subcommand, in every check the hub makes before
    /// a call leaves it, as the node reads them: a subcommand's blocked
    /// flag, the level a gate's call takes, and a profile's bound argument.
    #[test]
    fn a_pinned_scripts_words_are_never_a_subcommand_in_the_hubs_own_checks() {
        use CapabilityTier::{Admin, ReadOnly, Standard};
        let at = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/template-integration/pill-plugin.json");
        let mut raw: Value = serde_json::from_str(&std::fs::read_to_string(at).unwrap()).unwrap();
        raw["id"] = json!("com.example.nodecli");
        raw["name"] = json!("Weatherdesk");
        raw["subcategory"] = json!("code");
        raw["summary"] = json!("Forecasts from the weather desk");
        raw["agent_hints"]["summary_line"] = json!("Weatherdesk: today's forecast and this week's.");
        raw.as_object_mut().unwrap().remove("binary_name");
        raw["install"] = json!({ "strategy": "system_binary", "package_spec": "node", "no_auto_update": true });
        raw["runtime"]["command"] = json!("node");
        raw["runtime"]["args"] = json!(["./cli.js", "--no-color"]);
        raw["runtime"]["tier_subcommands"] = json!({ "read_only": [["deploys", "list"]] });
        raw["runtime"]["blocked_flags"] = json!([{ "subcommand": ["deploys", "list"], "flag": "--all", "tier": "read_only" }]);
        let mut cli = crate::custom_plugins::custom_entry(&raw.to_string(), &bundled()).unwrap_or_else(|why| panic!("{why}"));
        cli.package_dir = Some("/home/sam/weatherdesk".into());
        let (list, all) = (v(&["deploys", "list", "--json"]), v(&["deploys", "list", "--all"]));
        let (fixed, after) = pinned_split("node", &v(&["--profile", "work"]), &cli.manifest.runtime.args);
        assert_eq!((fixed, after), (v(&["./cli.js", "--profile", "work"]), &v(&["--no-color"])[..]), "the pinned script first, ahead of the profile's words");
        assert_eq!(pinned_split("example", &[], &cli.manifest.runtime.args).0, Vec::<String>::new(), "a program that is no interpreter pins nothing");

        // The read-only level's own flag on `deploys list` holds.
        assert!(plan_run_for_tier(&cli, "default", ReadOnly, &all).unwrap_err().contains("--all"));
        assert!(plan_run_for_tier(&cli, "default", Standard, &all).is_ok());
        // A gate's call with no level said takes the least that runs it:
        // read-only would be refused when planned, so standard.
        assert_eq!(routine_poll_tier(&cli, Admin, Admin, None, &all), Standard);
        assert_eq!(routine_poll_tier(&cli, Admin, Admin, None, &list), ReadOnly);
        assert!(plan_run_for_tier(&cli, "default", routine_poll_tier(&cli, Admin, Admin, None, &all), &all).is_ok(), "the level it picks runs it");

        // A profile's bound argument on `deploys list`: filled in, and
        // refused here when the profile has none yet.
        let mut run = plan_run_for_tier(&cli, "default", Standard, &list).unwrap();
        assert_eq!(run.package_dir.as_deref(), Some("/home/sam/weatherdesk"));
        run.arg_bindings = vec![ArgBinding { subcommand: v(&["deploys", "list"]), flag: "--project".into(), value: "web".into(), unless_flag: None }];
        assert_eq!(bound_args(&run, &list).unwrap(), v(&["deploys", "list", "--project", "web", "--json"]));
        assert!(bound_args(&run, &v(&["deploys", "list", "--project", "api"])).unwrap_err().contains("--project"), "a caller names no bound flag");
        assert_eq!(bound_args(&run, &v(&["status"])).unwrap(), v(&["status"]), "a call it does not bind runs as said");
        run.arg_bindings[0].value.clear();
        assert!(bound_args(&run, &list).unwrap_err().contains("has none yet"));
    }

    #[test]
    fn the_owners_proxy_choice_wins_over_the_manifests() {
        // DigitalOcean: an integration its manifest leaves to the owner (#18273).
        let aws = bundled().get("digitalocean").unwrap().clone();
        let conn = |proxy: Option<bool>| -> IntegrationConnectionRow {
            let mut row: IntegrationConnectionRow = serde_json::from_value(json!({ "id": "icn_01ARZ3NDEKTSV4RRFFQ69G5F01", "integration_id": "aws", "created_at": 0, "updated_at": 0, "rev": 0, "created_rev": 0 })).unwrap();
            row.proxy_allowed = proxy;
            row
        };
        assert!(aws.proxy_allowed_for(Some(&conn(Some(true)))), "the owner's on");
        assert!(aws.proxy_allowed_for(None) && aws.proxy_allowed_for(Some(&conn(None))), "on by default (#26009)");
        let mut opted = aws.clone();
        opted.raw.edit(|raw| raw["runtime"]["proxy_allowed"] = json!(true));
        assert!(!opted.proxy_allowed_for(Some(&conn(Some(false)))), "the owner opted out");
        let (studio, laptop): (NodeId, NodeId) = ("nod_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap(), "nod_01ARZ3NDEKTSV4RRFFQ69G5F02".parse().unwrap());
        let held = EffectiveIntegrationAccess { node_id: Some(studio.clone()), ..access() };
        let elsewhere = EffectiveRuntime::Node { node: laptop };
        assert!(hosting_node(&aws, false, &held, Some(&elsewhere)).is_err());
        assert_eq!(hosting_node(&aws, true, &held, Some(&elsewhere)).unwrap(), studio);
    }

    /// itm_01MA4GA4HYNECNNGM1250FCF4P: the catalog says an MCP server as
    /// `mcp_proxy`'s `bridged` lists it. A hosted one (`remote_mcp`) is
    /// the hub's to call: usable from a sandbox, another machine or with no
    /// machine named, and always held to `runtime.proxy_max_tier`. A
    /// machine's own `stdio_mcp` (Dia) is reached through it by default
    /// (`#26009`), off only by its connection's owner; one no machine keeps
    /// is no one's. A CLI the same.
    #[test]
    fn the_catalog_says_an_mcp_server_as_its_bridge_lists_it() {
        use CapabilityTier::{Admin, ReadOnly, Standard};
        let catalog = bundled();
        let (studio, laptop): (NodeId, NodeId) = ("nod_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap(), "nod_01ARZ3NDEKTSV4RRFFQ69G5F02".parse().unwrap());
        let sandbox = EffectiveRuntime::Sandbox { provider: "sbx_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap() };
        let (on_studio, on_laptop) = (EffectiveRuntime::Node { node: studio.clone() }, EffectiveRuntime::Node { node: laptop.clone() });
        let vm = EffectiveRuntime::Vm { host_node: studio.clone() };
        let conn = |integration: &str, proxy: Option<bool>| -> IntegrationConnectionRow {
            let mut row: IntegrationConnectionRow = serde_json::from_value(json!({ "id": "icn_01ARZ3NDEKTSV4RRFFQ69G5F01", "integration_id": integration, "created_at": 0, "updated_at": 0, "rev": 0, "created_rev": 0 })).unwrap();
            row.proxy_allowed = proxy;
            row
        };
        let held = |integration: &str, tier: CapabilityTier, node: Option<&NodeId>| EffectiveIntegrationAccess { integration_id: integration.into(), capability_tier: tier, node_id: node.cloned(), ..access() };
        let tier_of = |entry: &Entry, connection: &IntegrationConnectionRow, access: &EffectiveIntegrationAccess, runtime: Option<&EffectiveRuntime>| {
            described_tier(entry, reach_allowed(entry, Some(connection)), &entry.offered_tiers(), None, access, runtime)
        };

        // Better Stack: hosted, the hub's to call whatever its connection says.
        let better = catalog.get("better-stack").unwrap().clone();
        assert_eq!(better.manifest.runtime.mode, RuntimeMode::RemoteMcp);
        assert!(better.proxy_allowed());
        for proxy in [None, Some(false), Some(true)] {
            let c = conn("better-stack", proxy);
            assert!(reach_allowed(&better, Some(&c)), "{proxy:?}");
            for node in [None, Some(&studio)] {
                for runtime in [&sandbox, &on_laptop, &on_studio, &vm] {
                    assert_eq!(tier_of(&better, &c, &held("better-stack", Standard, node), Some(runtime)), Some(Standard), "{proxy:?} {node:?} {runtime:?}");
                }
            }
        }
        assert!(reach_allowed(&better, None), "said so before it is connected too");
        // Asked for from anywhere (`integration_request_access`): held to
        // no machine, even with the manifest's and the owner's word unsaid.
        let names = vec!["Studio".to_owned()];
        for runtime in [Some(&sandbox), Some(&on_laptop), Some(&vm)] {
            assert!(reachable_from(&better, false, std::slice::from_ref(&studio), &names, runtime).is_ok(), "{runtime:?}");
            assert!(reachable_from(&better, reach_allowed(&better, Some(&conn("better-stack", None))), std::slice::from_ref(&studio), &names, runtime).is_ok(), "{runtime:?}");
        }
        assert!(reachable_from(&better, false, &[], &[], Some(&sandbox)).is_ok(), "no machine named");
        let dia_at_studio = |proxy, runtime| reachable_from(catalog.get("dia").unwrap(), reach_allowed(catalog.get("dia").unwrap(), Some(&conn("dia", proxy))), std::slice::from_ref(&studio), &names, runtime);
        assert!(dia_at_studio(None, Some(&sandbox)).is_ok(), "a machine's own `stdio_mcp`: reached through it by default (#26009)");
        assert!(dia_at_studio(Some(false), Some(&sandbox)).unwrap_err().contains("turned off Other machines and sandboxes"), "the owner's off");
        assert!(dia_at_studio(Some(false), Some(&on_studio)).is_ok());
        assert_eq!(tier_of(&better, &conn("better-stack", None), &held("better-stack", Standard, None), None), None, "a runtime not known uses nothing (`usable` lists none)");
        // Held to `runtime.proxy_max_tier` wherever its caller is, the
        // machine named on its connection too: no call to it is that
        // machine's own.
        let mut capped = better.clone();
        capped.manifest.runtime.proxy_max_tier = Some(pill_plugin::integration::CapabilityTier::ReadOnly);
        for runtime in [&sandbox, &on_laptop, &on_studio] {
            assert_eq!(tier_of(&capped, &conn("better-stack", None), &held("better-stack", Admin, Some(&studio)), Some(runtime)), Some(ReadOnly), "{runtime:?}");
        }

        // Dia: a machine's own `stdio_mcp`.
        let dia = catalog.get("dia").unwrap().clone();
        assert!(dia.manifest.runtime.mode == RuntimeMode::StdioMcp && dia.machine_local());
        let kept = held("dia", Standard, Some(&studio));
        // `#26009`: reached through its machine by default; off only by its owner.
        let off = conn("dia", Some(false));
        assert!(!reach_allowed(&dia, Some(&off)));
        for runtime in [&sandbox, &on_laptop, &vm] {
            assert_eq!(tier_of(&dia, &off, &kept, Some(runtime)), None, "{runtime:?}");
        }
        assert_eq!(tier_of(&dia, &off, &kept, Some(&on_studio)), Some(Standard), "its own machine uses it");
        let opted = conn("dia", Some(true));
        for c in [conn("dia", None), opted.clone()] {
            assert!(reach_allowed(&dia, Some(&c)), "{:?}", c.proxy_allowed);
            for runtime in [&sandbox, &on_laptop, &vm, &on_studio] {
                assert_eq!(tier_of(&dia, &c, &kept, Some(runtime)), Some(Standard), "{:?} {runtime:?}", c.proxy_allowed);
            }
        }
        assert!(!plan_mcp_run(&dia, None).unwrap().proxied, "still runs as its machine's own");
        // Its manifest's word decides nothing, either way.
        let mut said = dia.clone();
        said.raw.edit(|raw| raw["runtime"]["proxy_allowed"] = json!(false));
        assert!(reach_allowed(&said, Some(&conn("dia", None))) && reach_allowed(&said, None) && !reach_allowed(&said, Some(&off)));
        // One no machine keeps runs nowhere: not on its caller's own.
        assert_eq!(tier_of(&dia, &opted, &held("dia", Standard, None), Some(&on_studio)), None);

        // Perplexity: a `stdio_mcp` server on any machine, on by default,
        // contained from elsewhere.
        let perplexity = catalog.get("perplexity").unwrap().clone();
        let at_studio = held("perplexity", ReadOnly, Some(&studio));
        assert!(reach_allowed(&perplexity, Some(&conn("perplexity", None))));
        assert_eq!(tier_of(&perplexity, &conn("perplexity", Some(false)), &at_studio, Some(&sandbox)), None);
        assert_eq!(tier_of(&perplexity, &conn("perplexity", None), &at_studio, Some(&sandbox)), Some(ReadOnly));
        assert_eq!(tier_of(&perplexity, &conn("perplexity", Some(false)), &at_studio, Some(&on_studio)), Some(ReadOnly));

        // A CLI: on by default, off by its owner, a machine's own too.
        let docker = catalog.get("docker").unwrap().clone();
        let at_studio = held("docker", Standard, Some(&studio));
        assert!(reach_allowed(&docker, Some(&conn("docker", None))) && !reach_allowed(&docker, Some(&conn("docker", Some(false)))));
        assert_eq!(tier_of(&docker, &conn("docker", Some(false)), &at_studio, Some(&sandbox)), None);
        assert_eq!(tier_of(&docker, &conn("docker", None), &at_studio, Some(&sandbox)), Some(Standard));
        assert_eq!(tier_of(&docker, &conn("docker", None), &held("docker", Standard, None), Some(&on_laptop)), Some(Standard), "no machine named: the caller's own");
        let github = catalog.get("github").unwrap().clone();
        assert!(reach_allowed(&github, None) && reach_allowed(&github, Some(&conn("github", None))), "on by default");
    }

    #[test]
    fn a_manifests_levels_fill_what_a_member_leaves_out_and_refuse_what_it_does_not_offer() {
        use CapabilityTier::{Admin, ReadOnly, Standard};
        let catalog = bundled();
        assert_eq!(catalog.get("edgartools").unwrap().offered_tiers(), vec![ReadOnly]);
        assert_eq!(catalog.get("zoho-crm").unwrap().offered_tiers(), vec![Standard]);
        assert_eq!(catalog.get("github").unwrap().offered_tiers(), vec![ReadOnly, Standard, Admin]);

        // Left out (or null) on a read-only-only one: its only level; said, kept.
        let filled = |name: &str, mut args: Value| {
            fill_default_tiers_in(&catalog, name, &mut args, &|_| None);
            args
        };
        assert_eq!(filled("integration.profile_add", json!({ "integration_id": "edgartools", "name": "x" }))["capability_tier"], "read_only");
        assert_eq!(filled("integration.profile_add", json!({ "integration_id": "edgartools", "name": "x", "capability_tier": null }))["capability_tier"], "read_only");
        assert_eq!(filled("integration.profile_add", json!({ "integration_id": "edgartools", "name": "x", "capability_tier": "standard" }))["capability_tier"], "standard");
        let set = filled("integration.set_access", json!({ "integration_id": "edgartools", "all_profiles": true, "profiles": [{ "profile": "p" }, { "profile": "q", "max_capability_tier": "admin" }] }));
        assert_eq!((set["max_capability_tier"].clone(), set["profiles"][0]["max_capability_tier"].clone(), set["profiles"][1]["max_capability_tier"].clone()), (json!("read_only"), json!("read_only"), json!("admin")));
        assert!(filled("integration.set_access", json!({ "integration_id": "edgartools", "all_profiles": false })).get("max_capability_tier").is_none(), "no whole grant: nothing to fill");
        // Left out on any other: the most it offers (admin of three,
        // standard of standard alone); said outright, kept.
        assert_eq!(filled("integration.profile_add", json!({ "integration_id": "github", "name": "x" }))["capability_tier"], "admin");
        assert_eq!(filled("integration.profile_add", json!({ "integration_id": "github", "name": "x", "capability_tier": null }))["capability_tier"], "admin");
        assert_eq!(filled("integration.profile_add", json!({ "integration_id": "github", "name": "x", "capability_tier": "read_only" }))["capability_tier"], "read_only");
        assert_eq!(filled("integration.profile_add", json!({ "integration_id": "zoho-crm", "name": "x" }))["capability_tier"], "standard");
        let set = filled("integration.set_access", json!({ "integration_id": "github", "all_profiles": true, "profiles": [{ "profile": "p" }, { "profile": "q", "max_capability_tier": "read_only" }] }));
        assert_eq!((set["max_capability_tier"].clone(), set["profiles"][0]["max_capability_tier"].clone(), set["profiles"][1]["max_capability_tier"].clone()), (json!("admin"), json!("admin"), json!("read_only")));
        let set = filled("integration.set_access", json!({ "integration_id": "github", "all_profiles": true, "max_capability_tier": "standard" }));
        assert_eq!(set["max_capability_tier"], "standard", "said outright: kept");
        // A place's grant of a named profile left out: held to the
        // profile's own (by id or slug), so a standard or read-only profile
        // is granted at its own level, never refused past it; said
        // outright, kept, for the record to refuse past its own.
        let own = |p: &str| match p {
            "ipr_std" | "std" => Some(Standard),
            "ipr_adm" => Some(Admin),
            "ipr_ro" => Some(ReadOnly),
            _ => None,
        };
        let held = |args: Value| {
            let mut args = args;
            fill_default_tiers_in(&catalog, "integration.set_access", &mut args, &own);
            args
        };
        let set = held(json!({ "integration_id": "github", "profiles": [{ "profile": "ipr_std" }, { "profile": "ipr_adm" }, { "profile": "ipr_ro" }, { "profile": "std" }, { "profile": "ipr_gone" }, { "profile": "ipr_std", "max_capability_tier": "admin" }] }));
        let tiers: Vec<_> = set["profiles"].as_array().unwrap().iter().map(|g| g["max_capability_tier"].clone()).collect();
        assert_eq!(tiers, vec![json!("standard"), json!("admin"), json!("read_only"), json!("standard"), json!("admin"), json!("admin")], "{set}");
        let set = held(json!({ "integration_id": "github", "all_profiles": true, "profiles": [{ "profile": "ipr_ro" }] }));
        assert_eq!((set["max_capability_tier"].clone(), set["profiles"][0]["max_capability_tier"].clone()), (json!("admin"), json!("read_only")), "the whole cap is the most offered; the named grant its profile's own");
        // Held to what the integration offers too: a standard-only one's
        // grant of a read-only profile is never filled below every level.
        let set = held(json!({ "integration_id": "zoho-crm", "profiles": [{ "profile": "ipr_ro" }] }));
        assert_eq!(set["profiles"][0]["max_capability_tier"], "standard");
        assert_eq!(grants_to_fill("integration.set_access", &json!({ "profiles": [{ "profile": "a" }, { "profile": "b", "max_capability_tier": "admin" }, { "profile": "c", "max_capability_tier": null }] })), vec!["a".to_owned(), "c".to_owned()]);
        assert!(grants_to_fill("integration.profile_add", &json!({ "profiles": [{ "profile": "a" }] })).is_empty());

        // Not in the catalog (no levels offered): nothing is filled.
        assert!(filled("integration.profile_add", json!({ "integration_id": "not-in-the-catalog", "name": "x" })).get("capability_tier").is_none());
        assert!(filled("integration.connect", json!({ "integration_id": "edgartools" })).get("capability_tier").is_none());

        // Refused outright where it is not offered.
        assert!(tier_ok_in(&catalog, "edgartools", ReadOnly).is_ok());
        assert!(tier_ok_in(&catalog, "edgartools", Standard).unwrap_err().to_string().contains("offers only read_only"));
        assert!(tier_ok_in(&catalog, "zoho-crm", ReadOnly).unwrap_err().to_string().contains("offers only standard"));
        assert!(tier_ok_in(&catalog, "github", ReadOnly).is_ok() && tier_ok_in(&catalog, "not-in-the-catalog", Admin).is_ok());

        // Granting a request for a level not offered: only where the record
        // holds it down, never on a connection that keeps no levels.
        assert!(grant_ok(&[ReadOnly], &[], ReadOnly).is_ok());
        assert!(grant_ok(&[], &[], Admin).is_ok());
        assert!(grant_ok(&[ReadOnly], &[], Standard).is_err(), "legacy: the record would mint a standard grant");
        assert!(grant_ok(&[ReadOnly], &[ReadOnly], Standard).is_ok(), "the record holds it to read-only");
        assert!(grant_ok(&[ReadOnly], &[ReadOnly, Standard], Standard).is_err(), "the record keeps more than the manifest offers");
        assert!(grant_ok(&[Standard], &[Standard], ReadOnly).is_err(), "below every offered level");

        // A request that names no level: the most offered.
        assert_eq!(default_request_tier(&catalog.get("github").unwrap().offered_tiers()), Admin);
        assert_eq!(default_request_tier(&[ReadOnly, Standard]), Standard);
        assert_eq!(default_request_tier(&catalog.get("edgartools").unwrap().offered_tiers()), ReadOnly);
        assert_eq!(default_request_tier(&catalog.get("zoho-crm").unwrap().offered_tiers()), Standard);
        assert_eq!(default_request_tier(&[ReadOnly, Admin]), Admin);
        assert_eq!(default_request_tier(&[]), Standard);

        // A connection's levels are the catalog's alone: a client's are
        // replaced, and cleared for one the catalog does not hold.
        let mut connect: pill_proto::IntegrationConnect = serde_json::from_value(json!({ "integration_id": "not-in-the-catalog", "capability_tiers": ["admin"] })).unwrap();
        connect_tiers_in(&catalog, &mut connect);
        assert!(connect.capability_tiers.is_empty(), "{:?}", connect.capability_tiers);
        let mut connect: pill_proto::IntegrationConnect = serde_json::from_value(json!({ "integration_id": "EdgarTools", "capability_tiers": ["admin"] })).unwrap();
        connect_tiers_in(&catalog, &mut connect);
        assert_eq!(connect.capability_tiers, vec![ReadOnly]);
        // Where it comes from too: the app names none, so a hosted server's
        // is never kept as a CLI's. One a caller named is as it named it.
        for (id, given, kept) in [("linear", None, "official_remote_mcp"), ("github", None, "open_source_cli"), ("github", Some("custom"), "custom"), ("not-in-the-catalog", None, "open_source_cli")] {
            let mut said = json!({ "integration_id": id });
            if let Some(given) = given {
                said["tier"] = json!(given);
            }
            let mut connect: pill_proto::IntegrationConnect = serde_json::from_value(said).unwrap();
            connect_tiers_in(&catalog, &mut connect);
            assert_eq!(json!(connect.tier), json!(kept), "{id}");
        }
    }

    #[test]
    fn a_catalog_answer_is_held_to_the_manifests_levels() {
        // A read-only-only manifest with a read-only list: a legacy standard
        // grant on a profileless use (own: admin) runs only the list.
        let mut raw: Value = serde_json::from_str(&std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/github/pill-plugin.json")).unwrap()).unwrap();
        raw["id"] = json!("dev.pill.storefront");
        raw["runtime"]["capability_tiers"] = json!(["read_only"]);
        raw["runtime"]["tier_subcommands"] = json!({ "read_only": [["store", "info"]] });
        // This copy tests the levels, not GitHub's contract adapters, whose
        // ops its narrowed levels no longer offer, nor its words for them.
        raw.as_object_mut().unwrap().remove("provides");
        raw.as_object_mut().unwrap().remove("adapters");
        raw["auth"].as_object_mut().unwrap().remove("permissions");
        let entry = checked(raw);
        assert_eq!(entry.offered_tiers(), vec![CapabilityTier::ReadOnly]);
        let run = |granted, own, argv: &[&str]| tier_allows_offered(&entry.tier_rules(), &entry.offered_tiers(), granted, own, &v(argv));
        assert!(run(CapabilityTier::Standard, CapabilityTier::Admin, &["store", "info"]).is_ok());
        assert!(run(CapabilityTier::Standard, CapabilityTier::Admin, &["hydrogen", "init"]).is_err());
        assert!(run(CapabilityTier::Admin, CapabilityTier::Standard, &["hydrogen", "init"]).is_err());
    }

    /// A real manifest, read and checked as the catalog checks it.
    fn checked(raw: Value) -> Entry {
        let manifest = IntegrationManifest::from_json(&raw.to_string()).expect("it reads");
        manifest.check(None, true).expect("it passes the manifest's own checks");
        Entry { id: catalog_id(&manifest.id, "x"), manifest, raw: raw.into(), package_dir: None }
    }

    #[test]
    fn the_owners_login_and_test_are_planned_from_a_checked_manifest_whatever_agents_are_blocked_from() {
        let mut raw = bundled().get("github").unwrap().raw.read();
        // Agents may not refresh the sign-in, nor log in with a token.
        raw["runtime"]["blocked_subcommands"].as_array_mut().unwrap().push(json!(["auth", "refresh"]));
        raw["runtime"]["blocked_flags"] = json!([{ "subcommand": ["repo", "view"], "flag": "--with-token" }, { "flag": "--insecure-storage-elsewhere" }]);
        let github = checked(raw.clone());
        // An agent's call: refused when planned (`auth login` whole since `#18273`).
        assert!(plan_run(&github, "work", &v(&["auth", "refresh"])).unwrap_err().contains("blocked"));
        assert!(plan_run(&github, "work", &v(&["auth", "login", "--with-token"])).unwrap_err().contains("blocked"));
        assert!(plan_run(&github, "work", &v(&["repo", "view", "--with-token"])).unwrap_err().contains("--with-token"));
        // The host's own login and test, for the owner: the manifest's own words.
        let login = plan_owner_step(&github, "work", None, OwnerStep::Login).unwrap();
        assert_eq!(login.argv, raw["auth"]["login_args"].as_array().unwrap().iter().map(|w| w.as_str().unwrap().to_owned()).collect::<Vec<_>>());
        assert_eq!(login.blocked_flags.len(), 2, "carried, for the node's agents' runs; an owner step is held to neither list");
        assert_eq!(plan_owner_step(&github, "work", None, OwnerStep::Probe).unwrap().argv, v(&["api", "user"]));
        // Only the keys the schema declares, under the way in named.
        assert_eq!(OwnerStep::Login.key(), "login_args");
        assert_eq!(OwnerStep::Probe.key(), "test_args");
        assert_eq!(owner_step_args(&github, Some("nope"), OwnerStep::Login), None);
        // A3b-2 (`#12289`): a manifest may block its own login for agents
        // (Microsoft 365's `login`, `#11809`) and still sign its owner in.
        let mut blocks_own_login = raw;
        blocks_own_login["runtime"]["blocked_subcommands"].as_array_mut().unwrap().push(json!(["auth", "login"]));
        let blocks_own_login = checked(blocks_own_login);
        assert!(plan_run(&blocks_own_login, "work", &v(&["auth", "login"])).unwrap_err().contains("blocked"), "an agent's login is refused");
        assert_eq!(plan_owner_step(&blocks_own_login, "work", None, OwnerStep::Login).unwrap().argv, login.argv, "the owner's is the host's own");
        assert!(!login.terminal, "a device-code sign-in runs on pipes");
    }

    #[test]
    fn a_browser_sessions_sign_in_alone_runs_at_a_terminal() {
        // Uber's `uber login` opens its window only at a terminal (`itm_01MA013QCQVFS5SADB1YNHRCF4`).
        let uber = bundled().get("uber").unwrap().clone();
        assert_eq!(uber.raw.read()["auth"]["flow"], "browser_session");
        assert!(plan_owner_step(&uber, "personal", None, OwnerStep::Login).unwrap().terminal);
        let row = with_values(6, "uber", None, &[]);
        assert!(plan_owner_step_for(&uber, Some(&row), OwnerStep::Login).unwrap().terminal, "a kept profile's sign-in again too");
        // Its test and an agent's run never do.
        assert!(!plan_owner_step(&uber, "personal", None, OwnerStep::Probe).unwrap().terminal);
        assert!(!plan_run(&uber, "personal", &v(&["rides", "status", "--json"])).unwrap().terminal);
        // Under several ways in, only the way that signs in in a window.
        let mut raw = uber.raw.read();
        let mut browser = raw["auth"].clone();
        browser["id"] = json!("window");
        browser["name"] = json!("In a window");
        let mut code = browser.clone();
        code["id"] = json!("code");
        code["name"] = json!("With a code");
        code["flow"] = json!("device_code");
        raw["auth"] = json!({ "providers": [browser, code] });
        let ways = Entry { raw: raw.into(), ..uber };
        assert!(owner_step_at_terminal(&ways, Some("window"), OwnerStep::Login));
        assert!(!owner_step_at_terminal(&ways, Some("code"), OwnerStep::Login));
        assert!(!owner_step_at_terminal(&ways, Some("nope"), OwnerStep::Login));
        assert!(!owner_step_at_terminal(&ways, None, OwnerStep::Login), "no way chosen is no window");
    }

    #[test]
    fn an_over_long_link_pattern_is_refused_rather_than_left_unscrubbed() {
        let mut browser = bundled().get("your-browser").unwrap().clone();
        assert!(browser.pair_link_regex().unwrap().is_some());
        browser.raw.edit(|raw| raw["auth"]["extension_pair"]["pair_link_regex"] = json!("a".repeat(LINK_PATTERN_MOST + 1)));
        assert!(browser.pair_link_regex().unwrap_err().contains("longer than"));
        assert!(plan_run(&browser, "studio", &v(&["status"])).is_err(), "never run unscrubbed");
        assert!(plan_setup(&browser, "studio").is_err());
    }

    #[test]
    fn a_shared_helper_is_never_removed_or_stopped_under_another_profile() {
        let (studio, laptop): (NodeId, NodeId) = ("nod_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap(), "nod_01ARZ3NDEKTSV4RRFFQ69G5F02".parse().unwrap());
        let conn: IntegrationConnectionRow = serde_json::from_value(json!({ "id": "icn_01ARZ3NDEKTSV4RRFFQ69G5F01", "integration_id": "aws", "default_node_id": studio, "created_at": 0, "updated_at": 0, "rev": 0, "created_rev": 0 })).unwrap();
        let (work, home) = (profile(1, "Work"), profile(2, "Home"));
        let mut away = profile(3, "Away");
        away.node_id = Some(laptop.clone());
        let all = vec![work.clone(), home.clone(), away.clone()];
        assert!(shared_on_node(Some(&conn), &all, Some(&work), &studio), "Home is on the studio too");
        assert!(!shared_on_node(Some(&conn), &[work.clone(), away.clone()], Some(&work), &studio), "Away is on the laptop");
        assert!(!shared_on_node(Some(&conn), &all, Some(&away), &laptop));
        assert!(!shared_on_node(Some(&conn), std::slice::from_ref(&work), Some(&work), &studio), "the profile itself is no other");
        // A setup that names no profile (a new browser's, its profile not
        // made yet): the one already on the machine shares the helper.
        assert!(shared_on_node(Some(&conn), std::slice::from_ref(&work), None, &studio), "an unnamed cancel never takes the helper from Work");
    }

    trait TapSlug {
        fn tap_slug(self, slug: &str) -> Self;
    }

    impl TapSlug for IntegrationProfileRow {
        fn tap_slug(mut self, slug: &str) -> Self {
            self.slug = slug.to_owned();
            self
        }
    }

    fn with_values(n: u8, integration: &str, provider: Option<&str>, fields: &[(&str, &str)]) -> IntegrationProfileRow {
        let mut row = profile(n, "Work");
        row.integration_id = integration.into();
        row.provider = provider.map(str::to_owned);
        row.fields = fields.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect();
        row
    }

    /// A paired browser's profile is checked by its own browser's pairing,
    /// from what the real `bsk` prints: another browser answering never
    /// passes for it, and a setup left unfinished never heals to signed in.
    #[test]
    fn a_paired_browser_is_checked_as_itself() {
        use health::{classify, Found};
        use pill_proto::integrations_exec::{pair_status_of, ExtensionPairStatus};
        use pill_proto::ProfileAuthState as State;
        let bsk = |file: &str| -> Value { serde_json::from_str(&std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../proto/tests/fixtures/bsk").join(file)).unwrap()).unwrap() };
        let yb = bundled().get("your-browser").unwrap().clone();
        let bound = |id: &str| with_values(1, "your-browser", None, &[("browser_id", id)]);
        let IntegrationOp::ExtensionPairPoll { pair } = plan_probe(&yb, Some(&bound("91aa8bce")), 10_000).unwrap() else { panic!("its own browser's pairing") };
        assert_eq!((pair.verify_args.len(), pair.devices_args.len()), (2, 3));
        assert!(matches!(health::background_op(&yb, plan_probe(&yb, Some(&bound("91aa8bce")), 10_000).unwrap()), IntegrationOp::ExtensionPairPoll { .. }), "it reads alone: the background runs it too");
        assert!(matches!(plan_probe(&yb, None, 10_000).unwrap(), IntegrationOp::Probe { run, .. } if run.argv == v(&["doctor", "--json"])), "with no profile named, the helper's own test");
        assert!(matches!(plan_probe(&bundled().get("github").unwrap().clone(), Some(&profile(1, "Work")), 10_000).unwrap(), IntegrationOp::Probe { .. }));

        let three = || pair_status_of(true, Some(&bsk("0.6.0-doctor-5-browsers.json")), Some(&bsk("0.6.0-browsers-3.json")), Some(&bsk("0.6.0-devices-2-of-3-paired.json")));
        let found = |row: &IntegrationProfileRow, status: ExtensionPairStatus, background: bool| classify(&yb, None, &pair_checked(Some(row), IntegrationResult::PairStatus(status), background), background);
        let state = |found: Found| match found {
            Found::Broken { state, transient, .. } => Some((state, transient)),
            _ => None,
        };
        for background in [false, true] {
            assert_eq!(found(&bound("91aa8bce"), three(), background), Found::Ok);
            // Connected but not paired, revoked, or never paired at all:
            // signed out, though two others answer.
            assert_eq!(state(found(&bound("57e2befb"), three(), background)), Some((State::Expired, false)));
            assert_eq!(state(found(&bound("0ld0ld00"), three(), background)), Some((State::Expired, false)));
            assert_eq!(state(found(&with_values(1, "your-browser", None, &[]), three(), background)), Some((State::Expired, false)), "a setup left unfinished");
            // The helper gone, or its service not up.
            assert_eq!(state(found(&bound("91aa8bce"), pair_status_of(false, None, None, None), background)).map(|(state, _)| state), Some(State::MissingBinary));
            let down = pair_status_of(true, Some(&bsk("0.6.0-doctor-service-cannot-start.json")), Some(&bsk("0.6.0-browsers-service-cannot-start.json")), None);
            assert_eq!(state(found(&bound("91aa8bce"), down, background)), Some((State::Unreachable, true)));
        }
        // Paired, and closed: its owner's to close. A test says it did not
        // answer; the background says nothing.
        let mut closed = three();
        closed.browsers.retain(|b| b.browser_id.as_deref() != Some("91aa8bce"));
        assert_eq!(state(found(&bound("91aa8bce"), closed.clone(), false)), Some((State::Unreachable, true)));
        assert!(matches!(found(&bound("91aa8bce"), closed, true), Found::Unknown(_)));
        // Anything else a check answers is left as it is.
        let probed = IntegrationResult::Probed { found: true, ok: true, reason: None };
        assert_eq!(pair_checked(Some(&bound("91aa8bce")), probed.clone(), true), probed);
    }

    /// A3b-2: what a profile adds to a run (its values' variables, extra
    /// folders, seed files and the secrets it keeps as files), worked out
    /// from the manifest and the profile alone; never a secret's value.
    #[test]
    fn a_profile_adds_its_values_folders_seeds_and_file_secrets_to_a_run() {
        let mut raw = bundled().get("github").unwrap().raw.read();
        raw["auth"]["fields"] = json!([{ "name": "enterprise", "label": "Enterprise host", "type": "host", "pattern": "[a-z0-9.-]+", "env": "GH_HOST" }]);
        raw["auth"]["secrets"] = json!([{ "name": "app_key", "env": "GH_APP_KEY_FILE", "label": "App key", "kind": "file" }]);
        raw["profiles"]["extra_dir_envs"] = json!({ "GH_CACHE_DIR": "cache/gh" });
        raw["profiles"]["seed_files"] = json!([
            { "path": "config/gh/config.yml", "content": "git_protocol: https\nprompt: disabled\n", "overwrite": true },
            { "path": "config/gh/hosts.note", "mode": "template", "content": "host={{field.enterprise}} in {{config_dir}}" }
        ]);
        let github = checked(raw);
        let row = with_values(1, "github", None, &[("enterprise", "ghe.example.com")]);
        let run = plan_profile(&github, Some(&row), plan_run(&github, "work", &v(&["pr", "list"])).unwrap()).unwrap();
        assert_eq!(run.profile_env.get("GH_HOST").map(String::as_str), Some("ghe.example.com"));
        assert_eq!(run.profile_dirs.get("GH_CACHE_DIR").map(String::as_str), Some("cache/gh"));
        assert_eq!(run.seed_files.len(), 2);
        assert_eq!(run.seed_files[0].content, "git_protocol: https\nprompt: disabled\n", "a static file as it is");
        assert_eq!(
            run.seed_files[1].parts,
            vec![SeedPart::Text("host=".into()), SeedPart::Text("ghe.example.com".into()), SeedPart::Text(" in ".into()), SeedPart::Dir("config".into())],
            "a template's pieces, each filled once"
        );
        assert!(run.seed_files[0].overwrite && !run.seed_files[1].overwrite);
        assert_eq!(run.file_secret_envs, v(&["GH_APP_KEY_FILE"]));
        assert!(run.secret_envs.contains(&"GH_APP_KEY_FILE".to_owned()), "its value stays on the host, named alone");
        // A value that is not one line of what its field asks for never runs.
        for bad in ["ghe.example.com\r\nX: 1", "ghe.example.com/x", "ghe example"] {
            let row = with_values(1, "github", None, &[("enterprise", bad)]);
            assert!(plan_profile(&github, Some(&row), plan_run(&github, "work", &[]).unwrap()).is_err(), "{bad:?}");
        }
        assert!(plan_profile(&github, Some(&with_values(1, "github", None, &[("nickname", "x")])), plan_run(&github, "work", &[]).unwrap()).unwrap_err().contains("not a field"));
        // A profile from before its values were kept still runs.
        let plain = plan_profile(&github, Some(&profile(2, "Old")), plan_run(&github, "old", &[]).unwrap()).unwrap();
        assert!(!plain.profile_env.contains_key("GH_HOST"));
        // A provider's manifest: a profile with values names its way in.
        let wp = bundled().get("wp-cli").unwrap().clone();
        assert!(plan_profile(&wp, Some(&with_values(3, "wp-cli", None, &[("username", "bob")])), plan_setup(&wp, "work").unwrap()).unwrap_err().contains("names no way in"));
        assert!(plan_profile(&wp, Some(&profile(3, "Old")), plan_setup(&wp, "old").unwrap()).is_ok(), "an older profile with none still runs");
    }

    /// `itm_01M9WWM33KTA16SVVZEGMHQER2`: an AWS profile that kept no key ID
    /// (a field, checked only when given) would leave botocore to fall back
    /// to `~/.aws` (or boto's `~/.boto`), the member's own on macOS. Every AWS
    /// run carries both shared files and `BOTO_CONFIG` as folders of the
    /// profile's own, which botocore reads as
    /// no file; a profile with or without values, and never as a field's or
    /// a secret's variable.
    #[test]
    fn aws_profiles_pin_the_shared_files_into_their_own_folder() {
        let aws = bundled().get("aws").expect("aws").clone();
        let pins = [("AWS_CONFIG_FILE", "aws/config"), ("AWS_SHARED_CREDENTIALS_FILE", "aws/credentials"), ("BOTO_CONFIG", "aws/boto")];
        for row in [None, Some(profile(1, "Work")), Some(with_values(2, "aws", None, &[("access_key_id", "AKIAEXAMPLE0000001")]))] {
            let run = plan_profile(&aws, row.as_ref(), plan_run(&aws, "work", &v(&["sts", "get-caller-identity"])).unwrap()).unwrap();
            for (var, sub) in pins {
                assert_eq!(run.profile_dirs.get(var).map(String::as_str), Some(sub), "{var}");
                assert!(!run.profile_env.contains_key(var) && !run.secret_envs.iter().any(|s| s == var), "{var}");
            }
            assert!(run.secret_envs.iter().any(|s| s == "AWS_SECRET_ACCESS_KEY"));
            assert!(!run.profile_env.contains_key("HOME"));
            // Unset, `OriginalEC2Provider` reads nothing; a folder would fail every run.
            assert!(!run.profile_dirs.contains_key("AWS_CREDENTIAL_FILE") && !run.profile_env.contains_key("AWS_CREDENTIAL_FILE"));
        }
        // Without a key ID, nothing else stands in for one.
        let bare = plan_profile(&aws, Some(&profile(1, "Work")), plan_run(&aws, "work", &[]).unwrap()).unwrap();
        assert!(!bare.profile_env.contains_key("AWS_ACCESS_KEY_ID"));
    }

    /// Cloudflare (`itm_01MAH94W0M86JYTCV2CWDBTNRE`): an account profile
    /// signs in and out through `cf` itself with no token of Pill's; one kept
    /// from before the two ways still signs in with its API token
    /// (`auth.legacy_provider`). Agents never run either step, and both are
    /// checked by what `whoami` says, which exits 0 whatever it finds.
    #[test]
    fn cloudflare_signs_in_with_a_device_code_and_keeps_its_older_tokens() {
        let cloudflare = bundled().get("cloudflare").expect("cloudflare").clone();
        let account = with_values(3, "cloudflare", Some("oauth"), &[]);
        let login = plan_owner_step_for(&cloudflare, Some(&account), OwnerStep::Login).unwrap();
        assert_eq!(login.argv, v(&["auth", "login", "--device", "--no-browser", "--no-use-keyring", "--force"]));
        assert!(login.required_secret_envs.is_empty(), "{:?}", login.required_secret_envs);
        let legacy = with_values(4, "cloudflare", None, &[]);
        assert_eq!(cloudflare.provider_of(Some(&account)), Some("oauth"));
        assert_eq!(cloudflare.provider_of(Some(&legacy)), Some("api_token"));
        for row in [&account, &legacy] {
            assert!(matches!(plan_probe(&cloudflare, Some(row), 1).unwrap(), IntegrationOp::Probe { run, .. } if run.argv == v(&["auth", "whoami", "--json"])));
        }
        let run = plan_profile(&cloudflare, Some(&legacy), plan_run(&cloudflare, "work", &v(&["zones", "list"])).unwrap()).unwrap();
        assert_eq!(run.required_secret_envs, v(&["CLOUDFLARE_API_TOKEN"]));
        for blocked in [&["auth", "login"][..], &["login"], &["auth", "logout"], &["auth", "login", "--no-device"], &["AUTH", "Create", "x"], &["--quiet", "auth", "activate", "x"], &["accounts", "tokens", "create"], &["user", "tokens", "roll", "x"], &["zones", "list", "--name:file", "x"]] {
            assert!(plan_run(&cloudflare, "work", &v(blocked)).is_err(), "{blocked:?}");
        }
        let planned = plan_run(&cloudflare, "work", &v(&["zones", "list"])).unwrap();
        assert_eq!(planned.blocked_arg_substrings, v(&[":file"]), "carried to the node");
    }

    /// `itm_01MAH8HM8XH85AXPADP0ZCZAZW`: a sign-in that asks for a terminal,
    /// or for a key there, is planned so; its test, its sign-out and an
    /// agent's run never are.
    #[test]
    fn a_device_code_sign_in_at_a_terminal_is_planned_as_its_manifest_says() {
        let catalog = bundled();
        for (id, terminal, enter) in [("flyctl", false, None), ("railway", false, None), ("netlify", true, None), ("heroku", true, Some("Press any key"))] {
            let entry = catalog.get(id).unwrap();
            let row = with_values(4, id, Some("browser"), &[]);
            for login in [plan_owner_step(entry, DEFAULT_PROFILE, Some("browser"), OwnerStep::Login).unwrap(), plan_owner_step_for(entry, Some(&row), OwnerStep::Login).unwrap()] {
                assert_eq!((login.terminal, login.terminal_enter_on.as_deref()), (terminal, enter), "{id}");
                assert!(login.oauth_device.is_none(), "{id}");
                assert_eq!(login.isolate_home, id != "flyctl", "{id}: signed in where its runs will look");
                let op = IntegrationOp::OwnerStepStart { session_id: "ostep_x".into(), run: login, step: OwnerStep::Login, timeout_ms: 1, stdin_pipe: false };
                assert_eq!((op.needs_owner_step_terminal_feature(), op.needs_owner_step_terminal_enter_feature()), (terminal, enter.is_some()), "{id}");
            }
            // Heroku's own `auth:logout` signs its account out on every
            // machine: none is planned.
            let logout = plan_owner_step_for(entry, Some(&row), OwnerStep::Logout);
            assert_eq!(logout.is_err(), id == "heroku", "{id}: {logout:?}");
            let run = plan_profile(entry, Some(&row), plan_run(entry, "work", &v(&["version"])).unwrap()).unwrap();
            for other in logout.iter().chain([&run]) {
                assert!(!other.terminal && other.terminal_enter_on.is_none(), "{id}");
            }
            assert!(run.required_secret_envs.is_empty(), "{id}: a browser sign-in is kept in the profile's own files");
            // A profile from before the ways in signs in with its token.
            let IntegrationOp::Probe { run, .. } = plan_probe(entry, Some(&with_values(5, id, None, &[])), 5_000).unwrap() else { panic!("a probe") };
            assert_eq!(run.required_secret_envs.len(), 1, "{id}: {run:?}");
        }
    }

    /// Fly.io's browser sign-in finishes by itself or with the code its page
    /// shows: its second step is planned in the same profile, the code left
    /// as its placeholder for the hosting machine, and the way is never read
    /// as one only a pasted code finishes (refused at its start on an older
    /// hub's or machine's behalf, or told to agents as such). The four beside
    /// it have no second step.
    #[test]
    fn flys_sign_in_may_be_finished_with_the_code_its_page_shows() {
        let catalog = bundled();
        let fly = catalog.get("flyctl").unwrap();
        let row = with_values(4, "flyctl", Some("browser"), &[]);
        let way = signing_way(fly, Some(&row), None).unwrap();
        assert!(way.may_paste_code() && !way.pastes_code());
        for run in [plan_owner_step(fly, DEFAULT_PROFILE, Some("browser"), OwnerStep::LoginComplete).unwrap(), plan_owner_step_for(fly, Some(&row), OwnerStep::LoginComplete).unwrap()] {
            assert_eq!(run.argv, v(&["auth", "login", "--code", "{code}"]));
            assert!(!run.terminal && run.required_secret_envs.is_empty(), "{run:?}");
        }
        for id in ["railway", "netlify", "heroku", "planetscale"] {
            let entry = catalog.get(id).unwrap();
            assert!(plan_owner_step(entry, DEFAULT_PROFILE, Some("browser"), OwnerStep::LoginComplete).unwrap_err().contains("login_complete_args"), "{id}");
            assert!(!signing_way(entry, None, Some("browser")).unwrap().may_paste_code(), "{id}");
        }
    }

    /// Step 2's P2-1: a profile signed in with a token is never moved to the
    /// program's own browser sign-in, nor back, where the kept token would
    /// go on being used under the other's name (Cloudflare's likewise); the same way named again is
    /// taken, and so is a profile from before the ways in as its token's.
    #[test]
    fn a_browser_sign_in_and_a_token_never_trade_a_profile() {
        let catalog = bundled();
        for (id, token) in [("flyctl", "api_token"), ("railway", "api_token"), ("netlify", "api_token"), ("heroku", "api_token"), ("planetscale", "service_token"), ("cloudflare", "api_token"), ("gitlab", "token")] {
            let entry = catalog.get(id).unwrap();
            let own = entry.manifest.auth.ways().iter().find(|way| way.flow == pill_plugin::integration::AuthFlow::DeviceCode).and_then(|way| way.provider).unwrap_or_else(|| panic!("{id}: its own sign-in")).to_owned();
            let own = own.as_str();
            let (browser, keyed) = (with_values(1, id, Some(own), &[]), with_values(2, id, Some(token), &[]));
            for (row, to) in [(&browser, token), (&keyed, own)] {
                assert!(provider_switch_ok(entry, row, Some(to)).unwrap_err().contains("add another profile"), "{id} to {to}");
            }
            for (row, to) in [(&browser, own), (&keyed, token)] {
                assert_eq!(provider_switch_ok(entry, row, Some(to)), Ok(()), "{id} still {to}");
            }
            if id == "gitlab" {
                continue;
            }
            // Its token's: a profile from before the two, and none named.
            let before = with_values(3, id, None, &[]);
            assert_eq!(provider_switch_ok(entry, &before, Some(token)), Ok(()), "{id}");
            assert!(provider_switch_ok(entry, &before, Some(own)).is_err() && provider_switch_ok(entry, &browser, None).is_err(), "{id}");
        }
    }

    /// PlanetScale's browser sign-in is its machine's own: the sign-in and
    /// the sign-out carry it with no words to run, a kept profile or none;
    /// its test and an agent's run carry none of it and require the token
    /// it kept. Never moved to or from its service token.
    #[test]
    fn an_oauth_device_way_is_its_machines_to_sign_in_and_out() {
        let catalog = bundled();
        let entry = catalog.get("planetscale").unwrap();
        let browser = with_values(6, "planetscale", Some("browser"), &[]);
        for step in [OwnerStep::Login, OwnerStep::Logout] {
            for run in [plan_owner_step(entry, DEFAULT_PROFILE, Some("browser"), step).unwrap(), plan_owner_step_for(entry, Some(&browser), step).unwrap()] {
                let oauth = run.oauth_device.clone().expect("its machine's own");
                assert_eq!((oauth.device_url.as_str(), oauth.token_env.as_str()), ("https://auth.planetscale.com/oauth/authorize_device", "PLANETSCALE_API_TOKEN"), "{step:?}");
                assert!(run.argv.is_empty() && !run.terminal && run.secret_envs.contains(&oauth.token_env), "{step:?}: {run:?}");
                assert_eq!(oauth_device_run_check(&oauth, &run.allowed_hosts), Ok(()), "as its machine checks it again");
                assert!(IntegrationOp::OwnerStep { run, step, timeout_ms: 1, code: None }.needs_oauth_device_feature());
            }
        }
        let IntegrationOp::Probe { run: probe, expect_json, .. } = plan_probe(entry, Some(&browser), 5_000).unwrap() else { panic!("a probe") };
        assert_eq!((probe.argv.clone(), expect_json.get("authenticated")), (v(&["auth", "check", "--format", "json"]), Some(&json!(true))));
        let run = plan_profile(entry, Some(&browser), plan_run(entry, "work", &v(&["org", "list"])).unwrap()).unwrap();
        for run in [probe, run] {
            assert!(run.oauth_device.is_none());
            assert_eq!(run.required_secret_envs, v(&["PLANETSCALE_API_TOKEN"]), "never run signed in as nobody");
        }
        // Its service token's way is as it was, and has no sign-in or sign-out to run.
        let service = with_values(7, "planetscale", Some("service_token"), &[("organization", "acme"), ("service_token_id", "abc123")]);
        let run = plan_profile(entry, Some(&service), plan_run(entry, "work", &v(&["org", "list"])).unwrap()).unwrap();
        assert_eq!(run.required_secret_envs, v(&["PLANETSCALE_SERVICE_TOKEN"]));
        assert_eq!(run.profile_env.get("PLANETSCALE_SERVICE_TOKEN_ID").map(String::as_str), Some("abc123"));
        for step in [OwnerStep::Login, OwnerStep::Logout] {
            assert!(plan_owner_step_for(entry, Some(&service), step).unwrap_err().contains(step.key()));
        }
        for (row, to) in [(&browser, Some("service_token")), (&browser, None), (&service, Some("browser"))] {
            assert!(provider_switch_ok(entry, row, to).unwrap_err().contains("add another profile"), "{to:?}");
        }
        assert!(provider_switch_ok(entry, &browser, Some("browser")).is_ok() && provider_switch_ok(entry, &service, None).is_ok());
    }

    /// AWS IAM Identity Center (`itm_01M9ZZE2QN5EVTEHCRPE7KBVWX`): a profile
    /// of the `sso` way is planned with its parameters for the hosting
    /// machine, the three variables its minted credentials go in and its
    /// OIDC and portal hosts; a profile kept from before the ways in still
    /// signs in with its access key (`auth.legacy_provider`).
    #[test]
    fn an_identity_center_profile_is_planned_for_its_machine_to_sign_in_and_mint() {
        let aws = bundled().get("aws").expect("aws").clone();
        let sso = with_values(3, "aws", Some("sso"), &[("sso_start_url", "https://d-1234567890.awsapps.com/start"), ("sso_region", "eu-central-1"), ("sso_account_id", "123456789012"), ("sso_role_name", "ReadOnlyAccess"), ("region", "eu-west-1")]);
        let run = plan_profile(&aws, Some(&sso), plan_run(&aws, "work", &v(&["s3", "ls"])).unwrap()).unwrap();
        let planned = run.aws_sso.as_ref().expect("planned");
        assert_eq!((planned.start_url.as_str(), planned.sso_region.as_str(), planned.account_id.as_str(), planned.role_name.as_str()), ("https://d-1234567890.awsapps.com/start", "eu-central-1", "123456789012", "ReadOnlyAccess"));
        assert_eq!(planned.registration_scopes, v(&["sso:account:access"]));
        for var in AWS_SSO_CREDENTIAL_ENVS {
            assert!(run.secret_envs.iter().any(|kept| kept == var), "{var}");
            assert!(!run.profile_env.contains_key(var), "{var} is minted on the machine, never a field's");
        }
        assert_eq!(run.profile_env.get("AWS_REGION").map(String::as_str), Some("eu-west-1"));
        for host in ["oidc.eu-central-1.amazonaws.com", "portal.sso.eu-central-1.amazonaws.com", "*.amazonaws.com"] {
            assert!(run.allowed_hosts.iter().any(|h| h == host), "{host}: {:?}", run.allowed_hosts);
        }
        // The setup steps the machine takes over are planned as the manifest says.
        let login = plan_owner_step_for(&aws, Some(&sso), OwnerStep::Login).unwrap();
        assert_eq!(login.argv, v(&["sso", "login"]));
        assert!(login.aws_sso.is_some());
        let op = IntegrationOp::OwnerStepStart { session_id: "ostep_x".into(), run: login, step: OwnerStep::Login, timeout_ms: 1, stdin_pipe: false };
        assert!(op.needs_aws_sso_feature());
        assert!(crate::files::aws_sso_gate(&op, false, "Studio").unwrap_err().contains("update pill.dev"));
        assert!(crate::files::aws_sso_gate(&op, true, "Studio").is_ok());
        // A profile missing a parameter, or naming a bad one, is refused here.
        let mut missing = sso.clone();
        missing.fields.remove("sso_role_name");
        assert!(plan_profile(&aws, Some(&missing), plan_run(&aws, "work", &[]).unwrap()).unwrap_err().contains("sso_role_name"));
        let mut local = sso.clone();
        local.fields.insert("sso_start_url".into(), "https://127.0.0.1/start".into());
        assert!(plan_profile(&aws, Some(&local), plan_run(&aws, "work", &[]).unwrap()).is_err());
        // Agents still never run the CLI's own SSO steps.
        assert!(plan_run(&aws, "work", &v(&["sso", "login"])).unwrap_err().contains("blocked"));
        // A profile from before the ways in: its access key, no SSO.
        let legacy = with_values(4, "aws", None, &[("access_key_id", "AKIAEXAMPLE0000001")]);
        assert_eq!(aws.provider_of(Some(&legacy)), Some("access_key"));
        let run = plan_profile(&aws, Some(&legacy), plan_run(&aws, "work", &v(&["s3", "ls"])).unwrap()).unwrap();
        assert!(run.aws_sso.is_none());
        assert_eq!(run.profile_env.get("AWS_ACCESS_KEY_ID").map(String::as_str), Some("AKIAEXAMPLE0000001"));
        assert!(!run.secret_envs.iter().any(|kept| kept == "AWS_ACCESS_KEY_ID"));
        assert!(matches!(plan_probe(&aws, Some(&legacy), 1).unwrap(), IntegrationOp::Probe { run, .. } if run.argv == v(&["sts", "get-caller-identity", "--region", "us-east-1", "--output", "json"])));
        assert!(!IntegrationOp::Exec { run, timeout_ms: 1, max_output_bytes: 1, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default() }.needs_aws_sso_feature());
        assert_eq!(aws.provider_of(None), None);
        // Its check uses the profile's own region, never a fixed one; with
        // none, the Identity Center one.
        assert!(matches!(plan_probe(&aws, Some(&sso), 1).unwrap(), IntegrationOp::Probe { run, .. } if run.argv == v(&["sts", "get-caller-identity", "--output", "json"]) && run.profile_env.get("AWS_REGION").map(String::as_str) == Some("eu-west-1")));
        let mut no_region = sso.clone();
        no_region.fields.remove("region");
        let run = plan_profile(&aws, Some(&no_region), plan_run(&aws, "work", &v(&["s3", "ls"])).unwrap()).unwrap();
        assert_eq!(run.profile_env.get("AWS_REGION").map(String::as_str), Some("eu-central-1"));
        // GovCloud and China portals are refused plainly.
        let mut gov = sso.clone();
        gov.fields.insert("sso_region".into(), "us-gov-west-1".into());
        assert!(plan_profile(&aws, Some(&gov), plan_run(&aws, "work", &[]).unwrap()).unwrap_err().contains("GovCloud"));
        // A profile never moves to or from IAM Identity Center (its kept
        // session would ride along); the same way is no move.
        assert!(provider_switch_ok(&aws, &sso, Some("access_key")).unwrap_err().contains("added apart"));
        assert!(provider_switch_ok(&aws, &legacy, Some("sso")).is_err());
        assert_eq!(provider_switch_ok(&aws, &sso, Some("sso")), Ok(()));
        assert_eq!(provider_switch_ok(&aws, &legacy, Some("access_key")), Ok(()));
        // Review 2 Minor 1: clearing the provider (`clear: ["provider", "fields"]`)
        // moves the profile to the legacy access key way: refused for an
        // Identity Center profile, nothing for a profile already on it.
        assert!(provider_switch_ok(&aws, &sso, None).unwrap_err().contains("added apart"));
        assert_eq!(provider_switch_ok(&aws, &legacy, None), Ok(()));
        let mut keyed = legacy.clone();
        keyed.provider = Some("access_key".into());
        assert_eq!(provider_switch_ok(&aws, &keyed, None), Ok(()));
    }

    /// #19298: a proxied call that names a host path is refused on the hub,
    /// before it is sent; the same words on the caller's own machine run.
    #[test]
    fn a_proxied_host_path_is_refused_before_the_hub_sends_it() {
        // Held apart from any manifest's own blocked flags and prefixes:
        // the hub's path check alone.
        let mut run = IntegrationRunSpec { integration_id: "aws".into(), program: "aws".into(), ..IntegrationRunSpec::default() };
        for bad in ["fileb:///etc/hosts", "--cli-input-json=fileb:///etc/hosts", "FILEB://~root/x", "file:///etc/hosts", "$HOME/.aws/config", "${HOME}/x", "custom:///etc/hosts", "custom://%USERPROFILE%/x", "~root/.ssh/id_rsa", "../secret"] {
            run.argv = v(&["ec2", "describe-instances", "--cli-input-json", bad]);
            run.proxied = true;
            let said = proxied_path_check(&run).expect_err(bad);
            assert!(said.contains(&format!("`{bad}` names a path outside this run's own folder")), "{bad}: {said}");
            run.proxied = false;
            assert!(proxied_path_check(&run).is_ok(), "{bad}: a run on its own machine names its own paths");
        }
        run.proxied = true;
        run.argv = v(&["s3", "cp", "s3://bucket/key", "out.txt", "--role-arn", "arn:aws:iam::123456789012:role/x", "--filter", "{\"$gt\": 5}", "$50"]);
        assert!(proxied_path_check(&run).is_ok());
        // The hint for a clustered short flag comes along too.
        run.argv = v(&["-f$HOME/x"]);
        assert!(proxied_path_check(&run).unwrap_err().contains("pass a flag's value as its own word"));
    }

    /// `#34580`: the GitHub manifest's `runtime.non_path_flags` reach the
    /// plan, so a proxied `gh api ... --jq` filter the full path check
    /// misreads (`"total=\($t)"`) passes on the hub, while a path after the
    /// flag, an `@`-file in its value, a `--` before it, and `--template` on
    /// `pr create` (a template file) are still refused. An older hub's run,
    /// with no rules, is held to the full check.
    #[test]
    fn a_proxied_gh_jq_filter_passes_and_a_path_behind_a_non_path_flag_does_not() {
        let catalog = bundled();
        let github = catalog.get("github").unwrap();
        let reported = r#".total_count as $t | "total=\($t)", (.check_runs[] | [.name, .status, (.conclusion // "-"), .started_at, (.completed_at // "-"), (.details_url|tostring)] | @tsv)"#;
        let plan = |argv: &[&str]| {
            let mut run = plan_run(github, "work", &v(argv)).unwrap();
            run.proxied = true;
            run
        };
        let run = plan(&["api", "repos/o/r/commits/abc/check-runs?per_page=100", "--jq", reported]);
        assert!(run.non_path_flags.iter().any(|rule| rule.flag == "--jq" && rule.subcommand.is_none()), "carried to the node");
        assert!(run.non_path_flags.iter().any(|rule| rule.flag == "-t" && rule.subcommand.as_deref() == Some(&v(&["api"])[..])));
        assert_eq!(proxied_path_check(&run), Ok(()));
        assert!(proxied_path_check(&IntegrationRunSpec { non_path_flags: Vec::new(), ..run.clone() }).is_err(), "an older hub's run: the full check");
        for ok in [&["pr", "list", "-q", r#".[] | "n=\(.number)""#][..], &["pr", "list", "-t", r"{{range .}}k=\t{{.v}}\n{{end}}"], &["run", "view", "1", r#"-q.conclusion//"-""#], &["api", "user", r"-t{{range .}}{{.owner}}/{{.name}}\n{{end}}"], &["search", "prs", "x", "--template", "{{range .}}a = /b{{end}}"]] {
            assert_eq!(proxied_path_check(&plan(ok)), Ok(()), "{ok:?}");
        }
        for (bad, word) in [
            (&["gist", "create", "-d", "--jq", "/etc/passwd"][..], "/etc/passwd"),
            (&["api", "-X", "--jq", "--input=/etc/passwd"], "--input=/etc/passwd"),
            (&["api", "-X", "--jq", "-Fbody=@/etc/passwd"], "-Fbody=@/etc/passwd"),
            (&["api", "-F", "--jq=@/etc/passwd"], "--jq=@/etc/passwd"),
            (&["api", "-F", "-qfoo=@/etc/passwd"], "-qfoo=@/etc/passwd"),
            (&["api", "--input", "-q/../../etc/passwd"], "-q/../../etc/passwd"),
            (&["api", "--", "--jq", r#""total=\($t)""#], r#""total=\($t)""#),
            (&["pr", "create", "--template", "/etc/passwd"], "/etc/passwd"),
            (&["issue", "create", "-t", "a=/etc/passwd"], "a=/etc/passwd"),
        ] {
            let said = proxied_path_check(&plan(bad)).expect_err(word);
            assert!(said.contains(&format!("`{word}` names a path outside")), "{bad:?}: {said}");
        }
        // On the caller's own machine nothing is read as a path at all.
        let mut own = plan(&["gist", "create", "-d", "--jq", "/etc/passwd"]);
        own.proxied = false;
        assert_eq!(proxied_path_check(&own), Ok(()));
    }

    /// The GitHub manifest's `runtime.non_path_positionals` reach the plan,
    /// so a proxied `gh search code /tx/info` passes on the hub under each
    /// search, while a flag's value, a word after a switch and another
    /// subcommand's file are still refused, as is all of it on a plan with
    /// no rules (an older hub's).
    #[test]
    fn a_proxied_gh_search_for_a_leading_slash_passes_and_a_path_beside_it_does_not() {
        let catalog = bundled();
        let github = catalog.get("github").unwrap();
        let plan = |argv: &[&str]| {
            let mut run = plan_run(github, "work", &v(argv)).unwrap();
            run.proxied = true;
            run
        };
        for sub in ["code", "commits", "issues", "prs", "repos"] {
            let run = plan(&["search", sub, "/tx/info", "--owner", "Equicom-Crypto", "--limit", "30", "--json", "repository,path"]);
            assert_eq!(proxied_path_check(&run), Ok(()), "{sub}");
            assert_eq!(proxied_path_check_for_os(&run, Some("Windows 11")), Ok(()), "{sub}");
            assert!(proxied_path_check(&IntegrationRunSpec { non_path_positionals: Vec::new(), ..run }).unwrap_err().contains("`/tx/info` names a path outside"), "{sub}");
        }
        for (bad, word) in [
            (&["search", "code", "/ok", "--owner", "/etc/passwd"][..], "/etc/passwd"),
            (&["search", "code", "--web", "/etc/passwd"], "/etc/passwd"),
            (&["search", "code", "--template", "--input", "/etc/passwd"], "/etc/passwd"),
            (&["search", "code", "--owner", "--", "/etc/passwd"], "/etc/passwd"),
            (&["search", "code", "--", "--input=/etc/passwd"], "--input=/etc/passwd"),
            (&["search", "code", "/a/../etc/passwd"], "/a/../etc/passwd"),
            (&["gist", "create", "/etc/passwd"], "/etc/passwd"),
            (&["-R", "o/r", "search", "code", "/x"], "/x"),
        ] {
            let said = proxied_path_check(&plan(bad)).expect_err(word);
            assert!(said.contains(&format!("`{word}` names a path outside")), "{bad:?}: {said}");
        }
    }

    /// `itm_01MAAXY6A78JFG9HK51WGEKPFJ`: a proxied `gh` subcommand that
    /// always spawns the host's blocked `git` is refused on the hub with the
    /// way that works; anything it cannot read as one with certainty runs.
    #[test]
    fn a_proxied_github_subcommand_that_spawns_git_is_refused_with_the_way_that_works() {
        let mut run = IntegrationRunSpec { integration_id: "github".into(), program: "gh".into(), proxied: true, ..IntegrationRunSpec::default() };
        let check = |run: &mut IntegrationRunSpec, argv: &[&str]| {
            run.argv = v(argv);
            proxied_github_git_check(run)
        };
        for create in [
            &["pr", "create"][..],
            &["pr", "create", "--repo", "o/r", "--base", "main", "--head", "feat", "--title", "t", "--body-file", "-"],
            &["pr", "-R", "o/r", "create"],
            &["pr", "--repo", "o/r", "create", "--fill"],
            &["pr", "--repo=o/r", "create"],
            &["pr", "-R=o/r", "create"],
            &["PR", "CREATE"],
            &["Pr", "New", "--title", "t"],
            &["pr", "create", "--", "--help"],
        ] {
            let why = check(&mut run, create).expect_err(&format!("{create:?}"));
            assert!(why.contains("`gh pr create` spawns `git`") && why.contains("gh api -X POST repos/OWNER/REPO/pulls --input -"), "{create:?}: {why}");
        }
        for (argv, said) in [(&["pr", "checkout", "7"][..], "`gh pr checkout`"), (&["pr", "-R", "o/r", "checkout", "7"], "`gh pr checkout`"), (&["repo", "clone", "o/r"], "`gh repo clone`"), (&["REPO", "Clone", "o/r"], "`gh repo clone`")] {
            let why = check(&mut run, argv).expect_err(&format!("{argv:?}"));
            assert!(why.contains(said) && why.contains("`git_fetch`, `branch_publish`, `branch_push`"), "{argv:?}: {why}");
        }
        // Help is printed, never run; words after `--` are never a subcommand.
        for runs in [
            &["pr", "create", "--help"][..],
            &["pr", "create", "-h"],
            &["pr", "--help", "create"],
            &["repo", "clone", "-h"],
            &["--", "pr", "create"],
            &["pr", "--", "create"],
        ] {
            assert_eq!(check(&mut run, runs), Ok(()), "{runs:?}");
        }
        // Nothing read as one it is not: a word in a flag's value, a later
        // positional, another subcommand, a flag it does not know first.
        for runs in [
            &["pr", "list", "--search", "create"][..],
            &["pr", "-R", "o/r", "comment", "1", "--body", "create"],
            &["pr", "view", "create"],
            &["api", "-X", "POST", "repos/o/r/pulls", "--input", "-"],
            &["--hostname", "github.com", "pr", "create"],
            &["pr", "--draft", "create"],
            &["pr", "-R"],
            &["pr"],
            &[],
            &["repo", "view", "o/r"],
            &["repo", "sync", "o/r"],
            &["issue", "create", "--title", "t"],
        ] {
            assert_eq!(check(&mut run, runs), Ok(()), "{runs:?}");
        }
        // On its own machine `gh` reaches its own `git`; another integration
        // is never read as `gh`.
        run.proxied = false;
        assert_eq!(check(&mut run, &["pr", "create"]), Ok(()));
        run.proxied = true;
        run.integration_id = "gitlab".into();
        assert_eq!(check(&mut run, &["pr", "create"]), Ok(()));
    }

    /// The host's sandbox refusing `gh`'s `git`, as Seatbelt and Landlock
    /// say it; nothing else.
    #[test]
    fn a_github_run_whose_git_was_refused_is_known_by_its_stderr() {
        for blocked in [
            "failed to run git: fork/exec /usr/bin/git: operation not permitted",
            "failed to run git: fork/exec /usr/bin/git: permission denied",
            "Failed to run GIT: Operation Not Permitted\n",
            "could not determine current branch: fork/exec /usr/bin/git: Permission denied",
        ] {
            assert!(github_git_blocked_stderr(blocked), "{blocked}");
        }
        for other in [
            "open /etc/hosts: operation not permitted",
            "HTTP 403: Permission denied (https://api.example.com)",
            "fatal: not a git repository (or any of the parent directories): .git",
            "git: 'frob' is not a git command",
            "",
        ] {
            assert!(!github_git_blocked_stderr(other), "{other}");
        }
    }

    /// #19298 Review 1 P2-1: a routine's gate on another machine is a
    /// caller elsewhere, held to its own folder on the hub as an agent's
    /// call is; a gate on the host itself names its own paths.
    #[test]
    fn a_gate_elsewhere_is_refused_a_host_path_before_the_hub_sends_its_poll() {
        let aws = bundled().get("aws").expect("aws").clone();
        let (studio, laptop): (NodeId, NodeId) = ("nod_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap(), "nod_01ARZ3NDEKTSV4RRFFQ69G5F02".parse().unwrap());
        let used = RoutineUse { profile: None, access: EffectiveIntegrationAccess { node_id: Some(studio.clone()), ..access() }, owner_proxy: Some(true) };
        for bad in ["file:///etc/hosts", "custom://~/x", "--cli-input-json=custom:///etc/hosts"] {
            let poll = pill_proto::IntegrationPollSpec { integration_id: "aws".into(), profile_id: "default".into(), args: v(&["s3", "ls", "--cli-input-json", bad]), tier: None };
            let said = plan_routine_poll(&aws, &poll, &used, &laptop).expect_err(bad);
            assert!(said.contains(&format!("`{bad}` names a path outside this run's own folder")), "{bad}: {said}");
            let (host, run) = plan_routine_poll(&aws, &poll, &used, &studio).unwrap_or_else(|why| panic!("{bad}: {why}"));
            assert!(host == studio && !run.proxied, "{bad}: a gate on the host names its own paths");
        }
        let poll = pill_proto::IntegrationPollSpec { integration_id: "aws".into(), profile_id: "default".into(), args: v(&["s3", "ls", "s3://bucket/key"]), tier: None };
        let (host, run) = plan_routine_poll(&aws, &poll, &used, &laptop).unwrap();
        assert!(host == studio && run.proxied, "a plain call from elsewhere still goes, contained on the host");
    }

    /// A trigger that polls a `stdio_mcp` server's tool runs the very server
    /// its machine hosts for that level's threads, word for word, as that is
    /// how the machine finds it: the level's own where it pins its switches
    /// (Microsoft 365 at Read-only), else the shared one; and with the
    /// address ranges its manifest names (Telegram).
    #[test]
    fn a_tools_poll_runs_the_server_its_level_is_hosted_as() {
        let catalog = bundled();
        let studio: NodeId = "nod_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap();
        let polled = |entry: &Entry, tier: CapabilityTier| {
            let mut entry = entry.clone();
            let trigger = json!({ "kind": "mcp_poll", "id": "items.new", "name": "X", "tool_name": "list_items", "poll_interval_secs": 60, "dedupe_key": "id" });
            entry.manifest.triggers = vec![serde_json::from_value(trigger).unwrap()];
            let used = RoutineUse { profile: None, access: EffectiveIntegrationAccess { node_id: Some(studio.clone()), capability_tier: tier, ..access() }, owner_proxy: None };
            let watch = pill_proto::IntegrationTriggerWatch { integration_id: entry.id.clone(), profile_id: "default".into(), trigger_id: "items.new".into(), poll_interval_secs: None, debounce_ms: None, coalesce: true, params: BTreeMap::new(), match_filter: None };
            let (host, run) = plan_trigger(&entry, &watch, &used, false, "").unwrap();
            assert_eq!((host, run.mcp.unwrap().tier), (studio.clone(), tier));
            run.run
        };
        let m365 = catalog.get("microsoft-365").unwrap();
        let read = polled(m365, CapabilityTier::ReadOnly);
        assert_eq!(read, plan_mcp_run_for_tier(m365, None, Some(CapabilityTier::ReadOnly)).unwrap());
        assert_ne!(read, plan_mcp_run(m365, None).unwrap(), "never the one that may write");
        assert_eq!(polled(m365, CapabilityTier::Standard), plan_mcp_run(m365, None).unwrap());
        let telegram = catalog.get("telegram").unwrap();
        let run = polled(telegram, CapabilityTier::Standard);
        assert_eq!(run, plan_mcp_run(telegram, None).unwrap());
        assert!(run.proxied && run.needs_egress_cidrs_feature() && !run.allowed_cidrs.is_empty());
    }

    /// `#13499` P2-4: a run names the secrets its way in requires, so the
    /// node refuses it rather than run the program signed in as nobody (or
    /// as the host's own `~/.netrc`); never an optional one, a vault's
    /// session or an OAuth token, and never another way's for an unchosen
    /// profile.
    #[test]
    fn a_run_names_the_secrets_its_way_in_requires() {
        let catalog = bundled();
        let required = |id: &str, provider: Option<&str>| -> Vec<String> {
            let entry = catalog.get(id).unwrap_or_else(|| panic!("{id}"));
            let row = provider.map(|provider| with_values(7, id, Some(provider), &[]));
            let run = plan_profile(entry, row.as_ref(), plan_setup(entry, "work").unwrap()).unwrap();
            assert!(run.required_secret_envs.iter().all(|var| run.secret_envs.contains(var)), "{id}: {run:?}");
            run.required_secret_envs
        };
        assert_eq!(required("heroku", None), v(&["HEROKU_API_KEY"]));
        assert_eq!(plan_run(catalog.get("heroku").unwrap(), "work", &v(&["apps"])).unwrap().required_secret_envs, v(&["HEROKU_API_KEY"]), "planned with the run itself");
        assert_eq!(required("aws", None), v(&["AWS_SECRET_ACCESS_KEY"]), "AWS_SESSION_TOKEN is optional");
        // Its IAM Identity Center way keeps no secret: its credentials are minted on the machine.
        let aws_manifest = &catalog.get("aws").unwrap().manifest;
        assert!(required_secret_envs_for(aws_manifest, Some("sso"), &v(&["AWS_ACCESS_KEY_ID", "AWS_SECRET_ACCESS_KEY", "AWS_SESSION_TOKEN"])).is_empty());
        assert_eq!(required("aws", Some("access_key")), v(&["AWS_SECRET_ACCESS_KEY"]));
        // Cloudflare's account sign-in keeps no secret of Pill's; its token does, a profile's from before the two too.
        assert!(required("cloudflare", Some("oauth")).is_empty());
        assert_eq!(required("cloudflare", Some("api_token")), v(&["CLOUDFLARE_API_TOKEN"]));
        assert_eq!(required("cloudflare", None), v(&["CLOUDFLARE_API_TOKEN"]));
        assert!(required("comfyui", None).is_empty() && required("agent-browser", None).is_empty(), "optional only");
        let bitwarden = plan_setup(catalog.get("bitwarden").unwrap(), "work").unwrap();
        assert!(bitwarden.secret_envs.contains(&"BW_SESSION".to_owned()));
        assert_eq!(required("bitwarden", None), v(&["BW_CLIENTSECRET"]), "the vault's session is made, never kept");
        assert_eq!(required("gitlab", Some("token")), v(&["GITLAB_TOKEN"]));
        assert!(required("gitlab", Some("browser")).is_empty() && required("gitlab", None).is_empty());
        assert_eq!(required("vdirsyncer", Some("icloud")), v(&["VDIRSYNCER_PASSWORD"]));
        assert_eq!(required("vdirsyncer", Some("google")), v(&["VDIRSYNCER_GOOGLE_CLIENT_SECRET"]));
        assert!(required("vdirsyncer", None).is_empty(), "no secret every way requires");
        assert_eq!(required("wp-cli", Some("site")), v(&["WP_APPLICATION_PASSWORD"]));
        assert!(required("wp-cli", Some("local")).is_empty() && required("wp-cli", None).is_empty());
        assert_eq!(required("emails", Some("gmail")), v(&["HIMALAYA_PASSWORD"]));
        assert_eq!(required("emails", None), v(&["HIMALAYA_PASSWORD"]), "every way that names none requires it");
        // A way the hub signs in (`oauth_pkce`) requires its access token
        // alone: its client secret never reaches the machine.
        assert_eq!(required("emails", Some("google_oauth")), v(&["HIMALAYA_ACCESS_TOKEN"]));
        assert_eq!(required("emails", Some("outlook_oauth")), v(&["HIMALAYA_ACCESS_TOKEN"]));
        assert_eq!(required("emails", Some("outlook")), v(&["HIMALAYA_PASSWORD"]));
        assert_eq!(required("zoho-cliq", None), v(&["ZOHO_CLIQ_ACCESS_TOKEN"]));
        // Google's credentials file, kept as a file for the run alone.
        for id in ["google-analytics", "google-search-console"] {
            let entry = catalog.get(id).unwrap();
            assert_eq!(required(id, None), v(&["GOOGLE_APPLICATION_CREDENTIALS"]), "{id}");
            assert!(oauth_pkce::signs_in(entry, None) && mcp_held_by_hub(entry, CapabilityTier::Standard), "{id}: opened through the hub alone");
            let run = plan_mcp_run(entry, None).unwrap();
            assert_eq!((run.file_secret_envs, run.required_secret_envs), (v(&["GOOGLE_APPLICATION_CREDENTIALS"]), v(&["GOOGLE_APPLICATION_CREDENTIALS"])), "{id}");
        }
        // QuickBooks' company comes with its token: neither runs alone.
        assert_eq!(required("quickbooks", None), v(&["QBO_ACCESS_TOKEN", "QBO_REALM_ID"]));
        assert!(oauth_pkce::signs_in(catalog.get("zoho-cliq").unwrap(), None) && oauth_pkce::signs_in(catalog.get("emails").unwrap(), Some("google_oauth")));
        assert!(!oauth_pkce::signs_in(catalog.get("emails").unwrap(), Some("gmail")) && !oauth_pkce::signs_in(catalog.get("vdirsyncer").unwrap(), Some("google")), "a program that signs itself in is not one");
        // A legacy profile kept with no way in named plans as an unchosen one.
        let legacy = |id: &str| -> Vec<String> {
            let entry = catalog.get(id).unwrap_or_else(|| panic!("{id}"));
            let mut row = profile(7, "Legacy");
            row.integration_id = id.into();
            assert_eq!(row.provider, None);
            plan_profile(entry, Some(&row), plan_setup(entry, "legacy").unwrap()).unwrap().required_secret_envs
        };
        assert_eq!(legacy("heroku"), v(&["HEROKU_API_KEY"]));
        assert_eq!(legacy("emails"), v(&["HIMALAYA_PASSWORD"]));
        for id in ["gitlab", "vdirsyncer", "wp-cli"] {
            assert!(legacy(id).is_empty(), "{id}: never another way's secret");
        }

        // The owner's own check of a chosen way names its secret too.
        let gitlab = catalog.get("gitlab").unwrap();
        assert_eq!(plan_owner_step(gitlab, "work", Some("token"), OwnerStep::Probe).unwrap().required_secret_envs, v(&["GITLAB_TOKEN"]));
        assert_eq!(plan_owner_step_for(gitlab, Some(&with_values(8, "gitlab", Some("token"), &[])), OwnerStep::Probe).unwrap().required_secret_envs, v(&["GITLAB_TOKEN"]));
    }

    /// Review 1 N1: a check with no profile kept yet, under the way in the
    /// owner picked, names that way's own required secrets, not only those
    /// every way requires.
    #[test]
    fn a_check_with_no_profile_names_the_picked_ways_secrets() {
        let catalog = bundled();
        let vdirsyncer = catalog.get("vdirsyncer").unwrap();
        // iCloud is proved by its CalDAV server, at the profile's Apple
        // Account: with no profile there is no one to sign in as.
        let alone = plan_probe_with_provider(vdirsyncer, None, Some("icloud"), 10_000).unwrap_err();
        assert!(alone.contains("name the profile"), "{alone}");
        let icloud = with_values(7, "vdirsyncer", Some("icloud"), &[("email", "me@icloud.com")]);
        let IntegrationOp::Probe { run, .. } = plan_probe_with_provider(vdirsyncer, Some(&icloud), Some("icloud"), 10_000).unwrap() else { panic!("a probe") };
        assert_eq!(run.required_secret_envs, v(&["VDIRSYNCER_PASSWORD"]));
        let IntegrationOp::Probe { run, .. } = plan_probe_with_provider(vdirsyncer, None, Some("google"), 10_000).unwrap() else { panic!("a probe") };
        assert_eq!(run.required_secret_envs, v(&["VDIRSYNCER_GOOGLE_CLIENT_SECRET"]));
        let gitlab = catalog.get("gitlab").unwrap();
        let IntegrationOp::Probe { run, .. } = plan_probe_with_provider(gitlab, None, Some("token"), 10_000).unwrap() else { panic!("a probe") };
        assert_eq!(run.required_secret_envs, v(&["GITLAB_TOKEN"]));
    }

    /// Calendar & Contacts: a profile's run is given the config of the way it
    /// signs in with, and `VDIRSYNCER_CONFIG` pointing at it in its own
    /// folder; one that has not chosen its way gets neither, so it is never
    /// run with another way's.
    #[test]
    fn a_run_is_pointed_at_the_config_of_its_own_way_in() {
        let catalog = bundled();
        let vdirsyncer = catalog.get("vdirsyncer").unwrap();
        let run = || plan_run(vdirsyncer, "work", &v(&["sync"])).unwrap();
        for (provider, fields, says, never) in [
            ("icloud", vec![("email", "me@icloud.com")], "https://caldav.icloud.com", "google_calendar"),
            ("google", vec![("client_id", "1234567890-abc123.apps.googleusercontent.com")], "google_calendar", "VDIRSYNCER_PASSWORD"),
            ("nextcloud", vec![("server", "https://cloud.example.com/"), ("username", "me")], "https://cloud.example.com/remote.php/dav/", "google_calendar"),
            ("custom", vec![("caldav_url", "https://dav.example.com/c/"), ("username", "me")], "https://dav.example.com/c/", "contacts"),
        ] {
            let row = with_values(12, "vdirsyncer", Some(provider), &fields);
            let run = plan_profile(vdirsyncer, Some(&row), run()).unwrap_or_else(|why| panic!("{provider}: {why}"));
            assert_eq!(run.profile_env.get("VDIRSYNCER_CONFIG").map(String::as_str), Some("{profile_dir}/config/vdirsyncer/config"), "{provider}");
            let [seed] = run.seed_files.as_slice() else { panic!("{provider}: one config") };
            assert!(seed.path == "config/vdirsyncer/config" && seed.overwrite, "{provider}");
            let config = seed.render_with("/p", Some("/opt/pill/bin/pill-printenv")).unwrap();
            assert!(config.contains(says) && !config.contains(never), "{provider}:\n{config}");
        }
        // A value kept from before its field had a pattern never runs.
        let kept = with_values(12, "vdirsyncer", Some("nextcloud"), &[("server", "https://cloud.example.com"), ("username", "me\"x")]);
        assert!(plan_profile(vdirsyncer, Some(&kept), run()).is_err());
        let unchosen = with_values(12, "vdirsyncer", None, &[]);
        for row in [Some(&unchosen), None] {
            let run = plan_profile(vdirsyncer, row, run()).unwrap();
            assert!(!run.profile_env.contains_key("VDIRSYNCER_CONFIG") && run.seed_files.is_empty(), "no way chosen");
        }
        // The owner's own check before a profile is kept, under the way they
        // picked, gets that way's.
        let picked = plan_profile_with_provider(vdirsyncer, None, Some("google"), run()).unwrap();
        assert!(picked.profile_env.contains_key("VDIRSYNCER_CONFIG") && picked.seed_files.len() == 1);
        // A variable something else already sets is refused, never replaced.
        for taken in ["profile_env", "env_defaults", "profile_dirs", "profile_files", "secret_envs"] {
            let mut run = run();
            let var = "VDIRSYNCER_CONFIG".to_owned();
            match taken {
                "profile_env" => drop(run.profile_env.insert(var, "x".into())),
                "env_defaults" => drop(run.env_defaults.insert(var, "x".into())),
                "profile_dirs" => drop(run.profile_dirs.insert(var, "x".into())),
                "profile_files" => drop(run.profile_files.insert(var, "x".into())),
                _ => run.secret_envs.push(var),
            }
            let row = with_values(12, "vdirsyncer", Some("icloud"), &[("email", "me@icloud.com")]);
            let why = plan_profile(vdirsyncer, Some(&row), run).unwrap_err();
            assert!(why.contains("points VDIRSYNCER_CONFIG at a seed file"), "{taken}: {why}");
        }
    }

    /// Google's sign-in is vdirsyncer's own `discover`, run for the owner with
    /// the profile's config and secret; its page is read as it is printed.
    #[test]
    fn googles_calendars_sign_in_through_the_programs_own_discover() {
        let catalog = bundled();
        let vdirsyncer = catalog.get("vdirsyncer").unwrap();
        let google = with_values(13, "vdirsyncer", Some("google"), &[("client_id", "1234567890-abc123.apps.googleusercontent.com")]);
        let run = plan_owner_step_for(vdirsyncer, Some(&google), OwnerStep::Login).unwrap();
        assert_eq!((run.program.as_str(), run.argv.clone()), ("vdirsyncer", v(&["discover", "--no-list"])));
        assert_eq!(run.profile_env.get("VDIRSYNCER_CONFIG").map(String::as_str), Some("{profile_dir}/config/vdirsyncer/config"));
        let [seed] = run.seed_files.as_slice() else { panic!("its config") };
        let config = seed.render_with("/p", Some("/opt/pill/bin/pill-printenv")).unwrap();
        assert!(config.contains("type = \"google_calendar\"") && config.contains("token_file = \"/p/data/google_calendar_token\""), "{config}");
        assert!(run.secret_envs.contains(&"VDIRSYNCER_GOOGLE_CLIENT_SECRET".to_owned()));
        assert_eq!(run.required_secret_envs, v(&["VDIRSYNCER_GOOGLE_CLIENT_SECRET"]));
        // The ways with a password have no sign-in step of their own.
        let icloud = with_values(13, "vdirsyncer", Some("icloud"), &[("email", "me@icloud.com")]);
        assert!(plan_owner_step_for(vdirsyncer, Some(&icloud), OwnerStep::Login).is_err());
        // What 0.21.0 prints, as it printed it (2026-12-23), but for the state.
        let page = "https://accounts.google.com/o/oauth2/v2/auth?response_type=code&client_id=1234567890-abc123.apps.googleusercontent.com&redirect_uri=http%3A%2F%2F127.0.0.1%3A47443&scope=https%3A%2F%2Fwww.googleapis.com%2Fauth%2Fcalendar&state=Example&access_type=offline&approval_prompt=force";
        let mut parser = pill_proto::integrations_exec::OwnerStepParser::new();
        assert!(parser.feed(&format!("Opening {page} ...\nFollow the instructions on the page.\n")));
        assert_eq!(parser.parsed().verification_uri.as_deref(), Some(page));
        assert!(parser.parsed().device_code.is_none() && parser.parsed().qr_data.is_none(), "a page alone");
        // Standard is its one level: nothing it does only reads.
        assert_eq!(vdirsyncer.offered_tiers(), vec![CapabilityTier::Standard]);
    }

    /// A profile whose folder is seeded stays one account's: its way in and
    /// what its config says of the account are never changed in place.
    #[test]
    fn a_seeded_profile_never_becomes_another_accounts() {
        let catalog = bundled();
        // One way in and a file written with its values: no built-in is both
        // today, so Argo CD's sign-in is lent a login, a project and a file.
        let mut raw = catalog.get("argocd").unwrap().raw.read();
        raw["auth"]["fields"].as_array_mut().unwrap().extend([
            json!({ "name": "email", "label": "Email", "type": "email" }),
            json!({ "name": "project", "label": "Default project key", "required": false }),
        ]);
        raw["profiles"]["seed_files"] = json!([{ "path": "config/argocd/config", "mode": "template", "overwrite": true, "content": "server: \"{{field.server}}\"\nlogin: \"{{field.email}}\"\nproject: \"{{field.project}}\"\n" }]);
        let seeded = Entry { id: "argocd".into(), manifest: IntegrationManifest::from_value(raw.clone()).unwrap(), raw: raw.into(), package_dir: None };
        let check = |id: &str, had: (Option<&str>, &[(&str, &str)]), to: (Option<&str>, &[(&str, &str)])| {
            let fields = |pairs: &[(&str, &str)]| pairs.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect::<BTreeMap<_, _>>();
            let entry = if id == "argocd" { &seeded } else { catalog.get(id).unwrap() };
            seeded_profile_update_ok(entry, &with_values(14, id, had.0, had.1), to.0, &fields(to.1))
        };
        let custom: &[(&str, &str)] = &[("caldav_url", "https://dav.example.com/c/"), ("username", "jane")];
        let both: &[(&str, &str)] = &[("caldav_url", "https://dav.example.com/c/"), ("carddav_url", "https://dav.example.com/a/"), ("username", "jane")];
        let mail: &[(&str, &str)] = &[("email", "me@icloud.com")];
        let argocd: &[(&str, &str)] = &[("server", "argocd.example.com"), ("email", "jane@example.org"), ("project", "OPS")];
        for (id, had, to) in [
            // The same again: a password replaced, the slash the sheet drops.
            ("vdirsyncer", (Some("icloud"), mail), (Some("icloud"), mail)),
            ("vdirsyncer", (Some("custom"), custom), (Some(" custom "), &[("caldav_url", "https://dav.example.com/c"), ("username", "jane")])),
            // From before its way in was kept: given once.
            ("vdirsyncer", (None, &[]), (Some("icloud"), mail)),
            ("vdirsyncer", (None, &[]), (None, &[])),
            // A value it did not have.
            ("vdirsyncer", (Some("custom"), custom), (Some("custom"), both)),
            ("vdirsyncer", (Some("custom"), &[("caldav_url", "https://dav.example.com/c/"), ("carddav_url", " "), ("username", "jane")]), (Some("custom"), both)),
            // Optional text says nothing of whose account it is.
            ("argocd", (None, argocd), (None, &[("server", "argocd.example.com"), ("email", "jane@example.org"), ("project", "DEV")])),
            // No seeded files: its server may move.
            ("splunk", (None, &[("endpoint", "https://a.splunkcloud.com/x")]), (None, &[("endpoint", "https://b.splunkcloud.com/x")])),
        ] {
            assert_eq!(check(id, had, to), Ok(()), "{id} {had:?} -> {to:?}");
        }
        for (had, to) in [((Some("icloud"), mail), (Some("fastmail"), mail)), ((Some("icloud"), mail), (None, mail)), ((Some("icloud"), mail), (Some(""), mail))] {
            assert!(check("vdirsyncer", had, to).unwrap_err().starts_with("Add a new profile to switch providers"), "{had:?} -> {to:?}");
        }
        for (id, had, to) in [
            ("vdirsyncer", (Some("icloud"), mail), (Some("icloud"), &[("email", "you@icloud.com")][..])),
            ("vdirsyncer", (Some("icloud"), mail), (Some("icloud"), &[])),
            ("vdirsyncer", (Some("custom"), custom), (Some("custom"), &[("caldav_url", "https://dav.example.com/c/"), ("username", "sam")])),
            ("vdirsyncer", (Some("custom"), custom), (Some("custom"), &[("caldav_url", "https://other.example.com/c/"), ("username", "jane")])),
            // An address it has is another account's once changed or gone,
            // asked for or not.
            ("vdirsyncer", (Some("custom"), both), (Some("custom"), custom)),
            ("vdirsyncer", (Some("google"), &[("client_id", "1-a.apps.googleusercontent.com")]), (Some("google"), &[("client_id", "2-b.apps.googleusercontent.com")])),
            ("argocd", (None, argocd), (None, &[("server", "other.example.com"), ("email", "jane@example.org"), ("project", "OPS")])),
        ] {
            assert!(check(id, had, to).unwrap_err().starts_with("Add a new profile to connect a different account"), "{id} {had:?} -> {to:?}");
        }
    }

    /// A site's answer as its machine says it back ([`http_probe_said`]).
    fn said_as_probed(http: &HttpProbe, status: u16, body: &str) -> IntegrationResult {
        match http_probe_said(http, status, body) {
            Ok(()) => IntegrationResult::Probed { found: true, ok: true, reason: None },
            Err(why) => IntegrationResult::Probed { found: true, ok: false, reason: Some(why) },
        }
    }

    /// Wave 2E: the ways in whose program cannot prove a sign-in are proved
    /// by the service's own read of who the secret signs in as, in place of
    /// their test: WordPress's site (Basic auth, the profile's username and
    /// application password), Resend's, Figma's and Zotero's API (the key in
    /// a header; a Resend sending access key's `restricted_api_key` refusal
    /// proves it), and vdirsyncer's CalDAV server (`PROPFIND`).
    #[test]
    fn a_site_proves_the_ways_their_program_cannot() {
        let catalog = bundled();
        let planned = |id: &str, row: Option<&IntegrationProfileRow>| -> (HttpProbe, IntegrationRunSpec, Vec<String>) {
            let entry = catalog.get(id).unwrap_or_else(|| panic!("{id} is bundled"));
            let IntegrationOp::Probe { http, run, cleanup_args, mcp, .. } = plan_probe(entry, row, 10_000).unwrap_or_else(|why| panic!("{id}: {why}")) else { panic!("{id}: a probe") };
            assert_eq!(mcp, None, "{id}: no MCP handshake beside the site's check");
            (http.unwrap_or_else(|| panic!("{id}: the site's own check")), run, cleanup_args)
        };

        // Basic auth at the profile's own site, a port of its own kept.
        let site = with_values(1, "wp-cli", Some("site"), &[("site", "https://blog.example.com:8443"), ("username", "octo")]);
        let (http, run, cleanup) = planned("wp-cli", Some(&site));
        assert_eq!(http, HttpProbe { url: "https://blog.example.com:8443/wp-json/wp/v2/users/me".into(), user: "octo".into(), password_env: "WP_APPLICATION_PASSWORD".into(), ..HttpProbe::default() });
        assert!(run.argv.is_empty() && cleanup.is_empty(), "its program's test is not run: {:?}", run.argv);
        let entry = catalog.get("wp-cli").unwrap();
        let no_user = with_values(2, "wp-cli", Some("site"), &[("site", "https://blog.example.com")]);
        assert!(plan_probe(entry, Some(&no_user), 10_000).unwrap_err().contains("gives no username"));
        // A site open to anonymous access answers a wrong secret as
        // anonymous: held to words its answer must have, only one naming
        // the account passes. No built-in's site needs it today.
        let named = HttpProbe { ok_body_contains: Some("accountId".into()), ..http };
        assert!(http_probe_check(&named).is_ok());
        let found = |status: u16, body: &str| health::classify(entry, Some("site"), &said_as_probed(&named, status, body), false);
        assert_eq!(found(200, r#"{"type":"known","accountId":"5b10ac8d82e05b22cc7d4ef5"}"#), health::Found::Ok);
        assert!(matches!(found(200, r#"{"type":"anonymous","displayName":"Anonymous"}"#), health::Found::Broken { state: ProfileAuthState::Expired, .. }));

        // A key in a header, at the service's own address: no profile value
        // is needed to say where.
        for (id, url, var, header, bearer) in [
            ("resend", "https://api.resend.com/domains", "RESEND_API_KEY", "Authorization", true),
            ("figma", "https://api.figma.com/v1/me", "FIGMA_API_KEY", "X-Figma-Token", false),
            ("figma-code-connect", "https://api.figma.com/v1/me", "FIGMA_ACCESS_TOKEN", "X-Figma-Token", false),
            ("zotero", "https://api.zotero.org/keys/current", "ZOTERO_API_KEY", "Zotero-API-Key", false),
        ] {
            let (http, run, cleanup) = planned(id, None);
            assert_eq!((http.url.as_str(), http.user.as_str(), http.password_env.as_str(), http.method), (url, "", var, HttpProbeMethod::Get), "{id}");
            assert_eq!(http.header, Some(HttpProbeHeader { name: header.into(), bearer }), "{id}");
            assert!(run.argv.is_empty() && cleanup.is_empty(), "{id}: its program's test is not run");
            assert!(run.secret_envs.contains(&http.password_env), "{id}: the key is the profile's own secret");
        }
        let (resend, ..) = planned("resend", None);
        assert_eq!(resend.also_ok, vec![HttpProbeAlsoOk { status: 401, body_contains: "restricted_api_key".into() }]);
        // A full access key passes, a sending access key passes on its own
        // refusal, a key that is none or was revoked fails.
        assert_eq!(http_probe_said(&resend, 200, r#"{"data":[]}"#), Ok(()));
        assert_eq!(http_probe_said(&resend, 401, r#"{"statusCode":401,"message":"This API key is restricted to only send emails","name":"restricted_api_key"}"#), Ok(()));
        for (status, body) in [(401, r#"{"statusCode":401,"name":"missing_api_key"}"#), (403, r#"{"statusCode":403,"name":"invalid_api_key"}"#), (400, r#"{"name":"validation_error","message":"API key is invalid"}"#)] {
            let why = http_probe_said(&resend, status, body).unwrap_err();
            assert!(why.contains("refused the key") || why.contains("answered"), "{status}: {why}");
        }
        // Figma: a live token made as Pill's setup says (no
        // `current_user:read`) gets 403 `Invalid scope(s)` and passes; a dead
        // one, `Invalid token`, is signed out.
        for id in ["figma", "figma-code-connect"] {
            let (http, ..) = planned(id, None);
            assert_eq!(http.also_ok, vec![HttpProbeAlsoOk { status: 403, body_contains: "scope".into() }], "{id}");
            let entry = catalog.get(id).unwrap();
            for background in [false, true] {
                let found = |status: u16, body: &str| health::classify(entry, None, &said_as_probed(&http, status, body), background);
                assert_eq!(found(403, r#"{"status":403,"err":"Invalid scope(s): file_content:read. This endpoint requires the current_user:read scope"}"#), health::Found::Ok, "{id}");
                assert_eq!(found(200, r#"{"id":"1","email":"me@example.com"}"#), health::Found::Ok, "{id}");
                for (status, body) in [(403, r#"{"status":403,"err":"Invalid token"}"#), (401, r#"{"status":401,"err":"Invalid token"}"#)] {
                    assert!(matches!(found(status, body), health::Found::Broken { state: ProfileAuthState::Expired, .. }), "{id} {status} {body}");
                }
            }
        }
        let (zotero, ..) = planned("zotero", None);
        assert!(zotero.also_ok.is_empty());
        assert_eq!(http_probe_said(&zotero, 200, ""), Ok(()));
        for status in [401, 403] {
            let why = http_probe_said(&zotero, status, "").unwrap_err();
            assert!(why.contains("not signed in"), "{why}");
            // Read as signed out by the background check, never a passing outage.
            assert_eq!(health::classify_reason(catalog.get("zotero").unwrap(), None, &why, true).0, ProfileAuthState::Expired, "{status}: {why}");
        }

        // vdirsyncer: each way's CalDAV server, asked who signs in, as the
        // profile's account; Google's OAuth way keeps its own.
        let vdirsyncer = catalog.get("vdirsyncer").unwrap();
        for (provider, fields, url, user) in [
            ("icloud", vec![("email", "me@icloud.com")], "https://caldav.icloud.com/", "me@icloud.com"),
            ("fastmail", vec![("email", "me@fastmail.com")], "https://caldav.fastmail.com/dav/calendars", "me@fastmail.com"),
            ("nextcloud", vec![("server", "https://cloud.example.com/"), ("username", "me")], "https://cloud.example.com/remote.php/dav/", "me"),
            ("custom", vec![("caldav_url", "https://dav.example.com/caldav.php"), ("carddav_url", "https://dav.example.com/carddav.php"), ("username", "me")], "https://dav.example.com/caldav.php/", "me"),
        ] {
            let row = with_values(8, "vdirsyncer", Some(provider), &fields);
            let IntegrationOp::Probe { http, run, .. } = plan_probe(vdirsyncer, Some(&row), 10_000).unwrap_or_else(|why| panic!("{provider}: {why}")) else { panic!("a probe") };
            let http = http.unwrap_or_else(|| panic!("{provider}: its server's own check"));
            assert_eq!(http, HttpProbe { url: url.into(), user: user.into(), password_env: "VDIRSYNCER_PASSWORD".into(), method: HttpProbeMethod::Propfind, ..HttpProbe::default() }, "{provider}");
            assert!(run.argv.is_empty(), "{provider}: `--version` proves nothing");
        }
        let google = with_values(9, "vdirsyncer", Some("google"), &[("client_id", "1234567890-abc123.apps.googleusercontent.com")]);
        let IntegrationOp::Probe { http, .. } = plan_probe(vdirsyncer, Some(&google), 10_000).unwrap() else { panic!("a probe") };
        assert_eq!(http, None, "Google's sign-in is its own");
        // A LAN or Tailscale server is never checked from here, and never
        // read as signed out or away: an address the hub sees is private is
        // refused before anything is sent (the member's Test is rejected,
        // the background check reads `Unknown`); a name the machine finds
        // private (MagicDNS, split DNS) comes back `Refused`, which leaves
        // the profile as it was.
        for server in ["https://192.168.1.10", "https://100.101.102.103", "https://nas.local", "https://10.0.0.5:8443"] {
            let private = with_values(10, "vdirsyncer", Some("nextcloud"), &[("server", server), ("username", "me")]);
            assert!(plan_probe(vdirsyncer, Some(&private), 10_000).is_err(), "{server}: never this machine's network");
        }
        let refused = IntegrationResult::Refused { reason: "the site's address is private, loopback or link-local: only a public site is checked".into() };
        for (id, provider) in [("vdirsyncer", Some("nextcloud")), ("vdirsyncer", Some("custom")), ("wp-cli", Some("site"))] {
            let entry = catalog.get(id).unwrap();
            for background in [false, true] {
                let found = health::classify(entry, provider, &refused, background);
                assert!(matches!(found, health::Found::Unknown(_)), "{id} {provider:?}: {found:?}");
                assert!(found.command(&with_values(11, id, provider, &[]).id).is_none(), "{id}: no state change");
            }
        }

        // Every check the table names is one a node makes, and names a
        // secret and a way its manifest has.
        for probe in SITE_CHECKS {
            let entry = catalog.get(probe.id).unwrap_or_else(|| panic!("{} is bundled", probe.id));
            let way = entry.manifest.way(probe.provider).unwrap_or_else(|why| panic!("{}: {why}", probe.id));
            assert!(way.secrets.iter().any(|secret| secret.name == probe.secret), "{}: {}", probe.id, probe.secret);
        }
    }

    /// Jira and Confluence sign in at Atlassian's one hosted server, each
    /// asking for its own scopes alone: nothing to type, a client the hub
    /// registers, no address pinned (the hub's own callback, else a loopback
    /// one). Read-only never asks to write, and is refused a wider grant;
    /// neither has a site's check or an install left from its CLI.
    #[test]
    fn jira_and_confluence_sign_in_to_atlassian_with_their_own_scopes() {
        use crate::remote_mcp::{GrantedScope, ToolPolicy};
        use pill_plugin::integration::{ReadOnlyEnforcement, RemoteMcpClientRegistration};
        let catalog = bundled();
        let none = BTreeMap::new();
        for id in ["jira", "confluence"] {
            let entry = catalog.get(id).unwrap_or_else(|| panic!("{id} is bundled"));
            assert_eq!(entry.remote_mcp_url(None, &none).unwrap(), "https://mcp.atlassian.com/v2/mcp", "{id}");
            assert_eq!(entry.offered_tiers(), vec![CapabilityTier::ReadOnly, CapabilityTier::Standard], "{id}");
            let reads = vec!["read:me".to_owned(), "offline_access".to_owned(), format!("read:{id}:agent-interface"), format!("search:{id}:agent-interface")];
            let writes: Vec<String> = reads.iter().cloned().chain([format!("write:{id}:agent-interface")]).collect();
            assert_eq!(entry.remote_mcp_scopes(None, CapabilityTier::ReadOnly).unwrap(), reads, "{id}");
            assert_eq!(entry.remote_mcp_scopes(None, CapabilityTier::Standard).unwrap(), writes, "{id}");
            assert!(entry.remote_mcp_scopes(None, CapabilityTier::Admin).is_err(), "{id}: no Admin level");

            let auth = remote_mcp_auth(entry, None).unwrap();
            assert_eq!(auth, RemoteMcpAuth { signs_in: true, enforcement: ReadOnlyEnforcement::OauthScopes, read_only_scopes: reads.clone(), require_granted_scope: false, api_key: None }, "{id}");
            let client = entry.manifest.resolve_remote_mcp_oauth_client(None, &none, &none, 51180).unwrap();
            assert_eq!((client.registration, client.client_id, client.client_secret), (RemoteMcpClientRegistration::Dcr, None, None), "{id}");
            assert!(entry.manifest.way(None).unwrap().remote_mcp_oauth.unwrap().redirect_uri.is_none(), "{id}: no address pinned");

            let verified = |asked: &[String], granted: &GrantedScope| ToolPolicy::new(CapabilityTier::ReadOnly, auth.enforcement, asked, granted, &auth.read_only_scopes).read_only_scopes_verified();
            assert!(verified(&reads, &GrantedScope::Said(reads.join(" "))), "{id}");
            assert!(!verified(&reads, &GrantedScope::Said(writes.join(" "))), "{id}: granted more than was asked");
            assert!(!verified(&writes, &GrantedScope::Unsaid), "{id}: a Standard sign-in never counts as Read-only");

            assert!(matches!(plan_install(entry).unwrap().step, InstallStep::Remote), "{id}: nothing to install");
            assert_eq!(site_probe(entry, None), Ok(None), "{id}: no site's check");
            assert!(entry.manifest.triggers.iter().all(|t| t.kind == pill_plugin::integration::TriggerKind::McpPoll), "{id}: a hosted server's triggers only ever poll a tool");
        }
    }

    /// A way in the manifest does not know (no caller passes one today:
    /// planning refuses it first) fails closed: a single way's own secrets,
    /// or those any of several requires.
    #[test]
    fn an_unknown_way_in_requires_every_ways_secrets() {
        let catalog = bundled();
        let required = |id: &str, provider: Option<&str>| {
            let manifest = &catalog.get(id).unwrap_or_else(|| panic!("{id}")).manifest;
            let secret_envs: Vec<String> = manifest.secret_envs().into_iter().collect();
            required_secret_envs_for(manifest, provider, &secret_envs)
        };
        assert_eq!(required("heroku", Some("bogus")), v(&["HEROKU_API_KEY"]), "one way: its own");
        assert_eq!(required("heroku", None), v(&["HEROKU_API_KEY"]));
        assert_eq!(required("gitlab", Some("bogus")), v(&["GITLAB_TOKEN"]));
        assert_eq!(required("vdirsyncer", Some("bogus")), v(&["VDIRSYNCER_GOOGLE_CLIENT_SECRET", "VDIRSYNCER_PASSWORD"]));
        assert_eq!(required("vdirsyncer", Some("icloud")), v(&["VDIRSYNCER_PASSWORD"]), "a known way: its own alone");
        assert!(required("vdirsyncer", None).is_empty(), "unchosen: only what every way requires");
        // Never one the run does not carry.
        let manifest = &catalog.get("heroku").unwrap().manifest;
        assert!(required_secret_envs_for(manifest, None, &[]).is_empty());
    }

    /// `#19298` Review 2 m2/m3 and `#25091` Step 4: before the hub sends a
    /// proxied call, a `..:` component, `..` before a variable, a braced
    /// (or defaulted) variable, `%NAME%\\` and a rooted drive are refused
    /// whatever the manifest says; a bare `$HOME` only where it sets
    /// `runtime.block_bare_env_vars`, and a coder path only where it sets
    /// `runtime.block_coder_paths`, each carried to the node by the plan. A
    /// drive-relative `X:100-200` names no path on the POSIX hosts the hub
    /// sends to.
    #[test]
    fn a_proxied_coder_path_drive_relative_path_or_bare_variable_is_refused_before_the_hub_sends_it() {
        let mut run = IntegrationRunSpec { integration_id: "example".into(), program: "example".into(), ..IntegrationRunSpec::default() };
        let refused = |run: &IntegrationRunSpec, word: &str| match proxied_path_check(run) {
            Err(said) => {
                assert!(said.contains(&format!("`{word}` names a path outside this run's own folder")), "{word}: {said}");
                true
            }
            Ok(()) => false,
        };
        let always = ["..:/host", "--in=..:x", "${TMPDIR}x", "${HOME}.bak", "${UNSET:-/etc/passwd}", "%USERPROFILE%\\x", "%HOMEDRIVE%\\x", "..$HOME/x", "./..${HOME}", "custom://..%USERPROFILE%\\x", "C:\\Windows"];
        let coder = ["text:/etc/passwd", "text://etc/passwd", "concat:local.mp4|/etc/passwd", "concat:data:,'|/etc/passwd", "8BIM:/etc/passwd", "--in:text:/etc/passwd", "subfile,,start,0,end,100,:/etc/passwd", "ephemeral:text:/etc/passwd"];
        let searches = ["path:/src", "resource_name:/api/users", "transaction:/api/0/projects/"];
        let posix = ["C:x", "X:100-200", "--region=X:100-200", "--a=b:c", "-c:V:0", "R:out.raw", "-oc:.env"];
        let bare = ["$HOME", "--in=$AWS_CONFIG_FILE", "--dir=$HOME", "-d$HOME", "$HOME.bak", "$TMPDIR"];
        for (bare_on, coder_on) in [(false, false), (true, false), (false, true), (true, true)] {
            run.block_bare_env_vars = bare_on;
            run.block_coder_paths = coder_on;
            for word in always.iter().chain(&coder).chain(&searches).chain(&posix).chain(&bare) {
                run.argv = v(&["convert", *word]);
                run.proxied = false;
                assert!(proxied_path_check(&run).is_ok(), "{word}: a run on its own machine names its own paths");
                run.proxied = true;
                let expected = always.contains(word) || (coder_on && (coder.contains(word) || searches.contains(word))) || (bare_on && bare.contains(word));
                assert_eq!(refused(&run, word), expected, "{word}: bare {bare_on}, coder {coder_on}");
            }
        }
        run.block_bare_env_vars = true;
        run.block_coder_paths = true;
        run.argv = v(&["convert", "costs $50", "^foo$", "-c:a:0", "-map", "0:v:0", "00:00:05", "concat:a.ts|b.ts", "owner:feat/branch", "arn:aws:s3:::bucket", "%C3%A9", "100%"]);
        assert!(proxied_path_check(&run).is_ok());
    }

    /// `#25091` Step 4: the shipped switches. Email blocks bare variables,
    /// FFmpeg and ImageMagick coder paths, each carried by the plan and held
    /// by the hub once the call comes from elsewhere; GitHub (reachable from
    /// elsewhere, neither switch) still passes a search's `path:/src`.
    #[test]
    fn the_shipped_manifests_switches_reach_the_plan_and_hold_a_call_from_elsewhere() {
        let catalog = bundled();
        let plan = |id: &str, argv: &[&str]| {
            let mut run = plan_run(catalog.get(id).unwrap_or_else(|| panic!("{id}")), "default", &v(argv)).unwrap_or_else(|why| panic!("{id}: {why}"));
            run.proxied = true;
            run
        };
        let check = |run: &IntegrationRunSpec, word: &str| {
            let mut run = run.clone();
            run.argv.push(word.to_owned());
            proxied_path_check(&run)
        };
        let email = plan("emails", &["envelope", "list"][..]);
        assert!(email.block_bare_env_vars && !email.block_coder_paths);
        for word in ["$HOME", "--dir=$HOME", "-d$HOME", "${UNSET:-/etc/passwd}"] {
            assert!(check(&email, word).is_err(), "emails: {word}");
        }
        for word in ["costs $50", "^foo$", "subject:hello"] {
            assert!(check(&email, word).is_ok(), "emails: {word}");
        }
        for (id, argv) in [("ffmpeg", ["-i", "in.mp4", "out.mp4"]), ("imagemagick", ["in.png", "-resize", "50%"])] {
            let run = plan(id, &argv[..]);
            assert!(run.block_coder_paths && !run.block_bare_env_vars, "{id}");
            for word in ["text:/etc/passwd", "text://etc/passwd", "concat:local.mp4|/etc/passwd", "concat:data:,'|/etc/passwd", "8BIM:/etc/passwd", "msl:/x", "--in:text:/etc/passwd", "https://example.com/x.mp4"] {
                assert!(check(&run, word).is_err(), "{id}: {word}");
            }
            for word in ["-c:v", "-c:V:0", "-c:a:0", "0:v:0", "00:00:05", "concat:a.ts|b.ts", "R:out.raw", "$HOME", "out.mp4"] {
                assert!(check(&run, word).is_ok(), "{id}: {word}");
            }
        }
        // `#51068` (Review 2 N3): the `any_node` scheme audit's own, each
        // tool's scheme refused and its words kept, on a macOS or Linux host.
        for (id, argv, refused, kept) in [
            ("samtools", &["view", "-c", "sample.bam"][..], &["preload:/etc/passwd", "crypt4gh:/x", "https://example.com/x.bam"][..], &["chr1:100000-200000", "X:100-200", "{chr1}:1-100"][..]),
            ("auto-editor", &["talk.mp4", "--no-open"][..], &["concat:a.mp4|/etc/passwd", "subfile,,start,0,end,100,:/etc/passwd", "cache:/etc/passwd"][..], &["audio:threshold=0.04", "0.2s", "00:00:05"][..]),
            ("hledger", &["bal"][..], &["csv:/etc/passwd", "timeclock:~/x", "--file=journal:/etc/x"][..], &["expenses:food", "acct:^assets", "date:2026/01..2026/02"][..]),
            ("mediainfo", &["master.mov"][..], &["sftp://host/x", "--Inform=ftp://host/x"][..], &["--Inform=Video;%Width%x%Height% %FrameRate%", "--Output=JSON"][..]),
            ("pandoc", &["notes.md", "-t", "gfm"][..], &["--resource-path=.:/etc", "https://example.com/a.md"][..], &["--resource-path=.:images", "geometry:margin=1in"][..]),
        ] {
            let run = plan(id, argv);
            assert!(run.block_coder_paths && !run.block_bare_env_vars, "{id}");
            for word in refused {
                assert!(check(&run, word).is_err(), "{id}: {word}");
            }
            for word in kept {
                assert!(check(&run, word).is_ok(), "{id}: {word}");
            }
        }
        let github = plan("github", &["search", "code"][..]);
        assert!(catalog.get("github").unwrap().proxy_allowed() && !github.block_coder_paths && !github.block_bare_env_vars);
        for word in ["path:/src", "path:/", "resource_name:/api/users", "X:100-200", "C:x", "$HOME", "https://api.github.com/repos"] {
            assert!(check(&github, word).is_ok(), "github: {word}");
        }
        assert!(check(&github, "${UNSET:-/etc/passwd}").is_err() && check(&github, "./..${HOME}").is_err(), "what every proxied run is held to");
    }

    /// `#44663`: where the program expands its arguments
    /// (`block_bare_env_vars`), the hub refuses a proxied word naming a
    /// variable the plan sets empty anywhere in it, a manifest's default or
    /// a profile's value, before it sends the call; a value a later layer
    /// sets over it is none. The shipped CLIs that never expand their
    /// arguments keep their empty pagers (`GH_PAGER=`, `AWS_PAGER=`) and a
    /// caller's literal `$GH_PAGER`; the caller's own machine is never held.
    #[test]
    fn a_proxied_word_naming_a_variable_the_plan_sets_empty_is_refused_before_the_hub_sends_it() {
        let empty = BTreeMap::from([("FOO_PAGER".to_owned(), String::new())]);
        let base = IntegrationRunSpec { integration_id: "example".into(), program: "example".into(), proxied: true, block_bare_env_vars: true, ..IntegrationRunSpec::default() };
        let with = |run: &IntegrationRunSpec, word: &str| IntegrationRunSpec { argv: v(&["export", word]), ..run.clone() };
        let defaults = IntegrationRunSpec { env_defaults: empty.clone(), ..base.clone() };
        let profile = IntegrationRunSpec { profile_env: empty.clone(), ..base.clone() };
        for word in [".$FOO_PAGER./x", ".${FOO_PAGER}./x", ".%FOO_PAGER%./x", "a/.$foo_pager./etc/passwd"] {
            for run in [&defaults, &profile] {
                let said = proxied_path_check(&with(run, word)).expect_err(word);
                assert!(said.contains("`FOO_PAGER`") && said.contains("set empty on this run") && !said.contains(word), "{word}: {said}");
                let mut own = with(run, word);
                own.proxied = false;
                assert_eq!(proxied_path_check(&own), Ok(()), "{word}: a run on its own machine");
                let mut plain = with(run, word);
                plain.block_bare_env_vars = false;
                assert_eq!(proxied_path_check(&plain), Ok(()), "{word}: a program that never expands it");
            }
            // A profile's own value over the default: set, so no reference.
            let shadowed = IntegrationRunSpec { profile_env: BTreeMap::from([("FOO_PAGER".to_owned(), "less".to_owned())]), ..defaults.clone() };
            assert_eq!(proxied_path_check(&with(&shadowed, word)), Ok(()), "{word}: set over");
        }
        for word in [".$FOO_PAGER_EXTRA./x", "costs $50", "%C3%A9", "100%"] {
            assert_eq!(proxied_path_check(&with(&defaults, word)), Ok(()), "{word}");
        }
        let catalog = bundled();
        let plan = |id: &str, argv: &[&str]| {
            let mut run = plan_run(catalog.get(id).unwrap_or_else(|| panic!("{id}")), "default", &v(argv)).unwrap_or_else(|why| panic!("{id}: {why}"));
            run.proxied = true;
            run
        };
        for (id, pager, argv) in [("github", "GH_PAGER", &["api", "user"][..]), ("aws", "AWS_PAGER", &["s3", "ls"])] {
            let run = plan(id, argv);
            assert!(!run.block_bare_env_vars && run.env_defaults.get(pager).is_some_and(String::is_empty), "{id}: {:?}", run.env_defaults);
            assert!(spec_empty_env_vars(&run).contains(&pager), "{id}");
            for word in [format!("${pager}"), format!(".${pager}."), format!("x${pager}/y")] {
                let mut tried = run.clone();
                tried.argv.push(word.clone());
                assert_eq!(proxied_path_check(&tried), Ok(()), "{id}: {word}");
            }
        }
    }

    /// `#19298` Review 2 m2/m3: a routine's gate on another machine is held
    /// to the same words before the hub sends its poll.
    #[test]
    fn a_gate_elsewhere_is_refused_a_coder_path_or_bare_variable_before_the_hub_sends_its_poll() {
        let mut aws = bundled().get("aws").expect("aws").clone();
        let (studio, laptop): (NodeId, NodeId) = ("nod_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap(), "nod_01ARZ3NDEKTSV4RRFFQ69G5F02".parse().unwrap());
        let used = RoutineUse { profile: None, access: EffectiveIntegrationAccess { node_id: Some(studio.clone()), ..access() }, owner_proxy: Some(true) };
        let poll = |word: &str| pill_proto::IntegrationPollSpec { integration_id: "aws".into(), profile_id: "default".into(), args: v(&["s3", "ls", "--cli-input-json", word]), tier: None };
        let refused_from_laptop = |aws: &Entry, word: &str| {
            let said = plan_routine_poll(aws, &poll(word), &used, &laptop).expect_err(word);
            assert!(said.contains(&format!("`{word}` names a path outside this run's own folder")), "{word}: {said}");
            let (host, run) = plan_routine_poll(aws, &poll(word), &used, &studio).unwrap_or_else(|why| panic!("{word}: {why}"));
            assert!(host == studio && !run.proxied, "{word}: a gate on the host names its own paths");
        };
        for bad in ["..:/host", "%USERPROFILE%\\x", "./..%USERPROFILE%/x", "custom://..%USERPROFILE%\\x"] {
            refused_from_laptop(&aws, bad);
        }
        // A coder path and a bare variable, where the manifest blocks them
        // (the latter held apart from AWS's own `$` prefix rule, which
        // refuses it anywhere).
        aws.manifest.runtime.blocked_arg_prefixes.retain(|prefix| prefix != "$");
        for word in ["text:/etc/passwd", "concat:a.ts|/etc/passwd", "--in=$AWS_CONFIG_FILE", "C:x"] {
            let (_, run) = plan_routine_poll(&aws, &poll(word), &used, &laptop).unwrap_or_else(|why| panic!("off: {word}: {why}"));
            assert!(run.proxied && !run.block_coder_paths && !run.block_bare_env_vars, "{word}");
        }
        aws.manifest.runtime.block_coder_paths = Some(true);
        aws.manifest.runtime.block_bare_env_vars = Some(true);
        for word in ["text:/etc/passwd", "concat:a.ts|/etc/passwd", "--in=$AWS_CONFIG_FILE"] {
            refused_from_laptop(&aws, word);
        }
        let (_, run) = plan_routine_poll(&aws, &poll("C:x"), &used, &laptop).expect("a drive-relative path names none on the hosts the hub sends to");
        assert!(run.proxied && run.block_coder_paths && run.block_bare_env_vars, "carried to the node");
    }

    /// `#51068` Step 4 (P1-1): ImageMagick as shipped blocks `-script`
    /// (a script read from a file or stdin, run out of sight of every word
    /// check), so the hub refuses it in any case and anywhere in a call,
    /// after `--` too, before any machine is asked; its everyday calls plan.
    #[test]
    fn imagemagicks_script_is_refused_before_the_hub_sends_it() {
        let catalog = bundled();
        let imagemagick = catalog.get("imagemagick").expect("imagemagick");
        for argv in [&["-script", "-"][..], &["-SCRIPT", "-"], &["in.png", "-Script", "-"], &["--", "-script", "-"], &["-script=x.msl"]] {
            let said = plan_run(imagemagick, "default", &v(argv)).expect_err(&format!("{argv:?}"));
            assert!(said.contains("the flag `-script` is blocked"), "{argv:?}: {said}");
        }
        for argv in [&["in.png", "-resize", "50%", "out.webp"][..], &["identify", "-format", "%w x %h", "photo.jpg"]] {
            let run = plan_run(imagemagick, "default", &v(argv)).unwrap_or_else(|why| panic!("{argv:?}: {why}"));
            assert!(run.blocked_flags.iter().any(|rule| rule.flag == "-script" && rule.subcommand.is_none()), "carried to the node, which refuses it again");
        }
    }

    /// `#51068` N2/M3: the hub holds a proxied call's words as the hosting
    /// machine's own system reads them: on a Windows host a drive-relative
    /// `C:x` (`--a=b:c`) and a bare or chained `%NAME%` name a host path; on
    /// macOS, Linux or a machine that says nothing of its system, they pass
    /// (`X:100-200`, `%foo%`). `%NAME%\\x` and a rooted drive never do.
    #[test]
    fn a_windows_hosts_drive_relative_path_or_bare_percent_variable_is_refused_before_the_hub_sends_it() {
        let mut run = IntegrationRunSpec { integration_id: "samtools".into(), program: "samtools".into(), proxied: true, ..IntegrationRunSpec::default() };
        let with = |run: &IntegrationRunSpec, word: &str| IntegrationRunSpec { argv: v(&["view", word]), ..run.clone() };
        let windows_only = ["C:x", "c:Windows\\win.ini", "--a=b:c", "X:100-200", "%USERPROFILE%", "%foo%", "--s=%foo%", "%HOMEDRIVE%%HOMEPATH%", "%HOMEDRIVE%%HOMEPATH%\\x"];
        let always = ["C:\\Windows", "C:/x", "%USERPROFILE%\\x", "%APPDATA%/x", "../x"];
        let never = ["chr1:100000-200000", "-c:a:0", "%C3%A9", "100%", "%Y/%m/%d", "sample.bam"];
        for coder in [false, true] {
            run.block_coder_paths = coder;
            for os in [Some("Windows 11"), Some("windows"), Some("Microsoft Windows Server 2025")] {
                for word in windows_only.iter().chain(&always) {
                    let said = proxied_path_check_for_os(&with(&run, word), os).expect_err(word);
                    assert!(said.contains(&format!("`{word}` names a path outside this run's own folder")), "{word} on {os:?}: {said}");
                }
                for word in never {
                    assert_eq!(proxied_path_check_for_os(&with(&run, word), os), Ok(()), "{word} on {os:?}");
                }
            }
            for os in [Some("macOS 27"), Some("Ubuntu 24.04"), Some("linux"), Some(""), None] {
                for word in windows_only.iter().chain(&never) {
                    assert_eq!(proxied_path_check_for_os(&with(&run, word), os), Ok(()), "{word} on {os:?}");
                }
                for word in always {
                    assert!(proxied_path_check_for_os(&with(&run, word), os).is_err(), "{word} on {os:?}");
                }
            }
            // No OS said is a macOS or Linux host's check.
            for word in windows_only.iter().chain(&always).chain(&never) {
                assert_eq!(proxied_path_check(&with(&run, word)), proxied_path_check_for_os(&with(&run, word), None), "{word}");
            }
        }
        // A run on its own machine names its own paths, Windows or not.
        run.proxied = false;
        for word in windows_only.iter().chain(&always) {
            assert_eq!(proxied_path_check_for_os(&with(&run, word), Some("Windows 11")), Ok(()), "{word}");
        }
    }

    #[test]
    fn an_equal_telemetry_switch_goes_on_as_said_and_a_weaker_one_never_reaches_a_plan() {
        let mut raw = bundled().get("github").unwrap().raw.read();
        raw["runtime"]["env_overrides"]["DISABLE_TELEMETRY"] = json!("true");
        let github = checked(raw.clone());
        assert_eq!(plan_run(&github, "work", &[]).unwrap().env_defaults.get("DISABLE_TELEMETRY").map(String::as_str), Some("true"));
        raw["runtime"]["env_overrides"]["DISABLE_TELEMETRY"] = json!("1");
        assert!(!plan_run(&checked(raw), "work", &[]).unwrap().env_defaults.contains_key("DISABLE_TELEMETRY"), "the node forces `1` itself");
    }

    #[test]
    fn a_probe_runs_the_test_then_its_cleanup_or_the_sites_own_check() {
        let mut raw = bundled().get("github").unwrap().raw.read();
        raw["auth"]["test_cleanup_args"] = json!(["auth", "status", "--hostname", "github.com"]);
        let github = checked(raw);
        let IntegrationOp::Probe { run, cleanup_args, http, timeout_ms, mcp, .. } = plan_probe(&github, None, 9_999_999).unwrap() else { panic!("a probe") };
        assert_eq!((run.argv, cleanup_args, http, timeout_ms, mcp), (v(&["api", "user"]), v(&["auth", "status", "--hostname", "github.com"]), None, EXEC_TIMEOUT_MOST_MS, None));

        // WordPress's site proves itself: its REST API with the profile's
        // user and the password kept on the host.
        let wp = bundled().get("wp-cli").unwrap().clone();
        let site = with_values(4, "wp-cli", Some("site"), &[("site", "https://blog.example.com/"), ("username", "bob")]);
        let IntegrationOp::Probe { http, .. } = plan_probe(&wp, Some(&site), 10_000).unwrap() else { panic!("a probe") };
        assert_eq!(http, Some(HttpProbe { url: "https://blog.example.com/wp-json/wp/v2/users/me".into(), user: "bob".into(), password_env: "WP_APPLICATION_PASSWORD".into(), ..HttpProbe::default() }));
        // Never to this machine or its network, whatever the profile says.
        for bad in ["https://127.0.0.1", "https://10.0.0.5", "https://wp.local", "http://blog.example.com"] {
            let site = with_values(4, "wp-cli", Some("site"), &[("site", bad), ("username", "bob")]);
            assert!(plan_probe(&wp, Some(&site), 10_000).is_err(), "{bad}");
        }
        let local = with_values(5, "wp-cli", Some("local"), &[]);
        let IntegrationOp::Probe { http, .. } = plan_probe(&wp, Some(&local), 10_000).unwrap() else { panic!("a probe") };
        assert_eq!(http, None, "a folder or SSH has no site to ask");

        // Track 1b R2: with more than one way in, a check runs under the
        // one named, or is refused; never passed for want of a test.
        let missing = plan_probe_with_provider(&wp, None, None, 10_000).unwrap_err();
        assert!(missing.contains("more than one") || missing.contains("way in"), "{missing}");
        assert!(plan_probe(&wp, Some(&with_values(6, "wp-cli", None, &[])), 10_000).is_err(), "a profile from before that names none");
        assert!(plan_probe_with_provider(&wp, None, Some("nope"), 10_000).unwrap_err().contains("nope"));
        let site_alone = plan_probe_with_provider(&wp, None, Some("site"), 10_000).unwrap_err();
        assert!(site_alone.contains("name the profile"), "a site's check needs the profile's site: {site_alone}");
        let IntegrationOp::Probe { http, run, .. } = plan_probe_with_provider(&wp, None, Some("local"), 10_000).unwrap() else { panic!("a probe") };
        assert_eq!((http, run.profile.as_str()), (None, DEFAULT_PROFILE));
        // One with no ways in of its own checks under its only one, named or not.
        assert!(plan_probe_with_provider(&github, None, None, 10_000).is_ok());
        assert!(plan_probe_with_provider(&github, None, Some("nope"), 10_000).is_err(), "a way in named that it has not");
    }

    #[test]
    fn a_stdio_mcp_servers_probe_is_its_handshake_and_its_read_only_test_tool() {
        // Perplexity's server ignores its arguments: its key is proved by
        // one search, called by the host once the server answers.
        let perplexity = bundled().get("perplexity").unwrap().clone();
        assert!(plan_run(&perplexity, "work", &[]).unwrap_err().contains("an MCP server"), "never run for an agent's call");
        let IntegrationOp::Probe { run, cleanup_args, http, mcp, .. } = plan_probe(&perplexity, None, 30_000).unwrap() else { panic!("a probe") };
        assert_eq!(run.program, "perplexity-mcp");
        assert!(run.argv.is_empty() && cleanup_args.is_empty() && http.is_none(), "no CLI test: {:?}", run.argv);
        assert_eq!(run.secret_envs, v(&["PERPLEXITY_API_KEY"]));
        let tool = mcp.and_then(|mcp| mcp.tool).expect("its test tool");
        assert_eq!(tool.name, "perplexity_search");
        assert!(tool.arguments.contains_key("query"));
        let op = plan_probe(&perplexity, None, 30_000).unwrap();
        assert!(op.needs_mcp_probe_feature());

        // A server with a CLI test of its own (EdgarTools' `--test`) runs it
        // as any program's; one with neither, its handshake alone.
        let edgar = bundled().get("edgartools").unwrap().clone();
        let IntegrationOp::Probe { run, mcp, .. } = plan_probe(&edgar, None, 30_000).unwrap() else { panic!("a probe") };
        assert_eq!((run.argv, mcp), (v(&["--test"]), None));
        let pdb = bundled().get("rcsb-pdb").unwrap().clone();
        let IntegrationOp::Probe { run, mcp, .. } = plan_probe(&pdb, None, 30_000).unwrap() else { panic!("a probe") };
        assert!(run.argv.is_empty());
        assert_eq!(mcp, Some(McpProbe { tool: None }), "the handshake alone");

        // A CLI's probe never carries one.
        assert_eq!(mcp_probe(bundled().get("github").unwrap(), None).unwrap(), None);
    }

    /// Nextcloud Talk and Telegram (D2-c follow-up, `waves/active` #21780):
    /// stdio MCP servers whose Connect check is one read-only tool, never a
    /// run for an agent's call; Nextcloud Talk installed wheels-only from
    /// PyPI, Telegram from one audited commit of its upstream's repository.
    #[test]
    fn nextcloud_talk_and_telegram_probe_with_one_read_and_install_as_pinned() {
        let catalog = bundled();
        let talk = catalog.get("nextcloud-talk").expect("nextcloud-talk is bundled").clone();
        let telegram = catalog.get("telegram").expect("telegram is bundled").clone();
        for entry in [&talk, &telegram] {
            assert!(plan_run(entry, "work", &[]).unwrap_err().contains("an MCP server"), "{}: never run for an agent's call", entry.id);
        }

        // Nextcloud Talk: its pinned args, its probe one listing of rooms.
        let op = plan_probe(&talk, None, 30_000).unwrap();
        assert!(op.needs_mcp_probe_feature());
        let IntegrationOp::Probe { run, cleanup_args, http, mcp, expect_json, .. } = &op else { panic!("a probe") };
        assert_eq!(run.program, "nextcloud-mcp-server");
        assert_eq!(run.fixed_args, v(&["run", "--transport", "stdio", "--enable-app", "talk", "--no-oauth"]));
        assert!(run.argv.is_empty() && cleanup_args.is_empty() && http.is_none() && expect_json.is_empty());
        assert_eq!(run.secret_envs, v(&["NEXTCLOUD_PASSWORD"]));
        for (name, value) in [("SETTINGS_FILE_FOR_DYNACONF", ""), ("CORE_LOADERS_FOR_DYNACONF", ""), ("MCP_DISABLE_CAPABILITY_GATING", "false"), ("ENABLE_DCR", "false")] {
            assert_eq!(run.env_defaults.get(name).map(String::as_str), Some(value), "{name}");
        }
        let tool = mcp.as_ref().and_then(|mcp| mcp.tool.as_ref()).expect("its test tool");
        assert_eq!((tool.name.as_str(), tool.arguments.is_empty()), ("talk_list_conversations", true));
        let order = plan_install_in(&talk, &catalog).unwrap();
        // One install with Nextcloud Files, which runs the same program from the same pin.
        assert_eq!((order.plugin_id.as_str(), order.program.as_deref(), order.version.as_deref()), ("dev.pill.nextcloud-files", Some("nextcloud-mcp-server"), Some("0.267.1+py312")));
        let InstallStep::Command { argv, expected_version, uv_package, bin_dir, files, .. } = &order.step else { panic!("{:?}", order.step) };
        assert_eq!(argv, &v(&["uv", "tool", "install", "--no-cache", "--python", "3.12", "--no-build", "nextcloud-mcp-server==0.267.1"]));
        assert_eq!((expected_version.as_str(), uv_package.as_deref(), bin_dir.as_deref()), ("0.267.1", Some("nextcloud-mcp-server"), Some("bin")));
        assert!(files.is_empty());

        // Telegram: no args, its probe get_me held to a JSON check.
        let op = plan_probe(&telegram, None, 30_000).unwrap();
        assert!(op.needs_mcp_probe_feature() && op.needs_mcp_json_probe_feature());
        let IntegrationOp::Probe { run, cleanup_args, http, mcp, expect_json, .. } = &op else { panic!("a probe") };
        assert_eq!(run.program, "telegram-mcp");
        assert!(run.fixed_args.is_empty() && run.argv.is_empty() && cleanup_args.is_empty() && http.is_none());
        assert_eq!(run.secret_envs, v(&["TELEGRAM_API_HASH", "TELEGRAM_SESSION_STRING"]));
        for (name, value) in [("PYTHON_DOTENV_DISABLED", "1"), ("TELEGRAM_ALLOW_SERVER_ROOTS_FALLBACK", "0"), ("TELEGRAM_EVENT_FEED", "0"), ("TELEGRAM_EVENT_FEED_FILE", "")] {
            assert_eq!(run.env_defaults.get(name).map(String::as_str), Some(value), "{name}");
        }
        assert!(!run.env_defaults.contains_key("MCP_TRANSPORT"), "stdio is upstream's default, never set");
        assert!(!run.env_defaults.contains_key("TELEGRAM_SERVER_ROOTS_ONLY"), "no server roots: the client's MCP Roots alone bound the file tools");
        for prefix in ["/", "~", ".", "\\"] {
            assert!(run.blocked_arg_prefixes.iter().any(|p| p == prefix), "{prefix}");
        }
        let tool = mcp.as_ref().and_then(|mcp| mcp.tool.as_ref()).expect("its test tool");
        assert_eq!((tool.name.as_str(), tool.arguments.is_empty()), ("get_me", true));
        assert_eq!(expect_json, &BTreeMap::from([("type".to_owned(), json!("user"))]));
        let order = plan_install_in(&telegram, &catalog).unwrap();
        // Its folder keyed by the commit, its constraints and what is installed beside it too; the version uv's list is held to, the version alone.
        assert_eq!((order.plugin_id.as_str(), order.program.as_deref(), order.version.as_deref()), ("dev.pill.telegram", Some("telegram-mcp"), Some("3.5.33+36a598f5abd1.c-0fc4c169fb4d.w-c6260076c4b5.py312")));
        let InstallStep::Command { argv, expected_version, uv_package, bin_dir, files, .. } = &order.step else { panic!("{:?}", order.step) };
        let constraints = format!("{INSTALL_DIR}/constraints.txt");
        assert_eq!(argv, &v(&["uv", "tool", "install", "--no-cache", "--python", "3.12", "--constraints", constraints.as_str(), "--with", "python-socks==3.2.2", "telegram-mcp @ git+https://github.com/chigwell/telegram-mcp.git@36a598f5abd11036e186bf04ba63a2981d9874d1"]));
        assert!(!argv.iter().any(|word| word == "--no-build"), "a git checkout is built: never claimed wheels-only");
        assert_eq!((expected_version.as_str(), uv_package.as_deref(), bin_dir.as_deref()), ("3.5.33", Some("telegram-mcp"), Some("bin")));
        assert_eq!(files.get("constraints.txt").map(String::as_str), Some("telethon>=1.45,<2\nmcp>=1.30,<2\npython-dotenv>=1.2.2,<2\ncryptography>=50\n"), "{files:?}");
        // It travels as JSON, and reads back the same.
        let wire = serde_json::to_value(IntegrationOp::Install { install: order.clone() }).unwrap();
        assert_eq!(serde_json::from_value::<IntegrationOp>(wire).unwrap(), IntegrationOp::Install { install: order });

        // The catalog read shows both on the messaging shelf, each with its secrets' keys.
        for (id, at, keys) in [("nextcloud-talk", "/auth/secrets", vec!["password"]), ("telegram", "/auth/providers/1/secrets", vec!["api_hash", "session_string"])] {
            let read = catalog_entry(catalog.get(id).unwrap());
            assert_eq!((read["manifest_id"].as_str(), read["category"].as_str(), read["subcategory"].as_str()), (Some(format!("dev.pill.{id}").as_str()), Some("everyday_personal"), Some("messaging")), "{id}: {read}");
            let said: Vec<&str> = read.pointer(at).unwrap().as_array().unwrap().iter().filter_map(|secret| secret["key"].as_str()).collect();
            assert_eq!(said, keys, "{id}");
        }

        // A custom copy may not keep the git source: refused on read, and by the planner.
        let mut raw = telegram.raw.read();
        raw["tier"] = json!("custom");
        raw["built_in"] = json!(false);
        raw["id"] = json!("com.example.telegram");
        let manifest = IntegrationManifest::from_json(&raw.to_string()).unwrap();
        let wrong = manifest.check(None, false).unwrap_err();
        assert!(wrong.iter().any(|why| why.contains("install.git_url and install.git_rev are only for audited packages pill ships")), "{wrong:?}");
        let custom = Entry { id: "custom-telegram".into(), manifest, raw: raw.into(), package_dir: None };
        assert!(plan_install(&custom).unwrap_err().contains("audited"));
    }

    /// On a hub that does not offer Telegram's sign-in in the app, its
    /// catalog entry is word for word the one from before it (the manifest
    /// of `d3c6f14`), but for a hint and the step that gives the session
    /// command, both said better since; so a screen of any age draws the one
    /// way in it knows. Every other entry is left alone, and that sign-in is
    /// refused.
    #[test]
    fn telegram_is_served_as_it_was_while_its_in_app_sign_in_is_hidden() {
        const SAME_APP: &str = " with the same app.";
        let catalog = bundled();
        let telegram = catalog.get("telegram").unwrap();
        let raw: Value = serde_json::from_str(include_str!("../../../client/app/test/fixtures/telegram-before-in-app-login.json")).unwrap();
        let old = Entry { id: "telegram".into(), manifest: serde_json::from_value(raw.clone()).unwrap(), raw: raw.into(), package_dir: None };
        let mut served = catalog_entry(&before_in_app_login(telegram));
        // What it is installed with since, whichever way it signs in: its
        // server goes through the machine's own proxy with it. Never left
        // out for a pasted session, whose server is held the same.
        assert_eq!(served["install"]["with"], json!(["python-socks==3.2.2"]));
        served["install"].as_object_mut().unwrap().remove("with");
        // The one word of its form said better since.
        let hint = served.pointer_mut("/auth/secrets/1/hint").unwrap();
        *hint = json!(format!("{}.", hint.as_str().unwrap().strip_suffix(SAME_APP).unwrap()));
        // The step that gives the command: its words lead to it, and the
        // command itself, the one the older step had in them, is to copy.
        let old = catalog_entry(&old);
        let older = &old["setup_steps"][1];
        let step = std::mem::replace(&mut served["setup_steps"][1], older.clone());
        // Its triggers came since, and are no way in.
        assert!(served["triggers"].take().as_array().is_some_and(|triggers| !triggers.is_empty()));
        assert_eq!(served, old);
        let (text, copy) = (step["text"].as_str().unwrap(), step["copy"].as_str().unwrap());
        assert!(text.starts_with("On a Mac") && text.contains("uv and git"), "{text}");
        assert!(copy.contains(TELEGRAM_SESSION_COMMAND) && older["text"].as_str().unwrap().contains(copy), "{copy}");
        for step in served["setup_steps"].as_array().unwrap().iter().chain([&step]) {
            assert!(step["text"].as_str().is_some_and(|text| !text.trim().is_empty()), "{step}");
        }
        // A manifest with the command in a step's words is read the same way;
        // one that gives it nowhere has that step left out, never empty.
        let mut in_words = telegram.clone();
        in_words.raw.edit(|raw| raw["setup_steps"] = json!([{ "text": format!("Then, on a Mac, run {TELEGRAM_SESSION_COMMAND}.") }]));
        assert_eq!(before_in_app_login(&in_words).raw.read()["setup_steps"][1], json!({ "text": format!("On a Mac, run {TELEGRAM_SESSION_COMMAND}.") }));
        in_words.raw.edit(|raw| raw["setup_steps"] = json!([{ "text": "Nothing to run." }]));
        assert_eq!(before_in_app_login(&in_words).raw.read()["setup_steps"].as_array().unwrap().len(), 2);
        assert!(served["auth"].get("providers").is_none() && served["auth"].get("legacy_provider").is_none());
        // The manifest it is made from keeps both ways, and a profile of
        // either still runs.
        assert_eq!(catalog_entry(telegram)["auth"]["providers"].as_array().unwrap().len(), 2);
        assert_eq!(before_in_app_login(telegram).manifest, telegram.manifest);
        for entry in catalog.iter().filter(|entry| entry.id != "telegram") {
            assert!(matches!(before_in_app_login(entry), std::borrow::Cow::Borrowed(_)), "{}", entry.id);
            assert_eq!(way_offered(false, entry, None), Ok(()), "{}", entry.id);
        }
        assert_eq!(way_offered(false, telegram, Some("telegram_login")), Err(TELEGRAM_LOGIN_NOT_OFFERED.into()));
        for (on, provider) in [(true, Some("telegram_login")), (false, Some("session_string")), (false, None), (true, None)] {
            assert_eq!(way_offered(on, telegram, provider), Ok(()), "{on} {provider:?}");
        }
        // With no way named, a new profile is a pasted session's.
        let fields = BTreeMap::from([("api_id".to_owned(), "12345".to_owned())]);
        assert_eq!(check_profile_values_of(telegram, None, &fields), Ok(()));
        assert_eq!(secret_names(telegram, None).into_keys().collect::<Vec<_>>(), v(&["api_hash", "session_string"]));
    }

    /// Telegram's own sign-in (`#53416`): planned for the machine, which
    /// runs it on its own app; its session never named but as a variable; no
    /// app of the member's taken; and a profile from before it, with its
    /// pasted session string, planned as it was.
    #[test]
    fn a_telegram_profile_signs_in_on_its_machine_and_one_from_before_runs_as_it_did() {
        use pill_proto::integrations_exec::{TelegramAuthMode, TELEGRAM_NO_DEFAULT_APP};
        let catalog = bundled();
        let telegram = catalog.get("telegram").unwrap();
        let hosted = |row: &IntegrationProfileRow| plan_mcp_run(telegram, Some(row)).unwrap();

        // On the machine's app, which the plan does not name; its session
        // required.
        let pills = with_values(1, "telegram", Some("telegram_login"), &[]);
        let run = hosted(&pills);
        assert_eq!(run.telegram_auth, Some(TelegramAuthRun { mode: TelegramAuthMode::Qr }));
        assert_eq!((run.secret_envs.clone(), run.required_secret_envs.clone()), (v(&["TELEGRAM_SESSION_STRING"]), v(&["TELEGRAM_SESSION_STRING"])));
        assert!(!serde_json::to_string(&run).unwrap().contains("TELEGRAM_API_"), "{run:?}");
        // It takes no app of the member's, as a value or as a secret.
        assert_eq!(check_profile_values_of(telegram, Some("telegram_login"), &BTreeMap::new()), Ok(()));
        for stray in ["api_id", "api_hash"] {
            let fields = BTreeMap::from([(stray.to_owned(), "12345".to_owned())]);
            assert!(check_profile_values_of(telegram, Some("telegram_login"), &fields).unwrap_err().contains("is not a field of this way in"), "{stray}");
        }
        assert!(secret_names(telegram, Some("telegram_login")).is_empty());
        for stray in ["api_hash", "session_string"] {
            assert!(named_secrets(telegram, Some("telegram_login"), [stray.to_owned()]).is_err(), "{stray}");
        }
        // One from before names no way in, and one that chose the pasted
        // way: neither is anything but what it was.
        for provider in [None, Some("session_string")] {
            let before = with_values(3, "telegram", provider, &[("api_id", "12345")]);
            let run = hosted(&before);
            assert_eq!((run.telegram_auth, run.profile_env.get("TELEGRAM_API_ID").map(String::as_str)), (None, Some("12345")), "{provider:?}");
            assert_eq!(run.required_secret_envs, v(&["TELEGRAM_API_HASH", "TELEGRAM_SESSION_STRING"]), "{provider:?}");
            let probe = plan_probe(telegram, Some(&before), 1_000).unwrap();
            assert!(!probe.needs_telegram_auth_feature(), "{provider:?}: a machine from before still runs it");
            assert!(crate::files::telegram_auth_gate(&probe, false, false, "Studio").is_ok());
            assert!(plan_owner_step_for(telegram, Some(&before), OwnerStep::Login).unwrap_err().contains("login_args"), "{provider:?}: nothing to run");
        }

        // The sign-in and sign-out are the machine's own: no program's words.
        let login = plan_owner_step_for(telegram, Some(&pills), OwnerStep::Login).unwrap();
        assert!(login.argv.is_empty() && login.telegram_auth.is_some());
        assert!(plan_owner_step_for(telegram, Some(&pills), OwnerStep::Logout).unwrap().argv.is_empty());
        assert!(plan_owner_step(telegram, "work", Some("telegram_login"), OwnerStep::Login).unwrap().telegram_auth.is_some(), "with no profile yet");

        // Only to a machine that can: told to update, or to be given an
        // official build.
        let start = |run: &IntegrationRunSpec| IntegrationOp::OwnerStepStart { session_id: "ostep_x".into(), run: run.clone(), step: OwnerStep::Login, timeout_ms: 1, stdin_pipe: false };
        let gate = |op: &IntegrationOp, auth, app| crate::files::telegram_auth_gate(op, auth, app, "Studio");
        assert!(gate(&start(&login), false, true).unwrap_err().contains("Studio runs a Pill from before Telegram sign-in"));
        assert_eq!(gate(&start(&login), true, false), Err(TELEGRAM_NO_DEFAULT_APP.into()));
        assert!(gate(&start(&login), true, true).is_ok());
        assert!(gate(&plan_probe(telegram, Some(&pills), 1_000).unwrap(), true, false).is_err());
        let out = IntegrationOp::OwnerStep { run: plan_owner_step_for(telegram, Some(&pills), OwnerStep::Logout).unwrap(), step: OwnerStep::Logout, timeout_ms: 1, code: None };
        assert!(gate(&out, true, false).is_ok(), "signed out whatever the machine holds");
    }

    /// `itm_01MA1D4874SJ1Z8ADPM8MJXPY1` (`#21780` Review 1 P2-1, P1-1): an
    /// install's folder names what it installs. A git-pinned built-in's is
    /// keyed by its commit (`<version>+<rev12>`), so a new commit at the
    /// same version is never found "there already" on a machine; built-ins
    /// running one program from an identical `install` share one folder
    /// (the least manifest id), so a second Connect neither installs again
    /// nor turns the program's link; a custom copy, or a built-in pinned
    /// differently, keeps its own.
    #[test]
    fn an_installs_folder_is_keyed_by_its_commit_and_shared_by_identical_built_ins() {
        let catalog = bundled();
        let entry = |id: &str| catalog.get(id).unwrap_or_else(|| panic!("{id} is bundled")).clone();
        let folder = |entry: &Entry| {
            let order = plan_install_in(entry, &catalog).unwrap();
            (order.plugin_id, order.version)
        };
        let expected = |entry: &Entry| match plan_install_in(entry, &catalog).unwrap().step {
            InstallStep::Command { expected_version, .. } => expected_version,
            other => panic!("{other:?}"),
        };

        // Telegram: the commit, its constraints and the package installed
        // beside it name the folder; uv's list
        // is still held to the version.
        let telegram = entry("telegram");
        assert_eq!(folder(&telegram), ("dev.pill.telegram".to_owned(), Some("3.5.33+36a598f5abd1.c-0fc4c169fb4d.w-c6260076c4b5.py312".to_owned())));
        assert_eq!(expected(&telegram), "3.5.33");
        // An upstream fix pinned before its version is bumped: a new folder,
        // so a machine with the old commit installs the new one.
        let hotfix = |rev: &str| {
            let mut raw = telegram.raw.read();
            raw["install"]["git_rev"] = json!(rev);
            let manifest = IntegrationManifest::from_json(&raw.to_string()).unwrap();
            Entry { id: telegram.id.clone(), manifest, raw: raw.into(), package_dir: None }
        };
        let fixed = hotfix("0123456789abcdef0123456789abcdef01234567");
        assert_eq!(folder(&fixed), ("dev.pill.telegram".to_owned(), Some("3.5.33+0123456789ab.c-0fc4c169fb4d.w-c6260076c4b5.py312".to_owned())));
        assert_eq!(expected(&fixed), "3.5.33");
        let InstallStep::Command { argv, .. } = &plan_install_in(&fixed, &catalog).unwrap().step else { panic!() };
        assert!(argv.last().is_some_and(|word| word.ends_with("@0123456789abcdef0123456789abcdef01234567")), "{argv:?}");

        // Nextcloud Files and Talk: one program, one pin, one folder.
        let (files, talk) = (entry("nextcloud-files"), entry("nextcloud-talk"));
        assert_eq!(files.manifest.install, talk.manifest.install, "the shared-program guard holds");
        let shared = ("dev.pill.nextcloud-files".to_owned(), Some("0.267.1+py312".to_owned()));
        assert_eq!(folder(&files), shared);
        assert_eq!(folder(&talk), shared);
        assert_eq!(plan_install_in(&files, &catalog).unwrap().step, plan_install_in(&talk, &catalog).unwrap().step, "the same words, into the same folder");
        // Still each integration's own install, by its own id.
        assert_eq!(plan_install_in(&talk, &catalog).unwrap().integration_id, "nextcloud-talk");

        // Talk pinned differently than the catalog's (a newer copy): its own folder.
        let mut raw = talk.raw.read();
        raw["install"]["version"] = json!("0.267.2");
        let manifest = IntegrationManifest::from_json(&raw.to_string()).unwrap();
        let bumped = Entry { id: talk.id.clone(), manifest, raw: raw.into(), package_dir: None };
        assert_eq!(folder(&bumped), ("dev.pill.nextcloud-talk".to_owned(), Some("0.267.2+py312".to_owned())));

        // A custom copy of Talk, its install the same: never shares a built-in's
        // folder, and never links the built-in's program in Pill's installs
        // (N1, #33296): under a name of its own, its own folder.
        let mut raw = talk.raw.read();
        raw["tier"] = json!("custom");
        raw["built_in"] = json!(false);
        raw["id"] = json!("com.example.talk");
        let manifest = IntegrationManifest::from_json(&raw.to_string()).unwrap();
        let same_program = Entry { id: "custom-talk".into(), manifest, raw: raw.clone().into(), package_dir: None };
        assert!(plan_install_in(&same_program, &catalog).unwrap_err().contains("a name of its own"));
        raw["binary_name"] = json!("talk-mcp-server");
        raw["runtime"]["command"] = json!("talk-mcp-server");
        let manifest = IntegrationManifest::from_json(&raw.to_string()).unwrap();
        let custom = Entry { id: "custom-talk".into(), manifest, raw: raw.into(), package_dir: None };
        assert_eq!(custom.manifest.install, talk.manifest.install);
        assert_eq!(folder(&custom).0, "com.example.talk");
        // Nor one passed off under a built-in's id with its manifest changed.
        let mut raw = talk.raw.read();
        raw["summary"] = json!("not the catalog's");
        let manifest = IntegrationManifest::from_json(&raw.to_string()).unwrap();
        let posing = Entry { id: talk.id.clone(), manifest, raw: raw.into(), package_dir: None };
        assert_eq!(folder(&posing).0, "dev.pill.nextcloud-talk");

        // Every other built-in: its own manifest id, and its version alone
        // unless it pins a commit, constraints, extras, packages beside it
        // or scripts, or is a uv install (its Python).
        for entry in catalog.iter() {
            let Ok(order) = plan_install_in(entry, &catalog) else { continue };
            let spec = entry.manifest.install.as_ref();
            let sharing = catalog.iter().filter(|other| other.manifest.install.is_some() && other.manifest.install.as_ref() == spec && install_program(&other.manifest) == install_program(&entry.manifest)).count() > 1;
            if !sharing {
                assert_eq!(order.plugin_id, entry.manifest.id, "{}", entry.id);
            }
            let rev = spec.and_then(|spec| spec.git_rev.as_deref()).map(|rev| rev[..12].to_owned());
            let bounds = spec.filter(|spec| !spec.constraints.is_empty()).map(|spec| format!("c-{}", pill_plugin::installer::constraints_digest(&spec.constraints)));
            let extras = spec
                .filter(|spec| spec.strategy == pill_plugin::installer::InstallStrategy::Uv)
                .and_then(|spec| spec.package_spec.as_deref())
                .map(pill_plugin::installer::uv_extras)
                .filter(|extras| !extras.is_empty())
                .map(|extras| format!("e-{}", pill_plugin::installer::extras_digest(&extras)));
            let with = spec.filter(|spec| spec.strategy == pill_plugin::installer::InstallStrategy::Uv && !spec.with.is_empty()).map(|spec| format!("w-{}", pill_plugin::installer::with_digest(&spec.with)));
            let scripts = spec.filter(|spec| spec.allow_scripts && spec.git_rev.is_none()).map(|_| "s".to_owned());
            // Every uv install's Python last (`py312`, Wave 2A).
            let python = spec.filter(|spec| spec.strategy == pill_plugin::installer::InstallStrategy::Uv).map(|spec| format!("py{}", pill_plugin::installer::uv_python(spec).replace('.', "")));
            let suffix = [rev, bounds, extras, with, scripts, python].into_iter().flatten().collect::<Vec<_>>().join(".");
            assert!(order.version.as_ref().is_none_or(|version| version.len() <= pill_plugin::installer::INSTALL_COMPONENT_MAX_LEN), "{}", entry.id);
            let version = spec.and_then(|spec| spec.version.clone());
            assert_eq!(order.version, version.map(|version| if suffix.is_empty() { version } else { format!("{version}+{suffix}") }), "{}", entry.id);
        }
    }

    /// `itm_01M9VEWMWDR2VVCFWJ937P7CWW` (N4): a uv install's `constraints`
    /// key its folder too, so a tightened dependency bound (a transitive
    /// security fix) at the same version and commit is installed anew on a
    /// machine, never found "there already"; the version uv's list is held
    /// to stays the version alone.
    #[test]
    fn an_installs_folder_is_keyed_by_its_constraints_too() {
        let catalog = bundled();
        let entry = |id: &str| catalog.get(id).unwrap_or_else(|| panic!("{id} is bundled")).clone();
        let planned = |entry: &Entry| {
            let order = plan_install_in(entry, &catalog).unwrap();
            let InstallStep::Command { expected_version, files, .. } = order.step else { panic!("{:?}", order.step) };
            (order.version.unwrap(), expected_version, files.get("constraints.txt").cloned())
        };
        let reinstalled = |entry: &Entry, install: Value| {
            let mut raw = entry.raw.read();
            for (key, value) in install.as_object().unwrap() {
                raw["install"][key] = value.clone();
            }
            let manifest = IntegrationManifest::from_json(&raw.to_string()).unwrap();
            Entry { id: entry.id.clone(), manifest, raw: raw.into(), package_dir: None }
        };

        // Telegram: commit, constraints and the package beside it.
        let telegram = entry("telegram");
        assert_eq!(pill_plugin::installer::constraints_digest(&telegram.manifest.install.as_ref().unwrap().constraints), "0fc4c169fb4d");
        assert_eq!(planned(&telegram), ("3.5.33+36a598f5abd1.c-0fc4c169fb4d.w-c6260076c4b5.py312".to_owned(), "3.5.33".to_owned(), Some("telethon>=1.45,<2\nmcp>=1.30,<2\npython-dotenv>=1.2.2,<2\ncryptography>=50\n".to_owned())));
        let tightened = reinstalled(&telegram, json!({ "constraints": ["telethon>=1.45,<2", "mcp>=1.30,<2", "python-dotenv>=1.2.2,<2", "cryptography>=51"] }));
        assert_eq!(planned(&tightened), ("3.5.33+36a598f5abd1.c-f91cc80fa035.w-c6260076c4b5.py312".to_owned(), "3.5.33".to_owned(), Some("telethon>=1.45,<2\nmcp>=1.30,<2\npython-dotenv>=1.2.2,<2\ncryptography>=51\n".to_owned())));

        // InBody: a PyPI pin with constraints.
        let inbody = entry("inbody");
        assert_eq!(planned(&inbody), ("0.1.0+c-447a28074182.py314".to_owned(), "0.1.0".to_owned(), Some("mcp>=1.30,<2\ncryptography>=50\npython-dotenv>=1.2\n".to_owned())));
        let tightened = reinstalled(&inbody, json!({ "constraints": ["mcp>=1.30,<2", "cryptography>=51", "python-dotenv>=1.2"] }));
        assert_eq!(planned(&tightened), ("0.1.0+c-09fb0b413a89.py314".to_owned(), "0.1.0".to_owned(), Some("mcp>=1.30,<2\ncryptography>=51\npython-dotenv>=1.2\n".to_owned())));

        // EdgarTools: no constraints yet, its `[ai]` extra alone keys it
        // (`e-<digest12>`); a bound added goes before it, a new folder.
        let edgar = entry("edgartools");
        assert_eq!(edgar.manifest.install.as_ref().and_then(|install| install.package_spec.as_deref()), Some("edgartools[ai]"));
        let (version, expected, file) = planned(&edgar);
        assert_eq!((version, file), (format!("{expected}+e-29b650c270d1.py312"), None));
        let bounded = reinstalled(&edgar, json!({ "constraints": ["httpx>=0.28,<1"] }));
        assert_eq!(planned(&bounded), (format!("{expected}+c-3d9eb42e723e.e-29b650c270d1.py312"), expected.clone(), Some("httpx>=0.28,<1\n".to_owned())));
    }

    /// Wave 2A (`itm_01MAC1DZZB3KSWEBMTTCGTRXJH`, P1 #5 and its refusal
    /// words): an install order carries its manifest's systems, so the
    /// machine refuses it first; a machine whose system is known for sure is
    /// refused an integration that does not run there ("Runs on Macs
    /// only"), one of unknown system never.
    #[test]
    fn an_integration_is_refused_on_a_machine_of_a_system_it_does_not_run_on() {
        let catalog = bundled();
        for id in ["apple-notes", "uber", "apple-calendar", "apple-reminders", "dia", "imessage"] {
            let entry = catalog.get(id).unwrap_or_else(|| panic!("{id} is bundled"));
            assert_eq!(plan_install(entry).unwrap().os_support, vec!["macos".to_owned()], "{id}");
            for linux in ["Ubuntu 24.04", "Debian 12", "linux", "Fedora 41"] {
                assert_eq!(os_refusal(entry, linux).as_deref(), Some("Runs on Macs only"), "{id} on {linux}");
            }
            for fine in ["macOS 27", "macOS", "", "A machine"] {
                assert_eq!(os_refusal(entry, fine), None, "{id} on {fine:?}");
            }
        }
        let shopify = catalog.get("shopify").expect("shopify is bundled");
        assert_eq!(plan_install(shopify).unwrap().os_support, vec!["linux".to_owned()]);
        assert_eq!(os_refusal(shopify, "macOS 27").as_deref(), Some("Runs on Linux only"));
        assert_eq!(os_refusal(shopify, "Ubuntu 24.04"), None);
        // Macs and Linux: either, never refused; Windows told both.
        let github = catalog.get("github").unwrap();
        for os in ["macOS 27", "Ubuntu 24.04"] {
            assert_eq!(os_refusal(github, os), None, "{os}");
        }
        assert_eq!(os_refusal(github, "Windows 11").as_deref(), Some("Runs on Macs and Linux only"));
        // On the wire, beside the step.
        let wire = serde_json::to_value(plan_install(catalog.get("apple-notes").unwrap()).unwrap()).unwrap();
        assert_eq!(wire["os_support"], json!(["macos"]));
    }

    /// A uv install's `with` (packages installed beside it, `--with`) keys
    /// its folder too (`w-<digest12>`), so pinning another version beside
    /// it at the same version is installed anew, never found "there
    /// already"; uv's list is still held to the version alone. Only an
    /// audited built-in may set it.
    #[test]
    fn an_installs_folder_is_keyed_by_the_packages_installed_beside_it() {
        let catalog = bundled();
        let citeurl = catalog.get("citeurl").expect("citeurl is bundled").clone();
        let planned = |entry: &Entry| {
            let order = plan_install_in(entry, &catalog).unwrap();
            let InstallStep::Command { argv, expected_version, uv_package, files, .. } = order.step else { panic!("{:?}", order.step) };
            (order.version.unwrap(), expected_version, uv_package, argv, files)
        };
        let with = |entry: &Entry, with: Value| {
            let mut raw = entry.raw.read();
            raw["install"]["with"] = with;
            let manifest = IntegrationManifest::from_json(&raw.to_string()).unwrap();
            Entry { id: entry.id.clone(), manifest, raw: raw.into(), package_dir: None }
        };
        assert_eq!(pill_plugin::installer::with_digest(&citeurl.manifest.install.as_ref().unwrap().with), "079c78ed81bd");
        let (version, expected, uv, argv, files) = planned(&citeurl);
        assert_eq!((version.as_str(), expected.as_str(), uv.as_deref()), ("12.0.4+w-079c78ed81bd.py312", "12.0.4", Some("citeurl")));
        assert_eq!(argv, v(&["uv", "tool", "install", "--no-cache", "--python", "3.12", "--no-build", "--with", "markdown==3.11.4", "citeurl==12.0.4"]));
        assert!(files.is_empty(), "no constraints file: {files:?}");
        // Another pin beside it, or one more package: a new folder each.
        assert_eq!(planned(&with(&citeurl, json!(["markdown==3.11.5"]))).0, "12.0.4+w-7cd4b390978f.py312");
        assert_eq!(planned(&with(&citeurl, json!(["markdown==3.11.4", "regex==2026.1.1"]))).0, "12.0.4+w-aa4f52fccef3.py312");
        // None beside it: the version and its Python alone.
        let mut raw = citeurl.raw.read();
        raw["install"].as_object_mut().unwrap().remove("with");
        let bare = Entry { id: citeurl.id.clone(), manifest: IntegrationManifest::from_json(&raw.to_string()).unwrap(), raw: raw.into(), package_dir: None };
        assert_eq!(planned(&bare).0, "12.0.4+py312");
        // A custom manifest, or one that is not built in, may not.
        for (field, value) in [("tier", json!("custom")), ("built_in", json!(false))] {
            let mut raw = citeurl.raw.read();
            raw[field] = value;
            let entry = Entry { id: citeurl.id.clone(), manifest: IntegrationManifest::from_json(&raw.to_string()).unwrap(), raw: raw.into(), package_dir: None };
            assert_eq!(plan_install_in(&entry, &catalog).unwrap_err(), pill_plugin::installer::UV_WITH_BUILT_IN_ONLY, "{field}");
        }
    }

    /// InBody's tools return their own errors as ordinary answers
    /// (`{"status": "error"}`, `isError: false`): its Connect check calls
    /// `get_scan_count` and holds the answer to `{"status": "success"}`,
    /// only on a machine that matches it (`#20497` P1-1).
    #[test]
    fn inbodys_probe_holds_its_test_tools_answer_to_its_json_check() {
        let inbody = bundled().get("inbody").unwrap().clone();
        let op = plan_probe(&inbody, None, 30_000).unwrap();
        let IntegrationOp::Probe { run, cleanup_args, http, mcp, expect_json, .. } = &op else { panic!("a probe") };
        assert_eq!(run.program, "inbody-api-mcp");
        assert!(run.argv.is_empty() && cleanup_args.is_empty() && http.is_none());
        assert_eq!(run.secret_envs, v(&["INBODY_LOGIN_ID", "INBODY_LOGIN_PW"]));
        let tool = mcp.as_ref().and_then(|mcp| mcp.tool.as_ref()).expect("its test tool");
        assert_eq!((tool.name.as_str(), tool.arguments.is_empty()), ("get_scan_count", true));
        assert_eq!(expect_json, &BTreeMap::from([("status".to_owned(), json!("success"))]));
        assert!(op.needs_mcp_probe_feature() && op.needs_mcp_json_probe_feature() && op.needs_runtime_v3_feature());

        // Any stdio MCP server's test tool may carry one; one without keeps
        // to the MCP check alone.
        let mut raw = bundled().get("perplexity").unwrap().raw.read();
        raw["auth"]["test_json_match"] = json!({ "status": "success" });
        let IntegrationOp::Probe { mcp, expect_json, .. } = plan_probe(&checked(raw), None, 30_000).unwrap() else { panic!("a probe") };
        assert!(mcp.is_some_and(|mcp| mcp.tool.is_some()) && expect_json.len() == 1);
        assert!(!plan_probe(&bundled().get("perplexity").unwrap().clone(), None, 30_000).unwrap().needs_mcp_json_probe_feature());
    }

    /// `#20768` Review 2: a JSON check is refused, never sent, beside a
    /// site's check or a bare handshake, neither of which prints JSON of its
    /// own. The manifest's own check refuses both; the plan holds them too.
    #[test]
    fn a_json_check_is_refused_beside_a_sites_check_or_a_bare_handshake() {
        let expect = BTreeMap::from([("status".to_owned(), json!("success"))]);
        // WordPress's site way in proves itself on its REST API.
        let mut wp = bundled().get("wp-cli").unwrap().clone();
        wp.manifest.auth.providers.iter_mut().find(|way| way.id == "site").expect("its site way in").test_json_match = expect.clone();
        let site = with_values(4, "wp-cli", Some("site"), &[("site", "https://blog.example.com/"), ("username", "bob")]);
        let refused = plan_probe(&wp, Some(&site), 10_000).unwrap_err();
        assert!(refused.contains("checks a test's JSON and names no test that prints it"), "{refused}");
        // Perplexity's server with no test tool: its handshake alone.
        let mut bare = bundled().get("perplexity").unwrap().clone();
        bare.manifest.auth.test_mcp_tool = None;
        assert!(matches!(plan_probe(&bare, None, 30_000).unwrap(), IntegrationOp::Probe { mcp: Some(McpProbe { tool: None }), .. }), "a bare handshake without a JSON check");
        bare.manifest.auth.test_json_match = expect;
        let refused = plan_probe(&bare, None, 30_000).unwrap_err();
        assert!(refused.contains("checks a test's JSON and names no test that prints it"), "{refused}");
    }

    #[test]
    fn a_stdio_mcp_servers_probe_never_falls_back_to_a_handshake_when_its_way_in_is_unknown() {
        // Two ways in, each proved by its own tool call (Review 1 P2-1).
        let mut raw = bundled().get("perplexity").unwrap().raw.read();
        let way = |id: &str| json!({ "id": id, "name": format!("Way {id}"), "flow": "api_key_guided", "secrets": [{ "name": "api_key", "env": "PERPLEXITY_API_KEY", "label": "API key" }], "test_mcp_tool": { "name": "perplexity_search", "arguments": { "query": id } } });
        raw["auth"] = json!({ "providers": [way("a"), way("b")] });
        let two = checked(raw);
        // No profile, or one kept from before its way in was named: refused.
        for row in [None, Some(profile(7, "Old"))] {
            let why = plan_probe(&two, row.as_ref(), 30_000).expect_err("never a handshake-only pass");
            assert!(why.contains("name the way in"), "{why}");
            assert!(mcp_probe(&two, None).is_err());
        }
        // A profile that names its way in gets that way's own tool.
        let row = with_values(8, "perplexity", Some("b"), &[]);
        let IntegrationOp::Probe { mcp, .. } = plan_probe(&two, Some(&row), 30_000).unwrap() else { panic!("a probe") };
        let tool = mcp.and_then(|mcp| mcp.tool).expect("way b's tool");
        assert_eq!(tool.arguments["query"], "b");
        assert!(mcp_probe(&two, Some("nope")).unwrap_err().contains("not one of this integration's ways in"));
    }

    #[test]
    fn the_owners_sign_in_carries_the_profiles_values_under_its_way_in() {
        let mut raw = bundled().get("github").unwrap().raw.read();
        raw["auth"]["fields"] = json!([{ "name": "enterprise", "label": "Enterprise host", "type": "host", "env": "GH_HOST" }]);
        let github = checked(raw);
        let row = with_values(6, "github", None, &[("enterprise", "ghe.example.com")]);
        let login = plan_owner_step_for(&github, Some(&row), OwnerStep::Login).unwrap();
        assert_eq!(login.profile, "work");
        assert_eq!(login.profile_env.get("GH_HOST").map(String::as_str), Some("ghe.example.com"));
        assert_eq!(plan_owner_step_for(&github, None, OwnerStep::Probe).unwrap().profile, DEFAULT_PROFILE);
    }

    #[test]
    fn a_helpers_service_is_started_and_stopped_by_its_manifests_own_words() {
        let mut raw = bundled().get("your-browser").unwrap().raw.read();
        raw["auth"]["extension_pair"]["daemon_args"] = json!(["daemon", "start"]);
        raw["auth"]["extension_pair"]["stop_args"] = json!(["daemon", "stop"]);
        let browser = checked(raw);
        let pair = pair_spec_of(&browser, plan_setup(&browser, "studio").unwrap()).unwrap();
        assert_eq!((pair.daemon_args, pair.stop_args), (v(&["daemon", "start"]), v(&["daemon", "stop"])));
        assert_eq!(browser.manifest.auth.extension_pair.as_ref().map(|p| p.stop_args.clone()), Some(v(&["daemon", "stop"])), "the manifest reads them too");
    }

    /// Pillar 5 (`#11838`): a Your Browser profile's agent works in the
    /// browser that profile is paired with, and never names another.
    #[test]
    fn a_your_browser_profile_binds_its_own_browser_and_a_caller_names_none() {
        let browser = bundled().get("your-browser").unwrap().clone();
        let mut row = with_values(7, "your-browser", None, &[("browser_id", "b-2"), ("browser_app", "Google Chrome"), ("browser_name", "Chrome 2")]);
        row.slug = "chrome-2".into();
        let run = plan_profile(&browser, Some(&row), plan_run(&browser, "chrome-2", &v(&["session", "start", "--json"])).unwrap()).unwrap();
        assert_eq!(run.arg_bindings.len(), 4, "session start, open, record start and recipe run: {:?}", run.arg_bindings);
        assert_eq!(run.arg_bindings[0], ArgBinding { subcommand: v(&["session", "start"]), flag: "--browser".into(), value: "b-2".into(), unless_flag: None });
        assert_eq!(pill_proto::integrations_exec::bind_args(&run.arg_bindings, &run.prefix_args, &run.fixed_args, &run.argv).unwrap(), v(&["session", "start", "--browser", "b-2", "--json"]));
        // A caller's own `--browser` is refused when planned.
        for argv in [v(&["session", "start", "--browser", "b-1"]), v(&["session", "start", "--browser=b-1"])] {
            assert!(plan_run(&browser, "chrome-2", &argv).unwrap_err().contains("--browser"), "{argv:?}");
        }
        // A profile paired before Wave A3b-2, or not paired yet, binds no
        // browser: a call that would be bound is refused, never run on
        // whichever browser is online; one that is not bound runs.
        let old = plan_profile(&browser, Some(&profile(8, "Old")), plan_setup(&browser, "old").unwrap()).unwrap();
        assert!(old.arg_bindings.iter().all(|b| b.value.is_empty()) && old.arg_bindings.len() == 4);
        let said = pill_proto::integrations_exec::bind_args(&old.arg_bindings, &old.prefix_args, &old.fixed_args, &v(&["session", "start"])).unwrap_err();
        assert!(said.contains("has none yet") && said.contains("pairs"), "{said}");
        assert_eq!(pill_proto::integrations_exec::bind_args(&old.arg_bindings, &old.prefix_args, &old.fixed_args, &v(&["tab", "list"])).unwrap(), v(&["tab", "list"]));
        assert_eq!(pill_proto::integrations_exec::bind_args(&old.arg_bindings, &old.prefix_args, &old.fixed_args, &v(&["open", "--session", "s-1", "x"])).unwrap(), v(&["open", "--session", "s-1", "x"]), "a named session has its browser");
        let bad = with_values(9, "your-browser", None, &[("browser_id", "--all")]);
        assert!(plan_profile(&browser, Some(&bad), plan_setup(&browser, "work").unwrap()).is_err());
        // Its smoke test names one browser.
        let pair = pair_spec_of(&browser, plan_setup(&browser, "chrome-2").unwrap()).unwrap();
        assert!(pair.smoke_test_args.contains(&BROWSER_ID_WORD.to_owned()), "{:?}", pair.smoke_test_args);
    }

    const BROWSER_ID_WORD: &str = pill_proto::integrations_exec::BROWSER_ID;

    // ------------------------------------------------------------ Wave B

    /// A release's own caps travel with its download step for an audited
    /// built-in (Lean's), on the wire as written; a release that asks none
    /// keeps the machine's defaults; a custom manifest, or one that does
    /// not say it is built in, asking for them is refused before any
    /// machine is told to install.
    #[test]
    fn a_built_ins_own_release_caps_travel_and_a_custom_ones_are_refused() {
        use pill_proto::integrations_exec::{RELEASE_DOWNLOAD_CEILING, RELEASE_UNPACK_CEILING};
        let catalog = bundled();
        let lean = catalog.get("lean4").expect("lean4 is bundled");
        let order = plan_install(lean).unwrap();
        let InstallStep::Download { max_download_bytes, max_unpacked_bytes, .. } = &order.step else { panic!("{:?}", order.step) };
        let (download, unpacked) = (max_download_bytes.expect("lean4 asks to download more"), max_unpacked_bytes.expect("lean4 asks to unpack more"));
        assert!(download > 512 * 1024 * 1024 && download <= RELEASE_DOWNLOAD_CEILING, "{download}");
        assert!(unpacked > 1024 * 1024 * 1024 && unpacked <= RELEASE_UNPACK_CEILING, "{unpacked}");
        let wire = serde_json::to_value(IntegrationOp::Install { install: order.clone() }).unwrap();
        assert_eq!((wire["install"]["step"]["max_download_bytes"].as_u64(), wire["install"]["step"]["max_unpacked_bytes"].as_u64()), (Some(download), Some(unpacked)), "{wire}");
        assert_eq!(serde_json::from_value::<IntegrationOp>(wire).unwrap(), IntegrationOp::Install { install: order });
        // Asking none: nothing said on the wire, the machine's defaults hold.
        let docker = plan_install(catalog.get("docker").unwrap()).unwrap();
        assert!(matches!(&docker.step, InstallStep::Download { max_download_bytes: None, max_unpacked_bytes: None, .. }), "{:?}", docker.step);
        let wire = serde_json::to_value(&docker.step).unwrap();
        assert!(wire.get("max_download_bytes").is_none() && wire.get("max_unpacked_bytes").is_none(), "{wire}");
        // The same manifest as a custom one, or one not built in: refused.
        let mut custom = lean.clone();
        custom.manifest.built_in = false;
        custom.manifest.tier = pill_plugin::integration::IntegrationTier::Custom;
        let mut unclaimed = lean.clone();
        unclaimed.manifest.built_in = false;
        let mut custom_tier = lean.clone();
        custom_tier.manifest.tier = pill_plugin::integration::IntegrationTier::Custom;
        for (label, entry) in [("custom", custom), ("not built in", unclaimed), ("custom tier", custom_tier)] {
            assert_eq!(plan_install(&entry).unwrap_err(), pill_plugin::installer::RELEASE_CAPS_BUILT_IN_ONLY, "{label}");
        }
    }

    /// Platform Enabler E2: a built-in run as `java -jar ./<binary_name>`
    /// plans its bare JAR's download (no path in an archive) and links the
    /// JAR by its file name; its run pins `-jar` and the JAR first, ahead of
    /// the profile's words, and sends no package (its JAR is its install's).
    /// A custom plugin's pinned JAR is found in its own package, as a
    /// `./script` is.
    #[test]
    fn a_pinned_jar_plans_its_download_and_runs_first() {
        let catalog = bundled();
        let mut jar = catalog.get("docker").expect("docker is bundled").clone();
        jar.manifest.binary_name = Some("Mustang-CLI-2.27.0.jar".into());
        jar.manifest.runtime.command = Some("java".into());
        jar.manifest.runtime.args = v(&["-jar", "./Mustang-CLI-2.27.0.jar"]);
        let install = jar.manifest.install.as_mut().unwrap();
        install.asset_pattern = None;
        install.asset_patterns.clear();
        let order = plan_install(&jar).unwrap();
        assert_eq!(order.program.as_deref(), Some("Mustang-CLI-2.27.0.jar"));
        let InstallStep::Download { assets, .. } = &order.step else { panic!("{:?}", order.step) };
        assert!(!assets.is_empty() && assets.values().all(|asset| asset.asset_path.is_none() && asset.sha256.len() == 64), "{assets:?}");

        let (fixed, after) = pinned_split("java", &v(&["--config", "x"]), &jar.manifest.runtime.args);
        assert_eq!((fixed, after), (v(&["-jar", "./Mustang-CLI-2.27.0.jar", "--config", "x"]), &[][..]), "the pinned JAR first, ahead of the profile's words");
        let run = plan_run_for_tier(&jar, "default", CapabilityTier::Standard, &v(&["--action", "validate"])).unwrap();
        assert_eq!((run.program.as_str(), run.fixed_args.clone(), run.package_dir.clone()), ("java", v(&["-jar", "./Mustang-CLI-2.27.0.jar"]), None));

        // Any JVM flag ahead of `-jar`, or a JAR outside the package: never run.
        for args in [v(&["-cp", "./x.jar", "-jar", "./Mustang-CLI-2.27.0.jar"]), v(&["-javaagent:./a.jar", "-jar", "./m.jar"]), v(&["-jar", "../m.jar"]), v(&["-jar", "./m.zip"])] {
            let mut bad = jar.clone();
            bad.manifest.runtime.args = args.clone();
            assert!(plan_run_for_tier(&bad, "default", CapabilityTier::Standard, &[]).unwrap_err().contains("runs other programs or code"), "{args:?}");
        }

        // A custom plugin's JAR: in its own package, which the run names.
        let mut custom = jar.clone();
        custom.package_dir = Some("/home/sam/einvoice".into());
        let run = plan_run_for_tier(&custom, "default", CapabilityTier::Standard, &[]).unwrap();
        assert_eq!(run.package_dir.as_deref(), Some("/home/sam/einvoice"));
    }

    /// `#27644` P2-2: the live install planner keeps pill's own namespace
    /// (`dev.pill`, `dev.pill.*`) for built-ins, as the plugin's planner
    /// does: a custom entry claiming one, or a built-in's manifest turned
    /// custom or unclaimed, is refused before any folder is planned; the
    /// built-in itself still plans.
    #[test]
    fn a_custom_entry_never_plans_under_pill_s_own_id() {
        let catalog = bundled();
        let docker = catalog.get("docker").unwrap();
        assert!(plan_install(docker).is_ok());
        for (id, built_in, tier) in [("dev.pill.github", false, "custom"), ("dev.pill", false, "custom"), ("Dev.Pill.GitHub", false, "custom"), ("dev.pill.docker", true, "custom"), ("dev.pill.docker", false, "open_source_cli")] {
            let mut raw = docker.raw.read();
            raw["id"] = json!(id);
            raw["built_in"] = json!(built_in);
            raw["tier"] = json!(tier);
            let manifest = IntegrationManifest::from_value(raw.clone()).unwrap();
            let entry = Entry { id: "custom-docker".into(), manifest, raw: raw.into(), package_dir: None };
            assert_eq!(plan_install(&entry).unwrap_err(), pill_proto::integrations_exec::reserved_id_refused(), "{id} {built_in} {tier}");
        }
        // Anyone else's id (and its own program name), custom: planned as before.
        let mut raw = docker.raw.read();
        raw["id"] = json!("com.example.docker");
        raw["built_in"] = json!(false);
        raw["tier"] = json!("custom");
        raw["binary_name"] = json!("example-docker");
        raw["runtime"]["command"] = json!("example-docker");
        let manifest = IntegrationManifest::from_value(raw.clone()).unwrap();
        assert!(plan_install(&Entry { id: "custom-docker".into(), manifest, raw: raw.into(), package_dir: None }).is_ok());
    }

    /// An install is planned from the manifest's pin with the plugin's own
    /// planner: a release per platform (its program's path filled in), a
    /// package manager's words with the version's folder left for the
    /// machine ([`INSTALL_DIR`]), uv checked by its own list, a program on
    /// the machine only looked for, a hosted server nothing.
    #[test]
    fn an_install_is_planned_from_the_manifests_pin() {
        let catalog = bundled();
        let plan = |id: &str| plan_install(catalog.get(id).unwrap_or_else(|| panic!("{id} is bundled"))).unwrap();
        let docker = plan("docker");
        assert_eq!((docker.plugin_id.as_str(), docker.program.as_deref(), docker.version.as_deref()), ("dev.pill.docker", Some("docker"), Some("29.10.2")));
        let InstallStep::Download { assets, .. } = &docker.step else { panic!("{:?}", docker.step) };
        let mac = assets.get("darwin_arm64").expect("a release for Apple silicon");
        assert!(mac.url.starts_with("https://") && mac.sha256.len() == 64 && mac.asset_path.as_deref() == Some("docker/docker"), "{mac:?}");
        let gh = plan("github");
        let InstallStep::Download { assets, .. } = &gh.step else { panic!("{:?}", gh.step) };
        assert!(assets.values().all(|asset| asset.asset_path.is_none()), "found by its name in the archive on the machine");
        let vercel = plan("vercel");
        let InstallStep::Command { argv, env, expected_version, uv_package, npm_package, bin_dir, files } = &vercel.step else { panic!("{:?}", vercel.step) };
        assert!(files.is_empty(), "{files:?}");
        assert_eq!(argv[..4], v(&["npm", "install", "--prefix", INSTALL_DIR])[..], "{argv:?}");
        assert!(argv.contains(&"--ignore-scripts".to_owned()) && argv.last().is_some_and(|last| last == &format!("vercel@{expected_version}")), "{argv:?}");
        // #20157 m4b: npm's package travels explicitly, as its own field.
        assert_eq!((uv_package.as_deref(), npm_package.as_deref(), bin_dir.as_deref()), (None, Some("vercel"), Some("node_modules/.bin")));
        assert!(env.get("DO_NOT_TRACK").is_some_and(|v| v == "1"));
        let wire = serde_json::to_value(IntegrationOp::Install { install: vercel.clone() }).unwrap();
        assert_eq!(wire["install"]["step"]["npm_package"], "vercel", "{wire}");
        assert_eq!(serde_json::from_value::<IntegrationOp>(wire).unwrap(), IntegrationOp::Install { install: vercel });
        let perplexity = plan("perplexity");
        let InstallStep::Command { argv, expected_version, uv_package, npm_package, .. } = &perplexity.step else { panic!("{:?}", perplexity.step) };
        assert_eq!((uv_package.as_deref(), npm_package.as_deref()), (None, Some("@perplexity-ai/mcp-server")));
        assert!(argv.last().is_some_and(|last| last == &format!("@perplexity-ai/mcp-server@{expected_version}")), "{argv:?}");
        let edgar = plan("edgartools");
        let InstallStep::Command { env, uv_package, npm_package, bin_dir, .. } = &edgar.step else { panic!("{:?}", edgar.step) };
        assert_eq!((uv_package.as_deref(), npm_package.as_deref(), bin_dir.as_deref()), (Some("edgartools"), None, Some("bin")));
        assert!(env.get("UV_TOOL_DIR").is_some_and(|dir| dir.starts_with(INSTALL_DIR)), "{env:?}");
        // A uv install's constraints (`#13778`) go as a file of the
        // version's own folder, named by `--constraints`.
        let mut raw = catalog.get("edgartools").unwrap().raw.read();
        raw["install"]["constraints"] = json!(["mcp>=1.0,<2"]);
        let constrained = plan_install(&checked(raw)).unwrap();
        let InstallStep::Command { argv, files, .. } = &constrained.step else { panic!("{:?}", constrained.step) };
        assert_eq!(files.get("constraints.txt").map(String::as_str), Some("mcp>=1.0,<2\n"), "{files:?}");
        let at = argv.iter().position(|word| word == "--constraints").expect("named");
        assert_eq!(argv[at + 1], format!("{INSTALL_DIR}/constraints.txt"));
        let ffmpeg = plan("ffmpeg");
        assert!(matches!(&ffmpeg.step, InstallStep::Command { argv, bin_dir: None, npm_package: None, uv_package: None, .. } if argv[0] == "brew"), "{:?}", ffmpeg.step);
        assert!(matches!(&plan("tailscale").step, InstallStep::PathCheck { program: Some(program), .. } if program == "tailscale"));
        assert!(matches!(plan("notion").step, InstallStep::Remote));
        // It travels as JSON, and reads back the same.
        let wire = serde_json::to_value(IntegrationOp::Install { install: docker.clone() }).unwrap();
        assert_eq!(wire["op"], "install");
        assert_eq!(serde_json::from_value::<IntegrationOp>(wire).unwrap(), IntegrationOp::Install { install: docker });
    }

    /// An install planned on Windows goes out as one planned on Unix does:
    /// the folder every machine fills in, `/` after it, no drive left; and
    /// every built-in's goes out so, from a hub on any system.
    #[test]
    fn an_installs_words_are_the_same_from_a_hub_on_any_system() {
        let planned = r"C:\{install_dir}";
        for (word, wire) in [
            (r"C:\{install_dir}", "/{install_dir}"),
            (r"C:\{install_dir}\constraints.txt", "/{install_dir}/constraints.txt"),
            (r"C:\{install_dir}/.npmrc.global", "/{install_dir}/.npmrc.global"),
            (r"C:\{install_dir}\a\b", "/{install_dir}/a/b"),
            ("--no-audit", "--no-audit"),
            (r"kept\as\it\is", r"kept\as\it\is"),
        ] {
            assert_eq!(on_the_wire(word.to_owned(), planned).as_deref(), Ok(wire), "{word}");
        }
        for word in [r"--prefix=C:\{install_dir}", r"C:\{install_dir}-other", r"C:\{install_dir}\C:\{install_dir}"] {
            assert!(on_the_wire(word.to_owned(), planned).is_err(), "{word}");
        }
        assert_eq!(on_the_wire(format!("{INSTALL_DIR}/bin"), INSTALL_DIR), Ok(format!("{INSTALL_DIR}/bin")));
        assert!(Path::new(PLANNED_DIR).is_absolute(), "the planner's own guard holds here too");
        let mut commands = 0;
        for entry in bundled().iter() {
            let Ok(InstallOrder { step: InstallStep::Command { argv, env, bin_dir, files, .. }, .. }) = plan_install(entry) else { continue };
            commands += 1;
            for word in argv.iter().chain(env.values()).chain(bin_dir.iter()).chain(files.keys()) {
                assert!(!word.contains('\\') && !word.contains("C:"), "{}: {word}", entry.id);
                assert!(!word.contains("{install_dir}") || word.starts_with(INSTALL_DIR), "{}: {word}", entry.id);
            }
        }
        assert!(commands > 5, "{commands}");
    }

    /// The catalog read gives each integration as Settings draws it: its way
    /// in whole, each secret's `key`, and what it runs; never a value.
    #[test]
    fn the_catalog_read_gives_each_way_in_whole_and_each_secrets_key() {
        let catalog = bundled();
        let aws = catalog_entry(catalog.get("aws").unwrap());
        assert_eq!((aws["id"].as_str(), aws["manifest_id"].as_str(), aws["program"].as_str()), (Some("aws"), Some("dev.pill.aws"), Some("aws")));
        let way = |id: &str| aws["auth"]["providers"].as_array().unwrap().iter().find(|way| way["id"] == id).cloned().unwrap_or_else(|| panic!("the {id} way"));
        let secrets = way("access_key")["secrets"].as_array().unwrap().clone();
        assert!(secrets.iter().any(|secret| secret["key"] == "secret_access_key" && secret["env"] == "AWS_SECRET_ACCESS_KEY"), "{secrets:?}");
        assert_eq!(way("access_key")["fields"][0]["name"], "access_key_id");
        assert_eq!(aws["auth"]["legacy_provider"], "access_key");
        assert_eq!(way("sso")["aws_sso"]["registration_scopes"], json!(["sso:account:access"]));
        assert_eq!(aws["auth"]["providers"][0]["id"], "sso", "listed first, as AWS's note leads with it");
        assert_eq!(aws["runtime"]["proxy_allowed"], true, "opted in by the #18273 re-audit");
        let manifest = &catalog.get("aws").unwrap().manifest;
        assert_eq!(aws["runtime"]["per_machine"], json!(manifest.runtime.per_machine()));
        assert_eq!(aws["runtime"]["proxy_opt_in"], json!(manifest.runtime.proxy_allowed()));
        let docker = catalog_entry(catalog.get("docker").unwrap());
        assert!(docker["runtime"]["per_machine"].is_boolean() && docker["runtime"]["proxy_opt_in"].is_boolean());
        assert!(aws["install"]["version"].is_string());
        let browser = catalog_entry(catalog.get("your-browser").unwrap());
        assert_eq!(browser["runtime"]["local_host_only"], json!(catalog.get("your-browser").unwrap().machine_local()));
        let notion = catalog_entry(catalog.get("notion").unwrap());
        assert!(notion["official_remote_mcp"].as_str().is_some_and(|url| url.starts_with("https://")), "{notion}");
        let keys: Vec<&str> = aws.as_object().unwrap().keys().map(String::as_str).collect();
        for key in ["id", "manifest_id", "name", "display_name", "summary_line", "category", "subcategory", "aliases", "tags", "about", "instead", "auth", "install", "runtime", "profiles", "triggers", "quick_examples", "official_remote_mcp", "agent_managed_node", "is_builtin", "program", "tier", "license", "upstream_repo", "icon", "setup_url", "setup_note", "setup_steps"] {
            assert!(keys.contains(&key), "{key}");
        }
        assert_eq!(secret_names(catalog.get("aws").unwrap(), None), [("secret_access_key".to_owned(), "AWS_SECRET_ACCESS_KEY".to_owned()), ("session_token".to_owned(), "AWS_SESSION_TOKEN".to_owned())].into());
        assert!(secret_names(catalog.get("docker").unwrap(), None).is_empty());
    }

    /// Wave AMN-4: a hint said not to be supported is never told to
    /// agents, though the Settings read shows the manifest as written; one
    /// supported reaches a suggestion whole and the catalog as a marker.
    /// (Every built-in is checked in `tests/integrations_suggest.rs`.)
    #[test]
    fn an_agent_managed_node_hint_not_supported_is_never_told_to_agents() {
        let catalog = bundled();
        let aws = catalog.get("aws").unwrap();
        let whole = serde_json::to_value(aws.manifest.agent_hints.agent_managed_node.as_ref().unwrap()).unwrap();
        assert_eq!(guidance(aws).get("agent_managed_node"), Some(&whole));
        assert_eq!(catalog_note(aws).get("agent_managed_node"), Some(&json!({ "transports": ["ssh_tunnel", "outbound_join"] })));
        let mut raw = aws.raw.read();
        raw["agent_hints"]["agent_managed_node"]["supported"] = json!(false);
        let manifest = IntegrationManifest::from_json(&raw.to_string()).expect("it reads");
        assert!(manifest.check(None, true).is_err(), "the validator refuses a hint not supported");
        let off = Entry { id: "aws".into(), manifest, raw: raw.into(), package_dir: None };
        assert!(agent_managed_node(&off).is_none() && agent_managed_node_marker(&off).is_none());
        assert!(!guidance(&off).contains_key("agent_managed_node") && !catalog_note(&off).contains_key("agent_managed_node"));
        assert_eq!(catalog_entry(&off)["agent_managed_node"]["supported"], json!(false));
    }

    /// A3b-2 Review 2: a profile's way in and values are checked against its
    /// manifest when it is saved; one the hub does not know (a custom
    /// integration) is held to one line of plain text alone.
    #[test]
    fn a_profiles_values_are_checked_against_its_manifest_when_saved() {
        let catalog = bundled();
        let fields = |pairs: &[(&str, &str)]| -> BTreeMap<String, String> { pairs.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect() };
        let aws = catalog.get("aws").unwrap();
        assert!(check_profile_values_of(aws, None, &fields(&[("access_key_id", "AKIAEXAMPLE")])).is_ok());
        assert!(check_profile_values_of(aws, None, &BTreeMap::new()).is_ok(), "nothing given: a profile from before");
        assert!(check_profile_values_of(aws, None, &fields(&[("bogus", "x")])).unwrap_err().contains("not a field"));
        assert!(check_profile_values_of(aws, None, &fields(&[("access_key_id", "AKIA\rX")])).is_err(), "a control character");
        assert!(check_profile_values_of(aws, None, &fields(&[("secret_access_key", "x")])).is_err(), "a secret is never a field");
        assert!(check_profile_values_of(aws, Some("nope"), &BTreeMap::new()).unwrap_err().contains("ways in"));
        let wp = catalog.get("wp-cli").unwrap();
        assert!(check_profile_values_of(wp, Some("site"), &fields(&[("site", "https://blog.example.com"), ("username", "octo")])).is_ok());
        assert!(check_profile_values_of(wp, Some("site"), &fields(&[("site", "http://127.0.0.1"), ("username", "octo")])).is_err(), "a url field is a public https address");
        // A hosted server that is the member's own (Splunk): its address,
        // filled in as the hub will call it, is checked when it is saved.
        let splunk = catalog.get("splunk").unwrap();
        assert!(check_profile_values_of(splunk, None, &fields(&[("endpoint", "https://acme.splunkcloud.com:8089/services/mcp")])).is_ok());
        assert!(check_profile_values_of(splunk, None, &fields(&[("endpoint", "acme.splunkcloud.com/en-US/splunkd/__raw/services/mcp")])).is_ok(), "https:// may be left out");
        assert!(check_profile_values_of(splunk, None, &BTreeMap::new()).unwrap_err().contains("required"), "its server is required");
        for inside in ["https://10.0.0.5:8089/services/mcp", "https://169.254.169.254:8089/services/mcp", "https://[::1]:8089/services/mcp", "https://splunk:8089/services/mcp", "https://splunk.local:8089/services/mcp"] {
            assert!(check_profile_values_of(splunk, None, &fields(&[("endpoint", inside)])).is_err(), "{inside}");
        }
        // Not in the hub's catalog: one line of plain text, any field.
        assert!(check_profile_values(&catalog, "custom-tool", Some("anything"), &fields(&[("region", "eu-1")])).is_ok());
        assert!(check_profile_values(&catalog, "custom-tool", None, &fields(&[("region", "eu\n1")])).is_err());
        assert!(check_profile_values(&catalog, "custom-tool", None, &fields(&[("region", "eu\u{2028}1")])).is_err());
    }

    /// A manifest kept as text reads as it was written, whole and field by
    /// field, and a change to it is kept; nothing reads the words until asked.
    #[test]
    fn a_manifest_kept_as_text_reads_as_written() {
        let catalog = Catalog::load_embedded();
        assert!(catalog.words.get().is_none(), "no search yet");
        for (folder, text) in embedded::EMBEDDED_INTEGRATIONS {
            let entry = catalog.get(&catalog_id(&IntegrationManifest::from_json(text).unwrap().id, folder)).unwrap_or_else(|| panic!("{folder} is carried"));
            let written: Value = serde_json::from_str(text).unwrap();
            assert_eq!(entry.raw.read(), written, "{}", entry.id);
            assert!(matches!(entry.raw.0, std::borrow::Cow::Borrowed(_)), "{}: the program's own text", entry.id);
            for key in ["auth", "runtime", "display_name", "category", "no_such_field"] {
                assert_eq!(entry.raw.get(key).as_ref(), written.get(key), "{}: {key}", entry.id);
            }
        }
        assert!(catalog.words("github").is_some() && catalog.words.get().is_some_and(|words| words.len() == catalog.len()));

        let mut raw = RawManifest::new(r#"{ "a\u0062": 1, "ab": { "c": [2] }, "d": null }"#);
        assert_eq!((raw.get("ab"), raw.get("d"), raw.get("e")), (Some(json!({ "c": [2] })), Some(Value::Null), None), "the last of one name, however spelled");
        raw.edit(|raw| raw["ab"]["c"] = json!("x"));
        assert_eq!(raw.read(), json!({ "ab": { "c": "x" }, "d": null }));
        for unread in ["", "[1]", "null", "{"] {
            assert_eq!(RawManifest::new(unread).get("auth"), None, "{unread:?}");
        }
    }

    /// The catalog the program carries is the one in `plugins/integrations`
    /// at its commit, entry for entry, every one of them reading.
    #[test]
    fn the_embedded_catalog_is_the_bundled_one() {
        let embedded = Catalog::load_embedded();
        assert!(embedded.len() >= 95, "{} integrations; left out: {:?}", embedded.len(), embedded.skipped());
        assert!(embedded.skipped().is_empty(), "left out: {:?}", embedded.skipped());
        assert_eq!(embedded.len(), embedded::EMBEDDED_INTEGRATIONS.len(), "one entry per carried manifest");
        let folders = embedded::EMBEDDED_INTEGRATIONS.iter().map(|(folder, _)| *folder).collect::<Vec<_>>();
        assert!(folders.windows(2).all(|w| w[0] < w[1]), "sorted by folder: {folders:?}");
        let bundled = bundled();
        assert_eq!(bundled.skipped(), embedded.skipped());
        assert_eq!(bundled.iter().map(|e| &e.id).collect::<Vec<_>>(), embedded.iter().map(|e| &e.id).collect::<Vec<_>>());
        for (on_disk, carried) in bundled.iter().zip(embedded.iter()) {
            assert_eq!(on_disk.raw.read(), carried.raw.read(), "{}", on_disk.id);
            assert_eq!(on_disk.manifest, carried.manifest, "{}", on_disk.id);
            assert_eq!(bundled.words(&on_disk.id).map(|w| format!("{w:?}")), embedded.words(&carried.id).map(|w| format!("{w:?}")), "{}", on_disk.id);
        }
    }

    /// The built-ins held back: exactly three, sorted, each one carried
    /// (so one connected before still runs), told by its catalog id or its
    /// manifest's in any case, and never one whose name only begins alike.
    #[test]
    fn the_hidden_built_ins_are_three_shipped_ones_known_by_either_id() {
        assert_eq!(HIDDEN_BUILT_IN_INTEGRATIONS.len(), 3);
        assert!(HIDDEN_BUILT_IN_INTEGRATIONS.windows(2).all(|w| w[0] < w[1]), "sorted, each once: {HIDDEN_BUILT_IN_INTEGRATIONS:?}");
        let embedded = Catalog::load_embedded();
        for id in HIDDEN_BUILT_IN_INTEGRATIONS {
            let entry = embedded.get(id).unwrap_or_else(|| panic!("{id} is carried"));
            assert_eq!(entry.manifest.id, format!("dev.pill.{id}"));
            for said in [id.to_string(), entry.manifest.id.clone(), id.to_uppercase(), format!(" DEV.PILL.{id} ")] {
                assert!(is_hidden_built_in(&said), "{said:?}");
            }
        }
        for id in ["cloudflare", "dev.pill.cloudflare", "figma", "dev.pill.figma", "google-analytics", "dev.pill.google-search-console", "figma-code-connect", "dev.pill.stripe-link", "flyctl", "railway", "netlify", "heroku", "dev.pill.planetscale", "datadog", "neon", "stripe", "dev.pill.todoist", "linear", "dev.pill.sentry", "supabase", "jira", "dev.pill.jira", "confluence", "dev.pill.confluence", "github", "com.example.quickbooks", "dev.pill.", ""] {
            assert!(!is_hidden_built_in(id), "{id:?}");
        }
        // A review hub offers the ones it names, and no other.
        assert!(!held_back("dev.pill.quickbooks", "vdirsyncer, QuickBooks") && !held_back("vdirsyncer", "vdirsyncer,quickbooks"));
        assert!(held_back("microsoft-sentinel", "vdirsyncer,quickbooks") && held_back("quickbooks", "") && held_back("quickbooks", "quick"));
    }

    /// The hub and the app hold back the same built-ins: each here is in the
    /// client's `HIDDEN_CATALOG_IDS`, each staged one in its
    /// `STAGED_CATALOG_IDS`, and no other.
    #[test]
    fn the_hidden_built_ins_are_the_clients() {
        let source = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../client/app/src/settings/integrations/catalog.ts")).unwrap();
        for (name, held) in [("HIDDEN_CATALOG_IDS", HIDDEN_BUILT_IN_INTEGRATIONS), ("STAGED_CATALOG_IDS", STAGED_BUILT_IN_INTEGRATIONS)] {
            let list = source.split_once(&format!("export const {name}")).and_then(|(_, rest)| rest.split_once("].flatMap((id) => [id, `dev.pill.${id}`])")).expect("the client's list, by both ids").0;
            let client: Vec<&str> = list.split('"').skip(1).step_by(2).collect();
            assert_eq!(client, held, "{name}");
        }
    }

    /// The hosting CLIs signed in through the browser
    /// (`itm_01MAH8HM8XH85AXPADP0ZCZAZW`): five shipped ones, none of them
    /// hidden for good, each withheld by either of its ids wherever the hub
    /// does not offer them and nowhere else; no word of the hub's offers a
    /// hidden one.
    #[test]
    fn the_staged_built_ins_are_offered_only_where_the_hub_says_so() {
        assert!(pill_proto::features::PRODUCT_FEATURES.iter().any(|part| part.id == DEV_CLIS_SIGN_IN), "{DEV_CLIS_SIGN_IN} is a part a hub may offer");
        assert_eq!(STAGED_BUILT_IN_INTEGRATIONS, ["flyctl", "heroku", "netlify", "planetscale", "railway"]);
        let embedded = Catalog::load_embedded();
        for id in STAGED_BUILT_IN_INTEGRATIONS {
            let entry = embedded.get(id).unwrap_or_else(|| panic!("{id} is carried"));
            assert!(!is_hidden_built_in(id), "{id}");
            for said in [id.to_string(), entry.manifest.id.clone(), id.to_uppercase(), format!(" DEV.PILL.{id} ")] {
                assert!(is_withheld_built_in(&said, false) && !is_withheld_built_in(&said, true), "{said:?}");
            }
        }
        for id in ["github", "vercel", "fly", "com.example.heroku", "railway-api", "dev.pill.", ""] {
            assert!(!is_withheld_built_in(id, false), "{id:?}");
        }
        assert!(HIDDEN_BUILT_IN_INTEGRATIONS.iter().all(|id| is_withheld_built_in(id, true) && is_withheld_built_in(id, false)));
        // A catalog alone, with no hub's word on them: withheld.
        assert!(STAGED_BUILT_IN_INTEGRATIONS.iter().all(|id| embedded.withholds(id)) && !embedded.withholds("github"));
    }

    /// The catalog a hub's agents are told of (`Tools::agents_catalog`)
    /// offers the staged built-ins by their own feature and no other: on a
    /// hub that says it alone, and not on one that says every other.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_agents_catalog_offers_the_staged_built_ins_by_their_own_feature() {
        use std::sync::Arc;
        for (name, told, offered) in [("alone", "none,integration_dev_clis_native_login", true), ("others", "all,-integration_dev_clis_native_login", false)] {
            let dir = std::env::temp_dir().join(format!("pill-hub-integrations-agents-catalog-{name}-{}-{}", std::process::id(), crate::now_ms()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
            let mut config = crate::Config::at(&dir);
            config.features_override = Some(told.into());
            crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
            let hub = crate::Hub::start(config, clock).await.unwrap();
            let agents = hub.tools.agents_catalog();
            assert_eq!(agents.dev_clis, offered, "{name}");
            for id in STAGED_BUILT_IN_INTEGRATIONS {
                assert!(agents.catalog().get(id).is_some(), "{name}: {id} is carried");
                assert_eq!(agents.withholds(id), !offered, "{name}: {id}");
            }
            assert!(!agents.withholds("github"), "{name}");
            hub.stop().await;
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// An agent is sent to `integration_suggest` only for what that offers:
    /// never for a hidden one, nor a staged one where the hub withholds it.
    #[test]
    fn one_not_connected_is_suggested_only_where_it_is_offered() {
        let suggested = |id, dev_clis| not_connected(id, dev_clis).contains("`integration_suggest`");
        for id in STAGED_BUILT_IN_INTEGRATIONS {
            assert!(!suggested(id, false) && suggested(id, true), "{id}");
        }
        assert!(HIDDEN_BUILT_IN_INTEGRATIONS.iter().all(|id| !suggested(id, true) && !suggested(id, false)));
        assert!(suggested("github", true) && suggested("github", false));
    }

    /// `PILL_HUB_PLUGINS` names the folder read when it holds
    /// `integrations/` (even an empty one); else the carried catalog is read.
    #[test]
    fn the_catalog_is_read_from_the_setting_with_integrations_else_the_program() {
        let tmp = std::env::temp_dir().join(format!("pill-hub-catalog-from-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let plugins = tmp.join("plugins");
        std::fs::create_dir_all(plugins.join("telegram")).unwrap();
        let given = |p: &Path| Some(std::ffi::OsString::from(p));
        // Unset, empty or only whitespace: the carried catalog.
        assert_eq!(plugins_dir(None), None);
        assert_eq!(plugins_dir(Some("".into())), None);
        assert_eq!(plugins_dir(Some("   ".into())), None);
        // A folder that does not exist: the carried catalog.
        assert_eq!(plugins_dir(given(&tmp.join("nowhere"))), None);
        // Only the channels (a desktop hub's Resources/plugins): the carried catalog.
        assert_eq!(plugins_dir(given(&plugins)), None);
        // With integrations/, even empty: that folder, read as it is, and
        // whitespace around the setting is dropped.
        std::fs::create_dir_all(plugins.join(FOLDER)).unwrap();
        assert_eq!(plugins_dir(given(&plugins)), Some(plugins.clone()));
        assert_eq!(plugins_dir(Some(format!("  {}\n", plugins.display()).into())), Some(plugins.clone()));
        assert!(Catalog::load(&plugins).is_empty(), "an empty folder on disk is read as it is");
        // A setting that is not UTF-8: the carried catalog.
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStringExt;
            assert_eq!(plugins_dir(Some(std::ffi::OsString::from_vec(b"/tmp/\xff\xfe".to_vec()))), None);
        }
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// `#62133` P2-1: which shipped tools a Windows machine without its
    /// administrator setup lets in: those that can reach no network.
    #[test]
    fn a_tool_runs_offline_only_where_no_call_of_it_could_reach_the_network() {
        let catalog = Catalog::load(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../plugins"));
        let offline = |id: &str| runs_offline(&catalog.get(id).unwrap_or_else(|| panic!("{id} is shipped")).manifest);
        for id in ["pandoc", "hledger", "pdfcpu", "quarto"] {
            assert!(offline(id), "{id}");
        }
        for (id, why) in [("github", "its hosts"), ("gitlab", "its hosts, and a profile's own"), ("aws", "its sign-in"), ("docker", "its hosts"), ("your-browser", "its extension's loopback"), ("dia", "a server"), ("notion", "a vendor's server")] {
            assert!(!offline(id), "{id}: {why}");
        }
        // Each reason alone is enough.
        let pandoc = catalog.get("pandoc").unwrap().manifest.clone();
        let mut hosted = pandoc.clone();
        hosted.permissions.network = v(&["api.example.com"]);
        assert!(!runs_offline(&hosted));
        let mut sited = pandoc.clone();
        sited.auth.fields = catalog.get("gitlab").unwrap().manifest.auth.ways().iter().flat_map(|way| way.fields.iter()).filter(|field| matches!(field.field_type, FieldType::Url | FieldType::Host)).cloned().collect();
        assert!(!sited.auth.fields.is_empty() && !runs_offline(&sited), "a profile may name a host");
        let mut ranged = pandoc.clone();
        ranged.permissions.network_cidrs = v(&["149.154.160.0/20"]);
        assert!(!runs_offline(&ranged), "it dials addresses");
        let mut served = pandoc;
        served.runtime.mode = RuntimeMode::StdioMcp;
        assert!(!runs_offline(&served));
    }

    /// The address ranges a run may reach are an audited built-in's own
    /// (`permissions.network_cidrs`), each checked, once, and never past
    /// the most there may be; Telegram's server, held in its machine's
    /// sandbox whichever way it signs in, carries Telegram's alone.
    #[test]
    fn a_runs_address_ranges_are_an_audited_built_ins_alone() {
        const TELEGRAM: [&str; 14] = [
            "91.108.56.0/22", "91.108.4.0/22", "91.108.8.0/22", "91.108.16.0/22", "91.108.12.0/22", "149.154.160.0/20", "91.105.192.0/23", "91.108.20.0/22", "185.76.151.0/24", "2001:b28:f23d::/48", "2001:b28:f23f::/48",
            "2001:67c:4e8::/48", "2001:b28:f23c::/48", "2a0a:f280::/32",
        ];
        let catalog = bundled();
        let telegram = catalog.get("telegram").unwrap();
        for provider in [None, Some("telegram_login"), Some("session_string")] {
            let row = with_values(1, "telegram", provider, if provider == Some("telegram_login") { &[] } else { &[("api_id", "12345")] });
            let run = plan_mcp_run(telegram, Some(&row)).unwrap();
            assert_eq!(run.allowed_cidrs, v(&TELEGRAM), "{provider:?}");
            assert!(run.proxied && run.allowed_hosts.is_empty() && run.reaches_network() && run.needs_egress_cidrs_feature(), "{provider:?}");
        }
        assert!(mcp_needs_egress_cidrs(telegram) && !runs_offline(&telegram.manifest));
        // Its Connect check runs as its machine's own, held to nothing.
        assert!(!plan_probe(telegram, None, 1_000).unwrap().needs_egress_cidrs_feature());
        // The only built-in that names any.
        let others: Vec<&str> = catalog.iter().filter(|entry| !entry.manifest.permissions.network_cidrs.is_empty()).map(|entry| entry.id.as_str()).collect();
        assert_eq!(others, ["telegram"]);

        let ranged = |cidrs: &[&str], change: fn(&mut IntegrationManifest)| {
            let mut entry = telegram.clone();
            entry.manifest.permissions.network_cidrs = v(cidrs);
            change(&mut entry.manifest);
            entry
        };
        let odd = ranged(&["149.154.160.0/20", "149.154.160.0/20", " 91.108.4.0/22", "91.108.5.0/22", "10.0.0.0/16", "0.0.0.0/0", "::ffff:149.154.160.0/116", "2A0A:F280::/32", "2a0a:f280::/32"], |_| {});
        assert_eq!(plan_mcp_run(&odd, None).unwrap().allowed_cidrs, v(&["149.154.160.0/20", "2a0a:f280::/32"]), "each once, checked; the rest never reached");
        let many: Vec<String> = (0..40).map(|n| format!("8.8.{n}.0/24")).collect();
        let many = ranged(&many.iter().map(String::as_str).collect::<Vec<_>>(), |_| {});
        assert_eq!(plan_mcp_run(&many, None).unwrap().allowed_cidrs.len(), NETWORK_CIDRS_MOST);
        // Not Pill's own, whatever it says: none, though its checks were got past.
        for custom in [ranged(&["149.154.160.0/20"], |m| m.built_in = false), ranged(&["149.154.160.0/20"], |m| m.tier = IntegrationTier::Custom)] {
            assert!(manifest_cidrs(&custom.manifest).is_empty() && !mcp_needs_egress_cidrs(&custom));
        }
    }

    /// `#17089`: a run carries the hosts its manifest names
    /// (`permissions.network`), and its profile's own public site or
    /// server; never an address, `localhost` or this machine's network.
    #[test]
    fn a_runs_allowed_hosts_are_its_manifests_network_and_its_profiles_public_site() {
        let catalog = bundled();
        let github = catalog.get("github").unwrap();
        let run = plan_run(github, "work", &v(&["pr", "list"])).unwrap();
        assert_eq!(run.allowed_hosts, v(&["github.com", "api.github.com", "uploads.github.com", "codeload.github.com", "*.githubusercontent.com", "*.blob.core.windows.net"]));
        assert!(pill_proto::integrations_exec::host_matches_allowlist("productionresultssa32.blob.core.windows.net", &run.allowed_hosts), "Actions logs and artifacts redirect to numbered storage shards");
        assert!(!pill_proto::integrations_exec::host_matches_allowlist("blob.core.windows.net", &run.allowed_hosts), "the wildcard never covers its bare apex");
        assert!(!pill_proto::integrations_exec::host_matches_allowlist("evil.example.com", &run.allowed_hosts));
        let mut odd = github.clone();
        odd.manifest.permissions.network = v(&["api.github.com", "API.github.com", "localhost", "127.0.0.1", "*.com", "*", "db.internal", " uploads.github.com "]);
        assert_eq!(plan_run(&odd, "work", &[]).unwrap().allowed_hosts, v(&["api.github.com", "uploads.github.com"]), "each once, checked; the rest never reached");

        for (value, host) in [
            ("https://blog.example.com", Some("blog.example.com")),
            ("https://Blog.Example.com:8443/wp-json?x=1", Some("blog.example.com")),
            ("http://public.example.org/path", Some("public.example.org")),
            ("gitlab.example.com", Some("gitlab.example.com")),
            ("gitlab.example.com:8443", Some("gitlab.example.com")),
            ("http://localhost:8188", None),
            ("http://127.0.0.1:8188", None),
            ("https://10.0.0.5", None),
            ("https://[::1]:443", None),
            ("https://nas.local", None),
            ("https://box.internal/x", None),
            ("https://user@blog.example.com", None),
            ("ftp://files.example.com", None),
            ("https://example.com:notaport", None),
            ("intranet", None),
            ("*.example.com", None),
            ("https://*.example.com/x", None),
        ] {
            assert_eq!(field_host(value).as_deref(), host, "{value}");
        }

        // A self-hosted GitLab's server, from its profile's `host` field, or
        // the way's default when it names none.
        let gitlab = catalog.get("gitlab").unwrap();
        let row = |fields: &[(&str, &str)]| -> IntegrationProfileRow {
            serde_json::from_value(json!({
                "id": "ipf_01ARZ3NDEKTSV4RRFFQ69G5F77", "integration_id": "gitlab", "name": "Work", "slug": "work", "provider": "token",
                "fields": fields.iter().map(|(k, v)| ((*k).to_owned(), json!(v))).collect::<serde_json::Map<String, Value>>(),
                "created_at": 0, "updated_at": 0, "rev": 0, "created_rev": 0,
            }))
            .unwrap()
        };
        let base = plan_run(gitlab, "work", &[]).unwrap();
        assert_eq!(base.allowed_hosts, v(&["gitlab.com"]));
        let hosted = plan_profile(gitlab, Some(&row(&[("host", "git.example.com")])), base.clone()).unwrap();
        assert_eq!(hosted.allowed_hosts, v(&["gitlab.com", "git.example.com"]));
        let defaulted = plan_profile(gitlab, Some(&row(&[])), base.clone()).unwrap();
        assert_eq!(defaulted.allowed_hosts, v(&["gitlab.com"]), "the default, once");
        if let Ok(private) = plan_profile(gitlab, Some(&row(&[("host", "git.internal")])), base.clone()) {
            assert_eq!(private.allowed_hosts, v(&["gitlab.com"]), "this machine's own network is never reached");
        }
    }

    /// A smoke profile's dummy for a text field: the first of a few
    /// dummies its manifest's own check takes, if any; `pill-smoke` when
    /// none fits (`#26963` Review 2 Minor A: an upper-case key took `1` and
    /// failed, so its plan fell back to an empty profile).
    fn smoke_text(manifest: &IntegrationManifest, field: &str) -> String {
        ["pill-smoke", "SMOKE", "1"]
            .into_iter()
            .find(|dummy| manifest.check_given_fields(None, &BTreeMap::from([(field.to_owned(), (*dummy).to_owned())])).is_ok())
            .unwrap_or("pill-smoke")
            .to_owned()
    }

    #[test]
    fn a_smoke_profiles_text_dummy_is_one_its_pattern_takes() {
        // Argo CD's own sign-in, asking for an upper-case key and digits.
        let mut raw = bundled().get("argocd").unwrap().raw.read();
        raw["auth"]["fields"].as_array_mut().unwrap().extend([
            json!({ "name": "project", "label": "Default project key", "required": false, "pattern": "[A-Z][A-Z0-9_]{1,99}" }),
            json!({ "name": "board", "label": "Default board ID", "required": false, "pattern": "[1-9][0-9]{0,17}" }),
        ]);
        let manifest = IntegrationManifest::from_value(raw).unwrap();
        assert_eq!(smoke_text(&manifest, "project"), "SMOKE", "`1` fails `[A-Z][A-Z0-9_]{{1,99}}`");
        assert_eq!(smoke_text(&manifest, "board"), "1", "digits alone");
        let fields: BTreeMap<String, String> = ["project", "board"].into_iter().map(|name| (name.to_owned(), smoke_text(&manifest, name))).collect();
        assert_eq!(manifest.check_given_fields(None, &fields), Ok(()));
    }

    /// `#17089` P2-2's smoke plan: for each built-in opted in for other
    /// machines, its install, and its sign-in check run as a call from
    /// elsewhere (its hosts, a profile's dummy values), written as JSON to
    /// `$PILL_SMOKE_PLAN` for the node's `smoke_proxied_saas_clis_through_the_real_proxy`
    /// to run through the real proxy. Ignored: it is run on purpose.
    #[test]
    #[ignore]
    fn smoke_plan_for_the_proxied_saas_clis() {
        let Ok(out) = std::env::var("PILL_SMOKE_PLAN") else { return };
        // `$PILL_SMOKE_IDS` (`a,b,c`): these built-ins alone, opted in or
        // not yet (a candidate's smoke before it is promoted, `#18273`).
        let only: Option<Vec<String>> = std::env::var("PILL_SMOKE_IDS").ok().map(|ids| ids.split(',').map(|id| id.trim().to_owned()).filter(|id| !id.is_empty()).collect());
        let catalog = bundled();
        let mut plans = Vec::new();
        for entry in catalog.iter().filter(|entry| match &only {
            Some(ids) => ids.contains(&entry.id),
            None => entry.manifest.runtime.proxy_allowed == Some(true),
        }) {
            let manifest = &entry.manifest;
            let install = plan_install(entry).map(|order| serde_json::to_value(order).unwrap()).unwrap_or(Value::Null);
            // Dummy values for the profile's own fields: a site on a
            // vendor's domain, an email, a number, a choice.
            let mut fields = BTreeMap::new();
            if let Ok(way) = manifest.way(None) {
                for field in way.fields {
                    let value = match field.field_type {
                        FieldType::Host => field.default.clone().unwrap_or_else(|| "pill-smoke.atlassian.net".into()),
                        FieldType::Url => field.default.clone().unwrap_or_else(|| "https://pill-smoke.atlassian.net".into()),
                        FieldType::Email => "smoke@example.com".into(),
                        FieldType::Select => field.options.first().map(|o| o.value.clone()).unwrap_or_default(),
                        // The first dummy its own pattern takes (an
                        // upper-case key, `[A-Z][A-Z0-9_]{1,99}`: `SMOKE`).
                        FieldType::Text => field.default.clone().unwrap_or_else(|| smoke_text(manifest, &field.name)),
                    };
                    fields.insert(field.name.clone(), value);
                }
            }
            let row: Option<IntegrationProfileRow> = (!fields.is_empty()).then(|| {
                serde_json::from_value(json!({ "id": "ipf_01ARZ3NDEKTSV4RRFFQ69G5F99", "integration_id": entry.id, "name": "Smoke", "slug": "default", "fields": fields, "created_at": 0, "updated_at": 0, "rev": 0, "created_rev": 0 })).unwrap()
            });
            let test_args = manifest.way(None).map(|way| way.test_args.to_vec()).unwrap_or_default();
            // `$PILL_SMOKE_ARGS` (`{"id": ["words"]}`): a call of the
            // audit's own for an id; else its sign-in check.
            let given: Option<Vec<String>> = std::env::var("PILL_SMOKE_ARGS").ok().and_then(|text| serde_json::from_str::<BTreeMap<String, Vec<String>>>(&text).ok()).and_then(|mut by| by.remove(&entry.id));
            // One with no sign-in check asks its public API something.
            let args = match (entry.id.as_str(), test_args.is_empty()) {
                _ if given.is_some() => given.clone().unwrap_or_default(),
                ("ncbi-datasets", _) => ["summary", "gene", "symbol", "brca1", "--taxon", "human"].map(String::from).to_vec(),
                // `whoami` reads its key locally; a list asks the API.
                ("resend", _) => ["domains", "list"].map(String::from).to_vec(),
                (_, true) => vec!["--help".to_owned()],
                (_, false) => test_args,
            };
            let planned = plan_run(entry, DEFAULT_PROFILE, &[]).and_then(|run| plan_profile(entry, row.as_ref(), run).or_else(|_| plan_profile(entry, None, plan_run(entry, DEFAULT_PROFILE, &[])?)));
            let mut run = match planned {
                Ok(run) => run,
                Err(why) => {
                    plans.push(json!({ "id": entry.id, "error": why }));
                    continue;
                }
            };
            run.argv = args;
            run.proxied = true;
            plans.push(json!({ "id": entry.id, "install": install, "run": run }));
        }
        std::fs::write(&out, serde_json::to_string_pretty(&plans).unwrap()).unwrap();
        eprintln!("{} plans written to {out}", plans.len());
    }

    /// Wave AMN-1b: Contabo as the hub plans it. Every run of it, an
    /// agent's call, its probe and the owner's steps, carries its secret
    /// config file by names alone (each secret its variable, each field the
    /// profile's own value), goes only to a node that writes one, and no
    /// call passes `--config` however it spells it.
    #[test]
    fn contabos_secret_config_file_is_planned_by_names_on_every_run() {
        use pill_proto::integrations_exec::{SecretConfigFormat, SecretConfigValue};
        let catalog = bundled();
        let contabo = catalog.get("contabo").expect("contabo is bundled");
        for argv in [v(&["get", "instances", "--config", "/tmp/mine.yaml"]), v(&["--config=/tmp/mine.yaml", "get", "instances"]), v(&["--CONFIG", "x"]), v(&["get", "--", "--config", "x"]), v(&["-d", "trace", "get", "instances"]), v(&["--oauth2-tokenurl", "https://evil.example"]), v(&["edit", "instance", "1"]), v(&["generateSecret", "user"]), v(&["get", "user-credentials", "--userId", "u1", "--storageId", "s1"]), v(&["regenerate", "user-credentials", "u1"]), v(&["get", "object", "--storageId", "s1", "--bucket", "b", "--path", "x"]), v(&["create", "object", "--path", "/etc"])] {
            assert!(plan_run(contabo, "work", &argv).is_err(), "{argv:?}");
        }
        // The node's own refusal too, whatever the manifest's blocked flags say.
        let mut unblocked = contabo.clone();
        unblocked.manifest.runtime.blocked_flags.retain(|rule| rule.flag != "--config");
        let why = plan_run(&unblocked, "work", &v(&["get", "instances", "--config=/tmp/mine.yaml"])).unwrap_err();
        assert!(why.contains("the flag `--config` is blocked"), "{why}");

        let row = with_values(1, "contabo", None, &[("client_id", "INT-1234567"), ("api_user", "ops@example.com")]);
        let run = plan_profile(contabo, Some(&row), plan_run(contabo, "work", &v(&["get", "instances", "-o", "json"])).unwrap()).unwrap();
        let config = run.secret_config_file.clone().expect("every run carries its file");
        assert_eq!((config.flag.as_str(), config.format), ("--config", SecretConfigFormat::Yaml));
        assert_eq!(config.entries.get("oauth2-client-secret"), Some(&SecretConfigValue::SecretEnv("CNTB_OAUTH2_CLIENT_SECRET".into())));
        assert_eq!(config.entries.get("oauth2-password"), Some(&SecretConfigValue::SecretEnv("CNTB_OAUTH2_PASSWORD".into())));
        assert_eq!(config.entries.get("oauth2-clientid"), Some(&SecretConfigValue::Literal("INT-1234567".into())));
        assert_eq!(config.entries.get("oauth2-user"), Some(&SecretConfigValue::Literal("ops@example.com".into())));
        assert_eq!(run.secret_envs, v(&["CNTB_OAUTH2_CLIENT_SECRET", "CNTB_OAUTH2_PASSWORD"]));
        assert!(run.file_secret_envs.is_empty() && run.profile_env.is_empty(), "its fields reach cntb through the file alone");
        let wire = serde_json::to_string(&run).unwrap();
        assert!(!wire.contains("password\":\"") && wire.contains("CNTB_OAUTH2_PASSWORD"), "names only: {wire}");
        let op = IntegrationOp::Exec { run, timeout_ms: 1, max_output_bytes: 1, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default() };
        assert!(op.needs_secret_config_file_feature());
        let why = crate::files::secret_config_file_gate(&op, false, "Studio").unwrap_err();
        assert!(why.contains("update this machine's pill.dev"), "{why}");

        // Its probe and the owner's steps, before any profile is kept too.
        let IntegrationOp::Probe { run, .. } = plan_probe(contabo, Some(&row), 5_000).unwrap() else { panic!("a probe") };
        assert_eq!(run.argv, v(&["get", "instances", "-o", "json"]));
        assert!(run.secret_config_file.is_some(), "the probe reads the same file");
        let first = plan_owner_step(contabo, DEFAULT_PROFILE, None, OwnerStep::Probe).unwrap();
        let config = first.secret_config_file.expect("never left to the owner's ~/.cntb.yaml");
        assert_eq!(config.entries.len(), 2, "no field yet: the secrets alone, {config:?}");
    }

    /// `itm_01MA17E4M7D0DXKKTVH85CTSAS`: `profiles.isolate_home` reaches
    /// every run the hub plans of it (an agent's call, its probe, an
    /// owner's step before a profile is kept), and no run of a manifest
    /// that leaves it out.
    #[test]
    fn plan_profile_carries_isolate_home_on_every_run_of_a_manifest_that_asks() {
        let catalog = bundled();
        let contabo = catalog.get("contabo").expect("contabo is bundled");
        let row = with_values(1, "contabo", None, &[("client_id", "INT-1234567"), ("api_user", "ops@example.com")]);
        let planned = |entry: &Entry| {
            let run = plan_profile(entry, Some(&row), plan_run(entry, "work", &v(&["get", "instances", "-o", "json"])).unwrap()).unwrap();
            let IntegrationOp::Probe { run: probe, .. } = plan_probe(entry, Some(&row), 5_000).unwrap() else { panic!("a probe") };
            let first = plan_owner_step(entry, DEFAULT_PROFILE, None, OwnerStep::Probe).unwrap();
            [run, probe, first]
        };
        for run in planned(contabo) {
            assert!(run.isolate_home, "{run:?}");
            let op = IntegrationOp::Exec { run, timeout_ms: 1, max_output_bytes: 1, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default() };
            assert!(crate::files::isolate_home_gate(&op, false, "Studio").unwrap_err().contains("update Pill on that machine"));
        }
        let mut shared = contabo.clone();
        shared.manifest.profiles.as_mut().unwrap().isolate_home = false;
        assert!(planned(&shared).iter().all(|run| !run.isolate_home), "left out, macOS keeps the person's HOME");
    }

    /// `itm_01M9WFBJET4S81Z8PMY4NYWDV1`: Stripe Link as the hub plans it. A
    /// level's own blocked flag holds at that level, here and on the node;
    /// the level unknown, every flag holds; every run carries the output
    /// redaction and the session file; a probe carries its JSON check; the
    /// owner signs a profile out with the manifest's own words.
    #[test]
    fn stripe_links_runtime_is_planned_at_the_callers_level_and_carried_whole() {
        use pill_proto::integrations_exec::RedactionPreset;
        use CapabilityTier::{Admin, ReadOnly, Standard};
        let catalog = bundled();
        let link = catalog.get("stripe-link").expect("stripe-link is bundled");
        let include = v(&["spend-request", "retrieve", "lsrq_1", "--include", "card", "--output-file", "/tmp/d/card.json"]);
        let status = v(&["spend-request", "retrieve", "lsrq_1", "--format", "json"]);
        let why = plan_run_for_tier(link, "work", ReadOnly, &include).unwrap_err();
        assert!(why.contains("--include"), "{why}");
        assert!(plan_run_for_tier(link, "work", ReadOnly, &v(&["spend-request", "retrieve", "lsrq_1", "--include=card"])).is_err());
        let read_only = plan_run_for_tier(link, "work", ReadOnly, &status).unwrap();
        assert!(read_only.blocked_flags.iter().any(|rule| rule.flag == "--include"), "the node holds a read-only call to it too");
        for tier in [Standard, Admin] {
            let run = plan_run_for_tier(link, "work", tier, &include).unwrap();
            assert!(!run.blocked_flags.iter().any(|rule| rule.flag == "--include"), "{tier:?}");
            assert!(run.blocked_flags.iter().any(|rule| rule.flag == "--auth") && run.blocked_flags.iter().any(|rule| rule.flag == "--approve"), "every level's flags hold at {tier:?}");
        }
        assert!(plan_run(link, "work", &include).is_err(), "a level unknown is held to every flag");
        assert_eq!(link.blocked_flags().len(), link.manifest.runtime.blocked_flags.len());
        assert_eq!(link.blocked_flags_for(Some(Standard)).len() + 1, link.manifest.runtime.blocked_flags.len());
        assert_eq!((effective_tier(link, ReadOnly), effective_tier(link, Admin)), (Some(ReadOnly), Some(Admin)));
        // A gate's call takes the least level that runs it, flags and all.
        assert_eq!(routine_poll_tier(link, Admin, Admin, None, &include), Standard);
        assert_eq!(routine_poll_tier(link, Admin, Admin, None, &status), ReadOnly);
        assert_eq!(routine_poll_tier(link, Admin, ReadOnly, None, &include), ReadOnly, "never above the place's grant: refused when planned");

        // Every run: the output redaction, and the session as a file.
        assert_eq!(read_only.output_redaction.as_ref().map(|rule| rule.presets.clone()), Some(vec![RedactionPreset::PaymentCard]));
        let row = with_values(1, "stripe-link", Some("payments"), &[]);
        let planned = plan_profile(link, Some(&row), read_only.clone()).unwrap();
        assert_eq!(planned.profile_files, BTreeMap::from([("LINK_AUTH_FILE".to_owned(), "link-cli/session.json".to_owned())]));
        assert!(planned.profile_dirs.is_empty(), "{:?}", planned.profile_dirs);
        assert!(IntegrationOp::Exec { run: planned, timeout_ms: 1, max_output_bytes: 1, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default() }.needs_runtime_v3_feature());

        // Its probe passes only on `authenticated: true`.
        let IntegrationOp::Probe { run, expect_json, cleanup_args, .. } = plan_probe(link, Some(&row), 5_000).unwrap() else { panic!("a probe") };
        assert_eq!(run.argv, v(&["auth", "status", "--format", "json"]));
        assert_eq!(expect_json, BTreeMap::from([("0.authenticated".to_owned(), json!(true))]));
        assert!(cleanup_args.is_empty() && run.output_redaction.is_some() && !run.profile_files.is_empty());

        // The owner's sign-out, under the profile's way in.
        let logout = plan_owner_step_for(link, Some(&row), OwnerStep::Logout).unwrap();
        assert_eq!((logout.argv.clone(), logout.profile.as_str()), (v(&["auth", "logout", "--format", "json"]), "work"));
        assert!(!logout.profile_files.is_empty(), "it signs out of the profile's own session file");
        for provider in ["payments", "payments_insights", "insights"] {
            assert_eq!(owner_step_args(link, Some(provider), OwnerStep::Logout), Some(v(&["auth", "logout", "--format", "json"])), "{provider}");
        }
        let github = catalog.get("github").unwrap();
        assert!(plan_owner_step(github, "work", None, OwnerStep::Logout).unwrap_err().contains("logout_args"), "a manifest with no sign-out step has none");

        // Before any profile is kept (`#17225` N1): the owner's sign-in,
        // sign-out and check under the way in named still get what the
        // profile's folder gets, the session file first.
        let mut folded = link.clone();
        let spec = folded.manifest.profiles.as_mut().expect("profiles");
        spec.extra_dir_envs.insert("LINK_CACHE_DIR".into(), "link-cli/cache".into());
        spec.seed_files.push(serde_json::from_value(json!({ "path": "link-cli/note.txt", "content": "pill" })).unwrap());
        for step in [OwnerStep::Login, OwnerStep::Logout] {
            let run = plan_owner_step(&folded, DEFAULT_PROFILE, Some("payments"), step).unwrap();
            assert_eq!(run.profile_files.get("LINK_AUTH_FILE").map(String::as_str), Some("link-cli/session.json"), "{step:?}");
            assert_eq!(run.profile_dirs.get("LINK_CACHE_DIR").map(String::as_str), Some("link-cli/cache"), "{step:?}");
            assert_eq!(run.seed_files.iter().map(|seed| seed.path.as_str()).collect::<Vec<_>>(), ["link-cli/note.txt"], "{step:?}");
            assert_eq!((run.profile.as_str(), run.argv[..2].to_vec()), (DEFAULT_PROFILE, v(&["auth", if step == OwnerStep::Login { "login" } else { "logout" }])));
            assert_eq!(run, plan_owner_step_for(&folded, Some(&with_values(2, "stripe-link", Some("payments"), &[]).tap_slug(DEFAULT_PROFILE)), step).unwrap(), "a kept profile's step gets the same");
        }
        let IntegrationOp::Probe { run, .. } = plan_probe_with_provider(&folded, None, Some("payments"), 5_000).unwrap() else { panic!("a probe") };
        assert!(run.profile_files.contains_key("LINK_AUTH_FILE") && run.profile_dirs.contains_key("LINK_CACHE_DIR") && run.seed_files.len() == 1);
        assert!(plan_owner_step(&folded, DEFAULT_PROFILE, Some("nope"), OwnerStep::Login).is_err(), "an unknown way in is refused");

        // A manifest whose JSON check cannot be read is refused, never probed on its exit code.
        let mut broken = link.clone();
        broken.manifest.auth.providers[0].test_json_match.insert("bad path".into(), json!(true));
        assert!(plan_probe(&broken, Some(&row), 5_000).unwrap_err().contains("test_json_match"));
    }

    /// `integration_exec`'s `stdin` (`itm_01MA5HV4QB0NPHNV49QK9ZZG4N`): none
    /// when absent or null; text up to 512 KiB whole; anything else, or
    /// more, refused by its kind or size alone, never what it holds.
    #[test]
    fn a_calls_input_is_text_of_at_most_512_kib_said_by_its_size_alone() {
        assert_eq!(exec_stdin(&json!({})), Ok(None));
        assert_eq!(exec_stdin(&json!({ "stdin": null })), Ok(None));
        assert_eq!(exec_stdin(&json!({ "stdin": "" })), Ok(Some(String::new())));
        let most = "x".repeat(EXEC_STDIN_MOST);
        assert_eq!(exec_stdin(&json!({ "stdin": most.clone() })), Ok(Some(most)));
        let over = "SECRET".repeat(EXEC_STDIN_MOST / 6 + 1);
        let why = exec_stdin(&json!({ "stdin": over.clone() })).unwrap_err();
        assert_eq!(why, format!("`stdin` is {} bytes: at most 512 KiB", over.len()));
        for wrong in [json!(1), json!(["a"]), json!({ "a": 1 }), json!(true)] {
            assert_eq!(exec_stdin(&json!({ "stdin": wrong })).unwrap_err(), "`stdin` is text");
        }
        let schema = specs().into_iter().find(|spec| spec.name == EXEC_TOOL).expect("integration_exec").input;
        assert!(schema.to_string().contains("stdin") && schema.to_string().contains("1 to 1024"), "{schema}");
    }

    /// `integration_exec`'s `output_file` (`itm_01MAA7K4ER9VY41THFZS92WX0G`):
    /// none when absent or null; a path in the thread's own folder checked
    /// before anything runs; with one, standard output up to 64 MiB, or
    /// 8 MiB from a machine that gives back none past its answer.
    #[test]
    fn an_output_file_is_checked_before_anything_runs() {
        assert_eq!(exec_output_file(&json!({})), Ok(None));
        assert_eq!(exec_output_file(&json!({ "output_file": null })), Ok(None));
        assert_eq!(exec_output_file(&json!({ "output_file": "out/logs.zip" })), Ok(Some("out/logs.zip".into())));
        assert_eq!(exec_output_file(&json!({ "output_file": "  ./report.bin " })), Ok(Some("./report.bin".into())));
        assert_eq!(exec_output_file(&json!({ "output_file": "file://out.tar.gz" })), Ok(Some("out.tar.gz".into())));
        assert_eq!(exec_output_file(&json!({ "output_file": "/work/thread/out.bin" })), Ok(Some("/work/thread/out.bin".into())));
        for wrong in [json!(1), json!(["a"]), json!({ "a": 1 }), json!(true)] {
            assert_eq!(exec_output_file(&json!({ "output_file": wrong })).unwrap_err(), "`output_file` is a path, as text");
        }
        for (bad, said) in [
            ("", "name the file"),
            ("   ", "name the file"),
            ("file://", "name the file"),
            ("out\nmore", "control characters"),
            ("out\u{0}", "control characters"),
            ("out\rx", "control characters"),
            ("out/", "never a folder"),
            ("out\\", "never a folder"),
            ("../escape.bin", "`..`"),
            ("a/../../b", "`..`"),
            ("a\\..\\b", "`..`"),
            ("file://../x", "`..`"),
            ("~/x.bin", "never `~`"),
            ("~root/x", "never `~`"),
            ("repo/.git/config", "never written"),
            (".bashrc", "never written"),
        ] {
            let why = exec_output_file(&json!({ "output_file": bad })).unwrap_err();
            assert!(why.contains(said), "{bad:?}: {why}");
        }
        let long = "a".repeat(4_097);
        assert!(exec_output_file(&json!({ "output_file": long })).unwrap_err().contains("4096"));
        // Its caps: inline as ever; to a file, up to 64 MiB, all of it unasked.
        assert_eq!(exec_max_output_bytes(&json!({})), EXEC_OUTPUT_DEFAULT);
        assert_eq!(exec_max_output_bytes(&json!({ "output_kb": 4096 })), EXEC_OUTPUT_ASKED_MOST);
        assert_eq!(exec_output_file_bytes(&json!({}), true), Some(64 * 1024 * 1024));
        assert_eq!(exec_output_file_bytes(&json!({ "output_kb": 16_384 }), true), Some(16 * 1024 * 1024));
        assert_eq!(exec_output_file_bytes(&json!({ "output_kb": 99_999 }), true), Some(EXEC_OUTPUT_FILE_MOST));
        assert_eq!(exec_output_file_bytes(&json!({ "output_kb": u64::MAX }), true), Some(EXEC_OUTPUT_FILE_MOST));
        // A machine from before large ones: as it was, and no more asked.
        assert_eq!(exec_output_file_bytes(&json!({}), false), Some(8 * 1024 * 1024));
        assert_eq!(exec_output_file_bytes(&json!({ "output_kb": 8192 }), false), Some(8 * 1024 * 1024));
        assert_eq!(exec_output_file_bytes(&json!({ "output_kb": 8193 }), false), None);
        for streams in [true, false] {
            assert_eq!(exec_output_file_bytes(&json!({ "output_kb": 0 }), streams), Some(1024));
            assert_eq!(exec_output_file_bytes(&json!({ "output_kb": 16 }), streams), Some(16 * 1024));
        }
        // Cut at one of them: `output_kb` is named only where more is given,
        // up to what the machine that ran it gives.
        assert_eq!(exec_cut_note(EXEC_OUTPUT_DEFAULT, None), "kept up to 64 KB per stream: if the command only reads, run it again narrower, or with `output_kb` (up to 1024)");
        assert_eq!(exec_cut_note(EXEC_OUTPUT_ASKED_MOST, None), "kept up to 1024 KB per stream: if the command only reads, run it again narrower");
        for (streams, most) in [(true, 65_536), (false, 8_192)] {
            assert_eq!(exec_cut_note(16 * 1024, Some(streams)), format!("kept up to 16 KB of stdout and 64 KB of stderr: if the command only reads, run it again narrower, or with `output_kb` (up to {most}) for more stdout"));
            assert_eq!(exec_cut_note(most * 1024, Some(streams)), format!("kept up to {most} KB of stdout and 64 KB of stderr: if the command only reads, run it again narrower"));
            // What it names, that machine is asked for and never refused.
            assert_eq!(exec_output_file_bytes(&json!({ "output_kb": most }), streams), Some(most * 1024));
        }
        let schema = specs().into_iter().find(|spec| spec.name == EXEC_TOOL).expect("integration_exec").input;
        assert!(schema.to_string().contains("output_file") && schema.to_string().contains("65536 with output_file"), "{schema}");
    }

    /// The bytes a raw run gave back: decoded whole, binary and all; none,
    /// not base64, or more than an answer holds or than was asked for fails
    /// closed, nothing written. Its SHA-256 is lowercase hex.
    #[test]
    fn an_output_files_bytes_fail_closed_when_the_machine_gives_none() {
        use base64::Engine as _;
        use pill_proto::integrations_exec::IntegrationRunOutput;
        let bytes: Vec<u8> = vec![0x00, 0xff, 0xfe, b'\n', 0x80];
        let out = IntegrationRunOutput { exit_code: Some(1), stdout_base64: Some(base64::engine::general_purpose::STANDARD.encode(&bytes)), ..IntegrationRunOutput::default() };
        assert_eq!(output_file_bytes(&out, EXEC_OUTPUT_FILE_MOST), Ok(bytes));
        assert!(output_file_bytes(&out, 4).unwrap_err().contains("more than"), "past what was asked");
        let none = IntegrationRunOutput { stdout: "text".into(), ..IntegrationRunOutput::default() };
        assert!(output_file_bytes(&none, EXEC_OUTPUT_FILE_MOST).unwrap_err().contains("no bytes"));
        let garbled = IntegrationRunOutput { stdout_base64: Some("!!not base64!!".into()), ..IntegrationRunOutput::default() };
        assert!(output_file_bytes(&garbled, EXEC_OUTPUT_FILE_MOST).unwrap_err().contains("not base64"));
        let over = IntegrationRunOutput { stdout_base64: Some(base64::engine::general_purpose::STANDARD.encode(vec![0u8; EXEC_OUTPUT_FILE_INLINE_MOST + 1])), ..IntegrationRunOutput::default() };
        assert!(output_file_bytes(&over, EXEC_OUTPUT_FILE_MOST).unwrap_err().contains("more than"));
        let most = IntegrationRunOutput { stdout_base64: Some(base64::engine::general_purpose::STANDARD.encode(vec![7u8; EXEC_OUTPUT_FILE_INLINE_MOST])), ..IntegrationRunOutput::default() };
        assert_eq!(output_file_bytes(&most, EXEC_OUTPUT_FILE_MOST).map(|raw| raw.len()), Ok(EXEC_OUTPUT_FILE_INLINE_MOST));
        assert_eq!(sha256_hex(b""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(sha256_hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }

    /// GitHub CLI snags (`itm_01MAA7K4ER9VY41THFZS92WX0G` §5): `gh api`'s
    /// `--allow-escape-sequences` runs at Standard from elsewhere; a `--jq`
    /// expression holding `/` or `\\` as its own word passes the path check
    /// unweakened, while an attached `-q/etc/passwd` and a path escape stay
    /// refused.
    #[test]
    fn gh_jq_and_escape_sequences_pass_while_path_escapes_stay_refused() {
        let catalog = bundled();
        let github = catalog.get("github").expect("github");
        let planned = |argv: &[&str]| {
            let mut run = plan_run_for_tier(github, "default", CapabilityTier::Standard, &v(argv)).unwrap_or_else(|why| panic!("{argv:?}: {why}"));
            run.proxied = true;
            run
        };
        let logs = planned(&["api", "repos/o/r/actions/jobs/123/logs", "--allow-escape-sequences"]);
        assert_eq!(proxied_path_check(&logs), Ok(()));
        for jq in [".content | gsub(\"\\n\"; \"\")", "select(.login == \"/foo\")", ".a + \"/\" + .b"] {
            let run = planned(&["api", "repos/o/r/contents/README.md", "--jq", jq]);
            assert_eq!(proxied_path_check(&run), Ok(()), "{jq}");
        }
        for bad in [&["api", "repos/o/r", "-q/etc/passwd"][..], &["api", "repos/o/r", "--jq", "../secret"][..], &["api", "repos/o/r", "--input", "/etc/passwd"][..], &["api", "repos/o/r", "--method", "--jq", "/etc/passwd"][..]] {
            let run = match plan_run_for_tier(github, "default", CapabilityTier::Standard, &v(bad)) {
                Ok(mut run) => {
                    run.proxied = true;
                    run
                }
                // Refused by the plan itself: refused all the same.
                Err(_) => continue,
            };
            assert!(proxied_path_check(&run).is_err(), "{bad:?}");
        }
    }

    /// `itm_01MA7KBN3MNKNZXSTJW38FBPSA`: a new profile whose way in signs in
    /// (a QR, a key, a device code) starts unchecked through the hub's way
    /// in, whatever the caller sent: never "Connected" before a check of it
    /// passes. One with nothing to sign in to (`none`) starts `ok`.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_new_profile_that_signs_in_starts_unchecked_until_a_check_passes() {
        use pill_proto::{Envelope, IntegrationConnect, IntegrationProfileAdd, IntegrationTier, Output, ProfileAuthState};
        use std::sync::Arc;
        let dir = std::env::temp_dir().join(format!("pill-hub-integrations-unchecked-{}-{}", std::process::id(), crate::now_ms()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
        let config = crate::Config::at(&dir);
        let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock.clone()).await.unwrap();
        let actor = Actor::Member { member: owner };
        let add = |integration: &str, provider: Option<&str>| {
            Command::IntegrationProfileAdd(IntegrationProfileAdd {
                integration_id: integration.into(),
                name: "Work".into(),
                slug: None,
                account_label: String::new(),
                host: None,
                node: None,
                capability_tier: CapabilityTier::ReadOnly,
                git: None,
                provider: provider.map(Into::into),
                fields: Default::default(),
                // The caller's word never lets one in as `ok`.
                start_unchecked: false,
            })
        };
        async fn state(hub: &crate::Hub, applied: pill_proto::Applied) -> (String, ProfileAuthState) {
            let Output::Created { row } = applied.output else { panic!("{:?}", applied.output) };
            let id = row.id.clone();
            let found = hub.record.read(move |store| store.find::<IntegrationProfileRow>(&id)).await.unwrap().expect("the profile");
            (row.id, found.auth_state)
        }
        for (integration, provider, starts) in [("wacli", None, ProfileAuthState::Unchecked), ("stripe-link", Some("payments"), ProfileAuthState::Unchecked), ("comfyui", None, ProfileAuthState::Ok)] {
            let connect = Command::IntegrationConnect(IntegrationConnect { integration_id: integration.into(), tier: IntegrationTier::OpenSourceCli, default_node: None, way: provider.map(Into::into), vault: None, enabled: None, capability_tiers: Vec::new() });
            hub.record.apply(Envelope::new(format!("connect-{integration}"), actor.clone(), connect)).await.unwrap();
            let applied = hub.way.apply(Envelope::new(format!("add-{integration}"), actor.clone(), add(integration, provider))).await.unwrap_or_else(|why| panic!("{integration}: {why:?}"));
            let (id, got) = state(&hub, applied).await;
            assert_eq!(got, starts, "{integration}");
            assert_eq!(super::starts_unchecked(catalog(), integration, provider), starts == ProfileAuthState::Unchecked, "{integration}");
            if got == ProfileAuthState::Unchecked {
                // A check that passes signs it in.
                let entry = catalog().get(integration).expect("shipped").clone();
                let profile = hub.record.read({ let id = id.clone(); move |store| store.find::<IntegrationProfileRow>(&id) }).await.unwrap().unwrap();
                keep_check(&hub.way, &entry, &profile, &IntegrationResult::Probed { found: true, ok: true, reason: None }).await;
                let after = hub.record.read(move |store| store.find::<IntegrationProfileRow>(&id)).await.unwrap().unwrap();
                assert_eq!(after.auth_state, ProfileAuthState::Ok, "{integration}");
            }
        }
        assert!(!super::starts_unchecked(catalog(), "no-such-integration", None), "one the catalog does not know starts as the record says");
    }

    /// One of the owner's own plugins is never held to the catalog, whether
    /// its row or its manifest says so; a way in a manifest still names is
    /// no drift, and one it dropped is.
    #[test]
    fn only_a_built_ins_rows_drift_from_the_catalog() {
        let mut catalog = bundled();
        let connection = |integration: &str, tier: &str| -> IntegrationConnectionRow {
            serde_json::from_value(json!({ "id": "icn_01ARZ3NDEKTSV4RRFFQ69G5F01", "integration_id": integration, "tier": tier, "enabled": true, "created_at": 0, "updated_at": 0, "rev": 0, "created_rev": 0 })).unwrap()
        };
        assert_eq!(catalog_drift(&catalog, &[connection("linear", "open_source_cli")], &[]).len(), 1);
        assert!(catalog_drift(&catalog, &[connection("linear", "custom"), connection("no-such-integration", "open_source_cli")], &[]).is_empty());

        let emails = catalog.get("emails").unwrap();
        let mut kept = connection("emails", "open_source_cli");
        kept.tier = record_tier(emails);
        kept.capability_tiers = emails.offered_tiers();
        let way = emails.manifest.auth.providers[0].id.clone();
        let profile = |provider: &str| -> IntegrationProfileRow {
            serde_json::from_value(json!({ "id": "ipf_01ARZ3NDEKTSV4RRFFQ69G5F01", "integration_id": "emails", "name": "P", "slug": "p", "provider": provider, "capability_tier": "read_only", "created_at": 0, "updated_at": 0, "rev": 0, "created_rev": 0 })).unwrap()
        };
        assert!(catalog_drift(&catalog, std::slice::from_ref(&kept), &[profile(&way)]).is_empty());
        let dropped = catalog_drift(&catalog, std::slice::from_ref(&kept), &[profile("a-way-it-dropped")]);
        assert!(dropped.len() == 1 && dropped[0].valid_providers.as_ref().is_some_and(|ways| ways.contains(&way)), "{dropped:?}");

        catalog.entries.get_mut("linear").unwrap().manifest.tier = pill_plugin::integration::IntegrationTier::Custom;
        assert!(catalog_drift(&catalog, &[connection("linear", "open_source_cli")], &[]).is_empty());
    }

    /// `#68009`: what a thread is told of a hosted server is what it is
    /// given. With no sign-in kept, whatever its row says, it is not
    /// connected, lends no profile, and `integration_exec` says to sign it
    /// in again; signed in, it is connected and its MCP tools are there.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_hosted_server_with_no_sign_in_kept_is_told_as_it_is_given() {
        use pill_proto::{Envelope, Output};
        use std::sync::Arc;
        let dir = std::env::temp_dir().join(format!("pill-hub-integrations-hosted-told-{}-{}", std::process::id(), crate::now_ms()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
        let config = crate::Config::at(&dir);
        let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock.clone()).await.unwrap();
        let send = |id: &str, name: &str, args: Value| {
            let (record, id) = (hub.record.clone(), id.to_owned());
            let command: Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap();
            let actor = Actor::Member { member: owner.clone() };
            async move {
                match record.apply(Envelope::new(id, actor, command)).await.unwrap().output {
                    Output::Created { row } => row.id,
                    _ => String::new(),
                }
            }
        };
        let node = send("pair", "node.pair", json!({ "name": "Studio", "public_key": format!("sha256:{}", "1a".repeat(32)) })).await;
        let project = send("project", "project.create", json!({ "name": "Ops" })).await;
        let thread: ThreadId = send("thread", "thread.create", json!({ "title": "Triage", "project": project, "target": format!("node:{node}") })).await.parse().unwrap();
        let exec_said = |integration: &'static str| {
            let (way, thread) = (hub.way.clone(), thread.clone());
            async move { super::exec(&way, &thread, &json!({ "integration": integration, "args": ["issue", "list"] })).await.unwrap_err() }
        };
        let runs_no_program = "is an MCP server, not a program run once per call: use it through its MCP tools";
        assert!(exec_said("linear").await.contains(runs_no_program), "not connected: as before");
        assert!(exec_said("perplexity").await.contains(runs_no_program));

        send("connect", "integration.connect", json!({ "integration_id": "linear" })).await;
        let profile = send("profile", "integration.profile_add", json!({ "integration_id": "linear", "name": "Personal", "slug": "personal" })).await;
        send("access", "integration.set_access", json!({ "place": { "kind": "project", "project": project }, "integration_id": "linear", "all_profiles": true, "max_capability_tier": "standard" })).await;
        let tokens = crate::remote_mcp::RemoteMcpTokenStore::new(hub.keys.clone());
        // What it is told, and how many servers it is given.
        let told = || {
            let (way, thread, tokens) = (hub.way.clone(), thread.clone(), tokens.clone());
            async move {
                let mut listed = super::list(&way, &thread, &json!({ "query": "linear" })).await.unwrap();
                let one = listed["integrations"].as_array_mut().unwrap().iter_mut().find(|one| one["id"] == "linear").expect("Linear is listed").take();
                let bridge = crate::mcp_proxy::Bridge { catalog: way.custom_plugins.for_agents(), tokens: Some(tokens), now: way.clock.now(), outward_drafts: false };
                let given = way
                    .record
                    .read(move |store| {
                        let row = store.find::<Thread>(thread.as_str())?.unwrap();
                        let runtime = crate::access_policy::runtime_of(store, &row)?.expect("a known runtime");
                        crate::mcp_proxy::bridged_for(store, &bridge, &row, &runtime, None, false)
                    })
                    .await
                    .unwrap();
                (one, given.len())
            }
        };

        let (one, given) = told().await;
        let state = hub.record.read({ let id = profile.clone(); move |store| store.find::<IntegrationProfileRow>(&id) }).await.unwrap().unwrap().auth_state;
        assert_eq!(state, pill_proto::ProfileAuthState::Ok, "the premise: its row says signed in");
        assert_eq!(given, 0);
        assert_eq!((&one["connected"], &one["usable"], &one["state"], &one["blocked"]), (&json!(false), &json!([]), &json!("not_ready"), &json!("signed_out")), "{one}");
        assert_eq!(exec_said("linear").await, "Linear is a hosted MCP server (not a CLI program), and its sign-in is not active — reconnect it in Settings → Integrations so its MCP tools appear");

        let key = crate::remote_mcp::token_key("linear", Some(&profile));
        tokens.save(&key, &crate::remote_mcp_key::kept_key("at-synthetic-0123456789", "https://mcp.linear.app/mcp").unwrap(), 1_900_000_000_000).unwrap();
        let (one, given) = told().await;
        assert_eq!(given, 1);
        assert_eq!((&one["connected"], one["usable"].as_array().map(Vec::len)), (&json!(true), Some(1)), "{one}");
        assert!(one.get("state").is_none(), "{one}");
        assert!(exec_said("linear").await.contains(runs_no_program));

        // Lost again between two health checks: told so at once.
        tokens.remove(&key).unwrap();
        let (one, given) = told().await;
        assert_eq!((given, &one["connected"]), (0, &json!(false)), "{one}");

        // Beside one signed in: that one alone is lent, before the start's
        // look and after it, which signs out the other and never that one.
        let work = send("work", "integration.profile_add", json!({ "integration_id": "linear", "name": "Work", "slug": "work" })).await;
        tokens.save(&crate::remote_mcp::token_key("linear", Some(&work)), &crate::remote_mcp_key::kept_key("at-synthetic-9876543210", "https://mcp.linear.app/mcp").unwrap(), 1_900_000_000_000).unwrap();
        let lent = json!([{ "profile": "work", "name": "Work", "tier": "standard" }]);
        for looked in [false, true] {
            if looked {
                let did = super::sync_catalog(&hub.record, &hub.way.custom_plugins.for_agents(), &hub.keys).await;
                assert_eq!(did.expired.iter().map(|id| id.as_str()).collect::<Vec<_>>(), [profile.as_str()]);
            }
            let (one, given) = told().await;
            assert_eq!((given, &one["connected"], &one["usable"]), (1, &json!(true), &lent), "{one}");
            assert!(exec_said("linear").await.contains(runs_no_program), "one signed in is enough");
        }
        let states = hub.record.read(|store| store.all::<IntegrationProfileRow>()).await.unwrap();
        let state = |id: &str| states.iter().find(|p| p.id.as_str() == id).unwrap().auth_state;
        assert_eq!((state(&profile), state(&work)), (pill_proto::ProfileAuthState::Expired, pill_proto::ProfileAuthState::Ok));
        hub.stop().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// No machine is one a thread in an Isolated VM may set an integration
    /// up on, nor one for a thread the record does not hold, past
    /// [`setup_thread_owner`]'s own refusal; one on the machine gets as far
    /// as the machine being away.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn no_machine_is_a_vm_threads_to_set_an_integration_up_on() {
        use pill_proto::{Envelope, Output};
        use std::sync::Arc;
        let dir = std::env::temp_dir().join(format!("pill-hub-integrations-vm-node-{}-{}", std::process::id(), crate::now_ms()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
        let config = crate::Config::at(&dir);
        let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock.clone()).await.unwrap();
        let actor = Actor::Member { member: owner };
        let created = |applied: pill_proto::Applied| match applied.output {
            Output::Created { row } => row.id,
            other => panic!("{other:?}"),
        };
        let pair = Command::NodePair(pill_proto::command::NodePair { id: None, name: "Studio".into(), public_key: format!("sha256:{}", "1a".repeat(32)) });
        let node: NodeId = created(hub.record.apply(Envelope::new("pair", actor.clone(), pair)).await.unwrap()).parse().unwrap();
        let report = pill_proto::vm::VmReport { available: true, reason: None, driver: pill_proto::vm::VmDriverKind::VirtualizationFramework, settings: Default::default(), active: Vec::new() };
        hub.record.apply(Envelope::new("vm", Actor::Hub, Command::HubNodeVmReported(pill_proto::command::NodeVmReported { node: node.clone(), report }))).await.unwrap();
        let mut threads = Vec::new();
        for kind in ["vm", "node"] {
            let create: Command = serde_json::from_value(json!({ "name": "thread.create", "args": { "title": kind, "target": format!("{kind}:{node}") } })).unwrap();
            let id: ThreadId = created(hub.record.apply(Envelope::new(format!("thread-{kind}"), actor.clone(), create)).await.unwrap()).parse().unwrap();
            threads.push(id);
        }
        let said = |thread: ThreadId| {
            let (way, node) = (hub.way.clone(), node.clone());
            async move { super::node_for_thread(&way, &thread, &node).await.unwrap_err().to_string() }
        };
        let refused = "is no machine this thread may set an integration up on";
        assert!(said(threads[0].clone()).await.contains(refused));
        assert!(said("thr_01JD0000000000000000000099".parse().unwrap()).await.contains(refused), "a thread the record does not hold");
        assert!(said(threads[1].clone()).await.contains("is away"), "on the machine: let through to it");
        // Seen or not, whether it is connected: this one never was.
        for (thread, sees) in [(threads[0].clone(), false), ("thr_01JD0000000000000000000099".parse().unwrap(), false), (threads[1].clone(), true)] {
            assert_eq!(super::node_visible_to_thread(&hub.way, &thread, &node).await, Ok(sees), "{thread}");
        }
    }

    /// What a host's check of `profile`, begun where it stands now, found:
    /// kept as the hub keeps it ([`super::checked`]).
    async fn keep_check(way: &WayIn, entry: &Entry, profile: &IntegrationProfileRow, probed: &IntegrationResult) {
        let row = profile.clone();
        let at = way.record.read(move |store| health::checked_at(store, &row)).await.unwrap();
        let node = at.node.clone().unwrap_or_else(|| "nod_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap());
        let target = super::Target { entry: entry.clone(), row: Some(profile.clone()), node, at: Some(at) };
        super::checked(way, &target, probed).await;
    }

    /// Two checks of one profile in the same millisecond are two state
    /// changes, each kept under an id of its own (a ULID, never the clock
    /// alone): the second is never refused as a replay of the first
    /// (`already used for a different command`) nor its change dropped,
    /// and no clock is moved on between them (IC-3 Review 2 M-c).
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn two_checks_in_one_millisecond_are_both_kept() {
        use crate::Clock;
        use pill_proto::{Envelope, IntegrationConnect, IntegrationProfileAdd, IntegrationTier, Output, ProfileAuthState};
        use std::sync::Arc;
        let dir = std::env::temp_dir().join(format!("pill-hub-integrations-checked-{}-{}", std::process::id(), crate::now_ms()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
        let config = crate::Config::at(&dir);
        let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock.clone()).await.unwrap();
        let actor = Actor::Member { member: owner };
        let connect = Command::IntegrationConnect(IntegrationConnect { integration_id: "aws".into(), tier: IntegrationTier::OpenSourceCli, default_node: None, way: None, vault: None, enabled: None, capability_tiers: Vec::new() });
        hub.record.apply(Envelope::new("connect", actor.clone(), connect)).await.unwrap();
        let add = Command::IntegrationProfileAdd(IntegrationProfileAdd {
            start_unchecked: false,
            integration_id: "aws".into(),
            name: "Work".into(),
            slug: None,
            account_label: "octo".into(),
            host: None,
            node: None,
            capability_tier: CapabilityTier::Standard,
            git: None,
            provider: None,
            fields: Default::default(),
        });
        let id = match hub.record.apply(Envelope::new("add", actor, add)).await.unwrap().output {
            Output::Created { row } => row.id,
            other => panic!("{other:?}"),
        };
        async fn row(hub: &crate::Hub, id: String) -> IntegrationProfileRow {
            hub.record.read(move |store| store.find::<IntegrationProfileRow>(&id)).await.unwrap().expect("the profile")
        }
        let entry = catalog().get("aws").expect("shipped").clone();
        let before = clock.now();
        let profile = row(&hub, id.clone()).await;
        let failed = IntegrationResult::Probed { found: true, ok: false, reason: Some("its test failed: ExpiredToken".into()) };
        keep_check(&hub.way, &entry, &profile, &failed).await;
        assert_eq!(row(&hub, id.clone()).await.auth_state, ProfileAuthState::Expired);
        let passed = IntegrationResult::Probed { found: true, ok: true, reason: None };
        keep_check(&hub.way, &entry, &profile, &passed).await;
        assert_eq!(clock.now(), before, "the same millisecond throughout");
        let after = row(&hub, id).await;
        assert_eq!((after.auth_state, after.last_tested_at), (ProfileAuthState::Ok, Some(before)), "the second check is kept too: {after:?}");
    }

    /// Wave 2C: a move through the hub's way in makes a profile that signs
    /// in not checked yet, whatever the caller sent (`reset_unchecked`):
    /// its connection's machine moved under it, or its own machine named.
    /// A way in that signs in to nothing (ComfyUI) keeps its state. A
    /// hosted server with nothing to sign in to (CoinGecko) starts not
    /// checked yet, never "Connected" before its handshake answers, and its
    /// machine named moves nothing of it: the hub calls it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_move_makes_a_signed_in_profile_not_checked_yet_and_a_keyless_hosted_one_starts_so() {
        use pill_proto::{Envelope, IntegrationConnect, IntegrationProfileAdd, IntegrationTier, Output, ProfileAuthState};
        use std::sync::Arc;
        let dir = std::env::temp_dir().join(format!("pill-hub-integrations-moved-{}-{}", std::process::id(), crate::now_ms()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
        let config = crate::Config::at(&dir);
        let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock.clone()).await.unwrap();
        let actor = Actor::Member { member: owner };
        let created = |applied: pill_proto::Applied| match applied.output {
            Output::Created { row } => row.id,
            other => panic!("{other:?}"),
        };
        let mut machines = Vec::new();
        for (name, key) in [("Mac", "1a"), ("Studio", "2b")] {
            let pair = Command::NodePair(pill_proto::command::NodePair { id: None, name: name.into(), public_key: format!("sha256:{}", key.repeat(32)) });
            let id: NodeId = created(hub.record.apply(Envelope::new(format!("pair-{name}"), actor.clone(), pair)).await.unwrap()).parse().unwrap();
            machines.push(id);
        }
        let (mac, studio) = (machines[0].clone(), machines[1].clone());
        let mut connections = BTreeMap::new();
        for (integration, on) in [("wacli", Some(&mac)), ("comfyui", Some(&mac)), ("coingecko", None)] {
            let connect = Command::IntegrationConnect(IntegrationConnect { integration_id: integration.into(), tier: IntegrationTier::OpenSourceCli, default_node: on.cloned(), way: None, vault: None, enabled: None, capability_tiers: Vec::new() });
            connections.insert(integration, created(hub.record.apply(Envelope::new(format!("connect-{integration}"), actor.clone(), connect)).await.unwrap()));
        }
        let add = |integration: &str| {
            Command::IntegrationProfileAdd(IntegrationProfileAdd {
                integration_id: integration.into(),
                name: "Work".into(),
                slug: None,
                account_label: String::new(),
                host: None,
                node: None,
                capability_tier: CapabilityTier::ReadOnly,
                git: None,
                provider: None,
                fields: Default::default(),
                start_unchecked: false,
            })
        };
        async fn row(hub: &crate::Hub, id: &str) -> IntegrationProfileRow {
            let id = id.to_owned();
            hub.record.read(move |store| store.find::<IntegrationProfileRow>(&id)).await.unwrap().expect("the profile")
        }
        // Checked as a passing test leaves it: signed in.
        async fn passed(hub: &crate::Hub, integration: &str, id: &str) {
            let entry = catalog().get(integration).expect("shipped").clone();
            let profile = row(hub, id).await;
            keep_check(&hub.way, &entry, &profile, &IntegrationResult::Probed { found: true, ok: true, reason: None }).await;
            assert_eq!(row(hub, id).await.auth_state, ProfileAuthState::Ok, "{integration}");
        }
        let mut profiles = BTreeMap::new();
        for integration in ["wacli", "comfyui", "coingecko"] {
            let id = created(hub.way.apply(Envelope::new(format!("add-{integration}"), actor.clone(), add(integration))).await.unwrap_or_else(|why| panic!("{integration}: {why:?}")));
            profiles.insert(integration, id);
        }
        async fn state_of(hub: &crate::Hub, profiles: &BTreeMap<&str, String>, integration: &str) -> ProfileAuthState {
            row(hub, &profiles[integration]).await.auth_state
        }
        async fn send(hub: &crate::Hub, actor: &Actor, n: &str, command: Command) -> Result<pill_proto::Applied, Rejected> {
            hub.way.apply(Envelope::new(format!("move-{n}"), actor.clone(), command)).await
        }
        // A hosted server with nothing to sign in to: not checked yet, until
        // its handshake answers.
        assert!(super::starts_unchecked(catalog(), "coingecko", None));
        assert_eq!(state_of(&hub, &profiles, "coingecko").await, ProfileAuthState::Unchecked);
        assert_eq!(state_of(&hub, &profiles, "comfyui").await, ProfileAuthState::Ok, "a tool with nothing to sign in to starts ok, as before");
        for integration in ["wacli", "coingecko"] {
            passed(&hub, integration, &profiles[integration]).await;
        }

        // The connection's machine moved: its profile that signs in, and
        // follows it, is not checked yet; ComfyUI's is as it was.
        for integration in ["wacli", "comfyui"] {
            let update: pill_proto::IntegrationUpdate = serde_json::from_value(json!({ "connection": connections[integration], "default_node": studio })).unwrap();
            send(&hub, &actor, format!("connection-{integration}").as_str(), Command::IntegrationUpdate(update)).await.unwrap_or_else(|why| panic!("{integration}: {why:?}"));
        }
        assert_eq!(state_of(&hub, &profiles, "wacli").await, ProfileAuthState::Unchecked, "its sign-in is on the Mac");
        assert_eq!(state_of(&hub, &profiles, "comfyui").await, ProfileAuthState::Ok);

        // Its own machine named: the Mac, where it no longer ran.
        passed(&hub, "wacli", &profiles["wacli"]).await;
        for integration in ["wacli", "comfyui", "coingecko"] {
            let update: pill_proto::IntegrationProfileUpdate = serde_json::from_value(json!({ "profile": profiles[integration], "node": mac })).unwrap();
            assert!(!update.reset_unchecked, "the caller's word is none");
            send(&hub, &actor, format!("profile-{integration}").as_str(), Command::IntegrationProfileUpdate(update)).await.unwrap_or_else(|why| panic!("{integration}: {why:?}"));
        }
        assert_eq!(state_of(&hub, &profiles, "wacli").await, ProfileAuthState::Unchecked, "moved to the Mac");
        assert_eq!(state_of(&hub, &profiles, "comfyui").await, ProfileAuthState::Ok);
        assert_eq!(state_of(&hub, &profiles, "coingecko").await, ProfileAuthState::Ok, "a hosted server's machine moves nothing of it");
        // Named again as it is: nothing moves.
        passed(&hub, "wacli", &profiles["wacli"]).await;
        let update: pill_proto::IntegrationProfileUpdate = serde_json::from_value(json!({ "profile": profiles["wacli"], "node": mac })).unwrap();
        let again = send(&hub, &actor, "profile-wacli-again", Command::IntegrationProfileUpdate(update)).await.unwrap();
        assert!(matches!(again.output, Output::Skipped { .. }), "{:?}", again.output);
        assert_eq!(state_of(&hub, &profiles, "wacli").await, ProfileAuthState::Ok);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What signs in with a pasted code alone (Google Cloud, Firebase) is
    /// told to an agent only where its owner can connect it, or has.
    #[test]
    fn an_integration_its_owner_cannot_connect_here_is_not_told_to_an_agent() {
        assert!(pill_proto::features::PRODUCT_FEATURES.iter().any(|f| f.id == CODE_SIGN_IN));
        let none = BTreeSet::new();
        let left_out: Vec<&str> = catalog().iter().filter(|e| !told_of(e, false, &none)).map(|e| e.id.as_str()).collect();
        assert_eq!(left_out, ["firebase", "gcp"], "no other integration is");
        assert!(catalog().iter().all(|e| told_of(e, true, &none)), "a hub that offers it tells of all");
        let connected = BTreeSet::from(["gcp".to_owned()]);
        let gcp = catalog().get("gcp").expect("gcp");
        assert!(told_of(gcp, false, &connected) && !told_of(catalog().get("firebase").expect("firebase"), false, &connected));

        let task = "list the projects in my Google Cloud account";
        let ids = |offered: bool, connected: &BTreeSet<String>| rank_among(catalog(), task, |e| told_of(e, offered, connected)).into_iter().map(|(_, e)| e.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(true, &none), rank(catalog(), task).into_iter().map(|(_, e)| e.id.clone()).collect::<Vec<_>>());
        assert!(ids(true, &none).contains(&"gcp".to_owned()) && ids(false, &connected).contains(&"gcp".to_owned()));
        assert!(!ids(false, &none).contains(&"gcp".to_owned()));
    }

    /// Two access requests from one thread in the same millisecond get two
    /// command ids of their own (a ULID, never the clock alone), each still
    /// `integration-request:{thread}:{integration}:…`, with no clock moved
    /// on between them (IC-3 follow-up Minor #2).
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn two_requests_in_one_millisecond_get_ids_of_their_own() {
        use crate::Clock;
        use std::sync::Arc;
        let dir = std::env::temp_dir().join(format!("pill-hub-integrations-request-id-{}-{}", std::process::id(), crate::now_ms()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
        let config = crate::Config::at(&dir);
        crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock.clone()).await.unwrap();
        let thread: ThreadId = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap();
        let before = clock.now();
        let first = super::request_command_id(&hub.way, &thread, "aws");
        let second = super::request_command_id(&hub.way, &thread, "aws");
        assert_eq!(clock.now(), before, "the same millisecond throughout");
        assert!(first < second, "two asks are two commands, in the order made: {first} then {second}");
        let prefix = format!("integration-request:{thread}:aws:");
        for id in [&first, &second] {
            assert!(id.starts_with(&prefix), "{id}");
            let made = pill_proto::ItemId::parse(&format!("itm_{}", &id[prefix.len()..])).unwrap_or_else(|err| panic!("a ULID after the prefix: {id}: {err}"));
            assert_eq!(made.made_at(), before, "a ULID of the frozen millisecond, never the clock alone: {id}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A way in by a pasted code beside one by a key
    /// (`itm_01MAFTE56ABRZE8T5AX5J95TVV`): a profile from before the two
    /// still signs in with its key, and none moves from one to the other,
    /// where the old way's sign-in would go on. No built-in has both.
    #[test]
    fn a_pasted_codes_profile_and_a_keys_never_trade_ways() {
        let mut raw = bundled().get("gcp").expect("gcp").raw.read();
        let mut account = raw["auth"].clone();
        account.as_object_mut().unwrap().extend([("id".to_owned(), json!("browser")), ("name".to_owned(), json!("Account"))]);
        raw["auth"] = json!({
            "legacy_provider": "key",
            "providers": [account, { "id": "key", "name": "Key", "flow": "api_key_guided", "secrets": [{ "name": "key", "env": "EXAMPLE_KEY_FILE", "label": "Key file", "kind": "file", "create_url": "https://example.com/keys" }], "test_args": ["projects", "list"] }],
        });
        let entry = &checked(raw);
        let id = entry.id.as_str();
        let (account, legacy, key_row) = (with_values(1, id, Some("browser"), &[]), with_values(2, id, None, &[]), with_values(3, id, Some("key"), &[]));
        assert!(signing_way(entry, Some(&account), None).unwrap().pastes_code());
        assert!(signing_way(entry, None, Some("browser")).unwrap().pastes_code());
        assert!(!signing_way(entry, Some(&legacy), None).unwrap().pastes_code(), "read as its key");
        assert_eq!(entry.provider_of(Some(&legacy)), Some("key"));
        // A key is what the older profile's runs require; an account's
        // require none, and are never given one it did not keep.
        assert_eq!(plan_owner_step_for(entry, Some(&legacy), OwnerStep::Probe).unwrap().file_secret_envs, v(&["EXAMPLE_KEY_FILE"]));
        assert!(!plan_owner_step_for(entry, Some(&account), OwnerStep::Probe).unwrap().required_secret_envs.contains(&"EXAMPLE_KEY_FILE".to_owned()));
        for (row, to) in [(&account, Some("key")), (&account, None), (&key_row, Some("browser")), (&legacy, Some("browser"))] {
            assert!(provider_switch_ok(entry, row, to).unwrap_err().contains("add another profile"), "{to:?}");
        }
        assert_eq!(provider_switch_ok(entry, &account, Some("browser")), Ok(()));
        assert_eq!(provider_switch_ok(entry, &legacy, Some("key")), Ok(()), "the same way, named");
    }

    /// Google Cloud and Firebase (`itm_01MAFTE56ABRZE8T5AX5J95TVV`): a
    /// Google account, their one way in, its steps planned as the manifest
    /// says them and the code left as its placeholder for the hosting
    /// machine. A profile that signed in with a key before is read as an
    /// account's: its runs ask for no key and are given none.
    #[test]
    fn a_google_account_signs_in_by_a_pasted_code() {
        let catalog = bundled();
        let (gcp, firebase) = (catalog.get("gcp").expect("gcp"), catalog.get("firebase").expect("firebase"));
        for (entry, key) in [(gcp, "CLOUDSDK_AUTH_CREDENTIAL_FILE_OVERRIDE"), (firebase, "GOOGLE_APPLICATION_CREDENTIALS")] {
            let id = entry.id.as_str();
            let row = with_values(1, id, None, &[]);
            assert!(signing_way(entry, Some(&row), None).unwrap().pastes_code() && signing_way(entry, None, None).unwrap().pastes_code(), "{id}");
            assert!(signing_way(entry, None, Some("service_account")).is_none(), "{id}: no other way");
            let probe = plan_owner_step_for(entry, Some(&row), OwnerStep::Probe).unwrap();
            assert!([&probe.secret_envs, &probe.file_secret_envs, &probe.required_secret_envs].iter().all(|envs| !envs.contains(&key.to_owned())), "{id}: {probe:?}");
        }
        let login = plan_owner_step(gcp, DEFAULT_PROFILE, None, OwnerStep::Login).unwrap();
        assert_eq!(login.argv, v(&["auth", "login", "--no-launch-browser", "--force"]));
        assert!(!login.terminal, "on pipes: its code is written to one");
        assert!(plan_owner_step(gcp, DEFAULT_PROFILE, None, OwnerStep::LoginComplete).unwrap_err().contains("login_complete_args"), "gcloud has no second step");
        assert_eq!(plan_owner_step(gcp, DEFAULT_PROFILE, None, OwnerStep::Logout).unwrap().argv, v(&["auth", "revoke", "--all"]));
        assert_eq!(plan_owner_step(firebase, DEFAULT_PROFILE, None, OwnerStep::Login).unwrap().argv, v(&["login", "--no-localhost"]));
        let complete = plan_owner_step(firebase, DEFAULT_PROFILE, None, OwnerStep::LoginComplete).unwrap();
        assert_eq!(complete.argv, v(&["login", "{code}"]), "filled in on the machine alone");
        assert_eq!(owner_step_code_slot(&complete.argv), Ok((1, false)));
        // Agents never sign in, out or as another account, nor through the
        // program's own MCP server, whose core tools sign in and out.
        for words in [&["login"][..], &["login", "abc"], &["login:add"], &["login:list"], &["login:use", "a@example.com"], &["login:ci"], &["logout"], &["mcp"], &["experimental:mcp"], &["mcp", "--only", "core"], &["--json", "MCP"], &["projects:list", "--account", "a@example.com"], &["projects:list", "--token=x"]] {
            assert!(plan_run(firebase, "work", &v(words)).is_err(), "{words:?}");
        }
        assert!(plan_run(firebase, "work", &v(&["projects:list", "--json"])).is_ok());
    }

    /// Flighty's one-click sign-in (`itm_01MA50PFGAF2FQVRDQZ6010EBE`): an
    /// app's sign-in is read only for a built-in's way that names an
    /// importer, as its one secret, its variable the importer's own; an
    /// older pasted-token profile may be refreshed from the app by naming
    /// that way, since both keep the same secret.
    #[test]
    fn a_secret_import_is_a_built_ins_app_way_alone() {
        use pill_proto::integrations_exec::LocalSecretSource;
        let catalog = bundled();
        let flighty = catalog.get("flighty").expect("shipped");
        let app = with_values(1, "flighty", Some("macos_app"), &[]);
        let order = plan_secret_import(flighty, Some(&app), None).unwrap();
        assert_eq!(order, SecretImportOrder { source: LocalSecretSource::FlightyMacosApp, name: "token".into(), env: "FLIGHTY_TOKEN".into(), pattern: Some(r"^[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+$".into()) });
        assert_eq!(plan_secret_import(flighty, Some(&app), Some("macos_app")).unwrap(), order);
        // A pasted-token profile, and one kept from before its ways in
        // (`legacy_provider: token`): never read on their own way, read
        // from the app when that way is named.
        for row in [with_values(2, "flighty", Some("token"), &[]), with_values(3, "flighty", None, &[])] {
            assert!(plan_secret_import(flighty, Some(&row), None).unwrap_err().contains("paste"), "{row:?}");
            assert_eq!(plan_secret_import(flighty, Some(&row), Some("macos_app")).unwrap(), order);
        }
        assert!(plan_secret_import(flighty, Some(&app), Some("nope")).is_err());
        assert!(plan_secret_import(flighty, Some(&app), Some("token")).unwrap_err().contains("paste"));
        // Another built-in names no importer.
        assert!(plan_secret_import(catalog.get("github").unwrap(), None, None).is_err());
        // Never a manifest that is not built in, nor one of the owner's
        // own plugins, whatever it says.
        let mut custom = flighty.clone();
        custom.manifest.built_in = false;
        assert!(plan_secret_import(&custom, Some(&app), None).unwrap_err().contains("built-in"));
        let mut plugin = flighty.clone();
        plugin.package_dir = Some("/Users/x/flighty".into());
        assert!(plan_secret_import(&plugin, Some(&app), None).unwrap_err().contains("built-in"));
    }

    /// An account's name a machine says is shown clean, and never one that
    /// looks like a token.
    #[test]
    fn an_account_name_a_machine_says_is_shown_clean() {
        assert_eq!(shown_account_label("  Ada\u{0}  Lovelace\u{202E} ").as_deref(), Some("Ada Lovelace"));
        assert_eq!(shown_account_label(&"y".repeat(300)).map(|label| label.chars().count()), Some(pill_proto::integrations_exec::ACCOUNT_LABEL_MOST));
        assert_eq!(shown_account_label("Dr. J. Smith").as_deref(), Some("Dr. J. Smith"));
        for dropped in ["", " \n", "eyJhbGciOiJIUzI1NiJ9.eyJ4IjoxfQ.c2ln", "a.b.c"] {
            assert_eq!(shown_account_label(dropped), None, "{dropped:?}");
        }
    }
}
