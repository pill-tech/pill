//! Agent-side wire types: harness identity, run requests, streaming events, tool calls.

use serde::{Deserialize, Serialize};

/// The wire prefix of an agent added from the ACP registry: its harness
/// slug is `acp.<registry id>` (`acp.kimi`), kept apart from the built-in
/// slugs (the registry also lists agents Zeron drives itself, `cursor`,
/// `devin`, …) and safe as a directory name on every platform.
pub const REGISTRY_SLUG_PREFIX: &str = "acp.";

/// An agent added from the ACP registry, by its interned slug
/// (`acp.<registry id>`). Interned so [`HarnessId`] stays `Copy` and its
/// slug `&'static`: the set is bounded by what a device has ever added or
/// been asked about (the registry lists tens of agents), so the leak is too.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RegistryAgent(&'static str);

impl RegistryAgent {
    /// The agent for a registry id (`kimi`), or `None` for one that isn't
    /// a registry id (the registry's ids are lowercase letters, digits, `-`,
    /// `_` and `.`, at most 64 long).
    pub fn new(registry_id: &str) -> Option<Self> {
        let valid = !registry_id.is_empty()
            && registry_id.len() <= 64
            && registry_id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_' | b'.'))
            && registry_id.as_bytes()[0].is_ascii_alphanumeric();
        valid.then(|| Self(intern(&format!("{REGISTRY_SLUG_PREFIX}{registry_id}"))))
    }

    /// From a harness slug (`acp.kimi`).
    pub fn from_slug(slug: &str) -> Option<Self> {
        Self::new(slug.strip_prefix(REGISTRY_SLUG_PREFIX)?)
    }

    /// The registry's own id (`kimi`).
    pub fn registry_id(self) -> &'static str {
        &self.0[REGISTRY_SLUG_PREFIX.len()..]
    }

    /// The harness slug (`acp.kimi`).
    pub fn slug(self) -> &'static str {
        self.0
    }
}

impl std::fmt::Debug for RegistryAgent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

fn intern(slug: &str) -> &'static str {
    use std::collections::HashSet;
    use std::sync::{Mutex, OnceLock};
    static SLUGS: OnceLock<Mutex<HashSet<&'static str>>> = OnceLock::new();
    let mut slugs = SLUGS
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if let Some(known) = slugs.get(slug) {
        return known;
    }
    let leaked: &'static str = Box::leak(slug.to_owned().into_boxed_str());
    slugs.insert(leaked);
    leaked
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HarnessId {
    ClaudeCode,
    Codex,
    /// OpenAI's Codex Security (`@openai/codex-security`): Codex's
    /// `app-server` with the bundled security plugin and workbench MCP, plus
    /// its hosted `scan --host` pipeline. Runs OpenAI/Codex models over the
    /// Responses API alone, never on an Antigravity or Gemini account or
    /// model, and never a bare system job.
    CodexSecurity,
    Cursor,
    /// Cognition's Devin agent, driven over ACP (`devin acp`).
    Devin,
    /// xAI's Grok Build agent, driven over ACP (`grok agent stdio`).
    Grok,
    /// Nous Research's Hermes Agent, driven over ACP (`hermes acp`).
    Hermes,
    /// Vercel fx, driven by its native ACP server.
    Fx,
    /// The Pi coding agent (pi.dev), driven over its native JSONL RPC protocol.
    Pi,
    /// SST's opencode agent, driven natively over its own HTTP/SSE server
    /// protocol (`opencode serve` — the same wire the opencode desktop app
    /// speaks).
    Opencode,
    /// google's antigravity agent over acp (`agy_acp_server`, installed from
    /// its pinned release archive).
    Antigravity,
    /// Meta's Muse Code agent, driven natively over the Muse Session Protocol
    /// (MSP: `muse` speaking JSON-RPC on stdio).
    Muse,
    /// Test harness; never shown in production pickers.
    Mock,
    /// An agent added from the ACP registry (`acp.<registry id>`), driven by
    /// the generic ACP harness from its registry entry: every registry
    /// agent goes through this one path.
    Registry(RegistryAgent),
}

impl Serialize for HarnessId {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for HarnessId {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let slug = std::borrow::Cow::<'de, str>::deserialize(deserializer)?;
        HarnessId::from_slug(&slug).ok_or_else(|| {
            serde::de::Error::unknown_variant(
                &slug,
                &[
                    "claude-code",
                    "codex",
                    "codex-security",
                    "cursor",
                    "devin",
                    "grok",
                    "hermes",
                    "fx",
                    "pi",
                    "opencode",
                    "antigravity",
                    "muse",
                    "mock",
                    "acp.<registry id>",
                ],
            )
        })
    }
}

impl HarnessId {
    /// Every built-in harness, in declaration order (a registry agent is
    /// one a device added: the engine's registry lists those).
    pub const ALL: [HarnessId; 13] = [
        HarnessId::ClaudeCode,
        HarnessId::Codex,
        HarnessId::CodexSecurity,
        HarnessId::Cursor,
        HarnessId::Devin,
        HarnessId::Grok,
        HarnessId::Hermes,
        HarnessId::Fx,
        HarnessId::Pi,
        HarnessId::Opencode,
        HarnessId::Antigravity,
        HarnessId::Muse,
        HarnessId::Mock,
    ];

    /// The wire slug (`claude-code`, `codex`, ...) — what serde writes.
    pub fn as_str(self) -> &'static str {
        match self {
            HarnessId::ClaudeCode => "claude-code",
            HarnessId::Codex => "codex",
            HarnessId::CodexSecurity => "codex-security",
            HarnessId::Cursor => "cursor",
            HarnessId::Devin => "devin",
            HarnessId::Grok => "grok",
            HarnessId::Hermes => "hermes",
            HarnessId::Fx => "fx",
            HarnessId::Pi => "pi",
            HarnessId::Opencode => "opencode",
            HarnessId::Antigravity => "antigravity",
            HarnessId::Muse => "muse",
            HarnessId::Mock => "mock",
            HarnessId::Registry(agent) => agent.slug(),
        }
    }

    /// Inverse of [`Self::as_str`]; `None` for a slug this build does not know.
    pub fn from_slug(slug: &str) -> Option<HarnessId> {
        if let Some(agent) = RegistryAgent::from_slug(slug) {
            return Some(HarnessId::Registry(agent));
        }
        Self::ALL.into_iter().find(|id| id.as_str() == slug)
    }

    /// Whether this harness runs on Codex's `app-server` engine and its
    /// ChatGPT sign-in: Codex, and Codex Security (Codex with the security
    /// plugin). Both take Codex's native skill input, usage windows and
    /// efforts (up to `ultra` and `persistent` where the model offers them).
    pub fn codex_engine(self) -> bool {
        matches!(self, HarnessId::Codex | HarnessId::CodexSecurity)
    }

    /// The registry agent this is, if it is one.
    pub fn registry(self) -> Option<RegistryAgent> {
        match self {
            HarnessId::Registry(agent) => Some(agent),
            _ => None,
        }
    }
}

#[cfg(test)]
mod registry_slug_tests {
    use super::*;

    #[test]
    fn registry_agents_round_trip_as_namespaced_slugs() {
        let id = HarnessId::from_slug("acp.kimi").expect("a registry slug");
        assert_eq!(id.as_str(), "acp.kimi");
        assert_eq!(id.registry().map(RegistryAgent::registry_id), Some("kimi"));
        assert_eq!(serde_json::to_value(id).unwrap(), serde_json::json!("acp.kimi"));
        let back: HarnessId = serde_json::from_value(serde_json::json!("acp.kimi")).unwrap();
        assert_eq!(back, id);
        // Interned: the same slug is the same id, whichever way it came.
        assert_eq!(RegistryAgent::new("kimi").map(HarnessId::Registry), Some(id));
        // A built-in's slug stays the built-in, never a registry agent.
        assert_eq!(HarnessId::from_slug("cursor"), Some(HarnessId::Cursor));
        let cursor: HarnessId = serde_json::from_value(serde_json::json!("claude-code")).unwrap();
        assert_eq!(cursor, HarnessId::ClaudeCode);
        // Not a registry id: refused, as an unknown slug always was.
        for bad in ["acp.", "acp.Kimi", "acp.../x", "acp.-x", "kimi", "acp.a/b"] {
            assert_eq!(HarnessId::from_slug(bad), None, "{bad}");
        }
        assert!(serde_json::from_value::<HarnessId>(serde_json::json!("nope")).is_err());
    }

    #[test]
    fn codex_security_is_a_built_in_by_its_own_slug() {
        let id = HarnessId::from_slug("codex-security").expect("a built-in slug");
        assert_eq!(id, HarnessId::CodexSecurity);
        assert_eq!(id.as_str(), "codex-security");
        assert!(HarnessId::ALL.contains(&HarnessId::CodexSecurity));
        assert_eq!(id.registry(), None);
        assert_eq!(serde_json::to_value(id).unwrap(), serde_json::json!("codex-security"));
        let back: HarnessId = serde_json::from_value(serde_json::json!("codex-security")).unwrap();
        assert_eq!(back, HarnessId::CodexSecurity);
        // Never Codex itself, nor Codex by another name.
        assert_ne!(HarnessId::from_slug("codex"), Some(HarnessId::CodexSecurity));
        assert!(HarnessId::CodexSecurity.codex_engine() && HarnessId::Codex.codex_engine());
        assert!(!HarnessId::ClaudeCode.codex_engine() && !HarnessId::Antigravity.codex_engine());
        // Every built-in's slug is its own.
        for h in HarnessId::ALL {
            assert_eq!(HarnessId::from_slug(h.as_str()), Some(h), "{h:?}");
        }
    }
}

/// Durable user preference for one agent's independently-installed CLI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HarnessUpdatePolicy {
    /// Check and surface an update, but never mutate the installation without
    /// an explicit action.
    #[default]
    Notify,
    /// Apply a discovered update after the harness execution gate becomes idle.
    AutoWhenIdle,
    /// Do not probe or update this harness.
    Off,
}

/// Best-effort classification of the installation that owns an agent CLI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HarnessInstallSource {
    Npm,
    Homebrew,
    Cargo,
    Vendor,
    ManagedByZeron,
    #[default]
    Unknown,
}

/// The externally visible harness-update state machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HarnessUpdatePhase {
    Dormant,
    Checking,
    Current,
    Available,
    WaitingForIdle,
    Preparing,
    Downloading,
    Installing,
    Verifying,
    Updated,
    ManualActionRequired,
    Failed,
}

/// Real provider progress only. An absent value means the UI must render an
/// indeterminate activity indicator rather than inventing a percentage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HarnessUpdateProgress {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completed_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HarnessUpdateFailure {
    pub message: String,
    #[serde(default)]
    pub retryable: bool,
    /// What failed: looking for a release, or installing one. An engine that
    /// predates the field only ever reported failed checks.
    #[serde(default)]
    pub kind: HarnessUpdateFailureKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HarnessUpdateFailureKind {
    /// The version probe or release lookup failed; checking again retries.
    #[default]
    Check,
    /// The updater or its verification failed; the release is still known,
    /// so the update itself can be retried.
    Install,
}

/// One row in the device-local harness-update stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HarnessUpdateStatus {
    pub harness: HarnessId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installed_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latest_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
    #[serde(default)]
    pub source: HarnessInstallSource,
    #[serde(default)]
    pub policy: HarnessUpdatePolicy,
    pub phase: HarnessUpdatePhase,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<HarnessUpdateProgress>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<HarnessUpdateFailure>,
    /// Whether this device can safely apply the update without guessing which
    /// package manager owns the installation. Older engines omit this field,
    /// so clients must default to the conservative read-only behavior.
    #[serde(default)]
    pub can_apply: bool,
    /// Provider command shown when mutation cannot be safely automated.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manual_command: Option<String>,
    /// During `WaitingForIdle`, why this update has to wait for running chats,
    /// in words for the person. Absent from older engines.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wait_reason: Option<String>,
    /// The installed release is known not to work with (or isn't supported
    /// by) this engine's zeron.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compatibility: Option<HarnessCompatibility>,
    /// A newer release exists, but zeron won't install it: it is known not
    /// to work. Such a release is never reported as available.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held_back: Option<HarnessCompatibility>,
}

/// How well a CLI release works with this zeron (see the engine's
/// compatibility policy).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HarnessCompatibilityStatus {
    Supported,
    /// Outside the releases this zeron was built and tested against.
    Unsupported,
    /// Known not to work with this zeron.
    Broken,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HarnessCompatibility {
    pub status: HarnessCompatibilityStatus,
    /// The release this is about.
    pub version: String,
    /// One line for the user, naming the release to use instead when known.
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recommended_version: Option<String>,
}

impl HarnessUpdateStatus {
    /// Home notices describe discovered releases or an update in progress.
    /// Manual checks remain available in Settings without implying that a
    /// newer release exists.
    pub fn show_update_notice(&self) -> bool {
        matches!(
            self.phase,
            HarnessUpdatePhase::Available
                | HarnessUpdatePhase::WaitingForIdle
                | HarnessUpdatePhase::Preparing
                | HarnessUpdatePhase::Downloading
                | HarnessUpdatePhase::Installing
                | HarnessUpdatePhase::Verifying
                | HarnessUpdatePhase::Updated
                | HarnessUpdatePhase::Failed
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReasoningLevel {
    Minimal,
    Low,
    Medium,
    High,
    XHigh,
    Max,
    Ultra,
    /// The open-ended tier above `ultra` (gpt-6.3-astra and newer Codex
    /// models): the model keeps reasoning until it is done.
    #[serde(rename = "persistent")]
    Persistent,
    /// xhigh + harness-specific setting.
    Ultracode,
    /// Prompt-prefix driven (Claude).
    Ultrathink,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SandboxLevel {
    ReadOnly,
    WorkspaceWrite,
    DangerFullAccess,
}

/// How much an agent may do before it has to ask. Each harness maps the
/// mode onto its own approval policy and sandbox; it lists the modes it can
/// honor (`Harness::access_modes`), and the composer offers only
/// those. Whatever a run must still ask reaches the person as a question.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AccessMode {
    /// Ask before commands and file changes.
    Supervised,
    /// Apply file changes without asking; ask before anything else.
    AutoAcceptEdits,
    /// The agent's own auto mode: its reviewer (Claude Code's classifier,
    /// Codex's auto-review) approves safe actions and blocks risky ones;
    /// what it escalates is asked. Only agents that have one list it.
    Auto,
    /// Run commands and change files without asking. Every run before modes
    /// existed ran this way, so it is the default.
    #[default]
    FullAccess,
}

impl AccessMode {
    /// The modes every permission-aware agent honors, least to most
    /// trusting (the picker's order). [`AccessMode::Auto`] is offered only
    /// by agents with an auto mode of their own ([`AccessMode::WITH_AUTO`]).
    pub const ALL: [AccessMode; 3] = [
        AccessMode::Supervised,
        AccessMode::AutoAcceptEdits,
        AccessMode::FullAccess,
    ];

    /// [`AccessMode::ALL`] with the agent's own auto mode, in order.
    pub const WITH_AUTO: [AccessMode; 4] = [
        AccessMode::Supervised,
        AccessMode::AutoAcceptEdits,
        AccessMode::Auto,
        AccessMode::FullAccess,
    ];

    pub fn is_full_access(&self) -> bool {
        *self == AccessMode::FullAccess
    }

    /// Resolve the requested mode against an agent's capabilities. Auto
    /// falls back only to a stricter offered mode; None means the run must
    /// be refused. Other unsupported modes retain their legacy fallback.
    pub fn honored_by(self, modes: &[AccessMode]) -> Option<AccessMode> {
        if modes.contains(&self) {
            return Some(self);
        }
        if self == AccessMode::Auto {
            return [AccessMode::AutoAcceptEdits, AccessMode::Supervised]
                .into_iter()
                .find(|mode| modes.contains(mode));
        }
        Some(AccessMode::FullAccess)
    }

    pub fn label(self) -> &'static str {
        match self {
            AccessMode::Supervised => "Supervised",
            AccessMode::AutoAcceptEdits => "Auto-accept edits",
            AccessMode::Auto => "Auto",
            AccessMode::FullAccess => "Full access",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            AccessMode::Supervised => "Ask before commands and file changes.",
            AccessMode::AutoAcceptEdits => "Apply edits, ask before other actions.",
            AccessMode::Auto => "The agent's reviewer approves safe actions; risky ones ask.",
            AccessMode::FullAccess => "Run commands and edits without asking.",
        }
    }
}

impl SandboxLevel {
    /// Every level, least to most trusting.
    pub const ALL: [SandboxLevel; 3] = [
        SandboxLevel::ReadOnly,
        SandboxLevel::WorkspaceWrite,
        SandboxLevel::DangerFullAccess,
    ];

    pub fn label(self) -> &'static str {
        match self {
            SandboxLevel::ReadOnly => "read-only",
            SandboxLevel::WorkspaceWrite => "workspace-write",
            SandboxLevel::DangerFullAccess => "danger-full-access",
        }
    }
}

/// What an agent-made chat may run with: `sandbox` and `access` no more
/// trusting than its creator's (`ceiling`), and whether either was lowered.
/// A chat created through Zeron's MCP never gets more access than the chat
/// that created it.
pub fn cap_access(
    (sandbox, access): (SandboxLevel, AccessMode),
    (max_sandbox, max_access): (SandboxLevel, AccessMode),
) -> (SandboxLevel, AccessMode, bool) {
    fn rank<T: PartialEq>(all: &[T], x: &T) -> usize {
        all.iter().position(|y| y == x).unwrap_or(0)
    }
    let sandbox_over = rank(&SandboxLevel::ALL, &sandbox) > rank(&SandboxLevel::ALL, &max_sandbox);
    // (Ranked among every mode: one missing from the list would rank as the
    // least trusting, and slip under any ceiling.)
    let access_over =
        rank(&AccessMode::WITH_AUTO, &access) > rank(&AccessMode::WITH_AUTO, &max_access);
    (
        if sandbox_over { max_sandbox } else { sandbox },
        if access_over { max_access } else { access },
        sandbox_over || access_over,
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SteeringMode {
    /// Steer delivered at the next step boundary within the live turn.
    StepBoundary,
    /// Steer delivered only between turns.
    TurnBoundary,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Model {
    pub id: String,
    pub label: String,
    /// Short tagline rendered under the name in the model picker (11px muted),
    /// mirroring the Electron app's `ModelInfo.description`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Where the model is served from, for a harness that reaches models
    /// through several providers (Pi signed in to both Codex and OpenCode
    /// can list the same model twice). `None` for a harness with one source.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<ModelProvider>,
    #[serde(default)]
    pub reasoning_levels: Vec<ReasoningLevel>,
    #[serde(default)]
    pub options: Vec<ModelOption>,
    /// The harness's own default: what a chat that names no model runs. A
    /// catalog lists its rows best-first, so the default need not lead it;
    /// clients pick the marked row and fall back to the first row when none
    /// is marked (catalogs from older engines mark none).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub default: bool,
}

/// A model's provider: its stable id as the harness names it (`openai-codex`,
/// `opencode`) and its name as people say it (`Codex`, `OpenCode`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelProvider {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelOption {
    pub id: String,
    pub label: String,
    pub choices: Vec<ModelOptionChoice>,
    pub default_choice: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelOptionChoice {
    pub id: String,
    pub label: String,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunRequest {
    /// The message's own words. What the host puts before them rides in
    /// [`Self::prompt_prefix`]: read both ([`Self::combined_prompt`])
    /// wherever the whole text is meant.
    pub prompt: String,
    /// What the host says before the message (its instructions, who sent
    /// it), kept apart so a driver whose API takes several text blocks can
    /// send the message's words as a block of their own. Part of what the
    /// model is told: whoever does not take it apart sends
    /// [`Self::combined_prompt`]. Additive + serde-defaulted: absent, the
    /// prompt is the whole text, as it always was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_prefix: Option<String>,
    /// The harness picked at send time. Rides the command plane so
    /// claim-on-first-command (chat row still in flight on the registry
    /// channel) dispatches — and records — the picked harness instead of the
    /// engine default. Additive + serde-defaulted for wire compat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harness: Option<HarnessId>,
    pub model: Option<String>,
    pub reasoning: Option<ReasoningLevel>,
    /// Harness-specific option selections (option id -> choice id), JSON round-tripped.
    #[serde(default)]
    pub model_options: serde_json::Map<String, serde_json::Value>,
    pub cwd: String,
    pub sandbox: SandboxLevel,
    #[serde(default)]
    pub auto_approve: bool,
    /// What the agent may do without asking (see [`AccessMode`]). Additive +
    /// serde-defaulted: a request from a client predating modes runs with
    /// full access, as every run did then.
    #[serde(default, skip_serializing_if = "AccessMode::is_full_access")]
    pub access: AccessMode,
    /// Plan mode: the agent explores and proposes a plan instead of
    /// changing anything. Honored by harnesses that advertise it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub plan: bool,
    /// Harness-native session id to resume, if any.
    pub resume: Option<String>,
    /// Absolute paths of image attachments already staged on the run device
    /// (composer uploads: UploadChunk/UploadCommit → durable path). The same
    /// paths also ride the prompt text as `Attached images (local files …)`
    /// refs (zeron's `withAttachments` transport — that's what persists in the
    /// doc); this field additionally lets a harness inline the bytes as image
    /// content blocks. Additive + serde-defaulted for wire compat.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<String>,
    /// Host-side isolated-worktree creation (see [`WorktreeSpec`]): when set,
    /// the HOST materializes the worktree at command-drain time and runs there
    /// instead of `cwd`. Additive + serde-defaulted for wire compat — an old
    /// host ignores it and runs in `cwd` (the repo's main checkout).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<WorktreeSpec>,
    /// Zeron's own MCP server, injected by the HOST engine as it starts the
    /// run: the `zeron mcp` subcommand of this same binary, pointed at the
    /// engine's loopback IPC and stamped with the originating chat so the
    /// agent can spawn, read, and message side chats. Additive +
    /// serde-defaulted — an old host leaves it unset and the agent simply has
    /// no Zeron tools; title runs never carry it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mcp: Option<McpServer>,
    /// Native MCP servers from the host's plugins (those `on` with `native`
    /// allowed and an `mcp` entry), each run from the plugin's verified
    /// snapshot. Drivers add them next to [`Self::mcp`]; a driver that can
    /// take only one server skips them. Stamped by the HOST engine for local
    /// runs, like `mcp`: a host must replace whatever a sender put here, never
    /// run it. Additive + serde-defaulted for wire compat.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extra_mcp: Vec<McpServer>,
    /// Host-resolved environment for the spawned agent process (credential
    /// broker secrets on a Cloud device: `CODEX_HOME`, `GH_TOKEN`,
    /// `ANTHROPIC_API_KEY`, …). Filled by the HOST right before the request
    /// reaches the harness; every driver applies it to the child it spawns.
    /// `serde(skip)` in BOTH directions: secrets must never ride the command
    /// plane, the session doc, the run journal, or a log line — and a remote
    /// sender can never inject environment into a host's agents.
    #[serde(skip)]
    pub env: std::collections::BTreeMap<String, String>,
    /// Bare one-shot mode for a host's system jobs (a name, a summary, a
    /// cleanup): when `Some(system)`, the driver runs the model with
    /// `system` as its real system prompt and nothing else: no tools of any
    /// kind (built-in, shell, file, web, subagents), no MCP servers (the
    /// user's configured ones included), no skills, plugins or project
    /// docs, no permission prompt answered with yes, and no session written
    /// to disk. Host-only like [`Self::env`]: `serde(skip)` both ways, so a
    /// remote sender can neither set it nor read it.
    #[serde(skip)]
    pub bare_system_prompt: Option<String>,
}

/// What stands between a [`RunRequest::prompt_prefix`] and its prompt in the
/// text they make together.
pub const PROMPT_PREFIX_JOIN: &str = "\n\n";

/// `prompt` with `prefix` before it, a blank line between: the one text a
/// prompt and its prefix stand for. No prefix, or an empty one: `prompt`.
pub fn combine_prompt<'a>(prefix: Option<&str>, prompt: &'a str) -> std::borrow::Cow<'a, str> {
    match prefix.filter(|prefix| !prefix.is_empty()) {
        Some(prefix) => format!("{prefix}{PROMPT_PREFIX_JOIN}{prompt}").into(),
        None => prompt.into(),
    }
}

/// [`combine_prompt`] undone: `whole` as what stands before `words` and
/// `words`, where it ends with them after a prefix. `None` where it does
/// not, so a split never changes a byte of the text.
pub fn split_prompt<'a>(whole: &'a str, words: &str) -> Option<(&'a str, &'a str)> {
    let at = whole.strip_suffix(words)?.len();
    let prefix = whole[..at].strip_suffix(PROMPT_PREFIX_JOIN)?;
    (!prefix.is_empty()).then_some((prefix, &whole[at..]))
}

impl RunRequest {
    /// The whole text this run is asked: [`Self::prompt_prefix`], then
    /// [`Self::prompt`] ([`combine_prompt`]).
    pub fn combined_prompt(&self) -> std::borrow::Cow<'_, str> {
        combine_prompt(self.prompt_prefix.as_deref(), &self.prompt)
    }
}

/// Hand-written so a `{:?}` can never print a credential: `env` shows its
/// keys only. Destructured without `..`, so a new field fails to compile
/// until it is listed here.
impl std::fmt::Debug for RunRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let RunRequest {
            prompt,
            prompt_prefix,
            harness,
            model,
            reasoning,
            model_options,
            cwd,
            sandbox,
            auto_approve,
            access,
            plan,
            resume,
            attachments,
            worktree,
            mcp,
            env,
            extra_mcp,
            bare_system_prompt,
        } = self;
        f.debug_struct("RunRequest")
            .field("prompt", prompt)
            .field("prompt_prefix", prompt_prefix)
            .field("harness", harness)
            .field("model", model)
            .field("reasoning", reasoning)
            .field("model_options", model_options)
            .field("cwd", cwd)
            .field("sandbox", sandbox)
            .field("auto_approve", auto_approve)
            .field("access", access)
            .field("plan", plan)
            .field("resume", resume)
            .field("attachments", attachments)
            .field("worktree", worktree)
            .field("mcp", mcp)
            .field("extra_mcp", extra_mcp)
            .field("env", &env.keys().collect::<Vec<_>>())
            .field("bare_system_prompt", &bare_system_prompt.as_ref().map(|s| s.len()))
            .finish()
    }
}

/// An MCP server the harness should add to the agent's session, on top of
/// whatever the user configured. Each driver spells it in its own dialect
/// (Claude `--mcp-config`, ACP `session/new` `mcpServers`, Codex
/// `mcp_servers.*` config overrides).
///
/// A stdio server (the default) is a `command` to start. One with a `url`
/// is reached over Streamable HTTP instead, sending `headers` with every
/// request ([`McpServer::is_http`]): only a driver that speaks HTTP MCP is
/// given one (Claude Code's `"type": "http"`, Codex's `url`, OpenCode's
/// `"type": "remote"`, Pi's bridge), and its `command`, `args` and `env` are
/// never sent to the CLI. `env` still rides along in memory as the host's
/// marks for the driver ([`McpServer::waits_on_background`], the
/// pre-approval mark, Pi's eager tools).
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpServer {
    pub name: String,
    #[serde(default)]
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: std::collections::BTreeMap<String, String>,
    /// Where an HTTP server is reached; `None` for a stdio server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// Sent with every request to an HTTP server (a bearer token): secret,
    /// as `env` is.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub headers: std::collections::BTreeMap<String, String>,
    /// Whether every tool of this server may be called while another of its
    /// calls is still running. A driver whose CLI runs a server's calls one
    /// at a time unless told otherwise passes it on (Codex's
    /// `mcp_servers.<name>.supports_parallel_tool_calls`). Only the host sets
    /// it, and only for a server it knows to be safe; `false` leaves the CLI
    /// its own default.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub supports_parallel_tool_calls: bool,
}

/// Hand-written like [`RunRequest`]'s, so a `{:?}` (of a server, or of a
/// request carrying it in `mcp`/`extra_mcp`) can never print a credential
/// such as `PILL_TOOLS_KEY` or a bearer token: `env` and `headers` show
/// their keys only, and `url` neither its user nor its query
/// ([`redacted_url`]). Destructured without `..`, so a new field fails to
/// compile until it is listed here.
impl std::fmt::Debug for McpServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let McpServer {
            name,
            command,
            args,
            env,
            url,
            headers,
            supports_parallel_tool_calls,
        } = self;
        f.debug_struct("McpServer")
            .field("name", name)
            .field("command", command)
            .field("args", args)
            .field("env", &env.keys().collect::<Vec<_>>())
            .field("url", &url.as_deref().map(redacted_url))
            .field("headers", &headers.keys().collect::<Vec<_>>())
            .field("supports_parallel_tool_calls", supports_parallel_tool_calls)
            .finish()
    }
}

/// `url` with nothing secret it may carry: its user and password, query
/// and fragment are left out (`https://u:p@host/mcp?token=t` shows as
/// `https://host/mcp`).
pub fn redacted_url(url: &str) -> String {
    let (scheme, rest) = url.split_once("://").unwrap_or(("", url));
    let rest = rest.split(['?', '#']).next().unwrap_or_default();
    let (authority, path) = match rest.find('/') {
        Some(at) => rest.split_at(at),
        None => (rest, ""),
    };
    let host = authority.rsplit_once('@').map_or(authority, |(_, host)| host);
    if scheme.is_empty() {
        format!("{host}{path}")
    } else {
        format!("{scheme}://{host}{path}")
    }
}

impl McpServer {
    /// Whether this server is reached over Streamable HTTP (it has a `url`)
    /// rather than started as a command.
    pub fn is_http(&self) -> bool {
        self.url.as_deref().is_some_and(|url| !url.trim().is_empty())
    }

    /// Set to `1` on Zeron's own server when its host turned the provider's
    /// native subagents off (Settings → Providers) and the chat has no
    /// parent: the agent delegates through this server's side chats instead,
    /// and the driver launches it without its subagent tools.
    pub const SIDE_CHATS_ONLY_ENV: &'static str = "ZERON_SIDE_CHATS_ONLY";

    pub fn side_chats_only(&self) -> bool {
        self.env
            .get(Self::SIDE_CHATS_ONLY_ENV)
            .is_some_and(|value| value == "1")
    }

    /// The chat Zeron's own server speaks for, set when the engine launched
    /// it for a chat's run (its in-chat tools are offered only then).
    pub const CHAT_ID_ENV: &'static str = "ZERON_CHAT_ID";

    /// Set to `1` on Zeron's own server for a chat's run when the runtime
    /// brings its agent back on its own as background work ends: only then
    /// is the agent offered `wait_on_background` (anywhere else a turn that
    /// ends is the agent done, and the call would only be refused).
    pub const WAITS_ON_BACKGROUND_ENV: &'static str = "ZERON_WAITS_ON_BACKGROUND";

    /// Whether this is Zeron's server for a chat's run whose agent may say
    /// it waits on background work.
    pub fn waits_on_background(&self) -> bool {
        self.env.get(Self::CHAT_ID_ENV).is_some_and(|id| !id.is_empty())
            && self
                .env
                .get(Self::WAITS_ON_BACKGROUND_ENV)
                .is_some_and(|value| value == "1")
    }
}

/// Isolated-worktree directive riding [`RunRequest`]. The worktree is created
/// by the HOST while draining the queued Run — not by the sender over a
/// blocking CreateWorktree RPC — so the send path stays durable: a lost relay
/// frame can't wedge the composer on "Sending…" while the session runs anyway
/// (2026-08-18 user report).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeSpec {
    /// The repo whose worktree to create (the space's folder on the host).
    pub repo_path: String,
    /// Base ref the fresh `zeron/<name>` branch is created off.
    pub base: String,
    /// Owning project used to resolve host-local setup Actions. Optional for
    /// wire compatibility with clients that only request worktree creation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space_id: Option<String>,
}

/// The session-scoped singleton id for the live plan/todo chip. ACP plan
/// updates carry no wire id; adapters emit every update under this one id so
/// the fold refreshes the same chip in place. Consumers that de-duplicate
/// tool ids across segment boundaries (the engine's stale-echo filter) must
/// EXEMPT this id — it legitimately reappears in every segment for the whole
/// life of a run.
pub const LIVE_PLAN_TOOL_ID: &str = "acp-plan";

/// Bytes of a command's output a harness adapter puts on its
/// [`AgentEvent::ToolResult`]: the END of it, where a build's error or a
/// test run's summary is. The doc keeps far less (a 10-line / 1 KB tail);
/// this bounds what the run journal holds per command.
pub const COMMAND_OUTPUT_CAP: usize = 32 * 1024;

/// The last [`COMMAND_OUTPUT_CAP`] bytes of a command's output, started on a
/// char boundary; `None` when it printed nothing.
pub fn command_output_cap(text: &str) -> Option<String> {
    if text.is_empty() {
        return None;
    }
    let mut start = text.len().saturating_sub(COMMAND_OUTPUT_CAP);
    while !text.is_char_boundary(start) {
        start += 1;
    }
    Some(text[start..].to_owned())
}

/// The files a patch's text changes, each once in the order it names them.
/// A patch in the `apply_patch` form names them on its `*** Add File:`,
/// `*** Update File:`, `*** Delete File:` and `*** Move to:` lines, and only
/// those (a `+++` line inside it is its text, a header with no file names
/// none); one with none of those is read as a unified diff: each `+++` line's
/// file (its `b/` dropped, cut at a tab), or for a file it deletes
/// (`+++ /dev/null`) the `---` line's before it (its `a/` dropped).
///
/// A hunk's body is counted by its header (`@@ -1,3 +1,4 @@`), so a line it
/// removes or adds that starts `-- ` or `++ ` is never read as a file. A blank
/// line in a body is a context line whose space was trimmed. A body ends
/// early, its header overcounting, at any other line, at a `-` or `+` line it
/// has no room left for, and at a `---`, `+++`, `@@ -` run of lines unless that
/// run is exactly the one removed and one added line it still owes before its
/// next hunk and its two lines name different files (neither `/dev/null`). A
/// `---`, `+++` pair naming one file (or one side `/dev/null`) with `a/` and
/// `b/` prefixes ends a body even with no hunk header after it (a bare `@@`, or
/// a truncated patch); one without those prefixes (`--- x ` / `+++ x`) stays its
/// text. The app's `patchFiles` (`client/app/src/thread/actionFile.ts`) and the
/// hub's `runner::delegation::patch_files` (`pill/crates/hub`) read a patch the
/// same way.
pub fn patch_files(patch: &str) -> Vec<String> {
    const HEADS: [&str; 4] = ["*** Add File:", "*** Update File:", "*** Delete File:", "*** Move to:"];
    let mut files: Vec<String> = Vec::new();
    let mut keep = |file: &str| {
        let file = file.trim();
        if !file.is_empty() && file != "/dev/null" && !files.iter().any(|kept| kept == file) {
            files.push(file.to_owned());
        }
    };
    let heads: Vec<&str> = patch
        .lines()
        .filter_map(|line| HEADS.iter().find_map(|head| line.trim_end().strip_prefix(head)))
        .collect();
    if !heads.is_empty() {
        heads.into_iter().for_each(&mut keep);
        return files;
    }
    // A unified diff's file name ends at a tab (a timestamp may follow).
    let name = |rest: &str, prefix: &str| {
        let rest = rest.split('\t').next().unwrap_or_default().trim();
        rest.strip_prefix(prefix).unwrap_or(rest).to_owned()
    };
    let lines: Vec<&str> = patch.lines().collect();
    let mut before: Option<String> = None;
    // The lines of before (`old`) and after (`new`) the open hunk still owes.
    let (mut old, mut new) = (0usize, 0usize);
    for (at, line) in lines.iter().copied().enumerate() {
        if old > 0 || new > 0 {
            let next_file = line
                .strip_prefix("--- ")
                .zip(lines.get(at + 1).and_then(|l| l.strip_prefix("+++ ")))
                .is_some_and(|(a_rest, b_rest)| {
                    let head = |rest: &str| rest.split('\t').next().unwrap_or_default().trim().to_owned();
                    let (a_head, b_head) = (head(a_rest), head(b_rest));
                    let (a, b) = (name(a_rest, "a/"), name(b_rest, "b/"));
                    const NULL: &str = "/dev/null";
                    // Both name one file, or one side is the file added or deleted.
                    let same_or_null = !a.is_empty()
                        && !b.is_empty()
                        && (a != NULL || b != NULL)
                        && (a == b || a == NULL || b == NULL);
                    let ab_prefixed =
                        (a_head.starts_with("a/") || a == NULL) && (b_head.starts_with("b/") || b == NULL);
                    let has_hunk = lines.get(at + 2).is_some_and(|l| hunk_counts(l).is_some());
                    (has_hunk && ((old, new) != (1, 1) || same_or_null)) || (same_or_null && ab_prefixed)
                });
            match line.as_bytes().first() {
                _ if next_file => {}
                None | Some(b' ') => {
                    old = old.saturating_sub(1);
                    new = new.saturating_sub(1);
                    continue;
                }
                Some(b'-') if old > 0 => {
                    old -= 1;
                    continue;
                }
                Some(b'+') if new > 0 => {
                    new -= 1;
                    continue;
                }
                Some(b'\\') => continue,
                _ => {}
            }
            // The hunk ends early: read this line as a header.
            (old, new) = (0, 0);
        }
        if let Some(counts) = hunk_counts(line) {
            (old, new) = counts;
        } else if let Some(rest) = line.strip_prefix("--- ") {
            before = Some(name(rest, "a/"));
        } else if let Some(rest) = line.strip_prefix("+++ ") {
            let after = name(rest, "b/");
            match before.take() {
                Some(deleted) if after == "/dev/null" => keep(&deleted),
                _ => keep(&after),
            }
        }
    }
    files
}

/// A unified diff hunk header's (`@@ -1,3 +1,4 @@`) counts of before and
/// after lines its body holds, an unsaid count being one; `None` for any
/// other line.
fn hunk_counts(line: &str) -> Option<(usize, usize)> {
    let count = |range: &str| {
        let (start, count) = range.split_once(',').unwrap_or((range, "1"));
        let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
        (digits(start) && digits(count))
            .then(|| count.parse().ok())
            .flatten()
    };
    let (old, rest) = line.strip_prefix("@@ -")?.split_once(" +")?;
    let (new, _) = rest.split_once(" @@")?;
    Some((count(old)?, count(new)?))
}

/// The files a patch tool's input names, each once in the order given: its
/// file (`path`, `file_path`, `filePath`), its files (`paths`, `files`,
/// `file_paths`, `filePaths`: names, or objects with a `path`), then the
/// files its patch text changes ([`patch_files`] of `patch`, `patchText`,
/// `patch_text`, `input` or `diff`). Feed it to [`ToolCall::apply_patch`].
pub fn patch_input_files(input: &serde_json::Value) -> Vec<String> {
    const PATH: [&str; 3] = ["path", "file_path", "filePath"];
    const PATHS: [&str; 4] = ["paths", "files", "file_paths", "filePaths"];
    const TEXT: [&str; 5] = ["patch", "patchText", "patch_text", "input", "diff"];
    let mut files: Vec<String> = Vec::new();
    files.extend(PATH.iter().filter_map(|key| input.get(*key)?.as_str()).map(str::to_owned));
    for list in PATHS.iter().filter_map(|key| input.get(*key)?.as_array()) {
        files.extend(
            list.iter()
                .filter_map(|file| file.as_str().or_else(|| file.get("path")?.as_str()))
                .map(str::to_owned),
        );
    }
    for text in TEXT.iter().filter_map(|key| input.get(*key)?.as_str()) {
        files.extend(patch_files(text));
    }
    files
}

/// A decoded tool invocation, reduced to the fields each kind renders.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ToolCall {
    Exec {
        command: String,
        /// What the model said the command is for, in its own words (Claude
        /// `Bash.description`, Antigravity `toolSummary`), when it said one:
        /// trimmed, never empty. Left out of the JSON when absent, so an
        /// older journal or reader sees the same shape as before.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        description: Option<String>,
    },
    ReadFile {
        path: String,
    },
    WriteFile {
        path: String,
        /// Full content; STRIPPED by the render-parts policy before entering the doc.
        #[serde(skip_serializing_if = "Option::is_none")]
        content: Option<String>,
    },
    EditFile {
        path: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        old_string: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        new_string: Option<String>,
    },
    /// A patch: build it with [`ToolCall::apply_patch`], read its files with
    /// [`ToolCall::patch_paths`].
    ApplyPatch {
        /// The file it changes, when it changes exactly one.
        #[serde(skip_serializing_if = "Option::is_none")]
        path: Option<String>,
        /// Every file it changes (adds, updates, deletes, moves to), each
        /// once in the order the patch names them, when it changes more
        /// than one. Left out of the JSON when empty, so a one-file patch,
        /// an older journal and an older reader keep the shape they had.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        paths: Vec<String>,
    },
    Search {
        pattern: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        path: Option<String>,
    },
    Glob {
        pattern: String,
    },
    WebFetch {
        url: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        prompt: Option<String>,
    },
    WebSearch {
        query: String,
    },
    Todo {
        #[serde(default)]
        items: Vec<TodoItem>,
    },
    Mcp {
        server: String,
        tool: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        input: Option<serde_json::Value>,
    },
    Unknown {
        name: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        input: Option<serde_json::Value>,
    },
}

impl ToolCall {
    /// A patch of `files`, as given (blank ones dropped, each kept once, in
    /// order): one file in `path`, more than one in `paths`, none in
    /// neither.
    pub fn apply_patch<I, S>(files: I) -> ToolCall
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let mut paths: Vec<String> = Vec::new();
        for file in files {
            let file: String = file.into();
            let file = file.trim();
            if !file.is_empty() && !paths.iter().any(|kept| kept == file) {
                paths.push(file.to_owned());
            }
        }
        if paths.len() == 1 {
            return ToolCall::ApplyPatch { path: paths.pop(), paths: Vec::new() };
        }
        ToolCall::ApplyPatch { path: None, paths }
    }

    /// The files a patch changes: its `path`, then its `paths`. Empty for
    /// any other call.
    pub fn patch_paths(&self) -> Vec<&str> {
        match self {
            ToolCall::ApplyPatch { path, paths } => path.as_deref().into_iter().chain(paths.iter().map(String::as_str)).collect(),
            _ => Vec::new(),
        }
    }

    /// A subagent SPAWN call — the `Agent[: <description>]` naming convention
    /// every driver decodes its spawn tool into (claude/codex `Task`, cursor
    /// `task`, grok `spawn_subagent`, opencode `task`). This is the single
    /// genus gate for subagent binding: tagged subagent traffic may only ever
    /// stamp a ref/status onto a spawn call, so a driver keying bug can never
    /// turn an ordinary Run/Read chip into a spawn chip (2026-08-20: claude's
    /// background-shell `task_notification` did exactly that — the chip
    /// linked to a never-created doc and opened an empty panel).
    pub fn is_subagent_spawn(&self) -> bool {
        let name = match self {
            ToolCall::Unknown { name, .. } => name,
            ToolCall::Mcp { tool, .. } => tool,
            _ => return false,
        };
        name == "Agent" || name.starts_with("Agent: ")
    }

    /// The model a subagent SPAWN was given, when the spawn named one.
    ///
    /// Read off the spawn's own input rather than the session's picked model:
    /// a spawn may override it per child (claude's `Agent` takes `model`, grok
    /// `spawn_subagent` a `model_id`), and two chips spawned in one turn can
    /// legitimately name different models. `None` means the spawn didn't say —
    /// the child inherits the parent's model, which the chip already implies,
    /// so nothing is rendered rather than guessing a name.
    ///
    /// Only ever answers for [`is_subagent_spawn`](Self::is_subagent_spawn)
    /// calls: an ordinary tool with a stray `model` argument is not a spawn.
    pub fn subagent_model(&self) -> Option<&str> {
        if !self.is_subagent_spawn() {
            return None;
        }
        let input = match self {
            ToolCall::Unknown { input, .. } | ToolCall::Mcp { input, .. } => input.as_ref()?,
            _ => return None,
        };
        SUBAGENT_MODEL_KEYS
            .iter()
            .find_map(|key| input.get(key).and_then(serde_json::Value::as_str))
            .map(str::trim)
            .filter(|model| !model.is_empty())
    }
}

/// Spawn-input keys that carry a child model, in precedence order. Drivers
/// disagree on the spelling, so the lookup is by key set, not by harness —
/// a new adapter naming it any of these needs no code change here.
pub const SUBAGENT_MODEL_KEYS: [&str; 4] = ["model", "modelId", "model_id", "subagent_model"];

/// The spawn-input keys `sanitize_tool_call` (zeron-doc) must preserve so the
/// chip can name the child's model. Deliberately tiny: everything else on a
/// spawn's input (the whole prompt, most of all) stays host-local.
pub const SUBAGENT_INPUT_KEEP: [&str; 5] = [
    "model",
    "modelId",
    "model_id",
    "subagent_model",
    "subagent_type",
];

/// Bounds on an agent's inline visual ([`AgentEvent::Visual`]): a Luau
/// script Zeron runs in a sandbox and renders natively.
pub const VISUAL_MAX_BYTES: usize = 256 * 1024;
pub const VISUAL_MAX_TITLE_CHARS: usize = 200;
/// Files a visual may ship with (models, textures, environment maps).
pub const VISUAL_MAX_ASSETS: usize = 16;
pub const VISUAL_MAX_ASSET_BYTES: usize = 8 * 1024 * 1024;
pub const VISUAL_MAX_TOTAL_ASSET_BYTES: usize = 10 * 1024 * 1024;

// The MCP server sends a visual to the engine in one WebSocket message, its
// assets base64-encoded; that message must fit the engine's 16 MiB frame
// (tungstenite's default), with room for the script escaped as JSON.
const _: () = assert!(
    VISUAL_MAX_TOTAL_ASSET_BYTES.div_ceil(3) * 4 + VISUAL_MAX_BYTES * 6 + 64 * 1024
        < 16 * 1024 * 1024
);

/// Largest image file an agent may show with `show_image` (it rides one
/// WebSocket message, base64-encoded, like a visual's assets).
pub const IMAGE_MAX_BYTES: usize = 10 * 1024 * 1024;
/// Longest side, in pixels, of an image the desktop decodes for a preview;
/// `show_image` refuses larger ones rather than publish an unviewable part.
pub const IMAGE_MAX_SIDE: u32 = 4096;
const _: () = assert!(IMAGE_MAX_BYTES.div_ceil(3) * 4 + 64 * 1024 < 16 * 1024 * 1024);

/// Whether `name` can name a visual's asset: a plain file name.
pub fn valid_visual_asset_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

/// Where one checklist item stands. Claude's TodoWrite, OpenCode and ACP plans
/// distinguish the item being worked on from those still waiting; Codex and
/// Cursor only report done / not done.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TodoStatus {
    #[default]
    Pending,
    InProgress,
    Completed,
}

impl TodoStatus {
    /// Decode a harness status string. Anything unrecognised (including
    /// `cancelled`) is `Pending`: not finished, not being worked on.
    pub fn parse(raw: &str) -> Self {
        match raw {
            "completed" | "complete" | "done" => Self::Completed,
            "in_progress" | "inProgress" | "in-progress" | "active" => Self::InProgress,
            _ => Self::Pending,
        }
    }
}

/// One checklist entry.
///
/// `done` is the original wire field and stays authoritative for completion,
/// so docs written before `status` existed (and readers that ignore it) keep
/// working. `status` is additive and written only when it adds information —
/// i.e. for an in-progress item; a missing or unreadable value derives from
/// `done`. Build items with [`TodoItem::new`] to keep the two consistent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TodoItem {
    pub text: String,
    pub done: bool,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "lenient_todo_status"
    )]
    pub status: Option<TodoStatus>,
}

impl TodoItem {
    pub fn new(text: impl Into<String>, status: TodoStatus) -> Self {
        Self {
            text: text.into(),
            done: status == TodoStatus::Completed,
            status: (status == TodoStatus::InProgress).then_some(status),
        }
    }

    /// Effective status: `done` wins, then the explicit status, else pending.
    pub fn status(&self) -> TodoStatus {
        if self.done {
            TodoStatus::Completed
        } else {
            self.status.unwrap_or_default()
        }
    }
}

/// A status this build does not know (a future `blocked`, say) must not fail
/// the whole tool call — the part would vanish from the transcript. Treat it
/// as absent so the item falls back to `done`.
fn lenient_todo_status<'de, D>(deserializer: D) -> Result<Option<TodoStatus>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(value.and_then(|v| serde_json::from_value(v).ok()))
}

/// A slash command advertised by the agent (ACP `availableCommands`): typed as
/// `/name` at the start of the composer, sent to the agent as prompt text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SlashCommand {
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// Placeholder hint for the command's argument, when it takes one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_hint: Option<String>,
}

/// One image embedded in a tool result, held only until the engine stores
/// a copy under the profile uploads directory. Never journaled.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolResultImage {
    pub name: String,
    pub data_base64: String,
}

/// A verdict from an agent's structured reviewer metadata, such as
/// Codex's auto-review, in [`AccessMode::Auto`]. Shown on the call so a
/// person can tell what the reviewer let through or stopped. Tool output
/// alone is not evidence that a reviewer made a decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ToolReviewStatus {
    /// The reviewer is looking at it.
    Reviewing,
    /// The reviewer let it run.
    Approved,
    /// The reviewer stopped it; it didn't run.
    Denied,
    /// The reviewer didn't decide in time.
    TimedOut,
}

/// A reviewer's verdict on a tool call: its status, and, when the reviewer
/// says, how risky it judged the call (`low` to `critical`) and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolReview {
    pub status: ToolReviewStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub risk: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// A file modification carried inline on a tool result (ACP
/// `ToolCallContent::Diff`). `old_text: None` means a new file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolDiff {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old_text: Option<String>,
    pub new_text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserInputQuestion {
    pub id: String,
    pub header: String,
    pub question: String,
    pub options: Vec<String>,
    #[serde(default)]
    pub multi_select: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefill: Option<String>,
    #[serde(default)]
    pub multiline: bool,
    /// Who is asking, from the structured request the question came in on,
    /// never from its words: a model can write any header it likes.
    #[serde(default, skip_serializing_if = "QuestionOrigin::is_model")]
    pub origin: QuestionOrigin,
}

/// Where a [`UserInputQuestion`] comes from. Only the harness's own
/// structured approval request is [`QuestionOrigin::Approval`] (built by
/// `zeron_harness::approval::question`), and only an MCP server's own
/// elicitation is [`QuestionOrigin::Mcp`]. Anything else, and anything
/// written before origins existed, is the model's own question.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum QuestionOrigin {
    /// Leave to act: a command, a file change, a tool call, a plan.
    Approval,
    /// An MCP server's own request (elicitation).
    Mcp,
    /// The model asked (AskUserQuestion, request_user_input, a question tool).
    #[default]
    Model,
}

impl QuestionOrigin {
    pub fn is_model(&self) -> bool {
        *self == QuestionOrigin::Model
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserInputAnswer {
    pub question_id: String,
    pub labels: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DoneStatus {
    Completed,
    Interrupted,
    Errored,
}

/// How the error of a turn the ACP turn-silence watchdog ended closes (see
/// [`turn_silence_error`]). The engine reads it back from the journaled
/// `Done` to retire a session that keeps going silent; kept in one place so
/// the two ends never drift.
pub const TURN_SILENCE_ENDED: &str = ", so the turn was ended.";

/// The `Done.error` of a turn the turn-silence watchdog ended: `agent`
/// `what` (`stopped responding`, `didn't respond`) for `span`.
pub fn turn_silence_error(agent: &str, what: &str, span: &str) -> String {
    format!("{agent} {what} for {span}{TURN_SILENCE_ENDED}")
}

/// Whether a `Done.error` is one [`turn_silence_error`] wrote.
pub fn is_turn_silence_error(error: &str) -> bool {
    error.ends_with(TURN_SILENCE_ENDED)
}

/// Whether a `Done.error` says restoring a session (ACP `session/load` or
/// `session/resume`) ran out of time: the harness's own bounded restore
/// ("session/resume: restoring the session did not finish within 90s") or
/// the outer handshake bound naming a restore as the phase it stalled in.
/// A restore that hangs once tends to hang again on the same session, so
/// the engine retries such a turn in a fresh session with the conversation
/// carried over instead of retrying the restore. Timeouts in any other
/// setup phase (initialize, sign-in, session/new, configuration) are not
/// restore timeouts.
pub fn is_restore_timeout_error(error: &str) -> bool {
    let error = error.to_ascii_lowercase();
    // The harness's own words for each bounded restore, whole: a restore
    // that failed otherwise can carry "did not finish within" in its stderr.
    let bounded = error.contains("session/resume: restoring the session did not finish within")
        || error.contains("session/load: the history replay did not finish within");
    let outer = error.contains("did not complete the acp handshake")
        && (error.contains("stalled during session/resume")
            || error.contains("stalled during session/load"));
    bounded || outer
}

/// Whether a `Done.error` says a fresh session never came up: the outer
/// handshake bound naming `session/new` or `session/config` as the phase it
/// stalled in (an adapter hung creating or configuring the session, e.g.
/// Antigravity 1.5.2 blocked on a backend call). No prompt reached the model,
/// so the engine may start the run once more. Read from the harness's own
/// words only, never its stderr tail. A stall in initialize or sign-in (the
/// agent may be waiting for a login) or in a restore
/// ([`is_restore_timeout_error`]) is not one.
pub fn is_fresh_handshake_stall(error: &str) -> bool {
    let error = error.to_ascii_lowercase();
    let said = error.split_once("; stderr:").map_or(error.as_str(), |(said, _)| said);
    said.contains("did not complete the acp handshake")
        && (said.contains("stalled during session/new") || said.contains("stalled during session/config"))
}

/// The title line of Antigravity's usage-limit banner, lowercase: the first
/// non-empty line of `Usage Limit Reached\n\nYou have reached your current
/// quota for this period. Your limit will reset in …`.
pub const ANTIGRAVITY_QUOTA_BANNER_TITLE: &str = "usage limit reached";
/// How the body line of Antigravity's usage-limit banner opens, lowercase.
pub const ANTIGRAVITY_QUOTA_BANNER_BODY: &str = "you have reached your current quota";

/// Whether `error` is Antigravity's anchored usage-limit banner: its first
/// non-empty trimmed line is `Usage Limit Reached` and a later non-empty
/// trimmed line opens with `You have reached your current quota` (both ASCII
/// case-insensitive). The one test the harness's banner gate, the engine's
/// stale-replay check and pill-router's `is_harness_quota_banner` share.
pub fn is_antigravity_quota_banner(error: &str) -> bool {
    let mut lines = error.lines().map(str::trim).filter(|l| !l.is_empty());
    let Some(first) = lines.next() else {
        return false;
    };
    first.eq_ignore_ascii_case(ANTIGRAVITY_QUOTA_BANNER_TITLE)
        && lines.any(|l| {
            l.get(..ANTIGRAVITY_QUOTA_BANNER_BODY.len())
                .is_some_and(|head| head.eq_ignore_ascii_case(ANTIGRAVITY_QUOTA_BANNER_BODY))
        })
}

/// The first sentence of Google's Terms of Service ban notice, lowercase:
/// `This service has been disabled in this account for violation of Terms
/// of Service.`, which agy streams as the reply of every turn on an account
/// Google disabled (`zeron_harness`'s `quota_banner::TOS_SENTENCE`).
pub const ANTIGRAVITY_TOS_BAN_SENTENCE: &str =
    "this service has been disabled in this account for violation of terms of service.";
/// The ban notice's second sentence, lowercase: on its first line after the
/// first sentence, or on a line of its own.
pub const ANTIGRAVITY_TOS_BAN_APPEAL: &str =
    "please submit an appeal to continue using this product.";
/// The ban notice's appeal link line, lowercase: a query or fragment may
/// follow the link.
pub const ANTIGRAVITY_TOS_BAN_LINK: &str = "submit appeal: https://antigravity.google.com/appeal";

/// One line of the ban notice ([`is_antigravity_tos_banner`]), as
/// [`normalized_banner`] makes it: its first line (the first sentence, the
/// second after it or not), or any later line (the second sentence, or the
/// appeal link with its query or fragment, if any).
fn tos_ban_line(line: &str, first: bool) -> bool {
    if first {
        return line == ANTIGRAVITY_TOS_BAN_SENTENCE
            || line
                .strip_prefix(ANTIGRAVITY_TOS_BAN_SENTENCE)
                .is_some_and(|rest| rest.trim_start() == ANTIGRAVITY_TOS_BAN_APPEAL);
    }
    line == ANTIGRAVITY_TOS_BAN_APPEAL
        || line == ANTIGRAVITY_TOS_BAN_LINK
        || line
            .strip_prefix(ANTIGRAVITY_TOS_BAN_LINK)
            .is_some_and(|rest| rest.starts_with(['?', '#']) && !rest.contains(char::is_whitespace))
}

/// Whether `text` is Google's Terms of Service ban notice whole, as agy
/// streams it as a turn's reply:
///
/// ```text
/// This service has been disabled in this account for violation of Terms of Service. Please submit an appeal to continue using this product.
///
/// Submit Appeal: https://antigravity.google.com/appeal
/// ```
///
/// Read by whole lines, whitespace runs and ASCII case aside: its first
/// non-empty line is the first sentence (the second after it or not), and
/// every other non-empty line is the second sentence or the appeal link
/// (a query or fragment after it allowed). Prose that quotes it, explains
/// it or goes on past it is no notice. The same reading as the harness's
/// banner gate (`zeron_harness`'s `quota_banner::is_tos_banner`, which the
/// harness keeps to itself), so the engine's history replay
/// (`zeron_engine`'s `replayed_parts`) leaves out exactly what that gate
/// would have failed a turn on, and `pill-hub`'s mirror of it
/// (`grant_broker::is_tos_notice`) reads a system job's answer the same way.
pub fn is_antigravity_tos_banner(text: &str) -> bool {
    let mut first = true;
    for line in text
        .lines()
        .map(normalized_banner)
        .filter(|l| !l.is_empty())
    {
        if !tos_ban_line(&line, first) {
            return false;
        }
        first = false;
    }
    !first
}

/// `text` with every run of whitespace made one space, trimmed and ASCII
/// lowercased: two banners that differ only in spacing or case read alike.
fn normalized_banner(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase()
}

/// A unit of the duration a usage-limit banner's reset is given in.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ResetUnit {
    Week,
    Day,
    Hour,
    Minute,
    Second,
}

impl ResetUnit {
    /// `word`, lowercase: spelled out (`hours`) or as Go prints it (`h`).
    fn of(word: &str) -> Option<ResetUnit> {
        Some(match word {
            "w" | "wk" | "wks" | "week" | "weeks" => ResetUnit::Week,
            "d" | "day" | "days" => ResetUnit::Day,
            "h" | "hr" | "hrs" | "hour" | "hours" => ResetUnit::Hour,
            "m" | "min" | "mins" | "minute" | "minutes" => ResetUnit::Minute,
            "s" | "sec" | "secs" | "second" | "seconds" => ResetUnit::Second,
            _ => return None,
        })
    }
}

/// `text` split after its leading ASCII bytes `is` holds for.
fn split_ascii_run(text: &str, is: fn(&u8) -> bool) -> (&str, &str) {
    text.split_at(text.bytes().take_while(is).count())
}

/// `text` up to the end of its first sentence: a `.` between two digits is a
/// number's (`5.123s`), and ends none.
fn first_sentence(text: &str) -> &str {
    let bytes = text.as_bytes();
    let digit = |at: usize| bytes.get(at).is_some_and(u8::is_ascii_digit);
    let ends = |at: usize| bytes[at] == b'.' && !(at > 0 && digit(at - 1) && digit(at + 1));
    (0..bytes.len()).find(|at| ends(*at)).map_or(text, |at| &text[..at])
}

/// Whether the duration `clause` opens with, lowercase (`2 hours, 29
/// minutes`, `2h32m0s`, `2m5.123s`), names a moment precise enough to know a
/// banner by: two different units that are not zero, a minute or a second
/// among them.
/// `7 days`, `6 days, 23 hours` and `5h0m0s` are what any account's fresh
/// limit is rounded to.
fn is_specific_reset_duration(clause: &str) -> bool {
    let mut said: Vec<ResetUnit> = Vec::new();
    let mut rest = clause;
    loop {
        rest = rest.trim_start_matches([' ', ',']);
        rest = rest.strip_prefix("and ").unwrap_or(rest);
        let (digits, after) = split_ascii_run(rest, |b| b.is_ascii_digit() || *b == b'.');
        let (word, after) = split_ascii_run(after.trim_start_matches(' '), u8::is_ascii_lowercase);
        let Some(unit) = ResetUnit::of(word).filter(|_| !digits.is_empty()) else {
            break;
        };
        if digits.bytes().any(|b| !matches!(b, b'0' | b'.')) && !said.contains(&unit) {
            said.push(unit);
        }
        rest = after;
    }
    said.len() >= 2 && said.iter().any(|unit| matches!(unit, ResetUnit::Minute | ResetUnit::Second))
}

/// Whether `clause` holds a clock time (`14:35`, `2:35 pm`,
/// `2026-12-23t22:51:09z`): an hour to 23 and a minute to 59. A time zone's
/// offset (`+05:30`) is none, nor are a clock time's minutes and seconds.
fn names_clock_time(clause: &str) -> bool {
    let bytes = clause.as_bytes();
    let number = |digits: &[u8]| digits.iter().fold(0u32, |n, b| n * 10 + u32::from(b - b'0'));
    bytes.iter().enumerate().filter(|(_, b)| **b == b':').any(|(colon, _)| {
        let hour = bytes[..colon].iter().rev().take_while(|b| b.is_ascii_digit()).count();
        let minute = bytes[colon + 1..].iter().take_while(|b| b.is_ascii_digit()).count();
        let start = colon - hour;
        (1..=2).contains(&hour)
            && minute == 2
            && !start.checked_sub(1).is_some_and(|at| matches!(bytes[at], b':' | b'+' | b'-'))
            && number(&bytes[start..colon]) <= 23
            && number(&bytes[colon + 1..colon + 3]) <= 59
    })
}

/// Whether `banner`, as [`normalized_banner`] makes it, says when its limit
/// resets precisely enough that only the very same limit would say it word
/// for word: `reset in`/`after` a duration ([`is_specific_reset_duration`]),
/// or `reset at` a clock time ([`names_clock_time`]). Each read to the end
/// of its sentence.
fn has_specific_quota_reset(banner: &str) -> bool {
    let after = |said: &'static str| {
        banner
            .match_indices(said)
            .map(move |(at, _)| first_sentence(&banner[at + said.len()..]))
    };
    ["reset in ", "resets in ", "reset after ", "resets after "]
        .into_iter()
        .flat_map(after)
        .any(is_specific_reset_duration)
        || ["reset at ", "resets at "].into_iter().flat_map(after).any(names_clock_time)
}

/// Whether `current`, a turn's error, is the same Antigravity usage-limit
/// banner as `prior`, the error the session's last turn ended on, word for
/// word: `agy_acp_server` replaying a persisted failed checkpoint re-emits
/// the frozen banner, reset duration and all, without asking the model API.
/// A genuine limit on another account names its own reset, so it never
/// reads as a replay; one whose reset is rounded (`7 days`), or that names
/// none, says what any account's would ([`has_specific_quota_reset`]), so
/// the same words again are taken for the genuine limit they may well be.
pub fn is_stale_quota_banner_replay(current: &str, prior: &str) -> bool {
    if !is_antigravity_quota_banner(current) || !is_antigravity_quota_banner(prior) {
        return false;
    }
    let banner = normalized_banner(current);
    banner == normalized_banner(prior) && has_specific_quota_reset(&banner)
}

/// Lowercase words of a quota or rate limit in an error restoring a session:
/// every word the hub's `limit_of_account` (`pill/crates/hub/src/runner/retry.rs`)
/// charges an account on, in its order, so no restore refusal it would charge
/// slips past (`the_restore_limit_words_match_the_hubs` pins them).
const RESTORE_LIMIT_SAID: &[&str] = &[
    "rate limit",
    "rate-limit",
    "rate_limit",
    "ratelimit",
    "too many requests",
    "quota",
    "usage limit",
    "usage_limit",
    "limit reached",
    "limit exceeded",
    "resource_exhausted",
    "resource exhausted",
];

/// Whether an error restoring an Antigravity session (`session/load`,
/// `session/resume`, before any prompt ran) names a quota or rate limit:
/// the usage-limit banner, or limit words or a `429` in it. Restoring asks
/// no model API, so such an error is the session's persisted failure being
/// replayed, never the newly leased account's limit.
pub fn is_quota_or_limit_restore_error(error: &str) -> bool {
    if is_antigravity_quota_banner(error) {
        return true;
    }
    let lower = error.to_ascii_lowercase();
    RESTORE_LIMIT_SAID.iter().any(|said| lower.contains(said)) || names_status_code(&lower, "429")
}

/// The words of [`stale_quota_replay_error`] the engine reads it back by.
/// They and the rest of that error hold none of the words a limit, sign-in
/// or ban is read by (the hub's `grant_broker::outcome_of`, `retryable` and
/// `signin_refused`), so a replayed limit never charges the account leased
/// for the turn.
pub const STALE_QUOTA_REPLAY_PHRASE: &str = "replayed a persisted stale error from an earlier turn";

/// The `Done.error` of an Antigravity turn whose session replayed a failure
/// persisted from an earlier turn (its usage-limit banner, a failed
/// checkpoint) instead of running: the session is retired and the turn
/// runs again in a fresh one.
pub fn stale_quota_replay_error(session_id: &str) -> String {
    if safe_session_id(session_id) {
        format!("Antigravity session {session_id} {STALE_QUOTA_REPLAY_PHRASE}; replacing it with a fresh session")
    } else {
        format!("Antigravity session {STALE_QUOTA_REPLAY_PHRASE}; replacing it with a fresh session")
    }
}

/// Lowercase words that make the hub read an error as a limit, a lapsed
/// sign-in or a ban (`grant_broker::outcome_of`, `retryable`,
/// `signin_refused`): none may reach [`stale_quota_replay_error`] by way of
/// the session id it names.
const STALE_REPLAY_UNSAFE: &[&str] = &[
    "quota",
    "limit",
    "resource_exhausted",
    "resource exhausted",
    "too many requests",
    "unauthorized",
    "unauthenticated",
    "forbidden",
    "permission",
    "tos_violation",
    "invalid_token",
    "invalid_grant",
    "token",
    "overloaded",
    "capacity",
    "unavailable",
    "try again",
    "login",
    "logged out",
    "oauth",
    "authentication",
];

/// Whether `session_id` is a plain id ([A-Za-z0-9_.-], at most 128 bytes)
/// holding none of [`STALE_REPLAY_UNSAFE`] and naming no `401`, `403` or
/// `429` status where it stands in the error, so naming it in
/// [`stale_quota_replay_error`] can never make the hub charge an account.
/// (A UUID's `4043` group holds `403` only inside a longer number.)
fn safe_session_id(session_id: &str) -> bool {
    let plain = !session_id.is_empty()
        && session_id.len() <= 128
        && session_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'));
    if !plain {
        return false;
    }
    let lower = session_id.to_ascii_lowercase();
    if STALE_REPLAY_UNSAFE.iter().any(|said| lower.contains(said)) {
        return false;
    }
    let said = format!("antigravity session {lower} {STALE_QUOTA_REPLAY_PHRASE}");
    !["401", "403", "429"]
        .iter()
        .any(|code| names_status_code(&said, code))
}

/// Whether a `Done.error` is one [`stale_quota_replay_error`] wrote.
pub fn is_stale_quota_replay_error(error: &str) -> bool {
    error
        .to_ascii_lowercase()
        .contains(STALE_QUOTA_REPLAY_PHRASE)
}

/// Google's words for a request its model API refused with
/// `400 INVALID_ARGUMENT` (Gemini, Antigravity), lowercase.
pub const INVALID_ARGUMENT_SAID: &str = "request contains an invalid argument";

/// Words that make a refusal one no retry or fresh session changes,
/// lowercase: exactly the words the hub's `transient_resume`
/// (`pill/crates/hub/src/runner/retry.rs`, `PERMANENT`) treats as permanent, in
/// its order. The hub cannot depend on this crate, so
/// `the_permanent_words_match_the_hubs` pins every one.
pub const INVALID_ARGUMENT_PERMANENT: &[&str] = &[
    "api key",
    "api_key",
    "x-api-key",
    "invalid model",
    "invalid_model",
    "unknown model",
    "model not found",
    "invalid token",
    "invalid_token",
    "invalid grant",
    "invalid_grant",
    "invalid json payload",
    "unknown name",
    "generatecontentrequest.",
    "function_declarations",
    "not supported",
    "unsupported",
    "suspended",
    "disabled",
    "deactivated",
    "context window",
    "context_window",
    "context length",
    "context_length",
    "maximum context",
    "exceeds the maximum",
    "too long",
    "too large",
    "too many tokens",
    "billing",
    "credit",
    "insufficient_quota",
    "payment",
    "permission denied",
    "permission_denied",
    "forbidden",
    "unauthorized",
    "unauthenticated",
    "not found",
    "not_found",
    "was stopped",
    "stopped by",
    "cancelled",
    "canceled",
    "interrupted by the user",
    "sign in",
    "signing in",
    "safety",
    "content policy",
    "plan model not specified",
    "failed to construct executor",
    "ignoring admin settings",
    "invalid admin settings",
    "agent does not advertise requested model",
];

/// HTTP statuses that make a refusal permanent when an error names one as
/// a word of its own ([`names_status_code`]): the hub's `transient_resume`
/// excludes the same ones.
pub const INVALID_ARGUMENT_PERMANENT_STATUSES: &[&str] = &["401", "402", "403", "404", "413"];

/// Whether `error` names the HTTP status `code` as a word of its own:
/// `403`, `HTTP 403`, `status=403`, `(403)`, `[403 Forbidden]`. Not inside
/// a longer number or a name (`1403`, `req_8a403f`), not as a place in code
/// (`line 403`, `main.rs:403`), and not as a place in a request (`position
/// 404`, `index 413`, `contents[401]`, `[404]`): Gemini's refusals name the
/// part they refused that way. The hub's `status_code` has the older rule,
/// without the request places; its `request_status_code`, read for the
/// permanent statuses beside a refused history, is this body token for
/// token (pinned there by `the_hubs_request_status_is_zeron_protos`).
pub fn names_status_code(error: &str, code: &str) -> bool {
    let bytes = error.as_bytes();
    let mut from = 0;
    while let Some(found) = error[from..].find(code) {
        let at = from + found;
        let end = at + code.len();
        from = at + 1;
        let before = at.checked_sub(1).map(|i| bytes[i]);
        let after = bytes.get(end).copied();
        let word = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'.' || b == b'/';
        if before.is_some_and(word) || after.is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_') {
            continue;
        }
        if before == Some(b':') && at >= 2 && bytes[at - 2].is_ascii_alphanumeric() {
            continue;
        }
        let lead = error[..at].trim_end();
        if lead.ends_with("line") || lead.ends_with("position") || lead.ends_with("index") {
            continue;
        }
        if before == Some(b'[')
            && (after == Some(b']')
                || (at >= 2 && (bytes[at - 2].is_ascii_alphanumeric() || bytes[at - 2] == b'_')))
        {
            continue;
        }
        return true;
    }
    false
}

/// Whether a turn's error is Google's passing `400 INVALID_ARGUMENT`
/// (`Request contains an invalid argument`, any case) that the hub's
/// `transient_resume` would also retry: none of its permanent words
/// ([`INVALID_ARGUMENT_PERMANENT`]) and none of its permanent statuses
/// ([`INVALID_ARGUMENT_PERMANENT_STATUSES`]) anywhere in it. Antigravity's
/// session store can keep failing a session this way after its own retries
/// poisoned it (B96), so the engine retires a session that ends turns with
/// it twice in a row, or an Antigravity session that ends one with it
/// ([`is_first_strike_poisoned_error`], B96 follow-up 8).
pub fn is_invalid_argument_error(error: &str) -> bool {
    let error = error.to_lowercase();
    error.contains(INVALID_ARGUMENT_SAID) && !is_permanent_refusal(&error)
}

/// Google's words for a request its model API answered with a passing
/// `404 NOT_FOUND` (Gemini's Cloud Code backend, Antigravity), lowercase.
/// agy_acp_server's `format_execution_error` strips the status and details
/// and streams only `Requested entity was not found.` as the reply, then
/// settles the turn `end_turn` (B96 follow-up 6). It is seen mid-turn,
/// right after a tool call, and at a turn's start; a fresh session gets
/// past it.
pub const ENTITY_NOT_FOUND_SAID: &str = "requested entity was not found";

/// Whether a turn's error is Google's passing `404 NOT_FOUND` as agy
/// streams it (`Requested entity was not found.`, any case, B96 follow-up
/// 6) and nothing that makes it permanent besides: with Google's phrase
/// itself taken out, none of the hub `transient_resume`'s permanent words
/// ([`INVALID_ARGUMENT_PERMANENT`], whose `not found` the phrase holds) and
/// statuses ([`INVALID_ARGUMENT_PERMANENT_STATUSES`]), no limit a wait gets
/// past, no lapsed sign-in, and no `429`, `503` or `529`. A
/// `404 Not Found: Requested entity was not found.` or a
/// `model not found: Requested entity was not found.` stays permanent.
pub fn is_entity_not_found_error(error: &str) -> bool {
    let lower = error.to_lowercase();
    if !lower.contains(ENTITY_NOT_FOUND_SAID) {
        return false;
    }
    // A space, so the words either side of the phrase never run together.
    let rest = lower.replace(ENTITY_NOT_FOUND_SAID, " ");
    !is_permanent_refusal(&rest)
        && !LIMIT_SAID.iter().any(|said| rest.contains(said))
        && !SIGNIN_SAID.iter().any(|said| rest.contains(said))
        && !["429", "503", "529"]
            .iter()
            .any(|code| names_status_code(&rest, code))
}

/// Google's words, lowercase, for a `400` refusing a file part (an image)
/// the request carried that it could not decode (B96 follow-up 9). agy
/// streams only `The provided file is malformed or corrupted and could not
/// be decoded.` as the reply and settles the turn `end_turn`. The bad part
/// stays in agy's session history, so every later turn of that session
/// meets the same refusal; a fresh session, handed the conversation as
/// text alone, gets past it.
pub const FILE_DECODE_SAID: &str = "the provided file is malformed or corrupted and could not be decoded";

/// Google's other words, lowercase, for the same refusal of a file or
/// media part it could not decode: agy streams only `Unable to process
/// input: the file or media data is empty, corrupted, or malformed.` as
/// the reply after `read_file` or `view_file` read an image its model
/// cannot take, and settles the turn `end_turn`, as with
/// [`FILE_DECODE_SAID`].
pub const MEDIA_DECODE_SAID: &str =
    "unable to process input: the file or media data is empty, corrupted, or malformed";

/// Every phrasing, lowercase, of Google refusing a file or media part it
/// could not decode ([`is_file_decode_error`]).
pub const FILE_DECODE_PHRASES: &[&str] = &[FILE_DECODE_SAID, MEDIA_DECODE_SAID];

/// Whether a turn's error is Google's refusal of a file part it could not
/// decode as agy streams it (any of [`FILE_DECODE_PHRASES`], any case, B96
/// follow-up 9) and nothing that makes it permanent besides: with Google's
/// phrase itself taken out, none of the hub `transient_resume`'s permanent
/// words ([`INVALID_ARGUMENT_PERMANENT`]) and statuses
/// ([`INVALID_ARGUMENT_PERMANENT_STATUSES`]), no limit a wait gets past, no
/// lapsed sign-in, and no `429`, `503` or `529`.
pub fn is_file_decode_error(error: &str) -> bool {
    let lower = error.to_lowercase();
    if !FILE_DECODE_PHRASES.iter().any(|said| lower.contains(said)) {
        return false;
    }
    // A space, so the words either side of the phrase never run together.
    let rest = FILE_DECODE_PHRASES
        .iter()
        .fold(lower, |rest, said| rest.replace(said, " "));
    !is_permanent_refusal(&rest)
        && !LIMIT_SAID.iter().any(|said| rest.contains(said))
        && !SIGNIN_SAID.iter().any(|said| rest.contains(said))
        && !["429", "503", "529"]
            .iter()
            .any(|code| names_status_code(&rest, code))
}

/// The code, lowercase, pill-router refuses a request with (`400`) when a
/// part of it is media the model or route cannot take: `{"error":{"message":
/// "model … cannot take audio input on this route","type":
/// "invalid_request_error","code":"unsupported_input_modality"}}`. The part
/// may be one a tool put in the session's own history (Codex's `audio(...)`
/// helper leaves an `input_audio` in a tool call's output), and then every
/// later turn of that session, plain text too, meets the same refusal; a
/// fresh session, handed the conversation as text alone, gets past it.
///
/// Never its `input_modality_disabled` (`model … has no target switched on
/// that can take pdf input: one that can is disabled or paused by a $0
/// spend cap`): the session goes on once that target is back on, so nothing
/// here retires it. Its code and its message both hold the permanent word
/// `disabled` ([`INVALID_ARGUMENT_PERMANENT`]), whatever envelope a harness
/// wraps them in.
pub const UNSUPPORTED_INPUT_MODALITY_CODE: &str = "unsupported_input_modality";

/// pill-router's own words, lowercase, for the media it refuses with
/// [`UNSUPPORTED_INPUT_MODALITY_CODE`] (`model … cannot take pdf input on
/// this route`): every kind it names, and a file given by its id. Some
/// harnesses keep only an error's message: Claude Code prints `API Error:
/// 400 model … cannot take pdf input on this route`, with no code.
pub const UNSUPPORTED_MEDIA_SAID: &[&str] = &[
    "cannot take audio input on this route",
    "cannot take video input on this route",
    "cannot take pdf input on this route",
    "cannot take image input on this route",
    "cannot take file input on this route",
    "cannot take media input on this route",
    "cannot take file references on this route",
];

/// Words, lowercase, of what else pill-router refuses with
/// [`UNSUPPORTED_INPUT_MODALITY_CODE`]: tools, input items or content parts
/// only one wire carries (`Responses-only tools`, `Anthropic-only content
/// parts and tools`), and a stored prompt or conversation state. No media
/// is in the way, only a target that is off for now (disabled, or paused by
/// a cap): a fresh session is refused the same way, and the session goes on
/// once the target is back.
const UNSUPPORTED_WITHOUT_MEDIA_SAID: &[&str] = &[
    "-only tools",
    "-only input items",
    "-only content parts",
    "a stored prompt",
    "conversation state",
];

/// Whether a turn's error is pill-router's refusal of a media part the
/// model or route cannot take ([`UNSUPPORTED_INPUT_MODALITY_CODE`], or its
/// words alone, [`UNSUPPORTED_MEDIA_SAID`], any case and envelope) and
/// nothing a fresh session would meet too: not the same code for something
/// that is no media ([`UNSUPPORTED_WITHOUT_MEDIA_SAID`]), and with the code
/// and those words taken out (the code holds the permanent word
/// `unsupported`), none of the hub `transient_resume`'s permanent words
/// ([`INVALID_ARGUMENT_PERMANENT`]) and statuses
/// ([`INVALID_ARGUMENT_PERMANENT_STATUSES`]), no limit a wait gets past, no
/// lapsed sign-in, and no `429`, `503` or `529`.
pub fn is_unsupported_input_modality_error(error: &str) -> bool {
    let lower = error.to_lowercase();
    let refusal = || std::iter::once(&UNSUPPORTED_INPUT_MODALITY_CODE).chain(UNSUPPORTED_MEDIA_SAID);
    if !refusal().any(|said| lower.contains(said))
        || UNSUPPORTED_WITHOUT_MEDIA_SAID.iter().any(|said| lower.contains(said))
    {
        return false;
    }
    // A space, so the words either side of the refusal never run together.
    let rest = refusal().fold(lower, |rest, said| rest.replace(said, " "));
    !is_permanent_refusal(&rest)
        && !LIMIT_SAID.iter().any(|said| rest.contains(said))
        && !SIGNIN_SAID.iter().any(|said| rest.contains(said))
        && !["429", "503", "529"]
            .iter()
            .any(|code| names_status_code(&rest, code))
}

/// The code, lowercase, pill-router refuses a request with (`400`) when only
/// a target that is switched off for now could take a part of it
/// ([`UNSUPPORTED_INPUT_MODALITY_CODE`] says why it retires no session).
pub const INPUT_MODALITY_DISABLED_CODE: &str = "input_modality_disabled";

/// pill-router's own words, lowercase, ahead of what it refuses with
/// [`INPUT_MODALITY_DISABLED_CODE`] (`pdf input`, `Anthropic-only content
/// parts`): all that a harness that keeps only an error's message says.
pub const INPUT_MODALITY_DISABLED_SAID: &str = "has no target switched on that can take ";

/// pill-router's own words, lowercase, around what it refuses with
/// [`UNSUPPORTED_INPUT_MODALITY_CODE`], media or not (`cannot take pdf input
/// on this route`, `cannot take conversation state on this route`).
const INPUT_UNSUPPORTED_SAID: (&str, &str) = ("cannot take ", " on this route");

/// The statuses beside pill-router's words that make them another failure's,
/// quoted: a sign-in, a limit or a fault of the server's, never its `400`.
const NOT_INPUT_REFUSED_STATUSES: &[&str] =
    &["401", "402", "403", "404", "413", "429", "500", "502", "503", "504", "529"];

/// Words, lowercase, of a sign-in or an account refused, beside
/// [`SIGNIN_SAID`]: Claude Code's headlines and the statuses' own names.
const NOT_INPUT_REFUSED_SAID: &[&str] = &[
    "authentication failed",
    "failed to authenticate",
    "unauthorized",
    "unauthenticated",
    "forbidden",
    "billing error",
];

/// Whether a turn's error is pill-router refusing the request for what it
/// holds, media or not: a part the model or route cannot take
/// ([`UNSUPPORTED_INPUT_MODALITY_CODE`]), or one only a target switched off
/// for now can ([`INPUT_MODALITY_DISABLED_CODE`]), any case and envelope.
/// The refused request carried the turn's prompt, so a harness that keeps
/// its history as it sends it has that prompt in its session.
///
/// Wider than [`is_unsupported_input_modality_error`], which says whether
/// the session is to be replaced: one refused over tools or a stored state
/// is kept, and holds the prompt all the same.
///
/// A prompt wrongly said to be in the session is never sent again, so words
/// alone are not enough beside another failure's: a limit, a sign-in, a
/// server's fault or a status of theirs may only quote them. The code as
/// pill-router's own JSON says it (`"code":"input_modality_disabled"`) is
/// its answer whatever passing status a harness writes with it, as the hub
/// reads it (`MEDIA_REFUSED`, `pill/crates/hub/src/runner/retry.rs`). The
/// model's name is never read: it is any word (`safety-model`).
pub fn is_input_refused_error(error: &str) -> bool {
    let lower = error.to_lowercase();
    // As JSON, or JSON held in a string of another's.
    let json: String = lower.chars().filter(|c| !c.is_whitespace() && *c != '\\').collect();
    if [INPUT_MODALITY_DISABLED_CODE, UNSUPPORTED_INPUT_MODALITY_CODE]
        .iter()
        .any(|code| json.contains(&format!("\"code\":\"{code}\"")))
    {
        return true;
    }
    input_refused_in_words(&lower)
}

/// [`is_input_refused_error`] by pill-router's words, or a bare code of its
/// own (`unsupported_input_modality` as [`is_unsupported_input_modality_error`]
/// reads it), in lowercase `error`, with nothing of another failure beside
/// them.
fn input_refused_in_words(error: &str) -> bool {
    let (cannot, on_route) = INPUT_UNSUPPORTED_SAID;
    let unsupported = error.match_indices(cannot).filter_map(|(at, _)| {
        let what = error[at + cannot.len()..].lines().next()?;
        let what = &what[..what.find(on_route)?];
        // A short noun of the router's, never a sentence between the two.
        (what.len() <= 64 && what.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == ' ')).then_some(at)
    });
    let mut said: Vec<usize> = error
        .match_indices(INPUT_MODALITY_DISABLED_SAID)
        .map(|(at, _)| at)
        .chain(unsupported)
        .collect();
    if said.is_empty() && !error.contains(INPUT_MODALITY_DISABLED_CODE) && !is_unsupported_input_modality_error(error) {
        return false;
    }
    said.sort_unstable();
    // The rest of the error, without the model each refusal names.
    let mut rest = String::with_capacity(error.len());
    let mut from = 0;
    for at in said {
        let lead = error[from..at].trim_end();
        let name = lead
            .char_indices()
            .rfind(|(_, c)| c.is_whitespace())
            .map_or(0, |(space, c)| space + c.len_utf8());
        rest.push_str(&lead[..name]);
        from = at;
    }
    rest.push_str(&error[from..]);
    ![LIMIT_SAID, SIGNIN_SAID, NOT_INPUT_REFUSED_SAID]
        .iter()
        .any(|words| words.iter().any(|said| rest.contains(said)))
        && !NOT_INPUT_REFUSED_STATUSES
            .iter()
            .any(|code| names_status_code(&rest, code))
}

/// Google's words, lowercase, for a reply its content safety filters
/// blocked. agy streams only `The response was blocked by content safety
/// filters.` as the reply and settles the turn `end_turn`.
pub const CONTENT_BLOCKED_SAID: &str = "the response was blocked by content safety filters";

/// The code the `Done.error` of a turn whose reply was blocked opens with
/// (`content_blocked: Antigravity ended the turn on a provider error: …`).
/// The hub's `content_blocked` (`pill/crates/hub/src/runner/retry.rs`) reads
/// it there: the turn runs again once, then fails as a rejected context.
pub const CONTENT_BLOCKED_CODE: &str = "content_blocked";

/// agy's other words, lowercase, for the same block, after its optional
/// [`MODEL_OUTPUT_ERROR_SAID`]: a full stop or nothing follows, or a colon
/// and why (`: The prompt is blocked due to safety.`).
const OUTPUT_BLOCKED_SAID: &str = "response blocked by content safety filters";

/// How agy opens [`OUTPUT_BLOCKED_SAID`], lowercase.
const MODEL_OUTPUT_ERROR_SAID: &str = "model output error:";

/// The line agy adds below a blocked reply, lowercase, without its full
/// stop: its own instruction to the model, streamed with the error.
const CONTENT_POLICY_FOLLOW_UP: &str = "please provide a response that complies with content policies, or briefly explain to the user why you cannot help with this request";

/// The most words of the reason a content block gives where it is not agy's
/// beyond doubt ([`is_block_reason`]): `The prompt is blocked due to safety`
/// has seven.
const BLOCK_REASON_WORDS: usize = 12;

/// The words, lowercase, Google names a reason for a block with, its codes
/// split at `_` and `-` (`PROHIBITED_CONTENT`, `IMAGE_SAFETY`, `SPII`,
/// `MODEL_ARMOR`): a reason holds one at least ([`is_block_reason`]).
const BLOCK_REASON_SAID: &[&str] = &[
    "armor",
    "blocked",
    "blocklist",
    "civic",
    "copyright",
    "dangerous",
    "explicit",
    "harassment",
    "harmful",
    "hate",
    "jailbreak",
    "language",
    "other",
    "policies",
    "policy",
    "prohibited",
    "recitation",
    "safety",
    "sensitive",
    "sexually",
    "spii",
    "unsafe",
];

/// The words, lowercase, a reason joins [`BLOCK_REASON_SAID`] with, the
/// rest of Google's codes among them (`HARM_CATEGORY_HATE_SPEECH`,
/// `CIVIC_INTEGRITY`): none is a reason alone.
const BLOCK_REASON_JOINS: &[&str] = &[
    "a", "and", "by", "candidate", "category", "content", "due", "filter", "filters", "for", "google", "harm", "image", "in", "input",
    "integrity", "is", "model", "of", "or", "output", "prompt", "reason", "reasons", "request", "response", "settings", "speech", "the",
    "to", "was",
];

/// Whether `why` (lowercase, trimmed), what follows the colon of agy's
/// content block, is a reason. Where `genuine`, both of agy's own lines are
/// there (its `Agent execution error:` and its follow-up), so the text is
/// agy's beyond doubt: any words, however punctuated (`the prompt is blocked
/// due to: safety`, `the response violates google's policies.`).
///
/// Otherwise an agent may have written it, so only a short clause of
/// Google's own words is one ([`BLOCK_REASON_SAID`], [`BLOCK_REASON_JOINS`]:
/// `the prompt is blocked due to safety.`, `recitation`,
/// `prohibited_content`), its full stop optional and no other punctuation,
/// however many spaces between them. Any word of an agent's own account
/// (`fixed`, `done`, `this is a false positive`) rules it out. A reason
/// missed here ends the turn as answered.
fn is_block_reason(why: &str, genuine: bool) -> bool {
    if genuine {
        return why.contains(char::is_alphanumeric);
    }
    let clause = why.strip_suffix('.').unwrap_or(why);
    let words: Vec<&str> = clause.split([' ', '_', '-']).filter(|word| !word.is_empty()).collect();
    words.len() <= BLOCK_REASON_WORDS
        && words.iter().any(|word| BLOCK_REASON_SAID.contains(word))
        && words.iter().all(|word| BLOCK_REASON_SAID.contains(word) || BLOCK_REASON_JOINS.contains(word))
}

/// `text`, trimmed, when it is agy's error-as-reply for a reply (or a
/// prompt) Google's content safety filters blocked and nothing else, at
/// most [`BARE_REFUSAL_CAP`] bytes and with no code fence. Its first line,
/// any case, maybe behind agy's warning sign and its `Agent execution
/// error:`, is one of:
///
/// - exactly [`CONTENT_BLOCKED_SAID`], with or without its full stop;
/// - `response blocked by content safety filters`, maybe behind `model
///   output error:`, with or without its full stop, or with a colon and a
///   reason (`: The prompt is blocked due to safety.`, [`is_block_reason`]):
///   any where agy's wrapper and its follow-up line are both there, else a
///   short one in Google's own words.
///
/// Its only other line, if any, is agy's own follow-up (`Please provide a
/// response that complies with content policies, …`). Prose that quotes or
/// explains it, or goes on after it, never is one.
pub fn bare_content_block(text: &str) -> Option<&str> {
    let text = text.trim();
    if text.len() > BARE_REFUSAL_CAP || text.contains("```") {
        return None;
    }
    let lower = strip_warning_sign(text).to_ascii_lowercase();
    let mut lines = lower.lines().map(str::trim);
    let first = lines.next()?;
    let follow_up = lines.next();
    if lines.next().is_some() || follow_up.is_some_and(|line| line.strip_suffix('.').unwrap_or(line) != CONTENT_POLICY_FOLLOW_UP) {
        return None;
    }
    let wrapper = AGENT_EXECUTION_ERROR_SAID.to_ascii_lowercase();
    let wrapped = first.strip_prefix(wrapper.as_str());
    let said = wrapped.map_or(first, str::trim_start);
    if said.strip_suffix('.').unwrap_or(said) == CONTENT_BLOCKED_SAID {
        return Some(text);
    }
    let said = said.strip_prefix(MODEL_OUTPUT_ERROR_SAID).map_or(said, str::trim_start);
    let after = said.strip_prefix(OUTPUT_BLOCKED_SAID)?;
    let genuine = wrapped.is_some() && follow_up.is_some();
    let blocked = matches!(after, "" | ".") || after.strip_prefix(':').is_some_and(|why| is_block_reason(why.trim(), genuine));
    blocked.then_some(text)
}

/// Whether lowercase `error` holds one of the hub `transient_resume`'s
/// permanent words ([`INVALID_ARGUMENT_PERMANENT`]) or names one of its
/// permanent statuses ([`INVALID_ARGUMENT_PERMANENT_STATUSES`]).
fn is_permanent_refusal(error: &str) -> bool {
    INVALID_ARGUMENT_PERMANENT.iter().any(|said| error.contains(said))
        || INVALID_ARGUMENT_PERMANENT_STATUSES
            .iter()
            .any(|code| names_status_code(error, code))
}

/// agy_acp_server's own words opening an execution error it gave up on and
/// streamed as the reply (`api_errors.format_execution_error`), exactly as
/// it writes them.
pub const AGENT_EXECUTION_ERROR_SAID: &str = "Agent execution error:";

/// How the error of a turn agy ended on an execution error reads between
/// the agent's name and agy's own words ([`agent_execution_error`]). Its
/// `internal error` is the hub `transient_resume`'s own word for a fault a
/// fresh process carrying on from its history most likely gets past: the
/// hub runs the turn again (B69) unless the words after it are permanent.
const AGENT_EXECUTION_ERROR_ENDED: &str = " hit an internal error and ended the turn: ";

/// The `Done.error` of a turn `agent` ended on an execution error `said`
/// (`Agent execution error: could not find doneCh for checkpoint`) it
/// streamed as its reply (B96 follow-up 4).
pub fn agent_execution_error(agent: &str, said: &str) -> String {
    format!("{agent}{AGENT_EXECUTION_ERROR_ENDED}{said}")
}

/// Whether a `Done.error` is one [`agent_execution_error`] wrote.
pub fn is_agent_execution_error(error: &str) -> bool {
    error.find(AGENT_EXECUTION_ERROR_ENDED).is_some_and(|at| {
        error[at + AGENT_EXECUTION_ERROR_ENDED.len()..].starts_with(AGENT_EXECUTION_ERROR_SAID)
    })
}

/// More reply text than this is never agy's bare refusal ([`bare_refusal`]).
pub const BARE_REFUSAL_CAP: usize = 2048;

/// More than this in a whole run of reply text is never agy's bare
/// execution error
/// ([`bare_execution_error`]).
pub const BARE_EXECUTION_ERROR_CAP: usize = 512;

/// `text`, trimmed, when it is agy's error-as-reply for a passing
/// `400 INVALID_ARGUMENT` and nothing else: exactly the API's message
/// (`Request contains an invalid argument`, any case, with or without its
/// full stop), or agy's `Agent execution error: …` wrapping one, on its own,
/// at most [`BARE_REFUSAL_CAP`] bytes. Never a refusal no retry changes
/// ([`is_invalid_argument_error`]).
///
/// B96 follow-up 6: the same for a passing `404 NOT_FOUND`
/// (`Requested entity was not found`, [`ENTITY_NOT_FOUND_SAID`]), on its
/// own or behind `Agent execution error:`, never one no retry changes
/// ([`is_entity_not_found_error`]).
///
/// B96 follow-up 9: the same for Google refusing a file part it could not
/// decode (`The provided file is malformed or corrupted and could not be
/// decoded`, [`FILE_DECODE_SAID`], or `Unable to process input: the file
/// or media data is empty, corrupted, or malformed`, [`MEDIA_DECODE_SAID`]),
/// on its own or behind `Agent execution error:`, never one no retry
/// changes ([`is_file_decode_error`]).
///
/// Google having no capacity for the model right now (`No capacity
/// available for model <model> on the server`, [`bare_capacity_error`])
/// too: a limit the hub's `retryable` waits out (`LIMIT_SAID`), which
/// poisons no session.
///
/// A reply Google's content safety filters blocked ([`bare_content_block`])
/// too: it poisons no session either.
pub fn bare_refusal(text: &str) -> Option<&str> {
    let text = text.trim();
    if text.is_empty() || text.len() > BARE_REFUSAL_CAP {
        return None;
    }
    if bare_capacity_error(text).is_some() || bare_content_block(text).is_some() {
        return Some(text);
    }
    let lower = strip_warning_sign(text).to_lowercase();
    let said = lower.trim_end_matches('.').trim_end();
    let wrapped =
        lower.starts_with(&AGENT_EXECUTION_ERROR_SAID.to_lowercase()) && !text.contains("```");
    let invalid = (said == INVALID_ARGUMENT_SAID
        || (wrapped && lower.contains(INVALID_ARGUMENT_SAID)))
        && is_invalid_argument_error(text);
    let entity = (said == ENTITY_NOT_FOUND_SAID
        || (wrapped && lower.contains(ENTITY_NOT_FOUND_SAID)))
        && is_entity_not_found_error(text);
    let decode = FILE_DECODE_PHRASES
        .iter()
        .any(|phrase| said == *phrase || (wrapped && lower.contains(phrase)))
        && is_file_decode_error(text);
    (invalid || entity || decode).then_some(text)
}

/// `text` without agy's warning sign in front of it: `⚠`, with or without
/// its emoji variation selector (`⚠️`), and the whitespace after it. agy
/// writes some of its own failures that way (`⚠ request failed (code
/// 503): …`, `⚠ failed to construct executor: …`); text with no sign in
/// front is returned as it is, trimmed at its start.
pub fn strip_warning_sign(text: &str) -> &str {
    let text = text.trim_start();
    match text.strip_prefix('\u{26a0}') {
        Some(after) => after.strip_prefix('\u{fe0f}').unwrap_or(after).trim_start(),
        None => text,
    }
}

/// More than this in a whole line is never agy's bare request failure
/// ([`bare_request_failed`]): it carries the gateway's own JSON error
/// body, which runs past [`BARE_REFUSAL_CAP`] when the gateway nests the
/// last upstream error in it.
pub const BARE_REQUEST_FAILED_CAP: usize = 4096;

/// The HTTP statuses of a request failure agy streams as its reply that a
/// wait or a fresh process gets past ([`bare_request_failed`]): a limit
/// (`429`), an overload (`503`, `529`) or a server's own fault (`500`,
/// `502`, `504`).
pub const REQUEST_FAILED_STATUSES: &[&str] = &["429", "500", "502", "503", "504", "529"];

/// How agy's words for a model request that failed open, after its warning
/// sign, lowercase: the status follows, then `):` and the body.
const REQUEST_FAILED_SAID: &str = "request failed (code ";

/// `text`, trimmed, when it is agy's error-as-reply for a model request
/// that failed with a passing status, and nothing else: its warning sign
/// (`⚠` or `⚠️`, required, [`strip_warning_sign`]), maybe behind agy's
/// `Agent execution error:`, then `request failed (code <status>):` (any
/// case) with `<status>` one of [`REQUEST_FAILED_STATUSES`] and a body
/// after it: one line, no code fence, at most [`BARE_REQUEST_FAILED_CAP`]
/// bytes.
///
/// agy (and `antigravity-cli`) streams it as the reply and settles the
/// turn `end_turn` when the gateway it talks to answers that way (`⚠
/// request failed (code 503): {"error":{"message":"every target failed;
/// …"}}`). The status stays in the words, so the hub reads it as the
/// limit or the passing fault it is. Prose that quotes it, a line with no
/// warning sign, a refusal (`code 400`, `code 401`) or a code fence never
/// is one.
pub fn bare_request_failed(text: &str) -> Option<&str> {
    let text = text.trim();
    if text.is_empty()
        || text.len() > BARE_REQUEST_FAILED_CAP
        || text.contains(['\n', '\r'])
        || text.contains("```")
    {
        return None;
    }
    let wrapper = AGENT_EXECUTION_ERROR_SAID.to_ascii_lowercase();
    let lower = text.to_ascii_lowercase();
    let said = lower.strip_prefix(wrapper.as_str()).map_or(lower.as_str(), str::trim_start);
    let signed = strip_warning_sign(said);
    if signed.len() == said.len() {
        return None;
    }
    let rest = signed.strip_prefix(REQUEST_FAILED_SAID)?;
    let status = REQUEST_FAILED_STATUSES.iter().find(|code| rest.starts_with(**code))?;
    let body = rest[status.len()..].strip_prefix("):")?;
    (!body.trim().is_empty()).then_some(text)
}

/// How agy's words for a model reply stream that opened with a raw HTTP
/// answer instead of a chunk begin, lowercase, after its `Agent execution
/// error:`: that answer's status line follows, then its header lines. Go
/// wraps the error in itself, so the whole of it may be said again after
/// `: `.
const INVALID_STREAM_CHUNK_SAID: &str = "iterateresponsestream: invalid stream chunk: ";

/// The most words, and bytes, a status line's reason phrase holds
/// ([`stream_chunk_status`]): `Internal Server Error`, `Web server is down`.
const REASON_PHRASE_WORDS: usize = 4;
const REASON_PHRASE_CAP: usize = 40;

/// HTTP header names, lowercase, a gateway's failed answer carries: a line
/// opening with any other word and a colon (`Note: …`) is the agent's own
/// ([`is_answer_header`]).
const ANSWER_HEADERS: &[&str] = &[
    "accept-ranges",
    "age",
    "alt-svc",
    "cache-control",
    "connection",
    "date",
    "etag",
    "expires",
    "keep-alive",
    "last-modified",
    "nel",
    "permissions-policy",
    "pragma",
    "proxy-authenticate",
    "proxy-connection",
    "proxy-status",
    "ratelimit",
    "referrer-policy",
    "report-to",
    "reporting-endpoints",
    "request-id",
    "retry-after",
    "server",
    "server-timing",
    "set-cookie",
    "strict-transport-security",
    "timing-allow-origin",
    "trailer",
    "transfer-encoding",
    "upgrade",
    "vary",
    "via",
    "www-authenticate",
];

/// Families of header names, lowercase, read as [`ANSWER_HEADERS`] are.
const ANSWER_HEADER_FAMILIES: &[&str] = &["access-control-", "anthropic-", "cf-", "content-", "cross-origin-", "ratelimit-", "x-"];

/// Whether `line` (lowercase) is a header of a gateway's HTTP answer:
/// `<name>:` with a name of [`ANSWER_HEADERS`] or [`ANSWER_HEADER_FAMILIES`],
/// and its value; or `link:` with its target in angle brackets, as every
/// `Link` header has it (`Link: see the docs` is the agent's own).
fn is_answer_header(line: &str) -> bool {
    let Some((name, value)) = line.split_once(':') else { return false };
    if name == "link" {
        return value.trim_start().starts_with('<') && value.contains('>');
    }
    name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        && (ANSWER_HEADERS.contains(&name)
            || ANSWER_HEADER_FAMILIES.iter().any(|family| name.strip_prefix(family).is_some_and(|rest| !rest.is_empty())))
}

/// The passing status ([`REQUEST_FAILED_STATUSES`]) of `line` (lowercase)
/// when it is an HTTP status line and nothing else: `http/1.0 502 bad
/// gateway`, its version `1.0`, `1.1`, `2` or the like, its reason phrase
/// optional and at most a few plain words (`GATEWAY_TIMEOUT` among them), or
/// the `<none>` of a status with no name.
fn stream_chunk_status(line: &str) -> Option<&'static str> {
    let (version, rest) = line.strip_prefix("http/")?.split_once(' ')?;
    let (major, minor) = version.split_once('.').unwrap_or((version, "0"));
    let numbered = [major, minor].iter().all(|part| part.len() == 1 && part.bytes().all(|b| b.is_ascii_digit()));
    let status = REQUEST_FAILED_STATUSES.iter().find(|code| rest.starts_with(**code))?;
    let reason = &rest[status.len()..];
    let phrase = reason.is_empty()
        || reason == " <none>"
        || (reason.starts_with(' ')
            && reason.len() <= REASON_PHRASE_CAP
            && reason.split_whitespace().count() <= REASON_PHRASE_WORDS
            && reason.bytes().all(|b| b.is_ascii_alphabetic() || matches!(b, b' ' | b'-' | b'_')));
    (numbered && phrase).then_some(*status)
}

/// `text`, trimmed, when it is agy's error-as-reply for a model reply
/// stream its gateway answered with a passing HTTP failure, and nothing
/// else: `Agent execution error: iterateResponseStream: invalid stream
/// chunk: HTTP/1.0 502 Bad Gateway` (any case, maybe behind agy's warning
/// sign), its status one of [`REQUEST_FAILED_STATUSES`], then that answer's
/// header lines (`\r\n` or `\n`, [`is_answer_header`]), if any; and the
/// same said again after `: `, as Go wraps the error, any number of times,
/// always of the same status. At most [`BARE_REQUEST_FAILED_CAP`] bytes, no
/// code fence.
///
/// agy streams it as the reply, after tool calls too, and settles the turn
/// `end_turn`. The status stays in the words, so the hub reads it as the
/// limit or the passing fault it is, and it poisons no session. A blank
/// line, any line that is no header, a refusal (`400`, `401`, `403`), or
/// prose before or after it, and it never is one.
pub fn bare_invalid_stream_chunk(text: &str) -> Option<&str> {
    let text = text.trim();
    if text.len() > BARE_REQUEST_FAILED_CAP || text.contains("```") {
        return None;
    }
    let lower = strip_warning_sign(text).to_ascii_lowercase();
    let said = lower.strip_prefix(AGENT_EXECUTION_ERROR_SAID.to_ascii_lowercase().as_str())?.trim_start();
    let mut answers = said.strip_prefix(INVALID_STREAM_CHUNK_SAID)?.split(INVALID_STREAM_CHUNK_SAID).peekable();
    let mut status = None;
    while let Some(answer) = answers.next() {
        // What another follows ends in the `: ` Go joins them with.
        let answer = if answers.peek().is_some() { answer.strip_suffix(": ")? } else { answer };
        let mut lines = answer.lines();
        let this = stream_chunk_status(lines.next()?.trim_end())?;
        if *status.get_or_insert(this) != this || !lines.all(is_answer_header) {
            return None;
        }
    }
    Some(text)
}

/// How Google's words for a model it has no capacity to serve right now
/// open, lowercase: the model's name follows, then [`NO_CAPACITY_ON_SERVER`].
const NO_CAPACITY_SAID: &str = "no capacity available for model ";

/// How Google's words for a model it has no capacity for close, lowercase.
const NO_CAPACITY_ON_SERVER: &str = " on the server";

/// A longer model name than this is never one Google names in its
/// capacity error ([`bare_capacity_error`]).
const NO_CAPACITY_MODEL_CAP: usize = 128;

/// `text`, trimmed, when it is agy's error-as-reply for Google having no
/// capacity for the model right now and nothing else: exactly `No capacity
/// available for model <model> on the server` (any case, with or without
/// its full stop), on its own or behind agy's `Agent execution error:`, one
/// line with no code fence, at most [`BARE_REFUSAL_CAP`] bytes, maybe
/// after agy's warning sign ([`strip_warning_sign`]). `<model>`
/// is one name: ASCII letters, digits and `-_./:@`, at most
/// `NO_CAPACITY_MODEL_CAP` bytes. agy_acp_server streams it as the reply,
/// with or without a tool call before it, and settles the turn `end_turn`;
/// its `no capacity` is a limit the hub waits out (`LIMIT_SAID`). Prose
/// that quotes or explains it never is one.
pub fn bare_capacity_error(text: &str) -> Option<&str> {
    let text = text.trim();
    if text.is_empty()
        || text.len() > BARE_REFUSAL_CAP
        || text.contains(['\n', '\r'])
        || text.contains("```")
    {
        return None;
    }
    let lower = strip_warning_sign(text).to_ascii_lowercase();
    let wrapper = AGENT_EXECUTION_ERROR_SAID.to_ascii_lowercase();
    let said = lower.strip_prefix(wrapper.as_str()).map_or(lower.as_str(), str::trim_start);
    let said = said.strip_suffix('.').unwrap_or(said);
    let model = said.strip_prefix(NO_CAPACITY_SAID)?.strip_suffix(NO_CAPACITY_ON_SERVER)?;
    let named = !model.is_empty()
        && model.len() <= NO_CAPACITY_MODEL_CAP
        && model.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_./:@".contains(&b));
    named.then_some(text)
}

/// `text`, trimmed, when it is agy's bare execution error and nothing
/// else: one line, opening with exactly [`AGENT_EXECUTION_ERROR_SAID`] and
/// something after it, no backtick, at most [`BARE_EXECUTION_ERROR_CAP`]
/// bytes.
pub fn bare_execution_error(text: &str) -> Option<&str> {
    let text = text.trim();
    let said = text.strip_prefix(AGENT_EXECUTION_ERROR_SAID)?;
    let plain = !said.trim().is_empty()
        && text.len() <= BARE_EXECUTION_ERROR_CAP
        && !text.contains(['\n', '\r', '`']);
    plain.then_some(text)
}

/// How agy's words for an MCP server that failed to start begin (B97),
/// lowercase: its name follows, quoted, then [`MCP_FAILED_TO_INITIALIZE`].
const MCP_SERVER_SAID: &str = "the mcp server '";

/// What follows the quoted name of an MCP server that failed to start.
const MCP_FAILED_TO_INITIALIZE: &str = "' failed to initialize";

/// The other way agy says an MCP server failed to start, lowercase.
const MCP_LOAD_FAILED: &str = "mcp load failed for ";

/// How agy closes its words for an MCP server that failed to start,
/// lowercase: nothing of its own follows them.
const MCP_FIX_IT: &str =
    "fix the mcp server, or remove it from your configuration and start a new session, to continue";

/// The longest MCP server name read out of agy's words for one that failed
/// to start ([`mcp_init_failure_info`]).
pub const MCP_SERVER_NAME_CAP: usize = 128;

/// The MCP servers a run's agent always gets from Pill itself: the node's
/// own tools (`pill`) and the engine's (`zeron`). One of them failing to
/// start fails the turn; it is never left out of a run.
pub const CORE_MCP_SERVERS: &[&str] = &["pill", "zeron"];

/// Whether `name` is one of Pill's own MCP servers ([`CORE_MCP_SERVERS`]).
pub fn is_core_mcp_server(name: &str) -> bool {
    CORE_MCP_SERVERS.contains(&name)
}

/// How the Go MCP SDK's cause opens, lowercase, in its bare `MCP load
/// failed for <name>: <cause>` ([`mcp_init_failure_info`]): the request it
/// was making (`calling "initialize": …`) or the transport or process it
/// could not reach (`fork/exec …`, `exec: …`, `dial …`, `read: …`,
/// `write: …`, `Post "…"`, `Get "…"`), or the tool list it could not get
/// (`failed to get tools: …`). An agent's own sentence after the
/// name (`docs: it is down, so I carried on`) never opens so.
const MCP_SDK_CAUSE_OPENS: &[&str] = &[
    "calling \"",
    "fork/exec ",
    "exec: ",
    "dial ",
    "read: ",
    "write: ",
    "post \"",
    "get \"",
    "failed to get tools: ",
];

/// agy's error-as-reply for an MCP server that failed to start
/// ([`mcp_init_failure_info`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpInitFailure {
    /// The server's name, as the run gave it to agy.
    pub server: String,
    /// It failed for a passing reason ([`is_transient_mcp_init_error`]).
    pub transient: bool,
}

/// Whether `name` is a server name agy could have written after
/// `MCP load failed for `: ASCII letters, digits and `-_.@/`, at most
/// [`MCP_SERVER_NAME_CAP`] bytes.
fn mcp_server_token(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MCP_SERVER_NAME_CAP
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.@/".contains(&b))
}

/// What `text`, trimmed, says when it is agy's error-as-reply for an MCP
/// server that failed to start, whatever the cause, and nothing else: the
/// server's name and whether the cause is a passing one. One paragraph, no
/// code fence, at most [`BARE_REFUSAL_CAP`] bytes, in one of the three
/// shapes agy writes it:
///
/// 1. its own message (`mcp_load_failed_message`), one line that starts
///    `The MCP server '<name>' failed to initialize` and ends with its
///    remedy, `Fix the MCP server, … to continue.` (`MCP_FIX_IT`), maybe
///    behind `Agent execution error:` or agy's warning sign
///    ([`strip_warning_sign`]);
/// 2. the SDK's raw `MCP load failed for <name>: …` behind `Agent execution
///    error:` (`format_execution_error`);
/// 3. the SDK's raw words on their own, on one line, their cause in the
///    SDK's own words (`MCP_SDK_CAUSE_OPENS`; redpill.25: `MCP load
///    failed for me-rowan-flighty: calling "initialize": this MCP server's
///    session ended before it answered`).
///
/// In the SDK's shapes `<name>` is one server token ([`MCP_SERVER_NAME_CAP`],
/// ASCII letters, digits and `-_.@/`) followed by `:` and the cause. An
/// agent's own line that starts with agy's words never ends with its remedy
/// on that one line, and prose that names such an error, quotes it, or goes
/// on after it never is one.
pub fn mcp_init_failure_info(text: &str) -> Option<McpInitFailure> {
    // agy may set its warning sign in front ([`strip_warning_sign`]); the
    // cause's read sees the same trimmed words the parse does.
    let text = strip_warning_sign(text.trim());
    let (server, _cause) = mcp_init_failure_parts(text)?;
    Some(McpInitFailure {
        server: server.to_owned(),
        transient: is_transient_mcp_init_error(text),
    })
}

/// [`mcp_init_failure_info`]'s parse: the server's name and the cause agy
/// gave, both cut out of `text`, trimmed and without agy's warning sign
/// ([`strip_warning_sign`]). The cause is what follows the name's own
/// words, never the name: after `<name>' failed to initialize` up to agy's
/// remedy ([`MCP_FIX_IT`]) in shape 1, after `MCP load failed for <name>:`
/// in shapes 2 and 3.
fn mcp_init_failure_parts(text: &str) -> Option<(&str, &str)> {
    // agy may set its warning sign in front ([`strip_warning_sign`]).
    let text = strip_warning_sign(text.trim());
    if text.is_empty()
        || text.len() > BARE_REFUSAL_CAP
        || text.contains("```")
        || text.contains("\n\n")
        || text.contains("\r\n\r\n")
    {
        return None;
    }
    // ASCII lowercase keeps every byte where it was: the name is cut out of
    // `text` at the same offsets.
    let lower = text.to_ascii_lowercase();
    let wrapper = AGENT_EXECUTION_ERROR_SAID.to_ascii_lowercase();
    let wrapped = lower.strip_prefix(wrapper.as_str()).map(str::trim_start);
    let said = wrapped.unwrap_or(lower.as_str());
    let at = lower.len() - said.len();
    let parts = if let Some(rest) = said.strip_prefix(MCP_SERVER_SAID) {
        let end = rest.find(MCP_FAILED_TO_INITIALIZE)?;
        let name = &text[at + MCP_SERVER_SAID.len()..][..end];
        let named = !name.is_empty()
            && name.len() <= MCP_SERVER_NAME_CAP
            && !name.contains(['\'', '\n', '\r'])
            && !name.chars().any(char::is_control);
        // agy's own message is one line closed by its remedy, nothing of
        // the agent's own after it.
        let fix = lower.find(MCP_FIX_IT)?;
        let closed = lower[fix + MCP_FIX_IT.len()..].trim_end_matches('.').trim().is_empty();
        if !named || !closed || text.contains(['\n', '\r']) {
            return None;
        }
        // Between the name's own words and the remedy, wherever the remedy
        // is found (never inside the name, which holds no `'`).
        let from = at + MCP_SERVER_SAID.len() + end + MCP_FAILED_TO_INITIALIZE.len();
        let cause = text.get(from..fix.max(from)).unwrap_or_default();
        (name, cause.trim())
    } else {
        let rest = said.strip_prefix(MCP_LOAD_FAILED)?;
        let end = rest.find(':')?;
        let name = &text[at + MCP_LOAD_FAILED.len()..][..end];
        let cause = rest[end + 1..].trim();
        // Unwrapped, it is agy's only on one line, its cause in the Go
        // SDK's own words.
        let bare = wrapped.is_none();
        let sdks = !bare
            || (!text.contains(['\n', '\r'])
                && MCP_SDK_CAUSE_OPENS.iter().any(|opens| cause.starts_with(opens)));
        if !mcp_server_token(name) || cause.is_empty() || !sdks {
            return None;
        }
        let from = at + MCP_LOAD_FAILED.len() + end + 1;
        (name, text[from..].trim())
    };
    Some(parts)
}

/// `text`, trimmed, when it is agy's error-as-reply for an MCP server that
/// failed to start, for any cause, and nothing else
/// ([`mcp_init_failure_info`]). The ACP harness fails the turn on it as on
/// a refusal (B97, and since the optional-server skip a permanent cause
/// too: no MCP start failure ever completes as the agent's answer); the
/// engine leaves it out of a fresh session's replay
/// ([`is_bare_provider_error`]).
pub fn bare_mcp_init_failure(text: &str) -> Option<&str> {
    mcp_init_failure_info(text).map(|_| text.trim())
}

/// The MCP start failure a turn's error carries, when it carries one
/// ([`mcp_init_failure_info`]) on its first line, the harness's own
/// headline: at its start or after the harness's own words for it
/// (`Antigravity ended the turn on a provider error: <agy's words>`).
pub fn mcp_init_failure_in_error(error: &str) -> Option<McpInitFailure> {
    mcp_init_failure_headline(error).and_then(mcp_init_failure_info)
}

/// Where on a turn error's headline its MCP start failure begins
/// ([`mcp_init_failure_in_error`]): the headline from there on. agy's
/// words open the headline or follow a space, maybe behind its warning
/// sign and any whitespace after it on that line, or none, as
/// [`strip_warning_sign`] reads a reply (`⚠ The MCP server …`,
/// `⚠️The MCP server …`).
fn mcp_init_failure_headline(error: &str) -> Option<&str> {
    let headline = error.lines().next().unwrap_or_default();
    let lower = headline.to_ascii_lowercase();
    let wrapper = AGENT_EXECUTION_ERROR_SAID.to_ascii_lowercase();
    let opens = |at: usize| {
        let before = lower[..at].trim_end();
        let before = before.strip_suffix('\u{fe0f}').unwrap_or(before);
        let before = before.strip_suffix('\u{26a0}').unwrap_or(before);
        before.is_empty() || before.ends_with(' ') || lower[..at].ends_with(' ')
    };
    let mut starts: Vec<usize> = [wrapper.as_str(), MCP_SERVER_SAID, MCP_LOAD_FAILED]
        .iter()
        .flat_map(|said| lower.match_indices(*said).map(|(at, _)| at))
        .filter(|at| opens(*at))
        .collect();
    starts.sort_unstable();
    starts
        .into_iter()
        .map(|at| &headline[at..])
        .find(|said| mcp_init_failure_parts(said).is_some())
}

/// Whether a turn's error carries an MCP start failure
/// ([`mcp_init_failure_in_error`]) whose cause is Go's cancelled context
/// (`context canceled`, or `context cancelled`, any ASCII case) and
/// nothing the server's name says: agy aborts loading a server that way
/// when a `session/cancel` reaches it mid-start. Where the cancel was Pill's
/// own (a steer's preempt), the ACP harness reads it as no failure of the
/// server (#31717). Never true for a non-MCP error, a refusal, a timeout,
/// `EOF`, an auth failure, or a server merely named so that failed for
/// another cause. The failure's other reads ([`mcp_init_failure_in_error`],
/// [`is_transient_mcp_init_error`]) are untouched by it.
pub fn is_cancelled_mcp_init_error(error: &str) -> bool {
    mcp_init_failure_headline(error)
        .and_then(mcp_init_failure_parts)
        .is_some_and(|(_, cause)| {
            let cause = cause.to_ascii_lowercase();
            cause.contains("context canceled") || cause.contains("context cancelled")
        })
}

/// Whether a reply's text is agy's own failure and nothing else: its bare
/// refusal ([`bare_refusal`]: a passing `400 INVALID_ARGUMENT` or `404
/// NOT_FOUND`, Google's file-decode `400` (B96 follow-up 9), Google
/// having no capacity for the model, or a reply its content safety filters
/// blocked), its bare
/// execution error ([`bare_execution_error`]), its bare executor fault
/// ([`bare_executor_fault`], B129), its request failure with a passing
/// status behind its warning sign ([`bare_request_failed`]), its reply
/// stream answered with a passing HTTP failure
/// ([`bare_invalid_stream_chunk`]), its harness connection lost for good
/// or its harness process dead under the prompt ([`bare_harness_loss`], its
/// stderr dump with it), or (B97) its
/// words for an MCP server that failed to start ([`bare_mcp_init_failure`],
/// any cause).
///
/// The ACP harness fails a turn on a bare refusal, execution error or MCP
/// start failure when the reply's last run of text is one, after tool
/// calls too, and on a bare executor fault or a lost connection only in a
/// message with no tool call. The engine leaves the text a reply ends on, after its last tool
/// call (or its whole text, with none), out of the history it replays to a
/// fresh session when it is one (B96 follow-up 4 for a tool-free reply,
/// follow-up 7 after tool calls), so the new session never sees (and
/// copies) the dead turns' words.
pub fn is_bare_provider_error(text: &str) -> bool {
    bare_refusal(text).is_some()
        || bare_execution_error(text).is_some()
        || bare_executor_fault(text).is_some()
        || bare_request_failed(text).is_some()
        || bare_invalid_stream_chunk(text).is_some()
        || bare_harness_loss(text).is_some()
        || bare_mcp_init_failure(text).is_some()
}

/// The most of one line read on its own below the agent's prose
/// ([`trailing_refusal_line`]): agy's longest one-line error, its request
/// failure with the gateway's JSON body in it
/// ([`BARE_REQUEST_FAILED_CAP`]), and room past it for the indentation and
/// `\r` a line carries untrimmed, which the readers trim.
///
/// It bounds the whole line an inline read takes too
/// ([`inline_request_failed_at`]): the agent's prose and the failure glued
/// onto it together, so a long line of prose with a short failure on its
/// end is never read.
pub const TRAILING_REFUSAL_LINE_CAP: usize = BARE_REQUEST_FAILED_CAP + 64;

/// One `raw_line` of a reply (as split on `\n`, untrimmed), trimmed, when
/// it is agy's error-as-reply read on its own last line below the agent's
/// own prose: only the one-line shapes no agent writes as a line of its
/// own. A failed request with a passing status ([`bare_request_failed`])
/// or Google having no capacity ([`bare_capacity_error`]), indented or
/// not; Google's exact invalid-argument sentence ([`INVALID_ARGUMENT_SAID`]),
/// its exact content-block sentence ([`CONTENT_BLOCKED_SAID`])
/// or one of its exact file-decode sentences ([`FILE_DECODE_PHRASES`],
/// never one no retry changes, [`is_file_decode_error`]) only unindented,
/// as agy_acp_server streams Google's message: indented, they are a list
/// item's continuation, an indented code block or the agent quoting them.
/// Any case, the full stop optional, maybe behind agy's warning sign.
///
/// Never past [`TRAILING_REFUSAL_LINE_CAP`] bytes, quoted (`>`), a code
/// fence, anything behind `Agent execution error:`, a `Requested entity
/// was not found.` (a tool's own 404 an agent may quote), an MCP server's
/// failure or an execution error, whose words an agent reporting one
/// writes alike. Whether the line sits below prose and outside a fence is
/// the caller's to tell ([`split_trailing_provider_error`]).
///
/// A failed request glued onto the end of the agent's own line, with no
/// break before it, is read too: agy_acp_server streams its warning right
/// after the prose it had streamed (`…on the delta.⚠ request failed (code
/// 502): …`). Only that shape, only with the warning sign touching the
/// prose ([`inline_request_failed_at`]); the suffix is returned, from its
/// warning sign on.
pub fn trailing_refusal_line(raw_line: &str) -> Option<&str> {
    trailing_refusal_at(raw_line).map(|(_, said)| said)
}

/// [`trailing_refusal_line`]'s error, with the byte offset in `raw_line`
/// it starts at: where the line's own words start, or where the failed
/// request glued onto prose does ([`inline_request_failed_at`]).
fn trailing_refusal_at(raw_line: &str) -> Option<(usize, &str)> {
    if raw_line.len() > TRAILING_REFUSAL_LINE_CAP || raw_line.contains('\n') {
        return None;
    }
    let at = raw_line.len() - raw_line.trim_start().len();
    trailing_refusal_own_line(raw_line)
        .map(|said| (at, said))
        .or_else(|| inline_request_failed_at(raw_line))
}

/// What the agent's prose may end on, right before agy's warning sign, for
/// the failed request after it to be agy's own ([`inline_request_failed_at`]),
/// besides a letter or digit in any script or a pictograph
/// ([`is_inline_prose_emoji`]): sentence-final or closing punctuation (`.`,
/// `!`, `?`, `)`, `}`, `…`, `%`, their full-width forms `。 ！ ？ ） ｝ ．
/// ％`, the CJK closing brackets `」 』 】 〕 〉 》`, the Devanagari danda
/// `।`, the Arabic question mark `؟`, the Urdu full stop `۔` and the Greek
/// question mark `;`). Anything else (a colon, a dash, a slash, a
/// semicolon, an opening quote or bracket, `[agy]`'s closing bracket)
/// introduces words the agent quotes.
const INLINE_PROSE_ENDS: &[char] = &[
    '.', '!', '?', ')', '}', '%', '\u{2026}', '\u{3002}', '\u{ff01}', '\u{ff1f}', '\u{ff09}', '\u{ff5d}', '\u{ff0e}',
    '\u{ff05}', '\u{300d}', '\u{300f}', '\u{3011}', '\u{3015}', '\u{3009}', '\u{300b}', '\u{0964}', '\u{061f}',
    '\u{06d4}', '\u{037e}',
];

/// Markdown and quote delimiters the agent's prose may end on when they
/// close a span of its own on prose (`` `agent.rs` ``, `**APPROVE**`,
/// `"foo.rs"`, `~~old~~`), never when they open one
/// ([`inline_prose_ends`]). A table row's last `|` is read apart.
const INLINE_CLOSERS: &[char] = &['`', '*', '_', '~', '"', '\'', '\u{201d}', '\u{2019}'];

/// Whether `c` is a pictograph the agent may end its prose on (`All green
/// ✅`, `Ship it 🚀`, `Done ✔️`, `Nice ⭐`, `🇪🇪`, `1️⃣`): the emoji
/// planes `U+1F000..=U+1FAFF` (regional-indicator flags included), the
/// miscellaneous symbols and dingbats `U+2600..=U+27BF` (`⚡ ❤ ☑ ✨`), the
/// watch and hourglass `⌚ ⌛`, the media controls, clocks and hourglass
/// `⏩..⏺` (`⏩ ⏰ ⏳ ⏸`), `⬛ ⬜ ⭐ ⭕`, and the keycap combining mark
/// `U+20E3`. Never agy's own warning sign (`⚠`), nor the symbols that
/// quote, point at or introduce words: the ornamental quotes
/// `U+275B..=U+2760` (`❛ ❜ ❝ ❞ ❟ ❠`) and brackets `U+2768..=U+2775`
/// (`❨ ❩ … ❴ ❵`), openers and closers alike; the pointing hands
/// `U+261A..=U+261F` (`☚ ☛ ☜ ☝ ☞ ☟`); the media triangles
/// `U+23F4..=U+23F7` (`⏴ ⏵ ⏶ ⏷`); and the whole dingbat arrow block
/// `U+2794..=U+27BF` (`➔ ➡ ➤`, the heavy `➕ ➖ ➗` among it) but the loops
/// `➰ ➿`.
fn is_inline_prose_emoji(c: char) -> bool {
    match c {
        '\u{26a0}'
        | '\u{261a}'..='\u{261f}'
        | '\u{23f4}'..='\u{23f7}'
        | '\u{275b}'..='\u{2760}'
        | '\u{2768}'..='\u{2775}' => false,
        '\u{2794}'..='\u{27bf}' => matches!(c, '\u{27b0}' | '\u{27bf}'),
        '\u{1f000}'..='\u{1faff}'
        | '\u{2600}'..='\u{27bf}'
        | '\u{231a}'..='\u{231b}'
        | '\u{23e9}'..='\u{23fa}'
        | '\u{2b1b}'..='\u{2b1c}'
        | '\u{2b50}'
        | '\u{2b55}'
        | '\u{20e3}' => true,
        _ => false,
    }
}

/// Whether `s` ends the agent's own words, a closing delimiter run aside
/// ([`inline_prose_ends`]): on a letter or digit in any script, sentence-final
/// or closing punctuation ([`INLINE_PROSE_ENDS`]), or a pictograph, its
/// emoji variation selector `U+FE0F` peeled once for the pictograph alone
/// ([`is_inline_prose_emoji`]: `Done ✔️`, never `.️` nor `⚠️`).
fn inline_prose_ends_on(s: &str) -> bool {
    let mut back = s.chars().rev();
    match back.next() {
        Some('\u{fe0f}') => back.next().is_some_and(is_inline_prose_emoji),
        Some(c) => c.is_alphanumeric() || INLINE_PROSE_ENDS.contains(&c) || is_inline_prose_emoji(c),
        None => false,
    }
}

/// Whether `prose` leaves a typographic quote open: its last opening quote
/// comes after the last that closes it (`“…”`, `‘…’`, `「…」`, `『…』`,
/// `«…»`, and the German `„…“` or `„…”`, whose `“` closes the `„` it
/// follows, never opening an English quote, and its single `‚…‘`, whose
/// `‘` likewise closes the `‚` it follows: `„Ich habe ‚Fertig‘
/// geschrieben.“` reads closed). A `’` closes the `‚` too, as Dutch,
/// Polish and Croatian write it (`‚klaar’`), but not where it is an
/// apostrophe: between two letters or digits (`‚hab’s‘` closes on its
/// `‘`), or after whitespace or the `‚` itself, where no quote closes
/// (`‚dat ’t klaar is’`, `‚’s geht‘`). One ending a word (`‚hab’ es‘`) is
/// taken for the closer, so a failure still inside that quote is read as
/// agy's (`‚die Jungs’ sagten: Fertig.⚠`). An English `‘` it closes
/// anywhere (`‘don’t` reads closed). A `‚` right after a letter or digit
/// opens nothing: it is a comma lookalike (`Note‚ it`) or mojibake
/// (`â‚¬5`); nor does one right after another `‚` (`COâ‚‚`, a mojibake
/// `CO₂`). A `‘` typed as an apostrophe (`don‘t`, or `‚hab‘s‘`, whose
/// first `‘` closes the `‚`) opens an English quote, so the prose reads
/// open and its warning sign is never split off. A `»` before any `«`
/// opens the reversed `»…«` instead, and a lone one is a breadcrumb's
/// (`Settings » General`). A straight `'` is never paired (`don't`).
fn inline_typographic_quote_open(prose: &str) -> bool {
    let (mut english, mut single, mut german, mut german_single) = (false, false, false, false);
    let (mut corner, mut white_corner) = (false, false);
    let (mut guillemet, mut reversed) = (false, false);
    let mut prev: Option<char> = None;
    let mut chars = prose.chars().peekable();
    while let Some(c) = chars.next() {
        let after_word = prev.is_some_and(char::is_alphanumeric);
        let in_word = after_word && chars.peek().is_some_and(|next| next.is_alphanumeric());
        let after_low = prev == Some('\u{201a}');
        let starts_word = after_low || prev.is_some_and(char::is_whitespace);
        match c {
            '\u{201e}' => german = true,
            '\u{201c}' if german => german = false,
            '\u{201c}' => english = true,
            '\u{201d}' if english => english = false,
            '\u{201d}' => german = false,
            '\u{201a}' if !after_word && !after_low => german_single = true,
            '\u{2018}' if german_single => german_single = false,
            '\u{2018}' => single = true,
            '\u{2019}' if german_single && !in_word && !starts_word => german_single = false,
            '\u{2019}' => single = false,
            '\u{300c}' => corner = true,
            '\u{300d}' => corner = false,
            '\u{300e}' => white_corner = true,
            '\u{300f}' => white_corner = false,
            '\u{ab}' if reversed => reversed = false,
            '\u{ab}' => guillemet = true,
            '\u{bb}' if guillemet => guillemet = false,
            '\u{bb}' => reversed = true,
            _ => {}
        }
        prev = Some(c);
    }
    english || single || german || german_single || corner || white_corner || guillemet
}

/// Whether `prose` (the line up to agy's warning sign) ends the agent's
/// own words, so the warning sign touching it is agy's
/// ([`inline_request_failed_at`]): it ends on them ([`inline_prose_ends_on`]:
/// a letter or digit in any script, sentence-final or closing punctuation,
/// a pictograph with or without `U+FE0F`), or on a closing delimiter run
/// ([`INLINE_CLOSERS`]) right after one of those, as CommonMark reads a
/// closer: `` `agent.rs`⚠ ``, `**APPROVE**⚠`, `"foo.rs"⚠`, `**Done ✔️**⚠`.
/// A run after whitespace or other punctuation opens a span (`` `⚠ ``,
/// `**⚠`, `"⚠`, `("⚠`, `⚠️**⚠`), and an open code span, straight double
/// quote or typographic quote anywhere before the sign is the agent
/// quoting, whatever it ends on (`It said "Done.⚠`, `It said “Done.⚠`,
/// `「完了⚠`: [`inline_typographic_quote_open`]). A `|` is a table row's
/// last, the row opening with one: `| 195/195 |⚠`.
fn inline_prose_ends(prose: &str) -> bool {
    let Some(lead) = prose.chars().next_back() else {
        return false;
    };
    if prose.matches('`').count() % 2 == 1
        || prose.matches('"').count() % 2 == 1
        || inline_typographic_quote_open(prose)
    {
        return false;
    }
    if inline_prose_ends_on(prose) {
        return true;
    }
    if lead == '|' {
        return prose.trim_start().starts_with('|');
    }
    if !INLINE_CLOSERS.contains(&lead) {
        return false;
    }
    inline_prose_ends_on(prose.trim_end_matches(INLINE_CLOSERS))
}

/// Whether `line` opens or closes a code fence (```` ``` ```` or `~~~`),
/// in a list item too (`- ```bash`, `1. ~~~`, nested ones), past its
/// indentation: the line walkers of the engine's split
/// ([`split_trailing_provider_error`]), its inline reading
/// (`inline_request_failed_at`) and the ACP harness's last run of text
/// read it alike, so a line inside a list item's fence is the agent's own
/// in all three. A backtick fence's info string holds no backtick, as
/// CommonMark reads one: ```` ```rust``` is inline code ```` (in a list
/// item too) is an inline code span on prose, never a fence.
pub fn is_code_fence_line(line: &str) -> bool {
    let opened = past_list_markers(line);
    opened.strip_prefix("```").is_some_and(|info| !info.trim_start_matches('`').contains('`'))
        || opened.starts_with("~~~")
}

/// `line` past the list markers that open it (`- `, `* `, `+ `, `1. `,
/// `1) `), nested ones too, trimmed at its start: a quote or a fence in a
/// list item is one all the same.
fn past_list_markers(line: &str) -> &str {
    let mut rest = line.trim_start();
    loop {
        let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        let after = rest
            .strip_prefix(['-', '*', '+'])
            .or_else(|| (1..=9).contains(&digits).then(|| rest[digits..].strip_prefix(['.', ')'])).flatten());
        match after {
            Some(after) if after.starts_with([' ', '\t']) => rest = after.trim_start(),
            _ => return rest,
        }
    }
}

/// Where a failed request ([`bare_request_failed`]) glued onto the end of
/// the agent's prose on `raw_line` starts, and its words: `(offset, said)`.
/// agy_acp_server streams its warning straight after the prose it had
/// streamed, with no line break: `…on the delta.⚠ request failed (code
/// 502): …`. Read only when its warning sign (`⚠` or `⚠️`) touches prose
/// that ends the agent's own words ([`inline_prose_ends`]: a letter or
/// digit in any script; sentence-final or closing punctuation, `%` and `}`
/// and the CJK closing brackets among it ([`INLINE_PROSE_ENDS`]); a
/// pictograph, with or without `U+FE0F` ([`is_inline_prose_emoji`]); or a
/// Markdown or quote closer on any of them; never whitespace, a colon, a
/// dash or an opener), with no inline code span, straight double quote or
/// typographic quote (`“`, `‘`, `„`, `‚`, `「`, `『`, `«`) left open before it,
/// and everything from it to the line's end is the failed request (in a
/// table row, no `|` closing it as a cell). Never on a quoted line (`>`,
/// in a list item too: `- > …`), a code fence's (```` ``` ````, `~~~`, as
/// [`trailing_refusal_line`] promises), or one behind `Agent execution
/// error:`. An agent quoting one (`It said: ⚠ request failed …`,
/// `` `⚠ …` ``, `「⚠ …`, `It said “Done.⚠ …”`) never is. A line that is the
/// failure alone is [`trailing_refusal_line`]'s to read on its own. The
/// whole line, prose and failure, is within [`TRAILING_REFUSAL_LINE_CAP`]
/// ([`trailing_refusal_at`] reads no longer one).
fn inline_request_failed_at(raw_line: &str) -> Option<(usize, &str)> {
    let line = raw_line.trim_end();
    if past_list_markers(line).starts_with('>') || is_code_fence_line(line) {
        return None;
    }
    let head = strip_warning_sign(line).to_lowercase();
    if head.starts_with(&AGENT_EXECUTION_ERROR_SAID.to_lowercase()) {
        return None;
    }
    line.match_indices('\u{26a0}').find_map(|(at, _)| {
        let prose = &line[..at];
        if !inline_prose_ends(prose) {
            return None;
        }
        let said = bare_request_failed(&line[at..])?;
        if prose.trim_start().starts_with('|') && said.ends_with('|') {
            return None;
        }
        // `line` is trimmed at its end and `at` is its warning sign, so
        // `bare_request_failed` trims nothing off it.
        debug_assert_eq!(said.len(), line.len() - at);
        Some((at, said))
    })
}

/// [`trailing_refusal_line`]'s read of a line that is agy's error and
/// nothing else.
fn trailing_refusal_own_line(raw_line: &str) -> Option<&str> {
    let line = raw_line.trim();
    if line.is_empty()
        || line.contains('\r')
        || line.starts_with('>')
        || line.starts_with("```")
        || line.starts_with("~~~")
    {
        return None;
    }
    let lower = strip_warning_sign(line).to_lowercase();
    if lower.starts_with(&AGENT_EXECUTION_ERROR_SAID.to_lowercase()) {
        return None;
    }
    if let Some(said) = bare_request_failed(line).or_else(|| bare_capacity_error(line)) {
        return Some(said);
    }
    // Review 1 M2: Google's sentences are streamed unindented.
    if raw_line.starts_with(char::is_whitespace) {
        return None;
    }
    let said = lower.trim_end_matches('.').trim_end();
    let invalid = said == INVALID_ARGUMENT_SAID;
    let decode = FILE_DECODE_PHRASES.contains(&said) && is_file_decode_error(line);
    // Its exact sentence alone: agy's other words for it are the whole reply.
    let blocked = lower.strip_suffix('.').unwrap_or(&lower) == CONTENT_BLOCKED_SAID;
    (invalid || decode || blocked).then_some(line)
}

/// `text` split into the agent's own prose and agy's error-as-reply on
/// its last line below it, when that line is one
/// ([`trailing_refusal_line`]): `(prose, refusal)`, the prose trimmed at
/// its end. Lines are read as the ACP harness reads its last run of text:
/// a code fence (```` ``` ```` or `~~~`, in a list item too:
/// [`is_code_fence_line`]) opens or closes, a line inside one
/// is the agent's own, blank lines are skipped. `None` when the last line
/// that is not blank is no such error, sits inside a fence, or has no
/// prose before it (a whole reply that is agy's failure is
/// [`is_bare_provider_error`]'s to read).
///
/// A failed request agy glued onto the end of the prose's last line, with
/// no break before it (`…on the delta.⚠ request failed (code 502): …`),
/// splits off too, the prose on its line kept.
///
/// A reply stream its gateway answered with an HTTP failure part-way
/// through the agent's prose splits off too, its header lines with it
/// ([`split_trailing_stream_error`]).
///
/// Review 1 M1: the engine's history replay strips that line, keeping the
/// prose before it, so a fresh session never sees (and copies) it.
pub fn split_trailing_provider_error(text: &str) -> Option<(&str, &str)> {
    split_trailing_line_error(text).or_else(|| split_trailing_stream_error(text))
}

/// [`split_trailing_provider_error`]'s read of the last line alone.
fn split_trailing_line_error(text: &str) -> Option<(&str, &str)> {
    let mut in_fence = false;
    // The last line that is not blank, as `(line_start, raw_line,
    // outside_fence)`. Only it can be the refusal, so it alone is read
    // ([`trailing_refusal_line`]), once the lines are walked; a fence line
    // leaves none. Whether prose is before it is read off what the split
    // keeps.
    let mut last: Option<(usize, &str, bool)> = None;
    let mut start = 0;
    for raw_line in text.split('\n') {
        let line_start = start;
        start += raw_line.len() + 1;
        if is_code_fence_line(raw_line) {
            in_fence = !in_fence;
            last = None;
            continue;
        }
        if raw_line.trim().is_empty() {
            continue;
        }
        last = Some((line_start, raw_line, !in_fence));
    }
    let (line_start, raw_line, outside_fence) = last?;
    if !outside_fence {
        return None;
    }
    let (at, refusal) = trailing_refusal_at(raw_line)?;
    let prose = text[..line_start + at].trim_end();
    (!prose.is_empty()).then_some((prose, refusal))
}

/// Whether `line` holds the words agy opens a failed reply stream's error
/// with ([`bare_invalid_stream_chunk`]), any case, wherever they are in it.
pub fn opens_stream_chunk_error(line: &str) -> bool {
    line.to_ascii_lowercase()
        .contains(&format!("{} {INVALID_STREAM_CHUNK_SAID}", AGENT_EXECUTION_ERROR_SAID.to_ascii_lowercase()))
}

/// `text` split into the agent's own prose and the raw error of a reply
/// stream that failed part-way through it ([`bare_invalid_stream_chunk`],
/// header lines and all), when it ends on one: `(prose, error)`, the prose
/// trimmed at its end. An agent reporting such an error writes much the same
/// words, so it is agy's only where all of these hold:
///
/// - it touches the prose, no space or break between (`…on the
///   delta.Agent execution error: …`), or it opens a line of its own;
/// - it carries header lines ending in `\r\n`, as HTTP sends them and no
///   agent writes them. Touching the prose is no proof without them: a
///   script with no spaces (Chinese, Japanese, Thai) runs an agent's own
///   words straight into the error it reports;
/// - the prose before it ends the agent's own words ([`inline_prose_ends`]:
///   never `It said:`, an open quote or code span), on no quoted line;
/// - it is outside a code fence, with nothing after it;
/// - it and the prose's last line are within
///   [`TRAILING_REFUSAL_LINE_CAP`] together.
fn split_trailing_stream_error(text: &str) -> Option<(&str, &str)> {
    // It holds agy's wrapper once, however often Go says the rest.
    let at = text.to_ascii_lowercase().rfind(&AGENT_EXECUTION_ERROR_SAID.to_ascii_lowercase())?;
    let said = bare_invalid_stream_chunk(&text[at..])?;
    if !said.contains("\r\n") {
        return None;
    }
    let line_start = text[..at].rfind('\n').map_or(0, |end| end + 1);
    let glued = line_start < at;
    if text[..line_start].split('\n').filter(|line| is_code_fence_line(line)).count() % 2 == 1 {
        return None;
    }
    let prose = text[..at].trim_end();
    let last = if glued { &text[line_start..at] } else { prose.rsplit('\n').next().unwrap_or_default() };
    let agents = !inline_prose_ends(last) || past_list_markers(last).starts_with('>') || is_code_fence_line(last);
    (!agents && last.len() + said.len() <= TRAILING_REFUSAL_LINE_CAP).then_some((prose, said))
}

/// More than this in a whole reply is never agy's bare executor fault
/// ([`bare_executor_fault`]).
pub const BARE_EXECUTOR_FAULT_CAP: usize = 2048;

/// How a line of agy's admin-settings or executor-construction failure
/// opens, lowercase (B129): `antigravity-cli` dropping its admin settings
/// (a gateway named by plain `http://` off loopback), and the executor it
/// then cannot build.
pub const EXECUTOR_FAULT_OPENS: &[&str] = &[
    "ignoring admin settings:",
    "invalid admin settings:",
    "failed to construct executor:",
    "agent executor error:",
    "plan model not specified",
];

/// What may stand before an [`EXECUTOR_FAULT_OPENS`] line, lowercase: a
/// log level, or agy's own execution-error wrapper.
const EXECUTOR_FAULT_LEADS: &[&str] = &["warning:", "warn:", "error:", "agent execution error:"];

/// Whether one line, trimmed, is agy's admin-settings or executor fault and
/// nothing else: it opens with one of [`EXECUTOR_FAULT_OPENS`], any case,
/// after agy's optional warning sign (`⚠`, with or without its emoji
/// variation selector) and at most one log level or wrapper
/// (`EXECUTOR_FAULT_LEADS`).
pub fn is_executor_fault_line(line: &str) -> bool {
    let lower = line.trim().to_lowercase();
    let mut rest = strip_warning_sign(&lower);
    if let Some(lead) = EXECUTOR_FAULT_LEADS.iter().find(|lead| rest.starts_with(**lead)) {
        rest = rest[lead.len()..].trim_start();
    }
    EXECUTOR_FAULT_OPENS.iter().any(|open| rest.starts_with(open))
}

/// `text`, trimmed, when it is agy's admin-settings or executor
/// construction failure and nothing else (B129): every non-empty line one
/// ([`is_executor_fault_line`]), no code fence, at most
/// [`BARE_EXECUTOR_FAULT_CAP`] bytes. Prose that quotes one of these lines,
/// or follows it, is never one.
pub fn bare_executor_fault(text: &str) -> Option<&str> {
    let text = text.trim();
    if text.is_empty() || text.len() > BARE_EXECUTOR_FAULT_CAP || text.contains("```") {
        return None;
    }
    text.lines().filter(|line| !line.trim().is_empty()).all(is_executor_fault_line).then_some(text)
}

/// How agy_acp_server's reply opens, lowercase, when it lost the connection
/// to its harness process and could not rebuild it (1.5.2's
/// `_send_connection_lost_message`): the error follows. It streams that as
/// the turn's one message and settles the prompt `end_turn`, the prompt
/// never run and the session dropped from the process. The hub's
/// `CONNECTION_LOST_SAID` (`pill/crates/hub/src/runner/retry.rs`) is the same.
pub const CONNECTION_LOST_SAID: &str = "agent connection was lost and could not be re-established:";

/// What its error opens with, lowercase, when a new harness process failed
/// to start: any exception's words follow, over any number of lines.
const REBUILD_FAILED_SAID: &str = "failed to rebuild agent:";

/// The line below its error, lowercase, when the harness process exited: up
/// to 100 lines of that process's stderr follow.
const HARNESS_STDERR_SAID: &str = "harness stderr:";

/// What opens the stderr of a new harness process that never came up,
/// lowercase, on the error's own line (`Failed to read length from stdout.
/// Stderr: panic: …`): however many lines of it follow, blank ones too.
const START_STDERR_SAID: &str = " stderr:";

/// How agy's reply opens, lowercase, when its harness process died under a
/// prompt already sent (`Agent execution error: Harness process exited
/// unexpectedly (WS close code 1006).`): what became of it follows, and its
/// stderr from the next line on. The hub's `HARNESS_EXIT_SAID` is the same.
pub const HARNESS_EXIT_SAID: &str = "agent execution error: harness process exited ";

/// What follows [`HARNESS_EXIT_SAID`], lowercase, around the code it names.
const HARNESS_EXIT_ENDS: &[(&str, &str)] = &[("unexpectedly (ws close code ", ")."), ("with code ", ".")];

/// The most bytes kept of the headline of agy's harness lost for good
/// ([`bare_connection_lost`]).
pub const CONNECTION_LOST_HEADLINE_CAP: usize = 512;

/// `line`, the first of an error of agy's, without the stderr it may hold
/// ([`START_STDERR_SAID`]), and that stderr's start.
fn cut_start_stderr(line: &str) -> (&str, Option<&str>) {
    match line.to_ascii_lowercase().find(START_STDERR_SAID) {
        Some(at) => (line[..at].trim_end(), Some(&line[at + START_STDERR_SAID.len()..])),
        None => (line.trim_end(), None),
    }
}

/// Whether what is below a headline of agy's is nothing, or its harness's
/// stderr ([`HARNESS_STDERR_SAID`], alone on the very next line). What that
/// stderr says is never read, but one that opens with a code fence is an
/// agent quoting it.
fn only_harness_stderr(below: &str) -> bool {
    let (next, dump) = below.split_once('\n').unwrap_or((below, ""));
    below.trim().is_empty() || (next.trim().eq_ignore_ascii_case(HARNESS_STDERR_SAID) && !dump.trim_start().starts_with("```"))
}

/// The headline of `text` when it is agy's reply for a harness connection it
/// lost and could not re-establish ([`CONNECTION_LOST_SAID`]) and nothing
/// else: its first line, at most [`CONNECTION_LOST_HEADLINE_CAP`] bytes. The
/// harness's stderr is never handed on, below that line or at its end: its
/// words (`permission denied`, `context canceled`) say nothing of this turn.
///
/// `text` opens with those words, a cause after them on that line. Below it,
/// with no blank line between, comes nothing but that stderr, or the rest of
/// a failed rebuild's error; where the line itself runs into the stderr of a
/// process that never came up, anything does. However long, so a reader that
/// keeps only the start of a reply reads it alike. Words before it, a quote,
/// a paragraph below it, or a code fence anywhere but inside that stderr are
/// an agent's own.
pub fn bare_connection_lost(text: &str) -> Option<&str> {
    let text = text.trim();
    let (first, below) = text.split_once('\n').unwrap_or((text, ""));
    first.get(..CONNECTION_LOST_SAID.len()).filter(|said| said.eq_ignore_ascii_case(CONNECTION_LOST_SAID))?;
    let cause = first[CONNECTION_LOST_SAID.len()..].trim_start();
    let rebuild = cause.get(..REBUILD_FAILED_SAID.len()).is_some_and(|said| said.eq_ignore_ascii_case(REBUILD_FAILED_SAID));
    let (headline, stderr) = if rebuild { cut_start_stderr(first) } else { (first.trim_end(), None) };
    let ends = match stderr {
        Some(stderr) => !(stderr.trim().is_empty() && below.trim_start().starts_with("```")) && !stderr.contains("```"),
        None => {
            let next = below.lines().next().unwrap_or_default();
            only_harness_stderr(below)
                || (rebuild && !next.trim().is_empty() && !next.trim().eq_ignore_ascii_case(HARNESS_STDERR_SAID) && !below.contains("```"))
        }
    };
    let agys = !cause.trim_end().is_empty() && if rebuild { !headline.contains("```") } else { !cause.contains('`') };
    (agys && ends).then(|| headline[..headline.floor_char_boundary(CONNECTION_LOST_HEADLINE_CAP)].trim_end())
}

/// The headline of `text` when it is agy's reply for a harness process that
/// died under the prompt ([`HARNESS_EXIT_SAID`]) and nothing else: its first
/// line, whole, with nothing below it but that process's stderr, never
/// handed on ([`bare_connection_lost`]). Words of an agent's own on that
/// line, around it or below it make it prose.
pub fn bare_harness_exit(text: &str) -> Option<&str> {
    let text = text.trim();
    let (first, below) = text.split_once('\n').unwrap_or((text, ""));
    let first = first.trim_end();
    first.get(..HARNESS_EXIT_SAID.len()).filter(|said| said.eq_ignore_ascii_case(HARNESS_EXIT_SAID))?;
    let ended = first[HARNESS_EXIT_SAID.len()..].to_ascii_lowercase();
    let whole = HARNESS_EXIT_ENDS.iter().any(|(opens, closes)| {
        ended.strip_prefix(opens).and_then(|rest| rest.strip_suffix(closes)).is_some_and(|code| !code.is_empty() && is_exit_code(code))
    });
    (whole && only_harness_stderr(below)).then_some(first)
}

/// Whether `code` is one a dead harness process is said to have ended with
/// (`-15`, `1006`, `none`), or the start of one.
fn is_exit_code(code: &str) -> bool {
    code.len() <= 24 && code.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
}

/// The headline of `text` when it is agy's reply for its harness process lost
/// ([`bare_connection_lost`], [`bare_harness_exit`]) and nothing else.
pub fn bare_harness_loss(text: &str) -> Option<&str> {
    bare_connection_lost(text).or_else(|| bare_harness_exit(text))
}

/// Whether `text`, the start of a reply still streaming in, is
/// [`bare_harness_loss`], or can still become it. False as soon as it cannot,
/// so ordinary prose is told apart within a few characters.
pub fn may_be_harness_loss(text: &str) -> bool {
    let text = text.trim();
    if text.is_empty() {
        return false;
    }
    let (first, below) = text.split_once('\n').unwrap_or((text, ""));
    // A line this long is never agy's, but for the stderr it may run into.
    if first.len() > BARE_REFUSAL_CAP && cut_start_stderr(first).1.is_none() {
        return false;
    }
    if bare_harness_loss(text).is_some() {
        return true;
    }
    if !below.is_empty() {
        // The line that says its stderr follows, not whole yet.
        return !below.contains('\n')
            && HARNESS_STDERR_SAID.starts_with(&below.trim().to_ascii_lowercase())
            && bare_harness_loss(first).is_some();
    }
    let lower = first.to_ascii_lowercase();
    if [CONNECTION_LOST_SAID, HARNESS_EXIT_SAID].iter().any(|opens| opens.starts_with(&lower)) {
        return true;
    }
    lower.strip_prefix(HARNESS_EXIT_SAID).is_some_and(|ended| {
        HARNESS_EXIT_ENDS.iter().any(|(opens, closes)| {
            opens.starts_with(ended)
                || ended.strip_prefix(opens).is_some_and(|code| {
                    is_exit_code(code) || code.strip_suffix(&closes[..1]).is_some_and(is_exit_code)
                })
        })
    })
}

/// Whether a turn's error says, in its headline, that agy's harness process
/// was lost under it: its connection gone for good ([`CONNECTION_LOST_SAID`])
/// or the process dead mid-prompt ([`HARNESS_EXIT_SAID`]), as the ACP harness
/// says what agy streamed (`Antigravity ended the turn on a provider error:
/// Agent connection was lost and …`), or the prompt refused as a new process
/// did not start ([`REBUILD_REFUSED_SAID`]). Our process goes with it, but the
/// session's history is on disk: a fresh process resumes it. The hub's
/// `connection_lost` is the same, token for token.
pub fn is_connection_lost_error(error: &str) -> bool {
    let headline = error.lines().next().unwrap_or_default().to_ascii_lowercase();
    if let Some(said) = headline.strip_prefix(PROMPT_REFUSED_SAID) {
        return said.contains(REBUILD_REFUSED_SAID);
    }
    headline
        .split_once(" ended the turn on a provider error: ")
        .is_some_and(|(_, said)| said.starts_with(CONNECTION_LOST_SAID) || said.starts_with(HARNESS_EXIT_SAID))
}

/// How agy's refusal of a prompt reads, lowercase, from its JSON on, when the
/// new harness process it starts for a changed model did not come up (its
/// `_maybe_apply_model_switch`): the error follows, its line breaks escaped.
/// The hub's `REBUILD_REFUSED_SAID` is the same.
pub const REBUILD_REFUSED_SAID: &str = "{\"details\":\"failed to rebuild agent:";

/// The error of a prompt agy refused as its new harness process did not come
/// up ([`REBUILD_REFUSED_SAID`]), its cause cut to the first line and with
/// none of that process's stderr, as [`bare_connection_lost`] cuts it. `None`
/// for any other error.
pub fn rebuild_refused_headline(error: &str) -> Option<String> {
    let first = error.lines().next().unwrap_or_default().to_ascii_lowercase();
    let at = first.strip_prefix(PROMPT_REFUSED_SAID)?.find(REBUILD_REFUSED_SAID)? + PROMPT_REFUSED_SAID.len();
    let said = serde_json::Deserializer::from_str(&error[at..]).into_iter::<serde_json::Value>().next()?.ok()?;
    let (cause, _) = cut_start_stderr(said.get("details")?.as_str()?.lines().next()?);
    let cause = cause[..cause.floor_char_boundary(CONNECTION_LOST_HEADLINE_CAP)].trim_end();
    Some(format!("{}{}", &error[..at], serde_json::json!({ "details": cause })))
}

/// How the error of a `session/prompt` an ACP agent refused opens, lowercase.
/// The hub's `PROMPT_REFUSED_SAID` is the same.
pub const PROMPT_REFUSED_SAID: &str = "harness protocol error: session/prompt: ";

/// An agent's words, lowercase, for a session its process does not have. The
/// hub's `MISSING_SESSION_SAID` holds the same ones.
pub const MISSING_SESSION_SAID: &[&str] = &[
    "session not found", "no such session", "unknown session id", "unknown session:",
];

/// Whether a turn's error is a live agent process refusing the prompt because
/// it no longer has the session (`harness protocol error: session/prompt:
/// Internal error (code -32603): {"details":"Session not found: 020a53b2-…"}`),
/// in its headline: the prompt never ran. The process dropped the session;
/// whether it is still on disk only a fresh process says. Never an MCP
/// server's own `Session not found`, nor any other thing not found. The hub's
/// `prompt_session_missing` is the same, token for token.
pub fn is_prompt_session_missing_error(error: &str) -> bool {
    let headline = error.lines().next().unwrap_or_default().to_ascii_lowercase();
    let Some(said) = headline.strip_prefix(PROMPT_REFUSED_SAID) else { return false };
    !said.contains("mcp")
        && MISSING_SESSION_SAID.iter().any(|missing| {
            said.match_indices(missing).any(|(at, _)| at == 0 || said[..at].ends_with('"') || said[..at].ends_with(": "))
        })
}

/// Words, lowercase, of a limit a wait gets past: exactly the words the
/// hub's `retryable` (`pill/crates/hub/src/runner/retry.rs`) holds a turn and
/// waits on, in its order, and no fresh session changes it. The hub cannot
/// depend on this crate, so `the_limit_words_match_the_hubs` pins every one.
const LIMIT_SAID: &[&str] = &[
    "rate limit",
    "rate-limit",
    "rate_limit",
    "ratelimit",
    "too many requests",
    "quota",
    "usage limit",
    "usage_limit",
    "limit reached",
    "limit exceeded",
    "resource_exhausted",
    "resource exhausted",
    "overloaded",
    "service unavailable",
    "temporarily unavailable",
    "try again later",
    "no capacity",
    "out of capacity",
];

/// Words, lowercase, of a harness's own sign-in having lapsed: the hub's
/// `signin_refused` (`pill/crates/hub/src/runner/retry.rs`) runs such a turn once
/// more after the sign-in is renewed (B47), and a fresh session changes
/// nothing, so none of them poisons one.
const SIGNIN_SAID: &[&str] = &[
    "oauth token",
    "refresh token",
    "authentication_error",
    "logged out",
    "please run /login",
];

/// Providers' words, lowercase, for a `400` that refuses the conversation's
/// own history rather than the request: a tool call with no result, a
/// result with no call, or reasoning signed by another model or account.
/// The history is what the session keeps, so every retry of it is refused
/// the same way until it is replaced. The hub's `transient_resume`
/// (`pill/crates/hub/src/runner/retry.rs`, `POISONED_HISTORY`) runs such a
/// turn again at once on the same words, so the engine's retirement after
/// two costs no failed turn: `the_poisoned_history_words_match_the_hubs`
/// pins every one, and the hub reads this list from this source.
pub const POISONED_HISTORY_SAID: &[&str] = &[
    // Anthropic Messages.
    "ids were found without `tool_result`",
    "ids were found without tool_result",
    "unexpected `tool_use_id`",
    "unexpected tool_use_id",
    "must have a corresponding `tool_use`",
    "must have a corresponding tool_use",
    "invalid `signature` in `thinking`",
    "invalid signature in thinking",
    "blocks in the latest assistant message cannot be modified",
    "must start with a thinking block",
    "`tool_use` ids must be unique",
    "tool_use ids must be unique",
    "all messages must have non-empty content",
    // OpenAI Chat Completions and Responses.
    "must be followed by tool messages responding to each",
    "must be a response to a preceeding message with 'tool_calls'",
    "must be a response to a preceding message with 'tool_calls'",
    "no tool call found for function call output",
    "no tool output found for function call",
    "invalid_encrypted_content",
    "encrypted content could not be",
    "without its required 'reasoning' item",
    "without its required following item",
    // Gemini and Vertex.
    "missing a thought_signature",
    "missing a `thought_signature`",
    "number of function response parts",
    "corrupted thought signature",
    "invalid thought signature",
    // Pi and OpenAI-compatible gateways.
    "invalid assistant tool calls",
    // Muse Code's own `reasoningReplayRefused` error kind, as its
    // normalizer words it (`zeron_harness::muse::normalize`).
    "refused to replay this session's earlier reasoning",
];

/// Whether a turn's error is a refusal that resuming the same session can
/// only meet again, and a fresh session (carrying the conversation as text)
/// would not: Google's passing `400 INVALID_ARGUMENT`
/// ([`is_invalid_argument_error`]), pill-router refusing media the session
/// holds ([`is_unsupported_input_modality_error`]) or a provider refusing
/// the session's own tool-call or signed-reasoning history
/// ([`POISONED_HISTORY_SAID`]). The same permanent words and statuses rule
/// each out: a bad key, a model the
/// account lacks, an overflowing context or a policy refusal follows the
/// conversation into any session.
pub fn is_poisoned_session_error(error: &str) -> bool {
    is_poisoned_session_error_for(HarnessId::Antigravity, error)
}

/// Like [`is_poisoned_session_error`], scoped to `harness_id`: Google's
/// passing `400 INVALID_ARGUMENT`, a refused media part
/// ([`is_unsupported_input_modality_error`]) and poisoned-history refusals
/// retire any harness's session, while agy's bare execution errors and its passing
/// `404 NOT_FOUND` ([`is_entity_not_found_error`], B96 follow-up 6) and
/// its file-decode refusal ([`is_file_decode_error`], B96 follow-up 9)
/// retire only Antigravity's.
pub fn is_poisoned_session_error_for(harness_id: HarnessId, error: &str) -> bool {
    if is_invalid_argument_error(error) {
        return true;
    }
    // Ahead of the permanent words: the code holds `unsupported`. The media
    // stays in the session's history, whichever harness keeps it.
    if is_unsupported_input_modality_error(error) {
        return true;
    }
    // Ahead of the permanent words: Google's phrase holds `not found`.
    if harness_id == HarnessId::Antigravity && is_entity_not_found_error(error) {
        return true;
    }
    // The file part Google could not decode stays in agy's session history
    // (B96 follow-up 9): only a fresh session, replayed as text, runs.
    if harness_id == HarnessId::Antigravity && is_file_decode_error(error) {
        return true;
    }
    // A session that replayed a failure persisted from an earlier turn
    // (Antigravity's frozen usage-limit banner, a failed checkpoint) meets
    // it again on every resume: only a fresh session runs.
    if harness_id == HarnessId::Antigravity && is_stale_quota_replay_error(error) {
        return true;
    }
    let lower = error.to_lowercase();
    if is_permanent_refusal(&lower) {
        return false;
    }
    if POISONED_HISTORY_SAID.iter().any(|said| lower.contains(said)) {
        return true;
    }
    harness_id == HarnessId::Antigravity
        && is_agent_execution_error(error)
        && !LIMIT_SAID.iter().any(|said| lower.contains(said))
        && !SIGNIN_SAID.iter().any(|said| lower.contains(said))
        && !["429", "503", "529"]
            .iter()
            .any(|code| names_status_code(&lower, code))
}

/// agy's words, lowercase, for an execution error where its checkpoint
/// store lost the channel a turn waits on
/// (`Agent execution error: could not find doneCh for checkpoint`, B96
/// follow-up 4).
pub const DONE_CH_SAID: &str = "could not find donech for checkpoint";

/// Whether a turn's error is a known bad-session error that retires its
/// session on the first strike, not the second. On any harness, one:
/// pill-router refusing media the model or route cannot take
/// ([`is_unsupported_input_modality_error`]), which the session's history
/// keeps and every resume sends again. The others are Antigravity's alone
/// (B96 follow-up 8): Google's passing `400 INVALID_ARGUMENT`
/// ([`is_invalid_argument_error`]), agy losing a checkpoint's channel
/// ([`DONE_CH_SAID`] in an [`is_agent_execution_error`]), Google's
/// passing `404 NOT_FOUND` ([`is_entity_not_found_error`]), or Google
/// refusing a file part in the session's history it could not decode
/// ([`is_file_decode_error`], B96 follow-up 9). Each of those is
/// the session's own checkpoint failing: resuming it again (the hub's B69
/// retry, a second or so later) only fails the same way and burns a whole
/// turn. Always a subset of
/// [`is_poisoned_session_error_for`]`(harness_id, …)`, so the permanent,
/// limit and sign-in words that keep a session there keep it here too.
/// Another harness's other errors keep the two-strike rule. Other
/// Antigravity execution errors and history refusals keep it too: those
/// can be a passing fault a resume gets past. So does a `400` that also
/// names a limit, a lapsed sign-in or a 429/503/529, as the 404 and the
/// execution error never count here at all: a wait or the hub's sign-in
/// renewal may get past it, so it is no proof the checkpoint is broken.
pub fn is_first_strike_poisoned_error(harness_id: HarnessId, error: &str) -> bool {
    if is_unsupported_input_modality_error(error) {
        return true;
    }
    if harness_id != HarnessId::Antigravity || !is_poisoned_session_error_for(harness_id, error) {
        return false;
    }
    let lower = error.to_lowercase();
    let passing = LIMIT_SAID.iter().any(|said| lower.contains(said))
        || SIGNIN_SAID.iter().any(|said| lower.contains(said))
        || ["429", "503", "529"]
            .iter()
            .any(|code| names_status_code(&lower, code));
    (is_invalid_argument_error(error) && !passing)
        || is_entity_not_found_error(error)
        || is_file_decode_error(error)
        || (is_agent_execution_error(error) && lower.contains(DONE_CH_SAID))
}

/// Words that make an MCP server's failure to start one no fresh process
/// or session changes, lowercase: a binary or file that is not there, a
/// configuration that cannot be read. The hub's `transient_resume`
/// (`pill/crates/hub/src/runner/retry.rs`, `MCP_INIT_PERMANENT`) excludes the same
/// ones; `the_mcp_init_words_match_the_hubs` pins every one.
pub const MCP_INIT_PERMANENT: &[&str] = &[
    "executable file not found",
    "no such file or directory",
    "command not found",
    "enoent",
    "invalid config",
    "invalid url",
    "malformed",
    "parse error",
    "missing required",
    "missing env",
    // Pill's own proxy refusing the server for good (`pill-hub`'s
    // `mcp_proxy`: `SIGNED_OUT`, `NOT_GIVEN`, `NOT_HERE`, `HOST_AWAY`,
    // `HOST_CANNOT_HOLD`, `HOST_NEEDS_*`, `FLIGHTY_SIGN_IN_ENDED`,
    // `ASKS_FOR_MORE`, `ELICITATION_HUBS_OWN`; `pill-node`'s `NOT_GIVEN`):
    // only the owner, or another turn, changes it. Read before the client's
    // `connection closed:` around it ([`MCP_INIT_TRANSIENT`]).
    "this integration is signed out",
    "sign-in expired",
    "not this thread's to use",
    "not given to this thread's turn",
    "does not run at this place",
    "machine is offline",
    "cannot hold a server",
    "update that machine's pill.dev",
    "rejected this token",
    "asked for something pill does not give it",
    "elicitation is answered by the owner",
];

/// A passing cause of an MCP server's failure to start, lowercase: the
/// transport to it cut, refused or timed out, the machine out of file
/// handles, a gateway in front of it down for a moment. Wherever they are
/// in the error, as long as it is one ([`is_mcp_init_failure`]). The hub's
/// `MCP_INIT_TRANSIENT` holds the same ones.
pub const MCP_INIT_TRANSIENT: &[&str] = &[
    "unexpected eof",
    "connection reset",
    "econnreset",
    "connection refused",
    "econnrefused",
    "connection closed",
    "connection aborted",
    "econnaborted",
    "broken pipe",
    "epipe",
    "socket hang up",
    "premature close",
    "deadline exceeded",
    "deadline_exceeded",
    "timed out",
    "etimedout",
    "i/o timeout",
    "tls handshake timeout",
    "too many open files",
    "emfile",
    "bad gateway",
    "service unavailable",
    "gateway timeout",
    "gateway time-out",
    "server_error",
    "session ended before it answered",
    // The `initialize` call's context cut before the server answered (agy
    // tearing its MCP clients down while a session starts, redpill.26: `The
    // MCP server 'pill' failed to initialize: context canceled`), its
    // transport refusing the call, or the client's connection to it
    // dropped: a fresh process starts them again.
    "context canceled",
    "context cancelled",
    "rejected by transport",
    "client connection lost",
    // Pill's own proxy to the server away or busy for a moment
    // ([`MCP_INIT_PILL_PROXY_SAID`]).
    "the hub cannot be reached now",
    "this mcp server took too long to answer",
    "this mcp server's machine is busy",
    "this mcp server's session ended",
    "this mcp server gave no answer",
    "too many mcp calls are under way",
    "this hosted mcp server could not be reached",
    "this mcp server's machine went away",
    "the hub could not check this call just now",
    "this integration's profile is being signed out",
];

/// The passing words of Pill's own MCP proxy, lowercase, for a server it
/// could not open: `pill-node`'s `mcp_proxy` (`NO_HUB`, `NO_ANSWER`, a busy
/// machine, a session ended, no answer), its `mcp_host`'s `SIGNING_OUT` (a
/// profile's sign-out under way), and `pill-hub`'s `mcp_proxy` (`BUSY`,
/// `REMOTE_AWAY`, `HOST_LEFT`, `NOT_READY`). Never its `HOST_AWAY`: a
/// machine offline past the hub's wait for it stays so. The end of
/// [`MCP_INIT_TRANSIENT`], so the hub runs the turn again on them; never
/// proof of a poisoned session ([`is_session_mcp_init_error`]).
pub const MCP_INIT_PILL_PROXY_SAID: &[&str] = &[
    MCP_INIT_HUB_UNREACHABLE,
    "this mcp server took too long to answer",
    "this mcp server's machine is busy",
    "this mcp server's session ended",
    "this mcp server gave no answer",
    "too many mcp calls are under way",
    "this hosted mcp server could not be reached",
    "this mcp server's machine went away",
    "the hub could not check this call just now",
    "this integration's profile is being signed out",
];

/// The words of a cut `initialize` context ([`MCP_INIT_TRANSIENT`]): read
/// as a passing cause of an MCP server's failure to start, never as the
/// stop asked for that the permanent `canceled` and `cancelled`
/// ([`INVALID_ARGUMENT_PERMANENT`]) stand for. The hub's
/// `MCP_INIT_CONTEXT_CUT` holds the same ones.
pub const MCP_INIT_CONTEXT_CUT: &[&str] = &["context canceled", "context cancelled"];

/// Pill's own words, lowercase, for an MCP server that did not answer in
/// time ([`MCP_INIT_PILL_PROXY_SAID`]): a passing cause, whose `too long` is
/// never the overlong context the permanent words
/// ([`INVALID_ARGUMENT_PERMANENT`]) stand for. The hub's
/// `MCP_INIT_NO_ANSWER` is the same.
pub const MCP_INIT_NO_ANSWER: &str = "this mcp server took too long to answer";

/// The words, in lowercase, that say an MCP server reached through Pill's
/// hub failed to start only because the hub could not be reached (spec
/// #35512): the server itself is not at fault. `pill-node`'s
/// `mcp_proxy::NO_HUB` begins with them, and the engine reads them
/// (`mcp_skip::is_hub_unreachable_mcp_error`); one constant keeps the two
/// from drifting apart.
pub const MCP_INIT_HUB_UNREACHABLE: &str = "the hub cannot be reached now";

/// HTTP statuses that, as a word of their own ([`names_status_code`]), are
/// a passing cause of an MCP server's failure to start.
pub const MCP_INIT_TRANSIENT_STATUSES: &[&str] = &["500", "502", "503", "504"];

/// Whether `error` (lowercase) says an MCP server failed to start:
/// Antigravity's `The MCP server '<name>' failed to initialize: …`, or
/// `MCP load failed for …`.
pub fn is_mcp_init_failure(error: &str) -> bool {
    let error = error.to_lowercase();
    (error.contains("mcp server") && error.contains("failed to initialize"))
        || error.contains("mcp load failed")
}

/// Whether `error` (lowercase) holds Go's bare `: EOF` (`net/http`'s
/// `Post "…": EOF`, `read: EOF`) as a word of its own: `: eof` at the end,
/// before a full stop, comma, semicolon, closing bracket, quote or line
/// break (`: eof.`, `: eof,`, `: eof)`, `: eof"`), or before spaces and
/// then no letter (`: eof (closed)`). Never a longer word (`: eof_marker`,
/// `: eof-marker`, `: eofs`), nor words going on after it, as serde's
/// `: EOF while parsing a value` does (a file cut short, which no retry
/// changes).
pub fn names_bare_eof(error: &str) -> bool {
    const SAID: &str = ": eof";
    let bytes = error.as_bytes();
    let mut from = 0;
    while let Some(found) = error[from..].find(SAID) {
        let end = from + found + SAID.len();
        from = end;
        let bare = match bytes.get(end) {
            None => true,
            Some(b'.' | b',' | b';' | b')' | b']' | b'}' | b'"' | b'\'' | b'\n' | b'\r') => true,
            Some(b' ' | b'\t') => !bytes[end..]
                .iter()
                .find(|b| !matches!(b, b' ' | b'\t'))
                .is_some_and(u8::is_ascii_alphabetic),
            Some(_) => false,
        };
        if bare {
            return true;
        }
    }
    false
}

/// `error` (lowercase) with what its user named blanked to `_`, so no word
/// in it is read as a cause (B97): the MCP server's name in
/// `the mcp server '<name>' failed to initialize` and after
/// `mcp load failed for ` (up to a `:` or a space), and every `http://`,
/// `https://`, `ws://` or `wss://` address. A quoted address is blanked to
/// its closing quote, the quotes kept (`post "_": eof`); one unquoted to a
/// space, a quote, `)`, `>` or `: `, so what follows it (`: eof`,
/// `: connection reset`) stays. The hub's `mask_mcp_names` does the same.
pub fn mask_mcp_names(error: &str) -> String {
    const SERVER: &str = "the mcp server '";
    const LOAD_FAILED: &str = "mcp load failed for ";
    // The quoted name agy writes.
    let mut out = String::with_capacity(error.len());
    let mut rest = error;
    while let Some(at) = rest.find(SERVER) {
        let from = at + SERVER.len();
        out.push_str(&rest[..from]);
        let tail = &rest[from..];
        match tail.find('\'') {
            Some(end)
                if end > 0
                    && !tail[..end].contains('\n')
                    && tail[end..].starts_with("' failed to initialize") =>
            {
                out.push('_');
                rest = &tail[end..];
            }
            _ => rest = tail,
        }
    }
    out.push_str(rest);
    // The SDK's own words for it.
    let error = std::mem::take(&mut out);
    let mut rest = error.as_str();
    while let Some(at) = rest.find(LOAD_FAILED) {
        let from = at + LOAD_FAILED.len();
        out.push_str(&rest[..from]);
        let tail = &rest[from..];
        let end = tail
            .find(|c: char| c == ':' || c.is_whitespace())
            .unwrap_or(tail.len());
        if end > 0 {
            out.push('_');
        }
        rest = &tail[end..];
    }
    out.push_str(rest);
    // Addresses.
    let error = std::mem::take(&mut out);
    let mut rest = error.as_str();
    while let Some(at) = rest.find("://") {
        let start = at
            - rest[..at]
                .bytes()
                .rev()
                .take_while(u8::is_ascii_alphabetic)
                .count();
        if !matches!(&rest[start..at], "http" | "https" | "ws" | "wss") {
            out.push_str(&rest[..at + 3]);
            rest = &rest[at + 3..];
            continue;
        }
        out.push_str(&rest[..start]);
        let address = &rest[start..];
        let quote = rest[..start]
            .bytes()
            .last()
            .filter(|b| matches!(b, b'"' | b'\''));
        let end = quote
            .and_then(|q| address.find(char::from(q)))
            .filter(|end| !address[..*end].contains('\n'))
            .unwrap_or_else(|| unquoted_address_end(address));
        out.push('_');
        rest = &address[end..];
    }
    out.push_str(rest);
    out
}

/// Where an unquoted address in an error ends: a space, a quote, `)`, `>`
/// or `: ` (Go's `Get <url>: …`), else the end.
fn unquoted_address_end(address: &str) -> usize {
    let bytes = address.as_bytes();
    bytes
        .iter()
        .enumerate()
        .find(|(at, b)| {
            b.is_ascii_whitespace()
                || matches!(b, b'"' | b'\'' | b')' | b'>')
                || (**b == b':' && bytes.get(at + 1) == Some(&b' '))
        })
        .map_or(bytes.len(), |(at, _)| at)
}

/// Whether a turn's error is an MCP server that failed to start for a
/// passing reason, as its headline (its first line, never what an agent or
/// a tool wrote after it) says ([`is_mcp_init_failure`]): its transport cut or refused
/// (Go's bare `: EOF`, [`MCP_INIT_TRANSIENT`]), its `initialize` context
/// cut ([`MCP_INIT_CONTEXT_CUT`]) or a passing HTTP status
/// ([`MCP_INIT_TRANSIENT_STATUSES`]), and nothing that makes it permanent:
/// none of the hub's permanent words or statuses
/// ([`INVALID_ARGUMENT_PERMANENT`], [`INVALID_ARGUMENT_PERMANENT_STATUSES`])
/// and none of an MCP server's own ([`MCP_INIT_PERMANENT`]), each read
/// with the server's name and address blanked ([`mask_mcp_names`]).
///
/// Antigravity reports it as reply text and ends the turn `end_turn`; the
/// process it started stays broken until it is retired, and its session
/// can keep failing the same way, so the engine retires a session that
/// ends turns with it twice in a row.
pub fn is_transient_mcp_init_error(error: &str) -> bool {
    let error = error.to_lowercase();
    if !is_mcp_init_failure(error.lines().next().unwrap_or_default()) {
        return false;
    }
    // Words in what its user named it, or in its address, are no cause.
    let error = mask_mcp_names(&error);
    // A cut `initialize` context is no stop asked for, nor a server slow to
    // answer a context too long: neither is read as a permanent word.
    let uncut = MCP_INIT_CONTEXT_CUT
        .iter()
        .chain([&MCP_INIT_NO_ANSWER])
        .fold(error.clone(), |error, cut| error.replace(cut, " "));
    if INVALID_ARGUMENT_PERMANENT
        .iter()
        .chain(MCP_INIT_PERMANENT)
        .any(|said| uncut.contains(said))
        || INVALID_ARGUMENT_PERMANENT_STATUSES
            .iter()
            .any(|code| names_status_code(&uncut, code))
    {
        return false;
    }
    names_bare_eof(&error)
        || MCP_INIT_TRANSIENT.iter().any(|said| error.contains(said))
        || MCP_INIT_TRANSIENT_STATUSES
            .iter()
            .any(|code| names_status_code(&error, code))
}

/// Whether a turn's error is a passing MCP start failure
/// ([`is_transient_mcp_init_error`]) that two in a row of say Antigravity's
/// session itself is broken: one with a passing cause besides the words of
/// Pill's own proxy ([`MCP_INIT_PILL_PROXY_SAID`]). A hub restarting, or a
/// machine busy, fails any session's servers alike: retiring the session for
/// it would lose its history for nothing. The MCP client's own `connection
/// closed:` right before those words says how it met that failure, and is no
/// cause besides it. A server's `session ended before it answered` counts,
/// as it always has.
pub fn is_session_mcp_init_error(error: &str) -> bool {
    let mut rest = error.to_lowercase();
    if rest.contains("session ended before it answered") {
        return is_transient_mcp_init_error(&rest);
    }
    for said in MCP_INIT_PILL_PROXY_SAID {
        while let Some(at) = rest.find(said) {
            let from = before_client_wrap(&rest[..at]).len();
            // A space, so the words either side never run together.
            rest.replace_range(from..at + said.len(), " ");
        }
    }
    is_transient_mcp_init_error(&rest)
}

/// `before` (lowercase), what an error says up to its cause, without the
/// words the MCP client wraps that cause in: `connection closed:` and
/// `calling "initialize":`, in either order.
fn before_client_wrap(mut before: &str) -> &str {
    const WRAPS: &[&str] = &["connection closed:", "calling \"initialize\":"];
    while let Some(rest) = WRAPS.iter().find_map(|wrap| before.trim_end().strip_suffix(wrap)) {
        before = rest;
    }
    before
}

/// The normalized streaming event every harness emits.
///
/// Mirrors zeron's `AgentEvent` tagged enum.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum AgentEvent {
    #[serde(rename_all = "camelCase")]
    SessionStarted {
        harness: HarnessId,
        model: String,
        #[serde(default)]
        tools: Vec<String>,
        cwd: String,
        /// Harness-native session id (used for resume).
        session_id: String,
        assistant_message_id: String,
    },
    TextDelta {
        text: String,
    },
    /// A raster image in the reply: one a harness generated (the engine
    /// materializes this path before publication) or one an agent showed with
    /// Zeron's `show_image` MCP tool (already stored in uploads).
    #[serde(rename_all = "camelCase")]
    GeneratedImage {
        id: String,
        path: String,
        name: String,
        mime_type: String,
    },
    /// An agent-authored visual shown inline in the reply: a Luau script
    /// that builds native UI (`zeron-visual`). The engine emits it when the
    /// agent calls Zeron's `show_visual` MCP tool; `path` is the stored
    /// script on the host device.
    Visual {
        id: String,
        path: String,
        title: String,
    },
    ReasoningDelta {
        text: String,
    },
    /// Backend-internal steering boundary marker.
    #[serde(rename_all = "camelCase")]
    AssistantMessageCompleted {
        assistant_message_id: String,
    },
    /// The harness abandoned the model request in flight and is sending it
    /// again by itself (Claude Code's `system/api_retry`, Codex's
    /// `error {willRetry: true}`, Pi's `auto_retry_start`): text and
    /// reasoning that request already streamed are not the reply, and the
    /// retry streams the reply afresh. Consumers drop the trailing text and
    /// reasoning since the last committed part (a tool call, an image, an
    /// error), never what came before it. Not a turn boundary: the
    /// segment, its tool calls and the turn all go on.
    AttemptReset,
    /// The harness wrote this turn's prompt into its own session before the
    /// turn failed (Antigravity appends a `USER_INPUT` step to its
    /// transcript as it accepts `session/prompt`, before the model answers;
    /// Claude Code sends its history with the prompt in it, and pill-router
    /// refused that request for what it holds, [`is_input_refused_error`]):
    /// the session HAS the message, so a retry in that same session must
    /// carry on rather than send it again. Emitted right before a turn's
    /// errored `Done`, and only where the harness has proof of it; never
    /// for a failure before any prompt went in. Shows nothing in the
    /// transcript.
    PromptPersisted,
    ToolCall {
        id: String,
        call: ToolCall,
    },
    #[serde(rename_all = "camelCase")]
    ToolResult {
        id: String,
        is_error: bool,
        /// Tool output text, capped by the emitting harness (ACP tool-call
        /// content; the claude/codex adapters send a command's output only,
        /// its last [`COMMAND_OUTPUT_CAP`] bytes). The doc-side fold keeps a
        /// short redacted tail of a command's output and drops every other
        /// tool's before anything persists.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        output: Option<String>,
        /// Inline file diff for edit-shaped tools (ACP `Diff` content).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        diff: Option<ToolDiff>,
        /// Uploads paths of images that were embedded in this result. The
        /// engine fills this before journaling; adapters leave it empty.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        preview_paths: Vec<String>,
        /// In-memory image bytes for the engine to store. Never serialized.
        #[serde(skip)]
        image_payloads: Vec<ToolResultImage>,
        /// A command's exit status, when the harness reported one (Claude
        /// Code's Bash, Codex's command execution). Absent for other tools,
        /// a command still running in the background, or one that never ran.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        exit_code: Option<i32>,
    },
    /// The agent's own reviewer on tool call `id` (Auto): reviewing it,
    /// or its verdict. Folds onto the call's part; a later one replaces it.
    #[serde(rename_all = "camelCase")]
    ToolReviewed {
        id: String,
        review: ToolReview,
    },
    /// Latest context occupancy, independent of cumulative billing usage.
    /// Missing fields preserve the previous measurement; zero tokens is valid.
    #[serde(rename_all = "camelCase")]
    ContextUsage {
        tokens: Option<u64>,
        window: Option<u64>,
    },
    /// The harness compacted the conversation's context, by itself (auto or
    /// in the background) or as asked (`/compact`): Claude Code's
    /// `system/compact_boundary`, Codex's completed `contextCompaction`
    /// item. Each says how much context it held before and after, where the
    /// harness says so, and what set it off (`auto`, `manual`). One per
    /// compaction; a harness that says one twice says it once here. May
    /// come after its turn's Done (background compaction): it never reopens
    /// a turn. Consumers mark the compaction in the transcript (the node's
    /// `EntryBody::Compaction`) rather than guessing one from a fall in
    /// [`AgentEvent::ContextUsage`]; the new occupancy still comes as its
    /// own `ContextUsage`.
    #[serde(rename_all = "camelCase")]
    Compacted {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        before_tokens: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after_tokens: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        trigger: Option<String>,
    },
    /// The subscription's usage as the provider reported it mid-run (Muse's
    /// `usage/changed`): the engine records it on the account the run used,
    /// for the Providers meters. Never persisted to docs.
    #[serde(rename_all = "camelCase")]
    PlanUsage {
        windows: Vec<crate::AgentUsageWindow>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        plan_label: Option<String>,
    },
    /// Kept as a harness passthrough (rate-limit probes); never persisted to docs.
    ///
    /// `input_tokens` is the prompt as the harness counts it. Where the
    /// harness says which part of it the cache served or took
    /// (`cache_read_tokens`, `cache_write_tokens`), `input_tokens` is the
    /// rest of it alone: the three add up to the whole prompt.
    /// `reasoning_tokens` is the part of `output_tokens` spent reasoning.
    #[serde(rename_all = "camelCase")]
    Usage {
        input_tokens: u64,
        output_tokens: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cache_read_tokens: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cache_write_tokens: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reasoning_tokens: Option<u64>,
    },
    /// The agent advertised (or changed) its slash-command set — ACP
    /// `available_commands_update`. The engine caches the latest list per
    /// harness for the composer's `/` popup; never persisted to docs.
    #[serde(rename_all = "camelCase")]
    AvailableCommands {
        commands: Vec<SlashCommand>,
    },
    /// The account the run is signed in to must be verified by its person
    /// before the provider serves it, said right before the errored `Done` it
    /// explains. Its address carries a one-time token: handed to the host in
    /// memory alone, never journaled, published or folded into a doc.
    VerificationAction(crate::VerificationAction),
    Error {
        message: String,
    },
    #[serde(rename_all = "camelCase")]
    InputRequested {
        request_id: String,
        questions: Vec<UserInputQuestion>,
    },
    #[serde(rename_all = "camelCase")]
    InputResolved {
        request_id: String,
        /// What the person answered, exactly as the run received it. Empty
        /// when the questions closed without an answer (dismissed, or the run
        /// stopped waiting). Absent on events written before answers were
        /// recorded — nothing is known about them.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        answers: Option<Vec<UserInputAnswer>>,
    },
    /// A confirmed new assignment. When tagged as Subagent, this reopens the
    /// same child transcript even if the provider does not echo the user text.
    #[serde(rename_all = "camelCase")]
    Steered {
        assistant_message_id: Option<String>,
        next_assistant_message_id: Option<String>,
        /// User message id whose steer the agent confirmed taking, when known.
        /// Omitted when unset for wire/log compatibility with older binaries.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message_id: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    Done {
        status: DoneStatus,
        result: Option<String>,
        error: Option<String>,
        session_id: Option<String>,
    },
    /// A USER-role message injected into a running session — today only seen
    /// wrapped in [`AgentEvent::Subagent`]: the PARENT agent steering its
    /// subagent mid-run (claude: a tagged user frame's text blocks). The
    /// engine writes it to the subagent doc as its own user entry, closing
    /// the streaming assistant segment above it — the subagent transcript
    /// then reads like any steered chat. Never emitted untagged (the parent
    /// chat's user messages come from doc commands, not the wire).
    #[serde(rename_all = "camelCase")]
    UserMessage {
        text: String,
    },
    /// An event belonging to a SUBAGENT's nested transcript, attributed to
    /// the spawning tool call (`parent_tool_use_id` = the parent-feed
    /// `ToolCall::id` that launched it). Never folded into the parent chat
    /// doc — the engine routes these to the subagent's own doc; the parent
    /// keeps only the spawn chip. The spawn `ToolCall` must come first: the
    /// engine opens that doc only for an id that already names one of the
    /// chat's spawn chips ([`ToolCall::is_subagent_spawn`]), and keeps
    /// traffic tagged with any other id in the run journal only. Additive:
    /// old consumers that don't match this variant drop the nested traffic,
    /// which is the pre-subagent-viz behavior.
    #[serde(rename_all = "camelCase")]
    Subagent {
        parent_tool_use_id: String,
        event: Box<AgentEvent>,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A patch of one file keeps it in `path` and its JSON as it was; one of
    /// several keeps them all in `paths`; an older journal's patch (no
    /// `paths`) reads back as it was written.
    #[test]
    fn a_patch_keeps_every_file_it_changes() {
        let one = ToolCall::apply_patch(["src/a.rs", " src/a.rs ", ""]);
        assert_eq!(one, ToolCall::ApplyPatch { path: Some("src/a.rs".into()), paths: Vec::new() });
        assert_eq!(serde_json::to_value(&one).unwrap(), serde_json::json!({ "kind": "applyPatch", "path": "src/a.rs" }));
        assert_eq!(one.patch_paths(), ["src/a.rs"]);

        let many = ToolCall::apply_patch(vec!["src/a.rs".to_owned(), "docs/Final Draft.md".to_owned(), "src/a.rs".to_owned()]);
        assert_eq!(many, ToolCall::ApplyPatch { path: None, paths: vec!["src/a.rs".into(), "docs/Final Draft.md".into()] });
        let json = serde_json::to_value(&many).unwrap();
        assert_eq!(json, serde_json::json!({ "kind": "applyPatch", "paths": ["src/a.rs", "docs/Final Draft.md"] }));
        assert_eq!(serde_json::from_value::<ToolCall>(json).unwrap(), many);
        assert_eq!(many.patch_paths(), ["src/a.rs", "docs/Final Draft.md"]);

        let none = ToolCall::apply_patch(Vec::<String>::new());
        assert_eq!(serde_json::to_value(&none).unwrap(), serde_json::json!({ "kind": "applyPatch" }));
        assert!(none.patch_paths().is_empty());
        let old: ToolCall = serde_json::from_value(serde_json::json!({ "kind": "applyPatch", "path": "x.rs" })).unwrap();
        assert_eq!(old, ToolCall::ApplyPatch { path: Some("x.rs".into()), paths: Vec::new() });
        assert!(ToolCall::ReadFile { path: "x.rs".into() }.patch_paths().is_empty());
    }

    /// A patch's text names its files in the `apply_patch` form or as a
    /// unified diff, a deleted file by its `---` line.
    #[test]
    fn a_patch_text_names_its_files() {
        let codex = "*** Begin Patch\n*** Add File: src/new.rs\n+fn main() {}\n*** Update File: src/lib.rs\n*** Move to: src/core.rs\n@@\n-a\n+++ not a file\n*** Delete File: docs/Old Notes.md\n*** Update File: src/lib.rs\n*** End Patch\n";
        assert_eq!(patch_files(codex), ["src/new.rs", "src/lib.rs", "src/core.rs", "docs/Old Notes.md"]);
        let unified = "diff --git a/src/a.rs b/src/a.rs\n--- a/src/a.rs\t2026-12-21 10:00\n+++ b/src/a.rs\t2026-12-21 10:01\n@@ -1 +1 @@\n-x\n+y\n--- /dev/null\n+++ b/src/new.rs\n@@ -0,0 +1 @@\n+z\n--- a/src/gone.rs\n+++ /dev/null\n@@ -1 +0,0 @@\n-w\n";
        assert_eq!(patch_files(unified), ["src/a.rs", "src/new.rs", "src/gone.rs"]);
        assert!(patch_files("just words").is_empty());
        assert!(patch_files("").is_empty());
        // Windows line ends read the same; a bare `@@` (no counts) still names its file.
        assert_eq!(patch_files(&codex.replace('\n', "\r\n")), ["src/new.rs", "src/lib.rs", "src/core.rs", "docs/Old Notes.md"]);
        assert_eq!(patch_files(&unified.replace('\n', "\r\n")), ["src/a.rs", "src/new.rs", "src/gone.rs"]);
        assert_eq!(patch_files("--- a/x.rs\n+++ b/x.rs\n@@\n"), ["x.rs"]);
        // A header naming no file is still the `apply_patch` form: its diff lines are its text.
        assert!(patch_files("*** Update File:   \n--- a/x.rs\n+++ b/x.rs\n").is_empty());
    }

    /// A unified diff's hunk is counted by its header, so a line it removes
    /// (`-- old`) or adds (`++ counter`) is never read as a file; one whose
    /// header overcounts still ends at the next file. Same fixtures as the
    /// app's `patchFiles` (`client/app/test/action-file-open.test.mjs`).
    #[test]
    fn a_unified_diffs_hunk_lines_are_never_its_files() {
        let one = "--- a/src/c.ts\n+++ b/src/c.ts\n@@ -1,3 +1,3 @@\n keep\n--- old\n+++ counter\n\\ No newline at end of file\n tail\n";
        assert_eq!(patch_files(one), ["src/c.ts"]);
        assert_eq!(patch_files(&one.replace('\n', "\r\n")), ["src/c.ts"]);
        assert_eq!(patch_input_files(&serde_json::json!({ "patchText": one })), ["src/c.ts"]);
        // A blank context line (its space trimmed) is still counted as one.
        let blank = "--- a/src/c.ts\n+++ b/src/c.ts\n@@ -1,3 +1,3 @@\n keep\n\n--- old\n+++ counter\n";
        assert_eq!(patch_files(blank), ["src/c.ts"]);
        // Several files, the first one's hunk holding `---` and `+++` lines before the second file's header.
        let many = "diff --git a/src/a.ts b/src/a.ts\n--- a/src/a.ts\n+++ b/src/a.ts\n@@ -1,2 +1,2 @@\n--- x\n+++ y\n ctx\ndiff --git a/src/b.ts b/src/b.ts\n--- a/src/b.ts\n+++ b/src/b.ts\n@@ -3 +3,2 @@\n-q\n+++ r\n+s\n";
        assert_eq!(patch_files(many), ["src/a.ts", "src/b.ts"]);
        // A removed `-- x` and added `++ y` that are exactly what the hunk still owes before its next hunk: its text.
        let exact = "--- a/x.rs\n+++ b/x.rs\n@@ -1 +1 @@\n--- old\n+++ new\n@@ -5 +5 @@\n-p\n+q\n";
        assert_eq!(patch_files(exact), ["x.rs"]);

        // Headers that overcount their bodies: the next file is still read.
        let over = "--- a/a.rs\n+++ b/a.rs\n@@ -1,5 +1,5 @@\n-a\n+b\ndiff --git a/b.rs b/b.rs\n--- a/b.rs\n+++ b/b.rs\n@@ -1 +1 @@\n-c\n+d\n";
        assert_eq!(patch_files(over), ["a.rs", "b.rs"]);
        // ... with a blank line and no `diff --git` before it,
        let spaced = "--- a/a.rs\n+++ b/a.rs\n@@ -1,4 +1,4 @@\n-a\n+b\n\n--- a/b.rs\n+++ b/b.rs\n@@ -1 +1 @@\n-c\n+d\n";
        assert_eq!(patch_files(spaced), ["a.rs", "b.rs"]);
        // ... on one side only,
        let after = "--- a/a.rs\n+++ b/a.rs\n@@ -1 +1,3 @@\n-a\n+b\n--- a/b.rs\n+++ b/b.rs\n@@ -1 +1 @@\n-c\n+d\n";
        assert_eq!(patch_files(after), ["a.rs", "b.rs"]);
        // ... or a `-` / `+` it has no room left for, ending at a deleted file.
        let gone = "--- a/a.rs\n+++ b/a.rs\n@@ -1 +1,3 @@\n-a\n+b\n--- a/gone.rs\n+++ /dev/null\n";
        assert_eq!(patch_files(gone), ["a.rs", "gone.rs"]);

        // A header overcounting by exactly the one removed and one added line still owed: a
        // `---`, `+++` pair naming one file (or `/dev/null` on one side) is the next file's,
        let over11 = "--- a/a.rs\n+++ b/a.rs\n@@ -1,2 +1,2 @@\n-a\n+b\n--- a/b.rs\n+++ b/b.rs\n@@ -1 +1 @@\n-c\n+d\n";
        assert_eq!(patch_files(over11), ["a.rs", "b.rs"]);
        assert_eq!(patch_files(&over11.replace('\n', "\r\n")), ["a.rs", "b.rs"]);
        // ... with a bare `@@` after it, or none (a truncated patch),
        let bare = "--- a/a.rs\n+++ b/a.rs\n@@ -1,2 +1,2 @@\n-a\n+b\n--- a/b.rs\n+++ b/b.rs\n@@\n-c\n+d\n";
        assert_eq!(patch_files(bare), ["a.rs", "b.rs"]);
        let cut = "--- a/a.rs\n+++ b/a.rs\n@@ -1,2 +1,2 @@\n-a\n+b\n--- a/b.rs\n+++ b/b.rs\n";
        assert_eq!(patch_files(cut), ["a.rs", "b.rs"]);
        // ... a file it adds or deletes, with a hunk after it or none.
        let added = "--- a/a.rs\n+++ b/a.rs\n@@ -1,2 +1,2 @@\n-a\n+b\n--- /dev/null\n+++ b/new.rs\n@@ -0,0 +1 @@\n+z\n";
        assert_eq!(patch_files(added), ["a.rs", "new.rs"]);
        assert_eq!(patch_files("--- a/a.rs\n+++ b/a.rs\n@@ -1,2 +1,2 @@\n-a\n+b\n--- /dev/null\n+++ b/new.rs\n"), ["a.rs", "new.rs"]);
        let deleted = "--- a/a.rs\n+++ b/a.rs\n@@ -1,2 +1,2 @@\n-a\n+b\n--- a/gone.rs\n+++ /dev/null\n@@ -1 +0,0 @@\n-w\n";
        assert_eq!(patch_files(deleted), ["a.rs", "gone.rs"]);
        assert_eq!(patch_files("--- a/a.rs\n+++ b/a.rs\n@@ -1,2 +1,2 @@\n-a\n+b\n--- a/gone.rs\n+++ /dev/null\n"), ["a.rs", "gone.rs"]);
        // A hunk's own removed `-- x ` and added `++ x` (no `a/`, `b/`) stay its text, owed or not,
        let trailing = "--- a/x.rs\n+++ b/x.rs\n@@ -1,2 +1,2 @@\n ctx\n--- x \n+++ x\n";
        assert_eq!(patch_files(trailing), ["x.rs"]);
        let wide = "--- a/x.rs\n+++ b/x.rs\n@@ -1,3 +1,3 @@\n--- x \n+++ x\n tail\n";
        assert_eq!(patch_files(wide), ["x.rs"]);
        // ... as do empty headers and a `/dev/null` on both sides, before a next hunk.
        let empty = "--- a/x.rs\n+++ b/x.rs\n@@ -1 +1 @@\n--- \n+++ \n@@ -5 +5 @@\n-p\n+q\n";
        assert_eq!(patch_files(empty), ["x.rs"]);
        let nulls = "--- a/x.rs\n+++ b/x.rs\n@@ -1 +1 @@\n--- /dev/null\n+++ /dev/null\n@@ -5 +5 @@\n-p\n+q\n";
        assert_eq!(patch_files(nulls), ["x.rs"]);
        // `exact` above (two different names) is still its text.
        assert_eq!(patch_files(exact), ["x.rs"]);

        assert_eq!(hunk_counts("@@ -1,3 +1,4 @@ fn main"), Some((3, 4)));
        assert_eq!(hunk_counts("@@ -0,0 +1 @@"), Some((0, 1)));
        assert_eq!(hunk_counts("@@ -1 +1,x @@"), None);
        assert_eq!(hunk_counts("@@"), None);
        assert_eq!(hunk_counts("@@@ -1 -1 +1 @@@"), None);
    }

    /// A patch tool's input names its files by a path, a list, or its
    /// patch's text; together they make one patch call.
    #[test]
    fn a_patch_tools_input_names_its_files() {
        let text = "*** Begin Patch\n*** Update File: src/a.rs\n*** Add File: src/b.rs\n*** End Patch";
        let input = serde_json::json!({ "patchText": text });
        assert_eq!(patch_input_files(&input), ["src/a.rs", "src/b.rs"]);
        let listed = serde_json::json!({ "files": ["src/a.rs", { "path": "src/c.rs" }, 3], "patch": text });
        assert_eq!(
            ToolCall::apply_patch(patch_input_files(&listed)),
            ToolCall::ApplyPatch { path: None, paths: vec!["src/a.rs".into(), "src/c.rs".into(), "src/b.rs".into()] }
        );
        let one = serde_json::json!({ "path": "src/a.rs", "input": "*** Update File: src/a.rs" });
        assert_eq!(ToolCall::apply_patch(patch_input_files(&one)), ToolCall::ApplyPatch { path: Some("src/a.rs".into()), paths: Vec::new() });
        assert!(patch_input_files(&serde_json::Value::Null).is_empty());
    }

    /// A compaction is journaled as `compacted`, its figures in camelCase and
    /// left out where the harness said none.
    #[test]
    fn a_compaction_reads_and_writes_as_compacted() {
        let full = AgentEvent::Compacted {
            before_tokens: Some(180_000),
            after_tokens: Some(9_000),
            trigger: Some("auto".into()),
        };
        assert_eq!(
            serde_json::to_value(&full).unwrap(),
            serde_json::json!({ "type": "compacted", "beforeTokens": 180000, "afterTokens": 9000, "trigger": "auto" })
        );
        let bare = AgentEvent::Compacted { before_tokens: None, after_tokens: None, trigger: None };
        assert_eq!(serde_json::to_value(&bare).unwrap(), serde_json::json!({ "type": "compacted" }));
        let back: AgentEvent = serde_json::from_value(serde_json::json!({ "type": "compacted" })).unwrap();
        assert_eq!(back, bare);
    }

    /// A steer confirmation names the message it took as `messageId`, left
    /// out when unknown so older readers and journals keep their shape.
    #[test]
    fn a_steered_message_id_is_optional_on_the_wire() {
        let legacy: AgentEvent = serde_json::from_value(serde_json::json!({
            "type": "steered",
            "assistantMessageId": "a-1",
            "nextAssistantMessageId": "a-2",
        }))
        .unwrap();
        assert_eq!(
            legacy,
            AgentEvent::Steered {
                assistant_message_id: Some("a-1".into()),
                next_assistant_message_id: Some("a-2".into()),
                message_id: None,
            }
        );
        let untagged = serde_json::to_value(&legacy).unwrap();
        assert!(untagged.get("messageId").is_none(), "{untagged}");
        let tagged = AgentEvent::Steered {
            assistant_message_id: None,
            next_assistant_message_id: None,
            message_id: Some("msg_1".into()),
        };
        let wire = serde_json::to_value(&tagged).unwrap();
        assert_eq!(wire["messageId"], "msg_1");
        assert_eq!(wire["type"], "steered");
        let back: AgentEvent = serde_json::from_value(wire).unwrap();
        assert_eq!(back, tagged);
    }

    /// `persistent` round-trips as its own word; the other levels keep
    /// theirs (Pi sends the serde word as its thinking level).
    #[test]
    fn persistent_reasoning_level_round_trips_as_its_word() {
        assert_eq!(
            serde_json::to_value(ReasoningLevel::Persistent).unwrap(),
            serde_json::json!("persistent")
        );
        let back: ReasoningLevel =
            serde_json::from_value(serde_json::json!("persistent")).unwrap();
        assert_eq!(back, ReasoningLevel::Persistent);
        for (level, word) in [
            (ReasoningLevel::XHigh, "xhigh"),
            (ReasoningLevel::Max, "max"),
            (ReasoningLevel::Ultra, "ultra"),
            (ReasoningLevel::Ultracode, "ultracode"),
        ] {
            assert_eq!(serde_json::to_value(level).unwrap(), serde_json::json!(word));
        }
    }

    #[test]
    fn auto_ranks_between_auto_accept_edits_and_full_access() {
        let ws = SandboxLevel::WorkspaceWrite;
        // A supervised or auto-accept-edits chat can't hand work to Auto.
        for max in [AccessMode::Supervised, AccessMode::AutoAcceptEdits] {
            assert_eq!(
                cap_access((ws, AccessMode::Auto), (ws, max)),
                (ws, max, true)
            );
        }
        // Auto caps full access, and lets Auto and what's below it through.
        assert_eq!(
            cap_access((ws, AccessMode::FullAccess), (ws, AccessMode::Auto)),
            (ws, AccessMode::Auto, true)
        );
        for asked in [
            AccessMode::Supervised,
            AccessMode::AutoAcceptEdits,
            AccessMode::Auto,
        ] {
            assert_eq!(
                cap_access((ws, asked), (ws, AccessMode::Auto)),
                (ws, asked, false)
            );
        }
        assert_eq!(
            serde_json::to_string(&AccessMode::Auto).unwrap(),
            "\"auto\""
        );
    }

    #[test]
    fn auto_falls_back_to_the_nearest_stricter_mode() {
        use AccessMode::*;
        assert_eq!(Auto.honored_by(&AccessMode::WITH_AUTO), Some(Auto));
        assert_eq!(Auto.honored_by(&AccessMode::ALL), Some(AutoAcceptEdits));
        assert_eq!(Auto.honored_by(&[Supervised, FullAccess]), Some(Supervised));
        // With no safe fallback, the caller must refuse to run.
        assert_eq!(Auto.honored_by(&[FullAccess]), None);
        assert_eq!(Auto.honored_by(&[]), None);
        // The other modes fall back as before.
        assert_eq!(Supervised.honored_by(&[FullAccess]), Some(FullAccess));
        assert_eq!(
            AutoAcceptEdits.honored_by(&AccessMode::ALL),
            Some(AutoAcceptEdits)
        );
    }

    #[test]
    fn agent_event_round_trips() {
        let ev = AgentEvent::ToolCall {
            id: "t1".into(),
            call: ToolCall::Exec {
                command: "cargo test".into(),
                description: None,
            },
        };
        let json = serde_json::to_string(&ev).unwrap();
        assert_eq!(serde_json::from_str::<AgentEvent>(&json).unwrap(), ev);
    }

    /// An exec call written before `description` existed reads back with
    /// none, one without a description writes the old shape exactly, and
    /// one with a description round-trips it.
    #[test]
    fn exec_description_is_backward_compatible() {
        let old: ToolCall = serde_json::from_str(r#"{"kind":"exec","command":"ls"}"#).unwrap();
        assert_eq!(
            old,
            ToolCall::Exec {
                command: "ls".into(),
                description: None,
            }
        );
        assert_eq!(
            serde_json::to_string(&old).unwrap(),
            r#"{"kind":"exec","command":"ls"}"#
        );

        let described = ToolCall::Exec {
            command: "cargo test -p zeron-proto".into(),
            description: Some("Run the proto tests".into()),
        };
        let json = serde_json::to_value(&described).unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "kind": "exec",
                "command": "cargo test -p zeron-proto",
                "description": "Run the proto tests",
            })
        );
        assert_eq!(serde_json::from_value::<ToolCall>(json).unwrap(), described);
    }

    /// The node reads a persisted prompt by its tag alone.
    #[test]
    fn prompt_persisted_is_a_bare_tag() {
        let json = serde_json::to_string(&AgentEvent::PromptPersisted).unwrap();
        assert_eq!(json, r#"{"type":"promptPersisted"}"#);
        assert_eq!(
            serde_json::from_str::<AgentEvent>(&json).unwrap(),
            AgentEvent::PromptPersisted
        );
    }

    /// The journal and the node read the reset by its tag alone, plain and
    /// wrapped for a subagent.
    #[test]
    fn attempt_reset_is_a_bare_tag() {
        let json = serde_json::to_string(&AgentEvent::AttemptReset).unwrap();
        assert_eq!(json, r#"{"type":"attemptReset"}"#);
        assert_eq!(
            serde_json::from_str::<AgentEvent>(&json).unwrap(),
            AgentEvent::AttemptReset
        );
        let tagged = AgentEvent::Subagent {
            parent_tool_use_id: "t".into(),
            event: Box::new(AgentEvent::AttemptReset),
        };
        let json = serde_json::to_string(&tagged).unwrap();
        assert_eq!(
            json,
            r#"{"type":"subagent","parentToolUseId":"t","event":{"type":"attemptReset"}}"#
        );
        assert_eq!(serde_json::from_str::<AgentEvent>(&json).unwrap(), tagged);
    }

    /// Drivers spell the key differently; the chip must not care which one
    /// spawned the child. Non-spawns never answer, whatever they carry.
    #[test]
    fn subagent_model_reads_every_spelling_and_only_off_a_spawn() {
        let spawn = |input: serde_json::Value| ToolCall::Unknown {
            name: "Agent: scan".into(),
            input: Some(input),
        };
        for key in SUBAGENT_MODEL_KEYS {
            let call = spawn(serde_json::json!({ key: "haiku" }));
            assert_eq!(call.subagent_model(), Some("haiku"), "key {key}");
        }
        // An MCP-shaped spawn (cursor routes its `task` through MCP) too.
        assert_eq!(
            ToolCall::Mcp {
                server: "s".into(),
                tool: "Agent: scan".into(),
                input: Some(serde_json::json!({ "model": "sonnet" })),
            }
            .subagent_model(),
            Some("sonnet")
        );
        // Not a spawn: the name gate wins over the key.
        assert_eq!(
            ToolCall::Unknown {
                name: "Bash".into(),
                input: Some(serde_json::json!({ "model": "haiku" })),
            }
            .subagent_model(),
            None
        );
        // A spawn that named nothing usable inherits — nothing to render.
        assert_eq!(
            spawn(serde_json::json!({ "model": " " })).subagent_model(),
            None
        );
        assert_eq!(
            spawn(serde_json::json!({ "prompt": "x" })).subagent_model(),
            None
        );
        assert_eq!(
            ToolCall::Unknown {
                name: "Agent".into(),
                input: None
            }
            .subagent_model(),
            None
        );
        // Non-string values are not names.
        assert_eq!(
            spawn(serde_json::json!({ "model": 5 })).subagent_model(),
            None
        );
    }

    /// A prompt's prefix is additive: absent on the wire unless set, read as
    /// none from an older sender, and the two make one text, split back only
    /// where nothing of it changes.
    #[test]
    fn a_prompt_prefix_is_additive_and_joins_byte_for_byte() {
        let old = r#"{"prompt":"p","model":null,"reasoning":null,"cwd":".","sandbox":"workspace-write","resume":null}"#;
        let mut request: RunRequest = serde_json::from_str(old).unwrap();
        assert_eq!(request.prompt_prefix, None);
        assert_eq!(request.combined_prompt(), "p");
        assert!(serde_json::to_value(&request).unwrap().get("promptPrefix").is_none());
        request.prompt_prefix = Some(String::new());
        assert_eq!(request.combined_prompt(), "p", "an empty one is none");
        request.prompt_prefix = Some("rules".into());
        assert_eq!(request.combined_prompt(), "rules\n\np");
        let wire = serde_json::to_value(&request).unwrap();
        assert_eq!((&wire["prompt"], &wire["promptPrefix"]), (&serde_json::json!("p"), &serde_json::json!("rules")));
        assert_eq!(serde_json::from_value::<RunRequest>(wire).unwrap(), request);

        assert_eq!(split_prompt("rules\n\np", "p"), Some(("rules", "p")));
        assert_eq!(split_prompt("a\n\nhi\n\nhi", "hi"), Some(("a\n\nhi", "hi")), "the last one");
        for (whole, words) in [("p", "p"), ("\n\np", "p"), ("rules p", "p"), ("rules\n\np!", "p"), ("", "")] {
            assert_eq!(split_prompt(whole, words), None, "{whole:?}");
        }
    }

    #[test]
    fn run_request_attachments_default_and_round_trip() {
        // Old-wire JSON without the field parses (additive compat)…
        let old = r#"{"prompt":"p","model":null,"reasoning":null,"cwd":".","sandbox":"workspace-write","resume":null}"#;
        let req: RunRequest = serde_json::from_str(old).unwrap();
        assert!(req.attachments.is_empty());
        // …and an empty list serializes away (old readers never see it).
        let json = serde_json::to_value(&req).unwrap();
        assert!(json.get("attachments").is_none());
        // Populated lists round-trip.
        let req = RunRequest {
            attachments: vec!["/tmp/a.png".into()],
            ..req
        };
        let round: RunRequest =
            serde_json::from_value(serde_json::to_value(&req).unwrap()).unwrap();
        assert_eq!(round.attachments, vec!["/tmp/a.png".to_string()]);
    }

    #[test]
    fn run_request_worktree_default_and_round_trip() {
        // Old-wire JSON without the field parses (additive compat)…
        let old = r#"{"prompt":"p","model":null,"reasoning":null,"cwd":".","sandbox":"workspace-write","resume":null}"#;
        let req: RunRequest = serde_json::from_str(old).unwrap();
        assert!(req.worktree.is_none());
        // …and `None` serializes away (old readers never see it).
        let json = serde_json::to_value(&req).unwrap();
        assert!(json.get("worktree").is_none());
        // A populated spec round-trips camelCased.
        let req = RunRequest {
            worktree: Some(WorktreeSpec {
                repo_path: "/repos/comet".into(),
                base: "main".into(),
                space_id: Some("space-1".into()),
            }),
            ..req
        };
        let json = serde_json::to_value(&req).unwrap();
        assert_eq!(json["worktree"]["repoPath"], "/repos/comet");
        assert_eq!(json["worktree"]["spaceId"], "space-1");
        let round: RunRequest = serde_json::from_value(json).unwrap();
        assert_eq!(round.worktree, req.worktree);
    }

    /// Credential-broker secrets ride `RunRequest::env` from the host to the
    /// harness only: they must never reach the wire, the session doc, or the
    /// journal, and a sender can never inject them.
    #[test]
    fn run_request_env_never_serializes_or_deserializes() {
        let old = r#"{"prompt":"p","model":null,"reasoning":null,"cwd":".","sandbox":"workspace-write","resume":null}"#;
        let mut req: RunRequest = serde_json::from_str(old).unwrap();
        assert!(req.env.is_empty());
        req.env
            .insert("GH_TOKEN".into(), "ghu_secret_token_value".into());
        req.env
            .insert("ANTHROPIC_API_KEY".into(), "sk-ant-secret".into());
        let json = serde_json::to_string(&req).unwrap();
        assert!(!json.contains("ghu_secret_token_value"), "{json}");
        assert!(!json.contains("sk-ant-secret"), "{json}");
        assert!(!json.contains("GH_TOKEN"), "{json}");
        assert!(!json.contains("\"env\""), "{json}");
        let round: RunRequest = serde_json::from_str(&json).unwrap();
        assert!(round.env.is_empty());
        // A hostile sender spelling the field out is ignored too.
        let injected = r#"{"prompt":"p","model":null,"reasoning":null,"cwd":".","sandbox":"workspace-write","resume":null,"env":{"LD_PRELOAD":"/tmp/x.so"}}"#;
        let req: RunRequest = serde_json::from_str(injected).unwrap();
        assert!(req.env.is_empty());
        // Debug shows which variables were set, never their values.
        let mut req = req;
        req.env
            .insert("GH_TOKEN".into(), "ghu_secret_token_value".into());
        let printed = format!("{req:?}");
        assert!(printed.contains("GH_TOKEN"), "{printed}");
        assert!(!printed.contains("ghu_secret_token_value"), "{printed}");
    }

    fn mcp_server_with_secrets(name: &str, key: &str, url: &str) -> McpServer {
        McpServer {
            name: name.into(),
            command: "/usr/local/bin/pill-tools".into(),
            args: vec!["mcp".into(), "--stdio".into()],
            env: [
                ("PILL_TOOLS_KEY".to_string(), key.to_string()),
                ("PILL_MCP_HTTP_URL".to_string(), url.to_string()),
            ]
            .into_iter()
            .collect(),
            ..McpServer::default()
        }
    }

    /// An HTTP server's `headers` carry the thread's bearer token: Debug
    /// shows which headers were set, never their values, and its `url`
    /// without anything secret in it.
    #[test]
    fn mcp_server_debug_shows_header_keys_never_values() {
        let server = McpServer {
            name: "pill".into(),
            url: Some("http://user:pw_secret@127.0.0.1:4711/mcp?token=q_secret#f_secret".into()),
            headers: [("Authorization".to_owned(), "Bearer tk_bearer_secret_value".to_owned())].into_iter().collect(),
            ..McpServer::default()
        };
        for printed in [format!("{server:?}"), format!("{server:#?}")] {
            assert!(printed.contains("Authorization"), "{printed}");
            assert!(printed.contains("http://127.0.0.1:4711/mcp"), "{printed}");
            for secret in ["tk_bearer_secret_value", "pw_secret", "q_secret", "f_secret", "user:"] {
                assert!(!printed.contains(secret), "{secret} in {printed}");
            }
        }
        let mut request: RunRequest = serde_json::from_str(r#"{"prompt":"p","model":null,"reasoning":null,"cwd":".","sandbox":"workspace-write","resume":null}"#).unwrap();
        request.extra_mcp = vec![server];
        assert!(!format!("{request:?}").contains("tk_bearer_secret_value"));
        assert_eq!(redacted_url("127.0.0.1:1/mcp?x=1"), "127.0.0.1:1/mcp");
        assert_eq!(redacted_url("https://host"), "https://host");
    }

    /// A stdio server's JSON is what it always was (no `url`, no
    /// `headers`), JSON without them still reads, and an HTTP server's
    /// round-trips with neither `command` nor `args` needed.
    #[test]
    fn mcp_server_serde_keeps_stdio_json_and_round_trips_http() {
        let stdio = McpServer {
            name: "pill".into(),
            command: "pill-node".into(),
            args: vec!["tools".into()],
            env: [("A".to_owned(), "1".to_owned())].into_iter().collect(),
            ..McpServer::default()
        };
        let json = serde_json::to_value(&stdio).unwrap();
        assert_eq!(json, serde_json::json!({ "name": "pill", "command": "pill-node", "args": ["tools"], "env": { "A": "1" } }));
        assert!(!stdio.is_http());
        let old: McpServer = serde_json::from_str(r#"{"name":"pill","command":"pill-node"}"#).unwrap();
        assert_eq!((old.url, old.headers.is_empty(), old.args.is_empty()), (None, true, true));
        let http: McpServer = serde_json::from_str(r#"{"name":"pill","url":"http://127.0.0.1:1/mcp","headers":{"Authorization":"Bearer t"}}"#).unwrap();
        assert!(http.is_http() && http.command.is_empty());
        assert_eq!(serde_json::from_value::<McpServer>(serde_json::to_value(&http).unwrap()).unwrap(), http);
        assert!(!McpServer { url: Some("  ".into()), ..McpServer::default() }.is_http());
    }

    /// A server takes one call at a time unless its host says otherwise:
    /// JSON without the mark reads as `false`, `false` is never written, and
    /// `true` round-trips.
    #[test]
    fn mcp_server_parallel_tool_calls_are_off_unless_said() {
        assert!(!McpServer::default().supports_parallel_tool_calls);
        let plain: McpServer = serde_json::from_str(r#"{"name":"pill","command":"pill-node"}"#).unwrap();
        assert!(!plain.supports_parallel_tool_calls);
        assert!(serde_json::to_value(&plain).unwrap().get("supportsParallelToolCalls").is_none());
        let parallel = McpServer { supports_parallel_tool_calls: true, ..plain };
        let json = serde_json::to_value(&parallel).unwrap();
        assert_eq!(json["supportsParallelToolCalls"], true);
        assert_eq!(serde_json::from_value::<McpServer>(json).unwrap(), parallel);
        assert!(format!("{parallel:?}").contains("supports_parallel_tool_calls: true"));
    }

    /// An MCP server's `env` carries the host's tool key and endpoint: Debug
    /// shows which variables were set, never their values.
    #[test]
    fn mcp_server_debug_shows_env_keys_never_values() {
        let server = mcp_server_with_secrets(
            "pill",
            "ptk_synthetic_secret_key_value",
            "https://synthetic-secret-host.invalid/mcp?token=synthetic_url_token",
        );
        let printed = format!("{server:?}");
        assert!(printed.contains("PILL_TOOLS_KEY"), "{printed}");
        assert!(printed.contains("PILL_MCP_HTTP_URL"), "{printed}");
        assert!(printed.contains("\"pill\""), "{printed}");
        assert!(printed.contains("/usr/local/bin/pill-tools"), "{printed}");
        assert!(printed.contains("--stdio"), "{printed}");
        assert!(!printed.contains("ptk_synthetic_secret_key_value"), "{printed}");
        assert!(!printed.contains("synthetic-secret-host"), "{printed}");
        assert!(!printed.contains("synthetic_url_token"), "{printed}");
        let pretty = format!("{server:#?}");
        assert!(!pretty.contains("ptk_synthetic_secret_key_value"), "{pretty}");
        assert!(!pretty.contains("synthetic-secret-host"), "{pretty}");
    }

    /// A request's `mcp` and `extra_mcp` print through `McpServer`'s Debug,
    /// so neither they nor the request's own `env` leak a value.
    #[test]
    fn run_request_debug_never_prints_any_env_value() {
        let old = r#"{"prompt":"p","model":null,"reasoning":null,"cwd":".","sandbox":"workspace-write","resume":null}"#;
        let mut req: RunRequest = serde_json::from_str(old).unwrap();
        req.mcp = Some(mcp_server_with_secrets(
            "pill",
            "ptk_mcp_secret_value",
            "https://mcp-secret-host.invalid/mcp",
        ));
        req.extra_mcp = vec![
            mcp_server_with_secrets(
                "plugin-a",
                "ptk_extra_a_secret_value",
                "https://extra-a-secret-host.invalid/mcp",
            ),
            mcp_server_with_secrets(
                "plugin-b",
                "ptk_extra_b_secret_value",
                "https://extra-b-secret-host.invalid/mcp",
            ),
        ];
        req.env
            .insert("GH_TOKEN".into(), "ghu_request_secret_value".into());
        for printed in [format!("{req:?}"), format!("{req:#?}")] {
            for key in ["PILL_TOOLS_KEY", "PILL_MCP_HTTP_URL", "GH_TOKEN"] {
                assert!(printed.contains(key), "{printed}");
            }
            for name in ["plugin-a", "plugin-b"] {
                assert!(printed.contains(name), "{printed}");
            }
            for secret in [
                "ptk_mcp_secret_value",
                "mcp-secret-host",
                "ptk_extra_a_secret_value",
                "extra-a-secret-host",
                "ptk_extra_b_secret_value",
                "extra-b-secret-host",
                "ghu_request_secret_value",
            ] {
                assert!(!printed.contains(secret), "{printed}");
            }
        }
    }

    #[test]
    fn harness_id_uses_kebab_case() {
        assert_eq!(
            serde_json::to_string(&HarnessId::ClaudeCode).unwrap(),
            "\"claude-code\""
        );
    }

    #[test]
    fn harness_update_status_uses_stable_wire_names() {
        let status = HarnessUpdateStatus {
            harness: HarnessId::ClaudeCode,
            installed_version: Some("1.0.0".into()),
            latest_version: Some("1.1.0".into()),
            channel: Some("stable".into()),
            source: HarnessInstallSource::Npm,
            policy: HarnessUpdatePolicy::AutoWhenIdle,
            phase: HarnessUpdatePhase::WaitingForIdle,
            progress: None,
            checked_at: Some(42),
            error: None,
            can_apply: true,
            manual_command: Some("claude update".into()),
            wait_reason: None,
            compatibility: None,
            held_back: None,
        };
        let json = serde_json::to_value(&status).unwrap();
        // Older peers neither send nor expect the compatibility fields.
        assert!(json.get("compatibility").is_none() && json.get("heldBack").is_none());
        assert_eq!(json["harness"], "claude-code");
        assert_eq!(json["installedVersion"], "1.0.0");
        assert_eq!(json["policy"], "auto-when-idle");
        assert_eq!(json["phase"], "waiting-for-idle");
        assert_eq!(json["canApply"], true);
        assert_eq!(
            serde_json::from_value::<HarnessUpdateStatus>(json.clone()).unwrap(),
            status
        );
        let mut legacy = json;
        legacy.as_object_mut().unwrap().remove("canApply");
        assert!(
            !serde_json::from_value::<HarnessUpdateStatus>(legacy)
                .unwrap()
                .can_apply
        );
    }

    #[test]
    fn manual_checks_do_not_claim_an_available_update() {
        let mut status: HarnessUpdateStatus = serde_json::from_value(serde_json::json!({
            "harness": "cursor",
            "phase": "manual-action-required",
            "canApply": true,
        }))
        .unwrap();
        assert!(!status.show_update_notice());
        status.phase = HarnessUpdatePhase::Available;
        status.latest_version = Some("2.0.0".into());
        status.can_apply = false;
        assert!(
            status.show_update_notice(),
            "known manual releases still need attention"
        );
        status.phase = HarnessUpdatePhase::Installing;
        assert!(status.show_update_notice());
    }
}

/// Host-owned context snapshot, replicated with the chat document.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextUsage {
    pub tokens: Option<u64>,
    pub window: Option<u64>,
}

impl ContextUsage {
    pub fn fraction(self) -> Option<f64> {
        Some(self.tokens? as f64 / self.window.filter(|n| *n > 0)? as f64)
    }
}

#[cfg(test)]
mod generated_image_tests {
    use super::*;

    #[test]
    fn generated_image_event_round_trip() {
        let event = AgentEvent::GeneratedImage {
            id: "item:image".into(),
            path: "/uploads/generated.png".into(),
            name: "generated.png".into(),
            mime_type: "image/png".into(),
        };
        let value = serde_json::to_value(&event).unwrap();
        assert_eq!(value["type"], "generatedImage");
        assert_eq!(value["mimeType"], "image/png");
        assert_eq!(serde_json::from_value::<AgentEvent>(value).unwrap(), event);
    }
}

#[cfg(test)]
mod todo_item_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn legacy_items_without_status_derive_from_done() {
        let done: TodoItem = serde_json::from_value(json!({ "text": "a", "done": true })).unwrap();
        let open: TodoItem = serde_json::from_value(json!({ "text": "b", "done": false })).unwrap();
        assert_eq!(done.status(), TodoStatus::Completed);
        assert_eq!(open.status(), TodoStatus::Pending);
        assert_eq!(open.status, None);
    }

    #[test]
    fn only_in_progress_adds_a_field_so_other_docs_are_unchanged() {
        let pending = serde_json::to_value(TodoItem::new("a", TodoStatus::Pending)).unwrap();
        let done = serde_json::to_value(TodoItem::new("b", TodoStatus::Completed)).unwrap();
        let active = serde_json::to_value(TodoItem::new("c", TodoStatus::InProgress)).unwrap();
        assert_eq!(pending, json!({ "text": "a", "done": false }));
        assert_eq!(done, json!({ "text": "b", "done": true }));
        assert_eq!(
            active,
            json!({ "text": "c", "done": false, "status": "inProgress" })
        );
    }

    #[test]
    fn unknown_status_falls_back_to_done_instead_of_failing_the_call() {
        let call: ToolCall = serde_json::from_value(json!({
            "kind": "todo",
            "items": [
                { "text": "a", "done": false, "status": "blocked" },
                { "text": "b", "done": true, "status": 7 },
            ]
        }))
        .unwrap();
        let ToolCall::Todo { items } = call else {
            panic!("expected a todo call");
        };
        assert_eq!(items[0].status(), TodoStatus::Pending);
        assert_eq!(items[1].status(), TodoStatus::Completed);
    }

    #[test]
    fn done_outranks_a_stale_status() {
        let item = TodoItem {
            text: "a".into(),
            done: true,
            status: Some(TodoStatus::InProgress),
        };
        assert_eq!(item.status(), TodoStatus::Completed);
    }

    #[test]
    fn harness_status_strings_decode() {
        assert_eq!(TodoStatus::parse("completed"), TodoStatus::Completed);
        assert_eq!(TodoStatus::parse("in_progress"), TodoStatus::InProgress);
        assert_eq!(TodoStatus::parse("inProgress"), TodoStatus::InProgress);
        assert_eq!(TodoStatus::parse("pending"), TodoStatus::Pending);
        assert_eq!(TodoStatus::parse("cancelled"), TodoStatus::Pending);
        assert_eq!(TodoStatus::parse(""), TodoStatus::Pending);
    }
}

#[cfg(test)]
mod turn_silence_tests {
    use super::*;

    #[test]
    fn a_turn_silence_error_reads_back_and_nothing_else_does() {
        let error = turn_silence_error("Antigravity", "stopped responding", "10 min");
        assert_eq!(
            error,
            "Antigravity stopped responding for 10 min, so the turn was ended."
        );
        assert!(is_turn_silence_error(&error));
        assert!(is_turn_silence_error(&turn_silence_error("Grok", "didn't respond", "1 s")));
        for other in [
            "Antigravity is unresponsive — the run was closed.",
            "Run interrupted by engine shutdown",
            "429 Too Many Requests",
            "Not signed in to Antigravity",
        ] {
            assert!(!is_turn_silence_error(other), "{other}");
        }
    }

    #[test]
    fn only_a_restore_timeout_reads_as_one() {
        for restore in [
            // The harness's bounded restore, as the run's Done carries it.
            "Antigravity could not restore session agy-1; the next message tries again: \
             session/resume: restoring the session did not finish within 90s",
            "Grok could not restore session s-1; the next message tries again: \
             session/load: the history replay did not finish within 90s; stderr: booting",
            // The outer handshake bound naming a restore phase.
            "Antigravity did not complete the ACP handshake within 210s \
             (stalled during session/resume for 205s)",
            "Grok did not complete the ACP handshake within 210s \
             (stalled during session/load for 120s)",
            "SESSION/RESUME: RESTORING THE SESSION DID NOT FINISH WITHIN 1s",
        ] {
            assert!(is_restore_timeout_error(restore), "{restore}");
        }
        for other in [
            "Antigravity did not complete the ACP handshake within 120s during initialize for 110s \
             (the agent may be waiting for a login — try running it once in a terminal)",
            "Antigravity did not complete the ACP handshake within 120s during authenticate for 110s \
             (the agent may be waiting for a login — try running it once in a terminal)",
            "Antigravity did not complete the ACP handshake within 120s \
             (stalled during session/new for 110s)",
            "Antigravity did not complete the ACP handshake within 120s \
             (stalled during session/config for 3s)",
            "Antigravity exited during the ACP handshake (session/resume); \
             Antigravity crashed (exit status 1)",
            "Antigravity could not restore session agy-1; the next message tries again: \
             session store is locked (code -32603)",
            // A restore that failed otherwise, whose stderr happens to say
            // "did not finish within".
            "session/resume: failed; stderr: mcp server did not finish within 5s",
            "Antigravity could not restore session agy-1; the next message tries again: \
             session/load: Internal error (code -32603); stderr: indexing did not finish within 2s",
            "Antigravity stopped responding for 10 min, so the turn was ended.",
            "Not signed in to Antigravity",
            "429 Too Many Requests",
            "session/new returned no sessionId",
        ] {
            assert!(!is_restore_timeout_error(other), "{other}");
        }
    }

    #[test]
    fn only_a_fresh_handshake_stall_reads_as_one() {
        for stall in [
            "Antigravity did not complete the ACP handshake within 60s \
             (stalled during session/new for 60s)",
            "Antigravity did not complete the ACP handshake within 60s \
             (stalled during session/new for 60s); stderr: <node engine dir>/adapters/antigravity-acp/1.5.2/\
             agy_acp_server.par/google3/third_party/py/google/genai/types.py",
            "Antigravity did not complete the ACP handshake within 120s \
             (stalled during session/config for 3s)",
            "GROK DID NOT COMPLETE THE ACP HANDSHAKE WITHIN 60S (STALLED DURING SESSION/NEW FOR 60S)",
        ] {
            assert!(is_fresh_handshake_stall(stall), "{stall}");
            assert!(!is_restore_timeout_error(stall), "{stall}");
        }
        for other in [
            "Antigravity did not complete the ACP handshake within 120s during initialize for 110s \
             (the agent may be waiting for a login — try running it once in a terminal)",
            "Antigravity did not complete the ACP handshake within 120s during authenticate for 110s \
             (the agent may be waiting for a login — try running it once in a terminal)",
            "Antigravity did not complete the ACP handshake within 210s \
             (stalled during session/resume for 205s)",
            "Grok did not complete the ACP handshake within 210s \
             (stalled during session/load for 120s)",
            // A login-waiting stall whose stderr happens to name session/new.
            "Antigravity did not complete the ACP handshake within 120s during initialize for 110s \
             (the agent may be waiting for a login — try running it once in a terminal); \
             stderr: retrying (stalled during session/new)",
            "Antigravity exited during the ACP handshake (session/new); \
             Antigravity exited unexpectedly (exit code 1)",
            "Antigravity isn't signed in. Sign in to Antigravity and try again.",
            "Not signed in to Antigravity",
            "agent does not advertise requested model gemini-4-neon",
            "429 Too Many Requests",
            "session/new returned no sessionId",
            "Antigravity stopped responding for 10 min, so the turn was ended.",
            "",
        ] {
            assert!(!is_fresh_handshake_stall(other), "{other}");
        }
    }

    #[test]
    fn only_a_passing_invalid_argument_reads_as_one() {
        for passing in [
            "Request contains an invalid argument.",
            "REQUEST CONTAINS AN INVALID ARGUMENT",
            "Antigravity ended the turn on a provider error: [400 Bad Request] Request contains an invalid argument.",
            "{\"error\":{\"code\":400,\"message\":\"Request contains an invalid argument.\",\"status\":\"INVALID_ARGUMENT\"}}",
        ] {
            assert!(is_invalid_argument_error(passing), "{passing}");
        }
        for other in [
            "",
            "INVALID_ARGUMENT: the stream was reset",
            "Invalid JSON payload received. Unknown name \"mode\": Request contains an invalid argument.",
            "Request contains an invalid argument. GenerateContentRequest.contents[4].parts: must not be empty",
            "INVALID_ARGUMENT: * GenerateContentRequest.tools[0].function_declarations[3]: Request contains an invalid argument",
            "API key not valid. Request contains an invalid argument.",
            "Request contains an invalid argument: model not found",
            "Request contains an invalid argument: the input context is too long",
            "Request contains an invalid argument: the prompt token count exceeds the maximum number of tokens allowed",
            "Antigravity stopped responding for 10 min, so the turn was ended.",
            "429 Too Many Requests",
        ] {
            assert!(!is_invalid_argument_error(other), "{other}");
        }
    }

    #[test]
    fn a_refused_history_poisons_the_session_on_every_provider() {
        for poisoned in [
            // Google's passing refusal still counts.
            "Request contains an invalid argument.",
            "400 {\"type\":\"error\",\"error\":{\"type\":\"invalid_request_error\",\"message\":\"messages.4: `tool_use` ids were found without `tool_result` blocks immediately after: toolu_01A. Each `tool_use` block must have a corresponding `tool_result` block in the next message.\"}}",
            "messages.6.content.0: unexpected `tool_use_id` found in `tool_result` blocks: toolu_9. Each `tool_result` block must have a corresponding `tool_use` block in the previous message.",
            "Claude Code API Error: 400 messages.1.content.0: Invalid `signature` in `thinking` block",
            "messages.3.content.1: `thinking` or `redacted_thinking` blocks in the latest assistant message cannot be modified. These blocks must remain as they were in the original response.",
            "An assistant message with 'tool_calls' must be followed by tool messages responding to each 'tool_call_id'. The following tool_call_ids did not have response messages: call_1",
            "Invalid parameter: messages with role 'tool' must be a response to a preceeding message with 'tool_calls'.",
            "No tool call found for function call output with call_id call_abc.",
            "No tool output found for function call call_abc.",
            "{\"error\":{\"code\":\"invalid_encrypted_content\",\"message\":\"The encrypted content for item rs_1 could not be verified.\"}}",
            "The encrypted content could not be decrypted or parsed.",
            "Function call is missing a thought_signature in functionCall parts.",
            "Corrupted thought signature.",
            "400 Invalid assistant tool calls",
            "Pi: 400 Bad Request: INVALID ASSISTANT TOOL CALLS",
            "messages.5.content.0.type: Expected `thinking` or `redacted_thinking`, but found `tool_use`. When `thinking` is enabled, a final `assistant` message must start with a thinking block (preceeding the lastmost set of `tool_use` and `tool_result` blocks).",
            "messages.2.content.1: `tool_use` ids must be unique",
            "messages.7: all messages must have non-empty content except for the optional final assistant message",
            "Item 'fc_1' of type 'function_call' was provided without its required 'reasoning' item: 'rs_1'.",
            "Item 'rs_1' of type 'reasoning' was provided without its required following item.",
            "Function call is missing a `thought_signature` in functionCall parts.",
            "Please ensure that the number of function response parts is equal to the number of function call parts of the function call turn.",
        ] {
            assert!(is_poisoned_session_error(poisoned), "{poisoned}");
        }
        for other in [
            "",
            "429 Too Many Requests",
            "529 Overloaded",
            "connection reset by peer",
            "stream ended unexpectedly",
            "Antigravity stopped responding for 10 min, so the turn was ended.",
            "prompt is too long: 210000 tokens > 200000 maximum",
            "Invalid assistant tool calls: model not found",
            "401 Unauthorized: invalid `signature` in `thinking` block",
            "HTTP 403 Invalid assistant tool calls",
            "Invalid assistant tool calls (content policy)",
            "Item with id 'rs_1' not found. Items are not persisted when `store` is set to false.",
            "tool_use ids were found",
        ] {
            assert!(!is_poisoned_session_error(other), "{other}");
        }
    }

    #[test]
    fn a_muse_reasoning_replay_refusal_poisons_its_session() {
        let error = "Muse Code's model refused to replay this session's earlier reasoning";
        assert!(is_poisoned_session_error_for(HarnessId::Muse, error));
        assert!(is_poisoned_session_error_for(
            HarnessId::Muse,
            &format!("Muse Code: {error}.")
        ));
        assert!(!is_poisoned_session_error_for(
            HarnessId::Muse,
            "Muse Code's model provider refused this request"
        ));
    }

    /// The hub's `POISONED_HISTORY` (`pill/crates/hub/src/runner/retry.rs`),
    /// every one, in its order: the hub runs a turn again on these and this
    /// crate's engine retires the session on them, so a change there must
    /// change this list too.
    #[test]
    fn the_poisoned_history_words_match_the_hubs() {
        const HUB_POISONED_HISTORY: &[&str] = &[
            "ids were found without `tool_result`", "ids were found without tool_result",
            "unexpected `tool_use_id`", "unexpected tool_use_id",
            "must have a corresponding `tool_use`", "must have a corresponding tool_use",
            "invalid `signature` in `thinking`", "invalid signature in thinking",
            "blocks in the latest assistant message cannot be modified",
            "must start with a thinking block", "`tool_use` ids must be unique",
            "tool_use ids must be unique", "all messages must have non-empty content",
            "must be followed by tool messages responding to each",
            "must be a response to a preceeding message with 'tool_calls'",
            "must be a response to a preceding message with 'tool_calls'",
            "no tool call found for function call output", "no tool output found for function call",
            "invalid_encrypted_content", "encrypted content could not be",
            "without its required 'reasoning' item", "without its required following item",
            "missing a thought_signature", "missing a `thought_signature`",
            "number of function response parts", "corrupted thought signature",
            "invalid thought signature", "invalid assistant tool calls",
            "refused to replay this session's earlier reasoning",
        ];
        assert_eq!(HUB_POISONED_HISTORY.len(), 29);
        assert_eq!(POISONED_HISTORY_SAID, HUB_POISONED_HISTORY);
        for said in HUB_POISONED_HISTORY {
            assert_eq!(said.to_lowercase(), *said, "lowercase, as both read them: {said}");
            for harness_id in [HarnessId::ClaudeCode, HarnessId::Codex, HarnessId::Pi, HarnessId::Muse] {
                let error = format!("400 Bad Request: {}", said.to_uppercase());
                assert!(is_poisoned_session_error_for(harness_id, &error), "{harness_id:?}: {said}");
            }
        }
    }

    /// The hub's `transient_resume` permanent words and statuses
    /// (`pill/crates/hub/src/runner/retry.rs`), every one, in its order: a
    /// change there must change this list too.
    #[test]
    fn the_permanent_words_match_the_hubs() {
        const HUB_PERMANENT: &[&str] = &[
            "api key", "api_key", "x-api-key", "invalid model", "invalid_model", "unknown model",
            "model not found", "invalid token", "invalid_token", "invalid grant", "invalid_grant",
            "invalid json payload", "unknown name", "generatecontentrequest.", "function_declarations",
            "not supported", "unsupported", "suspended", "disabled", "deactivated", "context window",
            "context_window", "context length", "context_length", "maximum context",
            "exceeds the maximum", "too long", "too large", "too many tokens", "billing", "credit",
            "insufficient_quota", "payment", "permission denied", "permission_denied", "forbidden",
            "unauthorized", "unauthenticated", "not found", "not_found", "was stopped", "stopped by",
            "cancelled", "canceled", "interrupted by the user", "sign in", "signing in", "safety",
            "content policy", "plan model not specified", "failed to construct executor",
            "ignoring admin settings", "invalid admin settings",
            "agent does not advertise requested model",
        ];
        assert_eq!(HUB_PERMANENT.len(), 54);
        assert_eq!(INVALID_ARGUMENT_PERMANENT, HUB_PERMANENT);
        assert_eq!(INVALID_ARGUMENT_PERMANENT_STATUSES, ["401", "402", "403", "404", "413"]);
        let wrapped = |said: &str| {
            format!("Agent execution error: {said}: Request contains an invalid argument.")
        };
        assert!(is_invalid_argument_error(&wrapped("rpc error")));
        for said in HUB_PERMANENT {
            assert!(!is_invalid_argument_error(&wrapped(said)), "{said}");
            assert!(!is_invalid_argument_error(&wrapped(&said.to_uppercase())), "{said}");
        }
        for code in INVALID_ARGUMENT_PERMANENT_STATUSES {
            for shape in [
                code.to_string(),
                format!("HTTP {code}"),
                format!("status={code}"),
                format!("({code})"),
                format!("[{code} Bad Request]"),
            ] {
                assert!(!is_invalid_argument_error(&wrapped(&shape)), "{shape}");
            }
        }
    }

    /// A status counts only as a word of its own: Google's own `400`, a
    /// longer number, a name or a place in code holding the digits never
    /// make a refusal permanent.
    #[test]
    fn a_permanent_status_counts_only_as_a_word_of_its_own() {
        for passing in [
            "Error 400, Message: Request contains an invalid argument., Status: INVALID_ARGUMENT",
            "[400 Bad Request] Request contains an invalid argument.",
            "code 1403: Request contains an invalid argument.",
            "request 4013: Request contains an invalid argument.",
            "req_8a403f Request contains an invalid argument.",
            "v1.404 Request contains an invalid argument.",
            "main.rs:404 Request contains an invalid argument.",
            "at line 413 Request contains an invalid argument.",
            "trace-401 Request contains an invalid argument.",
        ] {
            assert!(is_invalid_argument_error(passing), "{passing}");
        }
        assert!(names_status_code("http 403", "403"));
        assert!(names_status_code("(402)", "402"));
        assert!(names_status_code("status=401 denied", "401"));
        assert!(!names_status_code("14030", "403"));
        assert!(!names_status_code("main.rs:404", "404"));
        assert!(!names_status_code("line 413", "413"));
    }

    /// B96 follow-up 4: agy's execution error, as the ACP harness words it,
    /// reads back as one and leads with the hub's `internal error`, so the
    /// hub runs the turn again; it poisons the session only when a fresh
    /// one could help.
    #[test]
    fn an_execution_error_poisons_the_session_unless_permanent_or_a_limit() {
        let ended = agent_execution_error(
            "Antigravity",
            "Agent execution error: could not find doneCh for checkpoint",
        );
        assert_eq!(
            ended,
            "Antigravity hit an internal error and ended the turn: Agent execution error: could not find doneCh for checkpoint"
        );
        assert!(is_agent_execution_error(&ended));
        assert!(is_poisoned_session_error(&ended));
        // The hub's `transient_resume` reads `internal error` in the
        // error's first line alone (`LEADING`).
        assert!(ended.lines().next().unwrap().to_lowercase().contains("internal error"));
        assert!(!is_invalid_argument_error(&ended), "counted as its own kind");
        assert!(!is_turn_silence_error(&ended));

        for poisoned in [
            "Agent execution error: could not find doneCh for checkpoint",
            "Agent execution error: rpc error: code = Unavailable desc = connection reset",
            "Agent execution error: trajectory step 41 missing",
        ] {
            let error = agent_execution_error("Antigravity", poisoned);
            assert!(is_poisoned_session_error(&error), "{error}");
        }
        for kept in [
            "Agent execution error: API key not valid. Please pass a valid API key.",
            "Agent execution error: Invalid JSON payload received. Unknown name \"mode\"",
            "Agent execution error: permission denied on resource project",
            "Agent execution error: model not found",
            "Agent execution error: the input context is too long",
            "Agent execution error: HTTP 403",
            "Agent execution error: RESOURCE_EXHAUSTED: Quota exceeded for aiplatform",
            "Agent execution error: 429 Too Many Requests",
            "Agent execution error: (503) The model is overloaded. Please try again later.",
        ] {
            let error = agent_execution_error("Antigravity", kept);
            assert!(is_agent_execution_error(&error), "{error}");
            assert!(!is_poisoned_session_error(&error), "{error}");
        }
        // Only the words the harness wrote: agy's text alone, a silence, or
        // prose about the error are not it.
        for other in [
            "",
            "Agent execution error: could not find doneCh for checkpoint",
            "Antigravity hit an internal error and ended the turn: something else",
            "Antigravity stopped responding for 10 min, so the turn was ended.",
            "429 Too Many Requests",
        ] {
            assert!(!is_agent_execution_error(other), "{other}");
        }
        // The B96 refusal still poisons, under its own words.
        assert!(is_poisoned_session_error(
            "Antigravity ended the turn on a provider error: Request contains an invalid argument."
        ));
        assert!(!is_poisoned_session_error(
            "Antigravity stopped responding for 10 min, so the turn was ended."
        ));
    }

    /// B96 follow-up 8: Antigravity's four known bad-session errors (the
    /// fourth, Google's file-decode refusal, since B96 follow-up 9) retire
    /// its session on the first strike; every other poisoned error, and
    /// every other harness's, keeps the two-strike rule, and what never
    /// poisons a session never retires one on the first strike either.
    #[test]
    fn only_antigravitys_known_bad_session_errors_retire_on_the_first_strike() {
        const AGY: HarnessId = HarnessId::Antigravity;
        let first_strike = [
            "Antigravity ended the turn on a provider error: Request contains an invalid argument.".to_owned(),
            "Request contains an invalid argument.".to_owned(),
            "400 INVALID_ARGUMENT: Request contains an invalid argument.".to_owned(),
            agent_execution_error("Antigravity", "Agent execution error: could not find doneCh for checkpoint"),
            agent_execution_error("Antigravity", "Agent execution error: Could Not Find DoneCh For Checkpoint"),
            agent_execution_error("Antigravity", "Agent execution error: Request contains an invalid argument."),
            "Antigravity ended the turn on a provider error: Requested entity was not found.".to_owned(),
            agent_execution_error("Antigravity", "Agent execution error: Requested entity was not found."),
            // B96 follow-up 9: the fourth.
            "Antigravity ended the turn on a provider error: The provided file is malformed or corrupted and could not be decoded."
                .to_owned(),
        ];
        for error in &first_strike {
            assert!(is_poisoned_session_error_for(AGY, error), "{error}");
            assert!(is_first_strike_poisoned_error(AGY, error), "{error}");
        }
        // Another harness's never are, even the refusal that poisons theirs.
        for harness in [
            HarnessId::ClaudeCode,
            HarnessId::Codex,
            HarnessId::Pi,
            HarnessId::Opencode,
            HarnessId::Muse,
            HarnessId::Mock,
        ] {
            for error in &first_strike {
                assert!(!is_first_strike_poisoned_error(harness, error), "{harness:?} {error}");
            }
        }
        // Still poisoned, but two strikes: other agy execution errors and
        // history refusals can be a passing fault a resume gets past.
        for error in [
            agent_execution_error("Antigravity", "Agent execution error: rpc error: code = Unavailable desc = connection reset"),
            agent_execution_error("Antigravity", "Agent execution error: trajectory step 41 missing"),
            "API Error: 400 messages.4: `tool_use` ids were found without `tool_result` blocks immediately after".to_owned(),
            "invalid thought signature".to_owned(),
            // A 400 that also names a limit or a lapsed sign-in: a wait or
            // the hub's renewal may get past it.
            "429 Too Many Requests: Request contains an invalid argument.".to_owned(),
            "Antigravity ended the turn on a provider error: Request contains an invalid argument. (quota exceeded)"
                .to_owned(),
            agent_execution_error("Antigravity", "Agent execution error: oauth token expired: Request contains an invalid argument."),
            "refresh token revoked: Request contains an invalid argument.".to_owned(),
        ] {
            assert!(is_poisoned_session_error_for(AGY, &error), "{error}");
            assert!(!is_first_strike_poisoned_error(AGY, &error), "{error}");
        }
        // Never poisoned at all: permanent refusals, limits, a lapsed
        // sign-in, overloads, a silence, or agy's words without the
        // harness's wrapping or about the error.
        for error in [
            "Invalid JSON payload received. Unknown name \"mode\": Request contains an invalid argument.".to_owned(),
            "API key not valid: Request contains an invalid argument.".to_owned(),
            "404 Not Found: Requested entity was not found.".to_owned(),
            "model not found: Requested entity was not found.".to_owned(),
            "429 Too Many Requests: Requested entity was not found.".to_owned(),
            agent_execution_error("Antigravity", "Agent execution error: could not find doneCh for checkpoint: RESOURCE_EXHAUSTED quota exceeded"),
            agent_execution_error("Antigravity", "Agent execution error: could not find doneCh for checkpoint (503)"),
            agent_execution_error("Antigravity", "Agent execution error: RESOURCE_EXHAUSTED: Quota exceeded"),
            "Agent execution error: could not find doneCh for checkpoint".to_owned(),
            "The turn failed with could not find doneCh for checkpoint".to_owned(),
            "Antigravity stopped responding for 10 min, so the turn was ended.".to_owned(),
            "API Error: 529 Overloaded".to_owned(),
            String::new(),
        ] {
            assert!(!is_first_strike_poisoned_error(AGY, &error), "{error}");
        }
    }

    /// A lapsed sign-in is the hub's to renew (B47): it never poisons a
    /// session. A transport fault still does, two in a row, and a
    /// session-local `not found` or `canceled` stays permanent.
    #[test]
    fn a_lapsed_sign_in_never_poisons_the_session() {
        for signin in [
            "Agent execution error: oauth token has expired",
            "Agent execution error: OAuth token refresh failed",
            "Agent execution error: could not use the refresh token",
            "Agent execution error: {\"type\":\"authentication_error\"}",
            "Agent execution error: you are logged out",
            "Agent execution error: Please run /login to continue",
        ] {
            let error = agent_execution_error("Antigravity", signin);
            assert!(is_agent_execution_error(&error), "{error}");
            assert!(!is_poisoned_session_error(&error), "{error}");
        }
        for transport in [
            "Agent execution error: rpc error: code = Unavailable desc = connection reset",
            "Agent execution error: rpc error: code = Unavailable desc = error reading from server: EOF",
        ] {
            let error = agent_execution_error("Antigravity", transport);
            assert!(is_poisoned_session_error(&error), "{error}");
        }
        for permanent in [
            "Agent execution error: trajectory abc not found",
            "Agent execution error: context canceled",
        ] {
            let error = agent_execution_error("Antigravity", permanent);
            assert!(!is_poisoned_session_error(&error), "{error}");
        }
    }

    /// The hub's `retryable` limit words (`pill/crates/hub/src/runner/retry.rs`),
    /// every one, in its order: a change there must change this list too.
    #[test]
    fn the_limit_words_match_the_hubs() {
        const HUB_RETRYABLE: &[&str] = &[
            "rate limit", "rate-limit", "rate_limit", "ratelimit", "too many requests", "quota",
            "usage limit", "usage_limit", "limit reached", "limit exceeded", "resource_exhausted",
            "resource exhausted", "overloaded", "service unavailable", "temporarily unavailable",
            "try again later", "no capacity", "out of capacity",
        ];
        assert_eq!(HUB_RETRYABLE.len(), 18);
        assert_eq!(LIMIT_SAID, HUB_RETRYABLE);
        for said in HUB_RETRYABLE {
            let error = agent_execution_error("Antigravity", &format!("Agent execution error: {said}"));
            assert!(!is_poisoned_session_error(&error), "{said}");
            let error = agent_execution_error(
                "Antigravity",
                &format!("Agent execution error: {}", said.to_uppercase()),
            );
            assert!(!is_poisoned_session_error(&error), "{said}");
        }
        // Bare `capacity` is not the hub's word: a fault naming it is
        // read as any other.
        let error = agent_execution_error("Antigravity", "Agent execution error: checkpoint capacity mismatch");
        assert!(is_poisoned_session_error(&error), "{error}");
    }

    const AG_BANNER_229: &str = "Usage Limit Reached\n\nYou have reached your current quota for this period. Your limit will reset in 2 hours, 29 minutes.";

    #[test]
    fn antigravity_quota_banner_is_anchored() {
        assert!(is_antigravity_quota_banner(AG_BANNER_229));
        assert!(is_antigravity_quota_banner("  usage limit reached  \n\nYOU HAVE REACHED YOUR CURRENT QUOTA."));
        assert!(is_antigravity_quota_banner("\n\nUsage Limit Reached\r\n\r\nYou have reached your current quota"));
        assert!(!is_antigravity_quota_banner("Usage Limit Reached"));
        assert!(!is_antigravity_quota_banner(""));
        assert!(!is_antigravity_quota_banner("Note: Usage Limit Reached\nYou have reached your current quota"));
        assert!(!is_antigravity_quota_banner("You have reached your current quota"));
        assert!(!is_antigravity_quota_banner("Usage Limit Reached\nYou have reached your current"));
        // A multi-byte character where the body's prefix would end never panics.
        assert!(!is_antigravity_quota_banner("Usage Limit Reached\nyou have reached your current quot\u{e9}"));
    }

    #[test]
    fn a_stale_banner_replay_is_the_same_banner_word_for_word() {
        let respaced = "usage limit reached\n\n  You have reached your current quota for this period.   Your limit will reset in 2 hours, 29 minutes.\n";
        assert!(is_stale_quota_banner_replay(AG_BANNER_229, AG_BANNER_229));
        assert!(is_stale_quota_banner_replay(respaced, AG_BANNER_229));
        // A genuine limit elsewhere names its own reset.
        let other = "Usage Limit Reached\n\nYou have reached your current quota for this period. Your limit will reset in 4 hours, 12 minutes.";
        assert!(!is_stale_quota_banner_replay(other, AG_BANNER_229));
        // Both must be the banner.
        assert!(!is_stale_quota_banner_replay("429 RESOURCE_EXHAUSTED", "429 RESOURCE_EXHAUSTED"));
        assert!(!is_stale_quota_banner_replay(AG_BANNER_229, "something else"));
    }

    /// agy's banner with `reset` as its last sentence.
    fn ag_banner(reset: &str) -> String {
        format!("Usage Limit Reached\n\nYou have reached your current quota for this period. {reset}")
    }

    #[test]
    fn a_banner_with_a_specific_reset_is_known_by_it() {
        for reset in [
            "Your limit will reset in 2 hours, 29 minutes.",
            "Your quota will reset in 2 hours, 29 minutes.",
            "Your limit will reset in 51 minutes, 9 seconds.",
            "Your limit will reset in 3 days, 59 minutes.",
            "Your limit will reset in 1 week, 2 days, 1 minute.",
            "Your limit will reset in 1 day, 4 hours, and 7 minutes.",
            "Your limit will reset in 1 hour and 1 second",
            "YOUR LIMIT WILL RESET IN 2 HOURS, 29 MINUTES.",
            "Your limit will reset in 2\n  hours,\t29 minutes.",
            "Your limit will reset in 2 hrs 29 mins.",
            "Your limit resets in 2h29m.",
            "Your quota will reset after 2h32m0s.",
            "Your quota resets after 2h29m5s.",
            "Your quota will reset after 0h51m9s.",
            "Your quota will reset after 2h29m5.123s.",
            // A fraction is its number's, and never ends the sentence.
            "Your quota will reset after 0h2m5.123s.",
            "Your quota will reset after 0h2m0.5s. Try again later.",
            "Your quota will reset after 5h0m0.123s",
            "Your limit will reset in 2 minutes, 5.25 seconds.",
            "Your limit will reset in 1.5 hours, 3 minutes.",
            // Any number of digits is read, never overflowing.
            "Your limit will reset in 99999999999999999999999999 hours, 29 minutes.",
            "Your limit will reset at 2026-12-23T22:51:09Z.",
            "Your limit will reset at 2026-12-23T22:51:09.120-05:00.",
            "Your limit resets at 14:35.",
            "Your limit will reset at 2:35 PM.",
            "Your limit will reset at 00:00 UTC.",
            "Your limit will reset at 23:59",
            // A rounded clause first, then a specific one.
            "Your limit will reset in 7 days. It will reset at 14:35.",
        ] {
            let banner = ag_banner(reset);
            assert!(is_stale_quota_banner_replay(&banner, &banner), "{reset}");
        }
    }

    #[test]
    fn a_banner_with_a_rounded_reset_is_never_a_replay() {
        for reset in [
            // The live incident, on a session resumed at a genuine limit.
            "Your limit will reset in 7 days.",
            "Your limit will reset in 1 day.",
            "Your limit will reset in 1 week.",
            "Your limit will reset in 5 hours.",
            "Your limit will reset in 3 minutes.",
            "Your limit will reset in 45 seconds.",
            "Your limit will reset in 6 days, 23 hours.",
            "Your limit will reset in 1 week, 2 days, 3 hours.",
            "Your limit will reset in 7 days, 0 minutes.",
            "Your limit will reset in 0 hours, 000 minutes, 9 seconds.",
            "Your limit will reset in 2 minutes, 2 minutes.",
            "Your quota will reset after 5h0m0s.",
            "Your quota will reset after 168h.",
            "Your quota will reset after 500ms.",
            "Your quota will reset after 5h0m0.000s.",
            "Your quota will reset after 0h0m5.123s.",
            "Your quota will reset after 10.5s.",
            "Your limit will reset in 2.5 hours.",
            "Your limit will reset in 7 days.2 hours, 29 minutes.",
            "Your limit will reset in 2 hours, .5 minutes.",
            "Your limit will reset in 2 hours, 29. 5 minutes.",
            // Not a duration, or not within the clause.
            "Your limit will reset in hours, minutes.",
            "Your limit will reset in 2, 29 minutes.",
            "Your limit will reset in 7 days. Try again in 2 hours, 29 minutes.",
            "Your limit will reset in 7 days (2 hours, 29 minutes).",
            "Your limit will reset in \u{662} hours, 29 minutes.",
            "Your limit will reset in ",
            // No clock time.
            "Your limit will reset at midnight.",
            "Your limit will reset at tomorrow.",
            "Your limit will reset at 2026-12-23.",
            "Your limit will reset at 2026-12-23+05:30.",
            "Your limit will reset at 24:00.",
            "Your limit will reset at 14:60.",
            "Your limit will reset at 99:51:09.",
            "Your limit will reset at 114:35.",
            "Your limit will reset at 14:355.",
            "Your limit will reset at :35.",
            "Your limit will reset at 14:",
            // The clause in question is not the one that says a time.
            "Your limit will reset in 14:35.",
            "Your limit will reset at 2 hours, 29 minutes.",
            // No reset at all.
            "",
            "Try again later.",
            "Try again in 2 hours, 29 minutes.",
        ] {
            let banner = ag_banner(reset);
            assert!(is_antigravity_quota_banner(&banner), "{reset}");
            assert!(!is_stale_quota_banner_replay(&banner, &banner), "{reset}");
        }
        // Specific, but not the same.
        let specific = ag_banner("Your limit will reset at 14:35.");
        assert!(!is_stale_quota_banner_replay(&specific, &ag_banner("Your limit will reset at 14:36.")));
        assert!(!is_stale_quota_banner_replay(&specific, AG_BANNER_229));
        // Nor is a specific reset that is no banner's.
        let limit = "429 RESOURCE_EXHAUSTED: Your quota will reset after 2h32m9s.";
        assert!(!is_stale_quota_banner_replay(limit, limit));
    }

    #[test]
    fn restore_errors_naming_a_limit_are_read_as_one() {
        for error in [
            AG_BANNER_229,
            "session/resume failed: Error 429, Message: Individual quota reached, Status: RESOURCE_EXHAUSTED",
            "rpc error: Resource exhausted",
            "Too Many Requests",
            "usage_limit",
            "Rate limit hit",
            "HTTP 429",
        ] {
            assert!(is_quota_or_limit_restore_error(error), "{error}");
        }
        for error in [
            "session/load: session not found",
            "connection reset by peer",
            "req_8a429f failed",
            "session/resume: restoring the session did not finish within 90s",
        ] {
            assert!(!is_quota_or_limit_restore_error(error), "{error}");
        }
    }

    /// The hub's `limit_of_account` words (`pill/crates/hub/src/runner/retry.rs`),
    /// every one, in its order: a restore refusal holding any of them would
    /// lock the leased account, so each must read as a replayed limit.
    #[test]
    fn the_restore_limit_words_match_the_hubs() {
        const HUB_LIMIT_OF_ACCOUNT: &[&str] = &[
            "rate limit", "rate-limit", "rate_limit", "ratelimit", "too many requests", "quota",
            "usage limit", "usage_limit", "limit reached", "limit exceeded", "resource_exhausted",
            "resource exhausted",
        ];
        assert_eq!(HUB_LIMIT_OF_ACCOUNT.len(), 12);
        assert_eq!(RESTORE_LIMIT_SAID, HUB_LIMIT_OF_ACCOUNT);
        for said in HUB_LIMIT_OF_ACCOUNT {
            let error = format!("session/resume failed: {}", said.to_uppercase());
            assert!(is_quota_or_limit_restore_error(&error), "{error}");
        }
        for error in ["session/resume failed: RATE_LIMIT_EXCEEDED", "Daily limit exceeded"] {
            assert!(is_quota_or_limit_restore_error(error), "{error}");
        }
    }

    #[test]
    fn the_stale_replay_error_reads_back_and_poisons_only_antigravity() {
        let error = stale_quota_replay_error("s-1");
        assert!(error.contains("s-1"), "{error}");
        assert!(is_stale_quota_replay_error(&error));
        assert!(is_stale_quota_replay_error(&error.to_uppercase()));
        assert!(!is_stale_quota_replay_error(AG_BANNER_229));
        assert!(is_poisoned_session_error_for(HarnessId::Antigravity, &error));
        assert!(is_poisoned_session_error(&error));
        assert!(!is_poisoned_session_error_for(HarnessId::ClaudeCode, &error));
        assert!(!is_turn_silence_error(&error));
        assert!(!is_restore_timeout_error(&error));
        assert!(!is_bare_provider_error(&error));
    }

    /// The words `pill/crates/hub/src/grant_broker.rs::outcome_of` (and the
    /// hub's `limit_of_account` it calls) charges an account on: a stale
    /// replay's error must hold none, so it never locks the grant leased for
    /// the turn it ended.
    #[test]
    fn the_stale_replay_error_holds_no_word_the_broker_charges_on() {
        const BROKER_SAID: &[&str] = &[
            "quota", "usage limit", "usage_limit", "rate limit", "rate-limit", "rate_limit", "ratelimit",
            "too many requests", "limit reached", "limit exceeded", "resource_exhausted",
            "resource exhausted", "unauthorized", "unauthenticated", "forbidden", "permission_denied",
            "tos_violation", "invalid_token", "invalid_grant", "token expired",
            "invalid authentication credentials", "token has been expired or revoked",
        ];
        for id in [
            "s-1",
            "69e2777c-3b0a-4043-8ff7-a23d8321bff1",
            "9fb32f61-0429-4401-a403-000000000000",
            "429",
            "403-abc",
            "x.401",
            "quota-session",
            "usage limit",
            "s 429",
            "",
        ] {
            let error = stale_quota_replay_error(id);
            let lower = error.to_lowercase();
            for said in BROKER_SAID {
                assert!(!lower.contains(said), "{id:?}: {error} holds {said}");
            }
            for code in ["401", "403", "429"] {
                assert!(!names_status_code(&lower, code), "{id:?}: {error} names {code}");
            }
            for said in LIMIT_SAID.iter().chain(SIGNIN_SAID) {
                assert!(!lower.contains(said), "{id:?}: {error} holds {said}");
            }
            assert!(!is_permanent_refusal(&lower), "{error}");
            assert!(!is_quota_or_limit_restore_error(&error), "{error}");
            assert!(!is_antigravity_quota_banner(&error), "{error}");
            assert!(is_stale_quota_replay_error(&error), "{error}");
        }
        // A plain id is named; one holding a charged word or status is not.
        assert!(stale_quota_replay_error("69e2777c-3b0a-4043-8ff7-a23d8321bff1").contains("69e2777c-3b0a-4043-8ff7-a23d8321bff1"));
        assert!(!stale_quota_replay_error("403-abc").contains("403"));
        assert!(!stale_quota_replay_error("quota-session").contains("quota"));
    }

    /// The one predicate the harness fails turns on and the engine leaves
    /// out of a fresh session's replay: agy's bare refusal or its bare
    /// execution error (or executor fault, or MCP start failure: their own
    /// tests below), alone, and nothing that explains or follows one.
    #[test]
    fn only_a_bare_provider_error_is_one() {
        for bare in [
            "Agent execution error: could not find doneCh for checkpoint",
            "  Agent execution error: could not find doneCh for checkpoint\n",
            "Request contains an invalid argument.",
            "request contains an invalid argument",
            "Agent execution error: rpc error: code = InvalidArgument desc = Request contains an invalid argument.",
        ] {
            assert!(is_bare_provider_error(bare), "{bare:?}");
        }
        assert_eq!(
            bare_execution_error(" Agent execution error: x \n"),
            Some("Agent execution error: x")
        );
        assert_eq!(
            bare_refusal("Request contains an invalid argument.\n"),
            Some("Request contains an invalid argument.")
        );
        for prose in [
            "",
            "Agent execution error:",
            "agent execution error: could not find doneCh for checkpoint",
            "The turn failed with Agent execution error: could not find doneCh for checkpoint",
            "Agent execution error: could not find doneCh for checkpoint\nI will retry from the last step.",
            "Agent execution error: `doneCh` lost",
            "The error was: Request contains an invalid argument.",
            "Request contains an invalid argument. I'll try again with a smaller prompt.",
            "Request contains an invalid argument: model not found",
            "Here is the summary you asked for.",
        ] {
            assert!(!is_bare_provider_error(prose), "{prose:?}");
        }
        let long = format!("Agent execution error: {}", "x".repeat(BARE_EXECUTION_ERROR_CAP));
        assert!(!is_bare_provider_error(&long));
    }

    /// B97: agy's words for an MCP server that failed to start, alone (its
    /// own one line closed by its remedy, maybe behind `Agent execution
    /// error:`, or the SDK's raw words behind it or on one line of their
    /// own), are a bare provider error, whatever the cause, so the harness
    /// fails the turn on them and a fresh session's replay leaves them out;
    /// prose quoting them or more after the remedy never is.
    #[test]
    fn only_a_bare_mcp_init_failure_is_one() {
        const MCP_EOF: &str = "The MCP server 'acme-logs' failed to initialize: calling \"initialize\": sending \"initialize\": rejected by transport: Post \"http://127.0.0.1:40999/mcp/acme-logs\": EOF. Fix the MCP server, or remove it from your configuration and start a new session, to continue.";
        const MCP_RESET: &str = "The MCP server 'acme-logs' failed to initialize: calling \"initialize\": sending \"initialize\": rejected by transport: Post \"http://127.0.0.1:40999/mcp/acme-logs\": read tcp 127.0.0.1:52114->127.0.0.1:40999: read: connection reset by peer. Fix the MCP server, or remove it from your configuration and start a new session, to continue.";
        const FIX_IT: &str = ". Fix the MCP server, or remove it from your configuration and start a new session, to continue.";
        // The SDK's raw words behind agy's wrapper, its cause with a
        // network address (the one the harness's empty-name row uses).
        const RAW_WRAPPED: &str = "Agent execution error: MCP load failed for docs: Post \"http://127.0.0.1:7001/mcp\": EOF";
        for bare in [
            MCP_EOF.to_owned(),
            MCP_RESET.to_owned(),
            format!("  {MCP_EOF}\n"),
            format!("Agent execution error: {MCP_EOF}"),
            format!("The MCP server 'docs' failed to initialize: dial tcp 127.0.0.1:7001: connect: connection refused{FIX_IT}"),
            format!("The MCP server 'docs' failed to initialize: 503 Service Unavailable{FIX_IT}"),
            "Agent execution error: MCP load failed for docs: read: EOF".into(),
            "The MCP server 'docs' failed to initialize: EOF. Fix the MCP server, or remove it from your configuration and start a new session, to continue".into(),
            // The SDK's raw words on their own (redpill.25).
            "MCP load failed for docs: read: EOF".into(),
            // A permanent cause is one too: never a completed reply.
            "The MCP server 'docs' failed to initialize: Post \"http://localhost:7001/mcp\": 401 Unauthorized. Fix the MCP server, or remove it from your configuration and start a new session, to continue.".into(),
            format!("The MCP server 'docs' failed to initialize: exec: \"docs-mcp\": executable file not found in $PATH{FIX_IT}"),
            format!("The MCP server 'docs' failed to initialize: Post \"http://localhost:7001/mcp\": 404 page not found: EOF{FIX_IT}"),
            format!("The MCP server 'docs' failed to initialize: fork/exec /opt/docs: no such file or directory{FIX_IT}"),
            format!("The MCP server 'docs' failed to initialize: permission denied: connection refused{FIX_IT}"),
            // Any cause, even one naming no passing reason.
            format!("The MCP server 'docs' failed to initialize: the server said no{FIX_IT}"),
            // Decision 2: wrapped, the SDK's raw words may have a line of
            // agy's own after them.
            RAW_WRAPPED.to_owned(),
            format!("{RAW_WRAPPED}\nRetrying with another path."),
        ] {
            assert_eq!(bare_mcp_init_failure(&bare), Some(bare.trim()), "{bare:?}");
            assert!(is_bare_provider_error(&bare), "{bare:?}");
            // Never a refusal of B96's own kinds: the harness reads it apart.
            assert_eq!(bare_refusal(&bare), None, "{bare:?}");
        }
        // Before B97's move here, agy's unwrapped words were no bare
        // provider error at all, so a fresh session's replay kept them.
        assert_eq!(bare_execution_error(MCP_EOF), None);
        for prose in [
            // Prose quoting or explaining it.
            format!("The error was: {MCP_EOF}"),
            format!("It said:\n\n```\n{MCP_EOF}\n```"),
            format!("Agent execution error: see this:\n```\n{MCP_EOF}\n```"),
            format!("{MCP_EOF} I'll carry on without it."),
            format!("{MCP_EOF}\n\nI'll carry on without it."),
            "B97 retries a turn whose MCP server failed to initialize: EOF.".into(),
            "the MCP server 'docs' is up again; it failed to initialize: EOF earlier".into(),
            "The MCP server 'docs' failed to initialize again (connection reset by peer at the proxy), so I filed the fix and handed it on.".into(),
            "The MCP server 'docs' failed to initialize: EOF".into(),
            format!("The MCP server 'docs' failed to initialize: EOF.\n{}", &FIX_IT[2..]),
            // Decision 2: a paragraph of the agent's own after the wrapped
            // raw words.
            format!("{RAW_WRAPPED}\n\nRetrying with another path."),
            // The SDK's raw words with the agent going on after them.
            "MCP load failed for docs: read: EOF\nso I restarted it and carried on.".into(),
            "MCP load failed for docs: connection refused\nI'll carry on without it.".into(),
            "MCP load failed for the docs server, so I restarted it.".into(),
            "MCP load failed for the docs server, so I'll carry on without it.".into(),
            "MCP load failed for docs: connection refused. I'll carry on without it.".into(),
            "MCP load failed for docs:".into(),
            // agy's own message never comes without its remedy.
            "The MCP server 'docs' failed to initialize: Post \"http://localhost:7001/mcp\": 404 page not found: EOF".into(),
            "The MCP server 'docs' failed to initialize: exec: \"docs-mcp\": executable file not found in $PATH".into(),
            "The MCP server 'docs' failed to initialize: fork/exec /opt/docs: no such file or directory".into(),
            "The MCP server 'docs' failed to initialize: permission denied: connection refused".into(),
            "The MCP server 'docs' failed to initialize: the server said no.".into(),
            // No server named: agy's whole line, remedy and a passing
            // cause with its network address, so only the name rejects it.
            format!("The MCP server '' failed to initialize: Post \"http://127.0.0.1:7001/mcp\": EOF{FIX_IT}"),
            String::new(),
        ] {
            assert_eq!(bare_mcp_init_failure(&prose), None, "{prose:?}");
            assert!(!is_bare_provider_error(&prose), "{prose:?}");
        }
        // The empty-name row's twin with a name is one, its cause passing
        // with a network address: only the empty-name check rejects the row.
        let named = format!(
            "The MCP server 'docs' failed to initialize: Post \"http://127.0.0.1:7001/mcp\": EOF{FIX_IT}"
        );
        assert_eq!(bare_mcp_init_failure(&named), Some(named.as_str()));
        assert!(is_transient_mcp_init_error(&named));
        let long = format!(
            "The MCP server 'docs' failed to initialize: {}: EOF{FIX_IT}",
            "x".repeat(BARE_REFUSAL_CAP)
        );
        assert_eq!(bare_mcp_init_failure(&long), None);
    }

    /// The optional-MCP skip: every shape agy writes an MCP start failure in
    /// names its server and says whether the cause passes; the redpill.25
    /// words verbatim among them.
    #[test]
    fn an_mcp_init_failure_names_its_server_in_every_shape() {
        const FIX_IT: &str = ". Fix the MCP server, or remove it from your configuration and start a new session, to continue.";
        const REDPILL_25: &str = "MCP load failed for me-rowan-flighty: calling \"initialize\": this MCP server's session ended before it answered";
        let read = |text: &str| mcp_init_failure_info(text).map(|f| (f.server, f.transient));
        let some = |server: &str, transient: bool| Some((server.to_owned(), transient));
        // 1. agy's own message, bare or wrapped; any cause.
        assert_eq!(read(&format!("The MCP server 'me-rowan-dia' failed to initialize: read: connection reset by peer{FIX_IT}")), some("me-rowan-dia", true));
        assert_eq!(read(&format!("Agent execution error: The MCP server 'me-rowan-dia' failed to initialize: 503 Service Unavailable{FIX_IT}")), some("me-rowan-dia", true));
        assert_eq!(read(&format!("The MCP server 'me-rowan-dia' failed to initialize: refused: runs other programs or code{FIX_IT}")), some("me-rowan-dia", false));
        assert_eq!(read(&format!("The MCP server 'Plugin Focus' failed to initialize: exec: \"focus\": executable file not found in $PATH{FIX_IT}")), some("Plugin Focus", false));
        // 2. the SDK's words behind agy's wrapper.
        assert_eq!(read("Agent execution error: MCP load failed for docs: read: EOF"), some("docs", true));
        assert_eq!(read("Agent execution error: MCP load failed for docs: 401 Unauthorized"), some("docs", false));
        // 3. the SDK's words on their own, verbatim from redpill.25.
        assert_eq!(read(REDPILL_25), some("me-rowan-flighty", true));
        assert_eq!(read(&format!("  {REDPILL_25}\n")), some("me-rowan-flighty", true));
        assert_eq!(read("MCP load failed for pill_cua: calling \"initialize\": exec: \"cua\": executable file not found in $PATH"), some("pill_cua", false));
        assert!(is_bare_provider_error(REDPILL_25));
        assert_eq!(bare_mcp_init_failure(REDPILL_25), Some(REDPILL_25));
        // Never prose, a quote, a fence or words going on after it.
        for prose in [
            format!("{REDPILL_25}\n\nI'll carry on without it."),
            format!("```\n{REDPILL_25}\n```"),
            format!("{REDPILL_25}\nI'll carry on without it."),
            format!("The log said {REDPILL_25}"),
            "MCP load failed for the docs server: it is back now.".into(),
            "MCP load failed for docs: connection refused. I'll carry on without it.".into(),
            "MCP load failed for docs: it was down, so I carried on.".into(),
            "MCP load failed for : EOF".into(),
            format!("MCP load failed for {}: EOF", "x".repeat(MCP_SERVER_NAME_CAP + 1)),
            format!("The MCP server 'docs' failed to initialize: EOF{FIX_IT} I fixed it."),
            format!("The MCP server 'do\ncs' failed to initialize: EOF{FIX_IT}"),
            "The MCP server 'docs' failed to initialize: EOF, so I restarted it.".into(),
        ] {
            assert_eq!(read(&prose), None, "{prose:?}");
        }
        let long = format!("MCP load failed for docs: {}: EOF", "x".repeat(BARE_REFUSAL_CAP));
        assert_eq!(read(&long), None);
    }

    /// The engine reads the failure back out of the harness's turn error,
    /// on its headline alone.
    #[test]
    fn a_turn_error_carries_its_mcp_init_failure_on_its_headline() {
        const FIX_IT: &str = ". Fix the MCP server, or remove it from your configuration and start a new session, to continue.";
        let error = format!("Antigravity ended the turn on a provider error: The MCP server 'me-rowan-dia' failed to initialize: refused{FIX_IT}");
        assert_eq!(
            mcp_init_failure_in_error(&error),
            Some(McpInitFailure { server: "me-rowan-dia".into(), transient: false })
        );
        let error = "Antigravity ended the turn on a provider error: MCP load failed for me-rowan-flighty: calling \"initialize\": this MCP server's session ended before it answered";
        assert_eq!(mcp_init_failure_in_error(error).map(|f| f.server), Some("me-rowan-flighty".into()));
        let error = "Antigravity ended the turn on a provider error: Agent execution error: MCP load failed for docs: read: EOF";
        assert_eq!(mcp_init_failure_in_error(error).map(|f| (f.server, f.transient)), Some(("docs".into(), true)));
        // Below another headline, or no failure at all: none.
        assert_eq!(mcp_init_failure_in_error("Antigravity stopped\nMCP load failed for docs: read: EOF"), None);
        assert_eq!(mcp_init_failure_in_error("Antigravity ended the turn on a provider error: Request contains an invalid argument."), None);
        assert_eq!(mcp_init_failure_in_error(""), None);
        // Behind agy's warning sign, whatever whitespace follows it, as
        // `strip_warning_sign` reads a reply: agy's own words or the SDK's.
        for sign in ["\u{26a0}", "\u{26a0}\u{fe0f}"] {
            for gap in ["", " ", "\t", "\u{a0}", " \t\u{a0}"] {
                for said in [
                    format!("The MCP server 'docs' failed to initialize: EOF{FIX_IT}"),
                    "MCP load failed for docs: calling \"initialize\": EOF".into(),
                ] {
                    for head in ["", "Antigravity ended the turn on a provider error: "] {
                        let error = format!("{head}{sign}{gap}{said}");
                        assert_eq!(
                            mcp_init_failure_in_error(&error),
                            Some(McpInitFailure { server: "docs".into(), transient: true }),
                            "{error:?}"
                        );
                    }
                }
            }
        }
        // Words glued in front, with a sign, a lone variation selector or
        // neither, are none of agy's.
        for glued in ["x", "x\u{fe0f}", "x\u{26a0}", "x\u{26a0}\u{fe0f}\t", "x\t"] {
            let error = format!("{glued}MCP load failed for docs: calling \"initialize\": EOF");
            assert_eq!(mcp_init_failure_in_error(&error), None, "{error:?}");
        }
        assert!(is_core_mcp_server("pill") && is_core_mcp_server("zeron") && !is_core_mcp_server("pill_cua"));
        // redpill.26: Go's `context canceled` passes, on any server, though
        // `canceled` alone is one of B96's permanent words.
        for server in ["better-stack", "pill"] {
            let error = format!("Antigravity ended the turn on a provider error: The MCP server '{server}' failed to initialize: context canceled{FIX_IT}");
            assert!(is_transient_mcp_init_error(&error), "{error}");
            assert_eq!(
                mcp_init_failure_in_error(&error),
                Some(McpInitFailure { server: server.into(), transient: true })
            );
        }
        // redpill.26 verbatim (#25814).
        let verbatim = "The MCP server 'better-stack' failed to initialize: failed to get tools: context canceled. Fix the MCP server, or remove it from your configuration and start a new session, to continue.";
        assert_eq!(
            mcp_init_failure_info(verbatim),
            Some(McpInitFailure { server: "better-stack".into(), transient: true })
        );
        assert_eq!(bare_mcp_init_failure(verbatim), Some(verbatim));
        assert!(!is_transient_mcp_init_error(&format!("The MCP server 'docs' failed to initialize: the request was canceled{FIX_IT}")));
        assert!(!is_transient_mcp_init_error(&format!("The MCP server 'docs' failed to initialize: context canceled: 401 Unauthorized{FIX_IT}")));
        // #25324 Step 4 (P2-1): the SDK's bare words for the same failure,
        // its cause the tool list it could not get.
        let bare = "MCP load failed for better-stack: failed to get tools: context canceled";
        assert_eq!(
            mcp_init_failure_info(bare),
            Some(McpInitFailure { server: "better-stack".into(), transient: true })
        );
        assert_eq!(bare_mcp_init_failure(bare), Some(bare));
        // An agent's own sentence after the name still never is one.
        assert_eq!(mcp_init_failure_info("MCP load failed for docs: it failed to get tools, so I carried on"), None);
        assert_eq!(mcp_init_failure_info("MCP load failed for docs: failed to get tools"), None);
        // #25324 Step 4 (M5): blanking `context canceled` never joins the
        // words either side of it into a permanent one.
        assert!(is_transient_mcp_init_error(&format!("The MCP server 'docs' failed to initialize: malcontext canceledformed{FIX_IT}")));
    }

    /// #31717: an MCP start failure whose cause is Go's cancelled context
    /// (what agy writes when a `session/cancel` aborts a server's start),
    /// in every shape, on a turn error's headline; and nothing else: not
    /// another cause, not a server merely named so, not a non-MCP error.
    #[test]
    fn mcp_init_cancelled_context_reads_from_its_cause_alone() {
        const FIX_IT: &str = ". Fix the MCP server, or remove it from your configuration and start a new session, to continue.";
        const HEAD: &str = "Antigravity ended the turn on a provider error: ";
        for cancelled in [
            // 1. agy's own message, bare, wrapped, behind the harness's words.
            format!("The MCP server 'dia' failed to initialize: context canceled{FIX_IT}"),
            format!("The MCP server 'dia' failed to initialize: context cancelled{FIX_IT}"),
            format!("The MCP server 'dia' failed to initialize: Context Canceled{FIX_IT}"),
            format!("Agent execution error: The MCP server 'dia' failed to initialize: context canceled{FIX_IT}"),
            format!("{HEAD}The MCP server 'dia' failed to initialize: context canceled{FIX_IT}"),
            // redpill.26 verbatim (#25814).
            "The MCP server 'better-stack' failed to initialize: failed to get tools: context canceled. Fix the MCP server, or remove it from your configuration and start a new session, to continue.".into(),
            // 2. the SDK's words behind agy's wrapper.
            "Agent execution error: MCP load failed for dia: context canceled".into(),
            format!("{HEAD}Agent execution error: MCP load failed for dia: CONTEXT CANCELLED"),
            // 3. the SDK's words on their own.
            "MCP load failed for better-stack: failed to get tools: context canceled".into(),
            "MCP load failed for dia: calling \"initialize\": context canceled".into(),
            format!("{HEAD}MCP load failed for dia: failed to get tools: context canceled"),
            // Behind agy's warning sign, with or without its variation
            // selector and the space after it, alone or after the
            // harness's words.
            format!("\u{26a0} The MCP server 'dia' failed to initialize: context canceled{FIX_IT}"),
            format!("\u{26a0}The MCP server 'dia' failed to initialize: context canceled{FIX_IT}"),
            format!("\u{26a0}\u{fe0f} The MCP server 'dia' failed to initialize: context canceled{FIX_IT}"),
            format!("\u{26a0}\u{fe0f}The MCP server 'dia' failed to initialize: context canceled{FIX_IT}"),
            format!("{HEAD}\u{26a0} The MCP server 'dia' failed to initialize: context canceled{FIX_IT}"),
            format!("{HEAD}\u{26a0}\u{fe0f}The MCP server 'dia' failed to initialize: context canceled{FIX_IT}"),
            "\u{26a0}\u{fe0f}MCP load failed for dia: failed to get tools: context canceled".into(),
        ] {
            assert!(is_cancelled_mcp_init_error(&cancelled), "{cancelled}");
            // Every one is still the MCP start failure it was.
            assert!(mcp_init_failure_in_error(&cancelled).is_some(), "{cancelled}");
        }
        for other in [
            String::new(),
            "context canceled".into(),
            format!("{HEAD}context canceled"),
            format!("{HEAD}Request contains an invalid argument."),
            "Request contains an invalid argument.".into(),
            format!("The MCP server 'dia' failed to initialize: EOF{FIX_IT}"),
            format!("The MCP server 'dia' failed to initialize: timed out{FIX_IT}"),
            format!("The MCP server 'dia' failed to initialize: context deadline exceeded{FIX_IT}"),
            format!("The MCP server 'dia' failed to initialize: this MCP server took too long to answer{FIX_IT}"),
            format!("The MCP server 'dia' failed to initialize: Post \"http://localhost:7001/mcp\": 401 Unauthorized{FIX_IT}"),
            format!("The MCP server 'dia' failed to initialize: exec: \"dia-mcp\": executable file not found in $PATH{FIX_IT}"),
            "Agent execution error: MCP load failed for dia: read: EOF".into(),
            "MCP load failed for dia: calling \"initialize\": EOF".into(),
            // A server merely named for the words, failing for another cause.
            format!("The MCP server 'context-canceled' failed to initialize: EOF{FIX_IT}"),
            format!("The MCP server 'context canceled' failed to initialize: EOF{FIX_IT}"),
            "Agent execution error: MCP load failed for context-canceled: read: EOF".into(),
            "MCP load failed for context-cancelled: read: EOF".into(),
            // Prose, or below another headline: no MCP failure at all.
            format!("The MCP server 'dia' failed to initialize: context canceled{FIX_IT} I restarted it."),
            "MCP load failed for dia: context canceled, so I carried on without it.".into(),
            "Antigravity stopped\nMCP load failed for dia: failed to get tools: context canceled".into(),
            // Behind the warning sign, still only for its cause.
            format!("\u{26a0}\u{fe0f}The MCP server 'context-canceled' failed to initialize: EOF{FIX_IT}"),
            format!("\u{26a0} The MCP server 'dia' failed to initialize: EOF{FIX_IT}"),
        ] {
            assert!(!is_cancelled_mcp_init_error(&other), "{other}");
        }
        // #31717 Step 4 (M1): the info reads the same trimmed, unsigned
        // words its parse does, so a leading line break or warning sign
        // keeps a passing cause passing.
        for said in [
            format!("\nThe MCP server 'dia' failed to initialize: EOF{FIX_IT}"),
            format!("  \n The MCP server 'dia' failed to initialize: context canceled{FIX_IT}"),
            format!("\u{26a0}\u{fe0f}The MCP server 'dia' failed to initialize: EOF{FIX_IT}"),
            "\nAgent execution error: MCP load failed for dia: read: EOF".into(),
        ] {
            assert_eq!(
                mcp_init_failure_info(&said),
                Some(McpInitFailure { server: "dia".into(), transient: true }),
                "{said:?}"
            );
        }
        // A turn error's headline is its first line, for both reads alike.
        let below = format!("\nThe MCP server 'dia' failed to initialize: context canceled{FIX_IT}");
        assert!(!is_cancelled_mcp_init_error(&below) && mcp_init_failure_in_error(&below).is_none());
        // The other reads are untouched: a non-preempted `context canceled`
        // is still a passing MCP start failure (#25814).
        let error = format!("{HEAD}The MCP server 'dia' failed to initialize: context canceled{FIX_IT}");
        assert_eq!(
            mcp_init_failure_in_error(&error),
            Some(McpInitFailure { server: "dia".into(), transient: true })
        );
        assert!(is_transient_mcp_init_error(&error));
    }

    /// Google's Terms of Service ban notice, as agy streams it, word for word.
    const TOS_NOTICE_LIVE: &str = "This service has been disabled in this account for violation of Terms of Service. Please submit an appeal to continue using this product.\n\nSubmit Appeal: https://antigravity.google.com/appeal";

    /// M6: the ban notice whole, in any of its shapes (as the harness's
    /// `quota_banner::is_tos_banner` reads it), is the notice; prose that
    /// quotes, explains or goes on past it never is. It stays apart from
    /// [`is_bare_provider_error`], which the harness fails turns on as a
    /// provider error rather than a ban.
    #[test]
    fn only_googles_whole_tos_ban_notice_is_one() {
        for notice in [
            TOS_NOTICE_LIVE,
            "This service has been disabled in this account for violation of Terms of Service.",
            "This service has been disabled in this account for violation of Terms of Service. Please submit an appeal to continue using this product.",
            "This service has been disabled in this account for violation of Terms of Service.\nPlease submit an appeal to continue using this product.\nSubmit Appeal: https://antigravity.google.com/appeal",
            "  THIS SERVICE HAS BEEN DISABLED   in this account for violation of terms of service.  \r\n\r\n submit appeal:   https://antigravity.google.com/appeal?hl=en&src=agy \n",
            "This service has been disabled in this account for violation of Terms of Service.\n\nSubmit Appeal: https://antigravity.google.com/appeal#form",
        ] {
            assert!(is_antigravity_tos_banner(notice), "{notice:?}");
            assert!(!is_bare_provider_error(notice), "{notice:?}");
        }
        let goes_on = format!("{TOS_NOTICE_LIVE}\nI'll keep going on the other account.");
        let quoted = format!("The last turn ended on:\n{TOS_NOTICE_LIVE}");
        for prose in [
            "",
            "   \n\n",
            "Submit Appeal: https://antigravity.google.com/appeal",
            "Please submit an appeal to continue using this product.",
            "Google said: This service has been disabled in this account for violation of Terms of Service.",
            "> This service has been disabled in this account for violation of Terms of Service.",
            "`This service has been disabled in this account for violation of Terms of Service.`",
            "This service has been disabled in this account for violation of Terms of Service. I will switch accounts.",
            goes_on.as_str(),
            quoted.as_str(),
            "This service has been disabled in this account for violation of Terms of Service.\n\nSubmit Appeal: https://antigravity.google.com/appeal now",
            "This service has been disabled in this account for violation of Terms of Service.\n\nSubmit Appeal: https://antigravity.google.com/appeals",
            "This service has been disabled in this account for violation of Terms of Service\n",
            "Why would a service be disabled in this account for violation of Terms of Service?",
        ] {
            assert!(!is_antigravity_tos_banner(prose), "{prose:?}");
        }
    }

    /// agy 1.5.2's reply for a harness connection it could not re-establish,
    /// as streamed live, with `stderr` below it.
    fn connection_lost(stderr: &str) -> String {
        format!("Agent connection was lost and could not be re-established: Failed to rebuild agent: Harness process exited with code -15.\nHarness stderr:\n{stderr}")
    }

    #[test]
    fn only_a_bare_lost_connection_is_one() {
        const HEADLINE: &str = "Agent connection was lost and could not be re-established: Failed to rebuild agent: Harness process exited with code -15.";
        let noisy = "E1226 08:41:54.465 server.go:12] open /x: permission denied: context canceled\n\n```\n".repeat(200);
        for text in [HEADLINE.to_owned(), format!("\n{HEADLINE}\r\n"), connection_lost("(no stderr output)"), connection_lost(&noisy)] {
            assert_eq!(bare_connection_lost(&text), Some(HEADLINE), "{}", &text[..text.len().min(200)]);
            assert!(is_bare_provider_error(&text));
        }
        // Its other causes: a socket closed twice, a rebuild's own exception
        // over several lines.
        for text in [
            "Agent connection was lost and could not be re-established: received 1000 (OK); then sent 1000 (OK)",
            "Agent connection was lost and could not be re-established: no close frame received or sent",
            "Agent connection was lost and could not be re-established: Failed to rebuild agent: 1 validation error for `Config`\nmodel\n  Field required",
        ] {
            assert_eq!(bare_connection_lost(text), text.lines().next(), "{text}");
        }
        // Cut anywhere past its headline, it reads the same.
        let cut = &connection_lost(&noisy)[..BARE_REQUEST_FAILED_CAP];
        assert_eq!(bare_connection_lost(cut), Some(HEADLINE));
        // A headline is bounded on a char boundary.
        let long = format!("Agent connection was lost and could not be re-established: {}", "é".repeat(CONNECTION_LOST_HEADLINE_CAP));
        let kept = bare_connection_lost(&long).unwrap();
        assert!(kept.len() <= CONNECTION_LOST_HEADLINE_CAP && long.starts_with(kept));

        // A new harness process that never came up: its stderr runs on from
        // the headline's own line, blank lines and all, and none is kept.
        for (stderr, why) in [
            ("panic: open /x: permission denied\n\ngoroutine 1 [running]:\nmain.main()", "Failed to read length from stdout."),
            ("", "Failed to connect to WebSocket at ws://127.0.0.1:1/ after 5 attempts."),
            ("\nE1226 server.go:12] context canceled", "Failed to initialize conversation at ws://127.0.0.1:1/."),
        ] {
            let said = format!("Agent connection was lost and could not be re-established: Failed to rebuild agent: {why}");
            assert_eq!(bare_connection_lost(&format!("{said} Stderr: {stderr}")), Some(said.as_str()));
        }

        for prose in [
            format!("The log says:\n{HEADLINE}"),
            format!("I saw \"{HEADLINE}\" and restarted it."),
            format!("> {HEADLINE}"),
            format!("```\n{HEADLINE}\n```"),
            format!("`{HEADLINE}`"),
            format!("- {HEADLINE}"),
            format!("{HEADLINE}\n\nThis means the harness was killed; send the message again."),
            format!("{HEADLINE}\nHarness stderr:\n```\npermission denied\n```\nThat is why it failed."),
            format!("{HEADLINE}\n```\npermission denied\n```"),
            format!("{HEADLINE}\nmodel\n```\nField required\n```"),
            "Agent connection was lost and could not be re-established: this is what `agy` prints when it dies.".to_owned(),
            "Agent connection was lost and could not be re-established: here is why.\nThe harness was stopped.".to_owned(),
            "Agent connection was lost and could not be re-established:".to_owned(),
            "Agent connection was lost and could not be re-established".to_owned(),
            "Agent connection was lost".to_owned(),
        ] {
            assert_eq!(bare_connection_lost(&prose), None, "{prose}");
            assert!(!is_bare_provider_error(&prose), "{prose}");
        }
    }

    #[test]
    fn only_a_bare_harness_exit_is_one() {
        const EXITED: &str = "Agent execution error: Harness process exited unexpectedly (WS close code 1006).";
        let noisy = format!("{EXITED}\nHarness stderr:\n{}", "E1226 server.go:12] permission denied\n\n```\n".repeat(200));
        for text in [EXITED.to_owned(), format!("\n{EXITED}\r\n"), format!("{EXITED}\nHarness stderr:\n(no stderr output)"), noisy] {
            assert_eq!(bare_harness_exit(&text), Some(EXITED), "{}", &text[..text.len().min(200)]);
            assert!(is_bare_provider_error(&text));
        }
        for ended in ["with code -15.", "with code 2.", "unexpectedly (WS close code None)."] {
            let said = format!("Agent execution error: Harness process exited {ended}");
            assert_eq!(bare_harness_exit(&format!("{said}\nHarness stderr:\nx")), Some(said.as_str()));
        }
        for prose in [
            format!("The log says:\n{EXITED}"),
            format!("`{EXITED}`"),
            format!("> {EXITED}"),
            format!("{EXITED}\n\nThat is what agy prints when its harness dies."),
            format!("{EXITED}\nSo I started it again."),
            format!("{EXITED}\nHarness stderr:\n```\nboom\n```"),
            format!("{EXITED} So I started it again."),
            "Agent execution error: Harness process exited because I stopped it.".to_owned(),
            "Harness process exited unexpectedly (WS close code 1006).".to_owned(),
            "Agent execution error: could not find doneCh for checkpoint".to_owned(),
        ] {
            assert_eq!(bare_harness_exit(&prose), None, "{prose}");
        }
    }

    /// Every start of agy's words for its harness lost can still become
    /// them, up to a line of an agent's own.
    #[test]
    fn every_start_of_a_harness_loss_may_be_one() {
        for whole in [
            connection_lost("permission denied\n\n```\nx"),
            "Agent connection was lost and could not be re-established: received 1000 (OK)\nHarness stderr:\nx".to_owned(),
            "Agent connection was lost and could not be re-established: Failed to rebuild agent: x. Stderr: panic: y\n\ngoroutine 1".to_owned(),
            "\n Agent execution error: Harness process exited unexpectedly (WS close code 1006).\nHarness stderr:\n\nx\n\ny".to_owned(),
            "Agent execution error: Harness process exited with code -15.\r\nHarness stderr:\r\nx".to_owned(),
        ] {
            assert!(bare_harness_loss(&whole).is_some(), "{whole:?}");
            for end in (1..=whole.len()).filter(|end| !whole[..*end].trim().is_empty()) {
                assert!(may_be_harness_loss(&whole[..end]), "{:?}", &whole[..end]);
            }
        }
        for prose in ["", " \n", "Done.", "Agents", "Agent connection was lost.", "Agent execution error: could not", "Agent execution error: Harness process exited b"] {
            assert!(!may_be_harness_loss(prose), "{prose:?}");
        }
    }

    /// agy's refusal of a prompt whose new harness process did not start
    /// holds that process's stderr on its one line, escaped: cut to its cause.
    #[test]
    fn a_refused_rebuild_keeps_its_headline_alone() {
        const REFUSED: &str = "harness protocol error: session/prompt: Internal error (code -32603): ";
        let refused = |details: &str| format!("{REFUSED}{}", serde_json::json!({ "details": details }));
        let clean = refused("Failed to rebuild agent: Harness process exited with code -15.");
        let dumped = refused("Failed to rebuild agent: Harness process exited with code -15.\nHarness stderr:\n\"x\" permission denied: context canceled");
        let panicked = refused("Failed to rebuild agent: Failed to read length from stdout. Stderr: panic: permission denied\n\ngoroutine 1");
        assert_eq!(rebuild_refused_headline(&dumped).as_deref(), Some(clean.as_str()));
        assert_eq!(rebuild_refused_headline(&clean).as_deref(), Some(clean.as_str()));
        assert_eq!(rebuild_refused_headline(&panicked), Some(refused("Failed to rebuild agent: Failed to read length from stdout.")));
        for error in [&clean, &dumped, &panicked] {
            assert!(is_connection_lost_error(error) && !is_prompt_session_missing_error(error), "{error}");
        }
        for other in [
            refused("Session not found: s-1"),
            refused("I said: Failed to rebuild agent: x"),
            clean.replace("session/prompt", "session/load"),
            format!("{REFUSED}Failed to rebuild agent: x"),
            format!("boom\n{clean}"),
        ] {
            assert_eq!(rebuild_refused_headline(&other), None, "{other}");
            assert!(!is_connection_lost_error(&other), "{other}");
        }
    }

    #[test]
    fn a_lost_connection_or_a_missing_session_is_read_off_the_headline_alone() {
        let lost = format!("Antigravity ended the turn on a provider error: {}", bare_connection_lost(&connection_lost("x")).unwrap());
        assert!(is_connection_lost_error(&lost));
        let exited = "Antigravity ended the turn on a provider error: Agent execution error: Harness process exited unexpectedly (WS close code 1006).";
        assert!(is_connection_lost_error(exited) && !is_poisoned_session_error(exited));
        assert!(!is_prompt_session_missing_error(&lost));
        for kept in ["boom", "Antigravity ended the turn on a provider error: Request contains an invalid argument."] {
            assert!(!is_connection_lost_error(kept) && !is_connection_lost_error(&format!("{kept}\n{lost}")), "{kept}");
        }
        // Neither counts toward retiring the session: its history is sound.
        const MISSING: &str = r#"harness protocol error: session/prompt: Internal error (code -32603): {"details":"Session not found: 020a53b2-f8fb-4ddc-b132-ac363a2fd532"}"#;
        assert!(!is_poisoned_session_error(&lost) && !is_poisoned_session_error(MISSING));

        for missing in [
            MISSING,
            "harness protocol error: session/prompt: Session not found (code -32002)",
            "harness protocol error: session/prompt: Internal error: Unknown session: s-1 (code -32602)",
        ] {
            assert!(is_prompt_session_missing_error(missing), "{missing}");
            assert!(!is_connection_lost_error(missing), "{missing}");
        }
        for other in [
            "Session not found",
            "harness protocol error: session/load: Session not found (code -32002)",
            "harness protocol error: No conversation found with session ID: s-1",
            "harness protocol error: session/prompt: model not found (code -32603)",
            "harness protocol error: session/prompt: Unknown session mode: yolo (code -32602)",
            r#"harness protocol error: session/prompt: Internal error (code -32603): {"details":"MCP server docs: Session not found"}"#,
            "harness protocol error: session/prompt: the browser session not found page (code -32603)",
            "harness protocol error: session/prompt: boom (code -32603)\nSession not found",
        ] {
            assert!(!is_prompt_session_missing_error(other), "{other}");
        }
    }

    /// B129: agy's admin-settings and executor-construction failures, alone,
    /// are a bare provider error (so a fresh session's replay skips them);
    /// prose quoting or following one never is.
    #[test]
    fn only_a_bare_executor_fault_is_one() {
        let gateway = "Ignoring admin settings: invalid admin settings: gateway URL \"http://100.64.0.7:7422\" uses plain http to a non-loopback host; use https (http is only allowed for localhost)";
        let both = format!("{gateway}\n\nfailed to construct executor: plan model not specified");
        for bare in [
            gateway,
            "failed to construct executor: plan model not specified",
            "Failed to construct executor: plan model not specified\n",
            "plan model not specified",
            "agent executor error: failed to construct executor: plan model not specified",
            "invalid admin settings: gateway URL uses plain http",
            "Warning: Ignoring admin settings: invalid admin settings: x",
            "WARN: ignoring admin settings: x\nError: failed to construct executor: plan model not specified",
            "Agent execution error: failed to construct executor: plan model not specified",
            both.as_str(),
            "\u{26a0} failed to construct executor: plan model not specified",
            "\u{26a0}\u{fe0f} Ignoring admin settings: invalid admin settings: gateway URL uses plain http",
            "\u{26a0}failed to construct executor: plan model not specified",
            "\u{26a0} Warning: Ignoring admin settings: x\n\u{26a0} failed to construct executor: plan model not specified",
        ] {
            assert_eq!(bare_executor_fault(bare), Some(bare.trim()), "{bare:?}");
            assert!(is_bare_provider_error(bare), "{bare:?}");
        }
        for prose in [
            "",
            "   ",
            "The log said: failed to construct executor: plan model not specified",
            "failed to construct executor: plan model not specified\nI will try a different model.",
            "Here is why: ignoring admin settings: means the gateway was dropped.",
            "```\nfailed to construct executor: plan model not specified\n```",
            "B129 fixes `Ignoring admin settings:` on plain http hubs.",
            "To fix `plan model not specified`, set a model.",
            "Error: something else entirely",
            "Here is the summary you asked for.",
            "\u{26a0} Note: failed to construct executor: plan model not specified",
            "\u{26a0}\u{fe0f} The CLI said failed to construct executor: plan model not specified",
            "\u{26a0} failed to construct executor: plan model not specified\nI will pick another model.",
            "\u{26a0}",
            "```\n\u{26a0} failed to construct executor: plan model not specified\n```",
        ] {
            assert_eq!(bare_executor_fault(prose), None, "{prose:?}");
            assert!(!is_bare_provider_error(prose), "{prose:?}");
        }
        let long = format!("failed to construct executor: {}", "x".repeat(BARE_EXECUTOR_FAULT_CAP));
        assert_eq!(bare_executor_fault(&long), None);
        // A permanent fault: no retry or fresh session changes it.
        for said in ["plan model not specified", "failed to construct executor", "ignoring admin settings", "invalid admin settings", "agent does not advertise requested model"] {
            assert!(INVALID_ARGUMENT_PERMANENT.contains(&said), "{said}");
        }
    }

    /// The `Done.error` the ACP harness gives a turn agy ended on Google's
    /// passing `404 NOT_FOUND` (B96 follow-up 6).
    const ENTITY_ENDED: &str =
        "Antigravity ended the turn on a provider error: Requested entity was not found.";

    /// B96 follow-up 6: Google's passing `404 NOT_FOUND`, as agy streams
    /// it, reads as one despite the permanent `not found` its own phrase
    /// holds; anything else that is permanent, a limit or a lapsed sign-in
    /// beside it keeps it permanent.
    #[test]
    fn only_a_passing_entity_not_found_reads_as_one() {
        assert_eq!(ENTITY_NOT_FOUND_SAID, ENTITY_NOT_FOUND_SAID.to_lowercase());
        for passing in [
            "Requested entity was not found.",
            "requested entity was not found",
            "REQUESTED ENTITY WAS NOT FOUND.",
            ENTITY_ENDED,
            "Antigravity ended the turn on a provider error: Agent execution error: Requested entity was not found.",
            "Agent execution error: rpc error: code = NotFound desc = Requested entity was not found.",
        ] {
            assert!(is_entity_not_found_error(passing), "{passing}");
            assert!(
                !is_invalid_argument_error(passing),
                "its own kind: {passing}"
            );
        }
        for permanent in [
            "",
            "not found",
            "Agent execution error: trajectory abc not found",
            "NOT_FOUND: models/gemini-x is not found",
            "404 Not Found: Requested entity was not found.",
            "Error 404, Message: Requested entity was not found., Status: NOT_FOUND",
            "Agent execution error: model not found: Requested entity was not found.",
            "API key not valid: Requested entity was not found.",
            "401 Unauthorized: Requested entity was not found.",
            "402 Payment Required: Requested entity was not found.",
            "403 Forbidden: Requested entity was not found.",
            "413 Payload Too Large: Requested entity was not found.",
            "PERMISSION_DENIED: Requested entity was not found.",
            "Requested entity was not found: the project is disabled",
            "429 Too Many Requests: Requested entity was not found.",
            "503: Requested entity was not found.",
            "529 Requested entity was not found.",
            "RESOURCE_EXHAUSTED: Requested entity was not found.",
            "Requested entity was not found. Try again later.",
            "oauth token has expired: Requested entity was not found.",
            "Please run /login: Requested entity was not found.",
        ] {
            assert!(!is_entity_not_found_error(permanent), "{permanent}");
        }
        // The phrase taken out leaves a space: a status beside it stays a
        // word of its own.
        assert!(!is_entity_not_found_error(
            "404Requested entity was not found."
        ));
        assert!(!is_entity_not_found_error(
            "Requested entity was not found429"
        ));
    }

    /// Google's content-block sentence, alone or behind agy's warning sign
    /// or wrapper, is its bare refusal (a bare provider error the replay
    /// drops), and is read on its own last line below prose; prose quoting
    /// or explaining it never is. Its error retires no session.
    #[test]
    fn a_bare_content_block_is_a_bare_refusal_and_poisons_nothing() {
        const BLOCKED: &str = "The response was blocked by content safety filters.";
        assert_eq!(CONTENT_BLOCKED_SAID, CONTENT_BLOCKED_SAID.to_lowercase());
        for bare in [
            BLOCKED,
            "  the response was blocked by content safety filters\n",
            "\u{26a0}\u{fe0f} The response was blocked by content safety filters.",
            "Agent execution error: The response was blocked by content safety filters.",
        ] {
            assert_eq!(bare_content_block(bare), Some(bare.trim()), "{bare:?}");
            assert_eq!(bare_refusal(bare), Some(bare.trim()), "{bare:?}");
            assert!(is_bare_provider_error(bare), "{bare:?}");
        }
        for prose in [
            "",
            "The turn ended with: The response was blocked by content safety filters.",
            "The response was blocked by content safety filters. I'll rephrase it.",
            "The response was blocked by content safety filters.\nI'll rephrase it.",
            "`The response was blocked by content safety filters.`",
            "```\nThe response was blocked by content safety filters.\n```",
            "The response was blocked",
        ] {
            assert_eq!(bare_content_block(prose), None, "{prose:?}");
            assert!(!is_bare_provider_error(prose), "{prose:?}");
        }
        assert_eq!(trailing_refusal_line(BLOCKED), Some(BLOCKED));
        assert_eq!(split_trailing_provider_error(&format!("Merging now.\n\n{BLOCKED}\n")), Some(("Merging now.", BLOCKED)));
        for own in [format!("  {BLOCKED}"), format!("> {BLOCKED}"), format!("Agent execution error: {BLOCKED}"), format!("It said: {BLOCKED}")] {
            assert_eq!(trailing_refusal_line(&own), None, "{own:?}");
        }
        let error = format!("{CONTENT_BLOCKED_CODE}: Antigravity ended the turn on a provider error: {BLOCKED}");
        for harness_id in HarnessId::ALL {
            assert!(!is_poisoned_session_error_for(harness_id, &error), "{harness_id:?}");
            assert!(!is_first_strike_poisoned_error(harness_id, &error), "{harness_id:?}");
        }
    }

    /// agy's other words for a content block, as streamed live with and
    /// without a reason, its instruction to the model below: the bare
    /// refusal as its first words are; prose, a colon with no reason, other
    /// lines or a fence never are, nor is it read below the agent's prose.
    #[test]
    fn agys_model_output_error_for_a_content_block_is_one() {
        const FOLLOW_UP: &str = "Please provide a response that complies with content policies, or briefly explain to the user why you cannot help with this request.";
        let prompt = format!("Agent execution error: model output error: response blocked by content safety filters: The prompt is blocked due to safety.\n{FOLLOW_UP}");
        let no_reason = format!("Agent execution error: model output error: response blocked by content safety filters.\n{FOLLOW_UP}");
        let both = |why: &str| format!("Agent execution error: model output error: response blocked by content safety filters: {why}\n{FOLLOW_UP}");
        for bare in [
            prompt.clone(),
            no_reason.clone(),
            prompt.replace('\n', "\r\n"),
            format!("\u{26a0}\u{fe0f} {prompt}\n"),
            prompt.to_uppercase(),
            "Agent execution error: model output error: response blocked by content safety filters: The prompt is blocked due to safety.".into(),
            "model output error: response blocked by content safety filters: recitation".into(),
            "response blocked by content safety filters: PROHIBITED_CONTENT".into(),
            "Response blocked by content safety filters: The candidate was blocked due to safety.".into(),
            "Agent execution error: model output error: response blocked by content safety filters: Prohibited content in the candidate.".into(),
            format!("model output error: response blocked by content safety filters: image safety\n{FOLLOW_UP}"),
            "response blocked by content safety filters: The prompt is blocked due to safety.".into(),
            "Response blocked by content safety filters.".into(),
            "response blocked by content safety filters".into(),
            format!("The response was blocked by content safety filters.\n{FOLLOW_UP}"),
            "response blocked by content safety filters: IMAGE_SAFETY".into(),
            "Response blocked by content safety filters: SPII.".into(),
            // Google's other codes and phrases, and a doubled space.
            "response blocked by content safety filters: HARM_CATEGORY_HATE_SPEECH".into(),
            "response blocked by content safety filters: HARM_CATEGORY_DANGEROUS_CONTENT".into(),
            "response blocked by content safety filters: HARM_CATEGORY_CIVIC_INTEGRITY".into(),
            "response blocked by content safety filters: CIVIC_INTEGRITY".into(),
            "response blocked by content safety filters: MODEL_ARMOR".into(),
            "Response blocked by content safety filters: The prompt is blocked due to safety settings.".into(),
            "Agent execution error: response blocked by content safety filters: The response was blocked for safety reasons.".into(),
            "Response blocked by content safety filters: The prompt is  blocked due to  safety.".into(),
            // Both of agy's own lines: its reason in any words.
            both("The prompt is blocked due to: SAFETY"),
            both("The prompt is blocked due to safety (HARM_CATEGORY_DANGEROUS_CONTENT)."),
            both("The response violates Google's policies."),
            both("finish_reason=SAFETY, category=\"HARM_CATEGORY_HARASSMENT\"; see https://ai.google.dev/gemini-api/docs/safety-settings"),
            both(&"harm ".repeat(40)),
        ] {
            assert_eq!(bare_content_block(&bare), Some(bare.trim()), "{bare:?}");
            assert_eq!(bare_refusal(&bare), Some(bare.trim()), "{bare:?}");
            assert!(is_bare_provider_error(&bare), "{bare:?}");
        }
        for prose in [
            "response blocked by content safety filters:".to_owned(),
            "response blocked by content safety filters:  \n".into(),
            format!("response blocked by content safety filters:\n{FOLLOW_UP}"),
            "response blocked by content safety filters, so I reworded it.".into(),
            "The last one said: response blocked by content safety filters.".into(),
            "response blocked by content safety filters: see `agent.rs`".into(),
            // Review 1 P2-1: a finished answer that opens with the words.
            "Response blocked by content safety filters: I reworded the merge summary, sent it again, and it went through.".into(),
            "Response blocked by content safety filters: this is the false positive from #60506. I traced it to the two-line wording, added a matcher and tests, and pushed the branch; \u{2026}".into(),
            "Model output error: response blocked by content safety filters: that is what the last turn died on, so I shortened the quote and carried on.".into(),
            // Short enough, yet the agent's own.
            "Response blocked by content safety filters: I reworded it and carried on.".into(),
            "Response blocked by content safety filters: this is a false positive.".into(),
            "Response blocked by content safety filters: the merge summary went through.".into(),
            "Response blocked by content safety filters: the prompt was blocked, now fixed.".into(),
            format!("Response blocked by content safety filters: we sent it again\n{FOLLOW_UP}"),
            // Terse, and the agent's own all the same.
            "Response blocked by content safety filters: fixed.".into(),
            "Response blocked by content safety filters: Done".into(),
            "Response blocked by content safety filters: the prompt was blocked and the merge is done".into(),
            "Response blocked by content safety filters: the prompt".into(),
            "Response blocked by content safety filters: the response.".into(),
            // Words of Google's codes that name no reason alone.
            "Response blocked by content safety filters: the model.".into(),
            "Response blocked by content safety filters: model settings".into(),
            "Response blocked by content safety filters: harm category".into(),
            "Response blocked by content safety filters: integrity".into(),
            "Response blocked by content safety filters: I changed the safety settings.".into(),
            "Response blocked by content safety filters:  fixed.".into(),
            "Response blocked by content safety filters: _ - .".into(),
            // One of agy's own lines is no proof: a punctuated reason is
            // read with both alone (the wrapper alone: below).
            format!("Response blocked by content safety filters: The prompt is blocked due to: SAFETY\n{FOLLOW_UP}"),
            // Both, and no reason, or more below them.
            both(""),
            both("\u{2026}."),
            format!("{}\nI'll reword it.", both("The prompt is blocked due to: SAFETY")),
            FOLLOW_UP.into(),
            format!("{no_reason}\nI'll reword it."),
            format!("{no_reason}\n\nI'll reword it."),
            "response blocked by content safety filters.\nI'll reword it.".into(),
            format!("```\n{no_reason}\n```"),
            format!("I hit this:\n{prompt}"),
            format!("response blocked by content safety filters: {}", "x".repeat(BARE_REFUSAL_CAP)),
        ] {
            assert_eq!(bare_content_block(&prose), None, "{prose:?}");
            assert!(!is_bare_provider_error(&prose), "{prose:?}");
        }
        // An agent quoting agy's wrapper on one line, in words that are not
        // all Google's, is no block: at most its bare execution error, read
        // in a tool-free message alone. A reply that is only a reason in
        // Google's words (`…: the prompt was blocked`) reads as one, whoever
        // wrote it.
        for why in [
            "this is a false positive.",
            "fixed.",
            "Done",
            "The prompt is blocked due to: SAFETY",
            "I reworded it and carried on.",
            "it said that. The merge is done.",
            "one two three four five six seven eight nine ten eleven twelve thirteen",
        ] {
            let wrapped = format!("Agent execution error: response blocked by content safety filters: {why}");
            assert_eq!(bare_content_block(&wrapped), None, "{wrapped:?}");
            assert_eq!(bare_refusal(&wrapped), None, "{wrapped:?}");
        }
        for line in ["Response blocked by content safety filters.", "model output error: response blocked by content safety filters: x"] {
            assert_eq!(trailing_refusal_line(line), None, "an agent may write it below its own prose: {line}");
        }
        for said in [prompt, no_reason] {
            let error = format!("{CONTENT_BLOCKED_CODE}: Antigravity ended the turn on a provider error: {said}");
            for harness_id in HarnessId::ALL {
                assert!(!is_poisoned_session_error_for(harness_id, &error), "{harness_id:?}");
                assert!(!is_first_strike_poisoned_error(harness_id, &error), "{harness_id:?}");
            }
        }
    }

    /// Google's bare `No capacity available for model … on the server`, on
    /// its own or behind `Agent execution error:`, is agy's bare refusal (a
    /// bare provider error the engine's replay drops); prose quoting it, a
    /// code fence, more lines, or a model that is no single name never is.
    #[test]
    fn a_bare_no_capacity_is_a_bare_refusal() {
        for bare in [
            "No capacity available for model gemini-4-neon-high on the server",
            "No capacity available for model gemini-4-neon-high on the server.",
            "  No capacity available for model gemini-4-neon-high on the server\n",
            "no capacity available for model GEMINI-4-Neon-High ON THE SERVER",
            "Agent execution error: No capacity available for model gemini-4-neon-high on the server",
            "agent execution error:   No capacity available for model gemini-4-neon-high on the server.",
            "No capacity available for model models/gemini-2.5-pro:latest@v1_2 on the server",
        ] {
            assert_eq!(bare_capacity_error(bare), Some(bare.trim()), "{bare:?}");
            assert_eq!(bare_refusal(bare), Some(bare.trim()), "{bare:?}");
            assert!(is_bare_provider_error(bare), "{bare:?}");
        }
        let long_model = format!(
            "No capacity available for model {} on the server",
            "m".repeat(NO_CAPACITY_MODEL_CAP + 1)
        );
        for prose in [
            "",
            "No capacity available for model  on the server",
            "No capacity available for model foo bar on the server",
            "No capacity available for model gemini-4-neon-high",
            "No capacity available for model gemini-4-neon-high on the server..",
            "No capacity available for model gemini-4-neon-high on the server right now",
            "I saw 'No capacity available for model gemini-4-neon-high on the server' in the logs.",
            "The error was: No capacity available for model gemini-4-neon-high on the server",
            "No capacity available for model gemini-4-neon-high on the server\nI'll wait and retry.",
            "No capacity available for model gemini-4-neon-high on the server\r\n.",
            "```\nNo capacity available for model gemini-4-neon-high on the server\n```",
            "```No capacity available for model gemini-4-neon-high on the server```",
            "No capacity available for model `gemini-4-neon-high` on the server",
            "No capacity available for model \"gemini-4-neon-high\" on the server",
            long_model.as_str(),
        ] {
            assert_eq!(bare_capacity_error(prose), None, "{prose:?}");
            assert_eq!(bare_refusal(prose), None, "{prose:?}");
            assert!(!is_bare_provider_error(prose), "{prose:?}");
        }
    }

    /// The `Done.error` the ACP harness writes for a bare capacity error
    /// (`<agent> ended the turn on a provider error: <its words>`) keeps
    /// `no capacity` verbatim, so the hub's `retryable` ([`LIMIT_SAID`])
    /// holds the turn and waits; it never retires a healthy session, and
    /// is no account's limit when restoring one (Google's server, not the
    /// leased account, is out of room).
    #[test]
    fn a_bare_no_capacity_error_is_a_limit_and_poisons_nothing() {
        for said in [
            "No capacity available for model gemini-4-neon-high on the server",
            "Agent execution error: No capacity available for model gemini-4-neon-high on the server.",
        ] {
            let error = format!("Antigravity ended the turn on a provider error: {said}");
            let lower = error.to_lowercase();
            assert!(LIMIT_SAID.iter().any(|limit| lower.contains(limit)), "{error}");
            assert!(lower.contains("no capacity"), "{error}");
            assert!(!is_permanent_refusal(&lower), "{error}");
            for harness_id in HarnessId::ALL {
                assert!(!is_poisoned_session_error_for(harness_id, &error), "{harness_id:?}: {error}");
            }
            assert!(!is_quota_or_limit_restore_error(&error), "{error}");
        }
    }

    /// agy's bare `Requested entity was not found.`, on its own or behind
    /// `Agent execution error:`, is its bare refusal; prose quoting it, or
    /// a permanent one, is not.
    #[test]
    fn a_bare_entity_not_found_is_a_bare_refusal() {
        for bare in [
            "Requested entity was not found.",
            "  Requested entity was not found\n",
            "requested entity was not found.",
            "Agent execution error: Requested entity was not found.",
            "Agent execution error: rpc error: code = NotFound desc = Requested entity was not found.",
        ] {
            assert_eq!(bare_refusal(bare), Some(bare.trim()), "{bare:?}");
            assert!(is_bare_provider_error(bare), "{bare:?}");
        }
        for prose in [
            "The error was: Requested entity was not found.",
            "Requested entity was not found. I'll try another path.",
            "B96 retries a turn that ends with `Requested entity was not found`.",
            "```\nRequested entity was not found.\n```",
            "Agent execution error: see this:\n```\nRequested entity was not found.\n```",
            "404 Not Found: Requested entity was not found.",
            "Agent execution error: model not found: Requested entity was not found.",
            "Agent execution error: 429 Too Many Requests: Requested entity was not found.",
            "Requested entity",
        ] {
            assert_eq!(bare_refusal(prose), None, "{prose:?}");
            // agy's one-line `Agent execution error: …` stays its bare
            // execution error (B96 follow-up 4), the turn failing loudly and
            // poisoning nothing when permanent; anything else is no provider
            // error at all.
            if prose.starts_with(AGENT_EXECUTION_ERROR_SAID) && !prose.contains('\n') {
                assert_eq!(bare_execution_error(prose), Some(prose), "{prose:?}");
            } else {
                assert!(!is_bare_provider_error(prose), "{prose:?}");
            }
        }
        let long = format!(
            "Agent execution error: {} Requested entity was not found.",
            "x".repeat(BARE_REFUSAL_CAP)
        );
        assert_eq!(bare_refusal(&long), None);
    }

    /// Antigravity's session that ends turns on a passing `404 NOT_FOUND`
    /// is poisoned, alone or mixed with the B96 refusals; any other
    /// harness's never is, and a permanent one never is.
    #[test]
    fn an_entity_not_found_poisons_only_antigravitys_session() {
        let wrapped = "Antigravity ended the turn on a provider error: Agent execution error: Requested entity was not found.";
        // How a journal written before B96 follow-up 6 records the same
        // turn: agy's bare execution error ([`agent_execution_error`]).
        let journaled = "Antigravity hit an internal error and ended the turn: Agent execution error: Requested entity was not found.";
        for error in [ENTITY_ENDED, wrapped, journaled] {
            assert!(
                is_poisoned_session_error_for(HarnessId::Antigravity, error),
                "{error}"
            );
            assert!(is_poisoned_session_error(error), "{error}");
            for other in [
                HarnessId::Grok,
                HarnessId::ClaudeCode,
                HarnessId::Codex,
                HarnessId::Mock,
            ] {
                assert!(
                    !is_poisoned_session_error_for(other, error),
                    "{other:?}: {error}"
                );
            }
        }
        for kept in [
            "Antigravity ended the turn on a provider error: 404 Not Found: Requested entity was not found.",
            "Antigravity ended the turn on a provider error: Agent execution error: model not found: Requested entity was not found.",
            "Antigravity ended the turn on a provider error: 429 Too Many Requests: Requested entity was not found.",
            "Antigravity ended the turn on a provider error: API key not valid: Requested entity was not found.",
            "Antigravity hit an internal error and ended the turn: Agent execution error: trajectory abc not found",
        ] {
            assert!(
                !is_poisoned_session_error_for(HarnessId::Antigravity, kept),
                "{kept}"
            );
        }
        // The B96 refusal and the execution error still poison as before.
        assert!(is_poisoned_session_error(
            "Antigravity ended the turn on a provider error: Request contains an invalid argument."
        ));
        assert!(is_poisoned_session_error(&agent_execution_error(
            "Antigravity",
            "Agent execution error: could not find doneCh for checkpoint"
        )));
        // The permanent words and limits are unchanged.
        assert_eq!(INVALID_ARGUMENT_PERMANENT.len(), 54);
        assert_eq!(LIMIT_SAID.len(), 18);
    }

    /// Google's file-decode refusal as agy streams it (B96 follow-up 9).
    const DECODE: &str = "The provided file is malformed or corrupted and could not be decoded.";

    /// The `Done.error` the ACP harness gives a turn agy ended on it.
    const DECODE_ENDED: &str = "Antigravity ended the turn on a provider error: \
                                The provided file is malformed or corrupted and could not be decoded.";

    /// B96 follow-up 9: Google's file-decode `400`, as agy streams it,
    /// reads as one in any case, with or without its full stop, behind agy's
    /// wrapper or the harness's; anything permanent, a limit or a lapsed
    /// sign-in beside it keeps it out.
    #[test]
    fn only_a_passing_file_decode_refusal_reads_as_one() {
        assert_eq!(FILE_DECODE_SAID, FILE_DECODE_SAID.to_lowercase());
        for passing in [
            DECODE,
            "the provided file is malformed or corrupted and could not be decoded",
            "THE PROVIDED FILE IS MALFORMED OR CORRUPTED AND COULD NOT BE DECODED.",
            DECODE_ENDED,
            "Antigravity ended the turn on a provider error: Agent execution error: \
             The provided file is malformed or corrupted and could not be decoded.",
            "400 INVALID_ARGUMENT: The provided file is malformed or corrupted and could not be decoded.",
        ] {
            assert!(is_file_decode_error(passing), "{passing}");
            assert!(!is_entity_not_found_error(passing), "its own kind: {passing}");
            assert!(!is_invalid_argument_error(passing), "its own kind: {passing}");
        }
        for kept in [
            "",
            "The provided file is malformed",
            "could not be decoded",
            "403 Forbidden: The provided file is malformed or corrupted and could not be decoded.",
            "413 Payload Too Large: The provided file is malformed or corrupted and could not be decoded.",
            "API key not valid: The provided file is malformed or corrupted and could not be decoded.",
            "429 Too Many Requests: The provided file is malformed or corrupted and could not be decoded.",
            "RESOURCE_EXHAUSTED: The provided file is malformed or corrupted and could not be decoded.",
            "oauth token has expired: The provided file is malformed or corrupted and could not be decoded.",
            "The provided file is malformed or corrupted and could not be decoded. Try again later.",
            "unsupported MIME type: The provided file is malformed or corrupted and could not be decoded.",
            "The provided file is malformed or corrupted and could not be decoded503",
        ] {
            assert!(!is_file_decode_error(kept), "{kept}");
        }
    }

    /// agy's bare file-decode refusal, alone or behind `Agent execution
    /// error:`, is its bare refusal (a bare provider error the replay
    /// drops); prose quoting or explaining it, a code fence, or a permanent
    /// one never is.
    #[test]
    fn a_bare_file_decode_refusal_is_a_bare_refusal() {
        for bare in [
            DECODE,
            "  The provided file is malformed or corrupted and could not be decoded\n",
            "the provided file is malformed or corrupted and could not be decoded.",
            "Agent execution error: The provided file is malformed or corrupted and could not be decoded.",
            "Agent execution error: rpc error: code = InvalidArgument desc = \
             The provided file is malformed or corrupted and could not be decoded.",
        ] {
            assert_eq!(bare_refusal(bare), Some(bare.trim()), "{bare:?}");
            assert!(is_bare_provider_error(bare), "{bare:?}");
        }
        for prose in [
            "The error was: The provided file is malformed or corrupted and could not be decoded.",
            "The provided file is malformed or corrupted and could not be decoded. I'll convert it to PNG first.",
            "Gemini answers `The provided file is malformed or corrupted and could not be decoded` for a bad WebP.",
            "```\nThe provided file is malformed or corrupted and could not be decoded.\n```",
            "Agent execution error: see this:\n```\nThe provided file is malformed or corrupted and could not be decoded.\n```",
            "Agent execution error: 403 Forbidden: The provided file is malformed or corrupted and could not be decoded.",
            "Agent execution error: 429 Too Many Requests: The provided file is malformed or corrupted and could not be decoded.",
            "The provided file is malformed",
        ] {
            assert_eq!(bare_refusal(prose), None, "{prose:?}");
            if prose.starts_with(AGENT_EXECUTION_ERROR_SAID) && !prose.contains('\n') {
                assert_eq!(bare_execution_error(prose), Some(prose), "{prose:?}");
            } else {
                assert!(!is_bare_provider_error(prose), "{prose:?}");
            }
        }
        let long = format!("Agent execution error: {} {DECODE}", "x".repeat(BARE_REFUSAL_CAP));
        assert_eq!(bare_refusal(&long), None);
    }

    /// Antigravity's session that ends a turn on Google's file-decode
    /// refusal is poisoned on the first strike (the bad part stays in its
    /// history); any other harness's never is, and a permanent, limited or
    /// signed-out one never is.
    #[test]
    fn a_file_decode_refusal_poisons_only_antigravitys_session_on_the_first_strike() {
        let wrapped = "Antigravity ended the turn on a provider error: Agent execution error: \
                       The provided file is malformed or corrupted and could not be decoded.";
        // How a journal written before this fix records an
        // `Agent execution error: …`-wrapped one ([`agent_execution_error`]).
        let journaled = agent_execution_error(
            "Antigravity",
            "Agent execution error: The provided file is malformed or corrupted and could not be decoded.",
        );
        for error in [DECODE_ENDED, wrapped, journaled.as_str()] {
            assert!(is_poisoned_session_error_for(HarnessId::Antigravity, error), "{error}");
            assert!(is_poisoned_session_error(error), "{error}");
            assert!(is_first_strike_poisoned_error(HarnessId::Antigravity, error), "{error}");
            for other in [
                HarnessId::Grok,
                HarnessId::ClaudeCode,
                HarnessId::Codex,
                HarnessId::Pi,
                HarnessId::Muse,
                HarnessId::Mock,
            ] {
                assert!(!is_poisoned_session_error_for(other, error), "{other:?}: {error}");
                assert!(!is_first_strike_poisoned_error(other, error), "{other:?}: {error}");
            }
        }
        for kept in [
            "Antigravity ended the turn on a provider error: 403 Forbidden: \
             The provided file is malformed or corrupted and could not be decoded.",
            "Antigravity ended the turn on a provider error: 429 Too Many Requests: \
             The provided file is malformed or corrupted and could not be decoded.",
            "Antigravity ended the turn on a provider error: quota exceeded: \
             The provided file is malformed or corrupted and could not be decoded.",
        ] {
            assert!(!is_first_strike_poisoned_error(HarnessId::Antigravity, kept), "{kept}");
            assert!(!is_poisoned_session_error_for(HarnessId::Antigravity, kept), "{kept}");
        }
    }

    /// pill-router's refusal of a media part, as it answers it and as the
    /// harnesses wrap it.
    const MODALITY_REFUSED: &[&str] = &[
        r#"{"error":{"message":"model gpt-6.3-astra cannot take audio input on this route","type":"invalid_request_error","code":"unsupported_input_modality"}}"#,
        r#"API Error: 400 {"type":"error","error":{"type":"invalid_request_error","code":"unsupported_input_modality","message":"model gemini-4-neon cannot take audio input on this route"}}"#,
        r#"unexpected status 400 Bad Request: {"error":{"code":"unsupported_input_modality"}}"#,
        r#"unexpected status 400 Bad Request: {"error":{"code":"unsupported_input_modality"}}, url: http://127.0.0.1:4100/v1/responses"#,
        "UNSUPPORTED_INPUT_MODALITY",
        // The message alone, as Claude Code prints it and Pill words it.
        "model gpt-6.3-astra cannot take audio input on this route",
        "API Error: 400 model claude-opus-5-6 cannot take pdf input on this route",
        "The request was rejected as invalid. API Error: 400 model claude-opus-5-6 cannot take pdf input on this route",
        "API Error: 400 model m Cannot Take Video Input On This Route",
        "model m cannot take image input on this route",
        "model m cannot take file input on this route",
        "model m cannot take media input on this route",
        "model m cannot take file references on this route",
    ];

    /// The same code beside what a fresh session would meet too, or a wait
    /// or a sign-in gets past; and words that are not the code.
    const NO_MODALITY_REFUSAL: &[&str] = &[
        "429 Too Many Requests\n{\"code\":\"unsupported_input_modality\"}",
        "HTTP 429\n{\"code\":\"unsupported_input_modality\"}",
        "503 Service Unavailable\n{\"code\":\"unsupported_input_modality\"}",
        "HTTP 529: unsupported_input_modality",
        "401 Unauthorized: unsupported_input_modality",
        "HTTP 403: unsupported_input_modality",
        "413 Payload Too Large: unsupported_input_modality",
        "unsupported_input_modality: billing hard limit reached",
        "unsupported_input_modality: context_length_exceeded",
        "unsupported_input_modality: quota exceeded",
        "unsupported_input_modality\nYour refresh token has expired.",
        // The word the code holds still counts anywhere else.
        "unsupported_input_modality: unsupported model",
        "unsupported input modality",
        "model m cannot take text input on this route",
        "model m cannot take audio input",
        // The words alone beside what rules the code out.
        "429 Too Many Requests: model m cannot take pdf input on this route",
        "403 Forbidden: model m cannot take pdf input on this route",
        "model m cannot take pdf input on this route: quota exceeded",
        "",
    ];

    /// What else pill-router refuses with the same code: every noun of its
    /// `Uncarried` that is no media (`crates/proxy/src/media.rs`).
    const REFUSED_WITHOUT_MEDIA: &[&str] = &[
        "Responses-only tools",
        "Responses-only input items",
        "Responses-only input items and tools",
        "Anthropic-only tools",
        "Anthropic-only content parts",
        "Anthropic-only content parts and tools",
        "Chat-only tools",
        "Chat-only content parts",
        "Chat-only content parts and tools",
        "a stored prompt",
        "conversation state",
        "a stored prompt and conversation state",
    ];

    /// pill-router's refusal of a request's tools, items or stored state is
    /// no refused media, with the code or without it: a target off for now
    /// never costs a sound session.
    #[test]
    fn a_refusal_of_no_media_with_the_modality_code_poisons_nothing() {
        for what in REFUSED_WITHOUT_MEDIA {
            let message = format!("model gpt-6.3-astra cannot take {what} on this route");
            for error in [
                format!(r#"{{"error":{{"message":"{message}","type":"invalid_request_error","code":"unsupported_input_modality"}}}}"#),
                format!(r#"unexpected status 400 Bad Request: {{"error":{{"message":"{message}","code":"unsupported_input_modality"}}}}, url: http://127.0.0.1:4100/v1/responses"#),
                format!("API Error: 400 {message}"),
            ] {
                assert!(!is_unsupported_input_modality_error(&error), "{error}");
                for harness in [HarnessId::Codex, HarnessId::ClaudeCode, HarnessId::Antigravity, HarnessId::Opencode] {
                    assert!(!is_poisoned_session_error_for(harness, &error), "{harness:?}: {error}");
                    assert!(!is_first_strike_poisoned_error(harness, &error), "{harness:?}: {error}");
                }
            }
        }
    }

    /// pill-router's `400 input_modality_disabled` (the one target that can
    /// take the media is disabled, or paused by a $0 spend cap) retires no
    /// harness's session, on the first strike or the second, with its code,
    /// its message or both, in any harness's envelope: the session goes on
    /// once the target is back on.
    #[test]
    fn media_only_a_switched_off_target_can_take_poisons_nothing() {
        for kind in ["pdf", "audio", "video", "image", "file", "media"] {
            let message = format!(
                "model gpt-6.3-astra has no target switched on that can take {kind} input: one that can is disabled or paused by a $0 spend cap"
            );
            let body = format!(
                r#"{{"error":{{"message":"{message}","type":"invalid_request_error","code":"input_modality_disabled"}}}}"#
            );
            let code = r#"{"error":{"code":"input_modality_disabled"}}"#;
            for said in [message.as_str(), body.as_str(), code] {
                for error in [
                    said.to_owned(),
                    said.to_uppercase(),
                    format!("API Error: 400 {said}"),
                    format!("The request was rejected as invalid. API Error: 400 {said}"),
                    format!("unexpected status 400 Bad Request: {said}, url: http://127.0.0.1:4100/v1/responses"),
                    // Antigravity's, whose own words retire its session alone.
                    agent_execution_error("Antigravity", &format!("Agent execution error: {said}")),
                    agent_execution_error("Antigravity", &format!("Agent execution error: 400 INVALID_ARGUMENT: {said}")),
                    format!("Request contains an invalid argument. {said}"),
                    format!("Requested entity was not found. {said}"),
                    format!("{MEDIA_DECODE} {said}"),
                ] {
                    assert!(!is_unsupported_input_modality_error(&error), "{error}");
                    assert!(!is_poisoned_session_error(&error), "{error}");
                    assert!(!is_transient_mcp_init_error(&error), "{error}");
                    assert!(!is_stale_quota_replay_error(&error), "{error}");
                    for harness in HarnessId::ALL {
                        assert!(!is_poisoned_session_error_for(harness, &error), "{harness:?}: {error}");
                        assert!(!is_first_strike_poisoned_error(harness, &error), "{harness:?}: {error}");
                    }
                }
            }
        }
    }

    /// Both of pill-router's refusals of what a request holds, by code or by
    /// message alone, in any envelope; no other failure, a passing one
    /// among them.
    #[test]
    fn an_input_refusal_is_read_by_its_code_or_its_words() {
        for error in MODALITY_REFUSED {
            assert!(is_input_refused_error(error), "{error}");
        }
        for part in ["pdf input", "audio input", "Anthropic-only content parts"] {
            let message = format!(
                "model claude-media-5 has no target switched on that can take {part}: one that can is disabled or paused by a $0 spend cap"
            );
            for error in [
                format!("API Error: 400 {message}"),
                format!("The request was rejected as invalid. API Error: 400 {message}"),
                message.to_uppercase(),
                r#"{"error":{"code":"input_modality_disabled"}}"#.to_owned(),
            ] {
                assert!(is_input_refused_error(&error), "{error}");
            }
        }
        for error in [
            "API Error: 400 Request contains an invalid argument.",
            "API Error: 429 rate_limit_error",
            "API Error: 502 upstream returned an empty completion",
            "API Error: 401 invalid x-api-key",
            "no capacity for `claude-media-5` until 12:00: every tier is exhausted or ineligible",
            "",
        ] {
            assert!(!is_input_refused_error(error), "{error}");
        }
    }

    /// Refused over what is no media (tools, items, a stored state), or with
    /// a model whose name holds a retirement veto: the session is kept, and
    /// holds the prompt all the same.
    #[test]
    fn an_input_refusal_that_keeps_the_session_is_one_too() {
        for what in REFUSED_WITHOUT_MEDIA {
            let message = format!("model gpt-6.3-astra cannot take {what} on this route");
            for error in [
                message.clone(),
                format!("API Error: 400 {message}"),
                format!("The request was rejected as invalid. API Error: 400 {message}"),
                format!(r#"{{"error":{{"message":"{message}","type":"invalid_request_error","code":"unsupported_input_modality"}}}}"#),
                format!(r#"API Error: 400 {{"error": {{"code": "unsupported_input_modality", "message": "{message}"}}}}"#),
            ] {
                assert!(is_input_refused_error(&error), "{error}");
                assert!(!is_unsupported_input_modality_error(&error), "{error}");
            }
        }
        for model in ["safety-model", "credit-disabled-1", "quota-model", "gpt-429"] {
            for error in [
                format!("API Error: 400 model {model} cannot take pdf input on this route"),
                format!("API Error: 400 model {model} has no target switched on that can take pdf input: one that can is disabled or paused by a $0 spend cap"),
            ] {
                assert!(is_input_refused_error(&error), "{error}");
            }
        }
        assert!(!is_unsupported_input_modality_error("model safety-model cannot take pdf input on this route"));
    }

    /// Another failure that only quotes the refusal is none: its prompt is
    /// sent again. The refusal's own JSON code is one whatever passing
    /// status stands beside it, as the hub reads it.
    #[test]
    fn a_limit_or_a_sign_in_that_quotes_an_input_refusal_is_none() {
        for refusal in [
            "model m cannot take pdf input on this route",
            "model m cannot take conversation state on this route",
            "model m has no target switched on that can take pdf input: one that can is disabled or paused by a $0 spend cap",
            "input_modality_disabled",
            "unsupported_input_modality",
        ] {
            assert!(is_input_refused_error(refusal), "{refusal}");
            for error in [
                format!("API Error: 429 {refusal}"),
                format!("API Error: 529 {refusal}"),
                format!("API Error: 503 {refusal}"),
                format!("API Error: 502 {refusal}"),
                format!("API Error: 401 {refusal}"),
                format!("403 Forbidden: {refusal}"),
                format!("Claude rate limit reached — try again after it resets. {refusal}"),
                format!("Claude is overloaded right now — try again shortly. {refusal}"),
                format!("Claude usage limit reached — try again after the limit resets. The last reply said: {refusal}"),
                format!("Authentication failed — sign in to Claude again. {refusal}"),
                format!("{refusal}\nOAuth token has expired. Please run /login"),
                format!("{refusal}: quota exceeded"),
            ] {
                assert!(!is_input_refused_error(&error), "{error}");
            }
        }
        for prose in [
            "The pool cannot take more work: it is full. Nothing runs on this route",
            "cannot take pdf input\non this route",
            "model m cannot take audio input",
            "unsupported input modality",
        ] {
            assert!(!is_input_refused_error(prose), "{prose}");
        }
        for code in ["input_modality_disabled", "unsupported_input_modality"] {
            for error in [
                format!("429 Too Many Requests\n{{\"code\":\"{code}\"}}"),
                format!(r#"stream failed: "{{\"error\": {{\"code\": \"{code}\"}}}}""#),
            ] {
                assert!(is_input_refused_error(&error), "{error}");
            }
        }
    }

    /// A refused media part poisons any harness's session on the first
    /// strike, though its code holds the permanent word `unsupported`; a
    /// permanent, limited or signed-out error naming it does neither.
    #[test]
    fn an_unsupported_modality_poisons_any_harnesss_session_on_the_first_strike() {
        let harnesses = [
            HarnessId::Antigravity,
            HarnessId::ClaudeCode,
            HarnessId::Codex,
            HarnessId::Grok,
            HarnessId::Pi,
            HarnessId::Opencode,
            HarnessId::Muse,
            HarnessId::Mock,
        ];
        assert!(is_permanent_refusal(UNSUPPORTED_INPUT_MODALITY_CODE), "why the code is taken out first");
        for error in MODALITY_REFUSED {
            assert!(is_unsupported_input_modality_error(error), "{error}");
            assert!(is_poisoned_session_error(error), "{error}");
            for harness in harnesses {
                assert!(is_poisoned_session_error_for(harness, error), "{harness:?}: {error}");
                assert!(is_first_strike_poisoned_error(harness, error), "{harness:?}: {error}");
            }
        }
        for error in NO_MODALITY_REFUSAL {
            assert!(!is_unsupported_input_modality_error(error), "{error}");
            for harness in harnesses {
                assert!(!is_poisoned_session_error_for(harness, error), "{harness:?}: {error}");
                assert!(!is_first_strike_poisoned_error(harness, error), "{harness:?}: {error}");
            }
        }
        // A refused history still poisons them all, on the second strike.
        let history = "No tool output found for function call call_abc.";
        for harness in harnesses {
            assert!(is_poisoned_session_error_for(harness, history), "{harness:?}");
            assert!(!is_first_strike_poisoned_error(harness, history), "{harness:?}");
        }
    }

    /// Google's other file-decode wording, as agy streams it after its own
    /// `read_file` or `view_file` opened an image.
    const MEDIA_DECODE: &str = "Unable to process input: the file or media data is empty, corrupted, or malformed.";

    /// The `Done.error` the ACP harness gives a turn agy ended on it.
    const MEDIA_DECODE_ENDED: &str = "Antigravity ended the turn on a provider error: \
                                      Unable to process input: the file or media data is empty, corrupted, or malformed.";

    /// Both wordings are file-decode phrases, lowercase, the first one
    /// kept as it was.
    #[test]
    fn the_file_decode_phrases_are_both_of_googles_wordings() {
        assert_eq!(FILE_DECODE_PHRASES, &[FILE_DECODE_SAID, MEDIA_DECODE_SAID]);
        assert_eq!(FILE_DECODE_SAID, "the provided file is malformed or corrupted and could not be decoded");
        for said in FILE_DECODE_PHRASES {
            assert_eq!(*said, said.to_lowercase());
            assert!(!is_permanent_refusal(said), "{said}");
            assert!(!LIMIT_SAID.iter().any(|limit| said.contains(limit)), "{said}");
            assert!(!SIGNIN_SAID.iter().any(|signin| said.contains(signin)), "{said}");
        }
    }

    /// Google's media-decode wording reads as a file-decode refusal in any
    /// case, with or without its full stop, behind agy's wrapper or the
    /// harness's, and beside the first wording; anything permanent, a limit
    /// or a lapsed sign-in beside it keeps it out.
    #[test]
    fn only_a_passing_media_decode_refusal_reads_as_one() {
        assert_eq!(MEDIA_DECODE_SAID, MEDIA_DECODE_SAID.to_lowercase());
        for passing in [
            MEDIA_DECODE,
            "unable to process input: the file or media data is empty, corrupted, or malformed",
            "UNABLE TO PROCESS INPUT: THE FILE OR MEDIA DATA IS EMPTY, CORRUPTED, OR MALFORMED.",
            "Unable To Process Input: The File Or Media Data Is Empty, Corrupted, Or Malformed.",
            MEDIA_DECODE_ENDED,
            "Antigravity ended the turn on a provider error: Agent execution error: \
             Unable to process input: the file or media data is empty, corrupted, or malformed.",
            "400 INVALID_ARGUMENT: Unable to process input: the file or media data is empty, corrupted, or malformed.",
            "Unable to process input: the file or media data is empty, corrupted, or malformed. \
             The provided file is malformed or corrupted and could not be decoded.",
        ] {
            assert!(is_file_decode_error(passing), "{passing}");
            assert!(!is_entity_not_found_error(passing), "its own kind: {passing}");
            assert!(!is_invalid_argument_error(passing), "its own kind: {passing}");
        }
        for kept in [
            "Unable to process input",
            "the file or media data is empty, corrupted, or malformed",
            "Unable to process input image. Please retry.",
            "403 Forbidden: Unable to process input: the file or media data is empty, corrupted, or malformed.",
            "413 Payload Too Large: Unable to process input: the file or media data is empty, corrupted, or malformed.",
            "API key not valid: Unable to process input: the file or media data is empty, corrupted, or malformed.",
            "429 Too Many Requests: Unable to process input: the file or media data is empty, corrupted, or malformed.",
            "RESOURCE_EXHAUSTED: Unable to process input: the file or media data is empty, corrupted, or malformed.",
            "quota exceeded: Unable to process input: the file or media data is empty, corrupted, or malformed.",
            "oauth token has expired: Unable to process input: the file or media data is empty, corrupted, or malformed.",
            "unsupported MIME type: Unable to process input: the file or media data is empty, corrupted, or malformed.",
            "Unable to process input: the file or media data is empty, corrupted, or malformed. Try again later.",
            "Unable to process input: the file or media data is empty, corrupted, or malformed503",
            // A permanent word beside the other wording keeps both out.
            "403 Forbidden: Unable to process input: the file or media data is empty, corrupted, or malformed. \
             The provided file is malformed or corrupted and could not be decoded.",
        ] {
            assert!(!is_file_decode_error(kept), "{kept}");
        }
    }

    /// agy's bare media-decode refusal, alone (maybe behind its warning
    /// sign) or behind `Agent execution error:`, is its bare refusal (a
    /// bare provider error the replay drops); prose quoting or explaining
    /// it, a code fence, or a permanent one never is.
    #[test]
    fn a_bare_media_decode_refusal_is_a_bare_refusal() {
        for bare in [
            MEDIA_DECODE,
            "  Unable to process input: the file or media data is empty, corrupted, or malformed\n",
            "unable to process input: the file or media data is empty, corrupted, or malformed.",
            "UNABLE TO PROCESS INPUT: THE FILE OR MEDIA DATA IS EMPTY, CORRUPTED, OR MALFORMED",
            "\u{26a0} Unable to process input: the file or media data is empty, corrupted, or malformed.",
            "\u{26a0}\u{fe0f} Unable to process input: the file or media data is empty, corrupted, or malformed.",
            "Agent execution error: Unable to process input: the file or media data is empty, corrupted, or malformed.",
            "Agent execution error: rpc error: code = InvalidArgument desc = \
             Unable to process input: the file or media data is empty, corrupted, or malformed.",
        ] {
            assert_eq!(bare_refusal(bare), Some(bare.trim()), "{bare:?}");
            assert!(is_bare_provider_error(bare), "{bare:?}");
        }
        for prose in [
            "The error was: Unable to process input: the file or media data is empty, corrupted, or malformed.",
            "Unable to process input: the file or media data is empty, corrupted, or malformed. I'll convert it to PNG first.",
            "Gemini answers `Unable to process input: the file or media data is empty, corrupted, or malformed` for a bad WebP.",
            "```\nUnable to process input: the file or media data is empty, corrupted, or malformed.\n```",
            "Agent execution error: see this:\n```\nUnable to process input: the file or media data is empty, corrupted, or malformed.\n```",
            "Agent execution error: 403 Forbidden: Unable to process input: the file or media data is empty, corrupted, or malformed.",
            "Agent execution error: 429 Too Many Requests: Unable to process input: the file or media data is empty, corrupted, or malformed.",
            "Unable to process input",
        ] {
            assert_eq!(bare_refusal(prose), None, "{prose:?}");
            if prose.starts_with(AGENT_EXECUTION_ERROR_SAID) && !prose.contains('\n') {
                assert_eq!(bare_execution_error(prose), Some(prose), "{prose:?}");
            } else {
                assert!(!is_bare_provider_error(prose), "{prose:?}");
            }
        }
        let long = format!("Agent execution error: {} {MEDIA_DECODE}", "x".repeat(BARE_REFUSAL_CAP));
        assert_eq!(bare_refusal(&long), None);
    }

    /// Antigravity's session that ends a turn on Google's media-decode
    /// refusal is poisoned on the first strike; any other harness's never
    /// is, and a permanent, limited or signed-out one never is.
    #[test]
    fn a_media_decode_refusal_poisons_only_antigravitys_session_on_the_first_strike() {
        let wrapped = "Antigravity ended the turn on a provider error: Agent execution error: \
                       Unable to process input: the file or media data is empty, corrupted, or malformed.";
        let journaled = agent_execution_error(
            "Antigravity",
            "Agent execution error: Unable to process input: the file or media data is empty, corrupted, or malformed.",
        );
        for error in [MEDIA_DECODE_ENDED, wrapped, journaled.as_str()] {
            assert!(is_poisoned_session_error_for(HarnessId::Antigravity, error), "{error}");
            assert!(is_poisoned_session_error(error), "{error}");
            assert!(is_first_strike_poisoned_error(HarnessId::Antigravity, error), "{error}");
            for other in [
                HarnessId::Grok,
                HarnessId::ClaudeCode,
                HarnessId::Codex,
                HarnessId::Pi,
                HarnessId::Muse,
                HarnessId::Mock,
            ] {
                assert!(!is_poisoned_session_error_for(other, error), "{other:?}: {error}");
                assert!(!is_first_strike_poisoned_error(other, error), "{other:?}: {error}");
            }
        }
        for kept in [
            "Antigravity ended the turn on a provider error: 403 Forbidden: \
             Unable to process input: the file or media data is empty, corrupted, or malformed.",
            "Antigravity ended the turn on a provider error: 429 Too Many Requests: \
             Unable to process input: the file or media data is empty, corrupted, or malformed.",
            "Antigravity ended the turn on a provider error: quota exceeded: \
             Unable to process input: the file or media data is empty, corrupted, or malformed.",
            "Antigravity ended the turn on a provider error: oauth token has expired: \
             Unable to process input: the file or media data is empty, corrupted, or malformed.",
        ] {
            assert!(!is_first_strike_poisoned_error(HarnessId::Antigravity, kept), "{kept}");
            assert!(!is_poisoned_session_error_for(HarnessId::Antigravity, kept), "{kept}");
        }
    }

    /// A number that places a part of the request (Gemini's `position N`,
    /// an `index N`, `contents[N]`, `[N]`) is never read as a status, so a
    /// refusal at part 404 still retires its session. A bracketed status
    /// still is one.
    #[test]
    fn a_place_in_the_request_is_not_a_status() {
        for place in [
            "position 404", "Position 401.", "index 413", "contents[404]", "parts_[403]", "at [401]",
        ] {
            let code = &place.chars().filter(char::is_ascii_digit).collect::<String>();
            assert!(!names_status_code(&place.to_lowercase(), code), "{place}");
        }
        for status in ["[403 Forbidden]", "(401)", "HTTP 404", "status=413"] {
            let code = &status.chars().filter(char::is_ascii_digit).collect::<String>();
            assert!(names_status_code(status, code), "{status}");
        }
        assert!(is_poisoned_session_error(
            "Function call is missing a thought_signature in functionCall parts. This is required for tools to work correctly, and missing thought_signature may lead to degraded model performance. Additional data, function call `default_api:bash` , position 404."
        ));
    }

    /// Antigravity's own words for an MCP server whose transport cut out
    /// as it started, as seen live, with the server's name and port made up.
    const MCP_EOF: &str = "The MCP server 'acme-logs' failed to initialize: calling \"initialize\": sending \"initialize\": rejected by transport: Post \"http://127.0.0.1:40999/mcp/acme-logs\": EOF. Fix the MCP server, or remove it from your configuration and start a new session, to continue.";
    const MCP_RESET: &str = "The MCP server 'acme-logs' failed to initialize: calling \"initialize\": sending \"initialize\": rejected by transport: Post \"http://127.0.0.1:40999/mcp/acme-logs\": read tcp 127.0.0.1:52114->127.0.0.1:40999: read: connection reset by peer. Fix the MCP server, or remove it from your configuration and start a new session, to continue.";

    /// B97: an MCP server that failed to start for a passing reason, in
    /// whatever words carry it, reads as one.
    #[test]
    fn a_passing_mcp_init_failure_reads_as_one() {
        let mcp = |cause: &str| {
            format!("The MCP server 'docs' failed to initialize: calling \"initialize\": {cause}. Fix the MCP server, or remove it from your configuration and start a new session, to continue.")
        };
        for passing in [
            MCP_EOF.to_owned(),
            MCP_RESET.to_owned(),
            MCP_EOF.to_uppercase(),
            format!("Antigravity ended the turn on a provider error: {MCP_EOF}"),
            format!("Agent execution error: {MCP_RESET}"),
            "MCP load failed for docs: dial tcp 127.0.0.1:7001: connect: connection refused".into(),
            "mcp load failed for docs: read: EOF".into(),
            mcp("sending \"initialize\": Post \"http://localhost:7001/mcp\": EOF"),
            mcp("read: EOF"),
            mcp("Post \"http://localhost:7001/mcp\": EOF, retrying"),
            mcp("unexpected EOF"),
            mcp("dial tcp [::1]:7001: connect: connection refused"),
            mcp("connect ECONNREFUSED 127.0.0.1:7001"),
            mcp("read ECONNRESET"),
            mcp("write: broken pipe"),
            mcp("write EPIPE"),
            mcp("socket hang up"),
            mcp("the connection closed before a response"),
            mcp("context deadline exceeded"),
            mcp("DEADLINE_EXCEEDED"),
            mcp("Client.Timeout exceeded: request timed out"),
            mcp("dial tcp 10.0.0.2:443: i/o timeout"),
            mcp("net/http: TLS handshake timeout"),
            mcp("pipe: too many open files"),
            mcp("spawn EMFILE"),
            mcp("HTTP 502 Bad Gateway"),
            mcp("503 Service Unavailable"),
            mcp("status 504"),
            mcp("(500)"),
            mcp("{\"error\":{\"type\":\"server_error\"}}"),
        ] {
            assert!(is_transient_mcp_init_error(&passing), "{passing}");
            assert!(!is_invalid_argument_error(&passing), "{passing}");
        }
    }

    /// B97: an MCP server that is not there, cannot be read or refuses the
    /// sign-in fails to start the same way every time: never passing. Nor
    /// is anything that is not an MCP server failing to start, or one that
    /// names no passing cause.
    #[test]
    fn a_permanent_or_unrelated_failure_is_no_passing_mcp_init_failure() {
        let mcp = |cause: &str| {
            format!("The MCP server 'docs' failed to initialize: {cause}. Fix the MCP server, or remove it from your configuration and start a new session, to continue.")
        };
        for other in [
            String::new(),
            // Permanent, however the transport also failed.
            mcp("Post \"http://localhost:7001/mcp\": 401 Unauthorized"),
            mcp("Post \"http://localhost:7001/mcp\": HTTP 401: EOF"),
            mcp("Post \"http://localhost:7001/mcp\": 403 Forbidden"),
            mcp("Post \"http://localhost:7001/mcp\": 404 page not found"),
            mcp("Post \"http://localhost:7001/mcp\": (404): EOF"),
            mcp("exec: \"docs-mcp\": executable file not found in $PATH"),
            mcp("fork/exec /opt/docs/mcp: no such file or directory"),
            mcp("sh: docs-mcp: command not found"),
            mcp("spawn docs-mcp ENOENT"),
            mcp("invalid config: unknown transport \"htp\": EOF"),
            mcp("invalid URL \"htp//x\": unexpected EOF"),
            mcp("malformed JSON-RPC response: unexpected EOF"),
            mcp("parse error: unexpected EOF"),
            mcp("missing required argument --token: EOF"),
            mcp("missing env DOCS_TOKEN: connection refused"),
            mcp("permission denied: connection refused"),
            mcp("the API key is invalid: EOF"),
            mcp("the server is disabled: connection reset"),
            // An MCP server failing to start for no passing reason.
            mcp("the server said no"),
            mcp("calling \"initialize\": EOF_MARKER"),
            mcp("read: eofs"),
            mcp("port 5023 is taken"),
            // No MCP server failing to start at all.
            "Post \"https://cloudcode-pa.googleapis.com/v1internal\": EOF".into(),
            "stream error: unexpected EOF".into(),
            "read tcp 127.0.0.1:1->127.0.0.1:2: read: connection reset by peer".into(),
            "Request contains an invalid argument.".into(),
            "the MCP server is up: connection refused earlier, now fine".into(),
            "failed to initialize the cache: EOF".into(),
            // An MCP server's words after another headline.
            format!("Claude stopped: the model returned an error.\n{}", mcp("connection refused")),
        ] {
            assert!(!is_transient_mcp_init_error(&other), "{other}");
        }
    }

    /// Go's bare `: EOF` counts only as a word of its own.
    #[test]
    fn a_bare_eof_counts_only_as_a_word_of_its_own() {
        for said in [": eof", "post \"x\": eof", "x: eof.", "x: eof, then", "x: eof\nmore", "x: eof\"", "read: eof)"] {
            assert!(names_bare_eof(said), "{said}");
        }
        for said in ["", "eof", "unexpected eof", "x:eof", "x: eof_marker", "x: eofs", "x: eof1", "x: eofx: eofy"] {
            assert!(!names_bare_eof(said), "{said}");
        }
        assert!(names_bare_eof("x: eofx: eof"), "a later one of its own still counts");
    }

    /// Review 1, M1: `: EOF` ends it, or only punctuation, a bracket, a
    /// quote, a line break or spaces with no word after them follow it:
    /// serde's `: EOF while parsing …` (a file cut short) is no bare EOF.
    #[test]
    fn a_bare_eof_has_no_words_going_on_after_it() {
        for said in [
            ": eof",
            ": eof.",
            ": eof, then",
            ": eof\"",
            ": eof)",
            ": eof\n",
            ": eof\r\n",
            ": eof (closed)",
            ": eof; retrying",
            ": eof   ",
        ] {
            assert!(names_bare_eof(said), "{said:?}");
        }
        for said in [
            ": eof while parsing a value at line 1 column 0",
            "error: eof while parsing a list",
            ": eof-marker",
            ": eof\tthen",
            ": eof retrying",
        ] {
            assert!(!names_bare_eof(said), "{said:?}");
        }
        let serde = "The MCP server 'docs' failed to initialize: reading its config: EOF while parsing a value at line 1 column 0. Fix the MCP server, or remove it from your configuration and start a new session, to continue.";
        assert!(!is_transient_mcp_init_error(serde));
    }

    /// Review 1, P2-2: what a user named the server, and its address,
    /// never decide the cause: names and addresses holding a permanent word
    /// stay passing on a passing cause, and ones holding a passing word stay
    /// permanent on a permanent one.
    #[test]
    fn a_server_name_or_address_is_never_read_as_a_cause() {
        const FIX_IT: &str = ". Fix the MCP server, or remove it from your configuration and start a new session, to continue.";
        for name in ["payments", "billing", "safety-check", "credit-api", "foo-disabled"] {
            for cause in [
                "EOF",
                "read tcp 127.0.0.1:52114->127.0.0.1:7001: read: connection reset by peer",
            ] {
                let quoted = format!("The MCP server '{name}' failed to initialize: calling \"initialize\": sending \"initialize\": rejected by transport: Post \"http://127.0.0.1:7001/mcp/{name}?api_key=secret\": {cause}{FIX_IT}");
                assert!(is_transient_mcp_init_error(&quoted), "{quoted}");
                let unquoted = format!("The MCP server '{name}' failed to initialize: Get https://mcp.example.com/payments/{name}?api_key=secret: {cause}{FIX_IT}");
                assert!(is_transient_mcp_init_error(&unquoted), "{unquoted}");
            }
            let raw = format!("Agent execution error: MCP load failed for {name}: Post \"wss://mcp.example.com/{name}\": EOF");
            assert!(is_transient_mcp_init_error(&raw), "{raw}");
        }
        for name in ["codepipeline", "emfile-srv", "server_error-relay"] {
            for said in [
                format!("The MCP server '{name}' failed to initialize: the server said no{FIX_IT}"),
                format!("The MCP server '{name}' failed to initialize: Post \"http://127.0.0.1:7001/{name}/econnreset\": the server said no{FIX_IT}"),
                format!("MCP load failed for {name}: the server said no"),
            ] {
                assert!(!is_transient_mcp_init_error(&said), "{said}");
            }
        }
        // A permanent cause stays permanent wherever the address is.
        let unauthorized = format!("The MCP server 'docs' failed to initialize: Post \"https://mcp.example.com/docs\": 401 Unauthorized{FIX_IT}");
        assert!(!is_transient_mcp_init_error(&unauthorized));
    }

    #[test]
    fn names_and_addresses_are_blanked_and_what_follows_them_kept() {
        assert_eq!(
            mask_mcp_names("the mcp server 'pay-ments' failed to initialize: post \"http://127.0.0.1:7001/mcp/pay?api_key=x\": eof."),
            "the mcp server '_' failed to initialize: post \"_\": eof."
        );
        assert_eq!(
            mask_mcp_names("mcp load failed for billing: get https://x.example.com/a?b=c: connection refused"),
            "mcp load failed for _: get _: connection refused"
        );
        assert_eq!(mask_mcp_names("dial ws://h:1/x)"), "dial _)");
        assert_eq!(mask_mcp_names("see <wss://h/x> now"), "see <_> now");
        assert_eq!(mask_mcp_names("at 'https://h/x' then"), "at '_' then");
        // Not a name agy wrote, nor an address: left as it was.
        for kept in [
            "the mcp server 'docs' is up",
            "the mcp server '' failed to initialize",
            "ftp://h/x: eof",
            "no address here: eof",
            "naïve://x",
        ] {
            assert_eq!(mask_mcp_names(kept), kept);
        }
        // A quote never closed: up to where an unquoted one would end.
        assert_eq!(mask_mcp_names("post \"http://h/x: eof"), "post \"_: eof");
    }

    /// The hub's MCP lists (`pill/crates/hub/src/runner/retry.rs`,
    /// `MCP_INIT_PERMANENT` and `MCP_INIT_TRANSIENT`), every one, in its
    /// order: a change there must change these too.
    #[test]
    fn the_mcp_init_words_match_the_hubs() {
        const HUB_MCP_PERMANENT: &[&str] = &[
            "executable file not found", "no such file or directory", "command not found", "enoent",
            "invalid config", "invalid url", "malformed", "parse error", "missing required",
            "missing env",
            "this integration is signed out", "sign-in expired", "not this thread's to use",
            "not given to this thread's turn", "does not run at this place", "machine is offline",
            "cannot hold a server", "update that machine's pill.dev", "rejected this token",
            "asked for something pill does not give it", "elicitation is answered by the owner",
        ];
        const HUB_MCP_TRANSIENT: &[&str] = &[
            "unexpected eof", "connection reset", "econnreset", "connection refused", "econnrefused",
            "connection closed", "connection aborted", "econnaborted", "broken pipe", "epipe",
            "socket hang up", "premature close", "deadline exceeded", "deadline_exceeded",
            "timed out", "etimedout", "i/o timeout", "tls handshake timeout", "too many open files",
            "emfile", "bad gateway", "service unavailable", "gateway timeout", "gateway time-out",
            "server_error", "session ended before it answered", "context canceled", "context cancelled",
            "rejected by transport", "client connection lost",
            "the hub cannot be reached now", "this mcp server took too long to answer",
            "this mcp server's machine is busy", "this mcp server's session ended",
            "this mcp server gave no answer", "too many mcp calls are under way",
            "this hosted mcp server could not be reached", "this mcp server's machine went away",
            "the hub could not check this call just now", "this integration's profile is being signed out",
        ];
        assert_eq!(MCP_INIT_PERMANENT, HUB_MCP_PERMANENT);
        assert_eq!(MCP_INIT_TRANSIENT, HUB_MCP_TRANSIENT);
        assert_eq!(MCP_INIT_TRANSIENT[30..], *MCP_INIT_PILL_PROXY_SAID);
        assert_eq!(MCP_INIT_TRANSIENT_STATUSES, ["500", "502", "503", "504"]);
        let wrapped = |said: &str| format!("The MCP server 'docs' failed to initialize: {said}: EOF");
        assert!(is_transient_mcp_init_error(&wrapped("rejected by transport")));
        for said in INVALID_ARGUMENT_PERMANENT.iter().chain(HUB_MCP_PERMANENT) {
            assert!(!is_transient_mcp_init_error(&wrapped(said)), "{said}");
            assert!(!is_transient_mcp_init_error(&wrapped(&said.to_uppercase())), "{said}");
        }
        for said in HUB_MCP_TRANSIENT {
            let error = format!("The MCP server 'docs' failed to initialize: {said}");
            assert!(is_transient_mcp_init_error(&error), "{said}");
        }
    }

    /// Pill's own MCP proxy refusing a server for good, as Antigravity says
    /// it (the first is `run-cloud`'s live failure, 2026-12-27): permanent,
    /// though the client's `connection closed:` is around it, so the engine
    /// leaves the server out at once. Its connection cut, or a gateway in
    /// front of it down, still passes.
    #[test]
    fn pills_own_mcp_proxy_refusing_for_good_is_a_permanent_failure() {
        const FIX_IT: &str = "Fix the MCP server, or remove it from your configuration and start a new session, to continue.";
        let error = |cause: &str| format!("The MCP server 'run-cloud' failed to initialize: connection closed: calling \"initialize\": {cause}. {FIX_IT}");
        for said in [
            "this integration is signed out, or its sign-in expired: the owner signs in again in Settings, Integrations",
            "this MCP server is not this thread's to use here",
            "this MCP server is not given to this thread's turn",
            "this thread does not run at this place",
            "this MCP server's machine is offline, or runs a pill.dev without the hub's MCP servers",
            "this MCP server runs only held in its machine's own sandbox, and its machine runs Windows, where Pill cannot hold a server in one",
            "this MCP server's machine runs a pill.dev from before integrations' own home folders: update that machine's pill.dev, then retry",
            "Flighty rejected this token \u{2014} reconnect in Settings \u{2192} Integrations \u{2192} Flighty to refresh it.",
            "this hosted MCP server asked for something Pill does not give it, so the call was stopped",
            "a hosted MCP server's elicitation is answered by the owner in Inbox, never by the harness",
        ] {
            assert!(!is_transient_mcp_init_error(&error(said)), "{said}");
            let turn = format!("Antigravity ended the turn on a provider error: {}", error(said));
            assert_eq!(mcp_init_failure_in_error(&turn), Some(McpInitFailure { server: "run-cloud".into(), transient: false }), "{said}");
        }
        for said in ["upstream closed", "502", "502 Bad Gateway", "this hosted MCP server could not be reached, or answered with an error: try again shortly"] {
            assert!(is_transient_mcp_init_error(&error(said)), "{said}");
        }
    }

    /// The live failure of `0.1.1-redpill.50`'s hub restart, and every other
    /// passing word of Pill's own MCP proxy: passing, unless something
    /// permanent is beside it; a server merely named so is not.
    #[test]
    fn pills_own_mcp_proxy_away_is_a_passing_failure() {
        const FIX_IT: &str = "Fix the MCP server, or remove it from your configuration and start a new session, to continue.";
        let no_hub = format!("Antigravity ended the turn on a provider error: The MCP server 'better-stack' failed to initialize: calling \"initialize\": the hub cannot be reached now, or does not carry MCP servers: try again shortly. {FIX_IT}");
        assert!(is_transient_mcp_init_error(&no_hub));
        assert_eq!(mcp_init_failure_in_error(&no_hub), Some(McpInitFailure { server: "better-stack".into(), transient: true }));
        assert!(!is_session_mcp_init_error(&no_hub), "no proof of a broken session");
        // As pill-node's and pill-hub's `mcp_proxy` say them.
        for said in [
            "this MCP server took too long to answer",
            "this MCP server's machine is busy: try again shortly",
            "this MCP server's session ended",
            "this MCP server's session ended and was never opened: start it again",
            "this MCP server's session ended and could not be opened again",
            "this MCP server gave no answer",
            "too many MCP calls are under way: try again shortly",
            "this hosted MCP server could not be reached, or answered with an error: try again shortly",
            "this MCP server's machine went away before it answered",
            "the hub could not check this call just now: try again",
            "this integration's profile is being signed out: try again shortly",
        ] {
            let error = |cause: &str| format!("The MCP server 'docs' failed to initialize: calling \"initialize\": {cause}. {FIX_IT}");
            assert!(is_transient_mcp_init_error(&error(said)), "{said}");
            assert!(!is_session_mcp_init_error(&error(said)), "{said}");
            for permanent in ["401 Unauthorized", "invalid config", "permission denied"] {
                assert!(!is_transient_mcp_init_error(&error(&format!("{said}: {permanent}"))), "{said}: {permanent}");
            }
            assert!(!is_transient_mcp_init_error(&error(&format!("{said}: the prompt is too long"))), "{said}");
            // The client's own `connection closed:` around it is no cause
            // besides it, in either order the client writes it.
            for wrapped in [
                error(&format!("connection closed: {said}")),
                format!("The MCP server 'docs' failed to initialize: connection closed: calling \"initialize\": {said}. {FIX_IT}"),
                format!("MCP load failed for docs: connection closed: {said}"),
            ] {
                assert!(is_transient_mcp_init_error(&wrapped), "{wrapped}");
                assert!(!is_session_mcp_init_error(&wrapped), "{wrapped}");
            }
            // Beside a cause of the server's own, it counts as that did.
            for own in ["connection reset by peer: ", "connection closed: EOF: ", "connection closed: broken pipe; "] {
                assert!(is_session_mcp_init_error(&error(&format!("{own}{said}"))), "{own}{said}");
            }
            assert!(is_session_mcp_init_error(&error(&format!("{said}: connection closed"))), "{said}");
        }
        assert!(is_session_mcp_init_error("MCP load failed for docs: calling \"initialize\": this MCP server's session ended before it answered"));
        assert!(is_session_mcp_init_error("MCP load failed for docs: calling \"initialize\": connection closed: EOF"), "a closed connection alone counts");
        // The hub's words for a machine offline for good are no passing one.
        assert!(!is_transient_mcp_init_error("MCP load failed for docs: calling \"initialize\": this MCP server's machine is offline, or runs a pill.dev without the hub's MCP servers"));
        for named in MCP_INIT_PILL_PROXY_SAID {
            let error = format!("The MCP server '{}' failed to initialize: the server said no. {FIX_IT}", named.replace('\'', ""));
            assert!(!is_transient_mcp_init_error(&error), "{error}");
        }
        assert!(!is_transient_mcp_init_error("the hub cannot be reached now"), "no MCP server's failure");
    }

    /// agy's live reply for a gateway's `502`, after tool calls: CRLF
    /// headers, the whole said twice.
    const STREAM_502: &str = "Agent execution error: iterateResponseStream: invalid stream chunk: HTTP/1.0 502 Bad Gateway\r\nServer: BaseHTTP/0.6 Python/3.14.8\r\nDate: Thu, 24 Dec 2026 07:14:47 GMT\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: 20: iterateResponseStream: invalid stream chunk: HTTP/1.0 502 Bad Gateway\r\nServer: BaseHTTP/0.6 Python/3.14.8\r\nDate: Thu, 24 Dec 2026 07:14:47 GMT\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: 20";

    #[test]
    fn a_reply_stream_answered_with_a_passing_status_is_a_bare_provider_error() {
        const HEAD: &str = "Agent execution error: iterateResponseStream: invalid stream chunk:";
        let mut bare = vec![
            STREAM_502.to_owned(),
            STREAM_502.replace("\r\n", "\n"),
            format!("\n{STREAM_502}\r\n"),
            format!("\u{26a0}\u{fe0f} {STREAM_502}"),
            STREAM_502.to_lowercase(),
            format!("{HEAD} HTTP/1.0 502 Bad Gateway\r\nServer: BaseHTTP/0.6 Python/3.14.8\r\nContent-Length: 20"),
            format!("{HEAD} HTTP/1.1 502 Bad Gateway"),
            format!("{HEAD} HTTP/1.1 502 Bad Gateway: iterateResponseStream: invalid stream chunk: HTTP/1.1 502 Bad Gateway"),
            format!("{HEAD} HTTP/2 503\nretry-after: 30\nx-request-id: r1\ncf-ray: 1-DXB"),
            format!("{HEAD} HTTP/1.1 504 Gateway Time-out\nVia: 1.1 edge"),
            format!("{HEAD} HTTP/2.0 502 Bad Gateway"),
            format!("{HEAD} HTTP/1.1 504 GATEWAY_TIMEOUT\nServer: x"),
            format!("{HEAD} HTTP/1.1 529 <none>\nServer: x"),
        ];
        // Headers a gateway, a proxy or a provider's edge adds.
        for header in [
            "RateLimit: limit=10, remaining=0, reset=30",
            "RateLimit-Limit: 10",
            "RateLimit-Policy: 10;w=60",
            "Proxy-Status: edge; error=connection_timeout",
            "Link: <https://status.example.com>; rel=\"help\"",
            "anthropic-ratelimit-requests-remaining: 0",
            "anthropic-organization-id: o1",
        ] {
            bare.push(format!("{HEAD} HTTP/1.1 429 Too Many Requests\r\n{header}\r\nContent-Length: 20"));
        }
        for code in REQUEST_FAILED_STATUSES {
            bare.push(STREAM_502.replace("502 Bad Gateway", &format!("{code} Said So")));
        }
        for said in &bare {
            assert_eq!(bare_invalid_stream_chunk(said), Some(said.trim()), "{said:?}");
            assert!(is_bare_provider_error(said), "{said:?}");
            let error = format!("Antigravity ended the turn on a provider error: {}", said.trim());
            for harness_id in HarnessId::ALL {
                assert!(!is_poisoned_session_error_for(harness_id, &error), "{error}");
                assert!(!is_first_strike_poisoned_error(harness_id, &error), "{error}");
            }
        }
        for other in [
            String::new(),
            // Prose before, after or in place of a header.
            format!("The turn ended with: {STREAM_502}"),
            format!("{STREAM_502}\nI'll try again."),
            format!("{STREAM_502}\n\nI'll try again."),
            format!("{STREAM_502}\r\nNote: the gateway was down, so I carried on."),
            format!("{STREAM_502}\r\nNext-step: restart the gateway."),
            STREAM_502.replace("Server: ", "The server said "),
            format!("{HEAD} HTTP/1.0 502 Bad Gateway is what the proxy said\nServer: x"),
            format!("{HEAD} HTTP/1.0 502 Bad Gateway. Retrying\nServer: x"),
            format!("{HEAD} HTTP/1.0 502 Bad Gateway\n\nServer: x"),
            format!("{HEAD} HTTP/1.0 502 Bad Gateway\nServer: x iterateResponseStream: invalid stream chunk: HTTP/1.0 502 Bad Gateway"),
            // Quoted or fenced.
            format!("`{STREAM_502}`"),
            format!("```\n{STREAM_502}\n```"),
            format!("> {STREAM_502}"),
            // No answer, no passing one, or two that disagree.
            format!("{HEAD} \nServer: x"),
            format!("{HEAD} HTTP/1.0 5020 x\nServer: x"),
            format!("{HEAD} HTTP/ 502 x\nServer: x"),
            format!("{HEAD} HTTP/1. 502 Bad Gateway\nServer: x"),
            format!("{HEAD} HTTP/.1 502 Bad Gateway\nServer: x"),
            format!("{HEAD} HTTP/11 502 Bad Gateway\nServer: x"),
            format!("{HEAD} HTTP/1.1.1 502 Bad Gateway\nServer: x"),
            format!("{HEAD} HTTP/1.1 529 <none> given\nServer: x"),
            format!("{HEAD} HTTP/1.1 529 <b>\nServer: x"),
            // Words that only open like those headers.
            format!("{HEAD} HTTP/1.1 502 Bad Gateway\nLink: see the status page"),
            format!("{HEAD} HTTP/1.1 502 Bad Gateway\nRatelimited: I waited"),
            format!("{HEAD} HTTP/1.1 502 Bad Gateway\nAnthropic: it was down"),
            STREAM_502.replacen("502 Bad Gateway", "503 Service Unavailable", 1),
            STREAM_502.replace("502 Bad Gateway", "400 Bad Request"),
            STREAM_502.replace("502 Bad Gateway", "401 Unauthorized"),
            STREAM_502.replace("502 Bad Gateway", "403 Forbidden"),
            STREAM_502.replace("502 Bad Gateway", "200 OK"),
            // Without agy's wrapper, or past the cap.
            STREAM_502.replacen("Agent execution error: ", "", 1),
            format!("{STREAM_502}\r\nX-Filler: {}", "x".repeat(BARE_REQUEST_FAILED_CAP)),
        ] {
            assert_eq!(bare_invalid_stream_chunk(&other), None, "{other:?}");
            assert!(!is_bare_provider_error(&other), "{other:?}");
        }
    }

    /// The raw error of a reply stream that failed part-way through the
    /// agent's prose splits off it, glued onto it or on lines of its own; an
    /// agent's account of one never does.
    #[test]
    fn a_stream_error_part_way_through_prose_splits_off() {
        const BARE: &str = "Agent execution error: iterateResponseStream: invalid stream chunk: HTTP/1.1 502 Bad Gateway";
        for (text, prose, said) in [
            (format!("I rebased on the delta.{STREAM_502}"), "I rebased on the delta.", STREAM_502),
            (format!("I rebased on the del{STREAM_502}\r\n"), "I rebased on the del", STREAM_502),
            (format!("变基完成{STREAM_502}"), "变基完成", STREAM_502),
            (format!("First.\n\nThen the tests.{STREAM_502}"), "First.\n\nThen the tests.", STREAM_502),
            (format!("I rebased.\n{STREAM_502}"), "I rebased.", STREAM_502),
            (format!("I rebased.\r\n\r\n{STREAM_502}\n\n"), "I rebased.", STREAM_502),
            (format!("Look:\n```\ncode\n```\nAll good.\n{STREAM_502}"), "Look:\n```\ncode\n```\nAll good.", STREAM_502),
            // One the agent wrote about above it is its own; the last is agy's.
            (format!("It said: {BARE}\nI went on.{STREAM_502}"), format!("It said: {BARE}\nI went on.").as_str(), STREAM_502),
        ] {
            assert_eq!(split_trailing_provider_error(&text), Some((prose, said)), "{text:?}");
            assert!(!is_bare_provider_error(&text), "{text:?}");
        }
        for text in [
            // The whole reply is no split.
            STREAM_502.to_owned(),
            format!("\n\n{STREAM_502}"),
            // Introduced or quoted.
            format!("It said: {STREAM_502}"),
            format!("It said:\n{STREAM_502}"),
            format!("It said:{STREAM_502}"),
            format!("The turn hit {STREAM_502}"),
            format!("It said \"Done.{STREAM_502}"),
            format!("Agy wrote `{STREAM_502}"),
            format!("> Done.{STREAM_502}"),
            format!("> Done.\n{STREAM_502}"),
            format!("- > Done.\n{STREAM_502}"),
            format!("I rebased.\n> {STREAM_502}"),
            format!("I rebased.\n    {STREAM_502}"),
            // An agent's lines end in no `\r`, or it gives the first alone.
            format!("The last turn died on this.\n{}", STREAM_502.replace("\r\n", "\n")),
            format!("The last turn died on this.\n\n{BARE}"),
            // Nor glued: a script with no spaces runs into what it reports.
            format!("Done.{BARE}"),
            format!("Done.{BARE}\r\n"),
            format!("Done.{}", STREAM_502.replace("\r\n", "\n")),
            format!("上一轮失败的错误是{BARE}"),
            format!("前回のエラーは{BARE}"),
            format!("지난 턴의 오류는{BARE}"),
            format!("ข้อผิดพลาดคือ{BARE}"),
            format!("上一轮失败的错误是{}", STREAM_502.replace("\r\n", "\n")),
            // Fenced, open or closed, or right below a fence.
            format!("The log.\n```\n{STREAM_502}\n```"),
            format!("The log.\n```\nDone.{STREAM_502}"),
            format!("- ~~~\n  Done.{STREAM_502}"),
            format!("The log.\n```\ncode\n```\n{STREAM_502}"),
            // Prose after it, or no passing answer.
            format!("Done.{STREAM_502}\nI'll try again."),
            format!("Done.{STREAM_502}\r\n\r\nI'll try again."),
            format!("Done.{}", STREAM_502.replace("502 Bad Gateway", "401 Unauthorized")),
            format!("Done.{BARE} is what I saw"),
            "Done.Agent execution error: could not find doneCh for checkpoint".into(),
            // Past the cap with its line of prose.
            format!("{}.{STREAM_502}", "x".repeat(TRAILING_REFUSAL_LINE_CAP)),
        ] {
            assert_eq!(split_trailing_provider_error(&text), None, "{text:?}");
        }
        assert!(opens_stream_chunk_error(&format!("Done.{BARE}")) && opens_stream_chunk_error(&BARE.to_uppercase()));
        assert!(!opens_stream_chunk_error("Agent execution error: could not find doneCh for checkpoint"));
    }

    /// A gateway's error body as agy prints it behind `⚠ request failed`,
    /// past [`BARE_REFUSAL_CAP`] once the gateway nests the last upstream
    /// error in it.
    fn request_failed(code: &str, filler: usize) -> String {
        format!(
            "\u{26a0} request failed (code {code}): {{\"error\":{{\"message\":\"every target failed; last error: {{\\\"type\\\":\\\"error\\\",\\\"error\\\":{{\\\"type\\\":\\\"rate_limit_error\\\",\\\"message\\\":\\\"Error\\\"}},\\\"request_id\\\":\\\"req_{}\\\"}}\",\"type\":\"overloaded_error\",\"code\":\"overloaded_error\"}}}}",
            "x".repeat(filler)
        )
    }

    #[test]
    fn only_agys_signed_request_failure_with_a_passing_status_is_one() {
        for code in REQUEST_FAILED_STATUSES {
            let said = request_failed(code, 8);
            assert_eq!(bare_request_failed(&said), Some(said.as_str()), "{said}");
            assert!(is_bare_provider_error(&said), "{said}");
        }
        let long = request_failed("503", 2200);
        assert!(long.len() > BARE_REFUSAL_CAP && long.len() <= BARE_REQUEST_FAILED_CAP);
        assert_eq!(bare_request_failed(&long), Some(long.as_str()));
        for said in [
            "\u{26a0}\u{fe0f} request failed (code 503): {\"error\":{\"message\":\"no capacity for model-x: every tier is exhausted or ineligible\"}}".to_owned(),
            "\u{26a0}request failed (code 429): rate limited".to_owned(),
            "  \u{26a0} Request Failed (Code 502): bad gateway\n".to_owned(),
            "Agent execution error: \u{26a0} request failed (code 500): internal".to_owned(),
        ] {
            assert_eq!(bare_request_failed(&said), Some(said.trim()), "{said:?}");
        }
        for other in [
            String::new(),
            // No warning sign: anyone's words.
            "request failed (code 503): overloaded".into(),
            "The request failed (code 503): overloaded".into(),
            // A refusal no wait changes, or no status.
            "\u{26a0} request failed (code 400): bad request".into(),
            "\u{26a0} request failed (code 401): unauthorized".into(),
            "\u{26a0} request failed (code 5030): x".into(),
            "\u{26a0} request failed (code 503):".into(),
            "\u{26a0} request failed (code 503)   :   ".into(),
            "\u{26a0} request failed: 503".into(),
            // Prose before or after, a fence, more than one line.
            "It said \u{26a0} request failed (code 503): overloaded".into(),
            "\u{26a0} request failed (code 503): overloaded\nI'll try again.".into(),
            "```\n\u{26a0} request failed (code 503): overloaded\n```".into(),
            "\u{26a0} request failed (code 503): see ```overloaded```".into(),
            request_failed("503", BARE_REQUEST_FAILED_CAP),
            // The sign in front of agy's wrapper is no shape agy writes: it
            // sets its sign on its own words, inside the wrapper.
            "\u{26a0} Agent execution error: request failed (code 503): overloaded".into(),
            "\u{26a0}\u{fe0f} Agent execution error: \u{26a0} request failed (code 503): overloaded".into(),
        ] {
            assert_eq!(bare_request_failed(&other), None, "{other:?}");
        }
    }

    /// A request failure is no poisoned session: the status it keeps is a
    /// limit or a passing fault, which a fresh session meets alike.
    #[test]
    fn a_request_failure_poisons_no_session() {
        for code in REQUEST_FAILED_STATUSES {
            let error = format!("Antigravity ended the turn on a provider error: {}", request_failed(code, 8));
            assert!(!is_poisoned_session_error_for(HarnessId::Antigravity, &error), "{error}");
            assert!(!is_transient_mcp_init_error(&error), "{error}");
        }
    }

    #[test]
    fn agys_warning_sign_in_front_of_a_bare_refusal_is_read_past() {
        for said in [
            "\u{26a0} Request contains an invalid argument.",
            "\u{26a0}\u{fe0f} Requested entity was not found.",
            "\u{26a0} No capacity available for model model-x on the server",
            "\u{26a0}\u{fe0f}  Agent execution error: Request contains an invalid argument.",
        ] {
            assert_eq!(bare_refusal(said), Some(said), "{said:?}");
        }
        assert_eq!(strip_warning_sign("  \u{26a0}\u{fe0f} x"), "x");
        assert_eq!(strip_warning_sign("x \u{26a0}"), "x \u{26a0}");
        assert_eq!(bare_refusal("\u{26a0} It said: Request contains an invalid argument."), None);
    }

    /// agy's words for an MCP server that failed to start, its name made up.
    fn mcp_said(cause: &str) -> String {
        format!("The MCP server 'acme-logs' failed to initialize: {cause}. Fix the MCP server, or remove it from your configuration and start a new session, to continue.")
    }

    #[test]
    fn a_cut_initialize_context_is_a_passing_mcp_init_failure() {
        for cause in [
            "context canceled",
            "calling \"initialize\": context cancelled",
            "calling \"initialize\": sending \"initialize\": rejected by transport: calling \"initialize\": client connection lost",
            "rejected by transport: Post \"http://127.0.0.1:40999/mcp\": dial tcp: lookup host",
        ] {
            let said = mcp_said(cause);
            assert!(is_transient_mcp_init_error(&said), "{said}");
            assert!(is_transient_mcp_init_error(&format!("Antigravity ended the turn on a provider error: {said}")), "{said}");
            assert_eq!(bare_mcp_init_failure(&said), Some(said.as_str()));
            assert!(is_bare_provider_error(&said));
        }
        // Its permanent words and statuses still rule a cut context out.
        for cause in [
            "context canceled: 401 Unauthorized",
            "rejected by transport: HTTP 403",
            "rejected by transport: 404 page not found",
            "context canceled: exec: \"docs\": executable file not found in $PATH",
            "context canceled: permission denied",
            // A stop asked for is no cut context.
            "canceled by the user",
            "request cancelled",
        ] {
            assert!(!is_transient_mcp_init_error(&mcp_said(cause)), "{cause}");
        }
        // Outside an MCP server's failure to start, `context canceled` is
        // no cause of its own.
        assert!(!is_transient_mcp_init_error("context canceled"));
        assert!(!is_poisoned_session_error("Agent execution error: context canceled"));
    }

    #[test]
    fn only_agys_whole_mcp_words_are_its_bare_mcp_init_failure() {
        for said in [
            mcp_said("401 Unauthorized"),
            mcp_said("exec: \"docs\": executable file not found in $PATH"),
            format!("\u{26a0} {}", mcp_said("context canceled")),
            "Agent execution error: MCP load failed for docs: no such file or directory".to_owned(),
        ] {
            assert_eq!(bare_mcp_init_failure(&said), Some(said.as_str()), "{said}");
        }
        for other in [
            format!("The error was: {}", mcp_said("EOF")),
            format!("{} I'll carry on.", mcp_said("EOF")),
            format!("```\n{}\n```", mcp_said("EOF")),
            "The MCP server 'docs' failed to initialize: EOF".to_owned(),
            "The MCP server '' failed to initialize: EOF. Fix the MCP server, or remove it from your configuration and start a new session, to continue.".to_owned(),
        ] {
            assert_eq!(bare_mcp_init_failure(&other), None, "{other}");
        }
    }
}

#[cfg(test)]
mod trailing_refusal_tests {
    use super::*;

    const INVALID: &str = "Request contains an invalid argument.";
    const DECODE: &str = "The provided file is malformed or corrupted and could not be decoded.";
    const MEDIA: &str = "Unable to process input: the file or media data is empty, corrupted, or malformed.";
    const CAPACITY: &str = "No capacity available for model gemini-4-neon-high on the server";
    const FAILED: &str = "\u{26a0} request failed (code 503): {\"error\":{\"message\":\"overloaded\"}}";

    /// Every shape read on a trailing line, as agy streams it.
    const SHAPES: &[&str] = &[INVALID, DECODE, MEDIA, CAPACITY, FAILED];

    #[test]
    fn each_trailing_shape_is_read_on_its_own_line() {
        for said in SHAPES {
            assert_eq!(trailing_refusal_line(said), Some(*said), "{said}");
            // `\r` of a `\r\n` and trailing spaces are trimmed.
            assert_eq!(trailing_refusal_line(&format!("{said}\r")), Some(*said), "{said}");
            assert_eq!(trailing_refusal_line(&format!("{said}  ")), Some(*said), "{said}");
        }
        for said in [
            "request contains an invalid argument",
            "\u{26a0} Request contains an invalid argument.",
            "\u{26a0}\u{fe0f} the provided file is malformed or corrupted and could not be decoded",
            "UNABLE TO PROCESS INPUT: THE FILE OR MEDIA DATA IS EMPTY, CORRUPTED, OR MALFORMED.",
            "\u{26a0} No capacity available for model model-x on the server.",
        ] {
            assert_eq!(trailing_refusal_line(said), Some(said), "{said}");
        }
    }

    /// Review 1 M2: Google's sentences indented are the agent's own text (a
    /// list item's continuation, an indented code block); agy's request
    /// failure and capacity error still read indented.
    #[test]
    fn an_indented_sentence_is_never_read_but_an_indented_failure_is() {
        for said in [INVALID, DECODE, MEDIA] {
            for indent in [" ", "   ", "    ", "\t", "  \u{26a0} "] {
                let line = format!("{indent}{said}");
                assert_eq!(trailing_refusal_line(&line), None, "{line:?}");
                assert_eq!(trailing_refusal_line(&format!("{line}\r")), None, "{line:?}");
            }
        }
        for said in [CAPACITY, FAILED] {
            for indent in [" ", "    ", "\t"] {
                let line = format!("{indent}{said}\r");
                assert_eq!(trailing_refusal_line(&line), Some(said), "{line:?}");
            }
        }
        let head = "\u{26a0} request failed (code 503): ";
        let at_cap = format!("{head}{}", "x".repeat(BARE_REQUEST_FAILED_CAP - head.len()));
        assert_eq!(trailing_refusal_line(&format!("    {at_cap}\r")), Some(at_cap.as_str()));
        assert_eq!(trailing_refusal_line(&format!("  {at_cap}x\r")), None);
        let padded = format!("{}{INVALID}", " ".repeat(TRAILING_REFUSAL_LINE_CAP));
        assert_eq!(trailing_refusal_line(&padded), None);
    }

    #[test]
    fn other_lines_are_never_a_trailing_refusal() {
        for line in [
            "",
            "   ",
            "\r",
            "> Request contains an invalid argument.",
            "```Request contains an invalid argument.",
            "~~~",
            "Request contains an invalid argument.\nMore",
            "Request contains\ran invalid argument.",
            "Agent execution error: Request contains an invalid argument.",
            "\u{26a0} Agent execution error: The provided file is malformed or corrupted and could not be decoded.",
            "agent execution error: No capacity available for model model-x on the server",
            "Agent execution error: \u{26a0} request failed (code 503): overloaded",
            "Agent execution error: could not find doneCh for checkpoint",
            "Requested entity was not found.",
            "It said: Request contains an invalid argument.",
            "Request contains an invalid argument. So I retried.",
            "403 Forbidden: Unable to process input: the file or media data is empty, corrupted, or malformed.",
            "Unable to process input",
            "request failed (code 503): overloaded",
            "\u{26a0} request failed (code 400): bad request",
            "The MCP server 'docs' failed to initialize: EOF. Fix the MCP server, or remove it from your configuration and start a new session, to continue.",
        ] {
            assert_eq!(trailing_refusal_line(line), None, "{line:?}");
        }
    }

    #[test]
    fn a_trailing_refusal_below_prose_splits_off() {
        for said in SHAPES {
            for (text, prose) in [
                (format!("I opened the screenshots.\n{said}"), "I opened the screenshots."),
                (format!("I opened the screenshots.\r\n{said}\r\n"), "I opened the screenshots."),
                (format!("First.\n\nSecond.  \n\n{said}\n\n  \n"), "First.\n\nSecond."),
                (format!("Look:\n```\ncode\n```\n{said}"), "Look:\n```\ncode\n```"),
                (format!("Look:\n~~~\ncode\n~~~\n{said}"), "Look:\n~~~\ncode\n~~~"),
                (format!("- item\n   continued\n{said}"), "- item\n   continued"),
            ] {
                assert_eq!(split_trailing_provider_error(&text), Some((prose, *said)), "{text:?}");
            }
        }
        // Indented failures are read; the split keeps what is above them.
        let text = format!("Built it.\n    {FAILED}");
        assert_eq!(split_trailing_provider_error(&text), Some(("Built it.", FAILED)));
        let text = format!("Built it.\n\t{CAPACITY}\r");
        assert_eq!(split_trailing_provider_error(&text), Some(("Built it.", CAPACITY)));
    }

    #[test]
    fn only_a_last_line_below_prose_outside_a_fence_splits_off() {
        for said in [INVALID, DECODE, MEDIA] {
            for text in [
                // Whole-run: `is_bare_provider_error`'s to read.
                said.to_owned(),
                format!("\n\n{said}\n"),
                // Prose after it, on its line or below.
                format!("Look:\n{said}\nSo I re-exported it."),
                format!("Look:\n{said} So I re-exported it."),
                format!("Look: {said}"),
                // In a fence, open or closed, or quoted.
                format!("The log:\n```\n{said}\n```"),
                format!("The log:\n```\n{said}"),
                format!("The log:\n~~~\n{said}"),
                format!("It said:\n> {said}"),
                // Review 1 M2: indented, the agent's own.
                format!("- Gemini said:\n   {said}"),
                format!("The log:\n\n    {said}"),
                format!("The log:\n\t{said}"),
                format!("It said:\n  \u{26a0} {said}"),
                // Behind agy's wrapper.
                format!("It failed:\nAgent execution error: {said}"),
            ] {
                assert_eq!(split_trailing_provider_error(&text), None, "{text:?}");
            }
        }
        for text in [
            "The bucket is gone:\nRequested entity was not found.",
            "It failed:\nAgent execution error: could not find doneCh for checkpoint",
            "Plain answer.",
            "",
        ] {
            assert_eq!(split_trailing_provider_error(text), None, "{text:?}");
        }
        // The whole-run reading is unchanged: leading whitespace is fine.
        assert!(is_bare_provider_error("  Unable to process input: the file or media data is empty, corrupted, or malformed.\n"));
        assert!(is_bare_provider_error(&format!("\n  {INVALID}")));
    }

    /// agy_acp_server streams its failed request straight after the prose
    /// it had streamed, with no line break (thr_01MAB2PTHAB997K8KR9XAC6XXB
    /// seq 288): the failure is read off the end of that line.
    const ROTATED: &str = "\u{26a0} request failed (code 502): Antigravity leased grant rotated on node.";

    #[test]
    fn a_failed_request_glued_onto_prose_is_read_inline() {
        for (line, said) in [
            (format!("I rebased on the delta.{ROTATED}"), ROTATED),
            (format!("I rebased on the delta.{ROTATED}\r"), ROTATED),
            (format!("I rebased on the delta.{ROTATED}  "), ROTATED),
            (format!("  - done{FAILED}"), FAILED),
            (
                "Done!\u{26a0}\u{fe0f} request failed (code 429): slow down".to_string(),
                "\u{26a0}\u{fe0f} request failed (code 429): slow down",
            ),
            (format!("Ran `cargo test` ok.{ROTATED}"), ROTATED),
            // m1: prose in any script, ending on a letter, a digit or
            // sentence-final punctuation, full-width too.
            (format!("完了{ROTATED}"), ROTATED),
            (format!("完了しました。{ROTATED}"), ROTATED),
            (format!("終わった！{ROTATED}"), ROTATED),
            (format!("本当？{ROTATED}"), ROTATED),
            (format!("（完了）{ROTATED}"), ROTATED),
            (format!("Größe{ROTATED}"), ROTATED),
            (format!("Готово{ROTATED}"), ROTATED),
            (format!("Tests: 195/195 (all green){ROTATED}"), ROTATED),
            (format!("And then\u{2026}{ROTATED}"), ROTATED),
            (format!("Shipped v2{ROTATED}"), ROTATED),
            // m2: a Markdown or quote span closing on the prose.
            (format!("I edited `agent.rs`{ROTATED}"), ROTATED),
            (format!("Verdict: **APPROVE**{ROTATED}"), ROTATED),
            (format!("Verdict: *done.*{ROTATED}"), ROTATED),
            (format!("Verdict: __done__{ROTATED}"), ROTATED),
            (format!("It was ~~broken~~{ROTATED}"), ROTATED),
            (format!("I opened \"foo.rs\"{ROTATED}"), ROTATED),
            (format!("I opened 'foo.rs'{ROTATED}"), ROTATED),
            (format!("I opened \u{201c}foo.rs\u{201d}{ROTATED}"), ROTATED),
            (format!("I opened **\"foo.rs\"**{ROTATED}"), ROTATED),
            (format!("| tests | 195/195 |{ROTATED}"), ROTATED),
            (format!("| status |{ROTATED}"), ROTATED),
            // Step 3 P2-2: CJK closing brackets, `%`, `}` and pictographs
            // (the emoji variation selector peeled for the pictograph).
            (format!("\u{300c}完了\u{300d}{ROTATED}"), ROTATED),
            (format!("\u{300e}完了\u{300f}{ROTATED}"), ROTATED),
            (format!("\u{3010}完了\u{3011}{ROTATED}"), ROTATED),
            (format!("\u{300a}完了\u{300b}{ROTATED}"), ROTATED),
            (format!("All green \u{2705}{ROTATED}"), ROTATED),
            (format!("Ship it \u{1f680}{ROTATED}"), ROTATED),
            (format!("Done \u{2714}\u{fe0f}{ROTATED}"), ROTATED),
            (format!("Returned {{\"ok\":true}}{ROTATED}"), ROTATED),
            (format!("Coverage 100%{ROTATED}"), ROTATED),
            (format!("Coverage 100\u{ff05}{ROTATED}"), ROTATED),
            // #46174 m1: a typographic quote the prose closes.
            (format!("I opened \u{2018}foo.rs\u{2019}{ROTATED}"), ROTATED),
            (format!("Er sagte \u{201e}Fertig\u{201c} und ging.{ROTATED}"), ROTATED),
            (format!("Er sagte \u{201e}Fertig\u{201d} und ging.{ROTATED}"), ROTATED),
            (format!("Il a dit \u{ab} Fini \u{bb}.{ROTATED}"), ROTATED),
            (format!("Han sagde \u{bb}F\u{e6}rdig\u{ab} igen.{ROTATED}"), ROTATED),
            (format!("Open Settings \u{bb} General.{ROTATED}"), ROTATED),
            (format!("It said \u{2018}don\u{2019}t.{ROTATED}"), ROTATED),
            (format!("\u{300e}完了\u{300f}です。{ROTATED}"), ROTATED),
            // #46174 m2: a closer run on a pictograph with its variation
            // selector.
            (format!("**Done \u{2714}\u{fe0f}**{ROTATED}"), ROTATED),
            (format!("**All green \u{2705}\u{fe0f}**{ROTATED}"), ROTATED),
            (format!("*Ship it \u{1f680}*{ROTATED}"), ROTATED),
            // #46174 m3/n1: non-Latin sentence ends, full-width `｝ ．`.
            (format!("\u{915}\u{93e}\u{92e} \u{939}\u{941}\u{906}\u{0964}{ROTATED}"), ROTATED),
            (format!("\u{647}\u{644} \u{627}\u{646}\u{62a}\u{647}\u{649}\u{061f}{ROTATED}"), ROTATED),
            (format!("\u{6a9}\u{627}\u{645} \u{6c1}\u{648} \u{6af}\u{6cc}\u{627}\u{06d4}{ROTATED}"), ROTATED),
            (format!("\u{3c4}\u{3ad}\u{3bb}\u{3bf}\u{3c2}\u{037e}{ROTATED}"), ROTATED),
            (format!("\u{ff5b}ok\u{ff5d}{ROTATED}"), ROTATED),
            (format!("完了\u{ff0e}{ROTATED}"), ROTATED),
            // #46174 m3: more pictographs, flags and keycaps.
            (format!("Nice \u{2b50}{ROTATED}"), ROTATED),
            (format!("Fast \u{26a1}{ROTATED}"), ROTATED),
            (format!("Thanks \u{2764}\u{fe0f}{ROTATED}"), ROTATED),
            (format!("Checked \u{2611}\u{fe0f}{ROTATED}"), ROTATED),
            (format!("Waiting \u{23f3}{ROTATED}"), ROTATED),
            (format!("Shipped from \u{1f1ea}\u{1f1ea}{ROTATED}"), ROTATED),
            (format!("Step 1\u{fe0f}\u{20e3}{ROTATED}"), ROTATED),
            // #46703 m1: a German single quote `‚…‘` the prose closes,
            // nested in a German double one too, an apostrophe inside it.
            (
                format!("Er sagte: \u{201e}Ich habe \u{201a}Fertig\u{2018} geschrieben.\u{201c} Alles erledigt.{ROTATED}"),
                ROTATED,
            ),
            (format!("Er schrieb \u{201a}Fertig\u{2018}.{ROTATED}"), ROTATED),
            (format!("Er sagte \u{201a}Ich hab\u{2019}s\u{2018} und ging.{ROTATED}"), ROTATED),
            (format!("Er schrieb (\u{201a}Fertig\u{2018}){ROTATED}"), ROTATED),
            // #47095 m1: a `‚…’` the prose closes, an apostrophe inside it;
            // and a `‚` glued onto a word, which opens nothing.
            (format!("Hij zei \u{201a}klaar\u{2019}.{ROTATED}"), ROTATED),
            (format!("Hij zei \u{201a}klaar\u{2019}{ROTATED}"), ROTATED),
            (format!("Hij zei \u{201a}zo\u{2019}n test\u{2019} en ging.{ROTATED}"), ROTATED),
            (format!("Cost \u{e2}\u{201a}\u{ac}5 in total.{ROTATED}"), ROTATED),
            // #61654 m1: an apostrophe starting a word never closes the
            // `‚`, its own closer does; n2: a doubled `‚` opens nothing.
            (format!("Er sagte \u{201a}Das war \u{2019}n Test\u{2018}.{ROTATED}"), ROTATED),
            (format!("Er sagte \u{201a}\u{2019}s geht\u{2018}.{ROTATED}"), ROTATED),
            (format!("Er schrieb \u{201a}in den \u{2019}90ern\u{2018} und ging.{ROTATED}"), ROTATED),
            (format!("Hij zei \u{201a}dat \u{2019}t klaar is\u{2019}.{ROTATED}"), ROTATED),
            (format!("CO\u{e2}\u{201a}\u{201a} is down.{ROTATED}"), ROTATED),
            // #46703 m3: three backticks opening an inline code span on
            // prose, never a fence, in a list item too.
            (format!("```rust``` is inline code.{ROTATED}"), ROTATED),
            (format!("- ```rust``` is inline code.{ROTATED}"), ROTATED),
        ] {
            assert_eq!(trailing_refusal_line(&line), Some(said), "{line:?}");
        }
        // Production shape: the whole reply is one line of prose with the
        // failure glued on, or the prose runs over several lines.
        let text = format!("…on the delta.{ROTATED}");
        assert_eq!(split_trailing_provider_error(&text), Some(("…on the delta.", ROTATED)));
        let text = format!("I rebased.\n\nThen I checked the tests on the delta.{ROTATED}\n");
        assert_eq!(
            split_trailing_provider_error(&text),
            Some(("I rebased.\n\nThen I checked the tests on the delta.", ROTATED))
        );
        let text = format!("Look:\n```\ncode\n```\nAll good.{FAILED}\r\n");
        assert_eq!(split_trailing_provider_error(&text), Some(("Look:\n```\ncode\n```\nAll good.", FAILED)));
        // The own-line reading is unchanged.
        let text = format!("I rebased on the delta.\n{ROTATED}");
        assert_eq!(split_trailing_provider_error(&text), Some(("I rebased on the delta.", ROTATED)));
    }

    #[test]
    fn a_failed_request_the_agent_quotes_inline_is_never_read() {
        for line in [
            // Whitespace or a lead-in before the warning sign: words.
            format!("It said {ROTATED}"),
            format!("It said:{ROTATED}"),
            format!("It said: {ROTATED}"),
            format!("Agy wrote \"{ROTATED}"),
            format!("Agy wrote \u{201c}{ROTATED}"),
            format!("Agy wrote ({ROTATED}"),
            format!("Agy wrote **{ROTATED}"),
            // m1: any other lead-in, in any script: a colon, a dash, an
            // opening quote or bracket, a label.
            format!("It said\u{ff1a}{ROTATED}"),
            format!("It said \u{300c}{ROTATED}"),
            format!("Er schrieb \u{201e}{ROTATED}"),
            format!("Agy wrote \u{2014}{ROTATED}"),
            format!("Agy wrote\u{2014}{ROTATED}"),
            format!("Agy wrote \u{ab}{ROTATED}"),
            format!("[agy]{ROTATED}"),
            format!("Agy wrote,{ROTATED}"),
            format!("Agy wrote -{ROTATED}"),
            // m2: a delimiter opening a span, never closing one.
            format!("Agy wrote ({ROTATED}"),
            format!("Agy wrote (\"{ROTATED}"),
            format!("Agy wrote \"x\" and \"{ROTATED}"),
            format!("Agy wrote '{ROTATED}"),
            format!("Agy wrote _{ROTATED}"),
            format!("Agy wrote ~~{ROTATED}"),
            format!("Agy wrote \u{2019}{ROTATED}"),
            // Step 3 P2-1: an open straight double quote before the sign,
            // whatever the prose ends on.
            format!("\"Done.{ROTATED}"),
            format!("It said \"Done.{ROTATED}"),
            format!("He said \"the file{ROTATED}"),
            format!("| \"x |{ROTATED}"),
            // Step 3 P2-2: agy's own sign, or a variation selector on
            // anything but a pictograph; a slash or semicolon stays out.
            format!("\u{26a0}\u{fe0f}{ROTATED}"),
            format!("foo.\u{fe0f}{ROTATED}"),
            format!("see a/{ROTATED}"),
            format!("then;{ROTATED}"),
            // A table cell holding it, or a pipe no row opens.
            format!("| status |{ROTATED} |"),
            format!("| status |{ROTATED}|"),
            // Step 3 m1: a table row's last cell holding it, prose before.
            format!("| build | Done.{ROTATED} |"),
            format!("status |{ROTATED}"),
            // n2: a code fence's opening line.
            format!("```bash{ROTATED}"),
            format!("~~~text{ROTATED}"),
            format!("  ```{ROTATED}"),
            format!("- ```{ROTATED}"),
            // In an inline code span, open or closed.
            format!("Agy wrote `{ROTATED}`"),
            format!("Agy wrote `x{ROTATED}"),
            format!("Ran `cargo` and `x{ROTATED}`"),
            // Quoted, in a list item too (m1).
            format!("> Done.{ROTATED}"),
            format!("- > Done.{ROTATED}"),
            format!("  * > Done.{ROTATED}"),
            format!("1. > Done.{ROTATED}"),
            format!("2) - > Done.{ROTATED}"),
            // A line after it.
            format!("Done.{ROTATED}\nSo I retried."),
            // Not a passing status, no sign, or no body.
            "Done.\u{26a0} request failed (code 400): bad request".to_owned(),
            "Done.\u{26a0} request failed (code 401): unauthorized".to_owned(),
            "Done.request failed (code 503): overloaded".to_owned(),
            "Done.\u{26a0} request failed (code 503):".to_owned(),
            // Behind agy's wrapper, or a different error glued on.
            format!("Agent execution error: x{ROTATED}"),
            format!("Done.\u{26a0} {INVALID}"),
            format!("Done.{CAPACITY}"),
            // A fence glued onto the failure.
            format!("Done.{ROTATED}```"),
            // #46174 m1: a typographic quote left open before the sign,
            // whatever the prose ends on.
            format!("\u{201c}Done.{ROTATED}\u{201d}"),
            format!("It said \u{201c}Done.{ROTATED}\u{201d} and stopped."),
            format!("agy\u{306e}\u{51fa}\u{529b}\u{306f}\u{300c}完了{ROTATED}\u{300d}\u{3067}\u{3059}\u{3002}"),
            format!("Er sagte \u{201e}Fertig.{ROTATED}\u{201c}"),
            format!("Il a dit \u{ab} Fini.{ROTATED} \u{bb}"),
            format!("It said \u{2018}Done.{ROTATED}\u{2019}"),
            format!("\u{300e}完了{ROTATED}\u{300f}"),
            format!("\u{201c}a\u{201d} then \u{201c}Done.{ROTATED}"),
            format!("Er sagte \u{201e}a\u{201c} und \u{201e}Fertig.{ROTATED}"),
            // #46174 m2: agy's own sign with its selector stays out, in a
            // closer run too; and an opening dingbat or an arrow.
            format!("\u{26a0}\u{fe0f}**{ROTATED}"),
            format!("Done \u{26a0}{ROTATED}"),
            format!("Said \u{275d}{ROTATED}"),
            format!("Next \u{27a1}{ROTATED}"),
            format!("Said \u{2768}{ROTATED}"),
            // #46703 m1: a German single quote left open before the sign;
            // a `‘` typed as an apostrophe opens an English quote (the
            // documented residual: never split, never misread).
            format!("Er schrieb \u{201a}Fertig.{ROTATED}\u{2018}"),
            format!("Er sagte \u{201e}Ich habe \u{201a}Fertig.{ROTATED}\u{2018}\u{201c}"),
            format!("Er schrieb \u{201a}{ROTATED}"),
            format!("Er sagte \u{201a}Ich hab\u{2018}s\u{2018} fertig.{ROTATED}"),
            format!("It said don\u{2018}t.{ROTATED}"),
            // #47095 m1: an English quote left open after a `‚…’` the
            // prose closed, or after a `‚` glued onto a word; and a `‚`
            // its apostrophe never closes.
            format!("Hij zei \u{201a}klaar\u{2019} en toen \u{2018}Done.{ROTATED}\u{2019}"),
            format!("Cost \u{e2}\u{201a}\u{ac}5, it said \u{2018}Done.{ROTATED}\u{2019}"),
            format!("Note\u{201a} it said \u{2018}Done.{ROTATED}\u{2019}"),
            format!("Hij zei \u{201a}zo\u{2019}n test.{ROTATED}\u{2019}"),
            // #61654 m1: a `‚` left open, an apostrophe starting a word in
            // it, right after the `‚` too; n2: an English quote left open
            // after a doubled `‚`.
            format!("Hij zei \u{201a}dat \u{2019}t klaar is.{ROTATED}\u{2019}"),
            format!("Hij zei \u{201a}\u{2019}t is klaar.{ROTATED}\u{2019}"),
            format!("Er schrieb \u{201a}\u{2019}n Fertig.{ROTATED}\u{2018}"),
            format!("CO\u{e2}\u{201a}\u{201a} is down, it said \u{2018}Done.{ROTATED}\u{2019}"),
            // #46703 m2: a pointing hand or a media triangle introduces
            // words, with its variation selector too.
            format!("See \u{261e}{ROTATED}"),
            format!("See \u{261b}{ROTATED}"),
            format!("See \u{261a}{ROTATED}"),
            format!("Above \u{261d}\u{fe0f}{ROTATED}"),
            format!("Below \u{261f}{ROTATED}"),
            format!("Next \u{23f5}{ROTATED}"),
            format!("Back \u{23f4}{ROTATED}"),
            format!("Up \u{23f6}\u{fe0f}{ROTATED}"),
            format!("Down \u{23f7}{ROTATED}"),
            // #46703 m3: a real fence's opening line still, any fence
            // length or a tilde fence's backticks.
            format!("````rust{ROTATED}"),
            format!("- ~~~ a``b{ROTATED}"),
        ] {
            assert_eq!(trailing_refusal_line(&line), None, "{line:?}");
        }
        for text in [
            format!("The log:\n```\nDone.{ROTATED}\n```"),
            format!("The log:\n```\nDone.{ROTATED}"),
            format!("The log:\n~~~\nDone.{ROTATED}"),
            format!("It said:\n> Done.{ROTATED}"),
            format!("Done.{ROTATED}\nSo I retried."),
            format!("It said {ROTATED}"),
            format!("Agy wrote `{ROTATED}`"),
            format!("It said:\n- > Done.{ROTATED}"),
            format!("Result:\n| status |{ROTATED} |"),
            format!("It said\u{ff1a}{ROTATED}"),
            format!("It said \"Done.{ROTATED}"),
            format!("Result:\n| build | Done.{ROTATED} |"),
            // #46174 m1: a typographic quote open on the reply's one line.
            format!("It said \u{201c}Done.{ROTATED}\u{201d} and stopped."),
            format!("agy\u{306e}\u{51fa}\u{529b}\u{306f}\u{300c}完了{ROTATED}\u{300d}\u{3067}\u{3059}\u{3002}"),
            // #45977 m2: a fence a list item opens, its lines indented.
            format!("Steps:\n- ```bash\n  Done.{ROTATED}"),
            format!("Steps:\n1. ~~~\n   Done.{ROTATED}"),
            format!("Steps:\n- a\n  - ```\n    Done.{ROTATED}"),
            format!("Steps:\n- ```bash\n  ls\n  ```\n- ```\n  Done.{ROTATED}"),
        ] {
            assert_eq!(split_trailing_provider_error(&text), None, "{text:?}");
        }
        // A list item's own prose is still read; the list marker is kept.
        let text = format!("Steps:\n- Done.{ROTATED}");
        assert_eq!(split_trailing_provider_error(&text), Some(("Steps:\n- Done.", ROTATED)));
        // #45977 m2: once a list item's fence closes, the prose after it
        // is read again.
        let text = format!("Steps:\n- ```bash\n  ls\n  ```\n- Done.{ROTATED}");
        assert_eq!(
            split_trailing_provider_error(&text),
            Some(("Steps:\n- ```bash\n  ls\n  ```\n- Done.", ROTATED))
        );
        assert!(is_code_fence_line("  - ```bash"));
        assert!(is_code_fence_line("1) ~~~"));
        assert!(!is_code_fence_line("-```"));
        assert!(!is_code_fence_line("> ```"));
        // #46703 m3: a backtick fence's info string holds no backtick.
        assert!(is_code_fence_line("```"));
        assert!(is_code_fence_line("  ```  "));
        assert!(is_code_fence_line("````rust"));
        assert!(is_code_fence_line("~~~ a`b"));
        assert!(!is_code_fence_line("```rust``` is inline code"));
        assert!(!is_code_fence_line("- ```rust``` is inline code"));
        assert!(!is_code_fence_line("  1. ```a` b"));
        // ...so an inline span on its own line opens no fence for the
        // lines after it, at column 0 or in a list item.
        let text = format!("```rust``` is inline code\nAll good.{ROTATED}");
        assert_eq!(split_trailing_provider_error(&text), Some(("```rust``` is inline code\nAll good.", ROTATED)));
        let text = format!("Steps:\n- ```rust``` is inline code\n- Done.{ROTATED}");
        assert_eq!(
            split_trailing_provider_error(&text),
            Some(("Steps:\n- ```rust``` is inline code\n- Done.", ROTATED))
        );
        // A table row the failure is glued onto keeps the row.
        let text = format!("Result:\n| tests | 195/195 |{ROTATED}\n");
        assert_eq!(split_trailing_provider_error(&text), Some(("Result:\n| tests | 195/195 |", ROTATED)));
        // A whole reply that is the failure alone stays the whole-run
        // reading's, never split.
        assert_eq!(split_trailing_provider_error(ROTATED), None);
        assert!(is_bare_provider_error(ROTATED));
        // Prose with the failure glued on is never the whole-run reading's.
        assert!(!is_bare_provider_error(&format!("Done.{ROTATED}")));
        // Past the line cap, never read.
        let long = format!("{}{ROTATED}", "x".repeat(TRAILING_REFUSAL_LINE_CAP));
        assert_eq!(trailing_refusal_line(&long), None);
        // The cap bounds the prose and the failure together: the longest
        // line read inline is the cap, one byte more never is.
        let pad = TRAILING_REFUSAL_LINE_CAP - ROTATED.len();
        let at_cap = format!("{}{ROTATED}", "x".repeat(pad));
        assert_eq!(trailing_refusal_line(&at_cap), Some(ROTATED));
        let past_cap = format!("{}{ROTATED}", "x".repeat(pad + 1));
        assert_eq!(trailing_refusal_line(&past_cap), None);
    }
}
