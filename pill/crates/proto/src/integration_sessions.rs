//! Metered integration sessions the hub supervises (NI-P4): a cloud iOS
//! simulator or Android emulator (Run Cloud), a cloud browser (Browser Use
//! Cloud through Agent Browser), and a vault opened for a while (Bitwarden,
//! OpenBao). Each is an [`IntegrationSessionRow`] in the record, so one
//! still running survives a hub restart and every screen sees it, and the
//! hub's reaper stops it when it idles, outlives its hard limit, or its
//! thread ends.
//!
//! - **Never a secret.** A row keeps the provider's own id for the session
//!   and a label, never an API key, an OAuth token, a vault's session token
//!   nor a browser's CDP address; [`session_error`] scrubs what a provider
//!   said before it is kept, and [`https_url`] keeps only a plain `https://`
//!   address (no query, no fragment, no sign-in in it).
//! - **Live frames are kept nowhere.** A screenshot is an
//!   [`IntegrationPipFrameEvent`]: sent to the screens that have its thread
//!   open (`FeedFrame::IntegrationPip`), held by the hub in memory for a
//!   strip of the last [`INTEGRATION_SESSION_FRAMES_MOST`], never in the
//!   record, and never an external page in a frame.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::ids::{IntegrationProfileId, IntegrationSessionId, Millis, NodeId, ProjectId, SandboxProviderId, ThreadId};
use crate::rows::Revision;
use crate::sandbox_jobs::SandboxOs;

/// The `integration_id` of every cloud sandbox's screen: no integration of
/// the catalog's, but the hub's own ([`IntegrationSessionRow::sandbox_provider`]
/// says whose sandbox it is).
pub const SANDBOX_SCREENS: &str = "sandbox-screens";

/// `integration_session.takeover` ([`IntegrationSessionTakeover`]): a cloud
/// sandbox's screen taken over by the member, or handed back to the agent.
/// The hub's own command, never a record's: it asks the provider first.
pub const SESSION_TAKEOVER_COMMAND: &str = "integration_session.takeover";

/// The hub's own commands of a running session, on the way in beside
/// [`crate::integrations_exec::UNRECORDED_INTEGRATION_COMMANDS`]' others.
pub const UNRECORDED_SESSION_COMMANDS: [&str; 2] = [SESSION_TAKEOVER_COMMAND, crate::cua::CUA_TAKEOVER_COMMAND];

/// The app's read of a ticket to a screen's VNC: `{ session_id }`. The
/// ticket opens one WebSocket at [`session_vnc_path`], once, soon.
pub const SESSION_VNC_TICKET_READ: &str = "integration_session.vnc_ticket";

/// The subprotocol a screen's VNC WebSocket is opened with, beside its
/// ticket's ([`SESSION_VNC_TICKET_PREFIX`]), and the one the hub picks.
pub const SESSION_VNC_PROTOCOL: &str = "pill.vnc.v1";

/// What comes before the ticket in the subprotocol that carries it: a page
/// sets no header of a WebSocket, and an address is logged.
pub const SESSION_VNC_TICKET_PREFIX: &str = "pill.ticket.";

/// The path a screen's VNC is carried on.
pub fn session_vnc_path(session: &IntegrationSessionId) -> String {
    format!("/api/integration-sessions/{session}/vnc")
}

/// The most frames a session's strip keeps, and a read gives.
pub const INTEGRATION_SESSION_FRAMES_MOST: u16 = 40;
/// The most characters of a session's label.
pub const INTEGRATION_SESSION_LABEL_MOST: usize = 80;
/// The most characters of what a failed stop said.
pub const INTEGRATION_SESSION_ERROR_MOST: usize = 240;
/// The most characters of a provider's id for a session.
pub const INTEGRATION_SESSION_PROVIDER_ID_MOST: usize = 160;
/// The most characters of a kept address.
pub const INTEGRATION_SESSION_URL_MOST: usize = 2048;
/// How long a metered session may sit idle before it is reaped, unless
/// its own is set: 15 minutes.
pub const INTEGRATION_SESSION_IDLE_TTL_MS: u64 = 15 * 60 * 1000;
/// The shortest idle limit a session may have: a minute.
pub const INTEGRATION_SESSION_IDLE_TTL_LEAST_MS: u64 = 60 * 1000;
/// The longest a metered session runs, however busy: 60 minutes.
pub const INTEGRATION_SESSION_HARD_TTL_MS: u64 = 60 * 60 * 1000;
/// The longest a vault stays open: a day.
pub const INTEGRATION_VAULT_UNLOCK_MOST_MS: u64 = 24 * 60 * 60 * 1000;
/// How often the hub's reaper looks: 15 seconds.
pub const INTEGRATION_SESSION_REAPER_MS: u64 = 15 * 1000;
/// The most bytes of frames the hub holds for every session together.
pub const INTEGRATION_SESSION_FRAME_STORE_BYTES: usize = 32 * 1024 * 1024;

/// What a session is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum IntegrationSessionKind {
    RunCloudIos,
    RunCloudAndroid,
    BrowserUseCloud,
    VaultUnlock,
    /// A cloud sandbox's desktop: Linux, Windows or macOS.
    SandboxDesktop,
    /// A cloud sandbox's Android phone.
    SandboxAndroid,
}

impl IntegrationSessionKind {
    /// Whether it is a cloud sandbox's screen: started and driven through
    /// the hub's own tools, and taken over with [`SESSION_TAKEOVER_COMMAND`].
    pub fn sandbox_screen(&self) -> bool {
        matches!(self, IntegrationSessionKind::SandboxDesktop | IntegrationSessionKind::SandboxAndroid)
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            IntegrationSessionKind::RunCloudIos => "run_cloud_ios",
            IntegrationSessionKind::RunCloudAndroid => "run_cloud_android",
            IntegrationSessionKind::BrowserUseCloud => "browser_use_cloud",
            IntegrationSessionKind::VaultUnlock => "vault_unlock",
            IntegrationSessionKind::SandboxDesktop => "sandbox_desktop",
            IntegrationSessionKind::SandboxAndroid => "sandbox_android",
        }
    }

    /// Billed while it runs: idle and hard limits hold, and a thread's end
    /// stops it.
    pub fn metered(&self) -> bool {
        !matches!(self, IntegrationSessionKind::VaultUnlock)
    }
}

/// How a cloud sandbox's screen is shown live.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LiveStreamMode {
    /// VNC through the hub, which holds the provider's key.
    Vnc,
    /// The provider's own signed viewer, in a frame.
    Iframe,
    /// Its screenshots alone.
    Frames,
}

impl LiveStreamMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            LiveStreamMode::Vnc => "vnc",
            LiveStreamMode::Iframe => "iframe",
            LiveStreamMode::Frames => "frames",
        }
    }
}

/// Who drives a cloud sandbox's screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ScreenController {
    /// The agent; a person watches.
    Agent,
    /// A person who took over.
    Human,
}

impl ScreenController {
    pub fn as_str(&self) -> &'static str {
        match self {
            ScreenController::Agent => "agent",
            ScreenController::Human => "human",
        }
    }
}

/// How a session stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum IntegrationSessionState {
    /// Running (or, for a vault, open).
    Active,
    /// Asked to stop: the hub is stopping it at its provider.
    Stopping,
    /// Stopped by the member, the agent or its provider.
    Stopped,
    /// Stopped by the hub's reaper.
    Reaped,
    /// Its provider did not take the stop after every try: it may still
    /// run there (`error` says why, scrubbed).
    TeardownFailed,
}

