//! Every row of the record, as it is stored and as it is sent to clients.
//!
//! Every row carries `rev` (the workspace revision that last changed it) and
//! `created_rev`. Nothing here is specific to one kind of work: a thing has
//! no built-in kinds and an item has no built-in stages.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::ask::Ask;
use crate::board::*;
use crate::echo::clipped_echo;
use crate::wiki::*;
use crate::ids::*;
use crate::rank::Rank;

fn is_zero_hue(hue: &u8) -> bool {
    *hue == 0
}

/// The workspace revision: one increasing number per workspace.
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    JsonSchema,
)]
#[serde(transparent)]
pub struct Revision(pub u64);

impl Revision {
    pub const ZERO: Revision = Revision(0);
    pub fn is_zero(&self) -> bool {
        self.0 == 0
    }
    pub fn next(self) -> Revision {
        Revision(self.0 + 1)
    }
}

impl std::fmt::Display for Revision {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Who did something.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Actor {
    /// A person who belongs to the workspace.
    Member { member: MemberId },
    /// An agent, known by the thread it runs in.
    Thread { thread: ThreadId },
    /// A routine's run.
    Routine { routine: RoutineId },
    /// A caller from outside with its own grant.
    Outside { name: String },
    /// The hub itself.
    Hub,
    /// A Sidebar Page, sending through its bridge while `member` views it
    /// ("via page"): never the member's own turn, never a thread. It sends
    /// only [`crate::SIDEBAR_PAGE_SENDS`], held to the page's scope.
    Page { page: SidebarPageId, member: MemberId },
}

impl Actor {
    /// A Sidebar Page's, and the member viewing it.
    pub fn page(&self) -> Option<(&SidebarPageId, &MemberId)> {
        match self {
            Actor::Page { page, member } => Some((page, member)),
            _ => None,
        }
    }

    pub fn member(&self) -> Option<&MemberId> {
        match self {
            Actor::Member { member } => Some(member),
            _ => None,
        }
    }
    pub fn thread(&self) -> Option<&ThreadId> {
        match self {
            Actor::Thread { thread } => Some(thread),
            _ => None,
        }
    }
    pub fn is_hub(&self) -> bool {
        matches!(self, Actor::Hub)
    }
}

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

fn yes() -> bool {
    true
}

fn is_yes(on: &bool) -> bool {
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

    /// The member at `address` on `channel`, if it keeps one.
    pub fn member(&self, channel: &str, address: &ChannelAddress) -> Option<&GroupMember> {
        self.members.iter().find(|m| m.is(channel, address))
    }

    /// Adds or refreshes a group's person the line showed: the name it
    /// showed kept as seen, never over the owner's own. Whether it changed.
    pub fn saw_member(&mut self, channel: &str, address: &ChannelAddress, seen_name: Option<&str>) -> bool {
        // The name the line showed is theirs, not the record's: made safe.
        let seen = seen_name.map(|n| crate::assistant::untrusted(n, GROUP_MEMBER_NAME_MOST)).filter(|n| !n.is_empty());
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

// ------------------------------------------------------------------ project

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ProjectState {
    Active,
    Paused,
    Stopped,
    Archived,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Icon {
    /// A picture uploaded with `picture.upload`, by where the hub keeps it
    /// (`sha256:` and its hash).
    Picture { at: String },
    /// One of the built-in glyphs ([`GLYPHS`]), by its name.
    Glyph {
        #[schemars(schema_with = "glyph_schema")]
        glyph: String,
    },
}

/// The built-in glyphs a project's icon can be, by the name the record
/// keeps: the ones every client draws (board 9a's icon picker).
pub const GLYPHS: [&str; 22] = [
    "anchor",
    "arrows",
    "shield",
    "house",
    "folder",
    "server",
    "laptop",
    "page",
    "gear",
    "star",
    "heart",
    "bolt",
    "flag",
    "book",
    "box",
    "chart",
    "code",
    "bag",
    "leaf",
    "mountain",
    "briefcase",
    "calendar",
];

/// The capsules an icon can be too, each by what it is made of: kept as a
/// glyph is. No schema names them: an app that draws them offers them itself,
/// where the hub says `feat:capsules`, and an agent leaves the icon out (a
/// project proposed with none is given one). A client that cannot draw one
/// shows the name's first letter.
pub const CAPSULES: [&str; 8] = [
    "capsule_moss",
    "capsule_porcelain",
    "capsule_cobalt",
    "capsule_butter",
    "capsule_ink",
    "capsule_lilac",
    "capsule_plum",
    "capsule_celadon",
];

fn glyph_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({ "type": "string", "enum": GLYPHS })
}

/// The kinds of picture the hub keeps, by media type: pictures only, and
/// none that can carry a script.
pub const PICTURE_TYPES: [&str; 4] = ["image/png", "image/jpeg", "image/gif", "image/webp"];

/// The most a picture may hold.
pub const PICTURE_MOST: u64 = 1024 * 1024;

/// Whether `at` is where the hub would keep a picture: `sha256:` and 64
/// lowercase hex digits, nothing else.
pub fn is_picture_at(at: &str) -> bool {
    at.strip_prefix("sha256:").is_some_and(|hex| hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
}

/// The outcomes, items and routines that keep going while a project is
/// paused or stopped.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Keep {
    #[serde(default)]
    pub outcomes: Vec<OutcomeId>,
    #[serde(default)]
    pub items: Vec<ItemId>,
    #[serde(default)]
    pub routines: Vec<RoutineId>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Pause {
    pub reason: String,
    pub by: Actor,
    pub at: Millis,
    #[serde(default)]
    pub keep: Keep,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PlaceSwitch {
    pub place: PlaceId,
    pub on: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum JobBox {
    /// A job gets a box of its own.
    #[default]
    Own,
    /// A job runs in its thread's box.
    Thread,
}

/// What is sent with the work to wherever it runs.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Sent {
    #[serde(default)]
    pub folders: Vec<SentFolder>,
    /// Kept secrets' names.
    #[serde(default)]
    pub credentials: Vec<String>,
    #[serde(default)]
    pub connections: Vec<ConnectionId>,
}

/// What threads' file tools (`files_*_on_node` and the rest) reach on the
/// workspace's machines.
///
/// Never the member's own reads and writes, nor the hub's: those are held
/// to no mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FolderAccessMode {
    /// Every folder the machine's user may read and write, within the walls
    /// that always hold (sealed compartments, keys and logins, Pill's own
    /// state).
    #[default]
    AllFolders,
    /// Only the project's folders, the paths the member let the thread use,
    /// and the folder it works in.
    ///
    /// Folders alone are listed anywhere, so a thread finds the one to ask
    /// for.
    FineGrained,
}

impl FolderAccessMode {
    pub fn is_default(&self) -> bool {
        *self == FolderAccessMode::default()
    }

    /// As a member reads it.
    pub fn words(self) -> &'static str {
        match self {
            FolderAccessMode::AllFolders => "All folders",
            FolderAccessMode::FineGrained => "Fine-grained",
        }
    }
}

/// One machine a project's folder access is told apart on
/// ([`ProjectSettings::folder_access_machines`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProjectMachineFolderAccess {
    pub node: NodeId,
    pub mode: FolderAccessMode,
}

/// What a thread's file tools reach on `node`: the one reading of the three
/// settings, for the hub, the record and the app alike.
///
/// 1. The project's own word for that machine wins.
/// 2. Else the project's and the machine's: the one set, or both when they
///    agree. Set against each other, the narrower
///    ([`FolderAccessMode::FineGrained`]): only the project's word for that
///    very machine opens it.
/// 3. Else the workspace's.
///
/// `project`: none for a thread outside every project.
pub fn effective_folder_access(workspace: FolderAccessMode, node: &Node, project: Option<&ProjectSettings>) -> FolderAccessMode {
    if let Some(own) = project.and_then(|project| project.folder_access_on(&node.id)) {
        return own;
    }
    match (project.and_then(|project| project.folder_access), node.folder_access) {
        (Some(project), Some(node)) if project == node => project,
        (Some(_), Some(_)) => FolderAccessMode::FineGrained,
        (Some(one), None) | (None, Some(one)) => one,
        (None, None) => workspace,
    }
}

/// A folder sent with a project's work: its `path` and the machine it is
/// on (`node`), or any machine when `None`. Said as a bare path when it is
/// on any machine, so a record written before folders named their machine
/// reads the same and one that names none is written as it was; as
/// `{ "path", "node" }` when it names one.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SentFolder {
    pub path: String,
    pub node: Option<NodeId>,
}

impl SentFolder {
    /// A folder read on any machine.
    pub fn unbound(path: impl Into<String>) -> Self {
        Self { path: path.into(), node: None }
    }

    /// A folder read on `node` alone.
    pub fn on_node(path: impl Into<String>, node: NodeId) -> Self {
        Self { path: path.into(), node: Some(node) }
    }

    /// Whether a thread on `node` reads it: one on any machine everywhere,
    /// one bound only on its own.
    pub fn read_on(&self, node: &NodeId) -> bool {
        self.node.as_ref().is_none_or(|bound| bound == node)
    }
}

impl From<String> for SentFolder {
    fn from(path: String) -> Self {
        Self::unbound(path)
    }
}

impl From<&str> for SentFolder {
    fn from(path: &str) -> Self {
        Self::unbound(path)
    }
}

impl Serialize for SentFolder {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Bound<'a> {
            path: &'a str,
            node: &'a NodeId,
        }
        match &self.node {
            None => s.serialize_str(&self.path),
            Some(node) => Bound { path: &self.path, node }.serialize(s),
        }
    }
}

impl<'de> Deserialize<'de> for SentFolder {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Bound {
            path: String,
            #[serde(default)]
            node: Option<NodeId>,
        }
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Said {
            Path(String),
            Bound(Bound),
        }
        Ok(match Said::deserialize(d).map_err(|_| serde::de::Error::custom("a folder is a path, or `{ \"path\", \"node\" }` on one machine"))? {
            Said::Path(path) => Self::unbound(path),
            Said::Bound(Bound { path, node }) => Self { path, node },
        })
    }
}

// Said in a line: a path, or one with its machine, as the record reads it
// (`Deserialize` above). Small enough that every tool sending folders, and
// every tier's whole list, stays within its budget (`tool_budgets`).
impl JsonSchema for SentFolder {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        std::borrow::Cow::Borrowed("SentFolder")
    }
    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": ["string", "object"],
            "description": "A path, or {path, node} on one machine.",
        })
    }
}

/// Who decides when an action of a gated kind is about to be taken.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "by", rename_all = "snake_case")]
pub enum Decides {
    /// A member is asked. With no member named, any member may answer.
    Ask {
        #[serde(default)]
        member: Option<MemberId>,
    },
    /// The project's Hive decides.
    Hive,
    /// A standing approval covers it.
    Standing,
    /// A stronger check by a named role.
    Role { role: RoleId },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Gate {
    pub name: String,
    pub decides: Decides,
}

/// The four gates every project has.
pub const BUILT_IN_GATES: [&str; 4] = ["outside", "spends", "irreversible", "rules"];

pub fn default_gates() -> Vec<Gate> {
    BUILT_IN_GATES
        .iter()
        .map(|name| Gate {
            name: (*name).to_owned(),
            decides: Decides::Ask { member: None },
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ProjectSettings {
    /// For tasks, the threads that do the project's work: the ordered list
    /// of places, with a switch each. A discussion with no place of its
    /// own is placed by it too. Was `thread_places`, read still.
    #[serde(default, alias = "thread_places")]
    pub task_places: Vec<PlaceSwitch>,
    /// For jobs: the ordered list of places, with a switch each.
    #[serde(default)]
    pub job_places: Vec<PlaceSwitch>,
    /// The owner's placement rule, as text. Empty: the default rule
    /// (`DEFAULT_TASK_RULE`, `DEFAULT_JOB_RULE`) applies.
    #[serde(default)]
    pub placement_rule: String,
    #[serde(default)]
    pub job_box: JobBox,
    #[serde(default)]
    pub sent: Sent,
    /// Update preferences. Their shape is not designed yet.
    #[serde(default)]
    pub updates: Value,
    #[serde(default = "default_gates")]
    pub gates: Vec<Gate>,
    /// Stuck if silent for: minutes a running thread may make no progress
    /// before it is nudged, and if still quiet, called stuck. A role may
    /// set its own. Empty: the hub's own. Was `quiet_after`, read still.
    #[serde(default, alias = "quiet_after")]
    pub stuck_if_silent: Option<u32>,
    /// Hive check-in: every this many minutes the hub wakes the project's
    /// Hive, to place ready items and look over running work (an inactive
    /// project is passed over unless `hive_check_in_skip_when_inactive` is
    /// off). Empty: every [`DEFAULT_HIVE_HEARTBEAT_MINS`]; `0`: never.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hive_heartbeat_mins: Option<u32>,
    /// Hive check-in skips a project that is inactive: no open work, and
    /// no routine run, discussion or newly ready outcome since the last
    /// one. A daily Horizon check, or an open ask 12 hours unrefreshed,
    /// still wakes it. On unless turned off.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub hive_check_in_skip_when_inactive: bool,
    /// Whether what the project's threads do is remembered across them.
    #[serde(default)]
    pub memory: Memory,
    /// The repositories its work is in, each with the Git account that
    /// reaches it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub repos: Vec<RepoLink>,
    /// Whether the project notifies the member (*Can notify you*) and
    /// whether its agents may ping him (`project.set_notifications`).
    /// None: both on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notifications: Option<crate::notifications::ProjectNotificationPolicy>,
    /// Blanket approval for public `pill.link` card shares: the project's
    /// threads make a card a public link without asking each time
    /// (`card.set_public_links`). Off unless the member turns it on.
    #[serde(default, skip_serializing_if = "is_false")]
    pub allow_public_pill_links: bool,
    /// What the project's threads' file tools reach on the workspace's
    /// machines (`project.set_folder_access`, [`effective_folder_access`]).
    /// None: as each machine and the workspace say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder_access: Option<FolderAccessMode>,
    /// The machines this project is told apart on, each with its own mode,
    /// which wins over every other word: by machine, each once.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub folder_access_machines: Vec<ProjectMachineFolderAccess>,
}

/// The placement rule for tasks while the owner has written none.
pub const DEFAULT_TASK_RULE: &str = "Run each task where the files, tools, and access it needs live. When more than one enabled place fits, prefer a sandbox; otherwise pick the place with lighter load and available resources.";

/// The placement rule for jobs while the owner has written none.
pub const DEFAULT_JOB_RULE: &str = "Run heavy jobs on an enabled cloud sandbox when configured; otherwise run on the node running the work.";

impl ProjectSettings {
    /// The project's own folder access on `node`, when it is told apart
    /// there. One an older or hand-changed record names twice: the narrower.
    pub fn folder_access_on(&self, node: &NodeId) -> Option<FolderAccessMode> {
        let mut said = self.folder_access_machines.iter().filter(|own| &own.node == node).map(|own| own.mode);
        let first = said.next()?;
        Some(if said.any(|other| other != first) { FolderAccessMode::FineGrained } else { first })
    }

    /// The placement rule in force: the owner's, else the default for
    /// tasks and for jobs. Never empty.
    pub fn placement_rule_or_default(&self) -> String {
        let own = self.placement_rule.trim();
        if own.is_empty() {
            format!("Tasks: {DEFAULT_TASK_RULE}\nJobs: {DEFAULT_JOB_RULE}")
        } else {
            own.to_owned()
        }
    }

    /// The places for tasks, under the name they had before tasks and
    /// discussions were placed apart.
    pub fn thread_places(&self) -> &[PlaceSwitch] {
        &self.task_places
    }
}

/// The minutes a thread may stay silent before it is nudged: its role's
/// own, else its project's. Empty: the hub's own.
pub fn stuck_if_silent(project: Option<&Project>, role: Option<&Role>) -> Option<u32> {
    role.and_then(|role| role.stuck_if_silent)
        .or_else(|| project.and_then(|project| project.settings.stuck_if_silent))
}

/// The minutes a running turn may stay silent before the hub nudges it,
/// when neither its role nor its project sets one: the hub's own default
/// (`quiet_after_ms`), the same the client shows as the default.
pub const DEFAULT_STUCK_IF_SILENT_MINS: u32 = 30;

/// How often the hub checks in with a project's Hive, in minutes, when the
/// project sets none.
pub const DEFAULT_HIVE_HEARTBEAT_MINS: u32 = 10;

/// The shortest a Hive check-in may be set to, when it is on, in minutes.
pub const MIN_HIVE_HEARTBEAT_MINS: u32 = 5;

/// The longest a Hive check-in may be set to: a week, in minutes.
pub const MAX_HIVE_HEARTBEAT_MINS: u32 = 7 * 24 * 60;

/// How often the hub checks in with a project's Hive, in milliseconds: its
/// own setting, else every [`DEFAULT_HIVE_HEARTBEAT_MINS`]. None: off.
pub fn hive_heartbeat_ms(project: &Project) -> Option<Millis> {
    match project.settings.hive_heartbeat_mins.unwrap_or(DEFAULT_HIVE_HEARTBEAT_MINS) {
        0 => None,
        minutes => Some(Millis::from(minutes) * 60_000),
    }
}

/// A repository and its forge profile or Git account.
// A forge profile is `github`, `gitlab` or `forgejo`'s; a Git account is
// from before them, and once moved reaches it through its profile. A link
// kept before profiles names its account alone and reads as it was. Its
// words are short: every worker's tool list carries them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RepoLink {
    /// `owner/name` on the forge, or its address.
    pub repo: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git_account: Option<GitAccountId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<IntegrationProfileId>,
    /// Refuse a `branch_push` to this repository (any branch) when a commit
    /// of its own carries an AI trailer, author or committer. Off by default.
    ///
    /// A trailer is a `Co-authored-by:` (or similar) line naming an AI tool,
    /// or a "Generated with <tool>" footer.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_ai_attribution: bool,
}

/// A project's memory. Off, its transcripts are not indexed for recall, a
/// question to memory does not find its sessions, and its own threads get
/// no memory: the hub enforces all three, not the agent.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Memory {
    #[serde(default = "memory_on")]
    pub on: bool,
    /// On: indexed from this time; none, from the project's start. Off:
    /// none.
    #[serde(default)]
    pub since: Option<Millis>,
    /// Filtered out by default: a search of memory that names no project
    /// leaves this project's sessions out, everywhere but in the project
    /// itself. Naming it (or `all`) finds them. They are still indexed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub default_excluded: bool,
    /// What a search of memory from this project's threads looks in when
    /// it names no project. A default only, never a limit: a project named
    /// finds what the caller may reach.
    #[serde(default, skip_serializing_if = "MemoryInterests::is_all")]
    pub interests: MemoryInterests,
}

/// What a project's threads look in by default when they search memory.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MemoryInterests {
    /// `all` (the default), `only` the targets, or everything `except`
    /// them. The project itself is always looked in.
    #[serde(default)]
    pub mode: InterestMode,
    /// The projects named.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub projects: Vec<ProjectId>,
    /// Threads outside any project are one of the targets.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub projectless: bool,
}

impl Memory {
    /// From when the project's work is remembered: None while its memory
    /// is off, else the time it came on (0: from the start).
    pub fn remembered_from(&self) -> Option<Millis> {
        self.on.then(|| self.since.unwrap_or(0))
    }
}

impl MemoryInterests {
    pub fn is_all(&self) -> bool {
        self.mode == InterestMode::All
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum InterestMode {
    #[default]
    All,
    Only,
    Except,
}

fn memory_on() -> bool {
    true
}

impl Default for Memory {
    fn default() -> Self {
        Memory {
            on: true,
            since: None,
            default_excluded: false,
            interests: MemoryInterests::default(),
        }
    }
}

impl Default for ProjectSettings {
    fn default() -> Self {
        Self {
            task_places: Vec::new(),
            job_places: Vec::new(),
            placement_rule: String::new(),
            job_box: JobBox::default(),
            sent: Sent::default(),
            updates: Value::Null,
            gates: default_gates(),
            stuck_if_silent: None,
            hive_heartbeat_mins: None,
            hive_check_in_skip_when_inactive: true,
            memory: Memory::default(),
            repos: Vec::new(),
            notifications: None,
            allow_public_pill_links: false,
            folder_access: None,
            folder_access_machines: Vec::new(),
        }
    }
}

/// The most characters a project's description holds.
pub const PROJECT_DESCRIPTION_MAX: usize = 300;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Project {
    pub id: ProjectId,
    pub name: String,
    #[serde(default)]
    pub icon: Option<Icon>,
    /// What the project is for, in one line of at most
    /// [`PROJECT_DESCRIPTION_MAX`] characters (`project.set_description`):
    /// what the workspace's other threads are told of it. None: not said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub rank: Rank,
    pub state: ProjectState,
    /// Set while the project is paused or stopped.
    #[serde(default)]
    pub pause: Option<Pause>,
    #[serde(default)]
    pub settings: ProjectSettings,
    /// The compartment it belongs to, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compartment: Option<CompartmentId>,
    /// Where its threads run, unless a thread names its own. None: where
    /// the workspace's new runs start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<crate::targets::ExecTarget>,
    /// Where a member's new discussion with Hive starts unless its starter
    /// names another target (or asks for its tasks' with `anywhere`).
    /// None: where its tasks run (`target`, else the workspace's).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub discussion_target: Option<crate::targets::ExecTarget>,
    /// How its threads' Isolated VMs reach the network, unless a thread
    /// names its own (`project.set_vm_network`). It only narrows a node's
    /// default. None: the node's default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vm_network: Option<crate::vm::VmNetwork>,
    /// When the hub last checked in with its Hive (`project.hive_checked_in`),
    /// or began counting for it. Kept by the hub.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hive_beat_at: Option<Millis>,
    /// The hidden check-in the hub last opened with its Hive, so the one
    /// under way is found without reading the project's other threads.
    /// Kept by the hub.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub check_in: Option<ThreadId>,
    /// Ready work came while a check-in ran, or too soon after one, and no
    /// check-in was opened for it: the hub opens one as soon as it may.
    /// Kept by the hub.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[schemars(skip)]
    pub dispatch_pending: bool,
    /// The ready items the hub told the check-in it last opened
    /// (`check_in`) of (up to 256; the first 24 by name): none for one told
    /// no ready work. As that check-in's turn completes, only those still
    /// ready with room then are kept, and none after one that failed, was
    /// cut short or was shown as it ended; a role's `at_once` raised, or
    /// any other check-in opened, clears them. A slot freed
    /// with nothing ready but these wakes nobody: Hive saw them and left
    /// them. Kept by the hub.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub check_in_shown: Vec<ItemId>,
    /// What Hive carries from one check-in to the next: ready items it
    /// holds back (each with why and until what, for at most two periodic
    /// check-ins), what it committed to, and asks it waits on
    /// (`project.set_check_in_ledger`). Pruned by the hub as each periodic
    /// check-in opens.
    #[serde(default, skip_serializing_if = "CheckInLedger::is_empty")]
    #[schemars(skip)]
    pub check_in_ledger: CheckInLedger,
    /// How the last check-ins went, oldest first, at most
    /// [`CHECK_IN_SCORECARDS_KEPT`]. Kept by the hub.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub check_in_scorecards: Vec<CheckInScorecard>,
    /// The record's revision when the last periodic check-in opened: what
    /// changed since is the next one's delta. Kept by the hub.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub last_check_in_rev: Option<Revision>,
    /// When the last periodic check-in opened: routine and discussion
    /// activity since then wakes the next one, even past a beat that only
    /// coalesced into a check-in still under way. Kept by the hub.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub last_check_in_at: Option<Millis>,
    /// When a periodic check-in last opened with a Horizon check (or the
    /// first one opened, seeding it): the next is due 4 hours on in an
    /// active project, and a quiet one with open outcomes or commitments is
    /// woken for one a day on. Kept by the hub.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub last_horizon_check_at: Option<Millis>,
    /// The last periodic check-in the hub opened that has not completed a
    /// turn yet, and the delta baseline it opened with: while its turn
    /// failed, the next periodic check-in retries it (holds and stalled
    /// claims are not counted down again, the delta still runs from that
    /// baseline). Cleared once a periodic check-in completes. Kept by the hub.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub periodic_pending: Option<PendingPeriodic>,
    /// The discussions the last periodic check-in named while work of
    /// theirs was still under way (a lead waiting on its helpers), so it was
    /// told not to read them yet, or had no room to name: the next one names
    /// them again, however long ago a member wrote there, until one names
    /// each settled. Kept by the hub, never told to a thread.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub check_in_at_work: Vec<ThreadId>,
    /// When a periodic check-in last named each open ask to refresh (over
    /// 12 hours old: still true, or withdrawn or changed): none is named
    /// again until 12 hours on. Only asks still open, the member's and not
    /// held, pruned as each periodic check-in opens. Kept by the hub, never
    /// told to a thread.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[schemars(skip)]
    pub check_in_ask_refreshed_at: BTreeMap<AskId, Millis>,
    /// When a periodic check-in last named every ask then due a refresh: a
    /// quiet project is not woken for one due since until 12 hours on, so
    /// asks raised apart wake it once. None while some due had no room to
    /// be named: the next beat names them. A failed check-in's asks wake it
    /// whatever this says. Kept by the hub, never told to a thread.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub check_in_ask_refresh_at: Option<Millis>,
    /// How the hub runs the project's check-ins and dispatch: lane WIP
    /// limits, the most it starts at once, the idle-claim nudge and
    /// reclaim, stale items and micro check-ins
    /// (`project.set_check_in_policy`). Left out: every default.
    #[serde(default, skip_serializing_if = "CheckInPolicy::is_default")]
    pub check_in_policy: CheckInPolicy,
    /// When the project's last sandbox jobs failed, oldest first, at most
    /// [`SANDBOX_FAILURES_KEPT`]: repeated failures open a micro check-in.
    /// Kept by the hub.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub recent_sandbox_failures: Vec<Millis>,
    /// What the hub's event-triggered micro check-ins have seen and when
    /// each last fired. Kept by the hub.
    #[serde(default, skip_serializing_if = "MicroCheckInMarks::is_empty")]
    #[schemars(skip)]
    pub micro_check_in_marks: MicroCheckInMarks,
    /// Its "Project setup" discussion, made with it (`project.create`):
    /// where Hive asks what it needs to set the project up.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup_thread: Option<ThreadId>,
    pub rev: Revision,
    pub created_rev: Revision,
}

/// The most lanes a project's policy limits.
pub const LANE_LIMITS_MOST: usize = 32;
/// The most lanes an item is in.
pub const ITEM_LANES_MOST: usize = 8;
/// The longest a lane's name may be, in characters.
pub const LANE_CHARS_MOST: usize = 48;
/// The most scope tags (`touches`) an item names.
pub const ITEM_TOUCHES_MOST: usize = 32;
/// The longest a scope tag may be, in characters.
pub const TOUCH_CHARS_MOST: usize = 160;
/// How many sandbox job failures a project keeps.
pub const SANDBOX_FAILURES_KEPT: usize = 10;
/// How many recent closes a project's micro check-in marks keep.
pub const MICRO_CLOSES_KEPT: usize = 16;
/// An idle claim is nudged after this long when the policy names nothing.
pub const DEFAULT_NUDGE_IDLE_MINS: u32 = 240;
/// An idle claim is reclaimed after this long when the policy names nothing.
pub const DEFAULT_RECLAIM_IDLE_MINS: u32 = 1440;
/// An idle claim is reclaimed after this many periodic check-ins stalled,
/// when the policy names nothing.
pub const DEFAULT_RECLAIM_AFTER_CHECK_INS: u32 = 2;
/// A claim whose thread's last turn failed (and that runs nothing now) is
/// reclaimed this long after that failure, when the policy names nothing.
pub const DEFAULT_FAILED_RECLAIM_MINS: u32 = 30;
/// An open, unclaimed item untouched this many days is stale, when the
/// policy names nothing.
pub const DEFAULT_STALE_ITEM_DAYS: u32 = 30;
/// How long after a check-in an event may open another, in seconds, when
/// the policy names nothing: a burst within it drains in one check-in.
pub const DEFAULT_EVENT_COALESCE_SECS: u32 = 180;
/// The least that window may be, and what `0` leaves of it.
pub const EVENT_COALESCE_SECS_LEAST: u32 = 30;
/// The most that window may be.
pub const EVENT_COALESCE_SECS_MOST: u32 = 600;
/// After [`EMPTY_MICRO_CHECK_INS_MOST`] event check-ins in a row that
/// placed nothing, none opens for this many minutes, when the policy names
/// nothing.
pub const DEFAULT_EMPTY_MICRO_BACKOFF_MINS: u32 = 15;
/// The least minutes that backoff may be, `0` (off) aside.
pub const EMPTY_MICRO_BACKOFF_MINS_LEAST: u32 = 5;
/// The most minutes that backoff may be.
pub const EMPTY_MICRO_BACKOFF_MINS_MOST: u32 = 60;
/// How many event check-ins in a row that placed nothing start the backoff.
pub const EMPTY_MICRO_CHECK_INS_MOST: u32 = 2;
/// The most items each list of a project's micro check-in marks keeps: the
/// ready ones left by event check-ins that placed nothing, among others.
pub const MICRO_LEFT_KEPT: usize = 256;

fn is_false(b: &bool) -> bool {
    !*b
}

fn is_true(b: &bool) -> bool {
    *b
}

/// Which changes wake an idle thread as stale work.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum StaleIdleWakeMode {
    // Only one that overlaps its work: the same deliverable, a file it works
    // on or an item it holds. One on the same topic is told next turn.
    #[default]
    OverlapOnly,
    // One on the same topic too.
    All,
}

impl StaleIdleWakeMode {
    fn is_default(&self) -> bool {
        *self == StaleIdleWakeMode::default()
    }
}

/// How the hub runs a project's check-ins and dispatch. Every field left
/// out is its default; `0` turns a timer off. Fields it no longer knows are
/// read and dropped (never `deny_unknown_fields`), so older rows still load.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CheckInPolicy {
    /// Lane -> the most claimed items in it at once (at least 1).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub lane_limits: BTreeMap<String, u32>,
    /// Minutes idle before a claim's thread is nudged once: default 240.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nudge_idle_mins: Option<u32>,
    /// Minutes idle before a claim is reclaimed: default 1440.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reclaim_idle_mins: Option<u32>,
    /// Periodic check-ins a claim may stay stalled through before it is
    /// reclaimed: default 2.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reclaim_after_check_ins: Option<u32>,
    /// Days untouched before an open, unclaimed item is stale: default 30.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stale_item_days: Option<u32>,
    /// Whether events (a burst of closes, freed capacity, failing sandbox
    /// jobs, a new ask for Hive) open a focused micro check-in: default on.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub micro_check_ins: bool,
    /// Minutes after its thread's last turn failed before a claim whose
    /// thread runs nothing is reclaimed, past the idle timers: default 30.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed_reclaim_mins: Option<u32>,
    /// Whether a shared change (a rule, a decision, a wiki page or
    /// deliverable) that bears on this project's open threads steers,
    /// wakes or tells them of it as stale work: default on.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub reactive_stale_work: bool,
    /// Roles whose threads and items never hold other work back by paths:
    /// a thread in one of them (its own role; a helper it starts never
    /// takes this from it, as it may write) has its focus paths left out of
    /// path overlaps, and its claimed items' paths and touches too, while
    /// no helper that writes (not archived, not exempt itself) is at work
    /// under it; nor is an item about to start in one held back by paths.
    /// A claimed item is weighed by the thread holding it, never by the
    /// role it is held for. A helper is at work while running or queued,
    /// or while `warm` or `asleep` with background work held, a wait on a
    /// peer or on its own helpers, a queued turn (not one put back after a
    /// failed turn), a job queued or running, a pending wake, a blocking ask
    /// of its own open, a question of its own still open at a peer, a live
    /// board schedule of its own, or a board watch of its own (each brings
    /// it back to write again); an idle, `parked` or archived helper holds
    /// nothing, though helpers under an idle or exempt one (not archived)
    /// are still looked at. Only one the project's work sees counts (never
    /// across a sealed wall). Named overlaps and lane limits still apply. A
    /// read-only role is always so, listed or not, and so are the helpers
    /// under its threads.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub path_conflict_exempt_roles: Vec<RoleId>,
    /// Seconds after a check-in before an event may open another, so a
    /// burst drains in one: default 180; `0` leaves the least, 30.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event_coalesce_secs: Option<u32>,
    /// Whether an item's event goes to the live Hive thread that owns the
    /// item (holding its claim, or the last to claim or file it) rather
    /// than opening a fresh check-in: default on. Never to a member's own
    /// discussion.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub route_item_events_to_owner: bool,
    /// Which changes wake an idle thread as stale work: default
    /// `overlap_only`.
    #[serde(default, skip_serializing_if = "StaleIdleWakeMode::is_default")]
    pub stale_work_idle_wakes: StaleIdleWakeMode,
    /// Minutes no event check-in opens after two in a row placed nothing:
    /// default 15; `0`, never held back. Asks for Hive always come through,
    /// and new ready work ends it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub empty_micro_backoff_mins: Option<u32>,
}

impl Default for CheckInPolicy {
    fn default() -> Self {
        CheckInPolicy {
            lane_limits: BTreeMap::new(),
            nudge_idle_mins: None,
            reclaim_idle_mins: None,
            reclaim_after_check_ins: None,
            stale_item_days: None,
            micro_check_ins: true,
            failed_reclaim_mins: None,
            reactive_stale_work: true,
            path_conflict_exempt_roles: Vec::new(),
            event_coalesce_secs: None,
            route_item_events_to_owner: true,
            stale_work_idle_wakes: StaleIdleWakeMode::default(),
            empty_micro_backoff_mins: None,
        }
    }
}

impl CheckInPolicy {
    /// Every field its default.
    pub fn is_default(&self) -> bool {
        *self == CheckInPolicy::default()
    }
    /// Minutes idle before a nudge; 0: never.
    pub fn nudge_mins(&self) -> u32 {
        self.nudge_idle_mins.unwrap_or(DEFAULT_NUDGE_IDLE_MINS)
    }
    /// Minutes idle before a reclaim; 0: never by time.
    pub fn reclaim_mins(&self) -> u32 {
        self.reclaim_idle_mins.unwrap_or(DEFAULT_RECLAIM_IDLE_MINS)
    }
    /// Stalled periodic check-ins before a reclaim; 0: never by count.
    pub fn reclaim_check_ins(&self) -> u32 {
        self.reclaim_after_check_ins.unwrap_or(DEFAULT_RECLAIM_AFTER_CHECK_INS)
    }
    /// Days before an item is stale; 0: never.
    pub fn stale_days(&self) -> u32 {
        self.stale_item_days.unwrap_or(DEFAULT_STALE_ITEM_DAYS)
    }
    /// Minutes after a claim's thread failed before it is reclaimed; 0:
    /// never by failure (the idle timers still apply).
    pub fn failed_reclaim_mins(&self) -> u32 {
        self.failed_reclaim_mins.unwrap_or(DEFAULT_FAILED_RECLAIM_MINS)
    }
    /// How long after a check-in an event may open another, never under
    /// [`EVENT_COALESCE_SECS_LEAST`].
    pub fn event_coalesce_ms(&self) -> Millis {
        let secs = self.event_coalesce_secs.unwrap_or(DEFAULT_EVENT_COALESCE_SECS);
        Millis::from(secs.clamp(EVENT_COALESCE_SECS_LEAST, EVENT_COALESCE_SECS_MOST)) * 1_000
    }
    /// How long event check-ins are held back once enough in a row placed
    /// nothing; none: never.
    pub fn empty_micro_backoff_ms(&self) -> Option<Millis> {
        match self.empty_micro_backoff_mins.unwrap_or(DEFAULT_EMPTY_MICRO_BACKOFF_MINS) {
            0 => None,
            mins => Some(Millis::from(mins) * 60_000),
        }
    }
}

/// A periodic check-in opened and not yet completed ([`Project::periodic_pending`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PendingPeriodic {
    /// The check-in's thread.
    pub thread: ThreadId,
    /// The revision its digest's delta ran from (none: it had no delta).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<Revision>,
    /// The timestamp its digest's delta ran from (none: it had no prior periodic check-in).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since_at: Option<Millis>,
    /// Its turn failed: the next periodic check-in retries it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub failed: bool,
    /// It opened with a Horizon check: a retry says it again, without
    /// stamping the project's `last_horizon_check_at` twice.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub horizon_due: bool,
    /// What that Horizon check counted from (the previous one, else the
    /// last check-in or beat).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub horizon_since: Option<Millis>,
    /// The project's [`Project::check_in_at_work`] it opened with: a retry
    /// names those again too, as Hive never saw them settled.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub at_work: Vec<ThreadId>,
    /// The asks it named to refresh ([`Project::check_in_ask_refreshed_at`]):
    /// a retry names those again, as Hive never took them in.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub asks_to_refresh: Vec<AskId>,
}

/// What the hub's micro check-ins remember of a project.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MicroCheckInMarks {
    /// Items closed lately, oldest first, at most [`MICRO_CLOSES_KEPT`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recent_closes: Vec<ClosedLately>,
    /// Each trigger's (and key's) last micro check-in.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub last_fired: BTreeMap<String, Millis>,
    /// The check-in an event last opened or was told to, until its turn is
    /// scored: whether it placed anything counts below.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opened: Option<ThreadId>,
    /// How many event check-ins in a row completed placing nothing.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub empty_in_a_row: u32,
    /// When the last of them ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub empty_at: Option<Millis>,
    /// The ready items those were shown and left, none held in the ledger,
    /// at most [`MICRO_LEFT_KEPT`]: one ready that is not among them is new,
    /// and ends the backoff.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub left: Vec<ItemId>,
    /// The ready items a micro digest told `opened` names, where it was not
    /// shown all that is ready (`Project::check_in_shown`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub named: Vec<ItemId>,
    /// Items the ledger holds whose wait came since the last check-in, at
    /// most [`MICRO_LEFT_KEPT`]: the next opens for them all the same, once.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub readied: Vec<ItemId>,
}

impl MicroCheckInMarks {
    /// Nothing remembered.
    pub fn is_empty(&self) -> bool {
        *self == MicroCheckInMarks::default()
    }

    /// Hive placed work, or new work came: the empty check-ins counted so
    /// far count no more. Whether that changed anything.
    pub fn placed(&mut self) -> bool {
        if self.empty_in_a_row == 0 && self.empty_at.is_none() && self.left.is_empty() {
            return false;
        }
        (self.empty_in_a_row, self.empty_at) = (0, None);
        self.left.clear();
        true
    }
}

/// An item closed lately, for the burst a micro check-in watches for.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ClosedLately {
    pub item: ItemId,
    pub at: Millis,
}

/// The most holds a project's check-in ledger keeps.
pub const CHECK_IN_HOLDS_MOST: usize = 32;
/// The most commitments a project's check-in ledger keeps.
pub const CHECK_IN_COMMITMENTS_MOST: usize = 16;
/// The most tracked asks a project's check-in ledger keeps.
pub const CHECK_IN_PENDING_ASKS_MOST: usize = 16;
/// The longest a hold's reason or recheck condition may be, in characters.
pub const CHECK_IN_HOLD_WORDS_MOST: usize = 240;
/// The longest a commitment may be, in characters.
pub const CHECK_IN_COMMITMENT_MOST: usize = 200;
/// The longest a tracked ask's note may be, in characters.
pub const CHECK_IN_ASK_NOTE_MOST: usize = 160;
/// How many periodic check-ins a hold lasts unless renewed with new words.
pub const CHECK_IN_HOLD_CHECK_INS: u8 = 2;
/// How many check-in scorecards a project keeps.
pub const CHECK_IN_SCORECARDS_KEPT: usize = 10;
/// The most active efficiency marks (investigating, proposed or applied)
/// a project's check-in ledger keeps.
pub const CHECK_IN_EFFICIENCY_MARKS_MOST: usize = 16;
/// The most declined efficiency marks it keeps, apart from the active
/// ones: past this, the one declined longest ago goes.
pub const CHECK_IN_DECLINED_MARKS_MOST: usize = 32;
/// The longest an efficiency mark's key may be, in characters.
pub const CHECK_IN_EFFICIENCY_KEY_MOST: usize = 48;
/// The longest an efficiency mark's note may be, in characters.
pub const CHECK_IN_EFFICIENCY_NOTE_MOST: usize = 120;

/// What Hive carries between a project's check-ins.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CheckInLedger {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holds: Vec<CheckInHold>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub commitments: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending_asks: Vec<CheckInPendingAsk>,
    /// The speed, throughput or token bottlenecks Hive is diagnosing, has
    /// proposed, applied, or had declined: so a fresh check-in never
    /// diagnoses one twice nor raises a declined idea again. At most
    /// [`CHECK_IN_EFFICIENCY_MARKS_MOST`] active and
    /// [`CHECK_IN_DECLINED_MARKS_MOST`] declined.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub efficiency_marks: Vec<CheckInEfficiencyMark>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<Millis>,
}

impl CheckInLedger {
    /// Nothing held, committed, tracked or marked, and never written.
    pub fn is_empty(&self) -> bool {
        self.holds.is_empty() && self.commitments.is_empty() && self.pending_asks.is_empty() && self.efficiency_marks.is_empty() && self.updated_at.is_none()
    }
}

// Where an efficiency mark stands. Neither it nor its variants carry doc
// comments: a plain `enum` in `project.set_check_in_ledger`'s schema,
// never a described one or a `oneOf` of described constants.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum CheckInEfficiencyStatus {
    Investigating,
    Proposed,
    Declined,
    Applied,
}

impl CheckInEfficiencyStatus {
    /// How long a mark in this status lasts once set, in ms: a day while
    /// investigated, three once proposed, a week once applied; none (it
    /// never expires) for a declined idea.
    pub fn lasts_ms(self) -> Option<Millis> {
        const HOUR: Millis = 60 * 60 * 1000;
        match self {
            CheckInEfficiencyStatus::Investigating => Some(24 * HOUR),
            CheckInEfficiencyStatus::Proposed => Some(72 * HOUR),
            CheckInEfficiencyStatus::Applied => Some(7 * 24 * HOUR),
            CheckInEfficiencyStatus::Declined => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            CheckInEfficiencyStatus::Investigating => "investigating",
            CheckInEfficiencyStatus::Proposed => "proposed",
            CheckInEfficiencyStatus::Declined => "declined",
            CheckInEfficiencyStatus::Applied => "applied",
        }
    }
}

/// A bottleneck Hive marked in its ledger, by a key of its own choosing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CheckInEfficiencyMark {
    /// `[a-z0-9._/-]`, at most [`CHECK_IN_EFFICIENCY_KEY_MOST`] characters.
    pub key: String,
    pub status: CheckInEfficiencyStatus,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// When it expires; none: never (a declined idea, kept until cleared
    /// or pushed out by newer declined ones).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<Millis>,
    pub updated_at: Millis,
}

/// A ready item Hive holds back: why, and what would release it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CheckInHold {
    pub item: ItemId,
    pub reason: String,
    pub recheck_condition: String,
    /// Periodic check-ins it still lasts: 2, then 1, then it expires. With
    /// the periodic check-in off, each counts [`DEFAULT_HIVE_HEARTBEAT_MINS`]
    /// from `updated_at` instead.
    pub remaining_check_ins: u8,
    pub updated_at: Millis,
    /// An item of the project whose close ends the hold at once: the item
    /// is shown again (or started by the hub) without waiting for a
    /// check-in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_item: Option<ItemId>,
}

/// An ask Hive waits on across check-ins.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CheckInPendingAsk {
    pub ask: AskId,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    pub recorded_at: Millis,
}

/// How one check-in turn went, recorded by the hub as it ended.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CheckInScorecard {
    pub thread: ThreadId,
    /// When the turn ended.
    pub at: Millis,
    pub duration_ms: u64,
    pub tool_calls: u32,
    pub read_calls: u32,
    /// Free slots across the project's bounded roles, Hive aside.
    pub free_slots_before: u32,
    pub free_slots_after: u32,
    pub dispatches: u32,
    pub reclaims: u32,
    pub closes: u32,
    pub asks_raised: u32,
    /// `completed`, `failed` or `interrupted`.
    pub outcome: String,
    /// Ready unclaimed items left waiting on a conflict or an active ledger
    /// hold when the check-in ended. None on a card scored before it was
    /// counted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ready_waiting_after: Option<u32>,
    /// Actionable (placeable) ready unclaimed items left unplaced when the
    /// check-in ended. None on a card scored before it was counted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ready_actionable_after: Option<u32>,
}

// ------------------------------------------------------------------ outcome

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OutcomeState {
    Open,
    Later,
    Done,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Statement {
    pub text: String,
    pub by: Actor,
    pub at: Millis,
}

/// An outcome. One with a parent is a part.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Outcome {
    pub id: OutcomeId,
    pub project: ProjectId,
    #[serde(default)]
    pub parent: Option<OutcomeId>,
    pub title: String,
    pub rank: Rank,
    pub state: OutcomeState,
    /// When a `later` outcome comes back.
    #[serde(default)]
    pub wake: Option<Millis>,
    #[serde(default)]
    pub statement: Option<Statement>,
    /// True once the last open item under it has closed and nobody has
    /// closed the outcome yet.
    #[serde(default)]
    pub offered: bool,
    /// The Hive thread recorded as keeping it: metadata since HM-1, which
    /// routes nothing. No outcome is given one any more (what happens
    /// under it is told to a hidden check-in of its project's Hive); one
    /// recorded before still reads, is handed over by `outcome.hand_over`,
    /// and is forgotten when its thread is archived or removed. A part has
    /// none of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keeper: Option<ThreadId>,
    /// The playbook it started from, if any. Each change made to its plan
    /// after is an `outcome.plan_changed` event on it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playbook: Option<PlaybookId>,
    pub rev: Revision,
    pub created_rev: Revision,
}

/// An outcome's counts. Derived by the hub; a caller never stores them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Counts {
    pub open: u32,
    pub you: u32,
    pub moving: u32,
    pub waiting: u32,
    pub stuck: u32,
    pub closed: u32,
    pub later: u32,
    pub dropped: u32,
}

// --------------------------------------------------------------------- item

/// Who holds an item.
//
// Exactly one at any revision.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Holder {
    /// On you, never notified: `ask_raise` instead.
    Member {
        member: MemberId,
    },
    /// A person or body outside Pill.
    Outside {
        who: String,
    },
    /// An agent: its role (none: any).
    //
    // The thread that takes it is in the item's `claim`.
    Agent {
        #[serde(default)]
        role: Option<RoleId>,
    },
    /// A system that will report by itself.
    System {
        name: String,
    },
    /// Nobody until a time.
    Time {
        until: Millis,
    },
    None,
}

/// How a [`Holder`] is said in words, for an error.
pub const HOLDER_WORDS: &str = "`agent` (any role), `rol_...` (an agent of that role), `mem_...`, `none`, `outside:<who>`, `system:<name>` or `time:<ms>`";

/// A holder said in words ([`HOLDER_WORDS`]), as `item_file` and `item_hold`
/// take it beside the object it is stored and answered as.
impl std::str::FromStr for Holder {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let text = text.trim();
        let named = |rest: &str| match rest.trim() {
            "" => Err(format!("`{}` names nobody: a holder is {HOLDER_WORDS}", clipped_echo(text))),
            name => Ok(name.to_owned()),
        };
        match text.split_once(':') {
            Some(("outside", who)) => return Ok(Holder::Outside { who: named(who)? }),
            Some(("system", name)) => return Ok(Holder::System { name: named(name)? }),
            Some(("time", until)) => return until.trim().parse::<Millis>().map(|until| Holder::Time { until }).map_err(|_| format!("`{}` is no time: say `time:<ms>`, in ms since 1970", clipped_echo(text))),
            _ => {}
        }
        match text {
            "agent" => Ok(Holder::Agent { role: None }),
            "none" => Ok(Holder::None),
            _ if text.starts_with(RoleId::PREFIX) => RoleId::parse(text).map(|role| Holder::Agent { role: Some(role) }).map_err(|e| e.to_string()),
            _ if text.starts_with(MemberId::PREFIX) => MemberId::parse(text).map(|member| Holder::Member { member }).map_err(|e| e.to_string()),
            _ => Err(format!("`{}` is no holder: say {HOLDER_WORDS}", clipped_echo(text))),
        }
    }
}

impl Holder {
    pub fn kind(&self) -> &'static str {
        match self {
            Holder::Member { .. } => "member",
            Holder::Outside { .. } => "outside",
            Holder::Agent { .. } => "agent",
            Holder::System { .. } => "system",
            Holder::Time { .. } => "time",
            Holder::None => "none",
        }
    }
}

/// What proves an item done.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ClosesOn {
    /// An ask is answered. With no ask named, any ask raised on the item.
    Answer {
        #[serde(default)]
        ask: Option<AskId>,
    },
    /// An event with this name is reported for a thing the item is about.
    Event { pattern: String },
    /// A named check is reported as passed, optionally for one version.
    Check {
        name: String,
        #[serde(default)]
        version: Option<String>,
    },
    /// The holder says so, with a note.
    Manual,
}

/// How a [`ClosesOn`] is said in words, for an error.
pub const CLOSES_ON_WORDS: &str = "`manual`, `answer`, `ask_...` (that ask's answer), `event:<pattern>` or `check:<name>`";

/// What proves an item done said in words ([`CLOSES_ON_WORDS`]), as
/// `item_file` takes it beside the object it is stored and answered as.
impl std::str::FromStr for ClosesOn {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let text = text.trim();
        match text.split_once(':') {
            Some(("event", pattern)) if !pattern.trim().is_empty() => return Ok(ClosesOn::Event { pattern: pattern.trim().to_owned() }),
            Some(("check", name)) if !name.trim().is_empty() => return Ok(ClosesOn::Check { name: name.trim().to_owned(), version: None }),
            _ => {}
        }
        match text {
            "manual" => Ok(ClosesOn::Manual),
            "answer" => Ok(ClosesOn::Answer { ask: None }),
            _ if text.starts_with(AskId::PREFIX) => AskId::parse(text).map(|ask| ClosesOn::Answer { ask: Some(ask) }).map_err(|e| e.to_string()),
            _ => Err(format!("`{}` proves nothing done: say {CLOSES_ON_WORDS}", clipped_echo(text))),
        }
    }
}

/// The kinds of proof an item can close on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ClosesOnKind {
    Answer,
    Event,
    Check,
    Manual,
}

impl ClosesOnKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            ClosesOnKind::Answer => "answer",
            ClosesOnKind::Event => "event",
            ClosesOnKind::Check => "check",
            ClosesOnKind::Manual => "manual",
        }
    }
}

impl ClosesOn {
    pub fn kind(&self) -> ClosesOnKind {
        match self {
            ClosesOn::Answer { .. } => ClosesOnKind::Answer,
            ClosesOn::Event { .. } => ClosesOnKind::Event,
            ClosesOn::Check { .. } => ClosesOnKind::Check,
            ClosesOn::Manual => ClosesOnKind::Manual,
        }
    }
}

/// Something with a limit on how much may run or be held at once.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Capacity {
    Place {
        place: PlaceId,
    },
    /// A role's `at_once`.
    Role {
        role: RoleId,
    },
    /// A model that is not up.
    Model {
        model: String,
    },
    Resource {
        resource: ResourceId,
    },
    /// Cloud sandboxes awake at once: a provider's limit (`provider`), or
    /// the limit across them all (none). The hub's alone to wait on, so no
    /// tool is offered it.
    ///
    /// Rollback: `Capacity` has no `#[serde(other)]` fallback, so a build
    /// from before this variant cannot read a queue entry that waits on it
    /// (its row fails to parse, and the queue's list with it). Rolling a hub
    /// back past it needs those waits drained first: clear the limits, and
    /// each is let in, or take them out of the queue.
    #[schemars(skip)]
    Sandbox {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        provider: Option<SandboxProviderId>,
    },
    /// An account that serves only a member's own turns is the only one
    /// for the model, and this turn is not one of them.
    Account {
        account: String,
    },
    /// No place, or no account of its model, covers the work's project or
    /// compartment.
    Reach {
        needs: ReachNeeds,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project: Option<ProjectId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        compartment: Option<CompartmentId>,
    },
}

/// What a thread waits to be reached by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ReachNeeds {
    Place,
    Account,
}

impl ReachNeeds {
    pub fn as_str(self) -> &'static str {
        match self {
            ReachNeeds::Place => "place",
            ReachNeeds::Account => "account",
        }
    }
}

impl Capacity {
    /// A stable text form, used as a key.
    pub fn key(&self) -> String {
        match self {
            Capacity::Place { place } => format!("place:{place}"),
            Capacity::Role { role } => format!("role:{role}"),
            Capacity::Model { model } => format!("model:{model}"),
            Capacity::Resource { resource } => format!("resource:{resource}"),
            Capacity::Sandbox { provider: Some(provider) } => format!("sandbox:{provider}"),
            Capacity::Sandbox { provider: None } => "sandbox".to_owned(),
            Capacity::Account { account } => format!("account:{account}"),
            Capacity::Reach {
                needs,
                project,
                compartment,
            } => match (compartment, project) {
                (Some(c), _) => format!("reach:{}:compartment:{c}", needs.as_str()),
                (None, Some(p)) => format!("reach:{}:project:{p}", needs.as_str()),
                (None, None) => format!("reach:{}:outside", needs.as_str()),
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WaitOn {
    Time {
        at: Millis,
    },
    // An event by its exact name, such as `ask.answered` and
    // `ask.answered:<ask>`: see `docs/record.md`, "An ask is answered". A
    // plain comment, not a doc comment: a doc becomes the tools' schema text.
    Event {
        pattern: String,
    },
    Item {
        item: ItemId,
    },
    Capacity {
        of: Capacity,
    },
    Hold {
        hold: HoldId,
    },
    /// A place, connection or account the work needs. It stands: open whenever
    /// that is down.
    Needs {
        of: Needs,
    },
}

/// How a [`WaitOn`] is said in words, for an error.
pub const WAIT_ON_WORDS: &str = "`itm_...` (that item's close), `hld_...`, `event:<pattern>` or `time:<ms>`";

/// What a wait is on said in words ([`WAIT_ON_WORDS`]), as `item_file`'s
/// `waits_on` takes one beside the object; capacity and health are said as
/// objects alone.
impl std::str::FromStr for WaitOn {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let text = text.trim();
        match text.split_once(':') {
            Some(("event", pattern)) if !pattern.trim().is_empty() => return Ok(WaitOn::Event { pattern: pattern.trim().to_owned() }),
            Some(("time", at)) => return at.trim().parse::<Millis>().map(|at| WaitOn::Time { at }).map_err(|_| format!("`{}` is no time: say `time:<ms>`, in ms since 1970", clipped_echo(text))),
            _ => {}
        }
        match text {
            _ if text.starts_with(ItemId::PREFIX) => ItemId::parse(text).map(|item| WaitOn::Item { item }).map_err(|e| e.to_string()),
            _ if text.starts_with(HoldId::PREFIX) => HoldId::parse(text).map(|hold| WaitOn::Hold { hold }).map_err(|e| e.to_string()),
            _ => Err(format!("`{}` is nothing to wait on: say {WAIT_ON_WORDS}, or `{{\"on\": ...}}` as `item_wait` takes it", clipped_echo(text))),
        }
    }
}

/// A place, an account or a connection of any kind; the hub checks its health.
#[derive(
    Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Needs {
    /// Up when it is reachable.
    Place {
        place: PlaceId,
    },
    /// Up when it is signed in and usable.
    Account {
        account: String,
    },
    /// Up when its health is good or degraded.
    Connection {
        connection: ConnectionId,
    },
    GitAccount {
        git_account: GitAccountId,
    },
    Channel {
        channel: String,
    },
    Provider {
        provider: String,
    },
}

impl Needs {
    /// A stable text form, used as a key and as a health row's id.
    pub fn key(&self) -> String {
        match self {
            Needs::Place { place } => format!("place:{place}"),
            Needs::Account { account } => format!("account:{account}"),
            Needs::Connection { connection } => format!("connection:{connection}"),
            Needs::GitAccount { git_account } => format!("git_account:{git_account}"),
            Needs::Channel { channel } => format!("channel:{channel}"),
            Needs::Provider { provider } => format!("provider:{provider}"),
        }
    }
    /// How a screen groups the work waiting on it: `place`, `account` or
    /// `connection`.
    pub fn group(&self) -> &'static str {
        match self {
            Needs::Place { .. } => "place",
            Needs::Account { .. } => "account",
            _ => "connection",
        }
    }
    /// The row it names.
    pub fn row(&self) -> RowRef {
        let (kind, id) = match self {
            Needs::Place { place } => (RowKind::Place, place.to_string()),
            Needs::Account { account } => (RowKind::Account, account.clone()),
            Needs::Connection { connection } => (RowKind::Connection, connection.to_string()),
            Needs::GitAccount { git_account } => (RowKind::GitAccount, git_account.to_string()),
            Needs::Channel { channel } => (RowKind::Channel, channel.clone()),
            Needs::Provider { provider } => (RowKind::Provider, provider.clone()),
        };
        RowRef { kind, id }
    }
}

/// How something work can need is doing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HealthState {
    #[default]
    Good,
    /// It works, slowly or in part. It blocks nothing, but shows.
    Degraded,
    Down,
    SignedOut,
}

impl HealthState {
    pub fn as_str(self) -> &'static str {
        match self {
            HealthState::Good => "good",
            HealthState::Degraded => "degraded",
            HealthState::Down => "down",
            HealthState::SignedOut => "signed_out",
        }
    }
    /// Whether work that needs it waits.
    pub fn blocks(self) -> bool {
        matches!(self, HealthState::Down | HealthState::SignedOut)
    }
}

/// The health of a place, an account or a connection, as the hub last
/// found it. Keyed by what it is the health of. With no row, it is good.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Health {
    pub of: Needs,
    pub state: HealthState,
    #[serde(default)]
    pub reason: String,
    /// Since when it is in this state.
    pub since: Millis,
    /// Good checks in a row while it still blocks: it recovers on the
    /// second, so a flapping connection does not release and block work
    /// every minute.
    #[serde(default)]
    pub good_in_a_row: u8,
    /// When it was last checked: every check moves it, an unchanged one
    /// too (which writes the row and no event).
    pub checked_at: Millis,
    /// When the hub means to check it next, if it said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_check_at: Option<Millis>,
    /// Its changes of state, oldest first: those of the last day, and the
    /// one before them, so each hour's worst state can be told
    /// ([`Health::hours`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changes: Vec<HealthChange>,
    /// A plugin's plan with its provider and what it allows, as its last
    /// `health` said (`PluginTier`). Kept when a later check says none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tier: Option<crate::tier::PluginTier>,
    /// What kind of trouble its last check named, where a channel's plugin
    /// said (`auth_failed`, `rate_limited`, ...).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_kind: Option<String>,
    pub rev: Revision,
    pub created_rev: Revision,
}

/// A state a thing's health took, and when.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HealthChange {
    pub at: Millis,
    pub state: HealthState,
}

/// A day of health, in hours.
pub const HEALTH_DAY: Millis = 24 * HEALTH_HOUR;
/// One cell of the day.
pub const HEALTH_HOUR: Millis = 60 * 60_000;

impl HealthState {
    /// How bad it is: good, then degraded, signed out, down.
    pub fn severity(self) -> u8 {
        match self {
            HealthState::Good => 0,
            HealthState::Degraded => 1,
            HealthState::SignedOut => 2,
            HealthState::Down => 3,
        }
    }
}

impl Health {
    /// A change of state, kept, and those older than a day let go but the
    /// last of them, which says how it was when the day began.
    pub fn record_change(&mut self, at: Millis, state: HealthState) {
        self.changes.push(HealthChange { at, state });
        let from = at - HEALTH_DAY;
        let old = self.changes.iter().filter(|c| c.at <= from).count();
        if old > 1 {
            self.changes.drain(..old - 1);
        }
    }

    /// The last day as 24 hourly cells, oldest first, the hour ending at
    /// `now` last: each the worst state it was in during that hour; none
    /// before anything was known of it.
    pub fn hours(&self, now: Millis) -> Vec<Option<HealthState>> {
        (0..24)
            .map(|n| {
                let start = now - HEALTH_DAY + n * HEALTH_HOUR;
                let end = start + HEALTH_HOUR;
                let before = self
                    .changes
                    .iter()
                    .rev()
                    .find(|c| c.at <= start)
                    .map(|c| c.state);
                self.changes
                    .iter()
                    .filter(|c| c.at > start && c.at < end)
                    .map(|c| c.state)
                    .chain(before)
                    .max_by_key(|state| state.severity())
            })
            .collect()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Resolved {
    pub at: Millis,
    /// In a word: `closed`, `dropped`, `due`, `arrived`, `released`, `room`,
    /// `cleared`.
    pub how: String,
    /// The record's revision it was resolved at: what a check-in's delta
    /// counts it unblocked since, by revision rather than by time, so one
    /// resolved in the same millisecond as a check-in opened is never
    /// counted twice. None for one resolved before it was kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rev: Option<Revision>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Wait {
    pub on: WaitOn,
    /// Why it waits, in words.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub why: String,
    /// Since when it is open: when it was set, or when what it needs went
    /// down. Stuck if silent counts from here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<Millis>,
    /// The time after which still waiting means stuck.
    #[serde(default)]
    pub stuck_after: Option<Millis>,
    /// When the hub last looked. The hub records it.
    #[serde(default)]
    pub last_looked: Option<Millis>,
    /// How many looks in a row failed. The hub records it.
    #[serde(default)]
    pub failed_looks: u32,
    #[serde(default)]
    pub resolved: Option<Resolved>,
    /// On an item only: what its close must carry for this wait to count
    /// as met. Closed without it, the waiting item is skipped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<WaitCondition>,
    /// On an item only: what a skip of that item means here.
    #[serde(default, skip_serializing_if = "OnSkip::is_default")]
    pub on_skip: OnSkip,
}

impl Wait {
    pub fn open(&self) -> bool {
        self.resolved.is_none()
    }
}

/// The most tokens a close's `tags`, or each list of a condition, holds.
pub const RESULT_TOKENS_MOST: usize = 16;
/// The longest a result or tag token may be, in characters.
pub const RESULT_TOKEN_MOST: usize = 32;

// What an item's close must carry (`result`, `tags`) for a wait on it to
// be met: every list given must hold. Tokens: `a-z`, `0-9`, `_`, `-`, and
// `.` between two of `a-z`/`0-9`.
// Plain comments here and on its fields: a type's doc is said after each
// field's that names it, and the field says it already (`NewWait::when`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WaitCondition {
    // Its result is one of these.
    #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "crate::command::null_as_default")]
    pub result_in: Vec<String>,
    // Its result is none of these (or none).
    #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "crate::command::null_as_default")]
    pub result_not_in: Vec<String>,
    // It has every one of these tags.
    #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "crate::command::null_as_default")]
    pub has_tags: Vec<String>,
    // It has none of these tags.
    #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "crate::command::null_as_default")]
    pub lacks_tags: Vec<String>,
}

impl WaitCondition {
    /// Nothing asked of the close.
    pub fn is_empty(&self) -> bool {
        self.result_in.is_empty() && self.result_not_in.is_empty() && self.has_tags.is_empty() && self.lacks_tags.is_empty()
    }

    /// Whether a close with this `result` and these `tags` meets it.
    pub fn matches(&self, result: Option<&str>, tags: &[String]) -> bool {
        (self.result_in.is_empty() || result.is_some_and(|r| self.result_in.iter().any(|t| t == r)))
            && !result.is_some_and(|r| self.result_not_in.iter().any(|t| t == r))
            && self.has_tags.iter().all(|t| tags.contains(t))
            && !self.lacks_tags.iter().any(|t| tags.contains(t))
    }
}

// What a skip of the item waited on means: `satisfy` meets the wait,
// `cascade_skip` skips the waiter too. A plain comment: the fields that
// name it say so.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OnSkip {
    // The skipped item counts as done: the wait is met (a join, or an
    // optional branch). Plain comments: a variant's doc becomes schema.
    #[default]
    Satisfy,
    // The waiting item is skipped too (a chained optional branch).
    CascadeSkip,
}

impl OnSkip {
    pub fn is_default(&self) -> bool {
        *self == OnSkip::Satisfy
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ItemState {
    Open,
    Later,
    Closed,
    Dropped,
}

impl ItemState {
    pub fn as_str(&self) -> &'static str {
        match self {
            ItemState::Open => "open",
            ItemState::Later => "later",
            ItemState::Closed => "closed",
            ItemState::Dropped => "dropped",
        }
    }
    /// Still owed: open, or put off until later.
    pub fn owed(&self) -> bool {
        matches!(self, ItemState::Open | ItemState::Later)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Claim {
    pub thread: ThreadId,
    pub lease_until: Millis,
    /// Which claim of the item it is: the record's revision when it was
    /// made, so a later claim always has a higher one. A close or a drop
    /// that names another epoch is from an earlier run and changes nothing.
    #[serde(default, skip_serializing_if = "is_zero_epoch")]
    pub epoch: u64,
    /// When it was claimed. Left out (a claim from before this was kept):
    /// the time of its epoch, else its thread's last doing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claimed_at: Option<Millis>,
    /// When the hub nudged its idle thread. Only the claim's own word on
    /// its item (a renewal, its scope set by its holder) clears it: a turn
    /// of its thread, the nudge's own among them, does not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nudged_at: Option<Millis>,
    /// Periodic check-ins it stayed stalled through; reset to 0 on the
    /// thread's next turn before a nudge, on the claim's own word on its
    /// item, and as the last wait of its item resolves (with `active_at`).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub idle_check_ins: u32,
    /// When the claim was last active: its turn's ends before a nudge, its
    /// own word on its item at any time. Frozen at the last activity
    /// before a nudge, so the nudge's own turn never restarts the idle
    /// clock. Set by the hub too, to when the last wait of its item
    /// resolved: the time it waited on purpose never counts as idle. Not
    /// after a nudge, nor where its thread's last turn failed or that thread
    /// resolved the wait itself. Left out (a claim from before this was kept): its claim's
    /// time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_at: Option<Millis>,
}

impl Claim {
    /// A claim made now: active now, nothing nudged or counted yet.
    pub fn new(thread: ThreadId, lease_until: Millis, epoch: u64, now: Millis) -> Claim {
        Claim { thread, lease_until, epoch, claimed_at: Some(now), nudged_at: None, idle_check_ins: 0, active_at: Some(now) }
    }

    /// The claim's holder spoke for it on its item now (a renewal, its
    /// scope set): active from now, its nudge and stalled count cleared.
    pub fn touched(&mut self, now: Millis) {
        self.nudged_at = None;
        self.idle_check_ins = 0;
        self.active_at = Some(now);
    }
}

fn is_zero_epoch(n: &u64) -> bool {
    *n == 0
}

/// A run that no longer holds an item: its claim was handed on (a stuck
/// verdict with its reason, or a lapsed lease another thread took). Its
/// Done, Failed or Dropped is refused until it claims the item again.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Fenced {
    pub thread: ThreadId,
    pub epoch: u64,
    pub why: String,
    /// Where that thread ran, or may have been tried, as its claim was taken
    /// back: what who is told `why` is weighed by, wherever it is set to run
    /// since. Kept where `why` may say more than the hub's own fixed words;
    /// empty otherwise, and on one from before it was kept: weighed then by
    /// where that thread runs now. Told to the member alone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tried: Vec<crate::targets::ExecTarget>,
}

/// Who or what reported an item.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SourceOf {
    Thread {
        thread: ThreadId,
    },
    /// A message in a channel.
    Message {
        channel: String,
        message: String,
    },
    Run {
        run: RunId,
    },
    Note {
        note: NoteId,
    },
    /// An item, usually in another project.
    Item {
        item: ItemId,
    },
    Member {
        member: MemberId,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Source {
    pub from: SourceOf,
    pub at: Millis,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ProofOf {
    Manual {
        note: String,
    },
    Answer {
        ask: AskId,
    },
    Event {
        name: String,
        #[serde(default)]
        thing: Option<ThingId>,
    },
    Check {
        name: String,
        #[serde(default)]
        thing: Option<ThingId>,
    },
}

/// What closed an item, when, by whom, and the version it was made for.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Proof {
    pub what: ProofOf,
    pub at: Millis,
    pub by: Actor,
    #[serde(default)]
    pub version: Option<String>,
    /// The close's result, one token (`approve`, `changes_requested`):
    /// what conditional waits on the item read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<String>,
    /// The close's tags, tokens conditional waits on the item read.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    /// The same ask: the new report becomes a source of the existing item.
    Merge,
    /// The new item waits on the existing one.
    Queue,
    /// The new item is dropped, with a note why.
    Yield,
    /// Nothing covers it; Hive decides.
    Undecided,
    /// Both are about the same thing, and may run side by side
    /// (`item.decide_overlap`).
    ///
    /// Rollback: `Decision` has no `#[serde(other)]` fallback, so a build
    /// from before this variant cannot read an item holding an overlap
    /// decided `parallel`, closed ones included (its row fails to parse).
    /// Rolling a hub back past it needs those decisions rewritten first.
    Parallel,
}

/// Two items about the same thing, and what was decided about them.
/// Recorded, when filed, on each of the two whose own place sees the other:
/// on both, but for an item one of the assistant's conversations files
/// beside work, which names the work item alone (work never sees what the
/// conversation owes).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Overlap {
    pub other: ItemId,
    pub thing: ThingId,
    pub decision: Decision,
    /// The rule that decided, if one did.
    #[serde(default)]
    pub rule: Option<RuleId>,
    #[serde(default)]
    pub note: Option<String>,
    pub at: Millis,
}

/// One thing still owed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Item {
    pub id: ItemId,
    /// The project it is in. Empty when it belongs to a thread outside any.
    #[serde(default)]
    pub project: Option<ProjectId>,
    /// Its outcome. Empty means it is owed by `thread`, or else unfiled in
    /// the project.
    #[serde(default)]
    pub outcome: Option<OutcomeId>,
    /// The thread that owes it, when it belongs to no outcome: a thread
    /// outside any project, or a discussion whose work has no outcome.
    #[serde(default)]
    pub thread: Option<ThreadId>,
    pub title: String,
    /// The brief, as text.
    #[serde(default)]
    pub body: String,
    pub rank: Rank,
    pub holder: Holder,
    pub closes_on: ClosesOn,
    #[serde(default)]
    pub waits_on: Vec<Wait>,
    pub state: ItemState,
    /// The earliest time one of its wakes is due. The hub keeps it.
    #[serde(default)]
    pub wake_due: Option<Millis>,
    /// How many times it came back.
    #[serde(default)]
    pub round: u32,
    /// The most times it may run: its rounds, and apart its helper runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_runs: Option<u32>,
    /// Helper runs on it so far, which count against `max_runs` too.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub helper_runs: u32,
    /// The member's ask, once it reached its limit and was sent back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit_ask: Option<AskId>,
    /// It goes round until its proof arrives (a loop from a playbook):
    /// shown as one item with its round count.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub loops: bool,
    /// The kinds of action it will take, from the project's gates.
    #[serde(default)]
    pub gate: Vec<String>,
    /// The gates that came off it, in any of its rounds, each once: what
    /// tells one it carried from one an ask only named. The hub keeps it
    /// ([`Item::lift_gates`]); an item whose gates came off before this was
    /// kept has none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lifted: Vec<String>,
    #[serde(default)]
    pub claim: Option<Claim>,
    /// The run whose claim was last handed on: refused if it reports late.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fenced: Option<Fenced>,
    /// The repository its work is in, one of its project's. An outcome
    /// across several repositories shows each item's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    #[serde(default)]
    pub sources: Vec<Source>,
    #[serde(default)]
    pub proof: Option<Proof>,
    #[serde(default)]
    pub overlaps: Vec<Overlap>,
    /// Why it was dropped, when it was.
    #[serde(default)]
    pub drop_note: Option<String>,
    /// Said to be stuck, with the reason in words. Cleared when the item
    /// next moves.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stuck: Option<StuckSaid>,
    /// How many open items wait on it, directly or through others (an
    /// item or a hold it releases). The hub keeps it; left out at zero.
    #[serde(default, skip_serializing_if = "item_is_zero")]
    pub behind: u32,
    /// Where the task must run, as Hive said: the thread that claims it is
    /// started there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<PlaceId>,
    /// The files and folders the task needs: the thread that claims it may
    /// read them on any connected node through the hub.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
    /// The lanes it is in (lower case `[a-z0-9._/-]`, at most 8): a lane
    /// the project's policy limits (`lane_limits`) holds at most that many
    /// claimed items at once.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lanes: Vec<String>,
    /// What its work touches (files or leaf folders; at most 32): never
    /// started beside claimed work or a busy thread whose paths or touches
    /// meet these. Unlike `paths`, reads nothing.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub touches: Vec<String>,
    /// Where the thread that takes it runs, for this task alone: named on
    /// `item.file`, `item.hold` or an `item.batch` dispatch. Ahead of its
    /// role's, its project's and the workspace's target; a dispatch's own
    /// target is ahead of it. A role's own target is never changed by it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<crate::targets::ExecTarget>,
    /// The hub claims it and starts a worker in its role itself once it is
    /// ready, ungated, no open blocking ask its project's work sees is
    /// about it and the role has room; off, Hive places it. On for an item
    /// filed now unless filed off; turned off when a worker lets it go, its
    /// lease lapses, its claim is refused, it is handed back, or a blocking
    /// ask about it that its project's work sees is answered with no yes or
    /// withdrawn. Left out (a row from before hub-direct dispatch): off, so
    /// an upgrade never starts the backlog. Written either way, so a row
    /// read back says off rather than leaving it to be guessed.
    #[serde(default)]
    pub auto_dispatch: bool,
    /// How many workers the hub started on it ([`MAX_AUTO_DISPATCHES`] at
    /// most), counted against `max_runs` too.
    #[serde(default, skip_serializing_if = "item_is_zero")]
    pub auto_dispatches: u32,
    /// The note it was last handed on with (`item.hold`, trimmed; none when
    /// that hold gave none): what the next run is told, and what the
    /// check-in says of an item held back from the hub. Cleared once it is
    /// claimed, released, closed or dropped, and, where it says the item
    /// was placed (Hive's or the member's word on one that is Hive's to
    /// place), once the last thing it waits on, or its hold until a time,
    /// is over. Left out (a row from before it was kept, or none): the hub
    /// reads the newest hold's event.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held_note: Option<String>,
    /// The routine whose run filed it or handed it on last (invariant 9):
    /// a worker the hub starts on it is that run's doing too, as a helper
    /// begun on a routine's turn is ([`Thread::from_routine_turn`]). None
    /// for a person's or another agent's, and on a row an older hub wrote.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_routine: Option<RoutineId>,
    /// Its words, or what it was handed on with, came by the hub's local key
    /// alone while a device was paired, or from a thread whose turns go back
    /// to it ([`Thread::local_key`]): so do the turns of a worker the hub
    /// starts on it. Kept once set, as its words are.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub local_key: bool,
    /// The structured handoff packet it was last handed on with
    /// (`item.hold`'s `handoff` or `handoff_post`): told to the worker
    /// started on it, and taken by a thread made to claim it that names
    /// none. Each hand-on (an `item.batch` hold too) sets it again, or
    /// clears it. Not a git branch handoff (`gho_`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handoff: Option<crate::handoff::StoredHandoff>,
    /// The Hive thread placing it now: one that filed, handed on or readied
    /// it mid-turn. While that thread runs, the hub never starts it; cleared
    /// on a claim, by anyone else's hand, and as that thread's turn ends.
    /// One a wait readied that the hub may not start itself is the
    /// check-in's told of it instead (none when no check-in is told of it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placing: Option<ThreadId>,
    /// Held by [`Item::placing`] because a blocking ask about it was
    /// withdrawn as that Hive thread's turn was cut short: a hold that ends
    /// any way but that thread's carry-on finishing (failed, stopped,
    /// parked, archived, dropped from the queue) turns `auto_dispatch` off,
    /// as a withdrawn blocking ask does. Cleared with `placing`, by a
    /// blocking ask raised about it again, and once the carry-on completes.
    /// Kept by the hub.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[schemars(skip)]
    pub cut_hold: bool,
    /// Whose word last settled the work a worker started on it does and
    /// where: whoever filed it, handed it on, or named a place it needs. A
    /// worker the hub starts on it runs where that caller may put work
    /// ([`Thread::placed_by`]). Left out on a row from before it was kept:
    /// read from its first source. Kept by the record, told to no thread.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub placed_by: Option<Actor>,
    /// The threads that had it and let it go, oldest first: one entry each
    /// time a claim on it ends, written by the hub. Only the newest
    /// [`PAST_CLAIMS_KEPT`] are kept; `past_count` counts them all. Left
    /// out (a row from before it was kept): none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub past_claims: Vec<PastClaim>,
    /// How many claims on it have ended, those cut from `past_claims`
    /// included: what a list row shows ("3 past threads") without reading
    /// the history. The hub keeps it; left out at zero.
    #[serde(default, skip_serializing_if = "item_is_zero")]
    pub past_count: u32,
    /// The revision of its own last write, kept while the record has only
    /// recounted what waits behind it since (`behind`): a thread is told
    /// this as the row's revision (and the project's check-in reads it as
    /// when the row was last touched, [`Self::own_revision`]), so another
    /// wall's waiters coming and going never move it. Internal: stripped
    /// from `record.rows`, `items.closed` and command answers; carried only
    /// in the stored body and the member's own sync feed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub own_rev: Option<Revision>,
    /// Integrations whose data its words came from (hub-stamped, never a
    /// caller's): purged with them, by `hub.retention_purge`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub retention_sources: Vec<crate::integrations::RetentionSource>,
    pub rev: Revision,
    pub created_rev: Revision,
}

fn item_is_zero(n: &u32) -> bool {
    *n == 0
}

/// How a thread's claim on an item ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ClaimEndReason {
    /// The item was closed while claimed.
    Finished,
    /// The claim was taken from it: its thread was archived, removed or
    /// said stuck, its project stopped, or the claim reclaimed by hand.
    Stopped,
    /// Its lease lapsed (taken over by another thread or not), or the hub
    /// took back a claim that stayed idle past the project's policy.
    TimedOut,
    /// It was let go without closing it, by whoever: released, handed on,
    /// parked or dropped.
    HandedBack,
}

/// A thread that had an item and let it go.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PastClaim {
    pub thread: ThreadId,
    /// Its thread's role, by name as it was when the claim ended; empty
    /// when the thread or its role is gone, or it has none.
    #[serde(default)]
    pub role: String,
    pub ended_how: ClaimEndReason,
    pub ended_at: Millis,
    /// The item's round when it ended, from 0: "Round 1" is `round + 1`.
    #[serde(default)]
    pub round: u32,
    /// When the claim began (its `Claim::claimed_at`). Left out for a claim
    /// that did not say, and on rows from before this was kept: read as
    /// unknown, never as from the start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claimed_at: Option<Millis>,
}

/// The most ended claims an item keeps in `past_claims`: the oldest go
/// first, and `past_count` still counts them.
pub const PAST_CLAIMS_KEPT: usize = 200;

/// The most workers the hub starts on one item by itself (hub-direct
/// dispatch); past it, Hive places it.
pub const MAX_AUTO_DISPATCHES: u32 = 3;

/// Who said an item is stuck, and why.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct StuckSaid {
    /// The reason, in words. A screen shows it as the cause.
    pub reason: String,
    /// Its holder, the project's Hive, or the hub when a thread stayed
    /// quiet after its nudge.
    pub by: Actor,
    pub at: Millis,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

impl Item {
    /// The revision of its own last write: its `rev`, or the one it had
    /// before the record only recounted what waits behind it (`own_rev`).
    /// What a thread is told as its revision, and what "untouched since"
    /// reads by: a waiter across a wall coming or going never moves it.
    pub fn own_revision(&self) -> Revision {
        self.own_rev.unwrap_or(self.rev)
    }

    /// How many rounds it has run: the first and each time it came back.
    /// Helper runs on it are counted apart, in `helper_runs`, against the
    /// same limit.
    pub fn runs(&self) -> u32 {
        self.round + 1
    }
    pub fn open_waits(&self) -> impl Iterator<Item = &Wait> {
        self.waits_on.iter().filter(|w| w.open())
    }
    /// Takes off it every gate that `off` picks, and keeps in `lifted` that
    /// it came off. The one way a gate comes off an item.
    pub fn lift_gates(&mut self, off: impl Fn(&str) -> bool) {
        for gate in std::mem::take(&mut self.gate) {
            if !off(&gate) {
                self.gate.push(gate);
            } else if !self.lifted.contains(&gate) {
                self.lifted.push(gate);
            }
        }
    }
    /// Notes a claim that ended: kept in `past_claims` (the newest
    /// [`PAST_CLAIMS_KEPT`]) and counted in `past_count`.
    pub fn push_past_claim(&mut self, past: PastClaim) {
        self.past_count = self.past_count.saturating_add(1);
        self.past_claims.push(past);
        if self.past_claims.len() > PAST_CLAIMS_KEPT {
            let cut = self.past_claims.len() - PAST_CLAIMS_KEPT;
            self.past_claims.drain(..cut);
        }
    }
}

/// An item's status. Derived by the hub; a caller never stores it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    You,
    Moving,
    Waiting,
    Stuck,
}

/// Why an item is stuck.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StuckFor {
    NoHolder,
    /// It is for an agent, waits on nothing, and no thread has claimed it.
    Unclaimed,
    LapsedLease,
    OverdueWake,
    WaitTooLong,
    /// Its holder or the project's Hive said so; the reason is on the
    /// item, in `stuck`.
    Said,
    /// The thread that held it stayed quiet after its nudge.
    Quiet,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ItemStatus {
    pub status: Status,
    #[serde(default)]
    pub stuck_for: Option<StuckFor>,
    /// A wait could not be checked three times in a row.
    #[serde(default)]
    pub cannot_check: bool,
}

// ------------------------------------------------------------ playbook, hold

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Scope {
    Workspace,
    Project { project: ProjectId },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PlaybookStep {
    pub title: String,
    /// The role that holds it.
    #[serde(default)]
    pub role: Option<RoleId>,
    pub closes_on: ClosesOn,
    #[serde(default)]
    pub gate: Vec<String>,
    /// The step goes round until its proof arrives: each return is a new
    /// round of the same item.
    #[serde(default, rename = "loop")]
    pub loops: bool,
    /// The earlier steps it waits on, by their place in the list (from
    /// 0). Left out, it waits on the step before it.
    #[serde(default)]
    pub waits_on: Option<Vec<usize>>,
    /// The most times its item may run (each round, and each helper run
    /// on it), however Hive drifts. Past it, the member is asked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_runs: Option<u32>,
    /// Runs the step once per role, side by side; then a Keep step waits on all of them and
    /// Hive asks the member which to keep. With these, `role` is not set.
    ///
    /// The step runs once for each of these roles, side by side (say
    /// implementer A, B and C), and then a Keep step waits on all of them:
    /// Hive compares what each made and asks the member which to keep. The
    /// steps after it wait on the Keep step. With these, `role` is not set.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub side_by_side: Vec<RoleId>,
    /// False: Hive places its item.
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub auto_dispatch: bool,
    /// Conditions on its waits, by the earlier step waited on.
    ///
    /// Each adds its wait if `waits_on` leaves it out; with no `waits_on`,
    /// the step waits only on these.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wait_rules: Vec<PlaybookWaitRule>,
}

// A condition on a step's wait on an earlier step. A plain comment: the
// field that names it says so (`PlaybookStep::wait_rules`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PlaybookWaitRule {
    /// The earlier step, by its place in the list (from 0).
    pub step: usize,
    /// As an item wait's `when`: missed, this step is skipped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<WaitCondition>,
    /// As an item wait's `on_skip`.
    #[serde(default, skip_serializing_if = "OnSkip::is_default")]
    pub on_skip: OnSkip,
}

/// How this workspace handles one kind of work: written guidance and its
/// usual steps. Hive starts an outcome from it and adapts it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Playbook {
    pub id: PlaybookId,
    pub scope: Scope,
    pub name: String,
    #[serde(default)]
    pub guidance: String,
    #[serde(default)]
    pub steps: Vec<PlaybookStep>,
    /// Who made it (a member, a thread, the hub). Absent on playbooks made
    /// before it was kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_by: Option<Actor>,
    /// Who last changed it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_by: Option<Actor>,
    /// Its version: 1 when made or copied, one more on each change. Every
    /// earlier version is kept whole in its `playbook.updated` event.
    #[serde(default)]
    pub version: u64,
    pub rev: Revision,
    pub created_rev: Revision,
}

/// What releases a hold.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Releases {
    /// An item closing.
    Item {
        item: ItemId,
    },
    Time {
        at: Millis,
    },
    /// A member's go. With no member named, any member's.
    Go {
        #[serde(default)]
        member: Option<MemberId>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HoldState {
    Active,
    Released,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Stamp {
    pub by: Actor,
    pub at: Millis,
}

/// One hold parks any selection of items and releases them together.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Hold {
    pub id: HoldId,
    pub reason: String,
    pub releases: Releases,
    pub set: Stamp,
    pub state: HoldState,
    #[serde(default)]
    pub released: Option<Stamp>,
    /// Integrations whose data its reason's words came from (hub-stamped,
    /// never a caller's): purged with them, by `hub.retention_purge`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub retention_sources: Vec<crate::integrations::RetentionSource>,
    pub rev: Revision,
    pub created_rev: Revision,
}

// -------------------------------------------------------------------- thing

/// Something outside the record that work is about.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Thing {
    pub id: ThingId,
    /// A free string a connection reports. No kinds are built in.
    pub kind: String,
    /// A free string: where the report came from.
    pub source: String,
    /// Normalized, so the same thing from two tools matches.
    pub key: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub url: Option<String>,
    /// What was last reported.
    #[serde(default)]
    pub state: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub reported_at: Option<Millis>,
    /// The sealed compartment whose work alone this row is for. None: work
    /// outside every sealed compartment. One key has a row per wall, so
    /// nothing of a thing crosses a compartment's wall
    /// (`registry::Wall`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wall: Option<CompartmentId>,
    pub rev: Revision,
    pub created_rev: Revision,
}

impl Thing {
    /// The wall this row is for.
    pub fn on_wall(&self) -> crate::registry::Wall {
        crate::registry::Wall::kept(self.wall.as_ref())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ItemThing {
    pub item: ItemId,
    pub thing: ThingId,
    /// How the item relates to the thing, as a free string.
    #[serde(default)]
    pub relation: String,
    pub rev: Revision,
    pub created_rev: Revision,
}

/// The form of a key that two reports of one thing share: no surrounding
/// space, lower case, single spaces, no scheme, no trailing slash.
pub fn normalize_key(key: &str) -> String {
    let lowered = key.trim().to_lowercase();
    let mut text = lowered.split_whitespace().collect::<Vec<_>>().join(" ");
    for scheme in ["https://", "http://"] {
        if let Some(rest) = text.strip_prefix(scheme) {
            text = rest.to_owned();
            break;
        }
    }
    while text.ends_with('/') {
        text.pop();
    }
    text
}

// ------------------------------------------------------------------- notice

/// Something a person should know that needs no answer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Notice {
    pub id: NoticeId,
    pub from: Actor,
    pub text: String,
    /// A repeat with the same key is dropped.
    #[serde(default)]
    pub key: Option<String>,
    #[serde(default)]
    pub project: Option<ProjectId>,
    #[serde(default)]
    pub thread: Option<ThreadId>,
    pub at: Millis,
    /// One of the hub's own notices that is for the member, not an
    /// operational alert: a standing approval used where the member asked
    /// to hear of each use (`rule-use:`), a routine turned off that could
    /// not be asked about (`routine-failing:`), a yes to a setting the hub
    /// could not finish (`setting-lost:`), a routine its machine kept from
    /// running for a day, still on (`routine-infra:`), the Vault password
    /// changed (`vault-password:`), a payment the member denied that its
    /// provider did not cancel (`spend-not-cancelled:`), or is not known to
    /// have (`spend-cancel-unconfirmed:`), a new device signed in
    /// (`new-device:`), the key a device signs in with replaced
    /// (`device-key:`). Set by the record alone, from the hub's key. It
    /// stays the hub's, so no thread but the owner's assistant withdraws or
    /// supersedes it (not even that one, one of the Vault password, of a new
    /// device, of a device's key replaced or of a payment not cancelled, or
    /// not known to be:
    /// [`notice_members_alone`]) and *Can notify you* off never
    /// skips it; but it is listed in the Inbox and never ages, as an
    /// agent's notice. False on every other notice, and on a row written
    /// before it was kept.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub for_member: bool,
    /// No longer active: dismissed, withdrawn, superseded or (the hub's
    /// operational alerts alone, never one `for_member`) older than seven
    /// days. A client holds only the notices that are not.
    #[serde(default)]
    pub past: bool,
    /// Web pages it points at (`NoticePost::links`), as posted. None on a
    /// row written before they were kept.
    #[serde(default, deserialize_with = "crate::command::null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<crate::blocks::ReviewLink>,
    /// How many deliverables the notice pins (posted with it, or
    /// `deliverable.pin`), as the
    /// record last wrote them: an open client draws their place at once
    /// while it reads them. Always written, zero too: a row an older hub
    /// wrote has none, and a client reads that as unknown.
    #[serde(default)]
    pub pinned_deliverables_count: u32,
    /// The revision of the notice's last pin (`deliverable.pin`),
    /// unpinning included: a client reads the pins again when it moves.
    /// Zero (and omitted) until the notice is first pinned.
    #[serde(default, skip_serializing_if = "Revision::is_zero")]
    pub pins_rev: Revision,
    pub rev: Revision,
    pub created_rev: Revision,
}

/// The keys of the hub's own notices that are for the member
/// ([`Notice::for_member`]), by how they start: a standing approval used
/// (`rule-use:{rule}:{seq}`), a routine turned off that could not be asked
/// about (`routine-failing:{routine}:{at}`), a yes to a setting the hub
/// could not finish (`setting-lost:{ask}:{part}`), a routine whose machine
/// has kept it from running for a day, still on
/// (`routine-infra:{routine}:{since}`), a pinned or rules wiki page an
/// integration's retention purge took back or archived
/// (`retention-revert:{page}:{version}:{integration}`), the Vault password
/// turned on, changed or turned off (`vault-password:{how}:{lock}:{at}`), a
/// payment the member denied that its provider let through and did not cancel
/// (`spend-not-cancelled:{ask}`), one it had let through and has not said was
/// cancelled (`spend-cancel-unconfirmed:{ask}`), a new device signed in
/// (`new-device:{device}`), the key a device signs in with replaced
/// (`device-key:{device}:{name}:{at}:{once}`). Every other notice of
/// the hub's is an operational alert.
pub const MEMBER_NOTICE_KEYS: [&str; 10] = ["rule-use:", "routine-failing:", "setting-lost:", "routine-infra:", "retention-revert:", VAULT_PASSWORD_NOTICE, SPEND_NOT_CANCELLED_NOTICE, SPEND_CANCEL_UNCONFIRMED_NOTICE, NEW_DEVICE_NOTICE, DEVICE_KEY_NOTICE];

/// Whether a notice posted by `from` under `key` (as kept) is one of the
/// hub's own for the member ([`MEMBER_NOTICE_KEYS`]). Never one anyone
/// else posts: a caller's key is kept under its own name, and only the
/// hub's notice is the hub's.
pub fn notice_for_member(from: &Actor, key: Option<&str>) -> bool {
    matches!(from, Actor::Hub) && key.is_some_and(|key| MEMBER_NOTICE_KEYS.iter().any(|start| key.starts_with(start)))
}

/// How the key of the notice of a denied payment its provider did not cancel
/// starts (`spend-not-cancelled:{ask}`).
pub const SPEND_NOT_CANCELLED_NOTICE: &str = "spend-not-cancelled:";

/// The same, of one its provider had let through before the member's no, and
/// has not said was cancelled (`spend-cancel-unconfirmed:{ask}`).
pub const SPEND_CANCEL_UNCONFIRMED_NOTICE: &str = "spend-cancel-unconfirmed:";

/// How the key of the hub's notice of a change to the Vault password starts.
pub const VAULT_PASSWORD_NOTICE: &str = "vault-password:";

/// How the key of the hub's notice of a new device starts.
pub const NEW_DEVICE_NOTICE: &str = "new-device:";

/// How the key of the hub's notice that the key a device signs in with was
/// replaced starts.
pub const DEVICE_KEY_NOTICE: &str = "device-key:";

/// Whether a notice is the member's alone to dismiss or withdraw, never the
/// owner's assistant's: one of the hub's that says the Vault password was
/// changed ([`VAULT_PASSWORD_NOTICE`]), that a device signed in
/// ([`NEW_DEVICE_NOTICE`]), that the key one signs in with was replaced
/// ([`DEVICE_KEY_NOTICE`]), or that a payment the member denied
/// was not cancelled, or not confirmed to be ([`SPEND_NOT_CANCELLED_NOTICE`],
/// [`SPEND_CANCEL_UNCONFIRMED_NOTICE`], each said once and never again), so no
/// thread hides one from them.
pub fn notice_members_alone(from: &Actor, key: Option<&str>) -> bool {
    matches!(from, Actor::Hub) && key.is_some_and(|key| [VAULT_PASSWORD_NOTICE, NEW_DEVICE_NOTICE, DEVICE_KEY_NOTICE, SPEND_NOT_CANCELLED_NOTICE, SPEND_CANCEL_UNCONFIRMED_NOTICE].iter().any(|start| key.starts_with(start)))
}

/// How long one of the hub's operational alerts (`Actor::Hub`, not
/// `for_member`) stays in what a client holds: seven days. Anyone else's,
/// and the hub's own for the member, stays until it is dismissed,
/// withdrawn or superseded.
pub const NOTICES_KEPT: Millis = 7 * 24 * 60 * 60 * 1000;

// --------------------------------------------------------------------- rule

/// Where a member said the words a rule rests on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SaidIn {
    /// A message in a thread, by its number in the thread's transcript.
    Message { thread: ThreadId, seq: u64 },
    /// An ask the member accepted.
    Ask { ask: AskId },
}

/// Where a rule comes from: a member, their exact words, when they said
/// them and where. A rule exists only because a member said it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Origin {
    pub member: MemberId,
    pub words: String,
    pub at: Millis,
    /// The message they said it in, or the ask they accepted. Empty when
    /// the member wrote the rule down themselves.
    #[serde(default)]
    pub said_in: Option<SaidIn>,
    /// The thread that wrote down a way of working it learned (never a standing approval);
    /// `words` are the rule's own. None: a member said it.
    ///
    /// The thread that learned a way of working and wrote the rule down on
    /// its own (never a standing approval): `member` is then the member it
    /// works for and `words` the rule's own text, not his. None: a member
    /// said it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RuleState {
    Active,
    Removed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Weekday {
    Mon,
    Tue,
    Wed,
    Thu,
    Fri,
    Sat,
    Sun,
}

impl Weekday {
    /// The day of the week of a time, read in UTC. A workspace reads its
    /// days in its own time zone; the record does that.
    pub fn of(at: Millis) -> Weekday {
        // 1 Jan 1970 was a Thursday.
        let days = at.div_euclid(86_400_000);
        match (days + 3).rem_euclid(7) {
            0 => Weekday::Mon,
            1 => Weekday::Tue,
            2 => Weekday::Wed,
            3 => Weekday::Thu,
            4 => Weekday::Fri,
            5 => Weekday::Sat,
            _ => Weekday::Sun,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AtMost {
    pub count: u32,
    /// The length of the period, in milliseconds.
    pub period: Millis,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Limits {
    /// The minimum gap between two uses, in milliseconds.
    #[serde(default)]
    pub min_gap: Option<Millis>,
    #[serde(default)]
    pub at_most: Option<AtMost>,
    /// The days it may be used on. Empty means any day.
    #[serde(default)]
    pub days: Vec<Weekday>,
    #[serde(default)]
    pub ends_at: Option<Millis>,
}

/// A standing approval: a member's go for a kind of action, with limits.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Standing {
    /// The gate it covers.
    pub gate: String,
    #[serde(default)]
    pub limits: Limits,
    /// Count uses per thing acted on, so that two projects acting on one
    /// shared thing share one limit.
    #[serde(default)]
    pub per_thing: bool,
    /// Things it never covers.
    #[serde(default)]
    pub never: Vec<ThingId>,
    #[serde(default)]
    pub notice_after_use: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RuleKind {
    /// How to work.
    Way,
    /// A standing approval.
    Standing { standing: Standing },
}

/// Something a member said should hold.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Rule {
    pub id: RuleId,
    /// The workspace or a project.
    pub scope: Scope,
    /// One role within the scope, if it holds for that role only.
    #[serde(default)]
    pub role: Option<RoleId>,
    pub text: String,
    pub origin: Origin,
    pub state: RuleState,
    pub kind: RuleKind,
    /// Used inside the workspace; never appears in anything that goes out.
    #[serde(default)]
    pub private: bool,
    /// The asks this rule answers. They are withdrawn when it is added.
    #[serde(default)]
    pub answers: Vec<AskId>,
    /// How many uses are in its log.
    #[serde(default)]
    pub uses: u32,
    #[serde(default)]
    pub last_used: Option<Millis>,
    #[serde(default)]
    pub removed: Option<Stamp>,
    /// The newer rule that contradicted this one and took its place.
    #[serde(default)]
    pub replaced_by: Option<RuleId>,
    pub rev: Revision,
    pub created_rev: Revision,
}

impl Rule {
    pub fn standing(&self) -> Option<&Standing> {
        match &self.kind {
            RuleKind::Standing { standing } => Some(standing),
            RuleKind::Way => None,
        }
    }
}

/// One line of a rule's log of uses.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RuleUse {
    pub rule: RuleId,
    pub seq: u32,
    #[serde(default)]
    pub item: Option<ItemId>,
    /// The item's round when it was used on it (`Item::round`). None: used on
    /// no item, or logged before uses kept it, which reads as round 0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_round: Option<u32>,
    #[serde(default)]
    pub thing: Option<ThingId>,
    pub at: Millis,
    pub by: Actor,
    /// Written when the use fell inside the minimum gap.
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub inside_gap: bool,
    /// A member marked this use as wrong.
    #[serde(default)]
    pub wrong: bool,
    pub rev: Revision,
    pub created_rev: Revision,
}

// -------------------------------------------------------------- role, model

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Compact {
    #[default]
    Auto,
    Ask,
    Never,
}

// How much context a role's threads run with, where the harness offers a
// choice (Claude Code's 1M window): `default`, the model's own, or `200k`,
// capped (`modelOptions.contextWindow`). An opt-in cap only, never another
// model. Said in plain comments: a role tool's schema carries no more.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub enum ContextWindow {
    #[default]
    #[serde(rename = "default")]
    Default,
    #[serde(rename = "200k")]
    Cap200k,
}

impl ContextWindow {
    pub fn as_str(self) -> &'static str {
        match self {
            ContextWindow::Default => "default",
            ContextWindow::Cap200k => "200k",
        }
    }
}

/// Claude Code's prompt cache lifetime.
///
/// `promptCacheTtl`: a thread's own over its role's; other harnesses
/// ignore it.
/// None: the CLI picks (an hour on a Claude subscription within its
/// limits, five minutes on an API key, pill-router, Bedrock, Vertex or
/// Foundry).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub enum PromptCacheTtl {
    #[serde(rename = "5m")]
    Short5m,
    #[serde(rename = "1h")]
    Long1h,
}

impl PromptCacheTtl {
    pub fn as_str(self) -> &'static str {
        match self {
            PromptCacheTtl::Short5m => "5m",
            PromptCacheTtl::Long1h => "1h",
        }
    }

    /// How long the cache lives, in milliseconds.
    pub fn ttl_ms(self) -> Millis {
        match self {
            PromptCacheTtl::Short5m => 5 * 60 * 1000,
            PromptCacheTtl::Long1h => 60 * 60 * 1000,
        }
    }
}

/// The fewest context tokens `auto_compact_cold_over` may name: under it a
/// thread would compact on nearly every cold resume.
pub const AUTO_COMPACT_COLD_OVER_MIN: u64 = 10_000;

/// The fewest context tokens `auto_rotate_over` may name: under it a
/// thread would start a fresh session after nearly every turn.
pub const AUTO_ROTATE_OVER_MIN: u64 = 30_000;

/// The system's own work. Each is done by a role that is built in at
/// workspace scope and is the same for every project.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SystemJob {
    /// Judging actions.
    Judge,
    Recall,
    /// Writing down speech.
    Transcription,
    /// Naming threads.
    Titles,
    Cleanup,
}

impl SystemJob {
    pub const ALL: [SystemJob; 5] = [
        SystemJob::Judge,
        SystemJob::Recall,
        SystemJob::Transcription,
        SystemJob::Titles,
        SystemJob::Cleanup,
    ];

    /// Retired: judging actions and cleaning up are not shown and do
    /// nothing. Kept so records that name them still load.
    pub const RETIRED: [SystemJob; 2] = [SystemJob::Judge, SystemJob::Cleanup];
    /// The jobs System settings show a model for: naming threads, and Memory
    /// (under Memory). Writing down speech is Dictation's.
    pub const SHOWN: [SystemJob; 2] = [SystemJob::Titles, SystemJob::Recall];

    pub fn retired(&self) -> bool {
        Self::RETIRED.contains(self)
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            SystemJob::Judge => "judge",
            SystemJob::Recall => "recall",
            SystemJob::Transcription => "transcription",
            SystemJob::Titles => "titles",
            SystemJob::Cleanup => "cleanup",
        }
    }
}

/// The two roles every project starts with, and no others. Every other
/// role is made in the project as it goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ProjectRole {
    /// The thread the member talks to. It manages the project and starts
    /// and coordinates every other thread.
    Hive,
    /// Does the work.
    Workhorse,
}

impl ProjectRole {
    pub const BOTH: [ProjectRole; 2] = [ProjectRole::Hive, ProjectRole::Workhorse];

    pub fn as_str(&self) -> &'static str {
        match self {
            ProjectRole::Hive => "hive",
            ProjectRole::Workhorse => "workhorse",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Role {
    pub id: RoleId,
    /// The workspace or a project.
    pub scope: Scope,
    pub name: String,
    /// Set on the five roles that do the system's own work. Such a role
    /// takes a model, an effort and fallbacks; its other fields are not
    /// used. For Naming (`titles`) and Memory (`recall`) a model left unset,
    /// empty or `auto` means the hub picks one
    /// (`settings::system_job_model`); for the other jobs none turns the
    /// job off.
    #[serde(default)]
    pub built_in: Option<SystemJob>,
    /// Set on the two roles a project starts with. They keep their names
    /// and stay as long as the project does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_role: Option<ProjectRole>,
    /// The model its threads run on. On a built-in role: for Naming
    /// (`titles`) and Memory (`recall`), unset, empty or `auto` auto-selects
    /// (the harness's small model, else the workspace default:
    /// `settings::system_job_model`); for the other system jobs, none turns
    /// the job off.
    #[serde(default)]
    pub model: Option<String>,
    /// The harness its threads run in. A model is run by a harness
    /// that has a name for it. Where only one does, this may be empty and
    /// is that one; where more than one does, the role names one.
    #[serde(default)]
    pub harness: Option<String>,
    /// The source a multi-source harness (OpenCode, Pi) runs its model on:
    /// `account`, `pill_router` or `api:<provider>`, where the same model
    /// is on several of them ([`crate::api::resolve_turn_auth`]). None: the
    /// first of its sources that serves the model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
    /// The speed (service tier) its threads ask on its model, one it offers.
    /// It owns its model's speed: None is `standard` there (never the
    /// default's). A role with no model owns none. A member's alone to set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed: Option<String>,
    /// Ordered models, each with its harness, used when the model refuses
    /// or is not up. None means wait.
    #[serde(default)]
    pub fallbacks: Vec<Fallback>,
    /// Which items it may claim. A thread claims an item when the item
    /// is held for its role or for no role, and is within this.
    #[serde(default)]
    pub picks_up: PicksUp,
    /// The gates it may decide alone.
    #[serde(default)]
    pub may_decide: Vec<String>,
    /// Connections and places it may use.
    #[serde(default)]
    pub may_use: MayUse,
    /// Whether it may write text that goes outside.
    #[serde(default)]
    pub drafts_outward: bool,
    /// Its threads only read and share the folder they work in. Otherwise
    /// each of its threads gets a git worktree of its own.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reads_only: bool,
    /// Whether the hub starts ready items held for it by itself (hub-direct
    /// dispatch). Off, Hive places them. Left out: on.
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub auto_dispatch: bool,
    /// How much its harness must ask before it acts. None: the
    /// workspace's (`Workspace::asks_first`, everything accepted unless a
    /// member changed it in System).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asks_first: Option<AsksFirst>,
    /// How many threads in this role run at once, within its scope. Empty
    /// means no limit.
    #[serde(default)]
    pub at_once: Option<u32>,
    #[serde(default)]
    pub compact: Compact,
    /// The context window its threads run with. None: the harness's own.
    /// A member's alone to set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window: Option<ContextWindow>,
    /// Context tokens in use over which a thread of it, idle more than
    /// five minutes (its prompt cache cold) and compacting `auto`, is
    /// compacted before its next turn. None: never.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_compact_cold_over: Option<u64>,
    /// Context tokens in use at which a project thread of it, idle and
    /// quiet, starts its next turn on a fresh session told a continuity
    /// brief. Never nudged, nor cut mid-turn. None: never.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_rotate_over: Option<u64>,
    /// Its Claude Code threads' prompt cache lifetime ([`PromptCacheTtl`]),
    /// unless a thread names its own. None: the CLI's own choice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_cache_ttl: Option<PromptCacheTtl>,
    /// When to use it: when other agents should hand work to this role,
    /// written for them (not what it does). Read from `when_to_use` too.
    #[serde(default, alias = "when_to_use")]
    pub text: String,
    /// Stuck if silent for, for this role's threads: minutes, in place of
    /// the project's. Empty: the project's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stuck_if_silent: Option<u32>,
    /// Where its threads run: a sandbox provider (or several, in order), a
    /// machine's Isolated VM, or a machine. Between a thread's own target
    /// and its project's (`targets::effective_for_role`). None: the
    /// project's, else the workspace's. A member's alone to set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<crate::targets::ExecTarget>,
    pub rev: Revision,
    pub created_rev: Revision,
}

impl Role {
    /// How much its harness asks before it acts: its own setting, else the
    /// workspace's.
    pub fn effective_asks_first(&self, workspace: AsksFirst) -> AsksFirst {
        self.asks_first.unwrap_or(workspace)
    }

    /// When other agents should hand work to it, as the role says.
    pub fn when_to_use(&self) -> &str {
        self.text.trim()
    }

    /// A role an agent may hand work to: a project's, not one of the five
    /// that do the system's own work.
    pub fn takes_handovers(&self) -> bool {
        self.built_in.is_none() && matches!(self.scope, Scope::Project { .. })
    }
}

/// Which items a role may claim. An empty list means the role does not
/// say, and anything in its scope will do.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PicksUp {
    /// The outcomes it works in: an item under one of them, or under a
    /// part of one.
    #[serde(default)]
    pub outcomes: Vec<OutcomeId>,
    /// What an item must close on.
    #[serde(default)]
    pub closes_on: Vec<ClosesOnKind>,
}

impl PicksUp {
    /// The role does not say which items it picks up.
    pub fn is_empty(&self) -> bool {
        self.outcomes.is_empty() && self.closes_on.is_empty()
    }
}

/// A model a role falls back on, with the harness that runs it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Fallback {
    pub model: String,
    /// Empty where only one harness has a name for the model.
    #[serde(default)]
    pub harness: Option<String>,
    /// The effort a turn asks of this model when the role falls back on
    /// it: one the model offers. Empty: chosen as for any other turn.
    ///
    /// Set or empty, a thread's turn effort is settled by
    /// `runner::turn_effort`, whose doc gives the order: named and clamped
    /// efforts interleave there, so no flat list holds it. The workspace
    /// default's counts on the default's model alone, the Assistant's only
    /// for a thread that follows it, and the model's default is asked only
    /// where none can be. A system job runs a set effort as given or is
    /// refused (`settings::system_job_fallbacks`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// The speed (service tier) asked on this model, one it offers. None:
    /// `standard`. Never set for a system job.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed: Option<String>,
}

impl From<&str> for Fallback {
    fn from(model: &str) -> Fallback {
        Fallback {
            model: model.to_owned(),
            harness: None,
            effort: None,
            speed: None,
        }
    }
}

impl From<String> for Fallback {
    fn from(model: String) -> Fallback {
        Fallback {
            model,
            harness: None,
            effort: None,
            speed: None,
        }
    }
}

/// How much of what its harness does is asked first. The hub's own commands
/// are held to the project's gates regardless.
///
/// How much of what a thread's harness does comes up for the judge before
/// it happens. What a value confines beside that is the harness's own. What
/// a thread does through the hub's own commands is checked against its
/// project's gates whatever this says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AsksFirst {
    /// It never asks: the harness accepts everything. The default.
    #[default]
    Nothing,
    /// Only what the harness would not do unasked, such as leaving its
    /// sandbox.
    Escalated,
    /// Every command it does not know to be harmless.
    Commands,
    /// Every command and every change to a file.
    Everything,
}

impl AsksFirst {
    /// How much it asks before, from nothing (0) to everything (3).
    pub fn level(self) -> u8 {
        match self {
            AsksFirst::Nothing => 0,
            AsksFirst::Escalated => 1,
            AsksFirst::Commands => 2,
            AsksFirst::Everything => 3,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MayUse {
    #[serde(default)]
    pub connections: Vec<ConnectionId>,
    #[serde(default)]
    pub places: Vec<PlaceId>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ModelState {
    Up,
    /// The provider does not answer. The hub probes it.
    Down {
        since: Millis,
    },
    /// Every account that serves it is at a limit. `until` is empty where
    /// no end is known.
    Limited {
        #[serde(default)]
        until: Option<Millis>,
    },
    /// Every account that serves it needs signing in again.
    SignIn,
    /// No account serves it, or all are switched off.
    Off,
}

// What one provider calls a model. Not in the schema: `providers` says it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ProviderName {
    pub provider: String,
    pub name: String,
}

// What one harness calls a model. Not in the schema: `harnesses` says it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HarnessName {
    pub harness: String,
    pub name: String,
}

/// The names a model goes by.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ModelNames {
    /// What each harness calls it. A harness that has a name for a
    /// model can run it.
    #[serde(default)]
    pub harnesses: Vec<HarnessName>,
    /// What each provider calls it.
    #[serde(default)]
    pub providers: Vec<ProviderName>,
}

/// Whose word a model row's efforts, or its speeds, are
/// ([`Model::efforts_by`], [`Model::speeds_by`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ModelLevelsBy {
    /// A member's, who named them (`model.add`, `model.update` with
    /// `efforts`): never changed by anything else. Beside none (a model a
    /// member added naming none, or whose efforts one cleared), an account
    /// that serves the model or a harness that lists it may fill them in, and
    /// they are that source's from then; pill-router never does while they
    /// are the member's. A member's change of a model that names no efforts
    /// leaves them whose they were, and following it.
    Member,
    /// An account's that serves it, or did: as its provider listed them, or
    /// none where it said the model takes none.
    Account,
    /// Its family's, no account serving it having said.
    Family,
    /// pill-router's: as it names them, else the family's where it routes
    /// the model.
    PillRouter,
    /// A harness's own list, from a node's machine.
    Harness,
}

/// A model, keyed by its name. It has no limit of its own and no settings
/// beyond its names: how much runs at once is set by roles and places, and
/// what happens when it refuses or is not up is the role's `fallbacks`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Model {
    pub name: String,
    #[serde(default)]
    pub names: ModelNames,
    /// The efforts it offers.
    #[serde(default)]
    pub efforts: Vec<String>,
    /// Whose word its efforts are. None in rows from before it was kept, and
    /// where nothing has said any yet: what they hold is then told apart
    /// only by what each source offers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub efforts_by: Option<ModelLevelsBy>,
    /// The speeds (service tiers) it offers, canonical and slowest first
    /// ([`crate::catalog::SPEED_ORDER`]), its source's word as its efforts
    /// are: `["standard"]` known to run at `standard` alone; empty, not
    /// known, so a turn asks it nothing faster than `standard`
    /// ([`crate::api::clamp_speed`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub speeds: Vec<String>,
    /// Whose word its speeds are, as `efforts_by`. Never a member's: no
    /// command sets a model's speeds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speeds_by: Option<ModelLevelsBy>,
    /// The accounts that serve it, by name.
    #[serde(default)]
    pub accounts: Vec<String>,
    pub state: ModelState,
    /// What it takes beside text. Empty: text only (deny by default).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<crate::assistant::ModelInput>,
    /// Added by the hub because the workspace's pill-router routes it (no
    /// member or account made it): the only rows pill-router ever removes
    /// as it stops routing them. Any other row it turns back up from off,
    /// where a harness on it runs the model there and no member turned it
    /// off (`member_off`), and gives its efforts and speeds by whose word
    /// those are (`efforts_by`, `speeds_by`), never over a member's.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub from_pill_router: bool,
    /// Turned off by a member: its accounts emptied by hand (`model.update`
    /// with `accounts: []`). pill-router never turns such a row back up; it
    /// is cleared once the row has an account again (`model.update` naming
    /// one, or an account coming to serve it).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub member_off: bool,
    /// When this model last went from `Up` to `Off` by a hub or gateway
    /// state report (`hub.model_state`), used to debounce brief off/on
    /// blips before queued turns move onto a fallback in another harness.
    /// Cleared by any state other than `Off`, or by the hub's tick once the
    /// debounce is over. Empty for any other `Off`: turned off by a member,
    /// no account serves it, off from `Limited`, `Down` or `SignIn`, or an
    /// older row.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub off_since: Option<Millis>,
    /// Added by the hub because a harness signed in on a node's own machine
    /// lists it (`hub.harness_models_discovered`; no member, account or
    /// pill-router made it), by that harness's id: the only rows such a
    /// list ever removes as the harness stops listing them. A member's edit
    /// (`model.update`) takes the row over and clears it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_harness: Option<String>,
    /// The harnesses, by id, whose own list from a node's machine names it
    /// now (`hub.harness_models_discovered`), whoever made the row: what an
    /// AI lab's harness runs off its own account
    /// ([`crate::api::harness_native_models`]). Empty in rows from before,
    /// and for one no harness lists.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub listed_by: Vec<String>,
    /// Its context window, in tokens, as the harness that lists it says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window: Option<u64>,
    /// The most it writes in one answer, in tokens, as the harness that
    /// lists it says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_output_tokens: Option<u64>,
    pub rev: Revision,
    pub created_rev: Revision,
}

impl Model {
    /// The harnesses that have a name for it, each once, in the order given.
    pub fn harnesses(&self) -> Vec<String> {
        let mut harnesses: Vec<String> = Vec::new();
        for name in &self.names.harnesses {
            if !harnesses.contains(&name.harness) {
                harnesses.push(name.harness.clone());
            }
        }
        harnesses
    }

    /// Its maker's family ([`crate::catalog::model_family`]), by its name,
    /// else by a name a provider gives it.
    pub fn family(&self) -> Option<&'static str> {
        crate::catalog::model_family(&self.name).or_else(|| self.names.providers.iter().find_map(|p| crate::catalog::model_family(&p.name)))
    }

    /// Whether `harness` may run it by what it is alone, its own names and
    /// no account's id for it read ([`crate::api::model_runs_in`]): where
    /// harnesses have names for it, only those; else any but another
    /// maker's harness.
    pub fn fits_harness(&self, harness: &str) -> bool {
        crate::api::model_runs_in(self, harness, &[])
    }
}

// ------------------------------------------------------ account and harness

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AccountKind {
    SignIn,
    Key,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AccountState {
    Ok,
    /// It needs signing in again.
    SignIn,
    Limited,
    Off,
}

/// A model an account cannot serve for now.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ModelLock {
    pub model: String,
    pub until: Millis,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WindowKind {
    Short,
    Week,
    /// A limit on some models only.
    Scoped {
        #[serde(default)]
        models: Vec<String>,
    },
}

/// One limit on an account, as its provider reports it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Window {
    pub name: String,
    pub kind: WindowKind,
    /// How much is used, as a share of the limit from 0 to 1.
    pub used: f64,
    #[serde(default)]
    pub resets_at: Option<Millis>,
    /// When the provider was last read.
    #[serde(default)]
    pub read_at: Option<Millis>,
    /// The last error, if the last read failed. The figures above are then
    /// the last good reading.
    #[serde(default)]
    pub error: Option<String>,
    /// A limit on some models within the week's own: its share of the week
    /// (Claude's Fable allowance, 0 to 1). Left out where it is a limit of
    /// its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allowance: Option<f64>,
}

/// An hour, in ms.
pub const HOUR_MS: Millis = 3_600_000;
/// A week, in ms.
pub const WEEK_MS: Millis = 7 * 24 * HOUR_MS;

impl Window {
    /// How long one of its cycles is: five hours, a day or a week, by its
    /// kind and, for a limit on some models, by its name (`gemini-5h`,
    /// `3p-week`, `five_hour`, `seven_day`, `fable-week`).
    pub fn span_ms(&self) -> Millis {
        match &self.kind {
            WindowKind::Short => 5 * HOUR_MS,
            WindowKind::Week => WEEK_MS,
            WindowKind::Scoped { .. } => {
                let name = self.name.to_ascii_lowercase();
                if name.ends_with("5h") || name.contains("five_hour") || name.ends_with("-session") {
                    5 * HOUR_MS
                } else if name.ends_with("-day") || name.ends_with("daily") || name.ends_with("1d") {
                    24 * HOUR_MS
                } else {
                    WEEK_MS
                }
            }
        }
    }

    /// Whether it limits `model`.
    pub fn applies_to(&self, model: &str) -> bool {
        match &self.kind {
            WindowKind::Short | WindowKind::Week => true,
            WindowKind::Scoped { models } => models.iter().any(|m| m == model),
        }
    }
}

/// Why a saved reset cannot be spent now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ResetIneligibleReason {
    /// Too little of what it clears is used yet (Antigravity, Codex): more
    /// use unlocks it.
    UsageBelowThreshold,
    /// Only spent while the window it clears is used up (Claude's
    /// `use_requires_limit`).
    RequiresLimit,
    /// Resets cool down on the account until `cooldown_until`.
    Cooldown,
    Paused,
    /// Not before `starts_at`.
    NotStarted,
    /// The provider's own words.
    Other(String),
}

impl ResetIneligibleReason {
    /// Whether more use of the account is what unlocks it.
    pub fn wants_use(&self) -> bool {
        matches!(self, ResetIneligibleReason::UsageBelowThreshold | ResetIneligibleReason::RequiresLimit)
    }
}

/// What the hub's planner advises for one saved reset, as of its last
/// reading of the account. Figures are rounded so a reading that changes
/// nothing writes nothing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum ResetAdvice {
    /// Spend it at `at` (now, when `at` is the reading's hour).
    Spend {
        at: Millis,
        /// The share of what it clears it gives back then, 0 to 1.
        restores: f64,
        /// About how many hours of the pool's use that is.
        hours: f64,
        /// When what it clears would have reset by itself.
        #[serde(default)]
        natural_reset_at: Option<Millis>,
        /// Where the week starts again from the spend (Codex).
        #[serde(default)]
        restarts_week: bool,
        /// What another reset of the account that clears less would give
        /// back at the same moment (a Fable reset beside an all-model one).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        narrower: Option<f64>,
    },
    /// Keep it: a better moment is likely. (Older rows also say whether
    /// a pool was covered: read and let go.)
    Hold {},
    /// It lapses soon and is not in the plan: the best hour before it does.
    Expiring {
        at: Millis,
        restores: f64,
    },
    /// It lapses soon and too little is used to claim it: more use of the
    /// account unlocks it. (Older rows say whether routing prioritized it:
    /// read and let go; nothing routes between accounts now.)
    Unlock {},
}

/// A reset the provider has granted and the account has not yet spent.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SavedReset {
    /// The provider's id for it (Antigravity's `resetId`, Claude's
    /// `grant_id`, Codex's `credit_id`). Empty in rows kept before ids.
    #[serde(default)]
    pub id: String,
    /// The provider's name for it.
    #[serde(default)]
    pub label: String,
    /// The window it clears, by name: the first of `clears_windows`.
    pub clears: String,
    /// Every window it clears, by name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clears_windows: Vec<String>,
    /// The models it covers, by the account's names. Empty: all of them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<String>,
    /// `all`, or the family or model it is for (`gemini`, `3p`, `fable`).
    #[serde(default)]
    pub scope: String,
    /// Whether spending it also starts the week again.
    #[serde(default)]
    pub restarts_week: bool,
    /// How many are left.
    pub left: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub starts_at: Option<Millis>,
    #[serde(default)]
    pub expires_at: Option<Millis>,
    /// Whether it can be spent now.
    #[serde(default)]
    pub usable: bool,
    /// Why it cannot, where the provider says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ineligible_reason: Option<ResetIneligibleReason>,
    /// The share of what it clears that must be used before it can be
    /// spent (Codex: 0.2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_usage_to_claim: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cooldown_until: Option<Millis>,
    /// The hub is to spend it at the time it advises.
    #[serde(default)]
    pub when_best: bool,
    /// What the planner advises, as of the last reading.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub advice: Option<ResetAdvice>,
}

/// Within this long of lapsing a saved reset is expiring soon.
pub const EXPIRING_SOON_MS: Millis = 72 * HOUR_MS;

impl SavedReset {
    /// Every window it clears.
    pub fn cleared(&self) -> Vec<&str> {
        if self.clears_windows.is_empty() {
            vec![self.clears.as_str()]
        } else {
            self.clears_windows.iter().map(String::as_str).collect()
        }
    }

    /// Whether this is the reset named by `id` or, for one with no id, by
    /// the window it clears.
    pub fn named(&self, id: Option<&str>, clears: &str) -> bool {
        match id.filter(|id| !id.is_empty()) {
            Some(id) => self.id == id,
            None => !clears.is_empty() && self.clears == clears,
        }
    }

    /// Whether it lapses at or before `now`.
    pub fn expired(&self, now: Millis) -> bool {
        self.expires_at.is_some_and(|at| at <= now)
    }

    /// Whether it waits on more use to be claimed, and is still to be had.
    pub fn wants_use(&self, now: Millis) -> bool {
        self.left > 0 && !self.usable && !self.expired(now) && self.ineligible_reason.as_ref().is_some_and(ResetIneligibleReason::wants_use)
    }
}

/// How an account's key is put on a request.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum KeyIn {
    /// `authorization: Bearer <key>`.
    Bearer,
    /// A header of this name holding the key alone.
    Header(String),
    /// No key at all: the hub's views of a pill-router whose model
    /// endpoints take none (`crate::api::PILL_ROUTER_GATEWAY_ACCOUNTS`).
    /// Never an account row's: `account.add` refuses it, so no agent is
    /// offered it either (left out of the schema).
    #[serde(rename = "none")]
    #[schemars(skip)]
    None,
}

/// The gateway's name for a request format, from the names it is also
/// given: `anthropic` is Anthropic's Messages API (`messages`), and
/// `openai` OpenAI's Responses API (`responses`). Any other name is kept as
/// it is.
pub fn request_format(name: &str) -> String {
    let name = name.trim();
    match name.to_ascii_lowercase().as_str() {
        "anthropic" | "messages" => "messages".into(),
        "openai" | "responses" => "responses".into(),
        "gemini" | "google" => "gemini".into(),
        _ => name.to_owned(),
    }
}

/// Which turns an account serves.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Serves {
    /// Any turn, through the hub's gateway.
    #[default]
    Any,
    /// Retired: every account goes through the hub. Kept so a command naming it is refused in
    /// words and an older record reads.
    ///
    /// Retired: every account goes through the hub. Kept so a command that
    /// still names it is refused in words, and an older record reads; the
    /// hub takes such an account over when it starts. Once: only a turn that started from a member's own message,
    /// run by `harness` on `node`, which held the sign-in itself. An opt-in for
    /// any subscription the member wants kept on one machine (one whose
    /// terms allow only one person's interactive use, or one whose harness
    /// cannot be pointed at the gateway). The hub and the gateway never
    /// hold or read its credential, and the gateway never picks it.
    OwnTurns { node: NodeId, harness: String },
}

impl Serves {
    pub fn own_turns(&self) -> bool {
        matches!(self, Serves::OwnTurns { .. })
    }
}

/// The cause an account an older record kept as held by a node is left
/// with when the hub takes it over: the hub never held its sign-in.
pub const SIGN_IN_AGAIN_FOR_THE_HUB: &str = "Sign in again so the hub can use this account";

impl Account {
    /// An account an older record kept as held by a node (`serves:
    /// own_turns`), taken over by the hub: it serves any turn through the
    /// hub from now on, and when the hub holds no credential for it, it
    /// needs signing in again, saying why, rather than sending turns to an
    /// empty credential. Whether anything changed.
    pub fn retire_node_held(&mut self) -> bool {
        if !self.serves.own_turns() {
            return false;
        }
        self.serves = Serves::Any;
        if self.credential.trim().is_empty() {
            self.state = AccountState::SignIn;
            self.cause = Some(SIGN_IN_AGAIN_FOR_THE_HUB.to_owned());
            self.until = None;
        }
        true
    }
}

/// The provider id Antigravity's Google sign-in is under.
pub const ANTIGRAVITY_PROVIDER: &str = "google-antigravity";
/// Where Antigravity's sign-in is reached, in the `gemini` format.
pub const ANTIGRAVITY_ADDRESS: &str = "https://daily-cloudcode-pa.googleapis.com";

/// An Antigravity sign-in as an older record or demo kept it: provider
/// `Google` spoken in `acp`, or at antigravity.google, from when a node
/// held the sign-in. It matches no provider, so it had no browser sign-in
/// and no model refresh.
pub fn legacy_antigravity(provider: &str, format: &str, address: &str) -> bool {
    let provider = provider.trim();
    if provider.eq_ignore_ascii_case(ANTIGRAVITY_PROVIDER) {
        return false;
    }
    let google = provider.eq_ignore_ascii_case("google") || provider.eq_ignore_ascii_case("antigravity");
    let acp = format.trim().eq_ignore_ascii_case("acp");
    let at_antigravity = address.to_ascii_lowercase().contains("antigravity.google");
    (google && acp) || at_antigravity
}

impl Account {
    /// A legacy Antigravity sign-in ([`legacy_antigravity`]) taken onto the
    /// `google-antigravity` provider: its format and address are that
    /// provider's, and with no credential the hub holds, it needs signing
    /// in again. Whether anything changed.
    pub fn adopt_legacy_antigravity(&mut self) -> bool {
        if self.kind != AccountKind::SignIn || !legacy_antigravity(&self.provider, &self.format, &self.address) {
            return false;
        }
        self.provider = ANTIGRAVITY_PROVIDER.to_owned();
        self.format = "gemini".to_owned();
        self.address = ANTIGRAVITY_ADDRESS.to_owned();
        if self.credential.trim().is_empty() {
            self.state = AccountState::SignIn;
            self.cause = Some(SIGN_IN_AGAIN_FOR_THE_HUB.to_owned());
            self.until = None;
        }
        true
    }
}

/// One sign-in or key with a model provider, keyed by its name. The secret
/// stays in the hub and is in no row: a row holds the name it is kept under.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Account {
    pub name: String,
    /// The provider plugin it belongs to.
    #[serde(default)]
    pub provider: String,
    pub kind: AccountKind,
    /// Its plan, as the provider names it.
    #[serde(default)]
    pub plan: String,
    /// The request format its address speaks, by the format's name. An
    /// account speaks one, so a provider reached in two formats is two
    /// accounts.
    pub format: String,
    /// Where it is reached: everything before the format's own paths.
    pub address: String,
    /// The name of its credential in the hub's store. Never the value.
    /// Empty until there is one.
    #[serde(default)]
    pub credential: String,
    /// How its key is put on a request. None: the way its format does.
    #[serde(default)]
    pub key_in: Option<KeyIn>,
    /// The models it serves: each model's name, and its name there (empty: what the model's
    /// names say its provider calls it, else its own name).
    ///
    /// The models it serves: each model's name, and its name there.
    #[serde(default)]
    pub models: BTreeMap<String, String>,
    pub state: AccountState,
    /// Why it is in that state, where there is a reason.
    #[serde(default)]
    pub cause: Option<String>,
    /// When that state ends, where it has an end.
    #[serde(default)]
    pub until: Option<Millis>,
    /// The models it cannot serve for now.
    #[serde(default)]
    pub locks: Vec<ModelLock>,
    /// Its limits, as its provider reports them.
    #[serde(default)]
    pub windows: Vec<Window>,
    /// Billed by use: an API provider's key.
    #[serde(default)]
    pub billed_by_use: bool,
    /// The resets its provider has granted (banked resets). Older rows
    /// also carry an order and caps among accounts: read and let go.
    #[serde(default)]
    pub saved_resets: Vec<SavedReset>,
    /// Whether a small request is sent just after a window ends, so that
    /// the next one starts early.
    #[serde(default)]
    pub warm_up: bool,
    /// Which turns it serves: any, through the hub. Every account goes
    /// through the hub; one an older record kept as held by a node
    /// (`own_turns`) is taken over when the hub starts
    /// ([`Account::retire_node_held`]) and serves nothing until then.
    #[serde(default)]
    pub serves: Serves,
    /// Who may use it. New: everywhere.
    #[serde(default)]
    pub reach: Reach,
    /// What makes a key account an API provider: its preset, label, wire
    /// and linked harnesses. None: a sign-in, or a key account of old.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api: Option<crate::api::ApiProvider>,
    /// Its models as a catalog: found at its subscription or named by
    /// hand, each on or off, with what it can do. `models` is what of it
    /// is on. Empty: an account of old, its `models` alone.
    #[serde(default, skip_serializing_if = "crate::catalog::Catalog::is_empty")]
    pub catalog: crate::catalog::Catalog,
    /// Leased turn by turn from pill-router's grant broker: Antigravity's
    /// account where the hub is told of one. The hub holds no credential of
    /// it (`credential` stays empty), renews nothing, reads no limits of it
    /// and sends nothing on it through the gateway; the hub alone makes it
    /// and takes it away (`hub.antigravity_broker`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub leased: bool,
    pub rev: Revision,
    pub created_rev: Revision,
}

/// One account as whatever picks an account for a thread sees it: its row,
/// and what is worked out beside it. It has no secret and no place for one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AccountView {
    pub name: String,
    /// The provider plugin it belongs to.
    #[serde(default)]
    pub provider: String,
    pub kind: AccountKind,
    /// The request format its address speaks, by the format's name.
    pub format: String,
    /// Where it is reached: everything before the format's own paths.
    pub address: String,
    /// The name of its credential. Never the value.
    #[serde(default)]
    pub credential: String,
    /// How its key is put on a request. None: the way its format does.
    #[serde(default)]
    pub key_in: Option<KeyIn>,
    /// The models it serves: each model's name, and its name there (empty: what the model's
    /// names say its provider calls it, else its own name).
    ///
    /// The models it serves: each model's name, and its name there.
    #[serde(default)]
    pub models: BTreeMap<String, String>,
    pub state: AccountState,
    #[serde(default)]
    pub cause: Option<String>,
    #[serde(default)]
    pub until: Option<Millis>,
    /// The models it cannot serve for now.
    #[serde(default)]
    pub locks: Vec<ModelLock>,
    /// Its limits, as its provider reports them.
    #[serde(default)]
    pub windows: Vec<Window>,
    /// Billed by use: an API provider's key.
    #[serde(default)]
    pub billed_by_use: bool,
    /// How many threads are bound to it now.
    #[serde(default)]
    pub threads: u32,
    /// The revision its row was made at: an account removed and added
    /// again under the same name is another account, and whatever was held
    /// for the one before (its credential, above all) is not its own.
    #[serde(default, skip_serializing_if = "Revision::is_zero")]
    pub created_rev: Revision,
    /// How long before its credential lapses the gateway renews it, where
    /// its provider asks for longer than the gateway's own lead. Filled by
    /// the hub from the provider's descriptor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub renew_lead_ms: Option<i64>,
    /// The harnesses whose auth is this account
    /// ([`crate::api::harness_auth`]). An API provider serves their
    /// requests and no other harness's. A sign-in serves no request through
    /// the gateway: these run straight on it, and its models are up only
    /// while one does.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub harnesses: Vec<String>,
    /// `harnesses` is the whole of what it serves, as the hub works it out
    /// from each harness's auth: empty, it serves none. Off (a gateway run
    /// alone, given its accounts by hand): empty serves any.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub only_harnesses: bool,
    /// The models it serves that a harness of `harnesses` may not run, by
    /// the harness's id ([`crate::api::harness_id`]): another maker's model
    /// in a maker's harness, or one whose names leave that harness out
    /// ([`crate::api::provider_model_runs_in`]). The gateway sends no
    /// request for one from that harness here. Empty: nothing is withheld
    /// (a gateway run alone, given its accounts by hand).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub withheld: BTreeMap<String, Vec<String>>,
    /// Leased from pill-router's grant broker ([`Account::leased`]): the
    /// hub holds no credential of it, so none is read, renewed or used.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub leased: bool,
    /// What each model it serves can do, by its name here, as far as it is
    /// known: told to a harness on the gateway's `GET /v1/models`. Filled
    /// by the hub from the account's catalog and the workspace's models.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub model_caps: BTreeMap<String, crate::catalog::GatewayModelCaps>,
}

impl AccountView {
    /// Whether the hub keeps this account up: renews its credential, reads
    /// its limits and asks for its models. False for a direct sign-in of a
    /// harness pill ships ([`crate::api::has_account_harness`]) that no
    /// added harness runs on (`harnesses` worked out by the hub and empty:
    /// each is on pill-router or an API provider), so nothing races
    /// pill-router for its single-use refresh token and no member is asked
    /// to sign it in again. True for every other: an API key, one leased
    /// (never renewed or read anyway), one of a provider pill knows no
    /// harness of, and one whose `harnesses` were not worked out
    /// (`only_harnesses` off: a gateway run alone).
    pub fn sign_in_in_use(&self) -> bool {
        !(self.kind == AccountKind::SignIn
            && !self.leased
            && self.only_harnesses
            && crate::api::has_account_harness(&self.provider)
            && self.harnesses.is_empty())
    }
}

impl Account {
    /// The account as a picker sees it, with what was worked out for it.
    pub fn view(&self, threads: u32) -> AccountView {
        AccountView {
            name: self.name.clone(),
            provider: self.provider.clone(),
            kind: self.kind,
            format: self.format.clone(),
            address: self.address.clone(),
            credential: self.credential.clone(),
            key_in: self.key_in.clone(),
            models: self.models.clone(),
            state: self.state,
            cause: self.cause.clone(),
            until: self.until,
            locks: self.locks.clone(),
            windows: self.windows.clone(),
            billed_by_use: self.billed_by_use,
            threads,
            created_rev: self.created_rev,
            renew_lead_ms: None,
            harnesses: Vec::new(),
            only_harnesses: false,
            withheld: Default::default(),
            leased: self.leased,
            model_caps: BTreeMap::new(),
        }
    }
}

/// What was learned about an account from a provider's answer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "learned", rename_all = "snake_case")]
pub enum Learned {
    /// It cannot serve this model until then.
    Locked {
        model: String,
        until: Millis,
        cause: String,
    },
    /// It is limited as a whole. `until` is empty when no end is known.
    Limited {
        #[serde(default)]
        until: Option<Millis>,
        cause: String,
    },
    /// Its credential was refused, and a new one could not be had.
    SignIn { cause: String },
}

/// How a sign-in is carried out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SignInShape {
    /// The person signs in anywhere and pastes back what the provider
    /// shows.
    Paste,
    /// The person enters a short code on the provider's site.
    DeviceCode,
    /// The provider sends the browser back to the machine it is on, where
    /// a helper catches it.
    LocalReturn,
    /// The harness on the account's node signs in itself and keeps the sign-in there; the hub
    /// only relays the address to open. Nothing is handed in through the hub.
    ///
    /// The harness on the account's node signs in itself and keeps the
    /// sign-in there. The node gives the hub the address to open, which the
    /// hub holds and sends to the member's devices as for any sign-in, and
    /// says how it ended. Nothing is handed in through the hub.
    OnNode,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SignInState {
    /// Waiting for the person, or for the helper.
    Waiting,
    /// What was pasted or caught is with the provider.
    Checking,
    Done,
    Failed,
    Lapsed,
}

/// What catches a local return on the machine the browser is on, and
/// passes it to the hub.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SignInHelper {
    /// A node on that machine.
    Node { node: NodeId },
    /// The desktop shell on that machine.
    Device { device: DeviceId },
}

/// A sign-in in progress for an account, keyed by the account's name. It
/// lets one device start and another finish.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SignIn {
    /// The account, by name.
    pub account: String,
    pub shape: SignInShape,
    pub state: SignInState,
    pub lapses_at: Millis,
    /// The helper the member named when they started the sign-in. The hub
    /// finishes it for that helper; nobody else but a member may.
    #[serde(default)]
    pub helper: Option<SignInHelper>,
    /// Why it failed, when it did.
    #[serde(default)]
    pub cause: Option<String>,
    pub started: Stamp,
    pub rev: Revision,
    pub created_rev: Revision,
}

impl SignIn {
    /// The link a member opens to finish an account's sign-in: a client
    /// shows the sign-in it names.
    pub fn link(account: &str) -> String {
        let mut out = String::from("pill://sign-in/");
        for byte in account.bytes() {
            if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
                out.push(byte as char);
            } else {
                out.push_str(&format!("%{byte:02X}"));
            }
        }
        out
    }
}

/// Whether a harness is the workspace's yet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HarnessStatus {
    /// Shipped as a default and not added: setup offers it, and nothing
    /// installs it or runs in it.
    Available,
    /// A member added it.
    #[default]
    Added,
}

/// A harness the workspace runs, keyed by its name.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Harness {
    pub name: String,
    /// Available or added. A row from before this field is added.
    #[serde(default)]
    pub state: HarnessStatus,
    /// Its picture, by where it is kept. Given when the harness is added;
    /// the product ships no harness and no picture.
    #[serde(default)]
    pub icon: Option<String>,
    /// The version every node should have.
    pub version: String,
    /// Where it comes from.
    #[serde(default)]
    pub from: String,
    /// What a node writes before a run: the hub's address, how long to
    /// wait, the names of models.
    #[serde(default)]
    pub settings: BTreeMap<String, String>,
    /// Why a harness pill no longer runs could not be taken out at the
    /// hub's start (tried again at the next one). None otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retire_failed: Option<String>,
    pub rev: Revision,
    pub created_rev: Revision,
}

// ------------------------------------------------------------------- thread

/// The account a thread's model requests go through.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BoundAccount {
    /// The account, by name.
    pub name: String,
    pub since: Millis,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ThreadState {
    Running,
    Warm,
    Asleep,
    Queued,
    Parked,
    Archived,
}

impl ThreadState {
    pub fn as_str(&self) -> &'static str {
        match self {
            ThreadState::Running => "running",
            ThreadState::Warm => "warm",
            ThreadState::Asleep => "asleep",
            ThreadState::Queued => "queued",
            ThreadState::Parked => "parked",
            ThreadState::Archived => "archived",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ThreadOrigin {
    Member {
        member: MemberId,
    },
    /// A discussion the hub opened for Hive, named by what happened, when
    /// the work had no discussion to come from.
    Hub {
        why: String,
        /// A one-shot thread the hub opened for itself (a Hive check-in to
        /// place ready work): never listed with the project's discussions,
        /// never an outcome's keeper, archived once its turn ends cleanly.
        /// A board watch for good (no `once`, no `until_closed`), a board
        /// schedule repeating for good (`every`, no `until`, no
        /// `times_left`) or a live routine turning in it that keeps it past
        /// a completed or failed turn shows it (false, `scope` cleared): a
        /// discussion with Hive from then on.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        #[schemars(skip)]
        hidden: bool,
        /// What a hidden worker reacts to: one item, one outcome, or the
        /// project as a whole (its periodic check-in). At most one live
        /// hidden worker per scope; distinct scopes run side by side. None
        /// on a thread opened before scopes, read as the project's.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(skip)]
        scope: Option<ReactionScope>,
    },
    Channel {
        channel: String,
        contact: ContactId,
    },
    Routine {
        routine: RoutineId,
        /// The member talks in it: a routine's one kept thread, or a project's discussion with
        /// Hive. A routine's thread is still never listed with the member's.
        ///
        /// The member talks in it (it takes messages): the one thread a
        /// routine keeps, or a project's discussion with Hive. A fresh Home
        /// thread each run does not. Whatever it says, a routine's thread
        /// is never listed with the member's threads or a project's
        /// discussions: it is read from the routine (Latest and History).
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        listed: bool,
    },
    Thread {
        thread: ThreadId,
    },
    Import {
        from: String,
    },
    /// Started by a Sidebar Page (a View) while a member viewed it ("via
    /// view"): no member's own, and no member it speaks for (schema 11).
    Page {
        page: SidebarPageId,
    },
}

/// The title and `why` of a check-in the hub opens with a project's Hive.
pub const HIVE_CHECK_IN: &str = "Hive check-in";

impl ThreadOrigin {
    /// A one-shot thread the hub opened for itself, hidden from the member.
    pub fn is_hidden_hub(&self) -> bool {
        matches!(self, ThreadOrigin::Hub { hidden: true, .. })
    }

    /// A worker the hub started on one item itself (hub-direct dispatch):
    /// shown, in that item's role, and never a discussion nor a Hive worker.
    pub fn is_dispatched_worker(&self) -> bool {
        matches!(self, ThreadOrigin::Hub { hidden: false, scope: Some(ReactionScope::Item { .. }), .. })
    }

    /// The scope a hub-opened thread reacts to, as recorded: `None` for
    /// any other origin, and for a hub thread opened before scopes.
    pub fn hub_scope(&self) -> Option<&ReactionScope> {
        match self {
            ThreadOrigin::Hub { scope, .. } => scope.as_ref(),
            _ => None,
        }
    }
}

/// What a hidden Hive worker the hub opens reacts to. Events on one item
/// or one outcome fold into that scope's worker; events on distinct items
/// and outcomes get workers of their own, side by side. The project's
/// periodic check-in (and work no single item or outcome names) is the
/// project's scope.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ReactionScope {
    Item { item: ItemId },
    Outcome { outcome: OutcomeId },
    Project { project: ProjectId },
}

/// Who gave a thread its title.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NamedBy {
    /// From its first message, or not yet.
    #[default]
    Auto,
    Member,
    Hive,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ParentAs {
    /// Works for its parent.
    Helper,
    /// Takes over from its parent.
    Handoff,
    /// A member forked this thread from its parent (`thread.fork`): a
    /// thread of its own that began with a copy of the parent's
    /// conversation. Never a helper ([`helper_parent`] is None for it: it is
    /// listed and walked for read-only roles as any thread of its own is),
    /// and never a handoff. Its source never waits on it, and its end is
    /// told to nobody ([`waited_parent_of`] is None for it). Only
    /// `thread.fork` makes one: no caller names it in `thread.create`, so
    /// no tool's schema offers it.
    #[schemars(skip)]
    Fork,
}

/// How a parent is woken by its helpers.
///
/// As `thread.wait_helpers` and `hub.helper_wanted`'s `wait_mode` set it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HelperWaitMode {
    /// Wake the parent incrementally as each waited helper finishes or fails (default).
    #[default]
    Each,
    /// Wait until every helper in `waits_on_helpers` has finished or been cancelled.
    All,
    /// Wake on the first to settle; the rest are let go.
    Any,
}

impl HelperWaitMode {
    pub fn is_default(&self) -> bool {
        matches!(self, Self::Each)
    }
}

/// The most turns a parent keeps of those it was told ended
/// ([`Thread::helper_turns_told`]).
pub const HELPER_TURNS_TOLD_MOST: usize = 64;

/// The most blocks a parent keeps of those it was told
/// ([`Thread::helper_blocks_told`]).
pub const HELPER_BLOCKS_TOLD_MOST: usize = 64;

impl Thread {
    /// At rest with nothing of its own row that will run it: no turn,
    /// nothing queued, not archived, not snoozed, not waiting on helpers or a
    /// peer, and no background work of its harness. What other rows may
    /// still wake it (an ask, a wake, a job, a board watch or schedule) is
    /// the record's to read. The hub's orphaned-claim watchdog's rule: a
    /// snoozed thread's claim is left be.
    pub fn rests(&self, now: Millis) -> bool {
        self.rests_for_join() && self.snoozed_until.is_none_or(|until| until <= now)
    }

    /// At rest as [`Thread::rests`] says, a snooze aside: the record's join
    /// on a thread its parent waits on. A snooze only keeps a thread out of
    /// sight and from being nudged; it never runs it again, so a finished
    /// thread that is snoozed is settled, and its parent is told.
    pub fn rests_for_join(&self) -> bool {
        matches!(self.state, ThreadState::Warm | ThreadState::Asleep)
            && self.turn.is_none()
            && self.queued.is_empty()
            && self.waits_on_helpers.is_empty()
            && !self.helper_wait_indefinite
            && self.waiting_on.is_none()
            && !self.holds_work
    }
}

/// The most changed files a settlement report keeps ([`SettlementFacts`]).
pub const SETTLEMENT_FILES_MOST: usize = 20;
/// The most closed items and deliverables a settlement report keeps.
pub const SETTLEMENT_ROWS_MOST: usize = 20;

/// What a delegated thread's turn verifiably left behind, observed at run
/// time rather than said by the thread: the files its turn changed (from
/// its transcript), the items it closed and the deliverables it made, for
/// any project (writing, research, ops or code). `git` is additive: only
/// when its working folder is a local Git repository, and never an error
/// when it is not.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SettlementFacts {
    /// The turn the facts are of. A report only uses facts of the last turn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<TurnId>,
    /// Files its turn changed, at most [`SETTLEMENT_FILES_MOST`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changed_files: Vec<String>,
    /// Changed files past the cap, counted.
    #[serde(default, skip_serializing_if = "is_zero_usize")]
    pub more_files: usize,
    /// Items it closed, at most [`SETTLEMENT_ROWS_MOST`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub closed_items: Vec<ItemId>,
    /// Deliverables made in or for it, by name, at most [`SETTLEMENT_ROWS_MOST`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deliverables: Vec<String>,
    /// Its working folder's Git state, when it is a local Git repository.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git: Option<GitSettlementFacts>,
}

fn is_zero_usize(n: &usize) -> bool {
    *n == 0
}

/// A working folder's Git state as observed when a turn settled.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct GitSettlementFacts {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head_sha: Option<String>,
    /// Tracked files with uncommitted changes, or untracked files, exist.
    #[serde(default)]
    pub dirty: bool,
    #[serde(default)]
    pub untracked_count: usize,
}

impl SettlementFacts {
    /// Whether it says nothing.
    pub fn is_empty(&self) -> bool {
        self.changed_files.is_empty() && self.more_files == 0 && self.closed_items.is_empty() && self.deliverables.is_empty() && self.git.is_none()
    }

    /// The compact lines a parent is told, none when there is nothing:
    /// what changed, closed and was made, the Git state, and a warning
    /// when uncommitted edits are there.
    pub fn summary(&self) -> Option<String> {
        if self.is_empty() {
            return None;
        }
        let mut parts: Vec<String> = Vec::new();
        if !self.changed_files.is_empty() || self.more_files > 0 {
            let mut files = self.changed_files.join(", ");
            if self.more_files > 0 {
                files.push_str(&format!(" (+{} more)", self.more_files));
            }
            parts.push(format!("changed_files=[{files}]"));
        }
        if !self.closed_items.is_empty() {
            let items: Vec<&str> = self.closed_items.iter().map(|id| id.as_str()).collect();
            parts.push(format!("closed_items=[{}]", items.join(", ")));
        }
        if !self.deliverables.is_empty() {
            parts.push(format!("deliverables=[{}]", self.deliverables.join(", ")));
        }
        if let Some(git) = &self.git {
            parts.push(format!(
                "git: branch={}, head={}, dirty={}, untracked={}",
                git.branch.as_deref().unwrap_or("?"),
                git.head_sha.as_deref().unwrap_or("?"),
                git.dirty,
                git.untracked_count
            ));
        }
        let mut out = format!("Verified settlement: {}.", parts.join("; "));
        if let Some(git) = self.git.as_ref().filter(|git| git.dirty) {
            out.push_str(&format!(
                " Warning: working folder has uncommitted changes (branch={}, dirty=true, untracked={}).",
                git.branch.as_deref().unwrap_or("?"),
                git.untracked_count
            ));
        }
        Some(out)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadParent {
    pub thread: ThreadId,
    #[serde(rename = "as")]
    pub parent_as: ParentAs,
}

/// How far up its helper parents a thread's read-only role is looked for
/// ([`reads_only_through_helpers`]).
pub const HELPER_WALK_LIMIT: usize = 16;

/// Whether a thread only reads: its role does, or it helps (as
/// [`ParentAs::Helper`]) a thread that does, up to [`HELPER_WALK_LIMIT`]
/// threads up. A chain that still goes on past that reads as read-only
/// (fail closed), so a reader's helper is never let edit for nesting deep.
/// `look` gives a thread's role (whether it only reads) and its helper
/// parent, if it has one; None for a thread not found, which ends the walk.
/// The hub's (`runner::reads_only_of`) and the record's
/// (`reduce::ask::reads_only`) one rule.
pub fn reads_only_through_helpers<E>(thread: &ThreadId, mut look: impl FnMut(&ThreadId) -> Result<Option<(bool, Option<ThreadId>)>, E>) -> Result<bool, E> {
    let mut at = Some(thread.clone());
    for _ in 0..HELPER_WALK_LIMIT {
        let Some(id) = at.take() else { return Ok(false) };
        let Some((role_reads_only, helps)) = look(&id)? else { return Ok(false) };
        if role_reads_only {
            return Ok(true);
        }
        at = helps;
    }
    Ok(at.is_some())
}

/// The thread a helper helps: its parent when it is one's helper, never a
/// thread it was handed off from.
pub fn helper_parent(parent: Option<&ThreadParent>) -> Option<ThreadId> {
    parent.filter(|parent| parent.parent_as == ParentAs::Helper).map(|parent| parent.thread.clone())
}

/// The thread a thread's end is told to, and whether it is that thread's
/// helper: its parent (a helper's, or the thread it was handed off from),
/// else the thread that started it (`ThreadOrigin::Thread`, a thread
/// delegated with `thread.create`). None for a fork (`thread.fork`), a
/// thread of its own whose source never waits on it, and for a thread
/// nothing started. The one rule the record's joins and the hub's
/// delegation share.
pub fn waited_parent_of(thread: &Thread) -> Option<(&ThreadId, bool)> {
    if let Some(under) = &thread.parent {
        if under.parent_as == ParentAs::Fork {
            return None;
        }
        return Some((&under.thread, under.parent_as == ParentAs::Helper));
    }
    match &thread.origin {
        ThreadOrigin::Thread { thread } => Some((thread, false)),
        _ => None,
    }
}

/// A message waiting to be sent to a thread.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct QueuedMessage {
    /// Unique within the thread.
    pub id: String,
    pub text: String,
    pub by: Actor,
    pub at: Millis,
    /// The channel it came in on, by the channel's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via: Option<String>,
    /// The provider's id for it on that channel, where the line gave one:
    /// what a read receipt or a reaction is about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via_id: Option<String>,
    /// Who sent it on that channel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via_from: Option<ChannelAddress>,
    /// The name the line showed for who sent it, as the provider gave it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via_from_name: Option<String>,
    /// It came in a group by SMS, where anyone can write in someone's name:
    /// `via_from` is what it said, never proof of who sent it, so it is
    /// never told or kept as the owner's or a contact's.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub via_unproven: bool,
    /// The group it came in on there, by the provider's key: none for a
    /// 1:1 message. What is said back about it goes to the group, never
    /// to its sender alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via_group: Option<String>,
    /// What came in on that channel: a message, or a reaction or an edit
    /// (which wakes a turn but is never read or answered with typing).
    #[serde(default, skip_serializing_if = "crate::assistant::InboundEvent::is_message")]
    pub via_event: crate::assistant::InboundEvent,
    /// Files it came with, stored on the thread's place. Each turn routes
    /// them by what its model takes (`route_attachment`): natively, or as
    /// a descriptor with a path and no bytes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<crate::assistant::AttachmentMeta>,
    /// The roles, models or projects it tags, as the record checked them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mentions: Vec<crate::mention::TurnMention>,
    /// The provider's id of the message it answers on that channel (a
    /// swipe-reply, or a tap on a button under it), for a single message.
    /// None once `via_parts` holds it: each part says its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via_reply_to: Option<String>,
    /// A bounded preview of what `via_reply_to` said ([`preview_of`]), as
    /// the record remembered it or the line quoted it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via_reply_to_text: Option<String>,
    /// Two or more messages from one sender on one line joined into this
    /// one, each with its own id, what it answers and a short preview of
    /// its words, oldest first: `text` stays their words whole, and the
    /// turn is told each one apart. Empty for a single message. The newest
    /// [`VIA_PARTS_MOST`] at most.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub via_parts: Vec<ChannelMessagePart>,
    /// The routine whose run it came from: sent as the routine, by an agent
    /// in a thread a routine opened or on a turn one started, or by the hub
    /// on such an agent's doing (a board watch's wake, a told line). A turn
    /// that takes it is that routine's run's doing (invariant 9).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_routine: Option<RoutineId>,
    /// The member's direct instruction it carries: his own message, or a
    /// same-request continuation of one (his job's end to the thread that
    /// started it, a helper's settling, a peer's answer to its asker, his
    /// answer to its ask). The turn that takes it carries it
    /// ([`Thread::directed_by`]); never one a routine's run sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub directed_by: Option<DirectAuth>,
    /// Sent with the hub's local key alone while a device was paired
    /// ([`Thread::local_key`]): it carries no [`QueuedMessage::directed_by`].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub local_key: bool,
    /// The jobs whose end a hub's `job-ended:` message tells, one entry
    /// each: its `text` is rendered from them. Empty for any other.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub job_ended: Vec<JobEndedEntry>,
    /// The harness, model and effort the turn that takes it runs on, as the
    /// sender named them and the record checked them when it was queued
    /// (`thread.send` with `execution_target`). The thread switches to it
    /// between turns, as it starts the turn that takes this message: never
    /// steered into a turn running on another harness, and never joined
    /// with a message queued for another target (a target change is a hard
    /// batch boundary). None: the thread's own, as it is when its turn
    /// starts. Left out by an older record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub execution_target: Option<ExecutionTarget>,
    /// Whether `thread.send_attached` queued it (`Some(true)`): its
    /// `pill-attached` block is the hub's own. `Some(false)` for every other
    /// send; None from an older record (the app falls back to the sender).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attached: Option<bool>,
    /// The hub's word that a file of a released message has been opened
    /// (`hub.assistant_attached`), posted as that message's sender's, who
    /// said nothing by it. Set there alone and kept wherever the message
    /// goes (steered, put back, carried on), until the member it is posted
    /// as words it anew, or words of his join it. Left out by an older
    /// record ([`QueuedMessage::tells_opened_file`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub opened_file: bool,
    /// The messages of other threads a turn took with this one as it
    /// started, by id, oldest first: each was queued on its own until then,
    /// and its words are in `text` under its sender and when it was sent.
    /// Empty for a message on its own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub coalesced_ids: Vec<String>,
    /// Who sent the messages it holds, each once, the first to write first:
    /// two or more say it is no one sender's (`by` is the first's alone).
    /// Empty for a message on its own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub coalesced_from: Vec<Actor>,
    /// The thread's transcript shows it already, in these very words: a turn
    /// that took it wrote it there and failed before its harness answered,
    /// so it was put back. The turn that takes it again is handed it whole
    /// and shows it no second time ([`crate::wire::TurnMessage::silent`]),
    /// and no screen draws it as still to come. Never for words the
    /// transcript does not show: reworded, joined by others, or its thread
    /// gone on in a version that leaves it out, it is shown anew. Left out
    /// by an older record.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub in_transcript: bool,
}

/// How the id of the word that a released message's file has been opened
/// starts, while it waits where it was first queued.
pub const OPENED_FILE: &str = "opened:";

/// Whether messages joined into one were all written by
/// `thread.send_attached` ([`QueuedMessage::attached`]): only when each was
/// (`Some(true)`); anything else, an older one's `None` too, fails closed.
pub fn joined_attached(first: Option<bool>, then: Option<bool>) -> Option<bool> {
    Some(first == Some(true) && then == Some(true))
}

/// Each is optional.
///
/// Where a queued message runs ([`QueuedMessage::execution_target`]): a
/// harness, a model and an effort, each optional. A half left out is the
/// thread's own as its turn starts (a harness alone runs the thread's model
/// there; a model alone runs in the thread's harness, or the one the
/// record pairs it with). An empty effort clears the thread's own.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct ExecutionTarget {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harness: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// The speed (service tier) the thread goes on at; empty clears its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed: Option<String>,
}

impl ExecutionTarget {
    /// Whether it names nothing at all: the same as no target.
    pub fn is_empty(&self) -> bool {
        self.harness.as_deref().is_none_or(|h| h.trim().is_empty()) && self.model.as_deref().is_none_or(|m| m.trim().is_empty()) && self.effort.is_none() && self.speed.is_none()
    }

    /// Whether a turn running in `harness` is this target's harness (by
    /// harness id), or the target names none: only then may a message with
    /// it be steered into that turn.
    pub fn runs_in(&self, harness: Option<&str>) -> bool {
        match (self.harness.as_deref(), harness) {
            (None, _) => true,
            (Some(want), Some(running)) => crate::api::harness_id(want) == crate::api::harness_id(running),
            (Some(_), None) => false,
        }
    }

    /// Whether a turn running in `harness` on `model` at `effort` and
    /// `speed` already is this target: each half it names is the running
    /// one (a harness by id; a speed by its canonical name, none and
    /// `standard` alike). Only then may a message with it join that turn.
    pub fn met_by(&self, harness: Option<&str>, model: Option<&str>, effort: Option<&str>, speed: Option<&str>) -> bool {
        let canonical = |s: Option<&str>| s.and_then(crate::catalog::normalize_speed).unwrap_or(crate::catalog::STANDARD_SPEED);
        self.runs_in(harness)
            && self.model.as_deref().is_none_or(|want| Some(want) == model)
            && self.effort.as_deref().is_none_or(|want| want.trim().eq_ignore_ascii_case(effort.unwrap_or_default().trim()))
            && self.speed.as_deref().is_none_or(|want| canonical(Some(want)) == canonical(speed))
    }

    /// Whether two queued messages' targets put them in one batch: the
    /// same target, or neither names one. A change is a hard boundary.
    pub fn same_batch(a: Option<&ExecutionTarget>, b: Option<&ExecutionTarget>) -> bool {
        let norm = |t: Option<&ExecutionTarget>| t.filter(|t| !t.is_empty()).cloned();
        norm(a) == norm(b)
    }
}

/// The most parts a joined channel message keeps apart
/// ([`QueuedMessage::via_parts`]): past it, only the newest are kept (the
/// likeliest to be answered); every message's words stay in its `text`.
pub const VIA_PARTS_MOST: usize = 64;

/// One message of several from a line joined into one queued message
/// ([`QueuedMessage::via_parts`]): a short preview of its words (never
/// them whole: those are the message's `text`), its provider id, and what
/// it answers there.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ChannelMessagePart {
    #[serde(default)]
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to_text: Option<String>,
    #[serde(default, skip_serializing_if = "crate::assistant::InboundEvent::is_message")]
    pub event: crate::assistant::InboundEvent,
    #[serde(default)]
    pub at: Millis,
}

impl ChannelMessagePart {
    /// One message of a line as a part, cleaned ([`ChannelMessagePart::cleaned`]).
    pub fn of(text: &str, id: Option<&str>, reply_to: Option<&str>, reply_to_text: Option<&str>, event: crate::assistant::InboundEvent, at: Millis) -> ChannelMessagePart {
        ChannelMessagePart { text: text.to_owned(), id: id.map(str::to_owned), reply_to: reply_to.map(str::to_owned), reply_to_text: reply_to_text.map(str::to_owned), event, at }.cleaned()
    }

    /// The part as it is kept, whoever wrote it: its words a preview
    /// ([`preview_of`], empty for none), ids trimmed and none when blank,
    /// and what it answers said only beside an id it answers.
    pub fn cleaned(self) -> ChannelMessagePart {
        let id_of = |id: Option<String>| id.map(|id| id.trim().to_owned()).filter(|id| !id.is_empty());
        let reply_to = id_of(self.reply_to);
        ChannelMessagePart {
            text: preview_of(&self.text).unwrap_or_default(),
            id: id_of(self.id),
            reply_to_text: reply_to.as_ref().and(self.reply_to_text.as_deref()).and_then(preview_of),
            reply_to,
            event: self.event,
            at: self.at,
        }
    }
}

/// Parts as they came from outside the record's own joining (a fold, a
/// steer's event): each cleaned, the newest [`VIA_PARTS_MOST`] kept.
pub fn cleaned_parts(parts: Vec<ChannelMessagePart>) -> Vec<ChannelMessagePart> {
    joined_parts(Vec::new(), parts.into_iter().map(ChannelMessagePart::cleaned).collect())
}

impl QueuedMessage {
    /// Whether it only tells that a released message's file has been opened
    /// ([`QueuedMessage::opened_file`]): the hub's word, whoever it is
    /// posted as. One queued by a record from before it was marked is known
    /// by its id, while nobody has worded it anew.
    pub fn tells_opened_file(&self) -> bool {
        self.opened_file || (self.id.starts_with(OPENED_FILE) && self.directed_by.is_none() && !self.local_key)
    }

    /// As it leaves the queue, marked by itself and no more by its id
    /// ([`QueuedMessage::tells_opened_file`]): whatever joins it from here,
    /// `opened_file` alone says what it is.
    pub fn taken(mut self) -> QueuedMessage {
        self.opened_file = self.tells_opened_file();
        self
    }

    /// Whose word it is to the turn that takes it: its sender's, or the
    /// hub's where it only tells that the member's file was opened. A
    /// contact's stays theirs: what is in their file is theirs to answer for.
    pub fn word(&self) -> &crate::Actor {
        match &self.by {
            crate::Actor::Member { .. } if self.tells_opened_file() => &crate::Actor::Hub,
            by => by,
        }
    }

    /// The messages it is, apart, oldest first: its parts when it joins
    /// several, else itself as one, its words a preview.
    pub fn channel_parts(&self) -> Vec<ChannelMessagePart> {
        if !self.via_parts.is_empty() {
            return self.via_parts.clone();
        }
        vec![ChannelMessagePart::of(&self.text, self.via_id.as_deref(), self.via_reply_to.as_deref(), self.via_reply_to_text.as_deref(), self.via_event, self.at)]
    }

    /// Its parts set to `parts` (as [`joined_parts`] made them): a single
    /// message's id and what it answers stay on the message itself, and
    /// once there are several each part says its own, and the message
    /// none ([`QueuedMessage::via_reply_to`]).
    pub fn set_channel_parts(&mut self, parts: Vec<ChannelMessagePart>) {
        if parts.len() < 2 {
            self.via_parts = Vec::new();
            if let Some(one) = parts.into_iter().next() {
                self.via_reply_to = one.reply_to;
                self.via_reply_to_text = one.reply_to_text;
            }
            return;
        }
        self.via_parts = parts;
        self.via_reply_to = None;
        self.via_reply_to_text = None;
    }

    /// Forgets the messages it joined apart, and what it answers: for a
    /// message whose words were added to by something else (the hub's
    /// carry-on), which its parts no longer tell whole.
    pub fn forget_channel_parts(&mut self) {
        self.via_parts = Vec::new();
        self.via_reply_to = None;
        self.via_reply_to_text = None;
    }
}

/// Two runs of parts as one, `earlier` first, held to the newest
/// [`VIA_PARTS_MOST`]: the oldest past it are let go (their words stay in
/// the message's `text`), so a row never grows without bound and the
/// newest, likeliest to be answered, keep their ids.
pub fn joined_parts(earlier: Vec<ChannelMessagePart>, later: Vec<ChannelMessagePart>) -> Vec<ChannelMessagePart> {
    let mut all = earlier;
    all.extend(later);
    let over = all.len().saturating_sub(VIA_PARTS_MOST);
    all.drain(..over);
    all
}

/// The most characters a message's preview runs to ([`preview_of`]).
pub const PREVIEW_CHARS: usize = 120;

/// A message's words as a short preview a turn's note may quote, or none
/// for words with nothing in them: one line (every run of whitespace one
/// space), with no control or invisible direction character, brackets
/// made parentheses and double quotes single ones (so a preview never
/// ends the note it is quoted in, nor reads as a note of its own), at
/// most [`PREVIEW_CHARS`] characters, cut with `…`.
pub fn preview_of(text: &str) -> Option<String> {
    let cleaned: String = text
        .chars()
        .filter_map(|c| match c {
            '[' => Some('('),
            ']' => Some(')'),
            '"' => Some('\''),
            c if c.is_whitespace() => Some(' '),
            c if c.is_control() || crate::invisible::hidden(c, crate::invisible::Joiners::Allowed) => None,
            c => Some(c),
        })
        .collect();
    let one_line = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    if one_line.is_empty() {
        return None;
    }
    if one_line.chars().count() <= PREVIEW_CHARS {
        return Some(one_line);
    }
    let mut cut: String = one_line.chars().take(PREVIEW_CHARS - 1).collect();
    cut.truncate(cut.trim_end().len());
    cut.push('…');
    Some(cut)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ContextUse {
    pub used: u64,
    pub limit: u64,
    /// The use at which it compacts.
    #[serde(default)]
    pub compacts_at: Option<u64>,
}

/// The machine of the Isolated VM a helper runs in, where its row's `node` is
/// another ([`Thread::turn_vm_host`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PlacedVmHost {
    /// This one.
    On(NodeId),
    /// Not known: never taken for the one its row or its target names.
    Unknown,
}

/// The index row of a thread. Its transcript is stored separately.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Thread {
    pub id: ThreadId,
    /// Empty for a thread outside any project.
    #[serde(default)]
    pub project: Option<ProjectId>,
    /// Its short name on the board: `role-xy` (`workhorse-4f`). Given once
    /// when the thread is made, unique in the workspace, never recomputed:
    /// renaming or moving its role leaves it as it is.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub handle: String,
    /// Its username colour on the board: an index into ten hues.
    #[serde(default, skip_serializing_if = "is_zero_hue")]
    pub hue: u8,
    #[serde(default)]
    pub title: String,
    /// Who gave it its title. Hive does not rename over a member's name.
    #[serde(default)]
    pub named_by: NamedBy,
    /// True when the hub itself (the Naming model or first-turn fallback)
    /// gave `title`, while `named_by` remains `NamedBy::Hive` for
    /// rollback compatibility. Cleared whenever a member or agent gives
    /// the thread a title.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub title_by_hub: bool,
    /// The ask this thread was opened to discuss, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask: Option<AskId>,
    #[serde(default)]
    pub role: Option<RoleId>,
    /// The model it runs on now. The hub writes it when the thread is
    /// made and whenever a turn starts on another, so a client never
    /// works it out.
    #[serde(default)]
    pub model: Option<String>,
    /// The harness it runs in now, written with the model.
    #[serde(default)]
    pub harness: Option<String>,
    /// The source a multi-source harness (OpenCode, Pi) runs its model on:
    /// `account`, `pill_router` or `api:<provider>`, where the same model
    /// is on several of them ([`crate::api::resolve_turn_auth`]). None: the
    /// first of its sources that serves the model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// The effort its turns ask of its model (`low`, `high`, ...): its
    /// own, chosen by the member (`thread.create`, `thread.handoff`) or by
    /// the thread that started it (`thread.create`). None: it inherits,
    /// each turn, its role's, the
    /// Assistant's or the workspace default model's, else the model's own
    /// default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// The speed (service tier) its turns ask, its own pick (`standard` too),
    /// on whichever model a turn runs, its fallbacks' included: one its
    /// model offers. None: `standard` where it chose its model (`chosen`);
    /// else whoever owns the model the turn runs on (its role's fallback,
    /// its role on the role's model, the Assistant, the default), whose
    /// None is `standard`. Clamped down to what the model offers as each
    /// turn starts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed: Option<String>,
    /// Its model and harness were chosen for this thread, by the member
    /// or by the thread that started it, so its role's do not apply.
    #[serde(default)]
    pub chosen: bool,
    /// One of the Assistant's threads (its own, or a contact's
    /// conversation outside any project) that goes on with the Assistant's
    /// model (`workspace.set_assistant_model`, else the default model):
    /// each turn starts on it, and moving that model moves the thread's row
    /// between its turns. `Some(false)`: the member chose it another
    /// (`thread.handoff`), and it stays. None: a thread made before this was
    /// kept, decided by the first move.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follows_assistant: Option<bool>,
    #[serde(default)]
    pub place: Option<PlaceId>,
    /// The files and folders its task needs, as Hive said when it started
    /// it, or the member let it read (`thread.allow_paths`): what it may
    /// read on any connected node through the hub. Absolute or under the
    /// home folder.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
    /// Paths the member let it read on one node alone: a read past its
    /// task's paths asks for that node only (`thread.allow_paths` with
    /// `node`). Never passed on to the threads or items it makes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub node_paths: Vec<crate::node_files::NodePath>,
    /// Those of `paths` the member let it read himself (`thread.allow_paths`
    /// with no `node`, or named as he started it), and those its starter had
    /// so: what counts under [`FolderAccessMode::FineGrained`]. The rest of
    /// `paths` may be what a thread named for itself (an item it filed, then
    /// claimed), which grants nothing there. A thread from before has none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub granted_paths: Vec<String>,
    #[serde(default)]
    pub node: Option<NodeId>,
    /// The cloud sandbox provider it lives in, when it lives on no machine
    /// (`node`, never both): the provider of the last turn it ran in a cloud
    /// sandbox of its own (`hub.turn_started` naming no node). Unlike
    /// `turn_sandbox_provider`, kept between turns, so a role's, a
    /// project's or the workspace's target moved to a machine never pulls
    /// it out of its sandbox (`targets::effective_for_bound`); gone once a
    /// turn runs on a machine or at a place. Only its own target moves it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox_provider: Option<SandboxProviderId>,
    /// The template (or base) a cloud sandbox made for it starts from, as
    /// it was started with (`thread.create`). None: its provider's default
    /// ([`crate::places::SandboxProvider::default_image`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox_image: Option<String>,
    pub state: ThreadState,
    /// The account it is bound to, and since when.
    #[serde(default)]
    pub account: Option<BoundAccount>,
    pub origin: ThreadOrigin,
    #[serde(default)]
    pub parent: Option<ThreadParent>,
    /// Linked outcomes.
    #[serde(default)]
    pub outcomes: Vec<OutcomeId>,
    /// Messages waiting to be sent, in order.
    #[serde(default)]
    pub queued: Vec<QueuedMessage>,
    /// The command each of `queued` a member sent (`thread.send`) came
    /// with, by the message's id: what tells a device the copy of its own
    /// send from the same words sent from another device, or put back by
    /// the hub. Names only messages still waiting.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sent_with: BTreeMap<String, crate::CommandId>,
    #[serde(default)]
    pub context: Option<ContextUse>,
    #[serde(default)]
    pub pinned: bool,
    /// Kept out of auto-settle by the member's `Don't auto settle`
    /// (`thread.set_auto_settle`): the sweep passes it by while set; it is
    /// still settled by hand, and kept when it is brought back. Left out
    /// of its JSON when false, so older rows read as before.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_auto_settle: bool,
    /// Its own prompt cache lifetime on Claude Code
    /// (`thread.set_prompt_cache_ttl`), over its role's. None: its role's,
    /// else the CLI's own choice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_cache_ttl: Option<PromptCacheTtl>,
    /// Where the member put it among its list: its project's discussions,
    /// or with no project the Home threads (`thread.reorder`). None: not
    /// placed, so it shows above the placed ones, the last one bumped
    /// first ([`Thread::bumped_rev`]). Cleared when it moves to another
    /// project or to Home, and when a member writes in it unpinned.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rank: Option<Rank>,
    /// The revision that last put it on top of its list's unplaced threads:
    /// its making, a move to another list, or a member's new message in it
    /// while unpinned. Nothing an agent or the hub does moves it. None: a
    /// row from before this, which sorts below those that have one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bumped_rev: Option<Revision>,
    #[serde(default)]
    pub snoozed_until: Option<Millis>,
    #[serde(default)]
    pub last_seq: u64,
    #[serde(default)]
    pub last_line: String,
    #[serde(default)]
    pub last_at: Option<Millis>,
    /// Whether its harness holds live background work now (commands or tool
    /// calls left running, or agents of its own), as its node last said
    /// (`hub.thread_holds_work`). Such a thread is never auto-settled.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub holds_work: bool,
    /// What it holds its node can leave draining while it goes on in another
    /// harness (NH-3, [`crate::command::ThreadHoldsWork::drains`]): a move
    /// of its queue's head to another harness goes on over it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub holds_work_drains: bool,
    /// Where its harness session stands: when it began, whether a
    /// rotation is asked for, how many times it rotated
    /// ([`crate::rotation`]). Flattened, every field defaulting: a row from
    /// before reads as a first session.
    #[serde(default, flatten)]
    pub rotation: crate::rotation::SessionRotation,
    /// The floor of its inactivity for auto-settle, set when it is brought
    /// back (`thread.unarchive`) or its background work ends: either gives it
    /// a fresh window without moving `last_at`, which lists show.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settle_after_at: Option<Millis>,
    /// The place it is pinned to, if any.
    #[serde(default)]
    pub pinned_place: Option<PlaceId>,
    /// The turn it wants, waits for or runs now. Empty between turns.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<TurnId>,
    /// When it started running the turn it runs now: set by the record
    /// whenever the thread is written running without it, and gone once it
    /// is written in any other state. A client says how long a turn has run
    /// from it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub running_since: Option<Millis>,
    /// The message the turn running now took, as the hub says it handed
    /// the node (`hub.turn_started`, a carry-on included), while that is
    /// still known: until the hub says the node has it (`hub.queued_sent`)
    /// or the thread leaves running. Never guessed: a turn the hub has not
    /// said of yet ([`Thread::turn_unsaid`]) took none that is known.
    /// Anything else in its queue waits for a later turn, except what lines
    /// brought, which the hub steers into the turn once its node has it
    /// (`hub.steer_queued_channels`). What comes for the thread meanwhile
    /// is steered into the turn unless something of the same sender's
    /// still waits there: then it waits behind that, never ahead of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_message: Option<String>,
    /// The turn running now was let in and the hub has not said yet what
    /// it takes (`hub.turn_started`): from the thread's being written
    /// running until then, until its node has a message of it
    /// (`hub.queued_sent`), or until it leaves running. The
    /// head of its queue may be what the hub is handing it meanwhile
    /// ([`Thread::may_take`]), so nothing joins onto it or is told into
    /// it; but nothing is steered past it either, for the hub may run
    /// something else (a cut turn's carry-on) and the head waits.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub turn_unsaid: bool,
    /// Who sent the message that turn took: a member's own message lets the
    /// turn change that member's settings in the thread's scope.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_by: Option<Actor>,
    /// When a person first wrote in it (a message, a steer, an edit, or a
    /// member's message on a channel): set once and never cleared, so an
    /// agent's or the hub's discussion a member wrote in stays theirs
    /// ([`Thread::members_discussion`]) after its turn ends, whatever turns
    /// it takes later. A list reads it from the row cut to what it draws
    /// (`client::SLIM_THREAD`), where `turn_by` is gone at rest. None: no
    /// person wrote in it, or nobody has since this was kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub joined_at: Option<Millis>,
    /// Its project's "Project setup" discussion, made with the project
    /// (`project.create`): the member's from the start, whoever made the
    /// project ([`Thread::members_discussion`]). Never its origin: that
    /// stays whoever made it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub project_setup: bool,
    /// When a person last wrote in it (a message, a steer, an edit, or a
    /// member's message on a channel): the periodic check-in names the
    /// discussions a member wrote in since the last one. Kept by the hub.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_member_at: Option<Millis>,
    /// The models a member tagged in the message that turn took, or in a
    /// steer into it: his choice for the parts it names. Only a member's
    /// own tags are kept, never another thread's; gone when the turn ends.
    /// They gate nothing: a thread chooses the model of a thread it starts
    /// itself.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub granted_models: Vec<crate::mention::TurnMention>,
    /// A member's turn cut short while the thread waited in the queue for a
    /// resource (`hub.turn_cut`): whom it was for and the models his tags
    /// chose. The turn that takes the cut turn's carry-on (`message`) is his
    /// again; gone once that turn is wanted, or once no carry-on waits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cut_for: Option<CutFor>,
    /// How its last turn ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_turn: Option<TurnOver>,
    /// When its wait for a turn was last taken out of the queue
    /// (`queue.cancel`), or its turn stopped as it waited there with a
    /// notice of the hub's to take, which is kept (`thread.interrupt`),
    /// while a message queued by then still waits and no turn has run since:
    /// what is left in `queued` from before it rests there until someone
    /// acts, so a device draws it as queued rather than as about to start,
    /// and the hub counts no turn of it as coming.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wait_cancelled_at: Option<Millis>,
    /// The turn running now went quiet: when it was nudged, and when it was
    /// called stuck.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quiet: Option<Quiet>,
    /// Questions other threads of the project asked it directly, not yet
    /// answered (`thread.ask_peer`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub peer_questions: Vec<PeerQuestion>,
    /// The running turn waits for the answer to a blocking question it
    /// asked another thread, until a time or with no end of its own
    /// ([`PeerWait::NO_END`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting_on: Option<PeerWait>,
    /// The helpers it handed work to and waits on: one the hub started for
    /// it once its turn ended, one it started itself with a message
    /// (`thread.create` with `first_message`, or its own `thread.send`),
    /// waited on at once, and those it named (`thread.wait_helpers`); each
    /// one's answer wakes it, or only the last one's when it waits for all
    /// ([`HelperWaitMode`]). One archived, removed or stopped before its
    /// turn starts is waited on no more.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub waits_on_helpers: Vec<ThreadId>,
    /// How its helpers wake it: as each one ends (the default), or only
    /// once all it waits on have (`thread.wait_helpers`).
    #[serde(default, skip_serializing_if = "HelperWaitMode::is_default")]
    pub helper_wait_mode: HelperWaitMode,
    /// It waits on its helpers with no end (`thread.wait_helpers` with
    /// `indefinite`): parked, it is never auto-settled nor archived as an
    /// idle check-in, and any helper of its own that ends wakes it, listed
    /// in `waits_on_helpers` or not. Cleared by `thread.wait_helpers`
    /// (`clear`, or `indefinite: false`) or when it is archived.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub helper_wait_indefinite: bool,
    /// It awaits word of its helpers across its turns: set while it waits
    /// on any (or waits indefinitely) once it parked, was woken by one,
    /// started a helper itself with a message (at once, its turn still
    /// running), or said so (`thread.wait_helpers`). A helper that ends
    /// while it runs is then told to its next turn, never dropped; one the
    /// hub started and ended within a turn it never parked in (a
    /// synchronous subagent) tells it nothing.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub helper_wait_armed: bool,
    /// Helpers that ended while it waits for all ([`HelperWaitMode::All`])
    /// and others still ran, oldest first: it is told of them, with the
    /// one that ends last, whatever turns it runs in between; or at once
    /// when it switches to `each`, or when the last one it waits on is
    /// cancelled. Cleared by `thread.wait_helpers` `clear` and archiving.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub helper_answers_pending: Vec<ThreadId>,
    /// The member's word each of [`Thread::helper_answers_pending`] carried
    /// up when it ended, one entry per helper that carried one: the
    /// answers told together carry it only when every one did
    /// (`direct::joined`), so a pending helper with no entry here carries
    /// none (fail closed). Cleared with the answers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub helper_answers_pending_directed: Vec<HelperDirected>,
    /// Woken at once when a thread it waits on is blocked: held up by an ask
    /// (a blocking one, or its harness's own), says its item is stuck, or
    /// fails (`thread.wait_helpers` `wake_on_blocked`), even when it waits
    /// for all.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub helper_wake_on_blocked: bool,
    /// When its wait on threads times out (`thread.wait_helpers`
    /// `timeout_ms`): the hub wakes it then with where each still stands.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub helper_wait_until: Option<Millis>,
    /// What its last turn verifiably left behind, as the hub observed it
    /// when the turn settled ([`SettlementFacts`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settlement: Option<SettlementFacts>,
    /// The turns of threads it waits on that it was already told ended,
    /// newest last, at most [`HELPER_TURNS_TOLD_MOST`]: naming one of those
    /// threads again never tells it of the same turn twice.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub helper_turns_told: Vec<TurnId>,
    /// The blocks of threads it waits on that it was already told of
    /// (`wake_on_blocked`), newest last, at most
    /// [`HELPER_BLOCKS_TOLD_MOST`]: `ask:<ask>` for an ask one raised,
    /// `stuck:<item>:<at>` for an item one said is stuck. Waiting again, or
    /// a turn that ends still blocked on the same ask or stuck item, never
    /// tells it twice; a new ask or a new word that an item is stuck does.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub helper_blocks_told: Vec<String>,
    /// On a helper: the parent's turn it was asked for in
    /// (`hub.helper_wanted` while the parent ran), until its own turn ends.
    /// Ending within that same parent turn it tells its parent nothing:
    /// the parent's harness had it as a synchronous subagent. Cleared when
    /// the parent names it in `thread.wait_helpers` `helpers`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub helper_of_turn: Option<TurnId>,
    /// Where its next reply goes out: the channel and the address the last
    /// message from a channel came from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_on: Option<ReplyOn>,
    /// The channel conversation the turn running now answers, when it is a
    /// channel turn ([`Thread::channel_turn_of`]). Its asks still reach
    /// Needs you: the thread tells the owner of them on that channel itself
    /// (`channel_send`), never the hub. None for a turn the member
    /// started in the app, whatever `reply_on` still says, and when no turn
    /// runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_reply_on: Option<ReplyOn>,
    /// Whether the turn is one a peer's question started on a contact's
    /// conversation (Assistant Hive Mind S2): bound to no line, it sends on
    /// none and takes no line's message into it, through a carry-on of it
    /// too. Said again as each other turn is derived from its queue.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[schemars(skip)]
    pub peer_turn: bool,
    /// The provider's ids of the last messages heard on channels, each with
    /// the conversation it came in on (the sender 1:1, the group in a
    /// group) and a short preview of its words, newest last, at most
    /// [`HEARD_MOST`]: the only messages it may react to, and, with those
    /// it sent there ([`Thread::sent`]), thread a reply onto.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub heard: Vec<HeardMessage>,
    /// The messages it sent on channels that went out, by the provider's
    /// id, with the line, the address each went to and a short preview of
    /// its words, newest last, at most [`SENT_MOST`]: the only messages it
    /// may edit or take back, and a reply may thread onto.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sent: Vec<SentMessage>,
    /// Kept for records that hold it: the last turn an older hub sent the
    /// answer of by itself (`hub.reply_sent`). Nothing writes it now; a
    /// thread sends on a channel only with `channel.send`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_sent: Option<TurnId>,
    /// The contacts it wrote to on a channel (`channel.send`): whether it
    /// waits for their answer, and how much it wrote to them, for the
    /// record's limits on agents writing to each other.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wrote_to: Vec<WroteTo>,
    /// Which of several integrations of one kind it uses, as the member
    /// answered: kept here so the choice moves with the record.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub integration_choices: Vec<IntegrationChoice>,
    /// Where it runs, as a member or its starter chose: a sandbox provider,
    /// a node's Isolated VM or a node. None: its role's, else its
    /// project's, else the workspace's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<crate::targets::ExecTarget>,
    /// Whose word last settled where it runs, when that is not its
    /// `origin`'s: the thread that moved it, the member who did, or the
    /// thread a worker of the hub's was started for ([`Item::placed_by`]).
    /// A machine that takes no work from other places is weighed for that
    /// caller. Kept by the record, told to no thread.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub placed_by: Option<Actor>,
    /// How its Isolated VM reaches the network (`thread.set_vm_network`):
    /// it only narrows the node's default. None: its project's, else the
    /// node's default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vm_network: Option<crate::vm::VmNetwork>,
    /// A message-assistant session: its contact, tier and line, so Memory
    /// filters and attributes it (`context: "message_assistant"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assistant: Option<crate::assistant::AssistantSession>,
    /// Where it must run: a hard pin from its contact. It runs there or
    /// waits; it never falls back to another place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runs_at: Option<crate::assistant::RunsAt>,
    /// The structured handoff packet it was started with (`thread.create`'s
    /// `handoff` or `handoff_post`, or its claimed item's): told in its
    /// opening, a board message read again then. None: started with none.
    /// Not the `thread.handoff` command (a thread's move to another model),
    /// a child's `ParentAs::Handoff`, nor a git branch handoff.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handoff: Option<crate::handoff::StoredHandoff>,
    /// Its versions, once a member edited a message he sent: each a branch
    /// from one of his messages, the newest the one that runs. Empty: one
    /// version, never edited.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub versions: Vec<ThreadVersion>,
    /// A thread forked from another (`parent` as [`ParentAs::Fork`]): the
    /// last transcript piece of its parent it was forked at, when the
    /// member forked from a message or a turn. None for a whole thread
    /// forked, and for every thread not a fork.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forked_from_seq: Option<u64>,
    /// The folder it works in on its node: chosen when it was started, or a
    /// worktree of its own made from that folder for a thread whose role
    /// edits. None: the node gives it a folder of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// It works in `folder` itself though its role edits: whoever started it
    /// named that folder as one already its own (`thread.create`'s
    /// `worktree: false`), so its node makes it no worktree. Set as it is
    /// created and never after; no fork of it nor thread it starts takes it.
    /// While its role edits it never runs in an Isolated VM
    /// ([`crate::targets::SHARED_FOLDER_NO_VM`]); in a cloud sandbox it works
    /// in the sandbox's workspace.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shares_folder: bool,
    /// Its cloud sandbox is being made (`starting`), woken (`waking`) or
    /// given a newer `pill-node` (`updating`) for the turn running now,
    /// before that turn reaches it: said by the hub (`hub.sandbox_status`),
    /// gone once the turn reaches it, a new turn starts, or the thread
    /// leaves running.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox_status: Option<SandboxReadying>,
    /// The turn running now waits for its harness's account to be leased
    /// (a pooled account at its quota, the broker unreachable, or none free
    /// now): said by the hub (`hub.lease_wait`) each time it asks again,
    /// gone once the turn is handed on, a new turn starts, or the thread
    /// leaves running.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lease_wait: Option<LeaseWait>,
    /// The turn running now was placed in a cloud sandbox of its own: said
    /// by the hub as that turn starts (`hub.turn_started` naming no node,
    /// for a thread at no place that runs in one), gone once a turn names
    /// a node, a new turn starts, or the thread leaves running. Kept past
    /// the turn, and until the next is placed, only while its harness holds
    /// background work there (`holds_work`) and the thread is neither asleep
    /// nor archived. Unlike asking where the thread would run now, it is
    /// fixed for the turn: a target changed after it was placed changes
    /// nothing.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub turn_in_sandbox: bool,
    /// The provider whose sandbox the turn running now was placed in, when
    /// `turn_in_sandbox`: said by the hub as that turn starts, kept only
    /// when the thread's target (or a contact's pin) allows it, and gone
    /// with `turn_in_sandbox`. Where a `sandbox:auto` or chained thread
    /// runs, for what may reach it (integrations, MCP servers).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_sandbox_provider: Option<SandboxProviderId>,
    /// The folder the turn running now works in inside its cloud sandbox,
    /// when `turn_sandbox_provider`: the workspace the hub recorded for that
    /// sandbox, said as the turn starts and gone with
    /// `turn_sandbox_provider`. A thread at no folder may have a job pull
    /// into it unasked; it never widens a folder the thread was given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_sandbox_workspace: Option<String>,
    /// The turn running now was placed in its node's Isolated VM: said by the
    /// hub as that turn starts (`hub.turn_started`, `hub.turn_begun`), and
    /// gone and kept exactly as `turn_in_sandbox` is. Fixed for the turn: a
    /// target changed while it runs takes it out of no VM, so what holds a
    /// thread in one holds this turn to its end.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub turn_in_vm: bool,
    /// The turn the hub said it placed on no machine and at no place
    /// (`hub.turn_started`, `hub.turn_begun`), by its id: it runs in a cloud
    /// sandbox even where the thread's target, changed as it was placed,
    /// allows none, so nothing else on the row says one (`turn_in_sandbox`
    /// stays false). Read against the turn it names, running or, while
    /// `holds_work`, just over, for where the thread runs. Kept past that turn
    /// until the next is placed, for what may be left of it there, or until
    /// its parent on a machine gives it, idle, a task there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_off_machines: Option<TurnId>,
    /// The turn the hub said it placed in its node's Isolated VM
    /// (`hub.turn_started`, `hub.turn_begun`), by its id. What
    /// `turn_off_machines` is to a cloud sandbox: kept past that turn, though
    /// `turn_in_vm` goes with it, until the next is placed, for what may be
    /// left of it in the VM, or until its parent on a machine gives it, idle,
    /// a task there. A row written before it was kept says none, but for a
    /// turn still in the VM then: named as it ends. On a helper started, or
    /// given a task, by a parent held to an Isolated VM too, whose harness runs
    /// it there, and the hub places it nowhere: its own turn, once it is given
    /// one by a later task or its harness begins one, for what it starts in
    /// that turn, and any other as it ends; its parent's (or none known, all
    /// zeros) as it is made, until its first run is over, and while it has none
    /// of its own. And on one the hub placed on that VM's host, as the parent's
    /// turn that held it there says so no more: its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_placed_in_vm: Option<TurnId>,
    /// The machine whose Isolated VM `turn_placed_in_vm` says it is in, where
    /// `node` does not say it: a helper its parent's harness runs in that
    /// parent's VM, on another machine than the one its own row names, or on
    /// none known. None where `node` is that machine, and on a row written before
    /// it was kept. Read before `node`, whatever `turn_in_vm` says: one in a VM by
    /// a turn before, by the turn it runs yet, or by work it holds there yet
    /// (`holds_work`), that is given a task from another machine's may be in
    /// either, so on none known, until the hub places its next turn. Gone with that
    /// mark ([`Thread::placed_vm_host`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_vm_host: Option<PlacedVmHost>,
    /// Whether `turn_placed_in_vm` was written of a helper known to run in an
    /// Isolated VM, as the thread it helps stopped saying so for it: a word of
    /// the hub's that it placed that very turn on a machine, come only since,
    /// does not take it out. Or of one a turn before left in one, given a task by
    /// a parent in one; or of one started, or given a task, by a parent the hub
    /// said is in one ([`crate::command::HelperWanted::caller_in_vm`]). Never of
    /// one marked as it was given its task alone, whose parent may only be set to
    /// run in a VM next. Gone with that mark.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub turn_vm_marked: bool,
    /// The node the hub said it placed the turn running now, or the last
    /// one, on (`hub.turn_started` naming it, of a turn it sent). None for a
    /// turn it placed on none, or has not said of yet, and for one its
    /// harness or its parent's began by itself, though the hub names the node
    /// it found it on (`hub.turn_begun`, or `hub.turn_started` with
    /// `node_begun`): such a turn runs wherever that harness does, whatever
    /// `node` says. Unlike `helper_of_turn`, nothing its parent
    /// asks for but a new task changes it. What says a helper runs on its
    /// own node, never in the sandbox or Isolated VM of the thread it helps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_node: Option<NodeId>,
    /// Where the turn running now may be tried: where its thread was to run as
    /// the turn started, kept before the hub says where it placed it
    /// (`hub.turn_started`), which it never does of one whose sandbox did not
    /// start. The first word of that says it anew: where the turn was placed,
    /// and nowhere it was only wanted at. Each place found after is added, and
    /// none let go of: where it is placed again, a sandbox its thread may run
    /// in no more, one its harness began it over the link of, and the machine
    /// whose Isolated VM it turns out to be in. A target moved, or a provider
    /// removed, while the turn runs changes nothing of it. As the turn ends, it
    /// is kept with where the thread runs then ([`TurnOver::tried`]), as it is
    /// beside why a claim is taken back while the turn runs
    /// ([`Fenced::tried`]); gone once no turn runs. It says nothing of the turn
    /// before, whose own is in `last_turn`. Told to the member alone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub turn_tried: Vec<crate::targets::ExecTarget>,
    /// The turn running now was launched isolated from any machine: in its
    /// node's Isolated VM (`TurnStart::in_vm`), or in a sandbox its provider
    /// keeps isolated. Where it really runs, whatever the thread's target or
    /// a contact's pin says since. False until the hub says where it placed
    /// it, for a turn from before it was kept, and once the thread leaves
    /// running.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub turn_isolated: bool,
    /// The thread's harness session was last launched isolated: as
    /// `turn_isolated`, kept past the turn's end. A harness stays up between
    /// turns, and wakes itself, where it was launched. True only once what
    /// the turn was sent to began it (`hub.turn_taken`, which the hub says of
    /// a contact's conversation), and only of where the thread runs now: a
    /// start that fails on the way leaves the harness from before up. False:
    /// on a machine, or not known.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub session_isolated: bool,
    /// The routine whose run the turn it runs now (or ran last) is: the
    /// message that turn took came from it, or a steer of it did
    /// ([`QueuedMessage::from_routine`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_routine: Option<RoutineId>,
    /// The routine's run whose turn it runs now (or ran last), when that
    /// turn is the routine's own: it took a message that run sent
    /// ([`Thread::routine_runs`]). How the turn ends is that run's: a
    /// failed one fails the run and counts against the routine, once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_routine_run: Option<RunId>,
    /// The messages waiting in its queue that a routine's run sent, by
    /// message id, each with that run: what [`Thread::turn_routine_run`]
    /// is read from when a turn takes one. Only ids still queued are kept.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub routine_runs: BTreeMap<String, RunId>,
    /// The routine whose run started it: a helper or handoff begun by a
    /// thread a routine opened, or on a turn a routine's run started, as of
    /// when it began. What it does is that run's doing, whatever its parent
    /// does later (invariant 9).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_routine_turn: Option<RoutineId>,
    /// The workspace routine whose turn of it holds it off every channel:
    /// set when such a routine's turn takes it (or it steers one), taken
    /// by a thread begun while one is held, kept through the turns that
    /// follow (a wake, its own or a peer's message, a job's end), and gone
    /// only once a member's turn takes it. Unlike [`Thread::turn_by`],
    /// which says only whose the turn now is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub routine_hold: Option<RoutineId>,
    /// The member whose direct instruction the turn now running carries,
    /// when it is not his own message ([`Thread::turn_by`] says that): a
    /// same-request continuation (his job's end, his helper's or child's
    /// work, a peer's answer to what he asked, his answer to its ask, a cut
    /// turn's carry-on). Set as a turn starts from what it takes, and gone
    /// with any turn a routine, a timer, a watch, a contact or an
    /// unsolicited peer starts. Read only through `effective_direct_auth`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub directed_by: Option<DirectAuth>,
    /// The turn, running or waiting to, that let go of the member's word ([`Thread::turn`]):
    /// the thread was moved, or set to run, where that word would do more
    /// than it did. The rest of that turn changes no setting as him, though
    /// [`Thread::turn_by`] still says it is his, and cut short it goes on as
    /// the hub's; so does the message it took, put back unread, and the turn
    /// that goes on from it let go too. His own word to it since
    /// ([`Thread::directed_by`]) counts again. Any other turn is another, so
    /// this says nothing of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub let_go_turn: Option<TurnId>,
    /// The last the member said here was sent with the hub's local key
    /// alone while a device was paired, or came through a thread of which
    /// that is so. Any program of the same user can read that key, so it is
    /// not taken for the owner's say: no turn applies a setting as him, and
    /// his assistant neither answers an ask nor lets a device in. Kept
    /// through the turns that follow (a timer's, a job's end), so none of
    /// them does it for that message later, until a message of the
    /// member's that a device or his own line sent.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub local_key: bool,
    /// The assistant's conversations the member let this thread read by
    /// attaching them to a message of his (`thread.send_attached`), in the
    /// order given: only for a thread of work outside any project and any
    /// sealed compartment (`assistant::is_open_home_thread`). A read grant
    /// alone: it never lets the thread write to, steer, wake or change
    /// them, nor read what they own. Cleared when the thread moves into a
    /// project.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub granted_threads: Vec<ThreadId>,
    pub rev: Revision,
    pub created_rev: Revision,
}

/// How a thread's cloud sandbox is being made ready for its turn: made
/// fresh, woken from sleep, or its `pill-node` brought to the release its
/// sandboxes are given.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SandboxReadying {
    Starting,
    Waking,
    /// Its `pill-node` is replaced by a newer release's before the turn
    /// reaches it.
    ///
    /// Rollback: `SandboxReadying` has no `#[serde(other)]` fallback, so a
    /// build from before this variant cannot read a thread whose turn waits
    /// so (its row fails to parse, and a list of threads with it). The
    /// watchdog's own rollback puts back the databases from before the
    /// update, so holds none. Rolling a hub back past it by hand needs those
    /// turns to have reached their sandboxes, or ended, first.
    Updating,
}

/// Why a running turn waits for its harness's account lease.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LeaseWaitKind {
    /// Every account it could lease is at a rate or quota limit.
    Quota,
    /// The broker could not answer for its accounts: unreachable, failed,
    /// or holding the hub's key to its rate limit.
    Broker,
    /// No account can be leased now, for any other reason worth waiting on.
    Unavailable,
}

/// A running turn held by the hub until its harness's account is leased:
/// what its screen shows instead of a silent spinner.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LeaseWait {
    /// The harness whose account it waits for (`antigravity`, `codex`).
    pub harness: String,
    pub kind: LeaseWaitKind,
    /// What the broker said, cut to one short line safe to show.
    #[serde(default)]
    pub reason: String,
    /// When it began to wait for this turn.
    pub since: Millis,
    /// When the hub asks again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_at: Option<Millis>,
    /// When the broker said its accounts are free again, where that is
    /// later than the hub asks again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reset_at: Option<Millis>,
    /// How many times it has been refused for this turn, from 1.
    #[serde(default)]
    pub attempt: u32,
}

/// One version of a thread: what it shows of the transcript, which the hub
/// keeps whole and never rewrites. A version shows its parent's pieces up to
/// (not including) the edited message, then its own, which begin where its
/// first turn began. Version 1 is the thread as it was first written.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadVersion {
    /// Its number, from 1.
    pub n: u32,
    /// The version it branched from; 0 for version 1.
    #[serde(default)]
    pub parent: u32,
    /// The transcript piece of the member's message it replaced; none for
    /// version 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edited: Option<u64>,
    /// The first piece of its own: set when its first turn starts (0 for
    /// version 1). None while that turn waits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<u64>,
    /// The last piece of its own: set once a newer version starts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<u64>,
    /// The queued message that starts it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// The edited words.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<Actor>,
    #[serde(default)]
    pub at: Millis,
}

impl ThreadVersion {
    /// Whether version `n` of `versions` shows transcript piece `seq`.
    /// A thread with no versions shows every piece.
    pub fn shows(versions: &[ThreadVersion], n: u32, seq: u64) -> bool {
        if versions.is_empty() {
            return true;
        }
        let mut below = u64::MAX;
        let mut at = n;
        // Walk up: each step shows its own pieces below the cut made by the
        // version under it, then hands a lower cut to its parent.
        for _ in 0..=versions.len() {
            let Some(v) = versions.iter().find(|v| v.n == at) else { return false };
            if let Some(from) = v.from {
                let until = v.until.unwrap_or(u64::MAX);
                if seq >= from && seq <= until && seq < below {
                    return true;
                }
            }
            if v.parent == 0 {
                return false;
            }
            below = below.min(v.edited.unwrap_or(0));
            at = v.parent;
        }
        false
    }

    /// The newest version: the one that runs.
    pub fn current(versions: &[ThreadVersion]) -> u32 {
        versions.iter().map(|v| v.n).max().unwrap_or(1)
    }
}

impl Thread {
    /// The machine of the Isolated VM it is in, of one whose running turn, or
    /// its last, was placed in one (`turn_in_vm`, `turn_placed_in_vm`): what
    /// `turn_vm_host` says, none where that is not known; else the one it is on,
    /// or `set`, the one it is set to run in. Each turn the hub places writes
    /// `turn_vm_host` anew, so one said beside `turn_in_vm` is of what came since,
    /// or of a VM it may be in besides.
    pub fn placed_vm_host(&self, set: Option<NodeId>) -> Option<NodeId> {
        match &self.turn_vm_host {
            Some(PlacedVmHost::On(host)) => Some(host.clone()),
            Some(PlacedVmHost::Unknown) => None,
            None => self.node.clone().or(set),
        }
    }

    /// The providers whose cloud sandboxes its turns are in: the one it lives
    /// in, and the one its turn now is in.
    pub fn sandbox_providers(&self) -> impl Iterator<Item = &SandboxProviderId> {
        self.sandbox_provider.iter().chain(&self.turn_sandbox_provider)
    }

    /// A contact's own conversation: the Assistant talking with someone not
    /// of the owner's tier. The owner's own assistant thread is tagged too,
    /// with the owner's tier, and is not one.
    pub fn contact_conversation(&self) -> bool {
        self.assistant.as_ref().is_some_and(|tag| tag.contact_tier != crate::Tier::Owner)
    }

    /// Whether its harness is known to run isolated from any machine now:
    /// the turn that runs, else the session it left up.
    pub fn runs_isolated(&self) -> bool {
        match self.state {
            ThreadState::Running => self.turn_isolated,
            _ => self.session_isolated,
        }
    }

    /// How its harness's session is kept warm on its node between turns
    /// (`StartTurn::keep_warm`): [`KeepWarm::Primary`] for the owner's own
    /// assistant thread (`owners_assistant`, as `Workspace::assistant_thread`
    /// names it), [`KeepWarm::Pinned`] for a message-assistant session or a
    /// thread a channel opened, else [`KeepWarm::Off`]. A resume of a pinned
    /// one must not wait for a cold start because project threads churned
    /// the node's idle sessions, and the owner's assistant outlasts any
    /// number of pinned conversations.
    pub fn keep_warm(&self, owners_assistant: bool) -> crate::wire::KeepWarm {
        use crate::wire::KeepWarm;
        if owners_assistant {
            KeepWarm::Primary
        } else if self.assistant.is_some() || matches!(self.origin, ThreadOrigin::Channel { .. }) {
            KeepWarm::Pinned
        } else {
            KeepWarm::Off
        }
    }

    /// Whether a project's Hive thread is the member's own, as the app's
    /// `membersDiscussion` (`thread/messageable.ts`) reads it: any but one
    /// an agent opened (`ThreadOrigin::Thread`) or the hub opened
    /// (`ThreadOrigin::Hub`), unless the member took that one as theirs
    /// (the app's `promoted`): pinned it (a reply pins it), a person wrote
    /// in it ([`Thread::joined_at`]), or the turn it took last was theirs
    /// (`turn_by` a member, for a row from before `joined_at` was kept). A
    /// project's Project setup discussion ([`Thread::project_setup`]) is
    /// the member's from the start, whoever made the project.
    /// Until then the app reads it under the project's Agent discussions,
    /// never its Discussions. The one rule the record's Discussion listing,
    /// the hub's project pulse and search, and [`Thread::idle_priority`]
    /// all read.
    pub fn members_discussion(&self) -> bool {
        !matches!(self.origin, ThreadOrigin::Thread { .. } | ThreadOrigin::Hub { .. })
            || self.project_setup
            || self.pinned
            || self.joined_at.is_some()
            || matches!(self.turn_by, Some(Actor::Member { .. }))
    }

    /// A person wrote in it now: [`Thread::joined_at`] is set, unless it
    /// was already. True when it was not.
    pub fn note_joined(&mut self, at: Millis) -> bool {
        if self.joined_at.is_some() {
            return false;
        }
        self.joined_at = Some(at);
        true
    }

    /// A person wrote in it now: [`Thread::last_member_at`] moves on to
    /// `at` (never back), and [`Thread::joined_at`] is set unless it was
    /// already. True when either changed.
    pub fn note_member_message(&mut self, at: Millis) -> bool {
        let last = Some(self.last_member_at.map_or(at, |prev| prev.max(at)));
        let moved = self.last_member_at != last;
        self.last_member_at = last;
        self.note_joined(at) | moved
    }

    /// How its regular parked session ranks on its node when the idle cap
    /// or memory pressure trims (`StartTurn::idle_priority`). Every
    /// [`IdlePriority::Low`] session goes before any open Discussion, so
    /// bouncing across Discussions keeps them warm.
    ///
    /// [`IdlePriority::Low`], whatever else holds: an archived thread, a
    /// helper (only `ParentAs::Helper`: a handoff is a Discussion of its
    /// own), a hidden hub thread (a check-in), a worker the hub dispatched
    /// on an item. Else [`IdlePriority::Normal`] for a conversation someone
    /// is in: an assistant session, a channel's thread, an import, a listed
    /// routine thread, or the member's own Discussion as the app lists it
    /// ([`Thread::members_discussion`]: an agent- or hub-opened one once
    /// pinned or replied in). Everything else (an unlisted routine run, an
    /// agent discussion the member has not taken up) is
    /// [`IdlePriority::Low`].
    pub fn idle_priority(&self) -> crate::wire::IdlePriority {
        use crate::wire::IdlePriority;
        let background = self.state == ThreadState::Archived
            || self.parent.as_ref().is_some_and(|parent| parent.parent_as == ParentAs::Helper)
            || self.origin.is_hidden_hub()
            || self.origin.is_dispatched_worker();
        if background {
            return IdlePriority::Low;
        }
        let interactive = self.assistant.is_some()
            || matches!(
                self.origin,
                ThreadOrigin::Channel { .. } | ThreadOrigin::Import { .. } | ThreadOrigin::Routine { listed: true, .. }
            )
            || (!matches!(self.origin, ThreadOrigin::Routine { .. }) && self.members_discussion());
        if interactive {
            IdlePriority::Normal
        } else {
            IdlePriority::Low
        }
    }

    /// The channel conversation this thread answers on whatever turn
    /// carries it (a wake, a routine's run, an answer told it, another
    /// agent's message): where it replies, for a contact's own
    /// conversation, a thread a channel opened, the owner's own assistant
    /// thread, and a routine's thread bound to the owner's line. None for
    /// any other.
    pub fn standing_channel(&self) -> Option<ReplyOn> {
        let bound = self.assistant.is_some()
            || matches!(self.origin, ThreadOrigin::Channel { .. })
            || matches!(self.origin, ThreadOrigin::Routine { .. });
        self.reply_on.clone().filter(|_| bound)
    }

    /// The queued message the running turn takes, or may be taking: the
    /// one the hub said it handed (`turn_message`), or, while the hub has
    /// not said yet ([`Thread::turn_unsaid`]), the head of the queue, which
    /// it may be handing now. None out of running, or once the node has it.
    /// For what must never touch that message (join onto it, tell into it,
    /// take it off the queue); never for what may go past it.
    pub fn may_take(&self) -> Option<&str> {
        if self.state != ThreadState::Running {
            return None;
        }
        match &self.turn_message {
            Some(message) => Some(message.as_str()),
            None if self.turn_unsaid => self.queued.first().map(|m| m.id.as_str()),
            None => None,
        }
    }

    /// The channel conversation a turn answers, as it starts taking
    /// `message` (none: a turn of the hub's own). A message on a channel:
    /// that conversation (`Thread::channel_turn_of`). The member writing in
    /// the app: none, the app answers, except on a thread that is always a
    /// channel's (a contact's conversation, one a channel opened). Anything
    /// else (the hub, a wake, another agent): what the thread answered on
    /// last, else its standing channel (`Thread::standing_channel`), so a
    /// turn nobody started in the app never asks in Needs you.
    pub fn turn_binding(&self, message: Option<&QueuedMessage>) -> Option<ReplyOn> {
        let always = self.contact_conversation() || matches!(self.origin, ThreadOrigin::Channel { .. });
        match message {
            // A peer's question to a contact's conversation (Assistant Hive
            // Mind S2): answered to the thread that asked, never on the
            // contact's line.
            Some(message) if self.contact_conversation() && self.peer_questions.iter().any(|q| q.id == message.id) => None,
            Some(message) if message.via.is_some() => self.channel_turn_of(message).or_else(|| self.standing_channel().filter(|_| always)),
            Some(message) if matches!(message.by, crate::Actor::Member { .. }) => self.standing_channel().filter(|_| always),
            // A peer-asked turn, carried on or not, binds no line.
            _ if self.peer_turn && self.contact_conversation() => None,
            _ => self.turn_reply_on.clone().or_else(|| self.standing_channel()),
        }
    }

    /// The channel conversation a turn that takes `message` answers, if it
    /// is a channel turn: the member (or the hub carrying on after an
    /// answer given there) writing on a channel, in the group it came in or
    /// to its sender; a contact in their own conversation. A contact's
    /// message on the owner's assistant thread never makes it the
    /// contact's: the owner's channel, if he wrote on one. A message in
    /// the app is no channel turn.
    pub fn channel_turn_of(&self, message: &QueuedMessage) -> Option<ReplyOn> {
        let channel = message.via.as_ref()?;
        let to = match (&message.via_group, &message.via_from) {
            (Some(group), _) => ChannelAddress { kind: "group_id".into(), address: group.clone() },
            (None, Some(from)) => from.clone(),
            (None, None) => return self.reply_on.clone().filter(|on| &on.channel == channel),
        };
        let here = ReplyOn { channel: channel.clone(), to, last_id: message.via_id.clone() };
        match &message.by {
            crate::Actor::Member { .. } | crate::Actor::Hub => Some(here),
            crate::Actor::Outside { .. } if self.contact_conversation() => Some(here),
            crate::Actor::Outside { .. } if self.assistant.is_some() => self.reply_on.clone(),
            _ => None,
        }
    }

    /// What kind of work this thread's sessions are, for Memory.
    pub fn session_context(&self) -> crate::assistant::SessionContext {
        use crate::assistant::SessionContext;
        if self.assistant.is_some() || matches!(self.origin, ThreadOrigin::Channel { .. }) {
            return SessionContext::MessageAssistant;
        }
        // The Hive is told apart by its role, which the record knows: a
        // caller that has it upgrades `project` to `hive`.
        match &self.project {
            Some(_) => SessionContext::Project,
            None => SessionContext::Direct,
        }
    }
}

/// Several integrations of one kind could serve a thread, none scoped
/// closer: all are offered until the member says which it uses
/// (`thread.integration_choose`), unasked. An earlier hub asked him itself
/// (`hub.integration_ask`); those asks still open are withdrawn at start.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct IntegrationChoice {
    /// The kind, as the hub names it in its offers (`Offer.kind`).
    pub kind: String,
    /// The integrations it was among when it was made, less any removed
    /// since, sorted. The choice holds while the one chosen is still level
    /// for the thread, a new one of the kind or not; removed, the choice
    /// goes.
    pub among: Vec<Integration>,
    /// The ask an earlier hub raised on the thread about it, if one was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask: Option<AskId>,
    /// The one the member chose; empty until he says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chosen: Option<Integration>,
}

impl Thread {
    /// The integration the member chose for this thread among these of
    /// one kind, if he chose among exactly these.
    pub fn integration_chosen(&self, kind: &str, among: &[Integration]) -> Option<&Integration> {
        let mut among = among.to_vec();
        among.sort();
        among.dedup();
        self.integration_choices
            .iter()
            .find(|choice| choice.kind == kind && choice.among == among)
            .and_then(|choice| choice.chosen.as_ref())
    }

    /// Where a turn's answer went out under older hubs, which sent it by
    /// themselves. Nothing sends a turn's answer now.
    #[deprecated(note = "a thread sends on a channel only with `channel.send`; nothing sends a turn's answer by itself")]
    pub fn reply_due(&self, turn: &TurnId) -> Option<&ReplyOn> {
        let last = self.last_turn.as_ref().map(|over| &over.turn);
        if last != Some(turn) || self.reply_sent.as_ref() == Some(turn) {
            return None;
        }
        self.reply_on.as_ref()
    }
}

/// How long a thread that wrote to a contact waits for their answer: what
/// they send on that channel within it comes to the thread, once.
pub const REPLY_WINDOW: Millis = 24 * 60 * 60 * 1000;
/// The most times a thread names one contact in a send on a channel
/// before the member writes in it again: two agents never write to each
/// other without end. Replies in the contact's own conversation are held
/// only by [`MOST_SENDS_AN_HOUR`].
pub const MOST_SENDS_SINCE_MEMBER: u32 = 8;
/// The most messages sent to one contact on a channel in an hour, by every
/// thread together.
pub const MOST_SENDS_AN_HOUR: usize = 30;

/// A contact a thread wrote to on a channel.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WroteTo {
    pub channel: String,
    pub contact: ContactId,
    /// When it last wrote to them.
    pub at: Millis,
    /// Since when it waits for their answer, after a send that named them;
    /// none once it came. What they send on the channel within
    /// [`REPLY_WINDOW`] of it comes to this thread, the first time only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub awaiting: Option<Millis>,
    /// How many times it named them in a send since the member last wrote
    /// in this thread. A reply in their own conversation does not count.
    #[serde(default)]
    pub since_member: u32,
    /// When it wrote to them in the last hour, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recent: Vec<Millis>,
    /// How this was before the last send, so a send of which nothing went
    /// out is undone (`hub.channel_send_failed`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<WroteBefore>,
}

/// A contact's row in `wrote_to` before a send: none of it when the send
/// made the row.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WroteBefore {
    /// The `channel.send` command.
    pub send: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<Millis>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub awaiting: Option<Millis>,
    #[serde(default)]
    pub since_member: u32,
}

/// How many messages heard on channels a thread keeps the ids of.
pub const HEARD_MOST: usize = 128;

/// A message a thread heard on a channel, by the provider's id, and the
/// conversation it came in on: the sender's address 1:1, the group's
/// (`group_id`) in a group. With a short preview of its words, where it
/// had any ([`preview_of`]): what a reply to it is told it answers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HeardMessage {
    pub channel: String,
    pub to: ChannelAddress,
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<String>,
}

/// The most messages a thread keeps as sent (`Thread::sent`).
pub const SENT_MOST: usize = 128;

/// A message a thread sent on a channel that went out, by the provider's
/// id, and the address it went to (a group's `group_id` in a group). With
/// a short preview of its words, where the hub gave one, and when it went
/// out (none on a row noted before that was kept). Every thread's, routine
/// runs' included, is what a reply on the line is matched against across
/// threads, as the reader may see them (the hub's `sent_across`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SentMessage {
    pub id: String,
    pub channel: String,
    pub to: ChannelAddress,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<Millis>,
}

/// Whether a message noted on `channel` in conversation `at` is the one
/// `to` names: the same line, the same kind of conversation and the same
/// person or group (`same_handle`).
fn same_conversation(channel: &str, at: &ChannelAddress, on: &str, to: &ChannelAddress) -> bool {
    let group = |at: &ChannelAddress| at.kind == "group_id";
    channel == on && group(at) == group(to) && crate::assistant::same_handle(at, to)
}

impl SentMessage {
    /// Whether it went into this conversation: the same line, the same
    /// kind of conversation and the same person or group (`same_handle`).
    pub fn went_to(&self, channel: &str, to: &ChannelAddress) -> bool {
        same_conversation(&self.channel, &self.to, channel, to)
    }
}

impl Thread {
    /// A message it sent, by the provider's id: where it went.
    pub fn sent_message(&self, id: &str) -> Option<&SentMessage> {
        self.sent.iter().rev().find(|sent| sent.id == id)
    }

    /// Notes a message it sent that went out, keeping the newest
    /// [`SENT_MOST`], with a preview of its words if the hub gave one and
    /// when it went out.
    pub fn note_sent(&mut self, channel: &str, to: &ChannelAddress, id: &str, preview: Option<String>, at: Option<Millis>) {
        self.sent.retain(|sent| !(sent.channel == channel && sent.id == id));
        self.sent.push(SentMessage { id: id.to_owned(), channel: channel.to_owned(), to: to.clone(), preview, at });
        let over = self.sent.len().saturating_sub(SENT_MOST);
        self.sent.drain(..over);
    }

    /// Whether it heard a message of this id in this conversation: the
    /// same line, the same kind of conversation and the same person or
    /// group (`same_handle`).
    pub fn heard_from(&self, channel: &str, to: &ChannelAddress, id: &str) -> bool {
        self.heard.iter().any(|heard| heard.id == id && same_conversation(&heard.channel, &heard.to, channel, to))
    }

    /// Whether it sent a message of this id into this conversation that
    /// went out, as [`Thread::heard_from`] matches one.
    pub fn sent_in(&self, channel: &str, to: &ChannelAddress, id: &str) -> bool {
        self.sent_message_in(channel, to, id).is_some()
    }

    /// The message of this id it sent into this conversation that went
    /// out, as [`Thread::sent_in`] finds it: the newest noted.
    pub fn sent_message_in(&self, channel: &str, to: &ChannelAddress, id: &str) -> Option<&SentMessage> {
        self.sent.iter().rev().find(|sent| sent.id == id && sent.went_to(channel, to))
    }

    /// The preview of a message heard or sent in this conversation, by the
    /// provider's id: none for one it does not keep, or kept with none.
    pub fn message_preview(&self, channel: &str, to: &ChannelAddress, id: &str) -> Option<&str> {
        let heard = self.heard.iter().rev().filter(|heard| heard.id == id && same_conversation(&heard.channel, &heard.to, channel, to)).find_map(|heard| heard.preview.as_deref());
        heard.or_else(|| self.sent.iter().rev().filter(|sent| sent.id == id && same_conversation(&sent.channel, &sent.to, channel, to)).find_map(|sent| sent.preview.as_deref()))
    }

    /// Notes a message heard on a channel, keeping the newest
    /// [`HEARD_MOST`], with a preview of its words where it had any. The
    /// same id heard in another conversation there is kept beside it: a
    /// line may count its ids per chat, and each is its own message.
    pub fn hear(&mut self, channel: &str, to: &ChannelAddress, id: &str, preview: Option<String>) {
        self.heard.retain(|heard| !(heard.id == id && same_conversation(&heard.channel, &heard.to, channel, to)));
        self.heard.push(HeardMessage { channel: channel.to_owned(), to: to.clone(), id: id.to_owned(), preview });
        let over = self.heard.len().saturating_sub(HEARD_MOST);
        self.heard.drain(..over);
    }
}

/// A channel and an address on it, where a thread's reply goes out.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ReplyOn {
    pub channel: String,
    pub to: ChannelAddress,
    /// The provider's id of the last message that came in from there: what
    /// a reaction with no message named is about. Never a reaction's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_id: Option<String>,
}

/// How far a member's direct instruction is carried down (and back up)
/// a lineage of helpers and children: past it, none is carried.
pub const LINEAGE_DEPTH_MOST: u8 = 4;

/// A member's direct, unambiguous instruction a thread's turn acts on:
/// what lets it apply a setting he could apply himself without asking him
/// again. Carried only on the same request (his message, its job's end,
/// its helpers, a peer's answer, his answer to its ask), never by a
/// routine, a timer, a watch, a contact or an unsolicited peer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DirectAuth {
    pub member: MemberId,
    /// 0 on the thread the member messaged; one more on each helper or
    /// child it is carried to, at most [`LINEAGE_DEPTH_MOST`].
    #[serde(default)]
    pub depth: u8,
    /// The thread the member gave the instruction in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root_thread: Option<ThreadId>,
}

impl DirectAuth {
    /// The member's own word, on `thread`.
    pub fn of(member: MemberId, thread: &ThreadId) -> DirectAuth {
        DirectAuth { member, depth: 0, root_thread: Some(thread.clone()) }
    }

    /// Carried one deeper (a helper or a child of `from`), if within
    /// [`LINEAGE_DEPTH_MOST`].
    pub fn down(&self, from: &ThreadId) -> Option<DirectAuth> {
        (self.depth < LINEAGE_DEPTH_MOST).then(|| DirectAuth {
            member: self.member.clone(),
            depth: self.depth + 1,
            root_thread: self.root_thread.clone().or_else(|| Some(from.clone())),
        })
    }

    /// Carried back up to the parent: None from the thread the member
    /// messaged himself (depth 0), whose parent he never told.
    pub fn up(&self) -> Option<DirectAuth> {
        Some(DirectAuth { member: self.member.clone(), depth: self.depth.checked_sub(1)?, root_thread: self.root_thread.clone() })
    }
}

/// The member's word a helper whose answer waits for the last of all
/// carried up when it ended ([`Thread::helper_answers_pending_directed`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HelperDirected {
    pub helper: ThreadId,
    pub directed_by: DirectAuth,
}

/// A question one thread asked another directly. Hive is not told.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PeerQuestion {
    /// Unique within the workspace.
    pub id: String,
    pub from: ThreadId,
    /// The asker's turn the answer goes back into.
    #[serde(default)]
    pub turn: Option<TurnId>,
    pub text: String,
    pub at: Millis,
    /// The asker's turn waits for it.
    #[serde(default)]
    pub blocking: bool,
    /// The member's direct instruction the asker's turn carried: given
    /// back only to the asker with the answer, never to the thread asked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asker_directed_by: Option<DirectAuth>,
}

/// What a waiting turn waits on: the question, the thread asked, and until
/// when; then it goes on told there is no answer yet. A wait asked with no
/// time of its own has [`PeerWait::NO_END`]: it ends only with the answer,
/// the question coming back, or the turn's end.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PeerWait {
    pub question: String,
    pub thread: ThreadId,
    pub until: Millis,
}

impl PeerWait {
    /// The `until` of a wait with no end of its own: never due. A time, not
    /// a missing one, so a row written with it reads in every version.
    pub const NO_END: Millis = Millis::MAX;

    /// When the wait runs out, if ever.
    pub fn ends(&self) -> Option<Millis> {
        (self.until != Self::NO_END).then_some(self.until)
    }
}

/// The longest one blocking `thread_ask_peer` call is held, whatever the
/// wait it asked for: under every harness's own ceiling for a tool call.
/// A longer wait (or one with no end) goes on in the record past it: the
/// call answers that the turn still waits, and asking the same again waits
/// on the same question.
pub const PEER_CALL_MOST: Millis = 20 * 60_000;

/// How a turn ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HowEnded {
    Completed,
    Interrupted,
    Failed,
}

impl HowEnded {
    pub fn as_str(self) -> &'static str {
        match self {
            HowEnded::Completed => "completed",
            HowEnded::Interrupted => "interrupted",
            HowEnded::Failed => "failed",
        }
    }
}

/// Whom a turn cut short while its thread waited for a resource was for,
/// kept until the turn that carries it on is wanted ([`Thread::cut_for`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CutFor {
    pub by: Actor,
    /// The models the member tagged that the cut turn was granted.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub granted_models: Vec<crate::mention::TurnMention>,
    /// The id of the cut turn's carry-on in the thread's queue: the hub's,
    /// put back first (`hub.steer_folded` with `front`), or the member's
    /// message put back before the cut (`failed-`). None until it is there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// The member's direct instruction the cut turn carried, for its
    /// carry-on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub directed_by: Option<DirectAuth>,
}

/// A turn that has ended.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TurnOver {
    pub turn: TurnId,
    pub how: HowEnded,
    /// Why, for a turn that was interrupted or failed.
    #[serde(default)]
    pub reason: Option<String>,
    pub at: Millis,
    /// Where it ran, or may have been tried, as it started
    /// ([`Thread::turn_tried`]) and as it ended: what who is told `reason` is
    /// weighed by, beside where its thread runs now, which may have been moved
    /// since, or a provider of it removed. Kept for a turn that did not
    /// complete or says why; empty on one from before it was kept. Told to the
    /// member alone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tried: Vec<crate::targets::ExecTarget>,
}

/// The two steps of a turn that went quiet.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Quiet {
    pub turn: TurnId,
    pub nudged_at: Millis,
    #[serde(default)]
    pub stuck_at: Option<Millis>,
}

/// A member and a row, with the revision they last saw and when.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Seen {
    pub member: MemberId,
    /// The row seen. For a list, the workspace's list by its name
    /// ([`SeenList::row`]).
    pub row: RowRef,
    pub seen_rev: Revision,
    /// When they last saw it, so a client can say what was opened lately.
    #[serde(default)]
    pub at: Millis,
    /// A list the member has seen up to `seen_rev`: what is newer is unread
    /// on every device.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub list: Option<SeenList>,
    pub rev: Revision,
    pub created_rev: Revision,
}

// --------------------------------------------------------------------- wake

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WakeTarget {
    Item { item: ItemId },
    Thread { thread: ThreadId },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WakeState {
    Pending,
    Fired,
    Cancelled,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Wake {
    pub id: WakeId,
    pub target: WakeTarget,
    #[serde(default)]
    pub due_at: Option<Millis>,
    /// The name of an event that fires it.
    #[serde(default)]
    pub event: Option<String>,
    pub state: WakeState,
    #[serde(default)]
    pub fired_at: Option<Millis>,
    /// The routine whose run set it: what it wakes is that run's doing too
    /// (invariant 9).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_routine: Option<RoutineId>,
    /// Made with the hub's local key alone while a device was paired, or by
    /// a thread whose turns go back to it ([`Thread::local_key`]): the
    /// thread it wakes is one too.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub local_key: bool,
    pub rev: Revision,
    pub created_rev: Revision,
}

// ---------------------------------------------------------- routine and run

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RoutineState {
    Proposed,
    On,
    Off,
    Test,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Reads {
    pub connection: ConnectionId,
    /// What in it, as the connection understands it.
    #[serde(default)]
    pub what: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AtTimes {
    /// Min past 00:00 (540=09:00).
    pub times: Vec<u32>,
    /// Empty means every day.
    #[serde(default)]
    pub days: Vec<Weekday>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RoutineWhen {
    /// An interval, in milliseconds.
    Every {
        interval: Millis,
    },
    At {
        at: AtTimes,
    },
    /// A record event by name (`item.closed`).
    // Never `run.*` or `routine.*`, nor an event a routine's run made
    // (invariant 9). Events debounce (`debounce_ms`, 5 s when left out) and,
    // with `coalesce`, fold into one run; else extra ones are dropped.
    On {
        event: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        filter: Option<crate::routine_script::RoutineEventFilter>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        debounce_ms: Option<u64>,
        #[serde(default = "yes")]
        coalesce: bool,
    },
    Manual,
    // A supervised program on a node: each line it prints is an event that
    // sets the routine off. Nothing calls in: the node runs it and reports.
    Watch(crate::routine_script::RoutineWatch),
    // One of an integration's `triggers[]` (an outbound `stream` or a cursor
    // `poll`, never a webhook), run on the node that keeps its profile, or
    // by the hub for a hosted server's (`remote_mcp`): each event sets the
    // routine off as a watcher's line does. In the
    // routine tools' schemas; each field's default and rules are documented
    // in `docs/plugins/integration.md` ("Routines: the trigger and gate JSON
    // shapes").
    IntegrationTrigger(crate::routine_script::IntegrationTriggerWatch),
}

impl RoutineWhen {
    /// An `on` routine with nothing but its event's name.
    pub fn on(event: impl Into<String>) -> RoutineWhen {
        RoutineWhen::On { event: event.into(), filter: None, debounce_ms: None, coalesce: true }
    }

    /// Whether events set it off (`on` or `watch`), rather than a clock or
    /// a hand.
    pub fn by_event(&self) -> bool {
        matches!(self, RoutineWhen::On { .. } | RoutineWhen::Watch(_) | RoutineWhen::IntegrationTrigger(_))
    }

    /// Whether a node supervises what sets it off: a watcher, or an
    /// integration's trigger. Either says how it stands (`watch`).
    pub fn supervised(&self) -> bool {
        matches!(self, RoutineWhen::Watch(_) | RoutineWhen::IntegrationTrigger(_))
    }

    /// The integration trigger it waits on, when it is one.
    pub fn integration_trigger(&self) -> Option<&crate::routine_script::IntegrationTriggerWatch> {
        match self {
            RoutineWhen::IntegrationTrigger(trigger) => Some(trigger),
            _ => None,
        }
    }

    /// The least time between two starts: its debounce for one set off by
    /// events, else a minute.
    pub fn start_floor(&self) -> Millis {
        match self {
            RoutineWhen::On { debounce_ms, .. } => crate::routine_script::debounce_or_default(*debounce_ms) as Millis,
            RoutineWhen::Watch(watch) => crate::routine_script::debounce_or_default(watch.debounce_ms) as Millis,
            RoutineWhen::IntegrationTrigger(trigger) => crate::routine_script::debounce_or_default(trigger.debounce_ms) as Millis,
            _ => ROUTINE_ONCE_A_MINUTE,
        }
    }

    /// Whether events that come in its wait fold into one run.
    pub fn coalesces(&self) -> bool {
        match self {
            RoutineWhen::On { coalesce, .. } => *coalesce,
            RoutineWhen::Watch(watch) => watch.coalesce,
            RoutineWhen::IntegrationTrigger(trigger) => trigger.coalesce,
            _ => false,
        }
    }
}

/// The least time between two starts of a routine on a clock, or run by
/// hand.
pub const ROUTINE_ONCE_A_MINUTE: Millis = 60_000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RoutineDoes {
    /// What it reads becomes items, under a named outcome or as Hive
    /// decides.
    File {
        #[serde(default)]
        outcome: Option<OutcomeId>,
    },
    /// Starts a turn with a text, in a named thread or a fresh one, as a role.
    Turn {
        text: String,
        /// Older form of `to: {kind: "thread"}`.
        #[serde(default)]
        thread: Option<ThreadId>,
        #[serde(default)]
        role: Option<RoleId>,
        /// Where each run goes: a new, the same or a named thread or task.
        #[serde(default, skip_serializing_if = "RoutineTarget::is_default")]
        to: RoutineTarget,
        /// The member's model for a thread it starts. Outside a project only:
        /// a project's runs as its Hive.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        /// The harness that runs `model`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        harness: Option<String>,
        /// The effort it asks of the model, said in each run's message.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effort: Option<String>,
        /// The speed (service tier) a thread it starts asks. None: `standard`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        speed: Option<String>,
    },
    /// Its result is an event that items wait on or close on.
    Check { name: String },
    /// Runs a program on a node; wakes `on_error` only if it fails.
    // Its timeout left out is a minute. `env_secrets` gives a kept secret
    // under a variable of another name (`GH_TOKEN` -> `github-token`).
    Script {
        script: crate::routine_script::RoutineScript,
        #[serde(default, skip_serializing_if = "crate::routine_script::RoutineRunsOn::is_default")]
        runs_on: crate::routine_script::RoutineRunsOn,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        timeout_ms: Option<u64>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        env_keys: Vec<String>,
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        env_secrets: BTreeMap<String, String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        on_error: Option<crate::routine_script::ScriptErrorWake>,
    },
}

impl RoutineDoes {
    /// A turn with a text and nothing else: a fresh thread each run.
    pub fn turn(text: impl Into<String>) -> RoutineDoes {
        RoutineDoes::Turn { text: text.into(), thread: None, role: None, to: RoutineTarget::NewThread, model: None, harness: None, effort: None, speed: None }
    }

    /// Where a turning routine's runs go: `to`, or the thread it names
    /// the older way. None for a routine that does not turn.
    /// A script's routine goes where its `on_error` wakes: the thread it
    /// names, else a new one; None when it wakes nobody.
    pub fn target(&self) -> Option<RoutineTarget> {
        match self {
            RoutineDoes::Turn { thread: Some(thread), to: RoutineTarget::NewThread, .. } => Some(RoutineTarget::Thread { thread: thread.clone() }),
            RoutineDoes::Turn { to, .. } => Some(to.clone()),
            RoutineDoes::Script { on_error: Some(wake), .. } => Some(match &wake.thread {
                Some(thread) => RoutineTarget::Thread { thread: thread.clone() },
                None => RoutineTarget::NewThread,
            }),
            _ => None,
        }
    }

    /// Whether the record runs it itself, on its schedule or when set
    /// off: a turn, or a script the hub runs on a node. One that reads
    /// through a connection or reports a check is run by the hub's reader.
    pub fn runs_here(&self) -> bool {
        matches!(self, RoutineDoes::Turn { .. } | RoutineDoes::Script { .. })
    }

    /// Whether it runs a program.
    pub fn is_script(&self) -> bool {
        matches!(self, RoutineDoes::Script { .. })
    }

    /// The one thread it always turns in, when it names one.
    pub fn named_thread(&self) -> Option<ThreadId> {
        match self.target() {
            Some(RoutineTarget::Thread { thread }) => Some(thread),
            _ => None,
        }
    }
}

// Where a turning routine's runs go. Not in the schema: `to` says it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RoutineTarget {
    /// A fresh thread each run; in a project, a new discussion with Hive.
    #[default]
    NewThread,
    /// The thread its last run went to while it is there, else a new one.
    SameThread,
    /// One named thread, or a discussion with the project's Hive.
    Thread { thread: ThreadId },
    /// A new task each run, under an outcome or unfiled in the project.
    NewTask {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        outcome: Option<OutcomeId>,
    },
    /// The same task each run, reopened when done; the first run files it.
    SameTask {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        outcome: Option<OutcomeId>,
    },
    /// One named task, reopened when it is done.
    Task { item: ItemId },
}

impl RoutineTarget {
    pub fn is_default(&self) -> bool {
        *self == RoutineTarget::NewThread
    }

    /// Whether runs go to a task rather than a thread.
    pub fn is_task(&self) -> bool {
        matches!(self, RoutineTarget::NewTask { .. } | RoutineTarget::SameTask { .. } | RoutineTarget::Task { .. })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RoutineEnds {
    Never,
    On { date: Millis },
    After { runs: u32 },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct QuietHours {
    /// Minutes after midnight.
    pub from: u32,
    pub to: u32,
}

impl QuietHours {
    /// Whether a minute after midnight is inside: `from` up to `to`, across
    /// midnight when `to` comes first.
    pub fn holds(&self, minute: u32) -> bool {
        if self.from <= self.to {
            minute >= self.from && minute < self.to
        } else {
            minute >= self.from || minute < self.to
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RoutineSettings {
    /// Re-read this far back (ms), for tools that show things late.
    #[serde(default)]
    pub look_back: Option<Millis>,
    /// Start from now and file nothing on the first run.
    #[serde(default)]
    pub first_run: bool,
    /// Do nothing while last time's task or turn is open.
    #[serde(default)]
    pub skip_if_open: bool,
    #[serde(default)]
    pub quiet: Option<QuietHours>,
    pub ends: RoutineEnds,
    #[serde(default)]
    pub place: Option<PlaceId>,
    /// Where its threads run: `sandbox:<provider>`, `vm:<node>` or
    /// `node:<node>`. Left out: as new threads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<crate::targets::ExecTarget>,
    // Set when it is proposed, and shown in the proposal. (Said in a `//`
    // comment, not a doc comment: its type says what a model needs, and
    // every routine tool's budget is tight, `hub/tests/tool_budgets.rs`.)
    #[serde(default, skip_serializing_if = "RoutineLimits::is_empty")]
    pub limits: RoutineLimits,
    /// Tokens to clear context at
    ///
    /// The context a routine's thread may reach before its next run clears
    /// it in place. Left out: [`ROUTINE_SAME_THREAD_MAX_CONTEXT_DEFAULT`], or 80% of the
    /// model's long-context price cliff when that is lower
    /// ([`crate::usage::routine_same_thread_max_context_default`]), for a
    /// `same_thread` routine; none for a named thread. At least
    /// [`ROUTINE_MAX_CONTEXT_MIN`].
    // Said to a model as a plain integer (not "integer or null") and in a
    // few words: every routine tool is near its ceiling
    // (`hub/tests/tool_budgets.rs`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "u64")]
    pub max_context_tokens: Option<u64>,
}

/// The context a `same_thread` routine's thread may reach before its next
/// run clears it in place, when the routine sets none and the model has
/// no lower long-context price cliff.
pub const ROUTINE_SAME_THREAD_MAX_CONTEXT_DEFAULT: u64 = 120_000;
/// The least `max_context_tokens` a routine may set.
pub const ROUTINE_MAX_CONTEXT_MIN: u64 = 1_000;

impl Default for RoutineSettings {
    fn default() -> Self {
        Self {
            look_back: None,
            first_run: false,
            skip_if_open: false,
            quiet: None,
            ends: RoutineEnds::Never,
            place: None,
            target: None,
            limits: RoutineLimits::default(),
            max_context_tokens: None,
        }
    }
}

/// How far it goes on its own. A limit reached stops it quietly; only failed
/// runs in a row ask.
///
/// How far a routine goes on its own. Reaching a limit stops it quietly:
/// its run log says which, and nobody is asked. Only failed runs, one after
/// another, ask (see `ROUTINE_FAILURES_ASK`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RoutineLimits {
    /// Most wakes in any 24 hours; reached, it waits. `routine.run_now` is not
    /// a wake.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub per_day: Option<u32>,
    /// After this many runs since last turned on, it turns off until turned on
    /// again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checkpoint: Option<u32>,
    /// Runs in all. Reached, it turns off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cap: Option<u32>,
}

/// The wakes a day a proposed routine is given when its proposal sets none.
pub const ROUTINE_WAKES_A_DAY: u32 = 24;
/// Failed runs in a row after which a routine turns off and asks: its
/// project's Hive, or outside a project the thread that proposed it.
pub const ROUTINE_FAILURES_ASK: u32 = 3;
/// How long a routine's runs may keep failing for its machine's sake alone
/// ([`RoutineInfraFailing`]) before the member is told, once. It stays on.
pub const ROUTINE_INFRA_NOTICE_AFTER: Millis = 24 * 60 * 60 * 1000;

/// Ongoing infrastructure failures on a routine (node offline, updating,
/// disconnected, or unresponsive). Tracked apart from `failures` so
/// transient faults never auto-disable the routine, while prolonged outages
/// (>= 24h) still alert the member once without turning it off.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RoutineInfraFailing {
    /// When the first of these failed runs in a row ended.
    pub since: Millis,
    /// Failed runs in a row, its machine's fault alone.
    #[serde(default, deserialize_with = "crate::command::null_as_default")]
    pub count: u32,
    /// When the member was told, once for this stretch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub noticed_at: Option<Millis>,
}

impl RoutineLimits {
    pub fn is_empty(&self) -> bool {
        self.per_day.is_none() && self.checkpoint.is_none() && self.cap.is_none()
    }

    /// The limits in words, for the proposal: "Wakes 24 times a day at
    /// most, a checkpoint every 50 runs, 500 runs in all".
    pub fn words(&self) -> String {
        let times = |n: u32| if n == 1 { "once".to_owned() } else { format!("{n} times") };
        let runs = |n: u32| if n == 1 { "1 run".to_owned() } else { format!("{n} runs") };
        let mut out = Vec::new();
        if let Some(n) = self.per_day {
            out.push(format!("wakes {} a day at most", times(n)));
        }
        if let Some(n) = self.checkpoint {
            out.push(format!("a checkpoint every {}", runs(n)));
        }
        if let Some(n) = self.cap {
            out.push(format!("{} in all", runs(n)));
        }
        let mut line = out.join(", ");
        if let Some(first) = line.get(..1) {
            line = first.to_uppercase() + &line[1..];
        }
        line
    }
}

/// Anything that starts work without someone typing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Routine {
    pub id: RoutineId,
    /// The workspace or a project.
    pub scope: Scope,
    pub name: String,
    pub state: RoutineState,
    /// Why it exists, and when it is off, what would turn it on.
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub reads: Option<Reads>,
    pub when: RoutineWhen,
    pub does: RoutineDoes,
    #[serde(default)]
    pub settings: RoutineSettings,
    /// Where it stopped reading. Private to the routine. For an
    /// integration trigger, whose cursor its node keeps, the mark of its
    /// last reset (`routine.reset_position`): a node that kept another
    /// starts that trigger's cursor and seen items afresh.
    #[serde(default)]
    pub position: Option<String>,
    /// The run going now, if one is. A routine runs once at a time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub running: Option<OpenRun>,
    /// When its last run started.
    #[serde(default)]
    pub last_started: Option<Millis>,
    /// How many runs it has made, missed and test runs aside.
    #[serde(default)]
    pub runs: u32,
    /// Failed runs in a row.
    #[serde(default)]
    pub failures: u32,
    /// Runs failing in a row for its machine's sake alone, never counted in
    /// `failures`: kept so a day of them tells the member once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub infra_failing: Option<RoutineInfraFailing>,
    /// Live runs ended since it was last turned on or put in test (either
    /// starts it over; a test run never counts): for its checkpoint, and,
    /// once it is turned off, for whether placing what its run lets go of
    /// may still be left to the project's own check-in.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub since_on: u32,
    /// When it last reached its wakes for the day, so the run log says so
    /// once a day.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limited: Option<Millis>,
    /// The thread its proposal was accepted in, which hears when it keeps
    /// failing outside a project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proposed_in: Option<ThreadId>,
    /// What it needs to run: a place, a connection or an account (and an
    /// item, for a one-off routine).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub waits_on: Vec<Wait>,
    /// A run that fell due while a wait was open: it runs once when the
    /// waits clear.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held: Option<RunHeld>,
    /// An Assistant routine: its one owner (`You` or one contact) and the
    /// line it writes on. No one else runs it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assistant: Option<crate::assistant::RoutineOwner>,
    /// The thread its last run went to, for `same_thread`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_thread: Option<ThreadId>,
    /// The task its last run filed or reopened, for `same_task`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_item: Option<ItemId>,
    /// When the hub runs it next, by its schedule. None for one that runs
    /// only when asked, or is off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_at: Option<Millis>,
    /// A check run before each run, whatever sets it off: it says whether
    /// the run goes ahead, and what it is given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gate: Option<crate::routine_script::RoutineGate>,
    /// Made with the hub's local key alone while a device was paired, or by
    /// a thread whose turns go back to it ([`Thread::local_key`]): what
    /// it says is no more than that key's word. Cleared once what it does is
    /// said anew by a way that proves the member.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub local_key: bool,
    /// How its watcher stands, for a routine that watches.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub watch: Option<crate::routine_script::RoutineWatchHealth>,
    /// Runs its gate skipped today (the workspace's day), apart from its
    /// runs: a skip wakes nobody and uses no wake.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub skips_today: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_skip_at: Option<Millis>,
    /// When it last did something real: a run that started past its gate
    /// (or with none, or in test, gate or not), a gate that let a run
    /// through, a run that ended, failed, was missed or abandoned, or a
    /// run's turn that failed or recovered. A clean gate skip, a gate still
    /// checking, or a run that failed only for its node's or the hub's sake
    /// (`Run::infra`) leaves it be, so none of them wakes a check-in. Kept by
    /// the hub.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_active_at: Option<Millis>,
    /// Events that came while it waited out its debounce or a run, folded
    /// into one run that starts at `next_at`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending: Option<crate::routine_script::RunTrigger>,
    pub rev: Revision,
    pub created_rev: Revision,
}

impl Routine {
    pub fn open_waits(&self) -> impl Iterator<Item = &Wait> {
        self.waits_on.iter().filter(|w| w.open())
    }

    /// Whether it runs a program anywhere: a watcher, a gate or a script.
    pub fn runs_scripts(&self) -> bool {
        self.when.supervised() || self.gate.is_some() || self.does.is_script()
    }
}

/// A run held back by an open wait. The ticks missed while held make one
/// run.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RunHeld {
    /// When the first run fell due.
    pub since: Millis,
    /// What it waited on.
    pub on: Vec<WaitOn>,
    /// The runs that fell due while held, the first among them.
    #[serde(default)]
    pub ticks: u32,
    /// When its waits cleared: the run is due now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub released: Option<Millis>,
    /// The ask the member was sent once the hold outlasted the project's
    /// silence timeout.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask: Option<AskId>,
}

/// A routine's run while it goes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OpenRun {
    pub run: RunId,
    pub started: Millis,
    /// A test run records what it would do and changes nothing.
    #[serde(default)]
    pub test: bool,
    /// What it waits on the hub for: its gate, or its script. None: it is
    /// sent and ends in the same step, or the hub's reader runs it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage: Option<crate::routine_script::RunStage>,
    /// When it began waiting at `stage`: a gate or a script is cut by how
    /// long it has waited there, not by how long the whole run has gone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage_since: Option<Millis>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RunResult {
    Ok,
    Failed,
    Missed,
    Test,
    /// Its gate said there was nothing to do: nobody was woken, and it is
    /// not one of its wakes.
    Skipped,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RunCounts {
    pub looked_at: u32,
    pub filed: u32,
    pub joined: u32,
    pub skipped: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Run {
    pub id: RunId,
    pub routine: RoutineId,
    pub started: Millis,
    #[serde(default)]
    pub ended: Option<Millis>,
    #[serde(default)]
    pub result: Option<RunResult>,
    #[serde(default)]
    pub counts: RunCounts,
    /// One line.
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub error: Option<String>,
    /// The items it touched.
    #[serde(default)]
    pub items: Vec<ItemId>,
    /// For a run that was held: on what, from when, and how many runs it
    /// stands for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held: Option<RunHeld>,
    /// Asked for with `routine.run_now`: not one of its wakes.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub asked: bool,
    /// What it came to: gone ahead, skipped by its gate, its script's
    /// ending, or where it failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<crate::routine_script::RoutineRunOutcome>,
    /// The event that set it off, for a routine set off by events.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trigger: Option<crate::routine_script::RunTrigger>,
    /// What its gate printed, given to what it does (cut to 64 KiB).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gate_output: Option<String>,
    /// It ended because its node or the hub could not run it (asleep,
    /// offline, disconnected, updating, a hub restart, or unresponsive), not
    /// for a fault of its own check or script: it counts against neither its
    /// failures nor a check-in's or a review's inactivity, the client reads
    /// it as interrupted, and a day of them in a row tells the member once
    /// ([`Routine::infra_failing`]). Kept by the hub; a missing or null
    /// value reads as false.
    #[serde(default, deserialize_with = "crate::command::null_as_default", skip_serializing_if = "std::ops::Not::not")]
    #[schemars(skip)]
    pub infra: bool,
    /// Where the turn of a run that failed ran, or may have been tried, as it
    /// failed: what who is told its `error` is weighed by, wherever its
    /// routine or its thread is set to run since, and wherever a later run
    /// did. Empty on a run that has not failed, or went well after all, on one
    /// that sends no turn, and on one from before it was kept: weighed then by
    /// where its routine runs now. Told to the member alone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tried: Vec<crate::targets::ExecTarget>,
    pub rev: Revision,
    pub created_rev: Revision,
}

// -------------------------------------------------- connection and source

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ConnectionState {
    /// It runs in test first, and after its reader changes.
    Test,
    Ok,
    Failing {
        since: Millis,
    },
    SignIn,
    /// The reader itself fails and a thread must repair it.
    Broken,
}

/// Where a connection's reader runs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "on", rename_all = "snake_case")]
pub enum RunsOn {
    Node {
        node: NodeId,
    },
    /// Any node of a kind, as a free string.
    Kind {
        kind: String,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ReaderVersion {
    pub number: u32,
    /// Where the harness's text is kept.
    pub blob: String,
    pub by: Actor,
    pub at: Millis,
}

/// A small program that reads from or acts on an outside tool, kept in
/// versions.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Reader {
    #[serde(default)]
    pub versions: Vec<ReaderVersion>,
    pub runs_on: RunsOn,
}

/// An option a person may set on something a connection reads.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ReadOption {
    pub name: String,
    /// The choices it offers. Empty means free text.
    #[serde(default)]
    pub choices: Vec<String>,
}

/// One thing a connection can read.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Readable {
    pub what: String,
    #[serde(default)]
    pub options: Vec<ReadOption>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RequirementKind {
    SignIn,
    Secret,
    /// A tool on the node.
    Tool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Requirement {
    pub kind: RequirementKind,
    #[serde(default)]
    pub name: String,
}

/// What a connection says about itself. The interface draws a connection's
/// options from this and knows nothing else about the tool.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Declares {
    /// Whether its reader answers `health()`. Every connection does: one
    /// that does not cannot be added.
    #[serde(default = "answers_health")]
    pub health: bool,
    /// What it can read.
    #[serde(default)]
    pub reads: Vec<Readable>,
    /// The kinds of thing it reports.
    #[serde(default)]
    pub things: Vec<String>,
    /// The kinds of event it reports.
    #[serde(default)]
    pub events: Vec<String>,
    /// What it can do, such as send a message or change a state.
    #[serde(default)]
    pub does: Vec<String>,
    /// What it needs.
    #[serde(default)]
    pub needs: Vec<Requirement>,
}

fn answers_health() -> bool {
    true
}

impl Default for Declares {
    fn default() -> Self {
        Declares {
            health: true,
            reads: Vec::new(),
            things: Vec::new(),
            events: Vec::new(),
            does: Vec::new(),
            needs: Vec::new(),
        }
    }
}

/// How an integration runs and is health-checked on its node.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ConnectionBackend {
    /// A versioned reader script (for routine reads/polling and actions).
    #[default]
    Reader,
    /// An already-installed CLI program on the node.
    Cli {
        /// Executable name or path on the node (non-empty).
        program: String,
        /// Optional argv health probe executed directly without a shell
        /// (e.g. `["tool", "status"]`). Empty falls back to executable lookup.
        #[serde(default)]
        health_cmd: Vec<String>,
        /// Optional skill name associated with this CLI on the node.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        skill: Option<String>,
    },
    /// An MCP server configured on the node (stdio or HTTP).
    Mcp {
        /// MCP server name (matching the node's MCP config).
        server: String,
        /// Optional tool name to probe (empty -> initialize + tools/list check).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        health_tool: Option<String>,
    },
}

impl ConnectionBackend {
    /// Whether it runs a versioned reader script.
    pub fn is_reader(&self) -> bool {
        matches!(self, ConnectionBackend::Reader)
    }
}

/// A way to read from or act on an outside tool. None ships with the
/// product: a thread makes one when it is needed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Connection {
    pub id: ConnectionId,
    pub name: String,
    /// Its versions and where it runs. A CLI or MCP integration keeps a
    /// version marker here too, so a check is fenced to its latest version.
    pub reader: Reader,
    /// How it runs and is health-checked: a reader script, a CLI or an MCP
    /// server on its node.
    #[serde(default)]
    pub backend: ConnectionBackend,
    /// One line on what it is for, shown to threads choosing a tool.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    /// When to use it, in plain words (over which other integration, when
    /// to avoid it, or only when asked), shown to threads choosing a tool.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub use_when: Option<String>,
    /// When the hub last checked it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_checked: Option<Millis>,
    /// Why its last check was not `ok`, as the hub said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_reason: Option<String>,
    #[serde(default)]
    pub declares: Declares,
    /// The name of a credential in the hub's store. Never the value.
    #[serde(default)]
    pub credential: Option<String>,
    /// The thread that made it.
    #[serde(default)]
    pub made_by: Option<ThreadId>,
    pub state: ConnectionState,
    /// Who may use it. New: its project, when a project's thread made it;
    /// else everywhere.
    #[serde(default)]
    pub reach: Reach,
    /// What kind of integration it is (`email`, `calendar`), as declared
    /// when it was made or updated: two of one kind compete for a thread.
    /// Empty, its kind is worked out from what it declares.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    pub rev: Revision,
    pub created_rev: Revision,
}

impl Connection {
    /// Its kind among integrations: the declared one; else, by what it
    /// reads, reports and does, so two that declare the same are of one
    /// kind; one that declares nothing is like no other.
    pub fn integration_kind(&self) -> String {
        if let Some(kind) = self
            .kind
            .as_deref()
            .map(str::trim)
            .filter(|k| !k.is_empty())
        {
            return kind.to_lowercase();
        }
        let mut said: Vec<String> = self
            .declares
            .reads
            .iter()
            .map(|read| format!("reads {}", read.what.trim().to_lowercase()))
            .collect();
        said.extend(
            self.declares
                .things
                .iter()
                .map(|thing| format!("reports {}", thing.trim().to_lowercase())),
        );
        said.extend(
            self.declares
                .does
                .iter()
                .map(|does| format!("does {}", does.trim().to_lowercase())),
        );
        said.sort();
        said.dedup();
        if said.is_empty() {
            return format!("connection {}", self.id);
        }
        format!("connection: {}", said.join(", "))
    }
}

// -------------------------------------------------------------------- reach

/// Which projects a resource reaches.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ProjectReach {
    /// No project.
    None,
    /// Every project, except those in a sealed compartment.
    #[default]
    All,
    /// These projects, sealed or not.
    Only {
        #[serde(default)]
        projects: Vec<ProjectId>,
    },
    /// Every project in these compartments, now and later, sealed or not.
    Compartments {
        #[serde(default)]
        compartments: Vec<CompartmentId>,
    },
}

/// Which threads a resource reaches beside those of the projects it reaches.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ThreadReach {
    /// None beyond its projects'.
    None,
    /// Every thread outside projects.
    #[default]
    AllOutside,
    /// These threads, by their root: a thread's helpers and handoffs are
    /// reached with it. Never into a sealed compartment.
    Only {
        #[serde(default)]
        threads: Vec<ThreadId>,
    },
}

/// Who may use it (new: everywhere). A sealed compartment's project is reached only by a reach
/// naming it or its compartment; `All`, a thread or a line never.
///
/// Who may use a resource: an account, a place, a connection, a Git
/// account, a line or something only so many may hold. New: everywhere. A project in a sealed compartment
/// is reached only by a reach that names its compartment or the project
/// itself; `All`, a thread or a line never reaches into it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Reach {
    #[serde(default)]
    pub projects: ProjectReach,
    #[serde(default)]
    pub threads: ThreadReach,
    /// Assistant lines, by the channel's name: a thread replying on one is
    /// reached.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<String>,
    /// Projects never reached, whatever else says.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub except: Vec<ProjectId>,
}

/// What a reach is asked about: a thread, or a project's work, seen from
/// its root thread. Helpers and handoffs carry their root's, so none
/// escapes it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReachCtx {
    /// The root thread's project. None: outside projects.
    pub project: Option<ProjectId>,
    /// That project's compartment.
    pub compartment: Option<CompartmentId>,
    /// Whether that compartment is sealed.
    pub sealed: bool,
    /// The root thread, where a thread is asked about.
    pub root: Option<ThreadId>,
    /// The line the root thread replies on, by the channel's name.
    pub line: Option<String>,
}

impl ReachCtx {
    /// Work of a project, or outside projects, with no thread.
    pub fn project(project: Option<&Project>, compartment: Option<&Compartment>) -> ReachCtx {
        ReachCtx {
            project: project.map(|p| p.id.clone()),
            compartment: compartment.map(|c| c.id.clone()),
            sealed: compartment.is_some_and(|c| c.sealed),
            root: None,
            line: None,
        }
    }

    /// Where this work is, in words: its compartment and project.
    pub fn key(&self) -> String {
        match (&self.compartment, &self.project) {
            (Some(compartment), _) => format!("compartment:{compartment}"),
            (None, Some(project)) => format!("project:{project}"),
            (None, None) => "outside".into(),
        }
    }
}

impl Reach {
    /// Every project not sealed off, and every thread outside projects.
    pub fn everywhere() -> Reach {
        Reach::default()
    }

    /// Nothing at all: the resource is kept from every thread.
    pub fn nowhere() -> Reach {
        Reach {
            projects: ProjectReach::None,
            threads: ThreadReach::None,
            lines: Vec::new(),
            except: Vec::new(),
        }
    }

    pub fn is_everywhere(&self) -> bool {
        *self == Reach::everywhere()
    }

    /// Whether it names this project, or its compartment, outright.
    pub fn names(&self, project: &ProjectId, compartment: Option<&CompartmentId>) -> bool {
        if self.except.contains(project) {
            return false;
        }
        match &self.projects {
            ProjectReach::Only { projects } => projects.contains(project),
            ProjectReach::Compartments { compartments } => {
                compartment.is_some_and(|c| compartments.contains(c))
            }
            _ => false,
        }
    }

    /// Whether the work may use it.
    pub fn covers(&self, ctx: &ReachCtx) -> bool {
        if let Some(project) = &ctx.project {
            if self.except.contains(project) {
                return false;
            }
            if self.names(project, ctx.compartment.as_ref()) {
                return true;
            }
            // Sealed: nothing broader, no thread and no line, reaches in.
            if ctx.sealed {
                return false;
            }
            if self.projects == ProjectReach::All {
                return true;
            }
        } else if ctx.sealed {
            // Sealed outside every project (a root that could not be
            // found): nothing names it, so nothing reaches it.
            return false;
        } else if self.threads == ThreadReach::AllOutside {
            return true;
        }
        if let (ThreadReach::Only { threads }, Some(root)) = (&self.threads, &ctx.root) {
            if threads.contains(root) {
                return true;
            }
        }
        ctx.line
            .as_ref()
            .is_some_and(|line| self.lines.iter().any(|l| l == line))
    }

    /// Whether it covers the work by naming it, rather than by reaching
    /// everything: of one kind, such a resource wins over a broad one.
    pub fn names_ctx(&self, ctx: &ReachCtx) -> bool {
        if !self.covers(ctx) {
            return false;
        }
        if let Some(project) = &ctx.project {
            if self.names(project, ctx.compartment.as_ref()) {
                return true;
            }
        }
        if let (ThreadReach::Only { threads }, Some(root)) = (&self.threads, &ctx.root) {
            if threads.contains(root) {
                return true;
            }
        }
        ctx.line
            .as_ref()
            .is_some_and(|line| self.lines.iter().any(|l| l == line))
    }

    /// The same reach with its lists sorted and without repeats.
    pub fn tidy(mut self) -> Reach {
        match &mut self.projects {
            ProjectReach::Only { projects } => {
                projects.sort();
                projects.dedup();
            }
            ProjectReach::Compartments { compartments } => {
                compartments.sort();
                compartments.dedup();
            }
            _ => {}
        }
        if let ThreadReach::Only { threads } = &mut self.threads {
            threads.sort();
            threads.dedup();
        }
        self.lines.sort();
        self.lines.dedup();
        self.except.sort();
        self.except.dedup();
        self
    }
}

/// A thread as a reach sees it: as itself, as every project its parents
/// sit in, and as its root thread. A resource serves it only when it covers
/// all of them, so a helper or a handoff never reaches past any thread it
/// came from, a sealed one between it and its root included.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reaching {
    pub own: ReachCtx,
    pub root: ReachCtx,
    /// The work of the parents between it and its root that sit in a
    /// project, each project once, nearest first; none that `own` or
    /// `root` already is.
    pub between: Vec<ReachCtx>,
}

impl Reaching {
    /// Work with no thread: a project's, or outside projects.
    pub fn work(ctx: ReachCtx) -> Reaching {
        Reaching {
            own: ctx.clone(),
            root: ctx,
            between: Vec::new(),
        }
    }

    /// Every side a reach must cover: itself, its parents', its root's.
    pub fn sides(&self) -> impl Iterator<Item = &ReachCtx> {
        std::iter::once(&self.own)
            .chain(self.between.iter())
            .chain(std::iter::once(&self.root))
    }

    pub fn covers(&self, reach: &Reach) -> bool {
        self.sides().all(|side| reach.covers(side))
    }

    /// Whether any side is in a sealed compartment.
    pub fn sealed(&self) -> bool {
        self.sides().any(|side| side.sealed)
    }

    /// Whether any side is sealed in no known compartment: a parent named
    /// but not found, or past `ROOT_DEPTH`, which `reaching_of` reads as a
    /// sealed root outside every project. Which wall the work is on is not
    /// known, so whatever is kept or shown by compartment must fail closed:
    /// `compartment()` and `sealed_in` alone miss this side.
    pub fn unknown_wall(&self) -> bool {
        self.sides().any(|side| side.sealed && side.compartment.is_none())
    }

    /// Whether it covers this by naming it, not only broadly.
    pub fn named_by(&self, reach: &Reach) -> bool {
        self.covers(reach) && self.sides().any(|side| reach.names_ctx(side))
    }

    /// The compartment a usage record is kept under: the root's when it is
    /// sealed, else the nearest sealed side's (so sealed work below an open
    /// root is never counted under the open compartment), else the root's,
    /// else the thread's own.
    pub fn compartment(&self) -> Option<&CompartmentId> {
        if self.root.sealed && self.root.compartment.is_some() {
            return self.root.compartment.as_ref();
        }
        self.sides()
            .find(|side| side.sealed && side.compartment.is_some())
            .and_then(|side| side.compartment.as_ref())
            .or(self.root.compartment.as_ref())
            .or(self.own.compartment.as_ref())
    }

    /// The side to name when nothing covers it: the nearest sealed one,
    /// else the thread's own.
    pub fn blocker(&self) -> &ReachCtx {
        self.sides().find(|side| side.sealed).unwrap_or(&self.own)
    }
}

/// How a reach finds the rows it reads: the record's store, or the hub's
/// copy of it.
pub trait ReachLookup {
    type Error;
    fn thread(&self, id: &ThreadId) -> Result<Option<Thread>, Self::Error>;
    fn project(&self, id: &ProjectId) -> Result<Option<Project>, Self::Error>;
    fn compartment(&self, id: &CompartmentId) -> Result<Option<Compartment>, Self::Error>;
}

/// The line a thread replies on: the channel its last channel message came
/// from, else the channel it came from.
pub fn line_of(thread: &Thread) -> Option<String> {
    thread
        .reply_on
        .as_ref()
        .map(|on| on.channel.clone())
        .or_else(|| match &thread.origin {
            ThreadOrigin::Channel { channel, .. } => Some(channel.clone()),
            _ => None,
        })
}

/// The most parents a thread's root is looked for through.
pub const ROOT_DEPTH: usize = 64;

/// A thread's root: its parent's root, through helpers and handoffs, walked
/// as `reaching_of` and `lineage_depth` walk it (at most `ROOT_DEPTH`
/// parents). `None` when the root cannot be known: a parent named but not
/// found, a parent still named once `ROOT_DEPTH` parents are found, or a
/// lineage that loops back on itself. A caller fails closed on `None`.
/// `reaching_of` reads a missing parent, and a lineage past `ROOT_DEPTH`
/// (a loop longer than that among them), as a sealed root in no compartment
/// (`Reaching::unknown_wall`); a shorter loop it roots at its last distinct
/// thread instead, so `root_of` is stricter there than `reaching_of`.
pub fn root_of<L: ReachLookup>(thread: &Thread, look: &L) -> Result<Option<Thread>, L::Error> {
    let mut seen = vec![thread.id.clone()];
    let mut at = thread.clone();
    loop {
        let Some(parent) = at.parent.as_ref().map(|p| p.thread.clone()) else {
            return Ok(Some(at));
        };
        if seen.contains(&parent) || seen.len() > ROOT_DEPTH {
            return Ok(None);
        }
        match look.thread(&parent)? {
            Some(up) => {
                seen.push(parent);
                at = up;
            }
            None => return Ok(None),
        }
    }
}

/// How many parents a thread has above it, through helpers and handoffs,
/// counted to `ROOT_DEPTH` as `reaching_of` walks them. `None` when:
///
/// - a parent is still named once `ROOT_DEPTH` parents are found, whether
///   or not that next parent exists (as `reaching_of` peeks past its last
///   step and reads its root as missing, sealed in no compartment);
/// - the lineage loops back on itself. Here `reaching_of` differs: it
///   stops at the last distinct thread and takes it as the root. Only a
///   damaged record holds a loop; no command makes one.
///
/// Within `ROOT_DEPTH`, a parent named but not found ends the walk: the
/// parents found are counted, and `reaching_of` reads the missing one as
/// sealed.
pub fn lineage_depth<L: ReachLookup>(thread: &Thread, look: &L) -> Result<Option<usize>, L::Error> {
    let mut seen = vec![thread.id.clone()];
    let mut at = thread.clone();
    loop {
        let Some(parent) = at.parent.as_ref().map(|p| p.thread.clone()) else {
            return Ok(Some(seen.len() - 1));
        };
        if seen.contains(&parent) || seen.len() > ROOT_DEPTH {
            return Ok(None);
        }
        match look.thread(&parent)? {
            Some(up) => {
                seen.push(parent);
                at = up;
            }
            None => return Ok(Some(seen.len() - 1)),
        }
    }
}

/// What a reach is asked about for work of a project, or outside one.
pub fn reach_ctx_of<L: ReachLookup>(
    project: Option<&ProjectId>,
    look: &L,
) -> Result<ReachCtx, L::Error> {
    let Some(project) = project else {
        return Ok(ReachCtx::default());
    };
    let compartment = match look.project(project)?.and_then(|p| p.compartment) {
        Some(id) => look.compartment(&id)?,
        None => None,
    };
    Ok(ReachCtx {
        project: Some(project.clone()),
        compartment: compartment.as_ref().map(|c| c.id.clone()),
        sealed: compartment.is_some_and(|c| c.sealed),
        root: None,
        line: None,
    })
}

/// A thread as a reach sees it. Its parents are walked to its root (at
/// most `ROOT_DEPTH`): a thread outside projects is the work of its nearest
/// parent in a project, and every parent in a project between it and its
/// root is a side the reach must cover too, so a sealed thread in the middle
/// of a chain is never skipped.
///
/// A parent named but absent, or one still named past `ROOT_DEPTH`, makes
/// the root an unknown wall: `ReachCtx { sealed: true, project: None,
/// compartment: None }`. Then `sealed()` and `unknown_wall()` hold while
/// `sealed_in` and `compartment()` may say nothing, so a caller that keeps
/// or shows anything by wall checks `sealed()` or `unknown_wall()`, never
/// `sealed_in` or `compartment()` alone.
pub fn reaching_of<L: ReachLookup>(thread: &Thread, look: &L) -> Result<Reaching, L::Error> {
    // The chain from the thread up to its root, the thread first.
    let mut chain = vec![thread.clone()];
    // A parent named but not found, or past `ROOT_DEPTH`: the root is not
    // known, so it is read as sealed in no compartment and nothing reaches it.
    let mut missing_parent: Option<ThreadId> = None;
    let next_parent = |at: &Thread, chain: &[Thread]| {
        at.parent
            .as_ref()
            .map(|p| p.thread.clone())
            .filter(|parent| !chain.iter().any(|t| t.id == *parent))
    };
    for _ in 0..ROOT_DEPTH {
        let at = chain.last().expect("the thread itself");
        let Some(parent) = next_parent(at, &chain) else {
            break;
        };
        match look.thread(&parent)? {
            Some(up) => chain.push(up),
            None => {
                missing_parent = Some(parent);
                break;
            }
        }
    }
    if missing_parent.is_none() {
        // The walk ran out of steps with a parent still to look for.
        missing_parent = next_parent(chain.last().expect("the thread itself"), &chain);
    }
    let root = chain.last().expect("the thread itself").clone();
    let root_id = missing_parent.clone().unwrap_or_else(|| root.id.clone());
    // A helper outside projects works for its nearest parent in a project.
    let own_project = chain.iter().find_map(|t| t.project.clone());
    let mut own = reach_ctx_of(own_project.as_ref(), look)?;
    own.root = Some(root_id.clone());
    own.line = line_of(thread);
    let of_root = match &missing_parent {
        Some(missing) => ReachCtx {
            project: None,
            compartment: None,
            sealed: true,
            root: Some(missing.clone()),
            line: None,
        },
        None => {
            let mut of_root = reach_ctx_of(root.project.as_ref(), look)?;
            of_root.root = Some(root_id.clone());
            of_root.line = line_of(&root);
            of_root
        }
    };
    let mut between: Vec<ReachCtx> = Vec::new();
    // The parents strictly between the thread and its root: none for a
    // root, or a thread whose parent is its root. With the root missing,
    // every parent found is between.
    let found_between = if missing_parent.is_some() {
        chain.len().saturating_sub(1)
    } else {
        chain.len().saturating_sub(2)
    };
    for up in chain.iter().skip(1).take(found_between) {
        let Some(project) = &up.project else {
            continue;
        };
        if own.project.as_ref() == Some(project)
            || of_root.project.as_ref() == Some(project)
            || between.iter().any(|b| b.project.as_ref() == Some(project))
        {
            continue;
        }
        let mut side = reach_ctx_of(Some(project), look)?;
        side.root = Some(root_id.clone());
        side.line = line_of(up);
        between.push(side);
    }
    Ok(Reaching {
        own,
        root: of_root,
        between,
    })
}

/// A company's or a client's projects, kept together. Sealed, its
/// projects use only what names it or them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Compartment {
    pub id: CompartmentId,
    pub name: String,
    #[serde(default)]
    pub sealed: bool,
    pub rev: Revision,
    pub created_rev: Revision,
}

/// Something a reach is set on.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ReachTarget {
    Account { account: String },
    Place { place: PlaceId },
    Connection { connection: ConnectionId },
    GitAccount { git_account: GitAccountId },
    /// A line: the threads that may send on it.
    Channel { channel: String },
    /// Something only so many threads may hold at once.
    Resource { resource: ResourceId },
    /// A machine's Isolated VM (`vm:<node>`), apart from the machine.
    NodeVm { node: NodeId },
    /// A sandbox provider (`sandbox:<provider>`).
    SandboxProvider { provider: SandboxProviderId },
}

impl ReachTarget {
    /// The row it names.
    pub fn row(&self) -> RowRef {
        match self {
            ReachTarget::Account { account } => RowRef::new(RowKind::Account, account.clone()),
            ReachTarget::Place { place } => RowRef::new(RowKind::Place, place.to_string()),
            ReachTarget::Connection { connection } => {
                RowRef::new(RowKind::Connection, connection.to_string())
            }
            ReachTarget::GitAccount { git_account } => {
                RowRef::new(RowKind::GitAccount, git_account.to_string())
            }
            ReachTarget::Channel { channel } => RowRef::new(RowKind::Channel, channel.clone()),
            ReachTarget::Resource { resource } => RowRef::new(RowKind::Resource, resource.to_string()),
            ReachTarget::NodeVm { node } => RowRef::new(RowKind::Node, node.to_string()),
            // A provider is kept on the workspace's row.
            ReachTarget::SandboxProvider { .. } => RowRef::new(RowKind::Workspace, WORKSPACE_KEY),
        }
    }
}

impl From<&Integration> for ReachTarget {
    fn from(integration: &Integration) -> ReachTarget {
        match integration {
            Integration::Connection { connection } => ReachTarget::Connection {
                connection: connection.clone(),
            },
            Integration::GitAccount { git_account } => ReachTarget::GitAccount {
                git_account: git_account.clone(),
            },
        }
    }
}

/// An integration, by its row.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Integration {
    Connection { connection: ConnectionId },
    GitAccount { git_account: GitAccountId },
}

impl Integration {
    /// Its row's id: `con_…` or `gac_…`.
    pub fn id(&self) -> &str {
        match self {
            Integration::Connection { connection } => connection.as_str(),
            Integration::GitAccount { git_account } => git_account.as_str(),
        }
    }
}

/// One integration a thread might be offered: its row, its kind (an
/// inbox, a forge), and its reach.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    pub integration: Integration,
    pub kind: String,
    pub reach: Reach,
}

/// What a thread is offered: only the integrations whose reach covers it,
/// never one borrowed from elsewhere. Of one kind, one whose reach names
/// the thread's project, compartment, root thread or line wins over one
/// that reaches it only broadly; two still level are both returned, and
/// the thread may use either until the member chooses one
/// (`thread.integration_choose`).
pub fn offered(offers: &[Offer], reaching: &Reaching) -> Vec<Integration> {
    let covered: Vec<&Offer> = offers
        .iter()
        .filter(|offer| reaching.covers(&offer.reach))
        .collect();
    let mut out: Vec<Integration> = covered
        .iter()
        .filter(|offer| {
            reaching.named_by(&offer.reach)
                || !covered
                    .iter()
                    .any(|other| other.kind == offer.kind && reaching.named_by(&other.reach))
        })
        .map(|offer| offer.integration.clone())
        .collect();
    out.sort();
    out
}

/// How the sessions in a source are written.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SourceFormat {
    /// A harness's own, read by that harness's entry.
    Harness { harness: String },
    /// pill.dev's session format, in `sessions-format.md`.
    Open,
}

/// Where reading a source stands.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SourceState {
    /// Its sessions are being indexed.
    #[default]
    Indexing,
    Ready,
    /// Its node is not connected.
    Offline,
    Failed {
        reason: String,
    },
}

/// A folder of past sessions on a node, read in place. Keyed by node and
/// path. A session in a source is not a thread and has no index row.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SessionSource {
    pub node: NodeId,
    pub path: String,
    #[serde(default)]
    pub name: String,
    pub format: SourceFormat,
    /// The project its sessions belong to, so that they follow its memory
    /// switch; none, the workspace's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectId>,
    /// How many sessions it holds, and how many are indexed.
    #[serde(default)]
    pub sessions: u64,
    #[serde(default)]
    pub indexed: u64,
    /// How many of them the hub holds whole, entries and all, so they are
    /// read and recalled on the hub even when the node is away.
    #[serde(default)]
    pub ingested: u64,
    /// How many its node could not read whole: read from the node when
    /// opened, and tried again.
    #[serde(default)]
    pub unreadable: u64,
    /// How many folders (or entries) under it its node could not read: the
    /// sessions in them are not read until it can.
    #[serde(default)]
    pub unreadable_folders: u64,
    #[serde(default)]
    pub state: SourceState,
    /// When the hub last read it.
    #[serde(default)]
    pub last_read: Option<Millis>,
    pub rev: Revision,
    pub created_rev: Revision,
}

// ------------------------------------------------- resource, place, queue

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Stock {
    pub amount: i64,
    pub unit: String,
    /// The line below which it is low.
    #[serde(default)]
    pub low: Option<i64>,
}

/// What can wait in the queue, or hold a resource: a thread or a job.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Runner {
    Thread { thread: ThreadId },
    Job { job: JobId },
}

impl Runner {
    /// A stable text form, used as a key.
    pub fn key(&self) -> String {
        match self {
            Runner::Thread { thread } => format!("thread:{thread}"),
            Runner::Job { job } => format!("job:{job}"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ResourceHolder {
    pub by: Runner,
    pub since: Millis,
    #[serde(default)]
    pub lease_until: Option<Millis>,
}

/// Something only so many threads may hold at once.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Resource {
    pub id: ResourceId,
    pub name: String,
    pub at_once: u32,
    #[serde(default)]
    pub stock: Option<Stock>,
    #[serde(default)]
    pub holders: Vec<ResourceHolder>,
    /// Who may take it or wait on it. A resource from before reaches had
    /// none and reads as everywhere: every open project and every thread
    /// outside projects, never a sealed compartment's work.
    #[serde(default)]
    pub reach: Reach,
    pub rev: Revision,
    pub created_rev: Revision,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Where {
    Here,
    Vm,
    Away,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "then", rename_all = "snake_case")]
pub enum WhenFull {
    /// Work for a full place waits in the queue for it.
    Queue,
    /// It goes to the next place that has room.
    Next,
    /// It waits in the queue this long, then goes to the next.
    QueueThenNext { minutes: u32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PlaceState {
    On,
    Off,
}

/// What a place is for: the hub runs the system; nodes run threads and their jobs (or an
/// enabled cloud sandbox does). There is no separate job server.
///
/// What a place is for: the hub runs the system, nodes run threads and
/// their jobs. There is no separate job server: jobs run on the node that
/// runs the work, or on an enabled cloud sandbox (built in or a custom
/// sandbox plugin).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PlaceKind {
    /// The workspace's own server, where the hub runs. There is one at
    /// most, and it never runs a thread: the machine it is on runs them as
    /// a node of its own.
    Hub,
    /// A computer or a sandbox that runs threads, and jobs too.
    // An older record's retired kind reads as a node (see `Deserialize`
    // below); kept out of the doc so no schema names it.
    #[default]
    Node,
}

// Read by hand rather than with a serde alias, so an older record's
// `job_server` reads as a node while the schema (and so every command and
// tool made from it) names only `hub` and `node`.
impl<'de> Deserialize<'de> for PlaceKind {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<PlaceKind, D::Error> {
        let kind = String::deserialize(deserializer)?;
        match kind.as_str() {
            "hub" => Ok(PlaceKind::Hub),
            "node" | "job_server" => Ok(PlaceKind::Node),
            other => Err(serde::de::Error::unknown_variant(other, &["hub", "node"])),
        }
    }
}

impl PlaceKind {
    pub fn as_str(self) -> &'static str {
        match self {
            PlaceKind::Hub => "hub",
            PlaceKind::Node => "node",
        }
    }

    /// Whether a thread may run there: only at a node. The hub runs the
    /// system and never a thread.
    pub fn takes_threads(self) -> bool {
        self == PlaceKind::Node
    }

    /// Why a thread may not run at a place of this kind, in words.
    pub fn takes_no_threads(self) -> &'static str {
        match self {
            PlaceKind::Hub => "is the hub: it runs the system, never a thread; run threads on a node",
            PlaceKind::Node => "is a node: it takes threads",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Place {
    pub id: PlaceId,
    /// The provider's name. Empty for a machine that needs none.
    #[serde(default)]
    pub provider: String,
    pub name: String,
    /// Hub or node. Left out, a node.
    #[serde(default)]
    pub kind: PlaceKind,
    #[serde(rename = "where")]
    pub location: Where,
    pub at_once: u32,
    pub when_full: WhenFull,
    pub state: PlaceState,
    /// How long an idle thread is kept warm there before it is put to
    /// sleep. Empty: the place's own way.
    #[serde(default)]
    pub keeps_idle: Option<Millis>,
    /// How a harness there is updated.
    #[serde(default)]
    pub updates: Updates,
    /// The skills every harness at this node is given.
    #[serde(default)]
    pub skills: Vec<NodeSkill>,
    /// The MCP servers every harness at this node is given.
    #[serde(default)]
    pub mcp_servers: Vec<McpServer>,
    /// The paired node that runs this place's threads, where there is one:
    /// the hub's own machine names its node here, so the machine is one
    /// place and not a place and a node.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<NodeId>,
    /// The provider's region it runs in (`fra1`), where it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<String>,
    /// Whose threads it runs. New: everywhere.
    #[serde(default)]
    pub reach: Reach,
    /// Made by the hub for a paired machine, not by a member: only such a
    /// place is dropped when its machine turns out to be no machine of its
    /// own, is revoked, or is the hub's own.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub auto_node: bool,
    pub rev: Revision,
    pub created_rev: Revision,
}

/// How a harness at a place is updated to the version the
/// workspace wants.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Updates {
    /// It updates by itself.
    Itself,
    /// A member is asked first.
    #[default]
    AskFirst,
    /// It is never updated from here.
    Never,
}

/// An installed provider plugin, keyed by its name.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Provider {
    pub name: String,
    /// A plugin installed, or a decisions provider added by its address.
    #[serde(default)]
    pub kind: ProviderKind,
    #[serde(default)]
    pub settings: Value,
    /// For a decisions provider: where it is reached (`{base_url}/decisions`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub base_url: String,
    /// For a decisions provider: the name of its key in the hub's store,
    /// from the secret form. Never the value.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub key_ref: String,
    pub rev: Revision,
    pub created_rev: Revision,
}

/// What a provider is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    /// A provider plugin.
    #[default]
    Plugin,
    /// Speaks OpenRouter's decisions standard: `POST {base_url}/decisions` with `{model, state,
    /// questions}`, answered with probabilities per question or choice.
    ///
    /// Speaks OpenRouter's decisions standard: `POST {base_url}/decisions`
    /// with `{model, state, questions}`, answered with a probability per
    /// yes/no question or a choice with its probabilities.
    Decisions,
}

/// Something waiting for room. Its position is derived, never stored.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct QueueEntry {
    pub who: Runner,
    pub waits_for: Capacity,
    #[serde(default)]
    pub project: Option<ProjectId>,
    /// The rank of its outcome: set when it entered, and kept up to date
    /// when its project's outcomes are put in another order.
    #[serde(default)]
    pub outcome_rank: Option<Rank>,
    /// For a Hive thread: what woke it. `1` for project maintenance (what
    /// the hub told it of its plan: work filed, closed, stuck, reopened,
    /// leases that lapsed), `2` for another agent calling on it (a
    /// question, a message from a thread). Within a project, `1` goes
    /// before `2`; anything else counts as `1`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<u8>,
    pub entered_at: Millis,
    /// A person is waiting on it, so it goes first.
    #[serde(default)]
    pub person_waiting: bool,
    /// Set when someone said to run it next.
    #[serde(default)]
    pub run_next: Option<Millis>,
    /// For a resource: how long the lease is once it gets room.
    #[serde(default)]
    pub lease: Option<Millis>,
    /// For a thread: the turn that waits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<TurnId>,
    /// A parent coming back from its helper: started work goes ahead of
    /// new work.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub resuming: bool,
    /// Why it waits, in words, as the hub last weighed it: what has no
    /// room, or what holds it back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    /// What holds it back while there may be room: its project, paused or
    /// stopped with it not kept, or the hub, paused or off. None while it
    /// waits only for room.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held: Option<QueueHold>,
    /// Someone moved it to wait for just this (`queue.move`): a place it
    /// waits for keeps it, even one whose work goes to the next when full.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub moved: bool,
    /// For a turn let in already whose machine is away, with every other it
    /// may run at full (`hub.turn_stranded`): those places, each on a
    /// machine that is up. Its thread is running, not queued: the entry
    /// keeps its order in the queue, and the first of them with room takes
    /// it. Empty for anything else that waits.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stranded: Vec<PlaceId>,
    pub rev: Revision,
    pub created_rev: Revision,
}

/// What holds a queued turn back, whatever it waits for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "by", rename_all = "snake_case")]
pub enum QueueHold {
    /// Its project is paused or stopped, and it is not kept.
    Project { project: ProjectId, state: ProjectState },
    /// The hub is paused or off: nothing runs.
    Hub { state: crate::places::HubState },
}

// ----------------------------------------------------- job, page and note

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    Queued,
    Running,
    Done,
    Failed,
    Stopped,
}

impl JobState {
    /// Done, failed or stopped: nothing more happens to it.
    pub fn ended(&self) -> bool {
        matches!(self, JobState::Done | JobState::Failed | JobState::Stopped)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Produced {
    pub path: String,
    /// So the thing tested can be shown to be the thing delivered.
    pub hash: String,
}

/// Whose word lets a sandbox job take its folder off a machine
/// ([`Job::folder_out`]), settled as the job is started: the hub weighs the
/// folders those threads are allowed again right before it is packed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FolderOut {
    /// The folder as it was then: the one the job names, else the one its
    /// thread worked in.
    pub folder: String,
    /// The thread that asked for the job, whose allowed folders count beside
    /// those of the job's own thread. None: a member let the folder out
    /// himself, starting the job or saying yes to it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asker: Option<ThreadId>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Job {
    pub id: JobId,
    pub thread: ThreadId,
    pub command: String,
    #[serde(default)]
    pub place: Option<PlaceId>,
    /// It runs in a sandbox provider's sandbox, not on the thread's
    /// machine, as it says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox: Option<crate::sandbox_jobs::JobSandbox>,
    /// A remote command: the machine it runs on, another than its
    /// thread's own (`job.start` with `node`; a `place` never moves a job,
    /// #38916). None: on its thread's own machine, as it always did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<NodeId>,
    /// The folder it runs in, as asked (absolute or under `~`). None: its
    /// thread's own folder, or for a remote command its machine's home.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// Whose word lets a sandbox job take its folder off a machine. None:
    /// it sends none, or an older hub wrote the row. Never told a thread.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder_out: Option<FolderOut>,
    /// The folder a sandbox job's `pull` lands in, as the job was started
    /// (the one it names, else the one its thread worked in), where a member
    /// himself let it land there, starting the job or saying yes to it: the
    /// hub weighs it right before anything is written there. None: it brings
    /// nothing back, only the folders its thread is allowed count, or an
    /// older hub wrote the row. Never told a thread.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder_in: Option<String>,
    /// The provider a sandbox job runs on and why it went there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placement: Option<crate::sandbox_jobs::JobPlacement>,
    /// When a sandbox job not started yet was last said to run next
    /// (`queue.run_next`), as [`QueueEntry::run_next`] says it of a queue
    /// entry: the hub's scheduler, which has its line, serves it first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_next: Option<Millis>,
    /// The kept secrets the hub gives it as environment variables: each
    /// variable's name to the secret's name, never a value.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub secrets: BTreeMap<String, String>,
    /// The approved ask its vaulted logins are given on, as its caller named
    /// it. None: a blanket grant, or it is given none. Never told a thread.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret_ask: Option<AskId>,
    pub state: JobState,
    #[serde(default)]
    pub exit_code: Option<i32>,
    /// Why it failed or stopped, in words.
    #[serde(default)]
    pub log: Option<String>,
    #[serde(default)]
    pub produced: Vec<Produced>,
    /// Who started it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<Actor>,
    /// Made with the hub's local key alone while a device was paired, or by
    /// a thread whose turns go back to it ([`Thread::local_key`]): the
    /// thread told of its end is one too.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub local_key: bool,
    /// When it was asked for, started and ended.
    #[serde(default)]
    pub at: Millis,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started: Option<Millis>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<Millis>,
    /// The routine whose run it is (invariant 9): started on a routine's
    /// run's doing, or on a yes to an ask such a run raised (or that Hive
    /// gave on a routine's turn). Kept on the row, so the job stays that
    /// run's whoever started it and once its `job.asked` is pruned. None
    /// for a person's job, and on a row an older hub wrote.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_routine: Option<RoutineId>,
    /// The member's direct instruction the turn that started it carried:
    /// told back, with its end, to that thread alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub directed_by: Option<DirectAuth>,
    /// Its thread is woken once when it ends (`job.start`'s
    /// `notify_on_end`): on by default for a thread's job and one started
    /// on a yes. False on a row an older hub wrote.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub notify_on_end: bool,
    /// The thread its end wakes: the one that asked for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notify_thread: Option<ThreadId>,
    /// How many bytes it printed in all, once it ended.
    #[serde(default, skip_serializing_if = "is_zero_bytes")]
    pub output_bytes: u64,
    /// On a failure: the last of what it printed, redacted, at most
    /// [`JOB_ENDED_TAIL_BYTES`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_tail: Option<String>,
    /// The threads told of its end already (woken, or that read its output
    /// once it ended): each is told once.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notified_threads: Vec<ThreadId>,
    /// The thread its end would wake (`notify_thread`) stopped it itself
    /// while it ran. An end that is that stop (`Stopped`) never wakes it on
    /// its own and does not count it told: a wake it set on the job itself
    /// (`job.ended:<job>`, or a bare `job.ended`) still tells it. An end
    /// that came first (`Done`, `Failed`) wakes it as any end does. A flag,
    /// not the thread: only that thread is ever marked.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub self_stopped: bool,
    /// Who stopped it (`job_stop` or `queue_cancel`): recorded as the stop is
    /// asked of a queued job (its end) or a running one (the first stopper
    /// stays, so it shows while the job still runs), and kept when it ends
    /// `Stopped`, beside the hub's own reason when that says more than
    /// "Stopped". Cleared if `Done` or `Failed` arrived before the stop
    /// reached the job. None when no stop was asked, or on a row an older
    /// hub wrote. Told a reader only when it sees that thread or routine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped_by: Option<Actor>,
    /// The routine whose run the stop was (invariant 9), settled as the
    /// stop is asked, beside `stopped_by`: the record's `routine_mark` of
    /// the stopper then (a routine itself, or an agent on a routine's turn
    /// or in a thread a routine opened). So its `Stopped` end, which the
    /// hub writes later, never sets off a routine, whatever turn the
    /// stopper is on by then. Cleared with `stopped_by`. None for a
    /// person's stop, when no stop was asked, and on a row an older hub
    /// wrote (whose stop goes by the stopper's lasting lineage instead).
    /// Told a reader only when it sees that routine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped_by_routine: Option<RoutineId>,
    /// The sandbox it made and kept (`sandbox.keep`), once made: the job's
    /// thread, its project's Hive, or the thread that took over the item
    /// the job's thread held when it started it (`pill_record::keeper_reached`)
    /// previews it, runs in it again and destroys it. None for any other job, and on a row an older hub wrote.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox_id: Option<String>,
    /// The sandbox it kept is destroyed (`sandbox_destroy`, or the hub's
    /// clean-up when it restarted while the job ran): never run in or
    /// previewed again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sandbox_destroyed: bool,
    /// Since when the hub is destroying the sandbox it kept
    /// (`hub.sandbox_destroying`), set before the provider is asked and
    /// cleared once the sandbox is said destroyed or the provider refused:
    /// while it holds ([`Job::sandbox_destroying_at`]), no job is started
    /// in that sandbox, nor is it previewed. One a hub that stopped
    /// mid-destroy left lapses after [`SANDBOX_DESTROYING_HOLD_MS`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox_destroying: Option<Millis>,
    /// The hub itself started it, to make the sandbox of a screen
    /// (`sandbox_screen_start`, [`crate::Shown::ForScreen`]): the member was
    /// not asked before it was kept, as the hub destroys it with its screen.
    /// So it is never kept past that screen, and one no screen has is
    /// destroyed. The hub's own word: no command says it, and a job of the
    /// same words is not one.
    #[serde(default, skip_serializing_if = "is_false")]
    pub for_screen: bool,
    pub rev: Revision,
    pub created_rev: Revision,
}

/// How long a mark that the hub is destroying a job's kept sandbox
/// ([`Job::sandbox_destroying`]) holds: well past any provider's destroy
/// call, so one a hub that stopped mid-destroy left never holds the
/// sandbox from its owner for long.
pub const SANDBOX_DESTROYING_HOLD_MS: Millis = 10 * 60 * 1_000;

impl Job {
    /// Whether this job made and kept the sandbox `sandbox` on `provider`,
    /// destroyed since or not: its owner's to destroy (again, harmlessly).
    pub fn kept_sandbox(&self, provider: &crate::ids::SandboxProviderId, sandbox: &str) -> bool {
        self.sandbox_id.as_deref() == Some(sandbox) && self.sandbox.as_ref().is_some_and(|s| s.keep && s.sandbox.is_none()) && self.placement.as_ref().is_some_and(|p| &p.provider == provider)
    }

    /// As [`Job::kept_sandbox`], and not destroyed: the sandbox its owner
    /// may preview or run a job in again (`sandbox: <id>`).
    pub fn keeps_sandbox(&self, provider: &crate::ids::SandboxProviderId, sandbox: &str) -> bool {
        !self.sandbox_destroyed && self.kept_sandbox(provider, sandbox)
    }

    /// When the provider ends the sandbox this job keeps, by the time to
    /// live it asked for (`ttl_s`), counted from when the job started (the
    /// sandbox is made then), else from when it was asked. None: it keeps
    /// none, or keeps one with no time to live.
    pub fn sandbox_expires_at(&self) -> Option<Millis> {
        let sandbox = self.sandbox.as_ref().filter(|s| s.keep && s.sandbox.is_none())?;
        let ttl = sandbox.ttl_s?;
        Some(self.started.unwrap_or(self.at).saturating_add(Millis::from(ttl).saturating_mul(1_000)))
    }

    /// The milliseconds left, at `now`, before the provider ends the
    /// sandbox this job keeps (0 once it has); None where it has no time to
    /// live.
    pub fn sandbox_remaining_ms(&self, now: Millis) -> Option<Millis> {
        self.sandbox_expires_at().map(|at| at.saturating_sub(now).max(0))
    }

    /// As [`Job::sandbox_remaining_ms`], in whole seconds (rounded down: 0
    /// in its last second as well as once it has run out; ask
    /// [`Job::sandbox_lapsed`] which).
    pub fn sandbox_remaining_ttl_s(&self, now: Millis) -> Option<u32> {
        self.sandbox_remaining_ms(now).map(|ms| u32::try_from(ms / 1_000).unwrap_or(u32::MAX))
    }

    /// Whether the time to live of the sandbox this job keeps ran out by
    /// `now`: its provider ended it, whatever the record was told.
    pub fn sandbox_lapsed(&self, now: Millis) -> bool {
        self.sandbox_expires_at().is_some_and(|at| now >= at)
    }

    /// Whether the hub is destroying the sandbox this job keeps at `now`:
    /// marked so ([`Job::sandbox_destroying`]) under
    /// [`SANDBOX_DESTROYING_HOLD_MS`] from `now` (either way, so a clock
    /// set back holds it no longer than that), and not said destroyed yet.
    pub fn sandbox_destroying_at(&self, now: Millis) -> bool {
        !self.sandbox_destroyed && self.sandbox_destroying.is_some_and(|since| now.abs_diff(since) < SANDBOX_DESTROYING_HOLD_MS.unsigned_abs())
    }

    /// As [`Job::keeps_sandbox`], at `now`: and its time to live not run
    /// out, so the sandbox is still there to preview or run a job in.
    pub fn keeps_sandbox_at(&self, provider: &crate::ids::SandboxProviderId, sandbox: &str, now: Millis) -> bool {
        self.keeps_sandbox(provider, sandbox) && !self.sandbox_lapsed(now)
    }
}

/// The most bytes of a failed job's last output its end wake carries.
pub const JOB_ENDED_TAIL_BYTES: usize = 6 * 1024;

fn is_zero_bytes(n: &u64) -> bool {
    *n == 0
}

/// The last `most` bytes of `text`, starting on a character boundary.
pub fn tail_on_char(text: &str, most: usize) -> &str {
    if text.len() <= most {
        return text;
    }
    let mut at = text.len() - most;
    while !text.is_char_boundary(at) {
        at += 1;
    }
    &text[at..]
}

/// One job's end, as a thread's `job-ended:` message carries it: jobs
/// that end close together fold into one message, one entry each. A
/// failure's tail is not kept here: the message shows its job's own
/// (`Job::output_tail`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct JobEndedEntry {
    pub job: JobId,
    pub state: JobState,
    #[serde(default)]
    pub exit_code: Option<i32>,
    #[serde(default)]
    pub output_bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default)]
    pub command: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PageVersion {
    pub number: u32,
    pub blob: String,
    pub by: Actor,
    pub at: Millis,
    /// Integrations whose data its words came from (hub-stamped, never a
    /// caller's): purged with them, by `hub.retention_purge`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub retention_sources: Vec<crate::integrations::RetentionSource>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SignOff {
    pub by: MemberId,
    pub at: Millis,
    pub version: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Page {
    pub id: PageId,
    #[serde(default)]
    pub project: Option<ProjectId>,
    #[serde(default)]
    pub thread: Option<ThreadId>,
    pub title: String,
    /// A free string.
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub versions: Vec<PageVersion>,
    #[serde(default)]
    pub sign_off: Option<SignOff>,
    /// Whether it is shown inline in its thread.
    #[serde(default)]
    pub inline: bool,
    /// Integrations whose data its words came from (hub-stamped, never a
    /// caller's): purged with them, by `hub.retention_purge`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub retention_sources: Vec<crate::integrations::RetentionSource>,
    pub rev: Revision,
    pub created_rev: Revision,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NoteKind {
    Text,
    Highlight,
    Draw,
    Voice,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NoteState {
    Open,
    /// A version of its page addressed it.
    Addressed,
    /// Set aside without a change to the page.
    Dismissed,
}

/// A note on a version of a page (`note.add`): open until a version of the
/// page addresses it or it is dismissed (`note.address`), and read with its
/// page (`page.read`). It is seen, added and addressed where its page is:
/// by the member, or by a thread that sees the page (never across a sealed
/// compartment) and may write it; never on an archived project's page. A
/// page holds at most 200 open notes (1000 in total). No item is filed for a note (`item` stays
/// empty for now): an open note is answered in the page's revision loop.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Note {
    pub id: NoteId,
    pub page: PageId,
    pub version: u32,
    #[serde(default)]
    pub anchor: String,
    pub kind: NoteKind,
    #[serde(default)]
    pub body: String,
    pub state: NoteState,
    #[serde(default)]
    pub item: Option<ItemId>,
    /// Who added it, and when. Left out by a note from before they were
    /// kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<Actor>,
    #[serde(default)]
    pub at: Millis,
    /// Its page's project and thread, as they were when it was added: a
    /// note is seen where its page is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    /// How it was addressed or dismissed, once it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub addressed: Option<NoteAddressing>,
    /// Integrations whose data its words came from (hub-stamped, never a
    /// caller's): purged with them, by `hub.retention_purge`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub retention_sources: Vec<crate::integrations::RetentionSource>,
    pub rev: Revision,
    pub created_rev: Revision,
}

/// Who addressed or dismissed a note, when, as of which version of its
/// page, and how. Its note's state says which it was.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NoteAddressing {
    pub by: Actor,
    pub at: Millis,
    /// The version of the page that addresses it, or that was the newest
    /// when it was dismissed.
    pub version: u32,
    /// What was done about it, in words.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub how: String,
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

// ------------------------------------------------------------------- recall

/// A question asked of Memory, by the member or by a thread, and what it
/// answered, with what the answer came from. Listed newest first.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Recall {
    pub id: RecallId,
    pub question: String,
    /// The member, or a thread.
    pub by: Actor,
    pub at: Millis,
    pub answer: String,
    /// What the answer came from.
    #[serde(default)]
    pub from: Vec<RecalledFrom>,
    /// Whose each source is, in the order of `from`: every item Memory
    /// serves is attributed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attributions: Vec<crate::assistant::Attribution>,
    pub rev: Revision,
    pub created_rev: Revision,
}

/// One thing an answer of Memory came from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RecalledFrom {
    /// A thread's transcript, from one piece to another.
    Thread {
        thread: ThreadId,
        #[serde(default)]
        from_seq: Option<u64>,
        #[serde(default)]
        to_seq: Option<u64>,
    },
    /// A past session in a source, which has no thread.
    Session {
        node: NodeId,
        path: String,
        session: String,
    },
    Page {
        page: PageId,
    },
    Rule {
        rule: RuleId,
    },
}

/// Who a channel answers and where their messages go. Keyed by channel and
/// who it matches.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ChannelRule {
    pub channel: String,
    /// Who it matches, as the channel understands it.
    pub matches: String,
    /// Where their messages go. Who answers is that project's Hive, or
    /// with none the channel's assistant.
    #[serde(default)]
    pub project: Option<ProjectId>,
    #[serde(default)]
    pub place: Option<PlaceId>,
    pub on: bool,
    /// Reply policy, as a free string.
    #[serde(default)]
    pub reply: String,
    pub rev: Revision,
    pub created_rev: Revision,
}

// ------------------------------------------------------------ rows as data

macro_rules! row_kinds {
    ($( $variant:ident => $name:tt : $ty:ty ),* $(,)?) => {
        /// The kinds of row in the record.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
        #[serde(rename_all = "snake_case")]
        pub enum RowKind {
            $( $variant, )*
        }

        impl RowKind {
            pub const ALL: &'static [RowKind] = &[ $( RowKind::$variant, )* ];

            pub fn as_str(&self) -> &'static str {
                match self { $( RowKind::$variant => $name, )* }
            }

            pub fn parse(name: &str) -> Option<RowKind> {
                match name { $( $name => Some(RowKind::$variant), )* _ => None }
            }
        }

        /// Any row, with its kind.
        #[allow(clippy::large_enum_variant)]
        #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
        #[serde(tag = "kind", content = "row", rename_all = "snake_case")]
        pub enum AnyRow {
            $( $variant($ty), )*
        }

        impl AnyRow {
            pub fn kind(&self) -> RowKind {
                match self { $( AnyRow::$variant(_) => RowKind::$variant, )* }
            }

            /// Reads a row of a known kind from its stored JSON.
            pub fn from_json(kind: RowKind, json: &str) -> Result<AnyRow, serde_json::Error> {
                Ok(match kind {
                    $( RowKind::$variant => AnyRow::$variant(serde_json::from_str::<$ty>(json)?), )*
                })
            }

            pub fn rev(&self) -> Revision {
                match self { $( AnyRow::$variant(row) => row.rev, )* }
            }
        }

        $(
            impl From<$ty> for AnyRow {
                fn from(row: $ty) -> AnyRow {
                    AnyRow::$variant(row)
                }
            }
        )*
    };
}

// ---------------------------------------------------------------------- git

/// The forge a Git account is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Forge {
    Github,
    Gitlab,
    Forgejo,
    /// Another forge, reached at its `base_url`.
    Other,
}

impl Forge {
    pub fn as_str(self) -> &'static str {
        match self {
            Forge::Github => "github",
            Forge::Gitlab => "gitlab",
            Forge::Forgejo => "forgejo",
            Forge::Other => "other",
        }
    }

    /// Its own host, where it has one.
    pub fn host(self) -> Option<&'static str> {
        match self {
            Forge::Github => Some("github.com"),
            Forge::Gitlab => Some("gitlab.com"),
            Forge::Forgejo | Forge::Other => None,
        }
    }

    /// The CLI a node signs in to it with, where there is a usual one.
    pub fn program(self) -> Option<&'static str> {
        match self {
            Forge::Github => Some("gh"),
            Forge::Gitlab => Some("glab"),
            Forge::Forgejo => Some("fj"),
            Forge::Other => None,
        }
    }
}

/// How a Git account signs in. Either way pill.dev never holds a token's
/// value: a CLI keeps its own, and an app sign-in names the secret kept.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum GitSignIn {
    /// A CLI already signed in on a node (`gh`, `glab`, `fj`): that node
    /// uses its own login for the account's work.
    Cli {
        node: NodeId,
        /// The CLI. Left out, the forge's usual one.
        #[serde(default)]
        program: String,
    },
    /// Signed in through pill.dev: the name of its kept secret, and `how` it was got (a pasted
    /// token, an OAuth sign-in, or the forge's single sign-on).
    ///
    /// Signed in through pill.dev: the name of the secret kept for it, and
    /// how that secret was got (`how`): a token pasted in, an OAuth sign-in,
    /// or a single sign-on through the forge. Written `token` too.
    #[serde(alias = "token")]
    App {
        /// Left empty with a pasted token (`token` on the command): the hub
        /// names the secret it keeps it under.
        #[serde(default)]
        secret_ref: String,
        #[serde(default, skip_serializing_if = "GitAuth::is_token")]
        how: GitAuth,
    },
}

/// How an app sign-in's secret was got. The forge is asked who it is the
/// same way for each.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum GitAuth {
    /// A personal access token, pasted in.
    #[default]
    Token,
    /// An OAuth sign-in with the forge.
    Oauth,
    /// A single sign-on through the forge's organisation.
    Sso,
}

impl GitAuth {
    pub fn is_token(&self) -> bool {
        *self == GitAuth::Token
    }

    pub fn as_str(self) -> &'static str {
        match self {
            GitAuth::Token => "token",
            GitAuth::Oauth => "oauth",
            GitAuth::Sso => "sso",
        }
    }
}

/// How a Git account was last found.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum GitAccountState {
    #[default]
    Unchecked,
    Ok,
    Failing,
}

/// An account on a Git forge, for a project's repositories, its pull
/// requests and their checks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct GitAccount {
    pub id: GitAccountId,
    pub forge: Forge,
    /// Such as `github.com`, or a self-hosted forge's host.
    pub host: String,
    /// Where the forge is reached, for one that is not at its host's root
    /// or is `other`. Empty: `https://` and the host.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    pub login: String,
    pub sign_in: GitSignIn,
    /// Who may use it. New: everywhere.
    #[serde(default)]
    pub reach: Reach,
    #[serde(default)]
    pub state: GitAccountState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The member's own forge profile it moved onto, not one made for it.
    ///
    /// Set once by `hub.integration_migrate_git`, so the account never
    /// moves again, even once that profile is removed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moved_onto: Option<IntegrationProfileId>,
    pub rev: Revision,
    pub created_rev: Revision,
}

impl GitAccount {
    /// Its kind among integrations: its forge's host, so two accounts on
    /// one host, which could serve the same repository, are of one kind.
    pub fn integration_kind(&self) -> String {
        format!("git: {}", self.host.trim().to_lowercase())
    }
}

/// Where a pull request stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PrState {
    #[default]
    Open,
    Draft,
    Merged,
    Closed,
}

impl PrState {
    /// Still open to work on.
    pub fn open(self) -> bool {
        matches!(self, PrState::Open | PrState::Draft)
    }
}

/// Where a check stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CheckState {
    Queued,
    Running,
    Passed,
    Failed,
    Skipped,
    Cancelled,
}

/// A note on a line of a file: a failing test or lint, or a review comment.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LineNote {
    pub path: String,
    pub line: u32,
    /// Where it ends, for a note on more than one line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_line: Option<u32>,
    pub text: String,
}

/// One of a pull request's checks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PrCheck {
    pub name: String,
    pub state: CheckState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// The failing lines, where the forge gives them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<LineNote>,
}

/// What a reviewer said.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ReviewVerdict {
    Approved,
    ChangesRequested,
    Commented,
}

/// A review, or a comment in one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PrReview {
    /// Who, by their login on the forge.
    pub by: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verdict: Option<ReviewVerdict>,
    #[serde(default)]
    pub text: String,
    /// Its place in the diff, for a comment on a line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on: Option<LineNote>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<Millis>,
}

/// The wall a project-less pull request's tie (`PrLink.project == None`)
/// was made on, pinned so moving its item, its thread, or an ancestor
/// thread across a sealed wall never carries the tie across. A tie in a
/// project is pinned by that project instead (`PrLink.project`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WallPin {
    /// Outside every sealed compartment.
    Open,
    /// Wholly inside one sealed compartment.
    Sealed { compartment: CompartmentId },
    /// Across a wall: seen by nobody but the member.
    Straddle,
}

impl From<crate::registry::Wall> for WallPin {
    fn from(wall: crate::registry::Wall) -> WallPin {
        match wall {
            crate::registry::Wall::Open => WallPin::Open,
            crate::registry::Wall::Sealed(compartment) => WallPin::Sealed { compartment },
            crate::registry::Wall::Straddle => WallPin::Straddle,
        }
    }
}

impl From<&crate::registry::Wall> for WallPin {
    fn from(wall: &crate::registry::Wall) -> WallPin {
        WallPin::from(wall.clone())
    }
}

/// A pull request tied to an item or a thread, with its checks and
/// reviews as the hub last read them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PrLink {
    pub id: PrLinkId,
    pub git_account: GitAccountId,
    /// `owner/name` on the account's forge.
    pub repo: String,
    pub number: u64,
    #[serde(default)]
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<ItemId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    /// The project of its item or thread.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectId>,
    /// In no project, the wall its item and thread were on when it was
    /// tied (or, for one tied before walls were pinned, when it was first
    /// moved): it is seen only from that wall. Always none in a project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wall: Option<WallPin>,
    #[serde(default)]
    pub title: String,
    /// Its head branch's name, as the forge last said: a name in its head
    /// repository, which is `repo` only when `fork` is `Some(false)`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// Whether its head branch is in another repository than `repo`, the
    /// one it merges into (a fork's pull request), as the forge last said;
    /// none while it has not said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fork: Option<bool>,
    #[serde(default)]
    pub state: PrState,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub checks: Vec<PrCheck>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reviews: Vec<PrReview>,
    /// When the hub last read it from the forge.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked_at: Option<Millis>,
    pub rev: Revision,
    pub created_rev: Revision,
}

// The message board's rows are in `crate::board`.

row_kinds! {
    Workspace => "workspace": Workspace,
    Member => "member": Member,
    Device => "device": Device,
    Node => "node": Node,
    Contact => "contact": Contact,
    Project => "project": Project,
    Outcome => "outcome": Outcome,
    Item => "item": Item,
    Playbook => "playbook": Playbook,
    GitAccount => "git_account": GitAccount,
    PrLink => "pr_link": PrLink,
    Health => "health": Health,
    Hold => "hold": Hold,
    Thing => "thing": Thing,
    ItemThing => "item_thing": ItemThing,
    Ask => "ask": Ask,
    Notice => "notice": Notice,
    Rule => "rule": Rule,
    RuleUse => "rule_use": RuleUse,
    Role => "role": Role,
    Model => "model": Model,
    Account => "account": Account,
    SignIn => "sign_in": SignIn,
    Harness => "harness": Harness,
    Thread => "thread": Thread,
    Seen => "seen": Seen,
    Wake => "wake": Wake,
    Routine => "routine": Routine,
    Run => "run": Run,
    Connection => "connection": Connection,
    SessionSource => "source": SessionSource,
    Resource => "resource": Resource,
    Place => "place": Place,
    Provider => "provider": Provider,
    QueueEntry => "queue_entry": QueueEntry,
    Job => "job": Job,
    Page => "page": Page,
    Note => "note": Note,
    Channel => "channel": Channel,
    Plugin => "plugin": Plugin,
    ChannelRule => "channel_rule": ChannelRule,
    Recall => "recall": Recall,
    BoardChannel => "board_channel": BoardChannel,
    BoardPost => "board_post": BoardPost,
    Compartment => "compartment": Compartment,
    BoardLabel => "board_label": BoardLabel,
    BoardClaim => "board_claim": BoardClaim,
    BoardSchedule => "board_schedule": BoardSchedule,
    BoardWatch => "board_watch": BoardWatch,
    BoardRead => "board_read": BoardRead,
    BoardGrant => "board_grant": BoardGrant,
    BoardSchema => "board_schema": BoardSchema,
    Dictation => "dictation": crate::dictation::Dictation,
    Tts => "tts": crate::tts::Tts,
    WikiPage => "wiki_page": WikiPage,
    WikiRevision => "wiki_revision": WikiRevision,
    WikiReviewSchedule => "wiki_review_schedule": WikiReviewSchedule,
    WikiAsset => "wiki_asset": WikiAsset,
    OutwardAction => "outward_action": crate::outward::OutwardAction,
    SidebarPage => "sidebar_page": crate::sidebar_page::SidebarPage,
    SidebarPageEntry => "sidebar_page_entry": crate::sidebar_page::SidebarPageEntry,
    AssistantRequest => "assistant_request": crate::assistant::AssistantRequest,
    Preapproval => "preapproval": crate::assistant::Preapproval,
    AuditEntry => "audit_entry": crate::assistant::AuditEntry,
    A2aMessage => "a2a_message": crate::assistant::A2aMessage,
    Subscription => "subscription": crate::assistant::Subscription,
    Skill => "skill": crate::skills_mcp::SkillRow,
    McpServer => "mcp_server": crate::skills_mcp::McpServerRow,
    IntegrationConnection => "integration_connection": crate::integrations::IntegrationConnectionRow,
    IntegrationProfile => "integration_profile": crate::integrations::IntegrationProfileRow,
    IntegrationAccess => "integration_access": crate::integrations::IntegrationAccessPolicy,
    IntegrationThreadGrant => "integration_thread_grant": crate::integrations::IntegrationThreadGrant,
    IntegrationAccessRequest => "integration_access_request": crate::integrations::IntegrationAccessRequestRow,
    IntegrationSession => "integration_session": crate::integration_sessions::IntegrationSessionRow,
    Deliverable => "deliverable": crate::deliverable::Deliverable,
    DeliverableRevision => "deliverable_revision": crate::deliverable::DeliverableRevision,
    DeliverableNote => "deliverable_note": crate::deliverable::DeliverableNote,
    DeliverablePin => "deliverable_pin": crate::deliverable::DeliverablePin,
    Decision => "decision": crate::decision::DecisionRow,
    AssistantNote => "assistant_note": crate::assistant::AssistantNoteRow,
    Snippet => "snippet": crate::composer::SnippetRow,
    ComposerDraft => "composer_draft": crate::composer::ComposerDraftRow,
}

/// A row, named by its kind and its key.
#[derive(
    Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
pub struct RowRef {
    pub kind: RowKind,
    pub id: String,
}

impl RowRef {
    pub fn new(kind: RowKind, id: impl Into<String>) -> RowRef {
        RowRef {
            kind,
            id: id.into(),
        }
    }
}

impl std::fmt::Display for RowRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {}", self.kind.as_str(), self.id)
    }
}

/// The key of the one workspace row.
pub const WORKSPACE_KEY: &str = "workspace";

impl AnyRow {
    /// The row's key within its kind.
    pub fn key(&self) -> String {
        match self {
            AnyRow::Workspace(_) => WORKSPACE_KEY.to_owned(),
            AnyRow::Member(r) => r.id.to_string(),
            AnyRow::Device(r) => r.id.to_string(),
            AnyRow::Node(r) => r.id.to_string(),
            AnyRow::Contact(r) => r.id.to_string(),
            AnyRow::Project(r) => r.id.to_string(),
            AnyRow::Outcome(r) => r.id.to_string(),
            AnyRow::Item(r) => r.id.to_string(),
            AnyRow::Playbook(r) => r.id.to_string(),
            AnyRow::GitAccount(r) => r.id.to_string(),
            AnyRow::PrLink(r) => r.id.to_string(),
            AnyRow::Health(r) => r.of.key(),
            AnyRow::Hold(r) => r.id.to_string(),
            AnyRow::Thing(r) => r.id.to_string(),
            AnyRow::ItemThing(r) => item_thing_key(&r.item, &r.thing),
            AnyRow::Ask(r) => r.id.to_string(),
            AnyRow::Notice(r) => r.id.to_string(),
            AnyRow::Rule(r) => r.id.to_string(),
            AnyRow::RuleUse(r) => rule_use_key(&r.rule, r.seq),
            AnyRow::Role(r) => r.id.to_string(),
            AnyRow::Model(r) => r.name.clone(),
            AnyRow::Account(r) => r.name.clone(),
            AnyRow::SignIn(r) => r.account.clone(),
            AnyRow::Harness(r) => r.name.clone(),
            AnyRow::Thread(r) => r.id.to_string(),
            AnyRow::Seen(r) => seen_key(&r.member, &r.row),
            AnyRow::Wake(r) => r.id.to_string(),
            AnyRow::Routine(r) => r.id.to_string(),
            AnyRow::Run(r) => r.id.to_string(),
            AnyRow::Connection(r) => r.id.to_string(),
            AnyRow::SessionSource(r) => format!("{}:{}", r.node, r.path),
            AnyRow::Resource(r) => r.id.to_string(),
            AnyRow::Place(r) => r.id.to_string(),
            AnyRow::Provider(r) => r.name.clone(),
            AnyRow::QueueEntry(r) => r.who.key(),
            AnyRow::Job(r) => r.id.to_string(),
            AnyRow::Page(r) => r.id.to_string(),
            AnyRow::Note(r) => r.id.to_string(),
            AnyRow::Channel(r) => r.name.clone(),
            AnyRow::Plugin(r) => r.id.clone(),
            AnyRow::ChannelRule(r) => format!("{}:{}", r.channel, r.matches),
            AnyRow::Recall(r) => r.id.to_string(),
            AnyRow::BoardChannel(r) => r.id.to_string(),
            AnyRow::BoardPost(r) => r.id.to_string(),
            AnyRow::Compartment(r) => r.id.to_string(),
            AnyRow::BoardLabel(r) => board_label_key(&r.post, &r.key),
            AnyRow::BoardClaim(r) => r.id.to_string(),
            AnyRow::BoardSchedule(r) => r.id.to_string(),
            AnyRow::BoardWatch(r) => r.id.to_string(),
            AnyRow::BoardRead(r) => board_read_key(&r.reader, &r.project),
            AnyRow::BoardGrant(r) => r.id.to_string(),
            AnyRow::BoardSchema(r) => r.name.clone(),
            AnyRow::Dictation(_) => crate::dictation::DICTATION_KEY.to_owned(),
            AnyRow::Tts(_) => crate::tts::TTS_KEY.to_owned(),
            AnyRow::WikiPage(r) => r.id.to_string(),
            AnyRow::WikiRevision(r) => wiki_revision_key(&r.page, r.version),
            AnyRow::WikiReviewSchedule(r) => r.project.to_string(),
            AnyRow::WikiAsset(r) => r.id.to_string(),
            AnyRow::OutwardAction(r) => r.id.to_string(),
            AnyRow::SidebarPage(r) => r.id.to_string(),
            AnyRow::SidebarPageEntry(r) => r.id.to_string(),
            AnyRow::AssistantRequest(r) => r.id.to_string(),
            AnyRow::Preapproval(r) => r.id.to_string(),
            AnyRow::AuditEntry(r) => r.id.to_string(),
            AnyRow::A2aMessage(r) => r.id.to_string(),
            AnyRow::Subscription(r) => r.id.to_string(),
            AnyRow::Skill(r) => r.id.to_string(),
            AnyRow::McpServer(r) => r.id.to_string(),
            AnyRow::IntegrationConnection(r) => r.id.to_string(),
            AnyRow::IntegrationProfile(r) => r.id.to_string(),
            AnyRow::IntegrationAccess(r) => r.key(),
            AnyRow::IntegrationThreadGrant(r) => r.id.to_string(),
            AnyRow::IntegrationAccessRequest(r) => r.id.to_string(),
            AnyRow::IntegrationSession(r) => r.id.to_string(),
            AnyRow::Deliverable(r) => r.id.to_string(),
            AnyRow::DeliverableRevision(r) => r.id.to_string(),
            AnyRow::DeliverableNote(r) => r.id.to_string(),
            AnyRow::DeliverablePin(r) => r.subject.key(),
            AnyRow::Decision(r) => r.id.to_string(),
            AnyRow::AssistantNote(r) => r.id.to_string(),
            AnyRow::Snippet(r) => r.id.to_string(),
            AnyRow::ComposerDraft(r) => r.id.clone(),
        }
    }

    pub fn row_ref(&self) -> RowRef {
        RowRef::new(self.kind(), self.key())
    }
}

pub fn item_thing_key(item: &ItemId, thing: &ThingId) -> String {
    format!("{item}:{thing}")
}

pub fn rule_use_key(rule: &RuleId, seq: u32) -> String {
    format!("{rule}:{seq:010}")
}

/// A list a member reads on every device, whose seen mark is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SeenList {
    /// `what_changed`: a legacy wire key no screen writes, still accepted
    /// and read; it was the changes made while he was away.
    WhatChanged,
    /// The Inbox (`needs_you` on the wire): what waits on him.
    NeedsYou,
}

impl SeenList {
    pub fn as_str(self) -> &'static str {
        match self {
            SeenList::WhatChanged => "what_changed",
            SeenList::NeedsYou => "needs_you",
        }
    }

    /// The row a list's seen mark names: the workspace's list.
    pub fn row(self) -> RowRef {
        RowRef::new(RowKind::Workspace, format!("list:{}", self.as_str()))
    }
}

pub fn seen_key(member: &MemberId, row: &RowRef) -> String {
    format!("{member}:{}:{}", row.kind.as_str(), row.id)
}

/// The collections a client syncs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SyncCollection {
    /// Projects, outcomes, roles, rules, places, providers, queue, members,
    /// contacts, models, accounts, harnesses, nodes, channels, routines,
    /// connections, resources, playbooks, holds, wiki pages and their
    /// Hive Review schedules, outward actions, sidebar pages (their
    /// manifests: never their store, datasets or diagnostics), integrations'
    /// connections, profiles, places' access and Allow once grants (Wave B:
    /// never a secret, which stays on the machine that keeps it), the
    /// skills and MCP servers the hub keeps (their manifests and named
    /// secrets: never a file's bytes or a secret's value), the composer's
    /// prompt snippets, and the workspace row. Never a wiki's pictures: they are read on demand
    /// (`wiki.asset_list`, `wiki.asset_read`), not synced.
    Core,
    /// Open items, their things, open asks, pending wakes, notices, the
    /// newest 200 recalls, each routine's newest runs, each thread's newest
    /// jobs, threads' requests for an integration, and the metered
    /// integration sessions still running (or owing a stop), and the drafts
    /// members have not sent (whatever thread each is in: a client with a
    /// working set is sent every one, so none is hidden with a thread at
    /// rest).
    Open,
    /// The thread index, and `seen`.
    Threads,
}

impl SyncCollection {
    pub const ALL: [SyncCollection; 3] = [
        SyncCollection::Core,
        SyncCollection::Open,
        SyncCollection::Threads,
    ];

    /// The kinds of row the collection can hold.
    pub fn kinds(&self) -> &'static [RowKind] {
        match self {
            SyncCollection::Core => &[
                RowKind::Workspace,
                RowKind::Project,
                RowKind::Outcome,
                RowKind::Role,
                RowKind::Rule,
                RowKind::Place,
                RowKind::Provider,
                RowKind::QueueEntry,
                RowKind::Member,
                RowKind::Contact,
                RowKind::Model,
                RowKind::Account,
                RowKind::SignIn,
                RowKind::Harness,
                RowKind::Node,
                RowKind::Device,
                RowKind::Channel,
                RowKind::Plugin,
                RowKind::ChannelRule,
                RowKind::Routine,
                RowKind::Connection,
                RowKind::Resource,
                RowKind::Playbook,
                RowKind::Hold,
                RowKind::SessionSource,
                RowKind::GitAccount,
                RowKind::Health,
                RowKind::Compartment,
                RowKind::Dictation,
                RowKind::Tts,
                RowKind::WikiPage,
                RowKind::WikiReviewSchedule,
                RowKind::OutwardAction,
                RowKind::SidebarPage,
                RowKind::Decision,
                RowKind::AssistantRequest,
                RowKind::AssistantNote,
                RowKind::Snippet,
                RowKind::Preapproval,
                RowKind::AuditEntry,
                RowKind::A2aMessage,
                RowKind::Subscription,
                RowKind::IntegrationConnection,
                RowKind::IntegrationProfile,
                RowKind::IntegrationAccess,
                RowKind::IntegrationThreadGrant,
                RowKind::Skill,
                RowKind::McpServer,
            ],
            SyncCollection::Open => &[
                RowKind::Item,
                RowKind::Thing,
                RowKind::ItemThing,
                RowKind::Ask,
                RowKind::Wake,
                RowKind::Notice,
                RowKind::Recall,
                RowKind::Run,
                RowKind::PrLink,
                RowKind::Job,
                RowKind::IntegrationAccessRequest,
                RowKind::IntegrationSession,
                RowKind::ComposerDraft,
            ],
            SyncCollection::Threads => &[RowKind::Thread, RowKind::Seen],
        }
    }
}

/// One change in a collection since a revision.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "change", rename_all = "snake_case")]
pub enum Change {
    /// The row as it is now. It carries the revision that last changed it.
    Put { row: AnyRow },
    /// The row is no longer in the collection: removed, or no longer open.
    Gone { row: RowRef, rev: Revision },
}

impl Change {
    pub fn rev(&self) -> Revision {
        match self {
            Change::Put { row } => row.rev(),
            Change::Gone { rev, .. } => *rev,
        }
    }
    pub fn row_ref(&self) -> RowRef {
        match self {
            Change::Put { row } => row.row_ref(),
            Change::Gone { row, .. } => row.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Who named a thread is one word on the wire and in its row, one of
    /// the three every build reads: a title the hub gave is told apart by
    /// a field of its own (`title_by_hub`), left out while false, which a
    /// build from before it skips and a row from before it lacks.
    #[test]
    fn who_named_a_thread_is_one_of_three_words_and_a_title_of_the_hubs_a_field_of_its_own() {
        for (by, word) in [(NamedBy::Auto, "auto"), (NamedBy::Member, "member"), (NamedBy::Hive, "hive")] {
            assert_eq!(serde_json::to_value(by).unwrap(), serde_json::json!(word), "{by:?}");
            assert_eq!(serde_json::from_value::<NamedBy>(serde_json::json!(word)).unwrap(), by, "{word}");
        }
        assert_eq!(NamedBy::default(), NamedBy::Auto);

        // A row from before the field: not known to be the hub's.
        let before = serde_json::json!({ "id": "thr_01JD0000000000000000000001", "title": "Walrus party", "named_by": "hive", "state": "asleep", "origin": { "kind": "member", "member": "mem_01JD0000000000000000000003" }, "rev": 1, "created_rev": 1 });
        let mut row: Thread = serde_json::from_value(before).unwrap();
        assert!(!row.title_by_hub);
        let kept = serde_json::to_value(&row).unwrap();
        assert!(kept.get("title_by_hub").is_none(), "left out while false: {kept}");
        // The hub's: said beside `hive`, and read back.
        row.title_by_hub = true;
        let kept = serde_json::to_value(&row).unwrap();
        assert_eq!((&kept["named_by"], &kept["title_by_hub"]), (&serde_json::json!("hive"), &serde_json::json!(true)));
        assert_eq!(serde_json::from_value::<Thread>(kept).unwrap(), row);
    }

    /// A holder, a proof or a wait refused in words says the caller's back
    /// cut and made plain, and what to say instead whole, all within the 256
    /// characters the hub cuts a type's own error to
    /// (`tool_args::plain_serde_error`).
    #[test]
    fn words_refused_are_said_back_cut_and_the_remedy_whole() {
        const HUB_CUTS_AT: usize = 256;
        const TIME: &str = "say `time:<ms>`, in ms since 1970";
        fn refused<T: std::str::FromStr<Err = String> + std::fmt::Debug>(text: &str) -> String {
            text.parse::<T>().expect_err(text)
        }
        let long = "x".repeat(100_000);
        let cut = |begins: &str| format!("`{begins}{}…`", "x".repeat(64 - begins.len()));
        let wait = format!("nothing to wait on: say {WAIT_ON_WORDS}, or `{{\"on\": ...}}` as `item_wait` takes it");
        for (said, begins, remedy) in [
            (refused::<Holder>(&long), cut(""), format!(" is no holder: say {HOLDER_WORDS}")),
            (refused::<Holder>(&format!("time:{long}")), cut("time:"), format!(" is no time: {TIME}")),
            (refused::<Holder>("outside: "), "`outside:`".to_owned(), format!(" names nobody: a holder is {HOLDER_WORDS}")),
            (refused::<Holder>("a`b\n\u{1b}c"), r"`a?b\n\u{1b}c`".to_owned(), format!(" is no holder: say {HOLDER_WORDS}")),
            (refused::<Holder>("hive"), "`hive`".to_owned(), format!(" is no holder: say {HOLDER_WORDS}")),
            (refused::<Holder>(&format!("rol_{long}")), cut("rol_"), " does not end in a ULID".to_owned()),
            (refused::<Holder>(&format!("mem_{long}")), cut("mem_"), " does not end in a ULID".to_owned()),
            (refused::<ClosesOn>(&long), cut(""), format!(" proves nothing done: say {CLOSES_ON_WORDS}")),
            (refused::<ClosesOn>("a`b\r"), "`a?b`".to_owned(), format!(" proves nothing done: say {CLOSES_ON_WORDS}")),
            (refused::<ClosesOn>(&format!("ask_{long}")), cut("ask_"), " does not end in a ULID".to_owned()),
            (refused::<WaitOn>(&long), cut(""), format!(" is {wait}")),
            (refused::<WaitOn>("a`\u{2028}b"), r"`a?\u{2028}b`".to_owned(), format!(" is {wait}")),
            (refused::<WaitOn>(&format!("time:{long}")), cut("time:"), format!(" is no time: {TIME}")),
            (refused::<WaitOn>(&format!("itm_{long}")), cut("itm_"), " does not end in a ULID".to_owned()),
            (refused::<WaitOn>(&format!("hld_{long}")), cut("hld_"), " does not end in a ULID".to_owned()),
        ] {
            assert_eq!(said, format!("{begins}{remedy}"));
            assert!(said.chars().count() <= HUB_CUTS_AT, "{} characters: {said}", said.chars().count());
        }
    }

    /// Which folders a thread reaches on a machine, over every way the
    /// workspace, the machine, the project and the project on that machine
    /// may each say: the last wins outright; the machine and the project
    /// set against each other are the narrower; one alone is it; none, the
    /// workspace's. Outside every project, the machine's, else the
    /// workspace's.
    #[test]
    fn folder_access_is_read_the_same_way_everywhere() {
        use FolderAccessMode::{AllFolders, FineGrained};
        let id: NodeId = "nod_01JD0000000000000000000001".parse().unwrap();
        let other: NodeId = "nod_01JD0000000000000000000002".parse().unwrap();
        let mut node: Node = serde_json::from_value(serde_json::json!({ "id": id, "name": "Studio", "public_key": "", "rev": 1, "created_rev": 1 })).unwrap();
        let said = [None, Some(AllFolders), Some(FineGrained)];
        for workspace in [AllFolders, FineGrained] {
            for machine in said {
                node.folder_access = machine;
                assert_eq!(effective_folder_access(workspace, &node, None), machine.unwrap_or(workspace), "outside a project: {workspace:?} {machine:?}");
                for project in said {
                    let mut settings = ProjectSettings { folder_access: project, ..ProjectSettings::default() };
                    settings.folder_access_machines.push(ProjectMachineFolderAccess { node: other.clone(), mode: FineGrained });
                    let want = match (project, machine) {
                        (Some(AllFolders), Some(FineGrained)) | (Some(FineGrained), Some(AllFolders)) => FineGrained,
                        (Some(one), _) | (None, Some(one)) => one,
                        (None, None) => workspace,
                    };
                    assert_eq!(effective_folder_access(workspace, &node, Some(&settings)), want, "{workspace:?} {machine:?} {project:?}: another machine's word is none here");
                    for own in [AllFolders, FineGrained] {
                        let mut settings = settings.clone();
                        settings.folder_access_machines.push(ProjectMachineFolderAccess { node: id.clone(), mode: own });
                        assert_eq!(effective_folder_access(workspace, &node, Some(&settings)), own, "{workspace:?} {machine:?} {project:?} {own:?}");
                        // Said twice, against itself: the narrower.
                        settings.folder_access_machines.push(ProjectMachineFolderAccess { node: id.clone(), mode: AllFolders });
                        assert_eq!(effective_folder_access(workspace, &node, Some(&settings)), own);
                    }
                }
            }
        }
    }

    /// Unset, folder access is not written at all, so a row that says
    /// nothing of it is the row a build before wrote; a row without it is
    /// every folder. A thread says none of its paths were given it.
    #[test]
    fn folder_access_left_alone_leaves_every_row_as_it_was() {
        let settings = serde_json::to_value(ProjectSettings::default()).unwrap();
        assert!(settings.get("folder_access").is_none() && settings.get("folder_access_machines").is_none(), "{settings}");
        assert_eq!(serde_json::from_value::<ProjectSettings>(settings).unwrap().folder_access, None);
        assert_eq!(serde_json::to_value([FolderAccessMode::AllFolders, FolderAccessMode::FineGrained]).unwrap(), serde_json::json!(["all_folders", "fine_grained"]));
        assert!(FolderAccessMode::default().is_default() && !FolderAccessMode::FineGrained.is_default());
        let node: Node = serde_json::from_value(serde_json::json!({ "id": "nod_01JD0000000000000000000001", "name": "Studio", "public_key": "", "rev": 1, "created_rev": 1 })).unwrap();
        assert!(node.folder_access.is_none() && serde_json::to_value(&node).unwrap().get("folder_access").is_none());
    }

    /// A wiki's pictures are a kind of row still, but no collection a
    /// client syncs holds them: they are read on demand.
    #[test]
    fn a_wiki_picture_is_a_row_no_collection_syncs() {
        assert_eq!(RowKind::parse("wiki_asset"), Some(RowKind::WikiAsset));
        assert!(RowKind::ALL.contains(&RowKind::WikiAsset));
        assert!(!SyncCollection::ALL.iter().any(|c| c.kinds().contains(&RowKind::WikiAsset)), "pictures are read on demand, never synced");
    }

    /// A direct sign-in the hub worked out no added harness for is not in
    /// use; one a harness runs on, an API key, one leased, one of a
    /// provider pill ships no harness of, and one whose harnesses were not
    /// worked out (a gateway run alone) are.
    #[test]
    fn a_direct_sign_in_is_in_use_while_an_added_harness_runs_on_it() {
        let view = |kind: &str, provider: &str| -> AccountView {
            let row: Account = serde_json::from_value(serde_json::json!({ "name": "account:codex", "kind": kind, "provider": provider, "format": "responses", "address": "https://chatgpt.com/backend-api/codex", "credential": "account:codex", "state": "ok", "rev": 1, "created_rev": 1 })).unwrap();
            let mut view = row.view(0);
            view.only_harnesses = true;
            view
        };
        let unused = view("sign_in", "codex");
        assert!(!unused.sign_in_in_use(), "no added harness runs on it");
        let mut alias = view("sign_in", "OpenAI");
        assert!(!alias.sign_in_in_use(), "by an older name of its provider too");
        alias.harnesses = vec!["codex-security".into()];
        assert!(alias.sign_in_in_use());
        let mut used = unused.clone();
        used.harnesses = vec!["codex".into()];
        assert!(used.sign_in_in_use(), "a harness runs on it");
        let mut leased = unused.clone();
        leased.leased = true;
        assert!(leased.sign_in_in_use(), "leased: filtered apart, never renewed or read");
        let mut alone = unused.clone();
        alone.only_harnesses = false;
        assert!(alone.sign_in_in_use(), "a gateway run alone works out no harnesses");
        assert!(view("key", "codex").sign_in_in_use(), "an API key is kept as ever");
        assert!(view("sign_in", "acme").sign_in_in_use(), "a provider pill ships no harness of");
        for provider in ["claude", "google-antigravity", "muse", "opencode"] {
            assert!(!view("sign_in", provider).sign_in_in_use(), "{provider}");
        }
    }

    #[test]
    fn a_repo_link_kept_before_profiles_reads_as_it_was_and_one_may_name_a_profile() {
        let old: RepoLink = serde_json::from_value(serde_json::json!({ "repo": "acme/site", "git_account": "gac_01ARZ3NDEKTSV4RRFFQ69G5FAV" })).unwrap();
        assert_eq!(old.git_account.as_ref().map(|g| g.as_str()), Some("gac_01ARZ3NDEKTSV4RRFFQ69G5FAV"));
        assert_eq!(old.profile, None);
        assert_eq!(serde_json::to_value(&old).unwrap(), serde_json::json!({ "repo": "acme/site", "git_account": "gac_01ARZ3NDEKTSV4RRFFQ69G5FAV" }));
        let new: RepoLink = serde_json::from_value(serde_json::json!({ "repo": "acme/site", "profile": "ipf_01ARZ3NDEKTSV4RRFFQ69G5FAV" })).unwrap();
        assert_eq!((new.git_account.is_none(), new.profile.as_ref().map(|p| p.as_str())), (true, Some("ipf_01ARZ3NDEKTSV4RRFFQ69G5FAV")));
        assert_eq!(serde_json::to_value(&new).unwrap(), serde_json::json!({ "repo": "acme/site", "profile": "ipf_01ARZ3NDEKTSV4RRFFQ69G5FAV" }));
        let both: RepoLink = serde_json::from_value(serde_json::json!({ "repo": "acme/site", "git_account": "gac_01ARZ3NDEKTSV4RRFFQ69G5FAV", "profile": "ipf_01ARZ3NDEKTSV4RRFFQ69G5FAV", "no_ai_attribution": true })).unwrap();
        assert!(both.git_account.is_some() && both.profile.is_some() && both.no_ai_attribution);
    }

    /// `no_ai_attribution` is off unless set, and a link without it reads
    /// and writes as one from before it.
    #[test]
    fn a_repo_link_opts_into_no_ai_attribution() {
        let account: GitAccountId = "gac_01JD0000000000000000000001".parse().unwrap();
        let old: RepoLink = serde_json::from_value(serde_json::json!({ "repo": "acme/site", "git_account": account })).unwrap();
        assert!(!old.no_ai_attribution);
        assert_eq!(serde_json::to_value(&old).unwrap(), serde_json::json!({ "repo": "acme/site", "git_account": account }));
        let strict: RepoLink = serde_json::from_value(serde_json::json!({ "repo": "acme/site", "git_account": account, "no_ai_attribution": true })).unwrap();
        assert!(strict.no_ai_attribution);
        assert_eq!(serde_json::to_value(&strict).unwrap()["no_ai_attribution"], serde_json::json!(true));
        let schema = serde_json::to_value(schemars::schema_for!(RepoLink)).unwrap();
        assert!(schema["properties"]["no_ai_attribution"].is_object(), "offered to tools: {schema}");
    }

    /// A thread only reads when its role does or a thread it helps does, at
    /// any depth up to the limit; a chain going on past it reads as
    /// read-only, and one that ends (a missing thread, a handoff) does not.
    #[test]
    fn a_reader_is_found_up_the_helper_chain_and_a_chain_too_deep_fails_closed() {
        let mut ids = crate::IdGen::new();
        let chain: Vec<ThreadId> = (0..=HELPER_WALK_LIMIT + 1).map(|n| ids.id(n as i64 + 1)).collect();
        // chain[n] helps chain[n + 1]; only the last one's role reads.
        let look = |reader: usize, ends_at: Option<usize>| {
            let chain = chain.clone();
            move |id: &ThreadId| -> Result<Option<(bool, Option<ThreadId>)>, ()> {
                let n = chain.iter().position(|t| t == id).unwrap();
                if ends_at == Some(n) {
                    return Ok(None);
                }
                Ok(Some((n == reader, chain.get(n + 1).cloned())))
            }
        };
        let last = chain.len() - 1;
        assert_eq!(reads_only_through_helpers(&chain[0], look(0, None)), Ok(true), "its own role reads");
        assert_eq!(reads_only_through_helpers(&chain[0], look(HELPER_WALK_LIMIT - 1, None)), Ok(true), "the farthest one looked at");
        assert_eq!(reads_only_through_helpers(&chain[0], look(usize::MAX, Some(3))), Ok(false), "a chain that ends, with no reader in it");
        assert_eq!(reads_only_through_helpers(&chain[last], look(usize::MAX, None)), Ok(false), "no parent, no reader");
        assert_eq!(reads_only_through_helpers(&chain[0], look(usize::MAX, None)), Ok(true), "a chain past the limit fails closed");
        assert_eq!(reads_only_through_helpers(&chain[0], look(last, None)), Ok(true), "a reader past the limit: read-only too");
        let parent = chain[1].clone();
        assert_eq!(helper_parent(Some(&ThreadParent { thread: parent.clone(), parent_as: ParentAs::Helper })), Some(parent.clone()));
        assert_eq!(helper_parent(Some(&ThreadParent { thread: parent.clone(), parent_as: ParentAs::Handoff })), None, "a handoff is no helper");
        assert_eq!(helper_parent(Some(&ThreadParent { thread: parent.clone(), parent_as: ParentAs::Fork })), None, "a fork is no helper");
        assert_eq!(helper_parent(None), None);
        // A fork is said as one on the wire, and read back as one.
        let fork = ThreadParent { thread: parent, parent_as: ParentAs::Fork };
        let said = serde_json::to_value(&fork).unwrap();
        assert_eq!(said["as"], "fork");
        assert_eq!(serde_json::from_value::<ThreadParent>(said).unwrap(), fork);
    }

    /// A thread's end is told to its helper parent (as its helper), to the
    /// thread it was handed off from or the thread that started it (not as
    /// a helper), and to nobody for a fork or a thread nothing started.
    #[test]
    fn a_threads_end_is_told_to_its_parent_or_starter_and_never_a_forks_source() {
        let id = |n: usize| -> ThreadId { format!("thr_01ARZ3NDEKTSV4RRFF{n:08}").parse().unwrap() };
        let thread = |origin: serde_json::Value, parent: Option<(&str, usize)>| -> Thread {
            let mut t: Thread = serde_json::from_value(serde_json::json!({ "id": id(9).to_string(), "state": "warm", "origin": origin, "rev": 0, "created_rev": 0 })).unwrap();
            t.parent = parent.map(|(as_, n)| serde_json::from_value(serde_json::json!({ "thread": id(n).to_string(), "as": as_ })).unwrap());
            t
        };
        let member = serde_json::json!({ "kind": "member", "member": "mem_01ARZ3NDEKTSV4RRFFQ69G5F01" });
        let started = serde_json::json!({ "kind": "thread", "thread": id(2).to_string() });
        let helper = thread(started.clone(), Some(("helper", 1)));
        assert_eq!(waited_parent_of(&helper), Some((&id(1), true)), "a helper: its parent, as its helper");
        let handoff = thread(member.clone(), Some(("handoff", 1)));
        assert_eq!(waited_parent_of(&handoff), Some((&id(1), false)), "a handoff: the thread it came from");
        let fork = thread(member.clone(), Some(("fork", 1)));
        assert_eq!(waited_parent_of(&fork), None, "a fork: nobody, its source never waits on it");
        let fork_started = thread(started.clone(), Some(("fork", 1)));
        assert_eq!(waited_parent_of(&fork_started), None, "a fork is never its starter's either");
        let delegated = thread(started, None);
        assert_eq!(waited_parent_of(&delegated), Some((&id(2), false)), "a delegated thread: the thread that started it");
        assert_eq!(waited_parent_of(&thread(member, None)), None, "nothing started it");
    }

    /// The credentialed addresses a row kept before they were refused may
    /// hold, each with its secret, and what it is written as.
    const KEPT_CREDENTIALED: [(&str, &str, &str); 5] = [
        ("https://user:tok3n-a@github.com/org/repo.git", "tok3n-a", "https://***@github.com/org/repo.git"),
        ("https:///user:tok3n-b@host.example/repo.git", "tok3n-b", "https:///***@host.example/repo.git"),
        ("https::https://user:tok3n-c@host.example/r.git", "tok3n-c", "https::https://***@host.example/r.git"),
        ("ssh://git:tok3n-d@host.example/r.git", "tok3n-d", "ssh://***@host.example/r.git"),
        ("user:tok3n-e@github.com:org/repo.git", "tok3n-e", "***@github.com:org/repo.git"),
    ];

    /// Clean addresses a row may hold: written exactly as kept.
    const KEPT_CLEAN: [&str; 7] = [
        "https://github.com/org/repo.git",
        "/local/path",
        "~/skills/clean-copy",
        "file:///srv/user@host/repo.git",
        "myhost:/user@dir/repo.git",
        "git@github.com:org/repo.git",
        "",
    ];

    /// A skill kept with a user name, token or password in its address (a
    /// row from before they were refused) is read as kept, so the hub can
    /// find it, but never written or shown with it: not in JSON (the
    /// record's copy, the feed, every read), not in `Debug`. A clean one is
    /// written byte for byte as before.
    #[test]
    fn a_kept_skill_address_is_never_written_or_shown_with_its_secret() {
        for (kept, secret, said) in KEPT_CREDENTIALED {
            let row = serde_json::json!({"name": "kit", "from": kept, "on": true}).to_string();
            let mut skill: NodeSkill = serde_json::from_str(&row).unwrap();
            assert_eq!(skill.from, kept, "read as kept");
            let written = serde_json::to_string(&skill).unwrap();
            let shown = format!("{skill:?} {skill:#?}");
            let node_json = serde_json::to_string(&vec![skill.clone()]).unwrap();
            for text in [&written, &shown, &node_json] {
                assert!(!text.contains(secret), "{kept}: {text}");
            }
            assert_eq!(serde_json::to_value(&skill).unwrap()["from"], said, "{kept}");
            // Another address than the one a node cloned from: it takes that
            // clone (the secret in its `.git/config`) away.
            assert_ne!(said, kept, "{kept}");
            // Read back, it is what it was written as, and stays so.
            let back: NodeSkill = serde_json::from_str(&written).unwrap();
            assert_eq!(back.from, said);
            assert_eq!(serde_json::to_string(&back).unwrap(), written, "{kept}: once is enough");
            assert!(skill.redact_from(), "{kept}");
            assert_eq!(skill.from, said);
            assert!(!skill.redact_from(), "{kept}: cut once");
        }
        for kept in KEPT_CLEAN {
            let mut skill = NodeSkill { name: "kit".into(), from: kept.into(), on: true, projects: Vec::new() };
            assert_eq!(serde_json::to_value(&skill).unwrap(), serde_json::json!({"name": "kit", "from": kept, "on": true}), "{kept}");
            assert!(format!("{skill:?}").contains(&format!("{kept:?}")), "{kept}");
            assert!(!skill.redact_from(), "{kept}");
            assert_eq!(skill.from, kept);
        }
    }

    /// An MCP server kept with a user name, token or password in its
    /// address (a row from before they were refused) is read as kept, so
    /// the hub can find it, but never written or shown with it: not in JSON
    /// (the record's copy, the feed, the settings a node is sent), not in
    /// `Debug`. A clean address and a command line, whatever its words, are
    /// written byte for byte as before.
    #[test]
    fn a_kept_mcp_address_is_never_written_or_shown_with_its_secret() {
        for (kept, secret, said) in [
            ("https://user:mcp-tok-a@mcp.example/mcp", "mcp-tok-a", "https://***@mcp.example/mcp"),
            ("HTTP://mcp-tok-b@127.0.0.1:8080/mcp", "mcp-tok-b", "HTTP://***@127.0.0.1:8080/mcp"),
            ("https:///user:mcp-tok-c@mcp.example/mcp?key=1", "mcp-tok-c", "https:///***@mcp.example/mcp?key=1"),
        ] {
            let row = serde_json::json!({"name": "docs", "target": kept, "on": true, "projects": ["prj_01M97EWDP5QCEZDEZM20FGYDE0"]}).to_string();
            let mut server: McpServer = serde_json::from_str(&row).unwrap();
            assert_eq!(server.target, kept, "read as kept");
            let written = serde_json::to_string(&server).unwrap();
            let shown = format!("{server:?} {server:#?}");
            for text in [&written, &shown, &serde_json::to_string(&vec![server.clone()]).unwrap()] {
                assert!(!text.contains(secret), "{kept}: {text}");
            }
            assert_eq!(serde_json::to_value(&server).unwrap()["target"], said, "{kept}");
            let back: McpServer = serde_json::from_str(&written).unwrap();
            assert_eq!(back.target, said);
            assert_eq!(serde_json::to_string(&back).unwrap(), written, "{kept}: once is enough");
            assert!(server.redact_target(), "{kept}");
            assert_eq!(server.target, said);
            assert!(!server.redact_target(), "{kept}: cut once");
        }
        for kept in ["https://mcp.example/mcp?key=abc", "gh-mcp --stdio", "npx -y @modelcontextprotocol/server-postgres postgresql://user:pass@localhost/db", ""] {
            let mut server = McpServer { name: "docs".into(), target: kept.into(), on: true, projects: Vec::new() };
            assert_eq!(serde_json::to_value(&server).unwrap(), serde_json::json!({"name": "docs", "target": kept, "on": true}), "{kept}");
            assert!(format!("{server:?}").contains(&format!("{kept:?}")), "{kept}");
            assert!(!server.redact_target(), "{kept}");
            assert_eq!(server.target, kept);
        }
    }

    /// A skill or MCP server kept before projects could be named reads as
    /// every thread's, and one of every thread's is written as before: no
    /// `projects` key at all.
    #[test]
    fn a_node_tool_kept_without_projects_is_every_threads() {
        let skill: NodeSkill = serde_json::from_str(r#"{"name": "clean-copy", "from": "~/skills/clean-copy"}"#).unwrap();
        assert!(skill.on && skill.projects.is_empty() && skill.global());
        assert!(!skill.scoped_to(None));
        let server: McpServer = serde_json::from_str(r#"{"name": "github", "target": "gh-mcp", "on": true}"#).unwrap();
        assert!(server.projects.is_empty() && server.global());
        assert_eq!(serde_json::to_value(&skill).unwrap(), serde_json::json!({"name": "clean-copy", "from": "~/skills/clean-copy", "on": true}));
        assert_eq!(serde_json::to_value(&server).unwrap(), serde_json::json!({"name": "github", "target": "gh-mcp", "on": true}));

        let (a, b) = (ProjectId::from_ulid(ulid::Ulid::from_parts(1, 1)), ProjectId::from_ulid(ulid::Ulid::from_parts(2, 2)));
        let scoped: McpServer = serde_json::from_value(serde_json::json!({"name": "tracker", "target": "tracker-mcp", "projects": [a.as_str()]})).unwrap();
        assert_eq!(scoped.projects, vec![a.clone()]);
        assert!(!scoped.global());
        assert!(scoped.scoped_to(Some(&a)) && !scoped.scoped_to(Some(&b)) && !scoped.scoped_to(None));
        let back: McpServer = serde_json::from_value(serde_json::to_value(&scoped).unwrap()).unwrap();
        assert_eq!(back, scoped);
    }

    #[test]
    fn the_same_thing_from_two_tools_has_one_key() {
        assert_eq!(normalize_key("  Release 4.2  "), "release 4.2");
        assert_eq!(
            normalize_key("HTTPS://Example.org/Contract/17/"),
            "example.org/contract/17"
        );
        assert_eq!(
            normalize_key("example.org/contract/17"),
            "example.org/contract/17"
        );
        assert_eq!(
            normalize_key("Supplier   Agreement\tDraft"),
            "supplier agreement draft"
        );
    }

    #[test]
    fn a_full_place_queues_its_work_or_sends_it_on() {
        let word = |when: WhenFull| serde_json::to_value(when).unwrap();
        assert_eq!(
            word(WhenFull::Queue),
            serde_json::json!({ "then": "queue" })
        );
        assert_eq!(word(WhenFull::Next), serde_json::json!({ "then": "next" }));
        assert_eq!(
            word(WhenFull::QueueThenNext { minutes: 5 }),
            serde_json::json!({ "then": "queue_then_next", "minutes": 5 })
        );
    }

    #[test]
    fn every_kind_of_row_has_a_name_that_reads_back() {
        for kind in RowKind::ALL {
            assert_eq!(RowKind::parse(kind.as_str()), Some(*kind));
        }
        assert_eq!(RowKind::ALL.len(), 82);
    }

    #[test]
    fn every_synced_kind_is_in_one_collection() {
        let mut seen = std::collections::HashSet::new();
        for collection in SyncCollection::ALL {
            for kind in collection.kinds() {
                assert!(seen.insert(*kind), "{kind:?} is in two collections");
            }
        }
    }

    fn id<T: std::str::FromStr>(prefix: &str, n: u8) -> T
    where
        T::Err: std::fmt::Debug,
    {
        format!("{prefix}01ARZ3NDEKTSV4RRFFQ69G5F{n:02}").parse().unwrap()
    }

    #[test]
    fn everywhere_reaches_every_project_and_thread_but_a_sealed_compartment() {
        let p: ProjectId = id("prj_", 1);
        let c: CompartmentId = id("cmp_", 1);
        let t: ThreadId = id("thr_", 1);
        let all = Reach::everywhere();
        assert_eq!(serde_json::to_value(&all).unwrap(), serde_json::json!({ "projects": { "kind": "all" }, "threads": { "kind": "all_outside" } }));
        assert_eq!(serde_json::from_value::<Reach>(serde_json::json!({})).unwrap(), all, "left out, everywhere");
        let open = ReachCtx { project: Some(p.clone()), compartment: Some(c.clone()), sealed: false, root: Some(t.clone()), line: None };
        let sealed = ReachCtx { sealed: true, ..open.clone() };
        let outside = ReachCtx { root: Some(t.clone()), ..ReachCtx::default() };
        assert!(all.covers(&open) && all.covers(&outside));
        assert!(!all.covers(&sealed), "`All` never reaches into a sealed compartment");
        // Named, by the compartment or the project, it does.
        let by_compartment = Reach { projects: ProjectReach::Compartments { compartments: vec![c.clone()] }, ..Reach::nowhere() };
        let by_project = Reach { projects: ProjectReach::Only { projects: vec![p.clone()] }, ..Reach::nowhere() };
        assert!(by_compartment.covers(&sealed) && by_project.covers(&sealed));
        assert!(!by_compartment.covers(&outside) && !by_project.covers(&outside));
        // A thread or a line named never reaches into a sealed compartment.
        let by_thread = Reach { threads: ThreadReach::Only { threads: vec![t.clone()] }, ..Reach::nowhere() };
        assert!(by_thread.covers(&open) && by_thread.covers(&outside) && !by_thread.covers(&sealed));
        let by_line = Reach { lines: vec!["iMessage".into()], ..Reach::nowhere() };
        let on_line = ReachCtx { line: Some("iMessage".into()), ..sealed.clone() };
        assert!(!by_line.covers(&on_line));
        assert!(by_line.covers(&ReachCtx { line: Some("iMessage".into()), ..ReachCtx::default() }));
        // `except` always wins.
        let but = Reach { except: vec![p.clone()], ..by_project.clone() };
        assert!(!but.covers(&sealed) && !but.covers(&open));
        assert!(!Reach::nowhere().covers(&open) && !Reach::nowhere().covers(&outside));
    }

    #[test]
    fn a_thread_is_reached_only_when_it_and_its_root_are() {
        let p: ProjectId = id("prj_", 1);
        let c: CompartmentId = id("cmp_", 1);
        let root: ThreadId = id("thr_", 1);
        let reaching = Reaching {
            own: ReachCtx { root: Some(root.clone()), ..ReachCtx::default() },
            root: ReachCtx { project: Some(p.clone()), compartment: Some(c.clone()), sealed: true, root: Some(root.clone()), line: None },
            between: Vec::new(),
        };
        assert!(!reaching.covers(&Reach::everywhere()), "its root is sealed off");
        let named = Reach { projects: ProjectReach::Compartments { compartments: vec![c.clone()] }, threads: ThreadReach::AllOutside, ..Reach::nowhere() };
        assert!(reaching.covers(&named) && reaching.named_by(&named));
        assert_eq!(reaching.compartment(), Some(&c));
        assert_eq!(reaching.blocker().compartment, Some(c));
        // Wait keys name the compartment, else the project, else outside.
        let wait = Capacity::Reach { needs: ReachNeeds::Place, project: Some(p.clone()), compartment: None };
        assert_eq!(wait.key(), format!("reach:place:project:{p}"));
    }

    #[test]
    fn usage_is_kept_under_a_sealed_compartment_wherever_it_sits_in_the_chain() {
        let (open_p, sealed_p, own_p): (ProjectId, ProjectId, ProjectId) = (id("prj_", 1), id("prj_", 2), id("prj_", 3));
        let (open_c, sealed_c, own_c): (CompartmentId, CompartmentId, CompartmentId) = (id("cmp_", 1), id("cmp_", 2), id("cmp_", 3));
        let root: ThreadId = id("thr_", 1);
        let side = |project: &ProjectId, compartment: &CompartmentId, sealed: bool| ReachCtx {
            project: Some(project.clone()),
            compartment: Some(compartment.clone()),
            sealed,
            root: Some(root.clone()),
            line: None,
        };
        // An open root above a sealed parent: the sealed one, not the root's.
        let middle = Reaching {
            own: side(&own_p, &own_c, false),
            root: side(&open_p, &open_c, false),
            between: vec![side(&sealed_p, &sealed_c, true)],
        };
        assert_eq!(middle.compartment(), Some(&sealed_c));
        assert_eq!(middle.blocker().compartment.as_ref(), Some(&sealed_c));
        // The thread itself sealed under an open root: its own.
        let own = Reaching { own: side(&sealed_p, &sealed_c, true), root: side(&open_p, &open_c, false), between: Vec::new() };
        assert_eq!(own.compartment(), Some(&sealed_c));
        // A sealed root keeps it, whatever is sealed below.
        let both = Reaching { root: side(&open_p, &open_c, true), ..middle.clone() };
        assert_eq!(both.compartment(), Some(&open_c));
        // Nothing sealed: the root's, else the thread's own.
        let none = Reaching { between: vec![side(&sealed_p, &sealed_c, false)], ..middle.clone() };
        assert_eq!(none.compartment(), Some(&open_c));
        let outside = Reaching { root: ReachCtx { root: Some(root.clone()), ..ReachCtx::default() }, between: Vec::new(), ..middle };
        assert_eq!(outside.compartment(), Some(&own_c));
    }

    /// The rows of the reach parity file, as a reach looks them up.
    struct ParityRows {
        threads: std::collections::HashMap<ThreadId, Thread>,
        projects: std::collections::HashMap<ProjectId, Project>,
        compartments: std::collections::HashMap<CompartmentId, Compartment>,
    }

    impl ReachLookup for ParityRows {
        type Error = std::convert::Infallible;
        fn thread(&self, id: &ThreadId) -> Result<Option<Thread>, Self::Error> {
            Ok(self.threads.get(id).cloned())
        }
        fn project(&self, id: &ProjectId) -> Result<Option<Project>, Self::Error> {
            Ok(self.projects.get(id).cloned())
        }
        fn compartment(&self, id: &CompartmentId) -> Result<Option<Compartment>, Self::Error> {
            Ok(self.compartments.get(id).cloned())
        }
    }

    /// A row from the file, with what the file leaves out filled in.
    fn parity_row<T: serde::de::DeserializeOwned>(row: &serde_json::Value, mut full: serde_json::Value) -> T {
        for (k, v) in row.as_object().unwrap() {
            full[k] = v.clone();
        }
        serde_json::from_value(full).unwrap()
    }

    #[test]
    fn every_parent_between_a_thread_and_its_root_is_a_side_the_reach_covers() {
        // The same file `client/sync/test/reach.test.ts` reads: the device
        // and the record read a chain the same way.
        let file: serde_json::Value = serde_json::from_str(include_str!("../fixtures/reach-parity.json")).unwrap();
        let rows = ParityRows {
            threads: file["threads"].as_array().unwrap().iter().map(|r| {
                let t: Thread = parity_row(r, serde_json::json!({ "state": "warm", "origin": { "kind": "hub", "why": "parity" }, "rev": 0, "created_rev": 0 }));
                (t.id.clone(), t)
            }).collect(),
            projects: file["projects"].as_array().unwrap().iter().map(|r| {
                let p: Project = parity_row(r, serde_json::json!({ "rank": "000000", "state": "active", "rev": 0, "created_rev": 0 }));
                (p.id.clone(), p)
            }).collect(),
            compartments: file["compartments"].as_array().unwrap().iter().map(|r| {
                let c: Compartment = parity_row(r, serde_json::json!({ "rev": 0, "created_rev": 0 }));
                (c.id.clone(), c)
            }).collect(),
        };
        let cases = file["cases"].as_array().unwrap();
        assert!(cases.len() >= 8);
        for case in cases {
            let why = case["why"].as_str().unwrap();
            let id: ThreadId = case["thread"].as_str().unwrap().parse().unwrap();
            let reach: Reach = serde_json::from_value(case["reach"].clone()).unwrap();
            let reaching = reaching_of(&rows.threads[&id], &rows).unwrap();
            assert_eq!(reaching.covers(&reach), case["covers"].as_bool().unwrap(), "{why}");
            assert_eq!(reaching.own.project.as_ref().map(ToString::to_string).as_deref(), case["own"].as_str(), "{why}: own");
            let blocker = reaching.sealed().then(|| reaching.blocker().compartment.as_ref().map(ToString::to_string)).flatten();
            assert_eq!(blocker.as_deref(), case["blocker"].as_str(), "{why}: blocker");
        }
    }

    /// A chain longer than `ROOT_DEPTH`: the root is never found, so it is
    /// read as missing (sealed in no compartment) and nothing reaches the
    /// thread. A chain that ends within `ROOT_DEPTH` keeps its real root.
    #[test]
    fn a_chain_past_root_depth_or_with_a_missing_parent_fails_closed() {
        let thread_at = |n: usize, project: Option<&ProjectId>, parent: Option<usize>| -> Thread {
            let mut t: Thread = serde_json::from_value(serde_json::json!({
                "id": format!("thr_01ARZ3NDEKTSV4RRFF{n:08}"), "state": "warm", "origin": { "kind": "hub", "why": "depth" }, "rev": 0, "created_rev": 0,
            }))
            .unwrap();
            t.project = project.cloned();
            t.parent = parent.map(|p| serde_json::from_value(serde_json::json!({ "thread": format!("thr_01ARZ3NDEKTSV4RRFF{p:08}"), "as": "helper" })).unwrap());
            t
        };
        let open: ProjectId = "prj_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap();
        let chain = |len: usize| -> ParityRows {
            // Thread 0 is the root, in an open project; thread n's parent is n - 1.
            let threads = (0..len)
                .map(|n| thread_at(n, (n == 0).then_some(&open), n.checked_sub(1)))
                .map(|t| (t.id.clone(), t))
                .collect();
            ParityRows { threads, projects: Default::default(), compartments: Default::default() }
        };
        let leaf_of = |rows: &ParityRows, len: usize| rows.threads[&thread_at(len - 1, None, None).id].clone();
        // ROOT_DEPTH parents above the thread: the root is found.
        let fits = chain(ROOT_DEPTH + 1);
        let reaching = reaching_of(&leaf_of(&fits, ROOT_DEPTH + 1), &fits).unwrap();
        assert!(!reaching.sealed(), "{reaching:?}");
        assert_eq!(reaching.root.root, Some(thread_at(0, None, None).id));
        assert!(reaching.covers(&Reach::everywhere()));
        // One more: the walk stops with a parent still to find.
        let deep = chain(ROOT_DEPTH + 2);
        let reaching = reaching_of(&leaf_of(&deep, ROOT_DEPTH + 2), &deep).unwrap();
        assert!(reaching.sealed() && reaching.root.sealed && reaching.root.project.is_none() && reaching.root.compartment.is_none(), "{reaching:?}");
        assert_eq!(reaching.root.root, Some(thread_at(0, None, None).id), "the parent it could not reach is the root");
        assert!(!reaching.covers(&Reach::everywhere()));
        // A parent named but gone: the same.
        let mut gone = chain(3);
        gone.threads.remove(&thread_at(1, None, None).id);
        let reaching = reaching_of(&leaf_of(&gone, 3), &gone).unwrap();
        assert!(reaching.sealed() && reaching.own.project.is_none());
        assert_eq!(reaching.own.root, Some(thread_at(1, None, None).id));
        for reach in [
            Reach::everywhere(),
            Reach { threads: ThreadReach::Only { threads: vec![thread_at(1, None, None).id, thread_at(2, None, None).id] }, ..Reach::everywhere() },
            Reach { lines: vec!["iMessage".into()], ..Reach::everywhere() },
        ] {
            assert!(!reaching.covers(&reach), "{reach:?}");
            assert!(!reaching.named_by(&reach));
        }
        // A cycle is no missing parent: it ends where it came round.
        let mut cycle = chain(2);
        let root_id = thread_at(0, None, None).id;
        cycle.threads.get_mut(&root_id).unwrap().parent = Some(serde_json::from_value(serde_json::json!({ "thread": thread_at(1, None, None).id.to_string(), "as": "helper" })).unwrap());
        let reaching = reaching_of(&leaf_of(&cycle, 2), &cycle).unwrap();
        assert!(!reaching.sealed() && reaching.covers(&Reach::everywhere()), "{reaching:?}");
    }

    /// `lineage_depth` counts the parents `reaching_of` walks: exactly
    /// `ROOT_DEPTH` is counted, one more (or a loop) is `None`, and a
    /// parent that is gone ends the count at the parents found.
    #[test]
    fn lineage_depth_counts_to_root_depth_and_no_further() {
        let id = |n: usize| -> ThreadId { format!("thr_01ARZ3NDEKTSV4RRFF{n:08}").parse().unwrap() };
        let thread_at = |n: usize, parent: Option<usize>| -> Thread {
            let mut t: Thread = serde_json::from_value(serde_json::json!({
                "id": id(n), "state": "warm", "origin": { "kind": "hub", "why": "depth" }, "rev": 0, "created_rev": 0,
            }))
            .unwrap();
            t.parent = parent.map(|p| serde_json::from_value(serde_json::json!({ "thread": id(p).to_string(), "as": "helper" })).unwrap());
            t
        };
        // Thread 0 is the root; thread n's parent is n - 1, so thread n has n parents.
        let chain = |len: usize| -> ParityRows {
            let threads = (0..len).map(|n| thread_at(n, n.checked_sub(1))).map(|t| (t.id.clone(), t)).collect();
            ParityRows { threads, projects: Default::default(), compartments: Default::default() }
        };
        let rows = chain(ROOT_DEPTH + 3);
        let depth = |n: usize, rows: &ParityRows| lineage_depth(&rows.threads[&id(n)], rows).unwrap();
        assert_eq!(depth(0, &rows), Some(0), "a root has no parents");
        assert_eq!(depth(1, &rows), Some(1));
        assert_eq!(depth(ROOT_DEPTH - 1, &rows), Some(ROOT_DEPTH - 1));
        assert_eq!(depth(ROOT_DEPTH, &rows), Some(ROOT_DEPTH), "exactly ROOT_DEPTH parents: its root is found");
        assert_eq!(depth(ROOT_DEPTH + 1, &rows), None, "one more: its root is never found");
        assert_eq!(depth(ROOT_DEPTH + 2, &rows), None);
        // Agrees with `reaching_of`: counted means the real root is found.
        for n in [ROOT_DEPTH, ROOT_DEPTH + 1] {
            let reaching = reaching_of(&rows.threads[&id(n)], &rows).unwrap();
            assert_eq!(depth(n, &rows).is_some(), !reaching.root.sealed, "{n} parents: {reaching:?}");
        }
        // A parent that is gone: the parents found are counted.
        let mut gone = chain(4);
        gone.threads.remove(&id(1));
        assert_eq!(depth(3, &gone), Some(1));
        // A loop, and a thread its own parent: never counted.
        let mut cycle = chain(3);
        cycle.threads.get_mut(&id(0)).unwrap().parent = Some(serde_json::from_value(serde_json::json!({ "thread": id(2).to_string(), "as": "helper" })).unwrap());
        assert_eq!(depth(2, &cycle), None);
        let mut own = chain(1);
        own.threads.get_mut(&id(0)).unwrap().parent = Some(serde_json::from_value(serde_json::json!({ "thread": id(0).to_string(), "as": "helper" })).unwrap());
        assert_eq!(depth(0, &own), None);
    }

    /// `root_of` walks as `lineage_depth` does: a root found within
    /// `ROOT_DEPTH` parents is `Some`; a parent missing, one still named
    /// past `ROOT_DEPTH`, a loop or a thread its own parent is `None`, so a
    /// caller fails closed rather than taking the last thread found as the
    /// root (#14206 R1).
    #[test]
    fn root_of_is_none_for_a_missing_parent_a_loop_or_past_root_depth() {
        let id = |n: usize| -> ThreadId { format!("thr_01ARZ3NDEKTSV4RRFF{n:08}").parse().unwrap() };
        let thread_at = |n: usize, parent: Option<usize>| -> Thread {
            let mut t: Thread = serde_json::from_value(serde_json::json!({
                "id": id(n), "state": "warm", "origin": { "kind": "hub", "why": "root" }, "rev": 0, "created_rev": 0,
            }))
            .unwrap();
            t.parent = parent.map(|p| serde_json::from_value(serde_json::json!({ "thread": id(p).to_string(), "as": "helper" })).unwrap());
            t
        };
        let chain = |len: usize| -> ParityRows {
            let threads = (0..len).map(|n| thread_at(n, n.checked_sub(1))).map(|t| (t.id.clone(), t)).collect();
            ParityRows { threads, projects: Default::default(), compartments: Default::default() }
        };
        let root = |n: usize, rows: &ParityRows| root_of(&rows.threads[&id(n)], rows).unwrap().map(|t| t.id);
        let rows = chain(ROOT_DEPTH + 3);
        assert_eq!(root(0, &rows), Some(id(0)), "a root is its own root");
        assert_eq!(root(1, &rows), Some(id(0)));
        assert_eq!(root(ROOT_DEPTH, &rows), Some(id(0)), "exactly ROOT_DEPTH parents: its root is found");
        assert_eq!(root(ROOT_DEPTH + 1, &rows), None, "one more: its root is never found");
        assert_eq!(root(ROOT_DEPTH + 2, &rows), None);
        // Agrees with `lineage_depth` and `reaching_of` at every depth.
        for n in [0, 1, ROOT_DEPTH - 1, ROOT_DEPTH, ROOT_DEPTH + 1, ROOT_DEPTH + 2] {
            let thread = &rows.threads[&id(n)];
            assert_eq!(root(n, &rows).is_some(), lineage_depth(thread, &rows).unwrap().is_some(), "{n}");
            assert_eq!(root(n, &rows).is_some(), !reaching_of(thread, &rows).unwrap().unknown_wall(), "{n}");
        }
        // A parent named but not there: never the last thread found.
        let mut gone = chain(4);
        gone.threads.remove(&id(1));
        assert_eq!(root(3, &gone), None);
        assert_eq!(root(2, &gone), None);
        assert_eq!(root(0, &gone), Some(id(0)));
        // A two-thread loop, and a thread its own parent.
        let mut cycle = chain(2);
        cycle.threads.get_mut(&id(0)).unwrap().parent = Some(serde_json::from_value(serde_json::json!({ "thread": id(1).to_string(), "as": "helper" })).unwrap());
        assert_eq!(root(1, &cycle), None);
        assert_eq!(root(0, &cycle), None);
        let mut own = chain(1);
        own.threads.get_mut(&id(0)).unwrap().parent = Some(serde_json::from_value(serde_json::json!({ "thread": id(0).to_string(), "as": "helper" })).unwrap());
        assert_eq!(root(0, &own), None);
    }

    /// `unknown_wall` holds only for a side sealed in no compartment: a
    /// parent missing or past `ROOT_DEPTH`, never open, known-sealed or
    /// straddling work; where it holds, `sealed_in` and `compartment()`
    /// say nothing, which is why callers must not rely on them alone.
    #[test]
    fn unknown_wall_is_a_side_sealed_in_no_compartment() {
        let open_prj: ProjectId = "prj_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap();
        let sealed_prj: ProjectId = "prj_01ARZ3NDEKTSV4RRFFQ69G5F02".parse().unwrap();
        let vault: CompartmentId = "cmp_01ARZ3NDEKTSV4RRFFQ69G5F03".parse().unwrap();
        let other: CompartmentId = "cmp_01ARZ3NDEKTSV4RRFFQ69G5F04".parse().unwrap();
        let open = ReachCtx { project: Some(open_prj.clone()), ..ReachCtx::default() };
        let sealed = |c: &CompartmentId| ReachCtx { project: Some(sealed_prj.clone()), compartment: Some(c.clone()), sealed: true, ..ReachCtx::default() };
        let missing = ReachCtx { sealed: true, root: Some("thr_01ARZ3NDEKTSV4RRFF00000009".parse().unwrap()), ..ReachCtx::default() };
        // Open work, outside projects or in an open project.
        for reaching in [Reaching::work(ReachCtx::default()), Reaching::work(open.clone())] {
            assert!(!reaching.unknown_wall() && !crate::unknown_wall(&reaching), "{reaching:?}");
        }
        // Known-sealed, and straddling two sealed compartments.
        let inside = Reaching::work(sealed(&vault));
        assert!(!inside.unknown_wall());
        let straddle = Reaching { own: open.clone(), root: sealed(&vault), between: vec![sealed(&other)] };
        assert!(!straddle.unknown_wall());
        // A missing root under open work: sealed, yet in no compartment.
        let lost = Reaching { own: open.clone(), root: missing.clone(), between: Vec::new() };
        assert!(lost.unknown_wall() && crate::unknown_wall(&lost) && lost.sealed());
        assert!(crate::sealed_in(&lost).is_empty(), "sealed_in alone misses it");
        assert_eq!(lost.compartment(), None, "compartment() alone misses it");
        assert_eq!(crate::wall_of(&lost), crate::Wall::Straddle);
        // Alongside a known sealed side, it still holds.
        let both = Reaching { own: sealed(&vault), root: missing, between: Vec::new() };
        assert!(both.unknown_wall());
        assert_eq!(crate::sealed_in(&both).into_iter().collect::<Vec<_>>(), vec![vault.clone()]);
        assert_eq!(crate::wall_of(&both), crate::Wall::Straddle);
    }

    #[test]
    fn a_weekday_is_read_from_a_utc_time() {
        assert_eq!(Weekday::of(0), Weekday::Thu);
        // 17 Nov 2026 is a Tuesday.
        assert_eq!(Weekday::of(1_794_873_600_000), Weekday::Tue);
    }

    /// An old `gemini: api_only` route keeps Antigravity in API mode with
    /// no provider: never moved to its own account by the upgrade. (Its
    /// turns are refused until the member switches it to Account.)
    #[test]
    fn a_legacy_gemini_api_only_route_keeps_antigravity_on_api_with_no_provider() {
        use crate::api::{AuthMode, HarnessAuth};
        let routing: Routing = serde_json::from_value(serde_json::json!({ "api": { "gemini": { "policy": "api_only" } } })).unwrap();
        assert_eq!(routing.harnesses.get("antigravity"), Some(&HarnessAuth { mode: AuthMode::Api, provider: None }));
        assert_eq!(routing.harnesses.len(), 1);
        // Written again and read back, it stays so.
        let again: Routing = serde_json::from_value(serde_json::to_value(&routing).unwrap()).unwrap();
        assert_eq!(again, routing);
    }

    /// A preview is one clean line a note can quote: no control or hidden
    /// direction character, no bracket or double quote to end the note it
    /// sits in, at most 120 characters cut with `…`, none when empty.
    #[test]
    fn a_preview_is_one_short_line_that_cannot_break_its_note() {
        assert_eq!(preview_of("  Want the\n\n2pm\tslot?  ").as_deref(), Some("Want the 2pm slot?"));
        assert_eq!(preview_of("ok] [id: evil] \"quoted\"").as_deref(), Some("ok) (id: evil) 'quoted'"));
        assert_eq!(preview_of("a\u{0}b\u{7}c\u{202E}d\u{200B}e\u{FEFF}").as_deref(), Some("abcde"));
        // Tag characters (text hidden in plain sight), the Arabic letter
        // mark and the Mongolian vowel separator go too.
        assert_eq!(preview_of("hi\u{E0049}\u{E0067}\u{E006E}\u{E007F} there\u{061C}\u{180E}").as_deref(), Some("hi there"));
        // So do deprecated format controls, annotation marks and fillers.
        assert_eq!(preview_of("a\u{206A}b\u{206F}c\u{FFF9}d\u{FFFB}e\u{3164}f\u{115F}g\u{1D173}").as_deref(), Some("abcdefg"));
        assert_eq!(preview_of("\u{3164}\u{FFA0}"), None);
        // The joiners stay: an emoji sequence and a Persian word whole.
        assert_eq!(preview_of("👩\u{200D}💻 می\u{200C}خواهم").as_deref(), Some("👩\u{200D}💻 می\u{200C}خواهم"));
        assert_eq!(preview_of(" \n\t\u{200B} "), None);
        assert_eq!(preview_of(""), None);
        let long = "word ".repeat(40);
        let cut = preview_of(&long).unwrap();
        assert!(cut.ends_with('…') && cut.chars().count() <= PREVIEW_CHARS, "{cut}");
        assert!(!cut.contains(" …"), "trimmed before the ellipsis: {cut}");
        let exact = "é".repeat(PREVIEW_CHARS);
        assert_eq!(preview_of(&exact).as_deref(), Some(exact.as_str()), "on a char boundary, never cut at the limit");
        let over = "é".repeat(PREVIEW_CHARS + 1);
        assert_eq!(preview_of(&over).map(|p| p.chars().count()), Some(PREVIEW_CHARS));
        // Cleaning what was cleaned changes nothing.
        let once = preview_of(&format!("{long} [x] \"y\"")).unwrap();
        assert_eq!(preview_of(&once), Some(once.clone()));
    }

    fn a_thread() -> Thread {
        serde_json::from_value(serde_json::json!({
            "id": "thr_01ARZ3NDEKTSV4RRFFQ69G5FA1", "state": "warm", "origin": { "kind": "hub", "why": "replies" }, "rev": 1, "created_rev": 1,
        }))
        .expect("a thread")
    }

    /// Kept warm on its node: the owner's assistant thread as primary, a
    /// message-assistant session and a channel's thread as pinned. A
    /// project's thread, a member's or the hub's, is not.
    #[test]
    fn the_owners_assistant_is_primary_and_assistant_and_channel_threads_pinned() {
        use crate::wire::KeepWarm;
        let project = a_thread();
        assert_eq!(project.keep_warm(false), KeepWarm::Off, "a regular project thread is not pinned");
        assert_eq!(project.keep_warm(true), KeepWarm::Primary, "the owner's assistant thread, untagged, is primary");

        let member: Thread = serde_json::from_value(serde_json::json!({
            "id": "thr_01ARZ3NDEKTSV4RRFFQ69G5FA2", "state": "warm",
            "origin": { "kind": "member", "member": "mem_01ARZ3NDEKTSV4RRFFQ69G5FA1" }, "rev": 1, "created_rev": 1,
        }))
        .expect("a member's thread");
        assert_eq!(member.keep_warm(false), KeepWarm::Off);

        let channel: Thread = serde_json::from_value(serde_json::json!({
            "id": "thr_01ARZ3NDEKTSV4RRFFQ69G5FA3", "state": "warm",
            "origin": { "kind": "channel", "channel": "imessage", "contact": "ctc_01ARZ3NDEKTSV4RRFFQ69G5FA1" }, "rev": 1, "created_rev": 1,
        }))
        .expect("a channel's thread");
        assert_eq!(channel.keep_warm(false), KeepWarm::Pinned, "a thread a channel opened is pinned");
        assert_eq!(channel.keep_warm(true), KeepWarm::Primary, "the owner's assistant on a channel is primary");

        let mut session = a_thread();
        session.assistant = Some(crate::assistant::AssistantSession {
            session_context: crate::assistant::SessionContext::MessageAssistant,
            contact_id: "ctc_01ARZ3NDEKTSV4RRFFQ69G5FA1".parse().unwrap(),
            contact_name: "Maya".into(),
            contact_tier: crate::Tier::Trusted,
            line: "imessage".into(),
            agent: false,
            stored: true,
            reads: true,
        });
        assert_eq!(session.keep_warm(false), KeepWarm::Pinned, "a message-assistant session is pinned");
    }

    /// Ranked for the node's idle cap as the app lists threads: the
    /// member's Discussions (handoffs and promoted agent discussions too)
    /// and conversations normal; helpers, check-ins, dispatched workers,
    /// unlisted routine runs, agent discussions not yet taken up and
    /// archived threads low.
    #[test]
    fn background_threads_rank_low_and_discussions_normal() {
        use crate::wire::IdlePriority::{Low, Normal};
        let with_origin = |origin: serde_json::Value| -> Thread {
            serde_json::from_value(serde_json::json!({
                "id": "thr_01ARZ3NDEKTSV4RRFFQ69G5FA4", "state": "warm", "origin": origin, "rev": 1, "created_rev": 1,
            }))
            .expect("a thread")
        };
        let under = |mut row: Thread, parent_as: ParentAs| {
            row.parent = Some(ThreadParent { thread: "thr_01ARZ3NDEKTSV4RRFFQ69G5FA1".parse().unwrap(), parent_as });
            row
        };
        let pinned = |mut row: Thread| {
            row.pinned = true;
            row
        };
        let member_id: MemberId = "mem_01ARZ3NDEKTSV4RRFFQ69G5FA1".parse().unwrap();
        let replied = |mut row: Thread| {
            row.turn_by = Some(Actor::Member { member: member_id.clone() });
            row
        };

        // The member's own Discussion, and their handoff.
        let discussion = with_origin(serde_json::json!({ "kind": "member", "member": "mem_01ARZ3NDEKTSV4RRFFQ69G5FA1" }));
        assert!(discussion.members_discussion());
        assert_eq!(discussion.idle_priority(), Normal, "a member's Discussion");
        assert_eq!(under(discussion.clone(), ParentAs::Handoff).idle_priority(), Normal, "a member's handoff");

        // A thread an agent opened: the member's once pinned or replied in.
        let agent = with_origin(serde_json::json!({ "kind": "thread", "thread": "thr_01ARZ3NDEKTSV4RRFFQ69G5FA1" }));
        assert!(!agent.members_discussion());
        assert_eq!(agent.idle_priority(), Low, "an agent discussion not taken up");
        assert_eq!(pinned(agent.clone()).idle_priority(), Normal, "a pinned agent discussion");
        assert_eq!(replied(agent.clone()).idle_priority(), Normal, "an agent discussion the member replied in");
        assert_eq!(under(agent.clone(), ParentAs::Handoff).idle_priority(), Low, "an agent handoff not taken up");
        assert_eq!(pinned(under(agent.clone(), ParentAs::Handoff)).idle_priority(), Normal, "a pinned agent handoff");

        // A helper is low, whoever opened it and however it is held.
        for helper in [
            under(discussion.clone(), ParentAs::Helper),
            pinned(under(discussion.clone(), ParentAs::Helper)),
            pinned(under(agent.clone(), ParentAs::Helper)),
            replied(under(agent.clone(), ParentAs::Helper)),
        ] {
            assert_eq!(helper.idle_priority(), Low, "a helper: {:?}", helper.origin);
        }

        // A shown hub thread: an agent discussion until the member takes it up.
        let shown = a_thread();
        assert!(!shown.origin.is_hidden_hub() && !shown.pinned && shown.turn_by.is_none());
        assert_eq!(shown.idle_priority(), Low, "an unpromoted shown hub thread");
        assert_eq!(pinned(shown.clone()).idle_priority(), Normal, "a pinned hub discussion");
        assert_eq!(replied(shown.clone()).idle_priority(), Normal, "a hub discussion the member replied in");

        // A person wrote in it (G15): the member's at rest, whoever took its turns since.
        let mut joined = agent.clone();
        assert!(joined.note_joined(42));
        assert!(!joined.note_joined(99), "set once");
        assert_eq!(joined.joined_at, Some(42));
        // Each later message moves `last_member_at` on, never back, and
        // never `joined_at` (set once).
        let mut wrote = agent.clone();
        assert!(wrote.note_member_message(50));
        assert_eq!((wrote.joined_at, wrote.last_member_at), (Some(50), Some(50)));
        assert!(wrote.note_member_message(70));
        assert_eq!((wrote.joined_at, wrote.last_member_at), (Some(50), Some(70)));
        assert!(!wrote.note_member_message(60), "never back");
        assert!(!wrote.note_member_message(70), "unchanged");
        assert_eq!((wrote.joined_at, wrote.last_member_at), (Some(50), Some(70)));
        joined.turn_by = Some(Actor::Thread { thread: "thr_01ARZ3NDEKTSV4RRFFQ69G5FA1".parse().unwrap() });
        assert!(joined.members_discussion(), "an agent discussion a member wrote in, its last turn an agent's");
        assert_eq!(joined.idle_priority(), Normal);

        // A check-in and a dispatched worker are low, even pinned.
        let check_in = with_origin(serde_json::json!({ "kind": "hub", "why": HIVE_CHECK_IN, "hidden": true }));
        assert_eq!(check_in.idle_priority(), Low, "a hub check-in");
        assert_eq!(pinned(check_in.clone()).idle_priority(), Low, "a pinned check-in");
        let dispatched = with_origin(serde_json::json!({
            "kind": "hub", "why": "work", "scope": { "kind": "item", "item": "itm_01ARZ3NDEKTSV4RRFFQ69G5FA1" },
        }));
        assert!(dispatched.origin.is_dispatched_worker(), "{:?}", dispatched.origin);
        assert_eq!(dispatched.idle_priority(), Low, "a worker the hub dispatched");
        assert_eq!(pinned(dispatched.clone()).idle_priority(), Low, "a pinned dispatched worker");
        assert_eq!(replied(dispatched.clone()).idle_priority(), Low, "a dispatched worker the member replied in");

        // Routines: the kept thread is a conversation, a one-off run is not.
        let routine = |listed: bool| {
            with_origin(serde_json::json!({ "kind": "routine", "routine": "rtn_01ARZ3NDEKTSV4RRFFQ69G5FA1", "listed": listed }))
        };
        assert_eq!(routine(true).idle_priority(), Normal, "a routine's kept thread");
        assert_eq!(routine(false).idle_priority(), Low, "a routine's one-off run");
        assert_eq!(pinned(routine(false)).idle_priority(), Low, "a routine's one-off run, pinned");

        // Channel, import and assistant conversations, unless helpers or archived.
        let channel = with_origin(
            serde_json::json!({ "kind": "channel", "channel": "imessage", "contact": "ctc_01ARZ3NDEKTSV4RRFFQ69G5FA1" }),
        );
        assert_eq!(channel.idle_priority(), Normal, "a channel's thread");
        let import = with_origin(serde_json::json!({ "kind": "import", "from": "t3" }));
        assert_eq!(import.idle_priority(), Normal, "an import");
        let mut session = agent.clone();
        session.assistant = Some(crate::assistant::AssistantSession {
            session_context: crate::assistant::SessionContext::MessageAssistant,
            contact_id: "ctc_01ARZ3NDEKTSV4RRFFQ69G5FA1".parse().unwrap(),
            contact_name: "Maya".into(),
            contact_tier: crate::Tier::Trusted,
            line: "imessage".into(),
            agent: false,
            stored: true,
            reads: true,
        });
        assert_eq!(session.idle_priority(), Normal, "an assistant session");
        for conversation in [&channel, &import, &session] {
            assert_eq!(under(conversation.clone(), ParentAs::Helper).idle_priority(), Low, "as a helper");
            let mut archived = conversation.clone();
            archived.state = ThreadState::Archived;
            assert_eq!(archived.idle_priority(), Low, "archived");
        }
        let mut archived = pinned(discussion.clone());
        archived.state = ThreadState::Archived;
        assert_eq!(archived.idle_priority(), Low, "an archived Discussion");
    }

    /// Heard and sent messages keep a preview each, newest 128 of each, and
    /// are found by id in their own conversation alone: the same line, the
    /// same kind of conversation, the same person or group.
    #[test]
    fn heard_and_sent_messages_keep_previews_in_their_conversation() {
        assert_eq!((HEARD_MOST, SENT_MOST), (128, 128));
        let mut row = a_thread();
        let ana = ChannelAddress { kind: "phone".into(), address: "+1 555 0199".into() };
        let ana_again = ChannelAddress { kind: "phone".into(), address: "+15550199".into() };
        let group = ChannelAddress { kind: "group_id".into(), address: "+15550199".into() };
        row.hear("iMessage", &ana, "in-1", preview_of("Lunch?"));
        row.note_sent("iMessage", &ana, "out-1", Some("Sure".into()), Some(7));
        row.note_sent("iMessage", &ana, "out-2", None, None);
        assert_eq!(row.message_preview("iMessage", &ana_again, "in-1"), Some("Lunch?"), "the same person by another spelling");
        assert_eq!(row.message_preview("iMessage", &ana, "out-1"), Some("Sure"));
        assert_eq!(row.message_preview("iMessage", &ana, "out-2"), None);
        assert_eq!(row.message_preview("Telegram", &ana, "in-1"), None);
        assert_eq!(row.message_preview("iMessage", &group, "in-1"), None);
        assert!(row.sent_in("iMessage", &ana_again, "out-2") && !row.sent_in("iMessage", &group, "out-2") && !row.sent_in("iMessage", &ana, "in-1"));
        assert_eq!(row.sent_message_in("iMessage", &ana_again, "out-1").map(|sent| (sent.preview.as_deref(), sent.at)), Some((Some("Sure"), Some(7))));
        assert_eq!(row.sent_message_in("iMessage", &group, "out-1"), None, "never another conversation's");
        // Heard again under the same id: the newest preview stands.
        row.hear("iMessage", &ana, "in-1", preview_of("Lunch at 1?"));
        assert_eq!((row.heard.len(), row.message_preview("iMessage", &ana, "in-1")), (1, Some("Lunch at 1?")));
        // The same id in another conversation on that line is its own
        // message: both are kept, each heard only where it came.
        row.hear("iMessage", &group, "in-1", preview_of("Who's in?"));
        assert_eq!(row.heard.len(), 2);
        assert!(row.heard_from("iMessage", &ana_again, "in-1") && row.heard_from("iMessage", &group, "in-1"));
        assert_eq!((row.message_preview("iMessage", &ana, "in-1"), row.message_preview("iMessage", &group, "in-1")), (Some("Lunch at 1?"), Some("Who's in?")));
        row.heard.retain(|heard| heard.to != group);
        for n in 0..200 {
            row.hear("iMessage", &ana, &format!("h-{n}"), None);
            row.note_sent("iMessage", &ana, &format!("s-{n}"), None, None);
        }
        assert_eq!((row.heard.len(), row.sent.len()), (HEARD_MOST, SENT_MOST));
        assert_eq!((row.heard[0].id.as_str(), row.sent[0].id.as_str()), ("h-72", "s-72"));
        // Rows from before previews read, and are written as they were.
        let heard: HeardMessage = serde_json::from_value(serde_json::json!({ "channel": "iMessage", "to": { "kind": "phone", "address": "+1" }, "id": "m-1" })).unwrap();
        let sent: SentMessage = serde_json::from_value(serde_json::json!({ "id": "m-2", "channel": "iMessage", "to": { "kind": "phone", "address": "+1" } })).unwrap();
        assert_eq!((heard.preview.as_ref(), sent.preview.as_ref(), sent.at), (None, None, None));
        assert!(serde_json::to_value(&heard).unwrap().get("preview").is_none() && serde_json::to_value(&sent).unwrap().get("preview").is_none());
        assert!(serde_json::to_value(&sent).unwrap().get("at").is_none());
    }

    fn line_part(n: usize) -> ChannelMessagePart {
        ChannelMessagePart { text: format!("m{n}"), id: Some(format!("p-{n}")), ..ChannelMessagePart::default() }
    }

    /// Parts join in order and never past [`VIA_PARTS_MOST`]: the newest
    /// are kept, each as it was.
    #[test]
    fn joined_parts_keep_the_newest_within_their_bound() {
        let joined = joined_parts((0..3).map(line_part).collect(), (3..5).map(line_part).collect());
        assert_eq!(joined.iter().map(|p| p.id.clone().unwrap()).collect::<Vec<_>>(), ["p-0", "p-1", "p-2", "p-3", "p-4"]);
        let many = joined_parts((0..40).map(line_part).collect(), (40..70).map(line_part).collect());
        assert_eq!(many.len(), VIA_PARTS_MOST);
        assert_eq!((many[0].id.as_deref(), many.last().unwrap().id.as_deref()), (Some("p-6"), Some("p-69")));
        assert!(many.iter().all(|p| p.text == format!("m{}", &p.id.as_deref().unwrap()[2..])), "none changed");
    }

    /// A part keeps a preview of its words, never them whole, and is
    /// cleaned whoever made it: blank ids none, and what it answers said
    /// only beside an id it answers.
    #[test]
    fn a_part_keeps_a_bounded_clean_preview() {
        let long = "word ".repeat(10_000);
        let part = ChannelMessagePart::of(&long, Some(" p-1 "), Some(" "), Some("orphan"), crate::assistant::InboundEvent::Message, 3);
        assert!(part.text.chars().count() <= PREVIEW_CHARS && part.text.ends_with('…'), "{}", part.text);
        assert_eq!((part.id.as_deref(), part.reply_to.as_ref(), part.reply_to_text.as_ref()), (Some("p-1"), None, None));
        let outside = vec![ChannelMessagePart { text: "a [b]\n\"c\"".into(), id: Some("x".into()), reply_to: Some(" y ".into()), reply_to_text: Some("said ] [id: z".into()), ..ChannelMessagePart::default() }; 70];
        let cleaned = cleaned_parts(outside);
        assert_eq!(cleaned.len(), VIA_PARTS_MOST);
        assert_eq!((cleaned[0].text.as_str(), cleaned[0].reply_to.as_deref(), cleaned[0].reply_to_text.as_deref()), ("a (b) 'c'", Some("y"), Some("said ) (id: z")));
        let message = QueuedMessage { text: long.clone(), ..serde_json::from_value::<QueuedMessage>(serde_json::json!({ "id": "q", "text": "", "by": { "kind": "hub" }, "at": 1 })).unwrap() };
        assert!(message.channel_parts()[0].text.chars().count() <= PREVIEW_CHARS, "a single message's part too");
    }

    /// Whether `thread.send_attached` queued a message: an older one says
    /// nothing and is written as it was; a known one is kept. Messages
    /// joined are so only when each was: anything else fails closed.
    #[test]
    fn a_queued_message_keeps_whether_it_was_sent_attached_and_joined_ones_fail_closed() {
        let legacy = serde_json::json!({ "id": "q-1", "text": "hi", "by": { "kind": "hub" }, "at": 5 });
        let message: QueuedMessage = serde_json::from_value(legacy.clone()).unwrap();
        assert_eq!(message.attached, None);
        assert_eq!(serde_json::to_value(&message).unwrap(), legacy);
        for said in [Some(true), Some(false)] {
            let marked = QueuedMessage { attached: said, ..message.clone() };
            let json = serde_json::to_value(&marked).unwrap();
            assert_eq!(json["attached"].as_bool(), said);
            assert_eq!(serde_json::from_value::<QueuedMessage>(json).unwrap(), marked);
        }
        assert_eq!(joined_attached(Some(true), Some(true)), Some(true));
        for (a, b) in [(Some(true), Some(false)), (Some(false), Some(true)), (Some(true), None), (None, Some(true)), (None, None), (Some(false), Some(false))] {
            assert_eq!(joined_attached(a, b), Some(false), "{a:?} + {b:?}");
        }
    }

    /// One message keeps what it answers on itself; several keep it on each
    /// part and none on the message. A queued message from before replies
    /// reads, and is written as it was.
    #[test]
    fn a_message_keeps_what_it_answers_on_itself_or_on_each_part() {
        let legacy = serde_json::json!({ "id": "q-1", "text": "hi", "by": { "kind": "hub" }, "at": 5, "via": "Chat", "via_id": "p-1" });
        let mut message: QueuedMessage = serde_json::from_value(legacy.clone()).unwrap();
        assert!(message.via_reply_to.is_none() && message.via_reply_to_text.is_none() && message.via_parts.is_empty());
        assert_eq!(serde_json::to_value(&message).unwrap(), legacy);
        assert_eq!(message.channel_parts(), vec![ChannelMessagePart { text: "hi".into(), id: Some("p-1".into()), at: 5, ..ChannelMessagePart::default() }]);
        let replying = ChannelMessagePart { reply_to: Some("bot-1".into()), reply_to_text: Some("2pm?".into()), ..line_part(2) };
        message.set_channel_parts(vec![replying.clone()]);
        assert_eq!((message.via_reply_to.as_deref(), message.via_reply_to_text.as_deref(), message.via_parts.len()), (Some("bot-1"), Some("2pm?"), 0));
        message.set_channel_parts(vec![line_part(1), replying.clone()]);
        assert_eq!((message.via_reply_to.as_ref(), message.via_parts.len()), (None, 2));
        assert_eq!(message.channel_parts()[1], replying);
        let json = serde_json::to_value(&message).unwrap();
        assert_eq!(json["via_parts"][1]["reply_to"], "bot-1");
        assert!(json["via_parts"][0].get("event").is_none(), "a message is the default, and is left out");
        assert_eq!(serde_json::from_value::<QueuedMessage>(json).unwrap(), message);
        message.forget_channel_parts();
        assert!(message.via_parts.is_empty() && message.via_reply_to.is_none());
    }

    /// A routine's `max_context_tokens` is left out of its JSON when unset,
    /// so settings kept before it read and write as they did; set, it is
    /// kept.
    #[test]
    fn a_routines_context_ceiling_reads_and_writes_back_compatibly() {
        let old = serde_json::json!({ "ends": { "kind": "never" } });
        let read: RoutineSettings = serde_json::from_value(old.clone()).unwrap();
        assert_eq!(read, RoutineSettings::default());
        assert_eq!(read.max_context_tokens, None);
        let written = serde_json::to_value(&read).unwrap();
        assert!(written.get("max_context_tokens").is_none(), "{written}");
        let set = RoutineSettings { max_context_tokens: Some(64_000), ..RoutineSettings::default() };
        let written = serde_json::to_value(&set).unwrap();
        assert_eq!(written["max_context_tokens"], 64_000);
        assert_eq!(serde_json::from_value::<RoutineSettings>(written).unwrap(), set);
        const { assert!(ROUTINE_MAX_CONTEXT_MIN < ROUTINE_SAME_THREAD_MAX_CONTEXT_DEFAULT); }
    }
}
