//! A node's update of itself: fetched from the hub's relay, checked with
//! the node's own pinned release root and SHA-256, staged beside its
//! executable, swapped, and the node started again on it, rolled back by
//! itself when the new binary does not reach the hub.
//!
//! The steps, and what is on disk after each (`pill/docs/shim.md` has the
//! whole state machine):
//!
//! 1. **staging**: the order is refused before a byte is fetched when it
//!    names a version older than the one running (whatever the hub says of
//!    a downgrade) and skipped as `current` when it names the one running.
//!    The manifest is checked against `<data>/release-trust.json`
//!    (signature by the release root, expiry, sequence, no downgrade), and
//!    must be of the node's own channel ([`release_channel`], never the
//!    manifest's say) and take this node (`min_node_version`, its protocol
//!    range), and a `stable` release's provenance must say this repository's
//!    release workflow built the file ([`pill_release::slsa`]); the tarball
//!    is fetched from the relay, bounded by the manifest's size, and its
//!    SHA-256 and size checked before it is unpacked; it is unpacked into `.pill-staging-<version>-<pid>/` beside
//!    the executable (same file system, so the swap is a rename), refusing
//!    any path outside its top folder and any link; the staged `pill-node
//!    --version` must say the target version. Any failure here reports
//!    `failed` and leaves nothing behind; the trust state is never written
//!    while staging.
//! 2. **draining**: the node waits for its running turns, jobs and
//!    integration calls to end, up to a bound ([`drain_bound`]); turns
//!    still running then are cut by the node's ordinary stop and resumed
//!    by the hub's orders as after any restart. New integration calls are
//!    taken until no turn or job is left, then refused
//!    ([`integration_refusal`]), but for reads of a large output an ended
//!    call left here, waited for too ([`swap_refusal`]).
//! 3. **swapping**: once the update commits to its swap, the manifest is
//!    taken into the trust state (a failure to save it reports `failed`
//!    and swaps nothing), so an update called off before then never raises
//!    the floor a later manifest is checked against. Then
//!    `<data>/update-pending.json` is written and synced
//!    first, saying what is about to be swapped and which file each new one
//!    is. Then each staged file of the node's runtime ([`swappable`]:
//!    `pill-node`, `pill-shim`, `pill-printenv`, `pill`, the Isolated VM's helpers and
//!    notices, libkrun in `lib/`, Cua Driver in `../share/pill/cua/`; never
//!    the hub's) is renamed into place ([`runtime_target`]), the old one
//!    kept as `<name>.prev`; one that was not there yet is added (the CLI
//!    only where it is already), and a rollback removes it. The node stops
//!    as it does for a signal, lets go of its shims without stopping them,
//!    and `exec`s the new binary in its own
//!    process, with the arguments and the key it was started with. Beside
//!    it a guard (the old binary, `pill-node.prev update-guard`) watches
//!    the process.
//! 4. **trial**: the new binary counts its boots in the pending file. When
//!    the hub welcomes it, `update-outcome.json` says `done` and the pending
//!    file goes. When it starts more than [`MAX_BOOTS`] times without that,
//!    or is not welcomed within [`boot_deadline`], or dies with nobody to
//!    start it again (the guard), every `.prev` is put back and every file
//!    the swap added is removed, the outcome
//!    says `rolled_back`, and the old binary is started again. A file found
//!    in place of one the swap put there (a reinstall by hand) is never
//!    undone: the pending update is dropped instead.
//!
//! Until the swap begins, the hub may call the update off
//! (`HubFrame::UpdateCancel`, [`cancel`]): staging stops where it is and
//! its folder goes, a drain stops at once with the running turns left as
//! they are, and the node says `current` under the order's id. Nothing is
//! swapped, nothing restarts, and the trust state is as it was. The update
//! commits to its swap under the same lock a cancel takes
//! ([`Cancel::commit`]), so a cancel that comes as the drain ends either
//! stops it or is passed over; one that comes once the swap has begun, or
//! names another order, is passed over, said nothing of. A node with no
//! update under way says `current` under the id it was given
//! ([`cancel_reply`]): its own word of the abort may have been lost.
//!
//! Each state goes to the hub as it is reached, and a long one again every
//! [`PROGRESS_EVERY`]. The outcome goes to the hub in the next hello
//! ([`take_outcome`]) and is removed only once that hello is welcomed
//! ([`welcomed`]).
//!
//! A node a sandbox provider started (`PILL_SANDBOX_PROVIDER`) never
//! updates in place: it says no `self_update` capability and answers an
//! order `skipped`.
//!
//! A node launchd runs as a job's own process on macOS (a LaunchAgent)
//! never `exec`s in place ([`RestartStrategy`]): there an `exec` keeps the
//! process's responsible binary, the one TCC asks about for everything the
//! node and its children touch, the file it started as, which the swap has
//! just renamed `<exe>.prev`, with none of the grants (Full Disk Access,
//! removable volumes) given to `<exe>`. It exits instead, and launchd starts
//! the job again from its path, a new process of the new binary. Its guard
//! takes that exit as meant, and rolls back on the deadline alone, leaving
//! the start to launchd. Every restart after a rollback goes the same way.
//!
//! A node that runs as `PillNode.app/Contents/MacOS/pill-node` (the macOS
//! host app, `pill/packaging/macos-node`) is updated whole: the app's
//! signature seals every file in it, and macOS ties its permissions to that
//! signature, so nothing inside it is ever renamed one program at a time.
//! The release's `PillNode.app/` is unpacked whole beside the app (links
//! kept inside it, nothing that leaves it), its signature checked on macOS
//! (`codesign --verify --strict --deep`, and when the running app is signed
//! by a team, against the running app's designated requirement, so no
//! update loses what macOS granted it), then its `pill-node --version`. An
//! app reached through a link is refused before anything is fetched. The
//! swap renames the app to `PillNode.app.prev` and the staged
//! one to `PillNode.app`; the guard is the old app's own program, a
//! rollback renames `PillNode.app.prev` back (unless the app was reinstalled
//! by hand since), and a welcome removes `PillNode.app.prev` (moved aside
//! under the update lock, removed outside it). Any other app
//! (`Pill.app`, which the desktop app's own updater keeps) is never updated
//! here.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::future::Future;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use pill_proto::fleet::{CAP_SELF_UPDATE, CAP_SHIM, DEFAULT_CHANNEL, DownloadThrottle, FailureCode, NodeUpdateState, UpdateOrder, UpdateOutcome, UpdateProgress, UpdateReport, UpdateStage};
use pill_proto::wire::{NodeFrame, OsPermissionAlert, WIRE_MIN_VERSION, WIRE_VERSION};
use pill_release::slsa::{self, Verdict};
use pill_release::{Artifact, Check, Manifest, TrustState, Version};
use serde::{Deserialize, Serialize};

use crate::node::{Node, now_ms};

/// The trust state's file in the data folder (`pill_release::trust::TRUST_FILE`).
pub use pill_release::trust::TRUST_FILE;
pub const PENDING_FILE: &str = "update-pending.json";
pub const OUTCOME_FILE: &str = "update-outcome.json";
const LOCK_FILE: &str = "update.lock";
/// The guard's log, in the node's folder.
pub const GUARD_LOG: &str = "update-guard.log";
/// Set on a start that re-executes a rolled-back binary's replacement, so
/// it is done at most once.
const REEXEC_VAR: &str = "PILL_UPDATE_REEXEC";
/// [`REEXEC_VAR`] for a start launchd makes, which no variable reaches:
/// the version that is to run once more without going back, in the data
/// folder, taken by the next start.
pub const REEXEC_FILE: &str = "update-reexec";
/// How a macOS node starts again on another binary, whatever is found of
/// launchd: `exec` (in place) or `exit` (for launchd to start it).
pub const RESTART_VAR: &str = "PILL_UPDATE_RESTART";
/// How long after the old node's exit a launchd guard waits for launchd to
/// start the job before it asks for it (more than launchd's 10 s throttle).
#[cfg(unix)]
const KICK_AFTER: Duration = Duration::from_secs(15);
/// The exit code of a node that exits for launchd with no guard to ask
/// launchd for the start (after a rollback, for a re-execution, or after a
/// swap whose guard did not start or knows no launchd label)
/// (`EX_TEMPFAIL`): not 0, so a job kept alive only after a failure
/// (`KeepAlive` `SuccessfulExit` false) is started again as surely as one
/// kept alive always.
pub const SUPERVISOR_ROLLBACK_EXIT: i32 = 75;
/// How long `launchctl print` may take before launchd is taken to say
/// nothing (and the node `exec`s in place).
pub const LAUNCHCTL_PRINT_WAIT: Duration = Duration::from_secs(2);
/// How long `launchctl kickstart` may take: `-k` waits for the job's
/// process to stop.
#[cfg(unix)]
const LAUNCHCTL_KICK_WAIT: Duration = Duration::from_secs(30);
/// The starts a new binary gets to reach the hub.
pub const MAX_BOOTS: u32 = 2;
/// The node's own macOS app, the only one updated here, whole.
pub const NODE_APP: &str = "PillNode.app";
/// The node's program inside it.
pub const NODE_APP_EXE: &str = "Contents/MacOS/pill-node";
/// What checks a staged app's signature on macOS.
const CODESIGN: &str = "/usr/bin/codesign";
/// How long that check may take (`--deep` reads every file).
const CODESIGN_WAIT: Duration = Duration::from_secs(120);
/// How long after the guard's own deadline it waits for the node's.
#[cfg(unix)]
const GUARD_GRACE: Duration = Duration::from_secs(15);
const SELF_CHECK_WAIT: Duration = Duration::from_secs(15);
const CONNECT_WAIT: Duration = Duration::from_secs(10);
const FETCH_WAIT: Duration = Duration::from_secs(15 * 60);
const STALL_WAIT: Duration = Duration::from_secs(60);
/// The most an unpacked release may hold.
const UNPACKED_MOST: u64 = 2 << 30;
/// The most entries its archive may hold, as the hub's own
/// (`crates/hub/src/release_unpack.rs`): each costs a look, if not a file.
const ENTRIES_MOST: usize = 100_000;
/// How often a long step (the fetch, the drain) says its state again, so
/// the hub knows the node is still at it.
pub const PROGRESS_EVERY: Duration = Duration::from_secs(30);

/// The node's runtime, the files a node's update may install, by their path
/// in the release (under its top folder), each with its mode: the node's
/// own binary, its shim's, its integrations' helpers' and the CLI's; the
/// Isolated VM's helpers
/// (`pill-vm-krun`, `pill-vm-darwin`, `pill-vm-net`) and their notices;
/// libkrun in `lib/` (where `pill-vm-krun`'s rpath finds it,
/// `@executable_path/lib` or `$ORIGIN/lib`); and Cua Driver in `cua/`, which
/// goes to `../share/pill/cua/` from the executable ([`runtime_target`],
/// where `cua::discover` and `install.sh` have it), never beside it. Never
/// `pill-hub`, `pill-watchdog`, `pill-gateway`, a channel's plugin or a
/// sandbox provider's program (`pill-sandbox-boat`, `pill-sandbox-modal`, ...),
/// which may share the folder: they go with the hub.
/// An executable's `.exe` form is taken too.
const RUNTIME: &[(&str, u32)] = &[
    ("pill-node", 0o755),
    ("pill-shim", 0o755),
    // Zoho Cliq's, Dropbox Sign's and QuickBooks Online's REST helpers, run by
    // the node for their integrations (`integrations::BUILT_IN_HELPERS`):
    // found beside the node.
    ("pill-zoho-cliq", 0o755),
    ("pill-dropbox-sign", 0o755),
    ("pill-quickbooks", 0o755),
    // What an integration's config runs to read its secret
    // (`integrations::pill_printenv_bin`), found beside the node.
    ("pill-printenv", 0o755),
    ("pill", 0o755),
    ("pill-vm-krun", 0o755),
    ("pill-vm-darwin", 0o755),
    ("pill-vm-net", 0o755),
    ("LICENSES-pill-vm-net.txt", 0o644),
    ("lib/libkrun.1.dylib", 0o755),
    ("lib/libkrun.so.1", 0o755),
    // Windows' libkrun and its firmware: beside `pill-vm-krun.exe`, where
    // Windows looks for a program's DLLs.
    ("krun.dll", 0o755),
    ("libkrunfw.dll", 0o755),
    ("lib/LICENSE-libkrun", 0o644),
    ("lib/NOTICE-libkrun", 0o644),
    ("cua/cua-driver", 0o755),
    // Beside a cua-driver before 0.87.0 alone, whose releases carry it: taken
    // when an older release is installed over a newer (Beta left for Stable).
    // A release without it leaves the one here, for a rollback to its driver.
    ("cua/cua-cursor-theme", 0o755),
    ("cua/LICENSE-cua-driver", 0o644),
    ("cua/THIRD_PARTY_NOTICES-cua-driver.md", 0o644),
];

/// Of [`RUNTIME`], what is replaced only where it is beside the node
/// already: the CLI, which a node installed without it (a hub's machine that
/// keeps its own) is not given. Everything else is put in place whether it
/// was there or not, so a release that brings a new helper brings it to
/// every node.
const ONLY_WHERE_PRESENT: &[&str] = &["pill"];

/// The mode the runtime's file `name` (a path in the release) is installed
/// with, if a node's update installs it at all.
pub fn runtime_mode(name: &str) -> Option<u32> {
    if let Some((_, mode)) = RUNTIME.iter().find(|(path, _)| *path == name) {
        return Some(*mode);
    }
    let bare = name.strip_suffix(".exe")?;
    RUNTIME.iter().find(|(path, mode)| *path == bare && *mode == 0o755).map(|(_, mode)| *mode)
}

/// A node's update may install the release's file `name` ([`RUNTIME`]).
pub fn swappable(name: &str) -> bool {
    runtime_mode(name).is_some()
}

/// `name` is replaced only where it is already ([`ONLY_WHERE_PRESENT`]).
fn only_where_present(name: &str) -> bool {
    ONLY_WHERE_PRESENT.contains(&name.strip_suffix(".exe").unwrap_or(name))
}

/// Where the runtime's file `name` goes for a node whose executable is in
/// `dir`: `cua/<file>` in `<dir>/../share/pill/cua/`, anything else
/// (`lib/<file>` too) under `dir`.
pub fn runtime_target(dir: &Path, name: &str) -> PathBuf {
    match name.split_once('/') {
        Some(("cua", file)) => dir.parent().map(|up| up.join("share/pill/cua")).unwrap_or_else(|| dir.join("../share/pill/cua")).join(file),
        _ => dir.join(name),
    }
}

/// The old file kept beside `target` until the new one is welcomed.
fn prev_of(target: &Path) -> PathBuf {
    let mut name = target.file_name().map(OsString::from).unwrap_or_default();
    name.push(".prev");
    target.with_file_name(name)
}

/// The new file, brought beside `target` before the swap so the swap is a
/// rename within one folder: `.<file>.pill-new`.
fn incoming_of(target: &Path) -> PathBuf {
    let mut name = OsString::from(".");
    name.push(target.file_name().unwrap_or_default());
    name.push(".pill-new");
    target.with_file_name(name)
}

/// The release channel this node takes releases from: its own setting
/// (`PILL_RELEASE_CHANNEL`), `stable` unless said. A manifest of another
/// channel is refused, whatever the hub that relayed it follows.
pub fn release_channel() -> String {
    std::env::var("PILL_RELEASE_CHANNEL").ok().map(|c| c.trim().to_owned()).filter(|c| !c.is_empty()).unwrap_or_else(|| DEFAULT_CHANNEL.to_owned())
}

/// The version this binary is: the one `PILL_BUILD_VERSION` stamped it
/// with (a Redpill build's `0.1.1-redpill.1`), else the crate's own.
pub fn version() -> &'static str {
    env!("PILL_STAMPED_VERSION")
}

/// How long a new binary has to be welcomed by the hub
/// (`PILL_UPDATE_BOOT_MS`, 90 s unless said).
pub fn boot_deadline() -> Duration {
    millis_var("PILL_UPDATE_BOOT_MS").unwrap_or(Duration::from_secs(90))
}

/// How long the node waits for running turns before it swaps
/// (`PILL_UPDATE_DRAIN_MS`, 10 minutes unless said).
pub fn drain_bound() -> Duration {
    millis_var("PILL_UPDATE_DRAIN_MS").unwrap_or(Duration::from_secs(600))
}

fn millis_var(name: &str) -> Option<Duration> {
    std::env::var(name).ok()?.trim().parse().ok().map(Duration::from_millis)
}

/// A node a sandbox provider started.
pub fn sandboxed() -> bool {
    std::env::var("PILL_SANDBOX_PROVIDER").is_ok_and(|p| !p.trim().is_empty())
}

/// What this node can do for an update, said in its hello, with the
/// release channel it takes updates from (`release_channel:<channel>`), so
/// the hub never orders it a release of another channel.
pub fn capabilities() -> Vec<String> {
    capabilities_on(&release_channel(), sandboxed(), crate::shims::shim_bin().is_some())
}

/// [`capabilities_for`], naming `channel` too.
pub fn capabilities_on(channel: &str, sandbox: bool, shim: bool) -> Vec<String> {
    let mut caps = capabilities_for(sandbox, shim);
    caps.push(pill_proto::fleet::release_channel_capability(channel));
    caps
}

pub fn capabilities_for(sandbox: bool, shim: bool) -> Vec<String> {
    let mut caps = Vec::new();
    // Said only where a new binary can be started in this one's place
    // (none on Windows until its lifecycle seam lands).
    if !sandbox && pill_platform::lifecycle::capability().is_available() {
        caps.push(CAP_SELF_UPDATE.to_owned());
    }
    if shim {
        caps.push(CAP_SHIM.to_owned());
    }
    caps
}

// ---------------------------------------------------------------------------
// What the node was started with
// ---------------------------------------------------------------------------

/// The node's arguments and the variables that carried its key, as they
/// were before `main` took the key out of the environment: a restart on a
/// new binary needs them again.
#[derive(Clone, Debug, Default)]
pub struct Start {
    pub argv: Vec<OsString>,
    pub secrets: Vec<(OsString, OsString)>,
    /// This start is the one re-execution after a rollback.
    pub reexec: bool,
}

static START: OnceLock<Start> = OnceLock::new();

/// Called first thing in `main`, before the key is forgotten.
pub fn remember_start() {
    let mut argv: Vec<OsString> = std::env::args_os().collect();
    // A node that joined has its key in its folder now: it starts again as
    // a plain run (the token was read from standard input once).
    if argv.get(1).is_some_and(|a| a == "join") {
        argv.truncate(1);
        argv.push("run".into());
    }
    let secrets = ["PILL_NODE_KEY", "PILL_NODE_KEY_FILE", crate::integrations::TELEGRAM_APP_VARS[0], crate::integrations::TELEGRAM_APP_VARS[1]].iter().filter_map(|name| std::env::var_os(name).map(|v| (OsString::from(name), v))).collect();
    let reexec = std::env::var_os(REEXEC_VAR).is_some();
    if reexec {
        // SAFETY: called first thing in `main`, before any other thread exists.
        unsafe { std::env::remove_var(REEXEC_VAR) };
    }
    let _ = START.set(Start { argv, secrets, reexec });
}

fn start() -> Start {
    START.get().cloned().unwrap_or_else(|| Start { argv: std::env::args_os().collect(), ..Start::default() })
}

// ---------------------------------------------------------------------------
// Where an update happens
// ---------------------------------------------------------------------------

/// Everything an update reads of the node.
#[derive(Clone, Debug)]
pub struct Ctx {
    pub data: PathBuf,
    /// The running executable, by the path it was started from.
    pub exe: PathBuf,
    pub version: String,
    /// The channel the node takes releases from ([`release_channel`]).
    pub channel: String,
    /// The hub's address, `ws://`, `wss://` or `unix:`.
    pub hub: String,
    pub node: String,
    pub key: String,
    pub sandbox: bool,
    pub argv: Vec<OsString>,
    pub secrets: Vec<(OsString, OsString)>,
    /// How the node starts again once swapped ([`restart_strategy`]).
    pub restart: RestartStrategy,
    /// The program that checks a staged `PillNode.app`'s signature
    /// (`<it> --verify --strict --deep <app>`, [`check_app_signature`]):
    /// `/usr/bin/codesign` on macOS, where it is never skipped (none given
    /// is that one); none elsewhere, where none is checked unless a test
    /// gives a stand-in.
    pub codesign: Option<PathBuf>,
    /// What a `stable` release whose provenance does not check comes to
    /// ([`pill_release::slsa`]).
    pub slsa: slsa::Mode,
}

impl Ctx {
    pub fn of(node: &Node) -> Ctx {
        let start = start();
        Ctx {
            data: node.shared.config.data.clone(),
            exe: std::env::current_exe().unwrap_or_else(|_| PathBuf::from("pill-node")),
            version: version().to_owned(),
            channel: release_channel(),
            hub: node.shared.config.hub.clone(),
            node: node.shared.node.as_str().to_owned(),
            key: node.shared.config.key.clone(),
            sandbox: sandboxed(),
            argv: start.argv,
            secrets: start.secrets,
            restart: restart_strategy(),
            codesign: cfg!(target_os = "macos").then(|| PathBuf::from(CODESIGN)),
            slsa: slsa::mode(),
        }
    }
}

// ---------------------------------------------------------------------------
// How the node starts again
// ---------------------------------------------------------------------------

/// How the node starts again on another binary (the new one after a swap,
/// the old one after a rollback).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RestartStrategy {
    /// `exec` it in this same process, with the arguments and key the node
    /// was started with: Linux, a node started by hand, a node its hub
    /// manages (`--exit-with-parent`, whose lifeline must carry over).
    ExecInPlace,
    /// Exit cleanly and let launchd start the job again from its path, in a
    /// new process: a macOS node that is a launchd job's own process. An
    /// `exec` in place would keep its responsible binary (TCC's) the file it
    /// started as: after a swap, `<exe>.prev`. `label` is the job's, when
    /// known (`XPC_SERVICE_NAME`).
    ExitForSupervisor { label: Option<String> },
}

impl RestartStrategy {
    pub fn exits(&self) -> bool {
        matches!(self, RestartStrategy::ExitForSupervisor { .. })
    }
}

/// What [`restart_strategy_for`] decides by: read of this process by
/// [`restart_strategy`], given whole in tests.
#[derive(Clone, Debug, Default)]
pub struct Launch {
    pub macos: bool,
    /// `XPC_SERVICE_NAME`: launchd sets it to the label of a job it starts,
    /// Terminal to `0`. Every child inherits it, so alone it says nothing.
    pub xpc_service: Option<String>,
    pub parent_pid: i32,
    pub own_pid: u32,
    /// The process launchd says the job `xpc_service` runs as
    /// (`launchctl print`), when it says.
    pub job_pid: Option<u32>,
    /// The arguments the node was started with.
    pub argv: Vec<OsString>,
    pub sandbox: bool,
    /// [`RESTART_VAR`].
    pub forced: Option<String>,
}

impl Launch {
    /// The launchd job's label `XPC_SERVICE_NAME` names, if any.
    fn label(&self) -> Option<String> {
        self.xpc_service.as_deref().map(str::trim).filter(|label| !label.is_empty() && *label != "0").map(str::to_owned)
    }
}

/// Exit for launchd only on macOS, for a node that is the very process of
/// the launchd job `XPC_SERVICE_NAME` names (launchd its parent, and launchd
/// says so); never for a node its hub manages, a sandbox's, or elsewhere.
/// [`RESTART_VAR`] decides on macOS when set.
pub fn restart_strategy_for(launch: &Launch) -> RestartStrategy {
    let managed = launch.argv.iter().any(|arg| arg == crate::lifeline::FLAG);
    if !launch.macos || launch.sandbox || managed {
        return RestartStrategy::ExecInPlace;
    }
    // The label is the job's own only when launchd runs this process as
    // it: an inherited one names another node's job, which no guard of
    // this one may `kickstart -k`.
    let own = launch.parent_pid == 1 && launch.job_pid == Some(launch.own_pid);
    let label = launch.label().filter(|_| own);
    match launch.forced.as_deref().map(str::trim) {
        Some("exec") => return RestartStrategy::ExecInPlace,
        Some("exit") => return RestartStrategy::ExitForSupervisor { label },
        _ => {}
    }
    match label {
        Some(label) => RestartStrategy::ExitForSupervisor { label: Some(label) },
        None => RestartStrategy::ExecInPlace,
    }
}

/// Ask launchd (by `launchctl`, waiting at most `wait`) what process the
/// job `launch` names runs as, where its answer could change anything,
/// and decide. The words are a warning for the node's log when this looks
/// like a launchd job's own process that launchd did not confirm: it
/// `exec`s in place then, and its new binary's children are not TCC's own.
pub fn resolve_restart(mut launch: Launch, launchctl: &Path, wait: Duration) -> (RestartStrategy, Option<String>) {
    let mut unconfirmed = None;
    if launch.macos && launch.parent_pid == 1 && let Some(label) = launch.label() {
        // launchd's answer is the only say on the job's process.
        launch.job_pid = None;
        match launchd_job_pid_of(launchctl, &label, wait) {
            Ok(Some(pid)) if pid == launch.own_pid => launch.job_pid = Some(pid),
            Ok(Some(pid)) => {
                launch.job_pid = Some(pid);
                unconfirmed = Some(format!("launchd runs the job {label} as process {pid}, not this one ({})", launch.own_pid));
            }
            Ok(None) => unconfirmed = Some(format!("launchd names no running process for the job {label}")),
            Err(why) => unconfirmed = Some(format!("launchd was not asked about the job {label}: {why}")),
        }
    }
    let strategy = restart_strategy_for(&launch);
    let warning = unconfirmed.filter(|_| !strategy.exits()).map(|why| format!("update: {why}; a restart on a new binary will exec in place, keeping this process's TCC grants tied to the binary it started as"));
    (strategy, warning)
}

static STRATEGY: OnceLock<RestartStrategy> = OnceLock::new();

/// [`restart_strategy_for`] this process, found once.
pub fn restart_strategy() -> RestartStrategy {
    STRATEGY
        .get_or_init(|| {
            let start = start();
            // SAFETY: getppid has no preconditions and cannot fail.
            #[cfg(unix)]
            let parent_pid = unsafe { libc::getppid() };
            #[cfg(not(unix))]
            let parent_pid = 0;
            let launch = Launch {
                macos: cfg!(target_os = "macos"),
                xpc_service: std::env::var("XPC_SERVICE_NAME").ok(),
                parent_pid,
                own_pid: std::process::id(),
                job_pid: None,
                argv: start.argv,
                sandbox: sandboxed(),
                forced: std::env::var(RESTART_VAR).ok(),
            };
            let (xpc_service, parent) = (launch.xpc_service.clone(), launch.parent_pid);
            let (strategy, warning) = resolve_restart(launch, Path::new(LAUNCHCTL), LAUNCHCTL_PRINT_WAIT);
            if let Some(warning) = warning {
                // Said on standard error too: this may run before logging.
                eprintln!("pill-node: {warning}");
                tracing::warn!("{warning}");
            }
            tracing::debug!(?strategy, ?xpc_service, parent, "update: how the node starts again");
            strategy
        })
        .clone()
}

