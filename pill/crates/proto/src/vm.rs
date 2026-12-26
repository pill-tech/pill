//! A node's Isolated VM (spec 18 rev 6): the microVMs a node boots on
//! demand, one for each isolated thread, which sleep when idle so they hold
//! no CPU and no memory while unused.
//!
//! The member sets [`VmSettings`] on the node's row (`node.vm_configure`);
//! the node says what its machine can do and which VMs run now
//! ([`VmReport`]), in its hello and whenever that changes. Nothing here is
//! a guess: a node with no hypervisor, no helper or no guest image says so,
//! with the reason, and never falls back to something slower.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::ids::*;

/// A VM with nothing to do sleeps after this long, when the member set
/// nothing else.
pub const VM_IDLE_SLEEP_MS: u64 = 5 * 60_000;
/// The memory a VM may grow to, when the member set nothing else.
pub const VM_MEMORY_MB: u32 = 2048;
/// The idle times a screen offers.
pub const VM_IDLE_SLEEP_CHOICES_MS: [u64; 4] = [2 * 60_000, 5 * 60_000, 15 * 60_000, 30 * 60_000];
/// The memory caps a screen offers.
pub const VM_MEMORY_CHOICES_MB: [u32; 4] = [1024, 2048, 4096, 8192];
/// The shortest and longest idle time a member may set.
pub const VM_IDLE_SLEEP_MIN_MS: u64 = 60_000;
pub const VM_IDLE_SLEEP_MAX_MS: u64 = 60 * 60_000;
/// The smallest and largest memory cap a member may set.
pub const VM_MEMORY_MIN_MB: u32 = 512;
pub const VM_MEMORY_MAX_MB: u32 = 65_536;
/// How many VMs a node runs at once, when the member set nothing else.
pub const VM_MAX_VMS: u32 = 2;
/// The CPUs one VM may use, when the member set nothing else.
pub const VM_CPUS: u32 = 2;
/// The most VMs, and the most CPUs one VM, a member may set at all (a
/// node's own machine bounds both further: [`VmSettings::fits`]).
pub const VM_MAX_VMS_MOST: u32 = 64;
pub const VM_CPUS_MOST: u32 = 64;
/// What of a machine's memory is never handed to VMs: a quarter of it, and
/// at least this much, so the machine, its node and its harnesses keep
/// room.
pub const HOST_RAM_RESERVE_MIN_MB: u64 = 4096;
/// What of a machine's CPUs is never handed to one VM.
pub const HOST_CPU_RESERVE: u32 = 1;
/// What a VM is given back to when it has had nothing to do for a while:
/// the rest of its memory goes back to the host through its balloon.
pub const VM_MEMORY_FLOOR_MB: u32 = 256;

fn yes() -> bool {
    true
}

fn idle_default() -> u64 {
    VM_IDLE_SLEEP_MS
}

fn memory_default() -> u32 {
    VM_MEMORY_MB
}

fn max_vms_default() -> u32 {
    VM_MAX_VMS
}

fn cpus_default() -> u32 {
    VM_CPUS
}

/// What a node's machine has, as the node said when it connected: its
/// memory and its CPUs. The caps a member sets for its VMs are held to it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HostCapacity {
    /// Its physical memory, in MB.
    pub total_ram_mb: u64,
    /// Its logical CPUs.
    pub total_cpus: u32,
}

impl HostCapacity {
    /// The memory VMs may take together: all but a quarter of the machine's,
    /// and never less than [`HOST_RAM_RESERVE_MIN_MB`] kept back.
    pub fn safe_ram_mb(&self) -> u64 {
        let reserve = (self.total_ram_mb / 4).max(HOST_RAM_RESERVE_MIN_MB);
        self.total_ram_mb.saturating_sub(reserve)
    }

    /// The CPUs VMs may take together, and one VM at most: all but
    /// [`HOST_CPU_RESERVE`], and at least one.
    pub fn safe_cpus(&self) -> u32 {
        self.total_cpus.saturating_sub(HOST_CPU_RESERVE).max(1)
    }

    /// The most memory one VM may be given here: what VMs may take
    /// together, in steps of 256 MB, and never past [`VM_MEMORY_MAX_MB`].
    /// 0 where the machine has none to give.
    pub fn most_memory_mb_per_vm(&self) -> u32 {
        ((self.safe_ram_mb() / 256) * 256).min(VM_MEMORY_MAX_MB as u64) as u32
    }

    /// The most CPUs one VM may use here, never past [`VM_CPUS_MOST`].
    pub fn most_cpus_per_vm(&self) -> u32 {
        self.safe_cpus().min(VM_CPUS_MOST)
    }

    /// The most VMs that may run at once here at `vm`'s memory and CPUs
    /// each, never past [`VM_MAX_VMS_MOST`]. 0 where not even one fits.
    pub fn most_vms_at(&self, vm: &VmSettings) -> u32 {
        let by_ram = self.safe_ram_mb() / vm.memory_mb.max(1) as u64;
        let by_cpus = (self.safe_cpus() / vm.cpus.max(1)) as u64;
        by_ram.min(by_cpus).min(VM_MAX_VMS_MOST as u64) as u32
    }

