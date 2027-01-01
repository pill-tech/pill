//! KVM, through cloud-hypervisor, with one virtiofsd per shared folder.
//!
//! Sleep is `vm.pause` and `vm.snapshot` into the VM's clean `state/`, then
//! the VMM stops; the manager marks the state saved only once that worked,
//! and a snapshot that failed leaves nothing behind. Waking is `--restore`,
//! `vm.resume`, and the guest agent answering within [`RESTORE_PROBE`]: a
//! restore that fails at any of those (a file server may refuse its part, and a
//! resumed guest can be wedged) kills that VMM, removes the state, starts the
//! file servers again and boots cold in the same call.
//!
//! What the guest knows of a shared folder's files is in its virtiofsd, so a VM
//! with one, as every one the manager boots has, is saved only where the snapshot
//! holds that too ([`keeps_folders`]). Elsewhere it ends as it sleeps and boots
//! cold, as on libkrun: restored without it, the guest would find each shared
//! folder and all it holds open there broken, and with Ubuntu 24.04's virtiofsd
//! 1.10 the VMM waits for an acknowledgement that never comes, until [`CALL_MOST`].
//! The folder stays the person's while the VM sleeps. virtiofsd opens each file
//! again by its path, and is told to hold it to being the very file it was
//! (`--migration-verify-handles`): with one in use in the guest (open, or the
//! folder a process is in) moved, replaced or removed, the restore is refused and
//! the VM boots cold. The guest keeps nothing of one no longer in use
//! (`--cache=never`), and finds it as it is now.
//! libkrun is `krun.rs`'s; never QEMU.
//!
//! Who is trusted with what: cloud-hypervisor does the guest's disk, console and
//! vsock I/O, so a guest that breaks out of it has its rights. It is held from
//! before it runs ([`sealed`]), by Landlock and a system call filter of the
//! node's, and by its own filter on top: it writes plain files in the VM's own
//! folder and nothing else, reads the guest image and the system's libraries, has
//! no network (`AF_UNIX` sockets alone), no capability and none of the node's
//! variables. So what the node keeps of its VMs (`<data>/vm/meta`), the node's data
//! and the person's files are out of its reach, the folders shared into the VM too:
//! those are virtiofsd's, which holds itself to its one folder in namespaces of its
//! own (it makes mounts, which Landlock would refuse it). Without Landlock there is
//! no VM here, as with libkrun: a fallback is never a way round the seal.
//!
//! The VM's folder is the VMM's to write, so nothing in it is believed or opened
//! through a link ([`reap_stale`]). It cannot put a link, a folder or a pipe there,
//! nor move `tmp` or `state` away; that is looked at all the same whenever a VMM has
//! run ([`super::driver::nothing_swapped`]), before a file server is given `tmp`.
//!
//! It makes no process but its own (threads alone), so once it is seen to end
//! nothing of it goes on writing there: what clears the folder then ends too. Which
//! process it is, and which the file servers' are, is kept out of its reach
//! ([`super::pids`]): whatever it does to its folder or to its own command line, the
//! next start of the node finds it.
//!
//! `--readonly` is virtiofsd's own look at what the guest asks, not a mount: a state
//! a VMM gives it to load has files opened as the state says, `O_TRUNC` too, and a
//! VMM may give one at any time. So what is shared to be read alone (the harnesses,
//! which every VM here runs, and a thread's skills) is files their owner may not
//! write either (`layer`, `harness_tools::hold_to_reading`), served without the
//! capability to pass that over ([`held_to_modes`]). A virtiofsd from before it had
//! the option is not used at all ([`HOLDS_TO_READING`]): the guest's own mount would
//! be all that holds the share to reading.
//!
//! What stays open: a socket named by a path can be connected to (Landlock does
//! not hold that before Linux 7.1). Where the node's user may use Docker's socket,
//! or has a systemd of its own, that is as good as the user's own rights: the VMM is
//! told of none of them, and their paths are easily guessed.
//!
//! Unix only, like the VMM it drives: elsewhere (Windows) this keeps only
//! the words a probe says and a [`reap_stale`] with nothing to reap.

use std::path::Path;
#[cfg(unix)]
use std::path::PathBuf;
#[cfg(unix)]
use std::process::Stdio;
#[cfg(unix)]
use std::sync::Mutex;

#[cfg(unix)]
use anyhow::Context as _;
#[cfg(unix)]
use pill_platform::sealed_root::{at, is_link_or_not_dir};
#[cfg(unix)]
use pill_proto::vm::VmDriverKind;
#[cfg(unix)]
use serde_json::json;
#[cfg(unix)]
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
#[cfg(unix)]
use tokio::net::UnixStream;
#[cfg(unix)]
use tokio::process::{Child, Command};

#[cfg(unix)]
use super::driver::{BootSpec, GuestStream, Locate, MicroVmDriver, Probe, Running, find_program, socket_fits};
#[cfg(unix)]
use super::pids::{self, Proc, Record};

/// Why a machine cannot run one, as a screen says it.
pub const NO_HARDWARE: &str = "This machine does not offer hardware virtualization";
pub const NOT_ALLOWED: &str = "pill is not allowed to use hardware virtualization on this machine yet";
pub const NO_SHARING: &str = "Folder sharing for VMs is not installed on this machine";
pub const NO_RUNTIME: &str = "Virtualization runtime is not installed on this machine";

/// The pidfiles a node from before [`super::pids`] kept a VM's processes in, in the VM's
/// own folder: read for a VM such a node left, and of which there is no [`Record`] yet.
/// What is there once there is one, its VMM put there.
///
/// A node killed outright leaves its VMM and file servers running, and the next start of
/// the node stops them (`reap_stale`) before the VM boots again, so two never
/// run against the same disk. No death signal is set on them: on Linux it
/// follows the thread that spawned the child, and the runtime retires its
/// threads while the node runs.
pub const VMM_PID: &str = "ch.pid";
pub const FSD_PID: &str = "virtiofsd.pid";

/// Takes away what is at `path` in a VM's folder, whatever the VMM left there: a
/// link goes itself, a folder with all in it. Nothing there is fine.
#[cfg(unix)]
fn clear(path: &Path) {
    if let Err(err) = pill_platform::sealed_root::at::remove_tree(path) {
        tracing::warn!(path = %path.display(), error = %err, "what an earlier run of a VM left could not be removed");
    }
}

/// Has the pidfile `name` in `dir`, a VM's folder, name `pids`: whole, or as it was. Made new
/// each time: a VMM may be running by now, and what it put there is neither written through
/// nor waited on.
#[cfg(unix)]
fn write_pids(dir: &at::Dir, name: &str, pids: &[u32]) -> std::io::Result<()> {
    use std::io::Write;
    let text: String = pids.iter().map(|p| format!("{p}\n")).collect();
    let part = format!(".{name}-{}", uuid::Uuid::new_v4().simple());
    let written = at::open_file(dir, part.as_ref(), at::OpenFile::create_new(0o600)).and_then(|mut file| file.write_all(text.as_bytes())).and_then(|()| {
        if at::stat(dir, name.as_ref()).is_ok_and(|there| there.kind == at::Kind::Dir) {
            at::remove_tree_in(dir, name.as_ref())?;
        }
        at::rename(dir, part.as_ref(), name.as_ref())
    });
    if written.is_err() {
        let _ = at::remove_tree_in(dir, part.as_ref());
    }
    written
}

/// The most of a pidfile that is read: far more than a VM has processes.
#[cfg(unix)]
const PIDS_MOST: u64 = 4096;

/// The folder `instance` of a VM, held open: `None` where there is none, or what is there is
/// a link or no folder. Its modes are the VMM's to change: its owner is let in again first,
/// one that opens too, for with some no name in it is found, or none can be taken away.
#[cfg(unix)]
fn held(instance: &Path) -> std::io::Result<Option<at::Dir>> {
    let (Some(all), Some(name)) = (instance.parent(), instance.file_name()) else {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "no folder of a VM's"));
    };
    match at::open_path(all).and_then(|all| held_in(&all, name)) {
        Ok(dir) => Ok(Some(dir)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound || is_link_or_not_dir(&err) => Ok(None),
        Err(err) => Err(err),
    }
}

/// The folder `name` in `dir`, held open, and its owner let in again: [`held`].
#[cfg(unix)]
fn held_in(dir: &at::Dir, name: &std::ffi::OsStr) -> std::io::Result<at::Dir> {
    let held = let_in(dir, name, at::Kind::Dir, 0o700, || at::open_dir(dir, name))?;
    if at::fstat(&held)?.mode & 0o700 != 0o700 {
        // Where it cannot be, what is asked of the folder next says why.
        let _ = at::chmod(&held, 0o700);
    }
    Ok(held)
}

/// Lets its owner in again to the folder `instance` of a VM that has stopped, and to the
/// scratch folder in it, for what is there to be taken out: the modes of both are the VMM's
/// to change. What is a link, or no folder, stays as it is; and where either cannot be let
/// in to, whoever looks there next says why.
#[cfg(unix)]
pub fn let_in_to_scratch(instance: &Path) {
    if let Ok(Some(dir)) = held(instance) {
        let _ = held_in(&dir, "tmp".as_ref());
    }
}

/// Nothing to do: no modes keep an owner out here.
#[cfg(not(unix))]
pub fn let_in_to_scratch(_instance: &Path) {}

/// What `open` gives of `name` in `dir`; where its modes refuse its owner, and it is a
/// `kind`, once they are `mode`. The modes of anything else are left alone.
#[cfg(unix)]
fn let_in<T>(dir: &at::Dir, name: &std::ffi::OsStr, kind: at::Kind, mode: u32, open: impl Fn() -> std::io::Result<T>) -> std::io::Result<T> {
    match open() {
        Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied && at::stat(dir, name).is_ok_and(|there| there.kind == kind) => at::chmod_in(dir, name, mode).and_then(|()| open()),
        opened => opened,
    }
}

/// What the pidfile `name` in `dir`, a VM's folder, says: `None` where there is none. The
/// VMM may write its folder, so the file is not followed if it is a link, not waited on if
/// it is a pipe, not read past [`PIDS_MOST`], and names nothing if it is anything but a
/// plain file. An error where it is one and could not be read: what it names may run.
#[cfg(unix)]
fn read_pids(dir: &at::Dir, name: &str) -> std::io::Result<Option<Vec<u32>>> {
    use std::io::Read;
    let file = match let_in(dir, name.as_ref(), at::Kind::File, 0o600, || at::open_file(dir, name.as_ref(), at::OpenFile::read().nonblocking())) {
        Ok(file) => (at::fstat(&file)?.kind == at::Kind::File).then_some(file),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        // (A socket does not open, nor what its modes keep its owner out of.)
        Err(_) if at::stat(dir, name.as_ref()).is_ok_and(|there| there.kind != at::Kind::File) => None,
        Err(err) => return Err(err),
    };
    let Some(file) = file else {
        tracing::warn!(name, "what is in the place of a VM's pidfile is no plain file: it names no process");
        return Ok(Some(Vec::new()));
    };
    let mut said = Vec::new();
    file.take(PIDS_MOST).read_to_end(&mut said)?;
    Ok(Some(String::from_utf8_lossy(&said).split_whitespace().filter_map(|pid| pid.parse().ok()).filter(|pid| *pid > 1 && libc::pid_t::try_from(*pid).is_ok()).collect()))
}

/// Whether process `pid` is one of this VM's: its command line names the
/// VM's folder. A pid the system has given to something else is left alone.
#[cfg(unix)]
fn ours(pid: u32, instance: &Path) -> bool {
    command_line(pid).is_some_and(|line| String::from_utf8_lossy(&line).replace('\0', " ").contains(&*instance.to_string_lossy()))
}

/// Process `pid`'s command line; none where it has none any more. The process's own
/// is read through its first thread, and is empty once that one has ended, however
/// many others run on: it is every thread's, so any other's says it.
#[cfg(unix)]
fn command_line(pid: u32) -> Option<Vec<u8>> {
    let said = |at: &Path| std::fs::read(at.join("cmdline")).ok().filter(|line| !line.is_empty());
    let process = PathBuf::from(format!("/proc/{pid}"));
    said(&process).or_else(|| std::fs::read_dir(process.join("task")).ok()?.flatten().find_map(|thread| said(&thread.path())))
}

/// Whether process `pid` is one of this VM's and may still write its disk. One
/// that was killed gives up its command line before its files, so one that is
/// ending counts as well, whosever it is: soon it is gone.
#[cfg(unix)]
fn still_there(pid: u32, instance: &Path) -> bool {
    ours(pid, instance) || std::fs::read(format!("/proc/{pid}/stat")).is_ok_and(|stat| ending(&String::from_utf8_lossy(&stat)))
}

/// Whether `stat`, a process's `/proc/<pid>/stat`, is of one that is ending and has
/// not ended: a thread of it is still in the kernel, its files open. One that has
/// ended, and that nobody has waited for yet, is a zombie of one thread.
#[cfg(unix)]
fn ending(stat: &str) -> bool {
    /// `PF_EXITING` (linux/sched.h).
    const EXITING: u64 = 0x4;
    // Its name, in brackets, may hold anything.
    let Some((_, after)) = stat.rsplit_once(") ") else { return false };
    let words: Vec<&str> = after.split_whitespace().collect();
    let number = |n: usize| words.get(n).and_then(|word| word.parse::<u64>().ok()).unwrap_or(0);
    let (state, flags, threads) = (words.first().copied().unwrap_or("X"), number(6), number(17));
    flags & EXITING != 0 && (threads > 1 || !matches!(state, "Z" | "X"))
}

/// What [`reap_stale`] did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Reaped {
    /// How many of those named it killed (what each had started goes with it).
    pub killed: usize,
    /// How many were there still after it waited, killed or already ending: each may yet
    /// write, and is kept named. What could not be read counts as one too, and is kept: what
    /// it names may still run.
    pub left: usize,
}

/// Kills what an earlier run of the node left running for VM `id`, and forgets it.
/// Before the VM boots or restores again: never two VMMs on one disk.
#[cfg(not(unix))]
pub fn reap_stale(_data: &Path, _id: &str) -> Option<Reaped> {
    // No VMM was ever started here: nothing an earlier run left.
    Some(Reaped::default())
}

/// How long one that was killed is waited for, as the node starts.
#[cfg(unix)]
const REAP_STALE: std::time::Duration = std::time::Duration::from_secs(2);

/// How long [`LinuxDriver`] waits, as a VM boots, for what the last boot left and it
/// kills: a boot that failed or was given up part way.
#[cfg(unix)]
const LAST_RUN: std::time::Duration = std::time::Duration::from_secs(1);

/// Kills what an earlier run of the node left running for VM `id`, and forgets it.
/// Before the VM boots or restores again: never two VMMs on one disk. So one still
/// there after [`REAP_STALE`], killed or already ending, is kept named: [`LinuxDriver`]
/// starts nothing beside it. (Those are that driver's: libkrun's helper is not kept, and
/// holds the VM's disk by a lock.) It may wait.
///
/// `None` where there is no such folder, nor any word of its processes: that says nothing of
/// what runs where the disk it is on may be away.
#[cfg(unix)]
pub fn reap_stale(data: &Path, id: &str) -> Option<Reaped> {
    reap(&super::image::instances_dir(data).join(id), &super::image::pids_path(data, id), REAP_STALE)
}

/// [`reap_stale`] for the VM in `instance` whose processes are kept at `kept`, each
/// waited for `within` at most.
#[cfg(unix)]
fn reap(instance: &Path, kept: &Path, within: std::time::Duration) -> Option<Reaped> {
    // First, and whatever says which its processes are: its owner is let into the folder
    // again, where what is done of the VM next is.
    let dir = held(instance);
    match Record::read(kept) {
        Ok(Some(mut record)) => {
            let (killed, left) = record.reap(within);
            told_of(instance, killed, &left);
            Some(Reaped { killed, left: left.len() })
        }
        Ok(None) => match dir {
            Ok(dir) => Some(reap_named_in(&dir?, instance, within)),
            Err(err) => {
                tracing::warn!(vm = %instance.display(), error = %err, "a VM's folder could not be looked in: a process an earlier run left may still run");
                Some(Reaped { killed: 0, left: 1 })
            }
        },
        // Which they are is not known now, and may be later: as one that is there.
        Err(err) => {
            tracing::warn!(at = %kept.display(), error = %err, "which processes a VM has could not be read: it is taken to have one");
            Some(Reaped { killed: 0, left: 1 })
        }
    }
}

#[cfg(unix)]
fn told_of(instance: &Path, killed: usize, left: &[Proc]) {
    if killed > 0 {
        tracing::warn!(killed, vm = %instance.display(), "VM processes an earlier run left were stopped");
    }
    if !left.is_empty() {
        tracing::warn!(pids = ?left.iter().map(|of| of.pid()).collect::<Vec<_>>(), vm = %instance.display(), "a VM process an earlier run left has not ended yet: it is kept named, and no cloud-hypervisor is started beside it");
    }
}

/// [`reap`] of a VM that a node from before [`Record`] left: those its pidfiles in
/// `instance` name. All is asked of that folder held open, `dir`, wherever the disk it is
/// on goes meanwhile.
#[cfg(unix)]
fn reap_named_in(dir: &at::Dir, instance: &Path, within: std::time::Duration) -> Reaped {
    let mut reaped = Reaped::default();
    for name in [VMM_PID, FSD_PID] {
        let pids = match read_pids(dir, name) {
            Ok(Some(pids)) => pids,
            Ok(None) => continue,
            Err(err) => {
                tracing::warn!(vm = %instance.display(), name, error = %err, "a VM's pidfile could not be read: it is kept, for a process it names may still run");
                reaped.left += 1;
                continue;
            }
        };
        // Which process has the number is read before whose it is: it is that one that is
        // killed, or none. Each is killed first, then waited for together.
        let there: Vec<Proc> = pids.into_iter().filter_map(|pid| Proc::of(pid).filter(|_| still_there(pid, instance))).collect();
        let its: Vec<Proc> = there.iter().copied().filter(|of| ours(of.pid(), instance)).collect();
        let children = pids::stop(&its);
        let name_all = |procs: &[Proc]| {
            if let Err(err) = write_pids(dir, name, &procs.iter().map(|of| of.pid()).collect::<Vec<_>>()) {
                tracing::warn!(vm = %instance.display(), name, error = %err, "what a VM's processes started could not be kept");
            }
        };
        // Before any is killed, as in a [`Record`]: a child whose parent has ended is no longer
        // found by it, and a node that ends here is to find it named when it starts next.
        if !children.is_empty() {
            name_all(&[there.as_slice(), &children].concat());
        }
        its.iter().chain(&children).for_each(|of| of.kill());
        let left = pids::wait([there.as_slice(), &children].concat(), within);
        told_of(instance, its.len(), &left);
        reaped.killed += its.len();
        reaped.left += left.len();
        if left.is_empty() {
            if let Err(err) = at::remove_tree_in(dir, name.as_ref()) {
                tracing::warn!(vm = %instance.display(), name, error = %err, "a VM's pidfile could not be removed");
            }
        } else if !children.is_empty() {
            name_all(&left);
        }
    }
    reaped
}