const LAUNCHCTL: &str = "/bin/launchctl";

/// The launchd domains the job `label` may be in: the current user's
/// (a LaunchAgent), and for root the system's too (a LaunchDaemon).
fn launchd_targets(label: &str) -> Vec<String> {
    // SAFETY: getuid has no preconditions and cannot fail.
    #[cfg(unix)]
    let uid = unsafe { libc::getuid() };
    #[cfg(not(unix))]
    let uid = 0;
    let mut targets = Vec::new();
    if uid == 0 {
        targets.push(format!("system/{label}"));
    }
    targets.extend(["gui", "user"].iter().map(|domain| format!("{domain}/{uid}/{label}")));
    targets
}

/// What a command run by [`run_bounded`] came to.
enum Ran {
    Exited(std::process::ExitStatus, Vec<u8>),
    /// Still running at the bound: killed.
    TimedOut,
}

/// Run `command` for at most `wait`, its standard output kept; killed
/// when it runs longer. Standard error goes where `stderr` says.
fn run_bounded(mut command: std::process::Command, wait: Duration, stderr: std::process::Stdio) -> std::io::Result<Ran> {
    use std::io::Read;
    command.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(stderr);
    let mut child = crate::process::spawn_std(&mut command)?;
    // Read beside the wait, so a long answer never fills the pipe.
    let (said, heard) = std::sync::mpsc::channel();
    if let Some(mut out) = child.stdout.take() {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = out.read_to_end(&mut bytes);
            let _ = said.send(bytes);
        });
    }
    let deadline = std::time::Instant::now() + wait;
    loop {
        if let Some(status) = child.try_wait()? {
            let left = deadline.saturating_duration_since(std::time::Instant::now()).max(Duration::from_millis(100));
            return Ok(Ran::Exited(status, heard.recv_timeout(left).unwrap_or_default()));
        }
        if std::time::Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(Ran::TimedOut);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The process the launchd job `label` runs as, as `launchctl print`
/// says: none when no domain has it running, an error when `launchctl`
/// could not be run or did not answer within `wait`.
fn launchd_job_pid_of(launchctl: &Path, label: &str, wait: Duration) -> Result<Option<u32>, String> {
    for target in launchd_targets(label) {
        let mut command = std::process::Command::new(launchctl);
        command.arg("print").arg(&target);
        match run_bounded(command, wait, std::process::Stdio::null()) {
            Ok(Ran::Exited(status, out)) if status.success() => {
                if let Some(pid) = launchd_job_pid(&String::from_utf8_lossy(&out)) {
                    return Ok(Some(pid));
                }
            }
            Ok(Ran::Exited(..)) => {}
            Ok(Ran::TimedOut) => return Err(format!("{} print {target} did not answer within {} ms", launchctl.display(), wait.as_millis())),
            Err(err) => return Err(format!("{}: {err}", launchctl.display())),
        }
    }
    Ok(None)
}

/// The job's `pid = <n>` in what `launchctl print <target>` says; none for
/// a job not running.
pub fn launchd_job_pid(print: &str) -> Option<u32> {
    print.lines().find_map(|line| line.trim().strip_prefix("pid = ")).and_then(|pid| pid.trim().parse().ok())
}

/// How a `launchctl kickstart` went.
#[cfg(unix)]
#[derive(Debug)]
enum Kicked {
    Done,
    /// No domain took it: launchd surely started nothing.
    Refused(String),
    /// `launchctl` did not answer in time: launchd may have done it.
    Unknown(String),
}

/// Ask launchd to start the job `label`: with `kill`, stopping the process
/// it runs as first (`kickstart -k`); without, nothing when it runs.
#[cfg(unix)]
fn launchd_kickstart(launchctl: &Path, label: &str, kill: bool) -> Kicked {
    let mut last = format!("no launchd job {label}");
    for target in launchd_targets(label) {
        let mut command = std::process::Command::new(launchctl);
        command.arg("kickstart");
        if kill {
            command.arg("-k");
        }
        command.arg(&target);
        match run_bounded(command, LAUNCHCTL_KICK_WAIT, std::process::Stdio::inherit()) {
            Ok(Ran::Exited(status, _)) if status.success() => return Kicked::Done,
            Ok(Ran::Exited(status, _)) => last = format!("{} kickstart {target}: {status}", launchctl.display()),
            Ok(Ran::TimedOut) => return Kicked::Unknown(format!("{} kickstart {target} did not answer within {} s", launchctl.display(), LAUNCHCTL_KICK_WAIT.as_secs())),
            Err(err) => last = format!("{}: {err}", launchctl.display()),
        }
    }
    Kicked::Refused(last)
}

/// Before the node exits for launchd to start it again with `plan`: a
/// re-execution after a rollback ([`REEXEC_VAR`]) is said in the data
/// folder, where the next start finds it. False when it could not be
/// said: the node then `exec`s in place instead, or launchd's start would
/// re-execute again and again.
pub fn hand_to_supervisor(data: &Path, plan: &Restart) -> bool {
    let Some((_, again)) = plan.env.iter().find(|(name, _)| name == REEXEC_VAR) else {
        return true;
    };
    let said = lock(data).map_err(|err| err.to_string()).and_then(|_held| pill_release::trust::write_atomic(&data.join(REEXEC_FILE), again.as_encoded_bytes()).map_err(|err| err.to_string()));
    if let Err(err) = &said {
        tracing::warn!(error = %err, "could not say the re-execution for the next start: it is done in place");
    }
    said.is_ok()
}

/// The code a node exits with for launchd to start it with `plan`, its
/// guard started (`guard_started`, [`start_guard`]) or not: 0 only when a
/// guard runs that asks launchd for the start when it makes none, which
/// takes the job's label; [`SUPERVISOR_ROLLBACK_EXIT`] otherwise (a
/// rollback or a re-execution, which have no guard; a swap whose guard did
/// not start, or knows no label, as with [`RESTART_VAR`] `exit` on a node
/// launchd was not found to run), which a job kept alive only after a
/// failure must take for one.
pub fn supervisor_exit_code(plan: &Restart, guard_started: bool) -> i32 {
    let kicker = guard_started && plan.guard.as_ref().is_some_and(|guard| guard.label.is_some());
    if kicker { 0 } else { SUPERVISOR_ROLLBACK_EXIT }
}

/// The start [`hand_to_supervisor`] said is due, taken: true when it names
/// `running`. Called with the update lock held.
fn take_reexec_mark(data: &Path, running: &str) -> bool {
    let path = data.join(REEXEC_FILE);
    let Ok(said) = std::fs::read_to_string(&path) else { return false };
    let _ = std::fs::remove_file(&path);
    said.trim() == running
}

/// Why an update was refused: a short code (`hash_mismatch`, `downgrade`,
/// `self_check`...) and the words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    pub code: &'static str,
    pub message: String,
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

fn fail(code: &'static str, message: impl Into<String>) -> Failure {
    Failure { code, message: message.into() }
}

impl Failure {
    /// The fixed code the hub and its screens say for it.
    pub fn kind(&self) -> FailureCode {
        match self.code {
            "busy" => FailureCode::Busy,
            "unsupported" => FailureCode::Unsupported,
            "fetch" | "unreachable_relay" | "no_provenance" => FailureCode::FetchFailed,
            "no_artifact" | "wrong_system" => FailureCode::NoArtifact,
            "downgrade" | "wrong_channel" | "unknown_channel" | "incompatible" => FailureCode::Incompatible,
            "swap" | "unwritable" => FailureCode::SwapFailed,
            "bad_signature" | "unknown_key" | "revoked_key" | "expired" | "stale_seq" | "needs_newer_root" | "hash_mismatch" | "size_mismatch" | "malformed" | "unsafe_path" | "self_check" | "app_signature" | "bad_provenance" => FailureCode::VerifyFailed,
            _ => FailureCode::Other,
        }
    }
}

impl From<pill_release::Error> for Failure {
    fn from(err: pill_release::Error) -> Failure {
        Failure { code: err.code(), message: err.to_string() }
    }
}

/// What was swapped, until the new binary is welcomed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pending {
    pub id: String,
    pub from: String,
    pub to: String,
    /// Unix milliseconds.
    pub at: i64,
    /// Starts of the new binary so far.
    pub boots: u32,
    /// The executable's path, old and new.
    pub exe: PathBuf,
    /// The runtime's files that were swapped, by their path in the release
    /// (`pill-node`, `lib/libkrun.so.1`, `cua/cua-driver`; where each is,
    /// [`runtime_target`]), each with a `.prev` unless it is in `added`.
    pub binaries: Vec<String>,
    /// Of `binaries`, those that were not there before the swap: a rollback
    /// removes them (only while they are the file the swap put there), as
    /// there is no `.prev` to put back. Absent from older files.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub added: Vec<String>,
    /// The arguments to start it with again.
    #[serde(default)]
    pub argv: Vec<String>,
    /// Which file each new binary is, by name: a file found in its place
    /// that is not that one was put there by someone else (a reinstall),
    /// and is never undone.
    #[serde(default)]
    pub placed: BTreeMap<String, Placed>,
    /// Set before the first rename and cleared once every file is in
    /// place: still set at a start, the swap was cut short.
    #[serde(default)]
    pub swapping: bool,
    /// The app swapped whole (`<dir>/PillNode.app`, the old one kept as
    /// `PillNode.app.prev` beside it), when the node runs in one: then
    /// `binaries` is empty, and `placed` says which file the new app's
    /// `Contents/MacOS/pill-node` is, by the name `pill-node`. None (and
    /// absent from older files) for bare binaries.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bundle: Option<PathBuf>,
}

/// A file as the file system tells one from another: a rename keeps all
/// of it, a file written again (by `install.sh`) has another.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileId {
    pub dev: u64,
    pub ino: u64,
    pub size: u64,
    pub mtime: i64,
    pub mtime_nsec: i64,
}

impl FileId {
    /// None where the file cannot be read, or the OS gives no stable file
    /// identity to std (Windows: a swap is never made there, as no update
    /// is taken; see [`prepare_saying`]).
    pub fn of(path: &Path) -> Option<FileId> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let meta = std::fs::symlink_metadata(path).ok()?;
            Some(FileId { dev: meta.dev(), ino: meta.ino(), size: meta.size(), mtime: meta.mtime(), mtime_nsec: meta.mtime_nsec() })
        }
        #[cfg(not(unix))]
        {
            let _ = path;
            None
        }
    }
}

/// A file the swap put in place: which file it is, and its bytes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Placed {
    pub file: FileId,
    pub sha256: String,
}

impl Placed {
    fn of(path: &Path) -> Option<Placed> {
        Some(Placed { file: FileId::of(path)?, sha256: pill_release::trust::sha256_file(path).ok()? })
    }

    /// The file at `path` is this one still.
    fn at(&self, path: &Path) -> bool {
        FileId::of(path) == Some(self.file) && pill_release::trust::sha256_file(path).is_ok_and(|sha| sha == self.sha256)
    }
}

/// A folder's entries (a file made, renamed or removed in it) forced to
/// disk, where its file system offers it. No folder opens on Windows as a
/// file does: its buffers are flushed through a handle that may write it.
fn sync_dir(dir: &Path) {
    #[cfg(windows)]
    let _ = pill_platform::sealed_root::sync_dir(dir);
    #[cfg(not(windows))]
    if let Ok(folder) = std::fs::File::open(dir) {
        let _ = folder.sync_all();
    }
}

/// How the node is to be started again.
#[derive(Clone, Debug)]
pub struct Restart {
    pub exe: PathBuf,
    pub argv: Vec<OsString>,
    pub env: Vec<(OsString, OsString)>,
    /// The guard to start beside it: the old binary, watching the new.
    pub guard: Option<Guard>,
}

#[derive(Clone, Debug)]
pub struct Guard {
    pub program: PathBuf,
    pub id: String,
    pub deadline: Duration,
    pub data: PathBuf,
    /// launchd starts the new binary ([`RestartStrategy::ExitForSupervisor`]):
    /// the process watched exits on purpose, and the guard never starts a
    /// node itself.
    pub supervised: bool,
    /// The launchd job's label, to ask launchd to start it.
    pub label: Option<String>,
    /// The `launchctl` to ask with, when not `/bin/launchctl`.
    pub launchctl: Option<PathBuf>,
}

impl Guard {
    /// The guard's arguments after the program, watching `pid`.
    pub fn args(&self, pid: u32) -> Vec<OsString> {
        let mut args: Vec<OsString> = vec![
            "update-guard".into(),
            "--data".into(),
            self.data.clone().into_os_string(),
            "--pid".into(),
            pid.to_string().into(),
            "--id".into(),
            self.id.clone().into(),
            "--deadline-ms".into(),
            self.deadline.as_millis().to_string().into(),
        ];
        if self.supervised {
            args.push("--supervised".into());
            if let Some(label) = &self.label {
                args.push("--launchd-label".into());
                args.push(label.into());
            }
            if let Some(launchctl) = &self.launchctl {
                args.push("--launchctl".into());
                args.push(launchctl.clone().into_os_string());
            }
        }
        args
    }
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Option<T> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> std::io::Result<()> {
    let text = serde_json::to_vec_pretty(value).map_err(std::io::Error::other)?;
    pill_release::trust::write_atomic(path, &text).map_err(std::io::Error::other)
}

pub fn read_pending(data: &Path) -> Option<Pending> {
    read_json(&data.join(PENDING_FILE))
}

pub fn read_outcome(data: &Path) -> Option<UpdateOutcome> {
    read_json(&data.join(OUTCOME_FILE))
}

/// The update files are changed by one process at a time: the node, its
/// guard, a new binary starting.
struct Locked(#[allow(dead_code)] std::fs::File);

fn lock(data: &Path) -> std::io::Result<Locked> {
    use pill_platform::storage::{OsStorage, PrivateStorage};
    let file = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(data.join(LOCK_FILE))?;
    // A dedicated lock file (`flock` on Unix, `LockFileEx` on Windows); it
    // goes with the file.
    OsStorage.lock_exclusive(&file)?;
    Ok(Locked(file))
}

// ---------------------------------------------------------------------------
// Staging
// ---------------------------------------------------------------------------

/// A staging folder, taken away unless the swap took its files.
pub struct Staged {
    dir: PathBuf,
    /// The unpacked binaries.
    pub bin: PathBuf,
    pub names: Vec<String>,
    /// The unpacked `PillNode.app`, whole, for a node that runs in it
    /// ([`node_app_of`]); `bin` is then unused.
    pub app: Option<PathBuf>,
    pub manifest: Manifest,
    /// The trust state the manifest was checked against, and where it is
    /// kept: the manifest is taken into it only once the update commits
    /// to its swap ([`Staged::take_into_trust`]).
    trust: TrustState,
    trust_path: PathBuf,
    /// The manifest's exact bytes, as signed.
    signed: Vec<u8>,
}

impl Drop for Staged {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Staged {
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Take the manifest into the trust state, saved: from now on an older
    /// one is refused. Done once the update committed to its swap, never
    /// while it may still be called off.
    pub fn take_into_trust(&mut self) -> Result<(), Failure> {
        self.trust.accept(&self.manifest, &self.signed);
        self.trust.save(&self.trust_path)?;
        Ok(())
    }
}

/// The address the artifact is fetched from, and whether it is the hub's
/// own (only then is the node's key sent with it).
pub fn artifact_url(hub: &str, url: &str) -> Result<(String, bool), Failure> {
    let hub_http = if let Some(rest) = hub.strip_prefix("ws://") {
        Some(format!("http://{rest}"))
    } else if let Some(rest) = hub.strip_prefix("wss://") {
        Some(format!("https://{rest}"))
    } else if hub.starts_with("http://") || hub.starts_with("https://") {
        Some(hub.to_owned())
    } else {
        None
    };
    let origin = |u: &str| -> Option<String> {
        let (scheme, rest) = u.split_once("://")?;
        let authority = rest.split(['/', '?', '#']).next()?;
        (!authority.is_empty()).then(|| format!("{}://{}", scheme.to_ascii_lowercase(), authority.to_ascii_lowercase()))
    };
    if url.starts_with("http://") || url.starts_with("https://") {
        let same = hub_http.as_deref().and_then(origin).is_some_and(|hub| origin(url).as_deref() == Some(hub.as_str()));
        return Ok((url.to_owned(), same));
    }
    if url.starts_with('/') {
        let base = hub_http.as_deref().and_then(origin).ok_or_else(|| {
            fail("unreachable_relay", format!("the hub's address {hub} has no relay to fetch {url} from: the node on the hub's own machine updates with the hub"))
        })?;
        return Ok((format!("{base}{url}"), true));
    }
    Err(fail("malformed", format!("{url:?} is not an address to fetch a release from")))
}

async fn fetch(ctx: &Ctx, order: &UpdateOrder, artifact: &Artifact, dest: &Path, progress: &Progress<'_>) -> Result<(), Failure> {
    use tokio::io::AsyncWriteExt;
    let (url, ours) = artifact_url(&ctx.hub, &order.artifact_url)?;
    let client = reqwest::Client::builder()
        .connect_timeout(CONNECT_WAIT)
        .timeout(FETCH_WAIT)
        .build()
        .map_err(|err| fail("fetch", err.to_string()))?;
    let mut request = client.get(&url);
    if ours {
        request = request.header(reqwest::header::AUTHORIZATION, format!("Pill-Node {} {}", ctx.node, ctx.key));
    }
    let mut response = request.send().await.map_err(|err| fail("fetch", format!("{url}: {err}")))?;
    if response.status() != reqwest::StatusCode::OK {
        return Err(fail("fetch", format!("{url}: the relay answered {}", response.status())));
    }
    if response.content_length().is_some_and(|len| len > artifact.size) {
        return Err(fail("size_mismatch", format!("{}: the relay offers more bytes than the manifest's {}", artifact.name, artifact.size)));
    }
    let mut file = tokio::fs::File::create(dest).await.map_err(|err| fail("io", format!("{}: {err}", dest.display())))?;
    // How far it has come, said at its start, its end and every so often
    // between ([`DownloadThrottle`]), never at every chunk.
    let length = response.content_length().or(Some(artifact.size));
    let began = std::time::Instant::now();
    let mut throttle = DownloadThrottle::new();
    let mut say = |done: u64| {
        if throttle.due(done, length, began.elapsed().as_millis() as pill_proto::Millis) {
            progress(NodeUpdateState::Staging, &UpdateProgress::downloading(done, length));
        }
    };
    say(0);
    let mut total = 0u64;
    loop {
        let chunk = tokio::time::timeout(STALL_WAIT, response.chunk())
            .await
            .map_err(|_| fail("fetch", format!("{url}: nothing came for {} s", STALL_WAIT.as_secs())))?
            .map_err(|err| fail("fetch", format!("{url}: {err}")))?;
        let Some(chunk) = chunk else { break };
        total = total.saturating_add(chunk.len() as u64);
        if total > artifact.size {
            return Err(fail("size_mismatch", format!("{}: more than the manifest's {} bytes", artifact.name, artifact.size)));
        }
        file.write_all(&chunk).await.map_err(|err| fail("io", err.to_string()))?;
        say(total);
    }
    say(total);
    file.sync_all().await.map_err(|err| fail("io", err.to_string()))?;
    Ok(())
}

/// The folder what proves a file's build is in, beside the file at `url`
/// ([`UpdateOrder::artifact_url`]): on the hub's relay the version's own,
/// anywhere else the file's.
fn provenance_folder(url: &str, version: &str) -> Option<String> {
    if url.starts_with('/') {
        return Some(format!("/fleet/artifact/v{}", version.trim_start_matches('v')));
    }
    url.rsplit_once('/').map(|(folder, _)| folder.to_owned())
}

/// Holds the file ordered to its provenance, before it is fetched: that the
/// release workflow built it ([`slsa::attest`]). Had from the hub, which
/// keeps it with the file; from where the release is published when the hub
/// has none (one older than this node). A newer Sigstore root it came with is
/// taken into `trust`, kept once the update commits.
async fn provenance(ctx: &Ctx, order: &UpdateOrder, manifest: &Manifest, artifact: &Artifact, trust: &mut TrustState) -> Result<(), Failure> {
    let folders = slsa::folders(provenance_folder(&order.artifact_url, &manifest.version), artifact);
    let client = reqwest::Client::builder().user_agent(crate::vm::fetch::USER_AGENT).connect_timeout(CONNECT_WAIT).timeout(crate::vm::fetch::PROVENANCE_WAIT).build().map_err(|err| fail("fetch", err.to_string()))?;
    let client = &client;
    let fetch = |url: String| async move {
        let (url, ours) = artifact_url(&ctx.hub, &url).map_err(|err| err.message)?;
        let mut request = client.get(&url);
        if ours {
            request = request.header(reqwest::header::AUTHORIZATION, format!("Pill-Node {} {}", ctx.node, ctx.key));
        }
        crate::vm::fetch::small(request, &url).await
    };
    match slsa::attest(trust, manifest, artifact, &folders, ctx.slsa, fetch).await? {
        Verdict::Exempt => {}
        Verdict::Attested(evidence) => {
            evidence.adopt(trust)?;
        }
        Verdict::Unproven(err) => tracing::warn!(error = %err, version = %manifest.version, "the release is taken on its signature alone"),
    }
    Ok(())
}

/// Make the new folder `path`, its owner's alone where the system has modes:
/// nothing staged is another's to read or change before it is checked and
/// put in place.
fn private_dir(path: &Path) -> std::io::Result<()> {
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(path)
}

/// Unpack the regular files directly inside `top/`, and the runtime's files
/// in its folders (`top/lib/<file>`, `top/cua/<file>`, each one named in
/// [`RUNTIME`]), into `out`, by their path under `top/`. Anything outside
/// `top/`, an absolute path, `..`, a link, a name starting with `.`, or a
/// path twice is refused; every other deeper file (the app, docs, plugins,
/// `PillNode.app`) is left out. A runtime file gets its own mode
/// ([`runtime_mode`]).
pub fn unpack(tarball: &Path, top: &str, out: &Path) -> Result<Vec<String>, Failure> {
    let io = |err: std::io::Error| fail("unpack", err.to_string());
    let file = std::fs::File::open(tarball).map_err(io)?;
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(file));
    std::fs::create_dir_all(out).map_err(io)?;
    let mut names = Vec::new();
    let mut total = 0u64;
    for (nth, entry) in archive.entries().map_err(io)?.enumerate() {
        if nth >= ENTRIES_MOST {
            return Err(fail("unpack", format!("the release holds more than {ENTRIES_MOST} files")));
        }
        let mut entry = entry.map_err(io)?;
        let path = entry.path().map_err(io)?.into_owned();
        if path.is_absolute() || path.components().any(|c| matches!(c, Component::ParentDir | Component::RootDir | Component::Prefix(_))) {
            return Err(fail("unsafe_path", format!("the release holds {}", path.display())));
        }
        let parts: Vec<String> = path.components().filter(|c| !matches!(c, Component::CurDir)).map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
        if parts.first().map(String::as_str) != Some(top) {
            return Err(fail("unsafe_path", format!("the release holds {} outside {top}/", path.display())));
        }
        let kind = entry.header().entry_type();
        let name = parts[1..].join("/");
        // Deeper, only the runtime's own files are taken.
        if parts.len() > 3 || (parts.len() == 3 && !swappable(&name)) {
            continue;
        }
        if kind.is_symlink() || kind.is_hard_link() {
            return Err(fail("unsafe_path", format!("the release holds a link, {}", path.display())));
        }
        if parts.len() == 1 || !kind.is_file() {
            continue;
        }
        if parts[1..].iter().any(|part| part.starts_with('.')) || names.contains(&name) {
            return Err(fail("unsafe_path", format!("the release holds {}", path.display())));
        }
        total = total.saturating_add(entry.size());
        if total > UNPACKED_MOST {
            return Err(fail("unpack", "the release unpacks to more than 2 GiB"));
        }
        let at = out.join(&name);
        if let Some(parent) = at.parent().filter(|parent| *parent != out) {
            std::fs::create_dir_all(parent).map_err(io)?;
        }
        let mut new = std::fs::OpenOptions::new();
        new.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut new, 0o755);
        let mut dest = new.open(&at).map_err(io)?;
        std::io::copy(&mut entry, &mut dest).map_err(io)?;
        #[cfg(unix)]
        if let Some(mode) = runtime_mode(&name) {
            use std::os::unix::fs::PermissionsExt;
            dest.set_permissions(std::fs::Permissions::from_mode(mode)).map_err(io)?;
        }
        dest.sync_all().map_err(io)?;
        names.push(name);
    }
    names.sort();
    Ok(names)
}

/// Unpack `top/<app>/` whole (an app bundle, `PillNode.app`) into `out`,
/// which must not exist yet. Folders, regular files (their modes kept, less
/// set-id bits) and links are taken; a link must be relative and lead to a
/// place inside the app, and nothing is written through a link. Refused, as
/// `unsafe_path`: a path outside `top/`, an absolute one, `..`, a link that
/// leaves the app, a hard link, a device, a pipe or any other kind. The
/// rest of `top/` is left out. Unpacked, every link is followed once more,
/// whole: none may lead out of the app.
#[cfg(unix)]
pub fn unpack_app(tarball: &Path, top: &str, app: &str, out: &Path) -> Result<(), Failure> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let io = |err: std::io::Error| fail("unpack", err.to_string());
    let unsafe_entry = |path: &Path, why: &str| fail("unsafe_path", format!("the release holds {}: {why}", path.display()));
    let file = std::fs::File::open(tarball).map_err(io)?;
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(file));
    // Put in place as it is: open to all, as an app is; its staging folder is
    // not.
    std::fs::create_dir(out).map_err(|err| fail("unpack", format!("{}: {err}", out.display())))?;
    let mut total = 0u64;
    let mut links = Vec::new();
    for (nth, entry) in archive.entries().map_err(io)?.enumerate() {
        if nth >= ENTRIES_MOST {
            return Err(fail("unpack", format!("the release holds more than {ENTRIES_MOST} files")));
        }
        let mut entry = entry.map_err(io)?;
        let path = entry.path().map_err(io)?.into_owned();
        if path.is_absolute() || path.components().any(|c| matches!(c, Component::ParentDir | Component::RootDir | Component::Prefix(_))) {
            return Err(fail("unsafe_path", format!("the release holds {}", path.display())));
        }
        let parts: Vec<String> = path.components().filter(|c| !matches!(c, Component::CurDir)).map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
        if parts.first().map(String::as_str) != Some(top) {
            return Err(fail("unsafe_path", format!("the release holds {} outside {top}/", path.display())));
        }
        if parts.get(1).map(String::as_str) != Some(app) {
            continue;
        }
        let inside: PathBuf = parts[2..].iter().collect();
        let dest = out.join(&inside);
        // Nothing is written through a link unpacked before it.
        let mut at = out.to_path_buf();
        for part in parts.iter().take(parts.len().saturating_sub(1)).skip(2) {
            at.push(part);
            if std::fs::symlink_metadata(&at).is_ok_and(|meta| meta.file_type().is_symlink()) {
                return Err(unsafe_entry(&path, "it is inside a link"));
            }
        }
        let kind = entry.header().entry_type();
        // No set-id bits, and nobody but the owner writes.
        let mode = entry.header().mode().map_err(io)? & 0o755;
        if kind.is_dir() {
            if inside.as_os_str().is_empty() {
                continue;
            }
            if std::fs::symlink_metadata(&dest).is_ok_and(|meta| !meta.is_dir()) {
                return Err(unsafe_entry(&path, "it is there already"));
            }
            std::fs::create_dir_all(&dest).map_err(io)?;
            std::fs::set_permissions(&dest, std::fs::Permissions::from_mode(mode | 0o700)).map_err(io)?;
        } else if kind.is_file() {
            if inside.as_os_str().is_empty() {
                return Err(unsafe_entry(&path, "the app is a file"));
            }
            total = total.saturating_add(entry.size());
            if total > UNPACKED_MOST {
                return Err(fail("unpack", "the release unpacks to more than 2 GiB"));
            }
            if let Some(parent) = dest.parent() {
                std::fs::create_dir_all(parent).map_err(io)?;
            }
            let mut written = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&dest).map_err(|err| match err.kind() {
                std::io::ErrorKind::AlreadyExists => unsafe_entry(&path, "it is there already"),
                _ => io(err),
            })?;
            std::io::copy(&mut entry, &mut written).map_err(io)?;
            // The file written, never another at its name.
            written.set_permissions(std::fs::Permissions::from_mode(mode)).map_err(io)?;
            written.sync_all().map_err(io)?;
        } else if kind.is_symlink() {
            let target = entry.link_name().map_err(io)?.ok_or_else(|| unsafe_entry(&path, "a link to nothing"))?.into_owned();
            if inside.as_os_str().is_empty() {
                return Err(unsafe_entry(&path, "the app is a link"));
            }
            if !link_stays_inside(&inside, &target) {
                return Err(unsafe_entry(&path, &format!("a link to {}, outside the app", target.display())));
            }
            if let Some(parent) = dest.parent() {
                std::fs::create_dir_all(parent).map_err(io)?;
            }
            std::os::unix::fs::symlink(&target, &dest).map_err(|err| match err.kind() {
                std::io::ErrorKind::AlreadyExists => unsafe_entry(&path, "it is there already"),
                _ => io(err),
            })?;
            links.push(dest);
        } else if kind.is_hard_link() {
            return Err(unsafe_entry(&path, "a hard link"));
        } else {
            return Err(unsafe_entry(&path, &format!("not a file, folder or link ({kind:?})")));
        }
    }
    if std::fs::read_dir(out).map_err(io)?.next().is_none() {
        return Err(fail("malformed", format!("the release has no {app}")));
    }
    // Each link followed whole (through other links too) stays inside; one
    // that leads nowhere (it may lead out through another link) is refused.
    let root = std::fs::canonicalize(out).map_err(io)?;
    for link in links {
        match std::fs::canonicalize(&link) {
            Ok(real) if !real.starts_with(&root) => {
                return Err(fail("unsafe_path", format!("{} leads outside the app, to {}", link.display(), real.display())));
            }
            Ok(_) => {}
            Err(err) => return Err(fail("unsafe_path", format!("{} leads nowhere inside the app: {err}", link.display()))),
        }
    }
    sync_dir(out);
    Ok(())
}

