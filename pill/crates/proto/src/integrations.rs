//! Integrations' record model (`architecture/integrations` §3–§4, Wave A2):
//! a connection per integration, its named profiles (each with its own
//! machine where the tool is a machine's own, Open Point 8), who may use
//! them (per place: named profiles, or the whole integration), the
//! "Allow once" grants a single thread holds (Open Point 1), and the access
//! a thread asks for.
//!
//! The record never holds a credential here: a profile names the account it
//! signs in as and the machine that keeps its sign-in. What a place may use
//! is answered by [`resolve_integration_access`], a pure function over the
//! rows, so the hub, the record and a client read the same answer.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::command::null_as_default;
use crate::{
    sees_thread, EffectiveRuntime, Forge, GitAccountId, GitSignIn, IntegrationConnectionId, IntegrationGrantId, IntegrationProfileId,
    IntegrationRequestId, MemberId, Millis, NodeId, ProjectId, Reach, ReachCtx, Reaching, Revision, RuntimeScope, Thread, ThreadId, ThreadState,
};

/// The longest an integration's catalog id may be.
pub const INTEGRATION_ID_MOST: usize = 64;
/// The longest a profile's name may be.
pub const PROFILE_NAME_MOST: usize = 80;
/// The longest a profile's slug may be.
pub const PROFILE_SLUG_MOST: usize = 64;
/// The most profiles one integration keeps.
pub const PROFILES_PER_INTEGRATION_MOST: usize = 64;
/// The most non-secret values one profile keeps.
pub const PROFILE_FIELDS_MOST: usize = 32;
/// The longest one of them may be.
pub const PROFILE_FIELD_MOST: usize = 2_048;
/// The longest a way in's id may be.
pub const PROFILE_PROVIDER_MOST: usize = 64;
/// The longest the agent's reason for an access request may be.
pub const ACCESS_REASON_MOST: usize = 2_000;
/// How long an "Allow once" grant lasts at most: 24 hours. It ends sooner
/// when its thread is archived or gone.
pub const ALLOW_ONCE_FOR_MS: Millis = 24 * 60 * 60 * 1_000;
/// What a locked vault's refusal says after "is locked": where the member
/// unlocks it. Left out by a hub that offers no unlock there
/// (`feat:vault_lease`).
pub const UNLOCKED_IN_INBOX: &str = ": the member unlocks it in Inbox";
/// The key of Personal & Home among places.
pub const HOME_PLACE: &str = "home";

// ------------------------------------------------------------------ words

/// Where an integration comes from and how it runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum IntegrationTier {
    /// An audited open-source CLI.
    #[default]
    OpenSourceCli,
    /// An audited open-source MCP server, run locally.
    OpenSourceMcp,
    /// The vendor's own hosted remote MCP server (closed source).
    OfficialRemoteMcp,
    /// The member's own plugin.
    Custom,
}

/// What a profile, or a place's use of one, may do. Ordered: `read_only`
/// is less than `standard`, which is less than `admin`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CapabilityTier {
    ReadOnly,
    #[default]
    Standard,
    Admin,
}

impl CapabilityTier {
    pub fn as_str(self) -> &'static str {
        match self {
            CapabilityTier::ReadOnly => "read_only",
            CapabilityTier::Standard => "standard",
            CapabilityTier::Admin => "admin",
        }
    }
}

/// The levels a manifest offers, as kept: in order (`read_only` first),
/// each once.
pub fn offered_tiers_normalize(tiers: &[CapabilityTier]) -> Vec<CapabilityTier> {
    let mut tiers = tiers.to_vec();
    tiers.sort();
    tiers.dedup();
    tiers
}

/// Whether `tier` is one the integration offers (none named: any).
pub fn tier_offered(offered: &[CapabilityTier], tier: CapabilityTier) -> bool {
    offered.is_empty() || offered.contains(&tier)
}

/// `tier` held to what the integration offers: the most offered level at
/// or below it, never one above (none offered: `tier` as it is). None when
/// every offered level is above it: nothing that small may be given.
pub fn clamp_to_offered(offered: &[CapabilityTier], tier: CapabilityTier) -> Option<CapabilityTier> {
    if offered.is_empty() {
        return Some(tier);
    }
    offered.iter().copied().filter(|t| *t <= tier).max()
}

/// The most level the integration offers: what a member, or an ask, that
/// names none is given (none offered: `standard`). The serde default stays
/// [`CapabilityTier::Standard`], so a kept row without a level is never
/// raised to this.
pub fn highest_offered_tier(offered: &[CapabilityTier]) -> CapabilityTier {
    offered.iter().copied().max().unwrap_or(CapabilityTier::Standard)
}

/// The levels offered, said in order: `read_only, standard`.
pub fn format_offered_tiers(offered: &[CapabilityTier]) -> String {
    offered_tiers_normalize(offered).iter().map(|t| t.as_str()).collect::<Vec<_>>().join(", ")
}

/// A vault's lock (Bitwarden, OpenBao): locked, or open until a time (none:
/// until it is locked by hand).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum VaultState {
    #[default]
    Locked,
    Unlocked {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        until_ms: Option<Millis>,
    },
}

impl VaultState {
    /// Whether it is open at `now`.
    pub fn open_at(&self, now: Millis) -> bool {
        match self {
            VaultState::Locked => false,
            VaultState::Unlocked { until_ms } => until_ms.is_none_or(|until| now < until),
        }
    }
}

/// How a profile's sign-in was last found.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ProfileAuthState {
    #[default]
    Ok,
    /// Its session ended: "Signed out".
    Expired,
    /// Its vault is locked.
    Locked,
    /// A machine's permission it needs was taken back.
    PermissionRevoked,
    /// Its sign-in changed and was not checked since: used by nobody until
    /// the hub finds it good.
    Unchecked,
    /// Its program is not found on the machine that keeps it.
    MissingBinary,
    /// Its server or machine did not answer two checks in a row (a 5xx, a
    /// timeout, a lock held): no sign-in is said to have ended.
    Unreachable,
}

impl ProfileAuthState {
    pub fn as_str(self) -> &'static str {
        match self {
            ProfileAuthState::Ok => "ok",
            ProfileAuthState::Expired => "expired",
            ProfileAuthState::Locked => "locked",
            ProfileAuthState::PermissionRevoked => "permission_revoked",
            ProfileAuthState::Unchecked => "unchecked",
            ProfileAuthState::MissingBinary => "missing_binary",
            ProfileAuthState::Unreachable => "unreachable",
        }
    }

    /// Whether it is found broken by a check (an incident of its health):
    /// never `ok`, never a locked vault, never one not checked yet.
    pub fn unhealthy(self) -> bool {
        matches!(self, ProfileAuthState::Expired | ProfileAuthState::PermissionRevoked | ProfileAuthState::MissingBinary | ProfileAuthState::Unreachable)
    }

    /// Whether a thread may use the profile now: signed in, or signed in
    /// and its server not answering lately (`unreachable` says nothing of
    /// the sign-in: a call is let through, and fails or not on its own).
    pub fn usable(self) -> bool {
        matches!(self, ProfileAuthState::Ok | ProfileAuthState::Unreachable)
    }
}

/// How a Git profile clones.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum GitCloneMode {
    #[default]
    Https,
    Ssh,
}

fn yes() -> bool {
    true
}

fn null_as_yes<'de, D: serde::Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    Ok(Option::<bool>::deserialize(d)?.unwrap_or(true))
}

/// What a GitHub or GitLab profile keeps beyond any profile's: how it
/// clones, its SSH key's summary (never the key), whether it opens PRs.
///
/// For one moved from a Git account, all that account held, so the move
/// loses nothing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct GitProfileConfig {
    pub forge: Forge,
    #[serde(default, deserialize_with = "null_as_default")]
    pub clone_mode: GitCloneMode,
    /// Such as `Ed25519, ends 7Qm4`: where it is kept and what it is, never
    /// the key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ssh_key_summary: Option<String>,
    /// Whether it may open pull requests.
    #[serde(default = "yes", deserialize_with = "null_as_yes")]
    pub prs_enabled: bool,
    /// Where the forge is reached, for one not at its host's root.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    /// How it signs in: a CLI on a node, or a secret kept for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sign_in: Option<GitSignIn>,
    /// The Git account it was moved from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legacy_git_account: Option<GitAccountId>,
    /// That account's reach as it was, kept whole, and as the Git screen
    /// last set it while both screens stand.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legacy_reach: Option<Reach>,
    /// The places the member took this moved account's grant away from:
    /// the Git screen's changes never give it back there.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub declined_places: Vec<IntegrationPlace>,
}

impl GitProfileConfig {
    /// A forge's profile as a new one starts: HTTPS, pull requests on.
    pub fn new(forge: Forge) -> GitProfileConfig {
        GitProfileConfig {
            forge,
            clone_mode: GitCloneMode::Https,
            ssh_key_summary: None,
            prs_enabled: true,
            base_url: None,
            sign_in: None,
            legacy_git_account: None,
            legacy_reach: None,
            declined_places: Vec::new(),
        }
    }
}

// ------------------------------------------------------------------- rows

/// An integration the member connected: one for each integration in the
/// catalog (`integration_id`), whatever its profiles. One with no profiles
/// (FFmpeg, DuckDB) is used as a whole, on its `default_node_id`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct IntegrationConnectionRow {
    pub id: IntegrationConnectionId,
    /// The catalog's id: `github`, `aws`, `docker`.
    pub integration_id: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub tier: IntegrationTier,
    /// The machine that keeps it, for profiles that name none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_node_id: Option<NodeId>,
    /// Which way in, where there are two (Slack: `local` or `remote`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub way: Option<String>,
    /// A vault's lock; none for an integration with no vault.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vault_state: Option<VaultState>,
    #[serde(default = "yes", deserialize_with = "null_as_yes")]
    pub enabled: bool,
    /// The owner's say on running it for other machines through its host
    /// (Rulings 36 and 42): none, the manifest's `runtime.proxy_allowed`
    /// decides; `true` or `false` overrides it. Set or cleared by the
    /// workspace's owner alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy_allowed: Option<bool>,
    /// The levels its manifest offers (`runtime.capability_tiers`), in
    /// order with no repeats ([`offered_tiers_normalize`]): no profile,
    /// grant or request is ever kept past them. Empty for a connection
    /// made before the record kept them: any level, as before, and the
    /// hub holds it to the live manifest itself.
    #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "null_as_default")]
    pub capability_tiers: Vec<CapabilityTier>,
    pub created_at: Millis,
    pub updated_at: Millis,
    pub rev: Revision,
    pub created_rev: Revision,
}

/// The longest a payment method id may be (a Stripe Link wallet's card
/// or a spend request's).
pub const PAYMENT_METHOD_ID_MOST: usize = 128;

/// Whether `id` may name a payment method in a wallet's or a spend
/// request's command: 1 to [`PAYMENT_METHOD_ID_MOST`] of `A-Z`, `a-z`, `0-9`,
/// `_` and `-`, never starting with `-` (never read as a flag).
pub fn payment_method_id_ok(id: &str) -> bool {
    !id.is_empty() && id.len() <= PAYMENT_METHOD_ID_MOST && !id.starts_with('-') && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// One named account of an integration (`AWS · Orbix`, `GitHub · Work`).
/// A machine's own tool (Docker, Tailscale, iMessage) has a profile for each
/// machine it runs on, each naming its `node_id`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct IntegrationProfileRow {
    pub id: IntegrationProfileId,
    pub integration_id: String,
    /// `Work`, `Orbix`, `Mac Studio`.
    pub name: String,
    /// Unique within its integration.
    pub slug: String,
    /// The account it signs in as: a login, an address, an account id.
    #[serde(default)]
    pub account_label: String,
    /// The server it reaches, where it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    /// The machine that keeps its sign-in; none: the connection's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node_id: Option<NodeId>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub capability_tier: CapabilityTier,
    #[serde(default, deserialize_with = "null_as_default")]
    pub auth_state: ProfileAuthState,
    /// Why it is not `ok`, in words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git_config: Option<GitProfileConfig>,
    /// What the member changed on a profile moved from a Git account: the
    /// Git screen's changes never overwrite these.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kept_by_member: Vec<IntegrationProfileField>,
    /// The way in it signs in with (`auth.providers[].id`); none: the
    /// manifest's only one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    /// Its non-secret values, by the manifest's input names (`auth.fields`
    /// and their ports): never a secret, each one line with no control
    /// character ([`profile_field_check`]).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub fields: BTreeMap<String, String>,
    /// When the host last checked its sign-in (`hub.integration_profile_checked`):
    /// none for one never checked. No column of its own: kept in the row's
    /// body, so the record's schema is as it was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_tested_at: Option<Millis>,
    /// Whether an agent may attach a server it made with this profile as an
    /// Agent-Managed node (`agent_node.attach`) without asking first. Off
    /// (the default): each attach is asked of the member in Inbox.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub allow_agent_managed_nodes: bool,
    /// Checks that did not pass in a row, since its last good one
    /// (`hub.integration_profile_checked`): a transient failure counts here
    /// without changing its state until the second.
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub health_consecutive_failures: u32,
    /// Its health incidents, counted: moved on each time a check finds it
    /// newly broken (from good or unchecked, or broken another way).
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub health_incident_epoch: u64,
    /// The latest incident the hub told the owner's assistant of: never
    /// told twice, a restarted hub included.
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub health_notified_epoch: u64,
    /// When the current incident began: an ask about it dismissed since is
    /// the member's answer for this incident.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub health_incident_at: Option<Millis>,
    /// When a check last found it good: none for a profile no check has
    /// passed yet (being set up), which opens no incident when one fails.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub health_last_ok_at: Option<Millis>,
    /// Why its last check did not pass, in short words (never a secret or
    /// a raw dump); none once one passes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_health_error: Option<String>,
    pub created_at: Millis,
    pub updated_at: Millis,
    pub rev: Revision,
    pub created_rev: Revision,
}

fn is_zero_u32(n: &u32) -> bool {
    *n == 0
}

fn is_zero_u64(n: &u64) -> bool {
    *n == 0
}

/// A field of a profile, as `kept_by_member` and `clear` name it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum IntegrationProfileField {
    AccountLabel,
    Host,
    Node,
    Git,
    /// Back to the manifest's only way in.
    Provider,
    /// Every non-secret value.
    Fields,
}

/// A field of a connection that `integration.update` may clear.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum IntegrationConnectionField {
    DefaultNode,
    Way,
    Vault,
    /// Back to the manifest's say (the workspace's owner alone).
    ProxyAllowed,
}

/// A place an integration is given to: a project, or Personal & Home (the
/// owner's threads of no project).
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum IntegrationPlace {
    Home,
    Project { project: ProjectId },
}

/// A thread's place is never read from its own project alone: its work
/// holds every side of its line ([`IntegrationPlace::of_work`]).
impl IntegrationPlace {
    /// Its key: the project's id, or `home`.
    pub fn key(&self) -> String {
        match self {
            IntegrationPlace::Home => HOME_PLACE.to_owned(),
            IntegrationPlace::Project { project } => project.to_string(),
        }
    }

