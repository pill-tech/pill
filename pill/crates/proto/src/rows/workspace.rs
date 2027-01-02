//! The rows of the workspace, its members, devices, nodes, channels and plugins.

use super::*;

// ---------------------------------------------------------------- workspace

/// Which idle threads are compacted before their cache expires.
///
/// [`Workspace::idle_compact`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum IdleCompactMode {
    /// None (the default).
    #[default]
    Off,
    /// Only idle threads waiting on background work: a job, a helper, a
    /// blocking wait, a peer's question or a wake.
    Waiting,
    /// Every idle thread not settled, those waiting on background work
    /// included.
    Idle,
}

impl IdleCompactMode {
    pub fn as_str(self) -> &'static str {
        match self {
            IdleCompactMode::Off => "off",
            IdleCompactMode::Waiting => "waiting",
            IdleCompactMode::Idle => "idle",
        }
    }
}

/// Pre-expiry idle compaction, for every harness alike
/// ([`Workspace::idle_compact`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct IdleCompact {
    #[serde(default)]
    pub mode: IdleCompactMode,
    /// How long before the cache would expire it is compacted, in
    /// milliseconds. None: [`IdleCompact::DEFAULT_LEAD_MS`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lead_ms: Option<Millis>,
    /// The fewest context tokens in use worth compacting. None:
    /// [`IdleCompact::DEFAULT_MIN_TOKENS`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_tokens: Option<u64>,
}

impl IdleCompact {
    /// Thirty seconds before expiry: 4m30s into a five-minute cache.
    pub const DEFAULT_LEAD_MS: Millis = 30_000;
    pub const LEAST_LEAD_MS: Millis = 10_000;
    pub const MOST_LEAD_MS: Millis = 180_000;
    pub const DEFAULT_MIN_TOKENS: u64 = 30_000;
    /// The fewest `min_tokens` may name ([`AUTO_COMPACT_COLD_OVER_MIN`]).
    pub const LEAST_MIN_TOKENS: u64 = AUTO_COMPACT_COLD_OVER_MIN;

    pub fn is_off(&self) -> bool {
        self.mode == IdleCompactMode::Off && self.lead_ms.is_none() && self.min_tokens.is_none()
    }