/// [`unpack_app`] where there is no app bundle to take (Windows): refused.
#[cfg(not(unix))]
pub fn unpack_app(_tarball: &Path, _top: &str, _app: &str, _out: &Path) -> Result<(), Failure> {
    Err(fail("unsupported", "an app bundle is unpacked on macOS and Linux only"))
}

/// A link at `at` (inside an app, relative to it) to `target` stays inside
/// the app, read by its words alone: relative, and never above the app.
#[cfg_attr(not(unix), allow(dead_code))]
fn link_stays_inside(at: &Path, target: &Path) -> bool {
    if target.as_os_str().is_empty() || target.is_absolute() {
        return false;
    }
    let mut depth = at.components().count().saturating_sub(1) as i64;
    for part in target.components() {
        match part {
            Component::Normal(_) => depth += 1,
            Component::CurDir => {}
            Component::ParentDir => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            Component::RootDir | Component::Prefix(_) => return false,
        }
    }
    true
}

/// What `codesign` said: its exit, standard output and standard error.
struct Said {
    ok: bool,
    status: String,
    out: String,
    err: String,
}

impl Said {
    /// Its first lines of error, for a message.
    fn complaint(&self) -> String {
        self.err.lines().map(str::trim).filter(|line| !line.is_empty()).take(3).collect::<Vec<_>>().join("; ")
    }
}

/// Run `program args...`, bounded by [`CODESIGN_WAIT`]: an error or a
/// timeout is `app_signature`.
async fn run_codesign(program: &Path, args: &[&std::ffi::OsStr]) -> Result<Said, Failure> {
    let mut command = tokio::process::Command::new(program);
    command.args(args).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).kill_on_drop(true);
    let what = args.first().map(|a| a.to_string_lossy().into_owned()).unwrap_or_default();
    // Started under the spawn lock (a no-op off Windows), waited on outside it.
    let output = tokio::time::timeout(CODESIGN_WAIT, async { crate::process::with_spawn_lock(|| command.spawn())?.wait_with_output().await })
        .await
        .map_err(|_| fail("app_signature", format!("{} {what} did not answer in {} s", program.display(), CODESIGN_WAIT.as_secs())))?
        .map_err(|err| fail("app_signature", format!("{}: {err}", program.display())))?;
    Ok(Said {
        ok: output.status.success(),
        status: output.status.to_string(),
        out: String::from_utf8_lossy(&output.stdout).into_owned(),
        err: String::from_utf8_lossy(&output.stderr).into_owned(),
    })
}

/// Who signed an app, as `codesign -dvv` says it (on standard error):
/// `None` for ad hoc (`Signature=adhoc`), else its team (`None` when
/// `TeamIdentifier=not set`: a self-signed certificate, say) and its first
/// `Authority`. Whether the app has an identity macOS keeps grants by is
/// not the team's to say but its designated requirement's
/// ([`designated_requirement`]): a self-signed certificate has one too.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Signer {
    pub team: Option<String>,
    pub authority: Option<String>,
}

pub fn signer_of(dvv: &str) -> Option<Signer> {
    let value = |key: &str| dvv.lines().find_map(|line| line.trim().strip_prefix(key)).map(|v| v.trim().to_owned()).filter(|v| !v.is_empty());
    if dvv.lines().any(|line| line.trim() == "Signature=adhoc") {
        return None;
    }
    let team = value("TeamIdentifier=").filter(|team| team != "not set");
    Some(Signer { team, authority: value("Authority=") })
}

/// [`signer_of`] what `codesign -dvv` said, read whole: macOS's `codesign`
/// says it on standard error, leaving standard output empty, so neither
/// stream may be read alone (an empty one is no `Signature=adhoc`).
fn signer_of_said(said: &Said) -> Option<Signer> {
    signer_of(&format!("{}\n{}", said.err, said.out))
}

fn describe_signer(signer: &Option<Signer>) -> String {
    match signer {
        None => "ad hoc".into(),
        Some(Signer { team: Some(team), authority: Some(authority) }) => format!("team {team} ({authority})"),
        Some(Signer { team: Some(team), authority: None }) => format!("team {team}"),
        Some(Signer { team: None, authority: Some(authority) }) => format!("a certificate of no team ({authority})"),
        Some(Signer { team: None, authority: None }) => "a signature of no team".into(),
    }
}

/// The designated requirement `codesign -d -r-` says: its uncommented
/// `designated => <requirement>` line (an ad hoc app's is commented out).
pub fn designated_requirement(said: &str) -> Option<String> {
    said.lines().find_map(|line| line.trim().strip_prefix("designated => ")).map(|req| req.trim().to_owned()).filter(|req| !req.is_empty())
}

/// The staged app's signature holds, deep and strict, by `ctx.codesign`
/// (on macOS `/usr/bin/codesign` when none is given: never skipped there).
/// Elsewhere, with none given, nothing is checked.
///
/// macOS knows an app by its designated requirement, and keeps what it
/// granted it (Accessibility, Screen Recording, Automation, Full Disk
/// Access) only for an app that meets it. So when the running app is
/// signed by a certificate, a team's or a self-signed one alike, the
/// staged one must meet the running one's requirement too (`--verify -R
/// =<requirement>`): an ad hoc build, or another team's, or another
/// certificate's, is refused, never swapped in to lose every grant. A
/// running app that is ad hoc (`Signature=adhoc`, its requirement only a
/// commented-out `# designated => cdhash ...`) has none that would hold
/// across builds anyway: the staged one need only verify. Anything
/// `codesign` cannot say of the running app fails closed: an unsigned one
/// too, until a signed app is deployed in its place. Each refusal is
/// `app_signature`.
pub async fn check_app_signature(ctx: &Ctx, app: &Path) -> Result<(), Failure> {
    let program = match ctx.codesign.clone().or_else(|| cfg!(target_os = "macos").then(|| PathBuf::from(CODESIGN))) {
        Some(program) => program,
        None => return Ok(()),
    };
    let name = app.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut verify: Vec<std::ffi::OsString> = vec!["--verify".into(), "--strict".into(), "--deep".into()];
    let mut running_signer = None;
    if let Some(running) = node_app_of(&ctx.exe) {
        let said = run_codesign(&program, &[std::ffi::OsStr::new("-dvv"), running.as_os_str()]).await?;
        if !said.ok {
            return Err(fail(
                "app_signature",
                format!(
                    "the running {name}'s signature could not be read ({}): {}: if it is unsigned, deploy a signed {name} in its place (pill-deploy node --app, without --no-sign): an unsigned app takes no update",
                    said.status,
                    said.complaint()
                ),
            ));
        }
        running_signer = signer_of_said(&said);
        match &running_signer {
            None => tracing::info!(app = %running.display(), "update: the running app is signed ad hoc: the new one need only verify"),
            Some(signer) => {
                let said = run_codesign(&program, &[std::ffi::OsStr::new("-d"), std::ffi::OsStr::new("-r-"), running.as_os_str()]).await?;
                let requirement = designated_requirement(&said.out).filter(|_| said.ok).ok_or_else(|| {
                    fail("app_signature", format!("the running {name}'s designated requirement could not be read ({}): {}", said.status, said.complaint()))
                })?;
                tracing::info!(app = %running.display(), signer = %describe_signer(&Some(signer.clone())), %requirement, "update: the new app must meet the running app's designated requirement");
                verify.push("-R".into());
                verify.push(format!("={requirement}").into());
            }
        }
    }
    verify.push(app.as_os_str().to_owned());
    let args: Vec<&std::ffi::OsStr> = verify.iter().map(|a| a.as_os_str()).collect();
    let said = run_codesign(&program, &args).await?;
    if said.ok {
        return Ok(());
    }
    if let Some(running) = &running_signer {
        // Who signed the staged one, as far as it can be said.
        let staged = match run_codesign(&program, &[std::ffi::OsStr::new("-dvv"), app.as_os_str()]).await {
            Ok(said) if said.ok => describe_signer(&signer_of_said(&said)),
            _ => "a signer codesign could not read".into(),
        };
        return Err(fail(
            "app_signature",
            format!(
                "the new {name} is signed by {staged}, which does not meet the running app's designated requirement ({}): macOS would drop every permission it granted ({}): {}",
                describe_signer(&Some(running.clone())),
                said.status,
                said.complaint()
            ),
        ));
    }
    Err(fail("app_signature", format!("{name}'s signature does not hold ({}): {}", said.status, said.complaint())))
}

/// The staged binary says the version it is.
async fn self_check(program: &Path, want: &str) -> Result<(), Failure> {
    let mut command = tokio::process::Command::new(program);
    command.arg("--version").stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).kill_on_drop(true);
    // Started under the spawn lock, waited on outside it.
    let child = crate::process::with_spawn_lock(|| command.spawn()).map_err(|err| fail("self_check", format!("{}: {err}", program.display())))?;
    let output = tokio::time::timeout(SELF_CHECK_WAIT, child.wait_with_output())
        .await
        .map_err(|_| fail("self_check", format!("{} did not say its version in {} s", program.display(), SELF_CHECK_WAIT.as_secs())))?
        .map_err(|err| fail("self_check", format!("{}: {err}", program.display())))?;
    let said = String::from_utf8_lossy(&output.stdout);
    let line = said.lines().next().unwrap_or("").trim().to_owned();
    if !output.status.success() {
        return Err(fail("self_check", format!("{} --version exited with {}", program.display(), output.status)));
    }
    let want = want.trim_start_matches('v');
    if !line.split_whitespace().any(|word| word.trim_start_matches('v') == want) {
        return Err(fail("self_check", format!("{} says {line:?}, not {want}", program.display())));
    }
    Ok(())
}

fn now_s() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Fetch, check, unpack and self-check a release. Its manifest is checked
/// against the trust state here, before a byte is fetched, but taken into
/// it only once the update commits to its swap
/// ([`Staged::take_into_trust`]). Nothing beside the executable changes.
pub async fn prepare(ctx: &Ctx, order: &UpdateOrder) -> Result<Staged, Failure> {
    prepare_saying(ctx, order, &|_, _| {}).await
}

/// [`prepare`], saying each stage it reaches, and how far its download has
/// come, to `progress`.
pub async fn prepare_saying(ctx: &Ctx, order: &UpdateOrder, progress: &Progress<'_>) -> Result<Staged, Failure> {
    // Nothing is fetched for a swap this OS cannot finish: a new binary
    // started in this one's place (Windows: not until its lifecycle seam).
    pill_platform::require(pill_platform::Seam::Lifecycle, &pill_platform::lifecycle::capability()).map_err(|err| fail("unsupported", err.to_string()))?;
    let stage = |stage: UpdateStage| progress(NodeUpdateState::Staging, &UpdateProgress::at(stage));
    stage(UpdateStage::FetchingManifest);
    let bytes = order.manifest.as_bytes();
    let trust_path = ctx.data.join(TRUST_FILE);
    // The node's own channel's root, reconciled with that channel's pin
    // alone: a channel with no root of its own (`beta`) takes nothing, and
    // is never given another channel's.
    let pinned = pill_release::keys::pinned_root_for(&ctx.channel)?;
    let mut trust = TrustState::load_channel_with(&trust_path, &ctx.channel, &pinned)?;
    // The channel is the node's own, and a downgrade is never taken from an
    // order: neither is the hub's to say.
    let check = Check { channel: &ctx.channel, now: now_s(), current: Some(&ctx.version), allow_downgrade: false };
    let manifest = trust.verify(bytes, &order.signatures, &check)?;
    if manifest.version != order.version {
        return Err(fail("malformed", format!("the order names {}, its manifest {}", order.version, manifest.version)));
    }
    takes_this_node(&manifest, &ctx.version)?;
    let artifact = manifest.artifacts.iter().find(|a| a.name == order.artifact).cloned().ok_or_else(|| fail("no_artifact", format!("the manifest has no {}", order.artifact)))?;
    let (os, arch) = (pill_release::manifest::this_os(), pill_release::manifest::this_arch());
    if artifact.os != os || artifact.arch != arch || artifact.kind != "cli" {
        return Err(fail("wrong_system", format!("{} is for {}-{} ({}), this node is {os}-{arch}", artifact.name, artifact.os, artifact.arch, artifact.kind)));
    }
    let top = artifact.name.strip_suffix(".tar.gz").ok_or_else(|| fail("malformed", format!("{} is not a .tar.gz", artifact.name)))?.to_owned();
    let exe_name = ctx.exe.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let app = node_app_of(&ctx.exe);
    provenance(ctx, order, &manifest, &artifact, &mut trust).await?;

    // Beside the executable, or for an app beside the app: never inside it.
    let dir = staging_dir(&ctx.exe, &manifest.version).ok_or_else(|| fail("io", "the executable has no folder"))?;
    let _ = std::fs::remove_dir_all(&dir);
    private_dir(&dir).map_err(|err| fail("unwritable", format!("{}: cannot write beside the executable: {err}", dir.display())))?;
    let mut staged = Staged { bin: dir.join("bin"), app: app.as_ref().map(|_| dir.join(NODE_APP)), dir, names: Vec::new(), manifest, trust, trust_path, signed: bytes.to_vec() };

    let tarball = staged.dir.join(&artifact.name);
    fetch(ctx, order, &artifact, &tarball, progress).await?;
    // Checked whole before a byte of it is unpacked.
    stage(UpdateStage::Verifying);
    pill_release::verify_file(&tarball, &artifact)?;
    stage(UpdateStage::Unpacking);
    if let Some(staged_app) = staged.app.clone() {
        unpack_app(&tarball, &top, NODE_APP, &staged_app)?;
        let _ = std::fs::remove_file(&tarball);
        let program = staged_app.join(NODE_APP_EXE);
        if !std::fs::symlink_metadata(&program).is_ok_and(|meta| meta.is_file()) {
            return Err(fail("malformed", format!("the release's {NODE_APP} has no {NODE_APP_EXE}")));
        }
        staged.names = vec![NODE_APP.to_owned()];
        // Its signature first: nothing of an app that does not verify is
        // ever run.
        stage(UpdateStage::Verifying);
        check_app_signature(ctx, &staged_app).await?;
        self_check(&program, &order.version).await?;
        return Ok(staged);
    }
    staged.names = unpack(&tarball, &top, &staged.bin)?;
    let _ = std::fs::remove_file(&tarball);
    if !staged.names.contains(&exe_name) {
        return Err(fail("malformed", format!("the release has no {exe_name}")));
    }
    stage(UpdateStage::Verifying);
    self_check(&staged.bin.join(&exe_name), &order.version).await?;
    Ok(staged)
}

/// Where an update to `version` is staged: `.pill-staging-<version>-<pid>`
/// beside the executable, or for a node in `PillNode.app` beside the app
/// (the same file system as each, so the swap is a rename).
fn staging_dir(exe: &Path, version: &str) -> Option<PathBuf> {
    let beside = match node_app_of(exe) {
        Some(app) => app.parent()?.to_path_buf(),
        None => exe.parent()?.to_path_buf(),
    };
    Some(beside.join(format!(".pill-staging-{version}-{}", std::process::id())))
}

/// The release takes a node of this version and protocol: not older than
/// its `min_node_version`, and its protocol range meets the frames this
/// node speaks.
pub fn takes_this_node(manifest: &Manifest, running: &str) -> Result<(), Failure> {
    let min = manifest.min_node_version.trim();
    if !min.is_empty() && Version::parse(running)? < Version::parse(min)? {
        return Err(fail("incompatible", format!("{} takes nodes from {min}; this node is {running}", manifest.version)));
    }
    let range = manifest.protocol_range;
    if range.min > range.max || range.max < WIRE_MIN_VERSION || range.min > WIRE_VERSION {
        return Err(fail(
            "incompatible",
            format!("{} speaks protocol {}-{}; this node speaks {WIRE_MIN_VERSION}-{WIRE_VERSION}", manifest.version, range.min, range.max),
        ));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// The swap
// ---------------------------------------------------------------------------

fn prev(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}.prev"))
}

/// The macOS app the node's program is the executable of, if it runs as
/// `<name>.app/Contents/MacOS/<program>` (`PillNode.app`, `Pill.app`).
pub fn app_bundle_of(exe: &Path) -> Option<PathBuf> {
    let macos = exe.parent()?;
    let contents = macos.parent()?;
    let app = contents.parent()?;
    (macos.file_name()? == "MacOS" && contents.file_name()? == "Contents" && app.extension()? == "app").then(|| app.to_path_buf())
}

/// The node's own app ([`NODE_APP`]) it runs in, if it runs as its
/// executable: the one app updated here, whole.
pub fn node_app_of(exe: &Path) -> Option<PathBuf> {
    app_bundle_of(exe).filter(|app| app.file_name().is_some_and(|name| name == NODE_APP) && exe.file_name().is_some_and(|name| name == "pill-node"))
}

/// Where the app's previous copy is kept until the new one is welcomed:
/// `PillNode.app.prev`, beside it.
pub fn app_prev(app: &Path) -> PathBuf {
    let mut name = app.file_name().map(OsString::from).unwrap_or_default();
    name.push(".prev");
    app.with_file_name(name)
}

/// Why a node in an app other than its own is never updated here: the
/// app's signature seals every file in it, and macOS ties its privacy
/// grants to that signature, so renaming bare programs over its own would
/// break both. `Pill.app` is the desktop app's updater's to replace.
fn in_bundle_refusal(app: &Path) -> String {
    format!(
        "this node runs inside {}: an app is updated whole, never one program at a time (its signature seals every file, and macOS ties its permissions to it), and only {NODE_APP} is updated by the node itself",
        app.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_else(|| "an app".into())
    )
}

/// Why a node reached through a link into an app is never updated here,
/// if it is: `PillNode.app`, or a folder of it down to its program, that is
/// a link (the swap would rename the link, and a rollback find no app to
/// put back); or a bare node's program that is a link into an app (the
/// swap would put a bare program in its place, outside the app macOS
/// granted). The real path is named.
pub fn linked_app(exe: &Path) -> Option<String> {
    let real = |path: &Path| std::fs::canonicalize(path).map(|real| real.display().to_string()).unwrap_or_else(|err| format!("nowhere ({err})"));
    let is_link = |path: &Path| std::fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_symlink());
    if let Some(app) = node_app_of(exe) {
        let inside = [app.clone(), app.join("Contents"), app.join("Contents/MacOS"), exe.to_path_buf()];
        return inside.iter().find(|path| is_link(path)).map(|path| {
            format!("{} is a link to {}: {NODE_APP} is updated whole only where it really is; run the node from {} itself", path.display(), real(path), real(&app))
        });
    }
    let target = std::fs::canonicalize(exe).ok().filter(|target| target.as_path() != exe && app_bundle_of(target).is_some())?;
    Some(format!(
        "{} leads into an app, to {}: an app is updated whole, never by a program put in place of a link to it; run the node from the app itself",
        exe.display(),
        target.display()
    ))
}

/// Remove whatever is at `path`: a folder whole, or a file or link.
fn remove_any(path: &Path) -> std::io::Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => std::fs::remove_dir_all(path),
        Ok(_) => std::fs::remove_file(path),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
    }
}

fn exists(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok()
}

/// What a welcome renames `PillNode.app.prev` to before removing it,
/// beside the app: `.PillNode.app.prev.removing.<pid>-<ms>`.
fn removing_prefix() -> String {
    format!(".{NODE_APP}.prev.removing.")
}

/// Remove each old app a welcome moved aside beside the app but never got
/// to remove (the node stopped between the rename and the removal: a
/// restart, a crash, a power cut), so none is left for good. One this
/// process moved aside is left to the removal it may still be running.
/// Nothing else beside the app is touched. Best effort: said, never fatal.
fn sweep_removing(parent: &Path) {
    let prefix = removing_prefix();
    let ours = format!("{prefix}{}-", std::process::id());
    let Ok(entries) = std::fs::read_dir(parent) else { return };
    let mut swept = false;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if name.len() <= prefix.len() || !name.starts_with(&prefix) || name.starts_with(&ours) {
            continue;
        }
        let path = entry.path();
        match remove_any(&path) {
            Ok(()) => {
                swept = true;
                tracing::info!(app = %path.display(), "update: removed an old app a welcome had left");
            }
            Err(err) => tracing::warn!(app = %path.display(), error = %err, "could not remove an old app a welcome had left"),
        }
    }
    if swept {
        sync_dir(parent);
    }
}

/// [`swap`] for a node in `PillNode.app`: the app renamed to
/// `PillNode.app.prev` and the staged one renamed in, whole, the pending file
/// said and synced first. Nothing inside either app is touched.
fn swap_app(ctx: &Ctx, order: &UpdateOrder, staged: &Staged, app: &Path) -> Result<Pending, Failure> {
    let staged_app = staged.app.as_deref().ok_or_else(|| fail("swap", format!("nothing staged for {NODE_APP}")))?;
    let parent = app.parent().ok_or_else(|| fail("swap", "the app has no folder"))?;
    let old = app_prev(app);
    let placed_exe = Placed::of(&staged_app.join(NODE_APP_EXE)).ok_or_else(|| fail("swap", format!("{NODE_APP_EXE}: the staged file cannot be read")))?;
    let mut pending = Pending {
        id: order.id.clone(),
        from: ctx.version.clone(),
        to: order.version.clone(),
        at: now_ms(),
        boots: 0,
        exe: ctx.exe.clone(),
        binaries: Vec::new(),
        added: Vec::new(),
        argv: ctx.argv.iter().map(|a| a.to_string_lossy().into_owned()).collect(),
        placed: BTreeMap::from([("pill-node".to_owned(), placed_exe)]),
        swapping: true,
        bundle: Some(app.to_path_buf()),
    };
    let say = |pending: &Pending| lock(&ctx.data).and_then(|_held| write_json(&ctx.data.join(PENDING_FILE), pending)).map(|()| sync_dir(&ctx.data));
    let forget = || {
        if let Ok(_held) = lock(&ctx.data) {
            let _ = std::fs::remove_file(ctx.data.join(PENDING_FILE));
            sync_dir(&ctx.data);
        }
    };
    // Old apps a welcome moved aside and never removed: gone, first.
    sweep_removing(parent);
    // What the download marked as from the internet goes, so Gatekeeper
    // never asks of the new app again, nor macOS ties its privacy grants
    // to a translocated copy. Best effort: absent, or not removed, it goes on.
    strip_quarantine(staged_app);
    // The intent, on disk before anything beside the app moves.
    say(&pending).map_err(|err| fail("swap", format!("{PENDING_FILE}: {err}")))?;
    let step = (|| {
        // A `.prev` an earlier update left (its welcome cut short): gone.
        remove_any(&old)?;
        std::fs::rename(app, &old)?;
        if let Err(err) = std::fs::rename(staged_app, app) {
            let _ = std::fs::rename(&old, app);
            return Err(err);
        }
        Ok::<(), std::io::Error>(())
    })();
    if let Err(err) = step {
        sync_dir(parent);
        forget();
        return Err(fail("swap", format!("{}: {err}", app.display())));
    }
    sync_dir(parent);
    pending.swapping = false;
    if let Err(err) = say(&pending) {
        // The new app back to the staging folder (removed with it), the old
        // one back in place.
        if std::fs::rename(app, staged_app).is_ok() {
            let _ = std::fs::rename(&old, app);
        }
        sync_dir(parent);
        forget();
        return Err(fail("swap", format!("{PENDING_FILE}: {err}")));
    }
    // LaunchServices told of the new bundle at once, so macOS ties
    // `dev.pill.node`, and its privacy grants, to the app now in place.
    refresh_launch_services(app);
    Ok(pending)
}

/// How long `xattr` and `lsregister` are given ([`strip_quarantine`],
/// [`refresh_launch_services`]).
const BUNDLE_TOOL_WAIT: Duration = Duration::from_secs(5);

/// The attribute a download is marked with as from the internet.
pub const QUARANTINE_XATTR: &str = "com.apple.quarantine";