    /// This machine's memory and CPUs, as the system gives them. None where
    /// either cannot be read.
    pub fn of_this_machine() -> Option<HostCapacity> {
        let cpus = std::thread::available_parallelism().ok()?.get() as u32;
        let ram_mb = total_ram_bytes()? / (1024 * 1024);
        (ram_mb > 0).then_some(HostCapacity { total_ram_mb: ram_mb, total_cpus: cpus })
    }
}

/// `40 GB` or `512 MB`: memory as a person reads it.
pub fn megabytes_text(mb: u64) -> String {
    if mb >= 1024 && mb.is_multiple_of(1024) {
        format!("{} GB", mb / 1024)
    } else if mb >= 1024 {
        format!("{:.1} GB", mb as f64 / 1024.0)
    } else {
        format!("{mb} MB")
    }
}

#[cfg(target_os = "macos")]
fn total_ram_bytes() -> Option<u64> {
    let out = std::process::Command::new("sysctl").args(["-n", "hw.memsize"]).stderr(std::process::Stdio::null()).output().ok()?;
    String::from_utf8_lossy(&out.stdout).trim().parse().ok()
}

#[cfg(not(target_os = "macos"))]
fn total_ram_bytes() -> Option<u64> {
    let text = std::fs::read_to_string("/proc/meminfo").ok()?;
    let kb: u64 = text.lines().find_map(|line| line.strip_prefix("MemTotal:"))?.trim().trim_end_matches("kB").trim().parse().ok()?;
    Some(kb * 1024)
}

/// An Isolated VM's network. Host loopback and cloud metadata (169.254.0.0/16)
/// are never reachable.
///
/// A node's [`VmSettings::network`] is its default for its VMs; a project
/// or a thread may only narrow it (`project.set_vm_network`,
/// `thread.set_vm_network`), and the hub sends the narrowest of them with
/// the turn ([`Isolation::network`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct VmNetwork {
    /// A network device at all. Off: the guest has loopback only.
    #[serde(default = "yes")]
    pub on: bool,
    /// The LAN: private ranges (10/8, 172.16/12, 192.168/16, fc00::/7) and
    /// the machine's own addresses.
    #[serde(default = "yes")]
    pub lan: bool,
    /// The tailnet (100.64.0.0/10, fd7a:115c:a1e0::/48).
    #[serde(default)]
    pub tailnet: bool,
}

impl Default for VmNetwork {
    fn default() -> Self {
        VmNetwork { on: true, lan: true, tailnet: false }
    }
}

impl VmNetwork {
    /// No network device: loopback only.
    pub const OFF: VmNetwork = VmNetwork { on: false, lan: false, tailnet: false };

    /// Every reach `self` gives, `other` gives too (self is no wider). Off
    /// gives none, so it is within anything.
    pub fn within(&self, other: &VmNetwork) -> bool {
        !self.on || (other.on && (!self.lan || other.lan) && (!self.tailnet || other.tailnet))
    }

    /// The narrower of the two, field by field.
    pub fn narrowest(self, other: VmNetwork) -> VmNetwork {
        VmNetwork { on: self.on && other.on, lan: self.lan && other.lan, tailnet: self.tailnet && other.tailnet }
    }

    /// Narrower than [`VmNetwork::default`] in any field: off, or no LAN. A
    /// tailnet allowed is wider, not narrower.
    pub fn narrows_default(&self) -> bool {
        !self.on || !self.lan
    }

    /// What it reaches, for a person: `Off`, `Internet and LAN`, ...
    pub fn words(&self) -> &'static str {
        if !self.on {
            return "Off";
        }
        match (self.lan, self.tailnet) {
            (true, true) => "Internet, LAN and tailnet",
            (true, false) => "Internet and LAN",
            (false, true) => "Internet and tailnet",
            (false, false) => "Internet only",
        }
    }
}

/// A thread's own network setting, else its project's: None, the node's
/// default. Like [`crate::targets::effective`] for targets.
pub fn effective_network(own: Option<&VmNetwork>, project: Option<&VmNetwork>) -> Option<VmNetwork> {
    own.or(project).copied()
}

/// How a node's Isolated VM is set: on or off, how long an idle VM waits
/// before it sleeps, how much memory one may grow to, and how its VMs
/// reach the network.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct VmSettings {
    /// On unless a member turned it off. A node whose machine cannot run
    /// one shows it unavailable, whatever this says.
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default = "idle_default")]
    pub idle_sleep_ms: u64,
    #[serde(default = "memory_default")]
    pub memory_mb: u32,
    /// How many VMs it keeps awake (running or booting) at once, at most.
    /// Waking one more first puts the awake VM that has had nothing to do
    /// the longest to sleep; when every awake VM is running a command, the
    /// wake is refused ("runs at most N VMs at once") and the command that
    /// needed it fails with that, rather than waiting. Lowering it puts idle
    /// VMs above the new cap to sleep at once; busy ones sleep at their idle
    /// time.
    #[serde(default = "max_vms_default")]
    pub max_vms: u32,
    /// The CPUs one VM may use.
    #[serde(default = "cpus_default")]
    pub cpus: u32,
    /// How its VMs reach the network, unless a project or a thread narrows
    /// it. A row from before networking reads as the default.
    #[serde(default)]
    pub network: VmNetwork,
}