    pub fn project(&self) -> Option<&ProjectId> {
        match self {
            IntegrationPlace::Home => None,
            IntegrationPlace::Project { project } => Some(project),
        }
    }

    /// The places work must hold an integration in: each project any side
    /// of it is in, once; Personal & Home only when every side is outside
    /// projects.
    pub fn of_work(work: &Reaching) -> Vec<IntegrationPlace> {
        let mut places: Vec<IntegrationPlace> = Vec::new();
        for side in work.sides() {
            if let Some(project) = &side.project {
                let place = IntegrationPlace::Project { project: project.clone() };
                if !places.contains(&place) {
                    places.push(place);
                }
            }
        }
        if places.is_empty() {
            places.push(IntegrationPlace::Home);
        }
        places
    }

    /// The work of this place alone, with no thread: what Settings asks
    /// about. `sealed` is whether its project is in a sealed compartment.
    pub fn work(&self, sealed: bool) -> Reaching {
        Reaching::work(ReachCtx { project: self.project().cloned(), sealed, ..ReachCtx::default() })
    }
}

/// One profile a place is given by name, at most at `max_capability_tier`
/// (and never past the profile's own).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct IntegrationProfileGrant {
    pub profile: IntegrationProfileId,
    #[serde(default, deserialize_with = "null_as_default")]
    pub max_capability_tier: CapabilityTier,
    /// Given by the move of this Git account, not by the member.
    ///
    /// The Git screen's reach and repositories keep it, while both screens
    /// stand. A grant the member sets is the member's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_git_account: Option<GitAccountId>,
}

/// What one place may use of one integration. Two forms, and `all_profiles`
/// is the switch between them: off, the named `profiles` alone, each at its
/// own cap; on, every profile (those added later too) at
/// `max_capability_tier`, each still held to its own tier. The named ones
/// are kept while the switch is on, so turning it off loses none, and one
/// named higher than the whole integration's tier keeps its own.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct IntegrationAccessPolicy {
    pub place: IntegrationPlace,
    pub integration_id: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub all_profiles: bool,
    /// The whole integration's cap, while `all_profiles` is on.
    #[serde(default, deserialize_with = "null_as_default")]
    pub max_capability_tier: CapabilityTier,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub profiles: Vec<IntegrationProfileGrant>,
    /// Where the place may use it (the second axis of `AccessPolicy`):
    /// any node, cloud sandbox or Isolated VM, or those named. New: all.
    #[serde(default, deserialize_with = "null_as_default")]
    pub runtime: RuntimeScope,
    pub updated_at: Millis,
    pub rev: Revision,
    pub created_rev: Revision,
}

/// The key of a place's policy for an integration.
pub fn integration_access_key(place: &IntegrationPlace, integration_id: &str) -> String {
    format!("{}/{}", place.key(), integration_id)
}

impl IntegrationAccessPolicy {
    pub fn key(&self) -> String {
        integration_access_key(&self.place, &self.integration_id)
    }

    /// Whether it gives nothing at all.
    pub fn is_empty(&self) -> bool {
        !self.all_profiles && self.profiles.is_empty()
    }

    /// The named grant of a profile, where there is one.
    pub fn named(&self, profile: &IntegrationProfileId) -> Option<&IntegrationProfileGrant> {
        self.profiles.iter().find(|grant| &grant.profile == profile)
    }
}

/// "Allow once": one thread may use a profile (or the whole integration,
/// `profile` none) until `expires_at`, or until it is archived or gone. It
/// never changes any place's policy.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct IntegrationThreadGrant {
    pub id: IntegrationGrantId,
    pub thread: ThreadId,
    /// The thread's place when it was given.
    pub place: IntegrationPlace,
    pub integration_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<IntegrationProfileId>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub max_capability_tier: CapabilityTier,
    pub expires_at: Millis,
    /// The request it answered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request: Option<IntegrationRequestId>,
    pub created_at: Millis,
    pub rev: Revision,
    pub created_rev: Revision,
}

impl IntegrationThreadGrant {
    /// Whether it holds for `thread`'s work in `place` at `now`: the thread
    /// it was given to, in the place it was given for, before it ends.
    pub fn holds_for(&self, thread: &ThreadId, place: &IntegrationPlace, now: Millis) -> bool {
        &self.thread == thread && &self.place == place && now < self.expires_at
    }
}

/// How the member answered an access request.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum IntegrationAccessDecision {
    /// "Grant to [Project]": the place keeps it from now on.
    GrantToProject,
    /// "Allow once": this thread only, never kept in Settings.
    AllowOnce,
    /// "Deny": the agent carries on without it.
    Deny,
}

impl IntegrationAccessDecision {
    pub fn as_str(self) -> &'static str {
        match self {
            IntegrationAccessDecision::GrantToProject => "grant_to_project",
            IntegrationAccessDecision::AllowOnce => "allow_once",
            IntegrationAccessDecision::Deny => "deny",
        }
    }
}

/// Where an access request stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum IntegrationRequestState {
    #[default]
    Open,
    Answered,
}

/// A thread's request for an integration its place cannot use. Every field
/// but `reason` is the hub's own record of what is asked, never the agent's
/// words: the card's title, facts and answers are drawn from them, so what
/// a press grants is exactly what the card says.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct IntegrationAccessRequestRow {
    pub id: IntegrationRequestId,
    pub thread: ThreadId,
    /// The thread's place: what "Grant to [Project]" gives it to.
    pub place: IntegrationPlace,
    pub integration_id: String,
    /// The profile asked for; none: the whole integration.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<IntegrationProfileId>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub all_profiles: bool,
    /// The tier granted on a yes: never past the profile's own.
    pub requested_tier: CapabilityTier,
    /// The tier the thread asked for, before it was held to the profile's.
    pub asked_tier: CapabilityTier,
    /// The agent's own words.
    #[serde(default)]
    pub reason: String,
    /// Whether the asking turn waits on the answer.
    #[serde(default, deserialize_with = "null_as_default")]
    pub blocking: bool,
    #[serde(default, deserialize_with = "null_as_default")]
    pub state: IntegrationRequestState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decision: Option<IntegrationAccessDecision>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answered_by: Option<MemberId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answered_at: Option<Millis>,
    /// The "Allow once" grant it made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grant: Option<IntegrationGrantId>,
    pub created_at: Millis,
    pub rev: Revision,
    pub created_rev: Revision,
}

// ------------------------------------------------------------- resolving

/// What gave a place or a thread its use of a profile.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum IntegrationAccessVia {
    /// The place was given the profile by name.
    NamedProfile,
    /// The place was given the whole integration.
    WholeIntegration,
    /// The thread was allowed once.
    AllowOnce { grant: IntegrationGrantId },
}

/// What a thread may do with an integration's profile, and where it runs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct EffectiveIntegrationAccess {
    pub integration_id: String,
    /// None: an integration with no profiles, used as a whole.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<IntegrationProfileId>,
    pub capability_tier: CapabilityTier,
    /// The machine that runs it: the profile's, else the connection's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node_id: Option<NodeId>,
    pub via: IntegrationAccessVia,
}

/// The rows [`resolve_integration_access`] reads, as a caller has them:
/// they may hold other integrations', places' or threads' rows too.
#[derive(Clone, Copy, Debug, Default)]
pub struct IntegrationAccessView<'a> {
    pub connections: &'a [IntegrationConnectionRow],
    pub profiles: &'a [IntegrationProfileRow],
    pub policies: &'a [IntegrationAccessPolicy],
    pub thread_grants: &'a [IntegrationThreadGrant],
}

impl<'a> IntegrationAccessView<'a> {
    fn connection(&self, integration_id: &str) -> Option<&'a IntegrationConnectionRow> {
        self.connections.iter().find(|c| c.integration_id == integration_id)
    }

    fn policy(&self, place: &IntegrationPlace, integration_id: &str) -> Option<&'a IntegrationAccessPolicy> {
        self.policies.iter().find(|p| &p.place == place && p.integration_id == integration_id)
    }

    /// The profiles of an integration, in the order given.
    pub fn profiles_of(&self, integration_id: &str) -> impl Iterator<Item = &'a IntegrationProfileRow> + '_ {
        let integration_id = integration_id.to_owned();
        self.profiles.iter().filter(move |p| p.integration_id == integration_id)
    }
}

/// Whose use is asked about: a thread's work (every side of it, as
/// `reaching_of` reads it), or a place's alone (`IntegrationPlace::work`,
/// no thread), and where it would run. Made only by its constructors, so
/// a thread's work never takes a place's path (no runtime asked, no
/// contact check, no Allow once).
#[derive(Clone, Copy, Debug)]
pub struct IntegrationWork<'a> {
    reaching: &'a Reaching,
    /// The thread, as the record has it now: none for a place's own
    /// question. One that is gone has no row, and is never given one.
    thread: Option<&'a Thread>,
    /// Where it would run. None with a thread: unknown (a sandbox not
    /// chosen yet, a revoked node, an unknown provider: what the hub's
    /// `runtime_of` calls a no). None with no thread: not asked (a Settings
    /// view).
    runtime: Option<&'a EffectiveRuntime>,
}

impl<'a> IntegrationWork<'a> {
    /// A thread's work, where it would run: what the hub's `runtime_of`
    /// answers, passed as it is (none: unknown, which fails closed).
    pub fn thread(reaching: &'a Reaching, thread: &'a Thread, runtime: Option<&'a EffectiveRuntime>) -> IntegrationWork<'a> {
        IntegrationWork { reaching, thread: Some(thread), runtime }
    }

    /// A place's own work, with no thread and no runtime asked.
    pub fn place(reaching: &'a Reaching) -> IntegrationWork<'a> {
        IntegrationWork { reaching, thread: None, runtime: None }
    }

    /// A place's own work run at a known runtime, with no thread: a
    /// routine's program on the node it runs on (a gate's integration
    /// call), held to the place's runtime scope as a thread there would
    /// be, and given no Allow once.
    pub fn place_at(reaching: &'a Reaching, runtime: &'a EffectiveRuntime) -> IntegrationWork<'a> {
        IntegrationWork { reaching, thread: None, runtime: Some(runtime) }
    }

    /// Whether a place's runtime scope holds where this work would run.
    /// A known runtime is held to the scope. A thread's work on an unknown
    /// runtime fails closed: only a scope of everywhere
    /// ([`RuntimeScope::All`]) holds it. A place's own question with no
    /// runtime asks nothing of where it runs, so any scope holds.
    ///
    /// Only `All` is everywhere: the record keeps a scope naming every
    /// node, sandbox and VM (`Scoped { nodes: All, sandboxes: true, vms:
    /// true }`) as `All` when it is set. Unlike a skill's or MCP server's
    /// policy (`AccessPolicy::runtime_allows`, where an unknown runtime is
    /// a no even under `All`), an `All` place gives a thread on an unknown
    /// runtime its access: whoever runs the tool still refuses a revoked
    /// node or an unknown provider itself.
    pub fn runs_within(&self, scope: &RuntimeScope) -> bool {
        match (self.runtime, self.thread) {
            (Some(runtime), _) => crate::AccessPolicy { audience: crate::AudienceScope::All, runtime: scope.clone() }.runtime_allows(Some(runtime)),
            (None, Some(_)) => matches!(scope, RuntimeScope::All),
            (None, None) => true,
        }
    }
}

/// What `work` may do with `integration_id`'s `profile` at `now`. None when:
/// - the thread is a contact's conversation (never given any), or its work
///   straddles a sealed wall;
/// - the integration is not connected, is switched off or its vault is
///   locked;
/// - the profile is not the integration's own, or is not signed in;
/// - any place the work is in ([`IntegrationPlace::of_work`]: each project
///   of any side, Personal & Home only when every side is outside
///   projects) is given nothing that holds where it runs.
///
/// In one place the tier is the most any grant gives there, each held to
/// the profile's own (`min(grant, profile)`): the place's policy (whole
/// integration or by name), and an Allow once given to this live thread
/// for this place. Both hold only within the place's runtime scope (its
/// policy's; everywhere with none), and a thread whose runtime is unknown
/// only within a scope of everywhere ([`IntegrationWork::runs_within`]).
/// Across places it is the least. `profile` is left out only for an
/// integration with no profiles.
pub fn resolve_integration_access(
    view: &IntegrationAccessView<'_>,
    work: &IntegrationWork<'_>,
    integration_id: &str,
    profile: Option<&IntegrationProfileId>,
    now: Millis,
) -> Option<EffectiveIntegrationAccess> {
    resolve_integration_access_status(view, work, integration_id, profile, now).usable()
}

/// Why a use `work` is given cannot run now: its profile's sign-in is not
/// good ([`ProfileAuthState::usable`]), or the connection's vault is
/// locked. Said only of a use the work is given
/// ([`IntegrationAccessOutcome::Unavailable`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IntegrationUnavailableReason {
    /// Its profile is not signed in as it must be (`expired`, `locked`,
    /// `permission_revoked`, `unchecked`, `missing_binary`), and why in
    /// words, as the hub's check kept it.
    AuthNotOk { state: ProfileAuthState, reason: Option<String> },
    /// The connection's vault is locked (or its unlock ran out).
    VaultLocked,
}

/// What [`resolve_integration_access_status`] finds of a use.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IntegrationAccessOutcome {
    /// Given, and it runs now.
    Usable(EffectiveIntegrationAccess),
    /// Given (the access it would have, held as a usable one's is), but
    /// it cannot run until the owner signs it in again or unlocks it.
    Unavailable { access: EffectiveIntegrationAccess, reason: IntegrationUnavailableReason },
    /// Not given, or nothing to give: never says whether such a profile is
    /// there, nor anything of it.
    Denied,
}

impl IntegrationAccessOutcome {
    /// The access, only where it runs now.
    pub fn usable(self) -> Option<EffectiveIntegrationAccess> {
        match self {
            IntegrationAccessOutcome::Usable(access) => Some(access),
            IntegrationAccessOutcome::Unavailable { .. } | IntegrationAccessOutcome::Denied => None,
        }
    }
}