/// macOS's LaunchServices registration tool.
pub const LSREGISTER: &str = "/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister";

/// The command that takes [`QUARANTINE_XATTR`] off `app` and everything in
/// it. Only that attribute: never `com.apple.macl` nor
/// `com.apple.provenance`, which the system protects.
pub fn strip_quarantine_command(app: &Path) -> std::process::Command {
    let mut command = std::process::Command::new("/usr/bin/xattr");
    command.arg("-d").arg("-r").arg(QUARANTINE_XATTR).arg(app);
    command
}

/// The command that registers `app` with LaunchServices again.
pub fn lsregister_command(app: &Path) -> std::process::Command {
    let mut command = std::process::Command::new(LSREGISTER);
    command.arg("-f").arg(app);
    command
}

/// [`strip_quarantine_command`] on macOS, within [`BUNDLE_TOOL_WAIT`]:
/// an attribute not there, or not removed, is passed over.
fn strip_quarantine(app: &Path) {
    if cfg!(target_os = "macos") {
        run_bundle_tool(strip_quarantine_command(app), "the quarantine mark was not taken off the new app");
    }
}

/// [`lsregister_command`] on macOS, within [`BUNDLE_TOOL_WAIT`].
fn refresh_launch_services(app: &Path) {
    if cfg!(target_os = "macos") && Path::new(LSREGISTER).exists() {
        run_bundle_tool(lsregister_command(app), "LaunchServices was not told of the new app; macOS finds it by itself");
    }
}

fn run_bundle_tool(command: std::process::Command, said: &str) {
    let program = command.get_program().to_string_lossy().into_owned();
    match run_bounded(command, BUNDLE_TOOL_WAIT, std::process::Stdio::null()) {
        Ok(Ran::Exited(status, _)) if status.success() => {}
        Ok(Ran::Exited(status, _)) => tracing::debug!(%program, %status, "update: {said}"),
        Ok(Ran::TimedOut) => tracing::warn!(%program, "update: {said} (it did not answer in time)"),
        Err(err) => tracing::debug!(%program, error = %err, "update: {said}"),
    }
}

/// What [`swap`] puts in place: of the staged files, the runtime's
/// ([`swappable`]), each with whether it is there already (else it is
/// added). The CLI is left out where it is not there ([`only_where_present`]).
/// A folder where a file goes is refused, before anything moves.
fn swap_plan(dir: &Path, names: &[String]) -> Result<Vec<(String, bool)>, Failure> {
    let mut plan = Vec::new();
    for name in names.iter().filter(|name| swappable(name)) {
        let target = runtime_target(dir, name);
        match std::fs::symlink_metadata(&target) {
            Ok(meta) if meta.is_dir() => return Err(fail("swap", format!("{}: a folder is where {name} goes", target.display()))),
            Ok(_) => plan.push((name.clone(), true)),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                if !only_where_present(name) {
                    plan.push((name.clone(), false));
                }
            }
            Err(err) => return Err(fail("swap", format!("{}: {err}", target.display()))),
        }
    }
    Ok(plan)
}

/// `from` copied to `to`, its bytes forced to disk. Unix syncs whatever
/// descriptor it is given; Windows flushes only a handle that may write
/// (`FlushFileBuffers` answers access denied to any other), and its copy
/// takes the original's read-only attribute, taken off here first.
#[cfg_attr(windows, allow(clippy::permissions_set_readonly_false))] // not Unix: opens it to no one else
fn copy_and_sync(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::copy(from, to)?;
    #[cfg(windows)]
    {
        let mut permissions = std::fs::metadata(to)?.permissions();
        if permissions.readonly() {
            permissions.set_readonly(false);
            std::fs::set_permissions(to, permissions)?;
        }
        std::fs::OpenOptions::new().write(true).open(to)?.sync_all()
    }
    #[cfg(not(windows))]
    {
        std::fs::File::open(to)?.sync_all()
    }
}

/// Bring the staged file `from` beside `target` as its incoming file
/// ([`incoming_of`]), with `mode`, its folder made first: a rename, or a
/// copy when it is on another file system. What the file is then, it is
/// once renamed into place.
fn bring_in(from: &Path, target: &Path, mode: u32) -> std::io::Result<Placed> {
    let folder = target.parent().ok_or_else(|| std::io::Error::other("no folder"))?;
    std::fs::create_dir_all(folder)?;
    let incoming = incoming_of(target);
    remove_any(&incoming)?;
    if std::fs::rename(from, &incoming).is_err() {
        copy_and_sync(from, &incoming)?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&incoming, std::fs::Permissions::from_mode(mode))?;
    }
    #[cfg(not(unix))]
    let _ = mode;
    Placed::of(&incoming).ok_or_else(|| std::io::Error::other("the incoming file cannot be read"))
}

/// Put each staged runtime file in place ([`swap_plan`]): one already there
/// is renamed to `.prev` and the new one renamed over it, one not there yet
/// is added (and said in the pending file's `added`). Each new file is
/// first brought beside its place ([`bring_in`]: its folder made, `lib/`
/// and `../share/pill/cua/` too), so the swap is a rename within each
/// folder, and a folder that cannot be written fails it before anything
/// moves. The pending file says it all, synced, before the first rename.
/// All or nothing. Never inside an app bundle ([`app_bundle_of`]): a node
/// in `PillNode.app` swaps the app whole ([`node_app_of`]), any other app
/// is refused.
pub fn swap(ctx: &Ctx, order: &UpdateOrder, staged: &Staged) -> Result<Pending, Failure> {
    if let Some(app) = node_app_of(&ctx.exe) {
        return swap_app(ctx, order, staged, &app);
    }
    if let Some(app) = app_bundle_of(&ctx.exe) {
        return Err(fail("unsupported", in_bundle_refusal(&app)));
    }
    let dir = ctx.exe.parent().ok_or_else(|| fail("swap", "the executable has no folder"))?;
    let plan = swap_plan(dir, &staged.names)?;
    let names: Vec<String> = plan.iter().map(|(name, _)| name.clone()).collect();
    let added: Vec<String> = plan.iter().filter(|(_, there)| !*there).map(|(name, _)| name.clone()).collect();
    let folders: std::collections::BTreeSet<PathBuf> = names.iter().filter_map(|name| runtime_target(dir, name).parent().map(Path::to_path_buf)).collect();
    let sync_folders = || folders.iter().for_each(|folder| sync_dir(folder));
    let drop_incoming = |names: &[String]| {
        for name in names {
            let _ = std::fs::remove_file(incoming_of(&runtime_target(dir, name)));
        }
    };
    // Each new file beside its place: what it is now, it is once in place.
    let mut placed = BTreeMap::new();
    for name in &names {
        let target = runtime_target(dir, name);
        let mode = runtime_mode(name).unwrap_or(0o755);
        match bring_in(&staged.bin.join(name), &target, mode) {
            Ok(id) => {
                placed.insert(name.clone(), id);
            }
            Err(err) => {
                drop_incoming(&names);
                return Err(fail("unwritable", format!("{}: cannot put {name} in place: {err}", target.display())));
            }
        }
    }
    let mut pending = Pending {
        id: order.id.clone(),
        from: ctx.version.clone(),
        to: order.version.clone(),
        at: now_ms(),
        boots: 0,
        exe: ctx.exe.clone(),
        binaries: names.clone(),
        added: added.clone(),
        argv: ctx.argv.iter().map(|a| a.to_string_lossy().into_owned()).collect(),
        placed,
        swapping: true,
        bundle: None,
    };
    let say = |pending: &Pending| {
        lock(&ctx.data).and_then(|_held| write_json(&ctx.data.join(PENDING_FILE), pending)).map(|()| sync_dir(&ctx.data))
    };
    let forget = || {
        if let Ok(_held) = lock(&ctx.data) {
            let _ = std::fs::remove_file(ctx.data.join(PENDING_FILE));
            sync_dir(&ctx.data);
        }
    };
    // The intent, on disk before anything beside the executable moves.
    if let Err(err) = say(&pending) {
        drop_incoming(&names);
        return Err(fail("swap", format!("{PENDING_FILE}: {err}")));
    }
    // Back as it was: each file the swap replaced renamed back over the
    // new one, each it added removed.
    let undo = |done: &[String]| {
        for name in done.iter().rev() {
            let current = runtime_target(dir, name);
            if added.contains(name) {
                let _ = std::fs::remove_file(&current);
            } else {
                let _ = std::fs::rename(prev_of(&current), &current);
            }
        }
        drop_incoming(&names);
        sync_folders();
    };
    let mut done = Vec::new();
    for name in &names {
        let current = runtime_target(dir, name);
        let (old, incoming) = (prev_of(&current), incoming_of(&current));
        let there = !added.contains(name);
        let step = (|| {
            if there {
                if std::fs::symlink_metadata(&old).is_ok() {
                    std::fs::remove_file(&old)?;
                }
                std::fs::rename(&current, &old)?;
            }
            if let Err(err) = std::fs::rename(&incoming, &current) {
                if there {
                    let _ = std::fs::rename(&old, &current);
                }
                return Err(err);
            }
            Ok::<(), std::io::Error>(())
        })();
        if let Err(err) = step {
            undo(&done);
            forget();
            return Err(fail("swap", format!("{}: {err}", current.display())));
        }
        done.push(name.clone());
    }
    sync_folders();
    pending.swapping = false;
    if let Err(err) = say(&pending) {
        undo(&done);
        forget();
        return Err(fail("swap", format!("{PENDING_FILE}: {err}")));
    }
    Ok(pending)
}

/// A file the swap put in place was replaced since (a reinstall by hand):
/// the swap is no longer the node's to undo.
fn replaced(pending: &Pending) -> Option<String> {
    if pending.swapping {
        return None;
    }
    // The app's program not the one the swap put in place (the app gone
    // too): someone installed another since.
    if let Some(app) = &pending.bundle {
        let ours = pending.placed.get("pill-node").is_some_and(|placed| placed.at(&app.join(NODE_APP_EXE)));
        return (!ours).then(|| NODE_APP.to_owned());
    }
    let dir = pending.exe.parent()?;
    pending.binaries.iter().filter(|name| swappable(name)).find(|name| pending.placed.get(*name).is_some_and(|placed| !placed.at(&runtime_target(dir, name)))).cloned()
}

/// Forget a pending update whose files someone else replaced, touching
/// none of them. Called with the update lock held.
fn drop_replaced(data: &Path, pending: &Pending, name: &str) {
    tracing::warn!(id = %pending.id, to = %pending.to, file = name, "update: a binary was replaced since the swap; the update is dropped, nothing put back");
    let _ = std::fs::remove_file(data.join(PENDING_FILE));
}

/// Put every `.prev` back and remove every file the swap added, say the
/// outcome, forget the pending update. Only files the swap put there are
/// undone: when one was replaced since,
/// nothing is, and the pending update is dropped. True when rolled back.
/// Called with the update lock held.
fn roll_back(data: &Path, pending: &Pending, why: &str, code: FailureCode) -> bool {
    if let Some(name) = replaced(pending) {
        drop_replaced(data, pending, &name);
        return false;
    }
    if let Some(app) = &pending.bundle {
        put_app_back(pending, app);
    } else if let Some(dir) = pending.exe.parent() {
        let mut folders = std::collections::BTreeSet::new();
        for name in pending.binaries.iter().filter(|name| swappable(name)) {
            let current = runtime_target(dir, name);
            let (old, incoming) = (prev_of(&current), incoming_of(&current));
            // Cut short, a swap leaves the new files it did not move yet
            // beside their places.
            let _ = std::fs::remove_file(&incoming);
            if let Some(folder) = current.parent() {
                folders.insert(folder.to_path_buf());
            }
            if pending.added.contains(name) {
                // Not there before: removed, while it is the file the swap
                // put there. Cut short before its rename, it is not there.
                let ours = pending.placed.get(name).is_some_and(|placed| placed.at(&current));
                if ours && let Err(err) = std::fs::remove_file(&current) {
                    tracing::error!(file = %current.display(), error = %err, "could not remove a file the update added");
                }
                continue;
            }
            // Cut short, a swap leaves some files not yet moved: those are
            // not its to put back. A hole between its two renames is.
            let ours = match pending.placed.get(name) {
                Some(placed) if std::fs::symlink_metadata(&current).is_ok() => placed.at(&current),
                _ => true,
            };
            if ours && old.is_file() && let Err(err) = std::fs::rename(&old, &current) {
                tracing::error!(file = %old.display(), error = %err, "could not put the old binary back");
            }
        }
        folders.iter().for_each(|folder| sync_dir(folder));
    }
    let outcome = UpdateOutcome { id: pending.id.clone(), to: pending.to.clone(), state: NodeUpdateState::RolledBack, error: Some(why.to_owned()), code: Some(code) };
    if let Err(err) = write_json(&data.join(OUTCOME_FILE), &outcome) {
        tracing::error!(error = %err, "could not write the update's outcome");
    }
    let _ = std::fs::remove_file(data.join(PENDING_FILE));
    tracing::warn!(id = %pending.id, to = %pending.to, why, "the update was rolled back");
    true
}

/// [`roll_back`] for an app swapped whole: `PillNode.app.prev` renamed back
/// over a `PillNode.app` the swap put there (moved aside and removed), or
/// into the hole a swap cut short left. An app the swap did not put there
/// (the old one still, the swap cut short before its rename) is left.
fn put_app_back(pending: &Pending, app: &Path) {
    let old = app_prev(app);
    let Some(parent) = app.parent() else { return };
    let ours = !exists(app) || pending.placed.get("pill-node").is_some_and(|placed| placed.at(&app.join(NODE_APP_EXE)));
    if !ours || !std::fs::symlink_metadata(&old).is_ok_and(|meta| meta.is_dir()) {
        return;
    }
    let failed = parent.join(format!(".{NODE_APP}.failed-{}", std::process::id()));
    let _ = remove_any(&failed);
    let aside = exists(app);
    if aside && let Err(err) = std::fs::rename(app, &failed) {
        tracing::error!(app = %app.display(), error = %err, "could not move the new app aside");
        return;
    }
    if let Err(err) = std::fs::rename(&old, app) {
        tracing::error!(app = %old.display(), error = %err, "could not put the old app back");
        if aside {
            let _ = std::fs::rename(&failed, app);
        }
        sync_dir(parent);
        return;
    }
    sync_dir(parent);
    if aside && let Err(err) = remove_any(&failed) {
        tracing::warn!(app = %failed.display(), error = %err, "could not remove the new app that was rolled back");
    }
}

fn restart_of(exe: &Path, argv: Vec<OsString>, secrets: &[(OsString, OsString)]) -> Restart {
    Restart { exe: exe.to_owned(), argv, env: secrets.to_vec(), guard: None }
}

/// How to start the new binary after [`swap`], with its guard.
pub fn restart_after_swap(ctx: &Ctx, pending: &Pending) -> Restart {
    let mut plan = restart_of(&ctx.exe, ctx.argv.clone(), &ctx.secrets);
    let name = ctx.exe.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let (supervised, label) = match &ctx.restart {
        RestartStrategy::ExitForSupervisor { label } => (true, label.clone()),
        RestartStrategy::ExecInPlace => (false, None),
    };
    // The guard is the old binary: for an app, the old app's own program,
    // sealed in it as it was.
    let program = match &pending.bundle {
        Some(app) => Some(app_prev(app).join(NODE_APP_EXE)),
        None => ctx.exe.parent().map(|dir| prev(dir, &name)),
    };
    if let Some(program) = program {
        plan.guard = Some(Guard { program, id: pending.id.clone(), deadline: boot_deadline(), data: ctx.data.clone(), supervised, label, launchctl: None });
    }
    plan
}

/// How an update says each state: with the failure, for `failed`,
/// `rolled_back` and `skipped`.
pub type Report<'a> = dyn Fn(NodeUpdateState, Option<&Failure>) + Sync + 'a;

/// How an update says where it is, finer than its state
/// ([`UpdateProgress`]): each stage it reaches, its download's bytes
/// (throttled), the turns its drain waits for. Said beside [`Report`],
/// never instead of it: a state is still said once as it begins.
pub type Progress<'a> = dyn Fn(NodeUpdateState, &UpdateProgress) + Sync + 'a;

/// Say `state`, then again every [`PROGRESS_EVERY`] until `work` is done.
async fn saying<T>(state: NodeUpdateState, report: &Report<'_>, work: impl Future<Output = T>) -> T {
    report(state, None);
    let mut work = std::pin::pin!(work);
    loop {
        tokio::select! {
            out = &mut work => return out,
            () = tokio::time::sleep(PROGRESS_EVERY) => report(state, None),
        }
    }
}

/// What can stop one update under way, until it commits to its swap
/// (`HubFrame::UpdateCancel`). Whether it was called off and whether it
/// committed are decided under one lock, so a cancel that races the end of
/// the drain either stops it before [`swap`] or comes too late and is
/// passed over: never both.
#[derive(Clone, Debug)]
pub struct Cancel(Arc<CancelInner>);

#[derive(Debug)]
struct CancelInner {
    /// `(cancelled, committed)`.
    state: Mutex<(bool, bool)>,
    said: tokio::sync::watch::Sender<bool>,
}

impl Default for Cancel {
    fn default() -> Self {
        Cancel::new()
    }
}

impl Cancel {
    pub fn new() -> Cancel {
        Cancel(Arc::new(CancelInner { state: Mutex::new((false, false)), said: tokio::sync::watch::channel(false).0 }))
    }

    fn state(&self) -> std::sync::MutexGuard<'_, (bool, bool)> {
        self.0.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Call the update off. False, and nothing changes, once it committed
    /// to its swap.
    pub fn cancel(&self) -> bool {
        let mut state = self.state();
        if state.1 {
            return false;
        }
        state.0 = true;
        self.0.said.send_replace(true);
        true
    }

    /// Commit to the swap: from here a cancel is passed over. False when it
    /// was called off first.
    pub fn commit(&self) -> bool {
        let mut state = self.state();
        if state.0 {
            return false;
        }
        state.1 = true;
        true
    }

    pub fn is_cancelled(&self) -> bool {
        self.state().0
    }

    pub fn is_committed(&self) -> bool {
        self.state().1
    }

    /// Done once the update is called off.
    pub async fn cancelled(&self) {
        let mut said = self.0.said.subscribe();
        let _ = said.wait_for(|cancelled| *cancelled).await;
    }
}

/// What the node drains for, while it does ([`DRAINING`]).
struct Drain {
    /// The version it updates to.
    version: String,
    /// When the wait for running work ends at the latest. None once that
    /// wait is over and the binary is being swapped.
    until: Option<tokio::time::Instant>,
    /// Integration orders are refused: nothing else holds the drain, or its
    /// time is over ([`integration_refusal`]).
    refuse_integrations: bool,
}

/// [`DRAINING`] for as long as it is held, cleared however the drain ends:
/// done, cut at its bound, or called off; once swapped, held until the
/// restart closes the node ([`run_cancellable_holding`]).
pub struct Draining(());

impl Draining {
    /// The node drains for `version` from now, for at most `bound`.
    fn begin(version: &str, bound: Duration) -> Draining {
        *drain_now() = Some(Drain { version: version.to_owned(), until: Some(tokio::time::Instant::now() + bound), refuse_integrations: false });
        Draining(())
    }

    /// The wait is over: the binary is swapped next.
    pub(crate) fn swapping(&self) {
        if let Some(drain) = drain_now().as_mut() {
            drain.until = None;
            drain.refuse_integrations = true;
        }
    }
}

impl Drop for Draining {
    fn drop(&mut self) {
        *drain_now() = None;
    }
}

/// Take away what staging `order` left beside the executable, if anything.
fn drop_staging(ctx: &Ctx, order: &UpdateOrder) {
    if let Some(dir) = staging_dir(&ctx.exe, &order.version) {
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// The update was called off before its swap: nothing staged is left, the
/// running turns go on, and the hub hears `current` under the order's id.
fn called_off<T>(ctx: &Ctx, order: &UpdateOrder, report: &Report<'_>, during: NodeUpdateState) -> Option<T> {
    drop_staging(ctx, order);
    tracing::info!(id = %order.id, version = %order.version, ?during, "update called off by the hub before its swap; the node goes on as it was");
    report(NodeUpdateState::Current, None);
    None
}

/// The whole update, up to the restart. `report` says each state;
/// `drain` waits for running turns. Some(plan) once swapped: start the new
/// binary with it ([`exec`]).
pub async fn run_order<D: Future<Output = ()>>(ctx: &Ctx, order: &UpdateOrder, report: &Report<'_>, drain: D) -> Option<Restart> {
    run_cancellable(ctx, order, report, drain, &Cancel::new()).await
}

/// [`run_order`], stopped by `cancel` while it stages or drains: then
/// nothing is swapped, nothing restarts, the staged files go, and it says
/// `current`. Once it commits to the swap, `cancel` is passed over.
pub async fn run_cancellable<D: Future<Output = ()>>(ctx: &Ctx, order: &UpdateOrder, report: &Report<'_>, drain: D, cancel: &Cancel) -> Option<Restart> {
    run_cancellable_saying(ctx, order, report, &|_, _| {}, drain, cancel).await
}

/// [`run_cancellable`], saying where it is to `progress` too: the stages of
/// its staging and its download's bytes ([`prepare_saying`]), its drain,
/// and its restart.
pub async fn run_cancellable_saying<D: Future<Output = ()>>(ctx: &Ctx, order: &UpdateOrder, report: &Report<'_>, progress: &Progress<'_>, drain: D, cancel: &Cancel) -> Option<Restart> {
    run_cancellable_holding(ctx, order, report, progress, drain, cancel).await.map(|(plan, _)| plan)
}

/// [`run_cancellable_saying`], the node still said to drain ([`draining`])
/// once it swapped, for as long as the [`Draining`] given back is held: held
/// until the restart closes the node ([`request_restart`]), no remote command
/// comes in between the drain and the stop. Any other job sent then is still
/// taken, and cut by the restart ([`crate::jobs::arrival_refusal`]). Called
/// off or failed, the node drains no more by the time it returns.
pub async fn run_cancellable_holding<D: Future<Output = ()>>(ctx: &Ctx, order: &UpdateOrder, report: &Report<'_>, progress: &Progress<'_>, drain: D, cancel: &Cancel) -> Option<(Restart, Draining)> {
    if ctx.sandbox {
        report(NodeUpdateState::Skipped, Some(&fail("unsupported", "a sandbox's node is never updated in place")));
        return None;
    }
    if !cfg!(unix) {
        report(NodeUpdateState::Failed, Some(&fail("unsupported", "this system cannot replace a running node")));
        return None;
    }
    if let Some(app) = app_bundle_of(&ctx.exe).filter(|_| node_app_of(&ctx.exe).is_none()) {
        report(NodeUpdateState::Failed, Some(&fail("unsupported", in_bundle_refusal(&app))));
        return None;
    }
    if let Some(why) = linked_app(&ctx.exe) {
        report(NodeUpdateState::Failed, Some(&fail("unsupported", why)));
        return None;
    }
    let (target, running) = match (Version::parse(&order.version), Version::parse(&ctx.version)) {
        (Ok(target), Ok(running)) => (target, running),
        (Err(err), _) | (_, Err(err)) => {
            report(NodeUpdateState::Failed, Some(&err.into()));
            return None;
        }
    };
    if target == running {
        report(NodeUpdateState::Current, None);
        return None;
    }
    // A node never goes back on an order, whatever the order says. Asked
    // for, it is refused; not asked for, the node already runs newer.
    if target < running {
        tracing::info!(id = %order.id, to = %order.version, running = %ctx.version, asked = order.allow_downgrade, "update: an older version, not installed");
        if order.allow_downgrade {
            report(NodeUpdateState::Failed, Some(&fail("downgrade", format!("{} is older than {}, the version running: a node is never downgraded by an order", order.version, ctx.version))));
        } else {
            report(NodeUpdateState::Current, None);
        }
        return None;
    }
    // A cancel stops the staging where it is: the fetch, the check and the
    // self-check are dropped, and the staging folder goes with them.
    let staged = tokio::select! {
        biased;
        () = cancel.cancelled() => return called_off(ctx, order, report, NodeUpdateState::Staging),
        staged = saying(NodeUpdateState::Staging, report, prepare_saying(ctx, order, progress)) => staged,
    };
    let mut staged = match staged {
        Ok(staged) => staged,
        Err(failure) => {
            tracing::warn!(id = %order.id, version = %order.version, %failure, "update refused");
            report(NodeUpdateState::Failed, Some(&failure));
            return None;
        }
    };
    tracing::info!(id = %order.id, version = %order.version, "update staged; draining");
    // Held from here through the swap, and given back with the plan: the
    // node drains until the restart closes it.
    let draining = Draining::begin(&order.version, drain_bound());
    progress(NodeUpdateState::Draining, &UpdateProgress::draining(None));
    let drained = tokio::select! {
        biased;
        () = cancel.cancelled() => false,
        () = saying(NodeUpdateState::Draining, report, drain) => true,
    };
    // Called off while it drained, or just as the drain ended: the turns
    // that run are left as they are, and nothing is swapped.
    if !drained || !cancel.commit() {
        drop(draining);
        drop(staged);
        return called_off(ctx, order, report, NodeUpdateState::Draining);
    }
    // Committed: only now does the manifest raise the trust state's floor.
    if let Err(failure) = staged.take_into_trust() {
        drop(draining);
        tracing::warn!(id = %order.id, %failure, "update not swapped: the trust state could not be saved");
        report(NodeUpdateState::Failed, Some(&failure));
        return None;
    }
    draining.swapping();
    progress(NodeUpdateState::Swapping, &UpdateProgress::at(UpdateStage::Restarting));
    report(NodeUpdateState::Swapping, None);
    match swap(ctx, order, &staged) {
        Ok(pending) => Some((restart_after_swap(ctx, &pending), draining)),
        Err(failure) => {
            drop(draining);
            tracing::warn!(id = %order.id, %failure, "update not swapped");
            report(NodeUpdateState::Failed, Some(&failure));
            None
        }
    }
}

/// What the node drains for, from the drain's start until the restart
/// closes it ([`Draining`]).
static DRAINING: Mutex<Option<Drain>> = Mutex::new(None);
/// The update under way, if any: its order's id, and what calls it off
/// until it commits to its swap ([`Cancel`]). Held from the order until
/// the update ends; one that swapped holds it until the restart.
static ACTIVE: Mutex<Option<(String, Cancel)>> = Mutex::new(None);
static RESTART: Mutex<Option<Restart>> = Mutex::new(None);

/// Held by each test that has the node drain, or looks at whether it does:
/// the drain is the process's.
#[cfg(test)]
pub(crate) fn one_drain() -> &'static tokio::sync::Mutex<()> {
    static ONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    &ONE
}

/// The node said to drain, for a test elsewhere in the node.
#[cfg(test)]
pub(crate) fn drain_for_test(version: &str) -> Draining {
    Draining::begin(version, Duration::from_secs(600))
}

fn drain_now() -> std::sync::MutexGuard<'static, Option<Drain>> {
    DRAINING.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The node is waiting for its turns to end before it swaps, or swaps.
pub fn draining() -> bool {
    drain_now().is_some()
}

/// Why an integration order is refused now for the update under way, if it
/// is: only once no turn or job holds the drain any more (or its time is
/// over), until the restart. While turns or jobs still run, which may take
/// minutes, orders go on being taken. One update called off takes them again.
pub fn integration_refusal() -> Option<String> {
    let drain = drain_now();
    let drain = drain.as_ref()?;
    (drain.refuse_integrations || drain.until.is_none()).then(|| crate::integrations::restarting_refusal(&drain.version))
}

/// Why even an order that only ends a run already made is refused now for the
/// update under way, if it is (`integrations::ends_a_run`): once the binary is
/// being swapped, until the restart. The drain waits for what it reads.
pub fn swap_refusal() -> Option<String> {
    let drain = drain_now();
    let drain = drain.as_ref()?;
    drain.until.is_none().then(|| crate::integrations::restarting_refusal(&drain.version))
}

/// Has the drain under way, if any, refuse integration orders or take them.
fn refuse_integrations(refuse: bool) {
    if let Some(drain) = drain_now().as_mut() {
        drain.refuse_integrations = refuse;
    }
}

/// How the drain under way stands, for whoever a job is refused to
/// ([`crate::jobs::arrival_refusal`]): the version it is for, the
/// `active_turns`, `running_jobs` and `running_integrations` it waits on, and
/// how long it may still take. None while the node does not drain.
pub fn draining_detail(active_turns: usize, running_jobs: usize, running_integrations: usize) -> Option<String> {
    let drain = drain_now();
    let drain = drain.as_ref()?;
    let left = drain.until.map(|until| until.saturating_duration_since(tokio::time::Instant::now()));
    Some(drain_said(&drain.version, left, active_turns, running_jobs, running_integrations))
}

/// [`draining_detail`]'s words, `left` being how long the drain may still
/// take: None once the binary is being swapped. Integration calls are named
/// only while some run.
fn drain_said(version: &str, left: Option<Duration>, active_turns: usize, running_jobs: usize, running_integrations: usize) -> String {
    let Some(left) = left else { return format!("swapping to {version}; restarting momentarily") };
    let counted = |count: usize, what: &str| format!("{count} {what}{}", if count == 1 { "" } else { "s" });
    let left = match left.as_secs() {
        _ if left.is_zero() => "restart imminent".to_owned(),
        0..60 => "<1m left".to_owned(),
        secs => format!("up to ~{}m left", secs.saturating_add(30) / 60),
    };
    let integrations = if running_integrations == 0 { String::new() } else { format!(", {}", counted(running_integrations, "integration call")) };
    format!("draining for {version} (waiting on {}, {}{integrations}; {left}; check record_rows nodes)", counted(active_turns, "active turn"), counted(running_jobs, "job"))
}

fn active() -> std::sync::MutexGuard<'static, Option<(String, Cancel)>> {
    ACTIVE.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// What [`begin`] found.
#[derive(Debug)]
pub enum Begun {
    /// The order is the node's to run now, stopped by this.
    Started(Cancel),
    /// The same order is under way already: said again, it does nothing twice.
    Again,
    /// Another order is under way, by its id.
    Busy(String),
}

/// Take order `id` as the update under way, unless one is already.
pub fn begin(id: &str) -> Begun {
    let mut active = active();
    match active.as_ref() {
        Some((held, _)) if held == id => Begun::Again,
        Some((held, _)) => Begun::Busy(held.clone()),
        None => {
            let cancel = Cancel::new();
            *active = Some((id.to_owned(), cancel.clone()));
            Begun::Started(cancel)
        }
    }
}

/// Order `id` is over without a restart: another may be taken.
pub fn end(id: &str) {
    let mut active = active();
    if active.as_ref().is_some_and(|(held, _)| held == id) {
        *active = None;
    }
}

/// The order under way, if any.
pub fn active_order() -> Option<String> {
    active().as_ref().map(|(id, _)| id.clone())
}

/// What a cancel came to ([`cancel`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cancelled {
    /// The order under way is called off: it says `current` itself once
    /// it has stopped.
    Stopped,
    /// No update is under way.
    Idle,
    /// Another order is under way: it goes on.
    Another,
    /// The order committed to its swap: too late.
    Committed,
}

