//! A driver for tests: the "VM" is the guest agent, served in this process
//! over in-memory streams, running commands on this machine. It keeps a log
//! of what it was asked, so tests see boots, restores, sleeps and balloons.

use std::sync::{Arc, Mutex};

use pill_proto::vm::VmDriverKind;

use super::driver::{BootSpec, GuestStream, MicroVmDriver, Probe, Running};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Did {
    Boot { id: String, memory_mb: u32, cpus: u32, restored: bool, shares: usize },
    Balloon { id: String, target_mb: u32 },
    Save { id: String },
    Stop { id: String },
    /// The guest was asked to write its disks out.
    Sync { id: String },
}

/// One boot's network device and kernel command line.
pub type Booted = (Option<super::driver::NetSpec>, String);

#[derive(Clone, Default)]
pub struct MockDriver {
    pub log: Arc<Mutex<Vec<Did>>>,
    /// Why this "machine" cannot run a VM, when it cannot.
    pub unavailable: Option<String>,
    pub can_save: bool,
    /// Switched off for now: its probe says no and it boots nothing (a
    /// driver that went away under the node).
    pub down: Arc<std::sync::atomic::AtomicBool>,
    /// The kind it says it is (`Mock` unless set), to tell drivers apart.
    pub named: Option<VmDriverKind>,
    /// The network program it would give VMs a device through (None: it
    /// gives none). [`MockDriver::new`] names one, which is never run.
    pub net: Option<std::path::PathBuf>,
    /// With no `net`: it would give one, and its network program is missing.
    pub net_missing: bool,
    /// Each boot's network device and kernel command line, in order.
    pub networks: Arc<Mutex<Vec<Booted>>>,
    /// The VMs up now, for [`MockDriver::crash`].
    pub up: Arc<Mutex<Vec<Arc<Crash>>>>,
    /// A saved state does not restore: the VM boots cold instead, as a
    /// driver whose restore failed does.
    pub fail_restore: Arc<std::sync::atomic::AtomicBool>,
    /// A save fails part way: it writes part of a state, then says so.
    pub fail_save: Arc<std::sync::atomic::AtomicBool>,
    /// How long each boot takes, in milliseconds.
    pub boot_ms: Arc<std::sync::atomic::AtomicU64>,
    /// How long each save takes, in milliseconds (its VMM holding its
    /// memory all the while).
    pub save_ms: Arc<std::sync::atomic::AtomicU64>,
    /// Each save waits here first, when set: a barrier as wide as the VMs
    /// it saves together passes only once every one of their saves has
    /// begun (saves one after another wait on it for ever).
    pub save_gate: Option<Arc<tokio::sync::Barrier>>,
    /// Asked as each VM is to write its disks out, with its folder: what is there
    /// by then.
    pub at_sync: Arc<Mutex<Option<AtSync>>>,
    /// Where the guest looks for a program before this machine's own places.
    pub programs: Option<std::path::PathBuf>,
    /// While set, a connection the node ends first is never seen to end on
    /// the guest's side, as a VMM that does not pass that end on has it.
    pub keeps_ended: Arc<std::sync::atomic::AtomicBool>,
}

pub type AtSync = Box<dyn FnMut(&std::path::Path) + Send>;

/// Where a mock VM's own disk is, in its folder: its guest's home. It goes with
/// the VM's folder, as its disk does.
pub const DISK: &str = "mock-disk";

/// A mock VM's guest, which [`MockDriver::crash`] ends.
#[derive(Default)]
pub struct Crash {
    crashed: std::sync::atomic::AtomicBool,
    serving: Mutex<Vec<tokio::task::AbortHandle>>,
}

impl MockDriver {
    pub fn new() -> Self {
        Self { can_save: true, net: Some("/opt/pill/pill-vm-net".into()), ..Self::default() }
    }

    pub fn did(&self) -> Vec<Did> {
        self.log.lock().unwrap().clone()
    }

    /// Every VM up now crashes: its guest stops answering, mid-command, and
    /// the VM says it is gone (as a helper that died does).
    pub fn crash(&self) {
        for vm in self.up.lock().unwrap().drain(..) {
            vm.crashed.store(true, std::sync::atomic::Ordering::SeqCst);
            for task in vm.serving.lock().unwrap().drain(..) {
                task.abort();
            }
        }
    }

    /// Switches it off (true) or on again.
    pub fn set_down(&self, down: bool) {
        self.down.store(down, std::sync::atomic::Ordering::SeqCst);
    }

    fn why_not(&self) -> Option<String> {
        if self.down.load(std::sync::atomic::Ordering::SeqCst) {
            return Some("switched off".into());
        }
        self.unavailable.clone()
    }
}

struct MockVm {
    crash: Arc<Crash>,
    id: String,
    instance: std::path::PathBuf,
    at_sync: Arc<Mutex<Option<AtSync>>>,
    programs: Option<std::path::PathBuf>,
    state: std::path::PathBuf,
    restored: bool,
    can_save: bool,
    log: Arc<Mutex<Vec<Did>>>,
    fail_save: Arc<std::sync::atomic::AtomicBool>,
    save_ms: Arc<std::sync::atomic::AtomicU64>,
    save_gate: Option<Arc<tokio::sync::Barrier>>,
    keeps_ended: Arc<std::sync::atomic::AtomicBool>,
    /// The guest agent's, of every connection to it.
    runs: pill_vm_guest::Runs,
}

#[async_trait::async_trait]
impl MicroVmDriver for MockDriver {
    fn kind(&self) -> VmDriverKind {
        self.named.unwrap_or(VmDriverKind::Mock)
    }

    async fn probe(&self) -> Probe {
        match self.why_not() {
            Some(why) => Probe::no(self.kind(), why),
            None => Probe::yes(self.kind()),
        }
    }

