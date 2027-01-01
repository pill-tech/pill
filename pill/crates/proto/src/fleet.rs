//! Updates of the hub and the nodes: what the record keeps of a fleet
//! rollout, and what the hub and the nodes say to each other about one.
//!
//! The hub and every node upgrade on their own, in any order. A rollout is
//! the member's: one target version, rolled out in waves (a canary of one
//! or two nodes, then 10%, then 25%, then the rest), halted by itself when
//! more than 5% of the nodes tried fail or roll back. The target is kept
//! here, in the workspace row, so a node that is away when its wave comes
//! is updated when it is back ("Update queued (offline)"). Nodes a sandbox
//! provider started are never updated in place: they finish on the version
//! they booted, and new ones boot the new version. The node on the hub's
//! own machine shares the hub's binaries and goes with the hub, as one.
//!
//! Every node checks the release's signature and each byte's SHA-256
//! itself, whoever relayed the bytes to it.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::ids::{Millis, NodeId};

/// The fleet-wide release channel: public releases, signed on the
/// YubiKeys.
pub const DEFAULT_CHANNEL: &str = "stable";
/// The internal dogfood track: signed by its own software key, never taken
/// on `stable` (`pill_release::keys::pinned_root_for`).
pub const REDPILL_CHANNEL: &str = "redpill";
/// The channels a hub may follow. Kept equal to `pill_release::keys::CHANNELS`,
/// each of which has a release root of its own.
pub const CHANNELS: &[&str] = &[DEFAULT_CHANNEL, REDPILL_CHANNEL];

/// Above this share of the nodes tried (failed or rolled back), a rollout
/// halts by itself: 5%, in parts per thousand.
pub const HALT_ABOVE_PER_MILLE: u32 = 50;

/// The update the hub offers: a release it found and verified (signed by
/// the release root, not expired). Either one newer than the hub
/// (`updates_hub` true), or the release the hub runs already, offered to
/// the machines still behind the node build it names (`updates_hub` false).
/// None while the hub runs the newest and every machine runs what it needs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct UpdateAvailable {
    pub version: String,
    pub manifest_seq: u64,
    /// Unix seconds.
    pub published_at: u64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notes: String,
    /// When the hub last looked.
    pub checked_at: Millis,
    /// Taking it restarts the machines' engines, so threads running on
    /// them are interrupted (and resumed after). Read as `true` from a hub
    /// that did not say.
    #[serde(default = "yes")]
    pub interrupts_threads: bool,
    /// Connected machines are updated too, not the hub alone. Read as
    /// `true` from a hub that did not say.
    #[serde(default = "yes")]
    pub updates_nodes: bool,
    /// The hub itself is updated. `false` for a catch-up of the machines
    /// alone: the hub runs this release already, and `version` is that
    /// release (the hub's own, never the older node build it names in its
    /// `node_version`). Start it with `include_hub: false`; the machines
    /// behind are sent the node build, the hub is left as it is. Read as
    /// `true` from a hub that did not say.
    #[serde(default = "yes")]
    pub updates_hub: bool,
}

/// A rollout of one version to the fleet, as the record keeps it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FleetRollout {
    /// `fleet_target_version`: what every persistent node should run.
    pub target_version: String,
    pub channel: String,
    pub state: RolloutState,
    /// The wave under way: 0 the canary, 1 the first 10%, 2 the next 25%,
    /// 3 the rest, 4 the hub (with the node on its machine).
    pub wave: u8,
    /// The hub and the node on its machine go too, as one, once the nodes
    /// are done.
    #[serde(default = "yes")]
    pub include_hub: bool,
    pub started_at: Millis,
    /// Why it halted, in words, when it halted by itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub halted: Option<String>,
    /// Why it halted, as a code: what screens say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub halted_code: Option<FailureCode>,
    #[serde(default)]
    pub counts: FleetCounts,
    #[serde(default)]
    pub updated_at: Millis,
    /// When the member last resumed it, and always after the resume before
    /// it, even when the clock stepped back or it was resumed twice in a
    /// millisecond (the record makes it rise): a halt the hub reports from
    /// before then is stale and does not undo the resume, and the hub takes
    /// a resume once this rises past the one it read last.
    #[serde(default)]
    pub resumed_at: Millis,
}

fn yes() -> bool {
    true
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RolloutState {
    /// Waves go out as each one finishes.
    #[default]
    Rolling,
    /// The member paused it: nodes mid-update finish, no new one starts.
    Paused,
    /// The circuit breaker stopped it: too many failed or rolled back.
    Halted,
    /// The member called it off. The target is dropped.
    Cancelled,
    /// Every node it could reach runs the target, and the hub too.
    Done,
}

/// How a rollout stands, node by node, summed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FleetCounts {
    /// Persistent nodes the rollout is for.
    pub nodes: u32,
    /// Nodes with nothing left to do for it: updated (`done`) or `current`.
    /// On a cancelled rollout that includes every node left on the version
    /// it had (never told, or stopped before its swap), so `done` there is
    /// "settled", not "updated".
    pub done: u32,
    pub updating: u32,
    pub waiting: u32,
    /// Away when their wave came: updated when they are back.
    pub queued_offline: u32,
    pub failed: u32,
    pub rolled_back: u32,
    /// Sandbox nodes, never updated in place.
    pub skipped: u32,
}