/// `HubFrame::UpdateCancel`: call off order `id` if it is the one under way
/// and has not committed to its swap. An idle node, another order's id, or
/// an update already swapping is passed over.
pub fn cancel(id: &str) -> Cancelled {
    let cancel = match active().as_ref() {
        Some((held, cancel)) if held == id => cancel.clone(),
        Some((held, _)) => {
            tracing::info!(cancel = %id, under_way = %held, "update: a cancel of another order; passed over");
            return Cancelled::Another;
        }
        None => {
            tracing::debug!(cancel = %id, "update: a cancel with no update under way");
            return Cancelled::Idle;
        }
    };
    if cancel.cancel() {
        Cancelled::Stopped
    } else {
        tracing::info!(cancel = %id, "update: a cancel after the swap began; passed over");
        Cancelled::Committed
    }
}

/// [`cancel`], and what the node answers: `current` under `id` when no
/// update is under way (it stopped already, and its word of it may have
/// been lost to a hub's restart or a new connection). Nothing for another
/// order's id or a committed swap, and nothing here for one it stops: the
/// update says `current` itself once it has.
pub fn cancel_reply(id: &str) -> Option<UpdateReport> {
    (cancel(id) == Cancelled::Idle).then(|| UpdateReport { id: id.to_owned(), version: version().to_owned(), state: NodeUpdateState::Current, error: None, code: None, progress: None })
}

/// Lets go of the update under way when dropped, unless disarmed: an update
/// that ends without a restart, by a return or a panic, never holds the
/// node busy.
struct Ending(Option<String>);

impl Drop for Ending {
    fn drop(&mut self) {
        if let Some(id) = self.0.take() {
            end(&id);
        }
    }
}

/// `HubFrame::Update`.
pub fn take(node: &Arc<Node>, order: UpdateOrder) {
    let cancel = match begin(&order.id) {
        Begun::Started(cancel) => cancel,
        Begun::Again => return,
        Begun::Busy(id) => {
            let busy = fail("busy", format!("update {id} is under way"));
            node.link.send(NodeFrame::UpdateState(report_of(&order, NodeUpdateState::Failed, Some(&busy))));
            return;
        }
    };
    let node = node.clone();
    tokio::spawn(async move {
        let ctx = Ctx::of(&node);
        let mut ending = Ending(Some(order.id.clone()));
        let sayer = Sayer::default();
        let report = |state: NodeUpdateState, failure: Option<&Failure>| node.link.send(NodeFrame::UpdateState(sayer.report(&order, state, failure)));
        let progress = |state: NodeUpdateState, progress: &UpdateProgress| {
            if let Some(report) = sayer.progress(&order, state, progress) {
                node.link.send(NodeFrame::UpdateState(report));
            }
        };
        let turns = |running: usize| progress(NodeUpdateState::Draining, &UpdateProgress::draining(Some(u32::try_from(running).unwrap_or(u32::MAX))));
        // Drained, then the computer-use driver is stopped before the app
        // is swapped: none is left running from the old app once it is
        // moved aside, where macOS no longer charges what it does to Pill
        // Node. Called off after, it starts again at the next call.
        let drain = async {
            drain_counting(&node, drain_bound(), &turns).await;
            node.shared.cua.stop_driver("the node is about to update").await;
        };
        let held = run_cancellable_holding(&ctx, &order, &report, &progress, drain, &cancel).await;
        // Swapped: held until the restart. Otherwise `ending` lets go. The
        // node still drains until the restart has closed it: a remote
        // command sent between the two is refused, never taken and cut. Any
        // other job sent then is taken, and cut by the restart.
        if let Some((plan, draining)) = held {
            ending.0 = None;
            request_restart(&node, plan, format!("the machine is restarting on version {}", order.version));
            drop(draining);
        }
    });
}

/// What the hub hears of an order's state: the code for its screens, the
/// node's own words for its log.
pub fn report_of(order: &UpdateOrder, state: NodeUpdateState, failure: Option<&Failure>) -> UpdateReport {
    UpdateReport { id: order.id.clone(), version: order.version.clone(), state, error: failure.map(Failure::to_string), code: failure.map(Failure::kind), progress: None }
}

/// What one update under way says to the hub: each report of a state
/// carries the progress last said in that same state (so the 30 s word
/// that it is still at it never drops it), and a state's report never
/// carries another state's progress.
#[derive(Debug, Default)]
pub struct Sayer {
    said: Mutex<Sent>,
}

/// What a [`Sayer`] has said: the state last reported, and the progress
/// last said, with its state.
#[derive(Debug, Default)]
struct Sent {
    reported: Option<NodeUpdateState>,
    latest: Option<(NodeUpdateState, UpdateProgress)>,
}

impl Sayer {
    fn said(&self) -> std::sync::MutexGuard<'_, Sent> {
        self.said.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The report of `state`, with the progress last said in it.
    pub fn report(&self, order: &UpdateOrder, state: NodeUpdateState, failure: Option<&Failure>) -> UpdateReport {
        let mut said = self.said();
        said.reported = Some(state);
        let progress = said.latest.as_ref().filter(|(of, _)| *of == state).map(|(_, progress)| progress.clone());
        UpdateReport { progress, ..report_of(order, state, failure) }
    }

    /// The report of `progress` in `state`, kept for the reports after it.
    /// None when it says nothing new, or when `state` is not yet reported:
    /// then the state's own first report carries it (a drain's or a swap's
    /// first stage is said with the state, never as a frame of its own).
    pub fn progress(&self, order: &UpdateOrder, state: NodeUpdateState, progress: &UpdateProgress) -> Option<UpdateReport> {
        let mut said = self.said();
        if said.latest.as_ref().is_some_and(|(of, was)| *of == state && was == progress) {
            return None;
        }
        said.latest = Some((state, progress.clone()));
        (said.reported == Some(state)).then(|| UpdateReport { progress: Some(progress.clone()), ..report_of(order, state, None) })
    }
}

/// How often a drain may say a changed count of the turns it waits for:
/// turns that come and go while it drains never make a frame each.
pub const TURNS_EVERY: Duration = Duration::from_secs(1);

/// Decides when a drain says its count of turns ([`TURNS_EVERY`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TurnsGate {
    /// When it last said, and the count it said; None before the first.
    said: Option<(Duration, usize)>,
}

impl TurnsGate {
    /// Whether `running` at `now` (since the drain began) is to be said; if
    /// so it is taken as said. The first count is always said, the same
    /// count never twice, a changed one once [`TURNS_EVERY`] has passed.
    pub fn due(&mut self, running: usize, now: Duration) -> bool {
        let due = match self.said {
            None => true,
            Some((_, said)) if said == running => false,
            Some((at, _)) => now.saturating_sub(at) >= TURNS_EVERY,
        };
        if due {
            self.said = Some((now, running));
        }
        due
    }
}

/// Wait for the node's running turns, the agents its harnesses run in the
/// background, and the jobs and integration calls running here, to end, up
/// to `bound`.
pub async fn drain(node: &Arc<Node>, bound: Duration) {
    drain_counting(node, bound, &|_| {}).await;
}

/// [`drain`], telling `turns` how much work still runs: the threads that
/// still work ([`Node::active_work_count`]: a turn running, or background
/// agents of a harness's own; never commands left running alone), the
/// jobs running here ([`crate::jobs::running_count`]: a remote command a
/// thread elsewhere waits on) and the integration calls not answered yet, or
/// whose large output is not read yet
/// ([`crate::integrations::unfinished_count`]). The first count at once, then a changed one
/// at most every [`TURNS_EVERY`] (never the zero it ends on, which the next
/// state says).
pub async fn drain_counting(node: &Arc<Node>, bound: Duration, turns: &(dyn Fn(usize) + Sync)) {
    drain_counting_with(|| node.active_work_count(), crate::jobs::running_count, || crate::integrations::unfinished_count(&node.shared.config.data), bound, turns).await;
}

