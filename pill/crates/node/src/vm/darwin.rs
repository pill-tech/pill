//! Virtualization.framework, through `pill-vm-darwin` (`crates/node/vm/
//! darwin/`): one helper process per VM, spoken to in JSON framed by four
//! bytes of length on its standard input and output (`helper.rs`).
//!
//! Who is trusted with what: the VMM is not the helper. The framework runs each
//! VM in a process of Apple's own (`com.apple.Virtualization.VirtualMachine`, an
//! XPC service), whose Seatbelt profile, macOS's and not ours, denies by default
//! and lets it at files by an extension for each one it is handed: the kernel,
//! the initrd and the root disk, the overlay, the shares, a state saved or
//! restored. So a guest that breaks out of its devices has those, never
//! `<data>/vm/meta` nor the rest of the VM's folder. (Read on an Apple silicon
//! Mac; an Intel one has not been looked at.) The helper itself has the node
//! user's rights: it is given no more than the guest's vsock bytes, which it
//! passes on unread, and starts `pill-vm-net` in a sandbox of its own. It opens
//! the console log by its path, looked at before every boot
//! (`driver::nothing_swapped`), and the guest's words are all that go there.

use std::path::{Path, PathBuf};

use pill_proto::vm::VmDriverKind;
use serde_json::{Value, json};

use super::driver::{BootSpec, Locate, MicroVmDriver, Probe, Running, find_program, socket_fits};
use super::helper::{self, Asker, Probed};

pub const HELPER: &str = "pill-vm-darwin";

pub struct DarwinDriver {
    helper: Locate,
    /// pill-vm-net: without it, VMs have loopback only.
    net: Locate,
    asker: Asker,
}

impl Default for DarwinDriver {
    fn default() -> Self {
        Self::new()
    }
}

impl DarwinDriver {
    /// The node's: its helpers looked for again on each probe and boot, so
    /// one installed while the node runs is found without a restart.
    pub fn new() -> Self {
        Self { helper: Locate::search(|| find_program(HELPER, Some("PILL_VM_DARWIN"))), net: Locate::search(super::driver::find_net_program), asker: Asker::default() }
    }

    /// For tests: this helper (or none), never looked for on this machine.
    pub fn with(helper: Option<PathBuf>) -> Self {
        Self { helper: Locate::Fixed(helper), net: Locate::Fixed(None), asker: Asker::default() }
    }

    /// For tests: the helper wherever `helper` finds it, each time.
    pub fn searching(helper: Locate) -> Self {
        Self { helper, net: Locate::Fixed(None), asker: Asker::default() }
    }
}

/// Why this Mac cannot run one now, as a screen says it.
pub const NOT_ANSWERING: &str = "The virtualization runtime on this machine is not responding";
pub const CANNOT_HERE: &str = "This Mac cannot run an Isolated VM right now";

/// Whether this is an Intel Mac, whose Virtualization.framework boots an
/// x86_64 guest from a bzImage.
const INTEL_MAC: bool = cfg!(target_arch = "x86_64");

/// The kernel Virtualization.framework is handed for the image's `vmlinux`:
/// on Apple silicon `vmlinux` itself (arm64's uncompressed `Image`); on an
/// Intel Mac the image's `bzImage`, since VZ's Linux boot loader takes no ELF
/// `vmlinux`. An image without one is refused in plain words, never booted.
pub fn kernel_for(vmlinux: &Path, intel: bool) -> Result<PathBuf, String> {
    if !intel {
        return Ok(vmlinux.to_path_buf());
    }
    super::image::bzimage_beside(vmlinux)
}

#[async_trait::async_trait]
impl MicroVmDriver for DarwinDriver {
    fn kind(&self) -> VmDriverKind {
        VmDriverKind::VirtualizationFramework
    }

    async fn probe(&self) -> Probe {
        let kind = VmDriverKind::VirtualizationFramework;
        // An Intel Mac probes as Apple silicon does. An image without the
        // bzImage it boots is no image there (`image::find`), and `boot`
        // refuses one again (`kernel_for`).
        // A screen is told plain words; what went wrong goes to the log.
        let Some(program) = self.helper.path() else {
            tracing::info!("{HELPER} is not installed next to pill-node");
            return Probe::no(kind, super::linux::NO_RUNTIME);
        };
        match self.asker.probe(&program, false).await {
            Probed::Said(said) if said["available"] == true => Probe::yes(kind),
            Probed::Said(said) => {
                tracing::info!(reason = said["reason"].as_str().unwrap_or_default(), "Virtualization.framework is not available");
                Probe::no(kind, CANNOT_HERE)
            }
            Probed::Silent(why) => {
                tracing::info!(why, "{HELPER} did not answer");
                Probe::no(kind, NOT_ANSWERING)
            }
        }
    }

    fn net_program(&self) -> Option<PathBuf> {
        self.net.path()
    }

