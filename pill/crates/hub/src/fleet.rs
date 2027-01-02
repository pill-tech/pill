//! The hub's side of updates: the rollout in waves, its circuit breaker,
//! the relay of release files to nodes, and the hub's own update.
//!
//! The record keeps the rollout the member started (`Workspace::fleet`:
//! its target, wave and state); this keeps each node's part in it
//! (`<data>/fleet.json`) and moves it on, a second at a time:
//!
//! 1. The persistent nodes (never a sandbox's, which finish on the version
//!    they booted; never the node on the hub's machine, which goes with
//!    the hub) are put in waves: a canary of one (two from 50 nodes), then
//!    10% of the fleet, then 25%, then the rest.
//! 2. Each node of the wave under way that is connected and can update
//!    itself is sent the signed manifest and where to fetch its file from
//!    the hub. One that is away is "queued (offline)" and sent it when it
//!    is back, whenever that is: the target outlives the rollout.
//!    The release is pinned in `fleet.json` when the rollout first has it,
//!    and checked again from there: a newer release seen since never
//!    stalls it. While it cannot be had, nothing is sent, and the hub
//!    waits longer after each failure (1 s up to 5 minutes). A node the
//!    release leaves out (no build for its system, too old, frames it does
//!    not speak) is skipped, never counted as failed.
//! 3. A node is done when it comes back on the target; rolled back when it
//!    comes back on its old version saying so; failed when it says so or
//!    is not heard of within the deadline (`PILL_HUB_FLEET_DEADLINE_MS`),
//!    counted from its last word of progress. Sooner, two bounds catch a
//!    node wedged before its swap ([`Timeouts`]): one that never answers
//!    its order within the ack timeout fails `no_ack`; one connected and
//!    saying it downloads whose bytes stop moving (though its 30 s word
//!    that it is still at it comes) fails `stalled`, counted from its
//!    present connection at the earliest. Each machine's latest
//!    failure is kept in the book (`last_errors`) across a cancel, a
//!    resume, a new rollout and one that leaves it out, until its update
//!    is done or it runs both a target and the version that failed (or,
//!    revoked or removed, a rollout is planned again without it). A
//!    book an older hub kept, or one kept across the hub's downtime, has
//!    these timeouts counted afresh as it is read ([`migrate_loaded_book`]).
//! 4. A wave is finished when none of its nodes is still updating (nodes
//!    away do not hold it). The next starts, unless more than 5% of the
//!    nodes tried failed or rolled back: then the rollout halts, at once,
//!    mid-wave too, until the member resumes it. A resume tries the nodes
//!    that failed or rolled back again, and the breaker counts afresh.
//! 5. A rollout the member calls off (`fleet.update_cancel`) tells no node
//!    anything new, and calls off what is under way: each node still
//!    staging or draining its order is sent `HubFrame::UpdateCancel` on
//!    its present connection (again on a new one), stops before its swap
//!    and says `current`. Nodes not yet told settle as `current` (the
//!    target is dropped); nodes already done, failed, rolled back or
//!    skipped stay so. A node that had begun to swap, or one too old to
//!    know the cancel, is settled by what it comes back on (done on the
//!    target, rolled back as it says, `current` back on its old version),
//!    else failed once the cancel timeout passed since the cancel was last
//!    sent it (since the cancel, while it was away), never a whole deadline
//!    past the cancel (a whole deadline for one swapping, which a cancel
//!    cannot stop). Failed so, it is still sent the cancel on each new
//!    connection, and its late `current` settles it. The
//!    counts go to the record as for any rollout, so nothing stays
//!    `updating` on a cancelled one.
//! 6. After the last wave, the hub (with the node on its machine) updates
//!    itself under `pill-watchdog`, as one unit: on macOS the app that node
//!    runs from too ([`crate::node_app`]). A hub the desktop app runs
//!    (`PILL_HUB_DESKTOP_MANAGED=1`) is the app's to update: skipped.
//! 7. A release that is the hub's alone (its manifest says it does not
//!    interrupt threads, the hub already runs its `node_version`, and a
//!    machine runs what it needs) leaves the machines out: none is put in
//!    a wave, told, or marked skipped, and, with none behind, the hub's own
//!    turn comes at once. A machine that is behind (older than `node_version`) and that
//!    the release can update is still put in a wave and updated, whenever
//!    it is seen. One the release leaves out (older than
//!    `min_node_version`, speaking frames outside the release's, or with no
//!    build for its system) is kept out with the rest: never ordered.
//! 8. A hub-only release that names an older node build (`node_version`
//!    below its own version, whose node binaries it carries unchanged) has
//!    its machines take that build, pinned beside it ([`PinnedNode`]): the
//!    machines are ordered, judged done and kept by it ([`node_target_of`]),
//!    the hub by the release. A hub running the newest release already
//!    offers that build to machines behind it alone ([`node_catch_up`],
//!    `updates_hub: false`), rolled out with the hub left out.
//! 9. Auto-update starts a rollout only while its schedule is open
//!    (`Workspace::auto_update_schedule`); a member's start is never held to
//!    it. Apart from it, a workspace may have the release offered downloaded
//!    ahead of time (`Workspace::auto_update_download`): its files are
//!    fetched and checked onto the hub's disk ([`Fleet::download_ahead`]),
//!    where a rollout finds them. Nothing is installed, and no machine is
//!    told anything.
//!
//! [`step`] is the whole decision, pure: the tests drive it over 300
//! nodes. [`Fleet`] gives it the world and does what it says.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use pill_proto::fleet::{AutoUpdate, AutoUpdateSchedule, DownloadState, FailureCode, FleetAutoStart, FleetCounts, FleetProgress, FleetRollout, NodeLastError, NodeUpdate, NodeUpdateState, RolloutState, UpdateAvailable, UpdateChecked, UpdateDownload, UpdateOrder, UpdateProgress, UpdateReport, UpdateStage, CAP_SELF_UPDATE};
use pill_proto::{Actor, Command, Millis, Node, NodeId, Thread, Workspace, WORKSPACE_KEY};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::io::AsyncWriteExt;

use crate::record::Record;
use crate::release::{Release, Releases};

/// The waves, by index.
pub const CANARY: u8 = 0;
pub const LAST_NODE_WAVE: u8 = 3;
pub const HUB_WAVE: u8 = 4;

/// How long a node has to come back on the target once it is told, or
/// since it last said how its update goes.
pub const DEFAULT_DEADLINE_MS: Millis = 15 * 60_000;

/// How long a node told to update has to say anything of that order
/// (staging, failed, anything) before it fails `no_ack`, counted from when
/// the order went out. A node always says `staging` as it begins.
pub const ACK_TIMEOUT_MS: Millis = 60_000;
/// How long a node's staging may go without moving (a new stage, a new
/// byte of its download) before it fails `stalled`, though it keeps saying
/// it stages. A moving download says so at least twice a second.
pub const STALL_TIMEOUT_MS: Millis = 120_000;
/// How long a node staging or draining when its rollout is called off has
/// to stop and say so before it fails, counted from the cancel.
pub const CANCEL_TIMEOUT_MS: Millis = 60_000;
/// How long a node that said it swaps may be away before that is a fault
/// ([`restarting`]): its old process has 30 s to stop, its new one 90 s to
/// be welcomed, then a rollback starts the old one again.
pub const RESTART_GRACE_MS: Millis = 3 * 60_000;

/// The bounds a step holds a node's update to. Each of the shorter ones is
/// at most the deadline. Made from a deadline alone (`From<Millis>`), the
/// rest are their defaults.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timeouts {
    /// No word of an update under way for this long: `timed_out`.
    pub deadline_ms: Millis,
    /// An order never answered for this long: `no_ack`.
    pub ack_ms: Millis,
    /// Staging that did not move for this long: `stalled`.
    pub stall_ms: Millis,
    /// A cancelled rollout's node, staging or draining, still at it this
    /// long after the cancel: failed.
    pub cancel_ms: Millis,
}

impl Timeouts {
    /// The defaults under `deadline_ms`.
    pub fn of(deadline_ms: Millis) -> Timeouts {
        Timeouts::with(deadline_ms, ACK_TIMEOUT_MS, STALL_TIMEOUT_MS, CANCEL_TIMEOUT_MS)
    }

    /// These bounds, each of the shorter ones at most `deadline_ms`.
    pub fn with(deadline_ms: Millis, ack_ms: Millis, stall_ms: Millis, cancel_ms: Millis) -> Timeouts {
        Timeouts { deadline_ms, ack_ms: ack_ms.min(deadline_ms), stall_ms: stall_ms.min(deadline_ms), cancel_ms: cancel_ms.min(deadline_ms) }
    }

    /// From the hub's env: `PILL_HUB_FLEET_DEADLINE_MS`, `_ACK_MS`,
    /// `_STALL_MS`, `_CANCEL_MS`, each its default when unset or unreadable.
    pub fn from_env() -> Timeouts {
        let ms = |name: &str, default: Millis| std::env::var(name).ok().and_then(|v| v.trim().parse::<Millis>().ok()).filter(|v| *v > 0).unwrap_or(default);
        Timeouts::with(ms("PILL_HUB_FLEET_DEADLINE_MS", DEFAULT_DEADLINE_MS), ms("PILL_HUB_FLEET_ACK_MS", ACK_TIMEOUT_MS), ms("PILL_HUB_FLEET_STALL_MS", STALL_TIMEOUT_MS), ms("PILL_HUB_FLEET_CANCEL_MS", CANCEL_TIMEOUT_MS))
    }
}

impl From<Millis> for Timeouts {
    fn from(deadline_ms: Millis) -> Timeouts {
        Timeouts::of(deadline_ms)
    }
}

/// The exit of a hub that stopped for `pill-watchdog` to swap it.
pub const EXIT_SWAP: u8 = 76;

/// The first wait after a release could not be had or checked, doubled
/// on each failure after it, up to [`BACKOFF_MOST_MS`].
pub const BACKOFF_FIRST_MS: Millis = 1_000;
pub const BACKOFF_MOST_MS: Millis = 5 * 60_000;

/// How many times the hub's own update is begun again after its download
/// failed ([`FailureCode::FetchFailed`]: a connection refused or cut, an
/// answer that never came) before the rollout halts for it. Any other
/// failure of the hub's own update halts it at once.
pub const HUB_FETCH_RETRIES: u32 = 5;
/// The wait before the first of those, doubled before each after it
/// ([`hub_fetch_backoff_ms`]): 30 s, 1, 2, 4 and 8 minutes.
pub const HUB_FETCH_FIRST_MS: Millis = 30_000;

/// Set by the desktop app on a hub it runs: the app updates it.
pub const DESKTOP_MANAGED_ENV: &str = "PILL_HUB_DESKTOP_MANAGED";

/// Set by `pill-watchdog` on a hub it runs: the folder of binaries it swaps.
/// Apart from `PILL_HUB_INSTALL`, the install command for other machines.
pub const INSTALL_DIR_ENV: &str = "PILL_HUB_INSTALL_DIR";

/// How often the hub looks for a `stable` release by itself: every six
/// hours. A public release is rare and never urgent.
pub const STABLE_CHECK_MS: u64 = crate::config::DEFAULT_RELEASE_CHECK_MS;
/// How often the hub looks for a `redpill` release by itself: every ten
/// minutes. Its channel file is a tiny JSON the CDN caches for a minute, and
/// a dogfood build is wanted soon after it is published.
pub const REDPILL_CHECK_MS: u64 = 10 * 60_000;
/// How long after a failed look the hub looks again by itself: by how many
/// failed in a row on that channel, the last step for every one after. Never
/// longer than the channel's own interval ([`check_retry_ms_for`]).
pub const CHECK_RETRY_SCHEDULE_MS: [u64; 4] = [60_000, 5 * 60_000, 15 * 60_000, 60 * 60_000];
/// The env that sets how often the hub looks, on every channel alike (0:
/// never by itself).
pub const CHECK_MS_ENV: &str = "PILL_HUB_RELEASE_CHECK_MS";
/// A look asked for (`fleet.check`) within this long of the last one on the
/// same channel answers that one, never fetches again: a burst of clicks or
/// tool calls costs one fetch.
pub const CHECK_DEBOUNCE_MS: u64 = 15_000;

/// An auto-update the hub tried and could not start (its release refused,
/// the record skipped it) is tried again for the same offer no sooner than
/// this: never at every tick.
pub const AUTO_RETRY_MS: Millis = 15 * 60_000;

/// A release file fetched ahead of time: the version whose manifest lists
/// it, its name and its size.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct FileAhead {
    pub version: String,
    pub name: String,
    pub size: u64,
}

/// The release files a rollout of `release` would need now, each once: the
/// hub's own for its system (`hub_system`; None when the hub is not updated
/// by it, or does not swap itself), then one for each system of the
/// connected machines it would update. `node`: the node build it names, when
/// the machines take that instead of it; None with one named that is not
/// held, and then no machine's file is known yet.
pub fn files_ahead(release: &Release, node: Option<&Release>, hub_system: Option<(&str, &str)>, running: &str, channel: &str, views: &[NodeView], local: Option<&str>) -> Vec<FileAhead> {
    fn add(files: &mut Vec<FileAhead>, of: &Release, os: &str, arch: &str) {
        let Some(artifact) = of.manifest.artifact(os, arch, "cli") else { return };
        let file = FileAhead { version: of.manifest.version.clone(), name: artifact.name.clone(), size: artifact.size };
        if !files.contains(&file) {
            files.push(file);
        }
    }
    let mut files = Vec::new();
    if let Some((os, arch)) = hub_system {
        add(&mut files, release, os, arch);
    }
    let Some(build) = (if release.manifest.names_older_node_build() { node } else { Some(release) }) else { return files };
    // As a rollout enrols them: a release that is the hub's alone leaves out
    // a machine that runs the build it names; any other, one at its version.
    let wanted = if hub_only(release.manifest.interrupts_threads, &release.manifest.node_version, running) { &release.manifest.node_version } else { &build.manifest.version };
    let platforms = platforms_of(&build.manifest);
    let systems: BTreeSet<(&str, &str)> =
        views.iter().filter(|v| reaches_with(v, local, channel, wanted, &build.manifest, &platforms)).map(|v| (v.os.as_str(), v.arch.as_str())).collect();
    for (os, arch) in systems {
        add(&mut files, build, os, arch);
    }
    files
}

/// The versions whose files stay when those `newest` took the place of are
/// let go: the rollout's (the record's, and the book's, which may be a
/// step behind it) and the node build its machines take, the one sandboxes
/// take, and `newest` with the node build it names.
fn kept_of(book: &Book, rollout: Option<&FleetRollout>, newest: &Release) -> Vec<String> {
    let mut keep = vec![book.target.clone(), node_target_of(book), newest.manifest.version.clone(), newest.manifest.node_version.clone()];
    keep.extend(book.last_sandbox_target.clone());
    keep.extend(rollout.map(|r| r.target_version.clone()));
    keep.extend(book.pinned.iter().flat_map(|p| [p.version.clone(), p.node_target().to_owned()]));
    keep.retain(|version| !version.is_empty());
    keep
}

/// The release being downloaded ahead of time, or the last one that was
/// ([`Fleet::ahead`]).
struct Ahead {
    channel: String,
    status: UpdateDownload,
    /// The files on disk and checked.
    held: BTreeSet<FileAhead>,
    /// When it last failed: tried again [`AUTO_RETRY_MS`] after.
    failed_at: Option<Millis>,
    /// Which try this is, never the same twice: a word of an earlier one is
    /// passed over.
    n: u64,
    /// The try under way, stopped with it.
    task: Option<tokio::task::AbortHandle>,
}

impl Drop for Ahead {
    fn drop(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

/// A node as one step sees it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NodeView {
    pub id: String,
    pub name: String,
    pub connected: bool,
    /// The version it runs, as it last said.
    pub version: String,
    /// It updates itself (`self_update`).
    pub capable: bool,
    /// A sandbox provider started it.
    pub sandbox: bool,
    /// What it said in its hello of its last update.
    pub outcome: Option<pill_proto::fleet::UpdateOutcome>,
    /// What it last said of the update under way.
    pub report: Option<UpdateReport>,
    /// Its system and CPU, as release files name them (`linux`, `x86_64`).
    pub os: String,
    pub arch: String,
    /// The newest node-line frames it said it speaks; 0 when it did not say.
    pub protocol: u32,
    /// The release channel it takes updates from, as its hello said
    /// (`release_channel:<channel>`); `stable` when it said none. It checks
    /// a release with that channel's root alone, so it is never ordered a
    /// release of another channel.
    pub channel: String,
    /// When its present connection was welcomed (0 when unknown): a new
    /// connection is told again what an old one was told.
    pub since: Millis,
}

/// One node's part in the rollout, kept.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub name: String,
    pub state: NodeUpdateState,
    pub wave: u8,
    /// Why it failed, rolled back or was skipped. What the node said in its
    /// own words goes to the hub's log, never here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<FailureCode>,
    /// When it last changed, or when the node last said how its update goes.
    #[serde(default)]
    pub at: Millis,
    /// When it was told, and the order's id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ordered: Option<(Millis, String)>,
    /// It was sent the order since the rollout began or was last resumed:
    /// counted as tried.
    #[serde(default)]
    pub tried: bool,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub connected: bool,
    /// A sandbox provider started it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sandbox: bool,
    /// When a cancelled rollout first found it mid-update. Staging or
    /// draining, it is failed once the cancel timeout passed since its
    /// cancel was last sent it ([`Entry::cancel_sent_at`]; since this,
    /// while it was never sent), and never later than a whole deadline
    /// from this; swapping, a whole deadline from this. Whatever it says
    /// meanwhile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cancelled_at: Option<Millis>,
    /// The connection (its `since`) its order's cancel was sent on: sent
    /// once per connection, again on a new one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cancel_sent: Option<Millis>,
    /// When its cancel was last sent (on a new connection): a node staging
    /// or draining has the cancel timeout from then to stop, never longer
    /// than a whole deadline from the cancel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cancel_sent_at: Option<Millis>,
    /// Where its update under way is, as the node last said: only while it
    /// stages, drains or swaps ([`busy`]), cleared once it is not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<UpdateProgress>,
    /// When its update under way last moved: the node's first word of its
    /// order, then each new state, stage or byte count. None: the order
    /// was not answered yet ([`ACK_TIMEOUT_MS`]). The 30 s word that says
    /// nothing new keeps `at`, never this ([`STALL_TIMEOUT_MS`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moved_at: Option<Millis>,
}

impl Entry {
    /// Its update failed or rolled back (`state`) with `code`: settled so.
    /// Says what goes in the book's [`Book::last_errors`] for it: the
    /// order's version (`version`), the rollout's start, and where the
    /// update was.
    #[must_use]
    fn fail(&mut self, state: NodeUpdateState, code: FailureCode, version: &str, rollout_started_at: Millis, now: Millis) -> NodeLastError {
        let error = NodeLastError {
            code,
            state,
            version: version.to_owned(),
            rollout_started_at,
            at: now,
            during: busy(self.state).then_some(self.state),
            stage: self.progress.as_ref().and_then(|p| p.stage),
        };
        self.state = state;
        self.code = Some(code);
        self.at = now;
        error
    }

    /// A cancelled rollout's part the hub failed itself (no word in time),
    /// its order still held: the node may still be at it, so the cancel
    /// is sent on each new connection, and its late `current` settles it.
    fn failed_under_cancel(&self) -> bool {
        self.state == NodeUpdateState::Failed && self.cancelled_at.is_some() && self.ordered.is_some() && matches!(self.code, Some(FailureCode::TimedOut | FailureCode::NoAck | FailureCode::Stalled))
    }

    /// Its order stopped before its swap (a cancel) and it says `current`:
    /// nothing is under way. A last error stays: a cancel is no success.
    fn settle_current(&mut self, now: Millis) {
        self.state = NodeUpdateState::Current;
        self.code = None;
        self.ordered = None;
        self.at = now;
    }

    /// The node said `state` (with `progress`) of the order under way: the
    /// order is answered, and its update moved if this differs from what
    /// it said before.
    fn heard(&mut self, state: NodeUpdateState, progress: Option<&UpdateProgress>, now: Millis) {
        if self.moved_at.is_none() || self.state != state || self.progress.as_ref() != progress {
            self.moved_at = Some(now);
        }
    }
}

/// The hub's own part.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HubEntry {
    pub state: NodeUpdateState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<FailureCode>,
    #[serde(default)]
    pub at: Millis,
    /// Its failure halted the rollout.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub halted: bool,
    /// Where its own update under way is (fetching, checking, unpacking,
    /// restarting): only while it is [`busy`], cleared once it is not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<UpdateProgress>,
    /// Why it was rolled back, in the watchdog's own fixed words
    /// ([`pill_watchdog::rollback_detail`]): never a path or an OS error.
    /// None when it was not, or the reason given is only fit for the log.
    /// With it, what the rollback did not put back and the snapshot kept for
    /// that, if any ([`pill_watchdog::RollbackLeft::detail`]), as the hub
    /// started: `fleet.status` says that much anew in any state, by what is
    /// on the disk when asked, until an update goes through
    /// ([`Fleet::hub_shown`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// The release a rollout is of, pinned when the rollout first had it: its
/// manifest's exact bytes, its signatures and their SHA-256. Checked again
/// from these after a restart, so a newer release seen since never stalls
/// the rollout of this one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pinned {
    pub version: String,
    pub manifest: String,
    pub signatures: Vec<String>,
    pub sha256: String,
    /// The oldest node the release takes.
    #[serde(default)]
    pub min_node_version: String,
    /// The node-line frames it speaks, oldest and newest.
    #[serde(default)]
    pub protocol: (u32, u32),
    /// The systems it has a build for (`linux`, `x86_64`).
    #[serde(default)]
    pub platforms: Vec<(String, String)>,
    /// What its manifest says of interrupting threads: `None` (a manifest
    /// that says nothing, or a pin from before) is read as interrupting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interrupts_threads: Option<bool>,
    /// The newest release whose node binaries changed; empty: unknown.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub node_version: String,
    /// The node build the machines take instead of this release, pinned
    /// beside it: a hub-only release names an older one (`node_version`,
    /// whose node binaries it carries unchanged and may ship no build of
    /// for every system). None: the machines take this release itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node_release: Option<PinnedNode>,
}

/// The node build a rollout's machines take, pinned as [`Pinned`] is: its
/// manifest's exact bytes, signatures and their SHA-256, and what it asks
/// of a machine.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PinnedNode {
    pub version: String,
    pub manifest: String,
    pub signatures: Vec<String>,
    pub sha256: String,
    #[serde(default)]
    pub min_node_version: String,
    #[serde(default)]
    pub protocol: (u32, u32),
    #[serde(default)]
    pub platforms: Vec<(String, String)>,
}

impl PinnedNode {
    pub fn of(release: &Release) -> Option<PinnedNode> {
        use sha2::Digest;
        Some(PinnedNode {
            version: release.manifest.version.clone(),
            manifest: String::from_utf8(release.bytes.clone()).ok()?,
            signatures: release.signatures.clone(),
            sha256: pill_release::trust::hex(&sha2::Sha256::digest(&release.bytes)),
            min_node_version: release.manifest.min_node_version.clone(),
            protocol: (release.manifest.protocol_range.min, release.manifest.protocol_range.max),
            platforms: platforms_of(&release.manifest),
        })
    }
}

/// The systems a manifest has a node build for (`linux`, `x86_64`).
fn platforms_of(manifest: &pill_release::Manifest) -> Vec<(String, String)> {
    manifest.artifacts.iter().filter(|a| a.kind == "cli").map(|a| (a.os.clone(), a.arch.clone())).collect()
}

impl Pinned {
    pub fn of(release: &Release) -> Option<Pinned> {
        use sha2::Digest;
        Some(Pinned {
            version: release.manifest.version.clone(),
            manifest: String::from_utf8(release.bytes.clone()).ok()?,
            signatures: release.signatures.clone(),
            sha256: pill_release::trust::hex(&sha2::Sha256::digest(&release.bytes)),
            min_node_version: release.manifest.min_node_version.clone(),
            protocol: (release.manifest.protocol_range.min, release.manifest.protocol_range.max),
            platforms: platforms_of(&release.manifest),
            interrupts_threads: release.manifest.interrupts_threads,
            node_version: release.manifest.node_version.clone(),
            node_release: None,
        })
    }

    /// The version the machines are updated to: the node build pinned
    /// beside the release, else the release itself.
    pub fn node_target(&self) -> &str {
        self.node_release.as_ref().map_or(self.version.as_str(), |n| n.version.as_str())
    }

    /// The systems the machines' build is for.
    pub fn node_platforms(&self) -> &[(String, String)] {
        self.node_release.as_ref().map_or(self.platforms.as_slice(), |n| n.platforms.as_slice())
    }

    /// The node-line frames the machines' build speaks.
    pub fn node_protocol(&self) -> (u32, u32) {
        self.node_release.as_ref().map_or(self.protocol, |n| n.protocol)
    }

    /// The oldest machine the machines' build takes.
    pub fn node_min_node_version(&self) -> &str {
        self.node_release.as_ref().map_or(self.min_node_version.as_str(), |n| n.min_node_version.as_str())
    }

    /// The release is the hub's alone for a hub running `hub_running`: its
    /// manifest says it does not interrupt threads, and it carries no node
    /// change the hub has not taken already.
    pub fn hub_only(&self, hub_running: &str) -> bool {
        hub_only(self.interrupts_threads, &self.node_version, hub_running)
    }

    /// Whether a hub-only release leaves this node out of its rollout: a
    /// sandbox's, one that cannot update itself or follows another
    /// channel, one that runs all the release asks of it already, or one
    /// the release would only skip (no build for its system, too old for
    /// it, frames it does not speak): never enrolled only to be skipped.
    fn keeps_out(&self, view: &NodeView, channel: &str) -> bool {
        view.sandbox || !view.capable || view.channel != channel || !node_behind(view, &self.node_version, self.node_min_node_version(), self.node_protocol(), self.node_platforms())
    }

    /// Why this release leaves a node out, if it does: as the build the
    /// machines take says.
    fn leaves_out(&self, view: &NodeView) -> Option<FailureCode> {
        leaves_out(self.node_platforms(), self.node_protocol(), self.node_min_node_version(), view)
    }
}

/// The version a book's machines are updated to: its pinned node build,
/// else its target.
pub fn node_target_of(book: &Book) -> String {
    book.pinned.as_ref().filter(|p| p.version == book.target).map_or_else(|| book.target.clone(), |p| p.node_target().to_owned())
}

/// The release cloud sandboxes take in place of the hub's own (`hub`), by
/// the rollout in `book` alone: its machines' build ([`node_target_of`], so
/// the node build pinned beside a hub-only release counts), once all of
/// these hold:
/// - the breaker is not tripped ([`breaker_counts`]): a release that rolled
///   back or failed on the machines is never sent to sandboxes;
/// - it is newer than the hub's and on the hub's channel;
/// - it has a Linux build, or its pin lists no systems. Arch is not checked
///   here: a sandbox's own is known only once it is asked
///   (`crate::sandbox_bin`), which falls back to the hub's release where
///   the target has no build for it;
/// - a persistent (non-sandbox) machine is `Done` or `Current` on it.
///
/// So a hub whose own update stalled (its swap is the rollout's last wave)
/// never holds sandboxes on its older build once a machine passed on the
/// new one.
pub fn sandbox_node_target(book: &Book, hub: &str) -> Option<String> {
    let target = node_target_of(book);
    if core(&target).is_empty() || breaker_counts(book).over_threshold() || !sandbox_may_take(&target, hub) {
        return None;
    }
    let platforms = book.pinned.as_ref().filter(|p| p.version == book.target).map(Pinned::node_platforms).unwrap_or_default();
    if !platforms.is_empty() && !platforms.iter().any(|(os, _)| os == "linux") {
        return None;
    }
    let passed = book.nodes.values().any(|e| !e.sandbox && matches!(e.state, NodeUpdateState::Done | NodeUpdateState::Current) && at_or_past(&e.version, &target));
    passed.then_some(target)
}

/// Whether sandboxes may take `release` in place of the hub's `hub`: it is
/// newer, and on the same channel.
fn sandbox_may_take(release: &str, hub: &str) -> bool {
    let newer = matches!((parsed(release), parsed(hub)), (Some(to), Some(has)) if to > has);
    newer && crate::sandbox_bin::channel_for(&core(release)) == crate::sandbox_bin::channel_for(&core(hub))
}

/// The release cloud sandboxes take now, for a hub running `hub`, kept in
/// `book` ([`Book::last_sandbox_target`]): the rollout's
/// ([`sandbox_node_target`]) when it qualifies; else the last one that
/// did, while it is still newer than the hub, on its channel, and a
/// persistent machine still runs it or newer. So a newer rollout started
/// while the hub lags (its machines planned again as `Waiting`), or one
/// whose breaker trips, never drops sandboxes back to the hub's older
/// build. Dropped once the hub reaches it, once no persistent machine runs
/// it, and once its own rollout's breaker trips. None: the hub's own.
pub fn refresh_sandbox_target(book: &mut Book, hub: &str) -> Option<String> {
    if let Some(fresh) = sandbox_node_target(book, hub) {
        book.last_sandbox_target = Some(fresh.clone());
        return Some(fresh);
    }
    let last = book.last_sandbox_target.take()?;
    let own_rollout_tripped = same_version(&last, &node_target_of(book)) && breaker_counts(book).over_threshold();
    let still_run = book.nodes.values().any(|e| !e.sandbox && at_or_past(&e.version, &last));
    if own_rollout_tripped || !still_run || !sandbox_may_take(&last, hub) {
        return None;
    }
    book.last_sandbox_target = Some(last.clone());
    Some(last)
}

/// Why a release leaves a node out, if it does: it has no build for the
/// node's system (`platforms`, empty: any), the node is older than the
/// oldest it takes, or speaks frames outside its range.
fn leaves_out(platforms: &[(String, String)], protocol: (u32, u32), min_node_version: &str, view: &NodeView) -> Option<FailureCode> {
    if !platforms.is_empty() && !platforms.iter().any(|(os, arch)| os == &view.os && arch == &view.arch) {
        return Some(FailureCode::NoArtifact);
    }
    let (lo, hi) = protocol;
    if view.protocol != 0 && hi != 0 && !(lo..=hi).contains(&view.protocol) {
        return Some(FailureCode::Incompatible);
    }
    if let (Some(min), Some(has)) = (parsed(min_node_version), parsed(&view.version)) {
        if has < min {
            return Some(FailureCode::Incompatible);
        }
    }
    None
}

/// Every node's part in one rollout.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Book {
    pub target: String,
    /// The rollout's own start: a rollout started again is planned again.
    #[serde(default)]
    pub started_at: Millis,
    #[serde(default)]
    pub nodes: BTreeMap<String, Entry>,
    #[serde(default)]
    pub hub: HubEntry,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned: Option<Pinned>,
    /// The member's last resume this book has acted on.
    #[serde(default)]
    pub resumed_at: Millis,
    /// Failures in a row to have or check the release, and no order is
    /// sent before `hold_until`.
    #[serde(default)]
    pub retries: u32,
    #[serde(default)]
    pub hold_until: Millis,
    /// Times the hub's own update was begun again after its download
    /// failed, in this rollout ([`HUB_FETCH_RETRIES`]): none again once the
    /// hub is done, when the member resumes, and in a rollout started again.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub hub_retries: u32,
    /// Each machine's latest update that failed or rolled back, by node id,
    /// of this rollout or one before: kept across a cancel, a resume, a
    /// rollout planned again, a hub-only rollout that leaves the machine
    /// out, and the machine being away. Cleared once its update is done,
    /// or it is seen running both a rollout's target and the version that
    /// failed ([`clear_error_if_past`]); dropped when a rollout is planned
    /// again without the machine (revoked or removed from the record).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub last_errors: BTreeMap<String, NodeLastError>,
    /// The last release cloud sandboxes were sent in place of the hub's
    /// own ([`refresh_sandbox_target`]): kept across a rollout planned
    /// again, so a newer rollout never drops them back to the hub's build.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_sandbox_target: Option<String>,
}

/// A machine seen connected on `version` is past the failure kept for it,
/// if it runs the version that failed: that error is dropped.
fn clear_error_if_past(errors: &mut BTreeMap<String, NodeLastError>, id: &str, version: &str) {
    if errors.get(id).is_some_and(|e| at_or_past(version, &e.version)) {
        errors.remove(id);
    }
}

/// A book read from `fleet.json` as the hub starts, made fit for this hub:
/// - A part under way that a hub before [`Entry::moved_at`] kept (or one
///   whose answer was not written) is taken as answered when it shows it
///   was: progress said, a word after its order, or a state past staging.
/// - The ack and stall timeouts of each part under way count afresh from
///   `now`: time the hub was down is never held against a node. Its
///   deadline (`at`) is left as it is, so the whole wait stays bounded.
pub fn migrate_loaded_book(book: &mut Book, now: Millis) {
    for entry in book.nodes.values_mut().filter(|e| busy(e.state)) {
        let answered = entry.progress.is_some() || entry.ordered.as_ref().is_some_and(|(at, _)| entry.at > *at) || entry.state != NodeUpdateState::Staging;
        if entry.moved_at.is_none() && answered {
            entry.moved_at = Some(now);
        }
        if entry.moved_at.is_some() {
            entry.moved_at = Some(now);
        } else if let Some((at, _)) = entry.ordered.as_mut() {
            *at = (*at).max(now);
        }
    }
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// What one step decided.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Step {
    /// Nodes to send the order to now, with the order's id.
    pub orders: Vec<(String, String)>,
    /// Nodes to tell their order was called off (`HubFrame::UpdateCancel`),
    /// with the order's id: a cancelled rollout's, staging or draining.
    pub cancels: Vec<(String, String)>,
    /// How the rollout stands now.
    pub progress: Option<FleetProgress>,
    /// The hub's own turn has come.
    pub hub_due: bool,
    /// Nodes whose part was not yet settled and settled `skipped` this
    /// step because they left the record (revoked or removed), for the log.
    pub revoked: Vec<String>,
}

/// The hub as a step sees it.
#[derive(Clone, Copy, Debug, Default)]
pub struct HubSide<'a> {
    /// The version it runs.
    pub running: &'a str,
    /// The desktop app runs it and updates it: never by the rollout.
    pub desktop_managed: bool,
    /// No `pill-watchdog` runs it (`pill-hub run` by hand): nothing can swap
    /// its binaries, so the rollout finishes without it.
    pub no_watchdog: bool,
}

/// The size of each wave of a fleet of `n`: a canary of one (two from 50
/// nodes), 10%, 25%, the rest (each at least one while nodes are left).
pub fn wave_sizes(n: usize) -> [usize; 4] {
    if n == 0 {
        return [0; 4];
    }
    let canary = if n >= 50 { 2 } else { 1 }.min(n);
    let mut left = n - canary;
    let ten = n.div_ceil(10).min(left);
    left -= ten;
    let quarter = n.div_ceil(4).min(left);
    left -= quarter;
    [canary, ten, quarter, left]
}

/// The waves of these nodes: connected ones first in the canary, then by
/// id, so a replan of the same fleet gives the same waves.
pub fn plan(views: &[&NodeView]) -> BTreeMap<String, u8> {
    let mut order: Vec<&&NodeView> = views.iter().collect();
    order.sort_by(|a, b| b.connected.cmp(&a.connected).then(a.id.cmp(&b.id)));
    let sizes = wave_sizes(order.len());
    let mut out = BTreeMap::new();
    let mut wave = 0u8;
    let mut filled = 0usize;
    for view in order {
        while wave < LAST_NODE_WAVE && filled >= sizes[wave as usize] {
            wave += 1;
            filled = 0;
        }
        out.insert(view.id.clone(), wave);
        filled += 1;
    }
    out
}

/// A version's release, without the build (`0.2.0+1a2b3c4` is `0.2.0`).
fn core(v: &str) -> String {
    crate::release::release_version(v).split('+').next().unwrap_or_default().to_owned()
}

fn parsed(v: &str) -> Option<pill_release::Version> {
    let v = core(v);
    if v.is_empty() {
        return None;
    }
    pill_release::Version::parse(&v).ok()
}

/// The same release, whatever build of it (`0.2.0+1a2b3c4` is `0.2.0`).
fn same_version(a: &str, b: &str) -> bool {
    core(a) == core(b)
}

/// The target or newer: never told to update to it.
fn at_or_past(version: &str, target: &str) -> bool {
    same_version(version, target) || matches!((parsed(version), parsed(target)), (Some(has), Some(to)) if has > to)
}

/// Whether a release (its manifest's `interrupts_threads`, `node_version`)
/// is the hub's alone for a hub running `hub_running`: it says outright it
/// does not interrupt threads (`None` is read as interrupting), and the
/// hub runs its `node_version` already (no node change jumped over).
pub fn hub_only(interrupts_threads: Option<bool>, node_version: &str, hub_running: &str) -> bool {
    let node_jump = !node_version.is_empty() && !at_or_past(hub_running, node_version);
    interrupts_threads == Some(false) && !node_jump
}

/// Whether a hub-only release would update a node: it runs older than the
/// newest node build the release carries (`node_version`), and the release
/// does not leave it out (a build for its system, `platforms`, empty: any;
/// not older than `min_node_version`; frames in `protocol`). One the
/// release would only skip is not behind: it is never ordered. A node that
/// has not said its version is taken as behind a `node_version`.
pub fn node_behind(view: &NodeView, node_version: &str, min_node_version: &str, protocol: (u32, u32), platforms: &[(String, String)]) -> bool {
    !node_version.is_empty() && !at_or_past(&view.version, node_version) && leaves_out(platforms, protocol, min_node_version, view).is_none()
}

/// What taking a release does beyond the hub, as `UpdateAvailable` says it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UpdateScope {
    /// Connected machines are updated too.
    pub updates_nodes: bool,
    /// Threads running on them are interrupted (and resumed after).
    pub interrupts_threads: bool,
}

/// What taking `manifest` does for a hub running `hub_running` on
/// `channel`, with these machines (`local`, the one on the hub's own
/// machine, goes with the hub). A manifest that does not say is read as
/// interrupting; one that says it does not still updates the machines
/// when the hub jumps a node change (`node_version`) or a connected
/// machine of the channel is behind what it asks (and would be ordered).
///
/// `hub_swaps_self`: the hub swaps its own binaries (not the desktop
/// app's, and `pill-watchdog` runs it). A hub-only swap leaves the node on
/// its machine running, every turn it runs going on
/// ([`swap_keeps_local_node`]); only a connected local node behind the
/// release's `node_version` is stopped for the swap, cutting its turns, and
/// makes even a hub-only release interrupt threads.
///
/// `node_release`: the node build the manifest names (`node_version`), when
/// the machines take that instead of the release itself: what it asks of a
/// machine (its systems, frames, oldest node) is the build's.
pub fn update_scope(
    manifest: &pill_release::Manifest,
    node_release: Option<&pill_release::Manifest>,
    hub_running: &str,
    channel: &str,
    views: &[NodeView],
    local: Option<&str>,
    hub_swaps_self: bool,
) -> UpdateScope {
    let only_hub = hub_only(manifest.interrupts_threads, &manifest.node_version, hub_running);
    let any_behind = || any_node_behind(views, local, channel, &manifest.node_version, node_release.unwrap_or(manifest));
    let updates_nodes = !only_hub || any_behind();
    let local_interrupts = hub_swaps_self && local.is_some_and(|id| views.iter().any(|v| v.id == id && v.connected)) && !swap_keeps_local_node(manifest, hub_running, views, local);
    UpdateScope { updates_nodes, interrupts_threads: updates_nodes || local_interrupts }
}

/// What the hub's own swap is to, as it asks `pill-watchdog` for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SwapTarget {
    /// The version swapped to.
    pub version: String,
    /// The release is the hub's alone and leaves the node on its machine
    /// running ([`swap_keeps_local_node`]): the hub drains as for a restart,
    /// and the node goes on with every turn it runs. Otherwise the node is
    /// stopped for the swap, and the new hub starts it on the new binary.
    pub hub_only: bool,
}

/// Whether the hub's swap to `manifest` (from `hub_running`) leaves the node
/// on its own machine (`local`) running: the release is the hub's alone
/// ([`hub_only`]), and that node, connected, is not behind its
/// `node_version` (an adopted node kept from an earlier restart may run an
/// older build than the hub's). A node left running keeps the binary it
/// runs until it is next stopped: never one the release asks of it.
pub fn swap_keeps_local_node(manifest: &pill_release::Manifest, hub_running: &str, views: &[NodeView], local: Option<&str>) -> bool {
    if !hub_only(manifest.interrupts_threads, &manifest.node_version, hub_running) {
        return false;
    }
    let behind = local
        .and_then(|id| views.iter().find(|v| v.id == id && v.connected))
        .is_some_and(|view| !manifest.node_version.is_empty() && !at_or_past(&view.version, &manifest.node_version));
    !behind
}

/// Whether a connected machine that takes updates on `channel` (never a
/// sandbox's, one that cannot update itself, nor `local`, the hub's own)
/// is behind `node_version` and taken by `build` (the node build it would
/// be ordered: its systems, frames and oldest node).
fn any_node_behind(views: &[NodeView], local: Option<&str>, channel: &str, node_version: &str, build: &pill_release::Manifest) -> bool {
    let platforms = platforms_of(build);
    views.iter().any(|v| reaches_with(v, local, channel, node_version, build, &platforms))
}

/// Whether a catch-up to `build` (the node build a release names,
/// `node_version`) reaches this machine: connected, never a sandbox's, able
/// to update itself, not `local` (the hub's own), of `channel`, behind
/// `node_version` and taken by `build` (its systems, frames, oldest node).
/// What `fleet.status` says of each machine (`update_available`), and what
/// the hub offers a catch-up for.
pub fn reaches(v: &NodeView, local: Option<&str>, channel: &str, node_version: &str, build: &pill_release::Manifest) -> bool {
    reaches_with(v, local, channel, node_version, build, &platforms_of(build))
}

/// [`reaches`], with `build`'s systems worked out once for many machines.
fn reaches_with(v: &NodeView, local: Option<&str>, channel: &str, node_version: &str, build: &pill_release::Manifest, platforms: &[(String, String)]) -> bool {
    let protocol = (build.protocol_range.min, build.protocol_range.max);
    v.connected && !v.sandbox && v.capable && Some(v.id.as_str()) != local && v.channel == channel && node_behind(v, node_version, &build.min_node_version, protocol, platforms)
}

/// The update a hub running `latest` (`running` is it) offers its machines
/// still behind the node build it names (`node_version`; `node` is that
/// build's manifest, `latest` itself when it names itself): `latest`, the
/// one release the workspace runs, for the machines alone (`updates_hub:
/// false`), which take `node`. None when the hub runs another release than
/// `latest` (an older or newer one: a start of it would be refused, or is
/// an update of the hub's), when no connected machine of `channel` is
/// behind the build and taken by it, or `latest` names no node build, or one
/// newer than itself.
pub fn node_catch_up(latest: &pill_release::Manifest, node: &pill_release::Manifest, running: &str, channel: &str, views: &[NodeView], local: Option<&str>, checked_at: Millis) -> Option<UpdateAvailable> {
    let named = &latest.node_version;
    if !same_version(&latest.version, running) || named.is_empty() || !same_version(named, &node.version) || !at_or_past(&latest.version, named) {
        return None;
    }
    any_node_behind(views, local, channel, named, node).then(|| UpdateAvailable {
        version: latest.version.clone(),
        manifest_seq: latest.manifest_seq,
        published_at: latest.published_at,
        notes: latest.notes.clone(),
        checked_at,
        interrupts_threads: true,
        updates_nodes: true,
        updates_hub: false,
    })
}

/// What a look offers the machines when the hub runs `latest` already
/// ([`node_catch_up`]). With no machine to be read (`views` None), the
/// catch-up the record holds (`held`) stays while it is still `latest`'s and
/// the hub runs it: never dropped for a list that could not be read.
#[allow(clippy::too_many_arguments)]
pub fn catch_up_available(
    latest: &pill_release::Manifest,
    node: &pill_release::Manifest,
    running: &str,
    channel: &str,
    views: Option<&[NodeView]>,
    held: Option<&UpdateAvailable>,
    local: Option<&str>,
    checked_at: Millis,
) -> Option<UpdateAvailable> {
    match views {
        Some(views) => node_catch_up(latest, node, running, channel, views, local, checked_at),
        None => held.filter(|held| !held.updates_hub && same_version(&held.version, &latest.version) && same_version(&latest.version, running)).cloned(),
    }
}

/// Whether a manifest is still offered to machines: not expired (a node
/// refuses one that is).
fn fresh(manifest: &pill_release::Manifest) -> bool {
    ((crate::now_ms() / 1000) as u64) < manifest.expires_at
}

/// The release a machine running `version` is shown as running: the hub's
/// (`running`, without its build), when that release certifies the node
/// build the machine runs (`certified`, its `node_version`: the machine runs
/// it or is past it) and the machine is older than the hub. None: shown as
/// its own `version`, which stays what its binary says.
pub fn certified_display(version: &str, certified: Option<&str>, running: &str) -> Option<String> {
    let certified = certified?;
    let older = matches!((parsed(version), parsed(running)), (Some(has), Some(hub)) if has < hub);
    (at_or_past(version, certified) && older).then(|| core(running))
}

/// The machines `fleet.status` lists. With the book of the rollout under
/// way (or last done), its entries as they are now; then every live
/// machine it has no entry for (all of them, without one), never the
/// hub's own: as running what it needs (a hub-only rollout leaves it out),
/// or skipped if a sandbox's, so its version is always shown. `seen`:
/// whether the asker sees a node (its id, and whether a sandbox's);
/// `state`: only nodes in it.
pub fn status_nodes(book: Option<&Book>, views: &[NodeView], local: Option<&str>, seen: impl Fn(&str, bool) -> bool, state: Option<NodeUpdateState>) -> Vec<NodeUpdate> {
    let mut nodes = Vec::new();
    if let Some(book) = book {
        // Each node's version and connection as they are now, never as
        // the book last wrote them.
        let live: std::collections::HashMap<&str, &NodeView> = views.iter().map(|v| (v.id.as_str(), v)).collect();
        let node_target = node_target_of(book);
        nodes.extend(book.nodes.iter().filter(|(id, e)| seen(id, e.sandbox)).filter_map(|(id, e)| {
            let view = live.get(id.as_str()).copied();
            let shown = shown(e, view, &node_target);
            state.is_none_or(|s| s == shown).then_some(())?;
            // Connected only as the hub's live connections say: a machine
            // with none (or none read) is not, whatever the book last wrote.
            let version = view.map_or_else(|| e.version.clone(), |v| v.version.clone());
            let connected = view.is_some_and(|v| v.connected);
            let progress = e.progress.clone().filter(|_| busy(shown));
            Some(NodeUpdate { node: NodeId::parse(id).ok()?, name: e.name.clone(), version, state: shown, wave: e.wave, connected, code: e.code, at: e.at, display_version: None, update_available: false, progress, last_error: book.last_errors.get(id).cloned() })
        }));
    }
    nodes.extend(
        views
            .iter()
            .filter(|v| Some(v.id.as_str()) != local && book.is_none_or(|b| !b.nodes.contains_key(&v.id)))
            .filter(|v| seen(&v.id, v.sandbox))
            .filter_map(|v| {
                let shown = if v.sandbox { NodeUpdateState::Skipped } else { NodeUpdateState::Current };
                state.is_none_or(|s| s == shown).then_some(())?;
                let code = v.sandbox.then_some(FailureCode::Sandbox);
                let last_error = book.and_then(|b| b.last_errors.get(&v.id)).cloned();
                Some(NodeUpdate { node: NodeId::parse(&v.id).ok()?, name: v.name.clone(), version: v.version.clone(), state: shown, wave: 0, connected: v.connected, code, at: 0, display_version: None, update_available: false, progress: None, last_error })
            }),
    );
    nodes
}

/// Each listed machine's last error as the hub's book keeps it, though the
/// book is not of the rollout the record shows (one started a moment ago
/// and not yet stepped, or none): a failure is never lost from
/// `fleet.status` with the rollout it happened in. One the list already
/// says is kept.
pub fn with_last_errors(nodes: &mut [NodeUpdate], book: &Book) {
    for node in nodes.iter_mut().filter(|n| n.last_error.is_none()) {
        node.last_error = book.last_errors.get(node.node.as_str()).cloned();
    }
}

/// A node's update under way: told, staging, draining or swapping.
fn busy(state: NodeUpdateState) -> bool {
    matches!(state, NodeUpdateState::Staging | NodeUpdateState::Draining | NodeUpdateState::Swapping)
}

/// Whether `now` differs from `was` in a counter alone, in the same stage:
/// a download's bytes (of the same length), or the turns a drain waits for.
/// Such a word is kept in memory and puts the deadline off, but never
/// writes the book: a new stage or state does, and so does the 30 s word
/// that says nothing new.
fn only_counter_moved(was: Option<&UpdateProgress>, now: Option<&UpdateProgress>) -> bool {
    let (Some(was), Some(now)) = (was, now) else { return false };
    if was == now || was.stage != now.stage {
        return false;
    }
    match was.stage {
        Some(UpdateStage::Downloading) => now.bytes_total == was.bytes_total && now.active_turns == was.active_turns,
        Some(UpdateStage::Draining) => now.bytes_done == was.bytes_done && now.bytes_total == was.bytes_total,
        _ => false,
    }
}

/// Progress is of an update under way alone: each part, and the hub's,
/// that is no longer [`busy`] (done, current, failed, rolled back,
/// skipped, waiting, queued) says none.
fn clear_settled_progress(book: &mut Book) {
    for entry in book.nodes.values_mut().filter(|e| !busy(e.state)) {
        entry.progress = None;
    }
    if !busy(book.hub.state) {
        book.hub.progress = None;
    }
}

/// The nodes away at `now` only because they restart into their update:
/// each said it swaps, has not been welcomed since, and went away no longer
/// than [`RESTART_GRACE_MS`] ago. Never past the update's own deadline, so
/// a part left swapping in an old book excuses nothing.
fn restarting(book: &Book, nodes: &[crate::nodes::NodeReport], now: Millis, deadline_ms: Millis) -> HashSet<NodeId> {
    nodes
        .iter()
        .filter(|node| !node.now.connected)
        .filter(|node| {
            book.nodes.get(node.id.as_str()).is_some_and(|entry| {
                entry.state == NodeUpdateState::Swapping
                    && node.now.since.is_none_or(|since| since <= entry.at)
                    && now - entry.at <= deadline_ms
                    // Not seen to go: the hub itself started since.
                    && now - node.now.away_since.unwrap_or(entry.at) <= RESTART_GRACE_MS
            })
        })
        .map(|node| node.id.clone())
        .collect()
}

/// What a node's part shows: an update under way that the node is seen to
/// have come back from on the target (the machines' build, `node_target`)
/// is done, though the next step has not marked it yet.
fn shown(entry: &Entry, view: Option<&NodeView>, target: &str) -> NodeUpdateState {
    match view {
        Some(view) if busy(entry.state) && view.connected && at_or_past(&view.version, target) => NodeUpdateState::Done,
        _ => entry.state,
    }
}

/// The counts of a book.
pub fn counts(book: &Book) -> FleetCounts {
    let mut c = FleetCounts::default();
    for entry in book.nodes.values() {
        match entry.state {
            NodeUpdateState::Skipped => c.skipped += 1,
            _ => c.nodes += 1,
        }
        match entry.state {
            NodeUpdateState::Current | NodeUpdateState::Done => c.done += 1,
            NodeUpdateState::Staging | NodeUpdateState::Draining | NodeUpdateState::Swapping => c.updating += 1,
            NodeUpdateState::Waiting => c.waiting += 1,
            NodeUpdateState::QueuedOffline => c.queued_offline += 1,
            NodeUpdateState::Failed => c.failed += 1,
            NodeUpdateState::RolledBack => c.rolled_back += 1,
            NodeUpdateState::Skipped | NodeUpdateState::Unknown => {}
        }
    }
    c
}

/// The breaker counts only nodes that were sent the order: a node already
/// on the target is no proof the release works.
fn breaker_counts(book: &Book) -> FleetCounts {
    let mut c = FleetCounts::default();
    for entry in book.nodes.values().filter(|e| e.tried) {
        match entry.state {
            NodeUpdateState::Done | NodeUpdateState::Current => c.done += 1,
            NodeUpdateState::Failed => c.failed += 1,
            NodeUpdateState::RolledBack => c.rolled_back += 1,
            _ => {}
        }
    }
    c
}

/// How long to wait after the `retries`th failure in a row to have or
/// check the release: 1 s, doubled each time, at most 5 minutes.
pub fn backoff_ms(retries: u32) -> Millis {
    let doubled = BACKOFF_FIRST_MS.saturating_mul(1i64 << retries.saturating_sub(1).min(20));
    doubled.min(BACKOFF_MOST_MS)
}

/// How long the hub waits, after its own update's download failed, before
/// its `retry`th try again (from 1): [`HUB_FETCH_FIRST_MS`], doubled each
/// time.
pub fn hub_fetch_backoff_ms(retry: u32) -> Millis {
    HUB_FETCH_FIRST_MS.saturating_mul(1i64 << retry.saturating_sub(1).min(20))
}

/// The hub's part waits to begin its own update again after its download
/// failed: `waiting`, with the failure's code and time kept.
fn hub_retry_pending(hub: &HubEntry) -> bool {
    hub.state == NodeUpdateState::Waiting && hub.code == Some(FailureCode::FetchFailed)
}

/// Why the hub's own update stops before its swap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwapStop {
    /// The member called off the rollout it staged for.
    Cancelled,
    /// That rollout is no longer the one under way: started again (of the
    /// same version or another), or the book was already planned for
    /// another start.
    Replaced,
    /// The rollout could not be read from the record: never swapped
    /// blind.
    Unreadable,
}

impl SwapStop {
    /// Why, in words for the hub's log.
    pub fn reason(self) -> &'static str {
        match self {
            SwapStop::Cancelled => "its rollout was called off",
            SwapStop::Replaced => "its rollout was started again or replaced",
            SwapStop::Unreadable => "the rollout could not be read",
        }
    }
}

/// Whether the book is of this rollout: the same version (said with a `v`
/// or not) and the same start. Only a newer start replans a book, so a
/// book that is not is proof the rollout was replaced.
pub fn book_matches(book: &Book, rollout: &FleetRollout) -> bool {
    book.target == rollout.target_version.trim_start_matches('v') && book.started_at == rollout.started_at
}

/// Whether auto-update may start another rollout after `last` (halted,
/// cancelled or done), as this hub's book has it: the book is of `last`,
/// neither the hub nor any machine is mid-update ([`busy`]), and no part
/// the hub failed under a cancel may still be at it
/// ([`Entry::failed_under_cancel`]: its cancel is sent again when it is
/// back, and its word settles it). A cancelled rollout the book is not of
/// was never planned here, so nothing of it is under way ([`step`]).
pub fn settled_for_auto(book: &Book, last: &FleetRollout) -> bool {
    if !book_matches(book, last) {
        return last.state == RolloutState::Cancelled;
    }
    !busy(book.hub.state) && book.nodes.values().all(|e| !busy(e.state) && !e.failed_under_cancel())
}

/// Whether the hub's own update for `staged_for` must stop, as the book
/// and the record (`now`) have it, changing nothing: the book already
/// planned for another start, the rollout not to be read, called off, or
/// another start (of the same version or another). None: it may go on.
pub fn swap_stop(book: &Book, now: Option<&FleetRollout>, staged_for: &FleetRollout) -> Option<SwapStop> {
    if !book_matches(book, staged_for) {
        return Some(SwapStop::Replaced);
    }
    let same = |r: &FleetRollout| r.target_version == staged_for.target_version && r.started_at == staged_for.started_at;
    match now {
        None => Some(SwapStop::Unreadable),
        Some(now) if !same(now) => Some(SwapStop::Replaced),
        Some(now) if now.state == RolloutState::Cancelled => Some(SwapStop::Cancelled),
        Some(_) => None,
    }
}

/// The hub's part settled for a stop, when the book is still of the
/// rollout it staged for: `current` when it was called off, planned again
/// otherwise, so a rollout still under way gives the hub its turn again.
/// A book of another rollout is left as it is.
fn settle_stopped(book: &mut Book, why: SwapStop, staged_for: &FleetRollout, at: Millis) {
    if book_matches(book, staged_for) {
        book.hub = match why {
            SwapStop::Cancelled => HubEntry { state: NodeUpdateState::Current, code: None, at, halted: false, progress: None, detail: None },
            SwapStop::Replaced | SwapStop::Unreadable => HubEntry::default(),
        };
    }
}

/// Before the hub fetches and stages for `staged_for`, once its turn to
/// update is its own: a rollout already called off or replaced while it
/// waited is never staged for. Its part settles as [`stop_before_swap`]
/// settles it; nothing is set swapping.
pub fn stop_before_staging(book: &mut Book, now: Option<&FleetRollout>, staged_for: &FleetRollout, at: Millis) -> Option<SwapStop> {
    let why = swap_stop(book, now, staged_for)?;
    settle_stopped(book, why, staged_for, at);
    Some(why)
}

/// Just before the hub asks the watchdog for its swap, in one hold of the
/// book: the rollout it staged for (`staged_for`) must still be the one
/// under way (`now`, as the record has it) and the one the book is of: the
/// same version and the same start, and not cancelled. Then its part is
/// set `swapping` and None is said. Else the swap is never asked, and the
/// hub's part, if the book is still of that rollout, settles: `current`
/// when it was called off, planned again when it was replaced or the
/// rollout could not be read. A book of another rollout is left as it is.
pub fn stop_before_swap(book: &mut Book, now: Option<&FleetRollout>, staged_for: &FleetRollout, at: Millis) -> Option<SwapStop> {
    match swap_stop(book, now, staged_for) {
        Some(why) => {
            settle_stopped(book, why, staged_for, at);
            Some(why)
        }
        None => {
            book.hub = HubEntry { state: NodeUpdateState::Swapping, code: None, at, halted: false, progress: Some(UpdateProgress::at(UpdateStage::Restarting)), detail: None };
            None
        }
    }
}

/// The hub's own update for `rollout` says where it is ([`UpdateStage`]):
/// kept on its part, and its deadline put off, only while that part is
/// under way and the book is of that rollout; a word that comes after it
/// settled, or of a rollout replaced meanwhile, changes nothing. Says
/// whether the book is to be written: a new stage, never the bytes of a
/// download alone.
pub fn set_hub_progress(book: &mut Book, rollout: &FleetRollout, progress: UpdateProgress, at: Millis) -> bool {
    if !book_matches(book, rollout) || !busy(book.hub.state) || book.hub.progress.as_ref() == Some(&progress) {
        return false;
    }
    let counter_alone = only_counter_moved(book.hub.progress.as_ref(), Some(&progress));
    book.hub.progress = Some(progress);
    book.hub.at = at;
    !counter_alone
}

/// The hub's own update for `rollout` is still at it, with nothing new to say
/// of where it is: its deadline is put off, as [`set_hub_progress`] does and
/// only where it would. Nothing to write down.
pub fn put_off_hub_deadline(book: &mut Book, rollout: &FleetRollout, at: Millis) {
    if book_matches(book, rollout) && busy(book.hub.state) {
        book.hub.at = at;
    }
}

/// The hub's own update failed for `rollout`: its part settles `failed`
/// (`skipped` when the desktop app or no watchdog runs it), only while the
/// book is still of that rollout. A late failure of a rollout replaced
/// meanwhile never lands in the new one's book. Says whether it changed.
pub fn record_hub_failure(book: &mut Book, rollout: &FleetRollout, code: FailureCode, at: Millis) -> bool {
    if !book_matches(book, rollout) {
        return false;
    }
    let state = if matches!(code, FailureCode::DesktopManaged | FailureCode::NoWatchdog) { NodeUpdateState::Skipped } else { NodeUpdateState::Failed };
    book.hub = HubEntry { state, code: Some(code), at, halted: false, progress: None, detail: None };
    true
}

/// One step of the rollout. `local`: the node on the hub's machine, which
/// goes with the hub.
///
/// `timeouts`: the bounds a node's update is held to; a deadline alone
/// gives the rest their defaults under it.
pub fn step(book: &mut Book, rollout: &FleetRollout, views: &[NodeView], local: Option<&str>, hub: &HubSide<'_>, now: Millis, timeouts: impl Into<Timeouts>) -> Step {
    let timeouts: Timeouts = timeouts.into();
    let deadline_ms = timeouts.deadline_ms;
    let target = rollout.target_version.trim_start_matches('v').to_owned();
    let mut out = Step::default();
    let fleet: Vec<&NodeView> = views.iter().filter(|v| Some(v.id.as_str()) != local).collect();
    let cancelled = rollout.state == RolloutState::Cancelled;
    // A cancelled rollout this book is not of (another version, or another
    // start of this one): nothing of it is under way here, and it is never
    // planned. One read late, of a start before this book's, never calls
    // off the book's orders.
    if cancelled && (book.target != target || rollout.started_at != book.started_at) {
        return out;
    }

    // A rollout of another version, or of this one started again: the
    // waves are made again. The release pinned stays if it is the same.
    if book.target != target || rollout.started_at > book.started_at {
        let pinned = book.pinned.take().filter(|p| p.version == target);
        // The hub's alone: the machines it leaves out are never planned.
        let kept_out = |view: &NodeView| pinned.as_ref().is_some_and(|p| p.hub_only(hub.running) && p.keeps_out(view, &rollout.channel));
        let fleet: Vec<&NodeView> = fleet.iter().copied().filter(|v| !kept_out(v)).collect();
        let persistent: Vec<&NodeView> = fleet.iter().copied().filter(|v| !v.sandbox).collect();
        let waves = plan(&persistent);
        // Each machine's last error outlives the book it was kept in, the
        // machines this one leaves out included. A machine revoked or
        // removed from the record (one away is still in `views`) has its
        // dropped: never heard of again, it would be kept for ever.
        let mut last_errors = std::mem::take(&mut book.last_errors);
        last_errors.retain(|id, _| views.iter().any(|v| &v.id == id));
        // Sandboxes keep the build they follow until one past it qualifies.
        let last_sandbox_target = book.last_sandbox_target.take();
        *book = Book { target: target.clone(), started_at: rollout.started_at, pinned, resumed_at: rollout.resumed_at, last_errors, last_sandbox_target, ..Book::default() };
        let node_target = node_target_of(book);
        for view in &fleet {
            let (state, wave) = if view.sandbox {
                (NodeUpdateState::Skipped, LAST_NODE_WAVE)
            } else if at_or_past(&view.version, &node_target) {
                (NodeUpdateState::Current, waves[&view.id])
            } else {
                (NodeUpdateState::Waiting, waves[&view.id])
            };
            let code = view.sandbox.then_some(FailureCode::Sandbox);
            let entry = Entry { name: view.name.clone(), state, wave, code, at: now, ordered: None, tried: false, version: view.version.clone(), connected: view.connected, sandbox: view.sandbox, cancelled_at: None, cancel_sent: None, cancel_sent_at: None, progress: None, moved_at: None };
            book.nodes.insert(view.id.clone(), entry);
        }
    }

    // Resumed by the member: the nodes that failed or rolled back are
    // tried again, and the breaker counts their new tries alone. So is the
    // hub, if it was its update that halted the rollout.
    if rollout.state == RolloutState::Rolling && rollout.resumed_at > book.resumed_at {
        book.resumed_at = rollout.resumed_at;
        for entry in book.nodes.values_mut() {
            if matches!(entry.state, NodeUpdateState::Failed | NodeUpdateState::RolledBack) {
                entry.state = NodeUpdateState::Waiting;
                entry.code = None;
                entry.tried = false;
                entry.ordered = None;
                entry.at = now;
            }
        }
        if matches!(book.hub.state, NodeUpdateState::Failed | NodeUpdateState::RolledBack) || hub_retry_pending(&book.hub) {
            book.hub = HubEntry::default();
        }
        book.hub_retries = 0;
    }

    // A release that is the hub's alone leaves out each machine that runs
    // what it needs: never planned, told or skipped. One planned before
    // the release was had, and never told, is taken out again.
    let hub_only = book.pinned.as_ref().is_some_and(|p| p.hub_only(hub.running));
    // What the machines are updated to: the node build pinned beside a
    // hub-only release that names one, else the target. The hub's own
    // update is always to the target.
    let node_target = node_target_of(book);
    let started_at = book.started_at;
    let errors = &mut book.last_errors;

    // What each node is now.
    for view in &fleet {
        if hub_only && book.pinned.as_ref().is_some_and(|p| p.keeps_out(view, &rollout.channel)) {
            // Left out, it runs what this release asks of it: a failure
            // kept for it goes once it runs the version that failed.
            if view.connected {
                clear_error_if_past(errors, &view.id, &view.version);
            }
            match book.nodes.get(&view.id) {
                None => continue,
                Some(entry) if !entry.tried && !busy(entry.state) => {
                    book.nodes.remove(&view.id);
                    continue;
                }
                // Told already: settled as any other.
                Some(_) => {}
            }
        }
        let entry = book.nodes.entry(view.id.clone()).or_insert_with(|| Entry {
            // Paired since the rollout began: it goes with the rest.
            name: view.name.clone(),
            state: if view.sandbox { NodeUpdateState::Skipped } else { NodeUpdateState::Waiting },
            wave: LAST_NODE_WAVE,
            code: view.sandbox.then_some(FailureCode::Sandbox),
            at: now,
            ordered: None,
            tried: false,
            version: view.version.clone(),
            connected: view.connected,
            sandbox: view.sandbox,
            cancelled_at: None,
            cancel_sent: None,
            cancel_sent_at: None,
            progress: None,
            moved_at: None,
        });
        entry.name = view.name.clone();
        entry.version = view.version.clone();
        entry.connected = view.connected;
        // Known for a sandbox's only once it said so: never told.
        if view.sandbox {
            entry.sandbox = true;
            if matches!(entry.state, NodeUpdateState::Waiting | NodeUpdateState::QueuedOffline) {
                entry.state = NodeUpdateState::Skipped;
                entry.code = Some(FailureCode::Sandbox);
            }
        }
        if entry.state == NodeUpdateState::Skipped {
            continue;
        }
        let order_id = entry.ordered.as_ref().map(|(_, id)| id.clone());
        let rolled_back = view.outcome.as_ref().is_some_and(|o| o.state == NodeUpdateState::RolledBack && Some(&o.id) == order_id.as_ref());
        if rolled_back && entry.state != NodeUpdateState::RolledBack {
            let code = view.outcome.as_ref().and_then(|o| o.code).unwrap_or(FailureCode::StartFailed);
            errors.insert(view.id.clone(), entry.fail(NodeUpdateState::RolledBack, code, &node_target, started_at, now));
            continue;
        }
        if view.connected && at_or_past(&view.version, &node_target) {
            if !matches!(entry.state, NodeUpdateState::Current | NodeUpdateState::Done) {
                // Told, it came back on the target: done. Untold and past
                // it already: current.
                entry.state = if entry.tried || same_version(&view.version, &node_target) { NodeUpdateState::Done } else { NodeUpdateState::Current };
                entry.code = None;
                entry.at = now;
            }
            // Its update done: whatever failed before is behind it. Else
            // only once it runs the version that failed too.
            if entry.state == NodeUpdateState::Done {
                errors.remove(&view.id);
            } else {
                clear_error_if_past(errors, &view.id, &view.version);
            }
            continue;
        }
        if let Some(report) = view.report.as_ref().filter(|r| Some(&r.id) == order_id.as_ref()) {
            if busy(entry.state) {
                entry.heard(report.state, report.progress.as_ref(), now);
            }
            match report.state {
                // Each new word of progress puts its deadline off again:
                // a new state, or a stage or byte count the node had not
                // said, though its state is the same.
                NodeUpdateState::Staging | NodeUpdateState::Draining | NodeUpdateState::Swapping if busy(entry.state) && (entry.state != report.state || entry.progress != report.progress) => {
                    entry.state = report.state;
                    entry.progress = report.progress.clone();
                    entry.at = now;
                }
                NodeUpdateState::Failed if entry.state != NodeUpdateState::Failed => {
                    errors.insert(view.id.clone(), entry.fail(NodeUpdateState::Failed, report.code.unwrap_or(FailureCode::Other), &node_target, started_at, now));
                }
                NodeUpdateState::Skipped => {
                    entry.state = NodeUpdateState::Skipped;
                    entry.code = report.code;
                    entry.at = now;
                    continue;
                }
                // It stopped before its swap (a cancel), or runs what it
                // was told already: nothing is under way. So too for one
                // the hub failed itself under a cancel that reached it
                // late (its last error stays).
                NodeUpdateState::Current if busy(entry.state) || entry.failed_under_cancel() => {
                    entry.settle_current(now);
                    continue;
                }
                _ => {}
            }
        }
        if cancelled && busy(entry.state) {
            let since = *entry.cancelled_at.get_or_insert(now);
            // It said it swaps, then came back on the version it had, with
            // no word of a rollback: nothing was swapped.
            if entry.state == NodeUpdateState::Swapping && view.connected && view.since > entry.at && !at_or_past(&view.version, &node_target) {
                entry.state = NodeUpdateState::Current;
                entry.code = None;
                entry.ordered = None;
                entry.at = now;
                continue;
            }
            // A node that does not know the cancel, or is wedged, and
            // keeps saying it stages or drains (or says nothing) is not
            // waited for longer than the cancel timeout from when the
            // cancel was last sent it (from the cancel, while it was never
            // sent), and never a whole deadline past the cancel: one that
            // never answered its order fails `no_ack`. Failed, it is still
            // sent the cancel on each new connection. One swapping, which
            // no cancel stops, has a whole deadline to come back.
            let late = if entry.state == NodeUpdateState::Swapping {
                now - since > timeouts.deadline_ms
            } else {
                now - entry.cancel_sent_at.unwrap_or(since) > timeouts.cancel_ms || now - since > timeouts.deadline_ms
            };
            if late {
                let code = if entry.moved_at.is_none() { FailureCode::NoAck } else { FailureCode::TimedOut };
                errors.insert(view.id.clone(), entry.fail(NodeUpdateState::Failed, code, &node_target, started_at, now));
                continue;
            }
        }
        if busy(entry.state) {
            let ordered_at = entry.ordered.as_ref().map_or(entry.at, |(at, _)| *at);
            // A download said to be under way, on a connection the hub
            // still has: a stage that may rightly take long (checking a
            // signature, unpacking), a node that says no progress, or one
            // away is held to the deadline alone.
            let downloading = view.connected && entry.progress.as_ref().and_then(|p| p.stage) == Some(UpdateStage::Downloading);
            if entry.state == NodeUpdateState::Staging && entry.moved_at.is_none() && now - ordered_at > timeouts.ack_ms {
                // Told, and never a word of it since.
                errors.insert(view.id.clone(), entry.fail(NodeUpdateState::Failed, FailureCode::NoAck, &node_target, started_at, now));
            } else if now - entry.at > timeouts.deadline_ms {
                errors.insert(view.id.clone(), entry.fail(NodeUpdateState::Failed, FailureCode::TimedOut, &node_target, started_at, now));
            } else if entry.state == NodeUpdateState::Staging && downloading && entry.moved_at.is_some_and(|moved| now - moved.max(view.since) > timeouts.stall_ms) {
                // It answered, and says it is still downloading, but its
                // bytes have not moved. Counted from its present
                // connection at the earliest: a hello drops what it said,
                // and one back after a long gap (its download going on
                // meanwhile) has the stall timeout to say where it is.
                errors.insert(view.id.clone(), entry.fail(NodeUpdateState::Failed, FailureCode::Stalled, &node_target, started_at, now));
            }
        }
        if entry.state == NodeUpdateState::QueuedOffline && view.connected {
            entry.state = NodeUpdateState::Waiting;
        }
    }

    // Revoked or removed from the record since (a node merely away is
    // still in `views`, not connected): nothing more is heard of it. Its
    // part settles, skipped, so it never holds a wave, the rollout's end or
    // a cancel open, and the breaker never counts it; a part settled
    // already keeps its state.
    let present: HashSet<&str> = views.iter().map(|v| v.id.as_str()).collect();
    for (id, entry) in book.nodes.iter_mut().filter(|(id, _)| !present.contains(id.as_str())) {
        if !matches!(entry.state, NodeUpdateState::Done | NodeUpdateState::Current | NodeUpdateState::Failed | NodeUpdateState::RolledBack | NodeUpdateState::Skipped) {
            out.revoked.push(id.clone());
            entry.state = NodeUpdateState::Skipped;
            entry.code = None;
            entry.at = now;
        }
        entry.connected = false;
        entry.ordered = None;
        entry.cancel_sent = None;
        entry.cancel_sent_at = None;
        entry.cancelled_at = None;
    }

    // Called off: nodes not yet told are left on what they run, and each
    // node still staging or draining its order is told so, once on each
    // connection. So is one the hub failed itself under the cancel (away
    // or wedged when it was sent): it may still be at it, and stops before
    // its swap once told.
    if cancelled {
        let by_id: BTreeMap<&str, &&NodeView> = fleet.iter().map(|v| (v.id.as_str(), v)).collect();
        for (id, entry) in book.nodes.iter_mut() {
            match entry.state {
                NodeUpdateState::Waiting | NodeUpdateState::QueuedOffline => {
                    entry.state = NodeUpdateState::Current;
                    entry.code = None;
                    entry.ordered = None;
                    entry.at = now;
                }
                NodeUpdateState::Staging | NodeUpdateState::Draining | NodeUpdateState::Failed => {
                    if entry.state == NodeUpdateState::Failed && !entry.failed_under_cancel() {
                        continue;
                    }
                    let (Some((_, order)), Some(view)) = (entry.ordered.as_ref(), by_id.get(id.as_str())) else { continue };
                    if view.connected && entry.cancel_sent != Some(view.since) {
                        entry.cancel_sent = Some(view.since);
                        if busy(entry.state) {
                            entry.cancel_sent_at = Some(now);
                        }
                        out.cancels.push((id.clone(), order.clone()));
                    }
                }
                _ => {}
            }
        }
        // The hub's own update, if it was under way: done once it runs the
        // target, failed a deadline after its last word.
        if busy(book.hub.state) {
            if at_or_past(hub.running, &target) {
                book.hub = HubEntry { state: NodeUpdateState::Done, code: None, at: now, halted: false, progress: None, detail: None };
            } else if now - book.hub.at > deadline_ms {
                book.hub = HubEntry { state: NodeUpdateState::Failed, code: Some(FailureCode::TimedOut), at: now, halted: false, progress: None, detail: None };
            }
        }
    }

    // Nodes told now: those of the waves begun, once they are there, and
    // only while the release can be had.
    let sending = matches!(rollout.state, RolloutState::Rolling | RolloutState::Done) && now >= book.hold_until;
    let wave_now = rollout.wave.min(LAST_NODE_WAVE);
    if sending {
        let by_id: BTreeMap<&str, &&NodeView> = fleet.iter().map(|v| (v.id.as_str(), v)).collect();
        let pinned = book.pinned.clone();
        for (id, entry) in book.nodes.iter_mut() {
            if entry.wave > wave_now || !matches!(entry.state, NodeUpdateState::Waiting | NodeUpdateState::QueuedOffline) {
                continue;
            }
            // A cancelled rollout's are left where they are; a done one's
            // offline nodes still catch up.
            let Some(view) = by_id.get(id.as_str()) else { continue };
            if at_or_past(&view.version, &node_target) {
                entry.state = NodeUpdateState::Current;
                if view.connected {
                    clear_error_if_past(&mut book.last_errors, id, &view.version);
                }
                continue;
            }
            if !view.connected {
                entry.state = NodeUpdateState::QueuedOffline;
                continue;
            }
            if !view.capable {
                entry.state = NodeUpdateState::Skipped;
                entry.code = Some(FailureCode::Unsupported);
                continue;
            }
            // On another release channel: it would refuse the release (its
            // channel's root never signs another's), and that refusal is no
            // sign the release is bad. Skipped, never ordered or counted,
            // and said as what it is.
            if view.channel != rollout.channel {
                entry.state = NodeUpdateState::Skipped;
                entry.code = Some(FailureCode::DifferentChannel);
                entry.at = now;
                continue;
            }
            // Left out by the release: skipped, never counted as failed.
            if let Some(code) = pinned.as_ref().and_then(|p| p.leaves_out(view)) {
                entry.state = NodeUpdateState::Skipped;
                entry.code = Some(code);
                entry.at = now;
                continue;
            }
            let order = format!("upd-{target}-{id}-{now}");
            entry.state = NodeUpdateState::Staging;
            entry.ordered = Some((now, order.clone()));
            entry.tried = true;
            entry.code = None;
            entry.at = now;
            entry.moved_at = None;
            entry.cancel_sent = None;
            entry.cancel_sent_at = None;
            entry.cancelled_at = None;
            out.orders.push((id.clone(), order));
        }
    }

    // The waves and the breaker.
    let mut state = rollout.state;
    let mut wave = rollout.wave;
    let mut halted = rollout.halted.clone();
    let mut halted_code = rollout.halted_code;
    if state == RolloutState::Rolling {
        let tried = breaker_counts(book);
        if tried.over_threshold() {
            state = RolloutState::Halted;
            let bad = tried.failed + tried.rolled_back;
            let of = tried.done + bad;
            let nodes = if of == 1 { "node" } else { "nodes" };
            halted = Some(format!("{bad} of {of} {nodes} tried failed or rolled back, more than 5%"));
            halted_code = Some(FailureCode::TooManyFailed);
        } else if wave <= LAST_NODE_WAVE {
            let open = |w: u8| book.nodes.values().any(|e| e.wave <= w && (busy(e.state) || e.state == NodeUpdateState::Waiting));
            while wave <= LAST_NODE_WAVE && !open(wave) {
                wave += 1;
                // The next wave is told on the next step.
                if wave <= LAST_NODE_WAVE && book.nodes.values().any(|e| e.wave == wave && e.state == NodeUpdateState::Waiting) {
                    break;
                }
            }
            if wave > LAST_NODE_WAVE {
                if rollout.include_hub && !at_or_past(hub.running, &target) {
                    wave = HUB_WAVE;
                } else {
                    wave = LAST_NODE_WAVE;
                    state = RolloutState::Done;
                }
            }
        }
        if state == RolloutState::Rolling && wave == HUB_WAVE {
            if at_or_past(hub.running, &target) {
                book.hub = HubEntry { state: NodeUpdateState::Done, code: None, at: now, halted: false, progress: None, detail: None };
                state = RolloutState::Done;
            } else if hub.desktop_managed || hub.no_watchdog || book.hub.state == NodeUpdateState::Skipped {
                // The desktop app updates its own hub, and a hub no watchdog
                // runs is updated by hand: the rollout is done without it,
                // and never halts for it.
                if book.hub.state != NodeUpdateState::Skipped {
                    let code = if hub.desktop_managed { FailureCode::DesktopManaged } else { FailureCode::NoWatchdog };
                    book.hub = HubEntry { state: NodeUpdateState::Skipped, code: Some(code), at: now, halted: false, progress: None, detail: None };
                }
                state = RolloutState::Done;
            } else {
                if busy(book.hub.state) && now - book.hub.at > deadline_ms {
                    book.hub = HubEntry { state: NodeUpdateState::Failed, code: Some(FailureCode::TimedOut), at: now, halted: false, progress: None, detail: None };
                }
                // Its download failed (the network, not the release): begun
                // again a while later, longer each time, before the rollout
                // halts for it. It waits from the failure's time.
                if book.hub.state == NodeUpdateState::Failed && book.hub.code == Some(FailureCode::FetchFailed) && book.hub_retries < HUB_FETCH_RETRIES {
                    book.hub_retries += 1;
                    book.hub = HubEntry { state: NodeUpdateState::Waiting, code: Some(FailureCode::FetchFailed), at: book.hub.at, halted: false, progress: None, detail: None };
                }
                if matches!(book.hub.state, NodeUpdateState::RolledBack | NodeUpdateState::Failed) {
                    // Halted until the member resumes it: then it is tried again.
                    book.hub.halted = true;
                    state = RolloutState::Halted;
                    let rolled_back = book.hub.state == NodeUpdateState::RolledBack;
                    halted = Some(if rolled_back {
                        let why = book.hub.detail.as_deref().unwrap_or("its new version did not start, or did not stay healthy");
                        format!("The hub's update was rolled back: {why}")
                    } else if book.hub.code == Some(FailureCode::FetchFailed) {
                        format!("The hub's update could not be downloaded in {} tries", HUB_FETCH_RETRIES + 1)
                    } else {
                        "The hub's update did not finish".into()
                    });
                    halted_code = book.hub.code.or(Some(if rolled_back { FailureCode::StartFailed } else { FailureCode::Other }));
                } else if hub_retry_pending(&book.hub) && now < book.hub.at.saturating_add(hub_fetch_backoff_ms(book.hub_retries)) {
                    // Its wait is not over: still rolling, nothing begun.
                } else if !busy(book.hub.state) {
                    book.hub = HubEntry { state: NodeUpdateState::Staging, code: None, at: now, halted: false, progress: None, detail: None };
                    out.hub_due = true;
                }
            }
        }
    }
    if state != RolloutState::Halted {
        halted = None;
        halted_code = None;
    }
    if matches!(book.hub.state, NodeUpdateState::Done | NodeUpdateState::Current | NodeUpdateState::Skipped) {
        book.hub_retries = 0;
    }
    clear_settled_progress(book);
    let counts = counts(book);
    out.progress = Some(FleetProgress { target_version: target, state, wave, halted, halted_code, counts, resumed_at: rollout.resumed_at, started_at: rollout.started_at });
    out
}

/// What the rollout needs of the world, so a test can give it its own.
pub trait World: Send + Sync {
    fn views(&self) -> Vec<NodeView>;
    fn order(&self, node: &str, order: UpdateOrder) -> bool;
}

/// Why the hub's own update did not go: the code screens show, and the
/// words for the hub's log.
pub type HubFailure = (FailureCode, String);

/// The hub's rollout of updates.
pub struct Fleet {
    pub data: PathBuf,
    pub releases: Arc<Releases>,
    record: OnceLock<Record>,
    /// Held weakly: the nodes hold this rollout ([`crate::nodes::Nodes::set_fleet`]).
    nodes: OnceLock<crate::nodes::WeakNodes>,
    book: Mutex<Book>,
    /// The bounds a node's update is held to ([`Timeouts::from_env`]).
    timeouts: Timeouts,
    /// The desktop app runs this hub and updates it (`PILL_HUB_DESKTOP_MANAGED=1`).
    desktop_managed: bool,
    /// The program this hub runs its machine's node as, once it does
    /// ([`Fleet::runs_node`]).
    local_program: OnceLock<PathBuf>,
    /// What that app says of its own update, and how it is restarted into one.
    pub desktop: Arc<crate::desktop_control::DesktopControl>,
    /// Set when the hub's own turn came and it was staged: the version,
    /// and whether the swap leaves this machine's node running.
    pub swap: tokio::sync::watch::Sender<Option<SwapTarget>>,
    last_progress: Mutex<Option<FleetProgress>>,
    /// One look for a release at a time: a periodic one and one after a
    /// switch of tracks never race each other.
    checking: tokio::sync::Mutex<()>,
    /// One update of the hub's own at a time, from the look before it
    /// stages to the swap asked: two (a rollout called off and started
    /// again of the same version) never share `.staging-<version>`.
    updating_hub: tokio::sync::Mutex<()>,
    /// The app offers the Redpill track in Settings (`PILL_HUB_REDPILL`,
    /// [`crate::Config::redpill_enabled`]); `fleet.status` says so. Off by
    /// default: only what the app shows hangs on it.
    redpill_enabled: AtomicBool,
    /// How often the hub looks for a release, in milliseconds
    /// ([`crate::Config::release_check_ms`]): `Some(0)` never, `None` the
    /// default cadence, `Some(ms)` every `ms`. [`Fleet::new`] leaves it off
    /// (`Some(0)`): only a hub told to looks.
    release_check_ms: Mutex<Option<u64>>,
    /// A step is wanted now, not at the next tick: the member called the
    /// rollout off.
    wake: tokio::sync::Notify,
    /// The last look for a release: when, on which channel, and whether it
    /// got an answer. The periodic one, one after a switch of tracks and one
    /// asked for (`fleet.check`) all count, so none repeats another just
    /// made.
    looked: Mutex<Option<Look>>,
    /// The channel the workspace followed when it was last read, by any
    /// read of this fleet's ([`Fleet::workspace`]; the rollout's tick reads
    /// it every tick): whether a look is due is told from it, never from a
    /// read of its own. None until a workspace is seen.
    channel_seen: Mutex<Option<String>>,
    /// The node build a pinned hub-only release names, when it could not be
    /// had as the release was pinned: its version, and when it is looked for
    /// again ([`BACKOFF_MOST_MS`] after), never at every tick.
    node_release_retry: Mutex<Option<(String, Millis)>>,
    /// The start of the rollout whose end was looked at again (a look after
    /// it settles `done`): once per rollout, never at every tick.
    looked_after_done: Mutex<Millis>,
    /// The warm snapshot of the swap asked, pinned until the hub exits
    /// ([`Fleet::take_warm_pins`]).
    warm_pins: Mutex<Option<WarmSnapshotPins>>,
    /// The last offer auto-update tried to start, under the mode it was
    /// tried in, and when: tried again only for another offer or mode, or
    /// [`AUTO_RETRY_MS`] after ([`Fleet::maybe_auto_start`]).
    last_auto_attempt: Mutex<Option<(AutoAttempt, Millis)>>,
    /// The release downloaded ahead of time ([`Fleet::download_ahead`]).
    ahead: Mutex<Option<Ahead>>,
    /// A test's word that the hub swaps itself, which no test's process
    /// does (`pill-watchdog` runs none).
    #[cfg(test)]
    swaps: AtomicBool,
    /// A test's word of the free bytes on the hub's disk.
    #[cfg(test)]
    free: Mutex<Option<u64>>,
    /// The release cloud sandboxes take now ([`refresh_sandbox_target`]),
    /// worked out each time the book is kept: read on every sandbox
    /// dispatch, so never behind the book's lock, which a tick holds
    /// across its write to disk.
    sandbox_target: Mutex<Option<String>>,
    /// Where following the machines' release failed for sandboxes
    /// ([`crate::sandbox_bin::FollowMarks`]).
    pub sandbox_marks: crate::sandbox_bin::FollowMarks,
}

/// An offer auto-update tried: its version, channel and whether the hub
/// goes too, and the mode it was tried in.
type AutoAttempt = (String, String, bool, AutoUpdate);

/// One look for a release, as [`Fleet::looked`] keeps it.
#[derive(Clone, Debug)]
struct Look {
    at: tokio::time::Instant,
    channel: String,
    /// The release server answered (a release or none): a failed look is
    /// never the answer to one asked for after it.
    ok: bool,
    /// How many looks in a row failed on this channel, this one included: 0
    /// when it got an answer ([`Look::after`]).
    failures: u32,
}

impl Look {
    /// A look on `channel` that ended at `at`, after `prev`: a failure adds
    /// to the ones in a row on the same channel; an answer, or another
    /// channel, starts the count again.
    fn after(prev: Option<&Look>, at: tokio::time::Instant, channel: String, ok: bool) -> Look {
        let failures = match prev {
            _ if ok => 0,
            Some(prev) if !prev.ok && prev.channel == channel => prev.failures.saturating_add(1),
            _ => 1,
        };
        Look { at, channel, ok, failures }
    }
}

impl Fleet {
    pub fn new(data: &Path, running: &str) -> Arc<Fleet> {
        let mut book: Book = std::fs::read(data.join("fleet.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        migrate_loaded_book(&mut book, crate::now_ms());
        let sandbox_target = refresh_sandbox_target(&mut book, running);
        let timeouts = Timeouts::from_env();
        let desktop_managed = std::env::var(DESKTOP_MANAGED_ENV).ok().is_some_and(|v| v.trim() == "1");
        Arc::new(Fleet {
            data: data.to_path_buf(),
            releases: Arc::new(Releases::new(data, running)),
            record: OnceLock::new(),
            nodes: OnceLock::new(),
            book: Mutex::new(book),
            timeouts,
            desktop_managed,
            local_program: OnceLock::new(),
            desktop: Arc::default(),
            swap: tokio::sync::watch::channel(None).0,
            last_progress: Mutex::default(),
            checking: tokio::sync::Mutex::new(()),
            updating_hub: tokio::sync::Mutex::new(()),
            redpill_enabled: AtomicBool::new(false),
            release_check_ms: Mutex::new(Some(0)),
            wake: tokio::sync::Notify::new(),
            looked: Mutex::default(),
            channel_seen: Mutex::default(),
            node_release_retry: Mutex::default(),
            looked_after_done: Mutex::default(),
            warm_pins: Mutex::default(),
            last_auto_attempt: Mutex::default(),
            ahead: Mutex::default(),
            #[cfg(test)]
            swaps: AtomicBool::new(false),
            #[cfg(test)]
            free: Mutex::default(),
            sandbox_target: Mutex::new(sandbox_target),
            sandbox_marks: crate::sandbox_bin::FollowMarks::default(),
        })
    }

    /// The same fleet, saying in `fleet.status` whether the app offers the
    /// Redpill track (`PILL_HUB_REDPILL`). [`Fleet::new`] leaves it off.
    pub fn with_redpill(self: Arc<Self>, enabled: bool) -> Arc<Self> {
        self.redpill_enabled.store(enabled, Ordering::Relaxed);
        self
    }

    /// Told that this hub runs its machine's node, as `program`: where that is
    /// in `PillNode.app`, the hub's own update updates the app too
    /// ([`crate::node_app`]). Never told where that node runs on its own
    /// (it updates its app itself).
    pub fn runs_node(&self, program: &Path) {
        let _ = self.local_program.set(program.to_path_buf());
    }

    /// The same fleet, looking for a release as `ms` says (`Some(0)` never,
    /// `None` the channel's default cadence, `Some(ms)` every `ms`
    /// milliseconds; [`crate::Config::release_check_ms`]). [`Fleet::new`]
    /// never looks.
    pub fn with_release_check(self: Arc<Self>, ms: Option<u64>) -> Arc<Self> {
        *self.release_check_ms.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = ms;
        self
    }

    /// The same fleet, of a hub the desktop app at `access` runs
    /// ([`crate::Config::desktop_control`]).
    pub fn with_desktop(self: Arc<Self>, access: Option<crate::desktop_control::Access>) -> Arc<Self> {
        if let Some(access) = access {
            self.desktop.set_access(access);
        }
        self
    }

    /// The cadence this hub was given, as given: `Some(0)` never, `None`
    /// the channel's default, `Some(ms)` every `ms` milliseconds.
    pub fn release_check_override(&self) -> Option<u64> {
        *self.release_check_ms.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// How often this hub looks for a release on `channel`, in milliseconds;
    /// 0 never. Left to the default (`None`): [`REDPILL_CHECK_MS`] on
    /// `redpill` and [`STABLE_CHECK_MS`] on `stable` (and any other).
    pub fn release_check_ms(&self, channel: &str) -> u64 {
        check_every_ms_for(channel, self.release_check_override())
    }

    pub fn attach(&self, record: Record, nodes: &crate::nodes::Nodes) {
        let _ = self.record.set(record);
        let _ = self.nodes.set(nodes.downgrade());
    }

    /// The nodes, while the hub runs ([`Fleet::attach`]).
    fn nodes(&self) -> Option<crate::nodes::Nodes> {
        self.nodes.get().and_then(crate::nodes::WeakNodes::upgrade)
    }

    /// Step the rollout now, not at the next tick (`fleet.update_cancel`).
    pub fn wake(&self) {
        self.wake.notify_one();
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Book> {
        self.book.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// What a node said of an update under way. Each word of progress puts
    /// its deadline off again; what it said in its own words goes to the log.
    ///
    /// Only of the order the node's part is under way with: a word of an
    /// older order, or one that comes after its part settled (a cancel
    /// acknowledged, a deadline passed), changes nothing. An order's end
    /// the node says itself (`current` once it stopped before its swap,
    /// `failed`, `skipped`) settles its part at once.
    pub fn reported(&self, node: &NodeId, report: &UpdateReport) {
        if let Some(error) = report.error.as_deref() {
            eprintln!("pill-hub: node {node}'s update {} ({:?}): {error}", report.id, report.code);
        }
        let mut guard = self.lock();
        let book: &mut Book = &mut guard;
        let (node_target, started_at) = (node_target_of(book), book.started_at);
        let Some(entry) = book.nodes.get_mut(node.as_str()) else { return };
        if !entry.ordered.as_ref().is_some_and(|(_, id)| id == &report.id) {
            return;
        }
        let now = crate::now_ms();
        // Failed by the hub under a cancel that reached it late: only its
        // `current` (it stopped before its swap) is taken, as settled.
        if entry.failed_under_cancel() {
            if report.state == NodeUpdateState::Current {
                entry.settle_current(now);
                entry.progress = None;
                self.keep_book(book);
            }
            return;
        }
        if !busy(entry.state) {
            return;
        }
        entry.heard(report.state, report.progress.as_ref(), now);
        match report.state {
            state if busy(state) => {
                // Only a counter moved on (a download's bytes, a drain's
                // turns): kept in memory, its deadline put off, but the book
                // is not written for each such word. Any other word is, as
                // before.
                let counter_alone = entry.state == state && only_counter_moved(entry.progress.as_ref(), report.progress.as_ref());
                entry.state = state;
                entry.progress = report.progress.clone();
                entry.at = now;
                if !counter_alone {
                    self.keep_book(book);
                }
                return;
            }
            NodeUpdateState::Current => {
                entry.state = NodeUpdateState::Current;
                entry.code = None;
                entry.ordered = None;
            }
            NodeUpdateState::Failed => {
                let error = entry.fail(NodeUpdateState::Failed, report.code.unwrap_or(FailureCode::Other), &node_target, started_at, now);
                entry.ordered = None;
                entry.progress = None;
                book.last_errors.insert(node.to_string(), error);
                self.keep_book(book);
                return;
            }
            NodeUpdateState::Skipped => {
                entry.state = NodeUpdateState::Skipped;
                entry.code = report.code;
                entry.ordered = None;
            }
            _ => return,
        }
        entry.progress = None;
        entry.at = now;
        self.keep_book(book);
    }

    /// Which of `nodes` are away at `now` only because they restart into
    /// their update ([`restarting`]): no fault of theirs.
    pub fn restarting(&self, nodes: &[crate::nodes::NodeReport], now: Millis) -> HashSet<NodeId> {
        // Asked every second: the book is waited for only when one is away.
        if nodes.iter().all(|node| node.now.connected) {
            return HashSet::new();
        }
        restarting(&self.lock(), nodes, now, self.timeouts.deadline_ms)
    }

    /// The release cloud sandboxes take now, when it is not the hub's own
    /// ([`refresh_sandbox_target`]): as last worked out, never waiting on
    /// the book.
    pub fn sandbox_target(&self) -> Option<String> {
        self.sandbox_target.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    /// Writes `book` to disk, the release sandboxes take worked out again
    /// first ([`Fleet::sandbox_target`]).
    fn keep_book(&self, book: &mut Book) {
        let target = refresh_sandbox_target(book, &self.releases.running);
        *self.sandbox_target.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = target;
        if let Ok(bytes) = serde_json::to_vec_pretty(book) {
            let _ = pill_release::trust::write_atomic(&self.data.join("fleet.json"), &bytes);
        }
    }

    async fn workspace(&self) -> Option<Workspace> {
        let record = self.record.get()?;
        let ws = record.read(|store| store.find::<Workspace>(WORKSPACE_KEY)).await.ok().flatten()?;
        *self.channel_seen.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(ws.release_channel.clone());
        Some(ws)
    }

    /// The nodes as the record and their connections have them. None when
    /// the record could not be read: never taken as a fleet with no nodes,
    /// which would settle every part as removed.
    async fn views(&self) -> Option<Vec<NodeView>> {
        let (record, nodes) = (self.record.get()?, self.nodes()?);
        let rows: Vec<Node> = match record.read(|store| store.all::<Node>()).await {
            Ok(rows) => rows,
            Err(err) => {
                eprintln!("pill-hub: the fleet's nodes could not be read: {err}");
                return None;
            }
        };
        let now: std::collections::HashMap<String, crate::nodes::NodeNow> = nodes.list().into_iter().map(|r| (r.id.to_string(), r.now)).collect();
        let views = rows
            .into_iter()
            .filter(|n| !n.revoked)
            .map(|n| {
                let live = now.get(n.id.as_str()).cloned().unwrap_or_default();
                NodeView {
                    id: n.id.to_string(),
                    name: n.name.clone(),
                    connected: live.connected,
                    version: if live.binary_version.is_empty() { live.version.clone() } else { live.binary_version.clone() },
                    capable: live.capabilities.iter().any(|c| c == CAP_SELF_UPDATE),
                    sandbox: n.sandbox.is_some() || live.sandbox.is_some(),
                    outcome: live.update_outcome.clone(),
                    report: live.update_report.clone(),
                    os: os_family(&n.os).to_owned(),
                    arch: live.arch.clone().unwrap_or_else(|| "x86_64".to_owned()),
                    protocol: live.protocol_version,
                    channel: pill_proto::fleet::release_channel_of(&live.capabilities),
                    since: live.since.unwrap_or(0),
                }
            })
            .collect();
        Some(views)
    }

    /// The release of the rollout's target, and the node build its machines
    /// take (the target itself, or the older node build a hub-only release
    /// names): the ones pinned when the rollout first had them, else found,
    /// verified and pinned now.
    ///
    /// A target the hub runs already (a catch-up of the machines behind the
    /// node build it names) is had as the hub's own release
    /// ([`Releases::own_release`]): never refused for a newer seq taken since.
    async fn target_release(&self, rollout: &FleetRollout) -> Result<(Release, Release), String> {
        let version = rollout.target_version.trim_start_matches('v').to_owned();
        let pinned = self.lock().pinned.clone().filter(|p| p.version == version);
        if let Some(pinned) = pinned {
            let release = self.releases.pinned(&pinned.version, pinned.manifest.as_bytes(), &pinned.signatures, &pinned.sha256, &rollout.channel)?;
            // The node build pinned beside it, checked again, and still the
            // one it names: else it is dropped and looked for again, and the
            // hub's own update never waits on it.
            let pinned_node = pinned.node_release.as_ref().map(|node| {
                self.releases
                    .pinned(&node.version, node.manifest.as_bytes(), &node.signatures, &node.sha256, &rollout.channel)
                    .and_then(|n| if same_version(&n.manifest.version, &release.manifest.node_version) { Ok(n) } else { Err(format!("v{} is not the node build v{} names", n.manifest.version, release.manifest.version)) })
                    // Expired since it was pinned: a machine would refuse it,
                    // and the release may carry it re-signed.
                    .and_then(|n| if fresh(&n.manifest) { Ok(n) } else { Err(format!("v{} expired", n.manifest.version)) })
            });
            let node = match pinned_node {
                Some(Ok(node)) => node,
                Some(Err(err)) => {
                    eprintln!("pill-hub: the node build pinned beside v{} is dropped: {err}", release.manifest.version);
                    {
                        let mut book = self.lock();
                        if let Some(pin) = book.pinned.as_mut().filter(|p| p.version == release.manifest.version) {
                            pin.node_release = None;
                            self.keep_book(&mut book);
                        }
                    }
                    self.late_node_release(&release, &rollout.channel).await.unwrap_or_else(|| release.clone())
                }
                None => self.late_node_release(&release, &rollout.channel).await.unwrap_or_else(|| release.clone()),
            };
            return Ok((release, node));
        }
        // The release the hub runs (a catch-up of machines behind the node
        // build it names): its own, never refused for a newer seq taken since.
        let release = if same_version(&version, &self.releases.running) { self.releases.own_release(&version, &rollout.channel).await? } else { self.releases.release(&version, &rollout.channel).await? };
        let node = self.releases.resolve_node_release(&release, &rollout.channel).await;
        if node.is_none() && release.manifest.names_older_node_build() {
            self.retry_node_release_later(&release.manifest.node_version);
        }
        if let Some(mut pin) = Pinned::of(&release) {
            pin.node_release = node.as_ref().and_then(PinnedNode::of);
            let mut book = self.lock();
            // Kept for this target only: a book of another is planned again,
            // and keeps the pin only if it is of the same version.
            book.pinned = Some(pin);
            self.keep_book(&mut book);
        }
        let node = node.unwrap_or_else(|| release.clone());
        Ok((release, node))
    }

    /// The node build a release pinned without one names, looked for again
    /// when it is due ([`Fleet::node_release_retry`]): it could not be had
    /// when the release was pinned (the mirror away a moment). Pinned beside
    /// the release once had.
    async fn late_node_release(&self, release: &Release, channel: &str) -> Option<Release> {
        if !release.manifest.names_older_node_build() {
            return None;
        }
        let wanted = release.manifest.node_version.trim_start_matches('v').to_owned();
        let due = self.node_release_retry.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref().is_none_or(|(v, at)| v != &wanted || crate::now_ms() >= *at);
        if !due {
            return None;
        }
        let Some(node) = self.releases.resolve_node_release(release, channel).await else {
            self.retry_node_release_later(&wanted);
            return None;
        };
        *self.node_release_retry.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        let mut book = self.lock();
        if let Some(pin) = book.pinned.as_mut().filter(|p| p.version == release.manifest.version && p.node_release.is_none()) {
            pin.node_release = PinnedNode::of(&node);
            self.keep_book(&mut book);
        }
        Some(node)
    }

    /// Whether the rollout started at `started_at` is to be looked at again
    /// now it settled: once per rollout. Its progress not taken by the
    /// record (the next tick settles it again) never looks twice.
    fn look_after_done(&self, started_at: Millis) -> bool {
        let mut last = self.looked_after_done.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if *last == started_at {
            return false;
        }
        *last = started_at;
        true
    }

    fn retry_node_release_later(&self, version: &str) {
        *self.node_release_retry.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some((version.trim_start_matches('v').to_owned(), crate::now_ms() + BACKOFF_MOST_MS));
    }

    /// The release could not be had or checked: nothing is sent for a
    /// while, longer after each failure in a row.
    fn back_off(&self, now: Millis) {
        let mut book = self.lock();
        book.retries = book.retries.saturating_add(1);
        book.hold_until = now + backoff_ms(book.retries);
        self.keep_book(&mut book);
    }

    fn had_release(&self) {
        let mut book = self.lock();
        if book.retries != 0 || book.hold_until != 0 {
            book.retries = 0;
            book.hold_until = 0;
            self.keep_book(&mut book);
        }
    }

    /// One look at the rollout: orders sent, progress told to the record,
    /// the hub's own update begun when its turn comes.
    pub async fn tick(self: &Arc<Self>) {
        let Some(ws) = self.workspace().await else { return };
        // The rollout read first: what this step sends (a cancel, the last
        // orders, how it ends) goes out before another rollout may replace
        // it. Then, with none or once the last one's book settled, an update
        // auto-update allows is started; the next tick (now) steps it.
        if let Some(rollout) = ws.fleet.clone() {
            self.step_rollout(&ws, rollout).await;
        }
        self.desktop_auto(&ws).await;
        if self.maybe_auto_start(&ws).await {
            self.wake();
            return;
        }
        self.download_ahead(&ws).await;
    }

    /// Auto-update of the desktop app that runs this hub, which no rollout
    /// reaches: what the workspace lets it ask of the app now
    /// ([`crate::desktop_control::auto_step`]), a download ahead of time among
    /// it, whether or not a window of the app is open to ask.
    async fn desktop_auto(&self, ws: &Workspace) {
        let Some(live) = self.desktop.live() else { return };
        let open = ws.auto_update_schedule.allows_now(schedule_minute(ws, crate::now_ms()));
        // Counted only where it decides anything. Not to be read now, they are taken to run.
        let ready = live.phase == pill_proto::fleet::DesktopUpdatePhase::Ready;
        let running = match (ws.auto_update, self.record.get()) {
            (AutoUpdate::NonInterrupting, Some(record)) if ready => record.read(|store| Ok(store.running_threads()?.len())).await.unwrap_or(1),
            _ => 0,
        };
        self.desktop.auto(ws.auto_update, ws.auto_update_download, open, running);
    }

    /// The release offered fetched and checked onto the hub's disk ahead of
    /// its rollout, where the workspace asks for it
    /// (`Workspace::auto_update_download`): never installed, and no machine
    /// told. On a task of its own, one at a time, so the tick never waits.
    /// Turned off, or another release offered, the fetch under way stops.
    /// One that failed is tried again [`AUTO_RETRY_MS`] later; at once for
    /// another release, or once turned off and on. Nothing begins during a
    /// rollout, which fetches its own files; a fetch under way as one starts
    /// goes on, and the rollout waits on that fetch, never on a second.
    async fn download_ahead(self: &Arc<Self>, ws: &Workspace) {
        if !ws.auto_update_download {
            self.lock_ahead().take();
            return;
        }
        if ws.fleet.as_ref().is_some_and(|f| matches!(f.state, RolloutState::Rolling | RolloutState::Paused)) {
            return;
        }
        let channel = &ws.release_channel;
        if ws.update_available.is_none() && self.releases.held_latest(channel).is_none() {
            self.lock_ahead().take();
            return;
        }
        let views = self.views().await;
        let local = ws.local_node.as_ref().map(|n| n.to_string());
        let (checked_at, _) = self.last_look();
        let Some(offer) = self.live_available(ws.update_available.clone(), views.as_deref(), local.as_deref(), channel, checked_at) else {
            self.lock_ahead().take();
            return;
        };
        // The machines not to be read now: the hub's own file all the same,
        // theirs at a later tick.
        if views.is_none() && !offer.updates_hub {
            return;
        }
        let views = views.unwrap_or_default();
        // From the manifests held or on the hub's disk, which the look that
        // found the release kept: never fetched here.
        let Some(release) = self.releases.stored_release(&offer.version, channel) else { return };
        let node = if release.manifest.names_older_node_build() { self.releases.stored_release(&release.manifest.node_version, channel).filter(|n| fresh(&n.manifest)) } else { None };
        let hub_system = (offer.updates_hub && self.swaps_self()).then(|| (pill_release::manifest::this_os(), pill_release::manifest::this_arch()));
        let files = files_ahead(&release, node.as_ref(), hub_system, &self.releases.running, channel, &views, local.as_deref());
        let version = release.manifest.version.clone();
        let now = crate::now_ms();
        let mut ahead = self.lock_ahead();
        if ahead.as_ref().is_some_and(|a| a.status.version != version || a.channel != *channel) {
            *ahead = None;
        }
        // Said, never left out: a screen would wait for a download that
        // never comes. A machine that comes behind the release ends it.
        if files.is_empty() {
            if ahead.as_ref().is_none_or(|a| a.status.state != DownloadState::NotNeeded) {
                let status = UpdateDownload { version, state: DownloadState::NotNeeded, ready: 0, total: 0, bytes_done: 0, bytes_total: None, code: None };
                *ahead = Some(Ahead { channel: channel.clone(), status, held: BTreeSet::new(), failed_at: None, n: 0, task: None });
            }
            return;
        }
        if let Some(a) = ahead.as_ref() {
            let waits = match a.status.state {
                DownloadState::Downloading => true,
                DownloadState::Failed => a.failed_at.is_some_and(|at| now.saturating_sub(at) < AUTO_RETRY_MS),
                // A machine of another system may have come since.
                _ => files.iter().all(|f| a.held.contains(f)),
            };
            if waits {
                return;
            }
        }
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let total: u64 = files.iter().map(|f| f.size).sum();
        let status = UpdateDownload { version, state: DownloadState::Downloading, ready: 0, total: files.len() as u32, bytes_done: 0, bytes_total: Some(total), code: None };
        // What an earlier try holds stays on disk: said again as it is checked.
        let mut next = Ahead { channel: channel.clone(), status, held: BTreeSet::new(), failed_at: None, n, task: None };
        let fleet = self.clone();
        let task = tokio::spawn(async move { fleet.fetch_ahead(n, release, node, files).await });
        next.task = Some(task.abort_handle());
        *ahead = Some(next);
    }

    fn lock_ahead(&self) -> std::sync::MutexGuard<'_, Option<Ahead>> {
        self.ahead.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Changes how try `n` stands; false, and nothing, once another took
    /// its place.
    fn set_ahead(&self, n: u64, change: impl FnOnce(&mut Ahead)) -> bool {
        let mut ahead = self.lock_ahead();
        match ahead.as_mut().filter(|a| a.n == n) {
            Some(a) => {
                change(a);
                true
            }
            None => false,
        }
    }

    /// One try of [`Fleet::download_ahead`]: `files` of `release` and of the
    /// node build it names, one after another.
    async fn fetch_ahead(&self, n: u64, release: Release, node: Option<Release>, files: Vec<FileAhead>) {
        let version = release.manifest.version.clone();
        let failed = |code: FailureCode, why: &str| {
            eprintln!("pill-hub: v{version} could not be downloaded ahead of its update ({code:?}): {why}");
            self.set_ahead(n, |a| {
                a.status.state = DownloadState::Failed;
                a.status.code = Some(code);
                a.failed_at = Some(crate::now_ms());
                a.task = None;
            });
        };
        // Never the disk's last room, which the hub's databases need.
        let missing: u64 = files.iter().filter(|f| !self.releases.has_file(&f.version, &f.name)).map(|f| f.size).sum();
        if missing > 0 && !warm_space_ok(self.free_bytes(), missing) {
            return failed(FailureCode::NoSpace, "too little free disk space");
        }
        let mut before = 0u64;
        for file in files {
            let of = node.as_ref().filter(|node| node.manifest.version == file.version).unwrap_or(&release);
            let said = |progress: UpdateProgress| {
                if let Some(bytes) = progress.bytes_done {
                    self.set_ahead(n, |a| a.status.bytes_done = before + bytes.min(file.size));
                }
            };
            if let Err((code, why)) = self.releases.artifact_coded(of, &file.name, &said).await {
                return failed(code, &why);
            }
            before += file.size;
            let ours = self.set_ahead(n, |a| {
                a.status.bytes_done = before;
                a.status.ready += 1;
                a.held.insert(file.clone());
            });
            if !ours {
                return;
            }
        }
        if self.set_ahead(n, |a| {
            a.status.state = DownloadState::Ready;
            a.task = None;
        }) {
            eprintln!("pill-hub: v{version} is downloaded and checked, ready to install");
            self.drop_superseded(&release).await;
        }
    }

    /// Lets go of the files of the releases `newest`, downloaded ahead, took
    /// the place of, but for what a rollout or a sandbox may still ask for
    /// ([`kept_of`]). Not while a rollout is under way, nor on a record that
    /// could not be read. The workspace is read now: one started since the
    /// download began may not be in the book yet. The book is held until the
    /// files are gone, so none is planned between the two.
    async fn drop_superseded(&self, newest: &Release) {
        let Some(ws) = self.workspace().await else { return };
        if ws.fleet.as_ref().is_some_and(|f| matches!(f.state, RolloutState::Rolling | RolloutState::Paused)) {
            return;
        }
        let book = self.lock();
        self.releases.drop_superseded(&newest.manifest.version, &kept_of(&book, ws.fleet.as_ref(), newest));
    }

    /// The free bytes on the hub's disk, if they can be told.
    fn free_bytes(&self) -> Option<u64> {
        #[cfg(test)]
        if let Some(free) = *self.free.lock().unwrap() {
            return Some(free);
        }
        crate::places::free_bytes(&self.data)
    }

    /// One step of the rollout `ws` holds (`rollout`).
    async fn step_rollout(self: &Arc<Self>, ws: &Workspace, rollout: FleetRollout) {
        // A cancelled rollout is stepped too: nothing is sent, but what was
        // under way is called off and settled. Not stepped on a record it
        // could not read.
        let Some(views) = self.views().await else { return };
        let local = ws.local_node.as_ref().map(|n| n.to_string());
        let now = crate::now_ms();
        // The release first, so what it asks of each node is known before
        // one is told, and nothing is told while it cannot be had.
        let sending = matches!(rollout.state, RolloutState::Rolling | RolloutState::Done);
        // The build the machines are ordered: the target's, or the node
        // build a hub-only target names.
        let mut release = None;
        if sending && now >= self.lock().hold_until {
            match self.target_release(&rollout).await {
                Ok((_, node)) => release = Some(node),
                Err(err) => {
                    eprintln!("pill-hub: the release of {} could not be had: {err}", rollout.target_version);
                    self.back_off(now);
                }
            }
        }
        let decided = {
            let mut book = self.lock();
            let before = book.clone();
            let hub = HubSide { running: &self.releases.running, desktop_managed: self.desktop_managed, no_watchdog: !crate::phase::supervised() };
            let decided = step(&mut book, &rollout, &views, local.as_deref(), &hub, now, self.timeouts);
            // What a node said in its own words of a failure, for the log.
            for (id, entry) in &book.nodes {
                let was = before.nodes.get(id).map(|e| e.state);
                if was != Some(entry.state) && matches!(entry.state, NodeUpdateState::Failed | NodeUpdateState::RolledBack) {
                    let view = views.iter().find(|v| &v.id == id);
                    let said = view.and_then(|v| v.outcome.as_ref().and_then(|o| o.error.clone()).or_else(|| v.report.as_ref().and_then(|r| r.error.clone())));
                    eprintln!("pill-hub: node {id}'s update to {} {:?} ({:?}): {}", book.target, entry.state, entry.code, said.as_deref().unwrap_or("nothing said"));
                }
            }
            // A failed download of the hub's own update, to be tried again.
            if hub_retry_pending(&book.hub) && !hub_retry_pending(&before.hub) {
                let wait = hub_fetch_backoff_ms(book.hub_retries).saturating_sub(now - book.hub.at).max(0);
                eprintln!("pill-hub: the hub's own update to {} could not be downloaded: tried again in {}s (try {} of {HUB_FETCH_RETRIES})", book.target, wait / 1_000, book.hub_retries);
            }
            for id in &decided.revoked {
                let was = before.nodes.get(id).map_or_else(|| "unknown".to_owned(), |e| format!("{:?}", e.state));
                eprintln!("pill-hub: node {id}'s update to {} skipped: it left the record (revoked or removed) while {was}", book.target);
            }
            if *book != before {
                self.keep_book(&mut book);
            }
            decided
        };
        // Told before a release file is fetched for a machine, which may take
        // minutes: the rollout is seen to have begun, and which machine it is at.
        if let Some(progress) = decided.progress.clone() {
            let changed = self.last_progress.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref() != Some(&progress);
            let differs = rollout.state != progress.state || rollout.wave != progress.wave || rollout.halted != progress.halted || rollout.halted_code != progress.halted_code || rollout.counts != progress.counts;
            if changed && differs {
                if let Some(record) = self.record.get() {
                    let key = format!("fleet-progress:{}:{}", progress.target_version, now);
                    if record.hub(key, Command::HubFleetProgress(progress.clone())).await.is_ok() {
                        *self.last_progress.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(progress);
                    }
                }
            }
        }
        if !decided.orders.is_empty() {
            match release.as_ref() {
                Some(release) => {
                    let mut fetched = true;
                    let mut went_out: Vec<(&str, &str)> = Vec::new();
                    for (node, id) in &decided.orders {
                        let view = views.iter().find(|v| &v.id == node);
                        let order = match self.order_for(release, id, view) {
                            Ok(order) => order,
                            Err(err) => {
                                eprintln!("pill-hub: node {node}: {err}");
                                self.set(node, NodeUpdateState::Skipped, Some(FailureCode::NoArtifact));
                                continue;
                            }
                        };
                        // The hub holds the file before a node is told to fetch it,
                        // and says how its own fetch goes as that machine's.
                        let said = |progress: UpdateProgress| self.fetching_for(node, id, progress);
                        if let Err(err) = self.releases.artifact_saying(release, &order.artifact, &said).await {
                            eprintln!("pill-hub: {err}");
                            self.set(node, NodeUpdateState::Waiting, None);
                            fetched = false;
                            continue;
                        }
                        let sent = self.nodes().is_some_and(|nodes| NodeId::parse(node).is_ok_and(|n| nodes.order_update(&n, order)));
                        if sent {
                            // Told: at once, though the files of the machines after it are still to come.
                            self.fetched_for(node, id);
                            went_out.push((node, id));
                        } else {
                            self.set(node, NodeUpdateState::QueuedOffline, None);
                        }
                    }
                    self.sent(&went_out);
                    if fetched {
                        self.had_release();
                    } else {
                        self.back_off(now);
                    }
                }
                None => {
                    for (node, _) in &decided.orders {
                        self.set(node, NodeUpdateState::Waiting, None);
                    }
                }
            }
        }
        for (node, id) in &decided.cancels {
            let sent = self.nodes().is_some_and(|nodes| NodeId::parse(node).is_ok_and(|n| nodes.send_update_cancel(&n, id)));
            if sent {
                eprintln!("pill-hub: node {node}: its update {id} was called off with the rollout");
            } else {
                // Gone meanwhile: told again on its next connection.
                let mut book = self.lock();
                if let Some(entry) = book.nodes.get_mut(node) {
                    entry.cancel_sent = None;
                    entry.cancel_sent_at = None;
                }
                self.keep_book(&mut book);
            }
        }
        // Settled: a node-only catch-up offered is looked at again now, so it
        // is no longer offered once the machines run it. Beside the rollout,
        // never in its way; never by a hub that does not look by itself.
        if rollout.state == RolloutState::Rolling && decided.progress.as_ref().is_some_and(|p| p.state == RolloutState::Done) && !self.checks_off() && self.look_after_done(rollout.started_at) {
            let fleet = self.clone();
            tokio::spawn(async move { fleet.check().await });
        }
        if decided.hub_due {
            let fleet = self.clone();
            let rollout = rollout.clone();
            tokio::spawn(async move {
                if let Err((code, err)) = fleet.update_hub(&rollout).await {
                    eprintln!("pill-hub: the hub's own update did not start ({code:?}): {err}");
                    // Only into the book of this rollout: one started again
                    // meanwhile gives the hub its own turn.
                    let mut book = fleet.lock();
                    if record_hub_failure(&mut book, &rollout, code, crate::now_ms()) {
                        fleet.keep_book(&mut book);
                    } else {
                        eprintln!("pill-hub: that failure was of {} started at {}, no longer the rollout under way: the book is left as it is", rollout.target_version, rollout.started_at);
                    }
                }
            });
        }
    }

    /// The hub fetches the file `node`'s order (`id`) names, before the node
    /// is told: where that has come, as the node's own progress. Its first
    /// word to the node is still to come (`moved_at` stays none), and the book
    /// is not written for a download's bytes alone.
    fn fetching_for(&self, node: &str, id: &str, progress: UpdateProgress) {
        let mut book = self.lock();
        let Some(entry) = book.nodes.get_mut(node).filter(|e| e.state == NodeUpdateState::Staging && e.moved_at.is_none() && e.ordered.as_ref().is_some_and(|(_, order)| order == id)) else { return };
        let counter_alone = only_counter_moved(entry.progress.as_ref(), Some(&progress));
        entry.progress = Some(progress);
        entry.at = crate::now_ms();
        if !counter_alone {
            self.keep_book(&mut book);
        }
    }

    /// The file `node`'s order (`id`) names is there, and the node told of it:
    /// the rest is the node's to say. In memory alone: [`Fleet::sent`] writes
    /// the book once for them all.
    fn fetched_for(&self, node: &str, id: &str) {
        let mut book = self.lock();
        if let Some(entry) = book.nodes.get_mut(node).filter(|e| e.state == NodeUpdateState::Staging && e.moved_at.is_none() && e.ordered.as_ref().is_some_and(|(_, order)| order == id)) {
            entry.progress = None;
        }
    }

    /// The orders (node, order id) went out now: each one's ack timeout
    /// counts from here, not from the step that decided it (the hub may
    /// have fetched the release file first). The book is written once.
    fn sent(&self, went_out: &[(&str, &str)]) {
        if went_out.is_empty() {
            return;
        }
        let now = crate::now_ms();
        let mut book = self.lock();
        let mut changed = false;
        for (node, id) in went_out {
            let Some(entry) = book.nodes.get_mut(*node).filter(|e| e.state == NodeUpdateState::Staging && e.moved_at.is_none()) else { continue };
            if let Some((at, _)) = entry.ordered.as_mut().filter(|(_, order)| order.as_str() == *id) {
                *at = now;
                // What the hub fetched for it is there: the rest is the node's to say.
                entry.progress = None;
                changed = true;
            }
        }
        if changed {
            self.keep_book(&mut book);
        }
    }

    fn set(&self, node: &str, state: NodeUpdateState, code: Option<FailureCode>) {
        let mut book = self.lock();
        if let Some(entry) = book.nodes.get_mut(node) {
            entry.state = state;
            entry.code = code;
            entry.at = crate::now_ms();
            if state != NodeUpdateState::Staging {
                entry.tried = state == NodeUpdateState::Failed && entry.tried;
                entry.ordered = None;
                entry.progress = None;
            }
        }
        self.keep_book(&mut book);
    }

    /// The order for one node: the signed manifest and where on the hub to
    /// fetch the file for its system.
    fn order_for(&self, release: &Release, id: &str, view: Option<&NodeView>) -> Result<UpdateOrder, String> {
        let (os, arch) = view.map(|v| (v.os.as_str(), v.arch.as_str())).unwrap_or(("linux", "x86_64"));
        let artifact = release.manifest.artifact(os, arch, "cli").ok_or(format!("v{} has no file for {os} {arch}", release.manifest.version))?;
        Ok(UpdateOrder {
            id: id.to_owned(),
            version: release.manifest.version.clone(),
            manifest: String::from_utf8_lossy(&release.bytes).into_owned(),
            signatures: release.signatures.clone(),
            artifact: artifact.name.clone(),
            artifact_url: format!("/fleet/artifact/{}", artifact.name),
            allow_downgrade: false,
        })
    }

    /// The hub swaps its own binaries when its turn comes: the desktop app
    /// does not run it, and `pill-watchdog` does.
    fn swaps_self(&self) -> bool {
        #[cfg(test)]
        if self.swaps.load(Ordering::Relaxed) {
            return true;
        }
        !self.desktop_managed && crate::phase::supervised()
    }

    /// The hub's own update, as one unit with the node on its machine:
    /// its file fetched (once) and checked, unpacked beside the running
    /// binaries, the new hub's self-check run, and the swap asked of
    /// `pill-watchdog` by stopping with [`EXIT_SWAP`].
    pub async fn update_hub(&self, rollout: &FleetRollout) -> Result<(), HubFailure> {
        let target = rollout.target_version.trim_start_matches('v');
        // The desktop app updates its own hub, signed as one with it: the
        // hub never swaps files the app holds.
        if self.desktop_managed {
            return Err((FailureCode::DesktopManaged, "this hub runs inside the desktop app, which updates it".into()));
        }
        if !crate::phase::supervised() {
            return Err((FailureCode::NoWatchdog, "the hub updates itself only when pill-watchdog runs it (`pill-watchdog -- pill-hub run`)".into()));
        }
        // Never a downgrade: a hub moves back only when the member does it.
        if let (Some(to), Some(from)) = (parsed(target), parsed(&self.releases.running)) {
            if to < from {
                return Err((FailureCode::Incompatible, format!("{target} is older than the hub's {}", self.releases.running)));
            }
        }
        self.one_hub_update(self.stage_and_swap(rollout)).await
    }

    /// `work` run while no other update of the hub's own runs
    /// ([`Fleet::updating_hub`]).
    async fn one_hub_update<T>(&self, work: impl std::future::Future<Output = T>) -> T {
        let _updating = self.updating_hub.lock().await;
        work.await
    }

    /// The part of [`Fleet::update_hub`] one at a time: a look that the
    /// rollout is still its own, then the fetch, stage, self-check and
    /// swap.
    async fn stage_and_swap(&self, rollout: &FleetRollout) -> Result<(), HubFailure> {
        let target = rollout.target_version.trim_start_matches('v');
        // Waited behind another of its updates: a rollout called off or
        // replaced meanwhile is never fetched or staged for, and nothing
        // of another's staging is removed.
        let now_rollout = self.workspace().await.and_then(|ws| ws.fleet);
        let stopped = {
            let mut book = self.lock();
            let was = book.hub.clone();
            let why = stop_before_staging(&mut book, now_rollout.as_ref(), rollout, crate::now_ms());
            if book.hub != was {
                self.keep_book(&mut book);
            }
            why
        };
        if let Some(why) = stopped {
            eprintln!("pill-hub: the hub's own update to {target} was not staged: {}", why.reason());
            return Ok(());
        }
        self.hub_progress(rollout, UpdateProgress::at(UpdateStage::FetchingManifest));
        let (release, _) = self.target_release(rollout).await.map_err(|err| (FailureCode::ReleaseUnavailable, err))?;
        let (os, arch) = (pill_release::manifest::this_os(), pill_release::manifest::this_arch());
        let artifact = release.manifest.artifact(os, arch, "cli").ok_or((FailureCode::NoArtifact, format!("v{target} has no file for {os} {arch}")))?.clone();
        // Its bytes as they come, then their check: said only when it is
        // fetched now, not when the hub holds it already (a node of this
        // system took it first).
        let said = |progress: UpdateProgress| self.hub_progress(rollout, progress);
        // `fetch_failed` (tried again by the rollout) only when no answer
        // came; bytes that did not check are `verify_failed`, never tried
        // again.
        let file = self.releases.artifact_coded(&release, &artifact.name, &said).await?;
        // The folder the watchdog swaps (`PILL_HUB_INSTALL_DIR`, which it
        // sets), else the one this program is in. Not `PILL_HUB_INSTALL`:
        // that is the install command handed to other machines.
        let install = match std::env::var(INSTALL_DIR_ENV).ok().filter(|v| !v.trim().is_empty()) {
            Some(dir) => PathBuf::from(dir),
            None => {
                let exe = std::env::current_exe().map_err(|err| (FailureCode::Unsupported, err.to_string()))?;
                exe.parent().ok_or((FailureCode::Unsupported, "the hub's folder".to_owned()))?.to_path_buf()
            }
        };
        // Inside a desktop app's bundle, the app updates itself.
        if install.components().any(|c| c.as_os_str().to_str().is_some_and(|c| c.ends_with(".app"))) {
            return Err((FailureCode::DesktopManaged, "this hub runs inside the desktop app, which updates itself".into()));
        }
        self.hub_progress(rollout, UpdateProgress::at(UpdateStage::Unpacking));
        // This machine's node is left running only for a release that is
        // the hub's alone and asks nothing of it; with no word of the
        // machines, it is stopped as before. Settled once, before anything
        // is unpacked: the app that node runs in is taken out of the release,
        // checked and asked for ([`swap_request`]) only when it is stopped.
        let local = self
            .workspace()
            .await
            .and_then(|ws| ws.local_node)
            .map(|n| n.to_string());
        let hub_only = match self.views().await {
            Some(views) => swap_keeps_local_node(
                &release.manifest,
                &self.releases.running,
                &views,
                local.as_deref(),
            ),
            None => false,
        };
        let node_app = crate::node_app::to_update(
            self.local_program.get().map(PathBuf::as_path),
            hub_only,
            crate::phase::watchdog_swaps_node_app(),
        )
        .map_err(|why| {
            (
                FailureCode::SwapFailed,
                format!("the node's app cannot be updated with the hub: {why}"),
            )
        })?;
        let staged = stage(&file, &install, &release.manifest.version, node_app.is_some()).await.map_err(|err| (FailureCode::SwapFailed, err))?;
        self.hub_progress(rollout, UpdateProgress::at(UpdateStage::Verifying));
        self_check(&staged, &release.manifest.version, &self.data).await?;
        if let Some(app) = &node_app {
            node_app_fits(
                crate::node_app::codesign(),
                &staged,
                app,
                &release.manifest.version,
            )
            .await?;
        }
        // Called off, or replaced by another start, while it staged:
        // nothing is asked of the watchdog. The look and `swapping` are one
        // hold of the book, so a tick replanning it between the two never
        // has `swapping` written into the new rollout's book.
        // Its databases copied ahead while it is still up, on a disk
        // with no copy-on-write clones, so the watchdog's snapshot while
        // no hub runs is a moment's work.
        let warm = self.warm_snapshot(rollout, &release.manifest.version).await;
        let now_rollout = self.workspace().await.and_then(|ws| ws.fleet);
        let stopped = {
            let mut book = self.lock();
            let was = book.hub.clone();
            let why = stop_before_swap(&mut book, now_rollout.as_ref(), rollout, crate::now_ms());
            if book.hub != was {
                self.keep_book(&mut book);
            }
            why
        };
        if let Some(why) = stopped {
            // Its warm snapshot let go and deleted.
            drop(warm);
            // Its own staging: no other update of the hub's runs while
            // this one holds `updating_hub`.
            let _ = tokio::fs::remove_dir_all(install.join(format!(".staging-{}", release.manifest.version))).await;
            eprintln!("pill-hub: the hub's own update to {target} stopped before its swap: {}", why.reason());
            return Ok(());
        }
        let mut request = swap_request(
            &release.manifest.version,
            &self.releases.running,
            &staged,
            &install,
            node_app.as_deref(),
        );
        if let Some(warm) = &warm {
            request["warm_snapshot"] = json!(warm.dir());
        }
        let dir = self.data.join("upgrade");
        std::fs::create_dir_all(&dir).map_err(|err| (FailureCode::SwapFailed, err.to_string()))?;
        pill_release::trust::write_atomic(&dir.join("request.json"), request.to_string().as_bytes()).map_err(|e| (FailureCode::SwapFailed, e.to_string()))?;
        // Held until the hub exits for the swap ([`Fleet::take_warm_pins`]).
        *self.warm_pins.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = warm;
        self.swap.send_replace(Some(SwapTarget { version: release.manifest.version.clone(), hub_only }));
        Ok(())
    }

    /// The warm snapshot of the swap asked, if one was made: taken by
    /// `pill-hub run` before it drains, held through the drain, and
    /// forgotten as it exits for the swap ([`WarmSnapshotPins`]).
    pub fn take_warm_pins(&self) -> Option<WarmSnapshotPins> {
        self.warm_pins.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take()
    }

    /// Whether the hub's own update for `rollout` was called off or
    /// replaced: its warm snapshot is let go.
    async fn hub_update_stopped(&self, rollout: &FleetRollout) -> bool {
        let now = self.workspace().await.and_then(|ws| ws.fleet);
        swap_stop(&self.lock(), now.as_ref(), rollout).is_some()
    }

    /// The hub's databases copied ahead of its swap to `version`, while it
    /// is still up ([`pin_warm_snapshot`]), into
    /// `<data>/backups/.pre-<version>.warm` for the watchdog to rename into
    /// place. None where the disk makes copy-on-write clones (the watchdog
    /// clones them in a moment), where no database is big enough to be
    /// worth it ([`WARM_SNAPSHOT_MIN_BYTES`]), when the update is called
    /// off meanwhile, or on any trouble: the watchdog then copies them as
    /// before. Old backups make way for it first ([`plan_warm`]), never for an
    /// update called off ([`Fleet::ahead_of_swap`]). Its progress keeps the
    /// hub's part from timing out.
    async fn warm_snapshot(&self, rollout: &FleetRollout, version: &str) -> Option<WarmSnapshotPins> {
        // One of an update before, never asked: let go first.
        drop(self.take_warm_pins());
        // A watchdog too old to take it would only copy every database
        // again, the hub down: none is made.
        if !crate::phase::watchdog_supports_warm_snapshot() {
            eprintln!("pill-hub: the watchdog does not take a warm snapshot ({} has no {}); none is made", pill_watchdog::WATCHDOG_FEATURES_ENV, pill_watchdog::FEATURE_WARM_SNAPSHOT);
            return None;
        }
        let data = self.data.clone();
        let version = version.trim_start_matches('v').to_owned();
        let planned = {
            let version = version.clone();
            self.ahead_of_swap(rollout, WARM_PROGRESS_EVERY, move |called_off| -> Option<(PathBuf, Vec<(PathBuf, u64)>)> {
                if pill_watchdog::reflink_supported(&data) {
                    eprintln!("pill-hub: the databases' disk makes copy-on-write clones; no warm snapshot is needed");
                    return None;
                }
                plan_warm(&data, &version, warm_snapshot_min_bytes(), &crate::places::free_bytes, called_off, &|data, want| pill_watchdog::make_room_for_warm(data, want, called_off))
            })
            .await
        };
        let (dir, files) = planned?;
        let began = std::time::Instant::now();
        let total: u64 = files.iter().map(|(_, len)| len).sum();
        let done = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let live: Vec<PathBuf> = files.iter().map(|(src, _)| live_dir(src).to_path_buf()).collect();
        let fail = |why: String| {
            eprintln!("pill-hub: no warm snapshot: {why}");
            remove_warm_dir(&dir, &live);
            None
        };
        // First pass: each copied whole, the hub up, nothing held.
        for (src, _) in &files {
            if self.hub_update_stopped(rollout).await {
                return fail("the update was called off".into());
            }
            let Some(name) = src.file_name() else { continue };
            let (from, to, counter) = (src.clone(), dir.join(name), done.clone());
            let mut copy = tokio::task::spawn_blocking(move || warm_copy(&from, &to, &counter));
            let mut every = tokio::time::interval(WARM_PROGRESS_EVERY);
            loop {
                tokio::select! {
                    copied = &mut copy => match copied {
                        Ok(Ok(())) => break,
                        Ok(Err(err)) => return fail(format!("{}: {err}", src.display())),
                        Err(err) => return fail(err.to_string()),
                    },
                    _ = every.tick() => {
                        let progress = UpdateProgress { stage: Some(UpdateStage::Verifying), bytes_done: Some(done.load(Ordering::Relaxed)), bytes_total: Some(total), active_turns: None };
                        self.hub_progress(rollout, progress);
                    }
                }
            }
        }
        if self.hub_update_stopped(rollout).await {
            return fail("the update was called off".into());
        }
        let copied_ms = began.elapsed().as_millis();
        // Second pass: pinned and patched, the hub still up.
        let paths = pin_order(&files);
        let (pin_dir, pin_version) = (dir.clone(), version.clone());
        let pinned = tokio::task::spawn_blocking(move || pin_warm_snapshot(&pin_dir, &pin_version, &paths)).await;
        match pinned {
            Ok(Ok(pins)) => {
                eprintln!(
                    "pill-hub: warm snapshot for {version}: {} databases, {total} bytes, copied in {copied_ms} ms, pinned {} of them in {} ms more",
                    files.len(),
                    pins.pinned(),
                    began.elapsed().as_millis().saturating_sub(copied_ms)
                );
                Some(pins)
            }
            Ok(Err(err)) => fail(err.to_string()),
            Err(err) => fail(err.to_string()),
        }
    }

    /// Runs `work`, which may wait for a prune of the watchdog's and delete
    /// old backups, for the hub's own update for `rollout`, on a thread that
    /// may block. Never begun once that update was called off or replaced
    /// (None); called off meanwhile, `work` is told so by what it is handed.
    /// Looked at `every` so often, and the hub's part kept from timing out as
    /// long as it is not.
    async fn ahead_of_swap<T: Send + 'static>(&self, rollout: &FleetRollout, every: Duration, work: impl FnOnce(&dyn Fn() -> bool) -> Option<T> + Send + 'static) -> Option<T> {
        if self.hub_update_stopped(rollout).await {
            return None;
        }
        self.hub_progress(rollout, UpdateProgress::at(UpdateStage::Verifying));
        let called_off = Arc::new(AtomicBool::new(false));
        let mut work = {
            let called_off = called_off.clone();
            tokio::task::spawn_blocking(move || work(&|| called_off.load(Ordering::Relaxed)))
        };
        let mut every = tokio::time::interval(every);
        loop {
            tokio::select! {
                done = &mut work => return done.ok().flatten(),
                _ = every.tick() => {
                    if self.hub_update_stopped(rollout).await {
                        called_off.store(true, Ordering::Relaxed);
                    } else {
                        put_off_hub_deadline(&mut self.lock(), rollout, crate::now_ms());
                    }
                }
            }
        }
    }

    /// Where the hub's own update for `rollout` is: kept, and its deadline
    /// put off, only while its part is under way in that rollout's book. The
    /// book is written when the stage moves, not for each word of a download.
    fn hub_progress(&self, rollout: &FleetRollout, progress: UpdateProgress) {
        let mut book = self.lock();
        if !set_hub_progress(&mut book, rollout, progress, crate::now_ms()) {
            return;
        }
        self.keep_book(&mut book);
    }

    /// At start: what became of the hub's own last update, said by the
    /// watchdog (`<data>/upgrade/last.json`: `from`, `to`, `result` of
    /// `done`, `rolled_back` or `refused`, `reason`, `at`). A swap the
    /// watchdog refused, or one of another version, fails the hub's part;
    /// one it rolled back is rolled back, even when the new hub had marked
    /// itself done before it died, with why where that can be shown
    /// ([`HubEntry::detail`]). Either halts the rollout until the
    /// member resumes it. A stage cut short by the restart is begun again.
    pub fn settle_hub(&self) {
        // A warm snapshot left by an update cut short, or by a swap a
        // watchdog too old to take it made: deleted, off the start's path.
        // Only the very folders there by now: it may wait for a prune of the
        // watchdog's, and an update begun meanwhile makes one of its own.
        let (data, stale) = (self.data.clone(), pill_watchdog::stale_warm(&self.data));
        std::thread::spawn(move || pill_watchdog::clean_these_warm(&data, &stale));
        let mut book = self.lock();
        if book.target.is_empty() {
            return;
        }
        match book.hub.state {
            // Asked of the watchdog, or marked done by the new hub before
            // the watchdog had its last word.
            NodeUpdateState::Swapping | NodeUpdateState::Done if book.hub.at > 0 => {}
            NodeUpdateState::Staging | NodeUpdateState::Draining => {
                book.hub = HubEntry::default();
                self.keep_book(&mut book);
                return;
            }
            _ => return,
        }
        let path = self.data.join("upgrade").join("last.json");
        let Some(last) = std::fs::read(&path).ok().and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok()) else {
            // Nothing said yet: the hub's deadline settles it.
            return;
        };
        // Only what the watchdog said of this swap: words from before it
        // was asked for are of another.
        let said_at = last["at"].as_i64().or_else(|| {
            let modified = std::fs::metadata(&path).and_then(|m| m.modified()).ok()?;
            Some(modified.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis() as i64)
        });
        if said_at.is_none_or(|at| at < book.hub.at - 1_000) {
            return;
        }
        let (to, result) = (last["to"].as_str().unwrap_or_default(), last["result"].as_str().unwrap_or_default());
        if book.hub.state == NodeUpdateState::Done && result == "done" {
            return;
        }
        eprintln!("pill-hub: the watchdog said of the hub's update to {to}: {result}: {}", last["reason"].as_str().unwrap_or("no reason given"));
        let now = crate::now_ms();
        book.hub = if !same_version(to, &book.target) {
            HubEntry { state: NodeUpdateState::Failed, code: Some(FailureCode::SwapFailed), at: now, halted: false, progress: None, detail: None }
        } else {
            match result {
                "done" => HubEntry { state: NodeUpdateState::Done, code: None, at: now, halted: false, progress: None, detail: None },
                "rolled_back" => HubEntry { state: NodeUpdateState::RolledBack, code: Some(FailureCode::StartFailed), at: now, halted: false, progress: None, detail: pill_watchdog::why_and_left(pill_watchdog::rollback_detail(&last), &last, &self.data) },
                _ => HubEntry { state: NodeUpdateState::Failed, code: Some(FailureCode::SwapFailed), at: now, halted: false, progress: None, detail: None },
            }
        };
        self.keep_book(&mut book);
    }

    /// Looks for a release, and tells the record what it found. One look
    /// at a time ([`Fleet::checking`]): one asked for while another is under
    /// way waits for it, then looks itself.
    pub async fn check(&self) {
        let _one = self.checking.lock().await;
        self.look().await;
    }

    /// The periodic look, when it is due ([`Fleet::check_due`]): asked
    /// once it holds [`Fleet::checking`], so a look just made by another
    /// (`fleet.check`, a switch of tracks) is not made twice.
    async fn check_if_due(&self) {
        let _one = self.checking.lock().await;
        if self.check_due(tokio::time::Instant::now()) {
            self.look().await;
        }
    }

    /// A look asked for now (`fleet.check`): single-flight and debounced.
    /// One asked for while another is under way answers what that one found
    /// (it never fetches again); one asked for within [`CHECK_DEBOUNCE_MS`]
    /// of the last look on the same channel that got an answer answers that
    /// look (a failed one is tried again). Answers how the check stands
    /// after it, with `looked` true when this call fetched.
    ///
    /// The look runs as a task of its own: a caller that stops waiting (a
    /// tool call stopped, a line closed) never cuts it between keeping what
    /// it found (manifest, trust state) and telling the record and
    /// `last-check.json`.
    pub async fn check_now(self: &Arc<Self>) -> Value {
        let fleet = self.clone();
        let task = tokio::spawn(async move {
            let looked = match fleet.checking.try_lock() {
                Ok(_one) => {
                    let channel = fleet.release_channel().await;
                    let recent = fleet.looked_at().is_some_and(|l| l.ok && l.channel == channel && l.at.elapsed() < Duration::from_millis(CHECK_DEBOUNCE_MS));
                    !recent && fleet.look().await
                }
                // A look under way: its answer is this one's.
                Err(_) => {
                    drop(fleet.checking.lock().await);
                    false
                }
            };
            let mut state = fleet.check_state().await;
            state["looked"] = json!(looked);
            state
        });
        match task.await {
            Ok(state) => state,
            Err(err) => {
                eprintln!("pill-hub: a look for a release asked for did not end: {err}");
                let mut state = self.check_state().await;
                state["looked"] = json!(false);
                state
            }
        }
    }

    /// How the check stands: the version run, the channel followed, the
    /// verified newer release (if any), when the hub last looked and
    /// whether that look failed (a code, never what was said).
    pub async fn check_state(&self) -> Value {
        let ws = self.workspace().await;
        let (checked_at, check_code) = self.last_look();
        json!({
            "running": self.releases.running,
            "channel": ws.as_ref().map(|w| w.release_channel.clone()).unwrap_or_else(|| pill_proto::fleet::DEFAULT_CHANNEL.into()),
            "available": ws.as_ref().and_then(|w| w.update_available.clone()),
            "checked_at": checked_at,
            "check_code": check_code,
        })
    }

    /// When the hub last looked for a release, and the code of its failure
    /// if it failed (never what was said).
    fn last_look(&self) -> (Option<Millis>, Option<FailureCode>) {
        self.releases.last_check().map(|(at, err)| (Some(at), err.map(|_| FailureCode::ReleaseUnavailable))).unwrap_or((None, None))
    }

    /// The last look: when, on which channel, and whether it got an answer.
    fn looked_at(&self) -> Option<Look> {
        self.looked.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    /// How often this hub looks on `channel` by itself ([`check_every_ms_for`]).
    fn check_every(&self, channel: &str) -> u64 {
        check_every_ms_for(channel, self.release_check_override())
    }

    /// The hub never looks by itself (`Some(0)`: `Config::at`'s default, or
    /// `PILL_HUB_RELEASE_CHECK_MS=0`). A look asked for (`fleet.check`) still
    /// runs.
    fn checks_off(&self) -> bool {
        self.release_check_override() == Some(0)
    }

    /// Whether the periodic look is due: never before a workspace is seen;
    /// at once when the hub has not looked yet, or the workspace follows
    /// another channel than the one last looked on (a switch of tracks the
    /// hub was not told of); else once the interval of the channel followed
    /// ([`Fleet::check_every`]) has passed since the last look, or sooner
    /// when that look failed ([`check_retry_ms_for`]). Told from the channel
    /// last seen ([`Fleet::channel_seen`]): it reads nothing.
    fn check_due(&self, now: tokio::time::Instant) -> bool {
        let Some(channel) = self.channel_seen.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone() else { return false };
        let Some(last) = self.looked_at() else { return true };
        if channel != last.channel {
            return true;
        }
        let every = self.check_every(&channel);
        let wait = if last.ok { every } else { check_retry_ms_for(last.failures, every) };
        now.saturating_duration_since(last.at).as_millis() as u64 >= wait
    }

    /// One look, under [`Fleet::checking`]. Answers whether it looked (not
    /// when there is no workspace yet).
    ///
    /// A release newer than the hub is offered as an update of the hub (and
    /// of the machines, as [`update_scope`] says). With none, the newest
    /// release's node build (`node_version`) is offered to the machines
    /// alone ([`node_catch_up`]) while a connected one is behind it.
    async fn look(&self) -> bool {
        let Some(ws) = self.workspace().await else { return false };
        let channel = ws.release_channel.clone();
        let found = self.releases.check_latest(&channel).await;
        let look = Look::after(self.looked_at().as_ref(), tokio::time::Instant::now(), channel.clone(), found.is_ok());
        let local = ws.local_node.as_ref().map(|n| n.to_string());
        let available = match &found {
            Ok(latest) if self.releases.newer_than_running(&latest.manifest.version) => {
                let views = self.views().await;
                let node = self.releases.resolve_node_release(latest, &channel).await;
                let (interrupts_threads, updates_nodes) = match views.as_deref() {
                    Some(views) => {
                        let scope = update_scope(&latest.manifest, node.as_ref().map(|n| &n.manifest), &self.releases.running, &channel, views, local.as_deref(), self.swaps_self());
                        (scope.interrupts_threads, scope.updates_nodes)
                    }
                    None => (true, true),
                };
                Some(UpdateAvailable {
                    version: latest.manifest.version.clone(),
                    manifest_seq: latest.manifest.manifest_seq,
                    published_at: latest.manifest.published_at,
                    notes: latest.manifest.notes.clone(),
                    checked_at: crate::now_ms(),
                    interrupts_threads,
                    updates_nodes,
                    updates_hub: true,
                })
            }
            // The hub runs it (never an older release the channel names
            // now: a start of that is refused).
            Ok(latest) if same_version(&latest.manifest.version, &self.releases.running) => match self.node_build_of(latest, &channel).await {
                // Read only when there is a node build to offer: a look that
                // finds none reads no machine.
                Some(node) => {
                    let views = self.views().await;
                    catch_up_available(&latest.manifest, &node.manifest, &self.releases.running, &channel, views.as_deref(), ws.update_available.as_ref(), local.as_deref(), crate::now_ms())
                }
                None => None,
            },
            Ok(_) => None,
            Err(err) => {
                eprintln!("pill-hub: looking for a release: {err}");
                *self.looked.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(look);
                return true;
            }
        };
        if let Some(record) = self.record.get() {
            // Said with the channel it looked on: the record skips it if the
            // workspace switched tracks meanwhile.
            let checked = UpdateChecked { available, running: self.releases.running.clone(), channel: Some(ws.release_channel.clone()) };
            let offered = checked.available.is_some();
            match record.hub(format!("update-checked:{}", crate::now_ms()), Command::HubUpdateChecked(checked)).await {
                Ok(done) => {
                    if let pill_proto::Output::Skipped { reason } = &done.output {
                        if reason != "nothing new" {
                            eprintln!("pill-hub: the {} release found was not taken: {reason}", ws.release_channel);
                        }
                    }
                    // An update offered: auto-update looks at it now, not
                    // at the next tick.
                    if offered && !ws.auto_update.is_off() {
                        self.wake();
                    }
                }
                // The manifest is kept and the trust state moved on, so
                // say so: the record hears of it again at the next look.
                Err(err) => eprintln!("pill-hub: the {} release found was not told to the record: {err}", ws.release_channel),
            }
        }
        *self.looked.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(look);
        true
    }

    /// The node build `latest` (the newest release of `channel`, which this
    /// hub runs or is past) names: `latest` itself when it names itself,
    /// else had and verified ([`Releases::node_release`]). None when it
    /// names none, one newer than itself, or one that cannot be had.
    async fn node_build_of(&self, latest: &Release, channel: &str) -> Option<Release> {
        let named = &latest.manifest.node_version;
        if named.is_empty() || !at_or_past(&latest.manifest.version, named) {
            return None;
        }
        // Its machines take it itself, as a rollout of it orders them: not
        // once it expired, which a machine refuses.
        if !latest.manifest.names_older_node_build() {
            return fresh(&latest.manifest).then(|| latest.clone());
        }
        match self.releases.named_node_release(&latest.manifest, channel).await {
            Ok(node) => Some(node),
            Err(err) => {
                eprintln!("pill-hub: the node build v{named} that v{} names could not be had: {err}", latest.manifest.version);
                None
            }
        }
    }

    /// The node build the newest release of `channel` held names, held now:
    /// never fetched ([`Fleet::node_build_of`] without the fetch).
    fn held_node_build(&self, channel: &str) -> Option<(Release, Release)> {
        self.held_node_build_of(self.releases.held_latest(channel)?, channel)
    }

    /// The node build `latest` names, never fetched: `latest` itself unless
    /// it is a hub-only release naming an older one, which must be held or
    /// kept on the hub's disk ([`Releases::stored_release`]) and not
    /// expired. None when it names none, or one newer than itself.
    fn held_node_build_of(&self, latest: Release, channel: &str) -> Option<(Release, Release)> {
        let named = latest.manifest.node_version.clone();
        if named.is_empty() || !at_or_past(&latest.manifest.version, &named) {
            return None;
        }
        let node = if !latest.manifest.names_older_node_build() {
            if !fresh(&latest.manifest) {
                return None;
            }
            latest.clone()
        } else {
            // One expired since it was had is offered no more: a start of it
            // would be refused.
            let now = (crate::now_ms() / 1000) as u64;
            self.releases.stored_release(&named, channel).filter(|node| now < node.manifest.expires_at)?
        };
        Some((latest, node))
    }

    /// The channel the workspace follows: `stable` until there is one.
    pub async fn release_channel(&self) -> String {
        self.workspace().await.map(|ws| ws.release_channel).unwrap_or_else(|| pill_proto::fleet::DEFAULT_CHANNEL.into())
    }

    /// What `/whats-new.json` answers: the What's New of the channel the
    /// workspace follows, the app's (`app`) and the verified one fetched.
    pub async fn whats_new(&self, app: Option<&Path>) -> crate::release::WhatsNewResponse {
        let channel = self.release_channel().await;
        self.releases.whats_new(&channel, app)
    }

    /// The workspace switched tracks (`workspace.set_release_channel`): the
    /// new channel's release and What's New are looked for now, not at the
    /// next check. Not while checks are off (`release_check_override() == Some(0)`,
    /// as `Config::at` defaults to).
    pub async fn channel_switched(&self) {
        if !self.checks_off() {
            self.check().await;
        }
    }

    /// `fleet.update_start`'s check, before the record takes it: the
    /// version is a verified release, and not older than the hub, ever.
    ///
    /// The release the hub runs already, with the hub left out
    /// (`include_hub` false), is a catch-up of the machines behind the node
    /// build it names (`node_version`): had as the hub's own release, and,
    /// when it names an older build than itself, that build must be had,
    /// verified and unexpired ([`Releases::node_release`]): never started to
    /// order machines a build they would refuse.
    pub async fn check_start(&self, version: Option<&str>, _include_hub: bool, ws: &Workspace) -> Result<(), String> {
        let version = match version.map(str::trim).filter(|v| !v.is_empty()) {
            Some(v) => v.trim_start_matches('v').to_owned(),
            None => ws.update_available.as_ref().map(|u| u.version.clone()).ok_or("no update is available: name a `version`")?,
        };
        let channel = &ws.release_channel;
        let older = |to: &str| -> Result<(), String> {
            if let (Ok(to), Ok(from)) = (pill_release::Version::parse(to), pill_release::Version::parse(&self.releases.running)) {
                if to < from {
                    return Err(format!("{to} is older than the hub's {from}: a fleet is never rolled back this way"));
                }
            }
            Ok(())
        };
        // Refused before anything is fetched: an older release never moves
        // the trust state on.
        older(&version)?;
        if same_version(&version, &self.releases.running) {
            // The hub runs it: only its machines can take it, with the hub in
            // or not (`include_hub` changes nothing here). The build they
            // would be ordered is verified and unexpired, or the start is
            // refused.
            let release = self.releases.own_release(&version, channel).await?;
            if release.manifest.names_older_node_build() {
                self.releases.named_node_release(&release.manifest, channel).await.map_err(|err| format!("the machines' build v{} cannot be rolled out: {err}", release.manifest.node_version))?;
            } else if !fresh(&release.manifest) {
                return Err(format!("v{} expired: it is no longer offered to machines", release.manifest.version));
            }
            return self.has_someone_to_update(&release.manifest, ws).await;
        }
        let release = self.releases.release(&version, channel).await?;
        older(&release.manifest.version)?;
        self.has_someone_to_update(&release.manifest, ws).await
    }

    /// Refuses a rollout with nothing to do: this hub does not swap itself,
    /// and no machine is behind the build the release has for them. It would
    /// end at once with everything as it was. One away or that cannot update
    /// itself still counts (its row says how it went), and so does a list
    /// that could not be read.
    async fn has_someone_to_update(&self, manifest: &pill_release::Manifest, ws: &Workspace) -> Result<(), String> {
        if self.swaps_self() {
            return Ok(());
        }
        let Some(views) = self.views().await else { return Ok(()) };
        let local = ws.local_node.as_ref().map(|n| n.as_str());
        let build = if manifest.names_older_node_build() { &manifest.node_version } else { &manifest.version };
        if views.iter().any(|v| !v.sandbox && Some(v.id.as_str()) != local && !at_or_past(&v.version, build)) {
            return Ok(());
        }
        Err(if self.desktop_managed { "This hub updates with the desktop app" } else { "This hub updates by hand" }.into())
    }

    /// The node line's relay: a paired node fetches a release file the
    /// hub holds, checked, from disk, or what proves where it was built. The node is checked as its hello is
    /// ([`crate::node_admitted`]): one revoked in the record is refused
    /// even while the nodes held say it is live, and one that could not be
    /// checked just now is told to try again (503), never that it is not
    /// paired. `record`: none only in tests, where what is held is all.
    /// `let_in` is asked once its key is good, before a byte is sent: false,
    /// and it is sent nothing.
    pub async fn relay(&self, mut stream: tokio::net::TcpStream, keys: &crate::keys::Keys, record: Option<&Record>, let_in: impl FnOnce() -> bool) {
        use crate::front::{respond, take_head};
        let Some(head) = take_head(&mut stream).await else { return };
        let Some(name) = head.path.strip_prefix("/fleet/artifact/").map(|n| n.split('?').next().unwrap_or(n).to_owned()) else {
            return respond(&mut stream, 404, "text/plain", &[], b"", false).await;
        };
        let shown = head
            .header("authorization")
            .and_then(|auth| auth.strip_prefix("Pill-Node "))
            .and_then(|rest| rest.split_once(' '))
            .and_then(|(id, key)| NodeId::parse(id.trim()).ok().map(|id| (id, key.trim().to_owned())));
        let admitted = match (shown, record) {
            (None, _) => Ok(None),
            (Some((id, key)), Some(record)) => crate::node_admitted(record, keys, &id, &key).await.map(Some),
            (Some((id, key)), None) => Ok(Some(keys.admits(&id, &key))),
        };
        match admitted {
            // Its place given to another meanwhile, it asks again.
            Ok(Some(crate::keys::Admit::Yes { .. })) => {
                if !let_in() {
                    return;
                }
            }
            Ok(_) => return respond(&mut stream, 401, "text/plain", &[], b"a paired node's key is needed", false).await,
            Err(why) => {
                eprintln!("pill-hub: a node's fetch of a release file could not be checked: {why}");
                return respond(&mut stream, 503, "text/plain", &[("retry-after", "5")], b"the hub could not check this node just now: try again", false).await;
            }
        }
        // What proves where a file was built, beside it: `v<version>/<file>`.
        if let Some(bytes) = self.releases.held_provenance(&name) {
            let kind = if name.ends_with(".sig") { "text/plain" } else { "application/json" };
            return respond(&mut stream, 200, kind, &[], &bytes, false).await;
        }
        let Some((path, artifact)) = self.releases.held_file(&name) else {
            return respond(&mut stream, 404, "text/plain", &[], b"not a release file this hub holds", false).await;
        };
        let Ok(mut file) = tokio::fs::File::open(&path).await else {
            return respond(&mut stream, 404, "text/plain", &[], b"", false).await;
        };
        let head = format!("HTTP/1.1 200 OK\r\ncontent-type: application/gzip\r\ncontent-length: {}\r\nx-pill-sha256: {}\r\nconnection: close\r\n\r\n", artifact.size, artifact.sha256);
        if stream.write_all(head.as_bytes()).await.is_err() {
            return;
        }
        let _ = tokio::io::copy(&mut file, &mut stream).await;
        let _ = stream.shutdown().await;
    }

    /// `fleet.status`. `told`: none for the member or the hub, who see every
    /// node; a thread sees the machines its work reaches
    /// ([`crate::targets::machines_reached`]), as `places.list` shows it,
    /// never a sandbox's node. Failures are codes, never what a node or the hub
    /// said in its own words.
    pub async fn status(&self, args: &pill_proto::fleet::FleetStatusArgs, told: Option<&HashSet<NodeId>>) -> Value {
        self.status_with(args, told, std::future::ready(())).await
    }

    /// The hub's part as `fleet.status` shows it. Why its update to `target`
    /// was rolled back goes with that update, so it is the book's, or
    /// `last.json`'s while that is of the same. But a snapshot a rollback
    /// left is needed until an update goes through, the book's or one made by
    /// hand: it is said for as long as `last.json` names it, whatever became
    /// of the updates since (refused, timed out, not downloaded), and never
    /// by the book, which names those there were as the hub started. So is a
    /// rollback that went wrong and left none.
    fn hub_shown(&self, mut hub: HubEntry, target: &str) -> HubEntry {
        // One that cannot be read is said in the log as the hub starts.
        let Ok(last) = pill_watchdog::last_said(&self.data) else { return hub };
        let of_it = hub.state == NodeUpdateState::RolledBack && last["result"] == "rolled_back" && same_version(last["to"].as_str().unwrap_or_default(), target);
        let why = if of_it { pill_watchdog::rollback_detail(&last) } else { hub.detail.as_deref().and_then(pill_watchdog::why_of).map(str::to_owned) };
        hub.detail = pill_watchdog::why_and_left(why, &last, &self.data);
        hub
    }

    /// [`Fleet::status`], with `between` awaited between its two reads: the
    /// tests' way to have a step land there.
    async fn status_with(&self, args: &pill_proto::fleet::FleetStatusArgs, told: Option<&HashSet<NodeId>>, between: impl std::future::Future<Output = ()>) -> Value {
        // The book first, then the record. A step tells the record its counts
        // before a machine's fetch ([`Fleet::fetching_for`]) or the hub's own
        // update ([`Fleet::update_hub`]) writes its progress into the book, so
        // progress read here is never shown beside counts from before it. The
        // other way round it could be. A record newer than the book is allowed
        // for below (`of_rollout`, [`shown`]).
        let book = self.lock().clone();
        between.await;
        let ws = self.workspace().await;
        let limit = args.limit.unwrap_or(500).min(5000) as usize;
        let rollout = ws.as_ref().and_then(|w| w.fleet.clone());
        let local = ws.as_ref().and_then(|w| w.local_node.as_ref()).map(|n| n.to_string());
        let live_views = self.views().await;
        let views = live_views.as_deref().unwrap_or(&[]);
        let sandboxes: HashSet<&str> = views.iter().filter(|v| v.sandbox).map(|v| v.id.as_str()).collect();
        let seen = |id: &str, sandbox: bool| told.is_none_or(|told| !(sandbox || sandboxes.contains(id)) && told.iter().any(|node| node.as_str() == id));
        // The book is a step behind a rollout just started: of another start,
        // even of the same version, it says nothing of this one.
        let of_rollout = rollout.as_ref().is_some_and(|r| r.target_version.trim_start_matches('v') == book.target && r.started_at == book.started_at);
        let mut nodes = status_nodes(of_rollout.then_some(&book), views, local.as_deref(), seen, args.state);
        with_last_errors(&mut nodes, &book);
        let (checked_at, check_code) = self.last_look();
        let channel = ws.as_ref().map(|w| w.release_channel.clone()).unwrap_or_else(|| pill_proto::fleet::DEFAULT_CHANNEL.into());
        // What taking it does, against the machines connected now: one that
        // came back behind makes a hub-only release update the nodes too.
        // If node views are unavailable, skip the overlay and keep the row's values.
        let available = self.live_available(ws.as_ref().and_then(|w| w.update_available.clone()), live_views.as_deref(), local.as_deref(), &channel, checked_at);
        // A catch-up of the machines alone: which machines it reaches, by
        // the hub's own test (the app counts and marks those, no other).
        // Held or kept on the hub's disk (a hub started anew has not looked yet), never fetched.
        let reach = available
            .as_ref()
            .filter(|a| !a.updates_hub)
            .and_then(|a| self.releases.stored_release(&a.version, &channel))
            .and_then(|r| self.held_node_build_of(r, &channel))
            .map(|(release, build)| {
                let platforms = platforms_of(&build.manifest);
                (release, build, platforms)
            });
        let by_id: std::collections::HashMap<&str, &NodeView> = views.iter().map(|v| (v.id.as_str(), v)).collect();
        let certified = self.releases.certified_node_version(&channel);
        for node in &mut nodes {
            node.display_version = certified_display(&node.version, certified.as_deref(), &self.releases.running);
            if let Some((release, build, platforms)) = &reach {
                node.update_available = by_id.get(node.node.as_str()).is_some_and(|v| reaches_with(v, local.as_deref(), &channel, &release.manifest.node_version, &build.manifest, platforms));
            }
        }
        let total = nodes.len();
        nodes.truncate(limit);
        json!({
            "running": self.releases.running,
            "channel": channel,
            "available": available,
            "rollout": rollout,
            "hub": self.hub_shown(if of_rollout { book.hub } else { HubEntry::default() }, &book.target),
            // Whether the desktop app updates this hub, and whether the hub
            // swaps itself: neither, it is updated by hand.
            "desktop_managed": self.desktop_managed,
            "hub_swaps_self": self.swaps_self(),
            // Where that app's own update stands, if it says: live.
            "desktop_update": self.desktop.live(),
            "nodes": nodes,
            "total": total,
            "artifacts": { "fetches": self.releases.fetches() },
            "checked_at": checked_at,
            "check_code": check_code,
            "redpill_enabled": self.redpill_enabled.load(Ordering::Relaxed),
            "auto_update": ws.as_ref().map(|w| w.auto_update).unwrap_or_default(),
            "auto_update_schedule": ws.as_ref().map(|w| w.auto_update_schedule.clone()).unwrap_or_default(),
            "auto_update_download": ws.as_ref().is_some_and(|w| w.auto_update_download),
            "download": ws.as_ref().filter(|w| w.auto_update_download).and_then(|_| self.lock_ahead().as_ref().map(|a| a.status.clone())),
        })
    }

    /// Auto-update (`Workspace::auto_update`): starts a rollout of the
    /// update offered now, when the mode allows it and nothing stands in
    /// its way ([`auto_start_of`]), checked as a member's start is
    /// ([`Fleet::check_start`]) and again by the record
    /// (`hub.fleet_auto_start`). An offer is tried once per mode, and again
    /// only [`AUTO_RETRY_MS`] after a try that did not start it. A node-only
    /// catch-up seen live but not yet in the record is told to it first, so
    /// the record's check is of the offer tried. Answers whether a rollout
    /// was started.
    async fn maybe_auto_start(&self, ws: &Workspace) -> bool {
        if ws.auto_update.is_off() || ws.fleet.as_ref().is_some_and(|f| matches!(f.state, RolloutState::Rolling | RolloutState::Paused)) {
            return false;
        }
        // The last rollout's machines and hub are done with it: none mid-
        // update, no cancel unanswered. Else a new rollout would order a
        // node still at the old one (it answers `busy`, the breaker halts
        // the new one, and that version is never tried again by itself).
        if let Some(last) = ws.fleet.as_ref() {
            if !settled_for_auto(&self.lock(), last) {
                return false;
            }
        }
        let channel = ws.release_channel.clone();
        // Nothing offered and nothing held to offer: no machine is read.
        if ws.update_available.is_none() && self.releases.held_latest(&channel).is_none() {
            return false;
        }
        let local = ws.local_node.as_ref().map(|n| n.to_string());
        let views = self.views().await;
        let (checked_at, _) = self.last_look();
        let available = self.live_available(ws.update_available.clone(), views.as_deref(), local.as_deref(), &channel, checked_at);
        let Some(start) = auto_start_of(ws.auto_update, available.as_ref(), &channel, ws.fleet.as_ref(), self.swaps_self(), &self.releases.running, &ws.auto_update_schedule, schedule_minute(ws, crate::now_ms())) else { return false };
        let Some(available) = available else { return false };
        let now = crate::now_ms();
        {
            let key: AutoAttempt = (start.version.clone(), start.channel.clone(), start.include_hub, ws.auto_update);
            let mut last = self.last_auto_attempt.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if last.as_ref().is_some_and(|(tried, at)| *tried == key && now.saturating_sub(*at) < AUTO_RETRY_MS) {
                return false;
            }
            *last = Some((key, now));
        }
        if let Err(err) = self.check_start(Some(&start.version), start.include_hub, ws).await {
            eprintln!("pill-hub: auto-update did not start {} ({}): {err}", start.version, start.channel);
            return false;
        }
        let Some(record) = self.record.get() else { return false };
        // The offer as seen now (a catch-up the record does not hold yet, or
        // what taking it does since a machine came or went): the record is
        // told first, so it checks the start against the same offer.
        let held = ws.update_available.as_ref();
        let differs = held.is_none_or(|h| h.version != available.version || h.updates_hub != available.updates_hub || h.interrupts_threads != available.interrupts_threads || h.updates_nodes != available.updates_nodes);
        if differs {
            let checked = UpdateChecked { available: Some(available.clone()), running: self.releases.running.clone(), channel: Some(channel.clone()) };
            if let Err(err) = record.hub(format!("update-checked:{now}"), Command::HubUpdateChecked(checked)).await {
                eprintln!("pill-hub: auto-update could not tell the record of {}: {err}", available.version);
                return false;
            }
        }
        let version = start.version.clone();
        match record.hub(format!("fleet-auto-start:{version}:{now}"), Command::HubFleetAutoStart(start)).await {
            Ok(done) => match &done.output {
                pill_proto::Output::Done => {
                    eprintln!("pill-hub: auto-update started the rollout of {version} on {channel}");
                    true
                }
                pill_proto::Output::Skipped { reason } => {
                    eprintln!("pill-hub: auto-update of {version} not started: {reason}");
                    false
                }
                _ => false,
            },
            Err(err) => {
                eprintln!("pill-hub: auto-update of {version} was refused: {err}");
                false
            }
        }
    }

    /// The update `fleet.status` offers, against the machines connected now
    /// (`views`; None when they could not be read: the record's row as it
    /// is). An update of the hub says again what taking it does. A node-only
    /// catch-up is dropped once no machine is behind it, and offered, though
    /// the record has none, once one is seen behind the node build the
    /// newest release held names (held now: never fetched).
    fn live_available(&self, held: Option<UpdateAvailable>, views: Option<&[NodeView]>, local: Option<&str>, channel: &str, checked_at: Option<Millis>) -> Option<UpdateAvailable> {
        // The machines not to be read: the row's offer as it is, unless it is a catch-up of a release the hub no
        // longer runs.
        let Some(views) = views else { return held.filter(|a| a.updates_hub || same_version(&a.version, &self.releases.running)) };
        match held {
            Some(mut available) if available.updates_hub => {
                if let Some(release) = self.releases.stored_release(&available.version, channel) {
                    // The node build it names, held or kept on the hub's disk
                    // (a hub started anew has not looked yet), never fetched,
                    // and not expired: a rollout would skip the machines then.
                    let node = release.manifest.names_older_node_build()
                        .then(|| self.releases.stored_release(&release.manifest.node_version, channel))
                        .flatten()
                        .filter(|node| fresh(&node.manifest));
                    let scope = update_scope(&release.manifest, node.as_ref().map(|n| &n.manifest), &self.releases.running, channel, views, local, self.swaps_self());
                    available.updates_nodes = scope.updates_nodes;
                    available.interrupts_threads = scope.interrupts_threads;
                }
                Some(available)
            }
            // Of a release the hub no longer runs: not offered (a start of
            // an older one is refused; a newer one is an update of the hub).
            Some(available) if !same_version(&available.version, &self.releases.running) => None,
            Some(available) => {
                // Still a machine behind the build it names? Kept as it is
                // when that is not held to tell.
                let Some((release, node)) = self.releases.stored_release(&available.version, channel).and_then(|r| self.held_node_build_of(r, channel)) else {
                    return Some(available);
                };
                any_node_behind(views, local, channel, &release.manifest.node_version, &node.manifest).then_some(available)
            }
            None => {
                let (latest, node) = self.held_node_build(channel)?;
                node_catch_up(&latest.manifest, &node.manifest, &self.releases.running, channel, views, local, checked_at.unwrap_or_else(crate::now_ms))
            }
        }
    }

    /// Each machine's version and update state, beside `places.list`.
    pub async fn annotate(&self, list: &mut Value) {
        let views = self.views().await.unwrap_or_default();
        let book = self.lock().clone();
        let node_target = node_target_of(&book);
        let certified = self.releases.certified_node_version(&self.release_channel().await);
        for key in ["machines", "nodes", "sandbox_nodes"] {
            let Some(rows) = list.get_mut(key).and_then(Value::as_array_mut) else { continue };
            for row in rows {
                let Some(id) = row["id"].as_str().map(str::to_owned) else { continue };
                let view = views.iter().find(|v| v.id == id);
                if let Some(view) = view {
                    row["version"] = json!(view.version);
                    if let Some(shown) = certified_display(&view.version, certified.as_deref(), &self.releases.running) {
                        row["display_version"] = json!(shown);
                    }
                }
                if let Some(entry) = book.nodes.get(&id) {
                    row["update"] = json!({ "state": shown(entry, view, &node_target), "code": entry.code });
                }
            }
        }
        list["hub_version"] = json!(self.releases.running);
    }
}

/// `macOS 27` → `macos`, `Ubuntu 24.04` → `linux`, `Windows 11` → `windows`.
pub fn os_family(os: &str) -> &'static str {
    let os = os.to_ascii_lowercase();
    if os.contains("mac") || os.contains("darwin") {
        "macos"
    } else if os.contains("windows") {
        "windows"
    } else {
        "linux"
    }
}

/// Unpacks a release file beside the running binaries, into a folder of
/// its own on the same disk, so the watchdog's swap is one rename each
/// ([`crate::release_unpack`]), the node's app among them where `node_app`.
/// Answers the folder holding the new binaries.
pub async fn stage(tarball: &Path, install: &Path, version: &str, node_app: bool) -> Result<PathBuf, String> {
    let (tarball, staging) = (tarball.to_path_buf(), install.join(format!(".staging-{version}")));
    tokio::task::spawn_blocking(move || crate::release_unpack::unpack(&tarball, &staging, node_app)).await.map_err(|err| format!("the release file did not unpack: {err}"))?
}

/// Whether the `PillNode.app` staged may take the place of `app`, the
/// installed one: the release holds one with the node's program, macOS would
/// take it for the same app ([`crate::node_app::check`], where there is a
/// `codesign`), and its node runs and is `version`. Anything else fails the
/// update, with nothing asked of the watchdog. The signature comes first:
/// nothing of an app that does not hold is ever run.
async fn node_app_fits(
    codesign: Option<&Path>,
    staged: &Path,
    app: &Path,
    version: &str,
) -> Result<(), HubFailure> {
    let new = staged.join(pill_watchdog::NODE_APP);
    let program = new.join(pill_watchdog::NODE_APP_PROGRAM);
    if !std::fs::symlink_metadata(&program).is_ok_and(|meta| meta.is_file()) {
        return Err((
            FailureCode::SwapFailed,
            format!(
                "the release holds no {} with its node in it, to go over {}",
                pill_watchdog::NODE_APP,
                app.display()
            ),
        ));
    }
    if let Some(codesign) = codesign {
        crate::node_app::check(codesign, &new, app)
            .await
            .map_err(|why| (FailureCode::SwapFailed, why))?;
    }
    node_self_check(&program, version, NODE_SELF_CHECK_WAIT).await
}

/// How long the release's node is given to say its version: as long as the
/// hub, since macOS reads a program through the first time it runs.
const NODE_SELF_CHECK_WAIT: Duration = Duration::from_secs(120);

/// Runs the release's node (`pill-node --version`) before the swap, as the
/// node's own update does: it must end well, and say it is `version`.
async fn node_self_check(program: &Path, version: &str, wait: Duration) -> Result<(), HubFailure> {
    let mut command = tokio::process::Command::new(program);
    command
        .arg("--version")
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true);
    let out = tokio::time::timeout(wait, command.output())
        .await
        .map_err(|_| {
            (
                FailureCode::StartFailed,
                format!(
                    "the new node did not say its version in {} s",
                    wait.as_secs()
                ),
            )
        })?
        .map_err(|err| {
            (
                FailureCode::StartFailed,
                format!("the new node did not run: {err}"),
            )
        })?;
    if !out.status.success() {
        return Err((
            FailureCode::StartFailed,
            format!(
                "the new node did not say its version ({}): {}",
                out.status,
                String::from_utf8_lossy(&out.stderr).trim()
            ),
        ));
    }
    let said = String::from_utf8_lossy(&out.stdout);
    let line = said.lines().next().unwrap_or_default().trim();
    if !line
        .split_whitespace()
        .any(|word| same_version(word, version))
    {
        return Err((
            FailureCode::Incompatible,
            format!("the new node says it is {line:?}, not {version}"),
        ));
    }
    Ok(())
}

/// What the hub asks of `pill-watchdog` (`upgrade/request.json`): the swap to
/// `version`, unpacked at `staged`, over what is in `install`. `node_app`
/// names the installed `PillNode.app` the staged one goes over, and only for a
/// swap the hub stops its node for: one left running runs from that app.
fn swap_request(version: &str, from: &str, staged: &Path, install: &Path, node_app: Option<&Path>) -> Value {
    let mut request = json!({ "version": version, "from": from, "staged": staged, "install": install, "at": crate::now_ms() });
    if let Some(app) = node_app {
        request["node_app"] = json!(app);
    }
    request
}

/// The smallest database the hub copies ahead of a swap, in bytes
/// ([`WARM_SNAPSHOT_MIN_BYTES_ENV`] says another, for tests): a smaller one
/// is copied while the hub is down in no time anyway.
pub const WARM_SNAPSHOT_MIN_BYTES: u64 = 1 << 20;
pub const WARM_SNAPSHOT_MIN_BYTES_ENV: &str = "PILL_HUB_WARM_SNAPSHOT_MIN_BYTES";

/// How often a warm snapshot's copy says how far it has come, keeping
/// the hub's part of the rollout from timing out on a big database.
const WARM_PROGRESS_EVERY: Duration = Duration::from_secs(2);

/// Whether `free` bytes on the backups' disk leave room for a warm
/// snapshot of `total` bytes: all of it, and a margin of 10% of it, at
/// least 1 GiB, for the databases to grow meanwhile and the swap's own
/// copies. Not known: no warm snapshot.
pub fn warm_space_ok(free: Option<u64>, total: u64) -> bool {
    free.is_some_and(|free| free >= total.saturating_add((total / 10).max(1 << 30)))
}

/// The bytes to have free before a warm snapshot of `total` bytes is made:
/// what the watchdog's own prune keeps free ([`pill_watchdog::ROOM_COPIES`]
/// copies), so the disk is not left nearly full by it, and never less than
/// [`warm_space_ok`] asks.
fn warm_room_wanted(total: u64) -> u64 {
    total.saturating_mul(pill_watchdog::ROOM_COPIES).max(total.saturating_add((total / 10).max(1 << 30)))
}

/// Where the warm snapshot for `version` goes (made here, empty) and the
/// databases it copies. Stale warm folders are deleted first, and old
/// backups where the disk has less than [`warm_room_wanted`] `free`
/// (`make_room`: [`pill_watchdog::make_room_for_warm`]). None, said, where
/// there is still no room, or nothing worth copying; nor once the update is
/// `called_off`.
fn plan_warm(data: &Path, version: &str, min_bytes: u64, free: &dyn Fn(&Path) -> Option<u64>, called_off: &dyn Fn() -> bool, make_room: &dyn Fn(&Path, u64)) -> Option<(PathBuf, Vec<(PathBuf, u64)>)> {
    pill_watchdog::clean_stale_warm(data, called_off);
    let dir = warm_dir_free(data, version)?;
    let files = warm_candidates(data, min_bytes);
    if files.is_empty() {
        return None;
    }
    let total: u64 = files.iter().map(|(_, len)| len).sum();
    let backups = data.join("backups");
    pill_watchdog::make_private_dir(&backups).ok()?;
    let said = |free: Option<u64>| free.map_or_else(|| "unknown space".into(), |free| format!("{free} bytes"));
    let (had, want) = (free(&backups), warm_room_wanted(total));
    let mut now = had;
    if had.is_some_and(|had| had < want) {
        make_room(data, want);
        now = free(&backups);
        eprintln!("pill-hub: making room for the warm snapshot: {} free before, {} after, {want} bytes wanted", said(had), said(now));
    }
    if called_off() {
        return None;
    }
    if !warm_space_ok(now, total) {
        eprintln!("pill-hub: no warm snapshot: {total} bytes of databases, {} free on {}, and a margin is kept", said(now), backups.display());
        return None;
    }
    if let Err(err) = pill_watchdog::make_new_private_dir(&dir) {
        eprintln!("pill-hub: no warm snapshot: {}: {err}", dir.display());
        return None;
    }
    Some((dir, files))
}

fn warm_snapshot_min_bytes() -> u64 {
    std::env::var(WARM_SNAPSHOT_MIN_BYTES_ENV).ok().and_then(|v| v.trim().parse().ok()).unwrap_or(WARM_SNAPSHOT_MIN_BYTES)
}

/// The hub's databases worth copying ahead of a swap: each SQLite file at
/// the top of `data` (`*.db`, never a log, journal or key) of `min_bytes`
/// or more, with its length. Never `keys.db`, whatever its length: a copy of
/// it made while the Vault password is set or changed would hold what that
/// leaves in no backup (`Keys::vault_backups_refreshed`).
pub fn warm_candidates(data: &Path, min_bytes: u64) -> Vec<(PathBuf, u64)> {
    let mut found: Vec<(PathBuf, u64)> = std::fs::read_dir(data)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_str().is_some_and(|n| n.ends_with(".db") && n != pill_watchdog::KEYS_DB))
        .filter_map(|e| {
            let meta = std::fs::symlink_metadata(e.path()).ok()?;
            (meta.file_type().is_file() && meta.len() >= min_bytes).then(|| (e.path(), meta.len()))
        })
        .collect();
    found.sort();
    found
}

/// The warm folder for `version`, if nothing is left at its name once
/// stale ones were swept ([`pill_watchdog::clean_stale_warm`]): one the
/// sweep refused (a mount point, a folder holding `data`) is never written
/// into, nor any database copied there, or every sweep after would refuse
/// those copies too. None (with a word) when something is there.
fn warm_dir_free(data: &Path, version: &str) -> Option<PathBuf> {
    let dir = pill_watchdog::warm_dir(data, version);
    match std::fs::symlink_metadata(&dir) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Some(dir),
        Ok(_) => {
            eprintln!("pill-hub: no warm snapshot: {} was left where it is by the sweep, never written into", dir.display());
            None
        }
        Err(err) => {
            eprintln!("pill-hub: no warm snapshot: {}: {err}", dir.display());
            None
        }
    }
}

/// The hub's own read-only descriptors of its live SQLite databases, each
/// kept open until the hub exits: the ones a warm snapshot copies
/// ([`open_live_readonly`]) and the ones an export tells from its other
/// files (`mobility::is_sqlite`, by [`open_live_readonly_if`]), by device
/// and inode, and in `extra` every other descriptor opened meanwhile that
/// may be of a database (one a path raced to a file kept already, one
/// `fstat` failed on). Only databases are kept: a regular file `keep`
/// answers false for (not a database: shorter than a header, say) is closed
/// again, and so is anything not a regular file (a fifo, a folder), never
/// one the hub holds a SQLite lock on. One whose read failed is kept
/// (`mobility::is_sqlite` answers true for it, so as never to close a
/// database's).
struct LiveReadFiles {
    by_inode: std::collections::HashMap<(u64, u64), Arc<std::fs::File>>,
    // Never closed on Unix (a descriptor dropped drops the process's
    // locks); Windows needs none kept.
    #[cfg_attr(windows, allow(dead_code))]
    extra: Vec<std::fs::File>,
}

static LIVE_READ_FILES: OnceLock<Mutex<LiveReadFiles>> = OnceLock::new();

/// A read-only descriptor of the live database `path`, one per file for
/// as long as the hub runs: never closed, so the hub never drops its own
/// SQLite locks on it. Shared with `mobility::is_sqlite` (through
/// [`open_live_readonly_if`]), hence `pub(crate)`.
///
/// SQLite's locks are POSIX advisory locks (`fcntl`), held by the process,
/// not by a descriptor: closing *any* descriptor of a file lets go of every
/// one of them the process holds on it, at once, and SQLite never takes
/// them again while its connections stay open. A WAL database's `SHARED`
/// lock gone, another process may take it exclusively, checkpoint it under
/// the hub and delete its `-wal`. So each live database is opened here
/// once, by the file (device and inode, looked up by `stat`, which opens
/// nothing), and kept; a descriptor opened in a race (the path named
/// another file by the time it was opened) or one `fstat` fails on is
/// kept too, never closed. Each is opened `O_CLOEXEC` (as every file Rust
/// opens), so nothing the hub starts inherits one. Read with `pread`
/// ([`std::os::unix::fs::FileExt::read_at`]): the offset is shared, so it
/// is never moved.
pub(crate) fn open_live_readonly(path: &Path) -> std::io::Result<Arc<std::fs::File>> {
    open_live_readonly_if(path, |_| true)?.ok_or_else(|| std::io::Error::other(format!("{} was not kept", path.display())))
}

/// [`open_live_readonly`] for a file that may not be a database: `keep`
/// looks at its descriptor (with `pread`), and only one it keeps stays
/// open for as long as the hub runs; one it does not keep is closed again
/// and answered `None`. A file kept already (or one a race opened twice)
/// is answered by `keep` on the kept descriptor, never closed either way.
///
/// Closing a file that is not a database drops no SQLite lock: the hub
/// holds none on it. So an export (`mobility::is_sqlite`) keeps a
/// descriptor of each database it finds, and of nothing else it walks.
///
/// Only a regular file is looked at: anything else at `path` (a fifo, a
/// folder, a device), by `stat` or, swapped in since, by `fstat` of what
/// was opened, is refused (`InvalidInput`) before `keep` runs, and closed
/// again. It is opened `O_NONBLOCK`, so a fifo swapped in after the `stat`
/// never holds the open (and the lock below) waiting for a writer; the flag
/// changes nothing for a regular file read with `pread`.
///
/// `keep` runs under `LIVE_READ_FILES`'s lock: it must never call
/// [`open_live_readonly`] or this again (it would deadlock), and should only
/// read the descriptor it is given.
///
/// On Windows SQLite locks with `LockFileEx` on its own handle, which a
/// handle closed here never drops; the file is opened first (shared every
/// way) and known by its volume and file index, and read only at offsets
/// each read names ([`crate::win_os::read_exact_at`]), so readers never race
/// over the handle's position.
#[cfg(windows)]
pub(crate) fn open_live_readonly_if(path: &Path, keep: impl FnOnce(&std::fs::File) -> bool) -> std::io::Result<Option<Arc<std::fs::File>>> {
    use std::os::windows::fs::OpenOptionsExt;
    let not_regular = || std::io::Error::new(std::io::ErrorKind::InvalidInput, format!("{} is not a regular file", path.display()));
    let mut kept = LIVE_READ_FILES
        .get_or_init(|| Mutex::new(LiveReadFiles { by_inode: std::collections::HashMap::new(), extra: Vec::new() }))
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if !std::fs::metadata(path)?.is_file() {
        return Err(not_regular());
    }
    // FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE.
    let file = std::fs::OpenOptions::new().read(true).share_mode(7).open(path)?;
    if !file.metadata()?.is_file() {
        return Err(not_regular());
    }
    let info = crate::win_os::FileInfo::of(&file)?;
    let actual = (u64::from(info.volume_serial), info.file_index);
    if let Some(existing) = kept.by_inode.get(&actual).map(Arc::clone) {
        drop(file);
        return Ok(keep(&existing).then_some(existing));
    }
    if !keep(&file) {
        return Ok(None);
    }
    let file = Arc::new(file);
    kept.by_inode.insert(actual, Arc::clone(&file));
    Ok(Some(file))
}

#[cfg(unix)]
pub(crate) fn open_live_readonly_if(path: &Path, keep: impl FnOnce(&std::fs::File) -> bool) -> std::io::Result<Option<Arc<std::fs::File>>> {
    use std::os::unix::fs::MetadataExt;
    let not_regular = || std::io::Error::new(std::io::ErrorKind::InvalidInput, format!("{} is not a regular file", path.display()));
    let mut kept = LIVE_READ_FILES
        .get_or_init(|| Mutex::new(LiveReadFiles { by_inode: std::collections::HashMap::new(), extra: Vec::new() }))
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let meta = std::fs::metadata(path)?;
    if let Some(file) = kept.by_inode.get(&(meta.dev(), meta.ino())) {
        return Ok(keep(file).then(|| Arc::clone(file)));
    }
    if !meta.is_file() {
        return Err(not_regular());
    }
    let (file, actual) = match open_regular_nonblocking(path)? {
        (file, Ok(actual)) => (file, actual),
        (file, Err(err)) => {
            kept.extra.push(file);
            return Err(err);
        }
    };
    if let Some(existing) = kept.by_inode.get(&actual).map(Arc::clone) {
        kept.extra.push(file);
        return Ok(keep(&existing).then_some(existing));
    }
    if !keep(&file) {
        drop(file);
        return Ok(None);
    }
    let file = Arc::new(file);
    kept.by_inode.insert(actual, Arc::clone(&file));
    Ok(Some(file))
}

/// Opens `path` read-only and `O_NONBLOCK` (a fifo never holds the open
/// waiting for a writer), then `fstat`s what was opened: anything not a
/// regular file (swapped in since a `stat`) is closed again and refused
/// (`InvalidInput`): not a database the hub holds a lock on (every one it
/// reads is a regular file), so closing it drops none. Answers the
/// descriptor and its device and inode, or the descriptor and the error
/// `fstat` gave (one never closed: it may be a database's).
#[cfg(unix)]
fn open_regular_nonblocking(path: &Path) -> std::io::Result<(std::fs::File, std::io::Result<(u64, u64)>)> {
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    let file = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open(path)?;
    match file.metadata() {
        Ok(opened) if !opened.is_file() => {
            drop(file);
            Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, format!("{} is not a regular file", path.display())))
        }
        Ok(opened) => Ok((file, Ok((opened.dev(), opened.ino())))),
        Err(err) => Ok((file, Err(err))),
    }
}

/// Whether the hub keeps a descriptor of `path`'s file
/// ([`open_live_readonly`]), by device and inode.
#[cfg(all(test, windows))]
pub(crate) fn live_read_file_kept(path: &Path) -> bool {
    let Ok(info) = crate::win_os::FileInfo::following(path) else { return false };
    LIVE_READ_FILES
        .get()
        .is_some_and(|kept| kept.lock().unwrap_or_else(std::sync::PoisonError::into_inner).by_inode.contains_key(&(u64::from(info.volume_serial), info.file_index)))
}

#[cfg(all(test, unix))]
pub(crate) fn live_read_file_kept(path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let Ok(meta) = std::fs::metadata(path) else { return false };
    LIVE_READ_FILES
        .get()
        .is_some_and(|kept| kept.lock().unwrap_or_else(std::sync::PoisonError::into_inner).by_inode.contains_key(&(meta.dev(), meta.ino())))
}

/// Copies `src` to `dst` whole, flushed to disk, adding what it wrote to
/// `done` as it goes. The database is live: the copy may be torn, and is
/// made whole by [`pin_warm_snapshot`] and the watchdog.
///
/// `src` is read on the hub's kept descriptor of it ([`open_live_readonly`]),
/// from its start with `pread`, and never closed: the hub's own SQLite
/// locks on it hold.
///
/// `dst` must not be there yet: never one followed through a link, nor
/// one cut short in place. It has `src`'s permissions (`keys.db` is
/// `0600`).
pub fn warm_copy(src: &Path, dst: &Path, done: &std::sync::atomic::AtomicU64) -> std::io::Result<()> {
    warm_copy_kept(src, dst, done).map(drop)
}

/// [`warm_copy`], answering the descriptor of `dst` it wrote (opened to
/// read and write), so a caller looks at the copy it made (`fstat`, its
/// header) without ever opening `dst` again by name.
///
/// On Windows `src` is read at offsets each read names, and `dst` takes
/// the access list its folder gives (the hub's folder is its user's alone).
#[cfg(windows)]
fn warm_copy_kept(src: &Path, dst: &Path, done: &std::sync::atomic::AtomicU64) -> std::io::Result<std::fs::File> {
    use std::io::Write;
    use std::os::windows::fs::FileExt;
    let from = open_live_readonly(src)?;
    let mut to = std::fs::OpenOptions::new().read(true).write(true).create_new(true).open(dst)?;
    let mut buf = vec![0u8; 1 << 20];
    let mut at = 0u64;
    // SQLite's Windows locks are mandatory byte-range locks past 1 GiB (its
    // pending byte, held a moment each time it takes a shared lock): a read
    // across them waits a little and is tried again, a bounded number of
    // times, never failing on the first.
    const LOCK_VIOLATION: i32 = 33;
    let mut locked = 0u32;
    loop {
        let n = match from.seek_read(&mut buf, at) {
            Ok(0) => break,
            Ok(n) => n,
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(err) if err.raw_os_error() == Some(LOCK_VIOLATION) && locked < 100 => {
                locked += 1;
                std::thread::sleep(std::time::Duration::from_millis(10));
                continue;
            }
            Err(err) => return Err(err),
        };
        to.write_all(&buf[..n])?;
        at += n as u64;
        done.fetch_add(n as u64, Ordering::Relaxed);
    }
    to.sync_all()?;
    Ok(to)
}

#[cfg(unix)]
fn warm_copy_kept(src: &Path, dst: &Path, done: &std::sync::atomic::AtomicU64) -> std::io::Result<std::fs::File> {
    use std::io::Write;
    use std::os::unix::fs::{FileExt, OpenOptionsExt, PermissionsExt};
    let from = open_live_readonly(src)?;
    // Its owner's alone, whatever the live one is.
    let mode = from.metadata()?.permissions().mode() & 0o600;
    let mut to = std::fs::OpenOptions::new().read(true).write(true).create_new(true).mode(mode).open(dst)?;
    let mut buf = vec![0u8; 1 << 20];
    let mut at = 0u64;
    loop {
        let n = match from.read_at(&mut buf, at) {
            Ok(0) => break,
            Ok(n) => n,
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(err),
        };
        to.write_all(&buf[..n])?;
        at += n as u64;
        done.fetch_add(n as u64, Ordering::Relaxed);
    }
    to.sync_all()?;
    Ok(to)
}

/// The databases a warm snapshot holds pinned, from just before the swap
/// is asked until the hub exits: each a read begun on an empty log, so no
/// checkpoint writes the database file meanwhile (writes go on, into its
/// log) and the warm copy is that file at the swap.
///
/// Dropped (a stop, the update called off), each read ends, the
/// databases are checkpointed as ever, and the warm folder is deleted. On
/// the swap's exit, `pill-hub` forgets it instead (`std::mem::forget`):
/// the system closes the files as the process ends, with no checkpoint,
/// and the watchdog takes the copies as they are.
///
/// It holds because SQLite's locks are POSIX advisory locks, shared by
/// every connection of this one process: no other process opens the
/// hub's databases to write while `pill-hub` runs (its own `self-check`
/// opens them read-only), so none can checkpoint past the pin, and the
/// hub's own connections closing cannot take the exclusive lock a
/// checkpoint on close needs. Nor does the snapshot itself let go of a
/// lock: every live database it reads is read on a descriptor the hub
/// never closes ([`open_live_readonly`]).
pub struct WarmSnapshotPins {
    dir: PathBuf,
    /// The folders of the live databases it was made of: `dir` is never
    /// deleted where it is one of them (or holds one).
    live: Vec<PathBuf>,
    pins: Vec<rusqlite::Connection>,
}

impl WarmSnapshotPins {
    /// The warm snapshot's folder (`<data>/backups/.pre-<version>.warm`).
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// How many of its databases are pinned.
    pub fn pinned(&self) -> usize {
        self.pins.len()
    }
}

impl Drop for WarmSnapshotPins {
    fn drop(&mut self) {
        self.pins.clear();
        remove_warm_dir(&self.dir, &self.live);
    }
}

/// The longest a warm snapshot tries to pin its databases ([`pin_wal`]), all
/// of them together. The hub is up all the while; a database not pinned is
/// read whole, with its copy, by the watchdog with the hub down (14 s of a
/// swap for a 9.7 GB record).
const PIN_MOST: Duration = Duration::from_secs(15);

/// How long each database is tried for all the same, once the ones before
/// it took all of [`PIN_MOST`].
const PIN_LEAST: Duration = Duration::from_secs(1);

/// How long one try at emptying a log waits for a read or a write in its
/// way, the database's writers waiting behind it, and how long the hub's
/// own work then goes on before the next.
const PIN_BUSY: Duration = Duration::from_millis(250);

/// How long the hub's writers are left alone after a write got in between
/// the cut and the read, doubled each time one does, up to [`PIN_BUSY`].
const PIN_GAP: Duration = Duration::from_millis(25);

/// A read on `db` begun on an empty log: its log checkpointed into it and
/// cut to nothing (`TRUNCATE`), then a read begun and the log seen still
/// empty, so the read holds the database file as it is. Tried for as long
/// as `most`: a busy record has a read longer than [`PIN_BUSY`] under
/// way, or a write between the cut and the read, more often than not.
/// Why, for a database not in WAL mode, one too busy, or one SQLite could
/// not read or checkpoint: that error as it is, at once.
fn pin_wal(db: &Path, most: Duration) -> Result<rusqlite::Connection, String> {
    use rusqlite::OpenFlags;
    let said = |err: rusqlite::Error| err.to_string();
    let conn = rusqlite::Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX).map_err(said)?;
    conn.busy_timeout(PIN_BUSY).map_err(said)?;
    let mode: String = conn.query_row("PRAGMA journal_mode", [], |row| row.get(0)).map_err(said)?;
    if !mode.eq_ignore_ascii_case("wal") {
        return Err(format!("its journal mode is {mode}, not wal"));
    }
    let mut log = db.as_os_str().to_owned();
    log.push("-wal");
    pin_wal_on(&conn, Path::new(&log), most)?;
    Ok(conn)
}

/// What one try at a pin came to, when nothing is wrong with the database.
enum PinTry {
    Held,
    /// A read, a write or another checkpoint had the log.
    Busy,
    /// Written to between the cut and the read.
    Written,
}

/// [`pin_wal`], on a connection to a database in WAL mode whose log is
/// `log`: left with the read begun, or in no transaction and why.
fn pin_wal_on(conn: &rusqlite::Connection, log: &Path, most: Duration) -> Result<(), String> {
    let began = std::time::Instant::now();
    let (mut busy, mut written) = (0u32, 0u32);
    let mut gap = PIN_GAP;
    loop {
        let wait = match try_pin(conn, log) {
            Ok(PinTry::Held) => return Ok(()),
            Ok(PinTry::Busy) => {
                busy += 1;
                PIN_BUSY
            }
            Ok(PinTry::Written) => {
                written += 1;
                let wait = gap;
                gap = (gap * 2).min(PIN_BUSY);
                wait
            }
            Err(why) => return Err(why),
        };
        if began.elapsed() >= most {
            return Err(format!("in {} ms its log was in use {busy} times and written to again {written} times", began.elapsed().as_millis()));
        }
        std::thread::sleep(wait);
    }
}

/// One try at a pin. Only a database in someone's way for now (`SQLITE_BUSY`
/// or `SQLITE_LOCKED`, as an answer or as an error) is tried again: any
/// other error is the database's own, and is said.
fn try_pin(conn: &rusqlite::Connection, log: &Path) -> Result<PinTry, String> {
    use rusqlite::ErrorCode::{DatabaseBusy, DatabaseLocked};
    let passing = |err: &rusqlite::Error| matches!(err.sqlite_error_code(), Some(DatabaseBusy | DatabaseLocked));
    let checkpoint = |kind: &str| conn.query_row(&format!("PRAGMA wal_checkpoint({kind})"), [], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)));
    // Most of the log folded back with nobody held up (as much as it can,
    // whatever it answers), so the cut, which keeps the writers waiting, has
    // little left to do.
    match checkpoint("PASSIVE").and_then(|_| checkpoint("TRUNCATE")) {
        Ok((0, 0)) => {}
        Ok(_) => return Ok(PinTry::Busy),
        Err(err) if passing(&err) => return Ok(PinTry::Busy),
        Err(err) => return Err(format!("its log could not be checkpointed: {err}")),
    }
    conn.execute_batch("BEGIN DEFERRED").map_err(|err| err.to_string())?;
    let tried = match conn.query_row("SELECT count(*) FROM sqlite_master", [], |row| row.get::<_, i64>(0)) {
        Ok(_) => match wal_is_empty(log) {
            Ok(true) => return Ok(PinTry::Held),
            Ok(false) => Ok(PinTry::Written),
            Err(err) => Err(format!("its log could not be looked at: {err}")),
        },
        Err(err) if passing(&err) => Ok(PinTry::Busy),
        Err(err) => Err(format!("it could not be read: {err}")),
    };
    // Let go. An error may have ended the transaction already: what is said
    // is `tried`, never that there was none left to roll back.
    let _ = conn.execute_batch("ROLLBACK");
    tried
}

/// The databases a warm snapshot copied, in the order they are pinned: the
/// largest first. Each is held from its pin until the hub exits, its log
/// growing all the while, and what takes the time in between is reading the
/// others through: the largest, first, is not waited for by the rest.
fn pin_order(files: &[(PathBuf, u64)]) -> Vec<PathBuf> {
    let mut files: Vec<&(PathBuf, u64)> = files.iter().collect();
    files.sort_by_key(|(_, len)| std::cmp::Reverse(*len));
    files.into_iter().map(|(path, _)| path.clone()).collect()
}

/// Whether a database's `-wal` is empty, as a truncating checkpoint leaves
/// it with the read lock of [`pin_wal`] held. An error for a log that cannot
/// be looked at, or one that is gone: SQLite truncates it and never unlinks
/// it while a connection is open, so a missing one was deleted under the hub
/// by something else.
fn wal_is_empty(log: &Path) -> std::io::Result<bool> {
    Ok(std::fs::metadata(log)?.len() == 0)
}

/// The second pass of a warm snapshot, just before the swap is asked:
/// each database of `files` pinned ([`pin_wal`]) where it can be, its copy
/// in `dir` patched to the very file ([`pill_watchdog::try_sync_file_delta_from`];
/// made again whole where it is no longer a file of its own, or gone),
/// and `warm.json` written for the watchdog. A database whose file moved
/// while it was patched (or that could not be pinned) is let go and said
/// `pinned: false`: the watchdog patches it again once the hub is down.
///
/// Every live database is read and stamped on the hub's kept descriptor
/// of it ([`open_live_readonly`]), never one opened and closed again. The
/// copy is looked at by name first (`lstat`, opening nothing): one that is
/// not a regular file with no other name (a link, a folder, a fifo, a
/// second name of another live database) is made again whole without
/// ever being opened, since closing a descriptor of another database would
/// drop the hub's locks on that one. The copy's length and header for
/// `warm.json` are read on the descriptor it was patched or written on,
/// never on one opened again by name.
///
/// A warm folder that is the live database's own folder (made a link to
/// it, or mounted over it, since the first pass) is refused before
/// anything in it is looked at: every name in it is a live database's own,
/// however many other names that database has.
pub fn pin_warm_snapshot(dir: &Path, version: &str, files: &[PathBuf]) -> std::io::Result<WarmSnapshotPins> {
    let live = files.iter().map(|src| live_dir(src).to_path_buf()).collect();
    let mut pins = WarmSnapshotPins { dir: dir.to_path_buf(), live, pins: Vec::new() };
    let mut manifest = pill_watchdog::WarmManifest { version: version.trim_start_matches('v').to_owned(), at: crate::now_ms(), files: BTreeMap::new() };
    let mut trying = PIN_MOST;
    for src in files {
        let Some(name) = src.file_name().and_then(|n| n.to_str()).map(str::to_owned) else { continue };
        let dst = dir.join(&name);
        let began = std::time::Instant::now();
        let pin = pin_wal(src, trying.max(PIN_LEAST));
        trying = trying.saturating_sub(began.elapsed());
        if let Err(why) = &pin {
            eprintln!("pill-hub: warm snapshot: {name} is not held for the swap ({why}): what changes of it is found by reading it whole while the hub is down");
        }
        let src_before = open_live_readonly(src)?;
        let before = pill_watchdog::FileStamp::of_file(&src_before)?;
        // Looked at last thing before the copy's name, so a folder made an
        // alias since has the least time to come.
        if same_dir(dir, live_dir(src))? {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, format!("{} is the folder of the live database {} itself: no warm snapshot is made through it", dir.display(), src.display())));
        }
        let patched = match own_name(&dst) {
            // The live database itself, by its only name (the warm folder
            // aliased to the data folder, caught above unless swapped in
            // since): refused, never opened, patched nor removed. A second
            // name of it in a folder of its own (`nlink` 2) is not this:
            // removing that name leaves the database whole.
            Ok(name) if name.is_file && name.links == 1 && name.id == (before.dev, before.ino) => {
                return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, format!("{} is the live database {} itself: no warm snapshot is made through it", dst.display(), src.display())));
            }
            // Not a file of its own (a link, a second name, a folder put
            // there since the first pass): made again whole, never opened
            // nor written through.
            Ok(name) if !name.is_file || name.links != 1 => None,
            // A file of its own by name: patched, its descriptor looked at
            // again (a swap in between is refused there, `None`).
            Ok(_) => match pill_watchdog::try_sync_file_delta_kept(&src_before, &dst) {
                Ok(Some((_, copy))) => Some(copy),
                Ok(None) => None,
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
                Err(err) => return Err(err),
            },
            // Gone: made again whole.
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
            Err(err) => return Err(err),
        };
        let copy = match patched {
            Some(copy) => copy,
            None => fresh_warm_copy(src, &dst)?,
        };
        // Looked up again by name: a file put in `src`'s place meanwhile
        // has another stamp, and the old one's descriptor stays open.
        let src_after = open_live_readonly(src)?;
        let after = pill_watchdog::FileStamp::of_file(&src_after)?;
        let held = match pin {
            Ok(pin) if before == after => {
                pins.pins.push(pin);
                true
            }
            // Held, and its file changed all the same: let go.
            Ok(_) => {
                eprintln!("pill-hub: warm snapshot: {name} is not held for the swap (its file changed while its copy was patched): what changes of it is found by reading it whole while the hub is down");
                false
            }
            // Why was said above.
            Err(_) => false,
        };
        let len = copy.metadata()?.len();
        let header_100b_hex = pill_watchdog::header_100b_hex_of_file(&copy)?;
        drop(copy);
        manifest.files.insert(name, pill_watchdog::WarmEntry { len, header_100b_hex, pinned: held, stamp: held.then_some(before) });
    }
    pill_watchdog::write_warm_manifest(dir, &manifest)?;
    Ok(pins)
}

/// The warm copy `dst` of `src` made again from nothing: whatever is at
/// `dst` goes first, never followed (a link goes, not what it names; a
/// second name goes, not the file), then [`warm_copy`]. Answers the
/// descriptor the copy was written on.
fn fresh_warm_copy(src: &Path, dst: &Path) -> std::io::Result<std::fs::File> {
    let gone = match std::fs::symlink_metadata(dst) {
        Ok(meta) if meta.is_dir() => std::fs::remove_dir_all(dst),
        Ok(_) => std::fs::remove_file(dst),
        Err(err) => Err(err),
    };
    match gone {
        Ok(()) => {}
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(err),
    }
    warm_copy_kept(src, dst, &std::sync::atomic::AtomicU64::new(0))
}

/// The folder a live database is in, as named (the current folder, `.`,
/// for a bare name).
fn live_dir(src: &Path) -> &Path {
    src.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."))
}

/// Deletes a warm snapshot's folder, never a live database's, as the
/// watchdog's sweeps of stale warm folders do
/// ([`pill_watchdog::remove_folder_aside`]): a link put there goes (not
/// what it names); a folder is renamed aside first, then deleted. One that
/// is a mount point, a live database's own folder or one holding it
/// (mounted over it, or named so), or one that cannot be renamed aside, is
/// left as it is, with a word, and the sweeps leave it too. Where that
/// cannot be told (a folder that cannot be looked up), it is left too.
fn remove_warm_dir(dir: &Path, live: &[PathBuf]) {
    let live: Vec<&Path> = live.iter().map(PathBuf::as_path).collect();
    if let Err(err) = pill_watchdog::remove_folder_aside(dir, &live) {
        eprintln!("pill-hub: a warm snapshot: {err}");
    }
}

/// What a name is by itself, never through a link (`lstat`): a plain file
/// or not, how many names its file has, and its device and inode (on
/// Windows its volume and file index, as `pill_watchdog::FileStamp` says
/// them).
struct OwnName {
    is_file: bool,
    links: u64,
    id: (u64, u64),
}

#[cfg(unix)]
fn own_name(path: &Path) -> std::io::Result<OwnName> {
    use std::os::unix::fs::MetadataExt;
    let meta = std::fs::symlink_metadata(path)?;
    Ok(OwnName { is_file: meta.file_type().is_file(), links: meta.nlink(), id: (meta.dev(), meta.ino()) })
}

/// On Windows a link or junction is a reparse point: never a plain file.
#[cfg(windows)]
fn own_name(path: &Path) -> std::io::Result<OwnName> {
    let meta = std::fs::symlink_metadata(path)?;
    let info = crate::win_os::FileInfo::at(path)?;
    Ok(OwnName { is_file: meta.file_type().is_file(), links: u64::from(info.links), id: (u64::from(info.volume_serial), info.file_index) })
}

/// Whether `a` and `b` name the very same folder (on Windows, the same
/// volume and file index, each followed through links), however either is
/// spelled or reached.
#[cfg(windows)]
fn same_dir(a: &Path, b: &Path) -> std::io::Result<bool> {
    Ok(crate::win_os::FileInfo::following(a)?.same_file(&crate::win_os::FileInfo::following(b)?))
}

/// Whether `a` and `b` name the very same folder (device and inode, each
/// followed through links: `stat`, which opens nothing), however either is
/// spelled or reached.
#[cfg(unix)]
fn same_dir(a: &Path, b: &Path) -> std::io::Result<bool> {
    use std::os::unix::fs::MetadataExt;
    let (a, b) = (std::fs::metadata(a)?, std::fs::metadata(b)?);
    Ok((a.dev(), a.ino()) == (b.dev(), b.ino()))
}

/// Runs the new hub's `self-check` before the swap: it must say the
/// version it is, read this hub's record's schema, and speak frames the
/// nodes connected now speak.
pub async fn self_check(staged: &Path, version: &str, data: &Path) -> Result<(), HubFailure> {
    let out = tokio::time::timeout(
        Duration::from_secs(120),
        tokio::process::Command::new(staged.join("pill-hub")).args(["self-check", "--verify-abi", "--verify-schema", "--data"]).arg(data).output(),
    )
    .await
    .map_err(|_| (FailureCode::StartFailed, "the new hub's self-check did not answer within two minutes".to_owned()))?
    .map_err(|err| (FailureCode::StartFailed, format!("the new hub did not run: {err}")))?;
    let said: Value = serde_json::from_slice(&out.stdout).map_err(|_| (FailureCode::StartFailed, format!("the new hub's self-check said: {}", String::from_utf8_lossy(&out.stdout).trim())))?;
    if !out.status.success() || said["ok"] != true {
        return Err((FailureCode::Incompatible, format!("the new hub's self-check refused: {}", said["error"].as_str().unwrap_or("no reason given"))));
    }
    if !same_version(said["version"].as_str().unwrap_or_default(), version) {
        return Err((FailureCode::Incompatible, format!("the new hub says it is {}, not {version}", said["version"])));
    }
    Ok(())
}

/// What the hub's `self-check` answers: its version, the record schema
/// it reads and whether it reads this hub's, and its node-line range.
pub fn self_check_report(data: Option<&Path>) -> Value {
    let version = std::env::var("PILL_APP_VERSION").ok().filter(|v| !v.trim().is_empty()).unwrap_or_else(crate::config::built_version);
    let version = crate::release::release_version(&version);
    let schema = pill_record::CURRENT_SCHEMA_VERSION;
    let wire = [pill_proto::wire::WIRE_MIN_VERSION, pill_proto::wire::WIRE_VERSION];
    let mut error = None;
    let mut record_schema = None;
    if let Some(data) = data {
        let path = data.join("record.db");
        if path.exists() {
            match rusqlite::Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY) {
                Ok(conn) => match pill_record::user_version(&conn) {
                    Ok(found) => {
                        record_schema = Some(found);
                        if found > schema {
                            error = Some(format!("the record is at schema {found}; this build reads up to {schema}"));
                        }
                    }
                    Err(err) => error = Some(format!("the record's schema: {err}")),
                },
                Err(err) => error = Some(format!("the record: {err}")),
            }
        }
    }
    json!({ "ok": error.is_none(), "version": version, "schema_version": schema, "record_schema": record_schema, "wire": wire, "error": error })
}

/// Who reads updates: the member and the hub (`true`: every node), or a
/// thread of theirs (`false`: the machines `places.list` shows it).
async fn updates_reader(record: &Record, actor: &Actor) -> Result<bool, String> {
    match actor {
        Actor::Member { .. } | Actor::Hub => Ok(true),
        Actor::Thread { thread } => {
            let id = thread.clone();
            let found = record.read(move |store| store.find::<Thread>(id.as_str())).await.map_err(|err| err.to_string())?;
            if found.is_none() {
                return Err("the calling thread does not exist".into());
            }
            Ok(false)
        }
        _ => Err("updates are read by the member and their threads".into()),
    }
}

/// `fleet.check`: a look for a release now ([`Fleet::check_now`]), by the
/// member or a thread of theirs, as `fleet.status` is read.
pub async fn check(record: &Record, with: &crate::registry::ReadWith<'_>, actor: &Actor, args: Value) -> Result<Value, String> {
    updates_reader(record, actor).await?;
    let _: pill_proto::fleet::FleetCheckArgs = crate::tool_args::from_args(if args.is_null() { json!({}) } else { args }).map_err(|err| format!("the arguments of `fleet.check`: {err}"))?;
    let fleet = with.places.and_then(|p| p.fleet.get()).ok_or("this hub does not look for releases")?;
    Ok(fleet.check_now().await)
}

/// The read beside the reads: `fleet.status`. The member's and the
/// hub's, and a thread's, which sees what `places.list` shows it: the
/// machines its work reaches, never a sandbox's node, and the start of a
/// long release's notes ([`bound_notes`]).
pub async fn status(record: &Record, with: &crate::registry::ReadWith<'_>, actor: &Actor, args: Value) -> Result<Value, String> {
    let mut said = status_whole(record, with, actor, args).await?;
    if matches!(actor, Actor::Thread { .. }) {
        bound_notes(&mut said);
    }
    Ok(said)
}

/// The most bytes, as sent, of the notes of the update offered a thread's
/// `fleet.status` says.
const NOTES_TOLD_BYTES: usize = 512;

/// The notes of the update offered (`available`), and those of the desktop
/// app's (`desktop_update`), held to [`NOTES_TOLD_BYTES`]: the first with how long they were (`notes_bytes`) and that
/// they were cut (`notes_truncated`): neither where they fit.
fn bound_notes(said: &mut Value) {
    if let Some(Value::String(notes)) = said.pointer_mut("/desktop_update/release_notes") {
        if let (cut, true) = crate::projection::truncate_json_bytes(notes, NOTES_TOLD_BYTES) {
            *notes = cut;
        }
    }
    let Some(notes) = said.pointer("/available/notes").and_then(Value::as_str) else { return };
    let (whole, (cut, true)) = (notes.len(), crate::projection::truncate_json_bytes(notes, NOTES_TOLD_BYTES)) else { return };
    let available = &mut said["available"];
    available["notes"] = json!(cut);
    available["notes_bytes"] = json!(whole);
    available["notes_truncated"] = json!(true);
}

/// [`status`], its notes whole whoever reads.
async fn status_whole(record: &Record, with: &crate::registry::ReadWith<'_>, actor: &Actor, args: Value) -> Result<Value, String> {
    updates_reader(record, actor).await?;
    let args: pill_proto::fleet::FleetStatusArgs = crate::tool_args::from_args(if args.is_null() { json!({}) } else { args }).map_err(|err| format!("the arguments of `fleet.status`: {err}"))?;
    if let Some(fleet) = with.places.and_then(|p| p.fleet.get()) {
        let told = crate::targets::machines_told(record, actor).await?;
        return Ok(fleet.status(&args, told.as_ref()).await);
    }
    let ws = record.read(|store| store.find::<Workspace>(WORKSPACE_KEY)).await.map_err(|err| err.to_string())?.ok_or("no workspace")?;
    Ok(json!({
        "running": ws.hub_version,
        "channel": ws.release_channel,
        "available": ws.update_available,
        "rollout": ws.fleet,
        "hub": HubEntry::default(),
        "nodes": [],
        "total": 0,
        "artifacts": { "fetches": {} },
        "checked_at": null,
        "check_code": null,
        // No hub's fleet to ask: the app's default, the track switcher hidden.
        "redpill_enabled": false,
        "auto_update": ws.auto_update,
        "auto_update_schedule": ws.auto_update_schedule,
        "auto_update_download": ws.auto_update_download,
        "download": null,
    }))
}

/// The minute after midnight at `now` where auto-update's schedule is read:
/// its own zone, else the workspace's.
fn schedule_minute(ws: &Workspace, now: Millis) -> u16 {
    crate::notifications::local_minute(now, ws.auto_update_schedule.timezone.as_deref().unwrap_or(&ws.timezone))
}

/// What auto-update starts of the update offered now (`available`, on
/// `channel`): None while it is off, its schedule is not open at
/// `local_minute` ([`schedule_minute`]), nothing is offered, the release
/// interrupts threads under `non_interrupting`, a rollout is under way,
/// the same offer's rollout halted, was cancelled or is done (the member
/// resumes or starts that one), or the offer updates the hub alone on a
/// hub that does not swap itself (`hub_swaps_self` false: the desktop app
/// updates it, or no `pill-watchdog` runs it), which would start a rollout
/// with nothing to do. An update of the hub that is no longer newer than
/// the hub runs (`hub_running`: a look that would say so has not come, as
/// with the checks off) is never tried: `check_start` would refuse it.
///
/// The same release is told by [`same_version`] (a `+build` aside), as the
/// rest of the rollout is; the record keys its own check on the version as
/// said (`v` aside). The hub's is the looser match, so it never starts what
/// the record's loop guard would let through again.
#[allow(clippy::too_many_arguments)]
pub fn auto_start_of(
    mode: AutoUpdate,
    available: Option<&UpdateAvailable>,
    channel: &str,
    rollout: Option<&FleetRollout>,
    hub_swaps_self: bool,
    hub_running: &str,
    schedule: &AutoUpdateSchedule,
    local_minute: u16,
) -> Option<FleetAutoStart> {
    let available = available?;
    if !schedule.allows_now(local_minute) {
        return None;
    }
    match mode {
        AutoUpdate::Off => return None,
        AutoUpdate::NonInterrupting if available.interrupts_threads => return None,
        AutoUpdate::NonInterrupting | AutoUpdate::All => {}
    }
    let version = available.version.trim().trim_start_matches('v').to_owned();
    if version.is_empty() {
        return None;
    }
    let include_hub = available.updates_hub;
    if include_hub && parsed(&version) <= parsed(hub_running) {
        return None;
    }
    if let Some(rollout) = rollout {
        match rollout.state {
            RolloutState::Rolling | RolloutState::Paused => return None,
            RolloutState::Halted | RolloutState::Cancelled | RolloutState::Done => {
                if same_version(&rollout.target_version, &version) && rollout.channel == channel && rollout.include_hub == include_hub {
                    return None;
                }
            }
        }
    }
    if available.updates_hub && !available.updates_nodes && !hub_swaps_self {
        return None;
    }
    Some(FleetAutoStart { version, channel: channel.to_owned(), include_hub })
}

/// How often the hub looks for a release on `channel` by itself: the
/// override (`PILL_HUB_RELEASE_CHECK_MS`, any channel alike, 0 never) when
/// set, else ten minutes on `redpill` and six hours on `stable` (and any
/// other).
pub fn check_every_ms_for(channel: &str, override_ms: Option<u64>) -> u64 {
    match override_ms {
        Some(every) => every,
        None if channel == pill_proto::fleet::REDPILL_CHANNEL => REDPILL_CHECK_MS,
        None => STABLE_CHECK_MS,
    }
}

/// How long after the last of `failures` failed looks in a row the hub looks
/// again by itself: [`CHECK_RETRY_SCHEDULE_MS`], never longer than
/// `check_every_ms`, the interval after a look that got an answer.
pub fn check_retry_ms_for(failures: u32, check_every_ms: u64) -> u64 {
    let step = (failures.max(1) as usize - 1).min(CHECK_RETRY_SCHEDULE_MS.len() - 1);
    CHECK_RETRY_SCHEDULE_MS[step].min(check_every_ms)
}

/// Ticks the rollout, and looks for a release now and then: every ten
/// minutes on `redpill`, six hours on `stable` (`PILL_HUB_RELEASE_CHECK_MS`
/// for any channel; 0 never, as `Config::at` defaults to), sooner after a
/// look that failed ([`check_retry_ms_for`]), and at the next tick after the
/// workspace switched tracks. The look runs beside the rollout, never in its
/// way: a release server slow to answer never holds a step, a wake or a
/// cancel.
pub fn run(fleet: Arc<Fleet>) -> tokio::task::JoinHandle<()> {
    let tick = Duration::from_millis(std::env::var("PILL_HUB_FLEET_TICK_MS").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(1000).max(10));
    tokio::spawn(async move {
        fleet.settle_hub();
        let mut every = tokio::time::interval(tick);
        every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut looking: Option<tokio::task::JoinHandle<()>> = None;
        loop {
            tokio::select! {
                _ = every.tick() => {}
                () = fleet.wake.notified() => {}
            }
            // The tick reads the workspace: the channel it follows is seen
            // there, for the look's due check after it.
            fleet.tick().await;
            if !fleet.checks_off() && looking.as_ref().is_none_or(tokio::task::JoinHandle::is_finished) && fleet.check_due(tokio::time::Instant::now()) {
                let fleet = fleet.clone();
                looking = Some(tokio::spawn(async move { fleet.check_if_due().await }));
            }
        }
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Every check of the release's app, each failing the update by itself.
    #[cfg(unix)]
    #[tokio::test]
    async fn the_nodes_app_goes_in_only_signed_as_the_installed_one_and_with_a_node_that_runs() {
        let dir = crate::node_app::tests::Scratch::new("fits");
        let codesign = dir.codesign();
        let app = dir.app("share", "TEAM");
        let staged = dir.0.join("staged");
        let node = "staged/PillNode.app/Contents/MacOS/pill-node";
        let ran = dir.0.join("ran");
        let says = |what: &str| {
            format!(
                "#!/bin/sh\n[ \"$*\" = --version ] || exit 9\necho >>'{}'\n{what}\n",
                ran.display()
            )
        };
        let good = says("echo 'pill-node v0.2.0+1a2b3c4 (engine 9.9.9)'");

        let fits = |codesign| node_app_fits(codesign, &staged, &app, "0.2.0");
        let (code, why) = fits(None).await.unwrap_err();
        assert!(
            code == FailureCode::SwapFailed && why.contains("holds no PillNode.app"),
            "{code:?}: {why}"
        );

        // (who signed the release's, what its node does, the code, the reason)
        for (signer, text, code, why) in [
            ("OTHER", &good, FailureCode::SwapFailed, "another signer's"),
            (
                "broken",
                &good,
                FailureCode::SwapFailed,
                "not signed as it should be",
            ),
            (
                "TEAM",
                &says("echo broken >&2; exit 3"),
                FailureCode::StartFailed,
                "broken",
            ),
            (
                "TEAM",
                &says("echo 'pill-node 0.2.0'; exit 1"),
                FailureCode::StartFailed,
                "did not say its version",
            ),
            (
                "TEAM",
                &says("echo 'pill-node 0.1.0 (engine 0.2.0)'"),
                FailureCode::Incompatible,
                "not 0.2.0",
            ),
            ("TEAM", &says(":"), FailureCode::Incompatible, "not 0.2.0"),
        ] {
            dir.app("staged", signer);
            dir.program(node, text);
            let _ = std::fs::remove_file(&ran);
            let (said, reason) = fits(Some(&codesign)).await.unwrap_err();
            assert!(
                said == code && reason.contains(why),
                "{signer}, {text}: {said:?}: {reason}"
            );
            assert_eq!(
                ran.exists(),
                signer == "TEAM",
                "run only once its signature holds: {signer}"
            );
        }
        dir.app("staged", "TEAM");
        dir.program(node, &good);
        assert_eq!(fits(Some(&codesign)).await, Ok(()));
        assert_eq!(fits(None).await, Ok(()), "no codesign on this system");

        // One that never answers.
        let stuck = dir.program("stuck", "#!/bin/sh\nexec sleep 60\n");
        let (code, why) = node_self_check(&stuck, "0.2.0", Duration::from_millis(200))
            .await
            .unwrap_err();
        assert!(
            code == FailureCode::StartFailed && why.contains("did not say its version in"),
            "{code:?}: {why}"
        );
    }

    /// The relay's answer to one fetch: its status and body.
    async fn fetched(fleet: &Arc<Fleet>, keys: &Arc<crate::keys::Keys>, record: &Record, auth: Option<(&NodeId, &str)>) -> (u16, String) {
        fetched_held(fleet, keys, record, auth, true).await.0
    }

    /// [`fetched`], of a connection still let in or not (`free`), and whether
    /// it was asked to be.
    async fn fetched_held(fleet: &Arc<Fleet>, keys: &Arc<crate::keys::Keys>, record: &Record, auth: Option<(&NodeId, &str)>, free: bool) -> ((u16, String), bool) {
        let (all, asked) = answered_held("pill-9.9.9-linux-x86_64.tar.gz", fleet, keys, record, auth, free).await;
        (status_and_body(&all), asked)
    }

    async fn fetched_file(name: &str, fleet: &Arc<Fleet>, keys: &Arc<crate::keys::Keys>, record: &Record, auth: Option<(&NodeId, &str)>) -> (u16, String) {
        status_and_body(&answered(name, fleet, keys, record, auth).await)
    }

    fn status_and_body(all: &str) -> (u16, String) {
        let status = all.split(' ').nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
        (status, all.split("\r\n\r\n").nth(1).unwrap_or_default().to_owned())
    }

    /// The relay's whole answer, its head and all.
    async fn answered(name: &str, fleet: &Arc<Fleet>, keys: &Arc<crate::keys::Keys>, record: &Record, auth: Option<(&NodeId, &str)>) -> String {
        answered_held(name, fleet, keys, record, auth, true).await.0
    }

    /// [`answered`], of a connection still let in or not (`free`), and
    /// whether it was asked to be.
    async fn answered_held(name: &str, fleet: &Arc<Fleet>, keys: &Arc<crate::keys::Keys>, record: &Record, auth: Option<(&NodeId, &str)>, free: bool) -> (String, bool) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = listener.local_addr().unwrap();
        let (fleet, keys, record) = (fleet.clone(), keys.clone(), record.clone());
        let serving = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut asked = false;
            fleet
                .relay(stream, &keys, Some(&record), || {
                    asked = true;
                    free
                })
                .await;
            asked
        });
        let mut stream = tokio::net::TcpStream::connect(at).await.unwrap();
        let auth = auth.map(|(id, key)| format!("authorization: Pill-Node {id} {key}\r\n")).unwrap_or_default();
        let request = format!("GET /fleet/artifact/{name} HTTP/1.1\r\nhost: hub\r\n{auth}connection: close\r\n\r\n");
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut all = Vec::new();
        stream.read_to_end(&mut all).await.unwrap();
        let asked = serving.await.unwrap();
        (String::from_utf8_lossy(&all).into_owned(), asked)
    }

    #[tokio::test]
    async fn the_relay_serves_a_paired_node_and_refuses_one_revoked_in_the_record_though_the_nodes_held_say_it_is_live() {
        use crate::nodes::door_tests::{revoke, scratch, stranger, with_a_node, KEY};
        let dir = scratch("relay-revoked");
        let keys = Arc::new(crate::keys::Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
        let (record, owner, node, _transcripts) = with_a_node(&dir).await;
        std::fs::create_dir_all(dir.join("fleet")).unwrap();
        pill_release::keys::test::seed_trust(&dir.join("fleet")).unwrap();
        let fleet = Fleet::new(&dir.join("fleet"), "0.1.0");

        // Let in (read on the fetch, never read before): past the check,
        // to a file this hub does not hold.
        let (status, body) = fetched(&fleet, &keys, &record, Some((&node, KEY))).await;
        assert_eq!((status, body.as_str()), (404, "not a release file this hub holds"));
        assert_eq!(fetched(&fleet, &keys, &record, Some((&node, "not its key"))).await.0, 401);
        assert_eq!(fetched(&fleet, &keys, &record, Some((&stranger(), KEY))).await.0, 401);
        assert_eq!(fetched(&fleet, &keys, &record, None).await.0, 401);
        // It keeps its place among the strangers until its key is checked:
        // let in with a good one alone, and sent nothing where that came too
        // late.
        assert!(fetched_held(&fleet, &keys, &record, Some((&node, KEY)), true).await.1);
        assert!(!fetched_held(&fleet, &keys, &record, Some((&node, "not its key")), true).await.1);
        assert!(!fetched_held(&fleet, &keys, &record, None, true).await.1);
        assert_eq!(fetched_held(&fleet, &keys, &record, Some((&node, KEY)), false).await, ((0, String::new()), true));
        // What proves where a release it holds was built, for a paired node alone.
        let held = kept_release(&fleet.data, "9.9.9");
        // As it was signed: `kept_release` names files in it after.
        std::fs::write(held.join("manifest.json"), signed_redpill("9.9.9", 1, "9.9.9", u64::MAX / 2).0).unwrap();
        std::fs::write(held.join(pill_release::slsa::BUNDLE), b"the bundle").unwrap();
        fleet.releases.stored_release("9.9.9", "redpill").expect("held");
        let bundle = format!("v9.9.9/{}", pill_release::slsa::BUNDLE);
        assert_eq!(fetched_file(&bundle, &fleet, &keys, &record, Some((&node, KEY))).await, (200, "the bundle".to_owned()));
        assert_eq!(fetched_file(&bundle, &fleet, &keys, &record, None).await.0, 401);
        // Each as what it is: a signature is text, the rest JSON.
        let signature = format!("{}.sig", pill_release::slsa::ROOT_UPDATE);
        std::fs::write(held.join(pill_release::slsa::ROOT_UPDATE), b"{}").unwrap();
        std::fs::write(held.join(&signature), b"-----BEGIN").unwrap();
        for (name, kind) in [(bundle, "application/json"), (format!("v9.9.9/{signature}"), "text/plain")] {
            let head = answered(&name, &fleet, &keys, &record, Some((&node, KEY))).await.to_ascii_lowercase();
            assert!(head.starts_with("http/1.1 200") && head.contains(&format!("content-type: {kind}\r\n")), "{head}");
        }

        // Revoked in the record with no read after: what is held says live,
        // the relay believes the record.
        revoke(&record, &owner, &node).await;
        assert!(matches!(keys.admits(&node, KEY), crate::keys::Admit::Yes { .. }), "what is held is stale");
        assert_eq!(fetched(&fleet, &keys, &record, Some((&node, KEY))).await.0, 401);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn the_relay_tells_a_node_it_cannot_check_to_try_again_never_that_it_is_not_paired() {
        use crate::nodes::door_tests::{scratch, with_a_node, KEY};
        let dir = scratch("relay-unreadable");
        let keys = Arc::new(crate::keys::Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
        let (_live, _owner, node, _transcripts) = with_a_node(&dir).await;
        let fleet = Fleet::new(&dir.join("fleet"), "0.1.0");
        let stopped = Record::stopped();
        let (status, body) = fetched(&fleet, &keys, &stopped, Some((&node, KEY))).await;
        assert_eq!(status, 503, "{body}");
        assert!(!keys.current());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn waves_are_a_canary_then_ten_then_twenty_five_percent_then_the_rest() {
        assert_eq!(wave_sizes(0), [0, 0, 0, 0]);
        assert_eq!(wave_sizes(1), [1, 0, 0, 0]);
        assert_eq!(wave_sizes(4), [1, 1, 1, 1]);
        assert_eq!(wave_sizes(10), [1, 1, 3, 5]);
        assert_eq!(wave_sizes(300), [2, 30, 75, 193]);
        for n in 0..1000 {
            assert_eq!(wave_sizes(n).iter().sum::<usize>(), n);
        }
    }

    #[test]
    fn a_node_family_is_read_from_its_system() {
        assert_eq!(os_family("macOS 27"), "macos");
        assert_eq!(os_family("Ubuntu 24.04"), "linux");
        assert_eq!(os_family("Windows 11"), "windows");
    }

    #[test]
    fn a_failure_to_have_the_release_waits_longer_each_time_up_to_five_minutes() {
        assert_eq!(backoff_ms(1), 1_000);
        assert_eq!(backoff_ms(2), 2_000);
        assert_eq!(backoff_ms(5), 16_000);
        assert_eq!(backoff_ms(9), 256_000);
        assert_eq!(backoff_ms(10), BACKOFF_MOST_MS);
        assert_eq!(backoff_ms(u32::MAX), BACKOFF_MOST_MS);
    }

    #[test]
    fn a_version_past_the_target_is_never_told_to_go_back() {
        assert!(at_or_past("0.2.0", "0.2.0"));
        assert!(at_or_past("0.2.0-1a2b3c4d5e6f", "0.2.0"));
        assert!(at_or_past("0.3.0", "0.2.0"));
        assert!(!at_or_past("0.1.9", "0.2.0"));
        assert!(!at_or_past("", "0.2.0"));
    }

    #[test]
    fn a_release_is_the_hubs_alone_only_when_it_says_so_and_jumps_no_node_change() {
        assert!(hub_only(Some(false), "", "0.1.0"));
        assert!(hub_only(Some(false), "0.1.0", "0.1.0"));
        assert!(hub_only(Some(false), "0.1.0", "0.1.1"));
        assert!(!hub_only(Some(false), "0.1.1", "0.1.0"), "the hub jumps a node change");
        assert!(!hub_only(Some(true), "", "0.1.0"));
        assert!(!hub_only(None, "", "0.1.0"), "a manifest that says nothing interrupts");
        // A pin kept before the fields were: read as interrupting.
        let old: Pinned = serde_json::from_value(json!({ "version": "0.2.0", "manifest": "", "signatures": [], "sha256": "" })).unwrap();
        assert_eq!((old.interrupts_threads, old.node_version.as_str()), (None, ""));
        assert!(!old.hub_only("0.1.0"));
    }

    /// A folder of its own under the system's temporary one.
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pill-fleet-{name}-{}-{}", std::process::id(), crate::now_ms()));
        std::fs::create_dir_all(dir.join("upgrade")).unwrap();
        dir
    }

    fn swapping(fleet: &Fleet, target: &str) {
        let mut book = fleet.lock();
        book.target = target.into();
        book.hub = HubEntry { state: NodeUpdateState::Swapping, code: None, at: crate::now_ms() - 5_000, halted: false, progress: None, detail: None };
    }

    #[test]
    fn a_swap_the_watchdog_refused_or_made_of_another_version_fails_the_hub() {
        for (last, state, code) in [
            (json!({ "from": "0.1.0", "to": "0.2.0", "result": "refused", "reason": "the new hub's self-check failed" }), NodeUpdateState::Failed, Some(FailureCode::SwapFailed)),
            (json!({ "from": "0.1.0", "to": "0.1.5", "result": "done", "reason": "" }), NodeUpdateState::Failed, Some(FailureCode::SwapFailed)),
            (json!({ "from": "0.1.0", "to": "0.2.0", "result": "rolled_back", "reason": "not healthy" }), NodeUpdateState::RolledBack, Some(FailureCode::StartFailed)),
            (json!({ "from": "0.1.0", "to": "0.2.0", "result": "done", "reason": "" }), NodeUpdateState::Done, None),
        ] {
            let dir = scratch("settle");
            let fleet = Fleet::new(&dir, "0.1.0");
            swapping(&fleet, "0.2.0");
            std::fs::write(dir.join("upgrade/last.json"), last.to_string()).unwrap();
            fleet.settle_hub();
            let hub = fleet.lock().hub.clone();
            assert_eq!((hub.state, hub.code), (state, code), "{last}");
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// Why the watchdog rolled the hub back is kept with its part and said
    /// where the rollout halts; a reason in any other words (a path, an OS
    /// error) is neither, and the halt says no more than it knows.
    #[test]
    fn a_hub_rolled_back_says_why_but_never_a_path_or_an_error() {
        let body = json!({ "status": 503, "ok": false, "phase": "healthy", "version": "0.2.0", "gateway_upgrade": "draining", "local_node": true, "runner": "stalled", "runner_lag_ms": 60_186, "runner_rev_lag": 3 });
        let stalled = "/healthz said status 503, phase healthy, gateway_upgrade draining, runner stalled, runner_lag_ms 60186, runner_rev_lag 3 while the gateway was draining";
        for (reason, detail) in [
            (format!("/healthz said {body} while the gateway was draining"), Some(stalled)),
            ("it exited (101) before it was healthy".to_owned(), Some("it exited (101) before it was healthy")),
            ("the swap: /home/ada/.pill/bin/pill-hub: Permission denied (os error 13)".to_owned(), None),
        ] {
            let dir = scratch("rolled-back-why");
            let fleet = Fleet::new(&dir, FROM);
            swapping(&fleet, TO);
            std::fs::write(dir.join("upgrade/last.json"), json!({ "from": FROM, "to": TO, "result": "rolled_back", "reason": reason }).to_string()).unwrap();
            fleet.settle_hub();
            let hub = fleet.lock().hub.clone();
            assert_eq!((hub.state, hub.code, hub.detail.as_deref()), (NodeUpdateState::RolledBack, Some(FailureCode::StartFailed), detail), "{reason}");
            let said = serde_json::to_value(&hub).unwrap();
            assert_eq!(said.get("detail").and_then(Value::as_str), detail, "{said}");
            assert_eq!(serde_json::from_value::<HubEntry>(said).unwrap(), hub, "kept in the book as it is");

            let (rollout, mut book) = hub_turn();
            book.hub = hub;
            let (_, progress) = hub_step(&mut book, &rollout, crate::now_ms());
            assert_eq!((progress.state, progress.halted_code), (RolloutState::Halted, Some(FailureCode::StartFailed)));
            let why = detail.unwrap_or("its new version did not start, or did not stay healthy");
            assert_eq!(progress.halted, Some(format!("The hub's update was rolled back: {why}")));
            assert_eq!(book.hub.detail.as_deref(), detail, "still said once the rollout has halted");
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// A rollback that did not put every database back says so where the
    /// rollout halts, with the snapshot kept, whether or not its reason can
    /// be shown; never the OS error.
    #[test]
    fn a_hub_rolled_back_in_part_says_so_and_names_the_snapshot_kept() {
        let left = "not every database was put back; the databases from before the update are kept in backups/pre-0.2.0";
        for (reason, detail) in [("/healthz said nothing", format!("/healthz said nothing; {left}")), ("the swap: /home/ada/x: denied", left.to_owned())] {
            let dir = scratch("rolled-back-in-part");
            let fleet = Fleet::new(&dir, FROM);
            swapping(&fleet, TO);
            std::fs::create_dir_all(dir.join("backups/pre-0.2.0")).unwrap();
            let last = json!({ "from": FROM, "to": TO, "result": "rolled_back", "reason": reason, "problems": ["the databases: No space left on device (os error 28)"], "snapshots": [dir.join("backups/pre-0.2.0")] });
            std::fs::write(dir.join("upgrade/last.json"), last.to_string()).unwrap();
            fleet.settle_hub();
            let hub = fleet.lock().hub.clone();
            assert_eq!((hub.state, hub.detail.as_deref()), (NodeUpdateState::RolledBack, Some(detail.as_str())));
            assert_eq!(fleet.hub_shown(hub.clone(), TO), hub);
            // Gone since the hub started: no longer said to be kept, though
            // the book still names it.
            std::fs::remove_dir_all(dir.join("backups/pre-0.2.0")).unwrap();
            let gone = detail.strip_suffix("; the databases from before the update are kept in backups/pre-0.2.0").unwrap();
            assert_eq!(fleet.hub_shown(hub.clone(), TO).detail.as_deref(), Some(gone));
            let (rollout, mut book) = hub_turn();
            book.hub = hub;
            let (_, progress) = hub_step(&mut book, &rollout, crate::now_ms());
            assert_eq!(progress.halted, Some(format!("The hub's update was rolled back: {detail}")));
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// The snapshot a rollback left is shown until an update goes through,
    /// not only until the next one is refused, and only while it is there.
    #[tokio::test]
    async fn a_snapshot_a_rollback_left_is_shown_until_an_update_goes_through() {
        let dir = scratch("left-shown");
        let fleet = Fleet::new(&dir, FROM);
        swapping(&fleet, TO);
        let says = |last: Value| std::fs::write(dir.join("upgrade/last.json"), last.to_string()).unwrap();
        let args = pill_proto::fleet::FleetStatusArgs::default();
        std::fs::create_dir_all(dir.join("backups/pre-0.1.9")).unwrap();
        let last = |result: &str, reason: &str| json!({ "from": FROM, "to": TO, "result": result, "reason": reason, "problems": [], "snapshots": [dir.join("backups/pre-0.1.9")] });
        let refused = last("refused", "the new hub's self-check failed");
        says(refused.clone());
        fleet.settle_hub();
        let hub = fleet.lock().hub.clone();
        assert_eq!((hub.state, hub.code), (NodeUpdateState::Failed, Some(FailureCode::SwapFailed)));
        let left = "an earlier rollback did not finish cleanly; the databases from before the update are kept in backups/pre-0.1.9";
        // Why the same update was rolled back before is not why it is where
        // it is now, tried again: said only while it is rolled back.
        let why = "it exited (1) before it was healthy";
        for last in [last("rolled_back", why), refused] {
            says(last.clone());
            for state in [NodeUpdateState::Failed, NodeUpdateState::Staging, NodeUpdateState::Current] {
                let shown = fleet.hub_shown(HubEntry { state, ..hub.clone() }, TO);
                assert_eq!((shown.state, shown.detail.as_deref()), (state, Some(left)), "{last}");
            }
            let back = fleet.hub_shown(HubEntry { state: NodeUpdateState::RolledBack, ..hub.clone() }, TO);
            assert_eq!(back.detail, Some(if last["result"] == "rolled_back" { format!("{why}; {left}") } else { left.to_owned() }), "{last}");
        }
        assert_eq!(fleet.status(&args, None).await["hub"]["detail"], json!(left));
        // Copied elsewhere and deleted by hand: not said to be kept.
        std::fs::remove_dir_all(dir.join("backups/pre-0.1.9")).unwrap();
        assert_eq!(fleet.status(&args, None).await["hub"]["detail"], json!("an earlier rollback did not finish cleanly"));
        // One that left no snapshot, then an update refused.
        says(json!({ "from": FROM, "to": TO, "result": "refused", "reason": "no version", "problems": [], "unclean": true }));
        assert_eq!(fleet.status(&args, None).await["hub"]["detail"], json!("an earlier rollback did not finish cleanly"));

        says(json!({ "from": FROM, "to": TO, "result": "done", "reason": "" }));
        assert_eq!(fleet.hub_shown(hub, TO).detail, None);
        assert!(fleet.status(&args, None).await["hub"].get("detail").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_hub_rolled_back_after_it_marked_itself_done_is_rolled_back() {
        let dir = scratch("done-then-back");
        let fleet = Fleet::new(&dir, "0.1.0");
        {
            let mut book = fleet.lock();
            book.target = "0.2.0".into();
            book.hub = HubEntry { state: NodeUpdateState::Done, code: None, at: crate::now_ms() - 5_000, halted: false, progress: None, detail: None };
        }
        let last = json!({ "from": "0.1.0", "to": "0.2.0", "result": "rolled_back", "reason": "it died in its probation", "at": crate::now_ms() });
        std::fs::write(dir.join("upgrade/last.json"), last.to_string()).unwrap();
        fleet.settle_hub();
        assert_eq!(fleet.lock().hub.state, NodeUpdateState::RolledBack);
        // Words from before the hub's last change are of another swap.
        let old = json!({ "from": "0.1.0", "to": "0.2.0", "result": "rolled_back", "reason": "", "at": crate::now_ms() - 60_000 });
        std::fs::write(dir.join("upgrade/last.json"), old.to_string()).unwrap();
        swapping(&fleet, "0.2.0");
        fleet.settle_hub();
        assert_eq!(fleet.lock().hub.state, NodeUpdateState::Swapping);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `fleet.status` says whether the app offers the Redpill track: off for
    /// a fleet made as any caller makes one, on only when the hub was told
    /// (`PILL_HUB_REDPILL`); and off from the read with no hub's fleet.
    #[tokio::test]
    async fn fleet_status_says_whether_the_redpill_track_is_offered() {
        let args = pill_proto::fleet::FleetStatusArgs::default();
        let dir = scratch("redpill-off");
        let status = Fleet::new(&dir, "0.1.0").status(&args, None).await;
        assert_eq!(status["redpill_enabled"], json!(false), "{status}");
        assert_eq!(status["channel"], json!("stable"), "{status}");
        let status = Fleet::new(&dir, "0.1.0").with_redpill(false).status(&args, None).await;
        assert_eq!(status["redpill_enabled"], json!(false), "{status}");
        let _ = std::fs::remove_dir_all(&dir);

        let dir = scratch("redpill-on");
        let status = Fleet::new(&dir, "0.1.0").with_redpill(true).status(&args, Some(&HashSet::new())).await;
        assert_eq!(status["redpill_enabled"], json!(true), "{status}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The read with no hub's fleet (`places` unset) answers from the
    /// workspace row alone, the Redpill track not offered.
    #[tokio::test]
    async fn fleet_status_with_no_hubs_fleet_offers_no_redpill_track() {
        let dir = scratch("redpill-fallback");
        let clock = Arc::new(crate::clock::ManualClock::at(1_800_000_000_000));
        let path = dir.join("record.db");
        crate::record::init(&path, "A workspace", "Its owner", clock.as_ref()).unwrap();
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let grouping = crate::transcripts::Grouping { every: Duration::from_millis(5), most: 1_000, backlog: 10_000 };
        let transcripts = crate::transcripts::Transcripts::open(&dir.join("transcripts.db"), grouping, crate::outbox::Outbox::with_bound(64), tx.clone()).unwrap();
        let record = Record::open(&path, transcripts.said().unwrap(), clock, tx, false, pill_proto::DEFAULT_REGISTRY_NUDGE_MS, pill_record::DEFAULT_BOARD_SWEEP_MS).unwrap();
        let with = crate::registry::ReadWith { now: crate::now_ms(), transcripts: None, past: None, places: None, way: None, stores: None, decider: None, outbox: None, shown: pill_proto::Shown::Unsaid };
        let status = status(&record, &with, &Actor::Hub, Value::Null).await.unwrap();
        assert_eq!(status["redpill_enabled"], json!(false), "{status}");
        assert_eq!(status["channel"], json!("stable"), "{status}");
        drop(record);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Wave 24A: a thread's `fleet.status` says the start of a long release's
    /// notes, by their size as sent, how long they were and that they were
    /// cut; notes that fit, or none, as they are. The member's answer is as
    /// it ever was.
    #[tokio::test]
    async fn a_threads_fleet_status_says_the_start_of_long_notes() {
        use crate::projection::json_bytes;
        let dir = scratch("notes-cut");
        let clock = Arc::new(crate::clock::ManualClock::at(1_800_000_000_000));
        let path = dir.join("record.db");
        let owner = crate::record::init(&path, "A workspace", "Its owner", clock.as_ref()).unwrap();
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let grouping = crate::transcripts::Grouping { every: Duration::from_millis(5), most: 1_000, backlog: 10_000 };
        let transcripts = crate::transcripts::Transcripts::open(&dir.join("transcripts.db"), grouping, crate::outbox::Outbox::with_bound(64), tx.clone()).unwrap();
        let record = Record::open(&path, transcripts.said().unwrap(), clock, tx, false, pill_proto::DEFAULT_REGISTRY_NUDGE_MS, pill_record::DEFAULT_BOARD_SWEEP_MS).unwrap();
        let with = crate::registry::ReadWith { now: crate::now_ms(), transcripts: None, past: None, places: None, way: None, stores: None, decider: None, outbox: None, shown: pill_proto::Shown::Unsaid };
        let me = Actor::Member { member: owner };
        let create: pill_proto::command::ThreadCreate = serde_json::from_value(json!({ "title": "Release check" })).unwrap();
        let made = record.apply(pill_proto::Envelope::new("thread", me.clone(), pill_proto::Command::ThreadCreate(create))).await.unwrap();
        let pill_proto::Output::Created { row } = made.output else { panic!("{:?}", made.output) };
        let thread = Actor::Thread { thread: row.id.parse().unwrap() };
        assert!(status(&record, &with, &thread, Value::Null).await.unwrap()["available"].is_null(), "nothing offered");

        let fits = "\"\n".repeat(128);
        let long = "## What's New\n\n- \"Faster\" caf\u{e9} \u{1F980}\n".repeat(300);
        for (n, notes, cut) in [(2, String::new(), false), (3, "Fixes".into(), false), (4, fits.clone(), false), (5, fits + "x", true), (6, "\u{1F980}".repeat(129), true), (7, long, true)] {
            let version = format!("0.{n}.0");
            let found = UpdateAvailable { notes: notes.clone(), ..offer(&version, false, true, true) };
            let checked = UpdateChecked { available: Some(found), running: "0.1.0".into(), channel: None };
            record.apply(pill_proto::Envelope::new(format!("found-{n}"), Actor::Hub, pill_proto::Command::HubUpdateChecked(checked))).await.unwrap();
            // The member's, byte for byte.
            let mut want = json!({
                "running": "0.1.0",
                "channel": "stable",
                "available": { "version": version, "manifest_seq": 1, "published_at": 1, "notes": notes, "checked_at": 1, "interrupts_threads": false, "updates_nodes": true, "updates_hub": true },
                "rollout": null,
                "hub": HubEntry::default(),
                "nodes": [],
                "total": 0,
                "artifacts": { "fetches": {} },
                "checked_at": null,
                "check_code": null,
                "redpill_enabled": false,
                "auto_update": "off",
                "auto_update_schedule": pill_proto::fleet::AutoUpdateSchedule::default(),
                "auto_update_download": false,
                "download": null,
            });
            if notes.is_empty() {
                want["available"].as_object_mut().unwrap().remove("notes");
            }
            assert_eq!(status(&record, &with, &me, Value::Null).await.unwrap().to_string(), want.to_string(), "{version}");
            let mut told = status(&record, &with, &thread, Value::Null).await.unwrap();
            if cut {
                let said = told["available"]["notes"].as_str().unwrap().to_owned();
                assert!(json_bytes(&json!(said)) - 2 <= NOTES_TOLD_BYTES && notes.starts_with(said.strip_suffix('…').unwrap()) && said.len() > 200, "{version}: {said}");
                let available = told["available"].as_object_mut().unwrap();
                assert_eq!((available.remove("notes_bytes"), available.remove("notes_truncated")), (Some(json!(notes.len())), Some(json!(true))), "{version}");
                available["notes"] = json!(notes);
            }
            assert_eq!(told.to_string(), want.to_string(), "{version}: the rest as the member's");
        }
        drop(record);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A rollout that settled is looked at again once, however many ticks
    /// settle it again (its progress not taken by the record); another start
    /// is looked at again too.
    #[test]
    fn a_settled_rollout_is_looked_at_again_once() {
        let dir = scratch("look-after-done");
        let fleet = Fleet::new(&dir, "0.1.0");
        assert!(fleet.look_after_done(5));
        for _ in 0..10 {
            assert!(!fleet.look_after_done(5), "never at every tick");
        }
        assert!(fleet.look_after_done(6), "another start");
        assert!(!fleet.look_after_done(6));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_swap_nothing_was_said_of_waits_for_the_deadline() {
        let dir = scratch("unsaid");
        let fleet = Fleet::new(&dir, "0.1.0");
        swapping(&fleet, "0.2.0");
        fleet.settle_hub();
        assert_eq!(fleet.lock().hub.state, NodeUpdateState::Swapping);
        let _ = std::fs::remove_dir_all(&dir);
    }

    // --- [B105] a cancelled rollout -------------------------------------------

    const FROM: &str = "0.1.0";
    const TO: &str = "0.2.0";
    const DEADLINE: Millis = 60_000;

    fn view(id: &str, since: Millis) -> NodeView {
        NodeView {
            id: id.into(),
            name: format!("node {id}"),
            connected: true,
            version: FROM.into(),
            capable: true,
            sandbox: false,
            outcome: None,
            report: None,
            os: "linux".into(),
            arch: "x86_64".into(),
            protocol: pill_proto::wire::WIRE_VERSION,
            channel: "stable".into(),
            since,
        }
    }

    fn part(state: NodeUpdateState, ordered: Option<&str>, at: Millis) -> Entry {
        Entry {
            name: "a node".into(),
            state,
            wave: 0,
            code: None,
            at,
            ordered: ordered.map(|id| (at, id.to_owned())),
            tried: ordered.is_some(),
            version: FROM.into(),
            connected: true,
            sandbox: false,
            cancelled_at: None,
            cancel_sent: None,
            cancel_sent_at: None,
            progress: None,
            // Told: answered as it was told, as a node does at once.
            moved_at: ordered.map(|_| at),
        }
    }

    #[test]
    fn a_node_away_is_restarting_only_from_its_swap_until_its_grace_ends_or_it_is_back() {
        use crate::nodes::{NodeNow, NodeReport};
        let id: NodeId = pill_proto::IdGen::new().id(1);
        let (said, away) = (1_000_000, 1_002_000);
        let node = |now: NodeNow| [NodeReport { id: id.clone(), name: "laptop".into(), revoked: false, paired_at: 0, now }];
        let gone = NodeNow { since: Some(said - 60_000), away_since: Some(away), ..NodeNow::default() };
        let is = |state: NodeUpdateState, now: NodeNow, at: Millis| {
            let mut book = Book::default();
            book.nodes.insert(id.to_string(), part(state, Some("u1"), said));
            restarting(&book, &node(now), at, DEFAULT_DEADLINE_MS).contains(&id)
        };
        let swapping = NodeUpdateState::Swapping;
        assert!(is(swapping, gone.clone(), away));
        assert!(is(swapping, gone.clone(), away + RESTART_GRACE_MS), "the whole grace");
        assert!(!is(swapping, gone.clone(), away + RESTART_GRACE_MS + 1), "then it is a fault");
        for state in [NodeUpdateState::Waiting, NodeUpdateState::Staging, NodeUpdateState::Draining, NodeUpdateState::Done, NodeUpdateState::Failed, NodeUpdateState::RolledBack] {
            assert!(!is(state, gone.clone(), away), "{state:?} restarts nothing");
        }
        assert!(!is(swapping, NodeNow { connected: true, ..gone.clone() }, away), "it is up");
        assert!(!is(swapping, NodeNow { since: Some(said + 1_000), ..gone.clone() }, away), "it came back, then went away again");
        let late = said + DEFAULT_DEADLINE_MS + 1;
        assert!(!is(swapping, NodeNow { away_since: Some(late), ..gone.clone() }, late), "a swap long over excuses nothing");
        // The hub started since: it never saw the node go.
        assert!(is(swapping, NodeNow::default(), said + RESTART_GRACE_MS));
        assert!(!is(swapping, NodeNow::default(), said + RESTART_GRACE_MS + 1));
        assert!(restarting(&Book::default(), &node(gone), away, DEFAULT_DEADLINE_MS).is_empty(), "no update of it");
    }

    fn cancelled_rollout() -> FleetRollout {
        FleetRollout {
            target_version: TO.into(),
            channel: "stable".into(),
            state: RolloutState::Cancelled,
            wave: 1,
            include_hub: true,
            started_at: 10,
            halted: None,
            halted_code: None,
            counts: FleetCounts::default(),
            updated_at: 0,
            resumed_at: 0,
        }
    }

    fn report(id: &str, state: NodeUpdateState) -> UpdateReport {
        UpdateReport { id: id.into(), version: TO.into(), state, error: None, code: None, progress: None }
    }

    fn with_progress(id: &str, state: NodeUpdateState, progress: UpdateProgress) -> UpdateReport {
        UpdateReport { progress: Some(progress), ..report(id, state) }
    }

    /// A node's word of where its update is: kept on its part while it is
    /// under way, its deadline put off by each new word (the same state
    /// included), the book written for a new stage but not for each word
    /// of a download, and dropped once the part settles.
    #[test]
    fn a_nodes_progress_is_kept_while_under_way_and_dropped_once_it_settles() {
        let dir = scratch("reported-progress");
        let fleet = Fleet::new(&dir, FROM);
        let mut ids = pill_proto::IdGen::new();
        let (node, legacy): (NodeId, NodeId) = (ids.id(1), ids.id(2));
        {
            let mut book = fleet.lock();
            *book = Book { target: TO.into(), started_at: 10, ..Book::default() };
            book.nodes.insert(node.to_string(), part(NodeUpdateState::Staging, Some("o1"), 1_000));
            book.nodes.insert(legacy.to_string(), part(NodeUpdateState::Staging, Some("o2"), 1_000));
        }
        let kept = || -> Book { serde_json::from_slice(&std::fs::read(dir.join("fleet.json")).unwrap()).unwrap() };

        fleet.reported(&node, &with_progress("o1", NodeUpdateState::Staging, UpdateProgress::downloading(0, Some(100))));
        let started = fleet.lock().nodes[node.as_str()].clone();
        assert_eq!(started.progress, Some(UpdateProgress::downloading(0, Some(100))));
        assert!(started.at > 1_000, "a new word puts the deadline off");
        assert_eq!(kept().nodes[node.as_str()].progress, Some(UpdateProgress::downloading(0, Some(100))), "a new stage is written");

        // Bytes alone, in the same state: in memory, deadline put off, not written.
        fleet.reported(&node, &with_progress("o1", NodeUpdateState::Staging, UpdateProgress::downloading(60, Some(100))));
        assert_eq!(fleet.lock().nodes[node.as_str()].progress, Some(UpdateProgress::downloading(60, Some(100))));
        assert_eq!(kept().nodes[node.as_str()].progress, Some(UpdateProgress::downloading(0, Some(100))), "not written for bytes alone");

        // A new stage in the same state is written.
        fleet.reported(&node, &with_progress("o1", NodeUpdateState::Staging, UpdateProgress::at(UpdateStage::Verifying)));
        assert_eq!(kept().nodes[node.as_str()].progress, Some(UpdateProgress::at(UpdateStage::Verifying)));
        // Another order's word changes nothing.
        fleet.reported(&node, &with_progress("o-older", NodeUpdateState::Staging, UpdateProgress::at(UpdateStage::Unpacking)));
        assert_eq!(fleet.lock().nodes[node.as_str()].progress, Some(UpdateProgress::at(UpdateStage::Verifying)));
        // Draining, with its turns.
        fleet.reported(&node, &with_progress("o1", NodeUpdateState::Draining, UpdateProgress::draining(Some(2))));
        let draining = fleet.lock().nodes[node.as_str()].clone();
        assert_eq!((draining.state, draining.progress), (NodeUpdateState::Draining, Some(UpdateProgress::draining(Some(2)))));
        assert_eq!(kept().nodes[node.as_str()].progress, Some(UpdateProgress::draining(Some(2))), "a new state is written");
        // Its turns alone, 2 → 1: in memory, deadline put off, not written.
        fleet.lock().nodes.get_mut(node.as_str()).unwrap().at = 1_000;
        fleet.reported(&node, &with_progress("o1", NodeUpdateState::Draining, UpdateProgress::draining(Some(1))));
        let fewer = fleet.lock().nodes[node.as_str()].clone();
        assert_eq!(fewer.progress, Some(UpdateProgress::draining(Some(1))));
        assert!(fewer.at > 1_000, "the deadline is put off");
        assert_eq!(kept().nodes[node.as_str()].progress, Some(UpdateProgress::draining(Some(2))), "not written for turns alone");
        // The 30 s word that says nothing new is written, as before.
        fleet.reported(&node, &with_progress("o1", NodeUpdateState::Draining, UpdateProgress::draining(Some(1))));
        assert_eq!(kept().nodes[node.as_str()].progress, Some(UpdateProgress::draining(Some(1))), "the heartbeat keeps `at`, and the turns with it");
        // A new state that says none drops the old state's.
        fleet.reported(&node, &report("o1", NodeUpdateState::Swapping));
        assert_eq!(fleet.lock().nodes[node.as_str()].progress, None);
        fleet.reported(&node, &with_progress("o1", NodeUpdateState::Swapping, UpdateProgress::at(UpdateStage::Restarting)));
        assert_eq!(fleet.lock().nodes[node.as_str()].progress, Some(UpdateProgress::at(UpdateStage::Restarting)));

        // An older node says no progress: none is kept, as before.
        fleet.reported(&legacy, &report("o2", NodeUpdateState::Draining));
        let entry = fleet.lock().nodes[legacy.as_str()].clone();
        assert_eq!((entry.state, entry.progress), (NodeUpdateState::Draining, None));
        // Its own end settles the part and drops the progress.
        fleet.reported(&legacy, &with_progress("o2", NodeUpdateState::Draining, UpdateProgress::draining(Some(1))));
        fleet.reported(&legacy, &UpdateReport { code: Some(FailureCode::FetchFailed), ..with_progress("o2", NodeUpdateState::Failed, UpdateProgress::draining(Some(1))) });
        let failed = fleet.lock().nodes[legacy.as_str()].clone();
        assert_eq!((failed.state, failed.progress), (NodeUpdateState::Failed, None));
        assert_eq!(kept().nodes[legacy.as_str()].progress, None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A step takes a node's last word of progress, puts its deadline off
    /// for a word the node had not said though its state is the same, drops
    /// the progress of every part that is no longer under way, and
    /// `fleet.status` shows it only beside a state under way.
    #[test]
    fn a_step_takes_each_nodes_progress_and_drops_it_once_settled() {
        let mut book = mid_rollout_book(1_000);
        // A part that settled with progress left on it (a book from a hub
        // that kept it) says none after a step.
        book.nodes.get_mut("done").unwrap().progress = Some(UpdateProgress::at(UpdateStage::Restarting));
        let mut views = mid_rollout_views();
        let staging = entry_of(&mut views, "staging");
        views[staging].report = Some(with_progress("o-staging", NodeUpdateState::Staging, UpdateProgress::downloading(10, Some(40))));
        let draining = entry_of(&mut views, "draining");
        views[draining].report = Some(with_progress("o-draining", NodeUpdateState::Draining, UpdateProgress::draining(Some(3))));
        step(&mut book, &rolling_rollout(), &views, None, &hub_side(), 5_000, 600_000);
        assert_eq!(book.nodes["staging"].progress, Some(UpdateProgress::downloading(10, Some(40))));
        assert_eq!(book.nodes["staging"].at, 5_000, "the same state, a new word: the deadline is put off");
        assert_eq!(book.nodes["draining"].progress, Some(UpdateProgress::draining(Some(3))));
        assert_eq!((book.nodes["swapping"].progress.clone(), book.nodes["swapping"].at), (None, 1_000), "an older node's same word: nothing moves");
        assert_eq!(book.nodes["done"].progress, None);

        // The same word again: the deadline is not put off by it.
        step(&mut book, &rolling_rollout(), &views, None, &hub_side(), 6_000, 600_000);
        assert_eq!(book.nodes["staging"].at, 5_000);

        // In fleet.status: beside a state under way only, and not once the
        // node is seen back on the target (shown done).
        let mut ids = pill_proto::IdGen::new();
        let (a, b, c): (NodeId, NodeId, NodeId) = (ids.id(1), ids.id(2), ids.id(3));
        let mut shown_book = Book { target: TO.into(), started_at: 10, ..Book::default() };
        let downloading = UpdateProgress::downloading(10, Some(40));
        shown_book.nodes.insert(a.to_string(), Entry { progress: Some(downloading.clone()), ..part(NodeUpdateState::Staging, Some("oa"), 1_000) });
        shown_book.nodes.insert(b.to_string(), Entry { progress: Some(UpdateProgress::at(UpdateStage::Restarting)), ..part(NodeUpdateState::Swapping, Some("ob"), 1_000) });
        shown_book.nodes.insert(c.to_string(), part(NodeUpdateState::Draining, Some("oc"), 1_000));
        let mut live: Vec<NodeView> = [&a, &b, &c].iter().map(|id| view(id.as_str(), 100)).collect();
        live[1].version = TO.into();
        let nodes = status_nodes(Some(&shown_book), &live, None, |_, _| true, None);
        let of = |id: &NodeId| nodes.iter().find(|n| &n.node == id).cloned().unwrap();
        assert_eq!((of(&a).state, of(&a).progress), (NodeUpdateState::Staging, Some(downloading)));
        assert_eq!((of(&b).state, of(&b).progress), (NodeUpdateState::Done, None), "seen back on the target: done, no progress");
        assert_eq!((of(&c).state, of(&c).progress), (NodeUpdateState::Draining, None), "a node that said none");
        let text = serde_json::to_string(&nodes).unwrap();
        assert!(text.contains(r#""progress":{"stage":"downloading","bytes_done":10,"bytes_total":40}"#), "{text}");
        assert_eq!(text.matches("\"progress\"").count(), 1, "{text}");

        // The node fails: its progress goes with the step.
        views[staging].report = Some(UpdateReport { code: Some(FailureCode::VerifyFailed), ..with_progress("o-staging", NodeUpdateState::Failed, UpdateProgress::at(UpdateStage::Verifying)) });
        step(&mut book, &rolling_rollout(), &views, None, &hub_side(), 7_000, 600_000);
        assert_eq!((book.nodes["staging"].state, book.nodes["staging"].progress.clone()), (NodeUpdateState::Failed, None));
    }

    /// The hub's own update says where it is on its part while that part
    /// is under way in its rollout's book; a late word, or one of a rollout
    /// replaced meanwhile, changes nothing; a step drops it once settled.
    #[test]
    fn the_hubs_own_progress_is_kept_only_while_its_part_is_under_way() {
        let rollout = FleetRollout { include_hub: true, ..rolling_rollout() };
        let staging = HubEntry { state: NodeUpdateState::Staging, code: None, at: 1_000, halted: false, progress: None, detail: None };
        let mut book = Book { target: TO.into(), started_at: rollout.started_at, hub: staging, ..Book::default() };

        assert!(set_hub_progress(&mut book, &rollout, UpdateProgress::at(UpdateStage::FetchingManifest), 2_000), "a new stage: written");
        assert_eq!((book.hub.progress.clone(), book.hub.at), (Some(UpdateProgress::at(UpdateStage::FetchingManifest)), 2_000));
        assert!(set_hub_progress(&mut book, &rollout, UpdateProgress::downloading(0, Some(100)), 2_100));
        assert!(!set_hub_progress(&mut book, &rollout, UpdateProgress::downloading(50, Some(100)), 2_600), "bytes alone: not written");
        assert_eq!((book.hub.progress.clone(), book.hub.at), (Some(UpdateProgress::downloading(50, Some(100))), 2_600), "but kept, the deadline put off");
        assert!(!set_hub_progress(&mut book, &rollout, UpdateProgress::downloading(50, Some(100)), 2_700), "the same word twice");
        assert_eq!(book.hub.at, 2_600);
        put_off_hub_deadline(&mut book, &rollout, 2_800);
        assert_eq!((book.hub.progress.clone(), book.hub.at), (Some(UpdateProgress::downloading(50, Some(100))), 2_800), "still at it: the deadline alone");
        assert!(set_hub_progress(&mut book, &rollout, UpdateProgress::at(UpdateStage::Verifying), 3_000));
        assert!(set_hub_progress(&mut book, &rollout, UpdateProgress::at(UpdateStage::Unpacking), 3_100));

        // A rollout started again meanwhile: its book is another's.
        let replaced = FleetRollout { started_at: rollout.started_at + 1, ..rollout.clone() };
        assert!(!set_hub_progress(&mut book, &replaced, UpdateProgress::at(UpdateStage::Verifying), 3_200));
        put_off_hub_deadline(&mut book, &replaced, 3_200);
        assert_eq!((book.hub.progress.clone(), book.hub.at), (Some(UpdateProgress::at(UpdateStage::Unpacking)), 3_100));

        // The swap is asked: restarting.
        assert_eq!(stop_before_swap(&mut book, Some(&rollout), &rollout, 3_300), None);
        assert_eq!((book.hub.state, book.hub.progress.clone()), (NodeUpdateState::Swapping, Some(UpdateProgress::at(UpdateStage::Restarting))));
        let status = serde_json::to_value(&book.hub).unwrap();
        assert_eq!(status["progress"], serde_json::json!({ "stage": "restarting" }));

        // It comes back on the target: done, and no progress is left on it.
        let hub = HubSide { running: TO, ..hub_side() };
        step(&mut book, &FleetRollout { wave: HUB_WAVE, ..rollout.clone() }, &[], None, &hub, 4_000, 600_000);
        assert_eq!((book.hub.state, book.hub.progress.clone()), (NodeUpdateState::Done, None));
        assert!(!serde_json::to_string(&book.hub).unwrap().contains("progress"));
        // A word that comes after it settled changes nothing.
        assert!(!set_hub_progress(&mut book, &rollout, UpdateProgress::at(UpdateStage::Verifying), 5_000));
        put_off_hub_deadline(&mut book, &rollout, 5_000);
        assert_eq!((book.hub.progress.clone(), book.hub.at), (None, 4_000));

        // A book kept by an older hub reads with none.
        let old: HubEntry = serde_json::from_str(r#"{"state":"staging","at":1}"#).unwrap();
        assert_eq!(old.progress, None);
    }

    /// Every kind of part a rollout can be in when the member calls it off.
    fn mid_rollout_book(at: Millis) -> Book {
        let mut book = Book { target: TO.into(), started_at: 10, ..Book::default() };
        book.nodes.insert("staging".into(), part(NodeUpdateState::Staging, Some("o-staging"), at));
        book.nodes.insert("draining".into(), part(NodeUpdateState::Draining, Some("o-draining"), at));
        book.nodes.insert("swapping".into(), part(NodeUpdateState::Swapping, Some("o-swapping"), at));
        book.nodes.insert("done".into(), Entry { version: TO.into(), ..part(NodeUpdateState::Done, None, at) });
        book.nodes.insert("current".into(), Entry { version: TO.into(), ..part(NodeUpdateState::Current, None, at) });
        book.nodes.insert("failed".into(), Entry { code: Some(FailureCode::VerifyFailed), ..part(NodeUpdateState::Failed, None, at) });
        book.nodes.insert("skipped".into(), Entry { sandbox: true, ..part(NodeUpdateState::Skipped, None, at) });
        book.nodes.insert("waiting".into(), part(NodeUpdateState::Waiting, None, at));
        book.nodes.insert("away".into(), Entry { connected: false, ..part(NodeUpdateState::QueuedOffline, None, at) });
        book
    }

    fn mid_rollout_views() -> Vec<NodeView> {
        let mut views: Vec<NodeView> = ["staging", "draining", "swapping", "done", "current", "failed", "skipped", "waiting", "away"].iter().map(|id| view(id, 100)).collect();
        for v in &mut views {
            match v.id.as_str() {
                "done" | "current" => v.version = TO.into(),
                "skipped" => v.sandbox = true,
                "away" => v.connected = false,
                _ => {}
            }
        }
        // What the nodes under way said last.
        views[0].report = Some(report("o-staging", NodeUpdateState::Staging));
        views[1].report = Some(report("o-draining", NodeUpdateState::Draining));
        views[2].report = Some(report("o-swapping", NodeUpdateState::Swapping));
        views
    }

    fn entry_of(views: &mut [NodeView], id: &str) -> usize {
        views.iter().position(|v| v.id == id).unwrap()
    }

    fn hub_side() -> HubSide<'static> {
        HubSide { running: FROM, desktop_managed: false, no_watchdog: false }
    }

    /// Called off: the nodes staging or draining are told so, once per
    /// connection and again on a new one; the nodes not yet told settle
    /// `current`; done, current, failed and skipped stay; nothing new is
    /// ordered; and the counts no longer say `waiting` or `queued`.
    #[test]
    fn a_cancelled_rollout_calls_off_staging_and_draining_once_per_connection_and_settles_the_rest() {
        let rollout = cancelled_rollout();
        let mut book = mid_rollout_book(1_000);
        let mut views = mid_rollout_views();
        let first = step(&mut book, &rollout, &views, None, &hub_side(), 2_000, DEADLINE);
        assert!(first.orders.is_empty() && !first.hub_due, "nothing new is ordered");
        assert_eq!(first.cancels, [("draining".to_owned(), "o-draining".to_owned()), ("staging".to_owned(), "o-staging".to_owned())], "only staging and draining");
        assert_eq!(book.nodes["waiting"].state, NodeUpdateState::Current);
        assert_eq!(book.nodes["away"].state, NodeUpdateState::Current, "not queued for a rollout that is called off");
        assert_eq!(book.nodes["done"].state, NodeUpdateState::Done);
        assert_eq!(book.nodes["current"].state, NodeUpdateState::Current);
        assert_eq!((book.nodes["failed"].state, book.nodes["failed"].code), (NodeUpdateState::Failed, Some(FailureCode::VerifyFailed)));
        assert_eq!(book.nodes["skipped"].state, NodeUpdateState::Skipped);
        assert_eq!(book.nodes["swapping"].state, NodeUpdateState::Swapping, "it may come back on either version");
        let progress = first.progress.expect("the counts go to the record");
        assert_eq!(progress.state, RolloutState::Cancelled);
        assert_eq!(progress.wave, 1);
        assert_eq!((progress.counts.updating, progress.counts.waiting, progress.counts.queued_offline), (3, 0, 0), "{:?}", progress.counts);

        // Not sent again on the same connections.
        let again = step(&mut book, &rollout, &views, None, &hub_side(), 3_000, DEADLINE);
        assert!(again.cancels.is_empty(), "{:?}", again.cancels);
        // The staging one dialled again, still staging: told again. The
        // draining one is away: nothing is sent to it.
        let at = entry_of(&mut views, "staging");
        views[at].since = 2_500;
        let at = entry_of(&mut views, "draining");
        views[at].connected = false;
        let reconnected = step(&mut book, &rollout, &views, None, &hub_side(), 4_000, DEADLINE);
        assert_eq!(reconnected.cancels, [("staging".to_owned(), "o-staging".to_owned())]);

        // It stops and says so: settled, nothing under way.
        let at = entry_of(&mut views, "staging");
        views[at].report = Some(report("o-staging", NodeUpdateState::Current));
        let acked = step(&mut book, &rollout, &views, None, &hub_side(), 5_000, DEADLINE);
        assert!(acked.cancels.is_empty());
        assert_eq!(book.nodes["staging"].state, NodeUpdateState::Current);
        assert!(book.nodes["staging"].ordered.is_none());
        assert_eq!(acked.progress.unwrap().counts.updating, 2);
    }

    /// A node that had begun to swap when the rollout was called off, or
    /// one too old to know the cancel, is settled by what it comes back on:
    /// done on the target, rolled back as it says, `current` on the version
    /// it had. Nothing stays `swapping`, and the counts say so.
    #[test]
    fn a_node_that_swapped_after_the_cancel_is_settled_by_what_it_comes_back_on() {
        let rollout = cancelled_rollout();
        let mut book = mid_rollout_book(1_000);
        book.nodes.insert("rolls-back".into(), part(NodeUpdateState::Swapping, Some("o-rolls-back"), 1_000));
        book.nodes.insert("stays".into(), part(NodeUpdateState::Swapping, Some("o-stays"), 1_000));
        let mut views = mid_rollout_views();
        views.push(view("rolls-back", 100));
        views.push(view("stays", 100));
        step(&mut book, &rollout, &views, None, &hub_side(), 2_000, DEADLINE);

        // Back: one on the target, one rolled back, one on its old version
        // with no word of a rollback; the drainer swapped anyway too.
        for (id, version) in [("swapping", TO), ("draining", TO), ("rolls-back", FROM), ("stays", FROM)] {
            let at = entry_of(&mut views, id);
            views[at].since = 3_000;
            views[at].version = version.into();
            views[at].report = None;
        }
        let at = entry_of(&mut views, "rolls-back");
        views[at].outcome = Some(pill_proto::fleet::UpdateOutcome { id: "o-rolls-back".into(), to: TO.into(), state: NodeUpdateState::RolledBack, error: None, code: Some(FailureCode::StartFailed) });
        let at = entry_of(&mut views, "staging");
        views[at].report = Some(report("o-staging", NodeUpdateState::Current));
        let settled = step(&mut book, &rollout, &views, None, &hub_side(), 4_000, DEADLINE);
        assert_eq!(book.nodes["swapping"].state, NodeUpdateState::Done);
        assert_eq!(book.nodes["swapping"].version, TO, "the version it runs now");
        assert_eq!(book.nodes["draining"].state, NodeUpdateState::Done);
        assert_eq!((book.nodes["rolls-back"].state, book.nodes["rolls-back"].code), (NodeUpdateState::RolledBack, Some(FailureCode::StartFailed)));
        assert_eq!(book.nodes["stays"].state, NodeUpdateState::Current);
        let counts = settled.progress.unwrap().counts;
        assert_eq!(counts.updating, 0, "{counts:?}");
        assert_eq!(counts.rolled_back, 1);
        assert_eq!(counts.failed, 1, "the one that had failed before the cancel");
        assert!(book.nodes.values().all(|e| !busy(e.state)), "{:?}", book.nodes);
        // Said again, nothing moves.
        let before = book.clone();
        step(&mut book, &rollout, &views, None, &hub_side(), 5_000, DEADLINE);
        assert_eq!(book, before);
    }

    /// A node that does not know the cancel and keeps saying it drains is
    /// failed once the cancel timeout passed since the cancel was sent it,
    /// however often it speaks, and long before a whole deadline; once it
    /// comes back on the target it is done all the same.
    #[test]
    fn a_node_that_ignores_the_cancel_fails_the_cancel_timeout_after_it_not_a_deadline_and_is_done_once_back_on_the_target() {
        let t = Timeouts::of(DEFAULT_DEADLINE_MS);
        assert!(t.cancel_ms < t.deadline_ms, "the two bounds told apart");
        let rollout = cancelled_rollout();
        let mut book = Book { target: TO.into(), started_at: 10, ..Book::default() };
        book.nodes.insert("old".into(), part(NodeUpdateState::Draining, Some("o-old"), 1_000));
        let mut views = vec![view("old", 100)];
        views[0].report = Some(report("o-old", NodeUpdateState::Draining));
        let first = step(&mut book, &rollout, &views, None, &hub_side(), 2_000, t);
        assert_eq!(first.cancels.len(), 1);
        assert_eq!((book.nodes["old"].cancelled_at, book.nodes["old"].cancel_sent_at), (Some(2_000), Some(2_000)));
        // It keeps saying it drains (each word puts its own deadline off).
        let mut now = 2_000;
        while now + 10_000 <= 2_000 + t.cancel_ms {
            now += 10_000;
            book.nodes.get_mut("old").unwrap().at = now;
            step(&mut book, &rollout, &views, None, &hub_side(), now, t);
        }
        assert_eq!(book.nodes["old"].state, NodeUpdateState::Draining, "the cancel timeout since it was sent, not yet past");
        now += 10_000;
        book.nodes.get_mut("old").unwrap().at = now;
        let timed_out = step(&mut book, &rollout, &views, None, &hub_side(), now, t);
        assert_eq!((book.nodes["old"].state, book.nodes["old"].code), (NodeUpdateState::Failed, Some(FailureCode::TimedOut)));
        assert!(now - 2_000 < t.deadline_ms, "long before a whole deadline");
        assert_eq!(timed_out.progress.unwrap().counts.updating, 0);
        // It swapped anyway at its own drain bound, and came back.
        views[0].version = TO.into();
        views[0].since = now + 1;
        step(&mut book, &rollout, &views, None, &hub_side(), now + 2_000, DEADLINE);
        assert_eq!(book.nodes["old"].state, NodeUpdateState::Done);
    }

    /// A cancelled rollout this book is not of is never planned or stepped.
    #[test]
    fn a_cancelled_rollout_of_another_book_is_left_alone() {
        let mut book = Book::default();
        let decided = step(&mut book, &cancelled_rollout(), &[view("n", 1)], None, &hub_side(), 1_000, DEADLINE);
        assert_eq!(decided, Step::default());
        assert_eq!(book, Book::default());
    }

    /// The hub's own update, under way when the rollout was called off, is
    /// done once the hub runs the target, and failed a deadline after its
    /// last word otherwise.
    #[test]
    fn the_hubs_own_update_under_way_is_settled_on_a_cancelled_rollout() {
        let rollout = cancelled_rollout();
        let mut book = Book { target: TO.into(), started_at: 10, ..Book::default() };
        book.hub = HubEntry { state: NodeUpdateState::Swapping, code: None, at: 1_000, halted: false, progress: None, detail: None };
        let mut swapped = book.clone();
        step(&mut swapped, &rollout, &[], None, &HubSide { running: TO, ..hub_side() }, 2_000, DEADLINE);
        assert_eq!(swapped.hub.state, NodeUpdateState::Done);
        step(&mut book, &rollout, &[], None, &hub_side(), 2_000, DEADLINE);
        assert_eq!(book.hub.state, NodeUpdateState::Swapping);
        step(&mut book, &rollout, &[], None, &hub_side(), 2_000 + DEADLINE, DEADLINE);
        assert_eq!((book.hub.state, book.hub.code), (NodeUpdateState::Failed, Some(FailureCode::TimedOut)));
    }

    /// What a node says of its update is taken only for the order its part
    /// is under way with: progress moves it, its own end (`current` after a
    /// cancel, `failed`, `skipped`) settles it at once, and a word that
    /// comes after it settled, or of another order, changes nothing.
    #[test]
    fn a_nodes_word_settles_its_part_once_and_a_late_word_never_wedges_it_again() {
        let dir = scratch("reported");
        let fleet = Fleet::new(&dir, FROM);
        let mut ids = pill_proto::IdGen::new();
        let (node, other, third): (NodeId, NodeId, NodeId) = (ids.id(1), ids.id(2), ids.id(3));
        {
            let mut book = fleet.lock();
            *book = Book { target: TO.into(), started_at: 10, ..Book::default() };
            book.nodes.insert(node.to_string(), part(NodeUpdateState::Staging, Some("o1"), 1_000));
            book.nodes.insert(other.to_string(), part(NodeUpdateState::Draining, Some("o2"), 1_000));
            book.nodes.insert(third.to_string(), part(NodeUpdateState::Staging, Some("o3"), 1_000));
        }
        fleet.reported(&node, &report("o1", NodeUpdateState::Draining));
        assert_eq!(fleet.lock().nodes[node.as_str()].state, NodeUpdateState::Draining);
        fleet.reported(&node, &report("o-older", NodeUpdateState::Swapping));
        assert_eq!(fleet.lock().nodes[node.as_str()].state, NodeUpdateState::Draining, "another order's word");
        // Called off: it stopped and says `current`.
        fleet.reported(&node, &report("o1", NodeUpdateState::Current));
        {
            let book = fleet.lock();
            let entry = &book.nodes[node.as_str()];
            assert_eq!((entry.state, entry.code, entry.ordered.clone()), (NodeUpdateState::Current, None, None));
        }
        // A word of it that comes late changes nothing.
        for late in [NodeUpdateState::Draining, NodeUpdateState::Swapping, NodeUpdateState::Staging] {
            fleet.reported(&node, &report("o1", late));
            assert_eq!(fleet.lock().nodes[node.as_str()].state, NodeUpdateState::Current, "{late:?}");
        }
        // Its own failure, with its code, and a skip.
        fleet.reported(&other, &UpdateReport { code: Some(FailureCode::FetchFailed), error: Some("the relay hung up".into()), ..report("o2", NodeUpdateState::Failed) });
        fleet.reported(&third, &UpdateReport { code: Some(FailureCode::Unsupported), ..report("o3", NodeUpdateState::Skipped) });
        {
            let book = fleet.lock();
            let failed = &book.nodes[other.as_str()];
            assert_eq!((failed.state, failed.code, failed.ordered.clone()), (NodeUpdateState::Failed, Some(FailureCode::FetchFailed), None));
            let skipped = &book.nodes[third.as_str()];
            assert_eq!((skipped.state, skipped.code), (NodeUpdateState::Skipped, Some(FailureCode::Unsupported)));
        }
        fleet.reported(&other, &report("o2", NodeUpdateState::Swapping));
        assert_eq!(fleet.lock().nodes[other.as_str()].state, NodeUpdateState::Failed);
        // Kept: what a restart reads.
        let kept: Book = serde_json::from_slice(&std::fs::read(dir.join("fleet.json")).unwrap()).unwrap();
        assert_eq!(kept.nodes[node.as_str()].state, NodeUpdateState::Current);
        let _ = std::fs::remove_dir_all(&dir);
    }

    // --- [B105 follow-up] a node revoked or removed mid-rollout ---------------

    fn rolling_rollout() -> FleetRollout {
        FleetRollout { state: RolloutState::Rolling, wave: 0, include_hub: false, ..cancelled_rollout() }
    }

    // --- cloud sandboxes follow the machines past a lagging hub ---------------

    /// A persistent machine's part, on `version`, in `state`.
    fn on(version: &str, state: NodeUpdateState) -> Entry {
        Entry { version: version.into(), ..part(state, None, 1_000) }
    }

    /// A book of `TO` whose `mac` machine is in `state` on `version`, the
    /// rest waiting on `FROM`.
    fn follow_book(version: &str, state: NodeUpdateState) -> Book {
        let mut book = Book { target: TO.into(), started_at: 10, ..Book::default() };
        book.nodes.insert("mac".into(), on(version, state));
        book.nodes.insert("linux".into(), on(FROM, NodeUpdateState::Waiting));
        book
    }

    /// Sandboxes take the rollout's build once a persistent machine is
    /// `Done` or `Current` on it, whatever the hub runs. Every other state
    /// says nothing of the build, even on the target's version (one that
    /// stages, waits, failed or rolled back on it), nor does a sandbox's
    /// part, nor a machine on an older version.
    #[test]
    fn sandboxes_take_the_build_only_once_a_persistent_machine_is_done_or_current_on_it() {
        for state in [NodeUpdateState::Done, NodeUpdateState::Current] {
            assert_eq!(sandbox_node_target(&follow_book(TO, state), FROM).as_deref(), Some(TO), "{state:?}");
        }
        for state in [NodeUpdateState::Waiting, NodeUpdateState::Staging, NodeUpdateState::Draining, NodeUpdateState::Swapping, NodeUpdateState::QueuedOffline, NodeUpdateState::Failed, NodeUpdateState::RolledBack, NodeUpdateState::Skipped] {
            assert_eq!(sandbox_node_target(&follow_book(TO, state), FROM), None, "{state:?} on the target says nothing of it");
        }
        assert_eq!(sandbox_node_target(&follow_book(FROM, NodeUpdateState::Current), FROM), None, "current on an older version");
        let mut sandboxed = follow_book(TO, NodeUpdateState::Done);
        sandboxed.nodes.get_mut("mac").unwrap().sandbox = true;
        assert_eq!(sandbox_node_target(&sandboxed, FROM), None, "a sandbox's part is no proof");
        // The hub on it, or past it: its own.
        assert_eq!(sandbox_node_target(&follow_book(TO, NodeUpdateState::Done), TO), None);
        assert_eq!(sandbox_node_target(&follow_book(TO, NodeUpdateState::Done), "0.3.0"), None);
        // Another channel's never.
        let mut red = follow_book("0.2.0-redpill.3", NodeUpdateState::Done);
        red.target = "0.2.0-redpill.3".into();
        assert_eq!(sandbox_node_target(&red, FROM), None, "a stable hub never sends a redpill build");
        assert_eq!(sandbox_node_target(&red, "0.2.0-redpill.2").as_deref(), Some("0.2.0-redpill.3"));
    }

    /// A rollout whose breaker tripped (a machine rolled back) is never
    /// followed, even with a machine done on it.
    #[test]
    fn sandboxes_never_follow_a_build_that_tripped_the_breaker() {
        let mut book = follow_book(TO, NodeUpdateState::Done);
        book.nodes.get_mut("mac").unwrap().tried = true;
        assert_eq!(sandbox_node_target(&book, FROM).as_deref(), Some(TO), "breaker clean");
        book.nodes.insert("linux".into(), Entry { tried: true, code: Some(FailureCode::StartFailed), ..on(FROM, NodeUpdateState::RolledBack) });
        assert!(breaker_counts(&book).over_threshold());
        assert_eq!(sandbox_node_target(&book, FROM), None, "a Linux machine rolled back: halted, and never in sandboxes");
        assert_eq!(refresh_sandbox_target(&mut book, FROM), None, "nor kept from before");
    }

    /// The build a pin names for the machines (a hub-only release's older
    /// node build) is what sandboxes take, and only one built for Linux or
    /// whose pin lists no systems.
    #[test]
    fn sandboxes_take_the_pinned_node_build_and_only_one_built_for_linux() {
        let pinned = |platforms: Vec<(String, String)>, node: Option<&str>| Pinned {
            version: "0.3.0".into(),
            manifest: String::new(),
            signatures: Vec::new(),
            sha256: String::new(),
            min_node_version: String::new(),
            protocol: (0, 0),
            platforms: platforms.clone(),
            interrupts_threads: Some(false),
            node_version: node.unwrap_or_default().into(),
            node_release: node.map(|v| PinnedNode { version: v.into(), manifest: String::new(), signatures: Vec::new(), sha256: String::new(), min_node_version: String::new(), protocol: (0, 0), platforms }),
        };
        let linux = vec![("linux".to_owned(), "x86_64".to_owned()), ("macos".to_owned(), "aarch64".to_owned())];
        // A hub-only 0.3.0 naming node build 0.2.0: the machines (and so
        // sandboxes) take 0.2.0.
        let mut book = Book { target: "0.3.0".into(), pinned: Some(pinned(linux.clone(), Some(TO))), ..follow_book(TO, NodeUpdateState::Done) };
        assert_eq!(node_target_of(&book), TO);
        assert_eq!(sandbox_node_target(&book, FROM).as_deref(), Some(TO));
        book.pinned = Some(pinned(vec![("macos".to_owned(), "aarch64".to_owned())], Some(TO)));
        assert_eq!(sandbox_node_target(&book, FROM), None, "no Linux build");
        book.pinned = Some(pinned(Vec::new(), Some(TO)));
        assert_eq!(sandbox_node_target(&book, FROM).as_deref(), Some(TO), "a pin that lists no systems");
        // Its own release pinned: its own systems.
        let mut own = follow_book(TO, NodeUpdateState::Done);
        own.pinned = Some(Pinned { version: TO.into(), ..pinned(vec![("macos".to_owned(), "aarch64".to_owned())], None) });
        assert_eq!(sandbox_node_target(&own, FROM), None);
    }

    /// The build sandboxes follow is kept while the hub lags: a newer
    /// rollout planned again (its machines back to `Waiting`, still on the
    /// old build) or one whose breaker trips never drops them back to the
    /// hub's. It goes once the hub reaches it, once no persistent machine
    /// runs it, and once its own rollout's breaker trips. A step that
    /// plans the book again keeps it, and so does a book written and read.
    #[test]
    fn the_build_sandboxes_follow_is_kept_past_a_newer_rollout_until_the_hub_reaches_it() {
        let mut book = follow_book(TO, NodeUpdateState::Done);
        assert_eq!(refresh_sandbox_target(&mut book, FROM).as_deref(), Some(TO));
        assert_eq!(book.last_sandbox_target.as_deref(), Some(TO));
        // A rollout of 0.3.0 planned again: every machine waits, the Mac
        // still on 0.2.0.
        let mut views = vec![view("mac", 100), view("linux", 100)];
        views[0].version = TO.into();
        let next = FleetRollout { target_version: "0.3.0".into(), started_at: 20, ..rolling_rollout() };
        let _ = step(&mut book, &next, &views, None, &hub_side(), 2_000, DEADLINE);
        assert_eq!(book.target, "0.3.0");
        assert!(!matches!(book.nodes["mac"].state, NodeUpdateState::Done | NodeUpdateState::Current), "planned again: {:?}", book.nodes["mac"].state);
        assert_eq!(book.last_sandbox_target.as_deref(), Some(TO), "kept across the plan");
        assert_eq!(sandbox_node_target(&book, FROM), None, "nothing passed on 0.3.0 yet");
        assert_eq!(refresh_sandbox_target(&mut book, FROM).as_deref(), Some(TO), "never back to the hub's");
        let read: Book = serde_json::from_slice(&serde_json::to_vec(&book).unwrap()).unwrap();
        assert_eq!(read.last_sandbox_target.as_deref(), Some(TO), "kept on disk");
        // 0.3.0 trips its breaker: 0.2.0 is still what the Mac runs.
        for entry in book.nodes.values_mut() {
            entry.tried = true;
            entry.state = NodeUpdateState::Failed;
        }
        assert_eq!(refresh_sandbox_target(&mut book, FROM).as_deref(), Some(TO), "another rollout's breaker");
        // The hub reaches it: its own again, and forgotten.
        assert_eq!(refresh_sandbox_target(&mut book.clone(), TO), None);
        let mut reached = book.clone();
        assert_eq!(refresh_sandbox_target(&mut reached, TO), None);
        assert_eq!(reached.last_sandbox_target, None);
        // No persistent machine runs it any more.
        let mut gone = book.clone();
        for entry in gone.nodes.values_mut() {
            entry.version = FROM.into();
        }
        assert_eq!(refresh_sandbox_target(&mut gone, FROM), None);
        assert_eq!(gone.last_sandbox_target, None);
        // Its own rollout's breaker trips (it rolled back elsewhere): gone.
        let mut own = follow_book(TO, NodeUpdateState::Done);
        own.last_sandbox_target = Some(TO.into());
        own.nodes.get_mut("mac").unwrap().tried = true;
        own.nodes.insert("linux".into(), Entry { tried: true, ..on(FROM, NodeUpdateState::RolledBack) });
        assert_eq!(refresh_sandbox_target(&mut own, FROM), None);
        // A newer one that qualifies takes its place.
        let mut newer = follow_book("0.3.0", NodeUpdateState::Done);
        newer.target = "0.3.0".into();
        newer.last_sandbox_target = Some(TO.into());
        assert_eq!(refresh_sandbox_target(&mut newer, FROM).as_deref(), Some("0.3.0"));
        assert_eq!(newer.last_sandbox_target.as_deref(), Some("0.3.0"));
    }

    /// The fleet works out what sandboxes take each time it keeps its book,
    /// and from the book it reads as it starts: read without the book's
    /// lock.
    #[test]
    fn the_fleet_keeps_what_sandboxes_take_beside_its_book() {
        let dir = scratch("sandbox-target");
        let fleet = Fleet::new(&dir, FROM);
        assert_eq!(fleet.sandbox_target(), None, "no rollout");
        {
            let mut book = fleet.lock();
            *book = follow_book(TO, NodeUpdateState::Done);
            fleet.keep_book(&mut book);
        }
        assert_eq!(fleet.sandbox_target().as_deref(), Some(TO));
        {
            let _held = fleet.lock();
            assert_eq!(fleet.sandbox_target().as_deref(), Some(TO), "never behind the book's lock");
        }
        assert_eq!(Fleet::new(&dir, FROM).sandbox_target().as_deref(), Some(TO), "read back as the hub starts");
        assert_eq!(Fleet::new(&dir, TO).sandbox_target(), None, "a hub on it runs its own");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A node revoked (gone from the record's nodes) while it stages,
    /// drains, swaps, waits or is queued settles `skipped`: nothing holds
    /// the wave open, the breaker counts none of it, and the rollout ends.
    /// A part settled already keeps its state.
    #[test]
    fn a_node_revoked_mid_update_is_skipped_and_never_holds_the_rollout_open() {
        let rollout = rolling_rollout();
        let mut book = Book { target: TO.into(), started_at: 10, ..Book::default() };
        for (id, state) in [("staging", NodeUpdateState::Staging), ("draining", NodeUpdateState::Draining), ("swapping", NodeUpdateState::Swapping)] {
            book.nodes.insert(id.into(), part(state, Some(&format!("o-{id}")), 1_000));
        }
        book.nodes.insert("waiting".into(), Entry { wave: 1, ..part(NodeUpdateState::Waiting, None, 1_000) });
        book.nodes.insert("away".into(), Entry { wave: 2, connected: false, ..part(NodeUpdateState::QueuedOffline, None, 1_000) });
        book.nodes.insert("gone-done".into(), Entry { version: TO.into(), ..part(NodeUpdateState::Done, Some("o-gone-done"), 1_000) });
        book.nodes.insert("done".into(), Entry { version: TO.into(), ..part(NodeUpdateState::Done, Some("o-done"), 1_000) });
        let mut here = view("done", 100);
        here.version = TO.into();

        let decided = step(&mut book, &rollout, std::slice::from_ref(&here), None, &hub_side(), 2_000, DEADLINE);
        assert!(decided.orders.is_empty() && decided.cancels.is_empty(), "{decided:?}");
        // Each part not yet settled that settled for it is named, for the
        // log; a part settled already is not.
        assert_eq!(decided.revoked, ["away", "draining", "staging", "swapping", "waiting"]);
        for id in ["staging", "draining", "swapping", "waiting", "away"] {
            let entry = &book.nodes[id];
            assert_eq!((entry.state, entry.code, entry.connected), (NodeUpdateState::Skipped, None, false), "{id}");
            assert_eq!((entry.ordered.clone(), entry.cancel_sent, entry.cancelled_at, entry.at), (None, None, None, 2_000), "{id}");
        }
        let gone = &book.nodes["gone-done"];
        assert_eq!((gone.state, gone.connected, gone.ordered.clone(), gone.at), (NodeUpdateState::Done, false, None, 1_000), "a settled part keeps its state");
        let progress = decided.progress.expect("the counts go to the record");
        assert_eq!(progress.counts, FleetCounts { nodes: 2, done: 2, skipped: 5, ..FleetCounts::default() });
        assert_eq!((progress.state, progress.wave), (RolloutState::Done, LAST_NODE_WAVE), "no wave is held open");
        assert_eq!((progress.halted, progress.halted_code), (None, None), "never halted for it");
        assert_eq!(progress.started_at, rollout.started_at);

        // Said again, nothing moves, and nothing is named again.
        let before = book.clone();
        let mut here = view("done", 100);
        here.version = TO.into();
        let again = step(&mut book, &rollout, &[here], None, &hub_side(), 3_000, DEADLINE);
        assert_eq!(book, before);
        assert!(again.revoked.is_empty(), "{:?}", again.revoked);
    }

    /// The hub staging its own update for a rollout, and what the record
    /// says of the rollout just before the swap: only the same start of the
    /// same version, not cancelled, and a book still of it lets the swap be
    /// asked, and the hub's part is set swapping in the same hold.
    #[test]
    fn the_hubs_swap_is_asked_only_while_its_rollout_is_still_the_one_under_way() {
        let staged_for = FleetRollout { include_hub: true, ..rolling_rollout() };
        let staging = HubEntry { state: NodeUpdateState::Staging, code: None, at: 1_000, halted: false, progress: None, detail: None };
        let book_of = |started_at| Book { target: TO.into(), started_at, hub: staging.clone(), ..Book::default() };
        let swapping = HubEntry { state: NodeUpdateState::Swapping, code: None, at: 2_000, halted: false, progress: Some(UpdateProgress::at(UpdateStage::Restarting)), detail: None };

        // Still under way, rolling, paused, halted: the swap goes ahead,
        // and the hub's part is swapping.
        for state in [RolloutState::Rolling, RolloutState::Paused, RolloutState::Halted] {
            let mut book = book_of(10);
            let now = FleetRollout { state, ..staged_for.clone() };
            assert_eq!(stop_before_swap(&mut book, Some(&now), &staged_for, 2_000), None, "{state:?}");
            assert_eq!(book.hub, swapping, "{state:?}");
        }

        // Called off: no swap, and the hub stays on what it runs.
        let mut book = book_of(10);
        let now = FleetRollout { state: RolloutState::Cancelled, ..staged_for.clone() };
        assert_eq!(stop_before_swap(&mut book, Some(&now), &staged_for, 2_000), Some(SwapStop::Cancelled));
        assert_eq!(book.hub, HubEntry { state: NodeUpdateState::Current, code: None, at: 2_000, halted: false, progress: None, detail: None });

        // Called off and started again while it staged, of the same
        // version or another: rolling, but not the rollout it staged for.
        // No swap of the cancelled rollout's binary; the book still of it
        // plans the hub's part again.
        for now in [FleetRollout { started_at: 20, ..staged_for.clone() }, FleetRollout { target_version: "0.3.0".into(), started_at: 20, ..staged_for.clone() }] {
            let mut book = book_of(10);
            assert_eq!(stop_before_swap(&mut book, Some(&now), &staged_for, 2_000), Some(SwapStop::Replaced), "{now:?}");
            assert_eq!(book.hub, HubEntry::default(), "{now:?}");
            assert!(!busy(book.hub.state), "the hub's turn can come again");
        }

        // A tick already replanned the book for the new start: it is left
        // as it is, whatever the record was read to say. That includes a
        // record read just before the replan, still saying the staged
        // rollout: the book is proof it was replaced, and `swapping` is
        // never written into the new rollout's book.
        for now in [Some(FleetRollout { started_at: 20, ..staged_for.clone() }), Some(staged_for.clone()), None] {
            let mut book = book_of(20);
            book.hub = staging.clone();
            let replanned = book.clone();
            assert_eq!(stop_before_swap(&mut book, now.as_ref(), &staged_for, 2_000), Some(SwapStop::Replaced), "{now:?}");
            assert_eq!(book, replanned, "{now:?}");
        }
        // And one replanned for another version.
        let mut book = Book { target: "0.3.0".into(), ..book_of(10) };
        let replanned = book.clone();
        assert_eq!(stop_before_swap(&mut book, Some(&staged_for), &staged_for, 2_000), Some(SwapStop::Replaced));
        assert_eq!(book, replanned);

        // No rollout to be read: never swapped, said as such, and planned
        // again.
        let mut book = book_of(10);
        assert_eq!(stop_before_swap(&mut book, None, &staged_for, 2_000), Some(SwapStop::Unreadable));
        assert_eq!(book.hub, HubEntry::default());

        // The book is of the trimmed version: a target said with a `v` is
        // the same rollout.
        let with_v = FleetRollout { target_version: format!("v{TO}"), ..staged_for.clone() };
        let mut book = book_of(10);
        let now = FleetRollout { state: RolloutState::Cancelled, ..with_v.clone() };
        assert_eq!(stop_before_swap(&mut book, Some(&now), &with_v, 2_000), Some(SwapStop::Cancelled));
        assert_eq!(book.hub.state, NodeUpdateState::Current);
        let mut book = book_of(10);
        assert_eq!(stop_before_swap(&mut book, Some(&with_v), &with_v, 2_000), None);
        assert_eq!(book.hub, swapping);

        // An unreadable record is said as such in the log, never as a
        // rollout replaced.
        assert_eq!(SwapStop::Unreadable.reason(), "the rollout could not be read");
        assert!(["called off", "started again"].iter().all(|w| !SwapStop::Unreadable.reason().contains(w)));
        assert!(!SwapStop::Replaced.reason().contains("could not be read"));
    }

    /// Before it stages, once its turn is its own: the same look, but
    /// nothing is set swapping, and a rollout still its own is left as it
    /// is.
    #[test]
    fn the_hub_never_stages_for_a_rollout_called_off_or_replaced_while_it_waited() {
        let staged_for = FleetRollout { include_hub: true, ..rolling_rollout() };
        let staging = HubEntry { state: NodeUpdateState::Staging, code: None, at: 1_000, halted: false, progress: None, detail: None };
        let book_of = |started_at| Book { target: TO.into(), started_at, hub: staging.clone(), ..Book::default() };

        let mut book = book_of(10);
        assert_eq!(stop_before_staging(&mut book, Some(&staged_for), &staged_for, 2_000), None);
        assert_eq!(book.hub, staging, "still its own: untouched, not swapping");

        let mut book = book_of(10);
        let cancelled = FleetRollout { state: RolloutState::Cancelled, ..staged_for.clone() };
        assert_eq!(stop_before_staging(&mut book, Some(&cancelled), &staged_for, 2_000), Some(SwapStop::Cancelled));
        assert_eq!(book.hub.state, NodeUpdateState::Current);

        let mut book = book_of(10);
        let again = FleetRollout { started_at: 20, ..staged_for.clone() };
        assert_eq!(stop_before_staging(&mut book, Some(&again), &staged_for, 2_000), Some(SwapStop::Replaced));
        assert_eq!(book.hub, HubEntry::default());

        let mut book = book_of(20);
        let replanned = book.clone();
        assert_eq!(stop_before_staging(&mut book, Some(&again), &staged_for, 2_000), Some(SwapStop::Replaced));
        assert_eq!(book, replanned, "the new rollout's book is left as it is");

        let mut book = book_of(10);
        assert_eq!(stop_before_staging(&mut book, None, &staged_for, 2_000), Some(SwapStop::Unreadable));
        assert_eq!(book.hub, HubEntry::default());
    }

    /// The hub's turn in a rollout of the hub alone: no nodes, its wave come.
    fn hub_turn() -> (FleetRollout, Book) {
        let rollout = FleetRollout { include_hub: true, wave: HUB_WAVE, ..rolling_rollout() };
        let book = Book { target: TO.into(), started_at: rollout.started_at, ..Book::default() };
        (rollout, book)
    }

    /// One step of the hub's turn at `now`: whether its update is begun, and
    /// how the rollout stands.
    fn hub_step(book: &mut Book, rollout: &FleetRollout, now: Millis) -> (bool, FleetProgress) {
        let decided = step(book, rollout, &[], None, &hub_side(), now, DEADLINE);
        (decided.hub_due, decided.progress.unwrap())
    }

    /// The wait before each try again: 30 s, doubled, five of them.
    #[test]
    fn the_hubs_download_is_tried_again_after_30s_doubled_five_times() {
        let waits: Vec<Millis> = (1..=HUB_FETCH_RETRIES).map(hub_fetch_backoff_ms).collect();
        assert_eq!(waits, [30_000, 60_000, 120_000, 240_000, 480_000]);
        assert_eq!(hub_fetch_backoff_ms(u32::MAX), HUB_FETCH_FIRST_MS << 20, "bounded");
    }

    /// The hub's own download that failed (a connection refused or cut) is
    /// begun again once its wait is over, never before: meanwhile the
    /// rollout still rolls, never halted, and the hub's part waits with the
    /// failure's code. Done on a try again: none are counted any more.
    #[test]
    fn a_hubs_failed_download_is_begun_again_after_its_wait_and_the_rollout_keeps_rolling() {
        let (rollout, mut book) = hub_turn();
        let (due, _) = hub_step(&mut book, &rollout, 1_000);
        assert!(due);
        assert!(record_hub_failure(&mut book, &rollout, FailureCode::FetchFailed, 2_000));

        for now in [2_000, 2_001, 2_000 + HUB_FETCH_FIRST_MS - 1] {
            let (due, progress) = hub_step(&mut book, &rollout, now);
            assert!(!due, "not before its wait is over: {now}");
            assert_eq!((progress.state, progress.wave, progress.halted, progress.halted_code), (RolloutState::Rolling, HUB_WAVE, None, None), "{now}");
            assert_eq!(book.hub, HubEntry { state: NodeUpdateState::Waiting, code: Some(FailureCode::FetchFailed), at: 2_000, halted: false, progress: None, detail: None });
            assert_eq!(book.hub_retries, 1);
        }
        let (due, progress) = hub_step(&mut book, &rollout, 2_000 + HUB_FETCH_FIRST_MS);
        assert!(due, "its wait is over: begun again");
        assert_eq!(progress.state, RolloutState::Rolling);
        assert_eq!((book.hub.state, book.hub.code, book.hub_retries), (NodeUpdateState::Staging, None, 1));
        // Under way: never begun twice.
        assert!(!hub_step(&mut book, &rollout, 2_000 + HUB_FETCH_FIRST_MS + 1_000).0);

        // It comes back on the target: done, and nothing left counted.
        let decided = step(&mut book, &rollout, &[], None, &HubSide { running: TO, ..hub_side() }, 40_000, DEADLINE);
        assert_eq!(decided.progress.unwrap().state, RolloutState::Done);
        assert_eq!((book.hub.state, book.hub_retries), (NodeUpdateState::Done, 0));
    }

    /// Five tries again that fail too: the sixth failure halts the rollout
    /// for `fetch_failed`, said as such, until the member resumes it; then
    /// the hub's update is begun at once, with all five tries again its own.
    #[test]
    fn a_hubs_download_failing_six_times_halts_the_rollout_until_resumed() {
        let (rollout, mut book) = hub_turn();
        assert!(hub_step(&mut book, &rollout, 1_000).0);
        let mut now = 2_000;
        for retry in 1..=HUB_FETCH_RETRIES {
            assert!(record_hub_failure(&mut book, &rollout, FailureCode::FetchFailed, now));
            let (due, progress) = hub_step(&mut book, &rollout, now);
            assert!(!due && progress.state == RolloutState::Rolling, "try {retry}");
            assert!(!hub_step(&mut book, &rollout, now + hub_fetch_backoff_ms(retry) - 1).0, "try {retry}: not yet");
            now += hub_fetch_backoff_ms(retry);
            assert!(hub_step(&mut book, &rollout, now).0, "try {retry}: begun again");
            assert_eq!(book.hub_retries, retry);
            now += 5_000;
        }
        assert!(record_hub_failure(&mut book, &rollout, FailureCode::FetchFailed, now));
        let (due, progress) = hub_step(&mut book, &rollout, now);
        assert!(!due);
        assert_eq!((progress.state, progress.halted_code), (RolloutState::Halted, Some(FailureCode::FetchFailed)));
        assert_eq!(progress.halted.as_deref(), Some("The hub's update could not be downloaded in 6 tries"));
        assert!(book.hub.halted);
        assert_eq!((book.hub.state, book.hub.code), (NodeUpdateState::Failed, Some(FailureCode::FetchFailed)));
        // Halted for good: no wait ends it.
        assert!(!hub_step(&mut book, &rollout, now + 3_600_000).0);

        // Resumed: begun at once, and its next failed download is tried
        // again, not halted for.
        let resumed = FleetRollout { resumed_at: now + 1, ..rollout.clone() };
        let (due, progress) = hub_step(&mut book, &resumed, now + 2);
        assert!(due);
        assert_eq!(progress.state, RolloutState::Rolling);
        assert_eq!((book.hub.state, book.hub_retries), (NodeUpdateState::Staging, 0));
        assert!(record_hub_failure(&mut book, &resumed, FailureCode::FetchFailed, now + 10));
        assert_eq!(hub_step(&mut book, &resumed, now + 10).1.state, RolloutState::Rolling);
        assert_eq!(book.hub_retries, 1);
    }

    /// Any failure but a download's halts the rollout at once, as before,
    /// whatever tries again a download had: bytes that did not check, a
    /// swap or start that failed, a rollback, a deadline passed.
    #[test]
    fn a_hub_failure_other_than_its_download_halts_the_rollout_at_once() {
        let codes = [
            FailureCode::VerifyFailed,
            FailureCode::SwapFailed,
            FailureCode::StartFailed,
            FailureCode::NoArtifact,
            FailureCode::ReleaseUnavailable,
            FailureCode::Incompatible,
            FailureCode::Unsupported,
            FailureCode::TimedOut,
            FailureCode::Other,
        ];
        for retries in [0, 2] {
            for code in codes {
                let (rollout, mut book) = hub_turn();
                book.hub_retries = retries;
                assert!(hub_step(&mut book, &rollout, 1_000).0);
                assert!(record_hub_failure(&mut book, &rollout, code, 2_000));
                let (due, progress) = hub_step(&mut book, &rollout, 2_000);
                assert!(!due, "{code:?}");
                assert_eq!((progress.state, progress.halted_code), (RolloutState::Halted, Some(code)), "{code:?}");
                assert_eq!(progress.halted.as_deref(), Some("The hub's update did not finish"), "{code:?}");
                assert_eq!(book.hub_retries, retries, "{code:?}: never counted as a try again");
            }
            // Rolled back by the watchdog.
            let (rollout, mut book) = hub_turn();
            book.hub_retries = retries;
            book.hub = HubEntry { state: NodeUpdateState::RolledBack, code: Some(FailureCode::StartFailed), at: 2_000, halted: false, progress: None, detail: None };
            let (due, progress) = hub_step(&mut book, &rollout, 2_000);
            assert!(!due);
            assert_eq!((progress.state, progress.halted_code), (RolloutState::Halted, Some(FailureCode::StartFailed)));
            // Under way past its deadline.
            let (rollout, mut book) = hub_turn();
            book.hub_retries = retries;
            assert!(hub_step(&mut book, &rollout, 1_000).0);
            let (_, progress) = hub_step(&mut book, &rollout, 1_001 + DEADLINE);
            assert_eq!((progress.state, progress.halted_code), (RolloutState::Halted, Some(FailureCode::TimedOut)));
        }
    }

    /// A rollout started again, or resumed by the member while the hub
    /// waits to try again, counts none of the tries before: begun at once.
    #[test]
    fn a_new_rollout_or_a_resume_while_the_hub_waits_starts_its_tries_again() {
        let waiting = |book: &mut Book| {
            book.hub = HubEntry { state: NodeUpdateState::Waiting, code: Some(FailureCode::FetchFailed), at: 2_000, halted: false, progress: None, detail: None };
            book.hub_retries = 3;
        };
        let (rollout, mut book) = hub_turn();
        waiting(&mut book);
        assert!(!hub_step(&mut book, &rollout, 3_000).0, "still waiting");

        let again = FleetRollout { started_at: rollout.started_at + 10, ..rollout.clone() };
        let (due, progress) = hub_step(&mut book, &again, 3_000);
        assert!(due);
        assert_eq!((book.started_at, book.hub.state, book.hub.code, book.hub_retries), (again.started_at, NodeUpdateState::Staging, None, 0));
        assert_eq!(progress.state, RolloutState::Rolling);

        let (rollout, mut book) = hub_turn();
        waiting(&mut book);
        let resumed = FleetRollout { resumed_at: 2_500, ..rollout };
        assert!(hub_step(&mut book, &resumed, 3_000).0);
        assert_eq!((book.hub.state, book.hub.code, book.hub_retries), (NodeUpdateState::Staging, None, 0));
    }

    /// A book kept by an older hub reads with no tries again counted, and
    /// a book with none counted is kept as before, without the field.
    #[test]
    fn a_book_kept_before_tries_again_reads_with_none_counted() {
        let old: Book = serde_json::from_str(r#"{"target":"0.2.0","started_at":10,"hub":{"state":"failed","code":"fetch_failed","at":2000},"retries":0,"hold_until":0}"#).unwrap();
        assert_eq!((old.hub_retries, old.hub.state, old.hub.code), (0, NodeUpdateState::Failed, Some(FailureCode::FetchFailed)));
        assert!(!serde_json::to_string(&old).unwrap().contains("hub_retries"));
        let kept = Book { hub_retries: 2, ..old };
        let json = serde_json::to_string(&kept).unwrap();
        assert!(json.contains(r#""hub_retries":2"#), "{json}");
        assert_eq!(serde_json::from_str::<Book>(&json).unwrap(), kept);
    }

    /// A failure of the hub's own update lands only in the book of the
    /// rollout it was for: a late one of a rollout started again (a newer
    /// start, or another version) never halts the new one.
    #[test]
    fn a_hub_failure_lands_only_in_the_book_of_its_own_rollout() {
        let rollout = FleetRollout { include_hub: true, ..rolling_rollout() };
        let staging = HubEntry { state: NodeUpdateState::Staging, code: None, at: 1_000, halted: false, progress: None, detail: None };
        let book_of = |target: &str, started_at| Book { target: target.into(), started_at, hub: staging.clone(), ..Book::default() };

        let mut book = book_of(TO, 10);
        assert!(record_hub_failure(&mut book, &rollout, FailureCode::FetchFailed, 2_000));
        assert_eq!(book.hub, HubEntry { state: NodeUpdateState::Failed, code: Some(FailureCode::FetchFailed), at: 2_000, halted: false, progress: None, detail: None });

        for code in [FailureCode::DesktopManaged, FailureCode::NoWatchdog] {
            let mut book = book_of(TO, 10);
            assert!(record_hub_failure(&mut book, &rollout, code, 2_000));
            assert_eq!(book.hub, HubEntry { state: NodeUpdateState::Skipped, code: Some(code), at: 2_000, halted: false, progress: None, detail: None }, "{code:?}");
        }

        // A `v`-prefixed target is the same rollout.
        let with_v = FleetRollout { target_version: format!("v{TO}"), ..rollout.clone() };
        let mut book = book_of(TO, 10);
        assert!(record_hub_failure(&mut book, &with_v, FailureCode::SwapFailed, 2_000));
        assert_eq!(book.hub.state, NodeUpdateState::Failed);

        // Replanned for a newer start of the same version, or for another
        // version: left as it is.
        for mut book in [book_of(TO, 20), book_of("0.3.0", 10)] {
            let replanned = book.clone();
            assert!(!record_hub_failure(&mut book, &rollout, FailureCode::SwapFailed, 2_000), "{book:?}");
            assert_eq!(book, replanned);
        }
    }

    /// Two updates of the hub's own (a rollout called off and started again
    /// of the same version while the first staged) never run at once: the
    /// second waits until the first is through, so neither removes or
    /// clears the other's `.staging-<version>`.
    #[tokio::test]
    async fn the_hubs_own_updates_run_one_at_a_time() {
        use std::sync::atomic::AtomicUsize;
        let dir = std::env::temp_dir().join(format!("pill-fleet-one-at-a-time-{}-{}", std::process::id(), crate::now_ms()));
        let fleet = Fleet::new(&dir, FROM);
        let inside = Arc::new(AtomicUsize::new(0));
        let most = Arc::new(AtomicUsize::new(0));
        let order = Arc::new(Mutex::new(Vec::new()));
        let (first_in, first_entered) = tokio::sync::oneshot::channel::<()>();
        let work = |name: &'static str, entered: Option<tokio::sync::oneshot::Sender<()>>| {
            let (fleet, inside, most, order) = (fleet.clone(), inside.clone(), most.clone(), order.clone());
            tokio::spawn(async move {
                fleet
                    .one_hub_update(async {
                        let now = inside.fetch_add(1, Ordering::SeqCst) + 1;
                        most.fetch_max(now, Ordering::SeqCst);
                        order.lock().unwrap().push(format!("{name} in"));
                        if let Some(entered) = entered {
                            let _ = entered.send(());
                        }
                        // Staging takes a while: the other is let run meanwhile.
                        for _ in 0..20 {
                            tokio::task::yield_now().await;
                            tokio::time::sleep(std::time::Duration::from_millis(1)).await;
                        }
                        order.lock().unwrap().push(format!("{name} out"));
                        inside.fetch_sub(1, Ordering::SeqCst);
                    })
                    .await
            })
        };
        let first = work("first", Some(first_in));
        first_entered.await.unwrap();
        let second = work("second", None);
        first.await.unwrap();
        second.await.unwrap();
        assert_eq!(most.load(Ordering::SeqCst), 1, "never two at once");
        assert_eq!(*order.lock().unwrap(), ["first in", "first out", "second in", "second out"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Revoked mid-update on a cancelled rollout, before or after its
    /// cancel went: settled `skipped`, no cancel is sent to it, and nothing
    /// is left updating.
    #[test]
    fn a_node_revoked_mid_update_of_a_cancelled_rollout_settles_and_is_sent_no_cancel() {
        let rollout = cancelled_rollout();
        let mut book = mid_rollout_book(1_000);
        let views = mid_rollout_views();
        let first = step(&mut book, &rollout, &views, None, &hub_side(), 2_000, DEADLINE);
        assert_eq!(first.cancels.len(), 2);
        assert_eq!(book.nodes["draining"].cancelled_at, Some(2_000));
        assert_eq!(book.nodes["draining"].cancel_sent, Some(100));

        // Staging, draining and swapping are revoked.
        let left: Vec<NodeView> = views.into_iter().filter(|v| !["staging", "draining", "swapping"].contains(&v.id.as_str())).collect();
        let settled = step(&mut book, &rollout, &left, None, &hub_side(), 3_000, DEADLINE);
        assert!(settled.cancels.is_empty() && settled.orders.is_empty(), "{settled:?}");
        for id in ["staging", "draining", "swapping"] {
            let entry = &book.nodes[id];
            assert_eq!((entry.state, entry.connected), (NodeUpdateState::Skipped, false), "{id}");
            assert_eq!((entry.ordered.clone(), entry.cancel_sent, entry.cancelled_at), (None, None, None), "{id}");
        }
        let counts = settled.progress.expect("the counts go to the record").counts;
        assert_eq!((counts.updating, counts.waiting, counts.queued_offline), (0, 0, 0), "{counts:?}");
        assert_eq!(counts.failed, 1, "only the one that had failed before the cancel");
        assert_eq!(counts.skipped, 4);
        // Past the deadline, nothing of them fails.
        step(&mut book, &rollout, &left, None, &hub_side(), 3_000 + 2 * DEADLINE, DEADLINE);
        assert!(["staging", "draining", "swapping"].iter().all(|id| book.nodes[*id].state == NodeUpdateState::Skipped));
    }

    /// A node merely away (still paired, not connected) is never taken for
    /// revoked: its update under way and its queue stay as they are.
    #[test]
    fn a_node_merely_away_mid_update_is_never_taken_for_revoked() {
        let rollout = rolling_rollout();
        let mut book = mid_rollout_book(1_000);
        let mut views = mid_rollout_views();
        for v in &mut views {
            if ["staging", "draining", "swapping"].contains(&v.id.as_str()) {
                v.connected = false;
            }
        }
        let decided = step(&mut book, &rollout, &views, None, &hub_side(), 2_000, DEADLINE);
        assert_eq!(book.nodes["staging"].state, NodeUpdateState::Staging);
        assert_eq!(book.nodes["draining"].state, NodeUpdateState::Draining);
        assert_eq!(book.nodes["swapping"].state, NodeUpdateState::Swapping);
        assert!(["staging", "draining", "swapping"].iter().all(|id| book.nodes[*id].ordered.is_some()), "still under way");
        assert_eq!(book.nodes["away"].state, NodeUpdateState::QueuedOffline);
        let counts = decided.progress.unwrap().counts;
        // The three away mid-update, and the waiting one ordered now.
        assert_eq!((counts.updating, counts.skipped, counts.queued_offline), (4, 1, 1), "{counts:?}");
        // At the deadline the swapping one fails as before: away, not gone.
        step(&mut book, &rollout, &views, None, &hub_side(), 2_000 + DEADLINE, DEADLINE);
        assert_eq!((book.nodes["swapping"].state, book.nodes["swapping"].code), (NodeUpdateState::Failed, Some(FailureCode::TimedOut)));
    }

    /// Cancelled mid-update, then the same version started again: the book
    /// is planned afresh (no cancel or deadline of the old one carried
    /// over), the progress names the new start, and a step of the old
    /// cancelled rollout read late leaves the new book alone.
    #[test]
    fn a_cancel_then_a_start_of_the_same_version_plans_a_fresh_book() {
        let cancelled = cancelled_rollout();
        let mut book = mid_rollout_book(1_000);
        let views = mid_rollout_views();
        step(&mut book, &cancelled, &views, None, &hub_side(), 2_000, DEADLINE);
        assert!(book.nodes["staging"].cancelled_at.is_some());

        let again = FleetRollout { started_at: 3_000, ..rolling_rollout() };
        let decided = step(&mut book, &again, &views, None, &hub_side(), 3_000, DEADLINE);
        assert_eq!((book.target.as_str(), book.started_at), (TO, 3_000));
        assert!(book.nodes.values().all(|e| e.cancelled_at.is_none() && e.cancel_sent.is_none()), "{:?}", book.nodes);
        assert!(book.nodes.values().all(|e| !matches!(e.state, NodeUpdateState::Failed | NodeUpdateState::RolledBack)), "nothing of the old one is counted");
        assert_eq!(decided.progress.unwrap().started_at, 3_000);

        let fresh = book.clone();
        let late = step(&mut book, &cancelled, &views, None, &hub_side(), 4_000, DEADLINE);
        assert_eq!(late, Step::default());
        assert_eq!(book, fresh);
    }

    /// What `fleet.status` and `places.list` show of a part: an update
    /// under way the node is seen back from on the target is done; anything
    /// else is the part as kept.
    #[test]
    fn a_part_shows_done_once_its_node_is_back_on_the_target() {
        let mut back = view("n", 5);
        back.version = TO.into();
        let swapping = part(NodeUpdateState::Swapping, Some("o"), 1);
        assert_eq!(shown(&swapping, Some(&back), TO), NodeUpdateState::Done);
        assert_eq!(shown(&swapping, Some(&view("n", 5)), TO), NodeUpdateState::Swapping, "still on the old version");
        assert_eq!(shown(&swapping, None, TO), NodeUpdateState::Swapping);
        let away = NodeView { connected: false, ..back.clone() };
        assert_eq!(shown(&swapping, Some(&away), TO), NodeUpdateState::Swapping);
        let failed = part(NodeUpdateState::Failed, None, 1);
        assert_eq!(shown(&failed, Some(&back), TO), NodeUpdateState::Failed, "settled parts are shown as kept");
    }

    #[test]
    fn the_release_check_interval_follows_the_channel_and_the_override_beats_both() {
        assert_eq!(check_every_ms_for("redpill", None), 10 * 60_000);
        assert_eq!(check_every_ms_for("stable", None), 6 * 3_600_000);
        assert_eq!(check_every_ms_for("a channel of later", None), STABLE_CHECK_MS, "anything else is as careful as stable");
        for channel in ["redpill", "stable"] {
            assert_eq!(check_every_ms_for(channel, Some(5_000)), 5_000, "{channel}: the override, whatever the channel");
            assert_eq!(check_every_ms_for(channel, Some(0)), 0, "{channel}: 0 is never");
        }
    }

    #[test]
    fn a_failed_look_is_tried_again_later_each_time_and_never_past_the_interval() {
        const MIN: u64 = 60_000;
        let failures = [0, 1, 2, 3, 4, u32::MAX];
        let waits = |every: u64| failures.map(|n| check_retry_ms_for(n, every));
        assert_eq!(waits(STABLE_CHECK_MS), [MIN, MIN, 5 * MIN, 15 * MIN, 60 * MIN, 60 * MIN]);
        assert_eq!(waits(REDPILL_CHECK_MS), [MIN, MIN, 5 * MIN, 10 * MIN, 10 * MIN, 10 * MIN]);
        assert_eq!(waits(check_every_ms_for("stable", Some(5_000))), [5_000; 6], "an override shorter than a step wins");
        assert_eq!(waits(0), [0; 6]);
    }

    /// The workspace, switched to `channel` by its owner.
    async fn follow(record: &Record, owner: &pill_proto::MemberId, channel: &str) {
        let switch = Command::WorkspaceSetReleaseChannel(pill_proto::fleet::SetReleaseChannel { release_channel: channel.into() });
        record.apply(pill_proto::Envelope::new(format!("follow-{channel}"), Actor::Member { member: owner.clone() }, switch)).await.unwrap();
    }

    fn looked(fleet: &Fleet, at: tokio::time::Instant, channel: &str) {
        *fleet.looked.lock().unwrap() = Some(Look { at, channel: channel.to_owned(), ok: true, failures: 0 });
    }

    /// The last look kept as the `failures`th in a row to fail on `channel`.
    fn look_failed(fleet: &Fleet, at: tokio::time::Instant, channel: &str, failures: u32) {
        *fleet.looked.lock().unwrap() = Some(Look { at, channel: channel.to_owned(), ok: false, failures });
    }

    #[tokio::test]
    async fn a_look_is_due_by_the_channel_followed_and_at_once_after_a_switch_nobody_said() {
        use crate::nodes::door_tests::{scratch, with_a_node};
        let dir = scratch("check-due");
        let (record, owner, _node, _transcripts) = with_a_node(&dir).await;
        let fleet = Fleet::new(&dir.join("fleet"), "0.1.0").with_release_check(None);
        let _ = fleet.record.set(record.clone());
        let t0 = tokio::time::Instant::now();
        let min = |m: u64| t0 + Duration::from_secs(m * 60);

        // No workspace seen yet: never due, and nothing read to say so.
        assert!(!fleet.check_due(t0));
        // The rollout's tick reads the workspace; the channel is seen there.
        let _ = fleet.workspace().await;

        // Never looked: due at once.
        assert!(fleet.check_due(t0));

        // Stable: every six hours.
        looked(&fleet, t0, "stable");
        assert!(!fleet.check_due(min(9)));
        assert!(!fleet.check_due(min(11)), "stable is not looked at every ten minutes");
        assert!(!fleet.check_due(min(6 * 60 - 1)));
        assert!(fleet.check_due(min(6 * 60)));

        // Redpill: every ten minutes.
        follow(&record, &owner, "redpill").await;
        let _ = fleet.workspace().await;
        looked(&fleet, t0, "redpill");
        assert!(!fleet.check_due(min(9)));
        assert!(fleet.check_due(min(10)));

        // Switched to redpill with the last look on stable, and the hub
        // never told: at the next tick, never six hours on.
        looked(&fleet, t0, "stable");
        assert!(fleet.check_due(t0 + Duration::from_secs(1)), "a switch is noticed at the next tick");
        // And back to stable with the last look on redpill: the new
        // channel is looked on once, then every six hours.
        follow(&record, &owner, "stable").await;
        let _ = fleet.workspace().await;
        looked(&fleet, t0, "redpill");
        assert!(fleet.check_due(t0 + Duration::from_secs(1)));
        looked(&fleet, t0, "stable");
        assert!(!fleet.check_due(min(10)));

        // The override beats the channel; 0 turns the periodic look off.
        *fleet.release_check_ms.lock().unwrap() = Some(5_000);
        assert!(fleet.check_due(t0 + Duration::from_secs(5)));
        *fleet.release_check_ms.lock().unwrap() = Some(0);
        assert!(fleet.checks_off());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_failed_look_is_due_again_by_its_backoff_until_one_gets_an_answer() {
        use crate::nodes::door_tests::{scratch, with_a_node};
        let dir = scratch("check-due-failed");
        let (record, owner, _node, _transcripts) = with_a_node(&dir).await;
        let fleet = Fleet::new(&dir.join("fleet"), "0.1.0").with_release_check(None);
        let _ = fleet.record.set(record.clone());
        let t0 = tokio::time::Instant::now();
        // Due once `ms` passed since the last look, and not a moment before.
        let due_at = |ms: u64| !fleet.check_due(t0 + Duration::from_millis(ms - 1)) && fleet.check_due(t0 + Duration::from_millis(ms));
        const MIN: u64 = 60_000;

        let _ = fleet.workspace().await;
        for (failures, wait) in [(0, MIN), (1, MIN), (2, 5 * MIN), (3, 15 * MIN), (4, 60 * MIN), (u32::MAX, 60 * MIN)] {
            look_failed(&fleet, t0, "stable", failures);
            assert!(due_at(wait), "stable, {failures} failed: {wait} ms");
        }
        // An answer: six hours again.
        looked(&fleet, t0, "stable");
        assert!(due_at(STABLE_CHECK_MS));

        // A switch of tracks never waits out the other channel's backoff.
        look_failed(&fleet, t0, "stable", 4);
        follow(&record, &owner, "redpill").await;
        let _ = fleet.workspace().await;
        assert!(fleet.check_due(t0), "due at once on the channel switched to");

        // Redpill: never longer than its ten minutes.
        for (failures, wait) in [(1, MIN), (2, 5 * MIN), (3, 10 * MIN), (4, 10 * MIN)] {
            look_failed(&fleet, t0, "redpill", failures);
            assert!(due_at(wait), "redpill, {failures} failed: {wait} ms");
        }
        looked(&fleet, t0, "redpill");
        assert!(due_at(REDPILL_CHECK_MS));

        // Nor longer than the override.
        *fleet.release_check_ms.lock().unwrap() = Some(5_000);
        for failures in [1, 4] {
            look_failed(&fleet, t0, "redpill", failures);
            assert!(due_at(5_000), "override, {failures} failed");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A Redpill release of `version` (`seq`), signed, as `redpill`'s newest on `mirror`.
    fn publish_redpill(mirror: &Path, version: &str, seq: u64) {
        let now = crate::now_ms() as u64 / 1000;
        let manifest = pill_release::Manifest {
            schema: 1,
            channel: "redpill".into(),
            version: version.into(),
            manifest_seq: seq,
            published_at: now,
            expires_at: now + 30 * 86_400,
            root_version: 1,
            commit: "0".repeat(40),
            protocol_range: pill_release::manifest::ProtocolRange { min: 1, max: pill_proto::wire::WIRE_VERSION },
            min_node_version: "0.1.0".into(),
            min_native_version: None,
            interrupts_threads: None,
            node_version: String::new(),
            schema_version: 0,
            notes: String::new(),
            installers: Default::default(),
            artifacts: vec![],
        };
        let text = manifest.render();
        let sig = pill_release::sshsig::sign_ed25519(&pill_release::keys::test::redpill_primary(), text.as_bytes(), pill_release::MANIFEST_NAMESPACE);
        std::fs::create_dir_all(mirror.join("channels")).unwrap();
        std::fs::write(mirror.join("channels/redpill.json"), &text).unwrap();
        std::fs::write(mirror.join("channels/redpill.json.sig"), &sig).unwrap();
    }

    /// A Redpill manifest of `version`, hub-only naming `node_version` when
    /// it is another, expiring at `expires_at`: its text and signature.
    fn signed_redpill(version: &str, seq: u64, node_version: &str, expires_at: u64) -> (String, String) {
        let manifest = pill_release::Manifest {
            schema: 1,
            channel: "redpill".into(),
            version: version.into(),
            manifest_seq: seq,
            published_at: 1,
            expires_at,
            root_version: 1,
            commit: "0".repeat(40),
            protocol_range: pill_release::manifest::ProtocolRange { min: 1, max: pill_proto::wire::WIRE_VERSION },
            min_node_version: "0.1.0".into(),
            min_native_version: None,
            interrupts_threads: (node_version != version).then_some(false),
            node_version: node_version.into(),
            schema_version: 0,
            notes: String::new(),
            installers: Default::default(),
            artifacts: vec![],
        };
        let text = manifest.render();
        let sig = pill_release::sshsig::sign_ed25519(&pill_release::keys::test::redpill_primary(), text.as_bytes(), pill_release::MANIFEST_NAMESPACE);
        (text, sig)
    }

    /// A rollout's node build pinned beside its release, expired since
    /// (a machine away a while, a resume): dropped, and the copy the release
    /// carries (re-signed to expire with it, under a later seq) pinned in its
    /// place. The old pin checked again never overwrites the copy kept.
    #[tokio::test]
    async fn an_expired_pinned_node_build_gives_way_to_the_copy_the_release_carries() {
        use sha2::Digest;
        let (node, to) = ("0.2.0-redpill.3", "0.2.0-redpill.5");
        let dir = scratch("node-pin-expired");
        let data = dir.join("fleet");
        std::fs::create_dir_all(&data).unwrap();
        pill_release::keys::test::seed_trust(&data).unwrap();
        let mirror = dir.join("mirror");
        let later = crate::now_ms() as u64 / 1000 + 20 * 86_400;
        let write = |path: &Path, (text, sig): &(String, String)| {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
            std::fs::write(format!("{}.sig", path.display()), sig).unwrap();
        };
        let own = signed_redpill(node, 3, node, 2);
        write(&mirror.join(format!("v{node}/manifest.json")), &own);
        write(&mirror.join(format!("v{to}/manifest.json")), &signed_redpill(to, 5, node, later));
        let carried = signed_redpill(node, 4, node, later);
        write(&mirror.join(format!("v{to}/{}", crate::release::NODE_MANIFEST)), &carried);
        let mut fleet = Fleet::new(&data, to).with_release_check(None);
        Arc::get_mut(&mut Arc::get_mut(&mut fleet).unwrap().releases).unwrap().on_mirror(format!("file://{}", mirror.display()));

        // Pinned when the build's own copy was good: expired since.
        let release = fleet.releases.own_release(to, "redpill").await.unwrap();
        let old = Release { manifest: pill_release::Manifest::parse(own.0.as_bytes()).unwrap(), bytes: own.0.clone().into_bytes(), signatures: vec![own.1.clone()] };
        let mut pin = Pinned::of(&release).unwrap();
        pin.node_release = PinnedNode::of(&old);
        {
            let mut book = fleet.lock();
            book.pinned = Some(pin);
            fleet.keep_book(&mut book);
        }
        let rollout = FleetRollout { target_version: to.into(), channel: "redpill".into(), state: RolloutState::Rolling, include_hub: false, ..cancelled_rollout() };
        let (got, ordered) = fleet.target_release(&rollout).await.unwrap();
        assert_eq!(got.manifest.version, to);
        assert_eq!((ordered.manifest.version.as_str(), ordered.manifest.manifest_seq, ordered.manifest.expires_at), (node, 4, later), "the carried copy");
        let sha = |text: &str| pill_release::trust::hex(&sha2::Sha256::digest(text.as_bytes()));
        let pinned_node = fleet.lock().pinned.as_ref().and_then(|p| p.node_release.clone()).expect("pinned again");
        assert_eq!(pinned_node.sha256, sha(&carried.0));
        // Pinned, it is ordered again as it is.
        let (_, again) = fleet.target_release(&rollout).await.unwrap();
        assert_eq!(again.bytes, carried.0.as_bytes());
        // The old pin checked again: never kept over the copy held, nor on the disk.
        fleet.releases.pinned(node, own.0.as_bytes(), std::slice::from_ref(&own.1), &sha(&own.0), "redpill").unwrap();
        assert_eq!(fleet.releases.held_release(node, "redpill").unwrap().manifest.manifest_seq, 4);
        let kept = pill_release::Manifest::parse(&std::fs::read(data.join(format!("releases/v{node}/manifest.json"))).unwrap()).unwrap();
        assert_eq!(kept.manifest_seq, 4);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn offer(version: &str, interrupts_threads: bool, updates_nodes: bool, updates_hub: bool) -> UpdateAvailable {
        UpdateAvailable { version: version.into(), manifest_seq: 1, published_at: 1, notes: String::new(), checked_at: 1, interrupts_threads, updates_nodes, updates_hub }
    }

    /// What auto-update starts, mode by mode and rollout by rollout.
    #[test]
    fn auto_update_starts_only_what_its_mode_allows_and_nothing_tried_and_stopped() {
        let quiet = offer("v0.2.0", false, true, true);
        let loud = offer("0.2.0", true, true, true);
        let started = |mode, available: &UpdateAvailable, rollout: Option<&FleetRollout>, swaps| auto_start_of(mode, Some(available), "stable", rollout, swaps, FROM, &AutoUpdateSchedule::default(), 0);
        let want = FleetAutoStart { version: "0.2.0".into(), channel: "stable".into(), include_hub: true };

        // Off, or nothing offered: nothing.
        assert_eq!(started(AutoUpdate::Off, &quiet, None, true), None);
        assert_eq!(auto_start_of(AutoUpdate::All, None, "stable", None, true, FROM, &AutoUpdateSchedule::default(), 0), None);
        // An update of the hub no newer than the hub runs: never tried. A
        // catch-up of the machines alone is of the release the hub runs.
        for same_or_older in ["0.1.0", "v0.1.0+1a2b3c4", "0.0.9"] {
            assert_eq!(started(AutoUpdate::All, &offer(same_or_older, false, true, true), None, true), None, "{same_or_older}");
        }
        assert_eq!(started(AutoUpdate::All, &offer("0.1.0", false, true, false), None, true).map(|s| s.include_hub), Some(false));
        // Non-interrupting: only a release that interrupts no thread.
        assert_eq!(started(AutoUpdate::NonInterrupting, &quiet, None, true), Some(want.clone()), "the `v` is dropped");
        assert_eq!(started(AutoUpdate::NonInterrupting, &loud, None, true), None);
        // All: both.
        assert_eq!(started(AutoUpdate::All, &loud, None, true), Some(want.clone()));
        // A catch-up of the machines alone: the hub stays out.
        let catch_up = offer("0.2.0", true, true, false);
        assert_eq!(started(AutoUpdate::All, &catch_up, None, false), Some(FleetAutoStart { include_hub: false, ..want.clone() }));

        // A rollout under way, of anything: never replaced.
        for state in [RolloutState::Rolling, RolloutState::Paused] {
            let under_way = FleetRollout { target_version: "0.1.9".into(), channel: "stable".into(), state, include_hub: true, ..cancelled_rollout() };
            assert_eq!(started(AutoUpdate::All, &loud, Some(&under_way), true), None, "{state:?}");
        }
        // The same offer halted, cancelled or done: never again by itself.
        // Another version, channel or scope: started.
        for state in [RolloutState::Halted, RolloutState::Cancelled, RolloutState::Done] {
            let same = FleetRollout { target_version: "0.2.0".into(), channel: "stable".into(), state, include_hub: true, ..cancelled_rollout() };
            assert_eq!(started(AutoUpdate::All, &loud, Some(&same), true), None, "{state:?}");
            let older = FleetRollout { target_version: "0.1.9".into(), ..same.clone() };
            assert_eq!(started(AutoUpdate::All, &loud, Some(&older), true), Some(want.clone()), "{state:?}");
            let elsewhere = FleetRollout { channel: "redpill".into(), ..same.clone() };
            assert_eq!(started(AutoUpdate::All, &loud, Some(&elsewhere), true), Some(want.clone()), "{state:?}");
            let nodes_only = FleetRollout { include_hub: false, ..same.clone() };
            assert_eq!(started(AutoUpdate::All, &loud, Some(&nodes_only), true), Some(want.clone()), "{state:?}");
        }

        // The hub's alone, on a hub that does not swap itself (the desktop
        // app's, or none watching it): nothing to do, never started.
        let hub_alone = offer("0.2.0", false, false, true);
        assert_eq!(started(AutoUpdate::All, &hub_alone, None, false), None);
        assert_eq!(started(AutoUpdate::All, &hub_alone, None, true), Some(want.clone()));
        assert_eq!(started(AutoUpdate::All, &quiet, None, false), Some(want), "the machines still have something to do");
    }

    /// Inside its window alone, whatever the mode: the schedule holds back
    /// only what the mode and the rollout would let start.
    #[test]
    fn auto_update_starts_only_while_its_schedule_is_open() {
        use pill_proto::fleet::AutoUpdateTiming;
        let quiet = offer("0.2.0", false, true, true);
        let night = AutoUpdateSchedule { timing: AutoUpdateTiming::Night, ..Default::default() };
        let at = |mode, schedule: &AutoUpdateSchedule, minute| auto_start_of(mode, Some(&quiet), "stable", None, true, FROM, schedule, minute).is_some();
        assert!(at(AutoUpdate::All, &night, 120) && at(AutoUpdate::NonInterrupting, &night, 299));
        assert!(!at(AutoUpdate::All, &night, 119) && !at(AutoUpdate::All, &night, 300) && !at(AutoUpdate::Off, &night, 120));
        assert!(at(AutoUpdate::All, &AutoUpdateSchedule::default(), 720));
    }

    /// The window is read in the schedule's zone, else the workspace's.
    #[tokio::test]
    async fn a_schedules_window_is_read_in_its_own_zone_else_the_workspaces() {
        use crate::nodes::door_tests::{scratch, with_a_node};
        let dir = scratch("auto-zone");
        let (record, owner, _node, _transcripts) = with_a_node(&dir).await;
        let _ = owner;
        let mut ws = row(&record).await;
        // Noon UTC.
        let noon = 1_800_000_000_000 - (1_800_000_000_000 % 86_400_000) + 12 * 3_600_000;
        ws.timezone = "Asia/Dubai".into();
        assert_eq!(schedule_minute(&ws, noon), 16 * 60);
        ws.auto_update_schedule.timezone = Some("Asia/Tokyo".into());
        assert_eq!(schedule_minute(&ws, noon), 21 * 60);
        drop(record);
        let _ = std::fs::remove_dir_all(&dir);
    }

    async fn set_downloads(record: &Record, owner: &pill_proto::MemberId, on: bool) {
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let set = Command::WorkspaceSetAutoUpdate(pill_proto::fleet::SetAutoUpdate { auto_download: Some(on), ..Default::default() });
        let id = format!("downloads-{}", N.fetch_add(1, Ordering::Relaxed));
        record.apply(pill_proto::Envelope::new(id, Actor::Member { member: owner.clone() }, set)).await.unwrap();
    }

    fn cli(version: &str, os: &str, arch: &str, bytes: &[u8], mirror: &Path) -> pill_release::Artifact {
        use sha2::{Digest, Sha256};
        let name = format!("pill-v{version}-{os}-{arch}.tar.gz");
        let url = format!("file://{}", mirror.join(&name).display());
        pill_release::Artifact { name, os: os.into(), arch: arch.into(), kind: "cli".into(), sha256: pill_release::trust::hex(&Sha256::digest(bytes)), size: bytes.len() as u64, url, mirrors: vec![] }
    }

    /// `redpill`'s newest on `mirror`: `version`, with a file for this
    /// system (put there when `there`), signed.
    fn publish_with_file(mirror: &Path, version: &str, seq: u64, bytes: &[u8], there: bool) -> String {
        let artifact = cli(version, pill_release::manifest::this_os(), pill_release::manifest::this_arch(), bytes, mirror);
        let name = artifact.name.clone();
        publish_artifact(mirror, version, seq, artifact);
        if there {
            std::fs::write(mirror.join(&name), bytes).unwrap();
        }
        name
    }

    /// `redpill`'s newest on `mirror`: `version`, of the one file, signed.
    fn publish_artifact(mirror: &Path, version: &str, seq: u64, artifact: pill_release::Artifact) {
        let (text, _) = signed_redpill(version, seq, version, u64::MAX / 2);
        let mut manifest = pill_release::Manifest::parse(text.as_bytes()).unwrap();
        manifest.artifacts = vec![artifact];
        let text = manifest.render();
        let sig = pill_release::sshsig::sign_ed25519(&pill_release::keys::test::redpill_primary(), text.as_bytes(), pill_release::MANIFEST_NAMESPACE);
        std::fs::create_dir_all(mirror.join("channels")).unwrap();
        std::fs::write(mirror.join("channels/redpill.json"), &text).unwrap();
        std::fs::write(mirror.join("channels/redpill.json.sig"), &sig).unwrap();
    }

    /// A hub of `redpill` with one machine paired, `Studio`, and a fleet of
    /// the test's own on it: what the hub does by itself is ended, so no
    /// other fleet steps its rollout.
    struct WithMachine {
        dir: PathBuf,
        hub: crate::Hub,
        owner: pill_proto::MemberId,
        node: NodeId,
        fleet: Arc<Fleet>,
        mirror: PathBuf,
        address: std::net::SocketAddr,
        listening: tokio::task::JoinHandle<()>,
    }

    impl WithMachine {
        async fn start(name: &str, desktop_managed: bool) -> WithMachine {
            use crate::nodes::door_tests::{scratch, KEY};
            use pill_proto::command::NodePair;
            let dir = scratch(name);
            let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
            let config = crate::Config::at(dir.join("hub"));
            std::fs::create_dir_all(dir.join("hub")).unwrap();
            let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
            let mut hub = crate::Hub::start(config, clock).await.unwrap();
            for task in hub.tasks.drain(..) {
                task.abort();
                let _ = task.await;
            }
            let pair = Command::NodePair(NodePair { id: None, name: "Studio".into(), public_key: crate::keys::digest(KEY) });
            let node = match hub.record.apply(pill_proto::Envelope::new("pair", Actor::Member { member: owner.clone() }, pair)).await.unwrap().output {
                pill_proto::Output::Created { row } => NodeId::parse(&row.id).unwrap(),
                other => panic!("{other:?}"),
            };
            crate::mirror(&hub.record, &hub.keys).await.unwrap();
            follow(&hub.record, &owner, "redpill").await;
            let (address, listening) = hub.nodes.listen("127.0.0.1:0").await.unwrap();

            let (data, mirror) = (dir.join("fleet"), dir.join("mirror"));
            std::fs::create_dir_all(&data).unwrap();
            std::fs::create_dir_all(&mirror).unwrap();
            pill_release::keys::test::seed_trust(&data).unwrap();
            let mut fleet = Fleet::new(&data, FROM);
            {
                let own = Arc::get_mut(&mut fleet).unwrap();
                own.desktop_managed = desktop_managed;
                let releases = Arc::get_mut(&mut own.releases).unwrap();
                releases.over_http();
                releases.on_mirror(format!("file://{}", mirror.display()));
            }
            WithMachine { dir, hub, owner, node, fleet, mirror, address, listening }
        }

        /// The machine connects, running `version`: its line.
        async fn connect(&self, version: &str) -> tokio_tungstenite::WebSocketStream<tokio::net::TcpStream> {
            use futures_util::SinkExt;
            let tcp = tokio::net::TcpStream::connect(self.address).await.unwrap();
            let (mut line, _) = tokio_tungstenite::client_async(format!("ws://{}/", self.address), tcp).await.unwrap();
            let hello = json!({
                "frame": "hello", "wire": pill_proto::wire::WIRE_VERSION, "node": self.node, "key": crate::nodes::door_tests::KEY, "engine": "stand-in",
                "version": version, "binary_version": version, "protocol_version": pill_proto::wire::WIRE_VERSION, "arch": "x86_64",
                "capabilities": [CAP_SELF_UPDATE, pill_proto::fleet::release_channel_capability("redpill")],
            });
            line.send(tokio_tungstenite::tungstenite::Message::Text(hello.to_string())).await.unwrap();
            for _ in 0..1_000 {
                if self.hub.nodes.list().iter().any(|n| n.id == self.node && n.now.connected && n.now.binary_version == version) {
                    return line;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            panic!("the machine never connected");
        }

        /// The newest on the mirror by its version too, as a start asks for it.
        fn by_version(&self, version: &str) {
            let at = self.mirror.join(format!("v{version}"));
            std::fs::create_dir_all(&at).unwrap();
            for (from, to) in [("redpill.json", "manifest.json"), ("redpill.json.sig", "manifest.json.sig")] {
                std::fs::copy(self.mirror.join("channels").join(from), at.join(to)).unwrap();
            }
        }

        async fn start_rollout(&self, id: &str, version: &str) -> FleetRollout {
            let start = Command::FleetUpdateStart(pill_proto::fleet::FleetUpdateStart { version: Some(version.into()), include_hub: true });
            self.hub.record.apply(pill_proto::Envelope::new(id, Actor::Member { member: self.owner.clone() }, start)).await.unwrap();
            row(&self.hub.record).await.fleet.unwrap()
        }

        async fn end(self) {
            self.listening.abort();
            self.hub.stop().await;
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// A hub that does not swap itself has nothing to roll out with no
    /// machine behind the release: refused in words the app shows, never
    /// begun to end at once with everything as it was. One behind, one away
    /// or a list that cannot be read is let through, and so is every start on
    /// a hub that swaps itself.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_hub_that_does_not_swap_itself_starts_no_rollout_with_nothing_in_it() {
        for (desktop_managed, said) in [(true, "This hub updates with the desktop app"), (false, "This hub updates by hand")] {
            let w = WithMachine::start(if desktop_managed { "noop-desktop" } else { "noop-by-hand" }, desktop_managed).await;
            publish_redpill(&w.mirror, "0.2.0-redpill.4", 4);
            w.by_version("0.2.0-redpill.4");
            let ws = row(&w.hub.record).await;
            let start = |ws: Workspace| {
                let fleet = w.fleet.clone();
                async move { fleet.check_start(Some("0.2.0-redpill.4"), true, &ws).await }
            };
            assert_eq!(start(ws.clone()).await, Ok(()), "no machine could be read");
            w.fleet.attach(w.hub.record.clone(), &w.hub.nodes);
            assert_eq!(start(ws.clone()).await, Ok(()), "one away, its version not known");
            let behind = w.connect("0.1.0").await;
            assert_eq!(start(ws.clone()).await, Ok(()), "one behind");
            drop(behind);
            let _there = w.connect("0.2.0-redpill.4").await;
            assert_eq!(start(ws.clone()).await, Err(said.to_owned()));
            // The machine that goes with the hub is none of its own.
            let local = Workspace { local_node: Some(w.node.clone()), ..ws.clone() };
            let _behind = w.connect("0.1.0").await;
            assert_eq!(start(local).await, Err(said.to_owned()));
            // The release the hub runs already: no more to do, with no machine behind it.
            let data = w.dir.join("fleet-same");
            std::fs::create_dir_all(&data).unwrap();
            pill_release::keys::test::seed_trust(&data).unwrap();
            let mut same = Arc::into_inner(Fleet::new(&data, "0.2.0-redpill.4")).expect("this test's own");
            same.desktop_managed = desktop_managed;
            Arc::get_mut(&mut same.releases).unwrap().on_mirror(format!("file://{}", w.mirror.display()));
            same.attach(w.hub.record.clone(), &w.hub.nodes);
            assert_eq!(same.check_start(Some("0.2.0-redpill.4"), false, &ws).await, Ok(()), "one behind it");
            let there = w.connect("0.2.0-redpill.4").await;
            assert_eq!(same.check_start(Some("0.2.0-redpill.4"), false, &ws).await, Err(said.to_owned()));
            drop(there);
            let status = w.fleet.status(&Default::default(), None).await;
            assert_eq!((&status["desktop_managed"], &status["hub_swaps_self"]), (&json!(desktop_managed), &json!(false)));
            w.fleet.swaps.store(true, Ordering::Relaxed);
            let _there = w.connect("0.2.0-redpill.4").await;
            assert_eq!(start(ws).await, Ok(()), "the hub's own update is work enough");
            assert_eq!(w.fleet.status(&Default::default(), None).await["hub_swaps_self"], json!(true));
            w.end().await;
        }
    }

    /// The hub's part in the last rollout says nothing of one started since,
    /// though it is of the same version: "stays on" is never shown before
    /// the hub's turn has come.
    #[tokio::test]
    async fn the_hubs_part_in_the_last_rollout_is_never_shown_as_this_ones() {
        use crate::nodes::door_tests::{scratch, with_a_node};
        let dir = scratch("stale-hub-part");
        let (record, owner, _node, _transcripts) = with_a_node(&dir).await;
        let fleet = Fleet::new(&dir.join("fleet"), FROM);
        let _ = fleet.record.set(record.clone());
        let skipped = HubEntry { state: NodeUpdateState::Skipped, code: Some(FailureCode::DesktopManaged), at: 1_000, halted: false, progress: None, detail: None };
        *fleet.lock() = Book { target: TO.into(), started_at: 1_000, hub: skipped, ..Book::default() };
        let start = Command::FleetUpdateStart(pill_proto::fleet::FleetUpdateStart { version: Some(TO.into()), include_hub: true });
        record.apply(pill_proto::Envelope::new("again", Actor::Member { member: owner }, start)).await.unwrap();
        let started_at = row(&record).await.fleet.unwrap().started_at;
        assert_ne!(started_at, 1_000);
        let hub = fleet.status(&Default::default(), None).await["hub"].clone();
        assert_eq!(hub, serde_json::to_value(HubEntry::default()).unwrap());
        // Once the book is this rollout's, its hub's part is.
        fleet.lock().started_at = started_at;
        let hub = fleet.status(&Default::default(), None).await["hub"].clone();
        assert_eq!((&hub["state"], &hub["code"]), (&json!("skipped"), &json!("desktop_managed")));
        assert!(hub.get("detail").is_none(), "{hub}");
        // Rolled back: why, too.
        fleet.lock().hub = HubEntry { state: NodeUpdateState::RolledBack, code: Some(FailureCode::StartFailed), at: 2_000, halted: true, progress: None, detail: Some("it exited (3) before it was healthy".into()) };
        let hub = fleet.status(&Default::default(), None).await["hub"].clone();
        assert_eq!((&hub["state"], &hub["detail"]), (&json!("rolled_back"), &json!("it exited (3) before it was healthy")));
        drop(record);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Why the rollout's own update was rolled back is said by
    /// `fleet.status` until the rollout is resumed, whatever the watchdog
    /// did since by hand; what the rollback left, only as `last.json` and
    /// the disk have it now.
    #[tokio::test]
    async fn a_rolled_back_hub_says_why_and_only_what_is_still_left() {
        use crate::nodes::door_tests::{scratch, with_a_node};
        let dir = scratch("rolled-back-status");
        let (record, owner, _node, _transcripts) = with_a_node(&dir).await;
        let data = dir.join("fleet");
        let (snapshot, last_json) = (data.join("backups/pre-0.2.0"), data.join("upgrade/last.json"));
        std::fs::create_dir_all(&snapshot).unwrap();
        std::fs::create_dir_all(data.join("upgrade")).unwrap();
        let fleet = Fleet::new(&data, FROM);
        let _ = fleet.record.set(record.clone());
        let start = Command::FleetUpdateStart(pill_proto::fleet::FleetUpdateStart { version: Some(TO.into()), include_hub: true });
        record.apply(pill_proto::Envelope::new("go", Actor::Member { member: owner }, start)).await.unwrap();
        swapping(&fleet, TO);
        fleet.lock().started_at = row(&record).await.fleet.unwrap().started_at;
        let says = |last: Value| std::fs::write(&last_json, last.to_string()).unwrap();
        let (why, kept) = ("it exited (1) before it was healthy", "; the databases from before the update are kept in backups/pre-0.2.0");
        let rolled_back = |to: &str, reason: &str| json!({ "from": FROM, "to": to, "result": "rolled_back", "reason": reason, "problems": ["the databases: denied"], "snapshots": [&snapshot] });
        says(rolled_back(TO, why));
        fleet.settle_hub();
        let shown = async || {
            let hub = fleet.status(&Default::default(), None).await["hub"].clone();
            assert_eq!(hub["state"], json!("rolled_back"));
            hub["detail"].as_str().map(str::to_owned)
        };
        assert_eq!(shown().await, Some(format!("{why}; not every database was put back{kept}")));
        // The same version tried again by hand and rolled back again: why this time.
        says(rolled_back(TO, "/healthz said nothing"));
        assert_eq!(shown().await, Some(format!("/healthz said nothing; not every database was put back{kept}")));
        // Another version: why that one was is not why this one was.
        says(rolled_back("0.9.9", "/healthz said nothing"));
        assert_eq!(shown().await, Some(format!("{why}; not every database was put back{kept}")));
        // Refused, the same version even: no word of why it was rolled back.
        says(json!({ "from": FROM, "to": TO, "result": "refused", "reason": "the new hub's self-check failed", "problems": [], "snapshots": [&snapshot] }));
        assert_eq!(shown().await, Some(format!("{why}; an earlier rollback did not finish cleanly{kept}")));
        // One that cannot be read: as the hub started.
        std::fs::write(&last_json, "{").unwrap();
        assert_eq!(shown().await, Some(format!("{why}; not every database was put back{kept}")));
        // A newer version installed by hand: nothing is left, the snapshot there or not.
        says(json!({ "from": FROM, "to": "0.9.9", "result": "done", "reason": "" }));
        assert_eq!(shown().await.as_deref(), Some(why));
        std::fs::remove_dir_all(&snapshot).unwrap();
        assert_eq!(shown().await.as_deref(), Some(why));
        // Rolled back for a reason only fit for the log: nothing to say then.
        fleet.lock().hub.detail = Some(format!("not every database was put back{kept}"));
        assert_eq!(shown().await, None);
        drop(record);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// While the hub fetches the file a machine is to take, the rollout is
    /// seen to have begun and that machine to download, its bytes rising:
    /// never a rollout that says nothing until the file is there. Then the
    /// machine is told, and the rest is its own to say.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_rollout_says_how_the_hubs_own_fetch_for_a_machine_goes() {
        use futures_util::StreamExt;
        const NEXT: &str = "0.2.0-redpill.4";
        let w = WithMachine::start("fetch-said", true).await;
        let bytes: Vec<u8> = (0..400_000u32).map(|i| (i % 251) as u8).collect();
        let (url, server) = crate::release::slow_file(bytes.clone(), 20, Duration::from_millis(60)).await;
        publish_artifact(&w.mirror, NEXT, 4, pill_release::Artifact { url, ..cli(NEXT, "linux", "x86_64", &bytes, &w.mirror) });
        w.by_version(NEXT);
        w.fleet.attach(w.hub.record.clone(), &w.hub.nodes);
        let mut line = w.connect("0.1.0").await;
        let started = w.start_rollout("go", NEXT).await;
        assert_eq!((started.counts.nodes, started.state), (0, RolloutState::Rolling));

        let ticking = {
            let fleet = w.fleet.clone();
            tokio::spawn(async move { fleet.tick().await })
        };
        let mut seen: Vec<u64> = Vec::new();
        while !ticking.is_finished() {
            let status = w.fleet.status(&Default::default(), None).await;
            let machine = &status["nodes"][0];
            if let Some(done) = machine["progress"]["bytes_done"].as_u64() {
                assert_eq!((&machine["state"], &machine["progress"]["stage"], &machine["progress"]["bytes_total"]), (&json!("staging"), &json!("downloading"), &json!(400_000)));
                // The record was told before the file was fetched.
                assert_eq!((&status["rollout"]["counts"]["nodes"], &status["rollout"]["counts"]["updating"]), (&json!(1), &json!(1)));
                if seen.last() != Some(&done) {
                    seen.push(done);
                }
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        ticking.await.unwrap();
        server.abort();
        assert!(seen.len() >= 3 && seen.windows(2).all(|p| p[0] < p[1]), "its bytes, rising: {seen:?}");

        // Told now, with nothing of the hub's fetch left on its part.
        let order = tokio::time::timeout(Duration::from_secs(10), async {
            while let Some(Ok(message)) = line.next().await {
                let Ok(text) = message.into_text() else { continue };
                if let Ok(pill_proto::wire::HubFrame::Update(order)) = serde_json::from_str(&text) {
                    return Some(order);
                }
            }
            None
        });
        assert_eq!(order.await.unwrap().expect("the order").version, NEXT);
        let entry = w.fleet.lock().nodes[w.node.as_str()].clone();
        assert_eq!((entry.state, entry.progress, entry.moved_at), (NodeUpdateState::Staging, None, None));
        w.end().await;
    }

    /// A step landing between the two reads of `fleet.status` never has it
    /// show the hub's fetch beside the counts from before that fetch: begun
    /// before the step, it shows no progress; begun during the fetch, its
    /// progress and the counts told before it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_fetch_is_never_shown_beside_the_counts_from_before_it() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        const NEXT: &str = "0.2.0-redpill.4";
        let w = WithMachine::start("status-reads", true).await;
        let bytes: Vec<u8> = (0..400_000u32).map(|i| (i % 251) as u8).collect();
        // Half the file, then the rest once the test says so: the fetch is
        // under way for as long as the test needs it, however slow the machine.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/file", listener.local_addr().unwrap());
        let (finish, finished) = tokio::sync::oneshot::channel::<()>();
        let body = bytes.clone();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut head = Vec::new();
            while !head.ends_with(b"\r\n\r\n") {
                head.push(socket.read_u8().await.unwrap());
            }
            socket.write_all(format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len()).as_bytes()).await.unwrap();
            let (first, rest) = body.split_at(body.len() / 2);
            socket.write_all(first).await.unwrap();
            finished.await.unwrap();
            socket.write_all(rest).await.unwrap();
        });
        publish_artifact(&w.mirror, NEXT, 4, pill_release::Artifact { url, ..cli(NEXT, "linux", "x86_64", &bytes, &w.mirror) });
        w.by_version(NEXT);
        w.fleet.attach(w.hub.record.clone(), &w.hub.nodes);
        let _line = w.connect("0.1.0").await;
        let started = w.start_rollout("go", NEXT).await;
        assert_eq!((started.counts.nodes, started.counts.updating), (0, 0));

        let fetching = || w.fleet.lock().nodes.get(w.node.as_str()).and_then(|e| e.progress.as_ref()).and_then(|p| p.bytes_done).is_some();
        let counts = |status: &Value| (status["rollout"]["counts"]["nodes"].clone(), status["rollout"]["counts"]["updating"].clone());

        // Begun before the step: between the reads it tells the counts, and
        // the fetch begins.
        let mut step = None;
        let status = w
            .fleet
            .status_with(&Default::default(), None, async {
                let fleet = w.fleet.clone();
                step = Some(tokio::spawn(async move { fleet.tick().await }));
                tokio::time::timeout(Duration::from_secs(30), async {
                    while !fetching() {
                        tokio::time::sleep(Duration::from_millis(5)).await;
                    }
                })
                .await
                .expect("the fetch begins");
            })
            .await;
        assert_eq!((&status["nodes"][0]["node"], &status["nodes"][0]["progress"]), (&json!(w.node), &Value::Null));
        assert_eq!(counts(&status), (json!(1), json!(1)));

        // Begun during the fetch: between the reads the step ends, and the
        // fetch's progress is gone from the book.
        let step = step.expect("the step was begun");
        assert!(fetching() && !step.is_finished());
        let status = w
            .fleet
            .status_with(&Default::default(), None, async {
                finish.send(()).unwrap();
                step.await.unwrap();
                assert!(!fetching());
            })
            .await;
        assert!(status["nodes"][0]["progress"]["bytes_done"].is_u64(), "{status}");
        assert_eq!(counts(&status), (json!(1), json!(1)));
        server.await.unwrap();
        w.end().await;
    }

    /// Ticks until the download said settles, then answers it.
    async fn settled_download(fleet: &Arc<Fleet>) -> Value {
        for _ in 0..500 {
            fleet.tick().await;
            let said = fleet.status(&Default::default(), None).await["download"].clone();
            if said["state"] == "ready" || said["state"] == "failed" {
                return said;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the download never settled");
    }

    /// The release offered is fetched and checked onto the disk once the
    /// workspace asks for it, and nothing more: no rollout, no swap, nothing
    /// staged. Turned off, it is said no more; a newer release is fetched in
    /// its place and the older one's file let go; a failure waits, and is
    /// tried at once after off and on.
    #[tokio::test]
    async fn a_release_offered_is_downloaded_ahead_and_never_installed() {
        use crate::nodes::door_tests::{scratch, with_a_node};
        let dir = scratch("ahead");
        let data = dir.join("fleet");
        std::fs::create_dir_all(&data).unwrap();
        pill_release::keys::test::seed_trust(&data).unwrap();
        let mirror = dir.join("mirror");
        let first = publish_with_file(&mirror, "0.2.0-redpill.4", 4, b"the first build", true);
        let (record, owner, _node, _transcripts) = with_a_node(&dir).await;
        follow(&record, &owner, "redpill").await;
        let mut fleet = Fleet::new(&data, "0.1.0").with_release_check(None);
        Arc::get_mut(&mut Arc::get_mut(&mut fleet).unwrap().releases).unwrap().on_mirror(format!("file://{}", mirror.display()));
        let _ = fleet.record.set(record.clone());
        fleet.swaps.store(true, Ordering::Relaxed);
        fleet.check_now().await;
        let held = data.join("releases/v0.2.0-redpill.4").join(&first);

        // Off, as it is by default: nothing is fetched, nothing said.
        fleet.tick().await;
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(!held.exists());
        let status = fleet.status(&Default::default(), None).await;
        assert_eq!((&status["download"], &status["auto_update_download"]), (&Value::Null, &json!(false)));

        set_downloads(&record, &owner, true).await;
        let said = settled_download(&fleet).await;
        assert_eq!(said, json!({ "version": "0.2.0-redpill.4", "state": "ready", "ready": 1, "total": 1, "bytes_done": 15, "bytes_total": 15 }));
        assert_eq!(std::fs::read(&held).unwrap(), b"the first build");
        for _ in 0..3 {
            fleet.tick().await;
        }
        assert_eq!(fleet.releases.fetches()[&first], 1, "fetched once");
        assert!(row(&record).await.fleet.is_none(), "no rollout");
        assert!(fleet.swap.borrow().is_none() && !data.join("upgrade").exists(), "no swap asked");

        // Off: said no more. What is on disk stays, and is found again.
        set_downloads(&record, &owner, false).await;
        fleet.tick().await;
        assert!(fleet.status(&Default::default(), None).await["download"].is_null());
        set_downloads(&record, &owner, true).await;
        assert_eq!(settled_download(&fleet).await["state"], "ready");
        assert_eq!(fleet.releases.fetches()[&first], 1, "not fetched again");

        // A newer release whose file is not there: failed, as a code, and
        // not tried at every tick.
        let second = publish_with_file(&mirror, "0.2.0-redpill.5", 5, b"the second build", false);
        *fleet.looked.lock().unwrap() = None;
        fleet.check_now().await;
        let said = settled_download(&fleet).await;
        assert_eq!((&said["version"], &said["state"], &said["code"]), (&json!("0.2.0-redpill.5"), &json!("failed"), &json!("fetch_failed")));
        for _ in 0..3 {
            fleet.tick().await;
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(fleet.releases.fetches()[&second], 1, "waits before it tries again");
        assert!(held.exists(), "the older file stays until the newer is there");

        // There now, and turned off and on: tried at once.
        publish_with_file(&mirror, "0.2.0-redpill.5", 5, b"the second build", true);
        set_downloads(&record, &owner, false).await;
        fleet.tick().await;
        set_downloads(&record, &owner, true).await;
        assert_eq!(settled_download(&fleet).await["state"], "ready");
        for _ in 0..100 {
            if !held.exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(!held.exists(), "the release it took the place of is let go");
        assert!(data.join("releases/v0.2.0-redpill.4/manifest.json").is_file(), "its manifest is not");
        assert!(data.join("releases/v0.2.0-redpill.5").join(&second).is_file());
        drop(record);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A fleet of `redpill` on a mirror offering one release with a file for
    /// this system, downloads ahead turned on.
    async fn asked_ahead(name: &str) -> (PathBuf, Arc<Fleet>, Record, pill_proto::MemberId, String, crate::transcripts::Transcripts) {
        use crate::nodes::door_tests::{scratch, with_a_node};
        let dir = scratch(name);
        let data = dir.join("fleet");
        std::fs::create_dir_all(&data).unwrap();
        pill_release::keys::test::seed_trust(&data).unwrap();
        let mirror = dir.join("mirror");
        let file = publish_with_file(&mirror, "0.2.0-redpill.4", 4, b"the first build", true);
        let (record, owner, _node, transcripts) = with_a_node(&dir).await;
        follow(&record, &owner, "redpill").await;
        let mut fleet = Fleet::new(&data, "0.1.0").with_release_check(None);
        Arc::get_mut(&mut Arc::get_mut(&mut fleet).unwrap().releases).unwrap().on_mirror(format!("file://{}", mirror.display()));
        let _ = fleet.record.set(record.clone());
        fleet.check_now().await;
        set_downloads(&record, &owner, true).await;
        (dir, fleet, record, owner, file, transcripts)
    }

    /// A hub that does not swap itself, with no machine to update, fetches
    /// nothing and says so: never a file it cannot install as ready, nor a
    /// screen left waiting.
    #[tokio::test]
    async fn a_hub_that_does_not_swap_itself_downloads_nothing_for_itself_and_says_so() {
        let (dir, fleet, record, _owner, file, _transcripts) = asked_ahead("ahead-no-swap").await;
        for _ in 0..3 {
            fleet.tick().await;
            let said = fleet.status(&Default::default(), None).await["download"].clone();
            assert_eq!(said, json!({ "version": "0.2.0-redpill.4", "state": "not_needed", "ready": 0, "total": 0, "bytes_done": 0 }));
        }
        assert!(!fleet.releases.fetches().contains_key(&file));
        // It swaps itself now: fetched at the next tick.
        fleet.swaps.store(true, Ordering::Relaxed);
        assert_eq!(settled_download(&fleet).await["state"], "ready");
        drop(record);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Never the disk's last room: refused below the margin (a tenth of the
    /// download, at least 1 GiB), as its own code, and nothing fetched.
    #[tokio::test]
    async fn a_download_ahead_is_refused_below_the_disk_margin() {
        const GIB: u64 = 1 << 30;
        let (dir, fleet, record, owner, file, _transcripts) = asked_ahead("ahead-space").await;
        fleet.swaps.store(true, Ordering::Relaxed);
        let size = b"the first build".len() as u64;
        *fleet.free.lock().unwrap() = Some(GIB + size - 1);
        let said = settled_download(&fleet).await;
        assert_eq!((&said["state"], &said["code"]), (&json!("failed"), &json!("no_space")));
        assert!(!fleet.releases.fetches().contains_key(&file), "nothing fetched");
        // One byte more is enough.
        *fleet.free.lock().unwrap() = Some(GIB + size);
        set_downloads(&record, &owner, false).await;
        fleet.tick().await;
        set_downloads(&record, &owner, true).await;
        assert_eq!(settled_download(&fleet).await["state"], "ready");
        drop(record);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `version`'s folder under `data`, as the hub keeps a release: its
    /// manifest, signature and one file.
    fn kept_release(data: &Path, version: &str) -> PathBuf {
        let dir = data.join("releases").join(format!("v{version}"));
        std::fs::create_dir_all(&dir).unwrap();
        let (text, sig) = signed_redpill(version, 1, version, u64::MAX / 2);
        let mut manifest = pill_release::Manifest::parse(text.as_bytes()).unwrap();
        // One that names the manifest's own files would still not take them.
        manifest.artifacts = ["build.tar.gz", "manifest.json", "manifest.json.sig"].map(|name| pill_release::Artifact { name: name.into(), ..cli(version, "linux", "x86_64", b"x", data) }).to_vec();
        std::fs::write(dir.join("manifest.json"), manifest.render()).unwrap();
        std::fs::write(dir.join("manifest.json.sig"), sig).unwrap();
        std::fs::write(dir.join("build.tar.gz"), b"x").unwrap();
        dir
    }

    /// What the clean-up never takes: the running version and those before
    /// it, the newest and those past it, a rollout's target (the record's
    /// though the book is a step behind, and the book's), its node build,
    /// the one sandboxes take, and any manifest.
    #[tokio::test]
    async fn the_cleanup_never_takes_a_file_that_may_still_be_asked_for() {
        use crate::nodes::door_tests::scratch;
        let dir = scratch("superseded");
        let all = ["0.0.9", "0.1.0", "0.1.1", "0.1.2", "0.1.3", "0.1.4", "0.1.5", "0.1.6", "0.2.0", "0.3.0"];
        let folders: BTreeMap<&str, PathBuf> = all.iter().map(|v| (*v, kept_release(&dir, v))).collect();
        let releases = Releases::new(&dir, "0.1.0");
        let release = |version: &str, node_version: &str| {
            let (text, sig) = signed_redpill(version, 1, node_version, u64::MAX / 2);
            Release { manifest: pill_release::Manifest::parse(text.as_bytes()).unwrap(), bytes: text.into_bytes(), signatures: vec![sig] }
        };
        let mut pinned = Pinned::of(&release("0.1.2", "0.1.3")).unwrap();
        pinned.node_release = PinnedNode::of(&release("0.1.3", "0.1.3"));
        let book = Book { target: "0.1.2".into(), pinned: Some(pinned), last_sandbox_target: Some("0.1.4".into()), ..Book::default() };
        let rollout = FleetRollout { target_version: "v0.1.5".into(), ..cancelled_rollout() };
        let newest = release("0.2.0", "0.2.0");
        releases.drop_superseded(&newest.manifest.version, &kept_of(&book, Some(&rollout), &newest));
        let gone: Vec<&str> = folders.iter().filter(|(_, d)| !d.join("build.tar.gz").exists()).map(|(v, _)| *v).collect();
        assert_eq!(gone, ["0.1.1", "0.1.6"], "only what nothing may ask for");
        for (version, folder) in &folders {
            assert!(folder.join("manifest.json").is_file() && folder.join("manifest.json.sig").is_file(), "{version}'s manifest stays");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A rollout started while the download went on, not yet in the book:
    /// nothing is let go. Once it is off, its target's files still stay.
    #[tokio::test]
    async fn the_cleanup_waits_for_a_rollout_started_meanwhile() {
        let (dir, fleet, record, owner, _file, _transcripts) = asked_ahead("superseded-rollout").await;
        let member = Actor::Member { member: owner.clone() };
        let (mid, old) = (kept_release(&fleet.data, "0.1.5"), kept_release(&fleet.data, "0.1.4"));
        let start = Command::FleetUpdateStart(pill_proto::fleet::FleetUpdateStart { version: Some("0.1.5".into()), include_hub: true });
        record.apply(pill_proto::Envelope::new("start-mid", member.clone(), start)).await.unwrap();
        assert_ne!(fleet.lock().target, "0.1.5", "the book is a step behind");
        let newest = fleet.releases.held_latest("redpill").unwrap();
        fleet.drop_superseded(&newest).await;
        assert!(mid.join("build.tar.gz").exists() && old.join("build.tar.gz").exists(), "a rollout is under way");
        let cancel = Command::FleetUpdateCancel(pill_proto::command::NoArgs::default());
        record.apply(pill_proto::Envelope::new("cancel-mid", member, cancel)).await.unwrap();
        fleet.drop_superseded(&newest).await;
        assert!(mid.join("build.tar.gz").exists(), "the last rollout's target");
        assert!(!old.join("build.tar.gz").exists());
        drop(record);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The hub's own update joins a download already under way: its bytes
    /// move the update's progress on and put its deadline off, as those of a
    /// fetch it began itself would, and the file is fetched once.
    #[tokio::test]
    async fn an_update_that_joins_a_download_under_way_shows_its_progress() {
        use crate::nodes::door_tests::scratch;
        let dir = scratch("joined");
        let mut fleet = Fleet::new(&dir, FROM);
        let bytes: Vec<u8> = (0..400_000u32).map(|i| (i % 251) as u8).collect();
        let (url, server) = crate::release::slow_file(bytes.clone(), 20, Duration::from_millis(30)).await;
        Arc::get_mut(&mut Arc::get_mut(&mut fleet).unwrap().releases).unwrap().over_http();
        let (text, sig) = signed_redpill(TO, 1, TO, u64::MAX / 2);
        let mut manifest = pill_release::Manifest::parse(text.as_bytes()).unwrap();
        manifest.artifacts = vec![pill_release::Artifact { url, ..cli(TO, "linux", "x86_64", &bytes, &dir) }];
        let name = manifest.artifacts[0].name.clone();
        let release = Release { manifest, bytes: Vec::new(), signatures: vec![sig] };

        let rollout = FleetRollout { include_hub: true, ..rolling_rollout() };
        let staging = HubEntry { state: NodeUpdateState::Staging, code: None, at: 1_000, halted: false, progress: None, detail: None };
        *fleet.lock() = Book { target: TO.into(), started_at: rollout.started_at, hub: staging, ..Book::default() };

        let ahead = {
            let (fleet, release, name) = (fleet.clone(), release.clone(), name.clone());
            tokio::spawn(async move { fleet.releases.artifact(&release, &name).await })
        };
        while !fleet.releases.fetches().contains_key(&name) {
            tokio::task::yield_now().await;
        }
        let seen = Mutex::new(Vec::new());
        let said = |progress: UpdateProgress| {
            fleet.hub_progress(&rollout, progress);
            let hub = fleet.lock().hub.clone();
            seen.lock().unwrap().push((hub.progress.and_then(|p| p.bytes_done), hub.at));
        };
        fleet.releases.artifact_coded(&release, &name, &said).await.unwrap();
        ahead.await.unwrap().unwrap();
        server.abort();
        let seen = seen.into_inner().unwrap();
        let done: Vec<u64> = seen.iter().filter_map(|(bytes, _)| *bytes).collect();
        assert!(done.len() >= 3 && done.windows(2).all(|w| w[0] <= w[1]) && done.last() > done.first(), "its bytes, rising: {done:?}");
        assert!(seen.iter().all(|(_, at)| *at > 1_000), "its deadline is put off by each");
        assert_eq!(fleet.releases.fetches()[&name], 1, "fetched once");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Which files are fetched ahead: the hub's own, and one for each system
    /// of the machines a rollout would update now, each once.
    #[test]
    fn the_files_fetched_ahead_are_those_a_rollout_would_need_each_once() {
        let mirror = Path::new("/mirror");
        let release = |version: &str, node_version: &str| {
            let (text, _) = signed_redpill(version, 1, node_version, u64::MAX / 2);
            let mut manifest = pill_release::Manifest::parse(text.as_bytes()).unwrap();
            manifest.artifacts = [("linux", "x86_64"), ("linux", "aarch64"), ("macos", "aarch64")].iter().map(|(os, arch)| cli(version, os, arch, b"x", mirror)).collect();
            Release { manifest, bytes: Vec::new(), signatures: Vec::new() }
        };
        let machine = |id: &str, os: &str, arch: &str, version: &str| NodeView { version: version.into(), os: os.into(), arch: arch.into(), channel: "redpill".into(), connected: true, capable: true, ..NodeView { id: id.into(), ..NodeView::default() } };
        let views = [
            machine("a", "linux", "x86_64", "0.1.0"),
            machine("b", "macos", "aarch64", "0.1.0"),
            machine("c", "macos", "aarch64", "0.1.0"),
            NodeView { connected: false, ..machine("away", "linux", "aarch64", "0.1.0") },
            NodeView { sandbox: true, ..machine("sandbox", "linux", "aarch64", "0.1.0") },
            NodeView { channel: "stable".into(), ..machine("other-track", "linux", "aarch64", "0.1.0") },
            machine("done", "linux", "aarch64", "0.2.0"),
            machine("local", "linux", "aarch64", "0.1.0"),
            machine("no-build", "windows", "x86_64", "0.1.0"),
        ];
        let names = |release: &Release, node: Option<&Release>, hub| files_ahead(release, node, hub, "0.1.0", "redpill", &views, Some("local")).into_iter().map(|f| f.name).collect::<Vec<_>>();
        let whole = release("0.2.0", "0.2.0");
        assert_eq!(names(&whole, None, Some(("linux", "x86_64"))), ["pill-v0.2.0-linux-x86_64.tar.gz", "pill-v0.2.0-macos-aarch64.tar.gz"], "the hub's is a machine's too: once");
        assert_eq!(names(&whole, None, None), ["pill-v0.2.0-linux-x86_64.tar.gz", "pill-v0.2.0-macos-aarch64.tar.gz"]);
        // Hub-only, naming the node build every machine but none runs: that
        // build's files, never the release's own.
        let hub_only = release("0.3.0", "0.1.5");
        let build = release("0.1.5", "0.1.5");
        assert_eq!(names(&hub_only, Some(&build), Some(("linux", "x86_64"))), ["pill-v0.3.0-linux-x86_64.tar.gz", "pill-v0.1.5-linux-x86_64.tar.gz", "pill-v0.1.5-macos-aarch64.tar.gz"]);
        assert_eq!(names(&hub_only, None, Some(("linux", "x86_64"))), ["pill-v0.3.0-linux-x86_64.tar.gz"], "the build not held yet: the hub's alone");
        // One every machine runs already: nothing for them.
        assert_eq!(names(&release("0.3.0", "0.1.0"), Some(&release("0.1.0", "0.1.0")), None), Vec::<String>::new());
    }

    async fn set_auto(record: &Record, owner: &pill_proto::MemberId, to: AutoUpdate) {
        let set = Command::WorkspaceSetAutoUpdate(pill_proto::fleet::SetAutoUpdate::mode(to));
        record.apply(pill_proto::Envelope::new(format!("auto-{to:?}-{}", crate::now_ms()), Actor::Member { member: owner.clone() }, set)).await.unwrap();
    }

    async fn row(record: &Record) -> Workspace {
        record.read(|store| store.find::<Workspace>(WORKSPACE_KEY)).await.unwrap().unwrap()
    }

    /// The release found is started by the tick once auto-update allows
    /// it, with no rollout before; not while off or non-interrupting only
    /// (this one interrupts threads); and never again once cancelled.
    #[tokio::test]
    async fn the_tick_starts_the_release_found_once_auto_update_allows_it_and_never_one_cancelled() {
        use crate::nodes::door_tests::{scratch, with_a_node};
        let dir = scratch("auto-start");
        let data = dir.join("fleet");
        std::fs::create_dir_all(&data).unwrap();
        pill_release::keys::test::seed_trust(&data).unwrap();
        let mirror = dir.join("mirror");
        publish_redpill(&mirror, "0.2.0-redpill.4", 4);
        let (record, owner, _node, _transcripts) = with_a_node(&dir).await;
        follow(&record, &owner, "redpill").await;
        let mut fleet = Fleet::new(&data, "0.1.0").with_release_check(None);
        Arc::get_mut(&mut Arc::get_mut(&mut fleet).unwrap().releases).unwrap().on_mirror(format!("file://{}", mirror.display()));
        let _ = fleet.record.set(record.clone());
        fleet.check_now().await;
        let offered = row(&record).await.update_available.expect("offered");
        assert!(offered.interrupts_threads, "a release that does not say interrupts threads");

        // Off: looked at, never started.
        fleet.tick().await;
        assert!(row(&record).await.fleet.is_none());
        assert_eq!(fleet.status(&Default::default(), None).await["auto_update"], json!("off"));

        // Non-interrupting only: this one interrupts, so not started.
        set_auto(&record, &owner, AutoUpdate::NonInterrupting).await;
        fleet.tick().await;
        assert!(row(&record).await.fleet.is_none());

        // All: started at the next tick, the hub with it.
        set_auto(&record, &owner, AutoUpdate::All).await;
        fleet.tick().await;
        let rollout = row(&record).await.fleet.expect("started by itself");
        assert_eq!((rollout.target_version.as_str(), rollout.channel.as_str(), rollout.state, rollout.include_hub), ("0.2.0-redpill.4", "redpill", RolloutState::Rolling, true));
        assert_eq!(fleet.status(&Default::default(), None).await["auto_update"], json!("all"));

        // The member calls it off: never started again by itself, however
        // many ticks (and tries, past the retry wait) come.
        let cancel = Command::FleetUpdateCancel(pill_proto::command::NoArgs::default());
        record.apply(pill_proto::Envelope::new("cancel", Actor::Member { member: owner.clone() }, cancel)).await.unwrap();
        for _ in 0..3 {
            *fleet.last_auto_attempt.lock().unwrap() = None;
            fleet.tick().await;
        }
        let stays = row(&record).await.fleet.unwrap();
        assert_eq!((stays.state, stays.started_at), (RolloutState::Cancelled, rollout.started_at));
        drop(record);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A start the hub's check refuses is tried once per offer and mode,
    /// never at every tick: again only after [`AUTO_RETRY_MS`], or under
    /// another mode.
    #[tokio::test]
    async fn a_refused_auto_start_is_not_tried_at_every_tick() {
        use crate::nodes::door_tests::{scratch, with_a_node};
        let dir = scratch("auto-start-refused");
        let (record, owner, _node, _transcripts) = with_a_node(&dir).await;
        follow(&record, &owner, "redpill").await;
        // A mirror with nothing on it: the offer's release cannot be had, so
        // the hub's check refuses its start.
        let mirror = dir.join("empty-mirror");
        std::fs::create_dir_all(&mirror).unwrap();
        let mut fleet = Fleet::new(&dir.join("fleet"), "0.1.0");
        Arc::get_mut(&mut Arc::get_mut(&mut fleet).unwrap().releases).unwrap().on_mirror(format!("file://{}", mirror.display()));
        let _ = fleet.record.set(record.clone());
        let checked = UpdateChecked { available: Some(offer("0.2.0-redpill.9", false, true, true)), running: "0.1.0".into(), channel: Some("redpill".into()) };
        record.hub("gone-offer", Command::HubUpdateChecked(checked)).await.unwrap();
        set_auto(&record, &owner, AutoUpdate::All).await;
        let tried = || fleet.last_auto_attempt.lock().unwrap().clone();

        assert!(!fleet.maybe_auto_start(&row(&record).await).await);
        let (first, at) = tried().expect("tried once");
        assert_eq!(first, ("0.2.0-redpill.9".to_owned(), "redpill".to_owned(), true, AutoUpdate::All));
        for _ in 0..5 {
            assert!(!fleet.maybe_auto_start(&row(&record).await).await);
            assert_eq!(tried().unwrap().1, at, "not tried again at every tick");
        }

        // Past the wait: tried again.
        fleet.last_auto_attempt.lock().unwrap().as_mut().unwrap().1 = at - AUTO_RETRY_MS;
        assert!(!fleet.maybe_auto_start(&row(&record).await).await);
        assert!(tried().unwrap().1 >= at, "tried again");

        // Another mode: tried at once.
        set_auto(&record, &owner, AutoUpdate::NonInterrupting).await;
        assert!(!fleet.maybe_auto_start(&row(&record).await).await);
        assert_eq!(tried().unwrap().0 .3, AutoUpdate::NonInterrupting);
        assert!(row(&record).await.fleet.is_none(), "nothing started");
        drop(record);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// P1 (Review 1): a cancel with machines mid-update. The step sends
    /// the cancel orders, and auto-update starts nothing over the old
    /// rollout (whatever newer release is offered) until every machine has
    /// settled; then it may.
    #[test]
    fn auto_update_waits_for_a_cancelled_rollout_to_settle_and_its_cancels_go_out_first() {
        let cancelled = cancelled_rollout();
        let newer = offer("0.3.0", false, true, true);
        assert!(auto_start_of(AutoUpdate::All, Some(&newer), "stable", Some(&cancelled), true, FROM, &AutoUpdateSchedule::default(), 0).is_some(), "the offer alone would start");
        let mut book = mid_rollout_book(1_000);
        let mut views = mid_rollout_views();
        let first = step(&mut book, &cancelled, &views, None, &hub_side(), 2_000, DEADLINE);
        assert_eq!(first.cancels, [("draining".to_owned(), "o-draining".to_owned()), ("staging".to_owned(), "o-staging".to_owned())], "the cancels go out");
        assert!(!settled_for_auto(&book, &cancelled), "machines still at the old rollout");

        // One stops, the others swap anyway: still one under way.
        let at = entry_of(&mut views, "staging");
        views[at].report = Some(report("o-staging", NodeUpdateState::Current));
        step(&mut book, &cancelled, &views, None, &hub_side(), 3_000, DEADLINE);
        assert_eq!(book.nodes["staging"].state, NodeUpdateState::Current);
        assert!(!settled_for_auto(&book, &cancelled), "draining and swapping are still under way");

        // Back on the target, both: nothing is under way, auto-update may go.
        for id in ["draining", "swapping"] {
            let at = entry_of(&mut views, id);
            views[at].since = 3_500;
            views[at].version = TO.into();
            views[at].report = None;
        }
        step(&mut book, &cancelled, &views, None, &hub_side(), 4_000, DEADLINE);
        assert!(book.nodes.values().all(|e| !busy(e.state)), "{:?}", book.nodes);
        assert!(settled_for_auto(&book, &cancelled));

        // A part the hub failed itself under the cancel (no word in time),
        // its order still held: it may still be at it, so not settled.
        let mut unanswered = book.clone();
        unanswered.nodes.insert("mute".into(), Entry { code: Some(FailureCode::TimedOut), cancelled_at: Some(2_000), ..part(NodeUpdateState::Failed, Some("o-mute"), 1_000) });
        assert!(unanswered.nodes["mute"].failed_under_cancel());
        assert!(!settled_for_auto(&unanswered, &cancelled));
        // The hub's own update under way: not settled either.
        let mut hub_busy = book.clone();
        hub_busy.hub.state = NodeUpdateState::Swapping;
        assert!(!settled_for_auto(&hub_busy, &cancelled));
    }

    /// P1 (Review 1): the same after the breaker halted a rollout. The
    /// machines it had ordered go on; auto-update waits for them. A book of
    /// another rollout is no proof of anything settled, unless that rollout
    /// was cancelled before this hub ever planned it.
    #[test]
    fn auto_update_waits_for_a_halted_rollouts_machines_to_settle() {
        let halted = FleetRollout { state: RolloutState::Halted, halted_code: Some(FailureCode::TooManyFailed), ..rolling_rollout() };
        let mut book = mid_rollout_book(1_000);
        let mut views = mid_rollout_views();
        let first = step(&mut book, &halted, &views, None, &hub_side(), 2_000, DEADLINE);
        assert!(first.orders.is_empty(), "a halted rollout orders nothing new");
        assert!(!settled_for_auto(&book, &halted), "machines it ordered are still at it");
        for id in ["staging", "draining", "swapping"] {
            let at = entry_of(&mut views, id);
            views[at].since = 3_000;
            views[at].version = TO.into();
            views[at].report = None;
            views[at].outcome = Some(pill_proto::fleet::UpdateOutcome { id: format!("o-{id}"), to: TO.into(), state: NodeUpdateState::Done, error: None, code: None });
        }
        step(&mut book, &halted, &views, None, &hub_side(), 4_000, DEADLINE);
        assert!(book.nodes.values().all(|e| !busy(e.state)), "{:?}", book.nodes);
        assert!(settled_for_auto(&book, &halted));

        let other = FleetRollout { target_version: "0.1.5".into(), started_at: 5, ..halted.clone() };
        assert!(!settled_for_auto(&book, &other), "a halted rollout this book is not of");
        let never_planned = FleetRollout { state: RolloutState::Cancelled, ..other };
        assert!(settled_for_auto(&book, &never_planned), "cancelled before this hub planned it: nothing of it is under way");
    }

    /// Auto-update on before the look (Step 0 §3): the look that finds a
    /// release wakes the fleet, and the tick it wakes starts the rollout.
    #[tokio::test]
    async fn auto_update_on_before_the_look_starts_the_release_it_finds_at_the_tick_it_wakes() {
        use crate::nodes::door_tests::{scratch, with_a_node};
        let dir = scratch("auto-before-look");
        let data = dir.join("fleet");
        std::fs::create_dir_all(&data).unwrap();
        pill_release::keys::test::seed_trust(&data).unwrap();
        let mirror = dir.join("mirror");
        publish_redpill(&mirror, "0.2.0-redpill.7", 7);
        let (record, owner, _node, _transcripts) = with_a_node(&dir).await;
        follow(&record, &owner, "redpill").await;
        set_auto(&record, &owner, AutoUpdate::All).await;
        let mut fleet = Fleet::new(&data, "0.1.0").with_release_check(None);
        Arc::get_mut(&mut Arc::get_mut(&mut fleet).unwrap().releases).unwrap().on_mirror(format!("file://{}", mirror.display()));
        let _ = fleet.record.set(record.clone());
        // Nothing offered yet: the tick starts nothing.
        fleet.tick().await;
        assert!(row(&record).await.fleet.is_none());

        fleet.check_now().await;
        assert!(row(&record).await.update_available.is_some(), "offered");
        // The look woke the fleet (a wake waits for its tick when none is waiting).
        tokio::time::timeout(Duration::from_secs(1), fleet.wake.notified()).await.expect("the look that found it woke the fleet");
        fleet.tick().await;
        let rollout = row(&record).await.fleet.expect("started at the tick it woke");
        assert_eq!((rollout.target_version.as_str(), rollout.state), ("0.2.0-redpill.7", RolloutState::Rolling));
        drop(record);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_look_asked_for_is_single_flight_and_leaves_the_record_the_disk_and_checked_at_agreeing() {
        use crate::nodes::door_tests::{scratch, with_a_node};
        let dir = scratch("check-now");
        let data = dir.join("fleet");
        std::fs::create_dir_all(&data).unwrap();
        pill_release::keys::test::seed_trust(&data).unwrap();
        let mirror = dir.join("mirror");
        publish_redpill(&mirror, "0.2.0-redpill.4", 4);
        let (record, owner, _node, _transcripts) = with_a_node(&dir).await;
        follow(&record, &owner, "redpill").await;
        let mut fleet = Fleet::new(&data, "0.1.0").with_release_check(None);
        Arc::get_mut(&mut Arc::get_mut(&mut fleet).unwrap().releases).unwrap().on_mirror(format!("file://{}", mirror.display()));
        let _ = fleet.record.set(record.clone());

        // Three asked for at once: one looks, the others answer its look.
        let (a, b, c) = tokio::join!(fleet.check_now(), fleet.check_now(), fleet.check_now());
        let answers = [&a, &b, &c];
        assert_eq!(answers.iter().filter(|s| s["looked"] == true).count(), 1, "{answers:?}");
        for s in answers {
            assert_eq!(s["available"]["version"], "0.2.0-redpill.4", "{s}");
            assert_eq!(s["available"]["manifest_seq"], 4, "{s}");
            assert_eq!(s["channel"], "redpill");
            assert!(s["checked_at"].is_u64(), "{s}");
            assert!(s["check_code"].is_null(), "{s}");
            assert_eq!(s["checked_at"], a["checked_at"], "one look, one time");
        }
        // Asked again at once: the last look is the answer, nothing fetched.
        let again = fleet.check_now().await;
        assert_eq!((again["looked"].as_bool(), &again["checked_at"]), (Some(false), &a["checked_at"]));

        // The record, the manifest kept and the trust state agree with
        // what was said, and so does a hub started again on the same data.
        let ws = record.read(|store| store.find::<Workspace>(WORKSPACE_KEY)).await.unwrap().unwrap();
        let available = ws.update_available.expect("the record offers the update");
        assert_eq!((available.version.as_str(), available.manifest_seq), ("0.2.0-redpill.4", 4));
        assert!(data.join("releases/v0.2.0-redpill.4/manifest.json").is_file());
        let trust: Value = serde_json::from_slice(&std::fs::read(data.join(pill_release::trust::TRUST_FILE)).unwrap()).unwrap();
        assert_eq!((&trust["seen"]["redpill"]["seq"], &trust["seen"]["redpill"]["version"]), (&json!(4), &json!("0.2.0-redpill.4")));
        let restarted = Releases::new(&data, "0.1.0");
        assert_eq!(restarted.last_check().map(|(at, err)| (json!(at), err)), Some((a["checked_at"].clone(), None)), "checked_at survives a restart");

        // The periodic look just after it is not made again.
        let before = fleet.looked_at().unwrap().at;
        fleet.check_if_due().await;
        assert_eq!(fleet.looked_at().unwrap().at, before, "the periodic look follows the one asked for");

        // Not due again for ten minutes on redpill.
        let last = fleet.looked_at().unwrap();
        assert_eq!(last.channel, "redpill");
        assert!(!fleet.check_due(last.at + Duration::from_secs(9 * 60)));
        assert!(fleet.check_due(last.at + Duration::from_secs(10 * 60)));

        // A caller that stops waiting (a tool call stopped, the app's line
        // closed) never cuts the look short: what it keeps on disk, the
        // record and when it looked still agree.
        publish_redpill(&mirror, "0.2.0-redpill.5", 5);
        *fleet.looked.lock().unwrap() = None;
        let caller = {
            let fleet = fleet.clone();
            tokio::spawn(async move { fleet.check_now().await })
        };
        // Until the look holds the one-at-a-time lock, then the caller goes.
        for _ in 0..10_000 {
            if fleet.checking.try_lock().is_err() || fleet.looked_at().is_some() {
                break;
            }
            tokio::task::yield_now().await;
        }
        caller.abort();
        let _ = caller.await;
        tokio::time::timeout(Duration::from_secs(10), async {
            while fleet.looked_at().is_none() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("the look ends though its caller stopped waiting");
        let ws = record.read(|store| store.find::<Workspace>(WORKSPACE_KEY)).await.unwrap().unwrap();
        assert_eq!(ws.update_available.map(|a| a.manifest_seq), Some(5), "the record heard of what was kept");
        let trust: Value = serde_json::from_slice(&std::fs::read(data.join(pill_release::trust::TRUST_FILE)).unwrap()).unwrap();
        assert_eq!(trust["seen"]["redpill"]["seq"], json!(5));
        let kept = Releases::new(&data, "0.1.0").last_check().map(|(at, _)| at).unwrap();
        assert_eq!(fleet.check_state().await["checked_at"], json!(kept), "and when it looked");

        // A failed look says so as a code, and is kept as failed.
        let away = dir.join("mirror-away");
        std::fs::rename(&mirror, &away).unwrap();
        *fleet.looked.lock().unwrap() = None;
        let failed = fleet.check_now().await;
        assert_eq!(failed["looked"], true);
        assert_eq!(failed["check_code"], json!(FailureCode::ReleaseUnavailable), "{failed}");
        assert_eq!(failed["available"]["version"], "0.2.0-redpill.5", "what was found stays offered");
        assert!(Releases::new(&data, "0.1.0").last_check().is_some_and(|(_, err)| err.is_some()));
        // Asked again at once after a failure: it looks again, never
        // answers the failure it just had.
        std::fs::rename(&away, &mirror).unwrap();
        let retried = fleet.check_now().await;
        assert_eq!(retried["looked"], true, "{retried}");
        assert!(retried["check_code"].is_null(), "{retried}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn looks_that_fail_in_a_row_are_counted_until_an_answer_or_another_channel() {
        use crate::nodes::door_tests::{scratch, with_a_node};
        let dir = scratch("check-failures");
        let data = dir.join("fleet");
        std::fs::create_dir_all(&data).unwrap();
        pill_release::keys::test::seed_trust(&data).unwrap();
        // Nothing published there yet: every look fails.
        let mirror = dir.join("mirror");
        let (record, owner, _node, _transcripts) = with_a_node(&dir).await;
        let mut fleet = Fleet::new(&data, "0.1.0").with_release_check(None);
        Arc::get_mut(&mut Arc::get_mut(&mut fleet).unwrap().releases).unwrap().on_mirror(format!("file://{}", mirror.display()));
        let _ = fleet.record.set(record.clone());
        let last = || {
            let look = fleet.looked_at().unwrap();
            (look.channel, look.ok, look.failures)
        };

        assert!(fleet.look().await);
        assert_eq!(last(), ("stable".into(), false, 1));
        // One asked for counts too, and is never held back by the backoff.
        assert_eq!(fleet.check_now().await["looked"], true);
        assert_eq!(last(), ("stable".into(), false, 2));
        let at = fleet.looked_at().unwrap().at;
        assert!(!fleet.check_due(at + Duration::from_secs(5 * 60 - 1)));
        assert!(fleet.check_due(at + Duration::from_secs(5 * 60)));

        // Another channel starts its own count.
        follow(&record, &owner, "redpill").await;
        assert!(fleet.look().await);
        assert_eq!(last(), ("redpill".into(), false, 1));

        // An answer clears it, and the next failure is the first again.
        publish_redpill(&mirror, "0.2.0-redpill.4", 4);
        assert!(fleet.look().await);
        assert_eq!(last(), ("redpill".into(), true, 0));
        std::fs::remove_dir_all(&mirror).unwrap();
        assert!(fleet.look().await);
        assert_eq!(last(), ("redpill".into(), false, 1));
        let _ = std::fs::remove_dir_all(&dir);
    }

    // --- [DUR-2] wedged updates are bounded; each node's last error is kept ---

    fn waiting_book(id: &str) -> Book {
        let mut book = Book { target: TO.into(), started_at: 10, ..Book::default() };
        book.nodes.insert(id.into(), part(NodeUpdateState::Waiting, None, 1_000));
        book
    }

    #[test]
    fn the_shorter_bounds_are_their_defaults_and_never_past_the_deadline() {
        let t = Timeouts::of(DEFAULT_DEADLINE_MS);
        assert_eq!((t.deadline_ms, t.ack_ms, t.stall_ms, t.cancel_ms), (DEFAULT_DEADLINE_MS, ACK_TIMEOUT_MS, STALL_TIMEOUT_MS, CANCEL_TIMEOUT_MS));
        const { assert!(ACK_TIMEOUT_MS <= 60_000 && CANCEL_TIMEOUT_MS <= 60_000 && STALL_TIMEOUT_MS < DEFAULT_DEADLINE_MS) };
        let short = Timeouts::from(3_000);
        assert_eq!((short.deadline_ms, short.ack_ms, short.stall_ms, short.cancel_ms), (3_000, 3_000, 3_000, 3_000));
    }

    /// The `.28` outage: a node told to update that never says a word of
    /// it fails `no_ack` once the ack timeout passed, not a whole deadline
    /// later, and its failure is kept as its last error.
    #[test]
    fn an_order_never_answered_fails_no_ack_after_the_ack_timeout_not_the_deadline() {
        let t = Timeouts::of(DEFAULT_DEADLINE_MS);
        let rollout = rolling_rollout();
        let mut book = waiting_book("n");
        let views = vec![view("n", 100)];
        let sent = step(&mut book, &rollout, &views, None, &hub_side(), 1_000, t);
        assert_eq!(sent.orders.len(), 1);
        assert_eq!((book.nodes["n"].state, book.nodes["n"].moved_at), (NodeUpdateState::Staging, None), "told, not yet answered");
        step(&mut book, &rollout, &views, None, &hub_side(), 1_000 + t.ack_ms, t);
        assert_eq!(book.nodes["n"].state, NodeUpdateState::Staging, "not past the ack timeout yet");
        let failed = step(&mut book, &rollout, &views, None, &hub_side(), 1_001 + t.ack_ms, t);
        let entry = &book.nodes["n"];
        assert_eq!((entry.state, entry.code), (NodeUpdateState::Failed, Some(FailureCode::NoAck)));
        let last = book.last_errors.get("n").cloned().expect("kept as its last error");
        assert_eq!(
            (last.code, last.state, last.version.as_str(), last.rollout_started_at, last.at, last.during, last.stage),
            (FailureCode::NoAck, NodeUpdateState::Failed, TO, 10, 1_001 + t.ack_ms, Some(NodeUpdateState::Staging), None)
        );
        let progress = failed.progress.unwrap();
        assert_eq!((progress.counts.failed, progress.counts.updating), (1, 0));
        assert_eq!(progress.halted_code, Some(FailureCode::TooManyFailed), "the breaker counts it as any failure");
    }

    #[test]
    fn an_order_answered_once_is_never_failed_for_no_ack() {
        let t = Timeouts::of(DEFAULT_DEADLINE_MS);
        let rollout = rolling_rollout();
        let mut book = waiting_book("n");
        let mut views = vec![view("n", 100)];
        let order = step(&mut book, &rollout, &views, None, &hub_side(), 1_000, t).orders[0].1.clone();
        views[0].report = Some(report(&order, NodeUpdateState::Staging));
        step(&mut book, &rollout, &views, None, &hub_side(), 2_000, t);
        assert_eq!(book.nodes["n"].moved_at, Some(2_000), "its first word answers the order");
        step(&mut book, &rollout, &views, None, &hub_side(), 1_001 + t.ack_ms, t);
        assert_eq!((book.nodes["n"].state, book.nodes["n"].code), (NodeUpdateState::Staging, None));
    }

    /// A node that answered, then whose download stops moving though its
    /// 30 s word that it still stages keeps coming (and keeps its deadline
    /// off), fails `stalled` once the stall timeout passed since it last
    /// moved: never left "downloading" for a whole deadline.
    #[test]
    fn a_staging_that_stops_moving_fails_stalled_though_its_heartbeat_keeps_coming() {
        let t = Timeouts::of(DEFAULT_DEADLINE_MS);
        let rollout = rolling_rollout();
        let mut book = waiting_book("n");
        let mut views = vec![view("n", 100)];
        let order = step(&mut book, &rollout, &views, None, &hub_side(), 1_000, t).orders[0].1.clone();
        views[0].report = Some(with_progress(&order, NodeUpdateState::Staging, UpdateProgress::downloading(10, Some(100))));
        step(&mut book, &rollout, &views, None, &hub_side(), 2_000, t);
        assert_eq!(book.nodes["n"].moved_at, Some(2_000));
        // Its bytes move on: the stall timeout counts from there.
        views[0].report = Some(with_progress(&order, NodeUpdateState::Staging, UpdateProgress::downloading(50, Some(100))));
        step(&mut book, &rollout, &views, None, &hub_side(), 60_000, t);
        assert_eq!(book.nodes["n"].moved_at, Some(60_000));
        // Then nothing moves, though its heartbeat keeps coming.
        let mut now = 60_000;
        while now + 30_000 <= 60_000 + t.stall_ms {
            now += 30_000;
            book.nodes.get_mut("n").unwrap().at = now;
            step(&mut book, &rollout, &views, None, &hub_side(), now, t);
            assert_eq!(book.nodes["n"].state, NodeUpdateState::Staging, "at {now}");
        }
        let stalled_at = 60_001 + t.stall_ms;
        book.nodes.get_mut("n").unwrap().at = stalled_at;
        step(&mut book, &rollout, &views, None, &hub_side(), stalled_at, t);
        let entry = &book.nodes["n"];
        assert_eq!((entry.state, entry.code), (NodeUpdateState::Failed, Some(FailureCode::Stalled)));
        let last = book.last_errors.get("n").cloned().unwrap();
        assert_eq!((last.code, last.during, last.stage, last.at), (FailureCode::Stalled, Some(NodeUpdateState::Staging), Some(UpdateStage::Downloading), stalled_at));
    }

    /// A drain waits on the node's running turns, however long they take:
    /// held to the deadline alone, never to the stall timeout.
    #[test]
    fn a_drain_that_waits_on_its_turns_is_never_taken_for_stalled() {
        let t = Timeouts::of(DEFAULT_DEADLINE_MS);
        let mut book = Book { target: TO.into(), started_at: 10, ..Book::default() };
        book.nodes.insert("n".into(), part(NodeUpdateState::Draining, Some("o"), 1_000));
        let mut views = vec![view("n", 100)];
        views[0].report = Some(with_progress("o", NodeUpdateState::Draining, UpdateProgress::draining(Some(1))));
        step(&mut book, &rolling_rollout(), &views, None, &hub_side(), 2_000, t);
        let later = 2_000 + 4 * t.stall_ms;
        book.nodes.get_mut("n").unwrap().at = later;
        step(&mut book, &rolling_rollout(), &views, None, &hub_side(), later, t);
        assert_eq!(book.nodes["n"].state, NodeUpdateState::Draining);
    }

    /// The node's own words, as the hub hears them: the same word again
    /// puts the deadline off but never counts as moving; a new byte does;
    /// its own failure is kept, and written, as its last error.
    #[test]
    fn a_heartbeat_that_says_nothing_new_puts_the_deadline_off_but_never_the_stall() {
        let dir = scratch("reported-stall");
        let fleet = Fleet::new(&dir, FROM);
        let node: NodeId = pill_proto::IdGen::new().id(1);
        {
            let mut book = fleet.lock();
            *book = Book { target: TO.into(), started_at: 10, ..Book::default() };
            book.nodes.insert(node.to_string(), Entry { moved_at: None, ..part(NodeUpdateState::Staging, Some("o1"), 1_000) });
        }
        let word = with_progress("o1", NodeUpdateState::Staging, UpdateProgress::downloading(10, Some(100)));
        fleet.reported(&node, &word);
        assert!(fleet.lock().nodes[node.as_str()].moved_at.is_some_and(|m| m > 1_000), "its first word answers the order");
        fleet.lock().nodes.get_mut(node.as_str()).unwrap().moved_at = Some(5);
        fleet.reported(&node, &word);
        let entry = fleet.lock().nodes[node.as_str()].clone();
        assert_eq!(entry.moved_at, Some(5), "the same word again: nothing moved");
        assert!(entry.at > 1_000, "but its deadline is put off");
        fleet.reported(&node, &with_progress("o1", NodeUpdateState::Staging, UpdateProgress::downloading(20, Some(100))));
        assert!(fleet.lock().nodes[node.as_str()].moved_at.is_some_and(|m| m > 5), "a new byte moves it");
        fleet.reported(&node, &UpdateReport { code: Some(FailureCode::FetchFailed), ..report("o1", NodeUpdateState::Failed) });
        let last = fleet.lock().last_errors.get(node.as_str()).cloned().expect("kept");
        assert_eq!(
            (last.code, last.during, last.stage, last.version.as_str(), last.rollout_started_at),
            (FailureCode::FetchFailed, Some(NodeUpdateState::Staging), Some(UpdateStage::Downloading), TO, 10)
        );
        let kept: Book = serde_json::from_slice(&std::fs::read(dir.join("fleet.json")).unwrap()).unwrap();
        assert_eq!(kept.last_errors.get(node.as_str()).map(|l| l.code), Some(FailureCode::FetchFailed), "written");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The ack timeout counts from when the order went out, not from the
    /// step that decided it: the hub may fetch the release file first.
    #[test]
    fn the_ack_timeout_counts_from_when_the_order_went_out() {
        let dir = scratch("order-sent");
        let fleet = Fleet::new(&dir, FROM);
        {
            let mut book = fleet.lock();
            *book = Book { target: TO.into(), started_at: 10, ..Book::default() };
            book.nodes.insert("n".into(), Entry { moved_at: None, ..part(NodeUpdateState::Staging, Some("o1"), 1_000) });
        }
        fleet.sent(&[("n", "o-other")]);
        assert_eq!(fleet.lock().nodes["n"].ordered.clone().map(|(at, _)| at), Some(1_000), "another order's word changes nothing");
        fleet.sent(&[("n", "o1")]);
        assert!(fleet.lock().nodes["n"].ordered.clone().is_some_and(|(at, id)| at > 1_000 && id == "o1"));
        // What the hub fetched for it is said until it is told, then no more; never for another order.
        fleet.fetching_for("n", "o1", UpdateProgress::downloading(5, Some(10)));
        fleet.fetched_for("n", "o-other");
        assert!(fleet.lock().nodes["n"].progress.is_some());
        fleet.fetched_for("n", "o1");
        assert_eq!(fleet.lock().nodes["n"].progress, None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A node's last failure stays in `fleet.status` through a resume, a
    /// cancel and a rollout started again, and goes only once it runs the
    /// target.
    #[test]
    fn a_nodes_last_error_outlives_a_resume_a_cancel_and_a_new_rollout_until_it_runs_the_target() {
        let t = Timeouts::of(DEFAULT_DEADLINE_MS);
        let n: NodeId = pill_proto::IdGen::new().id(1);
        let nid = n.to_string();
        let mut rollout = rolling_rollout();
        let mut book = waiting_book(&nid);
        let mut views = vec![view(&nid, 100)];
        let order = step(&mut book, &rollout, &views, None, &hub_side(), 1_000, t).orders[0].1.clone();
        views[0].report = Some(UpdateReport { code: Some(FailureCode::VerifyFailed), ..report(&order, NodeUpdateState::Failed) });
        step(&mut book, &rollout, &views, None, &hub_side(), 2_000, t);
        let first = book.last_errors.get(&nid).cloned().expect("kept");
        assert_eq!((first.code, first.at, first.rollout_started_at, first.version.as_str()), (FailureCode::VerifyFailed, 2_000, 10, TO));

        // Resumed: tried again, its code cleared, its last error kept.
        rollout.resumed_at = 3_000;
        let again = step(&mut book, &rollout, &views, None, &hub_side(), 3_000, t);
        assert_eq!(again.orders.len(), 1, "tried again");
        assert_eq!((book.nodes[&nid].state, book.nodes[&nid].code), (NodeUpdateState::Staging, None));
        assert_eq!(book.last_errors.get(&nid).cloned(), Some(first.clone()));

        // Called off while it stages again: it stops and says so.
        let order = again.orders[0].1.clone();
        let cancelled = FleetRollout { state: RolloutState::Cancelled, ..rollout.clone() };
        views[0].report = Some(report(&order, NodeUpdateState::Current));
        step(&mut book, &cancelled, &views, None, &hub_side(), 4_000, t);
        assert_eq!(book.nodes[&nid].state, NodeUpdateState::Current);
        assert_eq!(book.last_errors.get(&nid).cloned(), Some(first.clone()), "a cancel is no success");

        // Listed though the book is not of the rollout the record shows.
        let mut listed = status_nodes(None, &views, None, |_, _| true, None);
        assert_eq!(listed[0].last_error, None, "a live machine the list has no part for");
        with_last_errors(&mut listed, &book);
        assert_eq!(listed[0].last_error, Some(first.clone()));

        // Started again: planned afresh, the last error carried over.
        let restarted = FleetRollout { started_at: 20, ..rolling_rollout() };
        let fresh = step(&mut book, &restarted, &views, None, &hub_side(), 5_000, t);
        assert_eq!(book.started_at, 20);
        assert_eq!(book.last_errors.get(&nid).cloned(), Some(first.clone()));
        let shown = status_nodes(Some(&book), &views, None, |_, _| true, None);
        assert_eq!(shown[0].last_error, Some(first.clone()));
        let json = serde_json::to_value(&shown[0]).unwrap();
        assert_eq!((json["last_error"]["code"].clone(), json["last_error"]["rollout_started_at"].clone()), (json!("verify_failed"), json!(10)));

        // It runs the target at last: done, and its last error is gone.
        assert_eq!(fresh.orders.len(), 1);
        views[0].version = TO.into();
        step(&mut book, &restarted, &views, None, &hub_side(), 6_000, t);
        assert_eq!((book.nodes[&nid].state, book.last_errors.get(&nid).cloned()), (NodeUpdateState::Done, None));
        let mut cleared = status_nodes(Some(&book), &views, None, |_, _| true, None);
        with_last_errors(&mut cleared, &book);
        assert_eq!(cleared[0].last_error, None);
        assert!(!serde_json::to_string(&cleared).unwrap().contains("last_error"));
    }

    /// `fleet.status` says a machine is connected only as the hub's live
    /// connections have it: never as the book last wrote it.
    #[test]
    fn fleet_status_says_a_machine_is_connected_only_from_its_live_connection() {
        let mut ids = pill_proto::IdGen::new();
        let (a, b, c): (NodeId, NodeId, NodeId) = (ids.id(1), ids.id(2), ids.id(3));
        let mut book = Book { target: TO.into(), started_at: 10, ..Book::default() };
        for id in [&a, &b, &c] {
            book.nodes.insert(id.to_string(), Entry { connected: true, version: "0.0.9".into(), ..part(NodeUpdateState::Failed, None, 1_000) });
        }
        let mut away = view(b.as_str(), 100);
        away.connected = false;
        let live = vec![away, view(c.as_str(), 100)];
        let nodes = status_nodes(Some(&book), &live, None, |_, _| true, None);
        let of = |id: &NodeId| nodes.iter().find(|n| &n.node == id).cloned().unwrap();
        assert_eq!((of(&a).connected, of(&a).version.as_str()), (false, "0.0.9"), "no live connection: not connected, whatever the book wrote");
        assert!(!of(&b).connected, "its connection is gone");
        assert!(of(&c).connected);
        let unread = status_nodes(Some(&book), &[], None, |_, _| true, None);
        assert_eq!(unread.len(), 3);
        assert!(unread.iter().all(|n| !n.connected), "the live nodes not read: none is said connected");
    }

    /// Called off with nodes wedged mid-update: one staging or draining
    /// that never stops is failed once the cancel timeout passed, not a
    /// whole deadline later; one that never answered its order fails
    /// `no_ack`; one swapping, which no cancel stops, has the deadline.
    #[test]
    fn a_cancelled_rollout_settles_a_wedged_node_within_the_cancel_timeout_not_the_deadline() {
        let t = Timeouts::of(DEFAULT_DEADLINE_MS);
        let rollout = cancelled_rollout();
        let mut book = mid_rollout_book(1_000);
        book.nodes.insert("silent".into(), Entry { moved_at: None, ..part(NodeUpdateState::Staging, Some("o-silent"), 1_000) });
        let mut views = mid_rollout_views();
        views.push(view("silent", 100));
        let first = step(&mut book, &rollout, &views, None, &hub_side(), 2_000, t);
        assert_eq!(first.cancels.len(), 3, "{:?}", first.cancels);
        step(&mut book, &rollout, &views, None, &hub_side(), 2_000 + t.cancel_ms, t);
        assert_eq!(book.nodes["staging"].state, NodeUpdateState::Staging, "not past the cancel timeout yet");
        assert_eq!(book.nodes["draining"].state, NodeUpdateState::Draining);
        assert_eq!((book.nodes["silent"].state, book.nodes["silent"].code), (NodeUpdateState::Failed, Some(FailureCode::NoAck)), "never answered: no_ack");
        let settled = step(&mut book, &rollout, &views, None, &hub_side(), 2_001 + t.cancel_ms, t);
        for (id, during) in [("staging", NodeUpdateState::Staging), ("draining", NodeUpdateState::Draining)] {
            assert_eq!((book.nodes[id].state, book.nodes[id].code), (NodeUpdateState::Failed, Some(FailureCode::TimedOut)), "{id}");
            assert_eq!(book.last_errors.get(id).and_then(|l| l.during), Some(during), "{id}");
        }
        assert_eq!(book.nodes["swapping"].state, NodeUpdateState::Swapping, "a swap no cancel stops has the whole deadline");
        assert_eq!(settled.progress.unwrap().counts.updating, 1);
    }

    // --- [DUR-2 Step 4] cancel delivery, loaded books, stall scope, kept errors

    /// Review 1 P1-1: a node away when the rollout is called off fails once
    /// the cancel timeout passed since the cancel; back later, it is sent
    /// the cancel all the same, and its `current` settles it, its last
    /// error kept (a cancel is no success).
    #[test]
    fn a_node_away_at_the_cancel_is_sent_it_once_back_and_settles_current_on_its_answer() {
        let t = Timeouts::of(DEFAULT_DEADLINE_MS);
        let rollout = cancelled_rollout();
        let mut book = Book { target: TO.into(), started_at: 10, ..Book::default() };
        book.nodes.insert("lap".into(), part(NodeUpdateState::Draining, Some("o-lap"), 1_000));
        let mut views = vec![view("lap", 100)];
        views[0].connected = false;
        let first = step(&mut book, &rollout, &views, None, &hub_side(), 2_000, t);
        assert!(first.cancels.is_empty(), "away: nothing can be sent");
        book.nodes.get_mut("lap").unwrap().at = 2_000 + t.cancel_ms;
        step(&mut book, &rollout, &views, None, &hub_side(), 2_000 + t.cancel_ms, t);
        assert_eq!(book.nodes["lap"].state, NodeUpdateState::Draining, "not past the cancel timeout yet");
        step(&mut book, &rollout, &views, None, &hub_side(), 2_001 + t.cancel_ms, t);
        assert_eq!((book.nodes["lap"].state, book.nodes["lap"].code), (NodeUpdateState::Failed, Some(FailureCode::TimedOut)), "settled promptly though away");
        let error = book.last_errors.get("lap").cloned().expect("kept");

        // Back five minutes later: the cancel goes out on the new connection, once.
        views[0].connected = true;
        views[0].since = 300_000;
        let back = step(&mut book, &rollout, &views, None, &hub_side(), 300_000, t);
        assert_eq!(back.cancels, [("lap".to_owned(), "o-lap".to_owned())]);
        assert!(step(&mut book, &rollout, &views, None, &hub_side(), 301_000, t).cancels.is_empty(), "once per connection");
        // A late word of its drain changes nothing; its `current` settles it.
        views[0].report = Some(report("o-lap", NodeUpdateState::Draining));
        step(&mut book, &rollout, &views, None, &hub_side(), 302_000, t);
        assert_eq!(book.nodes["lap"].state, NodeUpdateState::Failed);
        views[0].report = Some(report("o-lap", NodeUpdateState::Current));
        let settled = step(&mut book, &rollout, &views, None, &hub_side(), 303_000, t);
        let entry = &book.nodes["lap"];
        assert_eq!((entry.state, entry.code, entry.ordered.clone()), (NodeUpdateState::Current, None, None));
        assert_eq!(book.last_errors.get("lap"), Some(&error), "a cancel is no success");
        assert!(settled.cancels.is_empty());
    }

    /// Review 1 P1-1: one back just before the cancel timeout has the whole
    /// cancel timeout from when the cancel reached it, though never past a
    /// whole deadline from the cancel.
    #[test]
    fn a_node_back_just_before_the_cancel_timeout_has_it_from_the_cancel_sent_capped_by_the_deadline() {
        for deadline in [DEFAULT_DEADLINE_MS, 90_000] {
            let t = Timeouts::with(deadline, ACK_TIMEOUT_MS, STALL_TIMEOUT_MS, CANCEL_TIMEOUT_MS);
            let rollout = cancelled_rollout();
            let mut book = Book { target: TO.into(), started_at: 10, ..Book::default() };
            book.nodes.insert("lap".into(), part(NodeUpdateState::Draining, Some("o-lap"), 1_000));
            let mut views = vec![view("lap", 100)];
            views[0].connected = false;
            step(&mut book, &rollout, &views, None, &hub_side(), 2_000, t);
            let back_at = 1_000 + t.cancel_ms;
            views[0].connected = true;
            views[0].since = back_at;
            book.nodes.get_mut("lap").unwrap().at = back_at;
            let sent = step(&mut book, &rollout, &views, None, &hub_side(), back_at, t);
            assert_eq!(sent.cancels.len(), 1, "{deadline}");
            assert_eq!(book.nodes["lap"].cancel_sent_at, Some(back_at));
            // The latest it may still be at it: the cancel timeout from
            // delivery, or a whole deadline from the cancel, the sooner.
            let until = (back_at + t.cancel_ms).min(2_000 + t.deadline_ms);
            book.nodes.get_mut("lap").unwrap().at = until;
            step(&mut book, &rollout, &views, None, &hub_side(), until, t);
            assert_eq!(book.nodes["lap"].state, NodeUpdateState::Draining, "{deadline}: not yet");
            book.nodes.get_mut("lap").unwrap().at = until + 1;
            step(&mut book, &rollout, &views, None, &hub_side(), until + 1, t);
            assert_eq!((book.nodes["lap"].state, book.nodes["lap"].code), (NodeUpdateState::Failed, Some(FailureCode::TimedOut)), "{deadline}");
        }
    }

    /// The hub's own `reported()` takes a late `current` from a node it
    /// failed under a cancel, and nothing else from it.
    #[test]
    fn a_late_current_after_a_cancel_settles_a_part_the_hub_failed_as_reported() {
        let dir = scratch("reported-late-cancel");
        let fleet = Fleet::new(&dir, FROM);
        let node: NodeId = pill_proto::IdGen::new().id(1);
        {
            let mut book = fleet.lock();
            *book = Book { target: TO.into(), started_at: 10, ..Book::default() };
            let failed = Entry { code: Some(FailureCode::TimedOut), cancelled_at: Some(2_000), ..part(NodeUpdateState::Failed, Some("o1"), 1_000) };
            book.nodes.insert(node.to_string(), failed);
        }
        fleet.reported(&node, &report("o1", NodeUpdateState::Draining));
        assert_eq!(fleet.lock().nodes[node.as_str()].state, NodeUpdateState::Failed, "never revived");
        fleet.reported(&node, &report("o-older", NodeUpdateState::Current));
        assert_eq!(fleet.lock().nodes[node.as_str()].state, NodeUpdateState::Failed, "another order's word");
        fleet.reported(&node, &report("o1", NodeUpdateState::Current));
        let entry = fleet.lock().nodes[node.as_str()].clone();
        assert_eq!((entry.state, entry.code, entry.ordered), (NodeUpdateState::Current, None, None));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Review 1 P2-1: a book an older hub kept (no `moved_at`) with a node
    /// that answered is never taken for `no_ack`; one that never answered
    /// has the ack timeout afresh; and time the hub was down is never
    /// held against a node.
    #[test]
    fn a_book_kept_by_an_older_hub_or_across_downtime_never_fails_an_answered_node() {
        let legacy = r#"{"target":"0.2.0","started_at":10,"nodes":{
            "said":{"name":"a","state":"staging","wave":0,"at":91000,"ordered":[1000,"o1"],"tried":true,"version":"0.1.0","connected":true,"progress":{"stage":"downloading","bytes_done":5,"bytes_total":10}},
            "drains":{"name":"b","state":"draining","wave":0,"at":1000,"ordered":[1000,"o2"],"tried":true,"version":"0.1.0","connected":true},
            "silent":{"name":"c","state":"staging","wave":0,"at":1000,"ordered":[1000,"o3"],"tried":true,"version":"0.1.0","connected":true}}}"#;
        let mut book: Book = serde_json::from_str(legacy).unwrap();
        assert!(book.nodes.values().all(|e| e.moved_at.is_none()) && book.last_errors.is_empty());
        let now = 500_000;
        migrate_loaded_book(&mut book, now);
        assert_eq!((book.nodes["said"].moved_at, book.nodes["drains"].moved_at), (Some(now), Some(now)), "answered: taken as so");
        assert_eq!((book.nodes["silent"].moved_at, book.nodes["silent"].ordered.clone()), (None, Some((now, "o3".to_owned()))), "its ack timeout counts afresh");
        assert_eq!(book.nodes["said"].at, 91_000, "the deadline stays as it was");

        let t = Timeouts::of(DEFAULT_DEADLINE_MS);
        let mut views: Vec<NodeView> = ["said", "drains", "silent"].iter().map(|id| view(id, 100)).collect();
        views[0].report = Some(with_progress("o1", NodeUpdateState::Staging, UpdateProgress::downloading(5, Some(10))));
        step(&mut book, &rolling_rollout(), &views, None, &hub_side(), now + 1, t);
        assert!(["said", "drains", "silent"].iter().all(|id| busy(book.nodes[*id].state)), "{:?}", book.nodes);
        step(&mut book, &rolling_rollout(), &views, None, &hub_side(), now + t.ack_ms + 1, t);
        assert_eq!((book.nodes["said"].state, book.nodes["silent"].code), (NodeUpdateState::Staging, Some(FailureCode::NoAck)));

        // A hub down past the stall timeout, its download kept as moved
        // long before: counted afresh as it starts.
        let mut down = Book { target: TO.into(), started_at: 10, ..Book::default() };
        down.nodes.insert("n".into(), Entry { progress: Some(UpdateProgress::downloading(5, Some(10))), ..part(NodeUpdateState::Staging, Some("o"), 1_000) });
        migrate_loaded_book(&mut down, 400_000);
        let mut back = vec![view("n", 100)];
        back[0].report = Some(with_progress("o", NodeUpdateState::Staging, UpdateProgress::downloading(5, Some(10))));
        step(&mut down, &rolling_rollout(), &back, None, &hub_side(), 400_001, t);
        assert_eq!(down.nodes["n"].state, NodeUpdateState::Staging, "never `stalled` for the hub's own downtime");

        // And as `Fleet::new` reads it from disk.
        let dir = scratch("legacy-book");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("fleet.json"), legacy).unwrap();
        let fleet = Fleet::new(&dir, FROM);
        assert!(fleet.lock().nodes["said"].moved_at.is_some_and(|m| m > 91_000));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Review 1 P2-2: only a connected node saying it downloads is failed
    /// `stalled`; one checking a signature, one that says no progress and
    /// one away are held to the deadline alone.
    #[test]
    fn only_a_connected_download_that_stops_moving_is_taken_for_stalled() {
        let t = Timeouts::of(DEFAULT_DEADLINE_MS);
        let mut book = Book { target: TO.into(), started_at: 10, ..Book::default() };
        let staging = |progress: Option<UpdateProgress>, order: &str| Entry { progress, ..part(NodeUpdateState::Staging, Some(order), 1_000) };
        book.nodes.insert("dl".into(), staging(Some(UpdateProgress::downloading(5, Some(10))), "o-dl"));
        book.nodes.insert("verifying".into(), staging(Some(UpdateProgress::at(UpdateStage::Verifying)), "o-verifying"));
        book.nodes.insert("quiet".into(), staging(None, "o-quiet"));
        book.nodes.insert("away".into(), staging(Some(UpdateProgress::downloading(5, Some(10))), "o-away"));
        let mut views: Vec<NodeView> = ["dl", "verifying", "quiet", "away"].iter().map(|id| view(id, 100)).collect();
        views[3].connected = false;
        let now = 1_001 + t.stall_ms;
        for entry in book.nodes.values_mut() {
            entry.at = now; // its 30 s word keeps coming
        }
        step(&mut book, &rolling_rollout(), &views, None, &hub_side(), now, t);
        assert_eq!((book.nodes["dl"].state, book.nodes["dl"].code), (NodeUpdateState::Failed, Some(FailureCode::Stalled)));
        for id in ["verifying", "quiet", "away"] {
            assert_eq!(book.nodes[id].state, NodeUpdateState::Staging, "{id}");
        }
    }

    /// DUR-2 Review 2 M1: a node's hello drops what it said of its update,
    /// so one whose connection alone dropped for longer than the stall
    /// timeout (its download going on meanwhile) is not failed `stalled`
    /// on the first step after it is back: the stall timeout counts from
    /// its new connection at the earliest, and fails it only if its bytes
    /// still do not move from there.
    #[test]
    fn a_download_back_on_a_new_connection_has_the_stall_timeout_to_say_where_it_is() {
        let t = Timeouts::of(DEFAULT_DEADLINE_MS);
        let mut book = Book { target: TO.into(), started_at: 10, ..Book::default() };
        book.nodes.insert("n".into(), Entry { progress: Some(UpdateProgress::downloading(5, Some(10))), ..part(NodeUpdateState::Staging, Some("o"), 1_000) });
        assert_eq!(book.nodes["n"].moved_at, Some(1_000));
        // Back after a gap past the stall timeout: its hello said nothing
        // of the update yet (`report` dropped).
        let back = 1_000 + t.stall_ms + 10_000;
        let views = vec![view("n", back)];
        for now in [back + 1, back + 500, back + t.stall_ms] {
            book.nodes.get_mut("n").unwrap().at = now;
            step(&mut book, &rolling_rollout(), &views, None, &hub_side(), now, t);
            assert_eq!((book.nodes["n"].state, book.nodes["n"].code), (NodeUpdateState::Staging, None), "at {now}");
        }
        // Its bytes never move on the new connection either: stalled.
        let stalled_at = back + t.stall_ms + 1;
        book.nodes.get_mut("n").unwrap().at = stalled_at;
        step(&mut book, &rolling_rollout(), &views, None, &hub_side(), stalled_at, t);
        assert_eq!((book.nodes["n"].state, book.nodes["n"].code), (NodeUpdateState::Failed, Some(FailureCode::Stalled)));
        assert_eq!(book.last_errors.get("n").map(|l| l.at), Some(stalled_at));

        // Back, and its first word after says its bytes moved: it goes on.
        let mut book = Book { target: TO.into(), started_at: 10, ..Book::default() };
        book.nodes.insert("n".into(), Entry { progress: Some(UpdateProgress::downloading(5, Some(10))), ..part(NodeUpdateState::Staging, Some("o"), 1_000) });
        let mut views = vec![view("n", back)];
        step(&mut book, &rolling_rollout(), &views, None, &hub_side(), back + 1, t);
        views[0].report = Some(with_progress("o", NodeUpdateState::Staging, UpdateProgress::downloading(8, Some(10))));
        step(&mut book, &rolling_rollout(), &views, None, &hub_side(), back + 500, t);
        assert_eq!(book.nodes["n"].moved_at, Some(back + 500));
        book.nodes.get_mut("n").unwrap().at = back + t.stall_ms + 1;
        step(&mut book, &rolling_rollout(), &views, None, &hub_side(), back + t.stall_ms + 1, t);
        assert_eq!(book.nodes["n"].state, NodeUpdateState::Staging, "counted from its last move, not its connection");
    }

    /// DUR-2 Review 2 M3: a machine revoked or removed from the record has
    /// its last error dropped when a rollout is planned again, so
    /// `fleet.json` never grows with machines gone for good. One merely
    /// away (still in the record's nodes) keeps its.
    #[test]
    fn a_revoked_machines_last_error_is_dropped_when_a_rollout_is_planned_again() {
        let t = Timeouts::of(DEFAULT_DEADLINE_MS);
        let error = |code: FailureCode| NodeLastError { code, state: NodeUpdateState::Failed, version: TO.into(), rollout_started_at: 10, at: 2_000, during: Some(NodeUpdateState::Staging), stage: None };
        let mut book = Book { target: TO.into(), started_at: 10, ..Book::default() };
        for (id, code) in [("here", FailureCode::VerifyFailed), ("away", FailureCode::NoAck), ("gone", FailureCode::Stalled)] {
            book.nodes.insert(id.into(), Entry { code: Some(code), ..part(NodeUpdateState::Failed, Some(&format!("o-{id}")), 1_000) });
            book.last_errors.insert(id.into(), error(code));
        }
        let mut away = view("away", 100);
        away.connected = false;
        let views = vec![view("here", 100), away];

        // The same rollout, stepped on: its part settles skipped, its last
        // error stays until the waves are made again.
        step(&mut book, &rolling_rollout(), &views, None, &hub_side(), 3_000, t);
        assert!(book.last_errors.contains_key("gone"));

        // Started again: the waves are made again without it.
        let restarted = FleetRollout { started_at: 20, ..rolling_rollout() };
        step(&mut book, &restarted, &views, None, &hub_side(), 4_000, t);
        assert_eq!(book.started_at, 20);
        assert_eq!(book.last_errors.keys().map(String::as_str).collect::<Vec<_>>(), vec!["away", "here"]);
        assert_eq!(book.last_errors.get("away").cloned(), Some(error(FailureCode::NoAck)));
        assert!(!book.nodes.contains_key("gone"));
        let kept = serde_json::to_string(&book).unwrap();
        assert!(!kept.contains("\"gone\""), "never written again: {kept}");
    }

    /// DUR-2 Review 2 N2: a node failed by the hub under a cancel (wedged,
    /// `timed_out`) is sent the cancel again on a new connection; one that
    /// said itself it failed (`fetch_failed`) after the cancel has nothing
    /// under way, and is never sent it again.
    #[test]
    fn only_a_node_the_hub_failed_under_a_cancel_is_sent_it_again_on_a_new_connection() {
        let t = Timeouts::of(DEFAULT_DEADLINE_MS);
        let cancelled = cancelled_rollout();
        let mut book = Book { target: TO.into(), started_at: 10, ..Book::default() };
        book.nodes.insert("wedged".into(), part(NodeUpdateState::Staging, Some("o-wedged"), 1_000));
        book.nodes.insert("fetch".into(), part(NodeUpdateState::Staging, Some("o-fetch"), 1_000));
        let mut views = vec![view("wedged", 100), view("fetch", 100)];
        let first = step(&mut book, &cancelled, &views, None, &hub_side(), 2_000, t);
        assert_eq!(first.cancels.len(), 2, "both told on their connection");

        // The one says its download failed; the other says nothing more.
        views[1].report = Some(UpdateReport { code: Some(FailureCode::FetchFailed), ..report("o-fetch", NodeUpdateState::Failed) });
        let late = 2_001 + t.cancel_ms;
        step(&mut book, &cancelled, &views, None, &hub_side(), late, t);
        assert_eq!((book.nodes["fetch"].state, book.nodes["fetch"].code), (NodeUpdateState::Failed, Some(FailureCode::FetchFailed)));
        assert_eq!((book.nodes["wedged"].state, book.nodes["wedged"].code), (NodeUpdateState::Failed, Some(FailureCode::TimedOut)));
        assert!(book.nodes["fetch"].cancelled_at.is_some(), "it failed after the cancel");

        // Both back on a new connection (a hello drops what they said).
        for v in &mut views {
            v.since = late + 1_000;
            v.report = None;
        }
        let again = step(&mut book, &cancelled, &views, None, &hub_side(), late + 2_000, t);
        assert_eq!(again.cancels, vec![("wedged".to_owned(), "o-wedged".to_owned())], "the node's own failure is never sent a cancel");
    }

    /// Review 1 P2-3: a machine that failed `.29`, kept out of the hub-only
    /// `.30` rollout after (it runs the `.28` node build `.30` asks for), keeps
    /// its `.29` failure in `fleet.status` until it runs `.29` or later.
    #[test]
    fn a_failure_outlives_a_hub_only_rollout_that_leaves_the_machine_out() {
        let t = Timeouts::of(DEFAULT_DEADLINE_MS);
        let (v28, v29, v30) = ("0.1.28", "0.1.29", "0.1.30");
        let n: NodeId = pill_proto::IdGen::new().id(1);
        let nid = n.to_string();
        let hub = HubSide { running: v28, ..hub_side() };
        let mut views = vec![NodeView { version: v28.into(), ..view(&nid, 100) }];
        let r29 = FleetRollout { target_version: v29.into(), ..rolling_rollout() };
        let mut book = Book { target: v29.into(), started_at: 10, ..Book::default() };
        book.nodes.insert(nid.clone(), part(NodeUpdateState::Waiting, None, 1_000));
        step(&mut book, &r29, &views, None, &hub, 1_000, t);
        step(&mut book, &r29, &views, None, &hub, 1_001 + t.ack_ms, t);
        let error = book.last_errors.get(&nid).cloned().expect("no_ack kept");
        assert_eq!((error.code, error.version.as_str()), (FailureCode::NoAck, v29));
        // Called off: the hub stays on .28.
        step(&mut book, &FleetRollout { state: RolloutState::Cancelled, ..r29.clone() }, &views, None, &hub, 70_000, t);

        // A hub-only .30 (node build .28): the machine is left out.
        book.pinned = Some(Pinned {
            version: v30.into(),
            manifest: String::new(),
            signatures: Vec::new(),
            sha256: String::new(),
            min_node_version: String::new(),
            protocol: (0, 0),
            platforms: Vec::new(),
            interrupts_threads: Some(false),
            node_version: v28.into(),
            node_release: None,
        });
        let r30 = FleetRollout { target_version: v30.into(), started_at: 20, ..rolling_rollout() };
        step(&mut book, &r30, &views, None, &hub, 80_000, t);
        assert_eq!(book.target, v30);
        assert!(!book.nodes.contains_key(&nid), "left out of the hub-only rollout");
        let shown = status_nodes(Some(&book), &views, None, |_, _| true, None);
        assert_eq!(shown[0].last_error.as_ref(), Some(&error), "still in fleet.status");
        let mut listed = status_nodes(None, &views, None, |_, _| true, None);
        with_last_errors(&mut listed, &book);
        assert_eq!(listed[0].last_error.as_ref(), Some(&error));
        step(&mut book, &r30, &views, None, &hub, 81_000, t);
        assert_eq!(book.last_errors.get(&nid), Some(&error), "on .28 it never ran what failed");

        // It runs .29 at last: the failure is behind it.
        views[0].version = v29.into();
        step(&mut book, &r30, &views, None, &hub, 82_000, t);
        assert_eq!(book.last_errors.get(&nid), None);
    }

    // --- warm snapshots ------------------------------------------------------

    fn wal_db(path: &Path) -> rusqlite::Connection {
        let conn = rusqlite::Connection::open(path).unwrap();
        conn.execute_batch("PRAGMA journal_mode = WAL; CREATE TABLE IF NOT EXISTS t (id INTEGER PRIMARY KEY, body BLOB);").unwrap();
        conn
    }

    fn insert(conn: &rusqlite::Connection, from: i64, to: i64) {
        conn.execute_batch("BEGIN").unwrap();
        for id in from..to {
            conn.execute("INSERT INTO t (id, body) VALUES (?1, randomblob(4000))", [id]).unwrap();
        }
        conn.execute_batch("COMMIT").unwrap();
    }

    /// The warm snapshot's first pass, as [`Fleet::warm_snapshot`] makes it.
    fn first_pass(data: &Path, version: &str) -> (PathBuf, Vec<PathBuf>) {
        let dir = pill_watchdog::warm_dir(data, version);
        std::fs::create_dir_all(&dir).unwrap();
        let done = std::sync::atomic::AtomicU64::new(0);
        let files: Vec<PathBuf> = warm_candidates(data, 0).into_iter().map(|(path, _)| path).collect();
        for src in &files {
            warm_copy(src, &dir.join(src.file_name().unwrap()), &done).unwrap();
        }
        assert!(done.load(Ordering::Relaxed) > 0);
        (dir, files)
    }

    fn wal_len(db: &Path) -> u64 {
        std::fs::metadata(format!("{}-wal", db.display())).map(|m| m.len()).unwrap_or(0)
    }

    #[test]
    fn a_pinned_warm_snapshot_holds_the_database_through_the_hubs_exit_and_rolls_back_whole() {
        let data = scratch("warm-pinned");
        let db = data.join("record.db");
        let writer = wal_db(&db);
        insert(&writer, 0, 400);
        let (dir, files) = first_pass(&data, "0.2.0");
        assert_eq!(files, std::slice::from_ref(&db));
        // Written between the passes: the second patches the copy.
        insert(&writer, 400, 450);
        let pins = pin_warm_snapshot(&dir, "0.2.0", &files).unwrap();
        assert_eq!(pins.pinned(), 1);
        let manifest: pill_watchdog::WarmManifest = serde_json::from_slice(&std::fs::read(dir.join("warm.json")).unwrap()).unwrap();
        assert_eq!(manifest.version, "0.2.0");
        assert!(manifest.files["record.db"].pinned);
        let stamp = pill_watchdog::FileStamp::of(&db).unwrap();
        assert_eq!(manifest.files["record.db"].stamp.as_ref(), Some(&stamp));
        assert_eq!(std::fs::read(&db).unwrap(), std::fs::read(dir.join("record.db")).unwrap(), "the copy is the database");
        // Written after the pin: into the log, never the database, which no
        // checkpoint can write meanwhile.
        insert(&writer, 450, 600);
        writer.busy_timeout(Duration::from_millis(50)).unwrap();
        let _ = writer.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| row.get::<_, i64>(0));
        assert_eq!(pill_watchdog::FileStamp::of(&db).unwrap(), stamp);
        // The hub's own connections close as it exits: nothing is
        // checkpointed with the pin still held.
        drop(writer);
        assert!(wal_len(&db) > 0, "the log holds what was written after the pin");
        assert_eq!(pill_watchdog::FileStamp::of(&db).unwrap(), stamp);
        // The watchdog, once the hub is down: the copy is taken as it is.
        let made = pill_watchdog::snapshot_with(&data, "0.2.0", Some(&dir), false).unwrap();
        assert_eq!(made.method, "warm_pinned");
        assert!(made.reused_bytes >= stamp.len, "{made:?}");
        assert!(made.copied_bytes < stamp.len, "only the log and its index were copied: {made:?}");
        assert!(!dir.exists(), "renamed into place");
        drop(pins);
        // Rolled back from it: every row, the ones after the pin too.
        let back = scratch("warm-pinned-back");
        pill_watchdog::restore_into(&back, &made.dir, &back.join("kept")).unwrap();
        let conn = rusqlite::Connection::open(back.join("record.db")).unwrap();
        let rows: i64 = conn.query_row("SELECT count(*) FROM t", [], |row| row.get(0)).unwrap();
        assert_eq!(rows, 600);
        let check: String = conn.query_row("PRAGMA integrity_check", [], |row| row.get(0)).unwrap();
        assert_eq!(check, "ok");
        let _ = std::fs::remove_dir_all(&data);
        let _ = std::fs::remove_dir_all(&back);
    }

    #[cfg(unix)]
    /// A warm copy replaced between the passes by a link to another file,
    /// or by a second name of another live database: the second pass never
    /// writes through it, and makes the copy again, a file of its own.
    #[test]
    fn a_warm_copy_replaced_by_a_link_before_the_second_pass_is_made_again_never_written_through() {
        use std::os::unix::fs::MetadataExt;
        for how in ["symlink", "hardlink"] {
            let data = scratch(&format!("warm-replaced-{how}"));
            let db = data.join("record.db");
            let writer = wal_db(&db);
            insert(&writer, 0, 100);
            // Another live database, written as much, so it passes for
            // the copy but for its bytes.
            let other = data.join("transcripts.db");
            let other_writer = wal_db(&other);
            insert(&other_writer, 0, 100);
            other_writer.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| row.get::<_, i64>(0)).unwrap();
            // Outside the data folder: never one of the hub's databases.
            let victim = scratch(&format!("warm-replaced-{how}-victim")).join("victim.db");
            std::fs::write(&victim, b"not the hub's").unwrap();
            let (dir, files) = first_pass(&data, "0.2.0");
            assert!(files.contains(&db) && files.contains(&other), "{files:?}");
            insert(&writer, 100, 150);
            let warm = dir.join("record.db");
            std::fs::remove_file(&warm).unwrap();
            let target = match how {
                "symlink" => {
                    std::os::unix::fs::symlink(&victim, &warm).unwrap();
                    victim.clone()
                }
                _ => {
                    std::fs::hard_link(&other, &warm).unwrap();
                    other.clone()
                }
            };
            let theirs = std::fs::read(&target).unwrap();
            let pins = pin_warm_snapshot(&dir, "0.2.0", &files).unwrap();
            assert_eq!(std::fs::read(&target).unwrap(), theirs, "{how}: what it named is untouched");
            let meta = std::fs::symlink_metadata(&warm).unwrap();
            assert!(meta.file_type().is_file(), "{how}: a file, not a link");
            assert_eq!(meta.nlink(), 1, "{how}: a file of its own");
            assert_ne!(meta.ino(), std::fs::metadata(&db).unwrap().ino(), "{how}");
            assert_ne!(meta.ino(), std::fs::metadata(&target).unwrap().ino(), "{how}");
            assert_eq!(std::fs::metadata(&target).unwrap().nlink(), 1, "{how}: its second name is gone");
            assert_eq!(std::fs::read(&warm).unwrap(), std::fs::read(&db).unwrap(), "{how}: the copy is the database");
            let manifest: pill_watchdog::WarmManifest = serde_json::from_slice(&std::fs::read(dir.join("warm.json")).unwrap()).unwrap();
            let entry = &manifest.files["record.db"];
            let db_stamp = pill_watchdog::FileStamp::of(&db).unwrap();
            assert!(entry.pinned, "{how}: made again, and pinned");
            assert_eq!(entry.len, meta.len(), "{how}");
            assert_eq!(entry.header_100b_hex, pill_watchdog::header_100b_hex(&warm).unwrap(), "{how}");
            assert_eq!(entry.header_100b_hex, db_stamp.header_100b_hex, "{how}");
            assert_eq!(entry.stamp.as_ref(), Some(&db_stamp), "{how}");
            // The watchdog takes it as it is.
            let made = pill_watchdog::snapshot_with(&data, "0.2.0", Some(&dir), false).unwrap();
            assert_eq!(made.method, "warm_pinned", "{how}: {made:?}");
            assert_eq!(std::fs::read(made.dir.join("record.db")).unwrap(), std::fs::read(&db).unwrap(), "{how}");
            drop(pins);
            drop(writer);
            drop(other_writer);
            let _ = std::fs::remove_dir_all(&data);
            let _ = std::fs::remove_dir_all(victim.parent().unwrap());
        }
    }

    #[cfg(unix)]
    /// A warm copy gone before the second pass, or turned into a folder
    /// holding a link to a file outside: made again whole, a file of its
    /// own, pinned, and nothing outside is touched.
    #[test]
    fn a_warm_copy_gone_or_turned_into_a_folder_before_the_second_pass_is_made_again_whole() {
        use std::os::unix::fs::MetadataExt;
        for how in ["gone", "folder"] {
            let data = scratch(&format!("warm-fresh-{how}"));
            let db = data.join("record.db");
            let writer = wal_db(&db);
            insert(&writer, 0, 100);
            let outside = scratch(&format!("warm-fresh-{how}-outside")).join("outside.db");
            std::fs::write(&outside, b"never the hub's").unwrap();
            let (dir, files) = first_pass(&data, "0.2.0");
            insert(&writer, 100, 150);
            let warm = dir.join("record.db");
            std::fs::remove_file(&warm).unwrap();
            if how == "folder" {
                std::fs::create_dir(&warm).unwrap();
                std::os::unix::fs::symlink(&outside, warm.join("link.db")).unwrap();
                std::fs::write(warm.join("inside"), b"in the way").unwrap();
            }
            let pins = pin_warm_snapshot(&dir, "0.2.0", &files).unwrap();
            assert_eq!(pins.pinned(), 1, "{how}");
            assert_eq!(std::fs::read(&outside).unwrap(), b"never the hub's", "{how}: the file outside is untouched");
            assert_eq!(std::fs::symlink_metadata(&outside).unwrap().nlink(), 1, "{how}");
            let meta = std::fs::symlink_metadata(&warm).unwrap();
            assert!(meta.file_type().is_file(), "{how}: a file again");
            assert_eq!(meta.nlink(), 1, "{how}: a file of its own");
            assert_eq!(std::fs::read(&warm).unwrap(), std::fs::read(&db).unwrap(), "{how}: the copy is the database");
            let manifest: pill_watchdog::WarmManifest = serde_json::from_slice(&std::fs::read(dir.join("warm.json")).unwrap()).unwrap();
            let entry = &manifest.files["record.db"];
            let db_stamp = pill_watchdog::FileStamp::of(&db).unwrap();
            assert!(entry.pinned, "{how}");
            assert_eq!(entry.len, meta.len(), "{how}");
            assert_eq!(entry.header_100b_hex, pill_watchdog::header_100b_hex(&warm).unwrap(), "{how}");
            assert_eq!(entry.stamp.as_ref(), Some(&db_stamp), "{how}");
            drop(pins);
            drop(writer);
            let _ = std::fs::remove_dir_all(&data);
            let _ = std::fs::remove_dir_all(outside.parent().unwrap());
        }
    }

    #[cfg(unix)]
    /// The warm folder made a link to the data folder between the passes:
    /// its copy's name is the live database itself. The second pass fails
    /// closed: the database is never removed, written nor opened outside
    /// SQLite (its lock holds), and only the link goes with the pins.
    #[test]
    fn a_warm_folder_turned_into_a_link_to_the_data_folder_fails_closed_and_never_unlinks_the_database() {
        use std::os::unix::fs::MetadataExt;
        let data = scratch("warm-aliased");
        let db = data.join("record.db");
        let writer = wal_db(&db);
        insert(&writer, 0, 100);
        let (dir, files) = first_pass(&data, "0.2.0");
        insert(&writer, 100, 150);
        std::fs::remove_dir_all(&dir).unwrap();
        std::os::unix::fs::symlink(&data, &dir).unwrap();
        let before = std::fs::symlink_metadata(&db).unwrap();
        let err = match pin_warm_snapshot(&dir, "0.2.0", &files) {
            Ok(_) => panic!("a warm copy that is the live database is never taken"),
            Err(err) => err,
        };
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput, "{err}");
        let after = std::fs::symlink_metadata(&db).expect("the live database is still there");
        assert!(after.file_type().is_file());
        // The very same file, never removed nor cut: only grown, by the
        // pin's checkpoint of its log into it before the copy was looked at.
        assert_eq!((after.dev(), after.ino(), after.nlink()), (before.dev(), before.ino(), 1), "the very same file, never removed");
        assert!(after.len() >= before.len(), "never cut: {} then {}", before.len(), after.len());
        assert!(!data.join("warm.json").exists(), "nothing written into the data folder");
        assert!(std::fs::symlink_metadata(&dir).is_err(), "the pins let go of the link, not of what it names");
        assert!(data.is_dir());
        let (lock, rows) = probe_from_another_process(&db, false);
        assert_eq!((lock.as_str(), rows), ("rdlck", Some(150)), "the hub's lock holds and every row is there");
        let rows: i64 = writer.query_row("SELECT count(*) FROM t", [], |row| row.get(0)).unwrap();
        assert_eq!(rows, 150);
        let check: String = writer.query_row("PRAGMA integrity_check", [], |row| row.get(0)).unwrap();
        assert_eq!(check, "ok");
        drop(writer);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[cfg(unix)]
    /// The warm folder made a link to the data folder between the passes,
    /// the live database having a second name elsewhere (`nlink` 2): its
    /// copy's name is still the live database's own. The second pass fails
    /// closed on the folder itself, never taking the name for a second one
    /// to remove: the database keeps both names, its lock and every row.
    #[test]
    fn a_warm_folder_aliased_to_the_data_folder_fails_closed_even_when_the_database_has_a_second_name() {
        use std::os::unix::fs::MetadataExt;
        let data = scratch("warm-aliased-nlink2");
        let db = data.join("record.db");
        let writer = wal_db(&db);
        insert(&writer, 0, 100);
        let (dir, files) = first_pass(&data, "0.2.0");
        insert(&writer, 100, 150);
        let second = data.join("upgrade").join("record.db.second");
        std::fs::hard_link(&db, &second).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        std::os::unix::fs::symlink(&data, &dir).unwrap();
        let before = std::fs::symlink_metadata(&db).unwrap();
        assert_eq!(before.nlink(), 2, "the live database has a second name");
        let err = match pin_warm_snapshot(&dir, "0.2.0", &files) {
            Ok(_) => panic!("a warm folder that is the data folder is never taken"),
            Err(err) => err,
        };
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput, "{err}");
        let after = std::fs::symlink_metadata(&db).expect("the live database is still there by its own name");
        assert!(after.file_type().is_file());
        assert_eq!((after.dev(), after.ino(), after.nlink()), (before.dev(), before.ino(), 2), "the very same file, both names kept");
        assert_eq!(std::fs::symlink_metadata(&second).unwrap().ino(), before.ino());
        assert!(after.len() >= before.len(), "never cut: {} then {}", before.len(), after.len());
        assert!(!data.join("warm.json").exists(), "nothing written into the data folder");
        assert!(std::fs::symlink_metadata(&dir).is_err(), "the pins let go of the link, not of what it names");
        assert!(data.is_dir());
        let (lock, rows) = probe_from_another_process(&db, false);
        assert_eq!((lock.as_str(), rows), ("rdlck", Some(150)), "the hub's lock holds and every row is there");
        let check: String = writer.query_row("PRAGMA integrity_check", [], |row| row.get(0)).unwrap();
        assert_eq!(check, "ok");
        drop(writer);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[cfg(unix)]
    /// The data folder itself named as the warm folder (as a mount over the
    /// warm folder's name would make it, no link to tell it by): refused,
    /// and letting go of it deletes nothing, the database nor its folder,
    /// nor a folder that holds it.
    #[test]
    fn a_warm_folder_that_is_the_data_folder_itself_is_refused_and_never_deleted() {
        use std::os::unix::fs::MetadataExt;
        let outer = scratch("warm-is-data");
        let data = outer.join("data");
        std::fs::create_dir_all(&data).unwrap();
        let db = data.join("record.db");
        let writer = wal_db(&db);
        insert(&writer, 0, 50);
        let before = std::fs::symlink_metadata(&db).unwrap();
        let err = match pin_warm_snapshot(&data, "0.2.0", std::slice::from_ref(&db)) {
            Ok(_) => panic!("the data folder is never a warm folder"),
            Err(err) => err,
        };
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput, "{err}");
        assert!(data.is_dir(), "the data folder is still there");
        let after = std::fs::symlink_metadata(&db).expect("the live database is still there");
        assert_eq!((after.dev(), after.ino()), (before.dev(), before.ino()));
        assert!(!data.join("warm.json").exists());
        // Let go of by hand: never the data folder, nor one holding it.
        remove_warm_dir(&data, std::slice::from_ref(&data));
        remove_warm_dir(&outer, std::slice::from_ref(&data));
        assert!(db.exists(), "left as it is");
        // A link to it goes, not what it names; a warm folder of its own goes.
        let link = data.with_extension("link");
        std::os::unix::fs::symlink(&data, &link).unwrap();
        remove_warm_dir(&link, std::slice::from_ref(&data));
        assert!(std::fs::symlink_metadata(&link).is_err() && db.exists());
        let warm = data.join("backups").join(".pre-0.2.0.warm");
        std::fs::create_dir_all(&warm).unwrap();
        remove_warm_dir(&warm, std::slice::from_ref(&data));
        assert!(!warm.exists());
        let rows: i64 = writer.query_row("SELECT count(*) FROM t", [], |row| row.get(0)).unwrap();
        assert_eq!(rows, 50);
        drop(writer);
        let _ = std::fs::remove_dir_all(&outer);
    }

    #[cfg(unix)]
    #[test]
    fn same_dir_tells_a_folder_by_what_it_is_not_how_it_is_named() {
        let data = scratch("same-dir");
        let alias = data.with_extension("alias");
        std::os::unix::fs::symlink(&data, &alias).unwrap();
        assert!(same_dir(&data, &alias).unwrap(), "a link to it");
        assert!(same_dir(&data.join("upgrade").join(".."), &data).unwrap(), "spelled another way");
        assert!(!same_dir(&data, &data.join("upgrade")).unwrap(), "a folder in it");
        assert_eq!(same_dir(&data.join("gone"), &data).unwrap_err().kind(), std::io::ErrorKind::NotFound);
        let _ = std::fs::remove_file(&alias);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[cfg(unix)]
    /// A fifo (or a folder) where a database was looked for is refused at
    /// once, never opened waiting for a writer under the kept files' lock,
    /// and `keep` never runs on it; the lock is free for the next.
    #[test]
    fn open_live_readonly_if_refuses_what_is_not_a_regular_file_at_once() {
        use std::os::unix::ffi::OsStrExt;
        let dir = scratch("live-fifo");
        let fifo = dir.join("record.db");
        let name = std::ffi::CString::new(fifo.as_os_str().as_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0, "{}", std::io::Error::last_os_error());
        let (tx, rx) = std::sync::mpsc::channel();
        let (at, folder) = (fifo.clone(), dir.join("upgrade"));
        std::thread::spawn(move || {
            let mut ran = false;
            let fifo = open_live_readonly_if(&at, |_| {
                ran = true;
                true
            })
            .map(|kept| kept.is_some());
            let folder = open_live_readonly(&folder).map(drop);
            let _ = tx.send((fifo.map_err(|e| e.kind()), folder.map_err(|e| e.kind()), ran));
        });
        let (fifo_said, folder_said, ran) = rx.recv_timeout(Duration::from_secs(10)).expect("never held waiting for a writer");
        assert_eq!(fifo_said, Err(std::io::ErrorKind::InvalidInput));
        assert_eq!(folder_said, Err(std::io::ErrorKind::InvalidInput));
        assert!(!ran, "keep never looks at a fifo");
        assert!(!live_read_file_kept(&fifo) && !live_read_file_kept(&dir.join("upgrade")));
        let db = dir.join("real.db");
        std::fs::write(&db, b"SQLite format 3\0 and the rest").unwrap();
        assert!(open_live_readonly(&db).is_ok() && live_read_file_kept(&db), "a regular file is still kept");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    /// A fifo swapped in after the `stat` (here: opened with no `stat`
    /// first) never holds the open waiting for a writer (`O_NONBLOCK`), and
    /// is refused by the `fstat` of what was opened, its descriptor closed
    /// again; a regular file is answered with its device and inode.
    #[test]
    fn opening_a_fifo_swapped_in_never_waits_and_is_refused_after_the_open() {
        use std::os::unix::ffi::OsStrExt;
        use std::os::unix::fs::MetadataExt;
        let dir = scratch("live-fifo-open");
        let fifo = dir.join("record.db");
        let name = std::ffi::CString::new(fifo.as_os_str().as_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0, "{}", std::io::Error::last_os_error());
        let (tx, rx) = std::sync::mpsc::channel();
        let at = fifo.clone();
        std::thread::spawn(move || {
            let _ = tx.send(open_regular_nonblocking(&at).map(|(_, id)| id.is_ok()).map_err(|e| e.kind()));
        });
        let said = rx.recv_timeout(Duration::from_secs(10)).expect("the open never waits for a writer");
        assert_eq!(said, Err(std::io::ErrorKind::InvalidInput), "refused by the fstat after the open");
        let db = dir.join("real.db");
        std::fs::write(&db, b"SQLite format 3\0").unwrap();
        let meta = std::fs::metadata(&db).unwrap();
        let (_, id) = open_regular_nonblocking(&db).unwrap();
        assert_eq!(id.unwrap(), (meta.dev(), meta.ino()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    /// Something left at the warm folder's name once stale ones were swept
    /// (a folder the sweep refused) is never written into: no warm snapshot
    /// is made; with nothing there, the folder is the one to make.
    #[test]
    fn a_warm_folder_left_by_the_sweep_is_never_written_into() {
        let data = scratch("warm-left");
        let dir = pill_watchdog::warm_dir(&data, "0.2.0");
        assert_eq!(warm_dir_free(&data, "v0.2.0"), Some(dir.clone()));
        std::fs::create_dir_all(dir.join("inner")).unwrap();
        assert_eq!(warm_dir_free(&data, "0.2.0"), None, "a folder left there");
        std::fs::remove_dir_all(&dir).unwrap();
        std::os::unix::fs::symlink(&data, &dir).unwrap();
        assert_eq!(warm_dir_free(&data, "0.2.0"), None, "a link left there");
        let _ = std::fs::remove_dir_all(&data);
    }

    /// Set only for [`a_lock_probe_in_a_process_of_its_own`], run by
    /// [`probe_from_another_process`]: the database it looks at. Unset (a
    /// bare `cargo test -- --ignored`), the child does nothing.
    const LOCK_CHILD: &str = "PILL_HUB_FLEET_TEST_LOCK_CHILD";
    /// Set beside [`LOCK_CHILD`] when the child only asks the lock, never
    /// opening the database with SQLite.
    const LOCK_CHILD_ONLY: &str = "PILL_HUB_FLEET_TEST_LOCK_CHILD_ONLY";

    /// What another process sees of `db`: the lock `F_GETLK` says is in
    /// the way of a write lock over all of it (`rdlck`: a `SHARED` one),
    /// and, unless `lock_only`, the rows a read-write SQLite connection of
    /// its own reads before it closes (and, were nothing held, takes the
    /// database exclusively to checkpoint it and delete its `-wal`).
    pub(crate) fn probe_from_another_process(db: &Path, lock_only: bool) -> (String, Option<i64>) {
        let mut child = std::process::Command::new(std::env::current_exe().expect("this test's own program"));
        child
            .args(["--ignored", "--exact", "fleet::tests::a_lock_probe_in_a_process_of_its_own", "--test-threads=1", "--nocapture"])
            .env(LOCK_CHILD, db)
            .env_remove("PILL_HUB_STATUS_FD")
            .env_remove("PILL_HUB_CLIENTS_FD");
        if lock_only {
            child.env(LOCK_CHILD_ONLY, "1");
        } else {
            child.env_remove(LOCK_CHILD_ONLY);
        }
        let out = child.output().expect("a process of this test's own");
        let said = String::from_utf8_lossy(&out.stdout);
        // Said on the line libtest begins with the test's name (`--nocapture`).
        let line = said.lines().find_map(|line| line.split_once("lock-probe: ").map(|(_, said)| said)).filter(|_| out.status.success());
        let Some(line) = line else { panic!("the probe of {} said: {said}{}", db.display(), String::from_utf8_lossy(&out.stderr)) };
        let mut lock = String::new();
        let mut rows = None;
        for part in line.split_whitespace() {
            match part.split_once('=') {
                Some(("lock", v)) => lock = v.to_owned(),
                Some(("rows", v)) => rows = v.parse().ok(),
                _ => {}
            }
        }
        (lock, rows)
    }

    #[test]
    #[ignore = "run in a process of its own by probe_from_another_process"]
    // `flock`'s fields and the `F_*` constants are `c_short` or `c_int` by
    // platform: a cast needed on one is none on another.
    #[cfg(unix)]
    #[allow(clippy::unnecessary_cast)]
    fn a_lock_probe_in_a_process_of_its_own() {
        use std::os::fd::AsRawFd;
        let Some(db) = std::env::var_os(LOCK_CHILD).map(PathBuf::from) else { return };
        let lock = {
            let file = std::fs::OpenOptions::new().read(true).write(true).open(&db).unwrap();
            // SAFETY: a plain C struct, all zeroes a valid value.
            let mut fl: libc::flock = unsafe { std::mem::zeroed() };
            fl.l_type = libc::F_WRLCK as _;
            fl.l_whence = libc::SEEK_SET as _;
            fl.l_start = 0;
            fl.l_len = 0;
            // SAFETY: an open descriptor and a flock that outlives the call.
            let rc = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETLK, &mut fl) };
            assert_eq!(rc, 0, "F_GETLK: {}", std::io::Error::last_os_error());
            let held = fl.l_type as libc::c_int;
            if held == libc::F_RDLCK as libc::c_int {
                "rdlck"
            } else if held == libc::F_WRLCK as libc::c_int {
                "wrlck"
            } else if held == libc::F_UNLCK as libc::c_int {
                "unlck"
            } else {
                "other"
            }
        };
        if std::env::var_os(LOCK_CHILD_ONLY).is_some() {
            println!("lock-probe: lock={lock}");
            return;
        }
        let conn = rusqlite::Connection::open(&db).unwrap();
        let rows: i64 = conn.query_row("SELECT count(*) FROM t", [], |row| row.get(0)).unwrap();
        drop(conn);
        println!("lock-probe: lock={lock} rows={rows}");
    }

    #[cfg(unix)]
    /// The hub's SQLite locks on its live databases hold through a warm
    /// snapshot: SQLite's locks are POSIX advisory locks of the process,
    /// which closing any descriptor of the file drops. Looked at from
    /// another process (`F_GETLK`, and a read-write SQLite connection
    /// opened, read and closed): before, after the first pass and the pin,
    /// after a copy made again where it was a second name of another live
    /// database (both databases), and after the update is called off with
    /// more written, the log never checkpointed away nor deleted by the
    /// other process. In this test's process nothing but the warm
    /// snapshot's own code opens either database outside SQLite.
    #[test]
    fn warm_snapshots_never_drop_the_hubs_sqlite_locks() {
        use std::os::unix::fs::MetadataExt;
        let data = scratch("warm-locks");
        let db = data.join("record.db");
        let other = data.join("transcripts.db");
        let writer = wal_db(&db);
        insert(&writer, 0, 100);
        let other_writer = wal_db(&other);
        insert(&other_writer, 0, 100);
        let held = |path: &Path, rows: i64, when: &str| {
            let (lock, seen) = probe_from_another_process(path, false);
            assert_eq!(lock, "rdlck", "{when}: {}: the hub's SHARED lock is held", path.display());
            assert_eq!(seen, Some(rows), "{when}: {}", path.display());
        };
        // (a) Before any snapshot.
        held(&db, 100, "at the start");
        held(&other, 100, "at the start");

        // (b) The first pass, then the second: pinned and patched.
        let (dir, files) = first_pass(&data, "0.2.0");
        assert_eq!(files, [db.clone(), other.clone()]);
        held(&db, 100, "after the first pass");
        held(&other, 100, "after the first pass");
        insert(&writer, 100, 150);
        let pins = pin_warm_snapshot(&dir, "0.2.0", &files).unwrap();
        assert_eq!(pins.pinned(), 2);
        held(&db, 150, "pinned");
        held(&other, 100, "pinned");
        drop(pins);
        held(&db, 150, "let go");

        // (c) The warm copy a second name of another live database before
        // the second pass: made again whole, neither database's
        // descriptor ever closed.
        let (dir, files) = first_pass(&data, "0.3.0");
        insert(&writer, 150, 200);
        let warm = dir.join("record.db");
        std::fs::remove_file(&warm).unwrap();
        std::fs::hard_link(&other, &warm).unwrap();
        assert_eq!(std::fs::symlink_metadata(&other).unwrap().nlink(), 2);
        let pins = pin_warm_snapshot(&dir, "0.3.0", &files).unwrap();
        assert_eq!(pins.pinned(), 2);
        let meta = std::fs::symlink_metadata(&warm).unwrap();
        assert!(meta.file_type().is_file() && meta.nlink() == 1, "a file of its own again");
        assert_ne!(meta.ino(), std::fs::symlink_metadata(&other).unwrap().ino());
        assert_eq!(std::fs::symlink_metadata(&other).unwrap().nlink(), 1, "its second name is gone");
        held(&db, 200, "made again from a second name");
        held(&other, 100, "made again from a second name of it");

        // (d) Called off, then written more: the log stays, and is never
        // taken by the other process's connection closing.
        drop(pins);
        insert(&writer, 200, 230);
        let log = PathBuf::from(format!("{}-wal", db.display()));
        assert!(wal_len(&db) > 0, "the log holds what was written");
        held(&db, 230, "called off and written more");
        assert!(log.exists(), "the other process never deleted the log");
        assert!(wal_len(&db) > 0, "nor checkpointed it away");
        held(&other, 100, "called off");
        let rows: i64 = writer.query_row("SELECT count(*) FROM t", [], |row| row.get(0)).unwrap();
        assert_eq!(rows, 230);

        // The probe tells a lock dropped: one descriptor of the database
        // opened and closed outside SQLite lets go of the hub's lock.
        drop(std::fs::File::open(&db).unwrap());
        assert_eq!(probe_from_another_process(&db, true).0, "unlck", "closing any descriptor drops the process's locks");

        drop(writer);
        drop(other_writer);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_log_is_empty_only_when_it_is_there_with_nothing_in_it() {
        let data = scratch("wal-empty");
        let log = data.join("record.db-wal");
        assert!(wal_is_empty(&log).is_err(), "a log gone is not an empty one");
        std::fs::write(&log, b"").unwrap();
        assert!(wal_is_empty(&log).unwrap());
        std::fs::write(&log, b"frames").unwrap();
        assert!(!wal_is_empty(&log).unwrap());
        // SQLite, pinned: the log truncated, never unlinked.
        let db = data.join("pinned.db");
        let writer = wal_db(&db);
        insert(&writer, 0, 50);
        let pin = pin_wal(&db, PIN_MOST).expect("pinned");
        let wal = PathBuf::from(format!("{}-wal", db.display()));
        assert!(wal.exists(), "the log is still there");
        assert!(wal_is_empty(&wal).unwrap());
        drop(pin);
        drop(writer);
        let _ = std::fs::remove_dir_all(&data);
    }

    /// A busy database is pinned all the same: past a read that holds its
    /// log for longer than a try or two wait, and between the writes of one
    /// that never stops. The largest database is pinned first.
    #[test]
    fn a_database_read_and_written_without_a_pause_is_still_pinned() {
        use std::sync::atomic::AtomicBool;
        let data = scratch("pin-busy");
        let db = data.join("record.db");
        let writer = wal_db(&db);
        insert(&writer, 0, 50);
        let stop = Arc::new(AtomicBool::new(false));
        // A read of the log under way, for 2 s.
        let reader = rusqlite::Connection::open(&db).unwrap();
        reader.execute_batch("BEGIN").unwrap();
        let _: i64 = reader.query_row("SELECT count(*) FROM t", [], |row| row.get(0)).unwrap();
        // Before the 2 s begin, so the pin is never timed short of them.
        let began = std::time::Instant::now();
        let reading = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(2));
            reader.execute_batch("COMMIT").unwrap();
        });
        let writing = std::thread::spawn({
            let stop = stop.clone();
            move || {
                writer.busy_timeout(Duration::from_secs(20)).unwrap();
                let mut id = 50;
                while !stop.load(Ordering::Relaxed) {
                    insert(&writer, id, id + 1);
                    id += 1;
                    std::thread::sleep(Duration::from_millis(2));
                }
                (writer, id)
            }
        });
        let pin = pin_wal(&db, PIN_MOST);
        assert!(began.elapsed() >= Duration::from_millis(1_500), "the read was in its way");
        let stamp = pill_watchdog::FileStamp::of(&db).unwrap();
        // Written on, into the log alone.
        std::thread::sleep(Duration::from_millis(200));
        stop.store(true, Ordering::Relaxed);
        reading.join().unwrap();
        let (writer, wrote) = writing.join().unwrap();
        let pin = pin.unwrap_or_else(|why| panic!("not pinned: {why}"));
        assert!(wal_len(&db) > 0, "{wrote} rows");
        assert_eq!(pill_watchdog::FileStamp::of(&db).unwrap(), stamp, "the database is held as it was pinned");
        drop((pin, writer));
        let _ = std::fs::remove_dir_all(&data);
        let of = |name: &str, len: u64| (PathBuf::from(name), len);
        assert_eq!(pin_order(&[of("keys.db", 30), of("record.db", 9_700), of("sessions.db", 110_000)]), ["sessions.db", "record.db", "keys.db"].map(PathBuf::from));
    }

    /// One whose log is never let go is given up on, in the time given, and
    /// why is said.
    #[test]
    fn a_database_never_let_go_is_given_up_on_in_time() {
        let data = scratch("pin-held");
        let db = data.join("record.db");
        let writer = wal_db(&db);
        insert(&writer, 0, 50);
        let reader = rusqlite::Connection::open(&db).unwrap();
        reader.execute_batch("BEGIN").unwrap();
        let _: i64 = reader.query_row("SELECT count(*) FROM t", [], |row| row.get(0)).unwrap();
        insert(&writer, 50, 60);
        let began = std::time::Instant::now();
        let why = pin_wal(&db, Duration::from_millis(600)).expect_err("held by the read");
        assert!(began.elapsed() < Duration::from_secs(5), "{:?}", began.elapsed());
        assert!(why.contains("in use"), "{why}");
        // Nothing of it is held after: a write goes through at once.
        insert(&writer, 60, 61);
        drop((reader, writer));
        let _ = std::fs::remove_dir_all(&data);
    }

    /// An error of the database's own, checkpointing its log or reading it,
    /// is said as it is and at once: never taken for a busy log and tried
    /// for as long as one, and nothing is left begun.
    #[cfg(unix)]
    #[test]
    fn a_database_sqlite_cannot_checkpoint_or_read_is_said_so_at_once() {
        use rusqlite::OpenFlags;
        use std::os::unix::fs::FileExt;
        let data = scratch("pin-broken");
        let refused = |conn: &rusqlite::Connection, db: &Path| {
            let began = std::time::Instant::now();
            let why = pin_wal_on(conn, Path::new(&format!("{}-wal", db.display())), PIN_MOST).unwrap_err();
            assert!(began.elapsed() < Duration::from_secs(5), "{:?}: {why}", began.elapsed());
            assert!(!why.contains("in use") && !why.contains("written to again"), "{why}");
            assert!(conn.is_autocommit(), "nothing is left begun: {why}");
            why
        };
        // A log to fold back into a file that cannot be written.
        let db = data.join("readonly.db");
        let writer = wal_db(&db);
        insert(&writer, 0, 20);
        let conn = rusqlite::Connection::open_with_flags(&db, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let why = refused(&conn, &db);
        assert!(why.contains("could not be checkpointed"), "{why}");
        drop((conn, writer));

        // Cut, then not readable: a page of its schema damaged on disk,
        // past what a checkpoint of the log writes.
        let db = data.join("damaged.db");
        let writer = wal_db(&db);
        let tables: String = (0..200).map(|n| format!("CREATE TABLE filler_{n} (id INTEGER PRIMARY KEY, body TEXT);")).collect();
        writer.execute_batch(&tables).unwrap();
        let (busy, _): (i64, i64) = writer.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| Ok((row.get(0)?, row.get(1)?))).unwrap();
        assert_eq!(busy, 0);
        // Its own schema read while it is whole.
        let conn = rusqlite::Connection::open(&db).unwrap();
        let _: i64 = conn.query_row("SELECT count(*) FROM sqlite_master", [], |row| row.get(0)).unwrap();
        insert(&writer, 0, 5);
        let file = std::fs::OpenOptions::new().read(true).write(true).open(&db).unwrap();
        let mut head = [0u8; 112];
        file.read_exact_at(&mut head, 0).unwrap();
        assert_eq!(head[100], 5, "the schema's first page points to others");
        let page_size = u64::from(u16::from_be_bytes([head[16], head[17]]));
        let last = u64::from(u32::from_be_bytes([head[108], head[109], head[110], head[111]]));
        file.write_all_at(&[0xff; 8], (last - 1) * page_size).unwrap();
        let why = refused(&conn, &db);
        assert!(why.contains("could not be read") && why.contains("malformed"), "{why}");
        drop((conn, writer, file));
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_warm_snapshot_let_go_deletes_its_folder_and_checkpoints_go_through_again() {
        let data = scratch("warm-dropped");
        let db = data.join("record.db");
        let writer = wal_db(&db);
        insert(&writer, 0, 50);
        let (dir, files) = first_pass(&data, "0.2.0");
        let pins = pin_warm_snapshot(&dir, "0.2.0", &files).unwrap();
        assert_eq!(pins.pinned(), 1);
        insert(&writer, 50, 80);
        // Called off, or a stop: let go.
        drop(pins);
        assert!(!dir.exists());
        let (busy, log): (i64, i64) = writer.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| Ok((row.get(0)?, row.get(1)?))).unwrap();
        assert_eq!((busy, log), (0, 0));
        assert_eq!(wal_len(&db), 0);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_database_not_in_wal_mode_is_copied_ahead_unpinned_and_patched_at_the_swap() {
        let data = scratch("warm-rollback-journal");
        let db = data.join("usage.db");
        {
            let conn = rusqlite::Connection::open(&db).unwrap();
            conn.execute_batch("PRAGMA journal_mode = DELETE; CREATE TABLE t (id INTEGER PRIMARY KEY, body BLOB);").unwrap();
            insert(&conn, 0, 100);
        }
        let (dir, files) = first_pass(&data, "0.2.0");
        let pins = pin_warm_snapshot(&dir, "0.2.0", &files).unwrap();
        assert_eq!(pins.pinned(), 0);
        let manifest: pill_watchdog::WarmManifest = serde_json::from_slice(&std::fs::read(dir.join("warm.json")).unwrap()).unwrap();
        assert!(!manifest.files["usage.db"].pinned);
        assert_eq!(manifest.files["usage.db"].stamp, None);
        {
            let conn = rusqlite::Connection::open(&db).unwrap();
            insert(&conn, 100, 130);
        }
        let made = pill_watchdog::snapshot_with(&data, "0.2.0", Some(&dir), false).unwrap();
        assert_eq!(made.method, "warm_delta");
        assert_eq!(std::fs::read(made.dir.join("usage.db")).unwrap(), std::fs::read(&db).unwrap());
        drop(pins);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_warm_snapshot_needs_room_for_itself_and_a_margin() {
        const GIB: u64 = 1 << 30;
        // Small databases: the margin is 1 GiB.
        assert!(warm_space_ok(Some(10 * GIB), 100));
        assert!(warm_space_ok(Some(100 + GIB), 100), "exactly enough");
        assert!(!warm_space_ok(Some(100 + GIB - 1), 100));
        // Big ones: 10% of them.
        assert!(warm_space_ok(Some(55 * GIB), 50 * GIB));
        assert!(!warm_space_ok(Some(54 * GIB), 50 * GIB));
        assert!(!warm_space_ok(None, 100), "unknown: none made");
        assert!(!warm_space_ok(Some(u64::MAX - 1), u64::MAX), "no overflow");
    }

    #[test]
    fn a_warm_snapshot_wants_the_room_the_watchdogs_prune_keeps_free() {
        const GIB: u64 = 1 << 30;
        assert_eq!(warm_room_wanted(161 * GIB), 322 * GIB);
        assert_eq!(warm_room_wanted(100), 100 + GIB, "small databases: the margin decides");
        assert_eq!(warm_room_wanted(u64::MAX), u64::MAX, "no overflow");
        for total in [0, 100, GIB, 50 * GIB] {
            assert!(warm_space_ok(Some(warm_room_wanted(total)), total), "{total}");
        }
    }

    /// Old backups in `backups`, the oldest first, and a disk they alone
    /// leave short of room: as if each held 1 GiB of 4.5.
    #[cfg(unix)]
    fn tight_disk(backups: &Path) -> ([&'static str; 4], impl Fn(&Path) -> Option<u64> + Send) {
        const GIB: u64 = 1 << 30;
        let names = ["pre-0.1.1", "pre-0.1.2", "pre-0.1.3", "pre-0.1.4"];
        for (n, name) in names.into_iter().enumerate() {
            std::fs::create_dir_all(backups.join(name)).unwrap();
            std::fs::write(backups.join(name).join("snapshot.json"), json!({ "files": [], "at": 1_790_000_000_000i64 + n as i64 }).to_string()).unwrap();
        }
        let backups = backups.to_path_buf();
        let free = move |_: &Path| {
            let held = std::fs::read_dir(&backups).unwrap().flatten().filter(|entry| entry.file_name().to_string_lossy().starts_with("pre-")).count() as u64;
            Some((9 * GIB / 2).saturating_sub(held * GIB))
        };
        (names, free)
    }

    /// A disk short of room by old backups alone: the oldest make way before
    /// the warm snapshot is given up, and it is made whole. What a rollback
    /// still needs never goes for it, nor anything while one may come.
    #[cfg(unix)]
    #[test]
    fn old_backups_make_way_for_a_warm_snapshot_that_would_not_fit() {
        let data = scratch("warm-room");
        let conn = wal_db(&data.join("record.db"));
        insert(&conn, 0, 50);
        let backups = data.join("backups");
        let had = |names: &[&str]| -> Vec<bool> { names.iter().map(|name| backups.join(name).exists()).collect() };
        let (names, free) = tight_disk(&backups);
        let room = |data: &Path, want: u64| pill_watchdog::make_room_for_warm_with(data, want, &free, &|| false, pill_watchdog::PRUNE_WAIT);
        let total: u64 = warm_candidates(&data, 0).iter().map(|(_, len)| len).sum();
        assert!(!warm_space_ok(free(&backups), total), "the premise: no room as it is");

        // An update not through yet: nothing goes, and no warm snapshot.
        let upgrade = data.join("upgrade");
        std::fs::create_dir_all(&upgrade).unwrap();
        std::fs::write(upgrade.join("pending.json"), "{}").unwrap();
        assert!(plan_warm(&data, "0.2.0", 0, &free, &|| false, &room).is_none());
        assert_eq!(had(&names), [true; 4]);
        std::fs::remove_file(upgrade.join("pending.json")).unwrap();

        // The oldest is one a rollback still needs: the next goes, no more.
        std::fs::write(upgrade.join("last.json"), json!({ "result": "rolled_back", "snapshots": [backups.join("pre-0.1.1")] }).to_string()).unwrap();
        let (dir, files) = plan_warm(&data, "0.2.0", 0, &free, &|| false, &room).expect("room was made");
        assert_eq!(had(&names), [true, false, true, true]);
        assert!(free(&backups).unwrap() >= warm_room_wanted(total), "with room to spare");
        assert_eq!(dir, pill_watchdog::warm_dir(&data, "0.2.0"));
        let done = std::sync::atomic::AtomicU64::new(0);
        let files: Vec<PathBuf> = files.into_iter().map(|(path, _)| path).collect();
        for src in &files {
            warm_copy(src, &dir.join(src.file_name().unwrap()), &done).unwrap();
        }
        let pins = pin_warm_snapshot(&dir, "0.2.0", &files).unwrap();
        assert!(dir.join("warm.json").exists(), "made whole");
        drop(pins);

        // With room enough, none goes.
        plan_warm(&data, "0.3.0", 0, &free, &|| false, &|_, _| panic!("there is room")).expect("there is room");
        assert_eq!(had(&names), [true, false, true, true]);
        drop(conn);
        let _ = std::fs::remove_dir_all(&data);
    }

    /// A hub whose own update is under way: its rollout, in the record and in
    /// its book, last heard of at 0.
    async fn hub_updating(name: &str) -> (PathBuf, Arc<Fleet>, Record, pill_proto::MemberId, FleetRollout, crate::transcripts::Transcripts) {
        use crate::nodes::door_tests::{scratch, with_a_node};
        let dir = scratch(name);
        let (record, owner, _node, transcripts) = with_a_node(&dir).await;
        let data = dir.join("fleet");
        std::fs::create_dir_all(&data).unwrap();
        let fleet = Fleet::new(&data, FROM);
        let _ = fleet.record.set(record.clone());
        let start = Command::FleetUpdateStart(pill_proto::fleet::FleetUpdateStart { version: Some(TO.into()), include_hub: true });
        record.apply(pill_proto::Envelope::new("start", Actor::Member { member: owner.clone() }, start)).await.unwrap();
        let rollout = row(&record).await.fleet.unwrap();
        *fleet.lock() = Book {
            target: TO.into(),
            started_at: rollout.started_at,
            hub: HubEntry { state: NodeUpdateState::Staging, code: None, at: 0, halted: false, progress: None, detail: None },
            ..Book::default()
        };
        (dir, fleet, record, owner, rollout, transcripts)
    }

    async fn call_off(record: &Record, owner: &pill_proto::MemberId) {
        let cancel = Command::FleetUpdateCancel(pill_proto::command::NoArgs::default());
        record.apply(pill_proto::Envelope::new("call-off", Actor::Member { member: owner.clone() }, cancel)).await.unwrap();
    }

    /// An update called off before its warm snapshot is planned: no old
    /// backup makes way for it, though one would for the same update still
    /// under way.
    #[cfg(unix)]
    #[tokio::test]
    async fn an_update_called_off_deletes_no_backup_for_its_warm_snapshot() {
        for off in [true, false] {
            let (dir, fleet, record, owner, rollout, _transcripts) = hub_updating(&format!("warm-called-off-{off}")).await;
            let data = fleet.data.clone();
            let conn = wal_db(&data.join("record.db"));
            insert(&conn, 0, 50);
            let backups = data.join("backups");
            let (names, free) = tight_disk(&backups);
            if off {
                call_off(&record, &owner).await;
            }
            let planned = fleet
                .ahead_of_swap(&rollout, Duration::from_secs(5), move |called_off| {
                    plan_warm(&data, TO, 0, &free, called_off, &|data, want| pill_watchdog::make_room_for_warm_with(data, want, &free, called_off, pill_watchdog::PRUNE_WAIT))
                })
                .await;
            let left = names.iter().filter(|name| backups.join(name).exists()).count();
            assert_eq!((planned.is_some(), left == names.len()), (!off, off), "{left} of {} left", names.len());
            drop((conn, record));
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// While the hub waits to plan its warm snapshot, its part's deadline is
    /// put off, and a word that the update was called off reaches the wait.
    #[tokio::test]
    async fn the_hubs_part_is_kept_alive_while_it_waits_and_told_when_called_off() {
        let (dir, fleet, record, owner, rollout, _transcripts) = hub_updating("warm-waits").await;
        let (heard, mut hears) = tokio::sync::mpsc::unbounded_channel();
        let waiting = {
            let (fleet, rollout) = (fleet.clone(), rollout.clone());
            tokio::spawn(async move {
                fleet
                    .ahead_of_swap(&rollout, Duration::from_millis(10), move |called_off| {
                        heard.send(()).unwrap();
                        let deadline = std::time::Instant::now() + Duration::from_secs(30);
                        while !called_off() && std::time::Instant::now() < deadline {
                            std::thread::sleep(Duration::from_millis(5));
                        }
                        Some(called_off())
                    })
                    .await
            })
        };
        hears.recv().await.expect("under way");
        assert_eq!(fleet.lock().hub.progress, Some(UpdateProgress::at(UpdateStage::Verifying)));
        for _ in 0..2 {
            // Each time as if it was last heard of long ago.
            fleet.lock().hub.at = 0;
            let deadline = std::time::Instant::now() + Duration::from_secs(10);
            while fleet.lock().hub.at == 0 {
                assert!(std::time::Instant::now() < deadline, "its deadline is not put off");
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        }
        call_off(&record, &owner).await;
        assert_eq!(waiting.await.unwrap(), Some(true), "told that it was called off");
        drop(record);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_warm_copy_keeps_the_databases_permissions_and_never_writes_over_a_file() {
        use std::os::unix::fs::PermissionsExt;
        let data = scratch("warm-copy-mode");
        let keys = data.join("keys.db");
        std::fs::write(&keys, b"secret").unwrap();
        std::fs::set_permissions(&keys, std::fs::Permissions::from_mode(0o600)).unwrap();
        let done = std::sync::atomic::AtomicU64::new(0);
        let dst = data.join("copy.db");
        warm_copy(&keys, &dst, &done).unwrap();
        assert_eq!(std::fs::metadata(&dst).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(std::fs::read(&dst).unwrap(), b"secret");
        let err = warm_copy(&keys, &dst, &done).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::AlreadyExists);
        // Nor through a link.
        let link = data.join("link.db");
        std::os::unix::fs::symlink(data.join("elsewhere.db"), &link).unwrap();
        assert!(warm_copy(&keys, &link, &done).is_err());
        assert!(!data.join("elsewhere.db").exists());
        let _ = std::fs::remove_dir_all(&data);
    }

    #[cfg(unix)]
    #[test]
    fn only_big_enough_databases_are_copied_ahead() {
        let data = scratch("warm-candidates");
        std::fs::write(data.join("record.db"), vec![0u8; 3000]).unwrap();
        std::fs::write(data.join("usage.db"), vec![0u8; 10]).unwrap();
        std::fs::write(data.join("keys.db"), vec![0u8; 5000]).unwrap();
        std::fs::write(data.join("record.db-wal"), vec![0u8; 5000]).unwrap();
        std::fs::write(data.join("hub.key"), vec![0u8; 5000]).unwrap();
        std::os::unix::fs::symlink(data.join("record.db"), data.join("linked.db")).unwrap();
        let found: Vec<String> = warm_candidates(&data, 1000).into_iter().map(|(p, _)| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(found, ["record.db"]);
        assert_eq!(warm_candidates(&data, 0).len(), 2);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_hub_starting_deletes_a_warm_snapshot_left_behind() {
        let data = scratch("warm-left");
        let left = pill_watchdog::warm_dir(&data, "0.2.0");
        std::fs::create_dir_all(&left).unwrap();
        std::fs::write(left.join("record.db"), "a copy no swap took").unwrap();
        let fleet = Fleet::new(&data, "0.1.0");
        fleet.settle_hub();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        // All but the lock its sweep held, which stays.
        while std::fs::read_dir(data.join("backups")).unwrap().flatten().any(|entry| entry.file_name() != pill_watchdog::PRUNE_LOCK) {
            assert!(std::time::Instant::now() < deadline, "the warm snapshot is still there");
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(fleet.take_warm_pins().is_none());
        let _ = std::fs::remove_dir_all(&data);
    }

    /// The sweep of a hub starting waits for another process's prune: a warm
    /// snapshot begun meanwhile is not one left behind, whatever the clock
    /// says of when it was made.
    #[test]
    fn a_hub_starting_leaves_a_warm_snapshot_begun_after_it() {
        let data = scratch("warm-left-later");
        let (left, begun) = (pill_watchdog::warm_dir(&data, "0.2.0"), pill_watchdog::warm_dir(&data, "0.3.0"));
        std::fs::create_dir_all(&left).unwrap();
        // A lock is per open file: this one is as another process's.
        let another = std::fs::File::create(data.join("backups").join(pill_watchdog::PRUNE_LOCK)).unwrap();
        another.lock().unwrap();
        Fleet::new(&data, "0.1.0").settle_hub();
        std::fs::create_dir_all(&begun).unwrap();
        another.unlock().unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while left.exists() {
            assert!(std::time::Instant::now() < deadline, "the one left behind is still there");
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(begun.exists(), "the one begun after");
        let _ = std::fs::remove_dir_all(&data);
    }
}