    fn can_save(&self) -> bool {
        self.can_save
    }

    fn net_program(&self) -> Option<std::path::PathBuf> {
        self.net.clone()
    }

    fn net_program_missing(&self) -> bool {
        self.net.is_none() && self.net_missing
    }

    async fn boot(&self, spec: &BootSpec) -> anyhow::Result<Box<dyn Running>> {
        if let Some(why) = self.why_not() {
            anyhow::bail!("{why}");
        }
        let delay = self.boot_ms.load(std::sync::atomic::Ordering::SeqCst);
        if delay > 0 {
            tokio::time::sleep(std::time::Duration::from_millis(delay)).await;
        }
        let restored = self.can_save && spec.has_state() && !self.fail_restore.load(std::sync::atomic::Ordering::SeqCst);
        self.networks.lock().unwrap().push((spec.network.clone(), spec.cmdline.clone()));
        self.log.lock().unwrap().push(Did::Boot { id: spec.id.clone(), memory_mb: spec.memory_mb, cpus: spec.cpus, restored, shares: spec.shares.len() });
        let crash = Arc::new(Crash::default());
        self.up.lock().unwrap().push(crash.clone());
        std::fs::create_dir_all(spec.instance.join(DISK))?;
        Ok(Box::new(MockVm { crash, id: spec.id.clone(), instance: spec.instance.clone(), at_sync: self.at_sync.clone(), programs: self.programs.clone(), state: spec.state.clone(), restored, can_save: self.can_save, log: self.log.clone(), fail_save: self.fail_save.clone(), save_ms: self.save_ms.clone(), save_gate: self.save_gate.clone(), keeps_ended: self.keeps_ended.clone(), runs: Default::default() }))
    }
}

#[async_trait::async_trait]
impl Running for MockVm {
    fn restored(&self) -> bool {
        self.restored
    }

    fn can_save(&self) -> bool {
        self.can_save
    }

    async fn sync(&self) {
        self.log.lock().unwrap().push(Did::Sync { id: self.id.clone() });
        if let Some(asked) = self.at_sync.lock().unwrap().as_mut() {
            asked(&self.instance);
        }
    }

    async fn connect(&self) -> anyhow::Result<Box<dyn GuestStream>> {
        if self.crash.crashed.load(std::sync::atomic::Ordering::SeqCst) {
            anyhow::bail!("the VM's guest is not reachable: it crashed");
        }
        // The guest's end sits behind a relay: a crash aborts the relay, and
        // the node's end then reads EOF the way a dead helper's socket does,
        // whatever the guest agent's own tasks still hold.
        let (ours, near) = tokio::io::duplex(1 << 16);
        let (far, theirs) = tokio::io::duplex(1 << 16);
        let mut base_env = vec![("HOME".to_owned(), self.instance.join(DISK).to_string_lossy().into_owned())];
        if let Some(programs) = &self.programs {
            base_env.push(("PATH".to_owned(), format!("{}:{}", programs.display(), std::env::var("PATH").unwrap_or_default())));
        }
        let runner = pill_vm_guest::Runner { base_env, runs: self.runs.clone(), ..pill_vm_guest::Runner::default() };
        let guest = tokio::spawn(pill_vm_guest::serve(theirs, runner));
        // Each way on its own: a write toward a guest that has already
        // ended (the caller's end of input coming after its exit) fails,
        // and must not take with it what the guest said back that is not
        // yet passed on (its exit). `copy_bidirectional` ends both ways at
        // the first error, and the node then read an end with no exit.
        let keeps_ended = self.keeps_ended.load(std::sync::atomic::Ordering::SeqCst);
        let relay = tokio::spawn(async move {
            use tokio::io::AsyncWriteExt;
            let (mut from_node, mut to_node) = tokio::io::split(near);
            let (mut from_guest, mut to_guest) = tokio::io::split(far);
            let up = async {
                let _ = tokio::io::copy(&mut from_node, &mut to_guest).await;
                let _ = to_guest.shutdown().await;
            };
            let down = async {
                let _ = tokio::io::copy(&mut from_guest, &mut to_node).await;
                if keeps_ended {
                    std::future::pending::<()>().await;
                }
                let _ = to_node.shutdown().await;
            };
            tokio::join!(up, down);
        });
        self.crash.serving.lock().unwrap().extend([guest.abort_handle(), relay.abort_handle()]);
        Ok(Box::new(ours))
    }

    async fn balloon(&self, target_mb: u32) -> anyhow::Result<()> {
        self.log.lock().unwrap().push(Did::Balloon { id: self.id.clone(), target_mb });
        Ok(())
    }

    async fn save(self: Box<Self>) -> anyhow::Result<()> {
        if let Some(gate) = &self.save_gate {
            gate.wait().await;
        }
        let delay = self.save_ms.load(std::sync::atomic::Ordering::SeqCst);
        if delay > 0 {
            tokio::time::sleep(std::time::Duration::from_millis(delay)).await;
        }
        std::fs::create_dir_all(&self.state)?;
        if self.fail_save.load(std::sync::atomic::Ordering::SeqCst) {
            std::fs::write(self.state.join("memory"), b"half")?;
            anyhow::bail!("the mock's save failed part way");
        }
        std::fs::write(self.state.join("memory"), b"saved")?;
        self.log.lock().unwrap().push(Did::Save { id: self.id.clone() });
        Ok(())
    }

    async fn stop(self: Box<Self>) -> anyhow::Result<()> {
        self.log.lock().unwrap().push(Did::Stop { id: self.id.clone() });
        Ok(())
    }

    fn gone(&self) -> Option<String> {
        self.crash.crashed.load(std::sync::atomic::Ordering::SeqCst).then(|| "the guest crashed".to_owned())
    }
}