    fn net_program_missing(&self) -> bool {
        self.net.path().is_none()
    }

    fn can_save(&self) -> bool {
        // Saving a machine's state needs Apple silicon (and macOS 14, which
        // the helper checks; a failed save boots cold next time).
        cfg!(target_arch = "aarch64")
    }

    async fn boot(&self, spec: &BootSpec) -> anyhow::Result<Box<dyn Running>> {
        let program = self.helper.path().ok_or_else(|| anyhow::anyhow!("{HELPER} is not installed next to pill-node"))?;
        let socket = spec.guest_socket.clone();
        socket_fits(&socket)?;
        let params = vz_params(spec, &socket, INTEL_MAC, self.can_save()).map_err(anyhow::Error::msg)?;
        // Its helper changes nothing on the machine: there is nothing to sweep.
        helper::boot(&program, HELPER, &spec.instance, socket, spec.state.clone(), params, true, self.can_save(), false, &super::leftovers::Leftovers::new()).await
    }
}

/// What `pill-vm-darwin`'s `boot` is asked: [`boot_params`] with the kernel
/// this Mac boots (`kernel_for`), and the state to restore only where a Mac
/// saves (an Intel Mac boots cold).
pub fn vz_params(spec: &BootSpec, socket: &Path, intel: bool, can_save: bool) -> Result<Value, String> {
    let kernel = kernel_for(&spec.kernel, intel)?;
    let mut params = boot_params(spec, socket);
    params["kernel"] = json!(kernel);
    if spec.has_state() && can_save {
        params["restore_from"] = json!(helper::as_folder(&spec.state));
    }
    Ok(params)
}