impl Default for VmSettings {
    fn default() -> Self {
        VmSettings { enabled: true, idle_sleep_ms: VM_IDLE_SLEEP_MS, memory_mb: VM_MEMORY_MB, max_vms: VM_MAX_VMS, cpus: VM_CPUS, network: VmNetwork::default() }
    }
}

impl VmSettings {
    /// Whether these are settings a node can take, and if not, why.
    pub fn check(&self) -> Result<(), String> {
        if !(VM_IDLE_SLEEP_MIN_MS..=VM_IDLE_SLEEP_MAX_MS).contains(&self.idle_sleep_ms) {
            return Err(format!(
                "an idle VM sleeps after 1 to 60 minutes: `idle_sleep_ms` is between {VM_IDLE_SLEEP_MIN_MS} and {VM_IDLE_SLEEP_MAX_MS}"
            ));
        }
        if !self.idle_sleep_ms.is_multiple_of(1000) {
            return Err("`idle_sleep_ms` is a whole number of seconds".into());
        }
        if !(VM_MEMORY_MIN_MB..=VM_MEMORY_MAX_MB).contains(&self.memory_mb) {
            return Err(format!("a VM's memory cap is between {VM_MEMORY_MIN_MB} MB and {VM_MEMORY_MAX_MB} MB"));
        }
        if !self.memory_mb.is_multiple_of(256) {
            return Err("a VM's memory cap is a multiple of 256 MB".into());
        }
        if !(1..=VM_MAX_VMS_MOST).contains(&self.max_vms) {
            return Err(format!("a node runs 1 to {VM_MAX_VMS_MOST} VMs at once: `max_vms` is between 1 and {VM_MAX_VMS_MOST}"));
        }
        if !(1..=VM_CPUS_MOST).contains(&self.cpus) {
            return Err(format!("a VM uses 1 to {VM_CPUS_MOST} CPUs: `cpus` is between 1 and {VM_CPUS_MOST}"));
        }
        Ok(())
    }

    /// These settings with the caps the member left at their defaults
    /// brought down to what `host` can give: CPUs a VM, then VMs at once
    /// (never below one), so turning the VM on or changing its memory on a
    /// small machine is not refused for defaults no one chose. `keep_*`:
    /// the member set that one, and it is held as set.
    pub fn fitted_to(&self, host: &HostCapacity, keep_max_vms: bool, keep_cpus: bool) -> VmSettings {
        let mut fitted = *self;
        if host.total_ram_mb == 0 || host.total_cpus == 0 {
            return fitted;
        }
        if !keep_cpus {
            fitted.cpus = fitted.cpus.min(host.most_cpus_per_vm()).max(1);
        }
        if !keep_max_vms {
            let most = host.most_vms_at(&fitted).max(1);
            fitted.max_vms = fitted.max_vms.min(most).max(1);
        }
        fitted
    }

    /// Whether these caps fit the machine they run on, and if not, why, in
    /// words that name the machine's memory or CPUs and what was asked. One
    /// VM may take at most the memory VMs may take together; all of them,
    /// each at its cap, may not take more than that either. The same for
    /// CPUs. A machine that has said nothing of itself is not held to
    /// anything here.
    pub fn fits(&self, host: Option<&HostCapacity>) -> Result<(), String> {
        let Some(host) = host.filter(|h| h.total_ram_mb > 0 && h.total_cpus > 0) else { return Ok(()) };
        let (safe_ram, safe_cpus) = (host.safe_ram_mb(), host.safe_cpus());
        let (total, one) = (megabytes_text(host.total_ram_mb), megabytes_text(self.memory_mb as u64));
        let keep = megabytes_text(host.total_ram_mb - safe_ram);
        // A machine too small to give any VM the least it may have.
        if safe_ram < VM_MEMORY_MIN_MB as u64 {
            return Err(format!(
                "this machine has {total} of memory and keeps {keep} for itself, so it has none to give an Isolated VM: turn its Isolated VM off, or run VMs on a machine with more than {} of memory",
                megabytes_text(HOST_RAM_RESERVE_MIN_MB + VM_MEMORY_MIN_MB as u64)
            ));
        }
        if self.memory_mb as u64 > safe_ram {
            return Err(format!(
                "this machine has {total} of memory and keeps {keep} for itself, so one VM may have at most {}: {one} is more than it can give",
                megabytes_text(safe_ram)
            ));
        }
        let all = self.max_vms as u64 * self.memory_mb as u64;
        if all > safe_ram {
            let most = (safe_ram / self.memory_mb as u64).max(1);
            return Err(format!(
                "this machine has {total} of memory and keeps {keep} for itself, so its VMs may have {} together: {} VMs of {one} each would need {}. Run at most {most} at {one}, or give each less memory",
                megabytes_text(safe_ram),
                self.max_vms,
                megabytes_text(all)
            ));
        }
        if self.cpus > safe_cpus {
            return Err(format!(
                "this machine has {} CPUs and keeps {HOST_CPU_RESERVE} for itself, so one VM may use at most {safe_cpus}: {} is more than it can give",
                host.total_cpus, self.cpus
            ));
        }
        let cpus = self.max_vms * self.cpus;
        if cpus > safe_cpus {
            let most = (safe_cpus / self.cpus).max(1);
            return Err(format!(
                "this machine has {} CPUs and keeps {HOST_CPU_RESERVE} for itself, so its VMs may use {safe_cpus} together: {} VMs of {} CPUs each would need {cpus}. Run at most {most} at {} CPUs, or give each fewer",
                host.total_cpus, self.max_vms, self.cpus, self.cpus
            ));
        }
        Ok(())
    }
}

