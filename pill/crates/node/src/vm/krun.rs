//! libkrun, through `pill-vm-krun` (`crates/node/vm/krun/`): KVM on Linux,
//! Hypervisor.framework on Apple silicon, the Windows Hypervisor Platform on
//! x86_64 Windows. One helper process per VM, spoken to as `pill-vm-darwin`
//! is (`helper.rs`): libkrun's `krun_start_enter` takes the process over, and
//! HVF allows one VM per process.
//!
//! libkrun cannot save a VM's state: sleeping stops the VM (after the guest
//! has written its disks out) and waking boots it cold. The helper runs with
//! no environment at all, the VM has no network device and its vsock has no
//! TSI, so the guest reaches nothing but its exec port and its shares.
//!
//! The VMM does the guest's I/O, so the helper confines itself before the VM
//! starts (`vm/krun/src/confine.rs`: Landlock and seccomp on Linux, Seatbelt on
//! macOS, an AppContainer on Windows) to the image, the VM's folder and the
//! shares, and boots none where it cannot. On Linux it puts no link, folder or
//! pipe in the VM's own folder, nor moves one there away, as cloud-hypervisor
//! (`linux.rs`); in a share it may, for the guest.

use std::path::PathBuf;

use pill_proto::vm::VmDriverKind;
use serde_json::json;

use super::driver::{BootSpec, Locate, MicroVmDriver, Probe, Running, find_program, socket_fits};
use super::helper::{self, Asker, Probed};
use super::leftovers::Leftovers;
use super::linux::{NO_HARDWARE, NO_RUNTIME, NOT_ALLOWED};

pub const HELPER: &str = "pill-vm-krun";

/// Why this machine cannot run one through libkrun, as a screen says it.
pub const NO_WHP: &str = "The Windows Hypervisor Platform is turned off on this machine";
pub const NO_CONFINEMENT: &str = "This machine cannot seal an Isolated VM off, so it runs none";
pub const NOT_ANSWERING: &str = "The virtualization runtime on this machine is not responding";
pub const CANNOT_HERE: &str = "This machine cannot run an Isolated VM right now";

pub struct KrunDriver {
    helper: Locate,
    /// pill-vm-net: without it, VMs have loopback only.
    net: Locate,
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    kvm: PathBuf,
    asker: Asker,
    /// What its helpers left, on Windows.
    leftovers: std::sync::Arc<Leftovers>,
}

impl Default for KrunDriver {
    fn default() -> Self {
        Self::new()
    }
}

impl KrunDriver {
    /// The node's: its helpers looked for again on each probe and boot, so
    /// one installed while the node runs is found without a restart.
    pub fn new() -> Self {
        Self { helper: Locate::search(|| find_program(HELPER, Some("PILL_VM_KRUN"))), net: Locate::search(super::driver::find_net_program), kvm: PathBuf::from("/dev/kvm"), asker: Asker::default(), leftovers: Leftovers::new() }
    }

    /// For tests: this helper (or none) and this KVM device, never looked
    /// for on this machine.
    pub fn with(helper: Option<PathBuf>, kvm: PathBuf) -> Self {
        Self { helper: Locate::Fixed(helper), net: Locate::Fixed(None), kvm, asker: Asker::default(), leftovers: Leftovers::new() }
    }

    /// For tests: the helper wherever `helper` finds it, each time.
    pub fn searching(helper: Locate, kvm: PathBuf) -> Self {
        Self { helper, net: Locate::Fixed(None), kvm, asker: Asker::default(), leftovers: Leftovers::new() }
    }
}

/// What the helper's `code` means, in the words a screen shows.
fn plain(code: &str) -> &'static str {
    match code {
        "no_hardware" => NO_HARDWARE,
        "not_allowed" => NOT_ALLOWED,
        // The Windows feature, not the hardware: an administrator turns it on.
        "no_whp" => NO_WHP,
        // libkrun, or a part of it, is not there or not as built for pill.
        "no_blk" | "no_dll" => NO_RUNTIME,
        "no_confinement" => NO_CONFINEMENT,
        _ => CANNOT_HERE,
    }
}

#[async_trait::async_trait]
impl MicroVmDriver for KrunDriver {
    fn kind(&self) -> VmDriverKind {
        VmDriverKind::Libkrun
    }

    async fn probe(&self) -> Probe {
        let kind = VmDriverKind::Libkrun;
        if cfg!(all(target_os = "macos", not(target_arch = "aarch64"))) {
            // libkrun's Hypervisor.framework backend is arm64 only.
            tracing::debug!("libkrun does not run on an Intel Mac: Virtualization.framework does");
            return Probe::no(kind, CANNOT_HERE);
        }
        if cfg!(all(windows, not(target_arch = "x86_64"))) {
            // The chain has no libkrun there either (`this_machines_drivers`).
            return Probe::no(kind, super::os_capability().reason().unwrap_or(CANNOT_HERE));
        }
        #[cfg(target_os = "linux")]
        if let Some(why) = super::linux::kvm_refused(&self.kvm) {
            return Probe::no(kind, why);
        }
        let Some(program) = self.helper.path() else {
            tracing::info!("{HELPER} is not installed next to pill-node");
            return Probe::no(kind, NO_RUNTIME);
        };
        match self.asker.probe(&program, true).await {
            Probed::Said(said) if said["available"] == true => Probe::yes(kind),
            Probed::Said(said) => {
                let code = said["code"].as_str().unwrap_or_default();
                tracing::info!(code, reason = said["reason"].as_str().unwrap_or_default(), "libkrun cannot run a VM here");
                Probe::no(kind, plain(code))
            }
            Probed::Silent(why) => {
                // Most often: libkrun is not beside it (its lib/ folder).
                tracing::info!(why, "{HELPER} did not answer: is libkrun installed beside it?");
                Probe::no(kind, NOT_ANSWERING)
            }
        }
    }