impl FleetCounts {
    /// Failed or rolled back, of those tried, above 5%.
    pub fn over_threshold(&self) -> bool {
        let tried = self.done + self.failed + self.rolled_back;
        if tried == 0 {
            return false;
        }
        (self.failed + self.rolled_back) * 1000 > tried * HALT_ABOVE_PER_MILLE
    }
}

/// One node's part in a rollout, as the hub keeps it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NodeUpdateState {
    /// Nothing is under way for it: it runs the target already, or the
    /// rollout was called off (the target dropped) before it swapped,
    /// whichever version it runs.
    ///
    /// A node that stopped an update on the hub's cancel, or that holds
    /// none when told of one, says this.
    Current,
    /// Its wave has not come.
    #[default]
    Waiting,
    /// Its wave came while it was away.
    QueuedOffline,
    /// Fetching and checking the release.
    Staging,
    /// Staged and checked: waiting for its running work to reach a point
    /// where the swap keeps it.
    Draining,
    /// Swapping its binary and coming back.
    Swapping,
    Done,
    Failed,
    /// It came back on the version it had: its new binary did not start.
    RolledBack,
    /// A sandbox's node: finishes on its own version. Also a node with no
    /// build for its system, or a hub the desktop app updates.
    Skipped,
    /// A state a newer node or hub says that this one does not know.
    #[serde(other)]
    Unknown,
}

/// Where an update under way is, finer than its [`NodeUpdateState`]: said
/// beside `staging`, `draining` and `swapping` so a screen can show more
/// than "updating". Optional everywhere: a node or hub that says none is
/// shown by its state alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum UpdateStage {
    /// Checking the release's manifest and its signature.
    FetchingManifest,
    /// Fetching the release's file (`bytes_done` of `bytes_total`).
    Downloading,
    /// Checking the file's SHA-256, or the new binary's signature and the
    /// version it says.
    Verifying,
    /// Unpacking the release beside the running binaries.
    Unpacking,
    /// Waiting for running work to reach a point the swap keeps.
    Draining,
    /// Swapping the binaries and starting again.
    Restarting,
    /// A stage a newer node or hub says that this one does not know.
    #[serde(other)]
    Unknown,
}

/// How far an update under way has come. Every field is optional: what a
/// side does not know (an older node, a download of no known length) is
/// left out.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct UpdateProgress {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage: Option<UpdateStage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes_done: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes_total: Option<u64>,
    /// Turns still running, while it drains.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_turns: Option<u32>,
}

impl UpdateProgress {
    /// At `stage`, nothing more known.
    pub fn at(stage: UpdateStage) -> UpdateProgress {
        UpdateProgress { stage: Some(stage), ..UpdateProgress::default() }
    }

    /// `done` bytes of `total` fetched.
    pub fn downloading(done: u64, total: Option<u64>) -> UpdateProgress {
        UpdateProgress { stage: Some(UpdateStage::Downloading), bytes_done: Some(done), bytes_total: total, active_turns: None }
    }

    /// Draining, with `turns` still running when known.
    pub fn draining(turns: Option<u32>) -> UpdateProgress {
        UpdateProgress { stage: Some(UpdateStage::Draining), active_turns: turns, ..UpdateProgress::default() }
    }
}

/// How often a download says how far it has come: at most every
/// [`DOWNLOAD_EVERY_MS`], or sooner once it moved [`DOWNLOAD_STEP_PER_MILLE`]
/// of its length, and always at its start and its end. Keeps the frames of
/// a long download few whatever the link's speed.
pub const DOWNLOAD_EVERY_MS: Millis = 500;
/// 5%, in parts per thousand.
pub const DOWNLOAD_STEP_PER_MILLE: u64 = 50;

/// Decides when a download's progress is said ([`DOWNLOAD_EVERY_MS`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DownloadThrottle {
    /// When it last said, and the bytes it said; None before the first.
    said: Option<(Millis, u64)>,
}

impl DownloadThrottle {
    pub fn new() -> DownloadThrottle {
        DownloadThrottle::default()
    }

    /// Whether `done` bytes (of `total`, when known) at `now` are to be
    /// said; if so, they are taken as said. The first word and the last
    /// (`done` reaching `total`) are always said; the same count twice never.
    pub fn due(&mut self, done: u64, total: Option<u64>, now: Millis) -> bool {
        let due = match self.said {
            None => true,
            Some((_, said)) if said == done => false,
            Some((at, said)) => {
                let finished = total.is_some_and(|t| done >= t);
                let stepped = total.is_some_and(|t| t > 0 && done.saturating_sub(said).saturating_mul(1000) >= t.saturating_mul(DOWNLOAD_STEP_PER_MILLE));
                finished || stepped || now.saturating_sub(at) >= DOWNLOAD_EVERY_MS
            }
        };
        if due {
            self.said = Some((now, done));
        }
        due
    }
}