/// What runs a node's VMs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum VmDriverKind {
    /// Apple's Virtualization.framework, through the `pill-vm-darwin`
    /// helper.
    VirtualizationFramework,
    /// KVM through libkrun (`krun`).
    Libkrun,
    /// KVM through cloud-hypervisor.
    CloudHypervisor,
    /// The stand-in tests run.
    Mock,
    /// Nothing on this machine can run one.
    #[default]
    None,
}

impl VmDriverKind {
    pub fn as_str(self) -> &'static str {
        match self {
            VmDriverKind::VirtualizationFramework => "virtualization_framework",
            VmDriverKind::Libkrun => "libkrun",
            VmDriverKind::CloudHypervisor => "cloud_hypervisor",
            VmDriverKind::Mock => "mock",
            VmDriverKind::None => "none",
        }
    }
}

/// Where one VM is in its life.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum VmState {
    /// Starting, from cold or from its saved state.
    #[default]
    Booting,
    /// Running: a command runs in it, or ran in the last idle time.
    Running,
    /// Its state is saved to disk and its process gone: no CPU, no memory.
    /// The next command wakes it.
    Sleeping,
    /// Being stopped, for good.
    Stopping,
}

/// One VM a node has, running or asleep.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ActiveVm {
    /// The node's own id for it.
    pub id: String,
    /// The compartment of the work it runs, where it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compartment: Option<CompartmentId>,
    /// The thread it runs.
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "thread_id")]
    pub thread: Option<ThreadId>,
    /// What a screen calls it: the thread's title when it was made.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    pub started_at: Millis,
    /// Since when nothing ran in it. None while a command runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idle_since: Option<Millis>,
    #[serde(default)]
    pub state: VmState,
    /// How it reaches the network, as the node set it up. None: a node
    /// from before networking, or one that did not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub network: Option<VmNetwork>,
}

impl ActiveVm {
    /// Whether it holds CPU or memory now.
    pub fn awake(&self) -> bool {
        matches!(self.state, VmState::Booting | VmState::Running)
    }
}

/// What a node says of its Isolated VM: whether its machine can run one,
/// what runs it, and the VMs it has now.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct VmReport {
    pub available: bool,
    /// Why not, when it is not: `no KVM`, `the pill-vm-darwin helper is not
    /// installed`, ...
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default)]
    pub driver: VmDriverKind,
    /// The settings the node runs under now.
    #[serde(default)]
    pub settings: VmSettings,
    #[serde(default, skip_serializing_if = "Vec::is_empty", rename = "active_vms")]
    pub active: Vec<ActiveVm>,
}

impl VmReport {
    /// A machine that cannot run one, and why.
    pub fn unavailable(driver: VmDriverKind, reason: impl Into<String>) -> VmReport {
        VmReport { available: false, reason: Some(reason.into()), driver, settings: VmSettings::default(), active: Vec::new() }
    }

    /// The VMs it has that are running or starting.
    pub fn awake(&self) -> impl Iterator<Item = &ActiveVm> {
        self.active.iter().filter(|vm| vm.awake())
    }
}

/// What a screen and an agent are shown of a node's Isolated VM: what the
/// node said, under the settings the record holds.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MicroVm {
    pub available: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    pub driver: VmDriverKind,
    pub enabled: bool,
    pub idle_sleep_ms: u64,
    pub memory_mb: u32,
    /// New in R4C: read as the defaults from a hub before it.
    #[serde(default = "max_vms_default")]
    pub max_vms: u32,
    #[serde(default = "cpus_default")]
    pub cpus: u32,
    /// How its VMs reach the network unless a project or a thread narrows
    /// it. Read as the default from a hub before networking.
    #[serde(default)]
    pub network: VmNetwork,
    #[serde(default)]
    pub active_vms: Vec<ActiveVm>,
}

impl MicroVm {
    /// A node's row as a screen sees it. A node that never said anything
    /// is not available: nothing is known of its machine.
    pub fn of(settings: &VmSettings, report: Option<&VmReport>) -> MicroVm {
        let (available, reason, driver, active) = match report {
            Some(r) => (r.available, r.reason.clone(), r.driver, r.active.clone()),
            None => (false, Some("this node has not said whether it can run one".into()), VmDriverKind::None, Vec::new()),
        };
        MicroVm {
            available,
            reason,
            driver,
            enabled: settings.enabled,
            idle_sleep_ms: settings.idle_sleep_ms,
            memory_mb: settings.memory_mb,
            max_vms: settings.max_vms,
            cpus: settings.cpus,
            network: settings.network,
            active_vms: active,
        }
    }