impl IntegrationSessionState {
    pub fn as_str(&self) -> &'static str {
        match self {
            IntegrationSessionState::Active => "active",
            IntegrationSessionState::Stopping => "stopping",
            IntegrationSessionState::Stopped => "stopped",
            IntegrationSessionState::Reaped => "reaped",
            IntegrationSessionState::TeardownFailed => "teardown_failed",
        }
    }

    /// Ended for good: nothing more is done with it.
    pub fn ended(&self) -> bool {
        matches!(self, IntegrationSessionState::Stopped | IntegrationSessionState::Reaped)
    }

    /// Still owed a stop, or may still run at its provider: what a screen
    /// shows and the reaper looks after.
    pub fn live(&self) -> bool {
        matches!(self, IntegrationSessionState::Active | IntegrationSessionState::Stopping | IntegrationSessionState::TeardownFailed)
    }
}

/// Why a session was stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum IntegrationSessionStopReason {
    /// The member's Stop (or Lock), or the agent's own stop call.
    Manual,
    /// Nothing was done with it for its idle limit.
    IdleTtl,
    /// It reached its hard limit (a vault: the time it was opened until).
    HardTtl,
    /// Its thread's harness session ended.
    ThreadSettled,
    /// Its thread was archived or removed.
    ThreadArchived,
    /// Its thread's turn failed.
    ThreadCrashed,
    /// Its provider ended it.
    ProviderClosed,
    /// Found owing a stop as the hub started.
    HubRecovery,
}

impl IntegrationSessionStopReason {
    pub fn as_str(&self) -> &'static str {
        match self {
            IntegrationSessionStopReason::Manual => "manual",
            IntegrationSessionStopReason::IdleTtl => "idle_ttl",
            IntegrationSessionStopReason::HardTtl => "hard_ttl",
            IntegrationSessionStopReason::ThreadSettled => "thread_settled",
            IntegrationSessionStopReason::ThreadArchived => "thread_archived",
            IntegrationSessionStopReason::ThreadCrashed => "thread_crashed",
            IntegrationSessionStopReason::ProviderClosed => "provider_closed",
            IntegrationSessionStopReason::HubRecovery => "hub_recovery",
        }
    }

    /// Stopped by the hub itself rather than asked: ends `reaped`.
    pub fn reaps(&self) -> bool {
        !matches!(self, IntegrationSessionStopReason::Manual | IntegrationSessionStopReason::ProviderClosed)
    }
}

/// A metered session, or an open vault, the hub supervises.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct IntegrationSessionRow {
    pub id: IntegrationSessionId,
    pub kind: IntegrationSessionKind,
    /// The catalog's id: `run-cloud`, `agent-browser`, `bitwarden`.
    pub integration_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_id: Option<IntegrationProfileId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<ThreadId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_id: Option<ProjectId>,
    /// The machine it was started from (a CLI's host).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node_id: Option<NodeId>,
    /// The provider's own id for it (a simulator's id, a browser session's
    /// name): never a secret, never an address.
    #[serde(default)]
    pub provider_session_id: String,
    /// `iPhone 16 Pro`, `Cloud Browser`: at most
    /// [`INTEGRATION_SESSION_LABEL_MOST`] characters, no control characters.
    #[serde(default)]
    pub label: String,
    /// Where the member may watch it live, `https://` alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live_url: Option<String>,
    pub state: IntegrationSessionState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop_reason: Option<IntegrationSessionStopReason>,
    /// What a failed stop said, scrubbed ([`session_error`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub started_at: Millis,
    pub last_activity_at: Millis,
    #[serde(default = "idle_ttl_default")]
    pub idle_ttl_ms: u64,
    /// When it ends however busy: a metered session's hard limit, a
    /// vault's time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<Millis>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped_at: Option<Millis>,
    /// Screenshots taken of it so far.
    #[serde(default)]
    pub frame_count: u32,
    /// What a cloud sandbox's screen runs; it and those below are left out
    /// for every other kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox_os: Option<SandboxOs>,
    /// How that screen is shown live.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live_stream_mode: Option<LiveStreamMode>,
    /// The screen's size, in pixels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    /// Who drives it now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub controller: Option<ScreenController>,
    /// Whether the agent's input is held back while a person drives it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_paused: Option<bool>,
    /// The sandbox provider whose sandbox it is
    /// (`provider_session_id` names the sandbox).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox_provider: Option<SandboxProviderId>,
    /// The sandbox was made for this screen: destroyed as the session ends.
    /// Left out, it was there before, and outlives the session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox_made: Option<bool>,
    pub created_rev: Revision,
    pub rev: Revision,
}

fn idle_ttl_default() -> u64 {
    INTEGRATION_SESSION_IDLE_TTL_MS
}

impl IntegrationSessionRow {
    /// When the reaper stops it, if nothing more is done: its idle limit
    /// from its last activity, or its hard limit, whichever is first.
    /// Never for one no longer active.
    pub fn due_at(&self) -> Option<Millis> {
        if self.state != IntegrationSessionState::Active {
            return None;
        }
        let idle = self.kind.metered().then(|| self.last_activity_at.saturating_add(i64::try_from(self.idle_ttl_ms).unwrap_or(i64::MAX)));
        match (idle, self.expires_at) {
            (Some(idle), Some(hard)) => Some(idle.min(hard)),
            (idle, hard) => idle.or(hard),
        }
    }
}

/// One live frame of a session: a screenshot of a simulator or a cloud
/// browser, sent only to the screens that have its thread open and kept
/// nowhere but the hub's memory (`FeedFrame::IntegrationPip`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct IntegrationPipFrameEvent {
    pub session_id: IntegrationSessionId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<ThreadId>,
    pub kind: IntegrationSessionKind,
    /// One more for each frame of the session's, from 1.
    pub seq: u64,
    pub timestamp_ms: Millis,
    /// `image/png`, `image/jpeg` or `image/webp`.
    pub mime_type: String,
    pub width: u32,
    pub height: u32,
    /// At most [`crate::cua::PIP_MAX_BASE64`] bytes.
    pub data_base64: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_action_label: Option<String>,
    /// The page a cloud browser was on, `https://` alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

impl IntegrationPipFrameEvent {
    /// What the frame shows, in words, for a line its picture is held back
    /// from. None for a session of no thread, whose frames go to no line.
    pub fn held(&self) -> Option<crate::client::LiveScreenHeld> {
        let held = crate::client::LiveScreenHeld::of(self.thread_id.clone()?, Some(self.session_id.clone()), self.seq, self.timestamp_ms);
        Some(held.saying(None, self.last_action_label.as_deref(), self.url.as_deref()))
    }
}

/// The answer to `Wanted::IntegrationSessionFrames`: a session's last
/// frames, oldest first. Its `Debug` never prints the live view.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct IntegrationSessionFramesGot {
    pub req: u64,
    pub session_id: IntegrationSessionId,
    #[serde(default)]
    pub frames: Vec<IntegrationPipFrameEvent>,
    /// A session's whole live view while it runs (a cloud browser's, its
    /// viewer's own `?wss=…` kept; a Run Cloud simulator's signed viewer,
    /// its `?token=…` kept): held in the hub's memory alone, never in the
    /// record ([`live_embed_url`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live_url: Option<String>,
    /// The number of that live view: it grows with each change, seeded
    /// from the hub's clock so it never goes back after a restart.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live_url_seq: Option<u64>,
}