    pub fn min_tokens(&self) -> u64 {
        self.min_tokens.unwrap_or(Self::DEFAULT_MIN_TOKENS)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Workspace {
    pub name: String,
    /// What the assistant is called, everywhere and in every channel. The
    /// owner chooses it in System; empty or unset, `Pill-E`
    /// (`settings::DEFAULT_ASSISTANT_NAME`). Read it through
    /// [`Workspace::effective_assistant_name`].
    #[serde(default)]
    pub assistant_name: String,
    /// The assistant's picture, everywhere and on every channel whose
    /// plugin sets one: where the hub keeps it (`sha256:<64 hex>`, a
    /// picture of its `Pictures`). None, the default: no picture, and the
    /// app shows its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assistant_picture: Option<String>,
    /// The time zone, by its name in the time zone database, such as
    /// `Europe/Paris`. The days and clock times in a rule's limits and a
    /// routine's `when` are read in it.
    #[serde(default = "utc")]
    pub timezone: String,
    /// How many words of rules one thread is given at most, the same for
    /// every project and role. Empty means no budget.
    #[serde(default)]
    pub rules_budget: Option<u32>,
    /// How much a thread's harness asks before it acts, for every role
    /// that does not say. Set in System; left out, nothing (every harness
    /// accepts everything).
    #[serde(default)]
    pub asks_first: AsksFirst,
    /// Every role's own `asks_first` written before it was optional has
    /// been cleared (`hub.legacy_asks_first`). Roles then always wrote one,
    /// `escalated` unless set, and no screen could set it, so that value was
    /// never a member's choice. False on records from before; a new
    /// workspace starts true, so a role a member sets to `escalated` keeps
    /// it for good.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub roles_asks_first_settled: bool,
    /// Every discussion an agent or the hub opened from before a thread's
    /// `joined_at` was kept, whose last turn a member's message took, has
    /// been given it (`hub.legacy_joined_at`). False on records from
    /// before; a new workspace starts true, so a row a member's turn takes
    /// later without a `joined_at` (a member's agent-to-agent send) is never
    /// read as legacy and marked.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub threads_joined_at_settled: bool,
    /// Every connected integration the owner had not turned on for other
    /// machines and sandboxes has been turned on, as integrations are now
    /// by default (`hub.integration_migrate_proxy_default`, `#26009`).
    /// False on records from before; a new workspace starts true, so a
    /// connection its owner turns off later stays off.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub integrations_proxy_default_migrated: bool,
    /// The model a project made with none for its Hive or its workhorse is
    /// given. Empty: the hub picks one (a harness's `models.default`, else
    /// the earliest model that is up).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_model: Option<DefaultModel>,
    /// The model the Assistant runs on: its own thread and every
    /// contact's conversation. Empty: the default model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assistant_model: Option<DefaultModel>,
    /// The model the hub asks what only needs deciding, not writing, and
    /// the decisions provider it is reached through. None: a small chat
    /// model answers instead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decision_model: Option<DecisionModel>,
    /// How close together drafts to one person are merged into one `To
    /// send` ask. Zero: never merged.
    #[serde(default = "drafts_window")]
    pub drafts_window: Millis,
    /// Auto-settle quiet discussions and threads after this much inactivity
    /// (ms), only when nothing of theirs is open or waiting
    /// (`workspace.set_auto_settle`). None: auto-settle is off (the default).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_settle_after_ms: Option<Millis>,
    /// How long a channel or assistant thread's harness session lives
    /// before it rotates in place, and how often a busy one past that is
    /// nudged (`workspace.set_session_rotation`): 4 hours and hourly by
    /// default, a channel's own over the workspace's.
    #[serde(default, skip_serializing_if = "crate::rotation::SessionRotationSettings::is_default")]
    pub session_rotation: crate::rotation::SessionRotationSettings,
    /// Whether idle threads not settled are compacted shortly before their
    /// prompt cache would expire (`workspace.set_idle_compact`), so coming
    /// back later continues on a compacted session rather than re-reading
    /// the whole context cold. One setting for every harness. Off by
    /// default.
    #[serde(default, skip_serializing_if = "IdleCompact::is_off")]
    pub idle_compact: IdleCompact,
    /// Old records only: the member's own chat channel as part 13 kept it.
    /// The hub's tick moves it into a channel row flagged `assistant`
    /// (BRIEF-P1), and clears it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub personal_channel: Option<PersonalChannel>,
    /// The member's assistant thread: one thread of his, outside any
    /// project, whose turns have every tool a Home thread has. What he
    /// sends on any channel flagged `assistant` lands in it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assistant_thread: Option<ThreadId>,
    /// Who may use each vaulted card without being asked each time
    /// (`secret.set_policy`, the owner's alone): one per secret, by name.
    /// Never a value; a secret with none asks each time.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub vault_policies: Vec<crate::vault::VaultPolicy>,
    /// The password managers the vault syncs from (VS-1), sorted by id:
    /// metadata and sync status alone, never a credential or a value
    /// (those are sealed in the hub's `keys.db`). The owner's alone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub vault_sources: Vec<crate::vault::VaultSource>,
    /// Whether a Vault password locks the vault, and whether a one-use link
    /// may unlock it from a channel (`vault.password_*`): the hub's to set,
    /// never the password or anything made from it.
    #[serde(default, skip_serializing_if = "crate::vault::VaultLockSettings::is_default")]
    pub vault_lock: crate::vault::VaultLockSettings,
    /// How each harness is signed in: its own account or one API provider.
    #[serde(default)]
    pub routing: Routing,
    /// The workspace's pill-router: where it is, whether it is on, whether
    /// the hub holds its key (never the key) and what it routes. None:
    /// not connected (and every record from before it was).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pill_router: Option<crate::api::PillRouter>,
    /// A move of the hub to another server the member started, while it
    /// is under way. None: the hub stays where it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hub_move: Option<HubMove>,
    /// The node the hub runs on its own machine, once it has paired it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_node: Option<NodeId>,
    /// Whether threads a record from before kept at the hub have been moved
    /// to the node on the hub's machine (the hub runs no thread).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub threads_off_hub: bool,
    /// Whether every paired machine a record from before had has been
    /// given a place of its own, linked by its id.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub nodes_placed: bool,
    /// Whether every thing a record from before had has been split by
    /// compartment wall, each link on the row of its item's wall.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub things_walled: bool,
    /// Whether every overlap a record from before had has been weighed as
    /// a rewall weighs it: none kept across a sealed wall, and none on an
    /// item whose own place does not see the item it names.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub overlaps_walled: bool,
    /// The machine the hub runs on, as it found it at start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hub_host: Option<crate::places::HubHost>,
    /// Whether the hub coordinates work. Paused, no node takes a new turn.
    #[serde(default)]
    pub hub_state: crate::places::HubState,
    /// How screens reach the hub.
    #[serde(default)]
    pub connection: crate::places::HubConnection,
    /// Join and pairing tokens, by their digests. A spent one is dropped a
    /// day after.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub enrollments: Vec<crate::places::Enrollment>,
    /// The sandbox providers: on-demand pools.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sandbox_providers: Vec<crate::places::SandboxProvider>,
    /// How many sandbox jobs run at once, in all and on each provider, where
    /// they overflow, and each provider's minute budgets.
    #[serde(default, skip_serializing_if = "crate::places::SandboxJobLimits::is_empty")]
    pub sandbox_jobs: crate::places::SandboxJobLimits,
    /// The sandbox providers the hub lately saw paused by their operator
    /// (`hub.sandbox_paused`), in the providers' order: a screen shows them
    /// unavailable before `places.targets` answers, as it will. The hub's
    /// own sighting decides what runs, never this. Empty: none, or a record
    /// from before it was kept.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sandbox_paused: Vec<SandboxProviderId>,
    /// Screens that showed a pairing link and wait for a member's
    /// approval, and those answered in the last minutes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pairing_requests: Vec<crate::places::PairingRequest>,
    /// The hub moved away: the address it went to. This copy takes no more
    /// commands.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moved_to: Option<String>,
    /// Where new runs start, as the member set it: a sandbox provider, a
    /// node's Isolated VM or a node. None: wherever the places and the
    /// queue send them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_target: Option<crate::targets::ExecTarget>,
    /// The assistant's settings: unknown senders and the owner's texts.
    #[serde(default)]
    pub assistant: crate::assistant::AssistantSettings,
    /// How a reply or an ask is read aloud when Play is pressed.
    #[serde(default)]
    pub read_aloud: ReadAloud,
    /// The fleet-wide release channel the hub follows (`stable`).
    #[serde(default = "stable", skip_serializing_if = "is_stable")]
    pub release_channel: String,
    /// The version the hub runs, as it last said.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub hub_version: String,
    /// A newer release the hub found and verified.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update_available: Option<crate::fleet::UpdateAvailable>,
    /// The rollout of a release to the fleet, under way or the last one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fleet: Option<crate::fleet::FleetRollout>,
    /// Where the update of the desktop app that runs the hub stands. Told
    /// from what the hub holds live, never from what is kept here, which only
    /// moves the row on: an app that is gone says nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub desktop_update: Option<crate::fleet::DesktopUpdateState>,
    /// Whether the hub rolls out a verified release on the track by itself.
    #[serde(default, skip_serializing_if = "crate::fleet::AutoUpdate::is_off")]
    pub auto_update: crate::fleet::AutoUpdate,
    /// When in the day auto-update may start a rollout. A start of the
    /// member's own is never held to it.
    #[serde(default, skip_serializing_if = "crate::fleet::AutoUpdateSchedule::is_default")]
    pub auto_update_schedule: crate::fleet::AutoUpdateSchedule,
    /// The hub downloads and checks the release offered ahead of time,
    /// installing nothing.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub auto_update_download: bool,
    /// What the threads' file tools reach on the workspace's machines,
    /// where neither the machine nor the project says
    /// (`workspace.set_folder_access`, [`effective_folder_access`]). Every
    /// folder unless the member chose otherwise.
    #[serde(default, skip_serializing_if = "FolderAccessMode::is_default")]
    pub folder_access: FolderAccessMode,
    pub rev: Revision,
    pub created_rev: Revision,
}

impl Workspace {
    /// The assistant's one name: the workspace's, else `Pill-E`.
    pub fn effective_assistant_name(&self) -> String {
        crate::settings::assistant_name_or_default(&self.assistant_name)
    }
}

/// How replies and asks are read aloud, only ever on Play.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ReadAloud {
    /// A voice by its name, as a device's speech lists it. None, or one a
    /// device does not have: that device's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<String>,
    /// From 0.5 to 2.
    #[serde(default = "normal_rate")]
    pub rate: f32,
    /// After reading, listen for a spoken answer.
    #[serde(default = "listens")]
    pub listen_after: bool,
}

fn normal_rate() -> f32 {
    1.0
}

fn listens() -> bool {
    true
}

impl Default for ReadAloud {
    fn default() -> Self {
        ReadAloud { voice: None, rate: 1.0, listen_after: true }
    }
}

pub(super) fn yes() -> bool {
    true
}

pub(super) fn is_yes(on: &bool) -> bool {
    *on
}

fn stable() -> String {
    crate::fleet::DEFAULT_CHANNEL.to_owned()
}

fn is_stable(channel: &String) -> bool {
    channel == crate::fleet::DEFAULT_CHANNEL
}

/// How each harness is signed in: its one account, or one of the hub's API
/// providers ([`crate::api::HarnessAuth`]). There is no pool of accounts
/// and nothing routes between accounts: a harness has one auth.
///
/// Older rows carry what routing across accounts once was (`quota_aware`,
/// `expiry_aware`, `limits`, `auto_resets`, `api`). All of it is let go but
/// `api`, the per-family policy a member set: read into `harnesses`
/// ([`Routing::read_legacy_api`]) so a harness kept on API providers stays on
/// one, and is never moved to its own account by the upgrade.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Routing {
    /// Each harness's auth, by harness id, where the member chose it. A
    /// harness left out goes by [`crate::api::harness_auth`]'s default.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub harnesses: BTreeMap<String, crate::api::HarnessAuth>,
    /// Each harness's own choice of models, by harness id, then by the
    /// source it runs them on ([`crate::api::source_key_for_auth`]:
    /// `account`, `pill_router` or `api:<provider>`), then by model: on or
    /// off for that harness alone. A source's models stay shared (its
    /// credentials, health and catalog); a harness left out, or a model it
    /// has no word on, goes by the source's own switch
    /// ([`crate::api::harness_model_enabled`]). Empty in records from
    /// before, which read as they always did.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub harness_models: HarnessModels,
    /// Each multi-source harness's sources ([`crate::api::MULTI_SOURCE_HARNESSES`]:
    /// OpenCode, Pi), by harness id, where the member chose several at once
    /// (`harness.set_sources`): its own account, pill-router and any of the
    /// API providers, all active side by side. A harness left out goes by
    /// `harnesses` alone, as it always did ([`crate::api::effective_sources`]).
    /// Empty in records from before.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub harness_sources: BTreeMap<String, crate::api::MultiHarnessSources>,
}

/// [`Routing::harness_models`]: `[harness][source][model] -> on`.
pub type HarnessModels = BTreeMap<String, BTreeMap<String, BTreeMap<String, bool>>>;