    /// Runs can start in it now.
    pub fn usable(&self) -> bool {
        self.available && self.enabled
    }
}

/// Which VM a turn runs in, sent with the turn.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Isolation {
    /// What the node keys the VM by: the thread.
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compartment: Option<CompartmentId>,
    /// What a screen calls the VM.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    /// How the VM reaches the network: the node's default narrowed by the
    /// thread's or its project's setting. None: the node's own default.
    /// Sent only to a node that speaks `microvm_network`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub network: Option<VmNetwork>,
}

// ------------------------------------------------------- the exec protocol

/// The frames a command's run inside a VM travels in, between the node's
/// shell shim, the node and the guest agent: one byte of kind, four bytes
/// of length (big-endian), then the bytes. A request first, then the
/// command's input; the answer is its output and, last, its exit.
pub mod exec {
    use serde::{Deserialize, Serialize};
    use std::collections::BTreeMap;

    /// The first frame: what to run, as JSON.
    pub const REQUEST: u8 = 0;
    /// A piece of the command's standard input.
    pub const STDIN: u8 = 1;
    /// Its standard input ended.
    pub const STDIN_END: u8 = 2;
    pub const STDOUT: u8 = 3;
    pub const STDERR: u8 = 4;
    /// It ended, with its exit (as JSON); the last frame.
    pub const EXIT: u8 = 5;
    /// It could not be run, and why (as text); the last frame.
    pub const ERROR: u8 = 6;
    /// A readiness probe, the only frame of its connection (empty): the
    /// guest agent answers [`PONG`] at once and closes, with nothing run (no
    /// process, no terminal, no shell). An agent from before it answers
    /// [`ERROR`] (a frame before the request); the node then runs
    /// `/bin/true` instead. 7 to 10 are the guest agent's own
    /// (`pill_vm_guest::wire`).
    pub const PING: u8 = 11;
    /// The answer to [`PING`] (empty); the last frame.
    pub const PONG: u8 = 12;
    /// The longest frame either side takes.
    pub const MOST: usize = 1 << 20;
    /// The guest agent's vsock port.
    pub const GUEST_PORT: u32 = 7421;