impl std::fmt::Debug for IntegrationSessionFramesGot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IntegrationSessionFramesGot")
            .field("req", &self.req)
            .field("session_id", &self.session_id)
            .field("frames", &self.frames.len())
            .field("live_url", &self.live_url.as_ref().map(|_| "[redacted]"))
            .field("live_url_seq", &self.live_url_seq)
            .finish()
    }
}

/// A running session's whole live view (a cloud browser's, a Run Cloud
/// simulator's), as it arrives or changes
/// (`FeedFrame::IntegrationSessionLiveUrl`): sent only to the screens that
/// have its thread open, kept nowhere but the hub's memory. Its query is a
/// bearer credential for the viewer, so it is never written to the record,
/// a client's disk, a log or an error.
#[derive(Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct IntegrationSessionLiveUrlEvent {
    pub session_id: IntegrationSessionId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<ThreadId>,
    /// It grows with each change of the session's live view, seeded from
    /// the hub's clock so it never goes back after a restart.
    pub seq: u64,
    /// `https://live.browser-use.com/…` or a Run Cloud viewer
    /// (`https://ios-prod-20.run.cloud/?…`) alone ([`live_embed_url`]).
    pub live_url: String,
}

impl std::fmt::Debug for IntegrationSessionLiveUrlEvent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IntegrationSessionLiveUrlEvent").field("session_id", &self.session_id).field("thread_id", &self.thread_id).field("seq", &self.seq).field("live_url", &"[redacted]").finish()
    }
}

// ---------------------------------------------------------------- commands

/// `integration.session_stop`: the member's Stop on a session's chip: the
/// hub stops it at its provider at once; a vault is locked in the same
/// step.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct IntegrationSessionStop {
    pub session_id: IntegrationSessionId,
}

/// `hub.integration_session_upsert`: a session the hub saw start (or, for
/// one already kept, saw again: its label, live address and activity).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct IntegrationSessionUpsert {
    /// The hub's own id for it, chosen as it first saw it.
    pub session_id: IntegrationSessionId,
    pub kind: IntegrationSessionKind,
    pub integration_id: String,
    #[serde(default)]
    pub profile_id: Option<IntegrationProfileId>,
    #[serde(default)]
    pub thread_id: Option<ThreadId>,
    #[serde(default)]
    pub project_id: Option<ProjectId>,
    #[serde(default)]
    pub node_id: Option<NodeId>,
    #[serde(default)]
    pub provider_session_id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub live_url: Option<String>,
    /// Left out: [`INTEGRATION_SESSION_IDLE_TTL_MS`].
    #[serde(default)]
    pub idle_ttl_ms: Option<u64>,
    /// A vault's time, required for one; a metered session's is held to
    /// [`INTEGRATION_SESSION_HARD_TTL_MS`] from its start.
    #[serde(default)]
    pub expires_at: Option<Millis>,
    // A cloud sandbox's screen alone; one kept already takes each given
    // again, and keeps each left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox_os: Option<SandboxOs>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live_stream_mode: Option<LiveStreamMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub controller: Option<ScreenController>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_paused: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox_provider: Option<SandboxProviderId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox_made: Option<bool>,
}

/// `hub.integration_session_heartbeat`: something was done with a session.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct IntegrationSessionHeartbeat {
    pub session_id: IntegrationSessionId,
    /// Screenshots taken since the last.
    #[serde(default)]
    pub frames: u32,
    #[serde(default)]
    pub live_url: Option<String>,
}

/// `hub.integration_session_stop`: a step of a session's stop, as the hub
/// takes it: `stopping` as it begins, then `stopped`, `reaped` or
/// `teardown_failed`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct IntegrationSessionEnd {
    pub session_id: IntegrationSessionId,
    pub state: IntegrationSessionState,
    #[serde(default)]
    pub reason: Option<IntegrationSessionStopReason>,
    #[serde(default)]
    pub error: Option<String>,
}

/// `hub.integration_vault_lock`: a vault's lock, and the session that kept
/// it open stopped.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct IntegrationVaultLock {
    pub integration_id: String,
    #[serde(default)]
    pub session_id: Option<IntegrationSessionId>,
    #[serde(default)]
    pub reason: Option<IntegrationSessionStopReason>,
}

/// `integration_session.takeover`: who drives a cloud sandbox's screen from
/// now on. Asked again as it stands, nothing changes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IntegrationSessionTakeover {
    pub session_id: IntegrationSessionId,
    /// `human` takes it over; `agent` hands it back.
    pub mode: ScreenController,
}

/// What [`SESSION_VNC_TICKET_READ`] takes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SessionVncTicketArgs {
    pub session_id: IntegrationSessionId,
}

/// The first message of an end-to-end stream (`/e2e`, or through a relay)
/// that is a screen's VNC, not the feed's: what the path and subprotocols
/// say on a WebSocket of its own.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionVncHello {
    pub t: SessionVncHelloTag,
    pub session_id: IntegrationSessionId,
    pub ticket: String,
}

/// [`SessionVncHello`]'s `t`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SessionVncHelloTag {
    #[serde(rename = "session_vnc")]
    SessionVnc,
}

// ---------------------------------------------------------------- checks

/// A label as it is kept: control characters dropped, trimmed, at most
/// [`INTEGRATION_SESSION_LABEL_MOST`] characters.
pub fn session_label(text: &str) -> String {
    let plain: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let words: Vec<&str> = plain.split_whitespace().collect();
    words.join(" ").chars().take(INTEGRATION_SESSION_LABEL_MOST).collect()
}

/// A provider's id for a session as it is kept: one word of plain
/// characters (a UUID or a ULID keeps whole), never an address (`://`) nor
/// a known key (`bu_…`, `sk-…`, a JWT), at most
/// [`INTEGRATION_SESSION_PROVIDER_ID_MOST`]. Length alone never makes an id
/// a secret: Run Cloud's simulators and Browser Use's sessions are UUIDs.
pub fn provider_session_id(text: &str) -> String {
    let word = text.trim();
    if word.contains("://") || word.chars().any(|c| c.is_whitespace() || c.is_control()) || key_prefixed(word) {
        return String::new();
    }
    word.chars().take(INTEGRATION_SESSION_PROVIDER_ID_MOST).collect()
}

/// A plain `https://` address, kept without its query, fragment or any
/// sign-in in it; none for any other (`http:`, `ws:`, a CDP endpoint, a
/// `javascript:` link, text with spaces).
pub fn https_url(text: &str) -> Option<String> {
    let text = text.trim();
    if text.len() > INTEGRATION_SESSION_URL_MOST || text.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    let (scheme, rest) = text.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("https") {
        return None;
    }
    let rest = rest.split(['?', '#']).next().unwrap_or_default();
    let (authority, path) = match rest.find('/') {
        Some(at) => rest.split_at(at),
        None => (rest, ""),
    };
    // No sign-in in the address, and a host.
    if authority.is_empty() || authority.contains('@') || authority.starts_with(':') {
        return None;
    }
    let host = authority.rsplit_once(':').map_or(authority, |(host, _)| host);
    if host.is_empty() || !host.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '[' | ']' | ':')) {
        return None;
    }
    // A browser's debugging host (`<id>.cdp1.browser-use.com`,
    // `connect.browser-use.com`) is a bearer credential, never a live view.
    let host = host.to_ascii_lowercase();
    let labels: Vec<&str> = host.split('.').collect();
    if labels.iter().any(|label| label.starts_with("cdp") || label.contains("devtools")) || (host.ends_with("browser-use.com") && labels.first() == Some(&"connect")) {
        return None;
    }
    // A browser's debugging endpoint is never a live view.
    let lower = path.to_ascii_lowercase();
    if lower.contains("/devtools/") || lower.contains("/cdp") {
        return None;
    }
    Some(format!("https://{}{path}", authority.to_ascii_lowercase()))
}