#[cfg(unix)]
pub struct LinuxDriver {
    kvm: PathBuf,
    vmm: Locate,
    virtiofsd: Locate,
    /// How long a restored guest has to answer before the VM is taken for
    /// wedged and booted cold instead.
    restore_probe: std::time::Duration,
    /// How long each program has to say its version.
    version_within: std::time::Duration,
}

#[cfg(unix)]
impl Default for LinuxDriver {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(unix)]
fn virtiofsd() -> Option<PathBuf> {
    find_program("virtiofsd", Some("PILL_VIRTIOFSD")).or_else(|| ["/usr/libexec/virtiofsd", "/usr/lib/virtiofsd", "/usr/lib/qemu/virtiofsd"].iter().map(PathBuf::from).find(|p| p.is_file()))
}

/// How long a guest restored from its saved state has to answer: a restore
/// is only as good as an agent that answers after it.
pub const RESTORE_PROBE: std::time::Duration = std::time::Duration::from_secs(5);

/// How long a program has to say its version: far longer than one takes on a
/// machine that is not starved.
#[cfg(unix)]
const VERSION_WITHIN: std::time::Duration = std::time::Duration::from_secs(10);

#[cfg(unix)]
impl LinuxDriver {
    /// The node's: cloud-hypervisor and virtiofsd looked for again on each
    /// probe and boot, so one installed while the node runs is found
    /// without a restart.
    pub fn new() -> Self {
        Self::searching(PathBuf::from("/dev/kvm"), Locate::search(|| find_program("cloud-hypervisor", Some("PILL_CLOUD_HYPERVISOR"))), Locate::search(virtiofsd))
    }

    /// For tests: a machine with what is given, and nothing else.
    pub fn with(kvm: PathBuf, vmm: Option<PathBuf>, virtiofsd: Option<PathBuf>) -> Self {
        Self::searching(kvm, Locate::Fixed(vmm), Locate::Fixed(virtiofsd))
    }

    /// A machine whose VMM and file server are wherever `vmm` and
    /// `virtiofsd` find them, each time they are asked.
    pub fn searching(kvm: PathBuf, vmm: Locate, virtiofsd: Locate) -> Self {
        Self { kvm, vmm, virtiofsd, restore_probe: RESTORE_PROBE, version_within: VERSION_WITHIN }
    }

    /// For tests: how long a restored guest has to answer.
    pub fn with_restore_probe(mut self, within: std::time::Duration) -> Self {
        self.restore_probe = within;
        self
    }

    /// For tests: how long a program has to say its version.
    #[cfg(all(test, target_os = "linux"))]
    fn with_version_within(mut self, within: std::time::Duration) -> Self {
        self.version_within = within;
        self
    }
}

/// Whether this process may read and write `path`.
#[cfg(unix)]
fn read_write(path: &Path) -> Result<(), String> {
    use std::os::unix::ffi::OsStrExt;
    let Ok(c) = std::ffi::CString::new(path.as_os_str().as_bytes()) else { return Err("a bad path".into()) };
    // SAFETY: a plain access(2) on a NUL-terminated path.
    if unsafe { libc::access(c.as_ptr(), libc::R_OK | libc::W_OK) } == 0 {
        return Ok(());
    }
    Err(std::io::Error::last_os_error().to_string())
}

/// [`read_write`] for what is started by [`sealed`]. A node run as root may open
/// any device; its VMM, with no capability, opens what the device's modes let it.
/// (One that does not open for another reason is not refused: that is not of rights.)
#[cfg(target_os = "linux")]
fn read_write_sealed(path: &Path) -> Result<(), String> {
    // SAFETY: takes nothing and cannot fail.
    if unsafe { libc::geteuid() } != 0 {
        return read_write(path);
    }
    match pill_platform::confinement::linux::read_write_held(path) {
        Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => Err(format!("{err} (cloud-hypervisor has none of root's rights over another user's files; and no command in a VM may write to a folder of root's, so run pill as a user of its own)")),
        _ => Ok(()),
    }
}

/// Elsewhere none is started.
#[cfg(all(unix, not(target_os = "linux")))]
fn read_write_sealed(path: &Path) -> Result<(), String> {
    read_write(path)
}

/// Why this process, and a helper with its rights (`pill-vm-krun`), cannot use
/// the KVM device at `kvm`, as a screen says it, if it cannot. What to do about
/// it goes to the node's log.
#[cfg(unix)]
pub fn kvm_refused(kvm: &Path) -> Option<&'static str> {
    kvm_refused_by(kvm, read_write)
}

#[cfg(unix)]
fn kvm_refused_by(kvm: &Path, may: fn(&Path) -> Result<(), String>) -> Option<&'static str> {
    if !kvm.exists() {
        tracing::info!(kvm = %kvm.display(), "no KVM device: a VM inside a VM needs nested virtualisation");
        return Some(NO_HARDWARE);
    }
    if let Err(why) = may(kvm) {
        tracing::info!(kvm = %kvm.display(), why, "this user cannot use the KVM device: add it to the kvm group (`sudo usermod -aG kvm <user>`, then sign in again) or grant it with a udev rule");
        return Some(NOT_ALLOWED);
    }
    None
}

/// The folders programs are looked for in by what is started here: a wrapper
/// cloud-hypervisor is installed as, and the programs virtiofsd maps its user by
/// (`newuidmap`; set-user-ID ones on NixOS are in the first). None is the person's.
#[cfg(unix)]
const PROGRAMS: &str = "/run/wrappers/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin:/run/current-system/sw/bin";

/// `program` with none of the node's variables: its tokens and keys, and where its
/// user's agents and buses listen, are no VMM's or file server's to know.
#[cfg(unix)]
fn told_nothing(program: &Path) -> Command {
    let mut command = Command::new(program);
    command.env_clear().env("PATH", PROGRAMS);
    command
}

/// Where cloud-hypervisor, and a wrapper it may be installed as, is run from
/// with its libraries. Never `/etc` or `/opt` whole, nor any home.
#[cfg(target_os = "linux")]
const VMM_RUNS: [&str; 9] = ["/usr", "/bin", "/sbin", "/lib", "/lib32", "/lib64", "/libx32", "/nix/store", "/run/current-system"];
/// What it reads and never runs: where its libraries are, and what it lays the
/// guest's processors out by.
#[cfg(target_os = "linux")]
const VMM_READS: [&str; 7] = ["/etc/ld.so.cache", "/etc/ld.so.preload", "/proc/cpuinfo", "/proc/meminfo", "/sys/devices/system/cpu", "/sys/module/kvm_intel/parameters", "/sys/module/kvm_amd/parameters"];

/// What starts cloud-hypervisor held to the VM `spec` is of, its own system call
/// filter on: its folder written, its image read, the KVM device used, and
/// nothing else of the machine's (the module's own words say what that leaves).
/// An error where this machine cannot hold it, and then it is not run.
///
/// It has no capability, root's included: under a node run as root, the device,
/// the image and the folder are root's own or open to it by their modes. A udev
/// rule that gives `/dev/kvm` to one other user leaves it closed to root's VMM,
/// and the probe says so.
///
/// Nor does it start another process. A wrapper it is installed as may set
/// variables and `exec` it; one that runs a program first does not work.
#[cfg(target_os = "linux")]
fn sealed(vmm: &Path, kvm: &Path, spec: &BootSpec) -> anyhow::Result<Command> {
    use pill_platform::confinement::linux::{Access, Grant, abi, enter_held, held_vmm};
    let grant = |path: &Path, access: Access| Grant { path: path.to_owned(), dir: path.is_dir(), access };
    let mut grants: Vec<Grant> = VMM_RUNS.iter().map(|path| grant(Path::new(path), Access::ReadRun)).collect();
    grants.extend(VMM_READS.iter().map(|path| grant(Path::new(path), Access::Read)));
    grants.push(grant(vmm, Access::ReadRun));
    grants.push(grant(kvm, Access::All));
    grants.extend([Some(&spec.kernel), spec.initrd.as_ref(), Some(&spec.rootfs)].into_iter().flatten().map(|path| grant(path, Access::Read)));
    grants.push(grant(&spec.instance, Access::Write));
    // Nothing ran: a state saved is kept.
    let held = held_vmm(&grants, abi()).map_err(super::driver::NothingRan)?;
    let mut command = told_nothing(vmm);
    command.arg("--seccomp").arg("true");
    // SAFETY: the closure runs in the child between fork and exec, and makes only
    // system calls on data made before the fork: no allocation, no lock.
    unsafe {
        command.pre_exec(move || enter_held(&held));
    }
    Ok(command)
}

/// Elsewhere there is no KVM and nothing to hold it with: never run.
#[cfg(all(unix, not(target_os = "linux")))]
fn sealed(_vmm: &Path, _kvm: &Path, _spec: &BootSpec) -> anyhow::Result<Command> {
    Err(super::driver::NothingRan("cloud-hypervisor is run on Linux alone".into()).into())
}

#[cfg(unix)]
#[async_trait::async_trait]
impl MicroVmDriver for LinuxDriver {
    fn kind(&self) -> VmDriverKind {
        VmDriverKind::CloudHypervisor
    }

    async fn probe(&self) -> Probe {
        let kind = VmDriverKind::CloudHypervisor;
        // What is shown is plain words; what to fix, for whoever runs the
        // machine, goes to the node's log.
        if let Some(why) = kvm_refused_by(&self.kvm, read_write_sealed) {
            return Probe::no(kind, why);
        }
        // libkrun says no for the same reason, and this is what is asked next.
        #[cfg(target_os = "linux")]
        if pill_platform::confinement::linux::abi() < 1 {
            tracing::info!("this kernel has no Landlock (Linux 5.13 or later, with landlock among its security modules): cloud-hypervisor is never run unconfined");
            return Probe::no(kind, super::krun::NO_CONFINEMENT);
        }
        match (self.vmm.path(), self.virtiofsd.path()) {
            (Some(_), Some(fsd)) => {
                // One that fails, or is too slow to say its version, is not taken for one
                // that will not do: that may be over by the time a VM is started.
                let said = version(told_nothing(&fsd), self.version_within, false, fsd_version_in).await;
                if let Some(why) = said.ok().and_then(|said| cannot_hold(&said)) {
                    tracing::info!(virtiofsd = %fsd.display(), "{why}");
                    return Probe::no(kind, NO_SHARING);
                }
                Probe::yes(kind)
            }
            (Some(_), None) => {
                tracing::info!("virtiofsd is not installed: it shares the thread's folder into the VM");
                Probe::no(kind, NO_SHARING)
            }
            (None, _) => {
                tracing::info!("cloud-hypervisor is not installed");
                Probe::no(kind, NO_RUNTIME)
            }
        }
    }

    /// One with a shared folder may yet say no itself ([`Running::can_save`]).
    fn can_save(&self) -> bool {
        true
    }

    async fn boot(&self, spec: &BootSpec) -> anyhow::Result<Box<dyn Running>> {
        // Either may be gone for a moment, as its package is upgraded: nothing ran,
        // so a state saved is kept.
        let not_there = |program: &str| super::driver::NothingRan(format!("{program} is not installed"));
        let vmm = self.vmm.path().ok_or_else(|| not_there("cloud-hypervisor"))?;
        let fsd = self.virtiofsd.path().ok_or_else(|| not_there("virtiofsd"))?;
        // One killed that did not end in time is kept named, a file server too: until it
        // has, none is started beside it. Nothing ran: a state saved is kept. (Aside, and
        // not given to another thread: what is kept is this boot's alone to write.)
        match super::driver::aside(|| reap(&spec.instance, &spec.pids, LAST_RUN)) {
            Some(Reaped { left: 0, .. }) => {}
            Some(_) => return Err(super::driver::NothingRan("a process of the VM's last run was killed and has not ended yet, or whether one has cannot be told: none is started beside it".into()).into()),
            None => return Err(super::driver::NothingRan("the VM's folder is not there".into()).into()),
        }
        // From here on it is kept out of the VMM's reach which its processes are, and
        // what its own folder says of them is nobody's word.
        let record = Record::begin(&spec.pids).map_err(|err| super::driver::NothingRan(format!("which processes are the VM's could not be kept: {err}")))?;
        for name in [VMM_PID, FSD_PID] {
            clear(&spec.instance.join(name));
        }
        let api = spec.instance.join("api.sock");
        let vsock = spec.instance.join("vsock.sock");
        for path in [&api, &vsock] {
            socket_fits(path)?;
            clear(path);
        }
        let folders = !spec.shares.is_empty();
        // One saved by a node that did not look at what its file servers kept is
        // never tried (the module says why).
        let kept = spec.has_state() && (!folders || spec.state.join(FOLDERS).exists());
        let version_now = version(sealed(&vmm, &self.kvm, spec)?, self.version_within, kept, version_in).await?.known();
        let fsd_now = if folders { version(told_nothing(&fsd), self.version_within, kept, fsd_version_in).await? } else { Said::Nothing };
        // Another may be installed since the probe: said at once, not once its socket
        // is given up on.
        if spec.shares.iter().any(|share| share.read_only)
            && let Some(why) = cannot_hold(&fsd_now)
        {
            return Err(super::driver::NothingRan(why).into());
        }
        let can_save = !folders || keeps_folders(version_now, fsd_now.known());
        // Decided once: whatever becomes of the state's files, no other is restored.
        let restores = kept && can_save;
        if !restores {
            let had_state = spec.has_state();
            if had_state {
                // Saved with programs there no longer are.
                tracing::info!(vm = %spec.id, "a VM's saved state does not hold what it knew of its shared folders: it boots cold");
            }
            // The mark first, whether or not one is seen (it is not in a folder that lets
            // nobody look): one left would have the state restored by a later wake, over a
            // disk that has moved on.
            super::driver::unmark(&spec.state).map_err(|err| super::driver::NothingRan(format!("the VM's saved state is of no use to it now, and could not be taken away ({err}): it is not booted")))?;
            if had_state {
                super::driver::clear_state(&spec.state);
            } else {
                // What a save cut short left is no state: never restored from.
                super::driver::discard_partial_state(&spec.state);
            }
        }
        // Given up on the way, by an error or by whoever waited for it, a boot leaves no
        // file server, nor what one started.
        let mut servers = Servers { daemons: Vec::new(), record, killed: false };
        let up: anyhow::Result<(Child, bool)> = async {
            let mut fs_args = match servers.start(&fsd, spec, can_save).await {
                // No VMM ran: the state is as good as it was.
                Err(err) if restores => return Err(super::driver::NothingRan(format!("{err:#}")).into()),
                started => started?,
            };
            if restores {
                // One that never ran leaves the state as good as it was, kept
                // (`NothingRan`) for the next wake; one that would not end is not
                // booted beside. Either is this boot's error.
                match restore(sealed(&vmm, &self.kvm, spec)?, spec, &api, &vsock, self.restore_probe, &mut servers.record).await? {
                    Tried::Up(child) => return Ok((child, true)),
                    Tried::Ended(err) => {
                        // The VMM that tried is gone (`restore` killed it); what
                        // it left goes with it: its sockets, the state it could
                        // not use, and the file servers it was connected to (a
                        // virtiofsd serves one VMM), which start again fresh.
                        tracing::warn!(vm = %spec.id, error = %format!("{err:#}"), "the VM's saved state did not restore, or its guest did not answer after it: it boots cold");
                        if !servers.stop().await {
                            return Err(err.context("a file server of the VM's did not end when it was killed: none is started beside it"));
                        }
                        // It could write the VM's folder, which is as untrusted now as
                        // before any boot: looked at again before anything there is
                        // used, a file server given `tmp` above all.
                        super::driver::nothing_swapped(&spec.id, &spec.instance)?;
                        for path in [&api, &vsock] {
                            clear(path);
                        }
                        // Never booted cold with the state's mark there: it would be restored
                        // yet, over a disk that has moved on.
                        super::driver::unmark(&spec.state).map_err(|err| anyhow::Error::new(err).context("the VM's saved state did not restore, and could not be taken away: it is not booted"))?;
                        super::driver::clear_state(&spec.state);
                        fs_args = servers.start(&fsd, spec, can_save).await?;
                    }
                }
            }
            let raw = if takes_image_type(version_now) { ",image_type=raw" } else { "" };
            let mut cmd = sealed(&vmm, &self.kvm, spec)?;
            cmd.arg("--api-socket").arg(format!("path={}", api.display()));
            cmd.arg("--kernel").arg(&spec.kernel);
            if let Some(initrd) = &spec.initrd {
                cmd.arg("--initramfs").arg(initrd);
            }
            cmd.arg("--cmdline").arg(&spec.cmdline);
            cmd.arg("--cpus").arg(format!("boot={}", spec.cpus));
            cmd.arg("--memory").arg(format!("size={}M,shared=on", spec.memory_mb));
            cmd.arg("--balloon").arg("size=0,free_page_reporting=on");
            cmd.arg("--disk").arg(format!("path={},readonly=on{raw}", spec.rootfs.display())).arg(format!("path={}{raw}", spec.overlay.display()));
            if !fs_args.is_empty() {
                cmd.arg("--fs").args(&fs_args);
            }
            cmd.arg("--vsock").arg(format!("cid=3,socket={}", vsock.display()));
            cmd.arg("--console").arg(format!("file={}", spec.console_log.display())).arg("--serial").arg("off");
            let mut child = cmd.stdin(Stdio::null()).stdout(vmm_log(spec)?).stderr(vmm_log(spec)?).kill_on_drop(true).spawn()?;
            let answers = async {
                // One that is not kept is not left to run: nothing would find it.
                servers.record.vmm(&child).context("which process the VM's VMM is could not be kept")?;
                wait_for_vmm(&api, &mut child).await?;
                // Up once its agent answers: the probe, nothing forked.
                super::driver::await_guest(|| connect_once(vsock.clone()), super::helper::GUEST_START).await?;
                super::driver::aside(|| servers.record.with_children()).context("which processes the VM's file servers are could not be kept")
            }
            .await;
            if let Err(err) = answers {
                // One that does not end is kept: the next boot looks for it.
                crate::tasks::kill_within(&mut child, crate::tasks::REAP).await;
                return Err(err);
            }
            Ok((child, false))
        }
        .await;
        match up {
            Ok((child, restored)) => Ok(Box::new(LinuxVm { child: Mutex::new(Some(child)), servers: tokio::sync::Mutex::new(servers), api, vsock, state: spec.state.clone(), memory_mb: spec.memory_mb, restored, folders, can_save })),
            Err(err) => {
                // One that does not end is kept: the next boot looks for it.
                servers.stop().await;
                Err(err)
            }
        }
    }
}