/// [`drain_counting`], the work counted by `active_work` (threads),
/// `running_jobs` (jobs) and `running_integrations` (integration calls): it
/// ends once all are zero, or at `bound`. Integration orders are taken while
/// a turn or a job runs, and refused from when none does
/// ([`integration_refusal`]): those running are waited for, and no new one
/// holds the drain up or comes in once it has ended.
pub async fn drain_counting_with(active_work: impl Fn() -> usize, running_jobs: impl Fn() -> usize, running_integrations: impl Fn() -> usize, bound: Duration, turns: &(dyn Fn(usize) + Sync)) {
    let began = tokio::time::Instant::now();
    let deadline = began + bound;
    let mut gate = TurnsGate::default();
    loop {
        let (active, jobs) = (active_work(), running_jobs());
        let over = tokio::time::Instant::now() >= deadline;
        // Before the integration calls are counted: an order that comes now
        // is counted here, or finds itself refused (it counts itself before
        // it looks, `integrations::take`), so none is begun and cut.
        refuse_integrations(over || (active == 0 && jobs == 0));
        let integrations = running_integrations();
        let running = active.saturating_add(jobs).saturating_add(integrations);
        if running == 0 {
            return;
        }
        if gate.due(running, began.elapsed()) {
            turns(running);
        }
        if over {
            tracing::warn!(active, jobs, integrations, "update: turns, background agents, jobs or integration calls still working at the drain's bound; turns are cut and resumed after the restart, background agents are cut and their threads told, jobs are cut and fail saying why, integration calls are cut and their callers told the machine went away");
            return;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

/// Stop the node as a signal would, then start it again with `plan`
/// (`main` does it once everything has stopped).
pub fn request_restart(node: &Node, plan: Restart, why: String) {
    *RESTART.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(plan);
    node.close(why);
    node.stop_asked.notify_one();
}

/// The restart asked for, if any.
pub fn take_restart() -> Option<Restart> {
    RESTART.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take()
}

pub fn restart_asked() -> bool {
    RESTART.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some()
}

/// Replace this process with `plan`. Returns only when that failed.
#[cfg(unix)]
pub fn exec(plan: &Restart) -> std::io::Error {
    use std::os::unix::process::CommandExt;
    let mut command = std::process::Command::new(&plan.exe);
    if let Some(first) = plan.argv.first() {
        command.arg0(first);
    }
    command.args(plan.argv.iter().skip(1));
    for (name, value) in &plan.env {
        command.env(name, value);
    }
    // A managed node's lifeline goes on as the new binary's standard input.
    match crate::lifeline::for_exec() {
        Some(Ok(stdin)) => {
            command.stdin(stdin);
        }
        Some(Err(err)) => return err,
        None => {}
    }
    command.exec()
}

/// Start `plan`'s guard beside the process `pid`, if it has one: true when
/// one started. One that did not is said in the log.
#[cfg(unix)]
pub fn start_guard(plan: &Restart, pid: u32) -> bool {
    if plan.guard.is_none() {
        return false;
    }
    match spawn_guard(plan, pid) {
        Ok(()) => true,
        Err(err) => {
            tracing::warn!(error = %err, "the update's guard did not start: a new binary that dies is rolled back at its next start only");
            false
        }
    }
}

/// Start the guard beside the process `pid` (this one, about to `exec`, or
/// to exit for launchd). It is nobody's child: it outlives the `exec`
/// without being left unreaped, in a session of its own, which launchd
/// does not stop with the job's process group when the job exits.
#[cfg(unix)]
pub fn spawn_guard(plan: &Restart, pid: u32) -> std::io::Result<()> {
    use std::os::unix::process::CommandExt;
    let guard = plan.guard.as_ref().ok_or_else(|| std::io::Error::other("no guard"))?;
    let mut command = std::process::Command::new(&guard.program);
    command.args(guard.args(pid)).env_remove(crate::process::MARK).stdin(std::process::Stdio::null());
    // What the guard says, and the old binary it may start, go to a log in
    // the node's folder.
    if let Ok(log) = std::fs::OpenOptions::new().create(true).append(true).open(guard.data.join(GUARD_LOG)) {
        if let Ok(again) = log.try_clone() {
            command.stdout(again);
        }
        command.stderr(log);
    }
    // The key goes only to a guard that may start the node itself: a
    // launchd job's never does.
    if !guard.supervised {
        for (name, value) in &plan.env {
            command.env(name, value);
        }
    }
    // SAFETY: fork, setsid and _exit are async-signal-safe. The child forks
    // once more and exits, so the guard is adopted and the child reaped here.
    unsafe {
        command.pre_exec(|| match libc::fork() {
            -1 => Err(std::io::Error::last_os_error()),
            0 => {
                libc::setsid();
                Ok(())
            }
            _ => libc::_exit(0),
        });
    }
    let mut child = command.spawn()?;
    child.wait()?;
    Ok(())
}

// ---------------------------------------------------------------------------
// The next start
// ---------------------------------------------------------------------------

/// What a start finds of an update.
#[derive(Debug)]
pub enum Boot {
    Normal,
    /// The new binary on trial: it must be welcomed within the deadline.
    Trial(Pending),
    /// Start this instead (the old binary, put back).
    Exec(Restart),
}

/// Called at every start, with the node's folder held.
pub fn on_start(data: &Path, running: &str) -> Boot {
    let start = start();
    let Ok(_held) = lock(data) else {
        return Boot::Normal;
    };
    // Taken at every start: it is for the next one alone.
    let reexec = take_reexec_mark(data, running) || start.reexec;
    let Some(mut pending) = read_pending(data) else {
        // A new binary that was rolled back, started again by a supervisor
        // that still had it: the old one is in its place now. Once.
        if let Some(outcome) = read_outcome(data)
            && outcome.state == NodeUpdateState::RolledBack
            && outcome.to == running
            && !reexec
            && let Ok(exe) = std::env::current_exe()
        {
            let mut plan = restart_of(&exe, start.argv.clone(), &start.secrets);
            // The version to run once more: by the variable for an
            // `exec`, by [`REEXEC_FILE`] for launchd's start.
            plan.env.push((REEXEC_VAR.into(), running.into()));
            return Boot::Exec(plan);
        }
        return Boot::Normal;
    };
    let argv = if pending.argv.is_empty() { start.argv.clone() } else { pending.argv.iter().map(OsString::from).collect() };
    // The node stopped mid-swap: what was moved goes back, and when this is
    // the new binary, the old one is started instead.
    if pending.swapping {
        let rolled = roll_back(data, &pending, &format!("the swap to {} was cut short", pending.to), FailureCode::SwapFailed);
        if rolled && pending.to == running {
            return Boot::Exec(restart_of(&pending.exe, argv, &start.secrets));
        }
        return Boot::Normal;
    }
    if pending.to == running {
        pending.boots += 1;
        let _ = write_json(&data.join(PENDING_FILE), &pending);
        if pending.boots > MAX_BOOTS {
            if roll_back(data, &pending, &format!("{} started {} times without reaching the hub", pending.to, pending.boots - 1), FailureCode::StartFailed) {
                return Boot::Exec(restart_of(&pending.exe, argv, &start.secrets));
            }
            return Boot::Normal;
        }
        tracing::info!(id = %pending.id, to = %pending.to, boots = pending.boots, "update: the new binary is on trial");
        return Boot::Trial(pending);
    }
    // The update is pending and another version runs: the new one never
    // took. The old one goes back where it was.
    roll_back(data, &pending, &format!("the node came back on {running}, not {}", pending.to), FailureCode::StartFailed);
    Boot::Normal
}

/// The trial's deadline: not welcomed by then, the update is rolled back
/// and the old binary started. Some(plan) when that is due.
pub fn trial_expired(data: &Path, id: &str, running: &str) -> Option<Restart> {
    let _held = lock(data).ok()?;
    let pending = read_pending(data).filter(|p| p.id == id && p.to == running)?;
    if !roll_back(data, &pending, &format!("{} was not welcomed by the hub within {} s", pending.to, boot_deadline().as_secs()), FailureCode::StartFailed) {
        return None;
    }
    let start = start();
    let argv = if pending.argv.is_empty() { start.argv.clone() } else { pending.argv.iter().map(OsString::from).collect() };
    Some(restart_of(&pending.exe, argv, &start.secrets))
}

/// Wait out a trial in the running node.
pub async fn watch_trial(node: Arc<Node>, pending: Pending) {
    tokio::time::sleep(boot_deadline()).await;
    if let Some(plan) = trial_expired(&node.shared.config.data, &pending.id, version()) {
        request_restart(&node, plan, format!("version {} did not reach the hub: back to {}", pending.to, pending.from));
    }
}

/// How the last update ended, for the hello. Kept until that hello is
/// welcomed ([`welcomed`]).
pub fn take_outcome(data: &Path) -> Option<UpdateOutcome> {
    read_outcome(data)
}

/// The hub welcomed a hello that said `sent`: that outcome is delivered.
/// A new binary on trial is now done: the outcome says so (for the next
/// hello) and the report returned says it at once. For an app swapped
/// whole, the old app (`PillNode.app.prev`) is removed, once the update
/// lock is let go.
pub fn welcomed(data: &Path, running: &str, sent: Option<&UpdateOutcome>) -> Option<UpdateReport> {
    let (report, old) = welcome(data, running, sent);
    if let Some(old) = old {
        remove_old_app(&old);
    }
    report
}

/// [`welcomed`], under the update lock: the outcome said and the pending
/// update gone, and an old app renamed out of the way (to a name no later
/// update takes) for its caller to remove, the lock let go. Then what waited
/// for the trial's end ([`crate::integrations::trial_over`]).
fn welcome(data: &Path, running: &str, sent: Option<&UpdateOutcome>) -> (Option<UpdateReport>, Option<PathBuf>) {
    let Ok(held) = lock(data) else { return (None, None) };
    if let Some(sent) = sent
        && read_outcome(data).as_ref() == Some(sent)
    {
        let _ = std::fs::remove_file(data.join(OUTCOME_FILE));
    }
    let Some(pending) = read_pending(data).filter(|p| p.to == running) else { return (None, None) };
    let outcome = UpdateOutcome { id: pending.id.clone(), to: pending.to.clone(), state: NodeUpdateState::Done, error: None, code: None };
    if let Err(err) = write_json(&data.join(OUTCOME_FILE), &outcome) {
        tracing::warn!(error = %err, "could not write the update's outcome");
    }
    let _ = std::fs::remove_file(data.join(PENDING_FILE));
    // The old app is no longer needed to go back to: out of the way now,
    // removed once the lock is let go, so old apps never pile up beside it.
    let mut old_app = None;
    if let Some(app) = &pending.bundle {
        let old = app_prev(app);
        if exists(&old) {
            let parent = app.parent().unwrap_or(app);
            let removing = parent.join(format!("{}{}-{}", removing_prefix(), std::process::id(), now_ms()));
            match std::fs::rename(&old, &removing) {
                Ok(()) => old_app = Some(removing),
                Err(err) => tracing::warn!(app = %old.display(), error = %err, "could not move the previous app aside to remove it"),
            }
            sync_dir(parent);
        }
    }
    tracing::info!(id = %pending.id, from = %pending.from, to = %pending.to, "update done: the hub welcomed the new binary");
    drop(held);
    crate::integrations::trial_over(data);
    (Some(UpdateReport { id: pending.id, version: pending.to, state: NodeUpdateState::Done, error: None, code: None, progress: None }), old_app)
}

fn remove_old_app(old: &Path) {
    match remove_any(old) {
        Ok(()) => {
            if let Some(parent) = old.parent() {
                sync_dir(parent);
            }
        }
        Err(err) => tracing::warn!(app = %old.display(), error = %err, "could not remove the previous app"),
    }
}

/// The welcome, as the link sees it: say done, and drop the outcome sent.
/// An old app is removed off the runtime's threads. A welcome that ends
/// this binary's trial lets it write threads' rows without their lists from
/// now on ([`contract_after_welcome`], [`crate::store::Store::allow_contract`]).
pub fn on_welcome(node: &Arc<Node>, sent: Option<&UpdateOutcome>) {
    // A binary on trial first checks what macOS may have taken from it in
    // the update (its computer-use grants, its folders' privacy prompts),
    // and says what it found before it says it is done: beside the line,
    // which reads on meanwhile. Never rolled back for it: the binary works,
    // and the old one would not answer a privacy prompt either.
    //
    // The trial ends at once, whatever the check finds (the pending update
    // gone under its lock, the old app swept): no deadline or guard can roll
    // a working binary back while it checks. Only the word that it is done
    // waits for the check.
    let checking = on_trial(&node.shared.config.data, version()) && !node.shared.in_sandbox();
    let report = finish_welcome(node, sent);
    if !checking {
        if let Some(report) = report {
            node.link.send(NodeFrame::UpdateState(report));
        }
        return;
    }
    let Some(checking) = PostUpdateCheck::begin() else {
        // A check is under way already (a line made again meanwhile): it
        // says the update done once it ends.
        if let Some(report) = report {
            node.link.send(NodeFrame::UpdateState(report));
        }
        return;
    };
    let node = node.clone();
    tokio::spawn(async move {
        let _checking = checking;
        let alerts = post_update_check(&node).await;
        finish_trial_welcome(
            alerts,
            |alert| node.link.permission_blocked(alert),
            || {
                if let Some(report) = report {
                    node.link.send(NodeFrame::UpdateState(report));
                }
            },
        );
    });
}

/// A check after an update is under way ([`on_welcome`]): a welcome on a
/// line made again meanwhile starts no second one.
static POST_UPDATE_CHECKING: AtomicBool = AtomicBool::new(false);

/// One check after an update under way: let go when dropped, a panic too.
struct PostUpdateCheck(());

impl PostUpdateCheck {
    fn begin() -> Option<PostUpdateCheck> {
        (!POST_UPDATE_CHECKING.swap(true, Ordering::AcqRel)).then_some(PostUpdateCheck(()))
    }
}

impl Drop for PostUpdateCheck {
    fn drop(&mut self) {
        POST_UPDATE_CHECKING.store(false, Ordering::Release);
    }
}

/// The welcome taken in ([`welcome`]): the trial ended, the store let
/// write rows without their lists, the old app swept. What to say of the
/// update, for the caller to send.
fn finish_welcome(node: &Node, sent: Option<&UpdateOutcome>) -> Option<UpdateReport> {
    let (report, old) = welcome(&node.shared.config.data, version(), sent);
    if contract_after_welcome(report.as_ref()) {
        node.store().allow_contract();
    }
    if let Some(old) = old {
        match tokio::runtime::Handle::try_current() {
            Ok(runtime) => drop(runtime.spawn_blocking(move || remove_old_app(&old))),
            Err(_) => remove_old_app(&old),
        }
    }
    report
}

/// Every alert a check after an update found raised (`raise`, each said to
/// the hub as it is), then the welcome finished (`finish`: the update said
/// done): the hub hears what blocks the node before it hears the update
/// went well.
pub fn finish_trial_welcome(alerts: Vec<OsPermissionAlert>, raise: impl Fn(OsPermissionAlert), finish: impl FnOnce()) {
    for alert in alerts {
        tracing::warn!(key = %alert.key, permissions = ?alert.permissions, paths = ?alert.paths, reason = %alert.reason, "update: macOS blocks something the node uses since it updated");
        raise(alert);
    }
    finish();
}

/// The most a check after an update takes ([`post_update_check`]).
pub const POST_UPDATE_CHECK_MOST: Duration = Duration::from_secs(15);

/// How long each folder's read is waited on in that check.
pub const POST_UPDATE_FOLDER_WAIT: Duration = Duration::from_secs(5);

/// What macOS may have taken from the node in its update, found within
/// [`POST_UPDATE_CHECK_MOST`]: the computer-use permissions it requires and
/// no longer has (computer use on, on macOS), and the folders macOS guards
/// that its sources and live threads read (under `/Volumes`, the home's
/// Documents, Desktop, Downloads, Library) whose read macOS now holds or
/// refuses. Each read off Tokio, all at once ([`crate::fs_probe`]).
pub async fn post_update_check(node: &Arc<Node>) -> Vec<OsPermissionAlert> {
    let at = now_ms();
    let cua = async {
        let cua = &node.shared.cua;
        if !cfg!(target_os = "macos") || !cua.status().settings.enabled {
            return None;
        }
        let _ = tokio::time::timeout(crate::cua::LOOK_WAIT + Duration::from_secs(1), cua.refresh_permissions(false)).await;
        cua_alert(&cua.status().permissions, at)
    };
    let folders = async {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let looks = guarded_folders(node, home.as_deref()).into_iter().map(|folder| async move {
            let reading = folder.clone();
            let read = crate::fs_probe::probe_bounded_async(&folder, POST_UPDATE_FOLDER_WAIT, move || crate::folders::list(&reading, &crate::folders::system).map(drop)).await;
            folder_alert_after_update(&folder, read, at)
        });
        futures::future::join_all(looks).await.into_iter().flatten().collect::<Vec<_>>()
    };
    let (cua, folders) = match tokio::time::timeout(POST_UPDATE_CHECK_MOST, async { tokio::join!(cua, folders) }).await {
        Ok(found) => found,
        Err(_) => {
            tracing::warn!("update: the check after the update did not finish in time");
            (None, Vec::new())
        }
    };
    let mut alerts: Vec<OsPermissionAlert> = cua.into_iter().collect();
    // One alert per disk or folder macOS grants for.
    for alert in folders {
        if !alerts.iter().any(|have| have.key == alert.key) {
            alerts.push(alert);
        }
    }
    alerts
}

/// The key of the alert for computer-use permissions an update lost.
pub const POST_UPDATE_CUA_KEY: &str = "post_update_cua";

/// The computer-use permissions required and not granted, as one alert
/// (`post_update_cua`); none when every one is.
pub fn cua_alert(permissions: &pill_proto::cua::CuaPermissions, at: i64) -> Option<OsPermissionAlert> {
    cua_alert_for(crate::os_alerts::host_app(), permissions, at)
}

/// [`cua_alert`], macOS naming the node `host`.
fn cua_alert_for(host: &str, permissions: &pill_proto::cua::CuaPermissions, at: i64) -> Option<OsPermissionAlert> {
    let lacking = crate::cua::lacking_permissions(permissions, "");
    if lacking.is_empty() {
        return None;
    }
    Some(OsPermissionAlert {
        key: POST_UPDATE_CUA_KEY.into(),
        active: true,
        waiting: false,
        post_update: true,
        reason: format!("since {host} updated, macOS no longer gives it {}: computer use cannot run until it is allowed again", lacking.join(", ")),
        permissions: lacking,
        paths: Vec::new(),
        host_app: Some(host.to_owned()),
        at,
    })
}

/// The folders macOS guards that the node reads now: its sources of past
/// sessions and its live threads' folders, each only once.
fn guarded_folders(node: &Node, home: Option<&Path>) -> Vec<PathBuf> {
    let mut folders: Vec<PathBuf> = Vec::new();
    if let Ok(sources) = node.sessions.sources() {
        folders.extend(sources.into_iter().map(|(source, _)| crate::sessions::expand(&source)));
    }
    folders.extend(live_folders(node.store()));
    only_guarded(folders, home)
}

/// The folders the live threads work in, and the repositories their
/// worktrees are made from (on a disk under `/Volumes`, say: a worktree's
/// `.git` is read there).
pub(crate) fn live_folders(store: &crate::store::Store) -> Vec<PathBuf> {
    let mut folders = Vec::new();
    for thread in store.live_thread_ids().unwrap_or_default() {
        if let Ok(Some(row)) = store.thread(&thread) {
            folders.push(PathBuf::from(row.folder));
        }
        if let Ok(Some(worktree)) = store.worktree(&thread) {
            folders.push(PathBuf::from(worktree.repo_root));
        }
    }
    folders
}

/// Of `folders`, those macOS guards, each once.
fn only_guarded(mut folders: Vec<PathBuf>, home: Option<&Path>) -> Vec<PathBuf> {
    let mut seen = std::collections::HashSet::new();
    folders.retain(|folder| crate::fs_probe::tcc_sensitive(folder, home) && seen.insert(crate::fs_probe::normalize(folder)));
    folders
}

/// The alert for a folder read in the check after an update: held past its
/// wait (a prompt open), refused, or interrupted (`tccd` not answering);
/// none when it was read, or is simply not there.
pub fn folder_alert_after_update(folder: &Path, read: Result<std::io::Result<()>, crate::fs_probe::ProbeTimedOut>, at: i64) -> Option<OsPermissionAlert> {
    folder_alert_after_update_for(crate::os_alerts::host_app(), folder, read, at)
}

/// [`folder_alert_after_update`], macOS naming the node `host`.
fn folder_alert_after_update_for(host: &str, folder: &Path, read: Result<std::io::Result<()>, crate::fs_probe::ProbeTimedOut>, at: i64) -> Option<OsPermissionAlert> {
    let (waiting, reason) = match read {
        Ok(Ok(())) => return None,
        Ok(Err(err)) if err.kind() == std::io::ErrorKind::NotFound => return None,
        Ok(Err(err)) if err.kind() == std::io::ErrorKind::PermissionDenied || err.kind() == std::io::ErrorKind::Interrupted || err.raw_os_error() == Some(1) => {
            (false, format!("since {host} updated, macOS refuses it the folder {} ({err})", folder.display()))
        }
        Ok(Err(_)) => return None,
        Err(held) if held.pending.is_some() => (true, format!("since {host} updated, reading the folder {} waits on a macOS privacy prompt on this machine", folder.display())),
        Err(_) => return None,
    };
    let mut alert = crate::os_alerts::folder_alert_for(host, folder, waiting, reason, at);
    alert.post_update = true;
    Some(alert)
}

/// Whether `running` is a new binary still on trial: an update to it is
/// pending, not yet welcomed by the hub.
pub fn on_trial(data: &Path, running: &str) -> bool {
    read_pending(data).is_some_and(|pending| pending.to == running)
}

/// Whether a binary may write threads' rows without their lists from its
/// start: a binary rolled back to (L4, L4b) reads a row alone, so only on
/// positive evidence that this one is past its trial. Not when it started
/// on trial (`booted_on_trial`: [`Boot::Trial`], allowed once welcomed,
/// [`contract_after_welcome`]), nor while an update to it is pending, nor
/// when the last update's outcome says it was itself rolled back (a
/// supervisor that started it again, the old binary not yet in its place).
pub fn contract_at_start(data: &Path, running: &str, booted_on_trial: bool) -> bool {
    if booted_on_trial || on_trial(data, running) {
        return false;
    }
    !read_outcome(data).is_some_and(|outcome| outcome.state == NodeUpdateState::RolledBack && outcome.to == running)
}

/// Whether a welcome lets a binary write threads' rows without their
/// lists: only one that ended its trial (`report`, from [`welcomed`]: the
/// pending update named this binary and was removed under the update lock,
/// so no rollback can follow it). Never a welcome after a trial ended any
/// other way: a deadline or a guard that rolled it back removes the pending
/// update too, and the binary may still be running, and dialling, while the
/// old one is put back.
pub fn contract_after_welcome(report: Option<&UpdateReport>) -> bool {
    report.is_some_and(|report| report.state == NodeUpdateState::Done)
}

// ---------------------------------------------------------------------------
// The guard
// ---------------------------------------------------------------------------

/// `pill-node update-guard --data <dir> --pid <pid> --id <update> --deadline-ms <ms>`:
/// the old binary, beside the new one. When the process `pid` dies, or
/// outlives the deadline without being welcomed, and the update is still
/// pending, it rolls the update back, and when no node holds the folder
/// any more it starts the old binary itself.
#[cfg(unix)]
pub fn guard_main(args: &[String]) -> i32 {
    let mut data = None;
    let mut pid = None;
    let mut id = None;
    let mut deadline = boot_deadline();
    let mut supervised = false;
    let mut label = None;
    let mut launchctl = PathBuf::from(LAUNCHCTL);
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--data" => data = it.next().map(PathBuf::from),
            "--pid" => pid = it.next().and_then(|p| p.parse::<i32>().ok()),
            "--id" => id = it.next().cloned(),
            "--deadline-ms" => deadline = it.next().and_then(|p| p.parse().ok()).map(Duration::from_millis).unwrap_or(deadline),
            "--supervised" => supervised = true,
            "--launchd-label" => label = it.next().cloned(),
            "--launchctl" => launchctl = it.next().map(PathBuf::from).unwrap_or(launchctl),
            _ => {}
        }
    }
    let (Some(data), Some(pid), Some(id)) = (data, pid, id) else {
        eprintln!("pill-node update-guard --data <dir> --pid <pid> --id <update> --deadline-ms <ms> [--supervised [--launchd-label <label>] [--launchctl <path>]]");
        return 2;
    };
    if supervised {
        return guard_supervised(&data, pid, &id, deadline, label.as_deref(), &launchctl);
    }
    let until = std::time::Instant::now() + deadline + GUARD_GRACE;
    loop {
        std::thread::sleep(Duration::from_millis(200));
        let Ok(held) = lock(&data) else { return 1 };
        let Some(pending) = read_pending(&data).filter(|p| p.id == id) else {
            return 0;
        };
        let alive = crate::process::alive(pid);
        if alive && std::time::Instant::now() < until {
            continue;
        }
        // Reinstalled by hand since: not the guard's to stop or undo.
        if let Some(name) = replaced(&pending) {
            drop_replaced(&data, &pending, &name);
            return 0;
        }
        let why = if alive {
            drop(held);
            crate::process::end(&[pid], Duration::from_secs(3));
            let _held = lock(&data);
            if read_pending(&data).filter(|p| p.id == id).is_none() {
                return 0;
            }
            if !roll_back(&data, &pending, &format!("{} was not welcomed by the hub within {} s; the guard stopped it", pending.to, deadline.as_secs()), FailureCode::StartFailed) {
                return 0;
            }
            "stopped"
        } else {
            let rolled = roll_back(&data, &pending, &format!("{} exited before the hub welcomed it", pending.to), FailureCode::StartFailed);
            drop(held);
            if !rolled {
                return 0;
            }
            "exited"
        };
        // A node its hub manages (`run --exit-with-parent`) is the hub's to
        // start again: only the hub has its lifeline, and a node started
        // here would hold the folder against the hub's own start.
        if pending.argv.iter().any(|arg| arg == crate::lifeline::FLAG) {
            eprintln!("pill-node update-guard: the new binary {why}; {} is back, for the hub that manages this node to start again", pending.exe.display());
            return 0;
        }
        // A supervisor may have started the node again already: then it is
        // that start's to run (and it finds the outcome).
        std::thread::sleep(Duration::from_secs(1));
        match crate::process::hold_folder(&data) {
            Ok(folder) => {
                drop(folder);
                eprintln!("pill-node update-guard: the new binary {why}; starting {} again", pending.exe.display());
                let argv: Vec<OsString> = pending.argv.iter().map(OsString::from).collect();
                let err = exec(&Restart { exe: pending.exe.clone(), argv, env: Vec::new(), guard: None });
                eprintln!("pill-node update-guard: {}: {err}", pending.exe.display());
                return 1;
            }
            Err(_) => return 0,
        }
    }
}

/// The guard of a node launchd starts again
/// ([`RestartStrategy::ExitForSupervisor`]). The process `pid`, the old
/// node, exits on purpose, and launchd starts the new binary in a process
/// of its own: that exit is no failure. Only the deadline is: the update
/// still pending past it, every `.prev` goes back and launchd is asked to
/// start the job again (`kickstart -k`, which also stops a new binary that
/// hangs); without a label, or when launchd refuses, the process holding
/// the node's folder is stopped for launchd to start again. The guard never starts a node
/// itself: one it started would be no launchd job, and would hold the
/// folder against launchd's. When nothing is started within [`KICK_AFTER`]
/// of the old node's exit (a job kept alive only after a failure), launchd
/// is asked to start the job, once.
#[cfg(unix)]
fn guard_supervised(data: &Path, pid: i32, id: &str, deadline: Duration, label: Option<&str>, launchctl: &Path) -> i32 {
    let until = std::time::Instant::now() + deadline + GUARD_GRACE;
    let mut gone: Option<std::time::Instant> = None;
    let mut kicked = false;
    loop {
        std::thread::sleep(Duration::from_millis(200));
        let Ok(held) = lock(data) else { return 1 };
        let Some(pending) = read_pending(data).filter(|p| p.id == id) else {
            return 0;
        };
        let now = std::time::Instant::now();
        if now < until {
            drop(held);
            if !crate::process::alive(pid) {
                let gone = *gone.get_or_insert(now);
                if !kicked && now >= gone + KICK_AFTER && let Some(label) = label {
                    kicked = true;
                    // Nothing when launchd has started it already.
                    match launchd_kickstart(launchctl, label, false) {
                        Kicked::Done => eprintln!("pill-node update-guard: asked launchd to start {label}"),
                        Kicked::Refused(why) | Kicked::Unknown(why) => eprintln!("pill-node update-guard: could not ask launchd to start {label}: {why}"),
                    }
                }
            }
            continue;
        }
        // Reinstalled by hand since: not the guard's to stop or undo.
        if let Some(name) = replaced(&pending) {
            drop_replaced(data, &pending, &name);
            return 0;
        }
        if !roll_back(data, &pending, &format!("{} was not welcomed by the hub within {} s", pending.to, deadline.as_secs()), FailureCode::StartFailed) {
            return 0;
        }
        drop(held);
        eprintln!("pill-node update-guard: the new binary was not welcomed; {} is back, for launchd to start again", pending.exe.display());
        // Stopped by hand only when launchd surely did nothing: launchd may
        // have started the old binary already when `launchctl` hung.
        let refused = match label.map(|label| launchd_kickstart(launchctl, label, true)) {
            Some(Kicked::Done) => false,
            Some(Kicked::Unknown(why)) => {
                eprintln!("pill-node update-guard: {why}; the node is left to launchd");
                false
            }
            Some(Kicked::Refused(why)) => {
                eprintln!("pill-node update-guard: {why}");
                true
            }
            None => true,
        };
        if refused {
            stop_folder_holder(data);
        }
        return 0;
    }
}

/// Stop the node holding the folder, if one does, for its supervisor to
/// start again.
#[cfg(unix)]
fn stop_folder_holder(data: &Path) {
    // Free, the folder has no node, and the pid it names is stale.
    if crate::process::hold_folder(data).is_ok() {
        return;
    }
    let holder = std::fs::read_to_string(data.join("node.lock")).ok().and_then(|pid| pid.trim().parse::<i32>().ok());
    if let Some(holder) = holder.filter(|pid| *pid > 1 && *pid as u32 != std::process::id()) {
        eprintln!("pill-node update-guard: stopping the node (process {holder}) for launchd to start the old binary");
        crate::process::end(&[holder], Duration::from_secs(5));
    }
}

/// After a failed `exec` of the new binary: put the old back and start it.
#[cfg(unix)]
pub fn exec_failed(data: &Path, plan: &Restart, err: &std::io::Error) -> std::io::Error {
    tracing::error!(exe = %plan.exe.display(), error = %err, "could not start the new binary");
    if let Ok(_held) = lock(data)
        && let Some(pending) = read_pending(data)
    {
        roll_back(data, &pending, &format!("the new binary could not be started: {err}"), FailureCode::StartFailed);
    }
    let old = Restart { guard: None, ..plan.clone() };
    exec(&old)
}

#[cfg(test)]
mod bundle_tests {
    use super::*;

    #[test]
    fn a_node_inside_an_app_is_never_swapped_in_place() {
        for (exe, app) in [
            ("/Applications/PillNode.app/Contents/MacOS/pill-node", Some("/Applications/PillNode.app")),
            ("/Applications/Pill.app/Contents/MacOS/pill-node", Some("/Applications/Pill.app")),
            ("/Users/me/.local/bin/pill-node", None),
            ("/opt/Contents/MacOS/pill-node", None),
            ("/x/Thing.app/MacOS/pill-node", None),
        ] {
            assert_eq!(app_bundle_of(Path::new(exe)), app.map(PathBuf::from), "{exe}");
        }
        let refusal = in_bundle_refusal(Path::new("/Applications/Pill.app"));
        assert!(refusal.contains("Pill.app") && refusal.contains("updated whole") && refusal.contains("only PillNode.app"), "{refusal}");
        assert_eq!(fail("unsupported", refusal).kind(), FailureCode::Unsupported);
    }

    /// Only the node's own app, run as its own program, is updated whole
    /// here: `Pill.app` (the desktop app's updater's) and any other app,
    /// or another program inside `PillNode.app`, never.
    #[test]
    fn only_pillnode_app_run_as_its_node_is_updated_whole() {
        for (exe, app) in [
            ("/Users/me/.local/share/pill/PillNode.app/Contents/MacOS/pill-node", Some("/Users/me/.local/share/pill/PillNode.app")),
            ("/Applications/PillNode.app/Contents/MacOS/pill-node", Some("/Applications/PillNode.app")),
            ("/Applications/Pill.app/Contents/MacOS/pill-node", None),
            ("/Applications/Other.app/Contents/MacOS/pill-node", None),
            ("/Applications/PillNode.app/Contents/MacOS/pill-shim", None),
            ("/Users/me/.local/bin/pill-node", None),
        ] {
            assert_eq!(node_app_of(Path::new(exe)), app.map(PathBuf::from), "{exe}");
        }
        assert_eq!(app_prev(Path::new("/x/share/pill/PillNode.app")), PathBuf::from("/x/share/pill/PillNode.app.prev"));
        assert_eq!(staging_dir(Path::new("/x/share/pill/PillNode.app/Contents/MacOS/pill-node"), "1.2.3").unwrap(), PathBuf::from(format!("/x/share/pill/.pill-staging-1.2.3-{}", std::process::id())), "beside the app, never inside it");
        assert_eq!(staging_dir(Path::new("/x/bin/pill-node"), "1.2.3").unwrap(), PathBuf::from(format!("/x/bin/.pill-staging-1.2.3-{}", std::process::id())));
        assert_eq!(fail("app_signature", "").kind(), FailureCode::VerifyFailed);
    }

    /// Who signed an app, read from `codesign -dvv`; its designated
    /// requirement from `codesign -d -r-`, an ad hoc one's being commented
    /// out.
    #[test]
    fn signers_and_requirements_are_read_from_codesign() {
        let adhoc = "Executable=/a/PillNode.app/Contents/MacOS/pill-node\nIdentifier=dev.pill.node\nFormat=app bundle with Mach-O thin (arm64)\nSignature=adhoc\nInfo.plist entries=12\nTeamIdentifier=not set\n";
        assert_eq!(signer_of(adhoc), None);
        let team = "Identifier=dev.pill.node\nAuthority=Developer ID Application: Pill (ABCDE12345)\nAuthority=Developer ID Certification Authority\nAuthority=Apple Root CA\nTimestamp=11 Dec 2026\nTeamIdentifier=ABCDE12345\n";
        assert_eq!(signer_of(team), Some(Signer { team: Some("ABCDE12345".into()), authority: Some("Developer ID Application: Pill (ABCDE12345)".into()) }));
        assert_eq!(describe_signer(&signer_of(team)), "team ABCDE12345 (Developer ID Application: Pill (ABCDE12345))");
        assert_eq!(describe_signer(&None), "ad hoc");
        // A self-signed certificate: no team, yet no ad hoc signature either
        // (its designated requirement decides, not its team).
        let self_signed = "Executable=/a/PillNode.app/Contents/MacOS/pill-node\nIdentifier=dev.pill.node\nAuthority=Pill Local Signing\nSignature size=1234\nTeamIdentifier=not set\n";
        assert_eq!(signer_of(self_signed), Some(Signer { team: None, authority: Some("Pill Local Signing".into()) }));
        assert_eq!(describe_signer(&signer_of(self_signed)), "a certificate of no team (Pill Local Signing)");
        assert_eq!(signer_of("Identifier=dev.pill.node\n"), Some(Signer { team: None, authority: None }), "not ad hoc by its own words: its requirement decides");
        assert_eq!(describe_signer(&signer_of("Identifier=dev.pill.node\nTeamIdentifier=\n")), "a signature of no team");
        let dr = "designated => identifier \"dev.pill.node\" and anchor apple generic and certificate leaf[subject.OU] = ABCDE12345\n";
        assert_eq!(designated_requirement(dr).as_deref(), Some("identifier \"dev.pill.node\" and anchor apple generic and certificate leaf[subject.OU] = ABCDE12345"));
        assert_eq!(designated_requirement("# designated => cdhash H\"0123abcd\"\n"), None, "an ad hoc app's is commented out");
        let self_signed_dr = "designated => identifier \"dev.pill.node\" and certificate root = H\"0123456789abcdef0123456789abcdef01234567\"\n";
        assert_eq!(designated_requirement(self_signed_dr).as_deref(), Some("identifier \"dev.pill.node\" and certificate root = H\"0123456789abcdef0123456789abcdef01234567\""));
        assert_eq!(designated_requirement(""), None);
    }

    /// `codesign -dvv` is read from both streams at once, as macOS's says
    /// it (standard error, standard output empty) and the other way round:
    /// an ad hoc app is ad hoc whichever stream said so, never taken for a
    /// signature of no team because the other stream was empty.
    #[test]
    fn a_signer_is_read_from_both_streams_at_once() {
        let said = |err: &str, out: &str| Said { ok: true, status: "exit status: 0".into(), out: out.into(), err: err.into() };
        let adhoc = "Executable=/a/PillNode.app/Contents/MacOS/pill-node\nIdentifier=dev.pill.node\nSignature=adhoc\nTeamIdentifier=not set\n";
        assert_eq!(signer_of_said(&said(adhoc, "")), None, "macOS's shape: on standard error, nothing on standard output");
        assert_eq!(signer_of_said(&said("", adhoc)), None);
        assert_eq!(describe_signer(&signer_of_said(&said(adhoc, ""))), "ad hoc");
        let self_signed = "Identifier=dev.pill.node\nAuthority=Pill Local Signing\nSignature size=1234\nTeamIdentifier=not set\n";
        assert_eq!(signer_of_said(&said(self_signed, "")), Some(Signer { team: None, authority: Some("Pill Local Signing".into()) }));
        let team = "Identifier=dev.pill.node\nAuthority=Developer ID Application: Pill (ABCDE12345)\nTeamIdentifier=ABCDE12345\n";
        assert_eq!(signer_of_said(&said(team, "")), Some(Signer { team: Some("ABCDE12345".into()), authority: Some("Developer ID Application: Pill (ABCDE12345)".into()) }));
    }

    /// A node reached through a link into an app is refused, naming the
    /// real path; one that is no link, or a bare node's link to another
    /// bare one, is not.
    #[cfg(unix)]
    #[test]
    fn a_node_reached_through_a_link_into_an_app_is_refused() {
        let dir = std::env::temp_dir().join(format!("pill-linked-app-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let real = dir.join("real/PillNode.app/Contents/MacOS");
        std::fs::create_dir_all(&real).unwrap();
        std::fs::write(real.join("pill-node"), "x").unwrap();
        std::fs::create_dir_all(dir.join("share")).unwrap();
        std::os::unix::fs::symlink(dir.join("real/PillNode.app"), dir.join("share/PillNode.app")).unwrap();
        let why = linked_app(&dir.join("share/PillNode.app/Contents/MacOS/pill-node")).expect("a linked app is refused");
        assert!(why.contains("is a link to") && why.contains("real/PillNode.app"), "{why}");
        assert_eq!(linked_app(&real.join("pill-node")), None, "the app where it really is");
        std::fs::create_dir_all(dir.join("bin")).unwrap();
        std::os::unix::fs::symlink(real.join("pill-node"), dir.join("bin/pill-node")).unwrap();
        let why = linked_app(&dir.join("bin/pill-node")).expect("a bare node linked into an app is refused");
        assert!(why.contains("leads into an app") && why.contains("real/PillNode.app/Contents/MacOS/pill-node"), "{why}");
        std::fs::write(dir.join("bin/pill-node-real"), "x").unwrap();
        std::os::unix::fs::symlink(dir.join("bin/pill-node-real"), dir.join("bin/other")).unwrap();
        assert_eq!(linked_app(&dir.join("bin/other")), None, "a link to a bare node is the bare node's own business");
        assert_eq!(linked_app(&dir.join("bin/pill-node-real")), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A link inside the app is read by its words: relative, and never
    /// above the app's own folder.
    #[test]
    fn a_link_in_an_app_stays_inside_it() {
        for (at, target) in [
            ("Contents/Frameworks/Lib.framework/Versions/Current", "A"),
            ("Contents/Frameworks/Lib.framework/Lib", "Versions/Current/Lib"),
            ("Contents/Resources/notes.txt", "../Info.plist"),
            ("Contents/MacOS/x", "../../Contents/Info.plist"),
            ("Contents/x", "./y"),
        ] {
            assert!(link_stays_inside(Path::new(at), Path::new(target)), "{at} -> {target}");
        }
        for (at, target) in [("Contents/x", "/etc/passwd"), ("Contents/x", "../../.."), ("Contents/MacOS/x", "../../../outside"), ("x", ".."), ("Contents/x", ""), ("Contents/a/x", "../../../b/../c")] {
            assert!(!link_stays_inside(Path::new(at), Path::new(target)), "{at} -> {target}");
        }
    }

    /// A pending file from before apps were swapped whole reads as bare
    /// binaries, and one for an app keeps its app.
    #[test]
    fn a_pending_file_without_an_app_reads_as_before() {
        let old = r#"{"id":"u1","from":"0.1.0","to":"0.2.0","at":1,"boots":0,"exe":"/b/pill-node","binaries":["pill-node"],"argv":[],"placed":{},"swapping":false}"#;
        let pending: Pending = serde_json::from_str(old).unwrap();
        assert_eq!(pending.bundle, None);
        assert_eq!(pending.binaries, ["pill-node"]);
        let text = serde_json::to_string(&pending).unwrap();
        assert!(!text.contains("bundle"), "a bare pending file is written as before: {text}");
        let app = Pending { bundle: Some("/s/PillNode.app".into()), binaries: Vec::new(), ..pending };
        let back: Pending = serde_json::from_str(&serde_json::to_string(&app).unwrap()).unwrap();
        assert_eq!(back.bundle.as_deref(), Some(Path::new("/s/PillNode.app")));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The version the node reports is the one it was stamped with
    /// (`PILL_BUILD_VERSION`), else the crate's own, with no commit.
    #[test]
    fn the_version_is_the_stamped_one_else_the_crates() {
        assert_eq!(version(), env!("PILL_STAMPED_VERSION"));
        if env!("PILL_BUILD_VERSION_SET").is_empty() {
            assert_eq!(version(), env!("CARGO_PKG_VERSION"));
        }
        assert!(!version().contains('+') && !version().starts_with('v'), "{}", version());
    }

    #[test]
    fn a_sandbox_node_offers_no_self_update() {
        assert_eq!(capabilities_for(true, true), [CAP_SHIM]);
        assert_eq!(capabilities_for(false, false), [CAP_SELF_UPDATE]);
        assert_eq!(capabilities_for(false, true), [CAP_SELF_UPDATE, CAP_SHIM]);
    }

    #[test]
    fn a_node_names_its_own_release_channel_in_its_hello() {
        let stable = capabilities_on("stable", false, false);
        assert_eq!(stable, [CAP_SELF_UPDATE, "release_channel:stable"]);
        assert_eq!(pill_proto::fleet::release_channel_of(&stable), "stable");
        let red = capabilities_on("redpill", false, true);
        assert_eq!(pill_proto::fleet::release_channel_of(&red), "redpill");
        // A node from before channels names none: stable.
        assert_eq!(pill_proto::fleet::release_channel_of(&capabilities_for(false, true)), "stable");
    }

    #[test]
    fn the_relay_is_on_the_hubs_own_address_and_only_it_gets_the_key() {
        assert_eq!(artifact_url("ws://10.0.0.2:7100/node", "/fleet/artifact/x.tar.gz").unwrap(), ("http://10.0.0.2:7100/fleet/artifact/x.tar.gz".into(), true));
        assert_eq!(artifact_url("wss://hub.example", "/a").unwrap(), ("https://hub.example/a".into(), true));
        assert!(artifact_url("wss://hub.example/n", "https://HUB.example/a").unwrap().1);
        assert!(!artifact_url("wss://hub.example", "https://releases.pill.dev/a").unwrap().1);
        assert_eq!(artifact_url("unix:/run/pill/hub.sock", "/a").unwrap_err().code, "unreachable_relay");
        assert_eq!(artifact_url("ws://h:1", "relative").unwrap_err().code, "malformed");
    }

    /// A staged file on another file system is copied and forced to disk,
    /// a read-only one too: Windows copies the attribute, and flushes no
    /// handle that cannot write. One already there is written over.
    #[test]
    fn a_staged_file_is_copied_and_forced_to_disk_even_when_read_only() {
        let dir = std::env::temp_dir().join(format!("pill-node-copy-sync-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for read_only in [false, true] {
            let (from, to) = (dir.join(format!("from-{read_only}")), dir.join(format!("to-{read_only}")));
            std::fs::write(&from, b"the new node").unwrap();
            std::fs::write(&to, b"an older and longer node").unwrap();
            let mut permissions = std::fs::metadata(&from).unwrap().permissions();
            permissions.set_readonly(read_only);
            std::fs::set_permissions(&from, permissions).unwrap();
            copy_and_sync(&from, &to).unwrap();
            assert_eq!(std::fs::read(&to).unwrap(), b"the new node", "read-only: {read_only}");
            assert_eq!(std::fs::metadata(&from).unwrap().permissions().readonly(), read_only, "the staged file is left as it was");
            #[cfg(windows)]
            assert!(!std::fs::metadata(&to).unwrap().permissions().readonly(), "the copy may be written, renamed over and removed");
        }
        assert!(copy_and_sync(&dir.join("gone"), &dir.join("nothing")).is_err());
        // A folder's sync never fails the swap, whether it is there or not.
        sync_dir(&dir);
        sync_dir(&dir.join("gone"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_the_nodes_own_binaries_are_ever_swapped() {
        for name in ["pill-node", "pill-shim", "pill", "pill-zoho-cliq", "pill-dropbox-sign", "pill-quickbooks", "pill-printenv", "pill-node.exe", "pill-shim.exe", "pill.exe", "pill-zoho-cliq.exe", "pill-dropbox-sign.exe", "pill-quickbooks.exe", "pill-printenv.exe"] {
            assert!(swappable(name), "{name}");
        }
        for name in ["pill-hub", "pill-hub.exe", "pill-dictation-worker", "pill-watchdog", "pill-gateway", "pill-gateway.exe", "pill-hub.prev", "pill-node.prev", "pill-release", ""] {
            assert!(!swappable(name), "{name}");
        }
    }

    #[test]
    fn the_whole_node_runtime_is_swapped_and_nothing_of_the_hubs() {
        for (name, mode) in [
            ("pill-vm-krun", 0o755),
            ("pill-vm-darwin", 0o755),
            ("pill-vm-net", 0o755),
            ("pill-vm-net.exe", 0o755),
            ("LICENSES-pill-vm-net.txt", 0o644),
            ("lib/libkrun.1.dylib", 0o755),
            ("lib/libkrun.so.1", 0o755),
            ("pill-vm-krun.exe", 0o755),
            ("krun.dll", 0o755),
            ("libkrunfw.dll", 0o755),
            ("lib/LICENSE-libkrun", 0o644),
            ("lib/NOTICE-libkrun", 0o644),
            ("cua/cua-driver", 0o755),
            ("cua/cua-cursor-theme", 0o755),
            ("cua/LICENSE-cua-driver", 0o644),
            ("cua/THIRD_PARTY_NOTICES-cua-driver.md", 0o644),
        ] {
            assert_eq!(runtime_mode(name), Some(mode), "{name}");
        }
        for name in [
            "pill-sandbox-boat",
            "pill-sandbox-instabox",
            "pill-sandbox-daytona",
            "pill-sandbox-e2b",
            "pill-sandbox-boxd",
            "pill-sandbox-sprites",
            "pill-sandbox-modal",
            "pill-sandbox-blaxel",
            "pill-sandbox-morph",
            "pill-telegram",
            "pill-whatsapp",
            "pill-sendblue",
            "pill-linq",
            "pill-photon",
            "LICENSE",
            "README.md",
            "LICENSES-pill-vm-net.txt.exe",
            "lib/LICENSE-libkrun.exe",
            "lib/libkrun.so",
            "lib/libkrun.dylib",
            "lib/krun.dll",
            "lib/pill-node",
            "cua/pill-node",
            "cua/cua-driver.prev",
            "app/index.html",
            "plugins/telegram/pill-plugin.json",
            "PillNode.app/Contents/MacOS/pill-node",
            "share/pill/cua/cua-driver",
            "lib/",
            "cua",
        ] {
            assert!(!swappable(name), "{name}");
        }
        assert!(only_where_present("pill") && only_where_present("pill.exe"));
        assert!(!only_where_present("pill-node") && !only_where_present("pill-vm-krun") && !only_where_present("cua/cua-driver"));
    }

    #[test]
    fn each_runtime_file_has_its_place_cua_driver_in_share_never_beside_the_node() {
        let dir = Path::new("/home/me/.local/bin");
        assert_eq!(runtime_target(dir, "pill-node"), PathBuf::from("/home/me/.local/bin/pill-node"));
        assert_eq!(runtime_target(dir, "pill-vm-krun"), PathBuf::from("/home/me/.local/bin/pill-vm-krun"));
        assert_eq!(runtime_target(dir, "lib/libkrun.so.1"), PathBuf::from("/home/me/.local/bin/lib/libkrun.so.1"));
        assert_eq!(runtime_target(dir, "cua/cua-driver"), PathBuf::from("/home/me/.local/share/pill/cua/cua-driver"));
        // Where `cua::discover` looks for it, from the node's own folder.
        assert_eq!(runtime_target(Path::new("/home/me/.pill/bin"), "cua/LICENSE-cua-driver"), PathBuf::from("/home/me/.pill/share/pill/cua/LICENSE-cua-driver"));
        let at = Path::new("/b/lib/libkrun.so.1");
        assert_eq!(prev_of(at), PathBuf::from("/b/lib/libkrun.so.1.prev"));
        assert_eq!(incoming_of(at), PathBuf::from("/b/lib/.libkrun.so.1.pill-new"));
    }

    /// A pending file from before the runtime's helpers were added (no
    /// `added`) reads as one that added nothing, a swap that added nothing
    /// writes no `added`, and one that did round-trips.
    #[test]
    fn a_pending_file_without_added_reads_as_before_and_added_round_trips() {
        let old = r#"{"id":"u1","from":"0.1.0","to":"0.2.0","at":1,"boots":0,"exe":"/b/pill-node","binaries":["pill-node","pill-shim"],"argv":[],"placed":{},"swapping":false}"#;
        let pending: Pending = serde_json::from_str(old).unwrap();
        assert!(pending.added.is_empty());
        assert!(!serde_json::to_string(&pending).unwrap().contains("added"));
        let new = Pending { binaries: vec!["cua/cua-driver".into(), "lib/libkrun.so.1".into(), "pill-node".into()], added: vec!["cua/cua-driver".into(), "lib/libkrun.so.1".into()], ..pending };
        let back: Pending = serde_json::from_str(&serde_json::to_string(&new).unwrap()).unwrap();
        assert_eq!(back, new);
    }

    #[test]
    fn each_refusal_has_its_code() {
        let kind = |code| fail(code, "").kind();
        assert_eq!(kind("busy"), FailureCode::Busy);
        assert_eq!(kind("fetch"), FailureCode::FetchFailed);
        assert_eq!(kind("unreachable_relay"), FailureCode::FetchFailed);
        for code in ["bad_signature", "unknown_key", "revoked_key", "expired", "stale_seq", "hash_mismatch", "size_mismatch", "self_check", "unsafe_path"] {
            assert_eq!(kind(code), FailureCode::VerifyFailed, "{code}");
        }
        for code in ["downgrade", "wrong_channel", "unknown_channel", "incompatible"] {
            assert_eq!(kind(code), FailureCode::Incompatible, "{code}");
        }
        assert_eq!(kind("wrong_system"), FailureCode::NoArtifact);
        assert_eq!(kind("no_artifact"), FailureCode::NoArtifact);
        assert_eq!(kind("swap"), FailureCode::SwapFailed);
        assert_eq!(kind("unwritable"), FailureCode::SwapFailed);
        assert_eq!(kind("unsupported"), FailureCode::Unsupported);
        assert_eq!(kind("io"), FailureCode::Other);
        let refused: Failure = pill_release::Error::WrongChannel { got: "beta".into(), want: "stable".into() }.into();
        assert_eq!(refused.kind(), FailureCode::Incompatible);
    }

    fn launchd_job(label: &str) -> Launch {
        Launch {
            macos: true,
            xpc_service: Some(label.into()),
            parent_pid: 1,
            own_pid: 4242,
            job_pid: Some(4242),
            argv: vec!["/Users/a/.pill/bin/pill-node".into(), "run".into()],
            sandbox: false,
            forced: None,
        }
    }

    /// A macOS node that is a launchd job's own process exits for launchd
    /// to start it again; every other node `exec`s in place as before.
    #[test]
    fn only_a_launchd_jobs_own_process_on_macos_exits_for_launchd() {
        let exits = |label: &str| RestartStrategy::ExitForSupervisor { label: Some(label.into()) };
        assert_eq!(restart_strategy_for(&launchd_job("dev.pill.node")), exits("dev.pill.node"));
        assert!(restart_strategy_for(&launchd_job("dev.pill.node")).exits());
        assert_eq!(restart_strategy_for(&Launch { xpc_service: Some(" dev.pill.node\n".into()), ..launchd_job("x") }), exits("dev.pill.node"));

        // No launchd job: no XPC_SERVICE_NAME, Terminal's `0`, an empty one.
        for xpc in [None, Some("0"), Some(""), Some("  ")] {
            let launch = Launch { xpc_service: xpc.map(str::to_owned), ..launchd_job("x") };
            assert_eq!(restart_strategy_for(&launch), RestartStrategy::ExecInPlace, "{xpc:?}");
        }
        // The variable inherited from a job by one of its children: launchd
        // is not its parent, or launchd runs the job as another process, or
        // launchd says nothing of it.
        assert_eq!(restart_strategy_for(&Launch { parent_pid: 777, ..launchd_job("dev.pill.node") }), RestartStrategy::ExecInPlace);
        assert_eq!(restart_strategy_for(&Launch { job_pid: Some(1001), ..launchd_job("dev.pill.node") }), RestartStrategy::ExecInPlace);
        assert_eq!(restart_strategy_for(&Launch { job_pid: None, ..launchd_job("dev.pill.node") }), RestartStrategy::ExecInPlace);

        // A node its hub manages keeps its lifeline: in place, whatever else.
        let mut managed = launchd_job("application.dev.pill.desktop");
        managed.argv.push(crate::lifeline::FLAG.into());
        assert_eq!(restart_strategy_for(&managed), RestartStrategy::ExecInPlace);
        managed.forced = Some("exit".into());
        assert_eq!(restart_strategy_for(&managed), RestartStrategy::ExecInPlace);
        // A sandbox's node, and every node elsewhere than macOS.
        assert_eq!(restart_strategy_for(&Launch { sandbox: true, ..launchd_job("dev.pill.node") }), RestartStrategy::ExecInPlace);
        let linux = Launch { macos: false, ..launchd_job("dev.pill.node") };
        assert_eq!(restart_strategy_for(&linux), RestartStrategy::ExecInPlace);
        assert_eq!(restart_strategy_for(&Launch { forced: Some("exit".into()), ..linux }), RestartStrategy::ExecInPlace);
    }

    #[test]
    fn the_restart_variable_decides_on_macos() {
        let job = launchd_job("dev.pill.node");
        assert_eq!(restart_strategy_for(&Launch { forced: Some("exec".into()), ..job.clone() }), RestartStrategy::ExecInPlace);
        assert_eq!(restart_strategy_for(&Launch { forced: Some(" exit ".into()), ..job.clone() }), RestartStrategy::ExitForSupervisor { label: Some("dev.pill.node".into()) });
        // Asked for, without a launchd job found: no label to ask launchd by.
        let by_hand = Launch { xpc_service: Some("0".into()), parent_pid: 300, job_pid: None, forced: Some("exit".into()), ..job.clone() };
        assert_eq!(restart_strategy_for(&by_hand), RestartStrategy::ExitForSupervisor { label: None });
        // A label inherited from another job (the node started inside it)
        // is not this node's: its guard must never kickstart that job.
        let inside = Launch { parent_pid: 4000, job_pid: None, forced: Some("exit".into()), ..job.clone() };
        assert_eq!(restart_strategy_for(&inside), RestartStrategy::ExitForSupervisor { label: None });
        let other_pid = Launch { job_pid: Some(1001), forced: Some("exit".into()), ..job.clone() };
        assert_eq!(restart_strategy_for(&other_pid), RestartStrategy::ExitForSupervisor { label: None });
        // Anything else is no say.
        assert_eq!(restart_strategy_for(&Launch { forced: Some("later".into()), ..job }), RestartStrategy::ExitForSupervisor { label: Some("dev.pill.node".into()) });
    }

    #[test]
    fn the_jobs_pid_is_read_from_launchctl_print() {
        let print = "gui/501/dev.pill.node = {\n\tactive count = 1\n\tpath = /Users/a/Library/LaunchAgents/dev.pill.node.plist\n\ttype = LaunchAgent\n\tstate = running\n\n\tprogram = /Users/a/.pill/bin/pill-node\n\truns = 1\n\tpid = 83498\n\timmediate reason = speculative\n\tlast exit code = (never exited)\n}\n";
        assert_eq!(launchd_job_pid(print), Some(83498));
        assert_eq!(launchd_job_pid("gui/501/dev.pill.node = {\n\tstate = not running\n\truns = 3\n\tlast exit code = 0\n}\n"), None);
        assert_eq!(launchd_job_pid("\tpid = (none)\n"), None);
        assert_eq!(launchd_job_pid("\tparent pid = 12\n"), None);
        assert_eq!(launchd_job_pid(""), None);
    }

    #[test]
    fn a_launchd_guard_is_told_so_and_an_exec_guard_is_as_before() {
        let mut guard = Guard { program: "/b/pill-node.prev".into(), id: "u1".into(), deadline: Duration::from_millis(90_000), data: "/d".into(), supervised: false, label: None, launchctl: None };
        let args = |guard: &Guard| guard.args(42).into_iter().map(|a| a.to_string_lossy().into_owned()).collect::<Vec<_>>();
        assert_eq!(args(&guard), ["update-guard", "--data", "/d", "--pid", "42", "--id", "u1", "--deadline-ms", "90000"]);
        guard.supervised = true;
        assert_eq!(args(&guard)[9..], ["--supervised"]);
        guard.label = Some("dev.pill.node".into());
        assert_eq!(args(&guard)[9..], ["--supervised", "--launchd-label", "dev.pill.node"]);
        guard.launchctl = Some("/t/launchctl".into());
        assert_eq!(args(&guard)[9..], ["--supervised", "--launchd-label", "dev.pill.node", "--launchctl", "/t/launchctl"]);
        // An exec guard is never told of launchd.
        guard.supervised = false;
        assert_eq!(args(&guard).len(), 9);
    }

    /// A restart after a swap whose guard started and knows the job's label
    /// asks launchd when nothing starts: 0. One after a rollback has no
    /// guard: a failure's code, which a job kept alive only after a failure
    /// starts again too.
    #[test]
    fn a_rollbacks_exit_for_launchd_is_a_failures_and_a_swaps_is_clean() {
        let mut plan = restart_of(Path::new("/b/pill-node"), Vec::new(), &[]);
        assert_eq!(supervisor_exit_code(&plan, false), SUPERVISOR_ROLLBACK_EXIT);
        assert_eq!(supervisor_exit_code(&plan, true), SUPERVISOR_ROLLBACK_EXIT);
        assert_eq!(SUPERVISOR_ROLLBACK_EXIT, 75);
        plan.guard = Some(Guard { program: "/b/pill-node.prev".into(), id: "u1".into(), deadline: Duration::from_secs(90), data: "/d".into(), supervised: true, label: Some("dev.pill.node".into()), launchctl: None });
        assert_eq!(supervisor_exit_code(&plan, true), 0);
    }

    /// A swap's guard that did not start asks launchd for nothing: the node
    /// exits with a failure's code, or a job kept alive only after a failure
    /// would be left stopped.
    #[cfg(unix)]
    #[test]
    fn a_swap_whose_guard_did_not_start_exits_with_a_failures_code() {
        let dir = std::env::temp_dir().join(format!("pill-guard-unstarted-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut plan = restart_of(Path::new("/b/pill-node"), Vec::new(), &[]);
        plan.guard = Some(Guard { program: dir.join("no-such-pill-node.prev"), id: "u1".into(), deadline: Duration::from_secs(90), data: dir.clone(), supervised: true, label: Some("dev.pill.node".into()), launchctl: None });
        let started = start_guard(&plan, std::process::id());
        let _ = std::fs::remove_dir_all(&dir);
        assert!(!started, "a guard whose program is missing is said not to start");
        assert_eq!(supervisor_exit_code(&plan, started), SUPERVISOR_ROLLBACK_EXIT);
        // No guard at all starts nothing either.
        assert!(!start_guard(&restart_of(Path::new("/b/pill-node"), Vec::new(), &[]), std::process::id()));
    }

    /// A guard that knows no launchd label (`PILL_UPDATE_RESTART=exit` on a
    /// node launchd was not found to run) never asks launchd for the start:
    /// even started, the node exits with a failure's code.
    #[test]
    fn a_swap_whose_guard_knows_no_label_exits_with_a_failures_code() {
        let ctx = |restart| Ctx { data: "/d".into(), exe: "/b/pill-node".into(), version: "1.0.0".into(), channel: "stable".into(), hub: "ws://hub".into(), node: "n1".into(), key: String::new(), sandbox: false, argv: Vec::new(), secrets: Vec::new(), restart, codesign: None, slsa: slsa::Mode::Warn };
        let pending = Pending { id: "u1".into(), from: "1.0.0".into(), to: "1.0.1".into(), at: 0, boots: 0, exe: "/b/pill-node".into(), binaries: vec!["pill-node".into()], added: Vec::new(), argv: Vec::new(), placed: BTreeMap::new(), swapping: false, bundle: None };
        let unlabelled = restart_after_swap(&ctx(RestartStrategy::ExitForSupervisor { label: None }), &pending);
        assert!(unlabelled.guard.as_ref().is_some_and(|guard| guard.supervised && guard.label.is_none()));
        assert_eq!(supervisor_exit_code(&unlabelled, true), SUPERVISOR_ROLLBACK_EXIT);
        let labelled = restart_after_swap(&ctx(RestartStrategy::ExitForSupervisor { label: Some("dev.pill.node".into()) }), &pending);
        assert_eq!(supervisor_exit_code(&labelled, true), 0);
        assert_eq!(supervisor_exit_code(&labelled, false), SUPERVISOR_ROLLBACK_EXIT);
    }

    #[cfg(unix)]
    #[test]
    fn launchd_is_asked_in_the_users_domains_and_for_root_the_systems() {
        // SAFETY: getuid has no preconditions.
        let uid = unsafe { libc::getuid() };
        let targets = launchd_targets("dev.pill.node");
        assert_eq!(targets[targets.len() - 2..], [format!("gui/{uid}/dev.pill.node"), format!("user/{uid}/dev.pill.node")]);
        assert_eq!(targets.first().map(String::as_str) == Some("system/dev.pill.node"), uid == 0, "{targets:?}");
    }

    /// A `launchctl` stand-in: `body` is the shell it runs.
    #[cfg(unix)]
    fn fake_launchctl(name: &str, body: &str) -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("pill-node-launchctl-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("launchctl");
        crate::test_files::write_executable(&path, format!("#!/bin/sh\n{body}\n"));
        (dir, path)
    }

    /// launchd confirming this process is the job's: exit. Naming another,
    /// or nothing, or not answering within the bound: exec in place, with a
    /// warning, never a wait past the bound.
    #[cfg(unix)]
    #[test]
    fn launchd_is_asked_within_a_bound_and_an_unconfirmed_job_execs_in_place_with_a_warning() {
        let launch = launchd_job("dev.pill.node");
        let exits = RestartStrategy::ExitForSupervisor { label: Some("dev.pill.node".into()) };
        let wait = Duration::from_millis(500);

        let (dir, ours) = fake_launchctl("ours", "[ \"$1\" = print ] && printf 'gui/501/dev.pill.node = {\\n\\tstate = running\\n\\tpid = 4242\\n}\\n'");
        assert_eq!(resolve_restart(launch.clone(), &ours, wait), (exits.clone(), None));
        let _ = std::fs::remove_dir_all(dir);

        let (dir, other) = fake_launchctl("other", "printf '\\tpid = 1001\\n'");
        let (strategy, warning) = resolve_restart(launch.clone(), &other, wait);
        assert_eq!(strategy, RestartStrategy::ExecInPlace);
        assert!(warning.as_deref().is_some_and(|w| w.contains("process 1001") && w.contains("exec in place")), "{warning:?}");
        let _ = std::fs::remove_dir_all(dir);

        let (dir, none) = fake_launchctl("none", "echo 'Could not find service' >&2; exit 113");
        let (strategy, warning) = resolve_restart(launch.clone(), &none, wait);
        assert_eq!(strategy, RestartStrategy::ExecInPlace);
        assert!(warning.as_deref().is_some_and(|w| w.contains("no running process")), "{warning:?}");
        let _ = std::fs::remove_dir_all(dir);

        let (dir, hangs) = fake_launchctl("hangs", "exec sleep 30");
        let started = std::time::Instant::now();
        let (strategy, warning) = resolve_restart(launch.clone(), &hangs, wait);
        assert!(started.elapsed() < Duration::from_secs(5), "waited {:?}", started.elapsed());
        assert_eq!(strategy, RestartStrategy::ExecInPlace);
        assert!(warning.as_deref().is_some_and(|w| w.contains("did not answer")), "{warning:?}");
        let _ = std::fs::remove_dir_all(dir);

        // No launchctl at all, and nothing asked where nothing could change.
        let (strategy, warning) = resolve_restart(launch.clone(), Path::new("/nonexistent/launchctl"), wait);
        assert_eq!(strategy, RestartStrategy::ExecInPlace);
        assert!(warning.is_some());
        assert_eq!(resolve_restart(Launch { parent_pid: 300, ..launch.clone() }, Path::new("/nonexistent/launchctl"), wait), (RestartStrategy::ExecInPlace, None));
        assert_eq!(resolve_restart(Launch { macos: false, ..launch.clone() }, Path::new("/nonexistent/launchctl"), wait), (RestartStrategy::ExecInPlace, None));
        assert_eq!(resolve_restart(Launch { xpc_service: Some("0".into()), ..launch }, Path::new("/nonexistent/launchctl"), wait), (RestartStrategy::ExecInPlace, None));
    }

    #[test]
    fn a_reexecution_handed_to_launchd_is_taken_by_the_next_start_once() {
        let data = std::env::temp_dir().join(format!("pill-node-reexec-mark-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        std::fs::create_dir_all(&data).unwrap();
        // Not a re-execution: nothing said.
        assert!(hand_to_supervisor(&data, &restart_of(Path::new("/b/pill-node"), Vec::new(), &[])));
        assert!(!data.join(REEXEC_FILE).exists());
        let mut plan = restart_of(Path::new("/b/pill-node"), Vec::new(), &[]);
        plan.env.push((REEXEC_VAR.into(), "0.2.0".into()));
        assert!(hand_to_supervisor(&data, &plan));
        assert!(take_reexec_mark(&data, "0.2.0"));
        assert!(!take_reexec_mark(&data, "0.2.0"), "once");
        // Another version's mark is no say for this one, and goes.
        assert!(hand_to_supervisor(&data, &plan));
        assert!(!take_reexec_mark(&data, "0.1.0"));
        assert!(!data.join(REEXEC_FILE).exists());
        // Not said (no folder to lock in): false, and the node execs instead.
        assert!(!hand_to_supervisor(&data.join("gone"), &plan));
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_release_must_take_this_node() {
        let mut manifest: Manifest = serde_json::from_value(serde_json::json!({
            "schema": 1, "channel": "stable", "version": "0.9.0", "manifest_seq": 1, "published_at": 0, "expires_at": 1,
            "root_version": 1, "protocol_range": {"min": WIRE_MIN_VERSION, "max": WIRE_VERSION}, "min_node_version": "0.1.0", "artifacts": []
        }))
        .unwrap();
        assert!(takes_this_node(&manifest, "0.1.0").is_ok());
        manifest.min_node_version = String::new();
        assert!(takes_this_node(&manifest, "0.1.0").is_ok(), "no minimum said");
        manifest.min_node_version = "0.5.0".into();
        assert_eq!(takes_this_node(&manifest, "0.4.9").unwrap_err().kind(), FailureCode::Incompatible);
        manifest.min_node_version = "0.1.0".into();
        manifest.protocol_range = pill_release::ProtocolRange { min: WIRE_VERSION + 1, max: WIRE_VERSION + 3 };
        assert_eq!(takes_this_node(&manifest, "0.1.0").unwrap_err().kind(), FailureCode::Incompatible);
        manifest.protocol_range = pill_release::ProtocolRange { min: 3, max: 2 };
        assert_eq!(takes_this_node(&manifest, "0.1.0").unwrap_err().code, "incompatible");
    }

    /// [B105] A cancel and the commit to the swap are decided under one
    /// lock: whichever comes first wins, and the other is refused.
    #[tokio::test]
    async fn a_cancel_and_the_commit_to_the_swap_never_both_win() {
        let first = Cancel::new();
        assert!(!first.is_cancelled() && !first.is_committed());
        assert!(first.cancel());
        assert!(!first.commit(), "called off first: never swapped");
        assert!(first.is_cancelled() && !first.is_committed());
        // Said once, heard by a waiter that came after.
        tokio::time::timeout(Duration::from_secs(1), first.cancelled()).await.expect("a cancel already said is heard at once");

        let late = Cancel::new();
        assert!(late.commit());
        assert!(!late.cancel(), "committed first: the cancel is passed over");
        assert!(late.is_committed() && !late.is_cancelled());
        assert!(tokio::time::timeout(Duration::from_millis(50), late.cancelled()).await.is_err(), "nothing was called off");

        // A waiter that is there before the cancel hears it.
        let waited = Cancel::new();
        let waiter = tokio::spawn({
            let waited = waited.clone();
            async move { waited.cancelled().await }
        });
        tokio::task::yield_now().await;
        assert!(waited.cancel());
        tokio::time::timeout(Duration::from_secs(1), waiter).await.expect("heard").unwrap();
    }

    /// [B105] The update under way, by its order's id: the same order said
    /// again does nothing twice, another is busy, a cancel of another id or
    /// of none is passed over, and one after the commit too. The only test
    /// here that touches the node's one update under way.
    #[test]
    fn the_update_under_way_is_called_off_by_its_own_id_alone_and_only_before_its_swap() {
        assert_eq!(cancel("upd-none"), Cancelled::Idle, "no update under way");
        let reply = cancel_reply("upd-none").expect("an idle node says current");
        assert_eq!((reply.id.as_str(), reply.state, reply.version.as_str(), reply.code, reply.error), ("upd-none", NodeUpdateState::Current, version(), None, None));
        let Begun::Started(held) = begin("upd-a") else { panic!("the first order is taken") };
        assert_eq!(active_order().as_deref(), Some("upd-a"));
        assert!(matches!(begin("upd-a"), Begun::Again));
        assert!(matches!(begin("upd-b"), Begun::Busy(id) if id == "upd-a"));
        assert_eq!(cancel("upd-b"), Cancelled::Another, "another order's id: passed over");
        assert!(cancel_reply("upd-b").is_none(), "and said nothing of");
        assert!(!held.is_cancelled());
        assert_eq!(cancel("upd-a"), Cancelled::Stopped);
        assert!(held.is_cancelled() && !held.commit());
        end("upd-b");
        assert_eq!(active_order().as_deref(), Some("upd-a"), "another order's end lets go of nothing");
        end("upd-a");
        assert!(active_order().is_none());

        let Begun::Started(swapping) = begin("upd-c") else { panic!("taken once the last one ended") };
        assert!(swapping.commit());
        assert_eq!(cancel("upd-c"), Cancelled::Committed, "the swap began: passed over");
        assert!(cancel_reply("upd-c").is_none(), "and said nothing of");
        assert!(!swapping.is_cancelled());
        end("upd-c");
        assert!(active_order().is_none());

        // An update that ends without a restart, by a panic too, lets go.
        let Begun::Started(_) = begin("upd-d") else { panic!("taken") };
        let result = std::panic::catch_unwind(|| {
            let _ending = Ending(Some("upd-d".to_owned()));
            panic!("the update panicked");
        });
        assert!(result.is_err());
        assert!(active_order().is_none(), "never held busy after a panic");
        // Disarmed (swapped): held until the restart.
        let Begun::Started(_) = begin("upd-e") else { panic!("taken") };
        {
            let mut ending = Ending(Some("upd-e".to_owned()));
            ending.0 = None;
        }
        assert_eq!(active_order().as_deref(), Some("upd-e"));
        end("upd-e");
    }

    /// A state's report carries the progress last said in it, never
    /// another state's; progress said before its state's first report waits
    /// for that report and goes with it, never as a frame of its own.
    #[test]
    fn a_states_report_carries_the_progress_last_said_in_it_and_never_anothers() {
        let order = UpdateOrder { id: "o1".into(), version: "0.2.0".into(), manifest: String::new(), signatures: Vec::new(), artifact: "a".into(), artifact_url: "/a".into(), allow_downgrade: false };
        let sayer = Sayer::default();
        assert_eq!(sayer.report(&order, NodeUpdateState::Staging, None).progress, None, "nothing said yet");
        let half = UpdateProgress::downloading(5, Some(10));
        let said = sayer.progress(&order, NodeUpdateState::Staging, &half).expect("new: said");
        assert_eq!((said.state, said.progress.as_ref()), (NodeUpdateState::Staging, Some(&half)));
        assert!(sayer.progress(&order, NodeUpdateState::Staging, &half).is_none(), "the same word twice: said once");
        // The 30 s word that it is still staging keeps it.
        assert_eq!(sayer.report(&order, NodeUpdateState::Staging, None).progress, Some(half.clone()));
        // Another state's report never carries the download.
        assert_eq!(sayer.report(&order, NodeUpdateState::Draining, None).progress, None);
        let turns = UpdateProgress::draining(Some(2));
        assert!(sayer.progress(&order, NodeUpdateState::Draining, &turns).is_some(), "draining was reported: said at once");
        assert_eq!(sayer.report(&order, NodeUpdateState::Draining, None).progress, Some(turns.clone()));
        assert_eq!(sayer.report(&order, NodeUpdateState::Staging, None).progress, None, "the staging's is gone once it drains");
        // An end carries none, though progress was said before it.
        let failed = sayer.report(&order, NodeUpdateState::Failed, Some(&fail("fetch", "gone")));
        assert_eq!((failed.progress, failed.code), (None, Some(FailureCode::FetchFailed)));
        assert!(sayer.progress(&order, NodeUpdateState::Draining, &UpdateProgress::draining(Some(1))).is_none(), "after its end, a late word of a drain makes no frame");

        // Before its state is reported: kept, not said; the state's first
        // report carries it, once.
        let sayer = Sayer::default();
        let first = sayer.report(&order, NodeUpdateState::Staging, None);
        assert_eq!(first.progress, None);
        let draining = UpdateProgress::draining(None);
        assert!(sayer.progress(&order, NodeUpdateState::Draining, &draining).is_none(), "draining not reported yet: no frame of its own");
        assert_eq!(sayer.report(&order, NodeUpdateState::Draining, None).progress, Some(draining));
        let restarting = UpdateProgress::at(UpdateStage::Restarting);
        assert!(sayer.progress(&order, NodeUpdateState::Swapping, &restarting).is_none());
        assert_eq!(sayer.report(&order, NodeUpdateState::Swapping, None).progress, Some(restarting));
        // report_of says none, as before.
        assert_eq!(report_of(&order, NodeUpdateState::Staging, None).progress, None);
    }

    #[test]
    fn a_drain_says_its_first_count_at_once_and_a_changed_one_at_most_every_second() {
        let ms = Duration::from_millis;
        let mut gate = TurnsGate::default();
        assert!(gate.due(3, ms(0)), "the first count at once");
        assert!(!gate.due(3, ms(5_000)), "the same count never twice");
        assert!(gate.due(2, ms(5_000)), "changed, a second on: said");
        assert!(!gate.due(3, ms(5_250)), "turns that come and go: held");
        assert!(!gate.due(1, ms(5_750)));
        assert!(gate.due(1, ms(6_000)), "a second on: the count now");
        // A count that flips every 250 ms for the whole drain bound says at
        // most one frame a second.
        let mut gate = TurnsGate::default();
        let said = (0..2_400u64).filter(|i| gate.due(1 + (*i as usize % 2), ms(i * 250))).count();
        assert!(said <= 601, "{said} frames over 600 s");
    }

    /// [#44028] An update's drain waits for the jobs running here (a
    /// remote command a thread elsewhere waits on) as for turns, with no
    /// turn running at all: it says the work it waits for, turns and jobs
    /// together, and ends the moment both are done.
    #[tokio::test(start_paused = true)]
    async fn a_drain_waits_for_jobs_running_with_no_turn_running() {
        let _one = one_drain().lock().await;
        use std::sync::atomic::{AtomicUsize, Ordering};
        let (work, jobs) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(1)));
        let said = Arc::new(std::sync::Mutex::new(Vec::<usize>::new()));
        let drain = {
            let (work, jobs, said) = (work.clone(), jobs.clone(), said.clone());
            tokio::spawn(async move {
                let turns = move |n: usize| said.lock().unwrap().push(n);
                drain_counting_with(|| work.load(Ordering::Acquire), || jobs.load(Ordering::Acquire), || 0, Duration::from_secs(600), &turns).await;
            })
        };
        tokio::time::sleep(Duration::from_secs(30)).await;
        assert!(!drain.is_finished(), "a drain with a job running and no turn went on to swap");
        assert_eq!(*said.lock().unwrap(), vec![1], "the job is said as work the drain waits for");
        // A turn starts beside it: turns and jobs are said together.
        work.store(2, Ordering::Release);
        tokio::time::sleep(Duration::from_secs(2)).await;
        assert_eq!(said.lock().unwrap().last(), Some(&3));
        // The turns end; the job still runs.
        work.store(0, Ordering::Release);
        tokio::time::sleep(Duration::from_secs(2)).await;
        assert!(!drain.is_finished());
        // The job ends: the drain ends at its next look.
        jobs.store(0, Ordering::Release);
        let ended = tokio::time::Instant::now();
        drain.await.unwrap();
        assert!(ended.elapsed() <= Duration::from_millis(250), "it took {:?}", ended.elapsed());
        assert!(!said.lock().unwrap().contains(&0), "the zero it ends on is never said");
    }

    /// [#44028] A job that outlives the drain's bound never holds the update
    /// up past it.
    #[tokio::test(start_paused = true)]
    async fn a_drain_ends_at_its_bound_with_a_job_still_running() {
        let _one = one_drain().lock().await;
        let began = tokio::time::Instant::now();
        drain_counting_with(|| 0, || 1, || 0, Duration::from_secs(10), &|_| {}).await;
        let took = began.elapsed();
        assert!(took >= Duration::from_secs(10) && took <= Duration::from_secs(10) + Duration::from_millis(250), "it took {took:?}");
    }

    /// What a drain waits for, set by a test as it goes, and the counts said.
    #[derive(Clone, Default)]
    struct Load {
        turns: Arc<std::sync::atomic::AtomicUsize>,
        jobs: Arc<std::sync::atomic::AtomicUsize>,
        integrations: Arc<std::sync::atomic::AtomicUsize>,
        said: Arc<std::sync::Mutex<Vec<usize>>>,
    }

    impl Load {
        fn of(turns: usize, jobs: usize, integrations: usize) -> Load {
            let load = Load::default();
            load.now(turns, jobs, integrations);
            load
        }

        fn now(&self, turns: usize, jobs: usize, integrations: usize) {
            use std::sync::atomic::Ordering::SeqCst;
            self.turns.store(turns, SeqCst);
            self.jobs.store(jobs, SeqCst);
            self.integrations.store(integrations, SeqCst);
        }

        fn drain(&self, bound: Duration) -> tokio::task::JoinHandle<()> {
            use std::sync::atomic::Ordering::SeqCst;
            let load = self.clone();
            tokio::spawn(async move {
                let said = |n: usize| load.said.lock().unwrap().push(n);
                drain_counting_with(|| load.turns.load(SeqCst), || load.jobs.load(SeqCst), || load.integrations.load(SeqCst), bound, &said).await;
            })
        }
    }

    /// An integration call in flight holds the drain with no turn and no job
    /// running, is said as work it waits for, and lets it go once answered.
    #[tokio::test(start_paused = true)]
    async fn a_drain_waits_for_an_integration_call_with_nothing_else_running() {
        let _one = one_drain().lock().await;
        let load = Load::of(0, 0, 1);
        let drain = load.drain(Duration::from_secs(600));
        tokio::time::sleep(Duration::from_secs(30)).await;
        assert!(!drain.is_finished(), "the call would be cut by the swap");
        assert_eq!(*load.said.lock().unwrap(), vec![1]);
        load.now(0, 0, 0);
        let ended = tokio::time::Instant::now();
        drain.await.unwrap();
        assert!(ended.elapsed() <= Duration::from_millis(250), "it took {:?}", ended.elapsed());
        assert_eq!(*load.said.lock().unwrap(), vec![1], "the zero it ends on is never said");
    }

    /// Integration calls go on being taken while a turn or a job holds the
    /// drain, which may take minutes; they are refused from when none does,
    /// through the swap, and taken again once the update is called off.
    #[tokio::test(start_paused = true)]
    async fn integration_calls_are_refused_only_once_no_turn_or_job_holds_the_drain() {
        let _one = one_drain().lock().await;
        assert_eq!(integration_refusal(), None, "no update under way");
        let draining = Draining::begin("0.2.0", Duration::from_secs(600));
        assert_eq!(integration_refusal(), None, "only just draining");
        let load = Load::of(1, 0, 1);
        let drain = load.drain(Duration::from_secs(600));
        let look = || tokio::time::sleep(Duration::from_secs(1));
        look().await;
        assert_eq!(integration_refusal(), None, "a turn runs");
        load.now(0, 1, 1);
        look().await;
        assert_eq!(integration_refusal(), None, "a job runs");
        load.now(0, 0, 1);
        look().await;
        assert!(!drain.is_finished(), "the call in flight is waited for");
        assert_eq!(integration_refusal(), Some(crate::integrations::restarting_refusal("0.2.0")));
        // A turn starts after all: calls are taken again meanwhile.
        load.now(1, 0, 1);
        look().await;
        assert_eq!(integration_refusal(), None);
        load.now(0, 0, 0);
        drain.await.unwrap();
        assert!(integration_refusal().is_some(), "none comes in between the drain and the swap");
        draining.swapping();
        assert!(integration_refusal().is_some());
        drop(draining);
        assert_eq!(integration_refusal(), None, "called off: taken again");
    }

    /// A call that outlives the bound never holds the update past it, and
    /// none is taken from then on, even with a turn still running.
    #[tokio::test(start_paused = true)]
    async fn a_drain_at_its_bound_refuses_integration_calls_whatever_still_runs() {
        let _one = one_drain().lock().await;
        for turns in [0, 1] {
            let _draining = Draining::begin("0.2.0", Duration::from_secs(10));
            let began = tokio::time::Instant::now();
            Load::of(turns, 0, 1).drain(Duration::from_secs(10)).await.unwrap();
            let took = began.elapsed();
            assert!(took >= Duration::from_secs(10) && took <= Duration::from_millis(10_250), "it took {took:?}");
            assert!(integration_refusal().is_some(), "{turns} turns still running");
        }
    }

    /// [B105] The drain's flag is down however the drain ends, a cancel
    /// that drops it mid-way too, and what it was for goes with it.
    #[test]
    fn the_drain_flag_is_cleared_however_the_drain_ends() {
        let _one = one_drain().blocking_lock();
        assert_eq!(draining_detail(1, 1, 0), None, "no drain under way");
        {
            let held = Draining::begin("0.2.0", Duration::from_secs(600));
            assert!(draining());
            assert_eq!(draining_detail(2, 1, 0).unwrap(), "draining for 0.2.0 (waiting on 2 active turns, 1 job; up to ~10m left; check record_rows nodes)");
            assert_eq!(draining_detail(0, 0, 1).unwrap(), "draining for 0.2.0 (waiting on 0 active turns, 0 jobs, 1 integration call; up to ~10m left; check record_rows nodes)");
            held.swapping();
            assert!(draining(), "still said to drain while it swaps");
            assert_eq!(draining_detail(2, 1, 3).unwrap(), "swapping to 0.2.0; restarting momentarily");
        }
        assert!(!draining());
        assert_eq!(draining_detail(2, 1, 0), None);
        let result = std::panic::catch_unwind(|| {
            let _draining = Draining::begin("0.2.0", Duration::from_secs(600));
            panic!("cut short");
        });
        assert!(result.is_err());
        assert!(!draining());
        assert_eq!(draining_detail(0, 0, 0), None);
    }

    /// What a refused job is told of the time a draining node has left.
    #[test]
    fn a_draining_detail_rounds_the_time_left() {
        for (left, said) in [
            (Duration::from_secs(600), "up to ~10m left"),
            (Duration::from_millis(599_900), "up to ~10m left"),
            (Duration::from_secs(370), "up to ~6m left"),
            (Duration::from_secs(60), "up to ~1m left"),
            (Duration::from_secs(59), "<1m left"),
            (Duration::from_millis(200), "<1m left"),
            (Duration::ZERO, "restart imminent"),
        ] {
            assert_eq!(drain_said("0.2.0", Some(left), 1, 0, 0), format!("draining for 0.2.0 (waiting on 1 active turn, 0 jobs; {said}; check record_rows nodes)"), "{left:?}");
        }
    }

    /// A check after an update says every blocked permission to the hub
    /// before the update is said done; with nothing blocked, it is said done
    /// alone.
    #[test]
    fn a_post_update_alert_goes_before_the_update_is_said_done() {
        let said = std::cell::RefCell::new(Vec::new());
        let alert = OsPermissionAlert { key: "post_update_cua".into(), post_update: true, ..Default::default() };
        finish_trial_welcome(vec![alert.clone()], |a| said.borrow_mut().push(format!("blocked:{}", a.key)), || said.borrow_mut().push("done".into()));
        assert_eq!(*said.borrow(), ["blocked:post_update_cua", "done"]);
        said.borrow_mut().clear();
        finish_trial_welcome(Vec::new(), |_| said.borrow_mut().push("blocked".into()), || said.borrow_mut().push("done".into()));
        assert_eq!(*said.borrow(), ["done"]);
    }

    #[test]
    fn computer_use_permissions_lost_in_an_update_make_one_alert() {
        use pill_proto::cua::{CuaPermission, CuaPermissionState, CuaPermissions};
        let required = |name: &str, state| CuaPermission { required: true, ..CuaPermission::new(name, state) };
        let checked = |items| CuaPermissions { items, checked_at: Some(1), ..CuaPermissions::default() };
        let lost = checked(vec![required("accessibility", CuaPermissionState::Denied), required("screen_recording", CuaPermissionState::Granted)]);
        let alert = cua_alert(&lost, 7).unwrap();
        assert_eq!(alert.key, "post_update_cua");
        assert_eq!(alert.permissions, ["accessibility"]);
        assert!(alert.active && alert.post_update && !alert.waiting && alert.at == 7);
        assert!(cua_alert(&checked(vec![required("accessibility", CuaPermissionState::Granted)]), 7).is_none());
        assert_eq!(alert.host_app.as_deref(), Some("Pill Node"), "a test runs in no app");
        for host in ["Pill", "Pill Node"] {
            let named = cua_alert_for(host, &lost, 7).unwrap();
            assert_eq!(named.host_app.as_deref(), Some(host));
            assert_eq!(named.reason, format!("since {host} updated, macOS no longer gives it accessibility: computer use cannot run until it is allowed again"));
        }
    }

    #[test]
    fn a_guarded_folder_held_or_refused_after_an_update_makes_an_alert() {
        let folder = Path::new("/Volumes/External/pill");
        assert!(folder_alert_after_update(folder, Ok(Ok(())), 1).is_none());
        assert!(folder_alert_after_update(folder, Ok(Err(std::io::Error::from(std::io::ErrorKind::NotFound))), 1).is_none());
        let refused = folder_alert_after_update(folder, Ok(Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied))), 1).unwrap();
        assert!(refused.post_update && !refused.waiting);
        assert_eq!(refused.key, "folder:/Volumes/External");
        assert_eq!(refused.permissions, ["removable_volumes"]);
        let interrupted = folder_alert_after_update(folder, Ok(Err(std::io::Error::from(std::io::ErrorKind::Interrupted))), 1).unwrap();
        assert!(!interrupted.waiting);
        // Held behind a prompt: a probe that is still running.
        let gate = std::sync::Arc::new(std::sync::Barrier::new(2));
        let g = gate.clone();
        let held = crate::fs_probe::probe_bounded("/Volumes/External/held-for-a-test", Duration::from_millis(20), move || {
            g.wait();
        })
        .map(|()| Ok(()));
        let waiting = folder_alert_after_update_for("Pill", folder, held, 1).unwrap();
        gate.wait();
        assert!(waiting.waiting && waiting.post_update);
        assert_eq!(waiting.host_app.as_deref(), Some("Pill"));
        assert_eq!(waiting.reason, "since Pill updated, reading the folder /Volumes/External/pill waits on a macOS privacy prompt on this machine");
        assert!(refused.reason.starts_with("since Pill Node updated, macOS refuses it the folder ") && refused.host_app.as_deref() == Some("Pill Node"), "a test runs in no app: {}", refused.reason);
        for host in ["Pill", "Pill Node"] {
            let refused = folder_alert_after_update_for(host, folder, Ok(Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied))), 1).unwrap();
            assert_eq!(refused.host_app.as_deref(), Some(host));
            assert!(refused.reason.starts_with(&format!("since {host} updated, macOS refuses it the folder /Volumes/External/pill (")), "{}", refused.reason);
        }
    }

    #[test]
    fn only_guarded_folders_are_checked_each_once() {
        let home = Path::new("/Users/me");
        let folders = vec![
            PathBuf::from("/Volumes/External/pill"),
            PathBuf::from("/Volumes/External/pill/"),
            PathBuf::from("/Users/me/Documents/w"),
            PathBuf::from("/Users/me/code"),
            PathBuf::from("/tmp/x"),
        ];
        assert_eq!(only_guarded(folders, Some(home)), [PathBuf::from("/Volumes/External/pill"), PathBuf::from("/Users/me/Documents/w")]);
    }

    #[test]
    fn the_new_app_is_unquarantined_and_registered_with_the_right_commands() {
        let app = Path::new("/Applications/PillNode.app");
        let strip = strip_quarantine_command(app);
        assert_eq!(strip.get_program(), "/usr/bin/xattr");
        let args: Vec<_> = strip.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        assert_eq!(args, ["-d", "-r", QUARANTINE_XATTR, "/Applications/PillNode.app"]);
        assert!(!args.iter().any(|a| a.contains("macl") || a.contains("provenance")), "never the attributes the system protects");
        let register = lsregister_command(app);
        assert_eq!(register.get_program(), LSREGISTER);
        let args: Vec<_> = register.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        assert_eq!(args, ["-f", "/Applications/PillNode.app"]);
    }

    /// Every purpose macOS wants an app a node runs in to give, or it refuses
    /// the request without asking (`check-macos-app.sh` holds a built app to
    /// the same list).
    const PURPOSES: [&str; 12] = [
        "NSAppleEventsUsageDescription",
        "NSMicrophoneUsageDescription",
        "NSCalendarsUsageDescription",
        "NSCalendarsFullAccessUsageDescription",
        "NSRemindersUsageDescription",
        "NSRemindersFullAccessUsageDescription",
        "NSContactsUsageDescription",
        "NSDesktopFolderUsageDescription",
        "NSDocumentsFolderUsageDescription",
        "NSDownloadsFolderUsageDescription",
        "NSRemovableVolumesUsageDescription",
        "NSNetworkVolumesUsageDescription",
    ];

    /// PillNode.app and Pill.app each say why they ask for all a node in them
    /// may need, in the same words (the microphone aside: each says its own
    /// use), so either's prompts name the reason.
    #[test]
    fn each_app_a_node_runs_in_says_why_it_asks_for_everything() {
        let node = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../packaging/macos-node/Info.plist")).unwrap();
        let desktop = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../desktop/Info.plist")).unwrap();
        for key in PURPOSES {
            let why = |file: &str, plist: &str| crate::cua::discover::plist_string(plist, key).unwrap_or_else(|| panic!("{file}: {key} missing"));
            let (node, desktop) = (why("macos-node/Info.plist", &node), why("desktop/Info.plist", &desktop));
            assert!(node.len() > 20 && desktop.len() > 20, "{key} says why: {node} / {desktop}");
            if key != "NSMicrophoneUsageDescription" {
                assert_eq!(node, desktop, "{key}");
            }
        }
        for (file, plist) in [("macos-node/Info.plist", node), ("desktop/Info.plist", desktop)] {
            assert_eq!(plist.matches("UsageDescription</key>").count(), PURPOSES.len(), "{file}: no other purpose");
        }
    }

    /// Automation is asked for integrations (Messages, Notes) as well as
    /// computer use (other apps): the one reason macOS shows covers both, in
    /// each app a node runs in.
    #[test]
    fn the_automation_reason_covers_integrations_and_computer_use() {
        let node = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../packaging/macos-node/Info.plist")).unwrap();
        let desktop = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../desktop/Info.plist")).unwrap();
        for plist in [node, desktop] {
            let why = plist.split_once("<key>NSAppleEventsUsageDescription</key>").unwrap().1.split_once("<string>").unwrap().1.split_once("</string>").unwrap().0;
            for said in ["Messages", "Notes", "other apps"] {
                assert!(why.contains(said), "{said}: {why}");
            }
        }
    }

    /// The reasons macOS shows call the product Pill, as the app does:
    /// pill.dev is its address.
    #[test]
    fn the_reasons_macos_shows_say_pill_never_its_address() {
        let node = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../packaging/macos-node/Info.plist")).unwrap();
        let desktop = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../desktop/Info.plist")).unwrap();
        for (file, plist) in [("macos-node/Info.plist", node), ("desktop/Info.plist", desktop)] {
            let reasons: Vec<&str> = plist.split("UsageDescription</key>").skip(1).map(|rest| rest.split_once("<string>").unwrap().1.split_once("</string>").unwrap().0).collect();
            assert!(!reasons.is_empty(), "{file} gives reasons");
            for why in reasons {
                assert!(why.contains("Pill") && !why.contains("pill.dev"), "{file}: {why}");
            }
        }
    }

    /// Guidance says "turn on Pill Node": the very name macOS shows for
    /// `PillNode.app`. (A node inside `Pill.app` is listed as Pill.)
    #[test]
    fn guidance_names_the_app_as_macos_shows_it() {
        let names = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../packaging/macos-node/en.lproj/InfoPlist.strings")).unwrap();
        assert!(names.lines().any(|line| line == format!("CFBundleDisplayName = \"{}\";", crate::os_alerts::HOST_APP)), "{names}");
        let plist = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../packaging/macos-node/Info.plist")).unwrap();
        assert_eq!(crate::cua::discover::plist_string(&plist, "CFBundleName").as_deref(), Some(crate::os_alerts::HOST_APP), "the name read from the app is the fallback's");
    }
}