/// Browser Use's one viewer host whose live view may be shown in a frame of
/// Pill's.
pub const LIVE_EMBED_HOST: &str = "live.browser-use.com";

/// The domain Run Cloud's signed simulator viewers are served under, one
/// fleet host each (`ios-prod-20.run.cloud`, `android-prod-3.run.cloud`).
pub const RUN_CLOUD_VIEWER_DOMAIN: &str = "run.cloud";

/// Whether a host is one of Run Cloud's simulator viewers: exactly one
/// label under `run.cloud`, `ios-…` or `android-…`, of lower-case letters,
/// digits and dashes, ending with a letter or a digit; never a build host
/// (`…-box`), nor `run.cloud`, `api.`, `mcp.`, `docs.` or `dl.`, nor a
/// label under another (`a.ios-prod-1.run.cloud`).
pub fn run_cloud_viewer_host(host: &str) -> bool {
    let Some(label) = host.strip_suffix(".run.cloud") else { return false };
    let Some(rest) = label.strip_prefix("ios-").or_else(|| label.strip_prefix("android-")) else { return false };
    !rest.is_empty()
        && rest.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && rest.as_bytes().last().is_some_and(u8::is_ascii_alphanumeric)
        && !label.ends_with("-box")
}

/// A session's live view as it may be shown in a frame: no sign-in, no
/// port, never a debugging path or a backslash, at most
/// [`INTEGRATION_SESSION_URL_MOST`], its query kept, its fragment dropped
/// but for what connects Browser Use's viewer, and only on one of two kinds
/// of host:
///
/// - Browser Use's viewer, exactly `https://live.browser-use.com` (its
///   query kept when there is one, `?wss=…` from its older API; of its
///   fragment, where its v4 API puts it, `#wss=…` alone: the viewer reads
///   its switches there too, over the query's);
/// - a Run Cloud simulator's signed viewer ([`run_cloud_viewer_host`]),
///   with its query (`?device=…&token=…`): one without connects to
///   nothing, so it is none.
///
/// Never written to the record: [`https_url`] keeps the row's.
pub fn live_embed_url(text: &str) -> Option<String> {
    let text = text.trim();
    // A backslash anywhere (a browser reads it as `/`) is refused, as the
    // app's own check refuses it.
    if text.len() > INTEGRATION_SESSION_URL_MOST || text.chars().any(|c| c.is_whitespace() || c.is_control() || c == '\\') {
        return None;
    }
    let (scheme, rest) = text.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("https") {
        return None;
    }
    let (rest, fragment) = rest.split_once('#').unwrap_or((rest, ""));
    let end = rest.find(['/', '?']).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(end);
    // The raw authority: a port (`:443` too), a sign-in (`@`) or anything
    // but a host is refused before any host is compared.
    if authority.is_empty() || !authority.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-')) {
        return None;
    }
    let host = authority.to_ascii_lowercase();
    let run_cloud = run_cloud_viewer_host(&host);
    if host != LIVE_EMBED_HOST && !run_cloud {
        return None;
    }
    let (path, query) = match tail.split_once('?') {
        Some((path, query)) => (path, Some(query)),
        None => (tail, None),
    };
    let lower = path.to_ascii_lowercase();
    if lower.contains("/devtools/") || lower.contains("/cdp") || lower.contains('\\') {
        return None;
    }
    let path = if path.is_empty() { "/" } else { path };
    let (mark, query) = match query {
        Some(query) if !query.is_empty() => ("?", query),
        // A Run Cloud viewer without its signed query connects to nothing.
        _ if run_cloud => return None,
        _ => ("", ""),
    };
    let (hash, wss) = match viewer_fragment(fragment) {
        Some(wss) if !run_cloud => ("#wss=", wss),
        _ => ("", ""),
    };
    Some(format!("https://{host}{path}{mark}{query}{hash}{wss}"))
}

/// What connects Browser Use's viewer in its fragment (`#wss=…`), as
/// written: none where it is empty, or a second `#` follows.
fn viewer_fragment(fragment: &str) -> Option<&str> {
    if fragment.contains('#') {
        return None;
    }
    fragment.split('&').find_map(|pair| pair.strip_prefix("wss=")).filter(|wss| !wss.is_empty())
}

/// A Run Cloud simulator's signed viewer alone ([`live_embed_url`] on a
/// [`run_cloud_viewer_host`]): what `_meta["runcloud/viewerUrl"]` may give,
/// and the only live view a Run Cloud session takes.
pub fn run_cloud_viewer_url(text: &str) -> Option<String> {
    live_embed_url(text).filter(|url| embed_host(url).is_some_and(run_cloud_viewer_host))
}

/// Browser Use's own viewer alone ([`live_embed_url`] on exactly
/// [`LIVE_EMBED_HOST`]): the only live view a cloud browser takes, so a page
/// the browser reads can never pass off another provider's viewer as its own.
pub fn browser_use_viewer_url(text: &str) -> Option<String> {
    live_embed_url(text).filter(|url| embed_host(url) == Some(LIVE_EMBED_HOST))
}

/// [`browser_use_viewer_url`] with what it shows nothing without, and
/// nothing dropped of what was given: a query and no fragment, or a fragment
/// that is `wss=…` alone, the query then naming no other. The live view of a
/// browser looked up for its session, never one made to fit.
pub fn browser_use_whole_viewer_url(text: &str) -> Option<String> {
    let url = browser_use_viewer_url(text)?;
    let whole = match text.trim().split_once('#') {
        None => url.contains('?'),
        Some((before, fragment)) => {
            let query = before.split_once('?').map_or("", |(_, query)| query);
            let alone = viewer_fragment(fragment).is_some_and(|wss| fragment.len() == "wss=".len() + wss.len());
            alone && !query.split('&').any(|pair| pair.starts_with("wss="))
        }
    };
    whole.then_some(url)
}

/// The one host whose viewer of a cloud sandbox's screen may be shown in a
/// frame of Pill's: instabox.sh's.
pub const SANDBOX_VIEWER_HOST: &str = "dashboard.instabox.sh";

/// A cloud sandbox's screen in its provider's own viewer, as it may be
/// framed: exactly `https://dashboard.instabox.sh/desktop/<id>`, with
/// `#token=<token>` and nothing else (a query, a port, a sign-in, another
/// switch of its fragment and a path past the id are each refused, never
/// dropped). The token is a credential: the whole address is kept in memory
/// alone.
pub fn sandbox_viewer_url(text: &str) -> Option<String> {
    let text = text.trim();
    if text.len() > INTEGRATION_SESSION_URL_MOST {
        return None;
    }
    let rest = text.strip_prefix("https://")?.strip_prefix(SANDBOX_VIEWER_HOST)?.strip_prefix("/desktop/")?;
    let (id, token) = rest.split_once("#token=")?;
    let plain = |s: &str, more: &[u8]| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || more.contains(&b));
    // Letters, digits and what a base64, a JWT or a percent escape has: no
    // `&`, `#`, space or quote.
    let ok = id.len() <= INTEGRATION_SESSION_PROVIDER_ID_MOST && plain(id, b"-_") && plain(token, b"-_.~+/=%");
    ok.then(|| text.to_owned())
}