/// [`resolve_integration_access`], telling a use the work is given but
/// that cannot run now ([`IntegrationAccessOutcome::Unavailable`]: its
/// profile's sign-in not good, or the connection's vault locked) from one
/// it is not given ([`IntegrationAccessOutcome::Denied`]).
///
/// Whether it is given is decided first, wholly as for a usable one: a
/// contact's conversation, a sealed-wall straddler, a connection switched
/// off, a profile not the integration's own, a place given nothing that
/// holds where the work runs, and a grant below every offered level are
/// each `Denied`, whatever the profile's sign-in. So `Unavailable` names
/// only a profile the work would use were it signed in.
pub fn resolve_integration_access_status(
    view: &IntegrationAccessView<'_>,
    work: &IntegrationWork<'_>,
    integration_id: &str,
    profile: Option<&IntegrationProfileId>,
    now: Millis,
) -> IntegrationAccessOutcome {
    if work.thread.is_some_and(Thread::contact_conversation) || !sees_thread(work.reaching, work.reaching) {
        return IntegrationAccessOutcome::Denied;
    }
    let Some(connection) = view.connection(integration_id).filter(|c| c.enabled) else {
        return IntegrationAccessOutcome::Denied;
    };
    let row = match profile {
        Some(id) => match view.profiles_of(integration_id).find(|p| &p.id == id) {
            Some(row) => Some(row),
            None => return IntegrationAccessOutcome::Denied,
        },
        // An integration with profiles is used through one of them.
        None if view.profiles_of(integration_id).next().is_some() => return IntegrationAccessOutcome::Denied,
        None => None,
    };
    // Allow once lasts while its thread does: never for one archived.
    let live = work.thread.filter(|t| t.state != ThreadState::Archived);
    let mut least: Option<(CapabilityTier, IntegrationAccessVia)> = None;
    for place in IntegrationPlace::of_work(work.reaching) {
        let Some((tier, via)) = best_in(view, work, &place, live, integration_id, row, now) else {
            return IntegrationAccessOutcome::Denied;
        };
        if least.as_ref().is_none_or(|(had, _)| tier < *had) {
            least = Some((tier, via));
        }
    }
    let Some((capability_tier, via)) = least else {
        return IntegrationAccessOutcome::Denied;
    };
    // Never past what the integration offers: held down to the most it
    // offers below, and none where it offers nothing that small.
    let Some(capability_tier) = clamp_to_offered(&connection.capability_tiers, capability_tier) else {
        return IntegrationAccessOutcome::Denied;
    };
    let node_id = row.and_then(|r| r.node_id.clone()).or_else(|| connection.default_node_id.clone());
    let access = EffectiveIntegrationAccess { integration_id: integration_id.to_owned(), profile: row.map(|r| r.id.clone()), capability_tier, node_id, via };
    // Given: only now is it said whether it runs.
    if connection.vault_state.is_some_and(|vault| !vault.open_at(now)) {
        return IntegrationAccessOutcome::Unavailable { access, reason: IntegrationUnavailableReason::VaultLocked };
    }
    if let Some(row) = row.filter(|r| !r.auth_state.usable()) {
        return IntegrationAccessOutcome::Unavailable { access, reason: IntegrationUnavailableReason::AuthNotOk { state: row.auth_state, reason: row.auth_reason.clone() } };
    }
    IntegrationAccessOutcome::Usable(access)
}

/// The most one place is given of a profile (none: an integration with no
/// profiles, used as a whole), and by what: nothing where its runtime
/// scope does not hold the work, Allow once included.
fn best_in(
    view: &IntegrationAccessView<'_>,
    work: &IntegrationWork<'_>,
    place: &IntegrationPlace,
    thread: Option<&Thread>,
    integration_id: &str,
    profile: Option<&IntegrationProfileRow>,
    now: Millis,
) -> Option<(CapabilityTier, IntegrationAccessVia)> {
    let policy = view.policy(place, integration_id);
    if !work.runs_within(policy.map_or(&RuntimeScope::All, |p| &p.runtime)) {
        return None;
    }
    let mut best: Option<(CapabilityTier, IntegrationAccessVia)> = None;
    let mut offer = |tier: CapabilityTier, via: IntegrationAccessVia| {
        if best.as_ref().is_none_or(|(had, _)| tier > *had) {
            best = Some((tier, via));
        }
    };
    let own = profile.map(|p| p.capability_tier);
    let held = |tier: CapabilityTier| own.map_or(tier, |own| tier.min(own));
    if let Some(policy) = policy {
        if policy.all_profiles {
            offer(held(policy.max_capability_tier), IntegrationAccessVia::WholeIntegration);
        }
        // A profile named higher than the whole integration keeps its own:
        // turning the switch on never lowers one.
        if let Some(grant) = profile.and_then(|p| policy.named(&p.id)) {
            offer(held(grant.max_capability_tier), IntegrationAccessVia::NamedProfile);
        }
    }
    if let Some(thread) = thread {
        for grant in view.thread_grants.iter().filter(|g| g.integration_id == integration_id && g.holds_for(&thread.id, place, now)) {
            let fits = match (&grant.profile, profile) {
                (None, _) => true,
                (Some(given), Some(asked)) => given == &asked.id,
                (Some(_), None) => false,
            };
            if fits {
                offer(held(grant.max_capability_tier), IntegrationAccessVia::AllowOnce { grant: grant.id.clone() });
            }
        }
    }
    best
}

/// Every profile of `integration_id` that `work` may use at `now`, in the
/// order of `view.profiles`; for an integration with no profiles, its whole
/// use, where it has one. A profile not listed here is invisible to it.
pub fn visible_integration_profiles(
    view: &IntegrationAccessView<'_>,
    work: &IntegrationWork<'_>,
    integration_id: &str,
    now: Millis,
) -> Vec<EffectiveIntegrationAccess> {
    let profiles: Vec<&IntegrationProfileRow> = view.profiles_of(integration_id).collect();
    if profiles.is_empty() {
        return resolve_integration_access(view, work, integration_id, None, now).into_iter().collect();
    }
    profiles
        .into_iter()
        .filter_map(|p| resolve_integration_access(view, work, integration_id, Some(&p.id), now))
        .collect()
}

// -------------------------------------------------------------- checks

/// An integration's catalog id, as kept: lowercase letters, digits, `-`,
/// `_` and `.`, starting with a letter or digit.
pub fn integration_id_check(id: &str) -> Result<String, String> {
    let id = id.trim();
    let ok_char = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_' | '.');
    if id.is_empty() || id.len() > INTEGRATION_ID_MOST || !id.chars().all(ok_char) || !id.starts_with(|c: char| c.is_ascii_alphanumeric()) {
        return Err(format!(
            "`{id}` is no integration id: lowercase letters, digits, `-`, `_` or `.`, at most {INTEGRATION_ID_MOST}"
        ));
    }
    Ok(id.to_owned())
}

/// A profile's slug from its name: lowercase letters and digits, words
/// joined by `-`.
pub fn profile_slug_of(name: &str) -> String {
    let mut slug = String::new();
    for c in name.trim().chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c.to_ascii_lowercase());
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug = slug.trim_end_matches('-');
    slug.chars().take(PROFILE_SLUG_MOST).collect::<String>().trim_end_matches('-').to_owned()
}

/// A profile's slug as given: lowercase letters, digits and `-`, not
/// starting or ending with `-`.
pub fn profile_slug_check(slug: &str) -> Result<String, String> {
    let slug = slug.trim();
    let ok = !slug.is_empty()
        && slug.len() <= PROFILE_SLUG_MOST
        && slug.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !slug.starts_with('-')
        && !slug.ends_with('-');
    if !ok {
        return Err(format!("`{slug}` is no profile slug: lowercase letters, digits and `-`, at most {PROFILE_SLUG_MOST}"));
    }
    Ok(slug.to_owned())
}

/// A profile's name as given: not empty, at most [`PROFILE_NAME_MOST`].
pub fn profile_name_check(name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("a profile's name cannot be empty".into());
    }
    if name.chars().count() > PROFILE_NAME_MOST {
        return Err(format!("a profile's name is at most {PROFILE_NAME_MOST} characters"));
    }
    Ok(name.to_owned())
}

/// A profile's way in, as the record keeps it: a manifest's provider id
/// (`[a-z][a-z0-9_-]*`, at most [`PROFILE_PROVIDER_MOST`]).
pub fn profile_provider_check(provider: &str) -> Result<(), String> {
    let ok = !provider.is_empty()
        && provider.len() <= PROFILE_PROVIDER_MOST
        && provider.as_bytes()[0].is_ascii_lowercase()
        && provider.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-');
    if ok { Ok(()) } else { Err(format!("{provider:?} is not a way in's id")) }
}

/// A profile's non-secret values, as the record keeps them (`#11767`):
/// at most [`PROFILE_FIELDS_MOST`], each keyed by an input's snake_case
/// name, each value at most [`PROFILE_FIELD_MOST`] bytes and free of every
/// control character (`0x00` to `0x1F`, `0x7F` and C1, so `\r`, `\n`, `\t`
/// and `U+0085` too) and of `U+2028` and `U+2029` ([`breaks_line`]): a
/// value is one line of plain text that no config file, header
/// or argument it reaches can be split by. Whether each is one the
/// manifest asks for is the hub's to check, against the manifest.
pub fn profile_field_check(fields: &BTreeMap<String, String>) -> Result<(), String> {
    if fields.len() > PROFILE_FIELDS_MOST {
        return Err(format!("a profile keeps at most {PROFILE_FIELDS_MOST} values"));
    }
    for (key, value) in fields {
        let key_ok = !key.is_empty() && key.len() <= 64 && key.as_bytes()[0].is_ascii_lowercase() && key.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
        if !key_ok {
            return Err(format!("{key:?} is not an input's name (snake_case)"));
        }
        if value.len() > PROFILE_FIELD_MOST {
            return Err(format!("{key} is longer than {PROFILE_FIELD_MOST} bytes"));
        }
        if let Some((at, _)) = value.char_indices().find(|(_, c)| breaks_line(*c)) {
            return Err(format!("{key} holds a control character (byte {at}): a value is one line of plain text"));
        }
    }
    Ok(())
}

/// Whether `c` may split a line for some reader of a value: every control
/// character (ASCII's, `0x7F`, and C1's, `U+0085` among them) and the
/// Unicode line and paragraph separators (`U+2028`, `U+2029`) a YAML
/// reader splits on.
pub fn breaks_line(c: char) -> bool {
    c.is_control() || c == '\u{2028}' || c == '\u{2029}'
}

/// The integration a Git forge's account moves to: `github`, `gitlab`,
/// `forgejo`, or `git` for another forge.
pub fn git_integration_id(forge: Forge) -> &'static str {
    match forge {
        Forge::Github => "github",
        Forge::Gitlab => "gitlab",
        Forge::Forgejo => "forgejo",
        Forge::Other => "git",
    }
}

/// The tier of a forge's integration: GitHub's, GitLab's and Forgejo's
/// CLIs are built in; another forge is the member's own.
pub fn git_integration_tier(forge: Forge) -> IntegrationTier {
    match forge {
        Forge::Github | Forge::Gitlab | Forge::Forgejo => IntegrationTier::OpenSourceCli,
        Forge::Other => IntegrationTier::Custom,
    }
}

/// The forge integrations Pill's Git work runs through (repositories bound
/// to a project, sandbox seeding, `branch_push`, pull requests): built-in,
/// each with its own CLI. `git` (another forge, the member's own) is a
/// forge too ([`git_forge_of`]), never one a node hands a token for.
pub const GIT_FORGE_INTEGRATIONS: [&str; 3] = ["github", "gitlab", "forgejo"];

/// The forge an integration is, where it is one: `github`, `gitlab`,
/// `forgejo`, or `git` for another forge.
pub fn git_forge_of(integration_id: &str) -> Option<Forge> {
    match integration_id {
        "github" => Some(Forge::Github),
        "gitlab" => Some(Forge::Gitlab),
        "forgejo" => Some(Forge::Forgejo),
        "git" => Some(Forge::Other),
        _ => None,
    }
}

/// A forge's usual host, for a profile that names none: Forgejo's is
/// Codeberg's.
pub fn forge_default_host(forge: Forge) -> Option<&'static str> {
    match forge {
        Forge::Github => Some("github.com"),
        Forge::Gitlab => Some("gitlab.com"),
        Forge::Forgejo => Some("codeberg.org"),
        Forge::Other => None,
    }
}

/// A host as written anywhere (`https://Git.Example.com/`, `gitlab.com`),
/// as one compares: no scheme, no user, no path, no trailing `/` or `.`, no
/// `https` port said as the usual one, lowercase. Any other port is kept: it is
/// another server. One that is no plain address (a `\`, which not every program
/// reads alike, a space or a control character) is left as written, so it
/// compares as itself alone and never as the server its end names. Empty for
/// none.
///
/// What it gives is given back unchanged, but for an `http` address's `:443`:
/// kept here, it is taken for `https`'s where the scheme is no longer said.
pub fn forge_host_of(said: &str) -> String {
    let said = said.trim();
    // A `://` further on (in a path, a query) is no scheme's.
    let is_scheme = |s: &str| s.starts_with(|c: char| c.is_ascii_alphabetic()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'));
    let (scheme, rest) = said.split_once("://").filter(|(scheme, _)| is_scheme(scheme)).unwrap_or(("https", said));
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default().trim().to_ascii_lowercase();
    if authority.contains(|c: char| c == '\\' || c.is_whitespace() || c.is_control()) {
        return authority;
    }
    let host = authority.rsplit_once('@').map_or(authority.as_str(), |(_, host)| host);
    // An IPv6 address's own colons are no port's, unless it is in brackets.
    let (name, port) = host.rsplit_once(':').filter(|(name, _)| name.ends_with(']') || !name.contains(':')).map_or((host, ""), |(name, port)| (name, port));
    // One dot alone: a name that ends in more is no server's.
    let name = name.strip_suffix('.').filter(|name| !name.ends_with('.')).unwrap_or(name);
    if port.is_empty() || (port == "443" && scheme.eq_ignore_ascii_case("https")) { name.to_owned() } else { format!("{name}:{port}") }
}

/// Where a forge profile's repositories are: its forge, its host and,
/// for one not at its host's root or on a server the profile names, its
/// base address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForgeSite {
    pub forge: Forge,
    /// Lowercase, no scheme ([`forge_host_of`]).
    pub host: String,
    pub base_url: Option<String>,
}

impl IntegrationProfileRow {
    /// Where this profile's forge is, for a forge's integration alone
    /// ([`git_forge_of`]): its Git settings' `base_url`, else the server
    /// its way in names (`server`, an `https://` address; `host`), else
    /// its own `host`, else the forge's usual host. None for any other
    /// integration, or a forge with no host to name.
    pub fn forge_site(&self) -> Option<ForgeSite> {
        let forge = self.git_config.as_ref().map(|g| g.forge).or_else(|| git_forge_of(&self.integration_id))?;
        let field = |name: &str| self.fields.get(name).map(|v| v.trim()).filter(|v| !v.is_empty());
        let server = field("server").filter(|v| v.starts_with("https://") || v.starts_with("http://"));
        let base_url = self
            .git_config
            .as_ref()
            .and_then(|g| g.base_url.clone())
            .filter(|b| !b.trim().is_empty())
            .or_else(|| server.map(|s| s.trim_end_matches('/').to_owned()));
        let host = [base_url.as_deref(), self.host.as_deref(), field("server"), field("host")]
            .into_iter()
            .flatten()
            .map(forge_host_of)
            .find(|h| !h.is_empty())
            .or_else(|| forge_default_host(forge).map(str::to_owned))?;
        Some(ForgeSite { forge, host, base_url })
    }

    /// The servers a forge profile's Git token is for: where its repositories
    /// are ([`Self::forge_site`]), then where its program asks (its way in's
    /// own server, else the forge's). None for one whose machine keeps no such
    /// token ([`crate::integrations_exec::GIT_TOKEN_SECRETS`]).
    pub fn forge_servers(&self) -> Vec<String> {
        let site = self.forge_site().filter(|_| !crate::integrations_exec::git_token_secrets(&self.integration_id).is_empty());
        let Some(site) = site else { return Vec::new() };
        let own = ["server", "host"].into_iter().filter_map(|name| self.fields.get(name)).map(|said| forge_host_of(said)).find(|host| !host.is_empty());
        let asked = own.or_else(|| forge_default_host(site.forge).map(str::to_owned));
        [Some(site.host), asked].into_iter().flatten().collect()
    }
}