/// Why a node's or the hub's update did not go, or why a rollout halted, as
/// a fixed code. Screens say each in fixed words; what the node or the hub
/// said in its own words (stderr, a URL, an OS error) stays in the logs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FailureCode {
    /// The release has no build for this machine's system.
    NoArtifact,
    /// The release could not be downloaded.
    FetchFailed,
    /// Too little free disk space to download the release.
    NoSpace,
    /// The release's signature or a file's SHA-256 did not check.
    VerifyFailed,
    /// The release is not for this machine: its protocol range or minimum
    /// version leaves it out, or it would be a downgrade.
    Incompatible,
    /// An update was under way already.
    Busy,
    /// The new files could not be put in place.
    SwapFailed,
    /// The new version did not start, or did not say healthy: the old one
    /// was put back.
    StartFailed,
    /// Nothing was heard of the update in time.
    TimedOut,
    /// The node never answered its order: no word of it staging, failing
    /// or anything else came within the hub's ack timeout.
    NoAck,
    /// The node answered its order, then its staging (a download, a check,
    /// an unpack) stopped moving for longer than the hub's stall timeout,
    /// though it may still have said it was at it.
    Stalled,
    /// The node cannot update itself.
    Unsupported,
    /// The hub could not find or check the release.
    ReleaseUnavailable,
    /// Updates with the desktop app, not with the rollout.
    DesktopManaged,
    /// No `pill-watchdog` runs the hub, so it cannot swap itself: it is
    /// updated by hand, not with the rollout.
    NoWatchdog,
    /// Too many nodes failed or rolled back: the rollout halted itself.
    TooManyFailed,
    /// The node follows another release channel than the rollout's: it
    /// would refuse the release, and is left on what it runs.
    DifferentChannel,
    /// A sandbox provider's node: never updated in place, new ones start
    /// on the new version.
    Sandbox,
    /// A code a newer node or hub says that this one does not know.
    #[serde(other)]
    Other,
}

/// A node as a rollout sees it (`fleet.status`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NodeUpdate {
    pub node: NodeId,
    pub name: String,
    /// The version it runs, as it last said.
    #[serde(default)]
    pub version: String,
    pub state: NodeUpdateState,
    /// The wave it is in.
    pub wave: u8,
    pub connected: bool,
    /// Why it failed, rolled back or was skipped, as a code: never the
    /// node's own words, which stay in the hub's log.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<FailureCode>,
    #[serde(default)]
    pub at: Millis,
    /// The release the machine is shown as running, when the release the hub
    /// runs certifies its build (a hub-only release whose `node_version` the
    /// machine runs or is past): the hub's release, though `version` (always
    /// the machine's own binary's) is older. None: shown as `version`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_version: Option<String>,
    /// The catch-up offered (`UpdateAvailable` with `updates_hub: false`)
    /// reaches it: connected, able to update itself, of the workspace's
    /// channel, behind the node build the hub's release names and taken by
    /// it. False (and left out) otherwise, and with no catch-up offered.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub update_available: bool,
    /// Where its update under way is, finer than `state`: only while it
    /// stages, drains or swaps, and only from a node that says so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<UpdateProgress>,
    /// Its latest failed or rolled-back update, kept across a cancel, a
    /// resume and a new rollout: cleared once an update of it is done, or
    /// once it is seen connected running both a rollout's target and the
    /// version that failed (`NodeLastError::version`), or past them.
    /// Absent: none since, or from an older hub.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<NodeLastError>,
}

/// A node's latest update that did not go (`NodeUpdate::last_error`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NodeLastError {
    pub code: FailureCode,
    /// `failed` or `rolled_back`.
    pub state: NodeUpdateState,
    /// The version it was ordered to.
    #[serde(default)]
    pub version: String,
    /// The start of the rollout it was in (`FleetRollout::started_at`):
    /// with `version`, which rollout that was.
    #[serde(default)]
    pub rollout_started_at: Millis,
    /// When it failed.
    #[serde(default)]
    pub at: Millis,
    /// The state its update was in when it failed (staging, draining,
    /// swapping), when it was under way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub during: Option<NodeUpdateState>,
    /// The last stage it said it reached, when it said one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage: Option<UpdateStage>,
}

// ---------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------

/// `fleet.update_start`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FleetUpdateStart {
    /// The version to roll out. Left out: the update the hub found.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Update the hub (and the node on its machine) once the nodes are
    /// done. On unless said.
    #[serde(default = "yes")]
    pub include_hub: bool,
}

/// `hub.fleet_progress`: the hub's rollout moved on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FleetProgress {
    pub target_version: String,
    pub state: RolloutState,
    pub wave: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub halted: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub halted_code: Option<FailureCode>,
    pub counts: FleetCounts,
    /// The rollout's `resumed_at` the hub had read when it made this
    /// report: a halt from before the member's last resume is dropped.
    #[serde(default)]
    pub resumed_at: Millis,
    /// The rollout's `started_at` the report is of: one of an earlier start
    /// of the same version is dropped. 0 from an older hub.
    #[serde(default)]
    pub started_at: Millis,
}