impl<'de> Deserialize<'de> for Routing {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Raw {
            #[serde(default)]
            harnesses: BTreeMap<String, crate::api::HarnessAuth>,
            #[serde(default)]
            harness_models: HarnessModels,
            #[serde(default)]
            harness_sources: BTreeMap<String, crate::api::MultiHarnessSources>,
            /// Before Wave E: each routing family's policy and providers.
            #[serde(default)]
            api: BTreeMap<String, Value>,
        }
        let raw = Raw::deserialize(deserializer)?;
        let mut routing = Routing { harnesses: raw.harnesses, harness_models: raw.harness_models, harness_sources: raw.harness_sources };
        routing.read_legacy_api(&raw.api);
        Ok(routing)
    }
}

impl Routing {
    pub fn is_default(&self) -> bool {
        *self == Routing::default()
    }

    /// Reads the per-family routing of older records (`api`: `{ "claude":
    /// { "policy": "api_only", "providers": [...] } }`) into `harnesses`, for
    /// each account harness of the family (`claude`: Claude Code, `codex`:
    /// Codex, `gemini`: Antigravity) that has no auth chosen yet:
    ///
    /// - `api_only`: the harness stays on API providers, on the first one
    ///   listed. A family's providers all spoke its format, so the first
    ///   fits the harness. With none listed (every provider of the family),
    ///   it stays in API mode with none chosen: the member picks one, and
    ///   nothing runs on the account meanwhile.
    /// - `oauth_only`: the harness's own account.
    /// - `oauth_with_api_fallback` (the old default): nothing is set, as
    ///   the harness's own account is the default already.
    pub fn read_legacy_api(&mut self, api: &BTreeMap<String, Value>) {
        use crate::api::{harness_id, AuthMode, HarnessAuth};
        for (family, route) in api {
            let harness = match family.as_str() {
                "claude" => "claude-code",
                "codex" => "codex",
                "gemini" => "antigravity",
                _ => continue,
            };
            if self.harnesses.keys().any(|h| harness_id(h) == harness) {
                continue;
            }
            let auth = match route.get("policy").and_then(Value::as_str) {
                Some("api_only") => {
                    let first = route.get("providers").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::trim).find(|p| !p.is_empty());
                    HarnessAuth { mode: AuthMode::Api, provider: first.map(str::to_owned) }
                }
                Some("oauth_only") => HarnessAuth { mode: AuthMode::Account, provider: None },
                _ => continue,
            };
            self.harnesses.insert(harness.to_owned(), auth);
        }
    }
}

/// The hub moving to another server. The machine it leaves stays a node
/// when `keep_node` is on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HubMove {
    /// The server it moves to: its https address. Empty until a new
    /// machine says where it is.
    #[serde(default)]
    pub to: String,
    /// Kept for older readers: `old_node` is `keep`.
    #[serde(default = "yes")]
    pub keep_node: bool,
    pub since: Millis,
    /// Where the hub goes. None in records from before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dest: Option<crate::places::MoveDest>,
    /// What becomes of the node on the machine the hub leaves.
    #[serde(default)]
    pub old_node: crate::places::OldNode,
    /// The token a new machine takes the hub over with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<EnrollmentId>,
}

/// Drafts to one person within two minutes of each other are merged.
pub const DRAFTS_WINDOW: Millis = 2 * 60_000;

fn drafts_window() -> Millis {
    DRAFTS_WINDOW
}

/// Who carried the personal channel's messages, in old records. Each is
/// now a channel plugin, by its id ([`ChatProvider::plugin`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ChatProvider {
    Sendblue,
    /// Now the built-in `dev.pill.linq` plugin.
    Linq,
    /// Now the built-in `dev.pill.photon` plugin.
    Photon,
}

impl ChatProvider {
    pub fn as_str(self) -> &'static str {
        match self {
            ChatProvider::Sendblue => "sendblue",
            ChatProvider::Linq => "linq",
            ChatProvider::Photon => "photon",
        }
    }

    /// Its name in a sentence.
    pub fn title(self) -> &'static str {
        match self {
            ChatProvider::Sendblue => "Sendblue",
            ChatProvider::Linq => "Linq",
            ChatProvider::Photon => "Photon",
        }
    }

    /// The channel plugin that carries it now.
    pub fn plugin(self) -> &'static str {
        match self {
            ChatProvider::Sendblue => SENDBLUE_PLUGIN,
            ChatProvider::Linq => "dev.pill.linq",
            ChatProvider::Photon => "dev.pill.photon",
        }
    }
}

/// The built-in iMessage plugin through Sendblue, the first of the three
/// (with `dev.pill.linq` and `dev.pill.photon`).
pub const SENDBLUE_PLUGIN: &str = "dev.pill.sendblue";

/// How the personal channel was doing, in old records.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ChannelState {
    /// Set, and not checked yet.
    #[default]
    Unchecked,
    Ok,
    /// The provider is one the hub has no adapter for yet.
    NotAvailable,
    Failing,
    /// Cleared: no messages come or go, and his thread stays.
    Off,
}

/// The member's own chat channel, as part 13 kept it (old records only).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PersonalChannel {
    pub provider: ChatProvider,
    /// The name of the secret kept for the provider's key, never the key.
    pub key_ref: String,
    /// The member's own address on it: the number he texts from.
    #[serde(default)]
    pub address: String,
    pub member: MemberId,
    /// His one thread on it, kept when the channel is changed or cleared.
    pub thread: ThreadId,
    #[serde(default)]
    pub state: ChannelState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// The workspace's default model, set with `workspace.set_default_model`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DefaultModel {
    pub model: String,
    /// The harness that runs it; empty, the one that does.
    /// `workspace.set_default_model` refuses an empty one where two or more
    /// added harnesses run the model (but for the model already stored with
    /// none, sent again to change its effort). One stored empty while a
    /// single harness ran it, which a second came to run, runs in the
    /// oldest row the record has of them (shipped harnesses in the order
    /// they ship, by name).
    #[serde(default)]
    pub harness: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
    /// The speed (service tier) it runs at, one it offers. None: `standard`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed: Option<String>,
}

/// A decision model, by its name at a decisions provider.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DecisionModel {
    pub model: String,
    pub provider: String,
}

/// The time zone a new workspace has.
pub const UTC: &str = "UTC";