// ---------------------------------------------------------------- commands

/// `integration.connect`: connect an integration from the catalog.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct IntegrationConnect {
    pub integration_id: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub tier: IntegrationTier,
    /// The machine that keeps it, for profiles that name none.
    #[serde(default)]
    pub default_node: Option<NodeId>,
    #[serde(default)]
    pub way: Option<String>,
    /// For a vault: its lock as it starts.
    #[serde(default)]
    pub vault: Option<VaultState>,
    /// Left out: on.
    #[serde(default)]
    pub enabled: Option<bool>,
    /// The levels the catalog's manifest offers (`runtime.capability_tiers`):
    /// set by the hub from the catalog for a member's connect, never taken
    /// from the client. Empty: any level.
    #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "null_as_default")]
    pub capability_tiers: Vec<CapabilityTier>,
}

/// `integration.update`: each field given replaces the one kept, and each
/// named in `clear` is emptied (never one given too).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct IntegrationUpdate {
    pub connection: IntegrationConnectionId,
    #[serde(default)]
    pub default_node: Option<NodeId>,
    #[serde(default)]
    pub way: Option<String>,
    #[serde(default)]
    pub vault: Option<VaultState>,
    #[serde(default)]
    pub enabled: Option<bool>,
    /// The owner's say on running it for other machines through its host;
    /// the workspace's owner alone sets it (`clear` it for the manifest's).
    #[serde(default)]
    pub proxy_allowed: Option<bool>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub clear: Vec<IntegrationConnectionField>,
    /// What a person calls the integration, for an ask's words alone: set
    /// only by the hub in-process when it asks the owner to turn other
    /// machines and sandboxes back on (`#26009` m-2), never read from or
    /// written to the wire, so no caller can name it.
    #[serde(skip)]
    #[schemars(skip)]
    pub label: Option<String>,
    /// The profiles that follow the connection's machine (no machine of
    /// their own) and whose way in signs in to anything (any flow but
    /// `none`): each is made [`ProfileAuthState::Unchecked`] again when
    /// the connection's machine moves (or is cleared), as their sign-in
    /// was kept on the machine they leave. The hub sets it, whatever the
    /// caller sent; never offered to a caller (`schemars(skip)`).
    #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "null_as_default")]
    #[schemars(skip)]
    pub reset_unchecked: Vec<IntegrationProfileId>,
}

/// `integration.disconnect`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct IntegrationDisconnect {
    pub connection: IntegrationConnectionId,
}

/// `integration.profile_add`: a new named profile of a connected
/// integration.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct IntegrationProfileAdd {
    pub integration_id: String,
    pub name: String,
    /// Left out: made from the name.
    #[serde(default)]
    pub slug: Option<String>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub account_label: String,
    #[serde(default)]
    pub host: Option<String>,
    /// The machine that keeps its sign-in; left out, the connection's.
    #[serde(default)]
    pub node: Option<NodeId>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub capability_tier: CapabilityTier,
    #[serde(default)]
    pub git: Option<GitProfileConfig>,
    /// The way in it signs in with (`auth.providers[].id`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    /// Its non-secret values ([`IntegrationProfileRow::fields`]).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty", deserialize_with = "null_as_default")]
    pub fields: BTreeMap<String, String>,
    /// It starts [`ProfileAuthState::Unchecked`], not `ok`: never said to be
    /// signed in until a check of it passes. The hub sets it on every
    /// profile whose way in signs in to anything (any flow but `none`),
    /// whatever the caller sent (`itm_01MA7KBN3MNKNZXSTJW38FBPSA`).
    /// Never offered to a caller (`schemars(skip)`): the hub decides it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[schemars(skip)]
    pub start_unchecked: bool,
}

/// `integration.profile_update`: each field given replaces the one kept.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct IntegrationProfileUpdate {
    pub profile: IntegrationProfileId,
    #[serde(default)]
    pub name: Option<String>,
    // Said in the command's own line, not here (the tool's schema has a byte
    // budget): a new slug signs the profile out. What its machines kept under
    // the old one is wiped, and it is to be signed in and tested again; only a
    // sign-in the hub itself keeps is handed over again.
    #[serde(default)]
    pub slug: Option<String>,
    #[serde(default)]
    pub account_label: Option<String>,
    #[serde(default)]
    pub host: Option<String>,
    #[serde(default)]
    pub node: Option<NodeId>,
    #[serde(default)]
    pub capability_tier: Option<CapabilityTier>,
    #[serde(default)]
    pub git: Option<GitProfileConfig>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    /// Replaces every non-secret value kept (none given: kept as they are).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fields: Option<BTreeMap<String, String>>,
    /// Emptied: `host`, `node` (back to the connection's), `git`,
    /// `provider` or `fields`; never `account_label`, and never one given
    /// too.
    #[serde(default, deserialize_with = "null_as_default")]
    pub clear: Vec<IntegrationProfileField>,
    /// On: an agent attaches servers made with this profile as Agent-Managed
    /// nodes without asking first. Off: each attach is asked in Inbox.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow_agent_managed_nodes: Option<bool>,
    /// Its way in (as it is once the update is done) signs in to anything
    /// (any flow but `none`): a move to another machine, to another way in
    /// (or the way cleared), to another slug (but where the hub keeps its
    /// sign-in and hands it over again), or a forge's to another server
    /// ([`IntegrationProfileRow::forge_servers`]), makes it
    /// [`ProfileAuthState::Unchecked`] again, never said to be signed in until a check of it passes. The
    /// hub sets it, whatever the caller sent, as it does
    /// [`IntegrationProfileAdd::start_unchecked`]; never offered to a
    /// caller (`schemars(skip)`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[schemars(skip)]
    pub reset_unchecked: bool,
}

/// `integration.profile_remove`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct IntegrationProfileRemove {
    pub profile: IntegrationProfileId,
}

/// `integration.set_access`: what one place may use of one integration,
/// whole. Nothing given takes the place's access away.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct IntegrationSetAccess {
    pub place: IntegrationPlace,
    pub integration_id: String,
    /// On: every profile, those added later too, at `max_capability_tier`.
    #[serde(default, deserialize_with = "null_as_default")]
    pub all_profiles: bool,
    #[serde(default, deserialize_with = "null_as_default")]
    pub max_capability_tier: CapabilityTier,
    /// The profiles given by name, each never past its own tier. Kept while
    /// `all_profiles` is on.
    #[serde(default, deserialize_with = "null_as_default")]
    pub profiles: Vec<IntegrationProfileGrant>,
    /// Where the place may use it; left out, as kept (new: anywhere).
    #[serde(default)]
    pub runtime: Option<RuntimeScope>,
}

/// `integration.revoke_once`: end an "Allow once" grant now.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct IntegrationRevokeOnce {
    pub grant: IntegrationGrantId,
}

// The owner's setup steps a thread asks for (`architecture/mcp-tool-parity`
// Wave 1). The owner's own screen sends each by name, held on the hub's way
// in and never written ([`crate::integrations_exec::UNRECORDED_INTEGRATION_COMMANDS`]);
// a thread's call is these typed commands instead: a setting the record
// asks the member about, which his yes sends again as him through the
// hub (`hub_finishes`), where the same step runs. None carries a secret's
// value.

/// The beginning of the name a profile's secret the member pastes for a
/// thread's `integration.profile_secret_set` ask is staged under, unique to
/// that ask: the hub's own (never handed to a job, a routine or another
/// ask), sent to the profile's machine on his yes and dropped once the ask
/// ends, whichever way.
pub const INTEGRATION_SETUP_SECRET_PREFIX: &str = "integration-setup:";

/// `integration.install`, as a thread asks for it: an integration's
/// program installed on a machine, as its manifest pins it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct IntegrationInstall {
    /// The catalog's id (`github`).
    pub integration_id: String,
    /// The machine to install it on.
    pub node_id: NodeId,
    /// A profile's id or slug, whose machine it must then be.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_id: Option<String>,
}

/// `integration.profile_secret_set`, as a thread asks for it: a profile's
/// secret kept on its machine from one the hub keeps; never the value.
///
/// Naming no `secret_ref`, the member is asked for it in the same ask, and
/// his answer is kept and sent on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct IntegrationProfileSecretSet {
    pub integration_id: String,
    /// A profile's id or slug.
    pub profile_id: String,
    /// The secret's name in the manifest (`GITHUB_TOKEN`).
    pub field: String,
    /// The name of a secret the hub keeps; left out, the member is asked.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "String::is_empty")]
    pub secret_ref: String,
    /// The machine the profile was kept on when a thread asked (set by the
    /// hub, [`crate::hub_filled`], never by a caller): a profile moved off
    /// that machine since is refused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node_id: Option<NodeId>,
    /// True when a thread asked for a hosted server's API-key profile, kept
    /// at the hub (set by the hub, [`crate::hub_filled`], never by a caller):
    /// it never falls through to a machine if the profile's way in changed
    /// since.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hub_keyed: bool,
}

/// `integration.profile_secret_clear`, as a thread asks for it: a
/// profile's secrets forgotten on its machine.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct IntegrationProfileSecretClear {
    pub integration_id: String,
    /// A profile's id or slug.
    pub profile_id: String,
    /// The secrets' names in the manifest; none: every one.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<String>,
    /// The machine the profile was kept on when a thread asked (set by the
    /// hub, [`crate::hub_filled`], never by a caller): a profile moved off
    /// that machine since is refused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node_id: Option<NodeId>,
    /// True when a thread asked for a hosted server's API-key profile, kept
    /// at the hub (set by the hub, [`crate::hub_filled`], never by a caller):
    /// it never falls through to a machine if the profile's way in changed
    /// since.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hub_keyed: bool,
}

/// `integration.plugin_add`, as a thread asks for it: one of the owner's
/// plugin files (`pill-plugin.json`) on one of his machines, kept in test.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct IntegrationPluginAdd {
    /// The file's path on that machine.
    pub file: String,
    /// The machine it is on.
    pub node: NodeId,
    /// The `manifest_sha256` `integration_plugin_check` answered: a file
    /// changed since is refused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manifest_sha256: Option<String>,
    /// Where it came from, as a short name with no "the":
    /// `example-cli repository`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// Who wrote it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub written_by: Option<String>,
    /// The file's real path on that machine, every link followed, and the
    /// hash of what it held, as the member's ask showed them: set by the hub
    /// as the thread asks ([`crate::hub_filled`]), whatever the caller said,
    /// and apart from the hash the caller checked. His yes to another file,
    /// or one changed since, is refused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub canonical_file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub pinned_sha256: Option<String>,
    /// What the hub read in the file as the thread asked, for the member's
    /// ask alone: never sent by a caller, never kept.
    #[serde(skip)]
    #[schemars(skip)]
    pub preview: Option<Box<PluginAskPreview>>,
}

/// `integration.plugin_approve`, as a thread asks for it: one of the
/// owner's plugins, by its id.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct IntegrationPluginApprove {
    pub plugin: String,
    /// The hash of the manifest the member's ask showed, the machine it is
    /// on and its file there, set by the hub as the thread asks
    /// ([`crate::hub_filled`]), whatever the caller said: his yes to one
    /// changed or added from elsewhere since is refused. A script the
    /// manifest names is found beside its file, so the same manifest from
    /// another folder or machine is another plugin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub manifest_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub node: Option<NodeId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub file: Option<String>,
    /// What the hub keeps of the plugin as the thread asked, for the
    /// member's ask alone: never sent by a caller, never kept.
    #[serde(skip)]
    #[schemars(skip)]
    pub preview: Option<Box<PluginAskPreview>>,
}

/// One of the owner's plugins as the hub read it when a thread asked to add
/// or approve it: what the member's ask says it is and runs. Only ever
/// passed within the hub, from its check to the record's words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginAskPreview {
    /// Its name and id, as its manifest writes them.
    pub name: String,
    pub id: String,
    /// The machine its file is on, and the file's real path there.
    pub node: NodeId,
    pub file: String,
    /// `sha256:` and the 64 hex characters of the manifest's hash.
    pub manifest_sha256: String,
    /// The most it may do of the levels it offers, as the owner's list says
    /// it (`plugins[].level`); none where it offers none.
    pub level: Option<CapabilityTier>,
    /// The hosts of a hosted server's addresses, as a browser reads each,
    /// once; one a setup field is part of, as it is written.
    pub hosts: Vec<String>,
    pub execution: crate::PluginExecution,
}

/// What the hub puts before a thread's own words on a plugin it asks to add
/// (`from`, `written_by`), so no screen takes them for the hub's, and what it
/// says where the thread said nothing of where it came from.
pub const PLUGIN_CLAIM: &str = "agent's word: ";
pub const PLUGIN_CLAIM_NONE: &str = "an agent's ask";

/// `integration.plugin_remove`, as a thread asks for it: one of the
/// owner's plugins, by its id.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct IntegrationPluginNamed {
    pub plugin: String,
}

/// `integration.resolve_access_request`: the member's answer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct IntegrationResolveAccessRequest {
    pub request: IntegrationRequestId,
    pub decision: IntegrationAccessDecision,
    /// With a grant or Allow once, also turn other machines and sandboxes
    /// back on for it (`proxy_allowed: true`). The owner's alone.
    ///
    /// For a thread elsewhere asking after the owner turned it off, in
    /// the same step (`#26009`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub enable_proxy: bool,
}

/// The most integrations one `integration.suggest_dismiss` names, and the
/// most a thread keeps as dismissed (`Thread::suggestions_dismissed`): past
/// it the oldest go.
pub const SUGGESTIONS_DISMISSED_MOST: usize = 64;

/// `integration.suggest_dismiss`: the member's Not now on a Connect card.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct IntegrationSuggestDismiss {
    /// The thread the card is in.
    pub thread: ThreadId,
    /// What the card offers, by the catalog's ids (`github`): 1 to 64.
    pub integrations: Vec<String>,
}

/// `hub.integration_request_access`: a thread asks for an integration, or
/// one of its profiles, its place cannot use. The hub sends it from the
/// thread's tool call, naming the thread; the place is the thread's own.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct IntegrationRequestAccess {
    pub thread: ThreadId,
    pub integration_id: String,
    /// The profile asked for; left out with `all_profiles`, the whole
    /// integration.
    #[serde(default)]
    pub profile: Option<IntegrationProfileId>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub all_profiles: bool,
    #[serde(default, deserialize_with = "null_as_default")]
    pub requested_tier: CapabilityTier,
    #[serde(default, deserialize_with = "null_as_default")]
    pub reason: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub blocking: bool,
}