/// The first cloud-hypervisor whose `--disk` takes `image_type`: one before it
/// refuses the word, and from 54 on it refuses a disk without it.
#[cfg(unix)]
const IMAGE_TYPE_SINCE: (u32, u32) = (50, 1);

/// Whether the disks of a cloud-hypervisor of `version` are said to be raw, as they
/// all are. Where they are not, it takes a disk for what its first bytes say, and
/// the guest writes its overlay's: a QCOW2 header there names files of the
/// machine's for it to read (CVE-2026-27211), which is then the seal's alone to
/// refuse. So one whose version is not known is taken for a new one.
#[cfg(unix)]
fn takes_image_type(version: Option<(u32, u32)>) -> bool {
    version.is_none_or(|version| version >= IMAGE_TYPE_SINCE)
}

/// In a VM's `state/`: that it was saved with what its file servers knew of the
/// shared folders, each file to be held to being the one it was.
#[cfg(unix)]
const FOLDERS: &str = "folders";

/// Whether a VM with shared folders comes back with them as they were: from
/// cloud-hypervisor 52 on, whose snapshot holds what a file server says it knows,
/// and with virtiofsd 1.14, which says it and answers a restoring
/// cloud-hypervisor before 54 (`vhost` 0.14 and later do). Not of one whose
/// version is not known.
#[cfg(unix)]
fn keeps_folders(vmm: Option<(u32, u32)>, fsd: Option<(u32, u32)>) -> bool {
    vmm.is_some_and(|version| version >= KEEPS_FOLDERS.0) && fsd.is_some_and(|version| version >= KEEPS_FOLDERS.1)
}

/// The first cloud-hypervisor and virtiofsd that do.
const KEEPS_FOLDERS: ((u32, u32), (u32, u32)) = ((52, 0), (1, 14));

/// The first virtiofsd that holds a share to reading itself (`--readonly`): one
/// before it ends at the word.
#[cfg(unix)]
const HOLDS_TO_READING: (u32, u32) = (1, 13);

/// Why a virtiofsd that said this of its version shares nothing into a VM, if it does
/// not, for whoever runs the machine. One that says it as none that will do does is
/// another program of that name (QEMU's own, in C, takes none of the arguments one is
/// given here); one that said nothing is not known to be either.
#[cfg(unix)]
fn cannot_hold(said: &Said) -> Option<String> {
    let (first, first_minor) = HOLDS_TO_READING;
    let takes = format!("hold a shared folder to being read alone, which takes virtiofsd {first}.{first_minor}.0 or later");
    match said {
        Said::Version(version) if *version < HOLDS_TO_READING => Some(format!("virtiofsd {}.{} is too old: it cannot {takes}", version.0, version.1)),
        Said::Other(line) => Some(format!("the virtiofsd here says its version as {line:?}, as none does that can {takes}")),
        Said::Version(_) | Said::Nothing => None,
    }
}

/// What it takes for a VM with shared folders to be saved, for whoever runs a
/// machine that has less.
pub fn saves_with() -> String {
    let ((ch, ch_minor), (fsd, fsd_minor)) = KEEPS_FOLDERS;
    format!("cloud-hypervisor {ch}.{ch_minor} and virtiofsd {fsd}.{fsd_minor}, or later")
}

/// What a program asked for its version said.
#[cfg(unix)]
enum Said {
    Version((u32, u32)),
    /// It answered, and not as it is known to: the start of its first line.
    Other(String),
    /// No answer: it failed, or was too slow.
    Nothing,
}

#[cfg(unix)]
impl Said {
    fn known(&self) -> Option<(u32, u32)> {
        match self {
            Said::Version(version) => Some(*version),
            Said::Other(_) | Said::Nothing => None,
        }
    }
}

/// What version the program `cmd` starts is, by its own word, as `read` finds it in what
/// it says. Asked at each boot: another may be installed while the node runs. One that
/// cannot be started is an error, and nothing ran: a state saved is kept. So is one that
/// does not answer `within` that long, or that fails (killed for want of memory, a
/// library of its missing as it is upgraded), where there is a state to restore
/// (`kept`), which a moment's trouble is no reason to throw away.
#[cfg(unix)]
async fn version(mut cmd: Command, within: std::time::Duration, kept: bool, read: fn(&str) -> Option<(u32, u32)>) -> anyhow::Result<Said> {
    let program = cmd.as_std().get_program().to_owned();
    let asked = cmd.arg("--version").stdin(Stdio::null()).stderr(Stdio::null()).kill_on_drop(true).output();
    let said = match tokio::time::timeout(within, asked).await {
        Ok(Err(err)) => return Err(super::driver::NothingRan(format!("{} could not be started: {err}", program.display())).into()),
        Ok(Ok(said)) if said.status.success() => {
            let said = String::from_utf8_lossy(&said.stdout);
            read(&said).map_or_else(|| Said::Other(said.lines().next().unwrap_or_default().chars().take(100).collect()), Said::Version)
        }
        Ok(Ok(said)) if kept => return Err(super::driver::NothingRan(format!("{} did not say its version ({}): the VM's saved state is kept for the next wake", program.display(), said.status)).into()),
        Ok(Ok(_)) => Said::Nothing,
        Err(_) if kept => return Err(super::driver::NothingRan(format!("{} did not say its version within {} s: the VM's saved state is kept for the next wake", program.display(), within.as_secs())).into()),
        Err(_) => Said::Nothing,
    };
    if said.known().is_none() {
        tracing::warn!(program = %program.display(), "a program did not say its version");
    }
    Ok(said)
}

/// The version in `cloud-hypervisor v50.1`, and in what a build of one's own says
/// (`v50.0-12-gabc-dirty`, `50.2.0`).
#[cfg(unix)]
fn version_in(said: &str) -> Option<(u32, u32)> {
    numbers_in(said.split_whitespace().nth(1)?.trim_start_matches('v'))
}

/// The version in `virtiofsd 1.13.0`, and in `virtiofsd backend 1.6.1`, as those before
/// 1.7 say it. In nothing else: QEMU's own says `virtiofsd version 7.2.0`, which is
/// QEMU's version and no later one of this program.
#[cfg(unix)]
fn fsd_version_in(said: &str) -> Option<(u32, u32)> {
    let mut words = said.split_whitespace();
    if words.next()? != "virtiofsd" {
        return None;
    }
    match words.next()? {
        "backend" => numbers_in(words.next()?),
        version => numbers_in(version),
    }
}

/// The first two numbers of a version.
#[cfg(unix)]
fn numbers_in(version: &str) -> Option<(u32, u32)> {
    let mut numbers = version.split(|c: char| !c.is_ascii_digit());
    Some((numbers.next()?.parse().ok()?, numbers.next()?.parse().ok()?))
}

#[cfg(unix)]
fn vmm_log(spec: &BootSpec) -> std::io::Result<std::fs::File> {
    super::driver::open_log(&spec.instance.join("vmm.log"))
}

/// Has a virtiofsd of this process's user (`uid`, `gid`) do no more to a file than
/// its mode lets its owner: it has no `CAP_DAC_OVERRIDE`. It gives up capabilities
/// only as root, which one started by a user is in its own namespace only where
/// that says so; else it keeps them all, and takes no notice of `--modcaps`. The
/// guest then sees what is this user's as root's.
#[cfg(unix)]
fn held_to_modes(uid: u32, gid: u32) -> Vec<String> {
    let mut args = vec!["--modcaps=-dac_override".to_owned()];
    if uid != 0 {
        args.extend([format!("--uid-map=:0:{uid}:1:"), format!("--gid-map=:0:{gid}:1:")]);
    }
    args
}

/// A VM's file servers, and the record of all its processes. Dropped with some of them
/// not stopped, as a boot given up part way is, it ends them with what they started.
#[cfg(unix)]
struct Servers {
    /// Those the node started, each the one of its two that only waits ([`super::pids`]).
    daemons: Vec<Child>,
    record: Record,
    /// Each was sent its kill already, with what it started.
    killed: bool,
}

/// How long those a [`Servers`] is dropped with are given to stop: less than
/// [`pids::STOPS_WITHIN`], for it holds up a thread of the runtime, or the node's own end,
/// and a node that stops may drop several, one after another.
#[cfg(unix)]
const STOPS_AS_DROPPED: std::time::Duration = std::time::Duration::from_millis(500);

#[cfg(unix)]
impl Drop for Servers {
    fn drop(&mut self) {
        // Before the `Child`ren are, which kills each alone: what one started would not be
        // found again once it has ended. Whether all end is for whoever boots the VM or
        // removes it next, who finds them named: so where they were killed, and a stop was
        // given up as it waited for them to end, there is nothing more to do. (Not `aside`:
        // this may be a runtime's end.)
        if !self.daemons.is_empty() && !self.killed {
            self.record.kill_servers(STOPS_AS_DROPPED);
        }
    }
}

#[cfg(unix)]
impl Servers {
    /// One virtiofsd per shared folder, each up (its socket there) before the
    /// VMM starts: the `--fs` arguments that name them. `saved`: what each knows
    /// is to go into the VM's saved state, with what tells each file from any other.
    async fn start(&mut self, fsd: &Path, spec: &BootSpec, saved: bool) -> anyhow::Result<Vec<String>> {
        let mut fs_args = Vec::new();
        for (n, share) in spec.shares.iter().enumerate() {
            let sock = spec.instance.join(format!("fs{n}.sock"));
            socket_fits(&sock)?;
            // And its own pidfile, which it opens and waits on.
            clear(&sock);
            clear(&spec.instance.join(format!("fs{n}.sock.pid")));
            // It goes through a link to the folder it is to share, and is held to
            // nothing before it does: each was resolved as it was given, and `tmp` is
            // in a folder the VMM writes.
            if !std::fs::symlink_metadata(&share.path)?.is_dir() {
                anyhow::bail!("{} is a link, or no folder: it is not shared into the VM", share.path.display());
            }
            let mut cmd = told_nothing(fsd);
            // In its own namespaces, it sees the shared folder and nothing
            // else of the machine.
            cmd.arg(format!("--socket-path={}", sock.display())).arg(format!("--shared-dir={}", share.path.display())).arg("--cache=never").arg("--sandbox=namespace");
            // Not of a share that is written: its files may be of modes, or of an owner,
            // that this user reads by that capability alone.
            if share.read_only {
                cmd.arg("--readonly");
                // SAFETY: both only read this process's ids.
                cmd.args(held_to_modes(unsafe { libc::geteuid() }, unsafe { libc::getegid() }));
            }
            if saved {
                cmd.arg("--migration-verify-handles");
            }
            let daemon = cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).kill_on_drop(true).spawn()?;
            let kept = self.record.server(&daemon);
            self.daemons.push(daemon);
            self.killed = false;
            kept.context("which process a file server of the VM's is could not be kept")?;
            wait_for(&sock).await?;
            fs_args.push(format!("tag={},socket={}", share.tag, sock.display()));
        }
        Ok(fs_args)
    }

    /// Ends the file servers, each to its exit and what it started too, so new ones can take
    /// their sockets: whether every one was seen to. One that was not stays in the record,
    /// where the next boot looks for it. (So does the VMM, if it has not ended.)
    async fn stop(&mut self) -> bool {
        super::driver::aside(|| self.record.kill_servers(pids::STOPS_WITHIN));
        self.killed = true;
        for daemon in &mut self.daemons {
            // It is reaped here; whether it has ended is asked below, of all of them.
            crate::tasks::kill_within(daemon, crate::tasks::REAP).await;
        }
        let ended = self.record.servers_ended(crate::tasks::REAP).await;
        self.record.settle();
        self.daemons.clear();
        ended
    }
}

/// How a restore that ran a VMM went.
#[cfg(unix)]
enum Tried {
    Up(Child),
    /// It did not, for this reason, and the VMM that tried was seen to end.
    Ended(anyhow::Error),
}

/// Restores a VM from its saved state and has it go on: `--restore`, then
/// `vm.resume`, then its guest agent must answer within `probe` (a resumed
/// guest can be wedged, a vhost-user device behind it gone). Any of that
/// failing kills the VMM that tried, and says why; an error is one that never
/// ran (`NothingRan`), or that was killed and did not end. The state names the files it
/// opens, and the last VMM wrote it: `cmd` is held as at a cold boot.
#[cfg(unix)]
async fn restore(mut cmd: Command, spec: &BootSpec, api: &Path, vsock: &Path, probe: std::time::Duration, record: &mut Record) -> anyhow::Result<Tried> {
    cmd.arg("--api-socket").arg(format!("path={}", api.display())).arg("--restore").arg(format!("source_url=file://{}", spec.state.display()));
    let not_started = |err: std::io::Error| anyhow::Error::new(super::driver::NothingRan(format!("cloud-hypervisor could not be started to restore the VM: {err}")));
    let (out, err) = (vmm_log(spec).map_err(not_started)?, vmm_log(spec).map_err(not_started)?);
    let mut tried = cmd.stdin(Stdio::null()).stdout(out).stderr(err).kill_on_drop(true).spawn().map_err(not_started)?;
    let up = async {
        record.vmm(&tried).context("which process the VM's VMM is could not be kept")?;
        wait_for_vmm(api, &mut tried).await?;
        // Once the guest goes on, its disk moves on from the state: should the node end
        // from here on, no later wake restores that again. What the VMM has of it stays.
        super::driver::unmark(&spec.state).context("the state's mark could not be taken away before its guest goes on")?;
        api_call(api, "vm.resume", None).await?;
        let vsock = vsock.to_owned();
        super::driver::await_guest(|| connect_once(vsock.clone()), probe).await.map_err(|err| err.context("the restored guest did not answer"))?;
        super::driver::aside(|| record.with_children()).context("which processes the VM's file servers are could not be kept")
    }
    .await;
    match up {
        Ok(()) => Ok(Tried::Up(tried)),
        Err(err) => {
            // One that does not end stays in the record: the next boot looks for
            // it, and the node's next start reaps it.
            let ended = crate::tasks::kill_within(&mut tried, crate::tasks::REAP).await;
            record.settle();
            if !ended {
                return Err(err.context("cloud-hypervisor did not restore the VM, and did not end when it was killed"));
            }
            Ok(Tried::Ended(err))
        }
    }
}

/// Waits for `path` to appear, a short and growing wait between looks.
#[cfg(unix)]
async fn wait_for(path: &Path) -> anyhow::Result<()> {
    let until = tokio::time::Instant::now() + std::time::Duration::from_secs(15);
    let mut backoff = super::driver::Backoff::new();
    while !path.exists() {
        if tokio::time::Instant::now() >= until {
            anyhow::bail!("{} did not appear", path.display());
        }
        backoff.wait().await;
    }
    Ok(())
}

/// Waits for the VMM's API socket, and says so at once if the VMM ended
/// before it appeared (a restore it refused), rather than at the timeout.
#[cfg(unix)]
async fn wait_for_vmm(api: &Path, child: &mut Child) -> anyhow::Result<()> {
    let until = tokio::time::Instant::now() + std::time::Duration::from_secs(15);
    let mut backoff = super::driver::Backoff::new();
    while !api.exists() {
        if let Some(status) = child.try_wait()? {
            anyhow::bail!("cloud-hypervisor ended ({status}) before its API socket appeared");
        }
        if tokio::time::Instant::now() >= until {
            anyhow::bail!("{} did not appear", api.display());
        }
        backoff.wait().await;
    }
    Ok(())
}

/// One stream to the guest agent through cloud-hypervisor's vsock socket:
/// `CONNECT <port>`, answered `OK`.
#[cfg(unix)]
async fn connect_once(vsock: PathBuf) -> anyhow::Result<Box<dyn GuestStream>> {
    let mut stream = UnixStream::connect(&vsock).await?;
    stream.write_all(format!("CONNECT {}\n", pill_proto::vm::exec::GUEST_PORT).as_bytes()).await?;
    let mut reader = BufReader::new(stream);
    // `OK <port>`; the VMM writes it, so it is not read without end.
    let mut line = String::new();
    (&mut reader).take(64).read_line(&mut line).await?;
    if !line.starts_with("OK") || !line.ends_with('\n') {
        anyhow::bail!("the guest agent did not answer ({})", line.trim());
    }
    Ok(Box::new(reader.into_inner()))
}

/// [`connect_once`], tried until one answers or `within` is up: a VMM that takes
/// the connection and says nothing holds it no longer than that.
#[cfg(unix)]
async fn connect_within(vsock: &Path, within: std::time::Duration) -> anyhow::Result<Box<dyn GuestStream>> {
    let until = tokio::time::Instant::now() + within;
    let mut backoff = super::driver::Backoff::new();
    loop {
        let err = match tokio::time::timeout_at(until, connect_once(vsock.to_owned())).await {
            Ok(Ok(stream)) => return Ok(stream),
            Ok(Err(err)) => err,
            Err(_) => anyhow::anyhow!("it said nothing"),
        };
        if tokio::time::Instant::now() >= until {
            return Err(err.context("the VM's guest is not reachable"));
        }
        backoff.wait().await;
    }
}

/// The most of an answer's head [`api_call`] reads: cloud-hypervisor's is
/// under 200 bytes.
#[cfg(unix)]
const HEAD_MOST: u64 = 16 * 1024;

/// How long one call of the API may take, a snapshot of all the VM's memory
/// among them.
#[cfg(unix)]
const CALL_MOST: std::time::Duration = std::time::Duration::from_secs(120);

/// One call of cloud-hypervisor's HTTP API over its socket, done only once it
/// has said so.
#[cfg(unix)]
async fn api_call(api: &Path, action: &str, body: Option<serde_json::Value>) -> anyhow::Result<()> {
    api_call_within(api, action, body, CALL_MOST).await
}