/// The host of an address [`live_embed_url`] gave.
fn embed_host(url: &str) -> Option<&str> {
    url.strip_prefix("https://").and_then(|rest| rest.split(['/', '?', '#']).next())
}

/// Whether a picture's type may be sent as a live frame.
pub fn pip_mime_ok(mime: &str) -> bool {
    matches!(mime, "image/png" | "image/jpeg" | "image/webp")
}

/// Names a secret is passed under: their values are never kept.
const SECRET_NAMES: &[&str] = &[
    "browser_use_api_key",
    "bw_session",
    "bao_token",
    "vault_token",
    "api_key",
    "apikey",
    "x-api-key",
    "api-key",
    "access_token",
    "refresh_token",
    "id_token",
    "token",
    "secret",
    "password",
    "authorization",
    "cdpurl",
    "cdp_url",
    "wsendpoint",
    "ws_endpoint",
    "session_token",
];

/// Whether a word starts as a known key does: `bu_…`, `sk-…`, a GitHub or
/// Slack token, a Vault token, a JWT.
fn key_prefixed(word: &str) -> bool {
    const PREFIXES: &[&str] = &["bu_", "sk-", "sk_", "ghp_", "gho_", "ghs_", "ghu_", "github_pat_", "xoxb-", "xoxp-", "hvs.", "hvb.", "eyj"];
    let lower = word.to_ascii_lowercase();
    PREFIXES.iter().any(|p| lower.starts_with(p) && word.len() >= p.len() + 12)
}