/// `hub.integration_profile_checked`: how a profile's sign-in was found.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct IntegrationProfileChecked {
    pub profile: IntegrationProfileId,
    pub auth_state: ProfileAuthState,
    #[serde(default)]
    pub reason: Option<String>,
    /// A failure that may pass by itself (a 5xx, a timeout, a lock held):
    /// the first in a row is counted and its state left as it was; the
    /// second makes it `unreachable`, never `expired`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub transient: bool,
    /// Only marks the incident of this number told to the owner's
    /// assistant (`health_notified_epoch`): what was found is left as it
    /// is, `auth_state` and `reason` unread.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notified_epoch: Option<u64>,
    /// The member's own doing (signed out by hand, a sign-in stopped or
    /// narrowed): kept as found, and no health incident is opened for it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub quiet: bool,
    /// Where the profile stood as the check began: one moved to another
    /// machine, slug, way in or forge's server since is left as it is, for what
    /// was found is of the place it left. None: not compared.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked_at: Option<IntegrationCheckedAt>,
    /// Whose sign-in passed, where the check was of one just put in the
    /// profile's place: kept in the same write as the pass, so the profile
    /// is never said good under the account before. Empty for one that does
    /// not say, which clears it. With `unchecked` it is kept too: one that is
    /// not empty takes the place of the name before, and an empty one, where
    /// whose it is now is not known, clears it. None, and for any check that
    /// did not pass: left as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_label: Option<String>,
    /// When the profile was last tested as this began, 0 for never: one tested
    /// since is left as it is, for what this found is older. None: not
    /// compared.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_tested: Option<Millis>,
}

/// The machine a profile runs on (its own, else its connection's), the slug its
/// machine keeps its sign-in under, the way in it signs in with and, a forge's,
/// the servers its Git token is for, as a check of it read them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct IntegrationCheckedAt {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<NodeId>,
    /// [`IntegrationProfileRow::slug`]. None for a profile whose sign-in stays
    /// its own whatever its slug ([`IntegrationCheckedAt::under_any_slug`]), and
    /// from a hub from before this was said: not compared
    /// ([`IntegrationCheckedAt::holds`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slug: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    /// [`IntegrationProfileRow::forge_servers`], for an integration whose
    /// machine keeps a Git token. None for any other, and from a hub from
    /// before this was said: not compared ([`IntegrationCheckedAt::holds`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub servers: Option<Vec<String>>,
}

impl IntegrationCheckedAt {
    pub fn of(connection: Option<&IntegrationConnectionRow>, profile: &IntegrationProfileRow) -> IntegrationCheckedAt {
        let node = profile.node_id.clone().or_else(|| connection.and_then(|c| c.default_node_id.clone()));
        let keeps = !crate::integrations_exec::git_token_secrets(&profile.integration_id).is_empty();
        IntegrationCheckedAt { node, slug: Some(profile.slug.clone()), provider: profile.provider.clone(), servers: keeps.then(|| profile.forge_servers()) }
    }

    /// The same, its slug left out: for a profile given another slug that stays
    /// signed in (a hosted server's, or one the hub hands its sign-in). Only the
    /// hub, which knows its way in, can say so.
    pub fn under_any_slug(self) -> IntegrationCheckedAt {
        IntegrationCheckedAt { slug: None, ..self }
    }

    /// The same, a forge's servers left out: where its machine keeps what it
    /// keeps, whichever server that is for.
    pub fn on_any_server(self) -> IntegrationCheckedAt {
        IntegrationCheckedAt { servers: None, ..self }
    }

    /// Whether what a check that began here found is still of the profile, which
    /// stands at `now`.
    pub fn holds(&self, now: &IntegrationCheckedAt) -> bool {
        self.node == now.node && self.provider == now.provider && (self.slug.is_none() || self.slug == now.slug) && (self.servers.is_none() || self.servers == now.servers)
    }
}

impl IntegrationProfileChecked {
    /// What one check found: neither transient nor a mark of an incident told.
    pub fn found(profile: IntegrationProfileId, auth_state: ProfileAuthState, reason: Option<String>) -> IntegrationProfileChecked {
        IntegrationProfileChecked { profile, auth_state, reason, transient: false, notified_epoch: None, quiet: false, checked_at: None, account_label: None, last_tested: None }
    }

    /// [`IntegrationProfileChecked::found`] of the member's own doing
    /// (`quiet`): no health incident.
    pub fn quiet(profile: IntegrationProfileId, auth_state: ProfileAuthState, reason: Option<String>) -> IntegrationProfileChecked {
        IntegrationProfileChecked { quiet: true, ..IntegrationProfileChecked::found(profile, auth_state, reason) }
    }
}

/// `hub.integration_grants_expire`: "Allow once" grants past their time,
/// or whose thread is archived or gone, end.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct IntegrationGrantsExpire {}

// ------------------------------------------------------------- retention

/// The most retention sources one row or write carries.
pub const RETENTION_SOURCES_MOST: usize = 16;
/// What a purged record row's words become.
pub const REDACTED_RECORD_TEXT: &str = "[Removed per integration retention policy]";
/// The one line a purged row's title, summary or change says.
pub const RETENTION_REMOVED_LINE: &str = "Removed per integration retention policy";
/// Where a purged page version's content is kept: the blob of
/// [`REDACTED_RECORD_TEXT`] (`sha256:` and its hash), as the hub names it.
pub const REDACTED_PAGE_BLOB: &str = "sha256:9f4e7042eb0ae4900517bb9a5701c3ac70a34fbf4b6daaba73699142e3e3bfd8";

/// Where a durable row's words came from, when a thread wrote it after
/// calling an integration whose manifest bounds what Pill may keep of its
/// data (`retention`): the hub stamps it on the thread's write, never the
/// thread, and the record purges the row when that integration (or that
/// profile) is disconnected, or once `at` is older than its
/// `derived_max_days`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct RetentionSource {
    pub integration_id: String,
    /// The profile it was called under; none when the hub could not tell,
    /// which a purge of any profile of the integration takes too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_id: Option<IntegrationProfileId>,
    /// When its data was first taken in: the clock of `derived_max_days`.
    pub at: Millis,
}

impl RetentionSource {
    /// The profile as the record keys it: empty for none.
    pub fn profile_key(&self) -> &str {
        self.profile_id.as_ref().map(|p| p.as_str()).unwrap_or("")
    }
}

/// `had` with `more` added, one source per integration and profile, each
/// keeping the earliest `at` either side has (a rewrite never resets the
/// clock), in a stable order, at most [`RETENTION_SOURCES_MOST`].
///
/// Past the bound no integration is dropped: an integration's profiles are
/// folded into one source naming no profile (which a purge of any of its
/// profiles takes, `at` the earliest of them), the integration with the
/// most profiles first, until the sources fit. Only a row tagged with more
/// than [`RETENTION_SOURCES_MOST`] distinct integrations keeps the oldest
/// of them (they are due first): a thread that called that many in one
/// session is past what one row can say.
pub fn merge_retention_sources(had: &[RetentionSource], more: &[RetentionSource]) -> Vec<RetentionSource> {
    let mut out: Vec<RetentionSource> = Vec::with_capacity(had.len() + more.len());
    for source in had.iter().chain(more) {
        match out.iter_mut().find(|s| s.integration_id == source.integration_id && s.profile_id == source.profile_id) {
            Some(kept) => kept.at = kept.at.min(source.at),
            None => out.push(source.clone()),
        }
    }
    while out.len() > RETENTION_SOURCES_MOST {
        // The integration with the most sources (then the first by id):
        // folded into one that names no profile.
        let mut counts: std::collections::BTreeMap<&str, usize> = std::collections::BTreeMap::new();
        for source in &out {
            *counts.entry(source.integration_id.as_str()).or_default() += 1;
        }
        let Some((widest, n)) = counts.iter().max_by(|a, b| a.1.cmp(b.1).then_with(|| b.0.cmp(a.0))).map(|(id, n)| ((*id).to_owned(), *n)) else { break };
        if n < 2 {
            break;
        }
        let at = out.iter().filter(|s| s.integration_id == widest).map(|s| s.at).min().unwrap_or_default();
        out.retain(|s| s.integration_id != widest);
        out.push(RetentionSource { integration_id: widest, profile_id: None, at });
    }
    out.sort_by(|a, b| (a.at, &a.integration_id, a.profile_key()).cmp(&(b.at, &b.integration_id, b.profile_key())));
    out.truncate(RETENTION_SOURCES_MOST);
    out
}

/// A thread that called a retention-bound integration, and since when: what
/// the Assistant's memory of it a purge takes is what it kept from then on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RetentionThread {
    pub thread: ThreadId,
    /// When the thread first called it this session.
    pub first_at: Millis,
    /// When its session was purged (or started fresh with no brief), for a
    /// thread no longer tainted: what it kept after that came from no data
    /// of the integration, and stays. None: still tainted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_at: Option<Millis>,
}

/// `hub.retention_purge`: what Pill keeps of a retention-bound
/// integration's data in the record goes. Every wiki page, revision, board
/// message and decision tagged with it (with that profile, or none, when
/// `profile_id` is set; taken in at or before `before`, when set) is
/// tombstoned in place and leaves every search and Memory; the Assistant's
/// memory of `threads` (at or before `before`) goes too. The hub's alone.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RetentionPurge {
    pub integration_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_id: Option<IntegrationProfileId>,
    /// None: everything tagged (a disconnect); a time: what is due (the
    /// hourly sweep of `derived_max_days`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<Millis>,
    /// Threads that called it, each since when: their Assistant memory
    /// from then on (at or before `before`, when set) goes too.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub threads: Vec<RetentionThread>,
    /// The integration as the owner's catalog names it (`Google
    /// Workspace`), for what the owner is told; its id when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub integration_name: Option<String>,
}

/// `hub.integration_migrate_git`: every Git account not moved yet becomes
/// a profile of its forge's integration, with the places it reaches.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct IntegrationMigrateGit {}

/// `hub.integration_migrate_proxy_default`: the connections the move to
/// on-by-default (`#26009`) actually opens to other machines and sandboxes,
/// as the hub reads them against the catalog: each enabled, its owner
/// having said nothing (`proxy_allowed` none), and unreachable from
/// elsewhere before. None named: nothing changed, nothing is told.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct IntegrationMigrateProxyDefault {
    #[serde(default, deserialize_with = "null_as_default")]
    pub turned_on: Vec<IntegrationConnectionId>,
}

/// `hub.integration_sync_catalog`: the connected built-ins whose manifest
/// changed since the record kept what it says of them, each with what it
/// says now. A release may move a built-in from its CLI to its vendor's
/// hosted server; the record alone cannot read a manifest.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct IntegrationSyncCatalog {
    #[serde(default, deserialize_with = "null_as_default")]
    pub entries: Vec<IntegrationCatalogSyncEntry>,
}