fn utc() -> String {
    UTC.to_owned()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MemberRole {
    Owner,
    Member,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Member {
    pub id: MemberId,
    pub name: String,
    pub role: MemberRole,
    #[serde(default)]
    pub revoked: bool,
    /// The latest release version whose What's New modal this member has
    /// dismissed. Syncs across all of the member's devices.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub whats_new_seen: Option<String>,
    /// The member's own UI preferences (Search's and the sidebar's order
    /// and folding, starred models, the sidebar's hidden Settled sections,
    /// which of its Working, Waiting and Snoozed sections it shows, and
    /// whether threads are read as their answers only), set by `member.set_ui_prefs`. Syncs across all of the member's
    /// devices; none, every default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ui_prefs: Option<crate::ui_prefs::MemberUiPrefs>,
    /// The member's own notification choices, set by
    /// `member.set_notification_prefs`. Syncs across all of the member's
    /// devices; none, every default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notification_prefs: Option<crate::notifications::MemberNotificationPrefs>,
    /// How far the member has read his In-app chat with his assistant, by
    /// the time of the newest assistant message he has seen, set by
    /// `member.mark_in_app_read` (it only moves forward). Syncs across all
    /// of the member's devices: what his unread count and badge are read
    /// against. None: never marked (the first In-app message after it sets
    /// a starting point just before itself, so older history never reads
    /// as unread).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub in_app_read_at: Option<Millis>,
    pub rev: Revision,
    pub created_rev: Revision,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Device {
    pub id: DeviceId,
    pub name: String,
    pub public_key: String,
    /// The member whose device it is: the one who paired it.
    #[serde(default)]
    pub member: Option<MemberId>,
    /// Its system, such as `iOS 26`, as it said when it paired by a link.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub os: String,
    /// What it runs in, such as `Safari` or `pill.dev app`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub client: String,
    /// When it was last connected to the hub: kept as it connects, as it
    /// leaves, and every few minutes while it is in use. None: never since
    /// the hub began to keep it.
    #[serde(default)]
    pub last_seen: Option<Millis>,
    /// Whether it is connected: it has a line to the hub open, or its last
    /// one closed less than 4 seconds ago, so a page loaded again never
    /// shows as gone. Not once it is revoked, and a hub that is stopping
    /// waits for none. The hub lays it over the row as the row is read:
    /// never kept true in the record.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub connected: bool,
    /// The machine it runs on, where that is a node of the workspace's: said
    /// as it was paired, or since (`device.set_node`), never guessed from a
    /// name. While it is linked the hub tells the device as connected when
    /// either is, and last seen when the later of the two was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<NodeId>,
    /// The device that let it in, where one did: the one its pairing was
    /// answered on, or that made the link it joined by. None: paired by no
    /// device (a first one, or on the hub's machine), or before this was
    /// kept. A device that was let in by another, however many between, is
    /// no witness against it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paired_by: Option<DeviceId>,
    #[serde(default)]
    pub revoked: bool,
    /// Its push registration, as the record shows it: never its token nor
    /// its key, which the hub keeps sealed. None: it takes no push.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub push: Option<crate::notifications::DevicePushMeta>,
    pub rev: Revision,
    pub created_rev: Revision,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HarnessVersion {
    pub name: String,
    pub version: String,
}

/// What a node reports it has. These are the node's own; the record lists
/// them and does not hold them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Carries {
    /// Skills, by name.
    #[serde(default)]
    pub skills: Vec<String>,
    /// Tool servers, by name.
    #[serde(default)]
    pub tool_servers: Vec<String>,
    /// Harnesses, with the version the node has.
    #[serde(default)]
    pub harnesses: Vec<HarnessVersion>,
    /// The isolation it offers beside its host (`vm` for a built-in
    /// MicroVM). A contact's assistant runs in an isolated VM only on a
    /// node that reports one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub isolation: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Node {
    pub id: NodeId,
    pub name: String,
    pub public_key: String,
    #[serde(default)]
    pub last_seen: Option<Millis>,
    #[serde(default)]
    pub revoked: bool,
    #[serde(default)]
    pub carries: Carries,
    /// The skills every harness on it is given: its own, not another
    /// node's. Deprecated by the hub's skills ([`crate::SkillRow`]); read
    /// whether present or not, and never moved into the hub's.
    #[serde(default)]
    pub skills: Vec<NodeSkill>,
    /// The MCP servers every harness on it is given. Deprecated by the
    /// hub's ([`crate::McpServerRow`]), as `skills` is.
    #[serde(default)]
    pub mcp_servers: Vec<McpServer>,
    /// Whether it takes work: running, paused or off.
    #[serde(default)]
    pub state: crate::places::NodeState,
    /// Its system and version, as it reported them (`macOS 27`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub os: String,
    /// Its machine's memory and CPUs, as it said when it connected. The
    /// caps of its Isolated VM are held to them. None until it says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capacity: Option<crate::vm::HostCapacity>,
    /// How its Isolated VM is set (`node.vm_configure`).
    #[serde(default)]
    pub vm: crate::vm::VmSettings,
    /// What it last said of its Isolated VM: whether its machine can run
    /// one, and the VMs it has. None until it says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub microvm: Option<crate::vm::VmReport>,
    /// How its computer use is set (`node.cua_configure`): on unless the
    /// member turned it off. A row from before computer use reads as the
    /// defaults.
    #[serde(default)]
    pub cua: crate::cua::ComputerUseSettings,
    /// What it last said of its computer use: whether its machine has the
    /// driver and it runs, its OS permissions, who holds its desktop. None
    /// until it says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub computer_use: Option<crate::cua::ComputerUseStatus>,
    /// How its retention sweep is set (`node.retention_configure`), over
    /// what its environment says: nothing set, its environment alone.
    #[serde(default, skip_serializing_if = "crate::storage::NodeRetentionSettings::is_default")]
    pub retention: crate::storage::NodeRetentionSettings,
    /// What it last said its folder holds. None until it says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storage: Option<crate::storage::NodeStorageReport>,
    /// Which of a Mac's folders are kept out of Spotlight
    /// (`node.spotlight_configure`). Never set: none.
    #[serde(default, skip_serializing_if = "crate::spotlight::NodeSpotlightSettings::is_default")]
    pub spotlight: crate::spotlight::NodeSpotlightSettings,
    /// How a Mac last said that stands. None until it says, and on any
    /// other system.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spotlight_status: Option<crate::spotlight::NodeSpotlightReport>,
    /// Threads at other places (a cloud sandbox, another machine) may work
    /// on this machine (`node.remote_commands_configure`): run commands on
    /// it (`job.start` with `node`, each still asked of the member unless
    /// a standing approval covers it), start threads there and move
    /// threads onto it. On unless the member turned it off; a row from
    /// before says nothing and reads as on. Always written, so an off is
    /// never lost.
    #[serde(default = "default_true")]
    pub remote_commands: bool,
    /// Whether the row was sent at a revision of its own since
    /// `remote_commands` is always written: its pairing, or the one time
    /// the hub sends a row from before again. Unset on such a row, whose
    /// copy on a device may still leave `remote_commands` out, which a
    /// device reads as off.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub remote_commands_sent: bool,
    /// What the threads' file tools reach on this machine
    /// (`node.set_folder_access`, [`effective_folder_access`]). None: as
    /// the workspace says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder_access: Option<FolderAccessMode>,
    /// The sandbox provider whose sandbox it runs in, as it said when it
    /// connected: it takes that provider's runs and is no machine of its
    /// own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox: Option<SandboxProviderId>,
    /// Who may use its Isolated VM (`vm:<node>`), apart from the machine
    /// itself. None: as its place's reach says (the machine's). Set, it
    /// alone says, so a VM may be kept to threads outside projects while
    /// the machine is shared with every project, or the other way round.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vm_reach: Option<Reach>,
    /// Whether the hub has given it a place of its own once (or found one
    /// linked to it): a place the member removes since stays removed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub placed: bool,
    /// The member who paired it (`node.pair`), or made the token it joined
    /// with (`node.joined`): its owner, the one who says what runs on it
    /// for another member (a Sidebar Page's actions). None on a row from
    /// before, or joined by a token nobody made: the workspace's owner's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paired_by: Option<MemberId>,
    /// An Agent-Managed node: a server an agent made through a Cloud/VPS
    /// integration and attached (`agent_node.attach`). None for any other
    /// node.
    ///
    /// It is no machine of the workspace's (`architecture/agent-managed-
    /// cloud-nodes`): never given a place, never offered in a target
    /// picker, `sandbox:auto`, a list of sandboxes or a heavy job's pool;
    /// only a thread of its owning project names it, explicitly, as its
    /// own target (`AgentManagedNode::admits`); and no skill, MCP server
    /// or integration reaches it unless named for it alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_managed: Option<AgentManagedNode>,
    /// The folder it keeps its threads' own folders in, as it said when it
    /// last connected and [`crate::node_files::threads_dir_ok`] took it: a
    /// thread's own folder on it is `<threads_dir>/<thread>`. None for a
    /// node that said none, or whose data lies under a home's `.pill`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub threads_dir: Option<String>,
    /// The person's home folder on its machine, as it said when it last
    /// connected and [`crate::home_folder::home_ok`] took it: what `~/` is
    /// there. None for a node that said none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home: Option<String>,
    pub rev: Revision,
    pub created_rev: Revision,
}

/// What a row written before a setting that is on by default reads as.
fn default_true() -> bool {
    true
}

/// Whether a system as a node says it (`macOS 27`) is macOS.
pub fn is_mac_os(os: &str) -> bool {
    os.trim_start().get(..3).is_some_and(|start| start.eq_ignore_ascii_case("mac"))
}

impl Node {
    /// A machine of the workspace's: not revoked, no provider's sandbox and
    /// no Agent-Managed server.
    pub fn is_machine(&self) -> bool {
        !self.revoked && self.sandbox.is_none() && self.agent_managed.is_none()
    }

    /// Whether it said its system is macOS.
    pub fn is_mac(&self) -> bool {
        is_mac_os(&self.os)
    }
}

/// How the hub reaches an Agent-Managed node.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AgentManagedTransport {
    // The hub dials the server over SSH and its node joins back through
    // that tunnel: no port open on the hub, no tailnet needed. (Plain
    // comments: a tool's schema says the two by name alone.)
    #[default]
    SshTunnel,
    // The server's node dials the hub itself with a one-use join token
    // (a LAN, Proxmox or tailnet host).
    OutboundJoin,
}

impl AgentManagedTransport {
    /// In words, as an ask or a list says it.
    pub fn words(self) -> &'static str {
        match self {
            AgentManagedTransport::SshTunnel => "an SSH tunnel the hub opens",
            AgentManagedTransport::OutboundJoin => "a join command run on the server",
        }
    }
}

/// What makes a node Agent-Managed: the integration and profile it was made
/// through, the server it is, and the project (and thread) it belongs to.
/// Never a key, a password or a token.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AgentManagedNode {
    /// The integration it was made through (`dev.pill.hetzner-cloud`).
    pub integration_id: String,
    /// That integration's name (`Hetzner Cloud`).
    pub integration_name: String,
    /// The integration's profile it was made with.
    pub profile_id: IntegrationProfileId,
    /// The server's id at the provider, when the agent said it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_id: Option<String>,
    /// What it is for, in a few words (`Staging web server`).
    pub label: String,
    /// The project whose threads alone may run on it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_project: Option<ProjectId>,
    /// The thread that attached it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_thread: Option<ThreadId>,
    #[serde(default)]
    pub transport: AgentManagedTransport,
    /// Kept when its owning thread is archived; else detached with it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub persistent: bool,
    /// Its address as a person reads it (`203.0.113.7`, `web-1.lan`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_display: Option<String>,
    pub created_at: Millis,
}