/// What `boot` is asked, for either helper.
pub fn boot_params(spec: &BootSpec, socket: &std::path::Path) -> Value {
    let shares: Vec<Value> = spec.shares.iter().map(|s| json!({ "tag": s.tag, "path": s.path, "read_only": s.read_only })).collect();
    let mut params = json!({
        "kernel": spec.kernel,
        "rootfs": spec.rootfs,
        "overlay": spec.overlay,
        "cmdline": spec.cmdline,
        "cpus": spec.cpus,
        "memory_mb": spec.memory_mb,
        "shares": shares,
        "exec_socket": socket,
        "guest_port": pill_proto::vm::exec::GUEST_PORT,
        "console_log": spec.console_log,
    });
    if let Some(initrd) = &spec.initrd {
        params["initrd"] = json!(initrd);
    }
    if let Some(net) = &spec.network {
        params["network"] = json!({ "program": net.program, "mac": net.mac, "lan": net.lan, "tailnet": net.tailnet, "log": net.log });
        // Said only where they are not beside the log.
        for (name, socket) in [("socket", &net.socket), ("egress_socket", &net.egress_socket)] {
            if let Some(socket) = socket {
                params["network"][name] = json!(socket);
            }
        }
    }
    params
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vm::image::{self, BZIMAGE, INCOMPLETE, NO_BZIMAGE};

    fn scratch() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pill-vm-darwin-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn spec(kernel: PathBuf, at: &Path) -> BootSpec {
        BootSpec {
            id: "vm-1".into(),
            instance: at.join("instance"),
            pids: at.join("vm-1.pids"),
            guest_socket: at.join("guest.sock"),
            kernel,
            kernel_format: Some("elf".into()),
            initrd: None,
            rootfs: at.join("rootfs.img"),
            overlay: at.join("overlay.img"),
            cmdline: "console=hvc0".into(),
            cpus: 2,
            memory_mb: 1024,
            shares: Vec::new(),
            state: at.join("state"),
            console_log: at.join("console.log"),
            network: None,
        }
    }

    /// An image folder whose manifest names a bzImage, or not.
    fn image_dir(with_bzimage: bool) -> PathBuf {
        let dir = scratch();
        std::fs::write(dir.join("vmlinux"), b"\x7fELF").unwrap();
        let mut manifest = serde_json::json!({
            "version": "2026.12.1", "kernel_sha256": "00", "rootfs_sha256": "00",
            "arch": "x86_64", "kernel_format": "elf", "cmdline": "console=hvc0",
        });
        if with_bzimage {
            std::fs::write(dir.join(BZIMAGE), b"a bzImage").unwrap();
            manifest["bzimage_sha256"] = json!(image::sha256_of(&dir.join(BZIMAGE)).unwrap());
        }
        std::fs::write(dir.join("manifest.json"), manifest.to_string()).unwrap();
        dir
    }

    #[test]
    fn apple_silicon_boots_vmlinux_and_an_intel_mac_its_bzimage() {
        let dir = image_dir(true);
        let vmlinux = dir.join("vmlinux");
        assert_eq!(kernel_for(&vmlinux, false).unwrap(), vmlinux);
        assert_eq!(kernel_for(&vmlinux, true).unwrap(), dir.join(BZIMAGE));
        // What the helper is asked to boot: the kernel picked, the rest as
        // boot_params says (libkrun's own params keep vmlinux).
        let socket = dir.join("guest.sock");
        let spec = spec(vmlinux.clone(), &dir);
        let silicon = vz_params(&spec, &socket, false, true).unwrap();
        let intel = vz_params(&spec, &socket, true, false).unwrap();
        assert_eq!(silicon["kernel"], json!(vmlinux));
        assert_eq!(intel["kernel"], json!(dir.join(BZIMAGE)));
        assert_eq!(boot_params(&spec, &socket)["kernel"], json!(vmlinux));
        for params in [&silicon, &intel] {
            assert_eq!(params["cmdline"], "console=hvc0");
            assert_eq!(params["exec_socket"], json!(socket));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_saved_state_is_restored_only_where_a_mac_saves() {
        let dir = image_dir(true);
        let socket = dir.join("guest.sock");
        let spec = spec(dir.join("vmlinux"), &dir);
        // No state saved: nothing to restore anywhere.
        assert!(vz_params(&spec, &socket, false, true).unwrap().get("restore_from").is_none());
        // A state saved (the manager's mark): Apple silicon restores it, a
        // Mac that cannot save boots cold.
        std::fs::create_dir_all(&spec.state).unwrap();
        std::fs::write(spec.state.join(super::super::driver::SAVED), b"").unwrap();
        assert!(spec.has_state());
        assert_eq!(vz_params(&spec, &socket, false, true).unwrap()["restore_from"], json!(helper::as_folder(&spec.state)));
        assert!(vz_params(&spec, &socket, false, false).unwrap().get("restore_from").is_none());
        assert!(vz_params(&spec, &socket, true, false).unwrap().get("restore_from").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_intel_mac_refuses_an_image_without_a_bzimage_in_plain_words() {
        let dir = image_dir(false);
        let vmlinux = dir.join("vmlinux");
        // Never the ELF vmlinux handed to VZ's boot loader.
        assert_eq!(kernel_for(&vmlinux, true).unwrap_err(), NO_BZIMAGE);
        assert_eq!(vz_params(&spec(vmlinux.clone(), &dir), &dir.join("guest.sock"), true, false).unwrap_err(), NO_BZIMAGE);
        // Apple silicon does not care.
        assert_eq!(kernel_for(&vmlinux, false).unwrap(), vmlinux);
        // Named but gone: incomplete.
        let named = image_dir(true);
        std::fs::remove_file(named.join(BZIMAGE)).unwrap();
        assert_eq!(kernel_for(&named.join("vmlinux"), true).unwrap_err(), INCOMPLETE);
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&named);
    }

    #[test]
    fn a_network_program_that_is_not_installed_is_what_its_vms_lack() {
        let without = DarwinDriver::with(None);
        assert!(without.net_program().is_none() && without.net_program_missing());
        let with = DarwinDriver { net: Locate::Fixed(Some("/opt/pill/pill-vm-net".into())), ..without };
        assert!(with.net_program().is_some() && !with.net_program_missing());
    }

    #[test]
    fn only_apple_silicon_saves() {
        assert_eq!(DarwinDriver::with(None).can_save(), cfg!(target_arch = "aarch64"));
    }

    #[tokio::test]
    async fn an_intel_mac_probes_the_helper_like_apple_silicon() {
        // No helper installed: the answer is the missing runtime on every
        // Mac, not a refusal of Intel.
        let probe = DarwinDriver::with(None).probe().await;
        assert_eq!(probe.reason.as_deref(), Some(super::super::linux::NO_RUNTIME));
    }

    /// A helper installed while the node runs is found by the next probe,
    /// with no restart: the node's driver looks again each time.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_helper_installed_while_the_node_runs_is_found_by_the_next_probe() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch();
        let place = dir.clone();
        let driver = DarwinDriver::searching(Locate::search(move || Some(place.join(HELPER)).filter(|p| p.is_file())));
        assert_eq!(driver.probe().await.reason.as_deref(), Some(super::super::linux::NO_RUNTIME));
        let staged = dir.join("staged");
        std::fs::write(&staged, "#!/bin/sh\necho '{\"available\":true}'\n").unwrap();
        std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o755)).unwrap();
        // Another test's child forked while the script was open for writing
        // holds it until it execs ("text file busy"): wait it out.
        for _ in 0..200 {
            match std::process::Command::new(&staged).output() {
                Err(err) if err.raw_os_error() == Some(libc::ETXTBSY) => std::thread::sleep(std::time::Duration::from_millis(10)),
                _ => break,
            }
        }
        std::fs::rename(&staged, dir.join(HELPER)).unwrap();
        let after = driver.probe().await;
        assert!(after.available, "{:?}", after.reason);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