    fn can_save(&self) -> bool {
        false
    }

    fn net_program(&self) -> Option<PathBuf> {
        self.net.path()
    }

    fn net_program_missing(&self) -> bool {
        self.net.path().is_none()
    }

    async fn boot(&self, spec: &BootSpec) -> anyhow::Result<Box<dyn Running>> {
        let program = self.helper.path().ok_or_else(|| anyhow::anyhow!("{HELPER} is not installed next to pill-node"))?;
        let socket = spec.guest_socket.clone();
        socket_fits(&socket)?;
        let mut params = super::darwin::boot_params(spec, &socket);
        if let Some(format) = &spec.kernel_format {
            params["kernel_format"] = json!(format);
        }
        // Windows: the helper only supervises the VMM (`vm/krun/src/windows.rs`).
        // Elsewhere it is the VMM.
        helper::boot(&program, HELPER, &spec.instance, socket, spec.state.clone(), params, true, false, cfg!(windows), &self.leftovers).await
    }

    fn tidy(&self) {
        // Elsewhere the helper is confined by itself: it changes nothing on
        // the machine that outlives it.
        if cfg!(windows) {
            self.leftovers.sweep_if_due(|| self.helper.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_network_program_that_is_not_installed_is_what_its_vms_lack() {
        let without = KrunDriver::with(None, PathBuf::from("/dev/kvm"));
        assert!(without.net_program().is_none() && without.net_program_missing());
        let with = KrunDriver { net: Locate::Fixed(Some("/opt/pill/pill-vm-net".into())), ..without };
        assert!(with.net_program().is_some() && !with.net_program_missing());
    }

    #[tokio::test]
    async fn a_machine_without_the_helper_or_kvm_says_so_in_plain_words() {
        let dir = std::env::temp_dir().join(format!("pill-krun-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let kvm = dir.join("kvm");
        std::fs::write(&kvm, b"").unwrap();
        let probe = KrunDriver::with(None, kvm.clone()).probe().await;
        assert!(!probe.available);
        assert_eq!(probe.driver, VmDriverKind::Libkrun);
        if cfg!(any(target_os = "linux", all(target_os = "macos", target_arch = "aarch64"), all(windows, target_arch = "x86_64"))) {
            assert_eq!(probe.reason.as_deref(), Some(NO_RUNTIME));
        }
        #[cfg(target_os = "linux")]
        {
            let probe = KrunDriver::with(None, dir.join("none")).probe().await;
            assert_eq!(probe.reason.as_deref(), Some(NO_HARDWARE));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn what_the_helper_says_becomes_plain_words() {
        if cfg!(all(target_os = "macos", not(target_arch = "aarch64"))) {
            return;
        }
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("pill-krun-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let kvm = dir.join("kvm");
        std::fs::write(&kvm, b"").unwrap();
        let said = |answer: &str| {
            let path = dir.join(format!("helper-{}", uuid::Uuid::new_v4().simple()));
            std::fs::write(&path, format!("#!/bin/sh\necho '{answer}'\n")).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            // Another test's child forked while the script was open for
            // writing holds it until it execs ("text file busy"): wait until
            // it runs once, after which nothing can hold it again.
            for _ in 0..200 {
                match std::process::Command::new(&path).output() {
                    Err(err) if err.raw_os_error() == Some(libc::ETXTBSY) => std::thread::sleep(std::time::Duration::from_millis(10)),
                    _ => break,
                }
            }
            path
        };
        let yes = KrunDriver::with(Some(said(r#"{"available":true,"reason":null,"code":null}"#)), kvm.clone()).probe().await;
        assert!(yes.available);
        let no = KrunDriver::with(Some(said(r#"{"available":false,"reason":"/dev/kvm: denied","code":"not_allowed"}"#)), kvm.clone()).probe().await;
        assert_eq!(no.reason.as_deref(), Some(NOT_ALLOWED));
        let silent = KrunDriver::with(Some(said("dyld: Library not loaded")), kvm).probe().await;
        assert_eq!(silent.reason.as_deref(), Some(NOT_ANSWERING));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A helper installed while the node runs is found by the next probe,
    /// with no restart: the node's driver looks again each time.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_helper_installed_while_the_node_runs_is_found_by_the_next_probe() {
        if cfg!(all(target_os = "macos", not(target_arch = "aarch64"))) {
            return;
        }
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("pill-krun-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let kvm = dir.join("kvm");
        std::fs::write(&kvm, b"").unwrap();
        let at = dir.join("bin");
        std::fs::create_dir_all(&at).unwrap();
        let place = at.clone();
        let driver = KrunDriver::searching(Locate::search(move || Some(place.join(HELPER)).filter(|p| p.is_file())), kvm);
        let before = driver.probe().await;
        assert!(!before.available);
        assert_eq!(before.reason.as_deref(), Some(NO_RUNTIME));
        // Installed beside it now: written aside and moved in whole, as an
        // update puts a program in place.
        let staged = dir.join("staged");
        std::fs::write(&staged, "#!/bin/sh\necho '{\"available\":true,\"reason\":null,\"code\":null}'\n").unwrap();
        std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o755)).unwrap();
        for _ in 0..200 {
            match std::process::Command::new(&staged).output() {
                Err(err) if err.raw_os_error() == Some(libc::ETXTBSY) => std::thread::sleep(std::time::Duration::from_millis(10)),
                _ => break,
            }
        }
        std::fs::rename(&staged, at.join(HELPER)).unwrap();
        let after = driver.probe().await;
        assert!(after.available, "{:?}", after.reason);
        // And taken away again: missed again.
        std::fs::remove_file(at.join(HELPER)).unwrap();
        assert_eq!(driver.probe().await.reason.as_deref(), Some(NO_RUNTIME));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A helper that answers too late, as on a machine busy booting another VM,
    /// takes back nothing it said until it has done so for a while. That it
    /// cannot run one, or does not run itself, counts at once.
    #[cfg(unix)]
    #[tokio::test]
    async fn an_answer_that_comes_too_late_is_no_no() {
        if cfg!(all(target_os = "macos", not(target_arch = "aarch64"))) {
            return;
        }
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("pill-krun-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let (kvm, helper, says) = (dir.join("kvm"), dir.join(HELPER), dir.join("says"));
        std::fs::write(&kvm, b"").unwrap();
        // It says what the file does; with no file, nothing for a long time.
        std::fs::write(&helper, format!("#!/bin/sh\n[ -e '{0}' ] || exec /bin/sleep 60\nexec /bin/cat '{0}'\n", says.display())).unwrap();
        std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o755)).unwrap();
        let (yes, no) = (r#"{"available":true,"reason":null,"code":null}"#, r#"{"available":false,"reason":"denied","code":"not_allowed"}"#);
        std::fs::write(&says, yes).unwrap();
        for _ in 0..200 {
            match std::process::Command::new(&helper).output() {
                Err(err) if err.raw_os_error() == Some(libc::ETXTBSY) => std::thread::sleep(std::time::Duration::from_millis(10)),
                _ => break,
            }
        }
        let driver = KrunDriver::with(Some(helper), kvm);
        let says_now = |said: Option<&str>| match said {
            Some(said) => std::fs::write(&says, said).unwrap(),
            None => std::fs::remove_file(&says).unwrap(),
        };
        // Its time runs out at once while the clock is stopped.
        let late = || async {
            tokio::time::pause();
            let probe = driver.probe().await;
            tokio::time::resume();
            probe.reason
        };
        let not_answering = Some(NOT_ANSWERING.to_owned());

        says_now(None);
        assert_eq!(late().await, not_answering, "it never said that it can");
        for _ in 0..2 {
            says_now(Some(yes));
            assert_eq!(driver.probe().await.reason, None);
            says_now(None);
            assert_eq!([late().await, late().await, late().await, late().await], [None, None, not_answering.clone(), not_answering.clone()]);
        }
        for (said, reason) in [(no, NOT_ALLOWED), ("dyld: Library not loaded", NOT_ANSWERING)] {
            says_now(Some(yes));
            assert!(driver.probe().await.available);
            says_now(Some(said));
            assert_eq!(driver.probe().await.reason.as_deref(), Some(reason), "at once");
            says_now(None);
            assert_eq!(late().await, not_answering, "it said no last");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Every code a helper gives has words of its own, and one it does not
    /// give yet still says no.
    #[test]
    fn each_code_of_the_helpers_is_said_in_plain_words() {
        for (code, words) in [
            ("no_hardware", NO_HARDWARE),
            ("not_allowed", NOT_ALLOWED),
            ("no_whp", NO_WHP),
            ("no_blk", NO_RUNTIME),
            ("no_dll", NO_RUNTIME),
            ("no_confinement", NO_CONFINEMENT),
            ("something_new", CANNOT_HERE),
            ("", CANNOT_HERE),
        ] {
            assert_eq!(plain(code), words, "{code}");
        }
    }

    #[test]
    fn what_a_screen_is_told_names_no_program_path_or_command() {
        for reason in [NOT_ANSWERING, CANNOT_HERE, NO_WHP, NO_CONFINEMENT, NO_HARDWARE, NOT_ALLOWED, NO_RUNTIME] {
            for raw in ["/", "\\", "`", "kvm", "libkrun", "krun", "pill-node", "pill-vm", ".dll", ".exe"] {
                assert!(!reason.contains(raw), "{reason} names {raw}");
            }
        }
    }
}