/// `hub.update_checked`: what the hub found when it looked for a release.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct UpdateChecked {
    /// None: the hub runs the newest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub available: Option<UpdateAvailable>,
    /// The version the hub runs.
    pub running: String,
    /// The channel it looked on. A result for another channel than the
    /// workspace follows now (a check begun before a switch of tracks) is
    /// skipped, never taken as the new channel's. None from an older hub.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
}

/// Where the update of the desktop app that runs this hub stands
/// (`PILL_HUB_DESKTOP_MANAGED=1`), as the app says it (`desktop/src/control.rs`):
/// the hub and this app go to a release as one, which the app downloads,
/// checks and puts in itself. Told to every screen in the workspace's row
/// (`Workspace::desktop_update`), live, and None while there is nothing to say.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DesktopUpdateState {
    pub phase: DesktopUpdatePhase,
    /// The version the app runs.
    #[serde(default)]
    pub running_version: String,
    /// The newer version `phase` is about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub available_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_notes: Option<String>,
    /// How far a download has come, while one is under way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub downloaded_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_bytes: Option<u64>,
    #[serde(default)]
    pub install_mode: DesktopInstallMode,
    /// `fleet.desktop_restart` would put the update in now.
    #[serde(default)]
    pub can_restart: bool,
    /// The version running is new and has not proved itself yet: nothing
    /// takes its place until it has.
    #[serde(default)]
    pub unproven: bool,
    /// The app holds its updates back for now, and why (a code).
    #[serde(default)]
    pub held: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held_reason: Option<String>,
    /// Why `phase` is `error`; beside another phase, why the last look found
    /// nothing new to say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fault: Option<DesktopUpdateFault>,
    /// Where a build is had by hand, when the app cannot put one in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manual_url: Option<String>,
    /// When the app restarts into it by itself, unless that is called off
    /// first (`fleet.desktop_cancel_restart`): a moment, never what is left.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restart_at: Option<Millis>,
    /// Auto-update asked for that restart, not a person: the hub takes it
    /// back once it may not restart the app any more.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub restart_auto: bool,
    /// When it last moved.
    #[serde(default)]
    pub updated_at_ms: Millis,
}

impl DesktopUpdateState {
    /// Whether there is anything to tell a screen: an update to take, one
    /// under way, or why one did not go.
    pub fn is_active(&self) -> bool {
        !matches!(self.phase, DesktopUpdatePhase::Idle | DesktopUpdatePhase::Checking | DesktopUpdatePhase::Unknown)
    }

    /// The same but for how far a download has come and when it was said:
    /// what the record keeps moves only when this does not hold.
    pub fn same_standing(&self, other: &DesktopUpdateState) -> bool {
        *self == DesktopUpdateState { downloaded_bytes: self.downloaded_bytes, updated_at_ms: self.updated_at_ms, ..other.clone() }
    }
}

/// How far the desktop app's update is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DesktopUpdatePhase {
    /// Nothing newer is known.
    #[default]
    Idle,
    Checking,
    /// A newer build waits to be downloaded.
    Available,
    Downloading,
    Verifying,
    /// Downloaded and checked: it goes in when the app is restarted or quit.
    Ready,
    /// The app quits to put it in, and opens again.
    Restarting,
    Error,
    /// A phase a newer app says that this hub does not know.
    #[serde(other)]
    Unknown,
}

/// How the desktop app takes an update.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DesktopInstallMode {
    /// The app replaces itself.
    SelfUpdate,
    /// It would, but cannot write where it is.
    ReadOnly,
    /// Its package manager's to update, or the person's by hand.
    PackageManager,
    /// A way a newer app says that this hub does not know.
    #[default]
    #[serde(other)]
    Unknown,
}

/// Why the desktop app's update did not go: a code screens have words for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DesktopUpdateFault {
    Offline,
    FetchFailed,
    VerifyFailed,
    NoSpace,
    NoDesktopBuild,
    ReadOnly,
    PackageManager,
    SignatureInvalid,
    Expired,
    Downgrade,
    Cancelled,
    SwapFailed,
    /// A code a newer app says that this hub does not know.
    #[serde(other)]
    Unknown,
}

/// `hub.desktop_update`: where the update of the desktop app that runs the
/// hub stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HubDesktopUpdate {
    /// None: nothing to say of one, or no app says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update: Option<DesktopUpdateState>,
}

/// `workspace.set_release_channel`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SetReleaseChannel {
    /// `stable` or `redpill`; never a messaging `channel`.
    ///
    /// So named because a `channel` argument names a messaging channel
    /// everywhere else in a setting's ask and reach.
    pub release_channel: String,
}

/// What the hub rolls out by itself.
///
/// Verified releases on the track (`workspace.set_auto_update`). Off by
/// default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AutoUpdate {
    /// Never by itself: the member starts every rollout.
    #[default]
    Off,
    /// Only a release that interrupts no running thread.
    ///
    /// Told by `UpdateAvailable::interrupts_threads` being false.
    NonInterrupting,
    /// Every release on the track.
    All,
}

impl AutoUpdate {
    pub fn is_off(&self) -> bool {
        *self == AutoUpdate::Off
    }
}