impl AgentManagedNode {
    /// Whether work (`reaching`) may run on it, and if not, why. Only a
    /// thread's own work (never a project's, a role's or the workspace's
    /// default) whose every side (itself, the parents between, its root)
    /// is in its owning project. Fails closed: no owning project, no
    /// thread, or any side elsewhere is a no.
    pub fn admits(&self, reaching: Option<&Reaching>, name: &str) -> Result<(), String> {
        let refused = || format!("{name} is an Agent-Managed server: only a thread of the project that attached it may run there, by naming it as its own target");
        let (Some(owner), Some(work)) = (self.owner_project.as_ref(), reaching) else {
            return Err(refused());
        };
        if work.own.root.is_none() {
            return Err(refused());
        }
        if work.sides().all(|side| side.project.as_ref() == Some(owner)) {
            Ok(())
        } else {
            Err(refused())
        }
    }
}

/// A skill a node gives the harnesses on it: every thread's, or only the
/// threads of some projects (`projects`).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NodeSkill {
    pub name: String,
    /// Where it comes from: a folder, a git address (never one with a user
    /// name, token or password). Empty: by its name.
    ///
    /// A row kept before such an address was refused may still hold one:
    /// it is always written, and shown (`Debug`), with the user part cut
    /// ([`crate::userinfo::redact_address`]), and the hub cuts it from the
    /// rows it keeps at start.
    #[serde(default, serialize_with = "serialize_skill_from")]
    pub from: String,
    #[serde(default = "yes")]
    pub on: bool,
    /// The projects whose threads get it. Empty: every thread's, in each harness's own skills
    /// folder; named: only theirs, linked into each one's working folder.
    ///
    /// The projects whose threads it is given to. Empty: every thread's,
    /// linked into each harness's own folder of skills. Named: only those
    /// projects' threads, linked into each one's working folder before its
    /// run, never into a harness's shared folder.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub projects: Vec<ProjectId>,
}

/// An MCP server a node gives the harnesses on it: every thread's, or only
/// the threads of some projects (`projects`).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct McpServer {
    pub name: String,
    /// The command it is started with, or its https address (never one
    /// with a user name, token or password).
    ///
    /// A row kept before such an address was refused may still hold one:
    /// it is always written, and shown (`Debug`), with the user part cut
    /// ([`crate::userinfo::redact_mcp_target`]), and the hub cuts it from
    /// the rows it keeps at start.
    #[serde(serialize_with = "serialize_mcp_target")]
    pub target: String,
    #[serde(default = "yes")]
    pub on: bool,
    /// The projects whose threads get it. Empty: every thread's, in each harness's own MCP
    /// file; named: only theirs, added to each one's run, never the shared file.
    ///
    /// The projects whose threads it is given to. Empty: every thread's,
    /// written into each harness's own file of MCP servers. Named: only
    /// those projects' threads, added to each one's run on its own, never
    /// written into a harness's shared file.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub projects: Vec<ProjectId>,
}

// serde hands a field's serializer `&String`.
#[allow(clippy::ptr_arg)]
fn serialize_skill_from<S: serde::Serializer>(from: &String, serializer: S) -> Result<S::Ok, S::Error> {
    crate::userinfo::serialize_redacted(from, serializer)
}

// serde hands a field's serializer `&String`.
#[allow(clippy::ptr_arg)]
fn serialize_mcp_target<S: serde::Serializer>(target: &String, serializer: S) -> Result<S::Ok, S::Error> {
    crate::userinfo::serialize_mcp_target(target, serializer)
}

/// Its address shown with any user part cut, as it is written.
impl std::fmt::Debug for McpServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Every field named: one added later cannot be left out unseen.
        let McpServer { name, target, on, projects } = self;
        f.debug_struct("McpServer")
            .field("name", name)
            .field("target", &crate::userinfo::redact_mcp_target(target))
            .field("on", on)
            .field("projects", projects)
            .finish()
    }
}

/// Its address shown with any user part cut, as it is written.
impl std::fmt::Debug for NodeSkill {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Every field named: one added later cannot be left out unseen.
        let NodeSkill { name, from, on, projects } = self;
        f.debug_struct("NodeSkill")
            .field("name", name)
            .field("from", &crate::userinfo::redact_address(from))
            .field("on", on)
            .field("projects", projects)
            .finish()
    }
}

impl NodeSkill {
    /// Cuts any user part from its address
    /// ([`crate::userinfo::redact_address`]). Whether there was one: a row
    /// kept before such an address was refused.
    pub fn redact_from(&mut self) -> bool {
        let said = crate::userinfo::redact_address(&self.from);
        if said == self.from {
            return false;
        }
        self.from = said;
        true
    }

    /// Given to every thread: no project named.
    pub fn global(&self) -> bool {
        self.projects.is_empty()
    }

    /// Given to a thread of `project`, on or not: named for it.
    pub fn scoped_to(&self, project: Option<&ProjectId>) -> bool {
        project.is_some_and(|project| self.projects.contains(project))
    }
}