    /// What to run in a VM.
    #[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Request {
        /// The node's id for the VM. Read by the node, not by the guest.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        pub vm: String,
        /// The program and its arguments.
        pub argv: Vec<String>,
        /// Where it runs: a folder shared into the VM at the same path.
        #[serde(default)]
        pub cwd: String,
        #[serde(default)]
        pub env: BTreeMap<String, String>,
    }

    /// How it ended.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Exit {
        pub code: i32,
        /// The signal that ended it, if one did.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub signal: Option<i32>,
    }

    impl Exit {
        /// The code a shell gives it: 128 and the signal, for one a signal
        /// ended.
        pub fn shell_code(&self) -> i32 {
            match self.signal {
                Some(signal) => 128 + signal,
                None => self.code,
            }
        }
    }

    /// One frame, as bytes.
    pub fn frame(kind: u8, body: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(5 + body.len());
        out.push(kind);
        out.extend_from_slice(&(body.len() as u32).to_be_bytes());
        out.extend_from_slice(body);
        out
    }

    /// Reads one frame from a blocking reader. None at a clean end.
    pub fn read_frame(from: &mut impl std::io::Read) -> std::io::Result<Option<(u8, Vec<u8>)>> {
        let mut head = [0u8; 5];
        let mut got = 0;
        while got < head.len() {
            match from.read(&mut head[got..])? {
                0 if got == 0 => return Ok(None),
                0 => return Err(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "a frame was cut short")),
                n => got += n,
            }
        }
        let len = u32::from_be_bytes([head[1], head[2], head[3], head[4]]) as usize;
        if len > MOST {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, format!("a frame of {len} bytes is longer than {MOST}")));
        }
        let mut body = vec![0u8; len];
        from.read_exact(&mut body)?;
        Ok(Some((head[0], body)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_out_of_range_are_refused_with_the_range() {
        assert!(VmSettings::default().check().is_ok());
        for ms in VM_IDLE_SLEEP_CHOICES_MS {
            assert!(VmSettings { idle_sleep_ms: ms, ..VmSettings::default() }.check().is_ok());
        }
        for mb in VM_MEMORY_CHOICES_MB {
            assert!(VmSettings { memory_mb: mb, ..VmSettings::default() }.check().is_ok());
        }
        assert!(VmSettings { idle_sleep_ms: 30_000, ..VmSettings::default() }.check().unwrap_err().contains("1 to 60 minutes"));
        assert!(VmSettings { idle_sleep_ms: 61 * 60_000, ..VmSettings::default() }.check().is_err());
        assert!(VmSettings { idle_sleep_ms: 90_500, ..VmSettings::default() }.check().unwrap_err().contains("seconds"));
        assert!(VmSettings { memory_mb: 256, ..VmSettings::default() }.check().unwrap_err().contains("512 MB"));
        assert!(VmSettings { memory_mb: 1000, ..VmSettings::default() }.check().unwrap_err().contains("256 MB"));
    }

    #[test]
    fn settings_left_out_are_the_defaults() {
        let s: VmSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(s, VmSettings { enabled: true, idle_sleep_ms: 300_000, memory_mb: 2048, max_vms: 2, cpus: 2, network: VmNetwork { on: true, lan: true, tailnet: false } });
    }

    fn host(gb: u64, cpus: u32) -> HostCapacity {
        HostCapacity { total_ram_mb: gb * 1024, total_cpus: cpus }
    }

    #[test]
    fn a_64_gb_machine_refuses_ten_vms_of_8_gb_and_says_why() {
        let mac = host(64, 12);
        assert_eq!(mac.safe_ram_mb(), 48 * 1024, "a quarter is kept back");
        let ten = VmSettings { memory_mb: 8192, max_vms: 10, cpus: 1, ..VmSettings::default() };
        assert!(ten.check().is_ok(), "in range on its own");
        let why = ten.fits(Some(&mac)).unwrap_err();
        assert!(why.contains("64 GB") && why.contains("10 VMs of 8 GB") && why.contains("80 GB") && why.contains("48 GB"), "{why}");
        assert!(why.contains("Run at most 6 at 8 GB"), "{why}");
        // Six of 8 GB is 48 GB: it fits exactly.
        assert!(VmSettings { max_vms: 6, ..ten }.fits(Some(&mac)).is_ok());
    }

    #[test]
    fn one_vm_never_takes_more_than_the_machine_can_spare() {
        let small = host(16, 8);
        assert_eq!(small.safe_ram_mb(), 12 * 1024);
        let why = VmSettings { memory_mb: 16_384, max_vms: 1, ..VmSettings::default() }.fits(Some(&small)).unwrap_err();
        assert!(why.contains("16 GB") && why.contains("at most 12 GB"), "{why}");
        // A small machine keeps at least 4 GB.
        assert_eq!(host(8, 4).safe_ram_mb(), 4 * 1024);
    }

    #[test]
    fn cpus_are_held_to_the_machine_too() {
        let eight = host(64, 8);
        let why = VmSettings { cpus: 8, max_vms: 1, ..VmSettings::default() }.fits(Some(&eight)).unwrap_err();
        assert!(why.contains("8 CPUs") && why.contains("at most 7"), "{why}");
        let why = VmSettings { cpus: 2, max_vms: 4, memory_mb: 1024, ..VmSettings::default() }.fits(Some(&eight)).unwrap_err();
        assert!(why.contains("4 VMs of 2 CPUs") && why.contains("need 8") && why.contains("Run at most 3"), "{why}");
        assert!(VmSettings { cpus: 2, max_vms: 3, memory_mb: 1024, ..VmSettings::default() }.fits(Some(&eight)).is_ok());
    }

    #[test]
    fn a_machine_that_said_nothing_is_held_only_to_the_ranges() {
        let big = VmSettings { memory_mb: 65_536, max_vms: 64, cpus: 64, ..VmSettings::default() };
        assert!(big.check().is_ok() && big.fits(None).is_ok());
        assert!(VmSettings { max_vms: 0, ..VmSettings::default() }.check().unwrap_err().contains("max_vms"));
        assert!(VmSettings { cpus: 65, ..VmSettings::default() }.check().unwrap_err().contains("cpus"));
        let here = HostCapacity::of_this_machine();
        assert!(here.is_none_or(|h| h.total_ram_mb > 0 && h.total_cpus > 0));
    }

    #[test]
    fn a_report_reads_as_the_spec_names_it() {
        let r = VmReport {
            available: true,
            reason: None,
            driver: VmDriverKind::CloudHypervisor,
            settings: VmSettings::default(),
            active: vec![ActiveVm { id: "vm1".into(), compartment: None, thread: None, label: "Usage rollups".into(), started_at: 5, idle_since: Some(9), state: VmState::Sleeping, network: Some(VmNetwork::OFF) }],
        };
        let v = serde_json::to_value(&r).unwrap();
        assert_eq!(v["driver"], "cloud_hypervisor");
        assert_eq!(v["active_vms"][0]["state"], "sleeping");
        assert_eq!(v["active_vms"][0]["idle_since"], 9);
        let back: VmReport = serde_json::from_value(v).unwrap();
        assert_eq!(back, r);
        assert_eq!(r.awake().count(), 0);
    }

    #[test]
    fn a_node_that_said_nothing_is_not_available() {
        let m = MicroVm::of(&VmSettings::default(), None);
        assert!(!m.available && m.enabled && !m.usable());
        let m = MicroVm::of(&VmSettings { enabled: false, ..VmSettings::default() }, Some(&VmReport { available: true, ..VmReport::default() }));
        assert!(m.available && !m.usable());
    }

    #[test]
    fn exec_frames_go_and_come_back_whole() {
        let mut bytes = exec::frame(exec::STDOUT, b"hello");
        bytes.extend(exec::frame(exec::EXIT, br#"{"code":3}"#));
        let mut r = std::io::Cursor::new(bytes);
        assert_eq!(exec::read_frame(&mut r).unwrap(), Some((exec::STDOUT, b"hello".to_vec())));
        let (kind, body) = exec::read_frame(&mut r).unwrap().unwrap();
        assert_eq!(kind, exec::EXIT);
        assert_eq!(serde_json::from_slice::<exec::Exit>(&body).unwrap().shell_code(), 3);
        assert_eq!(exec::read_frame(&mut r).unwrap(), None);
        let mut cut = std::io::Cursor::new(vec![exec::STDOUT, 0, 0]);
        assert!(exec::read_frame(&mut cut).is_err());
        let mut long = std::io::Cursor::new(exec::frame(exec::STDOUT, &[])[..1].iter().copied().chain((u32::MAX).to_be_bytes()).collect::<Vec<_>>());
        assert!(exec::read_frame(&mut long).is_err());
        assert_eq!(exec::Exit { code: 0, signal: Some(9) }.shell_code(), 137);
    }

    #[test]
    fn the_readiness_frames_take_tags_no_other_frame_has() {
        // 0..=6 here, 7..=10 the guest agent's own (`pill_vm_guest::wire`).
        let taken = [exec::REQUEST, exec::STDIN, exec::STDIN_END, exec::STDOUT, exec::STDERR, exec::EXIT, exec::ERROR, 7, 8, 9, 10];
        for tag in [exec::PING, exec::PONG] {
            assert!(!taken.contains(&tag), "frame tag {tag} is taken");
        }
        assert_ne!(exec::PING, exec::PONG);
        // Empty, and whole on the wire.
        let mut r = std::io::Cursor::new([exec::frame(exec::PING, &[]), exec::frame(exec::PONG, &[])].concat());
        assert_eq!(exec::read_frame(&mut r).unwrap(), Some((exec::PING, Vec::new())));
        assert_eq!(exec::read_frame(&mut r).unwrap(), Some((exec::PONG, Vec::new())));
        assert_eq!(exec::read_frame(&mut r).unwrap(), None);
    }

    #[test]
    fn a_microvm_from_before_r4c_reads_with_the_defaults() {
        let older: MicroVm = serde_json::from_value(serde_json::json!({ "available": true, "driver": "mock", "enabled": true, "idle_sleep_ms": 300000, "memory_mb": 2048 })).unwrap();
        assert_eq!((older.max_vms, older.cpus), (VM_MAX_VMS, VM_CPUS));
        assert_eq!(older.network, VmNetwork::default());
        let m = MicroVm::of(&VmSettings { network: VmNetwork::OFF, ..VmSettings::default() }, None);
        assert_eq!(m.network, VmNetwork::OFF);
    }

    const ALL: [bool; 2] = [false, true];

    fn every_network() -> Vec<VmNetwork> {
        let mut all = Vec::new();
        for on in ALL {
            for lan in ALL {
                for tailnet in ALL {
                    all.push(VmNetwork { on, lan, tailnet });
                }
            }
        }
        all
    }

    #[test]
    fn a_network_left_out_is_on_with_the_lan_and_without_the_tailnet() {
        let n: VmNetwork = serde_json::from_str("{}").unwrap();
        assert_eq!(n, VmNetwork { on: true, lan: true, tailnet: false });
        assert_eq!(n, VmNetwork::default());
        let off: VmNetwork = serde_json::from_str(r#"{"on":false}"#).unwrap();
        assert_eq!(off, VmNetwork { on: false, lan: true, tailnet: false });
        for n in every_network() {
            assert_eq!(serde_json::from_value::<VmNetwork>(serde_json::to_value(n).unwrap()).unwrap(), n);
        }
    }

    #[test]
    fn rows_from_before_networking_read_with_the_defaults_or_none() {
        // A node's settings before networking: on, with the LAN.
        let old: VmSettings = serde_json::from_value(serde_json::json!({ "enabled": true, "idle_sleep_ms": 300000, "memory_mb": 2048, "max_vms": 2, "cpus": 2 })).unwrap();
        assert_eq!(old.network, VmNetwork::default());
        let set = VmSettings { network: VmNetwork { on: true, lan: false, tailnet: true }, ..VmSettings::default() };
        assert_eq!(serde_json::from_value::<VmSettings>(serde_json::to_value(set).unwrap()).unwrap(), set);
        // A turn's isolation from an older hub: the node's own default.
        let iso: Isolation = serde_json::from_value(serde_json::json!({ "key": "thr_1", "label": "Usage rollups" })).unwrap();
        assert_eq!(iso.network, None);
        let v = serde_json::to_value(&iso).unwrap();
        assert!(v.get("network").is_none(), "{v}");
        let iso = Isolation { network: Some(VmNetwork::OFF), ..iso };
        assert_eq!(serde_json::from_value::<Isolation>(serde_json::to_value(&iso).unwrap()).unwrap(), iso);
        // A VM an older node reports: it did not say.
        let vm: ActiveVm = serde_json::from_value(serde_json::json!({ "id": "vm1", "started_at": 1, "state": "running" })).unwrap();
        assert_eq!(vm.network, None);
        assert!(serde_json::to_value(&vm).unwrap().get("network").is_none());
        let vm = ActiveVm { network: Some(VmNetwork::default()), ..vm };
        assert_eq!(serde_json::from_value::<ActiveVm>(serde_json::to_value(&vm).unwrap()).unwrap(), vm);
    }

    #[test]
    fn within_holds_when_every_reach_the_first_gives_the_second_gives_too() {
        let n = |on, lan, tailnet| VmNetwork { on, lan, tailnet };
        // Off gives nothing: within anything.
        for other in every_network() {
            assert!(VmNetwork::OFF.within(&other));
            assert!(n(false, true, true).within(&other));
        }
        // On is within only what is on.
        assert!(!n(true, false, false).within(&n(false, true, true)));
        assert!(n(true, false, false).within(&n(true, false, false)));
        assert!(n(true, false, false).within(&n(true, true, true)));
        assert!(!n(true, true, false).within(&n(true, false, false)));
        assert!(n(true, true, false).within(&n(true, true, false)));
        assert!(!n(true, false, true).within(&n(true, true, false)));
        assert!(n(true, false, true).within(&n(true, false, true)));
        assert!(!n(true, true, true).within(&VmNetwork::default()));
        assert!(VmNetwork::default().within(&n(true, true, true)));
        // The whole table: within is what narrowest says it is, for what is on.
        for a in every_network() {
            for b in every_network() {
                let by_fields = !a.on || (b.on && (b.lan || !a.lan) && (b.tailnet || !a.tailnet));
                assert_eq!(a.within(&b), by_fields, "{a:?} within {b:?}");
                assert!(a.within(&a), "{a:?}");
                // The narrowest of two is within both.
                let least = a.narrowest(b);
                assert!(least.within(&a) && least.within(&b), "{a:?} {b:?} -> {least:?}");
                if a.on && b.on {
                    assert_eq!(a.within(&b), a.narrowest(b) == a, "{a:?} {b:?}");
                }
            }
        }
    }

    #[test]
    fn narrowest_takes_each_field_from_the_narrower() {
        for a in every_network() {
            for b in every_network() {
                let least = a.narrowest(b);
                assert_eq!(least, VmNetwork { on: a.on && b.on, lan: a.lan && b.lan, tailnet: a.tailnet && b.tailnet });
                assert_eq!(least, b.narrowest(a));
            }
        }
        let node = VmNetwork { on: true, lan: true, tailnet: true };
        assert_eq!(node.narrowest(VmNetwork::default()), VmNetwork::default());
        assert_eq!(VmNetwork::default().narrowest(VmNetwork { on: true, lan: false, tailnet: true }), VmNetwork { on: true, lan: false, tailnet: false });
        assert!(!VmNetwork::default().narrowest(VmNetwork::OFF).on);
    }

    #[test]
    fn narrower_than_the_default_is_off_or_without_the_lan() {
        assert!(!VmNetwork::default().narrows_default());
        assert!(!VmNetwork { tailnet: true, ..VmNetwork::default() }.narrows_default(), "a tailnet is wider");
        assert!(VmNetwork::OFF.narrows_default());
        assert!(VmNetwork { lan: false, ..VmNetwork::default() }.narrows_default());
        assert!(VmNetwork { lan: false, tailnet: true, on: true }.narrows_default());
        assert_eq!(effective_network(None, None), None);
        let p = VmNetwork { lan: false, ..VmNetwork::default() };
        assert_eq!(effective_network(None, Some(&p)), Some(p));
        assert_eq!(effective_network(Some(&VmNetwork::OFF), Some(&p)), Some(VmNetwork::OFF));
    }

    #[test]
    fn limits_stay_within_what_a_member_may_set_and_a_small_machine_says_it_has_none() {
        let huge = HostCapacity { total_ram_mb: 1024 * 1024, total_cpus: 256 };
        assert_eq!((huge.most_memory_mb_per_vm(), huge.most_cpus_per_vm()), (VM_MEMORY_MAX_MB, VM_CPUS_MOST));
        assert_eq!(huge.most_vms_at(&VmSettings { memory_mb: 512, cpus: 1, ..VmSettings::default() }), VM_MAX_VMS_MOST);
        let four = HostCapacity { total_ram_mb: 4096, total_cpus: 4 };
        assert_eq!(four.most_memory_mb_per_vm(), 0);
        let why = VmSettings::default().fits(Some(&four)).unwrap_err();
        assert!(why.contains("has none to give an Isolated VM") && !why.contains("0 MB"), "{why}");
    }

    #[test]
    fn default_caps_are_fitted_to_a_small_machine_and_set_ones_are_kept() {
        let small = HostCapacity { total_ram_mb: 16_384, total_cpus: 4 };
        // 2 VMs of 2 CPUs need 4; this machine gives 3.
        assert!(VmSettings::default().fits(Some(&small)).is_err());
        let fitted = VmSettings::default().fitted_to(&small, false, false);
        assert_eq!((fitted.max_vms, fitted.cpus), (1, 2));
        assert!(fitted.fits(Some(&small)).is_ok());
        let two = HostCapacity { total_ram_mb: 16_384, total_cpus: 2 };
        let fitted = VmSettings::default().fitted_to(&two, false, false);
        assert_eq!((fitted.max_vms, fitted.cpus), (1, 1));
        // What the member set is held as set: still refused.
        let kept = VmSettings { max_vms: 2, ..VmSettings::default() }.fitted_to(&small, true, true);
        assert_eq!((kept.max_vms, kept.cpus), (2, 2));
        assert!(kept.fits(Some(&small)).is_err());
    }
}