// When in the day auto-update may start a rollout
// ([`AutoUpdateSchedule::window`]). A plain comment: a doc one is sent to
// every agent that may set it, beside the schedule's own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AutoUpdateTiming {
    // As soon as a release is found.
    #[default]
    Immediately,
    // 02:00 to 05:00.
    Night,
    // 05:00 to 07:00.
    Morning,
    // 20:00 to 23:00.
    Evening,
    // From `start_minute` to `end_minute`.
    Custom,
}

/// When auto-update may start: `night` 02:00-05:00, `morning` 05:00-07:00,
/// `evening` 20:00-23:00.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AutoUpdateSchedule {
    pub timing: AutoUpdateTiming,
    /// `custom` alone, minutes after midnight.
    // Below 1440. An end before the start is the next day's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_minute: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_minute: Option<u16>,
    /// IANA; none, the workspace's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timezone: Option<String>,
}

impl AutoUpdateSchedule {
    /// Nothing chosen: worth no field in the row.
    pub fn is_default(&self) -> bool {
        *self == AutoUpdateSchedule::default()
    }

    /// The minutes after midnight a rollout may start from and until (the
    /// end left out), local. None at any time (`immediately`), and for a
    /// `custom` one that does not say both: [`Self::allows_now`] tells them
    /// apart.
    pub fn window(&self) -> Option<(u16, u16)> {
        match self.timing {
            AutoUpdateTiming::Immediately => None,
            AutoUpdateTiming::Night => Some((2 * 60, 5 * 60)),
            AutoUpdateTiming::Morning => Some((5 * 60, 7 * 60)),
            AutoUpdateTiming::Evening => Some((20 * 60, 23 * 60)),
            AutoUpdateTiming::Custom => self.start_minute.zip(self.end_minute),
        }
    }

    /// Whether auto-update may start a rollout at `local_minute` (after
    /// midnight, in the schedule's zone). A window whose end is before its
    /// start runs past midnight. A `custom` one that names no span (the
    /// record keeps none) never does.
    pub fn allows_now(&self, local_minute: u16) -> bool {
        if self.timing == AutoUpdateTiming::Immediately {
            return true;
        }
        let Some((start, end)) = self.window() else { return false };
        match start.cmp(&end) {
            std::cmp::Ordering::Less => (start..end).contains(&local_minute),
            std::cmp::Ordering::Greater => local_minute >= start || local_minute < end,
            std::cmp::Ordering::Equal => false,
        }
    }

    /// The schedule as it is kept, or why it is refused: a `custom` one
    /// names two different minutes of the day; any other drops the minutes
    /// it was sent with, and `immediately` its zone too. Whether the zone is
    /// one the time zone database knows is the record's to check.
    pub fn checked(&self) -> Result<AutoUpdateSchedule, String> {
        use crate::notifications::{MINUTES_IN_DAY, TIMEZONE_MAX};
        if self.timing == AutoUpdateTiming::Immediately {
            return Ok(AutoUpdateSchedule::default());
        }
        let timezone = self.timezone.as_deref().map(str::trim).filter(|z| !z.is_empty()).map(str::to_owned);
        if timezone.as_deref().is_some_and(|z| z.chars().count() > TIMEZONE_MAX) {
            return Err(format!("the schedule's `timezone` is an IANA zone name of at most {TIMEZONE_MAX} characters"));
        }
        if self.timing != AutoUpdateTiming::Custom {
            return Ok(AutoUpdateSchedule { timing: self.timing, start_minute: None, end_minute: None, timezone });
        }
        let (Some(start), Some(end)) = (self.start_minute, self.end_minute) else {
            return Err("a `custom` schedule names its `start_minute` and `end_minute`".into());
        };
        if start >= MINUTES_IN_DAY || end >= MINUTES_IN_DAY {
            return Err(format!("the schedule's `start_minute` and `end_minute` are below {MINUTES_IN_DAY}"));
        }
        if start == end {
            return Err("the schedule's `start_minute` and `end_minute` are not the same".into());
        }
        Ok(AutoUpdateSchedule { timing: self.timing, start_minute: Some(start), end_minute: Some(end), timezone })
    }
}

/// `workspace.set_auto_update`: a patch. A field left out stays as it was.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SetAutoUpdate {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_update: Option<AutoUpdate>,
    // When auto-update may start, whole: the type says it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schedule: Option<AutoUpdateSchedule>,
    /// Installs nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_download: Option<bool>,
}

impl SetAutoUpdate {
    /// Auto-update's mode alone.
    pub fn mode(auto_update: AutoUpdate) -> SetAutoUpdate {
        SetAutoUpdate { auto_update: Some(auto_update), ..SetAutoUpdate::default() }
    }

    /// Whether it changes nothing: every field left out.
    pub fn is_empty(&self) -> bool {
        self.auto_update.is_none() && self.schedule.is_none() && self.auto_download.is_none()
    }
}