impl McpServer {
    /// Cuts any user part from its address
    /// ([`crate::userinfo::redact_mcp_target`]). Whether there was one: a
    /// row kept before such an address was refused.
    pub fn redact_target(&mut self) -> bool {
        let said = crate::userinfo::redact_mcp_target(&self.target);
        if said == self.target {
            return false;
        }
        self.target = said;
        true
    }

    /// Given to every thread: no project named.
    pub fn global(&self) -> bool {
        self.projects.is_empty()
    }

    /// Given to a thread of `project`, on or not: named for it.
    pub fn scoped_to(&self, project: Option<&ProjectId>) -> bool {
        project.is_some_and(|project| self.projects.contains(project))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Address {
    /// The channel the address belongs to, by the channel's name.
    pub channel: String,
    pub address: String,
    /// Its kind (`phone`, `username`...), one the channel's plugin uses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
}

/// The most people a group contact keeps ([`Contact::members`]).
pub const GROUP_MEMBERS_MOST: usize = 256;

/// What a group is called when neither the owner nor its line names it:
/// never one of its people.
pub const GROUP_FALLBACK_NAME: &str = "Group chat";

/// The most characters of a group member's name kept.
pub const GROUP_MEMBER_NAME_MOST: usize = 120;

/// A person reached through a channel who is not a member.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Contact {
    pub id: ContactId,
    pub name: String,
    /// Where they are reached: each address is on a channel.
    #[serde(default)]
    pub addresses: Vec<Address>,
    #[serde(default)]
    pub place: Option<PlaceId>,
    /// The projects their conversations may reach. One who reaches a
    /// project is answered by its Hive; one who reaches none, in a thread
    /// with no role.
    #[serde(default)]
    pub projects: Vec<ProjectId>,
    /// How they are written to on a channel, where it differs from the
    /// channel's: a style, and a voice where its plugin lists voices.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub channels: Vec<ContactChannel>,
    /// What the assistant keeps of them: tier, capabilities, where it
    /// runs, their linked agent. Empty on a contact made before Slice E:
    /// read as `read_only` until the owner chooses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub access: Option<crate::assistant::ContactAccess>,
    /// A group's people, as the line showed them and the owner named them:
    /// a label in this group alone, never a contact or 1:1 access of theirs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub members: Vec<GroupMember>,
    /// Whether their conversation may publish public `pill.link` cards
    /// (PC-4, the owner's policy `ask_01MADB6FZWZ4F3784K8SXHEJ3N`): a
    /// permission of their own, never inherited from the Assistant's or a
    /// project's blanket approval. Left out: on (opt out), for a contact
    /// whose access runs tools; a `read_only` one makes no cards at all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cards_public_links: Option<bool>,
    pub rev: Revision,
    pub created_rev: Revision,
}

/// One person in a group contact ([`Contact::members`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct GroupMember {
    pub channel: String,
    pub address: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// What the owner named them in this group.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The name the line last showed for them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen_name: Option<String>,
}

impl GroupMember {
    /// Their address as a line's.
    pub fn handle(&self) -> ChannelAddress {
        ChannelAddress { kind: self.kind.clone().unwrap_or_default(), address: self.address.clone() }
    }
    /// Whether they are the one at `address` on `channel`.
    pub fn is(&self, channel: &str, address: &ChannelAddress) -> bool {
        self.channel == channel && crate::assistant::same_handle(&self.handle(), address)
    }
}

impl Contact {
    /// Whether their conversation may publish public cards
    /// ([`Contact::cards_public_links`]): on unless the owner turned it off.
    pub fn may_share_public_cards(&self) -> bool {
        self.cards_public_links != Some(false)
    }

    /// Whether an SMS in their name is taken as theirs
    /// ([`crate::assistant::ContactAccess::sms`]).
    pub fn lets_sms_in(&self) -> bool {
        self.access.as_ref().is_some_and(|access| access.sms)
    }

    /// Whether it is a group: reached at a group's id.
    pub fn is_group(&self) -> bool {
        !self.addresses.is_empty() && self.addresses.iter().all(|at| at.kind.as_deref() == Some("group_id"))
    }

    /// Their name alone as a thread is told it, made safe
    /// ([`crate::assistant::untrusted`]): none where it shows nothing, or
    /// where it is an address. One let in with no name of their own is kept
    /// under their address, and who is told a name may not reach the line it
    /// is on. Ask it of the whole contact, before any address its reader does
    /// not reach is taken off: with that gone, the name no longer shows it is
    /// one.
    pub fn name_told(&self) -> Option<String> {
        Some(crate::assistant::untrusted(&self.name, crate::assistant::SENDER_NAME_MOST)).filter(|name| !name.is_empty() && !self.named_by_address())
    }

    /// [`Contact::name_told`], or what one with none is called: a group's,
    /// or a person's.
    pub fn name_or_kind(&self) -> String {
        self.name_told().unwrap_or_else(|| if self.is_group() { GROUP_FALLBACK_NAME } else { crate::assistant::SOMEONE }.to_owned())
    }

    /// Their name as the owner is shown it: made safe, and an address where
    /// they are kept under one (the owner knows it).
    pub fn name_shown(&self) -> String {
        Some(crate::assistant::untrusted(&self.name, crate::assistant::SENDER_ADDRESS_MOST)).filter(|name| !name.is_empty()).unwrap_or_else(|| self.name_or_kind())
    }

    /// [`Contact::name_told`] or its kind for everyone but the member, who is
    /// shown it as kept ([`Contact::name_shown`]).
    pub fn name_for(&self, actor: &Actor) -> String {
        match actor {
            Actor::Member { .. } => self.name_shown(),
            _ => self.name_or_kind(),
        }
    }

    /// Their name as a message they send keeps it, for the owner to read:
    /// [`Contact::name_shown`], but an address only where whoever is told the
    /// message later can see it is one by the words alone
    /// ([`crate::assistant::outside_name_told`]). A provider's id of any other
    /// shape says nothing to the owner either.
    pub fn name_sent(&self) -> String {
        let shown = self.name_shown();
        if self.name_told().is_none() && !crate::assistant::reads_as_address(&shown) { self.name_or_kind() } else { shown }
    }

    /// Whether the name they are kept under is an address: one of their own
    /// (their agent's and a group's people's too), however it is spelled, or
    /// anything that reads as one ([`crate::assistant::reads_as_address`]),
    /// theirs now or not.
    fn named_by_address(&self) -> bool {
        crate::assistant::named_by(&self.name, self.own_addresses())
    }

    /// Every address kept of them: their own, their linked agent's and, of a
    /// group, its people's.
    pub fn own_addresses(&self) -> impl Iterator<Item = &str> {
        let agents = self.access.iter().filter_map(|a| a.agent.as_ref()).flat_map(|agent| agent.addresses.iter());
        self.addresses.iter().chain(agents).map(|at| at.address.as_str()).chain(self.members.iter().map(|m| m.address.as_str()))
    }

    /// The member at `address` on `channel`, if it keeps one.
    pub fn member(&self, channel: &str, address: &ChannelAddress) -> Option<&GroupMember> {
        self.members.iter().find(|m| m.is(channel, address))
    }