/// Whether a word looks like a secret on its own in what a provider said:
/// a known key, or a long run of key-like characters.
fn secret_like(word: &str) -> bool {
    key_prefixed(word) || (word.len() >= 32 && word.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/' | '+' | '=')))
}

/// Characters that end a word in what a provider said: JSON's and a
/// header's or an assignment's.
fn delimiter(c: char) -> bool {
    c.is_whitespace() || matches!(c, '"' | '\'' | '{' | '}' | '[' | ']' | ',' | ':' | '=' | ';' | '(' | ')' | '<' | '>')
}

/// Every address in `text` (`scheme://…`, up to a space or a quote, a
/// bracket or a comma), as the hub may keep it: `https://` without its
/// query, a CDP host or any other scheme redacted.
fn scrub_addresses(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("://") {
        // The scheme starts after the last character that cannot be in one:
        // past its whole width, so a quote or arrow of more than one byte
        // right before it is never cut through.
        let start = rest[..at].char_indices().rev().find(|(_, c)| !(c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-'))).map_or(0, |(i, c)| i + c.len_utf8());
        let after = &rest[at + 3..];
        let end = at + 3 + after.find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | ',' | ')' | ']' | '}')).unwrap_or(after.len());
        out.push_str(&rest[..start]);
        let address = &rest[start..end];
        let scheme = &rest[start..at];
        match https_url(address).filter(|_| scheme.eq_ignore_ascii_case("https")) {
            Some(kept) => out.push_str(&kept),
            None => out.push_str(REDACTED_ADDRESS),
        }
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

const REDACTED: &str = "[redacted]";
const REDACTED_ADDRESS: &str = "[redacted-address]";

/// One word of what a provider said, written out scrubbed: `owed` says the
/// word is a secret's value (after its name, or `Bearer`), and is set when
/// this word names one.
fn scrub_word(word: &mut String, out: &mut String, owed: &mut bool) -> bool {
    if word.is_empty() {
        return false;
    }
    let lower = word.to_ascii_lowercase();
    if lower == "redacted-address" {
        out.push_str(word);
        *owed = false;
    } else if *owed {
        // `Authorization: Bearer <token>`: the scheme stays, its token goes.
        if lower == "bearer" || lower == "basic" || lower == "token" {
            out.push_str(word);
        } else {
            out.push_str(REDACTED);
            *owed = false;
            word.clear();
            return true;
        }
    } else if lower == "bearer" || lower == "basic" || SECRET_NAMES.iter().any(|name| lower == *name || lower.ends_with(&format!("_{name}")) || lower.ends_with(&format!("-{name}"))) {
        out.push_str(word);
        *owed = true;
    } else if secret_like(word) {
        out.push_str(REDACTED);
    } else {
        out.push_str(word);
    }
    word.clear();
    false
}

/// What a provider said, scrubbed of anything secret and cut to
/// [`INTEGRATION_SESSION_ERROR_MOST`]. Read as words split on spaces and on
/// JSON's, a header's and an assignment's marks (`"{}[],:=`), so compact
/// JSON is read word by word: the value after a secret's name
/// (`BW_SESSION=…`, `"access_token":"…"`, `Authorization: Bearer …`, a
/// bare `Bearer …` or `Basic …`) goes, every address is kept `https://`
/// alone without its query (a socket, CDP or other address goes), and any
/// word that looks like a key goes.
pub fn session_error(text: &str) -> String {
    let plain: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let scrubbed = scrub_addresses(&plain);
    let mut out = String::with_capacity(scrubbed.len());
    // The next word is a secret's value.
    let mut owed = false;
    let mut word = String::new();
    // A secret's value goes whole: up to its closing quote when it was
    // quoted, else to the next space (`Basic user:pass`, `token=v1:a:b`).
    let mut skipping: Option<char> = None;
    let mut opened: Option<char> = None;
    for c in scrubbed.chars() {
        if let Some(until) = skipping {
            if c == until || c.is_whitespace() {
                skipping = None;
                out.push(c);
            }
            continue;
        }
        if delimiter(c) {
            if scrub_word(&mut word, &mut out, &mut owed) && !c.is_whitespace() && Some(c) != opened {
                skipping = Some(opened.unwrap_or(' '));
                opened = None;
                continue;
            }
            out.push(c);
            opened = matches!(c, '"' | '\'').then_some(c);
        } else {
            word.push(c);
        }
    }
    scrub_word(&mut word, &mut out, &mut owed);
    let words: Vec<&str> = out.split_whitespace().collect();
    words.join(" ").chars().take(INTEGRATION_SESSION_ERROR_MOST).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integration_session_enums_are_snake_case_on_the_wire() {
        for (kind, word) in [
            (IntegrationSessionKind::RunCloudIos, "run_cloud_ios"),
            (IntegrationSessionKind::RunCloudAndroid, "run_cloud_android"),
            (IntegrationSessionKind::BrowserUseCloud, "browser_use_cloud"),
            (IntegrationSessionKind::VaultUnlock, "vault_unlock"),
            (IntegrationSessionKind::SandboxDesktop, "sandbox_desktop"),
            (IntegrationSessionKind::SandboxAndroid, "sandbox_android"),
        ] {
            assert_eq!(serde_json::to_value(kind).unwrap(), serde_json::json!(word));
            assert_eq!(kind.as_str(), word);
        }
        for (mode, word) in [(LiveStreamMode::Vnc, "vnc"), (LiveStreamMode::Iframe, "iframe"), (LiveStreamMode::Frames, "frames")] {
            assert_eq!((serde_json::to_value(mode).unwrap(), mode.as_str()), (serde_json::json!(word), word));
        }
        for (who, word) in [(ScreenController::Agent, "agent"), (ScreenController::Human, "human")] {
            assert_eq!((serde_json::to_value(who).unwrap(), who.as_str()), (serde_json::json!(word), word));
        }
        for (state, word) in [
            (IntegrationSessionState::Active, "active"),
            (IntegrationSessionState::Stopping, "stopping"),
            (IntegrationSessionState::Stopped, "stopped"),
            (IntegrationSessionState::Reaped, "reaped"),
            (IntegrationSessionState::TeardownFailed, "teardown_failed"),
        ] {
            assert_eq!(serde_json::to_value(state).unwrap(), serde_json::json!(word));
            assert_eq!(state.as_str(), word);
        }
        for (reason, word) in [
            (IntegrationSessionStopReason::Manual, "manual"),
            (IntegrationSessionStopReason::IdleTtl, "idle_ttl"),
            (IntegrationSessionStopReason::HardTtl, "hard_ttl"),
            (IntegrationSessionStopReason::ThreadSettled, "thread_settled"),
            (IntegrationSessionStopReason::ThreadArchived, "thread_archived"),
            (IntegrationSessionStopReason::ThreadCrashed, "thread_crashed"),
            (IntegrationSessionStopReason::ProviderClosed, "provider_closed"),
            (IntegrationSessionStopReason::HubRecovery, "hub_recovery"),
        ] {
            assert_eq!(serde_json::to_value(reason).unwrap(), serde_json::json!(word));
            assert_eq!(reason.as_str(), word);
        }
        assert!(!IntegrationSessionKind::VaultUnlock.metered() && IntegrationSessionKind::BrowserUseCloud.metered());
    }

    #[test]
    fn integration_session_https_url_keeps_plain_https_alone() {
        assert_eq!(https_url("https://Live.Run.Cloud/s/abc?token=sekrit#x").as_deref(), Some("https://live.run.cloud/s/abc"));
        assert_eq!(https_url("https://example.com").as_deref(), Some("https://example.com"));
        for bad in [
            "http://example.com",
            "wss://connect.browser-use.com/devtools/browser/1",
            "ws://127.0.0.1:9222",
            "javascript:alert(1)",
            "https://user:pass@example.com/x",
            "https://example.com/devtools/browser/abc",
            "https://example.com/cdp?x",
            "https:// example.com",
            "",
            "data:image/png;base64,AAAA",
        ] {
            assert_eq!(https_url(bad), None, "{bad}");
        }
    }

    #[test]
    fn integration_session_live_embed_url_keeps_its_query_on_its_one_host() {
        assert_eq!(
            live_embed_url("  https://Live.Browser-Use.com/?wss=wss%3A%2F%2Fx.cdp1.browser-use.com%2Fdevtools&theme=dark#frag ").as_deref(),
            Some("https://live.browser-use.com/?wss=wss%3A%2F%2Fx.cdp1.browser-use.com%2Fdevtools&theme=dark")
        );
        assert_eq!(live_embed_url("https://live.browser-use.com").as_deref(), Some("https://live.browser-use.com/"));
        assert_eq!(live_embed_url("https://live.browser-use.com?wss=a").as_deref(), Some("https://live.browser-use.com/?wss=a"));
        assert_eq!(live_embed_url("https://live.browser-use.com/v/abc?").as_deref(), Some("https://live.browser-use.com/v/abc"));
        for bad in [
            "http://live.browser-use.com/?wss=a",
            "https://user@live.browser-use.com/?wss=a",
            "https://user:pw@live.browser-use.com/",
            "https://live.browser-use.com:443/?wss=a",
            "https://live.browser-use.com.evil.example/?wss=a",
            "https://evil.example/live.browser-use.com",
            "https://xlive.browser-use.com/",
            "https://connect.browser-use.com/?wss=a",
            "https://live.browser-use.com/devtools/browser/1",
            "https://live.browser-use.com/cdp?x",
            "https://live.browser-use.com/a\\b",
            "https://live.browser-use.com/ x",
            "javascript:alert(1)",
            "",
        ] {
            assert_eq!(live_embed_url(bad), None, "{bad}");
        }
        assert_eq!(live_embed_url(&format!("https://live.browser-use.com/?wss={}", "a".repeat(INTEGRATION_SESSION_URL_MOST))), None);
        // The row keeps it without its query.
        assert_eq!(https_url("https://live.browser-use.com/?wss=a").as_deref(), Some("https://live.browser-use.com/"));
        // Its address is never printed by Debug.
        let event = IntegrationSessionLiveUrlEvent { session_id: "ise_01JD0000000000000000000001".parse().unwrap(), thread_id: None, seq: 1, live_url: "https://live.browser-use.com/?wss=sekrit".into() };
        assert!(!format!("{event:?}").contains("sekrit"));
        let got = IntegrationSessionFramesGot { req: 1, session_id: event.session_id.clone(), frames: Vec::new(), live_url: Some(event.live_url.clone()), live_url_seq: Some(1) };
        let printed = format!("{got:?}");
        assert!(!printed.contains("sekrit") && !printed.contains("wss") && printed.contains("[redacted]"), "{printed}");
    }

    /// Browser Use's v4 API puts what connects its viewer in the fragment:
    /// kept as written, and nothing else of the fragment, whose switches
    /// would stand over the query's.
    #[test]
    fn integration_session_live_embed_url_keeps_browser_uses_v4_fragment_alone() {
        const WSS: &str = "wss%3A%2F%2F0b1c.us-east-2a.cdp.browser-use.com%2F%3Ftoken%3Dsekrit~.x";
        let v4 = format!("https://live.browser-use.com#wss={WSS}");
        let kept = format!("https://live.browser-use.com/#wss={WSS}");
        for whole in [v4.clone(), kept.clone(), format!("  HTTPS://Live.Browser-Use.com/#wss={WSS} ")] {
            assert_eq!(live_embed_url(&whole).as_deref(), Some(kept.as_str()), "{whole}");
            assert_eq!(browser_use_whole_viewer_url(&whole).as_deref(), Some(kept.as_str()), "{whole}");
        }
        assert_eq!(browser_use_viewer_url(&v4).as_deref(), Some(kept.as_str()), "its host is read without its fragment");
        assert_eq!(browser_use_whole_viewer_url("https://live.browser-use.com/?theme=dark#wss=a?b").as_deref(), Some("https://live.browser-use.com/?theme=dark#wss=a?b"));
        // Its own switches go; one that carried any is not whole.
        for more in [format!("{v4}&readOnly=false"), format!("https://live.browser-use.com/#readOnly=false&wss={WSS}&ui=true"), format!("{v4}&wss=other")] {
            assert_eq!(live_embed_url(&more).as_deref(), Some(kept.as_str()), "{more}");
            assert_eq!(browser_use_whole_viewer_url(&more), None, "{more}");
        }
        // Any other fragment goes whole, and connects to nothing.
        for none in ["#", "#junk", "#wss=", "#wss", "#xwss=a", "#WSS=a", "#%77ss=a", "#wss=a#b", "#wss=&wss=a"] {
            let given = format!("https://live.browser-use.com/{none}");
            assert_eq!(live_embed_url(&given).as_deref(), Some("https://live.browser-use.com/"), "{given}");
            assert_eq!(browser_use_whole_viewer_url(&given), None, "{given}");
        }
        // Two that connect it, one over the other: not whole.
        assert_eq!(browser_use_whole_viewer_url("https://live.browser-use.com/?wss=a#wss=b"), None);
        for bad in ["https://live.browser-use.com/#wss=a\\b", "https://live.browser-use.com/#wss=a b", "https://live.browser-use.com/#wss=a\u{7}", "https://live.browser-use.com.evil.example/#wss=a", "https://live.browser-use.com:443#wss=a", "https://evil.example#wss=a", "https://evil.example/#@live.browser-use.com/#wss=a"] {
            assert_eq!(live_embed_url(bad), None, "{bad}");
            assert_eq!(browser_use_whole_viewer_url(bad), None, "{bad}");
        }
        // Run Cloud's viewer takes none of it.
        assert_eq!(live_embed_url("https://ios-a.run.cloud/?token=t#wss=a").as_deref(), Some("https://ios-a.run.cloud/?token=t"));
        assert_eq!(live_embed_url("https://ios-a.run.cloud/#wss=a"), None);
        // Never in the row, nor in what a provider is said to have said.
        assert_eq!(https_url(&v4).as_deref(), Some("https://live.browser-use.com"));
        assert_eq!(https_url(&kept).as_deref(), Some("https://live.browser-use.com/"));
        assert!(!session_error(&format!("could not open {v4} now")).contains("sekrit"));
    }

    #[test]
    fn integration_session_live_embed_url_takes_run_cloud_viewers_with_their_signed_query_alone() {
        let ios = "https://ios-prod-20.run.cloud/?device=dev_1&project_id=prj_2&token=sekrit.sig#x";
        assert_eq!(live_embed_url(ios).as_deref(), Some("https://ios-prod-20.run.cloud/?device=dev_1&project_id=prj_2&token=sekrit.sig"));
        assert_eq!(run_cloud_viewer_url(ios).as_deref(), Some("https://ios-prod-20.run.cloud/?device=dev_1&project_id=prj_2&token=sekrit.sig"));
        assert_eq!(live_embed_url("https://Android-Prod-3.Run.Cloud?device=d&token=t").as_deref(), Some("https://android-prod-3.run.cloud/?device=d&token=t"));
        assert_eq!(live_embed_url("https://ios-a.run.cloud/v/1?token=t").as_deref(), Some("https://ios-a.run.cloud/v/1?token=t"));
        // Each provider's viewer is its own: never taken as the other's.
        assert_eq!(run_cloud_viewer_url("https://live.browser-use.com/?wss=a"), None);
        assert_eq!(browser_use_viewer_url(ios), None);
        assert_eq!(browser_use_viewer_url("https://live.browser-use.com/?wss=a").as_deref(), Some("https://live.browser-use.com/?wss=a"));
        assert_eq!(browser_use_whole_viewer_url("https://live.browser-use.com/?wss=a").as_deref(), Some("https://live.browser-use.com/?wss=a"));
        for bad in ["https://live.browser-use.com/", "https://live.browser-use.com/?", "https://live.browser-use.com/?wss=a#b", ios] {
            assert_eq!(browser_use_whole_viewer_url(bad), None, "{bad}");
        }
        // A backslash anywhere, the query too, is refused.
        assert_eq!(live_embed_url("https://ios-prod-20.run.cloud/?token=a\\b"), None);
        assert_eq!(live_embed_url("https://live.browser-use.com/?wss=a\\b"), None);
        for host in ["ios-prod-20.run.cloud", "android-prod-3.run.cloud", "ios-x.run.cloud", "android-eu-west-1a.run.cloud"] {
            assert!(run_cloud_viewer_host(host), "{host}");
        }
        for host in ["run.cloud", "api.run.cloud", "mcp.run.cloud", "docs.run.cloud", "dl.run.cloud", "live.run.cloud", "ios-box.run.cloud", "ios-prod-box.run.cloud", "android-box.run.cloud", "a.ios-prod-1.run.cloud", "ios-.run.cloud", "ios-prod-.run.cloud", "ios-.run.cloud", "ios-Prod.run.cloud", "ios_prod.run.cloud", "ios-prod-1.run.cloud.evil.example", "ios-prod-1.run.clouds", "xios-prod-1.run.cloud", "ios.run.cloud"] {
            assert!(!run_cloud_viewer_host(host), "{host}");
        }
        for bad in [
            // Stripped of its signed query: it connects to nothing.
            "https://ios-prod-20.run.cloud/",
            "https://ios-prod-20.run.cloud",
            "https://ios-prod-20.run.cloud/?",
            "https://ios-prod-20.run.cloud/#token=t",
            "http://ios-prod-20.run.cloud/?token=t",
            "https://ios-prod-20.run.cloud:443/?token=t",
            "https://ios-prod-20.run.cloud:8443/?token=t",
            "https://user@ios-prod-20.run.cloud/?token=t",
            "https://u:p@ios-prod-20.run.cloud/?token=t",
            "https://run.cloud/?token=t",
            "https://api.run.cloud/?token=t",
            "https://mcp.run.cloud/?token=t",
            "https://docs.run.cloud/?token=t",
            "https://dl.run.cloud/?token=t",
            "https://ios-prod-box.run.cloud/?token=t",
            "https://a.ios-prod-1.run.cloud/?token=t",
            "https://ios-prod-1.run.cloud.evil.example/?token=t",
            "https://ios-prod-1.run.cloud/devtools/x?token=t",
            "https://ios-prod-1.run.cloud/cdp?token=t",
            "https://ios-prod-1.run.cloud/a\\b?token=t",
            "https://ios-prod-1.run.cloud/?token=a b",
        ] {
            assert_eq!(live_embed_url(bad), None, "{bad}");
            assert_eq!(run_cloud_viewer_url(bad), None, "{bad}");
        }
        assert_eq!(live_embed_url(&format!("https://ios-prod-1.run.cloud/?token={}", "a".repeat(INTEGRATION_SESSION_URL_MOST))), None);
        // The row keeps it without its query; Debug never prints it.
        assert_eq!(https_url(ios).as_deref(), Some("https://ios-prod-20.run.cloud/"));
        let event = IntegrationSessionLiveUrlEvent { session_id: "ise_01JD0000000000000000000001".parse().unwrap(), thread_id: None, seq: 1, live_url: live_embed_url(ios).unwrap() };
        assert!(!format!("{event:?}").contains("sekrit"));
    }

    #[test]
    fn integration_session_error_never_keeps_a_secret() {
        let said = "failed: BROWSER_USE_API_KEY=bu_1234567890abcdefghij BW_SESSION=abc BAO_TOKEN=hvs.CAESIabcdefghijklmnop \
                    Authorization: Bearer eyJhbGciOiJIUzI1NiJ9.payload.sig cdpUrl=wss://connect.browser-use.com/x \
                    see https://api.run.cloud/v1/sim/1?access_token=zzz \"token\": \"abcd\" ok";
        let kept = session_error(said);
        for secret in ["bu_1234567890", "BW_SESSION=abc", "hvs.CAES", "eyJhbGci", "wss://", "connect.browser-use.com", "access_token=zzz", "abcd"] {
            assert!(!kept.contains(secret), "{secret} in {kept}");
        }
        assert!(kept.contains("https://api.run.cloud/v1/sim/1"), "{kept}");
        assert!(kept.starts_with("failed:"), "{kept}");
        assert!(session_error(&"x".repeat(1000)).chars().count() <= INTEGRATION_SESSION_ERROR_MOST);
        assert_eq!(session_label("  iPhone\n16\u{7}  Pro "), "iPhone 16 Pro");
        assert_eq!(session_label(&"a".repeat(200)).chars().count(), INTEGRATION_SESSION_LABEL_MOST);
        assert_eq!(provider_session_id("sim_01ABC"), "sim_01ABC");
        assert_eq!(provider_session_id("wss://x/devtools"), "");
        assert_eq!(provider_session_id("bu_1234567890abcdefghij"), "");
    }

    #[test]
    fn integration_session_provider_ids_keep_uuids_and_ulids_whole() {
        for id in ["550e8400-e29b-41d4-a716-446655440000", "01JD0000000000000000000001", "sim_42", "a7f3c2e1b9d84f6a8c0e5d2b1a9f7e3c4d5b6a7f8e9d0c1b"] {
            assert_eq!(provider_session_id(id), id, "{id}");
        }
        for bad in ["wss://x/devtools", "two words", "bu_1234567890abcdefghij", "eyJhbGciOiJIUzI1NiJ9.e30.sig", "sk-abcdefghijklmnopqr", ""] {
            assert_eq!(provider_session_id(bad), "", "{bad}");
        }
    }

    #[test]
    fn integration_session_error_scrubs_bearer_compact_json_and_cdp_hosts() {
        let bearer = session_error("Authorization: Bearer opaqueTok3n_x9 then failed");
        assert!(!bearer.contains("opaqueTok3n_x9"), "{bearer}");
        assert!(bearer.contains("Bearer") && bearer.contains("then failed"), "{bearer}");
        assert!(!session_error("retry with Bearer abc123def").contains("abc123def"));
        assert!(!session_error("Basic dXNlcjpwYXNz=").contains("dXNlcjpwYXNz"));
        let compact = session_error(r#"{"error":{"code":401,"access_token":"ya29.short"},"bw_session":"Zx8kq1vT"}"#);
        for secret in ["ya29.short", "Zx8kq1vT"] {
            assert!(!compact.contains(secret), "{secret} in {compact}");
        }
        assert!(compact.contains("401"), "{compact}");
        let cdp = session_error("open https://abc123.cdp1.browser-use.com/json and wss://connect.browser-use.com?apiKey=bu_x");
        assert!(!cdp.contains("cdp1") && !cdp.contains("connect.browser-use") && !cdp.contains("bu_x"), "{cdp}");
        assert_eq!(https_url("https://abc123.cdp1.browser-use.com/json"), None);
        assert_eq!(https_url("https://connect.browser-use.com/x"), None);
        assert_eq!(https_url("https://live.browser-use.com/v/abc").as_deref(), Some("https://live.browser-use.com/v/abc"));
        // A secret's value goes whole, never its tail after a `:`.
        let basic = session_error("Authorization: Basic user:pass then");
        assert!(!basic.contains("pass") && !basic.contains("user") && basic.ends_with("then"), "{basic}");
        let tail = session_error("token=v1:abc:def next");
        assert!(!tail.contains("abc") && !tail.contains("def") && tail.ends_with("next"), "{tail}");
        let quoted = session_error(r#"{"token":"v1:abc:def","code":7}"#);
        assert!(!quoted.contains("abc") && quoted.contains("code"), "{quoted}");
        assert!(!session_error("X-Browser-Use-API-Key: shortkey1 oops").contains("shortkey1"));
        let uuid = session_error("simulator 550e8400-e29b-41d4-a716-446655440000 is not ready");
        assert!(uuid.starts_with("simulator ") && uuid.ends_with("is not ready"), "{uuid}");
    }

    #[test]
    fn integration_session_error_never_cuts_a_wide_character_before_an_address() {
        let curly = session_error("Failed to connect to “wss://connect.example/devtools/browser/1”");
        assert!(curly.starts_with("Failed to connect to “") && !curly.contains("wss://"), "{curly}");
        let cjk = session_error("失败：https://api.run.cloud/v1?token=x");
        assert_eq!(cjk, "失败：https://api.run.cloud/v1");
        let arrow = session_error("see →https://x.example/p");
        assert_eq!(arrow, "see →https://x.example/p");
    }

    /// Only instabox.sh's own viewer of one sandbox, with its token and
    /// nothing else, is ever framed.
    #[test]
    fn a_sandboxs_viewer_is_one_address_exactly() {
        for ok in ["https://dashboard.instabox.sh/desktop/m_1#token=abc.DEF-1_2~", " https://dashboard.instabox.sh/desktop/m-9Zz#token=a%2Fb+c= "] {
            assert_eq!(sandbox_viewer_url(ok).as_deref(), Some(ok.trim()), "{ok}");
        }
        for not in [
            "http://dashboard.instabox.sh/desktop/m_1#token=t",
            "https://dashboard.instabox.sh:443/desktop/m_1#token=t",
            "https://x@dashboard.instabox.sh/desktop/m_1#token=t",
            "https://dashboard.instabox.sh.evil.example/desktop/m_1#token=t",
            "https://evil.dashboard.instabox.sh/desktop/m_1#token=t",
            "https://instabox.sh/desktop/m_1#token=t",
            "https://DASHBOARD.instabox.sh/desktop/m_1#token=t",
            "https://dashboard.instabox.sh/desktop/#token=t",
            "https://dashboard.instabox.sh/desktop/../api-keys#token=t",
            "https://dashboard.instabox.sh/desktop/m_1/x#token=t",
            "https://dashboard.instabox.sh/desktop/m_1?view=1#token=t",
            "https://dashboard.instabox.sh/desktop/m%2F1#token=t",
            "https://dashboard.instabox.sh/desktop/m_1",
            "https://dashboard.instabox.sh/desktop/m_1#token=",
            "https://dashboard.instabox.sh/desktop/m_1#token=t&view=0",
            "https://dashboard.instabox.sh/desktop/m_1#a=1&token=t",
            "https://dashboard.instabox.sh/desktop/m_1#token=t#x",
            "https://dashboard.instabox.sh/desktop/m_1#token=t\"onload",
            "https://dashboard.instabox.sh\\desktop\\m_1#token=t",
        ] {
            assert_eq!(sandbox_viewer_url(not), None, "{not}");
        }
        assert_eq!(live_embed_url("https://dashboard.instabox.sh/desktop/m_1#token=t"), None, "never taken for another kind's");
    }

    #[test]
    fn integration_session_due_at_is_the_first_of_idle_and_hard() {
        let row = IntegrationSessionRow {
            id: "ise_01JD0000000000000000000001".parse().unwrap(),
            kind: IntegrationSessionKind::RunCloudIos,
            integration_id: "run-cloud".into(),
            profile_id: None,
            thread_id: None,
            project_id: None,
            node_id: None,
            provider_session_id: "sim-1".into(),
            label: "iPhone".into(),
            live_url: None,
            state: IntegrationSessionState::Active,
            stop_reason: None,
            error: None,
            started_at: 1_000,
            last_activity_at: 2_000,
            idle_ttl_ms: 10_000,
            expires_at: Some(5_000),
            stopped_at: None,
            frame_count: 0,
            sandbox_os: None,
            live_stream_mode: None,
            width: None,
            height: None,
            controller: None,
            agent_paused: None,
            sandbox_provider: None,
            sandbox_made: None,
            created_rev: Revision(1),
            rev: Revision(1),
        };
        assert_eq!(row.due_at(), Some(5_000));
        assert_eq!(IntegrationSessionRow { expires_at: None, ..row.clone() }.due_at(), Some(12_000));
        let vault = IntegrationSessionRow { kind: IntegrationSessionKind::VaultUnlock, expires_at: Some(99_000), ..row.clone() };
        assert_eq!(vault.due_at(), Some(99_000), "a vault is held to its time alone");
        assert_eq!(IntegrationSessionRow { state: IntegrationSessionState::Stopping, ..row }.due_at(), None);
    }
}