/// One connection as its manifest says it now.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct IntegrationCatalogSyncEntry {
    pub connection: IntegrationConnectionId,
    pub tier: IntegrationTier,
    /// The levels the manifest offers (none: any).
    #[serde(default, deserialize_with = "null_as_default")]
    pub capability_tiers: Vec<CapabilityTier>,
    /// It runs on no machine now (a hosted server): the connection's goes.
    #[serde(default, deserialize_with = "null_as_default")]
    pub clear_default_node: bool,
    /// The ways in its manifest names, by id: a profile that signs in by
    /// another goes back to none. Empty: it names none. Left out: nothing
    /// is said of them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub valid_providers: Option<Vec<String>>,
    /// As `clear_default_node`, for each profile's own machine.
    #[serde(default, deserialize_with = "null_as_default")]
    pub clear_profile_nodes: bool,
    /// One of the owner's own plugins (the `custom` tier) updated in place
    /// to the manifest of this hash (`integration.plugin_update`), said as
    /// a change of its connection whatever its levels: its levels alone are
    /// brought to it. Left out for a built-in; a plugin of the owner's
    /// without it is never touched.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plugin_sha256: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids() -> crate::IdGen {
        crate::IdGen::new()
    }

    /// No ways in named (`[]`) and nothing said of them (left out) are two
    /// things: they stay so on the wire.
    #[test]
    fn a_catalog_sync_entry_tells_no_ways_in_from_none_said() {
        let bare: IntegrationCatalogSyncEntry = serde_json::from_value(serde_json::json!({ "connection": "icn_01ARZ3NDEKTSV4RRFFQ69G5F01", "tier": "official_remote_mcp" })).unwrap();
        assert_eq!((bare.valid_providers.clone(), bare.clear_default_node, bare.clear_profile_nodes), (None, false, false));
        let none = IntegrationCatalogSyncEntry { valid_providers: Some(Vec::new()), ..bare.clone() };
        for entry in [bare, none] {
            let command = crate::Command::HubIntegrationSyncCatalog(IntegrationSyncCatalog { entries: vec![entry] });
            let said = serde_json::to_value(&command).unwrap();
            assert_eq!(said["name"], "hub.integration_sync_catalog");
            assert_eq!(serde_json::from_value::<crate::Command>(said).unwrap(), command);
        }
    }

    #[test]
    fn a_purged_page_versions_blob_is_the_redacted_texts_own() {
        use sha2::Digest;
        let hex: String = sha2::Sha256::digest(REDACTED_RECORD_TEXT.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(REDACTED_PAGE_BLOB, format!("sha256:{hex}"));
    }

    /// Past the bound, an integration's profiles fold into one source that
    /// names none, at the earliest of them: every integration stays.
    #[test]
    fn retention_sources_past_the_bound_fold_profiles_and_never_drop_an_integration() {
        let mut gen = ids();
        let mut given: Vec<RetentionSource> = (0..20).map(|n| RetentionSource { integration_id: "wide".into(), profile_id: Some(gen.id(n + 1)), at: 100 + n as Millis }).collect();
        given.extend((0..5).map(|n| RetentionSource { integration_id: format!("lone{n}"), profile_id: None, at: 50 + n as Millis }));
        let merged = merge_retention_sources(&[], &given);
        assert!(merged.len() <= RETENTION_SOURCES_MOST, "{merged:?}");
        for n in 0..5 {
            assert!(merged.iter().any(|s| s.integration_id == format!("lone{n}")), "lone{n} kept: {merged:?}");
        }
        assert_eq!(merged.iter().filter(|s| s.integration_id == "wide").collect::<Vec<_>>(), vec![&RetentionSource { integration_id: "wide".into(), profile_id: None, at: 100 }], "folded, the earliest time kept");
        // Within the bound nothing folds.
        let few = merge_retention_sources(&given[..3], &given[20..]);
        assert_eq!(few.len(), 8);
        assert!(few.iter().filter(|s| s.integration_id == "wide").all(|s| s.profile_id.is_some()));
        // Past it with distinct integrations alone: the oldest are kept.
        let many: Vec<RetentionSource> = (0..20).map(|n| RetentionSource { integration_id: format!("i{n:02}"), profile_id: None, at: 1_000 - n as Millis }).collect();
        let kept = merge_retention_sources(&[], &many);
        assert_eq!(kept.len(), RETENTION_SOURCES_MOST);
        assert!(kept.iter().all(|s| s.at <= 1_000 - 4), "{kept:?}");
    }

    fn connection(integration: &str, node: Option<&NodeId>) -> IntegrationConnectionRow {
        IntegrationConnectionRow {
            id: ids().id(1),
            integration_id: integration.into(),
            tier: IntegrationTier::OpenSourceCli,
            default_node_id: node.cloned(),
            way: None,
            vault_state: None,
            enabled: true,
            proxy_allowed: None,
            capability_tiers: Vec::new(),
            created_at: 1,
            updated_at: 1,
            rev: Revision::ZERO,
            created_rev: Revision::ZERO,
        }
    }

    fn profile(id: IntegrationProfileId, integration: &str, tier: CapabilityTier) -> IntegrationProfileRow {
        IntegrationProfileRow {
            allow_agent_managed_nodes: false,
            id,
            integration_id: integration.into(),
            name: "Work".into(),
            slug: "work".into(),
            account_label: String::new(),
            host: None,
            node_id: None,
            capability_tier: tier,
            auth_state: ProfileAuthState::Ok,
            auth_reason: None,
            git_config: None,
            kept_by_member: Vec::new(),
            created_at: 1,
            updated_at: 1,
            rev: Revision::ZERO,
            created_rev: Revision::ZERO,
            provider: None,
            fields: Default::default(),
            last_tested_at: None,
            health_consecutive_failures: 0,
            health_incident_epoch: 0,
            health_notified_epoch: 0,
            health_incident_at: None,
            health_last_ok_at: None,
            last_health_error: None,
        }
    }

    #[test]
    fn every_built_in_forge_is_an_open_source_cli_and_another_is_the_members_own() {
        assert_eq!(git_integration_tier(Forge::Github), IntegrationTier::OpenSourceCli);
        assert_eq!(git_integration_tier(Forge::Gitlab), IntegrationTier::OpenSourceCli);
        assert_eq!(git_integration_tier(Forge::Forgejo), IntegrationTier::OpenSourceCli);
        assert_eq!(git_integration_tier(Forge::Other), IntegrationTier::Custom);
        for id in GIT_FORGE_INTEGRATIONS {
            assert_eq!(git_integration_id(git_forge_of(id).unwrap()), id);
        }
        assert_eq!(git_forge_of("git"), Some(Forge::Other));
        assert_eq!(git_forge_of("aws"), None);
    }

    #[test]
    fn a_forge_profiles_site_is_its_git_server_then_its_way_ins_then_its_forges_own() {
        let mut idg = ids();
        let mut hub = profile(idg.id(1), "github", CapabilityTier::Standard);
        assert_eq!(hub.forge_site(), Some(ForgeSite { forge: Forge::Github, host: "github.com".into(), base_url: None }));
        hub.host = Some("https://GHE.Example.com/".into());
        assert_eq!(hub.forge_site().unwrap().host, "ghe.example.com");
        let mut lab = profile(idg.id(2), "gitlab", CapabilityTier::Standard);
        lab.fields.insert("host".into(), "gitlab.example.org".into());
        assert_eq!(lab.forge_site().unwrap().host, "gitlab.example.org");
        let mut berg = profile(idg.id(3), "forgejo", CapabilityTier::Standard);
        assert_eq!(berg.forge_site().unwrap().host, "codeberg.org");
        berg.fields.insert("server".into(), "https://git.example.com/forge/".into());
        assert_eq!(berg.forge_site(), Some(ForgeSite { forge: Forge::Forgejo, host: "git.example.com".into(), base_url: Some("https://git.example.com/forge".into()) }));
        let mut git = GitProfileConfig::new(Forge::Forgejo);
        git.base_url = Some("https://other.example.net".into());
        berg.git_config = Some(git);
        assert_eq!(berg.forge_site().unwrap().host, "other.example.net");
        assert_eq!(profile(idg.id(4), "aws", CapabilityTier::Standard).forge_site(), None);
        // The servers its Git token is for: that, and where its program asks.
        assert_eq!(berg.forge_servers(), ["other.example.net", "git.example.com"]);
        assert_eq!(lab.forge_servers(), ["gitlab.example.org", "gitlab.example.org"]);
        lab.fields.clear();
        let unsaid = lab.forge_servers();
        lab.fields.insert("host".into(), "GitLab.com".into());
        assert_eq!((unsaid, lab.forge_servers()), (vec!["gitlab.com".to_owned(); 2], vec!["gitlab.com".to_owned(); 2]), "its forge's own, said or not");
        assert_eq!(profile(idg.id(5), "aws", CapabilityTier::Standard).forge_servers(), Vec::<String>::new());
        assert_eq!(forge_host_of(" HTTPS://Codeberg.org/x/y "), "codeberg.org");
        assert_eq!(forge_host_of(""), "");
    }

    /// One server however it is written; another port, or what is no plain
    /// address, is never taken for it.
    #[test]
    fn a_forges_host_compares_however_it_is_written() {
        for same in ["git.example.org", "git.example.org:443", "https://git.example.org:443/x", "git.example.org.", "git.example.org.:443", "https://octo@git.example.org", "https://octo:p@ss@Git.Example.org:443/", "git.example.org:"] {
            assert_eq!(forge_host_of(same), "git.example.org", "{same}");
        }
        for (said, host) in [
            ("git.example.org:8443", "git.example.org:8443"),
            ("git.example.org.:8443", "git.example.org:8443"),
            ("http://git.example.org:443", "git.example.org:443"),
            ("https://git.example.org@evil.example.com", "evil.example.com"),
            ("https://evil.example.com\\@git.example.org", "evil.example.com\\@git.example.org"),
            ("https://evil.example.com @git.example.org", "evil.example.com @git.example.org"),
            ("https://[fe80::1]:443", "[fe80::1]"),
            ("[fe80::1]:8443", "[fe80::1]:8443"),
            ("fe80::443", "fe80::443"),
            (".", ""),
            ("git.example.org..", "git.example.org.."),
            // A `://` after anything but a scheme is not where the host begins.
            ("evil.example.com/https://git.example.org", "evil.example.com"),
            ("evil.example.com/?x=https://git.example.org", "evil.example.com"),
            ("evil.example.com?x=https://git.example.org", "evil.example.com"),
            ("evil.example.com#https://git.example.org", "evil.example.com"),
            ("evil.example.com:8443/https://git.example.org", "evil.example.com:8443"),
            ("evil.example.com\\https://git.example.org", "evil.example.com\\https:"),
            ("bad host://git.example.org", "bad host:"),
            ("://git.example.org", ""),
            ("https://evil.example.com/https://git.example.org", "evil.example.com"),
            // Nor is a user read off what holds a control character.
            ("https://evil.example.com\u{1}@git.example.org", "evil.example.com\u{1}@git.example.org"),
            ("https://evil.example.com\u{7f}@git.example.org", "evil.example.com\u{7f}@git.example.org"),
            ("https://evil.example.com\0@git.example.org", "evil.example.com\0@git.example.org"),
            ("ht\u{1}tps://git.example.org", "ht\u{1}tps:"),
        ] {
            assert_eq!(forge_host_of(said), host, "{said:?}");
            // Said again, it is the same, but for what only its scheme told.
            let again = if said.starts_with("http://") { "git.example.org" } else { host };
            assert_eq!(forge_host_of(host), again, "{said:?} again");
        }
    }

    /// Where a check began says a server for a forge's alone, and one from a hub
    /// that said none is held to its machine and way in, as it was.
    #[test]
    fn where_a_check_began_is_held_to_a_forges_servers_where_it_says_them() {
        let mut idg = ids();
        let mut berg = profile(idg.id(1), "forgejo", CapabilityTier::Standard);
        berg.fields.insert("server".into(), "https://git.example.org".into());
        let here = IntegrationCheckedAt::of(None, &berg);
        assert_eq!(serde_json::to_value(&here).unwrap(), serde_json::json!({ "slug": "work", "servers": ["git.example.org", "git.example.org"] }));
        berg.fields.insert("server".into(), "https://GIT.example.org:443/".into());
        assert!(here.holds(&IntegrationCheckedAt::of(None, &berg)), "the same server, written otherwise");
        berg.fields.insert("server".into(), "https://git.example.net".into());
        let there = IntegrationCheckedAt::of(None, &berg);
        assert!(!here.holds(&there) && there.holds(&there));
        let anywhere = here.clone().on_any_server();
        assert!(anywhere.holds(&there), "whichever server it names");
        assert!(!anywhere.holds(&IntegrationCheckedAt { provider: Some("token".into()), ..there.clone() }), "its way in is compared all the same");
        assert!(!anywhere.holds(&IntegrationCheckedAt { node: Some(idg.id(3)), ..there.clone() }), "and its machine");
        let older: IntegrationCheckedAt = serde_json::from_value(serde_json::json!({})).unwrap();
        assert!(older.servers.is_none() && older.holds(&there));
        assert!(!IntegrationCheckedAt { provider: Some("token".into()), ..older }.holds(&there));
        let aws = IntegrationCheckedAt::of(None, &profile(idg.id(2), "aws", CapabilityTier::Standard));
        assert_eq!(serde_json::to_value(&aws).unwrap(), serde_json::json!({ "slug": "work" }));
    }

    /// Where a check began is held to the profile's slug where it says one: one
    /// that leaves it out, or is from a hub that said none, holds under any, and
    /// is held to the rest as it was.
    #[test]
    fn where_a_check_began_is_held_to_a_profiles_slug_where_it_says_one() {
        let mut idg = ids();
        for integration in ["aws", "forgejo"] {
            let mut row = profile(idg.id(1), integration, CapabilityTier::Standard);
            row.fields.insert("server".into(), "https://git.example.org".into());
            let here = IntegrationCheckedAt::of(None, &row);
            row.name = "Another name".into();
            assert!(here.holds(&IntegrationCheckedAt::of(None, &row)), "{integration}: named otherwise, its slug as it was");
            row.slug = "renamed".into();
            let there = IntegrationCheckedAt::of(None, &row);
            assert!(!here.holds(&there) && there.holds(&there), "{integration}");
            assert!(!here.clone().on_any_server().holds(&there), "{integration}: whichever server it names");

            let any = here.clone().under_any_slug();
            assert_eq!(any, IntegrationCheckedAt { slug: None, ..here.clone() }, "{integration}: nothing else is left out");
            assert!(serde_json::to_value(&any).unwrap().get("slug").is_none(), "{integration}");
            assert!(any.holds(&there), "{integration}");
            assert!(!any.holds(&IntegrationCheckedAt { provider: Some("token".into()), ..there.clone() }), "{integration}: its way in is compared all the same");
            assert!(!any.holds(&IntegrationCheckedAt { node: Some(idg.id(3)), ..there.clone() }), "{integration}: and its machine");

            let mut said = serde_json::to_value(&here).unwrap();
            assert_eq!(serde_json::from_value::<IntegrationCheckedAt>(said.clone()).unwrap(), here, "{integration}");
            said.as_object_mut().unwrap().remove("slug");
            let older: IntegrationCheckedAt = serde_json::from_value(said).unwrap();
            assert!(older.slug.is_none() && older.holds(&there), "{integration}: an older hub's");
        }
    }

    #[test]
    fn tiers_are_ordered_and_a_grant_is_held_to_the_profiles_own() {
        assert!(CapabilityTier::ReadOnly < CapabilityTier::Standard && CapabilityTier::Standard < CapabilityTier::Admin);
        let mut idg = ids();
        let project: ProjectId = idg.id(2);
        let place = IntegrationPlace::Project { project };
        let work: IntegrationProfileId = idg.id(3);
        let connections = [connection("aws", None)];
        let profiles = [profile(work.clone(), "aws", CapabilityTier::Standard)];
        let policies = [IntegrationAccessPolicy {
            place: place.clone(),
            integration_id: "aws".into(),
            all_profiles: true,
            max_capability_tier: CapabilityTier::Admin,
            profiles: Vec::new(),
            runtime: RuntimeScope::All,
            updated_at: 1,
            rev: Revision::ZERO,
            created_rev: Revision::ZERO,
        }];
        let view = IntegrationAccessView { connections: &connections, profiles: &profiles, policies: &policies, thread_grants: &[] };
        let at = |place: &IntegrationPlace, profile: Option<&IntegrationProfileId>| {
            let reaching = place.work(false);
            resolve_integration_access(&view, &IntegrationWork::place(&reaching), "aws", profile, 5)
        };
        let got = at(&place, Some(&work)).expect("given");
        assert_eq!(got.capability_tier, CapabilityTier::Standard);
        assert_eq!(got.via, IntegrationAccessVia::WholeIntegration);
        assert!(at(&IntegrationPlace::Home, Some(&work)).is_none());
        assert!(at(&place, None).is_none(), "an integration with profiles is used through one");
    }

    #[test]
    fn a_locked_vault_gives_nothing_and_an_open_one_until_its_time() {
        assert!(!VaultState::Locked.open_at(0));
        assert!(VaultState::Unlocked { until_ms: None }.open_at(i64::MAX));
        assert!(VaultState::Unlocked { until_ms: Some(10) }.open_at(9));
        assert!(!VaultState::Unlocked { until_ms: Some(10) }.open_at(10));
    }

    /// A profile the work is given whose sign-in is not good, or whose
    /// connection's vault is locked, is `Unavailable` (still no use from
    /// `resolve_integration_access`); one it is not given is `Denied`
    /// whatever its sign-in: never told apart from one not there.
    #[test]
    fn a_given_profile_signed_out_is_unavailable_and_an_ungiven_one_stays_denied() {
        let mut idg = ids();
        let (open, other, sealed): (ProjectId, ProjectId, ProjectId) = (idg.id(60), idg.id(61), idg.id(62));
        let studio: NodeId = idg.id(63);
        let personal: IntegrationProfileId = idg.id(64);
        let place = IntegrationPlace::Project { project: open.clone() };
        let thread: Thread = serde_json::from_value(serde_json::json!({
            "id": "thr_01ARZ3NDEKTSV4RRFFQ69G5FB1", "state": "warm", "origin": { "kind": "hub", "why": "replies" }, "rev": 1, "created_rev": 1,
        }))
        .expect("a thread");
        let contact: Thread = serde_json::from_value(serde_json::json!({
            "id": "thr_01ARZ3NDEKTSV4RRFFQ69G5FB2", "state": "warm", "origin": { "kind": "hub", "why": "replies" }, "rev": 1, "created_rev": 1,
            "assistant": { "session_context": "message_assistant", "contact_id": "ctc_01JD0000000000000000000012", "contact_name": "Noor",
                "contact_tier": "trusted", "line": "iMessage", "agent": false, "stored": true, "reads": true },
        }))
        .expect("a contact's conversation");
        assert!(contact.contact_conversation());
        let policy = |place: IntegrationPlace, runtime: RuntimeScope, tier: CapabilityTier| IntegrationAccessPolicy {
            place,
            integration_id: "github".into(),
            all_profiles: true,
            max_capability_tier: tier,
            profiles: Vec::new(),
            runtime,
            updated_at: 1,
            rev: Revision::ZERO,
            created_rev: Revision::ZERO,
        };
        let mut expired = profile(personal.clone(), "github", CapabilityTier::Admin);
        expired.slug = "personal".into();
        expired.node_id = Some(studio.clone());
        expired.auth_state = ProfileAuthState::Expired;
        expired.auth_reason = Some("HTTP 401: Bad credentials".into());
        let profiles = [expired];
        let policies = [
            policy(place.clone(), RuntimeScope::All, CapabilityTier::Standard),
            policy(IntegrationPlace::Project { project: sealed.clone() }, RuntimeScope::All, CapabilityTier::Admin),
            policy(IntegrationPlace::Project { project: other.clone() }, RuntimeScope::Scoped { nodes: crate::NodeScope::All, sandboxes: false, vms: false }, CapabilityTier::Admin),
        ];
        let sandbox = EffectiveRuntime::Sandbox { provider: "sbx_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap() };
        let side = |project: Option<&ProjectId>, sealed: bool| ReachCtx { project: project.cloned(), compartment: sealed.then(idg_compartment), sealed, ..ReachCtx::default() };
        let status = |connections: &[IntegrationConnectionRow], reaching: &Reaching, thread: &Thread| {
            let view = IntegrationAccessView { connections, profiles: &profiles, policies: &policies, thread_grants: &[] };
            let work = IntegrationWork::thread(reaching, thread, Some(&sandbox));
            let plain = resolve_integration_access(&view, &work, "github", Some(&personal), 5);
            let got = resolve_integration_access_status(&view, &work, "github", Some(&personal), 5);
            assert_eq!(plain, got.clone().usable(), "the plain resolver is the status's usable part");
            got
        };
        let open_work = Reaching::work(side(Some(&open), false));
        let connections = [connection("github", None)];

        // Given, signed out: Unavailable, with its state, reason and access.
        match status(&connections, &open_work, &thread) {
            IntegrationAccessOutcome::Unavailable { access, reason } => {
                assert_eq!(reason, IntegrationUnavailableReason::AuthNotOk { state: ProfileAuthState::Expired, reason: Some("HTTP 401: Bad credentials".into()) });
                assert_eq!(access.profile.as_ref(), Some(&personal));
                assert_eq!(access.capability_tier, CapabilityTier::Standard, "held as a usable one's is");
                assert_eq!(access.node_id.as_ref(), Some(&studio));
            }
            other => panic!("given and expired: {other:?}"),
        }
        // Given, the vault locked: Unavailable, the vault said first.
        let mut locked = connection("github", None);
        locked.vault_state = Some(VaultState::Locked);
        assert!(matches!(status(&[locked.clone()], &open_work, &thread), IntegrationAccessOutcome::Unavailable { reason: IntegrationUnavailableReason::VaultLocked, .. }));
        // An unlock that ran out is a locked vault too.
        let mut ran_out = connection("github", None);
        ran_out.vault_state = Some(VaultState::Unlocked { until_ms: Some(5) });
        assert!(matches!(status(&[ran_out], &open_work, &thread), IntegrationAccessOutcome::Unavailable { reason: IntegrationUnavailableReason::VaultLocked, .. }));

        // Never given: Denied, the same as a profile not there.
        let home = Reaching::work(side(None, false));
        assert_eq!(status(&connections, &home, &thread), IntegrationAccessOutcome::Denied, "no grant");
        assert_eq!(status(&[locked.clone()], &home, &thread), IntegrationAccessOutcome::Denied, "no grant, the vault locked");
        let view = IntegrationAccessView { connections: &connections, profiles: &profiles, policies: &policies, thread_grants: &[] };
        let missing: IntegrationProfileId = idg.id(65);
        assert_eq!(resolve_integration_access_status(&view, &IntegrationWork::thread(&open_work, &thread, Some(&sandbox)), "github", Some(&missing), 5), IntegrationAccessOutcome::Denied, "not there");
        assert_eq!(resolve_integration_access_status(&view, &IntegrationWork::thread(&open_work, &thread, Some(&sandbox)), "github", None, 5), IntegrationAccessOutcome::Denied, "used through a profile");
        // A contact's conversation: Denied, in a place given it.
        assert_eq!(status(&connections, &open_work, &contact), IntegrationAccessOutcome::Denied, "a contact's conversation");
        assert_eq!(status(&[locked.clone()], &open_work, &contact), IntegrationAccessOutcome::Denied, "a contact's conversation, the vault locked");
        // Straddling a sealed wall, both sides given: Denied.
        let straddling = Reaching { own: side(Some(&open), false), root: side(Some(&sealed), true), between: Vec::new() };
        assert_eq!(status(&connections, &straddling, &thread), IntegrationAccessOutcome::Denied, "a sealed-wall straddler");
        // Given only on machines, the thread in a sandbox: Denied.
        let nodes_only = Reaching::work(side(Some(&other), false));
        assert_eq!(status(&connections, &nodes_only, &thread), IntegrationAccessOutcome::Denied, "out of the runtime scope");
        assert_eq!(status(&[locked], &nodes_only, &thread), IntegrationAccessOutcome::Denied, "out of the runtime scope, the vault locked");
        // Switched off: Denied.
        let mut off = connection("github", None);
        off.enabled = false;
        assert_eq!(status(&[off], &open_work, &thread), IntegrationAccessOutcome::Denied, "switched off");
        // Given below every level offered: Denied.
        let mut admin_only = connection("github", None);
        admin_only.capability_tiers = vec![CapabilityTier::Admin];
        assert_eq!(status(&[admin_only], &open_work, &thread), IntegrationAccessOutcome::Denied, "below every offered level");
        // Signed in again: usable, as before.
        let mut fine = profiles[0].clone();
        fine.auth_state = ProfileAuthState::Ok;
        fine.auth_reason = None;
        let fine = [fine];
        let view = IntegrationAccessView { connections: &connections, profiles: &fine, policies: &policies, thread_grants: &[] };
        assert!(matches!(resolve_integration_access_status(&view, &IntegrationWork::thread(&open_work, &thread, Some(&sandbox)), "github", Some(&personal), 5), IntegrationAccessOutcome::Usable(_)));
    }

    #[test]
    fn slugs_and_ids_are_checked() {
        assert_eq!(profile_slug_of("  Mac Studio (home) "), "mac-studio-home");
        assert_eq!(profile_slug_of("Orbix"), "orbix");
        assert!(profile_slug_check("work").is_ok());
        assert!(profile_slug_check("-work").is_err());
        assert!(profile_slug_check("Work").is_err());
        assert_eq!(integration_id_check(" better-stack ").unwrap(), "better-stack");
        assert!(integration_id_check("AWS").is_err());
        assert!(integration_id_check("").is_err());
        assert!(integration_id_check("-x").is_err());
    }

    #[test]
    fn rows_read_back_as_written_and_from_their_least_json() {
        let mut idg = ids();
        let mut row = profile(idg.id(4), "github", CapabilityTier::Admin);
        row.git_config = Some(GitProfileConfig { ssh_key_summary: Some("Ed25519, ends 7Qm4".into()), clone_mode: GitCloneMode::Ssh, ..GitProfileConfig::new(Forge::Github) });
        row.node_id = Some(idg.id(5));
        let json = serde_json::to_value(&row).unwrap();
        assert_eq!(serde_json::from_value::<IntegrationProfileRow>(json).unwrap(), row);
        let least: IntegrationProfileRow = serde_json::from_value(serde_json::json!({
            "id": row.id, "integration_id": "github", "name": "Work", "slug": "work",
            "created_at": 1, "updated_at": 1, "rev": 0, "created_rev": 0,
            "git_config": { "forge": "github", "prs_enabled": null },
        }))
        .unwrap();
        assert_eq!(least.capability_tier, CapabilityTier::Standard);
        assert_eq!(least.auth_state, ProfileAuthState::Ok);
        assert!(least.git_config.unwrap().prs_enabled, "pull requests are on unless said");
        let vault = VaultState::Unlocked { until_ms: Some(7) };
        assert_eq!(serde_json::to_value(vault).unwrap(), serde_json::json!({ "state": "unlocked", "until_ms": 7 }));
        assert_eq!(serde_json::to_value(IntegrationPlace::Home).unwrap(), serde_json::json!({ "kind": "home" }));
    }

    /// Every side of the work must be given it: Home only when every side
    /// is outside projects, the least across projects, and none across a
    /// sealed wall (as `AccessPolicy::audience_allows`).
    #[test]
    fn every_side_of_the_work_must_hold_it_and_a_straddler_holds_none() {
        let mut idg = ids();
        let (open, other, sealed): (ProjectId, ProjectId, ProjectId) = (idg.id(10), idg.id(11), idg.id(12));
        let work_id: IntegrationProfileId = idg.id(13);
        let side = |project: Option<&ProjectId>, sealed: bool| ReachCtx {
            project: project.cloned(),
            compartment: sealed.then(idg_compartment),
            sealed,
            ..ReachCtx::default()
        };
        let policy = |place: IntegrationPlace, tier: CapabilityTier| IntegrationAccessPolicy {
            place,
            integration_id: "aws".into(),
            all_profiles: true,
            max_capability_tier: tier,
            profiles: Vec::new(),
            runtime: RuntimeScope::All,
            updated_at: 1,
            rev: Revision::ZERO,
            created_rev: Revision::ZERO,
        };
        let connections = [connection("aws", None)];
        let profiles = [profile(work_id.clone(), "aws", CapabilityTier::Admin)];
        let policies = [
            policy(IntegrationPlace::Project { project: open.clone() }, CapabilityTier::Admin),
            policy(IntegrationPlace::Project { project: other.clone() }, CapabilityTier::ReadOnly),
            policy(IntegrationPlace::Project { project: sealed.clone() }, CapabilityTier::Admin),
        ];
        let view = IntegrationAccessView { connections: &connections, profiles: &profiles, policies: &policies, thread_grants: &[] };
        let at = |reaching: &Reaching| resolve_integration_access(&view, &IntegrationWork::place(reaching), "aws", Some(&work_id), 5).map(|a| a.capability_tier);

        assert_eq!(at(&Reaching::work(side(Some(&open), false))), Some(CapabilityTier::Admin));
        // A helper in `open` under a root outside projects: `open` alone, not Home.
        let helper = Reaching { own: side(Some(&open), false), root: side(None, false), between: Vec::new() };
        assert_eq!(IntegrationPlace::of_work(&helper), vec![IntegrationPlace::Project { project: open.clone() }]);
        assert_eq!(at(&helper), Some(CapabilityTier::Admin));
        // Across two open projects: the least of the two.
        let across = Reaching { own: side(Some(&open), false), root: side(Some(&other), false), between: Vec::new() };
        assert_eq!(at(&across), Some(CapabilityTier::ReadOnly));
        // Home is given nothing here: work outside projects gets nothing.
        assert_eq!(at(&Reaching::work(side(None, false))), None);
        // An open project's helper under a sealed root holds none, both given.
        let straddling = Reaching { own: side(Some(&open), false), root: side(Some(&sealed), true), between: Vec::new() };
        assert_eq!(at(&straddling), None);
        assert_eq!(at(&Reaching::work(side(Some(&sealed), true))), Some(CapabilityTier::Admin), "named, the sealed project gets it");
    }

    /// A runtime scope holds the place's policy to the nodes, sandboxes and
    /// VMs it names; an Allow once is the asking thread's, in its place.
    #[test]
    fn a_policy_holds_where_its_runtime_lets_it() {
        let mut idg = ids();
        let project: ProjectId = idg.id(20);
        let studio: NodeId = idg.id(21);
        let place = IntegrationPlace::Project { project };
        let connections = [connection("ffmpeg", Some(&studio))];
        let policies = [IntegrationAccessPolicy {
            place: place.clone(),
            integration_id: "ffmpeg".into(),
            all_profiles: true,
            max_capability_tier: CapabilityTier::Standard,
            profiles: Vec::new(),
            runtime: RuntimeScope::Scoped { nodes: crate::NodeScope::Specific { nodes: vec![studio.clone()] }, sandboxes: false, vms: false },
            updated_at: 1,
            rev: Revision::ZERO,
            created_rev: Revision::ZERO,
        }];
        let view = IntegrationAccessView { connections: &connections, profiles: &[], policies: &policies, thread_grants: &[] };
        let reaching = place.work(false);
        let on = |runtime: &EffectiveRuntime| resolve_integration_access(&view, &IntegrationWork { reaching: &reaching, thread: None, runtime: Some(runtime) }, "ffmpeg", None, 5);
        assert!(on(&EffectiveRuntime::Node { node: studio.clone() }).is_some());
        assert!(on(&EffectiveRuntime::Sandbox { provider: "sbx_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap() }).is_none());
        assert!(on(&EffectiveRuntime::Vm { host_node: studio.clone() }).is_none(), "a VM never by its host's say");
        assert!(resolve_integration_access(&view, &IntegrationWork::place(&reaching), "ffmpeg", None, 5).is_some(), "a Settings view asks no runtime");
    }

    /// P2-A: a thread's work on an unknown runtime fails closed. Only a
    /// place scoped everywhere (`RuntimeScope::All`) holds it; a node-only
    /// or sandbox-only place gives it nothing, its Allow once included.
    /// A place's own question (Settings) still asks no runtime.
    #[test]
    fn a_threads_unknown_runtime_holds_only_where_the_place_is_scoped_everywhere() {
        let mut idg = ids();
        let project: ProjectId = idg.id(30);
        let studio: NodeId = idg.id(31);
        let place = IntegrationPlace::Project { project };
        let connections = [connection("ffmpeg", Some(&studio))];
        let thread: Thread = serde_json::from_value(serde_json::json!({
            "id": "thr_01ARZ3NDEKTSV4RRFFQ69G5FA1", "state": "warm", "origin": { "kind": "hub", "why": "replies" }, "rev": 1, "created_rev": 1,
        }))
        .expect("a thread");
        let scoped = |runtime: RuntimeScope| IntegrationAccessPolicy {
            place: place.clone(),
            integration_id: "ffmpeg".into(),
            all_profiles: true,
            max_capability_tier: CapabilityTier::Standard,
            profiles: Vec::new(),
            runtime,
            updated_at: 1,
            rev: Revision::ZERO,
            created_rev: Revision::ZERO,
        };
        let node_only = RuntimeScope::Scoped { nodes: crate::NodeScope::All, sandboxes: false, vms: false };
        let sandbox_only = RuntimeScope::Scoped { nodes: crate::NodeScope::None, sandboxes: true, vms: false };
        let once = IntegrationThreadGrant {
            id: idg.id(32),
            thread: thread.id.clone(),
            place: place.clone(),
            integration_id: "ffmpeg".into(),
            profile: None,
            max_capability_tier: CapabilityTier::ReadOnly,
            expires_at: 100,
            request: None,
            created_at: 1,
            rev: Revision::ZERO,
            created_rev: Revision::ZERO,
        };
        let reaching = place.work(false);
        let unknown = IntegrationWork::thread(&reaching, &thread, None);
        let settings = IntegrationWork::place(&reaching);
        let node = EffectiveRuntime::Node { node: studio.clone() };
        let sandbox = EffectiveRuntime::Sandbox { provider: "sbx_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap() };
        for (name, runtime, want_unknown) in [("all", RuntimeScope::All, true), ("node only", node_only, false), ("sandbox only", sandbox_only, false)] {
            let policies = [scoped(runtime.clone())];
            let view = IntegrationAccessView { connections: &connections, profiles: &[], policies: &policies, thread_grants: &[] };
            assert_eq!(resolve_integration_access(&view, &unknown, "ffmpeg", None, 5).is_some(), want_unknown, "a thread on no known runtime, {name}");
            assert!(resolve_integration_access(&view, &settings, "ffmpeg", None, 5).is_some(), "a Settings view asks no runtime, {name}");
            assert_eq!(unknown.runs_within(&runtime), want_unknown);
            assert!(settings.runs_within(&runtime));
            // Known, the scope decides.
            let on = |at: &EffectiveRuntime| resolve_integration_access(&view, &IntegrationWork::thread(&reaching, &thread, Some(at)), "ffmpeg", None, 5).is_some();
            assert_eq!(on(&node), name != "sandbox only", "on a node, {name}");
            assert_eq!(on(&sandbox), name != "node only", "in a sandbox, {name}");

            // Minor 2: an Allow once holds within the same scope, no further.
            let grants = [once.clone()];
            let view = IntegrationAccessView { connections: &connections, profiles: &[], policies: &policies, thread_grants: &grants };
            let held = |work: &IntegrationWork<'_>| resolve_integration_access(&view, work, "ffmpeg", None, 5).map(|got| got.capability_tier);
            assert_eq!(held(&unknown), want_unknown.then_some(CapabilityTier::Standard), "{name}");
            let in_sandbox = IntegrationWork::thread(&reaching, &thread, Some(&sandbox));
            assert_eq!(held(&in_sandbox).is_some(), name != "node only", "an Allow once in a sandbox, {name}");
        }
        // With no policy the place is scoped everywhere: its Allow once
        // holds wherever the thread runs, known or not.
        let grants = [once];
        let view = IntegrationAccessView { connections: &connections, profiles: &[], policies: &[], thread_grants: &grants };
        let got = resolve_integration_access(&view, &unknown, "ffmpeg", None, 5).expect("Allow once with no policy");
        assert!(matches!(got.via, IntegrationAccessVia::AllowOnce { .. }));
        assert!(resolve_integration_access(&view, &IntegrationWork::thread(&reaching, &thread, Some(&sandbox)), "ffmpeg", None, 5).is_some());
    }

    /// Minor 2: an Allow once for a profile the place's policy does not
    /// name holds within that policy's runtime scope, and no further:
    /// the policy gives the asked profile nothing, so only the Allow once
    /// can be what is used.
    #[test]
    fn an_allow_once_for_a_profile_the_policy_does_not_name_holds_within_its_scope() {
        let mut idg = ids();
        let project: ProjectId = idg.id(40);
        let studio: NodeId = idg.id(41);
        let (named, once): (IntegrationProfileId, IntegrationProfileId) = (idg.id(42), idg.id(43));
        let place = IntegrationPlace::Project { project };
        let connections = [connection("aws", None)];
        let profiles = [profile(named.clone(), "aws", CapabilityTier::Admin), profile(once.clone(), "aws", CapabilityTier::Admin)];
        let thread: Thread = serde_json::from_value(serde_json::json!({
            "id": "thr_01ARZ3NDEKTSV4RRFFQ69G5FA2", "state": "warm", "origin": { "kind": "hub", "why": "replies" }, "rev": 1, "created_rev": 1,
        }))
        .expect("a thread");
        let grants = [IntegrationThreadGrant {
            id: idg.id(44),
            thread: thread.id.clone(),
            place: place.clone(),
            integration_id: "aws".into(),
            profile: Some(once.clone()),
            max_capability_tier: CapabilityTier::ReadOnly,
            expires_at: 100,
            request: None,
            created_at: 1,
            rev: Revision::ZERO,
            created_rev: Revision::ZERO,
        }];
        let reaching = place.work(false);
        let node = EffectiveRuntime::Node { node: studio };
        let sandbox = EffectiveRuntime::Sandbox { provider: "sbx_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap() };
        let sandbox_only = RuntimeScope::Scoped { nodes: crate::NodeScope::None, sandboxes: true, vms: false };
        for (name, runtime) in [("all", RuntimeScope::All), ("sandbox only", sandbox_only)] {
            let policies = [IntegrationAccessPolicy {
                place: place.clone(),
                integration_id: "aws".into(),
                all_profiles: false,
                max_capability_tier: CapabilityTier::ReadOnly,
                profiles: vec![IntegrationProfileGrant { profile: named.clone(), max_capability_tier: CapabilityTier::Standard, from_git_account: None }],
                runtime: runtime.clone(),
                updated_at: 1,
                rev: Revision::ZERO,
                created_rev: Revision::ZERO,
            }];
            let view = IntegrationAccessView { connections: &connections, profiles: &profiles, policies: &policies, thread_grants: &grants };
            let at = |runtime: Option<&EffectiveRuntime>| resolve_integration_access(&view, &IntegrationWork::thread(&reaching, &thread, runtime), "aws", Some(&once), 5);
            let boxed = at(Some(&sandbox)).expect("in a sandbox, inside either scope");
            assert_eq!((boxed.capability_tier, boxed.via), (CapabilityTier::ReadOnly, IntegrationAccessVia::AllowOnce { grant: grants[0].id.clone() }), "{name}");
            assert_eq!(at(Some(&node)).is_some(), name == "all", "on a node, {name}");
            assert_eq!(at(None).is_some(), name == "all", "on no known runtime, {name}");
            // The policy's own profile is never lent to the Allow once.
            assert!(resolve_integration_access(&view, &IntegrationWork::place(&reaching), "aws", Some(&once), 5).is_none(), "{name}");
        }
    }

    /// The owner's proxy say is optional JSON: an older row (none) reads
    /// with none and writes none back.
    #[test]
    fn the_owners_proxy_say_is_optional_json() {
        let mut row = connection("github", None);
        assert!(serde_json::to_value(&row).unwrap().get("proxy_allowed").is_none());
        row.proxy_allowed = Some(false);
        let json = serde_json::to_value(&row).unwrap();
        assert_eq!(json["proxy_allowed"], false);
        assert_eq!(serde_json::from_value::<IntegrationConnectionRow>(json).unwrap(), row);
        let update: IntegrationUpdate = serde_json::from_value(serde_json::json!({ "connection": row.id })).unwrap();
        assert_eq!(update.proxy_allowed, None);
        assert_eq!(serde_json::to_value(IntegrationConnectionField::ProxyAllowed).unwrap(), "proxy_allowed");
    }

    #[test]
    fn a_legacy_connection_with_routes_reads_and_writes_without_them() {
        // Built-in routing is gone (ask_01MAEVZ66A72XBWT3GDZJCTFD4): a row
        // kept before still carries `routes`, read past and never written.
        let row = connection("stripe-link", None);
        let mut legacy = serde_json::to_value(&row).unwrap();
        legacy["routes"] = serde_json::json!([{ "scope": { "kind": "role", "role": "rol_01ARZ3NDEKTSV4RRFFQ69G5FA1" }, "profile": "ipr_01ARZ3NDEKTSV4RRFFQ69G5FA1", "payment_method_id": "csmrpd_1", "defaults": { "repo": "a/b" }, "updated_at": 1 }]);
        let read: IntegrationConnectionRow = serde_json::from_value(legacy).expect("legacy routes read past");
        assert_eq!(read, row);
        assert!(serde_json::to_value(&read).unwrap().get("routes").is_none(), "never written again");
    }

    #[test]
    fn a_profiles_values_are_plain_lines_under_input_names() {
        let fields = |pairs: &[(&str, &str)]| pairs.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect::<BTreeMap<_, _>>();
        assert_eq!(profile_field_check(&fields(&[("site", "https://wp.example.com"), ("user_name", "bob")])), Ok(()));
        for bad in ["a\rb", "a\nb", "a\tb", "a\u{7f}b", "a\u{0}b", "\u{1b}[0m"] {
            assert!(profile_field_check(&fields(&[("user", bad)])).unwrap_err().contains("control character"), "{bad:?}");
        }
        for key in ["User", "1user", "user-name", ""] {
            assert!(profile_field_check(&fields(&[(key, "x")])).is_err(), "{key:?}");
        }
        assert!(profile_field_check(&fields(&[("user", &"x".repeat(PROFILE_FIELD_MOST + 1))])).is_err());
        let many: BTreeMap<String, String> = (0..=PROFILE_FIELDS_MOST).map(|i| (format!("f{i}"), "x".to_owned())).collect();
        assert!(profile_field_check(&many).is_err());
        assert_eq!(profile_provider_check("site"), Ok(()));
        for bad in ["", "Site", "1site", "si te", &"s".repeat(PROFILE_PROVIDER_MOST + 1)] {
            assert!(profile_provider_check(bad).is_err(), "{bad:?}");
        }
        // A row from before them reads, and says nothing of them.
        let row = profile(ids().id(4), "wp-cli", CapabilityTier::Standard);
        let wire = serde_json::to_value(&row).unwrap();
        assert!(wire.get("fields").is_none() && wire.get("provider").is_none());
        assert_eq!(serde_json::from_value::<IntegrationProfileRow>(wire).unwrap(), row);
    }

    #[test]
    fn offered_tiers_are_kept_in_order_and_never_escalated() {
        use CapabilityTier::{Admin, ReadOnly, Standard};
        assert_eq!(offered_tiers_normalize(&[Admin, ReadOnly, Admin, Standard]), vec![ReadOnly, Standard, Admin]);
        assert_eq!(offered_tiers_normalize(&[]), Vec::<CapabilityTier>::new());
        // None offered: any level, as before.
        for tier in [ReadOnly, Standard, Admin] {
            assert!(tier_offered(&[], tier));
            assert_eq!(clamp_to_offered(&[], tier), Some(tier));
        }
        assert!(tier_offered(&[ReadOnly], ReadOnly) && !tier_offered(&[ReadOnly], Standard) && !tier_offered(&[Standard], ReadOnly));
        // Held downward, never up.
        assert_eq!(clamp_to_offered(&[ReadOnly], Standard), Some(ReadOnly));
        assert_eq!(clamp_to_offered(&[ReadOnly], Admin), Some(ReadOnly));
        assert_eq!(clamp_to_offered(&[Standard], ReadOnly), None);
        assert_eq!(clamp_to_offered(&[Standard], Admin), Some(Standard));
        assert_eq!(clamp_to_offered(&[ReadOnly, Admin], Standard), Some(ReadOnly));
        assert_eq!(clamp_to_offered(&[ReadOnly, Standard, Admin], Standard), Some(Standard));
        assert_eq!(format_offered_tiers(&[Admin, ReadOnly, Standard]), "read_only, standard, admin");
        assert_eq!(format_offered_tiers(&[]), "");
    }

    #[test]
    fn the_highest_offered_tier_is_the_most_offered_and_standard_when_none() {
        use CapabilityTier::{Admin, ReadOnly, Standard};
        assert_eq!(highest_offered_tier(&[]), Standard);
        assert_eq!(highest_offered_tier(&[ReadOnly]), ReadOnly);
        assert_eq!(highest_offered_tier(&[Standard]), Standard);
        assert_eq!(highest_offered_tier(&[ReadOnly, Standard]), Standard);
        assert_eq!(highest_offered_tier(&[ReadOnly, Admin]), Admin);
        assert_eq!(highest_offered_tier(&[ReadOnly, Standard, Admin]), Admin);
        assert_eq!(highest_offered_tier(&[Admin, ReadOnly]), Admin, "order does not matter");
        // A kept row that names no level still reads as standard, never the highest.
        assert_eq!(CapabilityTier::default(), Standard);
    }

    #[test]
    fn a_connections_offered_tiers_are_optional_json() {
        let mut row = connection("shopify", None);
        assert!(serde_json::to_value(&row).unwrap().get("capability_tiers").is_none());
        let mut wire = serde_json::to_value(&row).unwrap();
        wire["capability_tiers"] = serde_json::Value::Null;
        assert_eq!(serde_json::from_value::<IntegrationConnectionRow>(wire).unwrap(), row);
        row.capability_tiers = vec![CapabilityTier::ReadOnly];
        let wire = serde_json::to_value(&row).unwrap();
        assert_eq!(wire["capability_tiers"], serde_json::json!(["read_only"]));
        assert_eq!(serde_json::from_value::<IntegrationConnectionRow>(wire).unwrap(), row);
        let connect: IntegrationConnect = serde_json::from_value(serde_json::json!({ "integration_id": "shopify" })).unwrap();
        assert!(connect.capability_tiers.is_empty());
        let connect: IntegrationConnect = serde_json::from_value(serde_json::json!({ "integration_id": "shopify", "capability_tiers": null })).unwrap();
        assert!(connect.capability_tiers.is_empty());
    }

    #[test]
    fn resolved_access_is_held_to_the_offered_tiers_and_fails_closed() {
        let mut idg = ids();
        let project: ProjectId = idg.id(2);
        let place = IntegrationPlace::Project { project };
        let work: IntegrationProfileId = idg.id(3);
        let policy = |tier: CapabilityTier| IntegrationAccessPolicy {
            place: place.clone(),
            integration_id: "shopify".into(),
            all_profiles: true,
            max_capability_tier: tier,
            profiles: Vec::new(),
            runtime: RuntimeScope::All,
            updated_at: 1,
            rev: Revision::ZERO,
            created_rev: Revision::ZERO,
        };
        let resolve = |offered: &[CapabilityTier], own: CapabilityTier, given: CapabilityTier| {
            let mut conn = connection("shopify", None);
            conn.capability_tiers = offered.to_vec();
            let connections = [conn];
            let profiles = [profile(work.clone(), "shopify", own)];
            let policies = [policy(given)];
            let view = IntegrationAccessView { connections: &connections, profiles: &profiles, policies: &policies, thread_grants: &[] };
            let reaching = place.work(false);
            resolve_integration_access(&view, &IntegrationWork::place(&reaching), "shopify", Some(&work), 5).map(|a| a.capability_tier)
        };
        use CapabilityTier::{Admin, ReadOnly, Standard};
        // A legacy standard grant on a read-only-only integration is held to read-only.
        assert_eq!(resolve(&[ReadOnly], Standard, Standard), Some(ReadOnly));
        assert_eq!(resolve(&[ReadOnly], Admin, Admin), Some(ReadOnly));
        // A read-only grant on a standard-only integration is nothing.
        assert_eq!(resolve(&[Standard], Standard, ReadOnly), None);
        assert_eq!(resolve(&[Standard], ReadOnly, Admin), None);
        // Held to a gap's lower side, never lifted.
        assert_eq!(resolve(&[ReadOnly, Admin], Admin, Standard), Some(ReadOnly));
        // None kept: as before.
        assert_eq!(resolve(&[], Standard, Admin), Some(Standard));
        assert_eq!(resolve(&[ReadOnly, Standard, Admin], Admin, Admin), Some(Admin));
    }

    fn idg_compartment() -> crate::CompartmentId {
        "cmp_01ARZ3NDEKTSV4RRFFQ69G5F09".parse().unwrap()
    }
}