    /// Adds or refreshes a group's person the line showed: the name it
    /// showed kept as seen, never over the owner's own, and never one that is
    /// only a provider's opaque id ([`crate::assistant::shown_sender_name`]): the
    /// name last seen stays. Whether it changed.
    pub fn saw_member(&mut self, channel: &str, address: &ChannelAddress, seen_name: Option<&str>) -> bool {
        // The name the line showed is theirs, not the record's: made safe.
        let seen = crate::assistant::shown_sender_name(address, seen_name).map(|n| crate::assistant::untrusted(n, GROUP_MEMBER_NAME_MOST)).filter(|n| !n.is_empty());
        if address.address.trim().is_empty() {
            return false;
        }
        match self.members.iter_mut().find(|m| m.is(channel, address)) {
            Some(member) => {
                let mut changed = false;
                if seen.is_some() && member.seen_name != seen {
                    member.seen_name = seen;
                    changed = true;
                }
                if member.kind.is_none() && !address.kind.is_empty() {
                    member.kind = Some(address.kind.clone());
                    changed = true;
                }
                changed
            }
            None => {
                if self.members.len() >= GROUP_MEMBERS_MOST {
                    return false;
                }
                self.members.push(GroupMember {
                    channel: channel.to_owned(),
                    address: address.address.trim().to_owned(),
                    kind: Some(address.kind.clone()).filter(|k| !k.is_empty()),
                    name: None,
                    seen_name: seen,
                });
                true
            }
        }
    }

    /// Their tier: `read_only` for a contact made before tiers.
    pub fn tier(&self) -> crate::assistant::Tier {
        self.access.as_ref().map(|a| a.tier).unwrap_or_default()
    }
    /// What their assistant may do.
    pub fn caps(&self) -> crate::assistant::Capabilities {
        match &self.access {
            Some(a) => a.caps,
            None => crate::assistant::Capabilities::preset(crate::assistant::Tier::ReadOnly).unwrap_or_default(),
        }
    }
    /// Whether their assistant runs only in an isolated VM or sandbox
    /// ([`crate::assistant::requires_isolated_runtime`]). A contact with no
    /// access kept reads as read only, so it does.
    pub fn requires_isolated_runtime(&self) -> bool {
        crate::assistant::requires_isolated_runtime(self.tier(), &self.caps())
    }
    /// What their conversation may do with contact wikis: `off` when
    /// blocked, else what their capabilities set, else their tier's preset
    /// (a contact kept before contact wikis).
    pub fn wiki_mode(&self) -> crate::assistant::ContactWikiMode {
        let tier = self.tier();
        if tier == crate::assistant::Tier::Blocked {
            return crate::assistant::ContactWikiMode::Off;
        }
        self.caps().wiki_or(tier)
    }
    /// Whose live conversations their assistant shares one mind with:
    /// `off` when blocked or read only (a hard wall, whatever the
    /// capabilities kept say), else what their capabilities set, else
    /// their tier's preset (a contact kept before the hive mind).
    pub fn hive_mind_mode(&self) -> crate::assistant::AssistantHiveMindMode {
        let tier = self.tier();
        if matches!(tier, crate::assistant::Tier::Blocked | crate::assistant::Tier::ReadOnly) {
            return crate::assistant::AssistantHiveMindMode::Off;
        }
        self.caps().hive_mind_or(tier)
    }
    /// Whether they are kept private from other contacts: their
    /// conversations, memory, wiki and notes the owner's and their own
    /// alone. Never the owner's own contact.
    pub fn is_private_from_contacts(&self) -> bool {
        self.tier() != crate::assistant::Tier::Owner && self.caps().private_from_contacts
    }
    /// Whether another contact's conversation is walled off from them
    /// (their wiki, notes and conversations): a read-only, blocked or
    /// private one. The owner's contact never is.
    pub fn walled_from_contacts(&self) -> bool {
        matches!(self.tier(), crate::assistant::Tier::ReadOnly | crate::assistant::Tier::Blocked) || self.is_private_from_contacts()
    }

    /// Whether an address on a line is their linked agent's: of the kind it
    /// was linked as, so a username spelled as its number is never it. One
    /// kept with no kind (linked before kinds were checked) is nobody's
    /// until the record's gate works its kind out.
    pub fn agent_at(&self, channel: &str, address: &ChannelAddress) -> bool {
        self.access.as_ref().and_then(|a| a.agent.as_ref()).is_some_and(|agent| {
            agent.addresses.iter().any(|at| {
                at.channel == channel
                    && at.kind.as_ref().filter(|kind| !kind.is_empty()).is_some_and(|kind| {
                        crate::assistant::same_handle(&ChannelAddress { kind: kind.clone(), address: at.address.clone() }, address)
                    })
            })
        })
    }

    /// Their own way of being written to on a channel, if they have one.
    pub fn on_channel(&self, channel: &str) -> Option<&ContactChannel> {
        self.channels.iter().find(|own| own.channel == channel)
    }
}

/// A contact's own style, voice and cards on one channel.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ContactChannel {
    pub channel: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<ChannelStyle>,
    /// A voice of the channel's plugin, by the name it lists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<String>,
    /// How a Pill card reaches them there (`crate::cards::CardsMode`):
    /// left out, `auto`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cards_mode: Option<crate::cards::CardsMode>,
    /// Whether they have the line's iMessage card app: left out, not
    /// known, so a card goes to them as its link.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cards_app_installed: Option<bool>,
}

impl ContactChannel {
    /// Whether nothing of their own is set on it any more.
    pub fn is_empty(&self) -> bool {
        self.style.is_none() && self.voice.is_none() && self.cards_mode.is_none() && self.cards_app_installed.is_none()
    }
}

// ------------------------------------------------------------------ channel

/// A channel, keyed by its name: a channel plugin, its settings, the
/// names of the secrets it is configured with. The hub runs it. A member
/// may have one or many.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Channel {
    pub name: String,
    /// A free string: which adapter serves it. For a plugin's channel, the
    /// plugin's id.
    pub kind: String,
    #[serde(default)]
    pub settings: ChannelSettings,
    /// The installed plugin that runs it, by its id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plugin: Option<String>,
    /// Each of the plugin's auth names, to the name of a kept secret.
    /// Never a value.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub secrets: Vec<SecretName>,
    /// Empty: the hub runs it. Only the hub runs channels, so one an older
    /// version set to a place is stopped until `channel.update` empties it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<PlaceId>,
    /// The member's assistant line: what he sends on it lands in his
    /// assistant thread, and a reply goes back on the channel it came from.
    #[serde(default)]
    pub assistant: bool,
    /// The member who added it: whose assistant line it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member: Option<MemberId>,
    /// The channel's own line where it has one: the number it sends from,
    /// or the speaker it speaks on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub own_address: Option<ChannelAddress>,
    /// The member's own address on it: what he writes from. On a channel
    /// whose plugin reaches only its own line, that line is his.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member_address: Option<ChannelAddress>,
    /// How the agent writes on it. Empty: `texting`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<ChannelStyle>,
    /// Which threads may send on it beside its own. New: everywhere.
    #[serde(default)]
    pub reach: Reach,
    /// Its assistant settings as a line: debounce, its own unknown-sender
    /// policy, paused.
    #[serde(default)]
    pub line: crate::assistant::LineSettings,
    /// Messages in and out, counted by the record.
    #[serde(default)]
    pub traffic: crate::assistant::Traffic,
    /// Added by a setup screen and not finished yet: only the member's own
    /// messages reach the assistant, and it sends only to him.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub setting_up: bool,
    /// The provider's ids of the newest new-sender notices the hub texted
    /// the owner on it, newest last
    /// ([`NOTICES_MOST`](crate::assistant::NOTICES_MOST)): a message he
    /// answers one with never quotes the stranger's words to his assistant.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notices: Vec<String>,
    pub rev: Revision,
    pub created_rev: Revision,
}

/// The In-app channel's plugin: built into the hub itself, never a
/// package run beside it. The member texts his assistant right inside
/// Pill, and what the assistant sends there goes nowhere outside.
pub const IN_APP_PLUGIN_ID: &str = "dev.pill.inapp";

/// Whether a plugin id is the In-app channel's ([`IN_APP_PLUGIN_ID`]).
pub fn is_in_app_plugin(id: &str) -> bool {
    id.trim() == IN_APP_PLUGIN_ID
}