/// How the release offered stands on the hub's disk, while the workspace
/// downloads releases ahead of time (`Workspace::auto_update_download`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DownloadState {
    Downloading,
    /// Every file is on the hub's disk, checked. Nothing is installed.
    Ready,
    /// Tried again later by itself.
    Failed,
    /// Nothing of the release is downloaded for this hub or a machine it
    /// updates: the desktop app updates the hub, or nothing runs it to
    /// swap it, and no machine takes a file.
    NotNeeded,
    /// A state a newer hub says that this one does not know.
    #[serde(other)]
    Unknown,
}

/// The release offered, downloaded ahead of time (`fleet.status`'s
/// `download`): the hub's own file and one for each system of the machines
/// it updates.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct UpdateDownload {
    /// The release offered.
    pub version: String,
    pub state: DownloadState,
    /// Files on disk and checked, of `total`.
    pub ready: u32,
    pub total: u32,
    #[serde(default)]
    pub bytes_done: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes_total: Option<u64>,
    /// Why it failed: never the server's own words, which stay in the log.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<FailureCode>,
}

/// `hub.fleet_auto_start`: the hub starts a rollout of the update the
/// record holds, as the workspace's auto-update allows. The record checks
/// it again against the row (`update_available`, `auto_update`, the
/// rollout under way or last tried) before it starts anything.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FleetAutoStart {
    pub version: String,
    /// The channel the hub found it on.
    pub channel: String,
    /// The hub goes too: true for an update of the hub, false for a
    /// catch-up of the machines alone.
    #[serde(default = "yes")]
    pub include_hub: bool,
}

/// `fleet.status`'s arguments.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FleetStatusArgs {
    /// Only nodes in this state.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<NodeUpdateState>,
    /// At most this many nodes (default 500).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

/// `fleet.check`'s arguments: none.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FleetCheckArgs {}

// ---------------------------------------------------------------------------
// The node line
// ---------------------------------------------------------------------------

/// What a node can do for an update, said in its hello's capabilities.
pub const CAP_SELF_UPDATE: &str = "self_update";
/// Its harnesses and shells run under `pill-shim`, so a swap keeps them.
pub const CAP_SHIM: &str = "shim";
/// The release channel a node takes updates from, said in its hello's
/// capabilities as `release_channel:<channel>` (its own
/// `PILL_RELEASE_CHANNEL`). A node that names none is on `stable`.
pub const CAP_RELEASE_CHANNEL: &str = "release_channel:";

/// The capability naming `channel` ([`CAP_RELEASE_CHANNEL`]).
pub fn release_channel_capability(channel: &str) -> String {
    format!("{CAP_RELEASE_CHANNEL}{channel}")
}

/// The release channel a node's capabilities name: [`DEFAULT_CHANNEL`]
/// when they name none (a node from before channels).
pub fn release_channel_of(capabilities: &[String]) -> String {
    capabilities.iter().find_map(|c| c.strip_prefix(CAP_RELEASE_CHANNEL)).map(str::trim).filter(|c| !c.is_empty()).unwrap_or(DEFAULT_CHANNEL).to_owned()
}

/// `HubFrame::Update`: update to a release. The node fetches the bytes from
/// `artifact_url` (the hub's relay), checks the manifest's signature with
/// its own pinned root and its SHA-256, swaps, and comes back saying its
/// new version in its hello.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct UpdateOrder {
    pub id: String,
    pub version: String,
    /// The manifest's exact bytes, as signed.
    pub manifest: String,
    /// Its signatures, armored.
    pub signatures: Vec<String>,
    /// The artifact for the node's system, by name in the manifest.
    pub artifact: String,
    /// Where to fetch it: a path on the hub's node address
    /// (`/fleet/artifact/<name>`), or a full URL.
    pub artifact_url: String,
    /// A downgrade the member asked for.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub allow_downgrade: bool,
}

/// `HubFrame::UpdateCancel`: the rollout that sent order `id` was called
/// off. A node still staging or draining it stops there: its staged files
/// are taken away, its running turns go on untouched, and it says
/// `current` under the order's id. One that has begun to swap, holds
/// another order, or holds none passes it over. A node older than this
/// frame passes it over as `HubFrame::Unknown`, and the hub settles it by
/// what it comes back on, or at the deadline.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct UpdateCancel {
    pub id: String,
}

/// `NodeFrame::UpdateState`: how a node's update goes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct UpdateReport {
    pub id: String,
    pub version: String,
    pub state: NodeUpdateState,
    /// The node's own words, for the hub's log only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<FailureCode>,
    /// Where the update is, finer than `state`. Left out by an older node,
    /// and with a state that is no update under way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<UpdateProgress>,
}

