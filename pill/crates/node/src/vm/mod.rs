//! The node's Isolated VM (`pill/docs/microvm.md`): one microVM per
//! isolated thread, made the first time the thread runs a command, asleep
//! (saved to disk, its process gone: no CPU, no memory) once it has had
//! nothing to do for the idle time, woken by the next command.
//!
//! - `driver`: what a hypervisor does, whichever it is.
//! - `krun`: libkrun (KVM, or Hypervisor.framework on Apple silicon),
//!   through `pill-vm-krun`: the first choice where it runs.
//! - `darwin`: Virtualization.framework, through `pill-vm-darwin`.
//! - `linux`: KVM, through cloud-hypervisor.
//! - `helper`: the framed protocol both helpers speak.
//! - `mock`: tests.
//! - `image`: the guest image, and each VM's own folder.
//! - `pool`: the warm pool's overlays, formatted ahead of time.
//! - `config`: the member's settings as kept, and the clock.
//! - `reaper`: balloons and sleeps.
//!
//! Waking is held to the machine: at most `max_vms` awake, and where the
//! node knows its machine ([`HostCapacity`]), the memory and CPUs the VMs
//! awake were booted with never past what it keeps for VMs. A wake that
//! does not fit puts idle VMs to sleep first (one pre-warmed and never used
//! before one that served commands), and is refused in plain words when
//! every VM awake is busy. A VM may be pre-warmed ([`VmManager::prewarm`]):
//! booted or restored ahead of its next command, only into room already
//! free, so that command finds it up.
//! - `exec`: the exec socket, and `pill-node vm-exec` (a command, or a
//!   whole harness).
//! - `egress`: the proxy a harness in a VM reaches its provider through,
//!   its credentials kept on the machine.
//! - `fetch`: a guest image from a signed release, fetched by the node
//!   itself when the Isolated VM is on and the hypervisor is there but no
//!   image is ([`VmManager::set_auto_fetch`]), or one is that the node has
//!   outgrown: that one stays in use until the newer is in its place.
//! - `layer`: the harnesses the guest image does not carry, fetched from
//!   their makers and shared with every VM, read only.
//! - `check`: `pill-node vm check`, one real VM booted and checked.
//! - `sessions`: a thread's harness sessions, which outlive its VM.
//! - `owed`: what is to go once the disk it is on is back.
//! - `paths`: the machine's paths as the guest and the helpers take them.
//! - `af_unix`: the Unix sockets all of them speak over, Windows included.
//! - `sockets`: where those are: in the node's data, or on Windows, where its
//!   path is often too long for one, in a short folder of the node's own.
//!
//! A harness runs in its thread's VM or not at all, on every system: its own
//! tools read and write files, so on the machine they would be the machine's,
//! in a thread said to be isolated (and on Windows, where harnesses read no
//! `SHELL`, so would its commands). So a thread is given a VM only where the
//! guest image carries a harness, or the node fetched one for it whole
//! ([`layer`]), that this node starts through its launcher
//! ([`VmManager::threads_held_off`]), and in it runs that harness alone
//! ([`VmManager::refuses_harness`]). Nothing turns either off.

pub mod af_unix;
pub mod check;
pub mod config;
pub mod darwin;
pub mod driver;
pub mod egress;
pub mod exec;
pub mod fetch;
pub mod guest;
pub mod helper;
pub mod image;
pub mod intercept;
pub mod krun;
pub mod layer;
pub mod leftovers;
pub mod linux;
// The guest agent it serves in process is Unix only (`pill-vm-guest`).
#[cfg(unix)]
pub mod mock;
mod owed;
pub mod paths;
#[cfg(unix)]
mod pids;
pub mod pool;
pub mod reaper;
pub mod sessions;
pub mod sockets;
mod translate;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock, Weak};

use pill_platform::sealed_root::at;
use pill_platform::storage::{OsStorage, PrivateStorage};
use pill_proto::vm::{ActiveVm, HostCapacity, Isolation, VmDriverKind, VmNetwork, VmReport, VmSettings, VmState, megabytes_text};
use pill_proto::{CompartmentId, ThreadId};
use serde::{Deserialize, Serialize};

use config::Clock;
use driver::{BootSpec, MicroVmDriver, NetSpec, Probe, Running, Share};
pub use sockets::short_socket_parents;

/// The file in a VM's folder that says how its harness ran last.
pub const MODE_FILE: &str = "harness-mode.json";

/// What a VM is, kept so that it outlives the node's process: where no VM's VMM
/// may write it, and so not in the VM's folder ([`image::meta_path`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Meta {
    pub id: String,
    /// What it is for: the thread it isolates.
    pub key: String,
    #[serde(default)]
    pub compartment: Option<CompartmentId>,
    #[serde(default)]
    pub label: String,
    /// The thread's folder, shared into the VM at the same path.
    pub folder: PathBuf,
    /// Where `folder` led when it was given to this VM, links followed: the
    /// one place shared for it, as long as the VM lasts
    /// ([`VmManager::shared_folder`]). None: not looked at yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved: Option<PathBuf>,
    pub started_at: u64,
    /// The driver that booted it last: what a state it saved is for. None:
    /// never booted, or by a node from before this was kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub driver: Option<VmDriverKind>,
    /// The network its turns asked for (the hub's narrowest of the node's,
    /// the project's and the thread's). None: the node's own setting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub network: Option<VmNetwork>,
    /// The network it was booted with last, as it got it (off where its
    /// driver gives none): a saved state holds that device.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub booted_network: Option<VmNetwork>,
    /// Whether it was booted last with the harnesses fetched beside its image
    /// ([`layer`]): a saved state holds that share, or lacks it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub booted_harnesses: bool,
    /// Likewise with Muse Code's policy ([`layer::POLICY_GUEST_ROOT`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub booted_muse_policy: bool,
    /// The guest image it was booted with last. A saved state is of that
    /// image's kernel and root, and is never restored over another's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub booted_image: Option<BootedImage>,
}

/// A guest image as a VM booted with it is kept ([`Meta::booted_image`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BootedImage {
    pub version: String,
    /// What its guest agent speaks ([`image::REQUIRED_AGENT_PROTOCOL`]).
    pub agent_protocol: u32,
    /// The sums of its kernel, its root and its initrd: an image built by hand
    /// may take the place of another of its own version. Empty: kept by a node
    /// from before these were. No image is without them now, so a state saved on
    /// one is not restored. Its `bzImage` is left out: only an Intel Mac boots
    /// it, and none saves a state.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sums: Vec<String>,
}

impl BootedImage {
    fn of(image: &image::Image) -> Self {
        let manifest = &image.manifest;
        let sums = [&manifest.kernel_sha256, &manifest.rootfs_sha256].into_iter().chain(&manifest.initrd_sha256).cloned().collect();
        Self { version: manifest.version.clone(), agent_protocol: image.agent_protocol(), sums }
    }
}

/// The driver a VM from before [`Meta::driver`] was kept slept with: the
/// only one of its system that saved states then.
fn legacy_driver() -> VmDriverKind {
    if cfg!(target_os = "macos") {
        VmDriverKind::VirtualizationFramework
    } else {
        VmDriverKind::CloudHypervisor
    }
}

/// Why a VM being stopped for good takes no command and boots no more.
const STOPPING: &str = "the VM is stopping";

struct Vm {
    meta: RwLock<Meta>,
    dir: PathBuf,
    slot: tokio::sync::Mutex<Option<Box<dyn Running>>>,
    state: Mutex<VmState>,
    /// It is being stopped for good, and never goes on after: who boots it gives
    /// up at once ([`VmManager::wake`]).
    stopping: tokio::sync::watch::Sender<bool>,
    /// Commands running in it now.
    running: AtomicUsize,
    /// Since when nothing has run in it (0: something runs).
    idle_since: AtomicU64,
    /// Its memory was given back to the machine.
    ballooned: AtomicBool,
    /// Booted ahead of its next command ([`VmManager::prewarm`]), and no
    /// command has used it yet.
    prewarmed: AtomicBool,
    /// The memory and CPUs it was let in with, while awake: what it holds
    /// of the machine, whatever the settings say since (0 asleep).
    allocated_memory_mb: AtomicU32,
    allocated_cpus: AtomicU32,
    /// Held while its guest copies its harness sessions to its scratch folder: one
    /// copy at a time. Whoever waits for it may hold `slot`; who has it never waits
    /// for that. No command it runs is counted for it (`running`).
    keeping: tokio::sync::Mutex<()>,
    /// Held while what it is is written to disk ([`VmManager::keep_meta`]), which may
    /// take a while: `meta` is not, for whoever looks at the VMs waits for that.
    writing: Mutex<()>,
}

impl Vm {
    fn state(&self) -> VmState {
        *self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
    /// Its state from now. Asleep, it holds nothing of the machine: its
    /// memory and CPUs are free again, its balloon and pre-warm forgotten,
    /// however it came to sleep (slept, failed to boot, crashed). One being
    /// stopped for good stays so, whatever others that had it still say.
    fn set(&self, state: VmState) {
        let mut now = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let state = if self.is_stopping() { VmState::Stopping } else { state };
        *now = state;
        drop(now);
        if state == VmState::Sleeping {
            self.allocated_memory_mb.store(0, Ordering::SeqCst);
            self.allocated_cpus.store(0, Ordering::SeqCst);
            self.prewarmed.store(false, Ordering::SeqCst);
            self.ballooned.store(false, Ordering::SeqCst);
        }
    }
    fn is_stopping(&self) -> bool {
        *self.stopping.borrow()
    }
    /// An error once it is being stopped for good.
    fn not_stopping(&self) -> anyhow::Result<()> {
        anyhow::ensure!(!self.is_stopping(), STOPPING);
        Ok(())
    }
    /// Ends once it is being stopped for good, at once where it is already.
    async fn stops(&self) {
        // (Its sender is the VM's own: it never closes.)
        let _ = self.stopping.subscribe().wait_for(|stopping| *stopping).await;
    }
    fn id(&self) -> String {
        self.meta.read().unwrap_or_else(std::sync::PoisonError::into_inner).id.clone()
    }
}

/// How the node's VMs have woken since it started, for its log and `vm
/// check`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VmMetrics {
    /// Boots from nothing.
    pub cold_boots: u64,
    /// Wakes from a saved state.
    pub restores: u64,
    /// Wakes that had a saved state to restore but booted cold instead (it
    /// did not restore, or its guest did not answer after it).
    pub restore_fallbacks: u64,
    /// Commands that found their VM pre-warmed: no wake at all.
    pub pool_hits: u64,
    /// VMs made with an overlay this machine formatted ahead, from the pool.
    pub overlay_pool_hits: u64,
    /// VMs made with the formatted overlay the guest image carries, as none was
    /// ready in the pool.
    #[serde(default)]
    pub overlay_template_hits: u64,
    /// VMs booted or restored ahead of their next command.
    pub prewarms: u64,
    /// The last wake, from asking the driver to its guest answering.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_wake_ms: Option<u64>,
}

#[derive(Default)]
struct Counters {
    cold_boots: AtomicU64,
    restores: AtomicU64,
    restore_fallbacks: AtomicU64,
    pool_hits: AtomicU64,
    overlay_pool_hits: AtomicU64,
    overlay_template_hits: AtomicU64,
    prewarms: AtomicU64,
    /// Plus one (0: none yet).
    last_wake_ms: AtomicU64,
}

impl Counters {
    fn add(counter: &AtomicU64) {
        counter.fetch_add(1, Ordering::SeqCst);
    }
    fn read(&self) -> VmMetrics {
        let get = |c: &AtomicU64| c.load(Ordering::SeqCst);
        VmMetrics {
            cold_boots: get(&self.cold_boots),
            restores: get(&self.restores),
            restore_fallbacks: get(&self.restore_fallbacks),
            pool_hits: get(&self.pool_hits),
            overlay_pool_hits: get(&self.overlay_pool_hits),
            overlay_template_hits: get(&self.overlay_template_hits),
            prewarms: get(&self.prewarms),
            last_wake_ms: get(&self.last_wake_ms).checked_sub(1),
        }
    }
}

/// Whether a wake may make room by putting idle VMs to sleep (a command's
/// may), or only takes room already free (a pre-warm's: it never puts
/// another VM to sleep).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Room {
    MakeRoom,
    SpareOnly,
}

/// The cap a wake would go past.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Full {
    Count { cap: usize },
    Memory { safe: u64, held: u64, asked: u32 },
    Cpus { safe: u32, held: u32, asked: u32 },
}

impl Full {
    /// Why a command's wake is refused, every VM awake being busy.
    fn refusal(&self) -> String {
        match *self {
            Full::Count { cap } => {
                let (n, vms) = if cap == 1 { (1, "VM") } else { (cap, "VMs") };
                format!("this machine's Isolated VM runs at most {n} {vms} at once, and each one awake is running a command now: try again when one is done (or raise the cap in the node's settings)")
            }
            Full::Memory { safe, held, asked } => format!(
                "this machine keeps {} of memory for its Isolated VMs, the VMs awake hold {} of it and each is running a command now, so another VM of {} does not fit: try again when one is done (or give each VM less memory in the node's settings)",
                megabytes_text(safe),
                megabytes_text(held),
                megabytes_text(asked as u64)
            ),
            Full::Cpus { safe, held, asked } => format!(
                "this machine lets its Isolated VMs use {safe} CPUs together, the VMs awake use {held} and each is running a command now, so another VM of {asked} does not fit: try again when one is done (or give each VM fewer CPUs in the node's settings)"
            ),
        }
    }

    /// The limit, as a pre-warm that found no room says it.
    fn limit(&self) -> &'static str {
        match self {
            Full::Count { .. } => "the most VMs awake at once",
            Full::Memory { .. } => "the memory kept for VMs",
            Full::Cpus { .. } => "the CPUs kept for VMs",
        }
    }
}

/// The node's VMs.
pub struct VmManager {
    data: PathBuf,
    /// Where its sockets are.
    sockets: sockets::Sockets,
    driver: Arc<dyn MicroVmDriver>,
    clock: Arc<dyn Clock>,
    /// The program the shims run (`pill-node`).
    program: PathBuf,
    settings: RwLock<VmSettings>,
    probe: RwLock<Probe>,
    vms: Mutex<HashMap<String, Arc<Vm>>>,
    changed: tokio::sync::watch::Sender<u64>,
    /// Held while one VM is let in under [`VmSettings::max_vms`] and the
    /// machine's memory and CPUs: counting what the VMs awake hold, putting
    /// an idle one to sleep to make room, and marking the new one booting
    /// happen as one step, so two wakes never both take the last place.
    wake_gate: tokio::sync::Mutex<()>,
    /// What the machine has, when the node knows: the memory and CPUs its
    /// VMs may hold together.
    capacity: RwLock<Option<HostCapacity>>,
    /// Pre-warm a VM when it is assigned ([`VmManager::set_auto_prewarm`]).
    auto_prewarm: AtomicBool,
    metrics: Counters,
    /// Overlays formatted ahead.
    pool: Arc<pool::OverlayPool>,
    /// The exec socket is open; and whether [`VmManager::run`] was asked for,
    /// so that a later look may open it.
    socket: Mutex<bool>,
    ran: AtomicBool,
    /// The manager serves (`run`): the pool fills in the background.
    serving: AtomicBool,
    /// The guest image fetched by the node itself.
    fetcher: Fetcher,
    /// The harnesses fetched beside it, and how their fetch goes.
    layers: layer::Layers,
    layer_fetch: LayerFetch,
    /// The harnesses the member's settings have (their ids): the builds of
    /// these alone are fetched, some of which are half a gigabyte. None: no
    /// settings were taken yet, and none is fetched.
    offered: RwLock<Option<std::collections::BTreeSet<String>>>,
    /// Held through a probe: one probe's answer is never stored over a
    /// later one's (the probe a finished fetch asks for).
    probe_gate: tokio::sync::Mutex<()>,
    /// `vm check`'s own, whose commands go to the exec socket by themselves:
    /// it may run a VM where threads are given none
    /// ([`VmManager::threads_held_off`]).
    for_check: AtomicBool,
    /// The engine starts a harness by a launcher made since the hub was last
    /// told what this node carries ([`report_changes`]).
    new_launchers: AtomicBool,
    /// VMs that are no thread's any more, whose folders are not gone yet: being removed
    /// now, or tried again now and then ([`VmManager::remove_leftovers`]).
    unremoved: Unremoved,
    /// What is to go from a disk that was away, and the removed threads still to be let out,
    /// kept over a restart: of the VMs, each is one of `unremoved` too.
    owed: owed::Owed,
    /// Held while a thread is kept in as its turn asks, and while one that was removed is let
    /// out: one here again is not. Taken before any other lock here (`vms`, `known_out`,
    /// `unread`, `undecided`, `reaped`, and those in `unremoved` and `owed`), and never with
    /// one of them held: the node's own start, which holds `vms`, keeps threads in without it
    /// ([`VmManager::keep_in_existing`]). Nor is it taken with `assigning` held, or that with
    /// it: a VM being made may take long. A turn waits for it as it starts, so nothing that may
    /// take long is done with it held: no process is waited for, and nothing a guest filled is
    /// removed, neither a VM's folder nor the harness sessions kept of one.
    settling: Mutex<()>,
    /// Held while the harness sessions of removed threads that were set aside are removed:
    /// one does at a time, and nobody waits for it ([`VmManager::remove_sessions_going`]).
    sessions_going: Mutex<()>,
    /// The VMs that are no more whose sockets' folders would not go as the node started:
    /// those alone go later, never what is kept of a VM ([`sockets::Sockets::sweep`]).
    unswept: Mutex<Vec<String>>,
    /// The threads known to run on the machine ([`KnownOut`]).
    known_out: Mutex<KnownOut>,
    /// The VMs whose record could not be read as the node started: none of `vms`, and
    /// their folders are there still ([`VmManager::load_instances`]).
    unread: Mutex<Vec<String>>,
    /// The VMs that are no more whose folders are there still, for it could not be told as
    /// the node started whether the thread each was of was let out since: until the next
    /// start. None of `unread`: there is no VM, and no thread's last one is there for it.
    undecided: Mutex<Vec<String>>,
    /// The VMs there that are none of `vms`, in which it is known that nothing an earlier run
    /// of the node left runs any more ([`VmManager::reap_unloaded`]). None is one of `vms`
    /// later, and so nothing runs in one again. No other lock is taken with it held.
    reaped: Mutex<BTreeSet<String>>,
    /// Held while settings are taken: each is taken whole, to its last VM
    /// stopped, before the next ([`VmManager::configure`]).
    configuring: tokio::sync::Mutex<()>,
    /// Held while a thread is given a new VM. Taken before `vms` and those in `unremoved` and
    /// `owed`, and never with one of them or `settling` held ([`VmManager::is_loaded`] waits
    /// for it).
    assigning: Mutex<()>,
    /// Itself, for background work started where only `&self` is at hand.
    me: Weak<VmManager>,
}

/// Where in `<data>/vm/` each isolated thread's harness sessions are while it has
/// no VM ([`sessions`]): a folder of the thread's id.
pub const SESSIONS_DIR: &str = "sessions";

/// Where in `<data>/vm/` those of removed threads are set aside until they are gone, under
/// names of their own ([`sessions::set_aside`]). Beside the others, for `vm` may be on another
/// disk than the rest of the node's folder.
const SESSIONS_GOING: &str = "sessions-going";

/// How long a stopped VM's folder is asked to go before it is left for later.
const REMOVE_WITHIN: std::time::Duration = std::time::Duration::from_secs(5);

/// How long a thread's next VM waits for the harness sessions of one before it, while that
/// one's folder is being removed.
const SESSIONS_WITHIN: std::time::Duration = std::time::Duration::from_secs(30);

/// How often the harness sessions in a VM's folder that is to go are asked for, where they
/// would not all be taken out, before it goes with them: about once a minute
/// ([`VmManager::remove_leftovers`]).
const SESSIONS_TRIES: u32 = 10;

/// How often a removed thread is held back by what may say that a VM is its and does not read,
/// with nothing running in any that may be: as often, for whatever keeps that from being read
/// to pass. It may never ([`VmManager::settle_ended`]).
const HELD_TRIES: u32 = SESSIONS_TRIES;

/// What a screen is told while the node downloads the harnesses its guest
/// image does not carry, and once that failed ([`layer`]).
pub const DOWNLOADING_AGENTS: &str = "Downloading the agents that run in an Isolated VM…";
pub const AGENTS_NOT_DOWNLOADED: &str = "The agents that run in an Isolated VM could not be downloaded. It will be tried again later";

/// What a screen is told while the node downloads its guest image.
pub const DOWNLOADING_IMAGE: &str = "Downloading guest image…";
/// What a screen is told once a download of the guest image failed, until
/// the next try.
pub const IMAGE_NOT_DOWNLOADED: &str = "The guest image could not be downloaded. It will be tried again later";

/// Where the node fetches its guest image from by itself: its release
/// server and channel.
#[derive(Clone, Debug)]
pub struct AutoFetch {
    pub base: String,
    pub channel: String,
    /// What stands in for the channel's pinned root (a test's keys). None,
    /// always outside tests: the root this build pins for the channel.
    pinned: Option<pill_release::Root>,
    /// The release this node is, which an image is held against
    /// ([`image::Image::outdated`]). None: a build of no release.
    node: Option<pill_release::Version>,
}

impl AutoFetch {
    /// The node's own: its release server and channel. None where it is
    /// switched off (`PILL_VM_AUTO_FETCH=0`), and on a node a sandbox
    /// provider started.
    pub fn for_node() -> Option<Self> {
        let off = std::env::var("PILL_VM_AUTO_FETCH").is_ok_and(|v| matches!(v.trim(), "0" | "false" | "off" | "no"));
        if off || crate::update::sandboxed() {
            return None;
        }
        Some(Self { base: fetch::base_url(), channel: crate::update::release_channel(), pinned: None, node: Self::this_release() })
    }

    /// This build's release: the version it was stamped with
    /// (`PILL_BUILD_VERSION`, a Redpill one's), else the crate's own, which is a
    /// stable one's. None for a development build, which says the crate's
    /// version too and is no release of it.
    fn this_release() -> Option<pill_release::Version> {
        if cfg!(debug_assertions) && env!("PILL_BUILD_VERSION_SET").is_empty() {
            return None;
        }
        pill_release::Version::parse(crate::update::version()).ok()
    }

    /// A test's: `channel` on `base`, checked against `pinned` (a test's
    /// keys) instead of the root this build pins.
    #[cfg(all(test, unix))]
    pub(crate) fn trusting(base: &str, channel: &str, pinned: Option<pill_release::Root>) -> Self {
        Self { base: base.to_owned(), channel: channel.to_owned(), pinned, node: None }
    }

    /// As it is, on a node of release `version`.
    #[cfg(all(test, unix))]
    pub(crate) fn on_release(self, version: &str) -> Self {
        Self { node: Some(pill_release::Version::parse(version).unwrap()), ..self }
    }
}

/// How long the node waits before it tries again to fetch its guest image,
/// after `failures` tries in a row that failed: a minute, 5 minutes, 15,
/// then an hour.
pub fn image_fetch_backoff(failures: u32) -> std::time::Duration {
    let minutes = match failures {
        0 => 0,
        1 => 1,
        2 => 5,
        3 => 15,
        _ => 60,
    };
    std::time::Duration::from_secs(minutes * 60)
}

/// How long the node waits before it asks its channel again for a newer guest
/// image, once it was told of none (its release is no newer, or ships none for
/// this machine) or took one. A node restarted, as each update does, asks at
/// once.
pub const IMAGE_REFRESH_EVERY: std::time::Duration = std::time::Duration::from_secs(3600);

/// Where the node's own fetch of its guest image stands, for a probe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fetching {
    /// It runs now.
    Now,
    /// The last one failed, and the next waits out its backoff.
    Failed,
    /// None runs, nor would.
    No,
}

/// The guest image the node fetches by itself: one fetch at a time, and
/// after a failure not again before its backoff.
#[derive(Default)]
struct Fetcher {
    source: Mutex<Option<AutoFetch>>,
    running: AtomicBool,
    failures: AtomicU32,
    /// Not before this (the clock's ms; 0: now).
    next_at: AtomicU64,
    /// As `failures` and `next_at`, of asking for an image newer than the one
    /// in use: apart, so that an image gone missing is fetched at once
    /// whenever that is asked next.
    refresh_failures: AtomicU32,
    refresh_at: AtomicU64,
}

impl Fetcher {
    /// Whatever went before is forgotten: the next look may ask at once.
    fn anew(&self) {
        for count in [&self.failures, &self.refresh_failures] {
            count.store(0, Ordering::SeqCst);
        }
        for at in [&self.next_at, &self.refresh_at] {
            at.store(0, Ordering::SeqCst);
        }
    }
}

/// A fetch of the guest image under way ([`Fetcher::running`]). However it ends,
/// a panic or its task cancelled too, the next may run; one that never said how
/// it went failed, so that what stopped it is not met again at once.
struct FetchRun {
    me: Arc<VmManager>,
    /// It asks for an image newer than the one in use, whose failures are
    /// counted apart.
    newer: bool,
    /// How it went was counted.
    ended: bool,
}

impl FetchRun {
    /// It failed: how many in a row have, and how long until the next.
    fn failed(&mut self) -> (u32, std::time::Duration) {
        self.ended = true;
        let fetcher = &self.me.fetcher;
        let (count, at) = if self.newer { (&fetcher.refresh_failures, &fetcher.refresh_at) } else { (&fetcher.failures, &fetcher.next_at) };
        let failures = count.fetch_add(1, Ordering::SeqCst).saturating_add(1);
        let wait = image_fetch_backoff(failures);
        at.store(self.me.clock.now().saturating_add(wait.as_millis() as u64), Ordering::SeqCst);
        (failures, wait)
    }

    /// It went well: nothing is asked for again before the usual while.
    fn done(&mut self) {
        self.ended = true;
        self.me.fetcher.anew();
        self.me.fetcher.refresh_at.store(self.me.clock.now().saturating_add(IMAGE_REFRESH_EVERY.as_millis() as u64), Ordering::SeqCst);
    }
}

impl Drop for FetchRun {
    fn drop(&mut self) {
        if !self.ended {
            self.failed();
        }
        self.me.fetcher.running.store(false, Ordering::SeqCst);
    }
}

/// As [`Fetcher`], for the harnesses the image does not carry; whether the
/// node fetches at all is the one switch of both.
#[derive(Default)]
struct LayerFetch {
    running: AtomicBool,
    failures: AtomicU32,
    /// Builds fetched and then lost ([`layer::Layers::check`]). A fetch that
    /// ends well does not take it back: the same may well happen again.
    losses: AtomicU32,
    next_at: AtomicU64,
    /// How often it was asked for anew.
    asked: AtomicU64,
    /// Older builds were removed: once, before this node's first VM.
    swept: AtomicBool,
}

impl LayerFetch {
    /// A look at `now` found `count` builds lost.
    fn lost(&self, count: usize, now: u64) {
        if count > 0 {
            self.losses.fetch_add(1, Ordering::SeqCst);
            self.wait(now);
        }
    }

    /// A fetch ended at `now`, whole or not. `asked`: what [`LayerFetch::asked`]
    /// said before it began. Asked for anew since, for a harness it knew nothing of,
    /// the next waits for nothing this one met.
    fn ended(&self, failed: bool, asked: u64, now: u64) {
        let failures = if failed { self.failures.load(Ordering::SeqCst).saturating_add(1) } else { 0 };
        self.failures.store(failures, Ordering::SeqCst);
        self.wait(now);
        if self.asked.load(Ordering::SeqCst) != asked {
            self.next_at.store(0, Ordering::SeqCst);
        }
    }

    fn wait(&self, now: u64) {
        let times = self.failures.load(Ordering::SeqCst).max(self.losses.load(Ordering::SeqCst));
        self.next_at.store(now.saturating_add(image_fetch_backoff(times).as_millis() as u64), Ordering::SeqCst);
    }

    /// Whether another may start at `now`.
    fn may(&self, now: u64) -> bool {
        now >= self.next_at.load(Ordering::SeqCst)
    }

    /// The member asked for it anew: whatever went before is forgotten.
    fn anew(&self) {
        self.asked.fetch_add(1, Ordering::SeqCst);
        for count in [&self.failures, &self.losses] {
            count.store(0, Ordering::SeqCst);
        }
        self.next_at.store(0, Ordering::SeqCst);
    }

    /// Whether the last one failed, or what it fetched was lost.
    fn went_wrong(&self) -> bool {
        self.failures.load(Ordering::SeqCst).max(self.losses.load(Ordering::SeqCst)) > 0
    }
}

/// A fetch of [`LayerFetch`]'s that is under way. However it ends, another may start.
struct LayerRun {
    me: Arc<VmManager>,
    asked: u64,
    /// Until it came to its end, it failed.
    failed: bool,
}

impl Drop for LayerRun {
    fn drop(&mut self) {
        self.me.layer_fetch.ended(self.failed, self.asked, self.me.clock.now());
        self.me.layer_fetch.running.store(false, Ordering::SeqCst);
    }
}

/// How long a VM with nothing running keeps its memory before the balloon
/// gives it back.
pub const BALLOON_AFTER_MS: u64 = 30_000;

/// How long a wake that needs the room a stopping VM holds waits for it:
/// the longest a save may take, and a little more.
pub const STOPPING_WAIT: std::time::Duration = std::time::Duration::from_secs(125);

/// The drivers this machine may use, the one preferred first: libkrun, then
/// Virtualization.framework (macOS) or cloud-hypervisor (Linux), then none.
/// `PILL_VM_DRIVER` (`krun`, `vz`, `ch`) keeps only the one it names.
pub fn this_machines_drivers() -> Vec<Arc<dyn MicroVmDriver>> {
    let mut drivers: Vec<(&str, Arc<dyn MicroVmDriver>)> = Vec::new();
    #[cfg(target_os = "macos")]
    {
        if cfg!(target_arch = "aarch64") {
            drivers.push(("krun", Arc::new(krun::KrunDriver::new())));
        }
        drivers.push(("vz", Arc::new(darwin::DarwinDriver::new())));
    }
    #[cfg(target_os = "linux")]
    {
        drivers.push(("krun", Arc::new(krun::KrunDriver::new())));
        drivers.push(("ch", Arc::new(linux::LinuxDriver::new())));
    }
    #[cfg(all(windows, target_arch = "x86_64"))]
    {
        drivers.push(("krun", Arc::new(krun::KrunDriver::new())));
    }
    if let Some(only) = std::env::var("PILL_VM_DRIVER").ok().filter(|v| !v.is_empty()) {
        drivers.retain(|(name, _)| *name == only);
    }
    let mut drivers: Vec<Arc<dyn MicroVmDriver>> = drivers.into_iter().map(|(_, d)| d).collect();
    drivers.push(Arc::new(NoDriver));
    drivers
}

/// The driver for this machine: the first of [`this_machines_drivers`]
/// that can run a VM.
pub fn this_machines_driver() -> Arc<dyn MicroVmDriver> {
    Arc::new(Chain::new(this_machines_drivers()))
}

/// Several drivers, in order of preference: a probe takes the first that
/// can run a VM here, and boots go to it. The choice holds while VMs are
/// awake on it ([`MicroVmDriver::steer`]): it is never switched under them,
/// and a probe then says only whether the chosen one still can. A driver
/// that saved the sleeping VMs' states is tried first, so they are restored.
pub struct Chain {
    drivers: Vec<Arc<dyn MicroVmDriver>>,
    chosen: RwLock<usize>,
    /// VMs awake on the chosen driver, and the driver that saved the states
    /// of those asleep.
    steering: Mutex<(bool, Option<VmDriverKind>)>,
}

impl Chain {
    pub fn new(drivers: Vec<Arc<dyn MicroVmDriver>>) -> Self {
        assert!(!drivers.is_empty(), "a chain of no drivers");
        Self { drivers, chosen: RwLock::new(0), steering: Mutex::new((false, None)) }
    }

    fn chosen(&self) -> &Arc<dyn MicroVmDriver> {
        &self.drivers[*self.chosen.read().unwrap_or_else(std::sync::PoisonError::into_inner)]
    }
}

#[async_trait::async_trait]
impl MicroVmDriver for Chain {
    fn kind(&self) -> VmDriverKind {
        self.chosen().kind()
    }

    async fn probe(&self) -> Probe {
        let (awake, saved_by) = *self.steering.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if awake {
            // Kept under the VMs running on it, available or not.
            return self.chosen().probe().await;
        }
        // The driver that saved the sleeping VMs, then the rest in order.
        let mut order: Vec<usize> = (0..self.drivers.len()).collect();
        if let Some(at) = saved_by.and_then(|kind| self.drivers.iter().position(|d| d.kind() == kind)) {
            order.retain(|n| *n != at);
            order.insert(0, at);
        }
        let mut said = Vec::new();
        for n in order {
            let driver = &self.drivers[n];
            let probe = driver.probe().await;
            if probe.available {
                *self.chosen.write().unwrap_or_else(std::sync::PoisonError::into_inner) = n;
                return probe;
            }
            said.push((n, probe));
        }
        // None can: the reason worth showing is the first that is not only
        // "not installed" (the hardware, or the permission), and the last
        // driver (none) speaks only when it is all there is.
        said.sort_by_key(|(n, _)| *n);
        let (n, probe) = said
            .iter()
            .find(|(n, p)| *n + 1 < self.drivers.len() && p.reason.as_deref() != Some(linux::NO_RUNTIME))
            .or_else(|| said.iter().find(|(n, _)| *n + 1 < self.drivers.len()))
            .or(said.last())
            .cloned()
            .expect("a probe");
        *self.chosen.write().unwrap_or_else(std::sync::PoisonError::into_inner) = n;
        probe
    }

    fn can_save(&self) -> bool {
        self.chosen().can_save()
    }

    async fn boot(&self, spec: &BootSpec) -> anyhow::Result<Box<dyn Running>> {
        self.chosen().boot(spec).await
    }

    fn net_program(&self) -> Option<PathBuf> {
        self.chosen().net_program()
    }

    fn net_program_missing(&self) -> bool {
        self.chosen().net_program_missing()
    }

    fn tidy(&self) {
        // Whichever is chosen now: another may have run the VM.
        for driver in &self.drivers {
            driver.tidy();
        }
    }

    fn steer(&self, awake: bool, saved_by: Option<VmDriverKind>) {
        *self.steering.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = (awake, saved_by);
    }
}

/// A system with no hypervisor the node drives.
pub struct NoDriver;

/// What a probe says where nothing names a reason.
const NOT_AVAILABLE: &str = "Isolated VMs are not available on this system";

/// This OS's ceiling for Isolated VMs, before any driver's probe narrows
/// it (`pill_platform::vm::capability`): available on macOS, Linux and
/// x86_64 Windows, and on nothing else.
pub fn os_capability() -> pill_proto::PlatformCapability {
    pill_platform::vm::capability()
}

/// Why a thread is given no VM though one can run here, as a screen says it (see
/// the module): there is no harness for the guest this node could start in it.
pub const NO_GUEST_HARNESS: &str = "The guest image on this machine carries no agent, and an isolated thread's agent runs only in its VM";

/// As [`NO_GUEST_HARNESS`], where the image does carry one and the engine is
/// not started by its launcher (yet: a node that runs makes it within a minute
/// of the image's install). Said for good only where it could not be made,
/// which the node's log explains and its next start tries again.
pub const HARNESS_NOT_SET_UP: &str = "The guest image on this machine carries an agent that Pill is still setting up. If this stays, restart Pill on this machine";

/// Why a run of an isolated thread whose VM is gone does not start.
pub const VM_GONE: &str = "This thread runs in an Isolated VM, and its VM was stopped: nothing of it runs on this machine instead. Its next message starts a new VM";

/// Why a run does not start of a thread that may be isolated, for the disk that says which
/// are is away ([`is_away`]).
pub const VM_DISK_AWAY: &str = "The disk this machine keeps its Isolated VMs on is not connected, so Pill can't tell whether this thread runs in one. If it does, nothing of it runs until that disk is back. If it doesn't, it goes on with your next message";

/// As [`VM_DISK_AWAY`], where something else is in the place of what says so
/// ([`kept_in_is_other`]).
pub const VM_KEPT_ELSEWHERE: &str = "Pill's own list of the threads that run in an Isolated VM was replaced on this machine, so Pill can't tell whether this thread is one. If it is, nothing of it runs until that list is put back. If it isn't, it goes on with your next message";

/// Why a thread's turn does not start, in a new VM or on the machine, while something may still
/// run in an earlier one that is, or may be, its own ([`VmManager::end_earlier_of`]). Said after
/// what the turn was to do, in the same sentence.
const EARLIER_VM_RUNS: &str = "something that an earlier Isolated VM left running on this machine has not ended yet, or Pill can't tell whether it has, so this thread's turn doesn't start beside it. Send your message again in a minute. If this stays, restart this machine";

/// As [`EARLIER_VM_RUNS`], of a thread that is to run on the machine again, where the disk that
/// the VM it had is on is away.
const EARLIER_VM_AWAY: &str = "the disk this machine keeps its Isolated VMs on is not connected, so Pill can't tell whether what this thread left running in its VM has ended. Connect that disk, then send your message again";

#[async_trait::async_trait]
impl MicroVmDriver for NoDriver {
    fn kind(&self) -> VmDriverKind {
        VmDriverKind::None
    }
    async fn probe(&self) -> Probe {
        // Never available: on an OS whose ceiling says why, that.
        Probe::no(VmDriverKind::None, os_capability().reason().unwrap_or(NOT_AVAILABLE))
    }
    fn can_save(&self) -> bool {
        false
    }
    async fn boot(&self, _spec: &BootSpec) -> anyhow::Result<Box<dyn Running>> {
        anyhow::bail!("the node runs no VMs on {}", std::env::consts::OS)
    }
}

/// Why a thread's folder is never shared into its VM, if it is not: the
/// whole machine, the home folder or a folder that holds it (`/home`,
/// `/Users`), a folder that holds the node's own data (its keys, its
/// sessions, every other VM's disk) or its VMs' sockets
/// ([`short_socket_parents`]), or any of that data but this thread's own
/// folder, `<data>/threads/<key>` exactly (where a thread runs unless it names
/// a folder). `key` is the thread the VM isolates.
pub fn share_refused(folder: &Path, data: &Path, key: &str) -> Option<String> {
    share_checked(folder, data, key).err()
}

/// [`VmManager::threads_held_off`], with the harnesses routed told by `routed` of the node's folder and what there is for a guest to run
/// (`carried`).
fn held_off(data: &Path, carried: &[String], routed: &dyn Fn(&Path, &[String]) -> Vec<&'static str>) -> Option<String> {
    match image::find(data) {
        Err(why) => Some(why),
        Ok(_) if routed(data, carried).is_empty() => Some(if carried.iter().any(|name| exec::is_launched(name)) { HARNESS_NOT_SET_UP } else { NO_GUEST_HARNESS }.to_owned()),
        Ok(_) => None,
    }
}

/// [`VmManager::refuses_harness`], as [`held_off`].
fn refused_harness(data: &Path, carried: &[String], harness: &str, routed: &dyn Fn(&Path, &[String]) -> Vec<&'static str>) -> Option<String> {
    let programs = launched_programs(harness);
    let started = routed(data, carried);
    match !programs.is_empty() {
        true if programs.iter().all(|program| started.contains(program)) => None,
        true if programs.iter().all(|program| carried.iter().any(|name| name == program)) => Some(HARNESS_NOT_SET_UP.to_owned()),
        _ => Some("This thread's agent cannot run in an Isolated VM on this machine, and an isolated thread's agent runs only there: it does not run".to_owned()),
    }
}

/// The pinned builds of the harnesses `image` does not carry itself: one it
/// says it carries is always its own.
fn beside(image: &image::Image) -> Vec<crate::harness_install::GuestPin> {
    let carried = image.harnesses();
    layer::pinned().iter().filter(|pin| !carried.contains(&pin.program)).cloned().collect()
}

/// The programs `harness` is run as, where a launcher is made for each: one, but
/// Antigravity's two (its own server on an account, google's CLI through a
/// gateway), of which a turn may ask either. None for any other: it runs in no
/// VM.
fn launched_programs(harness: &str) -> Vec<&'static str> {
    let vars: &[&str] = match crate::harness_install::override_var(harness) {
        Some(var) => &[var],
        None => match pill_proto::api::harness_id(harness).as_str() {
            "antigravity" => &["ANTIGRAVITY_ACP_EXECUTABLE", zeron_harness::acp::ANTIGRAVITY_CLI_EXECUTABLE_ENV],
            // Those Pill does not ship, each by the variable its driver reads. No
            // agent of the ACP registry is here: it is whatever its entry says, no
            // build of it is pinned, and where it keeps a credential, or sends one,
            // is not known.
            "cursor" => &[zeron_harness::cursor::EXECUTABLE_ENV],
            "devin" => &["DEVIN_EXECUTABLE"],
            "fx" => &["FX_EXECUTABLE"],
            "grok" => &["GROK_EXECUTABLE"],
            "hermes" => &["HERMES_EXECUTABLE"],
            _ => &[],
        },
    };
    let programs: Vec<&'static str> = vars.iter().filter_map(|var| exec::LAUNCHED.iter().find(|(launched, _)| launched == var)).map(|(_, name)| *name).collect();
    if programs.len() == vars.len() { programs } else { Vec::new() }
}

/// Where `folder` leads, links followed, once that is found fit to share
/// ([`share_refused`]): what was checked is what is given, never `folder`
/// looked up a second time.
fn share_checked(folder: &Path, data: &Path, key: &str) -> Result<PathBuf, String> {
    share_checked_beside(folder, data, key, &homes())
}

/// The person's home folder, by every name this machine gives it: `HOME`,
/// and on Windows (where a service or a plain console has no `HOME`)
/// `USERPROFILE` and `HOMEDRIVE` with `HOMEPATH`.
fn homes() -> Vec<PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
    let mut homes: Vec<PathBuf> = var("HOME").map(PathBuf::from).into_iter().collect();
    if cfg!(windows) {
        homes.extend(var("USERPROFILE").map(PathBuf::from));
        if let (Some(mut drive), Some(path)) = (var("HOMEDRIVE"), var("HOMEPATH")) {
            drive.push(path);
            homes.push(drive.into());
        }
        // A shell's own spelling (`/c/Users/ada`) names nothing here.
        homes.retain(|home| home.is_absolute());
    }
    homes
}

/// [`share_checked`], with the home folder known by `homes`.
fn share_checked_beside(folder: &Path, data: &Path, key: &str, homes: &[PathBuf]) -> Result<PathBuf, String> {
    if !folder.is_absolute() {
        return Err("This thread's folder is not a full path, so it is not shared into an Isolated VM".into());
    }
    // What cannot be followed to where it leads is judged by no name of its
    // own: not the folder, nor what it is held against.
    let looked_at = |path: &Path| {
        paths::resolved_or_refused(path).map_err(|err| {
            tracing::info!(folder = %path.display(), error = %err, "a folder could not be followed to where it leads");
            "This thread's folder could not be checked, so it is not shared into an Isolated VM".to_owned()
        })
    };
    let (folder, data) = (looked_at(folder)?, looked_at(data)?);
    // Pill's own data too, wherever the node's is: its VMs' short sockets.
    let sockets = short_socket_parents().iter().map(|parent| looked_at(parent)).collect::<Result<Vec<PathBuf>, String>>()?;
    let homes = homes.iter().map(|home| looked_at(home)).collect::<Result<Vec<PathBuf>, String>>()?;
    if cfg!(windows) {
        if homes.is_empty() {
            // Never taken for "not the home folder".
            return Err("This machine does not say where its home folder is, so no folder is shared into an Isolated VM".into());
        }
        if let Err(why) = paths::host_to_guest_path(&folder) {
            tracing::info!(folder = %folder.display(), why, "a thread's folder has no place in a VM");
            return Err("This thread's folder is not on one of this machine's own drives, so it is not shared into an Isolated VM".into());
        }
    }
    // Whatever the letter case, where the system does not tell it apart.
    let found = folder;
    let [homes, sockets] = [homes, sockets].map(|paths| paths.iter().map(|path| told(path)).collect::<Vec<PathBuf>>());
    let (folder, data) = (told(&found), told(&data));
    // This thread's own folder, when its key is one plain name: another
    // thread's, `threads/` itself or a path that climbs out are not it.
    let own = {
        let mut parts = Path::new(key).components();
        match (parts.next(), parts.next()) {
            (Some(std::path::Component::Normal(_)), None) => Some(data.join(told(Path::new("threads"))).join(told(Path::new(key)))),
            _ => None,
        }
    };
    let is_own = own.as_deref() == Some(folder.as_path());
    let what = if folder.parent().is_none() {
        Some("the whole machine")
    } else if homes.contains(&folder) {
        Some("the home folder")
    } else if homes.iter().any(|home| home.starts_with(&folder)) {
        Some("a folder that holds the home folder")
    } else if data.starts_with(&folder) || sockets.iter().any(|sockets| sockets.starts_with(&folder)) {
        Some("a folder that holds pill's own data")
    } else if (folder.starts_with(&data) && !is_own) || sockets.iter().any(|sockets| folder.starts_with(sockets)) {
        // Inside the node's data, only this thread's own folder is shared.
        Some("part of pill's own data")
    } else {
        None
    };
    match what {
        Some(what) => Err(format!("This thread's folder is {what}, which is never shared into an Isolated VM")),
        None => Ok(found),
    }
}

/// `path` as it is compared with another: on Windows in any letter case
/// ([`paths::capitals`]).
fn told(path: &Path) -> PathBuf {
    if !cfg!(windows) {
        return path.to_owned();
    }
    paths::capitals(&path.to_string_lossy()).into()
}

/// Why a thread's folder is not shared though it was before, as a screen says
/// it.
const LEADS_ELSEWHERE: &str = "This thread's folder leads somewhere else than when its Isolated VM was made, so it is not shared. Stop the VM to use the folder as it is now";

/// The thread's own folder of the hub's skills
/// (`<data>/threads/<key>/.pill-skills`, [`crate::harness_tools::HUB_SKILLS_OWN`])
/// when its VM's `folder` is not the thread's own (a member's checkout it
/// shares): its skills are laid out there, not in `folder`, and its harness
/// pointed there, so the VM is given it too, read only, at the same path.
/// Never anything else of the thread's own folder (its overlays, its
/// record). None when `folder` is the thread's own (the VM sees its skills
/// in it), or `key` is not one plain name.
pub fn skills_share_path(folder: &Path, data: &Path, key: &str) -> Option<PathBuf> {
    let mut parts = Path::new(key).components();
    let (Some(std::path::Component::Normal(_)), None) = (parts.next(), parts.next()) else { return None };
    let own = data.join("threads").join(key);
    if paths::resolved(folder) == paths::resolved(&own) {
        return None;
    }
    Some(own.join(crate::harness_tools::HUB_SKILLS_OWN))
}

/// [`skills_share_path`] as a share of the VM's (`tag`): made when it is
/// not there yet, so a VM booted before its first skill is laid out sees
/// what is laid out later; read only. None when it is a link or not a
/// folder, or is reached through a link anywhere below pill's own data:
/// never followed out to the machine, not to make it either.
fn skills_share(folder: &Path, data: &Path, key: &str, tag: String) -> Option<Share> {
    share_skills_at(skills_share_path(folder, data, key)?, data, tag)
}

/// [`skills_share`], of the folder of skills at `path` in pill's own `data`.
fn share_skills_at(path: PathBuf, data: &Path, tag: String) -> Option<Share> {
    // Where it is, with pill's own data followed to where it leads and
    // nothing below it.
    let data_at = paths::resolved_or_refused(data).ok()?;
    let below = path.strip_prefix(data).ok()?;
    let mut at = data_at.clone();
    for part in below.components() {
        at.push(part);
        match std::fs::symlink_metadata(&at) {
            Ok(meta) if meta.is_dir() => {}
            // Not there yet, nor anything below it.
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => break,
            _ => {
                tracing::warn!(at = %at.display(), "a thread's own folder of skills is reached through a link, or through no folder: not shared into its VM");
                return None;
            }
        }
    }
    // Below where the data is, as it was just looked at.
    let at_first = data_at.join(below);
    let path = at_first.clone();
    if let Err(err) = std::fs::create_dir_all(&path) {
        tracing::warn!(at = %path.display(), "a thread's own folder of skills could not be made for its VM: {err}");
        return None;
    }
    if !std::fs::symlink_metadata(&path).is_ok_and(|meta| meta.is_dir()) {
        tracing::warn!(at = %path.display(), "a thread's own folder of skills is not a folder: not shared into its VM");
        return None;
    }
    // Asked again as it is shared: it is where it was looked for, or nowhere.
    let path = paths::plain(&std::fs::canonicalize(&path).ok()?);
    if told(&path) != told(&at_first) {
        tracing::warn!(at = %path.display(), "a thread's own folder of skills leads elsewhere: not shared into its VM");
        return None;
    }
    // An earlier node laid some out, its mark in each its owner's to write.
    #[cfg(unix)]
    if let Err(err) = at::open_path(&path).and_then(|held| crate::harness_tools::hold_to_reading(&held, crate::harness_tools::REMOVE_MAX_DEPTH)) {
        tracing::warn!(at = %path.display(), "not all of a thread's own skills could be made read only for its VM: {err}");
    }
    Some(Share { tag, path, read_only: true })
}

/// The kernel argument that has the guest mount the read-only `shares` so
/// (`vm/image/init`): the machine refuses their writes either way, but
/// virtio-fs does not tell the guest. Empty when none is; an image from
/// before it ignores it.
fn read_only_arg(shares: &[Share]) -> String {
    let tags: Vec<&str> = shares.iter().filter(|s| s.read_only).map(|s| s.tag.as_str()).collect();
    if tags.is_empty() { String::new() } else { format!(" pill.shares.ro={}", tags.join(",")) }
}

/// A share and where the guest mounts it, as its init reads them. One share may
/// be mounted at more than one place.
fn mount(tag: &str, at: &str) -> String {
    format!("{tag}:{}", hex(at))
}

fn hex(text: &str) -> String {
    text.bytes().map(|b| format!("{b:02x}")).collect()
}

fn quoted(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', "'\\''"))
}

/// What is kept in `<data>/vm/` of the threads that run in an Isolated VM: a
/// file for each, named by its id ([`VmManager::keep_in`]).
const KEPT_IN: &str = "isolated";
/// A file there while [`KEPT_IN`] may not name every thread that is kept in: all of it
/// was gone, and not each thread with a VM or a shell is known to be in it again
/// ([`VmManager::kept_in_is_whole`]).
const KEPT_IN_LOST: &str = "isolated-lost";
/// What is kept in `<data>/vm/` of threads let out while some VM that is theirs, or may be,
/// could not be read or was not removed yet: a folder for each such VM, with a file for
/// each thread ([`VmManager::keep_let_out`]).
const LET_OUT: &str = "let-out";

/// The threads kept in an Isolated VM on the node whose folder is `data`, read
/// at once and with no node running: as [`VmManager::is_kept_in`] says of each.
/// None where none ever was. An error where that cannot be told, of any of
/// them ([`KEPT_IN_LOST`] too, [`KEPT_IN`] gone with nothing to say so yet or a link in its
/// place, and `vm` on a disk that is away): whoever asks takes every thread to be.
pub(crate) fn isolated_keys_at(data: &Path) -> std::io::Result<HashSet<String>> {
    let vm = data.join("vm");
    while_none_is_lost(&vm, || {
        match kept_in_at(data).and_then(|kept| at::names(&kept)) {
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => match any_vm_or_shell(data) {
                true => Err(std::io::Error::other("which threads are isolated was lost, and there are VMs or shells of some")),
                false => Ok(HashSet::new()),
            },
            // (A name that is no text is no thread's id.)
            names => Ok(names?.iter().filter_map(|name| name.to_str()).map(str::to_owned).collect()),
        }
    })
}

/// What `read` finds of who is kept in, in `<data>/vm` (`vm`). An error where
/// [`KEPT_IN_LOST`] is there before it or after: a node may start, or run, meanwhile. That
/// all are kept in again takes it away, and who read before that may have read a part of
/// them; and that it was lost is on disk before [`KEPT_IN`] is made anew. So where `vm`
/// [`is_away`] before it or after.
fn while_none_is_lost<T>(vm: &Path, read: impl FnOnce() -> std::io::Result<T>) -> std::io::Result<T> {
    let whole = || {
        if is_away(vm) {
            return Err(std::io::Error::other("which threads are isolated is kept on a disk that is not there now"));
        }
        match may_be_there(&vm.join(KEPT_IN_LOST)) {
            true => Err(std::io::Error::other("which threads are isolated was lost, and not each is known to be kept in again yet")),
            false => Ok(()),
        }
    };
    whole()?;
    let found = read()?;
    whole()?;
    Ok(found)
}

/// Whether `<data>/vm` (`vm`) is a link that leads nowhere now: a person may keep it on
/// another disk, which is away. That says nothing of any thread, unlike a `vm` that is not
/// there, where none was ever kept in. (A disk that is away and leaves an empty folder where
/// it was cannot be told from one with nothing on it.)
fn is_away(vm: &Path) -> bool {
    is_a_link(vm) && std::fs::metadata(vm).is_err_and(|err| err.kind() == std::io::ErrorKind::NotFound)
}

/// Why nothing in `<data>/vm` (`vm`) can say of any thread whether it is kept in, if so.
/// Never so on a node that kept none in, but for a disk that is away. Nothing is opened to
/// tell.
fn untold(vm: &Path) -> Option<&'static str> {
    if is_away(vm) {
        return Some(VM_DISK_AWAY);
    }
    kept_in_is_other(vm).then_some(VM_KEPT_ELSEWHERE)
}

/// Whether nothing may say of any thread whether it is kept in ([`untold`]), now or later.
fn may_come_untold(vm: &Path) -> bool {
    is_a_link(vm) || kept_in_is_other(vm)
}

fn is_a_link(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|there| there.is_symlink())
}

/// What is at `path`, in a folder of `<data>/vm`: `None` where nothing is. It is asked of
/// that folder held open, for a disk that is away as a path is followed may be back a moment
/// later. An error where it cannot be told.
fn in_place(path: &Path) -> std::io::Result<Option<at::Kind>> {
    let not_told = || std::io::Error::other("the folder it would be in could not be looked in");
    let (Some(all), Some(name)) = (path.parent(), path.file_name()) else { return Err(not_told()) };
    let (Some(vm), Some(all_name)) = (all.parent(), all.file_name()) else { return Err(not_told()) };
    let found = match at::open_path(all) {
        Ok(all) => at::stat(&all, name).map(|there| there.kind),
        Err(err) if is_missing(&err) => match image::open_disk(vm)? {
            // (Not where one is there after all, or a link that leads nowhere.)
            Some(vm) => at::stat(&vm, all_name).and_then(|_| Err(not_told())),
            None => return Ok(None),
        },
        Err(err) => Err(err),
    };
    match found {
        Err(err) if is_missing(&err) => Ok(None),
        found => found.map(Some),
    }
}

/// Whether there is nothing at `path` ([`in_place`]), or what `is_none_of_it` says is none.
fn surely_not_there(path: &Path, is_none_of_it: impl Fn(at::Kind) -> bool) -> bool {
    in_place(path).is_ok_and(|there| there.is_none_or(is_none_of_it))
}

/// Whether [`KEPT_IN`] is gone from `<data>/vm` (`vm`), or something else is in its place
/// ([`kept_in_is_other`]). No loss by itself: it is not there before the first thread is
/// kept in either.
fn kept_in_is_gone(vm: &Path) -> bool {
    !may_be_there(&vm.join(KEPT_IN)) || kept_in_is_other(vm)
}

/// Whether what is in the place of [`KEPT_IN`] is no folder: a link too, wherever it leads,
/// for that is none of the node's making.
fn kept_in_is_other(vm: &Path) -> bool {
    std::fs::symlink_metadata(vm.join(KEPT_IN)).is_ok_and(|there| !there.is_dir())
}

/// [`KEPT_IN`] on the node whose folder is `data`, held open: whoever reads, writes or takes
/// away what is in it does so there, never through a link in its place.
fn kept_in_at(data: &Path) -> std::io::Result<at::Dir> {
    let vm = data.join("vm");
    at::open_dir(&at::open_path(&vm)?, KEPT_IN.as_ref()).map_err(|err| match kept_in_is_other(&vm) {
        true => std::io::Error::new(std::io::ErrorKind::InvalidData, "where it is kept which threads are isolated is a link, or no folder"),
        false => err,
    })
}

/// What says in `kept` ([`kept_in_at`]) that thread `key` is kept in, opened as `how` says: a
/// file, come to through no link.
fn open_mark(kept: &at::Dir, key: &str, how: at::OpenFile) -> std::io::Result<std::fs::File> {
    let mark = at::open_file(kept, key.as_ref(), how.nonblocking())?;
    match at::fstat(&mark)?.kind {
        at::Kind::File => Ok(mark),
        _ => Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "what says that a thread is isolated is no plain file")),
    }
}

/// Whether [`KEPT_IN`] in `<data>/vm` (`vm`) names every thread that is kept in, as far as
/// that is told with nothing opened: neither lost, as far as is known, nor gone from beside
/// what a thread is given only once it is kept in.
fn none_seems_lost(vm: &Path) -> bool {
    let beside = || [SHIMS, image::META].iter().any(|name| may_be_there(&vm.join(name)));
    !may_be_there(&vm.join(KEPT_IN_LOST)) && !(kept_in_is_gone(vm) && beside())
}

/// The threads known not to be kept in, each until it is ([`VmManager::keep_in`]): out,
/// though what is left of them, or nothing that can be read, says otherwise
/// ([`VmManager::is_kept_in`]). It lasts as long as the node runs.
///
/// Those let out while who is kept in was lost ([`KEPT_IN_LOST`], or before that was
/// noticed). And while `<data>/vm` is a link, for the disk it leads to may be away later,
/// each that was let out, made, or seen to be out with the disk there. One let out while
/// the disk is away is kept in again once it is back, where that still says so, until its
/// next turn on the machine; one removed meanwhile is held so too, until it is let out then
/// ([`VmManager::removed`]). Of a node that starts with the disk away nothing is known but
/// what comes after: a helper from before is held until the disk is back, or it has a turn of
/// its own from the hub.
#[derive(Default)]
struct KnownOut {
    keys: HashSet<String>,
    /// How often a thread was said to be out, or in: what was seen of one meanwhile may be
    /// from before that.
    said: u64,
}

impl KnownOut {
    /// Thread `key` is out from now on, or is not.
    fn say(&mut self, key: &str, out: bool) {
        self.said += 1;
        self.set(key, out);
    }

    /// Thread `key` was seen to be out, or not to be, by one who began to look at `since`
    /// ([`KnownOut::said`]). Nothing where anything was said since: a thread being kept in
    /// just then would be taken for one that is out.
    fn saw(&mut self, key: &str, out: bool, since: u64) {
        if self.said == since {
            self.set(key, out);
        }
    }

    fn set(&mut self, key: &str, out: bool) {
        if !out {
            self.keys.remove(key);
        } else if !self.keys.contains(key) {
            self.keys.insert(key.to_owned());
        }
    }
}

/// Whether some thread has a VM or a shell on the node whose folder is `data`, or may: with
/// [`KEPT_IN`] gone, that was lost, for a thread is kept in before it has either.
fn any_vm_or_shell(data: &Path) -> bool {
    image::kept_ids(data).map_or(true, |ids| !ids.is_empty()) || shells_at(data).map_or(true, |shells| shells.is_some_and(|(keys, _)| !keys.is_empty()))
}

/// Whether anything is at `path`, a link itself too. What cannot be looked at may well be.
fn may_be_there(path: &Path) -> bool {
    !std::fs::symlink_metadata(path).is_err_and(|err| is_missing(&err))
}

fn is_missing(err: &std::io::Error) -> bool {
    err.kind() == std::io::ErrorKind::NotFound
}

/// Where in `<data>/vm/` the isolated threads' shells are, each in a folder of the
/// thread's id, and what each is called ([`VmManager::shim_at`]).
const SHIMS: &str = "shims";
const SHIM: &str = "bash";

/// Whether `key` is made as a thread's id is: nothing is kept, or found, under another.
fn is_a_threads(key: &str) -> bool {
    !key.is_empty() && key.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

/// The folder the shells are in on the node whose folder is `data`, held open: through no
/// link, which is none of the node's making. `NotFound` only where there is none, and not
/// where the disk it is on is away ([`image::open_vm_dir`]).
fn shims_at(data: &Path) -> std::io::Result<at::Dir> {
    at::open_dir(&image::open_vm_dir(data)?.ok_or(std::io::ErrorKind::NotFound)?, SHIMS.as_ref())
}

/// The threads that have a shell there ([`VmManager::write_shim`]), and the folder those
/// are in ([`shims_at`]). `None` where there never was one.
fn shells_at(data: &Path) -> std::io::Result<Option<(Vec<String>, at::Dir)>> {
    let shims = match shims_at(data) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        shims => shims?,
    };
    let keys = at::names(&shims)?.iter().filter_map(|name| name.to_str()).filter(|key| is_a_threads(key)).map(str::to_owned).collect();
    Ok(Some((keys, shims)))
}

/// The VM a shell [`VmManager::write_shim`] made runs its commands in, by how it
/// ends: the program and the socket before that may be an earlier release's.
fn vm_of_shim(shim: &str) -> Option<&str> {
    let (_, id) = shim.strip_suffix("' -- \"$@\"\n")?.rsplit_once(" --vm '")?;
    sockets::only_a_name(id).is_ok().then_some(id)
}

/// The shell of thread `key` in `shims` ([`VmManager::shims`]), held open to read, and what
/// it is: a file, come to through no link.
fn shell_in(shims: &at::Dir, key: &str) -> std::io::Result<(std::fs::File, std::fs::Metadata)> {
    let file = at::open_file(&at::open_dir(shims, key.as_ref())?, SHIM.as_ref(), at::OpenFile::read().nonblocking())?;
    if at::fstat(&file)?.kind != at::Kind::File {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    let meta = file.metadata()?;
    Ok((file, meta))
}

/// The VM the shell of thread `key` in `shims` runs its commands in, where that reads.
fn vm_named_in(shims: &at::Dir, key: &str) -> Option<String> {
    let (file, _) = shell_in(shims, key).ok()?;
    vm_of_shim(&std::io::read_to_string(file).ok()?).map(str::to_owned)
}

/// The VMs whose folders are to go, by id, each from before its removal begins until they
/// are gone: whether somebody removes them now. One does at a time: two that empty a
/// folder at once can each find what the other put there.
#[derive(Default)]
struct Unremoved(Mutex<BTreeMap<String, bool>>);

impl Unremoved {
    fn all(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, bool>> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Whoever calls removes the folders of VM `id` from now on, until what this gives is
    /// dropped. `None` where somebody does already.
    fn removing<'a>(&'a self, id: &'a str) -> Option<Removing<'a>> {
        if self.all().insert(id.to_owned(), true) == Some(true) {
            return None;
        }
        Some(Removing { of: self, id, gone: false })
    }

    /// As [`Unremoved::removing`], of one that would not go before, which may have gone since.
    /// Told of one moment: asked for a second time, one somebody else could not remove either
    /// would be taken for gone.
    fn again<'a>(&'a self, id: &'a str) -> Again<'a> {
        match self.all().get_mut(id) {
            Some(true) => Again::Going,
            Some(now) => {
                *now = true;
                Again::Taken(Removing { of: self, id, gone: false })
            }
            None => Again::Gone,
        }
    }

    /// Those that would not go, and that nobody removes now.
    fn left(&self) -> Vec<String> {
        self.all().iter().filter(|(_, now)| !**now).map(|(id, _)| id.clone()).collect()
    }

    /// `ids` are to go, and are tried later.
    fn leave(&self, ids: impl IntoIterator<Item = String>) {
        let mut all = self.all();
        for id in ids {
            all.entry(id).or_insert(false);
        }
    }

    /// Every one of them, being removed now or not.
    fn ids(&self) -> Vec<String> {
        self.all().keys().cloned().collect()
    }

    fn contains(&self, id: &str) -> bool {
        self.all().contains_key(id)
    }
}

/// What becomes of the folders of a VM that would not go before ([`Unremoved::again`]).
enum Again<'a> {
    /// Whoever asked removes them from now on.
    Taken(Removing<'a>),
    /// Somebody else removes them now.
    Going,
    /// They went meanwhile.
    Gone,
}

#[cfg(all(test, unix))]
impl<'a> Again<'a> {
    fn taken(self) -> Removing<'a> {
        match self {
            Again::Taken(removing) => removing,
            Again::Going => panic!("somebody else removes it"),
            Again::Gone => panic!("it is gone"),
        }
    }
}

/// A VM's folders are being removed ([`Unremoved::removing`]). Unless they are said to be
/// `gone`, they are tried again later, and the VM is one of those to go throughout.
struct Removing<'a> {
    of: &'a Unremoved,
    id: &'a str,
    gone: bool,
}

impl Drop for Removing<'_> {
    fn drop(&mut self) {
        let mut all = self.of.all();
        if self.gone {
            all.remove(self.id);
        } else {
            all.insert(self.id.to_owned(), false);
        }
    }
}

/// Why there is nothing to go by of what a VM is ([`VmManager::kept_meta`]).
enum NoMeta {
    /// Nothing is kept of it, or nothing this node wrote: it is no VM's.
    Nobodys(String),
    /// It could not be read now, which says nothing of the VM.
    Unread(std::io::Error),
}

/// `take` ([`sessions::take`]), given the scratch folder in `dir`, the folder of a VM that is
/// about to go, once its owner is let in to both ([`linux::let_in_to_scratch`]). As with that
/// folder ([`REMOVE_WITHIN`]), asked again for a while: Windows moves no folder a
/// process just killed still has a file of open. It may wait.
fn take_in_time(dir: &Path, take: impl Fn(&Path) -> std::io::Result<usize>) -> std::io::Result<usize> {
    linux::let_in_to_scratch(dir);
    let tmp = dir.join("tmp");
    let until = std::time::Instant::now() + REMOVE_WITHIN;
    let mut backoff = driver::Backoff::new();
    loop {
        match take(&tmp) {
            Err(_) if cfg!(windows) && std::time::Instant::now() < until => std::thread::sleep(backoff.delay()),
            taken => return taken,
        }
    }
}

/// Why the folder of a VM stays ([`VmManager::has_ended`]).
fn not_ended() -> std::io::Error {
    std::io::Error::other("a process of the VM's has not ended yet, or whether one has cannot be told")
}

impl VmManager {
    pub fn new(data: &Path, driver: Arc<dyn MicroVmDriver>, clock: Arc<dyn Clock>, program: PathBuf) -> Arc<Self> {
        Self::new_with_capacity(data, driver, clock, program, None)
    }

    /// As [`VmManager::new`], held to what the machine has: its VMs awake
    /// never hold more memory or CPUs together than it keeps for them.
    pub fn new_with_capacity(data: &Path, driver: Arc<dyn MicroVmDriver>, clock: Arc<dyn Clock>, program: PathBuf, capacity: Option<HostCapacity>) -> Arc<Self> {
        let kind = driver.kind();
        let (changed, _) = tokio::sync::watch::channel(0);
        let manager = Arc::new_cyclic(|me| Self {
            // As the helpers and the sockets take it.
            data: paths::plain(data),
            sockets: sockets::Sockets::of(&paths::plain(data)),
            driver,
            clock,
            program,
            settings: RwLock::new(config::load(data)),
            probe: RwLock::new(Probe::no(kind, "the node has not looked yet")),
            vms: Mutex::new(HashMap::new()),
            changed,
            wake_gate: tokio::sync::Mutex::new(()),
            capacity: RwLock::new(capacity),
            auto_prewarm: AtomicBool::new(false),
            metrics: Counters::default(),
            pool: Arc::new(pool::OverlayPool::new(&paths::plain(data))),
            socket: Mutex::new(false),
            ran: AtomicBool::new(false),
            serving: AtomicBool::new(false),
            fetcher: Fetcher::default(),
            layers: layer::Layers::default(),
            offered: RwLock::new(None),
            layer_fetch: LayerFetch::default(),
            probe_gate: tokio::sync::Mutex::new(()),
            for_check: AtomicBool::new(false),
            new_launchers: AtomicBool::new(false),
            unremoved: Unremoved::default(),
            owed: owed::Owed::load(&paths::plain(data)),
            settling: Mutex::new(()),
            sessions_going: Mutex::new(()),
            unswept: Mutex::default(),
            known_out: Mutex::default(),
            unread: Mutex::default(),
            undecided: Mutex::default(),
            reaped: Mutex::default(),
            configuring: tokio::sync::Mutex::new(()),
            assigning: Mutex::new(()),
            me: me.clone(),
        });
        manager.load_instances();
        // Of VMs that are no more, whichever run of the node had them.
        *manager.unswept.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = manager.sockets.sweep();
        manager
    }

    /// This manager is `vm check`'s, or a test's of the VM itself: its one VM is
    /// the check's own, never a thread's, so it runs where threads are given none.
    pub fn set_for_check(&self) {
        self.for_check.store(true, Ordering::SeqCst);
    }

    /// VM `id` of thread `key`'s, let out since, was stopped, and something may run in it still.
    #[cfg(test)]
    pub(crate) fn owe_for_check(&self, id: &str, key: &str) {
        self.owed.owe_vm(id, key, false);
    }

    /// Why this node gives its threads no VM though this machine can run one:
    /// a harness that does not run in the VM would run on the machine (see the
    /// module). A fact of the image installed, of the harnesses fetched beside
    /// it and of the launchers there are, never a setting.
    fn threads_held_off(&self) -> Option<String> {
        if self.for_check.load(Ordering::SeqCst) {
            return None;
        }
        let why = held_off(&self.data, &self.carried(), &exec::routed)?;
        Some(if why == NO_GUEST_HARNESS { self.layers_say().map_or(why, str::to_owned) } else { why })
    }

    /// Whether what holds threads off (`why`) is only that nobody looks at the
    /// harnesses fetched beside the image while Isolated VMs are off
    /// ([`VmManager::look_at_layers`]). The machine is not unable to run one for
    /// that: said to be, its member could not turn them on again, which is what
    /// has them looked at. No thread is given a VM meanwhile all the same.
    fn unseen_while_off(&self, why: &str) -> bool {
        !self.settings().enabled && why != HARNESS_NOT_SET_UP && image::find(&self.data).is_ok_and(|image| !beside(&image).is_empty())
    }

    /// Whether a guest image that is not there is only not fetched yet, as
    /// Isolated VMs are off ([`VmManager::fetch_image`]). As with
    /// [`VmManager::unseen_while_off`], the machine is not unable to run one for
    /// that: turning them on is what has the image fetched. No thread is given a
    /// VM meanwhile ([`VmManager::usable`]).
    fn unfetched_while_off(&self) -> bool {
        !self.settings().enabled && self.fetcher.source.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some()
    }

    /// The builds a VM here is to be given beside `image`: those it does not
    /// carry itself, of the harnesses the member has.
    fn wanted(&self, image: &image::Image) -> Vec<crate::harness_install::GuestPin> {
        let offered = self.offered.read().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut pins = beside(image);
        pins.retain(|pin| offered.as_ref().is_some_and(|offered| offered.contains(&pin.harness)));
        pins
    }

    /// Takes the harnesses the member's settings have (by any of their names):
    /// what a VM lacks of them is fetched now, before a turn asks for it.
    pub async fn offer(&self, harnesses: &[String]) {
        let ids: std::collections::BTreeSet<String> = harnesses.iter().map(|name| pill_proto::api::harness_id(name)).collect();
        {
            let mut offered = self.offered.write().unwrap_or_else(std::sync::PoisonError::into_inner);
            if offered.as_ref() == Some(&ids) {
                return;
            }
            *offered = Some(ids);
        }
        // Before `run` a node's start looks by itself. Not whether the socket is
        // open (`serving`): a new node's waits for these very harnesses.
        if self.settings().enabled && self.ran.load(Ordering::SeqCst) {
            self.layer_fetch.anew();
            // To its end, though the order that brought them is dropped part way:
            // sent again they are the same, and nothing would look for them.
            let looked = self.to_its_end(|me| async move {
                me.probe().await;
                Ok(())
            });
            if let Err(err) = looked.await {
                tracing::warn!(error = %format!("{err:#}"), "the harnesses for isolated threads were not looked at");
            }
        }
    }

    /// The harnesses there are for a guest to run here, by their programs'
    /// names: those in the image, and those fetched whole beside it.
    fn carried(&self) -> Vec<String> {
        let Ok(image) = image::find(&self.data) else { return Vec::new() };
        let mut all = image.harnesses();
        all.extend(self.layers.ready(&self.wanted(&image)).into_iter().map(|pin| pin.program.clone()));
        all
    }

    /// Why a harness fetched beside the image is not there, while there is
    /// more to say than that it is not.
    fn layers_say(&self) -> Option<&'static str> {
        if self.layer_fetch.running.load(Ordering::SeqCst) {
            Some(DOWNLOADING_AGENTS)
        } else {
            self.layer_fetch.went_wrong().then_some(AGENTS_NOT_DOWNLOADED)
        }
    }

    /// Looks at the harnesses the image does not carry, and fetches those that
    /// are not there where the node may (`can_run`: this machine runs VMs).
    /// Nothing while Isolated VMs are off: a node's start waits for it.
    async fn look_at_layers(&self, can_run: bool) {
        if !self.settings().enabled {
            return;
        }
        let Ok(image) = image::find(&self.data) else { return };
        // Before what is wanted is: what is asked for from here on is told apart.
        let asked = self.layer_fetch.asked.load(Ordering::SeqCst);
        let (wanted, Some(me)) = (self.wanted(&image), self.me.upgrade()) else { return };
        let looked = tokio::task::spawn_blocking(move || {
            if !me.layer_fetch.swept.swap(true, Ordering::SeqCst) {
                layer::sweep(&me.data, layer::pinned());
            }
            let lost = me.layers.check(&me.data, &wanted);
            me.layer_fetch.lost(lost, me.clock.now());
            let ready: Vec<String> = me.layers.ready(&wanted).into_iter().map(|pin| pin.program.clone()).collect();
            wanted.into_iter().filter(|pin| !ready.contains(&pin.program)).collect::<Vec<_>>()
        });
        let missing = looked.await.unwrap_or_default();
        let may = can_run && self.fetcher.source.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some();
        if may && !missing.is_empty() && self.layer_fetch.may(self.clock.now()) {
            self.fetch_layers(missing, asked);
        }
    }

    /// Has the engine start by its launcher every harness there now is for a
    /// guest, and the hub told of one it had not.
    #[cfg(windows)]
    async fn refresh_launchers(&self) {
        let (data, carried) = (self.data.clone(), self.carried());
        // What their runs go to is there before the engine may start one.
        if self.ran.load(Ordering::SeqCst)
            && carried.iter().any(|name| exec::is_launched(name))
            && let Err(err) = self.open_socket()
        {
            tracing::warn!(error = %format!("{err:#}"), "the Isolated VM's exec socket did not start: no harness is started for it");
            return;
        }
        if tokio::task::spawn_blocking(move || exec::refresh_launchers(&data, &carried)).await.unwrap_or(false) {
            self.new_launchers.store(true, Ordering::SeqCst);
            self.told();
        }
    }

    /// Fetches `missing` in the background, one after another, unless a fetch
    /// runs: each is used as soon as it is there, whatever becomes of the next.
    /// `asked`: what [`LayerFetch::asked`] said as `missing` was looked for.
    fn fetch_layers(&self, missing: Vec<crate::harness_install::GuestPin>, asked: u64) {
        let Some(me) = self.me.upgrade() else { return };
        if self.layer_fetch.running.swap(true, Ordering::SeqCst) {
            return;
        }
        tokio::spawn(async move {
            let mut run = LayerRun { me: me.clone(), asked, failed: true };
            let mut failed = false;
            let last = missing.len().saturating_sub(1);
            for (n, pin) in missing.iter().enumerate() {
                tracing::info!(harness = pin.harness, version = pin.version, archives = pin.archives.len(), "a harness for isolated threads is not in the guest image: fetching its maker's build");
                match layer::fetch(&me.data, pin).await {
                    Ok(()) if n < last => {
                        me.probe().await;
                    }
                    Ok(()) => {}
                    Err(why) => {
                        failed = true;
                        tracing::warn!(harness = pin.harness, error = why, "a harness for isolated threads could not be fetched");
                    }
                }
            }
            run.failed = failed;
            drop(run);
            me.probe().await;
        });
    }

    /// Why a run of `harness` in a thread that has a VM must not start at all,
    /// if so: any harness but one its VM takes. Asked for every
    /// run such a thread starts (`before_run`), whichever of its harnesses it
    /// is for, and before its turn is given a VM.
    pub fn refuses_harness(&self, harness: &str) -> Option<String> {
        if self.for_check.load(Ordering::SeqCst) {
            return None;
        }
        let carried = self.carried();
        let why = refused_harness(&self.data, &carried, harness, &exec::routed)?;
        // One on its way says so; any other harness is refused for good.
        let on_its_way = launched_programs(harness).iter().any(|program| !carried.iter().any(|name| name == program) && layer::pinned().iter().any(|pin| pin.program == *program));
        Some(if on_its_way { self.layers_say().map_or(why, str::to_owned) } else { why })
    }

    /// The folder of `vm`'s to share as it boots, if it is there: where it led
    /// when it was given to the VM ([`Meta::resolved`]), looked at again as it
    /// is now. One that leads elsewhere since (another VM's guest, which holds
    /// the folder it is in, put a link in its place) is refused, wherever it
    /// leads: never followed out to the machine, nor to another folder of it.
    fn shared_folder(&self, vm: &Vm) -> Result<Option<PathBuf>, String> {
        let meta = vm.meta.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if std::fs::symlink_metadata(&meta.folder).is_err() {
            return Ok(None);
        }
        let now = share_checked(&meta.folder, &self.data, &meta.key)?;
        if !now.is_dir() {
            return Ok(None);
        }
        match meta.resolved {
            Some(before) if before != now => {
                tracing::warn!(vm = %meta.id, folder = %meta.folder.display(), before = %before.display(), now = %now.display(), "an isolated thread's folder leads elsewhere than when its VM was made: not shared");
                Err(LEADS_ELSEWHERE.into())
            }
            Some(before) => Ok(Some(before)),
            // Not there when it was given (or a VM from before this was kept):
            // where it leads the first time it is shared is its place.
            None => {
                vm.meta.write().unwrap_or_else(std::sync::PoisonError::into_inner).resolved = Some(now.clone());
                self.keep_meta(vm);
                Ok(Some(now))
            }
        }
    }

    /// What the machine has, from now (None: not held to it).
    pub fn set_capacity(&self, capacity: Option<HostCapacity>) {
        *self.capacity.write().unwrap_or_else(std::sync::PoisonError::into_inner) = capacity;
        self.refresh_pool();
    }

    pub fn capacity(&self) -> Option<HostCapacity> {
        *self.capacity.read().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The machine the VMs are held to, when it said anything of itself.
    fn host(&self) -> Option<HostCapacity> {
        self.capacity().filter(|h| h.total_ram_mb > 0 && h.total_cpus > 0)
    }

    /// How the VMs have woken since the node started.
    pub fn metrics(&self) -> VmMetrics {
        self.metrics.read()
    }

    /// Whether a VM is pre-warmed as soon as it is assigned (off unless
    /// set): its thread's first command then finds it up. Only into room
    /// already free; never at another VM's cost.
    pub fn set_auto_prewarm(&self, on: bool) {
        self.auto_prewarm.store(on, Ordering::SeqCst);
    }

    /// The overlay pool's formatter from now (None: the pool keeps
    /// nothing, and new VMs format their own overlay).
    pub fn set_overlay_formatter(&self, formatter: Option<PathBuf>) {
        self.pool.set_formatter(formatter);
        self.refresh_pool();
    }

    /// Overlays ready in the pool now.
    pub fn overlay_pool_ready(&self) -> usize {
        self.pool.ready()
    }

    /// Fills the overlay pool now, on this task's thread pool: what the
    /// background fill does, for a caller (a test) that waits for it.
    pub async fn fill_overlay_pool_now(&self) -> usize {
        self.refresh_targets();
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || pool.fill()).await.unwrap_or(0)
    }

    /// The most VMs awake at once here: the member's cap, and where the
    /// machine is known, no more than fit in it at the member's sizes.
    fn effective_max_vms(&self) -> u32 {
        let settings = self.settings();
        let cap = settings.max_vms.max(1);
        self.host().map_or(cap, |host| cap.min(host.most_vms_at(&settings).max(1)))
    }

    /// How many overlays the pool keeps ready for these settings.
    fn refresh_targets(&self) {
        let target = if self.settings().enabled { pool::POOL_MOST.min(self.effective_max_vms() as usize) } else { 0 };
        self.pool.set_target(target);
    }

    /// The pool as the settings want it now: emptied when the VM is off,
    /// topped up in the background while the node serves and can run VMs.
    fn refresh_pool(&self) {
        self.refresh_targets();
        if self.pool.target() == 0 {
            self.pool.drain();
        } else {
            self.replenish();
        }
    }

    fn replenish(&self) {
        let available = self.probe.read().unwrap_or_else(std::sync::PoisonError::into_inner).available;
        if !self.serving.load(Ordering::SeqCst) || !available || !self.pool.wants() {
            return;
        }
        let Ok(runtime) = tokio::runtime::Handle::try_current() else { return };
        let pool = self.pool.clone();
        runtime.spawn_blocking(move || {
            let made = pool.fill();
            if made > 0 {
                tracing::debug!(made, "overlays were made ready for new VMs");
            }
        });
    }

    /// Keeps what a VM is, for the node's next run too ([`image::write_meta`]).
    fn write_meta(&self, meta: &Meta) -> std::io::Result<()> {
        image::write_meta(&self.data, &meta.id, &serde_json::to_vec(meta)?)
    }

    /// As [`VmManager::write_meta`], of what `vm` is by now, and `vm` goes on whatever
    /// comes of it. Whoever changed `Vm::meta` calls it once it let go of that. One
    /// write at a time, each of what the VM is as it begins, so the last is never of
    /// an earlier change. Nothing of a VM being stopped for good: it is about to be
    /// forgotten. It waits for the disk: not on a thread others' work runs on
    /// ([`VmManager::where_it_may_wait`]).
    fn keep_meta(&self, vm: &Vm) {
        let _one = vm.writing.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        // (Asked with that held: whoever stops it waits for a write begun before.)
        if vm.is_stopping() {
            return;
        }
        let meta = vm.meta.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Err(err) = self.write_meta(&meta) {
            tracing::warn!(vm = %meta.id, error = %err, "what a VM is could not be kept: the node's next run has it as it was before");
        }
    }

    /// `work` for `vm` on a thread that may wait for the disk, or for who writes to it,
    /// and to its end though the one who asked goes.
    async fn where_it_may_wait<T: Send + 'static>(&self, vm: &Arc<Vm>, work: impl FnOnce(&Self, &Vm) -> T + Send + 'static) -> anyhow::Result<T> {
        let me = self.me.upgrade().ok_or_else(|| anyhow::anyhow!("the node is ending"))?;
        let vm = vm.clone();
        Ok(tokio::task::spawn_blocking(move || work(&me, &vm)).await?)
    }

    /// What VM `id` is, as this node kept it.
    fn kept_meta(&self, id: &str) -> Result<Meta, NoMeta> {
        let kept = image::read_meta(&self.data, id).map_err(|err| match err.kind() {
            std::io::ErrorKind::NotFound | std::io::ErrorKind::InvalidData => NoMeta::Nobodys(err.to_string()),
            _ => NoMeta::Unread(err),
        })?;
        let meta: Meta = serde_json::from_slice(&kept).map_err(|err| NoMeta::Nobodys(err.to_string()))?;
        self.of_thread(SESSIONS_DIR, &meta.key).map_err(|err| NoMeta::Nobodys(err.to_string()))?;
        Ok(Meta { id: id.to_owned(), ..meta })
    }

    /// VMs an earlier run of the node left: asleep, or to boot cold.
    ///
    /// A VM is what the node kept of it out of its VMM's reach
    /// ([`image::meta_path`]). Its folder says nothing of that: its VMM may write
    /// anything there, a `vm.json` like those older nodes kept included. One that
    /// nothing is kept of is nobody's, and goes: every one a node from before that
    /// was kept left, once. The harness sessions in it are its thread's still, where
    /// that thread's own shell says so ([`VmManager::keep_sessions_of`]).
    ///
    /// None is one again that was stopped, or whose thread was removed, while the disk was
    /// away ([`owed`]): those go last, once it is known which VM each thread has.
    fn load_instances(&self) {
        let vm = self.data.join("vm");
        // Stopped while the disk was away: none of them is a VM again.
        self.unremoved.leave(self.owed.vm_ids());
        if is_away(&vm) {
            // Nothing can be read, or kept, of any of them.
            tracing::warn!(link = %vm.display(), "the disk the Isolated VMs are kept on is not there: no VM is loaded, and a thread runs on this machine only once a turn of its own says so, or the node starts with the disk back");
            return;
        }
        if kept_in_is_other(&vm) {
            tracing::warn!(at = %vm.join(KEPT_IN).display(), "something else is where it is kept which threads are isolated, a link or no folder: until it is taken away no thread is isolated anew, and one runs on this machine only once a turn of its own says so");
        }
        // Before who is kept in is asked, and before any of the VMs is taken for its thread's.
        self.settle_threads();
        self.load_kept();
        self.remove_left();
    }

    /// As [`VmManager::load_instances`], with the disk there.
    fn load_kept(&self) {
        let entries = match std::fs::read_dir(image::instances_dir(&self.data)) {
            Ok(entries) => entries,
            // Nothing is forgotten either: they may be on a disk not there now.
            Err(err) => {
                if err.kind() != std::io::ErrorKind::NotFound {
                    tracing::warn!(error = %err, "the VMs' folders could not be listed: none is loaded");
                }
                // A thread let out meanwhile has none of them once they are there again.
                let vms = match image::kept_ids(&self.data) {
                    Ok(ids) => {
                        let any = !ids.is_empty();
                        *self.unread.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = ids;
                        any
                    }
                    Err(err) => {
                        tracing::warn!(error = %err, "what is kept of the VMs could not be looked through: one whose thread is let out now may be its again");
                        true
                    }
                };
                // (Whole again only once the VMs were looked through: a later start's to say.)
                self.keep_in_by_shells(vms);
                return;
            }
        };
        let (mut found, mut nobodys) = (Vec::new(), Vec::new());
        for entry in entries.flatten() {
            let dir = entry.path();
            // One whose name is no id is no VM's of this node's: left as it is.
            let Some(id) = dir.file_name().and_then(|name| name.to_str()).filter(|name| sockets::only_a_name(name).is_ok()) else {
                tracing::warn!(folder = %dir.display(), "a folder among the VMs' own has a name no VM has: not loaded");
                continue;
            };
            // What an earlier run left running for it is stopped first: a
            // VM is never booted twice on one disk.
            linux::reap_stale(&self.data, id);
            // It would not go just now.
            if self.unremoved.contains(id) {
                continue;
            }
            match self.kept_meta(id) {
                // Its thread is no more, and could not be let out yet.
                Ok(meta) if self.owed.has_thread(&meta.key) => {
                    tracing::warn!(vm = id, thread = %meta.key, "a VM's thread was removed: it goes too");
                    self.owed.owe_vm(id, &meta.key, false);
                    self.unremoved.leave([id.to_owned()]);
                }
                Ok(meta) => found.push((meta, dir)),
                Err(NoMeta::Nobodys(why)) => nobodys.push((id.to_owned(), dir, why)),
                Err(NoMeta::Unread(err)) => {
                    tracing::warn!(vm = id, error = %err, "what a VM is could not be read now: not loaded, and left for the node's next start");
                    self.unread.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(id.to_owned());
                }
            }
        }
        // Its thread was let out while what it is could not be read, and may have been
        // kept in again since: nothing of it is the thread's any more. Where that cannot be
        // told now, it is as one that is not read: neither the thread's nor gone.
        found.retain(|(meta, _)| match self.was_let_out(&meta.id, &meta.key) {
            Ok(false) => true,
            Ok(true) => {
                tracing::warn!(vm = %meta.id, thread = %meta.key, "a VM's thread was let out while what the VM is could not be read: removed");
                self.remove_now_or_later(&meta.id);
                false
            }
            Err(err) => {
                tracing::warn!(vm = %meta.id, thread = %meta.key, error = %err, "whether a VM's thread was let out could not be read now: not loaded, and left for the node's next start");
                self.unread.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(meta.id.clone());
                false
            }
        });
        // Before what follows asks who is kept in: with nothing left to say so of a thread
        // whose VM was stopped but its shell.
        let all_read = self.unread.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_empty();
        let (known, by_shells) = self.keep_in_by_shells(!found.is_empty() || !all_read);
        let mut all_kept_in = all_read && by_shells;
        // (Every shell is read for it: only where one is asked about.)
        let last_vms = if nobodys.is_empty() && found.is_empty() { HashMap::new() } else { self.last_vms() };
        for (id, dir, why) in nobodys {
            // (Any other VM of the thread's is an earlier one, below.)
            let mut whose = last_vms.iter().filter(|(_, last)| **last == id).map(|(key, _)| key);
            if let (Some(key), None) = (whose.next(), whose.next())
                && !self.owed.has_thread(key)
                && self.is_kept_in(key)
            {
                // Let out since, though its shell would not go: nothing in it is the thread's.
                match self.was_let_out(&id, key) {
                    Ok(false) => self.keep_sessions_of(key, &dir, sessions::take),
                    Ok(true) => {}
                    Err(err) => {
                        tracing::warn!(vm = id, thread = key, error = %err, "whether a VM's thread was let out could not be read now: its folder is left for the node's next start");
                        self.undecided.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(id);
                        continue;
                    }
                }
            }
            tracing::warn!(vm = id, why, "a VM's folder that nothing trusted says what it is: removed");
            self.remove_now_or_later(&id);
        }
        image::sweep_meta(&self.data);
        // A thread let out, or removed, while what its VM is could not be read has that
        // VM no more, and nothing of what it ran there ([`VmManager::let_out`]). A
        // thread is kept in, on disk, before it has a VM: one that is not was let out.
        // Where what says so may not name them all, each is kept in again, below.
        found.retain(|(meta, _)| {
            let kept = !known || self.is_kept_in(&meta.key);
            if !kept {
                tracing::warn!(vm = %meta.id, thread = %meta.key, "a VM's thread no longer runs in one: removed");
                self.remove_let_out(&meta.id, &meta.key);
            }
            kept
        });
        // A thread has one VM, the last it was given: an earlier one is there still
        // where the node ended as it was removed, or could not read what it is as it
        // last started, and goes now: left, it would be the thread's again once the
        // last is gone. The thread's shell is the last one's: where that was stopped
        // since, every one there is is an earlier one, and the thread has none now. Its
        // next is given what is kept, the last one's before any of theirs.
        found.sort_by(|(a, _), (b, _)| (b.started_at, &b.id).cmp(&(a.started_at, &a.id)));
        let mut threads: HashSet<String> = {
            let unread = self.unread.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let there = |id: &String| unread.contains(id) || found.iter().any(|(meta, _)| meta.id == *id);
            found.iter().map(|(meta, _)| &meta.key).filter(|key| last_vms.get(*key).is_some_and(|last| !there(last))).cloned().collect()
        };
        // Kept in without a VM to say so at a later start: one that cannot be has its VM
        // still.
        threads.retain(|key| self.keep_in_existing(key).is_ok());
        let (found, earlier): (Vec<_>, Vec<_>) = found.into_iter().partition(|(meta, _)| threads.insert(meta.key.clone()));
        // The latest first: of each harness's sessions the latest are kept, and those of
        // an earlier VM go with it. The last VM is given what is kept, below.
        for (meta, dir) in earlier {
            let last = found.iter().find(|(last, _)| last.key == meta.key);
            // The shell names the last one before this one goes: one that went on naming
            // this one would have the last taken for an earlier one, as the node next starts.
            if let Some((last, _)) = last
                && last_vms.get(&meta.key) != Some(&last.id)
                && let Err(err) = self.write_shim(&meta.key, &last.id)
            {
                tracing::warn!(vm = %meta.id, thread = %meta.key, error = %err, "a thread has a later VM than this one, and its shell could not be made that one's: left for the node's next start");
                self.unread.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(meta.id);
                continue;
            }
            tracing::warn!(vm = %meta.id, thread = %meta.key, "a thread has, or had, a later VM than this one: removed");
            let last = last.map(|(_, dir)| dir.join("tmp"));
            self.keep_sessions_of(&meta.key, &dir, |tmp, store| sessions::take_missing(tmp, store, last.as_deref()));
            self.remove_now_or_later(&meta.id);
        }
        let image = image::find(&self.data).ok().map(|image| BootedImage::of(&image));
        let mut vms = self.vms.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        for (mut meta, dir) in found {
            // A save the node was killed during left no mark: no state.
            driver::discard_partial_state(&dir.join("state"));
            // Saved by a node from before its image was kept: the one in use
            // now, before anything newer takes its place. Kept at once, so a
            // node restarted after that still knows.
            if meta.booted_image.is_none() && image.is_some() && dir.join("state").join(driver::SAVED).exists() {
                meta.booted_image = image.clone();
                if let Err(err) = self.write_meta(&meta) {
                    tracing::warn!(vm = %meta.id, error = %err, "the guest image a VM's saved state is of could not be kept");
                }
            }
            // Its thread is isolated (kept so by itself only since #55810),
            // and nothing of it runs yet: the node only starts.
            // Its shell was in the VM's folder then.
            let kept_in = self.keep_in_existing(&meta.key).and_then(|_| self.settle_in(&meta.key));
            all_kept_in &= kept_in.is_ok();
            // (Its shell all the same: it too says so.)
            let shim = self.write_shim(&meta.key, &meta.id);
            if let Err(err) = kept_in.and(shim) {
                tracing::warn!(vm = %meta.id, "that a VM's thread is isolated could not be kept: {err}");
            }
            // A node that ended as it stopped this one had taken them out. (On this
            // thread: the node only starts, and nothing else waits for it.)
            self.give_sessions(&meta.key, &dir);
            // The node may have ended before it kept that, as the VM was made.
            self.owed.followed(&meta.key, &meta.id);
            vms.insert(meta.id.clone(), Arc::new(Self::vm(meta, dir, 0)));
        }
        if all_kept_in && let Err(err) = self.kept_in_is_whole_again() {
            tracing::warn!(error = %err, "that every isolated thread is kept in again could not be kept: the node's next start does so once more");
        }
        drop(vms);
        self.sweep_let_out();
    }

    /// Whether [`KEPT_IN`] names every thread that is kept in
    /// ([`VmManager::kept_in_is_whole`]; `vms`: there are VMs). Where it may not, each
    /// thread that has a shell here is kept in again, for that goes as a thread is let
    /// out: one whose VM was stopped has nothing else left to say so. Its name is enough,
    /// whatever is in it: a thread wrongly kept in is out again by its next turn on the
    /// machine, and one wrongly out would run there. And whether all of those are now.
    fn keep_in_by_shells(&self, vms: bool) -> (bool, bool) {
        let shells = self.shells().map(|shells| shells.map_or_else(Vec::new, |(keys, _)| keys));
        if self.kept_in_is_whole(vms || shells.as_ref().map_or(true, |keys| !keys.is_empty())) {
            return (true, true);
        }
        let keys = match shells {
            Ok(keys) => keys,
            Err(err) => {
                tracing::warn!(error = %err, "which threads are isolated was lost, and their shells could not be looked through: one with no VM may be taken to be, until its next turn on the machine or a later start");
                return (false, false);
            }
        };
        let mut all = true;
        // (Not one that was removed, and could not be let out yet: its shell goes with it.)
        for key in keys.iter().filter(|key| !self.owed.has_thread(key)) {
            if let Err(err) = self.keep_in_existing(key) {
                tracing::warn!(thread = key, error = %err, "that a thread is isolated was lost, and could not be kept again");
                all = false;
            }
        }
        (false, all)
    }

    /// Whether [`KEPT_IN`] names every thread that is kept in, so that one it does not
    /// name was let out. Not where it is gone; nor from then on, though a thread kept in
    /// makes it anew, until every VM there was has been read and its thread kept in
    /// again, and each thread with a shell: a start cut short, or a VM not read, leaves
    /// that to the next. Nor where a link is in its place, which is none of the node's: it
    /// is as gone. `any`: there are VMs, or shells.
    fn kept_in_is_whole(&self, any: bool) -> bool {
        let vm = self.data.join("vm");
        if may_be_there(&vm.join(KEPT_IN_LOST)) {
            return false;
        }
        let gone = kept_in_is_gone(&vm);
        // On disk before the first thread is kept in again; and where something else is in
        // its place, before that is taken away.
        if any
            && gone
            && let Err(err) = self.kept_in_is_lost()
        {
            tracing::warn!(error = %err, "that which threads are isolated was lost could not be kept");
        }
        // (Nor where it cannot be looked at.)
        !gone && vm.join(KEPT_IN).is_dir()
    }

    /// [`KEPT_IN`] is gone, and is about to be made anew with not every thread in it: on
    /// disk before it is.
    fn kept_in_is_lost(&self) -> std::io::Result<()> {
        let vm = self.data.join("vm");
        std::fs::File::create(vm.join(KEPT_IN_LOST))?.sync_all()?;
        pill_platform::sealed_root::sync_dir(&vm)
    }

    /// [`KEPT_IN`] names every thread with a VM or a shell, on disk, from now on.
    fn kept_in_is_whole_again(&self) -> std::io::Result<()> {
        let vm = self.data.join("vm");
        let lost = vm.join(KEPT_IN_LOST);
        if std::fs::symlink_metadata(&lost).is_err_and(|err| err.kind() == std::io::ErrorKind::NotFound) {
            return Ok(());
        }
        if kept_in_is_other(&vm) {
            return Err(std::io::Error::other(VM_KEPT_ELSEWHERE));
        }
        match pill_platform::sealed_root::sync_dir(&vm.join(KEPT_IN)) {
            // No thread has a VM, or a shell, any more.
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            synced => synced?,
        }
        pill_platform::sealed_root::sync_dir(&vm)?;
        std::fs::remove_file(lost)
    }

    fn vm(meta: Meta, dir: PathBuf, now: u64) -> Vm {
        Vm {
            meta: RwLock::new(meta),
            dir,
            slot: tokio::sync::Mutex::new(None),
            state: Mutex::new(VmState::Sleeping),
            stopping: tokio::sync::watch::Sender::new(false),
            running: AtomicUsize::new(0),
            idle_since: AtomicU64::new(now),
            ballooned: AtomicBool::new(false),
            prewarmed: AtomicBool::new(false),
            allocated_memory_mb: AtomicU32::new(0),
            allocated_cpus: AtomicU32::new(0),
            keeping: tokio::sync::Mutex::new(()),
            writing: Mutex::new(()),
        }
    }

    pub fn data(&self) -> &Path {
        &self.data
    }

    /// What a thread's commands and harness go to.
    pub fn exec_socket(&self) -> PathBuf {
        self.sockets.exec()
    }

    /// Where the guest agent of VM `id` is reached.
    pub fn guest_socket(&self, id: &str) -> PathBuf {
        self.sockets.guest(id)
    }

    /// Where the network process of VM `id` listens for its VMM (Windows).
    pub fn net_socket(&self, id: &str) -> PathBuf {
        self.sockets.net(id)
    }

    /// Where the egress proxy of VM `id`'s harness listens.
    pub fn egress_socket(&self, id: &str) -> PathBuf {
        self.sockets.egress(id)
    }

    pub fn settings(&self) -> VmSettings {
        *self.settings.read().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn told(&self) {
        self.changed.send_modify(|n| *n += 1);
    }

    /// Changes to what the node would report.
    pub fn subscribe(&self) -> tokio::sync::watch::Receiver<u64> {
        self.changed.subscribe()
    }

    /// Looks again at what this machine has: the hypervisor and VMM, the
    /// guest image, a socket path that fits.
    pub async fn probe(&self) -> Probe {
        let _gate = self.probe_gate.lock().await;
        self.steer();
        let mut found = self.driver.probe().await;
        // What threads need besides: the harnesses for the guest; and on Windows
        // the engine told to start them by their launchers, those of an image
        // installed or a harness fetched as the node runs too (elsewhere each
        // run is told its own, there since the node started).
        if !self.for_check.load(Ordering::SeqCst) {
            self.look_at_layers(found.available).await;
            #[cfg(windows)]
            self.refresh_launchers().await;
        }
        let held_off = self.threads_held_off();
        let unseen = held_off.as_deref().is_some_and(|why| self.unseen_while_off(why));
        // An image that is not there is fetched below, on every system.
        let no_image = image::find(&self.data).is_err();
        if let Some(why) = held_off.filter(|_| found.available && !unseen && !no_image) {
            // Said as it is for a thread, to the hub too: none here.
            found = Probe::no(found.driver, why);
        }
        let sockets = if found.available { self.sockets.ready() } else { Ok(()) };
        // Nor is it said to be there before what its runs go to is. (Where that
        // has no place to be, this is said below.)
        let no_place = sockets.is_err() && self.sockets.all_must_fit();
        if found.available && !unseen && !no_image && !no_place && self.ran.load(Ordering::SeqCst) && self.open_socket().is_err() {
            found = Probe::no(found.driver, HARNESS_NOT_SET_UP);
        }
        if found.available {
            let installed = image::find(&self.data);
            if let Ok(image) = &installed {
                // Whatever comes of it, this one stays in use meanwhile: what
                // the machine is said to run never hangs on a newer image.
                self.refresh_image(image);
            }
            if let Err(why) = installed
                && !self.unfetched_while_off()
            {
                // The hypervisor is there and the image is not (or not one
                // this machine boots): the node fetches it, where it may.
                let why = match self.fetch_image() {
                    Fetching::Now => DOWNLOADING_IMAGE.to_owned(),
                    Fetching::Failed => IMAGE_NOT_DOWNLOADED.to_owned(),
                    Fetching::No => why,
                };
                found = Probe::no(found.driver, why);
            } else if let Err(why) = sockets {
                tracing::info!(error = %format!("{why:#}"), "the node's folder is too deep for a VM's sockets");
                found = Probe::no(found.driver, "pill's folder on this machine is too deep for an Isolated VM");
            }
        }
        let was = std::mem::replace(&mut *self.probe.write().unwrap_or_else(std::sync::PoisonError::into_inner), found.clone());
        if was != found {
            self.told();
            if found.available {
                self.replenish();
            }
        }
        found
    }

    /// Tells the driver what its choice hangs on: VMs awake (it is kept),
    /// and the driver that saved those asleep with a state (preferred).
    fn steer(&self) {
        let vms: Vec<Arc<Vm>> = self.vms.lock().unwrap_or_else(std::sync::PoisonError::into_inner).values().cloned().collect();
        let awake = vms.iter().any(|vm| vm.state() != VmState::Sleeping);
        let saved_by = vms
            .iter()
            .filter(|vm| vm.dir.join("state").join(driver::SAVED).exists())
            .map(|vm| vm.meta.read().unwrap_or_else(std::sync::PoisonError::into_inner).driver.unwrap_or_else(legacy_driver))
            .next();
        self.driver.steer(awake, saved_by);
    }

    /// What the node says of its VM.
    pub fn report(&self) -> VmReport {
        let probe = self.probe.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let vms = self.vms.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut active: Vec<ActiveVm> = vms
            .values()
            .map(|vm| {
                let meta = vm.meta.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
                let idle = vm.idle_since.load(Ordering::SeqCst);
                ActiveVm {
                    id: meta.id.clone(),
                    compartment: meta.compartment.clone(),
                    thread: ThreadId::parse(&meta.key).ok(),
                    label: meta.label.clone(),
                    started_at: meta.started_at as i64,
                    idle_since: (idle > 0).then_some(idle as i64),
                    state: vm.state(),
                    // As it last booted; before that, as it will.
                    network: Some(meta.booted_network.unwrap_or_else(|| self.network_now(&meta))),
                }
            })
            .collect();
        active.sort_by(|a, b| (a.started_at, &a.id).cmp(&(b.started_at, &b.id)));
        VmReport { available: probe.available, reason: probe.reason, driver: probe.driver, settings: self.settings(), active }
    }

    /// Whether a thread's commands may run in a VM now, or why not.
    pub fn usable(&self) -> Result<(), String> {
        // What the last look said first: it knows what is on its way.
        let probe = self.probe.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if !probe.available {
            return Err(format!("this machine cannot run an Isolated VM: {}", probe.reason.unwrap_or_else(|| "its machine cannot run one".into())));
        }
        if !self.settings().enabled {
            return Err("this machine's Isolated VM is off".into());
        }
        // As it is now, whatever was so then.
        if let Some(why) = self.threads_held_off() {
            return Err(format!("this machine cannot run one for it: {why}"));
        }
        Ok(())
    }

    /// Runs `work` to its end, whatever becomes of the one who waits for it:
    /// an order of the hub's is dropped part way when the line to the hub ends.
    async fn to_its_end<T, F>(&self, work: impl FnOnce(Arc<Self>) -> F) -> anyhow::Result<T>
    where
        T: Send + 'static,
        F: Future<Output = anyhow::Result<T>> + Send + 'static,
    {
        let me = self.me.upgrade().ok_or_else(|| anyhow::anyhow!("the node is ending"))?;
        tokio::spawn(work(me)).await?
    }

    /// Takes the member's settings. Turned off, every VM stops and its
    /// folder goes: to the last one though the order is cut short, and said
    /// to be done only then, to one that asks for the same again too.
    pub async fn configure(&self, settings: VmSettings) -> anyhow::Result<()> {
        settings.check().map_err(|why| anyhow::anyhow!(why))?;
        self.to_its_end(move |me| async move {
            let _one = me.configuring.lock().await;
            me.take_settings(settings).await
        })
        .await
    }

    async fn take_settings(&self, settings: VmSettings) -> anyhow::Result<()> {
        if settings == self.settings() {
            if !settings.enabled {
                // Off already, but a node that ended as it stopped them left some.
                self.stop_all().await;
            }
            return Ok(());
        }
        config::save(&self.data, &settings)?;
        let was_on = self.settings().enabled;
        *self.settings.write().unwrap_or_else(std::sync::PoisonError::into_inner) = settings;
        if settings.enabled && !was_on {
            // Turned on: a guest image it lacks is fetched now, whatever
            // an earlier failure's backoff said.
            self.layer_fetch.anew();
            self.retry_image_fetch_now();
            // What was not looked at while they were off, before a turn comes.
            self.probe().await;
        }
        if !settings.enabled {
            self.stop_all().await;
        } else {
            // Fewer at once, or less of the machine: idle ones past the new
            // budget sleep now (one pre-warmed and never used first). Busy
            // ones finish what they run and sleep at their idle time.
            let _gate = self.wake_gate.lock().await;
            while self.over_budget(&settings).is_some() {
                if !self.sleep_longest_idle(None).await {
                    break;
                }
            }
        }
        self.refresh_pool();
        self.told();
        Ok(())
    }

    /// What the VMs awake now hold together, but `not`: how many, their
    /// memory (MB) and their CPUs, as each was let in with.
    fn held_except(&self, not: Option<&str>) -> (usize, u64, u32) {
        let awake = self.awake_except(not);
        let memory = awake.iter().map(|vm| u64::from(vm.allocated_memory_mb.load(Ordering::SeqCst))).sum();
        let cpus = awake.iter().map(|vm| vm.allocated_cpus.load(Ordering::SeqCst)).sum();
        (awake.len(), memory, cpus)
    }

    /// The cap the VMs awake are past under `settings`, if any.
    fn over_budget(&self, settings: &VmSettings) -> Option<Full> {
        let (count, memory, cpus) = self.held_except(None);
        if count > settings.max_vms.max(1) as usize {
            return Some(Full::Count { cap: settings.max_vms.max(1) as usize });
        }
        let host = self.host()?;
        if memory > host.safe_ram_mb() {
            return Some(Full::Memory { safe: host.safe_ram_mb(), held: memory, asked: 0 });
        }
        if cpus > host.safe_cpus() {
            return Some(Full::Cpus { safe: host.safe_cpus(), held: cpus, asked: 0 });
        }
        None
    }

    /// The cap one more VM, `id`, of `memory_mb` and `cpus` would go past
    /// beside the VMs awake now, if any.
    fn no_room(&self, id: &str, memory_mb: u32, cpus: u32) -> Option<Full> {
        let (count, memory, held_cpus) = self.held_except(Some(id));
        let cap = self.settings().max_vms.max(1) as usize;
        if count >= cap {
            return Some(Full::Count { cap });
        }
        let host = self.host()?;
        if memory + u64::from(memory_mb) > host.safe_ram_mb() {
            return Some(Full::Memory { safe: host.safe_ram_mb(), held: memory, asked: memory_mb });
        }
        if held_cpus + cpus > host.safe_cpus() {
            return Some(Full::Cpus { safe: host.safe_cpus(), held: held_cpus, asked: cpus });
        }
        None
    }

    /// Lets VM `id` in at `memory_mb` and `cpus`, the caller holding the
    /// wake gate: what it holds is counted from here, and it is booting.
    /// Where it does not fit, idle VMs sleep to make room (`MakeRoom`), or
    /// it is refused (`SpareOnly`, or every VM awake busy).
    async fn admit(&self, vm: &Vm, id: &str, memory_mb: u32, cpus: u32, room: Room) -> anyhow::Result<()> {
        if let Some(host) = self.host() {
            // A machine with no memory to give a VM at all, said as
            // `HostCapacity::fits` says it.
            if host.safe_ram_mb() < u64::from(pill_proto::vm::VM_MEMORY_MIN_MB) {
                anyhow::bail!(
                    "this machine has {} of memory and keeps {} for itself, so it has none to give an Isolated VM: turn its Isolated VM off, or run VMs on a machine with more memory",
                    megabytes_text(host.total_ram_mb),
                    megabytes_text(host.total_ram_mb - host.safe_ram_mb())
                );
            }
            // One that could never fit: said so, nothing put to sleep for it.
            if u64::from(memory_mb) > host.safe_ram_mb() {
                anyhow::bail!(
                    "this machine can give its Isolated VMs at most {} of memory, so one VM of {} never fits: give each VM less memory in the node's settings",
                    megabytes_text(host.safe_ram_mb()),
                    megabytes_text(u64::from(memory_mb))
                );
            }
            if cpus > host.safe_cpus() {
                anyhow::bail!("this machine lets its Isolated VMs use at most {} CPUs, so one VM of {cpus} never fits: give each VM fewer CPUs in the node's settings", host.safe_cpus());
            }
        }
        let until = tokio::time::Instant::now() + STOPPING_WAIT;
        loop {
            // Watched before looking, so a VM that stops between the look
            // and the wait still wakes it.
            let mut changes = self.changed.subscribe();
            // Nor waited for once it is to stop itself (which is told too): its slot
            // is held here.
            vm.not_stopping()?;
            let Some(full) = self.no_room(id, memory_mb, cpus) else { break };
            if room == Room::SpareOnly {
                anyhow::bail!("no room is free to pre-warm a VM: {} is taken", full.limit());
            }
            if self.sleep_longest_idle(Some(id)).await {
                continue;
            }
            // A VM going to sleep (its state being saved) or being stopped
            // still holds what it holds until its VMM ends: waited for, never
            // counted as gone. Its slot is never taken here (the gate is
            // held, and a command waiting for the gate may hold that slot).
            let stopping = self.awake_except(Some(id)).iter().any(|other| other.state() == VmState::Stopping);
            let left = until.saturating_duration_since(tokio::time::Instant::now());
            if !stopping || left.is_zero() {
                anyhow::bail!(full.refusal());
            }
            let _ = tokio::time::timeout(left.min(std::time::Duration::from_secs(1)), changes.changed()).await;
        }
        vm.set(VmState::Booting);
        vm.allocated_memory_mb.store(memory_mb, Ordering::SeqCst);
        vm.allocated_cpus.store(cpus, Ordering::SeqCst);
        Ok(())
    }

    /// The VMs that hold CPU or memory now, but `not`: running, booting, or
    /// stopping while their VMM still runs (saving its state, or ending).
    /// One stopping that was asleep holds nothing, and is not counted.
    fn awake_except(&self, not: Option<&str>) -> Vec<Arc<Vm>> {
        self.vms
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .values()
            .filter(|vm| match vm.state() {
                VmState::Running | VmState::Booting => true,
                VmState::Stopping => vm.allocated_memory_mb.load(Ordering::SeqCst) > 0 || vm.allocated_cpus.load(Ordering::SeqCst) > 0,
                VmState::Sleeping => false,
            })
            .filter(|vm| not.is_none_or(|not| vm.meta.read().unwrap_or_else(std::sync::PoisonError::into_inner).id != not))
            .cloned()
            .collect()
    }

    /// Puts to sleep the running VM, other than `not`, that has had nothing
    /// to do the longest; one pre-warmed that no command has used yet goes
    /// before any that served commands. A VM running a command, or one whose
    /// slot another task holds (it is being woken or put to sleep), is never
    /// chosen. Whether one went to sleep.
    async fn sleep_longest_idle(&self, not: Option<&str>) -> bool {
        let mut idle: Vec<(u64, Arc<Vm>)> = self
            .awake_except(not)
            .into_iter()
            .filter(|vm| vm.state() == VmState::Running && vm.running.load(Ordering::SeqCst) == 0)
            .filter_map(|vm| {
                let since = vm.idle_since.load(Ordering::SeqCst);
                (since > 0).then_some((since, vm))
            })
            .collect();
        idle.sort_by_key(|(since, vm)| (!vm.prewarmed.load(Ordering::SeqCst), *since));
        for (_, vm) in idle {
            let Ok(mut slot) = vm.slot.try_lock() else { continue };
            if vm.running.load(Ordering::SeqCst) > 0 {
                continue;
            }
            if slot.is_none() {
                // Nothing runs it any more: it is asleep already.
                vm.set(VmState::Sleeping);
                self.told();
                return true;
            }
            self.sleep_held(&vm, &mut slot).await;
            return true;
        }
        false
    }

    /// What is kept of thread `key` by itself, not by its VM, in `<data>/vm/`:
    /// `kind` is what. Not of what a thread's id is made of: nowhere, so
    /// nothing is ever kept or found under another name.
    fn of_thread(&self, kind: &str, key: &str) -> std::io::Result<PathBuf> {
        if !is_a_threads(key) {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "not a thread's id"));
        }
        Ok(self.data.join("vm").join(kind).join(key))
    }

    /// Where it is kept that thread `key` runs in an Isolated VM: a file of
    /// its own, there while it does.
    fn isolated_at(&self, key: &str) -> std::io::Result<PathBuf> {
        self.of_thread(KEPT_IN, key)
    }

    /// The shell of isolated thread `key`: runs what it is given in the
    /// thread's VM. The thread's and not its VM's, so that it outlives the VM:
    /// a harness on the machine whose shell is missing takes the machine's own
    /// (Claude Code does), and one that finds no VM fails. It is named `bash`
    /// for a harness that goes by that.
    fn shim_at(&self, key: &str) -> std::io::Result<PathBuf> {
        Ok(self.of_thread(SHIMS, key)?.join(SHIM))
    }

    /// Makes the shell of thread `key` run its commands in VM `id`; whole at
    /// once, for a harness may be starting it. One it writes is on disk once this
    /// returns: a VM of the thread's that it does not name may be taken for an earlier
    /// one, and go ([`VmManager::load_instances`]). One that does so already is left as it
    /// is, and not synced again: most are as the node starts, which waits for this. (That
    /// one may not be on disk yet, where the node ended between putting it there and
    /// syncing its folder.)
    fn write_shim(&self, key: &str, id: &str) -> std::io::Result<()> {
        let at = self.shim_at(key)?;
        let says = format!("#!/bin/sh\nexec {} vm-exec --socket {} --vm '{id}' -- \"$@\"\n", quoted(&self.program), quoted(&self.exec_socket()));
        if self.has_shim(key, &says).unwrap_or(false) {
            return Ok(());
        }
        let part = at.with_file_name("part");
        let dir = at.parent().expect("a file in a folder");
        let anew = std::fs::symlink_metadata(dir).is_err();
        std::fs::create_dir_all(dir)?;
        std::fs::write(&part, says)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&part, std::fs::Permissions::from_mode(0o755))?;
        }
        // (It has what is in `part` on disk first, and the folder after; and asks again for a
        // while where Windows has the shell in use.)
        OsStorage.replace_atomic(&part, &at)?;
        if anew {
            // The one of them all, and `vm`.
            dir.ancestors().skip(1).take(2).try_for_each(pill_platform::sealed_root::sync_dir)?;
        }
        Ok(())
    }

    /// Whether the shell of thread `key` is as [`VmManager::write_shim`] makes one, with
    /// `says` in it. All of it is asked of the one file, held open.
    fn has_shim(&self, key: &str, says: &str) -> std::io::Result<bool> {
        let (file, meta) = shell_in(&self.shims()?, key)?;
        #[cfg(unix)]
        let runs = {
            use std::os::unix::fs::PermissionsExt;
            meta.permissions().mode() & 0o7777 == 0o755
        };
        #[cfg(not(unix))]
        let runs = true;
        Ok(runs && meta.len() == says.len() as u64 && std::io::read_to_string(file)? == says)
    }

    /// [`shims_at`], of this node.
    fn shims(&self) -> std::io::Result<at::Dir> {
        shims_at(&self.data)
    }

    /// [`shells_at`], of this node.
    fn shells(&self) -> std::io::Result<Option<(Vec<String>, at::Dir)>> {
        shells_at(&self.data)
    }

    /// The last VM each thread here was given, there still or not: the one its shell
    /// runs its commands in. Read where this node wrote them
    /// ([`VmManager::write_shim`]), which no VMM is let at, and through no link: one
    /// that is none of this node's making says nothing.
    fn last_vms(&self) -> HashMap<String, String> {
        let mut threads = HashMap::new();
        let (keys, shims) = match self.shells() {
            Ok(Some(shells)) => shells,
            Ok(None) => return threads,
            Err(err) => {
                tracing::warn!(error = %err, "the shells of the isolated threads could not be looked through");
                return threads;
            }
        };
        for key in keys {
            if let Some(id) = vm_named_in(&shims, &key) {
                threads.insert(key, id);
            }
        }
        threads
    }

    /// As [`VmManager::vm_of_shell`], where nothing may be taken for granted: an error where
    /// there may be a shell, and it cannot be read now.
    fn shell_names(&self, key: &str) -> std::io::Result<Option<String>> {
        match self.shims().and_then(|shims| std::io::read_to_string(shell_in(&shims, key)?.0)) {
            Ok(shell) => Ok(vm_of_shim(&shell).map(str::to_owned)),
            // (What is no file, or no text, is no shell of this node's making.)
            Err(err) if matches!(err.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::InvalidData) => Ok(None),
            Err(err) => Err(err),
        }
    }

    /// As [`VmManager::last_vms`], of thread `key` alone.
    fn vm_of_shell(&self, key: &str) -> Option<String> {
        vm_named_in(&self.shims().ok()?, key)
    }

    /// Moves the harness sessions of a VM of thread `key` that is about to go, whose folder
    /// is `dir`, to where its next VM is given them, as [`VmManager::take_sessions`] does:
    /// `take` says which ([`sessions::take`], or [`sessions::take_missing`] where the thread
    /// has, or had, a later VM). (On this thread, though it may wait: only as the node starts.
    /// Those of a VM whose disk was away are [`VmManager::take_owed_sessions`]'s.)
    fn keep_sessions_of(&self, key: &str, dir: &Path, take: impl Fn(&Path, &Path) -> std::io::Result<usize>) {
        match self.sessions_at(key).and_then(|store| take_in_time(dir, |tmp| take(tmp, &store))) {
            Ok(0) => {}
            Ok(folders) => tracing::info!(thread = key, folders, "the harness sessions in a VM's folder that goes are kept for its thread's next"),
            Err(err) => tracing::warn!(thread = key, error = %err, "a thread's harness sessions could not all be kept as its VM's folder goes"),
        }
    }

    /// Thread `key` runs in an Isolated VM from now on, whatever becomes of
    /// its VM and of this node, until a turn says otherwise
    /// ([`VmManager::let_out`]). Whether what the thread ran before is known
    /// to be ended ([`VmManager::settle_in`]): if not, the caller ends it.
    pub fn keep_in(&self, key: &str) -> std::io::Result<bool> {
        self.isolated_at(key)?;
        // One removed while the disk was away is here again. Not let out for that from here
        // on, nor by a later start: where that cannot be kept, it is not kept in.
        let _one = self.settling.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        self.owed.settle_thread(key)?;
        self.keep_in_existing(key)
    }

    /// As [`VmManager::keep_in`], of a thread that was already, as far as what is left of it
    /// says: as the node starts. That says nothing of whether it was removed since.
    fn keep_in_existing(&self, key: &str) -> std::io::Result<bool> {
        self.isolated_at(key)?;
        // No longer known to be out from here on, though it cannot be kept, or is already: by
        // one before this that failed once the file was made.
        self.known_out().say(key, false);
        let settled = self.make_mark(key);
        // Nor by who looked before the file was there.
        self.known_out().say(key, false);
        settled
    }

    /// As [`VmManager::keep_in`]: what says so, on disk.
    fn make_mark(&self, key: &str) -> std::io::Result<bool> {
        let vm = self.data.join("vm");
        if is_away(&vm) {
            return Err(std::io::Error::other("the disk the Isolated VMs are kept on is not there"));
        }
        let there = self.mark_of(key);
        if let Ok(said) = &there {
            return Ok(!said.is_empty());
        }
        // Gone while there are VMs, or shells of threads whose VMs were stopped, though none
        // of this node's making takes it away: made anew it names this thread alone, and
        // the others were not let out. (Not asked of `vms`: who loads them holds that.)
        if kept_in_is_gone(&vm) && any_vm_or_shell(&self.data) {
            tracing::warn!("which threads are isolated was lost: each with a VM or a shell is kept in again as the node next starts");
            self.kept_in_is_lost()?;
        }
        match there {
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => return Err(err),
            _ => {}
        }
        std::fs::create_dir_all(&vm)?;
        match at::make_dir(&at::open_path(&vm)?, KEPT_IN.as_ref(), 0o777) {
            Err(err) if err.kind() != std::io::ErrorKind::AlreadyExists => return Err(err),
            _ => {}
        }
        let kept = kept_in_at(&self.data)?;
        let mark = match open_mark(&kept, key, at::OpenFile::create_new(0o666)) {
            // Made meanwhile, and maybe not on disk yet.
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => open_mark(&kept, key, at::OpenFile::write()),
            made => made,
        };
        mark?.sync_all()?;
        // The folder, and `vm`, for the folder may be new: a VM may go for this next, and
        // nothing else then says that its thread is isolated.
        [&vm.join(KEPT_IN), &vm].into_iter().try_for_each(|dir| pill_platform::sealed_root::sync_dir(dir))?;
        Ok(false)
    }

    /// What is in the file that says that thread `key` is kept in: something once it is
    /// settled in ([`VmManager::settle_in`]). `NotFound` where there is none.
    fn mark_of(&self, key: &str) -> std::io::Result<Vec<u8>> {
        self.isolated_at(key)?;
        let mut said = Vec::new();
        std::io::Read::read_to_end(&mut open_mark(&kept_in_at(&self.data)?, key, at::OpenFile::read())?, &mut said)?;
        Ok(said)
    }

    /// Nothing thread `key` ran before it was kept in runs any more.
    pub fn settle_in(&self, key: &str) -> std::io::Result<()> {
        self.isolated_at(key)?;
        std::io::Write::write_all(&mut open_mark(&kept_in_at(&self.data)?, key, at::OpenFile::write())?, b"1")
    }

    /// Whether thread `key` is settled in an Isolated VM that is there: all it
    /// ran before was ended ([`VmManager::settle_in`]), so what it has up runs
    /// in that VM. Not where its move into one failed part-way, nor where its
    /// VM is gone: its next turn ends what is left first.
    pub fn is_settled_in_vm(&self, key: &str) -> bool {
        self.id_for(key).is_some() && self.mark_of(key).is_ok_and(|said| !said.is_empty())
    }

    /// Where the harness sessions of thread `key` are while it has no VM
    /// ([`sessions`]).
    fn sessions_at(&self, key: &str) -> std::io::Result<PathBuf> {
        self.of_thread(SESSIONS_DIR, key)
    }

    /// Moves the harness sessions kept of thread `key` into `dir`, the folder of
    /// a VM of its that has not booted. Without them it only starts afresh.
    fn give_sessions(&self, key: &str, dir: &Path) {
        match self.sessions_at(key).and_then(|store| sessions::give(&store, &dir.join("tmp"))) {
            Ok(0) => {}
            Ok(folders) => tracing::info!(thread = key, folders, "a thread's new VM has the harness sessions of the one before"),
            Err(err) => tracing::warn!(thread = key, error = %err, "a thread's harness sessions could not be given to its new VM: its harness starts afresh"),
        }
    }

    /// Has the guest of `vm`, which `running` runs, copy the harness sessions on
    /// its own disk to its scratch folder, where [`VmManager::take_sessions`]
    /// finds them, within `within`: once a copy under way is done, and then only
    /// what was written since. Without it what was copied before is kept.
    async fn keep_disk_sessions(&self, vm: &Vm, running: &dyn Running, within: std::time::Duration) {
        if let Some((tmp, cwd)) = self.keeps_disk_sessions(vm) {
            let copied = async {
                let _one = vm.keeping.lock().await;
                driver::keep_sessions(running.connect().await?, &tmp, &cwd, None).await
            };
            Self::said_of_sessions(vm, tokio::time::timeout(within, copied).await);
        }
    }

    /// As [`VmManager::keep_disk_sessions`], once the harness `of` in VM `id`
    /// ended, so that a VM that crashes later loses none of that run's. It wakes no
    /// VM and holds up no command; the VM is not put to sleep for being idle
    /// meanwhile, and one that stops waits for it a while (`Vm::keeping`).
    async fn keep_ended_sessions(&self, id: &str, of: &sessions::OnDisk) {
        let Some(vm) = self.by_id(id) else { return };
        let Some((tmp, cwd)) = self.keeps_disk_sessions(&vm) else { return };
        // Reached first: whoever holds the slot may wait for the copy under way,
        // which so never waits for the slot.
        let stream = {
            let slot = vm.slot.lock().await;
            let Some(running) = slot.as_ref().filter(|running| running.gone().is_none()) else { return };
            match tokio::time::timeout(driver::KEEP_ASLEEP_GRACE, running.connect()).await {
                Ok(Ok(stream)) => stream,
                Ok(Err(err)) => return Self::said_of_sessions(&vm, Ok(Err(err))),
                Err(late) => return Self::said_of_sessions(&vm, Err(late)),
            }
        };
        let _one = vm.keeping.lock().await;
        // It slept or stopped meanwhile, and copied them itself.
        if vm.state() != VmState::Running {
            return;
        }
        let copied = tokio::time::timeout(driver::KEEP_ENDED_GRACE, driver::keep_sessions(stream, &tmp, &cwd, Some(of))).await;
        Self::said_of_sessions(&vm, copied);
    }

    /// The scratch folder of `vm` and its thread's folder, as the guest sees
    /// them, where its thread's sessions are kept at all.
    fn keeps_disk_sessions(&self, vm: &Vm) -> Option<(String, String)> {
        let (key, folder) = {
            let meta = vm.meta.read().unwrap_or_else(std::sync::PoisonError::into_inner);
            (meta.key.clone(), meta.folder.clone())
        };
        if !self.is_kept_in(&key) {
            return None;
        }
        Some((paths::host_to_guest_path(&vm.dir.join("tmp")).ok()?, paths::guest_cwd(&folder).unwrap_or_default()))
    }

    fn said_of_sessions(vm: &Vm, copied: Result<anyhow::Result<String>, tokio::time::error::Elapsed>) {
        match copied.unwrap_or_else(|_| Err(anyhow::anyhow!("the guest did not copy them in time"))) {
            Ok(said) if said.is_empty() => {}
            Ok(said) => tracing::warn!(vm = %vm.dir.display(), said, "the harness sessions on a VM's own disk were copied out of it, and not all that was kept before is among them"),
            Err(err) => tracing::warn!(vm = %vm.dir.display(), error = %format!("{err:#}"), "the harness sessions on a VM's own disk could not all be copied out of it: those copied before are kept"),
        }
    }

    /// Moves the harness sessions out of the folder of `vm`, which has stopped
    /// and is about to go.
    async fn take_sessions(&self, vm: &Vm) {
        let key = vm.meta.read().unwrap_or_else(std::sync::PoisonError::into_inner).key.clone();
        // One the thread was let out of keeps nothing (`let_out`).
        if !self.is_kept_in(&key) {
            return;
        }
        let Ok(store) = self.sessions_at(&key) else { return };
        // On a thread that may wait: Windows has each folder asked for again a
        // while, and every VM may be stopping at once.
        let (dir, to) = (vm.dir.clone(), store.clone());
        let taken = tokio::task::spawn_blocking(move || take_in_time(&dir, |tmp| sessions::take(tmp, &to))).await;
        if let Err(err) = taken.unwrap_or_else(|err| Err(std::io::Error::other(err))) {
            tracing::warn!(thread = key, error = %err, "a thread's harness sessions could not be kept as its VM stopped: its harness starts afresh in the next");
        }
        // Let out meanwhile, after which none is to be there: whichever of the
        // two is later sees what the other did.
        if !self.is_kept_in(&key)
            && let Err(err) = sessions::remove(&store)
        {
            tracing::warn!(thread = key, error = %err, "the harness sessions kept of a thread's VM could not be removed: the sweep takes them");
        }
    }

    /// Thread `key` runs on its machine from now on: nothing it ran in its VM
    /// is left, its harness sessions there and its shell go too.
    pub fn let_out(&self, key: &str) -> std::io::Result<()> {
        self.let_out_but(key, |id| self.remove_now_or_later(id), sessions::remove)
    }

    /// As [`VmManager::let_out`], with `remove` called for each VM whose folder is to go with
    /// it, once it is kept that the thread was let out of that one
    /// ([`VmManager::keep_let_out`]), and `forget` for the folder of its harness sessions:
    /// either may leave what is in the folder for later.
    fn let_out_but(&self, key: &str, remove: impl Fn(&str), forget: impl FnOnce(&Path) -> std::io::Result<()>) -> std::io::Result<()> {
        // Under an id none is kept under, there is nothing to take back.
        let Ok(at) = self.isolated_at(key) else { return Ok(()) };
        let vm = self.data.join("vm");
        // (Nothing is opened where there is none to take away, as with most threads. What is
        // behind a link in the folder's place is none of the node's, and stays.)
        if !kept_in_is_other(&vm) && may_be_there(&at) {
            match kept_in_at(&self.data).and_then(|kept| at::remove_file(&kept, key.as_ref())) {
                Err(err) if err.kind() != std::io::ErrorKind::NotFound => return Err(err),
                _ => {}
            }
        }
        // Before its shell goes, which may be all there is to say that it was lost. (Asked
        // in this order: [`VmManager::may_be_kept_in`].)
        if may_come_untold(&vm) || (kept_in_is_gone(&vm) && any_vm_or_shell(&self.data)) || may_be_there(&vm.join(KEPT_IN_LOST)) {
            self.known_out().say(key, true);
        }
        // Nor a VM of its that could not be read as the node started, where it can be
        // now: else it goes as the node starts that can read it, though the thread is kept
        // in again by then.
        // (Neither list is held meanwhile: this waits for the disk, and each turn on the
        // machine comes by here.)
        let unread = self.unread.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let mut settled = HashSet::new();
        // Nobody's, but for the thread's shell, which goes last: what is left of it is not the
        // thread's again where the node ends before that.
        let its_shells = |id: &str| self.vm_of_shell(key).as_deref() == Some(id);
        for id in &unread {
            match self.kept_meta(id) {
                Ok(meta) if meta.key == key => {
                    tracing::info!(vm = id, thread = key, "a VM that could not be read as the node started goes with its thread let out");
                    self.keep_let_out(id, key);
                    remove(id);
                    settled.insert(id);
                }
                // Nobody's by now: no thread's to go with, and the next start removes it.
                // Where its folder may be there still, that start asks whose sessions are in
                // it: it stays, for the thread whose shell says so may be let out yet.
                Err(NoMeta::Nobodys(_)) if self.has_no_folder(id) => {
                    settled.insert(id);
                }
                Err(NoMeta::Nobodys(_)) if its_shells(id) => self.keep_let_out(id, key),
                Ok(_) | Err(NoMeta::Nobodys(_)) => {}
                Err(NoMeta::Unread(_)) => self.keep_let_out(id, key),
            }
        }
        if !settled.is_empty() {
            self.unread.lock().unwrap_or_else(std::sync::PoisonError::into_inner).retain(|id| !settled.contains(id));
        }
        // Nor one that shell names whose folder waits for the next start to say whose it is.
        let undecided = self.undecided.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        for id in undecided.iter().filter(|id| its_shells(id)) {
            self.keep_let_out(id, key);
        }
        // Nor what is in one of its whose disk was away as it stopped.
        self.owed.keep_none_of(key);
        // Nor one of its that was stopped and is not gone yet, being removed now or not: kept
        // as the thread's still, it would be so again as the node next starts.
        for id in &self.unremoved.ids() {
            let its = match self.kept_meta(id) {
                Ok(meta) => meta.key == key,
                Err(NoMeta::Nobodys(_)) => its_shells(id),
                Err(NoMeta::Unread(_)) => true,
            };
            if its {
                self.keep_let_out(id, key);
            }
        }
        if let Some(dir) = self.shim_at(key)?.parent()
            && let Err(err) = at::remove_tree(dir)
        {
            tracing::warn!(thread = key, error = %err, "the shell of a thread let out could not be removed: should which threads are isolated be lost, it is taken for one until its next turn");
            self.keep_let_out_of_any(key, &unread);
        }
        if let Err(err) = forget(&self.sessions_at(key)?) {
            tracing::warn!(thread = key, error = %err, "the harness sessions kept of a thread's VM could not be removed yet");
        }
        Ok(())
    }

    /// Thread `key` was removed: its VMs go, and it is let out ([`VmManager::let_out`]).
    /// Where that cannot be done now, for the disk that says it is isolated is away or
    /// something in it does not read or go, it is done once it can be
    /// ([`VmManager::settle_owed`]): the hub asks for it once, and the mark of a thread that is
    /// no more would keep the sweep from its worktree for good. It may wait.
    pub fn removed(&self, key: &str) {
        // (Nothing is kept under another.)
        if !is_a_threads(key) {
            return;
        }
        // First: a node that ends meanwhile does it as it next starts.
        self.owed.owe_thread(key);
        self.owed.keep_none_of(key);
        self.settle_removed(key);
        for id in self.owed.vms_of(key) {
            self.remove_leftover(&id);
        }
        self.remove_sessions_going();
    }

    /// Removes the harness sessions of removed threads that were set aside
    /// ([`VmManager::settle_ended`]), those an earlier run of the node did not get to as well.
    /// It may wait, and never with `settling` held; but not for another that does so now:
    /// what that one does not get to goes with what is left
    /// ([`VmManager::remove_leftovers`]).
    fn remove_sessions_going(&self) {
        let _one = match self.sessions_going.try_lock() {
            Ok(one) => one,
            Err(std::sync::TryLockError::Poisoned(one)) => one.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => return,
        };
        if let Err(err) = sessions::remove_set_aside(&self.data.join("vm").join(SESSIONS_GOING)) {
            tracing::warn!(error = %err, "the harness sessions kept of removed threads could not all be removed yet");
        }
    }

    /// Does what could not be done while the disk the VMs are on was away, where it is there
    /// now: lets out the threads removed then, and removes the VMs stopped then.
    fn settle_owed(&self) {
        // (It is on no disk that may be away.)
        self.owed.look_again();
        if is_away(&self.data.join("vm")) {
            return;
        }
        for id in self.owed.vm_ids() {
            if self.by_id(&id).is_none() {
                self.unremoved.leave([id]);
            } else if let Err(err) = self.owed.settle_vm(&id) {
                // (What is owed did not read as the node started, and so this was loaded: its
                // thread may have gone on in it.)
                tracing::warn!(vm = id, error = %err, "that a VM that was to go is its thread's again could not be kept: it goes as the node next starts");
            }
        }
        if let Err(why) = self.reap_unloaded(|_| true) {
            tracing::warn!(why, "what an earlier run of the node left running in VMs that are not loaded is not all known to have ended: looked for again in a minute");
        }
        // (The threads first: what was theirs is not kept.)
        self.settle_threads();
        self.remove_left();
        self.remove_sessions_going();
    }

    /// Ends what an earlier run of the node left running in the VMs there that this one never
    /// loaded, for the disk they are on was away as it started or what they are did not read:
    /// else it runs on, and writes where a thread works that has another VM by now. Those
    /// `which` says, and each until it is known that nothing of it runs. Those that are to go
    /// are left to whoever removes them, which ends them too. An error, as a person is told it,
    /// where something may run in one of them still, or which are there cannot be told; each of
    /// the others is asked to end all the same. It may wait, and is never called with `settling`
    /// or `assigning` held.
    fn reap_unloaded(&self, which: impl Fn(&str) -> bool) -> Result<(), String> {
        let mut all = Ok(());
        let mut ids = BTreeSet::new();
        for found in [self.folders(), image::kept_ids(&self.data)] {
            match found {
                Ok(found) => ids.extend(found),
                Err(err) => all = Err(format!("the VMs there already could not be looked through: {err}")),
            }
        }
        {
            let reaped = self.reaped.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            ids.retain(|id| !reaped.contains(id));
        }
        // (Nothing is waited for on account of these.)
        ids.retain(|id| !self.unremoved.contains(id));
        for id in ids {
            // (In this order: one that is stopped meanwhile is to go before it is no VM's.)
            if self.is_loaded(&id) || self.unremoved.contains(&id) || !which(&id) {
                continue;
            }
            if self.has_ended(&id) {
                self.reaped.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(id);
            } else {
                tracing::warn!(vm = id, "a process an earlier run of the node left in a VM that is not loaded has not ended yet, or whether one has cannot be told: it is asked to again");
                all = Err(EARLIER_VM_RUNS.into());
            }
        }
        all
    }

    /// Before thread `key`, which has no VM, is given one: ends what runs still in any that is
    /// its, or may be for nothing says whose it is, whether this node never loaded it or it is to
    /// go. An error, as a person is told it, where that cannot be told of each: both would write
    /// where the thread works. What another thread's VM is holds nobody else back while it
    /// reads. It may wait, as [`VmManager::reap_unloaded`] does.
    fn end_earlier_of(&self, key: &str) -> Result<(), String> {
        let may_be_its = |id: &str| !matches!(self.kept_meta(id), Ok(meta) if meta.key != key);
        self.reap_unloaded(may_be_its)?;
        // Those that are to go: one that would not may have been left for what runs in it.
        let mut going: BTreeSet<String> = self.owed.vms_of(key).into_iter().collect();
        going.extend(self.unremoved.ids().into_iter().filter(|id| self.owed.vm(id).is_none() && may_be_its(id)));
        // (One of `vms` still is another thread's, and is being stopped.)
        let mut all = Ok(());
        for id in going.into_iter().filter(|id| self.by_id(id).is_none()) {
            if !self.has_ended(&id) {
                tracing::warn!(vm = id, thread = key, "a process of a VM that was stopped has not ended yet, or whether one has cannot be told: no turn of the thread's starts until it has");
                all = Err(EARLIER_VM_RUNS.into());
            }
        }
        all
    }

    /// Whether nothing runs any more in a VM that was thread `key`'s, or may have been, as
    /// [`VmManager::end_earlier_of`] ends and tells it: one that was stopped may have left a
    /// process that has not ended. An error says why not. It is waited for on a thread that may.
    pub(crate) async fn earlier_ended(&self, key: &str) -> Result<(), String> {
        let me = self.me.upgrade().ok_or("the node is ending")?;
        let key = key.to_owned();
        tokio::task::spawn_blocking(move || me.end_earlier_of(&key)).await.map_err(|err| err.to_string())?
    }

    /// [`VmManager::earlier_ended`], before thread `key` is let out to run on its machine: what
    /// still runs in a VM it had writes where it works. Of a thread nothing says ever had one
    /// there is nothing to ask ([`VmManager::end_before_out`]).
    pub(crate) async fn ended_before_out(&self, key: &str) -> Result<(), String> {
        let me = self.me.upgrade().ok_or("the node is ending")?;
        let key = key.to_owned();
        tokio::task::spawn_blocking(move || me.end_before_out(&key)).await.map_err(|err| err.to_string())?
    }

    /// [`VmManager::end_earlier_of`], but of a thread that surely has no VM here: most never had
    /// one, and what runs in a VM that nothing says whose it is holds none of those back. That is
    /// sure where the thread is not kept in, has no shell, and is not among those a VM here is of.
    /// Where whose one is cannot be told ([`VmManager::left_keys`]) it is sure of none, and each
    /// VM is asked about. Something else in the place of who is kept in says nothing of a thread:
    /// its shell and the VMs do. While the disk is away, one that is owed none goes on, as it is
    /// told ([`VM_DISK_AWAY`]).
    fn end_before_out(&self, key: &str) -> Result<(), String> {
        let (vm, owes) = (self.data.join("vm"), self.owes_vm_of(key));
        if is_away(&vm) {
            return if owes { Err(EARLIER_VM_AWAY.into()) } else { Ok(()) };
        }
        // (The VMs last: every record of one is read for it.)
        let may_have_one = owes || (self.is_kept_in(key) && !kept_in_is_other(&vm)) || self.may_hold(key, &[SHIMS]) || self.left_keys().is_none_or(|keys| keys.contains(key));
        if may_have_one { self.end_earlier_of(key) } else { Ok(()) }
    }

    /// Whether a VM of thread `key`'s was stopped in which something may have run still, or
    /// whose disk was away then, and is not gone yet: also once the thread was let out. Such a
    /// one stays owed though all in it has ended since, until its folder is removed. Of one
    /// that had ended by the time it was stopped, and whose folder alone would not go, no. No
    /// disk is asked.
    pub(crate) fn owes_vm_of(&self, key: &str) -> bool {
        self.owed.has_vm_of(key)
    }

    /// Thread `key` was let out to run on its machine, once what ran in the VMs it had was
    /// known to have ended ([`VmManager::ended_before_out`]): those go now, not in a minute
    /// ([`VmManager::remove_leftovers`]), for the thread counts as one in a VM until then
    /// ([`VmManager::owes_vm_of`]). Where the loop removes one just then that is waited for, a
    /// while: the turn would be without what such a thread has not. One that will not go yet,
    /// or takes longer, is left for the loop.
    pub(crate) async fn remove_owed_of(&self, key: &str) {
        if !self.owes_vm_of(key) {
            return;
        }
        let Some(me) = self.me.upgrade() else { return };
        let key = key.to_owned();
        let removed = tokio::task::spawn_blocking(move || {
            let until = std::time::Instant::now() + REMOVE_WITHIN;
            let mut backoff = driver::Backoff::new();
            for id in me.owed.vms_of(&key) {
                if me.by_id(&id).is_some() {
                    continue;
                }
                me.unremoved.leave([id.clone()]);
                while !me.remove_leftover(&id) {
                    if std::time::Instant::now() >= until {
                        tracing::warn!(vm = id, thread = key, "a stopped VM's folder is still being removed: the thread it was let out of counts as one in a VM until it is gone");
                        break;
                    }
                    std::thread::sleep(backoff.delay());
                }
            }
        });
        if let Err(err) = removed.await {
            tracing::warn!(error = %err, "the VMs a thread let out had could not be removed yet");
        }
    }

    /// Whether VM `id`, whose folder or record was found, is one this node has: also where it
    /// was found as it was being made, which is waited for. One that is not never is later, so
    /// what runs in it may be ended. Never asked with `assigning` held.
    fn is_loaded(&self, id: &str) -> bool {
        if self.by_id(id).is_some() {
            return true;
        }
        drop(self.assigning.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
        self.by_id(id).is_some()
    }

    /// The VMs that have a folder, whether or not it is kept what they are. An error where that
    /// cannot be told, as while the disk they are on is away.
    fn folders(&self) -> std::io::Result<Vec<String>> {
        let all = match at::open_path(&image::instances_dir(&self.data)) {
            Ok(all) => all,
            Err(err) if is_missing(&err) => {
                return match image::open_vm_dir(&self.data)? {
                    // (A link that leads nowhere is one to a disk that is away.)
                    Some(vm) if !at::stat(&vm, image::INSTANCES.as_ref()).is_err_and(|err| is_missing(&err)) => Err(err),
                    _ => Ok(Vec::new()),
                };
            }
            Err(err) => return Err(err),
        };
        Ok(at::names(&all)?.iter().filter_map(|name| name.to_str()).filter(|id| sockets::only_a_name(id).is_ok()).map(str::to_owned).collect())
    }

    /// Has what was taken away from the folders `kinds` in `<data>/vm` stay so, though the
    /// machine loses power or the disk is pulled out: before it is kept nowhere any more that it
    /// was to go ([`owed`]), which is on another disk. An error where that cannot be told.
    fn keep_gone(&self, kinds: &[&str]) -> std::io::Result<()> {
        let Some(vm) = image::open_vm_dir(&self.data)? else { return Ok(()) };
        for kind in kinds {
            let Err(err) = at::sync_dir(&vm, kind.as_ref()) else { continue };
            match at::stat(&vm, kind.as_ref()) {
                // None was ever made, on a disk that is there.
                Err(none) if is_missing(&err) && is_missing(&none) => {}
                // (A link in its place is followed, as whoever takes away what is in it does:
                // it went from where that leads. Only to a folder: what else may be there, as a
                // pipe, could be waited for without end.)
                Ok(there) if there.kind == at::Kind::Link => {
                    let leads = self.data.join("vm").join(kind);
                    // (Elsewhere the one open that syncs it takes nothing but a folder.)
                    #[cfg(windows)]
                    at::open_path(&leads)?;
                    pill_platform::sealed_root::sync_dir(&leads)?;
                }
                _ => return Err(err),
            }
        }
        // (Gone meanwhile, what was asked may not have been of that disk.)
        if is_away(&self.data.join("vm")) { Err(std::io::Error::other(VM_DISK_AWAY)) } else { Ok(()) }
    }

    /// Lets out the threads that were removed and could not be let out then.
    fn settle_threads(&self) {
        for key in self.owed.threads() {
            self.settle_removed(&key);
        }
    }

    /// Lets out thread `key`, which was removed, if it is not here again. Its VMs go too:
    /// those this node never loaded, for it started with the disk away. Whatever an earlier run
    /// of the node left running in one is ended before anything stops saying that a VM may
    /// write where the thread worked. Where that cannot be told of each VM that may be its, or
    /// a process outlives its kill, all is left as it is, until it can be or that has ended.
    /// What does not read, and may say that a VM is its, holds it back only so often
    /// ([`HELD_TRIES`]) once nothing runs in any that may be.
    ///
    /// Their folders are left to the caller ([`VmManager::remove_leftover`]), and so are its
    /// harness sessions ([`VmManager::remove_sessions_going`]). It may wait, but never with
    /// `settling` held: what is to be ended is looked for with it, ended without, and looked
    /// for again, for the thread may be here again by then.
    fn settle_removed(&self, key: &str) {
        let mut ended = BTreeSet::new();
        loop {
            let its = self.settle_ended(key, &ended);
            if its.is_empty() {
                return;
            }
            // (Each is a VM of an earlier run, or one that was stopped, and none is loaded
            // again while the node runs: though the thread is here again by now, its VM is
            // another. Each is asked to end, though one before it has not.)
            let mut left = false;
            for id in its {
                // (One whose record did not read may be another's, that was just being made.)
                if self.is_loaded(&id) || self.has_ended(&id) {
                    ended.insert(id);
                } else {
                    tracing::warn!(vm = id, thread = key, "a process of a removed thread's VM has not ended yet, or whether one has cannot be told: the thread is let out once it can");
                    left = true;
                }
            }
            if left {
                return;
            }
        }
    }

    /// Ends what was left running in VM `id` ([`linux::reap_stale`]): whether nothing of it
    /// runs any more. Not where that cannot be told: the disk it is on may be away, or have
    /// been as it was looked for. It may wait.
    fn has_ended(&self, id: &str) -> bool {
        match driver::aside(|| linux::reap_stale(&self.data, id)) {
            Some(reaped) => reaped.left == 0,
            None => self.surely_has_no_folder(id),
        }
    }

    /// Whether there is no folder of VM `id`, on the disk it would be on.
    fn surely_has_no_folder(&self, id: &str) -> bool {
        // (What is no folder is none of a VM's.)
        surely_not_there(&image::instances_dir(&self.data).join(id), |there| there != at::Kind::Dir)
    }

    /// What is in the place of the folder of VM `id` ([`in_place`]).
    fn in_its_place(&self, id: &str) -> std::io::Result<Option<at::Kind>> {
        in_place(&image::instances_dir(&self.data).join(id))
    }

    /// Whether anything of thread `key` may be in any of the folders `kinds` in `<data>/vm`:
    /// asked of the disk they are on, held open, as in [`in_place`].
    fn may_hold(&self, key: &str, kinds: &[&str]) -> bool {
        let vm = match image::open_vm_dir(&self.data) {
            Ok(Some(vm)) => vm,
            Ok(None) => return false,
            Err(_) => return true,
        };
        kinds.iter().any(|kind| match at::open_dir(&vm, kind.as_ref()) {
            Ok(all) => !at::stat(&all, key.as_ref()).is_err_and(|err| is_missing(&err)),
            // (A link in its place is followed, as whoever takes away what is in it does.)
            Err(err) => !is_missing(&err) && may_be_there(&self.data.join("vm").join(kind).join(key)),
        })
    }

    /// As [`VmManager::settle_removed`], where nothing runs any more in any VM of the thread's
    /// but those `ended`. Else nothing is done, and these are the others.
    fn settle_ended(&self, key: &str, ended: &BTreeSet<String>) -> BTreeSet<String> {
        let none = BTreeSet::new();
        let _one = self.settling.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !self.owed.has_thread(key) {
            return none;
        }
        let vm = self.data.join("vm");
        if untold(&vm).is_some() {
            return none;
        }
        // It may run: whoever stops it has yet to.
        if self.by_key(key).is_some() {
            tracing::warn!(thread = key, "a removed thread has a VM still: it is let out once that is stopped");
            return none;
        }
        let ids = match image::kept_ids(&self.data) {
            Ok(ids) => ids,
            Err(err) => {
                tracing::warn!(thread = key, error = %err, "the VMs of a removed thread could not be looked for yet");
                return none;
            }
        };
        // (Those that are to go already too: a process may have outlived that.)
        let mut its: BTreeSet<String> = self.owed.vms_of(key).into_iter().collect();
        // Those of which nothing says whose they are: nothing may run in one of them either,
        // and none of them goes for that.
        let mut may_be = BTreeSet::new();
        let mut unread = None;
        for id in ids {
            match self.kept_meta(&id) {
                Ok(meta) if meta.key == key => {
                    its.insert(id);
                }
                // It may be the thread's, and is no VM any more whosever it was.
                Err(NoMeta::Unread(_)) if self.unremoved.contains(&id) => {
                    its.insert(id);
                }
                Err(NoMeta::Unread(err)) if self.by_id(&id).is_none() => {
                    self.keep_let_out(&id, key);
                    may_be.insert(id);
                    unread = Some(err);
                }
                Err(NoMeta::Nobodys(_)) => {
                    may_be.insert(id);
                }
                Ok(_) | Err(_) => {}
            }
        }
        // One of which nothing is kept any more, that its shell alone says was its.
        match self.shell_names(key) {
            Ok(Some(id)) if !matches!(self.in_its_place(&id), Ok(None)) => match self.kept_meta(&id) {
                Err(NoMeta::Nobodys(_)) => {
                    its.insert(id);
                }
                Err(NoMeta::Unread(_)) if self.unremoved.contains(&id) => {
                    its.insert(id);
                }
                Err(NoMeta::Unread(err)) if self.by_id(&id).is_none() => {
                    self.keep_let_out(&id, key);
                    may_be.insert(id);
                    unread = Some(err);
                }
                Ok(_) | Err(_) => {}
            },
            Ok(Some(_)) => {}
            // It is gone, or names none, or does not read.
            none_named => {
                // Any of which nothing else says whose it is may be the thread's.
                match self.folders() {
                    Ok(ids) => may_be.extend(ids.into_iter().filter(|id| self.kept_meta(id).is_err())),
                    Err(err) => {
                        tracing::warn!(thread = key, error = %err, "the VMs of a removed thread could not be looked for yet");
                        return none;
                    }
                }
                // (Only one that did not read may say more later.)
                unread = none_named.err().or(unread);
            }
        }
        its.retain(|id| self.by_id(id).is_none());
        // (Of a thread that nothing says is isolated there is nothing to hold back.)
        let isolated = self.may_hold(key, &[KEPT_IN, SHIMS]);
        may_be.retain(|id| isolated && self.by_id(id).is_none());
        let run: BTreeSet<String> = its.union(&may_be).filter(|id| !ended.contains(*id)).cloned().collect();
        if !run.is_empty() {
            return run;
        }
        for id in its.into_iter().filter(|id| !self.unremoved.contains(id)) {
            self.owed.owe_vm(&id, key, false);
            self.unremoved.leave([id]);
        }
        if let Some(err) = unread.filter(|_| isolated) {
            if self.owed.failed(key) < HELD_TRIES {
                tracing::warn!(thread = key, error = %err, "a VM that may be a removed thread's could not be read: the thread is let out once it can be");
                return none;
            }
            tracing::warn!(thread = key, error = %err, "a VM that may be a removed thread's could still not be read: nothing runs in it, and the thread is let out all the same");
        }
        let going = vm.join(SESSIONS_GOING);
        if let Err(err) = self.let_out_but(key, |id| self.unremoved.leave([id.to_owned()]), |store| sessions::set_aside(store, &going)) {
            tracing::warn!(thread = key, error = %err, "that a removed thread is isolated could not be taken back yet");
            return none;
        }
        // (Gone again meanwhile, it may say so still; and so may a shell that would not go. Nor
        // is it done while its harness sessions are there: with `vm` on another disk no sweep
        // takes them.)
        if untold(&vm).is_some() || self.may_hold(key, &[KEPT_IN, SHIMS, SESSIONS_DIR]) {
            return none;
        }
        if let Err(err) = self.keep_gone(&[KEPT_IN, SHIMS, SESSIONS_DIR, SESSIONS_GOING]).and_then(|()| self.owed.settle_thread(key)) {
            tracing::warn!(thread = key, error = %err, "that a removed thread was let out could not be kept: done again later");
        }
        none
    }

    /// Whether nothing is left of the folder of VM `id`. Not where the VMs' folders are not
    /// there at all: they may be on a disk that is away.
    fn has_no_folder(&self, id: &str) -> bool {
        at::open_path(&image::instances_dir(&self.data)).is_ok_and(|all| at::stat(&all, id.as_ref()).is_err_and(|err| is_missing(&err)))
    }

    /// Removes VM `id` of thread `key`, which was let out. One that would not go is not to be
    /// the thread's again either, should it be kept in again before the VM goes. On disk
    /// before what the VM is goes: a node that ends in between finds a folder that is
    /// nobody's, and a shell not gone yet that names it. (It stays until the next start
    /// ([`VmManager::sweep_let_out`]), for that shell goes later still. What any other VM may
    /// need is kept once the shell would not go: before, each turn on the machine would
    /// write that of VMs that are not its thread's.)
    fn remove_let_out(&self, id: &str, key: &str) {
        self.keep_let_out(id, key);
        self.remove_now_or_later(id);
    }

    /// Where it is kept that thread `key` was let out while VM `id`, which may be its own,
    /// could not be read, or not be removed.
    fn let_out_at(&self, id: &str, key: &str) -> PathBuf {
        self.data.join("vm").join(LET_OUT).join(id).join(key)
    }

    /// Whether [`VmManager::let_out_at`] says so. An error where that cannot be told.
    fn was_let_out(&self, id: &str, key: &str) -> std::io::Result<bool> {
        match std::fs::symlink_metadata(self.let_out_at(id, key)) {
            Ok(_) => Ok(true),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(err) => Err(err),
        }
    }

    /// Keeps what [`VmManager::let_out_at`] says. If the VM is the thread's, it goes once it
    /// can, with all the thread ran there, though the thread was kept in again since
    /// ([`VmManager::load_instances`]).
    fn keep_let_out(&self, id: &str, key: &str) {
        let at = self.let_out_at(id, key);
        // (Each turn on the machine lets its thread out.)
        if std::fs::symlink_metadata(&at).is_ok() {
            return;
        }
        let kept = std::fs::create_dir_all(at.parent().expect("a file in a folder"))
            .and_then(|()| std::fs::File::create(&at)?.sync_all())
            // Its own folder, the one of them all, and `vm`.
            .and_then(|()| at.ancestors().skip(1).take(3).try_for_each(pill_platform::sealed_root::sync_dir));
        if let Err(err) = kept {
            tracing::warn!(vm = id, thread = key, error = %err, "that a thread was let out of a VM that could not be read or removed could not be kept: should the VM be its own, it goes only if the thread is out still as the node next starts");
        }
    }

    /// Keeps that thread `key` was let out, of each VM the shell left of it may name: one that
    /// nothing else says was the thread's, and whose folder is there still, whose sessions are
    /// not the thread's again for it. The one it does name, where it reads, though this node
    /// never saw that one's folder; and else any it may. `unread`: the VMs not read as the
    /// thread began to be let out, those that went with it since too. One whose folder is
    /// away is forgotten by then, and its folder is back with the disk it is on.
    fn keep_let_out_of_any(&self, key: &str, unread: &[String]) {
        let undecided = self.undecided.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let named = self.vm_of_shell(key).filter(|id| self.by_id(id).is_none());
        for id in unread.iter().chain(&undecided).chain(&self.unremoved.ids()).chain(&named) {
            self.keep_let_out(id, key);
        }
    }

    /// Forgets who was let out while what a VM is could not be read, but of the VMs that
    /// still cannot be, that would not go yet, or of whose thread it could not be told.
    /// Through no link: what one leads to is none of the node's.
    fn sweep_let_out(&self) {
        let listed = at::open_path(&self.data.join("vm")).and_then(|vm| {
            let all = at::open_dir(&vm, LET_OUT.as_ref())?;
            Ok((at::names(&all)?, all, vm))
        });
        let (names, all, vm) = match listed {
            Ok(listed) => listed,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return,
            Err(err) => return tracing::warn!(error = %err, "who was let out while what a VM is could not be read could not be looked through"),
        };
        let waits = |id: &str| {
            let among = |ids: &Mutex<Vec<String>>| ids.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().any(|one| one == id);
            among(&self.unread) || among(&self.undecided) || self.unremoved.contains(id)
        };
        for name in names {
            if !name.to_str().is_some_and(waits)
                && let Err(err) = at::remove_tree_in(&all, &name)
            {
                tracing::warn!(vm = %name.display(), error = %err, "who was let out while what a VM is could not be read could not be forgotten");
            }
        }
        // (Only once it is empty; and Windows takes away no folder that is open.)
        drop(all);
        let _ = at::remove_empty_in(&vm, LET_OUT.as_ref());
    }

    /// Whether thread `key` runs in an Isolated VM, as its last turn said:
    /// also with no VM (stopped, or Isolated VMs turned off since). One that
    /// cannot be told is taken to: each that is not known to be out ([`KnownOut`]), while
    /// nothing says so of any ([`untold`]).
    pub fn is_kept_in(&self, key: &str) -> bool {
        // Never kept under such an id ([`VmManager::keep_in`]).
        let Ok(at) = self.isolated_at(key) else { return false };
        let vm = self.data.join("vm");
        let since = self.known_out().said;
        let untold_of_it = || untold(&vm).is_some() && !self.is_known_out(key);
        // (Before the rest and after: the disk may come back, or go, meanwhile. And what is
        // behind a link in the folder's place says nothing.)
        let kept = untold_of_it() || (!kept_in_is_other(&vm) && may_be_there(&at)) || self.may_be_kept_in(key) || untold_of_it();
        if is_a_link(&vm) {
            if kept && self.has_mark(key) {
                self.known_out().saw(key, false, since);
            } else if !kept && none_seems_lost(&vm) && untold(&vm).is_none() {
                self.known_out().saw(key, true, since);
            }
        }
        kept
    }

    /// Whether it is kept that thread `key` runs in an Isolated VM, where that is plainly
    /// said: for whoever may not take one for isolated that is not, unlike
    /// [`VmManager::is_kept_in`].
    pub(crate) fn has_mark(&self, key: &str) -> bool {
        !kept_in_is_other(&self.data.join("vm")) && self.isolated_at(key).is_ok_and(|at| std::fs::symlink_metadata(at).is_ok())
    }

    /// Thread `key` was made just now, and so was never kept in. Kept in mind only where
    /// nothing may say so later.
    pub fn made(&self, key: &str) {
        if may_come_untold(&self.data.join("vm")) {
            self.known_out().say(key, true);
        }
    }

    /// Sees which of the threads there are, as `keys` gives them, are out, where nothing may
    /// say so later: a helper has no turn of its own to be let out by.
    pub fn see_who_is_out(&self, keys: impl FnOnce() -> Vec<ThreadId>) {
        if !is_a_link(&self.data.join("vm")) {
            return;
        }
        let since = self.known_out().said;
        // (Where it cannot be told, nobody is.)
        let Ok(kept) = isolated_keys_at(&self.data) else { return };
        let keys = keys();
        let mut known = self.known_out();
        for key in keys.iter().map(ThreadId::as_str).filter(|key| !kept.contains(*key)) {
            known.saw(key, true, since);
        }
    }

    fn known_out(&self) -> std::sync::MutexGuard<'_, KnownOut> {
        self.known_out.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Whether thread `key` is out, whatever says otherwise ([`KnownOut`]).
    fn is_known_out(&self, key: &str) -> bool {
        self.known_out().keys.contains(key)
    }

    /// Whether thread `key`, which [`KEPT_IN`] does not name, may be kept in all the same:
    /// that was lost, noticed yet ([`KEPT_IN_LOST`]) or not, and the thread's shell is there
    /// still, or the shells cannot be looked at. (By that, as
    /// [`VmManager::keep_in_by_shells`], and not every thread there is: one that never was
    /// isolated has none.) Never one let out since: its turn on the machine runs, whatever
    /// would not go.
    fn may_be_kept_in(&self, key: &str) -> bool {
        let vm = self.data.join("vm");
        // (In this order: that it was lost is on disk before it is made anew. Gone with no
        // shell there it may never have been, which is no matter: the thread has none.)
        let lost = kept_in_is_gone(&vm) || may_be_there(&vm.join(KEPT_IN_LOST));
        // (Nothing is opened where there are no shells at all, as on a node that never kept
        // one in: with no descriptor left that would fail, and take each thread for one.)
        if !lost || self.is_known_out(key) || !may_be_there(&vm.join(SHIMS)) {
            return false;
        }
        let shell = self.shims().and_then(|shims| at::stat(&shims, key.as_ref()));
        !shell.is_err_and(|err| err.kind() == std::io::ErrorKind::NotFound)
    }

    /// What a run of thread `key` with `harness` is given of its Isolated VM:
    /// its variables, looked up once (`None`: the thread runs on its machine),
    /// or why the run must not start. A thread kept in with no VM runs
    /// nothing: never on its machine instead.
    pub fn run_env(&self, key: &str, harness: &str) -> Result<Option<BTreeMap<String, String>>, String> {
        match self.env_for(key) {
            Some(env) => self.refuses_harness(harness).map_or(Ok(Some(env)), Err),
            None if self.is_kept_in(key) => Err(untold(&self.data.join("vm")).unwrap_or(VM_GONE).to_owned()),
            None => Ok(None),
        }
    }

    /// The threads that have a VM here now, asleep or awake.
    pub(crate) fn live_keys(&self) -> HashSet<String> {
        self.vms.lock().unwrap_or_else(std::sync::PoisonError::into_inner).values().map(|vm| vm.meta.read().unwrap_or_else(std::sync::PoisonError::into_inner).key.clone()).collect()
    }

    /// The threads of which a VM is still here, loaded or not: one that was stopped and has
    /// not gone, for a process of it may have outlived that, or one this node never loaded,
    /// for what it is did not read or its disk was away. `None` where it cannot be told whose
    /// one is. It reads the disk.
    pub(crate) fn left_keys(&self) -> Option<HashSet<String>> {
        self.left_keys_told().ok()
    }

    /// As [`VmManager::left_keys`], and where it cannot be told whose one is, the threads it
    /// can be told of, as an error: those of the VMs loaded, of those owed
    /// ([`VmManager::owes_vm_of`]), and of any other whose record reads, or which a thread's
    /// shell alone names.
    pub(crate) fn left_keys_told(&self) -> Result<HashSet<String>, HashSet<String>> {
        // (Before the others: one that is stopped meanwhile is among those to go by then.)
        let mut keys = self.live_keys();
        let (kept, mut all) = image::kept_ids(&self.data).map_or_else(|_| (Vec::new(), false), |kept| (kept, true));
        let mut ids: BTreeSet<String> = kept.into_iter().chain(self.unremoved.ids()).chain(self.owed.vm_ids()).collect();
        ids.extend(self.undecided.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().cloned());
        let mut nobodys = Vec::new();
        for id in ids {
            if let Some(vm) = self.by_id(&id) {
                keys.insert(vm.meta.read().unwrap_or_else(std::sync::PoisonError::into_inner).key.clone());
            } else if let Some(vm) = self.owed.vm(&id) {
                keys.insert(vm.key);
            } else {
                match self.kept_meta(&id) {
                    Ok(meta) => drop(keys.insert(meta.key)),
                    Err(NoMeta::Nobodys(_)) => nobodys.push(id),
                    Err(NoMeta::Unread(_)) => all = false,
                }
            }
        }
        // (Every shell is read for it: only where one is asked about. Also where another is not
        // told of: whose these are is told all the same.)
        if !nobodys.is_empty() {
            match self.shells() {
                Ok(Some((shells, _))) => {
                    for key in shells {
                        match self.shell_names(&key) {
                            Ok(Some(id)) if nobodys.contains(&id) => drop(keys.insert(key)),
                            Ok(_) => {}
                            Err(_) => all = false,
                        }
                    }
                }
                Ok(None) => {}
                Err(_) => all = false,
            }
        }
        if all { Ok(keys) } else { Err(keys) }
    }

    fn by_key(&self, key: &str) -> Option<Arc<Vm>> {
        self.vms.lock().unwrap_or_else(std::sync::PoisonError::into_inner).values().find(|vm| vm.meta.read().unwrap_or_else(std::sync::PoisonError::into_inner).key == key).cloned()
    }

    fn by_id(&self, id: &str) -> Option<Arc<Vm>> {
        self.vms.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(id).cloned()
    }

    /// As [`VmManager::assign`], on a thread that may wait: the sessions a new VM
    /// is given may take a while to move ([`sessions::give`]). To its end though
    /// the one who asked goes, or they would be in the folder of no VM.
    pub async fn assign_waiting(&self, isolation: &Isolation, folder: &Path) -> Result<String, String> {
        let me = self.me.upgrade().ok_or("the node is ending")?;
        let (isolation, folder) = (isolation.clone(), folder.to_owned());
        tokio::task::spawn_blocking(move || me.assign(&isolation, &folder)).await.map_err(|err| err.to_string())?
    }

    /// The VM a thread's commands run in from now on, made (not booted)
    /// if it has none. Its id.
    ///
    /// The thread is kept in first ([`VmManager::keep_in`]), by whoever asks: a VM
    /// whose thread is not is taken for one let out, and goes with all that is in it
    /// as the node next starts ([`VmManager::load_instances`]). Only `vm check` asks
    /// without, for threads of its own that are to leave nothing behind.
    pub fn assign(&self, isolation: &Isolation, folder: &Path) -> Result<String, String> {
        self.usable()?;
        // Where it leads, once it is there to look at.
        let resolved = Some(share_checked(folder, &self.data, &isolation.key)?).filter(|at| at.is_dir());
        let vm = self.by_key(&isolation.key);
        if vm.is_none() {
            // (Before the lock: no other thread's VM waits for this.)
            self.take_owed_of(&isolation.key);
            // Nor does an earlier one of its run on beside it.
            self.end_earlier_of(&isolation.key)?;
        }
        // Made one at a time, and looked for again by each: an order cut short and
        // sent again comes while the first still makes the thread's VM.
        let _one = vm.is_none().then(|| self.assigning.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
        if let Some(vm) = vm.or_else(|| self.by_key(&isolation.key)) {
            let (id, changed) = {
                let mut meta = vm.meta.write().unwrap_or_else(std::sync::PoisonError::into_inner);
                if told(&meta.folder) == told(folder) {
                    // The same folder as before, and so the same place.
                    if let (Some(before), Some(now)) = (&meta.resolved, &resolved)
                        && before != now
                    {
                        return Err(LEADS_ELSEWHERE.into());
                    }
                } else {
                    meta.resolved = resolved.clone();
                }
                let changed = meta.label != isolation.label || meta.compartment != isolation.compartment || meta.folder != folder || meta.network != isolation.network;
                if changed {
                    meta.label = isolation.label.clone();
                    meta.compartment = isolation.compartment.clone();
                    // A new folder takes effect at the next boot; a new
                    // network at the next command (`wake`).
                    meta.folder = folder.to_owned();
                    meta.network = isolation.network;
                }
                (meta.id.clone(), changed)
            };
            if changed {
                self.keep_meta(&vm);
                self.told();
            }
            // Each isolated turn assigns its VM as it starts: one asleep is
            // pre-warmed then, so the turn's first command finds it up.
            self.prewarm_if_auto(&id);
            return Ok(id);
        }
        let id = format!("vm-{}", &uuid::Uuid::now_v7().simple().to_string()[20..]);
        let (dir, overlay) = image::prepare_instance_from(&self.data, &id, Some(&self.pool)).map_err(|err| format!("the VM's folder: {err}"))?;
        match overlay {
            image::Overlay::Pool => Counters::add(&self.metrics.overlay_pool_hits),
            image::Overlay::Image => Counters::add(&self.metrics.overlay_template_hits),
            image::Overlay::Blank | image::Overlay::Kept => {}
        }
        if matches!(overlay, image::Overlay::Pool | image::Overlay::Image) {
            self.replenish();
        }
        let meta = Meta { id: id.clone(), key: isolation.key.clone(), compartment: isolation.compartment.clone(), label: isolation.label.clone(), folder: folder.to_owned(), resolved, started_at: self.clock.now(), driver: None, network: isolation.network, booted_network: None, booted_harnesses: false, booted_muse_policy: false, booted_image: None };
        let kept = self.write_meta(&meta).map_err(|err| format!("what the VM is could not be kept: {err}"));
        if let Err(why) = kept.and_then(|()| self.write_shim(&isolation.key, &id).map_err(|err| format!("the thread's shell in its VM: {err}"))) {
            // Never left half made, to be taken for the thread's as the node next starts.
            self.remove_now_or_later(&id);
            return Err(why);
        }
        self.give_sessions(&isolation.key, &dir);
        // What would not go of one before it is of an earlier VM from now on.
        self.owed.followed(&isolation.key, &id);
        self.vms.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(id.clone(), Arc::new(Self::vm(meta, dir, self.clock.now())));
        self.told();
        self.prewarm_if_auto(&id);
        Ok(id)
    }

    /// Takes the harness sessions out of the VMs of thread `key` that were stopped while the
    /// disk was away, for its next VM, and removes them. Where the loop does so just now
    /// ([`VmManager::remove_leftovers`]) that is waited for, a while: a VM made meanwhile would
    /// be without them.
    fn take_owed_of(&self, key: &str) {
        let until = std::time::Instant::now() + SESSIONS_WITHIN;
        let mut backoff = driver::Backoff::new();
        self.owed.look_again();
        for id in self.owed.vms_of(key) {
            // (Where what is owed did not read as the node started, it may just have been.)
            if self.by_id(&id).is_none() {
                self.unremoved.leave([id.clone()]);
            }
            while !self.remove_leftover(&id) {
                if std::time::Instant::now() >= until {
                    return tracing::warn!(vm = id, thread = key, "a stopped VM's folder is still being removed: the thread's next VM may be without the harness sessions in it");
                }
                std::thread::sleep(backoff.delay());
            }
        }
    }

    fn prewarm_if_auto(&self, id: &str) {
        if self.auto_prewarm.load(Ordering::SeqCst)
            && let Some(me) = self.me.upgrade()
        {
            me.prewarm(id);
        }
    }

    /// Boots or restores VM `id` ahead of its next command, in the
    /// background, when there is room free for it ([`VmManager::prewarm_now`]).
    pub fn prewarm(self: &Arc<Self>, id: &str) {
        let Ok(runtime) = tokio::runtime::Handle::try_current() else { return };
        let (manager, id) = (self.clone(), id.to_owned());
        runtime.spawn(async move {
            match manager.prewarm_now(&id).await {
                Ok(true) => tracing::debug!(vm = id, "a VM was pre-warmed"),
                Ok(false) => {}
                Err(err) => tracing::debug!(vm = id, error = %format!("{err:#}"), "a VM was not pre-warmed"),
            }
        });
    }

    /// Boots or restores VM `id`, asleep, ahead of its next command: only
    /// into room already free under `max_vms` and the machine's memory and
    /// CPUs (never putting another VM to sleep for it). Once up it counts as
    /// idle from now, so the reaper balloons and sleeps it as any other if
    /// no command comes; a command that comes finds it up, and one that
    /// comes while it boots waits for that boot (never a second). Whether it
    /// booted now; false when it was awake already or being woken or put to
    /// sleep.
    pub async fn prewarm_now(&self, id: &str) -> anyhow::Result<bool> {
        let vm = self.by_id(id).ok_or_else(|| anyhow::anyhow!("no VM {id} on this node: it was stopped"))?;
        if vm.state() != VmState::Sleeping {
            return Ok(false);
        }
        let Ok(mut slot) = vm.slot.try_lock() else { return Ok(false) };
        if vm.state() != VmState::Sleeping || slot.as_ref().is_some_and(|r| r.gone().is_none()) {
            return Ok(false);
        }
        let booted = self.wake(&vm, &mut slot, Room::SpareOnly).await?;
        if booted && vm.running.load(Ordering::SeqCst) == 0 {
            vm.prewarmed.store(true, Ordering::SeqCst);
            vm.idle_since.store(self.clock.now(), Ordering::SeqCst);
            Counters::add(&self.metrics.prewarms);
        }
        Ok(booted)
    }

    /// The variables a thread's harness runs with, so its commands run in
    /// its VM. None for a thread with no VM.
    pub fn env_for(&self, key: &str) -> Option<BTreeMap<String, String>> {
        let vm = self.by_key(key)?;
        let meta = vm.meta.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let shim = self.shim_at(key).ok()?.to_string_lossy().into_owned();
        let networked = self.network_now(&meta).on;
        let mut env = BTreeMap::from([
            ("SHELL".to_owned(), shim.clone()),
            ("CLAUDE_CODE_SHELL".to_owned(), shim),
            // The harness's own scratch files are where the VM sees them.
            ("TMPDIR".to_owned(), vm.dir.join("tmp").to_string_lossy().into_owned()),
            ("PILL_VM".to_owned(), meta.id.clone()),
            // For a harness's launcher (`exec::write_launchers`): where its
            // whole run goes, where its egress proxy listens, and where the
            // isolation it got is written.
            ("PILL_VM_SOCKET".to_owned(), self.exec_socket().to_string_lossy().into_owned()),
            // None where the VM has no network: the guest has no way to it.
            ("PILL_VM_EGRESS".to_owned(), if networked { self.egress_socket(&meta.id).to_string_lossy().into_owned() } else { String::new() }),
            ("PILL_VM_MODE_FILE".to_owned(), vm.dir.join(MODE_FILE).to_string_lossy().into_owned()),
        ]);
        // It is to have one, and the driver gives none: a refusal says that, or
        // that its network program is missing, and not that someone turned it off.
        if self.network_of(&meta).on && !networked {
            let why = if self.driver.net_program_missing() { exec::NET_PROGRAM_MISSING } else { "1" };
            env.insert(exec::NO_NET_DRIVER_VAR.to_owned(), why.to_owned());
        }
        // What the engine starts each harness by: with its VM, in the one map,
        // so no run is told one without the other. (On Windows the node's own
        // variables say it of Claude Code and Codex, `exec::install_launchers`.)
        for (var, name) in exec::LAUNCHED.iter().filter(|(_, name)| exec::is_told_by_run(name)) {
            env.insert((*var).to_owned(), exec::launcher_of(&self.data, name).to_string_lossy().into_owned());
        }
        // The thread's own folder of skills, shared into the VM read only
        // when its folder is not its own (`skills_share`): a whole harness in
        // the VM keeps what names it (`exec::harness_env`).
        if let Some(skills) = skills_share_path(&meta.folder, &self.data, &meta.key) {
            env.insert(exec::SKILLS_VAR.to_owned(), skills.to_string_lossy().into_owned());
        }
        // Where this VM has Pi's sessions: its driver knows each by the path it
        // had in the VM it was made in.
        env.insert(zeron_harness::pi::SESSIONS_AT_ENV.to_owned(), vm.dir.join("tmp").join(sessions::PI).to_string_lossy().into_owned());
        // Where the guest finds the harnesses fetched beside its image.
        if let Some(path) = self.layers_beside().and_then(|pins| self.layers.guest_path(&pins)) {
            env.insert(exec::GUEST_HARNESS_PATH_VAR.to_owned(), path);
        }
        // Codex Security's driver reads what is in its package, and tells Codex
        // where in the guest it is.
        if let Some(both) = self.layers_beside().and_then(|pins| self.layers.both_places(&self.data, &pins, egress::CODEX_SECURITY)) {
            env.insert(zeron_harness::codex_security::GUEST_INSTALL_ENV.to_owned(), both);
        }
        Some(env)
    }

    /// How a thread's harness ran in its VM last: whole (`Harness`), or not yet
    /// (`Shell`). None for a thread with no VM.
    pub fn isolation_mode(&self, key: &str) -> Option<exec::ModeRecord> {
        let vm = self.by_key(key)?;
        Some(exec::read_mode(&vm.dir.join(MODE_FILE)).unwrap_or_else(|| exec::ModeRecord { mode: exec::IsolationMode::Shell, harness: String::new(), at: 0, why: Some("no harness ran whole in this VM".into()) }))
    }

    /// The VM a thread had, if any.
    pub fn id_for(&self, key: &str) -> Option<String> {
        self.by_key(key).map(|vm| vm.meta.read().unwrap_or_else(std::sync::PoisonError::into_inner).id.clone())
    }

    fn spec(&self, vm: &Vm) -> anyhow::Result<BootSpec> {
        let image = image::find(&self.data).map_err(|why| anyhow::anyhow!(why))?;
        let meta = vm.meta.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let tmp = vm.dir.join("tmp");
        let mut shares = Vec::new();
        if let Some(path) = self.shared_folder(vm).map_err(anyhow::Error::msg)? {
            shares.push(Share { tag: "work0".into(), path, read_only: false });
        }
        shares.push(Share { tag: format!("work{}", shares.len()), path: tmp, read_only: false });
        if shares.len() > 1 {
            let tag = format!("work{}", shares.len());
            // The check's VM has the thread's own folder, and them beside it all the same:
            // it is to have what most threads' VMs have, a share that is only read.
            let skills = match self.for_check.load(Ordering::SeqCst) && meta.key == check::KEY {
                true => share_skills_at(check::read_only_folder(&self.data), &self.data, tag),
                false => skills_share(&meta.folder, &self.data, &meta.key, tag),
            };
            shares.extend(skills);
        }
        // Where the guest mounts each: at the machine's own path, or where a
        // Windows path is in the guest (`paths`); the harnesses at their own.
        let mut mounts = shares
            .iter()
            .map(|s| paths::host_to_guest_path(&s.path).map(|at| mount(&s.tag, &at)))
            .collect::<Result<Vec<String>, String>>()
            .map_err(anyhow::Error::msg)?;
        // The harnesses fetched beside the image, when any is whole, and Muse
        // Code's policy among them.
        if self.layers_beside().is_some_and(|pins| !self.layers.ready(&pins).is_empty())
            && let Some((share, places)) = layer::share(&self.data)
        {
            mounts.extend(places.iter().map(|at| mount(&share.tag, at)));
            shares.push(share);
        }
        let network = self.network_of(&meta);
        let net = if network.on { self.driver.net_program() } else { None };
        // Who stops it may have no more to wait for, and take its folders away now: none is
        // made for it once it is being stopped. (But for a stop that comes between this and
        // the next line: the folder that leaves behind goes as the node next starts. A short
        // one by [`sockets::Sockets::sweep`]; one in the VM's own folder, made anew for it, as
        // a folder that is nobody's, [`VmManager::load_instances`].)
        vm.not_stopping()?;
        // Before `pill-vm-net` starts and seals its file system: the folder of
        // the egress proxy's socket must be there for its rule to hold.
        self.sockets.make_for(&meta.id, net.is_some())?;
        // Named only where they are not beside the log, where each is looked for.
        let short = self.sockets.are_short();
        let network = net.as_ref().map(|program| NetSpec {
            program: program.clone(),
            mac: driver::mac_for(&meta.id),
            lan: network.lan,
            tailnet: network.tailnet,
            log: vm.dir.join("net.log"),
            socket: short.then(|| self.net_socket(&meta.id)),
            egress_socket: short.then(|| self.egress_socket(&meta.id)),
        });
        let mut cmdline = format!("{} pill.vm={} pill.shares={}", image.manifest.cmdline, meta.id, mounts.join(",")).trim().to_owned();
        cmdline.push_str(&read_only_arg(&shares));
        if network.is_some() {
            cmdline.push_str(" pill.net=1");
        }
        Ok(BootSpec {
            id: meta.id.clone(),
            instance: vm.dir.clone(),
            pids: image::pids_path(&self.data, &meta.id),
            guest_socket: self.guest_socket(&meta.id),
            kernel: image.kernel(),
            kernel_format: image.manifest.kernel_format.clone(),
            initrd: image.initrd(),
            rootfs: image.rootfs(),
            overlay: vm.dir.join("overlay.img"),
            cmdline,
            cpus: self.settings().cpus,
            memory_mb: self.settings().memory_mb,
            shares,
            state: vm.dir.join("state"),
            console_log: vm.dir.join("console.log"),
            network,
        })
    }

    /// The builds a VM here is given beside its image.
    fn layers_beside(&self) -> Option<Vec<crate::harness_install::GuestPin>> {
        if self.for_check.load(Ordering::SeqCst) {
            return None;
        }
        image::find(&self.data).ok().map(|image| self.wanted(&image))
    }

    /// The network VM `meta` is to have: what its turns asked for, never
    /// wider than this node's own setting.
    fn network_of(&self, meta: &Meta) -> VmNetwork {
        let node = self.settings().network;
        meta.network.map_or(node, |asked| asked.narrowest(node))
    }

    /// The network a VM gets when booted now: what it is to have, or none
    /// where the driver gives VMs no network device.
    fn network_now(&self, meta: &Meta) -> VmNetwork {
        let network = self.network_of(meta);
        if network.on && self.driver.net_program().is_none() { VmNetwork::OFF } else { network }
    }

    /// Boots or restores a VM that is not running. Held: its slot. Whether
    /// it booted now (false: it was running).
    async fn wake(&self, vm: &Arc<Vm>, slot: &mut Option<Box<dyn Running>>, room: Room) -> anyhow::Result<bool> {
        // One that waited for its slot while it was stopped finds it here, no VM's
        // any more.
        vm.not_stopping()?;
        let (network, booted, booted_image) = {
            let meta = vm.meta.read().unwrap_or_else(std::sync::PoisonError::into_inner);
            (self.network_now(&meta), meta.booted_network, meta.booted_image.clone())
        };
        // Its network changed since it booted: it boots again with the new
        // one, once nothing else runs in it (a command running keeps the
        // old one until it ends). A saved state holds the old device.
        let renetwork = booted.is_some_and(|booted| booted != network);
        // So it does once an image with the guest agent its harness needs took
        // the place of its own, which has not: each try would fail as the one
        // before it, and keep it awake. An image only newer waits until the VM
        // next sleeps: what a turn left running in it is not ended for that.
        let outgrown = booted_image.is_some_and(|booted| booted.agent_protocol < image::REQUIRED_AGENT_PROTOCOL)
            && image::find(&self.data).is_ok_and(|image| image.agent_protocol() >= image::REQUIRED_AGENT_PROTOCOL);
        if let Some(running) = slot.as_ref() {
            match running.gone() {
                None if (renetwork || outgrown) && vm.running.load(Ordering::SeqCst) <= 1 => {
                    tracing::info!(vm = %vm.dir.display(), from = ?booted, to = ?network, outgrown, "a VM's network changed, or its guest image is too old for its harness: it boots again");
                    let running = slot.take().expect("running");
                    running.sync().await;
                    if let Err(err) = running.stop().await {
                        tracing::warn!(error = %err, "the VM did not stop cleanly");
                    }
                }
                None => return Ok(false),
                Some(why) => {
                    tracing::warn!(vm = %vm.dir.display(), why, "a VM stopped by itself: it boots again");
                    *slot = None;
                }
            }
        }
        let gone_awake = |vm: &Vm| {
            // Nothing runs it any more (it stopped, or stopped by itself):
            // it is asleep, holding nothing.
            if matches!(vm.state(), VmState::Running | VmState::Booting) {
                vm.set(VmState::Sleeping);
                self.told();
            }
        };
        if let Err(why) = self.usable() {
            gone_awake(vm);
            anyhow::bail!(why);
        }
        // The size it is let in with is the size it boots with, whatever the
        // settings say by the time it boots.
        let settings = self.settings();
        let (memory_mb, cpus) = (settings.memory_mb, settings.cpus);
        let id = vm.id();
        {
            // At most `max_vms` awake at once, holding no more of the
            // machine than it keeps for VMs: idle ones sleep to make room
            // (a pre-warm makes none); when every other one is busy, this
            // one does not start.
            let _gate = tokio::select! {
                biased;
                () = vm.stops() => anyhow::bail!(STOPPING),
                gate = self.wake_gate.lock() => gate,
            };
            if let Err(err) = self.admit(vm, &id, memory_mb, cpus, room).await {
                gone_awake(vm);
                return Err(err);
            }
        }
        vm.prewarmed.store(false, Ordering::SeqCst);
        self.told();
        let started = std::time::Instant::now();
        // Whichever driver boots it, and before anything in its folder is used:
        // what the last VMM left there. (It may keep where the VM's folder
        // leads: `shared_folder`.)
        let of = id.clone();
        let looked_at = self.where_it_may_wait(vm, move |me, vm| driver::nothing_swapped(&of, &vm.dir).map_err(anyhow::Error::from).and_then(|()| me.spec(vm)));
        // Then a state with the network it had is no state: one whose mark stays
        // would bring that network back, so it is not booted. (Here, and not where it
        // may wait: a wake given up takes no mark from the state of a later one.)
        let looked_at = looked_at.await.flatten().and_then(|spec| {
            if renetwork {
                driver::unmark(&spec.state)?;
            }
            Ok(spec)
        });
        let mut spec = match looked_at {
            Ok(spec) => spec,
            Err(err) => {
                vm.set(VmState::Sleeping);
                self.told();
                return Err(err);
            }
        };
        spec.memory_mb = memory_mb;
        spec.cpus = cpus;
        let kind = self.driver.kind();
        let saved_by = vm.meta.read().unwrap_or_else(std::sync::PoisonError::into_inner).driver.unwrap_or_else(legacy_driver);
        if spec.has_state() && saved_by != kind {
            // Its state is another driver's, which this machine cannot run
            // now: it boots cold. Its disks were written out before it slept.
            tracing::warn!(vm = %spec.id, saved_by = ?saved_by, now = ?kind, "a VM's saved state is another driver's: it boots cold");
            self.unmark_or_sleep(vm, &spec)?;
        }
        // Nor one saved with no share of the harnesses there are now (by a node
        // from before it gave any, or before they were fetched), or with one
        // there no longer is: restored so, the guest would lack its harness for as
        // long as it is only ever put to sleep.
        let harnesses = spec.shares.iter().any(|share| share.tag == layer::TAG);
        let muse_policy = spec.cmdline.contains(&mount(layer::TAG, layer::POLICY_GUEST_ROOT));
        let saved_with = {
            let meta = vm.meta.read().unwrap_or_else(std::sync::PoisonError::into_inner);
            (meta.booted_harnesses, meta.booted_muse_policy)
        };
        if spec.has_state() && saved_with != (harnesses, muse_policy) {
            tracing::info!(vm = %spec.id, harnesses, muse_policy, "a VM's saved state is of other shares than it has now: it boots cold");
            self.unmark_or_sleep(vm, &spec)?;
        }
        // Nor one of another guest image than it boots with now: its kernel and
        // what it read of its root are in the state, and the root under them
        // would be another. One kept with no sums may be either: not restored.
        let image = spec.rootfs.parent().and_then(|dir| image::at(dir).ok()).map(|image| BootedImage::of(&image));
        let same = vm.meta.read().unwrap_or_else(std::sync::PoisonError::into_inner).booted_image == image;
        if spec.has_state() && !same {
            tracing::info!(vm = %spec.id, now = ?image, "a VM's saved state is of another guest image than it has now: it boots cold");
            self.unmark_or_sleep(vm, &spec)?;
        }
        // Without its mark, what is in its state folder is no state.
        driver::discard_partial_state(&spec.state);
        let wants_restore = spec.has_state() && self.driver.can_save();
        // Given up as soon as it is to stop: who stops it waits for the slot, and
        // the hub's every order behind that. What the driver started so far ends
        // as its boot is dropped.
        let booted = tokio::select! {
            biased;
            () = vm.stops() => {
                // Whether a VM ran on its disk by then is not known, so its state
                // is not used again, should the node end before its folder goes.
                // Nothing is lost with it: its sessions were copied out as it slept.
                let _ = driver::unmark(&spec.state);
                anyhow::bail!(STOPPING);
            }
            booted = self.driver.boot(&spec) => booted,
        };
        // A saved state is used once: after it, the VM's disk has moved on,
        // so the whole of it goes (gigabytes of memory, and nothing left to
        // read as half-saved after a crash). A VMM that already restored
        // from it keeps what it opened. Kept only when no VM ran at all.
        if !matches!(&booted, Err(err) if err.is::<driver::NothingRan>()) {
            driver::discard_state(&spec.state);
        }
        match booted {
            Ok(running) => {
                let restored = running.restored();
                let wake_ms = started.elapsed().as_millis() as u64;
                Counters::add(if restored { &self.metrics.restores } else { &self.metrics.cold_boots });
                if wants_restore && !restored {
                    Counters::add(&self.metrics.restore_fallbacks);
                    tracing::warn!(vm = %spec.id, driver = ?kind, "a VM's saved state did not restore: it booted cold");
                }
                self.metrics.last_wake_ms.store(wake_ms.saturating_add(1), Ordering::SeqCst);
                tracing::info!(vm = %spec.id, restored, wake_ms, pool_hit = false, prewarm = room == Room::SpareOnly, memory_mb, cpus, driver = ?kind, "a VM is up");
                let changed = {
                    let mut meta = vm.meta.write().unwrap_or_else(std::sync::PoisonError::into_inner);
                    let booted = if spec.network.is_some() { self.network_of(&meta) } else { VmNetwork::OFF };
                    let changed = meta.driver != Some(kind) || meta.booted_network != Some(booted) || (meta.booted_harnesses, meta.booted_muse_policy) != (harnesses, muse_policy) || meta.booted_image != image;
                    if changed {
                        meta.driver = Some(kind);
                        meta.booted_network = Some(booted);
                        meta.booted_harnesses = harnesses;
                        meta.booted_muse_policy = muse_policy;
                        meta.booted_image = image;
                    }
                    changed
                };
                *slot = Some(running);
                vm.ballooned.store(false, Ordering::SeqCst);
                if room == Room::SpareOnly && vm.running.load(Ordering::SeqCst) == 0 {
                    // Idle from now, before it is seen running: the reaper
                    // never takes it for one idle since it was assigned.
                    vm.idle_since.store(self.clock.now(), Ordering::SeqCst);
                }
                vm.set(VmState::Running);
                self.told();
                // In its slot first: who asked may go while this is waited for, and the VM
                // runs on. (The slot is let go of then, and the write goes on by itself: who
                // stops the VM waits for it, and who puts it to sleep need not.)
                if changed && let Err(err) = self.where_it_may_wait(vm, Self::keep_meta).await {
                    tracing::warn!(vm = %spec.id, error = %err, "what a VM is could not be kept: the node's next run has it as it was before");
                }
                // To stop since: who stops it finds it in its slot.
                vm.not_stopping().map(|()| true)
            }
            Err(err) => {
                vm.set(VmState::Sleeping);
                self.told();
                Err(err.context("the VM did not start"))
            }
        }
    }

    /// A stream to the guest of VM `id`, waking it first. The caller holds
    /// a run (`begin`) while it uses it.
    pub async fn connect(&self, id: &str) -> anyhow::Result<Box<dyn driver::GuestStream>> {
        let vm = self.by_id(id).ok_or_else(|| anyhow::anyhow!("no VM {id} on this node: it was stopped"))?;
        // A pre-warm booting it holds this slot: waited for, never booted twice.
        let mut slot = vm.slot.lock().await;
        self.wake(&vm, &mut slot, Room::MakeRoom).await?;
        vm.not_stopping()?;
        let running = slot.as_ref().expect("woken");
        if vm.prewarmed.swap(false, Ordering::SeqCst) {
            Counters::add(&self.metrics.pool_hits);
            tracing::info!(vm = id, restored = running.restored(), wake_ms = 0, pool_hit = true, "a command found its VM pre-warmed");
        }
        // Back up to what it booted with, whatever the settings say now.
        let booted_with = match vm.allocated_memory_mb.load(Ordering::SeqCst) {
            0 => self.settings().memory_mb,
            mb => mb,
        };
        if vm.ballooned.swap(false, Ordering::SeqCst)
            && let Err(err) = running.balloon(booted_with).await
        {
            tracing::warn!(error = %err, "the VM's memory could not be given back to it");
        }
        running.connect().await
    }

    /// A stream to the guest of VM `id` as it is: None where it is not up, and
    /// it is not woken.
    pub async fn connect_awake(&self, id: &str) -> Option<anyhow::Result<Box<dyn driver::GuestStream>>> {
        let vm = self.by_id(id)?;
        let slot = vm.slot.lock().await;
        let running = slot.as_ref().filter(|running| running.gone().is_none())?;
        Some(running.connect().await)
    }

    /// A command starts in VM `id`.
    pub fn begin(&self, id: &str) {
        if let Some(vm) = self.by_id(id) {
            vm.running.fetch_add(1, Ordering::SeqCst);
            vm.idle_since.store(0, Ordering::SeqCst);
        }
    }

    /// A command in VM `id` ended.
    pub fn end(&self, id: &str) {
        if let Some(vm) = self.by_id(id)
            && vm.running.fetch_sub(1, Ordering::SeqCst) == 1
        {
            vm.idle_since.store(self.clock.now(), Ordering::SeqCst);
        }
    }

    /// Stops VM `id` and removes its folder, though the one who asked goes:
    /// one left half stopped would be looked after by nobody.
    pub async fn stop(&self, id: &str) -> anyhow::Result<bool> {
        let id = id.to_owned();
        self.to_its_end(move |me| async move { me.stop_and_remove(&id, true).await }).await
    }

    /// `keep`: its thread's harness sessions, for its next VM.
    async fn stop_and_remove(&self, id: &str, keep: bool) -> anyhow::Result<bool> {
        let Some(vm) = self.by_id(id) else { return Ok(false) };
        // Before its slot is waited for: a boot that has it ends for this.
        vm.stopping.send_replace(true);
        vm.set(VmState::Stopping);
        self.told();
        // Whoever began to keep what it is before that is done first: it would be
        // kept again after it is forgotten. Nobody begins now ([`VmManager::keep_meta`]).
        // (That fails only as the node ends, which writes nothing more either.)
        let _ = self.where_it_may_wait(&vm, |_, vm| drop(vm.writing.lock().unwrap_or_else(std::sync::PoisonError::into_inner))).await;
        let mut slot = vm.slot.lock().await;
        vm.set(VmState::Stopping);
        if let Some(running) = slot.take() {
            // What the guest has yet to write of its harness's sessions.
            if keep && running.gone().is_none() {
                self.keep_disk_sessions(&vm, running.as_ref(), driver::KEEP_GRACE).await;
                running.sync().await;
            }
            if let Err(err) = running.stop().await {
                tracing::warn!(vm = id, error = %err, "a VM did not stop cleanly");
            }
        }
        // On disk before any of it goes: a node that ends in between, or is left with a part
        // that would not go, finds nothing there that is the thread's
        // ([`VmManager::remove_let_out`]).
        if !keep {
            let key = vm.meta.read().unwrap_or_else(std::sync::PoisonError::into_inner).key.clone();
            self.keep_let_out(id, &key);
        }
        // Not yet gone, before it is no VM's: a thread let out from here on finds it in one
        // or the other ([`VmManager::let_out`]).
        let mut removing = self.unremoved.removing(id);
        // While it is still the thread's VM: the next one is given them. Another stop that
        // had the slot first took them, or was to keep none, and may be removing its folder
        // now: nothing is moved there then, nor what that left of them kept.
        if keep && removing.is_some() && self.by_id(id).is_some() {
            self.take_sessions(&vm).await;
        }
        self.vms.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(id);
        drop(slot);
        self.told();
        // Another stop of it, or the loop after one that failed, removes it now: this one
        // sees to what that leaves.
        let mut backoff = driver::Backoff::new();
        let removing = loop {
            if let Some(removing) = removing {
                break removing;
            }
            backoff.wait().await;
            removing = self.unremoved.removing(id);
        };
        // Windows lets a file of a process that was killed go a moment after
        // the process: asked again for a while, then left to the loop.
        let until = tokio::time::Instant::now() + REMOVE_WITHIN;
        let mut backoff = driver::Backoff::new();
        loop {
            let ended = self.has_ended(id);
            let Err(err) = (if ended { self.remove_folders(id) } else { Err(not_ended()) }) else { break };
            // On a disk that is away it goes once that is back, however long, and where a
            // process of it outlived its kill, or the boot this stop cut short, once that has
            // ended: until then what is kept of its processes holds its thread back, should
            // that be removed ([`VmManager::settle_removed`]).
            // No archive or removal of its thread, which is asked for once, fails for either.
            if !ended || is_away(&self.data.join("vm")) {
                let once = if ended { "the disk it is on is back" } else { "it is known that nothing of it runs any more" };
                let key = vm.meta.read().unwrap_or_else(std::sync::PoisonError::into_inner).key.clone();
                // One let out, or removed, keeps nothing (`let_out`): meanwhile too, whichever
                // of the two is later seeing what the other did.
                let keeps = || self.is_kept_in(&key) && !self.owed.has_thread(&key);
                let keep = keep && keeps();
                self.owed.owe_vm(id, &key, keep);
                if keep && !keeps() {
                    self.owed.keep_none_of(&key);
                }
                if keep {
                    tracing::warn!(vm = id, thread = key, error = %err, "a VM was stopped; once {once} its folder is removed, and the harness sessions its thread keeps are taken out first");
                } else {
                    tracing::warn!(vm = id, thread = key, error = %err, "a VM was stopped; its folder is removed once {once}");
                }
                return Ok(true);
            }
            if !cfg!(windows) || tokio::time::Instant::now() >= until {
                if cfg!(windows) {
                    // It did stop, and is no VM's any more: only its folder
                    // is still held, and goes later.
                    tracing::warn!(vm = id, error = %err, "a VM was stopped; its folder is removed later");
                    return Ok(true);
                }
                return Err(err.into());
            }
            backoff.wait().await;
        }
        self.went(removing);
        tracing::info!(vm = id, "a VM was stopped and its folder removed");
        Ok(true)
    }

    /// Stops a thread's VM, if it has one.
    pub async fn stop_for(&self, key: &str) -> anyhow::Result<bool> {
        match self.id_for(key) {
            Some(id) => self.stop(&id).await,
            None => Ok(false),
        }
    }

    /// As [`VmManager::stop_for`], for a thread that has no VM after this one:
    /// nothing of it is kept, nor waited for.
    pub async fn stop_for_good(&self, key: &str) -> anyhow::Result<bool> {
        let Some(id) = self.id_for(key) else { return Ok(false) };
        self.to_its_end(move |me| async move { me.stop_and_remove(&id, false).await }).await
    }

    /// Waits out a VM of thread `key` that is being stopped: a turn that comes
    /// meanwhile is not given that one, but the next, with its sessions.
    pub async fn stopped_for(&self, key: &str) {
        while let Some(vm) = self.by_key(key).filter(|vm| vm.state() == VmState::Stopping) {
            // Held by who stops it, until it is no VM's any more.
            drop(vm.slot.lock().await);
            tokio::task::yield_now().await;
        }
    }

    /// Stops every VM and removes its folder, and empties the overlay pool.
    pub async fn stop_all(&self) {
        let ids: Vec<String> = self.vms.lock().unwrap_or_else(std::sync::PoisonError::into_inner).keys().cloned().collect();
        // All at once: each may wait for its guest to write its disks out. Each is in a task
        // of its own already ([`VmManager::stop`]), so one that holds its thread
        // ([`driver::aside`]) holds up no other. Not in a set of tasks, as in
        // [`VmManager::sleep_all`]: dropped with this, that would leave them half stopped.
        futures::future::join_all(ids.iter().map(|id| async move {
            if let Err(err) = self.stop(id).await {
                tracing::warn!(vm = id, error = %err, "a VM's folder could not be removed");
            }
        }))
        .await;
        self.pool.drain();
    }

    /// Puts every running VM to sleep: the node is stopping.
    pub async fn sleep_all(&self) {
        let vms: Vec<Arc<Vm>> = self.vms.lock().unwrap_or_else(std::sync::PoisonError::into_inner).values().cloned().collect();
        let Some(me) = self.me.upgrade() else { return };
        // All at once (DUR-1): each waits out its own sync grace and save,
        // and one after another a node with several VMs held its stop for
        // each of them in turn. Each in a task of its own: what one does on its
        // thread ([`driver::aside`]) would hold up the others, and the bound on
        // this. Given up at that bound, they are only told to end, and none is
        // waited for here: each ends where it next waits, and what it has of its
        // VM goes with it, if that comes before the node's runtime is gone (`main`
        // gives that 2 s). A process of a VM that is still there then outlives
        // the node, and is for its next start to find named and end.
        let mut sleeping = tokio::task::JoinSet::new();
        for vm in vms {
            let me = me.clone();
            sleeping.spawn(async move { me.sleep(&vm).await });
        }
        while let Some(slept) = sleeping.join_next().await {
            if let Err(err) = slept {
                tracing::warn!(error = %err, "a VM could not be put to sleep");
            }
        }
    }

    /// Where the node fetches its guest image from by itself, when its
    /// Isolated VM is on, its hypervisor is there and no image is (or none
    /// this machine boots), and asked for a newer one when the image there is
    /// outdated ([`image::Image::outdated`]). None (unless set): never; a test
    /// sets it, and the node sets [`AutoFetch::for_node`].
    pub fn set_auto_fetch(&self, source: Option<AutoFetch>) {
        *self.fetcher.source.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = source;
        self.fetcher.anew();
    }

    /// Whether the node is fetching its guest image now.
    pub fn fetching_image(&self) -> bool {
        self.fetcher.running.load(Ordering::SeqCst)
    }

    /// Forgets an earlier failure's backoff and looks again now: the
    /// fetch starts if the image is still missing, or behind the node.
    fn retry_image_fetch_now(&self) {
        if self.fetcher.source.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_none() {
            return;
        }
        // A fresh start: the next failure waits a minute again, not what
        // the failures before it had climbed to.
        self.fetcher.anew();
        let (Some(me), Ok(runtime)) = (self.me.upgrade(), tokio::runtime::Handle::try_current()) else { return };
        runtime.spawn(async move {
            me.probe().await;
        });
    }

    /// Starts fetching the guest image in the background, the image being
    /// missing and the hypervisor there, if the node fetches it by itself,
    /// its Isolated VM is on, no fetch runs and no backoff holds it.
    fn fetch_image(&self) -> Fetching {
        let Some(source) = self.fetcher.source.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone() else { return Fetching::No };
        if !self.settings().enabled {
            return Fetching::No;
        }
        if self.fetcher.running.load(Ordering::SeqCst) {
            return Fetching::Now;
        }
        let failed = self.fetcher.failures.load(Ordering::SeqCst) > 0;
        if self.clock.now() < self.fetcher.next_at.load(Ordering::SeqCst) {
            return if failed { Fetching::Failed } else { Fetching::No };
        }
        let (Some(me), Ok(runtime)) = (self.me.upgrade(), tokio::runtime::Handle::try_current()) else { return Fetching::No };
        if self.fetcher.running.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).is_err() {
            return Fetching::Now;
        }
        let mut run = FetchRun { me: me.clone(), newer: false, ended: false };
        tracing::info!(channel = source.channel, base = source.base, "no guest image is installed: fetching the channel's");
        runtime.spawn(async move {
            // What an interrupted fetch left (a node restarted mid-download)
            // goes before this one starts.
            let data = me.data.clone();
            let _ = tokio::task::spawn_blocking(move || fetch::sweep_staging(&data)).await;
            let fetched = match &source.pinned {
                Some(pinned) => fetch::from_release_trusting(&me.data, &source.base, &source.channel, None, false, pinned).await,
                None => fetch::from_release(&me.data, &source.base, &source.channel, None, false).await,
            };
            // Installed is not enough: this machine must boot it (an image
            // with no bzImage on an Intel Mac, one for another processor),
            // else the next probe would fetch it again at once, and again.
            let fetched = fetched.and_then(|image| match image::find(&me.data) {
                Ok(_) => Ok(image),
                Err(why) => Err(format!("release {}'s guest image was installed, but this machine cannot use it: {why}", image.manifest.version)),
            });
            match fetched {
                Ok(image) => {
                    tracing::info!(version = image.manifest.version, arch = image.manifest.arch, "the guest image was fetched and installed");
                    // It is the channel's newest: nothing newer to ask for yet.
                    run.done();
                    me.prune_images().await;
                }
                Err(why) => {
                    let (failures, wait) = run.failed();
                    tracing::warn!(error = why, failures, retry_in_s = wait.as_secs(), "the guest image could not be fetched");
                }
            }
            drop(run);
            // Looked at again at once: available now (and the pool fills),
            // or the reason as it stands after the failure.
            me.probe().await;
        });
        Fetching::Now
    }

    /// Asks the node's channel, in the background, for a guest image newer than
    /// `installed`, when that one is outdated ([`image::Image::outdated`]) and
    /// the node fetches its image by itself, its Isolated VM is on, no fetch
    /// runs and none is held back. `installed` stays in use all the while, and
    /// after it where there is no newer one or it could not be had: nothing
    /// here is ever a reason to give a thread no VM.
    fn refresh_image(&self, installed: &image::Image) {
        let Some(source) = self.fetcher.source.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone() else { return };
        if !self.settings().enabled || self.clock.now() < self.fetcher.refresh_at.load(Ordering::SeqCst) || !installed.outdated(source.node.as_ref()) {
            return;
        }
        let (Some(me), Ok(runtime)) = (self.me.upgrade(), tokio::runtime::Handle::try_current()) else { return };
        if self.fetcher.running.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).is_err() {
            return;
        }
        let mut run = FetchRun { me: me.clone(), newer: true, ended: false };
        let had = installed.manifest.version.clone();
        tracing::info!(installed = had, agent_protocol = installed.agent_protocol(), channel = source.channel, base = source.base, "the guest image is behind this node: asking its channel for a newer one");
        runtime.spawn(async move {
            let data = me.data.clone();
            let _ = tokio::task::spawn_blocking(move || fetch::sweep_staging(&data)).await;
            let refreshed = fetch::refresh(&me.data, &source.base, &source.channel, source.pinned.as_ref()).await;
            match &refreshed {
                Ok(done) => {
                    match done {
                        fetch::Refreshed::Installed(image) => tracing::info!(from = had, to = image.manifest.version, "the guest image was replaced by a newer one: VMs boot with it from now"),
                        fetch::Refreshed::NotNewer(release) => tracing::info!(installed = had, release, "the channel has no newer guest image yet"),
                        fetch::Refreshed::NoImage(release) => tracing::info!(installed = had, release, "the channel's release ships no guest image for this machine: the one installed stays"),
                    }
                    run.done();
                }
                Err(why) => {
                    let (failures, wait) = run.failed();
                    tracing::warn!(installed = had, error = why, failures, retry_in_s = wait.as_secs(), "a newer guest image could not be fetched: the one installed stays");
                }
            }
            let Ok(fetch::Refreshed::Installed(image)) = refreshed else { return };
            // Still this fetch's: another begins only once these are done.
            me.recycle_prewarmed(&image.manifest.version).await;
            me.prune_images().await;
            drop(run);
            // What the new image carries may be other than the old one did.
            me.probe().await;
        });
    }

    /// Removes the images installed earlier that nothing uses any more: neither
    /// the one in use nor one a VM awake was booted with. (One asleep boots with
    /// the one in use, whatever it was booted with: [`VmManager::wake`].)
    async fn prune_images(&self) {
        // Read before the VMs are looked at: one that begins to boot after that
        // boots with this one, or with one installed since, which is not touched.
        let Ok(image) = image::find(&self.data) else { return };
        let mut keep = vec![image.manifest.version];
        for vm in self.awake_except(None) {
            let booted = vm.meta.read().unwrap_or_else(std::sync::PoisonError::into_inner).booted_image.clone();
            // Which one a VM that boots now took is not said yet: at a later look.
            let (Some(booted), false) = (booted, vm.state() == VmState::Booting) else { return };
            keep.push(booted.version);
        }
        let data = self.data.clone();
        let removed = tokio::task::spawn_blocking(move || image::prune(&data, &keep)).await.unwrap_or_default();
        if !removed.is_empty() {
            tracing::info!(removed = removed.join(", "), "guest images nothing uses any more were removed");
        }
    }

    /// Boots again, with image `version`, the VMs booted ahead with another that
    /// no command has used yet: nothing of a thread's runs in them. Every other
    /// VM awake is left as it is, and boots with it when it next wakes from
    /// sleep ([`VmManager::wake`]). (The overlays kept ready are blank disks, of
    /// no image.)
    async fn recycle_prewarmed(&self, version: &str) {
        let vms: Vec<Arc<Vm>> = self.vms.lock().unwrap_or_else(std::sync::PoisonError::into_inner).values().cloned().collect();
        for vm in vms {
            let id = vm.id();
            {
                // One being pre-warmed is waited for: it may be booting with the
                // old image.
                let mut slot = vm.slot.lock().await;
                let other = vm.meta.read().unwrap_or_else(std::sync::PoisonError::into_inner).booted_image.as_ref().is_some_and(|booted| booted.version != version);
                // Looked at with its slot held: a command that came first keeps
                // it, and one that comes now waits and boots it itself.
                if !other || !vm.prewarmed.load(Ordering::SeqCst) || vm.running.load(Ordering::SeqCst) > 0 {
                    continue;
                }
                let Some(running) = slot.take() else { continue };
                vm.set(VmState::Stopping);
                self.told();
                if running.gone().is_none() {
                    running.sync().await;
                }
                if let Err(err) = running.stop().await {
                    tracing::warn!(vm = id, error = %err, "a pre-warmed VM did not stop cleanly");
                }
                vm.set(VmState::Sleeping);
                self.told();
            }
            match self.prewarm_now(&id).await {
                Ok(_) => tracing::info!(vm = id, image = version, "a pre-warmed VM boots with the newer guest image"),
                Err(err) => tracing::debug!(vm = id, error = %format!("{err:#}"), "a VM was not pre-warmed again"),
            }
        }
    }

    /// Takes the mark off a saved state that `vm`, which is about to boot, is not to be
    /// restored from. Where it will not go the VM is asleep again, and not booted: it
    /// would be restored from that state.
    fn unmark_or_sleep(&self, vm: &Vm, spec: &BootSpec) -> anyhow::Result<()> {
        driver::unmark(&spec.state).map_err(|err| {
            vm.set(VmState::Sleeping);
            self.told();
            anyhow::Error::new(err).context("the VM's saved state is of no use to it now, and could not be taken away: it is not booted")
        })
    }

    /// Removes the folder of VM `id`, which has stopped, and its sockets': each
    /// whatever becomes of the other.
    fn remove_folders(&self, id: &str) -> std::io::Result<()> {
        driver::aside(|| image::remove_instance(&self.data, id).and(self.sockets.remove_for(id)))
    }

    /// As [`VmManager::remove_folders`], of a VM in which a process may have outlived whoever
    /// stopped it, or an earlier run of the node: ended first. An error where one has not
    /// ended, and then nothing goes: what is kept of it is all that says it may still write
    /// where the VM's thread worked ([`VmManager::settle_removed`]).
    fn remove_ended(&self, id: &str) -> std::io::Result<()> {
        if self.has_ended(id) { self.remove_folders(id) } else { Err(not_ended()) }
    }

    /// As [`VmManager::remove_ended`], of a VM that is nobody's: what will not go
    /// now goes later ([`VmManager::remove_leftovers`]). Left to whoever removes it already.
    fn remove_now_or_later(&self, id: &str) {
        let Some(removing) = self.unremoved.removing(id) else { return };
        match self.remove_ended(id) {
            Ok(()) => self.went(removing),
            Err(err) => tracing::warn!(vm = id, error = %err, "a VM's folder could not all be removed yet"),
        }
    }

    /// Lets out the threads removed while the disk was away, and removes the folders of VMs
    /// stopped that would not go then, and those of the sockets of VMs that were no more as
    /// the node started: none that is being removed now. (Which those are is not held
    /// meanwhile: a turn that lets its thread out asks for it.)
    pub(crate) fn remove_leftovers(&self) {
        self.settle_owed();
        // (Only this asks for them. A VM of such an id may be there again by now, with the
        // disk it was on: it is none of this run's, and its next boot makes them anew.)
        self.unswept.lock().unwrap_or_else(std::sync::PoisonError::into_inner).retain(|id| self.sockets.remove_for(id).is_err());
    }

    /// Removes the folders of the VMs that would not go before. Of a thread's VMs whose disk
    /// was away the latest goes first, for its harness sessions are the ones kept.
    fn remove_left(&self) {
        let owed = self.owed.vm_ids();
        let others = self.unremoved.left();
        for id in owed.iter().chain(others.iter().filter(|id| !owed.contains(id))) {
            self.remove_leftover(id);
        }
    }

    /// Removes the folders of VM `id`, which would not go before. Of one stopped while its
    /// disk was away, its thread's harness sessions are taken out first
    /// ([`VmManager::take_sessions`] found none then). False where somebody else does so just
    /// now, and nothing was done.
    fn remove_leftover(&self, id: &str) -> bool {
        let removing = match self.unremoved.again(id) {
            Again::Taken(removing) => removing,
            Again::Going => return false,
            Again::Gone => return true,
        };
        if let Some(vm) = self.owed.vm(id).filter(|vm| vm.keep)
            && !self.take_owed_sessions(id, &vm)
        {
            return true;
        }
        if self.remove_ended(id).is_err() {
            return true;
        }
        self.went(removing);
        tracing::info!(vm = id, "a stopped VM's folder went at last");
        true
    }

    /// The folders of the VM that is `removing` are gone: it is owed no more, if it was.
    fn went(&self, mut removing: Removing<'_>) {
        removing.gone = true;
        if self.owed.vm(removing.id).is_some()
            && let Err(err) = self.keep_gone(&[image::META, image::INSTANCES]).and_then(|()| self.owed.settle_vm(removing.id))
        {
            tracing::warn!(vm = removing.id, error = %err, "that a stopped VM's folder went could not be kept: it is looked for again");
        }
    }

    /// Takes the harness sessions of its thread out of the folder of VM `id`, which is `vm`
    /// and is to go. Whether it may go now: where they would not all be taken they are asked
    /// for again later, [`SESSIONS_TRIES`] times in all, for nothing else has them.
    fn take_owed_sessions(&self, id: &str, vm: &owed::OwedVm) -> bool {
        let keeps = || self.is_kept_in(&vm.key) && !self.owed.has_thread(&vm.key);
        if keeps() {
            if self.owed.waits_for_later(vm) {
                return false;
            }
            let instances = image::instances_dir(&self.data);
            let last = self.by_key(&vm.key).map(|last| last.dir.join("tmp"));
            // The last VM its thread had: what is kept is of one before it, as where a VM stops
            // with its disk there. Else what the thread has by now is later.
            let is_last = last.is_none() && !vm.followed;
            let taken = self.sessions_at(&vm.key).and_then(|store| take_in_time(&instances.join(id), |tmp| if is_last { sessions::take(tmp, &store) } else { sessions::take_missing(tmp, &store, last.as_deref()) }));
            // Let out meanwhile: as in `take_sessions`.
            if !keeps()
                && let Err(err) = self.sessions_at(&vm.key).and_then(|store| sessions::remove(&store))
            {
                tracing::warn!(thread = vm.key, error = %err, "the harness sessions kept of a thread's VM could not be removed: the sweep takes them");
            }
            // (Away again, there were none to find.)
            if !instances.is_dir() {
                return false;
            }
            match taken {
                Ok(0) => {}
                Ok(folders) => tracing::info!(vm = id, thread = vm.key, folders, "the harness sessions in a stopped VM's folder are kept for its thread's next"),
                Err(err) if self.owed.failed(id) < SESSIONS_TRIES => {
                    tracing::warn!(vm = id, thread = vm.key, error = %err, "the harness sessions in a stopped VM's folder could not all be taken out yet: it stays, and they are asked for again");
                    return false;
                }
                Err(err) => tracing::warn!(vm = id, thread = vm.key, error = %err, "the harness sessions in a stopped VM's folder could not all be taken out, and it goes with them"),
            }
        }
        self.owed.took(id);
        true
    }

    /// Opens the exec socket, once: what a thread's commands and harness go to.
    fn open_socket(&self) -> anyhow::Result<()> {
        let mut open = self.socket.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(me) = self.me.upgrade().filter(|_| !*open) else { return Ok(()) };
        exec::serve(me)?;
        *open = true;
        self.serving.store(true, Ordering::SeqCst);
        self.refresh_pool();
        Ok(())
    }

    /// Starts the exec socket and the reaper. Where no thread is given a VM yet
    /// ([`VmManager::threads_held_off`]) the socket waits for the first look
    /// that finds one may be ([`VmManager::probe`]): the looking starts anyway.
    ///
    /// Where this OS has no Isolated VMs at all (its static ceiling,
    /// [`os_capability`], never a live probe: a machine of macOS or Linux
    /// whose hypervisor is missing at start keeps its socket and the loop
    /// that probes again), neither starts: nothing to serve.
    pub fn run(self: &Arc<Self>) -> anyhow::Result<()> {
        let ceiling = os_capability();
        if !ceiling.is_available() {
            tracing::info!(reason = ceiling.reason().unwrap_or(NOT_AVAILABLE), "the Isolated VM is not built for this system: no exec socket");
            return Ok(());
        }
        // First: a look that ends meanwhile opens it itself.
        self.ran.store(true, Ordering::SeqCst);
        if let Some(why) = self.threads_held_off() {
            tracing::info!(reason = why, "no thread runs in an Isolated VM on this system yet: no exec socket");
        } else if let Err(err) = self.open_socket() {
            // Every look tries again ([`VmManager::probe`]), and until one does
            // it the machine is not said to run one, whatever the look before
            // this found.
            tracing::warn!(error = %format!("{err:#}"), "the Isolated VM's exec socket did not start");
            {
                let mut probe = self.probe.write().unwrap_or_else(std::sync::PoisonError::into_inner);
                *probe = Probe::no(probe.driver, HARNESS_NOT_SET_UP);
            }
            self.told();
        }
        // What a fetch or install stopped part way left (a node restarted
        // mid-download): gone before anything else looks at the images.
        let data = self.data.clone();
        tokio::task::spawn_blocking(move || fetch::sweep_staging(&data));
        let manager = self.clone();
        tokio::spawn(async move {
            let mut every = tokio::time::interval(std::time::Duration::from_secs(1));
            every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            let mut looked = 0u64;
            loop {
                every.tick().await;
                manager.driver.tidy();
                manager.tick().await;
                // What the machine has is looked at again now and then: an
                // image installed, a VMM put in place.
                looked += 1;
                if looked.is_multiple_of(60) {
                    manager.probe().await;
                    // On a thread that may wait: for what an earlier run left to end, for
                    // harness sessions to move, and for the disk.
                    let leftovers = manager.clone();
                    if let Err(err) = tokio::task::spawn_blocking(move || leftovers.remove_leftovers()).await {
                        tracing::warn!(error = %err, "what is left of stopped VMs could not be seen to");
                    }
                    manager.prune_images().await;
                }
            }
        });
        Ok(())
    }
}

/// Says the VM's report to the hub whenever it changes, a moment after the
/// last change.
pub fn report_changes(node: &Arc<crate::node::Node>) {
    let node = node.clone();
    let mut changes = node.shared.vm.subscribe();
    tokio::spawn(async move {
        let mut said: Option<VmReport> = None;
        while changes.changed().await.is_ok() {
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            let report = node.shared.vm.report();
            if said.as_ref() != Some(&report) {
                node.link.send(pill_proto::wire::NodeFrame::Vm(report.clone()));
                said = Some(report);
            }
            // The engine has a harness it had not: the hub hears of it now,
            // not when the node next connects.
            if node.shared.vm.new_launchers.swap(false, Ordering::SeqCst) {
                node.tell_carries().await;
            }
        }
    });
}

/// An image in use in `data`, whose manifest says it carries `harnesses`.
#[cfg(test)]
fn install_an_image(data: &Path, harnesses: &[&str]) {
    install_an_image_for(data, harnesses, false);
}

/// As [`install_an_image`]; with `bzimage`, one an Intel Mac boots too.
#[cfg(test)]
fn install_an_image_for(data: &Path, harnesses: &[&str], bzimage: bool) {
    let from = data.join("built");
    std::fs::create_dir_all(&from).unwrap();
    std::fs::write(from.join("vmlinux"), b"a kernel").unwrap();
    std::fs::write(from.join("rootfs.img"), b"a root filesystem").unwrap();
    let sum = |name: &str| image::sha256_of(&from.join(name)).unwrap();
    let mut manifest = serde_json::json!({ "version": "1", "kernel_sha256": sum("vmlinux"), "rootfs_sha256": sum("rootfs.img"), "arch": image::this_arch() });
    if bzimage && image::this_arch() == "x86_64" {
        let mut bz = vec![0u8; 0x400];
        bz[0x202..0x206].copy_from_slice(b"HdrS");
        std::fs::write(from.join(image::BZIMAGE), &bz).unwrap();
        manifest["bzimage_sha256"] = sum(image::BZIMAGE).into();
    }
    if !harnesses.is_empty() {
        manifest["harnesses"] = harnesses.into();
    }
    std::fs::write(from.join("manifest.json"), manifest.to_string()).unwrap();
    let installed = image::install(data, &from).unwrap();
    assert_eq!(installed.harnesses(), harnesses, "kept as it is installed");
}

#[cfg(test)]
mod capability_tests {
    use super::*;

    #[tokio::test]
    async fn no_driver_never_runs_a_vm_and_says_the_oss_ceiling() {
        let probe = NoDriver.probe().await;
        assert!(!probe.available);
        assert_eq!(probe.driver, VmDriverKind::None);
        assert!(!NoDriver.can_save());
        assert_eq!(os_capability(), pill_platform::vm::capability());
        let built = cfg!(any(target_os = "macos", target_os = "linux", all(windows, target_arch = "x86_64")));
        assert_eq!(os_capability().is_available(), built);
        assert_eq!(probe.reason.as_deref(), Some(os_capability().reason().unwrap_or("Isolated VMs are not available on this system")));
        if cfg!(windows) && !built {
            assert!(matches!(os_capability(), pill_proto::PlatformCapability::UnsupportedOnThisArchitecture { .. }));
        }
        // The chain of this machine's drivers always ends in it, so a machine
        // with none is only ever told no.
        let drivers = this_machines_drivers();
        assert_eq!(drivers.last().map(|d| d.kind()), Some(VmDriverKind::None));
        if cfg!(windows) && std::env::var_os("PILL_VM_DRIVER").is_none() {
            let kinds: Vec<VmDriverKind> = drivers.iter().map(|d| d.kind()).collect();
            let want: &[VmDriverKind] = if built { &[VmDriverKind::Libkrun, VmDriverKind::None] } else { &[VmDriverKind::None] };
            assert_eq!(kinds, want);
        }
    }

    /// A driver that can always run a VM, and must never be asked to.
    #[cfg(windows)]
    struct Ready;

    #[cfg(windows)]
    #[async_trait::async_trait]
    impl MicroVmDriver for Ready {
        fn kind(&self) -> VmDriverKind {
            VmDriverKind::Libkrun
        }
        async fn probe(&self) -> Probe {
            Probe::yes(VmDriverKind::Libkrun)
        }
        fn can_save(&self) -> bool {
            false
        }
        async fn boot(&self, _spec: &BootSpec) -> anyhow::Result<Box<dyn Running>> {
            panic!("a VM was booted for a thread on Windows")
        }
    }

    /// On Windows a node gives no thread a VM without a harness to run in it,
    /// with the hypervisor, the helper and the member's yes all there: its
    /// commands would run on the machine. It says so to the hub, listens for
    /// none, and the check's own manager still runs one.
    #[cfg(windows)]
    #[tokio::test]
    async fn on_windows_no_thread_is_given_a_vm_and_the_check_still_is() {
        let data = std::env::temp_dir().join(format!("pvh-{}", &uuid::Uuid::new_v4().simple().to_string()[..10]));
        let folder = data.join("threads").join("thr_a");
        std::fs::create_dir_all(&folder).unwrap();
        let vm = VmManager::new(&data, Arc::new(Ready), Arc::new(config::SystemClock), PathBuf::from("pill-node.exe"));
        vm.configure(VmSettings { enabled: true, ..VmSettings::default() }).await.unwrap();
        let probe = vm.probe().await;
        assert!(!probe.available);
        assert_eq!(probe.reason.as_deref(), Some(image::NOT_INSTALLED));
        // An image with none in it, as every image is today.
        install_an_image(&data, &[]);
        assert_eq!(vm.probe().await.reason.as_deref(), Some(NO_GUEST_HARNESS));
        assert!(!vm.report().available, "nor is the hub told there is one");
        let isolation = Isolation { key: "thr_a".into(), compartment: None, label: String::new(), network: None };
        let refused = vm.assign(&isolation, &folder).unwrap_err();
        assert!(refused.contains(NO_GUEST_HARNESS), "{refused}");
        for harness in ["claude-code", "codex", "opencode", "pi", "antigravity", "muse", "cursor", ""] {
            assert!(vm.refuses_harness(harness).is_some(), "{harness} would have run on the machine");
        }
        // One that names a harness, with no launcher the engine starts it by:
        // nor then.
        install_an_image(&data, &["claude"]);
        assert_eq!(vm.probe().await.reason.as_deref(), Some(HARNESS_NOT_SET_UP));
        assert_eq!(vm.refuses_harness("claude-code").as_deref(), Some(HARNESS_NOT_SET_UP));
        assert!(vm.refuses_harness("codex").is_some_and(|why| why != HARNESS_NOT_SET_UP), "the image does not carry it");
        assert!(vm.env_for("thr_a").is_none());
        vm.run().unwrap();
        assert!(std::fs::symlink_metadata(vm.exec_socket()).is_err(), "nothing listens for a command");
        // The check's own.
        vm.set_for_check();
        assert!(vm.probe().await.available);
        let _ = std::fs::remove_dir_all(&data);
    }

    /// A node that runs with nothing for a guest listens for nothing; once an
    /// image that carries a harness is installed beside it, its next look opens
    /// the socket, has the engine start the harness by its launcher, and says
    /// that threads may have a VM. In a process of its own, as it changes the
    /// process's variables.
    #[cfg(windows)]
    #[tokio::test]
    async fn on_windows_the_socket_opens_once_a_harness_comes_as_the_node_runs() {
        const CHILD: &str = "PILL_SOCKET_CHILD";
        let name = "vm::capability_tests::on_windows_the_socket_opens_once_a_harness_comes_as_the_node_runs";
        let Some(data) = std::env::var_os(CHILD).map(PathBuf::from) else {
            let data = paths::resolved(&std::env::temp_dir()).join(format!("pvh-{}", &uuid::Uuid::new_v4().simple().to_string()[..10]));
            std::fs::create_dir_all(&data).unwrap();
            let done = std::process::Command::new(std::env::current_exe().unwrap()).args(["--exact", name, "--test-threads=1"]).env(CHILD, &data).env_remove("CLAUDE_CODE_EXECUTABLE").env_remove("CODEX_EXECUTABLE").output().unwrap();
            let out = String::from_utf8_lossy(&done.stdout);
            assert!(done.status.success() && out.contains("1 passed"), "{out}{}", String::from_utf8_lossy(&done.stderr));
            let _ = std::fs::remove_dir_all(&data);
            return;
        };
        install_an_image(&data, &[]);
        assert!(exec::install_launchers(&data.join("engine")).is_empty());
        let vm = VmManager::new(&data, Arc::new(Ready), Arc::new(config::SystemClock), PathBuf::from("pill-node.exe"));
        vm.configure(VmSettings { enabled: true, ..VmSettings::default() }).await.unwrap();
        vm.run().unwrap();
        assert!(!vm.probe().await.available);
        let listens = || std::fs::symlink_metadata(vm.exec_socket()).is_ok();
        assert!(!listens(), "nothing to listen for");
        install_an_image(&data, &["claude"]);
        assert!(!listens() && vm.usable().is_err(), "not before it was looked at");
        assert!(vm.probe().await.available);
        assert!(listens());
        assert_eq!((vm.usable(), vm.refuses_harness("claude-code")), (Ok(()), None));
        assert!(vm.refuses_harness("codex").is_some());
        // One without: refused again, by the image alone.
        install_an_image(&data, &[]);
        assert!(!vm.probe().await.available && vm.usable().is_err());
    }

    /// Turned off, and the node started again: the harnesses fetched for the
    /// guest are not looked at, and the machine is still one that can run a VM,
    /// or its member could never turn them on again. Nothing listens and no
    /// thread is given one; turned on, it is what is there that counts.
    #[cfg(windows)]
    #[tokio::test]
    async fn on_windows_vms_turned_off_can_be_turned_on_after_a_restart() {
        let data = std::env::temp_dir().join(format!("pvh-{}", &uuid::Uuid::new_v4().simple().to_string()[..10]));
        std::fs::create_dir_all(&data).unwrap();
        install_an_image(&data, &[]);
        let manager = || VmManager::new(&data, Arc::new(Ready), Arc::new(config::SystemClock), PathBuf::from("pill-node.exe"));
        manager().configure(VmSettings { enabled: true, ..VmSettings::default() }).await.unwrap();
        manager().configure(VmSettings { enabled: false, ..VmSettings::default() }).await.unwrap();
        // As a node starts: a look, the loop, and a look again.
        let vm = manager();
        assert!(!vm.settings().enabled);
        assert_eq!(vm.probe().await.reason, None);
        vm.run().unwrap();
        assert!(vm.probe().await.available && vm.report().available);
        assert!(std::fs::symlink_metadata(vm.exec_socket()).is_err(), "nothing listens");
        assert!(vm.usable().is_err() && vm.refuses_harness("claude-code").is_some());
        // On, with none fetched: said as it is, and nothing listens then either.
        vm.configure(VmSettings { enabled: true, ..VmSettings::default() }).await.unwrap();
        assert!(!vm.report().available && vm.usable().is_err());
        assert!(std::fs::symlink_metadata(vm.exec_socket()).is_err());
        let _ = std::fs::remove_dir_all(&data);
    }

    /// A socket that cannot be opened as the node starts: the machine is not
    /// said to run a VM from then on, though the look before found that it can,
    /// until a look opens it. In a process of its own, as it changes the
    /// process's variables.
    #[cfg(windows)]
    #[tokio::test]
    async fn on_windows_a_socket_that_does_not_open_leaves_no_vm_on_offer() {
        const CHILD: &str = "PILL_NO_SOCKET_CHILD";
        let name = "vm::capability_tests::on_windows_a_socket_that_does_not_open_leaves_no_vm_on_offer";
        let Some(data) = std::env::var_os(CHILD).map(PathBuf::from) else {
            let data = paths::resolved(&std::env::temp_dir()).join(format!("pvh-{}", &uuid::Uuid::new_v4().simple().to_string()[..10]));
            std::fs::create_dir_all(&data).unwrap();
            let done = std::process::Command::new(std::env::current_exe().unwrap()).args(["--exact", name, "--test-threads=1"]).env(CHILD, &data).env_remove("CLAUDE_CODE_EXECUTABLE").env_remove("CODEX_EXECUTABLE").output().unwrap();
            let out = String::from_utf8_lossy(&done.stdout);
            assert!(done.status.success() && out.contains("1 passed"), "{out}{}", String::from_utf8_lossy(&done.stderr));
            let _ = std::fs::remove_dir_all(&data);
            return;
        };
        install_an_image(&data, &["claude"]);
        for (var, launcher) in exec::install_launchers(&data.join("engine")) {
            // SAFETY: Windows, where this is safe whatever other threads do.
            unsafe { std::env::set_var(var, launcher.expect("a launcher")) };
        }
        let vm = VmManager::new(&data, Arc::new(Ready), Arc::new(config::SystemClock), PathBuf::from("pill-node.exe"));
        vm.configure(VmSettings { enabled: true, ..VmSettings::default() }).await.unwrap();
        assert!(vm.probe().await.available, "before the node serves");
        // Where the socket goes, something that is no socket and will not go.
        std::fs::create_dir_all(vm.exec_socket().join("taken")).unwrap();
        vm.run().unwrap();
        assert_eq!(vm.report().reason.as_deref(), Some(HARNESS_NOT_SET_UP));
        assert!(!vm.probe().await.available && vm.usable().is_err(), "nor by a look while it is taken");
        std::fs::remove_dir_all(vm.exec_socket()).unwrap();
        assert!(vm.probe().await.available && vm.usable().is_ok());
        assert!(std::fs::symlink_metadata(vm.exec_socket()).is_ok_and(|meta| !meta.is_dir()));
    }

    /// A build that is fetched whole and lost again, time after time (a virus
    /// scanner takes it), is fetched ever more seldom, though no fetch failed.
    #[test]
    fn a_build_lost_after_its_fetch_waits_as_a_failed_fetch_does() {
        const MINUTE: u64 = 60_000;
        let fetch = LayerFetch::default();
        let mut now = 1_000;
        assert!(fetch.may(now) && !fetch.went_wrong());
        fetch.ended(false, 0, now);
        fetch.lost(0, now);
        assert!(fetch.may(now), "one that stays is waited for no more");
        for minutes in [1, 5, 15, 60, 60] {
            fetch.lost(1, now);
            assert!(!fetch.may(now + minutes * MINUTE - 1) && fetch.may(now + minutes * MINUTE), "{minutes}");
            assert!(fetch.went_wrong());
            now += minutes * MINUTE;
            fetch.ended(false, 0, now);
        }
        fetch.anew();
        assert!(fetch.may(now) && !fetch.went_wrong());
        fetch.ended(true, 1, now);
        assert!(!fetch.may(now + MINUTE - 1) && fetch.may(now + MINUTE));
        // A harness turned on while that of another was fetched, which failed:
        // it waits for nothing. The other's next failure is waited out again.
        fetch.anew();
        fetch.ended(true, 1, now);
        assert!(fetch.may(now) && fetch.went_wrong());
        fetch.ended(true, 2, now);
        assert!(!fetch.may(now + 5 * MINUTE - 1) && fetch.may(now + 5 * MINUTE));
    }

    /// Whether threads are given a VM, and which harness may run in one: what the image carries and the engine starts through a launcher,
    /// and nothing else, whatever the machine asked is.
    #[test]
    fn only_a_harness_there_is_for_the_guest_and_a_launcher_starts_is_let_run() {
        let data = std::env::temp_dir().join(format!("pvh-{}", &uuid::Uuid::new_v4().simple().to_string()[..10]));
        // Every launcher there is, in place: what the image carries decides.
        let all = |_: &Path, carried: &[String]| exec::LAUNCHED.iter().map(|(_, name)| *name).filter(|name| carried.iter().any(|c| c == name)).collect::<Vec<_>>();
        let none = |_: &Path, _: &[String]| Vec::new();
        let held_off = |data: &Path, routed: &dyn Fn(&Path, &[String]) -> Vec<&'static str>| super::held_off(data, &image::carried(data), routed);
        let refused_harness = |data: &Path, harness: &str, routed: &dyn Fn(&Path, &[String]) -> Vec<&'static str>| super::refused_harness(data, &image::carried(data), harness, routed);
        assert_eq!(held_off(&data, &all).as_deref(), Some(image::NOT_INSTALLED));
        install_an_image(&data, &[]);
        assert_eq!(held_off(&data, &all).as_deref(), Some(NO_GUEST_HARNESS));
        install_an_image(&data, &["cursor", "/bin/claude", "Claude"]);
        assert_eq!(held_off(&data, &all).as_deref(), Some(NO_GUEST_HARNESS), "none of these is one a launcher is made for");
        install_an_image(&data, &["claude"]);
        assert_eq!(held_off(&data, &all), None);
        assert_eq!(held_off(&data, &none).as_deref(), Some(HARNESS_NOT_SET_UP), "carried, and started without a launcher");
        assert_eq!(refused_harness(&data, "claude-code", &none).as_deref(), Some(HARNESS_NOT_SET_UP));
        for (harness, runs) in [("claude-code", true), ("claude", true), ("codex", false), ("codex-security", false), ("opencode", false), ("pi", false), ("antigravity", false), ("muse", false), ("cursor", false), ("acp.gemini", false), ("", false)] {
            assert_eq!(refused_harness(&data, harness, &all).is_none(), runs, "{harness}");
            assert!(refused_harness(&data, harness, &none).is_some(), "{harness}");
        }
        // All there are, in the image: every harness Pill has a driver for runs, but
        // on Windows those it does not ship; and no agent of the ACP registry.
        {
            let programs: Vec<&str> = exec::LAUNCHED.iter().map(|(_, name)| *name).chain(["cursor-agent", "kimi"]).collect();
            install_an_image(&data, &programs);
            for harness in crate::harness_install::SHIPPED {
                assert_eq!(refused_harness(&data, harness, &all), None, "{harness}");
            }
            for harness in ["cursor", "devin", "fx", "grok", "hermes"] {
                assert_eq!(refused_harness(&data, harness, &all).is_some(), cfg!(windows), "{harness}");
            }
            for harness in ["mock", "kimi", "acp.kimi", "acp.gemini", "registry:some-agent", ""] {
                assert!(refused_harness(&data, harness, &all).is_some(), "{harness} would have run outside its VM");
            }
            // Antigravity may be asked for either of its programs: with one of
            // them there it does not run.
            for one in ["agy_acp_server", "antigravity"] {
                install_an_image(&data, &[one]);
                assert!(refused_harness(&data, "antigravity", &all).is_some(), "with {one} alone");
            }
        }
        let _ = std::fs::remove_dir_all(&data);
    }

    /// A build is wanted only of a harness the member has: none until the node
    /// was told which those are.
    #[tokio::test]
    async fn only_the_members_harnesses_are_fetched() {
        #[cfg(unix)]
        let driver = mock::MockDriver::new();
        #[cfg(windows)]
        let driver = Ready;
        let data = std::env::temp_dir().join(format!("pvh-{}", &uuid::Uuid::new_v4().simple().to_string()[..10]));
        install_an_image(&data, &[]);
        let vm = VmManager::new(&data, Arc::new(driver), Arc::new(config::SystemClock), PathBuf::from("pill-node"));
        let image = image::find_for(&data, false).unwrap();
        let wanted = || vm.wanted(&image).into_iter().map(|pin| pin.harness).collect::<std::collections::BTreeSet<_>>().into_iter().collect::<Vec<_>>();
        assert!(wanted().is_empty());
        vm.offer(&["Claude Code".to_owned(), "opencode".to_owned(), "cursor".to_owned()]).await;
        assert_eq!(wanted(), if cfg!(windows) { vec!["claude-code", "opencode"] } else { vec!["claude-code", "cursor", "opencode"] });
        vm.offer(&[]).await;
        assert!(wanted().is_empty());
        let _ = std::fs::remove_dir_all(&data);
    }

    /// A new node's manager, which may fetch, and its data folder.
    fn a_new_node(driver: Arc<dyn MicroVmDriver>) -> (PathBuf, Arc<VmManager>) {
        let data = std::env::temp_dir().join(format!("pvh-{}", &uuid::Uuid::new_v4().simple().to_string()[..10]));
        install_an_image_for(&data, &[], true);
        // No folder for them: a fetch that starts ends there, and asks
        // nothing of the network.
        std::fs::write(layer::root(&data), b"no folder").unwrap();
        let vm = VmManager::new(&data, driver, Arc::new(config::SystemClock), PathBuf::from("pill-node"));
        vm.set_overlay_formatter(None);
        vm.set_auto_fetch(Some(AutoFetch { base: "http://127.0.0.1:9".into(), channel: "stable".into(), pinned: None, node: None }));
        (data, vm)
    }

    /// A new node's manager with no guest image, which may fetch one (from
    /// where nothing answers), and its data folder.
    fn a_node_with_no_image() -> (PathBuf, Arc<VmManager>) {
        #[cfg(unix)]
        let driver = mock::MockDriver::new();
        #[cfg(windows)]
        let driver = Ready;
        let data = std::env::temp_dir().join(format!("pvh-{}", &uuid::Uuid::new_v4().simple().to_string()[..10]));
        std::fs::create_dir_all(&data).unwrap();
        let vm = VmManager::new(&data, Arc::new(driver), Arc::new(config::SystemClock), PathBuf::from("pill-node"));
        vm.set_overlay_formatter(None);
        vm.set_auto_fetch(Some(AutoFetch { base: "http://127.0.0.1:9".into(), channel: "stable".into(), pinned: None, node: None }));
        (data, vm)
    }

    /// A node just installed, Isolated VMs on as they are by default: its first
    /// look has the guest image fetched, on Windows as elsewhere, and says so.
    #[tokio::test]
    async fn a_missing_guest_image_is_fetched_on_every_system() {
        let (data, vm) = a_node_with_no_image();
        assert!(vm.settings().enabled);
        let probe = vm.probe().await;
        assert_eq!((probe.available, probe.reason.as_deref()), (false, Some(DOWNLOADING_IMAGE)));
        assert_eq!(vm.report().reason.as_deref(), Some(DOWNLOADING_IMAGE), "the hub is told");
        assert!(vm.usable().is_err());
        // Nothing answers: it failed, which only a fetch that ran does.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while vm.report().reason.as_deref() != Some(IMAGE_NOT_DOWNLOADED) {
            assert!(std::time::Instant::now() < deadline, "{:?}", vm.report());
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        assert_eq!(vm.fetcher.failures.load(Ordering::SeqCst), 1);
        let _ = std::fs::remove_dir_all(&data);
    }

    /// Turned off before the guest image was there: the machine is still one
    /// that can run a VM, or its member could never turn them on again. Nothing
    /// is fetched, nothing listens and no thread is given one; turned on, the
    /// image is fetched. A node that fetches none says that there is none.
    #[tokio::test]
    async fn vms_turned_off_with_no_guest_image_can_be_turned_on_again() {
        let (data, vm) = a_node_with_no_image();
        let on = vm.settings();
        let off = VmSettings { enabled: false, ..on };
        vm.configure(off).await.unwrap();
        assert_eq!(vm.probe().await.reason, None);
        vm.run().unwrap();
        assert!(vm.probe().await.available && vm.report().available);
        assert!(!vm.fetching_image() && vm.fetcher.failures.load(Ordering::SeqCst) == 0, "off: nothing is fetched");
        assert!(!vm.serving.load(Ordering::SeqCst), "nothing listens");
        assert!(vm.usable().unwrap_err().contains("is off"));
        assert!(vm.refuses_harness("claude-code").is_some());
        // On, whatever the look before said: none is given one with no image.
        vm.configure(on).await.unwrap();
        assert!([DOWNLOADING_IMAGE, IMAGE_NOT_DOWNLOADED].contains(&vm.report().reason.as_deref().unwrap_or_default()), "{:?}", vm.report());
        assert!(!vm.report().available && vm.usable().is_err());
        // One that never fetches: turned on, it would have none either.
        vm.set_auto_fetch(None);
        vm.configure(off).await.unwrap();
        assert_eq!(vm.probe().await.reason.as_deref(), Some(image::NOT_INSTALLED));
        let _ = std::fs::remove_dir_all(&data);
    }

    /// Whether a fetch of the harnesses runs, or ran and failed.
    fn fetched(vm: &VmManager) -> bool {
        vm.layers_say().is_some()
    }

    /// A new node, started with no settings: the first it is sent have Isolated
    /// VMs on, and what it lacks of the member's harnesses is fetched as they are
    /// taken, not at the loop's next look, though nothing listens yet. With them
    /// off, or before the node runs, nothing is looked at for it.
    #[tokio::test]
    async fn a_new_nodes_first_settings_have_its_harnesses_fetched_at_once() {
        let on = VmSettings { enabled: true, ..VmSettings::default() };
        let harnesses = ["claude-code".to_owned()];
        let new_node = || {
            #[cfg(unix)]
            let driver = mock::MockDriver::new();
            #[cfg(windows)]
            let driver = Ready;
            a_new_node(Arc::new(driver))
        };

        // As `main` starts a node, and as it then takes its settings.
        let (data, vm) = new_node();
        vm.probe().await;
        vm.run().unwrap();
        vm.configure(on).await.unwrap();
        assert!(!fetched(&vm), "which harnesses is not known yet");
        assert!(!vm.serving.load(Ordering::SeqCst), "nothing listens before there is one");
        vm.offer(&harnesses).await;
        assert!(fetched(&vm), "not before the next look");
        assert!([DOWNLOADING_AGENTS, AGENTS_NOT_DOWNLOADED].contains(&vm.report().reason.as_deref().unwrap_or_default()), "and the hub is told: {:?}", vm.report());
        let _ = std::fs::remove_dir_all(&data);

        // Off: not until they are turned on.
        let (data, vm) = new_node();
        vm.probe().await;
        vm.run().unwrap();
        vm.configure(VmSettings { enabled: false, ..on }).await.unwrap();
        vm.offer(&harnesses).await;
        assert!(!fetched(&vm), "with Isolated VMs off");
        vm.configure(on).await.unwrap();
        assert!(fetched(&vm), "turned on");
        let _ = std::fs::remove_dir_all(&data);

        // Started again with them on: the start's own look, one alone.
        let (data, vm) = new_node();
        vm.configure(on).await.unwrap();
        vm.offer(&harnesses).await;
        assert!(!fetched(&vm), "before the node runs");
        vm.probe().await;
        assert!(fetched(&vm), "the start's look");
        let _ = std::fs::remove_dir_all(&data);
    }

    /// A driver whose look waits while `held` is, and says that it was asked.
    #[derive(Clone, Default)]
    struct HeldLook {
        held: Arc<tokio::sync::Mutex<()>>,
        asked: Arc<tokio::sync::Notify>,
    }

    #[async_trait::async_trait]
    impl MicroVmDriver for HeldLook {
        fn kind(&self) -> VmDriverKind {
            VmDriverKind::Mock
        }
        async fn probe(&self) -> Probe {
            if self.held.try_lock().is_err() {
                self.asked.notify_one();
                let _let_go = self.held.lock().await;
            }
            Probe::yes(self.kind())
        }
        fn can_save(&self) -> bool {
            false
        }
        async fn boot(&self, _: &BootSpec) -> anyhow::Result<Box<dyn Running>> {
            anyhow::bail!("nothing boots here")
        }
    }

    /// The line to the hub ends as a new node looks for the harnesses it was
    /// just sent: they are fetched as that look ends. The hub sends the same
    /// again on its next line, which has nothing new to look for.
    #[tokio::test]
    async fn harnesses_offered_are_fetched_though_the_order_is_cut_short() {
        const SOON: std::time::Duration = std::time::Duration::from_secs(10);
        let harnesses = ["claude-code".to_owned()];
        let driver = HeldLook::default();
        let (data, vm) = a_new_node(Arc::new(driver.clone()));
        vm.probe().await;
        vm.run().unwrap();
        vm.configure(VmSettings { enabled: true, ..VmSettings::default() }).await.unwrap();

        let held = driver.held.lock().await;
        let (manager, sent) = (vm.clone(), harnesses.clone());
        let order = tokio::spawn(async move { manager.offer(&sent).await });
        tokio::time::timeout(SOON, driver.asked.notified()).await.expect("looked for");
        order.abort();
        assert!(order.await.unwrap_err().is_cancelled());
        tokio::time::timeout(SOON, vm.offer(&harnesses)).await.expect("the same again");
        assert!(!fetched(&vm), "the look is still held");
        drop(held);
        // The look under way has the gate: past it, that look has ended.
        drop(tokio::time::timeout(SOON, vm.probe_gate.lock()).await.expect("the look ends"));
        assert!(fetched(&vm), "not before the next look");
        let _ = std::fs::remove_dir_all(&data);
    }

    /// What is fetched beside an image is what it does not carry itself, and is
    /// a harness for the guest like one of its own once it is there.
    #[test]
    fn a_harness_fetched_beside_the_image_counts_as_one_it_carries() {
        let data = std::env::temp_dir().join(format!("pvh-{}", &uuid::Uuid::new_v4().simple().to_string()[..10]));
        let all = |_: &Path, carried: &[String]| exec::LAUNCHED.iter().map(|(_, name)| *name).filter(|name| carried.iter().any(|c| c == name)).collect::<Vec<_>>();
        let programs = |harnesses: &[&str]| {
            install_an_image(&data, harnesses);
            beside(&image::find_for(&data, false).unwrap()).into_iter().map(|pin| pin.program).collect::<Vec<_>>()
        };
        let pinned: Vec<String> = layer::pinned().iter().map(|pin| pin.program.clone()).collect();
        assert_eq!(programs(&["claude"]), pinned.iter().filter(|name| *name != "claude").cloned().collect::<Vec<_>>());
        assert_eq!(programs(&[]), pinned);
        assert_eq!(held_off(&data, &[], &all).as_deref(), Some(NO_GUEST_HARNESS));
        let fetched = ["codex".to_owned()];
        assert_eq!(held_off(&data, &fetched, &all), None);
        assert_eq!(refused_harness(&data, &fetched, "codex", &all), None);
        assert!(refused_harness(&data, &fetched, "claude-code", &all).is_some(), "the other is still not there");
        let _ = std::fs::remove_dir_all(&data);
    }

    /// As on Windows, so elsewhere: a thread is given a VM, and a harness let run
    /// in it, only once there is a harness for the guest and a launcher that
    /// starts it; the hub is told so, and nothing listens before.
    #[cfg(unix)]
    #[tokio::test]
    async fn no_thread_is_given_a_vm_before_a_harness_can_run_in_it() {
        let data = std::env::temp_dir().join(format!("pvh-{}", &uuid::Uuid::new_v4().simple().to_string()[..10]));
        let folder = data.join("threads").join("thr_a");
        std::fs::create_dir_all(&folder).unwrap();
        let vm = VmManager::new(&data, Arc::new(mock::MockDriver::new()), Arc::new(config::SystemClock), PathBuf::from("pill-node"));
        vm.set_overlay_formatter(None);
        let isolation = Isolation { key: "thr_a".into(), compartment: None, label: String::new(), network: None };
        assert_eq!(vm.probe().await.reason.as_deref(), Some(image::NOT_INSTALLED));
        vm.run().unwrap();
        let listens = || std::fs::symlink_metadata(vm.exec_socket()).is_ok();
        assert!(!listens());
        // An image with none in it, as every image is today, and no fetch.
        install_an_image_for(&data, &[], true);
        assert_eq!(vm.probe().await.reason.as_deref(), Some(NO_GUEST_HARNESS));
        assert!(vm.assign(&isolation, &folder).unwrap_err().contains(NO_GUEST_HARNESS));
        for harness in ["claude-code", "codex", "opencode", "pi", "antigravity", "muse", "cursor", ""] {
            assert!(vm.refuses_harness(harness).is_some(), "{harness} would have run on the machine");
        }
        // One it carries, with no launcher.
        install_an_image_for(&data, &["claude"], true);
        assert_eq!(vm.probe().await.reason.as_deref(), Some(HARNESS_NOT_SET_UP));
        assert_eq!(vm.refuses_harness("claude-code").as_deref(), Some(HARNESS_NOT_SET_UP));
        assert!(!listens());
        exec::write_launchers(&exec::launchers_of(&data), Path::new("pill-node")).unwrap();
        assert!(vm.probe().await.available && listens());
        assert_eq!((vm.usable(), vm.refuses_harness("claude-code")), (Ok(()), None));
        assert!(vm.refuses_harness("codex").is_some(), "there is none for the guest");
        assert!(vm.refuses_harness("opencode").is_some());
        vm.assign(&isolation, &folder).unwrap();
        // The check's own manager runs one where threads are given none.
        std::fs::remove_dir_all(exec::launchers_of(&data)).unwrap();
        assert!(vm.usable().is_err());
        vm.set_for_check();
        assert!(vm.usable().is_ok());
        let _ = std::fs::remove_dir_all(&data);
    }

    /// Isolated VMs off as the node starts: what is fetched beside the image is
    /// not looked at, and the machine is still one its member can turn them on
    /// for.
    #[cfg(unix)]
    #[tokio::test]
    async fn vms_turned_off_can_be_turned_on_after_a_restart() {
        let data = std::env::temp_dir().join(format!("pvh-{}", &uuid::Uuid::new_v4().simple().to_string()[..10]));
        std::fs::create_dir_all(&data).unwrap();
        install_an_image_for(&data, &[], true);
        exec::write_launchers(&exec::launchers_of(&data), Path::new("pill-node")).unwrap();
        let manager = || VmManager::new(&data, Arc::new(mock::MockDriver::new()), Arc::new(config::SystemClock), PathBuf::from("pill-node"));
        manager().configure(VmSettings { enabled: true, ..VmSettings::default() }).await.unwrap();
        manager().configure(VmSettings { enabled: false, ..VmSettings::default() }).await.unwrap();
        let vm = manager();
        vm.set_overlay_formatter(None);
        assert!(vm.probe().await.available, "or its member could never turn them on");
        assert!(vm.usable().is_err() && vm.refuses_harness("claude-code").is_some());
        vm.configure(VmSettings { enabled: true, ..VmSettings::default() }).await.unwrap();
        assert!(!vm.report().available && vm.usable().is_err(), "on, with none fetched: said as it is");
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn what_a_screen_is_told_names_no_program_path_or_command() {
        let data = std::env::temp_dir().join("pill-no-such-folder");
        let refused = refused_harness(&data, &[], "pi", &|_, _| Vec::new()).unwrap();
        for said in [NO_GUEST_HARNESS, HARNESS_NOT_SET_UP, DOWNLOADING_AGENTS, AGENTS_NOT_DOWNLOADED, LEADS_ELSEWHERE, VM_GONE, VM_DISK_AWAY, VM_KEPT_ELSEWHERE, EARLIER_VM_RUNS, EARLIER_VM_AWAY, &refused] {
            for raw in ["/", "\\", "`", "krun", "pill-node", "pill-vm", "SHELL", "harness", "claude"] {
                assert!(!said.contains(raw), "{said} names {raw}");
            }
        }
    }
}

/// What of the machine is never shared into a VM, on every system.
#[cfg(test)]
mod share_tests {
    use super::*;

    fn share_refused_beside(folder: &Path, data: &Path, key: &str, homes: &[PathBuf]) -> Option<String> {
        share_checked_beside(folder, data, key, homes).err()
    }

    /// A home folder, pill's data in it, and a project beside it.
    struct World {
        at: PathBuf,
        home: PathBuf,
        data: PathBuf,
        project: PathBuf,
    }

    impl World {
        fn new() -> Self {
            let at = std::env::temp_dir().join(format!("Pill-Share-{}", uuid::Uuid::new_v4().simple()));
            let home = at.join("Users").join("Ada");
            let (data, project) = (home.join(".pill"), at.join("Work").join("project"));
            for dir in [&data.join("threads").join("thr_a"), &data.join("threads").join("thr_b"), &data.join("vm"), &project, &home.join("code")] {
                std::fs::create_dir_all(dir).unwrap();
            }
            Self { at, home, data, project }
        }
        fn refused(&self, folder: &Path) -> Option<String> {
            share_refused_beside(folder, &self.data, "thr_a", std::slice::from_ref(&self.home))
        }
    }

    impl Drop for World {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.at);
        }
    }

    #[test]
    fn a_home_its_parents_the_whole_machine_and_pills_data_are_refused_and_a_project_is_not() {
        let w = World::new();
        let root = w.at.ancestors().last().unwrap();
        for (folder, why) in [
            (root, "the whole machine"),
            (&w.home, "the home folder"),
            (w.home.parent().unwrap(), "holds the home folder"),
            (&w.data, "holds pill's own data"),
            (&w.data.join("vm"), "part of pill's own data"),
            (&image::meta_dir(&w.data), "part of pill's own data"),
            (&image::meta_path(&w.data, "vm-1"), "part of pill's own data"),
            (&w.data.join("threads"), "part of pill's own data"),
            (&w.data.join("threads").join("thr_b"), "part of pill's own data"),
        ] {
            let said = w.refused(folder).unwrap_or_else(|| panic!("{} was let through", folder.display()));
            assert!(said.contains(why), "{}: {said}", folder.display());
        }
        for folder in [&w.project, &w.home.join("code"), &w.data.join("threads").join("thr_a")] {
            assert_eq!(w.refused(folder), None, "{}", folder.display());
        }
        assert!(w.refused(Path::new("project")).unwrap().contains("not a full path"));
    }

    /// A link the system will not follow to its end is no way past the check.
    #[cfg(unix)]
    #[test]
    fn a_folder_that_cannot_be_followed_to_its_end_is_refused() {
        let w = World::new();
        let round = w.at.join("Work").join("round");
        std::os::unix::fs::symlink(&round, &round).unwrap();
        assert!(w.refused(&round).unwrap().contains("could not be checked"));
        assert!(share_refused_beside(&w.project, &w.data, "thr_a", std::slice::from_ref(&round)).is_some(), "nor one held against such a home");
    }

    /// A link to a folder, as whoever holds the folder it is in may make one:
    /// a junction on Windows, which needs no privilege.
    fn link(target: &Path, at: &Path) {
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, at).unwrap();
        #[cfg(windows)]
        {
            let made = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(at).arg(target).output().unwrap();
            assert!(made.status.success(), "{made:?}");
        }
    }

    fn manager(w: &World) -> Arc<VmManager> {
        VmManager::new(&w.data, Arc::new(NoDriver), Arc::new(config::SystemClock), "pill-node".into())
    }

    fn vm_of(w: &World, folder: &Path, resolved: Option<PathBuf>) -> Vm {
        let dir = w.data.join("vm").join("instances").join("vm-1");
        std::fs::create_dir_all(&dir).unwrap();
        let meta = Meta { id: "vm-1".into(), key: "thr_a".into(), compartment: None, label: String::new(), folder: folder.to_owned(), resolved, started_at: 0, driver: None, network: None, booted_network: None, booted_harnesses: false, booted_muse_policy: false, booted_image: None };
        VmManager::vm(meta, dir, 0)
    }

    /// The folder shared is the one checked as the VM was given it, on every
    /// system: one put elsewhere since (a guest that holds the folder around
    /// it swaps it for a link) is not shared, however fit the place it leads
    /// to would be by itself.
    #[test]
    fn a_folder_that_leads_elsewhere_since_it_was_given_is_not_shared() {
        let w = World::new();
        let (inner, other) = (w.project.join("inner"), w.at.join("Work").join("other"));
        std::fs::create_dir_all(&inner).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        // (This process's own home is not `w`'s: only what is asked matters.)
        let manager = manager(&w);
        let given = share_checked(&inner, &w.data, "thr_a").unwrap();
        let vm = vm_of(&w, &inner, Some(given.clone()));
        assert_eq!(manager.shared_folder(&vm), Ok(Some(given.clone())), "as it was given");
        std::fs::rename(&inner, w.project.join("aside")).unwrap();
        assert_eq!(manager.shared_folder(&vm), Ok(None), "not there: nothing in its place");
        link(&other, &inner);
        let refused = manager.shared_folder(&vm).unwrap_err();
        assert!(refused == LEADS_ELSEWHERE || refused.contains("could not be checked"), "{refused}");
        // Put back as it was, it is shared again.
        #[cfg(unix)]
        std::fs::remove_file(&inner).unwrap();
        #[cfg(windows)]
        std::fs::remove_dir(&inner).unwrap();
        std::fs::rename(w.project.join("aside"), &inner).unwrap();
        assert_eq!(manager.shared_folder(&vm), Ok(Some(given)));
    }

    /// A folder made only after its VM, and a VM from before the place was
    /// kept: where it leads the first time it is shared is its place from
    /// then, a restart of the node included.
    #[test]
    fn a_folders_place_is_kept_from_the_first_time_it_is_shared() {
        let w = World::new();
        let late = w.project.join("late");
        let manager = manager(&w);
        let vm = vm_of(&w, &late, None);
        assert_eq!(manager.shared_folder(&vm), Ok(None));
        std::fs::create_dir_all(&late).unwrap();
        let place = paths::resolved(&late);
        assert_eq!(manager.shared_folder(&vm), Ok(Some(place.clone())));
        let kept: Meta = serde_json::from_slice(&image::read_meta(&w.data, "vm-1").unwrap()).unwrap();
        assert!(!vm.dir.join("vm.json").exists(), "nothing of it where its VMM may write");
        assert_eq!(kept.resolved, Some(place));
        let old: Meta = serde_json::from_str(r#"{"id":"vm-1","key":"thr_a","folder":"/x","started_at":0}"#).unwrap();
        assert_eq!(old.resolved, None, "a VM from before this was kept still loads");
    }

    /// The thread's own folder of skills is shared from where pill put it
    /// alone: with a link anywhere on the way there, nothing is shared and
    /// nothing is made where the link leads.
    #[test]
    fn skills_are_never_shared_from_behind_a_link() {
        let name = crate::harness_tools::HUB_SKILLS_OWN;
        let w = World::new();
        let share = |key: &str| skills_share(&w.project, &w.data, key, "work1".into());
        let own = share("thr_a").expect("its own, made as it is asked for");
        assert_eq!(own.path, paths::resolved(&w.data).join("threads").join("thr_a").join(name));
        assert!(own.read_only);
        let elsewhere = w.at.join("Work").join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        // The folder itself, then the thread's, then every thread's.
        link(&elsewhere, &w.data.join("threads").join("thr_b").join(name));
        assert_eq!(share("thr_b"), None);
        link(&elsewhere, &w.data.join("threads").join("thr_c"));
        assert_eq!(share("thr_c"), None);
        std::fs::rename(w.data.join("threads"), w.at.join("moved")).unwrap();
        link(&elsewhere, &w.data.join("threads"));
        assert_eq!(share("thr_a"), None);
        assert_eq!(std::fs::read_dir(&elsewhere).unwrap().count(), 0, "something was made behind a link");
    }

    /// The guest is told which of its shares are read only, beside what it
    /// was always told of each; and nothing more when none is.
    #[test]
    fn a_vms_command_line_names_its_read_only_shares() {
        let w = World::new();
        install_an_image(&w.data, &[]);
        let manager = manager(&w);
        let args = |folder: &Path| {
            let spec = manager.spec(&vm_of(&w, folder, None)).unwrap();
            let mounts: Vec<String> = spec.shares.iter().map(|s| format!("{}:{}", s.tag, hex(&paths::host_to_guest_path(&s.path).unwrap()))).collect();
            let given: Vec<String> = spec.cmdline.split_whitespace().filter(|arg| arg.starts_with("pill.shares")).map(str::to_owned).collect();
            assert_eq!(given[0], format!("pill.shares={}", mounts.join(",")), "as every image reads it");
            (spec.shares.iter().map(|s| (s.tag.clone(), s.read_only)).collect::<Vec<_>>(), given[1..].to_vec())
        };
        // A shared folder: the VM is given the thread's skills beside it.
        let (shares, read_only) = args(&w.project);
        assert_eq!(shares, [("work0".to_owned(), false), ("work1".to_owned(), false), ("work2".to_owned(), true)]);
        assert_eq!(read_only, ["pill.shares.ro=work2"]);
        // The thread's own folder: nothing read only.
        let (shares, read_only) = args(&w.data.join("threads").join("thr_a"));
        assert_eq!(shares, [("work0".to_owned(), false), ("work1".to_owned(), false)]);
        assert!(read_only.is_empty(), "{read_only:?}");
        // But the check's VM, in its own folder: what it may only read is beside it.
        std::fs::create_dir_all(check::read_only_folder(&w.data)).unwrap();
        let vm = vm_of(&w, &w.data.join("threads").join(check::KEY), None);
        vm.meta.write().unwrap().key = check::KEY.into();
        let read_only = || manager.spec(&vm).unwrap().shares.into_iter().filter(|share| share.read_only).map(|share| (share.tag, share.path)).collect::<Vec<_>>();
        assert!(read_only().is_empty(), "a thread of that name is as any other");
        manager.set_for_check();
        assert_eq!(read_only(), [("work2".to_owned(), check::read_only_folder(&paths::resolved(&w.data)))]);
        // More than one, in order.
        let share = |tag: &str, read_only| Share { tag: tag.into(), path: w.project.clone(), read_only };
        assert_eq!(read_only_arg(&[share("work0", false), share("work1", true), share(layer::TAG, true)]), " pill.shares.ro=work1,harness");
    }

    /// The image's own `init`, its part that mounts the shares, run by
    /// `/bin/sh` on a command line, with `mount` and `mkdir` only written down.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_guests_init_mounts_the_read_only_shares_read_only_and_no_other() {
        let init = include_str!("../../vm/image/init");
        let part = &init[init.find("\nunhex() {").expect("init's shares")..init.find("\n# The network,").expect("what follows them")];
        assert_eq!(part.matches("/mnt/root/proc/cmdline").count(), 2);
        let w = World::new();
        let cmdline = w.at.join("cmdline");
        let script = format!("set -u\nmkdir() {{ :; }}\nmount() {{ (IFS=' '; echo \"$*\"); }}\n{}", part.replace("/mnt/root/proc/cmdline", "\"$CMDLINE\""));
        let mounts = |args: &str| {
            std::fs::write(&cmdline, format!("console=hvc0 root=/dev/vda ro {args} pill.net=1\n")).unwrap();
            let out = std::process::Command::new("/bin/sh").args(["-c", &script]).env("CMDLINE", &cmdline).output().unwrap();
            assert!(out.status.success() && out.stderr.is_empty(), "{args}: {out:?}");
            String::from_utf8(out.stdout).unwrap().lines().map(str::to_owned).collect::<Vec<_>>()
        };
        let shares = format!("pill.shares=work:{},work0:{},harness:{}", hex("/a b"), hex("/c"), hex("/opt/h"));
        let (rw, ro) = ("-t virtiofs", "-t virtiofs -o ro");
        let want = |work: &str, work0: &str, harness: &str| vec![format!("{work} work /mnt/root/a b"), format!("{work0} work0 /mnt/root/c"), format!("{harness} harness /mnt/root/opt/h")];
        for (args, wanted) in [
            // None named: as before there was such an argument.
            (shares.clone(), want(rw, rw, rw)),
            (format!("{shares} pill.shares.ro="), want(rw, rw, rw)),
            (format!("{shares} pill.shares.ro=harness"), want(rw, rw, ro)),
            (format!("{shares} pill.shares.ro=work0,harness"), want(rw, ro, ro)),
            // Wherever it is, and however many there are.
            (format!("pill.shares.ro=harness {shares}"), want(rw, rw, ro)),
            (format!("pill.shares.ro=harness {shares} pill.shares.ro=work"), want(ro, rw, ro)),
            // A whole tag alone, not one that starts or ends another.
            (format!("{shares} pill.shares.ro=work"), want(ro, rw, rw)),
            (format!("{shares} pill.shares.ro=work0"), want(rw, ro, rw)),
            (format!("{shares} pill.shares.ro=ork,arness,work00"), want(rw, rw, rw)),
            // One share at two places: at both.
            (format!("pill.shares=work:{},work:{} pill.shares.ro=work", hex("/a"), hex("/b")), vec![format!("{ro} work /mnt/root/a"), format!("{ro} work /mnt/root/b")]),
            // Read-only shares named, and none given.
            ("pill.shares.ro=work".to_owned(), vec![]),
        ] {
            assert_eq!(mounts(&args), wanted, "{args}");
        }
    }

    /// A thread that runs in an Isolated VM is kept so by itself: not by the
    /// VM it has, nor by this process.
    #[test]
    fn a_thread_kept_in_an_isolated_vm_runs_nothing_without_one_until_it_is_let_out() {
        let w = World::new();
        let node = manager(&w);
        let key = "thr_01JD0000000000000000000001";
        assert!(!node.is_kept_in(key));
        assert_eq!(node.run_env(key, "claude-code"), Ok(None), "a thread that is not isolated");
        assert!(!node.keep_in(key).unwrap(), "what it ran before is still to be ended");
        assert!(!node.keep_in(key).unwrap(), "and is until that is said");
        node.settle_in(key).unwrap();
        assert!(node.keep_in(key).unwrap());
        for node in [&node, &manager(&w)] {
            assert!(node.is_kept_in(key));
            for harness in ["claude-code", "codex", "opencode", "antigravity"] {
                assert_eq!(node.run_env(key, harness), Err(VM_GONE.to_owned()), "{harness}");
            }
            assert_eq!(node.run_env("thr_01JD0000000000000000000002", "codex"), Ok(None), "another thread");
        }
        node.let_out(key).unwrap();
        node.let_out(key).unwrap();
        assert_eq!(node.run_env(key, "claude-code"), Ok(None));
        // No name but a thread's id is ever a file.
        for odd in ["", "..", "a/b", r"a\b", "c:x", "nul."] {
            assert!(node.keep_in(odd).is_err(), "{odd:?}");
            assert!(!node.is_kept_in(odd));
            node.let_out(odd).unwrap();
        }
    }

    /// A thread is settled in its VM only with that VM there, and once all it
    /// ran before is known to be ended.
    #[test]
    fn a_thread_is_settled_in_a_vm_only_where_it_has_one_and_ran_nothing_else() {
        let w = World::new();
        let (settled, moving, gone) = ("thr_01JD0000000000000000000001", "thr_01JD0000000000000000000002", "thr_01JD0000000000000000000003");
        left(&w, "vm-a", settled, 1);
        left(&w, "vm-b", moving, 1);
        kept_in(&w, gone);
        let node = manager(&w);
        // Its move into the VM failed part-way, with this node up: one that starts
        // settles every thread whose VM it finds, for nothing of it runs then.
        assert!(node.is_settled_in_vm(moving));
        std::fs::write(w.data.join("vm").join(KEPT_IN).join(moving), b"").unwrap();
        assert!([settled, moving, gone].iter().all(|key| node.is_kept_in(key)));
        assert!(node.id_for(moving).is_some() && node.id_for(gone).is_none());
        assert_eq!([settled, moving, gone, "thr_other"].map(|key| node.is_settled_in_vm(key)), [true, false, false, false]);
        node.settle_in(moving).unwrap();
        assert!(node.is_settled_in_vm(moving));
    }

    /// The threads kept in a VM are told at once from the node's folder as each
    /// is: none where none ever was, and an error, never none, where that does
    /// not read.
    #[test]
    fn the_threads_kept_in_vms_are_told_at_once_or_not_at_all() {
        let w = World::new();
        assert_eq!(isolated_keys_at(&w.data).unwrap(), HashSet::new(), "none was ever kept");
        assert_eq!(isolated_keys_at(&w.data.join("not-there")).unwrap(), HashSet::new());
        let node = manager(&w);
        let keys = ["thr_01JD0000000000000000000001", "thr_01JD0000000000000000000002"];
        for key in keys {
            node.keep_in(key).unwrap();
        }
        assert_eq!(isolated_keys_at(&w.data).unwrap(), HashSet::from(keys.map(str::to_owned)));
        node.let_out(keys[0]).unwrap();
        assert_eq!(isolated_keys_at(&w.data).unwrap(), HashSet::from([keys[1].to_owned()]));
        let kept = w.data.join("vm").join(KEPT_IN);
        // A link that leads nowhere keeps its thread in all the same.
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("nowhere", kept.join(keys[0])).unwrap();
            assert!(node.is_kept_in(keys[0]) && isolated_keys_at(&w.data).unwrap().contains(keys[0]));
        }
        std::fs::remove_dir_all(&kept).unwrap();
        std::fs::write(&kept, "").unwrap();
        assert!(isolated_keys_at(&w.data).is_err(), "what does not read was taken for none");
    }

    /// A stopped VM's folder that will not go whole is no VM's all the same,
    /// and goes later.
    #[test]
    fn a_stopped_vms_folder_left_behind_belongs_to_no_vm_and_goes_later() {
        let w = World::new();
        let left = image::instances_dir(&w.data).join("vm-9");
        std::fs::create_dir_all(left.join("tmp")).unwrap();
        std::fs::write(left.join("vm.json"), b"{}").unwrap();
        let manager = manager(&w);
        // (Read as it started, and nothing to say what it was: gone then.)
        assert!(!left.exists());
        std::fs::create_dir_all(left.join("tmp")).unwrap();
        manager.unremoved.leave(["vm-9".to_owned(), "vm-gone".to_owned()]);
        manager.remove_leftovers();
        assert!(!left.exists() && manager.unremoved.ids().is_empty());
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            std::fs::create_dir_all(&left).unwrap();
            image::write_meta(&w.data, "vm-9", b"{}").unwrap();
            // As a VMM that has not let go of its disk yet.
            let held = std::fs::OpenOptions::new().write(true).create(true).truncate(false).share_mode(0).open(left.join("overlay.img")).unwrap();
            assert!(image::remove_instance(&w.data, "vm-9").is_err());
            assert!(!image::meta_path(&w.data, "vm-9").exists(), "but it is no VM's any more");
            manager.unremoved.leave(["vm-9".into()]);
            manager.remove_leftovers();
            assert_eq!(manager.unremoved.ids().len(), 1, "asked again later");
            drop(held);
            manager.remove_leftovers();
            assert!(!left.exists() && manager.unremoved.ids().is_empty());
        }
    }

    /// Who asks which VMs' folders are still to go, or which VMs were not read, does not
    /// wait for a folder that is going.
    #[test]
    fn a_folder_that_is_long_to_go_holds_up_nobody_who_asks_after_the_others() {
        let w = World::new();
        let node = manager(&w);
        // The loop after a stop, a thread let out by its turn, and one that was removed: no
        // turn that starts meanwhile waits for that either (`settling`).
        for how in ["left", "let out", "removed"] {
            left(&w, "vm-1", "thr_a", 1);
            let folder = image::instances_dir(&w.data).join("vm-1");
            for n in 0..20_000 {
                std::fs::File::create(folder.join(n.to_string())).unwrap();
            }
            if how != "left" {
                node.unread.lock().unwrap().push("vm-1".into());
            } else {
                node.unremoved.leave(["vm-1".to_owned()]);
            }
            let going = std::thread::spawn({
                let node = node.clone();
                move || match how {
                    "left" => node.remove_leftovers(),
                    "let out" => node.let_out("thr_a").unwrap(),
                    _ => node.removed("thr_a"),
                }
            });
            // What says whose it is goes first, then the rest.
            while image::meta_path(&w.data, "vm-1").exists() {
                std::hint::spin_loop();
            }
            let mut asked = false;
            while !asked && folder.exists() {
                asked = node.settling.try_lock().is_ok() && node.unread.try_lock().is_ok() && node.unremoved.0.try_lock().is_ok() && folder.exists();
            }
            going.join().unwrap();
            assert!(asked, "{how}");
            assert!(!folder.exists() && node.unread.lock().unwrap().is_empty() && node.unremoved.ids().is_empty());
        }
    }

    /// Thread `key`, kept in as a turn keeps it before it is given a VM.
    fn kept_in(w: &World, key: &str) {
        let kept = w.data.join("vm").join(KEPT_IN);
        std::fs::create_dir_all(&kept).unwrap();
        std::fs::write(kept.join(key), b"1").unwrap();
    }

    /// VM `id` of thread `key`, as an earlier run of the node left it.
    fn left(w: &World, id: &str, key: &str, started_at: u64) -> Meta {
        let meta = Meta {
            id: id.into(),
            key: key.into(),
            compartment: None,
            label: "a".into(),
            folder: w.project.clone(),
            resolved: Some(paths::resolved(&w.project)),
            started_at,
            driver: None,
            network: Some(VmNetwork::OFF),
            booted_network: Some(VmNetwork::OFF),
            booted_harnesses: false,
            booted_muse_policy: false,
            booted_image: None,
        };
        std::fs::create_dir_all(image::instances_dir(&w.data).join(id).join("tmp")).unwrap();
        kept_in(w, key);
        image::write_meta(&w.data, id, &serde_json::to_vec(&meta).unwrap()).unwrap();
        meta
    }

    /// What a VMM that means harm writes in the folder of its VM `id`: that it is
    /// thread `key`'s, with another folder of the machine's and every network.
    fn forge(w: &World, id: &str, key: &str) {
        let at = image::instances_dir(&w.data).join(id);
        std::fs::create_dir_all(at.join("tmp")).unwrap();
        let network = VmNetwork { on: true, lan: true, tailnet: true };
        let forged = serde_json::json!({ "id": "vm-b", "key": key, "folder": w.home, "resolved": w.home, "started_at": 9, "network": network, "booted_network": network });
        assert!(serde_json::from_value::<Meta>(forged.clone()).is_ok(), "as a node would write it");
        std::fs::write(at.join("vm.json"), forged.to_string()).unwrap();
    }

    /// A thread kept in with no VM now: its shell, and its sessions, a file of
    /// which is given.
    fn kept_with_no_vm(manager: &VmManager, key: &str) -> PathBuf {
        manager.keep_in(key).unwrap();
        manager.write_shim(key, "vm-before").unwrap();
        let kept = manager.sessions_at(key).unwrap().join(sessions::CODEX);
        std::fs::create_dir_all(&kept).unwrap();
        std::fs::write(kept.join("r.jsonl"), "theirs").unwrap();
        kept.join("r.jsonl")
    }

    /// A VM's confined VMM may write its VM's folder. Whatever it says there of
    /// whose the VM is, what of the machine it is given and which network, the
    /// next node goes by what it kept itself.
    #[test]
    fn what_a_vmm_writes_of_its_vm_is_never_believed() {
        let w = World::new();
        let before = manager(&w);
        let theirs = kept_with_no_vm(&before, "thr_b");
        let shim = std::fs::read(before.shim_at("thr_b").unwrap()).unwrap();
        let kept = left(&w, "vm-a", "thr_a", 1);
        forge(&w, "vm-a", "thr_b");
        let again = manager(&w);
        assert_eq!(*again.by_id("vm-a").unwrap().meta.read().unwrap(), kept);
        assert_eq!((again.id_for("thr_a").as_deref(), again.id_for("thr_b")), (Some("vm-a"), None));
        assert_eq!(std::fs::read(again.shim_at("thr_b").unwrap()).unwrap(), shim);
        assert!(std::fs::read_to_string(again.shim_at("thr_a").unwrap()).unwrap().contains("--vm 'vm-a'"));
        assert_eq!(std::fs::read_to_string(theirs).unwrap(), "theirs");
        assert!(!image::instances_dir(&w.data).join("vm-a").join("tmp").join(sessions::CODEX).exists());
    }

    /// A folder that says whose VM it is, of which the node kept nothing (or
    /// nothing it can read) is no VM's: it gives no thread one, and goes.
    #[test]
    fn a_folder_the_node_kept_nothing_of_is_no_vm_and_goes() {
        let w = World::new();
        let before = manager(&w);
        let theirs = kept_with_no_vm(&before, "thr_victim");
        let shim = std::fs::read(before.shim_at("thr_victim").unwrap()).unwrap();
        let bad: [(&str, Option<&[u8]>); 4] = [("vm-rogue", None), ("vm-cut", Some(b"{\"id\":")), ("vm-nobody", Some(br#"{"id":"vm-nobody","key":"","folder":"/x","started_at":0}"#)), ("vm-path", Some(br#"{"id":"vm-path","key":"../thr_victim","folder":"/x","started_at":0}"#))];
        for (id, kept) in bad {
            forge(&w, id, "thr_victim");
            if let Some(kept) = kept {
                image::write_meta(&w.data, id, kept).unwrap();
            }
        }
        let again = manager(&w);
        assert!(again.vms.lock().unwrap().is_empty() && again.id_for("thr_victim").is_none());
        assert_eq!(std::fs::read(again.shim_at("thr_victim").unwrap()).unwrap(), shim);
        assert_eq!(std::fs::read_to_string(theirs).unwrap(), "theirs");
        for (id, _) in bad {
            assert!(!image::instances_dir(&w.data).join(id).exists() && !image::meta_path(&w.data, id).exists(), "{id}");
        }
        assert!(again.unremoved.ids().is_empty());
    }

    /// What was kept of a VM whose folder is gone goes as the node starts, with
    /// what a write cut short left; what is no VM's stays, in both folders.
    #[test]
    fn what_is_kept_of_vms_with_no_folder_is_swept() {
        let w = World::new();
        left(&w, "vm-a", "thr_a", 1);
        left(&w, "vm-gone", "thr_gone", 1);
        std::fs::remove_dir_all(image::instances_dir(&w.data).join("vm-gone")).unwrap();
        let meta = image::meta_dir(&w.data);
        std::fs::write(meta.join(".vm-a-0123.part"), b"{").unwrap();
        let odd = [meta.join("desktop.ini"), meta.join("vm.a.json"), meta.join("notes"), image::instances_dir(&w.data).join("desktop.ini"), image::instances_dir(&w.data).join("vm.a")];
        for at in &odd {
            std::fs::write(at, b"x").unwrap();
        }
        let again = manager(&w);
        assert_eq!(again.live_keys(), HashSet::from(["thr_a".to_owned()]));
        assert!(image::meta_path(&w.data, "vm-a").exists() && !image::meta_path(&w.data, "vm-gone").exists() && !meta.join(".vm-a-0123.part").exists());
        assert!(odd.iter().all(|at| at.exists()));
    }

    /// A VM removed only in part is forgotten first: its folder, which a VMM just
    /// ended may hold for a while on Windows, gives its thread no VM again.
    #[test]
    fn a_vm_removed_only_in_part_is_no_vm_again() {
        let w = World::new();
        left(&w, "vm-a", "thr_a", 1);
        image::remove_instance(&w.data, "vm-a").unwrap();
        assert!(!image::meta_path(&w.data, "vm-a").exists());
        // Its folder as it would not go.
        forge(&w, "vm-a", "thr_a");
        let again = manager(&w);
        assert_eq!(again.id_for("thr_a"), None);
        assert!(!image::instances_dir(&w.data).join("vm-a").exists());
        // One held open is asked for again.
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            forge(&w, "vm-a", "thr_a");
            let disk = image::instances_dir(&w.data).join("vm-a").join("overlay.img");
            let held = std::fs::OpenOptions::new().write(true).create(true).truncate(false).share_mode(0).open(disk).unwrap();
            let again = manager(&w);
            assert_eq!(again.id_for("thr_a"), None);
            assert_eq!(again.unremoved.ids().len(), 1);
            drop(held);
            again.remove_leftovers();
            assert!(!image::instances_dir(&w.data).join("vm-a").exists() && again.unremoved.ids().is_empty());
        }
    }

    /// Two VMs kept as one thread's (the node ended as the earlier was removed):
    /// the thread has the later one, whichever is found first.
    #[test]
    fn a_thread_has_the_later_of_two_vms_kept_as_its() {
        let w = World::new();
        for (id, started_at) in [("vm-1", 1), ("vm-3", 3), ("vm-2", 2)] {
            left(&w, id, "thr_a", started_at);
        }
        let again = manager(&w);
        assert_eq!(again.vms.lock().unwrap().keys().collect::<Vec<_>>(), ["vm-3"]);
        assert!(std::fs::read_to_string(again.shim_at("thr_a").unwrap()).unwrap().contains("--vm 'vm-3'"));
        // The earlier ones are gone, and are not its again once the last is.
        let there = |id: &str| (image::instances_dir(&w.data).join(id).exists(), image::meta_path(&w.data, id).exists());
        assert_eq!(["vm-1", "vm-2", "vm-3"].map(there), [(false, false), (false, false), (true, true)]);
        assert!(again.unremoved.ids().is_empty());
        image::remove_instance(&w.data, "vm-3").unwrap();
        again.let_out("thr_a").unwrap();
        let after = manager(&w);
        assert!(after.vms.lock().unwrap().is_empty() && !after.is_kept_in("thr_a") && !after.shim_at("thr_a").unwrap().exists());
    }

    /// What a VM is that cannot be read now, for a reason that says nothing of the
    /// VM, costs it nothing but this start. (Here its name is too long for a file's,
    /// and not for a folder's: an error even root is given.)
    #[cfg(unix)]
    #[test]
    fn a_vm_whose_record_cannot_be_read_now_is_left_as_it_is() {
        let w = World::new();
        let id = "v".repeat(253);
        let disk = image::instances_dir(&w.data).join(&id).join("overlay.img");
        std::fs::create_dir_all(disk.parent().unwrap()).unwrap();
        std::fs::write(&disk, b"disk").unwrap();
        left(&w, "vm-a", "thr_a", 1);
        let again = manager(&w);
        assert_eq!(again.live_keys(), HashSet::from(["thr_a".to_owned()]));
        assert!(disk.exists() && again.unremoved.ids().is_empty());
        assert_eq!(*again.unread.lock().unwrap(), [id.as_str()]);
        // Nor does a thread let out take it: it may be another's.
        again.let_out("thr_b").unwrap();
        assert!(disk.exists());
        assert_eq!(*again.unread.lock().unwrap(), [id]);
    }

    /// The harness session `says` in folder `kept` of VM `id`'s.
    fn has(w: &World, id: &str, kept: &str, says: &str) {
        let at = image::instances_dir(&w.data).join(id).join("tmp").join(kept);
        std::fs::create_dir_all(&at).unwrap();
        std::fs::write(at.join("s.jsonl"), says).unwrap();
    }

    /// The shell of thread `key`, which was last given VM `id`.
    fn shell_of(w: &World, key: &str, id: &str) {
        let none = World::new();
        let node = manager(&none);
        node.write_shim(key, id).unwrap();
        let at = w.data.join("vm").join(SHIMS).join(key);
        std::fs::create_dir_all(&at).unwrap();
        std::fs::copy(node.shim_at(key).unwrap(), at.join(SHIM)).unwrap();
    }

    /// A VM that could not be read as the node last started, and whose thread was
    /// given another since, goes, and the thread keeps its harness sessions: each
    /// harness's of the latest VM that has any, the thread's own VM first, and then
    /// what was kept for that.
    #[test]
    fn a_thread_keeps_the_sessions_of_its_earlier_vms() {
        let w = World::new();
        for (id, started_at) in [("vm-2", 2), ("vm-3", 3), ("vm-1", 1)] {
            left(&w, id, "thr_a", started_at);
        }
        for id in ["vm-1", "vm-2", "vm-3"] {
            has(&w, id, sessions::PI, id);
        }
        for id in ["vm-1", "vm-2"] {
            has(&w, id, sessions::CODEX, id);
            has(&w, id, sessions::MUSE.kept, id);
        }
        has(&w, "vm-1", sessions::CLAUDE, "vm-1");
        let store = w.data.join("vm").join(SESSIONS_DIR).join("thr_a").join(sessions::MUSE.kept);
        std::fs::create_dir_all(&store).unwrap();
        std::fs::write(store.join("s.jsonl"), "kept").unwrap();
        // Another's is none of it.
        left(&w, "vm-b", "thr_b", 1);
        has(&w, "vm-b", sessions::CLAUDE, "vm-b");
        let again = manager(&w);
        assert_eq!((again.id_for("thr_a").as_deref(), again.id_for("thr_b").as_deref()), (Some("vm-3"), Some("vm-b")));
        let of = |id: &str, kept: &str| std::fs::read_to_string(image::instances_dir(&w.data).join(id).join("tmp").join(kept).join("s.jsonl")).ok();
        assert_eq!([sessions::PI, sessions::CODEX, sessions::MUSE.kept, sessions::CLAUDE].map(|kept| of("vm-3", kept)), ["vm-3", "vm-2", "kept", "vm-1"].map(|says| Some(says.to_owned())));
        assert_eq!([sessions::CLAUDE, sessions::CODEX].map(|kept| of("vm-b", kept)), [Some("vm-b".to_owned()), None]);
        for id in ["vm-1", "vm-2"] {
            assert!(!image::instances_dir(&w.data).join(id).exists() && !image::meta_path(&w.data, id).exists(), "{id}");
        }
        assert!(again.unremoved.ids().is_empty());
        assert!(!again.sessions_at("thr_a").unwrap().exists(), "what a later VM's sessions replaced is left behind");
    }

    /// What is kept of a thread is later than what an earlier VM of its has, and stays
    /// though its last VM cannot be given it.
    #[test]
    fn an_earlier_vms_sessions_replace_none_that_are_kept() {
        let w = World::new();
        for (id, started_at) in [("vm-1", 1), ("vm-2", 2), ("vm-3", 3)] {
            left(&w, id, "thr_a", started_at);
        }
        for id in ["vm-1", "vm-2"] {
            has(&w, id, sessions::CODEX, id);
            has(&w, id, sessions::PI, id);
        }
        let store = w.data.join("vm").join(SESSIONS_DIR).join("thr_a");
        std::fs::create_dir_all(store.join(sessions::CODEX)).unwrap();
        std::fs::write(store.join(sessions::CODEX).join("s.jsonl"), "kept").unwrap();
        let tmp = image::instances_dir(&w.data).join("vm-3").join("tmp");
        std::fs::remove_dir(&tmp).unwrap();
        let of = |at: &Path| [sessions::CODEX, sessions::PI].map(|kept| std::fs::read_to_string(at.join(kept).join("s.jsonl")).unwrap());
        assert_eq!(manager(&w).id_for("thr_a").as_deref(), Some("vm-3"));
        assert_eq!(of(&store), ["kept", "vm-2"]);
        assert!(["vm-1", "vm-2"].iter().all(|id| !image::instances_dir(&w.data).join(id).exists()));
        // It has them once it can be given them.
        std::fs::create_dir(&tmp).unwrap();
        manager(&w);
        assert_eq!((of(&tmp), store.exists()), (["kept", "vm-2"].map(str::to_owned), false));
    }

    /// A thread let out, or removed, while what its VM is could not be read: the VM
    /// goes then where it can be read by then, and else as the node next starts,
    /// which neither keeps the thread in again nor keeps anything it ran there.
    #[test]
    fn a_vm_not_read_goes_once_its_thread_is_let_out() {
        let there = |w: &World, id: &str| image::instances_dir(&w.data).join(id).exists() || image::meta_path(&w.data, id).exists();
        for readable in [true, false] {
            let w = World::new();
            let node = manager(&w);
            // As if neither had been read as it started.
            for (id, key) in [("vm-a", "thr_a"), ("vm-b", "thr_b")] {
                left(&w, id, key, 1);
                has(&w, id, sessions::CODEX, id);
                if readable {
                    // (Nothing is kept of the other by now: it is not asked about again.)
                    node.unread.lock().unwrap().extend([id.into(), format!("{id}-gone")]);
                }
            }
            node.let_out("thr_a").unwrap();
            assert_eq!((there(&w, "vm-a"), there(&w, "vm-b")), (!readable, true));
            assert_eq!(*node.unread.lock().unwrap(), if readable { vec!["vm-b"] } else { vec![] });
            let again = manager(&w);
            assert_eq!(again.live_keys(), HashSet::from(["thr_b".to_owned()]));
            assert!(!there(&w, "vm-a") && !again.is_kept_in("thr_a") && !again.shim_at("thr_a").unwrap().exists());
            assert!(!again.sessions_at("thr_a").unwrap().exists() && again.unremoved.ids().is_empty());
        }
    }

    /// A thread let out while what a VM is could not be read, and kept in again before it
    /// could: should the VM be its own, it goes, and nothing the thread ran there before
    /// it was let out comes back.
    #[test]
    fn a_vm_not_read_as_its_thread_was_let_out_is_not_its_again() {
        for given in [true, false] {
            let w = World::new();
            let node = manager(&w);
            for (id, key) in [("vm-1", "thr_a"), ("vm-b", "thr_b")] {
                left(&w, id, key, 1);
                has(&w, id, sessions::CODEX, id);
                // As if neither had been read by then.
                node.keep_let_out(id, "thr_a");
            }
            if given {
                left(&w, "vm-2", "thr_a", 2);
                shell_of(&w, "thr_a", "vm-2");
            }
            let again = manager(&w);
            assert_eq!(again.id_for("thr_a").as_deref(), given.then_some("vm-2"));
            assert!(again.is_kept_in("thr_a") && !again.sessions_at("thr_a").unwrap().exists());
            assert!(!image::instances_dir(&w.data).join("vm-1").exists() && !image::meta_path(&w.data, "vm-1").exists());
            assert!(!image::instances_dir(&w.data).join("vm-2").join("tmp").join(sessions::CODEX).exists());
            // Another's is that one's still.
            assert_eq!(again.id_for("thr_b").as_deref(), Some("vm-b"));
            assert!(image::instances_dir(&w.data).join("vm-b").join("tmp").join(sessions::CODEX).join("s.jsonl").exists());
            assert!(!w.data.join("vm").join(LET_OUT).exists(), "both could be read: nothing waits for it");
        }
    }

    /// Which is kept for as long as the VM cannot be read, over any number of starts, and
    /// of no VM that can be.
    #[cfg(unix)]
    #[test]
    fn who_was_let_out_is_kept_while_a_vm_is_not_read() {
        let w = World::new();
        left(&w, "vm-b", "thr_b", 1);
        // (Not read, as in `a_vm_whose_record_cannot_be_read_now_is_left_as_it_is`.)
        let id = "v".repeat(253);
        let unread = image::instances_dir(&w.data).join(&id);
        std::fs::create_dir_all(&unread).unwrap();
        let node = manager(&w);
        let out = node.let_out_at(&id, "thr_a");
        assert!(!out.exists());
        for _ in 0..2 {
            node.let_out("thr_a").unwrap();
        }
        assert!(out.exists() && !node.let_out_at("vm-b", "thr_a").exists());
        manager(&w);
        assert!(out.exists() && unread.exists());
        std::fs::remove_dir(&unread).unwrap();
        manager(&w);
        assert!(!w.data.join("vm").join(LET_OUT).exists());
    }

    /// Nor is a VM its thread's again that could be read as the thread was let out, and
    /// would not go: neither as the node ran, nor as it was stopped before that, nor as
    /// the node started.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_vm_that_would_not_go_as_its_thread_was_let_out_is_not_its_again() {
        use std::os::unix::fs::PermissionsExt;
        for how in ["let out", "stopped", "as it starts"] {
            let w = World::new();
            let mut node = manager(&w);
            left(&w, "vm-1", "thr_a", 1);
            if how == "stopped" {
                node = manager(&w);
                assert_eq!(node.id_for("thr_a").as_deref(), Some("vm-1"));
            }
            let meta = image::meta_dir(&w.data);
            let writable = |mode| std::fs::set_permissions(&meta, std::fs::Permissions::from_mode(mode)).unwrap();
            writable(0o500);
            if std::fs::write(meta.join("probe"), "").is_ok() {
                eprintln!("not looked at: root removes it all the same");
                return;
            }
            match how {
                "as it starts" => {
                    std::fs::remove_file(node.isolated_at("thr_a").unwrap()).unwrap();
                    node = manager(&w);
                }
                "stopped" => {
                    node.stop_for_good("thr_a").await.unwrap_err();
                    assert!(node.id_for("thr_a").is_none() && node.let_out_at("vm-1", "thr_a").exists(), "before any of it goes");
                    node.let_out("thr_a").unwrap();
                }
                _ => {
                    node.unread.lock().unwrap().push("vm-1".into());
                    node.let_out("thr_a").unwrap();
                }
            }
            assert!(node.unremoved.contains("vm-1") && node.let_out_at("vm-1", "thr_a").exists(), "{how}");
            writable(0o700);
            // Nor would its folder go; and the thread is kept in again before either does.
            has(&w, "vm-1", sessions::CODEX, "vm-1");
            node.keep_in("thr_a").unwrap();
            let again = manager(&w);
            assert_eq!(again.id_for("thr_a"), None);
            assert!(!image::meta_path(&w.data, "vm-1").exists() && !again.sessions_at("thr_a").unwrap().exists());
            assert!(!w.data.join("vm").join(LET_OUT).exists());
        }
    }

    /// Nor one that was stopped before the thread was let out, and is not gone yet: kept
    /// of each that is the thread's or may be, and of no other.
    #[test]
    fn a_stopped_vm_not_gone_as_its_thread_is_let_out_is_not_its_again() {
        let w = World::new();
        let node = manager(&w);
        for (id, key) in [("vm-1", "thr_a"), ("vm-b", "thr_b")] {
            left(&w, id, key, 1);
            has(&w, id, sessions::CODEX, id);
        }
        // (Not read, as in `a_vm_whose_record_cannot_be_read_now_is_left_as_it_is`.)
        let unread = "v".repeat(253);
        let ids = ["vm-1", "vm-b", "vm-gone", &unread];
        node.unremoved.leave(ids.map(str::to_owned));
        node.let_out("thr_a").unwrap();
        let noted = ids.map(|id| node.let_out_at(id, "thr_a").exists());
        assert_eq!(noted[..3], [true, false, false]);
        #[cfg(unix)]
        assert!(noted[3]);
        assert_eq!(node.unremoved.ids().len(), 4, "each is still to go");
        node.keep_in("thr_a").unwrap();
        let again = manager(&w);
        assert_eq!(again.live_keys(), HashSet::from(["thr_b".to_owned()]));
        assert!(!image::instances_dir(&w.data).join("vm-1").exists() && !again.sessions_at("thr_a").unwrap().exists());
        assert!(!w.data.join("vm").join(LET_OUT).exists());
    }

    /// A VM's folders are removed by one at a time: the loop leaves those somebody removes
    /// now, whose thread let out meanwhile is noted all the same, and has them once that
    /// failed.
    #[test]
    fn a_vm_being_removed_is_left_to_whoever_removes_it() {
        let w = World::new();
        let node = manager(&w);
        left(&w, "vm-1", "thr_a", 1);
        let there = || (image::instances_dir(&w.data).join("vm-1").exists(), node.unremoved.contains("vm-1"));
        let removing = node.unremoved.removing("vm-1").unwrap();
        node.remove_leftovers();
        node.remove_now_or_later("vm-1");
        assert!(node.unremoved.removing("vm-1").is_none() && matches!(node.unremoved.again("vm-1"), Again::Going));
        assert!(!node.remove_leftover("vm-1"), "somebody else removes it");
        // Nor does one left meanwhile make it the loop's.
        node.unremoved.leave(["vm-1".to_owned()]);
        node.remove_leftovers();
        assert_eq!(there(), (true, true));
        node.let_out("thr_a").unwrap();
        assert!(node.let_out_at("vm-1", "thr_a").exists());
        // It would not go.
        drop(removing);
        assert_eq!((there(), node.unremoved.left()), ((true, true), vec!["vm-1".to_owned()]));
        node.remove_leftovers();
        assert_eq!(there(), (false, false));
        assert!(matches!(node.unremoved.again("vm-1"), Again::Gone) && node.remove_leftover("vm-1"), "nothing is left of it to remove");
        // One that is gone is not tried again.
        node.unremoved.removing("vm-1").unwrap().gone = true;
        assert!(node.unremoved.ids().is_empty());
    }

    /// One that somebody else tries to remove, and cannot, is never taken for gone: whoever
    /// waits for it has it once that failed, whenever that was.
    #[test]
    fn a_vm_somebody_fails_to_remove_just_then_is_not_taken_for_gone() {
        let w = World::new();
        let node = manager(&w);
        let dir = image::instances_dir(&w.data).join("vm-1");
        left(&w, "vm-1", "thr_a", 1);
        node.unremoved.leave(["vm-1".to_owned()]);
        let done = AtomicBool::new(false);
        let (mut taken, mut going, mut gone, mut there) = (0, 0, 0, 0);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                // It would not go, over and over.
                while !done.load(Ordering::SeqCst) {
                    let removing = node.unremoved.removing("vm-1");
                    std::thread::yield_now();
                    drop(removing);
                }
            });
            let start = std::time::Instant::now();
            // (For longer where it has not met the other yet, which may be let run late.)
            while start.elapsed().as_millis() < 500 || ((taken == 0 || going == 0) && start.elapsed().as_secs() < 10) {
                match node.unremoved.again("vm-1") {
                    Again::Taken(_) => taken += 1,
                    Again::Going => going += 1,
                    Again::Gone => gone += 1,
                }
            }
            // And so of who goes by it: once it need not be waited for, it did go.
            for _ in 0..100 {
                left(&w, "vm-1", "thr_a", 1);
                node.unremoved.leave(["vm-1".to_owned()]);
                while !node.remove_leftover("vm-1") {
                    std::thread::yield_now();
                }
                there += usize::from(dir.exists());
            }
            done.store(true, Ordering::SeqCst);
        });
        assert!(taken > 0 && going > 0, "the premise: {taken} taken, {going} going");
        assert_eq!((gone, there), (0, 0));
    }

    /// Where it cannot be told whether a VM's thread was let out, the VM is neither its
    /// thread's nor gone until it can; and what a link leads to is left as it is.
    #[cfg(unix)]
    #[test]
    fn a_vm_whose_thread_may_have_been_let_out_waits_until_that_is_known() {
        let w = World::new();
        left(&w, "vm-1", "thr_a", 1);
        has(&w, "vm-1", sessions::CODEX, "vm-1");
        // A link to itself: an error even root is given.
        let out = w.data.join("vm").join(LET_OUT);
        link(&out, &out);
        let node = manager(&w);
        assert!(node.id_for("thr_a").is_none() && node.is_kept_in("thr_a"));
        assert_eq!(*node.unread.lock().unwrap(), ["vm-1"]);
        assert!(image::instances_dir(&w.data).join("vm-1").exists() && image::meta_path(&w.data, "vm-1").exists());
        assert!(std::fs::symlink_metadata(&out).is_ok());
        std::fs::remove_file(&out).unwrap();
        // One that leads to a folder of the member's: nothing in that goes.
        let elsewhere = w.at.join("elsewhere");
        std::fs::create_dir_all(elsewhere.join("theirs")).unwrap();
        link(&elsewhere, &out);
        assert_eq!(manager(&w).id_for("thr_a").as_deref(), Some("vm-1"));
        assert!(elsewhere.join("theirs").exists());
    }

    /// The VMs' folders on a disk that is not there as the node starts: a thread let out
    /// meanwhile has none of its VMs once it is, though it was kept in again.
    #[cfg(unix)]
    #[test]
    fn a_thread_let_out_while_the_vms_folders_are_away_has_its_vm_no_more() {
        let w = World::new();
        for (id, key) in [("vm-1", "thr_a"), ("vm-b", "thr_b")] {
            left(&w, id, key, 1);
            has(&w, id, sessions::CODEX, id);
        }
        let (at, away) = (image::instances_dir(&w.data), w.at.join("away"));
        std::fs::rename(&at, &away).unwrap();
        let node = manager(&w);
        assert_eq!(node.unread.lock().unwrap().iter().cloned().collect::<HashSet<_>>(), HashSet::from(["vm-1".to_owned(), "vm-b".to_owned()]));
        node.let_out("thr_a").unwrap();
        node.keep_in("thr_a").unwrap();
        std::fs::rename(&away, &at).unwrap();
        let again = manager(&w);
        assert_eq!(again.live_keys(), HashSet::from(["thr_b".to_owned()]));
        assert!(!at.join("vm-1").exists() && !again.sessions_at("thr_a").unwrap().exists());
    }

    /// A thread's shell that could not be made its last VM's goes on naming the one
    /// before: that one stays until it can be, or the last would go for it.
    #[test]
    fn an_earlier_vm_stays_while_the_shell_still_names_it() {
        let w = World::new();
        for (id, started_at) in [("vm-1", 1), ("vm-2", 2)] {
            left(&w, id, "thr_a", started_at);
        }
        shell_of(&w, "thr_a", "vm-1");
        // A folder is where the next shell is written.
        let part = w.data.join("vm").join(SHIMS).join("thr_a").join("part");
        std::fs::create_dir(&part).unwrap();
        for _ in 0..2 {
            let again = manager(&w);
            assert_eq!(again.id_for("thr_a").as_deref(), Some("vm-2"));
            assert!(image::meta_path(&w.data, "vm-1").exists());
            assert_eq!(*again.unread.lock().unwrap(), ["vm-1"], "it goes too if its thread is let out");
        }
        std::fs::remove_dir(&part).unwrap();
        for _ in 0..2 {
            let again = manager(&w);
            assert_eq!(again.id_for("thr_a").as_deref(), Some("vm-2"));
            assert_eq!(again.last_vms(), HashMap::from([("thr_a".to_owned(), "vm-2".to_owned())]));
            assert!(!image::instances_dir(&w.data).join("vm-1").exists() && !part.exists());
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(part.with_file_name(SHIM)).unwrap().permissions().mode() & 0o777, 0o755);
        }
    }

    /// A thread's last VM was stopped, and an earlier one that could not be read then can
    /// be now: it is not the thread's again, and its sessions replace none of the last one's.
    #[test]
    fn a_vm_before_one_that_was_stopped_is_not_its_threads_again() {
        // What is left of the last VM, and whether it is lost who is kept in.
        for (leftover, lost) in [(false, false), (true, false), (false, true)] {
            let w = World::new();
            for (id, started_at) in [("vm-1", 1), ("vm-2", 2)] {
                left(&w, id, "thr_a", started_at);
                has(&w, id, sessions::CODEX, id);
                has(&w, id, sessions::PI, id);
            }
            has(&w, "vm-1", sessions::CLAUDE, "vm-1");
            left(&w, "vm-b", "thr_b", 1);
            let store = w.data.join("vm").join(SESSIONS_DIR).join("thr_a");
            std::fs::create_dir_all(store.join(sessions::CODEX)).unwrap();
            std::fs::write(store.join(sessions::CODEX).join("s.jsonl"), "vm-3").unwrap();
            shell_of(&w, "thr_a", "vm-3");
            if leftover {
                has(&w, "vm-3", sessions::MUSE.kept, "vm-3");
            }
            if lost {
                std::fs::remove_dir_all(w.data.join("vm").join(KEPT_IN)).unwrap();
            }
            let again = manager(&w);
            assert_eq!(again.live_keys(), HashSet::from(["thr_b".to_owned()]));
            assert!(again.is_kept_in("thr_a") && !w.data.join("vm").join(KEPT_IN_LOST).exists());
            let of = |kept: &str| std::fs::read_to_string(store.join(kept).join("s.jsonl")).ok();
            assert_eq!([sessions::CODEX, sessions::PI, sessions::CLAUDE].map(of), ["vm-3", "vm-2", "vm-1"].map(|says| Some(says.to_owned())));
            assert_eq!(of(sessions::MUSE.kept), leftover.then(|| "vm-3".to_owned()));
            assert!(["vm-1", "vm-2", "vm-3"].iter().all(|id| !image::instances_dir(&w.data).join(id).exists()));
        }
    }

    /// But one that cannot be read now may be there still: the thread has the VM that can.
    #[cfg(unix)]
    #[test]
    fn a_thread_whose_last_vm_is_not_read_keeps_the_one_before() {
        let w = World::new();
        left(&w, "vm-1", "thr_a", 1);
        // (Not read, as in `a_vm_whose_record_cannot_be_read_now_is_left_as_it_is`.)
        let id = "v".repeat(253);
        std::fs::create_dir_all(image::instances_dir(&w.data).join(&id)).unwrap();
        shell_of(&w, "thr_a", &id);
        assert_eq!(manager(&w).id_for("thr_a").as_deref(), Some("vm-1"));
    }

    /// Where nothing at all is kept of which threads are kept in, none is known to be
    /// let out: each with a VM is kept in again.
    #[test]
    fn threads_with_vms_are_kept_in_again_where_none_is_known_to_be() {
        let w = World::new();
        for (id, key, started_at) in [("vm-a", "thr_a", 1), ("vm-c", "thr_a", 2), ("vm-b", "thr_b", 1)] {
            left(&w, id, key, started_at);
        }
        has(&w, "vm-a", sessions::CODEX, "vm-a");
        std::fs::remove_dir_all(w.data.join("vm").join(KEPT_IN)).unwrap();
        let again = manager(&w);
        assert_eq!((again.id_for("thr_a").as_deref(), again.id_for("thr_b").as_deref()), (Some("vm-c"), Some("vm-b")));
        assert!(again.is_kept_in("thr_a") && again.is_kept_in("thr_b"));
        assert!(image::instances_dir(&w.data).join("vm-c").join("tmp").join(sessions::CODEX).exists());
        // From then on it is known: a thread let out is out.
        assert!(!w.data.join("vm").join(KEPT_IN_LOST).exists());
        std::fs::remove_file(again.isolated_at("thr_b").unwrap()).unwrap();
        assert_eq!(manager(&w).live_keys(), HashSet::from(["thr_a".to_owned()]));
        // A node with no VM has lost nothing.
        let none = World::new();
        manager(&none);
        assert!(!none.data.join("vm").join(KEPT_IN_LOST).exists());
    }

    /// Nor once some are kept in again and others not, for the node ended meanwhile.
    #[test]
    fn threads_are_kept_in_again_where_a_start_that_did_so_was_cut_short() {
        let w = World::new();
        left(&w, "vm-a", "thr_a", 1);
        left(&w, "vm-b", "thr_b", 1);
        std::fs::remove_file(w.data.join("vm").join(KEPT_IN).join("thr_b")).unwrap();
        std::fs::write(w.data.join("vm").join(KEPT_IN_LOST), "").unwrap();
        let again = manager(&w);
        assert_eq!(again.live_keys(), HashSet::from(["thr_a".to_owned(), "thr_b".to_owned()]));
        assert!(again.is_kept_in("thr_b") && !w.data.join("vm").join(KEPT_IN_LOST).exists());
    }

    /// Nor where it was lost as the node ran, and a thread kept in then made it anew.
    #[test]
    fn threads_are_kept_in_again_where_that_was_lost_as_the_node_ran() {
        let w = World::new();
        let (kept, lost) = (w.data.join("vm").join(KEPT_IN), w.data.join("vm").join(KEPT_IN_LOST));
        // Of no VM there is nothing to lose.
        manager(&w).keep_in("thr_c").unwrap();
        assert!(kept.exists() && !lost.exists());
        left(&w, "vm-a", "thr_a", 1);
        left(&w, "vm-b", "thr_b", 1);
        let node = manager(&w);
        node.keep_in("thr_d").unwrap();
        assert!(!lost.exists(), "nothing was lost");
        std::fs::remove_dir_all(&kept).unwrap();
        for key in ["thr_c", "thr_a"] {
            node.keep_in(key).unwrap();
            assert!(kept.join(key).exists() && lost.exists());
        }
        let again = manager(&w);
        assert_eq!(again.live_keys(), HashSet::from(["thr_a".to_owned(), "thr_b".to_owned()]));
        assert!(again.is_kept_in("thr_b") && !lost.exists());
    }

    /// So is a thread whose VM was stopped, which its shell alone still names: whether or
    /// not any other has a VM, and though a thread kept in as the node ran made it anew.
    /// One that was let out has no shell, and stays out.
    #[test]
    fn a_thread_whose_vm_was_stopped_is_kept_in_again_by_its_shell() {
        for (others, as_it_runs) in [(false, false), (true, false), (false, true), (true, true)] {
            let w = World::new();
            let (kept, lost) = (w.data.join("vm").join(KEPT_IN), w.data.join("vm").join(KEPT_IN_LOST));
            std::fs::create_dir_all(image::instances_dir(&w.data)).unwrap();
            let node = manager(&w);
            for key in ["thr_a", "thr_out"] {
                node.keep_in(key).unwrap();
                node.write_shim(key, &format!("vm-of-{key}")).unwrap();
            }
            node.let_out("thr_out").unwrap();
            if others {
                left(&w, "vm-b", "thr_b", 1);
            }
            std::fs::remove_dir_all(&kept).unwrap();
            if as_it_runs {
                node.keep_in("thr_c").unwrap();
                // Known by its shell from that moment on, and all of them to none who asks for that.
                assert!(lost.exists() && !kept.join("thr_a").exists());
                assert_eq!(["thr_a", "thr_c", "thr_out", "thr_never"].map(|key| node.is_kept_in(key)), [true, true, false, false]);
                assert_eq!(node.run_env("thr_a", "codex"), Err(VM_GONE.to_owned()));
                assert!(isolated_keys_at(&w.data).is_err());
            }
            let again = manager(&w);
            let is = ["thr_a", "thr_b", "thr_c", "thr_out"].map(|key| again.is_kept_in(key));
            assert_eq!((is, lost.exists()), ([true, others, as_it_runs, false], false));
            assert!(isolated_keys_at(&w.data).unwrap().contains("thr_a"));
            // From then on it is known: a shell alone keeps no thread in.
            std::fs::remove_file(again.isolated_at("thr_a").unwrap()).unwrap();
            assert!(!manager(&w).is_kept_in("thr_a"));
        }
    }

    /// The name of its folder is enough, though no shell is in it: one that could not be
    /// removed as its thread was let out has the thread in again after a loss, never out
    /// that should be in; and the thread's next turn on the machine lets it out for good.
    #[test]
    fn a_shells_folder_left_behind_keeps_its_thread_in_after_a_loss_until_it_is_let_out() {
        let w = World::new();
        std::fs::create_dir_all(image::instances_dir(&w.data)).unwrap();
        let node = manager(&w);
        node.keep_in("thr_a").unwrap();
        node.write_shim("thr_a", "vm-a").unwrap();
        node.let_out("thr_a").unwrap();
        // As one that would not go: with nothing in it any more.
        let left = node.shim_at("thr_a").unwrap().parent().unwrap().to_owned();
        std::fs::create_dir(&left).unwrap();
        assert!(!manager(&w).is_kept_in("thr_a"), "nothing was lost: it is known to be out");
        let kept = w.data.join("vm").join(KEPT_IN);
        std::fs::remove_dir_all(&kept).unwrap();
        let again = manager(&w);
        assert!(again.is_kept_in("thr_a"));
        again.let_out("thr_a").unwrap();
        assert!(!again.is_kept_in("thr_a") && !left.exists());
        std::fs::remove_dir_all(&kept).unwrap();
        assert!(!manager(&w).is_kept_in("thr_a"));
    }

    /// So it is from the moment it is lost, before anything has noticed: a VM's record or a
    /// shell says that some thread was kept in, and one alone is enough. A thread let out
    /// then runs on its machine all the same, though its shell would not go, and once the
    /// loss is noticed too.
    #[test]
    fn who_is_kept_in_is_not_taken_for_nobody_before_the_loss_is_noticed() {
        for (shell, record) in [(false, false), (true, false), (false, true), (true, true)] {
            let w = World::new();
            let (kept, lost) = (w.data.join("vm").join(KEPT_IN), w.data.join("vm").join(KEPT_IN_LOST));
            let node = manager(&w);
            node.keep_in("thr_a").unwrap();
            if shell {
                node.write_shim("thr_a", "vm-a").unwrap();
            }
            if record {
                left(&w, "vm-b", "thr_b", 1);
            }
            std::fs::remove_dir_all(&kept).unwrap();
            assert_eq!(isolated_keys_at(&w.data).ok(), (!shell && !record).then(HashSet::new), "{shell} {record}");
            assert_eq!(["thr_a", "thr_never"].map(|key| node.is_kept_in(key)), [shell, false], "{shell} {record}");
            assert_eq!(node.run_env("thr_a", "codex").is_err(), shell);
            assert!(!kept.exists() && !lost.exists(), "asking changes nothing");
            node.let_out("thr_a").unwrap();
            assert_eq!(node.is_known_out("thr_a"), shell || record, "kept in mind only where it was lost");
            // As one that would not go.
            node.write_shim("thr_a", "vm-a").unwrap();
            if shell || record {
                assert_eq!((node.is_kept_in("thr_a"), node.run_env("thr_a", "codex")), (false, Ok(None)));
                node.keep_in("thr_c").unwrap();
                assert!(lost.exists() && !node.is_kept_in("thr_a") && isolated_keys_at(&w.data).is_err());
            }
        }
    }

    /// Nor is it taken for nobody where the shells, or what the VMs are, cannot be looked
    /// through, or where a link that leads nowhere is in its place.
    #[cfg(unix)]
    #[test]
    fn who_is_kept_in_is_not_taken_for_nobody_where_what_is_left_is_not_read() {
        for unread in [SHIMS, "meta"] {
            let w = World::new();
            let (node, vm) = (manager(&w), w.data.join("vm"));
            std::fs::create_dir_all(&vm).unwrap();
            assert!(isolated_keys_at(&w.data).unwrap().is_empty() && !node.is_kept_in("thr_a"));
            link(&vm.join(unread), &vm.join(unread));
            assert!(!vm.join(KEPT_IN_LOST).exists() && isolated_keys_at(&w.data).is_err(), "{unread}");
            // Which thread's a VM is says its shell alone.
            assert_eq!(node.is_kept_in("thr_a"), unread == SHIMS, "{unread}");
        }
        let w = World::new();
        let node = manager(&w);
        node.keep_in("thr_a").unwrap();
        node.write_shim("thr_a", "vm-a").unwrap();
        let kept = w.data.join("vm").join(KEPT_IN);
        std::fs::remove_dir_all(&kept).unwrap();
        link(&w.at.join("nowhere"), &kept);
        assert!(node.is_kept_in("thr_a") && isolated_keys_at(&w.data).is_err());
    }

    /// Nor where a link to a folder that is there is in its place, whatever that names: any
    /// thread may be kept in then, with nothing else left of it too, but for one let out or
    /// made since. And what the link leads to is neither believed nor changed.
    #[cfg(unix)]
    #[test]
    fn who_is_kept_in_is_not_told_through_a_link() {
        for shell in [true, false] {
            let w = World::new();
            let (node, vm) = (manager(&w), w.data.join("vm"));
            node.keep_in("thr_a").unwrap();
            if shell {
                node.write_shim("thr_a", "vm-a").unwrap();
            }
            let (kept, elsewhere) = (vm.join(KEPT_IN), w.at.join("elsewhere"));
            std::fs::remove_dir_all(&kept).unwrap();
            std::fs::create_dir(&elsewhere).unwrap();
            for theirs in ["thr_c", "thr_d"] {
                std::fs::write(elsewhere.join(theirs), "theirs").unwrap();
            }
            link(&elsewhere, &kept);
            assert!(isolated_keys_at(&w.data).is_err(), "{shell}");
            assert_eq!(["thr_a", "thr_never", "../thr"].map(|key| node.is_kept_in(key)), [true, true, false], "{shell}");
            assert_eq!(node.run_env("thr_a", "codex"), Err(VM_KEPT_ELSEWHERE.to_owned()));
            assert!(!node.has_mark("thr_c"));
            assert!(!vm.join(KEPT_IN_LOST).exists(), "asking changes nothing");
            // One let out is out, though its shell would not go, or the link names it.
            for key in ["thr_a", "thr_d"] {
                node.let_out(key).unwrap();
            }
            node.made("thr_new");
            if shell {
                node.write_shim("thr_a", "vm-a").unwrap();
            }
            for key in ["thr_a", "thr_d", "thr_new"] {
                assert_eq!((node.is_kept_in(key), node.run_env(key, "codex")), (false, Ok(None)), "{key} {shell}");
            }
            // None is kept in there, nor settled; that the others may be is kept.
            for key in ["thr_a", "thr_c"] {
                node.keep_in(key).unwrap_err();
                node.settle_in(key).unwrap_err();
                assert!(node.is_kept_in(key) && node.mark_of(key).is_err());
            }
            assert_eq!(vm.join(KEPT_IN_LOST).exists(), shell);
            let theirs = ["thr_a", "thr_c", "thr_d"].map(|key| std::fs::read_to_string(elsewhere.join(key)).ok());
            assert_eq!(theirs, [None, Some("theirs".to_owned()), Some("theirs".to_owned())], "{shell}");
        }
    }

    /// Nor through a link in the place of what says so of one thread: that keeps it in, and
    /// only the link goes as the thread is let out.
    #[cfg(unix)]
    #[test]
    fn what_says_a_thread_is_kept_in_is_never_behind_a_link() {
        let w = World::new();
        left(&w, "vm-a", "thr_a", 1);
        let node = manager(&w);
        assert!(node.is_settled_in_vm("thr_a"), "the premise");
        let (mark, theirs) = (node.isolated_at("thr_a").unwrap(), w.at.join("theirs"));
        std::fs::remove_file(&mark).unwrap();
        std::fs::write(&theirs, "theirs").unwrap();
        link(&theirs, &mark);
        assert!(node.is_kept_in("thr_a") && !node.is_settled_in_vm("thr_a"));
        node.keep_in("thr_a").unwrap_err();
        node.settle_in("thr_a").unwrap_err();
        node.let_out("thr_a").unwrap();
        assert!(!may_be_there(&mark) && !node.is_kept_in("thr_a"));
        assert_eq!(std::fs::read_to_string(&theirs).unwrap(), "theirs");
    }

    /// That who is kept in was lost to a link in its place is on disk from the node's start on:
    /// taken away since, with a folder there that names not every one of them, no thread is
    /// taken for one let out. Nor is it forgotten while the link is there.
    #[cfg(unix)]
    #[test]
    fn a_loss_to_a_link_is_kept_until_all_are_kept_in_again() {
        let w = World::new();
        left(&w, "vm-a", "thr_a", 1);
        let vm = w.data.join("vm");
        let (kept, lost, elsewhere) = (vm.join(KEPT_IN), vm.join(KEPT_IN_LOST), w.at.join("elsewhere"));
        // (All that names it: its shell is made as the node starts.)
        std::fs::rename(&kept, &elsewhere).unwrap();
        link(&elsewhere, &kept);
        for _ in 0..2 {
            let node = manager(&w);
            assert_eq!(node.id_for("thr_a").as_deref(), Some("vm-a"));
            assert!(lost.exists() && node.shim_at("thr_a").unwrap().exists());
        }
        std::fs::remove_file(&kept).unwrap();
        kept_in(&w, "thr_b");
        let node = manager(&w);
        assert_eq!(node.id_for("thr_a").as_deref(), Some("vm-a"), "it was taken for one let out");
        assert!(node.has_mark("thr_a") && !lost.exists());
        // Where the shells cannot be looked through either, so that none is kept in again.
        let shells = World::new();
        let vm = shells.data.join("vm");
        let (kept, lost, shims, away) = (vm.join(KEPT_IN), vm.join(KEPT_IN_LOST), vm.join(SHIMS), shells.at.join("away"));
        std::fs::create_dir_all(image::instances_dir(&shells.data)).unwrap();
        let node = manager(&shells);
        node.keep_in("thr_a").unwrap();
        node.write_shim("thr_a", "vm-a").unwrap();
        std::fs::remove_dir_all(&kept).unwrap();
        link(&elsewhere, &kept);
        std::fs::rename(&shims, &away).unwrap();
        link(&away, &shims);
        manager(&shells);
        assert!(lost.exists());
        std::fs::remove_file(&kept).unwrap();
        std::fs::remove_file(&shims).unwrap();
        std::fs::rename(&away, &shims).unwrap();
        kept_in(&shells, "thr_b");
        let node = manager(&shells);
        assert!(node.has_mark("thr_a") && !lost.exists(), "it was taken for one let out");
        // With no VM or shell left either.
        let none = World::new();
        let vm = none.data.join("vm");
        std::fs::create_dir_all(image::instances_dir(&none.data)).unwrap();
        std::fs::write(vm.join(KEPT_IN_LOST), "").unwrap();
        link(&elsewhere, &vm.join(KEPT_IN));
        manager(&none);
        assert!(vm.join(KEPT_IN_LOST).exists());
    }

    /// Nor while all of it is on a disk that is away, whether that goes as the node runs or
    /// is not there yet as it starts: any thread may be then, but for one known to be out:
    /// its turn on the machine let it out, it was made since the node started, or it was seen
    /// to be out with the disk there. Once it is back each is as it was.
    #[cfg(unix)]
    #[test]
    fn who_is_kept_in_is_not_known_while_the_disk_it_is_on_is_away() {
        let w = World::new();
        let (vm, disk, away) = (w.data.join("vm"), w.at.join("disk"), w.at.join("away"));
        // No `vm` at all is no disk that is away: none was ever kept in.
        let node = manager(&w);
        std::fs::remove_dir_all(&vm).unwrap();
        assert!(isolated_keys_at(&w.data).unwrap().is_empty() && !node.is_kept_in("thr_a"));
        std::fs::create_dir(&disk).unwrap();
        link(&disk, &vm);
        // (Seen to be out before it is kept in, which is no matter from then on.)
        assert!(isolated_keys_at(&w.data).unwrap().is_empty() && !node.is_kept_in("thr_a"));
        node.keep_in("thr_a").unwrap();
        node.write_shim("thr_a", "vm-a").unwrap();
        node.let_out("thr_out").unwrap();
        node.made("thr_new");
        assert!(!node.is_kept_in("thr_seen"));
        for restarted in [false, true] {
            std::fs::rename(&disk, &away).unwrap();
            let node = if restarted { manager(&w) } else { node.clone() };
            assert!(isolated_keys_at(&w.data).is_err());
            let keys = ["thr_a", "thr_never", "thr_out", "thr_new", "thr_seen", "../thr"];
            assert_eq!(keys.map(|key| node.is_kept_in(key)), [true, true, restarted, restarted, restarted, false], "{restarted}");
            assert_eq!(["thr_a", "thr_never"].map(|key| node.run_env(key, "codex")), [Err(VM_DISK_AWAY.to_owned()), Err(VM_DISK_AWAY.to_owned())]);
            for key in ["thr_a", "thr_never"] {
                node.let_out(key).unwrap();
                assert_eq!((node.is_kept_in(key), node.run_env(key, "codex")), (false, Ok(None)), "its turn on the machine runs");
            }
            // One that is to be kept in now, and cannot be, is not out for that.
            node.keep_in("thr_never").unwrap_err();
            assert!(node.is_kept_in("thr_never"));
            std::fs::rename(&away, &disk).unwrap();
            assert_eq!(isolated_keys_at(&w.data).unwrap(), HashSet::from(["thr_a".to_owned()]));
            // One let out meanwhile is in again where the disk says so still, away or not.
            assert_eq!(["thr_a", "thr_never", "thr_out"].map(|key| node.is_kept_in(key)), [true, false, false], "{restarted}");
            std::fs::rename(&disk, &away).unwrap();
            assert_eq!(["thr_a", "thr_never"].map(|key| node.is_kept_in(key)), [true, false], "{restarted}");
            std::fs::rename(&away, &disk).unwrap();
            assert!(!vm.join(KEPT_IN_LOST).exists(), "nothing was lost");
        }
    }

    /// A thread is not taken for one that is out by who looked before it was kept in, nor
    /// while it may be that who is was lost.
    #[cfg(unix)]
    #[test]
    fn a_thread_is_not_known_to_be_out_by_a_look_that_says_nothing() {
        let w = World::new();
        let (vm, disk) = (w.data.join("vm"), w.at.join("disk"));
        let node = manager(&w);
        std::fs::rename(&vm, &disk).unwrap();
        link(&disk, &vm);
        let since = node.known_out().said;
        node.keep_in("thr_a").unwrap();
        node.known_out().saw("thr_a", true, since);
        assert!(!node.is_known_out("thr_a"));
        // Lost, said so or not, with a shell of another's to tell it by.
        node.write_shim("thr_b", "vm-b").unwrap();
        std::fs::remove_dir_all(vm.join(KEPT_IN)).unwrap();
        for said in [false, true] {
            if said {
                std::fs::write(vm.join(KEPT_IN_LOST), "").unwrap();
            }
            assert!(!node.is_kept_in("thr_c") && !node.is_known_out("thr_c"), "{said}");
        }
    }

    /// A VM on a disk that is away is not gone for that: it is stopped, and it goes, its
    /// thread let out meanwhile, once the disk is back.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_vm_stopped_while_its_disk_is_away_goes_once_that_is_back() {
        let w = World::new();
        left(&w, "vm-a", "thr_a", 1);
        let (vm, disk, away) = (w.data.join("vm"), w.at.join("disk"), w.at.join("away"));
        std::fs::rename(&vm, &disk).unwrap();
        link(&disk, &vm);
        let node = manager(&w);
        assert_eq!(node.id_for("thr_a").as_deref(), Some("vm-a"));
        std::fs::rename(&disk, &away).unwrap();
        assert!(image::remove_instance(&w.data, "vm-a").is_err() && image::kept_ids(&w.data).is_err() && !image::is_forgotten(&w.data, "vm-a"));
        assert!(node.stop_for_good("thr_a").await.unwrap());
        assert_eq!(node.unremoved.left(), ["vm-a"]);
        node.let_out("thr_a").unwrap();
        assert!(!node.is_kept_in("thr_a"), "its turn on the machine is refused");
        node.remove_leftovers();
        assert_eq!(node.unremoved.ids(), ["vm-a"]);
        std::fs::rename(&away, &disk).unwrap();
        assert!(image::meta_path(&w.data, "vm-a").exists());
        node.remove_leftovers();
        assert!(node.unremoved.ids().is_empty() && !image::meta_path(&w.data, "vm-a").exists() && !image::instances_dir(&w.data).join("vm-a").exists());
        assert!(manager(&w).id_for("thr_a").is_none());
    }

    /// `<data>/vm` moved to another disk: that disk, and where it is while it is away.
    #[cfg(unix)]
    fn on_a_disk(w: &World) -> (PathBuf, PathBuf) {
        let (vm, disk) = (w.data.join("vm"), w.at.join("disk"));
        std::fs::rename(&vm, &disk).unwrap();
        link(&disk, &vm);
        (disk, w.at.join("away"))
    }

    /// Nor is it a VM again where the node starts anew before it could go, with the disk back
    /// or before that is. The harness sessions in it are its thread's next VM's, unless the
    /// thread was let out.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_vm_stopped_while_its_disk_is_away_goes_though_the_node_starts_again() {
        for (let_out, back_first) in [(false, false), (false, true), (true, false), (true, true)] {
            let w = World::new();
            for (id, key) in [("vm-a", "thr_a"), ("vm-b", "thr_b")] {
                left(&w, id, key, 1);
                left_by_an_older_node(&w, id, key);
            }
            let (disk, away) = on_a_disk(&w);
            let node = manager(&w);
            assert_eq!(node.id_for("thr_a").as_deref(), Some("vm-a"), "the premise");
            std::fs::rename(&disk, &away).unwrap();
            assert!(node.stop_for("thr_a").await.unwrap());
            if let_out {
                node.let_out("thr_a").unwrap();
            }
            drop(node);
            let there = |id: &str| (image::instances_dir(&w.data).join(id).exists(), image::meta_path(&w.data, id).exists());
            let node = if back_first {
                std::fs::rename(&away, &disk).unwrap();
                manager(&w)
            } else {
                let node = manager(&w);
                node.remove_leftovers();
                assert_eq!(node.owed.vm_ids(), ["vm-a"]);
                std::fs::rename(&away, &disk).unwrap();
                assert_eq!(there("vm-a"), (true, true), "the premise");
                node.remove_leftovers();
                node
            };
            assert_eq!((there("vm-a"), there("vm-b")), ((false, false), (true, true)), "{let_out} {back_first}");
            assert!(node.id_for("thr_a").is_none() && node.unremoved.ids().is_empty() && node.owed.vm_ids().is_empty());
            assert_eq!(session_of(&node, "thr_a").as_deref(), (!let_out).then_some("vm-a"), "{let_out} {back_first}");
            assert!(!w.data.join("vm-owed.json").exists());
            assert_eq!(manager(&w).id_for("thr_b").as_deref(), Some("vm-b"), "another's is that one's still");
        }
    }

    /// Nor where it would not go as the node starts either: it goes later still.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_vm_stopped_while_its_disk_was_away_is_none_though_it_would_not_go_yet() {
        use std::os::unix::fs::PermissionsExt;
        let w = World::new();
        left(&w, "vm-a", "thr_a", 1);
        let (disk, away) = on_a_disk(&w);
        let node = manager(&w);
        std::fs::rename(&disk, &away).unwrap();
        assert!(node.stop_for("thr_a").await.unwrap());
        std::fs::rename(&away, &disk).unwrap();
        // Neither its folder goes, nor what it is.
        let instances = image::instances_dir(&w.data);
        let writable = |mode| [&instances, &image::meta_dir(&w.data)].into_iter().for_each(|dir| std::fs::set_permissions(dir, std::fs::Permissions::from_mode(mode)).unwrap());
        writable(0o500);
        if std::fs::create_dir(instances.join("probe")).is_ok() {
            writable(0o700);
            eprintln!("not looked at: root removes it all the same");
            return;
        }
        let again = manager(&w);
        assert!(instances.join("vm-a").exists() && image::meta_path(&w.data, "vm-a").exists(), "the premise");
        assert!(again.id_for("thr_a").is_none() && again.is_kept_in("thr_a"));
        assert_eq!((again.unremoved.left(), again.owed.vm_ids()), (vec!["vm-a".to_owned()], vec!["vm-a".to_owned()]));
        writable(0o700);
        again.remove_leftovers();
        assert!(again.unremoved.ids().is_empty() && again.owed.vm_ids().is_empty() && !instances.join("vm-a").exists());
    }

    /// A thread removed while the disk is away is let out once that is back, as the node runs
    /// or as it starts, and its VM goes with all that is in it, though this node never loaded
    /// it: it started with the disk away. No other thread is let out for that.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_thread_removed_while_the_disk_is_away_is_let_out_once_that_is_back() {
        for restarted in [false, true] {
            let w = World::new();
            for (id, key) in [("vm-a", "thr_a"), ("vm-b", "thr_b")] {
                left(&w, id, key, 1);
                left_by_an_older_node(&w, id, key);
                shell_of(&w, key, id);
            }
            let (disk, away) = on_a_disk(&w);
            std::fs::rename(&disk, &away).unwrap();
            let node = manager(&w);
            node.removed("thr_a");
            node.remove_leftovers();
            assert_eq!(node.owed.threads(), ["thr_a"]);
            std::fs::rename(&away, &disk).unwrap();
            assert!(node.has_mark("thr_a"), "the premise");
            let node = if restarted { manager(&w) } else { node };
            node.remove_leftovers();
            assert_eq!(isolated_keys_at(&w.data).unwrap(), HashSet::from(["thr_b".to_owned()]), "{restarted}");
            assert!(!node.is_kept_in("thr_a") && !node.shim_at("thr_a").unwrap().exists() && node.is_kept_in("thr_b"));
            let there = ["vm-a", "vm-b"].map(|id| image::instances_dir(&w.data).join(id).exists() || image::meta_path(&w.data, id).exists());
            assert_eq!((there, session_of(&node, "thr_a")), ([false, true], None), "{restarted}");
            assert!(!w.data.join("vm-owed.json").exists());
            assert_eq!(manager(&w).live_keys(), HashSet::from(["thr_b".to_owned()]));
            // With the disk there it is let out at once, and nothing is owed. This node may
            // never have loaded its VM, which goes all the same.
            node.stop_for_good("thr_b").await.unwrap();
            node.removed("thr_b");
            assert!(!node.has_mark("thr_b") && !w.data.join("vm-owed.json").exists());
            assert!(!image::instances_dir(&w.data).join("vm-b").exists() && !image::meta_path(&w.data, "vm-b").exists(), "{restarted}");
        }
    }

    /// One that is here again by then, and kept in, is not let out for having been removed:
    /// neither as the node runs nor as it starts. Where that cannot be kept, it is not kept in.
    #[cfg(unix)]
    #[test]
    fn a_thread_here_again_is_not_let_out_for_having_been_removed() {
        for restarted in [false, true] {
            let w = World::new();
            kept_in(&w, "thr_a");
            let (disk, away) = on_a_disk(&w);
            let node = manager(&w);
            std::fs::rename(&disk, &away).unwrap();
            node.removed("thr_a");
            std::fs::rename(&away, &disk).unwrap();
            let part = w.data.join("vm-owed.json.part");
            std::fs::create_dir_all(part.join("in the way")).unwrap();
            node.keep_in("thr_a").unwrap_err();
            assert_eq!(node.owed.threads(), ["thr_a"]);
            std::fs::remove_dir_all(&part).unwrap();
            node.keep_in("thr_a").unwrap();
            let node = if restarted { manager(&w) } else { node };
            node.remove_leftovers();
            assert!(node.is_kept_in("thr_a") && node.has_mark("thr_a"), "{restarted}");
        }
    }

    /// A removed thread that could not be let out with the disk there is so later.
    #[cfg(unix)]
    #[test]
    fn a_removed_thread_that_could_not_be_let_out_is_so_later() {
        let w = World::new();
        let node = manager(&w);
        // A folder with something in it is no file to take away, for root either.
        let mark = w.data.join("vm").join(KEPT_IN).join("thr_a");
        std::fs::create_dir_all(mark.join("in the way")).unwrap();
        node.removed("thr_a");
        node.remove_leftovers();
        assert!(node.is_kept_in("thr_a"));
        assert_eq!(node.owed.threads(), ["thr_a"]);
        std::fs::remove_dir(mark.join("in the way")).unwrap();
        std::fs::remove_dir(&mark).unwrap();
        kept_in(&w, "thr_a");
        node.remove_leftovers();
        assert!(!node.is_kept_in("thr_a") && node.owed.threads().is_empty());
    }

    /// Nor is it done with one whose shell would not go, which says that it is isolated once
    /// who is kept in is lost: that is asked for again. Nor is it kept in again for that shell,
    /// as a node starts that finds who is kept in lost.
    #[cfg(unix)]
    #[test]
    fn a_removed_thread_whose_shell_would_not_go_is_owed_still() {
        use std::os::unix::fs::PermissionsExt;
        let w = World::new();
        let node = manager(&w);
        kept_in(&w, "thr_a");
        shell_of(&w, "thr_a", "vm-gone");
        let shims = w.data.join("vm").join(SHIMS);
        let at = shims.join("thr_a");
        // (Of them all: its own is opened up as it goes.)
        let writable = |mode| std::fs::set_permissions(&shims, std::fs::Permissions::from_mode(mode)).unwrap();
        writable(0o500);
        if std::fs::write(shims.join("probe"), "").is_ok() {
            eprintln!("not looked at: root writes there all the same");
            return;
        }
        node.removed("thr_a");
        assert_eq!((node.has_mark("thr_a"), at.exists()), (false, true), "the premise");
        assert_eq!((node.owed.threads(), owed::Owed::load(&w.data).threads()), (vec!["thr_a".to_owned()], vec!["thr_a".to_owned()]));
        std::fs::remove_dir_all(w.data.join("vm").join(KEPT_IN)).unwrap();
        let node = manager(&w);
        assert_eq!((node.has_mark("thr_a"), at.exists()), (false, true));
        assert_eq!(node.owed.threads(), ["thr_a"]);
        writable(0o700);
        node.remove_leftovers();
        assert!(!at.exists() && !w.data.join("vm-owed.json").exists());
    }

    /// Nor is one let out while a VM of its is loaded, which may run: only once that is
    /// stopped. And nothing is kept of what is no thread's id.
    #[tokio::test]
    async fn a_removed_thread_is_not_let_out_while_it_has_a_vm() {
        let w = World::new();
        left(&w, "vm-a", "thr_a", 1);
        let node = manager(&w);
        assert_eq!(node.id_for("thr_a").as_deref(), Some("vm-a"), "the premise");
        for bad in ["", "../thr_a", "thr/a"] {
            node.removed(bad);
        }
        assert!(!w.data.join("vm-owed.json").exists());
        node.removed("thr_a");
        node.remove_leftovers();
        assert!(node.has_mark("thr_a") && node.id_for("thr_a").is_some());
        assert_eq!(node.owed.threads(), ["thr_a"]);
        assert!(node.stop_for_good("thr_a").await.unwrap());
        node.remove_leftovers();
        assert!(!node.has_mark("thr_a") && !w.data.join("vm-owed.json").exists());
    }

    /// Nor while what a VM is cannot be read, which may be its and may run: as the node runs
    /// or as it starts. One that nothing says is isolated is held back by none.
    #[cfg(unix)]
    #[test]
    fn a_removed_thread_is_not_let_out_while_a_vm_that_may_be_its_is_not_read() {
        use std::os::unix::fs::PermissionsExt;
        for restarted in [false, true] {
            let w = World::new();
            let node = manager(&w);
            left(&w, "vm-a", "thr_a", 1);
            let meta = image::meta_path(&w.data, "vm-a");
            let readable = |mode| std::fs::set_permissions(&meta, std::fs::Permissions::from_mode(mode)).unwrap();
            readable(0o000);
            if std::fs::read(&meta).is_ok() {
                eprintln!("not looked at: root reads it all the same");
                return;
            }
            node.removed("thr_a");
            node.removed("thr_never");
            let node = if restarted { manager(&w) } else { node };
            node.remove_leftovers();
            assert!(node.has_mark("thr_a") && isolated_keys_at(&w.data).unwrap().contains("thr_a"), "{restarted}");
            assert_eq!(node.owed.threads(), ["thr_a"], "{restarted}");
            assert_eq!(owed::Owed::load(&w.data).threads(), ["thr_a"], "{restarted}");
            assert!(image::instances_dir(&w.data).join("vm-a").exists());
            readable(0o600);
            node.remove_leftovers();
            assert!(!node.has_mark("thr_a") && !meta.exists() && !image::instances_dir(&w.data).join("vm-a").exists(), "{restarted}");
            assert!(!w.data.join("vm-owed.json").exists());
        }
    }

    /// What an earlier run of the node left running in a removed thread's VM, which this one
    /// never loaded, is ended before the thread is let out: though that cannot be done yet,
    /// and though its shell alone says whose the VM is.
    #[cfg(target_os = "linux")]
    #[test]
    fn what_a_removed_threads_vm_left_running_is_ended_before_it_is_let_out() {
        for by_shell in [false, true] {
            let w = World::new();
            let node = manager(&w);
            let dir = image::instances_dir(&w.data).join("vm-a");
            if by_shell {
                left_by_an_older_node(&w, "vm-a", "thr_a");
                shell_of(&w, "thr_a", "vm-a");
            } else {
                left(&w, "vm-a", "thr_a", 1);
                std::fs::remove_file(w.data.join("vm").join(KEPT_IN).join("thr_a")).unwrap();
            }
            // A folder with something in it is no file to take away: the mark stays.
            let mark = w.data.join("vm").join(KEPT_IN).join("thr_a");
            std::fs::create_dir_all(mark.join("in the way")).unwrap();
            // Stands in for a VMM left running: its command line names the folder.
            let quiet = std::process::Stdio::null;
            let mut vmm = std::process::Command::new("sh").arg("-c").arg("sleep 60; :").arg(dir.join("api.sock")).stdout(quiet()).stderr(quiet()).spawn().unwrap();
            std::fs::write(dir.join(linux::VMM_PID), format!("{}\n", vmm.id())).unwrap();
            let within = |done: &mut dyn FnMut() -> bool| {
                let began = std::time::Instant::now();
                while !done() && began.elapsed() < std::time::Duration::from_secs(10) {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
            };
            // (Its command line reads empty until it has begun, and it ends a moment after it
            // is killed.)
            within(&mut || std::fs::read(format!("/proc/{}/cmdline", vmm.id())).is_ok_and(|line| String::from_utf8_lossy(&line).contains("api.sock")));
            node.removed("thr_a");
            let mut ended = None;
            within(&mut || {
                ended = vmm.try_wait().unwrap();
                ended.is_some()
            });
            let _ = vmm.kill();
            let _ = vmm.wait();
            assert!(ended.is_some_and(|ended| ended.code().is_none()), "{by_shell}: it runs still, or was not killed");
            assert!(mark.exists() && !dir.exists(), "{by_shell}");
            assert_eq!(node.owed.threads(), ["thr_a"]);
            std::fs::remove_dir_all(&mark).unwrap();
            kept_in(&w, "thr_a");
            node.remove_leftovers();
            assert!(!node.has_mark("thr_a") && !w.data.join("vm-owed.json").exists(), "{by_shell}");
        }
    }

    /// Nor is a removed thread let out while a process of its VM's outlives its kill, nor does
    /// that VM's folder go, which alone says so: though the node starts again meanwhile, though
    /// the VM was to go already, and though the thread's shell alone says whose it is. Once
    /// the process has ended all of it goes.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_removed_thread_is_held_back_by_a_process_that_outlives_its_kill() {
        let Some(python) = linux::tests::python() else {
            eprintln!("SKIPPED: python3 is not here");
            return;
        };
        let held_back = &|how: &str, restarted: bool| {
            let w = World::new();
            let node = manager(&w);
            let dir = image::instances_dir(&w.data).join("vm-a");
            if how == "by its shell" {
                left_by_an_older_node(&w, "vm-a", "thr_a");
                shell_of(&w, "thr_a", "vm-a");
                kept_in(&w, "thr_a");
            } else {
                left(&w, "vm-a", "thr_a", 1);
            }
            if how == "owed" {
                node.owed.owe_vm("vm-a", "thr_a", false);
                node.unremoved.leave(["vm-a".to_owned()]);
            }
            let mut vmm = linux::tests::one_that_is_ending(&python, &dir);
            std::fs::write(dir.join(linux::VMM_PID), format!("{}\n", vmm.id())).unwrap();
            node.removed("thr_a");
            let node = if restarted { manager(&w) } else { node };
            node.remove_leftovers();
            let held = (node.has_mark("thr_a"), node.owed.threads(), owed::Owed::load(&w.data).threads(), dir.join(linux::VMM_PID).exists(), node.id_for("thr_a"));
            let runs = vmm.try_wait().unwrap().is_none();
            let _ = vmm.kill();
            let _ = vmm.wait();
            assert!(runs, "the premise");
            assert_eq!(held, (true, vec!["thr_a".to_owned()], vec!["thr_a".to_owned()], true, None), "{how} {restarted}");
            node.remove_leftovers();
            assert!(!node.has_mark("thr_a") && !dir.exists() && !image::meta_path(&w.data, "vm-a").exists(), "{how} {restarted}");
            assert!(!w.data.join("vm-owed.json").exists() && node.unremoved.ids().is_empty(), "{how} {restarted}");
        };
        // (At once: each waits for seconds, and does little else.)
        std::thread::scope(|all| {
            for how in ["its", "owed", "by its shell"] {
                for restarted in [false, true] {
                    all.spawn(move || held_back(how, restarted));
                }
            }
        });
    }

    /// While what is left in a removed thread's VM is waited for, no turn that starts is: a
    /// thread is kept in at once. The removed one too, and it is not let out then, though all
    /// in its VM ended meanwhile.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_turn_that_starts_waits_for_no_removed_threads_vm_to_end() {
        let Some(python) = linux::tests::python() else {
            eprintln!("SKIPPED: python3 is not here");
            return;
        };
        for key in ["thr_b", "thr_a"] {
            let w = World::new();
            let node = manager(&w);
            left(&w, "vm-a", "thr_a", 1);
            let dir = image::instances_dir(&w.data).join("vm-a");
            // One that ends as it is killed, which says that this has begun, and one that is
            // waited for.
            let mut killed = std::process::Command::new("sh").arg("-c").arg("sleep 60; :").arg(dir.join("api.sock")).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().unwrap();
            let mut ending = linux::tests::one_that_is_ending(&python, &dir);
            let began = std::time::Instant::now();
            while !std::fs::read(format!("/proc/{}/cmdline", killed.id())).is_ok_and(|line| String::from_utf8_lossy(&line).contains("api.sock")) {
                assert!(began.elapsed() < std::time::Duration::from_secs(10));
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            std::fs::write(dir.join(linux::VMM_PID), format!("{}\n{}\n", killed.id(), ending.id())).unwrap();
            let removing = std::thread::spawn({
                let node = node.clone();
                move || node.removed("thr_a")
            });
            killed.wait().unwrap();
            let free = node.settling.try_lock().is_ok();
            let kept = node.keep_in(key);
            let waited = !removing.is_finished();
            let _ = ending.kill();
            let _ = ending.wait();
            removing.join().unwrap();
            assert!(free && waited, "{key}: a turn would have waited");
            kept.unwrap();
            assert!(node.has_mark(key), "{key}");
            assert_eq!((node.has_mark("thr_a"), node.owed.threads().is_empty()), (key == "thr_a", true), "{key}");
        }
    }

    /// Nor does what outlives its kill in one VM of a removed thread's keep what runs in
    /// another from being ended.
    #[cfg(target_os = "linux")]
    #[test]
    fn each_vm_of_a_removed_threads_is_ended_though_one_before_it_does_not_end() {
        let Some(python) = linux::tests::python() else {
            eprintln!("SKIPPED: python3 is not here");
            return;
        };
        let w = World::new();
        let node = manager(&w);
        let dir = |id: &str| image::instances_dir(&w.data).join(id);
        for id in ["vm-a", "vm-b"] {
            left(&w, id, "thr_a", 1);
        }
        let mut ending = linux::tests::one_that_is_ending(&python, &dir("vm-a"));
        let quiet = std::process::Stdio::null;
        let mut runs = std::process::Command::new("sh").arg("-c").arg("sleep 60; :").arg(dir("vm-b").join("api.sock")).stdout(quiet()).stderr(quiet()).spawn().unwrap();
        let began = std::time::Instant::now();
        while !std::fs::read(format!("/proc/{}/cmdline", runs.id())).is_ok_and(|line| String::from_utf8_lossy(&line).contains("api.sock")) {
            assert!(began.elapsed() < std::time::Duration::from_secs(10));
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        for (id, pid) in [("vm-a", ending.id()), ("vm-b", runs.id())] {
            std::fs::write(dir(id).join(linux::VMM_PID), format!("{pid}\n")).unwrap();
        }
        node.removed("thr_a");
        let ended = runs.try_wait().unwrap();
        let held = (node.has_mark("thr_a"), node.owed.threads(), dir("vm-a").exists());
        let premise = ending.try_wait().unwrap().is_none();
        for one in [&mut ending, &mut runs] {
            let _ = one.kill();
            let _ = one.wait();
        }
        assert!(premise);
        assert!(ended.is_some_and(|ended| ended.code().is_none()), "it was not killed");
        assert_eq!(held, (true, vec!["thr_a".to_owned()], true));
        node.remove_leftovers();
        assert!(!node.has_mark("thr_a") && !dir("vm-a").exists() && !dir("vm-b").exists() && node.owed.threads().is_empty());
    }

    /// Nor does a turn that starts wait for the harness sessions kept of a removed thread to
    /// go, however many: with `vm` on another disk or not. The thread that is here again by
    /// then keeps those it has from there on.
    #[test]
    fn a_turn_that_starts_waits_for_no_removed_threads_sessions_to_go() {
        for linked in [false, true] {
            let w = World::new();
            let node = manager(&w);
            let store = kept_with_no_vm(&node, "thr_a").parent().unwrap().to_owned();
            for n in 0..20_000 {
                std::fs::File::create(store.join(n.to_string())).unwrap();
            }
            #[cfg(unix)]
            if linked {
                on_a_disk(&w);
            }
            #[cfg(not(unix))]
            if linked {
                continue;
            }
            let going = w.data.join("vm").join(SESSIONS_GOING);
            let any_going = || std::fs::read_dir(&going).is_ok_and(|mut entries| entries.next().is_some());
            let removing = std::thread::spawn({
                let node = node.clone();
                move || node.removed("thr_a")
            });
            let mut free = false;
            while !free && !removing.is_finished() {
                // (Its mark goes before its sessions, all with `settling` held.)
                free = !node.has_mark("thr_a") && node.settling.try_lock().is_ok() && (store.exists() || any_going());
            }
            if free {
                node.keep_in("thr_a").unwrap();
                std::fs::create_dir_all(&store).unwrap();
                std::fs::write(store.join("later"), "its own").unwrap();
            }
            let waited = !removing.is_finished();
            removing.join().unwrap();
            assert!(free && waited, "{linked}: a turn would have waited");
            assert!(node.has_mark("thr_a") && !any_going(), "{linked}");
            assert_eq!(std::fs::read_dir(&store).unwrap().map(|entry| entry.unwrap().file_name()).collect::<Vec<_>>(), ["later"], "{linked}");
        }
    }

    /// Those that a node which ended meanwhile did not get to go with what else is left.
    #[test]
    fn sessions_set_aside_by_an_earlier_run_go_with_what_is_left() {
        let w = World::new();
        let node = manager(&w);
        let store = kept_with_no_vm(&node, "thr_a").parent().unwrap().to_owned();
        let theirs = kept_with_no_vm(&node, "thr_b");
        let going = w.data.join("vm").join(SESSIONS_GOING);
        sessions::set_aside(&store, &going).unwrap();
        let again = manager(&w);
        assert!(!store.exists() && std::fs::read_dir(&going).unwrap().count() == 1, "the premise");
        again.remove_leftovers();
        assert_eq!(std::fs::read_dir(&going).unwrap().count(), 0);
        assert!(theirs.exists());
    }

    /// Whoever removes what was set aside does it alone: a thread removed meanwhile, and the
    /// loop, wait for nothing of it, and what is left then goes later.
    #[test]
    fn nobody_waits_for_another_that_removes_sessions_set_aside() {
        let w = World::new();
        let node = manager(&w);
        let store = kept_with_no_vm(&node, "thr_a").parent().unwrap().to_owned();
        let going = w.data.join("vm").join(SESSIONS_GOING);
        let count = || std::fs::read_dir(&going).unwrap().count();
        let one = node.sessions_going.lock().unwrap();
        let (tell, told) = std::sync::mpsc::channel();
        std::thread::spawn({
            let node = node.clone();
            move || {
                node.removed("thr_a");
                node.remove_leftovers();
                let _ = tell.send(());
            }
        });
        let waited = told.recv_timeout(std::time::Duration::from_secs(10)).is_err();
        assert!(!waited && !node.has_mark("thr_a") && !store.exists());
        assert_eq!(count(), 1, "left to who does it now");
        drop(one);
        node.remove_leftovers();
        assert_eq!(count(), 0);
    }

    /// A removed thread whose harness sessions could not be set aside is owed still, as the
    /// node starts again too, for nothing else may take them: they go once they can.
    #[test]
    fn a_removed_thread_is_owed_until_its_sessions_are_set_aside() {
        for (linked, restarted) in [(false, false), (false, true), (true, false), (true, true)] {
            let w = World::new();
            let node = manager(&w);
            let store = kept_with_no_vm(&node, "thr_a").parent().unwrap().to_owned();
            #[cfg(unix)]
            if linked {
                on_a_disk(&w);
            }
            #[cfg(not(unix))]
            if linked {
                continue;
            }
            // Where they are to be set aside there is a file.
            let going = w.data.join("vm").join(SESSIONS_GOING);
            std::fs::write(&going, "in the way").unwrap();
            node.removed("thr_a");
            let node = if restarted { manager(&w) } else { node };
            node.remove_leftovers();
            assert!(store.exists() && !node.has_mark("thr_a"), "{linked} {restarted}: the premise");
            assert_eq!((node.owed.threads(), owed::Owed::load(&w.data).threads()), (vec!["thr_a".to_owned()], vec!["thr_a".to_owned()]), "{linked} {restarted}");
            std::fs::remove_file(&going).unwrap();
            node.remove_leftovers();
            assert!(!store.exists() && node.owed.threads().is_empty() && !w.data.join("vm-owed.json").exists(), "{linked} {restarted}");
            assert_eq!(std::fs::read_dir(&going).unwrap().count(), 0, "{linked} {restarted}");
        }
    }

    /// That a VM's folder is not found says that nothing of it runs only where the disk it
    /// would be on is there: not while that is away, nor once it is back, though the folder
    /// was not found before.
    #[cfg(unix)]
    #[test]
    fn a_folder_not_found_on_a_disk_that_was_away_says_nothing_of_what_runs() {
        let w = World::new();
        let node = manager(&w);
        assert!(node.surely_has_no_folder("vm-a"), "no VM was ever here");
        left(&w, "vm-a", "thr_a", 1);
        std::fs::write(image::instances_dir(&w.data).join("vm-file"), "").unwrap();
        let found = || ["vm-a", "vm-file", "vm-none"].map(|id| node.surely_has_no_folder(id));
        assert_eq!(found(), [false, true, true]);
        let (disk, away) = on_a_disk(&w);
        assert_eq!(found(), [false, true, true]);
        std::fs::rename(&disk, &away).unwrap();
        assert_eq!(found(), [false; 3]);
        assert!(!node.has_ended("vm-a") && !node.has_ended("vm-none"));
        node.remove_ended("vm-a").unwrap_err();
        std::fs::rename(&away, &disk).unwrap();
        assert_eq!(found(), [false, true, true]);
        assert!(node.has_ended("vm-a") && node.has_ended("vm-none"));
        // The folder of them all by itself on one that is away.
        let (instances, aside) = (image::instances_dir(&w.data), w.at.join("aside"));
        std::fs::rename(&instances, &aside).unwrap();
        assert_eq!(found(), [true; 3], "there is none");
        link(&w.at.join("nowhere"), &instances);
        assert_eq!(found(), [false; 3]);
    }

    /// Nor where the disk goes and comes back again and again as a VM's processes are looked
    /// for: what is left is never taken for ended.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_disk_that_comes_and_goes_never_has_a_vm_taken_for_ended() {
        let w = World::new();
        let node = manager(&w);
        left(&w, "vm-a", "thr_a", 1);
        let pidfile = image::instances_dir(&w.data).join("vm-a").join(linux::VMM_PID);
        std::fs::write(&pidfile, "7\n").unwrap();
        // (What it says is not known, and that is told at once.)
        let Some(unread) = linux::tests::unreadable(&pidfile) else { return };
        let (disk, away) = on_a_disk(&w);
        let done = AtomicBool::new(false);
        let (mut wrong, mut missed, mut found) = (0, 0, 0);
        std::thread::scope(|threads| {
            threads.spawn(|| {
                while !done.load(Ordering::SeqCst) {
                    std::fs::rename(&disk, &away).unwrap();
                    std::thread::yield_now();
                    std::fs::rename(&away, &disk).unwrap();
                    std::thread::yield_now();
                }
            });
            let began = std::time::Instant::now();
            while began.elapsed() < std::time::Duration::from_secs(2) {
                wrong += usize::from(node.has_ended("vm-a"));
                match linux::reap_stale(&w.data, "vm-a") {
                    None => missed += 1,
                    Some(_) => found += 1,
                }
            }
            done.store(true, Ordering::SeqCst);
        });
        drop(unread);
        assert!(missed > 0 && found > 0, "the premise: {missed} {found}");
        assert_eq!(wrong, 0, "of {}", missed + found);
    }

    /// Nor is a VM, or a thread's shell, taken for gone where the disk goes and comes back as
    /// they are looked for: what is not found then is not known.
    #[cfg(unix)]
    #[test]
    fn a_disk_that_comes_and_goes_never_has_a_vm_or_a_shell_taken_for_gone() {
        let w = World::new();
        let node = manager(&w);
        left(&w, "vm-a", "thr_a", 1);
        shell_of(&w, "thr_a", "vm-a");
        let (disk, away) = on_a_disk(&w);
        let looks: [(&str, &dyn Fn() -> Option<bool>); 7] = [
            ("the VMs kept", &|| image::kept_ids(&w.data).ok().map(|ids| ids == ["vm-a"])),
            ("what one is", &|| match node.kept_meta("vm-a") {
                Ok(_) => Some(true),
                Err(NoMeta::Nobodys(_)) => Some(false),
                Err(NoMeta::Unread(_)) => None,
            }),
            ("its shell", &|| node.shell_names("thr_a").ok().map(|id| id.as_deref() == Some("vm-a"))),
            ("the shells", &|| node.shells().ok().map(|shells| shells.is_some_and(|(keys, _)| keys == ["thr_a"]))),
            ("its folder", &|| node.in_its_place("vm-a").ok().map(|there| there == Some(at::Kind::Dir))),
            ("whose is here", &|| node.left_keys().map(|keys| keys.contains("thr_a"))),
            // (None is said where it is there, which it may say of one it cannot look at too.)
            ("what it keeps", &|| Some(!node.has_no_folder("vm-a") && node.may_hold("thr_a", &[KEPT_IN]) && node.may_hold("thr_a", &[SHIMS]))),
        ];
        assert!(looks.iter().all(|(_, look)| look() == Some(true)), "the premise");
        std::fs::rename(&disk, &away).unwrap();
        for (what, look) in &looks[..6] {
            assert_eq!(look(), None, "{what}: away");
        }
        std::fs::rename(&away, &disk).unwrap();
        let done = AtomicBool::new(false);
        let mut told = [(0, 0, 0); 7];
        std::thread::scope(|threads| {
            threads.spawn(|| {
                while !done.load(Ordering::SeqCst) {
                    std::fs::rename(&disk, &away).unwrap();
                    std::thread::yield_now();
                    std::fs::rename(&away, &disk).unwrap();
                    std::thread::yield_now();
                }
            });
            let began = std::time::Instant::now();
            while began.elapsed() < std::time::Duration::from_secs(2) {
                for ((_, look), (found, wrong, untold)) in looks.iter().zip(&mut told) {
                    *match look() {
                        Some(true) => found,
                        Some(false) => wrong,
                        None => untold,
                    } += 1;
                }
            }
            done.store(true, Ordering::SeqCst);
        });
        assert!(told.iter().all(|(found, ..)| *found > 0) && told[..6].iter().all(|(.., untold)| *untold > 0), "the premise: {told:?}");
        assert!(told.iter().all(|(_, wrong, _)| *wrong == 0), "{told:?}");
    }

    /// So a removed thread is not let out while the disk goes and comes back, whether a VM is
    /// known to be its or its shell alone says so: a process may run in that still.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_removed_thread_is_held_back_though_the_disk_comes_and_goes() {
        for by_shell in [false, true] {
            let w = World::new();
            let node = manager(&w);
            if by_shell {
                left_by_an_older_node(&w, "vm-a", "thr_a");
                kept_in(&w, "thr_a");
            } else {
                left(&w, "vm-a", "thr_a", 1);
            }
            shell_of(&w, "thr_a", "vm-a");
            let pidfile = image::instances_dir(&w.data).join("vm-a").join(linux::VMM_PID);
            std::fs::write(&pidfile, "7\n").unwrap();
            // (What it says is not known, and that is told at once.)
            let Some(unread) = linux::tests::unreadable(&pidfile) else { return };
            let (disk, away) = on_a_disk(&w);
            node.owed.owe_thread("thr_a");
            let done = AtomicBool::new(false);
            let mut times = 0;
            std::thread::scope(|threads| {
                threads.spawn(|| {
                    while !done.load(Ordering::SeqCst) {
                        std::fs::rename(&disk, &away).unwrap();
                        std::thread::yield_now();
                        std::fs::rename(&away, &disk).unwrap();
                        std::thread::yield_now();
                    }
                });
                let began = std::time::Instant::now();
                while began.elapsed() < std::time::Duration::from_secs(2) && node.owed.has_thread("thr_a") {
                    node.settle_removed("thr_a");
                    times += 1;
                }
                done.store(true, Ordering::SeqCst);
            });
            let held = (node.owed.has_thread("thr_a"), node.has_mark("thr_a"), node.shell_names("thr_a").unwrap(), pidfile.exists());
            drop(unread);
            assert_eq!(held, (true, true, Some("vm-a".to_owned()), true), "{by_shell}: after {times}");
            std::fs::remove_file(&pidfile).unwrap();
            node.remove_leftovers();
            assert!(!node.has_mark("thr_a") && node.owed.threads().is_empty() && !pidfile.parent().unwrap().exists(), "{by_shell}");
        }
    }

    /// A VM that is still here is its thread's, though this node never loaded it: as it
    /// started the disk was away, what the VM is did not read, or its thread's shell alone
    /// says whose it is. And where whose it is cannot be told, that is said.
    #[cfg(target_os = "linux")]
    #[test]
    fn whose_the_vms_still_here_are_is_told_of_those_never_loaded_too() {
        let its = |key: &str| Some(HashSet::from([key.to_owned()]));
        let w = World::new();
        assert_eq!(manager(&w).left_keys(), Some(HashSet::new()), "no VM was ever here");
        left(&w, "vm-a", "thr_a", 1);
        let (disk, away) = on_a_disk(&w);
        std::fs::rename(&disk, &away).unwrap();
        let node = manager(&w);
        assert_eq!(node.left_keys(), None, "the disk is away");
        std::fs::rename(&away, &disk).unwrap();
        assert_eq!((node.live_keys(), node.left_keys()), (HashSet::new(), its("thr_a")));
        if let Some(unread) = linux::tests::unreadable(&image::meta_path(&w.data, "vm-a")) {
            assert_eq!(node.left_keys(), None, "what it is does not read");
            node.owed.owe_vm("vm-a", "thr_a", false);
            assert_eq!(node.left_keys(), its("thr_a"), "what is owed says so");
            drop(unread);
        }
        // Those it can be told of are, where it cannot be told of each: owed, or never loaded.
        left(&w, "vm-c", "thr_c", 1);
        left(&w, "vm-d", "thr_d", 1);
        node.owed.owe_vm("vm-a", "thr_a", false);
        if let Some(unread) = linux::tests::unreadable(&image::meta_path(&w.data, "vm-d")) {
            assert_eq!((node.left_keys(), node.left_keys_told()), (None, Err(HashSet::from(["thr_a", "thr_c"].map(str::to_owned)))));
            drop(unread);
        }
        std::fs::rename(&disk, &away).unwrap();
        assert_eq!((node.left_keys(), node.left_keys_told()), (None, Err(HashSet::from(["thr_a".to_owned()]))), "the disk is away");

        let w = World::new();
        let node = manager(&w);
        left_by_an_older_node(&w, "vm-b", "thr_a");
        node.unremoved.leave(["vm-b".to_owned()]);
        assert_eq!(node.left_keys(), Some(HashSet::new()), "nothing trusted says whose it is");
        shell_of(&w, "thr_b", "vm-b");
        assert_eq!(node.left_keys(), its("thr_b"));
        // That is told too where what another is does not read.
        left(&w, "vm-d", "thr_d", 1);
        if let Some(unread) = linux::tests::unreadable(&image::meta_path(&w.data, "vm-d")) {
            assert_eq!((node.left_keys(), node.left_keys_told()), (None, Err(HashSet::from(["thr_b".to_owned()]))));
            drop(unread);
        }

        // So are those of the VMs loaded, though the disk went away since.
        let w = World::new();
        left(&w, "vm-a", "thr_a", 1);
        let node = manager(&w);
        let (disk, away) = on_a_disk(&w);
        assert_eq!((node.live_keys(), node.left_keys()), (HashSet::from(["thr_a".to_owned()]), its("thr_a")));
        std::fs::rename(&disk, &away).unwrap();
        assert_eq!((node.left_keys(), node.left_keys_told()), (None, Err(HashSet::from(["thr_a".to_owned()]))), "the disk is away");
    }

    /// Something else in the place of who is isolated is as a disk that is away: a thread
    /// removed meanwhile is let out once that is put back, though the node started again and
    /// kept the others in by their shells.
    #[cfg(unix)]
    #[test]
    fn a_thread_removed_while_who_is_kept_in_is_elsewhere_is_let_out_once_that_is_back() {
        for (away_first, restarted) in [(false, false), (false, true), (true, true)] {
            let w = World::new();
            for (id, key) in [("vm-a", "thr_a"), ("vm-b", "thr_b")] {
                left(&w, id, key, 1);
                shell_of(&w, key, id);
            }
            let vm = w.data.join("vm");
            let (at, elsewhere) = (vm.join(KEPT_IN), w.at.join("elsewhere"));
            let swap = |out: bool| {
                if out {
                    std::fs::rename(&at, &elsewhere).unwrap();
                    link(&elsewhere, &at);
                } else {
                    std::fs::remove_file(&at).unwrap();
                    std::fs::rename(&elsewhere, &at).unwrap();
                }
            };
            // (Neither VM is loaded: that it is would hold the thread back by itself.)
            let (disk, away) = on_a_disk(&w);
            std::fs::rename(&disk, &away).unwrap();
            let mut node = manager(&w);
            if away_first {
                node.removed("thr_a");
            }
            std::fs::rename(&away, &disk).unwrap();
            swap(true);
            if !away_first {
                node.removed("thr_a");
            }
            if restarted {
                node = manager(&w);
                assert!(node.id_for("thr_a").is_none() && node.id_for("thr_b").is_some(), "the premise");
            }
            node.remove_leftovers();
            assert_eq!((node.owed.threads(), owed::Owed::load(&w.data).threads()), (vec!["thr_a".to_owned()], vec!["thr_a".to_owned()]), "{away_first} {restarted}");
            assert!(elsewhere.join("thr_a").exists());
            assert!(node.shim_at("thr_a").unwrap().exists(), "all there may be to say so: {away_first} {restarted}");
            swap(false);
            assert!(node.has_mark("thr_a"), "the premise");
            node.remove_leftovers();
            assert!(!node.has_mark("thr_a") && node.has_mark("thr_b") && !node.shim_at("thr_a").unwrap().exists(), "{away_first} {restarted}");
            assert!(!w.data.join("vm-owed.json").exists() && !image::instances_dir(&w.data).join("vm-a").exists());
            let again = manager(&w);
            assert_eq!((again.live_keys(), isolated_keys_at(&w.data).unwrap()), (HashSet::from(["thr_b".to_owned()]), HashSet::from(["thr_b".to_owned()])));
        }
    }

    /// A VM stopped while its disk was away that would not go before its thread had another:
    /// what that one has is later, and what it leaves as it stops in turn is what is kept.
    #[cfg(unix)]
    #[tokio::test]
    async fn an_earlier_vm_that_goes_late_takes_no_later_ones_sessions() {
        let w = World::new();
        for (id, started_at) in [("vm-old", 1), ("vm-new", 2)] {
            left(&w, id, "thr_a", started_at);
            has(&w, id, sessions::CODEX, id);
        }
        has(&w, "vm-old", sessions::PI, "vm-old");
        shell_of(&w, "thr_a", "vm-new");
        owed::Owed::load(&w.data).owe_vm("vm-old", "thr_a", true);
        let node = manager(&w);
        assert_eq!(node.id_for("thr_a").as_deref(), Some("vm-new"));
        assert!(!image::instances_dir(&w.data).join("vm-old").exists() && !w.data.join("vm-owed.json").exists());
        let kept = |kept: &str| std::fs::read_to_string(node.sessions_at("thr_a").unwrap().join(kept).join("s.jsonl")).ok();
        assert_eq!([sessions::CODEX, sessions::PI].map(kept), [None, Some("vm-old".to_owned())], "only what the later one has none of");
        has(&w, "vm-new", sessions::PI, "vm-new");
        let (disk, away) = on_a_disk(&w);
        std::fs::rename(&disk, &away).unwrap();
        assert!(node.stop_for("thr_a").await.unwrap());
        std::fs::rename(&away, &disk).unwrap();
        node.remove_leftovers();
        assert_eq!([sessions::CODEX, sessions::PI].map(kept), ["vm-new"; 2].map(|says| Some(says.to_owned())));
    }

    /// Of several, each harness's sessions of the latest that has any are kept, whatever
    /// they are called.
    #[test]
    fn of_several_vms_that_go_late_the_latest_ones_sessions_are_kept() {
        let w = World::new();
        let node = manager(&w);
        for (id, started_at) in [("vm-m", 1), ("vm-a", 2), ("vm-z", 3)] {
            left(&w, id, "thr_a", started_at);
            has(&w, id, sessions::CODEX, id);
            if id != "vm-z" {
                has(&w, id, sessions::PI, id);
            }
            node.owed.owe_vm(id, "thr_a", true);
        }
        // (It had one more since, that is gone.)
        node.owed.followed("thr_a", "vm-gone");
        node.remove_leftovers();
        let kept = |kept: &str| std::fs::read_to_string(node.sessions_at("thr_a").unwrap().join(kept).join("s.jsonl")).ok();
        assert_eq!([sessions::CODEX, sessions::PI].map(kept), ["vm-z", "vm-a"].map(|says| Some(says.to_owned())));
        assert!(node.owed.vm_ids().is_empty() && node.unremoved.ids().is_empty());
    }

    /// Sessions that would not be taken out are asked for again, and the VM's folder stays
    /// that long; not for ever.
    #[test]
    fn a_vm_whose_sessions_would_not_be_taken_out_stays_a_while() {
        for ends in [true, false] {
            let w = World::new();
            let node = manager(&w);
            for (id, started_at) in [("vm-a", 1), ("vm-b", 2)] {
                left(&w, id, "thr_a", started_at);
                has(&w, id, sessions::CODEX, id);
                node.owed.owe_vm(id, "thr_a", true);
            }
            // A file is where every thread's are kept.
            let all = w.data.join("vm").join(SESSIONS_DIR);
            std::fs::write(&all, "").unwrap();
            let there = || ["vm-a", "vm-b"].map(|id| image::instances_dir(&w.data).join(id).exists());
            for _ in 1..SESSIONS_TRIES {
                node.remove_leftovers();
                assert_eq!(there(), [true, true], "the earlier one waits for the later");
            }
            if ends {
                std::fs::remove_file(&all).unwrap();
                node.remove_leftovers();
                assert_eq!(std::fs::read_to_string(all.join("thr_a").join(sessions::CODEX).join("s.jsonl")).unwrap(), "vm-b");
            } else {
                node.remove_leftovers();
                assert_eq!(there(), [true, false], "the earlier one is asked for as often, from then on");
                (1..SESSIONS_TRIES).for_each(|_| node.remove_leftovers());
            }
            assert_eq!(there(), [false, false], "{ends}");
            assert!(!w.data.join("vm-owed.json").exists());
        }
    }

    /// A thread let out, or removed, before its VM's stop is kept in mind has nothing of
    /// that VM kept either.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_vm_stopped_as_its_thread_was_let_out_keeps_nothing() {
        for removed in [false, true] {
            let w = World::new();
            left(&w, "vm-a", "thr_a", 1);
            has(&w, "vm-a", sessions::CODEX, "vm-a");
            let node = manager(&w);
            let (disk, away) = on_a_disk(&w);
            std::fs::rename(&disk, &away).unwrap();
            if removed {
                node.removed("thr_a");
            } else {
                node.let_out("thr_a").unwrap();
            }
            assert!(node.stop_for("thr_a").await.unwrap());
            assert!(!node.owed.vm("vm-a").unwrap().keep, "{removed}");
            std::fs::rename(&away, &disk).unwrap();
            node.remove_leftovers();
            assert!(!node.sessions_at("thr_a").unwrap().exists() && !w.data.join("vm-owed.json").exists(), "{removed}");
        }
    }

    /// An earlier VM than its thread's last goes as the node starts, though what is owed does
    /// not read then: that its thread is kept in still asks nothing of that.
    #[cfg(unix)]
    #[test]
    fn an_earlier_vm_goes_though_what_is_owed_is_not_read() {
        use std::os::unix::fs::PermissionsExt;
        let w = World::new();
        left(&w, "vm-a", "thr_a", 1);
        has(&w, "vm-a", sessions::CODEX, "vm-a");
        shell_of(&w, "thr_a", "vm-last");
        owed::Owed::load(&w.data).owe_thread("thr_b");
        let at = w.data.join("vm-owed.json");
        let readable = |mode| std::fs::set_permissions(&at, std::fs::Permissions::from_mode(mode)).unwrap();
        readable(0o000);
        if std::fs::read(&at).is_ok() {
            eprintln!("not looked at: root reads it all the same");
            return;
        }
        let node = manager(&w);
        assert!(node.id_for("thr_a").is_none() && node.has_mark("thr_a"));
        assert!(!image::instances_dir(&w.data).join("vm-a").exists());
        assert!(node.sessions_at("thr_a").unwrap().join(sessions::CODEX).join("s.jsonl").exists());
        readable(0o600);
        assert_eq!(owed::Owed::load(&w.data).threads(), ["thr_b"]);
    }

    /// A VM that was to go, and was loaded for that did not read as the node started, is its
    /// thread's again: it stays once that reads.
    #[cfg(unix)]
    #[test]
    fn a_vm_loaded_before_it_was_known_to_go_stays() {
        use std::os::unix::fs::PermissionsExt;
        let w = World::new();
        left(&w, "vm-a", "thr_a", 1);
        owed::Owed::load(&w.data).owe_vm("vm-a", "thr_a", true);
        let at = w.data.join("vm-owed.json");
        let readable = |mode| std::fs::set_permissions(&at, std::fs::Permissions::from_mode(mode)).unwrap();
        readable(0o000);
        if std::fs::read(&at).is_ok() {
            eprintln!("not looked at: root reads it all the same");
            return;
        }
        let node = manager(&w);
        assert_eq!(node.id_for("thr_a").as_deref(), Some("vm-a"), "the premise");
        node.keep_in("thr_a").unwrap_err();
        node.remove_leftovers();
        readable(0o600);
        node.remove_leftovers();
        assert!(!at.exists() && node.unremoved.ids().is_empty());
        node.keep_in("thr_a").unwrap();
        assert_eq!(manager(&w).id_for("thr_a").as_deref(), Some("vm-a"));
    }

    /// As [`manager`], of a machine that gives its threads VMs.
    #[cfg(unix)]
    fn that_gives_vms(w: &World) -> Arc<VmManager> {
        let node = VmManager::new(&w.data, Arc::new(mock::MockDriver::new()), Arc::new(config::SystemClock), "pill-node".into());
        node.set_overlay_formatter(None);
        node.set_for_check();
        let mut probe = node.probe.write().unwrap();
        (probe.available, probe.reason) = (true, None);
        drop(probe);
        node
    }

    /// Thread `key` is given its next VM.
    #[cfg(unix)]
    fn next_vm(w: &World, node: &VmManager, key: &str) -> String {
        node.assign(&Isolation { key: key.into(), compartment: None, label: "a".into(), network: None }, &w.project).unwrap()
    }

    /// Stands in for a VMM an earlier run of the node left running in VM `id`: its command line
    /// names the folder. It is ended with the test.
    #[cfg(target_os = "linux")]
    struct LeftRunning(std::process::Child);

    #[cfg(target_os = "linux")]
    impl LeftRunning {
        fn of(w: &World, id: &str) -> Self {
            let dir = image::instances_dir(&w.data).join(id);
            let quiet = std::process::Stdio::null;
            let vmm = Self(std::process::Command::new("sh").arg("-c").arg("sleep 60; :").arg(dir.join("api.sock")).stdout(quiet()).stderr(quiet()).spawn().unwrap());
            std::fs::write(dir.join(linux::VMM_PID), format!("{}\n", vmm.0.id())).unwrap();
            // (Its command line reads empty until it has begun.)
            let began = std::time::Instant::now();
            while !std::fs::read(format!("/proc/{}/cmdline", vmm.0.id())).is_ok_and(|line| String::from_utf8_lossy(&line).contains("api.sock")) {
                assert!(began.elapsed() < std::time::Duration::from_secs(10));
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            vmm
        }

        fn runs(&mut self) -> bool {
            self.0.try_wait().unwrap().is_none()
        }
    }

    #[cfg(target_os = "linux")]
    impl Drop for LeftRunning {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    /// A VM the node never loaded, for its disk was away as it started, has what was left
    /// running in it ended once the disk is back: before its thread has another, and a minute
    /// later where the thread has none. Nothing of it goes for that.
    #[cfg(target_os = "linux")]
    #[test]
    fn what_was_left_running_on_a_disk_that_was_away_is_ended_once_it_is_back() {
        let w = World::new();
        left(&w, "vm-a", "thr_a", 1);
        left(&w, "vm-b", "thr_b", 1);
        forge(&w, "vm-nobodys", "thr_b");
        let [mut a, mut b, mut nobodys] = ["vm-a", "vm-b", "vm-nobodys"].map(|id| LeftRunning::of(&w, id));
        let (disk, away) = on_a_disk(&w);
        std::fs::rename(&disk, &away).unwrap();
        let node = that_gives_vms(&w);
        node.remove_leftovers();
        std::fs::rename(&away, &disk).unwrap();
        assert!(node.id_for("thr_a").is_none() && a.runs() && b.runs() && nobodys.runs(), "the premise");
        let next = next_vm(&w, &node, "thr_a");
        assert_eq!((a.runs(), b.runs(), nobodys.runs()), (false, true, false), "its own, and what may be");
        node.remove_leftovers();
        assert!(!b.runs());
        for id in ["vm-a", "vm-b", "vm-nobodys", &next] {
            assert!(image::instances_dir(&w.data).join(id).exists(), "{id}");
        }
        assert_eq!(*node.reaped.lock().unwrap(), ["vm-a", "vm-b", "vm-nobodys"].map(str::to_owned).into());
    }

    /// While something may run in an earlier VM that is a thread's, or may be, the thread is
    /// given no other: whether the node never loaded that one, or it is to go. No other
    /// thread waits for it where it reads whose it is.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_thread_is_given_no_vm_beside_one_that_may_run_still() {
        #[derive(Clone, Copy, Debug, PartialEq)]
        enum Earlier {
            NeverLoaded,
            Nobodys,
            Owed,
            Unremoved,
        }
        for earlier in [Earlier::NeverLoaded, Earlier::Nobodys, Earlier::Owed, Earlier::Unremoved] {
            for named in ["a pidfile", "a record"] {
                let w = World::new();
                left(&w, "vm-b", "thr_b", 1);
                if earlier == Earlier::Nobodys {
                    forge(&w, "vm-a", "thr_b");
                } else {
                    left(&w, "vm-a", "thr_a", 1);
                }
                let (disk, away) = on_a_disk(&w);
                std::fs::rename(&disk, &away).unwrap();
                let node = that_gives_vms(&w);
                std::fs::rename(&away, &disk).unwrap();
                match earlier {
                    Earlier::NeverLoaded | Earlier::Nobodys => {}
                    Earlier::Owed => node.owed.owe_vm("vm-a", "thr_a", false),
                    Earlier::Unremoved => node.unremoved.leave(["vm-a".to_owned()]),
                }
                assert!(node.id_for("thr_a").is_none() && node.id_for("thr_b").is_none(), "the premise");
                let instances = image::instances_dir(&w.data);
                let at = if named == "a record" { image::pids_path(&w.data, "vm-a") } else { instances.join("vm-a").join(linux::VMM_PID) };
                std::fs::write(&at, "7\n").unwrap();
                let Some(unread) = linux::tests::unreadable(&at) else { return };
                let assign = |key: &str| node.assign(&Isolation { key: key.into(), compartment: None, label: "a".into(), network: None }, &w.project);
                let there = || std::fs::read_dir(&instances).unwrap().count();
                assert_eq!(assign("thr_a"), Err(EARLIER_VM_RUNS.to_owned()), "{earlier:?}, {named}");
                assert!(node.id_for("thr_a").is_none() && there() == 2, "{earlier:?}, {named}: one was made");
                // (Nothing says that what is nobody's is not this one's.)
                let other = assign("thr_b");
                assert_eq!(other.is_ok(), earlier != Earlier::Nobodys, "{earlier:?}, {named}: {other:?}");
                drop(unread);
                let next = assign("thr_a").unwrap();
                assert!(instances.join(next).exists(), "{earlier:?}, {named}");
            }
        }
    }

    /// Nor does it go on on the machine beside one: a thread kept in, or of which a VM is here
    /// still. One that nothing says had a VM does, though whose one there is cannot be told, or
    /// the disk they are on is away.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_thread_is_not_let_out_beside_a_vm_of_its_that_may_run_still() {
        let refused = || Err(EARLIER_VM_RUNS.to_owned());
        let w = World::new();
        let node = manager(&w);
        left(&w, "vm-a", "thr_a", 1);
        std::fs::remove_file(w.data.join("vm").join(KEPT_IN).join("thr_a")).unwrap();
        forge(&w, "vm-b", "thr_b");
        let pids = ["vm-a", "vm-b"].map(|id| image::instances_dir(&w.data).join(id).join(linux::VMM_PID));
        pids.iter().for_each(|at| std::fs::write(at, "7\n").unwrap());
        let [Some(unread), Some(nobodys)] = pids.each_ref().map(|at| linux::tests::unreadable(at)) else { return };
        assert_eq!((node.is_kept_in("thr_a"), node.end_before_out("thr_a")), (false, refused()), "its VM says so alone");
        assert_eq!(node.end_before_out("thr_never"), Ok(()));
        node.keep_in("thr_in").unwrap();
        assert_eq!(node.end_before_out("thr_in"), refused(), "the one that is nobody's may be its");

        let (disk, away) = on_a_disk(&w);
        std::fs::rename(&disk, &away).unwrap();
        assert!(node.is_kept_in("thr_new"), "the premise");
        assert_eq!(node.end_before_out("thr_new"), Ok(()));
        node.owed.owe_vm("vm-a", "thr_a", false);
        assert_eq!(node.end_before_out("thr_a"), Err(EARLIER_VM_AWAY.to_owned()), "what is owed says so");
        assert_eq!(node.end_before_out("thr_new"), Ok(()), "another's");
        std::fs::rename(&away, &disk).unwrap();
        drop((unread, nobodys));
        assert_eq!(["thr_a", "thr_in"].map(|key| node.end_before_out(key)), [Ok(()), Ok(())]);
    }

    /// Nor does it where whose another VM is does not read just now, by what is kept of that or
    /// by a thread's shell: its own may run still. Where nothing runs in any that may be its, no
    /// thread is held back by that.
    #[cfg(target_os = "linux")]
    #[test]
    fn what_another_vm_is_not_reading_lets_no_thread_out_beside_its_own() {
        for by_shell in [false, true] {
            let w = World::new();
            let node = manager(&w);
            left(&w, "vm-a", "thr_a", 1);
            let another = if by_shell {
                forge(&w, "vm-b", "thr_b");
                node.unremoved.leave(["vm-b".to_owned()]);
                shell_of(&w, "thr_b", "vm-b");
                w.data.join("vm").join(SHIMS).join("thr_b").join(SHIM)
            } else {
                left(&w, "vm-b", "thr_b", 1);
                image::meta_path(&w.data, "vm-b")
            };
            for key in ["thr_a", "thr_b"] {
                let _ = std::fs::remove_file(w.data.join("vm").join(KEPT_IN).join(key));
            }
            let pid = image::instances_dir(&w.data).join("vm-a").join(linux::VMM_PID);
            std::fs::write(&pid, "7\n").unwrap();
            let [Some(runs), Some(unread)] = [&pid, &another].map(|at| linux::tests::unreadable(at)) else { return };
            assert!(node.left_keys().is_none() && !node.is_kept_in("thr_a"), "the premise, {by_shell}");
            assert_eq!(node.end_before_out("thr_a"), Err(EARLIER_VM_RUNS.to_owned()), "{by_shell}");
            assert_eq!(node.end_before_out("thr_never"), Ok(()), "{by_shell}");
            drop(runs);
            assert_eq!(node.end_before_out("thr_a"), Ok(()), "{by_shell}: all in its own has ended");
            assert!(node.left_keys().is_none(), "{by_shell}");
            drop(unread);
        }
    }

    /// Nor does one whose shell alone says that it had a VM, while one that is nobody's may be
    /// that: also where something else is in the place of who is kept in, which says it of every
    /// thread. One with no shell goes on.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_threads_shell_says_that_it_may_have_a_vm_still() {
        for other in [false, true] {
            let w = World::new();
            let node = manager(&w);
            forge(&w, "vm-a", "thr_b");
            node.write_shim("thr_a", "vm-a").unwrap();
            let kept = w.data.join("vm").join(KEPT_IN);
            if other { std::fs::write(&kept, "") } else { std::fs::create_dir_all(&kept) }.unwrap();
            let pid = image::instances_dir(&w.data).join("vm-a").join(linux::VMM_PID);
            std::fs::write(&pid, "7\n").unwrap();
            let Some(runs) = linux::tests::unreadable(&pid) else { return };
            assert_eq!((kept_in_is_other(&w.data.join("vm")), node.left_keys()), (other, Some(HashSet::new())), "the premise");
            assert_eq!(node.end_before_out("thr_a"), Err(EARLIER_VM_RUNS.to_owned()), "{other}");
            assert_eq!(node.end_before_out("thr_never"), Ok(()), "{other}");
            drop(runs);
            assert_eq!(node.end_before_out("thr_a"), Ok(()), "{other}");
        }
    }

    /// Nor is any given one where which VMs are there already cannot be told.
    #[cfg(unix)]
    #[test]
    fn a_thread_is_given_no_vm_where_those_there_cannot_be_looked_through() {
        let w = World::new();
        let node = that_gives_vms(&w);
        let meta = image::meta_dir(&w.data);
        let _ = std::fs::remove_dir(&meta);
        std::fs::create_dir_all(image::instances_dir(&w.data)).unwrap();
        std::fs::write(&meta, "").unwrap();
        let why = node.assign(&Isolation { key: "thr_a".into(), compartment: None, label: "a".into(), network: None }, &w.project).unwrap_err();
        assert!(why.starts_with("the VMs there already could not be looked through"), "{why}");
        assert_eq!(std::fs::read_dir(image::instances_dir(&w.data)).unwrap().count(), 0, "one was made");
        node.remove_leftovers();
        std::fs::remove_file(&meta).unwrap();
        next_vm(&w, &node, "thr_a");
    }

    /// A removed thread whose shell is gone is held back by what may run in a VM of which
    /// nothing says whose it is, as where its shell does not read; and only until that ended.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_removed_thread_with_no_shell_waits_for_what_may_run_in_a_vm_that_is_nobodys() {
        let w = World::new();
        let node = manager(&w);
        kept_in(&w, "thr_a");
        assert!(matches!(node.shell_names("thr_a"), Ok(None)), "the premise");
        forge(&w, "vm-a", "thr_b");
        let dir = image::instances_dir(&w.data).join("vm-a");
        std::fs::write(dir.join(linux::VMM_PID), "7\n").unwrap();
        let Some(unread) = linux::tests::unreadable(&dir.join(linux::VMM_PID)) else { return };
        node.removed("thr_a");
        (0..HELD_TRIES + 2).for_each(|_| node.remove_leftovers());
        assert!(node.has_mark("thr_a") && node.owed.has_thread("thr_a"), "what runs there is not known");
        drop(unread);
        let mut vmm = LeftRunning::of(&w, "vm-a");
        node.remove_leftovers();
        assert!(!vmm.runs() && !node.has_mark("thr_a") && !w.data.join("vm-owed.json").exists());
        assert!(dir.exists(), "nothing says that it is the thread's");
    }

    /// What is in the place of a folder that something went from is never waited for, and a
    /// link there is followed, where it leads to a folder.
    #[cfg(unix)]
    #[test]
    fn what_went_is_made_sure_of_in_a_folder_alone() {
        use std::os::unix::ffi::OsStrExt;
        let w = World::new();
        let node = manager(&w);
        let at = w.data.join("vm").join(SESSIONS_GOING);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        let _ = std::fs::remove_dir(&at);
        let gone = || {
            let (node, (told, tells)) = (node.clone(), std::sync::mpsc::channel());
            std::thread::spawn(move || told.send(node.keep_gone(&[SESSIONS_GOING]).is_ok()));
            tells.recv_timeout(std::time::Duration::from_secs(10)).expect("it waits without end")
        };
        assert!(gone(), "none was ever made");
        std::fs::create_dir(&at).unwrap();
        assert!(gone());
        std::fs::remove_dir(&at).unwrap();
        let (pipe, elsewhere) = (w.at.join("pipe"), w.at.join("elsewhere"));
        let pipe_at = |at: &Path| {
            let path = std::ffi::CString::new(at.as_os_str().as_bytes()).unwrap();
            // SAFETY: a NUL-terminated path.
            assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);
        };
        pipe_at(&at);
        assert!(!gone(), "a pipe is no folder");
        std::fs::remove_file(&at).unwrap();
        pipe_at(&pipe);
        std::fs::create_dir(&elsewhere).unwrap();
        for (leads, sure) in [(&elsewhere, true), (&pipe, false), (&w.at.join("away"), false)] {
            link(leads, &at);
            assert_eq!(gone(), sure, "{}", leads.display());
            std::fs::remove_file(&at).unwrap();
        }
    }

    /// A VM found as it is being made is the node's own: what runs in it goes on.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_vm_being_made_is_never_taken_for_one_left() {
        let w = World::new();
        let node = manager(&w);
        let making = node.assigning.lock().unwrap();
        let meta = left(&w, "vm-a", "thr_a", 1);
        let mut vmm = LeftRunning::of(&w, "vm-a");
        std::thread::scope(|threads| {
            let looks = threads.spawn(|| node.remove_leftovers());
            std::thread::sleep(std::time::Duration::from_millis(300));
            assert!(!looks.is_finished(), "it waits for that");
            let dir = image::instances_dir(&w.data).join("vm-a");
            node.vms.lock().unwrap().insert("vm-a".into(), Arc::new(VmManager::vm(meta, dir, 0)));
            drop(making);
        });
        assert!(vmm.runs() && node.reaped.lock().unwrap().is_empty());
    }

    /// What may say that a VM is a removed thread's, and never reads, holds the thread back
    /// only so long; and while anything runs in a VM that may be its, or that cannot be told,
    /// for as long as that is so.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_removed_thread_is_let_out_though_what_may_be_its_never_reads() {
        let w = World::new();
        let node = manager(&w);
        // Its shell is a link, which is never followed; of the VM there nothing is kept.
        kept_in(&w, "thr_a");
        let elsewhere = w.at.join("elsewhere");
        std::fs::create_dir(&elsewhere).unwrap();
        std::fs::write(elsewhere.join(SHIM), "theirs").unwrap();
        let shims = w.data.join("vm").join(SHIMS);
        std::fs::create_dir_all(&shims).unwrap();
        link(&elsewhere, &shims.join("thr_a"));
        assert!(node.shell_names("thr_a").is_err(), "the premise");
        forge(&w, "vm-a", "thr_b");
        let dir = image::instances_dir(&w.data).join("vm-a");
        std::fs::write(dir.join(linux::VMM_PID), "7\n").unwrap();
        // (What it says is not known, and that is told at once.)
        let Some(unread) = linux::tests::unreadable(&dir.join(linux::VMM_PID)) else { return };
        node.removed("thr_a");
        (0..HELD_TRIES + 2).for_each(|_| node.remove_leftovers());
        assert!(node.has_mark("thr_a") && node.owed.has_thread("thr_a"), "what runs there is not known");
        drop(unread);
        let mut vmm = LeftRunning::of(&w, "vm-a");
        node.remove_leftovers();
        assert!(!vmm.runs() && node.has_mark("thr_a"));
        (2..HELD_TRIES).for_each(|_| node.remove_leftovers());
        assert!(node.has_mark("thr_a") && node.owed.has_thread("thr_a"), "it may read yet");
        node.remove_leftovers();
        assert!(!node.has_mark("thr_a") && !w.data.join("vm-owed.json").exists());
        assert!(std::fs::symlink_metadata(shims.join("thr_a")).is_err());
        assert_eq!(std::fs::read_to_string(elsewhere.join(SHIM)).unwrap(), "theirs");
        assert!(dir.exists(), "nothing says that it is the thread's");
    }

    /// So it is where what a VM is never reads. Should that be the thread's after all, it goes
    /// once it reads, and is not its again though it is kept in by then.
    #[cfg(unix)]
    #[test]
    fn a_vm_that_read_too_late_is_not_its_removed_threads_again() {
        use std::os::unix::fs::PermissionsExt;
        let w = World::new();
        let node = manager(&w);
        left(&w, "vm-a", "thr_a", 1);
        has(&w, "vm-a", sessions::CODEX, "vm-a");
        let meta = image::meta_path(&w.data, "vm-a");
        let readable = |mode| std::fs::set_permissions(&meta, std::fs::Permissions::from_mode(mode)).unwrap();
        readable(0o000);
        if std::fs::read(&meta).is_ok() {
            eprintln!("not looked at: root reads it all the same");
            return;
        }
        node.removed("thr_a");
        (2..HELD_TRIES).for_each(|_| node.remove_leftovers());
        assert!(node.has_mark("thr_a"), "it may read yet");
        node.remove_leftovers();
        assert!(!node.has_mark("thr_a") && !w.data.join("vm-owed.json").exists());
        node.keep_in("thr_a").unwrap();
        readable(0o600);
        let again = manager(&w);
        assert!(again.id_for("thr_a").is_none() && !meta.exists());
        assert!(!again.sessions_at("thr_a").unwrap().exists());
    }

    /// A VM stopped while its disk was away gives its thread's next its sessions, though what
    /// is owed did not read as the node started, and nobody looked at it since.
    #[cfg(unix)]
    #[test]
    fn a_threads_next_vm_has_the_sessions_of_one_owed_where_that_did_not_read() {
        use std::os::unix::fs::PermissionsExt;
        let w = World::new();
        left(&w, "vm-a", "thr_a", 1);
        has(&w, "vm-a", sessions::CODEX, "vm-a");
        owed::Owed::load(&w.data).owe_vm("vm-a", "thr_a", true);
        let at = w.data.join("vm-owed.json");
        let readable = |mode| std::fs::set_permissions(&at, std::fs::Permissions::from_mode(mode)).unwrap();
        readable(0o000);
        if std::fs::read(&at).is_ok() {
            eprintln!("not looked at: root reads it all the same");
            return;
        }
        let (disk, away) = on_a_disk(&w);
        std::fs::rename(&disk, &away).unwrap();
        let node = that_gives_vms(&w);
        std::fs::rename(&away, &disk).unwrap();
        readable(0o600);
        let next = next_vm(&w, &node, "thr_a");
        let instances = image::instances_dir(&w.data);
        assert!(!instances.join("vm-a").exists() && !at.exists());
        assert_eq!(std::fs::read_to_string(instances.join(next).join("tmp").join(sessions::CODEX).join("s.jsonl")).unwrap(), "vm-a");
    }

    /// The VM a node loads is later than those of its thread that are to go, though the one
    /// that made it ended before it kept that.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_vm_loaded_is_later_than_those_that_are_to_go() {
        let w = World::new();
        left(&w, "vm-old", "thr_a", 1);
        left(&w, "vm-new", "thr_a", 2);
        shell_of(&w, "thr_a", "vm-new");
        owed::Owed::load(&w.data).owe_vm("vm-old", "thr_a", true);
        let pidfile = image::instances_dir(&w.data).join("vm-old").join(linux::VMM_PID);
        std::fs::write(&pidfile, "7\n").unwrap();
        // (Nothing of it goes while what runs in it is not known.)
        let Some(_unread) = linux::tests::unreadable(&pidfile) else { return };
        let node = manager(&w);
        assert_eq!(node.id_for("thr_a").as_deref(), Some("vm-new"), "the premise");
        assert!(node.owed.vm("vm-old").unwrap().followed && owed::Owed::load(&w.data).vm("vm-old").unwrap().followed);
    }

    /// What went is owed until that is sure to outlive a loss of power: here a folder it was in
    /// cannot be opened to ask for that.
    #[cfg(unix)]
    #[test]
    fn what_went_is_owed_until_it_is_sure_to_stay_gone() {
        use std::os::unix::fs::PermissionsExt;
        let w = World::new();
        let node = manager(&w);
        let vm = w.data.join("vm");
        let going = vm.join(SESSIONS_GOING);
        for dir in [&going, &vm.join(SHIMS), &vm.join(KEPT_IN), &image::meta_dir(&w.data), &image::instances_dir(&w.data)] {
            std::fs::create_dir_all(dir).unwrap();
        }
        let opens = |dir: &Path, mode| std::fs::set_permissions(dir, std::fs::Permissions::from_mode(mode)).unwrap();
        opens(&going, 0o300);
        if std::fs::read_dir(&going).is_ok() {
            eprintln!("not looked at: root opens it all the same");
            return;
        }
        kept_in(&w, "thr_a");
        node.removed("thr_a");
        assert!(!node.has_mark("thr_a"), "the premise");
        assert_eq!(owed::Owed::load(&w.data).threads(), ["thr_a"]);
        opens(&going, 0o700);
        node.remove_leftovers();
        assert!(node.owed.threads().is_empty() && !w.data.join("vm-owed.json").exists());
        // And so of a VM.
        for dir in [image::meta_dir(&w.data), image::instances_dir(&w.data)] {
            node.owed.owe_vm("vm-a", "thr_b", false);
            node.unremoved.leave(["vm-a".to_owned()]);
            opens(&dir, 0o300);
            node.went(node.unremoved.removing("vm-a").unwrap_or_else(|| node.unremoved.again("vm-a").taken()));
            assert_eq!(owed::Owed::load(&w.data).vm_ids(), ["vm-a"], "{}", dir.display());
            opens(&dir, 0o700);
            node.remove_leftovers();
            assert!(node.owed.vm_ids().is_empty() && !w.data.join("vm-owed.json").exists() && node.unremoved.ids().is_empty());
        }
    }

    /// A VM that no folder says is its thread's, and that waits for the next start to say
    /// whether it was let out, has it kept as the thread is, before its shell goes: with that
    /// left by a node that ended there, and who is kept in lost, its sessions are not its again.
    #[cfg(unix)]
    #[test]
    fn a_thread_let_out_has_nothing_of_a_vm_that_waits_to_be_told_of() {
        let w = World::new();
        let node = manager(&w);
        node.keep_in("thr_a").unwrap();
        node.write_shim("thr_a", "vm-a").unwrap();
        left_by_an_older_node(&w, "vm-a", "thr_a");
        let out = w.data.join("vm").join(LET_OUT);
        link(&out, &out);
        let node = manager(&w);
        assert_eq!(*node.undecided.lock().unwrap(), ["vm-a"], "the premise");
        std::fs::remove_file(&out).unwrap();
        node.let_out("thr_b").unwrap();
        assert!(!node.let_out_at("vm-a", "thr_b").exists(), "it is not that one's");
        node.let_out("thr_a").unwrap();
        assert!(node.let_out_at("vm-a", "thr_a").exists() && !node.shim_at("thr_a").unwrap().exists());
        shell_of(&w, "thr_a", "vm-a");
        std::fs::remove_dir_all(w.data.join("vm").join(KEPT_IN)).unwrap();
        let again = manager(&w);
        assert!(again.is_kept_in("thr_a"), "the premise");
        assert_eq!(session_of(&again, "thr_a"), None);
        assert!(!image::instances_dir(&w.data).join("vm-a").exists());
    }

    /// Where none ever was, none is taken to be for want of a descriptor to look with: nothing
    /// is opened to tell. Where there are shells to look at, that cannot be told.
    #[cfg(unix)]
    #[test]
    fn who_was_never_kept_in_is_told_with_no_descriptor_left() {
        const NAME: &str = "vm::share_tests::who_was_never_kept_in_is_told_with_no_descriptor_left";
        const AGAIN: &str = "PILL_TEST_NO_DESCRIPTOR_LEFT";
        // (By itself: the limit is the whole process's.)
        if std::env::var_os(AGAIN).is_none() {
            let ran = std::process::Command::new(std::env::current_exe().unwrap()).args(["--exact", NAME, "--nocapture"]).env(AGAIN, "1").output().unwrap();
            let said = String::from_utf8_lossy(&ran.stdout);
            assert!(ran.status.success() && said.contains("1 passed"), "{said}{}", String::from_utf8_lossy(&ran.stderr));
            return;
        }
        let [never, some] = [World::new(), World::new()];
        std::fs::create_dir_all(never.data.join("vm")).unwrap();
        let nodes = [&never, &some].map(manager);
        nodes[1].keep_in("thr_b").unwrap();
        nodes[1].write_shim("thr_b", "vm-b").unwrap();
        std::fs::remove_dir_all(some.data.join("vm").join(KEPT_IN)).unwrap();
        // SAFETY: a limit read and written in place, of this process alone.
        let limited = |to: Option<libc::rlim_t>| unsafe {
            let mut limit = std::mem::zeroed::<libc::rlimit>();
            assert_eq!(libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit), 0);
            let was = limit.rlim_cur;
            limit.rlim_cur = to.unwrap_or(was);
            assert_eq!(libc::setrlimit(libc::RLIMIT_NOFILE, &limit), 0);
            was
        };
        let was = limited(Some(0));
        let opened = std::fs::File::open(&never.data).is_ok();
        let kept = [0, 1].map(|n| nodes[n].is_kept_in("thr_a"));
        limited(Some(was));
        assert!(!opened, "the premise");
        assert_eq!(kept, [false, true]);
    }

    /// Nor is it known who is while the shells, or the VMs, cannot be looked through: the
    /// start that can keeps the rest in again.
    #[cfg(unix)]
    #[test]
    fn who_is_kept_in_is_not_known_while_the_shells_or_the_vms_are_not_read() {
        let w = World::new();
        let vm = w.data.join("vm");
        let (lost, shims, away) = (vm.join(KEPT_IN_LOST), vm.join(SHIMS), w.at.join("away"));
        let node = manager(&w);
        node.keep_in("thr_a").unwrap();
        node.write_shim("thr_a", "vm-a").unwrap();
        std::fs::remove_dir_all(vm.join(KEPT_IN)).unwrap();
        // No folder of the VMs yet, and a link where the shells are.
        std::fs::rename(&shims, &away).unwrap();
        link(&away, &shims);
        for vms in [false, true] {
            if vms {
                std::fs::create_dir_all(image::instances_dir(&w.data)).unwrap();
            }
            // Any may be, but for one whose turn on the machine lets it out.
            let node = manager(&w);
            assert!(lost.exists() && isolated_keys_at(&w.data).is_err());
            assert!(["thr_a", "thr_b"].iter().all(|key| node.is_kept_in(key)) && !node.is_kept_in("../thr_b"));
            node.let_out("thr_b").unwrap();
            assert_eq!((node.run_env("thr_b", "codex"), node.is_kept_in("thr_a")), (Ok(None), true));
            // Kept in again, it is no longer known to be out, should that be lost too: nor
            // where one before that failed with the file made.
            for made in [false, true] {
                if made {
                    std::fs::write(node.isolated_at("thr_b").unwrap(), "").unwrap();
                }
                assert!(!node.keep_in("thr_b").unwrap());
                std::fs::remove_file(node.isolated_at("thr_b").unwrap()).unwrap();
                assert!(node.is_kept_in("thr_b"));
                node.let_out("thr_b").unwrap();
                assert!(!node.is_kept_in("thr_b"));
            }
        }
        std::fs::remove_file(&shims).unwrap();
        std::fs::rename(&away, &shims).unwrap();
        // The shells, and not the VMs.
        std::fs::remove_dir(image::instances_dir(&w.data)).unwrap();
        assert!(manager(&w).is_kept_in("thr_a") && lost.exists());
        std::fs::create_dir_all(image::instances_dir(&w.data)).unwrap();
        assert!(manager(&w).is_kept_in("thr_a") && !lost.exists());
    }

    /// Nor while a VM is not read, whose thread is not known: that one is kept in again
    /// by the start that reads it, though others were by the one before.
    #[cfg(unix)]
    #[test]
    fn a_vm_not_read_as_the_others_were_kept_in_again_is_so_later() {
        let w = World::new();
        left(&w, "vm-a", "thr_a", 1);
        // (Not read, as in `a_vm_whose_record_cannot_be_read_now_is_left_as_it_is`.)
        let unread = image::instances_dir(&w.data).join("v".repeat(253));
        std::fs::create_dir_all(&unread).unwrap();
        std::fs::remove_dir_all(w.data.join("vm").join(KEPT_IN)).unwrap();
        for _ in 0..2 {
            let again = manager(&w);
            assert!(again.is_kept_in("thr_a"), "it runs in its VM meanwhile too");
            assert!(w.data.join("vm").join(KEPT_IN_LOST).exists());
        }
        // It reads now, and is another's.
        std::fs::remove_dir(&unread).unwrap();
        left(&w, "vm-b", "thr_b", 1);
        std::fs::remove_file(w.data.join("vm").join(KEPT_IN).join("thr_b")).unwrap();
        let again = manager(&w);
        assert_eq!(again.live_keys(), HashSet::from(["thr_a".to_owned(), "thr_b".to_owned()]));
        assert!(again.is_kept_in("thr_b") && !w.data.join("vm").join(KEPT_IN_LOST).exists());
    }

    /// Nor where a link is in its place: what that leads to is not the node's word for
    /// it that a thread was let out.
    #[cfg(unix)]
    #[test]
    fn a_link_in_the_place_of_who_is_kept_in_lets_nobody_out() {
        let w = World::new();
        left(&w, "vm-a", "thr_a", 1);
        let (at, elsewhere) = (w.data.join("vm").join(KEPT_IN), w.at.join("elsewhere"));
        std::fs::remove_dir_all(&at).unwrap();
        std::fs::create_dir(&elsewhere).unwrap();
        link(&elsewhere, &at);
        let again = manager(&w);
        assert_eq!(again.live_keys(), HashSet::from(["thr_a".to_owned()]));
        assert!(again.is_kept_in("thr_a"));
        assert_eq!(std::fs::read_dir(&elsewhere).unwrap().count(), 0, "nor is anything written there");
    }

    /// The VMs' folders on a disk that is not there as the node starts: what they
    /// are is not forgotten for that, and they are loaded once it is.
    #[cfg(unix)]
    #[test]
    fn what_the_vms_are_is_kept_while_their_folders_are_away() {
        let w = World::new();
        left(&w, "vm-a", "thr_a", 1);
        let (at, disk) = (image::instances_dir(&w.data), w.at.join("disk"));
        std::fs::rename(&at, w.at.join("away")).unwrap();
        link(&disk, &at);
        assert!(manager(&w).vms.lock().unwrap().is_empty());
        assert!(image::meta_path(&w.data, "vm-a").exists());
        std::fs::rename(w.at.join("away"), &disk).unwrap();
        assert_eq!(manager(&w).id_for("thr_a").as_deref(), Some("vm-a"));
    }

    /// A VM's folder as a node from before what it is was kept out of it left it:
    /// with its `vm.json`, which says it is `says`'s, and a harness session.
    fn left_by_an_older_node(w: &World, id: &str, says: &str) -> PathBuf {
        forge(w, id, says);
        let codex = image::instances_dir(&w.data).join(id).join("tmp").join(sessions::CODEX);
        std::fs::create_dir_all(&codex).unwrap();
        std::fs::write(codex.join("r.jsonl"), id).unwrap();
        codex
    }

    /// So it has where that VM's scratch folder let nobody in. (Root is let in by any.)
    #[cfg(unix)]
    #[test]
    fn a_node_that_starts_keeps_the_sessions_in_a_scratch_folder_closed_to_it() {
        use std::os::unix::fs::PermissionsExt;
        let w = World::new();
        let tmp = left_by_an_older_node(&w, "vm-a", "thr_b").parent().unwrap().to_owned();
        kept_in(&w, "thr_a");
        shell_of(&w, "thr_a", "vm-a");
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o000)).unwrap();
        let node = manager(&w);
        assert!(!tmp.parent().unwrap().exists());
        assert_eq!(session_of(&node, "thr_a").as_deref(), Some("vm-a"));
    }

    /// The session kept of thread `key` for its next VM.
    fn session_of(manager: &VmManager, key: &str) -> Option<String> {
        std::fs::read_to_string(manager.sessions_at(key).unwrap().join(sessions::CODEX).join("r.jsonl")).ok()
    }

    /// The first start of a node that keeps what a VM is out of its folder: the VMs
    /// there go, and each thread has its harness sessions still. Whose they are its
    /// own shell says, and never the VM's folder; and so though it was lost who is kept in.
    #[test]
    fn a_thread_keeps_the_sessions_of_a_vm_an_older_node_left() {
        for lost in [false, true] {
            let w = World::new();
            let before = manager(&w);
            for (key, id) in [("thr_a", "vm-a"), ("thr_b", "vm-b")] {
                before.keep_in(key).unwrap();
                before.write_shim(key, id).unwrap();
                // What each folder says is the other's.
                left_by_an_older_node(&w, id, if key == "thr_a" { "thr_b" } else { "thr_a" });
            }
            if lost {
                std::fs::remove_dir_all(w.data.join("vm").join(KEPT_IN)).unwrap();
            }
            let again = manager(&w);
            assert!(again.vms.lock().unwrap().is_empty());
            for (key, id) in [("thr_a", "vm-a"), ("thr_b", "vm-b")] {
                assert_eq!(session_of(&again, key).as_deref(), Some(id));
                assert!(!image::instances_dir(&w.data).join(id).exists() && again.is_kept_in(key));
            }
            // And its next VM has them.
            let next = image::prepare_instance(&w.data, "vm-next").unwrap();
            again.give_sessions("thr_a", &next);
            assert_eq!(std::fs::read_to_string(next.join("tmp").join(sessions::CODEX).join("r.jsonl")).unwrap(), "vm-a");
        }
    }

    /// The sessions in a folder that goes are kept for no thread but the one that
    /// ran in it, as only its own shell can say.
    #[test]
    fn sessions_whose_thread_is_not_known_for_sure_go_with_their_folder() {
        let w = World::new();
        let before = manager(&w);
        for (key, id) in [("thr_out", "vm-out"), ("thr_one", "vm-two"), ("thr_other", "vm-two"), ("thr_has", "vm-new")] {
            before.keep_in(key).unwrap();
            before.write_shim(key, id).unwrap();
        }
        // Let out, though its shell would not go; two that say the same VM; one whose
        // shell says the VM it has now, and not the one before; and one that no shell names.
        std::fs::remove_file(before.isolated_at("thr_out").unwrap()).unwrap();
        left(&w, "vm-new", "thr_has", 1);
        before.keep_in("thr_victim").unwrap();
        for id in ["vm-out", "vm-two", "vm-old", "vm-rogue"] {
            left_by_an_older_node(&w, id, "thr_victim");
        }
        let again = manager(&w);
        for key in ["thr_out", "thr_one", "thr_other", "thr_has", "thr_victim"] {
            assert_eq!(session_of(&again, key), None, "{key}");
        }
        assert_eq!(again.id_for("thr_has").as_deref(), Some("vm-new"));
        assert!(!image::instances_dir(&w.data).join("vm-new").join("tmp").join(sessions::CODEX).exists());
        for id in ["vm-out", "vm-two", "vm-old", "vm-rogue"] {
            assert!(!image::instances_dir(&w.data).join(id).exists(), "{id}");
        }
    }

    /// Nor does a shell that would not go as its thread was let out have it given what is
    /// left of the VM it names, though nothing is kept of that any more: neither where the
    /// thread is kept in again, nor where it is for its shell alone.
    #[cfg(unix)]
    #[test]
    fn a_shell_left_behind_gives_a_thread_let_out_none_of_its_vms_sessions() {
        for lost in [false, true] {
            let w = World::new();
            let node = manager(&w);
            for (key, id) in [("thr_a", "vm-a"), ("thr_b", "vm-b")] {
                node.keep_in(key).unwrap();
                node.write_shim(key, id).unwrap();
                // As one stopped for good, whose folder alone would not go.
                left_by_an_older_node(&w, id, key);
                node.unremoved.leave([id.to_owned()]);
            }
            // A link to itself where the shells are: none goes, for root either.
            let (shims, away) = (w.data.join("vm").join(SHIMS), w.at.join("away"));
            std::fs::rename(&shims, &away).unwrap();
            link(&shims, &shims);
            node.let_out("thr_a").unwrap();
            assert!(node.let_out_at("vm-a", "thr_a").exists());
            std::fs::remove_file(&shims).unwrap();
            std::fs::rename(&away, &shims).unwrap();
            if lost {
                std::fs::remove_dir_all(w.data.join("vm").join(KEPT_IN)).unwrap();
            } else {
                node.keep_in("thr_a").unwrap();
            }
            let again = manager(&w);
            assert!(again.is_kept_in("thr_a") && again.last_vms().contains_key("thr_a"), "the premise");
            assert_eq!(session_of(&again, "thr_a"), None);
            assert_eq!(session_of(&again, "thr_b").as_deref(), Some("vm-b"), "another's is that one's still");
            assert!(["vm-a", "vm-b"].iter().all(|id| !image::instances_dir(&w.data).join(id).exists()));
            assert!(!w.data.join("vm").join(LET_OUT).exists());
        }
    }

    /// Where whether it was let out cannot be told, what is left of its VM waits until it can.
    #[cfg(unix)]
    #[test]
    fn what_is_left_of_a_vm_waits_until_it_is_known_whether_its_thread_was_let_out() {
        let w = World::new();
        let node = manager(&w);
        node.keep_in("thr_a").unwrap();
        node.write_shim("thr_a", "vm-a").unwrap();
        left_by_an_older_node(&w, "vm-a", "thr_a");
        let out = w.data.join("vm").join(LET_OUT);
        link(&out, &out);
        let again = manager(&w);
        assert!(image::instances_dir(&w.data).join("vm-a").exists() && session_of(&again, "thr_a").is_none());
        assert_eq!(*again.undecided.lock().unwrap(), ["vm-a"]);
        std::fs::remove_file(&out).unwrap();
        let again = manager(&w);
        assert!(!image::instances_dir(&w.data).join("vm-a").exists());
        assert_eq!(session_of(&again, "thr_a").as_deref(), Some("vm-a"));
    }

    /// Nor is what waits so forgotten as another thread is let out, or as the thread itself is
    /// where that cannot be kept yet: let out once it can be, with its shell left behind, the
    /// thread has none of the sessions. So of a VM that was not read, and is nobody's by now.
    #[cfg(unix)]
    #[test]
    fn what_is_left_of_a_vm_waits_for_its_own_thread_to_be_let_out() {
        for (first, not_read) in [("thr_b", false), ("thr_a", false), ("thr_b", true)] {
            let w = World::new();
            let node = manager(&w);
            node.keep_in("thr_a").unwrap();
            node.write_shim("thr_a", "vm-a").unwrap();
            left_by_an_older_node(&w, "vm-a", "thr_a");
            let (out, shims, away) = (w.data.join("vm").join(LET_OUT), w.data.join("vm").join(SHIMS), w.at.join("away"));
            link(&out, &out);
            let node = if not_read {
                node.unread.lock().unwrap().push("vm-a".into());
                node
            } else {
                manager(&w)
            };
            // No shell goes, for root either, and none reads.
            std::fs::rename(&shims, &away).unwrap();
            link(&shims, &shims);
            node.let_out(first).unwrap();
            std::fs::remove_file(&out).unwrap();
            assert!(!node.let_out_at("vm-a", "thr_a").exists(), "the premise");
            node.let_out("thr_a").unwrap();
            assert!(node.let_out_at("vm-a", "thr_a").exists(), "{first} {not_read}");
            std::fs::remove_file(&shims).unwrap();
            std::fs::rename(&away, &shims).unwrap();
            node.keep_in("thr_a").unwrap();
            let again = manager(&w);
            assert!(again.is_kept_in("thr_a") && again.last_vms().contains_key("thr_a"), "the premise");
            assert_eq!(session_of(&again, "thr_a"), None, "{first} {not_read}");
            assert!(!image::instances_dir(&w.data).join("vm-a").exists() && !out.exists());
        }
    }

    /// Nor does one whose folder was away with the others' as its thread was let out, and that
    /// was forgotten there and then: its shell, left behind and not read, may name it still
    /// once the folder is back.
    #[cfg(unix)]
    #[test]
    fn a_vm_forgotten_while_its_folder_was_away_is_not_its_threads_again() {
        let w = World::new();
        left(&w, "vm-a", "thr_a", 1);
        shell_of(&w, "thr_a", "vm-a");
        left_by_an_older_node(&w, "vm-a", "thr_a");
        let (at, disk) = (image::instances_dir(&w.data), w.at.join("disk"));
        std::fs::rename(&at, &disk).unwrap();
        let node = manager(&w);
        assert_eq!(*node.unread.lock().unwrap(), ["vm-a"], "the premise");
        // No shell goes, for root either, and none reads.
        let (shims, away) = (w.data.join("vm").join(SHIMS), w.at.join("away"));
        std::fs::rename(&shims, &away).unwrap();
        link(&shims, &shims);
        node.let_out("thr_a").unwrap();
        assert!(node.unread.lock().unwrap().is_empty() && !image::meta_path(&w.data, "vm-a").exists(), "the premise");
        assert!(node.let_out_at("vm-a", "thr_a").exists());
        std::fs::remove_file(&shims).unwrap();
        std::fs::rename(&away, &shims).unwrap();
        node.keep_in("thr_a").unwrap();
        std::fs::rename(&disk, &at).unwrap();
        let again = manager(&w);
        assert!(again.is_kept_in("thr_a") && again.last_vms().contains_key("thr_a"), "the premise");
        assert_eq!((session_of(&again, "thr_a"), again.id_for("thr_a")), (None, None));
        assert!(!at.join("vm-a").exists() && !w.data.join("vm").join(LET_OUT).exists());
    }

    /// Nor is a VM whose record went with its thread let out, where the node ended there and
    /// then: before the VM's folder went, or the shell that names it, and with who is kept in
    /// lost since. That the thread was let out is on disk first.
    #[test]
    fn a_vm_is_not_its_threads_again_where_the_node_ended_as_it_was_let_out() {
        let w = World::new();
        left(&w, "vm-a", "thr_a", 1);
        shell_of(&w, "thr_a", "vm-a");
        let node = manager(&w);
        std::fs::remove_file(node.isolated_at("thr_a").unwrap()).unwrap();
        // (The VM's folder is another's to remove, as one that ended before it could.)
        let removing = node.unremoved.removing("vm-a").unwrap();
        node.remove_let_out("vm-a", "thr_a");
        assert!(node.let_out_at("vm-a", "thr_a").exists());
        std::fs::remove_file(image::meta_path(&w.data, "vm-a")).unwrap();
        has(&w, "vm-a", sessions::CODEX, "vm-a");
        std::fs::remove_dir_all(w.data.join("vm").join(KEPT_IN)).unwrap();
        let again = manager(&w);
        assert!(again.is_kept_in("thr_a"), "the premise: its shell has it in again");
        assert!(!again.sessions_at("thr_a").unwrap().exists() && !image::instances_dir(&w.data).join("vm-a").exists());
        assert!(!w.data.join("vm").join(LET_OUT).exists());
        drop(removing);
        // Nor is it kept only of one that would not go: it is there once the VM is gone too.
        left(&w, "vm-b", "thr_b", 1);
        again.unread.lock().unwrap().push("vm-b".into());
        again.let_out("thr_b").unwrap();
        assert!(!image::instances_dir(&w.data).join("vm-b").exists() && again.let_out_at("vm-b", "thr_b").exists());
        manager(&w);
        assert!(!w.data.join("vm").join(LET_OUT).exists());
    }

    /// Nor is what is left of a VM whose record went and whose folder would not, as Windows
    /// may leave one that was stopped, where the node ended before the shell that names it
    /// went: that its thread was let out is on disk before that. Of no other thread.
    #[tokio::test]
    async fn what_a_stop_left_of_a_vm_is_not_its_threads_again_once_let_out() {
        for unread in [false, true] {
            let w = World::new();
            let node = manager(&w);
            node.keep_in("thr_a").unwrap();
            node.write_shim("thr_a", "vm-a").unwrap();
            left_by_an_older_node(&w, "vm-a", "thr_a");
            match unread {
                true => node.unread.lock().unwrap().push("vm-a".into()),
                false => node.unremoved.leave(["vm-a".to_owned()]),
            }
            node.let_out("thr_b").unwrap();
            assert!(!node.let_out_at("vm-a", "thr_b").exists(), "{unread}");
            node.let_out("thr_a").unwrap();
            assert!(node.let_out_at("vm-a", "thr_a").exists(), "{unread}");
            // As it would be had the node ended there and then.
            shell_of(&w, "thr_a", "vm-a");
            node.keep_in("thr_a").unwrap();
            let again = manager(&w);
            assert!(again.is_kept_in("thr_a"));
            assert_eq!(session_of(&again, "thr_a"), None, "{unread}");
            assert!(!image::instances_dir(&w.data).join("vm-a").exists());
        }
        // Said as the VM is stopped for good already, and by no other stop.
        let w = World::new();
        left(&w, "vm-a", "thr_a", 1);
        left(&w, "vm-b", "thr_b", 1);
        let node = manager(&w);
        assert!(node.stop_for_good("thr_a").await.unwrap() && node.stop_for("thr_b").await.unwrap());
        assert!(node.let_out_at("vm-a", "thr_a").exists() && !node.let_out_at("vm-b", "thr_b").exists());
        manager(&w);
        assert!(!w.data.join("vm").join(LET_OUT).exists());
    }

    /// What waits so is no VM: an earlier one of the thread's is not its again meanwhile, and
    /// its shell names the last one still, whose sessions it has once that can be told.
    #[cfg(unix)]
    #[test]
    fn an_earlier_vm_is_not_its_threads_again_while_the_last_ones_folder_waits() {
        let w = World::new();
        left(&w, "vm-old", "thr_a", 1);
        has(&w, "vm-old", sessions::PI, "vm-old");
        shell_of(&w, "thr_a", "vm-new");
        left_by_an_older_node(&w, "vm-new", "thr_a");
        // Of that one alone it cannot be told.
        let out = w.data.join("vm").join(LET_OUT).join("vm-new");
        std::fs::create_dir_all(out.parent().unwrap()).unwrap();
        link(&out, &out);
        let again = manager(&w);
        assert_eq!((again.id_for("thr_a"), again.is_kept_in("thr_a")), (None, true));
        assert_eq!(again.last_vms(), HashMap::from([("thr_a".to_owned(), "vm-new".to_owned())]));
        assert_eq!(*again.undecided.lock().unwrap(), ["vm-new"]);
        assert!(image::instances_dir(&w.data).join("vm-new").exists() && !image::instances_dir(&w.data).join("vm-old").exists());
        assert!(may_be_there(&out), "what says so stays for as long as it is asked for");
        std::fs::remove_file(&out).unwrap();
        let again = manager(&w);
        assert_eq!(session_of(&again, "thr_a").as_deref(), Some("vm-new"));
        assert_eq!(std::fs::read_to_string(again.sessions_at("thr_a").unwrap().join(sessions::PI).join("s.jsonl")).unwrap(), "vm-old");
        assert!(!image::instances_dir(&w.data).join("vm-new").exists());
    }

    /// A shell that would not go, and reads, says itself whose sessions are not to come back:
    /// those of a VM this node never saw, whose folder was away with all the others.
    #[test]
    fn a_shell_that_would_not_go_says_which_vm_its_thread_was_let_out_of() {
        let w = World::new();
        let node = manager(&w);
        node.keep_in("thr_a").unwrap();
        node.write_shim("thr_a", "vm-a").unwrap();
        left_by_an_older_node(&w, "vm-a", "thr_a");
        let (at, away) = (image::instances_dir(&w.data), w.at.join("away"));
        std::fs::rename(&at, &away).unwrap();
        let node = manager(&w);
        assert!(node.unread.lock().unwrap().is_empty() && node.undecided.lock().unwrap().is_empty());
        // Nor is one that was not read taken for gone with the others' folders.
        node.unread.lock().unwrap().push("vm-b".into());
        node.let_out("thr_b").unwrap();
        assert_eq!(*node.unread.lock().unwrap(), ["vm-b"]);
        // (What [`VmManager::let_out`] does where the shell stays, as one in use may on
        // Windows. No permission keeps one there: its folder is opened up first.)
        node.keep_let_out_of_any("thr_a", &[]);
        assert!(node.let_out_at("vm-a", "thr_a").exists());
        node.keep_in("thr_a").unwrap();
        std::fs::rename(&away, &at).unwrap();
        let again = manager(&w);
        assert_eq!(session_of(&again, "thr_a"), None);
        assert!(!at.join("vm-a").exists() && !w.data.join("vm").join(LET_OUT).exists());
    }

    /// Who is kept in is told whole or not at all, though it is lost, or all are kept in
    /// again, just as it is read.
    #[test]
    fn who_is_kept_in_is_not_told_by_halves() {
        let w = World::new();
        let vm = w.data.join("vm");
        std::fs::create_dir_all(&vm).unwrap();
        let lost = vm.join(KEPT_IN_LOST);
        assert_eq!(while_none_is_lost(&vm, || Ok(1)).unwrap(), 1);
        assert!(while_none_is_lost(&vm, || std::fs::write(&lost, "")).is_err(), "lost meanwhile");
        assert!(while_none_is_lost(&vm, || std::fs::remove_file(&lost)).is_err(), "kept in again meanwhile");
    }

    /// Nor is a shell behind a link asked, at any step to it; and sessions that are
    /// a link are not followed.
    #[cfg(unix)]
    #[test]
    fn sessions_are_kept_by_no_shell_behind_a_link() {
        for linked in ["shims", "shims/thr_a", "shims/thr_a/bash", "instances/vm-a/tmp", "instances/vm-a/tmp/pill-codex-sessions"] {
            let w = World::new();
            let before = manager(&w);
            before.keep_in("thr_a").unwrap();
            before.write_shim("thr_a", "vm-a").unwrap();
            left_by_an_older_node(&w, "vm-a", "thr_a");
            let (at, elsewhere) = (w.data.join("vm").join(linked), w.at.join("elsewhere"));
            std::fs::rename(&at, &elsewhere).unwrap();
            link(&elsewhere, &at);
            let again = manager(&w);
            assert_eq!(session_of(&again, "thr_a"), None, "{linked}");
            assert!(!image::instances_dir(&w.data).join("vm-a").exists(), "{linked}");
            assert!(elsewhere.exists(), "{linked}: what it leads to stays");
        }
    }

    #[test]
    fn a_shell_names_its_vm_and_nothing_else_does() {
        let w = World::new();
        let manager = manager(&w);
        manager.write_shim("thr_a", "vm-a").unwrap();
        let shim = std::fs::read_to_string(manager.shim_at("thr_a").unwrap()).unwrap();
        assert_eq!(vm_of_shim(&shim), Some("vm-a"));
        // A program kept in a folder named to look like one.
        assert_eq!(vm_of_shim(&shim.replace("pill-node", "x --vm 'vm-b' -- pill-node")), Some("vm-a"));
        for other in ["", "#!/bin/sh\n", &shim.replace("vm-a", "../a"), &shim.replace("vm-a", ""), &format!("{shim}exit\n"), shim.trim_end()] {
            assert_eq!(vm_of_shim(other), None, "{other:?}");
        }
    }

    /// A shell that is there as it is to be is not written again; any other is, though all
    /// that is wrong is that it may not be run, or that it is a link to one.
    #[test]
    fn a_shell_already_as_it_is_to_be_is_left_so() {
        let w = World::new();
        let manager = manager(&w);
        manager.write_shim("thr_a", "vm-a").unwrap();
        let at = manager.shim_at("thr_a").unwrap();
        // A folder is where the next is written: whoever writes one fails.
        let part = at.with_file_name("part");
        std::fs::create_dir(&part).unwrap();
        manager.write_shim("thr_a", "vm-a").unwrap();
        manager.write_shim("thr_a", "vm-b").unwrap_err();
        let shim = std::fs::read(&at).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for mode in [0o644, 0o4755] {
                std::fs::set_permissions(&at, std::fs::Permissions::from_mode(mode)).unwrap();
                manager.write_shim("thr_a", "vm-a").unwrap_err();
            }
            std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o755)).unwrap();
            manager.write_shim("thr_a", "vm-a").unwrap();
            let elsewhere = w.at.join("elsewhere");
            std::fs::rename(&at, &elsewhere).unwrap();
            link(&elsewhere, &at);
            manager.write_shim("thr_a", "vm-a").unwrap_err();
            std::fs::remove_file(&at).unwrap();
            // Nor is a folder one.
            std::fs::create_dir(&at).unwrap();
            manager.write_shim("thr_a", "vm-a").unwrap_err();
            std::fs::remove_dir(&at).unwrap();
        }
        std::fs::remove_dir(&part).unwrap();
        manager.write_shim("thr_a", "vm-a").unwrap();
        assert!(std::fs::symlink_metadata(&at).unwrap().is_file() && std::fs::read(&at).unwrap() == shim);
    }

    /// Links in the place of what is kept of a VM, or of the folder it is in, give
    /// no thread a VM.
    #[cfg(unix)]
    #[test]
    fn what_a_link_leads_to_makes_no_vm() {
        let w = World::new();
        let elsewhere = w.at.join("elsewhere");
        for whole in [false, true] {
            left(&w, "vm-a", "thr_a", 1);
            if whole {
                std::fs::rename(image::meta_dir(&w.data), &elsewhere).unwrap();
                link(&elsewhere, &image::meta_dir(&w.data));
            } else {
                std::fs::rename(image::meta_path(&w.data, "vm-a"), w.at.join("a.json")).unwrap();
                link(&w.at.join("a.json"), &image::meta_path(&w.data, "vm-a"));
            }
            let again = manager(&w);
            assert_eq!(again.id_for("thr_a"), None);
            assert!(!image::instances_dir(&w.data).join("vm-a").exists());
        }
        assert!(w.at.join("a.json").exists() && elsewhere.join("vm-a.json").exists(), "what they lead to stays");
    }

    /// Windows opens one folder by many spellings: each is the same folder
    /// to the check, and none gets past it.
    #[cfg(windows)]
    #[test]
    fn on_windows_no_spelling_of_a_refused_folder_gets_past() {
        let w = World::new();
        for folder in [&w.home, &w.home.parent().unwrap().to_owned(), &w.data, &w.data.join("vm"), &w.data.join("threads").join("thr_b")] {
            let text = folder.to_string_lossy().into_owned();
            for spelt in [text.to_uppercase(), text.to_lowercase(), format!(r"\\?\{text}"), text.replace('\\', "/"), format!(r"{text}\."), format!(r"{text}\")] {
                assert!(w.refused(Path::new(&spelt)).is_some(), "{spelt} was let through");
            }
            // By its share too, whether this user may open that or not.
            let over_unc = format!(r"\\localhost\{}$\{}", &text[..1], &text[3..]);
            assert!(w.refused(Path::new(&over_unc)).is_some(), "{over_unc} was let through");
        }
        // Through a junction beside the project (no privilege needed).
        let link = w.at.join("Work").join("link");
        let made = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(&link).arg(&w.home).output().unwrap();
        assert!(made.status.success(), "{made:?}");
        // Followed to the home folder, or not followed at all (Windows 11 26H2
        // follows no junction a standard user made): refused either way.
        let said = w.refused(&link).expect("a junction to the home folder was let through");
        assert!(said.contains("the home folder") || said.contains("could not be checked"), "{said}");
        // Nor is a folder reached through one, nor any with a home or pill's
        // data behind one that is not followed.
        assert!(w.refused(&link.join("code")).is_none_or(|said| said.contains("could not be checked")));
        if std::fs::canonicalize(&link).is_err() {
            assert!(share_refused_beside(&w.project, &w.data, "thr_a", std::slice::from_ref(&link)).is_some());
            assert!(share_refused_beside(&w.project, &link, "thr_a", std::slice::from_ref(&w.home)).is_some());
        }
        std::fs::remove_dir(&link).unwrap();
        // Not known where the home folder is: nothing is shared at all.
        assert!(share_refused_beside(&w.project, &w.data, "thr_a", &[]).unwrap().contains("does not say where its home folder is"));
        // This process's own, whichever variable names it.
        let profile = PathBuf::from(std::env::var_os("USERPROFILE").unwrap());
        assert!(homes().iter().any(|home| paths::resolved(home) == paths::resolved(&profile)), "{:?}", homes());
        assert!(share_refused(&PathBuf::from(profile.to_string_lossy().to_uppercase()), &w.data, "thr_a").unwrap().contains("the home folder"));
        // The thread's own folder is let through however it is spelled, and
        // another's is not.
        let own = w.data.join("threads").join("THR_A");
        assert_eq!(w.refused(&own), None);
        assert_eq!(share_refused_beside(&w.data.join("threads").join("thr_a"), &w.data, "Thr_A", std::slice::from_ref(&w.home)), None);
        assert!(w.refused(&w.data.join("threads").join("THR_B")).is_some());
        assert!(share_refused(Path::new(r"C:\"), &w.data, "thr_a").is_some());
        assert!(share_refused(Path::new(r"C:\Users"), &w.data, "thr_a").is_some());
    }
}

// The driver they run on, `mock`, serves the Unix guest agent.
#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use config::ManualClock;
    use fetch::testing::{Server, publish, publish_with_agent, publish_without_image};
    use mock::MockDriver;

    struct World {
        at: PathBuf,
        clock: Arc<ManualClock>,
        vm: Arc<VmManager>,
    }

    impl Drop for World {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.at);
        }
    }

    /// A node whose hypervisor is there and whose guest image is not,
    /// fetching it from `server`'s `redpill` channel (signed by the Redpill
    /// stand-in keys) when `fetches`.
    fn world(driver: impl MicroVmDriver + 'static, server: Option<&Server>) -> World {
        let at = std::env::temp_dir().join(format!("pill-vm-fetch-{}", uuid::Uuid::new_v4().simple()));
        let data = at.join("data");
        std::fs::create_dir_all(&data).unwrap();
        let clock = Arc::new(ManualClock::at(1_000_000));
        let vm = VmManager::new(&data, Arc::new(driver), clock.clone(), PathBuf::from("pill-node"));
        vm.set_overlay_formatter(None);
        // As a node makes them as it starts.
        exec::write_launchers(&exec::launchers_of(&data), Path::new("pill-node")).unwrap();
        if let Some(server) = server {
            vm.set_auto_fetch(Some(AutoFetch::trusting(&server.base, "redpill", pill_release::keys::test::fixture_root_for("redpill"))));
        }
        World { at, clock, vm }
    }

    /// Waits until no fetch runs and the report has settled after it.
    async fn settled(vm: &Arc<VmManager>) -> VmReport {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        loop {
            let report = vm.report();
            if !vm.fetching_image() && report.reason.as_deref() != Some(DOWNLOADING_IMAGE) {
                // The probe a fetch asks for when it ends holds the gate.
                let _gate = vm.probe_gate.lock().await;
                return vm.report();
            }
            assert!(std::time::Instant::now() < deadline, "the fetch never ended: {report:?}");
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    }

    fn fetches(server: &Server) -> usize {
        server.asked().iter().filter(|p| p.as_str() == "/channels/redpill.json").count()
    }

    /// An Isolated VM on a folder the thread shares (a member's checkout)
    /// is given the thread's own folder of skills, read only, at the same
    /// path, and a whole harness in it keeps what names it; never the
    /// thread's overlays nor its record. On the thread's own folder, no
    /// share more: it sees its skills there.
    #[test]
    fn a_vm_on_a_shared_folder_is_given_the_threads_own_skills_read_only_and_nothing_else_of_its_own() {
        let at = std::env::temp_dir().join(format!("pill-vm-skills-{}", uuid::Uuid::new_v4().simple()));
        let (data, checkout) = (at.join("data"), at.join("checkout"));
        let own = data.join("threads/thr_s");
        std::fs::create_dir_all(own.join(crate::harness_tools::HUB_OVERLAYS).join("gemini-home")).unwrap();
        std::fs::create_dir_all(&checkout).unwrap();
        let share = skills_share(&checkout, &data, "thr_s", "work2".into()).expect("a shared folder's VM is given the thread's skills");
        assert_eq!(share.path, std::fs::canonicalize(own.join(".pill-skills")).unwrap(), "made, and given at the same path");
        assert!(share.read_only);
        assert_eq!(share.tag, "work2");
        assert!(!share.path.starts_with(own.join(crate::harness_tools::HUB_OVERLAYS)));
        assert_eq!(skills_share_path(&own, &data, "thr_s"), None, "its own folder: seen there already");
        assert_eq!(skills_share_path(&checkout, &data, "../thr_s"), None);
        // A link in its place is never followed out to the machine.
        std::fs::remove_dir(own.join(".pill-skills")).unwrap();
        std::os::unix::fs::symlink(&checkout, own.join(".pill-skills")).unwrap();
        assert!(skills_share(&checkout, &data, "thr_s", "work2".into()).is_none());
        // A whole harness in the VM keeps a variable naming the shared
        // folder of skills; one naming its overlays is the machine's alone.
        let skills = own.join(".pill-skills").to_string_lossy().into_owned();
        let overlay = own.join(".pill-overlays/gemini-home").to_string_lossy().into_owned();
        let vars = BTreeMap::from([("SKILL_ROOT".to_owned(), format!("{skills}/.agents/skills")), ("GEMINI_HOME".to_owned(), overlay)]);
        let env = exec::harness_env(&vars, &[Path::new(&skills)]);
        assert_eq!(env.get("SKILL_ROOT"), Some(&format!("{skills}/.agents/skills")));
        assert!(!env.contains_key("GEMINI_HOME"));
        let _ = std::fs::remove_dir_all(&at);
    }

    #[test]
    fn a_failed_fetch_waits_a_minute_then_5_then_15_then_an_hour() {
        let minutes: Vec<u64> = (0..7).map(|n| image_fetch_backoff(n).as_secs() / 60).collect();
        assert_eq!(minutes, [0, 1, 5, 15, 60, 60, 60]);
    }

    /// The image missing, the hypervisor there and the Isolated VM on: the
    /// node fetches its channel's signed image by itself, says so while it
    /// does, installs it, and is available, every change told.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_missing_image_is_fetched_installed_and_the_vm_becomes_available() {
        let server = Server::start().await;
        let w = world(MockDriver::new(), Some(&server));
        publish(&server, &w.at.join("release"), "redpill", "0.3.0-redpill.2", "redpill-primary");
        let mut changes = w.vm.subscribe();
        let first = w.vm.probe().await;
        assert!(!first.available);
        assert_eq!(first.reason.as_deref(), Some(DOWNLOADING_IMAGE));
        assert!(changes.has_changed().unwrap(), "the download is told");
        // Seen: what is told next is the install's.
        changes.borrow_and_update();
        let report = settled(&w.vm).await;
        assert!(report.available, "{report:?}");
        assert_eq!(report.reason, None);
        assert_eq!(image::find(w.vm.data()).unwrap().manifest.version, "0.3.0-redpill.2");
        assert!(changes.has_changed().unwrap(), "available is told");
        assert_eq!(fetches(&server), 1);
        // Installed: the next probes fetch nothing more.
        assert!(w.vm.probe().await.available);
        assert_eq!(fetches(&server), 1);
    }

    /// A fetch that fails says so in plain words and waits its backoff
    /// before the next; turning the Isolated VM on again tries at once.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_failed_fetch_backs_off_and_turning_the_vm_on_tries_again_at_once() {
        let server = Server::start().await;
        let w = world(MockDriver::new(), Some(&server));
        // Nothing published yet: the channel's manifest is a 404.
        assert_eq!(w.vm.probe().await.reason.as_deref(), Some(DOWNLOADING_IMAGE));
        let report = settled(&w.vm).await;
        assert!(!report.available);
        assert_eq!(report.reason.as_deref(), Some(IMAGE_NOT_DOWNLOADED));
        assert_eq!(fetches(&server), 1);
        // Within its minute: no second fetch.
        w.clock.advance(59_000);
        assert_eq!(w.vm.probe().await.reason.as_deref(), Some(IMAGE_NOT_DOWNLOADED));
        assert_eq!(fetches(&server), 1);
        // Past it: fetched again, and failed again, now for 5 minutes.
        w.clock.advance(1_000);
        assert_eq!(w.vm.probe().await.reason.as_deref(), Some(DOWNLOADING_IMAGE));
        settled(&w.vm).await;
        assert_eq!(fetches(&server), 2);
        w.clock.advance(4 * 60_000);
        w.vm.probe().await;
        assert_eq!(fetches(&server), 2);
        // Off and on again: tried at once, and the release is there now.
        publish(&server, &w.at.join("release"), "redpill", "0.3.0-redpill.3", "redpill-primary");
        let off = VmSettings { enabled: false, ..w.vm.settings() };
        w.vm.configure(off).await.unwrap();
        w.vm.probe().await;
        assert_eq!(fetches(&server), 2, "off: nothing is fetched");
        w.vm.configure(VmSettings { enabled: true, ..off }).await.unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while !w.vm.report().available {
            assert!(std::time::Instant::now() < deadline, "never available: {:?}", w.vm.report());
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert_eq!(fetches(&server), 3);
        assert_eq!(image::find(w.vm.data()).unwrap().manifest.version, "0.3.0-redpill.3");
    }

    /// Nothing is fetched where the node does not fetch by itself, where
    /// the Isolated VM is off, where the hypervisor is not there, or where
    /// the release's signature is not its channel's.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn nothing_is_fetched_unless_on_with_a_hypervisor_and_a_good_signature() {
        let server = Server::start().await;
        // Not set (every test, and `PILL_VM_AUTO_FETCH=0`).
        let w = world(MockDriver::new(), None);
        publish(&server, &w.at.join("release"), "redpill", "0.3.0-redpill.2", "redpill-primary");
        assert_eq!(w.vm.probe().await.reason.as_deref(), Some(image::NOT_INSTALLED));
        // Off: said to be one that can run a VM, so that it can be turned on.
        let w = world(MockDriver::new(), Some(&server));
        let off = VmSettings { enabled: false, ..w.vm.settings() };
        w.vm.configure(off).await.unwrap();
        assert_eq!(w.vm.probe().await.reason, None);
        assert!(w.vm.usable().is_err() && image::find(w.vm.data()).is_err());
        // No hypervisor.
        let w = world(MockDriver { unavailable: Some(linux::NO_RUNTIME.into()), ..MockDriver::new() }, Some(&server));
        assert_eq!(w.vm.probe().await.reason.as_deref(), Some(linux::NO_RUNTIME));
        assert_eq!(fetches(&server), 0);
        // Signed by a key the channel's root does not name: refused,
        // nothing installed.
        let bad = Server::start().await;
        let w = world(MockDriver::new(), Some(&bad));
        publish(&bad, &w.at.join("release"), "redpill", "0.3.0-redpill.2", "stranger");
        w.vm.probe().await;
        let report = settled(&w.vm).await;
        assert_eq!(report.reason.as_deref(), Some(IMAGE_NOT_DOWNLOADED));
        assert!(image::find(w.vm.data()).is_err());
        assert_eq!(fetches(&bad), 1);
    }

    /// Turned on again after failures that had climbed the backoff: the
    /// next failure waits a minute, as a first one does, not an hour.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn turning_the_vm_on_again_starts_the_backoff_over() {
        let server = Server::start().await;
        let w = world(MockDriver::new(), Some(&server));
        // Nothing published: three failures, the next held 15 minutes.
        for wait in [0, 60_000, 5 * 60_000] {
            w.clock.advance(wait);
            assert_eq!(w.vm.probe().await.reason.as_deref(), Some(DOWNLOADING_IMAGE));
            settled(&w.vm).await;
        }
        assert_eq!(fetches(&server), 3);
        assert_eq!(w.vm.fetcher.failures.load(Ordering::SeqCst), 3);
        let off = VmSettings { enabled: false, ..w.vm.settings() };
        w.vm.configure(off).await.unwrap();
        w.vm.configure(VmSettings { enabled: true, ..off }).await.unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while fetches(&server) < 4 {
            assert!(std::time::Instant::now() < deadline, "turning it on fetched nothing");
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert_eq!(settled(&w.vm).await.reason.as_deref(), Some(IMAGE_NOT_DOWNLOADED));
        assert_eq!(w.vm.fetcher.failures.load(Ordering::SeqCst), 1, "counted from none again");
        // A minute, not 15.
        w.clock.advance(59_000);
        w.vm.probe().await;
        assert_eq!(fetches(&server), 4);
        w.clock.advance(1_000);
        assert_eq!(w.vm.probe().await.reason.as_deref(), Some(DOWNLOADING_IMAGE));
        settled(&w.vm).await;
        assert_eq!(fetches(&server), 5);
    }

    /// An image that installs but that this machine cannot use (here, one
    /// built for another processor; on an Intel Mac, one with no bzImage)
    /// is a failure: the next fetch waits its backoff rather than starting
    /// again at once, over and over.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_image_installed_that_this_machine_cannot_use_backs_off() {
        let server = Server::start().await;
        let w = world(MockDriver::new(), Some(&server));
        let other = if image::this_arch() == "x86_64" { "aarch64" } else { "x86_64" };
        fetch::testing::publish_built_for(&server, &w.at.join("release"), "redpill", "0.3.0-redpill.2", "redpill-primary", other);
        assert_eq!(w.vm.probe().await.reason.as_deref(), Some(DOWNLOADING_IMAGE));
        let report = settled(&w.vm).await;
        assert!(!report.available);
        assert_eq!(report.reason.as_deref(), Some(IMAGE_NOT_DOWNLOADED));
        assert_eq!(image::find(w.vm.data()).unwrap_err(), image::OTHER_ARCH);
        assert_eq!(fetches(&server), 1);
        assert_eq!(w.vm.fetcher.failures.load(Ordering::SeqCst), 1);
        // Probed again and again within its minute: no second fetch.
        for _ in 0..3 {
            assert_eq!(w.vm.probe().await.reason.as_deref(), Some(IMAGE_NOT_DOWNLOADED));
        }
        assert_eq!(fetches(&server), 1);
        w.clock.advance(60_000);
        assert_eq!(w.vm.probe().await.reason.as_deref(), Some(DOWNLOADING_IMAGE));
        settled(&w.vm).await;
        assert_eq!(fetches(&server), 2);
        assert_eq!(w.vm.fetcher.failures.load(Ordering::SeqCst), 2);
    }

    /// A fetch first sweeps what an interrupted one left (a node restarted
    /// mid-download): its staging folder is gone once the image is in.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_fetch_sweeps_what_an_interrupted_one_left() {
        let server = Server::start().await;
        let w = world(MockDriver::new(), Some(&server));
        publish(&server, &w.at.join("release"), "redpill", "0.3.0-redpill.2", "redpill-primary");
        // A pid no process has (past the largest a system hands out).
        let left = image::images_dir(w.vm.data()).join(".fetch-4294967294");
        std::fs::create_dir_all(left.join("image")).unwrap();
        std::fs::write(left.join("pill-vm-image.tar.gz"), b"half a download").unwrap();
        w.vm.probe().await;
        assert!(settled(&w.vm).await.available);
        assert!(!left.exists());
    }

    /// Installs the guest image of release `version` in `w`, its manifest naming
    /// the guest agent `agent` (None: as an image from before they named one).
    fn install(w: &World, version: &str, agent: Option<u32>) {
        let at = w.at.join(format!("by-hand-{version}"));
        std::fs::create_dir_all(&at).unwrap();
        let packed = fetch::testing::packed_with(&at, version, image::this_arch(), agent, |_| {});
        fetch::install_file(w.vm.data(), &packed, &image::sha256_of(&packed).unwrap()).unwrap();
    }

    /// The version of the image in use.
    fn in_use(w: &World) -> String {
        image::find(w.vm.data()).unwrap().manifest.version
    }

    fn downloads(server: &Server) -> usize {
        server.asked().iter().filter(|p| p.ends_with(".tar.gz")).count()
    }

    /// Has `w`'s node, of release `version`, fetch from `server` anew.
    fn on_release(w: &World, server: &Server, version: &str) {
        w.vm.set_auto_fetch(Some(AutoFetch::trusting(&server.base, "redpill", pill_release::keys::test::fixture_root_for("redpill")).on_release(version)));
    }

    /// Waits until no fetch runs, the machine said to run VMs all the while.
    async fn refreshed(vm: &Arc<VmManager>) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        loop {
            let report = vm.report();
            assert!(report.available && report.reason.is_none(), "a refresh is no reason to run none: {report:?}");
            if !vm.fetching_image() {
                break;
            }
            assert!(std::time::Instant::now() < deadline, "the refresh never ended");
            tokio::time::sleep(std::time::Duration::from_millis(2)).await;
        }
    }

    /// A thread's VM in `w`.
    fn a_vm(w: &World, key: &str) -> String {
        let folder = w.vm.data().join("threads").join(key);
        std::fs::create_dir_all(&folder).unwrap();
        w.vm.assign(&Isolation { key: key.into(), compartment: None, label: String::new(), network: None }, &folder).unwrap()
    }

    fn boots(driver: &MockDriver, vm: &str) -> Vec<bool> {
        driver.did().iter().filter_map(|did| if let mock::Did::Boot { id, restored, .. } = did { (id == vm).then_some(*restored) } else { None }).collect()
    }

    fn booted_with(w: &World, id: &str) -> Option<String> {
        w.vm.by_id(id).unwrap().meta.read().unwrap().booted_image.as_ref().map(|image| image.version.clone())
    }

    /// `itm_01MAKXC1JYW7PQ4J689XD1D127`: an image from before manifests named
    /// their guest agent is replaced by the channel's newer one by itself, the
    /// machine said to run VMs all the while.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_image_whose_guest_agent_is_too_old_is_replaced_while_it_stays_in_use() {
        let server = Server::start().await;
        let w = world(MockDriver::new(), Some(&server));
        install(&w, "0.3.0-redpill.1", None);
        publish(&server, &w.at.join("release"), "redpill", "0.3.0-redpill.2", "redpill-primary");
        assert!(w.vm.probe().await.available);
        refreshed(&w.vm).await;
        assert_eq!(in_use(&w), "0.3.0-redpill.2");
        assert_eq!(image::find(w.vm.data()).unwrap().agent_protocol(), image::REQUIRED_AGENT_PROTOCOL);
        // Up to date: never asked again, however long.
        for _ in 0..3 {
            w.clock.advance(IMAGE_REFRESH_EVERY.as_millis() as u64);
            assert!(w.vm.probe().await.available);
            refreshed(&w.vm).await;
        }
        assert_eq!((fetches(&server), downloads(&server)), (1, 1));
    }

    /// An image of an older release than the node is replaced; one of the
    /// node's own or a later one is not, nor any on a build of no release, nor
    /// one built by hand.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_image_of_an_older_release_than_the_node_is_replaced() {
        let agent = Some(image::REQUIRED_AGENT_PROTOCOL);
        let server = Server::start().await;
        let w = world(MockDriver::new(), Some(&server));
        publish(&server, &w.at.join("release"), "redpill", "0.3.0-redpill.10", "redpill-primary");
        install(&w, "0.3.0-redpill.9", agent);
        w.vm.probe().await;
        refreshed(&w.vm).await;
        for (version, node) in [("0.3.0-redpill.9", "0.3.0-redpill.9"), ("0.3.0-redpill.9", "0.3.0-redpill.8"), ("mine", "0.3.0-redpill.10")] {
            install(&w, version, agent);
            on_release(&w, &server, node);
            w.vm.probe().await;
            refreshed(&w.vm).await;
            assert_eq!((in_use(&w).as_str(), fetches(&server)), (version, 0), "on {node}");
        }
        install(&w, "0.3.0-redpill.9", agent);
        on_release(&w, &server, "0.3.0-redpill.10");
        w.vm.probe().await;
        refreshed(&w.vm).await;
        assert_eq!((in_use(&w).as_str(), fetches(&server), downloads(&server)), ("0.3.0-redpill.10", 1, 1));
    }

    /// A release that ships no guest image (`--skip-vm-image`) is no failure:
    /// its manifest is read once an hour, nothing is downloaded, and turning the
    /// Isolated VM on again asks at once.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_release_without_a_guest_image_is_asked_again_in_an_hour() {
        let server = Server::start().await;
        let w = world(MockDriver::new(), Some(&server));
        install(&w, "0.3.0-redpill.1", None);
        publish_without_image(&server, "redpill", "0.3.0-redpill.2", "redpill-primary");
        let look = || async {
            assert!(w.vm.probe().await.available);
            refreshed(&w.vm).await;
            fetches(&server)
        };
        assert_eq!(look().await, 1);
        assert_eq!(w.vm.fetcher.refresh_failures.load(Ordering::SeqCst), 0, "no failure");
        w.clock.advance(IMAGE_REFRESH_EVERY.as_millis() as u64 - 1);
        assert_eq!((look().await, look().await), (1, 1));
        w.clock.advance(1);
        assert_eq!((look().await, look().await), (2, 2));
        // Off, nothing is asked; on again, at once.
        let off = VmSettings { enabled: false, ..w.vm.settings() };
        w.clock.advance(IMAGE_REFRESH_EVERY.as_millis() as u64);
        w.vm.configure(off).await.unwrap();
        w.vm.probe().await;
        assert_eq!(fetches(&server), 2);
        w.vm.configure(VmSettings { enabled: true, ..off }).await.unwrap();
        refreshed(&w.vm).await;
        assert_eq!(fetches(&server), 3);
        assert_eq!((in_use(&w).as_str(), downloads(&server)), ("0.3.0-redpill.1", 0));
        // The next release has one again.
        publish(&server, &w.at.join("release"), "redpill", "0.3.0-redpill.3", "redpill-primary");
        w.clock.advance(IMAGE_REFRESH_EVERY.as_millis() as u64);
        look().await;
        assert_eq!((in_use(&w).as_str(), downloads(&server)), ("0.3.0-redpill.3", 1));
    }

    /// A channel whose release is the image's own, or an older one (the node
    /// ahead of its channel): its manifest alone is read, once an hour.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_image_no_older_than_the_channels_is_never_downloaded_over() {
        for channels in ["0.3.0-redpill.2", "0.3.0-redpill.1"] {
            let server = Server::start().await;
            let w = world(MockDriver::new(), Some(&server));
            install(&w, "0.3.0-redpill.2", None);
            publish(&server, &w.at.join("release"), "redpill", channels, "redpill-primary");
            for _ in 0..3 {
                assert!(w.vm.probe().await.available);
                refreshed(&w.vm).await;
            }
            assert_eq!((in_use(&w).as_str(), fetches(&server), downloads(&server)), ("0.3.0-redpill.2", 1, 0), "{channels}");
            assert_eq!(w.vm.fetcher.refresh_failures.load(Ordering::SeqCst), 0, "{channels}");
        }
    }

    /// A refresh that fails (no manifest, a key the channel does not name, an
    /// image this machine cannot boot) leaves the image in use as it was, and
    /// waits longer each time. An image that goes missing meanwhile is fetched
    /// at once all the same.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_refresh_that_fails_leaves_the_image_in_use_and_backs_off() {
        let server = Server::start().await;
        let w = world(MockDriver::new(), Some(&server));
        install(&w, "0.3.0-redpill.1", None);
        let other = if image::this_arch() == "x86_64" { "aarch64" } else { "x86_64" };
        for (failures, wait) in [(1, 60_000), (2, 5 * 60_000), (3, 15 * 60_000)] {
            match failures {
                2 => publish(&server, &w.at.join("stranger"), "redpill", "0.3.0-redpill.2", "stranger"),
                3 => fetch::testing::publish_built_for(&server, &w.at.join("other"), "redpill", "0.3.0-redpill.2", "redpill-primary", other),
                _ => {}
            }
            assert!(w.vm.probe().await.available);
            refreshed(&w.vm).await;
            assert_eq!(w.vm.fetcher.refresh_failures.load(Ordering::SeqCst), failures);
            assert_eq!((in_use(&w).as_str(), fetches(&server)), ("0.3.0-redpill.1", failures as usize));
            w.clock.advance(wait - 1);
            w.vm.probe().await;
            refreshed(&w.vm).await;
            assert_eq!(fetches(&server), failures as usize, "within its backoff");
            if failures < 3 {
                w.clock.advance(1);
            }
        }
        assert!(!image::images_dir(w.vm.data()).join("0.3.0-redpill.2").exists(), "one of no use here was never put in place");
        publish(&server, &w.at.join("release"), "redpill", "0.3.0-redpill.3", "redpill-primary");
        std::fs::remove_file(image::images_dir(w.vm.data()).join("current")).unwrap();
        assert_eq!(w.vm.probe().await.reason.as_deref(), Some(DOWNLOADING_IMAGE));
        assert!(settled(&w.vm).await.available);
        assert_eq!(in_use(&w), "0.3.0-redpill.3");
    }

    /// Once a newer image is in place: a VM booted ahead that nothing used yet
    /// boots again with it by itself; one a command runs in is left alone; one
    /// asleep boots cold with it, its state being of the old one's root, and
    /// from then on is restored as ever.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_newer_image_reaches_the_vms_nothing_runs_in_and_disturbs_no_other() {
        let server = Server::start().await;
        let driver = MockDriver::new();
        let w = world(driver.clone(), None);
        install(&w, "0.3.0-redpill.1", Some(image::REQUIRED_AGENT_PROTOCOL));
        assert!(w.vm.probe().await.available);
        // Room for all of them awake: none is put to sleep for another.
        w.vm.configure(VmSettings { max_vms: 4, ..w.vm.settings() }).await.unwrap();
        let [ahead, busy, used, asleep] = ["thr_ahead", "thr_busy", "thr_used", "thr_asleep"].map(|key| a_vm(&w, key));
        drop(w.vm.connect(&asleep).await.unwrap());
        w.vm.sleep_all().await;
        assert!(w.vm.prewarm_now(&ahead).await.unwrap());
        w.vm.begin(&busy);
        drop(w.vm.connect(&busy).await.unwrap());
        w.vm.begin(&used);
        drop(w.vm.connect(&used).await.unwrap());
        w.vm.end(&used);

        publish(&server, &w.at.join("release"), "redpill", "0.3.0-redpill.2", "redpill-primary");
        on_release(&w, &server, "0.3.0-redpill.2");
        driver.boot_ms.store(100, Ordering::SeqCst);
        w.vm.probe().await;
        refreshed(&w.vm).await;
        // Before another fetch may run: nothing left to wait for.
        assert_eq!(w.vm.by_id(&ahead).unwrap().state(), VmState::Running);
        let new = Some("0.3.0-redpill.2".to_owned());
        let old = Some("0.3.0-redpill.1".to_owned());
        assert_eq!((boots(&driver, &ahead), booted_with(&w, &ahead)), (vec![false, false], new.clone()));
        for id in [&busy, &used] {
            drop(w.vm.connect(id).await.unwrap());
            assert_eq!((boots(&driver, id), booted_with(&w, id)), (vec![false], old.clone()), "{id} is left as it is");
        }
        drop(w.vm.connect(&asleep).await.unwrap());
        assert_eq!((boots(&driver, &asleep), booted_with(&w, &asleep)), (vec![false, false], new.clone()));
        w.vm.sleep_all().await;
        drop(w.vm.connect(&asleep).await.unwrap());
        assert_eq!(boots(&driver, &asleep), [false, false, true], "restored as ever");
        drop(w.vm.connect(&used).await.unwrap());
        assert_eq!((boots(&driver, &used), booted_with(&w, &used)), (vec![false, false], new), "with it once it slept");
    }

    /// An older release asked for by name with a downgrade allowed stays in use
    /// on a newer node, look after look and past a restart, though its channel
    /// has a newer one, and a refresh under way as it is installed does not put
    /// that one back. Any other install lets the node keep it up to date again.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_downgrade_asked_for_by_name_is_not_undone() {
        let agent = Some(image::REQUIRED_AGENT_PROTOCOL);
        let server = Server::start().await;
        let w = world(MockDriver::new(), None);
        for version in ["0.3.0-redpill.8", "0.3.0-redpill.9", "0.3.0-redpill.10"] {
            publish(&server, &w.at.join(version), "redpill", version, "redpill-primary");
        }
        let root = pill_release::keys::test::fixture_root_for("redpill").unwrap();
        install(&w, "0.3.0-redpill.10", agent);
        fetch::from_release_trusting(w.vm.data(), &server.base, "redpill", Some("0.3.0-redpill.9"), true, &root).await.unwrap();
        on_release(&w, &server, "0.3.0-redpill.10");
        for _ in 0..3 {
            assert!(w.vm.probe().await.available);
            refreshed(&w.vm).await;
            w.clock.advance(IMAGE_REFRESH_EVERY.as_millis() as u64);
        }
        assert_eq!((in_use(&w).as_str(), fetches(&server)), ("0.3.0-redpill.9", 0));
        let again = VmManager::new(w.vm.data(), Arc::new(MockDriver::new()), w.clock.clone(), PathBuf::from("pill-node"));
        again.set_overlay_formatter(None);
        again.set_auto_fetch(Some(AutoFetch::trusting(&server.base, "redpill", Some(root.clone())).on_release("0.3.0-redpill.10")));
        again.probe().await;
        refreshed(&again).await;
        assert_eq!((in_use(&w).as_str(), fetches(&server)), ("0.3.0-redpill.9", 0), "a node started again");
        // As one that began before it was asked for ends.
        let late = fetch::refresh(w.vm.data(), &server.base, "redpill", Some(&root)).await.unwrap_err();
        assert!(late.contains("another guest image was installed"), "{late}");
        assert_eq!(in_use(&w), "0.3.0-redpill.9");
        // By name again, no downgrade allowed: as any other install.
        fetch::from_release_trusting(w.vm.data(), &server.base, "redpill", Some("0.3.0-redpill.9"), false, &root).await.unwrap();
        w.vm.probe().await;
        refreshed(&w.vm).await;
        assert_eq!(in_use(&w), "0.3.0-redpill.10");
    }

    /// A newer release whose image has an older guest agent than the one in use
    /// (built from a stale tree) is refused, and waited out as any failure.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_newer_image_with_an_older_guest_agent_is_refused() {
        let server = Server::start().await;
        let w = world(MockDriver::new(), None);
        install(&w, "0.3.0-redpill.1", Some(image::REQUIRED_AGENT_PROTOCOL));
        publish_with_agent(&server, &w.at.join("stale"), "redpill", "0.3.0-redpill.2", "redpill-primary", None);
        on_release(&w, &server, "0.3.0-redpill.3");
        w.vm.probe().await;
        refreshed(&w.vm).await;
        assert_eq!((in_use(&w).as_str(), downloads(&server)), ("0.3.0-redpill.1", 1));
        assert_eq!(w.vm.fetcher.refresh_failures.load(Ordering::SeqCst), 1);
        assert!(!image::images_dir(w.vm.data()).join("0.3.0-redpill.2").exists());
        publish(&server, &w.at.join("release"), "redpill", "0.3.0-redpill.3", "redpill-primary");
        w.clock.advance(60_000);
        w.vm.probe().await;
        refreshed(&w.vm).await;
        assert_eq!(in_use(&w), "0.3.0-redpill.3");
    }

    /// Once a newer image is in use, those before it go, but for one a VM awake
    /// was booted with: that one goes once the VM sleeps, and it wakes with the
    /// newer.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_image_replaced_is_removed_once_no_vm_awake_was_booted_with_it() {
        let agent = Some(image::REQUIRED_AGENT_PROTOCOL);
        let server = Server::start().await;
        let driver = MockDriver::new();
        let w = world(driver.clone(), None);
        install(&w, "0.3.0-redpill.1", agent);
        install(&w, "0.3.0-redpill.2", agent);
        assert!(w.vm.probe().await.available);
        let id = a_vm(&w, "thr_awake");
        w.vm.begin(&id);
        drop(w.vm.connect(&id).await.unwrap());
        let there = |version: &str| image::images_dir(w.vm.data()).join(version).exists();
        // Installed long ago.
        for version in ["0.3.0-redpill.1", "0.3.0-redpill.2"] {
            let dir = std::fs::File::open(image::images_dir(w.vm.data()).join(version)).unwrap();
            dir.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(3600)).unwrap();
        }
        publish(&server, &w.at.join("release"), "redpill", "0.3.0-redpill.3", "redpill-primary");
        on_release(&w, &server, "0.3.0-redpill.3");
        w.vm.probe().await;
        refreshed(&w.vm).await;
        assert_eq!(in_use(&w), "0.3.0-redpill.3");
        assert!(!there("0.3.0-redpill.1"), "nothing uses it");
        assert!(there("0.3.0-redpill.2"), "a VM awake runs on it");
        // Nor is any removed while a VM boots: which it took is not said yet.
        w.vm.end(&id);
        w.vm.sleep_all().await;
        w.vm.by_id(&id).unwrap().set(VmState::Booting);
        w.vm.prune_images().await;
        assert!(there("0.3.0-redpill.2"));
        w.vm.by_id(&id).unwrap().set(VmState::Sleeping);
        w.vm.prune_images().await;
        assert!(!there("0.3.0-redpill.2") && there("0.3.0-redpill.3"));
        drop(w.vm.connect(&id).await.unwrap());
        assert_eq!((boots(&driver, &id), booted_with(&w, &id).as_deref()), (vec![false, false], Some("0.3.0-redpill.3")));
    }

    /// Nor is a fetch of harnesses that panics under way for good.
    #[tokio::test]
    async fn a_fetch_of_harnesses_that_panics_never_stops_the_next() {
        let w = world(MockDriver::new(), None);
        assert!(!w.vm.layer_fetch.running.swap(true, Ordering::SeqCst));
        let run = LayerRun { me: w.vm.clone(), asked: 0, failed: true };
        assert!(tokio::spawn(async move {
            let _run = run;
            panic!("a fetch that panics");
        })
        .await
        .unwrap_err()
        .is_panic());
        assert!(!w.vm.layer_fetch.running.load(Ordering::SeqCst) && w.vm.layer_fetch.went_wrong());
        assert!(!w.vm.layer_fetch.may(w.vm.clock.now()), "it waits as after any other");
    }

    /// A fetch that panics, or whose task is cancelled, is a failure as any
    /// other: the next runs, once its backoff is over.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_fetch_that_panics_or_is_cancelled_never_stops_the_next() {
        let server = Server::start().await;
        let w = world(MockDriver::new(), Some(&server));
        publish(&server, &w.at.join("release"), "redpill", "0.3.0-redpill.2", "redpill-primary");
        let begun = |newer: bool| {
            assert!(!w.vm.fetcher.running.swap(true, Ordering::SeqCst));
            FetchRun { me: w.vm.clone(), newer, ended: false }
        };
        let run = begun(false);
        assert!(tokio::spawn(async move {
            let _run = run;
            panic!("a fetch that panics");
        })
        .await
        .unwrap_err()
        .is_panic());
        let run = begun(true);
        let cancelled = tokio::spawn(async move {
            let _run = run;
            std::future::pending::<()>().await;
        });
        cancelled.abort();
        assert!(cancelled.await.unwrap_err().is_cancelled());
        assert!(!w.vm.fetching_image());
        assert_eq!((w.vm.fetcher.failures.load(Ordering::SeqCst), w.vm.fetcher.refresh_failures.load(Ordering::SeqCst)), (1, 1));
        assert_eq!(w.vm.probe().await.reason.as_deref(), Some(IMAGE_NOT_DOWNLOADED));
        assert_eq!(fetches(&server), 0, "within its backoff");
        w.clock.advance(60_000);
        w.vm.probe().await;
        assert!(settled(&w.vm).await.available);
    }

    /// A VM awake on an image whose guest agent is too old boots again at its
    /// next command once one that will do is installed, unless something else
    /// runs in it: kept awake by each try, it would never sleep and take it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_vm_whose_guest_agent_is_too_old_takes_the_newer_image_at_its_next_command() {
        let driver = MockDriver::new();
        let w = world(driver.clone(), None);
        install(&w, "0.3.0-redpill.1", None);
        assert!(w.vm.probe().await.available);
        let id = a_vm(&w, "thr_old");
        let command = || async {
            w.vm.begin(&id);
            drop(w.vm.connect(&id).await.unwrap());
        };
        command().await;
        w.vm.end(&id);
        command().await;
        assert_eq!(boots(&driver, &id).len(), 1, "no better image: as it is");
        install(&w, "0.3.0-redpill.2", Some(image::REQUIRED_AGENT_PROTOCOL));
        command().await;
        assert_eq!(boots(&driver, &id).len(), 1, "another command runs in it");
        w.vm.end(&id);
        w.vm.end(&id);
        command().await;
        assert_eq!((boots(&driver, &id), booted_with(&w, &id).as_deref()), (vec![false, false], Some("0.3.0-redpill.2")));
        w.vm.end(&id);
        command().await;
        assert_eq!(boots(&driver, &id).len(), 2, "once");
    }

    /// An image built by hand again under its own version (`build.sh` names one
    /// for the day) takes the place of the one before: a VM asleep since boots
    /// cold with it, its old guest agent gone with its state. The very same image
    /// installed again changes nothing. One kept with no sums may be either: it
    /// boots cold once.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_state_is_not_restored_on_another_image_of_the_same_version() {
        let driver = MockDriver::new();
        let w = world(driver.clone(), None);
        let agent = Some(image::REQUIRED_AGENT_PROTOCOL);
        let built = |root: &[u8]| {
            let from = w.at.join("built");
            std::fs::create_dir_all(&from).unwrap();
            let packed = fetch::testing::packed_with(&from, "2026.12.29", image::this_arch(), agent, |_| {});
            let from = from.join("built-2026.12.29");
            std::fs::write(from.join("rootfs.img"), root).unwrap();
            let mut manifest: serde_json::Value = serde_json::from_slice(&std::fs::read(from.join("manifest.json")).unwrap()).unwrap();
            manifest["rootfs_sha256"] = image::sha256_of(&from.join("rootfs.img")).unwrap().into();
            std::fs::write(from.join("manifest.json"), manifest.to_string()).unwrap();
            std::fs::remove_file(packed).unwrap();
            image::install(w.vm.data(), &from).unwrap();
        };
        built(b"a root");
        assert!(w.vm.probe().await.available);
        let id = a_vm(&w, "thr_rebuilt");
        let wakes = || async {
            w.vm.sleep_all().await;
            drop(w.vm.connect(&id).await.unwrap());
            *boots(&driver, &id).last().unwrap()
        };
        assert!(!wakes().await, "its first boot");
        assert!(wakes().await, "restored");
        built(b"a root");
        assert!(wakes().await, "the very same image");
        w.vm.sleep_all().await;
        built(b"another root");
        assert!(!wakes().await, "another image of its version");
        assert!(wakes().await, "restored on that one as ever");
        // Kept with no sums, by an older node: which build of its version it is
        // of is not known. They are kept from then on.
        w.vm.by_id(&id).unwrap().meta.write().unwrap().booted_image.as_mut().unwrap().sums.clear();
        assert!(!wakes().await, "kept with no sums");
        assert!(wakes().await, "its sums kept as it booted");
        w.vm.sleep_all().await;
        built(b"a third root");
        assert!(!wakes().await);
    }

    /// A saved state of another driver's, of other shares or of another image, whose
    /// mark will not go: the VM is asleep still and not booted, rather than restored
    /// from it, and boots cold once it goes.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_state_of_no_use_whose_mark_will_not_go_is_not_restored() {
        let driver = MockDriver::new();
        let w = world(driver.clone(), None);
        install(&w, "0.3.0-redpill.1", Some(image::REQUIRED_AGENT_PROTOCOL));
        assert!(w.vm.probe().await.available);
        let id = a_vm(&w, "thr_marked");
        drop(w.vm.connect(&id).await.unwrap());
        let mark = image::instances_dir(w.vm.data()).join(&id).join("state").join(driver::SAVED);
        type Change = fn(&mut Meta);
        let changes: [(&str, Change); 3] = [
            ("driver", |meta| meta.driver = Some(VmDriverKind::Libkrun)),
            ("shares", |meta| meta.booted_harnesses = !meta.booted_harnesses),
            ("image", |meta| meta.booted_image.as_mut().unwrap().sums = vec!["another".into()]),
        ];
        for (what, change) in changes {
            w.vm.sleep_all().await;
            let vm = w.vm.by_id(&id).unwrap();
            change(&mut vm.meta.write().unwrap());
            std::fs::remove_file(&mark).unwrap();
            std::fs::create_dir_all(mark.join("in")).unwrap();
            let before = boots(&driver, &id).len();
            assert!(w.vm.connect(&id).await.is_err(), "{what}");
            assert_eq!((boots(&driver, &id).len(), vm.state()), (before, VmState::Sleeping), "{what}");
            std::fs::remove_dir(mark.join("in")).unwrap();
            drop(w.vm.connect(&id).await.unwrap());
            assert_eq!(boots(&driver, &id)[before..], [false], "{what}");
        }
    }

    /// A state saved by a node that kept no image is of the one in use as the
    /// newer node starts, and is restored on that one alone.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_state_from_before_images_were_kept_is_of_the_image_in_use_then() {
        let w = world(MockDriver::new(), None);
        install(&w, "0.3.0-redpill.1", Some(image::REQUIRED_AGENT_PROTOCOL));
        w.vm.probe().await;
        let (same, other) = (a_vm(&w, "thr_same"), a_vm(&w, "thr_other"));
        for id in [&same, &other] {
            drop(w.vm.connect(id).await.unwrap());
        }
        w.vm.sleep_all().await;
        for id in [&same, &other] {
            let mut meta: serde_json::Value = serde_json::from_slice(&image::read_meta(w.vm.data(), id).unwrap()).unwrap();
            assert!(meta.as_object_mut().unwrap().remove("booted_image").is_some());
            assert!(!image::instances_dir(w.vm.data()).join(id).join("vm.json").exists(), "nothing of it where its VMM may write");
            image::write_meta(w.vm.data(), id, meta.to_string().as_bytes()).unwrap();
        }
        let driver = MockDriver::new();
        let start = || VmManager::new(w.vm.data(), Arc::new(driver.clone()), w.clock.clone(), PathBuf::from("pill-node"));
        let again = start();
        again.set_overlay_formatter(None);
        again.probe().await;
        drop(again.connect(&same).await.unwrap());
        assert_eq!(boots(&driver, &same), [true]);
        // Replaced, and the node started once more before the other woke.
        install(&w, "0.3.0-redpill.2", Some(image::REQUIRED_AGENT_PROTOCOL));
        let again = start();
        again.set_overlay_formatter(None);
        again.probe().await;
        drop(again.connect(&other).await.unwrap());
        assert_eq!(boots(&driver, &other), [false]);
    }

    /// `running` is VM `id` of the manager's, its folder at `dir`.
    async fn up_in(w: &World, id: &str, dir: PathBuf, running: Box<dyn Running>) {
        let meta = Meta { id: id.into(), key: format!("thr-{id}"), compartment: None, label: String::new(), folder: dir.clone(), resolved: None, started_at: 0, driver: Some(VmDriverKind::Mock), network: None, booted_network: None, booted_harnesses: false, booted_muse_policy: false, booted_image: None };
        let vm = VmManager::vm(meta, dir, 0);
        vm.set(VmState::Running);
        *vm.slot.lock().await = Some(running);
        w.vm.vms.lock().unwrap().insert(id.into(), Arc::new(vm));
    }

    /// A VM that holds the thread it is stopped on until it is let go, as one whose
    /// processes do not stop.
    #[derive(Clone, Default)]
    struct HoldsItsThread {
        /// How many are being stopped, and whether they are let go.
        now: Arc<(std::sync::Mutex<(usize, bool)>, std::sync::Condvar)>,
    }

    #[async_trait::async_trait]
    impl Running for HoldsItsThread {
        fn restored(&self) -> bool {
            false
        }
        fn can_save(&self) -> bool {
            false
        }
        async fn connect(&self) -> anyhow::Result<Box<dyn driver::GuestStream>> {
            anyhow::bail!("nothing connects to it here")
        }
        async fn balloon(&self, _: u32) -> anyhow::Result<()> {
            Ok(())
        }
        async fn save(self: Box<Self>) -> anyhow::Result<()> {
            anyhow::bail!("it is never saved here")
        }
        async fn stop(self: Box<Self>) -> anyhow::Result<()> {
            driver::aside(|| {
                let (now, told) = &*self.now;
                let mut now = now.lock().unwrap();
                now.0 += 1;
                // (Not without end, so that the test fails where it holds up the others.)
                drop(told.wait_timeout_while(now, std::time::Duration::from_secs(20), |now| !now.1).unwrap());
            });
            Ok(())
        }
        fn gone(&self) -> Option<String> {
            None
        }
    }

    /// One that holds its thread as it is put to sleep holds up neither the others nor
    /// whoever gives up waiting for them all, as the bound on a node's stop does.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_vm_that_holds_its_thread_holds_up_no_other_as_the_node_stops() {
        holds_up_no_other(async |vm| vm.sleep_all().await).await;
    }

    /// Nor as VMs are turned off.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_vm_that_holds_its_thread_holds_up_no_other_as_all_are_stopped() {
        holds_up_no_other(async |vm| vm.stop_all().await).await;
    }

    async fn holds_up_no_other(ends_all: impl AsyncFnOnce(&VmManager)) {
        const VMS: [&str; 3] = ["vm-held-a", "vm-held-b", "vm-held-c"];
        let (w, held) = (world(MockDriver::new(), None), HoldsItsThread::default());
        for id in VMS {
            up_in(&w, id, w.at.join(id), Box::new(held.clone())).await;
        }
        let all_held = async {
            while held.now.0.lock().unwrap().0 < VMS.len() {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
        };
        tokio::select! {
            biased;
            () = ends_all(&w.vm) => panic!("each held up the next, and who waited for them"),
            () = all_held => {}
        }
        held.now.0.lock().unwrap().1 = true;
        held.now.1.notify_all();
    }

    /// DUR-1 (Review 2 Minor 2): a stopping node puts its VMs to sleep all
    /// at once. Each VM's save waits until every other one's has begun (a
    /// barrier as wide as the VMs): put to sleep one after another, the
    /// first save would wait for ever.
    #[tokio::test]
    async fn every_vm_goes_to_sleep_at_once_when_the_node_stops() {
        const VMS: [&str; 3] = ["vm-sleep-a", "vm-sleep-b", "vm-sleep-c"];
        let driver = MockDriver { save_gate: Some(Arc::new(tokio::sync::Barrier::new(VMS.len()))), ..MockDriver::new() };
        let w = world(driver.clone(), None);
        for id in VMS {
            let dir = w.at.join(id);
            std::fs::create_dir_all(&dir).unwrap();
            let spec = BootSpec {
                id: id.into(),
                instance: dir.clone(),
                pids: w.at.join(format!("{id}.pids")),
                guest_socket: dir.join("guest.sock"),
                kernel: dir.join("kernel"),
                kernel_format: None,
                initrd: None,
                rootfs: dir.join("rootfs"),
                overlay: dir.join("overlay"),
                cmdline: String::new(),
                cpus: 1,
                memory_mb: 512,
                shares: Vec::new(),
                state: dir.join("state"),
                console_log: dir.join("console.log"),
                network: None,
            };
            up_in(&w, id, dir, driver.boot(&spec).await.unwrap()).await;
        }
        tokio::time::timeout(std::time::Duration::from_secs(10), w.vm.sleep_all()).await.expect("the VMs were put to sleep one after another: the first save waited for ever on the others");
        let did = driver.did();
        for id in VMS {
            assert!(did.contains(&mock::Did::Save { id: id.into() }), "{id} was not saved: {did:?}");
            assert_eq!(w.vm.by_id(id).expect("still known").state(), VmState::Sleeping, "{id}");
        }
    }

    /// A VM that says when it is asked to stop, and stops when it is let.
    #[derive(Clone, Default)]
    struct StopsWhenLet {
        asked: Arc<tokio::sync::Notify>,
        lets: Arc<tokio::sync::Notify>,
    }

    #[async_trait::async_trait]
    impl Running for StopsWhenLet {
        fn restored(&self) -> bool {
            false
        }
        fn can_save(&self) -> bool {
            false
        }
        async fn connect(&self) -> anyhow::Result<Box<dyn driver::GuestStream>> {
            anyhow::bail!("nothing connects to it here")
        }
        async fn balloon(&self, _: u32) -> anyhow::Result<()> {
            Ok(())
        }
        async fn save(self: Box<Self>) -> anyhow::Result<()> {
            anyhow::bail!("it is never saved here")
        }
        async fn stop(self: Box<Self>) -> anyhow::Result<()> {
            self.asked.notify_one();
            self.lets.notified().await;
            Ok(())
        }
        fn gone(&self) -> Option<String> {
            None
        }
    }

    const UP: &str = "vm-up";
    const SOON: std::time::Duration = std::time::Duration::from_secs(10);

    /// A manager with one VM up, its folder there.
    async fn one_up() -> (World, StopsWhenLet) {
        let w = world(MockDriver::new(), None);
        let (dir, running) = (image::instances_dir(w.vm.data()).join(UP), StopsWhenLet::default());
        std::fs::create_dir_all(&dir).unwrap();
        let meta = Meta { id: UP.into(), key: "thr_up".into(), compartment: None, label: String::new(), folder: dir.clone(), resolved: None, started_at: 0, driver: Some(VmDriverKind::Mock), network: None, booted_network: None, booted_harnesses: false, booted_muse_policy: false, booted_image: None };
        image::write_meta(w.vm.data(), UP, &serde_json::to_vec(&meta).unwrap()).unwrap();
        let vm = VmManager::vm(meta, dir, 0);
        vm.set(VmState::Running);
        *vm.slot.lock().await = Some(Box::new(running.clone()));
        w.vm.vms.lock().unwrap().insert(UP.into(), Arc::new(vm));
        (w, running)
    }

    fn is_there(vm: &VmManager) -> bool {
        vm.by_id(UP).is_some() || image::instances_dir(vm.data()).join(UP).exists()
    }

    /// A VM is stopped though a process of it outlives that: its folder, and the record of
    /// its processes, stay until that one has ended, and its thread, removed meanwhile, is
    /// not let out before: as the node starts again too, which does not take it for a VM of
    /// the thread's any more. Whatever modes the VMM gave its folder.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_stopped_vm_goes_once_its_last_process_has_ended() {
        use crate::vm::pids::{Proc, Record};
        use std::os::unix::fs::PermissionsExt;
        for (restarted, mode) in [(false, 0o700), (true, 0o700), (true, 0o000)] {
            let Some((held, mut tracer)) = linux::tests::one_that_will_not_end().await else { return };
            let (w, running) = one_up().await;
            running.lets.notify_one();
            w.vm.keep_in("thr_up").unwrap();
            let (kept, of) = (image::pids_path(w.vm.data(), UP), Proc::of(held.id().unwrap()).unwrap());
            Record::naming(&kept, &[], &[of]);
            let folder = image::instances_dir(w.vm.data()).join(UP);
            let waits = |vm: &VmManager, what: &str| {
                let how = format!("{what} {restarted} {mode:o}");
                assert!(of.is_there() && folder.exists() && image::meta_path(vm.data(), UP).exists(), "{how}");
                assert_eq!(Record::read(&kept).unwrap().unwrap().named(), (vec![], vec![of]), "{how}");
                assert!(vm.by_id(UP).is_none() && vm.id_for("thr_up").is_none(), "{how}");
                assert_eq!((vm.unremoved.left(), vm.owed.vm_ids(), owed::Owed::load(vm.data()).vm_ids()), (vec![UP.to_owned()], vec![UP.to_owned()], vec![UP.to_owned()]), "{how}");
                assert!(vm.is_kept_in("thr_up"), "{how}");
                assert_eq!(vm.left_keys(), Some(HashSet::from(["thr_up".to_owned()])), "{how}");
            };
            let shut = || std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(mode)).unwrap();
            shut();
            assert!(w.vm.stop_for_good("thr_up").await.unwrap());
            waits(&w.vm, "stopped");
            shut();
            let vm = if restarted { VmManager::new(w.vm.data(), Arc::new(MockDriver::new()), w.clock.clone(), PathBuf::from("pill-node")) } else { w.vm.clone() };
            waits(&vm, "the node is up");
            vm.removed("thr_up");
            waits(&vm, "its thread removed");
            vm.remove_leftovers();
            waits(&vm, "looked at again");
            tracer.kill().await.unwrap();
            shut();
            vm.remove_leftovers();
            assert!(!of.is_there() && !is_there(&vm) && !kept.exists() && !image::meta_path(vm.data(), UP).exists(), "{restarted} {mode:o}");
            assert!(vm.unremoved.ids().is_empty() && vm.owed.vm_ids().is_empty() && !vm.is_kept_in("thr_up") && !vm.data().join("vm-owed.json").exists(), "{restarted} {mode:o}");
            assert_eq!(vm.left_keys(), Some(HashSet::new()), "{restarted} {mode:o}");
        }
    }

    /// No record of a VM's processes is found while the disk it is on is away: nothing of the
    /// VM is taken for ended then, though that disk is back, and the VM's folder there, by the
    /// time that is looked for.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_record_not_found_on_a_disk_that_is_away_says_nothing_of_what_runs() {
        use crate::vm::pids::Record;
        let w = world(MockDriver::new(), None);
        let data = w.vm.data();
        let (vm, disk, away) = (data.join("vm"), data.join("disk"), data.join("away"));
        std::fs::create_dir_all(image::instances_dir(data).join(UP)).unwrap();
        let at = image::pids_path(data, UP);
        assert!(Record::read(&at).unwrap().is_none() && w.vm.has_ended(UP), "none was ever kept");
        std::fs::rename(&vm, &disk).unwrap();
        std::os::unix::fs::symlink(&disk, &vm).unwrap();
        assert!(Record::read(&at).unwrap().is_none() && w.vm.has_ended(UP), "nor on another disk");
        std::fs::rename(&disk, &away).unwrap();
        assert_eq!(Record::read(&at).unwrap_err().kind(), std::io::ErrorKind::NotFound);
        assert_eq!(linux::reap_stale(data, UP), Some(linux::Reaped { killed: 0, left: 1 }));
        assert!(!w.vm.has_ended(UP));
        std::fs::rename(&away, &disk).unwrap();
        // One that says nothing is as none, for good: it holds no VM back.
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(&at, "").unwrap();
        assert!(Record::read(&at).unwrap().is_none() && w.vm.has_ended(UP));
    }

    /// A thread's next VM has the harness sessions of the one stopped, whatever modes that
    /// one's VMM gave its folder and its scratch folder. (Root is let in by any.)
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_sessions_of_a_vm_are_kept_whatever_modes_its_folders_have() {
        use std::os::unix::fs::PermissionsExt;
        for (folder, tmp) in [(0o300, 0o755), (0o400, 0o755), (0o600, 0o755), (0o000, 0o755), (0o700, 0o000), (0o700, 0o400), (0o500, 0o500), (0o000, 0o000)] {
            let how = format!("{folder:o} {tmp:o}");
            let (w, running) = one_up().await;
            running.lets.notify_one();
            w.vm.keep_in("thr_up").unwrap();
            let dir = image::instances_dir(w.vm.data()).join(UP);
            std::fs::create_dir_all(dir.join("tmp").join(sessions::CODEX)).unwrap();
            std::fs::write(dir.join("tmp").join(sessions::CODEX).join("s.jsonl"), "theirs").unwrap();
            for (path, mode) in [(dir.join("tmp"), tmp), (dir.clone(), folder)] {
                std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
            }
            assert!(w.vm.stop_and_remove(UP, true).await.unwrap(), "{how}");
            let kept = std::fs::read_to_string(w.vm.sessions_at("thr_up").unwrap().join(sessions::CODEX).join("s.jsonl"));
            assert_eq!(kept.ok().as_deref(), Some("theirs"), "{how}");
            assert!(!dir.exists() && w.vm.owed.vm_ids().is_empty() && w.vm.unremoved.ids().is_empty(), "{how}");
        }
    }

    /// What was being kept of a VM as it was stopped for good is not there after it:
    /// the stop waits for whoever began, and nobody begins once it is asked for.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn nothing_is_kept_of_a_vm_after_it_is_stopped_for_good() {
        let (w, running) = one_up().await;
        running.lets.notify_one();
        let up = w.vm.by_id(UP).unwrap();
        let stop = {
            // As `keep_meta` has it, past its look at whether the VM is stopping.
            let _writing = up.writing.lock().unwrap();
            let keeping = up.meta.read().unwrap().clone();
            let manager = w.vm.clone();
            let stop = tokio::spawn(async move { manager.stop_and_remove(UP, false).await });
            let by = std::time::Instant::now() + SOON;
            while !up.is_stopping() {
                assert!(std::time::Instant::now() < by, "it was never asked to stop");
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
            assert!(is_there(&w.vm), "it did not wait");
            w.vm.write_meta(&keeping).unwrap();
            stop
        };
        assert!(tokio::time::timeout(SOON, stop).await.expect("in time").unwrap().unwrap());
        w.vm.keep_meta(&up);
        assert!(!is_there(&w.vm) && !image::meta_path(w.vm.data(), UP).exists());
        assert!(w.vm.unremoved.ids().is_empty(), "nothing of it is still to go");
    }

    /// From before a VM that is stopped is no VM's until its folders are gone, the loop
    /// leaves them to the stop, and its thread let out is noted.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_vm_being_stopped_is_removed_by_that_alone() {
        let (w, running) = one_up().await;
        running.lets.notify_one();
        let up = w.vm.by_id(UP).unwrap();
        let stop = {
            // Held up where it is no VM's next.
            let writing = up.writing.lock().unwrap();
            let manager = w.vm.clone();
            let stop = tokio::spawn(async move { manager.stop_and_remove(UP, false).await });
            let by = std::time::Instant::now() + SOON;
            let wait = |what: &dyn Fn() -> bool| {
                while !what() {
                    assert!(std::time::Instant::now() < by, "it never came to that");
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
            };
            wait(&|| up.is_stopping());
            let vms = w.vm.vms.lock().unwrap();
            drop(writing);
            wait(&|| w.vm.unremoved.contains(UP));
            assert!(vms.contains_key(UP), "it is one or the other throughout");
            w.vm.remove_leftovers();
            assert!(image::instances_dir(w.vm.data()).join(UP).exists() && image::meta_path(w.vm.data(), UP).exists());
            w.vm.let_out("thr_up").unwrap();
            assert!(w.vm.let_out_at(UP, "thr_up").exists());
            stop
        };
        assert!(tokio::time::timeout(SOON, stop).await.expect("in time").unwrap().unwrap());
        assert!(!is_there(&w.vm) && w.vm.unremoved.ids().is_empty());
    }

    /// Waits until the VM of [`one_up`] is no VM's.
    async fn no_vms_any_more(vm: &VmManager) {
        let by = std::time::Instant::now() + SOON;
        while vm.by_id(UP).is_some() {
            assert!(std::time::Instant::now() < by, "it is a VM still");
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    }

    /// A stop that is to keep the sessions of a VM moves nothing in its folder, nor out of
    /// it, while somebody else removes that, nor of what a stop before it left, which kept
    /// none. The first to have the VM keeps them where it is to.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_later_stop_moves_nothing_in_a_folder_the_first_removes() {
        // Whether it is a VM still as the stop has its slot, and whether somebody removes its
        // folders by then and for a while.
        for (is_vm, held, gone) in [(true, false, false), (false, true, false), (false, true, true), (false, false, false), (true, true, false)] {
            let (w, running) = one_up().await;
            running.lets.notify_one();
            w.vm.keep_in("thr_up").unwrap();
            let up = w.vm.by_id(UP).unwrap();
            let tmp = up.dir.join("tmp");
            // Whole, and as a copy cut short set it aside.
            let folders = [sessions::PI.to_owned(), format!(".pill-before-{}", sessions::CODEX)];
            for folder in &folders {
                std::fs::create_dir_all(tmp.join(folder)).unwrap();
                std::fs::write(tmp.join(folder).join("s.jsonl"), "x").unwrap();
            }
            let kept = w.vm.sessions_at("thr_up").unwrap();
            let mut slot = up.slot.lock().await;
            let manager = w.vm.clone();
            let mut stop = tokio::spawn(async move { manager.stop_and_remove(UP, true).await });
            // It has the VM, and waits for its slot.
            comes_to(&up, VmState::Stopping).await;
            if !is_vm {
                // As the stop before it, which has the slot until the VM is no VM's.
                slot.take();
                w.vm.vms.lock().unwrap().remove(UP);
            }
            if held {
                let mut first = w.vm.unremoved.removing(UP).unwrap();
                drop(slot);
                // Past where it would have taken them, and waiting for the first.
                no_vms_any_more(&w.vm).await;
                assert!(tokio::time::timeout(std::time::Duration::from_millis(100), &mut stop).await.is_err(), "it did not wait");
                assert!(folders.iter().all(|folder| tmp.join(folder).join("s.jsonl").exists()) && !kept.exists());
                first.gone = gone;
                drop(first);
            } else {
                drop(slot);
            }
            assert!(tokio::time::timeout(SOON, stop).await.expect("in time").unwrap().unwrap());
            assert!(!is_there(&w.vm) && w.vm.unremoved.ids().is_empty());
            let has = [sessions::PI, sessions::CODEX].map(|folder| kept.join(folder).join("s.jsonl").exists());
            assert_eq!(has, [is_vm && !held; 2]);
        }
    }

    /// A stop of a VM whose folders somebody else removes waits for that, and removes what
    /// it leaves.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_second_stop_waits_for_the_first_to_remove_the_vm() {
        for gone in [false, true] {
            let (w, running) = one_up().await;
            running.lets.notify_one();
            let mut first = w.vm.unremoved.removing(UP).unwrap();
            let manager = w.vm.clone();
            let mut stop = tokio::spawn(async move { manager.stop_and_remove(UP, false).await });
            no_vms_any_more(&w.vm).await;
            // (However slow the machine is, one that waits passes this.)
            assert!(tokio::time::timeout(std::time::Duration::from_millis(100), &mut stop).await.is_err(), "it did not wait");
            assert!(image::instances_dir(w.vm.data()).join(UP).exists());
            first.gone = gone;
            drop(first);
            assert!(tokio::time::timeout(SOON, stop).await.expect("in time").unwrap().unwrap());
            assert!(!is_there(&w.vm) && w.vm.unremoved.ids().is_empty());
        }
    }

    /// A VM that was stopped, and a process of which outlived that, or may have, is no VM any
    /// more, and no stop fails for it; but its folder stays, with the pidfile that says so,
    /// and its thread is not let out though it is removed: as the node starts again too. Once
    /// that has ended all of it goes, whatever modes the VMM gave its folder. The thread's
    /// harness sessions are its next VM's at once.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 10)]
    async fn a_stopped_vm_stays_while_a_process_of_it_outlives_the_stop() {
        let Some(python) = linux::tests::python() else {
            eprintln!("SKIPPED: python3 is not here");
            return;
        };
        let stays_while = |keep: bool, name: &'static str, unread: bool, restarted: bool, mode: u32, python: PathBuf| async move {
            use std::os::unix::fs::PermissionsExt;
            let how = format!("{keep} {name} {unread} {restarted} {mode:o}");
            let (w, running) = one_up().await;
            running.lets.notify_one();
            w.vm.keep_in("thr_up").unwrap();
            let dir = image::instances_dir(w.vm.data()).join(UP);
            std::fs::create_dir_all(dir.join("tmp").join(sessions::CODEX)).unwrap();
            std::fs::write(dir.join("tmp").join(sessions::CODEX).join("s.jsonl"), "x").unwrap();
            let mut left = linux::tests::one_that_is_ending(&python, &dir);
            std::fs::write(dir.join(name), format!("{}\n", left.id())).unwrap();
            let held = match unread {
                true => match linux::tests::unreadable(&dir.join(name)) {
                    Some(held) => Some(held),
                    None => {
                        let _ = (left.kill(), left.wait());
                        return;
                    }
                },
                false => None,
            };
            let modes = || std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(mode)).unwrap();
            modes();
            let stopped = w.vm.stop_and_remove(UP, keep).await;
            let there = |vm: &VmManager| (vm.by_id(UP).is_some(), dir.join(name).exists(), image::meta_path(vm.data(), UP).exists(), vm.unremoved.left(), vm.owed.vm_ids());
            let after_stop = there(&w.vm);
            let session = w.vm.sessions_at("thr_up").unwrap().join(sessions::CODEX).join("s.jsonl").exists();
            let whose = w.vm.left_keys();
            modes();
            let vm = if restarted { VmManager::new(w.vm.data(), Arc::new(MockDriver::new()), w.clock.clone(), PathBuf::from("pill-node")) } else { w.vm.clone() };
            vm.removed("thr_up");
            vm.remove_leftovers();
            let after_removal = (there(&vm), vm.has_mark("thr_up"), vm.owed.threads());
            let runs = left.try_wait().unwrap().is_none();
            let _ = (left.kill(), left.wait());
            drop(held);
            assert!(runs, "{how}: the premise");
            let stays = (false, true, true, vec![UP.to_owned()], vec![UP.to_owned()]);
            assert!(stopped.unwrap(), "{how}");
            assert_eq!(after_stop, stays, "{how}");
            assert_eq!(session, keep, "{how}");
            assert_eq!(whose, Some(HashSet::from(["thr_up".to_owned()])), "{how}");
            assert_eq!(after_removal, (stays, true, vec!["thr_up".to_owned()]), "{how}");
            modes();
            vm.remove_leftovers();
            assert_eq!(there(&vm), (false, false, false, vec![], vec![]), "{how}");
            assert_eq!(vm.left_keys(), Some(HashSet::new()), "{how}");
            assert!(!dir.exists() && !vm.has_mark("thr_up") && vm.owed.threads().is_empty() && !vm.data().join("vm-owed.json").exists(), "{how}");
            assert!(!vm.sessions_at("thr_up").unwrap().exists(), "{how}");
        };
        // (At once: each waits for seconds, and does little else.)
        let cases = [
            (true, linux::VMM_PID, false, false, 0o700),
            (false, linux::VMM_PID, false, true, 0o700),
            (false, linux::FSD_PID, false, false, 0o700),
            (false, linux::VMM_PID, true, false, 0o700),
            (true, linux::VMM_PID, true, true, 0o700),
            (false, linux::VMM_PID, false, false, 0o400),
            (false, linux::FSD_PID, false, true, 0o500),
            (false, linux::VMM_PID, false, false, 0o600),
            (false, linux::VMM_PID, false, true, 0o000),
            (true, linux::VMM_PID, false, false, 0o400),
            (true, linux::FSD_PID, false, true, 0o000),
        ];
        let all: Vec<_> = cases.into_iter().map(|(keep, name, unread, restarted, mode)| tokio::spawn(stays_while(keep, name, unread, restarted, mode, python.clone()))).collect();
        for one in all {
            one.await.unwrap();
        }
    }

    /// While what a VM is is written to a slow disk, the VMs are looked at and changed
    /// all the same; and what is on disk in the end is the last change, though it was
    /// made while an earlier one waited to be written.
    #[tokio::test]
    async fn a_slow_write_of_what_a_vm_is_holds_up_no_look_at_the_vms() {
        let (w, id) = bootable(MockDriver::new()).await;
        let up = w.vm.by_id(&id).unwrap();
        let folder = w.vm.data().join("threads").join(KEY);
        let labels = || w.vm.report().active.iter().map(|vm| vm.label.clone()).collect::<Vec<_>>();
        let (said, told) = std::sync::mpsc::channel();
        std::thread::scope(|threads| {
            // The disk is slow for as long as this is held.
            let writing = up.writing.lock().unwrap();
            for label in ["first", "second"] {
                let (vm, folder) = (&w.vm, &folder);
                threads.spawn(move || vm.assign(&Isolation { key: KEY.into(), compartment: None, label: label.into(), network: None }, folder).unwrap());
                let (said, labels) = (said.clone(), &labels);
                // On a thread of its own: held up, it fails this and does not hang it.
                threads.spawn(move || {
                    let by = std::time::Instant::now() + SOON;
                    while labels() != [label] && std::time::Instant::now() < by {
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                    let _ = said.send(labels());
                });
                let seen = told.recv_timeout(SOON * 2);
                if seen.as_deref().ok() != Some(&[label.to_owned()][..]) {
                    drop(writing);
                    panic!("held up by the write: {seen:?}");
                }
            }
            assert_eq!(w.vm.kept_meta(&id).ok().unwrap().label, "", "it is not written yet");
            drop(writing);
        });
        assert_eq!(w.vm.kept_meta(&id).ok().unwrap(), *up.meta.read().unwrap());
        assert_eq!(labels(), ["second"]);
    }

    /// The disk that what `vm` is is written to, slow from now until it is let go of, or
    /// for so long that whoever would do that was held up: whether it was let go of.
    fn slow_disk(vm: &Arc<Vm>) -> (std::sync::mpsc::Sender<()>, std::thread::JoinHandle<bool>) {
        let (began, begun) = std::sync::mpsc::channel();
        let (lets, let_go) = std::sync::mpsc::channel::<()>();
        let vm = vm.clone();
        let disk = std::thread::spawn(move || {
            let _writing = vm.writing.lock().unwrap();
            began.send(()).unwrap();
            let_go.recv_timeout(SOON).is_ok()
        });
        begun.recv().unwrap();
        (lets, disk)
    }

    /// Waits until `vm` is in `state`.
    async fn comes_to(vm: &Vm, state: VmState) {
        let by = std::time::Instant::now() + SOON;
        while vm.state() != state {
            assert!(std::time::Instant::now() < by, "it is {:?} and never {state:?}", vm.state());
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    }

    /// Who asked for a VM goes as what it is is still written: it runs on, for the next to
    /// ask, and the write goes on to its end.
    #[tokio::test]
    async fn a_vm_runs_on_though_who_booted_it_goes_as_it_is_kept() {
        let driver = MockDriver::new();
        let (w, id) = bootable(driver.clone()).await;
        let up = w.vm.by_id(&id).unwrap();
        let (lets, disk) = slow_disk(&up);
        let (vm, of) = (w.vm.clone(), id.clone());
        let work = tokio::spawn(async move { vm.connect(&of).await.map(drop) });
        comes_to(&up, VmState::Running).await;
        work.abort();
        assert!(work.await.unwrap_err().is_cancelled());
        assert_eq!(w.vm.kept_meta(&id).ok().unwrap().driver, None, "it is not written yet");
        assert!(lets.send(()).is_ok() && disk.join().unwrap());
        drop(w.vm.connect(&id).await.unwrap());
        assert_eq!((up.state(), boots(&driver, &id).len()), (VmState::Running, 1));
        let by = std::time::Instant::now() + SOON;
        while w.vm.kept_meta(&id).ok().unwrap() != *up.meta.read().unwrap() {
            assert!(std::time::Instant::now() < by, "it was never written");
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    }

    /// Nor does it hold up the thread others' work runs on: not where a VM boots for the
    /// first time, before or after it is up, nor where one is stopped.
    #[tokio::test]
    async fn a_slow_write_of_what_a_vm_is_holds_up_nobodys_work() {
        let (w, id) = bootable(MockDriver::new()).await;
        let up = w.vm.by_id(&id).unwrap();
        for (does, placed) in [("boots", false), ("boots", true), ("stops", true)] {
            if !placed {
                up.meta.write().unwrap().resolved = None;
            }
            let (lets, disk) = slow_disk(&up);
            let (vm, of) = (w.vm.clone(), id.clone());
            let work = tokio::spawn(async move {
                match does {
                    "stops" => vm.stop(&of).await.map(drop),
                    _ => vm.connect(&of).await.map(drop),
                }
            });
            comes_to(&up, if does == "stops" { VmState::Stopping } else if placed { VmState::Running } else { VmState::Booting }).await;
            assert!(!work.is_finished(), "{does}: it waits for the write");
            let _ = lets.send(());
            assert!(disk.join().unwrap(), "{does}: it held up the others");
            tokio::time::timeout(SOON, work).await.expect("in time").unwrap().unwrap();
            if does == "boots" {
                assert_eq!(w.vm.kept_meta(&id).ok().unwrap(), *up.meta.read().unwrap());
                // As one that never booted, for the next.
                let mut slot = up.slot.lock().await;
                slot.take().unwrap().stop().await.unwrap();
                up.set(VmState::Sleeping);
                up.meta.write().unwrap().driver = None;
            }
        }
        assert!(w.vm.by_id(&id).is_none());
    }

    /// A VM that could not be made whole leaves nothing a later start would take for
    /// its thread's, however often it is asked for.
    #[tokio::test]
    async fn a_vm_only_half_made_is_taken_back() {
        /// Does what it was given as it is next asked the time, which a VM's maker asks once
        /// the VM has its folder and before what it is is kept.
        #[derive(Default)]
        struct AsAsked(Mutex<Option<Box<dyn FnOnce() + Send>>>);
        impl config::Clock for AsAsked {
            fn now(&self) -> u64 {
                if let Some(does) = self.0.lock().unwrap().take() {
                    does();
                }
                1_000_000
            }
        }
        let (w, _) = bootable(MockDriver::new()).await;
        let vms = || std::fs::read_dir(image::instances_dir(w.vm.data())).unwrap().count();
        let kept = || std::fs::read_dir(image::meta_dir(w.vm.data())).unwrap().count();
        assert_eq!((vms(), kept()), (1, 1));
        let folder = w.vm.data().join("threads").join("thr_half");
        std::fs::create_dir_all(&folder).unwrap();
        let isolation = Isolation { key: "thr_half".into(), compartment: None, label: String::new(), network: None };
        // Its shell cannot be made: a file is where its folder would be.
        let blocked = w.vm.data().join("vm").join(SHIMS).join("thr_half");
        std::fs::write(&blocked, b"").unwrap();
        for _ in 0..2 {
            assert!(w.vm.assign(&isolation, &folder).unwrap_err().contains("shell"));
        }
        assert_eq!((vms(), kept(), w.vm.id_for("thr_half")), (1, 1, None));
        std::fs::remove_file(&blocked).unwrap();
        // Nor can what it is be kept: a file is where that would go by then.
        let (meta, aside) = (image::meta_dir(w.vm.data()), w.at.join("aside"));
        let clock = Arc::new(AsAsked::default());
        let node = VmManager::new(w.vm.data(), Arc::new(MockDriver::new()), clock.clone(), PathBuf::from("pill-node"));
        node.set_overlay_formatter(None);
        assert!(node.probe().await.available);
        let blocks = {
            let (meta, aside) = (meta.clone(), aside.clone());
            move || {
                std::fs::rename(&meta, &aside).unwrap();
                std::fs::write(&meta, b"").unwrap();
            }
        };
        *clock.0.lock().unwrap() = Some(Box::new(blocks));
        let why = node.assign(&isolation, &folder).unwrap_err();
        assert!(why.contains("could not be kept"), "{why}");
        assert_eq!((vms(), node.id_for("thr_half")), (1, None));
        assert_eq!(node.unremoved.ids().len(), 1, "asked again later");
        std::fs::remove_file(&meta).unwrap();
        std::fs::rename(&aside, &meta).unwrap();
        node.remove_leftovers();
        assert!(node.unremoved.ids().is_empty());
        node.assign(&isolation, &folder).unwrap();
        assert_eq!((vms(), kept()), (2, 2));
    }

    async fn goes(vm: &VmManager) {
        let by = std::time::Instant::now() + SOON;
        while is_there(vm) {
            assert!(std::time::Instant::now() < by, "it is still there: {:?}", vm.by_id(UP).map(|vm| vm.state()));
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    }

    /// Isolated VMs are turned off, and the line to the hub ends as a VM is
    /// still waited for or stops: it stops all the same, and the hub, which
    /// sends the settings again on its next line, hears that they are off once
    /// it did.
    #[tokio::test]
    async fn vms_turned_off_all_stop_though_the_order_is_cut_short() {
        for busy in [false, true] {
            let (w, running) = one_up().await;
            let (off, up) = (VmSettings { enabled: false, ..w.vm.settings() }, w.vm.by_id(UP).unwrap());
            // Something else has the VM as it is to stop (it boots, say).
            let held = if busy { Some(up.slot.lock().await) } else { None };
            let manager = w.vm.clone();
            let order = tokio::spawn(async move { manager.configure(off).await });
            if busy {
                while up.state() != VmState::Stopping {
                    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                }
            } else {
                tokio::time::timeout(SOON, running.asked.notified()).await.expect("asked to stop");
            }
            order.abort();
            assert!(order.await.unwrap_err().is_cancelled());
            drop(held);
            assert!(!w.vm.settings().enabled && is_there(&w.vm));
            // Sent again: not said to be done while the VM is still up.
            let manager = w.vm.clone();
            let mut again = tokio::spawn(async move { manager.configure(off).await });
            assert!(tokio::time::timeout(std::time::Duration::from_millis(100), &mut again).await.is_err(), "said to be off with a VM up, busy: {busy}");
            running.lets.notify_one();
            tokio::time::timeout(SOON, again).await.expect("in time").unwrap().unwrap();
            assert!(!is_there(&w.vm), "busy: {busy}");
        }
    }

    /// Nobody asks again: the VM goes all the same. And turned on again
    /// meanwhile, they are on once those from before are gone, never before.
    #[tokio::test]
    async fn a_stop_cut_short_ends_by_itself_and_vms_are_on_again_only_after_it() {
        for on_again in [false, true] {
            let (w, running) = one_up().await;
            let on = w.vm.settings();
            let manager = w.vm.clone();
            let order = tokio::spawn(async move { manager.configure(VmSettings { enabled: false, ..on }).await });
            tokio::time::timeout(SOON, running.asked.notified()).await.expect("asked to stop");
            order.abort();
            assert!(order.await.unwrap_err().is_cancelled());
            let manager = w.vm.clone();
            let turned_on = on_again.then(|| tokio::spawn(async move { manager.configure(on).await }));
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            assert!(!w.vm.settings().enabled && is_there(&w.vm));
            running.lets.notify_one();
            goes(&w.vm).await;
            if let Some(turned_on) = turned_on {
                tokio::time::timeout(SOON, turned_on).await.expect("in time").unwrap().unwrap();
                assert!(w.vm.settings().enabled);
            }
        }
    }

    /// One VM stopped by itself, its order cut short: the hub sends that once.
    #[tokio::test]
    async fn one_vm_stopped_goes_though_the_order_is_cut_short() {
        let (w, running) = one_up().await;
        let manager = w.vm.clone();
        let order = tokio::spawn(async move { manager.stop(UP).await });
        tokio::time::timeout(SOON, running.asked.notified()).await.expect("asked to stop");
        order.abort();
        assert!(order.await.unwrap_err().is_cancelled());
        running.lets.notify_one();
        goes(&w.vm).await;
    }

    /// A node that ended as it turned them off left a VM's folder: off again,
    /// it goes.
    #[tokio::test]
    async fn vms_off_already_leave_none_of_a_run_that_ended_before_they_stopped() {
        let (w, _running) = one_up().await;
        let off = VmSettings { enabled: false, ..w.vm.settings() };
        config::save(w.vm.data(), &off).unwrap();
        let next = VmManager::new(w.vm.data(), Arc::new(MockDriver::new()), w.clock.clone(), PathBuf::from("pill-node"));
        assert!(next.settings() == off && is_there(&next));
        next.configure(off).await.unwrap();
        assert!(!is_there(&next));
    }

    /// One thread's VM, on a node that can run it.
    async fn bootable(driver: impl MicroVmDriver + 'static) -> (World, String) {
        let w = world(driver, None);
        install(&w, "0.3.0-redpill.1", Some(image::REQUIRED_AGENT_PROTOCOL));
        assert!(w.vm.probe().await.available);
        let id = a_vm(&w, KEY);
        (w, id)
    }

    const KEY: &str = "thr_boots";
    /// Far less than the boot it is not to wait for ([`SLOW_BOOT_MS`]).
    const AT_ONCE: std::time::Duration = std::time::Duration::from_secs(5);
    const SLOW_BOOT_MS: u64 = 120_000;

    /// A VM is stopped, or Isolated VMs are turned off, while it still boots: the
    /// boot ends for it at once and not the other way round, for the hub's every
    /// other order waits behind it. No command gets that VM: not the one it booted
    /// for, nor one that waited for it; and a turn waiting for it to go goes on.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_vm_told_to_stop_while_it_boots_stops_at_once() {
        for off in [false, true] {
            let driver = MockDriver::new();
            driver.boot_ms.store(SLOW_BOOT_MS, Ordering::SeqCst);
            let (w, id) = bootable(driver.clone()).await;
            let vm = w.vm.by_id(&id).unwrap();
            let command = || {
                let (manager, id) = (w.vm.clone(), id.clone());
                tokio::spawn(async move { manager.connect(&id).await.map(drop) })
            };
            let first = command();
            let by = std::time::Instant::now() + SOON;
            while vm.state() != VmState::Booting {
                assert!(std::time::Instant::now() < by, "it never booted");
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
            let second = command();
            // Into the boot, and to its wait for the slot.
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            assert!(!first.is_finished() && !second.is_finished() && vm.slot.try_lock().is_err());

            let stop = async {
                if off {
                    w.vm.configure(VmSettings { enabled: false, ..w.vm.settings() }).await.unwrap();
                } else {
                    assert!(w.vm.stop(&id).await.unwrap());
                }
            };
            tokio::time::timeout(AT_ONCE, stop).await.expect("it waited for the boot");
            tokio::time::timeout(AT_ONCE, w.vm.stopped_for(KEY)).await.expect("no VM is stopping any more");
            for command in [first, second] {
                let why = tokio::time::timeout(AT_ONCE, command).await.expect("it still waits for the VM").unwrap().unwrap_err();
                assert!(why.to_string().contains(STOPPING), "{why:#}");
            }
            assert!(driver.did().is_empty(), "the boot was dropped, and there was no other: {:?}", driver.did());
            assert!(w.vm.by_id(&id).is_none() && !vm.dir.exists());
        }
    }

    /// Nor does a stop wait for one that itself waits for room, beside a VM that is
    /// long in stopping.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_vm_told_to_stop_while_it_waits_for_room_stops_at_once() {
        let driver = MockDriver::new();
        let (w, id) = bootable(driver.clone()).await;
        w.vm.configure(VmSettings { max_vms: 1, ..w.vm.settings() }).await.unwrap();
        let other = w.vm.by_id(&a_vm(&w, "thr_other")).unwrap();
        other.allocated_memory_mb.store(1, Ordering::SeqCst);
        other.set(VmState::Stopping);
        let (manager, waits) = (w.vm.clone(), id.clone());
        let command = tokio::spawn(async move { manager.connect(&waits).await.map(drop) });
        let by = std::time::Instant::now() + SOON;
        while w.vm.wake_gate.try_lock().is_ok() {
            assert!(std::time::Instant::now() < by, "it never asked for room");
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        assert!(tokio::time::timeout(AT_ONCE, w.vm.stop(&id)).await.expect("it waited for the room").unwrap());
        let why = tokio::time::timeout(AT_ONCE, command).await.expect("it still waits").unwrap().unwrap_err();
        assert!(why.to_string().contains(STOPPING), "{why:#}");
        assert!(driver.did().is_empty() && w.vm.by_id(&id).is_none());
    }

    /// Boots at once, and its VM is told to stop just as it did.
    struct StoppedAsItBoots {
        mock: MockDriver,
        manager: Arc<std::sync::OnceLock<Weak<VmManager>>>,
    }

    #[async_trait::async_trait]
    impl MicroVmDriver for StoppedAsItBoots {
        fn kind(&self) -> VmDriverKind {
            self.mock.kind()
        }
        async fn probe(&self) -> Probe {
            self.mock.probe().await
        }
        fn can_save(&self) -> bool {
            true
        }
        async fn boot(&self, spec: &BootSpec) -> anyhow::Result<Box<dyn Running>> {
            let running = self.mock.boot(spec).await?;
            let vm = self.manager.get().and_then(Weak::upgrade).unwrap().by_id(&spec.id).unwrap();
            vm.stopping.send_replace(true);
            vm.set(VmState::Stopping);
            Ok(running)
        }
    }

    /// The boot ended as the VM was told to stop: it is not said to run, nor given
    /// to the command it booted for, and who stops it finds it there to stop.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_vm_up_just_as_it_is_told_to_stop_is_never_said_to_run() {
        let (mock, manager) = (MockDriver::new(), Arc::default());
        let (w, id) = bootable(StoppedAsItBoots { mock: mock.clone(), manager: Arc::clone(&manager) }).await;
        manager.set(Arc::downgrade(&w.vm)).unwrap();
        let vm = w.vm.by_id(&id).unwrap();
        let why = w.vm.connect(&id).await.map(drop).unwrap_err();
        assert!(why.to_string().contains(STOPPING), "{why:#}");
        assert!(vm.state() == VmState::Stopping && vm.slot.lock().await.is_some());
        // Whatever still comes of what had it before.
        for state in [VmState::Sleeping, VmState::Booting, VmState::Running] {
            vm.set(state);
            assert_eq!(vm.state(), VmState::Stopping);
        }
        assert!(w.vm.connect(&id).await.is_err() && !w.vm.prewarm_now(&id).await.unwrap());
        assert!(w.vm.stop(&id).await.unwrap());
        assert!(mock.did().contains(&mock::Did::Stop { id: id.clone() }), "{:?}", mock.did());
        assert!(w.vm.by_id(&id).is_none() && !vm.dir.exists());
    }

    /// A turn waits for its thread's VM that is stopping, and for no other; its
    /// thread stopped meanwhile, it waits no longer, and the VM goes all the same.
    #[tokio::test]
    async fn a_turn_waiting_for_a_vm_to_stop_ends_as_its_thread_is_stopped() {
        let (w, running) = one_up().await;
        let (stops, thread) = (crate::staging::Stops::default(), ThreadId::parse("thr_01JD0000000000000000000009").unwrap());
        let vm = w.vm.by_id(UP).unwrap();
        for state in [VmState::Running, VmState::Sleeping] {
            vm.set(state);
            tokio::time::timeout(SOON, crate::drive::vm_stopped(&w.vm, "thr_up", &mut stops.from_now(&thread))).await.expect("it is not stopping").unwrap();
        }
        vm.set(VmState::Running);
        let manager = w.vm.clone();
        let stop = tokio::spawn(async move { manager.stop(UP).await });
        tokio::time::timeout(SOON, running.asked.notified()).await.expect("asked to stop");
        let mut stopped = stops.from_now(&thread);
        let mut turn = std::pin::pin!(crate::drive::vm_stopped(&w.vm, "thr_up", &mut stopped));
        assert!(tokio::time::timeout(std::time::Duration::from_millis(100), &mut turn).await.is_err(), "it is not waited for");
        stops.stop(&thread);
        let why = tokio::time::timeout(SOON, turn).await.expect("it still waits").unwrap_err();
        assert!(why.is::<crate::staging::StagingStopped>(), "{why:#}");
        assert!(!stop.is_finished() && is_there(&w.vm));
        running.lets.notify_one();
        assert!(tokio::time::timeout(SOON, stop).await.expect("in time").unwrap().unwrap());
        assert!(!is_there(&w.vm));
        tokio::time::timeout(SOON, crate::drive::vm_stopped(&w.vm, "thr_up", &mut stops.from_now(&thread))).await.expect("it is gone").unwrap();
    }

    /// An order cut short and sent again, while the thread's VM is still made: one
    /// VM comes of both, with the thread's sessions.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_thread_given_a_vm_twice_at_once_has_one_with_its_sessions() {
        let (w, first) = bootable(MockDriver::new()).await;
        assert!(w.vm.stop(&first).await.unwrap());
        let kept = w.vm.sessions_at(KEY).unwrap().join(sessions::CODEX);
        std::fs::create_dir_all(&kept).unwrap();
        std::fs::write(kept.join("r.jsonl"), "x").unwrap();
        let folder = w.vm.data().join("threads").join(KEY);
        let isolation = Isolation { key: KEY.into(), compartment: None, label: String::new(), network: None };
        // The first is dropped as soon as it began.
        assert!(futures::FutureExt::now_or_never(w.vm.assign_waiting(&isolation, &folder)).is_none_or(|made| made.is_ok()));
        let ids = futures::future::join_all((0..8).map(|_| w.vm.assign_waiting(&isolation, &folder))).await;
        let id = ids[0].clone().unwrap();
        assert!(ids.iter().all(|other| other.as_ref() == Ok(&id)), "{ids:?}");
        assert_eq!(w.vm.report().active.len(), 1);
        assert!(w.vm.by_id(&id).unwrap().dir.join("tmp").join(sessions::CODEX).join("r.jsonl").exists());
        assert!(!kept.exists());
    }

    /// The next VM of a thread has the harness sessions of one stopped while its disk was
    /// away, though nothing took that one's folder yet: its archive was, and it is open again.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_threads_next_vm_has_the_sessions_of_one_stopped_while_its_disk_was_away() {
        let (w, first) = bootable(MockDriver::new()).await;
        w.vm.keep_in(KEY).unwrap();
        let (vm, disk, away) = (w.vm.data().join("vm"), w.at.join("disk"), w.at.join("away"));
        let codex = |id: &str| image::instances_dir(w.vm.data()).join(id).join("tmp").join(sessions::CODEX);
        std::fs::create_dir_all(codex(&first)).unwrap();
        std::fs::write(codex(&first).join("r.jsonl"), "theirs").unwrap();
        std::fs::rename(&vm, &disk).unwrap();
        std::os::unix::fs::symlink(&disk, &vm).unwrap();
        std::fs::rename(&disk, &away).unwrap();
        assert!(w.vm.stop_for(KEY).await.unwrap());
        std::fs::rename(&away, &disk).unwrap();
        assert!(codex(&first).join("r.jsonl").exists(), "the premise");
        w.vm.keep_in(KEY).unwrap();
        let folder = w.vm.data().join("threads").join(KEY);
        let next = w.vm.assign_waiting(&Isolation { key: KEY.into(), compartment: None, label: String::new(), network: None }, &folder).await.unwrap();
        assert_ne!(next, first);
        assert_eq!(std::fs::read_to_string(codex(&next).join("r.jsonl")).unwrap(), "theirs");
        assert!(!image::instances_dir(w.vm.data()).join(&first).exists() && w.vm.owed.vm_ids().is_empty() && w.vm.unremoved.ids().is_empty());
    }

    /// So it has where the loop takes that one's folder just then: the turn waits for it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_threads_next_vm_waits_for_the_sessions_being_taken_out_for_it() {
        for goes in [true, false] {
            let (w, first) = bootable(MockDriver::new()).await;
            w.vm.keep_in(KEY).unwrap();
            let (vm, disk, away) = (w.vm.data().join("vm"), w.at.join("disk"), w.at.join("away"));
            let codex = |id: &str| image::instances_dir(w.vm.data()).join(id).join("tmp").join(sessions::CODEX);
            std::fs::create_dir_all(codex(&first)).unwrap();
            std::fs::write(codex(&first).join("r.jsonl"), "theirs").unwrap();
            std::fs::rename(&vm, &disk).unwrap();
            std::os::unix::fs::symlink(&disk, &vm).unwrap();
            std::fs::rename(&disk, &away).unwrap();
            assert!(w.vm.stop_for(KEY).await.unwrap());
            std::fs::rename(&away, &disk).unwrap();
            // As the loop does, part way.
            let mut removing = w.vm.unremoved.again(&first).taken();
            let (manager, folder) = (w.vm.clone(), w.vm.data().join("threads").join(KEY));
            let next = tokio::spawn(async move { manager.assign_waiting(&Isolation { key: KEY.into(), compartment: None, label: String::new(), network: None }, &folder).await });
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            assert!(!next.is_finished() && w.vm.id_for(KEY).is_none(), "it did not wait");
            if goes {
                sessions::take(codex(&first).parent().unwrap(), &w.vm.sessions_at(KEY).unwrap()).unwrap();
                w.vm.remove_folders(&first).unwrap();
                w.vm.owed.settle_vm(&first).unwrap();
                removing.gone = true;
            }
            drop(removing);
            let next = tokio::time::timeout(SOON, next).await.expect("it still waits").unwrap().unwrap();
            assert_eq!(std::fs::read_to_string(codex(&next).join("r.jsonl")).unwrap(), "theirs", "{goes}");
            assert!(w.vm.owed.vm_ids().is_empty() && w.vm.unremoved.ids().is_empty());
        }
    }

    /// A thread let out of a VM that is still owed counts as in one no more once its turn
    /// begins, also where the loop removes that one just then: the turn waits for it, a while.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_thread_let_out_waits_for_its_vm_that_is_just_being_removed() {
        for what in ["goes", "would not go", "takes long"] {
            let (w, first) = bootable(MockDriver::new()).await;
            w.vm.keep_in(KEY).unwrap();
            let (vm, disk, away) = (w.vm.data().join("vm"), w.at.join("disk"), w.at.join("away"));
            std::fs::rename(&vm, &disk).unwrap();
            std::os::unix::fs::symlink(&disk, &vm).unwrap();
            std::fs::rename(&disk, &away).unwrap();
            assert!(w.vm.stop_for(KEY).await.unwrap());
            std::fs::rename(&away, &disk).unwrap();
            // As the loop does, part way.
            let mut removing = w.vm.unremoved.again(&first).taken();
            w.vm.ended_before_out(KEY).await.unwrap();
            w.vm.let_out(KEY).unwrap();
            assert!(w.vm.owes_vm_of(KEY), "{what}: the premise");
            let manager = w.vm.clone();
            let out = tokio::spawn(async move { manager.remove_owed_of(KEY).await });
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            assert!(!out.is_finished(), "{what}: it did not wait");
            if what == "takes long" {
                tokio::time::timeout(REMOVE_WITHIN + SOON, out).await.expect("it still waits").unwrap();
                assert!(w.vm.owes_vm_of(KEY), "{what}");
                drop(removing);
                w.vm.remove_leftovers();
            } else {
                if what == "goes" {
                    w.vm.remove_folders(&first).unwrap();
                    w.vm.owed.settle_vm(&first).unwrap();
                    removing.gone = true;
                }
                drop(removing);
                tokio::time::timeout(SOON, out).await.expect("it still waits").unwrap();
            }
            assert!(!w.vm.owes_vm_of(KEY) && w.vm.unremoved.ids().is_empty(), "{what}");
            assert!(!image::instances_dir(w.vm.data()).join(&first).exists(), "{what}");
        }
    }

    /// Folders in one another past what a call for each could take, in a VM's
    /// folder that says nothing of what it is: the node starts all the same, and
    /// it goes.
    #[test]
    fn a_node_starts_with_a_folder_a_guest_made_very_deep() {
        let w = world(MockDriver::new(), None);
        let left = image::instances_dir(w.vm.data()).join("vm-deep");
        crate::test_files::very_deep(&left.join("tmp"));
        let (data, clock) = (w.vm.data().to_owned(), w.clock.clone());
        crate::test_files::on_a_workers_stack(move || drop(VmManager::new(&data, Arc::new(MockDriver::new()), clock, PathBuf::from("pill-node"))));
        assert!(!left.exists());
    }

    #[test]
    fn what_a_screen_is_told_of_the_download_names_no_program_path_or_command() {
        for reason in [DOWNLOADING_IMAGE, IMAGE_NOT_DOWNLOADED] {
            for raw in ["/", "`", "pill-node", "http", "releases", "redpill"] {
                assert!(!reason.contains(raw), "{reason} names {raw}");
            }
        }
    }
}