impl Channel {
    /// Whether it runs on the In-app plugin, in the hub's own process.
    pub fn is_in_app(&self) -> bool {
        self.plugin.as_deref().is_some_and(is_in_app_plugin)
    }

    /// Keeps the provider's id of a new-sender notice that went out on it:
    /// the newest [`NOTICES_MOST`](crate::assistant::NOTICES_MOST).
    pub fn note_notice(&mut self, id: &str) {
        let id = id.trim();
        if id.is_empty() {
            return;
        }
        self.notices.retain(|kept| kept != id);
        self.notices.push(id.to_owned());
        let over = self.notices.len().saturating_sub(crate::assistant::NOTICES_MOST);
        self.notices.drain(..over);
    }

    /// Whether a message of this id is a new-sender notice it keeps.
    pub fn is_notice(&self, id: &str) -> bool {
        self.notices.iter().any(|kept| kept == id.trim())
    }
}

/// One of a plugin's auth names (`api_key_id`), to the name of the kept
/// secret that holds its value.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SecretName {
    pub name: String,
    /// The kept secret's name. Left empty with `value`: the hub names it.
    #[serde(default)]
    pub secret_ref: String,
    /// The secret's value, as the member pasted it in Settings. The hub
    /// takes it out before the command is applied and keeps it in its key
    /// store under a name it picks (`secret_ref`): it is never written (not
    /// serialized), not in the schema (no tool sends it) and not shown by
    /// `Debug`.
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub value: Option<crate::dictation::PastedKey>,
}

/// An address on a channel, by its kind (`phone`, `email`, `username`,
/// `handle`, `user_id`, `group_id`, `device`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ChannelAddress {
    pub kind: String,
    pub address: String,
}

/// The kinds of address a channel plugin may declare.
pub const ADDRESS_KINDS: [&str; 7] = [
    "phone", "email", "username", "handle", "user_id", "group_id", "device",
];

/// How the agent writes on a channel: a preset pill.dev ships (any preset on any channel), and
/// the member's own words.
///
/// The presets' texts are the hub's; the record keeps only the name. A
/// channel whose `style` is `None` is written in `texting`; so is a
/// contact when neither it nor its channel has a style set.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ChannelStyle {
    pub preset: StylePreset,
    /// The member's own instructions: what `custom` is, and added to any
    /// other preset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instructions: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StylePreset {
    /// Several short messages, casual, the way people text each other.
    ///
    /// The default: a channel with no style set is written in it, and so
    /// is a contact when neither it nor its channel has one.
    #[default]
    Texting,
    /// Casual, one message.
    Casual,
    /// As in a thread: complete and direct, one message.
    Direct,
    /// The member's own instructions.
    Custom,
}

impl StylePreset {
    pub fn as_str(self) -> &'static str {
        match self {
            StylePreset::Texting => "texting",
            StylePreset::Casual => "casual",
            StylePreset::Direct => "direct",
            StylePreset::Custom => "custom",
        }
    }
}

/// The style a reply to a contact on a channel is written in: the
/// contact's override, then the channel's, then `texting`.
pub fn style_for(contact: Option<&Contact>, channel: &Channel) -> ChannelStyle {
    contact
        .and_then(|contact| contact.on_channel(&channel.name))
        .and_then(|own| own.style.clone())
        .or_else(|| channel.style.clone())
        .unwrap_or_default()
}

// ------------------------------------------------------------------- plugin

/// An installed plugin package, keyed by its id (reverse-DNS, such as
/// `dev.pill.sendblue`). What the record keeps of its manifest is what it
/// judges by: whom it reaches, its kinds of address, whether it has
/// voices, and the permissions the member approved.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Plugin {
    pub id: String,
    pub name: String,
    pub version: String,
    /// The manifest's own kind: `channel` for now, kept open.
    pub kind: String,
    /// The SHA-256 of the manifest installed, as `sha256:` and its hash.
    pub manifest_hash: String,
    pub source: PluginSource,
    /// The folder the hub keeps the package in.
    pub package: String,
    /// What the member approved: never more than the manifest asks.
    #[serde(default)]
    pub approved: PluginPermissions,
    #[serde(default)]
    pub offers: PluginOffers,
    pub rev: Revision,
    pub created_rev: Revision,
}

/// Where a package came from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PluginSource {
    /// Shipped with pill.dev, installed by the hub itself.
    BuiltIn,
    File {
        path: String,
    },
    Git {
        url: String,
    },
    Url {
        url: String,
    },
    /// Written by an agent in a thread of the workspace.
    MadeHere {
        thread: ThreadId,
    },
}

/// A plugin's permissions, as its manifest asks and the member approves.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PluginPermissions {
    /// The hosts it may reach (`api.example.com`, `*.example.com`).
    #[serde(default)]
    pub network: Vec<String>,
    /// Whether it needs the hub's public webhook address.
    #[serde(default)]
    pub public_webhook: bool,
    /// Files outside its own folder it may read.
    #[serde(default)]
    pub files: Vec<String>,
}

impl PluginPermissions {
    /// What these ask for that `before` did not.
    pub fn grew_from(&self, before: &PluginPermissions) -> Vec<String> {
        let mut more: Vec<String> = self
            .network
            .iter()
            .filter(|host| !before.network.contains(host))
            .map(|host| format!("to reach {host}"))
            .collect();
        if self.public_webhook && !before.public_webhook {
            more.push("a public webhook address".into());
        }
        more.extend(
            self.files
                .iter()
                .filter(|file| !before.files.contains(file))
                .map(|file| format!("to read {file}")),
        );
        more
    }
}

/// What a channel plugin declares that the record judges by.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PluginOffers {
    /// Whom it can message.
    #[serde(default)]
    pub audience: Audience,
    /// The kinds of address it uses.
    #[serde(default)]
    pub addresses: Vec<String>,
    /// Whether it lists voices for speech, set per contact.
    #[serde(default)]
    pub voices: bool,
    /// What it does in 1:1 conversations (`typing`, `read_receipt`,
    /// `reaction`, `reply_to`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub direct_features: Vec<String>,
    /// What it does in group conversations.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub group_features: Vec<String>,
    /// The kinds of part it sends (`text`, `image`, `reaction`...).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub send_parts: Vec<String>,
}

impl PluginOffers {
    /// Whether it does a feature (`reaction`, `reply_to`) in a 1:1
    /// conversation, or in a group one; a part it must send to do it is
    /// one it sends.
    pub fn does(&self, group: bool, feature: &str) -> bool {
        let features = if group { &self.group_features } else { &self.direct_features };
        let sends = match feature {
            "reaction" | "typing" | "read_receipt" => self.send_parts.iter().any(|part| part == feature),
            _ => true,
        };
        sends && features.iter().any(|f| f == feature)
    }

    /// Whether it does a feature in any conversation it carries.
    pub fn does_anywhere(&self, feature: &str) -> bool {
        self.does(false, feature) || self.does(true, feature)
    }
}

// Whom a channel plugin can message. Not in the schema: `audience` says it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Audience {
    /// Only the member's own line: no other contact is reached on it.
    SelfOnly,
    /// One-to-one with others too.
    #[default]
    Contacts,
    /// Groups too.
    Groups,
}

/// A channel's settings: the two the record knows, and the adapter's own.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ChannelSettings {
    /// Kept only so an older channel row still reads: the assistant has one
    /// name, the workspace's (`Workspace::effective_assistant_name`), set in
    /// System and never per channel or plugin. Ignored wherever it is set,
    /// and left out of the schema.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub assistant_name: Option<String>,
    /// How long a conversation may rest before the next message starts it
    /// fresh. Empty: it never does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fresh_after: Option<Millis>,
    /// The adapter's own settings, as it writes them.
    #[serde(flatten)]
    pub adapter: serde_json::Map<String, Value>,
}