/// What a node says in its hello of its last update, once it is back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct UpdateOutcome {
    pub id: String,
    /// The version it tried.
    pub to: String,
    /// `done` or `rolled_back`.
    pub state: NodeUpdateState,
    /// The node's own words, for the hub's log only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<FailureCode>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_breaker_trips_above_five_percent_of_those_tried() {
        let c = |done, failed, rolled_back| FleetCounts { done, failed, rolled_back, ..FleetCounts::default() };
        assert!(!c(0, 0, 0).over_threshold());
        assert!(!c(95, 5, 0).over_threshold(), "5% is not above 5%");
        assert!(c(94, 5, 1).over_threshold());
        assert!(c(1, 1, 0).over_threshold(), "a canary of two with one failure halts");
        assert!(!c(299, 0, 0).over_threshold());
    }

    #[test]
    fn a_state_or_code_from_a_newer_side_reads_as_unknown() {
        let state: NodeUpdateState = serde_json::from_str("\"repainting\"").unwrap();
        assert_eq!(state, NodeUpdateState::Unknown);
        let code: FailureCode = serde_json::from_str("\"cosmic_ray\"").unwrap();
        assert_eq!(code, FailureCode::Other);
        assert_eq!(serde_json::to_string(&FailureCode::NoWatchdog).unwrap(), "\"no_watchdog\"");
        assert_eq!(serde_json::to_string(&FailureCode::DifferentChannel).unwrap(), "\"different_channel\"");
        assert_eq!(serde_json::to_string(&FailureCode::Sandbox).unwrap(), "\"sandbox\"");
    }

    #[test]
    fn a_schedule_opens_and_closes_on_its_minutes_and_runs_past_midnight() {
        let of = |timing| AutoUpdateSchedule { timing, ..AutoUpdateSchedule::default() };
        let custom = |start, end| AutoUpdateSchedule { timing: AutoUpdateTiming::Custom, start_minute: Some(start), end_minute: Some(end), timezone: None };
        assert!((0..1440).all(|m| AutoUpdateSchedule::default().allows_now(m)), "immediately: at any minute");
        for (schedule, from, until) in [(of(AutoUpdateTiming::Night), 120, 300), (of(AutoUpdateTiming::Morning), 300, 420), (of(AutoUpdateTiming::Evening), 1200, 1380), (custom(600, 630), 600, 630)] {
            assert_eq!(schedule.window(), Some((from, until)));
            let open: Vec<u16> = (0..1440).filter(|m| schedule.allows_now(*m)).collect();
            assert_eq!(open, (from..until).collect::<Vec<_>>(), "{schedule:?}");
        }
        // 23:00 to 01:00.
        let late = custom(1380, 60);
        assert!([1380, 1439, 0, 59].into_iter().all(|m| late.allows_now(m)));
        assert!([60, 720, 1379].into_iter().all(|m| !late.allows_now(m)));
        // One that names no span is never open: nothing starts by a guess.
        assert!((0..1440).all(|m| !of(AutoUpdateTiming::Custom).allows_now(m) && !custom(60, 60).allows_now(m)));
    }

    #[test]
    fn a_schedule_is_checked_and_keeps_only_what_its_timing_uses() {
        let sent = |timing, start_minute, end_minute, zone: Option<&str>| AutoUpdateSchedule { timing, start_minute, end_minute, timezone: zone.map(str::to_owned) };
        use AutoUpdateTiming::{Custom, Immediately, Night};
        assert!(sent(Immediately, Some(1), Some(2), Some("Asia/Dubai")).checked().unwrap().is_default());
        assert_eq!(sent(Night, Some(1), Some(2), Some(" Asia/Dubai ")).checked().unwrap(), sent(Night, None, None, Some("Asia/Dubai")));
        assert_eq!(sent(Custom, Some(1380), Some(0), Some("  ")).checked().unwrap(), sent(Custom, Some(1380), Some(0), None));
        for bad in [sent(Custom, None, Some(1), None), sent(Custom, Some(1), None, None), sent(Custom, Some(1440), Some(1), None), sent(Custom, Some(1), Some(1440), None), sent(Custom, Some(5), Some(5), None), sent(Night, None, None, Some(&"z".repeat(65)))] {
            assert!(bad.checked().is_err(), "{bad:?}");
        }
        // Its timing is always said: minutes alone are never read as `immediately`.
        assert!(serde_json::from_str::<AutoUpdateSchedule>(r#"{"start_minute":1,"end_minute":2}"#).is_err());
    }

    /// The patch reads and writes what an older app and hub say of the mode
    /// alone.
    #[test]
    fn auto_updates_patch_reads_the_mode_alone_as_before() {
        let old: SetAutoUpdate = serde_json::from_str(r#"{"auto_update":"all"}"#).unwrap();
        assert_eq!(old, SetAutoUpdate::mode(AutoUpdate::All));
        assert_eq!(serde_json::to_string(&old).unwrap(), r#"{"auto_update":"all"}"#);
        assert!(serde_json::from_str::<SetAutoUpdate>("{}").unwrap().is_empty());
        let both: SetAutoUpdate = serde_json::from_str(r#"{"schedule":{"timing":"custom","start_minute":60,"end_minute":90},"auto_download":true}"#).unwrap();
        assert!(both.auto_update.is_none() && both.auto_download == Some(true) && both.schedule.unwrap().window() == Some((60, 90)));
    }

    #[test]
    fn an_update_from_a_hub_that_did_not_say_its_scope_reads_as_interrupting() {
        let old: UpdateAvailable = serde_json::from_str(r#"{"version":"0.2.0","manifest_seq":1,"published_at":1,"checked_at":1}"#).unwrap();
        assert!(old.interrupts_threads && old.updates_nodes && old.updates_hub);
        let hub_only = UpdateAvailable { interrupts_threads: false, updates_nodes: false, ..old.clone() };
        let text = serde_json::to_string(&hub_only).unwrap();
        assert!(text.contains("\"interrupts_threads\":false") && text.contains("\"updates_nodes\":false"), "{text}");
        assert_eq!(serde_json::from_str::<UpdateAvailable>(&text).unwrap(), hub_only);
        // A node-only catch-up says it leaves the hub as it is.
        let nodes_only = UpdateAvailable { updates_hub: false, ..old };
        let text = serde_json::to_string(&nodes_only).unwrap();
        assert!(text.contains("\"updates_hub\":false"), "{text}");
        assert_eq!(serde_json::from_str::<UpdateAvailable>(&text).unwrap(), nodes_only);
    }

    #[test]
    fn progress_is_left_out_when_unknown_and_an_older_sides_frames_still_read() {
        // An older node's report and an older hub's node row carry no progress.
        let old: UpdateReport = serde_json::from_str(r#"{"id":"o1","version":"0.2.0","state":"staging"}"#).unwrap();
        assert_eq!(old.progress, None);
        let text = serde_json::to_string(&old).unwrap();
        assert!(!text.contains("progress"), "{text}");
        let row: NodeUpdate = serde_json::from_str(r#"{"node":"nod_01ARZ3NDEKTSV4RRFFQ69G5FAW","name":"mac","state":"draining","wave":0,"connected":true}"#).unwrap();
        assert_eq!(row.progress, None);
        assert!(!serde_json::to_string(&row).unwrap().contains("progress"));

        // Said, it goes both ways, and an empty field is never written.
        let report = UpdateReport { progress: Some(UpdateProgress::downloading(1_024, Some(4_096))), ..old };
        let text = serde_json::to_string(&report).unwrap();
        assert!(text.contains(r#""progress":{"stage":"downloading","bytes_done":1024,"bytes_total":4096}"#), "{text}");
        assert_eq!(serde_json::from_str::<UpdateReport>(&text).unwrap(), report);
        let draining = serde_json::to_string(&UpdateProgress::draining(Some(2))).unwrap();
        assert_eq!(draining, r#"{"stage":"draining","active_turns":2}"#);
        assert_eq!(serde_json::to_string(&UpdateProgress::at(UpdateStage::FetchingManifest)).unwrap(), r#"{"stage":"fetching_manifest"}"#);
        assert_eq!(serde_json::to_string(&UpdateProgress::default()).unwrap(), "{}");
    }

    #[test]
    fn a_stage_from_a_newer_side_reads_as_unknown_and_keeps_the_rest() {
        let stage: UpdateStage = serde_json::from_str("\"defragmenting\"").unwrap();
        assert_eq!(stage, UpdateStage::Unknown);
        let progress: UpdateProgress = serde_json::from_str(r#"{"stage":"defragmenting","bytes_done":5,"bytes_total":10,"new_field":true}"#).unwrap();
        assert_eq!(progress, UpdateProgress { stage: Some(UpdateStage::Unknown), bytes_done: Some(5), bytes_total: Some(10), active_turns: None });
        for (stage, word) in [
            (UpdateStage::FetchingManifest, "fetching_manifest"),
            (UpdateStage::Downloading, "downloading"),
            (UpdateStage::Verifying, "verifying"),
            (UpdateStage::Unpacking, "unpacking"),
            (UpdateStage::Draining, "draining"),
            (UpdateStage::Restarting, "restarting"),
        ] {
            assert_eq!(serde_json::to_string(&stage).unwrap(), format!("\"{word}\""));
            assert_eq!(serde_json::from_str::<UpdateStage>(&format!("\"{word}\"")).unwrap(), stage);
        }
    }

    #[test]
    fn a_download_says_its_start_its_end_and_between_every_half_second_or_five_percent() {
        let total = Some(1_000_000);
        let mut t = DownloadThrottle::new();
        assert!(t.due(0, total, 0), "the start is said");
        assert!(!t.due(0, total, 10_000), "the same count twice never");
        assert!(!t.due(10_000, total, 100), "1% after 100 ms: held");
        assert!(!t.due(49_999, total, 499), "just under 5%, just under half a second: held");
        assert!(t.due(50_000, total, 499), "5% moved: said at once");
        assert!(!t.due(60_000, total, 600), "1% more, 101 ms on: held");
        assert!(t.due(61_000, total, 999), "half a second on: said");
        assert!(t.due(1_000_000, total, 1_000), "the end is always said");
        assert!(!t.due(1_000_000, total, 2_000), "and only once");

        // No length known: by time alone.
        let mut t = DownloadThrottle::new();
        assert!(t.due(0, None, 0));
        assert!(!t.due(900_000, None, 499));
        assert!(t.due(900_001, None, 500));

        // A fast link over a large file: the frames stay bounded by the steps.
        let mut t = DownloadThrottle::new();
        let said = (0..=1_000u64).filter(|i| t.due(i * 1_000, total, *i as Millis / 10)).count();
        assert!(said <= 22, "{said} frames for a 100 ms download");
    }
}