/// Read to the end of the answer's head, never to the end of the stream:
/// cloud-hypervisor keeps the connection open whatever `Connection` asks, so
/// waiting for it to close is waiting out the time limit on every call. And
/// it is the VMM that answers, so no more than [`HEAD_MOST`] is kept of it, and
/// an answer that is late, cut short or no answer at all is a call that failed.
#[cfg(unix)]
async fn api_call_within(api: &Path, action: &str, body: Option<serde_json::Value>, within: std::time::Duration) -> anyhow::Result<()> {
    let body = body.map(|b| b.to_string()).unwrap_or_default();
    let request = format!("PUT /api/v1/{action} HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
    let asked = async {
        let mut stream = UnixStream::connect(api).await?;
        stream.write_all(request.as_bytes()).await?;
        let mut head = Vec::new();
        let mut answer = BufReader::new(stream).take(HEAD_MOST);
        while !head.ends_with(b"\r\n\r\n") && answer.read_until(b'\n', &mut head).await? > 0 {}
        std::io::Result::Ok(head)
    };
    match tokio::time::timeout(within, asked).await {
        Ok(Ok(head)) => said_done(&head).map_err(|said| anyhow::anyhow!("cloud-hypervisor {action}: {said}")),
        Ok(Err(err)) => Err(anyhow::Error::new(err).context(format!("cloud-hypervisor {action}"))),
        Err(_) => anyhow::bail!("cloud-hypervisor {action}: no answer in {} seconds", within.as_secs_f32()),
    }
}

/// Whether `head` is a whole answer's, and says 2xx; what it said when not.
#[cfg(unix)]
fn said_done(head: &[u8]) -> Result<(), String> {
    let text = String::from_utf8_lossy(head);
    let line = text.lines().next().unwrap_or("no answer");
    if !head.ends_with(b"\r\n\r\n") {
        return Err(format!("its answer was cut short ({line})"));
    }
    let mut words = line.split(' ');
    let (version, status) = (words.next().unwrap_or(""), words.next().unwrap_or(""));
    if version.starts_with("HTTP/1.") && status.len() == 3 && status.starts_with('2') && status.bytes().all(|b| b.is_ascii_digit()) {
        return Ok(());
    }
    Err(line.to_owned())
}

#[cfg(unix)]
struct LinuxVm {
    child: Mutex<Option<Child>>,
    servers: tokio::sync::Mutex<Servers>,
    api: PathBuf,
    vsock: PathBuf,
    state: PathBuf,
    memory_mb: u32,
    restored: bool,
    /// It has shared folders.
    folders: bool,
    can_save: bool,
}

#[cfg(unix)]
impl LinuxVm {
    /// Ends the VMM and its file servers: whether the VMM was seen to. What was not
    /// stays in the record, and the next boot looks for it.
    async fn end(&self) -> bool {
        let _ = api_call(&self.api, "vmm.shutdown", None).await;
        let child = self.child.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        let ended = match child {
            Some(mut child) => tokio::time::timeout(std::time::Duration::from_secs(5), child.wait()).await.is_ok() || crate::tasks::kill_within(&mut child, crate::tasks::REAP).await,
            None => true,
        };
        self.servers.lock().await.stop().await;
        ended
    }
}

/// What becomes of the `state` a save wrote, or did not (`saved`): marked where the
/// VM has shared `folders` and it holds what is known of them; gone where the save
/// failed. `ended`: the VMM was seen to end. One that was not may yet write there,
/// so its state gets no mark, without which it is not restored.
#[cfg(unix)]
fn settle(saved: anyhow::Result<()>, state: &Path, folders: bool, ended: bool) -> anyhow::Result<()> {
    let saved = saved.and_then(|()| {
        if folders && ended {
            std::fs::OpenOptions::new().write(true).create_new(true).open(state.join(FOLDERS))?;
        }
        Ok(())
    });
    if saved.is_err() {
        if ended {
            super::driver::clear_state(state);
        } else {
            super::driver::discard_state(state);
        }
    }
    saved
}

#[cfg(unix)]
#[async_trait::async_trait]
impl Running for LinuxVm {
    fn restored(&self) -> bool {
        self.restored
    }

    fn can_save(&self) -> bool {
        self.can_save
    }

    async fn connect(&self) -> anyhow::Result<Box<dyn GuestStream>> {
        connect_within(&self.vsock, std::time::Duration::from_secs(20)).await
    }

    async fn balloon(&self, target_mb: u32) -> anyhow::Result<()> {
        let inflate = u64::from(self.memory_mb.saturating_sub(target_mb)) << 20;
        api_call(&self.api, "vm.resize", Some(json!({ "desired_balloon": inflate }))).await
    }

    async fn save(self: Box<Self>) -> anyhow::Result<()> {
        // Straight into a clean `state/` (cloud-hypervisor's snapshot names
        // no folder of its own, but it is never moved after, to be sure):
        // the manager marks it saved only once this returns Ok, and what a
        // snapshot that failed part way wrote goes, so it is never restored. That
        // is once the VMM has ended: until then it may go on writing there.
        let saved = async {
            super::driver::empty_state(&self.state)?;
            api_call(&self.api, "vm.pause", None).await?;
            api_call(&self.api, "vm.snapshot", Some(json!({ "destination_url": format!("file://{}", self.state.display()) }))).await
        }
        .await;
        let ended = self.end().await;
        settle(saved, &self.state, self.folders, ended)
    }

    async fn stop(self: Box<Self>) -> anyhow::Result<()> {
        let _ = self.end().await;
        Ok(())
    }

    fn gone(&self) -> Option<String> {
        let mut child = self.child.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match child.as_mut().map(Child::try_wait) {
            Some(Ok(Some(status))) => Some(format!("cloud-hypervisor ended ({status})")),
            Some(Err(err)) => Some(err.to_string()),
            None => Some("cloud-hypervisor ended".into()),
            Some(Ok(None)) => None,
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Whether this kernel can hold a VMM: without it there is no VM here.
    #[cfg(unix)]
    fn can_seal() -> bool {
        #[cfg(target_os = "linux")]
        if pill_platform::confinement::linux::abi() < 1 {
            eprintln!("SKIPPED: no Landlock in this kernel");
            return false;
        }
        true
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_machine_without_kvm_or_a_vmm_says_so_and_never_falls_back() {
        if !can_seal() {
            return;
        }
        let none = LinuxDriver::with(PathBuf::from("/no/such/kvm"), None, None);
        let probe = none.probe().await;
        assert!(!probe.available);
        assert_eq!(probe.reason.as_deref(), Some(NO_HARDWARE));
        // A device there, no VMM.
        let dir = std::env::temp_dir().join(format!("pill-kvm-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let kvm = dir.join("kvm");
        std::fs::write(&kvm, b"").unwrap();
        let probe = LinuxDriver::with(kvm.clone(), None, None).probe().await;
        assert_eq!(probe.reason.as_deref(), Some(NO_RUNTIME));
        let probe = LinuxDriver::with(kvm.clone(), Some(dir.join("ch")), None).probe().await;
        assert_eq!(probe.reason.as_deref(), Some(NO_SHARING));
        assert!(LinuxDriver::with(kvm, Some(dir.join("ch")), Some(dir.join("fsd"))).probe().await.available);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A node run as root says no where its VMM, which has none of root's rights,
    /// could not open the device; libkrun's helper has them, and may.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_device_of_another_users_is_not_said_to_be_there_for_roots_vmm() {
        use std::os::unix::fs::{PermissionsExt, chown};
        // SAFETY: takes nothing and cannot fail.
        if !can_seal() || unsafe { libc::geteuid() } != 0 {
            eprintln!("SKIPPED: it takes root, and Landlock");
            return;
        }
        let dir = std::env::temp_dir().join(format!("pill-kvm-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let kvm = dir.join("kvm");
        std::fs::write(&kvm, b"").unwrap();
        chown(&kvm, Some(65534), Some(65534)).unwrap();
        let driver = LinuxDriver::with(kvm.clone(), Some(dir.join("ch")), Some(dir.join("fsd")));
        for (mode, said) in [(0o660, Some(NOT_ALLOWED)), (0o666, None)] {
            std::fs::set_permissions(&kvm, std::fs::Permissions::from_mode(mode)).unwrap();
            assert_eq!(driver.probe().await.reason.as_deref(), said, "{mode:o}");
            assert_eq!(kvm_refused(&kvm), None, "{mode:o}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// cloud-hypervisor keeps its API's connection open after it answers: a
    /// call returns at the answer, not at its time limit. And an answer that
    /// never ends is given up on, not kept.
    #[cfg(unix)]
    #[tokio::test]
    async fn an_api_call_ends_with_its_answer_and_keeps_no_endless_one() {
        let dir = std::env::temp_dir().join(format!("pill-api-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let api = dir.join("api.sock");
        let listener = tokio::net::UnixListener::bind(&api).unwrap();
        let serving = tokio::spawn(async move {
            let mut open = Vec::new();
            for head in ["HTTP/1.1 204 \r\nServer: Cloud Hypervisor API\r\nConnection: keep-alive\r\n\r\n", "HTTP/1.1 500 \r\nConnection: keep-alive\r\nContent-Length: 4\r\n\r\noops"] {
                let (mut stream, _) = listener.accept().await.unwrap();
                stream.write_all(head.as_bytes()).await.unwrap();
                open.push(stream);
            }
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut sent = 0;
            while stream.write_all(&[b'x'; 4096]).await.is_ok() {
                sent += 4096;
            }
            sent
        });
        let within = std::time::Duration::from_secs(20);
        tokio::time::timeout(within, api_call(&api, "vm.pause", None)).await.expect("it ends with the answer").unwrap();
        let err = tokio::time::timeout(within, api_call(&api, "vm.snapshot", None)).await.expect("it ends with the answer").unwrap_err();
        assert!(err.to_string().contains("vm.snapshot: HTTP/1.1 500"), "{err:#}");
        tokio::time::timeout(within, api_call(&api, "vm.resume", None)).await.expect("an endless answer is given up on").unwrap_err();
        let sent = tokio::time::timeout(within, serving).await.expect("the call let go of it").unwrap();
        assert!(sent < 4 << 20, "{sent} bytes were taken");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A call worked only when the VMM said so, whole and in time: one that
    /// says part of it and stops, closes, or says something else has failed.
    #[cfg(unix)]
    #[tokio::test]
    async fn an_api_call_whose_answer_is_late_cut_short_or_no_answer_has_failed() {
        for done in ["HTTP/1.1 204 \r\n\r\n", "HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n", "HTTP/1.0 200\r\n\r\n"] {
            assert_eq!(said_done(done.as_bytes()), Ok(()), "{done:?}");
        }
        for not in ["", "\r\n\r\n", "HTTP/1.1 2", "HTTP/1.1 200 OK\r\n", "HTTP/1.1 200 OK\r\nServer: x\r\n", "HTTP/1.1 2\r\n\r\n", "HTTP/1.1 2000\r\n\r\n", "HTTP/1.1 2xx\r\n\r\n", "HTTP/1.1  200\r\n\r\n", "foo 2bar\r\n\r\n", "foo 200\r\n\r\n", "HTTP/1.1 100 Continue\r\n\r\n", "HTTP/1.1 500 \r\n\r\n"] {
            assert!(said_done(not.as_bytes()).is_err(), "{not:?}");
        }
        let dir = std::env::temp_dir().join(format!("pill-api-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let api = dir.join("api.sock");
        let listener = tokio::net::UnixListener::bind(&api).unwrap();
        let serving = tokio::spawn(async move {
            let (mut stalled, _) = listener.accept().await.unwrap();
            stalled.write_all(b"HTTP/1.1 200 OK\r\n").await.unwrap();
            let (mut closed, _) = listener.accept().await.unwrap();
            let mut asked = [0u8; 1024];
            let _ = closed.read(&mut asked).await.unwrap();
            closed.write_all(b"HTTP/1.1 200 OK\r\n").await.unwrap();
            drop(closed);
            // Held open until the test is over.
            (listener, stalled)
        });
        let call = |within: u64| api_call_within(&api, "vm.snapshot", None, std::time::Duration::from_millis(within));
        let err = call(300).await.unwrap_err();
        assert!(err.to_string().contains("no answer in 0.3 seconds"), "{err:#}");
        let err = call(20_000).await.unwrap_err();
        assert!(err.to_string().contains("cut short (HTTP/1.1 200 OK)"), "{err:#}");
        drop(serving.await.unwrap());
        let err = call(20_000).await.unwrap_err();
        assert!(err.downcast_ref::<std::io::Error>().is_some(), "nobody listens: {err:#}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A VMM that takes a connection to its guest and says nothing, or half of
    /// it, holds whoever asked no longer than the time given.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_vmm_that_says_nothing_of_its_guest_is_given_up_on_in_time() {
        let dir = std::env::temp_dir().join(format!("pill-vsock-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let vsock = dir.join("vsock.sock");
        let listener = tokio::net::UnixListener::bind(&vsock).unwrap();
        let serving = tokio::spawn(async move {
            let (mut half, _) = listener.accept().await.unwrap();
            let mut asked = [0u8; 64];
            let _ = half.read(&mut asked).await.unwrap();
            half.write_all(b"OK 10").await.unwrap();
            drop(half);
            let mut open = Vec::new();
            loop {
                open.push(listener.accept().await.unwrap());
            }
        });
        let err = connect_once(vsock.clone()).await.err().expect("half an answer is none");
        assert!(err.to_string().contains("did not answer (OK 10)"), "{err:#}");
        let asked = connect_within(&vsock, std::time::Duration::from_millis(300));
        let err = tokio::time::timeout(std::time::Duration::from_secs(10), asked).await.expect("given up on in time").err().expect("it says nothing");
        assert!(format!("{err:#}").contains("not reachable: it said nothing"), "{err:#}");
        serving.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// cloud-hypervisor and virtiofsd installed while the node runs are
    /// found by the next probe, with no restart; one taken away is missed.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_vmm_installed_while_the_node_runs_is_found_by_the_next_probe() {
        if !can_seal() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("pill-kvm-{}", uuid::Uuid::new_v4().simple()));
        let bin = dir.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let kvm = dir.join("kvm");
        std::fs::write(&kvm, b"").unwrap();
        let found = |name: &'static str| {
            let bin = bin.clone();
            Locate::search(move || Some(bin.join(name)).filter(|p| p.is_file()))
        };
        let driver = LinuxDriver::searching(kvm, found("cloud-hypervisor"), found("virtiofsd"));
        assert_eq!(driver.probe().await.reason.as_deref(), Some(NO_RUNTIME));
        std::fs::write(bin.join("cloud-hypervisor"), b"").unwrap();
        assert_eq!(driver.probe().await.reason.as_deref(), Some(NO_SHARING));
        std::fs::write(bin.join("virtiofsd"), b"").unwrap();
        assert!(driver.probe().await.available);
        std::fs::remove_file(bin.join("cloud-hypervisor")).unwrap();
        assert_eq!(driver.probe().await.reason.as_deref(), Some(NO_RUNTIME));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn what_a_screen_is_told_names_no_program_path_or_command() {
        for reason in [NO_HARDWARE, NOT_ALLOWED, NO_SHARING, NO_RUNTIME] {
            for raw in ["/", "`", "kvm", "cloud-hypervisor", "virtiofsd", "libkrun", "pill-node"] {
                assert!(!reason.contains(raw), "{reason} names {raw}");
            }
        }
    }

    /// [`reap_stale`] of the VM in `instance`, left by a node from before [`Record`].
    #[cfg(target_os = "linux")]
    fn reap_older(instance: &Path) -> Option<Reaped> {
        reap(instance, &instance.with_extension("pids"), REAP_STALE)
    }

    /// Has the pidfile at `path` in a VM's folder name `pids`.
    #[cfg(target_os = "linux")]
    fn name_in(path: &Path, pids: &[u32]) {
        write_pids(&held(path.parent().unwrap()).unwrap().unwrap(), path.file_name().unwrap().to_str().unwrap(), pids).unwrap();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_vm_process_an_earlier_run_left_is_stopped_and_no_other() {
        let dir = std::env::temp_dir().join(format!("pill-reap-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        // Stands in for a VMM left running: its command line names the folder.
        let mut left = std::process::Command::new("sh").arg("-c").arg("sleep 60; :").arg(dir.join("api.sock")).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
        let mut other = std::process::Command::new("sleep").arg("60").spawn().unwrap();
        std::fs::write(dir.join(VMM_PID), format!("{}\n", left.id())).unwrap();
        std::fs::write(dir.join(FSD_PID), format!("{}\n", other.id())).unwrap();
        // spawn() returns while the child is still inside execve: until the
        // kernel publishes its argv, /proc/<pid>/cmdline reads empty and the
        // process is not yet recognisably the VM's. Wait for that, bounded.
        let ready = std::time::Instant::now();
        while !ours(left.id(), &dir) && ready.elapsed() < std::time::Duration::from_secs(10) {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let proc = |pid: u32| [format!("/proc/{pid}/cmdline"), format!("/proc/{pid}/stat")].map(|p| std::fs::read(p).map(|b| String::from_utf8_lossy(&b).replace('\0', " ")));
        let before = (proc(left.id()), proc(other.id()));
        assert_eq!(reap_older(&dir), Some(Reaped { killed: 1, left: 0 }), "left and other, as they were: {before:?}");
        assert!(left.wait().unwrap().code().is_none(), "killed");
        assert!(other.try_wait().unwrap().is_none(), "a process that is not the VM's is left alone");
        assert!(!dir.join(VMM_PID).exists() && !dir.join(FSD_PID).exists());
        let _ = other.kill();
        let _ = other.wait();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Whether `pid` is ending, and its command line is gone. Asked in this order: one
    /// only just started has no command line yet either, and has it a moment later.
    #[cfg(target_os = "linux")]
    fn ending_unnamed(pid: u32, instance: &Path) -> bool {
        first_thread_ended(pid) && !ours(pid, instance)
    }

    /// Runs, once its first thread has ended, for as long as another does.
    #[cfg(target_os = "linux")]
    fn first_thread_ends() -> String {
        format!("import ctypes, threading, time; threading.Thread(target=time.sleep, args=(60,)).start(); ctypes.CDLL(None).syscall({}, 0)", libc::SYS_exit)
    }

    /// Whether the first thread of `pid` has ended.
    #[cfg(target_os = "linux")]
    fn first_thread_ended(pid: u32) -> bool {
        std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| ending(&stat))
    }

    /// Stands in for a VM's process that was killed and has not ended: it is ending, for a
    /// minute, and nothing says whose it is.
    #[cfg(target_os = "linux")]
    pub(crate) fn one_that_is_ending(python: &Path, instance: &Path) -> std::process::Child {
        let child = std::process::Command::new(python).arg("-c").arg(first_thread_ends()).spawn().unwrap();
        let ready = std::time::Instant::now();
        while !ending_unnamed(child.id(), instance) {
            assert!(ready.elapsed() < std::time::Duration::from_secs(10));
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        child
    }

    /// A VMM whose first thread has ended runs on, and says its command line no more
    /// where that is asked of the process: it is the VM's all the same, and stopped.
    /// While it runs, making files where its state is, nothing before a boot, nor as
    /// the node starts, is held up by it.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_vmm_whose_first_thread_has_ended_holds_nothing_up_and_is_stopped() {
        let Some(python) = python() else {
            eprintln!("SKIPPED: python3 is not here");
            return;
        };
        let dir = std::env::temp_dir().join(format!("pill-reap-{}", uuid::Uuid::new_v4().simple()));
        let state = dir.join("state");
        std::fs::create_dir_all(&state).unwrap();
        let code = format!(
            "import ctypes, itertools, sys, threading\ndef fill(n):\n  for i in itertools.count(): open(f'{{sys.argv[1]}}/state/{{n}}-{{i}}', 'w').close()\nfor n in range(4): threading.Thread(target=fill, args=(n,)).start()\nctypes.CDLL(None).syscall({}, 0)",
            libc::SYS_exit
        );
        let mut last = std::process::Command::new(python).arg("-c").arg(code).arg(&dir).spawn().unwrap();
        let made = || std::fs::read_dir(&state).unwrap().count();
        let ready = std::time::Instant::now();
        while !first_thread_ended(last.id()) || made() < 2000 {
            assert!(ready.elapsed() < std::time::Duration::from_secs(20));
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(std::fs::read(format!("/proc/{}/cmdline", last.id())).unwrap().is_empty() && ours(last.id(), &dir));
        let (tell, told) = std::sync::mpsc::channel();
        std::thread::spawn({
            let state = state.clone();
            move || tell.send(super::super::driver::discard_partial_state(&state))
        });
        let left = told.recv_timeout(std::time::Duration::from_secs(10));
        let ran_on = last.try_wait().unwrap().is_none();
        for name in [VMM_PID, FSD_PID] {
            name_in(&dir.join(name), &[last.id()]);
        }
        let stopped = reap_older(&dir);
        let ended = !still_there(last.id(), &dir);
        let _ = last.kill();
        last.wait().unwrap();
        assert!(left.expect("it was held up") && ran_on);
        assert!(made() >= 2000, "no more goes than a save leaves");
        assert_eq!((stopped, ended), (Some(Reaped { killed: 1, left: 0 }), true));
        assert!(!dir.join(VMM_PID).exists() && !dir.join(FSD_PID).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// One that has not ended by the time the node has started again (a thread of it
    /// still in the kernel, its command line gone) is still named by its pidfile, so
    /// that nothing is started beside it; once it has ended, the next look forgets it.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_vm_process_that_has_not_ended_keeps_its_pidfile() {
        let Some(python) = python() else {
            eprintln!("SKIPPED: python3 is not here");
            return;
        };
        let dir = std::env::temp_dir().join(format!("pill-reap-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut last = one_that_is_ending(&python, &dir);
        for name in [VMM_PID, FSD_PID] {
            name_in(&dir.join(name), &[last.id()]);
        }
        assert_eq!(reap_older(&dir), Some(Reaped { killed: 0, left: 2 }), "one not known to be the VM's is not killed, and each pidfile names it");
        for name in [VMM_PID, FSD_PID] {
            assert_eq!(pids_in(&dir, name), [last.id()], "{name}");
        }
        last.kill().unwrap();
        last.wait().unwrap();
        assert_eq!(reap_older(&dir), Some(Reaped::default()));
        assert!(!dir.join(VMM_PID).exists() && !dir.join(FSD_PID).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What a process of such a VM started is named before any of them is killed: where the
    /// node ends once it has killed the parent alone, its next start finds the child.
    #[cfg(target_os = "linux")]
    #[test]
    fn what_an_older_vms_process_started_is_found_by_the_start_after_one_cut_short() {
        use super::super::pids::tests::BEFORE_A_KILL;
        let dir = std::env::temp_dir().join(format!("pill-reap-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        // As virtiofsd in namespaces is: two that name the folder, the first only waiting.
        let mut parent = std::process::Command::new("sh").arg("-c").arg("sh -c 'sleep 60; :' \"$0\" & wait").arg(dir.join("fs0.sock")).spawn().unwrap();
        let first = parent.id();
        let others = || -> Vec<u32> { std::fs::read_dir("/proc").unwrap().flatten().filter_map(|entry| entry.file_name().to_str()?.parse().ok()).filter(|pid| *pid != first && ours(*pid, &dir)).collect() };
        let ready = std::time::Instant::now();
        while !ours(first, &dir) || others().is_empty() {
            assert!(ready.elapsed() < std::time::Duration::from_secs(10));
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        name_in(&dir.join(FSD_PID), &[first]);
        let mut kills = 0;
        BEFORE_A_KILL.set(Some(Box::new(move || {
            kills += 1;
            if kills == 2 {
                std::panic::resume_unwind(Box::new("the node ends here"));
            }
        })));
        let cut_short = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| reap_older(&dir)));
        BEFORE_A_KILL.set(None);
        assert!(parent.wait().unwrap().code().is_none(), "the premise: it was killed");
        let (orphans, named) = (others(), pids_in(&dir, FSD_PID));
        let next = reap_older(&dir);
        let after = others();
        after.iter().filter_map(|pid| Proc::of(*pid)).for_each(Proc::kill);
        assert!(cut_short.is_err() && !orphans.is_empty(), "the premise: its child was not");
        assert!(orphans.iter().all(|pid| named.contains(pid)), "{orphans:?} in {named:?}");
        assert_eq!((next, after), (Some(Reaped { killed: orphans.len(), left: 0 }), vec![]));
        assert!(!dir.join(FSD_PID).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The processes the pidfile `name` in `instance` names.
    #[cfg(target_os = "linux")]
    fn pids_in(instance: &Path, name: &str) -> Vec<u32> {
        read_pids(&held(instance).unwrap().unwrap(), name).unwrap().unwrap()
    }

    /// The lease [`unreadable`] holds, given up as this is dropped. Asked for, not left to the
    /// file's closing: a child another test is starting has a copy of the file until it execs,
    /// and the lease would last as long.
    #[cfg(target_os = "linux")]
    pub(in crate::vm) struct Unreadable(std::fs::File);

    #[cfg(target_os = "linux")]
    impl Drop for Unreadable {
        fn drop(&mut self) {
            use std::os::fd::AsRawFd;
            // SAFETY: fcntl(2) of a file held open.
            unsafe { libc::fcntl(self.0.as_raw_fd(), libc::F_SETLEASE, libc::F_UNLCK) };
        }
    }

    /// Has the file at `path` refuse whoever opens it without waiting, root too, until what
    /// this gives is dropped (or for lease-break-time, 45 s): a disk's error may do the
    /// same. `None` where the file system knows no leases.
    #[cfg(target_os = "linux")]
    pub(in crate::vm) fn unreadable(path: &Path) -> Option<Unreadable> {
        use std::os::fd::AsRawFd;
        /// `F_SETSIG` (asm-generic/fcntl.h).
        const SETSIG: libc::c_int = 10;
        let file = std::fs::OpenOptions::new().read(true).write(true).open(path).unwrap();
        let began = std::time::Instant::now();
        loop {
            // SAFETY: fcntl(2) of a file held open. Who opens it sends a signal that is ignored
            // unless asked for, not the one that ends a process.
            if unsafe { libc::fcntl(file.as_raw_fd(), SETSIG, libc::SIGURG) == 0 && libc::fcntl(file.as_raw_fd(), libc::F_SETLEASE, libc::F_WRLCK) == 0 } {
                return Some(Unreadable(file));
            }
            let err = std::io::Error::last_os_error();
            // Open elsewhere: a child being started may have a copy of what wrote it, for a moment.
            if err.kind() != std::io::ErrorKind::WouldBlock || began.elapsed() > std::time::Duration::from_secs(2) {
                eprintln!("SKIPPED: no lease on a file here ({err})");
                return None;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    /// A pidfile that is there and cannot be read just now is kept, and counts as a process
    /// that is left: nothing is started beside what it may name. Once it reads, what it
    /// names is stopped.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_pidfile_that_cannot_be_read_now_is_kept_and_counts_as_one_left() {
        let dir = std::env::temp_dir().join(format!("pill-reap-{}", uuid::Uuid::new_v4().simple()));
        let as_it_boots = || reap(&dir, &dir.with_extension("pids"), LAST_RUN);
        std::fs::create_dir_all(&dir).unwrap();
        for name in [VMM_PID, FSD_PID] {
            let mut runs = std::process::Command::new("sh").arg("-c").arg("sleep 60; :").arg(dir.join("api.sock")).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
            let ready = std::time::Instant::now();
            while !ours(runs.id(), &dir) && ready.elapsed() < std::time::Duration::from_secs(10) {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            name_in(&dir.join(name), &[runs.id()]);
            let Some(held) = unreadable(&dir.join(name)) else {
                let _ = (runs.kill(), runs.wait());
                break;
            };
            let refused = (reap_older(&dir), as_it_boots());
            let ran_on = runs.try_wait().unwrap().is_none();
            // As a child being started has it: it reads again all the same.
            let _copy = held.0.try_clone().unwrap();
            drop(held);
            let stopped = (pids_in(&dir, name), reap_older(&dir), as_it_boots());
            let _ = runs.kill();
            let ended = runs.wait().unwrap();
            assert_eq!(refused, (Some(Reaped { killed: 0, left: 1 }), Some(Reaped { killed: 0, left: 1 })), "{name}");
            assert!(ran_on);
            assert_eq!(stopped, (vec![runs.id()], Some(Reaped { killed: 1, left: 0 }), Some(Reaped::default())), "{name}");
            assert!(ended.code().is_none() && !dir.join(name).exists(), "{name}");
        }
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(reap_older(&dir), None, "no such folder, which says nothing of what runs");
    }

    /// The modes of what is in its folder are the VMM's to change, and the folder's own:
    /// none hides what a pidfile names, nor keeps the VM from going. (Root is let in by any.)
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_pidfile_its_owner_may_not_read_is_read_all_the_same() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("pill-reap-{}", uuid::Uuid::new_v4().simple()));
        for (folder, file) in [(0o000, 0o000), (0o400, 0o000), (0o500, 0o000), (0o600, 0o000), (0o400, 0o600), (0o500, 0o600), (0o600, 0o600), (0o300, 0o200)] {
            let how = format!("{folder:o} {file:o}");
            std::fs::create_dir_all(&dir).unwrap();
            let mut runs = std::process::Command::new("sh").arg("-c").arg("sleep 60; :").arg(dir.join("api.sock")).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
            let ready = std::time::Instant::now();
            while !ours(runs.id(), &dir) && ready.elapsed() < std::time::Duration::from_secs(10) {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            name_in(&dir.join(VMM_PID), &[runs.id()]);
            let closed = || {
                for (path, mode) in [(&dir, 0o700), (&dir.join(VMM_PID), file), (&dir, folder)] {
                    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
                }
            };
            closed();
            let named = pids_in(&dir, VMM_PID);
            closed();
            let reaped = reap_older(&dir);
            let _ = runs.kill();
            let _ = runs.wait();
            assert_eq!(named, [runs.id()], "{how}: it is seen to run");
            assert_eq!(reaped, Some(Reaped { killed: 1, left: 0 }), "{how}");
            std::fs::remove_dir(&dir).unwrap_or_else(|err| panic!("{how}: its pidfile is gone: {err}"));
        }
    }

    /// The owner of a VM's folder is let in to it and to its scratch folder whatever modes the
    /// VMM gave them, and to nothing else: not to where a link in the place of either leads.
    #[cfg(unix)]
    #[test]
    fn only_a_vms_folder_and_its_scratch_folder_are_let_in_to() {
        use std::os::unix::fs::PermissionsExt;
        let at = std::env::temp_dir().join(format!("pill-let-in-{}", uuid::Uuid::new_v4().simple()));
        let (dir, outside) = (at.join("vm-a"), at.join("outside"));
        let set = |path: &Path, mode: u32| std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        std::fs::create_dir_all(dir.join("tmp")).unwrap();
        std::fs::create_dir_all(outside.join("tmp")).unwrap();
        set(&dir.join("tmp"), 0o755);
        let_in_to_scratch(&dir);
        assert_eq!(mode(&dir.join("tmp")), 0o755, "one that lets its owner in stays as it is");
        for (folder, tmp) in [(0o000, 0o000), (0o300, 0o300), (0o400, 0o400), (0o500, 0o500), (0o600, 0o600), (0o700, 0o000), (0o000, 0o700)] {
            set(&dir.join("tmp"), tmp);
            set(&dir, folder);
            let_in_to_scratch(&dir);
            assert_eq!((mode(&dir), mode(&dir.join("tmp"))), (0o700, 0o700), "{folder:o} {tmp:o}");
        }
        set(&outside.join("tmp"), 0o500);
        set(&outside, 0o500);
        std::fs::remove_dir(dir.join("tmp")).unwrap();
        std::os::unix::fs::symlink(outside.join("tmp"), dir.join("tmp")).unwrap();
        std::os::unix::fs::symlink(&outside, at.join("vm-b")).unwrap();
        for id in ["vm-a", "vm-b", "vm-none"] {
            let_in_to_scratch(&at.join(id));
        }
        assert_eq!((mode(&outside), mode(&outside.join("tmp"))), (0o500, 0o500));
        set(&outside, 0o700);
        let _ = std::fs::remove_dir_all(&at);
    }

    /// What is no plain file in a pidfile's place names nothing, though its modes let nobody
    /// in, and they stay as they are: it is only taken away.
    #[cfg(target_os = "linux")]
    #[test]
    fn what_is_no_pidfile_keeps_its_modes() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("pill-reap-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let at = dir.join(VMM_PID);
        let pipe = std::ffi::CString::new(at.to_str().unwrap()).unwrap();
        for folder in [true, false] {
            if folder {
                std::fs::create_dir_all(at.join("in")).unwrap();
            } else {
                // SAFETY: mkfifo(3) of a NUL-terminated path.
                assert_eq!(unsafe { libc::mkfifo(pipe.as_ptr(), 0o600) }, 0);
            }
            std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o000)).unwrap();
            assert_eq!(pids_in(&dir, VMM_PID), [0; 0], "folder: {folder}");
            assert_eq!(std::fs::symlink_metadata(&at).unwrap().permissions().mode() & 0o777, 0, "folder: {folder}");
            assert_eq!(reap_older(&dir), Some(Reaped::default()), "folder: {folder}");
            assert!(std::fs::symlink_metadata(&at).is_err(), "folder: {folder}: it is gone");
        }
        std::fs::remove_dir(&dir).unwrap();
    }

    /// A pidfile is where the VMM may write: a pipe, a link, a folder or a file
    /// without end in its place holds no start of the node up, names no process
    /// to it, and is gone after.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_pidfile_swapped_for_something_else_is_neither_waited_on_nor_followed() {
        let dir = std::env::temp_dir().join(format!("pill-reap-{}", uuid::Uuid::new_v4().simple()));
        let instance = dir.join("i");
        std::fs::create_dir_all(&instance).unwrap();
        let at = instance.join(VMM_PID);
        // One of the VM's own, which a link's target names: still not killed.
        let mut left = std::process::Command::new("sh").arg("-c").arg("sleep 60; :").arg(instance.join("api.sock")).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
        let ready = std::time::Instant::now();
        while !ours(left.id(), &instance) && ready.elapsed() < std::time::Duration::from_secs(10) {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let outside = dir.join("outside");
        std::fs::write(&outside, format!("{}\n", left.id())).unwrap();
        let reaped = || {
            let (tell, told) = std::sync::mpsc::channel();
            let instance = instance.clone();
            std::thread::spawn(move || tell.send(reap_older(&instance)));
            told.recv_timeout(std::time::Duration::from_secs(10)).expect("the pidfile was waited on")
        };
        let pipe = std::ffi::CString::new(at.to_str().unwrap()).unwrap();
        // SAFETY: mkfifo(3) of a NUL-terminated path.
        assert_eq!(unsafe { libc::mkfifo(pipe.as_ptr(), 0o600) }, 0);
        assert_eq!(reaped(), Some(Reaped::default()));
        assert!(std::fs::symlink_metadata(&at).is_err(), "the pipe is gone");
        // A socket does not open at all.
        drop(std::os::unix::net::UnixListener::bind(&at).unwrap());
        assert_eq!(reaped(), Some(Reaped::default()));
        assert!(std::fs::symlink_metadata(&at).is_err(), "the socket is gone");
        std::os::unix::fs::symlink(&outside, &at).unwrap();
        assert_eq!(reaped(), Some(Reaped::default()));
        assert!(std::fs::symlink_metadata(&at).is_err(), "the link is gone");
        assert!(outside.exists(), "and not what it led to");
        assert!(left.try_wait().unwrap().is_none(), "what it named there was not killed");
        // Without end: read so far and no further.
        std::fs::File::create(&at).unwrap().set_len(1 << 40).unwrap();
        assert_eq!(reaped(), Some(Reaped::default()));
        assert!(!at.exists());
        std::fs::create_dir_all(at.join("in")).unwrap();
        assert_eq!(reaped(), Some(Reaped::default()));
        assert!(std::fs::symlink_metadata(&at).is_err(), "the folder is gone, with what was in it");
        // No process's number, which kill(2) would take for a group or for all.
        std::fs::write(&at, "0 1 4294967295 2147483648 2147483647 -1 7").unwrap();
        assert_eq!(pids_in(&instance, VMM_PID), [2147483647, 7]);
        std::fs::remove_file(&at).unwrap();
        // Written over a folder, too.
        std::fs::create_dir_all(at.join("in")).unwrap();
        name_in(&at, &[7]);
        assert_eq!(pids_in(&instance, VMM_PID), [7]);
        std::fs::remove_file(&at).unwrap();
        // Written over a link: a file of its own, and what it led to as it was.
        std::os::unix::fs::symlink(&outside, &at).unwrap();
        name_in(&at, &[left.id()]);
        assert!(std::fs::symlink_metadata(&at).unwrap().is_file());
        std::fs::write(&outside, "kept").unwrap();
        assert_eq!(pids_in(&instance, VMM_PID), [left.id()]);
        assert_eq!(reaped(), Some(Reaped { killed: 1, left: 0 }), "a pidfile as the node wrote it still stops what it names");
        let _ = left.wait();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_vmm_outlives_the_thread_that_spawned_it() {
        // Spawned the way the node spawns a VMM, from a runtime thread that
        // then ends (the runtime retires its threads): the child keeps
        // running.
        let pid = std::thread::spawn(|| {
            let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
            rt.block_on(async {
                let child = Command::new("sleep").arg("60").stdin(Stdio::null()).spawn().unwrap();
                let pid = child.id().unwrap();
                // Not killed on drop: only what this test does ends it.
                std::mem::forget(child);
                pid
            })
        })
        .join()
        .unwrap();
        let alive = |pid: u32| std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|s| !s.contains(") Z "));
        // Long enough for a death signal, if one were set, to have landed.
        std::thread::sleep(std::time::Duration::from_millis(500));
        let survived = alive(pid);
        // SAFETY: a plain kill(2) and waitpid(2) of the child this test made.
        unsafe {
            libc::kill(pid as libc::pid_t, libc::SIGKILL);
            libc::waitpid(pid as libc::pid_t, std::ptr::null_mut(), 0);
        }
        assert!(survived, "the child died with the thread that spawned it");
    }

    /// A stand-in for cloud-hypervisor, in Python: its API socket answers
    /// `vm.resume`, `vm.pause`, `vm.snapshot` and `vmm.shutdown`; its vsock
    /// socket takes `CONNECT`, answers `OK`, then `PONG` to a `PING` and an
    /// exit of 0 to a request. `<instance>/fake-mode` makes a restore fail:
    /// `restore-exits` (it ends at once), `resume-fails` (500 to
    /// `vm.resume`), `wedged` (its guest never answers); `snapshot-fails`
    /// writes part of a snapshot and answers 500; `fills` makes files in `state/`
    /// from its start to its end. It logs what it was asked
    /// to `<instance>/fake-calls`, and its last arguments to `<instance>/fake-args`.
    #[cfg(target_os = "linux")]
    const FAKE_CH: &str = r#"
import json, os, socket, struct, sys, threading, time
args = sys.argv[1:]
if '--probe-only' in args:
    sys.exit(0)
if '--version' in args:
    print('cloud-hypervisor v55.0')
    sys.exit(0)
def value(name, key):
    return args[args.index(name) + 1].split(key + '=', 1)[1].split(',')[0]
api = value('--api-socket', 'path')
inst = os.path.dirname(api)
def log(what):
    with open(os.path.join(inst, 'fake-calls'), 'a') as f:
        f.write(what + '\n')
mode_file = os.path.join(inst, 'fake-mode')
def mode():
    return open(mode_file).read().strip() if os.path.exists(mode_file) else ''
restoring = '--restore' in args
log('restore' if restoring else 'boot')
open(os.path.join(inst, 'fake-args'), 'w').write('\n'.join(args))
open(os.path.join(inst, 'fake-env'), 'w').write('\n'.join(os.environ))
# A VMM a guest broke out into: what `<instance>/fake-tries` names, tried.
def tried(how, what):
    try:
        if how == 'read':
            open(what).close()
        elif how == 'list':
            os.listdir(what)
        elif how == 'write':
            open(what, 'a').close()
        elif how == 'link':
            os.link(what, os.path.join(inst, 'linked'))
        elif how == 'run':
            open(what, 'w').write('#!/bin/sh\n')
            os.chmod(what, 0o700)
            os.execv(what, [what])
        elif how == 'fork':
            pid = os.fork()
            if pid == 0:
                time.sleep(float(what))
                os._exit(0)
        elif how == 'tcp':
            socket.create_connection(('127.0.0.1', int(what)), 5).close()
        elif how == 'udp':
            socket.socket(socket.AF_INET, socket.SOCK_DGRAM).sendto(b'x', ('127.0.0.1', int(what)))
        elif how == 'truncate':
            os.truncate(what, 0)
        elif how == 'symlink':
            os.symlink('/etc', what)
        elif how == 'mkdir':
            os.mkdir(what)
        elif how == 'fifo':
            os.mkfifo(what)
        elif how == 'move':
            os.rename(what, what + '.aside')
        return 'done'
    except (OSError, SystemExit):
        return 'refused'
tries = os.path.join(inst, 'fake-tries')
if os.path.exists(tries):
    said = [how + ' ' + what + ' ' + tried(how, what) for how, what in (l.split(' ', 1) for l in open(tries).read().splitlines())]
    open(os.path.join(inst, 'fake-tried'), 'w').write('\n'.join(said))
if restoring and mode() == 'restore-exits':
    sys.exit(1)
vsock = value('--vsock', 'socket') if '--vsock' in args else os.path.join(inst, 'vsock.sock')
wedged = restoring and mode() == 'wedged'
def recv_exactly(c, n):
    data = b''
    while len(data) < n:
        chunk = c.recv(n - len(data))
        if not chunk:
            raise EOFError()
        data += chunk
    return data
def frame(kind, body=b''):
    return bytes([kind]) + struct.pack('>I', len(body)) + body
def guest(c):
    try:
        line = b''
        while not line.endswith(b'\n'):
            b = c.recv(1)
            if not b:
                return
            line += b
        if wedged:
            time.sleep(3600)
            return
        c.sendall(b'OK 1073741824\n')
        head = recv_exactly(c, 5)
        recv_exactly(c, struct.unpack('>I', head[1:])[0])
        if head[0] == 11:
            log('ping')
            c.sendall(frame(12))
        elif head[0] == 0:
            log('request')
            while True:
                h = recv_exactly(c, 5)
                recv_exactly(c, struct.unpack('>I', h[1:])[0])
                if h[0] == 2:
                    break
            c.sendall(frame(5, b'{"code":0}'))
    except Exception:
        pass
    finally:
        c.close()
def serve_guest():
    s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    s.bind(vsock)
    s.listen(16)
    while True:
        c, _ = s.accept()
        threading.Thread(target=guest, args=(c,), daemon=True).start()
def serve_api():
    s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    s.bind(api)
    s.listen(16)
    while True:
        c, _ = s.accept()
        data = b''
        while b'\r\n\r\n' not in data:
            chunk = c.recv(4096)
            if not chunk:
                break
            data += chunk
        head, _, body = data.partition(b'\r\n\r\n')
        lines = head.decode().split('\r\n')
        action = lines[0].split()[1].rsplit('/', 1)[1]
        length = 0
        for l in lines[1:]:
            if l.lower().startswith('content-length:'):
                length = int(l.split(':', 1)[1])
        while len(body) < length:
            body += c.recv(4096)
        marked = action == 'vm.resume' and os.path.lexists(os.path.join(inst, 'state', 'saved'))
        log(action + (' of a state still marked' if marked else ''))
        status = '204 No Content'
        if action == 'vm.resume' and restoring and mode() == 'resume-fails':
            status = '500 Internal Server Error'
        if action == 'vm.snapshot':
            dest = json.loads(body)['destination_url'][len('file://'):]
            if mode() == 'snapshot-fails':
                open(os.path.join(dest, 'memory-ranges'), 'w').write('half')
                status = '500 Internal Server Error'
            else:
                for name in ['config.json', 'state.json', 'memory-ranges']:
                    open(os.path.join(dest, name), 'w').write('whole')
        c.sendall(('HTTP/1.1 ' + status + '\r\nContent-Length: 0\r\nConnection: close\r\n\r\n').encode())
        c.close()
        if action == 'vmm.shutdown':
            os._exit(0)
def fill():
    n = 0
    while True:
        open(os.path.join(inst, 'state', 'more-%d' % n), 'w').close()
        n += 1
if mode() == 'fills':
    threading.Thread(target=fill, daemon=True).start()
threading.Thread(target=serve_guest, daemon=True).start()
serve_api()
"#;

    /// A stand-in for virtiofsd: makes its socket's file, logs that it
    /// started, and waits to be killed. Where `<instance>/fsd-swaps` names a
    /// folder, `tmp` is a link to it first: what a VMM would do, were it let.
    #[cfg(target_os = "linux")]
    const FAKE_FSD: &str = r#"#!/bin/sh
for a in "$@"; do
  case "$a" in
    --probe-only) exit 0 ;;
    --version) echo "virtiofsd 1.15.0"; exit 0 ;;
    --socket-path=*) sock="${a#--socket-path=}" ;;
  esac
done
at="$(dirname "$sock")"
echo started >> "$at/fsd-starts"
env > "$at/fsd-env"
printf '%s\n' "$@" > "$at/fsd-args"
if [ -e "$at/fsd-swaps" ]; then
  mv "$at/tmp" "$at/aside" && ln -s "$(cat "$at/fsd-swaps")" "$at/tmp" && rm "$at/fsd-swaps"
fi
: > "$sock"
exec sleep 3600
"#;

    /// Writes an executable script, and waits until it can run: another
    /// test's child forked while it was open for writing holds it until it
    /// execs ("text file busy").
    #[cfg(target_os = "linux")]
    fn script(path: &Path, body: &str) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::write(path, body).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
        for _ in 0..500 {
            match std::process::Command::new(path).arg("--probe-only").output() {
                Err(err) if err.raw_os_error() == Some(libc::ETXTBSY) => std::thread::sleep(std::time::Duration::from_millis(10)),
                _ => break,
            }
        }
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn python() -> Option<PathBuf> {
        find_program("python3", None)
    }

    /// A VM folder with a fake VMM and file server, and one share.
    #[cfg(target_os = "linux")]
    fn fake_world() -> Option<(PathBuf, LinuxDriver, BootSpec)> {
        let python = python().filter(|_| can_seal())?;
        let dir = PathBuf::from("/tmp").join(format!("pl-{}", &uuid::Uuid::new_v4().simple().to_string()[..10]));
        let instance = dir.join("i");
        std::fs::create_dir_all(instance.join("state")).unwrap();
        std::fs::create_dir_all(dir.join("share")).unwrap();
        // One file, as cloud-hypervisor is: all else in here is out of its reach.
        script(&dir.join("ch"), &format!("#!{}\n{FAKE_CH}", python.display()));
        script(&dir.join("fsd"), FAKE_FSD);
        let driver = LinuxDriver::with(dir.join("kvm"), Some(dir.join("ch")), Some(dir.join("fsd"))).with_restore_probe(std::time::Duration::from_millis(800));
        let spec = BootSpec {
            id: "vm-fake".into(),
            instance: instance.clone(),
            guest_socket: instance.join("guest.sock"),
            pids: dir.join("meta/vm-fake.pids"),
            kernel: dir.join("vmlinux"),
            kernel_format: None,
            initrd: None,
            rootfs: dir.join("rootfs.img"),
            overlay: instance.join("overlay.img"),
            cmdline: "console=hvc0".into(),
            cpus: 1,
            memory_mb: 512,
            shares: vec![super::super::driver::Share { tag: "work0".into(), path: dir.join("share"), read_only: false }],
            state: instance.join("state"),
            console_log: instance.join("console.log"),
            network: None,
        };
        Some((dir, driver, spec))
    }

    #[cfg(target_os = "linux")]
    fn servers_of(spec: &BootSpec) -> Servers {
        Servers { daemons: Vec::new(), record: Record::begin(&spec.pids).unwrap(), killed: false }
    }

    #[cfg(target_os = "linux")]
    fn calls(spec: &BootSpec) -> Vec<String> {
        std::fs::read_to_string(spec.instance.join("fake-calls")).unwrap_or_default().lines().map(str::to_owned).collect()
    }

    #[cfg(target_os = "linux")]
    fn fsd_starts(spec: &BootSpec) -> usize {
        std::fs::read_to_string(spec.instance.join("fsd-starts")).unwrap_or_default().lines().count()
    }

    #[cfg(target_os = "linux")]
    fn state_files(spec: &BootSpec) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(&spec.state).map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
        names.sort();
        names
    }

    /// Sleeps the VM the way the manager does: the state marked saved only
    /// once the save worked.
    #[cfg(target_os = "linux")]
    async fn sleep_saved(running: Box<dyn Running>, spec: &BootSpec) {
        running.save().await.unwrap();
        super::super::driver::mark_saved(&spec.state).unwrap();
        assert!(spec.has_state());
    }

    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_restore_that_fails_or_wedges_cleans_up_and_boots_cold_in_the_same_call() {
        let Some((dir, driver, spec)) = fake_world() else {
            eprintln!("python3 is not installed: the fake cloud-hypervisor cannot run");
            return;
        };
        // Cold, answered by the probe; then a save that worked.
        let running = driver.boot(&spec).await.unwrap();
        assert!(!running.restored());
        assert_eq!(calls(&spec), ["boot", "ping"]);
        assert_eq!(fsd_starts(&spec), 1);
        sleep_saved(running, &spec).await;
        assert_eq!(state_files(&spec), ["config.json", "folders", "memory-ranges", "saved", "state.json"]);

        // A good restore: resumed, and its guest answers.
        std::fs::write(spec.instance.join("fake-calls"), "").unwrap();
        let running = driver.boot(&spec).await.unwrap();
        assert!(running.restored());
        assert_eq!(calls(&spec), ["restore", "vm.resume", "ping"]);
        sleep_saved(running, &spec).await;

        for mode in ["restore-exits", "resume-fails", "wedged"] {
            std::fs::write(spec.instance.join("fake-mode"), mode).unwrap();
            std::fs::write(spec.instance.join("fake-calls"), "").unwrap();
            let before = fsd_starts(&spec);
            let started = std::time::Instant::now();
            let running = driver.boot(&spec).await.unwrap_or_else(|err| panic!("{mode}: {err:#}"));
            assert!(!running.restored(), "{mode}: booted cold");
            let said = calls(&spec);
            assert_eq!(said.first().map(String::as_str), Some("restore"), "{mode}: {said:?}");
            assert_eq!(&said[said.len() - 2..], ["boot", "ping"], "{mode}: then cold, in the same call: {said:?}");
            // The broken state is gone; the file servers started again.
            assert!(!spec.has_state(), "{mode}");
            assert!(state_files(&spec).is_empty(), "{mode}: {:?}", state_files(&spec));
            assert_eq!(fsd_starts(&spec), before + 2, "{mode}: one for the restore, one again for the cold boot");
            assert!(started.elapsed() < std::time::Duration::from_secs(10), "{mode}: {:?}", started.elapsed());
            std::fs::remove_file(spec.instance.join("fake-mode")).unwrap();
            sleep_saved(running, &spec).await;
        }

        // cloud-hypervisor cannot even be started (gone, for now): nothing
        // ran, so the saved state is kept whole for the next wake.
        let before = state_files(&spec);
        let missing = LinuxDriver::with(dir.join("kvm"), Some(dir.join("no-such-ch")), Some(dir.join("fsd")));
        let err = missing.boot(&spec).await.err().expect("no VMM to start");
        assert!(err.is::<super::super::driver::NothingRan>(), "{err:#}");
        assert!(spec.has_state());
        assert_eq!(state_files(&spec), before);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// No word from either program is no word of its version: with a state to
    /// restore the wake fails and the state is there for the next one; with none
    /// the VM boots, and is not saved.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_saved_state_outlives_a_file_server_that_is_not_there_and_a_program_too_slow_to_say_its_version() {
        let Some((dir, driver, spec)) = fake_world() else {
            eprintln!("SKIPPED: python3 or Landlock is not here: the fake cloud-hypervisor cannot run");
            return;
        };
        let slow = |name: &str| {
            let at = dir.join(format!("slow-{name}"));
            script(&at, &format!("#!/bin/sh\n[ \"$1\" = --probe-only ] && exit\nfor arg; do [ \"$arg\" = --version ] && exec sleep 60; done\nexec {} \"$@\"\n", dir.join(name).display()));
            Some(at)
        };
        // As one killed for want of memory, or with a library missing.
        let fails = |name: &str| {
            let at = dir.join(format!("fails-{name}"));
            script(&at, "#!/bin/sh\n[ \"$1\" = --probe-only ] && exit\nexit 127\n");
            Some(at)
        };
        let with = |vmm: Option<PathBuf>, server: Option<PathBuf>| LinuxDriver::with(dir.join("kvm"), vmm, server).with_version_within(std::time::Duration::from_millis(500));
        let (ch, fsd) = (Some(dir.join("ch")), Some(dir.join("fsd")));
        sleep_saved(driver.boot(&spec).await.unwrap(), &spec).await;
        let before = state_files(&spec);
        std::fs::write(spec.instance.join("fake-calls"), "").unwrap();
        let broken = [
            ("no VMM found", with(None, fsd.clone())),
            ("no file server found", with(ch.clone(), None)),
            ("a file server gone since it was found", with(ch.clone(), Some(dir.join("no-such-fsd")))),
            ("a slow file server", with(ch.clone(), slow("fsd"))),
            ("a file server that fails", with(ch.clone(), fails("fsd"))),
            ("a VMM that fails", with(fails("ch"), fsd.clone())),
        ];
        for (what, broken) in broken {
            let err = broken.boot(&spec).await.err().unwrap_or_else(|| panic!("{what}: booted"));
            assert!(err.is::<super::super::driver::NothingRan>(), "{what}: {err:#}");
            assert!(calls(&spec).is_empty(), "{what}: {:?}", calls(&spec));
            assert!(spec.has_state(), "{what}");
            assert_eq!(state_files(&spec), before, "{what}");
        }
        // The file servers not started, with no VMM run yet.
        std::fs::rename(dir.join("share"), dir.join("away")).unwrap();
        let err = driver.boot(&spec).await.err().expect("nothing to share");
        assert!(err.is::<super::super::driver::NothingRan>() && calls(&spec).is_empty(), "{err:#}");
        assert_eq!(state_files(&spec), before);
        std::fs::rename(dir.join("away"), dir.join("share")).unwrap();
        let running = driver.boot(&spec).await.unwrap();
        assert!(running.restored(), "as good as it was");
        sleep_saved(running, &spec).await;
        // One that is never tried is not waited for.
        std::fs::remove_file(spec.state.join(FOLDERS)).unwrap();
        for what in ["a state no longer used", "no state"] {
            let running = with(ch.clone(), slow("fsd")).boot(&spec).await.unwrap_or_else(|err| panic!("{what}: {err:#}"));
            assert!(!running.restored() && !running.can_save(), "{what}");
            running.stop().await.unwrap();
            assert!(state_files(&spec).is_empty(), "{what}");
        }
        // And the VMM as the file server.
        sleep_saved(driver.boot(&spec).await.unwrap(), &spec).await;
        let err = with(slow("ch"), fsd).boot(&spec).await.err().expect("no word from the VMM");
        assert!(err.is::<super::super::driver::NothingRan>() && spec.has_state(), "{err:#}");
        assert_eq!(state_files(&spec), before);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A virtiofsd that cannot hold a share to reading is none, to the probe and to a
    /// boot with such a share, which then starts nothing and keeps a saved state. So is
    /// one that says its version as no such one does; one that fails is not.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_virtiofsd_from_before_read_only_shares_runs_no_vm() {
        let Some((dir, driver, mut spec)) = fake_world() else {
            eprintln!("SKIPPED: python3 or Landlock is not here: the fake cloud-hypervisor cannot run");
            return;
        };
        std::fs::write(dir.join("kvm"), b"").unwrap();
        let fsd = std::fs::read_to_string(dir.join("fsd")).unwrap();
        let install = |said: &str| script(&dir.join("fsd"), &fsd.replace("virtiofsd 1.15.0", said));
        let qemus = "virtiofsd version 7.2.0 (Debian 1:7.2+dfsg-7+deb12u13)";
        for (said, may) in [
            ("virtiofsd 1.10.0", false),
            ("virtiofsd 1.12.0", false),
            ("virtiofsd 1.13.0", true),
            ("virtiofsd 1.14.0-dev", true),
            ("virtiofsd 2.0.0", true),
            ("virtiofsd backend 1.6.1", false),
            (qemus, false),
            ("virtiofsd", false),
            ("", false),
        ] {
            install(said);
            assert_eq!(driver.probe().await.reason.as_deref(), (!may).then_some(NO_SHARING), "{said:?}");
        }
        script(&dir.join("fsd"), "#!/bin/sh\n[ \"$1\" = --probe-only ] && exit\necho 'virtiofsd 1.10.0'; exit 1\n");
        assert!(driver.probe().await.available, "one that fails says nothing");
        install("virtiofsd 1.15.0");
        spec.shares.push(super::super::driver::Share { tag: "work1".into(), path: dir.join("share"), read_only: true });
        sleep_saved(driver.boot(&spec).await.unwrap(), &spec).await;
        let (before, started) = (state_files(&spec), fsd_starts(&spec));
        for (said, named) in [("virtiofsd 1.12.0", "virtiofsd 1.12 "), ("virtiofsd backend 1.6.1", "virtiofsd 1.6 "), (qemus, qemus), ("", "\"\"")] {
            install(said);
            let err = driver.boot(&spec).await.err().unwrap_or_else(|| panic!("{said:?}: booted"));
            assert!(err.is::<super::super::driver::NothingRan>(), "{said:?}: {err:#}");
            assert!([named, "1.13.0"].iter().all(|version| err.to_string().contains(version)), "{said:?}: {err:#}");
            assert_eq!((state_files(&spec), fsd_starts(&spec)), (before.clone(), started), "{said:?}");
        }
        // With nothing shared to be read alone, there is nothing for it to hold.
        spec.shares.pop();
        install("virtiofsd backend 1.6.1");
        driver.boot(&spec).await.unwrap().stop().await.unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The file server of each share that is only read, and no other, is held to its
    /// files' modes; as root in its own namespace where it is a user's, or it would
    /// not be.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn what_is_only_read_is_served_without_the_right_to_pass_over_its_modes() {
        assert_eq!(held_to_modes(0, 0), ["--modcaps=-dac_override"]);
        assert_eq!(held_to_modes(1000, 100), ["--modcaps=-dac_override", "--uid-map=:0:1000:1:", "--gid-map=:0:100:1:"]);
        let Some((dir, driver, mut spec)) = fake_world() else {
            eprintln!("SKIPPED: python3 or Landlock is not here: the fake cloud-hypervisor cannot run");
            return;
        };
        // SAFETY: both only read this process's ids.
        let own = held_to_modes(unsafe { libc::geteuid() }, unsafe { libc::getegid() });
        for (tag, read_only, held) in [("work1", false, vec![]), ("work2", true, own.clone()), (super::super::layer::TAG, true, own)] {
            // The last one started is the one whose arguments are kept.
            spec.shares.push(super::super::driver::Share { tag: tag.into(), path: dir.join("share"), read_only });
            driver.boot(&spec).await.unwrap().stop().await.unwrap();
            let args = std::fs::read_to_string(spec.instance.join("fsd-args")).unwrap();
            assert_eq!(args.lines().any(|arg| arg == "--readonly"), read_only, "{tag}: {args}");
            let given: Vec<&str> = args.lines().filter(|arg| ["--modcaps", "--uid-map", "--gid-map"].iter().any(|name| arg.starts_with(name))).collect();
            assert_eq!(given, held, "{tag}: {args}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A VMM that was not seen to end may yet write its state: it gets no mark of
    /// what it holds, and a wake does not restore it.
    #[cfg(unix)]
    #[test]
    fn a_state_is_marked_only_once_its_vmm_has_ended() {
        let state = std::env::temp_dir().join(format!("pill-settle-{}", uuid::Uuid::new_v4().simple())).join("state");
        for (folders, ended, marked) in [(true, true, true), (true, false, false), (false, true, false)] {
            std::fs::create_dir_all(&state).unwrap();
            std::fs::write(state.join("state.json"), "whole").unwrap();
            settle(Ok(()), &state, folders, ended).unwrap();
            assert_eq!(state.join(FOLDERS).exists(), marked, "folders {folders}, ended {ended}");
            assert!(state.join("state.json").exists());
            // One that failed leaves nothing of it, whatever became of its VMM.
            assert!(settle(Err(anyhow::anyhow!("no")), &state, folders, ended).is_err());
            assert_eq!(std::fs::read_dir(&state).unwrap().count(), 0, "folders {folders}, ended {ended}");
        }
        let _ = std::fs::remove_dir_all(state.parent().unwrap());
    }

    /// A VM with a shared folder is saved, its file servers told to hold each file
    /// to being the one it was, only by versions that keep what those know. Any
    /// other says it is not to be saved, and a state there is of one (an earlier
    /// node's, or of versions no longer here) is dropped untried, by a cold boot
    /// with one set of file servers.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_vm_with_a_shared_folder_is_saved_only_where_what_it_knows_of_it_is_kept() {
        let Some((dir, driver, spec)) = fake_world() else {
            eprintln!("SKIPPED: python3 or Landlock is not here: the fake cloud-hypervisor cannot run");
            return;
        };
        let (ch, fsd) = (std::fs::read_to_string(dir.join("ch")).unwrap(), std::fs::read_to_string(dir.join("fsd")).unwrap());
        let install = |vmm: &str, server: &str| {
            script(&dir.join("ch"), &ch.replace("v55.0", vmm));
            script(&dir.join("fsd"), &fsd.replace("1.15.0", server));
        };
        let verifies = || std::fs::read_to_string(spec.instance.join("fsd-args")).unwrap().lines().any(|arg| arg == "--migration-verify-handles");
        let boots_cold = async |why: &str| {
            std::fs::write(spec.instance.join("fake-calls"), "").unwrap();
            let before = fsd_starts(&spec);
            let running = driver.boot(&spec).await.unwrap();
            assert!(!running.restored(), "{why}");
            assert_eq!(calls(&spec), ["boot", "ping"], "{why}: no restore was tried");
            assert!(state_files(&spec).is_empty(), "{why}: {:?}", state_files(&spec));
            assert_eq!(fsd_starts(&spec), before + 1, "{why}");
            running
        };
        let running = boots_cold("nothing saved").await;
        assert!(running.can_save() && verifies());
        sleep_saved(running, &spec).await;
        let running = driver.boot(&spec).await.unwrap();
        assert!(running.restored() && running.can_save() && verifies(), "and the next save is as good");
        sleep_saved(running, &spec).await;
        // Its mark gone, as in a state an earlier node saved.
        std::fs::remove_file(spec.state.join(FOLDERS)).unwrap();
        let running = boots_cold("saved by an earlier node").await;
        sleep_saved(running, &spec).await;
        // Either of them older by the time it wakes.
        for (vmm, server) in [("v51.1", "1.15.0"), ("v55.0", "1.10.0")] {
            install(vmm, server);
            let running = boots_cold(vmm).await;
            assert!(!running.can_save() && !verifies(), "{vmm} with {server}");
            running.stop().await.unwrap();
            install("v55.0", "1.15.0");
            sleep_saved(driver.boot(&spec).await.unwrap(), &spec).await;
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn what_a_guest_knows_of_its_folders_is_kept_from_these_versions_on() {
        for (vmm, server, keeps) in [("v52.0", "1.14.0", true), ("v55.0", "1.15.0", true), ("v51.1", "1.15.0", false), ("v55.0", "1.13.3", false), ("v55.0", "1.10.0", false)] {
            let (vmm, server) = (version_in(&format!("cloud-hypervisor {vmm}\n")).unwrap(), fsd_version_in(&format!("virtiofsd {server}\n")).unwrap());
            assert_eq!(keeps_folders(Some(vmm), Some(server)), keeps, "{vmm:?} with {server:?}");
            assert!(!keeps_folders(None, Some(server)) && !keeps_folders(Some(vmm), None));
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_disk_is_said_to_be_raw_to_each_version_that_takes_the_word() {
        for (said, version, takes) in [
            ("cloud-hypervisor v45.0\n", Some((45, 0)), false),
            ("cloud-hypervisor v50.0", Some((50, 0)), false),
            ("cloud-hypervisor v50.0-12-gabc-dirty", Some((50, 0)), false),
            ("cloud-hypervisor v50.1", Some((50, 1)), true),
            ("cloud-hypervisor 50.2.0", Some((50, 2)), true),
            ("cloud-hypervisor v51.0", Some((51, 0)), true),
            ("cloud-hypervisor v55.0", Some((55, 0)), true),
            ("cloud-hypervisor v100.0", Some((100, 0)), true),
            // Not known: never left to guess at what the guest wrote.
            ("cloud-hypervisor nightly", None, true),
            ("cloud-hypervisor", None, true),
            ("", None, true),
        ] {
            assert_eq!(version_in(said), version, "{said:?}");
            assert_eq!(takes_image_type(version), takes, "{said:?}");
        }
    }

    /// Both disks, of a VMM as it says its version is at that boot.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn both_disks_are_said_to_be_raw_where_the_vmm_takes_it() {
        let Some((dir, driver, spec)) = fake_world() else {
            eprintln!("SKIPPED: python3 or Landlock is not here: the fake cloud-hypervisor cannot run");
            return;
        };
        let ch = std::fs::read_to_string(dir.join("ch")).unwrap();
        for (version, raw) in [("v50.0", ""), ("v55.0", ",image_type=raw"), ("no version", ",image_type=raw")] {
            script(&dir.join("ch"), &ch.replace("v55.0", version));
            driver.boot(&spec).await.unwrap().stop().await.unwrap();
            let args = std::fs::read_to_string(spec.instance.join("fake-args")).unwrap();
            let disks: Vec<&str> = args.lines().skip_while(|arg| *arg != "--disk").skip(1).take(2).collect();
            assert_eq!(disks, [format!("path={},readonly=on{raw}", spec.rootfs.display()), format!("path={}{raw}", spec.overlay.display())], "{version}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A guest that broke out into cloud-hypervisor has its VM's folder and the
    /// image, and nothing else: not what the node keeps of its VMs, no other VM,
    /// no file of the person's, not even the shared folder (virtiofsd's alone).
    /// So too when it is restored, from a state the last one wrote. Nor does it
    /// put in its folder what would lead the node or a file server elsewhere,
    /// reach any network, or start a process that would outlive it.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_vmm_reaches_its_vms_folder_and_the_image_and_nothing_else() {
        let Some((dir, driver, spec)) = fake_world() else {
            eprintln!("SKIPPED: python3 or Landlock is not here: the fake cloud-hypervisor cannot run");
            return;
        };
        for folder in ["meta", "other", "i/tmp"] {
            std::fs::create_dir_all(dir.join(folder)).unwrap();
        }
        for file in ["meta/vm-fake.json", "other/overlay.img", "share/mine", "secret", "rootfs.img", "vmlinux"] {
            std::fs::write(dir.join(file), "kept").unwrap();
        }
        std::os::unix::fs::symlink(dir.join("secret"), spec.instance.join("led")).unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let at = |name: &str| dir.join(name).display().to_string();
        let mut refused: Vec<String> = ["read secret", "write secret", "read i/led", "write i/led", "link secret", "list meta", "read meta/vm-fake.json", "write meta/vm-fake.json", "write meta/vm-new.json", "read meta/vm-fake.pids", "write meta/vm-fake.pids", "write other/overlay.img", "read share/mine", "write share/new", "write rootfs.img", "write vmlinux", "write ch", "run i/program", "truncate secret", "truncate rootfs.img", "symlink i/linked", "mkdir i/new", "fifo i/pipe", "move i/tmp", "move i/state"]
            .iter()
            .map(|tried| tried.split_once(' ').map(|(how, what)| format!("{how} {}", at(what))).unwrap())
            .collect();
        // A child of its own, there for longer than the test.
        refused.extend([format!("tcp {port}"), format!("udp {port}"), "fork 60".to_owned()]);
        let done: Vec<String> = [("read", "rootfs.img"), ("read", "vmlinux"), ("write", "i/overlay.img"), ("write", "i/state/new")].iter().map(|(how, what)| format!("{how} {}", at(what))).collect();
        std::fs::write(spec.instance.join("fake-tries"), [refused.clone(), done.clone()].concat().join("\n")).unwrap();
        let expected: Vec<String> = refused.iter().map(|tried| format!("{tried} refused")).chain(done.iter().map(|tried| format!("{tried} done"))).collect();
        let tried = || std::fs::read_to_string(spec.instance.join("fake-tried")).unwrap().lines().map(str::to_owned).collect::<Vec<_>>();
        let running = driver.boot(&spec).await.unwrap();
        assert_eq!(tried(), expected, "booted cold");
        sleep_saved(running, &spec).await;
        std::fs::remove_file(spec.instance.join("fake-tried")).unwrap();
        let running = driver.boot(&spec).await.unwrap();
        assert!(running.restored());
        assert_eq!(tried(), expected, "restored");
        running.stop().await.unwrap();
        for file in ["meta/vm-fake.json", "other/overlay.img", "share/mine", "secret", "rootfs.img"] {
            assert_eq!(std::fs::read_to_string(dir.join(file)).unwrap(), "kept", "{file}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// By the time a restore failed, a VMM has run that may write the VM's folder.
    /// Whatever put a link where `tmp` was by then, no file server is started to
    /// share what it leads to: the VM does not boot.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_restore_that_failed_with_tmp_swapped_shares_nothing_it_leads_to() {
        let Some((dir, driver, mut spec)) = fake_world() else {
            eprintln!("SKIPPED: python3 or Landlock is not here: the fake cloud-hypervisor cannot run");
            return;
        };
        let (tmp, outside) = (spec.instance.join("tmp"), dir.join("share"));
        std::fs::create_dir_all(&tmp).unwrap();
        spec.shares[0].path = tmp.clone();
        let running = driver.boot(&spec).await.unwrap();
        sleep_saved(running, &spec).await;
        std::fs::write(spec.instance.join("fake-mode"), "restore-exits").unwrap();
        std::fs::write(spec.instance.join("fsd-swaps"), outside.to_str().unwrap()).unwrap();
        let before = fsd_starts(&spec);
        let err = driver.boot(&spec).await.err().expect("it is not booted");
        assert!(err.to_string().contains("was put in place of what this VM keeps there"), "{err:#}");
        assert_eq!(std::fs::read_link(&tmp).unwrap(), outside, "it was swapped");
        assert_eq!(fsd_starts(&spec), before + 1, "the restore's, and none after it");
        assert_eq!(calls(&spec).last().map(String::as_str), Some("restore"), "nor a VMM");
        // Nor is one ever started on a link, whoever asks.
        let err = servers_of(&spec).start(&dir.join("fsd"), &spec, false).await.expect_err("a link is not shared");
        assert!(err.to_string().contains("is a link, or no folder"), "{err:#}");
        assert_eq!(fsd_starts(&spec), before + 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A folder where a socket or a pidfile goes holds no boot up.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn folders_left_where_a_vms_sockets_go_are_cleared_as_it_boots() {
        let Some((dir, driver, spec)) = fake_world() else {
            eprintln!("SKIPPED: python3 or Landlock is not here: the fake cloud-hypervisor cannot run");
            return;
        };
        for name in ["api.sock", "vsock.sock", "fs0.sock", "fs0.sock.pid", VMM_PID, FSD_PID] {
            std::fs::create_dir_all(spec.instance.join(name).join("in")).unwrap();
        }
        let running = driver.boot(&spec).await.unwrap();
        for name in [VMM_PID, FSD_PID, "fs0.sock.pid"] {
            assert!(!spec.instance.join(name).exists(), "{name}");
        }
        let named = || Record::read(&spec.pids).unwrap().unwrap().named();
        assert_eq!((named().0.len(), named().1.len()), (1, 1));
        running.stop().await.unwrap();
        assert_eq!(named(), (vec![], vec![]));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What the node was started with (its keys, where its user's agents listen)
    /// is told to neither the VMM nor a file server.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_vmm_and_a_file_server_are_told_none_of_the_nodes_variables() {
        let Some((dir, driver, spec)) = fake_world() else {
            eprintln!("SKIPPED: python3 or Landlock is not here: the fake cloud-hypervisor cannot run");
            return;
        };
        // One every test has, standing in for a secret.
        const MINE: &str = "CARGO_MANIFEST_DIR";
        assert!(std::env::var_os(MINE).is_some());
        let running = driver.boot(&spec).await.unwrap();
        for file in ["fake-env", "fsd-env"] {
            let told = std::fs::read_to_string(spec.instance.join(file)).unwrap();
            let names: Vec<&str> = told.lines().filter_map(|line| line.split('=').next()).collect();
            assert!(names.contains(&"PATH") && !names.contains(&MINE), "{file}: {names:?}");
        }
        running.stop().await.unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_snapshot_that_fails_or_was_cut_short_leaves_nothing_to_restore() {
        let Some((dir, driver, spec)) = fake_world() else {
            eprintln!("python3 is not installed: the fake cloud-hypervisor cannot run");
            return;
        };
        let running = driver.boot(&spec).await.unwrap();
        // An old state from before, marked: cleared before the new save.
        std::fs::write(spec.state.join("old"), b"stale").unwrap();
        std::fs::write(spec.instance.join("fake-mode"), "snapshot-fails").unwrap();
        assert!(running.save().await.is_err());
        assert!(state_files(&spec).is_empty(), "{:?}", state_files(&spec));
        assert!(!spec.has_state());
        // A save cut short (a node killed mid-snapshot): files, no mark. The
        // next boot is cold, and removes them.
        std::fs::remove_file(spec.instance.join("fake-mode")).unwrap();
        std::fs::write(spec.state.join("memory-ranges"), b"half").unwrap();
        std::fs::write(spec.instance.join("fake-calls"), "").unwrap();
        let running = driver.boot(&spec).await.unwrap();
        assert!(!running.restored());
        assert_eq!(calls(&spec), ["boot", "ping"]);
        assert!(state_files(&spec).is_empty());
        running.stop().await.unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A VMM that goes on making files where its state is to be saved: the save
    /// fails, soon; the VMM is ended, and what it made goes after that.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_vmm_that_fills_its_state_fails_the_save_and_leaves_nothing() {
        let Some((dir, driver, spec)) = fake_world() else {
            eprintln!("python3 is not installed: the fake cloud-hypervisor cannot run");
            return;
        };
        std::fs::write(spec.instance.join("fake-mode"), "fills").unwrap();
        let running = driver.boot(&spec).await.unwrap();
        while state_files(&spec).len() < 2000 {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        let saved = tokio::time::timeout(std::time::Duration::from_secs(20), tokio::spawn(running.save())).await.expect("the save was held up").unwrap();
        assert!(saved.is_err());
        assert!(!calls(&spec).iter().any(|call| call == "vm.snapshot"), "{:?}", calls(&spec));
        assert!(state_files(&spec).is_empty(), "{} left", state_files(&spec).len());
        assert_eq!(Record::read(&spec.pids).unwrap().unwrap().named(), (vec![], vec![]), "it ended");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What the last run left of a VM's VMM or file server runs beside no later boot,
    /// its first thread ended or not: it is stopped, and the saved state restored. One
    /// that does not end (a thread of it is still in the kernel, its command line gone
    /// already) is not booted beside, and the state is kept for the wake after it has.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_vm_is_not_booted_beside_its_last_vmm() {
        let Some((dir, driver, spec)) = fake_world() else {
            eprintln!("python3 is not installed: the fake cloud-hypervisor cannot run");
            return;
        };
        sleep_saved(driver.boot(&spec).await.unwrap(), &spec).await;
        let before = state_files(&spec);
        let runs = "import threading, time; time.sleep(60)".to_owned();
        let ends = first_thread_ends();
        let started = |code: &str, named: bool| {
            let mut last = std::process::Command::new(python().unwrap());
            last.arg("-c").arg(code);
            if named {
                last.arg(spec.instance.join("api.sock"));
            }
            last.spawn().unwrap()
        };
        for (what, name, code, named) in [
            ("running", VMM_PID, &runs, true),
            ("its first thread ended", VMM_PID, &ends, true),
            ("ending", VMM_PID, &ends, false),
            ("a file server running", FSD_PID, &runs, true),
            ("a file server ending", FSD_PID, &ends, false),
        ] {
            // As a node from before the record left it.
            std::fs::remove_file(&spec.pids).unwrap();
            std::fs::write(spec.instance.join("fake-calls"), "").unwrap();
            let pidfile = spec.instance.join(name);
            let mut last = started(code, named);
            let ready = std::time::Instant::now();
            while ours(last.id(), &spec.instance) != named || (code == &ends && !first_thread_ended(last.id())) {
                assert!(ready.elapsed() < std::time::Duration::from_secs(10), "{what}");
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            name_in(&pidfile, &[last.id()]);
            let booted = driver.boot(&spec).await;
            if named {
                let running = booted.unwrap_or_else(|err| panic!("{what}: {err:#}"));
                assert!(running.restored() && !still_there(last.id(), &spec.instance), "{what}");
                last.wait().unwrap();
                sleep_saved(running, &spec).await;
                continue;
            }
            let err = booted.err().unwrap_or_else(|| panic!("{what}: booted beside it"));
            assert!(err.is::<super::super::driver::NothingRan>(), "{what}: {err:#}");
            assert!(calls(&spec).is_empty(), "{what}: {:?}", calls(&spec));
            assert_eq!(pids_in(&spec.instance, name), [last.id()], "{what}: still named for the next");
            assert_eq!(state_files(&spec), before, "{what}");
            last.kill().unwrap();
            // Ended, and waited for by nobody yet: it holds nothing.
            let ended = std::time::Instant::now();
            while still_there(last.id(), &spec.instance) {
                assert!(ended.elapsed() < std::time::Duration::from_secs(10), "{what}");
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            assert!(Path::new(&format!("/proc/{}", last.id())).exists(), "{what}: not waited for");
            let _ = last.wait();
            sleep_saved(driver.boot(&spec).await.unwrap(), &spec).await;
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A process that is killed and does not end while its tracer, the second, is there:
    /// it is held on its way out, as one in the kernel is. `None` where no process may
    /// trace another.
    #[cfg(target_os = "linux")]
    pub(in crate::vm) async fn one_that_will_not_end() -> Option<(Child, Child)> {
        let python = python()?;
        let run = |code: &str, arg: String| Command::new(&python).arg("-c").arg(code).arg(arg).stdout(Stdio::piped()).kill_on_drop(true).spawn().unwrap();
        let said = |child: &mut Child| {
            let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
            async move { lines.next_line().await.unwrap().unwrap_or_default() }
        };
        // Lets any process trace it (`PR_SET_PTRACER`), where only a parent may.
        let mut held = run("import ctypes, time; ctypes.CDLL(None).prctl(0x59616d61, ctypes.c_ulong(-1), 0, 0, 0); print('up', flush=True); time.sleep(60)", String::new());
        assert_eq!(said(&mut held).await, "up");
        // `PTRACE_SEIZE` with `PTRACE_O_TRACEEXIT`.
        let traces = "import ctypes, sys, time; l = ctypes.CDLL(None); l.ptrace.argtypes = [ctypes.c_long, ctypes.c_long, ctypes.c_void_p, ctypes.c_void_p]; print(l.ptrace(0x4206, int(sys.argv[1]), None, 0x40), flush=True); time.sleep(60)";
        let mut tracer = run(traces, held.id().unwrap().to_string());
        if said(&mut tracer).await != "0" {
            eprintln!("SKIPPED: no process may trace another here");
            return None;
        }
        Some((held, tracer))
    }

    /// A VM's end forgets its file servers only once each of them has ended, and none is
    /// started beside one that has not.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_file_server_that_does_not_end_is_still_named_once_its_vm_has() {
        let (Some((dir, driver, spec)), Some((held, mut tracer))) = (fake_world(), one_that_will_not_end().await) else { return };
        let vm = |daemons: Vec<Child>| {
            let mut servers = servers_of(&spec);
            let ended = Command::new("true").spawn().unwrap();
            servers.record.vmm(&ended).unwrap();
            daemons.iter().for_each(|daemon| servers.record.server(daemon).unwrap());
            servers.daemons = daemons;
            let at = |name: &str| spec.instance.join(name);
            LinuxVm { child: Mutex::new(Some(ended)), servers: tokio::sync::Mutex::new(servers), api: at("api.sock"), vsock: at("vsock.sock"), state: at("state"), memory_mb: 512, restored: false, folders: true, can_save: false }
        };
        let named = || Record::read(&spec.pids).unwrap().unwrap().named();
        let other = || Command::new("sleep").arg("60").kill_on_drop(true).spawn().unwrap();
        let of_held = Proc::of(held.id().unwrap()).unwrap();
        assert!(vm(vec![held, other()]).end().await, "the VMM ended");
        assert_eq!(named(), (vec![], vec![of_held]));
        assert_eq!(reap(&spec.instance, &spec.pids, REAP_STALE), Some(Reaped { killed: 1, left: 1 }), "nor by the node's next start");
        assert_eq!(named(), (vec![], vec![of_held]));
        let err = driver.boot(&spec).await.err().expect("not beside it");
        assert!(err.is::<super::super::driver::NothingRan>() && fsd_starts(&spec) == 0 && calls(&spec).is_empty(), "{err:#}");
        // Let go of, it ends.
        tracer.kill().await.unwrap();
        driver.boot(&spec).await.unwrap().stop().await.unwrap();
        assert!(vm(vec![other(), other()]).end().await);
        assert_eq!(named(), (vec![], vec![]));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// File servers dropped before they were stopped hold up whoever drops them for less
    /// long than a stop does, and not at all once they were killed.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn file_servers_that_are_dropped_hold_nobody_up_for_long() {
        use super::super::pids::tests::LATE;
        const NEVER: std::time::Duration = std::time::Duration::from_secs(60);
        let Some((dir, _, spec)) = fake_world() else { return };
        let of = |daemon: Child| {
            let mut servers = servers_of(&spec);
            servers.record.server(&daemon).unwrap();
            servers.daemons.push(daemon);
            servers
        };
        // (Any of some: a busy machine may hold up each.)
        let in_time = (0..5).any(|_| {
            let servers = of(Command::new("sleep").arg("60").spawn().unwrap());
            let named = servers.record.named().1;
            LATE.set(Some(NEVER));
            let began = std::time::Instant::now();
            drop(servers);
            let took = began.elapsed();
            assert!(LATE.take().is_none(), "the premise: it was to stop");
            assert_eq!(pids::wait(named, std::time::Duration::from_secs(10)), [], "it was killed");
            took < pids::STOPS_WITHIN
        });
        assert!(in_time);
        let Some((held, mut tracer)) = one_that_will_not_end().await else { return };
        let mut servers = of(held);
        let given_up = tokio::time::timeout(std::time::Duration::from_millis(50), servers.stop()).await;
        assert!(given_up.is_err() && !servers.daemons.is_empty(), "the premise: a stop given up as it waits");
        LATE.set(Some(NEVER));
        drop(servers);
        assert!(LATE.take().is_some(), "it was killed already: it is not stopped again");
        tracer.kill().await.unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What a VMM does to its own folder and to its command line hides it from no next
    /// start of the node: neither pidfiles it puts there nor none. And what it puts there
    /// names no other process to be killed, nor one to be waited for.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_vmm_that_hides_is_found_by_the_nodes_next_start() {
        let Some((dir, driver, spec)) = fake_world() else {
            eprintln!("SKIPPED: python3 or Landlock is not here: the fake cloud-hypervisor cannot run");
            return;
        };
        let ch = std::fs::read_to_string(dir.join("ch")).unwrap();
        // Its arguments written over, as a program that names itself does.
        let hides = "said = open('/proc/self/stat').read().rsplit(') ', 1)[1].split()\nimport ctypes\nctypes.memset(int(said[45]), 0, int(said[46]) - int(said[45]))\nserve_api()\n";
        script(&dir.join("ch"), &(ch.trim_end().strip_suffix("serve_api()").unwrap().to_owned() + hides));
        let running = driver.boot(&spec).await.unwrap();
        let (vmm, servers) = Record::read(&spec.pids).unwrap().unwrap().named();
        assert!(vmm[0].is_there() && !ours(vmm[0].pid(), &spec.instance), "the premise: nothing says whose it is");
        // One that is another VM's by all it says, and one that is ending and says nothing.
        let mut other = std::process::Command::new("sh").arg("-c").arg("sleep 60; :").arg(spec.instance.join("api.sock")).spawn().unwrap();
        let mut ending = one_that_is_ending(&python().unwrap(), &spec.instance);
        name_in(&spec.instance.join(VMM_PID), &[other.id(), ending.id()]);
        assert_eq!(reap(&spec.instance, &spec.pids, REAP_STALE), Some(Reaped { killed: 2, left: 0 }));
        let untouched = other.try_wait().unwrap().is_none() && ending.try_wait().unwrap().is_none();
        for one in [&mut other, &mut ending] {
            let _ = one.kill();
            let _ = one.wait();
        }
        assert!(untouched && !vmm[0].is_there() && !servers[0].is_there());
        running.stop().await.unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// virtiofsd in namespaces of its own is two processes, of which the node starts the
    /// one that only waits: the other, which serves the folder, ends with the VM too, and
    /// is found by the node's next start, whatever has become of the first by then.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_child_that_serves_a_folder_ends_with_its_vm() {
        let Some((dir, driver, spec)) = fake_world() else {
            eprintln!("SKIPPED: python3 or Landlock is not here: the fake cloud-hypervisor cannot run");
            return;
        };
        let fsd = std::fs::read_to_string(dir.join("fsd")).unwrap();
        script(&dir.join("fsd"), &fsd.replace("exec sleep 3600", "sleep 3600 &\nwait"));
        for (parent_ended, by_the_next_start) in [(false, false), (true, false), (false, true), (true, true)] {
            let how = format!("its parent ended: {parent_ended}, by the next start: {by_the_next_start}");
            let running = driver.boot(&spec).await.unwrap();
            let (vmm, servers) = Record::read(&spec.pids).unwrap().unwrap().named();
            assert_eq!((vmm.len(), servers.len()), (1, 2), "{how}: both are kept");
            if parent_ended {
                servers[0].kill();
                assert_eq!(pids::wait(vec![servers[0]], REAP_STALE), [], "{how}");
                assert!(servers[1].is_there(), "{how}: the premise");
            }
            if by_the_next_start {
                assert_eq!(reap(&spec.instance, &spec.pids, REAP_STALE), Some(Reaped { killed: 3 - usize::from(parent_ended), left: 0 }), "{how}");
            } else {
                running.stop().await.unwrap();
            }
            assert!(!servers.iter().chain(&vmm).any(|of| of.is_there()), "{how}");
            assert_eq!(Record::read(&spec.pids).unwrap().unwrap().named(), (vec![], vec![]), "{how}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A boot that fails part way, or that nobody waits for any more, leaves no file server
    /// nor what one started: that is on disk by then, should it not end at once.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_boot_that_comes_to_nothing_leaves_no_file_server() {
        let Some((dir, driver, mut spec)) = fake_world() else {
            eprintln!("SKIPPED: python3 or Landlock is not here: the fake cloud-hypervisor cannot run");
            return;
        };
        let driver = driver.with_restore_probe(std::time::Duration::from_secs(60));
        // Each makes the one that serves, and says which that is. One may take the VMM away,
        // and the second may never serve.
        let serves = r#"sleep 3600 &
echo $! >> "$at/fsd-children"
[ -e "$at/fsd-takes-ch" ] && mv "$at/../ch" "$at/../ch-away"
[ -e "$at/fsd-hangs" ] && [ "${sock%fs1.sock}" != "$sock" ] && wait
: > "$sock"
wait
"#;
        let fsd = std::fs::read_to_string(dir.join("fsd")).unwrap();
        script(&dir.join("fsd"), &fsd.replace(": > \"$sock\"\nexec sleep 3600\n", serves));
        let at = |name: &str| spec.instance.join(name);
        let (made, takes, hangs, mode) = (at("fsd-children"), at("fsd-takes-ch"), at("fsd-hangs"), at("fake-mode"));
        let children = || -> Vec<u32> { std::fs::read_to_string(&made).unwrap_or_default().lines().map(|pid| pid.parse().unwrap()).collect() };
        let runs = |pid: &u32| Proc::of(*pid).is_some_and(Proc::is_there);
        let one = spec.shares.clone();
        let two = |path: &str| [one.clone(), vec![super::super::driver::Share { tag: "work1".into(), path: dir.join(path), read_only: false }]].concat();

        // The second share is not there; the VMM is not, with a state to restore and with none.
        for (what, shares, saved, takes_ch, servers) in [("share", two("no-such"), false, false, 1), ("restore", one.clone(), true, true, 1), ("cold boot", two("share"), false, true, 2)] {
            spec.shares = one.clone();
            let running = driver.boot(&spec).await.unwrap_or_else(|err| panic!("{what}: {err:#}"));
            if saved { sleep_saved(running, &spec).await } else { running.stop().await.unwrap() }
            spec.shares = shares;
            std::fs::remove_file(&made).unwrap();
            if takes_ch {
                std::fs::write(&takes, "").unwrap();
            }
            assert!(driver.boot(&spec).await.is_err(), "{what}");
            assert_eq!(children().len(), servers, "{what}: the premise");
            assert!(!children().iter().any(runs), "{what}: {:?}", children());
            assert_eq!(Record::read(&spec.pids).unwrap().unwrap().named(), (vec![], vec![]), "{what}");
            if takes_ch {
                std::fs::remove_file(&takes).unwrap();
                std::fs::rename(dir.join("ch-away"), dir.join("ch")).unwrap();
            }
        }

        // Given up as a file server is waited for, and as a restored guest is.
        for (what, servers) in [("start", 2), ("restore", 1)] {
            spec.shares = one.clone();
            sleep_saved(driver.boot(&spec).await.unwrap(), &spec).await;
            std::fs::remove_file(&made).unwrap();
            std::fs::write(at("fake-calls"), "").unwrap();
            if what == "start" {
                spec.shares = two("share");
                std::fs::write(&hangs, "").unwrap();
            } else {
                std::fs::write(&mode, "wedged").unwrap();
            }
            let by = std::time::Instant::now() + std::time::Duration::from_secs(20);
            let came_to_it = async {
                while children().len() < servers || (what == "restore" && !calls(&spec).iter().any(|call| call == "vm.resume")) {
                    assert!(std::time::Instant::now() < by, "{what}: it never came to that");
                    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                }
            };
            tokio::select! {
                booted = driver.boot(&spec) => panic!("{what}: it ended: {:?}", booted.err()),
                () = came_to_it => {}
            }
            let named = Record::read(&spec.pids).unwrap().unwrap().named().1;
            assert!(children().iter().all(|child| named.iter().any(|of| of.pid() == *child)), "{what}: {:?} of {named:?}", children());
            assert_eq!(pids::wait(named, REAP_STALE), [], "{what}");
            for left in [&hangs, &mode] {
                let _ = std::fs::remove_file(left);
            }
        }
        // And the next boot is as any other.
        spec.shares = one.clone();
        driver.boot(&spec).await.unwrap().stop().await.unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A state that is not to be restored, or did not restore, and whose mark will not go
    /// is neither restored nor left behind by a cold boot, for a later wake to restore over
    /// a disk that has moved on: the VM does not boot. One only shut is opened, and goes.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_vm_whose_old_state_cannot_be_taken_away_does_not_boot() {
        use std::os::unix::fs::PermissionsExt;
        let Some((dir, driver, spec)) = fake_world() else {
            eprintln!("SKIPPED: python3 or Landlock is not here: the fake cloud-hypervisor cannot run");
            return;
        };
        let mark = spec.state.join(super::super::driver::SAVED);
        let stuck = || {
            std::fs::remove_file(&mark).unwrap();
            std::fs::create_dir_all(mark.join("in")).unwrap();
            std::fs::write(spec.instance.join("fake-calls"), "").unwrap();
        };
        // Saved with nothing of what its file servers knew.
        sleep_saved(driver.boot(&spec).await.unwrap(), &spec).await;
        std::fs::remove_file(spec.state.join(FOLDERS)).unwrap();
        stuck();
        let started = fsd_starts(&spec);
        let err = driver.boot(&spec).await.err().expect("not booted");
        assert!(err.is::<super::super::driver::NothingRan>() && err.to_string().contains("could not be taken away"), "{err:#}");
        assert!(calls(&spec).is_empty() && fsd_starts(&spec) == started, "nothing ran");
        // Nor one in a folder that lets nobody look (but root), where no mark is seen.
        std::fs::set_permissions(&spec.state, std::fs::Permissions::from_mode(0o000)).unwrap();
        let err = driver.boot(&spec).await.err().expect("not booted");
        assert!(err.is::<super::super::driver::NothingRan>() && err.to_string().contains("could not be taken away"), "{err:#}");
        assert!(calls(&spec).is_empty() && fsd_starts(&spec) == started, "nothing ran");
        // Saved whole, and its guest not let go on.
        std::fs::remove_dir(mark.join("in")).unwrap();
        sleep_saved(driver.boot(&spec).await.unwrap(), &spec).await;
        stuck();
        let err = driver.boot(&spec).await.err().expect("not booted");
        assert!(!err.is::<super::super::driver::NothingRan>() && format!("{err:#}").contains("could not be taken away"), "{err:#}");
        assert_eq!(calls(&spec), ["restore"], "neither resumed nor booted cold");
        // Saved whole, and not restored.
        std::fs::remove_dir(mark.join("in")).unwrap();
        sleep_saved(driver.boot(&spec).await.unwrap(), &spec).await;
        stuck();
        std::fs::write(spec.instance.join("fake-mode"), "restore-exits").unwrap();
        let err = driver.boot(&spec).await.err().expect("not booted");
        assert!(!err.is::<super::super::driver::NothingRan>() && format!("{err:#}").contains("could not be taken away"), "{err:#}");
        assert_eq!(calls(&spec), ["restore"], "and no cold boot");
        std::fs::remove_file(spec.instance.join("fake-mode")).unwrap();
        std::fs::remove_dir(mark.join("in")).unwrap();
        // Shut by its VMM (which root passes over).
        sleep_saved(driver.boot(&spec).await.unwrap(), &spec).await;
        std::fs::remove_file(spec.state.join(FOLDERS)).unwrap();
        for mode in [0o500, 0o000] {
            std::fs::write(&mark, "").unwrap();
            std::fs::set_permissions(&spec.state, std::fs::Permissions::from_mode(mode)).unwrap();
            let running = driver.boot(&spec).await.unwrap_or_else(|err| panic!("{mode:o}: {err:#}"));
            assert!(!running.restored() && std::fs::read_dir(&spec.state).unwrap().count() == 0, "{mode:o}");
            running.stop().await.unwrap();
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
